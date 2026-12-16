"""Lexical Rust test-scope inventory for accidental raw waits, not evasion.

Recognizes direct paths, grouped/glob imports with one alias, and references
and calls (including turbofish). Alias chains re-bound through self::/super::
or re-exports are outside this guard; compiler name resolution is #703.
"""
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


# Canonical item paths for lexical function-value resolution. Method calls
# have no type information here; match the known blocking method names.
WAIT_METHODS = {
    ('std', 'sync', 'mpsc', 'Receiver'): ('recv_timeout', 'recv_deadline'),
    ('std', 'sync', 'Condvar'): ('wait_timeout', 'wait_timeout_while'),
    **{('std', 'net', ty): ('set_read_timeout', 'set_write_timeout')
       for ty in ('TcpStream', 'UdpSocket')},
    ('std', 'os', 'unix', 'net', 'UnixStream'): ('set_read_timeout', 'set_write_timeout'),
}
WAIT_METHOD_NAMES = {name for names in WAIT_METHODS.values() for name in names}
WAIT_ITEMS = {
    ('tokio', 'time', 'timeout'), ('tokio', 'time', 'timeout_at'),
    ('std', 'thread', 'park_timeout'),
    *(path + (name,) for path, names in WAIT_METHODS.items() for name in names),
}
CLOCK_ITEMS = {('std', 'time', 'Instant'), ('tokio', 'time', 'Instant')}
KNOWN_ITEMS = WAIT_ITEMS | CLOCK_ITEMS


def use_paths(clause):
    """Flatten nested use groups into (path, local name); None denotes a glob."""
    tokens = iter(re.findall(r'::|[\w]+|[{},*]', clause))
    token = next(tokens, None)

    def take():
        nonlocal token
        previous, token = token, next(tokens, None)
        return previous

    def tree(prefix):
        if token == '::':
            take()
        while token not in (None, '{', '*', '}', ','):
            part = take()
            if token == '::':
                take()
                prefix += (part,)
                continue
            path = prefix if part == 'self' and prefix else prefix + (part,)
            name = path[-1]
            if token == 'as':
                take()
                name = take()
            if name not in (None, '_'):
                yield path, name
            return
        if token == '*':
            take()
            yield prefix, None
        elif token == '{':
            take()
            while token not in (None, '}'):
                yield from tree(prefix)
                if token != ',':
                    break
                take()
            if token == '}':
                take()

    yield from tree(())


def use_bindings(masked):
    uses = []
    ends = {}
    stack = []
    for token in re.finditer(r'[{}]|\buse\b', masked):
        if token[0] == '{':
            stack.append(token.start())
        elif token[0] == '}':
            if stack:
                ends[stack.pop()] = token.end()
        else:
            uses.append((token.start(), stack[-1] if stack else -1))
    bindings = {}
    declarations = []
    for start, opening in uses:
        end = masked.find(';', start)
        if end < 0:
            continue
        declarations.append((start, end))
        scope = (opening + 1, ends.get(opening, len(masked)))
        for path, name in use_paths(masked[start + 3:end]):
            if name is not None:
                bindings.setdefault(name, []).append((scope, path))
                continue
            for item in KNOWN_ITEMS:
                if item[:-1] == path:
                    bindings.setdefault(item[-1], []).append((scope, item))
    return bindings, declarations


def item_path(path, bindings, position):
    visible = [(scope, target) for scope, target in bindings.get(path[0], ())
               if scope[0] <= position < scope[1]]
    if visible:
        _, target = max(visible, key=lambda binding: binding[0][0])
        return target + path[1:]
    return path


def raw_call_opening(masked, after_name):
    suffix = masked[after_name:]
    if generic := re.match(r'\s*::\s*<', suffix):
        angles = 1
        groups = []
        for token in re.finditer(r'->|=>|[<>{}()\[\]]', suffix[generic.end():]):
            text = token[0]
            if text in ('(', '[', '{'):
                groups.append(text)
            elif text in (')', ']', '}') and groups:
                groups.pop()
            elif not groups and text == '<':
                angles += 1
            elif not groups and text == '>':
                angles -= 1
                if angles == 0:
                    after_name += generic.end() + token.end()
                    break
        else:
            return None
    if opening := re.match(r'\s*\(', masked[after_name:]):
        return after_name + opening.end() - 1
    return None


def findings(root):
    root = root.resolve()
    import hashlib
    scopes, module_names, sources = inventory(root)
    for path, spans in sorted(scopes.items()):
        text, masked = sources[path]
        bindings, imports = use_bindings(masked)
        names = sorted(WAIT_METHOD_NAMES | {path[-1] for path in WAIT_ITEMS} | {name for name, entries in bindings.items()
                        if any(target in WAIT_ITEMS for _, target in entries)})
        clocks = sorted(name for name, entries in bindings.items()
                        if any(path in CLOCK_ITEMS for _, path in entries))
        patterns = {
            'native-absence': r'\bobserve_process_disappearance\b',
            'raw-timeout': r'\b(?:' + '|'.join(names) + r')\b',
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
                    if any(a <= m.start() < b for a, b in imports):
                        continue
                    after = masked[m.end():]
                    if re.match(r'\s*:(?!:)', after):
                        continue  # Field or parameter label, not a reference.
                    before = masked[:m.start()].rstrip()
                    prefix = re.search(r'(?:\b\w+\s*::\s*)+$', before)
                    reference = (*re.findall(r'\w+', prefix[0] if prefix else ''), m[0])
                    method = before.endswith('.') and m[0] in WAIT_METHOD_NAMES
                    if not method and item_path(reference, bindings, m.start()) not in WAIT_ITEMS:
                        continue
                    if (opening := raw_call_opening(masked, m.end())) is not None:
                        end, _ = call(text, masked, opening)
                    elif method:
                        continue  # An ordinary field, not a method invocation.
                    else:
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
