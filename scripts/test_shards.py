#!/usr/bin/env python3
"""Select complete Cargo harnesses and verify their native shard inventory."""
import argparse
import json
import subprocess


LEAVES = {'lib:shellboy_protocol', 'lib:shellboy_tui'}
ROOT_LIB = {'lib:shellboy', 'bin:shellboy'}
EXAMPLES = {f'example:{name}' for name in (
    'db_observation_bench', 'preview_gate', 'terminal_fixture', 'visual_fixture',
)}
SMALL_TESTS = {f'test:{name}' for name in (
    'detached_lock', 'termination_signals', 'tool_group_crash_recovery',
)}
INTEGRATION = {'test:integration'}


def shard_targets(os_name, shard):
    # Run 48778262762: Linux/Windows Core lib and integration each consumed
    # roughly half the test time. On macOS move the small integration harnesses
    # off shard 2 and stop building the Core lib there for a now-subsecond test.
    if os_name == 'macOS':
        return ROOT_LIB | LEAVES | SMALL_TESTS if shard == '1' else INTEGRATION
    return ROOT_LIB | LEAVES | EXAMPLES if shard == '1' else INTEGRATION | SMALL_TESTS


def inventory(os_name):
    result = subprocess.run(
        ['cargo', 'metadata', '--locked', '--no-deps', '--format-version', '1'],
        check=True, capture_output=True, text=True,
    )
    packages = json.loads(result.stdout)
    targets = []
    for package in packages['packages']:
        if package['id'] not in packages['workspace_members']:
            continue
        for target in package['targets']:
            kind = target['kind'][0]
            if target.get('required-features'):
                continue
            if target['test'] or (kind == 'example' and os_name != 'macOS'):
                targets.append(f"{kind}:{target['name']}")
    if len(targets) != len(set(targets)):
        raise ValueError('ambiguous workspace test target names')
    return set(targets)


def cargo_args(os_name, shard):
    first, second = (shard_targets(os_name, n) for n in ('1', '2'))
    if first & second:
        raise ValueError('test shard target is duplicated')
    actual = inventory(os_name)
    selected = first | second
    if actual != selected:
        raise ValueError(f'test shard inventory mismatch: missing={sorted(actual - selected)}, '
                         f'extra={sorted(selected - actual)}')
    plan = ['--workspace', '--lib', '--bins'] if shard == '1' else ['-p', 'shellboy']
    targets = shard_targets(os_name, shard)
    if targets & EXAMPLES:
        plan.append('--examples')
    for target in sorted(targets):
        if target.startswith('test:'):
            plan.extend(['--test', target.split(':', 1)[1]])
    return plan


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--os', required=True, choices=['Linux', 'macOS', 'Windows'])
    parser.add_argument('--shard', required=True, choices=['1', '2'])
    args = parser.parse_args()
    try:
        print(' '.join(cargo_args(args.os, args.shard)))
    except ValueError as error:
        raise SystemExit(str(error)) from error


if __name__ == '__main__':
    main()
