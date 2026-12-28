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
SOURCE_CI_PATH = '.github/workflows/ci.yml'
SOURCE_CI_JOBS = (
    'quality',
    'check (ubuntu-latest)', 'check (ubuntu-latest shard 2)',
    'check (windows-latest)', 'check (windows-latest shard 2)',
    'check (macos-latest)', 'check (macos-latest shard 2)',
    'check (macos-latest shard 3)', 'check (macOS DB observation)',
)

INSTALLER_CHECKS = ('ubuntu-22.04-sh', 'macos-15-sh', 'windows-latest-powershell', 'windows-latest-pwsh')


def evidence(api, artifact, member):
    files = unzip(api.download(artifact['id']), max_size=65536)
    if set(files) != {member}:
        raise ValueError(f'invalid candidate evidence: {artifact["name"]}')
    result = json.loads(files[member])
    if not isinstance(result, dict) or not re.fullmatch(r'[0-9a-f]{64}', result.get('sums_sha256', '')):
        raise ValueError(f'invalid manifest digest in candidate evidence: {artifact["name"]}')
    return result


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
    if (run.get('id') != identifier or run.get('path') != '.github/workflows/release.yml'
            or run.get('repository', {}).get('full_name') != api.repo
            or run.get('head_repository', {}).get('full_name') != api.repo
            or run.get('event') != 'workflow_dispatch' or run.get('head_branch') != 'main'):
        raise ValueError(f'candidate run {identifier}: not a release workflow dispatch from this repository main')
    artifacts = [item for item in api.artifacts(identifier) if item.get('expired') is False]
    matching = []
    for item in artifacts:
        if not re.fullmatch(r'candidate-proof-[0-9a-f]{32}', item['name']):
            continue
        proof = evidence(api, item, 'candidate-proof.json')
        if (proof.get('sums_sha256'), proof.get('sha'), proof.get('tag')) == (sums_digest, sha, tag):
            if proof.get('repository') != api.repo or proof.get('run_id') != identifier:
                raise ValueError(f'candidate run {identifier}: assembly proof has the wrong repository or run')
            matching.append(proof)
    if len(matching) != 1:
        raise ValueError(f'candidate run {identifier}: expected one live assembly proof matching SHA, tag and sums; found {len(matching)}')
    assets = [item for item in artifacts if item['id'] == matching[0].get('asset_id')
              and re.fullmatch(r'candidate-assets-[0-9a-f]{32}', item['name'])]
    if len(assets) != 1:
        raise ValueError(f'candidate run {identifier}: assembly asset missing or expired')
    files = unzip(api.download(assets[0]['id']))
    sums = verify_assets(files, tag, sums_digest)
    for check in INSTALLER_CHECKS:
        pattern = rf'candidate-installer-{re.escape(check)}-[0-9a-f]{{32}}'
        for item in artifacts:
            if not re.fullmatch(pattern, item['name']):
                continue
            report = evidence(api, item, 'candidate-installer-result.json')
            if report['sums_sha256'] != sums_digest:
                continue
            if report.get('tag') != tag:
                raise ValueError(f'candidate run {identifier}: installer report for {check} has the wrong tag')
            break
        else:
            platform, shell = check.rsplit("-", 1)
            raise ValueError(f'candidate run {identifier}: no installer report for {platform} {shell} with these sums')
    ci_run, ci_attempt = verify_source_ci(api, sha)
    return {'run_id': identifier, 'sha': sha, 'tag': tag, 'sums_digest': sums_digest,
            'sums': sums, 'ci_run': ci_run, 'ci_attempt': ci_attempt}, files


def verify_tag(api, tag, event_sha=None):
    object_sha, sha, run, sums = tag_candidate(api, tag)
    if event_sha is not None and event_sha != sha:
        raise ValueError(f'{tag}: annotated tag commit differs from the tag push commit')
    result, files = verify_candidate(api, sha, tag, run, sums)
    return dict(result, tag_object=object_sha), files


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest='command', required=True)
    dry = commands.add_parser('verify', help='verify one candidate before tagging')
    dry.add_argument('--sha', required=True)
    dry.add_argument('--run', required=True, type=int)
    dry.add_argument('--sums', required=True)
    tagged = commands.add_parser('verify-tag', help='verify the candidate named by an existing tag')
    tagged.add_argument('--event-sha')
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
        result, files = verify_tag(api, args.tag, args.event_sha)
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
