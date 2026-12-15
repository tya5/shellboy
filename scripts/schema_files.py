"""Derive Core's embedded schema files from the migration inputs (no live database)."""
import argparse
from contextlib import closing
from dataclasses import dataclass
from graphlib import CycleError, TopologicalSorter
import json
from pathlib import Path
import re
import sqlite3
import subprocess

ROOT = Path(__file__).resolve().parents[1]
NUMBERED = re.compile(r'(\d{4})_([a-z0-9_]+)')
NEXT = re.compile(r'next_([a-z0-9_]+)')
NAMES = 'src/storage/migration_names.rs'
EXECUTOR = 'src/storage/migration_executor.rs'
CURRENT = 'src/storage/current.sql'
HISTORICAL = 'src/storage/historical_migration_impact.json'
LEDGER = 'INSERT INTO schema_migration(version,name) VALUES({},\'{}\');\nPRAGMA user_version={};\n'


def git(root, *args):
    return subprocess.check_output(['git', '-C', str(root), *args]).decode('utf-8')


@dataclass(frozen=True)
class Migration:
    version: int
    name: str
    path: str
    metadata: dict

    @property
    def pending(self):
        return NEXT.fullmatch(self.name) is not None

    @property
    def landed_name(self):
        return f'{self.version:04d}_{self.name[5:]}' if self.pending else self.name

    def sql(self, read, name=None):
        sql = read(self.path)
        if not self.pending:
            return sql
        return sql.rstrip() + '\n\n' + LEDGER.format(self.version, name or self.name, self.version)


def inventory(root, paths, read, base=None, head='HEAD'):
    """Keep commit-of-addition order and the same-commit provisional-order tie breaker."""
    numbered, pending, slugs, metadata_paths = {}, [], set(), set()
    historical = json.loads(read(HISTORICAL)) if HISTORICAL in paths else {}
    for path in sorted(paths):
        file = Path(path)
        if file.parent.as_posix() != 'migrations' or file.suffix != '.sql':
            continue
        numbered_match, next_match = NUMBERED.fullmatch(file.stem), NEXT.fullmatch(file.stem)
        if not numbered_match and not next_match:
            raise ValueError(f'unrecognized migration file: {path}')
        slug = numbered_match[2] if numbered_match else next_match[1]
        if slug in slugs:
            raise ValueError(f'duplicate migration slug: {slug}')
        slugs.add(slug)
        meta_path = file.with_suffix('.json').as_posix()
        metadata_paths.add(meta_path)
        meta = json.loads(read(meta_path)) if meta_path in paths else {}
        if file.stem in historical:
            if meta:
                raise ValueError(f'{path}: duplicate historical migration metadata')
            meta = {'foreign_keys': historical.pop(file.stem)}
        if not isinstance(meta, dict) or meta.keys() - {'foreign_keys', 'order', 'fresh_sql'}:
            raise ValueError(f'{meta_path}: unexpected migration metadata')
        order = meta.get('order', 0)
        if type(order) is not int or order < 0:
            raise ValueError(f'{meta_path}: order must be a nonnegative integer')
        impact = meta.get('foreign_keys')
        if 'foreign_keys' in meta and not (impact == 'index-only' or isinstance(impact, list) and impact
                                           and all(isinstance(t, str) and re.fullmatch(r'[a-z0-9_]+', t) for t in impact)):
            raise ValueError(f'{meta_path}: foreign_keys must be index-only or a nonempty table list')
        if 'fresh_sql' in meta and not isinstance(meta['fresh_sql'], str):
            raise ValueError(f'{meta_path}: fresh_sql must be SQL text (empty for no fresh change)')
        if numbered_match:
            version = int(numbered_match[1])
            if version in numbered:
                raise ValueError(f'{path} collides with {numbered[version].path}')
            numbered[version] = Migration(version, file.stem, path, meta)
        else:
            if re.search(r'^\s*(?:INSERT\s+INTO\s+schema_migration\b|PRAGMA\s+user_version\b)',
                         read(path), re.IGNORECASE | re.MULTILINE):
                raise ValueError(f'{path}: omit generated ledger and user_version statements')
            pending.append((slug, path, meta))
    if historical:
        raise ValueError('historical integrity metadata without matching migrations')
    orphans = {path for path in paths if re.fullmatch(r'migrations/[^/]+\.json', path)} - metadata_paths
    if orphans:
        raise ValueError(f'migration metadata without SQL: {", ".join(sorted(orphans))}')
    if not numbered or sorted(numbered) != list(range(1, len(numbered) + 1)):
        raise ValueError('numbered migrations must be contiguous from 1')
    result = [numbered[i] for i in sorted(numbered)]
    if pending:
        revisions = f'{base}..{head}' if base else head
        positions = {sha: i for i, sha in enumerate(git(root, 'rev-list', '--reverse', revisions).splitlines())}
        keys = []
        for slug, path, meta in pending:
            additions = git(root, 'log', '--format=%H', '--diff-filter=A', revisions, '--', path).splitlines()
            if not additions or additions[-1] not in positions:
                raise ValueError(f'{path}: commit the new migration and use a checkout with its history')
            keys.append((positions[additions[-1]], meta.get('order', 0), slug, path, meta))
        for _, _, slug, path, meta in sorted(keys):
            result.append(Migration(len(result) + 1, f'next_{slug}', path, meta))
    return result


def repository_inventory(root=ROOT):
    paths = repository_files(root)
    return inventory(root, paths, lambda path: (root / path).read_text(encoding='utf-8'))


def rust_files(migrations, preview):
    names = ['// Generated by scripts/schema_files.py. Do not edit.',
             'pub(crate) const MIGRATION_NAMES: &[(i64, &str)] = &[']
    executor = [names[0], 'pub(super) const MIGRATIONS: &[Migration] = &[']
    for m in migrations:
        name = m.name if preview else m.landed_name
        names.append(f'    ({m.version}, "{name}"),')
        if m.version == 1:
            continue  # Historical schema 1 is bootstrap-only.
        path = (f'"{name}.sql"' if preview and m.pending else
                f'concat!(env!("CARGO_MANIFEST_DIR"), "/migrations/{name}.sql")')
        impact = m.metadata.get('foreign_keys')
        if impact == 'index-only':
            impact = 'Some(Impact::IndexOnly)'
        elif impact:
            tables = ', '.join(f'"{table}"' for table in impact)
            line = f'        foreign_keys: Some(Impact::Tables(&[{tables}])),'
            impact = f'Some(Impact::Tables(&[{tables}]))' if len(line) <= 100 else (
                'Some(Impact::Tables(&[\n' + ''.join(f'            "{t}",\n' for t in m.metadata['foreign_keys']) + '        ]))')
        else:
            impact = 'None'
        executor += ['    Migration {', f'        version: {m.version},',
                     f'        sql: include_str!({path}),', f'        foreign_keys: {impact},', '    },']
    return {NAMES: '\n'.join(names + ['];', '']), EXECUTOR: '\n'.join(executor + ['];', ''])}


def ident(name):
    return '"' + name.replace('"', '""') + '"'


def seed_statements(db, tables):
    """Resolve row dependencies using SQLite's parent affinity and collation."""
    columns = {t: db.execute(f'PRAGMA table_xinfo({ident(t)})').fetchall() for t in tables}
    ordinal = '_shellboy_seed_ordinal'
    while any(ordinal.casefold() == row[1].casefold() for fields in columns.values() for row in fields):
        ordinal += '_'
    key = ident(ordinal)
    rows, statements = {}, {}
    for table, fields in columns.items():
        writable = [ident(row[1]) for row in fields if row[6] == 0]
        cols = ','.join(writable)
        rows[table.casefold()] = (table, f'SELECT *,row_number() OVER (ORDER BY {cols}) AS {key} FROM {ident(table)}')
        if table == 'schema_migration':
            writable = ['version', 'name']  # applied_at is assigned on actual bootstrap.
            cols = ','.join(writable)
        quoted = ','.join(f"CASE WHEN typeof({field})='text' AND instr({field},char(0))>0 "
                          f"THEN 'CAST(' || quote(CAST({field} AS BLOB)) || ' AS TEXT)' "
                          f"ELSE quote({field}) END" for field in writable)
        for index, *values in db.execute(f'SELECT {key},{quoted} FROM ({rows[table.casefold()][1]}) ORDER BY {key}'):
            statements[table, index] = f'INSERT INTO {ident(table)}({cols}) VALUES({",".join(values)});'

    graph = TopologicalSorter({row: () for row in statements})
    for table in tables:
        foreign_keys = {}
        for fk, seq, parent, child_col, parent_col, *_ in db.execute(f'PRAGMA foreign_key_list({ident(table)})'):
            actual_parent, parent_rows = rows[parent.casefold()]
            if parent_col is None:
                parent_col = sorted((row[5], row[1]) for row in columns[actual_parent] if row[5])[seq][1]
            foreign_keys.setdefault((fk, actual_parent, parent_rows), []).append(
                f'p.{ident(parent_col)}=+c.{ident(child_col)}')
        for (_, parent, parent_rows), terms in foreign_keys.items():
            child_rows = rows[table.casefold()][1]
            matches = db.execute(f'SELECT c.{key},p.{key} FROM ({child_rows}) c JOIN ({parent_rows}) p ON '
                                 + ' AND '.join(terms) + f' ORDER BY c.{key},p.{key}')
            for child, parent_row in matches:
                if (table, child) != (parent, parent_row):
                    graph.add((table, child), (parent, parent_row))
    try:
        return [statements[row] for row in graph.static_order()]
    except CycleError as error:
        raise ValueError('fresh seed rows have cyclic foreign keys') from error


def validate_snapshot(snapshot, expected):
    with closing(sqlite3.connect(':memory:')) as db:
        db.executescript('PRAGMA foreign_keys=ON;\nBEGIN IMMEDIATE;\n' + snapshot)
        if not db.in_transaction or db.execute('PRAGMA foreign_keys').fetchone() != (1,):
            raise ValueError('bootstrap changed its transaction or foreign key policy')
        if db.execute('PRAGMA user_version').fetchone() != (len(expected),) or (
                db.execute('SELECT version,name FROM schema_migration ORDER BY version').fetchall() != expected):
            raise ValueError('bootstrap ledger disagrees with the migration inventory')
        db.commit()


def render_snapshot(migrations, read, preview, snapshot):
    landed = [m for m in migrations if not m.pending]
    pending = [m for m in migrations if m.pending]
    if not pending:
        return snapshot
    with closing(sqlite3.connect(':memory:')) as db:
        db.executescript(snapshot)
        version, = db.execute('PRAGMA user_version').fetchone()
        ledger = db.execute('SELECT version,name FROM schema_migration ORDER BY version').fetchall()
        if version != len(landed) or ledger != [(m.version, m.name) for m in landed]:
            raise ValueError('base snapshot ledger disagrees with shipped migrations')
        for m in pending:
            name = m.name if preview else m.landed_name
            fresh_sql = m.metadata['fresh_sql'] if 'fresh_sql' in m.metadata else read(m.path)
            db.executescript(fresh_sql + '\n' + LEDGER.format(m.version, name, m.version))
        expected = [(m.version, m.name if preview else m.landed_name) for m in migrations]
        if db.execute('SELECT version,name FROM schema_migration ORDER BY version').fetchall() != expected:
            raise ValueError('fresh SQL changed the generated migration ledger')
        if db.execute('PRAGMA foreign_key_check').fetchone():
            raise ValueError('generated bootstrap has a foreign key violation')
        objects = db.execute("SELECT type,name,sql FROM sqlite_schema WHERE sql IS NOT NULL "
                             "AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY rowid").fetchall()
        tables = [name for kind, name, _ in objects if kind == 'table']
        lines = ['-- Generated by scripts/schema_files.py. Do not edit.']
        ddl = [sql + ';' for kind, _, sql in objects if kind in ('table', 'index')]
        lines.extend(ddl)
        lines.extend(seed_statements(db, tables))
        lines.extend(sql + ';' for kind, _, sql in objects if kind not in ('table', 'index'))
        lines.append(f'PRAGMA user_version={len(migrations)};')
        rendered = '\n'.join(lines) + '\n'
    validate_snapshot(rendered, expected)
    return rendered


def generate(migrations, read, snapshot, preview=False):
    outputs = rust_files(migrations, preview)
    outputs[CURRENT] = render_snapshot(migrations, read, preview, snapshot)
    return outputs


def paths_at(root, ref, *paths):
    return set(git(root, 'ls-tree', '-r', '-z', '--name-only', ref, '--', *paths).rstrip('\0').split('\0')) - {''}


def read_at(root, ref, path):
    return git(root, 'show', f'{ref}:{path}')


def batch_inputs(root, paths, read, base, head='HEAD'):
    """Only pending files may extend the immutable migration prefix from base."""
    base_paths = paths_at(root, base, 'migrations')
    current_paths = {p for p in paths if p.startswith('migrations/') and not p.startswith('migrations/next_')}
    if current_paths != base_paths:
        raise ValueError('numbered migration paths differ from landing base; add next_ inputs only')
    for path in sorted(base_paths):
        if read(path) != read_at(root, base, path):
            raise ValueError(f'shipped migration input changed: {path}')
    if HISTORICAL in paths_at(root, base, HISTORICAL):
        if HISTORICAL not in paths or read(HISTORICAL) != read_at(root, base, HISTORICAL):
            raise ValueError('shipped historical integrity metadata changed')
    elif HISTORICAL in paths and any(p.startswith('migrations/next_') for p in paths):
        raise ValueError('land historical metadata cutover separately from migration inputs')
    migrations = inventory(root, paths, read, base, head)
    return migrations, read_at(root, base, CURRENT)


def numbered_output(root, paths, read, base, head='HEAD'):
    """Verify an already-materialized landing by reconstructing its parent batch."""
    parent = f'{head}^'
    parent_paths = paths_at(root, parent, 'migrations', HISTORICAL)
    parent_read = lambda path: read_at(root, parent, path)
    migrations, snapshot = batch_inputs(root, parent_paths, parent_read, base, parent)
    if not any(m.pending for m in migrations):
        raise ValueError('numbered output has no parent batch of next_ inputs')
    if (HISTORICAL in paths) != (HISTORICAL in parent_paths) or (
            HISTORICAL in paths and read(HISTORICAL) != parent_read(HISTORICAL)):
        raise ValueError('historical integrity metadata differs from the parent batch')
    expected_inputs, expected_outputs = landing_outputs(migrations, parent_read, snapshot, parent_paths)
    if set(expected_inputs) != {p for p in paths if p.startswith('migrations/')}:
        raise ValueError('numbered paths do not match the parent batch')
    for path, contents in (expected_inputs | expected_outputs).items():
        if read(path) != contents:
            raise ValueError(f'{path} differs from generated landing output')


def landing_outputs(migrations, read, snapshot, paths):
    """Return exact input bytes under final names, then derived build files."""
    renames = {m.name: m.landed_name for m in migrations if m.pending}
    def rewrite(text):
        for old, new in renames.items():
            text = re.sub(r'(?<!\w)' + old + r'(?!\w)', new, text)
        return text

    rewritten = [Migration(m.version, m.name, m.path,
                 json.loads(rewrite(json.dumps(m.metadata)))) if m.pending else m for m in migrations]
    def body(path):
        return rewrite(read(path))

    inputs = {}
    for m in rewritten:
        inputs[f'migrations/{m.landed_name}.sql'] = m.sql(body, m.landed_name) if m.pending else read(m.path)
        meta_path = str(Path(m.path).with_suffix('.json').as_posix())
        if meta_path in paths:
            inputs[f'migrations/{m.landed_name}.json'] = body(meta_path) if m.pending else read(meta_path)
    return inputs, generate(rewritten, body, snapshot)


def repository_files(root):
    paths = {path.relative_to(root).as_posix() for path in (root / 'migrations').iterdir() if path.is_file()}
    return paths | ({HISTORICAL} if (root / HISTORICAL).is_file() else set())


def review_base(root):
    return git(root, 'merge-base', 'HEAD', 'origin/main').strip()


def cargo_history_dependencies(root):
    # Worktree HEAD and shared refs together determine both the base and the
    # commit-of-addition order, even when a rebase leaves every SQL byte intact.
    for name in ('HEAD', 'refs', 'packed-refs', 'reftable', 'shallow'):
        path = Path(git(root, 'rev-parse', '--path-format=absolute', '--git-path', name).strip())
        if path.exists():
            print(f'cargo:rerun-if-changed={path}')


@dataclass(frozen=True)
class SchemaPlan:
    pending: tuple
    renames: tuple
    landing: dict
    preview: dict


def validated_plan(root, paths, read, base, preview=False):
    migration_paths = {p for p in paths if p.startswith('migrations/')}
    if not any(path.startswith('migrations/next_') for path in migration_paths) and (
            migration_paths != paths_at(root, base, 'migrations')):
        numbered_output(root, paths, read, base)
        return SchemaPlan((), (), {}, {})
    migrations, snapshot = batch_inputs(root, paths, read, base)
    if read(CURRENT) != snapshot:
        raise ValueError(f'{CURRENT} differs from the landed snapshot')
    for path, text in rust_files([m for m in migrations if not m.pending], False).items():
        if read(path) != text:
            raise ValueError(f'{path} differs from generated output')
    pending = tuple(m for m in migrations if m.pending)
    if not pending:
        return SchemaPlan((), (), {}, {})
    if preview:
        outputs = generate(migrations, read, snapshot, preview=True)
        outputs.update({m.path: m.sql(read) for m in pending})
        return SchemaPlan(pending, (), {}, outputs)
    inputs, outputs = landing_outputs(migrations, read, snapshot, paths)
    renames = tuple((f'migrations/{m.name}{suffix}', f'migrations/{m.landed_name}{suffix}')
                    for m in pending for suffix in ('.sql', '.json') if f'migrations/{m.name}{suffix}' in paths)
    return SchemaPlan(pending, renames, outputs | {old: inputs[new] for old, new in renames}, {})


def verify_or_preview(root, base, output=None):
    read = lambda name: (root / name).read_bytes().decode('utf-8')
    plan = validated_plan(root, repository_files(root), read, base, preview=True)
    if output is not None and plan.preview:
        output.mkdir(parents=True, exist_ok=True)
        for name, text in plan.preview.items():
            (output / Path(name).name).write_text(text, encoding='utf-8', newline='\n')


def current_sql(root=ROOT):
    paths = repository_files(root)
    read = lambda name: (root / name).read_bytes().decode('utf-8')
    if not any(path.startswith('migrations/next_') for path in paths):
        return read(CURRENT)
    return validated_plan(root, paths, read, review_base(root), preview=True).preview[CURRENT]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cargo', action='store_true', help='emit Cargo history dependencies')
    parser.add_argument('--base', help='numbered landing base (default: merge base with origin/main)')
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument('--check', action='store_true', help='verify the tracked artifacts against the base')
    mode.add_argument('--preview', type=Path, help='generate one Cargo preview from current contents')
    args = parser.parse_args()
    try:
        if args.cargo:
            cargo_history_dependencies(ROOT)
        verify_or_preview(ROOT, args.base or review_base(ROOT), args.preview)
    except (OSError, ValueError, sqlite3.Error, subprocess.CalledProcessError) as error:
        parser.exit(1, f'schema-files: {error}\n')


if __name__ == '__main__':
    main()
