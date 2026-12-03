import importlib.util
import json
from pathlib import Path
import re
import tempfile
import unittest

spec = importlib.util.spec_from_file_location(
    'notices', Path(__file__).parents[1] / 'complete-third-party-notices.py'
)
notices = importlib.util.module_from_spec(spec)

spec.loader.exec_module(notices)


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

    def render(self, data, sources):
        report_file, sources_file = self.root / 'report.json', self.root / 'sources.json'
        report_file.write_text(json.dumps(data), encoding='utf-8')
        sources_file.write_text(json.dumps(sources), encoding='utf-8')
        notices.main(report_file, self.output, sources_file)

    def assert_refused(self, data, sources):
        try:
            self.render(data, sources)
        except ValueError:
            pass
        else:
            self.fail('Generator accepted an incomplete notice')
        self.assertFalse(self.output.exists())

    def assert_attributed(self, package_label, copyright_line):
        html = self.output.read_text(encoding='utf-8')
        sections = re.findall(r'<section>(.*?)</section>', html, re.S)
        matching = [section for section in sections if copyright_line in section]
        self.assertEqual(len(matching), 1)
        self.assertIn(f'<li>{package_label}</li>', matching[0])

    def test_coalesced_source_path_does_not_mask_another_crates_fallback(self):
        data = report(package('source-backed', self.root), package('fallback', self.root))
        row = data['licenses'][0]
        row['id'] = 'Apache-2.0'
        row['used_by'][0]['requirement'] = 'Apache-2.0'
        requirement = 'Apache-2.0 WITH LLVM-exception'
        row['used_by'][1].update(requirement=requirement, path=None)
        line = 'Copyright 2026 Fallback Authors'
        (self.root / 'LICENSE').write_text(
            f'{line}\nEach Contributor hereby grants to You a perpetual license.\n'
            'LLVM Exceptions to the Apache 2.0 License\n', encoding='utf-8')
        sources = {'fallback 1.0.0': {'licenses': ['Apache-2.0'], 'package_file': 'LICENSE'}}
        self.assert_refused(data, sources)
        sources['fallback 1.0.0']['licenses'] = [requirement]
        self.render(data, sources)
        self.assert_attributed('fallback 1.0.0', line)

    def test_missing_per_package_provenance_fails(self):
        data = report(package('missing', self.root))
        del data['licenses'][0]['used_by'][0]['path']
        self.assert_refused(data, {})

    def test_aws_combined_notice_requires_a_grant_without_fallback(self):
        data = report(package('aws-lc-sys', self.root))
        self.assert_refused(data, {})
        line = 'Copyright 2026 Upstream Authors'
        license_file = self.root / 'LICENSE'
        license_file.write_text(line, encoding='utf-8')
        sources = {'aws-lc-sys 1.0.0': {'licenses': ['MIT'], 'package_file': 'LICENSE'}}
        self.assert_refused(data, sources)
        license_file.write_text(f'{line}\nPermission is hereby granted, free of charge.\n', encoding='utf-8')
        self.render(data, sources)
        self.assert_attributed('aws-lc-sys 1.0.0', line)

    def test_standard_mit_is_labelled_and_attributed(self):
        pkg = package('unpackaged-mit', self.root)
        pkg['authors'] = ['Fixture Author <fixture@example.invalid>']
        data = report(pkg)
        data['licenses'][0]['used_by'][0]['path'] = None
        sources = {'unpackaged-mit 1.0.0': {'licenses': ['MIT'], 'standard_mit': True}}
        self.render(data, sources)
        self.assert_attributed('unpackaged-mit 1.0.0', 'Copyright (c) Fixture Author')
        self.assertIn('standard MIT text; the crate ships no license text',
                      self.output.read_text(encoding='utf-8'))
