"""Witness migration composition through landing and both SQLite paths."""
from contextlib import closing
import json
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
from schema_files import BOOTSTRAP, CURRENT, EXECUTOR, LEDGER, NAMES, generate, repository_inventory

SCRIPT = SCRIPTS / 'land-protocol.py'
SCHEMA = '''{
  "$id": "https://shellboy.dev/schema/protocol-v11.json",
  "definitions": {},
  "protocol_version": 11,
  "title": "Shellboy local RPC protocol v11"
}
'''
BOOTSTRAP_BODY = '''CREATE TABLE schema_migration(version INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE original(x);
CREATE INDEX original_x ON original(x);
'''


def write_bootstrap(root, write, read):
    seed = BOOTSTRAP_BODY + LEDGER.format(1, '0001_initial', 1)
    write(BOOTSTRAP, seed)
    write('migrations/0001_initial.sql', seed)
    for path, content in generate(repository_inventory(root), read).items():
        write(path, content)


class LandMigrationTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.git('init', '-q', '-b', 'main')
        for key, value in (('user.name', 'Test'), ('user.email', 'test@example.invalid'),
                           ('commit.gpgsign', 'false'), ('core.autocrlf', 'false')):
            self.git('config', key, value)
        self.write('src/protocol.rs', 'pub const PROTOCOL_VERSION: u32 = 11;\n')
        self.write('docs/reference/protocol.schema.json', SCHEMA)
        write_bootstrap(self.root, self.write, self.read)
        self.commit('base')
        self.git('switch', '-q', '-c', 'batch')

    def git(self, *args):
        return subprocess.run(['git', *args], cwd=self.root, check=True,
                              capture_output=True, text=True).stdout.strip()

    def write(self, name, text):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(text.encode('utf-8'))

    def read(self, name):
        return (self.root / name).read_text(encoding='utf-8')

    def commit(self, message):
        self.git('add', '-A')
        self.git('commit', '-q', '-m', message)

    def land(self):
        return subprocess.run([sys.executable, str(SCRIPT), 'main'], cwd=self.root,
                              capture_output=True, text=True, timeout=30)

    def migration(self, slug, sql, **metadata):
        self.write(f'migrations/next_{slug}.sql', sql)
        if metadata:
            self.write(f'migrations/next_{slug}.json', json.dumps(metadata) + '\n')

    def assert_rejected(self, reason):
        before = self.git('rev-parse', 'HEAD')
        result = self.land()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(reason, result.stderr)
        self.assertEqual(self.git('rev-parse', 'HEAD'), before)
        self.assertEqual(self.git('status', '--porcelain'), '')

    def test_independent_branches_land_in_commit_order_and_preserve_both_bootstraps(self):
        self.git('switch', '-q', '-c', 'first', 'main')
        self.migration('zeta', 'DROP INDEX original_x;\nCREATE TABLE zeta(y);\n',
                       fresh_sql='DROP INDEX original_x;\nCREATE TABLE zeta(y);\n'
                                 'INSERT INTO zeta VALUES(7);\n', foreign_keys='index-only')
        self.commit('first branch')
        self.git('switch', '-q', '-c', 'second', 'main')
        self.migration('alpha', 'CREATE TABLE alpha(z);\n')
        self.write('docs/alpha.md', 'Migration `next_alpha`.\n')
        self.commit('second branch')
        self.git('switch', '-q', 'batch')
        self.git('cherry-pick', 'first', 'second')
        self.assertEqual(self.git('diff', '--name-only', 'main', '--', 'src/storage'), '')
        preview = generate(repository_inventory(self.root), self.read, preview=True)
        with closing(sqlite3.connect(':memory:')) as db:
            db.executescript(preview[CURRENT])
            self.assertEqual(db.execute('SELECT name FROM schema_migration ORDER BY version').fetchall(),
                             [('0001_initial',), ('next_zeta',), ('next_alpha',)])
        result = self.land()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.git('log', '-1', '--format=%s'), 'Migrations 2-3')
        self.assertEqual(self.git('status', '--porcelain'), '')
        self.assertEqual(self.read('docs/alpha.md'), 'Migration `0003_alpha`.\n')
        self.assertIn('Some(Impact::IndexOnly)', self.read(EXECUTOR))
        with closing(sqlite3.connect(':memory:')) as fresh, closing(sqlite3.connect(':memory:')) as upgraded:
            fresh.executescript(self.read(CURRENT))
            upgraded.executescript(self.read(BOOTSTRAP) + 'INSERT INTO original VALUES(42);')
            for m in repository_inventory(self.root)[1:]:
                upgraded.executescript(m.sql(self.read))
            for db in (fresh, upgraded):
                self.assertEqual(db.execute('PRAGMA user_version').fetchone(), (3,))
                self.assertEqual(db.execute('SELECT name FROM schema_migration ORDER BY version').fetchall(),
                                 [('0001_initial',), ('0002_zeta',), ('0003_alpha',)])
                self.assertEqual(db.execute('PRAGMA index_list(original)').fetchall(), [])
                db.execute('INSERT INTO alpha VALUES(10)')
            self.assertEqual(fresh.execute('SELECT * FROM zeta').fetchall(), [(7,)])
            self.assertEqual(upgraded.execute('SELECT * FROM zeta').fetchall(), [])
            self.assertEqual(upgraded.execute('SELECT * FROM original').fetchall(), [(42,)])
        for path, content in generate(repository_inventory(self.root), self.read).items():
            self.assertEqual(self.read(path), content)
        result = self.land()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('nothing to do', result.stdout)

    def test_same_commit_preserves_explicit_tie_order_and_protocol_commit(self):
        self.write('docs/wire.md', '## Protocol next (#7)\n')
        self.migration('zeta', 'CREATE TABLE zeta(x);', order=1)
        self.migration('alpha', 'CREATE TABLE alpha(x);', order=2)
        self.commit('two migrations and wire')
        result = self.land()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.git('log', '-1', '--format=%s'), 'Protocol 12: #7 / Migrations 2-3')
        self.assertIn('(2, "0002_zeta")', self.read(NAMES))
        self.assertIn('(3, "0003_alpha")', self.read(NAMES))

    def test_collision_is_rejected_before_writing(self):
        self.write('migrations/0001_duplicate.sql', 'CREATE TABLE duplicate(x);')
        self.commit('collision')
        self.assert_rejected('collides with')

    def test_version_gap_is_rejected_before_writing(self):
        self.write('migrations/0003_gap.sql', 'CREATE TABLE gap(x);')
        self.commit('migration gap')
        self.assert_rejected('numbered migrations must be contiguous from 1')

    def test_half_numbered_batch_is_rejected_before_writing(self):
        self.write('migrations/0002_partial.sql', 'CREATE TABLE partial(x);')
        self.commit('manually numbered SQL without generated footer')
        self.assert_rejected('expected generated migration footer')

    def test_generated_drift_is_rejected_before_writing(self):
        self.write(CURRENT, self.read(CURRENT) + '-- hand edit\n')
        self.commit('hand edit')
        self.assert_rejected('stale or hand-edited')

    def test_invalid_fresh_sql_is_rejected_before_writing(self):
        self.migration('broken', 'CREATE TABLE sound(x);', fresh_sql='DROP TABLE missing;')
        self.commit('invalid fresh path')
        self.assert_rejected('no such table: missing')


if __name__ == '__main__':
    unittest.main()
