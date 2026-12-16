"""Regression guard for test-scoped deadline detection and narrow allowances."""
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from watchdog_policy import TestInventory, check, findings


DENY = "#[deny(clippy::disallowed_methods, clippy::disallowed_types)]"


class WatchdogPolicyTests(unittest.TestCase):
    def fixture(self, files):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        for name, body in files.items():
            path = root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(body)
        if not (root / "Cargo.toml").exists():
            (root / "Cargo.toml").write_text('')
        return root

    def test_integration_targets_require_crate_level_deny(self):
        root = self.fixture({
            'Cargo.toml': '[[test]]\npath = "tests/native.rs"',
            'tests/native.rs': DENY + '\nfn witness() {}',
        })
        self.assertEqual(TestInventory(root).check_lint_scopes(), ['tests/native.rs: missing crate-level timing lint deny'])
        (root / 'tests/native.rs').write_text(DENY.replace('#[', '#![') + '\nfn witness() {}')
        self.assertEqual(TestInventory(root).check_lint_scopes(), [])

    def test_inline_external_and_standalone_unit_test_boundaries(self):
        root = self.fixture({
            'Cargo.toml': '[package]\nname = "fixture"',
            'src/lib.rs': "\n".join([
                DENY, '#[cfg(test)]', 'mod cases { #[test] fn witness() {} }',
                '#[cfg(all(test, unix))]', '#[path = "hidden.rs"]', 'mod native;',
                '#[test]', 'fn standalone() {}',
            ]),
            'src/hidden.rs': '#[test]\nfn witness() {}',
        })
        self.assertEqual(TestInventory(root).check_lint_scopes(), [
            'src/lib.rs:4: missing test-scope timing lint deny',
            'src/lib.rs:7: missing test-scope timing lint deny',
        ])

    def test_cfg_arguments_and_parameters_do_not_capture_production_bodies(self):
        root = self.fixture({'src/lib.rs': """
async fn production(#[cfg(test)] value: Option<()>) {
 let deadline = Instant::now() + Duration::from_secs(5);
 timeout(product_budget, network()).await;
}
fn caller() { production(#[cfg(test)] None,); }
#[cfg(test)] async fn test_only() -> Result<(), E> { let at = Instant::now() + hold; }
"""})
        self.assertEqual(len(check(TestInventory(root), [])), 1)

    def test_comments_raw_strings_and_character_literals_do_not_create_findings(self):
        root = self.fixture({'tests/data.rs': '''
// timeout(x, f());
/* outer /* timeout(x,f()) */ nested */
fn data() { let raw = r###"timeout(x,f()) { }"###; let c = '}'; let text = "timeout(x,f())"; }
'''})
        self.assertEqual(check(TestInventory(root), []), [])

    def test_deferred_allowance_has_a_reason_is_exact_and_cannot_grow(self):
        body = 'async fn deferred() { let at = Instant::now() + hold; }'
        root = self.fixture({'tests/deferred.rs': body})
        value = next(findings(TestInventory(root)))
        allowance = {k: value[k] for k in ('file', 'rule', 'fingerprint')}
        allowance.update(count=1, reason='Deferred until #41 integration; migrate to shared guard')
        self.assertEqual(check(TestInventory(root), [allowance]), [])
        (root / 'tests/deferred.rs').write_text(body + '\n' + body)
        self.assertTrue(check(TestInventory(root), [allowance]))
        (root / 'tests/deferred.rs').write_text('')
        self.assertIn('stale allowance', check(TestInventory(root), [allowance])[0])
        allowance['reason'] = ''
        with self.assertRaises(ValueError):
            check(TestInventory(root), [allowance])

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
        self.assertEqual(len(check(TestInventory(root), policy)), 2)
        policy[0]['fingerprint'] = 'integration::shell::reap_one'
        self.assertTrue(any('stale allowance' in error for error in check(TestInventory(root), policy)))
        policy[0]['fingerprint'] = '*'
        with self.assertRaisesRegex(ValueError, 'exact single-use'):
            check(TestInventory(root), policy)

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
        self.assertEqual(len(check(TestInventory(root), policy)), 1)
        self.assertIn('other::stopped', next(v['fingerprint'] for v in findings(TestInventory(root))
                                              if 'other::' in v['fingerprint']))

    def test_manual_wall_deadlines_and_latency_assertions_fail(self):
        root = self.fixture({'tests/manual.rs': '''fn waits() {
let deadline = std::time::Instant::now() + Duration::from_secs(2);
assert!(started.elapsed() < Duration::from_millis(10));
stream.set_read_timeout(Some(Duration::from_secs(2)));
}'''})
        self.assertEqual({v['rule'] for v in findings(TestInventory(root))},
                         {'wall-deadline', 'elapsed-comparison'})

    def test_fixture_clock_deadline_still_requires_an_exact_allowance(self):
        root = self.fixture({'tests/manual.rs': """fn waits() {
let origin = crate::test_clock::std_now();
let deadline = crate::test_clock::tokio_now() + hold;
}"""})
        self.assertEqual([(v['rule'], v['line']) for v in findings(TestInventory(root))],
                         [('wall-deadline', 3)])

    def test_fixture_clock_scope_rejects_imports_and_non_call_references(self):
        diagnostic = ('call crate::test_clock::std_now() '
                      'or crate::test_clock::tokio_now() directly')
        for reference in (
            'use crate::test_clock::std_now;',
            'use crate::{test_clock as clock};',
            'use crate::test_clock::*;',
            'use crate::test_clock::{tokio_now as now};',
            'const SAMPLE: fn() -> Instant = crate::test_clock::std_now;',
        ):
            with self.subTest(reference=reference):
                root = self.fixture({
                    'Cargo.toml': '[package]\nname = "fixture"',
                    'src/lib.rs': f'{reference}\n{DENY}\n#[test] fn standalone() {{}}',
                })
                self.assertEqual(TestInventory(root).check_lint_scopes(), [f'src/lib.rs:1: {diagnostic}'])

    def test_standalone_tests_include_deadlines_but_not_production_siblings(self):
        for attribute in ('#[test]', '#[tokio::test]'):
            with self.subTest(attribute=attribute):
                root = self.fixture({'src/lib.rs': f"""fn production() {{
    let _ = std::time::Instant::now() + hold;
}}
{DENY}
{attribute}
async fn witness() {{
    let _ = crate::test_clock::tokio_now() + hold;
}}
"""})
                inventory = TestInventory(root)
                self.assertEqual(inventory.check_lint_scopes(), [])
                self.assertEqual([(v['function'], v['rule']) for v in findings(inventory)],
                                 [('witness', 'wall-deadline')])

    def test_nested_external_module_inherits_test_scope(self):
        root = self.fixture({
            'src/lib.rs': f'{DENY}\n#[cfg(test)] mod tests {{ mod cases; }}',
            'src/cases.rs': 'fn production() { let _ = Instant::now() + hold; }',
            'src/tests/cases.rs': """mod nested {
    #[path = "../fixtures/sample.rs"] mod sample;
}
fn helper() { let _ = crate::test_clock::std_now() + hold; }
""",
            'src/tests/cases/nested/.keep': '',
            'src/tests/cases/fixtures/sample.rs': 'use crate::test_clock::tokio_now;',
        })
        inventory = TestInventory(root)
        self.assertEqual([(v['file'], v['function']) for v in findings(inventory)],
                         [('src/tests/cases.rs', 'helper')])
        self.assertEqual(inventory.check_lint_scopes(), [
            'src/tests/cases/fixtures/sample.rs:1: call crate::test_clock::std_now() '
            'or crate::test_clock::tokio_now() directly',
        ])

    def test_unresolved_test_module_reports_its_path(self):
        root = self.fixture({
            'src/lib.rs': f'{DENY}\n#[cfg(test)] mod tests {{ #[path = "lost.rs"] mod cases; }}',
        })
        self.assertEqual(TestInventory(root).check_lint_scopes(),
                         ['src/tests/lost.rs: unresolved test module'])

    def test_fixture_clock_scope_accepts_declaration_and_direct_calls(self):
        root = self.fixture({
            'Cargo.toml': '[[test]]\npath = "tests/native.rs"',
            'tests/native.rs': DENY.replace('#[', '#![') + """
#[path = "support/clock.rs"] mod test_clock;
fn witness() {
    let _ = crate::test_clock::std_now();
    let _ = crate::test_clock::tokio_now();
    // use crate::test_clock::*;
}
""",
            'tests/support/clock.rs': '',
        })
        self.assertEqual(TestInventory(root).check_lint_scopes(), [])


if __name__ == '__main__':
    unittest.main()
