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
ANY_LOOP = re.compile(r'\b(?:loop|while|for)\b[^;{}]*\{')
BINDING = re.compile(r'\blet\s+(?:mut\s+)?(\w+)\s*=\s*')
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
                yield command.start(), command[1]
                break
            end, _ = call(body, body, method.end() - 1)
            pos = end + 1
    bindings = {}
    for event in re.finditer(r'\blet\s+(?:mut\s+)?\w+[^;{}]*?=|\b\w+\s*=(?!=)|\b\w+\s*\.\s*(?:spawn|status|output|exec)\s*\(|[{}]', body):
        word = re.match(r'\w+', event[0])
        if not word:
            # Do not follow names across lexical block boundaries.
            bindings.clear()
            continue
        if event[0].endswith('='):
            binding = BINDING.match(body, event.start())
            name = binding[1] if binding else word[0]
            bindings.pop(name, None)
            for builder, path in list(bindings.items()):
                if path == name:
                    del bindings[builder]
            command = COMMAND.match(body, binding.end()) if binding else None
            if command and re.match(r'\s*;', body[command.end():]):
                bindings[name] = command[1]
        elif word[0] in bindings:
            yield event.start(), bindings[word[0]]


def own_iteration(iteration):
    start = 0
    for inner in ANY_LOOP.finditer(iteration):
        if inner.start() < start:
            continue
        yield iteration[start:inner.start()]
        end, _ = call(iteration, iteration, inner.end() - 1)
        start = end + 1
    yield iteration[start:]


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
                iteration = " ".join(own_iteration(iteration))
                if POLL.search(iteration) and not EXIT.search(iteration):
                    violations.append((loop.start(), 'polling without an observable condition'))
            writes = list(WRITE.finditer(body))
            for offset, path in launches(body):
                if any(w[1] == path and w.start() < offset for w in writes):
                    violations.append((offset, 'exec-after-write; use an interpreter or checked-in fixture'))
            for offset, message in violations:
                identity = (start + offset, message)
                if identity in seen:
                    continue
                seen.add(identity)
                line = source.count('\n', 0, start + offset) + 1
                yield f'{relative}:{line}: {message} ({name})'
