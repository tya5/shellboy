"""Lexical checks for explicit timing and generated executable test patterns."""
from pathlib import Path
import re

from watchdog_policy import call, mask, test_scopes


FUNCTION = re.compile(r'\bfn\s+(\w+)\s*(?:<[^{};]*?>\s*)?\(')
WRITE = re.compile(r'\bfs\s*::\s*write\s*\(\s*&?\s*(\w+)\s*,')
EXEC = re.compile(r'\bCommand\s*::\s*new\s*\(\s*&?\s*(\w+)\s*\)')
PERMISSIONS = re.compile(
    r'\bset_permissions\s*\(\s*&?\s*(\w+)\s*,\s*'
    r'(?:\w+\s*::\s*)*from_mode\s*\(\s*(0o[0-7_]+)\s*\)'
)
FUNCTION_END = re.compile(r'[;{]')


def functions(text):
    for declaration in FUNCTION.finditer(text):
        end, _ = call(text, text, declaration.end() - 1)
        body = FUNCTION_END.search(text, end + 1)
        if body and body[0] == '{':
            close, _ = call(text, text, body.start())
            yield declaration, body.start() + 1, close


def findings(root: Path):
    root = root.resolve()
    for path, spans in sorted(test_scopes(root).items()):
        source = path.read_text(encoding='utf-8')
        code = mask(source)
        relative = path.relative_to(root).as_posix()
        imported = {}
        for owner, members in re.findall(r'\buse\b[^;{}]*\b(thread|time)\s*::\s*(\{[^{}]*\}|[^;]+);', code):
            for name, alias in re.findall(r'\b(sleep(?:_until)?)(?:\s+as\s+(\w+))?', members):
                imported[alias or name] = owner
        names = ['sleep', 'sleep_until']
        qualified = r'\b(?:thread|time)\s*::\s*'
        patterns = [qualified + r'(?:' + '|'.join(names) + r')']
        if imported:
            patterns.append(r'(?<!:)(?<!\w)(?:' + '|'.join(imported) + r')')
        sleeps = re.compile(r'(?:' + '|'.join(patterns) + r')\s*\(')
        scopes = list(functions(code))
        virtual = [
            (start, end) for declaration, start, end in scopes
            if re.search(r'\#\[tokio\s*::\s*test\s*\([^\]]*\bstart_paused\s*=\s*true\b[^\]]*\)\]'
                         r'\s*(?:\#\[[^\]]*\]\s*)*(?:async\s+)?$', code[:declaration.start()])
        ]
        seen = set()
        for declaration, start, end in scopes:
            if not any(a <= declaration.start() < b for a, b in spans):
                continue
            name = declaration[1]
            body = code[start:end]
            violations = []
            if (relative, name) != ('tests/support/watchdog.rs', 'wait_for_condition'):
                for m in sleeps.finditer(body):
                    call_name = m[0].removesuffix('(').strip()
                    owner = call_name.split('::')[0].strip() if '::' in call_name else imported[call_name]
                    if owner == 'time' and any(a <= start + m.start() < b for a, b in virtual):
                        continue
                    if re.fullmatch(r'\s*\w+\.at\(\)\.into\(\)\s*', body[m.end():call(body, body, m.end() - 1)[0]]) and 'sleep_until' in m[0]:
                        continue  # Existing Deadline watchdog; not elapsed-time evidence.
                    violations.append((m.start(), 'real-time sleep; await an event or use wait_for_condition'))
            # An unconditional yield/spin loop has neither a result nor a
            # predicate. Complex Rust control/data flow is not inferred here.
            violations.extend((m.start(), 'polling without an observable condition') for m in re.finditer(
                r'\b(?:loop|while\s+true)\s*\{\s*(?:(?:\w+\s*::\s*)*(?:yield_now|spin_loop)\s*\(\s*\)\s*(?:\.await\s*)?;\s*)+\}', body))
            writes = list(WRITE.finditer(body))
            launches = list(EXEC.finditer(body))
            # An executable bit on a just-written fixture is an explicit
            # launch preparation even if an owner config supplies its path.
            launches.extend(m for m in PERMISSIONS.finditer(body) if int(m[2][2:], 8) & 0o111)
            for m in launches:
                if any(w[1] == m[1] and w.start() < m.start() for w in writes):
                    violations.append((m.start(), 'exec-after-write; use an interpreter or checked-in fixture'))
            for offset, message in violations:
                identity = (start + offset, message)
                if identity in seen:
                    continue
                seen.add(identity)
                line = source.count('\n', 0, start + offset) + 1
                yield f'{relative}:{line}: {message} ({name})'
