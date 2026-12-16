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

def local_test_spans(masked):
    spans = []
    for attr in re.finditer(r'#\[cfg\(([^\]]*)\)\]', masked):
        if not re.search(r'\btest\b', attr[1]) or re.search(r'not\s*\(\s*test', attr[1]):
            continue
        rest = masked[attr.end():]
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
            end, _ = call(None, masked, boundary)
            spans.append((attr.start(), end + 1))
        else:
            spans.append((attr.start(), boundary))
    return spans


def inventory(root):
    """Map physical files to identities by following declared crate/module edges."""
    files = {}
    paths = {}
    sources = {}
    seen = set()
    declaration = re.compile(r'((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?\bmod\s+(\w+)\s*;')

    def visit(path, identity, module_dir, test_only):
        path = path.resolve()
        entry = (path, identity, test_only)
        if entry in seen or not path.is_file():
            return
        seen.add(entry)
        paths.setdefault(path, set()).add(identity)
        if path not in sources:
            text = path.read_text(encoding='utf-8')
            sources[path] = (text, mask(text))
        text, masked = sources[path]
        spans = [(0, len(text))] if test_only else local_test_spans(masked)
        if spans:
            files.setdefault(path, set()).update(spans)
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
            in_test = any(a <= match.start() + len(attrs) < b for a, b in spans)
            visit(child, (*identity, *inline, name), child_dir, in_test)

    for manifest_path in (root / 'Cargo.toml', *(root / 'crates').glob('*/Cargo.toml')):
        if not manifest_path.is_file():
            continue
        manifest = tomllib.loads(manifest_path.read_text(encoding='utf-8'))
        package = manifest_path.parent
        lib = package / manifest.get('lib', {}).get('path', 'src/lib.rs')
        visit(lib, (), lib.parent, False)
        for target in manifest.get('bin', []):
            path = package / target['path']
            visit(path, (), path.parent, False)
        targets = {target['name']: package / target['path'] for target in manifest.get('test', [])}
        if manifest.get('package', {}).get('autotests', True):
            for path in sorted((package / 'tests').glob('*.rs')):
                targets.setdefault(path.stem, path)
            for path in sorted((package / 'tests').glob('*/main.rs')):
                targets.setdefault(path.parent.name, path)
        for name, path in targets.items():
            visit(path, (name,), path.parent, True)
    return files, paths, sources


def test_scopes(root):
    return inventory(root.resolve())[0]


def inline_modules(masked, position):
    return tuple(m[1] for m in re.finditer(r'\bmod\s+(\w+)\s*\{', masked) if
                 m.start() < position < call(None, masked, m.end() - 1)[0])


# These modules export free raw-wait functions; methods are recognized at
# their receiver/associated path, not as unqualified local values.
RAW_GLOBS = {'tokio::time': {'timeout', 'timeout_at'}, 'std::thread': {'park_timeout'}}


def raw_bindings(masked, names):
    scopes = [(0, len(masked))]
    ends = {}
    stack = []
    for token in re.finditer(r'[{}]|\buse\b', masked):
        if token[0] == '{':
            stack.append(token.start())
        elif token[0] == '}':
            if stack:
                ends[stack.pop()] = token.end()
        else:
            scopes.append((token.start(), stack[-1] if stack else -1))
    bindings = []
    for start, opening in scopes[1:]:
        end = masked.find(';', start)
        if end < 0:
            continue
        clause = masked[start + 3:end]
        visible = (opening + 1, ends.get(opening, len(masked)))
        for name in re.finditer(r'\b(\w+)(?:\s+as\s+(\w+))?', clause):
            if name[1] in names:
                bindings.append((name[2] or name[1], visible))
        for glob in re.finditer(r'((?:\w+\s*::\s*)+)\*', clause):
            path = re.sub(r'\s+', '', glob[1]).removesuffix('::')
            bindings.extend((name, visible) for name in RAW_GLOBS.get(path, ()))
    return bindings


def findings(root):
    root = root.resolve()
    import hashlib
    scopes, module_names, sources = inventory(root)
    for path, spans in sorted(scopes.items()):
        text, masked = sources[path]
        raw_waits = ('timeout', 'timeout_at', 'recv_timeout', 'recv_deadline',
                     'wait_timeout', 'wait_timeout_while', 'park_timeout',
                     'set_read_timeout', 'set_write_timeout')
        bindings = raw_bindings(masked, raw_waits)
        aliases = sorted({name for name, _ in bindings} - set(raw_waits))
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
                    before = masked[:m.start()].rstrip()
                    reference = m[0] in raw_waits and before.endswith('::')
                    reference |= any(name == m[0] and a <= m.start() < b for name, (a, b) in bindings)
                    if opening := re.match(r'\s*\(', after):
                        if not reference and m[0] not in raw_waits:
                            continue
                        end, _ = call(text, masked, m.end() + opening.end() - 1)
                    else:
                        if not reference or re.match(r'\s*:(?!:)', after) or before.endswith('.'):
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
