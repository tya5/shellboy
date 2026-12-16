"""Test-scope Clippy coverage and exact deadline/elapsed exceptions.

Clippy resolves raw blocking methods, types and function references. This
check does not resolve Rust imports.
"""
import re, json
from pathlib import Path

FIXTURE_CLOCK_PATH = r'\bcrate::test_clock::(?:std|tokio)_now\b'
FIXTURE_CLOCK_REFERENCE = re.compile(
    rf'{FIXTURE_CLOCK_PATH}(?=\s*\()|\bmod\s+test_clock\s*;|(?P<noncanonical>\btest_clock\b)'
)

def mask(s):
    out = list(s)
    i = 0
    while i < len(s):
        start = i
        if s.startswith('//', i):
            j = s.find('\n', i)
            i = len(s) if j < 0 else j
        elif s.startswith('/*', i):
            i += 2
            depth = 1
            while i < len(s) and depth:
                if s.startswith('/*', i):
                    depth += 1
                    i += 2
                elif s.startswith('*/', i):
                    depth -= 1
                    i += 2
                else:
                    i += 1
        elif (m := re.compile('(?:br|r)(#*)"').match(s, i)):
            end = '"' + m[1]
            j = s.find(end, i + len(m[0]))
            i = len(s) if j < 0 else j + len(end)
        elif s[i] == '"':
            i += 1
            while i < len(s):
                if s[i] == '\\':
                    i += 2
                elif s[i] == '"':
                    i += 1
                    break
                else:
                    i += 1
        elif (m := re.compile("'(?:\\\\(?:u\\{[0-9a-fA-F_]+\\}|x[0-9a-fA-F]{2}|.)|[^'\\\\\\n])'").match(s, i)):
            i += len(m[0])
        else:
            i += 1
            continue
        for j in range(start, min(i, len(s))):
            if s[j] != '\n':
                out[j] = ' '
    return ''.join(out)

def call(s, m, start):
    depth = 0
    comma = None
    for i in range(start, len(m)):
        if m[i] in '([{':
            depth += 1
        elif m[i] in ')]}':
            depth -= 1
            if depth == 0:
                return (i, comma)
        elif m[i] == ',' and depth == 1 and (comma is None):
            comma = i
    raise ValueError('unterminated')

def module_file(path, name):
    parent = path.parent if path.name in ('mod.rs', 'lib.rs', 'main.rs') else path.with_suffix('')
    for candidate in [parent / (name + '.rs'), parent / name / 'mod.rs']:
        if candidate.exists():
            return candidate
    return None

ITEM = re.compile(
    r'(?<!\w)(?P<attrs>(?:#\[[^\]]*\]\s*)*)'
    r'(?:pub(?:\([^)]*\))?\s+)?(?:(?:async|unsafe|const)\s+)*'
    r'(?:(?:mod\s+(?P<module>\w+)\s*(?P<mod_end>[;{]))|'
    r'(?P<kind>fn|impl|struct|enum|type|static|const|use|trait)\s+)'
)
LINTS = {'clippy::disallowed_methods', 'clippy::disallowed_types'}


def denies(attributes, inner=False):
    prefix = r'#!' if inner else r'#'
    return any(
        set(part.strip() for part in values.split(',')) >= LINTS
        for values in re.findall(prefix + r'\[deny\(([^)]*)\)\]', attributes)
    )


def test_attribute(attributes):
    return re.search(r'#\[(?:tokio::)?test(?:\(|\])', attributes) or any(
        re.search(r'\btest\b', cfg) and not re.search(r'\bnot\s*\(\s*test', cfg)
        for cfg in re.findall(r'#\[cfg\(([^\]]*)\)\]', attributes)
    )


class TestInventory:
    """The test spans and their owning deny boundaries, collected once."""

    def __init__(self, root):
        import tomllib

        self.root = root.resolve()
        self.sources = {}
        self.scopes = {}
        self.lint_errors = []
        root = self.root
        manifest = root / 'Cargo.toml'
        cargo_tests = {
            (root / target['path']).resolve()
            for target in tomllib.loads(manifest.read_text(encoding='utf-8')).get('test', [])
        }
        full = set((root / 'tests').rglob('*.rs')) | cargo_tests
        source_roots = [root / 'src', *(root / 'crates').glob('*/src')]
        initial = full | {p for source in source_roots for p in source.rglob('*.rs')}
        boundaries = {}
        modules = {}

        def scan(path):
            source = path.read_text(encoding='utf-8')
            code = mask(source)
            self.sources[path] = source, code
            boundaries[path] = []
            modules[path] = []
            enclosing_end = -1
            for item in ITEM.finditer(code):
                attrs = item['attrs']
                inherited = item.start() < enclosing_end
                test = bool(test_attribute(attrs))
                if item['mod_end'] == ';':
                    # Path literals are masked for discovery but retained in the source.
                    override = re.search(r'#\[path\s*=\s*"([^"]+)"\]', source[item.start():item.end('attrs')])
                    target = (path.parent / override[1]).resolve() if override else module_file(path, item['module'])
                    if target and target.is_file():
                        modules[path].append((target, inherited or test))
                if not test or inherited:
                    continue
                start = item.start()
                opening = item.end() - 1 if item['mod_end'] else item.end()
                if item['kind'] == 'use' or item['mod_end'] == ';':
                    end = opening if item['mod_end'] else code.find(';', opening)
                else:
                    delimiter = re.search(r'[;{]', code[opening:])
                    end = opening + delimiter.start() if delimiter else len(code)
                    if end < len(code) and code[end] == '{':
                        end, _ = call(source, code, end)
                if end < start:
                    end = start
                boundaries[path].append((start, end + 1, denies(attrs)))
                enclosing_end = end + 1

        for path in sorted(initial):
            scan(path)
        # Propagate whole-file scope through test-only module declarations.
        pending = {target for edges in modules.values() for target, test in edges if test} | full
        visited = set()
        while pending:
            path = pending.pop()
            if path in visited:
                continue
            visited.add(path)
            if path not in self.sources:
                scan(path)
            pending.update(target for target, _ in modules[path])

        for path, (source, code) in sorted(self.sources.items()):
            if path in visited:
                self.scopes[path] = [(0, len(source))]
                if path in cargo_tests:
                    attrs = re.match(r'\s*(?:#!\[[^\]]*\]\s*)*', code)[0]
                    if not denies(attrs, inner=True):
                        self.lint_errors.append(f'{path.relative_to(root)}: missing crate-level timing lint deny')
            elif boundaries[path]:
                self.scopes[path] = [(start, end) for start, end, _ in boundaries[path]]
                for start, _, denied in boundaries[path]:
                    if not denied:
                        line = source.count('\n', 0, start) + 1
                        self.lint_errors.append(f'{path.relative_to(root)}:{line}: missing test-scope timing lint deny')

    def check_lint_scopes(self):
        errors = self.lint_errors.copy()
        for path in self.scopes:
            # An import outside the test span can still supply a name inside it.
            source, code = self.sources[path]
            for reference in FIXTURE_CLOCK_REFERENCE.finditer(code):
                if reference['noncanonical']:
                    line = source.count('\n', 0, reference.start()) + 1
                    errors.append(
                        f'{path.relative_to(self.root)}:{line}: call crate::test_clock::std_now() '
                        'or crate::test_clock::tokio_now() directly'
                    )
        return errors


def findings(inventory):
    root = inventory.root
    import hashlib
    for path, spans in inventory.scopes.items():
        text, masked = inventory.sources[path]
        clocks = re.findall('\\bInstant\\s+as\\s+(\\w+)', masked)
        instant_names = '|'.join(['Instant', *clocks])
        clock_sample = rf'(?:\b(?:{instant_names})::now|{FIXTURE_CLOCK_PATH})'
        patterns = {
            'wall-deadline': clock_sample + r'\s*\(\s*\)\s*(?:[+<>]|[!=]=)',
            'elapsed-comparison': r'\.elapsed\s*\(\s*\)\s*(?:[<>!=]=?|\.as_(?:millis|secs|micros)\(\)\s*[<>!=])',
        }
        for rule, pattern in patterns.items():
            for m in re.finditer(pattern, masked):
                if not any((a <= m.start() < b for a, b in spans)):
                    continue
                end = m.end()
                end = masked.find(';', m.end())
                if end < 0:
                    end = len(masked) - 1
                functions = list(re.finditer('\\bfn\\s+(\\w+)', masked[:m.start()]))
                function = functions[-1][1] if functions else '<module>'
                signature = function + ':' + re.sub('\\s+', '', masked[m.start():end + 1])
                yield {'file': path.relative_to(root).as_posix(), 'rule': rule, 'fingerprint': hashlib.sha256(signature.encode()).hexdigest(), 'line': text.count('\n', 0, m.start()) + 1, 'function': function}

def check(inventory, allowances):
    from collections import Counter
    actual = list(findings(inventory))
    counts = Counter(((v['file'], v['rule'], v['fingerprint']) for v in actual))
    allowed = {}
    for v in allowances:
        if not v.get('reason', '').strip():
            raise ValueError('allowance must give a reason')
        key = (v['file'], v['rule'], v['fingerprint'])
        if key in allowed:
            raise ValueError('duplicate allowance')
        allowed[key] = v['count']
    errors = []
    for key, count in counts.items():
        if count > allowed.get(key, 0):
            v = next((v for v in actual if (v['file'], v['rule'], v['fingerprint']) == key))
            errors.append(f'{v['file']}:{v['line']}: {v['rule']} in {v['function']} ({count} occurrences, allowed {allowed.get(key, 0)}); use test_watchdog or justify a virtual-clock/deferred exception')
    for key, count in allowed.items():
        if counts[key] < count:
            errors.append(f'stale allowance {key[0]} {key[1]} {key[2]}; remove/update it')
    return errors


def check_watchdog_policy(inventory):
    ledger = inventory.root / "scripts/test-watchdog-allowances.json"
    allowances = json.loads(ledger.read_text(encoding="utf-8"))
    return inventory.check_lint_scopes() + check(inventory, allowances)
