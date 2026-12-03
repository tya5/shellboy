import importlib.util
from pathlib import Path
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
         'source_path': 'LICENSE', 'used_by': [{'crate': pkg, 'requirement': 'MIT', 'path': 'LICENSE'} for pkg in packages]}
    ]}


class NoticeTests(unittest.TestCase):
    def test_coalesced_source_path_does_not_mask_another_crates_fallback(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            data = report(package('source-backed', root), package('fallback', root))
            row = data['licenses'][0]
            row['id'] = 'Apache-2.0'
            row['used_by'][0]['requirement'] = 'Apache-2.0'
            requirement = 'Apache-2.0 WITH LLVM-exception'
            row['used_by'][1].update(requirement=requirement, path=None)
            (root / 'LICENSE').write_text('Copyright Fallback Authors', encoding='utf-8')
            sources = {'fallback 1.0.0': {'licenses': ['Apache-2.0'], 'package_file': 'LICENSE'}}
            with self.assertRaises(ValueError):
                notices.collect(data, sources)
            sources['fallback 1.0.0']['licenses'] = [requirement]
            self.assertIn(('Upstream notice', ('fallback 1.0.0',), 'Copyright Fallback Authors'),
                          notices.collect(data, sources))

    def test_missing_per_package_provenance_fails(self):
        data = report(package('missing', Path('unused')))
        del data['licenses'][0]['used_by'][0]['path']
        with self.assertRaises(KeyError):
            notices.collect(data, {})

    def test_aws_combined_notice_is_required_without_fallback(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            data = report(package('aws-lc-sys', root))
            with self.assertRaises(ValueError):
                notices.collect(data, {})
            (root / 'LICENSE').write_text('Upstream attribution', encoding='utf-8')
            sources = {'aws-lc-sys 1.0.0': {'licenses': ['MIT'], 'package_file': 'LICENSE'}}
            self.assertIn(('Upstream notice', ('aws-lc-sys 1.0.0',), 'Upstream attribution'),
                          notices.collect(data, sources))
