# Validation record

## Core v0.32.0 release readiness

[Core v0.32.0](https://github.com/tya5/shellboy/releases/tag/v0.32.0) was published
on 2026-12-28 UTC. Annotated tag object `ee4b71e7b2a6984a454594c39d43a3489e4f8067`
points to source cut `86deb0f65c2f7e28a9edbe65dccd87e562f99d62`. The approved
product baseline was `3b1ec28c9f93c5341d5b25c9179e6b054377a143`. See the
[publication policy](../development/publication.md#release-validation-gates-57).

| Check | Status | Evidence |
| --- | --- | --- |
| Source cut | Tagged and published | Native IPC 142, owner DB schema 106, CLI contract 2 (v0.31.0: 136, 105, 2). |
| Hosted CI on the source cut | Passed | [Run 52171835403, attempt 3](https://github.com/tya5/shellboy/actions/runs/52171835403/attempts/3) reports all nine qualifying jobs green: quality, two Ubuntu and two Windows native shards, three macOS native shards, and macOS DB observation. Two macOS shards in attempt 1 and one in attempt 2 were cancelled without a runner. |
| Notices, archives and candidate installers | Passed | [Candidate 52197976690, attempt 1](https://github.com/tya5/shellboy/actions/runs/52197976690/attempts/1) passed notices, all three archive builds, assembly, and four installer jobs (macOS and Ubuntu `sh`, Windows PowerShell and `pwsh`). |
| Publication and public downloads | Verified | [Run 52204651278](https://github.com/tya5/shellboy/actions/runs/52204651278) selected `reuse` of that exact candidate, not a rebuild. Anonymous downloads of the three archives, two installers, and `SHA256SUMS` matched the candidate artifact byte for byte; all five listed checksums passed. The SHA-256 of `SHA256SUMS` is `e609fda9d54703abaa8fc61c79a322ba1959a6fa74e0583d3c6bca879be45a65`. |
| Published installers | Passed | [Run 52204798251, attempt 1](https://github.com/tya5/shellboy/actions/runs/52204798251/attempts/1) passed on macOS 15, Ubuntu 22.04, Windows PowerShell, and Windows `pwsh`. All four had runners. These were disposable install, replacement, and failure-path checks, not an upgrade of an installed Core on real data. |
| Upgrade and rollback | Synthetic macOS upgrade passed; rollback not done | `scripts/check-release-upgrade.py` used the checksum-verified published v0.31.0 and the selected candidate's Apple Silicon macOS archive. On temporary stores and loopback only, IPC changed 136 to 142 and DB schema 105 to 106. The ledger appended only migration 106; database integrity, foreign keys, saved fixture rows and held input, conversation search, standalone RAG, usage reads, mock exec, and clean owner shutdown passed. |
| Installed Core on a real data directory | Not done | No installed-owner migration or real-provider qualification was performed. |

The upgrade witness did not cover Threads on an external agent connection or
their saved session envelopes, real providers, real user data or an installed
Core, Windows or Linux upgrades, or a client of one version talking to an owner
of the other. It did not exercise rollback.

**Correction (2026-12-28, after the tag):** The original synthetic run proved
migration 105 to 106, the subsequent reads, and the client's exit. It did not
prove a copy after a confirmed owner crash or a clean owner shutdown. A later
macOS arm64 run at `64f8fc0e` used the digest-verified public v0.31.0 and v0.32.0
archives. The old owner was killed and reaped before backup, with a 4,185,952-byte
SQLite WAL present. Migration 106 was the only ledger addition; saved rows and
held input survived. The new owner emitted `stopped` with `ok: true` and exited 0.

Earlier candidates were not used:

- [52159423981](https://github.com/tya5/shellboy/actions/runs/52159423981) on the
  earlier cut built and assembled, but three installer jobs failed on a stale
  `restart` wording assertion. The queued macOS installer did not run. The
  check was corrected to verify the printed link to the exact release
  ([#788](https://github.com/tya5/shellboy/issues/788#issuecomment-8130386535)).
- [52184839300](https://github.com/tya5/shellboy/actions/runs/52184839300) on the
  final cut became green on attempt 3 after the macOS installer had no runner
  on attempt 1. Assembly proof existed only for attempt 1; the selector looked
  for attempt 3 and [the dry run](https://github.com/tya5/shellboy/actions/runs/52194060276)
  returned `build` rather than `reuse` ([#789](https://github.com/tya5/shellboy/issues/789#issuecomment-8134195204)).
- [52194243707](https://github.com/tya5/shellboy/actions/runs/52194243707) on the
  final cut had a cancelled macOS archive build with no runner. Assembly and
  the candidate installer jobs were skipped, so there was no checked asset set
  to publish.

## Core v0.31.0 release readiness

The source cut is not fixed yet: this preparation lands last, after the changes the
release notes describe. Use the
[publication policy](../development/publication.md#release-validation-gates-57)
to verify the release commit separately; do not carry results forward to another SHA.

| Check | Status | Evidence |
| --- | --- | --- |
| Source cut | Open | Expected: native IPC 136, owner DB schema 105, CLI contract 2 (v0.30.1: 132, 105, 1). The release content also includes #754, #756, #757, #759, #766 and #768 (see [status](../development/status.md)). The cut SHA is recorded here when the preparation lands. |
| Hosted CI on the source cut | Not done | No hosted run of the release commit is recorded. Landing-batch runs of earlier main commits do not qualify it. |
| Third-party notice generation | Not done | No `THIRD-PARTY-NOTICES.html` or `THIRD-PARTY-PACKAGES.csv` was generated from the locked release checkout; the release archives were not checked. |
| Release commit qualification and publication | Not done | No release commit qualification, tag or publication is recorded. |
| Archives, installation, upgrade and rollback | Not done | No release archive, installed binary, v0.30.1 owner-data upgrade or rollback verified here. `scripts/check-release-upgrade.py` checks an upgrade from v0.30.1 (#766); it has not been run against the real release archive. |
| Physical-host and real-provider checks | Not done | No physical-host or live-provider qualification is recorded. |

## Core v0.30.0 release readiness

The approved source cut is Core main `df291db700ddb4b47dd58b08a4023dc1471e0bd7`.
Use the [publication policy](../development/publication.md#release-validation-gates-57)
to verify the release commit separately; do not carry results forward to another SHA.

| Check | Status | Evidence |
| --- | --- | --- |
| Source cut | Verified, untagged | Native IPC 132, owner DB schema 105, CLI contract 1. |
| Hosted CI on the source cut | Passed | [Run 50459474649](https://github.com/tya5/shellboy/actions/runs/50459474649) passed quality, both native shards on Ubuntu and Windows, three native shards on macOS, and macOS DB observation. [Run 50463449486](https://github.com/tya5/shellboy/actions/runs/50463449486) reused that evidence. |
| Third-party notice generation | Passed on source cut | The quality job in run 50459474649 generated `THIRD-PARTY-NOTICES.html` from the locked checkout with the checked-in generator; release archives were not checked. |
| Release commit qualification and publication | Not done | No release commit qualification, tag or publication is recorded. |
| Archives, installation, upgrade and rollback | Not done | No release archive, installed binary, v0.29.0 owner-data upgrade or rollback verified here. |
| Physical-host and real-provider checks | Not done | No physical-host or live-provider qualification is recorded. |

## Core v0.29.0 release readiness

The approved source cut is Core main `0d509bac7eb5e07b07e45cab204ce1a44bd68af7`.
Use the [publication policy](../development/publication.md#release-validation-gates-57)
to verify the release commit separately; do not carry results forward to another SHA.

| Check | Status | Evidence |
| --- | --- | --- |
| Source cut | Verified, untagged | Native IPC 131, owner DB schema 105, CLI contract 1. |
| Hosted CI on the source cut | Passed | [Run 50412956940](https://github.com/tya5/shellboy/actions/runs/50412956940) passed quality, both native shards on Ubuntu and Windows, three native shards on macOS, and macOS DB observation. [Run 50422027228](https://github.com/tya5/shellboy/actions/runs/50422027228) reused that evidence. |
| Third-party notice generation | Passed on source cut | The quality job in run 50412956940 generated `THIRD-PARTY-NOTICES.html` from the locked checkout with the checked-in generator; release archives were not checked. |
| Release commit qualification and publication | Not done | No release commit qualification, tag or publication is recorded. |
| Archives, installation, upgrade and rollback | Not done | No release archive, installed binary, v0.28.0 owner-data upgrade or rollback verified here. |
| Physical-host and real-provider checks | Not done | No physical-host or live-provider qualification is recorded. |

## Core v0.28.0 release readiness

The approved source cut is Core main `6baa5028f87ec0ba48e5f452316c24e813c0c057`.
Use the [publication policy](../development/publication.md#release-validation-gates-57)
to verify the release commit separately; do not carry results forward to another SHA.

| Check | Status | Evidence |
| --- | --- | --- |
| Source cut | Verified, untagged | Native IPC 123, owner DB schema 102, CLI contract 1. |
| Hosted CI on the source cut | Passed | [Run 49657619334](https://github.com/tya5/shellboy/actions/runs/49657619334) passed quality, both native shards on Ubuntu, Windows and macOS, and macOS DB observation. [Run 49667839253](https://github.com/tya5/shellboy/actions/runs/49667839253) reused that evidence. |
| Third-party notice generation | Passed on source cut | The checked-in generator produced a complete 313,565-byte `THIRD-PARTY-NOTICES.html` from the locked checkout. All five notice fixtures passed; release archives were not checked. |
| Release commit qualification and publication | Not done | No release commit qualification, tag or publication is recorded. |
| Archives, installation, upgrade and rollback | Not done | No release archive, installed binary, v0.27.0 owner-data upgrade or rollback verified here. |
| Physical-host and real-provider checks | Not done | No physical-host or live-provider qualification is recorded. |

## Core v0.27.0 release readiness

The release preparation branch `task/core-640-release-0270` is based on Core
`main` `127a17376ecb82e7d7b8e9f1024722f67a7138b8`. Before tagging, follow the
[publication policy's release validation gates](../development/publication.md#release-validation-gates-57)
on the exact `main` SHA that will be tagged.

| Check | Status | Evidence |
| --- | --- | --- |
| Source candidate | Untagged | Native IPC 111, owner DB schema 92, CLI contract 1. |
| Hosted CI on the source cut | Passed | [Run 48983601612](https://github.com/tya5/shellboy/actions/runs/48983601612) passed quality, both native shards on each OS, and macOS DB observation on `127a173`; this does not qualify the release commit. |
| Hosted CI on the release candidate | Pending | No exact-main qualification recorded. |
| Published packages, installation, upgrade and rollback | Not run | No archive, installed binary, v0.26.0 data upgrade or rollback verified. |
| Physical-host and real-provider checks | Not run | No physical-host or live-provider qualification on this candidate. |

## Core v0.26.0 release readiness

The release preparation branch `task/core-release-0260` is based on Core `main`
`cb1343a746bf095158bfeb2e73bdb022525b0fb6`. Earlier source-cut evidence does not
qualify the candidate. Before tagging, the
[release candidate gate](../../scripts/release_candidate.py) requires both
native shards on each of Ubuntu, Windows, and macOS and the independent macOS
DB observation job in the ordinary landing CI run on the exact main SHA.

| Check | Status | Evidence |
| --- | --- | --- |
| Source candidate | Untagged | Native IPC 110, owner DB schema 92, CLI contract 1. |
| Hosted CI on the source cut | Docs only | [Run 48901375285](https://github.com/tya5/shellboy/actions/runs/48901375285) passed docs checks and skipped native jobs at `cb1343a`. |
| Hosted CI on the earlier freeze point | Passed | [Run 48897929829](https://github.com/tya5/shellboy/actions/runs/48897929829) ran both native shards on each of Ubuntu, Windows, and macOS and the independent macOS DB observation job on `be44cf0`. The subsequent push run [48901278355](https://github.com/tya5/shellboy/actions/runs/48901278355) reused the result. Neither run qualifies the release commit. |
| Hosted CI on the earlier docs-only source | Docs only | [Run 48889876036](https://github.com/tya5/shellboy/actions/runs/48889876036) ran docs checks and skipped native jobs on `8f17797e`. |
| Hosted CI on the earlier #632 landing source | Passed | [Run 48885253706](https://github.com/tya5/shellboy/actions/runs/48885253706) ran both native shards on Ubuntu, Windows, and macOS and the independent macOS DB observation job on `84382e5`. The subsequent push run [48889811743](https://github.com/tya5/shellboy/actions/runs/48889811743) reused the result and skipped those jobs. |
| Hosted CI on the release candidate | Pending | No exact-main qualification recorded. |
| Published packages, installation, upgrade and rollback | Not run | No archive, installed binary, v0.25.0 data upgrade or rollback verified. |
| Physical-host and real-provider checks | Not run | No physical-host or live-provider qualification on this candidate. |

## Core v0.25.0 release readiness

The release preparation branch `task/core-release-0250` uses Core `main` source
cut `5692d5ae9a818d8815693bc82e4f8a23876853d8`. Record results against the
immutable candidate SHA; source-cut evidence does not qualify the candidate.

| Check | Status | Evidence |
| --- | --- | --- |
| Source candidate | Untagged | Native IPC 100, owner DB schema 90, CLI contract 1. |
| Hosted CI on the source cut | Passed | [Run 47640044180](https://github.com/tya5/shellboy/actions/runs/47640044180): Ubuntu, Windows, and both macOS shards on `5692d5a`. |
| Hosted CI on the release candidate | Pending | No candidate run recorded. |
| Published packages, installation, upgrade and rollback | Not run | No package, installed binary, real-data upgrade, or rollback verified. |
| Physical-host checks | Not run | Work-PC startup and real Windows logoff and shutdown were not observed. |

## Core v0.24.0 release readiness

The release preparation branch `task/core-release-024` uses Core `main` source
cut `39022f986699074ee870a94d9f9a4f30de595b46`. Record results against the
immutable candidate SHA; source-cut evidence does not qualify the candidate.

| Check | Status | Evidence |
| --- | --- | --- |
| Source candidate | Untagged | Native IPC 95, owner DB schema 87, CLI contract 1. |
| Hosted CI on the source cut | Passed | [Run 47516142208](https://github.com/tya5/shellboy/actions/runs/47516142208): Ubuntu, Windows, and both macOS shards on `39022f9`. |
| Hosted CI on the release candidate | Pending | No candidate run recorded. |
| Published packages, installation, upgrade and rollback | Not run | No package, installed binary, real-data upgrade, or rollback verified. |
| Physical-host checks | Not run | Work-PC startup and real Windows logoff and shutdown were not observed. |

## Configured instruction layer content (#582)

On macOS, the focused owner IPC and CLI tests passed: an exact 8 MiB project
body round-tripped across multiple frames and streamed byte-for-byte to stdout;
changed content, a stale registration, a wrong Thread or path, non-file and
invalid UTF-8 sources, and loader limits were refused. An issued shell origin
could observe metadata but not read the body. Hosted and other-OS evidence was
not collected locally.

## External CLI attachment send (#586)

`external_attachment_send_is_atomic_and_keeps_sender_label` uses a disposable
owner to check both input modes, original managed bytes, whole-batch rejection,
and recorded sender label and kind. Studio, ACP and installed clients are
separate witnesses.

## Native draft attachment transfer (#571, #573)

| Check | Evidence |
| --- | --- |
| Native upload and retention | `native_draft_uploads_share_managed_retention` uses a temporary owner, all four image formats, opaque file bytes, and refusal cases. It checks original bytes and extensions, protected byte totals, and collection after release. |
| Draft submission | `native_draft_uploads_reach_model_with_original_bytes` uploads and submits the four image formats and a named file through native IPC; a loopback model observes the MIME types, the original file name and original bytes in the prepared request. |
| Installed clients and live providers | Not run; the temporary owner witness does not prove client integration or provider acceptance. |

## Core v0.23.0 release readiness

The release preparation branch `task/core-release-023` is based on Core `main`
at `b2faab622ca5154f5e2bc08d1bc023b260a8718f`. Record results against the
immutable candidate SHA; source-cut evidence does not qualify the candidate.

| Check | Status | Evidence |
| --- | --- | --- |
| Source candidate | Untagged | IPC 85, owner DB schema 86. |
| Hosted CI on the source cut | Passed | [Run 47129742996](https://github.com/tya5/shellboy/actions/runs/47129742996): Ubuntu, Windows and both macOS shards on `b2faab6`. |
| Hosted CI on the release candidate | Pending | No candidate run recorded. |
| Published packages, installation, upgrade and rollback | Not run | No package, installed binary or real-data swap verified. |
| Physical-host checks | Not run | Work-PC startup and real Windows logoff and shutdown were not observed. |

## Core v0.22.0 release readiness

The release preparation branch `task/core-release-022` is based on Core `main`
at `0a6eec5d96ebc5841d54fdcf303378e4beea3224`. Record results against the
immutable candidate SHA; source-cut evidence does not qualify the candidate.

| Check | Status | Evidence |
| --- | --- | --- |
| Source candidate | Untagged | IPC 80, owner DB schema 84. |
| Hosted CI on the source cut | Passed | [Run 46967813777](https://github.com/tya5/shellboy/actions/runs/46967813777): Ubuntu, Windows and both macOS shards on `0a6eec5`. |
| Hosted CI on the release candidate | Pending | No candidate run recorded. |
| Published packages, installation, upgrade and rollback | Not run | No package, installed binary or real-data swap verified. |
| Physical-host checks | Not run | Work-PC startup and real Windows logoff and shutdown were not observed. |

## Compaction fallback removal (#542)

| Check | Status | Where | Command or method | Result |
| --- | --- | --- | --- | --- |
| Removed settings | Covered by automated tests | Temporary configuration | `removed_global_compaction_keys_are_rejected_with_migration_guidance` | Both removed keys are refused; no compatibility path. |
| Default proactive threshold | Covered by automated tests | Temporary owner and loopback model | `proactive_threshold_compacts_once_at_the_next_boundary`, `proactive_threshold_does_not_fire_below_threshold_or_when_disabled` | No trigger at 199,999; one adopted attempt at 200,000 with no numeric override. |
| Installed or live-provider verification | Not run | Real owner or provider | — | Synthetic tests do not establish a production upgrade or provider result. |

## Windows console control (#545)

The Windows-only `headless_console_break_closes_owner_cleanly` integration test
uses an isolated console and targets the owner process group with Ctrl+Break.
It checks the normal stopped receipt, zero exit, endpoint removal, and startup
diagnostics on reopening the same data: validation runs without a dirty-session
quick check. Hosted execution of this revised witness is pending. This
case does not exercise Ctrl+C or native console close. Real logoff, system
shutdown, and an OS deadline interrupting startup or close are not verified.

## Core v0.21.0 release readiness

Record verification results against the immutable candidate SHA. Passing checks do
not authorize tagging or publication; both require the user's approval.

| Check | Status | Where | Command or method | Result |
| --- | --- | --- | --- | --- |
| Source candidate | Pending | Core repository | Record the immutable release-cut SHA here | No candidate SHA recorded. IPC 78, owner DB schema 83. |
| Hosted CI: Linux, Windows, macOS | Pending | GitHub Actions | Require the tests on Ubuntu and Windows and both macOS test shards on the exact candidate | No candidate result recorded. |
| Published packages and installed binaries | Not run | Hosted runners and physical devices | Verify published checksums and the corresponding installation | No v0.21.0 package or installation verified. |
| Real-host upgrade and recovery | Not run | Real owner host | Verify backup, upgrade and rollback on a clone before any authorized swap | No v0.21.0 installation or real-data swap verified. |
| Live provider and interactive terminal | Not run | Real host and macOS, Linux, and Windows terminals | Verify a live request, attach, quit, reopen, and restoration | No v0.21.0 live or real-terminal result recorded. |

## Core v0.20.0 release readiness

The release preparation branch `task/core-v020-prepare` is based on Core `main`
at `089cfc80a120efb8e478f5c47c2b5ed4e3057edd`. Resolve and record its exact tip before running
checks. Earlier releases or task-branch results are not candidate evidence. Dates are UTC.

| Check | Status | Where | Command or method | Result | Date (UTC) |
| --- | --- | --- | --- | --- | --- |
| Source candidate SHA | Candidate, untagged | `task/core-v020-prepare` | Resolve and record the exact branch tip | IPC 71, schema 80. | 2026-11-30 |
| Hosted CI: Linux, Windows, macOS | Pending | GitHub Actions | On the exact candidate SHA, require `Tests` to pass on Ubuntu and Windows and `Run macOS test shard with timing records` to pass on both macOS shards; build-only success does not qualify | No candidate result. | - |
| Published packages and installed binaries | Not run | Hosted runners and physical devices | Verify published checksums and install the matching package; record runners and devices separately | No v0.20.0 archive or installation verified. | - |
| Real-host upgrade and recovery | Not run | Real owner host | Verify backup, upgrade and rollback on a clone before any authorized real-data swap | No v0.20.0 swap verified. | - |
| Live provider and interactive terminal | Not run | Real host and macOS, Linux, and Windows terminals | Record live request and terminal attach, quit, reopen, and draft/view restoration separately | No v0.20.0 live or real-terminal evidence. | - |

## Core v0.19.0 release readiness

This table records release evidence for tag `v0.19.0` at `ee82d3d31df90cdb39ea3e80c4f59b761cf84f8d`.
Hosted checks and archive publication do not verify an installed owner or a real-host swap. Dates are UTC.

| Check | Status | Where | Command or method | Result | Date (UTC) |
| --- | --- | --- | --- | --- | --- |
| Source candidate SHA | Tagged | GitHub | Resolve `v0.19.0` | `ee82d3d31df90cdb39ea3e80c4f59b761cf84f8d`; IPC 61, schema 79. | 2026-11-29 |
| Hosted CI: Linux | Passed | GitHub-hosted Ubuntu | `Rust checks` [46271282489](https://github.com/tya5/shellboy/actions/runs/46271282489) on the tagged SHA | Ubuntu check passed. | 2026-11-29 |
| Hosted CI: Windows | Passed | GitHub-hosted Windows | `Rust checks` [46271282489](https://github.com/tya5/shellboy/actions/runs/46271282489) on the tagged SHA | Windows check passed. | 2026-11-29 |
| Hosted CI: macOS | Passed | GitHub-hosted macOS | `Rust checks` [46271282489](https://github.com/tya5/shellboy/actions/runs/46271282489) on the tagged SHA | Both macOS shards passed. | 2026-11-29 |
| Release build and publication | Passed | GitHub Actions | Tagged release run [46273382035](https://github.com/tya5/shellboy/actions/runs/46273382035) | Built Linux x86_64, Windows x86_64, and macOS arm64; assembled archives, installers, and `SHA256SUMS`, and published the release. Installer jobs were skipped. | 2026-11-29 |
| Real-host swap (clone, then real data) | Passed | macOS 26.3.1, Apple silicon | Verified the archive checksum and ran a trial on an APFS copy of the existing data. Then made a full data backup and installed v0.19.0 over v0.18.0. | Trial: schema upgraded from 78 to 79, `status` and `thread list` answered, and the owner stopped cleanly. The trial took about 9 minutes because of the startup database check. After installation, the owner was ready, the CLI answered at IPC 61, and Studio v0.6.0 connected. Recovery from the backup was not exercised. | 2026-11-30 |
| Installed binary: macOS | Not verified | Real macOS host | Verify the published archive and run `--version`, `serve`, `status`, and `thread list`. | Not run for v0.19.0. | - |
| Installed or packaged binary: Linux and Windows | Not verified | Hosted runners and physical devices | Verify and install the requested release, then check `--version`. Record real-device installs separately. | Not run for v0.19.0. | - |
| Live provider | Not verified | Upgraded owner on a real host | Record the outcome of a live request. | Not run for v0.19.0. | - |
| Real terminal: macOS | Not verified | Interactive macOS terminal | Attach, quit, close, and reopen; check owner continuity and restored draft/view. | Not run. | - |
| Real terminal: Linux | Not verified | Interactive Linux terminal | Attach, quit, close, and reopen; check owner continuity and restored draft/view. | Not run. | - |
| Real terminal: Windows | Not verified | Interactive Windows terminal | Attach, quit, close, and reopen; check owner continuity and restored draft/view. | Not run. | - |
| Physical device checklist | Not verified | Real devices | Record device, OS, terminal, and exact candidate SHA; check connection, input, scrolling, and selection. | Not run; synthetic checks do not count. | - |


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

## Received asks by reply state (#520)

- 2026-12-01, macOS arm64: formatting, generated protocol schema, locked test compilation, test layout and watchdog checks passed. The focused integration test passed (1/1) for named inbox selection, exact `message get` reply parity, and terminal cursor continuation/refusal; the focused driver test passed (1/1) for open and ignored Thread duties.
- Hosted, installed, and real-user validation were not run locally.

## Startup progress record (#548)

Focused fixtures cover same-connection SQLite cache-miss activity during both
integrity checks, an atomically published progress record after abrupt process
exit, missing/malformed records, unavailable estimates, and selection of prior
completed-start diagnostics. Separate fixtures cover same-database and same-kind
selection by check scope and file generation, page-count scaling, minimum
progress for remaining time, and omission when the historical baseline is exhausted.
These are synthetic fixtures; end-to-end Studio
presentation and real force-quit behavior on each OS require separate acceptance.

## Owner Docs registry (#553 step 1)

- The registry IPC/CLI test uses a temporary owner and checks that custom reads use its registry even with a different selected CLI configuration. It covers registration changes, typed migration notices, and no TOML rewrite.
- The startup transaction failpoint reopens a disposable database after a pre-commit error and checks that neither rows nor receipt survived. After commit, it verifies that a later startup with a different config path does not restore a removed source.
- Hosted Linux, macOS, and Windows results are required; these tests do not establish acceptance on an installed owner or real user configuration.

## Selected context lookup (#798)

Synthetic storage tests compare the trigger-maintained context memberships with
an authoritative path/node join after append, fork, rewind, edit, compaction,
and a recovery ordinal splice. They also cover rollback, tombstones, and missing
payloads. A separate in-memory measurement grew the selected path from 10 to
10,000 nodes with 20,000 unrelated context memberships; the lookup took 42 SQLite
VM steps at both sizes. That observation is not a test gate. No live database,
installed-owner or hosted validation is implied.
