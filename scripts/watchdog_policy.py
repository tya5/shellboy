"""Lexical Rust test-scope inventory; no provider, build or third-party parser."""
import re, json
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
        for m in re.finditer('\\bmod\\s+(\\w+)\\s*;', mask(text)):
            target = module_file(p, m[1])
            if target:
                external.add(target)
    return files

def findings(root):
    root = root.resolve()
    import hashlib
    for path, spans in sorted(test_scopes(root).items()):
        text = path.read_text(encoding='utf-8')
        masked = mask(text)
        raw_waits = ('timeout', 'timeout_at', 'recv_timeout', 'recv_deadline',
                     'wait_timeout', 'wait_timeout_while', 'park_timeout',
                     'set_read_timeout', 'set_write_timeout')
        raw_pattern = '|'.join(raw_waits)
        aliases = re.findall(r'\b(?:' + raw_pattern + r')\s+as\s+(\w+)', masked)
        clocks = re.findall(r'\bInstant\s+as\s+(\w+)', masked)
        patterns = {
            'raw-timeout': r'\b(?:' + '|'.join((*raw_waits, *aliases)) + r')\s*\(',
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
                if rule == 'raw-timeout':
                    end, _ = call(text, masked, masked.index('(', m.start()))
                else:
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


def check_disappearance(root, policy):
    """Only the explicit #701 native-absence helper is eligible."""
    root = root.resolve()
    if not policy['issue'].endswith('/issues/701') or not policy['reason'].strip():
        raise ValueError('native disappearance policy must cite #701 and explain the exception')
    allowed = set()
    for entry in policy['tests']:
        names = entry.split('::')
        if len(names) == 3 and names[0] == 'integration':
            names = names[1:]
        if len(names) != 2 or any(not re.fullmatch(r'[a-z][a-z0-9_]*', part) for part in names):
            raise ValueError(f'expected exact test name, got {entry!r}')
        key = (f'tests/{names[0]}.rs', names[1])
        if key in allowed:
            raise ValueError(f'duplicate native disappearance exception: {entry}')
        allowed.add(key)
    used = set()
    for path, spans in test_scopes(root).items():
        text = path.read_text(encoding='utf-8')
        masked = mask(text)
        file = path.relative_to(root).as_posix()
        name = 'observe_process_disappearance'
        for token in re.finditer(r'\b' + name + r'\b', masked):
            if not any(a <= token.start() < b for a, b in spans):
                continue
            before = masked[:token.start()]
            if file == 'tests/support/watchdog.rs' and re.search(r'\bfn\s*$', before):
                continue
            functions = list(re.finditer(r'\bfn\s+(\w+)', before))
            key = (file, functions[-1][1] if functions else '<module>')
            direct = re.match(r'\s*\(', masked[token.end():])
            if not direct or key not in allowed or key in used:
                line = text.count('\n', 0, token.start()) + 1
                yield f'{file}:{line}: native disappearance exception is not allowed here; see #701'
            used.add(key)
