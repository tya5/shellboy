"""All release paths require a version banner matching independent source facts."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from release_version import verify_version


class ReleaseVersionTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.binary = self.root / 'binary with spaces'
        self.schema = self.root / 'selected-source.json'
        self.schema.write_text(json.dumps({'protocol_version': 95}), encoding='utf-8')

    def test_exact_version_line_from_selected_source(self):
        expected = 'shellboy 0.24.0 (protocol 95)'
        with patch('subprocess.check_output', return_value=expected + '\n') as run:
            self.assertEqual(verify_version(self.binary, '0.24.0', self.schema), expected)
        run.assert_called_once_with([str(self.binary.resolve()), '--version'], text=True)

    def test_legacy_and_nonmatching_output_are_refused(self):
        for actual in (
            'shellboy 0.24.0\n',
            'shellboy 0.24.1 (protocol 95)\n',
            'shellboy 0.24.0 (protocol 94)\n',
            'shellboy 0.24.0 (protocol 95) extra\n',
            'shellboy 0.24.0 (protocol 95)\nextra\n',
            ' shellboy 0.24.0 (protocol 95)\n',
        ):
            with self.subTest(actual=actual), patch('subprocess.check_output', return_value=actual):
                with self.assertRaisesRegex(ValueError, 'expected .* on one line'):
                    verify_version(self.binary, '0.24.0', self.schema)

    def test_invalid_source_is_refused_before_executing_binary(self):
        for protocol in ('95', True, 95.0, -1, 2**32):
            with self.subTest(protocol=protocol), patch('subprocess.check_output') as run:
                self.schema.write_text(json.dumps({'protocol_version': protocol}), encoding='utf-8')
                with self.assertRaisesRegex(ValueError, 'invalid IPC version'):
                    verify_version(self.binary, '0.24.0', self.schema)
                run.assert_not_called()

    def test_failing_version_command_cannot_pass(self):
        error = subprocess.CalledProcessError(1, '--version', output='shellboy 0.24.0 (protocol 95)\n')
        with patch('subprocess.check_output', side_effect=error):
            with self.assertRaises(subprocess.CalledProcessError):
                verify_version(self.binary, '0.24.0', self.schema)
