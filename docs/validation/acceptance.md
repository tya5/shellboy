# Validation record

## Core v0.18.0 release readiness

This table tracks qualification for the Core v0.18.0 candidate. A source check is not
sign-off for a packaged binary, an installed owner, a real terminal, or a
physical device. If the candidate SHA changes, record exact-SHA evidence for the
new candidate. Dates in the table are UTC.

| Check | Status | Where | Command or method | Result | Date |
| --- | --- | --- | --- | --- | --- |
| Source candidate SHA | Verified | `tya5/shellboy`, published `main` | `git ls-remote origin refs/heads/main`; #487 landing run [46203831531](https://github.com/tya5/shellboy/actions/runs/46203831531) | `7caacad31d2553d0dd41f41e8ac8af09faba69c1` (IPC 58). Not a tag or a packaged build. | 2026-11-29 |
| Hosted CI: Linux | Verified | GitHub-hosted Ubuntu | `Rust checks`, landing run [46203831531](https://github.com/tya5/shellboy/actions/runs/46203831531) | `check (ubuntu-latest)` passed on the exact candidate SHA. | 2026-11-29 |
| Hosted CI: Windows | Verified | GitHub-hosted Windows | `Rust checks`, landing run [46203831531](https://github.com/tya5/shellboy/actions/runs/46203831531) | `check (windows-latest)` passed on the exact candidate SHA. | 2026-11-29 |
| Hosted CI: macOS | Verified | Two GitHub-hosted macOS shards | `Rust checks`, landing run [46203831531](https://github.com/tya5/shellboy/actions/runs/46203831531) | `check (macos-latest)` and `check (macos-latest shard 2)` passed on the exact candidate SHA. | 2026-11-29 |
| Real-host swap on a clone | Not verified | Approved host, clone of the installed release's data | Not run. Upgrade the clone with the identified candidate binary; reopen it and check owner identity, live work, and saved draft/view. Verify rollback by reopening the untouched pre-upgrade copy with the previous release. | Not run. | - |
| Installed binary: macOS | Verified | macOS 26.3.1 (25D771280a), arm64; scratch install and disposable data directory | `cargo install --locked --path . --root ROOT`; `ROOT/bin/shellboy --version`; then `serve`, `status`, `thread list`, and `shutdown` with `--data-dir DIR`. | Install exited 0. `--version` returned `shellboy 0.17.0` (the candidate's manifest version); `serve` was ready on IPC 58. `status` and `thread list` returned `ok: true` (0 Threads); `shutdown` returned `ok: true`, then the same owner emitted `stopped`, `ok: true` and exited 0. Not a packaged build. | 2026-11-29 |
| Installed or packaged binary: Linux and Windows | Not verified | Approved Linux and Windows installation targets | Not run. | Not run. | - |
| Live provider | Not verified | Approved real provider and test account | Not run. Complete a live request using the identified installed binary and check the saved outcome. | Not run; loopback fixtures do not count. | - |
| Real terminal: macOS | Not verified | Interactive macOS terminal | Not run. Run `shellboy` with test data; attach, quit, close the terminal, and reopen. Record terminal/version, owner continuity, and restored draft/view. | Not run. | - |
| Real terminal: Linux | Not verified | Interactive Linux terminal | Not run. Run `shellboy` with test data; attach, quit, close the terminal, and reopen. Record terminal/version, owner continuity, and restored draft/view. | Not run. | - |
| Real terminal: Windows | Not verified | Interactive Windows terminal | Not run. Run `shellboy` with test data; attach, quit, close the terminal, and reopen. Record terminal/version, owner continuity, and restored draft/view. | Not run. | - |
| Physical device checklist | Not verified | Real device and browser, [Studio #10](https://github.com/tya5/shellboy-studio/issues/10) | Not run. Record device, OS, browser, and target SHA; check connection, IME and keyboard, scrolling, selection, and unauthenticated display. | Not run; mocks, headless checks and synthetic viewports do not count. | - |

Earlier branch and candidate records are preserved in the
[validation history](acceptance-history.md), including the [exact-SHA hosted
results for cfe1aaa](acceptance-history.md#core-v0180-source-checkpoint-cfe1aaa).
Those results apply only to that checkpoint, not current main `7caacad` or the
selected release candidate.
