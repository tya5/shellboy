"""Lexical checks for explicit timing and generated executable test patterns."""
from pathlib import Path
import re

from watchdog_policy import call, mask, test_scopes


FUNCTION = re.compile(r'\bfn\s+(\w+)\s*(?:<[^{};]*?>\s*)?\(')
WRITE = re.compile(r'\bfs\s*::\s*write\s*\(\s*&?\s*(\w+)\s*,')
COMMAND = re.compile(r'\bCommand\s*::\s*new\s*\(\s*&?\s*(\w+)\s*\)')
METHOD = re.compile(r'\s*\.\s*(\w+)\s*\(')
LAUNCH = {'spawn', 'status', 'output', 'exec'}
USE = re.compile(r'\buse\s+([^;]+);')
SLEEP_IMPORT = re.compile(r'\b(sleep(?:_until)?)(?:\s+as\s+(\w+))?\b')
MODULE = re.compile(r'\b(thread|time)\s*::\s*')
LOOP = re.compile(r'\b(?:loop|while\s+true)\s*\{')
POLL = re.compile(r'\b(?:yield_now|spin_loop|try_recv|try_wait)\s*\(')
EXIT = re.compile(r'\b(?:break|return)\b')
MODULE_ALIAS = re.compile(r'\b(thread|time)\s+as\s+(\w+)\b')
FUNCTION_END = re.compile(r'[;{]')


def functions(text):
    for declaration in FUNCTION.finditer(text):
        end, _ = call(text, text, declaration.end() - 1)
        body = FUNCTION_END.search(text, end + 1)
        if body and body[0] == '{':
            close, _ = call(text, text, body.start())
            yield declaration, body.start() + 1, close


def launches(body):
    for command in COMMAND.finditer(body):
        pos = command.end()
        while method := METHOD.match(body, pos):
            if method[1] in LAUNCH:
                yield command
                break
            end, _ = call(body, body, method.end() - 1)
            pos = end + 1


def findings(root: Path):
    root = root.resolve()
    for path, spans in sorted(test_scopes(root).items()):
        source = path.read_text(encoding='utf-8')
        code = mask(source)
        relative = path.relative_to(root).as_posix()
        imported = {}
        modules = {"thread": "thread", "time": "time"}
        for statement in USE.finditer(code):
            tree = statement[1]
            modules.update((alias, owner) for owner, alias in MODULE_ALIAS.findall(tree))
            for module in MODULE.finditer(tree):
                rest = tree[module.end():].lstrip()
                if rest.startswith('{'):
                    end, _ = call(rest, rest, 0)
                    members = rest[1:end]
                else:
                    members = re.split(r'[,}]', rest, maxsplit=1)[0]
                for name, alias in SLEEP_IMPORT.findall(members):
                    imported[alias or name] = module[1]
        names = ['sleep', 'sleep_until']
        qualified = r'\b(?:' + '|'.join(modules) + r')\s*::\s*'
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
                    owner = modules[call_name.split('::')[0].strip()] if '::' in call_name else imported[call_name]
                    if owner == 'time' and any(a <= start + m.start() < b for a, b in virtual):
                        continue
                    if re.fullmatch(r'\s*\w+\.at\(\)\.into\(\)\s*', body[m.end():call(body, body, m.end() - 1)[0]]) and 'sleep_until' in m[0]:
                        continue  # Existing Deadline watchdog; not elapsed-time evidence.
                    violations.append((m.start(), 'real-time sleep; await an event or use wait_for_condition'))
            for loop in LOOP.finditer(body):
                end, _ = call(body, body, loop.end() - 1)
                iteration = body[loop.end():end]
                if POLL.search(iteration) and not EXIT.search(iteration):
                    violations.append((loop.start(), 'polling without an observable condition'))
            writes = list(WRITE.finditer(body))
            for m in launches(body):
                if any(w[1] == m[1] and w.start() < m.start() for w in writes):
                    violations.append((m.start(), 'exec-after-write; use an interpreter or checked-in fixture'))
            for offset, message in violations:
                identity = (start + offset, message)
                if identity in seen:
                    continue
                seen.add(identity)
                line = source.count('\n', 0, start + offset) + 1
                yield f'{relative}:{line}: {message} ({name})'
