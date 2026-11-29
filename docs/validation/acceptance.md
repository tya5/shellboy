# Validation record

## Core v0.18.0 release readiness

This table tracks qualification for the Core v0.18.0 candidate. A source check is not
sign-off for a packaged binary, an installed owner, a real terminal, or a
physical device. If the candidate SHA changes, record exact-SHA evidence for the
new candidate. Dates in the table are UTC.

| Check | Status | Where | Command or method | Result | Date |
| --- | --- | --- | --- | --- | --- |
| Source candidate SHA | Pending landing | `tya5/shellboy`, published `main` | `git ls-remote origin refs/heads/main` after this branch lands | The candidate is the landing tip with the Core manifest and lockfile at v0.18.0 (IPC 58). The exact SHA is not yet published. | - |
| Hosted CI: Linux | Not verified | GitHub-hosted Ubuntu | `Rust checks` for the landing tip | The bumped tip's own landing run qualifies it; not verified yet. | - |
| Hosted CI: Windows | Not verified | GitHub-hosted Windows | `Rust checks` for the landing tip | The bumped tip's own landing run qualifies it; not verified yet. | - |
| Hosted CI: macOS | Not verified | Two GitHub-hosted macOS shards | `Rust checks` for the landing tip | Both jobs must pass on the bumped tip; not verified yet. | - |
| Real-host swap on a clone | Not verified | Approved host, clone of the installed release's data | Not run. Upgrade the clone with the identified candidate binary; reopen it and check owner identity, live work, and saved draft/view. Verify rollback by reopening the untouched pre-upgrade copy with the previous release. | Not run. | - |
| Installed binary: macOS | Not verified | Approved host during the real-host swap | Not run on the bumped tip. Repeat the install and version check, then run `serve`, `status`, `thread list`, and `shutdown` with an explicit disposable data directory. | Redo during the real-host swap; the pre-bump result does not qualify the new binary. | - |
| Installed or packaged binary: Linux and Windows | Not verified | Approved Linux and Windows installation targets | Not run. | Not run. | - |
| Live provider | Not verified | Approved real provider and test account | Not run. Complete a live request using the identified installed binary and check the saved outcome. | Not run; loopback fixtures do not count. | - |
| Real terminal: macOS | Not verified | Interactive macOS terminal | Not run. Run `shellboy` with test data; attach, quit, close the terminal, and reopen. Record terminal/version, owner continuity, and restored draft/view. | Not run. | - |
| Real terminal: Linux | Not verified | Interactive Linux terminal | Not run. Run `shellboy` with test data; attach, quit, close the terminal, and reopen. Record terminal/version, owner continuity, and restored draft/view. | Not run. | - |
| Real terminal: Windows | Not verified | Interactive Windows terminal | Not run. Run `shellboy` with test data; attach, quit, close the terminal, and reopen. Record terminal/version, owner continuity, and restored draft/view. | Not run. | - |
| Physical device checklist | Not verified | Real device and browser, [Studio #10](https://github.com/tya5/shellboy-studio/issues/10) | Not run. Record device, OS, browser, and target SHA; check connection, IME and keyboard, scrolling, selection, and unauthenticated display. | Not run; mocks, headless checks and synthetic viewports do not count. | - |

**Pre-bump evidence only (2026-11-29 UTC).** At `7caacad31d2553d0dd41f41e8ac8af09faba69c1`,
[#487 landing run 46203831531](https://github.com/tya5/shellboy/actions/runs/46203831531)
passed on Ubuntu, Windows, and both macOS shards. On macOS 26.3.1 (25D771280a),
arm64, `cargo install --locked --path . --root ROOT` exited 0. The scratch-installed
binary reported `shellboy 0.17.0`; `serve` reached IPC 58 readiness on disposable
data, `status` and `thread list` succeeded (0 Threads), and `shutdown` succeeded.
The same owner emitted `stopped`, `ok: true`, and exited 0. Neither check qualifies
the v0.18.0 landing tip.

Earlier records are in the [validation history](acceptance-history.md), including
[hosted results for cfe1aaa](acceptance-history.md#core-v0180-source-checkpoint-cfe1aaa).
