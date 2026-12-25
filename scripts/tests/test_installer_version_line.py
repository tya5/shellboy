"""The installers accept the one version line `shellboy --version` prints (#771).

`release_version.version_line` is the single definition of that line; every
release build checks it against the real binary (`verify_version`) before
assembly. These tests tie both installers to it.
"""
import hashlib
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'scripts'))
from release_version import version_line

TAG = 'v0.4.0'
PROTOCOL = 132
REFUSED = 'Archive binary version does not match the requested version.'
POSIX_TARGETS = {('Darwin', 'arm64'): 'aarch64-apple-darwin', ('Linux', 'x86_64'): 'x86_64-unknown-linux-gnu'}

REAL = version_line(TAG[1:], PROTOCOL)
ACCEPTED = [REAL, f'shellboy {TAG[1:]}']
DENIED = [
    f'shellboy {TAG[1:]} (protocol )',
    f'shellboy {TAG[1:]} (protocol 13x)',
    f'shellboy {TAG[1:]} (protocol {PROTOCOL}) extra',
    f'shellboy {TAG[1:]}  (protocol {PROTOCOL})',
    f'shellboy 0.4.1 (protocol {PROTOCOL})',
    f'shellboy {TAG[1:]}.1',
    f'{REAL}\n{REAL}',
]


@unittest.skipUnless((platform.system(), platform.machine()) in POSIX_TARGETS and shutil.which('sh'),
                     'install.sh has a release archive for this OS/CPU only')
class InstallSh(unittest.TestCase):
    def install(self, line):
        target = POSIX_TARGETS[(platform.system(), platform.machine())]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            mirror, mocks, staging = root / 'mirror', root / 'mocks', root / 'staging'
            for directory in (mirror, mocks):
                directory.mkdir()
            top = staging / f'shellboy-{TAG}-{target}'
            top.mkdir(parents=True)
            stub = top / 'shellboy'
            stub.write_text('#!/bin/sh\nprintf \'%s\\n\' "$STUB_VERSION_LINE"\n', encoding='utf-8')
            stub.chmod(0o755)
            archive = mirror / f'shellboy-{TAG}-{target}.tar.gz'
            with tarfile.open(archive, 'w:gz') as packed:
                packed.add(top, arcname=top.name)
            (mirror / 'SHA256SUMS').write_text(
                f'{hashlib.sha256(archive.read_bytes()).hexdigest()}  {archive.name}\n', encoding='utf-8')
            curl = mocks / 'curl'
            curl.write_text('#!/bin/sh\nset -eu\nurl= out=\nwhile [ "$#" -gt 0 ]; do\n'
                            ' case "$1" in -o) shift; out=$1 ;; https://*) url=$1 ;; esac\n shift\ndone\n'
                            'cp "$MIRROR/${url##*/}" "$out"\n', encoding='utf-8')
            curl.chmod(0o755)
            env = dict(os.environ, PATH=f'{mocks}{os.pathsep}{os.environ["PATH"]}', MIRROR=str(mirror),
                       SHELLBOY_INSTALL_DIR=str(root / 'bin'), STUB_VERSION_LINE=line)
            env.pop('SHELLBOY_VERSION', None)
            source = (ROOT / 'install.sh').read_text(encoding='utf-8').replace('__SHELLBOY_RELEASE_VERSION__', TAG)
            run = subprocess.run(['sh'], input=source, env=env, capture_output=True, text=True, timeout=60)
            return run, (root / 'bin' / 'shellboy').exists()

    def test_accepts_the_binary_line_and_the_old_form(self):
        for line in ACCEPTED:
            with self.subTest(line=line):
                run, installed = self.install(line)
                self.assertEqual(run.returncode, 0, run.stderr)
                self.assertTrue(installed)

    def test_refuses_anything_else_and_installs_nothing(self):
        for line in DENIED:
            with self.subTest(line=line):
                run, installed = self.install(line)
                self.assertNotEqual(run.returncode, 0)
                self.assertIn(REFUSED, run.stderr)
                self.assertFalse(installed)


@unittest.skipUnless(shutil.which('pwsh') or shutil.which('powershell'), 'PowerShell is not installed')
class InstallPs1(unittest.TestCase):
    def test_version_line_rule(self):
        # The rule as install.ps1 states it, run by PowerShell itself.
        source = (ROOT / 'install.ps1').read_text(encoding='utf-8')
        rule = re.findall(r'^\s*(\$versionLine = .*)$', source, re.M)
        self.assertEqual(len(rule), 1)
        self.assertIn('-cnotmatch $versionLine', source)
        script = (f"$version = '{TAG}'\n{rule[0]}\n"
                  "foreach ($line in [IO.File]::ReadAllText($env:VERSION_LINES).Split([char]0)) { "
                  "[Console]::Out.WriteLine([int]($line -cmatch $versionLine)) }")
        with tempfile.TemporaryDirectory() as tmp:
            lines = Path(tmp) / 'lines'
            lines.write_text('\0'.join(ACCEPTED + DENIED), encoding='utf-8')
            shell = shutil.which('pwsh') or shutil.which('powershell')
            run = subprocess.run([shell, '-NoProfile', '-NonInteractive', '-Command', script],
                                 env=dict(os.environ, VERSION_LINES=str(lines)), capture_output=True, text=True, timeout=60)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual(run.stdout.split(), ['1'] * len(ACCEPTED) + ['0'] * len(DENIED))


if __name__ == '__main__':
    unittest.main()
