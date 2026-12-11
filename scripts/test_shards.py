#!/usr/bin/env python3
"""Resolve complete native test shards from Cargo's workspace inventory."""
import argparse
import json
import subprocess


INTEGRATION = 'test:integration'
# Move the two measured standalone workloads without rebuilding either heavy harness.
MACOS_SHARD_2 = {INTEGRATION, 'test:termination_signals', 'test:tool_group_crash_recovery'}


def inventory(os_name):
    result = subprocess.run(
        ['cargo', 'metadata', '--locked', '--no-deps', '--format-version', '1'],
        check=True, capture_output=True, text=True,
    )
    metadata = json.loads(result.stdout)
    return workspace_targets(metadata, os_name)


def workspace_targets(metadata, os_name):
    targets = set()
    for package in metadata['packages']:
        if package['id'] not in metadata['workspace_members']:
            continue
        for target in package['targets']:
            kind = target['kind'][0]
            # Preserve the existing OS coverage: the former --all-targets
            # jobs include examples even when their default test flag is off.
            if target.get('required-features') or not (
                    target['test'] or (kind in ('example', 'bench') and os_name != 'macOS')):
                continue
            key = f"{kind}:{target['name']}"
            if key in targets:
                raise ValueError(f'duplicate workspace test target {key}')
            targets.add(key)
    return targets


def partition(os_name, targets):
    if INTEGRATION not in targets:
        raise ValueError(f'missing measured target {INTEGRATION}')
    # Other macOS targets keep their default placement; this is not an inventory.
    second = (targets & MACOS_SHARD_2 if os_name == 'macOS'
              else {target for target in targets if target.startswith('test:')})
    first = targets - second
    if not first:
        raise ValueError('native test shard 1 is empty')
    return {'1': first, '2': second}


def shard_targets(os_name, shard):
    return partition(os_name, inventory(os_name))[shard]


def target_args(targets):
    args = ['--workspace']
    for target in sorted(targets):
        kind, name = target.split(':', 1)
        if kind in ('lib', 'proc-macro'):
            if '--lib' not in args:
                args.append('--lib')
        elif kind in ('bin', 'example', 'test', 'bench'):
            args.extend([f'--{kind}', name])
        else:
            raise ValueError(f'unsupported Cargo test target {target}')
    return args


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--os', required=True, choices=['Linux', 'macOS', 'Windows'])
    parser.add_argument('--shard', required=True, choices=['1', '2'])
    args = parser.parse_args()
    try:
        print(' '.join(target_args(shard_targets(args.os, args.shard))))
    except (ValueError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error)) from error


if __name__ == '__main__':
    main()
