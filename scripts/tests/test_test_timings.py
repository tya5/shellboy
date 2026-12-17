"""Protect the CI runner against false success and silently missing suites."""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import sys
import subprocess
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('test_timings', Path(__file__).parents[1] / 'test-timings.py')
runner = importlib.util.module_from_spec(spec)
with patch.object(sys, 'path', [str(Path(runner.__file__).parent), *sys.path]):
    spec.loader.exec_module(runner)


class TimingGateTests(unittest.TestCase):
    def exercise(self, *, failed=False, zero_exact=False, bad_count=False, profile=''):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            artifacts = root / 'artifacts.jsonl'
            artifacts.write_text('\n'.join(json.dumps({
                'reason': 'compiler-artifact', 'executable': target,
                'profile': {'test': True}, 'target': {'kind': ['test'], 'name': target},
            }) for target in ['integration', 'other']), encoding='utf-8')
            names = ['storage::one', 'storage::ignored']
            calls = []

            def listing(binary, ignored=False, filters=()):
                return names[1:] if ignored else names

            def execute(command, log):
                calls.append(command)
                exact = '--exact' in command
                passed = 0 if bad_count or (exact and zero_exact) else 1
                is_failure = failed and command[0] == 'integration'
                if is_failure:
                    text = 'test storage::one ... FAILED\nfailures:\n    storage::one\n    unrelated-diagnostic-token\n'
                    text += 'test result: FAILED. 0 passed; 1 failed; 1 ignored;\n'
                else:
                    text = f'test result: ok. {passed} passed; 0 failed; {0 if exact else 1} ignored;\n'
                log.write_text(text, encoding='utf-8')
                return {'command': command, 'seconds': 0.01,
                        'exit_code': 1 if is_failure else 0, 'log': log.name}

            arguments = ['timings', '--output', str(root / 'results'), '--artifacts', str(artifacts)]
            if profile:
                arguments += ['--per-test', profile]
            with patch.object(sys, 'argv', arguments), patch.object(runner, 'listing', listing), \
                    patch.object(runner, 'run', execute), contextlib.redirect_stdout(io.StringIO()):
                code = runner.main()
            return code, json.loads((root / 'results/results.json').read_text()), calls

    def test_native_shards_discover_future_targets_and_fail_closed_on_artifacts(self):
        shards = sys.modules['test_shards']
        metadata = {'workspace_members': ['root'], 'packages': [{'id': 'root', 'targets': [
            {'kind': ['lib'], 'name': 'shellboy', 'test': True},
            {'kind': ['lib'], 'name': 'other_lib', 'test': True},
            {'kind': ['test'], 'name': 'integration', 'test': True},
            {'kind': ['test'], 'name': 'new_suite', 'test': True},
            {'kind': ['example'], 'name': 'new_example', 'test': False},
            {'kind': ['example'], 'name': 'mac_test_example', 'test': True},
            {'kind': ['test'], 'name': 'feature_only', 'test': True, 'required-features': ['extra']},
        ]}]}
        for os_name in ('Linux', 'macOS', 'Windows'):
            targets = shards.workspace_targets(metadata, os_name)
            with patch.object(shards, 'inventory', return_value=targets):
                plan = {n: runner.shard_targets(os_name, n) for n in shards.SHARDS[os_name]}
                first, second = plan['1'], plan['2']
                self.assertFalse(first & second)
                self.assertEqual(first | second, targets)
                self.assertIn('test:integration', second)
                self.assertNotIn('test:feature_only', targets)
                if os_name == 'macOS':
                    self.assertNotIn('example:new_example', targets)
                    self.assertIn('test:new_suite', first)
                    # Only the split harness is built again for its other part.
                    self.assertEqual(plan['3'], {'lib:shellboy'})
                    self.assertEqual(shards.target_args(plan['3'], targets), ['--package', 'shellboy', '--lib'])
                else:
                    self.assertIn('example:new_example', first)
                    self.assertIn('test:new_suite', second)
                self.assertIn('new_suite', shards.target_args(first if os_name == 'macOS' else second, targets))
                self.assertIn('--workspace', shards.target_args(first, targets))
                for shard, expected in plan.items():
                    runner.verify_shard_targets(expected, os_name, shard)
                    with self.assertRaisesRegex(ValueError, 'build mismatch'):
                        runner.verify_shard_targets(set(), os_name, shard)
                    with self.assertRaisesRegex(ValueError, 'build mismatch'):
                        runner.verify_shard_targets(expected | {'test:extra'}, os_name, shard)
            with patch.object(shards, 'inventory', return_value=targets - {'lib:shellboy'}):
                if os_name in shards.SPLITS:
                    with self.assertRaisesRegex(ValueError, 'split harness'):
                        runner.shard_targets(os_name, '1')
        with self.assertRaisesRegex(ValueError, 'partial library selection'):
            shards.target_args({'lib:shellboy', 'test:integration'}, {'lib:shellboy', 'lib:other'})
        pkg = metadata['packages'][0]
        pkg['targets'].append(pkg['targets'][0])
        with self.assertRaisesRegex(ValueError, 'duplicate workspace test target'):
            shards.workspace_targets(metadata, 'Linux')

    def test_split_filters_select_every_test_exactly_once(self):
        shards = sys.modules['test_shards']
        for os_name, splits in shards.SPLITS.items():
            for target, (home, parts) in splits.items():
                prefixes = [prefix for values in parts.values() for prefix in values]
                # Planned prefixes, a near-miss name, and a module added after the plan.
                names = [f'{prefix}case' for prefix in prefixes] + [
                    prefixes[0].rstrip(':') + '_sibling::case', 'added_after_plan::case', 'top_level_case']
                plan = shards.split_coverage(os_name, target, names)
                self.assertEqual(set().union(*plan.values()), set(names))
                self.assertEqual(sum(len(part) for part in plan.values()), len(names))
                self.assertIn('added_after_plan::case', plan[home])
                for shard, part in plan.items():
                    selected = {name for name in names
                                if shards.libtest_selects(name, shards.filter_args(os_name, shard, target))}
                    self.assertEqual(selected, part)
                # libtest matches substrings: a nested module of the same name fails closed.
                with self.assertRaisesRegex(ValueError, 'selected by shards'):
                    shards.split_coverage(os_name, target, [f'outer::{prefixes[0]}case'])

    def test_all_os_workflow_matrix_runs_every_planned_shard(self):
        shards = sys.modules['test_shards']
        workflow = (Path(__file__).parents[2] / '.github/workflows/ci.yml').read_text(encoding='utf-8')
        runner_os = {'Linux': 'ubuntu-latest', 'macOS': 'macos-latest', 'Windows': 'windows-latest'}
        for os_name, numbers in shards.SHARDS.items():
            for number in numbers:
                job = f'check ({runner_os[os_name]}{"" if number == "1" else f" shard {number}"})'
                self.assertIn(f'{{"os":"{runner_os[os_name]}","job":"{job}","shard":"{number}"}}', workflow)

    def test_split_runner_runs_only_its_part_and_rejects_filter_drift(self):
        shards = sys.modules['test_shards']
        names = ['control::driver::slow', 'control::db::other', 'storage::case', 'new_module::case']
        for honest in (True, False):
            with self.subTest(honest=honest), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                artifacts = root / 'artifacts.jsonl'
                artifacts.write_text(json.dumps({
                    'reason': 'compiler-artifact', 'executable': 'lib', 'profile': {'test': True},
                    'target': {'kind': ['lib'], 'name': 'shellboy'}}) + '\n', encoding='utf-8')
                calls = []

                def listing(binary, ignored=False, filters=()):
                    if ignored:
                        return []
                    return [n for n in names if not honest or shards.libtest_selects(n, filters)]

                def execute(command, log):
                    calls.append(command)
                    log.write_text('test result: ok. 2 passed; 0 failed; 0 ignored;\n', encoding='utf-8')
                    return {'command': command, 'seconds': 0.01, 'exit_code': 0, 'log': log.name}

                arguments = ['timings', '--output', str(root / 'results'), '--artifacts', str(artifacts),
                             '--os', 'macOS', '--shard', '3']
                with patch.object(sys, 'argv', arguments), patch.object(runner, 'listing', listing), \
                        patch.object(runner, 'run', execute), \
                        patch.object(shards, 'inventory', return_value={'lib:shellboy', 'test:integration'}), \
                        contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                    code = runner.main()
                result = json.loads((root / 'results/results.json').read_text())
                if honest:
                    self.assertEqual(code, 0, result['failures'])
                    self.assertEqual(calls, [['lib', '-Zunstable-options', '--report-time', 'control::']])
                    self.assertEqual(result['tests'], ['lib:shellboy::control::db::other',
                                                       'lib:shellboy::control::driver::slow'])
                else:
                    self.assertEqual(code, 1)
                    self.assertIn('filters differ from the plan', result['failures'][0]['error'])
                    self.assertEqual(calls, [])

    def test_added_module_prefix_preserves_identity(self):
        self.assertEqual(runner.identities('test:storage', ['case']),
                         runner.identities('test:integration', ['storage::case']))

    def test_inventory_and_ignored_are_recorded(self):
        code, result, calls = self.exercise()
        self.assertEqual(code, 0)
        self.assertEqual(len(result['tests']), 4)
        self.assertEqual(len(result['ignored']), 2)
        self.assertEqual(len(calls), 2)

    def test_failure_keeps_names_and_runs_later_harness(self):
        code, result, calls = self.exercise(failed=True)
        self.assertEqual(code, 1)
        self.assertEqual(result['failures'][0]['tests'], ['storage::one'])
        self.assertEqual([call[0] for call in calls], ['integration', 'other'])

    def test_unicode_failure_survives_strict_ascii_child_output(self):
        for names in [['suite::plain'], ['suite::plain', 'suite::case_\u65e5\u672c']]:
            with self.subTest(names=names), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                log_text = ('UNICODE-FAIL-START: \u65e5\u672c\u8a9e \U0001f600\n' + 'x' * 17000
                            + '\nUNICODE-FAIL-TAIL: \u65e5\u672c\u8a9e \U0001f600\nfailures:\n'
                            + ''.join(f'    {name}\n' for name in names)
                            + f'test result: FAILED. 0 passed; {len(names)} failed; 0 ignored;\n')
                harness = root / 'unicode_harness.py'
                harness.write_text(
                    'import sys\n'
                    + 'names = ' + repr(names) + '\n'
                    + 'log = ' + repr(log_text) + '\n'
                    + "if '--list' in sys.argv:\n"
                    + "    text = '' if '--ignored' in sys.argv else ''.join(name + ': test\\n' for name in names)\n"
                    + "    sys.stdout.buffer.write(text.encode('utf-8'))\n"
                    + '    sys.exit(0)\n'
                    + "sys.stdout.buffer.write(log.encode('utf-8'))\n"
                    + 'sys.exit(101)\n', encoding='utf-8')
                artifacts = root / 'artifacts.jsonl'
                artifacts.write_text(json.dumps({
                    'reason': 'compiler-artifact', 'executable': str(harness),
                    'profile': {'test': True}, 'target': {'kind': ['test'], 'name': 'integration'},
                }) + '\n', encoding='utf-8')
                output = root / 'results'
                program = f"""
import importlib.util
import subprocess
import sys
from unittest.mock import patch
spec = importlib.util.spec_from_file_location('test_timings', {str(Path(runner.__file__).resolve())!r})
runner = importlib.util.module_from_spec(spec)
sys.path.insert(0, {str(Path(runner.__file__).resolve().parent)!r})
spec.loader.exec_module(runner)
assert sys.stdout.encoding == 'ascii' and sys.stdout.errors == 'strict'
actual_run = subprocess.run
def dispatch(command, **kwargs):
    if command[0] == {str(harness)!r}:
        command = [sys.executable, command[0], *command[1:]]
    return actual_run(command, **kwargs)
sys.argv = ['timings', '--output', {str(output)!r}, '--artifacts', {str(artifacts)!r}]
with patch.object(runner.subprocess, 'run', dispatch):
    code = runner.main()
assert sys.stdout.encoding == 'utf-8' and sys.stdout.errors == 'replace'
assert sys.stderr.encoding == 'utf-8' and sys.stderr.errors == 'replace'
sys.exit(code)
"""
                env = {**os.environ, 'PYTHONIOENCODING': 'ascii:strict', 'PYTHONUTF8': '0',
                       'PYTHONCOERCECLOCALE': '0', 'LC_ALL': 'C'}
                completed = subprocess.run([sys.executable, '-c', program], env=env,
                                           cwd=Path(__file__).resolve().parents[2],
                                           capture_output=True, check=False)
                self.assertEqual(completed.returncode, 1, completed.stderr.decode('utf-8', errors='replace'))
                result = json.loads((output / 'results.json').read_text(encoding='utf-8'))
                self.assertEqual(result['failures'], [{'target': 'test:integration',
                                                      'exit_code': 101, 'tests': sorted(names)}])
                self.assertEqual(len(result['harnesses']), 1)
                self.assertEqual(result['harnesses'][0]['exit_code'], 101)
                self.assertEqual(result['harnesses'][0]['failed'], len(names))
                self.assertEqual(result['tests'], sorted(runner.identities('test:integration', names)))
                raw_log = output / result['harnesses'][0]['log']
                self.assertEqual(raw_log.read_bytes(), log_text.encode('utf-8'))
                console = completed.stdout.decode('utf-8')
                self.assertIn('UNICODE-FAIL-TAIL: \u65e5\u672c\u8a9e \U0001f600', console)
                for name in names:
                    visible = 'Failed test: ' + json.dumps(name, ensure_ascii=True)
                    self.assertIn(visible, console)
                    self.assertTrue(visible.isascii())
                    self.assertLess(console.index(visible), console.index('UNICODE-FAIL-TAIL:'))
                self.assertNotIn('UnicodeEncodeError', completed.stderr.decode('utf-8', errors='replace'))

    def test_zero_exact_selection_is_a_failure(self):
        code, result, _ = self.exercise(zero_exact=True, profile='storage')
        self.assertEqual(code, 1)
        self.assertTrue(any(failure.get('reason') == 'isolated test did not pass exactly once'
                            for failure in result['failures']))

    def test_missing_test_and_unknown_profile_are_failures(self):
        self.assertEqual(self.exercise(bad_count=True)[0], 1)
        self.assertEqual(self.exercise(profile='does-not-exist')[0], 1)


if __name__ == '__main__':
    unittest.main()
