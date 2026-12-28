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
        raise ValueError('GitHub listing reached pagination bound')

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



def tag_ref(api, tag):
    if not TAG.fullmatch(tag):
        raise ValueError('expected stable vX.Y.Z tag')
    ref = api.get(f'git/ref/tags/{tag}')
    obj = ref['object']
    if ref.get('ref') != f'refs/tags/{tag}' or obj.get('type') != 'tag' or not SHA.fullmatch(obj.get('sha', '')):
        raise ValueError(f'{tag} must name an annotated tag object')
    return obj['sha']


def require_tag_ref(api, tag, expected):
    if tag_ref(api, tag) != expected:
        raise ValueError(f'{tag}: tag object changed before publication')


def tag_candidate(api, tag):
    object_sha = tag_ref(api, tag)
    obj = api.get(f'git/tags/{object_sha}')
    target = obj['object']
    if (obj.get('sha') != object_sha or obj.get('tag') != tag or target.get('type') != 'commit'
            or not SHA.fullmatch(target.get('sha', ''))):
        raise ValueError(f'{tag}: annotated tag must have the same name and directly target a commit')

    def field(name, pattern):
        rows = [line for line in obj['message'].splitlines() if re.match(rf'^\s*{name}\s*:', line, re.I)]
        match = re.fullmatch(rf'{name}: ({pattern})', rows[0]) if len(rows) == 1 else None
        if not match:
            raise ValueError(f'{tag}: expected exactly one valid {name} line')
        return match[1]

    return object_sha, target['sha'], int(field('Candidate-Run', r'[1-9][0-9]{0,19}')), field('Candidate-Sums', r'[0-9a-f]{64}')


def verify_candidate(api, sha, tag, identifier, sums_digest):
    if (not SHA.fullmatch(sha) or not TAG.fullmatch(tag) or not re.fullmatch(r'[0-9a-f]{64}', sums_digest)
            or not 0 < identifier < 10**20):
        raise ValueError('expected exact commit SHA, stable tag, candidate run ID and SHA256SUMS digest')
    run = api.run(identifier)
    if (run.get('id') != identifier or run.get('event') != 'workflow_dispatch'
            or run.get('path') != '.github/workflows/release.yml' or run.get('head_branch') != 'main'
            or run.get('head_repository', {}).get('full_name') != api.repo
            or run.get('repository', {}).get('full_name') != api.repo):
        raise ValueError(f'candidate run {identifier}: not a release workflow dispatch from this repository main')
    if run.get('status') != 'completed' or run.get('conclusion') != 'success':
        raise ValueError(f'candidate run {identifier}: not completed successfully')
    attempt = run['run_attempt']
    jobs = api.jobs(identifier, attempt)
    for name in sorted(REQUIRED_JOBS):
        rows = [job for job in jobs if job['name'] == name]
        if len(rows) != 1 or rows[0].get('status') != 'completed' or rows[0].get('conclusion') != 'success':
            raise ValueError(f'candidate run {identifier} attempt {attempt}: {name} must have one completed success')
    assembly = next(job for job in jobs if job['name'] == ASSEMBLE_JOB)
    artifacts = api.artifacts(identifier)
    live = [item for item in artifacts if item['name'] == 'candidate-assets' and item.get('expired') is False]
    if len(live) != 1:
        raise ValueError(f'candidate run {identifier}: expected one live candidate-assets artifact, found {len(live)}')

    # GitHub carries successful jobs forward with their original execution times.
    # The proof upload must belong to the assembly that the latest attempt records.
    def from_assembly(item):
        timestamps = (assembly.get('started_at'), item.get('created_at'), assembly.get('completed_at'))
        return (all(isinstance(t, str) and re.fullmatch(r'\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ', t) for t in timestamps)
                and timestamps[0] <= timestamps[1] <= timestamps[2])

    prefix = f'candidate-proof-{sha}-{tag}-a'
    proofs = [(int(match[1]), item) for item in artifacts
              if (match := re.fullmatch(re.escape(prefix) + r'([1-9][0-9]{0,8})', item['name']))
              and int(match[1]) <= attempt and from_assembly(item)]
    if len(proofs) != 1 or proofs[0][1].get('expired') is not False or not from_assembly(live[0]):
        raise ValueError(f'candidate run {identifier}: missing, expired or ambiguous proof/assets for current assembly')
    proof_attempt, proof_artifact = proofs[0]
    proof_files = unzip(api.download(proof_artifact['id']), max_size=65536)
    if set(proof_files) != {'candidate-proof.json'}:
        raise ValueError('invalid candidate provenance artifact')
    proof = json.loads(proof_files['candidate-proof.json'])
    if (proof.get('repository') != api.repo or proof.get('sha') != sha or proof.get('tag') != tag
            or proof.get('run_id') != identifier or proof.get('attempt') != proof_attempt
            or proof.get('asset_id') != live[0]['id']):
        raise ValueError('candidate proof does not match the selected run, source, tag and live assets')
    files = unzip(api.download(live[0]['id']))
    sums = verify_assets(files, tag, proof.get('sums_sha256'))
    if digest(files['SHA256SUMS']) != sums_digest:
        raise ValueError('verified SHA256SUMS digest does not match the requested digest')
    current = api.run(identifier)
    if (current.get('run_attempt') != attempt or current.get('status') != 'completed'
            or current.get('conclusion') != 'success'):
        raise ValueError(f'candidate run {identifier} changed during verification')
    return {'run_id': identifier, 'attempt': attempt, 'sha': sha, 'tag': tag,
            'sums_digest': sums_digest, 'sums': sums}, files


def verify_tag(api, tag):
    object_sha, sha, run, sums = tag_candidate(api, tag)
    result, files = verify_candidate(api, sha, tag, run, sums)
    ci_run, ci_attempt = verify_source_ci(api, sha)
    return dict(result, tag_object=object_sha, ci_run=ci_run, ci_attempt=ci_attempt), files


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest='command', required=True)
    dry = commands.add_parser('verify', help='verify one candidate before tagging')
    dry.add_argument('--sha', required=True)
    dry.add_argument('--run', required=True, type=int)
    dry.add_argument('--sums', required=True)
    tagged = commands.add_parser('verify-tag', help='verify the candidate named by an existing tag')
    tagged.add_argument('--output', required=True, type=Path)
    guard = commands.add_parser('check-tag-ref', help='refuse if the verified tag object moved')
    guard.add_argument('--object', required=True)
    for command in (dry, tagged, guard):
        command.add_argument('--tag', required=True)
    args = parser.parse_args()
    api = GitHub(os.environ['GITHUB_REPOSITORY'], os.environ['GH_TOKEN'])
    if args.command == 'check-tag-ref':
        require_tag_ref(api, args.tag, args.object)
        return
    if args.command == 'verify':
        result, _ = verify_candidate(api, args.sha, args.tag, args.run, args.sums)
    else:
        result, files = verify_tag(api, args.tag)
        args.output.mkdir()
        for name, data in files.items():
            (args.output / name).write_bytes(data)
        if os.environ.get('GITHUB_OUTPUT'):
            with open(os.environ['GITHUB_OUTPUT'], 'a', encoding='utf-8') as out:
                print(f"sha={result['sha']}\ntag_object={result['tag_object']}", file=out)
    print(json.dumps(result, sort_keys=True))


if __name__ == '__main__':
    try:
        main()
    except (ValueError, KeyError, TypeError, AttributeError, OSError, zipfile.BadZipFile) as error:
        print(f'release candidate verification failed: {error}', file=sys.stderr)
        sys.exit(1)
