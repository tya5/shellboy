"""Lexical Rust test-scope inventory; no provider, build or third-party parser."""
import re, json, tomllib
from pathlib import Path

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
        masked = mask(text)
        for m in re.finditer('\\bmod\\s+(\\w+)\\s*;', masked):
            target = module_file(p, m[1])
            if target:
                external.add(target)
    return files

def declared_modules(root):
    """Map physical files to identities by following declared crate/module edges."""
    paths = {}
    seen = set()
    declaration = re.compile(r'((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?\bmod\s+(\w+)\s*;')

    def visit(path, identity, module_dir):
        path = path.resolve()
        entry = (path, identity)
        if entry in seen or not path.is_file():
            return
        seen.add(entry)
        paths.setdefault(path, set()).add(identity)
        text = path.read_text(encoding='utf-8')
        masked = mask(text)
        for match in declaration.finditer(masked):
            attrs, name = match.groups()
            inline = inline_modules(masked, match.start())
            override = re.search(r'#\[path\s*=\s*"([^"]+)"\]', text[match.start():match.start() + len(attrs)])
            if override:
                directory = path.parent if not inline else module_dir.joinpath(*inline)
                child = directory / override[1]
                child_dir = child.parent
            else:
                directory = module_dir.joinpath(*inline)
                child = directory / (name + '.rs')
                if not child.is_file():
                    child = directory / name / 'mod.rs'
                child_dir = directory / name
            visit(child, (*identity, *inline, name), child_dir)

    for manifest_path in (root / 'Cargo.toml', *(root / 'crates').glob('*/Cargo.toml')):
        if not manifest_path.is_file():
            continue
        manifest = tomllib.loads(manifest_path.read_text(encoding='utf-8'))
        package = manifest_path.parent
        lib = package / manifest.get('lib', {}).get('path', 'src/lib.rs')
        visit(lib, (), lib.parent)
        for target in manifest.get('bin', []):
            path = package / target['path']
            visit(path, (), path.parent)
        for target in manifest.get('test', []):
            path = package / target['path']
            visit(path, (target['name'],), path.parent)
    return paths


def inline_modules(masked, position):
    return tuple(m[1] for m in re.finditer(r'\bmod\s+(\w+)\s*\{', masked) if
                 m.start() < position < call(None, masked, m.end() - 1)[0])


def findings(root):
    root = root.resolve()
    import hashlib
    scopes = test_scopes(root)
    module_names = None
    for path, spans in sorted(scopes.items()):
        text = path.read_text(encoding='utf-8')
        masked = mask(text)
        raw_waits = ('timeout', 'timeout_at', 'recv_timeout', 'recv_deadline',
                     'wait_timeout', 'wait_timeout_while', 'park_timeout',
                     'set_read_timeout', 'set_write_timeout')
        raw_pattern = '|'.join(raw_waits)
        aliases = re.findall(r'\b(?:' + raw_pattern + r')\s+as\s+(\w+)', masked)
        clocks = re.findall(r'\bInstant\s+as\s+(\w+)', masked)
        patterns = {
            'native-absence': r'\bobserve_process_disappearance\b',
            'raw-timeout': r'\b(?:' + '|'.join((*raw_waits, *aliases)) + r')\b',
            'wall-deadline': r'\bInstant::now\s*\(\s*\)\s*(?:[+<>]|[!=]=)',
            'elapsed-comparison': r'\.elapsed\s*\(\s*\)\s*(?:[<>!=]=?|\.as_(?:millis|secs|micros)\(\)\s*[<>!=])',
        }
        if clocks:
            patterns['wall-deadline'] = '\\b(?:Instant|' + '|'.join(clocks) + ')::now\\s*\\(\\s*\\)\\s*(?:[+<>]|[!=]=)'
        for rule, pattern in patterns.items():
            for m in re.finditer(pattern, masked):
                if not any((a <= m.start() < b for a, b in spans)):
                    continue
                end = m.end()
                if rule == 'native-absence':
                    if path.relative_to(root).as_posix() == 'tests/support/watchdog.rs' and re.search(r'\bfn\s*$', masked[:m.start()]):
                        continue
                elif rule == 'raw-timeout':
                    after = masked[m.end():]
                    if opening := re.match(r'\s*\(', after):
                        end, _ = call(text, masked, m.end() + opening.end() - 1)
                    else:
                        start = masked[:m.start()].rstrip()
                        # Ignore unrelated fields/bindings named `timeout`.
                        if not (start.endswith('::') or
                                (re.search(r'(?<![=!<>])=$', start) and re.match(r'\s*[;,)]', after)) or
                                re.match(r'\s*(?:::\s*<|as\b)', after) or
                                re.search(r'\buse\b[^;]*$', start)):
                            continue
                        end = m.end() - 1
                else:
                    end = masked.find(';', m.end())
                    if end < 0:
                        end = len(masked) - 1
                functions = list(re.finditer('\\bfn\\s+(\\w+)', masked[:m.start()]))
                if rule == 'native-absence':
                    functions = [f for f in functions if (opening := re.search(r'[;{]', masked[f.end():]))
                                 and masked[f.end() + opening.start()] == '{'
                                 and f.end() + opening.start() < m.start() < call(text, masked, f.end() + opening.start())[0]]
                function = functions[-1][1] if functions else '<module>'
                signature = function + ':' + re.sub('\\s+', '', masked[m.start():end + 1])
                fingerprint = hashlib.sha256(signature.encode()).hexdigest()
                if (rule == 'native-absence' and functions and re.match(r'\s*\(', masked[m.end():])
                        and re.search(r'\bcrate\s*::\s*test_watchdog\s*::\s*$', masked[:m.start()])):
                    if module_names is None:
                        module_names = declared_modules(root)
                    owners = module_names.get(path, set())
                    if len(owners) == 1:
                        modules, = owners
                        fingerprint = '::'.join((*modules, *inline_modules(masked, m.start()), function))
                yield {'file': path.relative_to(root).as_posix(), 'rule': rule, 'fingerprint': fingerprint, 'line': text.count('\n', 0, m.start()) + 1, 'function': function}

def check(root, allowances):
    from collections import Counter
    actual = list(findings(root))
    counts = Counter(((v['file'], v['rule'], v['fingerprint']) for v in actual))
    allowed = {}
    for v in allowances:
        if not v.get('reason', '').strip():
            raise ValueError('allowance must give a reason')
        if v['rule'] == 'native-absence' and (v['count'] != 1 or not re.fullmatch(r'(?:tests|src)/(?:[a-z][a-z0-9_]*/)*[a-z][a-z0-9_]*\.rs', v['file']) or not re.fullmatch(r'[a-z][a-z0-9_]*(?:::[a-z][a-z0-9_]*)+', v['fingerprint']) or '/issues/701' not in v['reason']):
            raise ValueError('expected an exact single-use #701 test name')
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
