#!/usr/bin/env python3
"""Fetch digest-pinned native Linux x64 executables without running installers."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import shutil
import sys
import tarfile
from urllib.request import urlopen

# Stable releases resolved 2026-12-26 UTC. npm values are registry SRI digests;
# GitHub values are published release asset SHA-256 digests.
PINS = {
    'shellboy': ('0.31.0', 'https://github.com/tya5/shellboy/releases/download/v0.31.0/shellboy-v0.31.0-x86_64-unknown-linux-gnu.tar.gz',
                 'sha256', 'd7917d99561ab6e5764c6be915dc652ff42a920b9294aedcfc03a8e2fc13c139', 'shellboy'),
    'claude-code': ('2.1.358', 'https://registry.npmjs.org/@anthropic-ai/claude-code-linux-x64/-/claude-code-linux-x64-2.1.358.tgz',
                    'sha512', 'hJzq7K+oWwLZAe6VlpCAvk2WE3ZQKybzSveBE3a+9VD5ICQHkoc+J5wu1aiabJuTafMImHES9i9CQYI6LfF1KA==', 'claude'),
    'codex': ('0.180.0', 'https://registry.npmjs.org/@openai/codex/-/codex-0.180.0-linux-x64.tgz',
              'sha512', 'J4NDVus5omTCK+onN+a8KFUcXmP2ddc3FB/FPikrGQfIU5eJyMZ/5gu5bvp49+9pbbvx2YwO6VDMqmT+arcyQg==', 'codex'),
    'opencode': ('1.19.6', 'https://registry.npmjs.org/opencode-linux-x64/-/opencode-linux-x64-1.19.6.tgz',
                 'sha512', 'SUQS023u46+2+wMUej1Cm8VSFpHUd2c6cO4m2r7suRaCgrdIjR1iXr7ebl31xb/gHzaYS65xnj1fxRqHpzhU1A==', 'opencode'),
    'jcode': ('1.11.7', 'https://github.com/1jehuang/jcode/releases/download/v1.11.7/jcode-linux-x86_64.tar.gz',
              'sha256', 'b8188deb7f65b1297570bfff213e8e891538895ecf7719018e89810132c7372f', 'jcode-linux-x86_64.bin'),
}


def verify(archive, algorithm, expected):
    with archive.open('rb') as handle:
        digest = hashlib.file_digest(handle, algorithm)
    actual = digest.hexdigest() if algorithm == 'sha256' else base64.b64encode(digest.digest()).decode('ascii')
    if actual != expected:
        raise ValueError(f'{algorithm} digest mismatch')


def extract_binary(archive, filename, target):
    with tarfile.open(archive, 'r:gz') as tar:
        members = [member for member in tar if member.isfile() and Path(member.name).name == filename]
        if len(members) != 1:
            raise ValueError(f'expected one regular archive member named {filename}, found {len(members)}')
        with tar.extractfile(members[0]) as source, target.open('xb') as output:
            shutil.copyfileobj(source, output)
    target.chmod(0o755)
    with target.open('rb') as handle:
        return hashlib.file_digest(handle, 'sha256').hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('prefix', type=Path, help='New directory to install into')
    args = parser.parse_args()
    if sys.platform != 'linux' or os.uname().machine != 'x86_64':
        parser.error('Pinned artifacts are Linux x86_64 only')
    prefix = args.prefix.resolve()
    prefix.mkdir(parents=True, exist_ok=False)
    provenance, arguments = {}, []
    for name, (version, url, algorithm, digest, filename) in PINS.items():
        path = prefix / name
        entry = {'version': version, 'archive_url': url, 'integrity_algorithm': algorithm,
                 'archive_integrity': digest}
        provenance[name] = entry
        archive = prefix / 'download.tgz'
        try:
            with urlopen(url, timeout=120) as response, archive.open('xb') as output:
                shutil.copyfileobj(response, output)
            verify(archive, algorithm, digest)
            entry['executable_sha256'] = extract_binary(archive, filename, path)
            arguments.extend(['--agent', f'{name}={path}'])
        except (OSError, ValueError, tarfile.TarError) as error:
            entry['error'] = f'{type(error).__name__}: {error}'
        finally:
            archive.unlink(missing_ok=True)
    (prefix / 'provenance.json').write_text(json.dumps({'agents': provenance}, indent=2) + '\n')
    (prefix / 'agents.args').write_text(''.join(f'{line}\n' for line in arguments))
    print(json.dumps(provenance, indent=2))


if __name__ == '__main__':
    main()
