import csv
from hashlib import sha256
from html.parser import HTMLParser
import importlib.util
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).parents[1] / 'complete-third-party-notices.py'
sys.path.insert(0, str(SCRIPT.parent))
import notice_packages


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


def texts_report(root, rows):
    """A report whose rows are `(id, text, ((package, requirement, path), ...))`."""
    packages = {name: package(name, root) for _, _, used in rows for name, _, _ in used}
    return {'crates': [{'package': pkg} for pkg in packages.values()], 'licenses': [
        {'id': kind, 'name': kind + ' License', 'text': text, 'source_path': 'LICENSE', 'used_by': [
            {'crate': packages[name], 'requirement': requirement, 'path': path}
            for name, requirement, path in used]}
        for kind, text, used in rows]}


class NoticeTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.output = self.root / 'notice.html'
        self.listing = self.root / notice_packages.FILE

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
        self.assertFalse(self.listing.exists())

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
        self.listing.unlink()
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

    MIT_A = 'Copyright (c) 2020 Alpha Authors\nPermission is hereby granted, free of charge.\n'
    MIT_B = 'Copyright (c) 2021 Beta Authors\nPermission is hereby granted, free of charge.\n'
    APACHE = ('Apache License\nVersion 2.0\nCopyright 2022 Gamma, Inc.\n'
              'Copyright [yyyy] [name of copyright owner]\n')

    def fixture(self):
        return texts_report(self.root, [
            ('MIT', self.MIT_A, [('alpha', 'MIT', 'LICENSE'), ('alpha-sys', 'MIT', 'LICENSE')]),
            ('MIT', self.MIT_B, [('beta', 'MIT', 'LICENSE'), ('gamma', 'MIT', 'LICENSE')]),
            ('Apache-2.0', self.APACHE, [('gamma', 'Apache-2.0', 'LICENSE')]),
        ])

    def test_the_notice_opens_with_one_count_per_license_kind_and_keeps_every_text(self):
        result = self.render(self.fixture(), {})
        self.assertEqual(result.returncode, 0, result.stderr)
        html = self.output.read_text(encoding='utf-8')
        summary = html[:html.index('</table>')]
        self.assertIn('<tr><td>Apache-2.0</td><td>1</td></tr>', summary)
        self.assertIn('<tr><td>MIT</td><td>4</td></tr>', summary)
        self.assertIn('<td>All packages</td><td>4</td>', summary)
        # One heading per kind; each distinct text stays whole under it, with the packages that use it.
        self.assertEqual(html.count('<h2>MIT</h2>'), 1)
        self.assertEqual(html.count('<h2>'), 2)
        for text in (self.MIT_A, self.MIT_B, self.APACHE):
            self.assertIn(f'<pre>{text}</pre>', html)
        self.assertIn('<li>alpha 1.0.0</li>\n<li>alpha-sys 1.0.0</li>\n</ul><pre>' + self.MIT_A, html)

    def test_the_package_list_has_the_shared_shape(self):
        result = self.render(self.fixture(), {})
        self.assertEqual(result.returncode, 0, result.stderr)
        data = self.listing.read_bytes()
        self.assertTrue(data.startswith(b'package,version,license,copyright,parts\r\n'))
        rows = list(csv.DictReader(io.StringIO(data.decode('utf-8'), newline='')))
        self.assertEqual([(item['package'], item['version']) for item in rows],
                         [('alpha', '1.0.0'), ('alpha-sys', '1.0.0'), ('beta', '1.0.0'), ('gamma', '1.0.0')])
        self.assertEqual({item['parts'] for item in rows}, {'Core'})
        gamma = rows[3]
        self.assertEqual(gamma['license'], 'Apache-2.0 AND MIT')
        # Both texts' lines, each once; the year placeholder of the Apache appendix names nobody.
        self.assertEqual(gamma['copyright'].split('\n'),
                         ['Copyright (c) 2021 Beta Authors', 'Copyright 2022 Gamma, Inc.'])
        self.assertEqual(rows[0]['copyright'], 'Copyright (c) 2020 Alpha Authors')
        self.assertEqual(notice_packages.parse(data, 'Core'), rows)

    def test_a_failure_replaces_neither_file(self):
        self.output.write_text('old notice', encoding='utf-8')
        self.listing.write_bytes(b'old list')
        data = self.fixture()
        del data['licenses'][0]['used_by'][0]['path']
        self.assertNotEqual(self.render(data, {}).returncode, 0)
        self.assertEqual(self.output.read_text(encoding='utf-8'), 'old notice')
        self.assertEqual(self.listing.read_bytes(), b'old list')
        self.assertEqual(sorted(path.name for path in self.root.glob('*.part')), [])

    def test_a_list_that_differs_from_the_notice_is_refused(self):
        spec = importlib.util.spec_from_file_location('complete_notices', SCRIPT)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        sections = module.collect(self.fixture(), {'packages': {}, 'templates': {}})
        rows = module.packages(sections)
        html, data = module.render(sections, rows), notice_packages.render(rows)
        everyone = {f"{item['package']} {item['version']}" for item in rows}
        module.check_same_data(html, data, everyone)
        with self.assertRaises(ValueError):
            module.check_same_data(html, notice_packages.render(rows[1:]), everyone)
        with self.assertRaises(ValueError):
            module.check_same_data(html, data, everyone | {'missing 1.0.0'})
        changed = [dict(item, copyright='Copyright (c) 2099 Someone Else') if item['package'] == 'beta' else item
                   for item in rows]
        with self.assertRaises(ValueError):
            module.check_same_data(html, notice_packages.render(changed), everyone)
