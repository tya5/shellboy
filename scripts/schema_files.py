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
BOOTSTRAP = 'src/storage/bootstrap_checkpoint.sql'
PREVIEW = 'src/storage/.schema-preview'
LEDGER = 'INSERT INTO schema_migration(version,name) VALUES({},\'{}\');\nPRAGMA user_version={};\n'


def git(root, *args):
    return subprocess.check_output(['git', '-C', str(root), *args], encoding='utf-8')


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


def inventory(root, paths, read, base=None):
    """Keep commit-of-addition order and the same-commit provisional-order tie breaker."""
    numbered, pending, slugs, metadata_paths = {}, [], set(), set()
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
    orphans = {path for path in paths if re.fullmatch(r'migrations/[^/]+\.json', path)} - metadata_paths
    if orphans:
        raise ValueError(f'migration metadata without SQL: {", ".join(sorted(orphans))}')
    if not numbered or sorted(numbered) != list(range(1, len(numbered) + 1)):
        raise ValueError('numbered migrations must be contiguous from 1')
    result = [numbered[i] for i in sorted(numbered)]
    if pending:
        revisions = f'{base}..HEAD' if base else 'HEAD'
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
    paths = {path.relative_to(root).as_posix() for path in (root / 'migrations').iterdir() if path.is_file()}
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
        path = (f'.schema-preview/{name}.sql' if preview and m.pending else f'../../migrations/{name}.sql')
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
                     f'        sql: include_str!("{path}"),', f'        foreign_keys: {impact},', '    },']
    return {NAMES: '\n'.join(names + ['];', '']), EXECUTOR: '\n'.join(executor + ['];', ''])}


def ident(name):
    return '"' + name.replace('"', '""') + '"'


def render_snapshot(migrations, read, preview):
    with closing(sqlite3.connect(':memory:')) as db:
        db.executescript(read(BOOTSTRAP))
        anchor, = db.execute('PRAGMA user_version').fetchone()
        ledger = db.execute('SELECT version,name FROM schema_migration ORDER BY version').fetchall()
        if not anchor or ledger != [(m.version, m.name) for m in migrations[:anchor]] or len(ledger) != anchor:
            raise ValueError('bootstrap checkpoint ledger disagrees with shipped migrations')
        for m in migrations[anchor:]:
            name = m.name if preview else m.landed_name
            fresh_sql = m.metadata.get('fresh_sql')
            if fresh_sql is None and not m.pending:
                sql = read(m.path)
                footer = LEDGER.format(m.version, name, m.version)
                if not sql.endswith(footer):
                    raise ValueError(f'{m.path}: expected generated migration footer')
                fresh_sql = sql[:-len(footer)]
            if fresh_sql is None:
                fresh_sql = read(m.path)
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
        lines.extend(sql + ';' for kind, _, sql in objects if kind == 'table')
        for table in tables:
            if table == 'schema_migration':
                continue  # Preserve the applied_at default at actual bootstrap time.
            fields = [ident(row[1]) for row in db.execute(f'PRAGMA table_xinfo({ident(table)})') if row[6] == 0]
            cols = ','.join(fields)
            quoted = ','.join(f"CASE WHEN typeof({field})='text' AND instr({field},char(0))>0 "
                              f"THEN 'CAST(' || quote(CAST({field} AS BLOB)) || ' AS TEXT)' "
                              f"ELSE quote({field}) END" for field in fields)
            rows = db.execute(f'SELECT {quoted} FROM {ident(table)} ORDER BY {cols}').fetchall()
            lines.extend(f'INSERT INTO {ident(table)}({cols}) VALUES({",".join(row)});' for row in rows)
        lines.extend(sql + ';' for kind, _, sql in objects if kind != 'table')
        lines.extend(f'INSERT INTO schema_migration(version,name) VALUES({version},\'{name}\');'
                     for version, name in db.execute('SELECT version,name FROM schema_migration ORDER BY version'))
        lines.append(f'PRAGMA user_version={len(migrations)};')
        rendered = '\n'.join(lines) + '\n'
    return rendered


def generate(migrations, read, preview=False):
    outputs = rust_files(migrations, preview)
    outputs[CURRENT] = render_snapshot(migrations, read, preview)
    if preview:
        outputs.update({f'{PREVIEW}/{m.name}.sql': m.sql(read) for m in migrations if m.pending})
    return outputs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument('--check', action='store_true', help='require the tracked numbered artifacts to be current')
    mode.add_argument('--ci', action='store_true', help='check tracked artifacts and prepare any pending inputs')
    mode.add_argument('--prepare', action='store_true', help='materialize the artifacts for local/branch checks')
    args = parser.parse_args()
    read = lambda name: (ROOT / name).read_text(encoding='utf-8')
    try:
        migrations = repository_inventory()
        preview = any(m.pending for m in migrations)
        if preview and args.check:
            raise ValueError('unnumbered migrations present; use --prepare for branch checks')
        if args.check or args.ci:
            for name, text in generate([m for m in migrations if not m.pending], read).items():
                actual = git(ROOT, 'show', f'HEAD:{name}') if args.ci and preview else read(name)
                if actual != text:
                    raise ValueError(f'{name} differs from generated output')
        if args.prepare or (args.ci and preview):
            for name, text in generate(migrations, read, preview).items():
                path = ROOT / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding='utf-8', newline='\n')
    except (OSError, ValueError, sqlite3.Error, subprocess.CalledProcessError) as error:
        parser.exit(1, f'schema-files: {error}\n')


if __name__ == '__main__':
    main()
