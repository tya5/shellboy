"""Witness migration composition through landing and both SQLite paths."""
from contextlib import closing
import json
from pathlib import Path
import sqlite3
import shutil
import subprocess
import sys
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
from schema_files import CURRENT, HISTORICAL, LEDGER, generate, render_snapshot, repository_inventory, verify_or_preview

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


def bootstrapped(text, refused):
    """Bootstrap `text` the way Core does; SQLite refuses any statement for which `refused(action, name)` holds."""
    db = sqlite3.connect(':memory:')
    db.execute('PRAGMA foreign_keys=ON')
    db.set_authorizer(lambda action, name, *_: sqlite3.SQLITE_DENY if refused(action, name) else sqlite3.SQLITE_OK)
    db.executescript('BEGIN IMMEDIATE;\n' + text)
    db.set_authorizer(None)
    db.commit()
    return db


def replays_history(action, _name):
    return action in (sqlite3.SQLITE_ALTER_TABLE, sqlite3.SQLITE_DROP_INDEX)


def changes_a_seed(action, name):
    return action in (sqlite3.SQLITE_UPDATE, sqlite3.SQLITE_DELETE) and name == 'seeds'


def write_bootstrap(root, write, read):
    seed = BOOTSTRAP_BODY + LEDGER.format(1, '0001_initial', 1)
    write(CURRENT, seed)
    write('migrations/0001_initial.sql', seed)
    for path, content in generate(repository_inventory(root), read, seed).items():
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

    def land(self, base='main'):
        return subprocess.run([sys.executable, str(SCRIPT), base], cwd=self.root,
                              capture_output=True, text=True, timeout=30)

    def migration(self, slug, sql, **metadata):
        self.write(f'migrations/next_{slug}.sql', sql)
        if metadata:
            self.write(f'migrations/next_{slug}.json', json.dumps(metadata) + '\n')

    def assert_rejected(self):
        before = self.git('rev-parse', 'HEAD')
        result = self.land()
        self.assertNotEqual(result.returncode, 0)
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
        preview = self.root / "build-preview"
        verify_or_preview(self.root, "main", preview)
        self.assertEqual(self.git("diff", "--name-only"), "")
        with closing(sqlite3.connect(':memory:')) as db:
            db.executescript((preview / "current.sql").read_text())
            self.assertEqual(db.execute('SELECT name FROM schema_migration ORDER BY version').fetchall(),
                             [('0001_initial',), ('next_zeta',), ('next_alpha',)])
        shutil.rmtree(preview)
        result = self.land()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.git('status', '--porcelain'), '')
        self.assertEqual(self.read('docs/alpha.md'), 'Migration `0003_alpha`.\n')
        with closing(sqlite3.connect(':memory:')) as fresh, closing(sqlite3.connect(':memory:')) as upgraded:
            fresh.executescript(self.read(CURRENT))
            upgraded.executescript(self.git('show', 'main:' + CURRENT) + '\n' + 'INSERT INTO original VALUES(42);')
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
        before = self.git('rev-parse', 'HEAD')
        result = self.land()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.git('rev-parse', 'HEAD'), before)
        self.assertEqual(self.git('status', '--porcelain'), '')

    def test_cargo_preview_follows_history_even_when_the_tree_is_identical(self):
        self.write('scripts/schema_files.py', (SCRIPTS / 'schema_files.py').read_text())
        self.git('update-ref', 'refs/remotes/origin/main', 'main')
        self.commit('schema preview entry point')
        fixture = self.git('rev-parse', 'HEAD')
        self.migration('zeta', 'CREATE TABLE zeta(x);')
        self.commit('zeta')
        zeta = self.git('rev-parse', 'HEAD')
        self.migration('alpha', 'CREATE TABLE alpha(x);')
        self.commit('alpha')
        alpha = self.git('rev-parse', 'HEAD')
        tree = self.git('rev-parse', 'HEAD^{tree}')
        self.git('switch', '-q', '-c', 'reverse', fixture)
        self.git('cherry-pick', alpha, zeta)
        reverse = self.git('rev-parse', 'HEAD')
        self.assertEqual(self.git('rev-parse', 'HEAD^{tree}'), tree)
        self.git('switch', '-q', 'batch')
        ref = self.git('rev-parse', '--symbolic-full-name', 'HEAD')
        refs = Path(self.git('rev-parse', '--path-format=absolute', '--git-path', 'refs'))
        with tempfile.TemporaryDirectory(dir=self.root) as output_root:
            def ledger(case):
                output = Path(output_root) / case
                result = subprocess.run(
                    [sys.executable, 'scripts/schema_files.py', '--cargo', '--preview', str(output)],
                    cwd=self.root, capture_output=True, text=True,
                )
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn(f'cargo:rerun-if-changed={refs}', result.stdout.splitlines())
                with closing(sqlite3.connect(':memory:')) as db:
                    db.executescript((output / 'current.sql').read_text(encoding='utf-8'))
                    return db.execute('SELECT name FROM schema_migration WHERE version>1 ORDER BY version').fetchall()

            self.assertEqual(ledger('original'), [('next_zeta',), ('next_alpha',)])
            self.git('update-ref', ref, reverse, alpha)
            self.assertEqual(ledger('rewritten'), [('next_alpha',), ('next_zeta',)])

    def test_rows_of_different_tables_that_need_each_other_are_refused_with_the_way_out(self):
        self.migration('seeds', 'CREATE TABLE a(id INTEGER PRIMARY KEY, b_id REFERENCES b(id));\n'
                       'CREATE TABLE b(id INTEGER NOT NULL, a_id REFERENCES a);\n'
                       'CREATE UNIQUE INDEX b_id ON b(id);\n'
                       'INSERT INTO a VALUES(1,NULL); INSERT INTO b VALUES(7,1); INSERT INTO a VALUES(2,7);')
        self.commit('a root enables b which enables a second a row')
        self.assert_rejected()

    def test_single_insert_can_seed_mutual_self_references(self):
        self.migration('self_ref', 'CREATE TABLE peer(id INTEGER PRIMARY KEY, other REFERENCES peer(id));'
                       'INSERT INTO peer VALUES(1,2),(2,1);')
        self.commit('one statement completes mutually referencing rows')
        result = self.land()
        self.assertEqual(result.returncode, 0, result.stderr)
        with closing(sqlite3.connect(':memory:')) as db:
            db.executescript('PRAGMA foreign_keys=ON; BEGIN IMMEDIATE;\n' + self.read(CURRENT))
            db.commit()
            self.assertEqual(db.execute('SELECT id,other FROM peer ORDER BY id').fetchall(), [(1, 2), (2, 1)])

    def test_deferred_cross_table_cycle_can_be_seeded_across_migrations(self):
        self.migration('cycle_a', 'CREATE TABLE a(id INTEGER PRIMARY KEY, b_id REFERENCES b(id) '
                       'DEFERRABLE INITIALLY DEFERRED);'
                       'CREATE TABLE b(id INTEGER PRIMARY KEY, a_id REFERENCES a(id) '
                       'DEFERRABLE INITIALLY DEFERRED);'
                       'INSERT INTO a VALUES(1,7);')
        self.commit('first deferred reference')
        self.migration('cycle_b', 'INSERT INTO b VALUES(7,1);', upgrade_reads={'b': 'one seed row'})
        self.commit('close the deferred cycle')
        result = self.land()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.git('branch', 'seeded')
        self.migration('later', 'CREATE TABLE later(id INTEGER PRIMARY KEY);')
        self.commit('unrelated later migration')
        result = self.land('seeded')
        self.assertEqual(result.returncode, 0, result.stderr)
        with closing(sqlite3.connect(':memory:')) as db:
            db.executescript('PRAGMA foreign_keys=ON; BEGIN IMMEDIATE;\n' + self.read(CURRENT))
            db.commit()
            self.assertEqual(db.execute('SELECT a.id,b.id FROM a JOIN b ON a.b_id=b.id AND b.a_id=a.id').fetchall(),
                             [(1, 7)])

    def test_fresh_body_can_read_but_not_change_fk_policy(self):
        reads = {'PRAGMA foreign_keys': 'reads the policy', 'PRAGMA defer_foreign_keys': 'reads the policy'}
        self.migration('read_fk', 'PRAGMA foreign_keys; PRAGMA defer_foreign_keys; CREATE TABLE probe(x);', upgrade_reads=reads)
        self.commit('read-only FK pragmas')
        result = self.land()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.git('branch', 'with_probe')
        self.migration('change_fk', 'PRAGMA defer_foreign_keys=ON;', upgrade_reads={'PRAGMA defer_foreign_keys': 'policy'})
        self.commit('attempt to change the bootstrap FK policy')
        before = self.git('rev-parse', 'HEAD')
        result = self.land('with_probe')
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn('upgrade_reads', result.stderr)
        self.assertEqual(self.git('rev-parse', 'HEAD'), before)
        self.assertEqual(self.git('status', '--porcelain'), '')

    def test_authored_immediate_fk_violation_is_not_reordered(self):
        self.migration('out_of_order', 'CREATE TABLE parent(id INTEGER PRIMARY KEY);'
                       'CREATE TABLE child(parent_id REFERENCES parent(id));'
                       'INSERT INTO child VALUES(1); INSERT INTO parent VALUES(1);')
        self.commit('child insert precedes its required parent')
        self.assert_rejected()

    def test_later_fresh_body_updates_and_deletes_landed_seeds_with_triggers(self):
        self.migration('seed', 'CREATE TABLE events(action TEXT, id INTEGER);\n'
                       'CREATE TABLE seeds(id INTEGER PRIMARY KEY, label TEXT);\n'
                       'CREATE TRIGGER seed_update AFTER UPDATE ON seeds BEGIN\n'
                       "  INSERT INTO events VALUES('update', new.id); END;\n"
                       'CREATE TRIGGER seed_delete AFTER DELETE ON seeds BEGIN\n'
                       "  INSERT INTO events VALUES('delete', old.id); END;\n"
                       "INSERT INTO seeds VALUES(1,'original'),(2,'obsolete');\n")
        self.commit('land seeds and their triggers')
        result = self.land()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.git('branch', 'seeded')
        update = "  UPDATE seeds SET label='next_change' WHERE id=1;\nDELETE FROM seeds WHERE id=2;  \n"
        self.migration('change', 'CREATE TABLE upgrade_only(id INTEGER);', fresh_sql=update)
        self.commit('update and delete landed seed rows')
        result = self.land('seeded')
        self.assertEqual(result.returncode, 0, result.stderr)
        with closing(bootstrapped(self.read(CURRENT), changes_a_seed)) as db:
            self.assertEqual(db.execute('SELECT * FROM seeds').fetchall(), [(1, 'next_change')])
            self.assertEqual(db.execute('SELECT * FROM events ORDER BY id').fetchall(), [('update', 1), ('delete', 2)])

    def test_the_landed_file_is_the_final_shape_and_bootstraps_to_the_replay(self):
        self.migration('widen', 'ALTER TABLE original ADD COLUMN y INTEGER NOT NULL DEFAULT 0 CHECK(y>=0);\n'
                       'DROP INDEX original_x;\n'
                       'CREATE TABLE doubled(a INTEGER PRIMARY KEY, b INTEGER GENERATED ALWAYS AS (a*2) VIRTUAL);\n'
                       'CREATE TABLE keyed(k TEXT PRIMARY KEY, v) WITHOUT ROWID;\n'
                       "INSERT INTO keyed VALUES('z',1),('a',2); INSERT INTO doubled(a) VALUES(3);\n",
                       upgrade_reads={'original': 'witness'})
        self.commit('history that a final shape folds')
        result = self.land()
        self.assertEqual(result.returncode, 0, result.stderr)
        with self.assertRaises(sqlite3.DatabaseError):  # the witness bites: the history form is refused
            bootstrapped(self.git('show', 'main:' + CURRENT) + '\n' + self.read('migrations/0002_widen.sql'),
                         replays_history)
        with closing(bootstrapped(self.read(CURRENT), replays_history)) as db:
            self.assertEqual(db.execute('PRAGMA user_version').fetchone(), (2,))
            self.assertEqual([row[1] for row in db.execute('PRAGMA table_info(original)')], ['x', 'y'])
            self.assertEqual(db.execute('PRAGMA index_list(original)').fetchall(), [])
            self.assertEqual(db.execute('SELECT a,b FROM doubled').fetchall(), [(3, 6)])
            self.assertEqual(db.execute('SELECT k,v FROM keyed ORDER BY k').fetchall(), [('a', 2), ('z', 1)])
            self.assertEqual(db.execute('SELECT version,name FROM schema_migration ORDER BY version').fetchall(),
                             [(1, '0001_initial'), (2, '0002_widen')])

    def test_rendering_the_final_shape_again_changes_nothing(self):
        self.migration('more', 'CREATE TABLE more(x);')
        self.commit('one more table')
        result = self.land()
        self.assertEqual(result.returncode, 0, result.stderr)
        landed = self.read(CURRENT)
        migrations = repository_inventory(self.root)
        self.assertEqual(render_snapshot(migrations, self.read, False, landed), landed)

    def test_preview_rebuild_reads_current_sql_and_metadata_under_the_same_slug(self):
        self.migration('sample', 'CREATE TABLE before_edit(x);', fresh_sql='')
        self.commit('pending migration')
        with tempfile.TemporaryDirectory() as out:
            preview = Path(out)
            verify_or_preview(self.root, 'main', preview)
            self.migration('sample', 'CREATE TABLE upgraded_edit(x);',
                           fresh_sql='CREATE TABLE fresh_edit(x);')
            verify_or_preview(self.root, 'main', preview)
            with closing(sqlite3.connect(':memory:')) as fresh, closing(sqlite3.connect(':memory:')) as upgrade:
                fresh.executescript((preview / 'current.sql').read_text())
                upgrade.executescript(self.read(CURRENT))
                upgrade.executescript((preview / 'next_sample.sql').read_text())
                fresh.execute('INSERT INTO fresh_edit VALUES(1)')
                upgrade.execute('INSERT INTO upgraded_edit VALUES(1)')
            self.assertEqual(self.git('diff', '--name-only', '--', 'src/storage'), '')

    def test_same_commit_preserves_explicit_tie_order_and_protocol_commit(self):
        self.write('docs/wire.md', '## Protocol next (#7)\n')
        self.migration('zeta', 'CREATE TABLE zeta(x);', order=1)
        self.migration('alpha', 'CREATE TABLE alpha(x);', order=2)
        self.commit('two migrations and wire')
        result = self.land()
        self.assertEqual(result.returncode, 0, result.stderr)
        with closing(sqlite3.connect(':memory:')) as db:
            db.executescript(self.read(CURRENT))
            self.assertEqual(db.execute('SELECT name FROM schema_migration ORDER BY version').fetchall(),
                             [('0001_initial',), ('0002_zeta',), ('0003_alpha',)])

    def test_an_undeclared_read_of_existing_rows_is_rejected_and_a_declared_one_lands(self):
        self.migration('original_y', 'CREATE INDEX original_y ON original(x) WHERE x IS NOT NULL;')
        self.commit('undeclared read')
        result = self.land()
        self.assertIn('reads existing rows of original', result.stderr)
        self.assert_rejected()
        self.migration('original_y', 'CREATE INDEX original_y ON original(x) WHERE x IS NOT NULL;',
                       upgrade_reads={'original': 'witness'})
        self.commit('declared read')
        result = self.land()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(self.read('migrations/0002_original_y.json')), {'upgrade_reads': {'original': 'witness'}})

    def test_hand_numbered_input_is_rejected_before_writing(self):
        self.write('migrations/0002_partial.sql', 'CREATE TABLE partial(x);')
        self.commit('manually numbered SQL without generated footer')
        self.assert_rejected()

    def test_shipped_sql_edit_is_rejected_even_with_a_fresh_override(self):
        self.write('migrations/0001_initial.sql', self.read('migrations/0001_initial.sql') + '-- edited\n')
        self.migration('new', 'CREATE TABLE new(x);', fresh_sql='')
        self.commit('edited shipped SQL and added a pending migration')
        self.assert_rejected()

    def test_numbered_upgrade_footer_is_verified_even_with_a_fresh_override(self):
        self.migration('new', 'CREATE TABLE new(x);', fresh_sql='')
        self.commit('new migration')
        result = self.land()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.write('migrations/0002_new.sql', 'CREATE TABLE new(x);')
        # Same parent batch, but forge an output missing required bookkeeping.
        self.git('add', 'migrations/0002_new.sql')
        tree = self.git('write-tree')
        commit = self.git('commit-tree', tree, '-p', 'HEAD^', '-m', 'forged landing')
        self.git('switch', '--detach', commit)
        self.assert_rejected()

    def test_numbered_rerun_rejects_metadata_absent_from_its_parent(self):
        self.migration('new', 'CREATE TABLE new(x);')
        self.commit('pending migration without historical metadata')
        result = self.land()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.write(HISTORICAL, '{}\n')
        self.git('add', HISTORICAL)
        tree = self.git('write-tree')
        commit = self.git('commit-tree', tree, '-p', 'HEAD^', '-m', 'forged landing with extra metadata')
        self.git('switch', '--detach', commit)
        self.assert_rejected()

    def test_generated_drift_is_rejected_before_writing(self):
        self.write(CURRENT, self.read(CURRENT) + '-- hand edit\n')
        self.commit('hand edit')
        self.assert_rejected()

    def test_invalid_fresh_sql_is_rejected_before_writing(self):
        self.migration('broken', 'CREATE TABLE sound(x);', fresh_sql='DROP TABLE missing;')
        self.commit('invalid fresh path')
        self.assert_rejected()


if __name__ == '__main__':
    unittest.main()
