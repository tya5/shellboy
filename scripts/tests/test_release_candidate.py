import io
import json
from pathlib import Path
import sys
import unittest
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import release_candidate as rc

SHA = 'a' * 40
TAG = 'v1.2.3'
REPO = 'owner/repo'


def archive(files):
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, 'w') as out:
        for name, value in files.items():
            out.writestr(name, value)
    return buffer.getvalue()


class FakeGitHub:
    repo = REPO
    tag_object = 'b' * 40
    run_id = 52184839300

    def __init__(self):
        self.files = {name: name.encode() for name in rc.expected_files(TAG)}
        self.files['SHA256SUMS'] = ''.join(
            f'{rc.digest(data)}  {name}\n' for name, data in sorted(self.files.items())
        ).encode()
        self.sums = rc.digest(self.files['SHA256SUMS'])
        self.ref = {'ref': f'refs/tags/{TAG}', 'object': {'type': 'tag', 'sha': self.tag_object}}
        self.tag = {'sha': self.tag_object, 'tag': TAG, 'object': {'type': 'commit', 'sha': SHA},
                    'message': f'Release {TAG}\n\nCandidate-Run: {self.run_id}\nCandidate-Sums: {self.sums}\n'}
        self.current = {'id': self.run_id, 'event': 'workflow_dispatch', 'head_branch': 'main',
                        'path': '.github/workflows/release.yml',
                        'repository': {'full_name': REPO}, 'head_repository': {'full_name': REPO}}
        self.artifact_rows = []
        self.downloads = {}
        self.source_green = True
        self.add_assembly(self.files)
        for check in rc.INSTALLER_CHECKS:
            self.add_report(check, self.sums)

    def add_artifact(self, name, files):
        identifier = len(self.downloads) + 1
        token = f'{identifier:032x}'
        self.downloads[identifier] = archive(files)
        self.artifact_rows.append({'id': identifier, 'name': f'{name}-{token}', 'expired': False})
        return identifier

    def add_assembly(self, files):
        asset_id = self.add_artifact('candidate-assets', files)
        proof = {'repository': REPO, 'sha': SHA, 'tag': TAG, 'run_id': self.run_id,
                 'asset_id': asset_id, 'sums_sha256': rc.digest(files['SHA256SUMS'])}
        self.add_artifact('candidate-proof', {'candidate-proof.json': json.dumps(proof)})
        return asset_id

    def add_report(self, check, sums):
        report = json.dumps({'tag': TAG, 'sums_sha256': sums})
        return self.add_artifact(f'candidate-installer-{check}', {'candidate-installer-result.json': report})

    def get(self, path):
        return {f'git/ref/tags/{TAG}': self.ref, f'git/tags/{self.tag_object}': self.tag}[path]

    def run(self, identifier):
        return {self.run_id: self.current}[identifier]

    def artifacts(self, identifier):
        return {self.run_id: self.artifact_rows}[identifier]

    def jobs(self, identifier, attempt):
        if identifier == 20 and attempt == 1:
            return [{'name': name, 'status': 'completed', 'conclusion': 'success'} for name in rc.SOURCE_CI_JOBS]
        return []

    def ci_runs(self, sha):
        return [{'id': 20, 'head_sha': SHA, 'path': '.github/workflows/ci.yml', 'run_attempt': 1,
                 'status': 'completed', 'conclusion': 'success' if self.source_green else 'failure'}]

    def download(self, identifier):
        return self.downloads[identifier]


class CandidateTests(unittest.TestCase):
    def setUp(self):
        self.api = FakeGitHub()

    def dry_run(self):
        return rc.verify_candidate(self.api, SHA, TAG, self.api.run_id, self.api.sums)

    def test_partial_rerun_adds_the_missing_report_for_original_bytes(self):
        self.api.artifact_rows.pop()
        with self.assertRaises(ValueError) as error:
            self.dry_run()
        self.assertIn('windows-latest pwsh', str(error.exception))
        self.api.add_report('windows-latest-pwsh', self.api.sums)
        result, files = self.dry_run()
        self.assertEqual(result['run_id'], self.api.run_id)
        self.assertEqual(files, self.api.files)

    def test_tagged_publication_uses_the_annotated_object(self):
        result, files = rc.verify_tag(self.api, TAG)
        self.assertEqual((result['tag_object'], result['sha'], result['ci_run']), (self.api.tag_object, SHA, 20))
        self.assertEqual(files, self.api.files)
        self.api.tag['object']['type'] = 'tag'
        with self.assertRaises(ValueError):
            rc.verify_tag(self.api, TAG)

    def test_missing_duplicate_and_malformed_tag_lines_refuse(self):
        message = self.api.tag['message']
        for key in ('Candidate-Run', 'Candidate-Sums'):
            original = next(line for line in message.splitlines() if line.startswith(key))
            for replacement in ('', original + '\n' + original, f'{key}: invalid'):
                with self.subTest(key=key, replacement=replacement):
                    self.api.tag['message'] = message.replace(original, replacement)
                    with self.assertRaises(ValueError) as error:
                        rc.verify_tag(self.api, TAG)
                    self.assertIn(key, str(error.exception))

    def test_tag_digest_mismatch_refuses(self):
        self.api.tag['message'] = self.api.tag['message'].replace(self.api.sums, 'c' * 64)
        with self.assertRaises(ValueError):
            rc.verify_tag(self.api, TAG)

    def test_new_assembly_cannot_publish_other_bytes(self):
        new_files = dict(self.api.files)
        del new_files['SHA256SUMS']
        new_files['install.sh'] = b'new installer'
        new_files['SHA256SUMS'] = ''.join(
            f'{rc.digest(data)}  {name}\n' for name, data in sorted(new_files.items())
        ).encode()
        self.api.add_assembly(new_files)
        _, files = self.dry_run()
        self.assertEqual(files, self.api.files)
        new_sums = rc.digest(new_files['SHA256SUMS'])
        with self.assertRaises(ValueError):
            rc.verify_candidate(self.api, SHA, TAG, self.api.run_id, new_sums)
        for check in rc.INSTALLER_CHECKS:
            self.api.add_report(check, new_sums)
        _, files = rc.verify_candidate(self.api, SHA, TAG, self.api.run_id, new_sums)
        self.assertEqual(files, new_files)

    def test_no_live_assembly_copy_refuses(self):
        self.api.artifact_rows[0]['expired'] = True
        with self.assertRaises(ValueError):
            self.dry_run()

    def test_two_live_assembly_copies_pass(self):
        self.api.add_assembly(self.api.files)
        _, files = self.dry_run()
        self.assertEqual(files, self.api.files)

    def test_live_assembly_copy_passes_after_older_copy_expires(self):
        self.api.add_assembly(self.api.files)
        self.api.artifact_rows[0]['expired'] = True
        _, files = self.dry_run()
        self.assertEqual(files, self.api.files)

    def test_red_source_ci_refuses_before_tagging(self):
        self.api.source_green = False
        with self.assertRaises(ValueError):
            self.dry_run()

    def test_tag_push_refuses_if_tag_moved_before_verification(self):
        rc.verify_tag(self.api, TAG, event_sha=SHA)
        with self.assertRaises(ValueError):
            rc.verify_tag(self.api, TAG, event_sha='d' * 40)

    def test_corrupt_live_copy_refuses_without_trying_another(self):
        self.api.add_assembly(self.api.files)
        asset_id = self.api.artifact_rows[0]['id']
        self.api.downloads[asset_id] = archive(dict(self.api.files, **{'install.sh': b'changed'}))
        with self.assertRaises(ValueError):
            self.dry_run()

    def test_ref_changed_before_write_refuses(self):
        result, _ = rc.verify_tag(self.api, TAG)
        rc.require_tag_ref(self.api, TAG, result['tag_object'])
        self.api.ref['object']['sha'] = 'd' * 40
        with self.assertRaises(ValueError):
            rc.require_tag_ref(self.api, TAG, result['tag_object'])

    def test_zip_path_traversal_fails(self):
        with self.assertRaises(ValueError):
            rc.unzip(archive({'../file': b'x'}))


class SourceCITests(unittest.TestCase):
    # Field projections of the CI workflow-runs and attempt-jobs REST responses.
    # Run 51908492355 attempt 2 recorded all nine green, with unrelated skips.
    def setUp(self):
        self.run = {'id': 51908492355, 'head_sha': SHA, 'path': '.github/workflows/ci.yml',
                    'run_attempt': 2, 'status': 'completed', 'conclusion': 'success'}
        self.job_rows = [{'name': name, 'status': 'completed', 'conclusion': 'success', 'run_attempt': 2}
                     for name in ('quality', 'check (ubuntu-latest)', 'check (ubuntu-latest shard 2)',
                                  'check (windows-latest)', 'check (windows-latest shard 2)',
                                  'check (macos-latest)', 'check (macos-latest shard 2)',
                                  'check (macos-latest shard 3)', 'check (macOS DB observation)')]
        self.job_rows.append({'name': 'footprint', 'status': 'completed', 'conclusion': 'skipped', 'run_attempt': 2})

    def ci_runs(self, sha):
        return [self.run]

    def jobs(self, identifier, attempt):
        return {(self.run['id'], self.run['run_attempt']): self.job_rows}[identifier, attempt]

    def verify(self):
        return rc.verify_source_ci(self, SHA)

    def assert_refuses_job(self, name):
        with self.assertRaises(ValueError) as error:
            self.verify()
        self.assertIn(name, str(error.exception))

    def test_all_green(self):
        self.assertEqual(self.verify(), (self.run['id'], 2))

    def test_missing_quality(self):
        self.job_rows.pop(0)
        self.assert_refuses_job('quality')

    def test_skipped_required_job(self):
        self.job_rows[0]['conclusion'] = 'skipped'
        self.assert_refuses_job('quality')

    def test_duplicate_required_job_is_ambiguous(self):
        green = dict(self.job_rows[0])
        for first_outcome in ('success', 'skipped', 'cancelled'):
            with self.subTest(first_outcome=first_outcome):
                self.job_rows[0]['conclusion'] = first_outcome
                self.job_rows.append(green)
                self.assert_refuses_job('quality')
                self.job_rows.pop()

    def test_cancelled_then_same_sha_rerun_passes(self):
        # The run listing advances to the new attempt; the cancelled attempt is
        # still addressable by ID and attempt but is no longer the latest one.
        self.run.update(run_attempt=1, conclusion='cancelled')
        job = self.job_rows[-2]
        for item in self.job_rows:
            item['run_attempt'] = 1
        job['conclusion'] = 'cancelled'
        self.assert_refuses_job('check (macOS DB observation)')
        self.run.update(run_attempt=2, conclusion='success')
        self.job_rows = [dict(item, run_attempt=2) for item in self.job_rows]
        self.job_rows[-2]['conclusion'] = 'success'
        self.assertEqual(self.verify(), (self.run['id'], 2))

    def test_green_on_another_sha_does_not_qualify(self):
        self.run['head_sha'] = 'b' * 40
        with self.assertRaises(ValueError):
            self.verify()


class PaginationTests(unittest.TestCase):
    def test_pagination_and_bound(self):
        api = rc.GitHub(REPO, 'not-a-real-token')
        seen = []
        def get(path):
            seen.append(path)
            return {'items': list(range(100)) if len(seen) < 3 else [100]}
        api.get = get
        self.assertEqual(len(api.pages('something', 'items')), 201)
        api.get = lambda path: {'items': list(range(100))}
        with self.assertRaisesRegex(ValueError, 'pagination bound'):
            api.pages('something', 'items')


if __name__ == '__main__':
    unittest.main()
