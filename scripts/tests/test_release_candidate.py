import io
import json
from pathlib import Path
import sys
import unittest
import urllib.error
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


def run(identifier):
    return {'id': identifier, 'created_at': f'2026-01-{identifier:02}T00:00:00Z',
            'run_attempt': 1, 'status': 'completed', 'conclusion': 'success',
            'event': 'workflow_dispatch', 'path': '.github/workflows/release.yml',
            'head_branch': 'main', 'head_repository': {'full_name': REPO}}


class FakeGitHub:
    repo = REPO

    def __init__(self):
        self.runs_data = [run(2)]
        self.files = {name: name.encode() for name in rc.expected_files(TAG)}
        self.files['SHA256SUMS'] = ''.join(
            f'{rc.digest(data)}  {name}\n' for name, data in sorted(self.files.items())
        ).encode()
        self.data = {}
        self.artifacts_data = {}
        self.add_candidate(2)
        self.changed = False
        self.legacy_identity = "success"

    def add_candidate(self, identifier, expired=False, *, attempt=1, files=None):
        proof_id = identifier * 10 if attempt == 1 else identifier * 100 + 2 * attempt
        asset_id = proof_id + 1
        files = self.files if files is None else files
        proof = {'repository': REPO, 'sha': SHA, 'tag': TAG, 'run_id': identifier,
                 'attempt': attempt, 'asset_id': asset_id,
                 'sums_sha256': rc.digest(files['SHA256SUMS'])}
        self.data[proof_id] = archive({'candidate-proof.json': json.dumps(proof)})
        self.data[asset_id] = archive(files)
        self.artifacts_data.setdefault(identifier, []).extend([
            {'id': proof_id, 'name': f'candidate-proof-{SHA}-{TAG}-a{attempt}', 'expired': False},
            {'id': asset_id, 'name': 'candidate-assets', 'expired': expired},
        ])

    def runs(self): return self.runs_data
    def artifacts(self, identifier): return self.artifacts_data[identifier]
    def download(self, identifier): return self.data[identifier]
    def jobs(self, identifier, attempt):
        candidate = next(r for r in self.runs_data if r['id'] == identifier)
        if attempt != candidate['run_attempt']:
            return []
        return [dict(name=name, conclusion='success', steps=
                     [{'name': 'Record candidate identity', 'conclusion': self.legacy_identity}]
                     if name == rc.ASSEMBLE_JOB else []) for name in rc.REQUIRED_JOBS]
    def run(self, identifier):
        current = dict(next(r for r in self.runs_data if r['id'] == identifier))
        if self.changed:
            current['run_attempt'] = 2
        return current


class PlanTests(unittest.TestCase):
    def setUp(self): self.api = FakeGitHub()

    def plan(self): return rc.plan(self.api, SHA, TAG)

    def test_reuse_is_byte_identical(self):
        result = self.plan()
        self.assertEqual(result['route'], 'reuse')
        self.assertEqual(result['files'], self.api.files)

    def test_partial_rerun_reuses_original_checked_files(self):
        self.api.runs_data[0]['run_attempt'] = 3
        result = self.plan()
        self.assertEqual(result['route'], 'reuse')
        self.assertEqual(result['attempt'], 3)
        self.assertEqual(result['files'], self.api.files)

    def test_rerun_assembly_uses_newer_proof(self):
        self.api.runs_data[0]['run_attempt'] = 3
        new_files = dict(self.api.files)
        del new_files['SHA256SUMS']
        new_files['install.sh'] = b'reassembled installer'
        new_files['SHA256SUMS'] = ''.join(
            f'{rc.digest(data)}  {name}\n' for name, data in sorted(new_files.items())
        ).encode()
        self.api.add_candidate(2, attempt=2, files=new_files)
        self.assertEqual(self.plan()['files'], new_files)

    def test_known_candidate_without_provenance_refuses_build(self):
        self.api.runs_data[0]['display_title'] = f'Candidate {SHA} {TAG}'
        self.api.artifacts_data[2].pop(0)
        with self.assertRaises(ValueError) as error:
            self.plan()
        self.assertIn('provenance', str(error.exception))

    def test_legacy_candidate_without_proof_refuses_build(self):
        self.api.runs_data[0]['display_title'] = 'Release binaries'
        self.api.artifacts_data[2] = []
        with self.assertRaises(ValueError) as error:
            self.plan()
        self.assertIn(str(self.api.runs_data[0]['id']), str(error.exception))

    def test_legacy_non_candidate_without_proof_allows_build(self):
        self.api.runs_data[0]['display_title'] = 'Release binaries'
        self.api.artifacts_data[2] = []
        self.api.legacy_identity = 'skipped'
        self.assertEqual(self.plan()['route'], 'build')

    def test_older_matching_run_without_remaining_assets_does_not_block(self):
        self.api.runs_data.append(dict(run(1), display_title=f'Candidate {SHA} {TAG}'))
        self.api.artifacts_data[1] = []
        self.assertEqual(self.plan()['run_id'], 2)

    def test_older_matching_assets_without_proof_refuse(self):
        self.api.runs_data.append(dict(run(1), display_title=f'Candidate {SHA} {TAG}'))
        self.api.add_candidate(1)
        self.api.artifacts_data[1].pop(0)
        with self.assertRaises(ValueError):
            self.plan()

    def test_no_match_builds(self):
        self.api.runs_data = []
        self.assertEqual(self.plan()['route'], 'build')

    def test_expired_asset_fails_with_recovery(self):
        self.api.runs_data[0]['run_attempt'] = 3
        self.api.artifacts_data[2][1]['expired'] = True
        with self.assertRaises(ValueError):
            self.plan()

    def test_missing_asset_fails(self):
        self.api.artifacts_data[2].pop()
        with self.assertRaisesRegex(ValueError, 'missing or expired'):
            self.plan()

    def test_unavailable_asset_fails(self):
        old = self.api.download
        def download(identifier):
            if identifier == 21:
                raise urllib.error.HTTPError('https://example.com', 410, 'expired', {}, None)
            return old(identifier)
        self.api.download = download
        with self.assertRaisesRegex(ValueError, 'unavailable; rerun candidate.sh'):
            self.plan()

    def test_proof_expired_fails(self):
        self.api.artifacts_data[2][0]['expired'] = True
        with self.assertRaisesRegex(ValueError, 'provenance expired'):
            self.plan()

    def test_checksum_corruption_fails(self):
        self.api.files['install.sh'] = b'corrupt'
        self.api.data[21] = archive(self.api.files)
        with self.assertRaisesRegex(ValueError, 'checksum mismatch'):
            self.plan()

    def test_wrong_provenance_fails(self):
        self.api.data[20] = archive({'candidate-proof.json': '{}'})
        with self.assertRaisesRegex(ValueError, 'provenance does not match'):
            self.plan()

    def test_rerun_race_fails(self):
        self.api.changed = True
        with self.assertRaisesRegex(ValueError, 'changed during'):
            self.plan()

    def test_multiple_available_candidates_fail(self):
        self.api.runs_data.append(dict(run(1), run_attempt=3))
        self.api.add_candidate(1)
        with self.assertRaises(ValueError):
            self.plan()

    def test_replacement_after_expiry_succeeds(self):
        self.api.runs_data.append(run(1))
        self.api.add_candidate(1, expired=True)
        self.assertEqual(self.plan()['run_id'], 2)

    def test_non_main_run_cannot_assert_candidate(self):
        self.api.runs_data[0]['head_branch'] = 'untrusted'
        self.assertEqual(self.plan()['route'], 'build')

    def test_zip_path_traversal_fails(self):
        with self.assertRaisesRegex(ValueError, 'member path'):
            rc.unzip(archive({'../file': b'x'}))

    def test_api_error_fails(self):
        def fail(): raise OSError('API unavailable')
        self.api.runs = fail
        with self.assertRaisesRegex(OSError, 'API unavailable'):
            self.plan()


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
