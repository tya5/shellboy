#!/usr/bin/env python3
"""Resolve complete native test shards from Cargo's workspace inventory."""
import argparse
import json
import subprocess


INTEGRATION = 'test:integration'
# Move the two measured standalone workloads without rebuilding either heavy harness.
MACOS_SHARD_2 = {INTEGRATION, 'test:termination_signals', 'test:tool_group_crash_recovery'}
SHARDS = {'Linux': ('1', '2'), 'macOS': ('1', '2', '3'), 'Windows': ('1', '2')}
# Harness splits by libtest name prefix (#717), planned from the measured
# native-test-timings records: {OS: {target: (home shard, {part shard: prefixes})}}.
# A test matching a part's prefix runs only in that part; every other test of
# the harness, including one under a new prefix, stays in the home shard.
# macOS lib:shellboy: `control::` is 50.5% of the measured per-test seconds.
SPLITS = {'macOS': {'lib:shellboy': ('1', {'3': ('control::',)})}}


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
    shards = {'1': first, '2': second}
    for shard in SHARDS[os_name][2:]:
        shards[shard] = set()
    for target, (home, parts) in SPLITS.get(os_name, {}).items():
        if target not in shards[home]:
            raise ValueError(f'split harness {target} is not in its home shard {os_name}/{home}')
        for shard in parts:
            if shard == home or shard not in shards:
                raise ValueError(f'invalid split shard {os_name}/{shard} for {target}')
            shards[shard].add(target)
    for shard, members in shards.items():
        if not members:
            raise ValueError(f'native test shard {os_name}/{shard} is empty')
    return shards


def shard_targets(os_name, shard):
    return partition(os_name, inventory(os_name))[shard]


def filter_args(os_name, shard, target):
    """libtest arguments selecting this shard's part of a split harness."""
    if target not in SPLITS.get(os_name, {}):
        return []
    home, parts = SPLITS[os_name][target]
    if shard == home:
        return [argument for prefixes in parts.values() for prefix in prefixes
                for argument in ('--skip', prefix)]
    return list(parts[shard])


def assigned_shard(os_name, target, name):
    home, parts = SPLITS[os_name][target]
    matches = [shard for shard, prefixes in parts.items() if any(name.startswith(p) for p in prefixes)]
    if len(matches) > 1:
        raise ValueError(f'{target} test {name} matches several split parts {matches}')
    return matches[0] if matches else home


def libtest_selects(name, arguments):
    """libtest semantics without --exact: any filter substring, then no --skip substring."""
    filters, skips, pending = [], [], list(arguments)
    while pending:
        argument = pending.pop(0)
        if argument == '--skip':
            skips.append(pending.pop(0))
        else:
            filters.append(argument)
    return (not filters or any(f in name for f in filters)) and not any(s in name for s in skips)


def split_coverage(os_name, target, names):
    """Map each shard of a split harness to its tests; each test selected exactly once."""
    home, parts = SPLITS[os_name][target]
    selected = {shard: set() for shard in (home, *parts)}
    for name in names:
        expected = assigned_shard(os_name, target, name)
        hits = [shard for shard in selected if libtest_selects(name, filter_args(os_name, shard, target))]
        if hits != [expected]:
            raise ValueError(f'{os_name} {target} test {name} is selected by shards {hits}, '
                             f'planned for shard {expected}')
        selected[expected].add(name)
    return selected


def target_args(targets, workspace=None):
    libraries = {target for target in targets if target.split(':', 1)[0] in ('lib', 'proc-macro')}
    if workspace is not None and libraries and libraries != {
            target for target in workspace if target.split(':', 1)[0] in ('lib', 'proc-macro')}:
        # Cargo has no per-library --lib selector; the split part names its package.
        # Cargo or the runner's build check rejects a library whose package differs.
        if targets != libraries:
            raise ValueError('a partial library selection must not share a shard with other targets')
        return [argument for target in sorted(libraries)
                for argument in ('--package', target.split(':', 1)[1])] + ['--lib']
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
    parser.add_argument('--os', required=True, choices=sorted(SHARDS))
    parser.add_argument('--shard', required=True, choices=['1', '2', '3'])
    args = parser.parse_args()
    if args.shard not in SHARDS[args.os]:
        parser.error(f'{args.os} has shards {", ".join(SHARDS[args.os])}')
    try:
        targets = inventory(args.os)
        print(' '.join(target_args(partition(args.os, targets)[args.shard], targets)))
    except (ValueError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error)) from error


if __name__ == '__main__':
    main()
