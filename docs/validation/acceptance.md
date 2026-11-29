# Validation record

## Core v0.18.0 release readiness

This table tracks qualification for the Core v0.18.0 candidate. A source check is not
sign-off for a packaged binary, an installed owner, a real terminal, or a
physical device. If the candidate SHA changes, record exact-SHA evidence for the
new candidate. Dates in the table are UTC.

| Check | Status | Where | Command or method | Result | Date |
| --- | --- | --- | --- | --- | --- |
| Source candidate SHA | Verified | `tya5/shellboy`, published `main` | `git ls-remote origin refs/heads/main refs/tags/v0.18.0` | `4268f4796b885c7f24a4693d4920820265bb8554`, tagged `v0.18.0` (IPC 58). The tag identifies the source, not an installed or packaged binary. | 2026-11-29 |
| Hosted CI: Linux | Verified | GitHub-hosted Ubuntu | `Rust checks`, landing run [46210985313](https://github.com/tya5/shellboy/actions/runs/46210985313) | `check (ubuntu-latest)` passed on the exact candidate SHA. | 2026-11-29 |
| Hosted CI: Windows | Verified | GitHub-hosted Windows | `Rust checks`, landing run [46210985313](https://github.com/tya5/shellboy/actions/runs/46210985313) | `check (windows-latest)` passed on the exact candidate SHA. | 2026-11-29 |
| Hosted CI: macOS | Verified | Two GitHub-hosted macOS shards | `Rust checks`, landing run [46210985313](https://github.com/tya5/shellboy/actions/runs/46210985313) | `check (macos-latest)` and `check (macos-latest shard 2)` passed on the exact candidate SHA. | 2026-11-29 |
| Real-host swap on a clone | Not verified | Approved host, clone of the installed release's data | Not run. Upgrade the clone with the identified candidate binary; reopen it and check owner identity, live work, and saved draft/view. Verify rollback by reopening the untouched pre-upgrade copy with the previous release. | Not run. | - |
| Installed binary: macOS | Not verified | Approved host during the real-host swap | Not run on the bumped tip. Repeat the install and version check, then run `serve`, `status`, `thread list`, and `shutdown` with an explicit disposable data directory. | Redo during the real-host swap; the pre-bump result does not qualify the new binary. | - |
| Installed or packaged binary: Linux and Windows | Verified on hosted runners | GitHub-hosted Ubuntu 22.04 and Windows (Windows PowerShell and PowerShell 7) | `Release binaries`, [run 46220617127](https://github.com/tya5/shellboy/actions/runs/46220617127), `installer_checks=true`, `release_tag=v0.18.0`. Verify the published `install.sh` and `install.ps1` against `SHA256SUMS`, install the published archives with checksum verification into disposable directories, and run the installed binaries with `--version`. | Linux and both Windows jobs passed and printed `shellboy 0.18.0`. No build or publication ran. Real-device installation was not run. | 2026-11-29 |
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
