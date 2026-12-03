from hashlib import sha256
from html.parser import HTMLParser
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).parents[1] / 'complete-third-party-notices.py'


class VisibleText(HTMLParser):
    def __init__(self):
        super().__init__()
        self.parts = []

    def handle_data(self, text):
        self.parts.append(text)


def package(name, path):
    return dict(id=name, name=name, version='1.0.0', manifest_path=str(path / 'Cargo.toml'),
                source='registry+https://github.com/rust-lang/crates.io-index')


def report(*packages):
    return {'crates': [{'package': pkg} for pkg in packages], 'licenses': [
        {'id': 'MIT', 'name': 'MIT License', 'text': 'Canonical text',
         'source_path': 'LICENSE', 'used_by': [
             {'crate': pkg, 'requirement': 'MIT', 'path': 'LICENSE'} for pkg in packages
         ]}
    ]}


class NoticeTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.output = self.root / 'notice.html'

    def render(self, data, sources, templates=None):
        report_file, sources_file = self.root / 'report.json', self.root / 'sources.json'
        report_file.write_text(json.dumps(data), encoding='utf-8')
        sources_file.write_text(json.dumps({'packages': sources, 'templates': templates or {}}), encoding='utf-8')
        return subprocess.run(
            [sys.executable, str(SCRIPT), str(report_file), str(self.output), str(sources_file)],
            capture_output=True, text=True,
        )

    def assert_refused(self, data, sources):
        self.assertNotEqual(self.render(data, sources).returncode, 0)
        self.assertFalse(self.output.exists())

    def assert_attributed(self, package_label, notice):
        document = VisibleText()
        document.feed(self.output.read_text(encoding='utf-8'))
        visible = ' '.join(''.join(document.parts).split())
        self.assertIn(' '.join(f'{package_label} {notice}'.split()), visible)

    def test_coalesced_source_path_does_not_mask_another_crates_fallback(self):
        data = report(package('source-backed', self.root), package('fallback', self.root))
        row = data['licenses'][0]
        row['id'] = 'Apache-2.0'
        row['used_by'][0]['requirement'] = 'Apache-2.0'
        requirement = 'Apache-2.0 WITH LLVM-exception'
        row['used_by'][1].update(requirement=requirement, path=None)
        notice = ('Copyright 2026 Fallback Authors\nEach Contributor hereby grants to You a perpetual license.\n'
                  'LLVM Exceptions to the Apache 2.0 License\n')
        (self.root / 'LICENSE').write_bytes(notice.encode())
        sources = {'fallback 1.0.0': {'licenses': ['Apache-2.0'], 'package_file': 'LICENSE',
                                      'sha256': sha256(notice.encode()).hexdigest()}}
        self.assert_refused(data, sources)
        sources['fallback 1.0.0']['licenses'] = [requirement]
        result = self.render(data, sources)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assert_attributed('fallback 1.0.0', notice)

    def test_missing_per_package_provenance_fails(self):
        data = report(package('missing', self.root))
        del data['licenses'][0]['used_by'][0]['path']
        self.assert_refused(data, {})

    def test_aws_combined_notice_requires_reviewed_bytes_without_fallback(self):
        data = report(package('aws-lc-sys', self.root))
        self.assert_refused(data, {})
        notice = 'Copyright 2026 Upstream Authors\nPermission is hereby granted, free of charge.\n'
        license_file = self.root / 'LICENSE'
        sources = {'aws-lc-sys 1.0.0': {'licenses': ['MIT'], 'package_file': 'LICENSE',
                                       'sha256': sha256(notice.encode()).hexdigest()}}
        self.assert_refused(data, sources)
        license_file.write_bytes(notice.encode() + b'Unexpected change')
        self.assert_refused(data, sources)
        license_file.write_bytes(notice.encode())
        result = self.render(data, sources)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assert_attributed('aws-lc-sys 1.0.0', notice)

    def test_separate_attribution_comes_from_reviewed_source(self):
        data = report(package('separate-attribution', self.root))
        data['licenses'][0]['used_by'][0]['path'] = None
        grant = b'Synthetic MIT grant for this fixture\n'
        (self.root / 'LICENSE').write_bytes(grant)
        holder = 'Copyright 2026 Separate Fixture Holder'
        source = (holder + '\n').encode()
        source_file = self.root / 'source.txt'
        source_file.write_bytes(source)
        sources = {'separate-attribution 1.0.0': {
            'licenses': ['MIT'], 'package_file': 'LICENSE', 'sha256': sha256(grant).hexdigest(),
            'copyright_file': source_file.name, 'copyright_line': 1,
            'copyright_sha256': sha256(source).hexdigest(),
        }}
        result = self.render(data, sources)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assert_attributed('separate-attribution 1.0.0', holder)

        self.output.unlink()
        source_file.write_bytes(source + b'Unexpected change\n')
        self.assert_refused(data, sources)

    def test_standard_mit_discloses_the_missing_copyright_notice(self):
        pkg = package('unpackaged-mit', self.root)
        pkg['authors'] = ['Fixture Author <fixture@example.invalid>']
        data = report(pkg)
        data['licenses'][0]['used_by'][0]['path'] = None
        template = (SCRIPT.parent / 'notice-sources/standard-MIT.txt').read_bytes()
        sources = {'unpackaged-mit 1.0.0': {'licenses': ['MIT'], 'template': 'standard-MIT.txt'}}
        templates = json.loads((SCRIPT.parent / 'notice-sources/sources.json').read_text())['templates']
        result = self.render(data, sources, templates)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assert_attributed('unpackaged-mit 1.0.0', template.decode())
        output = self.output.read_text(encoding='utf-8')
        self.assertNotIn('Fixture Author', output)
