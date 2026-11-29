# Validation record

## Core v0.18.0 release readiness

This table tracks qualification for the Core v0.18.0 candidate. A source check is not
sign-off for a packaged binary, an installed owner, a real terminal, or a
physical device. If the candidate SHA changes, record exact-SHA evidence for the
new candidate. Dates in the table are UTC.

| Check | Status | Where | Command or method | Result | Date |
| --- | --- | --- | --- | --- | --- |
| Source candidate SHA | Not selected yet | `tya5/shellboy`, published `main` | `git ls-remote origin refs/heads/main` after the release items land | The #471 withdrawal is on hold pending a decision. | - |
| Hosted CI: Linux | Not verified | GitHub-hosted Ubuntu | Verify `Rust checks` on the selected SHA. | No candidate result recorded. | - |
| Hosted CI: Windows | Not verified | GitHub-hosted Windows | Verify `Rust checks` on the selected SHA. | No candidate result recorded. | - |
| Hosted CI: macOS | Not verified | Two GitHub-hosted macOS shards | Verify `Rust checks` on the selected SHA. | No candidate result recorded. | - |
| Real-host swap on a clone | Not verified | Approved host, clone of the installed release's data | Not run. Upgrade the clone with the identified candidate binary; reopen it and check owner identity, live work, and saved draft/view. Verify rollback by reopening the untouched pre-upgrade copy with the previous release. | Not run. | - |
| Installed or packaged binary | Not verified | Approved installation target | Not run. Identify the package/build and executable path; check installed `shellboy --version`, `shellboy protocol schema`, and attachment to the expected owner on test data. | Not run. | - |
| Live provider | Not verified | Approved real provider and test account | Not run. Complete a live request using the identified installed binary and check the saved outcome. | Not run; loopback fixtures do not count. | - |
| Real terminal: macOS | Not verified | Interactive macOS terminal | Not run. Run `shellboy` with test data; attach, quit, close the terminal, and reopen. Record terminal/version, owner continuity, and restored draft/view. | Not run. | - |
| Real terminal: Linux | Not verified | Interactive Linux terminal | Not run. Run `shellboy` with test data; attach, quit, close the terminal, and reopen. Record terminal/version, owner continuity, and restored draft/view. | Not run. | - |
| Real terminal: Windows | Not verified | Interactive Windows terminal | Not run. Run `shellboy` with test data; attach, quit, close the terminal, and reopen. Record terminal/version, owner continuity, and restored draft/view. | Not run. | - |
| Physical device checklist | Not verified | Real device and browser, [Studio #10](https://github.com/tya5/shellboy-studio/issues/10) | Not run. Record device, OS, browser, and target SHA; check connection, IME and keyboard, scrolling, selection, and unauthenticated display. | Not run; mocks, headless checks and synthetic viewports do not count. | - |

Earlier branch and candidate records are preserved in the
[validation history](acceptance-history.md), including the [exact-SHA hosted
results for cfe1aaa](acceptance-history.md#core-v0180-source-checkpoint-cfe1aaa).
Those results apply only to that checkpoint, not current main `7caacad` or the
unselected candidate.
