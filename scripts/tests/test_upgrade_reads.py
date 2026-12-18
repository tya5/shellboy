"""The upgrade_reads gate (#727) marks existing tables from SQLite's own authorizer actions."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from schema_files import Migration, check_upgrade_reads, upgrade_reads

SCHEMA = '''CREATE TABLE run(id TEXT PRIMARY KEY, thread_id TEXT, state TEXT);
CREATE TABLE shell(id TEXT PRIMARY KEY, owner_run_id TEXT, owner_thread_id TEXT, note TEXT);
CREATE INDEX shell_owner ON shell(owner_run_id);
CREATE TABLE audit(id TEXT);
CREATE TRIGGER run_audit AFTER UPDATE ON run BEGIN INSERT INTO audit(id) VALUES(NEW.id); END;
CREATE TRIGGER run_forget AFTER DELETE ON run BEGIN DELETE FROM audit WHERE id=OLD.id; END;
CREATE VIEW live_run AS SELECT id FROM run WHERE state='live';
'''

# One sample per statement kind or shape, and the marks SQLite's actions give it.
KINDS = {
    "CREATE INDEX r_live ON run(thread_id) WHERE state='live';": {'run': {'CREATE INDEX', 'SELECT'}},
    'CREATE UNIQUE INDEX r_thread ON run(thread_id, id);': {'run': {'CREATE INDEX', 'SELECT'}},
    "UPDATE run SET state='stopped' WHERE id='one';": {'run': {'UPDATE', 'SELECT'}, 'audit': {'INSERT'}},
    "DELETE FROM shell WHERE id='one';": {'shell': {'DELETE', 'SELECT'}},
    "INSERT INTO audit(id) VALUES('literal');": {'audit': {'INSERT'}},
    'INSERT INTO audit(id) SELECT id FROM run;': {'audit': {'INSERT'}, 'run': {'SELECT'}},
    'INSERT INTO audit(id) SELECT id FROM live_run;': {'audit': {'INSERT'}, 'run': {'SELECT'}},
    'CREATE TABLE copy AS SELECT id, thread_id FROM run;': {'run': {'SELECT'}},
    'ALTER TABLE run ADD COLUMN plain TEXT;': {'run': {'ALTER TABLE'}},
    'ALTER TABLE run ADD COLUMN n INTEGER NOT NULL DEFAULT 0 CHECK(n >= 0);': {'run': {'ALTER TABLE'}},
    'ALTER TABLE shell DROP COLUMN note;': {'shell': {'ALTER TABLE'}},
    'ALTER TABLE shell RENAME COLUMN note TO summary;': {'shell': {'ALTER TABLE'}},
    'ALTER TABLE shell RENAME TO shell_history;': {'shell': {'ALTER TABLE'}},
    'DROP TABLE audit;': {'audit': {'DROP TABLE', 'DELETE'}},
    'DROP INDEX shell_owner;': {},
    'CREATE TRIGGER shell_audit AFTER INSERT ON shell BEGIN INSERT INTO audit(id) SELECT id FROM run; END;': {},
    'CREATE TABLE mark(id TEXT PRIMARY KEY); CREATE INDEX mark_id ON mark(id); INSERT INTO mark(id) SELECT id FROM mark;': {},
    'PRAGMA foreign_keys=ON;': {'PRAGMA foreign_keys': {'PRAGMA'}},
    # Shapes a hand parser misses: SQLite reads them the same way.
    "/* why */ UPDATE run SET state='x';": {'run': {'UPDATE', 'SELECT'}, 'audit': {'INSERT'}},
    "-- why\n/* and */ DELETE FROM shell;": {'shell': {'DELETE'}},
    '-- c\n/* d */ DROP TABLE audit;': {'audit': {'DROP TABLE', 'DELETE'}},
    'UPDATE "run" SET "state"=\'x\' WHERE "id"=\'a\';': {'run': {'UPDATE', 'SELECT'}, 'audit': {'INSERT'}},
    "WITH gone(id) AS (SELECT 'a') UPDATE run SET state='x' WHERE id IN (SELECT id FROM gone);": {'run': {'UPDATE', 'SELECT'}, 'audit': {'INSERT'}},
    "CREATE TABLE seen(id TEXT); INSERT INTO seen(id) SELECT id FROM run WHERE state IS NULL OR ';' <> '';": {'run': {'SELECT'}},
    '''-- rebuild: foreign keys off
DROP VIEW live_run;
CREATE TABLE run_new(id TEXT PRIMARY KEY, thread_id TEXT, state TEXT NOT NULL);
INSERT INTO run_new SELECT id, thread_id, COALESCE(state, 'live') FROM run;
DROP TABLE run;
ALTER TABLE run_new RENAME TO run;
CREATE VIEW live_run AS SELECT id FROM run WHERE state='live';''': {'run': {'SELECT', 'DROP TABLE', 'DELETE'}},
}


class UpgradeReadsTests(unittest.TestCase):
    def test_each_statement_kind_and_shape_marks_exactly_its_existing_tables(self):
        for sql, expected in KINDS.items():
            with self.subTest(sql=sql):
                marked = upgrade_reads(SCHEMA, sql)[0]
                self.assertEqual({table: set(kinds) for table, kinds in marked.items()}, expected)

    def test_vacuum_reindex_and_analyze_are_refused_even_behind_comments(self):
        for statement in ('VACUUM;', '/* c */ VACUUM;', 'REINDEX run;', '-- c\nREINDEX;', 'ANALYZE;', '/* c */ ANALYZE run;'):
            with self.subTest(statement=statement), self.assertRaisesRegex(ValueError, 'forward migrations may not run'):
                upgrade_reads(SCHEMA, statement)

    def test_writes_name_the_existing_triggers_they_fire(self):
        self.assertEqual(upgrade_reads(SCHEMA, "UPDATE run SET state='x';")[1],
                         {'run': ['run_audit'], 'audit': ['run_audit']})
        self.assertEqual(upgrade_reads(SCHEMA, 'DELETE FROM run;')[1], {'run': ['run_forget'], 'audit': ['run_forget']})
        self.assertEqual(upgrade_reads(SCHEMA, 'DELETE FROM shell;')[1], {})

    def test_a_statement_that_fails_on_the_schema_before_it_fails_the_gate(self):
        with self.assertRaisesRegex(ValueError, 'fails on the schema before it: UPDATE missing SET x=1;: no such table: missing'):
            upgrade_reads(SCHEMA, 'UPDATE missing SET x=1;')

    def test_a_missing_or_stale_declaration_fails_with_the_documented_text(self):
        sources = {'migrations/next_x.sql': "/* reset */ UPDATE run SET state='stopped';"}

        def check(**metadata):
            return check_upgrade_reads(Migration(2, 'next_x', 'migrations/next_x.sql', metadata), SCHEMA, sources.get)

        with self.assertRaisesRegex(ValueError, r'reads existing rows of audit \(INSERT; with the existing triggers run_audit\)\. '
                                                r'Declare "upgrade_reads": \{"audit": "\.\.\."\} in migrations/next_x\.json'):
            check()
        with self.assertRaisesRegex(ValueError, r'reads existing rows of run \(UPDATE, SELECT; with the existing triggers run_audit\)'):
            check(upgrade_reads={'audit': 'one row per updated Run'})
        check(upgrade_reads={'run': 'bounded: live Runs only', 'audit': 'one row per updated Run'})
        with self.assertRaisesRegex(ValueError, 'declares upgrade_reads for shell, but the migration reads no existing rows of it'):
            check(upgrade_reads={'run': 'reason', 'audit': 'reason', 'shell': 'reason'})


if __name__ == '__main__':
    unittest.main()
