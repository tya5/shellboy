"""Lifecycle checks for the exact auto-start fixture owner."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from bench import footprint


class ColdOwnerTests(unittest.TestCase):
    def test_unobserved_owner_does_not_request_shutdown_or_send_a_signal(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(footprint.subprocess, 'run') as run, \
                patch.object(footprint.os, 'kill') as send:
            root = Path(tmp).resolve()
            with self.assertRaisesRegex(RuntimeError, 'may still be running for .*data'):
                footprint.stop_cold_owner(root / 'shellboy', root, root, {})
            run.assert_not_called()
            send.assert_not_called()

    def test_shutdown_waits_for_the_observed_owner_and_signals_only_on_failure(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            data, binary, config = root / 'data', root / 'shellboy', root / 'config.toml'
            data.mkdir()
            (data / 'owner.lock').write_text(json.dumps({'pid': 4321, 'mode': 'serve'}))
            command = [str(binary), '--data-dir', str(data), '--config', str(config)]
            read_bytes = Path.read_bytes

            def read(path):
                return argv if path == Path('/proc/4321/cmdline') else read_bytes(path)

            def stop(*_):
                nonlocal argv
                argv = b''

            for exit_code in (0, 1):
                with self.subTest(exit_code=exit_code):
                    argv = b'\0'.join(os.fsencode(word) for word in command + ['serve']) + b'\0'

                    def shutdown(*_, **__):
                        if exit_code == 0:
                            stop()
                        return subprocess.CompletedProcess([], exit_code, b'{"ok": true}')

                    with patch.object(Path, 'read_bytes', read), \
                            patch.object(footprint.subprocess, 'run', side_effect=shutdown) as run, \
                            patch.object(footprint.os, 'kill', side_effect=stop) as send:
                        if exit_code:
                            with self.assertRaisesRegex(RuntimeError, 'did not accept shutdown'):
                                footprint.stop_cold_owner(binary, root, root, {})
                            send.assert_called_once_with(4321, signal.SIGKILL)
                        else:
                            footprint.stop_cold_owner(binary, root, root, {})
                            send.assert_not_called()
                        self.assertEqual(run.call_args.args[0], command + ['shutdown'])
