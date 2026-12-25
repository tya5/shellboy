"""Derive Core's embedded schema files from the migration inputs (no live database)."""
import argparse
from contextlib import closing
from dataclasses import dataclass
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
        return sql + '\n' + LEDGER.format(self.version, name or self.name, self.version)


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
        if not isinstance(meta, dict) or meta.keys() - {'foreign_keys', 'order', 'fresh_sql', 'upgrade_reads'}:
            raise ValueError(f'{meta_path}: unexpected migration metadata')
        reads = meta.get('upgrade_reads')
        if 'upgrade_reads' in meta and not (isinstance(reads, dict) and reads and all(
                isinstance(t, str) and isinstance(why, str) and why.strip() for t, why in reads.items())):
            raise ValueError(f'{meta_path}: upgrade_reads must map each table to a nonempty reason')
        order = meta.get('order', 0)
        if type(order) is not int or order < 0:
            raise ValueError(f'{meta_path}: order must be a nonnegative integer')
        impact = meta.get('foreign_keys')
        if 'foreign_keys' in meta and not (impact == 'index-only' or isinstance(impact, list) and impact
                                           and all(isinstance(t, str) and re.fullmatch(r'[a-z0-9_]+', t) for t in impact)):
            raise ValueError(f'{meta_path}: foreign_keys must be index-only or a nonempty table list')
        if 'fresh_sql' in meta and not isinstance(meta['fresh_sql'], str):
            raise ValueError(f'{meta_path}: fresh_sql must be SQL text')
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


def replayed(sql, expected=None):
    """Run `sql` on an empty in-memory database the way Core bootstraps one; return the open database.

    The policy is Core's: one transaction, foreign keys on, and no statement that changes either.
    `expected` is the ledger the result must hold (version, name rows; user_version is the last version).
    """
    db = sqlite3.connect(':memory:')
    try:
        db.execute('PRAGMA foreign_keys=ON')
        started = False

        def bootstrap_policy(action, arg, value, *_):
            nonlocal started
            if action == sqlite3.SQLITE_TRANSACTION:
                if arg != 'BEGIN' or started:
                    return sqlite3.SQLITE_DENY
                started = True
            if (action == sqlite3.SQLITE_PRAGMA and value is not None
                    and arg.casefold() in ('foreign_keys', 'defer_foreign_keys')):
                return sqlite3.SQLITE_DENY
            return sqlite3.SQLITE_OK

        db.set_authorizer(bootstrap_policy)
        db.executescript('BEGIN IMMEDIATE;\n' + sql)
        db.set_authorizer(None)
        if not db.in_transaction or db.execute('PRAGMA foreign_keys').fetchone() != (1,):
            raise ValueError('bootstrap changed its transaction or foreign key policy')
        if expected is not None and (db.execute('PRAGMA user_version').fetchone() != (len(expected),) or (
                db.execute('SELECT version,name FROM schema_migration ORDER BY version').fetchall() != expected)):
            raise ValueError('bootstrap ledger disagrees with the migration inventory')
        db.commit()
    except BaseException:
        db.close()
        raise
    return db


def user_tables(db):
    return [name for (name,) in db.execute(
        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY rowid")]


def quoted(name):
    return '"' + name.replace('"', '""') + '"'


# The bootstrap stamps these itself (a clock default), so they are neither written nor compared.
STAMPED = {('schema_migration', 'applied_at')}


def row_columns(db, table):
    """The columns whose values a bootstrap takes from the file: not generated, not stamped."""
    return [row[1] for row in db.execute(f'PRAGMA table_xinfo({quoted(table)})')
            if row[6] in (0, 1) and (table, row[1]) not in STAMPED]


def state(db):
    """Everything a bootstrap produces: object text, column layout, rows and user_version."""
    objects = db.execute("SELECT type,name,tbl_name,sql FROM sqlite_master "
                         "WHERE name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY type,name").fetchall()
    columns = {table: db.execute(f'PRAGMA table_xinfo({quoted(table)})').fetchall() for table in user_tables(db)}
    rows = {table: sorted(db.execute('SELECT ' + ','.join(quoted(c) for c in row_columns(db, table))
                                     + f' FROM {quoted(table)}').fetchall(), key=repr)
            for table in user_tables(db)}
    return objects, columns, rows, db.execute('PRAGMA user_version').fetchone()


def final_shape(db):
    """Write the schema as it stands: every table with all its columns, the indexes, the seed rows,
    then the triggers, then `user_version`. SQLite keeps each object's text with later
    `ALTER TABLE ... ADD COLUMN` and renames already applied, so nothing is replayed at bootstrap.
    Indexes come first because a foreign key needs its parent's unique index; rows go in before the
    triggers exist so they are not counted twice. One INSERT per table, parents first: a table's own
    rows may refer to each other, and rows of different tables that refer to each other need
    foreign keys that are DEFERRABLE INITIALLY DEFERRED."""
    objects = db.execute("SELECT type,name,sql FROM sqlite_master WHERE sql IS NOT NULL "
                         "AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY rowid").fetchall()
    tables = [(name, sql) for kind, name, sql in objects if kind == 'table']
    parents = {name: {row[2] for row in db.execute(f'PRAGMA foreign_key_list({quoted(name)})')} - {name}
               for name, _ in tables}
    order, placed = [], set()
    while len(order) < len(tables):
        ready = [name for name, _ in tables if name not in placed and parents[name] <= placed | {None}]
        # A foreign key cycle between tables has no parent-first order: keep creation order for the rest.
        ready = ready or [name for name, _ in tables if name not in placed][:1]
        for name in ready:
            order.append(name)
            placed.add(name)
    parts = ['-- Generated by scripts/schema_files.py from the migration inputs. Do not edit.\n'
             '-- The current schema in its final shape: tables, indexes, seed rows, triggers, user_version.\n\n']
    parts.extend(sql + ';\n\n' for _, sql in tables)
    parts.extend(sql + ';\n' for kind, _, sql in objects if kind == 'index')
    parts.append('\n')
    for name in order:
        columns = row_columns(db, name)
        key = ','.join(quoted(c) for c in columns)
        pk = [row[1] for row in sorted(db.execute(f'PRAGMA table_info({quoted(name)})'), key=lambda r: r[5]) if row[5]]
        without_rowid = db.execute('SELECT wr FROM pragma_table_list WHERE name=?', (name,)).fetchone()[0]
        sort = ','.join(quoted(c) for c in pk) if without_rowid else 'rowid'
        values = db.execute('SELECT ' + ','.join(f'quote({quoted(c)})' for c in columns)
                            + f' FROM {quoted(name)} ORDER BY {sort}').fetchall()
        if values:
            parts.append(f'INSERT INTO {quoted(name)}({key}) VALUES\n'
                         + ',\n'.join('(' + ','.join(row) + ')' for row in values) + ';\n\n')
    for wanted in ('trigger', 'view'):
        parts.extend(sql + ';\n' for kind, _, sql in objects if kind == wanted)
    parts.append(f'\nPRAGMA user_version={db.execute("PRAGMA user_version").fetchone()[0]};\n')
    return ''.join(parts)


def validate_snapshot(snapshot, expected):
    replayed(snapshot, expected).close()


def render_snapshot(migrations, read, preview, snapshot):
    """The current schema after the landed migrations and the pending ones, in its final shape.

    `snapshot` is the schema file of the landing base, in any form that runs: pending migrations are
    run on it in order (their fresh form) and the result is written out as `final_shape`. The file is
    checked to bootstrap to exactly the replay's state before it is returned.
    """
    parts = [snapshot]
    for m in migrations:
        if m.pending:
            name = m.name if preview else m.landed_name
            body = m.metadata['fresh_sql'] if 'fresh_sql' in m.metadata else read(m.path)
            parts.extend(('\n', body, '\n', LEDGER.format(m.version, name, m.version)))
    expected = [(m.version, m.name if preview else m.landed_name) for m in migrations]
    with closing(replayed(''.join(parts), expected)) as replay:
        rendered = final_shape(replay)
        try:
            written = replayed(rendered, expected)
        except sqlite3.Error as error:
            raise ValueError(f'the final shape of the schema does not bootstrap: {error}. Seed rows of different '
                             'tables that refer to each other need foreign keys that are DEFERRABLE INITIALLY '
                             'DEFERRED') from error
        with closing(written):
            if state(written) != state(replay):
                raise ValueError(f'{CURRENT} in final shape does not bootstrap to the state of the migration replay')
        return rendered


# Upgrade reads (#727): a pending migration that reads existing rows of an existing table must say why
# in `upgrade_reads`. SQLite itself parses each statement: the gate runs it on an in-memory copy of the
# schema before the migration and marks tables from the actions SQLite's authorizer reports, including
# actions coded from triggers. It never looks at data or query plans; the reason carries the judgement.
ACTIONS = {sqlite3.SQLITE_INSERT: 'INSERT', sqlite3.SQLITE_UPDATE: 'UPDATE', sqlite3.SQLITE_DELETE: 'DELETE',
           sqlite3.SQLITE_READ: 'SELECT', sqlite3.SQLITE_DROP_TABLE: 'DROP TABLE'}
SECOND_ARGUMENT = {sqlite3.SQLITE_CREATE_INDEX: 'CREATE INDEX', sqlite3.SQLITE_ALTER_TABLE: 'ALTER TABLE'}
REFUSED = {sqlite3.SQLITE_REINDEX: 'REINDEX', sqlite3.SQLITE_ANALYZE: 'ANALYZE'}
INTERNAL = re.compile(r'sqlite_(?:master|temp_master|schema|temp_schema|stat\d*)$')


def statements(sql):
    """Yield the script's statements as SQLite completes them, trigger bodies included."""
    pending = ''
    for piece in sql.split(';'):
        pending += piece + ';'
        if sqlite3.complete_statement(pending):
            if pending.strip(' \t\r\n;'):
                yield pending
            pending = ''
    if pending[:-1].strip():
        yield pending[:-1]  # SQLite reports the unfinished statement when it runs


def upgrade_reads(schema_sql, migration_sql):
    """Map each existing table the migration touches row by row to what touches it.

    Returns (marked, triggers): marked maps a table (or `PRAGMA name`) to its action kinds, and
    triggers maps a table to the existing triggers whose coded actions touched it or that its write fired.
    """
    marked, triggers = {}, {}
    with closing(sqlite3.connect(':memory:', isolation_level=None)) as db:
        db.executescript(schema_sql)
        existing = {name for (name,) in db.execute("SELECT name FROM sqlite_master WHERE type='table'")}
        for statement in statements(migration_sql):
            seen = []
            # The fifth authorizer argument names a trigger, a view or a CTE; only a trigger is coded apart.
            trigger_names = {name for (name,) in db.execute("SELECT name FROM sqlite_master WHERE type='trigger'")}

            def authorize(action, first, second, _database, trigger):
                seen.append((action, first, second, trigger))
                return sqlite3.SQLITE_OK

            db.set_authorizer(authorize)
            try:
                db.execute(statement)
            except sqlite3.Error as error:
                raise ValueError(f'migration statement fails on the schema before it: {statement.strip()}: {error}') from None
            finally:
                db.set_authorizer(None)
            seen = [(action, first, second, inner if inner in trigger_names else None)
                    for action, first, second, inner in seen]
            fired = sorted({trigger for *_, trigger in seen if trigger})
            # SQLite authorizes building a new index as a REINDEX of it; only a REINDEX statement is refused.
            builds_index = any(action == sqlite3.SQLITE_CREATE_INDEX for action, *_ in seen)
            # ALTER TABLE checks existing rows with an internal PRAGMA; only a PRAGMA statement is marked.
            alters = any(action == sqlite3.SQLITE_ALTER_TABLE for action, *_ in seen)
            for action, first, second, trigger in seen:
                if action == sqlite3.SQLITE_REINDEX and builds_index:
                    continue
                if action in REFUSED:
                    raise ValueError(f'forward migrations may not run {REFUSED[action]}: {statement.strip()}')
                if action == sqlite3.SQLITE_ATTACH and not first:
                    raise ValueError(f'forward migrations may not run VACUUM: {statement.strip()}')
                if action == sqlite3.SQLITE_PRAGMA:
                    if alters:
                        continue
                    kind, table = 'PRAGMA', f'PRAGMA {first}'
                elif action in ACTIONS:
                    kind, table = ACTIONS[action], first
                elif action in SECOND_ARGUMENT:
                    kind, table = SECOND_ARGUMENT[action], second
                else:
                    continue
                if not table.startswith('PRAGMA ') and (table not in existing or INTERNAL.match(table)):
                    continue
                kinds = marked.setdefault(table, [])
                if kind not in kinds:
                    kinds.append(kind)
                names = {trigger} if trigger else set(fired) if action != sqlite3.SQLITE_READ else set()
                if names:
                    triggers[table] = sorted(set(triggers.get(table, [])) | names)
    return marked, triggers


def check_upgrade_reads(migration, schema_sql, read):
    """Return the schema after the migration; fail on an undeclared or stale table."""
    sql = read(migration.path)
    marked, triggers = upgrade_reads(schema_sql, sql)
    declared = migration.metadata.get('upgrade_reads', {})
    meta = Path(migration.path).with_suffix('.json').as_posix()
    for table in sorted(marked.keys() - declared.keys()):
        fired = f'; with the existing triggers {", ".join(triggers[table])}' if triggers.get(table) else ''
        raise ValueError(
            f'{migration.path} reads existing rows of {table} ({", ".join(marked[table])}{fired}). Declare '
            f'"upgrade_reads": {{"{table}": "..."}} in {meta}: why the read is bounded by live work, or '
            f'which read (file:line) needs it before ready and why no existing index serves that read')
    for table in sorted(declared.keys() - marked.keys()):
        raise ValueError(f'{meta} declares upgrade_reads for {table}, but the migration reads no existing rows of it')
    return schema_sql + '\n' + sql


def check_pending_reads(migrations, read, snapshot):
    schema = snapshot
    for m in migrations:
        if m.pending:
            schema = check_upgrade_reads(m, schema, read)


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
    inputs = {}
    for m in migrations:
        inputs[f'migrations/{m.landed_name}.sql'] = m.sql(read, m.landed_name)
        meta_path = Path(m.path).with_suffix('.json').as_posix()
        if meta_path in paths:
            inputs[f'migrations/{m.landed_name}.json'] = read(meta_path)
    return inputs, generate(migrations, read, snapshot)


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
    # The landed file is the final shape of the base schema. A base written before the final shape
    # was generated passes once, as the file that is its final shape; after that it is byte-identical.
    if read(CURRENT) != render_snapshot([m for m in migrations if not m.pending], read, False, snapshot):
        raise ValueError(f'{CURRENT} is not the final shape of the landed schema')
    for path, text in rust_files([m for m in migrations if not m.pending], False).items():
        if read(path) != text:
            raise ValueError(f'{path} differs from generated output')
    pending = tuple(m for m in migrations if m.pending)
    if not pending:
        return SchemaPlan((), (), {}, {})
    check_pending_reads(migrations, read, snapshot)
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
