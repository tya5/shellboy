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
| Real-host swap (clone, then real data) | Partially verified | Real macOS 26.3.1 host, arm64 | Verified the published v0.18.0 macOS archive against `SHA256SUMS` and ran it first on an APFS clone of the real data. Then stopped the existing owner cleanly, backed up data, configuration, and the previous binary, and started v0.18.0 on the real data. | Clone: schema upgraded from 65 to 78, `status` and `thread list` succeeded, IPC 58, clean stop. Real data: owner ready on IPC 58, `status` and `thread list` succeeded, and workers' Threads continued. Not established: restoration of a saved draft or view after the upgrade, or TUI attach, quit, and reattach. Rollback from the backup was not exercised. | 2026-11-29, 07:23-07:35 UTC |
| Installed binary: macOS | Verified | Real macOS 26.3.1 host, arm64 | Ran `--version` on the binary from the published macOS archive; ran `serve`, `status`, and `thread list` on the real data. | Reported `shellboy 0.18.0`; `serve` reached ready and both read commands succeeded. | 2026-11-29 |
| Installed or packaged binary: Linux and Windows | Verified on hosted runners | GitHub-hosted Ubuntu 22.04 and Windows (Windows PowerShell and PowerShell 7) | `Release binaries`, [run 46220617127](https://github.com/tya5/shellboy/actions/runs/46220617127), `installer_checks=true`, `release_tag=v0.18.0`. Verify the published `install.sh` and `install.ps1` against `SHA256SUMS`, install the published archives with checksum verification into disposable directories, and run the installed binaries with `--version`. | Linux and both Windows jobs passed and printed `shellboy 0.18.0`. No build or publication ran. Real-device installation was not run. | 2026-11-29 |
| Live provider | Verified for one request | Upgraded owner on the real macOS 26.3.1 arm64 host | Sent one real model request through the upgraded owner and checked the `model_attempt` outcome. | `model_attempt` completed at 07:27:50Z. | 2026-11-29 |
| Real terminal: macOS | Not verified | Interactive macOS terminal | Not run. Run `shellboy` with test data; attach, quit, close the terminal, and reopen. Record terminal/version, owner continuity, and restored draft/view. | Not run. | - |
| Real terminal: Linux | Not verified | Interactive Linux terminal | Not run. Run `shellboy` with test data; attach, quit, close the terminal, and reopen. Record terminal/version, owner continuity, and restored draft/view. | Not run. | - |
| Real terminal: Windows | Not verified | Interactive Windows terminal | Not run. Run `shellboy` with test data; attach, quit, close the terminal, and reopen. Record terminal/version, owner continuity, and restored draft/view. | Not run. | - |
| Physical device checklist | Not verified | Real device and browser, [Studio #10](https://github.com/tya5/shellboy-studio/issues/10) | Not run. Record device, OS, browser, and target SHA; check connection, IME and keyboard, scrolling, selection, and unauthenticated display. | Not run; mocks, headless checks and synthetic viewports do not count. | - |

**Trial configuration isolation.** The trial owner shared the real
`config.toml`, so a trial client wrote a docs source path into it. The path was
corrected with `docs source update`; trial tooling now uses its own configuration.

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
