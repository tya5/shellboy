"""The upgrade_reads gate (#727) marks existing tables by statement kind, from the schema alone."""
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

# One sample per statement kind and the existing tables it marks.
KINDS = {
    "CREATE INDEX r_live ON run(thread_id) WHERE state='live';": {'run': ['CREATE INDEX, partial or not']},
    'CREATE UNIQUE INDEX r_thread ON run(thread_id, id);': {'run': ['CREATE INDEX, partial or not']},
    "UPDATE run SET state='stopped' WHERE id='one';": {'run': ['UPDATE']},
    "DELETE FROM shell WHERE id='one';": {'shell': ['DELETE']},
    'INSERT INTO audit(id) SELECT id FROM run;': {'run': ['INSERT ... SELECT']},
    'INSERT INTO audit(id) SELECT id FROM live_run;': {'run': ['INSERT ... SELECT']},
    "INSERT INTO audit(id) VALUES('literal');": {},
    "CREATE TABLE seen(id TEXT); INSERT INTO seen(id) SELECT id FROM run WHERE state IS NULL OR ';' <> '';": {'run': ['INSERT ... SELECT']},
    'CREATE TABLE copy AS SELECT id, thread_id FROM run;': {'run': ['CREATE TABLE ... AS SELECT']},
    'ALTER TABLE run ADD COLUMN n INTEGER NOT NULL DEFAULT 0 CHECK(n >= 0);': {'run': ['ADD COLUMN checked against existing rows']},
    'ALTER TABLE run ADD COLUMN parent TEXT REFERENCES run(id);': {'run': ['ADD COLUMN checked against existing rows']},
    'ALTER TABLE run ADD COLUMN k TEXT GENERATED ALWAYS AS (id) STORED;': {'run': ['ADD COLUMN checked against existing rows']},
    'ALTER TABLE run ADD COLUMN plain TEXT;': {},
    "ALTER TABLE run ADD COLUMN kind TEXT NOT NULL DEFAULT 'x';": {},
    'ALTER TABLE shell DROP COLUMN note;': {'shell': ['DROP COLUMN']},
    'DROP TABLE audit;': {'audit': ['DROP TABLE']},
    'DROP INDEX shell_owner;': {},
    'ALTER TABLE shell RENAME TO shell_history;': {},
    'ALTER TABLE shell RENAME COLUMN note TO summary;': {},
    'CREATE TRIGGER shell_audit AFTER INSERT ON shell BEGIN INSERT INTO audit(id) SELECT id FROM run; END;': {},
    'CREATE TABLE mark(id TEXT PRIMARY KEY);\nCREATE INDEX mark_id ON mark(id);\nINSERT INTO mark(id) SELECT id FROM mark;': {},
    '''-- rebuild: foreign keys off
DROP VIEW live_run;
CREATE TABLE run_new(id TEXT PRIMARY KEY, thread_id TEXT, state TEXT NOT NULL);
INSERT INTO run_new SELECT id, thread_id, COALESCE(state, 'live') FROM run;
DROP TABLE run;
ALTER TABLE run_new RENAME TO run;
CREATE VIEW live_run AS SELECT id FROM run WHERE state='live';''': {'run': ['INSERT ... SELECT', 'DROP TABLE']},
}


class UpgradeReadsTests(unittest.TestCase):
    def test_each_statement_kind_marks_exactly_its_existing_tables(self):
        for sql, expected in KINDS.items():
            with self.subTest(sql=sql):
                self.assertEqual(upgrade_reads(SCHEMA, sql)[0], expected)

    def test_vacuum_reindex_and_analyze_are_refused(self):
        for statement in ('VACUUM;', 'REINDEX run;', 'ANALYZE;'):
            with self.subTest(statement=statement), self.assertRaisesRegex(ValueError, 'forward migrations may not run'):
                upgrade_reads(SCHEMA, statement)

    def test_an_update_or_delete_lists_the_existing_triggers_it_fires(self):
        self.assertEqual(upgrade_reads(SCHEMA, "UPDATE run SET state='x';")[1], {'run': ['run_audit', 'run_forget']})
        self.assertEqual(upgrade_reads(SCHEMA, "DELETE FROM shell;")[1], {'shell': []})

    def test_a_missing_or_stale_declaration_fails_with_the_documented_text(self):
        sources = {'migrations/next_x.sql': "UPDATE run SET state='stopped';"}

        def check(**metadata):
            return check_upgrade_reads(Migration(2, 'next_x', 'migrations/next_x.sql', metadata), SCHEMA, sources.get)

        with self.assertRaisesRegex(ValueError, r'reads existing rows of run \(UPDATE; it fires the existing triggers '
                                                r'run_audit, run_forget\)\. Declare "upgrade_reads": \{"run": "\.\.\."\} '
                                                r'in migrations/next_x\.json'):
            check()
        check(upgrade_reads={'run': 'bounded: one row per live Run'})
        with self.assertRaisesRegex(ValueError, 'declares upgrade_reads for shell, but the migration reads no existing rows of it'):
            check(upgrade_reads={'run': 'reason', 'shell': 'reason'})


if __name__ == '__main__':
    unittest.main()
