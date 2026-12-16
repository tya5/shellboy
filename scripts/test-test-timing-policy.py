#!/usr/bin/env python3
"""Regression cases for the test layout gate's lexical timing checks."""
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase, main

from test_timing_policy import findings
from watchdog_policy import TestInventory


class TimingPolicy(TestCase):
    def check_source(self, source):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'Cargo.toml').touch()
            (root / 'src').mkdir()
            (root / 'src/lib.rs').write_text(source)
            return [line.split(': ', 1)[1] for line in findings(TestInventory(root))]

    def test_real_waits_are_rejected_in_source_test_module(self):
        self.assertEqual(self.check_source('''
            #[cfg(test)] mod tests {
                use tokio::{time::sleep as delay, task};
                async fn fixed() { delay(Duration::ZERO).await; }
                async fn no_condition() { loop { record_attempt(); task::yield_now().await; } }
            }
        '''), [
            'real-time sleep; await an event or use wait_for_condition (fixed)',
            'polling without an observable condition (no_condition)',
        ])

    def test_module_alias_and_fallible_bookkeeping_are_checked(self):
        self.assertEqual(self.check_source('''
            #[cfg(test)] mod tests {
                use tokio::time as timer;
                async fn fixed() { timer::sleep(Duration::ZERO).await; }
                async fn no_condition() { loop { bookkeeping()?; yield_now().await; } }
                async fn observed() { loop { if ready() { break; } yield_now().await; } }
            }
        '''), [
            'real-time sleep; await an event or use wait_for_condition (fixed)',
            'polling without an observable condition (no_condition)',
        ])

    def test_virtual_production_and_noncode_are_not_real_waits(self):
        self.assertEqual(self.check_source('''
            fn production() { std::thread::sleep(Duration::ZERO); }
            #[cfg(test)] mod tests {
                #[tokio::test(start_paused = true)]
                async fn virtual_timer() { tokio::time::sleep(Duration::ZERO).await; }
                fn data() { let _ = "std::thread::sleep(bogus)"; }
            }
        '''), [])

    def test_paused_tokio_does_not_exempt_thread_sleep(self):
        self.assertEqual(self.check_source('''
            #[cfg(test)] mod tests {
                use std::thread::sleep as delay;
                #[tokio::test(start_paused = true)]
                async fn virtual_timer_with_real_sleep() {
                    tokio::time::sleep(Duration::ZERO).await;
                    delay(Duration::ZERO);
                    std::thread::sleep(Duration::ZERO);
                }
            }
        '''), [
            'real-time sleep; await an event or use wait_for_condition (virtual_timer_with_real_sleep)',
            'real-time sleep; await an event or use wait_for_condition (virtual_timer_with_real_sleep)',
        ])

    def test_only_explicit_same_path_executable_is_rejected(self):
        self.assertEqual(self.check_source('''
            #[cfg(test)] mod tests {
                fn fixture() {
                    fs::write(&fresh, SCRIPT).unwrap();
                    Command::new("sh").arg(&fresh).spawn();
                    Command::new(&checked_in);
                    fs::write(&data, CONTENT).unwrap();
                    fs::set_permissions(&data, Permissions::from_mode(0o755)).unwrap();
                    let _builder = Command::new(&fresh);
                    Command::new(&fresh).arg("test").spawn();
                }
            }
        '''), ['exec-after-write; use an interpreter or checked-in fixture (fixture)'])

    def test_direct_builder_binding_and_nested_loop(self):
        self.assertEqual(self.check_source('''
            #[cfg(test)] mod tests {
                fn bound() {
                    fs::write(&fresh, SCRIPT).unwrap();
                    let mut child = Command::new(&fresh);
                    child.arg("flag");
                    child.status();
                }
                fn rebound() {
                    fs::write(&fresh, SCRIPT).unwrap();
                    let mut child = Command::new(&fresh);
                    child = Command::new(&checked_in);
                    child.spawn();
                }
                async fn outer() {
                    loop { loop { if ready() { break; } } yield_now().await; }
                }
            }
        '''), [
            'exec-after-write; use an interpreter or checked-in fixture (bound)',
            'polling without an observable condition (outer)',
        ])


if __name__ == '__main__':
    main()
