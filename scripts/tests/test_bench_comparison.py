"""Portable checks for repeated comparison and digest-pinned inputs."""
import base64
import hashlib
import io
from pathlib import Path
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import Mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'bench'))
from install_agents import extract_binary, verify


@unittest.skipIf(sys.platform == 'win32', 'Benchmark comparison requires Unix fcntl')
class RepeatTests(unittest.TestCase):
    def test_groups_fresh_cases_and_leaves_unobserved_pss_unknown(self):
        from compare import summarize_repeats

        cases = [{'n': n, 'baseline': {'pss_kib': baseline},
                  'in_flight_pss': {'observed_max_pss_kib': peak}}
                 for n, baseline, peak in ((1, 7, 14), (1, 6, 12), (1, 9, 13), (5, 20, None))]
        one, five = summarize_repeats(cases)
        self.assertEqual(one['repeats'], 3)
        self.assertEqual(one['observed_in_flight_max_pss_kib'], {'min': 12, 'median': 13, 'max': 14})
        self.assertIsNone(five['observed_in_flight_max_pss_kib'])

    def test_version_failure_is_one_unmeasured_agent(self):
        from compare import run_agent

        fake = Mock(name='agent')
        fake.name = 'test-agent'
        fake.binary = __file__
        fake.version.side_effect = OSError('Cannot execute')
        result = run_agent(fake, [1], 0, None, repeats=3)
        self.assertEqual(result['status'], 'error')
        self.assertEqual(result['cases'], [])
        self.assertIn('Cannot execute', result['error'])


class PinTests(unittest.TestCase):
    def test_verifies_archive_before_extracting_only_named_regular_member(self):
        with tempfile.TemporaryDirectory() as path:
            root = Path(path)
            archive = root / 'asset.tgz'
            payload = b'native executable fixture'
            with tarfile.open(archive, 'w:gz') as tar:
                entry = tarfile.TarInfo('package/bin/agent')
                entry.size = len(payload)
                tar.addfile(entry, io.BytesIO(payload))
                decoy = tarfile.TarInfo('elsewhere/agent')
                decoy.type = tarfile.SYMTYPE
                decoy.linkname = '/outside'
                tar.addfile(decoy)
            verify(archive, 'sha256', hashlib.sha256(archive.read_bytes()).hexdigest())
            verify(archive, 'sha512', base64.b64encode(hashlib.sha512(archive.read_bytes()).digest()).decode())
            with self.assertRaisesRegex(ValueError, 'digest mismatch'):
                verify(archive, 'sha256', '0' * 64)
            self.assertEqual(extract_binary(archive, 'agent', root / 'agent'), hashlib.sha256(payload).hexdigest())
            self.assertEqual((root / 'agent').read_bytes(), payload)
