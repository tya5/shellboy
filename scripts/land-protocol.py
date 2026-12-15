#!/usr/bin/env python3
"""Fix the protocol and migration numbers once for a composed landing batch (#356, #359).

Usage: python3 scripts/land-protocol.py [BASE_REF]   (default origin/main)

Protocol (#356): wire-changing patches keep PROTOCOL_VERSION and the schema's
three version fields at main's value and describe the change in
docs/design/protocol-versions/next-<issue>.md, headed `# Protocol next (#issue)`.
This script bumps only when the schema differs from BASE (ignoring the version
fields), a next file exists, or a docs heading says `Protocol next`:
PROTOCOL_VERSION and the schema `$id`/`title`/`protocol_version` become
BASE + 1 by exact text replacement. Every next file is merged, in issue order,
into docs/design/protocol-versions/N.md headed `# Protocol N (#a, #b)` and
deleted. Links to those files point at N.md, preserving subsection fragments
but dropping title fragments. An in-file `Protocol next` heading is numbered
in place, not moved; its issue numbers go into the commit subject. Other
`Protocol next` prose under docs/ becomes `Protocol N`; code is left alone.

Migrations (#359, #685): number pending migrations in batch commit order,
materialize their upgrade SQL and metadata names, and regenerate the embedded
schema artifacts from the same inputs as local branch preparation.

Both land in one commit, "Protocol N: #A, #B / Migrations M-K". Running it
again changes nothing; inconsistent or half-numbered states are refused
before anything is written.
"""
import json
from pathlib import Path
import posixpath
import re
import sqlite3
import subprocess
import sys

from schema_files import (CURRENT, HISTORICAL, batch_inputs, landing_outputs, numbered_output,
                          paths_at, rust_files)

RUST = 'src/protocol.rs'
SCHEMA = 'docs/reference/protocol.schema.json'
VERSION = re.compile(r'^(pub const PROTOCOL_VERSION: u32 = )(\d+)(;)', re.M)
SCHEMA_FIELDS = (
    re.compile(r'^(  "\$id": "[^"\n]*protocol-v)(\d+)(\.json")', re.M),
    re.compile(r'^(  "title": "[^"\n]* v)(\d+)(")', re.M),
    re.compile(r'^(  "protocol_version": )(\d+)(\b)', re.M),
)
NEXT = re.compile(r'Protocol next\b')
CODE_SPAN = re.compile(r'(`+[^`\n]*?`+)')
NEXT_ANCHOR = re.compile(r'#protocol-next-')
NEXT_HEADING = re.compile(r'^#{1,6}[ \t].*?(?<!`)Protocol next\b(?:[ \t]*\(([^)\n]*)\))?', re.M)
VERSIONS = 'docs/design/protocol-versions'
NEXT_VERSION_FILE = re.compile(r'^docs/design/protocol-versions/next-(\d+)\.md$')
HEADING = re.compile(r'^(#{1,6})[ \t]')
FENCE = re.compile(r'^[ \t]{0,3}(```|~~~)')
LINK = re.compile(r'(\]\()([^)\s]+)(\))')
TITLE = re.compile(r'^# Protocol (\d+)(?: \(([^)\n]*)\))?\n')


def fail(message):
    sys.exit(f'land-protocol: {message}')


def git(*args, check=True):
    result = subprocess.run(['git', *args], capture_output=True)
    if check and result.returncode != 0:
        fail(f"git {' '.join(args)} failed: {result.stderr.decode(errors='replace').strip()}")
    return result.stdout if check else result


def version(text, where):
    found = VERSION.findall(text)
    if len(found) != 1:
        fail(f'{where}: expected exactly one `pub const PROTOCOL_VERSION: u32 = N;`')
    return int(found[0][1])


def schema_body(text, where):
    try:
        value = json.loads(text)
    except ValueError as error:
        fail(f'{where}: invalid JSON ({error})')
    for key in ('$id', 'title', 'protocol_version'):
        value.pop(key, None)
    return value


def set_fields(text, patterns, number, where):
    for pattern in patterns:
        text, count = pattern.subn(lambda m: f'{m.group(1)}{number}{m.group(3)}', text)
        if count != 1:
            fail(f'{where}: expected one match for {pattern.pattern!r}, found {count}')
    return text


class Tree:
    """Tracked text files of the work tree, edited in memory and written together."""

    def __init__(self, root, base):
        self.root, self.base = root, base
        self.names = [n for n in git('-C', str(root), 'ls-files', '-z').decode().split('\0') if n]
        self.texts, self.original, self.renames, self.deletes = {}, {}, [], []

    def show(self, ref, path):
        return git('-C', str(self.root), 'show', f'{ref}:{path}').decode('utf-8')

    def text(self, name):
        if name not in self.texts:
            try:
                self.texts[name] = (self.root / name).read_bytes().decode('utf-8')
            except (UnicodeDecodeError, FileNotFoundError, IsADirectoryError):
                self.texts[name] = None
            self.original[name] = self.texts[name]
        return self.texts[name]

    def all_texts(self):
        return [(name, self.text(name)) for name in self.names if self.text(name) is not None]

    def apply(self):
        changed = []
        for name, text in self.texts.items():
            if text is not None and text != self.original[name] and name not in self.deletes:
                (self.root / name).parent.mkdir(parents=True, exist_ok=True)
                (self.root / name).write_bytes(text.encode('utf-8'))
                changed.append(name)
        if changed:
            git('-C', str(self.root), 'add', '--', *changed)
        if self.deletes:
            git('-C', str(self.root), 'rm', '-q', '-f', '--', *self.deletes)
        for old, new in self.renames:
            git('-C', str(self.root), 'mv', old, new)
        return bool(changed or self.deletes or self.renames)

    def create(self, name, text):
        if name not in self.names:
            self.names.append(name)
        self.text(name)
        self.texts[name] = text

    def delete(self, name):
        self.names.remove(name)
        self.deletes.append(name)


def issue_numbers(text):
    return {int(n) for n in re.findall(r'#(\d+)', text or '')}


def lines(text):
    """(offset, line, inside a code fence) for each line; fence lines count as inside."""
    offset, fenced = 0, False
    for line in text.splitlines(keepends=True):
        fence = bool(FENCE.match(line))
        yield offset, line, fenced or fence
        fenced ^= fence
        offset += len(line)


def next_heading(text):
    """(offset, line, match) of the first `Protocol next` heading outside code fences."""
    for offset, line, fenced in lines(text):
        match = None if fenced else NEXT_HEADING.match(line)
        if match:
            return offset, line, match
    return None


def level(line):
    return len(HEADING.match(line).group(1))


def raise_headings(text, shift):
    """Move headings `shift` levels up so a moved section fits under N.md's `#` title."""
    out = []
    for _, line, fenced in lines(text):
        match = None if fenced else HEADING.match(line)
        out.append(line[shift:] if match and len(match.group(1)) > shift else line)
    return ''.join(out)


def rewrite_links(text, here, fix, there=None):
    """Rewrite relative Markdown links of text read at `here` and written at `there`.

    fix(resolved path, fragment or None) returns the new (path, fragment), or
    None to keep the link as written."""
    there = there or here
    directory = posixpath.dirname(there)

    def one(match):
        path, sep, fragment = match.group(2).partition('#')
        if re.match(r'[A-Za-z][A-Za-z0-9+.-]*:', path):
            return match.group(0)
        resolved = posixpath.normpath(posixpath.join(posixpath.dirname(here), path)) if path else here
        new = fix(resolved, fragment if sep else None)
        if new is None:
            return match.group(0)
        path, fragment = new
        if path == there and fragment is not None:
            href = ''
        else:
            href = posixpath.relpath(path, directory or '.') + ('/' if match.group(2).split('#')[0].endswith('/') else '')
        return f'{match.group(1)}{href}{"" if fragment is None else "#" + fragment}{match.group(3)}'

    return LINK.sub(one, text)


def outside_code(text, edit):
    """Apply edit to the text outside code fences and inline code spans."""
    out = []
    for _, line, fenced in lines(text):
        out.append(line if fenced else ''.join(
            part if part.startswith('`') else edit(part) for part in CODE_SPAN.split(line)))
    return ''.join(out)


def plan_protocol(tree):
    """Edit the protocol number and version notes in memory; return the commit subject part or None."""
    base = tree.base
    base_version = version(tree.show(base, RUST), f'{base}:{RUST}')
    head_version = version(tree.show('HEAD', RUST), f'HEAD:{RUST}')
    target = base_version + 1
    if head_version not in (base_version, target):
        fail(f'HEAD has PROTOCOL_VERSION {head_version} but {base} has {base_version}; '
             f'only {base_version} (unbumped) or {target} (already landed) is valid. '
             'Patches must not change the protocol number.')

    next_files = sorted((int(NEXT_VERSION_FILE.match(n).group(1)), n)
                        for n in tree.names if NEXT_VERSION_FILE.match(n))
    docs = [n for n in tree.names if n.startswith('docs/') and n != SCHEMA
            and not NEXT_VERSION_FILE.match(n) and tree.text(n) is not None]
    in_file = [n for n in docs if next_heading(tree.text(n))]

    schema_changed = (schema_body(tree.show(base, SCHEMA), f'{base}:{SCHEMA}')
                      != schema_body(tree.show('HEAD', SCHEMA), f'HEAD:{SCHEMA}'))
    if head_version == base_version and not (schema_changed or next_files or in_file):
        print(f'land-protocol: no wire change against {base}; protocol stays {base_version}')
        return None

    tree.texts[RUST] = set_fields(tree.text(RUST), (VERSION,), target, RUST)
    tree.texts[SCHEMA] = set_fields(tree.text(SCHEMA), SCHEMA_FIELDS, target, SCHEMA)

    notes = f'{VERSIONS}/{target}.md'
    issues, parts = set(), []
    for issue, name in next_files:
        text = tree.text(name)
        found = next_heading(text)
        if found:
            offset, line, match = found
            issues |= issue_numbers(match.group(1))
            text = raise_headings(text[:offset] + text[offset + len(line):], level(line) - 1)
        issues.add(issue)
        parts.append((issue, rewrite_links(text, name, lambda *link: link, notes).strip('\n')))
        tree.delete(name)
    if parts:
        earlier = set()
        bodies = [body for _, body in sorted(parts, key=lambda part: part[0]) if body]
        existing = tree.text(notes) if notes in tree.names else None
        if existing is not None:  # a later rerun of an already landed batch
            title = TITLE.match(existing)
            if not title or int(title.group(1)) != target:
                fail(f'{notes} exists but does not start with "# Protocol {target}"')
            earlier = issue_numbers(title.group(2))
            bodies.insert(0, existing[title.end():].strip('\n'))
        listed = sorted(issues | earlier)
        title = f'Protocol {target}' + (' (' + ', '.join(f'#{n}' for n in listed) + ')' if listed else '')
        tree.create(notes, f'# {title}\n\n' + '\n\n'.join(b for b in bodies if b) + '\n')
        merged = {name for _, name in next_files}

        def redirect(path, fragment):
            to_anchor = fragment is not None and fragment.startswith('protocol-next')
            if path in merged:
                return notes, None if to_anchor else fragment
            return None

        for name in docs + [notes]:
            tree.texts[name] = rewrite_links(tree.text(name), name, redirect)
    for name in docs + ([notes] if parts else []):
        tree.texts[name] = NEXT_ANCHOR.sub(f'#protocol-{target}-', outside_code(
            tree.text(name), lambda prose: NEXT.sub(f'Protocol {target}', prose)))
    if not tree.deletes and all(text == tree.original[name] for name, text in tree.texts.items()):
        print(f'land-protocol: already Protocol {target}; nothing to do for the protocol')
        return None
    for name in in_file:
        for _, line, fenced in lines(tree.original[name]):
            if not fenced and (match := NEXT_HEADING.match(line)):
                issues |= issue_numbers(match.group(1))
    subject = f'Protocol {target}'
    if issues:
        subject += ': ' + ', '.join(f'#{n}' for n in sorted(issues))
    return subject


def plan_migrations(tree):
    """Number and render a composed batch without changing its source on failure."""
    paths = {p for p in tree.names if p.startswith('migrations/')}
    if not any(p.startswith('migrations/next_') for p in paths):
        if paths != paths_at(tree.root, tree.base, 'migrations'):
            numbered_output(tree.root, paths, tree.text, tree.base)
            return None
    migration_inputs = paths | ({HISTORICAL} if HISTORICAL in tree.names else set())
    migrations, snapshot = batch_inputs(tree.root, migration_inputs, tree.text, tree.base)
    if tree.text(CURRENT) != snapshot:
        fail(f'{CURRENT} differs from the landed snapshot')
    for path, expected in rust_files([m for m in migrations if not m.pending], False).items():
        if tree.text(path) != expected:
            fail(f'{path} differs from generated output')
    pending = [m for m in migrations if m.pending]
    if not pending:
        return None

    inputs, outputs = landing_outputs(migrations, tree.text, snapshot, paths)
    for migration in pending:
        old, new = migration.name, migration.landed_name
        if git('-C', str(tree.root), 'grep', '-q', '-w', '-F', old, tree.base, '--', check=False).returncode == 0:
            fail(f'{old} already appears on {tree.base}; use a new slug')
        for suffix in ('.sql', '.json'):
            old_path, new_path = f'migrations/{old}{suffix}', f'migrations/{new}{suffix}'
            if old_path in paths:
                tree.renames.append((old_path, new_path))
        token = re.compile(r'(?<!\w)' + old + r'(?!\w)')
        for name, text in tree.all_texts():
            if name not in paths:
                tree.texts[name] = token.sub(new, text)
    for old_path, new_path in tree.renames:
        tree.texts[old_path] = inputs[new_path]
    for path, text in outputs.items():
        tree.text(path)
        tree.texts[path] = text
    first, last = pending[0].version, pending[-1].version
    return f'Migration {first}' if first == last else f'Migrations {first}-{last}'


def main():
    base = sys.argv[1] if len(sys.argv) > 1 else 'origin/main'
    if len(sys.argv) > 2:
        fail('usage: land-protocol.py [BASE_REF]')
    root = Path(git('rev-parse', '--show-toplevel').decode().strip())
    if git('-C', str(root), 'status', '--porcelain', '--untracked-files=no').strip():
        fail('tracked files have uncommitted changes; commit or stash them first')
    tree = Tree(root, base)
    try:
        parts = [part for part in (plan_protocol(tree), plan_migrations(tree)) if part]
    except (ValueError, OSError, sqlite3.Error) as error:
        fail(str(error))
    if not parts or not tree.apply():
        print('land-protocol: nothing to do')
        return
    message = ' / '.join(parts)
    git('-C', str(root), 'commit', '-q', '-m', message)
    print(f'land-protocol: committed "{message}"')


if __name__ == '__main__':
    main()
