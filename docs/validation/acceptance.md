# Validation record

## Core v0.18.0 release readiness

This table tracks the published Core source checkpoint. A source check is not
sign-off for a packaged binary, an installed owner, a real terminal, or a
physical device. If the candidate SHA changes, record exact-SHA evidence for the
new candidate. Dates in the table are UTC.

| Check | Status | Where | Command or method | Result | Date |
| --- | --- | --- | --- | --- | --- |
| Source candidate SHA | Verified | `tya5/shellboy`, published `main` | `git ls-remote origin refs/heads/main` | `cfe1aaafbceb22b4fff2e751c3fcfd69e7a2265d`, IPC 58. Not a tag or a packaged build. | 2026-11-28 |
| Hosted CI: Linux | Verified | GitHub-hosted Ubuntu, [run 46199673831](https://github.com/tya5/shellboy/actions/runs/46199673831) | `python scripts/test-timings.py --output .local/ci-timings` in `Rust checks` | `check (ubuntu-latest)` passed on the exact SHA. | 2026-11-28 |
| Hosted CI: Windows | Verified | GitHub-hosted Windows, [run 46199673831](https://github.com/tya5/shellboy/actions/runs/46199673831) | `python scripts/test-timings.py --output .local/ci-timings` in `Rust checks` | `check (windows-latest)` passed on the exact SHA. | 2026-11-28 |
| Hosted CI: macOS | Verified | Two GitHub-hosted macOS shards, [run 46199673831](https://github.com/tya5/shellboy/actions/runs/46199673831) | `cargo test --locked "${targets[@]}" --no-run --message-format=json`, then `python scripts/test-timings.py --artifacts .local/ci-timings/cargo-artifacts.jsonl --output .local/ci-timings/shard-N` | Both macOS check jobs passed on the exact SHA. | 2026-11-28 |
| Real-host swap on a clone | Not verified | Approved host, clone of the installed release's data | Not run. Upgrade the clone with the identified candidate binary; reopen it and check owner identity, live work, and saved draft/view. Verify rollback by reopening the untouched pre-upgrade copy with the previous release. | Not run. | - |
| Installed or packaged binary | Not verified | Approved installation target | Not run. Identify the package/build and executable path; check installed `shellboy --version`, `shellboy protocol schema`, and attachment to the expected owner on test data. | Not run. | - |
| Live provider | Not verified | Approved real provider and test account | Not run. Complete a live request using the identified installed binary and check the saved outcome. | Not run; loopback fixtures do not count. | - |
| Real terminal: macOS | Not verified | Interactive macOS terminal | Not run. Run `shellboy` with test data; attach, quit, close the terminal, and reopen. Record terminal/version, owner continuity, and restored draft/view. | Not run. | - |
| Real terminal: Linux | Not verified | Interactive Linux terminal | Not run. Run `shellboy` with test data; attach, quit, close the terminal, and reopen. Record terminal/version, owner continuity, and restored draft/view. | Not run. | - |
| Real terminal: Windows | Not verified | Interactive Windows terminal | Not run. Run `shellboy` with test data; attach, quit, close the terminal, and reopen. Record terminal/version, owner continuity, and restored draft/view. | Not run. | - |
| Physical device checklist | Not verified | Real device and browser, [Studio #10](https://github.com/tya5/shellboy-studio/issues/10) | Not run. Record device, OS, browser, and target SHA; check connection, IME and keyboard, scrolling, selection, and unauthenticated display. | Not run; mocks, headless checks and synthetic viewports do not count. | - |

[Run 46201662878](https://github.com/tya5/shellboy/actions/runs/46201662878)
reused the exact-SHA result from run 46199673831; its platform jobs did not
run again. No installed-binary, live-provider, terminal, or device result is
inferred from either run.

Earlier branch and candidate records are preserved in the
[validation history](acceptance-history.md).
