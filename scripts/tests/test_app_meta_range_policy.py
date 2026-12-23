"""The app_meta range rule flags LIKE prefix reads and nothing else."""
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import app_meta_range_policy as policy


class AppMetaRangePolicyTests(unittest.TestCase):
    def check(self, source):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / 'src' / 'x.rs'
            path.parent.mkdir()
            path.write_text(source, encoding='utf-8')
            return [e for e in policy.findings(Path(root)) if e.startswith('src/x.rs')]

    def test_like_prefix_reads_are_findings(self):
        for source in [
            'q("SELECT value FROM app_meta WHERE key LIKE ?1")',
            'q("SELECT count(*) FROM app_meta m WHERE m.key LIKE \'wait.pending.%\'")',
            'q(r#"SELECT 1 FROM app_meta\n WHERE key like \'a.%\'"#)',
        ]:
            self.assertEqual(len(self.check(source)), 1, source)

    def test_ranges_triggers_and_other_tables_are_not(self):
        for source in [
            'q("SELECT value FROM app_meta WHERE key>=?1 AND key<?2")',
            'q("CREATE TRIGGER t BEFORE INSERT ON app_meta WHEN NEW.key LIKE \'a.%\' BEGIN SELECT 1; END")',
            'q("UPDATE embedding_job SET x=1 WHERE id LIKE \'f%\'")',
        ]:
            self.assertEqual(self.check(source), [], source)


if __name__ == '__main__':
    unittest.main()
