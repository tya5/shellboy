"""Verify the exact --version output against the selected release source."""
import argparse
import json
from pathlib import Path
import subprocess


def version_line(version, protocol):
    """The one line `shellboy --version` prints; the installers accept it (#771)."""
    return f'shellboy {version} (protocol {protocol})'


def verify_version(binary, version, schema):
    protocol = json.loads(schema.read_text(encoding='utf-8'))['protocol_version']
    if type(protocol) is not int or not 0 <= protocol <= 0xffffffff:
        raise ValueError(f'invalid IPC version in {schema}: {protocol!r}')
    expected = version_line(version, protocol)
    actual = subprocess.check_output([str(binary.resolve()), '--version'], text=True)
    if actual != expected + '\n':
        raise ValueError(f'{binary}: expected {expected!r} on one line, got {actual!r}')
    return expected


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--expected-version', required=True)
    parser.add_argument('--schema', type=Path, required=True)
    args = parser.parse_args()
    print(verify_version(args.binary, args.expected_version, args.schema))


if __name__ == '__main__':
    main()
