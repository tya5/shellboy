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

def test_scopes(root):
    root = root.resolve()
    files = {p: [(0, len(p.read_text(encoding='utf-8')))] for p in (root / 'tests').rglob('*.rs')}
    external = set()
    source_roots = [root / 'src', *(root / 'crates').glob('*/src')]
    for p in (p for source in source_roots for p in source.rglob('*.rs')):
        text = p.read_text(encoding='utf-8')
        masked = mask(text)
        spans = []
        for attr in re.finditer('#\\[cfg\\(([^\\]]*)\\)\\]', masked):
            if not re.search('\\btest\\b', attr[1]) or re.search('not\\s*\\(\\s*test', attr[1]):
                continue
            rest = masked[attr.end():]
            declaration = re.match('\\s*(?:#\\[[^\\]]*\\]\\s*)*(?:pub(?:\\([^)]*\\))?\\s+)?mod\\s+(\\w+)\\s*([;{])', rest)
            if declaration and declaration[2] == ';':
                prefix = text[attr.end():attr.end() + declaration.end()]
                override = re.search('#\\[path\\s*=\\s*"([^"]+)"\\]', prefix)
                target = (p.parent / override[1]).resolve() if override else module_file(p, declaration[1])
                if target is not None and (not target.exists()):
                    target = None
                if target:
                    external.add(target)
            # A cfg(test) argument/field ends at its comma or closing paren;
            # it must not accidentally mark the following production function.
            item = re.match(r"\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?(?:(?:async|unsafe|const)\s+)*(?:fn|mod|impl|struct|enum)\b", rest)
            if item:
                opening = re.search(r"[;{]", rest)
                boundary = attr.end() + opening.start() if opening else len(masked)
            else:
                boundary = attr.end()
                depth = 0
                while boundary < len(masked):
                    token = masked[boundary]
                    if depth == 0 and token in ";{},)": break
                    if token in "([": depth += 1
                    elif token in ")]": depth -= 1
                    boundary += 1
            if boundary < len(masked) and masked[boundary] == "{":
                end, _ = call(text, masked, boundary)
                spans.append((attr.start(), end + 1))
            else:
                spans.append((attr.start(), boundary))
        if spans:
            files[p] = spans
    while external:
        p = external.pop()
        if p in files and files[p] == [(0, len(p.read_text(encoding='utf-8')))]:
            continue
        text = p.read_text(encoding='utf-8')
        files[p] = [(0, len(text))]
        for m in re.finditer('\\bmod\\s+(\\w+)\\s*;', mask(text)):
            target = module_file(p, m[1])
            if target:
                external.add(target)
    return files

def check_lint_scopes(root):
    """Require a deny on integration roots and at the unit-test boundary."""
    import tomllib
    from itertools import chain

    manifest = tomllib.loads((root / 'Cargo.toml').read_text(encoding='utf-8'))
    errors = []
    lints = {'clippy::disallowed_methods', 'clippy::disallowed_types'}

    def denies(attributes, inner=False):
        prefix = r'#!' if inner else r'#'
        return any(
            set(p.strip() for p in m.split(',')) >= lints
            for m in re.findall(prefix + r'\[deny\(([^)]*)\)\]', attributes)
        )

    for target in manifest.get('test', []):
        path = root / target['path']
        text = mask(path.read_text(encoding='utf-8'))
        attributes = re.match(r'\s*(?:#!\[[^\]]*\]\s*)*', text)[0]
        if not denies(attributes, inner=True):
            errors.append(f"{target['path']}: missing crate-level timing lint deny")

    attributes = re.compile(r'(?m)^[ \t]*#\[[^\]]*\](?:\s*#\[[^\]]*\])*')
    items = re.compile(r'\s*(?:pub(?:\([^)]*\))?\s+)?(?:(?:async|unsafe|const)\s+)*(fn|mod|impl|struct|enum|type|static|const|use|trait)\b')
    scopes = test_scopes(root)
    for path in sorted(scopes):
        # An import outside the test span can still supply a name inside it.
        text = mask(path.read_text(encoding='utf-8'))
        for reference in FIXTURE_CLOCK_REFERENCE.finditer(text):
            if reference['noncanonical']:
                line = text.count('\n', 0, reference.start()) + 1
                errors.append(
                    f'{path.relative_to(root.resolve())}:{line}: call crate::test_clock::std_now() '
                    'or crate::test_clock::tokio_now() directly'
                )
    sources = chain((root / 'src').rglob('*.rs'), (root / 'crates').glob('*/src/**/*.rs'))
    for path in sorted(sources):
        source = path.read_text(encoding='utf-8')
        if scopes.get(path.resolve()) == [(0, len(source))]:
            # The test-only module declaration in the parent owns its deny.
            continue
        text = mask(source)
        inherited_until = -1
        for attr in attributes.finditer(text):
            if attr.start() < inherited_until:
                continue
            cfg_test = any(
                re.search(r'\btest\b', cfg) and not re.search(r'\bnot\s*\(\s*test', cfg)
                for cfg in re.findall(r'#\[cfg\(([^\]]*)\)\]', attr[0])
            )
            test = re.search(r'#\[(?:tokio::)?test(?:\(|\])', attr[0])
            if not (cfg_test or test):
                continue
            rest = text[attr.end():]
            item = items.match(rest)
            if not item:
                continue
            if not denies(attr[0]):
                line = text.count('\n', 0, attr.start()) + 1
                errors.append(f'{path.relative_to(root)}:{line}: missing test-scope timing lint deny')
            if item[1] == 'mod':
                body = re.match(r'\s+\w+\s*(\{)', rest[item.end():])
                if body:
                    inherited_until, _ = call(source, text, attr.end() + item.end() + body.start(1))
    return errors

def findings(root):
    root = root.resolve()
    import hashlib
    for path, spans in sorted(test_scopes(root).items()):
        text = path.read_text(encoding='utf-8')
        masked = mask(text)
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

def check(root, allowances):
    from collections import Counter
    actual = list(findings(root))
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
