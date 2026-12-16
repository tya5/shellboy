"""Regression guard for test-scoped deadline detection and narrow allowances."""
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from watchdog_policy import check, findings


class WatchdogPolicyTests(unittest.TestCase):
    def fixture(self, files):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        files = {"Cargo.toml": "[package]\nname=\"fixture\"", **files}
        for name, body in files.items():
            path = root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(body)
        return root

    def test_short_or_long_raw_guards_fail_and_production_is_not_scanned(self):
        root = self.fixture({
            'tests/native.rs': 'async fn readiness() { tokio::time::timeout(Duration::from_millis(5), work()).await; }',
            'src/lib.rs': 'async fn product() { timeout(deadline, work()).await; }',
        })
        self.assertEqual(len(check(root, [])), 1)
        (root / 'tests/native.rs').write_text('async fn readiness() { tokio::time::timeout(Duration::from_secs(60), work()).await; }')
        self.assertEqual(len(check(root, [])), 1)

    def test_nested_inline_and_external_platform_test_modules_are_detected(self):
        root = self.fixture({
            'src/lib.rs': '#[cfg(test)] mod tests { async fn example() { tokio::time::timeout(x, f()).await; } }\n#[cfg(all(test, unix))] mod native;',
            'src/native.rs': 'async fn child() { tokio::time::timeout(x, f()).await; }',
        })
        self.assertEqual(len(check(root, [])), 2)

    def test_aliases_and_path_selected_test_modules_are_not_a_bypass(self):
        root = self.fixture({
            'src/lib.rs': '#[cfg(test)] #[path="hidden.rs"] mod cases;',
            'src/hidden.rs': 'use tokio::time::timeout as tiny; async fn f() { tiny(budget,work()).await; }',
        })
        self.assertEqual(len(check(root, [])), 1)

    def test_cfg_arguments_and_parameters_do_not_capture_production_bodies(self):
        root = self.fixture({'src/lib.rs': """
async fn production(#[cfg(test)] value: Option<()>) {
 let deadline = Instant::now() + Duration::from_secs(5);
 timeout(product_budget, network()).await;
}
fn caller() { production(#[cfg(test)] None,); }
#[cfg(test)] async fn test_only() -> Result<(), E> { tokio::time::timeout(x, f()).await; }
"""})
        self.assertEqual(len(check(root, [])), 1)

    def test_comments_raw_strings_and_character_literals_do_not_create_findings(self):
        root = self.fixture({'tests/data.rs': '''
// timeout(x, f());
/* outer /* timeout(x,f()) */ nested */
fn data() { let raw = r###"timeout(x,f()) { }"###; let c = '}'; let text = "timeout(x,f())"; }
'''})
        self.assertEqual(check(root, []), [])

    def test_deferred_allowance_has_a_reason_is_exact_and_cannot_grow(self):
        body = 'async fn deferred() { tokio::time::timeout(x, f()).await; }'
        root = self.fixture({'tests/deferred.rs': body})
        value = next(findings(root))
        allowance = {k: value[k] for k in ('file', 'rule', 'fingerprint')}
        allowance.update(count=1, reason='Deferred until #41 integration; migrate to shared guard')
        self.assertEqual(check(root, [allowance]), [])
        (root / 'tests/deferred.rs').write_text(body + '\n' + body)
        self.assertTrue(check(root, [allowance]))
        (root / 'tests/deferred.rs').write_text('')
        self.assertIn('stale allowance', check(root, [allowance])[0])
        allowance['reason'] = ''
        with self.assertRaises(ValueError):
            check(root, [allowance])

    def test_native_disappearance_exception_is_exact_single_use_and_disallows_aliases(self):
        root = self.fixture({
            'Cargo.toml': '[package]\nname="fixture"\nautotests=false\n[[test]]\nname="integration"\npath="tests/harness.rs"',
            'tests/harness.rs': '#[path="shell.rs"] mod native;',
            'tests/shell.rs': """
async fn reap_one() { crate::test_watchdog::observe_process_disappearance(label, absent).await; }
async fn reap_other() { crate::test_watchdog::observe_process_disappearance(label, absent).await; }
async fn unrelated_readiness() { use crate::test_watchdog::observe_process_disappearance as ready; }
"""})
        policy = [{'file': 'tests/shell.rs', 'rule': 'native-absence',
                   'fingerprint': 'integration::native::reap_one', 'count': 1,
                   'reason': 'Absence only: https://github.com/tya5/shellboy/issues/701'}]
        self.assertEqual(len(check(root, policy)), 2)
        policy[0]['fingerprint'] = 'integration::shell::reap_one'
        self.assertTrue(any('stale allowance' in error for error in check(root, policy)))
        policy[0]['fingerprint'] = '*'
        with self.assertRaisesRegex(ValueError, 'exact single-use'):
            check(root, policy)

    def test_blocking_deadline_variants_and_aliases_are_guarded(self):
        root = self.fixture({'tests/native.rs': """
use std::thread::park_timeout as park;
fn phase() {
    park(budget);
    receiver.recv_deadline(deadline);
    mutex.wait_timeout_while(guard, budget, ready);
}
"""})
        self.assertEqual([v['rule'] for v in findings(root)], ['raw-timeout'] * 3)

    def test_generic_blocking_method_call_is_not_a_field(self):
        root = self.fixture({'tests/native.rs': """
fn phase() {
    let configured_value = mutex.wait_timeout_while;
    mutex.wait_timeout_while::<Option<Vec<u8>>, fn(&mut Option<Vec<u8>>) -> bool>(guard, budget, ready);
}
"""})
        self.assertEqual([(v['rule'], v['line']) for v in findings(root)], [('raw-timeout', 4)])

    def test_qualified_native_call_in_path_selected_unit_module(self):
        root = self.fixture({
            'Cargo.toml': '[package]\nname="fixture"',
            'src/lib.rs': '#[path="holder.rs"] mod tui_termination; mod sibling;',
            'src/holder.rs': '#[cfg(test)] #[path="fixture.rs"] mod fixture;',
            'src/fixture.rs': '#[path="force.rs"] mod native_force;',
            'src/sibling.rs': 'fn production() { timeout(budget, work()); }',
            'src/force.rs': ('fn stopped() { crate::test_watchdog::observe_process_disappearance(pid); }'
                             'fn raw() { tokio::time::timeout(budget, work()); }'
                             'mod other { fn stopped() { crate::test_watchdog::observe_process_disappearance(pid); } }'),
        })
        policy = [{'file': 'src/force.rs', 'rule': 'native-absence', 'count': 1,
                   'fingerprint': 'tui_termination::fixture::native_force::stopped', 'reason': 'see /issues/701'}]
        self.assertEqual(len(check(root, policy)), 2)
        self.assertEqual([(v['file'], v['function']) for v in findings(root) if v['rule'] == 'raw-timeout'], [('src/force.rs', 'raw')])
        self.assertIn('other::stopped', next(v['fingerprint'] for v in findings(root)
                                              if 'other::' in v['fingerprint']))

    def test_raw_wait_function_values_and_typed_calls_are_references(self):
        root = self.fixture({'tests/typed.rs': """
use tokio::time::*;
fn example() {
    let wait = timeout::<Task>;
    wait(budget, work());
    timeout_at::<Task>(deadline, work());
    let wait_for_exit = std::sync::mpsc::Receiver::recv_deadline;
    apply_deadline(timeout);
    return timeout_at;
}
"""})
        lines = {v['line'] for v in findings(root) if v['rule'] == 'raw-timeout'}
        self.assertTrue({4, 6, 7, 8, 9} <= lines)

    def test_nested_and_flat_use_trees_find_the_same_callback_use(self):
        path = 'tests/callback.rs'
        body = ('\nfn example() { apply(timeout); apply(not_a_wait); apply(other::timeout); }\n')
        root = self.fixture({path: 'use tokio::time::*; use other::timeout as not_a_wait;' + body})
        expected = list(findings(root))
        self.assertEqual([(v['rule'], v['line']) for v in expected], [('raw-timeout', 2)])
        (root / path).write_text('use {tokio::{time::*}, other::{timeout as not_a_wait}};' + body)
        self.assertEqual(list(findings(root)), expected)

    def test_manual_wall_deadlines_and_latency_assertions_fail(self):
        root = self.fixture({'tests/manual.rs': '''fn waits() {
let deadline = std::time::Instant::now() + Duration::from_secs(2);
assert!(started.elapsed() < Duration::from_millis(10));
stream.set_read_timeout(Some(Duration::from_secs(2)));
}'''})
        self.assertEqual({v['rule'] for v in findings(root)},
                         {'wall-deadline', 'elapsed-comparison', 'raw-timeout'})


if __name__ == '__main__':
    unittest.main()
