#!/usr/bin/env python3
"""Resolve and verify a release candidate without creating a tag or release."""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import re
import sys
import urllib.error
import urllib.request
from urllib.parse import urlsplit
import zipfile

SHA = re.compile(r'[0-9a-f]{40}\Z')
TAG = re.compile(r'v[0-9]+\.[0-9]+\.[0-9]+\Z')
MAX_PAGES = 10
MAX_ARCHIVE = 512 * 1024 * 1024
RELEASE_TARGETS = json.loads(
    (Path(__file__).resolve().parents[1] / ".github/core-release-targets.json").read_text(encoding="utf-8")
)["include"]
ASSEMBLE_JOB = 'Assemble validated archives, installers and SHA256SUMS'
REQUIRED_JOBS = {f"Build {row['target']}" for row in RELEASE_TARGETS} | {
    ASSEMBLE_JOB,
    'Candidate installer ubuntu-22.04 sh', 'Candidate installer macos-15 sh',
    'Candidate installer windows-latest powershell',
    'Candidate installer windows-latest pwsh',
}

SOURCE_CI_PATH = '.github/workflows/ci.yml'
SOURCE_CI_JOBS = (
    'quality',
    'check (ubuntu-latest)', 'check (ubuntu-latest shard 2)',
    'check (windows-latest)', 'check (windows-latest shard 2)',
    'check (macos-latest)', 'check (macos-latest shard 2)',
    'check (macos-latest shard 3)', 'check (macOS DB observation)',
)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def expected_files(tag):
    return {f"shellboy-{tag}-{row['target']}.{row['archive']}" for row in RELEASE_TARGETS} | {
        'install.sh', 'install.ps1',
    }


def verify_assets(files, tag, sums_digest):
    expected = expected_files(tag)
    if set(files) != expected | {'SHA256SUMS'}:
        raise ValueError('candidate asset set is incomplete or unexpected')
    sums = files['SHA256SUMS']
    if digest(sums) != sums_digest:
        raise ValueError('candidate SHA256SUMS digest mismatch')
    entries = {}
    for line in sums.decode('utf-8').splitlines():
        match = re.fullmatch(r'([0-9a-f]{64})  ([^/\\\s]+)', line)
        if not match or match[2] in entries:
            raise ValueError('invalid or duplicate checksum entry')
        entries[match[2]] = match[1]
    if set(entries) != expected:
        raise ValueError('candidate checksum entries differ from expected assets')
    for name, checksum in entries.items():
        if digest(files[name]) != checksum:
            raise ValueError(f'candidate checksum mismatch: {name}')
    return sums.decode('utf-8')


def unzip(data, *, max_size=MAX_ARCHIVE):
    files = {}
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        total = 0
        for info in archive.infolist():
            if info.is_dir() or '/' in info.filename or '\\' in info.filename or info.filename in ('.', '..'):
                raise ValueError('unexpected artifact member path')
            total += info.file_size
            if total > max_size or info.filename in files:
                raise ValueError('artifact is too large or contains duplicate members')
            files[info.filename] = archive.read(info)
    return files


class SafeRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, request, fp, code, msg, headers, newurl):
        redirected = super().redirect_request(request, fp, code, msg, headers, newurl)
        if redirected and urlsplit(request.full_url).netloc != urlsplit(newurl).netloc:
            redirected.remove_header('Authorization')
        return redirected


class GitHub:
    def __init__(self, repo, token):
        if not re.fullmatch(r'[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+', repo):
            raise ValueError('invalid repository')
        self.repo, self.token = repo, token

    def get(self, path, *, binary=False):
        request = urllib.request.Request(
            f'https://api.github.com/repos/{self.repo}/{path}',
            headers={'Authorization': f'Bearer {self.token}',
                     'Accept': 'application/vnd.github+json',
                     'X-GitHub-Api-Version': '2022-11-28',
                     'User-Agent': 'shellboy-release-candidate'})
        with urllib.request.build_opener(SafeRedirect()).open(request, timeout=60) as response:
            data = response.read(MAX_ARCHIVE + 1)
        if len(data) > MAX_ARCHIVE:
            raise ValueError('GitHub response exceeds size limit')
        return data if binary else json.loads(data)

    def pages(self, path, key):
        result = []
        for page in range(1, MAX_PAGES + 1):
            sep = '&' if '?' in path else '?'
            items = self.get(f'{path}{sep}per_page=100&page={page}')[key]
            result.extend(items)
            if len(items) < 100:
                return result
        raise ValueError('candidate search reached pagination bound; cannot prove absence')

    def runs(self):
        return self.pages('actions/workflows/release.yml/runs?event=workflow_dispatch&status=success', 'workflow_runs')

    def ci_runs(self, sha):
        return self.pages(f'actions/workflows/ci.yml/runs?head_sha={sha}&status=completed', 'workflow_runs')

    def run(self, run):
        return self.get(f'actions/runs/{run}')

    def artifacts(self, run):
        return self.pages(f'actions/runs/{run}/artifacts', 'artifacts')

    def jobs(self, run, attempt):
        return self.pages(f'actions/runs/{run}/attempts/{attempt}/jobs', 'jobs')

    def download(self, artifact):
        return self.get(f'actions/artifacts/{artifact}/zip', binary=True)


def verify_source_ci(api, sha):
    """Return the qualifying run and attempt for one exact source commit."""
    if not SHA.fullmatch(sha):
        raise ValueError('expected exact 40-digit source SHA')

    def matches(run):
        return run.get('head_sha') == sha and run.get('path') == SOURCE_CI_PATH

    detail = None
    for run in sorted(api.ci_runs(sha), key=lambda item: item['id'], reverse=True):
        if not matches(run) or run.get('status') != 'completed':
            continue
        identifier, attempt = run['id'], run['run_attempt']
        jobs = api.jobs(identifier, attempt)
        unmet = []
        for name in SOURCE_CI_JOBS:
            results = [job for job in jobs if job['name'] == name]
            if not results:
                unmet.append(f'{name} (missing)')
            elif len(results) != 1:
                unmet.append(f'{name} (ambiguous: {len(results)} results)')
            else:
                job = results[0]
                outcome = job.get('conclusion') if job.get('status') == 'completed' else job.get('status')
                if outcome != 'success':
                    unmet.append(f'{name} ({outcome})')
        if unmet or run.get('conclusion') != 'success':
            if detail is None:
                reason = ', '.join(unmet) if unmet else f'run concluded {run.get("conclusion")}'
                detail = f'run {identifier} attempt {attempt}: {reason}'
            continue
        return identifier, attempt
    raise ValueError(f'no qualifying source CI for {sha}: {detail or "no completed exact-SHA CI run"}')


def candidate_run(api, run):
    return (run.get('status') == 'completed' and run.get('conclusion') == 'success'
            and run.get('event') == 'workflow_dispatch' and run.get('path') == '.github/workflows/release.yml'
            and run.get('head_branch') == 'main' and run.get('head_repository', {}).get('full_name') == api.repo)


def candidate_matches(api, run, artifacts, sha, tag):
    title = re.fullmatch(r'Candidate ([0-9a-f]{40}) (v[0-9]+\.[0-9]+\.[0-9]+)',
                         run.get('display_title') or '')
    if title:
        return title.groups() == (sha, tag)
    identities = {match.groups()[:2] for item in artifacts
                  if (match := re.fullmatch(r'candidate-proof-([0-9a-f]{40})-(v[0-9]+\.[0-9]+\.[0-9]+)-a([1-9][0-9]{0,8})',
                                            item['name'])) and int(match[3]) <= run['run_attempt']}
    if len(identities) == 1:
        return (sha, tag) in identities
    if not identities:
        # Legacy run titles did not expose dispatch inputs. A skipped assembly
        # or identity step proves this was not a candidate dispatch.
        assembly = [job for job in api.jobs(run['id'], run['run_attempt']) if job['name'] == ASSEMBLE_JOB]
        if len(assembly) == 1:
            steps = [step for step in assembly[0].get('steps', []) if step['name'] == 'Record candidate identity']
            if assembly[0].get('conclusion') == 'skipped' or (len(steps) == 1 and steps[0].get('conclusion') == 'skipped'):
                return False
    raise ValueError(f'legacy release run {run["id"]}: cannot establish candidate identity for {sha} {tag}; '
                     f'validate a new candidate before publishing')


def newest_proof(run, artifacts, sha, tag):
    prefix = f'candidate-proof-{sha}-{tag}-a'
    eligible = [(int(suffix), item) for item in artifacts if item['name'].startswith(prefix)
                and re.fullmatch(r'[1-9][0-9]{0,8}', suffix := item['name'][len(prefix):])
                and int(suffix) <= run['run_attempt']]
    if not eligible:
        raise ValueError(f'candidate run {run["id"]}: no eligible provenance artifact for {sha} {tag}')
    attempt = max(attempt for attempt, _ in eligible)
    latest = [item for number, item in eligible if number == attempt]
    if len(latest) != 1:
        raise ValueError(f'candidate run {run["id"]}: duplicate candidate provenance for attempt {attempt}')
    return attempt, latest[0]


def read_proof(api, run, selection, sha, tag):
    attempt, artifact = selection
    try:
        proof_files = unzip(api.download(artifact['id']), max_size=65536)
    except urllib.error.URLError as error:
        raise ValueError(f'candidate run {run["id"]}: provenance unavailable') from error
    if set(proof_files) != {'candidate-proof.json'}:
        raise ValueError(f'candidate run {run["id"]}: invalid candidate provenance artifact')
    proof = json.loads(proof_files['candidate-proof.json'])
    if (proof.get('repository') != api.repo or proof.get('sha') != sha or proof.get('tag') != tag
            or proof.get('run_id') != run['id'] or proof.get('attempt') != attempt
            or not re.fullmatch(r'[0-9a-f]{64}', proof.get('sums_sha256', ''))):
        raise ValueError(f'candidate run {run["id"]}: candidate provenance does not match selected run and tag')
    return proof


def available_assets(artifacts, proof):
    return [item for item in artifacts if item['id'] == proof.get('asset_id')
            and item['name'] == 'candidate-assets' and not item.get('expired')]


def plan(api, sha, tag):
    if not SHA.fullmatch(sha) or not TAG.fullmatch(tag):
        raise ValueError('expected exact 40-digit SHA and stable vX.Y.Z tag')
    runs = sorted((run for run in api.runs() if candidate_run(api, run)),
                  key=lambda run: (run['created_at'], run['id']), reverse=True)
    for index, run in enumerate(runs):
        artifacts = api.artifacts(run['id'])
        if not candidate_matches(api, run, artifacts, sha, tag):
            continue
        selection = newest_proof(run, artifacts, sha, tag)
        if selection[1].get('expired'):
            raise ValueError(f'candidate run {run["id"]}: provenance expired; rerun candidate.sh {sha}, validate the candidate, then rerun release workflow without retagging')
        proof = read_proof(api, run, selection, sha, tag)
        jobs = api.jobs(run['id'], run['run_attempt'])
        passed = {job['name'] for job in jobs if job.get('conclusion') == 'success'}
        if not REQUIRED_JOBS <= passed:
            raise ValueError(f'candidate run {run["id"]}: native build or installer checks not successful')
        if len(available_assets(artifacts, proof)) != 1:
            raise ValueError(f'candidate run {run["id"]}: candidate-assets missing or expired; rerun candidate.sh {sha}, validate the candidate, then rerun release workflow without retagging')
        try:
            files = unzip(api.download(proof['asset_id']))
        except (urllib.error.HTTPError, urllib.error.URLError) as error:
            raise ValueError(f'candidate run {run["id"]}: candidate-assets unavailable; rerun candidate.sh {sha}, validate the candidate, then rerun release workflow without retagging') from error
        sums = verify_assets(files, tag, proof['sums_sha256'])
        for older in runs[index + 1:]:
            older_artifacts = api.artifacts(older['id'])
            if not any(item['name'] == 'candidate-assets' and not item.get('expired') for item in older_artifacts):
                continue
            if not candidate_matches(api, older, older_artifacts, sha, tag):
                continue
            older_selection = newest_proof(older, older_artifacts, sha, tag)
            if older_selection[1].get('expired'):
                raise ValueError(f'candidate run {older["id"]}: available assets have expired provenance')
            older_proof = read_proof(api, older, older_selection, sha, tag)
            if not available_assets(older_artifacts, older_proof):
                raise ValueError(f'candidate run {older["id"]}: cannot resolve available assets to provenance')
            raise ValueError('multiple available candidates match; resolve ambiguity before release')
        current = api.run(run['id'])
        if (current.get('run_attempt') != run['run_attempt'] or current.get('status') != 'completed'
                or current.get('conclusion') != 'success'):
            raise ValueError(f'run {run["id"]} changed during candidate verification; retry')
        return {'route': 'reuse', 'run_id': run['id'], 'attempt': run['run_attempt'],
                'sha': sha, 'tag': tag, 'sums': sums, 'files': files}
    return {'route': 'build', 'sha': sha, 'tag': tag}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--sha', required=True)
    parser.add_argument('--tag', required=True)
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    result = plan(GitHub(os.environ['GITHUB_REPOSITORY'], os.environ['GH_TOKEN']), args.sha, args.tag)
    args.output.mkdir(parents=True, exist_ok=True)
    files = result.pop('files', {})
    for name, data in files.items():
        (args.output / name).write_bytes(data)
    print(json.dumps(result, sort_keys=True))
    if os.environ.get('GITHUB_OUTPUT'):
        with open(os.environ['GITHUB_OUTPUT'], 'a', encoding='utf-8') as out:
            print(f"route={result['route']}", file=out)
            print(f"candidate_run={result.get('run_id', '')}", file=out)
            print(f"candidate_attempt={result.get('attempt', '')}", file=out)


if __name__ == '__main__':
    try:
        main()
    except (ValueError, KeyError, OSError, urllib.error.URLError, zipfile.BadZipFile) as error:
        print(f'release candidate selection failed: {error}', file=sys.stderr)
        sys.exit(1)
