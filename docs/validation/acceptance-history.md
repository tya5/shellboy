# Validation record

## Core v0.18.0 release preparation

Evidence is tied to the source SHA and environment below. This is not a
release-candidate, installed-binary, or device sign-off.

### Verified

| Source | Environment | Command or method | Observed result |
| --- | --- | --- | --- |
| #311 landing `41f9f9d88fde7e71139ebfcd40f76c58318517bf` | GitHub-hosted Ubuntu, Windows, and macOS (two shards) | [`Rust checks` 46172328511](https://github.com/tya5/shellboy/actions/runs/46172328511): test-timing runner on Ubuntu/Windows; `cargo test --locked` with each shard's targets and `--no-run`, then the timing runner on macOS | All four platform check jobs passed. This is the cutover landing result, not a device or final release result. |
| Published `cb6ab137fc38667aa00c8ba94d41b89873dbbe96` (#311, Context follow-up, #479) | Same hosted platform matrix | [`Rust checks` 46178997348](https://github.com/tya5/shellboy/actions/runs/46178997348): same compile/test workflow, including the integration harness | All four platform check jobs passed. The timing logs show `config_edit::docs_registry_ipc_uses_selected_config_and_fences_stale_edits` passed on all three OSes using fixture config files. |
| Published `cb6ab13`, #311 terminal lifecycle witness | Hosted Ubuntu and macOS shard 2; temporary data, spawned owner and shell, scripted PTY and loopback fixture | `termination_signals` test executable, `tui_quit_and_terminal_loss_leave_existing_serve_instance_running`, in run 46178997348 | Passed on both Unix runners: quitting and dropping the test terminal left the same owner and shell running. This test is Unix-only; the Windows check does not execute it. A scripted PTY is not a user's terminal, and loopback is not a live provider. |

At this checkpoint the stacked #476 tip `abf210a18cce747e0f9077a1c08da8092c0ee6bd`
was queued in [run 46183877816](https://github.com/tya5/shellboy/actions/runs/46183877816).
It gates that exact stack including #450 `5eda4bc`, not the published baseline
above. No result from it is counted here.

### Not run or not verified

| Check | Environment and method still needed | Status |
| --- | --- | --- |
| [#311 real-host swap](https://github.com/tya5/shellboy/issues/311) | On an approved host, record the exact candidate and installation method, then verify owner identity and live work across TUI quit/terminal loss and verify saved draft/view restoration on relaunch. Check owner loss separately. | No swap or installed-owner result recorded at this checkpoint. |
| Real terminals on macOS, Linux, and Windows | Run the candidate interactively in a real terminal on each OS. Record OS, terminal/version, candidate SHA, actions and outcomes, including attach, quit, terminal close, and relaunch. | Not verified on any of the three OSes; CI, synthetic PTYs, and mocks do not count. |
| [Studio #10 device checklist](https://github.com/tya5/shellboy-studio/issues/10) | Record the actual phone/device, OS, browser, target SHA, and results for connection, IME and keyboard, scrolling, selection and unauthenticated display. | Separate, open device gate. No physical device pass established by this record, a synthetic 390px viewport, or headless checks. |
| Final release candidate | Recheck the exact assembled release SHA and, separately, any approved installed or packaged binary. | Not verified here. No tag, publication, deployment or user-data migration was performed. |

## Core #421 Unit 2: operation evidence

Witnesses cover synthetic pending/current/old/expired/missing receipts, lost read and mutation responses, non-receipted writes, parse/prewrite and admission refusals, and structured exec channels. No IPC client or real provider behavior is covered.

## Core #311 native recurring-work lists

Two focused macOS tests passed. Schedule and Service lists returned the exact
rows from the connected owner, refused another instance with the same Thread
ID, did not fall back if the listener was absent, and respected cancellation.
The existing recurring-work mutation witness also passed. This does not test
subscription removal or detached startup.

## Core #311 saved change delivery

Two focused macOS tests passed. A real native cursor gap reached the TUI
through `BrowserResync`, by which time the old page ticket was cancelled. The
UI's deferred-action path requested exactly one bounded first page with a
continuation. A separate saved usage update refreshed the scoped management
observation. Neither test covers wait-pool saturation, terminal attachment, or
replacement-owner acceptance.

## Core #311 native Thread archive

On macOS, the independent-owner browser witness archived and unarchived the
selected Thread through the production adapter, refused an ID from another
owner, and observed that the other owner remained unchanged. The separate
notice witness at 80 columns renders both full owner-prefixed operation IDs
from an archive and an unarchive lost reply in F1 details, with an empty list
and in both languages. The display keeps up to the existing 32-command capacity
in completion order and explicitly marks older omissions. The management
witness distinguishes unknown from refused and follows the exact receipt ID.
Formatting, all-target Clippy with warnings
denied, test layout, and language audit passed locally. No hosted CI or
full native disconnect cutover is established by this slice.

## Core #382 attachment replay prefixes

On macOS, the attachment integration filter passed 67 tests (one opt-in
real-proxy test ignored); the separately run automatic compaction and detached
retry test passed. Consecutive loopback requests preserve earlier serialized
input items across first adoption, a changed-file retry, loss of binary, and
detached exclusion adoption. No installed-owner or provider cache measurement.

## Core #381 list read bounds

Local `cargo check --tests --locked`, test layout, and classified language
audit passed. Synthetic witnesses check sparse state continuation, receipt
category work, and page-scoped status. Hosted checks and a matched IPC client
pair are not established by the local gates.
The default `status` view is checked with a SQLite VM-step witness as terminal
history and unrelated Threads grow. `--all` and terminal `--state` still scan
ordering keys in proportion to matching work; revisit if `status --all` is slow
on a real workload.
## Core #381 history reads

Item 8 keeps the exact pre-GC refusal: only prune sources can incur the
O(consumer graph) reachability check; ordinary nodes do not traverse it. A
retained source still returns its body. Revisit only after a real slow
`history get` on a prune source. No stored projection or migration.

## Core #379 CLI and guide audit fixes

On macOS the temporary-owner service integration test failed before the fix with `target_unavailable` and passed after it (one test). It observes saved output while the service still runs, then observes termination after an explicit stop, without a Run. The compiled CLI help was checked for the distinct cursor rules and dotted-key quoting. No installed-owner or other-OS verification.

## Core v0.15.0 release preparation

The manifest and lockfile agree on `0.15.0`. Exact owner identity uses the
compiled package version and the optional build Git SHA, not a separate VERSION
file; the Welcome wire fixture uses the same package version source. This
covers version alignment only. A non-publishing selector dry run is not native
CI or packaged-binary evidence. Exact landed-SHA release checks, tag creation,
publication, and installed-binary validation are separate.

## Core #348 Thread-owned services

Local macOS witnesses exercised real service exit and graceful owner restart, explicit stop/start/remove, an IPC file trigger that starts a Turn through a loopback model mock, and rotation that expires an evicted cursor without advancing its generation. The schema upgrade fixture preserves existing timed definitions, executions, and output. The Ubuntu test job in run 45117810911 passed at `a6e4f870`, including `forced_owner_death_cleans_and_restarts_enabled_service`: it kills only the owner and checks native cleanup, restart, `enabled=1`, and zero notices. That run did not exercise macOS or Windows; forced owner death was not part of the local macOS checks listed here.

## #315 Retry after partial output (source only)

The previous candidate `6d4e7b970203dbff3ccf71a2bf8fb5266566f72a` and CI runs
44635923404 / 44635928278 are historical, not evidence for the owner-policy
successor. Source inspection traces strict live envelope authority to only the
conversation classifier, output observation to the existing discard audit,
and removal of the config field to ordinary strict unknown-field validation.

Authored, not run: a full created/in-progress prefix, reasoning item and strict
500/429 assert an actual retry and its audit record; controls retain non-retry
for typed terminals, other 4xx, `[DONE]`, malformed and duplicate terminal fields.
Partial text and completed tool items are audited outside selected history and
not executed or replayed. Both booleans for the retired key are rejected in the
config fixture. The shared summary classifier still excludes the live terminal
exception. The earlier #313 acceptance entries below are historical.

No formatting, build, tests, CI or provider validation was run for this successor.

## Core U2 proactive Driver/Stop causal repair (bounded clean-source evidence)

Parent source: `49f6c8fdeae90205808f14f7e816fba56a679601`. Exact clean patch SHA-256: `f353a7ab28fccde07d0e60fcca43c363c3b6345b1d171c76d724cc1868fc9235` (six source/test files; immutable copy under `.local/private-reports/studio-current-20261113/closed-stop-uninstrumented-final-clean-20261118/`). Independent source review closes the three correlated Driver/Stop ownership seams at bounded source scope: `.local/leader/core-u2-closed-stop-2915ecb-causal-repair-review-20261118.md`, SHA-256 `533d6873e0052714fd9d71f8f0c08accc0559093dcf5ceb48200770cfc7bfad0`.

- Static: Rust `+1.99.1` fmt/check (`cargo fmt --all -- --check && cargo check --locked --tests`), execution `6affffc3-677f-416e-bfb6-2bb276511190`; exit 0, cleanup confirmed.
- Changed-contract control: exact original integration selector `runtime_features::proactive_closed_spill_then_cancelled_summary_preserves_adoption`, execution `4e022876-0da4-49d0-8a76-4b992d3ddabf`; exit 0, cleanup confirmed, 1/1 passed, 1432 filtered, 1.59s. Log SHA-256 `2e424b13964a2df757a39849d793e168800b6bd7bd4e88d21bc583a5dc8f46b9`. On clean bytes the saved exact report row is terminal cancelled/nonprovisional with its original GC token and the distinct trigger Run is stopped.
- Separate causal trace: instrumented original-path log/source are preserved under `.local/private-reports/studio-current-20261113/closed-stop-full-publication-fence-trace-49f6c8f/`; that trace was used to select the repair and is not a clean-source test receipt. Original Finish is not replaced by manual SQL in the retained integration contract.
- Scope limits: these are a bounded source verdict and one exact clean integration control. Full normal suite, DB-observation tests, strict all-target Clippy, complete-unit independent review, platform CI and integration/landing are pending on the final committed SHA. Historical REDs/misses and U2 STOP remain unchanged.


## CORE301 c0-rooted GC port follow-up (candidate, uncommitted)

Environment: macOS arm64, synthetic DBs and loopback mock provider; no paid API
or user database. Worktree branch `task/core301-single-request-port-63724`, committed
parent `039e495797e8d557f2dd49fdde694a660a4dc247`, based on c0
`c0c1d82767f061c60c2f4d46673a3cfa30560145`.

### Evidence correction for final 994 candidate (2026-11-15)

This is the current authority for SHA `994a4767cfe514bc0fa0bffc2ed3022677711251`; the older C4 batch claims below are historical and do not override these exact receipts.

- `core301-994-final-preflight71-63724.log`: guarded format/check plus 15 exact controls passed on 994. This is focused evidence only.
- `core301-full-native-994a476-63724.log`, execution `233b6a28-b8b0-4752-957a-9eec6e9d5a20`: guarded `cargo test --locked` exited 101 after 761.619s; cleanup confirmed; library 2,641 passed / 0 failed / 25 ignored; integration 1,408 passed / 6 failed / 19 ignored; trailing 0-test selector is not evidence. The six exact failed tests and source-confirmed summary-limit projection cause, plus remaining hypotheses, are enumerated in `.local/private-reports/studio-current-20261113/core301-994-full-native-causal-report-20261115.md`. This 994 RED is separate from fb's nine failures. No full-native qualification is established.
- `core301-c4-final-controls60-63724.log` is RED: attachment witness test failed because its fixture lacked the `run.id` column; the corrected controls61 receipt is the later pass. Do not cite controls60 as all-pass.
- `core301-fb056-postfinish-controls39-63724.log` is mixed: the active-spill cancellation and persistent active/closed summary tests passed, but `record_after_remeasurement_fault` failed at ActiveSpill because its oracle expected `failed` after strict FINISH had already adopted. It does not prove later storage/retired/rollback tests. Those have separate controls41/42 receipts.
- `core301-uncalibrated-active-positive-controls66-63724.log` is mixed: active site passed; late-prefix returned `NoTarget` because the fixture had no earlier completed Turn while correctly retaining the latest-Turn fence. The later paired valid fixture is controls67.
- C5 owner-Stop policy: the source witness reports only `RejectionReason`; it never cancels the token. The existing Run owner controls cancellation. Token-first is `Cancelled`; DB-witness-first is `RunStopped` and may durably label the attempt `failed`, while Run Stop still finishes. The exact DB-first receipt `core301-c5-stop-owner-controls-63724.log` failed the previous `Cancelled` expectation and is preserved as RED; the new separate order assertions and end-to-end DB-first controls passed 1/1 each in `core301-c5-policy-source-fault-exact-63724.log`. No provenance wrapper, stop-reason reread or global cancel is accepted.
- C5 source-facts check `core301-c5-sourcefacts-check4.log` and three exact post-shape controls passed; current routing/metrics/provider-scope edits are being rechecked against the six prior native reds under `core301-994-six-reds-exact-63724.log`. Neither transfers qualification from 994 or preflight71. No same-SHA full native, independent delta review, three-OS or landing qualification exists.


Focused exact-source results:

- On the latest source before the documentation-only status update, `cargo fmt --all --check`, `cargo check --locked --tests`, and exact `control::driver::proactive::fault_tests::record_tests::record_after_cancellation` passed in `core301-final-fmt-check-record30-63724.log` (execution `ad1f38f3-83af-43e8-9815-38e48c0d96ab`; command is in the shell receipt).
- `control::driver::proactive::fault_tests::record_tests::record_after_cancellation` passed 1/1 in `core301-runstop-order-controls24-63724.log`.
- `runtime_features::proactive_active_spill_then_cancelled_summary_preserves_adoption` passed 1/1 after explicit RunStopped precedence repair in `core301-runstop-witness-token26-63724.log` (execution `241b0533-5246-4187-ac15-5cd3fffbd674`; exact command in receipt).
- `runtime_features::proactive_resumes_when_an_older_complete_tool_group_becomes_reducible` passed 1/1; this exercises selected-R/latest-tool tail and append during provider wait in `core301-active-append-control27-63724.log` (execution `90377c6c-801c-4230-9a99-ddd7060d9943`).
- `compaction::gc_coordinator::attachment_witness_tests::selected_attachment_mutation_rejects_but_append_only_tail_remains_eligible` passed 1/1; `control::driver::proactive::fault_tests::record_tests::bounded_stage_schema_rejects_numeric_strings_content_and_untyped_usage` passed 1/1 in `core301-record-schema-controls18-63724.log`.
- Real capacity-one writer custody tests passed 1/1 each: `storage::lane_budget_tests::shutdown_joins_writer_owned_gc_after_draining_queued_completion_reply` and the then-current cancellation control in `core301-final-lifecycle-controls29-63724.log` (execution `3ff31770-4132-4d02-ba26-88592ee2af97`); that cancellation test name/semantics are superseded by the latest pre-cancel-before-planning contract below. The first installs a coordinator-owned producer, queues completion behind a held writer, observes its DbReply, and proves shutdown waits for producer join; it is not all GC shutdown/fault qualification.
- `runtime_features::proactive_active_candidate_rejects_source_protection_tool_and_unwitnessed_epoch_mutations` passed 1/1 in `core301-witness-rollback-controls28-63724.log`.

Latest c0-rooted source evidence (worktree still changing; base `039e495797e8d557f2dd49fdde694a660a4dc247`):

- `cargo check --locked --tests` passed in `core301-shared-evaluator-artifact-check20-63724.log`; formatting used installed rustfmt via Rust 1.99.1.
- In `core301-cac-artifact-controls21-63724.log`, exact summary-key stability, selected-attachment mutation, pre-cancel-before-planning, ordinary/background pre-reply mutation and RejectFinal SQL rollback tests each passed 1/1. Exact active RunStop and `runtime_features::proactive_resumes_when_an_older_complete_tool_group_becomes_reducible` passed 1/1 each; the latter retains latest complete tool group outside R, preserves a valid append during provider wait exactly once, adopts summary, and completes following work.
- The batch's three manual selectors used a wrong module path and ran zero tests; they are not evidence. Correctly qualified `compaction::summary::append_adoption_tests::{append_tail_survives_summary_adoption,batch_append_tail_survives_summary_adoption,source_hash_edit_rejects}` each passed 1/1 in `core301-manual-artifact-controls22-63724.log`.
- After adding direct recipe coverage, `compaction::tests::shared_summary_artifact_keeps_key_payload_and_projection_in_one_recipe` passed 1/1 in `core301-summary-artifact-recipe-test24-63724.log`. Its first run failed on an invalid synthetic marker fixture and is preserved in `...test23...`.
- Exact `runtime_features::proactive_active_spill_then_cancelled_summary_preserves_adoption` passed 1/1 in batch21. There was no registered test matching the attempted natural-name selector; its zero-test result is not evidence. The positive growing-active-range test above reaches normal Turn completion after adoption.

Exact `fb056edbc41aecb13cc3b1f43d7d6fbdfe4d521a` full-native terminal: guarded `cargo test --locked`, execution `cda9169b-2505-42e4-88e3-81b5cefacd41`, exit 101, 2,632 passed / 9 failed / 25 ignored, 482.87s; process cleanup confirmed, peak owned RSS 2,045.8 MiB. Log and resources: `core301-full-native-fb056-63724.log` and `core301-full-native-fb056-63724-resources.tsv`. This is a real RED on fb, not 039e and not cross-SHA evidence. First failures classify as follows:

- `completed_trigger_real_run_turn_rejections...`: original-cda 60s watchdog waiting the durable discard pipeline. A source-state `RunStopped` was mapped to explicit cancellation before durable witness publication; C4-2 now preserves one typed reason plus provenance, scopes the probe to captured Run ID, and only explicit-stop provenance cancels the shared owner token. Exact direct status/log rejection test and actual explicit RunStop integration passed 1/1 each in `core301-runstop-cause-controls30-63724.log`.
- `record_after_cancellation` active-spill expected a post-Stop active-planning stage, whereas the accepted contract returns typed `Cancelled` before reservation/planning. The phase oracle now expects the closed-summary caller/pre-cancel result; earlier committed spill remains. This exact test passed 1/1 in `core301-fb056-postfinish-controls39-63724.log`.
- Persistent active/closed summary, storage, remeasurement: the checkpoint callback runs after the stage returns. Native summary return follows atomic replacement/path/stage/FINISH commit, so post-FINISH injection cannot undo adoption; a fault at active-spill can still be armed before the following active-summary FINISH. Exact persistent active/closed, storage, and remeasurement controls pass with their preserved trigger-hit, shutdown, path, stage and terminal assertions in `core301-fb056-postfinish-controls39-63724.log`, `core301-postfinish-storage-controls42-63724.log` and `core301-remeasurement-exact41-63724.log`. `record_after_rejected_final_write` remains the true rollback negative and passed 1/1 in controls42, retaining prior spills and no summary/path/stage fact. The historical retired-write controls were removed in #309 and are not current coverage.
- The two uncalibrated watchdog failures remain open. Inspection found their old fixture held a pending real Driver response while directly invoking summary with an unrelated local boundary mutex, contradicting the production per-Thread boundary. The replacement fixture seeds real history, separate completed provider attempts per tool group, exact W1/STAGE token, and the actual `Control` Thread boundary. It reaches the summary HTTP with `tools=[]`, then strict adoption returns `InvalidState` before the injected postcommit storage checkpoint (`core301-uncalibrated-active-final-validation62-63724.log`). The first rebuild was informative but not evidence: it rejected the intended positive because the selected tool output projection was smaller than the short summary. The fixture now uses two complete source results of 10,000 repeated words each, separate provider attempts per tool round (valid output-item spans), exact W1/STAGE token, and the real boundary. Active and late-prefix uncalibrated sites both pass 1/1 with `adopted`, stage fact, replacement provenance, target-plan absence and postcommit storage injection asserted in `core301-uncalibrated-active-positive-controls66-63724.log`. The earlier pre-fix seeded failure remains recorded; no weakened shrink or token assertion.

Current-source final-format/check batch `core301-c4-final-controls60-63724.log`: Rust 1.99.1 `fmt --all --check`, `cargo check --locked --tests`, exact attachment-mutation/append-tail, ordinary/background pre-reply mutation and durable RunStopped Status/log tests all passed 1/1 each. This verifies affected C4 source only; it does not replace a complete new-SHA normal-native run or bounded independent delta review.

Rollback evidence update: after the strict-FINISH ordering review, exact `control::driver::proactive::fault_tests::record_tests::record_after_rejected_final_write` passed 1/1 in `core301-rollback-finish-oracle17-63724.log` (execution `e42f6664-bcef-47a4-a752-e2dcdcc464c5`; unchanged watchdog). For `ActiveSpill`, rejected strict FINISH rolls back the active summary and its stage fact together; the test verifies unknown outcome, unchanged committed-stage set, no summary replacement, two earlier spill replacements retained, path prefix, reasoning epoch and allowed append revision. This closes that focused fixture, not every rollback/fault mode. Earlier attempts/logs remain preserved as failed evidence. A full native run on exact SHA `039e495...` had 2,626 passed, 9 failed and 25 ignored; those results do not qualify the changing follow-up SHA. No full standard check, CI, independent source review, three-OS qualification or main landing is claimed. Prepared HTTP source remains unchanged; provider readiness and physical-memory/OOM guarantees remain untested/unclaimed.


## CORE306 saved-attempt provenance producer (source unit in progress)

Source branch `issue-306-saved-attempt-provenance-63724`, based on main
`031c034edc970f37c02f031c81989b931fbf506d`. Read-only design
`.local/private-reports/studio-current-20261113/core306-saved-attempt-provenance-design-20261115.md`
(SHA-256 `e4e941a4d459c492706c588e27a9a426d9d57ed84d528b7f76aa5d2509649c5e`)
anchors the source relationship and consumer contract.

- Guarded `cargo check --locked --tests` passed on the current uncommitted source
delta: execution `55c7f0c3-4a2b-4238-82e5-09cb554c6142`, exit 0, cleanup confirmed.
- Five fully qualified exact tests passed 1/1 each under guard/rust-slot:
`history::relations::tests::attempt_provenance_requires_one_exact_owner_and_skips_other_kinds`,
`history::relations::tests::unique_malformed_attempt_owner_is_strict_not_absent`,
`history::relations::tests::attempt_owner_lookup_uses_node_index_and_never_reads_output_payload`,
`protocol::node_provenance_attempt_id_is_optional_and_legacy_absence_roundtrips`, and
`protocol::exported_schema_matches_committed_protocol_schema`; execution
`e80e7758-b207-4379-ad48-f1bb7a58536e`, exit 0, cleanup confirmed.
- Guarded protocol schema generation passed: `core306-protocol-schema-64dd.log`.

These are focused component results, not final qualification. The full standard
`sh scripts/check.sh` has not run on a clean committed SHA; independent review,
three-OS CI and main landing are not established. No schema migration or user DB,
installed Core, restart, provider, or release operation was performed. The initial
hybrid knowledge search reported incomplete semantic indexes; keyword fallback had
no relevant hits, and no re-indexing was attempted.

## CORE306 saved-attempt provenance producer (source candidate; final qualification pending)

- Core worktree: branch `issue-306-saved-attempt-provenance-63724` at landed main
`031c034edc970f37c02f031c81989b931fbf506d`, one writer. No main/remote push yet.
- Read-only basis: `.local/private-reports/studio-current-20261113/
core306-saved-attempt-provenance-design-20261115.md`, SHA-256
`e4e941a4d459c492706c588e27a9a426d9d57ed84d528b7f76aa5d2509649c5e`. It maps
existing output_item attempt association and the separate client canonical source
identity.
- Guarded `cargo check --locked --tests` passed on the current uncommitted delta:
execution `55c7f0c3-4a2b-4238-82e5-09cb554c6142`, exit 0, cleanup confirmed.
- Five fully-qualified `-- --exact` controls each passed 1/1: unique/ambiguous/missing
assistant output owners, malformed unique owner strict rejection, output_item node
index plan and no payload read, legacy/optional typed DTO, and generated schema parity.
Execution `e80e7758-b207-4379-ad48-f1bb7a58536e`, exit 0, cleanup confirmed; exact
log `core306-provenance-focused.log`. Guarded format exit 0 is in
`core306-provenance-fmt.log`; schema regeneration exit 0 is in
`core306-protocol-schema-64dd.log`.
- First full guarded `sh scripts/check.sh` on clean d4dd SHA terminated RED:
execution `8196dc7d-4992-410a-8068-f1c3d3268d7f`, exit 101/cleanup confirmed,
2,652 library passed/25 ignored; integration 1,415 passed/1 failed/19 ignored.
Sole failed `history::history_metadata_links_real_executions_and_preserves_fork_origin`
fixture used invalid literal attempt ID `attempt`; the new strict `InvalidState` is
intended. Fixture-only follow-up replaces the 3 matching literals with a fixed
canonical UUID; no strictness/assertions are weakened. The run stopped before the
later `test-db-observation` selector. Fresh complete standard check on the fixture-fix
SHA is pending. Independent bounded source review on d4dd is accepted, no scoped
P1/P2; artifact `.local/leader/core306-d4dd-saved-attempt-source-review.md`, SHA-256
`148cc0b20a0877789950d622839ba92381ae99ea91d47bb7f19bfde111063a4c`. Same-SHA
three-OS CI and authorized main integration have not run. Focused results do not
establish qualification. No schema migration, user DB,
installed Core, restart, paid provider or release operation was performed. Project
and global hybrid RAG search reported semantic not ready; keyword fallback returned
no matching records. No indexing/embedding action was taken.

## v0.11.0 synthetic schema upgrade

On macOS arm64 with SQLite 3.51.0, a two-Thread, one-node in-memory synthetic fixture applied migrations 33-35 in 3.017 ms (one run). Ledger, original records and new indexes were checked. This is not a public-binary upgrade, production-scale timing or Windows hardware validation; those remain separate gates.

## No stop/retry authority check (#256)

Local, synthetic DB and mock-proxy tests only (no real API): a non-owner Run stops an
unowned Run and the operation receipt records its Origin; a stranger and the owner
retry one recovery Turn concurrently (one wins, the other `invalid_state`, owner
unchanged); same operation ID replay returns the saved result; a real shell CLI from
an independent Run writes to and stops another Run's shell and Run. Results: see the
final report for the commit. Not verified: behavior on Windows/Linux outside CI.
## Confirmation staleness removed (#257)

Before the change (main 1ee2ac11): the state tests `changed_deletion_preserves_evidence_disables_y_and_rejects_late_preview`
and `stale_deletion_review_disables_destructive_action` passed, i.e. after a Changed event from any Thread the open deletion dialog
was `Phase::Stale` with Y disabled; `tests/frontend.rs` (edit_adapter...) passed while asserting that after a
`thread set` on another Thread the frontend refused the reviewed execute with "削除確認が古く" and the reviewed
`ConfirmedIndex` with "索引確認が古く". So in code and in these tests a delete or index confirmation could not be accepted
while another Thread changed. The real TUI was not driven by hand, so "unreachable in practice" is inferred, not observed.

After: those assertions are inverted. `tests/frontend.rs` executes the reviewed deletion after the change and
expects success; `tests/frontend_reactivity.rs` `unrelated_owner_changed_does_not_block_a_reviewed_deletion` deletes
through the real owner after an unrelated change, and `..._keeps_index_confirmation_and_preview_usable` gets
`ConfirmedIndex` from Y; `tests/ui_thread_deletion.rs` `owner_refusal_of_a_live_run_is_shown_after_another_thread_changed`
shows the owner's live-Run refusal on screen (the marker refusal `preview_stale` keeps its existing test and
`tests/delete_marker.rs`). Queue cancel: `queue_cancel_uses_only_the_displayed_ids_without_confirmation`,
`locale_does_not_expand_the_captured_cancellation_scope` (status line shows the outcome and /restore). Environment:
macOS, temporary data dirs, local mock only; no paid API. After the rebase onto 5e140d30 the unrelated test `foreign_thread_latest_message_limits_keep_source_available_and_read_while_writer_is_held` failed on main too (solo run on ac3bbc50) because its fixed 2026-10-31 receipt date aged out of the 7-day receipt window on 2026-11-07; the fixture now uses times relative to now. Windows and Linux: CI only (see status for run IDs).
## Never-ending background shell (#255)

Reproduced on macOS (Darwin 25.3, arm64) with a temporary data dir and a loopback mock provider; no
paid API, real data dir untouched. A Turn started `until false; do sleep 1; done` with `background:true`
and then answered. State after the Turn ended:

| Surface | Observed |
|---|---|
| Run | `live` (not completed), as the docs say; Turn completed |
| `run get` | `state: live`, `owned_execution_ids: [id]` (no elapsed) |
| `thread get` | `shells_count: 1`, current `run_id` |
| `status --thread` | `run` item `live` and `shell` item `running` with `execution_id`, `elapsed_ms` |
| `shell list` | the execution, command excerpt, `started_at`, `running` |
| `wait thread_settled` (timeout) | before: `timeout`, "targets continue", no mention of the shell; after: `owned_shells` with execution ID, Run, elapsed ms |
| Run stop | Run `stopping` then `stopped`; shell `stopped`, `group_cleanup_confirmed: true`; `owned_execution_ids` empty |
| Watch | phase Background (existing unit tests in `src/ui/watch.rs`); not exercised against this live fixture |
| TUI | owned-work panel row with command, state, elapsed (new paint test `answered_run_kept_live_by_one_shell_paints_the_shell_state_and_elapsed_time`, En and Ja) |

Verified on macOS only (local test runs): the integration test above, the paint test, the
`language-audit.py` CI invocation (no refresh of the classifications needed). Not verified: Linux and
Windows runs (the test uses a PowerShell loop on Windows; CI results are in the branch report), a real
terminal, a real provider, an owner restart with the shell live, Watch painted from this fixture. No
wall-clock bound is asserted; the wait timeout is only an input.
## Automatic indexing kinds (#254)

CI results are the Actions runs on the branch tip (listed in the hand-off report, not in this file).
Tests (temporary DBs, local mock embedding server, no paid API): `tests/index.rs`
`automatic_indexing_takes_user_summary_and_assistant_response_by_default`,
`configured_auto_kinds_choose_what_is_registered`,
`explicit_kinds_add_to_preview_and_backfill_exactly`,
`explicit_source_ids_are_never_filtered_by_kind`,
`invalid_kind_is_rejected_and_retry_takes_no_kind`, `kinds_need_a_thread_or_all_selection`,
`full_rebuild_that_would_drop_indexed_kinds_is_refused_and_previewed`,
`queued_authorization_of_a_now_excluded_kind_is_consumed_without_blocking_activation`,
`scope_status_names_kinds_that_are_not_indexed_automatically`,
`index_status_reports_auto_kinds`; `tests/config.rs`
`indexing_auto_kinds_default_to_user_summary_and_assistant_response_and_reject_unknown_kinds`;
`src/compaction.rs` `summaries_join_automatic_indexing_and_spills_only_when_configured`;
`src/frontend/management.rs` `preview_text_names_sources_of_other_kinds_only_when_present`.

Measurements, 2026-11-07, macOS Darwin 25.3 arm64, debug test build, the owner's
database at schema 31 while the owner was running, other builds running on the machine.
No owner was started on it and nothing was written to it or to its embedding data. Read with `mode=ro`.

Characters that would be embedded (canonical bodies from `search_bodies`, split at 2,000
characters; retained raw tool output (`tool_raw`) is not included and was not measured), nodes
from 2026-11-01 on that have no done embedding job:

| kind | bodies | characters | segments |
| --- | --- | --- | --- |
| user | 4,014 | 2,038,940 | 4,071 |
| summary | 800 | 3,077,094 | 2,170 |
| assistant_response: answer text (`answer:N`) | 5,099 | 1,029,056 | 5,105 |
| assistant_response: displayable reasoning (`reasoning:N`) | 0 | 0 | 0 |
| tool_result | 60,030 | 236,827,812 | 147,522 |
| event (all are Shellboy bookkeeping notices) | 11,786 | 4,308,608 | 11,889 |
| spill | 36,367 | 39,236,611 | 41,963 |

`assistant_response` yields an `answer:N` body per message item and a `reasoning:N` body per
reasoning item that has visible text or summary; encrypted and opaque reasoning is never embedded.
Both would be embedded, but this database holds no displayable reasoning text, so the 1,029,056
characters are all answer text. Whole-database `assistant_response` is 1,341,569 characters in
5,959 segments (answer text).

Default (user + summary + assistant_response): 6,145,090 characters, 11,346 segments. The automatic
set before this change (user, attachment-addition events, tool_result, assistant_response;
summaries and spills were never automatic) over the same nodes: 239,895,808 characters, 156,698
segments (`attachment_delivery` has 4 rows and none yielded an embeddable body in this measurement;
the 11,786 event nodes above are not automatic). That is about 1/39 of the characters and 1/14 of the
segments (the issue's estimate for user + summary alone was about 1/70; user + summary alone is
5,116,034 characters, 1/47). Whole database, all kinds, indexed or not: tool_result 66,026 nodes and
266,372,732 characters, spill 36,706 and 39,886,948, summary 843 and 3,863,867.

Keyword search speed (`rag::history::keyword`, the code behind `rag search --mode keyword`),
on a `.backup` copy of the same database (read through `mode=ro`; migration 0032 applied to the
copy only because the original is at schema 31 and the reader requires 32; the copy was
deleted afterwards): a term absent from the whole history visited all 199,354
nodes in 179.8 s (about 0.9 ms per node, about 100 calls of the 2,000-node limit,
roughly 0.9 to 1.3 s each in the first run). A frequent term returned 20 hits within 36
visited nodes in 142 ms (first, cold page), then 28 ms and 32 ms. One run each, copy
without concurrent writes, warm page cache; not repeated, so treat the figures as
indicative. Keyword search is independent of `auto_kinds`. (Measured before the default
gained assistant_response; the scan does not depend on it.)

The pagination loop in the Agent Guide was run against a mock `shellboy` that prints compact and
pretty-printed JSON pages (cursor passed, followed, stopped at `null`); it was not run against a
real owner.

Not verified: behavior of a real owner with the new default (not restarted), Windows/Linux outside CI,
any real embedding endpoint, the loop against real `rag search` output.

## Chat on events.wait (#243 stage C)

Measured on macOS (Darwin 25.3, arm64, release builds, temporary data dir, local Python mock
provider returning tool calls, no paid API, real data dir untouched). Before = main 9af5429d, after =
this branch; both with the same temporary client-side request counter. `ps` CPU of the chat and owner
processes over a 60 s window while a `sleep 70` tool ran (idle) and tool-line latency over 20 tools
(`sleep 0.37..1.45 s`; latency = chat line arrival minus the saved `started_at`/`ended_at` in the
`--json` line, so it excludes the time before the owner saved the fact):

| | before (poll) | after (events.wait, reads on every result incl. timeout) |
|---|---|---|
| chat requests in 60 s idle | 180 (60 `turn get`, 60 `shell list`, 60 `wait`) | 6 (2 each of `events wait`, `turn get`, `shell list`: one read set per 30 s window) |
| chat CPU in 60 s | 0.06 s | 0.00 s |
| owner CPU in 60 s | 0.71 s | 0.04 s |
| tool start line latency p50 / p95 / max | 617 / 831 / 1020 ms | 12 / 13 / 13 ms |
| tool finish line latency p50 / p95 / max | 617 / 818 / 837 ms | 29 / 30 / 31 ms |
| requests for the 20-tool session | 20 `turn get`, 20 `shell list`, 19 `wait` | 42 `events wait`, 42 `turn get`, 42 `shell list` |

The first "after" run (reads skipped on `timeout`) gave 2 requests, 0.01 s owner CPU, 8 ms and 16 ms
p50; it was replaced because chat now reads after `timeout` too, as the design says, so a missing hint
cannot hang it. The "after" column is the second run; "before" is the earlier run.

One run each, one machine; CPU has `ps` resolution of 10 ms; no bounds are asserted. The 20-tool
session shows the cost of hints: about two reads per tool (start and finish) instead of one per second.

Verified by tests (macOS local; CI for ubuntu/macOS/windows is recorded in the branch report):
idle follow sends one held `events.wait` and no `run get`/`turn get`/`shell list` while nothing
changes (behaviour counted at the owner, not a time bound); with every hint swallowed (answered
`timeout`), a finished Turn is still found by the read after each timeout; a synthetic `resync_required` makes chat
read again and finish with the tool line and end message; the existing chat suite (Ctrl+C,
timeout 5, run-end, recovery_wait, held message, no owner) passes on the new loop. Not verified: a
real owner restart during a follow (the resync is injected; the real `resync_required` after restart
is covered by stage B's own test), Windows or Linux timings (not measured), a real terminal, a real
provider, many concurrent chats, `--until reply` end to end.
## Live model text on events.wait (#243 E3 plan A)

Verified on macOS arm64 locally, with temporary databases and a loopback mock provider only; ubuntu/macOS/windows CI on
the tip is recorded in the branch report. `tests/events_text.rs`, through the real driver: order and offsets in Unicode scalar
values, reasoning flag, late joiner gets the retained tail, no text after the attempt ends with a hint and saved
output, a multibyte character split across network reads, a retry as a new `attempt_id` with offsets restarting
(checked against `model_attempt`), slow reader `gap` with exact offsets, filter, plain poll sees no text
and is not ended by it, change hints reach a text watcher mid-stream, and disconnect and shutdown ending a
pending text poll. `src/control/change_clock.rs` units: bound for any delta size, oversized delta cut
on a character boundary, newcomers refused past the attempt cap with incumbents keeping their previews, later entry with a gap, paged reply, largest reply fits a frame, a delta
wakes only `text_changed`, and 3000 lock-step deltas with an hour-long poll timeout, so only a wake-up can end a poll.

A stalled reader: a parked poll in-process and, on Unix, two real sockets that send a text poll holding about 48 KiB or more of
retained text and never read; the driver finishes 2 MiB of deltas. Whether those server writes were
really blocked was not observed; that depends on the OS socket buffer.

Parked `wait` observations (`waits.observations`), one parked `wait`, 200 deltas with a client looping `events.wait` with text:
reviewer's probe before the fix +200, after it +0 in `a_looping_text_client_does_not_reobserve_parked_waits`; with the fix removed that test failed: 108 extra observations in that run (fewer than 200 because wakes coalesce while an observation is in flight).
Shutdown wake: `shutdown_drains_while_text_polls_are_finishing` passes on arm64, but a test cannot prove a memory ordering; that rests on the SeqCst
reasoning in `RequestGuard`. Stop and interrupt freeing an entry with the provider stream still open:
`the_entry_is_freed_when_the_attempt_is_stopped_or_interrupted`.

Test-hang record: an earlier version of the stalled-reader test ran for 2h14m until killed. Cause, measured:
retained text stopped at 61440 bytes (15 pieces, `gap:true`, first offset 4096), and the test's unbounded loop waited for
65536, which the budget cannot hold since each delta is also charged 40 bytes. It was a test bug, not a lost
wake-up. All tests in `tests/events_text.rs` now run under a whole-test watchdog.

Measured facts on that machine, no bound asserted:

- Delta latency on a debug build, provider socket write to reply at a client looping one poll, 400 one-character deltas
  5 ms apart, two runs: in-process p50 516 and 534 us, p95 922 and 814 us, max 1.2 ms in both; local IPC (Unix socket, new
  connection per poll) p50 713 and 691 us, p95 1090 and 1235 us, max 2.0 and 11.2 ms. One poll per delta at this rate. No real
  provider, browser or bridge is involved. After the review fixes, one run: in-process p50 351 us, p95 662 us, max 1.4 ms; local IPC p50 635 us, p95 1525 us, max 8.5 ms. Command: `cargo test --test integration events_text::measure -- --ignored --nocapture`.
- Memory, requested heap bytes from a counting allocator (allocator overhead excluded), optimized build of
  `change_clock.rs` in a throwaway harness, not committed. The limit counts text bytes plus 40 bytes per delta, at most 1 MiB in total,
  and is not a memory bound. Live heap for one attempt after far more than the limit was written: 84055 (1-byte deltas), 93377 (8), 81817 (64),
  62617 (4 KiB). For 16 attempts: 1340696, 1489848, 1304888, 997688. This exceeds 1 MiB because deque capacity is not counted. After all attempts ended: 460 (one attempt) and 3176 (16),
  with no text held; the rest is map capacity. `record_text` averaged 74 to 191 ns uncontended.

Flaky landed tests, found while validating this change (macOS arm64, this machine, loaded by other agents):

- `chat_resync_required_rereads_and_follows_to_the_end`: 5 failures in 10 full-suite runs on main and 5 in 10 with E3, both built in
  clean target directories and alternated. Cause: a race in the test (see D-243-3). After the fix, on the fixes branch without E3: 0 failures in 8
  full-suite runs. That is 8 runs, not a proof; it was not repeated with E3.
- `stopping_run_is_announced`: 5 failures in 64 runs under 32 parallel copies before the fix, each with the Run saved `stopped` and the poll timing
  out at 30 s. After the fix, with `stopped_transition_has_its_own_hint`, same load, same branch: 0 failures in 128 runs of each. With the `changed` call in
  `retire_driver` removed, on this branch, the new test failed: 3 of 3 runs.

Both fixes shipped in v0.10.0.

Not fixed and not investigated, seen in full-suite runs under this load, tracked in #260. With the review fixes, in 8 more full-suite runs: no test failed, including the four below that had failed only with E3. That does not show they are gone; machine load was not controlled. The earlier list: on main only,
`response_retries::overflow_trim_keeps_every_user_input_of_the_active_turn`, `gc::history_gc_budget_measurement_with_concurrent_writes` (removed in #442); with E3 only,
`runtime::background_read_keeps_target_raw_separate_from_message_send_and_observer_output`,
`runtime::slow_database_batches_binary_shell_output_without_losing_natural_exit_tail`, two `turn_interrupt` tests (the three read show a shell ending `failed`
rather than `exited`); on both, `tui_recovery::multiple_calls_keep_source_order_numbers_commands_background_and_cancel_reasons`,
`runtime_features::headless_background_parent_stop_reaps_nested_owner_and_tool_without_reexecution`.

Not verified: Windows and Linux beyond CI passing these tests, Windows named-pipe latency, a blocked reply write on
Windows (the real-socket stalled reader is Unix only), real providers, many concurrent text polls, lock contention under them, smoothness in a browser.

## events.wait change hints (#243 stage B)

Verified (macOS local, synthetic temp databases and a loopback fake provider; ubuntu/macOS/windows
CI on the tip recorded in the PR report): clock order, merging, 64-change paging with `more`,
filter, resume, timeout 0, resync after another owner instance, malformed and forged cursors,
disconnect and owner shutdown ending a pending poll without receipts or `wait.pending` rows, and
one hint-completeness test per mutation family (create/set/fork/rewind/prune/delete, message
send/queued/held/cancel/reply, run and turn transitions, tool start and finish, background shell
exit, run stop and retry, recovery wait, adopted compaction, attachment add/remove, and a Turn
created from queued input while another Thread holds the provider rate gate). Not verified:
resync after the 4096-Thread floor end to end (unit test only), clock memory bytes, behaviour
with many concurrent long-polls, Windows named-pipe long-poll latency.
## Repeated rejected closed summary (#248, 2026-11-06)
## Repeated rejected closed summary (#248, 2026-11-07, r2)
## Repeated rejected summaries (#248, 2026-11-07, r3)

Real data (read-only `VACUUM INTO` copy, deleted after): Thread 38fcb3e3, one Turn,
301 automatic attempts 03:58-05:28 UTC (200 in the reported hour). Each attempt record
has `midturn: prefix_first`, error `invalid_state` "Summary still exceeds its limit after
reduction", `model_requests/reduce_requests: 0`, `summary_characters 2343 > limit 2000`,
`target_plan.remove_characters` about 4.28M of 5.24M input characters. Saved guard:
`marks:null`, `summary_frozen_current_turn:false`, `invalid_state:463`. Cause: unknown
coverage treats each new tool frontier as new, and the closed summary ran first and
returned its error before any active stage ran. 2a (inference from zero requests with
reduce rounds configured >= 1): every reduce round is served from the part cache, whose
over-limit output is deterministic; not changed (follow-up). 2b: active stages were never
reached (`prefix_first`). The three single-request cycles (34387187, eab639b4, ea5a1f3e)
are the designed pair: prefix summary adopted with verification `insufficient`, then the
active stage `met`.
Synthetic (oversized current Turn, unknown tool name so spills cannot shrink, 19 rounds):
empty summaries give 1 rejected closed, 1 rejected active and 2 summary requests; a
provider 400 on every summary gives at most 1 per stage; the blocked stage record says
`blocked_by_earlier_rejection`; an explicit `compact` afterwards still issues a summary
request (the block is proactive-only and Run-local). Disabling either block makes the
scripted tests hang at the watchdog (more summary requests than scripted), so they fail
without the change. `Blocks` has a unit test (cancelled never blocks, adoption unblocks,
new Turn resets). Not verified on real data after the fix; real-Turn cost cannot be replayed
from a copy without API calls. Out of scope: known-coverage repeats (7 closed / 13 active,
synthetic) and empty no-safe-reduction passes.

## Storage vacuum (#238)

Verified (macOS local plus ubuntu/macOS/windows CI, synthetic temp databases only): dry-run
figures equal the PRAGMA values and change nothing; the file shrinks by at least the
freelist bytes with `integrity_check` ok and rows intact; the inode is unchanged
(Unix); refusal while the owner lock is held; refusal on an injected small free-space
value with the database bytes unchanged; refusal while another connection holds a read
transaction on a WAL with pending frames; the CLI path on a real schema. Not verified:
a kill or power loss in the middle of VACUUM (relied on SQLite atomicity), a real
disk-full during VACUUM (only the pre-check with an injected value), a reader appearing
during VACUUM (the post-VACUUM incomplete-checkpoint error is not exercised), a
different-device `tmp` directory, Windows file-identity behaviour beyond CI passing the
unit tests, and a multi-GiB database.

## Compaction marker and post-compaction input (#230)

Verified (macOS, synthetic databases and render tests only): read-time link of the
first later request's reported input to an adopted summary (earlier requests
ignored, unreported stays null, no later request gives null); En/Ja, wide and
narrow, auto and manual, adopted, skipped, failed and unknown marker text; the
collapsed row expands to the summary body; a page with no summary or automatic
attempt performs no compaction read. Not verified: a real terminal, a live
provider, live refresh of a marker when a compaction is adopted while the
conversation is open (it appears on the next history read).

## Summary part size and reduce rounds (#231)

macOS ARM64 through `rust-slot`, disposable DBs and the loopback provider proxy. Config tests
cover default, `[compaction]`, connection and Thread precedence and rejection at both range
ends for both values at the `[compaction]` and connection levels. Store tests cover `thread set`
precedence, clearing each value separately, rejection of out-of-range / negative / fractional /
text values, child inheritance and `thread get` effective values. A unit test shows part keys
follow the covered nodes (another size never reuses or overwrites a part with different
sources; identical sources keep their key). Preview tests show the dry-run segment count, the
echoed values and the cached/uncached counts follow each level and the per-call override. A
readback test and an owner test show `compact list` records `segment_chars` / `reduce_rounds`
with `summary_limit` for manual and automatic results. The release-upgrade checker tests cover
schema 30 to 31. Not verified: Windows/Linux local runs (CI is recorded with the final SHA), a
live provider, and any claim that a particular size is cheaper (only the method is documented).

For CORE301 GC strict FINISH, the registered `compact_list_records_the_summary_parameters_in_effect`
reader checks that the six persisted summary metrics reach `compact list` (`source_characters`,
`summary_characters`, `summary_limit`, `model_requests`, `summary_usage`, `spilled_groups`) and
that retired `segment_chars` / `reduce_rounds` remain absent. The threshold integration reader
separately checks the 20,000-character summary limit. These are same-source acceptance assertions,
not values inferred from old receipt batches.

## Per-Thread auto-compaction threshold (#229)

macOS ARM64 through `rust-slot`, disposable DBs and the loopback provider proxy. Store tests
cover set, override, `0` disable, `''` clear, child inheritance, connection change keeping the
value, rejection of `-1`/`1.5`/text/overflow, and `thread get` returning both the Thread value
and the effective value. Two owner tests cover the driver: a Thread `0` over a connection
threshold of 100 never summarizes until cleared, and a value set while a request is in flight
leaves that request alone and applies at the next boundary check. The release-upgrade checker
tests cover schema 29 to 30 (public v0.8.2 stays schema 28). Not verified: Windows/Linux local
runs (CI is recorded with the final SHA) and any live provider.

## Automatic attempt record after post-commit failure (#226)

macOS ARM64 through `rust-slot`, disposable DBs and loopback providers; no live
provider, no real disk-full or I/O failure. `cargo test --lib record_` passes the
nine fault classes times four boundaries, the two uncalibrated-site tests and the
Thread-deletion test (details in the design's implementation notes). They verify:
stage facts equal adopted replacements; the record is final or `unknown`; a
persistent failure leaves `unknown` with the exact stages and a provisional
target, retained witness, and nothing reconciled after restart; rejections at the
real exception, guard and final write sites; a rejected stage fact rolls its
stage back; `compact list` shows `unknown`; a later automatic attempt starts and
verifies the earlier target. Per-stage extra write cost, measured on a synthetic
fixture only: 210-249 us per stage in a debug build (three runs each; see design).
Not verified: real-provider behavior, OS-level storage failure, Windows/Linux
local runs (CI results are recorded with the final SHA), and the cost on a large
production DB.

## Partial-spill summary cancellation (#215 review follow-up)

Added loopback-owner regressions for closed spill then cancelled summary and
active spill then cancelled summary. Each stops only after a summary HTTP request
proves the prior spill is selected, retaining the response until the cancellation
record is durable. Assertions cover adopted outcome, summary rejection/cancellation,
exact spill counts/source IDs against replacement provenance, unchanged selected
spills, no adopted summary, durable guard/pending target, cleared in-flight witness
and no request continuation before explicit resume. After resuming, a fresh
100-token report verifies the saved 160-token target and consumes its pending key.
The original HTTP cancellation stays `io_failed`, not a later stopping-snapshot
error. No sleeps or deadlines were added or enlarged.
On macOS through `rust-slot`, `cargo test --locked --test integration
spill_then_cancelled_summary -- --nocapture` passes both regressions (2.26 s),
`cargo check --locked --tests` passes, and the broader `proactive_` integration
filter passes all 16 cases (3.16 s). Formatting, integration layout (105 suites
registered once), language classification, record retention and diff checks pass.
`cargo clippy --locked --all-targets -- -D warnings` also passes (43.40 s).
Final same-tip default/three-OS CI results are reported with the follow-up SHA
on #215. These fixtures do not validate live provider behavior or the separately reported storage and
remeasurement failure paths.
## History GC budget resumption (#225; in progress)

On macOS via `rust-slot`, the focused GC/index suite passed 31 tests with one
ignored. With continuous foreground root-revision writes and test-only queued
foreground noops, the four-thread synthetic pass completed in 2,747 steps,
with 5 budget deferrals, 40,001 scanned, 348 writes, and 9,534 ms elapsed.
With the shortened sweep horizon, a 5,000-reverse-reference candidate remained
intact and the pass completed in 13 steps with 8 deferrals and 24 writes in
154 ms (fixture and root/mark setup excluded). These synthetic measurements are
not production-data performance bounds.

A synthetic cursor-update interruption verifies rollback and candidate
retention; a forced provenance interruption, with a seeded prior retained count,
verifies the full-retention fallback counts each node once and stores up to eight
unique IDs. Windows all-OS CI run
41958481149 failed the latter fixture: it retained one payload rather than 501.
The fixture had not guaranteed foreground demand during its costly SQL; the
failure is consistent with the documented quiet-worker behavior, but the queue
timing was not observed directly. Test-only triggers now enqueue foreground
noops before costly SQL, and the reverse-check fixture uses an authorizer and
statement-cache flush to establish demand before SELECT. In v3 Windows CI run
41963033042, that candidate was retained after 8 deferrals and the cursor kept
advancing, but the 60-second watchdog expired after 2,559 steps and 4,919 writes
while scanning the 5,000 synthetic consumers. The fixture now inserts those
consumers after the fixed sweep horizon: the current reverse check still sees all
5,000, but the pass need not sweep them. The separate 10,000-node fixture measures
full-pass liveness. Production budget behavior is unchanged. Earlier default CI
passed; final-SHA default and all-OS CI remain pending.

The in-memory GC restart observation and bilingual F1 screen unit tests pass.
Current-root and pin changes are covered by focused GC tests.

Review follow-up (macOS, `rust-slot`, rebased on v0.8.2 main): a single
over-budget receipt cleanup and TEMP mark cleanup are now counted on the step
result and the F1 snapshot, not only in the finished job's `error_json`; a new
receipt fixture and the mark fixture assert both, and the restored cursor
decoding unit test covers every stage. Integration tests matching `gc` passed 53
with 2 ignored; `--lib gc` passed 28 with 2 ignored; fmt and all-target strict
Clippy passed. Batch regrowth follow-up (macOS, `rust-slot`): the sustained-writes
measurement went from 2,747 steps, 5 deferrals, 9.2 s (no regrowth, two runs)
to 5,244 steps, 2,503 deferrals, 18.9 s with plain doubling after every commit
(alternation under constant demand), and to 2,772 steps, 30 deferrals,
10.9-11.0 s with the adopted growth backoff (two runs each; unoptimized test
build, not isolated benchmarks). A transient-pressure fixture now returns roots
batches 16, 32, 64, 128 and completes; without regrowth it stayed at 16. A unit
test covers halving, regrowth, backoff and stage reset. Final-SHA default and
all-OS CI results are reported on #225. These tests do not
reproduce or explain the unavailable original Windows workload.

## Startup timing CLI (#212; SemVer review follow-up in progress)

Synthetic logs cover multiple launches, migration versions, app-version increase, rotation, missing stages, and malformed lines; the CLI subprocess verifies no owner is started, no database is created, and unrelated log fields are not emitted. The initial implementation and CI evidence are superseded for final acceptance by the follow-up below. W8 review identified that comparing only numeric core components missed `0.7.2-rc.1` -> `0.7.2`. The correction parses SemVer and compares precedence, including prerelease ordering; invalid app-version strings are omitted, and build metadata does not affect precedence. A synthetic regression input covers RC -> final (`true`), final -> RC (`false`), and `0.7.2+ci.1` -> `0.7.2+ci.2` (`false`). macOS via `rust-slot`: `cargo test --lib startup::tests --no-fail-fast` passed (15 passed, 0 failed). The first attempt exposed `Version::Ord` including build metadata; the correction uses `Version::cmp_precedence`. `cargo fmt --all -- --check`, the standalone CLI integration test (1 passed), `cargo clippy --locked --all-targets -- -D warnings`, integration layout (104 suites), `cargo check --locked --tests`, and `git diff --check` passed on the rebased branch. Default CI `41756884318` and all-OS CI `41758068617` both succeeded on source-code tip `3b3c2e3d2fbc5bc2a40244abda4ae086ae7ed643`. A documentation-only follow-up records those results; CI for its final tip is being run separately.

## End-message rename (#194 step 1)

Branch `issue-194/step1-end-message`, code at `de9b618f` (tip `bc7175af` adds
only design text). macOS through `rust-slot`: `cargo fmt --check`, clippy
`-D warnings`, script tests and the integration layout check passed; the lib
suite passed except two shell timing tests that passed on rerun; focused
integration groups (recovery_paths, exec_client, thread_observation,
work_status, history, docs_cli, docs_proxy, operation_contract, control_db,
message_recovery, thread_browser, ui_thread_deletion, frontend) passed 201.
Shell-spawning runtime/shell integration tests failed nondeterministically on
this Mac, and the same subset also failed on unmodified `origin/main`
`9e822267`, so they are not evidence either way here. CI run 41586592079
(`all_oses=true`) passed on ubuntu, macOS and Windows at `bc7175af`.
## Request input byte accounting (#186, synthetic only)

macOS, Rust via `rust-slot`: `cargo check --all-targets`, `cargo fmt`, `cargo
clippy --all-targets -D warnings`, test layout and the Python suite (186) passed.
Focused tests passed: 10 `wire_bytes` tests (all three dialects with/without
cache hints and `context_role = "user"`, body byte-identity, exact sum, merges,
moved system content, attachments, drops), the usage reader test, the replay
category test and a loopback test where the saved total equals the received
Content-Length. Related lib filters (model, usage_totals, replay, driver,
request_inspect, attachment: 130 passed) and integration filters (116 passed)
passed; one shell drain timing test failed once under parallel load and passed
three times alone. No provider call; no user data. Three-OS CI pending.

## Asynchronous receipt pressure (#172, in progress)

The previous temporary-refusal implementation was rejected in review. Its
partial-cleanup tests and foreground progress-hook measurements do not validate
this revision. On macOS against the pre-landing #171 branch, `cargo check
--tests` and formatting passed through `rust-slot`; receipt unit tests passed
10 (one ignored), waiting and fingerprint-cache tests passed 8, run-action
tests passed 5, AGENTS/reference tests passed 6, and the existing accepting
footer test passed 1. These cover waiting outside the writer, later-window
admission, stable-pass refusal, validation-byte continuation, concurrent updates,
requester fairness and canonical fingerprint reuse. Five focused capacity,
replay and stop integration tests passed, as did two first-send/draft tests and
one attachment-plan test. The Python suite passed 170 and the corrected
test-layout/watchdog check passed. After rebasing onto #171 landing
`c090fa799` with migration 23, macOS Rust 1.99.1 through `rust-slot` passed
`cargo check --tests`, 8 waiting/fingerprint tests, 10 receipt tests (one
ignored), 2 execute-kind tests, the schema 22-to-23 migration test, 6 event
retention tests, the accepting-footer test, 49 live-work tests, and 2 focused
capacity/stop integration tests. The Python suite passed 174 tests; the VM
helper's 2 tests passed again after adding all six index paths. Test layout,
watchdog and language classification passed. Three-OS CI is pending. SQLite JSON work, exact usage accounting and elapsed time
have no wall-clock bound. No user database was opened for synthetic preparation.

## Activity index write cost after #171 landing (2026-11-03, synthetic)

Reproduced the earlier fixture against the landed schema 22 at
`c090fa799f1c5d873a36ea07994c936244377437`, using
`scripts/dev/measure-activity-index-vm.sh --base c090fa799f1c5d873a36ea07994c936244377437`.
The `after` case adds the six migration 23 indexes. SQLite CLI 3.51.0 on macOS
uses disposable in-memory databases, foreign keys, identical seeds of 1,000
completed Turns, 1,000 model attempts, 1,000 tool groups and 1,000 exited shell
executions, and the schema 22 quota triggers. No user database is opened.

| Synthetic SQL statement | Before VM steps | After VM steps | Delta |
| --- | ---: | ---: | ---: |
| Insert preparing Turn | 133 | 148 | +15 |
| Update Turn to running | 105 | 116 | +11 |
| Insert model attempt | 170 | 176 | +6 |
| Update model attempt to inflight | 68 | 68 | 0 |
| Insert tool group | 39 | 46 | +7 |
| Update tool group to completed | 23 | 35 | +12 |
| Insert starting shell execution | 585 | 617 | +32 |
| Update shell as spawned/running | 146 | 208 | +62 |
| Update shell as exited | 167 | 234 | +67 |

These are per-statement VM counts including triggers, not end-to-end latency,
disk cost, total transaction cost, a bound, or measurements on bundled SQLite.
The helper's synthetic fixture and CLI may behave differently from application
workloads and other SQLite builds.
## DB worker activity statusbar (#190)

Acceptance: snapshots are readable without the DB writer queue and clear on job
completion; a job is hidden through exactly one second and then shows a localized
operation and elapsed time at the right edge; no-progress state takes priority
and clears with its existing worker state; normal status is unchanged; the footer
row count remains fixed; active/no-progress logs contain fixed fields only; and
help renders the behavior in English and Japanese.

Local validation on the macOS development host via `rust-slot`: formatting,
`cargo check --tests`, and focused tests for threshold/localization, right-edge
fixed-row layout, active snapshots/log privacy, no-progress clearing, slow-job
limits, and bilingual help passed. The handoff gate is green three-OS CI on the
exact pushed tip, with its commit and run URL recorded on #190. Physical-terminal
behavior remains unverified.

## DB writer occupancy (#171, 2026-11-03)

macOS (development Mac), rust-slot, debug builds, temporary databases only; the
user's database was not opened. Structural tests (`storage::lane_budget_tests`):
a foreground job admitted while a synthetic endless background unit runs makes
that unit stop at exactly budget+1 progress ticks (131,072 + 1,024 counted
steps) and return `Deferred`; a transactional write and an autocommit write
attempted after the interrupt (error swallowed) are both absent; without
foreground demand an over-budget unit completes; lanes alternate
(b1, f1, b2, f2, b3) and shutdown drains both; two consecutive deferrals of one
kind produce `db_job_no_progress` once and the no-progress state, which a later
completion clears; diagnostics carry only fixed fields. Per-kind enforcement
(`maintenance::step_tests`, numbers in the storage design) passed with
`BACKGROUND_STEP_BUDGET = 2^17`. Producer signal tests: Thread deletion
(integration `control_db`), shell completion, clipboard save and pin release
(lib). Targeted Run-end retention (`gc::event_retention` tests) deletes only the
ended Run's pending deliveries and eligible shell events, leaves another
ended Run and a live Run untouched, and uses SEARCH plans on
`event_run_shell_ended` and `delivery_pending`; the bounded ended-Run queue
falls back to the backlog sweep on overflow. The backlog sweep now ends once
each scan has wrapped (the earlier both-at-once condition never ended when
the tables needed different numbers of batches). Schema22 counters equal the former indexed sums after mutation and
rollback (`gc::usage` tests); release-upgrade script tests cover 21->22 and an
off-by-one raw counter. Local full runs share a build directory with other
worktrees; unrelated failures traced to that sharing (a stale RAG `--cursor`
binary, a missing `shellboy` binary) passed after a rebuild. Branch CI on three
OSes is the acceptance gate; Windows and Linux are not verified locally.
## Signed reasoning and history edits (#182, 2026-11-03)

Native macOS through rust-slot, synthetic fixtures and loopback mocks only; no
real provider request. After rebasing onto main with #180 (progress gate):
`cargo test --lib -- compaction control history` 493 passed, 0 failed;
`cargo test --test integration -- response_retries proactive compact overflow`
all passed after the reshaped tests below (an earlier run also saw the
environment-dependent `shell_output::completion_tests::actual_signal...` fail,
which fails the same way on the unchanged base 9e822267). New or reshaped tests: `active_turn_plan_covers_every_tool_round_and_retains_user_inputs`,
`unsummarized_prefix_ignores_a_prefix_made_only_of_summaries`,
`active_turn_summary_keeps_prefix_byte_identical_and_no_signed_tail` (replay
items through the request are identical and the encoded Anthropic request has
no thinking/tool_use/tool_result after the edit point),
`edits_keep_reasoning_before_the_edit_point_and_drop_it_after` (positional
rule, appends, tail edit, fork, prefix from 0). Integration (`--test
integration`): `proactive_summarizes_earlier_turns_first_then_the_active_turn`
(order and request shapes), `thinking_binding_rejection_is_resent_once_without_reasoning_and_recorded`,
`a_long_turn_defers_the_large_input_trim_while_its_tool_loop_is_open`, the
partial-spill fixtures moved to a closed-loop boundary, and the overflow and
#180 tests reshaped to the open-loop fallback all passed; `cargo fmt
--check` and `cargo clippy --locked --all-targets -D warnings` passed.
GitHub Actions run 41592555032 (`all_oses=true`) on 926e7b0a passed on
ubuntu-latest, macos-latest and windows-latest (fmt, clippy, full tests). Two
earlier runs failed and were fixed: 41589963535 (a raw timeout in a test, layout
gate) and 41591402774 (`automatic_summary_limit_failure_enters_recovery_without_adoption_or_resend`
needed an older tool round for the open-loop fallback). Claude behaviour is not
live-validated.

Follow-ups: Thread deletion removes `reasoning.keep.<thread>` (710dcceb;
extended deletion test). User decision B (simplified): `active_turn_summary_keeps_instructions_section_and_message_ids`
checks the path `[request][S]`, notice -> model summary -> ④, no code quotes,
the "User instructions to keep" prompt, the interleaved summarizer input and
the on-demand message IDs; `nested_summary_and_spills_preserve_current_turn_boundary`
checks the same lookup for ordinary and nested summaries;
`active_turn_summary_leaves_original_nodes_edges_and_order_intact` checks that
original nodes and edges are unchanged and only request -> summary is added. CI for these follow-ups is recorded on #182.

## Recovery trim keeps active-Turn inputs (#185, 2026-11-03)

Commits 112764cf + 0049e9bf (format) on `issue-185/keep-turn-inputs`, stacked on
#181. New pure planner test `turn_input_tests::recovery_trim_retains_request_and_midturn_messages`
and end-to-end `response_retries::overflow_trim_keeps_every_user_input_of_the_active_turn`.
The end-to-end test runs a real Driver Turn with three tool rounds, each with
about 20K characters of output, and delivers three leader messages into the
same Turn. An explicit context-overflow response then triggers the automatic
maximum omission. The test asserts that the next request still contains the
request and all three messages in order around the omission notice, that the
earliest tool output was omitted, and that there were 3 shell executions and
1 trim marker. GitHub Actions run 41542350310 (`all_oses=true`) passed on
ubuntu, macOS and Windows. The first run, 41541837127, failed only `cargo fmt
--check`, which was fixed in 0049e9bf. The local rust-slot run did not execute
because the shared slot was held by another job; CI is the evidence. Synthetic
mocks only; the private W2 conversation was not replayed.

## Active-Turn middle summary implementation (#181, 2026-11-03)

Commit d8a45ca9. Native macOS through rust-slot with a forced rebuild (the
shared target dir otherwise reused another worktree's binary): `cargo test
--lib -- compaction::` 109 passed, including the new policy table, adoption
with epoch drop/replay/fork/no re-fire, and rejected-candidate tests;
`cargo test --test integration -- proactive` 8 passed, including the new
end-to-end Driver test (summary request covers only the old groups, next
request has no pre-adoption reasoning, request -> summary -> retained group
order, a post-adoption reasoning item is replayed, epoch 1, 4 shell executions
for 4 calls). Local `cargo fmt --all -- --check` and `cargo clippy --locked
--all-targets -- -D warnings` passed; the full local all-targets suite was not
run (covered by CI below). GitHub Actions run 41535174896 (`all_oses=true`): check on
ubuntu-latest, macos-latest and windows-latest succeeded (fmt check, clippy
`-D warnings`, full tests). Mocks only; the real-provider evidence is the
separate GPT-route record below. Claude remains unvalidated.

## Mid-Turn B request shape on the GPT subscription route (#181, 2026-11-03)

Paid provider check, approved by the user, limited to the `litellm` connection
(ChatGPT backend through LiteLLM), model `gpt-5.6-luna`, native macOS, debug
build of branch `issue-181/midturn-design` (no code change from 777c100d). A
temp data dir with only the connection's base URL copied was deleted afterwards.
B is not implemented. The exact wire body exported by `thread request --attempt
--body` was edited by a harness into the B shape: covered groups replaced by one
developer summary item from a real `compact --summary` request, and all
reasoning items removed. Two runs. The B-shaped requests returned HTTP 200
`completed`, and the model continued to the correct answer, including when the
retained response's reasoning item was dropped. The baselines also succeeded.
19 requests (15 conversation, 4 summary): 131,227 input / 22,528 cached /
4,102 output tokens, $0.013 at the given luna prices. Not measured: cache
behaviour (the harness omitted Shellboy's routing headers), other
models/endpoints, long Turns. Not validated: Claude (by instruction), Chat
Completions, Shellboy's own B adoption code. Details:
[midturn-compaction](../design/midturn-compaction-history.md#9-real-provider-validation-2026-11-03-approved-gpt-subscription-only).
## F8 action list scrollbar (#176)

Synthetic Ratatui TestBackend coverage checks small and large viewports, the
first and final action, selection and heading styles, the scrollbar endpoints,
nonselectable headings and a filtered list that fits. Native local results and
three-OS CI are reported separately in the handoff. Physical terminals and IME
behavior are not established by these tests.

## Index-source GC scan (#164, 2026-11-02)

macOS, rust-slot: unit test `gc::tests::index_source_scan_seeks_deleted_nodes_and_owned_rows`
asserts the result (job- and chunk-owning deleted nodes plus a payload-less node)
and EXPLAIN QUERY PLAN `SCAN n USING INDEX nodes_index_gc` with `jobs_source` /
`chunks_source` seeks, no other SCAN and no temp B-tree. Synthetic measurement
(ignored test `index_source_scan_measure`, removed in #442; debug build, in-memory DB, 58,902 live
~1 KB nodes, 5,098 deleted nodes, 130,000 jobs, 44,000 chunks, zero result rows;
single run each, recorded facts not bounds): before 60.66 s (`SCAN embedding_job`
per candidate), `jobs_source` only 20.5 ms (full node scan), both indexes 5.5 ms.
The user's DB was not opened; the 2m33s figure came from a copy measured earlier.
Schema upgrade/fresh-equality tests are listed in the commit's check run.
## Dead delivery retention (#170)

On native macOS, `cargo check --tests`, five `gc::event_retention` unit tests,
the schema-validation test, five `storage_hot_queries` tests, public schema
convergence, and the History GC integration test passed against synthetic data.
The integration test initially saw stale shared-target output; it passed after
`touch src/lib.rs` and rebuild in rust-slot. The actual correlated eligibility
query must use indexed range searches for both node and delivery references;
its plan is checked in the GC unit tests. Three-OS CI is pending. No
production database mutation or real conversation data was used.

The later restack onto 72f163d5 retains schema20's index-source GC migration
and moves event retention to schema21. Synthetic 20-to-21 coverage checks both
index sets and ledger names; Python unittest discovery passed 169 tests on macOS.
The rebased branch's fresh Rust checks and CI are reported separately; the
previously passing CI did not test this schema21 tip. Real-database capacity
savings, throughput and long-term behavior remain unmeasured.

## Bounded index wake-delay read (#164, 2026-11-02)

macOS, rust-slot: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`
and `cargo test --lib index::` (50 passed, 2 ignored) passed. New unit tests cover
a paused profile with family None/Some returning 30 s without touching queue
tables, earliest selection across active/candidate/paused/other-splitter spaces
and bootstrap rows with auto_history true/false, the 256-row bound fallback
(last examined time clamped to 1..30 s), and byte-exact bootstrap key ranges with
`_`, `%` and mixed case (the old LIKE also matched other profiles).

Synthetic measurement (ignored test `next_delay_synthetic_measurement`, release,
in-memory DB, 84,948 pending ineligible jobs, 84,948 ~1.8 KB `index.input.*`
rows; single run each, recorded facts not bounds): before 19.5 ms (auto_history
true), 28.3 ms (false), 28.2 ms (paused profile); after 0.19 ms, 0.11 ms and
0.004 ms. EXPLAIN QUERY PLAN on the user's database (read-only, plans only): old
job MIN walks all of jobs_ready unconstrained and the LIKE read is `SCAN
app_meta`; new reads use `jobs_ready (space_id=? AND state=? AND
next_attempt_at>?)` and `sqlite_autoindex_app_meta_1 (key>? AND key<?)`. The
fix was not run against the real owner or its disk-resident database.
## DB job timing (#164)

Native macOS synthetic tests exercise a blocked DB job, queued work, distinct
call-site names, fast-job silence, privacy and the worker's event limit. The
post-change `cargo check --tests`, `cargo test --lib slow_job_tests` (2 tests),
and `cargo test --lib db_job_slow_tests` (1 test) passed via rust-slot on macOS.
Three-OS branch CI is pending; this does not establish latency or log
completeness under a production workload.
## Automatic compaction activity (#165, in progress)

Before the change, a disposable macOS PTY with a loopback mock reported input
203,000 against the default 200,000 threshold and gated the actual summary HTTP
request. After the third Turn's activity update, the footer showed `Preparing`
and the existing context bar, not an automatic-compaction label. This is a
synthetic provider/PTY observation, not a physical-terminal or live-provider
claim. On the candidate, the same loopback fixture held summary requests and
observed the auto-compaction label with the exact trigger values in English and
Japanese, followed by its disappearance on completion. A synthetic HTTP 400
rejection and Ctrl+C during a gated request also cleared the label and recorded
one bounded start/finish event pair with matching Thread/Run/Turn IDs. Focused
macOS check, Clippy, timing/recovery unit tests, activity witness/PTY tests and
seven proactive tests passed; Python tooling 168 and test layout also passed.
Physical terminal, real provider, Windows-local and post-integration coverage
remain unverified. Fresh task-branch CI is pending.

After rebasing onto 99d10a78, the first shared-build attempt returned zero
matching tests and is not validation; it was stopped. On macOS 26.3.1 arm64,
Rust 1.99.1, source tip 4c821816, a fresh source and integration-harness build
passed `cargo check --tests`, the automatic-compaction separator unit test (1),
and the bounded run/turn witness integration test (1). The runner rejected
zero-test results. A binary copied from the same locked build passed isolated,
literal-loopback synthetic PTY scenarios for English success, Japanese success,
summary rejection, and cancellation. Python PTY helper tests (9) and integration
layout (102 suites) passed. Local synthetic logs are retained in the task
worktree; no physical terminal or live provider was exercised.

## Proactive retry gate (#153, 2026-11-02)

Review follow-up includes a read-only inspection of the user's W3 compaction and
usage records (no private text, mutations or provider request). At 18:35 UTC,
44 spill replacements committed despite the summary's `invalid_state`; the
result recorded `rejected` and omitted the spill counts. Trigger input was
202,622 tokens; the next completed request reported 151,601 (51,021 fewer),
though intervening changes prevent assigning the full difference to spill.
The rejected summary's `summary_usage`: 1 map / 0 reduce, input 2,895,
cached 0, cache-creation unknown, output 1,051. This is provider-reported usage,
not a cost in currency. The rejected source was 1,741 characters and its
candidate summary 1,840 characters (not a reduction). By the trigger, that
Turn had 193 completed conversation requests with reported output sum 74,417,
of which reasoning tokens were 30,759. These are generated-token totals, not
measurements of replayed or retained tokens: output includes other item types,
and reasoning replay is encoded/provider-dependent. They illustrate potential
growth, not an exact remaining footprint. The synthetic acceptance below
additionally tests that partial adoption retains failure usage and that the next
actual request shrinks.

Review regression on native macOS: rust-slot execution
`af851bd4-f1b9-4dbd-aaef-938e084937c2` passes all six proactive integration
tests. In the partial-adoption case the summary source is below 3,000 characters
and two safe current-Turn tool outputs are spilled; the next ordinary request's
input JSON decreases from 39,706 to 7,123 bytes. The fixture uses the existing
`summary_max_chars=4000` setting to make the candidate longer than its source
without issuing a reduce request. The rejected summary reports one mock map
request, input 321 and output 123 tokens; partial adoption retains that usage
and the growth gate. A separate HTTP 400 rejection makes one mock summary request
with input and output unknown, not zero; repeated 400s also do not report usage.
Earlier fixture runs exposed tool output clipping, mistook
a reduce request for a conversation request, and produced an accepted summary;
these were corrected before the passing result. The earlier post-rebase
`cargo check --tests` passed. CI and focused unit results are reported separately.

Test scope: synthetic temporary data-dir and loopback Responses mock; no user data,
real provider, installed binary or paid API. Every new mock loop is capped at
nine shell tool calls and four summary requests. Acceptance covers same-Run
rejected -> adopted at input 150 -> 160 with threshold100, repeated rejection
counts at 150/160/170/180, and no retry at unchanged/decreasing/unknown/159 usage.
Unit coverage checks rounding, u64 overflow and the ordinary summary boundary
before/after spilling a large current-Turn tool group. Existing threshold
and opt-out behavior remain covered by focused tests. Post-adoption stale usage
is an existing guard and is not independently exercised by these new tests.

On macOS, rust-slot `cargo check --tests`, the retry arithmetic unit test and
`cargo test --test integration runtime_features::proactive_` passed (five tests,
execution a859273f-e050-45ac-a0ea-8eb1e7d9cdc1). The strengthened integration tests also passed on macOS in execution
8f733d3b-adc2-418c-b674-8dccfae9f327; its policy test filter matched zero
tests because the shared build directory reused another worktree's binary.
After a forced rebuild in rust-slot, execution 3a8af7fd-d438-429b-8dc9-9e8ca30b5c63
passed `cargo check --tests`, both focused unit tests (one each), and all five
proactive integration tests after rebase on the earlier branch revision. The
review follow-up's tests and CI are reported separately. The W3 record is a
read-only observation, not an execution of the fix with the real provider or
reconstruction of private conversation content. Native Windows remains the
integrator's three-OS CI responsibility.

## v0.5.0 preparation boundary

Preparation base is main `cdcb70da`, including #101, before #117 main integration.
Package/lock version, release-note draft and guide version/description wording
are changed; conversation schema remains17, RAG3 and local protocol2.
The Agent Guide's obsolete optional-generation/normalization wording is corrected
to the adopted model-HTTP requirement and existing verbatim replay behavior.
No runtime implementation or migration is added by this preparation.

Build-free checks on the preparation tree pass: integration layout95/watchdog,
Python document-role1 and candidate-installer unit2 (3 tests total), `git diff
--check`, and TOML parsing confirming package/lock both identify shellboy0.5.0.
Execution315e7d61 exits0 with group cleanup confirmed. Installer unit tests use
synthetic fixtures; they do not establish a real candidate installation pass.

Final-source Rust checks and three-OS CI remain pending. Release-artifact builds,
installers and public v0.5.0 download checks have not run. The private macOS
build and synthetic upgrades are qualified separately below. No paid provider,
user-data or installed-binary change is part of this validation.
The upgrade helper now accepts public0.4.0, schema17 and `--start-schema 16`.
The authoritative v0.4.0 tag `dae2ba1f` contains migrations1-14; schema16 is a
separately labeled synthetic fixture prepared with existing derived SQL15/16,
not an unmodified published0.4.0 store. Nine Python SQL/WAL unit tests pass:
public14 -> 17, staged16 -> 17, staging preservation, rejection of rewritten
originals, changed lineage/ledger prefix or a wrong parent index, checkpointed
no-sidecar reads and preserving committed WAL. SQL tests alone do not qualify
the startup runner. The private PTY results below do; final release-byte checks
remain separate in the [candidate plan](../development/publication.md#candidate-validation-plan-not-results).

### Private macOS synthetic upgrade qualification

On native macOS ARM64, explicit slot07027a07 built source
`0c9535fead401e5d4ff2670b0b927870aa3dcfd8` / base`cdcb70da` using
`cargo build --locked --bin shellboy -vv`, JOBS2, clean/SHA/base guards and
own-path compilation evidence. Only own entry-file mtimes changed. Build exited0,
cleanup confirmed; the executable was copied immediately within the slot to
`.local-bin/shellboy-v050`, reporting `shellboy 0.5.0`, SHA-256
`3bb68ed0da956bfcb8457a4247cfe19a09975e1014d8648be28a9d8fe2601291`.
The shared Rust slot was then released. This is a private debug build, not a
release archive, tag, installation or exact final-main qualification.

Public v0.4.0 archive SHA-256
`5e37608162d526825d15af945e418a54cd7b09e4c6234c9c3f209c6f181dcb34`
was checked against a freshly downloaded public SHA256SUMS before extraction;
its macOS binary reports0.4.0, SHA-256
`286f9d1701aae742ea02f82afa5cdd99b36a5c44000ea49215b0f6972b49b19f`.
Actual old-owner startup confirms schema14. Stopped SQLite backups preserve WAL;
only the separately labeled16 fixture applies production15/16 SQL before startup.

Final helper SHA-256
`944a984e404e5248e3a857d2a7b0f92f3c46bd7a82925dd4f08abc036e88d509`
passes both public14 -> 17 and synthetic16 -> 17 (executionb0ca54e8 exit0/cleanup).
Each run checks the exact ledger prefix/suffix, parent index, integrity/foreign
keys, original21 nodes,16 edges,19 path rows,3 output items,1 tool call/result,
1 output chunk and3 Thread lineage rows. There are no attachment rows in this
fixture; attachment preservation is not qualified. Original sender, held model
input, completed usage and RAG3/search remain available. New loopback mock exec
succeeds; normal owner exit is0, then original-row/ledger checks pass again on
the stopped store. Each run used5 mock Responses and12 mock embedding requests,
not paid providers. Private evidence is under
`/tmp/shellboy-v050-upgrade.05J3be/closed14` and `closed16`.

Failure history is retained: the added post-stop readonly check initially failed
with `unable to open database file` after checkpoint removed WAL sidecars
(execution2a568efa). Explicit connection close and stopped/no-WAL immutable reads
fix that fixture access; existing WAL is never ignored. A subsequent95-test
Python run failed because the new no-sidecar fixture assumed automatic WAL unlink;
a standalone9-test run reproduced it. The corrected fixture explicitly checks
TRUNCATE checkpoint, closes handles and copies the checkpointed main file into a
fresh synthetic path; it does not delete WAL or weaken preservation assertions.
Earlier successful startup-only runs do not replace these post-stop results.
Corrected-source focused9 and full Python95 tests pass (executionbda9f9bf,
exit0/cleanup), with layout95/watchdog and diff checks successful. Full Rust
standard/native3OS CI and exact final-candidate upgrade runs remain pending.
## #152 Status Surfaces And Detail Headings

A disposable English PTY reproduced the `/attach パス` input-border hint and
Japanese empty-conversation prompts. By user decision, the input-border hint is
removed, while the welcome hint remains and the image-acquisition failure guidance
is localized. This batch also localizes cache percentage and the successful
image-attachment notice. F6 groups map
`要点`/`Key facts`, `実行`/`Execution`, `出力`/`Output`, `参照`/`References`, and
`その他`/`Other`. Group identity is derived from field keys; labels, values,
copy targets and attachment data are not translated.

On macOS after rebasing to main `87d80574`, rust-slot focused tests
`ui::chrome::tests` (15), `ui::chrome::context_bar_tests` (3),
`field_group_headings_are_bilingual` (1), and
`group_labels_follow_language_without_changing_group_identity` (1) passed.
After the correction, `ui::chrome::tests` (15), `ui::chrome::context_bar_tests`
(3), `image_failure_preserves_facts_and_offers_file_attachment_without_claiming_acquisition`
(1), `field_group_headings_are_bilingual` (1), and `cargo check --tests` passed.
The tests cover both languages, narrow/full welcome hints, width policies 1/2/unknown,
cache rounding/fallback, attachment identity, opaque failure text, and original F6
copy text. The synthetic submitted/bare image-failure delivery test (1) also
passed. A second disposable English PTY confirmed that the input-border hint is
absent while the long welcome hint remains. Python language-audit tests (19)
passed. An earlier branch CI at `04844bc5` failed on Ubuntu and Windows because
an English real-owner fixture still expected the Japanese cache text; its
predicate and companion negative-controls now expect `Cache 65%`; both the
real-owner test and its matching-snapshot negative-control test passed locally
on macOS after recompiling this worktree. Three-OS branch CI on the corrected
head, current-main integration,
physical PTY and OS clipboard verification are separate checks. See
`docs/validation/language-audit-stage-c.md` for the conservative UI queue.

## #108 current-main preflight (Rust unrun)

Task branch rebases without conflicts onto maincdcb70da; original G delivery base
is811852f. Permanent author-owned module/target/dispatcher/dirty/test registration
follows the reviewer2026-11-01 update, not the superseded coordinator-only draft.
Rustfmt is applied to task changes; original captured values and observation
contracts are unchanged. Current planned positive filters are
`frontend::inspection_retained::`14, `history::raw_witness::`3 and registered
integration `retained_sources::`2, total19. Two IPC cases label test-side GC,
output growth/terminal/tombstone as synthetic changes and use real IPC for the
notification/inspection path. Existing cursor replay is explicit test-side work,
not automatic notification refresh. No timing-performance gate is introduced.
Compile, targeted Rust and native3OS CI remain unrun. Source-ready is not a
passing result; final #107-main rebase and new exact-source checks are required.

## G latest-main fixture correction and final gate records

At main4035457 integration351e5f4, standard v32 passes Python86/layout95/
watchdog/fmt/strict all-target Clippy and library1359/0/15, then fails integration
957/1/17 in work_overview_follows_the_saved_execution_to_get_and_raw_output.
The diagnostic v33 reproduces Inspect success followed by a raw-read Status:
original shell output is no longer fully retained. The fixed2026-10-25 output
crossed the normal seven-day GC cutoff at the2026-11-01 run. Neither run is
claimed successful; v32/v33 logs and trace are private local evidence.

Test-onlyfbf0d5c replaces that fixture's calendar literals with one captured
current UTC instant and a one-minute-earlier start. Native focused verification
exits0:1 passed/0 failed (v34). GC/retention/watchdog/assertions and product source
are unchanged. No test is ignored, deleted or weakened; temporary trace removed.
The final full-standard and exact-integrated-SHA3OS outcomes, main admission and
transferred residual report are recorded on
[#41](https://github.com/tya5/shellboy/issues/41). Older checkpoint successes below
do not qualify this new merge or the fixture correction.

## G54e377b exact-source CI and final integration boundary

Ordinary native3OS CI41251630243 succeeds at exact source
54e377b62dd234a6935af46e634ed7b381f408b3: Linux2329 passed/0 failed/34 ignored,
macOS2328/0/35 and Windows2191/0/26. Python71 and each platform's configured
layout/watchdog/fmt/Clippy checks pass. gh run watch exits0; all three native
jobs are terminal success, measure is intentionally skipped. Counts subtract
the listed ignored cases from each binary's discovered tests, with exit0 for
every test binary. Private complete CI logs are preserved locally. This proves
native CI, not physical Windows terminal screenshots or paid API behavior.

Main4035457 (#72/#97/#112/#114) merges cleanly atf96f5a2; the previous CI does
not qualify its new code. The final local standard and exact-SHA admission CI
are reported separately on [#41](https://github.com/tya5/shellboy/issues/41).
Reviewer/user authorize main only after those gates. #115 is an explicitly
nonblocking followup for lifetime-growing reads and maintenance; #107–#109
registration remains after G. No new schema/table/worker/queue/dependency,
release, installation or user-data change is claimed.

## Historical G profile-integrated standard6c8eeca and latest-main qualification

Native macOS shared-target `RUST_TEST_THREADS=2 sh scripts/check.sh` v30 exits0:
Python71, layout95/watchdog, formatting, strict all-target Clippy and2326 Rust
passes/0 failures/35 ignored (library1350/15, integration957/17,
termination12/1, crash7/2; main/three examples0). This qualifies source6c8eeca
including #105 line-table dev profile, not just the earlier production profile.
Evidence: private issue-41-g-final-main-e830-standard-v30.log. Subsequentdeeb2b0
only reconciles the ledger. G-only65-commit gitleaks8.30.1 scan reports0 leaks.

New main1ac2277/#106 changed control driver retirement and stop ownership;
merge8f0ad72 is conflict-free. Its separate announced sequential standard v31
exits0: Python71/layout95/watchdog/format/strict all-target Clippy, Rust2328
passed/0 failed/35 ignored (library1352/15, integration957/17, termination12/1,
crash7/2; main/three examples0). Evidence: private
issue-41-g-main106-standard-v31.log. All product/test/build/workflow files remain
identical to8f0ad72; subsequent commits only update non-embedded development and
validation docs. Native run termination is confirmed; no duplicate run is live.
An independent read-only audit found no additional retained-G blocker, with the
same limits on P3 fixture counts/native empty-DB smoke/physical Windows evidence.
Exact-source3OS, G publication/reviewer approval and main admission remain
unperformed; no release/install/user-data authority is inferred.

## G production5ba1cdd and external IPC7984c0c qualification

Native macOS/Rust1.99.1, root shared CARGO_TARGET_DIR, job1/incremental off and
test threads2; announced sequential standard v27 exits0. Python71, layout95/
watchdog, fmt and strict all-target Clippy pass. Rust2326/0/35: library1350/15
ignored, integration957/17, termination12/1, crash7/2; main/three examples0.
Private issue-41-g-combined-standard-v27.log and the17-file hash witness bind
this result to the unchanged source before source commits339223e/5244ebe/
e7e4602/5ba1cdd. The v26 attempt failed only new-test macro resolution; no
assertion or count gate was weakened to obtain v27 success.

The test-only7984c0c helper calls real public ipc::call against the fixture owner,
forwards exact origin/operation ID and asserts returned identity. Eleven existing
mutations cross transport, including retained HistoryGet/List refresh, lifecycle,
index/probe and attachment/receipt cases. Focused frontend::inspection_tests::
passes14/0 and strict all-target Clippy exits0 (v28 logs). This is separate-client
IPC evidence, not subprocess CLI or real provider/GC evidence. Synthetic initial
source/path mutations remain distinguished from the subsequent real IPC commit.

P3's production read_current_and_views_tx is used by refresh::run and the native
coupled test. One readonly WAL connection/transaction/sequence carries current,
browser, descendants and same-Thread inspector. The fixture's standalone Thread
inspector uses7 collection statements; sharing the header removes exactly1.
Combined collection statements <=64 for this fixed fixture (not a universal
budget for every source category); readonly setup/transaction overhead is
separate. Cancelled browser/count/inspector add0 SQL to current-only collection.
Existing view_read cancellation/admission and inspection_state quiet/hidden/
coalescing/late-result tests retain their own source coverage. No extra timing
study or universal own-cardinality constant-VM requirement follows.

Header tests enforce SQL-before-copy caps and canonical parity, preserve exact
indexed counts and0 SQL for invalid input. Run/context tests record scoped own
row growth and compare optional tied-Turn index extension in disposable DBs.
The current indexed-scope gate does not require that optional migration; no
schema change is adopted by G. Existing explicit row/copy/channel caps remain.

## G native popup wheel smoke7984c0c

Private driver v29 uses public completed-frame VT/PTY helper and the shared
normal development binary. Native80x24 and140x40 each pass Help down/up, F8
catalogue selection down/up, unsubmitted HistorySearch form down/up and submitted
embedded docs-list structured metadata down/up. No search/model/shell/message
was submitted. Original draft marker survives, synthetic node count remains0,
no OSC52 is emitted. Captures retain raw/text/cells, helper/driver/source hashes
and binary SHA256
`9fef9ea6f1649abdbf508b1d391f7eec0455b05258d287262b79a1ca327b0fe2`,
verified unchanged. These are native Unix frames, not physical screenshots or
Windows qualification. Nonempty-history offset/edge/outside/F2/noop ownership
remains covered by the existing unit matrix; do not infer it from an empty DB.

The failed v28 capture stopped at a driver's draft-ready predicate requiring
Ctrl+T even after the product correctly replaced empty-composer key guidance
with send/newline hints. Raw failed frames/manifests remain. The v29 predicate
uses the preserved draft and empty-history body; actual wheel movement/counter
assertions are unchanged. No product behavior was modified for this harness.
Existing cb1d480 visual/effect/Enter form matrix and a8bbcf0 P6 evidence remain
separately source-qualified; current original reader/cache/dispatch code is
unchanged. Merge7071932 adds #105 build debug profile only; integrated standard6c8eeca
now passes as recorded above. Later #106 source8f0ad72 also passes its separate v31 standard as above;
exact-source3OS/main review remain pending.


## G native P6 checkpointa8bbcf0: count gates pass

Native macOS/Rust1.99.1, shared debug target only. Sourcea8bbcf0 (Rust source
78abbf8) plus private atomic instrumentation builds and runs four sequential
Unix PTY cases. Each case opens a saved64KiB original, warms the reader, sends
600 keyboard/wheel events at60Hz for10s, then exits cleanly. Synthetic loopback
Responses only: exactly one request per case; no user data/provider/clipboard.

| Input | Columns | Accepted events | Draws | Rebuilds during window | UI+draw p95 observation (ms) |
| --- | --- | --- | --- | --- | --- |
| Keyboard |80|600|238|0|8.599333|
| Keyboard |140|600|228|0|8.777375|
| Wheel |80|600|241|0|6.131876|
| Wheel |140|600|219|0|12.485084|

All cases retain65536 source bytes; observed reader peaks are1493 rows and446375
charged bytes, below65536 rows/8MiB. Actual frame counts fit both configured30fps
total allowance and changes plus elapsed seconds. Sample arrays are complete;
readable source changes after the first second; the binary is unchanged during
each capture. No strict1s-bin, latency, variance or CPU threshold is used.
The full binary SHA256 is
`aaf6271f6db823927ebb31d89908b0fa5ff7f47b36bd044c4c27057a436cac99`.
Private p6-a8bbcf0-{keyboard,wheel}-{80,140} results retain terminal bytes, source
manifest, fixture/script/binary hashes and raw metrics. Private instrumentation
patch/originals/manifests are preserved; restoration verifies all touched files
and leaves the source tree clean. Shared debug executable remains the private
measurement build: rebuild ordinary source before its next ordinary use.

Original baseline1fec7f0 keyboard p95 values are36.836459ms (80) and39.427083ms
(140); current deltas are-28.237126ms and-30.649708ms. Comparisons require the same
fixture/input duration/event count. Durations are observations only. Baseline
wheel support is unavailable; zero old wheel frames are not a speedup claim.
Original scripts/results, including the historical rejected-config preflight,
are unchanged. The candidate's first preflight used system Python without pyte
and stopped before product launch; its failure log remains. Existing terminal
review venv then runs the successful four cases; no dependency was installed.

This is a P6 source-qualified count result, not the remaining all-popup wheel
matrix, P3 shared-consumer proof, physical terminal/Windows success or full G
admission. All G5 saved-route and G9 query/source obligations remain in the ledger.
No product instrumentation, push, installed binary or user data change.


## G integrated native standard78abbf8

On native macOS/Rust1.99.1, `RUST_TEST_THREADS=2 sh scripts/check.sh` exits0
using the existing shared root target (job1, incremental disabled). Python71,
layout95/watchdog, format and strict all-target Clippy pass. Rust2308 passed,
0 failed,35 ignored: library1332/15 ignored; integration957/17 ignored;
termination12/1 ignored; crash7/2 ignored; main and three examples0. Private
issue-41-g-mainca317-standard-v21.log records the actual run. Check source78abbf8
includes mainca317a8 and preserves #88/#97;21342a9 changed documentation only.

This closes that integration check, not G as a whole. Native P6/wheel/P3,
remaining reactive route/source/SQL inventory and exact-SHA three-OS/review/main
admission remain open. The candidate private P6 driver now has count-only gates
and shared-target/fail-closed restoration guards. Synthetic policy checks reject
wrong event/source/frame/sample/cache counts and do not reject arbitrarily long
durations; they are harness checks, not native product performance evidence.
Historical baseline scripts/results are unmodified; unsupported baseline wheels
remain unavailable, not a zero-cost baseline. No paid API/user data/install/push.


## G latest-compaction resource envelope checkpoint18b2b5f

Native macOS/Rust1.99.1; one shared root CARGO_TARGET_DIR, incremental disabled,
job1/test threads2; announced in #41. Sequential `cargo test --locked --lib
readback::` passes15/0; `cargo test --locked --lib
frontend::inspection_tests::` passes12/0; `cargo clippy --locked --all-targets
-- -D warnings` exits0. Integration layout95 and watchdog policy pass. Private
logs use issue-41-g-compact-bounds-{,runtime-,clippy-}v20 names. Source18b2b5f
implements design7e87880; earlier standards do not qualify this source.

Five new domain tests prove canonical parity, forced owned interruption, oversized
source/scalar handling, aggregate copy exhaustion and propagation of unrelated
SQL errors. The first four also preserve canonical source/results; guarded
transaction cases prove the original length limit, a large subsequent scalar,
a recursive query exceeding the previous hook budget and an open shared
transaction after the scoped read. The actual frontend route retains foreign
Thread identity/body availability under a held writer; after release, actual
ThreadSet updates its title despite oversized compaction metadata and exposes
`last_compaction` as limited. Full CLI restore readback remains available.

The prior v19 failure was a fixture UPDATE without a key predicate, which collided
with other app_meta primary keys; v20 qualifies the corrected source without
weakening assertions. No paid API, user DB, installed binary or host clipboard
was touched. The2500 progress-callback allowance uses SQLite's approximate100
instruction cadence, not an exact VM/time bound. Broader indexed SQL/query
plans, all remaining reactive routes, P3/P6, native wheel, latest-main integration,
standard/three-OS/admission checks remain open.


## G Thread compaction raw/preparation checkpoint35f45ce

Native macOS/Rust1.99.1, existing shared root target/job, incremental disabled/two
test threads, build notice in #41: `cargo test --locked --lib readback::`
passes10/0; actual `frontend::inspection_tests::` passes12/0; strict all-target
Clippy succeeds. Source35f45ce implements adopted design5c8dd98. This is focused
qualification, not a current full-standard/three-OS/native-matrix/P3/P6 result.

The existing canonical mixed receipt/automatic/replacement fixture keeps its
manual event/metrics/order/period assertions; full and filtered raw facts then
prepare after the DB is closed and match those results. Nine spill-count types
exercise the existing integer semantics (including SQLite's boolean projection,
float/string/negative/null/overflow/object cases). Actual statement counts are4
without spill coverage and5 with it; no per-row decoder query is added. The real
foreign-Thread F8 fixture receives a nonempty restore event while another
connection holds BEGIN IMMEDIATE, with exact event identity and retained latest
answer availability/limit facts. No provider or user-data changes.

The raw reader still uses the canonical source queries and candidate caps;
these do not prove finite source-byte copying or bounded total SQL work. G9
source/query/plan qualification remains open. No row/time gate was weakened,
and no successful stub, worker, queue, table, dependency or public API was added.

## G latest Thread messages: bounded raw/preparation checkpointc3608f0

Native macOS/Rust1.99.1, one shared root target/job, incremental disabled/two
test threads, announced in #41: `cargo test --locked --lib thread_observation::latest::`
passes8/0; `cargo test --locked --lib frontend::inspection_tests::` passes12/0;
strict `cargo clippy --locked --all-targets -- -D warnings` succeeds. The
domain refactor and display integration are separate commits6280bca/c3608f0.
No full-standard/current-source3OS/native-form/P3/P6 claim follows these checks.

Assertions retain canonical natural text, latest ordering, sender whitelist and
512-character excerpts; raw facts prepare after closing the DB. Actual statement
counts are4 for complete input+answer,3 when a source exceeds the shared64KiB
allowance,1 for a rejected saved timestamp and0 for invalid display scope.
An opaque2MiB answer never enters its excerpt query; its body remains available,
display excerpt is unknown and the canonical CLI still returns its retained
text. Individually legal30KiB/20KiB/30KiB sources exercise the aggregate budget;
an oversized sender does not consume the remaining budget or hide a legal input
excerpt. A1MiB timestamp rejects display copying without changing the CLI value.
Existing bundled-SQLite plan assertions still require exact Thread/node index
seeks without history scan/temp sort.

The actual UI/form/frontend fixture opens a foreign Thread while a separate
connection holds BEGIN IMMEDIATE. It receives the exact answer ID, true saved
availability and limited-field witness, without changing the viewing Thread;
after releasing the writer the canonical excerpt is still intact. This proves
the readonly display route and retained source, not physical-terminal/Windows
performance. Last-compaction/header work and the remaining G5/G9/P3/P6 gates
remain open; there are no provider calls or user-data changes.

## G plus main805efc9: full local standard at Rust source51772d2

Native macOS/Rust1.99.1, `sh scripts/check.sh`:2276 passed/0 failed/35 ignored.
Named harnesses: library1304/0/15; integration953/0/17; termination_signals12/0/1;
tool_group_crash_recovery7/0/2; main and three example harnesses0 tests. Python70,
layout95, watchdog policy, fmt and strict all-target Clippy pass. One shared root
target, incremental disabled, one build job/two test threads; build notices in
#41. Private named-harness log/audit retain this run separately from earlier
failures. Later design-only0f771b3 does not change this Rust source; no current
source3OS/native-matrix/P3/P6 or G admission is inferred. No paid API/user data.

The merge initially failed strict Clippy because preserving #102's wait facts
enlarged a private enum. A boxed Lifecycle payload fixes that without a lint
exception. New passing regressions cover the canonical saved Run wait reason,
its removal and exact4/5-query bound, plus the actual painted code chooser's
wheel selection, outside/edge no-ops and exact original/block/hash copy binding
at80/140 columns with TestBackend. These do not establish physical-terminal or
Windows UI success.

After standard success, an actual macOS process/Unix PTY using only disposable
synthetic data reproduced an additional semantic #87 overlap: F8 -> RunGet ->
F1 opened general help, not the form's explanation. Captured binary SHA256
dd10352b1ac0f01dcac65b0cf7fd4f367c241405a84953a063f940f145b86233;
private screen retained. Form-help and cleared-target follow-ups are qualified
separately below, not covered by that standard.
Focused source54dac64 now passes UI449/0/3, actual frontend inspection11/0
and strict all-target Clippy. The first focused run passed UI448/0/3 but failed
one of11 runtime fixtures: it observed the intentional pending-operation frame
before the final ThreadGet result. The corrected fixture waits for that exact
result title and still asserts canonical missing-target failure, no saved
inspection and unchanged viewing Thread. The corrected F1 dispatch tests also
keep pending client confirmation/general-help layering and refuse execution.
The fresh native binary18f9a81318cf5d2a0a359b9d2276f43a183b8a2e20ab3486d028b0f85c513ef1
passes the original form/help matrix8 cases x4 forms and canonical-copy8 cases
x4 exact intercepted OSC52 payloads. Each matrix covers80/140 columns and
dark/light/NO_COLOR/vt100, with disposable fixtures and no paid API/host
clipboard. Private manifests, text/raw frames and failures are retained.

Manual inspection of the captured80-column Run help reveals a further issue:
the common bottom hint still says Enter/send on a read form and advertises
field editing while help is open. This was outside the initial driver's
predicates; do not call that initial matrix complete visual acceptance.
Follow-upcb1d480 reuses the catalogue EnterVerb in the hint/cache identity,
classifies form explanations as Help and separates F1 ownership from hint
classification. New regression coverage includes custom composer bindings and
same-verb cache reuse; the strengthened native driver asserts bottom-row verb
and help semantics. Atcb1d480, focused UI450/0/3, strict all-target Clippy,
Python70 and current layout95/watchdog policy pass. A fresh normal build has
SHA256cd7e087f85a4607fdff1e7b17160c00720f15d92cd0d5a86470a347511d9faa8;
the strengthened eight-case32-form native matrix passes. Captured80-dark Run
form/help and140-light execute/send forms were inspected: their bottom hints
respect the catalogue verb and help navigation. This qualifies actual Unix
process/PTY frames, not physical screenshots/Windows or the remaining G native
wheel/P3/P6 inventory. The earlier canonical-copy matrix remains scoped to its
actual54dac64 source; it is not silently attributed to later code. No complete
standard or three-OS success is claimed forcb1d480.

## G saved-inspection composition: native library checkpoint

Native macOS, Rust1.99.1, working source based on1479a59 with the G5/G6
composition: `cargo test --locked --lib` passes1282/0/15 and
`cargo clippy --locked --all-targets -- -D warnings` succeeds. One root
CARGO_TARGET_DIR, incremental disabled, one Cargo build job and two test
threads were used. The build was announced in #41. The composition is now
committed at5f17374. The first full `sh scripts/check.sh` passes Python70,
layout95, watchdog/fmt/strict all-target Clippy and library1282/0/15, then
fails integration951/1/17. The single failure is the existing structured-history
end-to-end fixture waiting for a generic Status on an expired detail request;
the implementation now emits the correctly correlated ManagementDetailFailure.
Its corrected assertion keeps the exact result ID, detail request ID and pointer
and rejects replacement bytes masquerading as the old original. Native exact
rerun passes1/0 (968 filtered out), retaining all original/cursor/hash/wait
assertions. Later process/example harnesses were not reached;
no complete-standard success is claimed. No paid API or user database was used.

The actual frontend tests cover foreign Run stop without viewer retargeting,
usage periods/scope, pending receipt visibility before held external work,
live deletion blockers, retained index coverage windows, attachment removal and
managed-file collection, plus operation/downstream cancellation. Unit evidence
also covers late field pages, hide through saturated input, superseded show
rejection before target installation, shared initial metadata/usage admission,
and index commit/rollback/no-op/replay/partial-startup notifications.

Earlier broad runtime runs exposed real missing notifications, corrected through
existing commit paths. Their remaining fixture corrections preserve the current
contract: real owner-instance pins survive recovery; managed-file unavailability
takes precedence over selection exclusion; usage form navigation includes the
since/until fields. A failed new index window retains the prior counts and
observation identity under last_observation, without a stale actionable cursor.
The full library result includes all these regressions.

This is the original twelve-target composition, not complete G5. Thread's
additional canonical last-input/answer/compaction reads still need bounded
source/scalar and off-transaction preparation work. Status/list/history/readback
coverage, G9 query costs, native UI/P3/P6, latest-main reconciliation, three-OS
CI and complete G admission remain unverified.

## Exact-SHA CI reuse (#92, reuse-only qualification pending)

On 2026-10-31 the reviewer approved reuse and explicitly dropped Windows
partitioning: two-job wall times7.3/8.5min (other samples7.8/8.1min) did not
materially improve the earlier8.9min unsplit job, because each job repeated
all-target build/link work. The final tree preserves the main baseline's full
single-job Windows execution, timing runner, layout checks and Python tests;
there is no partition manifest, selector, batching helper or shard audit.

Retain experimental provenance, not as proof for the final source:
- Measurement efc10e5/run41182264568 passed; library103.812s and integration146.219s.
- Candidate39577ff/run41184106926 failed Python Unicode subprocess sibling imports.
- Candidate7f339a7/run41184263185 rejected unassigned visible support modules.
- Candidatefa1e26b/run41184815121 rejected ambiguous libtest substring skips.
- Candidate1fa0e95/run41185378870 passed three OSes and the former inventory audit
  (1846 Windows identities,24 ignored); execution128.032/182.828s, independent
  all-target builds173.578/182.484s. This was not the final reuse-only layout.
- Rebalanced4355953/run41186034007 passed Linux/macOS/Windows1 but failed Windows2:
  frontend_reactivity::selected_header_and_open_browser_share_one_changed_snapshot_without_reload
  observed read sequences44/43; response_retries::stalled_permanent_error_body_is_not_retried
  observed request counts3/1. Per reviewer, #95 owns their separate diagnosis;
  no assertion was weakened, excluded or retried into qualification.

The reuse gate's Node fixtures cover exact-SHA success, wrong SHA/repository,
reruns, skipped/incomplete/Windows-only native jobs and API failures. Require
new first-attempt native three-OS checks in the original unsplit configuration
before main integration. Actual main-push reuse and the no-prior-success main
push fallback remain untested live until authorized integration; mocked gate
cases do not establish those paths. No local Rust build/test was performed on
the8GB integration host. Final exact-source results will also be linked in #92.

## #41 D2 owned work and output (local)

Final source807ac97 passes native macOS arm64/Rust1.99.1 standard checks:
**1,777 passed/0 failed/32 ignored**, layout90/Python6/fmt/strict Clippy.
The [qualification](conversation-redesign-live-work.md) separates actual pipe/DB
commit ordering, same-snapshot timing, typed ownership/selection, finite decoder
and outbox tests from native six-condition PTY shell interactions. NO_COLOR
chromatic output is absent in both widths. Synthetic fixtures and a loopback
Responses mock avoid the default store, credentials and paid model APIs.

D's P2/P5 and full multi-consumer P3 remain open, along with E/F/G and applicable
native OS/GUI gates. Short PTY byte counts are not draw/DB-job/CPU counters and
old B+C CI does not qualify this source. No push/release/install was performed.

## #41 D1 SQL batches and raw headers (local)

Source558b870 integrates current-main1b559b9 and passes native macOS arm64/
Rust1.99.1 standard checks: **1,745/0/32**, layout90/Python6/fmt/strict Clippy.
Actual SQLite traces, independent old-query oracles and10,000-unrelated-record
scaling regressions verify bounded tool/sender/recovery reads and PK/source-index
shape; raw-header/title/draft preparation is off-DB. No schema/migration/authority
change is introduced. The [detailed record](conversation-redesign-shared-read.md#d1-actual-sql-batches-and-bounded-raw-headers)
retains before/intermediate/final evidence, the rejected missing-index assumption
and remaining limits. P3 selected workload SQL176→26, worker p50 4.813→3.334ms;
VM16,602→22,632 remains higher, so no universal CPU claim. D/E/F/G, global planner,
performance and native Windows/Linux/visual gates remain incomplete. No paid API,
real store, installed binary, push or release was involved.

## #41 D0 shared-read and E tree-cache foundation (local)

Source67f6f09 integrates mainbb7e29b and qualifies locally with
`sh scripts/check.sh`: **1,711 passed /0 failed /32 ignored**, layout90,
Python6, formatting and strict all-target Clippy on native macOS arm64/Rust1.99.1.
The [detailed record](conversation-redesign-shared-read.md) retains the observed
initial failures and distinguishes shared current-view/paused facts, atomic
application/diagnostics, tree caching and viewport corrections from unfinished
live-work, list patches/Watch and general popup work. Actual selected-view worker measurement is7→1 jobs, with worker p95
3.675→3.940ms (no SQL-time speedup); full multi-consumer P3 and native
Windows/Linux qualification remain pending. Follow-up161b4c9 additionally fixes
external deletion notifications through existing postcommit effects. Its standard
check passes **1,713/0/32** (library828, integration875, termination7, crash3),
including exact singleton/cascade targets and effect-free replay/rejection/rollback.
Browser patch consumers are still pending. No paid API, real user data, installed
executable or release is involved.

## #59 sender inspection and labels

2026-10-30, native macOS arm64/Rust1.99.1. `sh scripts/check.sh` succeeds:
**1,666 passed / 0 failed / 32 ignored**, layout88, Python6, format and strict
all-target Clippy. Tests use temporary databases/directories, loopback-only
configuration and synthetic identities; no installed executable, real user store
or paid API is used. The build cache is shared with the coder's earlier local
validation target; source/worktree/branch are isolated for #59.

Verified regression coverage:

- Store receipt tests compare `message get` and `history get` provenance for
  external labeled/unlabeled input and model input appended to an existing Run.
  Top-level sender IDs remain after the source Thread is marked deleted.
- Trusted internal submission records `human`; selected-path `history list`
  exposes it. Saved null becomes unknown in sender facts. Complete historical
  OriginIdentity can be inspected without credentials; partial/null evidence is
  never upgraded into a fabricated identity.
- Owner-issued Origin passes Control validation; a forged token does not.
  A model labeling itself human cannot resume recovery-wait work. Own-Thread
  cancellation still works with additive kind/label; a different model Thread
  remains forbidden. Existing ownership/stop/retry tests pass unchanged.
- 64 multibyte Unicode characters are accepted; 65, C0/C1 controls, newlines,
  and Unicode line/paragraph separators are rejected without echoing input.
  Real CLI cross-data-dir IPC strips Origin but keeps the unverified name and
  records `external_cli`; no credential appears in sender output or receipts.
- F6 TestBackend checks separate kind/name, exact `名乗り：…`, stale-reply
  rejection and unchanged conversation presentation fields. A narrow existing
  metadata-classifier regression preserves recorded-human categorization and
  proves an external label 'human' does not change that category.

Development checks initially caught two stale protocol/persistence expectations
(the new required sender output and additive model kind) and a TestBackend
assertion that did not account for wide-glyph continuation cells. Those fixtures
now assert the adopted contract without dropping credential/context checks.
The existing real-TUI PTY integration test passes unchanged. Its earlier #62
intermittent repaint failure remains unresolved; this work does not claim a fix.

Untested separately: native Windows/Linux execution pending ordinary main CI;
physical-terminal F6 sender interaction, real providers, and a real cross-owner
team session. TestBackend/mock/synthetic results do not establish those results.
No conversation renderer/layout or index-refresh work is qualified by #59.

## #41 structural unit and B+C freshness follow-up

Initial structural/interaction main b0e3c29 passes native three-OS CI41057195099
(Linux1,659/0/31, macOS1,658/0/32, Windows1,543/0/24).
Follow-up sourcefd968e5 includes main ed40f33/#59 and addresses review6523314574.
It qualifies locally on macOS arm64/Rust1.99.1: **1,679 passed / zero failed / 32 ignored**,
layout89/Python6/fmt/strict Clippy. Four genuine separate-CLI tests cover header,
foreign input/cancel/recovery/stop and real raw/history GC while F6/F7 stay open;
local target1s passes. Snapshot read/freeze times, real reread with paid-copy
preservation, source membership, late replies, selection and bounds are covered.

The [detailed record](conversation-redesign-bc.md) separates exact source,
measurement starts/values, the final binary's six real PTYs, P1 p95 3.974ms,
initial P3/P7 evidence and untested physical/real-API cases. Main17c4271 passes
CI41068514157: Linux1,680/0/31, macOS1,679/0/32, Windows1,563/0/24
(passed/failed/ignored; Windows threads4); downloaded artifacts name that exact
SHA. This closes the B+C freshness gate. D–G and shared one-job consolidation remain open. No installed binary,
release/tag, paid API or user data is changed by this #41 increment.

## v0.3.0 preparation (#62)

Single-conversation preparation, macOS arm64/Rust1.99.1, initially based on
96bcd16. Local standard: Rust7groups1611pass/0fail/31ignore, layout88/Python6,
fmt/strictClippy, exit0; version0.3.0. Latest-main rebase/standard and exact-SHA
native CI precede candidate artifacts. Tag/publication/installed update are not
part of this permission. Package Cargo.lock changes only its own version.

### Public v0.2.0 upgrade fixture

Anonymous curl (--disable, no authorization header) downloaded the public
v0.2.0 macOS archive and SHA256SUMS from GitHub Releases. Archive SHA256:
`4f9d08cd9d327296177a4553ba45cff56c01edce708039418ed0750099010666` matches
the downloaded checksum. Executable reports0.2.0 and creates conversation DB11.
The verification uses no user DB, real conversation, credentials or paid API.

A private bounded Python harness owns real120x40 macOS PTYs and a local
Responses/embedding server. It clears inherited SHELLBOY_* context and supplies
explicit temporary config/data paths. The old binary itself creates synthetic
conversations, indexes and queued machine input to a recovery-wait Thread.
Before stopping:21 saved nodes,8 observed indexed chunks,1 held input and1
recovery-wait Turn. A registered synthetic text folder is keyword-indexed into
standalone RAG3. The initial manual-ingest attempt used an unregistered source
scope; the corrected fixture uses public source add/index commands.

To preserve committed recovery/pending facts, hard-stop the old owner after
fixture adoption rather than let normal shutdown terminalize them. No OS side
effect is left active. After exit, use read-only SQLite backup to include committed
WAL in a separate upgrade copy; explicitly close/finalize backup connections and
use DELETE journaling on that copy before the new owner establishes WAL. An early
read-only backup probe lacked finalized WAL side files; this was a harness issue,
not a failed product migration. Original fixture stores are retained separately.
This is restart/crash-recovery qualification, not a clean old-TUI shutdown test.
No attachments/managed-file migration or real provider behavior is covered.

With old compact_hint_tokens still present,0.3.0 PTY startup reports that key
and schema remains11. Remove the key: owner starts, DB becomes14,
integrity_check=ok/foreign_key_check empty. Retained conversation semantic search
and scoped history keyword search pass. Held input remains held. usage get counts
old usage11 input tokens, then2 completed requests after a new mock send. Independent
RAG keyword search passes and its schema remains3. New owner shuts down normally
with exit0; old0.2.0 read-only history retrieval refuses upgraded schema14.
All five Responses and twelve embedding calls hit the synthetic loopback only.

### Native archives and publication boundary

The release workflow candidate_ref accepts an exact main SHA, with release_tag
only its version label. Candidate build/assembly have read-only repository
permission; publish is conditional on absence of candidate_ref. Static YAML,
embedded Python syntax and guard checks pass; actual skipped-job/native results
are confirmed by the preparation run. Python3.12 is selected for safe tar extraction.
Each runner extracts its own archive and invokes --version/--help/docs list from
that packaged binary, checking files; assembly checks exactly3 archives and writes
SHA256SUMS. These are native CLI smokes, not physical-terminal/UI qualification
on every OS. Ordinary main three-OS tests are a separate exact-SHA gate.
Final SHA/run links/archive hashes belong to issue62 and the final report; a
rebuild changing bytes needs requalification. No v0.3.0 tag/Release is created.

## #61 documentation qualification

Single-conversation docs-only worktree, base16c8934, macOS arm64/Rust1.99.1.
No child delegation, code/test/workflow/schema/config/dependency or installed
binary change. Source checks use cli.rs MessageSendOptions/MessageCancelOptions,
Control pending-message cancellation/foreground-release rules, shell spawning
and inherited environment, Origin boundaries, existing TUI confirmation paths
and raw retention/startup recovery contracts.

- Standard `sh scripts/check.sh`: exit0; Rust7groups1611pass/0fail/31ignore,
  layout88/Python6/fmt/strictClippy. Later wording was checked with a rebuilt
  candidate; latest-main rebase and full standard are repeated before push.
- Candidate debug binary `docs get --limit-bytes 65536` reconstructs User Guide,
  Agent Guide, CLI reference and TUI guide exactly with matching source SHA256,
  no continuation. This uses the bundled owner-independent docs, not installed
  old-guide output or a live owner modification. EN/JA usage sections each have
  exactly three user bullets; both safety sections have the same five topics.
- Candidate message send/cancel and usage get --help confirm the flags/wording.
  No real send, cancellation, paid API or user-store mutation is used for help.
- EN/JA self-review distinguishes shell approval from existing TUI confirmations
  and CLI state/ownership checks. cwd/worktrees are not sandboxes; stopping is
  not rollback, output retention is not permanent, and restart does not revive
  terminal Runs. Origins are not an OS hostile-model boundary. No future #59
  sender-interface feature is claimed as already implemented.
- WezTerm Shift+click is a macOS user report in issue61, not new developer or
  other-terminal validation. Three-OS sandbox recipes/profile/proxy examples
  are deferred: no current macOS/Linux/Windows sandbox execution or boundary
  qualification is claimed. Seatbelt/bubblewrap/Landlock and Windows dedicated
  user/NTFS/Firewall are named only, with owner-mediated read caveats.

Final exact-SHA main CI is reported separately after push. No issue close,
release, install or #59 work is part of this change.

## 2026-10-30: #58 diagnostic transition filtering

On main c6397b1 plus this isolated correction, native macOS arm64 with pinned
Rust1.99.1, build jobs2, incremental0 and test threads2 passes
`sh scripts/check.sh`: **1,610 passed / 0 failed / 31 ignored**, layout88,
Python6, formatting and strict all-target Clippy. The focused
`cargo test --locked --lib ui_history_tests` also passes (2 tests).

A real UiState feeds 100 ordinary history and 100 ordinary window updates,
then growth; none emits a record. Shrink, stale rejection, user follow change
and body eviction produce exactly four records via the real diagnostic writer.
A held admission mutex confirms silent updates neither contend nor increment
the dropped-record count. Diagnostic filtering occurs before queue admission;
no new worker, state, schema, dependency or UI I/O is introduced.

Main CI41041115046 at exact source75152eb passes all standard jobs on native
Windows, Linux and macOS. Issue58 is closed with the result linked. Earlier actual PTY evidence
belongs to the original retention source and was not repeated for this
logging-only change. No paid API, user store or installed binary was touched.

## #50 review items 1-4

Single-conversation follow-up on c6397b1; macOS arm64, Rust1.99.1, no child
conversations or production data. `sh scripts/check.sh`: exit0, Rust7groups /
1,610 passed / 0 failed / 31 ignored, layout88, Python6, fmt/strict Clippy.
Focused retries23pass1existingignore and runtime_features23pass.

The new only-protected-input fixture proves recovery with one saved request,
zero automatic resends, no queued next request and the factual unavailable flag.
The fallback fixture keeps only the request and latest complete tool pair: the
first no-target maximum edit goes directly to a summary request, not an unchanged
conversation resend. The stage-exhaustion fixture retains retry limit8 but stops
with stages spent rather than consuming the remaining6 slots. Existing transient
no-candidate/budget, pair integrity, stop and duplicate-tool protection stay tested.
An initial fallback test incorrectly assumed a maximum edit had no target; the
fixture now explicitly selects the protected path rather than depending on size.

Sample config comments and the Agent Guide no longer describe removed settings/
estimates. Manual maximum's operation poll has a 60-second watchdog, not an
unbounded yield loop. Native Windows pre-push and exact main CI are confirmed
separately in the completion message. Real providers/physical terminals remain
unverified. No release or installed-binary update is included.

Release-note follow-up (#62, recorded only): remove compact_hint_tokens before
upgrading, and explain the change from the old partial-upload two-strike stop to
the normal finite retry budget. This review does not implement that release task.

## Reactive History Retention (#58)

Runtime/test source747807450f09cf0f9935d5a8e04327256b7f5d94, including
post-tool-result notification80de5f0, passes `CARGO_BUILD_JOBS=2
CARGO_INCREMENTAL=0 RUST_TEST_THREADS=2 sh scripts/check.sh` on native macOS
arm64/pinned Rust1.99.1: **1,614 passed / 0 failed / 31 ignored**, layout88,
Python6, formatting and strict all-target Clippy. Gitleaks8.30.1 finds no leaks.
Subsequent changes are nonembedded development/validation records only.

Regression coverage includes overlapping follow/non-tail windows, delayed
canonical body installation, active and paused committed previews, same-source
stamps independent of queue age, stale rebase retries retaining wheel movement,
visible mixed-kind protection beyond3nodes and offscreen hydration, disjoint
protected edges, offscreen committed-preview reclamation, same-predecessor audit
retention until fresh membership, and postcommit-only tool-result notifications.
Rollback emits no such notification. Diagnostics use fixed scalar-only records
and a nonblocking queue; tests verify serialization and contention behavior.

A real80-column PTY candidate exposed a missing notification: its completed
result stayed absent35seconds while the next HTTP response had not sent a byte.
The shell collector Changed preceded the result commit, and no notification
followed that commit. Commit80de5f0 adds the existing coalesced postcommit edge;
no poller, worker or new business event is added. Earlier candidate failures are
not overwritten by later successful source checks.

Final debug binary SHA256
`39738baeca2572b0d1249941dff949c5c15d79329aff60f94a2fce6a9558c871`
passes actual native PTYs at80x40 and140x40, driven by a private local harness
against temporary data and a loopback Responses server. Each case uses a250k-char
prior Turn, three fixed synthetic shells producing about120KiB each, a20KiB
shared body budget, and five mock API requests with279–333KiB request JSON.
At each of three next-response gaps, the server withholds all response bytes;
already-painted current messages and exited tool results persist through four
250ms steady samples. Full reconstructed cells and raw ANSI are retained outside
Git. PageUp keeps the exact prior source line across the next request, new-output
indication appears without following, and Ctrl+End restores the latest final
message/results. Both owners exit0 with no recorded fixture errors.

This is native macOS PTY/cell evidence, not a WezTerm pixel screenshot or physical
Windows terminal qualification. No external/paid API, user DB/settings or installed
binary changes are included. Exact main e8c1ff22162cd11c54ed89aa34463ab3b13c57d4 passes native three-OS
CI41034892332: Linux1,615/0/30, macOS1,614/0/31, Windows1,499/0/23 (threads4).
All artifact source SHAs match. Issue58 is closed with final run/results. These
results do not validate later #41 implementation.

## #50 solo first version

Environment: macOS arm64 (M1), Rust 1.99.1, bundled SQLite, dedicated worktree
based on 1fec7f0. Design 01bbd3d precedes implementation 37a43a9. No child
conversation, real provider or installed-owner/data modification.

- `sh scripts/check.sh`: exit 0, 7 Rust groups / 1,588 passed / 0 failed /
  31 ignored; layout 88; Python 6; fmt and strict all-target Clippy pass.
  Background shell completion observed with shellboy wait, elapsed 79,219 ms.
- Focused model retries: 22 passed / 0 failed / 1 existing ignored. This covers
  first failure unchanged, second eligible failure reduction even on small input,
  all 5xx, connection/EOF/header timeout, retry exhaustion after eight resends,
  zero/configured retry limits, opt-out/rate limit, explicit context reduction,
  same-Turn re-growth/reduction, stopped waits, partial-output safety, manual
  maximum with no model call and model change on explicit retry.
- Library: 717 passed / 0 failed / 12 existing ignored. Preserves restoration,
  instruction snapshots, scope/generation/cancellation fences, original nodes and
  immutable side effects. New marker-vs-user-request protection regression and
  existing nested summary boundary tests pass without changing summary policy.
- Runtime fixtures retain explicit-overflow stage/pair integrity and three saved
  tool executions, with a configured two-resend budget. Native upload fixtures
  now expect three requests under that same budget (two unchanged attempts,
  then reduced retry if enabled), instead of the removed two-strike rule.
- Earlier local runs exposed removed-policy expectations, missing CLI completion
  entry, a now-obsolete stopping-metrics expectation, test indexes/pointers,
  strict Clippy findings, and the repeated-marker fence defect. They were fixed;
  no test skip, retry-limit inflation or timeout extension hides failures.
- Pre-push manual Windows CI will cover changed native upload/tool fixtures;
  actual provider context-code encodings, physical terminals and model behavior
  are unverified. Final exact-SHA main CI is reported separately, not inferred
  from this local run. No OS process/encoding implementation changed.

Presentation is deliberately limited to existing recovery/F8 surfaces. Manual
actions remain in existing receipts/history rather than a new action ledger;
there is no ranked recovery dashboard, pre-POST override or new lifecycle state.

## Review Correction Qualification (#52)

Review6517077748 is addressed by582ec70 (unfinished interrupted group uses
Idle/nudge-or-stop) andbeace3d (native observation watchdogs/notifications and
guide typo). The added regression preserves unresolved pairs in running and
recovery_wait, creates no further model attempt, and retains full Run stop.
Submitted snapshot retention remains deferred with recorded replay/watermark
constraints; no live startup repair or new product machinery is introduced.

The combined source including the subsequent large-upload fixture diagnostic
correction passes the complete macOS arm64/Rust1.99.1 standard check:
**1,572 passed / 0 failed / 29 ignored**, layout88, Python6, formatting and
strict all-target Clippy. The final correction is committed as6e62349204254e534acf758e520c870cc20bb801.
Its manual native Windows qualification
[41019801385](https://github.com/tya5/shellboy/actions/runs/41019801385) passes:
**1,457 passed / 0 failed / 21 ignored**, threads4. Artifact source SHA matches;
the new busy-loop regression is active and passes, and both previously failing
fixture cases pass. Ignored sets remain unchanged. Only development/validation
records change after that qualified source; runtime/tests/embedded guides and
workflow remain identical for main publication. Main CI is still a separate
exact-source gate, with final result linked from issue52.
The earlier fixture-only run41018286041 passed shutdown registration but failed
the existing15-second upload-prefix observation; its failure is retained.
Product header timeout remains3000ms and real1024-byte prefix/backpressure,
partial-consumption and exact two-attempt assertions remain unchanged.

Main1aa591b CI41016702414 attempt2 passes Windows1,456/0/21 (artifact SHA
verified), with the earlier successful Linux/macOS jobs retained. That reviewer
rerun does not erase attempt1 failure or validate these later review corrections.

## Main Windows Shutdown-Fixture Follow-up (#52)

Main source `1aa591b` CI41016702414 passes Linux1,572/0/28 and
macOS1,571/0/29, but Windows records1,455 passed/1 failed/21 ignored. The
failure is `recovery_paths::shutdown_context_save_failure_is_cached_but_wait_and_run_still_drain`
at its three-second saved-wait-registration barrier, before shutdown begins.
All new native interruption cases passed. Preserve that failure separately from
the successful pre-main manual Windows run. No request response was captured at
the failing barrier, so its cause is not proven to be runner load.

A fixture-only correction explicitly starts Control before synthetic owner facts,
observes the unchanged durable registration predicate with a60-second watchdog
and premature-response diagnostics, and keeps the observed wait alive120seconds.
Its5ms local polling does not add a product observer; initial human registration
emits no Changed notification. All capture-error caching, stopped reason, wait
cleanup and restart assertions remain. The fresh macOS standard check passes
1,571/0/29, layout88, Python6, format and strict all-target Clippy. Native Windows
qualification of the correction remains pending at this checkpoint.

## Pending Messages And Human Turn Interruption (#52)

The unchanged product/test tree committed as `74592a9` / `47e6751` passes
`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=2 sh scripts/check.sh`
on macOS arm64 / pinned Rust1.99.1: layout88, Python6, format, strict all-target
Clippy and Rust **1,571 passed / 0 failed / 29 ignored** (lib700, aggregated
integration861, isolated signal7 and child3). Logs are private under .local.
That local check is not a Windows/Linux result. The branch then merged main
`b686ec1` as `33936cf5d6f074d01adb44028e6a58e2e31af7a6`; the merge changed only
non-embedded development/validation records, leaving the checked product, tests,
embedded guides and workflow identical.

Before main admission, the required manually dispatched Windows-only CI
[41015832578](https://github.com/tya5/shellboy/actions/runs/41015832578) passed on
that exact33936cf source: **1,456 passed / 0 failed / 21 ignored**, four test
threads. Downloaded timing artifacts identify the same source SHA and successful
native harnesses. All six new Turn-interruption/quiet-delivery integration cases
and the three native-gate/binding cases ran and passed; they were not skipped.
Formatting, strict Clippy, layout and Python runner gates also passed. The next
main push still requires its own three-OS CI; this manual Windows run does not
establish Linux success or physical terminal UX.

Temporary stores, synthetic files and loopback HTTP exercise typed cancel
outcomes/authority/replay/rollback, explicit now versus ordinary quiet delivery,
frozen submission and newer editable draft survival, prior-owner/file-deleted
replay, raw-text versus serialized-metadata budgets, managed-file GC and unknown
historical input list/cancel/restore across restart. Schema14 fresh creation and
migrations1..14 have exactly matching99 sqlite_schema objects in Python
SQLite3.53.0; EXPLAIN uses the two new draft indexes for current bindings and
submission watermarks. That query-only observation is separate from Rust/native
runtime validation.

UI tests cover paired read ordering, both pre-ACK notification orders, stale
headers/generations/read epochs, post-reconciliation ACKs, fixed confirmation IDs,
restore cursor/folds/attachment positions and CAS, deleted archives, escaped
controls and bounded4MiB accepting previews. Ratatui TestBackend establishes
rendering/state behavior, not physical Windows terminal compatibility.

Six real local HTTP/shell scenarios cover interrupted partial retention without
retry, completed-tool then interrupted-stream provenance, exact/stale/recovery
Turn targeting, foreground/background survival and same-Run queued handoff,
actual shell_ended after interruption leading to a new Turn and Run completion,
and ordinary queued input allowing both serial calls to finish with exactly two
model attempts. The owned-child liveness record is explicitly synthetic; no new
native child process is claimed by that scenario. Native gate and binding tests
fence both Turn replacement and driver publication, including a reserved call
whose OS side effect must not occur. Their Windows command variants pass the required native Windows CI recorded
above; physical Windows terminal interaction remains untested.

Candidate checks exposed typed ACK/internal-assignment projection mismatches,
validation-order regressions, an absent-owner compaction fence and stale legacy
UI/wake/selection/autosave assumptions. They were corrected before the final
passing check. Queued input does not invent selected-path adoption; compaction
uses existing Run/Turn absence fences rather than a broad metadata counter.
No paid API, default user data, existing owner process or #52 installed binary
was used or changed by these checks.


## Installed Main Binary After #53/#56

Main `b686ec1835a23ebfbbe0d3b297c2f2593bc489ea` passes native CI
[41005281669](https://github.com/tya5/shellboy/actions/runs/41005281669): Linux
1,527 / macOS1,526 / Windows1,411 passed, zero failures (Windows threads4).
Artifact source SHAs match main. #52 is absent from that source.

The same main source was built on macOS arm64 with
`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 cargo build --release --locked --bin shellboy`
in an isolated worktree, sharing only the target cache. The optimized build
finished in4m37s. After help/version and an offline `docs get --id
shellboy/agent-guide` check against a temporary unused data path, the installed
`~/.local/bin/shellboy` was backed up outside Git and atomically replaced.
Installed/source SHA-256 matches:
`7bbc7a0264ffe993fa8a66741c311f6adf2f2d6c4ee5351de6bc66cca55fc3b9`.
Installed help/version pass (`shellboy 0.2.0`); the release version number is
unchanged. Existing processes and user settings/data were not changed; the new
program applies on the next launch. This installation contains #53/#56 only.


## Combined Main Verification For #53 And #56

Exact combined source `b6621bf` (including main `343c2d6`) passes
`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=2 sh scripts/check.sh`
on macOS arm64 / Rust 1.99.1, using the primary target cache from an isolated
worktree: layout87, Python6, format, strict all-target Clippy, Rust **1,526 passed /
0 failed / 29 ignored**. Gitleaks8.30.1 scans origin/main..HEAD without findings.
This source excludes #52 queue/cancel/now/Turn-interrupt implementation.

Temporary stores, synthetic attachments and loopback HTTP exercise admission
facts, actual Unix owner death, repeated startup, explicit recovery authority and
ordering, immutable assignments, operation replay, legacy uncertain evidence,
transaction rollback and source loss. Real Store draft sends test zero/one file
and stale selection CAS. Frontend tests preserve applied versus answered versus
held facts. Three real-shell vertical cases compare committed cancellation facts
to model replay and prove later cancelled calls did not start executions.
Incomplete-output and saved CLI-wait reasons use unit tests, not full vertical
replay. Existing candidate test/Clippy failures were fixed before this result.

The later documentation-only publication commit does not add #52. This macOS
check is not a Windows/Linux result for #53/#56; fresh main CI remains a separate
gate. #52 specifically requires manual native Windows CI before main admission.
No real credentials/user data, paid API or installed binary is used.




## Interrupted Input And Tool Cancellation (#53, #56)

On macOS arm64 / pinned Rust 1.99.1, source through `68568bf` passes
`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=2 sh scripts/check.sh`:
layout84, Python6, format, strict all-target Clippy and Rust **1,496 passed /
0 failed / 29 ignored**. Logs remain private under .local. Gitleaks8.30.1 scans
the four new commits with no finding. No installed binary/default data/paid API
is used. Native Windows/Linux results for this new message work are unverified.

Temporary SQLite, synthetic files and loopback HTTP cover admission facts,
repeated startup, actual Unix owner SIGKILL, explicit human/owning-parent versus
unrelated-caller recovery, immutable old assignments, reception order and replay,
legacy unknown admission, capacity/transaction rollback and source deletion.
The real TUI send Store path tests zero/one attachment and retained selection CAS.
UI tests distinguish saved applied from answered and keep held receipts tracked.
Three real-shell vertical cases verify nonzero exit, new-input release and human
background release, exactly one execution and committed result/model replay
agreement for later cancelled calls. Incomplete-output and saved CLI-wait causes
are classifier unit tests, not native vertical scenarios.

Candidate checks exposed an actual stale attachment-registration revision, an
incorrect terminal-Turn frontend inference, obsolete existing expectations and
one Clippy finding. These were corrected before the final passing check; the
failed candidates are not native-success evidence. The later main merge and
planned #52 behavior require fresh combined checks.



## #47 Saved Totals: Implementation Gates

Latest comment6515082156 supersedes the former design/DDL evidence. Read-only
saved-state SQL is wired to usage get and existing gets, with snapshot-based F8/F6
fields. No schema/state/driver/producer/HTTP/summary-ledger changes are claimed.

Exact be76c12 (before the newest mandatory throttle/log addition) passes the local
standard check: layout82, Python6, format, strict Clippy and Rust7groups /
1,488 passed / 0 failed / 30 ignored. Its following release rebuild was stopped
for the new requirement, not counted as a completed final measurement. Earlier
surface candidates exposed outdated operation-count expectations and an unnecessary
read-time timestamp on empty active sets; these are corrected without weakening
Core atomicity assertions or renaming old test identities.

The latest focused usage suite passes25/0/3 ignored: exact slow-log boundary,
all four scope labels plus open/changed/cli request-task propagation, temporary
SQLite/log dirs with private-content sentinels absent, 1,000 Changed bursts per
window yielding one pending query, fast reads yielding zero aggregation logs,
close/epoch/inflight guards and an actual worker-backed UI Changed refresh.
The new cooldown initially missed idle views because the old progress tick was
disabled; the same existing tick is now enabled only for pending usage too, without
introducing extra activity reads. Tests use injected clocks/elapsed values and
long deadlock watchdogs, not sleep-based timing correctness.

See [measurement evidence](../development/issue-47-read-performance.md) for the
initial and optimized shared projection results, layouts, JSON variation/cache
limits, EXPLAIN/VM steps and fresh/warm definitions. These are not IPC/render
latencies. Exact46eabea metadata-inclusive release scale passes both probes and remains
below the adopted approximate500ms extreme-size goal (varied Thread median412.21ms,
legacy432.51ms; p95425.85/449.57). Its standard check passes7groups1492/0/30,
Python6/layout82. This does not approve later UI changes or native main CI.
Subsequent independent UI findings are fixed: actual result-popup Esc/F8 emits
captured-owner close before clearing, ActivateDraft closes the cache, lag rechecks
one pending snapshot without bypassing cooldown, and ordinary Thread selection
uses the lightweight DB metadata helper. Focused usage27/0/3ignored and explicit
selection test1/0 pass. Exact c4b233728a64cb7100280c28778c77f708525d58
passes the final standard check: Rust7groups1495/0/30ignored, layout82, Python6,
format and strict Clippy. The independent reviewer confirms those counts and the
actual command/cwd/commit-before-check, exit0 and complete output in execution
1b180353 (89,370ms is the entire shell, including prior commit/notification).
Independent usage27/0/3, selection1/0 and all-UI78/0/1 checks resolve the reported
UI P2s and the non-usage index-confirmation regression.

The parent approves documenting the existing surface distinction: explicit F8
usage/get forms use coalesced Changed refresh; followed references query once and
F6 pages only inspect cached fields, with explicit re-query and no freshness
deadline. This documentation clarification changes no runtime code. Independent
confirmation of that wording and both surfaces remains the final review gate;
new exact documentation checks and latest-main/native CI are separate evidence.
Summary/embedding/RAG remain not_recorded/out_of_scope, never known-zero usage.
No user DB or paid provider call is used. #50 permission is withdrawn; after #47
main exact CI succeeds, stop and await a new instruction after owner restart.

## Standard Usage Persistence And Scalar Reads (#49)

On macOS arm64 / pinned Rust 1.99.1, clean exact source
`ad9343ce50465d6a97684f087ed0d02a4df6de89` passes
`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=4 sh scripts/check.sh`
with `$HOME/.cargo/bin` on PATH: layout82, Python6, format, strict all-target
Clippy and Rust **7 groups / 1,474 passed / 0 failed / 28 ignored**. The recorded
command commits the final test-only correction before running the check;
its shell exits 0 after 117,955 ms. Later documentation records do not inherit
that exact-SHA result; independent review, latest-main checks and native main CI
remain separate verification. No paid API, user DB, push or installed binary is
used by the coder.

Synthetic regressions cover independent known zero / unknown fields, five-number
whitelisting, huge top-level attribution and nested appendices, signed 64-bit
maximum, maximum+1, u64 maximum/+1, negatives, floats including exponent notation,
booleans, strings, invalid nested structures, malformed/missing JSON and null.
Rust normalization agrees with guarded SQL extraction for these cases. Legacy
>64KiB rows feed context usage, the same-model estimation baseline and exact
adopted-attempt F6 rendering without modifying saved JSON. Only nullable scalars
are selected into Rust; SQLite still parses the old JSON internally.

Loopback HTTP completion preserves measured input characters while retaining
only standard usage numbers. Failed/incomplete response envelopes preserve
identity, output and error diagnosis while removing usage appendices from both
usage_json and audit raw_response. Existing received-failure classification
remains incomplete rather than being changed to failed. SSE tests cover all three
terminal envelope kinds; the real summary/cache/adoption fixture verifies compact
usage with reasoning/raw provenance and originals retained. Writer tests cover
transaction rollback and repeated terminal adoption without replacing measurements.

Earlier development checks are not successful evidence: one compile used the
wrong ThreadGet argument type, one new test incorrectly expected failed rather
than the existing incomplete recovery classification, and the first clean-SHA
check exposed a test-only &String/&str inference mismatch after enlarging the F6
fixture. All are corrected without changing production lifecycle or timing.
The final exact-source standard result above supersedes those candidate checks.

The pre-existing non-2xx error path still exposes only diagnostics within its
64KiB limit and does not supply usage to the attempt writer. This is an explicit
#49 limitation, not a complete #47 outcome. #47 acceptance must add agreed typed
non-2xx known/partial/unknown usage tests while preserving body limits, diagnostics
and non-disclosure of the full error body. Oversized/malformed/unreported usage
must remain unknown. No existing raw/usage-row rewrite migration is introduced.
The Agent Guide's once-per-task-boundary review uses actual last input, protects
unfinished work/unapplied instructions and restores access to original facts;
mock checks do not establish real-model cleanup behavior. Dogfood is unverified.


## #51/#48 Windows repair: separate failed and corrected evidence

### Additional History Expectation From Repair-Branch CI

Repair-branch run `40991269818`, exact source `0cf9c405`, is still failed evidence:
Windows clears the earlier two lib failures and the runner completes all harnesses
with failure names, but
`history::persistence_fork_returns_inherited_agents_and_rejects_explicit_overrides_atomically`
fails at the final inherited-path comparison. The actual path contains native
`project\AGENTS.md`; the expectation used `join("project/AGENTS.md")`.
These are the integrator/reviewer's native-log observations, not local Windows
execution by the coder. Main is not updated on this result.

The separately approved test-only correction builds the expectation with
`join("project").join("AGENTS.md")`. It retains exact inherited-path equality,
both explicit-override validation paths, zero operation receipts and the unchanged
Thread count after rejection. No production code, runner, test inventory, retry,
ignore or timeout changes. A read-only search of #51/#48 additions across Rust
source/tests finds no other unresolved same-kind path expectation; remaining
raw CLI/form strings, mock-returned paths and filesystem-write inputs are intentional.

On macOS arm64 / Rust 1.99.1, the focused command
`cargo test --locked --test integration history::persistence_fork_returns_inherited_agents_and_rejects_explicit_overrides_atomically -- --exact`
passes once with four test threads. The same pre-commit working tree passes
`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=4 sh scripts/check.sh`:
layout82, Python6, format, strict all-target Clippy and Rust 7 groups /
1,468 passed / 0 failed / 28 ignored. This local result is not native Windows
validation or the integrator's required latest-main post-rebase check.

Under the latest explicitly authorized #57
rule, independent review and latest-main fetch/rebase plus successful local
standard checks precede the integrator's normal main push; exact-SHA main three-OS
CI follows. Branch CI is optional, not a mandatory pre-push gate. The earlier
main `c0f1ad9` and repair-branch `0cf9c405` failures remain separate failed evidence.
No push is performed by the coder; workflow-trigger changes are out of scope.

The [#51 failure report](https://github.com/tya5/shellboy/issues/51#issuecomment-6513119814)
and [#46 console diagnosis](https://github.com/tya5/shellboy/issues/46#issuecomment-6513118002)
identify two Windows failures at exact main SHA
`c0f1ad984be7a5d64d9dfbab4189cd3ba0438151`, run `40988162209`, attempts 1 and 2.
Both downloaded results records identify that source and the same native lib
exit 101/failure names:

- `control::db::agents_reference_tests::explicit_agents_resolution_inheritance_validation_and_receipt_replay`:
  actual native project/backslash/role.md versus expected mixed project/role.md.
- `ui::chrome::tests::empty_conversation_explains_actual_bindings_cwd_and_unobserved_agents`:
  actual cwd.join-generated AGENTS path versus a literal slash-only label.

Both records also contain the secondary runner charmap encoding error. Raw
harness logs are present UTF-8 artifacts; the failure was printing their Unicode
tail to the Windows cp1252 console before appending/saving the harness record.
These two failed attempts remain failed evidence; no further same-SHA rerun is
used to hide them. Local macOS success at the old source did not prove Windows
expectation portability.

The repair changes only the two fixture expectations, timing-runner Unicode
observability and its existing self-check suite, plus these records. It does not
change Rust production paths/rendering, native test inventories, ignored tests,
parallelism, deadlines, retries or dependencies. The fixture tests each pass
once on macOS arm64 / Rust 1.99.1, using the existing four-thread configuration.

The new Python regression launches a real worker subprocess with
`PYTHONIOENCODING=ascii:strict`, `PYTHONUTF8=0` and an uncoerced C locale. A real
Python fixture process emits UTF-8 Japanese/emoji output exceeding the console
tail size and exits 101; subcases use ASCII and non-ASCII test names. Before the
runner repair it reproduces secondary encoding/decoding failures. After repair,
all six Python self-checks pass: the full raw log bytes match, the harness record
retains exit 101/counts/names, every name is printed as an ASCII-safe line before
the tail, the inventory retains Unicode identities, no runner-stage encoding
error is added and overall exit remains 1. This is a synthetic failure-path
check, not native Windows execution of the repaired Rust suite.

### Local Repair Checkpoint

At exact clean `ff84d81682e477db91aa34be751609081cdb535b`, the coder's macOS arm64 /
Rust 1.99.1 standard command
`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=4 sh scripts/check.sh`
with `$HOME/.cargo/bin` on PATH exits 0: layout82, Python6, format, strict
all-target Clippy and Rust **7 groups / 1,468 passed / 0 failed / 28 ignored**.
The background shell took 168,648 ms including its preceding runner commit/status
steps; this is not isolated test-runtime evidence. Its saved command/cwd/exit and
complete log were checked, test results independently re-aggregated, and
`shellboy wait` observed completion. Sources were unchanged during that check.

Independent focused review repeats both fixture tests, all six Python checks in
normal and strict-ASCII parent environments, and the old-runner negative check
(two failed subcases). Those are separate focused results, not native Windows
repair-branch success. Independent review formally approves exact `ff84d816`
after confirming the standard log and saved shell facts. That checkpoint did not
establish native success. The earlier mandatory repair-branch CI gate is superseded
by the #57 rule recorded above: latest-main reconciliation and successful local
standard checks precede normal main push and exact-SHA main CI; branch CI is
optional. Only the integrator is
authorized to push; recording this plan does not authorize force pushes, issue
operations, release or installed-binary replacement. Physical-terminal/real
provider verification is not claimed.


## Issue #48: outbound working-instruction provenance

### Combined Local Integration Checkpoint

Exact `702cef9eacf45ed628fcf8125c37b6eda4287640` applies only #48's two approved
commits onto approved #51 documentation `f46fa2e`; both patches are identical in
range-diff to `96454e5` / `120218c`. Independent re-review repeats the header
unit tests (2 passed) and unified runtime_features suite (22 passed), with no
findings. The combined worktree's standard command
`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=4 sh scripts/check.sh`
passes layout (82 suites registered once), five Python checks, format, strict
all-target Clippy and Rust **7 groups / 1,468 passed / 0 failed / 28 ignored**.
Environment: macOS arm64 / pinned Rust 1.99.1; temporary stores and loopback mocks.
The background command shell takes 264,078 ms including the preceding ff,
cherry-picks and range-diff. Its saved initial cwd is the #51 worktree, but the
command explicitly changes to the isolated #48 integration worktree before any
integration or checks. `shellboy wait` observes completion; full logs and command
metadata are independently checked rather than inferring success from acceptance.

The source-specific result is distinct from the coder's earlier `120218c` run.
Later documentation-only commits do not acquire that exact-SHA test result.
The two validation-record insertion conflicts preserve both #48 and #51 sections.
Origin/main is not reconciled, new three-OS CI is not run, and real-model behavior
or physical-terminal evaluation remains unverified. Future main adoption and a
separately authorized push still require base comparison and required rechecks.

### Environment And Exact Source

macOS arm64 / pinned Rust 1.99.1, separate issue-48 worktree. The initial
provisional #51-on-#46 base `144721f` was fast-forwarded, before #48 edits, to
`872c4b8af5bda81801a077a4217b5e9b25f2a9fa` with the integrator's approval.
That base fixes six #51 fixture calls for #46's helper signature and was later
independently reapproved. #48 commits remain separate from #51. This is local
integration on the exact #46 branch, not a claim that origin/main already
contains #46/#51. No other role's worktree or earlier evidence was modified.

At exact clean implementation SHA `120218cb79063bc97012cb809d422ec837b5a507`,
`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=4 sh scripts/check.sh`
with `$HOME/.cargo/bin` on PATH passes: layout **82 suites**, Python **5 passed**,
format, strict all-target Clippy and Rust **7 groups / 1,468 passed / 0 failed /
28 ignored**, exit 0. The background shell took 131,067 ms including its preceding
local commit/status preparation; this is not an isolated test-runtime measure.
Saved command/cwd/exit metadata and complete output were checked and
`shellboy wait` observed completion. Sources stayed unchanged during the check.

### Focused Evidence

- `cargo test --locked --lib instruction_header_tests`: 2 passed. The formatter
  preserves every body byte after the first LF, quotes/round-trips path data and
  escapes quotes, backslashes, CR/LF/tab, DEL, C1 and Unicode U+2028/U+2029. A
  present empty file retains an empty body after its metadata line.
- `cargo test --locked --test integration runtime_features::`: 22 passed using
  synthetic temporary stores and loopback providers. #51's existing assertions
  now parse the metadata line, decode and compare the exact path, and compare
  original body bytes; they were not weakened to substring checks. Same-Turn
  later requests/retries retain old header/path/body despite file deletion or
  reference changes; the next new Turn uses the new selected source.
- Additional mock requests verify empty and nonempty file bodies, saved raw body/
  hash/observed-size (including Some(0)), same-source edits reread on a new Turn,
  and immutable prior snapshot bytes. Missing instructions produce no instruction
  message; invalid UTF-8 retains recovery and repaired-source retry behavior.
  On Unix where mode bits deny reading, unreadable instructions retain io_failed
  recovery with no snapshot/attempt/HTTP. Privileged mode-bit bypass is explicitly
  conditional, not reported as denial success on every runner.
- The adopted #46 unified harness and existing runtime_features module are used;
  no test binary/file, table, worker, queue or dependency was added. The only
  production change is outbound developer-message presentation.

### Remaining Gates

Independent review approved exact `120218cb79063bc97012cb809d422ec837b5a507`
after separately passing the two header tests, all 22 runtime_features tests,
layout82 and Python5, and confirming the standard log's counts and shell facts.
Post-integration validation on the newer #51 documentation base remains a
separate exact-SHA gate. If the #51/#46 base changes,
review/check the resulting exact SHA again. Main reconciliation and explicit
push authorization remain pending; no GitHub post, new CI run or installed
binary update is performed. Native Linux/Windows, physical terminals, paid/real
providers and improved human/model conflict-handling behavior were not tested.
Mocks establish factual request transmission only; a later authorized dogfood
exercise must establish whether real replies identify the path, constraint and
safe next-Turn edit procedure accurately. No new priority/permission rule or
automatic exception to higher-priority instructions is claimed.


## Issue #51: advance integration on exact #46 source

Base: `a94968898c704b4ee7b78be1cda860ee6d057b04`, from the completed #46
measurement branch, not origin/main. Existing native CI run
[40982193189](https://github.com/tya5/shellboy/actions/runs/40982193189)
was checked through the current API: exact source matches and Linux/macOS/Windows
check jobs succeed; optional measurement is skipped. That run does not validate
#51's rebased changes. No new CI or push was requested for this local integration.

The old `0469ca0..7f425e8` series is preserved and maps one-to-one onto
`a949688..144721f`. Only documentation insertion contexts differ in range-diff;
source patches retain their original content. However, textual patch equivalence
was not build compatibility: the first post-rebase standard check at `144721f`
failed Clippy with six E0061 errors in `runtime_features` incoming calls. #46's
helper now requires Control for bounded diagnostic facts. Test-only `872c4b8`
adds that argument at those six calls, preserving request assertions and the
Changed-notification guards. IPC/attachment overlap is only constructor fields;
#46's pending-wait and attachment fixture changes remain intact.

Environment: macOS arm64, Rust 1.99.1, isolated integration worktree. At exact
`872c4b8af5bda81801a077a4217b5e9b25f2a9fa`, the background command
`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=4 sh scripts/check.sh`
completes with exit 0. Layout requires each of 82 suites exactly once; five
Python failure-gate self-checks, format and strict all-target Clippy pass.
Rust all-target results: **7 harness groups / 1,464 passed / 0 failed / 28 ignored**.
The command shell elapsed 154,417 ms, including local log setup/result summation;
this is not a native CI timing benchmark. It was observed with `shellboy wait`.
The earlier failed source and later successful source are separate evidence.

The ordinary test files remain in place and are imported by
`tests/integration/main.rs`; #51 does not introduce an extra integration binary.
Historical 86-group evidence below remains attributed to its original sources.
The additional idle-effects unit test raises the historical 1,463 passes to 1,464;
independent inventory/list review is separate from the full integration command.
No real-provider, physical-terminal or new native Linux/Windows execution is
established here. Reconcile with origin/main after #46 lands, re-review any
changed SHA and rerun the required checks before a separately authorized push.
#48 is a separate worktree/commit boundary and is absent from this source.

## Issue #51: selectable per-Thread instruction references

Environment: macOS arm64, pinned Rust/Cargo 1.99.1; isolated worktree based on
`0469ca03`. Tests use temporary stores, synthetic instruction files and loopback
mocks. No real provider traffic, private user-data migration, installed-owner
replacement, push or GitHub post is part of this validation.

### Production implementation

Exact clean production SHA `bfd96f5238943b57d94ccd678704592c00481edf` passes
`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=2 sh scripts/check.sh`
with `$HOME/.cargo/bin` on PATH: format, strict all-target Clippy and all-target
tests, **86 groups / 1,462 passed / 0 failed / 28 ignored**, exit 0. The
background shell took 306,587 ms including its preceding review notification;
`shellboy wait` observed completion and shell metadata confirmed command/cwd/
exit. Sources remained unchanged during that final run. Earlier exploratory
runs are not substituted for this result.

Independent review at the same SHA passes library-wide tests (641 passed,
10 ignored), focused agents tests (8 passed), History integration (14 passed)
and agents runtime integration (2 passed), with no remaining findings. The
reviewer independently confirmed the standard log's counts and shell facts.

### Covered Boundaries

- CLI create/set/fork preserves relative paths until the target effective cwd
  is known. Root defaults, child/fork inheritance, strict explicit empty/missing/
  directory/invalid UTF-8/size failures, exact 8 MiB acceptance, readable-mode
  denial on nonprivileged Unix, same-path validation without invented audit,
  receipt replay after deletion, and revision-CAS rejection are covered.
- Preflight uses the same bounded InstructionLoader permits as Control; the
  existing stat/read growth test covers the shared limit-plus-one read. Failed
  validation and CAS do not partially update cwd/model/title/reference. Audit
  retains real caller IDs and old/new paths/time without the Origin token.
- Loopback requests cover active and recovery changes, old body/source path on
  same-Turn tool continuation and explicit retry, new snapshot on the next Turn,
  unrelated settings at their normal boundary, retained notification after a
  failed request, one saved event node/adoption, idle changes without wake and
  deletion after selection retaining missing-means-no-instructions behavior.
- TUI form/slash/reference rendering, unsaved creation through frontend and back,
  preservation of newer text, origin-draft adoption after switching away,
  stale-generation/duplicate rejection and next-send receipt targeting the same
  created Thread are covered. Real ActionSender Full/Closed rejection restores
  slash input and permits retry; direct-form rejection preserves text and
  permits normal send. Stale rejection cannot release a later request.
- DB-only History fork helpers reject explicit Some references, including empty,
  before writes and leave no Thread/receipt. Inherited path returns truthfully;
  full explicit overrides belong to Control's validated, audited thread.fork.

### Additional Regression And Limits

After the production-code approval, one src-only test explicitly distinguishes
parent `parent.md` from child/fork `child.md`, so ignoring an override cannot
accidentally pass an inheritance assertion. It passes with
`cargo test --locked --lib child_and_control_fork` (1 passed); production code
is unchanged. Independent review approved the test/documentation commit
`9ddb49d4609e6874dddcd335b9a05f3f472d6eb7` after repeating that focused test.

### Final Post-Integration Check

Exact integrated SHA `9ddb49d4609e6874dddcd335b9a05f3f472d6eb7`, in the separate
integration worktree on macOS arm64 / Rust 1.99.1, passes
`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=2 sh scripts/check.sh`
with `$HOME/.cargo/bin` on PATH: format, strict all-target Clippy and all-target
tests, **86 groups / 1,463 passed / 0 failed / 28 ignored**, exit 0. This result
includes the additive distinct-reference test and does not replace the earlier
1,462-test production checkpoint. Integration was fast-forward only, preserving
reviewed SHAs without conflicts. The complete background shell took 306,042 ms,
including its prior-check observation and fast-forward steps; this is not an
isolated test-runtime measurement. Saved execution metadata confirms the actual
command, integration cwd, exit 0 and complete output; the final standard log's
counts were independently re-aggregated for this documentation update.

These are local integration results, not three-OS CI or physical-terminal
success. Main and remotes remain unchanged; no push, GitHub posting or installed
binary update is authorized by recording this evidence.

Exploratory failures exposed stale JSON fixtures, old path labels/positional
form assertions, an empty-CLI-value parser expectation, a Unix permission literal
rejected by Clippy and a test's incorrect receipt column name; they were fixed.
Independent review found and drove the three P2 corrections recorded above; no
commit was amended. Real providers, physical-terminal evaluation and native
Windows/Linux execution or three-OS CI are not established by local mock tests.
File validation does not pin future bytes: later deletion/edit/access failures
retain the adopted Turn snapshot/preparation boundary. A privileged runner may
bypass Unix mode-bit denial, so that assertion is conditional on actual denial.


### External Review Follow-Up: Deterministic Idle Evidence

Sources: [external review](https://github.com/tya5/shellboy/issues/51#issuecomment-6511989087)
and [follow-up](https://github.com/tya5/shellboy/issues/51#issuecomment-6512018897).
These comments are review findings and publication requirements, not independent
execution evidence. The three Low observations (profile_revision coupling,
initial-reference audit wording and constructor Default ergonomics) are
record-only and do not change the adopted production behavior or closing gates.

The #51 idle regression no longer infers inactivity from the absence of a proxy
request within 100 ms. It awaits the existing RunEnded observation and asserts
saved Runs/Turns are completed and attempts terminal. A single DB-worker read
captures each target Thread's ordered Run, Turn and attempt identities/states;
after the settings request completes its committed effects, the same saved rows
must remain identical, including their counts. The new reference audit remains
unbound to a Run, without delivery or an event history node before the new Turn.
A src-only effect regression separately asserts empty wake_threads,
quiet_wake_threads, stop_runs and compact_threads, guarding a delayed driver
schedule that an immediate DB snapshot alone would not exclude. No sleep or
quiet-interval extension is used as proof of inactivity; positive progress
watchdogs remain bounded failures, not success criteria.

The 1,463-test exact-SHA integration record above remains the pre-follow-up
checkpoint. On macOS arm64 / Rust 1.99.1, the follow-up passes
`cargo test --locked --lib idle_agents_set_only` (1 passed),
`cargo test --locked --test runtime_features explicit_agents_changes` (1 passed)
and `cargo clippy --locked --lib --test runtime_features -- -D warnings`
(exit 0), with CARGO_BUILD_JOBS=2, CARGO_INCREMENTAL=0 and RUST_TEST_THREADS=2
for the tests. Format and diff checks also pass. These are focused results,
not a new whole-suite count; full validation on the rebased #46 layout is pending
that task's landing.
No test file is added. Expected overlap includes runtime_features,
attachment_provenance, ipc_admission and shared records. #46 lands first; #51
then rebases and moves tests into the adopted layout before standard rechecks.
Push instructions in review comments are not permission to push or start CI;
physical-terminal and native Linux/Windows validation remain unperformed here.


## Issue #46 completed native benchmark: source `03ceac1`

[Run 40980978976](https://github.com/tya5/shellboy/actions/runs/40980978976)
succeeds on all three OSes at exact source
`03ceac1e8a62b576fc24cc3b0438f7493830504c`. Format, strict all-target Clippy,
layout completeness and five Python failure-gate checks pass. The substantive
Rust results and native timing artifacts are:

| OS | Passed / failed / ignored | Job / Tests (s) | Build / harness sum (s) |
| --- | --- | ---: | ---: |
| Linux |1,453 /0 /27|234 /178|77.708 /100.217|
| macOS |1,452 /0 /28|319 /227|140.084 /86.205|
| Windows |1,341 /0 /20|379 /285|102.390 /181.937|

Windows actually uses four test threads. Against the pulled successful baseline
`0469ca0` in run 40973071843, Windows Tests 640→285s (55.5% shorter), job 888→379s
(57.3% shorter). These are first successful runs of different source revisions,
not repeated attempts selected for a favorable time. Earlier failed concurrency
candidates remain recorded below. Independent runner/cache variation limits
latency claims; this is not a future duration guarantee.

The downloaded final inventories match the baseline/source-specific records
exactly, including ignored identities: Windows 1,361 / 20, macOS 1,480 / 28,
Linux 1,480 / 27. No test or assertion was dropped. Both self-spawning suites and
all ordinary native cases remain included. The final code keeps product timers,
retry counts, negative and explicit responsiveness checks. Existing real native
HTTP deadline/upload checks remain; removing every wall-time test was not part
of this optimization. No paid API or default datastore is used.

This final evidence update changes documentation only; executable/configuration
source remains identical to `03ceac1`. Later CI results must still be attributed to
their own SHA, rather than silently relabeling this benchmark.

## Issue #46 repeated four-thread guard findings

The adopted four-thread configuration's first ordinary verification at
`51d2702`, [run 40979048726](https://github.com/tya5/shellboy/actions/runs/40979048726),
passes Linux/macOS but fails Windows in three response_retries fixture guards:
two HTTP-arrival 5s watchdogs and a Control-shutdown 5s watchdog. It is failed
evidence and is not retried into a green old-SHA result. The names and exact
locations remain in the [investigation](../development/issue-46-ci-performance.md).

The fixture repair keeps product timers, retry counts, terminal predicates,
negative checks and explicit responsiveness limits unchanged. Common deadlock
guards allow 60s and emit bounded saved phase facts on failure. Subscribe-before-
query Changed/lag handling replaces repeated DB reads for settlement and saved
retry metadata; the existing retry path publishes after the metadata commit.
There is no Core, schema or dependency change. Source-specific CI results remain
available from [issue 46](https://github.com/tya5/shellboy/issues/46).

## Issue #46 native measurements and repaired concurrency

The pulled baseline `0469ca0` passes all three native check jobs in
[run 40973071843](https://github.com/tya5/shellboy/actions/runs/40973071843).
Windows job/Tests: 888 / 640s. The first grouped candidate `70259d3` ordinary
checks pass on three OSes in
[run 40975268982](https://github.com/tya5/shellboy/actions/runs/40975268982):
Windows job/Tests 554 / 384s. That workflow overall is failed because its separate
four-thread experiment failed eight runtime_features watchdogs; do not label the
whole run green. No automatic retry is used to hide those failures.

Its successful baseline/current Windows two-thread profiling jobs retain
exactly 1,361 test identities including 20 ignored. Historical-DDL fixture batching
has strong isolated evidence: 23 storage samples 28.687→4.719s, public-schema
convergence 8.859→0.703s, v6/v7 matrix 7.328→0.656s. Index seed batching has no
observed benefit and is discarded; control_db is unchanged. Native source `8fa0429`
then passes both:

- Normal [three-OS run 40977425641](https://github.com/tya5/shellboy/actions/runs/40977425641):
  Linux 1,453 / macOS 1,452 / Windows 1,341 passed, zero failed; ignored 27 / 28 / 20.
- [Windows-only four-thread run 40977438259](https://github.com/tya5/shellboy/actions/runs/40977438259):
 1,341 passed / 0 failed / 20 ignored, with every earlier failing runtime_features
  case successful. This is the repaired fixture, not a rerun of the old failure.

The repaired source's two/four-thread Windows harness sums 350.876/237.908s
support adopting a bounded four-thread default. Build times 108.782/136.281s and
a standalone child harness 2.016/22.454s demonstrate runner/process variability;
do not attribute every timing delta to concurrency. Both use four CPUs, Python
3.12.10 and win25-vs2026 image 20261021.278.1. Ordinary pushes still check all three
OSes and every original test; a manual four-thread stress run selects Windows
only. No production timer, test assertion, durability policy or dependency was
weakened to obtain a pass.

After the notification/guard repair and index reversion, local macOS strict
all-target Clippy and all 808 integration cases at four threads pass (16 ignored).
Library/native subprocess test sources are unchanged from the earlier full
standard check and separately verified by the native runs above. Python 5 timing
self-checks pass. Final source-specific workflow results are linked from
[issue 46](https://github.com/tya5/shellboy/issues/46); this record does not apply an
earlier SHA's result to later configuration/docs commits. Native hosted Windows
execution is real; physical console-close and arbitrary higher concurrency are
not established. No user datastore or paid API is used.

## Issue #46 local performance candidate

Baseline source `0469ca0` was pulled first. Historical Windows run 40954267575
(`a45f54e`) provides an independent measured baseline: 653s Tests, 290s build/link,
359.83s summed harness execution and about 855s job. This earlier source is not
current-source verification. See the [investigation](../development/issue-46-ci-performance.md).

macOS ARM64 / pinned Rust 1.99.1:

- Baseline all-target no-run build took 122s; aggregate candidate 28.11s in this
  local incremental/cache state. These are local observations, not a Windows
  speedup claim or clean-build benchmark.
- The timing runner executed the aggregate candidate and retained its complete
  inventory: all 1,480 test identities and 28 ignored identities equal the original
  layout after normalizing only the module prefix. 7 harnesses replace 86; ordinary
  integration suites link once, and the two self-spawning suites stay separate.
- `CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=2 sh scripts/check.sh`
  passes format, strict all-target Clippy and **1,452 passed / 0 failed / 28 ignored**.
  This includes the strengthened IPC pending-waiter assertion and attachment
  watchdog change. The subsequent five Python runner self-checks pass separately;
  no Rust source changed after the standard check.
- Isolated-process profiles cover 23 storage, 50 index and 23 control_db tests
  before/after. Storage sample totals 1.014→0.662s; index 5.171→5.320s and
  control_db 1.417→1.510s. Do not infer a Windows benefit for index from this result.
- Failure-gate self-checks reject lost counts, zero-test exact filters and unknown
  profiling suites; actual failures retain names and do not skip later harnesses.
  The timing runner uses no automatic retries.

At this initial local stage, native measurements were pending; the completed
native measurements and repaired concurrency results are recorded above. The test set,
ignore policy, production durability and native assertions are preserved;
repeated diagnostics become manual options while their substantive cases remain
in every ordinary native suite. No paid API or default user datastore was used.

## Issue #44 review follow-up: compact column labels

macOS arm64 / Rust 1.99.1, isolated worktree based on a45f54e; self-review,
without child threads. Fix 99982d7 addresses the public review's Medium label
truncation; the Low wall-clock latest-Turn observation remains a limitation.

- `cargo test --lib every_activity_fits_the_actual_state_column -- --nocapture`:
  1 passed. All 17 phases are rendered at 20 widths (28 through 120 columns,
  including responsive breakpoints) and heights 10/20. The assertion reads
  exactly eight cells directly below the state header, not the details. Labels
  must equal the compact label and contain no ellipsis. Full labels remain
  unchanged. Outer widths too small to expose the column were removed from the
  initial test matrix after a fixture failure; product column visibility is
  unchanged below 20 inner cells.
- `sh scripts/check.sh`: exit 0; format/strict all-target Clippy, 86 test groups /
  1,452 passed / 0 failed / 28 ignored. No warnings. Background shell completion
  was observed with shellboy wait. Synthetic TestBackend rendering is not
  physical-terminal verification.
- Exact-SHA native CI is observed after push and reported in the completion
  message; it is not inferred from the prior #44/#45 CI. No provider, real data,
  installed owner or binary was changed for this follow-up.

## Issue #45: read-time shell timing

Same isolated macOS arm64/Rust 1.99.1 environment as #44.
The focused work_status suite passes 13 tests before the 1,001-shell bounded
page fixture was added. Added checks compare get/status start and output facts,
observe live duration increasing, preserve terminal duration, return null after
output reclamation, and keep status fingerprint/order unchanged by output and
time. Library timing tests verify future-start clamping, sequence rather than
wall-clock ordering, unknown terminal duration and primary-key output lookup
without a sort. The final focused work_status suite passes 14 tests, including the
1,001-shell bounded-page case (first 50-row page 62 ms, debug fixture).
`sh scripts/check.sh` succeeds: 86 groups / 1,451 passed / 0 failed /
28 ignored, 247,940 ms. Format/strict all-target Clippy and focused checks
were repeated successfully at 68f4f5d. CI 40951871499 at exact head
68f4f5dfaec20b120ea2eaa70f97002aa03be091 succeeds on all three OS jobs:
Linux 86 groups / 1,452 passed / 0 failed / 27 ignored, macOS 86 /
1,451 / 0 / 28, Windows 86 / 1,340 / 0 / 20. These are Tests-step totals;
extra observation steps are not double-counted. Later documentation changes
are not covered by this earlier exact-SHA CI.
Physical terminals and real providers have not been exercised.

## Issue #44: saved activity projection

macOS arm64, pinned Rust 1.99.1, isolated worktree based on e194469.
`cargo test --lib activity_list_tests -- --nocapture`: 2 passed, including
2,000 synthetic active-shell Threads, 40 paged reads in 279 ms.
`cargo test --test thread_browser`: 6 passed. Query-plan regression checks
require run_thread_created, shell_active_owner and runs_by_owner access.
The list/footer fixture verifies live shell and child work, stopping children,
finalization without owned work, terminal Runs, idle Threads and current versus
stale retry generations. Pure classifier and UI label/color tests also pass
in the library run (632 passed / 0 failed / 10 ignored before the bulk fixture
was added). Existing exit-marker and Revisit regressions remain covered.
Combined-task standard checks and native CI pass at 68f4f5d as recorded
above. The final list rerun observed 267 ms for the same 2,000-Thread fixture.
Physical terminal use is not claimed here. No installed owner, real provider or user data was modified.

## Issue #40: focused validation

Environment: macOS arm64, pinned Rust/Cargo 1.99.1, isolated issue worktree based
on `91f92c2`. Synthetic temporary SQLite stores and loopback mocks only; no
installed owner replacement, real provider traffic or user-data changes.

- `CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 cargo test --locked --test response_retries`:
  22 passed, 0 failed, 1 intentionally ignored (the existing 61-second outage).
  No-candidate coverage includes both an initially all-protected large request
  and a path shortened after POST: three retries followed by success or budget
  exhaustion, plus zero retries. It verifies no replacements, unchanged failed
  paths, recovery notification and saved no-safe-reduction diagnostics. Repeated
  no-candidate observations on still-large requests also show the reduction
  allowance remains available. Existing partial-output, Retry-After, stop,
  adopted-reduction and overflow checks pass in the same suite.
- `CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=2 cargo test --locked --lib`:
  627 passed, 0 failed, 10 intentionally ignored, including the injected
  unsaved index-pause test.
  Both processing and pause codes in readable status match search wire details;
  the durable pause prefix survives and stopped workers do not silently restart.
- The same library run covers draft backlog rejection at 64/65 Threads with a
  live receiver and a stopped worker before/after pump detection. Existing-Thread
  revisions, closing admission and one warning per retained Thread are preserved.
  Exact Japanese failure messages are asserted; the frontend projects the tested
  message directly. This is not a claim of physical-terminal evaluation.
- The initial command could not find `cargo` on PATH and did not run tests;
  exporting `$HOME/.cargo/bin` corrected the environment without changing the
  toolchain or dependencies.

The coder's standard check at `e01d397` also passes:
`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=2 sh scripts/check.sh`
completes format, strict all-target Clippy and all-target tests with exit 0:
86 groups / 1,443 passed / 0 failed / 28 ignored. Its background shell completed
in 324,536 ms (about 5 minutes 25 seconds) and `shellboy wait` observed completion;
this is not a ten-minute run. Ignored real-provider tests were not enabled.

Independent review approved `73c25c2`, `03d969b` and `e01d397` without findings.
The reviewer independently ran Responses retries (22 passed, 1 ignored) and the
final library suite (627 passed, 10 ignored), plus format/diff checks, in a
separate macOS arm64 worktree. Post-integration full checks remain separate
from the coder's standard check. Native Linux/Windows execution, physical
terminal evaluation and three-OS CI are not established by these local results.
See the [Shellboy development trial](../development/issue-40-shellboy-trial.md)
for execution observations and aggregate measurements.

### Post-integration and native CI evidence

The integrator's separate macOS arm64 / Rust 1.99.1 worktree at `e01d397`
passes the same standard command with exit 0: format, strict all-target Clippy,
86 groups / 1,443 passed / 0 failed / 28 ignored. The background execution took
433,698 ms (about 7 minutes 14 seconds). Its initial shell failed before testing
because `rustc` was outside PATH; adding `$HOME/.cargo/bin` locally to the command
fixed that without changing source or installed tools.

The reviewed documentation through `8ff6c46` was then fast-forwarded and pushed
normally to `issue-40/integration`.
[Native CI run 40916772603](https://github.com/tya5/shellboy/actions/runs/40916772603)
completed successfully at exact source `8ff6c46bad29ce9e88716a27c28c42e0d06ba588`:

| Native runner | Test groups | Passed | Failed | Ignored |
| --- | ---: | ---: | ---: | ---: |
| Linux (`ubuntu-latest`) | 86 | 1,444 | 0 | 27 |
| macOS (`macos-latest`) | 86 | 1,443 | 0 | 28 |
| Windows (`windows-latest`) | 86 | 1,332 | 0 | 20 |

These totals were independently summed from each job's Tests step. Each job
also passes format, strict Clippy, the separate closed-proxy diagnostic and two
fresh attachment runs; Windows passes its additional overflow diagnostic.
Repeated focused runs are not counted as additional distinct full-suite tests.
This native CI evidence supersedes the local-only platform boundary above,
but does not establish physical-terminal or real-provider behavior. Ignored
tests remain unexecuted. A later documentation commit is not covered by this
run's exact source SHA.


## Review follow-up #36–#39 verification (2026-10-30)

Source `9e4f8ea` includes separate #36/#37/#39/#38 commits listed in the
[follow-up record](../development/issue-36-39-follow-up.md). Environment:
macOS ARM64 / pinned Rust 1.99.1. All new fixtures use temporary synthetic stores
and loopback HTTP, not paid APIs or the default datastore.

`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=2 sh scripts/check.sh`
passes format, strict all-target Clippy and all tests: **86 groups / 1,442 passed /
0 failed / 28 ignored**.

Current focused checks also passed: 625 library tests, 11 Revisit integration
tests, three real-owner isolation tests, the Thread exit-marker integration test,
and the corrected interactive bash/zsh PTY-close regression. The first focused
run exposed a fixture's assumption about CHECK-violating JSON and interactive
shell startup; those fixtures were corrected before the final standard run.
The first standard attempt rejected nested formatting under strict Clippy;
`0288bc1` fixes the formatting without changing display behavior. The next run
failed before terminal closure because the fixture treated endpoint.json
publication as IPC readiness. `9e4f8ea` waits for a successful read-only request;
creation is never retried, and all shutdown assertions remain intact. The
separate native signal suite then passed seven tests with one subprocess entry
ignored (invoked by its parent).

Specific evidence:

- Revisit ordinary completion survives a closed start gate when no reservation
  is pending, including subordinate Run completion. Malformed current-format Revisit
  values do not block stop/list/startup; explicit reads still report errors.
- Real DataOwner/CLI tests cover malformed typed Revisit capture, bad cursor,
  healthy HTTP conversation, blocked bad history before HTTP, fork before an
  incomplete group, and deletion. A separate CHECK-violating recovery JSON case
  correctly fails startup quick_check; integrity corruption is not relabeled as
  a recoverable Thread-local condition.
- Snapshot tests preserve explicit_stop during both startup and shutdown.
  Detail keeps ordinary state next to the exit marker. Actual correlated list
  query plan resolves the latest Run once using existing indexes; activity and
  list agree for a backdated last-inserted Run.
- Native Unix process tests cover direct TERM/HUP, actual PTY loss through
  interactive bash/zsh with TERM-ignoring shell, EOF without controlling HUP,
  mixed TERM/duplicate HUP with a 5.5-second configured TERM grace, repeated TERM
  while DB cleanup is blocked, and independent deadline enforcement with a
  deliberately stalled main thread. The ignored subprocess entry is invoked by
  its substantive non-ignored parent test.
- The exact reviewer-provided `winclose2.py` was additionally run against a
  separately built baseline `546102d` and current debug binary with fresh data.
  Baseline zsh: about 0.1 seconds, signal_force, Run stopping, shell running.
  Current zsh and bash: about 2.1 seconds, no signal_force, Run stopped with
  app_shutdown, shell stopped, no orphan matches. Duplicate HUP is still observed
  with current zsh. The reviewer's M2 normal-close orphan report was withdrawn
  after correcting pgrep option parsing; baseline bash already cleaned up.

Documentation audit passes: 645 relative links, 38 heading fragments and four
TOML blocks, with 13 English guides and one Japanese User Guide. Gitleaks finds
no leaks in the six review-fix commits or the staged verification record.

Native Windows/Linux execution, Windows console close/logoff/shutdown, physical
terminal force restoration and three-OS CI are untested in this round. Windows
callback limits, blocked terminal restoration, macOS select descriptor ceiling,
and best-effort process-group cleanup remain documented limits. No push,
release or installed-binary replacement was performed.

## Integrated #36–#39 lifecycle verification (2026-10-30)

Source based on local commit `1d56487`, macOS ARM64 / pinned Rust 1.99.1.
`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=2 sh scripts/check.sh`
passes against the integrated source: format, strict all-target Clippy and
**86 groups / 1,430 passed / 0 failed / 28 ignored**. All fixtures use temporary data, loopback
HTTP and synthetic text; no paid API or default datastore is used.

New mechanical coverage includes:

- Revisit: real Control and HTTP, sixteen unlimited cycles and configured zero/two
  caps, one-shot ordinary developer-event delivery, recovery and held-request stop,
  native owned-shell completion before firing, actual model shell→CLI→LocalServer
  authenticated self registration, direct-parent authority/replacement/receipt
  replay, and rejection of unrelated/non-direct or forged callers. The child
  scenario routes real session headers rather than assuming cross-Thread HTTP
  arrival order, and requires child Revisit completion before the parent Revisit boundary. Controlled completion/set races accept only their valid serial
  outcomes; queued input and cancellation keep the same Run without premature
  firing. Restart capture/drop, next actual-Turn observation and deletion are
  separate durable checks.
- Revisit source protection and capacity: current event source is protected by
  summary/trim, real revisit.* rows are included in derived byte totals, migration
  12 replaces the existing v11 covering index without rewriting metadata, and
  supported migration paths converge with a fresh current schema.
- OS exit: four substantive real Unix-process tests pass in a separate parallel
  invocation (two test threads). Actual TUI/PTY TERM and HUP preserve tool results and terminal
  Run/shell state; real PTY master loss still drains; a second signal forces
  exit while DB cleanup is held. The deadline test uses the production observer
  in an isolated subprocess with a stalled main thread; it is not a full TUI
  owner. Its ignored child entry is invoked by the non-ignored parent test.
- Exit visibility: latest app_shutdown/previous_instance_interrupted reasons
  mark the Thread list; explicit_stop and completed Runs do not. A new Run clears
  the marker. Query plans retain indexed latest-Run lookups. UI rows preserve
  narrow-width markers and display pending/count Revisit facts without treating
  them as proof of progress. Run/status, activity and event presentations expose
  the same recorded facts and retain original detail/provenance.
- #37 review: structural group repair rolls back within its savepoint, preserves
  uncertain original data/attachments and continues good groups. SQL failures and
  missing global metadata remain fatal with bounded context. The startup capture
  guard handles bad selected cursors before append; an actual reopened DataOwner,
  real CLI list/delete and a good-Thread loopback response verify isolation. Saved
  execution facts after actual SIGKILL are stopped, matching the committed DB.
  Diagnostics contain bounded IDs and fixed reasons only, with at most 32 previews.

Earlier integration attempts exposed fixture/schema issues rather than a reason
to weaken admission: platform-specific PTY FFI types, obsolete downgrade-ledger
fixtures and exact migration SQL formatting were corrected. The owned-shell and
child tests were changed to process legitimate completion/progress events before
expecting Revisit; their ordering assertions were retained. The full check also exposed a real regression: using the closed tool-start gate
to stop all request preparation prevented existing cancelled-tool result followup.
The guard now applies at idle Revisit firing; ordinary result persistence keeps
its previous path. Both existing Quit regressions pass, with added assertions
that the pending reservation is not consumed before shutdown capture. Final
A parallel PTY-loss run also exposed a real pinned-Crossterm EOF/EIO busy loop:
only HUP and deadline diagnostics appeared while persisted work stayed live.
Switching to that same version's existing use-dev-tty backend fixes the unbounded
inner read loop without changing input routing/parser or the cleanup deadline.
filedescriptor 0.8.3 was already locked; only its dependency edge is added. The
four process checks pass with two test threads after this change. The final passing standard check above supersedes these intermediate failures.

Not performed: native Windows/Linux execution, three-OS CI (source remains local),
physical Windows console close/logoff/shutdown, actual power loss, or the separate
real-model longitudinal task-quality evaluation. Windows console notifications
are best effort where the OS delivers them; GUI-library suppression is documented
in the adopted design. Mechanical delivery tests do not establish that a model
remembers every requirement, avoids question false triggers, or judges completion
correctly. The existing live non-storage tool-conflict path remains unreproduced;
no possibly live collector is synthetically completed. No release or installed
binary replacement is included in this work.


## Issue #37: interrupted tool groups (2026-10-29)

macOS ARM64 / pinned Rust 1.99.1, working tree based on `02d94e3`:
`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=2 sh scripts/check.sh`
passes format, strict all-target Clippy and **82 groups / 1395 passed / 0 failed /
27 ignored**. The ignored subprocess entry for the crash regression is invoked
by its non-ignored parent test; opt-in live API tests remain ignored.

New checks cover:

- Actual Unix owner process-group SIGKILL while a native shell is running;
  restart and the first loopback HTTP request contain complete adjacent pairs,
  and no second execution is created. The test explicitly cleans up its own
  native process group; production startup does not inspect/kill old PIDs.
- Actual tool-result INSERT failure, storage-failure shutdown, restored storage
  and successful same-Thread continuation after restart.
- Durable pending/no admission, partially saved multi-call, already-terminal
  Turn and child-Thread fixtures; immutable existing result IDs/payloads/edges,
  second-startup idempotence, acyclic DAG and transaction rollback on write error.
- Real DataOwner restart with accepted/held same-/cross-Thread shell attachments:
  a trigger checks cancellation before group completion; no pending source is
  adopted, while applied sources, refs and external synthetic files remain.
- Original interruption facts distinguish tool calls from actual active shells,
  including an admitted call whose execution record is missing. Uncertainty and
  unstarted results have explicit presentation labels and no fabricated exit.
- Replay cache hits/appends, repeated provider call IDs across groups, source
  identity, no pin acquisition for malformed pairs, and current spill projection
  with interleaved context while persisted JSON and source links remain intact.
- Deleted/unreachable exact GC tombstones do not block unrelated startup repair;
  retained/live/fork/summary inconsistencies are not silently skipped.

An initial focused run exposed missing required `started_at` values in three new
unit fixtures, plus the existing spill projection's interleaved input. Fixtures
were corrected to the current schema and spill output order is normalized before
caching; pair validation was not weakened. The final standard check above passes.

All data is synthetic and temporary; HTTP is loopback only. No paid API, default
store mutation, or installed binary update is performed. Native Windows/Linux,
physical TUI F→Y, SIGTERM/SIGHUP, power loss and OS restart are unexecuted here;
their interrupted durable shapes are covered without claiming native process or
terminal verification. Signal handling itself belongs to #38. A normal live
admission-conflict exit is not reproduced; preserve its existing transition
guard and fail incomplete replay locally rather than inventing a tool result.


## Final RAG lease correction and local verification (2026-10-29)

Source `f659197`, macOS ARM64 / Rust 1.99.1: format, strict all-target Clippy
and `cargo test --locked --all-targets --no-fail-fast` pass **80 groups / 1,366
passed / 0 failed / 25 ignored** with RUST_TEST_THREADS=2. Original HTTP+PTY
10-conversation checks, offline docs33 and actual RAG CLI13 also pass on the
new executable (SHA-256 `0e1707a325df96483c4267c9fa7bda6b5c38dd92a6debf21cd55b0e3613acfca`).

Native run 40798359957 on `b938c68` passes Linux and Windows, including all
new #34 integrations and the corrected FIFO fixtures, but macOS reports two
RAG-selection failures. Local 14-way parallel tests reproduce real flock
WouldBlock/errno35 after prior awaited commands. File destructors had returned;
FD/lsof probes found no other visible owner at inspection. The exact kernel
mechanism is not proven. This differs from the old local loopback incident and
from the isolated initial attachment watchdogs.

The writer guard now explicitly unlocks after DB close and before File close,
without retries or deadline changes. Its deterministic duplicate-handle/live-
writer exclusion regression passes; 20 x14 parallel RAG cases pass versus three
failed rounds among the first six before the fix. New tests assert prerequisite
registration/index success so unexpected busy cannot hide behind a null unwrap.
All temporary probes/loggers are removed. A fresh native CI is pending the
next authorized push; the previous two-OS success is not claimed for this source.

## Issue #34 and additional #32/#33: verified locally (2026-10-29)

Verified final implementation/test source: `d84a06f`, including `96669a5`
(reduction and HTTP), `cf1e7f2` (shared search scope, store upgrade and index-stop
diagnostics), `4c1d200` (autosave/receipt follow-up), and `2f8a198` (remove the
unnecessary packet-timing workaround). macOS ARM64 / Rust 1.99.1.

All standard gates passed with RUST_TEST_THREADS=2: `cargo fmt --all -- --check`,
`cargo clippy --locked --all-targets -- -D warnings`, and
`cargo test --locked --all-targets --no-fail-fast`: **80 groups / 1,365 passed /
0 failed / 25 ignored**. The last command uses the same targets as the standard
script, adding no-fail-fast to collect every target. Earlier script attempts
found a renamed guide anchor, misleading transport text on complete provider
errors, fixture assumptions about preparation nodes, and a pre-completion
manifest compared with a completed manifest. These were corrected without
relaxing production safety, deadlines or the immutable request evidence.

Verified boundaries:

- First large-input header timeout, 500/501/503 and disconnect reduce immediately;
  explicit hint alone enables pre-POST reduction. Protected request/tool/unsafe
  groups remain, partial safe omission applies without a numeric goal, and the
  next failure after an adopted reduction recovers without another retry loop.
- Thread-scoped keyword search retrieves omitted originals without embedding or
  knowledge DB configuration; no foreign Thread or pending replacement leaks.
  Actual semantic and keyword scope node sets match through one recursive CTE.
- Header deadline and post-header body-idle are independent. HTTP observations
  distinguish unconsumed source, headers with unknown delivery and body receive.
  Complete provider error messages remain unchanged. Retired pool generation
  and a fresh retry are verified with a real HTTP/1.1 keepalive fixture.
- Real Driver + 16MiB old history + stopped request reader observes two actual
  POST prefixes, then recovery, no third POST, no reduction, and intact originals.
- Closed autosave projects one notice across 1,200 ticks while retaining the
  newest snapshot; fresh receipt scans avoid redundant passes, partial scans
  retain fairness. Index storage-stop and normal owner stop have distinct errors.
  rag init reports actual v1/v2 upgrade and null for fresh/current stores.

Manual/offline checks on the current executable also passed: bundled docs 33
checks; RAG CLI 13 scenarios; original ten-conversation HTTP+PTY script with
early delta, paused-terminal recovery, exact outputs and visible ordering. All
ten completed attempts durably contain header latency/phase/source counts.
There were ten local mock requests and zero external model requests.
Opt-in header measurement: eight 1,024-character requests p50 0ms / max 1ms,
eight 3,480,000-character requests p50 2ms / max 3ms. These are loopback samples,
not production provider performance. The provisional 120-second header default,
retained retry count of eight and unmeasured operational reassessment are
explained in decisions; exact socket reuse/peer receipt remain unknown.

The user subsequently authorized push; main is pushed through 6f19b89.
Run 40796272377 passes Linux (80 groups / 1,366 passed / 0 failed / 24 ignored)
and macOS (80 groups / 1,365 passed / 0 failed / 25 ignored). Windows passes
all integration targets but fails three library FIFO fixture watchdogs. Their
test-only portable correction keeps all deadlines/counts/FIFO/permit checks and
is verified locally by 14 delivery tests; its new native CI remains pending;
no release, installed-binary update, paid API or default-data modification is
performed. Raw synthetic evidence remains ignored locally.

## Post-restart baseline verification (2026-10-29)

Exact source `6c577c8`, isolated source snapshot, macOS ARM64 / Rust 1.99.1.
`RUST_TEST_THREADS=2 sh scripts/check.sh` passed format, locked strict all-target
Clippy, compilation and **76 groups / 1,343 passed / 0 failed / 24 ignored**.
The original ten-conversation HTTP+PTY script also passed: first delta before
completion, ten exact canonical outputs, ordered unique visible text, hidden
Threads in the tree, all ten Turns completed, ten local requests and zero
external requests. This verifies the old source after restart; it does not
validate the in-progress #34 or additional #32/#33 changes.

Review #33/6484081072 supplied independent Python TCP evidence from the failure
window: payloads over about 16KB stopped at 16,332 bytes on lo0; 1KB/4KB/16KB
worked, while 100KB/1MB stalled. After Mac restart the same probe passed up to
10MB. Root independently reproduced complete transfer at 1KB, 4KB, 16KB, 100KB,
1MB and 10MB in the new environment (10MB about 4.53ms). Together with failures
on unchanged `e977dfe`/public 0.1.6 and the successful unchanged-source rerun,
this identifies the earlier loopback fault as the source of the previous large
HTTP-fixture stalls. The original probe is reviewer-supplied evidence, not a
measurement performed by this agent; high load alone is not the causal claim.

The isolated variant without the three `8368874` mock changes also passed all
library tests: 582 passed / 0 failed / 10 ignored. Commit `2f8a198` removes that
unnecessary workaround from current source; it was not established as a fix for
the loopback fault. Current #34/follow-up checks remain pending. Native Windows/Linux CI, push and release are not performed.

## Review round 4: local fixes and verification (2026-10-29)

Product fixes: `7fb41d9` and `c6f2b39`; test-only mock stabilization: `8368874`.
Conversation schema 11, wire protocol 2, RAG schema 3. Complete finding-by-finding
tracking is in [review round 4](../development/review-round-4.md); judgment and
migration boundaries are in [decisions](../development/decisions.md).

Focused checks on this source:

| Check | Result |
| --- | --- |
| Frontend unit/integration boundaries | 104 passed, 1 opt-in ignored |
| Stopped UI, full 512 reserve, closing sends | Exactly 40 receipt/user-node pairs and draft revision 99 persisted before ForceQuit |
| IPC diagnostics and dispatch boundaries | 44 passed |
| Storage / hot-query regressions | 22 / 3 passed |
| RAG selection and old-store writer upgrades | 14 passed |
| Complete index integration suite | 50 passed, including both new real-worker counter/failure regressions; explicit retry succeeds |
| Fresh schema versus all startup migrations | 97 schema objects identical; current version 11 |
| Offline bundled docs | 33 checks, 13 English guides, 3 categories, 127 links |
| Actual offline RAG CLI | 13 scenarios, no external model requests |
| macOS deletion PTY | 5 scenarios passed |
| Isolated ten-Thread / 250ms stopped-UI delivery pressure | p50 7.29ms, p95 12.16ms, lagged 0; synthetic local observation |

Final standard gate on `8368874`: format, locked all-target strict Clippy and
all-target test compilation passed. The standard script did **not** complete
successfully: library cases finished with 579 passed / 2 failed / 10 ignored,
while one summary case remained stuck after all other 591 cases had finished.
The owned lib-test process was interrupted (script exit 101); integration targets
were not reached by the script. Separately executed index/storage/hot-query/RAG
integration suites passed as recorded above.

Remaining failed cases:

- `compaction::edit::summary_tests::explicit_tool_span_summary_reuses_whole_group_sixty_four_thousand_character_partitioning`:
  HTTP-header inactivity deadline. Same failure reproduced on baseline `e977dfe`.
- `control::progress_tests::completed_shell_cannot_be_backgrounded_while_excerpt_is_loading`:
  fixture deadline; unchanged by this batch, but baseline equivalence is not yet
  established for this specific failure.
- Unfinished `compaction::tests::nested_summary_and_spills_preserve_current_turn_boundary`:
  still awaiting the mock; separate 30-second bounded run also failed to finish.

TCP_NODELAY alone did not resolve the summary fixture stalls. Index mock
stabilization was not proof of a production fix; later independent raw TCP
evidence and the post-restart exact-source rerun identify the loopback fault.
The successful focused checks do not waive this whole-suite gate.

Final document audit: 612 relative links / 38 heading fragments, four TOML blocks
parsed, English entry points and 13 English + one Japanese guide preserved;
zero errors. Gitleaks found no secrets in all three implementation/test commits
and their staged diffs. The records commit is also scanned before committing.

Validation attempts matter: before mock stabilization, a whole-library run
completed with 571 passed / 10 failed / 10 ignored, excluding one summary test
that had hung in the earlier standard run. Failures were HTTP/native-shell
fixture deadlines, not evidence of a passing gate. The unchanged baseline
`e977dfe` also failed the large-summary mock's HTTP-header deadline. Index seed
HTTP stalled before the new migration/worker assertions; setting TCP_NODELAY and
writing its headers/body together made both index regressions pass. Deadlines and
assertions were not relaxed. Two RAG test expectations were corrected: the new
hint names rag init, and built-in sources count as existing sources.

The ten-conversation HTTP+PTY manual script did **not** pass this round: it timed
out observing the first delta, before launching the other nine requests. The
installed public 0.1.6 binary also failed this precondition. TCP_NODELAY and a
fuller initial Responses lifecycle did not establish success. This does not
validate concurrent HTTP streaming; cause and a controlled retest remain open.
A prior run's successful manual result does not apply to this source. The later independent loopback/restart evidence and exact-source successful
rerun above explain this failure window; high host load alone was not the cause
established by those measurements.

Raw synthetic captures/logs remain ignored locally. No default data, installed
binary, external model API, push, release or native three-OS CI was changed/run.
Issues remain open until their push and three-OS CI gate is met.


## Latest comments and #32 / #33: final local validation (2026-10-29)

Verified source: `0a72f9c`, including `02b994a` for saturated frontend delivery.
On macOS ARM64 / Rust 1.99.1, the final `sh scripts/check.sh` completed with exit
0: format, locked all-target strict Clippy and **76 groups / 1,334 passed / 0
failed / 24 ignored**. Earlier attempts stopped on obsolete test fixtures: absent
attachment positions and duplicated degraded scope_errors warnings. They were
updated to current inputs/contracts; the final whole-suite run is authoritative.
The UI fixtures now use real clipboard updates and verify retained marker
positions and the full byte limit rather than accepting old append-only input.

New/extended regressions establish:

- Real frontend cancellation with raw channel full, critical outbox 512 full,
  retained receipt batch 128, and 40 queued closing sends. Durable Cancel, Quit
  and one explicit ForceQuit work without consuming UI updates. Separate tests
  cover terminal shutdown success/error saturation, FIFO after resumption,
  worker-permit retention/release, finite receipt scans and disconnect cleanup.
- Owned-shutdown Notify delivery from an initially empty outbox while the normal
  conditional flush timer is inactive; the test reaches one explicit force.
- Uncertain deletion outcomes never acquire a contradictory definitive-failure
  prefix in the dialog/status, and deletion admission can be reused.
- Actual Unix FIFO/socket and symlink source-root replacements preserve previous
  documents/revisions in dry-run and live sync. Directory/regular-file transitions
  follow the current path; no historical-root-type column is added.
- Actual readonly SQLite busy, missing-table and NOTADB failures retain typed
  cause-specific guidance and do not stop the writer/owner. The exclusive-lock
  fixture uses rollback journal after closing the WAL writer; it does not prove
  production WAL contention behavior.
- Public conversation schema v8/v9/v10 upgrades preserve data and match the fresh
  current schema across repeated opens. Isolated current bootstrap/validation
  does not interpret old formats. Older readonly RAG/conversation schemas reject
  without migration, while writer upgrades remain startup-only. Independent
  SQLite comparison confirms all 98 schema objects, metadata, quota counters and
  ledger names match the immutable migrations (application timestamps excluded).
- Current required fields reject absence instead of accepting old responses;
  genuine tombstone/unknown/inapplicable values remain nullable or omitted.
  Missing query markers reject before HTTP without repair. The actual CLI rejects
  `status --operation` with clap UnknownArgument without creating a data directory;
  offline envelopes report protocol 2. IPC regression rejects an older welcome
  before sending a command.
- Full bundled-guide navigation captions match actual labels, with invalid old
  captions rejected even when valid captions also appear. Catalogue scope is 13
  English guides / 3 categories; only the Japanese User Guide remains.

Actual executable SHA-256:
`4f7f4ffe575beb22317f91b5141b3739121d18f92f18047e2c1d38cd7a36c63c`.
Offline docs: **33 checks / 13 guides / 3 categories / 127 bundled links**, empty
environment/cwd and absent config/owner/API. RAG CLI: **13 scenarios**, including
partial failure, stale retention/removal and warnings without duplicated errors;
no model API requests. Relative-link/fragment and TOML example audit passed.

Actual macOS PTY deletion passed 5 scenarios. Local HTTP mock + PTY passed 10
conversations, a 1,171ms reading pause, exact canonical outputs without missing or
duplicated content, 50 ordered unique visible tokens, and completed background
threads in the tree. These functional checks ran alongside the standard suite;
their timings are not isolated performance evidence. No external API was used.

The separate ignored ten-thread pressure test ran serially after all other checks:
7 samples, 1,000 deltas/trial, 250ms UI stopped/trial, action p50 **6.499833ms**,
p95 **6.842125ms**, lagged 0, reloads 7. Regression watchdogs and debug synthetic
measurements do not guarantee latency on arbitrary terminals or OSes.

Source audit found no legacy index preparation/key, previous pending-snapshot
key, unused history budget, status operation argument or old-owner IPC guidance.
Historical SQL imports are startup migration code or cfg(test) fixtures. Remaining
legacy-named tests exercise current safety policies or performance baselines.
Secret scans of staged changes and added local source history found no leaks.
Raw evidence is retained under ignored `.local/review-32-33/`.

No native Windows/Linux, corporate proxy, real IME/clipboard or production
WAL-contention validation is claimed. No push, release, installed-binary update,
paid API request or modification of the user's default data/settings occurred.
The issues remain open for their requested push and three-OS CI gate. The records
below describe earlier verified source and may contain superseded scope choices.

## Latest review follow-ups #19/#20/#27/#30/#31 (2026-10-29)

Source implementation commit: `8f7b036` (starting at `69be5ad`). Implement the new English-guide review and subsequent
re-reviews recorded in [Issue #31 tracking](../development/issue-31-documentation-review.md)
and the [reopened-issue table](../development/reopened-19-20-27-30.md).
The final `sh scripts/check.sh` passed on macOS ARM64 / Rust 1.99.1:
format, locked all-target strict Clippy, **76 groups / 1,322 passed / 0 failed /
24 ignored**. Only this final completed run establishes the whole-suite result;
the initial preflight was stopped to correct the recovery-hint fixture and add
the reviews received during work.

New or extended checks cover:

- Production RPC `Response::failure` recovery hint followed through the actual
  executable's offline search, requiring executable shell examples. Standalone
  docs errors use a separate envelope and are not asserted to contain that hint.
- Fourteen guide navigation references across six English/Japanese guides checked
  against actual OpKind labels, without changing runtime UI labels. All twelve
  reciprocal guide-language links are present. English/Japanese semantics were
  reviewed against source for cache zero budgets, expiry, alias behavior, search
  busy/no-charge, and current displayed captions.
- Actual frontend + UiState cleanup SaveFailed: warning, explicit stopped-admission
  message, a new editable draft, rejection of a later mutation and SaveFailed
  shutdown. Deletion unwind becomes an uncertain terminal result; UI releases its
  global deletion inflight state. Abort/stack overflow/process termination are
  not caught or represented as recoverable.
- Actual Unix root-directory replacement with symlink: incomplete source,
  unchanged prior revisions and no removals in dry-run or write; restored root
  resumes ordinary synchronization. Explicit-file glob exclusion now verifies
  real sync removal while preserving the original file. Windows real symlinks
  remain untested.
- Actual readonly rank/check_space/db_error failure with inherited writer hint:
  returned guidance is readonly-specific and warns about repeat embedding charges;
  writer classification/hint remain unchanged. Corrupt/missing-table guidance is
  explicit. The existing exclusive-lock fixture uses **rollback journal after
  closing the WAL writer**, not production WAL-contention evidence.
- Worker enqueue into an initially empty outbox wakes a select whose conditional
  flush timer was disabled, and delivers the queued result. One finite Notify
  permit is shared by existing worker clones; no new task/channel/Core state.

The debug executable SHA-256 is
`b1e68246eccb61e5537c09f3f4c2361bf0627d9bbd92840f0e604f8b5070cb04`.
Actual offline docs passed **33 checks / 13 guides / 3 categories / 127 bundled
links**. Actual RAG CLI passed **13 scenarios**, including partial-failure
nonzero exit with unrelated removals applied and stale failing-file content
retained. There were zero external model requests.

The explicitly invoked ignored slow-UI fixture passed: 10 Threads, seven 250-ms
UI stops, 1,000 deltas/trial, action p50 **6.26 ms**, p95 **7.37 ms**, lagged **0**,
reloads **7**. This synthetic observation is not a performance guarantee.

macOS PTY deletion passed **5 scenarios**. A separate real HTTP-mock/PTY run
completed **10 conversations**, with **1,126 ms** of stopped terminal reading,
exact canonical bodies without missing/duplicate text, ordered unique selected
stream tokens and completed hidden threads in the tree. All ten requests were
loopback mocks. Repository audit passed **734 relative links / 50 heading
fragments**, plus twelve reciprocal guide-language pairs. Staged secret scanning
passed without findings; private local logs/fixtures remain ignored.

Explicit ForceShutdown is a best-effort UI marker under stalled/full delivery;
the forced result and nonzero exit are authoritative. The exceptional 512-critical
frontend priority-delay case is tracked in
[Issue #32](https://github.com/tya5/shellboy/issues/32) and is not solved by Notify.
No new Windows/Linux CI, corporate proxy, physical Windows terminal/clipboard/IME,
paid provider, default data, installed-binary replacement or release was tested
or performed. Keep all five reviewed issues open pending push/three-OS CI.
Earlier records below describe their own source versions.


## Issue #20 no-compatibility follow-up (2026-10-29)

Issue comment `6480908316` overrides the previous Windows-key compatibility
choice for the planned 0.2.0 release. Removed the Windows legacy-key remapping,
lookup and two dedicated retention tests. Current source uses the scanner's
slash-separated keys directly. Adopted specification, RAG design and both guide
languages require recreating older indexes rather than promising key/ID/revision
preservation. This change does not open or modify existing user data.

On macOS ARM64 / Rust 1.99.1, format and locked all-target strict Clippy passed.
`cargo test --locked --test rag_selection_status --test rag_store --test rag_cli
--test docs_cli` passed **4 groups / 40 passed / 0 failed / 0 ignored**. Existing
failure/removal, incomplete-walk, root-glob, case-sensitivity, provider-breaker and
bundled-doc contracts still pass. Actual-executable offline docs passed **33
checks / 13 guides / 3 categories / 127 bundled links**. Repository audit passed
**722 relative links / 50 heading fragments**. Removed helper and dedicated-test
names have no remaining source/test references.

Debug executable SHA-256:
`c88f5978b1afd8f32794dbbd1e1fc7a59b3ec1d596d611d82908303563d38a88`.
No new full-suite, Windows/Linux CI, paid API, hardware terminal or installed
binary check was performed for this focused removal. The 1,315-pass result below
is evidence for the earlier `deee3e1` worktree, not a rerun of this follow-up.
Push/release/version bump remain outside this change. Staged secret scanning
passed without findings; local logs and fixtures remain ignored.


## Reopened #19/#20/#27/#30 (2026-10-29; local source)

Baseline is local `8f00000` (including the English documentation changes), not
only the public 0.1.6 source. The [tracking plan](../development/reopened-19-20-27-30.md)
accounts for all Medium/Low findings. On macOS ARM64 with Rust 1.99.1, the final
`sh scripts/check.sh` passed format, locked all-target strict Clippy and
**76 test groups / 1,315 passed / 0 failed / 24 ignored**. An initial compile
caught missing arguments in existing browser draw fixtures; those were fixed.
The intermediate full check was stopped after Clippy to incorporate an additional
force-shutdown review finding; only the final completed run establishes the
whole-suite result.

Focused delivery tests passed **6/6**: root/worker ordering under saturated UI,
512-result overflow FIFO, latest-state coalescing, disconnect cleanup, final-drain
force and one accepted force with both raw queue and critical reserve full. The
last case also proves a consumed force does not enter a second UI drain. The
normal owned-work shutdown grace regression remains unchanged and passes.

Readonly search regressions exercise missing-path open, exclusive-lock timeout in rollback-journal mode (not WAL),
query failure, preserved writer error classification, cancellation and a real
Control search using a loopback embedding mock followed by a successful mutation.
Deletion tests cover storage-failure shutdown/rejected admission, a benign bounds
error, serialized targets, rejected-action release and unseen/covered/tiny notice
lifecycle. Warning-plus-new-draft UI behavior and cleanup-failure stopping are
component tests; the frontend late-stream integration uses successful deletion
without an injected cleanup write failure. Do not describe that combination as a
single end-to-end warning-path test.

RAG regression tests cover supported-file failure with unrelated removal,
repeat/dry-run, incomplete walks, provider-deferred removal protection, root and
descendant globs, case sensitivity and legacy Windows key lookup. Synthetic
native-key lookup runs on macOS; the Windows-only full-sync case is unexecuted
locally and still requires Windows CI.

Additional actual-executable checks used debug binary SHA-256
`8136e7461293423e896da0752e5b9b9a3accb146ae35e134dfff3b110d84a9e4`:

- **13 RAG CLI scenarios** passed, including an invalid-UTF-8 supported file
  alongside a removed file. Dry-run reports removal without applying it; actual
  sync removes only the absent file, preserves the failed file's searchable stale
  revision, and repeat sync reports no duplicate removal. These operations return
  the expected nonzero `partial_failure` envelope while preserving successful
  changes; the smoke helper explicitly checks that envelope rather than treating
  it as ordinary success. No external model request was made.
- **33 offline docs checks**, 13 guides / 3 categories / 127 bundled links passed
  from empty cwd/environment and nonexistent config/data paths. Repository audit
  checked **722 relative links / 50 heading fragments**, with no errors.
- **5 macOS deletion PTY scenarios** passed: abort, background delete, parent-only,
  explicit descendants and editable draft after current-thread deletion.
- **10 local HTTP-mock + PTY conversations** completed. With terminal reading
  paused for **1,122 ms**, all canonical outputs matched exactly without missing
  or duplicate text; visible selected-thread tokens stayed ordered and unique,
  the early first delta appeared, and completed hidden threads remained in the
  tree. This made 10 loopback requests and zero external requests.
- The explicitly run ignored slow-UI bridge fixture passed: 10 Threads, 1,000
  deltas/trial, seven 250-ms UI stops, action p50 **5.94 ms**, p95 **7.12 ms**,
  lagged **0**, reloads **7**. These are synthetic observations on this machine,
  not timing guarantees or proof for the exceptional full-reserve case.

No default data/configuration, installed binary or release was changed. No paid
provider, corporate Windows proxy, hardware clipboard/IME, or new Windows/Linux
CI was exercised. Push and three-OS CI remain required before closing the four
issues. The live selection-prefix gap and exceptional full-reserve frontend
priority delay are explicit limitations in the
[delivery design](../design/tui-render-delivery-performance.md) and
[known limitations](../development/known-limitations.md). Earlier release CI does
not validate this source. Local private logs/fixtures are ignored by Git. Implementation commits are
`cdc04d6`, `4c8dfe3` and `9c83898`; later edits are tracking records only.
Staged gitleaks scans passed with zero findings.


## English documentation defaults (2026-10-29; local source only)

Based on `9f4a9b6`, all 13 unsuffixed product guides and bundled docs metadata/categories are English. Twelve Japanese user-facing originals are retained as `.ja.md`; there is no Japanese Agent Guide. README/AGENTS and documentation entry points are English. Independent translation reviews compared CLI flags, examples, limits, ownership, retry, receipt, retention, and recovery caveats with the originals. Current Japanese UI captions remain literal quoted data with English explanations.

The [UI comparison](../design/documentation-language.md) is complete: recommend English default with an explicit Japanese startup selection in a future task, sharing one UI and keeping locale out of Core/persistence. No UI/frontend/configuration/system-prompt/dependency files changed. No unsupported locale field was added. Existing design and historical records are not represented as fully translated.

On macOS ARM64 / Rust 1.99.1, `cargo fmt --all -- --check` and `cargo clippy --locked --all-targets -- -D warnings` passed. Targeted `cargo test --locked --lib docs::tests` plus `cargo test --locked --test docs_cli --test rag_cli --test rag_store --test rag_search_readiness --test rag_selection_status --test rag_extract` passed: **7 groups / 52 passed / 0 failed / 0 ignored**. Tests cover actual keyword results, UTF-8 pagination of the translated TUI guide with Japanese captions, cursor/section/link behavior, docs RAG readiness/version changes, explicit indexing, and stored-source behavior with loopback embedding mocks. Japanese user-document/history fixtures remain Japanese; only bundled-doc test search terms changed to English.

The first scoped-search run used plural `child agents` while the translated body used singular `child agent`, so the literal search correctly returned no delegation hit. Use the documented discovery term `subagent` and define that alias in the guide. Keep the expected guide and nested-scope assertions; do not add stemming, automatic query translation, or relax the assertion. The final test run above passed after that correction. The shell example's pre-existing 15-byte claim was separately corrected to 19 bytes in both languages, confirmed with an actual isolated Bash command whose stdout exactly matched the token. The contradictory CLI-preview sentence, stale operation count, and broken/translated heading links were corrected as recorded in [decisions](../development/decisions.md).

An audit of README/AGENTS and all documentation checked **713 relative links / 50 heading fragments**, with no missing files/anchors. Original CLI `--flag` sets and fenced-example counts were retained in every English guide; Japanese counterparts retain the originals with navigation, discovery guidance, and the recorded small corrections. Four English TOML example blocks parsed successfully. These mechanical checks supplement the translation reviews, not a claim of semantic equivalence from token counts alone.

The final debug binary SHA-256 is `f2e191dee538892b7770d0532d8734d3392ea563c4890b159cb539c7b9863434`. `scripts/check-docs.py` passed **33 offline CLI checks / 13 guides / 3 categories / 127 bundled links** from an empty cwd/environment with nonexistent config/data paths. An additional actual-executable probe verified all 16 catalogue titles/summaries are English, default User Guide content, an English-only Agent Guide, scoped `subagent` discovery, Japanese literal matching in quoted TUI text, and `.ja.md` references classified as repository-only rather than false bundled targets. It created no local state. The English catalogue version is `0.1.6:c1218302f7417409be2ba68ecdf8da055cff7fdae17bbc6b079f3aebfbd0a4ee`.

No external model API, default data, settings, or installed binary was used or changed. The full product suite, new Windows/Linux CI, hardware terminal/IME interaction, and real-provider discovery were not rerun for this documentation/catalogue change. Earlier release-wide results below do not prove this source on those platforms. Changes are local commits only; the published 0.1.6 and its installed binary remain unchanged. Staged gitleaks scanning completed with zero findings.

## v0.1.6公開・配布確認・常用更新（2026-10-29）

#19〜#30を含むsource `025388c` を [v0.1.6](https://github.com/tya5/shellboy/releases/tag/v0.1.6) として公開しました。[製品sourceの3 OS CI](https://github.com/tya5/shellboy/actions/runs/40712696984)と[配布workflow](https://github.com/tya5/shellboy/actions/runs/40717582688)の全4 jobは成功。後者のworkflow headはrunner更新の42c9519ですが、全3 buildのログでcheckout/ビルドsourceが025388cbef17a2c7b79be23cdb250d768ec86b13であることを照合しました。tagの書換えはありません。

認証なしで全3 archiveとSHA256SUMSを取得し、公開size・全checksum・Windows PE x64/macOS Mach-O arm64/Linux ELF x64、MIT/README/設定例/ガイドの同梱、private snapshot/開発directoryの非同梱を確認。release notesのDB migrationと内部変換廃止の注意が保持されていることも確認しました。

| 配布物 | SHA-256 |
| --- | --- |
| `shellboy-v0.1.6-aarch64-apple-darwin.tar.gz` | `029b076f089809593f5990846ed4ee76acc095687bf64e2860b1f719873ec178` |
| `shellboy-v0.1.6-x86_64-pc-windows-msvc.zip` | `843644d29283240df8bb099f2955987d17943f565f7ce8d5049a911ab015b90e` |
| `shellboy-v0.1.6-x86_64-unknown-linux-gnu.tar.gz` | `971993631b345e1721532acbfcac62d6adacf539b703a454560ddedf57aef448` |

取得したmacOS版のMach-O minosは14.0。一時HOME/config/data・資格情報とproxyを継承しない環境でversion=0.1.6、help、offline Agent Guideが正常終了し、DB/endpoint/設定fileを作らないことを確認しました。これはmacOS 14実機での操作成功ではありません。

常用 `~/.local/bin/shellboy` は旧0.1.5をGit管理外へバックアップし、取得した公開macOS版へ原子的に置換。SHA-256 `ed1bd720e676e1ba3d4c0f74a268327bf82d04f4a1cf74703253cf26876d0d87` は配布archive内の値と一致しました。配置後のversion/help/offline Guideも成功し、一時環境に保存fileを作りませんでした。既定データ・設定・稼働processは変更せず、次回起動から適用されます。起動前backupが必要な会話DB v10/独立RAG v3への移行は、今回の配置確認では実行していません。

配布workflow更新後のmain `42c9519` の[追加CI 40717576935](https://github.com/tya5/shellboy/actions/runs/40717576935)も3 OSすべて成功しました。公開後のcommitは非同梱の開発/検証記録のみで、製品・ガイド・workflowを変更しないため `[skip ci]` でpushします。

全12 Issueへ採用/見送り・測定の境界・CI/公開結果をコメントし、completedでcloseしました。差分/追加履歴のgitleaksは検出0。会社proxy、外部モデルによる性能・切断率、実機Windows Terminal、macOS 14の操作は未検証です。以下は公開までの経緯で、未公開の表現は当該段階の記録です。

## v0.1.6: native CIと配布runnerの更新（公開までの経緯）

source `025388cbef17a2c7b79be23cdb250d768ec86b13` の [CI 40712696984](https://github.com/tya5/shellboy/actions/runs/40712696984) は3 OSすべて成功。fmt・全target strict Clippyと各76群の全体試験を通過しました。Windowsの専用診断stepの重複実行は合算しません。

| OS | passed | failed | ignored |
| --- | --- | --- | --- |
| Windows | 1,195 | 0 | 18 |
| macOS | 1,296 | 0 | 24 |
| Linux | 1,297 | 0 | 23 |

確認後に同じsourceへ `v0.1.6` をタグ付けしてpush。初回[配布workflow 40715518229](https://github.com/tya5/shellboy/actions/runs/40715518229)はWindows/Linuxのbuild・起動・梱包が成功しましたが、macos-14が10分以上queuedになりました。公式の廃止告知を確認し、`42c9519`で配布runnerをmacos-15へ更新、deployment target 14.0と既存tag用dispatchを追加。初回は公開前にcancelし、[再配布workflow 40717582688](https://github.com/tya5/shellboy/actions/runs/40717582688)を開始しました。workflowのheadは42c9519ですが、全3 buildのcheckoutは検証済みv0.1.6/025388cを指定します。tagは書き換えません。この節の時点ではdraftで、公開/取得/常用配置は未完了です。

## Issue #19〜#30: 0.1.6の統合検証（2026-10-29）

最終の `sh scripts/check.sh` は終了0、fmt・全target strict Clippy・76群1,296 passed / 0 failed / 24 ignoredで成功しました。下記性能用ignored試験6種類は別途明示実行し、すべて成功しています。

macOS ARM64 / Rust 1.99.1、一時DB・合成fixture・ローカルHTTP mockを使用。性能比較はdebug/unoptimized buildで、実ユーザーの会話・既定DB・会社proxy・外部モデルAPIを使っていません。#19〜#23の初期検証は下節、以下は#24〜#30を統合した測定です。

| 対象と測定範囲 | 変更前 → 変更後 |
| --- | --- |
| #25: DbWorker内の末尾1node採用、1,000経路、5回p50 | 956,226 → 216 µs |
| 同3,000経路 | 8,598,210 → 537 µs |
| #26: native Control、50,000 shell/10,000 Run/1,000 Thread、9回、終了済みshell Wait p50 | 30,798 → 12,287 µs |
| 同ThreadList 50件の投影p50 | 116,973 → 10,377 µs |
| #27: 20,000 chunk×1,536次元、検索中の出力commit、5標本の範囲 | 1,581〜1,818 → 0.50〜6.50 ms |
| 同検索中のControl ThreadGet | 1,590〜1,833 → 10.1〜38.8 ms |
| #28: 実shell 10個/終了wait 10個、約1.2秒の出力だけの区間、wait再観測DB job数 | 1,111 → 0 |
| 同出力commit p50/p95 | 4,177/93,965 → 3,260/7,352 µs |
| #29: 127node/保持180,247 bytes、stream 28,258 bytes、120frame layout p50/p95 | 706,690/766,023 → 26,842/51,650 µs |
| 同更新p50/p95 | 103.75/358.25 → 59.92/234.75 µs |
| 同128nodeの幅変更、取得要求数/計測時間 | 128件/32.80秒 → 3件/0.636秒 |
| #30: 実frontendへ10Thread分の合成delta、UI停止250ms×7回、action消費p50/p95 | 256.19/265.83 → 6.41/7.65 ms |
| 同lagged/reload数 | 7/14 → 0/7 |

#25は同じfixtureを毎回rollbackし、receipt照会・replay・HTTP・commit/fsync・UIは含まない。#26は同一現行コードで3索引だけを外した/付けた比較で、schema ledgerは維持。Waitは既に終了したshellの受付・保存・所有照会・cleanupまで、ThreadListはtitle/excerpt投影までを含み、IPCとUIは含まない。別のSQL-only測定とEXPLAINは[履歴採用と索引](../design/history-adoption-performance.md)に記録し、native Control測定へ混ぜていない。

#27は実IndexServiceとsqlite-vec、loopback embedding mock。検索そのものは変更前約1.61〜1.85秒、変更後約1.54〜2.08秒で、高速化の主張ではなくwriterと読取りの待ちを切り離した結果。取消しからdrainは0.50ms、future abortから実処理drainは1.88ms。第2検索はembedding前に拒否。ランキング後・返却前にGCと経路変更を挟む決定的gate試験で、新snapshotが古いwinning witnessを含む2候補を除くことも確認した。

#28の0件は出力だけの計測区間であり、初回・終了の必要な観測は区間外。通常ShellOutput条件の通知、終了/取消し/timeoutも維持する。Thread読取probeのp50/p95は3,889/44,520→3,093/7,636µsだが、これはSQL照会でfull ThreadGetではない。

#29は全量rendererとの文字/style/link/source/行数一致、combined layout予算、heightだけの再構築0回、全可視nodeのresize取得を試験。全体試験で本文window再取得のpreflightが描画時のviewport初期化に消される退行を検出し、既存スクロール試験の期待値を変更せず修正した。最終fixtureではunit再利用14,770回/構築247回、全layout構築120回。p95は約52msなので常時30fpsは保証しない。#30はactionをfrontendが消費する時間で、画面反映時間ではない。残るreload 7回は注入Errorによる通常refresh。重要結果の非coalesce、有限上限、Cancel/Quit/ForceQuit、切断・終了・購読世代も別途回帰試験で扱う。

#24は内部Office/PDF/adapterを除去し、UTF-8 textを直接索引する経路と、外部変換後のingestを統一。17MiB原本の逐次hash、派生本文と原本/申告hashの区別、原本削除後の検索/get、以前のPDF revisionのremovedを確認する。RAG v1/v2はreadonly/dry-runで移行せず、writerでatomicにv3へ移行しfresh v3と索引を照合。会話DBはv10へ移行するため、更新前backupと旧版への直接復帰不可をREADME/guideへ明記した。

最終debug binary（SHA-256 `5d9c18ea11e3c4580221079dda2ca295b174fca9cdaa63232ee60b6e9befc604`）で、オフラインdocs 33項目/13 guides/3 categories/127 links、実RAG CLI 10項目、一覧削除のmacOS PTY 5項目が成功。削除済み内部変換flag 2個も、JSON protocolのinvalid_argument/UnknownArgumentとして拒否し、DBやownerを起動しないことを確認した。最初の手動probeはClap標準stderrを仮定して失敗したため、既存JSON protocolを観測するprobeへ直し、製品の出力は変更していない。

実debug TUIを55行×130列のmacOS PTYで動かし、loopback Responses SSE 10要求を同時生成。最初のdeltaの表示後、PTY排出を約1,172ms止めてSIGWINCH負荷を入れ、10件の保存済み回答の完全一致、表示中の50 tokenの順序と重複なし、非表示9会話の一覧残存、10 Turnのcompletedを確認した。画面はANSI差分を端末cellへ適用して観測し、再描画の累積文字列を重複表示と誤認しない。外部API要求0件。Windows Terminalの対話実機、会社proxy/実モデルの速度と切断率は未実施であり、native CIとは区別する。

## Issue #19〜#23: ローカル検証（2026-10-28、0.1.6公開前）

macOS ARM64 / Rust 1.99.1、一時DBと合成fixtureで検証。`sh scripts/check.sh` は終了0、fmt・全target strict Clippy・73群1,274 passed / 0 failed / 19 ignoredで成功しました。初回Clippyでextract単独試験の未使用helperを検出し、形式判定/上限の意味のある試験を追加。全体試験で旧hybrid失敗の期待値が残っていたため、確認済み未準備のwarning成功へ更新しています。次の全体試験は閉じた一覧の通知を再openで失うケースを検出。通常slash操作のstatus更新を変えず、一覧のnoticeをopen時に保持し、画面に失敗本文が残る試験へ修正した後、上記標準checkが成功しました。

#19は後片付けのSQL失敗/4096件超過を注入し、削除確定を失敗へ戻さないこと、5000件の過去generationが候補を膨らませないこと、閉じた一覧・同一対象の重複・変更キー・画像失敗通知を回帰試験で確認。実debug binaryの40行×130列macOS PTYでも、取消し・背景削除・親だけで子保持・明示子孫削除・現在会話削除後の編集可能な新規下書き、の5項目が成功しました。

#20〜#22はsource内にRAG DBを置く実CLI確認10項目が成功。複数globの永続化/解除、dot/self DB/unsupportedの除外、dry-run無書込み/無API、keyword索引、hybridのdegraded成功、時刻/不足量、削除検知を確認。独立RAG schema 1の読取り/dry-run無移行と初回writerのschema 2移行、failedと旧revision保持のstale、走査失敗時のremoved抑止、失敗一覧上限、準備済みhybrid、providerエラー/不正vector identityを成功へ変えないことも合成DB・ローカルHTTP mockで試験しました。外部モデルAPIは使用していません。

#23は抜粋0/3/512、Unicode、4096超過拒否、cursorの抜粋条件束縛、tombstoneのnull長、不正JSONでも0なら本文解析しないことを確認。固定50件の合成Page JSON（protocol envelopeを除く）は従来相当99,051 bytes（平均1,981 bytes/項目）から抜粋0で20,051 bytes（平均401 bytes/項目）、約80%減でした。provenance/selection/実行情報は保持し、50件は16KiBには収まりません。測定testは`compact_history_listing_size_is_measured_without_removing_provenance`、固定cwd・ID・本文で比較しています。

最終同梱docsはオフライン33 CLI確認・13 guides・3 categories・127 linksが成功。設定/owner/APIは不要です。差分gitleaksは検出0。Windows/LinuxのCI、会社proxy、実機Windows Terminalはこの時点で未実施です。既定データ/設定/稼働process/インストールbinaryは変更していません。追加された#24〜#30の実装と統合検証の後に0.1.6のpush・CI・公開へ進みます。


## 常用0.1.5の配置確認（2026-10-28）

公開済みmacOS ARM64 archiveのSHA-256 `1bb091acc97daf38182d16f52e4091d5dec6311013f2e26e4aa7e009a9f267cd`を再照合し、archiveから実行ファイルを読み出して常用`~/.local/bin/shellboy`へ原子的に配置しました。旧binaryはGit管理外へ保持。配置後の実行ファイルSHA-256は `3730862d1d6b5a5eb999ddfb7bbc5ea1b323099c6cbe932d92fc18a75c35da4c` で、archive内の値と一致しました。

一時cwd/HOME・存在しないconfig/data-dir・資格情報を継承しない環境で、配置後binaryのversion=0.1.5、help、offline Agent Guideのok:trueを確認し、fileやDBを作らないことも確認しました。既定の設定・保存データ・稼働processは変更していません。製品source・公開tag・配布物は変更せず、ローカル配置と結果記録だけのため全体テストは再実行しません。


## v0.1.5公開・配布物と検証記録

2026-10-28、tag `v0.1.5` / source `25d53bd` を[公開](https://github.com/tya5/shellboy/releases/tag/v0.1.5)しました。#16〜#18のレビュー追補と#19の一覧削除を含みます。[native CI 40604076661](https://github.com/tya5/shellboy/actions/runs/40604076661)は各71群、Windows 1,140 passed / 0 failed / 14 ignored、macOS 1,245 / 0 / 19、Linux 1,246 / 0 / 18。fmt・全target strict Clippyも3 OSで成功。Windows診断stepの重複実行は合算していません。

[配布workflow 40605371702](https://github.com/tya5/shellboy/actions/runs/40605371702)は3 OSのnative release build・tag/version/host照合・version/helpの起動確認・packaging、publishの全4 jobが成功しました。公開後、認証headerなしで全3 archiveとSHA256SUMSを取得し、全checksum・公開size・同梱MIT/README/設定例/ガイド、Windows PE x64・macOS Mach-O arm64・Linux ELF x64を確認しました。私的snapshotやローカル開発directoryは同梱していません。

| 配布物 | SHA-256 |
| --- | --- |
| `shellboy-v0.1.5-aarch64-apple-darwin.tar.gz` | `1bb091acc97daf38182d16f52e4091d5dec6311013f2e26e4aa7e009a9f267cd` |
| `shellboy-v0.1.5-x86_64-pc-windows-msvc.zip` | `97f0481bfeb88363989946afa72f655712bdaac968135de4fae828f897cf0574` |
| `shellboy-v0.1.5-x86_64-unknown-linux-gnu.tar.gz` | `99982c524d734996e8f2ec62d96bc7104a0dbb187344287b033489011a47d40c` |

取得したmacOS版は一時HOME/config/data・資格情報とproxyを継承しない環境でversion=0.1.5、help、offline Agent Guideが正常終了し、DB/endpointを作らないことを確認しました。#16〜#19の対応コメントを公開結果へ更新し、返却本文との一致を確認しています。Issueはレビュー用に開いたままにしています。

既定DB・設定・稼働process・インストール済み0.1.4は変更していません。Windows Terminalの対話実機、会社proxyでの切断率改善、実providerでの巨大入力は未検証です。旧tag・配布物は保持。公開後のcommitはstatus/acceptanceの結果記録だけで、製品・同梱guide・workflowは変更しないため、上記tagのCIを根拠に `[skip ci]` でpushします。以下の未公開・未実施の記述は作業当時の記録です。


## Issue #16〜#19: レビュー追補と会話一覧の削除（2026-10-28、未公開）

#16〜#18レビュー修正は`641da47`、#19は`92a875f`と分岐編集下書きの画像所有の追補`68e2f98`。version準備は`c3715ad`、広い一覧の密度を保つfooter修正は`31822c0`。macOS ARM64 / Rust 1.99.1で、一時DB・合成データのみを使いました。初回静的検査で入れ子ifを整理。初回の全体試験はlib 528 passed / 1 failed / 6 ignoredで、低い画面の会話一覧footerからEnter切替の案内が隠れる退行を検出しました。案内順を修正し、同内容の分岐をClippyに従って共通化しました。確認後にRunが始まるケースも、実Coreの削除拒否を通す試験へ補強しています。その後の結合試験で、広い一覧のfooterが2行になり従来の7行表示が6行へ減る退行を検出し、広い幅では案内を1行に収める修正を加えました。既存試験の表示件数の期待は緩めていません。

実binaryをmacOSの40行×130列PTYで起動し、Ctrl+D→Nで変更なし、Delete→Yで背景会話だけ削除、親だけの削除で子を保持、Space切替後の子孫削除、現在会話の削除後に一覧を閉じ新しい下書きへ入力、の5項目が成功しました。CLI照会で削除結果と残存会話を突き合わせ、正常終了も確認。最初のprobeは画面差分・OSC制御文字の除去不足で検証文字列を見落としたため、観測スクリプトを直して再確認しました。これを製品の失敗やWindows端末の実機成功へ読み替えません。外部モデルAPI要求は0件です。

分岐編集下書きの画像取得も元会話へ所有を関連付け、元会話の削除で回収できることを追加確認しました。TUI回帰は7 passed / 0 failed。画面assertは日本語のwide cell継続セルを空白として数えず、実端末の表示文字列へ揃えています。最終0.1.5 binaryのPTY 5項目も再成功。同梱docsのオフライン33 CLI確認・13 guides・3 categories・124 linksが成功し、設定・owner・モデルAPIを使わず検証しました。最終source `31822c0` の標準 `sh scripts/check.sh` は終了0。fmt・全target strict Clippy・71群1,245 passed / 0 failed / 19 ignoredで成功しました。staged差分と公開基点以降の追加履歴のgitleaksは検出0。既定DB・設定・利用中process・インストール済み0.1.4は変更しません。会社proxy・Windows Terminal実機・3 OS CIは現時点では未実施です。利用者の追加指示により、最終ローカル検証後にpush・CI・v0.1.5の公開へ進み、結果を追記します。


## Issue #16〜#18レビューの追補（2026-10-28、未公開）

コミット分割のMediumは判断記録へ理由を残して履歴を保持。共通の保護規則、mode別・prefix専用の正しい境界候補、現在依頼後の作業省略通知、元範囲の先頭IDによる復元、実際の添付除外だけの警告、縮小を採用しなかった理由の監査を修正しました。旧履歴の4文字/tokenの限界と、明示summaryの現在依頼の扱いもガイド・判断に記録しています。

対象確認はmacOS ARM64 / Rust 1.99.1で `cargo test --locked --lib compaction` 56 passed / 0 failed、`cargo test --locked --test response_retries` 18 passed / 0 failed / 1 ignored。実MessageSend後の古いsnapshot拒否、縮小不能からのcommit後復旧通知、context超過の非対象扱いも含みます。後続#19と統合後の全体標準checkは別途記録します。実proxy/Windows実機を成功へ読み替えません。


## Issue #16〜#18: 範囲編集と切断後の縮小（未公開）

2026-10-28、macOS ARM64 / Rust 1.99.1。#16〜#18の本文と22:18 UTCの追加コメントを確認し、途中範囲omitを含めて実装しました。構造移動は`5ee28ba`で独立させました。最初のコンパイル確認でimport漏れとSQL countのRust型を直し、Clippyの単一Range配列の表記も修正。初回の標準`sh scripts/check.sh`はfmt・全target strict Clippy・70群1,215 passed / 0 failed / 19 ignoredで成功しました。

一時DB/合成loopback HTTPで、現在の依頼を残した自動縮小、spillだけの達成、達成不能時の完全未変更、縮小後の再送成功・再失敗から復旧、同Turn/generationの一回制限、途中省略と後続保持の復元、添付excluded維持、GCの原文保持、selection/generation/停止・marker hashの遅着拒否、隠れた原文の要約とraw/cache保持、64k文字の完結group分割、operationの受付/同ID再送/downstreamを確認しました。

最終レビューで旧compactの連続受付のまとめ処理を維持し、復元は最新作成markerを選ぶよう修正しました。L,L,E,Lの受付を2/1/1で処理し、明示編集を越えて結合せず、取消し済みworkerはAPI要求なしで全pendingを失敗へ回収することを検証。隠れた原文の要約時のキャッシュ無効suffixは、展開した原文ではなく編集前のmarker経路で測ります。追加試験のSQL count型もi64へ揃え、最終source `e8153f6` の `sh scripts/check.sh` は終了0、fmt・全target strict Clippy・70群1,219 passed / 0 failed / 19 ignoredでした。旧規則/通常compact/overflow/stop/receiptの既存試験も含みます。

最終実行ファイルで `compact --help` に7個の新しいmode/endpoint flags、offline `docs get --id shellboy/history-and-search --limit-bytes 65536` のok:trueとomit/restore本文を確認。staged全差分と追加2commit（`7dfc96d..e8153f6`）のgitleaksは検出0。処理中・復旧枠の縮小表示、同generationの数値だけの投影、不正/巨大JSON拒否も試験済みです。実機のない環境をこの結果へ合算しません。

既定DB・設定・稼働process・インストール済み0.1.4は変更していません。会社proxy、15万token超の実会話、Windows実機の端末操作、実proxyの切断率改善は未実施です。新規table/worker/queue/event/依存はありません。省略元の要約は一つのmarkerの元全体に限り、部分指定は正しい全体境界へ案内して拒否します。添付は原文復元だけでは再送対象に戻しません。push/releaseは今回の対象外です。


更新: 2026-10-27。最新のv0.1.4検証は以下の節を参照してください。初版・先行commitの結果は当時の記録として残します。

## v0.1.4公開・配布物とローカル更新

2026-10-27、tag `v0.1.4` / source `60847e3` を [公開](https://github.com/tya5/shellboy/releases/tag/v0.1.4) しました。製品変更は `2387144` まで、`30d48d5` と `60847e3` はfixture・CI・記録の変更です。[最終native CI 40516537195](https://github.com/tya5/shellboy/actions/runs/40516537195) のTests stepは各70群、macOS 1,179 passed / 0 failed / 19 ignored、Linux 1,180 / 0 / 18、Windows 1,074 / 0 / 14でした。別stepで再実行したWindows診断は二重計上しません。fmt/strict Clippyも3 OSで成功。対象を減らさず、Windowsは独立fixture同時数を2としました。

[配布workflow 40518207186](https://github.com/tya5/shellboy/actions/runs/40518207186) は3 OSのnative release build、help/version、packaging、checksum、公開の全jobが成功しました。Latest releaseもv0.1.4です。3 archiveとSHA256SUMSを認証headerなしのcurlで取得し、全checksum一致・MIT/README/config/同梱ガイド・Windows PE x64 / Linux ELF x64 / macOS Mach-O arm64を確認しました。SHA-256は次のとおりです。

| archive | SHA-256 |
|---|---|
| `shellboy-v0.1.4-x86_64-pc-windows-msvc.zip` | `851e4f3f495f8dc0ef434a3a7c95a841b43e0780899634983d9db33f247784d8` |
| `shellboy-v0.1.4-aarch64-apple-darwin.tar.gz` | `940db94a34644f3ee2964a6fe6739ffc12241b1c4f59fbf2b2e8dd859bf987ab` |
| `shellboy-v0.1.4-x86_64-unknown-linux-gnu.tar.gz` | `fbc3e6edda422430e87db6ec0239fe820578c8f739f2fd20fa3b47d0911ef3a1` |

公開macOS binaryを実行しversion=0.1.4、help正常終了、docs getの設定ガイドがok:trueかつsession_headerを含むことを確認しました。旧binaryをGit管理外へ退避し、同directory内の一時fileから `~/.local/bin/shellboy` へ原子的に置換しました。配置後SHA-256は `c014c22c4c0b9f09abd57dbbb90f576e5772dd71da48c5e2d662440df76723d4` で配布binaryと一致し、version/helpを再確認しました。設定・既定DB・利用中ownerは変更していません。実行中processには再起動が必要です。

Windows対話端末・会社proxy・GUIでのベル/再描画・15万token超での切断率低下は未検証で、native CIや合成probeをその実機確認へ読み替えません。#4・#9〜#15の8件へ対応内容・最終CI・公開版の結果をコメントし、再取得で本文一致を確認しました（[#15の対応記録](https://github.com/tya5/shellboy/issues/15#issuecomment-6444359131)）。旧tag・配布物は保持しています。公開後の追記はstatus/acceptanceの結果記録だけで、製品・同梱guide・workflowを変更しないため、tagの上記native CIを根拠とし記録更新だけでは再実行しません。

## v0.1.4: Issue #15・追加レビューの検証

2026-10-27、macOS ARM64 / Rust 1.99.1。利用者が指定した#4/#9/#10/#11/#13/#14のレビュア指摘14件と#15を対象に、実装・文書・回帰試験を追加しました。最初の標準checkはstrict Clippy成功、単体484 passed / 1 failed / 6 ignoredでした。失敗は追加したCtrl+L試験が日本語のwide cell継続セルまで文字列化したためで、表示に合わせてUnicode幅で走査する試験へ直しました。製品の再描画処理をその失敗に合わせて変更していません。

並行レビューで使用量SQLのwindow処理に巨大usageを含める問題を見つけ、IDだけを順位付けしてから64KiB制限付きで本文へjoinする構成へ修正しました。SSE後処理中の取消しでも受信済み推論・本文・完了item・最終rawを保全し、最終rawと異なる途中deltaを含む取消し試験で確認します。最終 `sh scripts/check.sh` は終了0。fmt・全target strict Clippy・70群1,179 passed / 0 failed / 19 ignoredが成功しました。SSEの直接2要求/Control会話2Turnとも1 TCP、後続本文の停滞・巨大末尾・取消しでの上限と受信証跡保持、Thread/子/fork/要約/再起動後retryのID、設定独立切替を含みます。履歴全90commitと今回staged差分のgitleaks検査は検出0。Windows対話端末・会社proxy・大contextのEOF低減は未検証です。初回の [CI 40511343475](https://github.com/tya5/shellboy/actions/runs/40511343475) はLinux 1,180 passed / 0 failed / 18 ignored、macOS 1,179 / 0 / 19で成功、Windowsは1,073 / 1 / 14でした（いずれもTests stepのみ、別stepの重複試験は合算しない）。失敗は既存storage_checkpointのidle checkpoint観測待ち1件です。tracer登録前に処理される競合と、待つだけでは新しいidle機会が来ない試験構造を修正し、登録と更新を同じDB jobへまとめました。更新直後の境界を意図的にeligibleにし、read jobを逐次投入して実際のattemptを観測、actor barrierで後処理完了を同期します。製品のcheckpoint処理・間隔・保存契約は変更していません。修正後のfmt・全target strict Clippy・storage_checkpoint 3 passedは成功。先の70群結果とこの試験だけの確認を区別し、[次のCI 40513664128](https://github.com/tya5/shellboy/actions/runs/40513664128) ではcheckpoint試験はWindowsでも成功しましたが、既存management_scope試験のfrontend終了待ちが10秒でtimeoutしました。保存結果・閉じた画面への遅着拒否のassertは通過後のcleanupです。Windows lib全体は100.72秒と初回より遅く、shutdown_graceは完了期限ではありません。12か所のfixture終了待ちを、更新排出とJoinHandleの直接awaitを行う共通helperへ整理し、busy-pollを除去、失敗時に最後のShutdownProgressを表示します。Windows watchdog30秒・その他15秒で強制終了を使わず、製品のshutdownと猶予の試験は変更しません。Windows CIは独立DB fixtureの同時実行を2件に制限し、試験内の並行処理・対象件数・assertは維持します。最終helper（Windows30秒/その他15秒）のfrontend::control_testsは19 passed / 0 failed（472 filtered out）、fmt・全target strict Clippyが成功しました。対象外を成功数へ合算せず、最終3 OS CI・配布結果は確定後に追記します。

最終sourceから生成したunit test実行ファイルを使い、既存ローカルLiteLLMのgpt-5.6-lunaへopt-in合成probeを正確に4要求送信しました（別枠1 passed）。同じ合成入力、各最大出力512・effort low・90秒上限・store:false、API自動再送なし。入力23,267 tokens、header無効の初回/2回目はcached_tokens=0/23,040、header有効も0/23,040（約99.0%）でした。所要時間は順に2984/2600/1374/1507msです。無効でもhitしているため、header単体の因果効果や速度改善は主張しません。本文prompt_cache_keyはこのprobeでは既定false、on/off独立性はmockで検証します。利用者の会話・既定DB・15万token超の負荷・会社proxyを使った検証ではありません。#15に既存の利用者による17.6k入力の報告もありますが、本測定とは別の証拠です。

## ローカル配置の確認（2026-10-27）

利用者の明示指示により、source `90cf354`の検証済みdebug binaryを`~/.local/bin/shellboy`へ配置しました。SHA-256は`6e56157fd7857749fe86dcb39660368e7ecaade15d8819e7de2eaf9bbe4fa38e`で、直前の全体check・PTY確認に使った実行ファイルと一致します。旧版をGit管理外へ保存し、同一directoryの一時fileから原子的に置換しました。

配置後の`--version`は0.1.3、`--help`は正常終了、`docs get --id shellboy/configuration --limit-bytes 200`は有効JSONかつok:trueでした。shellからの短い実行名も同じ配置先へ解決しました。リリースの版番号は変更しておらず、既定config/DBや起動中processを変更していません。今回の差分は配置記録だけで、製品sourceの全体testは前節の結果を参照します。push/releaseは行っていません。

## Issue #11〜#14: 接続再利用後の最終検証（未リリース）

2026-10-27、macOS ARM64 / Rust 1.99.1。#11/#12は`1a1ab57`、#13は`1bcc19a`へ分け、#14の接続再利用を本節と同じcommitへまとめます。既定データ・設定・利用中ownerは変更せず、以下の保存/端末確認は一時DBと合成入力だけで行いました。

- 最終 `sh scripts/check.sh` は終了0。fmt・全target strict Clippy・70群1,164 passed / 0 failed / 18 ignoredが成功しました。最初の標準checkはruntimeの5件が失敗しました。いずれも途中EOF/停滞後の即時復旧を前提とする手動復旧fixtureで、新既定では再試行中だったためです。新しい既定の対象判定は変更せず、これらのfixtureへresponse_retry_partial=falseを明示して全targetを再実行しました。新既定/optout/待機/途中tool非実行はresponse_retriesが引き続き検証します。
- client単体では、catalog→embedding→JSON Responsesを取得する3要求が1 TCP、Control経由のcatalog2要求も1 TCPでした。別profileのURL/header/TLS/期限設定の分離、profile初期化失敗の局所化、サーバーがConnection: closeを返した後の新規接続も確認しました。TLS/期限の分離試験自体は設定値とHTTP接続先の確認であり、2つのHTTPS profileを同時に実行する試験ではありません。実際のTLS/期限の振舞いは既存model_tls/http_deadlines回帰と区別します。
- 別process・current-thread runtimeの限定試験で、同じclient/1 TCPを使った次要求へ新しい環境変数のAuthorization値が反映されました。親test processの資格情報は変更していません。資格情報子試験は親試験内で実行され、別の成功数として加算しません。
- 最終debug binary（SHA-256 `6e56157fd7857749fe86dcb39660368e7ecaade15d8819e7de2eaf9bbe4fa38e`）のmacOS PTYで、HTTP1.1のkeep-aliveを通知しながら初回応答後にTCPを閉じるloopback mockを確認。1回のshell出力を次入力で受け取り、同じTurnの2要求/2 TCPで正常回答し終了0でした。これは予告のない切断後に新規接続できた確認で、必ずstale socketへ書き込むraceを強制した証拠ではありません。
- 最終sourceの実時間outage試験も既定値で明示実行し、61秒のHTTP503障害を越えて63.18秒で成功しました（別枠1 passed、標準ignoredの実行）。外部proxyの障害を発生させたものではありません。
- ローカルLiteLLM `127.0.0.1:4000/v1` / `gpt-5.6-luna` へ合成の短い応答を4要求だけ送るopt-in probeを実行し成功（別枠1 passed）。要求ごとにclient生成した2標本は1485/1358ms、共有した2標本は1440/1466msでした。各最大出力512・45秒上限・store:false。計測はclient取得後から応答完了までで、client生成費用は含みません。4標本では速度向上を確認できず、loopbackでのモデル生成時間をTCP/TLS handshakeの効果と読み替えません。利用者履歴や実会話は送信していません。

最終binaryのベルもPTYで再確認し、起動時0、有効時は復旧でBEL1、無効時0、両方正常終了でした。fmt/diffと文書相対リンク485件（欠落0）は成功。差分の秘密情報検査をcommit前に実施します。Windows/Linux native CI・会社proxy、端末GUIの実音/点滅・マルチプレクサでの体感は未実施です。public releaseとインストール済みbinaryはv0.1.3のままです。push/releaseは行いません。

## Issue #13: HTTP処理の構造整理（未リリース）

2026-10-27、macOS ARM64 / Rust 1.99.1、変更前HEAD `1a1ab57`。#11/#12の動作変更から分け、HTTP層に散らばった再送許可を受信事実へ移し、Driverのclassify_retryへ集約しました。Error.kindやDB保存形式、client生成時点は変更していません。

- `cargo test --locked --lib --test config --test model --test model_http --test http_deadlines --test response_retries --test frontend_activity --test tui_recovery --no-fail-fast` は8群564 passed / 0 failed / 4 ignored。#11の対象試験を同じ動作で確認し、事実型への置換でHTTP試験のassertionを更新しています。新しいDriverの組合せ表試験と、完全なJSON文書のin_progress/incomplete等を通信中断として再送しない境界を追加しました。
- 指数待機・Retry-After・取消し、partial原文保全/非採用、元toolの未実行、metadataと生成出力、HTTP error bodyの期限、完成済みJSONの検証失敗、SSE terminal後の待機打切りは既存回帰で成功しました。既存の61秒outage試験はこのcommitでは再実行せず、#11の結果と区別します。
- 構造計測: http.rsの試験前の製品部分746→308行、response_attempt166→95行、HTTP側の再送許可生成4→0か所、Driverの対象判定はclassify_retryの1か所。新しいresponse.rs397行/body.rs163行を加えており、ファイル分割を総行数削減とは数えません。

最終all-target strict Clippyとfmt/diffは成功。変更差分の秘密情報検査をcommit前に実施します。新しいworker/queue/永続状態/依存、API要求、既定DB/設定の変更、push・release・インストール済みbinary更新はありません。Windows/Linux native CI・会社proxy実機は未実施です。

## Issue #11/#12: 連続失敗の再試行と端末ベル（未リリース）

2026-10-27、macOS ARM64 / Rust 1.99.1、変更前HEAD `09feebe` から本節と同じcommitの変更です。合成fixtureと一時DB・loopback HTTPを使い、既定の利用者データ・設定を変更していません。

- `cargo test --locked --lib --test config --test model --test model_http --test http_deadlines --test response_retries --test frontend_activity --test tui_recovery --no-fail-fast` の対象8群は562 passed / 0 failed / 4 ignored（下記の再実行を含み、重複計上なし）。初回は新規bell試験のDuration import漏れでcompile失敗。修正後は、tool周期を2→3へ増やしたfixtureのspill数期待が旧1のままで1件失敗し、最新を除く旧group2件という実際の対象に合わせて期待を2へ直しました。製品コードは変更せず、response_retries最終13 passed / 0 failed / 1 ignoredを確認しました。
- 連続成功を挟んだ予算リセット、context圧縮だけではリセットしないこと、上限/0、metadata/partial EOF・切断・停滞timeout、partial optout、Retry-Afterの指定待機と600秒超の保留、停止・終了による待機取消しを検証。partial監査nodeは失敗attemptと同時保存し、採用path・次入力への混入と途中toolの実行がないことを確認しました。
- ignoredの `default_retry_policy_survives_a_minute_long_proxy_outage` を明示実行し、既定予算と待機で61秒間のHTTP503障害を越え、63.15秒で正常完了（別枠1 passed）。外部APIや実利用proxyの障害を起こしたものではありません。
- 復旧CASの更新後だけcommit後通知すること、同じ状態/旧generation/停止では通知しないこと、明示再開後の再遷移、準備失敗、非選択/子会話、起動時非再配信を確認しました。UIのbyte backendではBELだけ1byte、2秒集約、設定false、下書き/選択/overlay不変を確認しました。
- 実debug binary（SHA-256 `c25972d458de15cbd83b89e1cab7c143b6ae321cebb62170a72ca87113601036`）をmacOS PTYで起動し、合成HTTP503再試行→400復旧を実行。起動時は無音、有効時はOSC外BEL1byte、無効時は0byte、両方とも要求2回/終了0でした。最初の補助手順は起動完了前に入力し要求0件だったため判定せず、F1表示を待つ手順で実行しました。

最終all-target strict Clippyとfmt/diffは成功。変更差分の秘密情報検査をcommit前に実施します。Windows/会社proxy・端末の実音/点滅・WezTermやtmux等での体感確認、全70群の標準testはこの段階では未実施です。新しいschema/永続状態/worker/queue/依存は追加せず、外部モデルへの要求、push・release・インストール済みbinary更新は行いません。

## Issue #10: 接続先が混在する履歴の再送（未リリース）

2026-10-27、macOS ARM64 / Rust 1.99.1、変更前HEAD `609b244` から本節と同じcommitの変更です。送信用projectionだけでmessage/function_callの直下idを除去し、保存JSON、call_id、phase/status、未知・ネストフィールド、同epoch reasoningを保持します。

- 最終 `cargo test --locked --lib --test replay_cache --test runtime_features --test runtime --test model --test model_http --no-fail-fast` は6群553 passed / 0 failed / 3 ignored。実Compactorによるspill生成→ReplayCache送信変換、保存spill/元nodeの不変、通常/wrapper/直接roleのprojection、同epoch reasoningとepoch切替、旧adapterのstale frame破棄を確認しました。先行4群513件は最終群に含むため重複計上しません。
- 最終all-target strict Clippyは成功。初回は追加テストの固定fixture配列をVecにした警告1件で失敗し、arrayへ直して再実行しました。製品コードは6群成功時から変更していません。最終replay_cache群の再実行も9 passed / 0 failedです（553件に重複加算しません）。fmt/diffと変更文書の相対リンク34件は成功。全70群の標準testとWindows/Linux native CIは未実施です。
- 既存DBを閉じて再オープン後にRunを開始し、mock HTTP400→復旧待ち→明示RunRetry→正常完了、保存済みJSON文字列の不変を確認しました。不正なmessage/function_call idが残ればmockが拒否します。自動HTTP400再試行は加えていません。
- ownerの正常終了・クラッシュ再起動は既存Runを停止する契約です。再起動を挟んだ同じRunへのretry成功は主張せず、同じThreadの保存履歴を再オープンした場合と、生存owner内のretryを確認します。
- `127.0.0.1:4000/v1/responses` の `gpt-5.6-luna` に合成データだけで2要求を送り、どちらもHTTP200/completed（約1.56秒・1.44秒）。実際の回答messageと合成function_call/resultのIDを送信copyから除いた再送が受理されました。この確認はPython製の最小HTTP probeであり、Rust製品のprojectionは別の回帰で検証します。store:false・非stream・最大出力512、ユーザー履歴/configは送信せず、shellを実行していません。proxyからreasoningが返らなかったため、実際のreasoning/暗号化本文の再送は未検証です。

Windows/会社Azure proxy、他モデル、reasoningやfunction_call_output固有IDのprovider互換は今回の成功に含めません。新schema/設定/worker/依存は追加せず、既定データ・owner・インストール済みbinaryは変更しません。push・releaseは行いません。

## Issue #4: 環境別の起動案内とPATH（未リリース）

2026-10-27、変更前HEAD `eab140b`、macOS ARM64 / Rust 1.99.1。今回の差分はガイド・判断記録・検証記録だけです。起動環境の案内はRustのshell adapterとcurrent_exeによるPATH追加に照合しました。

- `cargo test --locked --lib docs::tests` と同じfilterでガイド単体8 passed / 0 failed。最後の差分はmintty URLのfragment除去、未確認環境の表現限定、空白パス例の文言整合だけです。後続の最終 `cargo test --locked --test docs_cli --test docs_proxy --no-fail-fast` はdocs CLI3 passed / 0 failed、実API opt-in1 ignored。最初のfilter付きコマンドで統合群は0件だったため、最終はfilterなしで実行し、0件実行を成功件数に加算しません。
- 設定ガイドのTOMLコードblock3件をPython tomllibでparseし、PowerShell 7/Git Bashのliteral backslashを含む構文が有効なことを確認。配置先や実行ファイルの存在は各環境で設定する前提です。
- 実PATH確認は `eab140b` のdebug実binary（SHA-256 `47cf1aee9abe16c1508b7c946206bb1cb0521dc55f9bc020c01355f83834edfb`）を絶対パスでmacOS PTYへ起動。親PATHを `/usr/bin:/bin:/usr/sbin:/sbin` だけにし、モデル用Bashを `/bin/bash` に固定しました。loopback HTTP mockからshellを呼び、`command -v shellboy`が同じbinaryへ解決し、`shellboy --version`・設定ガイドgetが成功、markerを次のモデル要求が受け取り、mock合計2要求・TUI終了0でした。ガイドの文面変更後に同じ実PATH試験を繰り返してはいませんが、該当Rust処理は変更していません。
- fixtureのdata/configは一時領域で破棄し、既定の設定・DB・ownerは変更していません。モデル/API/embeddingの外部要求はありません。
- Windows/PowerShellのpipe・Job等のnative CIは公開済み版の記録を参照します。Windows Terminal/WezTerm/Git Bash/pwsh/mintty/WSLでの今回の対話実機確認は未実施。mintty公式のConPTY対応とGit for Windows公式のbin wrapper説明に照合し、一律に非対応とする提案は採用していません。

fmt/diff、文書相対リンク、差分の秘密情報検査をcommit前に確認します。今回push・release・ローカルbinaryの置換は行いません。


## Issue #9: 明示的な全画面再描画（未リリース）

2026-10-27、macOS ARM64 / Rust 1.99.1、変更前HEAD `7dc1726` から本節と同じcommitの差分を確認しました。最終 `cargo test --locked --lib --test ui --test tui_process --test terminal_links --test tui_shutdown --no-fail-fast` は5群549 passed / 0 failed / 3 ignoredです。

- TestBackendの描画面だけへ外部文字を書き、通常diffで残ること、Ctrl+Lの実描画経路で元bufferへ一致することを確認。composer/help/threads/details/operations/models/management/confirmation/selection/shutdownの各入力所有者で下書き・anchor・選択・overlay・notice・追従状態を保持します。
- 設定したsend/newlineへのCtrl+L割当が優先され、helpへ無効理由を表示します。Repeat100件をbool一つにまとめ、frame時刻前は描画せず、明示操作だけ選択固定中に描画します。KeyReleaseで予約しません。
- 実binary・macOS PTY・loopback HTTP mockで応答中の入力、完了、外部slaveへの直接文字出力、Ctrl+Lの画面消去、下書き/非追従anchorの再描画、正常終了を確認しました。初回はTerminal::clearの物理cursor照会待ちで失敗したため、固定Ratatuiの同一viewport resize経路へ修正し、全対象群を再実行して成功しました。
- HyperlinkBackendのclear/clear_region後にリンクなしのviewport全体を再描画し、古いOSC 8 URLを出さないことを確認しました。
- 最終all-target strict Clippy・fmt/diffは成功しました。Windows/Linux native CI、Windows Terminal/WezTerm/herdrのGUI視覚確認、実APIは未実施です。PTYの制御列確認をGUI端末の視覚的受入へ読み替えません。

文字幅不一致など元の画面ずれの根因は未特定で、周期的再描画やCore変更は加えていません。今回push・release・ローカルbinaryの入替えは行いません。


## EOF実装監査とSSE framing（未リリース）

2026-10-27、macOS ARM64 / Rust 1.99.1、公開済みv0.1.3から本節と同じcommitの変更を検証しました。報告元はWindows/v0.1.2であり、Windows実機・会社proxyの現象そのものは再現していません。v0.1.2〜v0.1.3で該当parserの終端判定は同じです。

- 修正前の `cargo test --locked --test model sse_framing_ -- --nocapture` は追加2件が失敗。BOM付き単一completedイベントは `EOF before response.completed`、LF deltaの後のCR単独終端は `EOF in partial SSE event` を再現しました。実障害の原因確定とは区別します。
- 修正後の `cargo test --locked --lib --test model --test model_http --test http_deadlines --test response_retries --test frontend_activity --test tui_recovery --no-fail-fast` は7群526 passed / 0 failed / 3 ignored。全byte splitとbyte単位のBOM/CR/LF/CRLF、UTF-8、複数data行、正常completed直後のHTTP close、終端不在/未完了での失敗・再送制限を確認しました。
- その後の変更は混在CRLF/LF・CR/CRLFの明示fixtureとガイド。最終の `cargo test --locked --lib --test model --test docs_cli --no-fail-fast` は3群486 passed / 0 failed / 3 ignored。単体461件・model22件は重複計上せず、先行5統合群43件とdocs CLI3件を合わせて8群529 passed / 0 failed / 3 ignoredです。製品のparserは先行7群成功時から変更していません。
- 最終sourceの `cargo clippy --locked --all-targets -- -D warnings` とfmt/diffが成功しました。文書相対リンク492件の欠落は0件。差分の秘密情報検査をcommit前に実施します。
- EOF診断は受信byte数・解析JSON数・item done数・DONE marker数・残留byte数・固定のevent分類だけです。合成の本文/type値をエラーへ出さないことをテストしました。通常diagnostic logへエラー全文は追加せず、既存のattempt error保存/受信原文経路を利用します。

HTTP受信はchunkを解析後に次を読む単一loopで、EOF追い越しやWindows専用parserは見つかりませんでした。SSEのevent名だけ、DONEだけ、空行未到達のJSONをcompletedへ昇格する変更は行っていません。通常のcreated先行streamならBOMだけでは頻発を説明できず、会社環境での原因は未確定です。全70群の標準test、Windows/Linux native CI、実モデルへの追加要求は未実施。push・release・インストール済みbinaryの変更は行いません。


## v0.1.3公開時の最終検証

2026-10-27、tag `v0.1.3` / commit `bbb9758d8cee85a6a1cc43dfc9e9015508f6f95c` で検証しました。下記は途中の変更ごとの結果を置き換える最終sourceの結果です。後続の公開記録commitは文書だけを更新します。

- macOS ARM64 / Rust 1.99.1の `sh scripts/check.sh` は終了0。fmt・strict all-target Clippy・70群の1,127 passed / 0 failed / 15 ignoredが成功しました。各test executableの初回起動待ちが長いため、別途 `--list` の読み取り専用列挙を8並列で実施しました。列挙結果は成功件数へ加算していません。ローカル試験の完了待ちの間にmainをpushしてCIも並行実施し、両方の成功後にtagをpushしました。
- [CI 40482476917](https://github.com/tya5/shellboy/actions/runs/40482476917) は3 OS成功。all-target試験はWindows 1,022 passed / 0 failed / 10 ignored、macOS 1,127 / 0 / 15、Linux 1,128 / 0 / 14。Windowsの独立したoverflow診断1件も成功し、all-targetの件数へ二重計上しません。
- [Release 40484109212](https://github.com/tya5/shellboy/actions/runs/40484109212) はnativeのWindows x64・macOS ARM64・Linux x64でlocked release buildとversion/help起動を確認し、3 archiveとSHA256SUMSを公開しました。
- 公開URLから認証なしで4 assetを取得し、3 archiveのSHA-256を照合しました。Windows ZIPの整合性と、各archiveの実行ファイル・MIT LICENSE・README・設定例・利用/Agentガイドの同梱を確認しました。非公開snapshot・個人cacheの同梱はありません。
- 公開macOS binaryのversion/helpが成功し、ローカルの `~/.local/bin/shellboy` へ原子的に配置しました。配布版と配置版のSHA-256一致、配置後の `shellboy 0.1.3` を確認しました。旧binaryはGit管理外へ退避し、利用者の設定・既定DB・利用中ownerを変更していません。
- 公開source時点の全履歴81 commitのgitleaks検査は検出0件でした。公開記録commitの差分と全履歴も検査します。

DB schemaはv0.1.2と同じv9でmigration追加はありません。既存設定は新項目を省略でき、CLI・保存先も変更していません。旧版へ戻す場合、新しい接続設定keyを設定ファイルから除く必要があります。実会社proxy/Windows対話端末や実モデルへの追加課金を伴う確認は行っていません。600秒の無受信既定値は暫定であり、company proxyでの測定保証ではありません。


## Thread一覧の状態色（未リリース）

2026-10-27、macOS ARM64 / Rust 1.99.1、変更前HEAD `029c42a` から本節と同じcommitの `src/ui/threads.rs` / `src/ui/theme.rs` の表示差分を確認しました。`cargo test --locked --lib ui::threads::tests` は13 passed / 0 failed。実TestBackendの120列/24列で既知11状態と未知状態のタイトル色を検証し、選択背景を残したまま完了の緑を保持すること、同IDの再取得で復旧待ちの赤へ変わることを確認しました。既存の森林・絞込み・page/世代・狭幅表示の回帰も同じ対象群に含みます。

最終sourceの `cargo clippy --locked --lib -- -D warnings`、fmt/diffは成功しました。差分の秘密情報検査は検出0件です。

一覧の取得済み状態の描画だけを変更し、追加の取得・監視や保存処理は加えていません。全体テスト、今回差分のWindows/Linux native CI、実端末GUIでの配色確認は未実施です。利用者DB・設定・インストール済みbinaryは変更していません。push・releaseは行っていません。

## Issue #6: 解決後の受信記録表示（未リリース）

2026-10-27、macOS ARM64 / Rust 1.99.1、変更前HEAD `3852333` から本節と同じcommitの表示差分で確認しました。`cargo test --locked --lib --test frontend --test frontend_activity --test tui_recovery --test ui --test ui_scroll_refresh --no-fail-fast` の統合5群111件が成功し、その後のfixture/旧文言期待値の修正後に `cargo test --locked --lib` の460 passed / 0 failed / 3 ignoredが成功しました。合計6群571件、重複実行は加算しません。最後の変更は試験fixtureのみで、成功した統合試験から製品コードは変わっていません。

- 元Turnのrecovery_wait→running→recovery_wait→stopped/completedの各保存状態で、previewとF6本文windowの分類を確認しました。DataOwnerを終了・再起動しても完了後は通常通知となり、監査payload・attempt error JSON・採用pathを変更しないことを検証しました。
- 同じroot_revisionの再読でも、スクロール固定中の色を注意→通常→注意→通常へ更新。本文窓・offset100・reasoning・anchorを保持し、再描画と実TestBackendの見出し色・本文表示を検証しました。通常Event省略groupへ受信本文を隠しません。
- 既存の空本文非表示、過去35件の32件ページング、source IDと原文cursor、同Turn配置、遅着・窓revision・スクロールの回帰も成功しました。
- 一覧は同Turnの割当receiptから元依頼を取得し、別Turnの依頼やThread件名へ取り違えません。SQL80字制限、35件/2page、ローカル時刻、状態分類、制御文字の正規化を検証しました。

最終sourceのall-target strict Clippy、fmt/diffは成功しました。差分の秘密情報検査は検出0件、文書の相対リンク500件は欠落0件です。

今回70群の標準check全体は再実行していません。先行#7実装の全体結果は下記と区別します。実provider/会社proxy、実端末GUIのキャプチャ、Windows/Linuxの今回sourceでのnative CIは未実施です。利用者の設定・保存データ・利用中owner・インストール済みbinaryは変更していません。push・release・Issueクローズも行っていません。

## Issue #7: 未受信時の有限再試行とIssue #8の統合（未リリース）

2026-10-27、macOS ARM64 / Rust 1.99.1で実施しました。実装commit `3569524` の `sh scripts/check.sh` は終了0、fmt・strict all-target Clippy・70群の1,120 passed / 0 failed / 15 ignoredです。先行対象9群535件も成功しましたが標準結果へ二重計上しません。

| 確認対象 | 実施と結果 |
|---|---|
| 対象HTTPと待機 | 実Controlとloopback HTTP mockで429/500/502/503/504の本文受信後エラーから回復。秒・HTTP-dateのRetry-Afterを接続別10ms上限で制限。HTTP client単独は依然一要求一POST |
| 回数と停止 | 設定0/2の正確な要求数、上限到達の復旧待ちと保存回数、30秒待機中のRun停止/owner終了で追加要求なしを検証 |
| 受信の境界 | headers前切断・本文0bytes切断・空SSEの正常EOFは対象。1byte、comment、推論、tool引数、平文、JSON断片の受信後は再送しない。未完成toolの実行0件 |
| #8との統合 | 本文未受信の停滞timeoutを再送しない。503エラー本文が途中停止した場合もtimeout/status503/正しい接続設定keyを保ち、再送しない。既存HTTP期限6試験も成功 |
| 予算共有 | 503→tool成功→503→tool成功→明示context超過/spill→503の6要求で、shell/result各2件、spill1件、generation不変、再試行予算2/2のまま復旧待ち。成功/圧縮で補充しない |
| 保存と表示 | 失敗attemptに予約回数・上限・待機・重複課金可能性を保存。TUIの通常色の回数表示、成功後解除、最新同generationへの限定、#8受信時計の切替を検証 |
| 設定と従来復旧 | 既定2/30000ms、範囲0〜5と1〜300000ms、負数/型/上限拒否。明示復旧fixtureは回数0とし、添付・RunRetry・TUI復旧の従来契約を維持 |

全体check後の差分は `src/frontend/activity.rs` の復旧理由の表示投影だけです。回数付きの上限到達診断でも既知のモデル要求段階を示し、保存済み回数から構成した文全体との完全一致を条件にします。metadata欠落・不正値・不一致・古いgeneration・状態不一致は段階不明を保ち、元JSONを変更しません。`cargo test --locked --lib --test frontend_activity --test tui_recovery --test response_retries --no-fail-fast` は474 passed / 0 failed / 3 ignored（455+7+2+10）でした。最終sourceの `cargo clippy --locked --all-targets -- -D warnings`、fmt/diffも成功しました。この小さな表示差分後に70群全体は再実行しておらず、先行実装の標準結果とは区別します。

最終差分の秘密情報検査は検出0件、公開文書の相対リンク499件は欠落0件です。先行公開commit `13b96a1` の [native CI](https://github.com/tya5/shellboy/actions/runs/40449915241) は3 OS成功ですが、今回#7のnative検証には読み替えません。今回は合成入力・一時DB・loopback mockだけで、実provider/会社proxy、Windows/Linuxの今回sourceでのnative CIは未実施です。設定・利用者DB・利用中owner・インストール済みbinaryは変更していません。push・release・Issueクローズは行っていません。

## 公開後のWindows CI起動取消し試験（未リリース）

対象は本節と同じcommitの `src/frontend/startup.rs`（変更前のローカルHEAD `41baf46`）、macOS ARM64 / Rust 1.99.1です。[公開CI 40420705214](https://github.com/tya5/shellboy/actions/runs/40420705214) は文書のみの `211750e` でmacOS/Linux成功、Windowsの `cancellation_during_migration_preparation_keeps_lock_until_writer_finishes` だけが `SaveFailed / SQLite: database is locked` で失敗しました。先行v0.1.2の3 OS成功とは区別します。

- 原因条件の再現：旧試験で外部writerの解除前に一時的に2.3秒待つと、同じエラーで意図した失敗（終了101、2.33秒）になりました。この診断用遅延は除去済みです。製品の2秒busy timeoutを越す試験側競合を確認しましたが、Windowsでの実際のscheduler待ち時間は測定していません。
- 修正後の `cargo test --locked --lib frontend::startup::tests -- --nocapture`：3 passed / 0 failed。Database準備時の同期取消し、実移行、終了とowner解放、endpoint未公開、失敗時rollback、未受取Readyの終了を確認しました。
- 同じlibtest binaryを4プロセス並列・各 `--test-threads=3` で20回実行：20回とも3 passed / 0 failed。独立した60試験が増えたとは数えません。
- `cargo test --locked --test storage --test app_ipc --test tui_process`：24 passed / 0 failed / 0 ignored。受付済みwriterが全呼出し元drop後もlockを保持する既存storage試験、移行の原子性、実IPC、local mockに接続する実TUI processを含みます。

最終sourceの `cargo clippy --locked --all-targets -- -D warnings`、`cargo fmt --all -- --check`、`git diff --check` は成功しました。staged秘密情報検査は検出0件です。

push前に `305e088` で `sh scripts/check.sh` を再実行し、終了0、fmt・strict all-target Clippy・全69群の1,103 passed / 0 failed / 15 ignoredを確認しました。Windows/Linux native CIの今回sourceでの結果、release・Issue #3のクローズは本記録時点では未確認・未実施です。利用者の保存データ、設定、実行中owner、インストール済みbinaryは変更していません。

## Issue #8: HTTP期限・取消し・受信経過（未リリース）

2026-10-27、macOS ARM64 / Rust 1.99.1で実施しました。`6aeac45` の `sh scripts/check.sh` は終了0、fmt・strict all-target Clippy・69群の1,102 passed / 0 failed / 15 ignoredです。先行の対象テスト8群576件も成功しましたが、標準結果へ二重計上しません。

その後の `32e3359` は `src/model/http.rs` だけの差分です。HTTPエラー本文の受信も非永続の活動観測へ渡す補強とネットワーク回帰1件を加えました。`cargo test --locked --lib --test model_http --test http_deadlines` は473 passed / 0 failed / 3 ignored、最終 `cargo clippy --locked --all-targets -- -D warnings` とfmtも成功しました。この小さいHTTP差分後に69群全体は再実行していません。最終コードの検証範囲と、標準check対象を区別します。

| 確認対象 | 実施と結果 |
|---|---|
| ヘッダー・空本文・部分本文・エラー本文の停滞 | 接続を維持するlocal TCP mockで期限切れを検証。kind timeout、header/body、経過ms、正しい接続設定keyを保持。401/503の既知statusも失わない |
| 長い正常stream・無効化・接続別設定 | heartbeatが続くstreamは全体/idle設定より長くても完了。0では取消しまで待機。別clientの期限へ影響しない。モデル一覧は設定と20秒の短い方 |
| 索引 | `stalled_embeddings_retry_then_pause_and_manual_retry_restores_pending_work`：期限切れ→有限retry→pause→明示retry→次の入力も採用 |
| 検索の取消し | caller tokenとowner停止に加え、`history_search_ipc_disconnect_closes_embedding_http_and_next_observation_succeeds`で実LocalServer/IPC切断→60秒を待たずHTTP閉鎖→次の検索成功→receipt増加なし |
| 会話の保全 | `stalled_stream_enters_durable_recovery_and_preserves_received_text_without_replay`：実mock streamの部分受信後に停止、本文・timeout診断を保存して復旧待ち、追加要求・shellなし |
| 活動表示 | 単調時刻を使う閾値、再受信、終端、Thread/generation/attemptの遅着拒否、履歴layout不変を自動確認。HTTPエラー本文の各受信も観測通知として到達し、assistant本文を作らない |
| 設定 | 既定・接続別override・0・min1000、負値/不正型/範囲外拒否、Debugのredactを確認 |

指定の実proxyへ合成入力・high effortで1要求を送りましたが、HTTP400、header待機約0.893秒で拒否されました。正常streamの最長無受信時間は測定できておらず、600秒の既定を実測保証したとは扱いません。測定は本文・資格情報を保存せず、再試行・fallbackは行いませんでした。実provider互換、会社proxy、Windows/Linuxの今回sourceでのnative CI、実端末で30秒待つ表示確認は未実施です。

最終ビルド `32e3359` の同梱docsは、空cwd・環境変数なし・設定なし・owner/APIなしで33 CLI操作、13ガイド・3カテゴリ・117同梱リンクが成功しました。状態ファイルは作成しません。staged差分と全履歴の秘密情報検査は検出0件、公開文書の相対リンク493件も欠落0件です。下記のv0.1.2 CI/配布成功は当時のsourceの記録であり、今回の未リリースsourceの3 OS合格には読み替えません。

## v0.1.2の標準チェックとnative CI

対象は `77da7e3`（製品修正 `d3cfa9b` にREADMEのみを追加）です。macOS ARM64 / Rust 1.99.1で `sh scripts/check.sh` が終了0となり、fmt・strict all-target Clippy・全68群の1,083 passed / 0 failed / 15 ignoredを確認しました。標準チェック完了後にpushしました。

[3 OSのnative CI](https://github.com/tya5/shellboy/actions/runs/40418072576)もfmt・Clippy・全68群が成功しました。

| OS | passed | failed | ignored |
|---|---:|---:|---:|
| Windows x64 | 979 | 0 | 10 |
| macOS ARM64 | 1083 | 0 | 15 |
| Ubuntu x64 | 1084 | 0 | 14 |

Windowsのoverflow単独試験は別枠で成功し、上表へ二重計上していません。Issue #3のreadfree・期限切れ・照会統合、Quit受付後の起動抑止、macOS一時領域と管理画面の表示回帰を含むsourceです。

`d2d53de` のCI失敗は、readfree契約に対する古い期待値と、管理画面の補完情報・配列の`items`が欠ける製品の退行に分けて修正しました。読取りの`request_operation_id`は保存receiptが存在しないため表示しない仕様を維持し、mutation側の表示は残しています。先行失敗を今回の成功でなかったことにはしません。

一時DB・固定HTTP応答・合成データによる検証です。会社proxy・任意provider・Windowsの実IME/GUI・本物のtmpfiles経年清掃は再検証していません。既定の利用者DBを開く、移行する、ownerを停止する操作は行っていません。

## v0.1.2の配布とローカル更新

公開tag `v0.1.2` は `77da7e3` を指します。[配布workflow](https://github.com/tya5/shellboy/actions/runs/40419581339)でWindows x64・macOS ARM64・Linux x64のrelease buildと各OS上のhelp/version確認が成功し、[Release](https://github.com/tya5/shellboy/releases/tag/v0.1.2)を公開しました。全archiveとSHA256SUMSを認証なしの公開URLから取得し、HTTP 200、checksum一致、実行形式（PE AMD64 / Mach-O ARM64 / ELF x64）、README・MIT License・設定例・公開docsの同梱と、私的資料を含まないことを確認しました。

| 配布物 | bytes | SHA-256 |
|---|---:|---|
| Windows x64 ZIP | 9582492 | `e9073ae4861901a66d22b5991c50931f552dda7ee3f43228b553eb33987c7533` |
| macOS ARM64 tar.gz | 9171993 | `9d48f1c782bfdde030f07306fbfed811cf9e264ff2d8c7a1824880dc276f4a99` |
| Linux x64 tar.gz | 9916360 | `834a5d10785b32950a98b2f14be8a64aff67a4a366fda826319db2929af0f2a0` |

公開macOSバイナリをローカルへ原子的に配置し、配布版とのSHA-256一致、`shellboy --version`の0.1.2、helpの成功を確認しました。旧バイナリはローカルに退避しました。既定DBや設定を開く操作、実行中ownerの停止は行っていません。新バイナリは次回起動から使われます。

公開バイナリの同梱docsも、空cwd・環境変数なし・設定なし・owner/APIなしで33 CLI確認、13 guide・3 category・117同梱リンクが成功しました。バイナリSHA-256は `dfd87fc0cfb622f66459c0fe45f52ab7d66228758bc91f02ff1e314746dbd4d6` です。

schema v9へ更新したDBはv0.1.1で開けません。ロールバックは更新前の整合backupを別data-dirへ復元する方法を案内し、user_versionの手動引下げは勧めません。配布後の完了記録は文書のみの変更で、検証済みtagのコード・同梱guide・依存・workflowを変更していません。

## 初版のローカル標準チェック

更新: 2026-10-26。macOS / aarch64、固定Rust 1.99.1で、改名後の公開用ディレクトリから実施しました。この表のローカル標準検証対象は公開Gitの `8de8699` です。後続のプラットフォーム修正とGitHub CIは下記の別記録で区別します。非公開snapshot・過去検証asset・作業台帳を置かない構成を使っています。

| 確認 | 結果 | 手順・対象 |
|---|---|---|
| 固定依存でのビルドとCLI名 | 成功 | 全targetをビルド。実binaryの `shellboy --help` と `shellboy --version`（0.1.0）を確認 |
| fmt・全target Clippy・テスト | 成功 | `sh scripts/check.sh`。67テスト群、982 passed / 0 failed / 15 ignored。修正後の通し実行は約7分 |
| オフライン同梱ガイド | 成功 | `scripts/check-docs.py`、33 CLI確認、13 guide・3 category、同梱リンク115件。空cwd・環境変数なし・存在しない設定・owner/API不要、状態ファイルの作成なし |
| 新しい既定保存先・環境変数 | 成功 | config / CLI / runtime試験。新しい名前・OS既定path・保存先解決を確認。旧名・旧データ形式への互換は対象外 |
| 一時owner・CLI・正常終了 | 成功 | cli_process / runtime / tui_process試験。IPC接続、同ID再送、実shellからのCLI呼出し、PTYでの入力・固定HTTP応答・終了を確認 |
| TUI描画・スクロール | 自動試験成功 | TestBackendと自動PTY。実IME・OS clipboard・各端末GUIの再確認は今回未実施 |
| 実provider互換・意味検索の品質 | 今回未実施 | 通常試験はloopback固定応答・固定vector等。実API/性能/実環境のignored試験を合格数へ含めない |
| 公開用checkoutの独立性 | 成功 | 公開対象320ファイルのみで上記build/test。literal include 63件の欠落なし、旧名称残存なし、公開文書の相対リンク欠落なし |
| 公開Gitの全履歴 | 検査実施 | gitleaks v8.30.1、全ref・全履歴、allowコメント無効、redact有効。検出0件。非公開ファイル・旧履歴commitを含まない |

`CARGO_BUILD_JOBS=2`、`CARGO_INCREMENTAL=0` を指定し、ビルド生成物だけローカルcacheへ出しました。ソース・guide・migration・fixtureは公開用ディレクトリのものです。この表の実施時点ではGitHub Actionsはpush前でした。現在のGitHub実行結果は [Actions](https://github.com/tya5/shellboy/actions) を参照してください。実会話・資格情報・個人path・私的画像・生ログは検証文書へ含めません。

初回の通し検証では、名称変更で長くなった合成トークンの出力を19 bytesと正しく取得していましたが、テストに旧名の15 bytesという固定期待値が残っていました。期待値をtokenのbyte長へ変更し、該当回帰単独と上記の通し検証で成功しました。製品の出力処理は変更していません。追加のガイド検証scriptにも旧cursor期待値があったため、最終ページでcursorを省略する既存契約へ合わせました。

採用範囲は [適用仕様](../design/effective-spec.md)、現在地は [status](../development/status.md)、標準手順は [setup](../development/setup.md)、公開対象と履歴の扱いは [公開構成](../development/publication.md) を参照してください。実端末の追加確認は [手順](manual-terminal.md) と実施結果を区別します。

## 初回のネイティブCIとリリース検証

[初回CI](https://github.com/tya5/shellboy/actions/runs/40241942578) で、LinuxのClippyがUnix PTY試験の引数を拒否し、Windowsではstdin pipe作成中のC構造体がawaitを跨ぐためfutureのSend要件を満たしていないことが判明しました。前者はUnix共通4箇所をraw pointerで渡す形へ、後者はC構造体を同期block内へ閉じる形へ局所修正しました。プロセス操作順序・handle所有・待機期限・保存形式は変えていません。

修正後のローカルmacOS確認はPTY関連5件と対象strict Clippyが成功しました。Linux/Windowsの成功は再実行したネイティブCIで確認し、Releaseに対応する実行結果と分けて扱います。リリースworkflowはWindows x64・macOS ARM64・Linux x64のnative release buildと実行ファイルのhelp/version確認、配布物とSHA-256を作成します。

## TLS設定追加とWindows fixture修正

先行候補 `a67c162` の [native CI](https://github.com/tya5/shellboy/actions/runs/40243159749) はmacOS/Linuxで成功しました。WindowsはClippy成功後、管理UIの5試験でfixtureのcwdがOSの絶対パス条件を満たさず失敗したため、合格とは扱いません。fixtureだけをOS別絶対パスへ変更し、macOS上の管理UI6件は成功しました。Windowsでの確認は変更後のCIを使います。

接続ごとの `ssl_verify` 追加後、ローカル設定13件と既存HTTP12件が成功しました。合成自己署名HTTPSの2試験も成功しました。Responses・モデル一覧GET・Embeddingsについて、既定/明示trueの拒否とfalseの成功、他Connectionへ影響しないことを実要求で確認しました。課金API、利用者設定・保存データ、OSの信頼ストアは変更しません。変更後の3 OS CIの結果は下記「公開済みv0.1.0の結果」に記録します。

## 公開済みv0.1.0の結果

初版の製品コードは `1e581fc` の [native CI](https://github.com/tya5/shellboy/actions/runs/40245585424) で次を確認しました。全OSでfmt・strict all-target Clippyも成功しました。

| OS | suite | passed | failed | ignored |
|---|---:|---:|---:|---:|
| Windows x64 | 68 | 891 | 0 | 10 |
| macOS ARM64 | 68 | 986 | 0 | 15 |
| Ubuntu x64 | 68 | 986 | 0 | 14 |

Windowsの先行単独overflow試験1件は上表へ二重計上していません。添付/AGENTSのpath fixture失敗は解消し、TLS2件、native PowerShell5件、overflow単独と全体の成功を実ログで確認しました。

配布tag `v0.1.0` は `96e65bf` です。上記からの差分は配布workflowのversion検査と判断記録だけで、製品Rustソース・依存・同梱guideは同一です。最初の配布runはUbuntu 22.04のPython 3.10にtomllibがなくbuild前に失敗したため、固定Cargo metadata JSONによるversion取得へ変更しました。Release/assetの公開前に限り初期tagを更新し、旧commitと失敗runは履歴に残しています。

[配布workflow](https://github.com/tya5/shellboy/actions/runs/40246376176) は3 OSすべてでrelease build・実binaryのhelp/version・archive作成を成功させ、[Release](https://github.com/tya5/shellboy/releases/tag/v0.1.0) を公開しました。公開後に全配布物をダウンロードし、SHA256SUMSとの一致、実行ファイル・MIT License・設定例・guide・既知の制限の同梱、非公開資料を含まないことを確認しました。Windows ZIPは認証なしでHTTP 200/9,395,798 bytes、PEヘッダはAMD64でした。

| 配布物 | bytes | SHA-256 |
|---|---:|---|
| Windows x64 ZIP | 9395798 | `9756f870e25d3fc090681f25d90ff78fd5bfa92fd7a8f3d0c82eec10ba5946b2` |
| macOS ARM64 tar.gz | 8986811 | `164f313bc64d284076f48b75de21bae2f1ce54fe1c34a4cd4383c30a7ab0e897` |
| Linux x64 tar.gz | 9707525 | `c1ee749ae916fa036c8e95bc8f77f5db2f5df69bd314acdeb7f63438145b81f8` |

ダウンロードしたmacOS release binaryでもオフラインdocsの33 CLI確認/13 guides/3 categories/115 linksが成功しました。空cwd・環境変数なし・設定なし・owner/APIなしで状態ファイルは作りません。binary SHA-256は `8179b21d6c2ab60dc927cf16a239b9e39a4126710be247b57b3824ff12d02111` です。

### Windowsのテスト待機上限の追補

`96e65bf` の [再CI](https://github.com/tya5/shellboy/actions/runs/40246369812) はmacOS/Linux成功、Windowsは890 passed/1 failed/10 ignoredでした。前回成功したoverflow試験が全体実行時だけ再発し、追加診断では最初のshellがrunning・raw未到着のまま5秒を超過していました。overflow処理やsummary/retryへ進む前の待機であり、製品の5秒完了契約違反とは扱いません。

`6e45ac1` はWindowsに限りそのfixtureの待機上限を既存native shell試験と同じ15秒へ揃え、Unixの5秒・保存状態診断・全ての意味検証は保持しました。製品コード・guide・依存は配布tagと同一で、公開済みtag/assetは変更しません。[追補CI](https://github.com/tya5/shellboy/actions/runs/40247172429) も全3 OSで成功しました。fullは各68 suite、Windows 891 passed/0 failed/10 ignored、macOS 986/0/15、Ubuntu 986/0/14です。Windowsの先行単独1件は別枠で成功し、全体でも同じ回帰が成功しました。OS内部の起動遅延原因までは断定していません。

## ストリーム差分・受信本文保持の修正

初版公開後のローカル修正であり、上記v0.1.0の配布物とは別に検証します。会社Windowsの社内proxy・実モデルのSSEは未取得で、その環境の再現成功とは扱いません。固定応答のloopback HTTP、一時DB、UIのメモリ状態で確認し、資格情報・会社の会話・利用者の保存データは使いません。

回帰対象は、metadata/本文/ツール引数/推論の途中・最終差があっても検証済み最終responseを採用すること、deltaだけ異なる場合の保全、同chunkの後続不正JSONで先行受信本文を失わないこと、最終応答自体の不正は復旧待ちになることです。差分ログに本文を入れず、保存証跡を採用path・索引へ混ぜないことも照合します。

UIでは復旧待ちになった瞬間の本文保持、再起動後の復元、35件の保存記録を32件pageで辿って原文を取得すること、metadataだけの成功で重複表示しないこと、古いThread/世代の更新を採用しないことを確認します。GCでは生存Threadのpath外監査nodeを保持し、Thread削除後に失敗・成功の両監査本文とattempt内の回答/平文推論/完了item/最終rawを回収することを確認します。

修正source `d170da6` に対するmacOS/aarch64の `sh scripts/check.sh` は成功しました。fmt、strict all-target Clippy、全68 suiteの1,008 passed / 0 failed / 15 ignoredです。最終表示コードに対するstrict lib Clippyとfmt/diff再確認も成功しました。以前の受信表示full-lib確認ではattempt_id追加に伴う既存fixtureの期待値差が1件ありましたが、期待値へ同fieldを加え、キャンセル状態や旧保存値を守るassertを維持した上で今回のfullでも成功しました。

実binaryによるオフラインdocs確認は33 CLI/13 guides/3 categories/116 linksが成功し、空cwd・環境変数なし・設定なし・owner/API不要で状態ファイルを作らないことを確認しました。公開差分はgitleaks v8.30.1でallowコメント無効・redact有効で検査し、検出0件でした。会社Windows・社内proxy・実端末GUIでの再検証と実providerへの課金要求は未実施です。公開済みv0.1.0のtag/assetは変更していません。

## Issue #1: Windowsの隠し環境変数

`environment_block`の検査だけを継承環境の読込み規則へ揃えた局所変更です。macOS/aarch64で `cargo test --locked --test shell_windows_command` の4件が成功しました。`=C:`/`=::`/`=ExitCode`/`=ExitCodeAscii`と通常変数を混在させ、並び・上書き・二重NUL終端を含む環境blockの完全値を照合しました。空名、名前/値のNUL、先頭以外の`=`による注入を拒否し、診断の値漏洩防止・名前長制限・escape、値中の`=`と非Unicode UTF-16保持も確認しました。

`cargo clippy --locked --lib --test shell_windows_command --test shell_windows -- -D warnings`、全体fmt/diff確認が成功しました。前節の全1,008件は本修正前の結果であり、この差分では対象試験と対象Clippyを実施しています。PowerShellが隠し変数入りの環境blockで起動・正常終了するWindows専用回帰を1件追加しましたが、macOSではcfg対象外のため実行成功に含めません。親processの環境や利用者データは変更していません。Windowsでの起動確認、push、新配布物は未実施です。

## Issue #2: XDG設定不要のUnix IPC

macOS/aarch64で `cargo test --locked --lib --test app_ipc --test cli_process --test runtime --test runtime_hierarchy` が全5 suite、430 passed / 0 failed / 3 ignoredで成功しました。内訳はlib398、app_ipc3、cli_process4、runtime21、runtime_hierarchy4。OSが先に一時領域を回収した場合の正常清掃も含みます。直前の初回lib397件は最終430件へ二重計上していません。全targetの標準チェックを繰り返した結果ではなく、IPC・起動・Control/shellの変更対象とライブラリの検証です。

保存先の末尾slash付きsymlinkを追ってchmodしない最終調整後、専用subprocessでumask002・XDG_RUNTIME_DIRなし・group書込み可の親を組み合わせた起動/正常終了、保存先0700、新規/既存保存先の扱い、親権限の不変、symlink先の権限不変を1件の対象試験で追加確認しました。この再実行は430件へ加算しません。最終調整後の対象strict Clippyも成功しています。

旧locatorしかない段階・空directory・bind済みsocketのクラッシュを模擬し、再起動で旧領域を回収し新しいランダムpathになることを確認しました。これはDB/診断workerを停止してmetadataを残す合成fixtureで、実OSの強制終了や電源断の網羅ではありません。他の生存owner、未知file、socket/parentの置換、symlinkを保全する試験も成功しています。

（旧実装の記録。Run間の所有・停止通知は #276 で廃止。）実CLI subprocessではendpoint.jsonを削除した状態でもSHELLBOY_SOCKET経由で接続し、別data-dirへの明示切替ではそのmetadataへ接続、不正instanceではprotocol_mismatchとなりfallbackしないことを確認しました。実モデルtool相当のshellへsocket環境が伝わり、そのshellからCLI操作・子Run・待機が動く既存回帰も成功しました。APIはローカル固定応答で、課金要求や利用者データは使いません。

peer照合は実Unix socket pairのcredentialsを使い、同uid成功と期待uid不一致の拒否・protocol byte未送信を確認しました。実際に別uidへ切り替えたprocessやLinux SO_PEERCREDの実行は未実施です。対象strict Clippy、fmt/diff、実binaryの同梱docs33 CLI/13 guides/3 categories/116 linksは成功しました。Linux/WSL実機・公開CI・新配布物は未実施であり、macOSの合成条件をそれらの成功とは扱いません。

## Enter直後の送信表示と診断（2026-10-26）

macOS / aarch64、Rust 1.99.1で、一時DB・合成メッセージ・loopback固定応答を使いました。UI送信の7回帰は、Enter直後の描画/時計、保存とsource/履歴の順序逆転、複数revision、受付拒否時の入力保持、会話切替、窓外の完了済み送信、復旧時の静止を確認します。frontend試験は実送信のqueued/processing/savedと保存receiptのoperation ID/message IDを照合し、本文がログに入らないことを確認します。診断の2追加試験は固定分類・IDの上限/制御文字除去も確認します。

最終ソースの `cargo test --locked --lib --test frontend --test frontend_activity --test frontend_ordered --test diagnostics --test tui_recovery --test tui_process --test tui_shutdown` は8 suite、441 passed / 0 failed / 3 ignoredでした。対象のstrict Clippy（`-D warnings`）、fmt/diff、同梱docsの33 CLI確認・13 guides・3 categories・116 links、staged秘密情報スキャンも成功しました。

今回の確認には会社のWindows・実端末GUI・実provider APIを含めず、標準全targetチェックや公開版のCI結果と区別します。利用中owner・既定DB・公開済み配布物は変更していません。

## v0.1.1候補のnative CIと終了待ちfixture（2026-10-26）

候補 `7c888db` の [native CI](https://github.com/tya5/shellboy/actions/runs/40332152109) はLinux/macOS各68 suite・1,025 passedで成功しました（ignoredはLinux14、macOS15）。Windowsはfmt・Clippy・overflow個別試験を通過しましたが、既存のstale_mutation_report試験が最後のbridge終了待ち5秒でtimeoutしたため不合格です。操作結果・古いreport抑止・通知所有のassertは完了し、他のtargetも成功しました。

fixtureの終了待ちは製品既定の停止猶予5000msと同じで、DB・IPC・ログworkerの終了までを含む外側期限として余裕がありません。Windowsの試験用期限だけ30秒へ延長し、busyなyieldポーリングを5msの待機へ変更します。製品の停止期限・強制終了・保存処理は変更しません。ログから停止段階は確定できないため、原因を期限不足と断定せず、修正後のnative CI成功で区別します。

## 公開済みv0.1.1の結果（2026-10-26）

tag `v0.1.1` は `e55da58` です。[修正後のnative CI](https://github.com/tya5/shellboy/actions/runs/40333964684) は全OSでfmt・strict all-target Clippy・全68 suiteが成功しました。Windowsのoverflow個別試験は下表へ二重計上していません。

| OS | suite | passed | failed | ignored |
|---|---:|---:|---:|---:|
| Windows x64 | 68 | 925 | 0 | 10 |
| macOS ARM64 | 68 | 1,025 | 0 | 15 |
| Ubuntu x64 | 68 | 1,025 | 0 | 14 |

Windowsの先行候補の終了待ちfixture失敗は上記成功と区別します。修正後の試験は正常終了まで成功しており、製品の停止猶予・強制終了仕様は変更していません。

[配布workflow](https://github.com/tya5/shellboy/actions/runs/40335468427) は3 OSのnative release build・help/version・パッケージ生成を成功し、[v0.1.1](https://github.com/tya5/shellboy/releases/tag/v0.1.1) を正式公開しました。全3 archiveとSHA256SUMSを認証なしの公開URLからダウンロードし、SHA-256一致、単一prefix配下の構成、必要文書、各OSの実行形式を確認しました。公開macOS版をこのマシンでも実行し、help/version、同梱docsの33 CLI確認・13 guides・3 categories・116 linksを確認しました。同じ実行ファイルをローカルへ配置し、配置後versionも0.1.1です。

会社のWindows・社内API proxyによる実provider互換、実IME/clipboard/端末GUI、WSL実機の再検証は今回の成功に含めません。既定設定・履歴・実行中ownerはリリース検証で変更せず、v0.1.0のtag・配布物も保持しています。配布ソース以降の文書commitはこの完了記録だけで、検証済みtagを移動しません。

## レビューgoal再開後のローカル検証（2026-10-26、未配布）

公開v0.1.1から後続のレビュー是正を進めています。全て一時DB・匿名fixture・固定応答で、利用者の既定DBや設定を変更しません。旧レビューの証拠監査はローカル専用Gitに置き、ここには製品の新しい検証だけを記録します。

- 索引選択維持と巨大rawの第一段階はindex49件・rag_store16件・raw decoder/failure分類の単体各1件、対象strict Clippyが成功しました。
- 続く停止予算・query fingerprint・末尾cursorの4 suiteはcontrol_db20件・index51件・rag_store16件・work_status11件が成功しました。停止の試験はDB予約と保存/再送経路を検証し、OS processの停止を実行した証拠とは分けます。
- 検証済みquery markerを再読取時に書き直さない補強後、lib407件（既存ignored3）・index51件・rag_store16件と、対象strict Clippyが成功しました。SQLite trigger/total_changesでmarkerの再書込と不一致時の破壊を拒否することを確認しました。

G7の可視性判定は本番と同じsearchable SQL・bundled SQLite・専用DB workerを使い、256sourceと共有置換深さ0/8/64、live rootあり/なしで計測しました。順に6,961/8,237、20,529/20,916、162,735/159,950µsでした。これは1マシンの診断標本であり、全検索のlatency保証や実データ性能の証明ではありません。追加の常駐reachability cacheやworkerは導入していません。

ここまでは10月26日時点の段階検証です。最終コードの確認は次節へ記録します。Windows/Linuxのnative検証は今回のローカル結果に含めず、v0.1.1の過去CIと区別します。今回の修正はpush・新配布物・ローカルインストールへ反映していません。

## 最終コードの実端末・負荷確認（2026-10-27、未配布）

`f488196` の単体試験は428 passed / 0 failed / 3 ignoredでした。正式な親子終了記録のkind・詳細参照が一般fieldsの上限で落ちる条件も回帰へ追加しました。以降の確認はmacOS ARM64、Rust 1.99.1、release、専用一時DB・loopback fixtureです。利用者の設定・履歴・インストールは変更していません。

実WezTermの120×40・60×24セルを取得しました。復旧理由と操作案内から `/retry` へ進み、同じTurnのgeneration 0/incomplete→1/completedをDBでも確認しました。実shell2件は番号とcommandが対応し、出力ONE/終了0とエラー側TWO/終了7を区別できました。親子処理の終了（6f8f78a）では両shellのstopped・group_cleanup_confirmedを確認し、f488196で開き直した5詳細＋summaryが一つの「原文6件」へまとまること、F6の25項目には各詳細が残ることを確認しました。別の静的scene（6f8f78a）では中断・構造化error・索引・code caption、全8項目とO原文まで確認しました。foreground処理の途中stdoutを待つ補助手順はtimeoutし、正常終了処理後の保存出力で確認しています。画像取得はscreencapture失敗とScreenCaptureKit -3811で未実施です。これらは実端末セルの確認であり、色・pixel描画・実IME/clipboardの合格とは扱いません。

同じsourceのrelease測定は他のCargo・試験・captureを止めて実施しました。1024 delta／80,908byteのSSEを3回、製品の32件/4ms更新経路と120×32・30fps TestBackendで処理しました。snapshotは73〜74回、clone総量は2.69〜2.73MiB。source送信からpump後の表示観測までのp95は10.45〜11.75ms、Paste→TestBackendの21標本は1.82〜37.97ms、DB往復21標本の最大は1.05msでした。表示観測間のskipは更新の集約を含み、通知配送件数や純粋なqueue待ち時間ではありません。保存確定本文も確認しました。

実release binaryのPTYでは空の新規DB／同DB再openを各7回、120×32で測定しました。起動p50/p95は新規41.16/41.59ms、再open41.17/42.06ms、日本語bracketed pasteのp95は各36.31/37.73msでした。約2秒idleのRSS観測最大は17,776KiB、CPU区間値は0〜0.50%でした。マシンは8core/8GiB、開始時load averageは139.12/117.83/89.56。OS cacheは消去せず、履歴・model・embedding未設定の限定条件です。旧baselineとの非退行、大規模履歴、SLO、pixelや物理入力の性能は主張しません。

最終コードf488196の `sh scripts/check.sh` はfmt・全target strict Clippy・68群の試験が成功しました。1,058 passed / 0 failed / 15 ignoredで、上記の単体428件を含みます。明示したrelease負荷試験は別枠です。`python3 scripts/check-review-plan.py --require-complete` も成功し、178 original＋22 PR1＋19 PR2は217完了・Windows実機なし2環境対象外、396子条件の対応を確認しました。文書検査だけを製品の検証とは扱いません。Linux固有lease/実tmpfiles、Windows GUI、会社proxy、実providerは今回未実施です。

## v0.1.2タグ前の追補（2026-10-27）

文書commit `dcdbab3` でも `sh scripts/check.sh` を実行し、fmt・全target strict Clippy・68群 1,058 passed / 0 failed / 15 ignoredを確認しました。先行する `f488196` の結果と同数ですが別の実行です。この後のバージョン更新・再レビュー修正の成功へ読み替えません。

最初の準備commit `2cec582` の [native CI](https://github.com/tya5/shellboy/actions/runs/40406278067) はmacOS/Linuxが成功、WindowsはUnix専用テスト補助関数のcfg漏れによるstrict Clippy失敗でした。Windowsテストは未実行であり、成功に含めません。テスト側cfg修正と受信表示・raw検証・起動診断の追加修正は、後続commitの検証結果を別途記録します。


## Native CI follow-up after explicit RAG lease release (2026-10-29)

Run [40802346281](https://github.com/tya5/shellboy/actions/runs/40802346281),
source `bfdf7f5` (same Rust source as `f659197`), passed Linux
(**80 groups / 1,367 passed / 0 failed / 24 ignored**) and macOS
(**80 groups / 1,366 passed / 0 failed / 25 ignored**). All RAG registration,
selection and migration cases passed on both. Windows failed one IPC frontend
cleanup fixture and two attachment-provenance incoming-request watchdogs; the
new RAG lease and earlier FIFO fixtures passed there. This run is not an
all-OS success.

The IPC fixture completed its bounded listener notification, local DB mutation
and Quit submission, then exceeded a two-second whole-owner join. The fixture
now separates that notification bound from eventual owner cleanup using the
existing 15/30-second cleanup watchdog, drains UI delivery, retains duplicate
notice/error checks and additionally verifies the DB is closed. Production
lifecycle and timeout settings are unchanged. The focused macOS test passes.
The individual slow Windows cleanup step was not measured.

The attachment failures only identified the shared `incoming()` watchdog, not
which request or saved failure. A further bounded local probe of the unchanged
binary ran six complete eight-case suites (two concurrent processes, eight test
threads per process): **48 passed / 0 failed**. This does not establish Windows
health or explain the failure. Subsequent diagnostic/barrier changes and native
results are recorded separately below.

The follow-up attachment fixture keeps its five-second bounds, captures the
actual incoming call site and bounded saved run/turn/attempt diagnostics after
failure, and checks the exact accepted Turn's intended invalid-UTF-8 recovery
condition before editing synthetic history. No production change or proven
explanation for the original native timeout is claimed.

Focused macOS checks of this test-only follow-up pass: IPC server 11 cases and
attachment provenance 8 cases. Format, strict all-target Clippy and diff checks
pass. The production Rust source is unchanged from `f659197`; the earlier
whole-suite result is not counted as a new run of these modified fixtures.


## Final pushed native gate for #34 and review follow-up (2026-10-29)

[Run 40804700576](https://github.com/tya5/shellboy/actions/runs/40804700576),
source **b8f1f84d0ed3e26cbeefabda058dab2451b15cfa**, completed successfully.
Production Rust is unchanged from `f659197`; `b8f1f84` changes only test fixtures
and records. Every OS passed format, strict locked all-target Clippy and locked
all-target tests with no-fail-fast.

| Native runner | Test groups | Passed | Failed | Ignored |
| --- | --- | --- | --- | --- |
| Linux, job 123220740977 | 80 | 1,367 | 0 | 24 |
| macOS, job 123220741206 | 80 | 1,366 | 0 | 25 |
| Windows, job 123220741249 | 80 | 1,263 | 0 | 19 |

The dedicated Windows overflow-recovery step separately passed its one filtered
case before the main test step; the table excludes that duplicate execution.
Both attachment cases and the IPC listener-failure/owner-cleanup case pass on
all native runners. The Windows Tests step also compiles/link targets (5m22s in
this run), so its elapsed time is not pure test runtime.

This final success does not prove the cause of the earlier attachment timeouts;
the stronger exact-Turn precondition and bounded caller/state diagnostics remain
for recurrence. RAG ownership, FIFO, receipt/autosave and index-stop regressions
also pass. No retry-until-green loop, production timeout relaxation or weakened
semantic assertion was added. The IPC fixture cleanup bound change is explained
separately above and in decisions; its notification deadline is unchanged.

Documentation audit passes 617 relative links, 38 heading fragments, four TOML
blocks, 13 English guides and one Japanese User Guide, with zero errors. Staged
secret scans pass. Final evidence-only documentation commits do not change the
Rust/configuration/guide source covered by this native run. Company Windows GUI,
provider/proxy behavior and representative operational retry traces remain
unmeasured; the documented provisional defaults/transport limits still apply.


## #32–#34 additional reviews and v0.2.0 local gate (2026-10-29)

The follow-up is tracked in [the disposition table](../development/issue-32-34-follow-up.md).
This is new source after `37bbdb1`; the previous native success is baseline only.
The working package is 0.2.0, protocol 2, conversation schema 11 and RAG schema 3.
On macOS 26.3.1 / ARM64 / pinned Rust 1.99.1, with CARGO_BUILD_JOBS=2,
CARGO_INCREMENTAL=0 and RUST_TEST_THREADS=2, `sh scripts/check.sh` passes format,
strict locked all-target Clippy and **80 groups / 1,380 passed / 0 failed /
26 ignored**. The fixture-only obsolete trim wrapper and its duplicate case
were removed; real Driver tests retain original-path/content/no-replacement/noise
checks. This complete result supersedes the earlier 599-pass library-only run.

Focused HTTP/retry/upload/scoped-RAG/store cases pass **56 / 0 / 2 ignored**.
They include durable trim success followed by a tool, 429 retry and later context
overflow; actual connection refusal beyond two attempts before proxy startup;
large partial upload with one reduction and disabled-trim two-strike recovery;
overlapping scopes and Thread deletion during query embedding. All traffic is
local fixture traffic. Shutdown stages use the existing diagnostic queue;
IPC tests validate fixed fields, completed stages and per-scope monotonic times.

The explicit ignored `keyword_thread_scope_thousands_of_nodes_measurement` case
also passes: full keyword search is **105.670ms** for 1,000 original nodes,
1,000 foreign nodes and eight replacement layers, and **717.309ms** for 5,000
original nodes, 5,000 foreign nodes and 40 layers. Each result identifies exactly
one omitted original with its Thread scope, with zero embedding calls. These
are debug-build, local synthetic observations without cold-cache control or an
old-code timing baseline. They do not establish a latency SLA or constant-time
behavior for deep/shared DAGs or many unrelated Threads.

Initial compilation found a fixture temporary borrow, a SQLite fixture numeric
type and a collapsible condition; these were corrected before the complete gate.
No semantic assertion/deadline was relaxed. The old recurring attachment
watchdogs remain unexplained; repeated native observations, release builds,
public-download verification and local installation are pending.


### Portable fixture and fixed native observations

Run [40809307248](https://github.com/tya5/shellboy/actions/runs/40809307248),
source `1e9d9b2`, passes Linux (80 groups / 1,381 / 0 / 25 ignored) and macOS
(80 groups / 1,380 / 0 / 26 ignored). Windows Clippy cannot compile the new
optional-preflight unit fixture because it referenced a Unix-only shell fixture;
Windows tests did not run. Replace that dependency with the test's own minimal
portable temporary owner and direct ThreadCreate request. It needs no shell,
HTTP listener or unrelated seeded Runs. The same cancellation/state/right
assertions remain. No product code or test deadline changes.

After this fixture fix, `sh scripts/check.sh` again passes format, strict
all-target Clippy and **80 groups / 1,380 / 0 / 26 ignored** on macOS. CI YAML
and its shell repeat-step syntax also parse. The next native gate runs the full
suite then exactly two additional fresh attachment test processes per OS,
stopping on any failure. Count these separately, not as distinct new cases or
proof that the old symptom is resolved.

The verified 0.2.0 debug executable for `1e9d9b2` has SHA-256
`7f02a1385c15e9dc3b67b87f583a74e87a71c31715ca16783b8890142d0c399c`.
It passes ten-conversation HTTP+PTY: early delta, exact ten canonical outputs,
ordered/unique selected tokens and hidden Thread presence, all ten completed,
with raw PTY drainage paused for 1,158ms. Offline docs33 (13 guides/3 categories/
127 bundled links) and RAG CLI13 also pass, with zero external model requests.
The subsequent fixture-only fix does not change production behavior; do not
claim this hash is the optimized official release binary. Release download and
installed-binary verification remain pending.


### Closed-endpoint observation budget correction

Run [40810247300](https://github.com/tya5/shellboy/actions/runs/40810247300),
source `895d76b`, passes Linux/macOS all-target tests (1,381 / 1,380 passed,
zero failed) and their two extra fresh attachment processes (16 / 16 repeated
executions). Windows compiles and runs the full suite: **80 groups / 1,276
passed / 1 failed / 20 ignored**. Only the new three-failure closed-endpoint
watchdog fails; both attachment cases and all other production/library/integration
cases pass. Its extra observations are skipped after that failure.

That fixture allows three-second requests but gave three failed attempts only
five seconds total. Derive its aggregate observation budget from the configured
requests/retry delays plus fixture preparation (14,300ms), and its listen-to-
completion observation from one already in-flight failure plus success (11,100ms).
Production/request deadlines and all semantic/count/recovery assertions stay
unchanged. Add bounded saved-state diagnostics on failure and print per-attempt
kind/phase/source/approximate wall time after successful recovery, with no extra
await before binding the restored listener. Local macOS records three transport /
before_body_source / zero-source-byte failures of about 1ms each; this is not
proof of Windows refusal timing.

The initial budget correction passes `sh scripts/check.sh` again (80 groups /
1,380 passed / 0 failed / 26 ignored). The final fixture-only diagnostic/budget
refinement passes its three integration cases; strict all-target Clippy is
recorded separately. Native CI adds one explicit closed-endpoint diagnostic
execution before the two fixed attachment repetitions, so standard totals and
repeated observations must remain separate. No retry-until-green or suppressed
recovery assertion is used.

Final fixture refinement also passes locked strict all-target Clippy and format/
diff checks. No non-test Rust code changed after the complete standard run.


## v0.2.0 tagged-source native gate (2026-10-29)

[Run 40812283328](https://github.com/tya5/shellboy/actions/runs/40812283328),
source/tag target **4a5eb3ee90f324d3e905a2a6c3dff269fae4f05f**, succeeds on all
three native runners. Format, strict locked all-target Clippy and all-target
tests pass. Standard counts exclude repeated diagnostics:

| Native runner / job | Groups | Passed | Failed | Ignored |
| --- | --- | --- | --- | --- |
| Linux / 123245173692 | 80 | 1,381 | 0 | 25 |
| macOS / 123245173727 | 80 | 1,380 | 0 | 26 |
| Windows / 123245173424 | 80 | 1,277 | 0 | 20 |

Each OS separately passes the existing closed-proxy recovery case once with
uncaptured diagnostics. Its failed-attempt approximate wall times are Linux
3/20/21ms, macOS 1/3/2ms, Windows **2,024/2,023/2,029ms**. All report transport /
before_body_source / zero source bytes consumed. Three Windows failures alone
therefore exceed the earlier five-second aggregate assumption. This is direct
native evidence for the fixture-budget correction; do not equate wall time with
TCP delivery or provider prefill. The exact earlier failing run had no timing
trace, so its individual delays are not reconstructed as measured facts.

Two additional fresh attachment processes also succeed on each OS: Linux16,
macOS16 and Windows14 repeated executions, zero failures. Together with the
normal suite, tagged source has three successful attachment processes per OS.
The dedicated Windows overflow diagnostic also succeeds once separately. These
repeat observations are not distinct new test cases and do not establish the
original intermittent preparation-watchdog cause. No such recurrence is observed
in these samples; the preserved caller/state/reason diagnostics remain.

Tag `v0.2.0` is pushed at the exact verified source, with no later product change.
[Release workflow 40813637451](https://github.com/tya5/shellboy/actions/runs/40813637451)
is building the three native optimized binaries. Public archive checks and local
installation are recorded after they actually complete. The six new commits
from `37bbdb1` through the tag pass history secret scanning (119,279 bytes,
zero findings). No paid provider call or default-data migration is part of QA.


## v0.2.0 publication, public downloads and local installation (2026-10-29)

[Release v0.2.0](https://github.com/tya5/shellboy/releases/tag/v0.2.0) is published
at **2026-10-29 03:51:11 UTC**, stable/latest and not a draft. Tag points to
`4a5eb3ee90f324d3e905a2a6c3dff269fae4f05f`; no tested product code changed after
the successful native gate. [Release run 40813637451](https://github.com/tya5/shellboy/actions/runs/40813637451)
succeeds: macOS job123249520636, Windows123249520843, Linux123249520939 and
publisher123252097808. Each native build prints the exact source and
`shellboy 0.2.0`, passes help/version execution, and packages public docs/license.
This establishes native executable smoke checks, not company-proxy or GUI use.

All four public HTTPS assets are downloaded independently after publication.
The three archive SHA-256 values match the published SHA256SUMS:

| Archive | SHA-256 |
| --- | --- |
| shellboy-v0.2.0-aarch64-apple-darwin.tar.gz | `4f9d08cd9d327296177a4553ba45cff56c01edce708039418ed0750099010666` |
| shellboy-v0.2.0-x86_64-pc-windows-msvc.zip | `5d95a0cb4c03aafb461afd0a623b6908c5bc89e01391e33a350041587389851d` |
| shellboy-v0.2.0-x86_64-unknown-linux-gnu.tar.gz | `90668225a71dac37d3768e6d6af18f9f1e65de0b161b1fac681a2eaf60ef0722` |

Windows ZIP passes CRC integrity checks and contains the expected AMD64 PE
executable (machine 0x8664); Linux is ELF64/x86-64 and macOS is ARM64 Mach-O.
Official release sizes are 10,723,096 bytes (Windows ZIP), 10,256,612 (macOS),
11,081,943 (Linux), and 333 bytes (SHA256SUMS). These are real public downloads,
not merely successful upload metadata.

The macOS executable is extracted from that verified archive. Its binary hash is
`756969dcc5758c7e9e76c3a782ad07c32a11c5633cf89e69dd89694e7443bb48`.
It passes --version/--help, offline docs33 (13 English guides, three categories,
127 bundled links) and RAG CLI13. After a read-only old-owner activity check,
the existing 0.1.6 executable is backed up locally and the verified 0.2.0 is
staged beside `~/.local/bin/shellboy`, chmod755 and atomically renamed. Installed
hash exactly matches the official artifact and installed help/version succeed.
No running user owner is stopped, no user configuration is edited and no default
DB migration is performed. A previously running 0.1.6 owner still requires normal
exit/restart; protocol2/schema11 upgrade notes are part of the release.

The installed official optimized binary also passes the original ten-chat
HTTP+PTY pressure check: initial delta visible, raw PTY drainage paused1,152ms,
exact ten canonical outputs, selected tokens ordered/unique, hidden Threads
visible, all ten completed, ten mock requests and zero external requests. Only
fresh synthetic temporary stores are launched. This is separate from the earlier
debug-binary result and does not claim physical terminal pixel/IME/clipboard,
company Windows proxy or paid-model validation. Provider retry-count/prefill
measurements and the original intermittent attachment cause remain the explicit
follow-ups above.


## 2026-10-30: #46 main integration verification

After the latest review reported no Medium findings, the user authorized main
integration. Fast-forwarded `0469ca0..a949688` (15 commits) without rewriting the
measured commits and pushed main. Exact main source `a94968898c704b4ee7b78be1cda860ee6d057b04`
succeeds on macOS, Linux and Windows in
[CI 40987103680](https://github.com/tya5/shellboy/actions/runs/40987103680).
Commented on #46 and closed it after that result, as required by the review.
The #42/#43/#55 working changes remain on a separate local branch and were not
included. No release or installed-binary update was performed. The original
benchmark and deliberately deferred timer/sleep cleanup remain separate evidence.


## 2026-10-30: #42/#43/#55 local index acceptance

The tested implementation tree was committed as `7a8e547` (shared Core/request
modes), `930786e` (batch regressions), `83d2be7` (dimension/probe regressions),
`31a8f31` (explicit inactive-space GC), and `f9d3ee7` (TUI recovery). The adopted
design is `37d2d78`. Later guide/evidence changes are recorded separately.

On native macOS, with pinned Rust 1.99.1, `CARGO_BUILD_JOBS=2`,
`CARGO_INCREMENTAL=0` and `RUST_TEST_THREADS=2`, `sh scripts/check.sh` succeeds:
85 suites registered exactly once, five Python failure-gate tests, formatting,
all-target Clippy with `-D warnings`, and 1,482 passed / zero failed / 28 ignored
across seven Cargo targets. Breakdown: lib636, integration836, termination7,
crash-recovery3. Ignored tests were not counted as verified.

Verified with fresh synthetic stores and loopback HTTP:

- Saved pause timestamps/identity survive reads and service recreation; unchanged
  per-Thread observations deduplicate; absent historical time remains unknown.
  Explicit retry clears current state without deleting the historical notice.
- Six batch regressions verify identical snapshot grouping, Unicode/count caps,
  request reduction, default singleton JSON, full-response index/count/vector
  validation, recorded per-input fallback even with zero retry budget, preserved
  singleton length-split children, auth pause and vector-transaction rollback.
  Retry preview mirrors actual current targets and marks unread admissions
  unavailable without file/API reads or new source authorization.
- Seven dimension/probe regressions verify one real first candidate input even
  with concurrent workers, first-vector reuse, old active search during build,
  rejection/wrong-length stopping, transient retry with the same N, changed-model
  native reset, persisted query/ingest mode after reopen, inherited rebuild mode,
  superseded failure fencing, one probe request, bounded32 tuple observations,
  and operation replay/conflict without another HTTP request. Four HTTP boundary
  regressions also check exact native/explicit wire shape and malformed arrays.
- Three GC regressions verify multiple bounded32-space transactions, active/
  candidate/running-work protection, invalid identifier rejection and atomic
  rollback including vector-table DDL. Payload counts are float32 arithmetic;
  physical file/WAL shrink is not asserted.
- Native PTY uses the real binary, temporary durable401 pause and local proxies.
  It opens the saved stop record, shows time/action, gives P-without-target
  guidance, obtains global T preview, displays source1/character29 in one full
  repaint, requires Y, refreshes S to unpaused and completes a normal conversation.
  Existing streaming animation/input/scroll/manual-repaint/idle/shutdown checks
  still pass. Full paint uses existing Ctrl+L; no terminal emulator was invented.

Earlier checks failed on stale test fixtures (wrong management mode, old command
counts, missing synthetic Thread cursor, and assertions over terminal diff cells).
They were corrected rather than accepted as passing evidence. The PTY also found
a real S-key collision with generic output navigation; Index mode now routes S
to IndexStatus, with regressions for default/all/explicit-space scopes. Read-only
review found mutable request-mode lookup and superseded failure adoption races;
claims now freeze the mode inside their DB transaction and late errors recheck
the rebuild group before changing pause/failure state.

Not performed: new Linux/Windows native CI for this branch, company proxy/model
validation, paid APIs, default-user data reindex/GC, installed binary replacement
or release. Main CI 40987103680 validates #46 at a949688 only. A mock success
does not establish provider dimension support or retrieval quality.


## 2026-10-30: current-main and index combined verification

After the index-only local verification, fetch found origin/main `c0f1ad9`
containing #48/#51. Merge `80caf38` combines that source with index branch
`3be41be`. Conflict resolution retains both adopted designs, decision/status
records and both CLI regressions; no test or instruction-reference behavior is
discarded. This combined check is separate from either branch's earlier result.

With the same native macOS/pinned-toolchain environment and explicit two-thread
fixture setting, `sh scripts/check.sh` succeeds: 85 suites registered once, five
Python failure-gate tests, formatting and all-target strict Clippy; 1,498 passed,
zero failed, 28 ignored across seven Cargo targets (lib647, integration841,
termination7, crash-recovery3). The strengthened real PTY pause/retry/status and
existing animation/stream/input/scroll/repaint/exit test passes in the combined
suite. `index probe --help` and `index rebuild --help` also succeed without an
owner or API call. No code changed after this check; subsequent evidence edits
are development/validation documentation only.

The combined branch has not been pushed; its new three-OS CI is awaiting explicit
push authorization under AGENTS.md. Do not substitute #46's main CI at a949688
for this combined source. User data, installed binary and release remain
unchanged.


## 2026-10-30: canonical Windows repair and #57 in the index branch

Another session published the canonical Windows repairs `509daa5`, `ff84d81` and
`5234f94` before the proposed isolated recovery push. The non-fast-forward push
was rejected without changing main. Adopted the published source, whose
[main CI40992985197](https://github.com/tya5/shellboy/actions/runs/40992985197)
succeeds on all three OSes. The duplicate local alternative `34ca8d3` was not
merged or published. Keep it only as an abandoned local investigation source.

Only #57's five-file policy was reapplied to repaired main, producing `16fe4aa`.
That exact proposed tree passed macOS standard checks (1,468 passed, zero failed,
28 ignored; six Python tests, formatting and strict Clippy). User-authorized
main push fast-forwarded 5234f94 to16fe4aa and created
[push CI40995235000](https://github.com/tya5/shellboy/actions/runs/40995235000).
All three OS jobs actually started; its Windows result remains pending at this
checkpoint. No index feature was included in that main push.

Index merge `5341512` combines b22a30a with canonical16fe4aa, rather than the
duplicate fixes. `sh scripts/check.sh` on native macOS with Rust1.99.1 and
the same two-thread fixture setting succeeds: 85 suites, six Python gates,
formatting, all-target Clippy -D warnings and 1,498 passed / zero failed /
28 ignored (lib647, integration841, termination7, crash-recovery3). No source
changed after that check; the next commit updates development/validation records
only. Existing real-PTY recovery remains included.

Next publish the authorized index branch, observe that #57 does not automatically
start its push CI, then explicitly dispatch the retained three-OS workflow for
that exact branch. Record source/event/run and per-OS results separately from
b22's failed Windows result and main's baseline successes. No default data,
paid provider API, installed binary, tag or release is changed by these checks.


## 2026-10-30: final native index verification and #57 trigger observations

Exact main source `16fe4aa27ec41ef05c803fb12808557117618e0f` succeeds in
[push CI40995235000](https://github.com/tya5/shellboy/actions/runs/40995235000):
Linux1,469 / macOS1,468 / Windows1,356 passed, zero failed; ignored27/28/20.
Artifacts match that SHA and have empty failure arrays. This verifies #57's
main-push event actually starts and completes the ordinary three-OS matrix.
Canonical Windows fixture/Unicode runner repairs remain those from main5234f94;
the unpublished duplicate34ca8d3 was never used as publication evidence.

User-authorized branch push advanced b22a30a to exact
`ae9bc193947882ce1d4b99ac4765c7056a45565e`. Multiple run-list observations
before manual dispatch show no push-triggered run for this SHA; only the prior
failed b22a30a push run exists. Explicit `gh workflow run ci.yml --ref
issue-42-43-55/index` then starts
[workflow_dispatch CI40996181881](https://github.com/tya5/shellboy/actions/runs/40996181881)
with diagnostics=false, performance=false, windows_test_threads=default and
baseline_ref5234f94. All retained inputs are accepted and all three native jobs
complete successfully:

| OS | Passed | Failed | Ignored | Recorded test threads |
| --- | ---: | ---: | ---: | --- |
| Linux | 1,499 | 0 | 27 | libtest default |
| macOS | 1,498 | 0 | 28 | libtest default |
| Windows | 1,386 | 0 | 20 | 4 |

Downloaded timing artifacts match ae9bc19 and contain no failures. For each OS,
compare full normalized identities against the main16fe4aa artifact: every
baseline identity is retained, exactly30 active cases are added, and ignored
sets are identical. Windows now runs and passes the complete integration
harness, including dimension/probe/batch/GC regressions previously not reached
when b22's lib diagnostics aborted. Native OS success does not claim physical
company-terminal/IME/clipboard or actual provider dimension/quality support.

#57 is therefore verified for main push, branch push with no automatic CI, and
explicit branch dispatch. Optional enabled diagnostics/performance workloads
were not rerun solely for this trigger edit: their inputs/matrix/job bodies
are byte-identical to the previously adopted workflow. No test tag or release
was created; tag exclusion is verified by the branches-only configuration and
GitHub's documented filter semantics.

Post-result changes are development/status and acceptance records only, beyond
the exact native-verified ae9bc19 code. Verify their links/diff/secrets before
publishing; no Rust, bundled-guide, dependency or workflow source changes and
no duplicate native run are needed for that evidence update. Index features
remain on the work branch; main contains the authorized CI policy/repairs only.
No user data, paid API, installed binary or release was changed.


Final fetch also observes origin/main5350fc8, containing another session's usage
work after the verified main16fe4aa. Its run40997452704 is still in progress at
this checkpoint. It is not merged into the index branch merely to chase a moving
main during review. The 30-case inventory comparison and native successes above
are explicitly against16fe4aa/ae9bc19, not that later combination. A future main
integration must reconcile and validate the then-current main; index remains
unmerged and publication authorization does not include that future integration.


## 2026-10-30: index review integration with main5350fc8

Reviewed #42/#43/#55 contain no Medium findings. The Low dispositions are recorded
in [the review follow-up](../development/index-review-follow-up.md). Main usage
work5350fc8 is merged at51a819f, retaining both model HTTP test groups and both
documentation histories. The configuration guide now explicitly couples larger
batches with review of the whole-request timeout and proxy caps.

Native macOS `sh scripts/check.sh` with Rust1.99.1, build jobs2, incremental0 and
test threads2 succeeds: 1,504 passed / zero failed / 28 ignored, six Python gates,
85 registered suites, formatting and all-target strict Clippy. This is the new
combined source result; do not substitute ae9bc19's earlier native CI for it.
Subsequent changes here are development/validation records only. The user
authorizes main push; confirm its exact-source three-OS CI before issue closure.
#53/#56/#52 code and any user-data operations are excluded.

## Guide follow-up (#67)

2026-10-30. Source: runtime `ed40f33`, initial guide snippets `3d65edd`, with final
snippet/config rechecks before push. Native macOS 26.3.1 ARM64, Python 3 and
`/usr/bin/sandbox-exec` (confirmed deprecated in its local manual). Extract the
Scheme/profile and sh wrapper from `docs/guides/shell.md`, substitute disposable
physical work/scratch/profile paths and a fixture proxy port, and configure
`[shell] executable` to that wrapper. No real user owner or paid provider is used.

A temporary Python HTTP Responses fixture requests one actual background model
shell from a separate PTY owner; a separate local proxy fixture answers only
`http://allowed.test/` with 200 and rejects `http://denied.test/` with 403. Checks:

- Direct writes to work/scratch succeed; a sibling path outside both is denied.
- HTTP through the fixture proxy returns the expected allow/reject codes; direct
  TCP to a different local service fails even with proxy bypass requested.
- The model shell's real `message send` succeeds through its issued owner socket,
  and `wait` observes a known-completed independent fixture Turn without a cycle.
- The real `shell stop` operation terminates the wrapped model shell and its
  sleep descendant; the descendant PID disappears. The fixture owner and HTTP
  servers are stopped afterwards; all storage is disposable.

This is an HTTP allowlist fixture, not a production forwarding proxy or HTTPS
CONNECT/DNS-rebinding qualification. Reads and other OS IPC are not confined by
the allow-default profile. This is not malicious-code escape resistance or
all-macOS-version certification. No real provider interoperability was tested.

[Linux capability run 41068155623](https://github.com/tya5/shellboy/actions/runs/41068155623)
at branch-only SHA `60a4749` succeeds on Ubuntu 22.04 x64 / kernel 6.8.0-1070-azure
with bubblewrap 0.6.1. It installs bubblewrap in the ephemeral runner and checks
read-only `/`, writable work/temp binds and direct TCP denial in `--unshare-net`.
The validation-only workflow is **not merged into main**. A complete Linux
proxy bridge, owner CLI connectivity and stopping were not verified together;
Landlock and WSL2 are also unverified. To keep this follow-up bounded, the guide
defers that executable recipe rather than extrapolating from the capability test.
Windows ACL/Firewall/AppContainer/VM options are conceptual, unverified here.

The three cleanup lines were checked against the existing `thread delete-preview`
and `thread delete` contract (no live/stopping Runs, matching descendant choice)
and usage's exclusion of deleted Threads. The User Guide typo and its Japanese
safety-section link were checked for alignment. Rust and workflow changes are
excluded from the main-bound documentation commits; standard checks and exact
main CI remain separate validation gates.

### Related #63 validation history

The Windows running-image fix is recorded in [publication](../development/publication.md#windows-running-image-replacement-follow-up-63).
At `b16f414`, local full standard check first failed the existing TUI repaint
assertion `real_tui_accepts_text_renders_proxy_response_and_exits_cleanly`;
the unchanged same-SHA full rerun passed. Main CI
[41063015359](https://github.com/tya5/shellboy/actions/runs/41063015359) passed
macOS/Linux on attempt 1. Windows attempt 1 timed out in
`a_long_turn_can_reduce_again_after_successful_tool_work`; failed-job rerun
attempt 2 passed that test but timed out in
`partial_uploads_reduce_on_the_second_failure_and_keep_the_retry_budget`.
Same-SHA failed-job rerun attempt 3 passed. No Rust/test changes or automatic
retry suppression were introduced; the timeout causes remain unresolved.

## Windows retry fixture watchdog follow-up (2026-10-30)

Scope: response_retries and response_upload_recovery fixture-only guards and
Changed-driven waits. No product timeout/retry policy or success predicate is
changed. Main run41063015359 attempt1 failed long-Turn post-tool HTTP arrival
(already60s); attempt2 failed partial-upload Control shutdown (5s). Logs were
inspected separately; load remains a hypothesis. Attempt3 is observed separately.
Native macOS arm64/Rust1.99.1 full standard check passes1666/0/32, layout88,
Python6, formatting and strict all-target Clippy. The exact test/document tree
3b45c3c passes independent native Windows four-thread manual runs
[41067174706](https://github.com/tya5/shellboy/actions/runs/41067174706) and
[41067200942](https://github.com/tya5/shellboy/actions/runs/41067200942), both
first attempts, including both named failures. No product source or workflow
changed. Original b16f414 attempt3 succeeded; that does not erase attempts1/2.
This follow-up changes validation prose only; final main CI remains pending.

After conflict-free rebase onto main17c4271 (#41), exact combined source d72155f
passes Windows four-thread runs41069488710 (attempt1) and41069483605 (attempt2).
The latter's attempt1 failed an unrelated existing lib fixture,
model::http::clients::tests::control_conversations_reuse_owner_client_for_chunked_sse,
at its five-second completed-Turn observation guard (clients/tests.rs:589); its original log
is retained and only that same-SHA failed job was rerun. The fixture was not
changed. Local full check on d72155f first failed unchanged tui_process at its
post-index model-wait footer, then passed without source changes:1679/0/32,
layout89, Python6, fmt and strict Clippy. Neither failure is claimed fixed.
Final main CI remains a separate gate.


## #59 D-006 review clarification

The follow-up changes CLI/design prose plus F6 sender_fields only. A regression
requires the unknown kind unchanged, the old-record/missing-evidence explanation
in both fields and original-page lines, and no fabricated self-asserted label.
No conversation metadata/band/renderer code is modified. Native macOS arm64,
Rust1.99.1: RUST_TEST_THREADS=2 sh scripts/check.sh passes1680/0/32, layout89,
Python6, fmt and strict all-target Clippy. The added F6 regression and existing
sender-only/TestBackend preservation test pass. Two prior default-concurrency
full checks failed unchanged real_tui_accepts_text_renders_proxy_response_and_exits_cleanly:
one lacked the unpaused index fact, the other missed the subsequent model-wait
footer. Their original logs remain outside Git; no test was skipped or weakened,
and a lower-concurrency success does not establish the failure's cause/fix.
Final main CI is a separate gate; physical-terminal F6 remains unqualified.

## First-run configuration (#69)

2026-10-30. Native macOS ARM64, pinned Rust 1.99.1. Local standard check
`export PATH="$HOME/.cargo/bin:$PATH"; sh scripts/check.sh` passes after rebase.
Seven focused integration tests in `tests/config_setup.rs` cover standalone
subprocesses with temporary HOME/USERPROFILE/APPDATA/LOCALAPPDATA/XDG paths,
explicit/relative configuration paths, missing files/defaults/keys, unknown
`compact_hint_tokens`, unreadable directory-as-file, endpoint suffixes, template
identity, refusal to overwrite existing/dangling symlinks (Unix), and no owner
storage creation. The report and owner cases also check source metadata and
localized first-send or missing-key recovery details without an HTTP connection.

A bounded loopback catalog mock requires `GET /v1/models` and rejects any second
request. Cases include keyed/keyless success, unadvertised model, HTTP 401/404,
malformed JSON and connection refusal. Synthetic key sentinels are absent from
all command output even when returned in error bodies or catalog IDs. No actual
provider, user configuration, paid model/embedding request or user key is used.

[Manual native branch CI 41074920861](https://github.com/tya5/shellboy/actions/runs/41074920861)
at initial implementation SHA `45600e0` passes all three ordinary OS jobs. Native
subprocess tests check each OS's actual default-path environment resolution;
Linux additionally checks HOME fallback without XDG_CONFIG_HOME. The later exact
template-placeholder follow-up is locally checked, and final combined-source
main CI is still a distinct gate, not replaced by this older branch run.

TestBackend covers the configured/no-notice case and missing-configuration
facts, template and next actions, including after a rejected first send. An
actual disposable macOS PTY (no provider) verifies missing default config and
an explicitly selected empty config, source paths, Japanese first-send failure,
and retained setup text after a full repaint. ANSI/OSC cursor/hyperlink updates
are accounted for rather than requiring repeated unchanged text in raw diffs.
Paths with spaces are exercised. Empty-key presence and keyless behavior are
also checked independently of UI rendering.

No Windows/Linux physical terminal or particular Ollama/LM Studio release is
qualified. The keyless example requires a server supporting catalog plus
Responses; a catalog GET cannot prove chat compatibility or billing behavior.
AGENTS existence display, OAuth/keychain, provider-specific templates and an
interactive wizard remain outside this first version. Explicit missing/unreadable
config files retain the existing strict loader error; use `config init` with the
same `--config` before startup. No existing configuration or installed binary
was changed by these checks. Installer guidance is a source/output change for
the next release; old v0.3.0 assets are not modified.

### Path-safety follow-up and local rerun history

The initial seven setup tests are followed by a Unix-only non-Unicode path test
(eight on Unix, six on Windows). A disposable-HOME reproduction found a JSON
serialization panic when init reported a non-Unicode configuration path.
`eed67fe` rejects that unsupported path before file I/O and uses display-safe
UTF-8 for diagnostic directory paths. All eight focused tests pass locally;
no user path/configuration was used or modified.

The local combined check at `453c5e0` failed the existing unpaused-index repaint
assertion in `real_tui_accepts_text_renders_proxy_response_and_exits_cleanly`;
`bb7e29b`, differing only in documentation reconciliation, passed the full
standard rerun without Rust/test changes. Its exact-source three-OS main CI
[41077938813](https://github.com/tya5/shellboy/actions/runs/41077938813) also passes.
The same pre-existing repaint assertion recurred in the default-concurrency
local full check at `eed67fe`, while setup tests, fmt, Clippy and other tests
passed. No timeout, assertion or test skip is changed. A bounded full recheck
uses `RUST_TEST_THREADS=2`; report that environment/result separately and do not
claim it diagnoses or fixes the repaint issue. Final-source ordinary main CI
remains a distinct gate for the path-safety follow-up.

### #69 review follow-up

Replace short elapsed-time assumptions with 60-second watchdogs and committed
state notifications. Count pending mock connections only after the CLI finishes
or the fixture owner and all owned work shut down; no sleep loop or 100/150ms
negative observation remains. Partial template-write injection verifies cleanup,
retry and non-overwrite. Catalog aliases not advertised by the mock now succeed
with `model_advertised=false` and warnings, per #68 D-009. Eight focused Unix
integration cases and the partial-write unit test pass locally; ordinary final
three-OS CI is still required separately. No paid/provider probe is added.

## #60 submission retention qualification

Synthetic macOS temporary DB/loopback fixtures only; no installed binary, user DB
or paid provider. Full `RUST_TEST_THREADS=2 sh scripts/check.sh` passes1688/0/32, layout89,
Python6, formatting and strict all-target Clippy. Exact frozen-copy metadata validation, source-revision fences and
bounded four-field receipt markers preserve cancellation archives. Sixteen repeated
submitted/admitted sends each release at least8192 logical bytes and leave no
submitted row; exact replay and reopen retain the markers. Old rows are collected
128 then2 through the real history GC path. Unknown/submitting copies survive DB
reopen. Cancelled text and attachment position restore without a model send after
copy collection and ordinary GC; late autosave is suppressed, newer edit accepted.
The initial full check failed two old frontend expectations that all accepted
copies remain forever. Their replacements retain canonical-text/trace/edit/zero-
shell assertions, assert receipt binding and admission, and require copy retention
when admission is still uncertain. Final exact main CI remains pending. No
physical-terminal crash or real-provider qualification; receipt watermark scan scalability is unmeasured.


Combined with #69 base bd75c9a, exact #60 source7d34cbe passes the full standard
check1698/0/32, layout90, Python6, fmt and strict all-target Clippy on native macOS
arm64/Rust1.99.1 with RUST_TEST_THREADS=2. The first combined full run failed the
existing tui_process unpaused-index repaint at tests/tui_process.rs:137; the
same-SHA/same-environment full rerun passed without Rust/test changes. Preserve
that failure independently; no timeout/assertion is weakened or failure cause
claimed fixed. Only appended documentation conflicts arose during rebase and
both #69 and #60 histories are retained; runtime patches are unchanged.


## #60 indexed fence follow-up

Thread isolation and EXPLAIN QUERY PLAN are checked against the actual generated
fence SQL, requiring SEARCH binding USING INDEX receipt_target with a target-
Thread equality and rejecting a binding table scan. No schema/index is added.
Native macOS arm64/Rust1.99.1 RUST_TEST_THREADS=2 standard check passes1699/0/32,
layout90, Python6, fmt and strict all-target Clippy. Native main CI remains
a separate pending gate; prior #60 results are not substituted.

## Chat Completions dialect (#64)

2026-10-31. Native macOS ARM64, Rust 1.99.1. Six focused integration tests in
`tests/chat_completions.rs` and synthetic recorded wire traces in
`tests/fixtures/chat/` pass. `RUST_TEST_THREADS=2 sh scripts/check.sh` passes all
local tests, layout, Python gates, fmt and strict all-target Clippy, including
the existing Responses suites. Dependency versions/lockfile are unchanged;
test-only Tokio test-util enables controlled time rather than a short wall-clock
negative assertion. Core schema/tables/workers/queues are unchanged.

Observed with no provider credentials and only loopback mocks:

- Request projection preserves instructions, images, assistant text plus grouped
  calls, associated tool results and effort; reasoning/encrypted replay is absent.
  Responses projection is unchanged. Default API, strict enum/config validation,
  API-root suffixes and unchanged catalog/embedding paths are exercised.
- Literal SSE traces are fed across byte/chunk boundaries; multiple calls arrive
  interleaved by index and arguments concatenate. Text/JSON success, incomplete
  length and EOF, explicit context error, invalid JSON message/choice, metadata-only
  empty text and ignored post-terminal junk retain the correct terminal facts.
- Actual HTTP requests target /chat/completions with existing Thread session headers.
  HTTP 400 context codes, 429 and 503 preserve status/classification. A socket held
  open after a text delta uses a paused/advanced test clock to prove the shared
  inactivity timeout; 60-second watchdogs and notifications bound waits.
- A usage footer received before a lost DONE remains on the failed attempt. Valid
  counts map to existing scalar fields; missing counts and missing usage stay
  unknown rather than zero or a synthesized total. No catalog/error sentinel is
  used as a credential or real model.
- Real Core handles 503/429, executes two harmless echo tools, sends their results,
  then handles a second Turn's explicit context error via the existing adopted
  reduction path. Tool groups remain atomic. Saved cached usage is 200 with one
  unknown completed-attempt counter, as supplied by the fixtures; usage get and
  the common F6 field projector expose that distinction. Persisted input-character
  sizes match actual serialized Chat messages, not discarded reasoning items.
  Model-list output exposes the chosen API and unavailable reasoning features.

No real Gemini, DeepSeek, Mistral or any other provider, paid/cache-effectiveness
probe, native Anthropic/Gemini API, physical Windows/Linux terminal, or installed
owner/binary update is performed. Gemini's guide example is unverified. Vendor
reasoning_content/opaque tool metadata and generic extra_body/cached_content are
not implemented; only the documented standard shape is qualified. These mocks
cannot establish real-provider compatibility, caching or billing behavior.
Final combined-source three-OS main CI remains independent evidence.

### Related #69 reviewed main gate

Review fixes and the path-safety follow-up landed at `bd75c9a`. Main CI
[41081171111](https://github.com/tya5/shellboy/actions/runs/41081171111) passes:
macOS/Linux succeeded initially; Windows attempt 1 timed out in three existing
`revisit.rs:109` waits (`pending_revisit_waits_for_owned_background_shell_then_fires`,
`registration_racing_normal_completion_is_either_delivered_or_rejected_as_terminal`,
`stopping_a_held_request_drops_pending_without_firing`). Same-SHA failed-job rerun
attempt 2 succeeds. No unrelated test/assertion was changed; rerun success does
not diagnose or fix those failures. Earlier local TUI repaint failures and the
separate initial main gate are retained in the #69 record.

## #65 noninteractive exec qualification

Nine native CLI loopback-owner/mock cases pass locally on macOS ARM64 using
only temporary stores: stdout exact UTF-8 JSON with stdin/Schema instruction,
reasoning excluded, default external_cli sender label, two saved repairs and raw
failure, repair success, recovery without implicit retry, timeout leaving the
pre-existing Run and queued input alive, and input appended before a real shell
tool boundary on an active Turn. Absent owner and invalid/unsupported Schema
have distinct stderr-only failures and create no owner data directory.
Native macOS arm64/Rust1.99.1 RUST_TEST_THREADS=2 full standard check passes
1713/0/32, layout91, Python6, fmt and strict all-target Clippy. Four Schema unit
regressions cover unsupported semantics/depth, shape/Unicode constraints, exact
integer lexemes, escaped keys/duplicate semantics and work exhaustion. Final-only
pagination/cursor separation and unchanged ordinary history/serialized defaults
pass. The native UTF-8 case checks the complete70KiB exec output while ordinary
history get remains64KiB-paged. An earlier expanded fixture incorrectly compared
that first ordinary page to the whole answer; its corrected assertion requires
the true prefix/cursor while retaining complete exec JSON equality.

Numeric spelling is preserved verbatim instead of reserializing through f64.
A temporary local raw_value-feature experiment was discarded to avoid affecting
Core serde behavior; Cargo.toml/Cargo.lock are unchanged. The final bounded
scalar-span index follows complete existing serde_json syntax validation and
checks decimal integrality exactly. Out-of-range parser numbers/resource limits
fail explicitly; no unresolved Schema keyword is silently accepted.
No real provider or physical-terminal execution is used. PowerShell7 example is
documented; native Windows/Linux qualification and exact main CI remain pending.


## #65 combined-source and native qualification (restored)

Source6b2f5c9 combined with Chat maine65baaa passed the complete local standard
check1719/0/32, layout92, Python6, formatting and strict all-target Clippy on native
macOS arm64/Rust1.99.1 with RUST_TEST_THREADS=2. This reconstructs the intended
872fbf7 qualification from its status delta and the retained exact-source local
check evidence, not from the corrupted acceptance copy.
Main872fbf7 CI41098996000 passed Linux/macOS on attempt1. Windows attempt1 failed
storage::cancelling_shutdown_observer_still_closes_and_joins_writer at its2s
shutdown guard; only the same-SHA failed job was rerun and attempt2 passed.
The failure is retained, not diagnosed as fixed. Separate GitHub API502/status
observation lag was not a workflow rerun or test result. No live provider or user
store/binary was used or changed.

## Fact-preserving Chat tolerances (#64 review / D-010)

2026-10-31, native macOS ARM64, Rust1.99.1. Ten focused Chat integration tests
pass, including four new credential-free synthetic SSE traces: complete calls
ending with stop, repeated full shell names, missing call ids and usage chunks
without choices. Feed variants at different byte boundaries; check original
finish_reason and normalization markers, parse complete arguments, preserve
reported usage and unknowns, and keep generated ids stable across chunk sizes
and JSON/SSE decoding. A golden id locks the response-id/index derivation, and
another response or index produces a different id. Replay sends the same ids
for assistant calls and tool results; synthesis is not mislabelled provider data.

The real loopback Core flow now uses stop-terminated complete calls, executes
both harmless echo commands, and verifies the accepted original finish/marker
in persisted assistant_response output, not only a temporary HTTP envelope.
Normalization metadata stays in the normal saved output. An empty usage-only
answer uses an empty message as its fact carrier, not invented text.

Negative cases cover truncated/empty/non-object arguments, empty names, both
response and tool identity absent, a no-choices chunk without usage, and partial
name fragments that must not be repaired into shell. Existing Responses and
Chat retry/reduction/cache-usage/timeout tests remain unchanged in behavior.
Local full standard checks use RUST_TEST_THREADS=2; final rebased source must
also pass the ordinary three-OS main CI gate. No live provider, billed request,
real user config/data or installed binary is used. Real-provider compatibility
is still unverified. Capacity classification is intentionally unchanged: only
recognized string codes, not numeric Gemini/generic OpenRouter/message guesses.


### Bounded Chat audit identity and finish reason (#64)

Source3733142 bounds response IDs to1024 UTF-8 bytes before their audit facts can
be repeated across up to1024 tool calls. Source4e2b71c similarly bounds finish
reason strings to64 bytes before duplication. Both extend the existing negative
case d010_does_not_accept_incomplete_calls_or_guess_missing_response_identity:
a1025-byte response ID and a65-byte finish reason must report input_limit.
These commits did not originally append separate acceptance sections; this entry
reconstructs their coverage from their reviewed design/test diffs, without claiming
an unrecorded standalone run. Exact source4e2b71c main CI41100386417 passed all
three OSes. The prior7c91f15 validation appendix is preserved verbatim above.
No real provider, paid model request, user configuration or installed binary was
used or modified for this synthetic qualification.

## Validation document restoration (#65 High follow-up)

The complete3078-line acceptance record from6b2f5c9 is preserved as an exact byte
prefix, with intended #65 combined-source qualification and the later #64 review
appendices restored after it.872fbf7 had copied status into acceptance; this was
a documentation write error, not intentional pruning. Status was audited against
its6b2f5c9/872fbf7 deltas: only intended overview/qualification counters and the
#64 overview were present, not the displaced detailed validation sections.
Standard Python checks now enforce separate document role headings and content.


## #65 old-owner/final-answer support guard

The client probes final_answer_only decoding with a random missing-node read
before creating a Thread or sending work. Expected target_unavailable proves
argument acceptance; unsupported/closed-wire failures remain owner errors.
There is no Core compatibility parser, automatic downgrade, owner start, transport
mutation replay or schema-repair resend after a final-read rejection.

Synthetic loopback RPC rejection modes cover an old-style owner refusing the
argument before work (exit6, zero Threads/receipts/model attempts), and support
lost after sending (exit6, complete message/Run/Turn/answer IDs, original answer
still readable through ordinary history get, one receipt/attempt and no resend).
The existing nine exec cases still pass, including real UTF-8/paging, active-Turn
append, recovery and non-stopping timeout. A unit check covers InvalidArgument,
ProtocolMismatch and IoFailed final-read mapping while keeping ordinary input
errors as2 and missing-node errors as4. Native macOS arm64/Rust1.99.1 full
RUST_TEST_THREADS=2 sh scripts/check.sh passes1726/0/32, layout92, Python7, fmt and
strict all-target Clippy. Native main CI remains a separate pending gate.
This is a portable simulated legacy rejection, not an installed0.3.0
owner or real-provider run. User data and installed binaries are unchanged.

## OSC7501 program status (#54 / D-011)

2026-10-31, native macOS ARM64, Rust1.99.1. Source initially based on main4e2b71c,
then rebased onto d5f38d9's restored Validation record before appending this entry.
The erroneous status-as-acceptance file is not restored or reused. Rebase to this
point has no code conflict; terminal_links.rs, conversation draw/status-row code
and activity::classify are unchanged.

Eight focused library tests pass: standard-base64 and decoded UTF-8 bounds,
whole4096/title192/msg2048 limits, strict id grammar/length/depth, C0/C1/control/
bidi/default-ignorable removal, exhaustive ActivityPhase mapping, root priority,
32-child overflow and exact all-thread counts, wire diff/idle/eviction/root clear,
strict on/off configuration, visible-only completion acknowledgment, stale auth
attempt generation and actual HyperlinkBackend byte capture outside cell frames.
No progress/query/heartbeat is emitted. Seen metadata is session-only and pruned
when latest completion or stored Thread changes.

Native Unix PTY integration (temporary HOME/config/data-dir and a loopback-only
Responses mock) passes on macOS. It holds the first mock response until working
is observed, executes a real shell that prints a forged OSC7501 error/app/id,
and sees the shell bytes in saved tool-result input, never as terminal records.
It observes hidden completion done, clear on selecting that Thread, HTTP401
blocked with auth kind, normal-exit id-less clear and clean process exit. The
same flow with ui.program_status=off emits no OSC7501 at all. Condition-based
PTY readiness/oneshots and60-second watchdogs are used; no short negative window
or sleep polling is used in these regressions. Cell-frame capture independently
shows sanitized before/after content and no forged report through the renderer.

An installed tmux3.6a was checked with a dedicated temporary socket/server,
empty config and disposable HOME: print before, valid OSC7501 working, after;
wait-for notifications delimit the capture. capture-pane contains beforeafter
and no protocol payload; the isolated server is then released/stopped. This is
real tmux parser smoke, not a GUI/whole-Shellboy receiver qualification. No user
session/config is changed. Installed herdr and TERM_PROGRAM=WezTerm were observed,
but receiver status UI/visual behavior was not qualified. kitty/cmux/herdr,
Terminal.app and WezTerm physical receiver behavior remain explicitly unverified.

Local full check RUST_TEST_THREADS=2 sh scripts/check.sh passes before the
metadata-record rebase; final rebased check and ordinary three-OS main CI remain
independent gates. No new package/version, schema, worker/poller/process or queue
is added to production. All request/owner/data fixtures are synthetic; no real
provider, installed shellboy binary, real owner or private conversation is used.


## OSC7501 persistence isolation and failure retry (#54 review)

Native macOS ARM64, Rust 1.99.1, 2026-10-31; source based on main fdaec1c.
`RUST_TEST_THREADS=2 cargo test --locked --lib frontend::program_status -- --nocapture`
passes all three tests. This includes the existing overflow/priority/seen test
and two new regressions:

- A read-only open failure does not create a missing database, preserves seen
  identities, emits no replacement snapshot and marks status dirty. Retrying at
  the next simulated coalescing admission, without a Changed event, publishes
  the repaired store and prunes obsolete seen identities. The production result
  arm uses this same acceptance helper; existing tick admission remains intact.
- A temporary WAL store contains exactly 10,000 nondeleted Threads: 9,992 historical
  completions plus live/stopping/recovery/failed/fresh/seen/stopped/never-run cases.
  There are 9,999 Runs, Turns and model attempts. With the real persistence worker
  deliberately occupied by an uncommitted Run update, ten production read-only
  projections complete. Each returns working 2 / blocked 1 / error 1 / done 1 / idle 9995,
  five child records and the exact acknowledged completion identity. The
  uncommitted update is never seen; after release/commit, the next read returns
  working 1 / error 2. Writer shutdown and a subsequent TRUNCATE checkpoint return
  successfully with no retained reader. A oneshot and a channel delimit the
  writer hold; 60-second watchdogs, not sleeps or negative timing windows, guard
  the flow. Holding a writer job open is a synthetic test technique only.

The ten observed per-read durations in microseconds are 100828, 109280, 109936,
112886, 106621, 110635, 110225, 115314, 120397, 111846: mean 110796us, minimum 100828us,
maximum 120397us. The timer includes presentation admission/scheduling, read-only
connection open, transaction, full SQL/projection, retained-child title reads,
commit and connection close. This is the ordinary debug test profile, repeated
against the same temporary database, with concurrent local compilation activity;
it is not a cold-disk or release-binary benchmark and no strict timing threshold
is asserted. It still inspects 10,000 Thread rows per projection (O(Thread count));
this fix chooses the review's read-only-connection alternative rather than a
candidate-index migration. It removes that scan from the persistence queue, not
all CPU/I/O contention. The existing two-slot blocking-pool permit stays with
admitted work until it completes, even if its async observer is cancelled.

Projection uses SQLITE_OPEN_READ_ONLY plus query_only, a 250ms busy timeout and
one deferred read transaction; there is no writer-pool call, migration or new
worker/queue/process/poller. Existing classifier, output encoder, frame boundary,
conversation/status-row rendering and off-mode admission are unchanged. All
fixtures use temporary data; no real provider, private conversation, installed
binary or user settings are used. Physical terminal receivers remain unverified.
The full local standard check and final rebased three-OS CI are separate gates.

On source 2b9bd88, `RUST_TEST_THREADS=2 sh scripts/check.sh` passes all targets:
1,737 passed / 0 failed / 32 ignored, integration layout 93 suites, Python 7,
fmt and strict all-target Clippy. The native disposable-PTY on/off/model-shell
OSC isolation regression passes again through the new read path. The final
rebased full standard check and ordinary three-OS main CI are still independent
gates, not inferred from these local observations.


## v0.4.0 preliminary release preparation (#70)

Public v0.3.0 macOS archive and SHA256SUMS were downloaded anonymously with curl
--disable over HTTPS. Manifest hashc8a139f704027220fd51bc173e54aa0e2fbb67fd35e0f9b4eb3859714b447611,
archive1e0010db3a34cd6c159e591d92ffac64062ce793f767972f0518346522d8f5d4,
executable2e9b1c76b6cb959852eaf2f7283051f186f6ca19acf7e4b2168f0b52e09372bb.
It reports shellboy0.3.0; it is public bytes, not a tag rebuild or old candidate.

On native macOS ARM64, the real0.3.0 owner created21 synthetic nodes, completed
work/indexes, one recovery-wait Run and a queued message sent by its real model
shell/issued Origin. Standalone keyword RAG was also created by that executable.
After a fixture-only hard stop and WAL-aware backups, a staging0.4.0 debug binary
opens the copy with schema14 and the complete migration ledger unchanged, RAG3,
conversation search, legacy unknown/model sender facts, held pending input,
old/new saved usage and JSON stdout exec through the loopback mock. New exec
sender is external_cli/self-asserted shellboy exec; owner shuts down0. Five model
and12 embedding calls are local fixtures, not providers or user data.

Initial harness attempt stopped during read-only backup of a checkpointed RAG
file marked WAL but lacking sidecars, before starting0.4.0. The fixture now uses
immutable read-only access only for stopped files with no WAL; conversation WAL
is never ignored. A fresh fixture passes all checks. That initial harness error
is not classified as a product migration failure or hidden as a passing run.

The local macOS installer prototype passes fresh/replacement/backup/checksum
rejection using a real debug executable and stamped scripts. Its other-platform
archive entries are explicit nonnative placeholders, so it is not candidate or
cross-OS qualification. The final matrix must use the actual assembled release
archives and repeat native execution. New Python unit cases reject damaged or
rehashed-but-unbound/template script sets. Ordinary local checks pass1735/0/32,
layout92, Python9, format and strict Clippy on the initial staging tree; the final
rebased source, packaged upgrade, three native installer OSes and exact main CI
remain pending. No tag/GitHub Release/publication/installed-binary change occurs.

## v0.4.0 publication verification (#70)

2026-10-31 JST. Source/tag target is exactly
`dae2ba1fcc46c635edf1b88973ad306dd80960d4`; ordinary three-OS CI 41115910158
and tag-triggered build/publication 41138064021 both pass without reruns.
User-approved issue #70 revised notes equal the published body and retained file.

Native macOS 26.3.1 arm64/Rust 1.99.1 `sh scripts/check.sh` passes before the tag
push: 1,737 passed / 0 failed / 32 ignored, layout 93/Python 9, fmt and strict
all-target Clippy. Isolated validation branch also passes the full standard check
before push. It changes only the read-only manual workflow and public smoke
fixtures, not runtime code, and is not merged into main.

Anonymous curl downloads with curl configuration disabled retrieve all six
public files and match the manifest and independently pinned hashes. All three
archives extract (ZIP integrity checked); the local public macOS binary reports
0.4.0. The actual latest shell installer passes fresh/replacement installation
in a temporary directory with spaces; its backup matches previous binary bytes.
Both latest install scripts equal version-specific v0.4.0 assets.

Native public-byte CI 41139816831 at isolated source
`b28fa7b0d1f8f55f83272bf502d510c49990db86` passes Linux x64, macOS ARM64,
Windows PowerShell 5.1 and PowerShell 7. Each job downloads all six public files
anonymously, verifies pinned SHA-256 plus manifest, extracts its native archive,
runs --version/--help/docs list, checks latest scripts, and invokes the actual
public one-line installer twice in a disposable install path. Every installed
and extracted native version is shellboy 0.4.0, and replacement preserves a
byte-identical backup. There are no failed jobs or reruns.

Exact hashes and observed environments are retained in the
[publication record](../development/publication.md#v040-publication-2026-10-31-jst).
No owner is started/restarted, no real database/configuration is accessed and
no paid provider is called. These public-byte checks are not three-OS synthetic
upgrade tests or qualification of all physical terminals/real providers.
A later separately authorized user installation must not restart the live owner.


## Semantic retrieval guidance and omission notices (#71)

2026-10-31, native macOS ARM64/Rust1.99.1, source4711c89 on base fcb8d78.
`cargo test --locked --lib compaction::edit::` passes28 tests, including saved
marker checks for configured/unconfigured embeddings and explicit/maximal
omission. Default/unconfigured notices remain keyword-only; configured ones add
the exact history search command, embedding-request cost and coverage caveat.
Tests preserve original node endpoints and side-effect warnings. Valid embedding
settings use a synthetic loopback URL but make no HTTP/model/embedding request.
`cargo test --locked --test integration docs_cli::agent_semantic_search` passes
with the guide extracted through the actual worktree executable's owner-free
`docs get --id shellboy/agent-guide --section when-semantic-history-search-helps`.
The five situations, cross-conversation safety/cost notes and all three examples
are checked; commands from both saved notices and the bundled guide are parsed
by the actual CLI argument parser (including global search, Thread scope, hybrid
history RAG and rag get --ref). The binary needs neither config nor a data-dir.
Both new async tests have only a60-second watchdog; no sleep, timing comparison
or real-provider experiment is introduced.
`RUST_TEST_THREADS=2 sh scripts/check.sh` passes1,739/0/32, layout93, Python9,
fmt and all-target strict Clippy. Rebased full check and ordinary three-OS CI
remain independent gates. Search efficacy is not established by a mock: the
reviewer's read-only one-week plan in issue71 comment6535408537 separates
attempts/results, explicit cross-Thread searches, global cross-Thread usage,
post-reduction retrieval and evidence actually used in decisions. No telemetry,
indexing-policy change or user-data scan was added for this observation plan.

Initial guidance-only line-count audit against fcb8d78: status1258 -> 1274 (+16/-0);
acceptance3335 -> 3366 (+31/-0). Both originals remain exact byte
prefixes; role headings are preserved. No validation history was replaced.


## Independent auto-history policy (#71 required4)

Added after the initial guidance gate, on native macOS ARM64 / Rust1.99.1.
Two new60-second-watchdog integration tests exercise real temporary SQLite/vec
and a loopback embedding mock. No latency or negative-observation window is a
pass condition. With auto_history=false, new node/raw admission and previously
pending automatic work send zero embedding requests. Existing vectors survive;
search explicitly returns indexed-only/degraded coverage, including empty results.
Explicit backfill reauthorizes matching held jobs/bootstrap; rebuild creates a
new active space while preserving old vectors; probe remains available. Mock
request counts distinguish these explicit charges from prohibited automatic work.
Standalone material semantic indexing/search remains functional with embedding
settings retained; history-scoped hybrid RAG warns of disabled coverage, whereas
standalone material search is not degraded by this history-only setting.
Config tests check strict bool/default true and config check's flag; IndexStatus
reports it. Existing TUI search and caller-disconnect suites pass with the new
HistorySearch result object, whose hit/provenance fields are unchanged.

The first full run failed in the claim unit's minimal in-memory DDL because it
omitted the existing authorized_watermark column now read by the policy filter.
A focused run initially still used that earlier fixture; the DDL was then aligned
with current schema and the focused test passed. No runtime schema, migration,
compatibility fallback, test timeout or retry suppression was added.
Full `RUST_TEST_THREADS=2 sh scripts/check.sh` passes after the fix (1741/0/32),
layout93, Python9, fmt and strict all-target Clippy. Rebase and final three-OS
main CI remain separate gates. Real provider/cache/billing behavior and actual
one-week usefulness are unverified. Existing indexing policy and metadata fields
are reused; no new telemetry, queue, worker, dependency or user-data modification.

Final record audit against base fcb8d78: status1258 -> 1289 (+31/-0);
acceptance3335 -> 3400 (+65/-0). The old files remain byte-for-byte
prefixes; role headings and all prior histories are retained.

## #73 bounded explicit summary qualification

2026-10-31, native macOS 26.3.1 arm64/Rust 1.99.1. Full standard check
`sh scripts/check.sh` passes: **1,745 passed / 0 failed / 32 ignored**,
layout93, Python9, format and strict all-target Clippy. New configuration, CLI
mapping/owner validation and config-check diagnostics pass in the normal suites.
Only temporary synthetic stores, local HTTP mock responses and disposable
JSONL request logs are used. No user data/configuration or real provider call.

Verified explicit-summary boundaries:

- Four chronological source parts (about 248,000 source text characters) become
  one summary via three intermediate reduce batches and one final reduce.
  The mock JSONL record grows from 0 to 8 lines (four map + four reduce); result
  model_requests is 8, final purpose/constraints appear once, latest published
  state/decision/reason/reference n3 survive, and replay input shrinks. Each
  reduce input is at most 64,000 Unicode characters. Semantic behavior here is
  the mock contract and inspected prompts, not proof about a real model.
- A 2,001-character nonconverging response with effective 2,000 limit is retried
  through four stronger reduce rounds, then rejected with original path and
  source/summary/limit/request facts. Log 0->5 lines; identical explicit retry
  reuses validated raw audits, log stays 5 and model_requests is 0. No truncation
  or partial adoption. A nonshrinking tiny-source summary is also rejected.
- Both 65 map segments and 63 map segments followed by an over-limit reduce
  stop at exactly 64 calls/log lines. The shared budget includes map and reduce;
  original paths remain selected. No 65th request is sent.
- Default 20,000/5% minimum, absolute-only, percent-only, combined limits,
  fractional percentage, 2,000 floor, Unicode character-vs-byte accounting and
  per-call overrides are checked. Zero/negative/nonfinite/out-of-range/unknown
  settings are rejected; limits on nonsummary actions cannot be silently ignored.
  Config check exposes resolved values and rejects invalid limits before a
  catalog request. No paid chat probe is added.
- Existing hidden-source provenance/late-adoption cancellation tests pass; the
  whole-tool-group fixture now includes its final reduce request. Omission
  notice tests assert leave-omitted guidance, bounded history lookup, capped
  opt-in summary and the context-expansion warning. Automatic policy is unchanged.

New summary tests use only watchdog deadlines, no elapsed-time thresholds or
sleep-based correctness claims. Development checks caught stale old notice-text
expectations and a CLI Boolean-group requirement that alone did not enforce
summary-only flags; explicit local and owner checks plus updated assertions fix
those cases. Later full checks pass; these are not suppressed or ignored tests.
Native Windows/Linux results are tracked in issue #73 separately from local checks. Real-provider
summary accuracy, very large real histories and actual paid request billing are
not qualified by these loopback mocks.


After rebase onto `a5a08b1` (#71), the full standard check passes locally again:
**1,749 passed / 0 failed / 32 ignored**, layout 93/Python 9/fmt/strict Clippy.
Config check retains both auto_history and compaction facts. Omission guidance
retains #71's keyword baseline, conditional semantic hint/cost/coverage warning,
and new #73 capped opt-in summary. All old conditional-guidance tests remain.
Append-only documentation conflicts and adjacent single-line output/notice
conflicts were resolved by keeping both contracts. The first integration edit
accidentally removed file tails; parse checks caught this before push. Complete
upstream files were restored with only scoped #73 changes; the successful full
integration check follows that repair. No truncated code or tests are accepted.

Record audit against the new base `a5a08b1`: status 1289 -> 1298
(+9/-0), acceptance 3400 -> 3464 (+64/-0).
The complete previous status body and byte-for-byte acceptance prefix remain;
no historical evidence or role heading is replaced. Exact-source native CI is
recorded in issue #73 separately from these local checks.

## #41 D2-only main7393ccb integration qualification (2026-10-31)

Candidate37e0929 contains D2 through4ce6913 only, merged onto main7393ccb.
No E/F/G modules or schema15/16 migration is admitted. macOS arm64, Rust1.99.1,
`CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=2 sh scripts/check.sh`:
first run passes library911/0/13 and integration906/0/17, then fails termination
6/1/1: `actual_parent_shell_pty_close_kills_term_ignoring_owned_groups_without_force`
finds no shutdown scope=signal diagnostic (all preceding saved-cleanup assertions
passed; bash/zsh retired after about2.02s). That run is not a successful standard.

At identical source the focused native PTY rerun passes1/0, then a full standard
rerun exits0: library911/0/13, integration906/0/17, termination7/0/1, crash3/0/1,
combined1827/0/32, layout93/Python9/fmt/strict all-target Clippy. Private logs are
`.local/issue-41-d2-admission-standard.log`, `issue-41-d2-termination-recheck.log`
and `issue-41-d2-admission-standard-recheck.log` in the development root. The
intermittent diagnostic cause is unproven; rerun success is not a causal repair.
Historical D1/D2 P2/P5 figures retain their original source scope and do not
qualify latest-main CPU behavior or another OS. Main CI/Windows terminal/new
long measurements are unexecuted. #71's actual auto_history-off integration
tests are retained and included in the passing standard.

## Held automatic-index status and wire defaults (#71 Low review)

2026-10-31, native macOS ARM64 / Rust 1.99.1, based on main 7393ccb.
`cargo test --locked --test integration index::auto_history -- --nocapture`
passes 2 tests; `cargo test --locked --test integration protocol::index_status_additive`
passes 1. The mixed fixture contains a pending source authorization, bootstrap
input, automatic vector job and explicit work. On/off projections distinguish
pending from held_auto_history, including selected-space exclusion of pre-space
metadata. Explicit reauthorization moves applicable entries back into pending;
completion yields zero held and pending entries. Synthetic running/failed rows
retain their counters. Status observations do not increment the loopback proxy's
request count; only the four explicitly authorized inputs send requests.
The existing automatic-off/bootstrap regressions are retained, with held entries
now asserted separately instead of as pending. All async additions have only a
60-second watchdog, no latency condition or short negative observation window.

Wire tests cover omitted/default fields, explicit true/false and nonzero held
counts, round-trip output and invalid value rejection. Configuration still
defaults true; missing response fields use only the explicitly requested serde
defaults, not a fabricated observation of an old owner's effective policy.
Unrelated required fields remain required. D-016's accepted HistorySearch object
shape is unchanged. No real provider/user data, installed binary, owner restart,
new worker, queue, schema or timing suppression is used. Full standard checks,
final rebased source and native main CI remain independent gates.

The full local `RUST_TEST_THREADS=2 sh scripts/check.sh` passes: 1751 / 0 / 32 passed/failed/ignored,
layout93, Python9, fmt and strict all-target Clippy. Rebase and ordinary native
main CI remain separate gates. Record audit against starting main7393ccb:
status1298->1310, acceptance3464->3496; both original byte prefixes
are preserved, with zero deleted lines in either historical record.

## #73 review corrections / D-017

2026-10-31, native macOS 26.3.1 arm64 / Rust 1.99.1. Full standard check
`sh scripts/check.sh` succeeds: **1,755 passed / 0 failed / 32 ignored**,
layout 93, Python 9, format and strict Clippy. All summarizers in these tests are
loopback mocks; no real provider, installed binary, owner or real data is changed.

- Stable pre-#73 map prompt/key/raw validation are reused. Raising output limits
  after an over-limit attempt reuses its map cache: log remains 5 lines and the
  next result reports zero model requests. Reduce policy identity remains separate.
- Map/reduce request defaults are 128/16 and independently configurable (1..4096).
  Preflight with 3 segments / 1 cached / 2 uncached and map limit 1 refuses with
  counts and guidance, original path and zero requests/log lines. After another
  legacy-key cache seed, 2 cached parts plus 1 new map and 1 reduce succeed:
  log 0->2. Cached maps do not consume map budget. A 65-part range succeeds
  under defaults with log 0->66 rather than failing after paying 64 requests.
- A one-map/one-reduce budget stops at log 0->2 independently. Context-limit split
  attempts consume runtime map budget; unknown provider capacity cannot be
  predicted by preflight. Four reduce rounds remain a separate convergence bound.
- Automatic stage 2 uses identical size/reduce limits. A real temporary owner and
  loopback proxy show a 2,001-character map/reduce response rejected at limit
  2,000: two summary request-log lines, zero summary nodes, recovery_wait and
  exactly two conversation attempts (no unchanged resend). No new table/worker.
- The omission notice drops hardcoded size flags and preserves conditional #71
  semantic guidance. Config check exposes both request budgets; validation rejects
  zero/negative/noninteger/excessive values. A request-budget-only section retains
  D-015 output defaults; specifying a single output limit keeps its old meaning.

New tests use 60-second watchdogs, not elapsed-time pass thresholds. Initial
checks correctly rejected old tiny-source success fixtures under the newly shared
nonshrinking rule; those fixtures now use longer synthetic originals or shorter
mock summaries. Their raw/refusal/provenance/tool-once assertions remain. The
existing automatic overflow success cases and new rejection case all pass.
Exact-source three-OS CI is recorded separately in issue #73. Real-provider
quality and billing remain unverified.

### D2-only requalification after current-main #71/#73 corrections

Source2e6973d includes mainb581283 plus reviewed D2 and watchdog-only679774b
(asbd0ff5b). Same native environment/standard command as above; exit0,
layout93/Python9/fmt/strict all-target Clippy pass. Rust915/0/13 library,
910/0/17 integration,7/0/1 termination,3/0/1 crash:1835/0/32.
Private log `.local/issue-41-d2-latest-main-standard.log` in the development
root. The previously failing parent-shell PTY test passes both bash and zsh;
retain the initial failure as unexplained instead of claiming causal repair.
No E/F/G source, migration15/16, paid API, installed update or push is included.
Native main three-OS CI and CI long measurements remain separate unexecuted gates.

### E-only readonly admission: pending native qualification

New focused tests exercise actual browser page/ID-patch and paired current-view
reads while the writer worker is held, plus one WAL snapshot's stale sequence,
pre-open cancellation and retryable query contention. They are prepared, not yet
run on this exact source. This follow-up adds no F/G feature or migration.
Applicable E P3/P5 and native 80/wide checks remain open; existing D2 tests or
moving reads off the persistence queue do not demonstrate those targets.


### #41 E isolated candidate: native proof and qualification still open

Environment: macOS ARM64, Rust1.99.1, native PTY plus fixed-screen decoder;
synthetic temporary data only. E worktree includes main4a6b839; no F/G migration,
paid provider request, default data change or installed binary update.

Six native cases (80/140 columns × dark/light/NO_COLOR) pass external CLI rename,
addition/deletion without explicit reload, selected screen anchor retention,
selectability of the added row and normal exit. NO_COLOR emits no chromatic SGR.
Raw terminal bytes, screen text and binary hashes remain private local artifacts;
the binary digest is75f34ac64f4a00ca6ae84c0ac0795d2d265be0ddf242d54b9f4f3a07fec1cceb.
These observations cover E product source20f424f plus UI-deadline plumbingca27ff3;
subsequent changes are test helper/admission-fixture changes, not a new native
binary claim. No Windows GUI/terminal success is implied.

Initial standard:1880 passed/0 failed/32 ignored, layout93/Python9/fmt/strict
Clippy. Later qualification failures are retained: duplicate helper registration
(Clippy), then `frontend_first_send_is_saved_and_later_draft_survives_shutdown`
(the automatic title was visible before path admission). The latter is being
replaced with an actual admission wait plus a deterministic intermediate-state
regression. A final standard run is required after that correction.

#77 helper bytes are copied exactly fromc2a5c9e into the lib/integration harness
scope. Its current policy scanner finds zero raw test guards in E browser,
snapshot, refresh and frontend_reactivity files. Existing unrelated guards in
`tests/frontend.rs` remain owned by #77; this increment replaces the affected
first-receipt/shutdown and shared-next-update guards, not a file-wide exemption.
P3 actual cost/baseline comparison and P5 CI observations remain open. E is not
main-integrated or pushed, and no ordinary E three-OS CI exists yet.


## #75 saved readback qualification

2026-10-31, native macOS 26.3.1 arm64 / Rust 1.99.1. Local standard check
`sh scripts/check.sh` succeeds: **1,845 passed / 0 failed / 32 ignored**,
layout93, Python9, format and strict all-target Clippy. Exact-source native CI
is recorded separately in issue #75; this local result is not an OS/terminal or
real-provider qualification.

- Compact list combines retained operation results, automatic failure records and
  replacements. Synthetic summary, ordinary spill, automatic omission and restore
  show correct sizes/ranges/current-request omission count. Shared replacement
  operations coalesce with representative ID/count; restore does not merge into
  its old omission. Legacy summary text including Unicode/NUL measures exactly;
  missing metrics remain null. thread get includes the latest retained observation.
- Usage [since,until) selects requests/shells by start and Runs by creation, not
  overlap/proration. Boundary, offset-equivalent/nanosecond, empty-window, active
  and unknown-start cases preserve saved-state aggregation/unknown rules. Read-only
  total_changes is unchanged. Existing slow-only usage logging/trigger tests pass.
- Shell list checks scope, state, exit code, literal command substring, pagination,
  insertion watermark and query-bound cursor rejection. A 2,001-row fixture has an
  empty filtered first page at the 2,000-candidate budget, then a matching final
  page; no false terminal page. Snippets are at most 512 Unicode characters, remove
  controls/bidi, suppress obvious credential shapes, and expose no output body.
  Timestamp keys test offsets, lowercase t/z, nanoseconds, leap seconds and unknowns.
- A loopback endpoint records **requests.jsonl 0->0** while all six heavy-read
  commands complete with the writer deliberately gated. One pre-existing receipt
  stays **1->1**, model attempts **0->0**; no observation receipt/provider call.
  Tests use 60-second watchdogs only, not speed pass/fail thresholds.
- EXPLAIN QUERY PLAN seeks every persistent source for compact/usage/shell queries,
  including spill association, both shell scopes and period filters. SCANs of
  materialized/JSON iterators are not shared-table scans. Scalar time ranges were
  added after the tuple-only expression-index query correctly failed this test.
- dbstat on 5,000 rows per indexed source / 4KiB pages: shell_started_readback
  118,784 B; shell_owner_started_readback 139,264 B; compact_operation_thread
  221,184 B; automatic_compaction_turn 217,088 B. Fixture IDs are short (t/other,
  sNNNNN, opN, aN); UUID/other real datasets differ. These are B-tree sizes, not
  whole-file/schema-text overhead or a storage guarantee. Two shell entries and
  one eligible partial receipt/automatic-attempt entry are the explicit write cost.
- Startup migration15 is index-only; no source rows/body copies or new workers.
  Partial JSON predicates tolerate malformed metadata during index construction.
  Existing quick_check still rejects CHECK-corrupt owner startup after preserving
  its rows; it is not weakened. Old-version fixtures remove the new indexes when
  deliberately constructing old schemas, rather than making migration idempotent.
  Public-v0.3.0 upgrade helper now has explicit expected-new-schema14/15 handling;
  the public-binary upgrade script was not rerun as part of this readback task.

Initial checks found and corrected new-field/exhaustive-match compile errors,
index-seek and credential-header cases, plus old-schema fixture preparation.
The existing frontend::persisted_output_identity_is_delivered_before_each_history_window
watchdog also failed once (Elapsed/RecvError); unchanged isolated and full reruns
pass. Cause remains unproven, not claimed fixed by this task. No retries/timeouts
were relaxed to hide it. No user DB, installed binary, owner or public tag/Release
is changed. Real-provider billing/quality and giant real-history latency remain
unverified; readbacks report retained facts, not recovered deleted data.


### E+#75 complete local standard (a0d8865)

Native macOS ARM64, Rust1.99.1, `CARGO_BUILD_JOBS=2`, `CARGO_INCREMENTAL=0`,
`RUST_TEST_THREADS=2`: `sh scripts/check.sh` passes1891/0/32, comprising lib965/13
ignored, integration916/17, termination7/1 and crash3/1. Layout93, Python9, fmt
and strict all-target Clippy pass. This follows the deterministic pending-title
regression1/0 and the earlier exact-source3e09e48 standard1881/0/32. The two
intermediate finalization failures remain in the preceding record.

The merged main15037c1 includes #75/schema15 and the shared finite presentation
pool. #71 and Program Status source paths have no E changes; #54's conditional
tick guard is identical to main. #75's run41157762817 is green on three OSes,
not an E CI result. E adds no migration and no F/G implementation. E full P3/P5,
physical Windows terminal UX and E main CI remain open.


### E+#75 native follow-up

The explicit `cargo build --locked --bin shellboy` at sourcea0d8865 and all six
native macOS PTY cases pass after the #75 merge (80/140 × dark/light/NO_COLOR).
The binary SHA-256 is8cd9c247d4deb445c0789eaa7ed499b88d1830a7ff86000e78d300a46a599bbf.
Real CLI rename/add/delete updates the open List without manual reload; adding
an earlier row retains the selected screen anchor, changes the count, and makes
the new row selectable by Up. Every fixture exits0; no paid/default-store or
clipboard action occurs. This supersedes the pre-#75 native scope for these
specific behaviors, not physical Windows UX or full performance acceptance.


The measurement-review branch63a7f17 standard run passed lib965 and Python20,
but integration had915 successes/1 failure: the paired-browser fixture saw
browser sequence77 and current-view78. Its initial gate accepted a metadata-only
patch without proving the selected-row excerpt observation had completed.
Initial-work overlap is the working explanation, not a proven product cause.
Wait for the actual selected excerpt result instead; retain the exact one-observation/shared-sequence/no-reload
assertions. No product cadence, timeout or sequence fence is relaxed. New focused
and complete qualification is pending; the original failure log is retained.


Focused follow-upc19e5c1 passes1/0 for the exact paired-header/browser integration
case after requiring the selected excerpt result. Its exact shared-sequence,
one-observation and no-reload assertions remain intact. A full check on the
final review branch is still required; one focused success does not prove the
intermittent cause or complete E's performance gates.


### Stronger E selected-observation gate: complete check

Measurement candidate d3b611d passes the complete standard check1891/0/32,
layout93/Python20/fmt/strict Clippy, including the corrected paired-observation
fixture. Its Rust sources/tests/migrations exactly match E cut42bab84. This is a
new complete result, not an isolated rerun used to hide branch63a7f17's failure.
The initial-overlap explanation remains provisional; all strict assertions stay.

A final guide audit found the old TUI sentence calling the list a fixed snapshot.
Correct that sentence and align both User Guides with reactive saved updates,
selection retention and explicit resync. Guides are embedded, so the final review
candidate receives another full standard check after this documentation change.
No Rust UI behavior changes, F/G implementation, push or release is introduced.

## #75 small redaction and usage-boundary follow-up (2026-10-31)

Native macOS arm64, Rust 1.99.1: targeted command_redaction test passes with
synthetic secret-access-key flags (separate/equals), sshpass -p (bare/path),
mysql attached -p (quoted/unquoted), mixed-case credential-suffix assignments,
and PowerShell environment syntax. Ordinary mkdir -p/mysql --port remain visible.
The existing 60-second watchdog applies; no performance deadline is asserted.
Tests inspect returned strings only: no subprocess, provider, receipt or request
log is produced (zero new request-log rows). Usage guidance now explicitly puts
whole boundary-crossing lifetimes on their start side. This does not extend the
heuristic into arbitrary-secret detection. Exact-source standard/native checks
are recorded in issue #75; no installed binary, user DB or owner is changed.

## Noncontrolling EOF diagnostic observation (2026-10-31)

Main 912b2e2 run 41160166609 attempt 1 failed on macOS because the EOF test required
a scope=signal diagnostic row; Ubuntu/Windows passed. The same-SHA failed job was
rerun as attempt 2 before changing the test; its result is retained in issue #75.

Diagnostics enqueue uses sender.try_lock and try_send, incrementing a dropped
counter on failure. Orderly shutdown closes the sender and joins the writer, so
accepted rows are drained, but rows dropped before admission cannot be recovered
by waiting. The EOF test therefore keeps all read-only DB state, saved tool result,
success exit and native process-group cleanup assertions. It validates any retained
signal diagnostic as terminal_lost/begin, without requiring a row or substituting
log text for durable facts. The other termination tests retain their existing
assertions; this scoped change avoids the worker's separate #77 work. No runtime
logging contract, timeout, transport retry or shutdown implementation changes.

Native macOS arm64/Rust 1.99.1: the exact EOF test passes. Full standard-check,
role-test and exact-source native CI results are recorded in issue #75. Fixtures
use temporary stores/processes, not the installed owner, real data or providers.

## #78 selected README overview (2026-10-31)

The user's latest final-source comment supersedes the old issue-body/attachment
hashes. User selection is candidate C: reduced to 89 colors; mean absolute channel
error from the original is about 1.0/255 (measured 1.0024/255). The user compared
the images visually and confirmed no discernible difference. That is user visual
acceptance, not an assertion that palette quantization is pixel-lossless.

| Image | Bytes | SHA-256 |
| --- | ---: | --- |
| Original final source, outside Git | 1,739,810 | `951579fba21b4c402b08aaf6ad1ad202e3c95ec78478d2ca65e557e7a46c7216` |
| A: lossless comparison, outside Git | 1,444,851 | `2a31b67e6757b4ea27fa4cd3ad6765c781a0994784dbbeb3932e9fe70d6fd66c` |
| B: high comparison, outside Git | 827,044 | `7ad3fc3663799d0998e0d84fb148982689390fb0a179ed1717ec9bc9e85f792f` |
| C: docs/assets/shellboy-overview.png | 621,395 | `eccf659fb93d7751afbc2d886a51ca163f03da24808a73bf36ac1413e2119627` |

Local pngquant 3.0.3: B uses --quality=85-100 --speed 1 (256 colors, reported Q96);
C uses 128 --quality=60-85 --speed 1 (89 used colors, reported Q90), with default
dithering. Dimensions remain 1672 x 941; all candidates are fully opaque. Copying
selected C into docs/assets preserves its SHA-256 exactly. The source and unused
comparison candidates are not committed. No external image/model service is used.

The image is directly after the README title with descriptive alt. Removing only
the inserted image and endpoint sentence reproduces the previous README exactly:
intro and Features are retained. The nearby sentence applies configured embedding
requirements to both history and explicitly configured local documents. The
reviewed fork/source/delegation relationships and final wording are unchanged by
layout edits. No embedded-model, offline/free API, all-files indexing or full
external-document-copy guarantee is added. Models still have one shell tool.

On native macOS 26.3.1, local Chrome 156 headless uses GitHub-like image max-width
CSS on light (#ffffff) and dark (#0d1117) backgrounds. Desktop viewport 1000px
renders the image at 850 x 478; CDP mobile viewport 390px renders 358 x 201. All
four cases load the 1672px-wide asset, retain alt/aspect ratio and have no horizontal
overflow. The opaque light image is not inverted in dark surroundings. Local
on-device Apple Vision OCR retains major headings and the final endpoint note.
Actual GitHub GUI, physical phones and screen-reader behavior are unverified;
mobile fine print may require zoom or the retained text. OCR/layout checks alone
are not subjective visual acceptance; the user's comparison supplies that check.

Standard-library tests check PNG hash, dimensions, palette, chunk CRCs,
decompression, placement and textual alternatives without image-library/network
requirements. Exact-source standard/native CI and text-file line-count audits
are recorded in #78. No runtime, user configuration, DB or installed binary change.


### E formal CI / locally corrected E cut (2026-10-31)

[Issue41 comparison report](https://github.com/tya5/shellboy/issues/41#issuecomment-6538392801)
contains the full12-pair table for run41160746679, source main912b2e2→CBC. All
required source/build/window/cleanup witnesses pass; ordinary checks fail on
Linux(two cases) and Windows(one), macOS1891/0/32 passes. Windows native
measurements are explicitly unavailable. No unchanged-CBC failed-job rerun is
used to hide the initial failures.

P2 both sources:600draws/600s,0UItasks/writerUIjobs/ROopens. Maximum1s-bin draws
are1 except macOS80 both2; the latter has6/35 bins with2, minimum draw intervals
0.826665/0.820072s. P5/P5-list both sources:0draws/UItasks/writerUIjobs/ROopens.
Linux produces49.90–50.00commits/s; Mac16.62–17.77 does not qualify the40load.
Mac140 P5-list retained stream totals (including setup/cleanup) show3171lines /
1208chunks(main),3167/1240(E), so lines and commits are not interchangeable.
CPU values/deltas, unknown attachment-GC callers and measurement-scope limits are
preserved in the linked report/artifacts. No full-P2/P5 acceptance is inferred
from nominal job success or average1Hz alone.

The final E-only local cut68304cc merges current mainc950b44 and passes the full
standard:1891/0/32 (lib965/13ignored, integration916/17, termination7/1, crash3/1),
layout93, Python11, fmt and strict all-target Clippy. The16-change shared-snapshot
case and stronger post-drain raw-save assertion pass. This source is not pushed
or run in new native CI. P3 and laterF/G are not established by these results.

## State-based test watchdog migration (#77)

2026-10-31, native macOS ARM64, Rust1.99.1, based on main b581283.
The single tests/support/watchdog.rs WATCHDOG is60seconds. Async guards label the
awaited operation and caller while returning the original Result; existing
saved-progress diagnostics remain. Synchronous PTY loops and DB barrier receives
reuse that budget. Controlled-clock tests check the helper, Retry-After policy,
heartbeat idle refresh and file-worker timeout ownership without native latency
assertions. Production timer/grace/busy settings and runtime behavior are unchanged.

Non-#41 integration/unit files were migrated in separate Core/transport,
presentation, HTTP, lifecycle and native-process commits. The four reported
flaky fixture paths use the shared helper (recovery_paths, response_retries,
response_upload_recovery, attachment_provenance). The ordered invalid-AGENTS
preparation pause subscribes before inspecting saved state and reinspects on
Changed/lag rather than polling the DB every5ms. Existing notification-based retry
and upload waits keep their saved-phase assertions. Negative HTTP observations
count queued connections after the operation's completion signal; channel checks
follow completed operations/persisted phases, with final attempt counts retained.
Explicitly blocked native/DB work uses future polling instead of20/30ms absence.
The former ignored minute-long outage fixture now checks seven explicit failures
and the preserved retry budget with a small test-configured cap; exact delay
policy is checked on a virtual clock, not by counting attempts that fit in61s.
No product limit was changed.

Native shutdown qualification varies five named persisted boundaries: before
Control shutdown, while shutdown awaits a held DB job, while an uncommitted
transaction is held, after Control drains, and while owner close awaits the DB.
The fixture child is really killed (SIGKILL on Unix; TerminateJobObject on Windows).
It contains synthetic completed/running/pending tool facts, not a real provider
or a model request. Reopen verifies original result identity/payload byte equality,
rollback, interrupted running output, not_started pending output, integrity/FK
checks, unchanged shell count and no repeated repair on a second reopen. This
samples transaction/shutdown boundaries, not every CPU instruction or real power
loss. Existing real-native-shell SIGKILL and native signal cases remain.
macOS focused forced-boundary test passes all five positions. Windows is a
separate required native gate, not inferred from the Unix result.

Native disposable PTY coverage uses output predicates, not700ms color samples or
500ms silence as success. Static-idle frame behavior is tested via the deterministic
draw budget. The fixture continues draining its master while waiting for saved
index retry status and runs its deliberately foreign slave writer concurrently
with master draining, avoiding test-created PTY backpressure deadlocks. Escape
uses an unambiguous CSI-u key frame, not a sleep to disambiguate a lone ESC.
The revised real_tui_accepts_text_renders_proxy_response_and_exits_cleanly passes
locally, as do8 attachment-provenance cases, the virtual blocking-worker case and
841 library cases on the intermediate tree. Final all-target/rebased validation
and native CI remain independent gates.

Implementation observations retained separately from product diagnoses: the new
heartbeat test initially held an immutable deadline borrow too long (fixed by a
future scope); the crash expectation initially called a pending result interrupted
(the correct retained fact is not_started); explicit virtual advancement must
pass the timer wheel's tick while a real blocked worker prevents auto-advance.
The first virtual file-worker experiments stalled and their owned shells were
stopped, then explicit advances were corrected. PTY experiments exposed paused
index polling that stopped draining the terminal and a blocking foreign-writer
call; these were fixture coordination failures, not evidence of a product deadline
regression. Clippy rejected duplicate includes of the connection-count helper;
it is now loaded once per integration harness. No test timeout suppression,
automatic retry, reduced assertion or production timer patch hides those failures.

scripts/check-test-layout.py runs the watchdog policy on all native CI jobs and
both standard check scripts. Its seven Python tests cover short/long raw guards,
production exclusion, nested/platform test modules, path overrides, aliases,
comments/raw strings, manual deadlines, and exact allowance growth/staleness.
The checker is lexical, not a full Rust macro expander. The committed reason list
pins existing file/function/fingerprint counts; copying a deferred timeout adds
an unapproved occurrence, and deleting one requires removing its stale allowance.
At the current snapshot135 #41-owned occurrences are deliberately deferred and14
intentional helper/virtual-clock/non-gating workload occurrences remain allowed.
This is not a claim that #41's legacy short waits are already migrated. The
initial #41 diff did not include src/frontend/control_tests.rs; a later read-only
recheck did, so that file's #77 changes were withdrawn. Only src/lib.rs test-module
wiring overlaps the latest #41 file set. No other worktree was edited.

All database/process/provider fixtures use disposable data and local mocks. No
paid API, user configuration, installed binary, live owner, schema/worker/queue or
new package is used. Successful local checks do not replace the required two
three-OS manual branch CI runs and the final main gate.


### Rebased D2 and admission facts

The branch rebased onto main4a6b839, including D2's shared readers. Only appended
status/acceptance sections conflicted; the complete upstream histories were kept
before #77's sections. The exact deferred allowance inventory was reinspected
against the integrated #41 sources:134 deferred occurrences plus14 deliberate
exceptions. A new parser regression prevents cfg(test) arguments/parameters from
incorrectly capturing the following production function. Production-token audit
(excluding test scopes) found no differences in31 changed src files; the remaining
src/lib.rs change is only the cfg(test) shared module registration.

One all-target run exposed a fixture mistake in the observer-cancellation
migration: polling a spawned JoinHandle as pending does not prove its inner owned
worker has been admitted (receipt count0 instead of1). The unchanged substantive
fixture/assertions now live in control::ipc_admission_tests, where it can inspect
existing private active-request/admission-closed facts without a new production
hook. It waits for admission before dropping observation and for shutdown closure
before releasing the blocked DB, then verifies exactly1 receipt and no live
Run/active Turn. The focused test passes. This is not a weakened count assertion
or another scheduling delay. The original integration test was moved, not copied
or dropped. The source checker also rejected an injected1ms test timeout in a new
support file; the temporary poison file was removed after that failure check.


### First native candidate observations

Candidate c2a5c9e passes the rebased local standard check:1852 passed/0 failed/
32 ignored, layout93, Python16, fmt/strict Clippy. Manual branch runs41156089976
and41156092253 both passed macOS/Linux but failed Windows Clippy before Tests:
old Duration and timeout imports remained in Windows-only tests/shell_windows.rs.
These are #77 migration errors, not flaky timeouts; both imports are removed.
Neither failed run counts toward the required two all-OS successful observations.
Azure log download temporarily returned503 ServerBusy/egress limits; a later
job-log read confirmed the exact unused imports. No job/test retry hid the errors.
Native Windows runtime/Job-object execution still requires the corrected gates.


### Corrected candidate native gates

Candidate3460132 passes manual all-OS runs41157071532 and41157073871, both on
attempt1 with macOS/Linux/Windows checks successful. The Windows-only imports
are fixed, and the native Job-object branch is included in its passing standalone
crash target. Rebased local standard check remains1852/0/32 with layout93,
Python16/fmt/strict Clippy. Before integration main advanced to15037c1 (#75,
readback/schema indexes), so these gates are retained as candidate evidence and
the combined final tree will be checked independently rather than assuming the
older pair qualifies new production/schema code.


### Readback combined-tree guard alignment

Main15037c1 added three new raw readback test guards outside the deferred set;
CLI/readonly observations now use the shared async helper and the synchronous
readback test wrapper delegates to shared blocking_recv. Its new storage migration
guard is already60s but src/storage.rs is #41-owned, so that exact occurrence is
recorded as deferred (now135 deferred +14 deliberate). No #75 production code or
migration was changed. Rebase conflicts were only src/lib.rs's appended module
declarations (readback plus cfg(test) test_watchdog both retained) and validation
appendices (complete upstream prefix retained). New combined native gates follow.


### Final repaint capture observation

A local latest-main preflight retained all runtime assertions but caught one
manual-repaint fixture failure: capture stopped at draft bytes before the
footer's pause arrow had arrived. The capture predicate now includes that same
pre-existing arrow requirement, so the assertions inspect the full required
facts rather than race a partial PTY read. No350ms wait or relaxed assertion was
restored, and production rendering is unchanged. Final combined-source native
qualification is repeated after this fixture correction.


### Output-driven repaint refresh

On candidate b387323, run41161117185 passed all three OSes; run41161114836
failed Linux's native PTY while waiting for the post-retry unpaused management
frame. The first requested repaint can precede the asynchronous status reply;
later cursor-diff bytes need not repeat an unchanged label. The observer now
requests a further repaint after actual received output, retains only the latest
clear-frame bytes, and requires all expected labels within that frame. It does
not reinstate120ms settling windows or join labels across unrelated frames. The
same60s guard protects liveness. This fixture failure is retained, not relabelled
as an unrelated Windows flake. Main's independent noncontrolling-EOF diagnostic
follow-up ad6c54b is preserved during rebase; it is not a #77 production change.

## #79 managed clipboard path qualification (2026-10-31)

Scope: keep the existing absolute path field for add/list, expose it in current
request metadata, and report managed lifecycle/missing-file facts with ordinary
unavailable_reason semantics. Existing managed preparation already used the same
successful-send hash comparisons as external files; tests establish that parity
rather than adding a second baseline or immutable-file rule. No permission,
schema/index, export, lease, table, worker or queue is added.

On native macOS arm64/Rust 1.99.1, 25 attachment integration tests pass. A temporary
RGBA PNG is created through save_clipboard_pixels, registered with its ordinary
reference, listed, and read by an actual native shell (sh on Unix; the native CI
Windows fixture uses PowerShell). The path is absolute; Unix permissions remain
0600. Replacing its bytes produces changed=true, before/after hashes and a separate
change notice; disappearance produces unavailable metadata and list reason. After
selection removal and release of existing pins, the same reclamation code deletes
it, with path and clipboard-retention/deleted reason still visible in the list.
Three actual prepared manifests are recorded in a synthetic observations.jsonl
(0 to 3 rows). No provider/HTTP request is made, and list does not create operation
receipts (0 to 0). This is not a real OS clipboard or real-provider format test.

The actual list SQL's EXPLAIN QUERY PLAN requires SEARCH, not SCAN, for selection,
attachment-ref and managed-file aliases, using existing Thread/ID/unique-path
indexes. No extra index is needed. A deliberately held DB writer does not block
the read-only list; ordinary missing external files use the same observation path.
File observations run after ending the read-only transaction through the existing
two-slot presentation admission; they do not pin files or guarantee future access.

New tests use #77's shared 60-second watchdog, with no speed threshold or retry.
Initial validation caught a test argument-type typo and a regression where copying
huge detached paths into new metadata starved the existing 64-KiB exclusion notice
budget. Detached references now keep their pre-existing bounded path notice without
duplicating that path. The unchanged bounded-notice/progress regression test passes.
Full standard/role/bundled-doc checks and exact-source native CI are recorded in #79.

Before editing, origin/main...origin/issue-41/e-ci-review was checked: F6 rendering
and frontend files overlap. Per user authorization, F6 path presentation is deferred
to #41 and recorded in #79; no F6 rendering files are edited here. That is remaining
scope, not a claim of a completed TUI test. The old #78 unpublished draft branch was
removed after user authorization; no tags, releases, installed binary or user DB
are touched by this task. Status/acceptance old lines are preserved and audited.

## E after canonical #77/#79 main integration (2026-10-31)

Exact local source0b7bd73 merges main0d4f63a through79d8be2. On native macOS,
`CARGO_BUILD_JOBS=1 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=2 sh scripts/check.sh`
completed with1904 Rust successes,0 failures,32 ignored, Python18 successes,
layout93 registered suites, watchdog policy, fmt and strict all-target Clippy.
Library969/0/13, integration918/0/16, termination10/0/1, force-kill7/0/2;
other binary/example targets contain0 tests. The raw log is retained privately
as issue-41-e-main77-standard.log. New documentation-only ledger edits are
separate from this exact-source test claim.

Canonical #77 helper wiring occurs once. Removed9 obsolete exact allowances;
retained6 explicit supplied-Instant samples in3 pure UI debounce/coverage tests
with fingerprint/count reasons. They do not sleep or assert a real-time response
budget. #71 auto_history, #54 conditional tick and #79 managed attachment path
contracts remain intact. E adds no schema migration, worker or queue.

This result does not overwrite CBC's failed native Linux/Windows CI, qualify
repaired-source performance, or repeat the earlier6 native UI captures at this
new source. E's remaining gates include repaired-source three-OS CI, Mac P5
40commits/s, P3 and the P2 strict-bin/CPU review. Main remains unmodified by this
work; no new push, release, install or user-data change is implied.

Gitleaks8.30.1 redacted directory scan reported one existing synthetic fixture:
`src/readback/tests.rs:97`, rule `curl-auth-header`, literal
`SECRET-DO-NOT-RETURN` used to assert command redaction. Inspected the fixture and
its negative assertion; it is not a credential. No broad ignore or source change
was added. The E documentation diff scan reports0 findings. Directory scan is
not described as zero findings, and this is not a full-history scan.

## Repaired E CI invocation and source freeze (2026-10-31)

Approved branch issue-41/e-ci-followup77 was pushed at exact7c6f4d6. Corrected
manual workflow41166258538 uses full baseline0d4f63a6bcf90fa9d8b30d8598f7b8e8ca8e52bd
and candidate7c6f4d6e4ee12f0e6bd906504626d781ba751c13. Ordinary3OS and formal
Unix80/140-column windows run together, P2=one producer600s, P5/P5-list=three
producers60s each before/after. Checkout/instrumentation have succeeded; build/
tests are pending. Record final source-matched values later, not as this entry.

The first attempt41166177038 failed checkout because the short ref0d4f63a was
matched as a branch/tag. Saved the failed native job log and cancelled remaining
duplicate checks; it is not a product/P3/P5 failure or a successful test run.
Explicitly corrected to the same full SHA in a new workflow. Preserve both runs.
Windows native jobs may complete successfully by uploading unavailable.json;
that never qualifies ConPTY performance. Main and the installed binary remain
unchanged. #41 comments6538653546/6538662493 distinguish launch/correction.

## Repaired E ordinary three-OS branch gate (2026-10-31)

Workflow41166258538 at exact7c6f4d6 now has all3 ordinary checks successful.
Downloaded native-test-timings artifacts and verified each source_sha, empty
failures and actual harness logs: Linux1905/0/31, macOS1904/0/32,
Windows1780/0/24 (passed/failed/ignored). The real16-mutation test
frontend_reactivity::selected_header_and_open_browser_share_one_changed_snapshot_without_reload
passes on all3, directly addressing CBC's Linux/Windows paired-snapshot failure.
Linux runtime::raw_save_failure_stops_admission_reaps_shell_and_reports_failed_shutdown
also passes, addressing CBC's old8s fixture guard failure without relaxing saved
attempt/shutdown facts. #41 interim report6538791783 records the same evidence.

Native Unix P2/P5 jobs have finished both builds and entered formal observation;
no performance values are available at this checkpoint. The Windows native jobs
upload explicit unavailable.json at both widths, not a ConPTY measurement.
Main admission and main CI remain separate later gates; main is unchanged.

## E P3 direct-read characterization limits (2026-10-31)

The [E qualification record](conversation-redesign-e.md) now contains actual
normal-release before0d4f63a/after0b7bd73 observations:30 samples each, automatic/
explicit titles,128 saved nodes,50 returned nodes/tools and50 List rows. After
uses0 writer closures/1 readonly connection per sample; observed pipeline p95
is8.4079/6.5973ms versus3.2981/2.9446ms before, not a speedup claim.

This does not close P3: legacy CLI request starts/wakes services while the direct
new path does not explicitly start Control; all-worker counters are unclassified.
Record that lifecycle/caller asymmetry and require a matched-services follow-up.
No UI event-loop, future F/G, full-consumer, Windows or pure-SQL-time success is
inferred. Source/binary/controller/fixture failure records remain private and
separate from the frozen public CI candidate. Main remains unchanged.

## Formal repaired E producer3 CI result (2026-10-31)

Workflow41166258538 completes success at7c6f4d6. The
[E qualification record](conversation-redesign-e.md) and #41 comment6539050643
contain all12 same-runner pairs/24 source-matched600s/60s windows and3OS counts.
All16 P5/P5-list windows meet40 saved commits/s: Linux150, Mac53.98–57.05;
0 draws/UI read-task/UI writer jobs/readonly opens,0 model requests. Original
producer1 run41160746679 is separate and not retrospectively qualified on Mac.

P2's average1Hz/0 UI reads does not satisfy its strict policy: Mac140 max1s-bin2
on both subjects,2-draw bins1→88; CPU0.3389→0.3823%. Do not infer the cause or
promise no worsening. P3's lifecycle/caller asymmetry remains open. Green job
status is a fixture/source success, not blanket performance acceptance. Windows
TUI unavailable records, initial short-SHA checkout failure and raw maintenance
work remain explicit. No main integration, release/install or user-data change.

## E matched P3 and real CLI/frontend qualification (2026-10-31)

The [E record](conversation-redesign-e.md) adds matched-startup30-sample direct
costs and actual frontend16-mutation evidence at0b7bd73. Old2 UI writer closures
plus1–2 index next_delay jobs are distinguished; E's corresponding read is1 RO
snapshot. E component pipeline times increase and are not sold as a speedup.
The original unmatched observation remains retained with its limitation.

The actual128-node/50-tool/50-Thread workload uses real CLI/IPC/Changed/frontend,
drawn TestBackend180x40,4 warmups then16 samples:1 executed RO read each,
1 current observation and identical browser sequence,0 page reload/generation
change,50 retained tools. RO p95=4.9858ms; observed Changed receipt-to-draw
p95=496.6643ms. CLI mutation1/index next_delay2 are separate, with exact caller
count/time checksums and0 overflow. Normal owner shutdown completes. No native
PTY, physical Windows or future F/G/full-consumer proof is inferred.
Private prep/example errors are retained and not passing measurements; the
accepted source/harness/file/binary witnesses are checked. Frozen7c6f4d6 and main
remain untouched. E own P3 scope is qualified; later combined P3 remains open.

## #79 read-only connection/file worker separation (2026-10-31)

The initial implementation ended its transaction but retained the read-only
connection while checking paths on a presentation closure. Review correctly
identified that this did not separate DB and filesystem lifetimes. The corrected
reader returns owned AttachmentDetails and explicitly drops the connection. A
second await then runs metadata/open through InstructionLoader's existing bounded
control-file admission, shared with AGENTS/cwd preparation. No pool is added; its
configured deadline and actual-task permit lifetime remain in force. Timeout error
text is generalized from AGENTS-specific wording to control-file preparation.

All 25 attachment integration tests pass locally, including the actual list SQL
EXPLAIN, held-writer progress, current path reads/changes/deletion/retention and
bounded detached notices. A new shared-admission test holds the actual file closure
behind a channel gate, observes the existing permit in use, releases it, and waits
for idle; it uses #77's 60-second watchdog and no speed criterion. The file phase
receives only owned rows, not a connection or transaction. Full standard checks,
role checks, exact-source native CI and record-line audit are tracked in #79.
Tests use temporary files/databases and no provider. F6 remains deferred to #41.


## Unix owner-death lifeline (#82)

2026-10-31, native macOS ARM64 / Rust 1.99.1, main 0d4f63a base. Temporary HOME,
data and loopback Responses fixtures only; no installed binary, real owner,
user data, release or paid provider is changed.

The Unix adapter adds a fixed native guardian, not a runtime worker/queue/table.
Its live PID reserves the model PGID, with the guardian outside both model and
owner groups. A startup-only child creates its private group and is reaped before
publication. Steady overhead is two owner FDs and two guardian FDs per execution;
three close-on-exec socket pairs are launch-only, and group setup temporarily
uses a pipe/two FDs. The status handshake is required to retain the natural-exit /
late-stop contract. No FD is allocated while waiting for the Turn gate. See the
Shell design for post-fork operations and descriptor closure responsibility.

Evidence on this source:
- Native shell suite passes stdin/encoding/profile/env/argv, natural exit,
  nonzero/signal status, backpressure/late stop, descendant cleanup and raw bounds.
  A direct Bash oracle compares SIGPIPE, SIGTERM and nonzero exit/outputs.
  Missing executable failure and no-shebang executable-script fallback preserve
  the launch result. The private mechanism does not add a public CLI helper.
- A subprocess owner starts two real shell groups with sleep descendants. Tests
  KILL only its PID, then separately its whole owner group; both model groups
  must disappear by native ESRCH observation. Test fallback cleanup runs only
  after observation/assertion and cannot make a passing outcome. Cross-execution
  inherited descriptors therefore cannot keep the lifelines alive in this fixture.
- The real DataOwner/Control crash regression now kills only the owner, not the
  shell group in the test. It observes the group gone, reopens the same DB, checks
  failed/unverified shell get with no fabricated exit/signal/forced/group facts,
  retains adjacent call/result repair and confirms no repeated shell execution.
- Full ordinary local checks pass normal Ctrl+Q, SIGTERM/HUP, terminal loss and
  forced shutdown fixtures. Their native identities are observed with getpgid
  rather than assuming shell PID=PGID or PPID=owner after the guardian change.
  Windows Job and its startup repair path are not modified.

Two development failures were retained and fixed: the first shell suite found
that reaping before relaying status could let late stop relabel natural exit;
waitid(WNOWAIT), owner receipt and reap acknowledgment fix the native handoff
without weakening the existing assertion. The first crash observation rejected
transient EPERM as though it must already be ESRCH; it now keeps observing unknown
states and still requires actual ESRCH before success. No short timeout, settling
window, latency assertion or new watchdog allowance was added. New test waits
use the shared #77 watchdog only; existing product stop/drain budgets are reused.

Local full checks passed twice during development (the second: 1,866 passed /
0 failed / 33 ignored, layout 93, Python 18, fmt and strict all-target Clippy).
The subsequent direct-launch oracle passed separately. Final source after native
FD-admission placement/documentation and rebase needs its own standard check and
native three-OS CI, not inferred from these earlier gates. Linux process behavior
and Windows build/tests remain unqualified until that CI completes. Full cleanup
of deliberately escaped groups, protection from deliberate guardian tampering,
absolute stop-time guarantees and stale-PID recovery are not implemented.

## Typed command prefixes and pasted arguments (#84)

Source: task branch `issue-84/typed-command`, based on `72f7889`; macOS arm64,
debug build, synthetic temporary data and loopback SSE only. No provider, user
data, installed binary or release asset is used. The focused composer contract
suite passed 11/11 before final gate qualification.

Repeat the native screen observation with Python 3 plus the test-only `pyte`
package: `python3 scripts/check-paste-commands.py --binary target/debug/shellboy
--out /tmp/issue-84-pty-UNIQUE`. This opens a real Unix PTY and decodes its cells;
80/140 columns each cover dark/light, NO_COLOR and TERM=vt100. It observes
paste-only, pasted arguments followed by a manually entered leading command,
typed command followed by pasted arguments, folded long slash-containing paste,
a literal pasted slash warning and an explicit-send synthetic SSE reply. Only
the #77 60-second hang watchdog bounds waits, not a response-time assertion.

Initial harness observations exposed pyte's differential wide-cell display
exception and blocked shutdown when output was not drained. Those harness
failures are not passing product observations. Final PTY results, standard
checks and native CI must be recorded independently after they complete.
Unqualified: physical terminal/IME/clipboard operation, Windows ConPTY, and
matched-baseline P1 timing (no unnecessary release build for this task).

PTY result (2026-10-31): all eight sessions passed, with 10 screen observations
each and exactly one explicitly submitted synthetic SSE request per session.
The PTY bytes in `/tmp/issue-84-pty-third` were decoded again at Ratatui's
end-of-frame cursor sequence to replace partial-repaint snapshots with 80
complete-frame text captures, without rerunning the TUI. At 80 columns both
warning/retyping lines and the 41-line/1326-character paste chip are readable.
The second harness attempt deadlocked on a blocking master write; bidirectional
nonblocking delivery with the same 60-second watchdog fixes that fixture issue.
No product change was required for these harness corrections. Raw bytes,
`results.json` and `*-complete.txt` remain local synthetic evidence, not user logs.

The first standard check caught an unnecessary transient-prefix difference on
ordinary non-command text in the existing attachment/restart equality test;
tracking is now restricted to leading slash drafts. The same run also hit the
existing persisted-output observer watchdog. Neither failure is erased; the
final standard gate runs with two test threads to bound concurrent memory use.

Final local source `869fa2e` (rebased on `72f7889`):
`CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 sh scripts/check.sh` passes layout 93,
watchdog policy, Python 18, fmt, strict all-target Clippy, and Rust 1,875 passed /
0 failed / 33 ignored. Both previously failing native identities pass.
The final debug binary SHA-256 is
`6179bc85d8146955bc5b01481ee0e8b37ec7b43e951130cd3d147a3993ac2ec3`.
The completed-frame PTY driver passes all eight sessions/80 observations again
on that binary (`/tmp/issue-84-pty-final`); manifest, screen text, raw bytes and
request counts remain synthetic local evidence. No timing threshold is asserted.
Subsequent evidence-only documentation changes do not alter the tested Rust tree.
Native three-OS CI and integration status are tracked in issue #84.

## F isolated session-state primitive

Dedicated F preparation branch based on E10d6df8 ports pure ui/watch from archived
a410fb3 and registers the ordinary UI module. Native macOS/Rust1.99.1 focused
`cargo test --locked --lib ui::watch::` passes7/0/0 (990 filtered out): bounded
seen LRU/uncertainty, completion identity, stale/replaced action targets, stable
category order and local visible ages/sanitization. Formatting passes. No I/O,
new Core state, command, worker or table is added. Runtime Watch/page/lineage
integration, later archive corrections, full standard and F P2–P5/native proof
remain pending. No new feature is advertised or admitted to main by these tests.


## F parent-index preparation (2026-10-31)

On the isolated F branch based on E10d6df8, inspected origin/main e933054's
schema15 and added local candidate0016_thread_parent. Native macOS/Rust1.99.1
`cargo test --locked --test integration storage` passes32/0/0 (907 filtered),
including injected ledger failure rollback, original rows, fresh/upgraded schema
equality, two reopens and covering successor seek. The focused storage library
run passes3/0/0. Synthetic historical fixtures drop the added index before
downgrading; the readback corruption guard now uses the common60s helper and
its old allowance is removed. Formatting/layout93/watchdog policy pass.

The release-note draft includes stopped-owner/full-data backup and schema
rejection guidance. Number16 remains provisional until F admission. This is not
a full standard/strict Clippy/three-OS result; incomplete F reader consumers
currently produce dead-code warnings without suppression. No main push,
installed binary, default-data change, paid API or release.


## F lineage reader primitive (2026-10-31)

The F-only lineage module uses one indexed bounded recursive statement per
actual root, at most two roots, and separates saved Thread ancestry from Run
ownership. Depth8/discovery256 plus one sentinel bound traversal, including
deleted bridges. Lightweight saved native states classify counts; no descendant
title/body/tool/attempt reads are introduced. Changed identities use cached
positive membership or one bounded upward PK query for new/frontier children.

Native macOS focused `cargo test --locked --lib frontend::lineage::` passes7/0/2
(997 filtered). This includes a physically read-only SQLite connection, one
statement per root, unavailable versus exact zero, deleted bridge, cycle/depth/
wide-frontier semantics and query VM work unaffected by10,000 unrelated Threads.
The two explicitly ignored P4 timing/million-sibling observations remain unrun.
The existing presentation-pool/shared consumer broker is not wired to this new
module yet; this is not a working Watch screen or all-consumer P3 qualification.
Formatting/layout93/watchdog pass. Primitive diff secret scan has0 findings.


## F bounded visible Watch details (2026-10-31)

The local F reader now extracts exact-ID saved details, reusing supplied summary
and parent-title facts only within the caller's snapshot. Command JSON, recovery
and answer sources share pre-copy16KiB/row and64KiB aggregate admission; stored
parent labels independently cap at4096 bytes. Existing live-work age/sanitization
helpers are shared with sibling frontend modules, without a public API change.

Native macOS `cargo test --locked --lib frontend::watch_read::` passes9/0/0
(1006 filtered), including large/malformed command JSON, UTF-8 byte accounting,
combined per-row sources, whole-command aggregate charging, unavailable previews,
shared-query reuse and unchanged VM work after10,000 unrelated Threads. Formatting,
layout93 and common watchdog policy pass. Initial private-helper visibility
compile failure and missing required Turn in the new synthetic shell fixture
were corrected; earlier logs are retained separately from the successful run.

This is still local F preparation: no Watch UI/action exposure, new worker or
writer call. Actual presentation-pool wiring, same-snapshot consumer broker,
strict Clippy/full standard, native three-OS CI and F P2–P5 remain unqualified.
No main update, installed binary/default-data change, paid API or release.


## F readonly Watch discovery primitive

The local F candidate now has canonical Watch discovery on a readonly WAL
connection through the existing finite presentation pool/progress admission.
Its sequence is assigned before admission; cancellation is checked before open
and after collection. The transaction ends before title/text projection.
Discovery retains at most4096 candidate metadata rows and128 title witnesses;
this does not bound SQLite's global priority-sort work to4096 rows. Descendant
scopes use the same bounded lineage and explicit truncation/unavailability.
Private cursors bind filter/root/seen identities/watermark; no public wire or
Core operation is added. Diagnostics are supplied by the existing owner, avoiding
a new Core accessor just for this frontend read.

On the combined prepared F source, native macOS `cargo test --locked --lib watch`
passes30/0/0, including9 discovery fixtures (priority outside the first List page,
seen overflow,51st match, Unicode derived titles, deleted bridge, metadata/
witness continuations and cursor root/watermark fences). `diagnostics::` passes
6/0/0. These results describe the complete prepared primitive tree, including
the separately committed session and diagnostics changes, not each earlier
intermediate commit in isolation. Formatter/layout93/watchdog policy and diff
gitleaks pass.

The async page adapter is not exercised through a running Watch frontend yet;
its UI, pool contention/cancellation and shared-consumer P3 proof remain pending.
Four lib-test dead-code warnings currently expose the unwired reader entry and
fields; ordinary non-test builds may identify more. No suppression/full standard/
strict Clippy success is claimed. P2/P4/P5, Watch actions and three-OS native UI
qualification remain open. E main admission still needs separate approval; no
main push, installed-binary change, default data, paid API or release.


## F browser backend integration over E

The existing List observer now owns explicit mode/detail/parent/saved-lineage
scopes for future Watch consumers. Exact-ID summary/title/detail batches reuse
same-transaction evidence; detail cancellation is separate from page scope.
The output-hint helper tracks only already-visible shell owners. Existing List
runtime keeps E's readonly canonical page helper, progress admission, sequenced
shared current-view snapshot and same-deadline priority rule. List skips Watch
summary/detail projection. No UI-thread I/O or new worker/queue is added.

Native macOS checks: browser/read helpers19/0/0 (1019 filtered); shared refresh
5/0/0 (1033 filtered); actual frontend_reactivity6/0/0 (933 filtered), including
16 actual CLI title mutations sharing CurrentView/BrowserPatch sequence with no
page reload, unloaded create/delete, queue/recovery/Run stop and F6/F7 GC paths.
The integration result precedes only the test-only virtual-clock cleanup; product
logic is unchanged by that cleanup. Two imported synthetic deadline tests now
advance paused Tokio time, with no real-time wait/allowance. Formatter, layout93
and watchdog policy pass. No new performance/three-OS qualification is claimed.

The current UI still produces only List observations: Watch summaries/details
are not exposed to users by this commit. The prepared internal detail DTO still
needs actual Watch UI delivery/sequence adoption through the forthcoming shared
browser/count broker. Descendant observer/current-view admission, Watch overlay/
actions, cancellation/contention tests and F performance/visual gates remain
pending. Dead-code warnings for these unwired components remain unsuppressed;
this is not full standard/strict Clippy success or F admission. No main push,
installed-binary/default-data change, release or paid API.


## F runtime candidate9d3494f — local standard proof

Native macOS/Rust1.99.1; product/test Rust source9d3494f (including private Core
guard8206c20). `CARGO_BUILD_JOBS=1 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=2 sh
scripts/check.sh` passes: lib1042/0/15, integration922/0/17, termination10/0/1,
forced-shutdown7/0/2 and three zero-test harnesses, totaling1981 pass/0 fail/
35ignored. Python18, layout93, common watchdog policy, formatter and strict
all-target Clippy also pass. Diff gitleaks8.30.1 reports0 findings. The source
remains unchanged by this proof-only documentation update; no installed binary,
main, default data or external provider is changed.

Prior failed attempts are retained: formatting whitespace after watchdog wrapping;
a collapsible match lint; then standard3 lib1040/1/15 exposed an actual resize
race. Invalidating Watch paint/detail scope fixed it, and all10 focused widget
tests plus standard4 pass. A separate new footer regression reproduced clipping
of positive descendant counts behind long facts; reserving the count width
before fitting fixes that test in standard4. No assertion was weakened to hide
either product failure.

The existing combined-view test keeps its identity and now also observes an
unowned child Thread while the writer is blocked: selected history/header,
browser patch and descendant count share the same read sequence with no writer
admission. This is functional same-snapshot proof, not native F-wide P3 cost or
latency measurement. The ordinary E actual CLI/reactivity suite also remains
green in the full check; a real-CLI scoped Watch/retry-race fixture is still to
be ported and run.

Remaining F admission gates: complete guides/help/completion, actual scoped Watch
CLI lifecycle and cancellation/contention cases, bounded retained-memory account,
lookup-index evidence/final schema numbering, native80/wide theme/terminal review,
and applicable P2/P3/P4/P5 with native/manual CI. The2 explicit P4 timing/stress
tests are ignored, not qualified. E main admission still awaits separate review
approval; F/G are not admitted. Windows/Linux ordinary CI and physical terminals
are untested for this source. #83–#87 remain outside this work.

## E combined with main #79/#82/#84: local admission candidate (2026-10-31)

Exact merge10d6df8 contains current main23276368ad2461ab2b053e57e87a3bb1be50a2eb
(main CI41171514740 green). Native macOS standard completes with1915 successes,
0 failures,33 ignored: library977/0/13, integration921/0/17,
termination10/0/1, force-kill7/0/2. Python18, layout93, watchdog policy, fmt and
strict all-target Clippy pass. Target crate-root mtimes were refreshed before
building to avoid accepting shared-target artifacts from another checkout;
tracked source bytes remained unchanged. The private standard log is retained.

The upstream #84 checker also passes on the combined source: actual Unix PTY
80/140 columns x dark/light/NO_COLOR/vt100 =8 cases,80 captured stages,8 loopback
mock requests. It checks the existing typed-leading-slash/pasted-argument and
literal-paste behavior after E integration; it does not implement assigned #84
work again. Raw synthetic captures/results and binary digest remain private.
Diff from main2327636 gitleaks8.30.1 reports0 findings. No broader full-history
scan or physical Windows result is implied.

P3 and formal producer3 witnesses remain their original0b/7c sources; exact-source
timings are not relabelled as10d6df8. The new merge's ordinary Linux/Windows CI
and main CI have not run. E publication requires the promised separate review
approval. Only the approved measurement branch was pushed; main, installation,
user store and transferred #83–#87 features were not changed by this work.

## #80 on-demand owner memory qualification (2026-10-31)

The minimal interface is status --memory: read-only, owner-wide, and exclusive
with activity filters. It returns existing cache budget accounting (body views,
layout/unit entries, attachment paths and replay Threads) plus configured limits.
Existing live/pinned counts remain separate. This is not a full heap measurement,
not an additive partition of OS memory, and not a leak diagnosis. No new retained
byte counter, cap, table, worker or work queue is added.

UI counters respond to a request on existing EngineEvent/UiUpdate delivery with a
single completion responder. No periodic sampler or log exists. Process and other
cache reads reuse existing bounded control-file admission, not the DB/UI lane.
MacOS uses native rusage_info_v2 footprint/resident bytes; Linux parses bounded
proc RSS/PSS kB fields with checked conversion; Windows uses current-process
working-set/private usage. OS failure/absence, unsupported platforms and absent
UI ownership yield null plus reasons, never a guessed zero.

Synthetic tests on native macOS arm64/Rust 1.99.1 verify body/layout growth after
use and attachment/replay growth after preparation, without exceeding configured
retention caps in those fixtures. The actual request completes with the DB writer
held. Process sampling stays at 0 until requested; attached UI replies precede
sampling, and two requests produce exactly two samples. Private observation JSONL
rows are 0 to 2; operation_receipt/model_attempt remain 0 to 0. Native-field tests
require a byte value or a concrete failure reason for each platform's expected
metrics, and malformed/overflow proc units stay unknown. CLI conversion and scope
conflicts are tested; no model/embedding provider is used. Waits use #77's shared
60-second watchdog only, not performance thresholds.

Initial local checks caught a fixture cursor/path mismatch at shutdown, private
method use in an external CLI test, and an unchecked server-shutdown Result. The
fixture and tests were corrected without changing production recovery semantics.
Full standard/role/bundled-doc checks, native OS results and record-line audits are
tracked in #80. The earlier #79 adopted-design paragraph is aligned with its
review-corrected connection/file-admission separation; historical evidence stays.

The published #41 branch overlaps F8/frontend/UI files. Only minimal request/reply
plumbing is included here; F8 display, leak investigation, untracked SQLite/heap
estimation and request-copy/peak optimization are deferred. No real owner/data-dir,
installed binary, tag or Release is modified by verification.

The first #80 branch CI (dd416b7, run 41168775635 attempt 1) passed Windows/Linux
but macOS failed the existing cli_process durable-retransmission test's index
preview metadata assertion: (0,0,1) versus baseline (0,0,0). New memory tests passed.
There are no index-preview implementation/test changes in this task; the cause is
unproven. Preserve the failure and any same-SHA failed-job rerun as separate facts
in #80. A follow-up also qualifies CLI help's default saved-state description with
its live owner-memory exception. No test guard, assertion or retry policy is relaxed.

The same-SHA failed-job rerun of first candidate dd416b7 succeeded (41168775635,
attempt 2). After #82 integration/help correction, candidate 3e43896's run
41170243551 attempt 1 passed Windows/Linux but macOS failed the existing parent-PTY
termination test's required scope=signal diagnostic row. Its unchanged failed-job
rerun also succeeded (attempt 2); no timing/assertion/runtime relaxation is made.
The attempted main push after qualification was safely rejected non-fast-forward
when other work landed during the pre-push standard check. Rebase retains the
complete upstream records and requalifies the combined SHA; run links/results
remain in #80 rather than changing qualified source recursively.

### 2026-10-31: #83 row vocabulary, pre-rebase native observations

macOS 26.3.1 (a), build25D771280a, arm64 debug; CARGO_BUILD_JOBS=2 and
RUST_TEST_THREADS=2. No release build, installed-binary change or user data.
- Focused presentation 34/34 and existing history-interaction 8/8 passed before
  the additional explicit notification-navigation regression was added.
- `python3 scripts/check-row-kinds.py --binary target/debug/shellboy --fixture
  target/debug/examples/visual_fixture --out /tmp/issue-83-pty-fifth`: exit0,
  actual Unix PTY + pyte + synthetic loopback SSE, 8 sessions / 56 completed
  screens, 80/140 columns, dark/light/NO_COLOR/TERM=vt100. A real background
  read coexisted with two consecutive foreground successes; saved-start seconds,
  marks, dense tools, factual delivery notices, Enter source jump and explicit
  output expansion/close were observed. Static summary/input/child notice/
  unavailable rows used a separate synthetic conversation, not model replay.
- All16 table entries have Unicode EAW=N and ordinary/CJK width1 (including
  repeated source arrow). Canonical text, source anchors and item identities
  remain independent of generated nonselectable blanks.
- First PTY attempt fed a deliberately unmatched visual tool result into model
  replay and correctly entered recovery. Separate static/live scenes fix the
  fixture. Attempts2/3 misselected or misqualified the baseline HTTP-only F7
  overlay and hit shutdown watchdogs. Enter navigation supersedes that approach.
  Attempt4 had a whitespace-sensitive wrapped-label assertion; normalized text
  fixed the driver. No failed attempt is counted as product acceptance.
- First standard check: Python18/layout/watchdog checks passed; strict Clippy
  rejected a nested if and the new navigation test had usize vs u64. Corrected;
  full standard/rebase validation and matched-baseline P1/3OS CI remain pending.
- Physical terminal glyphs, real IME/clipboard and Windows ConPTY are unverified.
  Native OS CI is not physical terminal UX. Missing name/source enrichment: #88.

The first rebased standard run passed Clippy, then had948 unit passes/2 failures:
a remaining old unknown-code glyph expectation and the new off-window fixture
incorrectly reused a view that intentionally retained its old source. Both tests
are corrected. Self-check also separated Enter following from Space/mouse
expansion; exact loaded source, independent unavailable source and child Thread
navigation now pass the focused regression without adding a read/poll operation.

The next full run passed950 unit tests and918 integration tests, with two
remaining integration golden-label failures (`●` answer and `↳` background).
These are updated to the adopted `▸` and `⏵ 背景（利用者）` contracts without
changing source-order, command-identity, cancellation or watchdog assertions.


Final local source7028c3b is rebased on accepted main e933054 (including #80).
The three append-only documentation conflicts retained both tasks' records;
Rust/UI integration had no conflict. The pending standard/local qualification
statements above are superseded by the following independent final results:
- `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 sh scripts/check.sh`: exit0,
  Rust1,887 passed / 0 failed / 33 ignored, layout93 suites, Python18, fmt and
  strict all-target Clippy. Evidence: `/tmp/issue-83-check-final2.log`.
- Final rebuilt debug binary SHA256:
  `bccbe30aab271abdcad9ba37da4cd2f6150e7681a772ae5d5d277b3ffd8993ee`.
  The same actual PTY command, now `--out /tmp/issue-83-pty-final`, independently
  passes8 sessions/56 completed frames after rebase/Enter-only following. Tests
  also verify Space remains folding, unavailable source stays local and child
  Enter follows the saved Thread. `py_compile` and `git diff --check` pass.
- Same140x40 TestBackend,128 nodes/50 tools, debug,20 warmup/500 timed frames,
  interaction mode on both main e933054 and candidate7028c3b, three interleaved
  pairs: p95 microseconds3268→4449,3388→5135,3187→4169. All pass<=8ms and
  <=current-main+2ms (largest delta1747us). Both keep131 layout builds,
  258 unit builds/16510 unit hits and focus-only reuse assertions. Logs/JSON:
  `/tmp/issue-83-p1.log`, `/tmp/issue-83-p1.json`. This is an incremental
  current-main comparison, not a fresh observation of historical main1fec7f0.
- Source/script changes stop at7028c3b; subsequent status/acceptance edits are
  evidence-only. Branch CI and review outcome are recorded in issue #83; local
  success alone is not three-OS admission or physical terminal qualification.

## #89 CI observation ordering qualification

2026-10-31, native macOS 26.3.1 arm64 / Rust 1.99.1. Synthetic owners, loopback
fixtures and native owned child processes only; no user DB, settings, installed
binary, owner or release/tag changes. Build jobs are capped at 2 and test threads
at 4 to limit memory. Every new wait uses the shared 60-second watchdog; there
is no performance threshold or increased production/test timeout.

### Causes and controlled order

- Run 41172774266 attempt 1 failed at the immediate live-shell unwrap.
  `signal_shell` saves stopping and can clone no handle before `register_shell`;
  the reply is nevertheless valid. A cfg(test, unix) registration gate now
  deliberately holds native handle publication until after successful acceptance.
  The test asserts that the live entry is absent at acceptance, then subscribes
  before releasing the gate and waits for the entry. Native stdin remains
  writable, the runtime-operation grace owner remains present, and shutdown
  drains registrations/operations/requests. Ten fresh test invocations passed.
  The gate is absent from production. The Unix lifeline's startup work can
  widen this valid interval; no evidence establishes incorrect native killing.
- Run 41168775635 attempt 1 observed metadata (0,0,1) versus (0,0,0).
  The runnable driver's `record_context_observations_tx` independently inserts
  `index.observed.THREAD`. The real CLI test now observes that exact saved key
  with engine notifications before taking the baseline, verifies (0,0,1), then
  preserves the complete preview/retransmission non-mutation assertion. Five
  fresh invocations passed; index metadata is not excluded from the comparison.
- Run 41170243551 attempt 1 required a signal diagnostic after parent PTY loss.
  Diagnostics admission uses `try_lock`/`try_send`, so shutdown drain cannot
  restore records dropped before admission. Grep audited signal/owner diagnostic
  presence assertions in termination tests. Shared graceful checks now require
  saved tool completion, stopped Run/app_shutdown and stopped shell, successful
  native exit where observable, and ESRCH for the known native process group.
  Present signal records retain stage/boundary validation; missing records are
  explicitly tested and malformed records are rejected. EOF retains its stricter
  terminal_lost check. Repeated-signal tests wait for listener endpoint removal
  rather than log admission, including with a blocked database writer. Three
  complete native termination-suite invocations passed before the additional
  malformed-record check; final standard/native CI covers that check too.

Local full-check and exact-source three-OS CI outcomes are retained in issue #89.
Repeated passing runs are supplementary observations, not the causal evidence:
that evidence is the forced acknowledgment-before-publication order, saved
index-context boundary, and the documented lossy diagnostic admission contract.
No runtime interruption capture or native lifeline/stderr source is changed,
leaving the concurrent #82 work separate. No schema, table, worker or queue is
added. Prior failed-job reruns from #80 remain historical, not proof of a fix.

Local standard check (`CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=4 sh scripts/check.sh`)
passes: Rust 1,889 passed / 0 failed / 33 ignored, integration layout 93,
Python 18, fmt and strict all-target Clippy. The document-role test passes
separately. Status adds 10 lines and deletes 0; this qualification appends its
record without deleting prior evidence. Rebase/pre-push validation is repeated
on the exact candidate; native branch CI must pass before main integration.

## 2026-10-31 shell metadata palette follow-up (#83)

- User-requested separate change before #81. `rows.rs` owns right-hand metadata
  color: the existing palette muted role for routine facts, existing attention
  role for failure/nonzero exits/cancellation, previous Reset under NO_COLOR.
  Both compact headers and live-seconds painting use it. No text, identity,
  source/layout, persistence, protocol or theme configuration changes.
- macOS 26.3.1 (a), arm64 debug: standard check passes 1,889 Rust tests,
  33 ignored, zero failed; layout 93 suites, Python 18, fmt/strict Clippy pass.
  New tests cover all row kinds, dark/light/plain metadata spans, stable text
  and live elapsed-color painting.
- Actual Unix PTY plus pyte and synthetic loopback SSE: 80 columns, dark/light/
  NO_COLOR/vt100, four candidate sessions with 36 completed scenes. Normal
  metadata uses #8a8a8a/#4e4e4e in dark/light, attention remains #ff0000.
  Live background elapsed seconds are muted. Candidate NO_COLOR shell-row
  visible cells/foreground/background equal an independent baseline owner.
  Baseline is the pre-follow-up binary built for #81 at `1610b3b`; its Rust
  sources equal reviewed main `0ca4ec5` (guide-only differences).
- PTY driver failures are preserved: initial attention expectation used a
  symbolic ANSI name instead of pyte's indexed RGB value; next comparisons
  exposed empty orphan-stub versus space representation. Corrected the driver
  to compare displayed blank cells without relaxing color/nonblank checks.
  Final independent rerun succeeds; failures are not counted as passing scenes.
- Evidence: `/tmp/issue-83-metadata-check.log`, `-build.log`, `-pty-v4.log`,
  `/tmp/issue-83-metadata-pty-v4/` (screens, raw, cell-color JSON and results).
  Physical-terminal/font readability, IME, OS clipboard and Windows ConPTY
  remain unverified; this small color-only change does not rerun P1.

## 2026-10-31 storage/resource guide audit (#81)

- Scope: documentation only. Initial audit used reviewed #83 main `0ca4ec5`
  (main CI `41175347395` passes on all three OSes). Revalidated on `0e53156`
  including accepted #89 and the separately committed shell-metadata follow-up;
  retention/cache/docs-system implementation sources remain unchanged.
- Requirements: #81 body and its two additional comments. Both User Guides
  explain storage/GC/cache/memory and bundled delegation IDs; Esc, last-successful
  usage and the usage-section placement are aligned. Only the stale live-work
  qualifier is removed; watch/forms and deferred F8 names remain unchanged.
- Sources: `src/config.rs` Retention/Cache (7 days, 1GiB/256MiB;
  32/16/32/64MiB), `src/control.rs` maintenance (initial pass, then 60-second
  sleep), `src/gc.rs`/`src/gc/history.rs` (raw/history batches and reachability),
  `src/attachments.rs` collect_managed (protection and owned clipboard paths),
  `src/memory.rs`/`src/control/memory.rs` (on-demand metrics), `src/docs.rs`
  and `src/control/driver/request.rs` (bundled guides and short system entry).
- Important clarification: 128 is a raw/history DB batch size, not a global
  collection-per-pass/minute limit. Raw/history collection can repeat batches;
  managed-image candidate selection has no equivalent LIMIT 128. The managed
  report truncates details to 128, not collection work. No runtime change here.
- Compared against recovery/storage, configuration and attachment guides.
  No remaining checkout/absolute-guide-path premise was found in feature guides.
- Python document/script tests: 18 pass. All 33 Japanese-guide local links and
  fragment targets pass an ad-hoc check (the initial checker mishandled same-file
  fragments; correcting its path resolution fixes the checker, not guide text).
- Rebased candidate `32c0673`: standard check passes 1,891 Rust tests / zero
  failures / 33 ignored, layout 93 suites, Python 18, fmt and strict Clippy.
  `scripts/check-docs.py` against its rebuilt debug binary passes 33 offline CLI
  checks: 13 guides, three categories, 141 resolved bundled links, valid hashes
  and UTF-8 section boundaries. Empty cwd/environment, absent config and no
  owner/API are independently checked. Japanese local links are 33/33 passing.
  Evidence: `/tmp/issue-81-check-rebased.log`, `/tmp/issue-81-bundled-docs.json`.
  Binary SHA256: `b9c153e6f0bc083caa3430ec7234f77e8b4d799faf629878131024342391b852`.
- The separate metadata commit `0e53156` also passes the post-#89 standard check
  (1,891 Rust tests) and fresh 80-column PTY at
  `/tmp/issue-83-metadata-pty-rebased/`. The earlier 1,889-test observation above
  predates #89; both are retained rather than relabeling old results.
- No release build, performance/PTY rerun for the guide-only delta, physical
  terminal/IME/clipboard/ConPTY verification or real-data GC is performed.
  Exact-SHA three-OS CI/integration outcomes are tracked in #81/#83.

## #82 Low follow-up: bound snapshot values and guardian EOF

2026-10-31, native macOS ARM64/Rust1.99.1, a separate commit before #74.
SHELL_SNAPSHOT uses SQL parameters for startup state and JSON extras, not source
text replacement. The existing app_ipc restart fixture now reads the actual
interruption_context JSON and asserts failed/unverified on Unix, stopped with
no os_state field elsewhere, and retained result uncertainty.

close_from's lower bound is inclusive, so fd2 was already closed in production;
no /dev/null reassignment or lifetime policy change is needed. The new native
natural_shell_exit_drains_stderr_to_eof_before_guardian_release test confirms
stderr bytes and EOF while try_wait still says the guardian is alive. A separate
normal supervisor test natural_exit_releases_guardian_and_finishes_output_drain_
without_stderr_eof_cycle confirms stdout/stderr tail bytes, Exited0, complete
output and confirmed group cleanup through the production release/drain path.
All three focused checks pass. The first native harness incorrectly retained
Command's parent pre_exec FD copies while waiting for the launch acknowledgment;
that harness blocked and was terminated. A first whitespace-based edit missed
its target; the unchanged harness was terminated again. The fixture was fixed
to match production drop-before-ack in existing blocking work. This is not an
observed production stderr-retention defect. No test deadline was shortened.

## Bounded Thread wait/readback qualification (#74)

Base main0ca4ec5, native macOS ARM64/Rust1.99.1. Build concurrency is1, test
concurrency2; no release build or concurrent duplicate full check is used.
New waits use the existing Notify-before-read loop, receipt/cleanup and graph.
Terminal state/time comes from Run rows; genuine recovery/resume uses retained
existing recovery events, also recorded for root Runs without parent delivery.
No lifecycle classification from arbitrary attempt failures is introduced.

The following focused observations pass during implementation; final combined
full-standard/native results are independent gates recorded by exact SHA in
issue74 rather than inferred from this list:

- Actual EXPLAIN QUERY PLAN on next/head Run and recovery, current Run/Turn,
  last Run and latest answer/input statements proves indexed Thread/range or
  primary-key seeks, without history-wide table scans or temporary order trees.
  A manual SQLite3.51 check also shows thread/state/rowid and expression/rowid
  range seeks. Root human waits skip the unrelated model ownership graph.
- Synthetic131 changes cross the64-change cap without loss, using per-stream
  positions and round robin. Current active work is not an old completion;
  unknown/deleted targets and invalid scopes/cursors/limits are distinguished.
- A real pending model observation is registered before the existing Changed
  publication; a completed Run and newer live Run are committed between reads.
  The wait still returns the saved completion and leaves new work live.
- A real temporary owner stores a root recovery fact, resumes the Turn, and
  reads both the prior completion and recovery via cursor. After shutdown and
  restart the same cursor reads the new stopped fact. Self/ancestor/composed
  ownership protection remains; no polling or target stop is used to wait.
- A schema15 temporary store upgrades/reopens with all four indexes and unchanged
  Run/event row identities. The touched schema14 corruption fixture retains its
  source-preservation assertions and uses the shared watchdog; its one obsolete
  allowance is removed, not broadened.
- A real owner plus two gated loopback JSON model responses verifies multi-Thread
  settlement and old final answer versus new received input during the second
  request, same metadata in list/get, saved sender/label, then the new final
  answer. Another saved-fact fixture keeps held input distinct, strips an unknown
  credential field and preserves identity when body bytes are reclaimed.
- The CLI maps --after to the shared wait contract and rejects65 targets or after
  without a Thread condition. Guide examples explain cursor continuation and
  distinguish received input/labels from execution or recovery authorization.

The initial plan fixture used &str-to-SQLite-Value conversions unsupported by the
pinned API; explicit owned Values fixed compilation. The initial loopback fixture
assumed ThreadCreateArgs::default; explicit current fields fixed compilation.
The first latest-data fixture set a Turn answer FK before inserting the node;
correct insertion order fixed that fixture. These are harness failures, not
suppressed assertions. Further final-gate failures, if any, must be retained in
the issue result. All async waits use the common60s watchdog, not speed criteria.

Source excerpts select one node, at most64 natural fragments and512 returned
characters, excluding tools/reasoning/opaque bodies. Missing bodies remain known
identities with an empty excerpt. The selected path's fork-only ancestor answer
is not expanded; no idle-without-Run state, subscription or UI watch screen is
added. No new table/worker/queue/dependency, real provider, user data, installed
binary or owner swap is part of qualification. #80/#83 main is retained; UI edits
only initialize new optional DTO fields after their owner work completed.


### Final-gate integration findings (#74)

The first combined local gate stopped in lib tests:960 passed/3 failed/13 ignored.
The new receipt Thread-order index gave the submission fence an equivalent
Thread-prefix SEARCH instead of receipt_target; the plan test now allows these
two named prefix indexes while retaining the target binding and no-scan checks.
No retention assertion or production fence policy is changed. The lightweight
header intentionally leaves new optional CLI message bodies unobserved; its test
still enforces three statements and all shared facts, separately asserting the
canonical received message and the header's None fields. It does not add body
queries or drop the old header checks. An old-schema startup fixture left the
four new indexes while rolling back its ledger; it now drops those derived
indexes too. Runtime migration stays strict, with no IF NOT EXISTS workaround.
That touched fixture's10s guard moves to the shared60s watchdog, removing one
more stale allowance (two removed in this task). Revalidation follows normally;
these deterministic integration findings are not called unrelated CI flakes.

The next full gate passed lib tests but exposed the same old-schema fixture
omission in ten integration cases (index reset, message recovery, readonly RAG
schema rejection and storage/hot-query upgrades) plus one Run plan name check:
913 passed/11 failed/17 ignored in integration. All downgrade scripts that drop
the prior readback indexes now also drop the four new derived indexes, keeping
ledger/schema consistent before migration. The hot Run plan accepts only the
old one_live_run or new wait_run_state named index, with an explicit Thread
SEARCH predicate; unrelated plan checks remain unchanged. Production migration
stays strict and source-preservation/rollback/reopen assertions are retained.

## #76 explicit usage-limit and connection-cooldown qualification

2026-10-31, native macOS 26.3.1 arm64 / Rust 1.99.1. Temporary synthetic owners
and loopback HTTP only. No real provider, account limit, paid request, user DB,
installed binary, running owner, settings, tag or Release is changed by testing.
Build jobs are capped at 2 and test threads at 4. New expiry tests advance Tokio
time; guards use the shared 60-second watchdog, not latency thresholds.

- Typed future integer resets_at (preferred) / positive resets_in_seconds with
  exact usage_limit_reached type/code; direct and LiteLLM JSON-message/raw-text
  wrappers are tested. Missing, stale, fractional/string/overflow timestamps,
  unknown codes and prose are not inferred into quota facts. Relative seconds
  round upward; fractional-current-time boundaries and zero relative reset are
  tested. Retry-After seconds and RFC2822/IMF-style HTTP dates retain facts.
- Owner loopback scenarios cover six shapes: direct absolute, LiteLLM message,
  relative, long 429 Retry-After delta, long 429 HTTP-date, raw LiteLLM text.
  Each saves recovery_wait with one initial attempt and no automatic_retry;
  run get contains kind/UTC reset/window when present and /model guidance.
  A second Thread on the same connection recovers locally without POST; its
  fact has locally_blocked=true and no fabricated HTTP observation. Advancing
  Tokio by 3,602 seconds then allows a third Thread's ordinary successful POST.
  The real request JSONL per fixture is 0->1->1->2 lines. A long-header case
  withholds its advertised error body and proves recovery does not require it.
- Unknown 429 with no quota/reset fact retains ordinary retry (explicit zero
  Retry-After avoids real sleep), completes with two attempts, and logs 0->2
  request lines. Existing unknown-429/backoff/overflow/partial-output/stop tests
  also pass: the response_retries module has 24 passing tests. Non-quota 503
  above the existing ten-minute ceiling retains its independent defer policy.
- Shared-client tests cover both Responses and Chat Completions error paths,
  locally blocked second invocation without a live server, per-connection clone
  sharing/isolation, rejected unconfigured keys, later-deadline retention,
  virtual expiry, and empty slots in a fresh owner-scoped client table. Two
  configured connections still have exactly two entries, each with one fixed
  optional fact/time/duration slot; no timer, table, worker or queue is added.

Local standard check succeeds: Rust 1,894 passed / 0 failed / 33 ignored, layout
93, Python 18, fmt/strict Clippy. Rebase and exact-source native CI are separate
gates reported in issue #76. Initial development checks exposed an unboxed
error-size increase and a wrongly populated raw-text fixture; both were fixed
without suppressing Clippy, extending watchdogs or weakening assertions.

The first version does not infer other provider shapes, forecast limits, switch
connections, resume automatically, cancel already-in-flight calls or skip input
preparation. The generation gate includes summaries but excludes embedding and
model-list traffic. Long 429 headers return before body parsing, so those cases
do not extract body-specific plan/window details. Real-provider compatibility
is unverified. src/ui/activity.rs and src/ui/chrome.rs are untouched; #85 tracks
the deferred short status display, with the data contract in its comment
6540361176. Existing reason text and run get already expose the reset.



## F latest-main integration qualification (source742d523)

The F-only candidate merges E d0a92bf/main a0f7022. Native macOS standard
`sh scripts/check.sh` succeeds:2,016 passed/0 failed/35 ignored (lib1069/0/15,
integration928/0/17, termination12/0/1, forced7/0/2), Python18, layout/watchdog,
format and strict all-target Clippy. Gitleaks d0a92bf..742d523 scans15 commits
without a leak. The new parent migration17 passes rollback/reopen/fresh-schema
checks, retaining main schema16 observation indexes and canonical facts.

An explicit ignored P4 native measurement runs one actual lineage test at this
source:30 retained samples after10 warmups for each depth. Depth1: p50 3.415ms,
p95 3.607ms, max3.678ms; depth8: p50 3.822ms, p95 4.078ms, max4.126ms. The
fixture returns256 descendants and checks the cap/depth truncation policy.
Both satisfy the50ms target on this host; they are not Windows/Linux timings
or full selected-view/Watch/count P3 costs. The million-sibling stress remains
ignored/unexecuted, not a successful observation.

The combined standard includes actual separate-CLI scoped Watch lifecycle,
stale-retry guard, selected/List shared-snapshot and paired descendant tests,
current #84 composer contracts and all main #74 observations. The main #83
row vocabulary is byte-identical; F adds its own scoped completion hints to
main's composer without replacing paste provenance.

Open admission evidence: F native terminal80/wide/palette/fallback review,
retained-memory accounting, full consumer cancellation/contention and P3 costs,
formal F P2/P5 CI windows and ordinary3OS CI. This local success is not main
admission and does not qualify G. Publication/CI may follow E admission under
6540583854; F main still requires reviewer approval. No release, installed
binary, paid endpoint or user data was touched.


## E admission and F publication checkpoint

E is admitted at exact SHA d0a92bf after ordinary CI41181650657 succeeds on
Linux1949/0/32, macOS1948/0/33, Windows1817/0/24. Downloaded source_sha and
actual paired-snapshot harness lines match all3 OSes. The main fast-forward
from a0f7022 starts automatic main CI41182386543 at that same SHA. Scope and
remaining F/G were reported in #41 comment6540842872. No extra E migration
or #83/#84 source change was introduced.

F source742d523 also passes actual native macOS #84 PTY regression:8 conditions
(80/140 columns, dark/light, NO_COLOR and vt100),10 captures each, exactly one
local mock request per case and no paid API. Test-only pyte uses the existing
terminal-review virtual environment; default Python lacks that optional module.
This proves the retained paste/composer interaction, not full Watch visual
acceptance or physical Windows UX. Combined F standard2016/0/35 and P4 values
are recorded above; F native/P2/P3/P5/memory gaps remain open. F publication/CI
is authorized after E admission; F main admission is separately gated on review.


## F follow-up qualification and parallel handoff

Detailed source-specific F standard/CI, native Watch, P4, retained allocation
and combined-consumer P3 observations are maintained in
[the F qualification record](conversation-redesign-f.md). Discarded shared-target
evidence is kept separate from the isolated950c9ed success. Main admission
still requires the latest combined source gates and reviewer approval.
## Developer record-delta helper (#94.1)

2026-10-31, native macOS ARM64/Python3.12. The standard-library-only helper uses
Git's line-change semantics, including staged/unstaged changes, explicit refs
and worktrees, and produces one compact JSON result. Disposable Git fixtures
cover unchanged/additive records, middle insertions, same-count replacements,
deletions, missing/binary records, missing baseline paths, option-shaped invalid
refs and inherited Git routing. Seven new tests pass within the 25-test Python
suite. CLI help, py_compile, integration-layout/watchdog checks and diff checks
pass. The helper is immediately used on this task and the #91 worktree.
No Rust/product changes or build are needed per the user's scripts-only scope;
sh scripts/check.sh and native CI are not claimed. CI/integration is delegated
to worker4; no CI dispatch/main merge/issue close occurs here. #94.2 PTY capture
and #94.3 batch replacement remain separate subsequent changes. Native Windows
and Linux execution and the multi-day token/time reduction are not yet measured.

Rebase repair: #94.1 now sits on main9b4ae34 (#92) on a separate branch, without
force-pushing the original submission. The setup conflict retains both the
upstream batched/exact-SHA CI reuse section and the record-helper usage section.
The helper/test source is unchanged from 5bf85f3. The rebased scripts-only checks
pass again: Python25, layout94/watchdog, help, py_compile, diff and self-use record
retention. Evidence: /tmp/issue-94-1-repair-tests.log and
/tmp/issue-94-1-repair-record-delta.json. Rust/native CI are not newly claimed.

## Standard-library disposable PTY helper (#94.2)

2026-10-31, macOS26.3.1(a)/ARM64, Python3.12.7. The extracted #84 transport now
uses a bounded standard-library cell decoder rather than pyte. On base5fc5cc0,
32 Python tests pass: the 18 existing tests plus 14 VT/frame/config/CLI/Unix-child
checks. Coverage includes split UTF-8/escape sequences, CJK/combining/ZWJ cells,
indexed/RGB colors, alternate screen/wrap, cluster/output bounds, OSC52/hyperlink
removal, unsupported operations, explicit OSC52/no-auth loopback preflight,
minimal child environment, scratch argument paths, normal cleanup, replay,
output overwrite refusal, and rejection of image/raw-key actions before spawn.
Live Unix cases are skipped on Windows; portable replay/cell tests remain active.

No Rust build is run: validation reuses the existing #91 candidate binary
1e3b3be21c2787a8025c347ecba6ea5054a2441815155e9a3861d035222e9e42
and its matching visual_fixture. The extracted #84 driver passes eight sessions
and 80 completed screens across 80/140 columns x dark/light/NO_COLOR/vt100;
each session makes its one explicit synthetic-loopback model request. An in-memory
adapter binds #91's existing six-session band/canonical-copy fixture to the new
transport; all six pass, including decoded OSC52 body/selection/original copy.
It does not edit the #91 worktree or make pyte a new helper/test dependency.
The CLI's live help capture and offline replay are immediately used in this task.
A historical #83 80x36 static frame replays byte-for-text equal to its saved pyte
cell text; that is replay evidence, not a new product/terminal run.

Failed observations are retained: an initial test syntax error was fixed; a live
help wait for /copy timed out because that text was below the visible help page,
so the example now waits for its actual modal footer. The first adapter import
lacked the old fixture_safety module path and was corrected. A live legacy #83
row assertion expected the old human-looking mark while the reused #91 binary
renders external input as its provisional distinct mark; that run is not called
a passing main-baseline row-vocabulary test. The old static-frame replay and
#91-specific fixture validate the shared decoder separately without weakening
the legacy row assertion or rebuilding Rust.

Evidence: /tmp/issue-94-2-tests-final-pre.log, /tmp/issue-94-2-paste-final/,
/tmp/issue-94-2-bands-2/, /tmp/issue-94-2-live-final.json,
/tmp/issue-94-2-replay-final.json, /tmp/issue-94-2-old-row-replay.json.
py_compile, integration-layout/watchdog checks and git diff --check pass. The
#94.1 record-delta tool checks these records. Product changes and sh scripts/check.sh
are deliberately not run for this scripts-only stage per the user; no local CI
job dispatch, main integration or issue closure occurs. Three-OS CI belongs to
worker4. Full VT/emoji/font/IME/ConPTY/physical terminal fidelity and the multi-day
aggregate token/time reduction are not established by these checks.

Combined #94.1/#94.2 qualification: retain main9b4ae34, then #94.1@661de822 and
rebase the submitted #94.2 onto it on a new branch. All setup/status/acceptance
conflicts retain both submissions, including the #94.1 rebase note. The two
helpers/tests are byte-for-byte unchanged from their separate qualified SHAs;
product, manifests and workflow source are unchanged from main9b4ae34. Combined
Python39 tests, layout94/watchdog, py_compile, both helps, record-retention and
diff checks pass. Immediate live help and completed-frame replay pass again
with the existing #91 debug binary; no Rust build or paid provider is used.
Evidence: /tmp/issue-94-combined-tests.log, /tmp/issue-94-combined-record-delta.json,
/tmp/issue-94-combined-live.json and /tmp/issue-94-combined-replay.json. Native
three-OS CI and integration remain delegated to worker4; old branches are not
force-pushed. This qualifies combined scripts, not physical terminal/ConPTY or
universal VT/font behavior; the earlier failed observations remain recorded.
## #5 stage 1: shared owner bootstrap structural evidence

2026-10-31, native macOS arm64. The former frontend startup module moves intact
into `src/owner_session.rs`; only its module-title comment and visibility of
`initialize_reporting` change. A byte comparison after those two substitutions
confirms all function bodies and test fixtures are unchanged. TUI call sites
change module paths; no RPC, signal, environment, runtime or shutdown policy is
added in this stage. No new table, worker, queue or request channel is added.

The complete moved module is 285 lines before and after. Across changed Rust
files there are 7 inserted and 7 deleted lines (net zero), including moving the
module declaration. Argument counts are unchanged: initialize_reporting 4,
initialize 4, close 3, deliver 2, Prepared::shutdown 1 including self; all other
functions are identical. Three existing tests move with the module: cancellation
at database preparation, abandoned ready delivery, and recovery failure cleanup.

Validation commands are `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=4 sh scripts/check.sh`
and the separate `test_validation_documents.py` unittest discovery. Exact-source
results, final SHA, record-line audit and integration status are tracked in #5;
this structural evidence alone is not an unrun native-OS test result. serve,
shutdown RPC, shared signal observation and real headless child-process tests
remain later stages. User data, installed owner/binary and releases are untouched.
## Folded-history scroll diagnosis (#93)

Native macOS ARM64, Rust1.99.1; starting main5fc5cc0. Temporary source fixtures
and real PTY/data-dir/loopback only; no user DB/log/clipboard/provider is used.
The user allowed the overlap with F67cc688 after the initial file-overlap stop.
The earlier summary request failed with EOF before response.completed; the one
authorized retry selected about half its source characters and completed
(1,744,861 ->1,531,188 replay characters). No additional summary retry was made.

On unchanged production source, the initial short-tool UI probes fail for
zero-distance Down resuming follow and history-focus Up returning no navigation.
A partial large-output source additionally sends LoadNodeWindow for hidden output
rather than LoadHistoryWindow for older nodes. The native initial harness first
failed its synthetic output_item.status NOT NULL constraint; that fixture error
was corrected, not hidden in the migration. Later native probes expose the
short local-projection problem while a synthetic model response is gated.

The saved ui_history filter intentionally suppresses window_applied when node
count does not shrink and follow is unchanged. Therefore an absent record alone
does not prove no metadata read happened. Typed request vectors, rendered old
command witnesses and the actual trace are used together. A partial repair still
showed a50-node user_follow pause at view revision51 and no older-command frame:
upward nonnegative targets in a short local neighborhood could be mistaken for
the forward edge, causing projection-focus oscillation until the finite guard.
The existing128-source/192KiB budgets can make the rendered neighborhood shorter
than the viewport, so that direction test matters even for a loaded50-node tail.
Those projection budgets remain unchanged; hidden closed output is not hydrated
just to navigate summary rows.

Native harness refinements retain the60-second shared watchdog: fixture FK/status
and a temporary catch-unwind delimiter error were corrected; repeated full repaint
requests hit the existing4MiB flood guard during failed investigations. Fixed
command expectations across a later bounded snapshot were not a valid source
anchor. The final observer synchronizes wheel gestures with actual repaint/footer
output and selects an older command witness from that frame, rather than relying
on a settling delay or a presumed final scroll position. Temporary debug output
is removed from product code before the final gate.

The local standard, final native fixture and latest-main rebase are independent
gates still to be recorded; branch/main CI is intentionally not dispatched by
this worker under the integration-worker workflow. Existing records are retained.

The final temporary-data native fixture now passes: real wheel input crosses the
initial50-node tool-result tail, observes an older canonical command (CMD069 in
the recorded run), completes the gated synthetic response, receives a separate
CLI title update and still displays older history. Saved ui_history records one
true->false user_follow pause and no false->true transition. Same-sized window
reads are intentionally filtered; visible older commands prove the older read.
Shutdown drains the PTY concurrently with child.wait using async readiness, so
PTY backpressure is not mistaken for an owner shutdown defect. The preliminary
full gate passed all other integration cases (934/1/17) but exercised the older,
non-draining harness; a final full gate must use the corrected fixture.

A controlled final comparison reran the same corrected synthetic fixtures with
only the three production UI files restored temporarily to starting main5fc5cc0.
The baseline fails six regressions (including actual PTY older-history progress),
4 other filtered cases pass; no time bound was changed. The script restores the
fixed files from dd55c23 on exit and verifies a clean tree. With the fixed UI,
the real PTY case passes in the recorded run: it shows an older CMD069 witness,
completes the held request, observes REFRESHED_PAUSED through the separate CLI,
keeps older history visible and follow=false, drains shutdown and exits0. That
5.14s observation is not a latency assertion. Only the shared60s watchdog guards
permanent stalls. No diagnostic-policy relaxation or new timer was introduced.

Final rebased source e80b723 on main9b4ae34 passes
CARGO_BUILD_JOBS=1 RUST_TEST_THREADS=2 sh scripts/check.sh:
1,960 passed /0 failed /33 ignored; layout94, Python18, fmt, strict Clippy and
watchdog policy pass. The native short-history regression also passes in this
full run, without timing suppression. src/ui.rs changes exactly line1728 in
UiState::prepare_visible_render_width (function1697-1795); it only excludes
known closed result hydration. ui/history_interaction.rs and ui/view.rs own the
navigation changes. Existing projection/body budgets, rendering, Core and schema
are unchanged. The record is delivered to worker4 with review required; no local
workflow_dispatch or main push is authorized under this handoff workflow.

## Exact batch replacement helper (#94.3)

2026-10-31 native macOS/ARM64, Python3.12. The stdin-JSON editor accepts explicit
existing text paths within a chosen source root. All rules/files are checked in
memory before any target staging; zero/multiple/overlapping matches fail the
entire batch. Same-file rules follow JSON order. Empty/no-op arrays do not replace
inodes. UTF-8, CRLF and executable modes are preserved; missing/binary/linked,
read-only, non-owned and out-of-root paths are refused. Bounds are 4MiB JSON,
256 rules and 32MiB aggregate text. Targets on filesystems without hardlinks fail
before committing. CLI exits and recovery limits are documented in setup/help.

Python54 tests pass (39 prior plus 15 replacement tests): multi-file/sequential
rules, NFD/emoji/CRLF, nonunique/overlapping failures with unchanged content and
mtime/mode/inode, empty/no-op rules, invalid/missing/binary/directory/outside paths,
read-only/hardlinks, Unix symlink/executable mode, stage failure before any commit,
second-rename failure restoring the original first inode, interruption just after
rename, concurrent staging/committed edits, incomplete rollback retaining original
copies, text bounds and real CLI JSON/exit behavior. Faults are synthetic and
only temporary files are used. A code audit hardened the rename/interrupt recovery
window and excluded read-atime from preservation assertions before submission.
No external writer is overwritten in the explicit concurrency regression cases.

Ordinary I/O failures attempt full rollback. This is not an OS/filesystem
multi-file transaction: power loss, process kill, I/O failure during rollback and
uncoordinated concurrent editors cannot guarantee global atomicity. Recovery
failure exits3 with retained original directories rather than claiming success
or silently discarding originals/new user edits. Successful edits with cleanup
failure report leftover directories. These limits are not hidden by passing tests.

Immediate self-use: two JSON batches with 7 and 5 exact substitutions update the
new helper and tests, replacing repeated inline read/replace/write boilerplate.
No default user data/config path, clipboard or provider is accessed; no Rust build,
release/install change or paid model test is run. py_compile/help, integration
layout94/watchdog, diff and record-retention checks pass. Evidence:
/tmp/issue-94-3-tests-final.log and /tmp/issue-94-3-help.txt. Windows/Linux native
execution and crash/network-filesystem behavior remain unverified locally; CI is
delegated to worker4. The issue's original measurement is file rewrite327/1070000
characters, record checker186/530000, PTY29/80000. Those are the supplied baseline,
not a newly measured reduction. Multi-day follow-up with the same command-metadata
counting method remains outstanding; no savings percentage is invented here.

#94.3 input-shape revision supersedes b2c5b186: --blocks accepts literal whole
lines and --marker changes the exact delimiter prefix. The parser preserves LF/
CRLF payload bytes after UTF-8 decoding, does not split on Unicode line separators,
rejects missing/duplicated with/end and nested blocks, and passes the complete
rule array to the unchanged JSON preflight/commit engine. A malformed later block
cannot apply an earlier valid block. JSON remains available for partial-line and
no-final-newline changes; setup leads with the quoted-heredoc block form.
Python63 tests pass: nine new block tests cover multi-file/same-file ordering,
exact delimiters, custom-marker collisions, missing delimiters/nesting, empty and
bad markers, all-or-nothing nonunique matches, real CLI input and a real quoted
Unix heredoc retaining $variables, quotes and backslashes. The new --blocks form
is immediately used to update its own setup example (custom %% permits literal
@@ delimiters inside the example). Evidence: /tmp/issue-94-blocks-tests1.log and
/tmp/issue-94-blocks-help.txt. No user clipboard/config/data, provider, Rust build
or installed binary is used in these scripts-only checks. Existing rollback and
crash/concurrency limitations remain; they are not replaced by parser success.
## Input band structure and clipboard fixture safety (#91, in progress)

The implementation separates mark/body/optional right metadata, preserves source
anchors and canonical copy/original text, and applies band backgrounds to all
spans without changing foreground, emphasis or link identity. Unit coverage uses
all source classes, palette/plain modes, narrow metadata omission and wrapping;
frontend copy coverage uses injected FixtureClipboard and temporary stores.

An initial PTY run omitted ui.copy_backend and the Auto backend wrote synthetic
text to the host OS clipboard. Work stopped and the user authorized continuation
with explicit temporary OSC52 config. The prior clipboard value was not saved
or restored. This was a test-side side effect, not a passing copy validation.

A grep audit of scripts/, tests/ and examples/ found omitted copy settings in
synthetic config generators and omitted --config on several fixture CLI calls.
Those paths now explicitly use OSC52 and the fixture config. Shared PTY startup
rejects missing/Auto/OS copy settings before opening a terminal, strips agent
SHELLBOY context and overrides HOME/XDG directories inside the scratch fixture.
All fixtures retain explicit disposable --data-dir. Copy/image integration tests
inject FixtureClipboard rather than calling the native adapter. No direct
arboard/pbcopy/pbpaste/get/set-clipboard call was found in the audited tests,
examples or scripts. Default-configuration parsing tests intentionally still
verify the product defaults without performing clipboard I/O.

OSC52 itself is not an OS-clipboard sandbox when rendered by a GUI terminal.
The GUI capture helper therefore rejects explicit copy/image commands and
potential copy shortcut input; clipboard verification uses pipe-drained Unix
PTY output only. This conservative helper can reject ordinary text containing
c/C; use the PTY driver for such input. No GUI capture is run for this task.
These test guards are not a security boundary for arbitrary supplied programs.

Python fixture guard tests pass (20 total tests). The prior local check passed
1,894 Rust tests with 33 ignored before the safety changes/rebase; it is not final
source evidence. Early safe PTY attempts exposed ambiguous adjacent Esc handling
and a predicate that matched the word 名乗り in the synthetic body; cleanup now
preserves the primary assertion, waits for the full main scene, and clears item
focus before /quit. Failed watchdog attempts are not accepted sessions.

Final-source standard checks and the three candidate PTY observations follow
below when complete. Physical glyph rendering/fonts, actual IME/OS clipboard and
Windows ConPTY remain unverified. The user delegates CI and main integration to
worker4; no workflow_dispatch is run by this worker. Do not merge before mark
selection and approval.

### Final #91 local handoff qualification (2026-10-31)

The final Rust/scripts/tests source is a2c7b40ce2c34b059dc5d16e83dba1a0af484d55,
rebased on main 5fc5cc0c6d67e8986d220e09f1cd7cbe60b207bc (#76/E/#74).
Environment: macOS26.3.1(a)/25D771280a ARM64, debug, Python3.12.7/pyte0.8.2.
CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 sh scripts/check.sh exits0: 1,956 Rust
passed (1,008+929+12+7), 0 failed, 33 ignored; 94 integration-layout suites,
watchdog policy, 20 Python tests, fmt and strict all-target Clippy pass.
Binary/visual_fixture build, Python compile and git diff --check also pass.
The final regression preserves inherited line foreground/italic styling as well
as explicit span colors, emphasis and link identity while overriding background.

Three real product builds select only External's candidate index, 0/1/2.
Each runs 80/140 columns x dark/light/NO_COLOR: 18 accepted Unix PTY sessions.
Every session validates band cell backgrounds, name/no-name and wrapped/code/link
input, /copy, item copy and original-panel copy against stored canonical text.
Those 54 decoded OSC52 copy checks exclude marks, names and padding. The source
is restored exactly to A, rebuilt, and its six sessions independently repeated.
The comparison manifest fingerprints the tracked Rust/scripts/examples/tests
and Cargo inputs, records per-candidate binary hashes, and verifies exact source
restoration. The final A binary hash is 1e3b3be21c2787a8025c347ecba6ea5054a2441815155e9a3861d035222e9e42.

Earlier a0f7022/d0a92bf-based checks and captures are separate observations, not
additional accepted final sessions. Safe-driver failures exposed both ambiguous
Esc handling and a false-positive original-page predicate (main body/footer had
the same words). The driver now awaits the actual panel title and sender fact;
cleanup preserves primary failures and clears item focus before normal exit.
An intermediate assertion expecting identical binary hashes across separate
links also failed; no binary reproducibility guarantee or product regression was
inferred. Final qualification binds each actual binary hash and checked source
content, not equality between independently rebuilt binaries.

Evidence: /tmp/issue-91-check-handoff.log, /tmp/issue-91-build-handoff.log,
/tmp/issue-91-pty-A-handoff-restored/, /tmp/issue-91-mark-comparison-handoff/,
/tmp/issue-91-script-grep-full.txt and /tmp/issue-91-clipboard-audit-after.txt.
Screens and raw bytes remain synthetic temporary artifacts, not repository data.
The new #94.1 record-delta helper is used on these records to verify no baseline
lines were deleted. Functional/cell observations do not establish P1 performance,
physical fonts/terminals, actual IME/OS clipboard or Windows ConPTY success.
No resumed test writes the host clipboard or real user data/config; no installed
binary, release/tag or paid product API is used. Knowledge search is separate
from product verification. This worker does not dispatch CI, integrate main or
close the issue; worker4 owns CI/integration after user mark selection/review.
Keep the branch and worktree until confirmed main integration.

## User-selected B external-input mark (#91 final)

2026-10-31: the user selected and approved B (⇥); External remains 外から.
On main2b3cd91 with integrated #94.2, B Rust/source qualification c9651bb passes
sh scripts/check.sh: Rust1956 passed/0 failed/33 ignored, Python41, layout94,
watchdog/fmt/strict Clippy. The explicit selected-mark/label/width_cjk()==1 test
passes. Build and six fresh 80/140 x dark/light/NO_COLOR PTYs pass with B,
including18 canonical body/selection/original OSC52 copy checks. Shared PTY/VT
APIs are unchanged from main and retain fixed OSC52/no-auth/scratch preflight.
Evidence: /tmp/issue-91-B-check.log, /tmp/issue-91-B-build.log,
/tmp/issue-91-B-final/results.json and /tmp/issue-91-B-record-delta.json.
The external-CLI row fixture expectation is updated from the obsolete human-like
mark to B; an edit indentation error was caught by py_compile and fixed before
submission. This is a test-only change after Rust qualification; src is unchanged.
No physical-font/ConPTY/IME or performance qualification is inferred. Three-OS CI,
main integration and any user-binary replacement remain delegated; provisional A
must not land. No installed binary, release or real OS clipboard is modified.

## #96: integration race source-order qualification

2026-10-31, native macOS arm64 / Rust 1.99.1, synthetic databases, a real owned
Unix shell and loopback fixtures. Builds use CARGO_BUILD_JOBS=2; local tests use
RUST_TEST_THREADS=4. No provider billing, user data, installed owner or binary
was used. Native Windows/Ubuntu qualification is integration-owned.

Ubuntu run 41192807282 at afe4c087 reported no second model request and the
status "No foreground shell is being awaited". The fixture's running-row test
precedes its single Background action. No rendering happens before that failure;
#91's diff does not change the fixture, Control, or Background dispatch. A manually
polled real run_shell future commits running while its caller has not resumed.
Against the old order, the first Background deterministically returns the same
InvalidState (the fixture reaps its process before asserting red). Registering
the current call's receiver before reapply_shell_intent publishes running makes
that test green. Its two-line temporary witness records running then admission;
0->2 lines, not a model request log. Explicit background mode remains receiver-
free, failed publication clears the slot, and completion/later-call isolation
rules are retained. The original integration multiple_calls test passes without
changing its commands, assertions or waits.

Windows run 41192626561/job124512348162 reported draft revision 99, 30 user nodes,
30 accepted receipts and an unfinished frontend. Send workers held their 32
permits across optional HistoryReader::saved display work. Quit drops the
background result receiver but did not cancel those reads; stalled presentation
admission could prevent remaining closing submissions from obtaining a permit.
A stronger version of the existing real closing fixture holds both presentation
slots until its end. The old boundary deterministically fails with exactly 32
saved inputs and frontend unfinished, while retaining the original 10-second
watchdog and every 40-input/draft/FIFO/force assertion. The corrected boundary
passes with both display slots still held: only the optional post-commit
projection observes the existing frontend cancellation token. Durable sends
are never raced against cancellation. Ordinary send/read admission capacities,
UI critical retention, and shutdown ordering are unchanged. A poll-level test
also verifies cancellation releases a pending display future and never starts
new display work after cancellation.

These source counterexamples reproduce each failure class. The original CI did
not save foreground-registration or presentation-admission traces, so exact
past interleavings, or whether other contributors existed, remain unproved.
They are not declarations that a rerun alone fixed an intermittent failure.
The targeted foreground test, 16 outbox tests and unchanged real TUI recovery
test pass locally. New asynchronous guards use the shared 60-second watchdog;
legacy targeted guards were not extended, assertions relaxed or tests ignored.
Full latest-main standard checks, role/delta audit and exact submitted SHA are
recorded in #96 rather than substituting an older tree's successful result.

Latest-main local qualification on afe4c087 plus #96 succeeds: standard checks
1,965 passed / 0 failed / 33 ignored, layout 94, Python 41, watchdog policy, format
and strict all-target Clippy. The separate document-role test passes; bundled
docs checks pass 33 CLI checks / 13 guides / 3 categories / 147 links, in empty
cwd with cleared environment, absent config and no owner API. No earlier source
success replaces the submitted tree's prepush recheck. Build contention was
observed while other task builds ran; it is not a runtime performance result.

Windows CI repair: batch71960f9 run41192167865 failed
ReplaceTests.test_custom_marker_allows_default_delimiters_as_literal_payload;
Linux/macOS passed. The fixture used write_text on LF payload text, which uses
platform newline conversion on Windows, while the parsed before string stayed LF.
The fixture now writes explicit UTF-8 bytes. Exact matching/parser/product behavior
is not weakened or changed. A portable regression proves LF does not match a
CRLF target, leaves it intact, and an exact CRLF block then succeeds. Python64
passes locally; py_compile/layout/watchdog/diff/record-retention pass. Windows
success requires a new CI run and is not claimed from this macOS result.
Evidence: /tmp/issue-94-crlf-tests.log. This supersedes 7115399 as well as the
older JSON-only b2c5b186; it is independent of #91 B's passing-parent repair.

## #98 tool rows, right-side facts and heading-only focus

Base main f1e2a16 includes #96. On macOS arm64/Rust1.99.1,
CARGO_BUILD_JOBS=1 RUST_TEST_THREADS=2 sh scripts/check.sh passes: Rust1969 passed,
0 failed,33 ignored; Python66, layout/watchdog policy, format and Clippy pass.
The bin/visual-fixture build also passes. The target cache is owned by this
worker at ../issue-87/target; the #87 work-in-progress source is not compiled or
changed by #98. No installed binary, real provider, clipboard or user data is
changed. Evidence: /tmp/issue-98-standard-v2.log and /tmp/issue-98-build-v2.log.

Synthetic tests cover normal ID suppression without losing identity fields,
running versus true background/release states, separate body/metadata spans,
long-body metadata omission and retained attention, palette colors, shared
notice indentation including wrapped rows, and heading-only focus with no column
shift in dark/light/NO_COLOR/non-256 modes. Clock painting retains richer cached
background/release facts while changing seconds only, even if its source node
has less correlation detail. No elapsed tick performs a query or Markdown parse.

Actual loopback SSE and native PTYs pass eight conditions (80/140 columns,
dark/light/NO_COLOR/vt100). Each runs one completed, one stdin-held foreground
and one stdin-held background command. Compact rows have no execution-ID prefix;
foreground has no background label, true background does, and exit/duration are
right-aligned. The driver completes the synthetic shells through their exact IDs,
clicks the foreground heading, opens real output, verifies one colored focus row
(or emitted bold SGR fallback), and closes it. Note rows share item indentation.
Evidence: /tmp/issue-98-native-v2/{manifest.json,CASE/*.txt,CASE/raw.vt}. The plain
VT decoder does not model font attributes; exact heading-only fallback styles
are additionally verified by TestBackend, while raw VT retains emitted SGR.
Physical font rendering and Windows native PTYs remain untested.

Failed observations remain recorded: initial focused compile exposed a lifetime
erasure in body_spans cloning and was corrected with owned display spans.
The first full check failed an old left-side literal expectation in
multiple_calls_keep_source_order_numbers_commands_background_and_cancel_reasons;
the test now checks command at left and the human-background reason on the same
row at right, without weakening state/order/cancellation assertions. This also
exposed lost correlation detail during time painting, now fixed with cached
metadata preservation. The first native driver selected a notification instead
of a tool and mistook composer borders for output guides; the corrected driver
clicks the exact rendered header and requires the specific output text. These
harness failures do not establish a foreground publication-order regression.

The user permits #98 review to be unnecessary as restoration of B. #97 owns the
future selected description/command/ID inspection surface; existing exact source,
expanded/original and F6 diagnostic references remain intact. #99's timeout and
closed-preview ownership corrections are NOT claimed by this #98 result and
must be handed off separately as review-required.
### #95 third failure added during investigation

The user recorded macOS645cd36 run41189322766's pinned-tool wait at line1031.
A request-boundary assertion deterministically rejects the old fixture's follow
state before dispatch (red), rather than relying on a longer timeout to observe
its later hang. A pure UI regression then exercises non-tail-window arrival both
before and after the initial tail is cached: following correctly falls back when
there is no tail; already-paused navigation retains the old node in both orders.
The original fixture now pauses and anchors before requesting ordinal0. Its
running->exited metadata, retained text/base offset and anchor assertions remain;
all three10-second legacy guards are unchanged, with no skip/retry allowance.
The focused real-owner case passes three native macOS runs. UI source changes
in this increment are confined to cfg(test); this is not a retention-policy fix.
The original CI had only Elapsed, so its exact cached-node state was not saved;
the deterministic counterexample establishes the invalid prerequisite and repair.

### #95 rebase onto admitted #91 B / #93

The adopted-design EOF conflict keeps the complete afe4c087 conversation design
(including #91/#93) and appends the approved paired-snapshot rule once. No source
conflict required manual edits. The approved cb75209 src/tests patch and rebased
patch have stable ID 7ecc4bde107275ae8ccf7737fdc8fa9ce5488b2c. Independently,
applying the approved source patch onto afe4c087 in a temporary Git index yields
an exact byte-for-byte src/tests tree match with the rebased candidate. This is
source-patch equality, not a claim that the older whole repository equals main B.
Latest-tree standard checks and exact resubmission SHA are recorded in #95;
Windows split x3 qualification remains integration-owned, with no local dispatch.

### #95 ordinary Windows return: no periodic echo behind an in-flight view

2026-10-31, native macOS arm64 / Rust 1.99.1, CARGO_BUILD_JOBS=2 and
RUST_TEST_THREADS=4. Failed ordinary Windows run 41198580797, product 8c4fed7,
reported two selected observations instead of one at frontend_reactivity.rs:902.
Seven latency lines put this at step 6; the last two report about 4.81s/3.39s.
Old-product split runs 41198667760, 41198669358 and 41198671273 all passed their
two shards and audit, but do not override the ordinary failure or qualify this
new source. No rerun/exception was used to erase that failed ordinary result.

Source counterexample: Changed sets progress_running until activity returns,
even for an idle Thread. The old tick reinserts the selected Thread into dirty
while refreshing already contains it. A delayed snapshot/projection can thus
return idle activity and leave a redundant second read queued. The tick helper
was first extracted with exactly the old rule. A fixed-order eight-tick test
failed (0 passed/1 failed, exit 101) because it left a dirty Thread behind. The
correction filters only the existing in-flight set, without new lifecycle state,
epoch, timer, worker, queue, pool or capacity. Real Changed during a read still
advances the epoch and remains independently dirty; stale activity is rejected.

Six selection tests pass after the correction, including that real-Changed
case. The synthetic periodic-poll-witness.jsonl grows 0->9 rows (eight ticks and
idle completion); no provider log is involved. The original 16-update E test,
including exact one-observation, paired sequence and no-reload assertions, is
unchanged and passes three explicit native macOS runs (48 CLI edits). The actual
CLI was rebuilt explicitly before these subprocess checks rather than inferring
its identity from a previously shared target. Watchdogs/production cadence and
retry behavior are unchanged; no assertion or test exclusion was weakened.

This reproduces and closes a source ordering class consistent with slow reads;
the old CI lacks the full admission/tick trace needed to prove its exact past
interleaving or exclude all other contributors. Standard/doc checks and final
SHA are reported in #95. Native Windows/Linux validation on this new source is
still an integration gate, not inferred from local success or old split runs.


## G forms and standalone-client local checkpoint333fd9d

Commits are separated by responsibility: c4bc793 (owned RAG input and its tests),
3b16ef5 (bounded popup cache/geometry foundation),333fd9d (typed forms/client
routing). The combined production/test source at333fd9d passes native macOS
`cargo test --locked --lib`: **1124 passed/0 failed/15 ignored**. Actual harness
lines verify all35 operation-form tests, all61 identities/45 owner forms/16 client
builders, current readback/memory/settlement arguments, three owned-ingest tests
and the scoped Docs-failure/RAG-init client-dispatch test. Initial focused passes
were33/2fail then34/1fail: stale59/60 count assertions and an old guide caption;
all full mapping/argument/screen assertions are retained with current61/62 and
catalogue captions. The final full library run has no failures. Fullstandard,
strict all-target Clippy, native form captures, current-source P3/P6 and3OS
admission are **not yet completed** for G.

The catalogue now runs in the normal UI build; the earlier G1 test-only boundary
is superseded. F8 uses actual typed owner/standalone clients, effect markers,
nonselectable headings, filtered/action caches, operation-specific explanation,
field origin/discovery help and display/execute/send labels. No new Core command,
protocol action, table, worker, queue or generic form interpreter is added.
Input remains bounded1MiB/form and16MiB at the RAG shared boundary. Only the CLI
wrapper reads stdin; TUI dispatch passes owned text and frozen startup paths.
The scoped test replaces2ms polling/raw timeout with a bounded notification
forwarder and existing test_watchdog helper; watchdog policy passes.

Remaining: command/result titles still have an older independent frontend match
and must use the typed catalogue; full popup wheel ownership/cache work is not
qualified by this foundation. Normal-build unused helpers for that pending work
were visible in the intermediate cargo check; do not report a strict clean check.
General saved-inspection reactivity, shared readonly admission, Core projection/
index rationale, actual mutable-target tests, native forms and final gates remain
open in G1–G12. #100 overlap notice6544035614 is retained; do not overwrite its
independent F-based fix. No G branch push/main/release/install/user-data change.


## G1–G4 local standard atf9c2d73 (not G admission)

Sourcef9c2d7337660447fb1526430479cf9ab3f0f1b75 passes native macOS arm64
`sh scripts/check.sh`: **2089 passed/0 failed/35 ignored**, Python66,
layout/watchdog/fmt/strict all-target Clippy. Totals derive from actual harnesses
(1131 library,939 integration,12 block-replacement,7 frontend-structure passes).
Log/source audit remains local. The source is split into title/catalogue mapping,
shared popup wheel/cache, integration caption expectations, nested wait metadata
and guide commits. No full G or3OS/native-terminal claim is made.

Actual new tests cover painted top-owner bounds/epoch, outside/edge/F2/resize
no-ops, same-kind reader/confirmation replacement, queue/structured selection
without execution, immutable original-copy preservation, and one wrap build over
repeated paints/wheels/confirmation keys until width changes. Confirmation height
also uses the cached row count. All production confirmation constructors share
cache/hit-target retirement. Help/details/management readers use lazy source
preparation; model and operation filters cache their row selection. Original
source bytes/copy IDs are not replaced by wrapped/truncated cache rows.

Earlier runs are retained: result-title library1123/1/15, first G4 library1130/1/15
(old unit captions), then unit1131/0/15 plus integration936/3/17 (old result-title
predicates). Eleven integration caption strings were changed to the canonical
catalogue labels; no identity/body/cancellation/scope assertions or watchdogs
were relaxed. Final actual success lines include stale-report ownership and all
three formerly failing original/overview/wait integration tests. Secret scan
fff2076..f9c2d73:12commits/no leaks. No new timing/variance measurement was run.

Still open: native form/popup captures and actual P6 counts/observations; any
remaining non-reader list/form wrapping-cache inventory; all saved-inspection
read/reactivity/source/notification domains and shared-read P3; necessary index
proofs/migration; final standard/CI/reviewer main admission. The archive's twelve
inspection targets must not substitute for the full mutable-field inventory.
The adopted design records status/history/readback coverage and narrowly justified
on-demand/external snapshots plus why private domain helpers may belong in Core.
#100's separate F-based correction remains to be retained on reconciliation.
No G push/main/release/install/user-data change occurred.
## #95 remaining approved changes on F, without E-state replay

Base is admitted F fff2076. Ancestor checks confirm periodic-echo8677807 and
pending-selected307e531 are already incorporated. The new candidate leaves
src/frontend.rs, browser.rs and selection.rs byte-identical to that F base.
Do not interpret a whole E-tree diff as remaining work: F has new Watch/schema/
UI behavior that must remain intact.

The four remaining files (model/http/deadline.rs, tests/response_retries.rs,
frontend/control_tests.rs and ui/view.rs) are unchanged between9fd7b1c and F.
Apply only their previously approved9fd->b01dfe0 delta. After application, each
of these four files compares byte-identical to approved b01dfe0, while the F
frontend guard files compare byte-identical to F. No manual source adaptation,
new policy, #100 viewport/stale-ID patch, reproduction or #103 documentation is
mixed into this branch. Remaining navigation changes are test-only, preserving
all existing product retention semantics and assertions.

The source includes ready-header priority with expired-entry no-poll safety,
paused-clock permanent-error/no-extra-request tests and the pinned-tool fixture
intent-before-dispatch correction with its tail-hydration-order regression.
Fresh local standard/doc-role/bin/docs results and SHA are recorded in #95.
Old0ce ordinary/split successes remain valid only for old source; native/split
qualification of this post-F candidate is a new integration gate.
## #103 terminal-owned link guidance (documentation only)

Source: issue #103 decision comment6543709978 and the user's WezTerm/macOS
observation in comment6543687265 on main afe4c08. The user opened a displayed
file URL with Shift+click under the terminal's default rules. This is not an
agent-run physical-terminal test of the new guide or a universal OS guarantee.
The short optional ASCII absolute-POSIX-path example follows WezTerm's current
hyperlink_rules documentation (default_hyperlink_rules and capture format $1);
it is not a Shellboy path detector and was not installed into a real config.

On native macOS, Python document-role1 and README2 tests pass; both updated User
Guide links resolve to the new source TUI section. check-docs.py against the
existing installed executable passes33 CLI checks/13 guides/147 bundled links
with empty cwd, cleared environment, absent config and no owner/API or state
creation. This checks that executable's pre-existing catalogue, NOT embedding
of the edited Markdown. The edited bodies and new bundled link must be qualified
by the next combined exact-source CI; no Rust build/test ran locally. Neither
installed-binary bytes nor user configuration/data/OS clipboard were changed.
The Japanese User Guide matches the English guidance. The optional bare-path
rule, customized terminal bindings and physical iTerm2 behavior remain untested.
## #100 post-F reproduction and fitting viewport correction

2026-10-31, native macOS arm64 / Rust 1.99.1. New task worktree starts at admitted
F fff2076. Cherry-picking saved test3de75eb required only an additive EOF merge:
all existing F test source, including 2b9514e, was retained before appending the
reproduction. No E-specific browser/admission patch was replayed.

After explicitly building this source's CLI, the preserved real-CLI/held-loopback
model reproduction is red at cycle0: header/internal membership and CLI retain
three rows, the promoted worker title is not painted, and closing/reopening
restores it before the assertion fails. This is an assertion failure, not a
watchdog failure. On the same unmodified F source, the original 2b9514e open-list
foreign-running-row test passes. The tests differ deliberately: the original
checks membership, while the new test also checks actual painted text.

List sorts/retains membership correctly but restores a selected-screen anchor
by increasing TableState offset. At unchanged geometry it previously clamped
only when the viewport grew, even if every row fit. Reconcile a fitting List's
offset to zero. A separate Watch unit is also red on F: its c5785c5 formatting
band computes a local clamped offset while the actual TableState still starts
below the first row. Set the actual fitting offset before formatting/rendering/
visible-detail scope. Keep bounded neighborhood formatting; do not format all
2000 rows to mask the problem. No timestamp, database, membership or browser
read-admission changes are made. The withdrawn future-timestamp lead is not a
clock bug or a reason to repair user data.

After correction, all 58 ThreadBrowser tests pass, including the unchanged
2000-row viewport-neighborhood count assertions. The actual CLI reproduction
passes four alternating running/stopped worker cycles (browser-witness.jsonl
0->8 rows, unchanged browser generation/page count), and the original F test
passes all 16 competing/running-row reorders. New waits use the existing shared
watchdog; no speed criterion, allowance, retry, ignore or assertion relaxation
was added. These are synthetic UI buffers/owned CLI processes and loopback only,
not a trace of the user's original terminal geometry or real-provider behavior.
Final standard/doc-role/bin/docs/record checks and SHA are recorded in #100;
fresh native CI and user review remain the integration coordinator's gates.

## G first saved metadata readonly checkpoint

Source: G worktree based on merge dd1ae66 (main d29e0fc plus G1–G4), with the
first saved-metadata extraction in this commit. Native macOS, pinned Rust1.99.1;
synthetic temporary databases/configuration, no model API or user database.
`cargo test --locked --lib frontend::inspection_saved::`:8 passed/0 failed.
`cargo test --locked --lib`:1143 passed/0 failed/15 ignored.
`cargo clippy --locked --lib -- -D warnings`, watchdog policy and fmt pass.
The initial library compile failed because the fixture awaited DbReply directly;
it now uses its canonical receive method. This was a test compile error, not a
product failure or suppressed retry. The first targeted run after correction and
the full library run both pass.

The blocked-writer fixture exercises actual management_request for all three
commands while the writer is gated; release and shutdown precede assertions.
It verifies exact target identity, observed time and no operation-receipt growth.
Other tests cover canonical message/shell parity, tombstones, terminal Revisit
rejection, malformed/oversized metadata without invented zero values, combined
64KiB JSON budget, closed allowlist before SQL and bounded latest-output work.
No elapsed-time acceptance threshold is introduced; the shared60s watchdog is
only a deadlock guard. Optional scalar copies are bounded before decoding;
required identity overflow is explicit. This does not qualify the full standard,
integration suite, live refresh/shared snapshots, P3/P6, native popup screens or
3OS CI for this source. Those remain open in the G ledger.

## G bounded Run/Turn extraction — local standard checkpoint

The next G unit adds readonly Run/Turn metadata and retains initial saved usage
totals in that same transaction via the canonical saved-usage helper. Context
reason/lifetime preparation is shared with the existing domain implementation.
Required lifecycle scalar overflow is explicit; reason plus Revisit copy shares
64KiB, and owned Run/execution lists report their128-row coverage limit. Actual
prefix VM work remains constant between150 and1150 matching children; small
results retain canonical order. Complete latest-Turn lookup work remains a G9
qualification item for equal-time rows; a finite result alone is not that proof.

Native macOS, Rust1.99.1, temporary synthetic databases and loopback-discard model
configuration only. The13-test targeted saved/lifecycle run passed after fixing
an invalid oversized-JSON fixture. A following full library run passed1149/0/15,
including exact canonical totals and deleted-scope markers; strict library Clippy
passed. The first compile required wiring existing pure context helpers and the
correct collected tuple type. The first targeted test run was4/1 because the
fixture used non-JSON text where SQLite requires JSON. Later standard v5 passed
Clippy/Python/layout/watchdog but stopped1149/1/15 in the library: a newly added
ordering fixture used NULL where started_at is NOT NULL. That fixture now uses a
legal empty timestamp; no schema constraint, assertion or watchdog was relaxed.
Final `sh scripts/check.sh` v6 completed successfully on this commit's runtime
source:2109 passed/0 failed/35 ignored (library1150, integration940, termination_signals12, tool_group_crash_recovery7), Python66, layout94, watchdog/fmt and strict
all-target Clippy. The exact initial totals/deleted marker, legal empty ordering,
blocked writer across all five targets, and existing overview/history/edit detail
integration tests all ran and passed. These results do not qualify live subscriptions,
shared500ms/3s admission, P3/P6, native popup layouts or three-OS CI for G.

## G exact operation receipt extraction

This commit on9adcb77 adds the operation primary-key readonly reader and shares
canonical receipt decoding/envelope preparation with CLI. Native macOS, Rust1.99.1,
synthetic temporary databases. Targeted saved-inspection suite21/0 (including six
operation cases), canonical control::receipt suite10/0/1 ignored, integration
operation_contract suite11/0/1 ignored, strict library Clippy and fmt pass.
The actual blocked-writer management request covers six target kinds and unchanged
receipt count. Operation tests prove canonical null/expiry/old-instance parity,
message and queued/running/completed compact downstream facts,64KiB aggregate
witness limits, no SQLite JSON parsing/copy of8MiB outcomes, explicit corruption/
missing errors, and constant exact-key query work with1000/10000 unrelated receipts.
This checkpoint has not rerun the full standard and is not live subscription,
shared admission, native-layout/P6 or three-OS qualification. No schema, worker,
queue, operation or authorization change; replay/expiry semantics stay canonical.

## G bounded saved attachment references and common field admission

Runtime source: this attachment/reference unit plus its common-field parent,
on288ec0d. Native macOS, pinned Rust1.99.1; temporary synthetic databases and
loopback-discard configuration; no model API, user database or installed binary.
Final `sh scripts/check.sh` v6:2124 passed/0 failed/35 ignored (library1164,
integration941, termination_signals12, tool_group_crash_recovery7), Python66, layout95,
watchdog/fmt and strict all-target Clippy pass. Actual named tests for bounded
metadata roots, exact selection outside the list cohort, explicit foreign record
scope/source, blocked writer across eight read routes and existing structured
history/detail navigation all ran and passed.

The actual frontend integration reads a150-item bounded list, opens a saved
operation's attachment outside that cohort using its explicit foreign Thread,
then follows the source to the exact saved text/node. Its fixture forwards finite
128-slot channels by notification and joins the receiver off the async thread;
it uses the common60s safety watchdog, no elapsed-time acceptance assertion.
Exact-selection VM/fullscan work stays unchanged at1000/10000 other selections.
Canonical small rows retain managed-file unavailability precedence, delivery and
selection/source/tombstone facts; oversize paths/reasons remain explicitly limited.
Neither the saved list nor exact selection performs a filesystem availability
probe. The canonical exhaustive CLI still provides that explicit native check.

Retain observed failures: first attachment suite24/1 found missing canonical
managed-file reason precedence; it was fixed by sharing the existing pure rule,
without broadening CLI reason-copy work. A new reference guard initially failed
to compile because its test moved a boxed value in a match guard; it now borrows.
Next targeted runs27/0 and reference1/0 passed. The initial actual frontend v3 hit the safety watchdog because expansive rows
starved scope metadata; the shared collector now reserves common metadata under
the unchanged128-field/64KiB cap. V4 passed that stage but hit the watchdog later
while the fixture awaited an incorrect original-source pointer.
A v4 targeted filter matched zero tests and is not evidence; the corrected named
collector test and final full standard both executed it successfully. The fixture
now asserts each completed report immediately; v5 exposed a wrong fixture source
pointer (`/text/content`), since canonical history returns plain text at `/text`.
That expectation was corrected to exact source text; v6 dispatch passed before
the standard and again within it. No watchdog was increased or failure retried
without a code/fixture correction. These are not completion of G's live update/
shared-read/domain coverage, P3/P6, native-layout or three-OS gates.

## G7 bounded storage facts and separate physical observation

This commit on c3b3a17 adopts the private GC observation reader and an initial
explicit frontend storage read. Native macOS, Rust1.99.1, synthetic temporary
SQLite/files only. GC observation suite8/0, actual blocked-writer management
route1/0, strict library Clippy, fmt and watchdog policy pass. Tests compare
small complete values/retention eligibility with canonical CLI accounting,
prove bounded actual SQL work with100000 scalar rows, retain incomplete lower
bounds/overflow/unknown values, separate physical timestamps, bound directory
entries, reject symlink traversal and exercise the existing finite file pool.
The management fixture releases its writer and shuts down before asserting;
storage has no invented Thread scope and its read adds no operation receipts.

The first policy check rejected five ad-hoc positive file deadlines from the
archive. They now use the shared60s Deadline helper through its new at method;
explicit expired-input coverage remains intentional. Two fixture compile errors
used nonexistent/default StorageArgs constructors, corrected to the actual
StorageArgs{category:None}; no public type/default was added. Initial explicit
storage still reports saved totals separately from its physical sample. Current
CLI's exhaustive scalar protocol and collection/eligibility are unchanged; the
existing frontend assertion now verifies the new byte-observation value and
complete flag instead of the old exact-scalar presentation. Integration/full
standard on this unit, live refresh cadence/visibility/cancellation, P3/P6/native
popup screens and three-OS qualification remain unperformed.
## #5 stage 2: terminal-free startup

2026-10-31, native macOS arm64 / Rust 1.99.1. An actual child executable starts
with stdin null and stdout/stderr piped, an explicit relative data directory,
empty synthetic config, and bogus parent SHELLBOY data/socket/instance/origin
values. Its ready row identifies its own absolute directory and fresh instance;
two real read-only CLI requests succeed after EOF. A second owner on that data
is rejected, the parent data directory is not created, and receipt/model-attempt
counts remain 0. Captured stdout JSONL grows 0->1 row, remains 1 after repeated
CLI reads and forced fixture cleanup; stderr remains 0. This is not a normal-
shutdown result (stage 3 is separate).

Missing/empty data, invalid serve syntax and inappropriate operation IDs produce
0 stdout / 1 stderr JSON row without opening the inherited data directory. A
non-UTF-8 directory cannot panic readiness serialization: startup rejects it
and closes any acquired owner/endpoint. The latter fixture is Unix-only. All new
process waits use the existing shared 60-second watchdog, not a speed assertion.
The first native path assertion exposed macOS /var versus /private/var aliases;
its expected path now uses filesystem canonical identity, not relaxed readiness.

Existing driver assembly overrides each shell's data/instance/Thread/Run/Turn/
execution/origin; Windows additionally clears an inherited Unix-only socket.
API keys/proxy variables are not globally removed. There is no runtime global
namespace mutation, new table, worker or queue, nor an installed-owner change.
Exact-source standard/doc-role/bundled-guide checks and CI integration are
reported in #5. These local startup fixtures do not qualify Windows nested Jobs,
parent-owned shell termination, normal shutdown, all crash boundaries or a real
provider. Later stages must establish those separately before declaring #5 done.

### Stage 2 restart and readiness-failure fixture correction

After the 20:34 owner restart, worktree/branch state was inspected before any
rerun. Only the expected startup-row specification and process fixture were
uncommitted. The completed #95 serialized check/push had saved exit 0 before
shutdown; interrupted work is not counted as a passing run. Stage 2 is rebased
onto main containing #91/#93 and approved #96, without the private stage 3 draft.

The initial failed-ready fixture timed out because Tokio 1.54.1 Command::output
unconditionally replaces stdout/stderr with pipes (process/mod.rs:1065 onward).
That bypassed its configured read-only stdout handle, so serve correctly stayed
alive after successful readiness. The fixture now uses spawn/wait_with_output
and explicitly pipes stderr, preserving the read-only handle. It retains the
shared 60-second watchdog and exact output/cleanup assertions; production
startup, shutdown and timeout behavior are not changed to accommodate the test.

The first rerun after restart also identified an old non-serve normal executable
in the previously shared target: its actual --help lacked serve, and all four
new subprocess tests rejected its stdout. That run is not serve qualification.
An explicit local bin rebuild and serve-help check precede subsequent process
checks; prior shared-target artifact identity is not inferred from Git HEAD.
The actual corrected process results, standard check, record delta and exact
submitted SHA are recorded in issue #5. Windows/Linux native execution, nested
Jobs, parent termination and shutdown/crash boundaries remain later gates.

### Correction to the inherited stdout fault fixture

The fresh serve binary passes missing/invalid startup, non-UTF-8 cleanup and
EOF/duplicate-owner tests. The read-only stdout fixture still waited because
Rust stdout can treat EBADF as a silent sink on Unix: a standalone native probe
with the exact writeln/flush pattern returned Ok for read-only stdout, but
BrokenPipe for a writer whose reader was dropped. Thus read-only stdout was not
proof of a failed ready write; do not classify that timeout as a product cleanup
deadlock. Preserve the failed attempt and replace the fixture with portable
std::io::pipe, dropping its reader before spawn. Keep explicit spawn plus piped
stderr (Tokio output would replace the configured writer), the shared watchdog,
and exact error/endpoint/lock/database integrity assertions. Production behavior
is unchanged. The final fresh-source process and standard results are recorded
in issue #5; earlier read-only fixture descriptions are superseded by this note.
## #99 development checkpoint (not final qualification)

The first serialized focused run passed 44 preview-related tests. The initial
standard run stopped at Clippy (test-only imports, a now-test-only source accessor,
and a collapsible eviction cancellation branch); these were corrected without
lint allowances. The next standard check completed exit0: Rust1975 passed,
0 failed,33 ignored and Python66 passed, with layout/watchdog/fmt/Clippy.
The bin/preview_gate example build also passed. Evidence:
/tmp/issue-99-focused.log, /tmp/issue-99-standard-v2.log and
/tmp/issue-99-build-v2.log. Newer terminal-no-raw proof, shared observation ranking
and fixture-request-counter changes still require their next serialized run;
this record does not qualify those untested deltas.

Eight real PTYs passed actual DB-worker-gated open, close while pending, reopen,
release, raw-output delivery and final close (80/140,dark/light/NO_COLOR/vt100).
Each also received three real Thread-title Changed updates while keeping its
observed preview notice unchanged. Raw/frames are /tmp/issue-99-native/.
The tested example predates its optional request-counter output; results correctly
record requests=null, not a measured SQLite/raw-read count. Controlled-clock and
DB-gate unit tests, rather than elapsed wall time, establish pending-read behavior.
No paid provider or OS clipboard was involved. A next rebuilt fixture run and
review-required handoff remain pending. No all-OS/native or latency guarantee is
claimed from these local observations.

The later serialized run on the rebased main passed focused3/0 and standard
Rust2059 passed/0 failed/35 ignored, Python66, layout/watchdog,fmt,Clippy and
bin/preview_gate build. Rebuilt native eight-condition results and the versioned
driver pass with exactly two admitted UI preview requests (one retired, one
reopened), fixed observation notices and three unrelated title changes per case.
This is a UI-request count, not a SQLite statement count; the valid-source test
with output_chunk absent separately proves metadata enrichment does not read raw.
Latest logs: /tmp/issue-99-focused-latest.log,/tmp/issue-99-standard-latest.log,
/tmp/issue-99-build-latest.log,/tmp/issue-99-native-latest/ and
/tmp/issue-99-native-versioned/. Earlier null-counter and lint-failure records
remain historical. Final submission/review and all-OS CI are not established by
these local results. The issue comment contains the detailed reproducible report.

Final pure-rebase qualification on main d29e0fc: the serialized standard check
completed exit0 with Rust2061 passed/0 failed/35 ignored and Python66. Layout/
watchdog policy,fmt,Clippy and all targets pass. Evidence:
/tmp/issue-99-standard-final-rebase.log, execution
7748ea6f-0efe-4ba0-b18e-19567feb8e2c. The rebase changes no #99 source; only main's
already-approved ui/threads.rs viewport correction differs from the previously
native-tested baseline. This supersedes the queued-final-recheck gap in the
issue comment, not review-required status or all-OS/native testing limits.
## Pairwise conflict forecast (#104)

Simplified --attr-source helper:4 synthetic cases pass on native Git2.50.1.
Latest-main standard passes2,056/0/35 and Python70; details in#104. Other OS Git/CI remain unqualified.

## G reconciliation on main66d2746

Merge b9c29f2 retains main's #5 termination/admission/Unix cfg and #99 preview
lifetime work. Merge conflicts were module declarations and the old caption
match: keep both operations/os_signals modules and typed captions. Core now
rejects OwnerShutdown through TUI; catalogue returns explicit None for that
no-form command, with an exhaustive match and no panic. Fresh clap inventory
checks64 executable paths:62 applicable bindings plus explicitly tracked serve/
shutdown lifecycle controls and their global options. The integration decision
is documented in the design/decision log, not a silently missing successful form.

Native macOS on b9c29f2: library1186/0/15, selected structured-history/details UI
integration1/0 and strict all-target Clippy pass. The catalogue/lifecycle tests,
main's TUI shutdown refusal/replay test, and blocked-writer saved-storage route
all executed successfully. Initial merge compilation found an old test comparing
a nonoptional catalogue ID; wrapping the same expected identity in Some corrected
the fixture, without changing its assertion. The storage UI assertion intentionally
checks /logical/bytes >0 and /logical/complete=true instead of the old scalar
presentation; canonical CLI StorageStatus fields are unchanged. Diff checks retain
main-identical os_signals, owner_shutdown, preview_reads, streams and tools files.
Full standard and three-OS/runtime qualification for this merged source remain
unperformed; earlier full standards qualify their own sources only.

## G7 bounded deletion observations and dense review metadata

Runtime source: this deletion-read unit and its common-field parent on885ee14.
Native macOS, pinned Rust1.99.1, synthetic temporary SQLite only. Targeted domain
suite7/0, blocked-writer management route1/0 and strict library Clippy passed.
Final `sh scripts/check.sh` v2:2160 passed/0 failed/35 ignored (library1194,
integration947, termination_signals12, tool_group_crash_recovery7, four zero-test
harnesses), Python70, layout95, watchdog/fmt and strict all-target Clippy pass.
Earlier G checkpoint harness labels were corrected against their saved Running
lines; totals/source results are unchanged, not new test evidence.

The readonly saved preview examines256 descendant candidates with a sentinel,
depth8 and1024 combined relationship witnesses. Existing physical indexes admit
candidates before deleted/noncompleted exclusions; larger hidden populations do
not turn negative evidence into a full scan or an invented zero. Small complete
results match canonical preview, including deleted bridge semantics, shared paths,
replacement sources and attachments. Scope/reference truncation keeps unproven
negative counts/permission unknown; a known live/stopping Run still denies deletion.
A1MiB scalar is rejected with InputLimit before UTF-8 decoding/owned copy, and
restoring the cell restores canonical parity. No read modifies selected paths,
receipts or target state. The dedicated exact confirmation/execution and Core
deletion implementation are unchanged; generic preview facts are not authorization.

Dense results reserve permission/snapshot/reference metadata and exact blocker
count pointers under the existing128-field/64KiB field cap; full retained detail
is unchanged. The regression uses50 Run rows and asserts both exact counts and
snapshot/permission/coverage/time facts. Storage category help now states the
canonical rule: collection filters, status shows all categories. GC saved views
reuse the existing terminal-state predicate. No new schema/index/worker/queue or
Core protocol operation. No new observed test failure on this unit. Reactive
notifications/shared admission, remaining index/context/history/status/readback
coverage and G9–G12 evidence remain incomplete.

## G7 saved index initial-read extraction (local, partial qualification)

Source: main66d2746 plus the G branch through7c04dbc and the current saved-index
extraction. Native macOS, Rust1.99.1, synthetic temporary SQLite fixtures;
no paid API or user data. `cargo test --locked --lib index::saved_view::`
passes13/0; `cargo test --locked --lib explicit_saved_gets_finish` passes1/0.
The latter includes IndexStatus alongside existing saved readers while the
writer is deliberately blocked and checks unchanged receipts. Strict library
Clippy passes. The existing edit-adapter frontend integration passes1/0 with the retained
management spaces/coverage/definitions assertions. Canonical index tests pass42/0/1; the complete standard check was interrupted by SIGTERM during all-target Clippy;
these targeted results do not inherit the preceding2160-test standard result.

The initial canonical parity regression caught a refactoring error: a shadowed
witness compared itself instead of the current source, incorrectly accepting
changed revisions. Corrected to compare against `current_witness`; the retained
regression now verifies both unchanged coverage and two stale segments after
revision change. Initial failed logs are retained privately, not counted as
passes. Budget/cursor/selected-space/scalar/disabled-auto-history tests also pass.
No live-observer/P3/P6/three-OS or native layout completion is established here.

Source2ae8c40: the standard attempt completed layout95, watchdog policy,
Python70/0 and formatting, then all-target Clippy was terminated by signal15
(exit143). The cause is not established; no Rust diagnostic or passing
all-target result was produced. This attempt is interrupted, not a successful
standard check. Targeted13/0, blocked-writer1/0, frontend1/0, canonical index42/0/1
and strict library Clippy remain their separately qualified results. Commit
secret scan7c04dbc..2ae8c40 passes. Resume with the standard check before claiming
whole-source qualification; no G publication/admission follows from this record.

## G index resumed standard attempt and cleanup

On source2ae8c40/1bb0441, the resumed native standard attempt passed layout95,
watchdog policy, Python70, formatting and strict all-target Clippy, then library
passed. Integration ended946 passed/1 failed/17 ignored: the real PTY test
`real_tui_accepts_text_renders_proxy_response_and_exits_cleanly` could not see
`一時停止: false` after refreshing index status. The assertion is retained and
the display is under investigation; no full-standard success is claimed.
The earlier SIGTERM was explained by the user's emergency disk cleanup.

User-authorized cleanup removed retired measurement targets and completed
measurement executables (40.78GiB logical). Source/instrumentation, private
logs/results and Git worktrees remain. No open file in the retired G target
was observed before deleting it. The one retained build location is the clone
root target; all future local measurements use that CARGO_TARGET_DIR.

The G index repaint failure is corrected in common field ordering. Native
`cargo test --locked --lib saved_review_field_tests` passes2/0 and the unchanged
`cargo test --locked --test integration real_tui_accepts_text_renders_proxy_response_and_exits_cleanly`
passes1/0 (5.06s recorded, not an acceptance threshold). Exact paused JSON
pointer appears immediately after the original-detail action; coverage, spaces,
definitions and full retained detail are still asserted. All builds use the
root shared target. No full-standard/three-OS success is inferred.
## Footer phase/time/recovery qualification (#85)

Starting main9b4ae34, then rebased onto2b3cd91 for the shared #94 capture helper.
No Core state, schema, public protocol, new worker/queue/scheduler or provider
retry policy changes. The user authorized starting before F/G; current published
F overlap was checked, and later integration rebases. Worker3 received the exact
chrome activity-facts/draw_status recovery wiring ranges before more shared edits;
key-hint selection/layout/truncation remains #87-owned in a separate worktree.

Pure monotonic-time tests pass for saved attempt age/new attempt vs continuing
Turn, same-anchor stability and no equality-driven repaint, tool/request overlap,
both receive/snapshot orders including an older phase in between, stale attempts,
invalid saved times and lost observation. The existing header-liveness assertion
was intentionally updated to Receiving as a transport fact, not generated text.
Snapshot timestamp strings are bounded; wall observation time is excluded from
semantic snapshot equality. Age anchors are parsed on acceptance, not every draw.
The existing Core saved-fact classifier and terminal precedence remain intact.

A temporary real-SQL projection test preserves original recovery_reason_json but
suppresses its active footer after running/completed/stopped saved resolution;
unresolved failed recovery and typed #76 reset facts remain. The old explicit-stop
test previously expected a historical reason as active recovery: it now expects
no active recovery and separately checks the original saved stop_reason. All
1,011 nonignored library tests passed at that checkpoint. Wrong UsageLimit paths,
a fully explicit snapshot constructor and an on_receipt fixture signature were
compile-time test/setup errors, corrected without changing production policy.

The first real PTY run reached successful external CLI retry but still displayed
provider:fixture failure in the footer. This exposed generic EngineEvent recovery
errors being promoted to independent Info notices. The corrected frontend defers
only typed saved-execution recovery/config failures to the existing reactive read;
storage/unclassified errors keep their existing notification path. No string
matching or TTL guesses failure resolution. The same native fixture then passed.

Native macOS ARM64/Rust1.99.1, actual PTY with temporary HOME/config/data-dir,
copy_backend=osc52 and unauthenticated loopback only. Shared scripts/dev/Terminal
and VT frame decoding are reused; no user clipboard/config/provider/data read.
The handler gates first headers/body completion, then observes a synthetic saved
running-group marker while that request is inflight (no early tool execution or
real OS shell is claimed). It removes the marker before completing, then exercises
HTTP400 failure, real separate-CLI run retry and success, then typed quota recovery.
All8 width/palette/fallback conditions pass with4 requests and8 captured stages
per condition:64 frames total. Captures include separate tool/request ages, no
active recovery or stale failure footer after successful retry, quota kind/reset
UTC and explicit wait/retry or /model guidance. A passed reset is not automatic
resume; the unchanged connection-scoped remembered-limit rule still applies.
No new short timer, latency pass/fail bound or settling wait is used: only the
shared capture/CLI60-second watchdog and explicit state/transport gates.

Project knowledge was searched first; it returned the helper procedure, not
relevant new activity facts. Guide semantic scope was degraded/unready; no index
rebuild or knowledge mutation was attempted. P1 and final standard/branch handoff
are separate gates, not inferred from these screenshots or library results.

The existing manual P1 test was reused unchanged:140x40 TestBackend,128 nodes,
50 tool rows,20 warmups/500 timed interactions, same debug profile. Copied native
lib-test executables from baseline2b3cd91 and candidate66ac885 were run in three
interleaved pairs with no compilation during the timed portion. p95 microseconds:
8350->7327,5713->6935,8919->6300. Candidate observations stay below8ms and relative
+2ms; no speedup is inferred from the noisy baseline (two baseline values exceed
8ms under shared-machine load). Both preserve131 layout builds,258 unit builds,
16510 unit hits and all focus-only reuse assertions. This is a current-main
incremental comparison, not a fresh historical1fec7f0 measurement. Artifact/source
witnesses and logs are retained in the temporary P1 directory. Source changes
made during baseline build are restored before any candidate check.

A later source review replaces aggregate MIN on active groups with one existing
first-match LIMIT1 read (bounded timestamp) so capturing a tool age does not force
an aggregate full traversal beyond the old EXISTS behavior. A lost-observation
regression also prevents a new snapshot from fabricating first-byte age: age stays
unknown until a new receive observation, without counting the unknown gap.
Older mismatching receive observations cannot displace a newer early candidate.

The first full integration run exposed real compatibility regressions, not flakes:
a sampled133-second UI observation was not committed to the new phase anchor;
and removing the entire RecoverySnapshot also removed the intentional historical
recovery panel after stop. Phase anchors now commit the existing sampled UI time
and never go backwards. RecoverySnapshot.resolved distinguishes historical panel
facts from current footer ownership, preserving that panel, original reasons and
stop details while clearing only active footer/action facts. The unchanged
frontend_activity suite8, external-CLI reactivity case1 and tui_recovery suite2
all pass after these corrections. No wait length or assertion of saved history
was weakened. The native fixture's old 'waiting' expectation after HTTP headers
was intentionally changed to transport Receiving under the adopted #85 contract.
The fixture likewise checks absence of active footer recovery, not absence of the
historical recovery panel. The initial four integration failures are retained in
logs; they are not covered by the separate #96 unrelated-CI classification.

The later exact-main #91B comparison is NOT a closed P1 gate: baselineafe4c08 and
candidatef432751, same debug fixture, three interleaved pairs yielded p95us
8579->9006,8690->8370,8335->10961. Both sides exceed8ms under shared-host load,
and the third candidate delta exceeds2ms. Cache counts/reuse assertions remain
identical. All observations are retained, not replaced by the earlier passing
checkpoint or called a speedup/causal regression diagnosis. Host load around the
build was10.65/10.27/9.85; one lib-test compilation took11m23s with concurrent
workers and1 build job. A controlled low-contention paired measurement is needed
before claiming this P1 admission goal, with no timer/assertion relaxation.

Resource coordination followed the user notice: the already-started final
receive-order lib build continues at1 job; no subsequent Rust build/check starts
until worker1 releases the #96 standard-check slot (its current build uses2 jobs).
The saved native P1 executables need no rebuild to inspect host-contention effects;
a short quiet observation interval was requested directly. Existing/user processes
are not interrupted. The previous over-budget P1 numbers remain visible and no
closed gate is claimed merely from a future rerun.

After explicit slot release from workers1/3 (both holding all new Rust work),
the already-built baselineafe4c08 and final receiver-fix candidate executables
were observed without rebuilding,11:27:45-11:27:59UTC. Three interleaved P1 pairs
p95us:4490->4447,4398->4465,4418->4435. All candidate values satisfy8ms and
+2ms relative goals in this controlled interval; cache counts131/258/16510 and
focus-reuse assertions remain identical. The earlier over-budget loaded-host
values remain above, not discarded or called a causal speedup diagnosis.
Binary hashes, source/diff witnesses and complete logs are in the quiet P1
capture directory. The two peers were notified once of results and slot release;
no new local Rust work starts until the next #96/#95 resource slot is released.

A final race test additionally passes Preparing(a)->receive(a)->Preparing(a)->
Awaiting(a), and the analogous running transition: bytes alone do not invent
inflight, but the matching later saved inflight projection retains reception.
All15 activity/time cases pass on that source. The final latest-main standard
check and rebuilt native matrix are still separate gates after the resource hold.

Shared helpers were reused for record deltas and PTY/VT lifecycle. Another
extraction candidate was measured from saved shell commands:3 actual lib-test
artifact-selection/paired-build scripts,4275 characters (the fourth matching
entry is the measurement query itself and is excluded). A source-witnessed
paired-artifact helper could remove repeated boilerplate; this task does not
expand #85 into that new helper implementation.

After the user-reported normal owner restart, the clean worktree/branch and
completed observations were verified rather than replaying completed operations.
The final serialized sequence on source6303d91/mainafe4c08 completed exit0:
CARGO_BUILD_JOBS=1 RUST_TEST_THREADS=2 sh scripts/check.sh gives1,972 passed /
0 failed /33 ignored, layout94, Python41, fmt, strict Clippy and watchdog policy.
The debug product was then rebuilt and the actual temporary-owner PTY matrix
repeated successfully:8 conditions/64 screens,4 loopback requests each, including
external retry, historical resolved panel and quota guidance. No stopped build is
claimed as success. The heavy slot was released directly to worker1 afterwards.
Subsequent changes in this qualification commit are record-only; Rust and fixture
source blobs remain identical to the fully checked source. CI is not dispatched
by this worker, and the branch is handed to worker4 as review required.

The user subsequently requested one shared elapsed presentation for footer,
tool, owned-work and notice durations, retaining subminute tool tenths, and the
saved ended_at time/date beside terminal phases. These follow-up sources are
not covered by the earlier green gate until their new validation completes.
The broader performance-policy update makes p95/CPU observations only; prior
loaded and quiet values remain recorded, without repeating a quiet measurement.
Structural job/read/draw counters and virtual-time redraw bounds remain gates.
Formatter follow-up gates initially found two obsolete expectations (60秒待機
versus1分0秒 and133s versus2分13秒) and a guide scanner interpreting a dynamic
completed-time example as a literal navigation label. Expected strings/example
notation were corrected without weakening duration/source/clock assertions.
Before integration of main #98, the formatter/end-time follow-up passed targeted
elapsed/calendar/activity/footer tests, sh scripts/check.sh (1,977/0/33,
Python66/layout94/fmt/strict Clippy/policy), and the rebuilt native8/64 matrix,
now requiring a saved terminal HH:MM alongside completed answer frames. Main
then advanced to9fd7b1c. Its three presentation conflict hunks were resolved by
retaining #98 tool geometry, body priority and cached release facts, applying only
the shared formatter and recognizing an existing hour/minute suffix during paint.
This latest integrated source requires a fresh final gate; earlier green is not
claimed as that gate. No force push or own native CI is used for the replacement.
Final source on maind29e0fc passes sh scripts/check.sh:2,064/0/35, Python66,
layout94/fmt/strict Clippy/policy. Rebuilt actual PTY matrix8/64 also passes,
including saved completed-time labels. Detailed source/result evidence is in#85.
Subsequent record-only commit leaves Rust/fixture blobs identical to checked code.
#85 final owned-chain source8796e5b on2954dda passes standard2,078/0/35,
Python70/layout94/fmt/strict Clippy/policy plus rebuilt native8/64. JOBS2 and
TEST_THREADS2 used under reviewer16:24 override; no elapsed-time regression or
external-process intervention inferred. Current main66d2746 also contains the
later stage3 stack, which is not covered by this checked-base gate. New source
review/Windows CI remain distinct; no rerun of failed41214341584 was requested.

### #91 Conversation Band And Header Extent Follow-Up

2026-10-31, macOS arm64 / Rust 1.99.1, single-job Cargo and two test threads.
Candidate code 3670eacec9365d3cb977835ed39583bb5da7ffed is rebased on main
19b9f87ef76e6786cbad3128e15e27d8cc6a1224. `sh scripts/check.sh` passes:
Rust 2058 passed / 0 failed / 35 ignored, Python 66; layout/watchdog, fmt,
Clippy and all targets pass. The separate chrome preflight passes all nine
cases. `cargo build --locked --bin shellboy --example visual_fixture` passes.
Evidence: `/tmp/issue-91-width-qualified-v5.log`, execution
7e570b9a-a56f-421f-a98c-abb44f2f3181. No installed binary was changed.

Fresh real-process PTY/VT captures pass 27 cases: 80/81/140 columns plus
79/83/139/141, each dark/light/NO_COLOR; 80/140 additionally use TERM=vt100.
Every capture checks exact full-width header color with one-column text margins,
input colors through x=1..width-2, normal outer cells and canonical OSC52 payloads
for slash/focused/original-page copy. The first 21 cases include synthetic local
SSE input followed by PageUp and return-to-tail captures; no provider is called.
The OS clipboard is never touched. Captures are in `/tmp/issue-91-width-after-v5`,
`/tmp/issue-91-width-odd-after-v5` and `/tmp/issue-91-width-vt100-after-v5`;
executions ed1d7078-2aee-45d8-86ca-401018681413 and
8efcf7be-d6eb-4979-8e45-58c51ce24678 both exit0. Binary SHA-256:
a16294d8b1555fcbe15b00e0e34430fe1bcbe71e9a94a220618984dce0eda949.

The earlier baseline did not reproduce the user's one-cell-short continuation;
this change enforces the requested geometry, not a proven cause for that physical
terminal symptom. Before/after synthetic cell evidence is retained separately.
Validation exposed TestBackend's unpainted wide-glyph continuation slots; the
full-color invariant is asserted on the actual Frame buffer and real VT cells,
not those backend placeholders. Earlier failed checks are retained in
`/tmp/issue-91-width-qualified.log`, `-v2.log`, `-targeted-v3.log` and `-v4.log`:
the last full run found two old header-position/minimum-banner assumptions.
The updated contract asserts both blank margins, phase at column one and a
compact freeze label at eight columns; it does not drop the visibility check.

Untested: physical GUI terminal rendering, real OS clipboard completion, native
Windows/Linux PTYs and a fresh opt-in release P1 latency/memory profile. The
standard functional suite is not claimed as that performance measurement. No
new worker, queue, timer, DB read or source-format field is introduced.

#91 additional explicit trailing-cell qualification: test-only script changes
assert every live/PageUp/return-to-tail conversation row, not just save colors.
All 21 live width/palette cases pass again, producing 63 per-scene edge audits:
colored continuations fill the entire inset, and non-band rows keep both last
content cells at the normal background. Fresh Python66 also passes. Evidence:
`/tmp/issue-91-width-edge-audited/`, `/tmp/issue-91-width-edge-audited.log`, execution
669162aa-3da8-4187-a790-6b0346d02b37 exit0. Product src and binary are unchanged
from the standard-tested 3670eac; this adds no new Rust qualification claim.

## G saved index plus main5321310: exact-source standard qualification

Source0a5569b2ac4d0a7d9e582fbedfb0ed5f0fbc061a, native macOS/Rust1.99.1,
`sh scripts/check.sh` on the shared root CARGO_TARGET_DIR succeeds:2194 passed,
0 failed,35 ignored. Harnesses: library1223/0/15; integration952/0/17;
termination_signals12/0/1; tool_group_crash_recovery7/0/2; main and three examples
have zero tests. Python70, layout95, watchdog policy, formatting and strict
all-target Clippy pass. Commit secret scan7c04dbc..0a5569b passes. Private
named-harness audit/log retained; these are this source's results, not the old
2160-test run or the intervening interrupted/failed attempts. The original PTY
index refresh assertion succeeds. No paid API or user data.

After qualification, the authorized cleanup ran Cargo clean only after no open
file/process in root target was observed: Cargo reports24978 files/39.7GiB
removed. Its missing target makes a subsequent du return ENOENT; this does not
mean cargo clean failed. Earlier retired .local cleanup inventory is preserved.
Workspace2.7GiB/.local2.6GiB and disk free162GiB were then observed separately.
No new semantic code followed qualification. Next build must use the one root
location and be announced in #41 before long Rust/clippy work. No three-OS,
G5/G6/P3/P6/final native-layout or complete-G admission is established here.

## G private context-usage reader extraction (partial qualification)

Native macOS/Rust1.99.1, base2322b57 plus the shared-reader extraction:
`cargo test --locked --lib compaction::context_usage::` passes5/0; the existing
`compaction::edit::tests::legacy_large_usage_feeds_context_and_baseline_without_rewriting_rows`
passes1/0; `cargo clippy --locked --lib -- -D warnings` passes. An initial
`context_metrics` test-name filter matched0 tests and is explicitly not a
passing regression claim. Build start was announced in #41. A single root
CARGO_TARGET_DIR, one build job and incremental disabled were used after clean.

Assertions cover manual expected canonical latest-by-rowid/current-profile/model
selection, unknown newest usage without fallback, raw replacement timestamp
comparison, exactly two reads in a caller-owned transaction and preparation
after DB shutdown. Huge/malformed/negative/out-of-range usage JSON normalizes
as before without rewriting saved bytes. A1.2MiB timestamp and1MiB model/profile
cell reject bounded display reads while canonical reads retain their existing
contract. Invalid limits/oversized display identity fail before a table exists.
Captured scope stays distinct from the public result. No real API/user data.

This qualification does not prove bounded total latest-attempt/replacement SQL
work or connect the live inspector: G9 query plans/cost and G5/G6 shared/adopted
reads remain mandatory. No full-standard/P3/P6/three-OS result is established for
this extraction. The earlier2194/0/35 run remains scoped to0a5569b.
## Context-edit wait observation (#102)

Reconstruction/prototype only; exact operation timing/source references and log
coverage limitation are in#102. Existing safe-boundary policy is retained, with
read-only waiting_reason projection and queue-start invalidation. Synthetic SSE
with controlled foreground/background stdin, plus virtual-clock readback cases,
are not yet run. No Rust build/standard/CI or integration claim. #99 preview/read
ownership is preserved. No actual provider or user DB mutation was performed.
#102 reader2/footer1/gated-SSE1 pass. Standard2,076/0/35, Python70/layout94/
fmt/strict Clippy/policy and bin build pass on checked source3817003/base66d2746.
Fixture compile corrections add the optional snapshot field and use current
Control::new; no production scheduling/order/timeout change. Full evidence in#102.

### #102 post-review qualification scope

The owned macOS chain `41eadd51-1a25-441b-881d-210b2ceabb24` qualified source
`6b8c0c818628bd8724eee5c0b8c06d6b2ef03bec` on base
`1ee0d8405323c4ce50c542e4dc8090422faaf2b7`: targeted footer test,
`sh scripts/check.sh`, and `cargo build --locked --bin shellboy` all passed
with `CARGO_BUILD_JOBS=2` and `RUST_TEST_THREADS=2`. It exited 0 and released
at 2026-10-31T17:06:27Z, with process-group cleanup confirmed. This supersedes
neither preserved historical source records nor native cross-OS qualification.

The subsequent review correction omits damaged auxiliary wait witnesses and adds
`damaged_wait_witness_does_not_block_run_get_or_projection` (eight cases).
Only formatting and `git diff --check` have run for that correction; the new
regression and standard check await the next allocated gate. The preceding
full/bin result does not qualify this changed source. No additional Rust/bin,
PTY, quiet chain, installed binary change, provider call or user DB mutation ran.

Ancestry clarification: `bc9582d` was the observed fetched `origin/main`, not the
checked source's ancestor. The checked source descends from `1ee0d84`. A final
rebase attempt encountered conflicts in `docs/design/control.md` and
`tests/runtime_features.rs` while replaying the initial feature commit; it was
aborted without retaining partial integration. Latest-main integration and its
native CI remain separate, with the integrator. No whole-stack equivalence claim.
## #87 stage 1: contextual hints and readonly navigation

macOS arm64, Rust 1.99.1, synthetic temporary databases only. UI-focused tests
passed 352/0 (3 ignored) before the shared readonly-key helper gained an explicit
Ctrl/Alt preservation test. Subsequent full library run passed 1013/0 (13 ignored).
Width 0..179, configured send/newline invalidation and unchanged-cache reuse,
notice precedence in history focus, real original-page continuation availability,
and F1 popup return are covered. Initial standard runs exposed old label/help
expectations and an F1 Thread-information regression; those are corrected, and
ui::dense_thread_rows_and_selected_preview_stay_compact passes independently.
The last full run did NOT pass: frontend::persisted_output_identity_is_delivered_
before_each_history_window hit its existing 60-second watchdog after 927 other
integration passes (17 ignored). No watchdog/test-state weakening is applied;
a final latest-main check remains required. Evidence: /tmp/issue-87-check-final.log,
/tmp/issue-87-check-verified.log, /tmp/issue-87-thread-f1-test.log.

Native PTYs using the existing standard-library helper passed 16 combinations:
80/140 columns; dark/light/NO_COLOR/vt100; default Enter and custom Ctrl+Enter
send bindings. All cover empty composer/image guidance, typing/newline keys,
completion, F2 long-answer escape guidance and return. Eight default-binding
cases also cover canonical saved Markdown, history focus, details, uppercase O/C,
real OSC52 bytes (not a host clipboard claim), F1 over original and Esc return.
Separate loopback SSE holds an actual Turn open and confirms Esc interruption /
Ctrl+C stopping hints at both widths. Evidence: /tmp/issue-87-hints-pty-v5/
(manifest includes the binary hash) and /tmp/issue-87-running-pty/. Earlier PTY
attempts used incorrect predicates (newline alias rendering, an offscreen heading,
an old popup title, and clipped notice suffix); their failed observations remain
in /tmp/issue-87-hints-pty*.log. No product fix is inferred from those harness
predicate corrections. The final source adds pending-original suppression and
preserves Thread-browser F1 information; a rebuilt final-source capture and
latest-main standard check are still required before final qualification.

No paid provider, real clipboard/image acquisition, user data/config, installed
binary, release, Core event/schema or protocol change is part of this stage.
Windows/Linux native PTYs and measured P1 interaction comparison remain untested.
The canonical code-copy chooser, numbered block targets, /copy preference/all,
finite complete-block retrieval, copy character counts and image-failure /attach
alternatives remain pending; these observations do not establish #87 completion.

Latest-main continuation: the task branch is rebased onto the exact #91 B main
parent afe4c087. The only rebase conflict was additive design text; the incoming
#93 contract and main's E/#91 qualification text are retained. The rebuilt native
PTY matrix passed all 16 cases again at /tmp/issue-87-hints-pty-rebased-v2/;
manifest and current binary SHA-256 agree at
8ec5c970fbcd8856f117e809d58137370c1ed7cf4d73f77a681995ac86839df0.
The captured selection row uses the corrected "history c" guidance rather than
forcing Tab (which would leave an already-focused history). The actual running
Turn scenes also pass at /tmp/issue-87-running-pty-rebased/. The first rebased
harness run appended a second [ui] table to main's now-OSC52-safe fixture and was
rejected by TOML before spawn; the corrected driver appends only bell/palette/
bindings to the fixture's existing table. Product safety was not relaxed.

A latest-main RUST_TEST_THREADS=2 sh scripts/check.sh is still running at this
recording point (/tmp/issue-87-check-rebased.log); Python41, watchdog/layout,
format and Clippy have passed, and the Rust tests are in progress. No full
standard-check success or all-OS result is claimed yet. Resource coordination
now defers any additional Rust build/check until worker1's #96 check releases
the host; already-running processes are not interrupted. This supersedes the
earlier final-source-capture gap only, not the pending standard check/P1 or
canonical code-copy implementation gaps.

Final stage-1 standard-check result: the existing latest-main check completed
exit0. RUST_TEST_THREADS=2 sh scripts/check.sh passed Python41, integration-layout/
watchdog policy, format and Clippy. Rust results: library1016 passed/13 ignored,
integration936 passed/17 ignored, live-thread-patch12 passed/1 ignored,
usage-aggregates7 passed/2 ignored; total1971 passed/0 failed/33 ignored.
Evidence: /tmp/issue-87-check-rebased.log, execution
513db94c-5cc0-4132-8538-df43a3d4652f. The selection-guidance regression is included.
This supersedes the pending-check status above; it does not establish the cause
of the earlier frontend watchdog failure, OS-wide success, P1 performance or
completion of the remaining canonical code-copy/image-failure work. No Rust
process remains from this task. Both worker1 and worker2 received one concrete
slot-released notice so #85's quiet observation can proceed; no new Rust run is
started during that observation.

### #87 Remaining Copy/Image Paths: Qualification Pending

Additional WIP code extends the already-qualified contextual-key stage with a
canonical chooser, numbered assistant captions, source-digest validation, Unicode
copy counts and image-failure `/attach` advice. Static formatting/layout and Python
syntax checks pass; compilation, new source/ownership tests, full standard check,
P1 measurements and the new `scripts/check-code-copy.py` real PTY matrix remain
pending. Earlier stage-1 PTY captures do not prove these additional behaviors.
Only synthetic fixtures and intercepted OSC52 are planned; no installed binary,
real clipboard, paid model request or user data is part of this qualification.

### #88 Saved Notification References: Partial Native Qualification

macOS/aarch64, exact8097b1d on main805efc9, shared target, two build jobs and
two test threads: `sh scripts/check.sh` passed formatting, clippy, layout94,
70 Python tests and2116 Rust tests (0 failed,35 ignored). All four new source,
rename/delete, generation/scope and off-window original unit cases passed.
`cargo build --locked --bin shellboy --example visual_fixture` passed; both
binaries were immediately copied to the task's `.local-bin/` before testing.
Execution d77c5af6-fbd2-4169-8fa6-8c789aa6fdc2 ended1 after383.004s with confirmed
process-group cleanup. Binary SHA256:
`a798074f53d4dc1e1b4a3f9f213d8111bddc62636f37a6464c5228e9bacff211`;
fixture SHA256:
`114ea0672883a09ee94d3e15514414c94a0301ca37658b52ea422f41a474052c`.

The synthetic PTY matrix passed80/dark/shell including exact original outside
the current history window.80/dark/child showed the current name, then timed
out at its60s watchdog awaiting a display-freeze label after Tab. Saved scenes
show selected-history original/copy hints and the paused-follow down arrow;
`history_interaction::select_history_item` sets follow=false, `chrome::footer_lines`
renders that arrow, and the freeze label belongs to the separate F2 mode.
The harness predicate is corrected to those actual selected-history/follow
signals, but has not been rerun. Native rename/delete and14 unstarted matrix
cases remain unqualified. Evidence: `/tmp/issue-88-second-qualification-pty/`
and saved shell output parts `/tmp/issue-88-second-qualification-shell.json`,
`/tmp/issue-88-second-qualification-tail.json`,
`/tmp/issue-88-second-qualification-tail2.json`,
`/tmp/issue-88-second-qualification-tail3.json`.

The first chain e97a1c3d-e65a-4fac-9f97-8c565fb5ce57 stopped101 at clippy's E0425
(new test in the wrong module); no Rust tests/build/PTY ran in that chain.
That failure remains in `/tmp/issue-88-first-qualification-shell.json`.
Python SQLite3.51 synthetic SQL/query-plan observations are non-Rust evidence,
not native acceptance. No paid API, user data, installed binary or host clipboard
was used. P1 is deferred, record-only and non-gating. No matrix rerun, cross-OS
qualification or overall acceptance is claimed by this record.

### #88 Corrected Full Matrix And Latest-HEAD Standard

The third chain supersedes the partial-matrix limitation above, not its failure
history. On macOS/aarch64 at8f9e457af8dbafa6be92f1f5278393a877b7d2e8,
`git fetch origin` confirmed main805efc9 and rebase was a no-op. Rust/Cargo inputs
were identical to8097b1d; copied binary/fixture SHA256 values matched the recorded
`a798074f...` / `114ea067...` hashes before use. No rebuild was needed.

`python3 scripts/check-notice-references.py --binary "$PWD/.local-bin/shellboy"
--fixture "$PWD/.local-bin/visual_fixture" --out /tmp/issue-88-third-qualification-pty`
passed all16 cases:80/140 columns x dark/light/NO_COLOR/vt100 x shell/child.
Each shell scene displayed bounded command/background facts without raw output,
then opened the exact saved original outside the current history window.
Each child scene distinguished two identical short names by saved identity,
showed the new current name without input while history-follow was paused,
opened only the correct child, and reacted to deletion without input. No OSC52
clipboard command was emitted. Raw captures and screen snapshots are retained
with the manifest in `/tmp/issue-88-third-qualification-pty/`.

The same bounded chain then ran `sh scripts/check.sh` at latestHEAD: layout94,
70 Python tests, fmt, clippy and2116 Rust tests passed (0 failures,35 ignored).
Execution7716219a-0ed5-4133-8cfc-e357a38b7aae exited0 after360.771s with confirmed
process-group cleanup. Saved output is in
`/tmp/issue-88-third-qualification-0.json` through
`/tmp/issue-88-third-qualification-3.json`. Two build jobs/test threads and the
shared target were used. No additional Rust/PTY/P1 chain started on release.

These are synthetic native macOS results, not Windows/Linux or physical-terminal
qualification. P1 remains deferred, record-only and non-gating. Python SQLite
observations remain separately classified. Both prior failed attempts remain
recorded. Push approval does not imply acceptance; reviewer review is required.

### #105 Frozen Cold Pair: Development Debug Information

macOS/aarch64, rustc/cargo1.99.1, two build jobs/test threads, no profile/Rust flag
overrides: frozen main5ecbebc03b43d9b1b760d64d93eca14141a2cfa6 versus profile-only
7a4bfc8880203b2c5ff08cd8db8cfa332cd7eb4b. Each ran `sh scripts/check.sh` exactly
once in its own initially empty temporary `CARGO_TARGET_DIR`: fmt/clippy/layout94,
71 Python tests and2125 Rust tests passed (0 failures,35 ignored) on each side.
Verbose shellboy dev/test commands show debuginfo=2 versus line-tables-only.

Allocated target snapshots:5773640 KiB/5.5G versus4680264 KiB/4.5G, an18.94%
reduction. Executable bytes before/after: main111329272/107014568;
integration171932160/165743952; termination_signals9987192/9779800;
tool_group_crash_recovery55526808/53677032. Elapsed440.9526/427.8692 seconds are
single-run observations, not acceptance thresholds or a controlled speed claim.

After candidate size capture, a temporary Cargo example deliberately panicked
(exit101); its actual stack retained `examples/issue105_backtrace_probe.rs:2:23`
and `examples/issue105_backtrace_probe.rs:3:13`. Probe and both temporary targets
were removed in finally blocks. Pre-leg free bytes139730665472/139564847104
exceeded the40 GiB guard. No shared/worktree-local target was modified by the pair.
Evidence: `/tmp/sb105-verify-evidence.pz0fk0dv/` (results.json, baseline-check.log,
candidate-check.log, candidate-backtrace.log); execution
f424a5d9-4033-486a-bdf2-b97dd598c8d2 exited0 after874.413s with group cleanup
confirmed. The older805efc9/3a933824 pair is historical context, not this result.

Main advanced to #88 during measurement; the pair stayed frozen. Subsequent
rebase/latest-main standard checks and Windows/Linux CI are separate and not yet
qualified by this record. No extra comparison, P1 run or cold retry was performed.
### #72 External Shell Error Catalogue: Synthetic Python Qualification

macOS/aarch64, Python3.12.7/SQLite3.51.0:12 new catalogue tests passed; complete
`scripts/tests` discovery passed83 tests in7.192s. Fixtures initialize the current
conversation schema17 inside temporary synthetic data directories only. Assertions
cover deterministic path/number/time/hex grouping, exact group/call/result-node
references, same Thread/Turn/step/overlap restrictions, counts/paired fractions,
rare recovery examples, secret canaries (derived bytes and CLI JSON), bounded cut
input/encoding loss, source SHA256 unchanged/read-only writes rejected, explicit
rebuild equivalence, in-place completion/GC/deletion refresh, cap/schema/options
failure, atomic replacement cleanup and symlink/hardlink rejection. Output prefix
EXPLAIN uses indexed output_stream seeks. No raw stdout was copied.

`python3 scripts/measure-error-catalog.py` created10,000 synthetic executions,
5,000 failures, then changed one saved exit code before an incremental refresh.
Observed full1.323557s/refresh1.398745s; refresh identified2 changed facts and9998
unchanged facts, with5001 failures afterward. These are bounded-rescan/atomic
replacement observations, not append-only delta reads or performance gates.
Evidence: `/tmp/issue-72-scale-final.json`, `/tmp/issue-72-python-first.log`;
execution2472dac9-c44c-4314-a783-fe8bb2f71361 exit0/cleanup confirmed. The scale
subprocess has only the60s watchdog; its temporary fixture was removed.

Earlier development observations were1.222/1.290s at an earlier source. One
expanded unit case initially failed because its fixture used literal backslash-n
instead of a newline; the fixture was corrected and all12 cases reran successfully.
Redaction remains heuristic (arbitrary-secret detection is not established),
lexical recovery association is not causation, and data remains untrusted.
No user DB, model/API, provider credential or real command replay was used.
Full standard checks/Windows/Linux and reviewer acceptance remain pending.

### #72 Native Windows Failure And Explicit SQLite Lifetime Fix

Initial batch30 native CI41244820590 passed Linux/macOS but failed Windows job
124665975622 with20 Python errors: WinError32 during staging-file replacement,
unlink and temporary-directory cleanup. Evidence:
`/tmp/shellboy-batch30-ci-failed.log`. This is a task-related resource-lifetime
regression, not an unrelated timeout eligible for a blind rerun. Python's SQLite
connection context commits/rolls back but does not close its connection; the
writer still held the staging database open when publishing it.

The author fix closes statement cursors, finishes commit/rollback and explicitly
closes the writer connection before replace/unlink. Source/catalog query cursors,
configuration-failure connections, fixture setup/inserts/test queries and the
scale fixture are explicitly scoped too. Cleanup failures are chained to the
original publication exception rather than masking it; the previous snapshot
remains intact on write/replace faults. No retry, sleep, GC, ignored error or
weakened assertion is introduced.

Three added regression cases retain strong references to every tracked SQLite
connection/cursor, assert explicit closure before replacement/unlink, exercise
read/refresh/rebuild, inject write/replace faults and check exact original error
identity/atomic snapshot retention, and expose cleanup-error chaining. The15
catalogue cases pass on macOS after the fix. New native Windows qualification
and the exact-source standard check remain pending; neither prior macOS success
nor retained-handle simulation establishes a Windows pass.

After the lifetime changes, complete Python discovery passed86 cases in7.549s
(macOS/Python3.12.7/SQLite3.51.0). The same synthetic10k fixture passed full and
changed-fact refresh:1.365133s/1.462936s,2 changed/9998 unchanged facts, no timing
gate. Evidence: `/tmp/issue-72-windows-lifetime-python.log` and
`/tmp/issue-72-windows-lifetime-scale.json`; execution
fa8d6e3e-90f7-4dbc-8537-4f6179101955 exited0 with process-group cleanup confirmed.
These local assertions do not replace a new native Windows run.

## #97 required description follow-up: pending qualification

Source-only schema change and regression fixtures cover enabled/opt-out required
sets, absent/empty execution and command label fallback. The required-entry-only
serialized request delta is14 UTF-8 bytes; token/model compliance is not inferred.
Two synthetic real shell calls must persist exited/exit0 facts; no provider or
user database is used. Rust/standard results remain pending shared allocation.

## Grouped saved usage (#101): pending qualification

Source/static work on basee83047f only: 20 known inputs10..200 require sum2100,
mean105, max200, p50100, p95190 and cache ratio0.5; fixed fixtures separately
exercise nullable/invalid scalars, states/scopes, offsets/subseconds, insertion
watermarks,168 groups and10,000 candidate limits. Query-only/no-write and held
writer dispatch, schema17->18 row preservation/reopen and indexed EXPLAIN are
separate assertions. Runtime/standard results are not yet available. Durations
are observations only. No API/provider/user-data/installed-binary changes or
TUI changes are included; no new table/worker/queue is introduced.

#101 review update supersedes the pending index/migration plan: no schema change
or new index remains. The upgrade fixture is removed; query-plan/count gates now
require existing primary-rowid range access, bounded candidates and explicit
excluded/malformed/non-current time counts. No prior Rust test result exists.

#101 first allocated chain cb8aabc0 checked formatted source1be86f76/basee83047f:
breakdown10, CLI1 and writer-held read1 passed; recorded synthetic exact/capped
read durations2.937/67.836ms, not thresholds. Layout94/Python71/fmt passed;
strict Clippy stopped on Command-size-driven large_enum_variant in existing UI
enums, so the full Rust suite did not run. Static correction uses boxed slices
only for three new optional text arguments, preserving JSON strings/null/empty
and cursor/timezone behavior without UI/G edits or lint suppression. Regression
assertions cover <=200byte Command and serde roundtrips; corrected source remains
unqualified until a new explicit shared-slot check. No index/schema/migration.

#101 latest-source qualification: chain797554cd-26da-4509-82e9-ba43ef90fb16
exited0 at2026-10-31T22:28:46Z, group cleanup confirmed. Exact checked code
fda663e4953be7a0b2ff63e68c468909af535128 / base1ac2277eaa1ffe87da9b175bc93ff62cbeecc118.
Approved own src/lib.rs and tests/integration/main.rs mtime updates (no byte
changes/deletion) plus explicit manifest and verbose compile proved the actual
own source path. Breakdown12, CLI1 and held-writer1 passed positive count gates.
Full standard2144 passed/0 failed/35 ignored (lib1168,integration957,examples19),
Python71/layout94/fmt/strictClippy/policy passed. Fixed stats/caps/EXPLAIN and
excluded-time/nullable-wire/Command-size assertions all ran. Synthetic exact and
capped read observations2.798/62.872ms are not thresholds or production timings.
No index/schema/migration, separate binary/PTY, provider or user-data work ran.
The earlier Clippy failure and invalid zero-match chain remain in issue101 and
/tmp logs; neither qualifies corrected code. Native3OS/latest-main integration
is still separate. This record-only follow-up does not change the checked code.

## v0.5.0 post-#117 preparation finalization

The three preparation commits rebase without conflicts onto exact main
`1f519332d9e8a09bf5d50f4eb2416e94625a4826`, including #101 and #117.
Main's ordinary native3OS CI41265533220 is confirmed success at that exact SHA;
it is not evidence for the new version/guide/helper preparation commits.
Notes now include near-tail scroll reversal, retained navigation anchors and
loading feedback from #117. Package/lock remain0.5.0; schema17/RAG3/protocol2
are unchanged. Unmerged #107-#109/#115 work is not included or claimed complete.

Finalization does not run a new binary build, release workflow, tag, installer
or user-data operation. Prior private macOS14/16 -> 17 qualification remains
source-qualified above, not relabeled as final-candidate-byte evidence. The
existing candidate_ref release mode and both upgrade commands are ready for
reviewer-authorized final-candidate checks. Preparation-branch native3OS CI is
required before review handoff; build/release/tag/install permission is separate.

### Extended release cut: #120 stage1 / #119 / #121

The reviewer adds those three deliveries before final preparation qualification.
Notes are drafted against author branches' configuration guides: extras are
bounded/non-overriding and not semantically interpreted; credential/transport
header exclusions remain; context_role defaults developer and user is recommended
for Claude via LiteLLM. Mapping occurs at send time without rewriting saved
history. Only internal dialect refactoring is included from #120, not native
Messages or later opaque-block replay. Actual source/API verification and final
branch CI must follow integration/rebase; author-branch docs are not a main pass.
The #117-only preliminary tree passes Python95, layout95/watchdog, package/lock
0.5.0 parsing and diff checks (executiondbe00421 exit0/cleanup); these results do
not qualify the not-yet-integrated extended cut. No new build/tag/install ran.

## v0.5.0 complete-cut source finalization

All requested delivery is now integrated at exact main
`a3e00bed359172d331951831ebf7ea3b8d769d65`: #101/#117 plus #120stage1/#119/#121.
The four preparation commits rebase without conflicts onto it. Ordinary native3OS
CI41266782750 attempt1 is verified success at that exact main; preparation's
version/embedded-guide/helper changes still require their own exact-SHA branch CI.

The final notes are checked against integrated src/config.rs and configuration
and CLI/Agent guides. Extras remain opaque/non-overriding/credential-restricted;
context_role defaults developer and maps at send time, with user recommended
for Claude via LiteLLM. No native Messages/opaque provider-block support or real
provider/cache guarantee is claimed. Schema17/RAG3/protocol2 and package/lock0.5.0
remain unchanged by finalization. No local Rust compiler/build, installer, tag,
release workflow, paid provider or user-data operation is run. Prior synthetic
upgrade evidence retains its original source/binary hashes; final-candidate-byte
checks remain reviewer-controlled after preparation/main admission.

Complete-cut build-free checks pass at the final preparation tree: Python95
(including all9 release-upgrade SQL/WAL cases), layout95/watchdog, package/lock
TOML agreement at0.5.0 and `git diff --check`. Executione78698fd exits0 with cleanup
confirmed. No Rust slot is used while the shared cache is being cleared; standard
Rust/native3OS checks run only on the pushed preparation SHA in GitHub CI.

## v0.5.0 publication validation

On macOS arm64, the reviewer ran `check-release-upgrade.py` twice against the
candidate binary, whose bytes match the published macOS executable. Both PTY
runs exited 0, using synthetic data and loopback only: verified public v0.4.0
(old binary SHA-256 prefix `286f9d17`, checked against its SHA256SUMS), schema
14 -> 17; and a staged synthetic schema 16 -> 17 with `--start-schema 16`.
Both passed ledger entries 15/16/17, RAG 3, search, mock exec and clean stop.

Candidate installer checks passed on macOS sh, Ubuntu sh, and Windows
PowerShell 5.1 and 7 in run 41269475088. Installer checks against the published
files and upgrades on Linux and Windows were not performed. See
[publication](../development/publication.md#v050-publication-2026-11-01) for
the exact source, public checksums, release runs and executable comparisons.

## #86 owned-work section

Local, pre-rebase macOS arm64 observations on the in-progress tree: focused
live-work frontend tests (13) and UI tests (11) pass; `cargo check --tests`,
strict Clippy, and the existing hidden-output and virtual-clock tests pass. The
virtual clock test counts 600 redraws across 600 synthetic seconds and no
clock-driven read actions. A separate ten-row synthetic case counts 60 redraws
across 60 synthetic seconds with no clock-driven read actions. The existing
hidden-output observer test issues 40
notifications without scheduling output reads for the hidden scope. These do not
by themselves establish every #41 P2/P5 multi-consumer condition.

Synthetic loopback PTYs at 80 and 140 columns, dark/light, NO_COLOR, and vt100
show the owned background shell section; all eight existing row-vocabulary
scenarios pass. A separate synthetic loopback PTY and replay show a shell-ended
wait, its visible target row and estimated 30-second deadline. A separate
process-limited PTY shows a live synthetic subordinate Run. Row-limit variants and
motion-off remain unverified. The
128-node/50-tool redraw-only fixture reports p50 2796 us, p95 2845 us and max
2981 us (500 samples); it does not populate ten owned-work rows or supply a
matched baseline, so it is not a maximum-row performance comparison. Timing is
observational, not an acceptance threshold.

Full branch CI on all three OSes, the maximum-row hidden-output count gate, an
exact-tree matched-baseline performance observation and review
remain outstanding. No real provider, installed executable, or user data is used.
## #113 compact --dry-run qualification

New own worktree issue-113-compact-preview starts at main02fda155; the old
preparation-only worktree is not reused. compact.preview is additive/read-only
and all ordinary compact mutation modes remain unchanged. Collection runs on one
query-only WAL snapshot via the existing finite presentation pool. Original-node
counts and stage source_nodes are separate when a virtual spill is summarized;
synthetic replacement IDs have the same36-character width as actual UUIDs.

Initial rust-slot check --tests succeeds. The first focused build was interrupted
by the owner restart and is not a test pass. Restarted lib run6c12f610 passes12/0;
extended lib runs9ff8a5e/e6fa5110 pass14/0, including actual deterministic adoption
sizes/targets, #112 short-marker versus real visible indivisible refusal, default
spill order, source protections, ancestry equivalence, bounded unknown coverage,
SQL trace/query plans and CLI variants. The first IPC compilation fails on an
untyped fixture channel; its explicit unit type/unused import are corrected.
The next IPC run reaches the watchdog because Control.start was first attempted
after the writer gate: owner startup legitimately uses its writer. The fixture
now finishes startup before capturing baseline counts/holding its WAL writer;
no watchdog duration or behavior assertion is relaxed.

Warm-owner real local IPC in executiona944a9cb passes1/0, across all6 modes with
the writer still held and an uncommitted title change. Node/replacement/source/
path/app_meta/operation_receipt/attempt counts remain unchanged, writer rollback
is observed and counted provider requests stay0. Unit summary comparison itself
uses one synthetic loopback response, not a paid provider. All stores are temporary
and the OS clipboard/config/user data are untouched.

Strict lib Clippy first rejects tuple type complexity and a single-range array;
use a domain type alias and from_ref without lint suppression. Tests Clippy then
rejects a pure helper placed after a test module; the helper is moved before it.
Those failures remain unqualified. Latest tests add actual saved-part reuse and
malformed-cache miss after an explicitly synthetic path rewind, plus rendered
virtual/actual spill size equality. Their final result and exact-source native3OS
CI must be recorded separately. Python95, layout96/watchdog and diff checks pass.

Final corrected local qualification passes focused14/0 and strict tests Clippy
through rust-slot (log issue113-qualified), with positive-count guard. Cached
parts/invalid cache, virtual UUID rendered size, forged hidden bounds, and zero
removed messages for preflight budget refusal are covered. Registered real IPC1/0
is qualified on the unchanged routing/fixture above. Full standard/native3OS CI
is deliberately left to the exact pushed branch; no full local suite is claimed.

## #113 initial native CI catalogue correction

Exact7747290f CI41272580406 fails the same executable-catalogue assertion on all
three OSes: clap exposes --dry-run but compact's shared CLI binding omits it.
All other library tests, integration suites and termination/crash suites pass;
this is a task-related registration omission, not a Windows intermittent failure.
No same-SHA rerun is used. The existing DryRun logical field and false-default
flag binding are added to compact's catalogue. Its help is generalized so it is
truthful for both RAG and compaction. Manual owner forms remain a strict subset:
no new unimplemented checkbox or mutation builder is exposed. The exact clap
coverage test remains unchanged and must pass rather than weakening assertions.

The unchanged full executable-catalogue filter passes9/0 and the dry-run CLI
contract case passes1/0 locally through rust-slot after the binding correction
(execution39e4198e exit0/cleanup). Rebase onto latest main1120c8bb is required;
that main delta is publication/status/acceptance documentation only. Original
CI7747290f remains failed; latest exact-SHA3OS CI must pass before handoff.

## #113 after #107/#109 main qualification

Author rebases the approved four-commit forecast change without conflicts onto
exactbfb501e8275a871b8765812040b752782b497cc9 after #107 and #109 land. Own
entry-file mtimes are refreshed inside rust-slot to avoid cross-worktree metadata
reuse. Sourceaddcc6af passes check --tests plus preview14/0, real IPC1/0 and full
catalogue9/0, total24 positive executions (execution71ebae35 exit0/cleanup).
No forecast policy/queue/runtime behavior changes during rebase. The earlier
native greenbe644276 remains old-base evidence; latest exact-SHA native3OS CI
must qualify this rebase before the coordinator integrates it. Old published
refs are retained rather than force-rewritten, with owner cleanup after landing.

## #90 one motion per region

Local macOS arm64 (Darwin 25.3), branch `issue-90/motion` on `63952ab2`:
`cargo check --tests`, strict Clippy (`--all-targets -D warnings`) and the focused
lib tests (`ui::motion ui::live_work ui::activity ui::redraw presentation::rows
layout_cache_tests`, 57 passed) pass. Virtual-clock tests count: foreground shell
with spinner and the same scene without a spinner give the same frame count
(101 per 10 s at the <=10fps cap; no history revision, layout rebuild or
deferred action); spinner alone with a still footer uses the same step; only
the owned-work heading blinking gives exactly 60 frames and 60 brightness
changes in 60 s, on the section's seconds boundaries, and the existing
600-second owned-work test still counts 600 redraws (blink coalesced with
elapsed seconds); motion off and `NO_COLOR` give 0 blink frames; completed idle
schedules nothing (`completed_idle_has_no_animation_and_no_unsolicited_frame`).
Spinner frames are width 1 (ordinary and CJK); painting changes only the mark
cell of one row; the heading blink changes only the `◉` cell's color.

Synthetic loopback PTY (temporary root, one bounded tool call, 2 model
requests, `ulimit -u 1000`): 80/140 columns, dark/light, `NO_COLOR`, `TERM=vt100`
and motion off. With motion on the foreground `sleep` row cycled the braille
frames and, after it finished, the streaming answer row did; about 20–22 frames
per 2 s; 0 frames in 3 s after completion. Motion off showed only `⏵`/`▸` and
4–5 frames per 2 s (seconds updates). Heading blink color was not inspected in
PTY (the decoder records text). The quiet background-only scene, Windows/Linux
terminals and real fonts are unverified in PTY; spinner shape awaits the user's
choice. No real provider, installed executable or user data is used.
## #108 first lightweight qualification failure

At source88edcf2c/basecdcb70da, allocated execution1bf25314 passes formatting
then `cargo check --locked --tests` fails on five unsupported rusqlite FromSql
uses: usize ordinals in retained/lifecycle readers and a test, plus optionalu64
raw length/oldest sequence. One unused test import is reported. Own-path compile
is visible in verbose output; execution exits1/cleanup confirmed, slot released.
No targeted tests ran and this chain is not a pass. Correction reads SQLitei64
and checked-converts ordinals/nonnegative metadata, preserves NULL and rejects
negative values. Existing raw test adds0/i64::MAX/NULL/negative assertions; test
count remains14+3+2. Corrected source is formatted but Rust-unverified until a
new explicit slot; no automatic retry or full local standard check is performed.

## #108 checked-integer qualification and IPC fixture correction

At sourced225f8ec/basecdcb70da, explicit executionefae60c2 passes fmt and
`cargo check --tests`, then retained14/0 and raw3/0 with positive count guards.
Own-path compile is confirmed; no Fresh substitute is used. Registered IPC2
both fail at their first real ThreadSet: fixture supplies bare UUID operation
IDs and receives OperationExpired (no active instance prefix). This is not an
observation pass. Execution exits1/cleanup confirmed and releases the slot;
there is no automatic retry. Test-only correction uses the actual owner instance
prefix for ThreadSet and the later explicit ShellRead. Production/leaf source and
the17 passing cases are unchanged; corrected IPC2 and latest exact-source CI
remain unrun. Full standard is still CI-only; final acceptance awaits107main.

## #108 latest lightweight positive results before #107 main

Explicit slotf37d7ca1 on sourcef78663e445068d39cf954788f282f351fbd7bc00 /
basecdcb70da passes fmt, `cargo check --tests` and registered IPC2/0. SHA/base/clean
and positive exact-count guards pass, own entry-file mtimes force own-path
recompilation, exit0/cleanup confirmed and shared Rust slot released. Production
source and the17 cases are unchanged from d225f8ec's retained14/0 plus raw3/0;
this is split-source evidence, not a claim that all19 ran in the last chain.
No full local standard, Clippy, PTY or native3OS result is inferred. Real IPC now
exercises the title-change notifications using the actual instance ID; synthetic
GC/output growth/terminal/tombstone are labeled, and original revision/bytes/cursor
stay retained through current metadata refresh. Explicit test-side cursor replay
succeeds without a raw-read/registration call in the observation reader.

Textual conflict forecast before #107 landing reports frontend.rs,
frontend/inspection_read.rs and ui/inspection.rs between the task branches.
The #108 author owns resolving the rebase while retaining both list and retained
source dispatch/targets. Final acceptance requires that #107-main rebase plus
refreshed checks; preliminary branch CI cannot replace it. #117-main release
preparation remains the reviewer's priority interrupt.

## #108 preliminary native CI lint correction

Ordinary CI41266443031 at source6fdb980e fails on all three OSes in strict Clippy:
collapsible_if in retained capture and original-request decoration. This is
related task code, not an intermittent Windows failure; no same-SHA retry or
successful standard/native result is claimed. The corrected let-chains preserve
short-circuit ordering and both target limits/serialization behavior, without
lint suppression. The reviewer authorizes build-free correction/push/CI; no local
compiler/build/test rerun is made. Preparation rebases onto main1f519332 with
#117 before pushing; latest native CI must qualify that exact resulting source.
The previous published branch is retained to preserve the first CI's history;
a new own task branch carries the rebase rather than force-rewriting it.
Final #107-main rebase/qualification remains required and release preparation
preempts this task when #120stage1/#119/#121 integration completes.

## #108 after #107-main author rebase

Rebased the task onto exact03bf8570b0dac5335af7eefc8b8cd16046e7d180 after #107
admission. Author resolves frontend.rs/inspection_read.rs/ui/inspection.rs while
retaining both Lists and RetainedSources module/target/capture/read/prepare paths,
list_command ownership, original request decoration and retention classification.
A later formatting-only conflict retains both enum branches. No other worktree
is edited and no counterpart change is discarded. Own source before final record
is7b1c40ad plus rustfmt-only ui/inspection.rs; runtime semantics are unchanged by
that final formatting diff.

rust-slot execution428190ae passes check --tests and retained14/raw3/retainedIPC2,
then existing #107 list adapter7 and registered listIPC1, total27 positive test
executions. The latter covers all4 list routes and8 real IPC Changed commits.
Exit0/cleanup is confirmed. The prior source5e20cf1e three-OS CI remains qualified
only on its older base; latest native3OS checks must qualify the new pushed SHA.
## #125 proactive threshold compaction

Environment: macOS (darwin) sandbox worktree issue-125-proactive from main
0d922b9e, temporary data dirs and a loopback mock Responses endpoint; no real
provider or user data. Commands via rust-slot: `cargo check --tests`,
`cargo test --test integration -- proactive` (4/0: config defaults/override/
rejection; adopted once with exactly one summary request and one
`compact list` event `reason=proactive_threshold`, `state=adopted`, trigger
100/150; no summary request or event below threshold, with global 0, or with a
connection 0 override; a rejected summary is recorded once and not retried at
the later boundary of the same Run, Turn completes, zero summary nodes).
Related `cargo test --lib -- readback compact context_usage driver` passes
180/0. Not run locally: the full standard check and Linux/Windows; those run in
GitHub CI on the pushed branch. Providers that omit usage are only covered by
the unknown-usage rule, not by a live provider.

## #133 compaction summary request usage

Environment: macOS (darwin) sandbox worktree issue-133-sumusage from main
48a85799, temporary data dirs and loopback mock Responses endpoints; no real
provider or user data. Commands via rust-slot: `cargo check --all-targets`,
`cargo clippy --all-targets -- -D warnings` (clean), `cargo test --lib --
compaction:: usage readback:: gc:: storage:: driver` and `cargo test --test
integration -- storage proactive compact usage` (61/0). Evidence: N=3 summary
requests (2 map, 1 reduce) with mock-reported usage give `usage get`
`compaction.requests=3`, `compactions=1`, input 350, output 37, cached 80 with
1 unknown, cache_creation 5 with 2 unknown, `coverage.summary=recorded`, and an
empty `model_attempts`; the same range repeated from cached parts sends 0
requests, adds no record and lists `summary_usage.requests=0` on its event,
while the first event lists 3/350/37 (`compact list` via the retained summary
node). The record range read uses the app_meta primary-key index. A typed
refusal keeps `summary_usage` (1 request, unknown values) in the error details.
The #125 proactive path over a real owner shows `metrics.summary_usage`
(1 request, input 120, output 6, cached 30, cache_creation 4) and `usage get`
`compaction` 1/120/6 with conversation input 210 unchanged. Schema 18 upgrade
matches a fresh schema and counts `summary.usage.*` bytes.
Not verified: real provider usage reports for summary requests; Linux/Windows
and the full standard check run in GitHub CI on the pushed branch. In one local
batch, unrelated `control::driver::shell_output::drain_tests::successful_incomplete_output_is_saved_and_cancels_unexecuted_calls`
failed once under concurrent sandbox load and passed on an isolated rerun.
`scripts/error_catalog.py` now requires schema 18; `python3 -m unittest discover
-s scripts/tests` passes (95).

## #127 prompt caching hint

Environment: macOS (darwin) sandbox worktree issue-127-cache from main eca1b81b,
synthetic requests and a loopback mock Messages endpoint; no real provider or
user data. Commands via rust-slot: `cargo check --tests`, `cargo clippy --tests
-- -D warnings` (clean), `cargo test --test integration anthropic_messages`
(20/0). New fixtures check: breakpoint paths and count (exactly tools, system,
conversation tail; at most 4; all `{"type":"ephemeral"}`; none on thinking
blocks or the trailing `Shellboy context v1` line; no top-level marker); the
cached block sequence of each request is a prefix of the next request's across
a tool round trip and a new Turn; with `context_role = user` the tail stays
before the context line; default-on and `prompt_caching = false` over loopback
(opt-out body contains no `cache_control`, `system` is a string); Responses and
Chat encode identically with and without the hint; config defaults, opt-out,
`cache_control` rejected in Messages `extra_body`, and `prompt_cache_key` without
`prompt_caching` rejected. `cache_creation_tokens` is saved from the Messages
fixture (100) and round-trips through the usage whitelist (`cargo test --lib
usage`, 59/0; `--lib -- dialect config compaction`, 116/0).
Not verified: any real Anthropic cache read or write (requires approval after
credit returns: second request `cache_read_input_tokens > 0`, record
`cache_creation_input_tokens`); full standard check and Linux/Windows run in CI.
Local `runtime_features::headless_stop_boundaries_*` failed in this sandbox with
the restarted owner reporting the data-directory lock unavailable; it does not
use the Messages dialect and is left to CI.
## #124 state-driven frontend fixture preparation

Historical Windows cd86d259/run41272742726 attempt1 fails at shutdown joins5/8s
and the proxy's independent10s phase gate. The issue records additional107/109
same-SHA intermittent failures. Keep those failures distinct from later reruns.
The changes and per-case conditions/budgets are documented in frontend-stability.
All original5/8/10s shutdown bounds, draft phases5s, saturated-outbox5/10/15/2s
and the shared60s diagnostic watchdog remain at their original values. Proxy
phase progress now follows consumer oneshots instead of an independent10s speed
requirement; missing consumer progress still has its unchanged state watchdog.
No runtime deadline, queue capacity or production observer is changed.

Local rust-slot check --tests passes. New receive/drain helper regressions and
the retained-batch cancel/quit/force case pass. The initial same-Thread rewrite
incorrectly demanded a completed model answer from a no-provider fixture and
failed its existing5s guard; corrected matching uses the actual submitted draft
and Thread durable-acceptance event plus the original saved-instruction SQL check,
not model completion. That correction and edit_adapter/persisted_output_identity/
structured_history each pass1/0 locally. No timing cap is enlarged or assertion
removed. A later Clippy attempt selected library metadata without Lists after
rebase, even though own source includes that variant; it is unqualified. Force
own entry-path recompilation rather than changing the source API to fit stale
shared artifacts. Final source will be checked again before Windows qualification.
Five consecutive actual Windows4-thread CI passes at one frozen SHA remain the
acceptance gate; build/OS/CI results are not inferred from macOS focused passes.

## #122 bounded deletion marker

Base48a85799; synthetic temporary SQLite/data directories only, no installed
binary changes, user-data deletion or provider/embedding requests. Marker wire
compatibility is tested with the exact old protocol2 Request shape, omitted and
null optional args, and malformed count/hash rejection; an old released executable
was not used. Project hybrid RAG had no relevant task history and reported its
docs semantic scope not ready; it was not rebuilt. Current issue122 and adopted
repository sources are authoritative for this change.

macOS own-entry rust-slot check --tests passes. Focused executioncc809752 gives
registered marker6/0, UI18/0, bounded/real frontend deletion unit22/0. The latter
includes existing indexed/physical-count SQL gates and new exact/bounded digest,
deleted-bridge, depth overflow and known SHA-256 encoding checks. Later execution
31c652a4 passes strict tests Clippy, catalogue9/0, canonical deletion plus UI23/0
(5 canonical and18 UI), and marker6/0 at the shared-derived admission ceiling.
Marker tests assert added descendants and same-count substitution refuse without
changing physical/deleted Thread counts, root revision or GC admission; a fresh
marker succeeds; root-only leaves new unselected children live; current live Run
blockers remain;256 descendants attest257 IDs, overflow yields explicit no-marker,
guarded execution fails closed, and legacy unmarked deletion still handles258.
UI tests verify exact marker transfer, no Y without a marker, stale-triggered fresh
preview/request ID, rejection of old responses and a newly required explicit Y.
Operation-form entry also uses the existing guarded confirmation, not an unmarked
mutation. No new real-time guard, timeout increase or weakened SQL/count assertion.
Integration registration100 and watchdog policy pass. Local full standard suite
was not run; standard checks and native3OS qualification run on the pushed SHA.
Initial compile failed on SHA0.11 hex formatting and the new error hint arm; both
were corrected without dependency changes. An exact-block patch refusal wrote
nothing and that repeated compile is not claimed as a successful qualification.
## #132 automatic compact-list reason

The real #125 mock response -> reported usage -> next boundary -> adopted summary
fixture reproduced metrics.reason=null before the fix (execution7296dff1,
1 executed/failed, exact expected proactive_threshold assertion). Copy the already
bounded reason used by top-level reason into metrics; no SQL/row/text/admission
change. Existing top-level output and failure fallback remain. Own-path rust-slot
check --tests and readback10/0 plus proactive integration3/0 pass (2e638f9a).
The latter exercises adoption, below/disabled thresholds and summary failure.
Readback regression includes both legacy automatic_trim and automatic_trim_attempt
without a replacement node and asserts failure in both reason fields. Existing
indexed/physical count gates pass. No user-data edits or provider requests; mock
loopback responses only. Standard/native3OS CI must qualify the pushed final SHA;
no local full standard suite is claimed. Project hybrid search found no task
history; unavailable docs semantics was not rebuilt.
## #123 external observation retention

The focused owner/frontend integration cases use a bounded loopback
model-catalog responder and an isolated SQLite owner; the unrelated Thread
change is submitted through the real CLI and owner. Separate index and deletion
confirmation cases check unrelated changes, retained evidence, disabled Y, and
no second preview response. No real provider or user data is used. Full standard
checks and native Linux/Windows coverage run in branch CI.

### Recovery transition time (#129)

A committed transition from preparing, running, or waiting to `recovery_wait`
stores one RFC3339 `details.last_failure_at` in the existing reason JSON. The
same enriched error is in the durable recovery event. Existing code, message,
hint, and object details are preserved; non-object details are retained under
`original_details`. A stale generation, settled Turn, repeated transition, or
rolled-back transaction cannot replace the prior reason or add an event. The
original caller-visible error remains unchanged. Older, malformed, and oversized
reasons still follow Watch's existing bounded unknown-time behavior.

The covered entry paths are: preparation with a new or existing Turn;
permanent attempt admission failure; capacity failure in the driver; request
client initialization failure; and a permanent provider failure through the
retry/overflow path. These converge on the same transaction writer. The tests
count the saved field and compare the durable event to the saved reason; the
provider failure is synthetic and does not contact a server.

## Post-v0.5.0 schema 18 synthetic upgrade

On macOS arm64, `scripts/check-release-upgrade.py` used the public v0.5.0
archive (SHA-256 `641a01415bc73e56dd3b4287207b2966bf054faeafdb1f071974360727f01e61`;
extracted executable `06a25d8ca88678e0f3cdf0f1a0b0cd51b795c9e6c44982425955046794bf215c`)
and a debug candidate built from `5cb06aaa` (binary SHA-256
`dcc4dad4690022da0df918642c8973306d830c23a8443a276c64241d20fe4bd5`).
Both report version 0.5.0. The temporary synthetic public-schema 17 fixture
upgraded directly to 18 without staged migrations. The unchanged ledger prefix
plus migration 18, both indexes, integrity/foreign keys, saved originals and
lineage, held delivery, usage, conversation and RAG search, mock exec, and clean
shutdown passed; RAG remained schema 3. Five model and twelve embedding calls
used loopback mocks. The `scripts/tests` cases also cover historical schema
14/16 paths, an existing synthetic summary-usage row, incorrect indexes and
invalid schema arguments. This is not a real-data, paid-provider, native
Linux/Windows binary-upgrade, installer, or future-release qualification.

## #118 Navigation structural boundaries (partial)

Own-worktree macOS rust-slot validation, synthetic TestBackend fixtures only:
baseline characterization19/0 (9f3496b3); ownership check --tests +19/0 +view41/0
(517d24d2); enum check +19/0 +navigation2/0 +view41/0 (9c822221); extracted-step
check +19/0 +view41/0 (42d3c823); atomic-read check +19/0 +navigation2/0 +view41/0
(03a5b0fd). Repeated characterizations are repeated qualification, not 95 distinct
cases. The six marked behaviours remain unchanged. Metrics include new setters
and enum writes: 147 ->141 mutation/transition sites, 395 ->307 scroll lines,
20 ->18 stored fields. No timing threshold, cache budget, protocol, Core, worker,
queue or dependency change. No real terminal/clipboard, user data or paid provider
validation. Native branch CI still required before handing this checkpoint off.

The final full-field metrics audit also counts view_revision and all projection
geometry writes: baseline151 direct +10 transitions=161, checkpoint99 +56=155.
The earlier147/141 comparison is the narrower legacy inventory, not a different
outcome. Fields20 ->18 and scroll395 ->307 use the same archived source and
helper. check/fmt + scrolling6/0 + ui_scroll_stream/refresh11/0 (57f169e8) pass;
metrics-helper4/0 and test watchdog policy pass. Native branch CI is pending.

First branch CI 41300987588 (3d5dc0fb) failed strict Clippy on the new test module
preceding impl ThreadView; no behavioural test failure is claimed. Move that
module to EOF, without suppressing the lint. Local strict clippy --tests and
characterization19/navigation2 pass (2aa2b2d6). Replacement exact-SHA CI required.

## Resource Benchmark Stage 1 (#116)

Scope: Python scripts, documentation and an opt-in Linux CI job only; no Rust,
Core, schema, provider account or other-agent changes. Portable synthetic tests
exercise owner/descendant PSS (not RSS), missing metrics/owner, PID-start-time
churn, deterministic SSE progression, per-Thread bounded tools and environment
isolation. These are correctness tests, not performance thresholds.

The local macOS debug binary is source-built through rust-slot and copied in
the same slot before transport checks. A real disposable PTY verifies visible
first frame and pasted composer echo; disposable `serve`/loopback SSE checks
exercise all five rounds, exact saved answers and successful native shell
cleanup. Local transport checks replace only the PSS reader with an explicit
`transport_smoke_no_linux_pss` stub: they are **not Linux PSS observations**.

Linux release-binary PSS and startup are qualified by manually dispatching
`ci.yml` with `footprint=true`. Inspect its exact-SHA artifact's `status`, all
four N cases, five rounds each, PSS process sums, nine requests/four tool calls
per conversation and startup fields, in addition to workflow/job conclusion.
The artifact records machine/OS/binary hash and CI source SHA. Broken sampling
must be error, not zero or incomplete success. Normal native Linux/macOS checks
remain independent; Windows PSS is not supported. Real-provider performance,
physical display latency, peak memory and cross-agent comparisons are untested
and outside stage 1. See `scripts/bench/README.md` for the workload discrepancy
with the upstream reference and the full measurement boundary.

### macOS frontend initial-observation readiness (#138, CI half)

The real-fixture delayed-`CurrentView` regression permits initial `Thread`,
`History` and browser updates while holding selected refreshes, rejects the
browser-only baseline, then explicitly releases the actual updates. The pure
readiness matrix covers both delivery orders. The original paired-observation
case retains 16 measured CLI mutations and its exact-one/shared-sequence,
unchanged-generation and unchanged-page-count assertions. Existing watchdogs
and the informational latency target are unchanged. See
[frontend stability](frontend-stability.md#macos-paired-observation-baseline-138-ci-half)
for the source panic and comparison with #124. Local focused repetition and
three ordinary exact-SHA Linux/macOS workflow runs qualify this change; their
actual outcomes and URLs belong to the handoff evidence, not a presumed pass
in this acceptance definition. Windows remains an integration-batch check.
## Resource Benchmark Stage 2 (#116)

Scope: Python bench scripts, docs and an opt-in Linux CI job; no Rust/Core
change. `scripts/tests/test_fake_model.py` checks, on any OS, that each of the
three wires yields four tool calls then five fixed answers, schema-shaped shell
arguments, auxiliary replies, the per-round tool budget and the request cap.
These are correctness tests, not thresholds.

Local macOS `--smoke` runs (no PSS; not observations) drove Claude Code, Codex
and opencode through all rounds for N=1/3 and jcode for N=1/2 before jcode was
restricted to Linux: its first macOS TUI start registered a launchd hotkey
agent outside the temporary HOME (removed; no other home state remained).

Linux observations come only from `ci.yml` dispatched with `footprint=true`:
inspect the `compare` artifact's `status`, every agent's `status`, four N
cases with five rounds, the fake model's per-round tool/answer counts, PSS
process lists and startup samples. CI 41306805531 (fac69f4f) completed all five
agents; the final branch SHA's run is recorded in the #116 handoff. Real-model
behaviour, tokens, peak memory, physical display latency, Windows/macOS PSS and
default-install variants (jcode memory, sandboxes) are not measured.
Continuation-only lifecycle movement passes check --tests / characterization19 /
navigation2 / view41 (00054e88), still preserving all six marked expectations.
It is not part of the first frozen checkpoint 3d5dc0fb.

Frozen checkpoint 79fb04a7 passes native Linux/macOS and standard branch CI
41301714398, replacing the failed 3d5dc0fb run. Handed to integration as partial
scope, not stage-2 completion. Continuation child-module movement passes check,
characterization19 and view43 (a5f25a6b); no six-case expectation changes. It is
not contained in the handed-off SHA.

Navigation event boundary before #131 rebase: strict Clippy --tests, unchanged
characterization19, view45 (including phase16 round-trip and legacy settlement
checks), scrolling6 and stream/refresh11 pass (237ec764, log
/tmp/issue118-event-gate2.log). Earlier strict attempt stopped solely on an unused
fixture seed method; it was removed, not suppressed. Watchdog policy passes with
no new guard/fingerprint change. Read reducer and projection publish every state
change via events, measured161 ->90 combined sites and fields20 ->15. Full local
suite not run; native branch CI and latest-main/#131 qualification still required.
All six suspect behaviours remain intentionally unchanged.

#118 event boundary, latest-main requalification: base275eb122 (#131 included),
check --tests, unchanged characterization19, view45, scrolling6 and stream/refresh
11 pass (88de4364). Only the two characterization conflicts were resolved,
retaining #131 heights33/13 and resize60x33 plus the new getter API. Bounded
boundary-planner extraction then passes strict Clippy --tests and the same19/
45/6/11 gates (224f4573; /tmp/issue118-boundary-plan.log). Conservative metrics
are161 ->91 overall (approved checkpoint155 ->91), fields20 ->15 (approved18
->15), scroll395 ->237 (approved307 ->237). Native branch CI still pending;
no local full-suite claim. No marked behaviour fix is included.

## Resource-usage guide publication (#116 stage 3)

Source: successful public workflow run
[41307629104](https://github.com/tya5/shellboy/actions/runs/41307629104), measured
SHA `5a2e8474a52928eaafd35d64c3eb29dfd6c34626`; documentation prerequisite
`issue-116/compare` at `4d6f128a604170ff2bc4ece19b02d8adba04ce86`.
`footprint` job 124851174890 produced artifact 13084027318 and `compare` job
124851174914 produced artifact 13084610570. Both contain `status=complete`;
the comparison is not a smoke run. The two jobs are separate runners even
though their CPU model matches. The published guide uses the fresh stage-1
observation in this workflow, not a mix of historical measurements.

Downloaded public JSON was cross-checked offline against every published row:
four stage-1 baseline/five-round rows, five round-5 comparison rows, and five
startup median/min/max rows (five observations each). Source SHA, executable
hash, KiB units, agent completion, N matrix and recorded Node 22.23.4/npm 10.9.9
were checked. The generic startup definition is not stage 1's completed-frame/
pasted-echo method. The guide preserves fake-model, process-shape, disabled
approvals/sandboxes, feature-scope and same-comparison-run limitations. Source
inspection corrected the README's blanket 3-second baseline claim: only the
four external-agent adapters have that delay; Shellboy reuses stage 1 unchanged.
No measurement code, installed agent, provider account or user data is changed.

Qualification: existing bundled-doc tests cover links, sections, UTF-8,
pagination, cursors and keyword search. A new real CLI regression retrieves and
searches `shellboy/resource-usage` with missing config and an uncreated data-dir,
checks provenance/caveats, and verifies that no files/owner are created. The
resource page is a fourteenth English logical guide under the existing reference
category, with its relative link registered. Adding it changes the existing docs
version/hash; a previously indexed docs corpus can require explicit reindexing,
never an automatic embedding call. Native focused checks and ordinary branch
CI qualify the commit; actual commands/results and exact-SHA CI URL are handed
off after completion, not inferred from the measurement run above. Windows is
reserved for integration-batch checks. This task does not repeat measurements
or establish real-provider, physical-terminal, IME or cross-run performance.

Native macOS qualification: `cargo check --locked --all-targets` passed;
`cargo test --locked --lib docs::` passed 8/8; `cargo test --locked --test
integration docs_cli::` passed 7/7 including the new page regression.
`docs_proxy::` was intentionally ignored (0 passed, 1 ignored): that opt-in test
would call an actual model API and is not evidence here. Python script tests
passed 118/118; `scripts/check-test-layout.py` passed 101 suites and watchdog
policy. Formatting and final post-fetch focused verification are repeated
before push. No new test suite or target is introduced.

Downloaded `result.json` byte digests (SHA-256, not archive hashes):
- Comparison: `4e9a9aab8460c834e10ad2a0a48819ec7bcb3f891c02c76f101c01a984fd99e7`.
- Footprint: `f537b7963ac3a686c1ee126de5e077f20ed0f8aa5c2d0a886e11591147f44f05`.

Before first push, main advanced to `3faff8988d352ebf5e1071154be28b26cbdf182f`
with stage 2 integrated. Only the two owned guide commits were rebased onto it
(`--onto origin/main 4d6f128a`), without conflicts; no stage-2 commits were replayed.
The three comparison runner/installer/fake-model files and all script tests are
byte-identical to `4d6f128a`. Post-rebase Python 118/118 and layout 101 suites /
watchdog pass. This supersedes the 100-suite count on the original staging base;
only the focused native checks and CI on the final rebased source qualify the
handoff. The reproduction example explicitly requires Linux x86_64 and Bash.

The first guide-branch CI, run 41312172387 at `41483fda`, failed on both Linux
and macOS in `all_guide_navigation_captions_match_actual_display_labels`: its
full-catalogue count still expected 13, while the adopted guide count is now 14.
Integration harnesses (including the new page test) passed. This was a missing
fixture update in this change, not a timing flake. The exact count is updated
to 14 and explicitly requires `shellboy/resource-usage` in the scanned set;
the full caption scan, wrong-caption negative control and coverage gate remain
unchanged. The focused caption test is added to local qualification before the
next push; a new exact-SHA CI is required. No UI product behavior changes.
### #118 behaviour boundary: tail no-op

macOS synthetic TestBackend: `cargo test --locked scroll_characterization_tests
-- --test-threads=2` passed (19 characterizations); fmt passed. Same metrics
helper: combined91, scroll237, fields15. Native branch CI follows the six-item
boundary. No real provider/terminal/clipboard/user-data validation.

### #118 reverse input

The two-gap regression retains +150 rows behind the existing read owner, then
compares the settled screen with a fully cached reference. Combined91 /
scroll237 / fields15 (same helper); read helper is four lines shorter. Focused
Rust tests are queued behind the shared build slot; not yet claimed passed.

### #118 failure/rejection replay

Read failure and admission rejection now discard their deferred displacement;
the explicit retry assertion requires exactly the original single-input delta,
not twice that amount. Reducer test expectation changes to zero. Same helper:
combined91 / scroll237 / fields15. Focused Rust validation pending shared slot.

### #118 Tab review: retain intentional pause

Doubtful marker removed: focus is explicit history navigation, unlike a no-op
wheel. Regression now checks selected-item identity, source anchor and rows stay
fixed across streamed growth, with unseen set. No production code added.
Same helper: combined91 / scroll237 / fields15. Rust validation pending slot.

### #118 projection-cache review: retain derived publication

`viewport_row` is renamed `project_viewport` throughout callers and fixtures to
make mutation explicit. The regression now checks width/height publication on
resize while authoritative navigation stays equal; the existing repeated-frame
check remains. Same helper: combined91 / scroll237 / fields15. No production
lines added and no watchdog allowance/deadline changes. Final Rust checks pending.

### #118 true-end clamp review: retain projection-only full pages

Doubtful marker removed. Regression now requires the source anchor and request
revision to survive clamping, appended growth to remain paused at that source,
and partial body windows not to clamp as EOF. No production code added.
Same helper: combined91 / scroll237 / fields15. Final focused checks/CI pending.

Focused-check corrections: the stronger Tab growth test initially rejected new
text filling a previously blank last row; it now requires every existing content
row to stay fixed, while allowing blank rows to fill. All19 characterizations
then passed, including EOF append/partial-window coverage. The next view check
found two older failure/rejection tests expecting retained movement; those are
updated to zero pending and no automatic retry, matching the adopted contract.
No deadline or watchdog assertion changed. Final rerun follows.

### #118 six-case boundary: final local evidence

This supersedes the per-case pending local checks above. macOS, synthetic
TestBackend/local fixtures, shared rust-slot: fmt; `cargo check --locked --tests`;
`cargo test --locked --lib scroll_characterization_tests` (19);
`cargo test --locked --lib ui::view::` (45); integration `scrolling::` (6) and
`ui_scroll_` (11); `cargo clippy --locked --tests -- -D warnings` all pass.
Focused tests use `--test-threads=2`. Metrics helper tests7 and watchdog policy
checker pass. No watchdog allowance, guard, deadline or timing threshold changed.

| Disposition | Combined sites | scroll() lines | Stored fields |
| --- | ---: | ---: | ---: |
| Approved structural boundary cd958b4d | 91 | 237 | 15 |
| Tail no-op fix | 91 | 237 | 15 |
| Reverse-input fix | 91 | 237 | 15 |
| Failure/rejection replay fix | 91 | 237 | 15 |
| Tab pause specified | 91 | 237 | 15 |
| Derived frame publication specified | 91 | 237 | 15 |
| True-EOF clamp specified | 91 | 237 | 15 |

Direct writes32 + transition/entry calls59 remain91. UiState scroll wrapper stays
7 lines. Navigation/read production source is shorter (no relocated writes or new
stored state); regression test additions do not inflate production orchestration.
The branch handoff carries the exact candidate SHA and successful native CI URL;
Linux/macOS full standard checks are delegated to CI. Windows belongs to the
integrator's all-OS batch. No local full-suite, real terminal/clipboard, paid
provider or user-data validation is claimed.

Native CI run41315488946 (197de69c) failed on both Linux and macOS in the same
older metadata-eviction regression: it supplied another PageDown after the reply
and indexed an empty action list, although the retained reverse input had already
issued the expected next-ordinal read on reply. The test now requires exactly one
LoadHistoryWindow(ordinal7, from_end=false) in deferred reply actions, without a
second key. Focused macOS execution of that exact integration test passes. This is
a test-contract correction for the reverse-input fix, not a production/budget or
guard change. Combined91 / scroll237 / fields15 stay unchanged; new-SHA CI follows.

## #138 saved-context status diagnostic boundary

Ubuntu run41316050841 attempt1 timed out in the #141 long-thread status test.
Its previous failure showed a completed saved attempt but neither the terminal
frame nor CurrentView context-usage snapshot. Before changing readiness, the
fixture now retains the last drawn synthetic frame and the last eight paired
snapshot identities/usage scalars and includes both in its watchdog failure.
No user data, raw conversation logs, provider request or watchdog budget change.
This was committed before the state-driven correction described below.

The diagnostics-only original test passed locally once (macOS); that is not a
reproduction or proof of the Ubuntu cause. Source tracing identifies a concrete
startup race: SelectThread publishes separate Thread/History/progress; the saved
context is only attached to CurrentView. Selection starts with progress_running,
but completed activity turns it off. A periodic tick admitted before that result
can issue CurrentView; a later tick correctly issues no idle read. Fixture rows
were committed before subscription, so no Changed event guaranteed that snapshot.

The correction holds initial paired views until completed activity is observed,
asserts the footer is still unknown, releases them, commits a real title change
through the separate CLI/owner, and waits for that title's actual CurrentView
input159534/cache103424 plus rendered input/cache. A pure readiness regression
rejects absent, old-title and unknown snapshots and a missing footer. It also
finishes/drains the real bridge. Local focused readiness and owner tests plus
strict Clippy passed before the additional unknown-before-release assertion;
final local rerun and same-SHA CI evidence are reported separately at handoff.
The later #118 batch failure41317992047 was reproduced in a separate task-owned
worktree, not dismissed as unrelated; the fix branch includes that exact batch.

Batch comparison: the original predicate with diagnostics only on a6fb0eba
reproduced locally (exit101, /tmp/issue138-batch-diagnostic.log). The last frame
showed completed / input unknown although the delivered CurrentView contained
input159534/cache103424, read_revision1, selection_revision1, generation1.
Thus "no snapshot delivered" alone does not explain this case. An older admitted
snapshot can be correctly rejected behind a newer initial History watermark;
a completed selection then has no timer-driven convergence obligation. Extra
fence diagnostics are collected to distinguish rejection from absent delivery.
The new state-driven fixture on that exact failed batch passed all17 frontend
reactivity tests and strict Clippy locally. A deterministic unit regression now
orders initial History watermark2 -> usage snapshot1 -> repaint -> snapshot3,
checking unknown until the new observation and preserving the stale-read guard.

Counterfactual confirmed on pre-#118 base acb476bc with diagnostics only:
/tmp/issue138-baseline-fence.log attempt1 passed (snapshot1 arrived at UI read0),
attempt2 timed out (snapshot1 arrived at UI read2; selected generation1 and
selection1 matched). Its screen remained completed / input unknown. This pins
the read-fence ordering, demonstrates the same failure without the #118 behavior
commits, and does not equate one earlier pass with no regression. The #118 batch
was independently reproduced and the correction is tested on that batch. No
navigation/read guard, production query, poll rate or watchdog was relaxed.

Local final owner/frontend regression:17 passed; deterministic stale-initial
context regression:1 passed. The first strict lint run found clone_on_copy in
the new synthetic fixture; the fixture now assigns Copy usage directly and
strict lint/fmt are rerun before push. CI receipts and the exact candidate SHA
are supplied in the handoff rather than changing the validated SHA afterward.

## 2026-11-01 - #142 Part 1: Cache Diagnosis, Not Sticky Routing

Adopted contract: [cache diagnostics](../design/cache-diagnostics.md). Scope is
fake replies over loopback HTTP only, in disposable temporary data directories.
No installed binary or user data is changed; no provider/cache-effectiveness,
LiteLLM or sticky-routing result is claimed.

| Surface | Local evidence | Result / Limit |
| --- | --- | --- |
| Default-off / strict config | `config::cache_diagnostics_are_strict_opt_in_responses_only_and_reserve_dynamic_options`; original #137 fixture asserts options absent | false default, typed bool, Responses/master-opt-out and owned-body-field validation pass |
| Comparison and adoption | `cache_diagnostics::{json,sse}_cache_diagnostics_follow_adoption_and_are_inspectable` | Both JSON/SSE pass first request, tool loop, cross-Turn, missing adopted ID, nonadopted incomplete response, Thread/fork isolation and owner restart |
| Reported observations | `model::cache_diagnostics::tests` | Unknown bounded type/reason strings preserved, zero distinguished from missing, negative/fractional/oversized values discarded, no inferred cache hit; encoded object <=2048 bytes |
| Terminal CAS | `control::state::cache_diagnostic_tests` | Completion/failure/incomplete use guarded metadata updates; disabled or stale attempts cannot fill/overwrite the saved observation |
| Usage inspection | `usage_totals::tests::attempt_diagnostics_read_is_bounded_exact_read_only_and_not_an_aggregate` | PK/scalar reader does not copy unrelated large manifest bodies; unavailable diagnostics are null; read-only and missing-target cases pass |
| Existing standalone F8 path | `frontend::inspection_state::cache_attempt_reader_tests` | Same query-only reader; source-Thread notifications, not periodic timers or viewer-Thread changes, refresh the result |
| Request reconstruction | Existing #137 fixture plus JSON/SSE diagnostic fixtures and `request_inspect::cache_witness_tests` | Admitted wire digest preserved even after newer responses; changed/missing/malformed witness is unknown rather than guessed |
| Public selector | CLI `usage_attempt_selector_is_typed_and_exclusive`; wire `attempt_usage_wire_validation_rejects_aggregate_options_and_blank_ids` | CLI and typed operation/wire metadata reject aggregate-option combinations; current selector remains part of usage.get, not a new operation |
| Native migration | `storage::schema_twenty_backfills_only_adopted_attempts_and_clears_deleted_identity` plus existing storage suites | Completed-only backfill, missing-ID clearing, FK deletion-index EXPLAIN, reopen without fallback and FK integrity pass; fresh/upgrade equivalence retained |
| Supporting scripts | `python3 -m unittest discover -s scripts/tests` | 122 pass, including synthetic public schema17-to20 preservation; current-only error catalogue now requires schema20 |

All-target check/Clippy, 40 focused cache-related library cases (one pre-existing
ignored), 50 operation/form cases, JSON/SSE suites and the named config/wire/#137
cases pass locally. Prior focused storage (25 integration, 4 library), state
(11), scalar-reader and CLI cases pass. Test layout and `git diff --check` pass.
Initial implementation check failures (fixture/CLI compile mismatch, enum size
lint, schema-pinned Python guard) were corrected; they are not CI or provider
results. Full standard check is reserved for branch CI after push approval.

Not yet confirmed here: post-rebase rerun, exact-SHA Linux/macOS branch CI,
independent review, Windows/3-OS integration batch, main inclusion, native public
binary/PTY schema17-to20 upgrade or any physical terminal/provider behavior.
Sticky headers are deferred and receive no implementation or verification claim.

### #142 Rebase And Verification Delta

Rebase base: `acb476bc8d51745f9d17f2b01877137da88c6e8b`. Main's schema19 belongs
to #141; this feature uses schema20. Startup bootstrap, ordered migrations,
release-upgrade helper/default, current-only catalogue guard and historical
fixtures are updated together, preserving both sides. On the rebased tree:
Python helpers 122 pass; all-target check; cache library 40 pass/1 existing
ignored; bounded attempt reader 1; JSON/SSE integration 2; storage integration
25 + library 4; CLI selector 1 all pass. Shared record delta against origin/main
is additions-only. Prior all-target warning-clean Clippy and 50 operation/form
cases remain pre-rebase evidence, not an unrun new CI result.

Explicit task-branch push approval has been requested and is not recorded yet.
No push or branch CI has occurred; integrator handoff is gated on that CI.

### #142 Approved Branch Dispatch

Task-branch push/CI approval is received. Pre-push execution
`e95dc948-4c6d-4400-b9a9-4453dbb7e80b` exits 0 after fresh fetch/rebase,
all-target check, cache library 40 pass/1 existing ignored and JSON/SSE suites
2 pass on source-equivalent `abb91c5b`. The next action is default task-branch
Linux/macOS full standard CI; Windows, review and main inclusion remain separate.
The resulting exact-SHA CI URL/conclusion will accompany the formal handoff;
this pending-dispatch record is not CI success evidence.

The CI-wait self-check also adds the exclusive attempt selector to the public
operation dictionary (the detailed guide section already describes it). The
final handoff must reference the subsequent exact-head CI, not a run started
before this documentation correction.

### #142 Branch-CI Failure And Fixture Repair

- Run 41321728888 (`5379d828`) and run 41321966358 (`6f1b27ba`) fail on both
  OSes at Tests. Do not treat either as successful CI. Layout, format and
  warning-clean Clippy pass in both OS jobs of the latter run.
- Rooted failures: seven old-version fixture preparations forgot schema20's
  column/index; the F8 foreign-run fixture traversed one field too few after
  adding the attempt selector. Repair fixture setup/navigation, not production
  migration idempotence, usage contracts, timeout limits or skip/ignore policy.
- Focused repair log: owner migration cancellation1, F8 foreign-run1,
  storage-hot-query5, index reset1, pre-marker recovery1, readonly-history1 pass.
  The combined command then exits101 on the unchanged #141 status-bar watchdog.
- The same status-bar test passes a separate temporary screen-observed run
  (`2fd5adf1-a3be-423e-bb84-5180c140f27f`, exit0); that instrumentation is removed.
  Its timing sensitivity is unresolved, not proven pre-existing and not hidden
  as a fixture-repair success. Final uninstrumented tests/CI must be separate
  evidence; the failure history belongs in the handoff even if those pass.

### #142 Review Revision Admission (Schema19)

- Supersedes prior schema20/pointer claims: reviewer rejects `6b687296`; shared
  #141 context selection over 33 recent Turns is the replacement. Missing
  in-window adoption omits comparison/options. Uses the context display's
  current connection/model scope; no older-history scan. Record D-142 revision.
- Rebased onto main `6a3291a`. Bootstrap, migrations, adoption implementation,
  old-schema fixtures and release-upgrade/error-catalogue support are restored
  byte-for-byte to main; no schema change, backfill or redundant adoption write.
- Initial source check/cache40+ignored1/context10/JSON-SSE2 pass before adding
  the two dedicated Native window/cost tests. The final expanded source checks
  and new exact-SHA CI remain pending here; do not cite the rejected head's
  successful run as evidence for this revision.
- New test contract: 33rd Turn available / 34th excluded; no request options
  for absent/invalid IDs; no older-ID fallback; excluded noncompleted states;
  exact shared scope; query-only/no mutations; existing three-key completed
  index seek and VM work insensitive to 5000 older Turns and attempt depth.
- No Windows, integration batch, provider efficacy/API, installed binary/user
  data, physical terminal or native published-release upgrade claim. Earlier
  unchanged status-bar watchdog failure history is retained, not erased or
  claimed fixed by this lookup revision; latest main includes #138 follow-up.

Review-revision local evidence now observed (macOS, disposable fixtures, every
Cargo invocation serialized): execution438be45f exits0 with check/cache42+one
existing ignored/context10/JSON-SSE2/storage24/hot-query5; execution0a28b58e
exits0 after final disabled-inspection gate with fmt/all-target check/cache43+
one existing ignored/JSON-SSE2/original #137 inspection1. Both new window/cost
cases pass, including the three-key plan and growth-independent VM bound.
Python121 pass. The next-inspection gate's missing-index negative/positive
control passes; default-off inspection avoids the added selection just like
the driver. No new skip, ignore, timeout or dependency changes. New exact-head
full CI and independent review/integration are still pending at this record.
## UI language and terminal width foundation (#139, 2026-11-01)

On macOS arm64, Darwin 25.3.0, Rust 1.99.1, using a shared `rust-slot`, two
Cargo jobs/two test threads and an isolated synthetic data directory, the UI run
passed 540 tests (3 ignored), presentation library 65, integration presentation
48, integration UI 86 (1 ignored), model picker 11, and real-TUI PTY 2. The
foreign-CLI recovery/stop case passed separately after correcting its changed
visible marker. This observation predates the last emoji-modifier/keycap cases;
it is not final-HEAD or CI evidence. The layout watchdog and 115 Python tests
passed separately. Final commit and CI evidence belong in the handoff.

The synthetic PTY exercises two measured widths, disagreement, malformed and
missing replies, keyboard/modified-F3/bracketed-paste preservation and worker
width propagation. Synthetic TestBackend fixtures exercise the migrated
confirmation in English/Japanese at 80/120 columns under width one, two and
unknown, including border integrity. Markdown tables check generated ASCII borders
without replacing the same character in model text. Configuration checks cover
both languages, unsupported values and separate locale environments.

These are synthetic fixtures, not real user data or a guarantee for all fonts,
terminals or multiplexers. Windows uses the documented unknown-width fallback;
its native DSR is not claimed. Stage A translates only the confirmation and width
diagnostic; the remaining screens are stage B. CLI/API/saved content and raw
user/model text remain outside the translation boundary.

### #139 review revision

The original vendor-based implementation described above was superseded by the
review revision. It removes both crate patches and measures through upstream
`cursor::position()` in a bounded helper process before the UI loop. PTY tests
cover width one, width two, disagreement and timeout. Shellboy layout follows
the observation; Ratatui remains upstream and a measured mismatch is exposed in
TUI status and diagnostics. Windows behavior depends on the public backend; an
unsuccessful probe is unknown. Exact candidate CI evidence is in the handoff.

## #138 Windows initial selected/browser committed baseline

Windows run41342038037 attempt1, job124953965722 failed the delayed-selected-view
fixture at frontend_reactivity.rs:342 (observation watchdog, bridge unfinished,
no delivered CurrentView); the retry passed. The initial tick was not guaranteed
before idle activity disabled selected polling, whereas browser excerpt delivery
was independent. Both baseline waits now use a real CLI title commit/Changed,
matching owner snapshot identity and adopted consumer titles, not elapsed time
or a speculative startup read. The delayed case still asserts no selected view
adoption before release and adoption afterward. The measured 16 changes keep
all original count/shared-sequence/no-reload assertions. Production, watchdog
budgets and stale-read rejection are unchanged. See the failure and qualification
record in [frontend stability](frontend-stability.md#windows-committed-baseline-follow-up-138).
Local results and the required three consecutive Windows successes at one exact
SHA are reported separately at handoff, not inferred from earlier CI passes.
## #152 task 1: non-UI English wording

Scope: Core title fallbacks, startup data-directory/IPC errors and hints, and
model-facing summary headings; no UI source changes or data migration.
`create_thread` omits the title column (empty schema default). The Core callers
of `thread_display_title` derive read-time details/list values; the frontend
program-status caller also only reads the value. `set_thread` writes only
explicit title input. A nonblank stored title returns unchanged,
including the old Japanese fallback text if explicitly persisted elsewhere.

Source inspection with recursive grep found no summary-heading parser. The
remaining Japanese summary headings in runtime/attachment fixtures are model
output data, intentionally retained. New summary instructions request Goal,
Constraints, Current state, Open issues and next steps, and Key references.
The loopback summary proxy checks the outgoing prompt; an English-heading
fixture checks summary adoption, and the existing fixture checks caching.
Separate regressions cover saved Japanese summary replay without a payload
rewrite and Japanese stored titles. Unicode stress fixtures (including
`"あ".repeat(...)`) are unchanged.

Local native macOS focused checks and branch Linux/macOS CI are pending at this
entry's creation; the task handoff records exact commands, results and run ID.
No paid model, user data, installed binary, Windows-specific behavior, or full
bilingual UI acceptance is claimed by these synthetic tests.
## #152 Stage C Initial Language Inventory

On current mainb12a8291, the read-only scanner enumerates Japanese-containing Rust
string literals and conservatively classifies proven Japanese local!/language
arms and test-only scopes, leaving other candidates for explicit review. Thirteen
synthetic Python tests pass (134 total Python tests; raw/multiline/escaped strings,
comments, lifetimes,
bounded branches, external test modules, stable/stale IDs and no-write failures).
The [initial per-file table](language-audit-stage-c.md) is an inventory, not a
zero-mixing result. W6 Core/startup/model-instruction changes landed with their
own three-OS CI41359768326; combined final zero-(c), En/Ja 0/1/2/many rendering
and Stage C three-OS CI remain unverified. B-5/B-6 owner source files
have not been edited by this preparation. The approved independent protected
canonical-token category requires individual saved/comparison/classifier and
UI-projection references, not blanket exemptions. Its current count is zero;
remaining conservative (c)=1888 is not a confirmed-defect count or completion.
W6's four files and W8's live_work separator area remain unedited here. No
user-selected mark, branch or separator was changed by this audit.

### Temporary IPC Diagnostic Copy, Batch 2 (#152, Next Release Only)

The pure namespace runtime-error test checks English message/hint, unchanged
`IoFailed`, and exact `component`/Japanese-Unicode `reason` details. It performs
no filesystem or OS clipboard operations. Namespace selection, ownership, path
bounds and lease logic are untouched; the existing namespace tests remain the
platform-specific guard checks. Local macOS and branch Linux/macOS CI results
are reported separately; no Windows-local or physical-terminal claim is made.
This product batch is not part of 0.6.0.
### #152 Post-0.6.0 Child-State Projection Candidate

The follow-up [file-by-file review](language-audit-stage-c.md#post-060-follow-up-review)
records eight diagnostic literals in two independent CI-qualified branches and
one further child-state projection gap. With W8 coordination, the latter changes
only `src/ui/live_work.rs`: identify child rows by their typed target, project
known `ActivityPhase::column_label()` values through existing En/Ja phase text,
and leave `row.state`, classifiers, saved data and all glyph selection unchanged.
Unknown source state text bypasses decoration; shell/wait states retain their
previous projection, even if source bytes look like a canonical child label.

New synthetic tests cover all 17 phase variants in default En / explicit Ja,
byte-preserving unknown and non-child states, legacy child machine codes, and
1/2/10-child registered rendering at 80/120 columns under 1/2/unknown glyph widths.
The existing registered empty/folded tests cover the zero-child case. Local and
exact-tip branch CI results are reported separately; no physical-terminal,
OS-clipboard, live-provider or combined Stage C completion is implied.
### Production Copy Diagnostic Review, Batch 1 (#152, Next Release Only)

The confirmed-leak table is in
[Stage C audit](language-audit-stage-c.md#product-copy-review-batch-1-next-release-not-060).
The six literals in `src/frontend/copying.rs` are generated worker errors, not
saved comparison tokens or source/provider text. No B5/B6/W8 source is changed.
Review returned the English-only tip6335def7: TUI action guidance must honor Ja.
The corrected private error boundary uses the loaded UI language, tests all six
exact pre-batch Japanese messages plus English (ASCII parentheses), unchanged
ErrorCodes/hints/details and a verbatim Japanese/Unicode source reason. An async
temp-DB fixture tests real worker entries with default En and explicit Ja,
bounded source/code retrieval and hash-change errors, plus Unicode copy bytes.
No CLI/wire dispatcher calls this worker; its public Rust copy_source helper is
used by injected tests. The language/caller boundary is documented in the UI
language design before the correction; underlying API errors are not translated.
Local macOS fmt/check and4 copy tests plus1 injected original-body integration
passed. Exact corrected-tip CI is reported separately; old-tip CI does not
qualify this correction. No physical terminal, OS clipboard or live-provider
acceptance is inferred. This product change is not for0.6.0.

## #158 attachment MIME investigation (in progress)

On macOS, isolated source-built binaries at v0.5.0 `02fda155` and v0.6.0
`358ed63b` used separate temporary data directories and a loopback Responses
mock. An external UTF-8 `.log` attachment was sent as octet-stream in the
first and a later Turn on both versions; the mock deliberately accepted the
first and rejected the second. Moving the synthetic file before retry sent an
unavailable notice and completed the same Turn in both versions. A separate
v0.6.0 run explicitly removed the attachment before retry and completed while
keeping the synthetic file. No real provider or user file was accessed.

On macOS, `cargo fmt`, `cargo check --tests`, the focused MIME unit test,
focused `issue_158_` loopback integration tests, all 11 attachment provenance
tests and all 25 attachment service tests passed after the approved change.
They cover UTF-8 files with five unknown/no extensions, unknown binary replaced
with an unavailable notice, conversion and later replay, and both removal and
moving of a rejected protected attachment before retry. Native Linux/Windows and
actual provider compatibility remain untested locally; branch CI is pending.
On macOS, the latest revision also passed focused tests for colored UTF-8
logs, unknown image-kind binary, localized warning rendering and bounded lookup,
and an octet-rejecting mock. Four `issue_158_` loopback tests passed. These are
synthetic tests, not verification against a real provider.
## Content-filter recovery facts (#159, 2026-11-02)

Local native macOS, temporary databases and loopback HTTP mocks only. Before the
implementation, `content_filter_terminal_preserves_facts_without_automatic_retry`
passes with retry budget 8: terminal incomplete JSON and typed SSE preserve the
original response and enter recovery after one attempt, without another POST or
an `automatic_retry` record. The implementation does not change retry policy.

Fresh source-mtime validation through the shared Rust slot, locked dependencies,
CARGO_BUILD_JOBS=2 and RUST_TEST_THREADS=2: cargo check --locked --tests and strict
all-target Clippy (-D warnings) pass; ten focused unit tests and two integration
tests pass. Coverage includes bounded nested verdicts, unknown enum strings,
missing versus returned null after JSON roundtrip, 1,000 overlong synthetic
categories, explicitly filtered category display priority, raw hint/pointer/copy
preservation, both languages, and actual TestBackend screens at 80/120 columns.
The integrated loopback fixture exercises JSON/SSE, present/missing verdicts,
Turn/Run readback and the saved activity projection into the real UI.
Layout/watchdog policy check passes: 102 suites registered once, no new guard.

The fresh-run progression caught a test API-name compile error, an incorrect
assumption about existing safe-detail JSON-string expansion, and Japanese
wide-cell reconstruction in a new screen assertion. Corrections retain raw
wire/hint data, keep generated advice separate from real JSON pointers, and do
not weaken existing watchdogs, guards or assertions. No provider API, OS clipboard,
user data, installation or release operation was used. Fresh native checks also
pass after rebasing onto main 3fe829a9 (#158), including its existing attachment
warning regression. A self-review regression keeps JSON-looking provider string
values opaque before generic safe-detail expansion. Python checks pass (134).
Exact candidate branch CI remains pending; evidence is reported separately.
Windows, physical terminal/IME and real Azure/provider behavior remain unverified.

### #159 restack after #160 main landing (2026-11-02)

Base b0265deb615ce157e0c9acfa57224be307aa0786 is the confirmed #160 main,
with exact three-OS CI41388835583 success. The four #159 feature patches reapply
without conflict and range-diff marks every patch equal. Existing main acceptance,
status and decision records remain intact; record-delta against b0265deb reports
zero removed lines. This restack adds evidence instead of replacing either side's
prior records. #160's attachment selection, both test files and recovery guide
are byte-identical to the landed base.

Fresh native macOS validation, shared rust-slot, locked dependencies, build/test
threads2 and refreshed source mtimes: fmt --check, check --tests and all-target
Clippy -D warnings succeed; all ten filter unit tests and both filter integration
tests pass. The landed #160 regression
`issue_160_auto_compaction_detached_attachment_and_retry` passes (one test), as
 does `detached_excluded_tombstones_do_not_hide_active_or_live_source_errors`
(one test). These are actual mock compaction/send/retry and active/live-source
protection checks in the combined tree. An initial `excluded_attachment` filter
matched zero tests and is not counted as coverage; the two explicit names were
then run and each reported one pass. Layout102 and watchdog policy pass.

No feature code, retry policy, attachment rule, config, glyph or existing assertion
changed during restack. New exact task CI is pending; its SHA and outcome are
reported in the formal handoff. Windows for this new candidate, physical terminal,
IME, real provider and OS clipboard remain unverified. No real user data, provider
API, installation, release or main push is involved.

## Resource Benchmark Stage 4 (#116)

Scope: synthetic Linux comparison instrumentation and documentation. Measured
source `8d3201e398c0fcb21d53eb6fc8e54424da6b7c04` in workflow run 41381063988:
attempt 1 compare failed because Codex N=20 process trees changed during every
PSS snapshot; attempt 2 compare succeeded and produced artifact 13113493939.
All five agents completed N=1, 5, 10 and 20 with zero unattributed requests. The
artifact's per-request byte lengths sum exactly to the per-conversation totals;
first/last match each conversation's recorded receipt order. Temporary storage
is sampled after round five, including HOME and agent data roots, without following
symlinks; missing/unreadable roots fail rather than yielding zero. Shellboy DB and
WAL are included; workspace and externally installed executable are excluded.

Portable tests cover UTF-8 HTTP lengths, session ID and workspace-path association,
ambiguous/missing attribution, missing roots, symlink and hard-link behavior,
thread-level Shellboy traffic, and table rendering of unknowns. The existing
startup probe now recognizes the same ready indicator in either language; its
sampling method is unchanged. Local macOS `cargo check --locked --tests` and the
focused Python tests passed before the measurement. The measurement is one
fake-model run, not a repeatability study, peak usage or real-provider token-cost
claim. jcode was run only in Linux CI; no real model or paid provider was used.
### #152 Batch4 Watch Discovery Notice Language

The2generated scope-unavailable / bounded-search continuation notices follow
the loaded UI language. Explicit Ja retains both original sentences; default
En is English and preserves the PageDown key. No Core/wire error, stored title,
source byte, seen-hash/cursor/watermark/sort key, limit or read sequence changes.
Production changes are confined to frontend/watch_page.rs, outside the current
#149/#150 change sets. Draft-save work overlapping #150 is explicitly deferred.

New focused tests cover actual temp-config/DB read entry for default En and
explicit Ja,0/1/2/10source rows, Unicode saved-title preservation, a129row
witness-cap notice and an En-created cursor consumed under Ja. Exact source
pages/cursors match across locales. Local checks and exact-tip CI results are
reported separately, not inferred as physical-terminal, Windows-local,
OS-clipboard, live-provider or complete Stage C acceptance.
## v0.6.1 Release Preparation

At preparation base `3fe829a965d7511069f93ab28c0cda09e5265689`, the current
schema and migration sources match tag `v0.6.0`: conversation schema 19 and
standalone RAG schema 3. The upgrade-check parser and synthetic fixture accept
0.6.0/schema 19; focused Python tests cover argument defaults. This is a source
comparison, not an executed upgrade test. Recheck the final cutoff and run the
disposable synthetic upgrade test on
the candidate; no candidate, tag, publication or installed-binary change is
claimed by this preparation.

The subsequently selected cutoff `49d68c63896cbd660740793c07eec88927388cf4`
has no differences from `v0.6.0` in the current schema, migration and RAG
schema sources. Candidate upgrade verification remains outstanding.

The revised v0.6.1 cutoff `2b366e32ce70ceb76984a0e53cab2f26451107d5`
includes #116 Stage 4 and #152 batch 4. Schema, migration and RAG schema sources
remain unchanged from `v0.6.0`; candidate upgrade verification is still pending.

## #150 review acceptance / レビュー受け入れ (2026-11-02)

### English

Review baseline: ed93ee18, following landed #149/#158. Review fixes keep the
previously accepted glyph handling, untranslated data, behavior and settings.
Copy notices now select complete Japanese/English sentences for all seven scope
forms, OS-completed versus terminal-request outcomes, and counts 0/1/2/1,000,000;
code-block numbering still saturates. The Japanese visible text is unchanged.
English uses ASCII parentheses and `. Request sent.`, not Japanese punctuation.
Preview notices join complete English sentences as `. ` (without inserting a
Japanese stop), while the Japanese join is unchanged. Failed admission keeps the
raw error but uses ASCII parentheses in English.

The four diagnostics printed to stderr after TUI restoration are English-only:
`Terminal error: ...`, `Shutdown error: ...`, `Runtime adapter failed`, and the
existing full `Forced exit: ...` notice. No Japanese alternatives or locale lookup
remain for those diagnostics. Live startup/Closing screens keep the configured
locale and existing control, cancellation and cleanup ordering.

Both guides quote `Refresh failed; previous captured result` /
`再取得に失敗・以前の取得結果`. For a 12-character full-body OSC52 request, they quote
`OSC52: completion unconfirmed for copying the complete body (12 characters). Request sent.`
and `OSC52: 本文全体のコピー要求を端末へ送りました（12文字・完了未確認）` exactly.
Guide-quote regression checks compare those strings with the actual formatter.
Remaining Japanese state words in fields::state_label / management reports are
not fixed here; they are recorded for #152 in issuecomment-6569021575.

Native macOS verification uses shared rust-slot, locked dependencies, two build
jobs and two test threads, temporary data and mock clipboard only. Fresh check
and strict all-target Clippy pass. Focused results: diagnostics4, mock clipboard1,
startup5, management15, owner-session5 and integration UI86 (one preexisting
ignored). Layout/watchdog checks and Python134 pass. The initial Clippy warning
was a test-only import left in production scope, fixed by moving the import;
no lint/guard/assertion was suppressed. Exact-SHA CI is reported separately.
Windows, physical terminal/IME, real OS clipboard and
provider behavior remain unverified; no release/install/main-push operation.

### 日本語

ed93ee18 のレビュー差し戻しに対応しました。受け入れ済みの記号処理、翻訳しない
データ、挙動、設定は変更しません。コピー通知は7種類の範囲、OSコピー完了と端末への
要求送信、文字数0・1・2・1,000,000ごとに完成した文を選びます。コード番号の飽和処理と
日本語の表示文はそのままです。英語の括弧と句読点だけをASCIIにし、previewの英語は
完成した文を `. ` の形で連結します。日本語の連結と原文エラーは変更しません。

TUI復帰後のstderr診断4種類は英語固定です。日本語の候補や設定言語の参照は追加せず、
稼働中の起動・失敗・停止・Closing画面の言語と終了順序は保持します。両ガイドは実際の
「再取得に失敗・以前の取得結果」と `Refresh failed; previous captured result`、および
本文全体12文字を対象とするOSC52の完成文をそのまま引用し、formatterとの一致を試験します。
状態語とmanagement reportの日本語残存は今回変更せず、指定どおり#152へコメント済みです。

検証環境はnative macOS、共有rust-slot、locked依存、build/test各2並列、一時DBとmock
clipboardです。新しいcheckと全targetのstrict Clippyは成功しました。重点試験はdiagnostics4、
mock clipboard1、startup5、management15、owner-session5、integration UI86が成功し、
既存のignoredは1件です。layout/watchdogとPython134も成功しました。初回Clippyで検出された
試験専用importはtest moduleへ移動し、lint・guard・assertionは抑制していません。
確定SHAのCI結果は別に報告します。Windows・実端末/IME・OS clipboard・実providerは未検証で、
ユーザーデータ、インストール済みバイナリ、リリース、mainへのpushは操作していません。

### #150 restack after v0.6.1 prep main landing (2026-11-02)

The user approved the five review corrections at 027e455e. After release prep
45c34c75e266c5bfde3d28e07a303bdea93e137a landed with CI41396397531 success,
all fourteen #150 commits were rebased onto that main. The two management.rs
conflicts were resolved by retaining both language plumbing and #159's raw filter
projection before safe_detail_value, plus both sides' complete regression modules.
The other twelve patches are range-diff equal; the two changed patches reflect
existing main plumbing/context and the union of both test modules, not a new
feature or retry-policy choice. Existing #159 prepare_in/report_in routing stays
in place. The five reviewed corrections, exact Japanese fixtures, post-TUI
English-only stderr and raw/provider/copy boundaries remain unchanged.

Record-delta against both the landed main and original 027e455e reports zero
removed status, acceptance or decision lines. Existing release cutoff/history,
#159/#160 and #150 records are retained, with fresh evidence appended here.
Fresh native macOS shared-slot checks used locked dependencies, build/test
threads2 and refreshed Rust source mtimes: fmt --check, check --tests and
all-target Clippy -D warnings succeeded. Diagnostics4, raw/mock clipboard1,
startup5, management18, content-filter unit10 and mock integration2 passed with
nonzero observed counts. Layout102/watchdog passed. Python146 passed; intentional
failure-gate fixture diagnostics are expected within that successful suite.

No settings, dependencies, storage/schema/protocol, queue/cancellation ordering,
retry admission, normalization, byte limits, raw/provider values, glyphs or
existing assertion/guard were changed by restack. New exact task CI is pending;
its SHA and outcome will be reported in the formal handoff. New-candidate Windows,
physical terminal/IME, real providers/Azure and OS clipboard remain unverified.
No main push, release, installed-binary or user-data operation is performed here.

### #157 restack after #150 (2026-11-02)

Native macOS shared-slot `cargo check --tests` passed. Focused library tests
passed: text-width 4, startup 5, frontend diagnostics 2, command diagnostics 1,
observation notice 3 and management 17. Width-aware diagnostics preserve raw
arguments and localization; task CI on the restack and Windows integration CI
remain to be verified. No physical terminal or OS clipboard was tested here.
A focused #158 UTF-8 unknown-extension attachment integration test also passed
(1 test). A first run of the new diagnostics regression selected zero tests
because the shared target had another worktree's artifact; it is being rerun
after refreshing the crate source mtime under the slot.
The fresh-mtime rerun passed `cargo check --tests`, `cargo fmt --all -- --check`
and the new localized-diagnostics regression (1 test), all in one slot.

### #152 Audit Scope And Consistency Check

The scoped lexical audit is expected to reject same-function predicate changes,
stale IDs and malformed decisions while allowing sibling item edits and remaining
(c) records. The selected item includes recognized attached attributes, with a
whole-file fallback when no item is recognized. Scope is not semantic analysis;
external callers/macros/configuration, enclosing module attributes and duplicate
ordinal shifts require manual review. All 25 existing Message::render decisions
were re-reviewed on main7f5f8897 after #157 and remain (a), before migration.
CI runs consistency without `--check`; this does not establish language
completeness or final Stage C, physical terminal, live provider or clipboard
acceptance. Local tests and exact-tip CI results are reported separately.
### #152 Batch5 Deletion Cleanup Storage Warning

The generated storage-failure wrapper returned after confirmed deletion follows
the loaded UI language; explicit Ja is byte-identical to the old sentence.
Underlying ApiError display remains opaque and code/hint/details are unchanged.
The same SaveFailed predicate controls wrapping; non-storage errors pass through.
The existing DeletedWithWarning UI status already localizes its outer sentence.
Only frontend/thread_deletion.rs production changes; #150/#157 remain untouched.

Local fresh-library macOS fmt/check/focused Clippy and10deletion tests passed;
145Python tooling tests (13audit fixtures) passed. Regressions cover exact both-
language messages, verbatim Unicode source diagnostics, absent/present hints,
classification-independent source words, real cleanup failure after Core commit,
both configured UI locales/final status, admission closure and SaveFailed
shutdown, plus existing descendant/stale-autosave/bounded-cleanup cases.
Exact branch CI and later3OS integration are separate qualifications. No physical
terminal, provider/clipboard, full-screen localization or final Stage C completion
is inferred. After0.6.1 cutoff; no release tag/binary change is part of this batch.
### #152 Batch6 Draft Worker Stopped Notice

The generated stopped-worker notice delivered through DraftSaveFailed follows
startup UI language; explicit Ja is byte-identical. Only frontend/draft_saver.rs
changes in production. #150's rejection messages and their recovery guidance are
not changed. Snapshot/user text, cursor/anchor, coalescing, queue capacity,
reserved update timing/order, once-per-Thread warnings, persistence and shutdown
outcome remain unchanged. No root/composer/#157 or shared-presentation change.

Fresh first-pass macOS fmt/check/focused Clippy and5 draft_saver tests passed.
The extended regression adds default/explicit En and Ja config,0/1/2/10 drafts,
critical-outbox saturation and ordered release, unchanged source bytes, IDs,
revision/cursor/anchor and active UI text, no phantom DB save, and failed join.
Final extended-test result and exact-tip CI are separate evidence. Python tooling
ran146 tests including13 audit fixtures; no final Stage C, provider/clipboard or
physical-terminal acceptance is implied.
### #163 Unix IPC Namespace Failure And Fallback

Synthetic Unix fixtures exercise private base validation, counted and bounded
reasons, redaction, path length, permission denial and data-directory fallback.
The fallback test injects rejected mkdir calls for all three temporary kinds,
then uses the real listener and endpoint.json. Unix CI additionally reruns the
same synthetic denial case with a freshly built CLI process, with socket override
variables removed; this is not a real sandbox policy or physical terminal test.
Stale cleanup, owner/mode/symlink protections and existing cleanup behavior
remain required. Windows named-pipe behavior is outside the changed path.
Exact commands, platform and CI results are reported in the task handoff; no
live-provider or actual sandbox-exec observation is inferred.

### #169 Persisted Index Pause Footer (Rebased; Local Checks Complete)

On macOS, the pre-rebase tree on main 89dd221d passed `cargo check --tests`,
four persisted-pause tests (including real retry and an oversized marker), the
bilingual footer test, a draft update test, and an actual DB-to-selected-snapshot
test. The later 128 KiB bound adjustment, width-policy and PTY changes, plus the
rebase onto 72f163d5, require a fresh check. The first post-rebase
`cargo check --tests` failed on an
out-of-scope PTY binary variable introduced by the test change; the helper was
corrected. The subsequent fresh run was interrupted by signal 15 while waiting
for the shared Rust slot and did not execute.

On macOS 26.3.1 arm64 with Rust 1.99.1, the rebased 99d10a78 tree passed a
forced fresh `cargo check --tests`, four saved-pause tests, four focused
footer/draft/snapshot/help tests, and one integration PTY test. The PTY used a
binary copied from the same locked build and verified the badge in a draft and
selected conversation, then its disappearance after retry. The footer and help
checks cover Japanese and English at 80/120 columns with default, one-column,
and two-column ambiguous-width policies. A synthetic-schema SQLite 3.51.1
EXPLAIN used the app_meta primary-key index for the bounded point read. The
failed and interrupted attempts above were not counted as validation.

After switching to direct `pause::facts` reads, a second fresh build on the same
base passed `cargo check --tests`, all eight focused library tests, and the
isolated CLI integration PTY test (1). The runner checked nonzero test counts.
The superseded task CI 41488297242 failed Linux and macOS clippy on three
`let_unit_value` bindings in a test; those bindings were removed. After #165
landed on 4b9c665e, the author rebased and passed `cargo check --tests`, ten
focused library tests including a coexistence test, and one isolated CLI PTY on
macOS 26.3.1 arm64 / Rust 1.99.1. The initial coexistence test used empty phase
spans. The first stronger check using actual phase and context spans failed to
compile due to an unqualified `Style` type; that test-only error was corrected.
A static 80-column width check showed that placing the compaction fact first
could cut off the index-pause label, so the saved pause is now placed first using
the existing fit rule. A subsequent fresh macOS check passed
`cargo check --tests`, ten focused library tests, and one isolated CLI PTY.
The stronger coexistence test verified both labels and the fixed reason at
80/120 columns, in both languages, with default, one-column, and two-column
ambiguous-width policies, actual phase and context spans, and either fact
clearing independently.
Task CI 41494268360 passed macOS but failed the Ubuntu synthetic PTY after a
conversation switch: the expected pause badge was not observed. Code review
found that the initial selection activity read omitted the pause fact and could
overwrite a fresh badge. It now reads the activity and pause in one read-only
snapshot, and pause notifications invalidate only in-flight initial reads, not
ordinary progress epochs. If the stale initial read still belongs to the active
selection, a fresh refresh is queued. A writer-held initial-read regression,
selection-cancellation regression, and notification-burst / stale-initial-read
regression were added. On macOS 26.3.1 arm64 / Rust 1.99.1, a fresh
`cargo check --tests`, thirteen focused library tests, one headless integration
test, and one isolated CLI PTY test passed. The configured `auto_history=false`
/ no-pause-marker assertion also passed. Exact-tip task CI and the requested
3 OS integration CI remain required; the Ubuntu PTY failure is not yet claimed
as resolved on Linux. #173 landed on main at `c1d61d19` after 3 OS CI
41503286455 passed. The author rebased #169 onto that commit, preserving the
zero-work retry preview and pause badge assertions. Fresh macOS 26.3.1 arm64 /
Rust 1.99.1 checks passed: `cargo check --tests`, thirteen focused library tests,
one headless integration test, and one isolated CLI PTY test. Exact-tip task CI
remains required. Pre-#173 task CI 41505082629 passed on Ubuntu and macOS at
`8fbbfef0` but is superseded. Ubuntu job 125482298320 passed the
initial-selection regression and real synthetic PTY. The saved timing artifact
recorded 1,803 passing library tests and 1,048 passing integration tests, with no
failures. This is not post-#173 coverage.
The user confirmed that a genuine persisted marker remains visible with
`auto_history=false`, using the same wording as when enabled. The focused retry
regression checks both settings before and after clearing. The discarded result
of `pause::facts` did not determine the display reason; the projection instead
classifies the bounded saved value directly. Task CI 41510295351 passed Ubuntu
and macOS on `0fe2f793`; a fresh exact-tip run is required for this revision.
No physical terminal, live-provider, Windows-local, or post-integration behavior
has been verified.

### #174 Owned-work Status Deduplication (Validation Pending)

The user chose to move the existing clock text into the visible owned-work
heading, retain it while folded, and preserve the previous status-bar summary
only when the section height is zero. A TestBackend regression exercises
Japanese and English, visible and folded headings, short-screen fallback, and
resize transitions; a help regression checks both languages. The initial
pre-change characterization passed locally on macOS 26.3.1 arm64, confirming
that the short frame hides the section and the old heading omitted both clocks.
On macOS 26.3.1 arm64 / Rust 1.99.1, `cargo check --tests` and the focused
heading/fallback, bilingual help, and #169 index-pause/compaction coexistence
tests each passed (one test per invocation). Integration layout and language
audit also passed. Exact-tip task CI and 3-OS integration CI remain required.
No physical terminal or post-integration behavior is claimed.

### #152 Bounded Recovery Hint (Validation Pending)

Run and Turn inspection now select the generated oversized-reason hint using
UI language, while passing through non-limited source text unchanged. The
focused test compares Japanese and English hints, context and limit metadata,
and verifies the original saved reason remains unchanged. This is one narrow
Stage C slice, not final #152 acceptance. On macOS arm64 / Rust 1.99.1,
`cargo check --tests`, the focused regression and all ten lifecycle tests passed.
The language audit's 18 Python tests and test layout check passed. Exact-tip
3-OS CI is pending; physical-terminal and post-integration behavior are untested.

### #152 Index Observation Copy (Validation Pending)

Index prioritization selects generated labels, count confidence and coverage
hints in the current UI language. The targeted regression covers English and
Japanese counts 0/1/2/123, unknown and lower-bound states, raw provider reason,
opaque cursor, details and identical field keys. Existing stale-window and large
collection tests remain relevant. On macOS arm64 / Rust 1.99.1, `cargo check
--tests` and all nine `frontend::inspection_presentation::tests` passed; the
language audit's 18 Python tests and test layout check also passed. Exact-tip
3-OS CI is pending; terminal and integration behavior are untested. This is one
Stage C slice, not final #152 acceptance.
### #183 Saved Turn Context Line (Local Checks; CI Pending)
### #183 Saved Turn Context Line (3-OS CI Passed)

Baseline on origin/main `777c100d` (macOS 26.3.1 arm64, loopback proxy, no paid
API): the new `turn_requests_strictly_append_and_mid_turn_changes_are_appended`
failed at the first tool-loop step. Request 1 had 7 input items with the
`Shellboy context v1` line at index 6; request 2 had 9 items, `function_call` at
index 6 and the context line moved to the tail, so request 2 was not a
continuation of request 1.

On the branch the same test passes: each request of a Turn is a strict append
of the previous one through a tool loop, a mid-Turn cwd+effort change and a
mid-Turn model change (each appended as the `thread_settings` event plus a new
context line, and the request uses the new values), the next Turn, and an
automatic retry (identical input). The latest context line equals the line
built from the current Thread/Run/Turn/cwd/connection/model/effort/AGENTS
reference and occurs exactly once. `mid_turn_omission_reemits_the_current_context_once`
covers a queued mid-Turn `compact --maximal`: the next request carries the
omission marker and the current context exactly once at the tail, and the
following request is a strict append again. Exactly-once assertions were added
to the automatic overflow spill and summary retries and to proactive spill and
summary requests. `thread request` attempt comparisons now show full-prefix
equality. A UI unit test checks that saved context lines render no rows.

Local: `cargo fmt`, `cargo clippy --all-targets -D warnings`, and the
integration runtime_features/request_inspect/runtime_hierarchy/anthropic_messages/
model_http/replay_cache/performance_lifecycle (suite removed in #442) subsets and lib control/ui
presentation/compaction subsets passed except three timing-sensitive shell
tests. Rerun alone, `successful_incomplete_output_is_saved_and_cancels_unexecuted_calls`
and `completed_shell_cannot_be_backgrounded_while_excerpt_is_loading` passed twice
(load-sensitive under the shared build host). `headless_stop_boundaries_preserve_saved_tool_effects_and_recovery_counts`
fails the same way on unmodified main `777c100d` in this local environment (the
spawned `serve` printed no ready line), so it is not attributed to this change.
3-OS CI run 41545744676 on `d71c1e76` passed (macOS, Ubuntu, Windows check jobs,
including Format, Clippy and Tests). Not verified: physical terminal.

Paid re-measurement (user-approved, 2026-11-03 00:13:08-00:13:47 UTC): macOS
arm64, the `litellm` route (existing LiteLLM at 127.0.0.1:4000, ChatGPT
subscription backend), `gpt-6.1-terra`, the #151 harness (`meter_relay`,
`usage_trial.shellboy`, sandbox-exec isolation, synthetic workspace, the same
five instructions, output cap 2,048), N=1 each, at most 15 requests, stop at the
first error. Debug builds of origin/main `c090fa79` and then the branch
`d71c1e76` ran back to back; both completed with 10 requests and no error.

| Build | Requests | Input | Cached | Output | Cached/input | Excluding first | Reference cost (1/0.05/5 per 1M) |
|---|---|---|---|---|---|---|---|
| main `c090fa79` | 10 | 42,521 | 19,712 | 214 | 46.36% | 49.76% | $0.0249 |
| branch `d71c1e76` | 10 | 45,101 | 37,376 | 218 | 82.87% | 84.34% | $0.0107 |

Per-request (input, cached, output) values are on #183. The captured request
`input` arrays (bodies not stored) were a strict append for all 9 consecutive
pairs on the branch, including across Turns, and for none on main (each split
at the previous request's trailing context line). N=1 caveats: the branch's
first request reused 1,792 cached tokens of the shared system/tools prefix from
the main run just before it; branch request 4 still missed (1,792 cached),
cause not determined; branch input is 2,580 tokens higher in total because
earlier Turns' context lines remain in history (581 tokens at the last
request, four earlier lines). LiteLLM-internal retry usage is unknown. The
subscription is not billed per token; cost is reference only.
### #187 Revisit As A Delivery Timing (Pre-rebase 3-OS CI Passed)

macOS arm64 / Rust 1.99.1, shared target slot: `cargo fmt --check`,
`cargo clippy --all-targets -D warnings` and the test layout check passed.
`tests/revisit.rs` (10 integration tests: completion delivery in send order,
immediate delivery without a live Run, Run completing between send and the
`complete` send, now/default overtaking including interleaved sequences,
cancelling one of several, stop then next completion, human Turn interruption,
recovery wait, owned background shell, model shell CLI) passed with real
Control and a local HTTP mock. The full `cargo test --all-targets` run had 1799/1801
lib and 1046/1053 integration passes; the shell `failed`/`exited`, watchdog
and stdin failures passed on focused rerun (host under shared load).
`runtime_features::headless_stop_boundaries...` (owner lock still held at
restart) and `tui_recovery::multiple_calls...` still fail locally and are not
shown to relate to this change. 3-OS CI run 41560295018 on f575c68b passed
(ubuntu, macOS, Windows), including both of those tests. No real API was
called; real-model Revisit behaviour and physical terminals are untested.
Rebased onto 4a302c9d (#187 schema 24); #172 startup recovery is migration 25
and the inert `revisit.%` accounting pattern was kept for the #171 counters.
After the rebase, `tests/revisit.rs`, the compaction tests (including a new
released-Revisit current-request test), storage/gc tests and the Python script
tests were rerun locally; the rebased tip's 3-OS CI is reported with the branch.
The Run-end rule (a waiting message never outlives its Run) replaced the stop
and Esc tests with release at stop, Esc, shutdown-then-restart and recovery
wait; see the rebased run below.
## #175 Shift+Enter Keyboard Enhancement

Physical terminal verification is UNVERIFIED. No real terminal emulator or physical TTY was exercised for this change; synthetic PTY tests and 3-OS CI are not counted as physical-terminal success. No configuration setting was added.

## Usage-limit retry cutoff (#188, local validation passed; CI pending)

Synthetic HTTP responses establish: a long explicit reset is not resent and is shown with the existing reason/kind/time; a short reset follows the normal retry schedule while bypassing only its matching shared local guard; missing reset data retains the ordinary policy. The retry bypass is cleared only on success when the shared fact is unchanged. Post-rebase formatting, `cargo check --tests`, focused long/short-reset integration tests, retry-window/bypass/cache unit tests, and Python checks passed. Exact-tip three-OS task CI must pass before handoff; record its run URL there. Synthetic cases do not establish provider-specific behavior, live billing, or real-backlog performance.
### #151 Resource Evidence (Validation Pending)

The guide's repeated PSS table is sourced from run 41405053536 and its
artifact, with three independent cases per N and approximately 100 ms sampling;
it does not establish true peaks. The original startup code and evidence were
inspected to distinguish owner startup and spawn-to-echo from typing latency.
No new real-provider request or Linux measurement was performed for this doc
change. Exact-tip CI and post-integration validation remain pending.

## #177 Tool Row Disclosure and Click Targets

The command preview and Details command context follow the tool row's disclosure
state. Mouse toggles are limited to tool and notice rows, including grouped and
standalone notices; ordinary user, assistant, and received-response rows are
inert. TestBackend coverage verifies command visibility on mouse and keyboard
open/close, while the running-work section retains its separate click behavior.
Link and keyboard behavior and all UI symbols/wording remain unchanged.

On the rebased branch (latest `origin/main` fd23d321; c090fa79 is an ancestor):
`cargo fmt --all -- --check` passed, and the focused presentation, Details, and
history-interaction suites passed (24, 2, and 15 tests respectively). Final-tip three-OS CI run `41561161744` succeeded on UI/code/test SHA
`499e764407` across Windows, macOS, and Ubuntu. This follow-up commit changes
only validation documentation; the tested UI implementation is unchanged.
### #152 stage C: Watch resource classification (2026-11-02)

On current main `9e822267d4`, the scoped Watch manifest validates all 33 reviewed
resource fingerprints; Watch totals are `a=34, b=32, c=0` including its test
fixtures. The repository-wide inventory has `c=904`; zero-pending acceptance is
not claimed. No product code or symbols changed. Exact task CI is pending.
### #152 stage C: Thread browser resource classification (2026-11-02)

On current main `9e822267d4`, the scoped thread-browser manifest validates all
79 reviewed resource fingerprints; totals are `a=79, b=105, c=0` including
test fixtures. The intervening source changes only added compact Revisit
rendering tests; the reviewed localized arms remain unchanged. Repository-wide
`c=904` remains outside this scoped batch. No product strings or symbols
changed. Exact task CI is pending.
history-interaction suites passed (24, 2, and 15 tests respectively). Three-OS CI run `41559188009` succeeded on code/test SHA `59256f8b` across
Windows, macOS, and Ubuntu. Final-tip three-OS CI run `41564221482`
succeeded on SHA `77c29e87`; #177 is handed off.
## #179 Item-Body Indentation Audit (in progress)

Static audit in `src/ui` and `src/presentation` after #177 final-tip CI succeeded:

| Surface | Direct line construction | Classification |
| --- | --- | --- |
| Conversation body | `src/ui/presentation.rs::node_lines_inner` (`Uncached`, `Details`, block/reasoning lines) | `Uncached` and `Details` are `Body`; prose/code and reasoning blocks retain their typed roles. Body and reasoning roles use the shared hanging indenter; tool, header, metadata, and event rows remain distinct. |
| Notice rows | `src/ui/presentation.rs::notice_row`, `append_notice_run` | Standalone and grouped notice rows use `row_columns` as flat, single-line item headers; grouped children carry tree prefixes. They do not emit wrapped body rows, so keep this left alignment intentional. |
| Owned work / waits | `src/ui/live_work.rs::draw` | The #98 opened-output read-error, notice, loading, and captured-output rows use shared two-space hanging indentation. Existing tree glyphs remain nested; the muted notice style is preserved on the inserted indent. |
| Pending input | `src/ui/message_queue.rs` panel and compact strip | The `/queue` panel renders excerpt bodies with hanging indentation; the compact strip keeps its fixed-height excerpt row, clips to available width, and omits the indent only when fewer than three cells are available. |
| Recovery | `src/ui/live_work.rs` Recovery rows; `src/ui/threads.rs::watch_lines`; `src/ui/presentation.rs::recovery_lines` | Active Recovery rows use the owned-work path; Watch secondary details already indent; chrome recovery status is one line. `recovery_lines` has no production caller in the scanned tree, so keep its legacy output distinct from active recovery UI. |
| Management preview | `src/ui/management.rs::preview_lines` | Preview title remains a heading; multiline result, error, and stale-result content use shared nested-body indentation and hanging wrapping. Structured field rows retain their own selection/list prefixes. |
| Operation help | `src/ui/operations/metadata.rs::help_lines`, `src/ui/operations/client_forms.rs` | Field labels/values are peer rows. The F1 selected-field help remains sequential scrollable guide prose, not an item with a child body; `popup::Reader` wraps and preserves each source row. |
| Other TUI surfaces | `chrome.rs`, `startup.rs`, `composer.rs`, `models.rs`, `operations.rs`, `help.rs`, `code_copy.rs`, `stream_performance.rs`, `details.rs`, `popup*`, `threads.rs` | Chrome/status and picker/modal paragraphs are top-level; operation/help rows are independent field/document lines. `details.rs` and popup readers preserve source lines; `threads.rs::watch_lines` already indents its secondary detail row. |
| Presentation model | `src/presentation/**` | No Ratatui `Line` constructors found; this layer provides typed content, not TUI row indentation. |

Focused renderer coverage checks the shared indenter at narrow and wide widths
in Japanese and English, management preview content at both widths, and fixed-height
compact excerpts from zero to wide widths. Below three cells, the two-space indent is omitted because it cannot fit alongside
content; all rows remain within the viewport. Existing tool-note assertions retain the two-space
prefix, muted style, and non-body classification. The shared indenter also covers
body-role paths, including uncached hints and Details fallback; the UI projection
keeps headings and tree prefixes separate from nested rows. Opened-output notice
decoration remains muted and is never canonical output-body content.

Audit classification: labels, status rows, grouped notice headers, flat chrome,
modal/page prose, and source-preserving readers are peer/top-level content, not
nested item bodies. Watch secondary detail already has its own tree indent.
Operation F1 help remains a scrollable guide document: its selected-field label
and following explanatory paragraph are sequential document lines rather than
item-body rows, so the reader's existing source-preserving wrapping is retained.
No other row-construction surface in the audited UI/presentation paths was found
to have the same missing nested-body prefix. Unit-level rendered-Line assertions
verify first-line indentation and wrapped continuation alignment; symbols and
wording are unchanged.
### #152 Received List Language Slice

Synthetic tests cover both languages, zero/one/two/many counts, receipt states,
page bounds, user text preservation and control-character sanitization. Exact
commands and CI results are recorded in the handoff. These tests do not establish
physical-terminal behavior or completion of Stage C.

On current base `9e822267d4`, scoped language inventory validates all recorded
fingerprints: `src/presentation/rows.rs` a=17/b=1/c=1,
`src/presentation/projection.rs` a=15/b=12/c=0, and
`src/frontend/received/list.rs` a=12/b=16/c=0. Rows' one remaining c is the
unused `NOTICE_SOURCE_OUTSIDE_WINDOW` Japanese constant; this batch does not
assume its display role. Projection tests cover generated titles and preserve
canonical summary payload bytes. Received-list tests cover Ja/En headings,
states, pagination and sanitization while retaining source request/excerpt
text. Local Rust verification is formatting only; exact-tip three-OS CI pending.

### #152 Frontend Reader Localization

The reader batch covers localized bounded-detail labels, Watch fallbacks, and
streaming-to-saved-body correspondence notices. Tests include typed rebase
failure cases and a bilingual Watch fallback with a user title identical to the
Japanese fallback. Local test execution and three-OS CI remain pending; the
three assigned files also retain Japanese fixture data and localized literals.

### #152 Presentation-core English default (validation pending)

Tool/call heading convenience methods now default to English and keep explicit
Japanese behavior behind the language-aware presentation message renderer.
Inspection/management safe-detail output passes the configured UI language
through objects, arrays, and reparsed JSON values; deep-value fallback has
English/Japanese coverage including nested arrays. The language audit classifies
the retained Japanese-only heading implementation explicitly (28 literals).
Scoped tests make Japanese expectations explicit and assert English defaults. Local validation is
limited to `cargo fmt --all -- --check` and `git diff --check`; exact-tip 3-OS CI
is pending. This is a scoped batch, not final #152 acceptance.

## v0.7.0 Release Preparation

At cutoff `0ca891bf3fa1ba6b826547cf683ce688365e9677`, conversation storage is
schema 24 (v0.6.1: schema 19) and standalone RAG is schema 4 (v0.6.1:
schema 3; commit f41aa775), migrated only by `rag init`. The
upgrade-check script accepts public 0.6.1 (schema 19) as the old version and
defaults to target schema 24; the Python test covers the argument defaults.
This is a source comparison, not an executed upgrade test. Run the disposable
synthetic upgrade test on the candidate; no candidate, tag, publication or
installed-binary change is claimed by this preparation.

## Slow-DB TUI submission responsiveness (#198)

Synthetic fixtures only, branch `hotfix/tui-db-stall` from `f864c313`.
New state/rendering tests cover immediate composer handoff, unchanged-input
restoration on rejection, newer edits and attachments, edited requests, and
late commit after an observed failure. The frontend regression holds a real
foreground DB job behind a test-only channel gate; operation acknowledgement,
DB-watch delivery, status delivery, next-input editing/rendering and truthful
Submitting state are checked before release in both UI languages. Elapsed
rendering uses injected monotonic instants; no assertion waits by sleeping.
The existing raw DB debug wording is intentionally unchanged. Local validation
and final three-OS CI results are pending. Real interactive terminal latency,
minutes-long production history queries and provider traffic are not validated
by these synthetic tests. No user database or installed binary is changed.
Build-free checks on macOS: all 189 Python script tests passed; integration
layout/watchdog policy, language classification consistency, append-only record
deltas and `git diff --check` passed. The exact native-check tip/run and its
conclusion must be checked separately at handoff; earlier branch CI is not
validation of this change.
Additional ownership coverage: next-input deletion retains pending image IDs in
the existing lease declaration. Delayed edited-send confirmation targets the
pending request and only confirms an untouched restored revision; the existing
new-Run-confirmation integration regression remains part of the UI suite.
Latest local macOS checks: strict `cargo clippy --locked --all-targets -- -D
warnings` passed; `cargo test --locked --lib ui::` passed 760 tests (3 existing
ignored tests); the channel-gated foreground-DB frontend regression passed in
both languages. The UI integration subset and final exact-tip 3-OS CI remain
pending at this record point. Legacy assertions now check immutable pending
input and the new composer separately, preserving stale-generation and
mismatched-projection rejection rather than weakening those checks.
The final local UI integration subset also passed: 86 passed, 1 existing ignored
(`cargo test --locked --test integration ui::`), including the new-Run edit
confirmation regression. Only final-tip 3-OS CI and the explicitly untested
interactive/production cases remain outstanding.
### #194 Step 2: Reply Core

Synthetic fixtures cover fresh/upgrade partial-index plans, once-only ordered
admission with rollback, 128-duty capacity, replay and fingerprint conflicts,
applied/pending and recipient authority checks, reply correlation, queued and
admitted cancellation, terminal reply wait states, and observer cleanup.
Terminal `ignored`/`recipient_deleted` facts are injected for wait tests; their
production transitions are step 3. Final-tip three-OS CI remains pending.

### #194 Step 3 / #197 Synthetic Acceptance

Fixtures exercise the 128-entry reminder (each message ID and sender), ignored
outcomes after normal completion/Esc, stopping and recovery gates, rollback and
reopening with a different Run, recipient/sender/both deletion precedence, idle
sender non-start, and 260 deleted-target receipt rows reclaimed in bounded GC
steps. Pending duties, live recipients, and live model senders retain receipt
roots and associated bodies. These are synthetic fixtures, not real-provider or
power-loss tests. Final task CI and review remain required.

Step-3 review follow-up: deletion uses receipt_reply_pending with target equality
and LIMIT 128 per recipient (EXPLAIN asserted); 4096 unrelated pending replies
remain untouched. Sender deletion is deferred to 128-row GC batches before
eligibility, with actor/reason and cancellation notice asserted after GC.

### #194 Step 6 Reply TUI Acceptance

Synthetic fixtures cover Japanese/English option B states with unchanged source
marks, narrow/wide reply popup drawing, applied-only selection, exact saved reply
correlation, failed reply restoration, per-view reply mode, Escape draft retention,
and acknowledgement races with newer drafts/targets. Final task CI is pending;
these fixtures do not establish manual terminal or real-provider behavior.

## #194 step 6 / #198 composition rebase

Target parent: main 226c4f6d. Reply submissions initialize the new local-first
PendingSend fields. Added synthetic bilingual tests render the next input before
any DB acknowledgement and verify both late success and late failure preserve
it, keep the frozen original as needed, and prevent a duplicate in-flight reply.
Existing untouched-reply failure restoration and ordinary-send #198 regressions
remain present. Release-upgrade fixtures preserve 0.6.1 support and both main's
byte-accounting and reply cancellation driver tests survive the rebase. Native
strict Clippy/focused tests and final default CI are pending; no real provider,
installed binary or user data is used.
Rebase follow-up: main's newly introduced compaction-effect Python fixture now
expects this branch's current schema 25 (no migration renumbering). All 190
Python script tests passed on macOS; strict all-target Clippy also passed.
Focused native tests and publication/CI remain pending at this record point.

### #194 rebased native checks completed (2026-11-03)

On macOS, the chained rust-slot validation exited 0: `cargo fmt --all`,
`cargo clippy --locked --all-targets -- -D warnings`,
`cargo test --locked --lib ui::send_tests::` (27 passed),
`cargo test --locked --lib foreground_db_stall` (1 passed), and
`cargo test --locked --test integration reply::` (7 passed). All three
filters ran nonzero matching tests after a fresh library rebuild. This includes
bilingual reply local-handoff and sender-deletion-before-GC regressions.
The schema fixture correction separately passed all 190 Python script tests.
No real provider, installed binary, or user data was used. Final published-tip
CI, other OSes, and manual terminal/provider behavior remain unverified.

#194 publication correction: CI 41634512059 on 90871f3c failed before native
compilation at the language classification gate. Exactly one reviewed entry,
ui/operations.rs's second Japanese end-message-only field label, had a stale
source-scope fingerprint after the form rebase. Re-reviewed its bilingual field
rendering and updated only that classification record; no Rust or migration
changes. The full classification audit now passes locally. Replacement exact-tip
CI remains pending at this record point; prior native test evidence is unchanged.

### #194 chain migration26 checkpoint (2026-11-03)

Synthetic local fixtures only. All 191 Python script tests passed. Strict locked
all-target Clippy and the real-command oversized-held-queue send/retry/replay
integration regression passed before owner restart. The interrupted remainder
of that check is not validation. Final full local checks are restarted on the
current tree; 257-message ordered/reopen/stale-retry and atomic rollback tests
are included. Both history index25 and reply index26, their ledger entries and
fresh/25 upgrade equivalence are asserted. No installed-binary changes, real
providers, embeddings, user data, final CI success or main integration claimed.

### #194 final review follow-ups: repair/release windows and upgrade mock

The bounded repair window can be consumed by unavailable sources before an
older accepted terminal receipt is classified held. Release selection and its
continuation predicate therefore include eligible accepted and held receipts;
source availability still guards admission. Regressions place 128 unavailable
rows before an older accepted and newer held row, and separately retain a lone
accepted unavailable remainder across another resume pass. These assertions
prevent ordering inversion and premature exit from recovery_wait.

The public-upgrade synthetic provider returns a final message, not an explicit
reply. Its schema26 exec invocation selects `--result turn-end` to continue
checking this preserved non-reply compatibility path. The default explicit
reply mode is covered independently by exec-client integration tests.

## Shell unknown argument policy

Coverage includes both policies, valid calls alongside invalid calls, unknown keys with invalid known types, configuration validation, duplicate-key isolation, combined unknown-key/encoding/stdin failures and the argument byte limit. Local focused tests and three-OS CI results must be reported for the final tip; real provider behavior has not been tested.

### #209 calibrated proactive target (in progress)

Pending: scripted 200K-to-184K proactive loop, paired-character arithmetic,
missing and stale usage, target verification and safe wider selection on the
final tip. Real-provider behavior and retention quality remain untested. The
three-OS CI result and independent review are required before landing.
Startup index recovery (#172): local synthetic tests exercise row and byte
batching, restart, oversized single records, and index query plans. Python
upgrade fixtures cover schema 24 to 25. For a live-database migration timing
measurement on 2026-11-03, a private SQLite `.backup` snapshot was made while
the source was opened read-only; no row contents were printed. The snapshot
was 2,875,023,360 bytes (701,910 pages at 4,096 bytes/page), with
`user_version=24`, measured using SQLite 3.51.0. Creating and verifying
`jobs_running_recovery` on that copy took 0.563808 s; the complete migration
transaction took 0.573032 s. Creating the backup took 842.571 s; that is copy
time, not migration time. This is one machine and one database snapshot, not a
startup latency guarantee. The source database was not modified. Actual
provider behavior and billing are not tested.


### #172 Oversized Work Recovery

Local synthetic loopback coverage exercises a 1,100,000-character accepted source
from oversized legacy recovery through held automatic-history and pause states,
byte-bounded admission, two provider requests and two adopted vector chunks.
A separate test deletes malformed oversized work and verifies saved status asks
for explicit rebuild. The Unicode/JSON-escaping split test runs independently.
The source witness is rechecked before re-admission. Real provider billing,
physical power loss and the final multi-OS integration SHA are not verified.

## #172 review follow-up on 461685ff

Synthetic temporary databases only. Added regression coverage for each original
explicit authorization with auto_history=false and a current pause, failed
candidate activation after barrier release, and Japanese/English render-time
manual-rebuild display without changing raw/copy/source values. The existing
1.1-million-byte source -> split units -> loopback provider -> two saved chunks
end-to-end test is retained. Native strict Clippy/focused tests and final default
CI are pending. Production data, billable embeddings, process-crash injection,
and additional OS checks beyond the requested default CI are untested here.
Migration version is deliberately not changed; #172 carries the integration
checklist and #203 tracks the existing unbounded authorization recovery.

### #172 review follow-up local validation (2026-11-03)

On macOS, the final source tree passed the chained rust-slot commands:
`cargo fmt --all`, `cargo clippy --locked --all-targets -- -D warnings`,
`cargo test --locked --lib index::` (67 passed, two manual measurements ignored),
and `cargo test --locked --lib manual_rebuild` (two passed). A fresh library
rebuild preceded the tests; all selected filters ran matching tests. This covers
all three explicit authorizations with automatic history disabled, retained
recovered work under pause, failed activation and failed failure-marker saving
without resurrecting the admission fence, and bilingual display/raw separation.
All 190 Python script tests, 12 CI-reuse Node tests, language classification,
integration registration/watchdog policy, and diff whitespace checks passed.
An extra standalone watchdog-script invocation failed because that file does
not exist; the real watchdog check is included in the successful layout script.
Final published-SHA CI is pending. Synthetic fixtures and loopback mocks only;
no installed binary, real provider traffic, or user data was used.

#172 migration 27 verification (macOS): Python release-upgrade fixtures pass
from schemas 24, 25, and 26, preserving rows and ledger and checking the recovery
index plan. Python scripts suite: 193 passed. Rust and 3-OS CI are pending; no
installed binary, real provider, or user data was exercised.

## #211 shutdown PTY screen synchronization (2026-11-03)

Investigation found the failed run 41706512517 emits `W/Enter` at row 14,
column 5, then moves to column 14 for `Keep waiting`: the expected colon at
column 12 is not emitted in that diff. A raw search for `W/Enter:` cannot
recognize retained cells. Regression coverage keeps that colon across a
fragmented diff and checks only completed screens, plus replaced/returned
markers. The pending macOS comparison runs the unchanged baseline and the
corrected test 50 times each on one native runner, with per-iteration logs and
exact source SHA in each result. Repeat counts, independent checks and 3-OS CI
are pending; do not infer a failure rate or successful fix from this entry.

First published tip `34051d44287ecd3e339ed243ed3ef24e49f821ac` passed explicit
three-OS run 41721982147. Hosted comparison 41721976597 attempt 3 used that tip
and baseline `62a4c4def58dcf4a66327d37c343670f1bf3d68a` on the same arm64
macOS26 runner (image 20261026.0455.2): baseline 11/50 failures; fixed 1/50.
Attempts 1/2 acquired no runner and executed no tests. Fixed iteration 45
received the final notice prefix then exceeded the unchanged 60-second
child-wait watchdog; it had no exit-wait screen dump. This does not prove a
production exit defect or output backpressure. Twenty-four fixed logs directly
showed a completed `W/Enter:` screen without that action-relative raw marker.

The follow-up drains the PTY concurrently with child exit and diagnoses both
exit errors and deadline expiry. Its synthetic real-PTY regression writes a
notice prefix, then one MiB (exceeding PTY capacity), then a tail marker. It
requires an initially live child, successful exit and the retained tail, without
changing the watchdog or production code. New-tip focused checks and exact-tip
hosted 50-before/50-after comparison are pending. Do not discard the first
comparison or claim zero failures; W8 landing remains gated.

Follow-up local native macOS checks: locked strict all-target Clippy and the
six focused shutdown tests passed (5.45s), including the >capacity regression
and the deliberately caught screen-diagnostic panic; log
`/tmp/211-exit-drain.log`. One initial helper invocation applied no replacement
blocks, causing a missing-method compile error; the subsequent exact-once
replacement and validation succeeded. No production exit cause is inferred
from this synthetic writer. Exact-tip CI and fresh hosted comparison pending.

## #210 Migration-Scoped Startup FK Validation

Prepared focused regressions cover index-only skip, selected-table checks,
a changed parent's referencing children, missing/empty metadata fallback,
pending-scope union, legacy-marker fallback, SQLite interruption and reopening
at current version. Real temporary-file startup cases cover migration27 skip,
unknown-metadata upgrades, scoped restart, migration failure and later quick_check
failure retaining pending. The manual timing test uses fresh disposable copies
of one closed snapshot and emits only numeric startup-stage measurements. Results,
exact-tip CI and independent review remain pending; no provider or owner is
started on copies and no installed binary is changed.

### #210 Follow-Up Local Evidence (2026-11-04 JST)

On arm64 macOS26.3.1, a fresh readonly VACUUM INTO snapshot (3.2GiB,
schema27, quick_check=ok) supplies disposable schema24 fixtures that apply only
migrations25-27. No source rows/logs are published. Both policies use the same
implementation, with the baseline's legacy pending marker selecting the prior
mandatory full check. The policy comparison is not two different builds.

| Pair | Previous Full DB Open (s) | Scoped DB Open (s) | Previous FK Stage (s) | Scoped FK Stage |
| --- | ---: | ---: | ---: | --- |
| 1 | 11.169594 | 0.095948 | 11.080 | absent (index-only) |
| 2 | 11.905182 | 0.084540 | 11.809 | absent (index-only) |
| 3 | 10.256656 | 0.160764 | 10.170 | absent (index-only) |

Before/after stage observations (milliseconds), pairs1/2/3 respectively:
- Pragmas: before2/2/2; after4/3/3.
- Migration25: before47/49/50; after48/49/49.
- Migration26: before9/15/9; after11/8/9.
- Migration27: before29/27/23; after31/22/97.
- Database and validation stages: rounded0 in every observation.

An earlier independent three-pair pass on this snapshot measured full DB open
12.824/11.069/12.069s versus0.086/0.098/0.088s; FK12.700/10.985/11.971s.
No timing thresholds, paid APIs or embedding/index jobs ran. Copy/fixture setup,
compile/slot wait and diagnostic flushing are excluded; connection, pragmas,
validation and index creation are included. Clean shutdown skips independent
quick_check. Cache/other process activity is uncontrolled, baseline always first;
these are database-open observations, not cold-cache or UI-ready guarantees.

Forced own-crate rebuild inside rust-slot confirmed6 scope tests,4 real-file
startup tests and3 existing integrity-policy tests pass (timing test explicitly
ignored in ordinary runs, then1 manual test pass with6 observation rows).
An initial attempt reused a stale shared test executable and selected0 new tests;
it is not counted as evidence. The forced run exposed fixture FK enforcement
(default on); the orphan-only fixture now explicitly disables enforcement before
insertion. Initial strict Clippy caught ignored progress-handler Result values;
those are checked. Strict locked all-target Clippy passed after that fix. Python
checks196 pass; integration-layout/watchdog gates pass with103 suites. Rebased
cargo check/tests, final-tip CI and external review are recorded in the issue
handoff rather than claiming them before they finish.
## #151 Objection 7: Existing TUI Workload Evidence (2026-11-04)

Documentation-only, restricted to resource-usage.md, status.md, this acceptance
record and the existing bundled-guide check in tests/docs_cli.rs. The guide is
English-only under the existing documentation policy; no Japanese counterpart
is present. No runtime, benchmark harness, model or dependency changes.

The copied table is the existing report for run 41526337673, source
`1e7ddd1e17fc1d2ebfefa19388f3f4275b6859ab`, artifact 13181231326: Linux fake
model, N=1/5/10/20, three cases each, approximately 100 ms PSS samples. Shellboy's
12 cases completed; compare/overall failed on per-session Codex baseline churn
before a fake request in the failing case. N=20 medians 34,223/28,576 KiB are
observed maxima for different serve/TUI-hosted owners/cases, not incremental
TUI cost, an improvement, true peaks or current-version performance. Later
run 41553439861 at `2669c1ba59eadce04a1b800bc12e56c34606ae4c` passed compare;
it is separate and does not prove this failure was repaired or churn resolved.

The existing paginated bundled-guide check now requires all four table rows,
both source SHAs, failed/partial scope and later compare success. Local macOS
arm64 validation through rust-slot passed: `cargo fmt --all -- --check`,
`cargo check --locked --tests`, binary build and the exact bundled-guide test
(1 passed, 0 failed). The build and test share the same slot; the test uses
Cargo's built CLI executable. Layout/watchdog gates (103 suites), language
audit and `git diff --check` passed. Final-tip default and explicit three-OS
CI evidence is reported in the issue handoff. Successful historical benchmarks
are not tests of this document tip.
No new measurements, jcode, provider/embedding requests or raw-artifact copying
or publication occur. Only existing public observations and references are used.
### #192 session-owned terminal input (2026-11-03)

Design and decoder stages were published separately before session integration.
Unix uses one session-owned reader, bounded outstanding capability requests,
private CPR width measurements and crossterm-derived key decoding. Windows keeps
native console events and does not issue VT capability queries. Missing replies
remain unknown; cached width is only a baseline and only newly measured widths
are persisted. The removed `ui.ambiguous_width` configuration is rejected.

macOS integration checks passed: locked strict all-target Clippy; 36 decoder
(including imported parser) tests, four reply-filter tests, four disposable-PTY
tests, and four terminal-guard restoration tests. The PTY first-frame handshake
withholds every response until a completed draw, then checks absent DA, late
widths 1/2, inconsistent reports, paste and ordinary typing. All 189 Python script
tests, integration registration/watchdog checks and language classification
passed. These are synthetic fixtures, not real-terminal latency measurements.
Further shifted-F3/queued-input and full binary cache tests, and three-OS CI,
remain pending at this record point. No real provider, installed-binary changes,
user data, or embedding calls are involved.

#192 follow-up diagnostics: 38 decoder tests and 38 configuration integration
tests passed locally. The full-binary PTY cache fixture found that the synthetic
VT renderer did not recognize private CPR queries; it now treats that query as
non-painting and has an every-split regression. All 190 Python tests passed.
Linux CI 41639027639 stopped at strict Clippy on openpty's platform-dependent
winsize pointer signature; passing an explicit raw pointer keeps Linux's const
and macOS's mutable signatures compatible. This is a test-harness correction,
not a production timing workaround. Final corrected-tip checks remain pending.

#192 Windows test diagnostics: c8aa227e compiled and passed strict Clippy on
Windows, then four rendering tests failed because they hard-coded the narrow
selected marker even under unknown/wide policy. Assertions now select the
policy-specific marker (or accept the two supported markers in the public
integration test), keeping row background, content, scrollbar and layout checks.
The live-work test still explicitly checks all three width policies and both
languages. No production glyph policy is changed by this correction.

#192 macOS shutdown regression investigation (2026-11-03): exact published tip
`8e5cc49f` failed native macOS CI `41693893682` while Ubuntu and Windows passed.
Local arm64 PTY reproduction also failed: N returns from force confirmation,
but lone Esc never returns to graceful waiting. Freshly rebuilt, marker-checked
and separately copied child/harness executables traced the Esc byte followed by
Darwin `poll` reporting `POLLNVAL` (`revents=32`) on `/dev/tty`, then `WouldBlock`
from read. Idle finalization was consequently never reached. The protected
reproduction failed in 61.87 seconds; `/tmp/192-shutdown-fresh-roots.log` retains
the local diagnostic evidence. Earlier local passes without diagnostic markers
were excluded because shared-target artifacts were stale. The macOS `select`
correction passed locked strict all-target Clippy and focused decoder/readiness
tests. Three consecutive protected-binary shutdown PTY runs passed, including
N/Esc return, explicit force exit and terminal-mode restoration (3.68, 0.57 and
0.55 seconds; these are observations, not latency guarantees). Local validation
log: `/tmp/192-select-clean-checks.log`. Readiness unit tests distinguish input,
idle and EOF without sleeps, and reject out-of-range macOS descriptors before
`FD_SET`. Corrected-tip three-OS CI, independent re-review and landing remain
pending. No real-terminal, installed-binary or provider evidence is claimed.

#192 exact-tip CI `41706512517` (`40796c53`) subsequently passed Ubuntu and
Windows but failed the macOS shutdown PTY test again. This failure has ongoing
shutdown-screen numeric updates, unlike the original static force-confirmation
trace; its truncated transcript does not establish the same cause. Twenty
protected-binary local runs all passed. A separate diagnostic run with a longer
configured grace also passed and did not prove the proposed raw-marker/diff
hypothesis. No further production correction or harmless-flake classification
is justified by these observations. The fixture now logs its transition phase
and, on failure only, its complete bounded synthetic VT transcript as JSON in
the harness artifact. Grace, keys, assertions, watchdog and production input
behavior remain unchanged. A new exact-tip diagnostic CI and independent review
are required; the earlier failed CI remains part of the evidence.
### #152 reconcile-34 operation-catalogue boundary (2026-11-03)

The owner decision keeps Japanese `src/operations.rs` catalogue literals as
TUI display data; they are not sent to model requests. Static consumer review
found no model/tool-description/prompt/system-message/CLI-JSON path; the
frontend operation-title path is routed through the selected-language label
helper. The existing catalogue test enumerates each operation and used field,
checks Japanese fallback equality, and requires English output to be ASCII; the
global-argument test checks English output likewise. A new frontend regression
checks the selected-language title under terminal separator variants.

The current-source audit (main `ce4310d969` plus reconcile-34 commits) classifies the 320 Japanese catalogue literals as reviewed UI-side
strings using per-token source hashes. Counts: `a=2916, b=1576, c=0, protected=4`;
strict audit `--check` passes; four protected records remain evidence-pinned.
`cargo check --tests` and `cargo test --lib` pass (2,019 passed, 20 ignored),
and focused title/detail/live-work/received/receipt/tool localization regressions
pass. This is not final Stage C acceptance. Default-scope CI, physical terminal
checks, formal acceptance and exact integration-tip all-OS CI remain pending.
### #152 DB activity language slice

`src/ui/db_activity.rs`'s 54 previously unclassified Japanese labels are paired
with explicit English labels in `operation_label`. Added coverage iterates all
known operation keys and checks both localized values; unknown identifiers keep
the underscore-normalized fallback. No source values or protocol labels are
rewritten. Local validation is `cargo fmt --all -- --check` plus Python language
audit tests; three-OS CI is pending.
- #152 deletion/key-hint/count audit note is documentation evidence only. Strict language audit, physical terminal checks, and integration-tip three-OS acceptance remain separate and outstanding.

### #214 bootstrap recovery cursor seek

The reported synthetic input has 10,000 `index.bootstrap.000000` through
`.009999` keys, valid pending Work values and no running embedding jobs. Check
that cursor `.000127` seeks `.000128`, `.009998` seeks `.009999`, and `.009999`
terminates without visiting the prefix again. The production SQL selector is
measured on a separately opened read-only synthetic database with at most 40 VM
steps, no sort and no fullscan steps per lookup. A negative control retains the
old two-lower-bound SQL and must exceed 10,000 VM steps despite returning the
right key. This is a synthetic SQLite instruction bound, not wall-clock or real
workload performance evidence.

The actual recovery page function also runs under a 20,000-instruction progress
handler guard for early/late/exhausted inputs and all 79 pages of the pending set.
Tests check exact 128-key progress, safe cursor discard/restart, exactly 1 MiB
input deferral, oversized work after byte/count boundaries, and rollback of a
corrupt page without losing prior commits. Existing interrupted-job, legacy
oversized record, Unicode splitting and adjacent-prefix tests remain applicable.

Native macOS arm64 local validation passed `cargo check --locked --tests`,
`cargo test --locked --lib index::bootstrap_recovery_tests:: -- --nocapture`
(5 passed) and `cargo test --locked --lib index::queue::metadata_tests::`
(7 passed). The measured early/late lookups were both 18 VM steps; exhausted
`.009999` was 14 with the adjacent-prefix sentinel present. The actual-page
guard completed all 79 pages. Python 197 tests, layout/watchdog and language
checks passed. Final strict Clippy and exact-tip CI results are recorded in the
issue handoff rather than inferred here.

No real database, embedding/provider call, automatic full
rebuild or installed-binary change is part of these checks. Recovery is an atomic
mutation; pure query observations use read-only connections. #203 authorization
recovery is not reimplemented by this change.
#203 validation pending: synthetic paged authorization recovery; no real provider or user data used.

2026-11-03 #203 cursor-seek follow-up: synthetic SQLite VM-step coverage checks early, late, and exhausted keyset cursors over 10,000 authorization keys; page-order and restart coverage uses synthetic records. Real user data and process-kill recovery remain untested.

### #203 current-main replay and #214 coexistence

Replay source: six commits from `17f87edbe0` through `7ea40b2637`, based on
`a37b0c8d`, applied with provenance to main containing #211 `1b02aaa8` and
#214 `197ed18f`. They apply without textual conflicts. The authorization page
function and startup authorization loop are separate from the unchanged
bootstrap page function, selector and test module; shared files do not mean
shared recovery state or cursor. Validate both metadata and bootstrap regression
modules together, plus the six shutdown tests, before exact-tip CI.

Old macOS failure evidence is run `41705246248`, attempt 1, failed job
`126158884310`, artifact `13266850496`, `harness-005.log`: 1087 integration
passes and one failure in
`tui_shutdown::explicit_force_exits_a_blocked_db_worker_and_restores_terminal_modes`,
at `tui_shutdown.rs:65`, raw `W/Enter:` wait. Its action-relative diff writes
row 14's `W/Enter`, then moves to column 14 before `Keep waiting`, omitting
colon bytes. This matches the #211 differential-screen/raw-marker defect.
It is not the later child-wait timeout after the final notice, whose exact cause
remains unproven. The old start/tail diagnostic cannot reconstruct all prior
cells, so the classification is limited to that observed failure signature.

#211's native comparison `41733512201` has baseline failures 24/33/35/38/41
(5/50) and fixed 0/50, with 27 fixed logs directly recording the completed-screen
versus raw-marker mismatch. This finite comparison is supporting evidence,
not proof every old shutdown failure was identical or every future run passes.
New local checks and default/all-OS CI are pending for this replay; any new
failure must be named and compared rather than automatically called a flake.
No real data, provider traffic or installed-binary change is part of validation.
## #213 reply usability (in progress)

- Verified from the adopted reply design: the receiving Thread's reply body is an ordinary `user` node; its node kind is intentional. Provenance sender is being extended to expose the credential-free `reply.by` fact for replies without a delivery receipt.
- Added `reply_received` / `message_id` to `wait --help`, plus a matching help regression test; CLI reference example now matches delegation documentation.
- Focused provenance/help tests, doc check, standard checks, pushed-tip default CI, and pushed-tip all-OS CI remain pending.


## Ubuntu shell-output cause correction (2026-11-04)

The first confirmed-group drain candidate used the wrong `then_some` condition:
it applied `drain_timeout_ms` when cleanup was confirmed. The predicate is
corrected and both focused tests pass locally.

A later Ubuntu comparison was invalid for candidate behavior: all four source
checkouts shared one Cargo target, and the candidate build reported `fresh=true`
while its test logs lacked the committed candidate test changes. The comparison
workflow now assigns independent target directories per source and asserts zero
candidate failures. Exact-source Ubuntu validation remains pending.

The leading-dash regression fixture also used a symlink to `/bin/echo`. On the
Ubuntu image, this resolves to coreutils' multicall binary, which rejects the
symlink applet name `-x` before printing; its failure was not evidence of Bash
option parsing. The test now uses a script executable named `-x` so it isolates
Bash command-string parsing; its focused local test passes. Exact-source Ubuntu
comparison and corrected-SHA standard/all-OS CI remain pending.
## Terminal residue (#216, synthetic investigation in progress)
## Terminal residue (#216, synthetic terminal evidence)

macOS arm64, Rust through rust-slot: 11 redraw tests pass, including the actual
help two-cell-arrow proxy, nested F1-over-F8 dismissal, both switch values,
Ctrl+L independence, both-edge one-line/PageUp surrogates at 80/100/120 columns,
and dense/sparse production-byte measurements. Enabled close emits ED2 and the
surrogate scroll emits EL for every visible moved row including unchanged edges.
Fresh-draw comparison has zero differing cells after repair; baseline residue
and all baseline scroll differing coordinates are in the
[investigation](clean-redraw/README.md). This proves sequences/modeled cells, not
Windows pixels or the actual reported font mechanism.

The initial nested test used F1 above Threads, where that key belongs to the
browser; it now uses the supported F8 operations popup. The first CLI fixture
incorrectly expected a live catalog request to a closed loopback port to succeed;
validation now uses the existing GET-only mock for both booleans. Backend
regressions also found an existing shared snapshot borrow in direct draw tests;
frame-plan consumption now uses a Cell rather than requiring an exclusive
snapshot borrow. Those failed attempts are not passing evidence. Corrected
local checks pass: 11 redraw, seven backend, ten config-setup and one strict
boolean test, locked check --tests and strict all-target Clippy, formatting,
Python 198, layout 105/watchdog and inventory regeneration. The language
inventory reports 1215 existing unclassified pending literals; its zero-pending
--check exits 1 and is not a passing gate. A current-main inventory comparison
checks for new pending literals instead. Current-main revalidation and pushed-tip
CI remain pending.

Source-symbol inventory uses Unicode 15.0.0 and separates source occurrences from
production/test literals; arbitrary content and runtime count are not inferred.
Raw synthetic byte tables and fixtures are committed. The proposed default is
OFF because sparse-log scrolling adds +53.7% to +127.0%, even though the mixed
conversation fixture emits fewer bytes. No Windows hardware, font pixels,
latency, CPU-time or universal throughput improvement is established.
## #217 grouped compaction usage

On the `issue-217/compaction-usage` task branch, the focused macOS command
`cargo test --lib usage_totals::breakdown::tests::compaction_ -- --nocapture`
passed (2 passed, 0 failed) after a serialized `cargo clean -p shellboy` to avoid
stale binaries from other worktrees. Synthetic coverage exercises UTC half-open
boundaries, first-request bucketing, missing/invalid timestamps and token values,
malformed metadata, a model-only group with no compaction records, and cursor
continuation after the 10,000-candidate scan window. Rust formatting,
`git diff --check`, and `python3 scripts/check-test-layout.py` passed (105
suites). A serialized clean `cargo check --tests` also passed.
Grouped model-attempt fields retain their existing shape; summary and combined
counters are additive. Bilingual TUI labels and CLI/User/Agent docs are updated.
Rebase, push and default/all-OS CI remain pending.
## #219 proposal 1: tool-group recovery candidates

The 69-test `recovery_` lib filter passed. Synthetic equivalence coverage
compares marker candidates with the legacy full predicate over 512 completed
groups plus open/missing-result cases, including zero and one candidate. The
open-boundary and transaction-rollback tests verify a marker survives process
loss before completion commits. Migration coverage seeds legacy rows and verifies
one-time backfill. On one 3.4 GiB read-only `VACUUM INTO` snapshot (57,465 groups,
59,430 calls/results), legacy candidate enumeration measured 1.031 s cold and
0.238/0.354 s warm; after migration, marker enumeration measured 40 microseconds
cold and 8-11 microseconds warm with zero candidates. This is candidate
enumeration only, not full `interrupted_work` stage latency. The snapshot was
deleted. A second read-only `VACUUM INTO` snapshot from the local schema-27
database contained 59,471 groups. On that same copy, legacy full-predicate
keyset enumeration found zero candidates and took 0.598 s on the first pass and
0.206 s warm. Applying migration 28 took 0.141 s; marker enumeration also found
zero candidates and took 55 microseconds on the first pass and 12 microseconds
warm. That temporary copy was deleted; these figures isolate candidate
enumeration. A separate same-copy rollback-safe
comparison timed the full `interrupt_previous_work` body at 1.097229 s using the
legacy full-predicate query and 37.912 ms after migration with marker lookup.
Both runs reported zero repaired, unresolved, and retired groups. Timing excludes
transaction begin/rollback and migration; this is a local arm64 macOS observation,
not a startup promise. Default CI 41876622989 passed on
pre-rebase SHA `3fdaee53565d822a666ffa90f9e743e1f55052c2`. All-OS CI
41878748584 attempts 2-4 failed on the same two unrelated Ubuntu integration
tests; Windows and macOS passed. Main CI
41886037207 passed on `44acf9555bdc4d3b5c5c6f4bf82ed398c9aa34b3`; the recurring
Ubuntu tests passed on that baseline. The branch has been rebased onto that tip;
final-tip default and all-OS CI are pending. Full-stage before/after measurement
remains unverified.
## #218 Held Input Behavior: Partial Local Evidence

Environment: macOS arm64, isolated task worktree, locked dependencies, local
Rust commands through the sandbox rust-slot wrapper; synthetic buffers and
fixtures only. Saved-input worker tests passed 10 cases, including explicit
sender-kind classification and completion-reservation/recovery/context changes.
The behavior UI currently passes 11 held-region cases (empty EN/JA headings,
fixed geometry, live-to-held focus cycle, popup ownership, saved-ID source/status,
painted-ID cancellation across refresh, no-color focus, bounded accepting drafts,
and width/time handling), 22 queue regressions, 12 key-hint and 26 overlay tests.
These are not a full standard-check or final-feature CI result.

The unchanged extraction had the original 864-case cell/style fingerprint
`cce04517ab437b25`. That value is not regenerated for the behavior change.
Explicit caret-removal/reverse-bold assertions pass. Normalizing those approved
focus differences (and only fully default blank cells, whose `None`/`Some(" ")`
representations compare equal in Ratatui but have different Debug bytes) restores
the unchanged fingerprint across all 864 cases. A temporary checkpoint-renderer
comparison also passed every normalized cell and Debug representation; that
copy is removed and the standalone 33-test live-work suite passes. This does not claim
that the intentionally changed focus or new held layout is visually unchanged.
Language inventory has 1215 pending literals, unchanged; language-audit helper
tests pass 28 cases.
Strict held-row config validation and locked test compilation now pass. Five
unused old compact helpers remain warnings until the separate removal stage.
Final-tip Clippy, cleanup-stage measurements/regressions and default/all-OS CI
remain to be completed.
No installed binary, user data, provider request or database schema changes are
part of this validation. Native Windows terminal/font pixels remain untested.

### #218 Compact Removal: Separate Stage

The behavior checkpoint is `553a426`. Compact-only painting/height/count/label
helpers are removed separately; their shared-fit, grapheme, control-text and
4 MiB draft protections now run through shared fitting or held painting.
Saved queue/archive/reply/source/status/cancellation behavior is retained.
Post-removal focused queue tests pass 22 cases and held tests pass 11 cases on
macOS arm64 with locked dependencies. Strict all-target locked Clippy passes
with warnings denied; formatting and the integration-layout/watchdog checker
also pass. An additional attempted `check-watchdogs.py` command does not exist;
watchdog policy is checked by the successful `check-test-layout.py` command.
Independent metrics are `held-regions/after-compact-removal.json`;
message_queue.rs changes from 1793/27/5 to 1690/22/5 (physical lines/production
functions/max lexical parameters including self). Neither local tests nor this
cleanup establishes final-tip CI or W8 landing.

### #218 Final Palette Follow-Up And Rebuilt Tests

Held metadata now uses the muted palette while keeping selected reverse/bold
and NO_COLOR legibility. Its additional cell-style regression passes in all
Dark/Light, selected/unselected and NO_COLOR combinations. After forcing this
worktree's library rebuild, observed focused passes are held 12, live-work 33,
shared-region 3, queue 22, saved-input worker 10, key-hint 12 and overlay 26.
An earlier fresh/shared-target run executed zero held/region tests and therefore
does not establish validation despite exit 0; its other apparent passes are not
used for this feature. Final locked test compilation and strict all-target
Clippy pass with warnings denied; formatting, Python metrics tests (2) and
language-audit helper tests (28) also pass. CI and W8 landing remain separate
gates.

### #218 First Final-Tip CI Failure And Fixture Correction

Default CI `41884515961`, SHA `1ba45e4541224b9275ebcb104d9f8a34611da5b7`,
fails actual Ubuntu assertions: seven library input/scroll cases and twelve
integration cases. Most UI/scroll cases still use old history-only bounds or
small frames; corrected fixtures preserve the old viewport while adding the new
five-row held region. Folded-input history heights intentionally change by five
inside the same 24-row screen. All row/page/anchor/preview assertions remain.
Two shell-output failures (empty leading-dash stdout and slow-database stdout
835584/1048576 bytes) are separately unclassified. The prior local focused tests
did not cover these suites. No all-OS dispatch, rerun, final CI success or landing
is claimed. Local corrected-fixture UI/scroll/shell checks are in progress.

Corrected-fixture local macOS arm64 run succeeds: library scroll-characterization
19, input 4, integration scrolling 6, integration UI 88 (1 ignored), and each of
the two shell-output regressions 1. All retain their original exact row/page,
preview/source identity or output-byte assertions. Shell cases passing on macOS
does not explain Linux failures or establish flakiness. No shell source changes.
Region source metrics and the original golden baseline are unchanged.
## #219 proposal 1: tool-group recovery candidates

The 69-test `recovery_` lib filter passed. Synthetic equivalence coverage
compares marker candidates with the legacy full predicate over 512 completed
groups plus open/missing-result cases, including zero and one candidate. The
open-boundary and transaction-rollback tests verify a marker survives process
loss before completion commits. Migration coverage seeds legacy rows and verifies
one-time backfill. On one 3.4 GiB
VACUUM INTO snapshot (57,465 groups, 59,430 calls/results), legacy candidate
enumeration measured 1.031 s cold, then 0.238/0.354 s warm; after migration,
marker enumeration measured 40 microseconds cold and 8-11 microseconds warm
with zero candidates. This is candidate enumeration, not full startup-stage
latency. The snapshot was deleted. Rust formatting and `cargo check --tests` are
being rerun after rebase; default and all-OS CI remain pending.

## #219 proposal 2/3 capture follow-up measurement

On one 3.5 GiB read-only-source `VACUUM INTO` copy of the local schema-27 DB,
with migration 28 applied, there were 60,840 groups, nine interrupted-work
Threads, one pending wait, zero candidate groups, and one active attempt. Step
measurements (first / warm median) were: thread detection with correlated wait
matching, 603 / 114 ms; wait capture across nine Threads, 30 / 18 ms; tool-call
snapshot across nine Threads, 309 / 258 ms (zero output rows); active-attempt
cleanup, 295 / 30 ms (one row). A rollback-safe full context-capture plus
`interrupt_previous_work` run measured 1,796 ms before and 881 ms after the
candidate-backed query changes, with no capture failures and no repaired,
unresolved, or retired groups in either run. The candidate-backed call snapshot
returned byte-identical result rows (zero on this workload) and reduced the
query from a 249 ms warm median to 0.064 ms. The thread selector returned the
same nine IDs and fell from 70 ms to 8.8 ms warm. All timings are local arm64
macOS / SQLite 3.51 observations, not startup timing guarantees; sample
boundaries differ. The one snapshot was deleted after measurement.
## #221 Markdown raw fallback (in progress)

- Synthetic renderer tests reproduce raw-source fallback for a mid-block anchor, width mismatch, and `rendered.omitted` after the metadata limit. Metadata omission now uses a bounded source fallback instead of an updating-only placeholder.
- Anchored reads use an 8 KiB body window, extended up to 64 KiB when needed to retain a nearby fenced-code opener; an omitted projection gets one retry per thread/generation/view-revision/node/width/anchor. The worker omission/retry case, bilingual presentation assertions, width reload, and Markdown suite pass locally. The long folded-reasoning resize regression also passes after reducing synthetic reasoning from 1,200 to 700 repetitions; this preserves a >4,000-character hidden gap without pushing rendered metadata over its cap. Full standard validation and hosted CI remain pending.
- One earlier worker measurement: 64,329-byte full body 18 ms; 4,841-byte anchored window 2 ms. Dense anchored windows can still be omitted by the metadata budget; after one retry the UI now shows a plain-source fallback capped at 8 KiB total per node, near the active anchor, with omitted extents marked. Regression tests cover long/multiple blocks, anchor selection, metadata omission, width changes, and both JA/EN existing presentation cases. Full standard check and hosted CI remain pending until this follow-up completes; no hosted CI result is claimed.


## #221 Markdown fallback hold follow-up

- Metadata omission after the one bounded anchored rerender now keeps readable plain source text instead of replacing the body with an updating-only placeholder. Fallback output is capped at 8 KiB total per node, centered near source anchors, and marks omitted prefix/suffix.
- Regression coverage exercises a long omitted block, multiple Markdown blocks, an internal anchor, the metadata cap, and width changes; normal rendered Markdown still wins when matching metadata is available. Raw Markdown in real-history incidents remains undiagnosed.

## #215 post-commit data-safety boundary matrix

The library `proactive_postcommit_` filter uses per-Control, single-use cfg(test)
checkpoints after the completed adoption future (including epoch and COMMIT),
before the next stage. Across closed spill, closed summary, active spill and
active summary, it injects:

- Synchronous cancellation of the actual driver token, confirmed at the checkpoint.
- A failing SQLite TEMP-table write, propagated through a new test-only error
  edge. This proves independent post-commit storage-error propagation, NOT failure
  at a production next-stage write site.
- A typed DB read failure in the next target-character measurement method.
- Separately, a trigger rejecting the actual production automatic-active cleanup
  DELETE. A synthetic non-storage boundary error first routes to unconditional
  cleanup; the DELETE callback proves it is reached and the witness is retained.
  Neither this setup nor the independent write case sets stopping or cancels a token.

Tests compare pre-adoption originals and committed immutable nodes/replacements/
ordered provenance after driver join, owner reopen and the next compaction.
Selected replacement groups must be complete, source revisions and payload source
order must match, and the committed epoch must survive. The selected prefix is
exact; the only allowed suffix consists of validated shutdown/startup interruption
contexts and their fully referenced detail nodes. Revision must equal the captured
revision plus exactly those validated append commits. Foreign keys and integrity
are checked. Ordinary Control ContextEdit admission, queue, Thread boundary and
durable downstream completion must adopt a new summary and shrink projection;
a direct Compactor call or a no-target result does not establish this gate.
Startup must remove the stale automatic-active witness.

The protected synthetic user exceeds the existing 64K summary segment baseline,
so the next manual command selects one replacement whole group. No original user,
existing assertion, limit or watchdog is weakened. This does not establish
unrestricted whole-history summary of oversized groups, live providers, OS disk
failures, or automatic resume after the fault. Historical combined stopping plus
cleanup-rejection characterization is separate evidence, not the independent
checkpoint/cleanup matrix. Missing attempt/stage diagnostics after failed writes
are follow-up work; pending-target/guard recovery is not claimed by these tests.

On macOS via rust-slot, `cargo test --locked --lib proactive_postcommit_ --
--nocapture` passes all four matrix tests/sixteen cases (5.52 s), including actual
cleanup DELETE rejection, Control manual completion and strict suffix/revision
checks. `cargo test --locked --test integration proactive_ -- --nocapture` passes
all sixteen original proactive regressions (3.09 s), including real RunStop while
summary HTTP is pending and fresh-usage verification; those tests are unchanged.
`cargo check --locked --tests`, formatting, strict all-target Clippy, integration
registration/watchdog policy and diff checks pass. Exact-tip native CI is pending.
No production inconsistency is observed in this synthetic sample; this does not
prove all storage-failure modes or missing-bookkeeping recovery.
## #224 Stage 1 observability (landed)

Stage 1 landed at ab1a7197f7981875b9bbe9939964cf96efb15b75 after independent
review. Exact-tip default CI 41952432608 and all-OS CI 41953346665 passed. No
live-provider behavior or production quota is established by those checks.

## #224 stage 2 shared connection admission (in progress)

A synthetic LiteLLM-wrapped usage limit (nested exception names, trailing
diagnostic text, string `error`) is covered by the parser unit test and by
shape 6 of the explicit usage-limit integration test: one request, no automatic
retry, reset time in the recovery reason.

Focused local synthetic fixtures exercise real loopback 429 headers and stalled
error bodies, long provider delays, FIFO reservations polled out of order,
cancellation and dropped probes, bounded queue overflow, profile isolation and
restart clearing. Real owner tests exercise simultaneous Threads, responsive
stop, model changes while waiting, manual summary cancellation and stale
selection, successful attempt/summary wait accounting, and proactive spill
preservation during cancellation. SQLite index fixtures exercise deletion and
space changes during admission, no-send attempt accounting and ordinary batch
and search behavior. Existing explicit-usage-limit and #215 fault regressions
are retained. These results do not establish live provider behavior, cross-profile
coordination or cooldown persistence across owner restart. On macOS using the
shared rust-slot, `cargo check --locked --tests` passed; focused runs passed 16
gate tests, 3 boundary tests, 2 index-admission unit tests, 19 HTTP client tests
(3 ignored), 4 #215 fault-matrix tests, 17 proactive integration tests, 10 index
batch tests, and 35 Responses retry integration tests. Additional focused runs
passed summary, quota, actual owner-restart, wait-accounting, typed history-search
deferral and concurrent model-change/cancellation cases. A synthetic three-Thread
fixture also verifies that one successful probe releases queued requests without
serializing their HTTP lifetimes and that all three Turns complete.
Integration layout and occurrence-specific watchdog policy checks passed; native
CI and independent review remain pending. No live-provider test was made.

## #35 Display language: final acceptance (closed 2026-11-05)

Checked on main `5540f444` (owner decision: record and close; reopen a new
issue if mixing is found later).

- Language audit (`scripts/dev/language-audit.py` with
  `language-classifications.json`): 387 files, `a=2940, b=1597, protected=4,
  c=0`; `--check` passes, `--ui-pending` returns no records, and the 28 Python
  audit tests pass. No unexplained Japanese remains on English UI paths; the
  remaining Japanese literals are Japanese-only resources, test literals and
  four evidence-pinned protected tokens. `src/control/db.rs`, `src/app.rs` and
  `src/ipc/server.rs` contain no Japanese literals; `src/compaction.rs` has
  Japanese only in tests.
- Counts 0, 1 and many in both languages:
  `complete_count_sentences_cover_zero_one_and_many`
  (`src/presentation/messages.rs`),
  `paste_counts_are_complete_zero_one_and_many_messages` (`src/ui/input.rs`),
  `counts_and_cancel_messages_are_complete_for_zero_one_and_many`
  (`src/ui/message_queue.rs`),
  `watch_title_counts_use_complete_singular_and_plural_messages`
  (`src/ui/threads.rs`), and the English/Japanese label test in
  `src/frontend/received/list.rs`.
- Three-OS CI on that SHA: runs 42000242794 and 42000248543 (Ubuntu, macOS,
  Windows) passed; the main push run 42014032841 reused them.
- Phase A (#139) and phase C (#152) were accepted earlier.

Accepted as not verified: the audit is a lexical classification, not an
end-to-end proof that every screen renders only English; there is no
whole-screen default-config rendering test; physical terminals were not
checked. The earlier "Stage C acceptance remains unverified" notes above are
superseded by this entry.

## #219 active-attempt recovery index (migration 29)

Measured 2026-11-05 on one read-only `VACUUM INTO` copy of the owner DB
(schema 28, 70,494 `model_attempt` rows, 0 eligible at copy time, 4,096-byte
pages, SQLite 3.51.0, arm64 macOS; copy deleted afterwards, no owner opened on
it). The statement `UPDATE model_attempt SET state,ended_at,error_json WHERE
state IN ('preparing','inflight')` ran inside a rolled-back transaction, one
process per run.

| | plan | run 1 / 2 / 3 |
|---|---|---|
| before | `SCAN model_attempt` | 572.6 / 47.1 / 50.2 ms |
| after | `SEARCH ... USING COVERING INDEX model_attempt_active_recovery (state=?)` | 1.10 / 1.85 / 2.15 ms |

Index build 45.5 ms; index size 1 page (4,096 bytes). The first "before" run
was the least warm; a true cold-cache run (the owner's 3,277 ms) could not be
reproduced without purging the OS cache. Unit tests (migration from 24-28,
planner use, only the two states updated) and `scripts/check-release-upgrade.py`
tests (public v0.8.2 schema 28 to 29) pass locally; an exact-binary upgrade
check and the owner's real startup time are not verified. CI results are
recorded in the status entry.


## Branch view (#237)

Local, macOS arm64 (Darwin), `sh scripts/check.sh` (fmt, clippy -D warnings, all
test targets, db-observation feature test) passed on the branch tip, with the
language-classification audit `--check` at zero pending. Covered by tests: tree
building (fork and rewind children, nested forks, deleted parent, cycles, no shared
prefix, ancestor and family caps, paging and cursor expiry, last-request scan bound,
excerpt bounds), real fork + rewind results through `Store` (`tests/thread_branches.rs`),
panel render in English and Japanese at 100, 44, 30 and 20 columns with glyph and
ASCII-fallback tree pieces, a 14-level tree and 120 branches, keys and dispatch
(open, fork, prune form with the dry run, next page, Esc), the inline marker at 100
and 40 columns with left/right preview and Enter. Not verified: a real terminal (no
PTY capture of the panel or marker was taken), Windows and Linux (CI only), the
panel against a very large real database, and the `←`/`→` keys in terminals that
report them differently.

## Thread archive (#222 stage 1)

macOS ARM64 through `rust-slot`, disposable DBs, no provider. Store tests (`tests/thread_archive.rs`) cover
archive and unarchive of one Thread (result keys, `updated_at` unchanged, `revision` advanced, `already`
no-ops), `--descendants` over a three-level tree with `not_found` IDs, the 200-ID and 256-Thread bounds (a
refused subtree changes nothing; exactly 256 is accepted), the three list modes with paging and cursors
refused across modes in both directions, restored order after unarchive, archived Threads still readable
(`thread get`, `history list`), counted (`usage --include-children`) and found by `thread list --query`
with `--archived include`, a message to an idle archived Thread starting a Run and unarchiving it with one
`thread_unarchived` context entry, archiving a Thread with a live Run, and a message into that live Run
leaving it archived. Unit tests check that the default and archived pages walk their partial index in order with no
sort and that the default page costs the same VM steps with 20 or 3,000 archived Threads
(`INDEXED BY` pins the index; without it the planner chose `threads_updated` plus a sort). TUI tests cover
key dispatch (Ctrl+A archive and unarchive, Ctrl+G list switch with a new generation and no carried rows,
plain letters still filter, Watch and drafts refuse), patch membership in both lists, the archived list
title and key labels at two widths in English and Japanese, the result notices in both languages, and the
F1 information. The release-upgrade checker tests cover schema 31 to 32 (column, both partial indexes, rows
preserved) and the new default (public v0.9.0 to schema 32). Not verified: Windows/Linux local runs (CI is
recorded with the final SHA), a real terminal (no PTY capture of the archived list was taken), search over
an archived Thread through the semantic index (no code path reads `archived_at` outside the list, summary
and archive code), and archive of very large real databases.


## Thread re-parenting (#222 stage 2)

macOS ARM64 through `rust-slot`, disposable DBs, no provider. Store tests (`tests/thread_reparent.rs`) cover
attach, move and detach (only `parent_thread_id` and `revision` change, `updated_at` untouched,
`changed_threads` = moved Thread, old parent, new parent in that order, `parent_change` in the result),
the same-parent no-op (nothing published, no second `thread_parent` entry), replay of the same operation ID
after another move, refusal of self, child, grandchild and unknown or deleted parents with nothing changed,
a subtree moving as a unit, the ancestor bound exactly (a parent with 1,024 ancestors is accepted, 1,025 is
`input_limit`) and a stored cycle above the parent ending in `input_limit`, a live subordinate Run keeping its
owner after the move (the new parent's send is refused until the Run ends; stopping the old owner's Run
reaches the moved child's Run; afterwards the new parent's send owns the next Run), a pending reply
delivered to its recorded sender (and nothing to the new parent) after the recipient moved, usage with
children following the current tree, a delete preview taken before a move failing with `preview_stale`,
and move + title in one call, an invalid `auto_compact_at` refused before any write, and a failure after
the move (unconfigured connection) rolling back the parent, the revision and the context entry.
`tests/thread_branches.rs` checks that a fork moved under another Thread leaves its old family and has
`no_shared_prefix` under the new parent, and that a detached fork is its own root. `tests/thread_browser.rs`
checks that a patched row with a new `parent_id` re-projects the subtree in the list tree. A `src/ui`
form test covers the F8 `親会話` field (empty = unchanged, `none` = detach, an ID = move, and a move alone
is a valid command). `tests/presentation.rs` checks the `thread_parent` event in Japanese and English
(`Parent Thread: a > b`, and `Not set` instead of `null` after a detach). Not verified: Windows/Linux local
runs (CI is recorded with the final SHA), a real terminal (no PTY capture of the F8 form), `events.wait`
clients receiving the three hints from a running owner (the change set is asserted on the store result),
retry after a move (there is no authority check since #256, and retry itself was not exercised), the
full F8 submit-to-screen flow, and moves in very large real databases.

## Thread tags and cwd filter (#222 stage 3)

macOS ARM64 through `rust-slot`, disposable DBs, no provider. Store tests (`tests/thread_tags.rs`) cover tag
and untag (result keys, `updated_at` unchanged, `revision` advanced only for a change, `changed_threads` = the
changed Threads, a no-op publishing nothing, case-sensitive names, trimming), tag text bounds (blank, newline,
tab and U+2028 refused; 128 multi-byte scalars accepted and 129 refused), call bounds (201 IDs, 65 tags to
add, 65 to remove and 65 filters are `input_limit`; exactly 200 IDs are accepted with the missing ones in
`not_found`; a tag in both lists, or neither list, is `invalid_argument`), the 64-tags-per-Thread limit
(64 accepted, a 65th refused with another Thread in the same call left untagged, removal in the same call
making room, re-adding an existing tag at the limit not counting), missing and deleted targets, replay of
the same operation ID after a later change, the AND filter over 8 Threads with 1, 2 and 3 tags in either
order (repeats and spaces normalized), paging by 2 without skips or repeats in `exclude`, `only` and
`include` archived modes, cursors refused (`cursor_expired`) when the tags, cwd or archived mode differ and
accepted when only the tag order differs, the cwd filter (a parent path is not a match; `/dir/`, `/dir/./x/..` match `/dir`; a relative path is `invalid_argument`) combined with
tags, the text query and the archived modes, `tags` in `thread list` and `thread get` (omitted when empty),
no inheritance by `thread create --parent`, removal of a Thread's tags (and of a tag name nobody else uses)
by `thread delete --descendants`, and `thread tags` ordering by bytes, paging, the 1..=200 limit bounds, a
cursor from another listing refused, and a 200-name page with a next cursor. Unit tests in
`src/control/db.rs` read `EXPLAIN QUERY PLAN` and VM steps of the real page statement. Plans:

- `--tag A --tag B`: `SEARCH g0 USING COVERING INDEX thread_tag_by_tag (tag=?)`, `SEARCH t USING INDEX
  sqlite_autoindex_thread_1 (id=?)`, `SEARCH g1 EXISTS USING PRIMARY KEY (thread_id=? AND tag=?)`,
  `USE TEMP B-TREE FOR ORDER BY`; no `SCAN` of a Thread or tag table in any archived mode.
- `--cwd`: `SEARCH t USING INDEX threads_cwd_updated (cwd=?)`, no sort.
- The tag page selects IDs and sort keys in an inner query and reads the summary columns for the returned rows
  only (plan: inner `SEARCH g0 ... thread_tag_by_tag`, `SEARCH t` by primary key, `SEARCH g1 EXISTS`, temp
  B-tree; outer `SEARCH t` by primary key for the page). One filtered page of 21 rows from 40 tagged Threads
  (VM steps) with 50 and with 6,000 unrelated Threads of another cwd: one tag 3,905 and 3,905; two tags 4,048
  and 4,048; cwd alone 2,566 and 2,566; two tags and cwd 4,129 and 4,129. One tag whose members each have a
  Run and a Turn, page of 21: 5,624 VM steps with 100 members and 97,937 with 5,000 (about 19 steps per added
  member, asserted below 150; the summary subqueries run for 21 rows). Before the change the first version
  measured 5,673 steps for the 40-member fixture. These are step counts, not times; no wall-clock claim is made.
  The cost still depends on the first tag's membership, and with `--query` (page limit -1) every member is read.
- Tags of a 50-Thread page in one statement: 667 VM steps with 200 and with 8,000 stored Threads. 40 name
  seeks of `thread tags`: 480 VM steps with 200 and with 8,000 stored Threads (members per name differ by 40x).

- `thread cwds`: plan `SEARCH t USING INDEX threads_cwd_updated (cwd>?)`, no sort; 40 name seeks cost the same VM
  steps (560) for 2 and for 200 Threads per directory, and with every Thread archived. Store test: distinct
  ordered names, paging by one, an archived-only directory still listed, deleted Threads dropped, 1..=200 limits, a
  cursor from `thread tags` refused.

The release-upgrade checker tests cover schema 33 to 34 (empty `thread_tag`, both indexes, rows preserved)
and the new default (public v0.9.0 to schema 34); `tests/storage*.rs`, `src/storage/migrate.rs` and the
historical downgrade fixtures drop the new table and index first. The operation catalogue, CLI bindings and
operation palette tests cover `thread.tag`, `thread.tags` and `thread.cwds` (69 operations). Not verified: Windows/Linux
local runs (CI is recorded with the final SHA), a real terminal (no PTY capture of the palette forms), tag
filters on a very large real database or a tag with hundreds of thousands of members, concurrent tagging
while an owner serves an IPC client, `events.wait` clients receiving the changed-Thread hints from a running
owner (the change set is asserted on the store result), a tag change through the operation palette form
end to end, tags on fork and rewind results (not inherited by construction, only `create --parent` is tested),
and the real upgrade of a user database from schema 33 to 34 (only the synthetic checker fixture).
## Int8 index conversion (#253)

macOS ARM64 through `rust-slot`, temporary databases, local counting mock for embeddings, no real API. `src/index/shrink_tests.rs` covers: sqlite-vec 0.1.9 int8 KNN, rowid IN, `vec_distance_L2`, delete and refusal of an untyped query; zero embedding requests through a whole conversion with the old space serving until the switch; rank agreement on synthetic clusters (98.72% top 10); query quantization with the saved scale and integer `distance` through the real read-only search path; resume at the cursor after closing and reopening the database, with every stored byte checked; a failed unit keeping the old space, recorded in status, and explicit resume; saturation of an out-of-scale embedding and query; exact fallback with more than 4096 chunks of one node and a Thread filter on int8; a source deleted and a vector adopted during the copy, including row ID reuse behind the cursor; unfinished jobs moved after the switch, a running claim holding the switch, GC waiting for the sweep; logical byte counter equal to its oracle after conversion and collection; paused state carried over; cancel, already int8, empty, no active index, a leftover rebuild marker not blocking, and abandonment when the source stops being active; every unit within the step budget at 3,072 dimensions; crossing the conversion's room limit with no pause, no discarded job, capacity free after collection, and a later run completing; a failed run released when its source stops being active; shrink never removing a space, `index remove` doing only what its dry run lists and refusing the active index; rebuild activation plus a real maintenance pass and `storage collect` keeping the old vectors; revert switching back with the missing count, re-queued admission, moved jobs returned and zero embedding requests; revert queuing nothing with automatic indexing off or paused; a second `index rebuild` keeping the replaced candidate's vectors as partial, unselectable, and collecting a replaced candidate with no vectors; a revert target protected from collection and a switch refusing a missing target; a resume rechecking room; the committed logical total staying under the limit after every unit; `low_room` refusing before any change; a sweep dropping a job the new space already holds, refusing cancel and surviving a reopen; resume during the scale pass; `rag_hits` on int8; a real budget interrupt with a foreground request waiting, saving no error; and the command through `Control` with started workers and zero embedding requests. The release-upgrade checker tests cover schema 32 to 33.

Real-vector measurements (read with `mode=ro` from the user's database into a temporary copy, deleted afterwards): [search and relations](../design/search-and-relations.md#int8-conversion-253). Those used the manual test `measure_conversion_on_a_vector_file` and a throwaway rank script that is not in the repository; rank agreement used exact in-memory L2 in NumPy, with the same quantization formula, not sqlite-vec. Reported through the `mode=ro` read: 44,038 chunks, all jobs done, active space state `paused`.

Not verified: the user's real database (not converted, by instruction); real query vectors (chunks stood in for queries, so query saturation and real-query rank quality are unknown); cold-cache search time; the operation against a running owner on real data; Windows and Linux beyond CI (recorded with the final SHA); a real terminal for the operations screen entry.
## Configuration read and write (#266)

macOS ARM64 through `rust-slot`, with temporary files, config and data directories and no provider request.
`sh scripts/check.sh` was run on this change. `tests/config_edit.rs` covers: redaction of headers, extra headers,
`extra_body`, `shell.env`, a credential-like `base_url` path segment and name, in both the loaded and file views;
an invalid file with a URL password or a syntax error, with no value quoted; comments, order and only the changed
lines differing, including the bundled template and a CRLF file; comments above a removed key kept in all three
positions; adding and removing a connection; invalid values refused with the file untouched; hash conflict, and an
edit arriving during the write; failure before the replace leaving the file and no temporary file; creating a
missing file with mode 0600; mode 0640 and a symlink kept on Unix; a read-only file refused; restart flags per
field; sensitive values absent from results and saved receipts; a credential refused in a name field with no echo;
replay with the same operation ID returning the saved result with no second edit, and other arguments conflicting;
concurrent changes with one hash leaving one winner; no owner (`app_not_running`, file untouched); `--config`
refused; and the real CLI against a `serve` owner with a temporary HOME.

Review fixes add: an interrupted replace (errors 1176 and 1177 simulated on every OS through the replace seam)
finishing with a move and a `warning`, or keeping the new contents with `replace_interrupted` when the move fails
too; other replace errors leaving the file; a change over the 1 MiB bound refused; the `[redacted` placeholder
refused in values and paths; a credential in a field path refused without repeating it; pasted names hidden and
removable; real names that the first heuristic refused now accepted; a new root key below the opening comment;
`indexing.concurrency` bounded; and removing a connection a Thread uses, through a real owner restart.

Not verified: a real Windows 1176 or 1177 has never been produced, so that recovery has run only with the failure
simulated. The Windows-only test reaches a real `ReplaceFileW` failure by holding the file without write sharing;
CI logs don't list individual tests, so its running is inferred from the Tests step passing. Keeping a Windows ACL
has no test because the test sets none. File ownership on Unix when the owner runs as another user. The race with
another program in the replace step itself is narrowed and not tested as closed; two owners sharing one file get
only that. A timed-out file worker, the result-size refusal, `changed_by` with a real model-shell origin and the
`config_changed` diagnostic line have no dedicated test. Not tried with a real provider, a real user configuration,
the Web settings screen or a real terminal.
## Free-space guard (#261)

Environment: macOS 26 arm64 (Darwin 25.3.0), Rust via rust-slot, a busy machine (two build slots).
Free space is injected per temporary data directory in unit tests; no disk was filled and no user data
or paid API was touched. Verified locally: gate holds below the minimum, passes at exactly the minimum,
passes when free space is unknown, and returns distinct `reason` values (logical wins when both);
`GcService::details` reports `ok`/`warning`/`held`/`unknown` and omits `filesystem_free_bytes` when unknown;
the physical observation sample carries `disk_guard`; `collect` (raw and history) and observation work
while held; a Turn held by the gate persists `disk_free_low` in its failure reason, an explicit `RunRetry`
after space returns makes the same Turn runnable and the gate passes; a database opened through a symlinked
directory resolves a volume; config defaults 40/50/5 GiB, old 8/10 GiB values still load, data_warning >=
data_max and `disk_free_min_bytes=0` are rejected, 1 MiB is accepted. Cost (release, empty temporary store,
mean of 20,000 calls, a single run on a loaded machine; the counter table has four rows regardless of data
size): statvfs 2.2 us, logical counters 6.5 us, whole gate 15.1 us. Not verified: a real full or nearly full
disk; a symlink onto a different volume (the test uses one volume); network filesystems; Windows and Linux
local runs (CI is recorded with the final SHA); the TUI rendering of `disk_guard` in a real terminal (only
the sample content is tested); real user data sizes.

## Stored keys and connection test, stages A and B (#269)

macOS ARM64 through `rust-slot`, with temporary directories, a local mock HTTP server and no real provider, real
configuration or real data directory. `sh scripts/check.sh` passed on the code tree of `issue-269/connection-setup-4` rebased on `ad9f144d1d` (exit 0: fmt, clippy -D warnings, lib 2398 passed,
integration 1309 passed, the db-observation feature test), and `scripts/dev/language-audit.py --summary` exited 0. An earlier run failed once on `completed_shell_cannot_be_backgrounded_while_excerpt_is_loading` (unrelated, passes alone). All-OS CI of
`connection-setup-3` failed twice on macOS in `response_retries::overflow_trim_keeps_every_user_input_of_the_active_turn`, which passed 25 of 25
locally and on main; the per-request credential file open was the only changed scheduling point, so it is now gated (see config design). `tests/credentials.rs` covers:

- **Precedence and lookup.** A variable with a value wins over a stored key; a blank variable falls to the stored key;
  neither gives the old error text; a connection without `api_key_env` uses a stored key; an explicit `Authorization`
  header is never replaced; `api_key_header` is honoured. A client created before the key existed sends the stored key on
  its next request, the replaced key on the one after, and fails again after `credentials.clear`, with nothing sent
  while no key exists (lazy lookup, no restart).
- **File.** On Unix (a Unix-only test): created `0600`, a `0644` file is tightened by the save and reported
  (`permissions_tightened`), the temporary file read just before the replace is `0600` even when the existing file is `0644`, other connections' entries survive a set and a clear, no `.tmp` file remains, and the new
  file starts with the plain-text warning. An invalid file is left byte for byte, refused with `config_invalid`, and a
  request that needs it fails with a line number and no content. A key with a zero-width character, a space or a
  non-ASCII character is refused at save.
- **Secret safety.** The key value is absent from: the `credentials.set` reply and its replay, the conflict error,
  validation errors for refused values, `Debug` of the command, request and `ConnectionTestArgs`, `config.get`,
  `operation get`, a `connection.test` reply whose mock repeats the received key in its 401 body, every row of
  `operation_receipt` (including an assertion that `request_hash` is not the unsalted hash of the request), `config.toml`
  (byte for byte unchanged, hence its `content_hash`), and every file under the temporary root other than
  `credentials.toml` after owner shutdown (database, WAL, logs). The CLI rejects `--value` and prints no key.
- **Source facts.** `config.get` returns `env` / `stored` / `none` per connection for the loaded and the file view and the
  `credentials_file` object, and follows set and clear; the setup hints stop reporting a missing variable once a key is
  stored.
- **`connection.test`.** A saved connection sends exactly one `GET /v1/models` and no POST; facts only; `credential_missing`
  sends nothing; a wrong key gives `auth` with status 401 and no provider text; 404 gives `url`; a refused-port candidate
  gives `unreachable`; an API root ending in `/responses` gives `url` with `sent:false`; an inline key reaches the mock as
  a bearer and is stored nowhere; `api_key_env` presence is reported by name, including `PATH` as a set variable. A 200 with HTML or with no `data` array is `failure: response` and keeps `http_status: 200`, while a refused port keeps
  `null`; a candidate with a corrupt `credentials.toml` still works (it never reads the file). Invalid
  and conflicting arguments and a credential pasted as a variable name are refused without echo.
- **Header-only connection.** `api_key_header` without `api_key_env` loads, sends a stored key in that header and no
  `Authorization`, fails the request with the missing-key error when no key exists (nothing reaches the server), and the
  setup hints report it missing until a key is stored. A conflicting `credentials.set` explains the per-process salt.
- **First send.** From an empty `config.toml`, using only `config.get`, `config.set`, `credentials.set` and
  `connection.test` against the mock, then an owner restart (stage C is not implemented, so a new connection needs one),
  a message reaches the mock `POST /v1/responses` with the stored key as its bearer and the Thread settles.
- **CLI.** Against `shellboy serve` with a temporary HOME: the key comes from standard input only (a trailing CRLF is
  dropped, an empty line is refused), `connection test` with `--api-key-stdin` and `--connection`, `credentials clear`,
  `--config` refused, and with no owner `app_not_running` with nothing written.

Not verified: Windows (the permissions statement and `ReplaceFileW` on `credentials.toml` rest on the API documentation
and the existing `config.toml` replace tests, not on a run); Linux beyond CI; that a real terminal refuses a typed key
(the check is `IsTerminal` on stdin, tests pipe); the stored-key read hanging on a FIFO is handled by running it inside
the header wait and has no test of its own; a real provider, real keys or a real user configuration; a timed-out
file worker; an IPC client's setup screen; a key that a provider rejects for reasons other than the header (only the mock's 401 is
exercised); TLS failures (`ssl_verify`, certificate errors) have no test and classify as `unreachable`. Stage C is
planned in D-269 and was not built or tested.
## History execution descriptions

On macOS, the synthetic temporary-database history execution-link test passed:
list/window equality, unchanged existing fields, missing/invalid/sanitized labels,
and identical indexed and unindexed query plans. The history-window module
passed 7 tests; `cargo check --tests`, formatting, test layout, and language audit
passed. Linux and Windows validation is pending CI; no real IPC client or user data
was used.

## #269 stage C: live connection validation (2026-11-07)

Validation pending. Intended evidence: deterministic loopback request barrier across swap/removal, real owner
`config.set`/`credentials.set` concurrency, live defaults and TUI snapshots, unchanged embedding identity and client,
restart-only embedding field differences, default/embedding deletion rejection and strict non-live response flags.
No live provider or user data will be used; final tip default/all-OS CI must be recorded separately.

### #269 stage C: focused local evidence (2026-11-07)

- Source checkpoint: `366bda0d76` on `issue-269/live-connections-2`, based on A+B `a42a80cff8`; macOS arm64,
  Rust 1.99.1. All Rust commands run through the sandbox `rust-slot` using its allocated shared target and bounded
  build/test threads. No provider API, user database or OS clipboard was used.
- `cargo check --locked --tests`: passed. `cargo test --locked --lib live_connections_ -- --nocapture`: 3 passed.
  `cargo test --locked --test integration live_connections_ -- --nocapture`: 6 passed. These nine distinct tests
  cover retained/changed client pools, TUI direct registry/default/explicit selection behavior, embedding definition
  restart flags and unchanged profile/family/saved active-space IDs, in-flight endpoint swap, removal during a Run
  with both successful and failed responses, catalog removal across a GET barrier, protected default deletion, and
  concurrent config/credential updates including the actual synthetic Bearer POST without restarting.
- `cargo test --locked --test integration config_edit::`: 31 passed. `cargo test --locked --test integration
  credentials::`: 21 passed (including the concurrency test already counted above). The existing empty-config first
  send now succeeds both before restart and after restarting from durable config/credentials.
- `python3 -m unittest discover -s scripts/tests`, integration-layout/watchdog checks, language audit with
  `scripts/dev/language-classifications.json`, `git diff --check` and append-only record-delta checks passed.
  The language audit retained the existing 13 class-c items; no new user-facing Japanese-only string was added.
- A prior draft fixture failed to compile because metadata seeding needs a transaction; it was corrected before
  these passing runs. Earlier dedicated-target builds were stopped to follow the shared-cache/RAM instruction;
  neither is counted as a test result. No completed CI was rerun.
- Remaining at this checkpoint: final-main rebase, strict clippy, final-tip local checks and both CI runs. Local full
  suite, real-provider behavior, performance/load, natural disk failures and exhaustive interleavings are unverified.

### #269 stage C: first full-CI feedback (2026-11-07)

The first normal CI (`42376435137`, source `e5c12c0a777785bd7a4b44bafb67822e7314ba3d`) failed two existing tests
outside the initial focused set. This is not classified as a flake: the constructor-failure fixture reused its
synthetic owner's already-initialized live registry after mutating startup config, and the model-picker fixture
set effort directly rather than issuing the explicit UI operation that preserves the choice. The fixture changes
create a fresh synthetic registry before constructor-failure injection and enter `/effort low` through the actual
UI command path. Neither disables a test nor changes its intended assertion. Their focused rerun and a new full-CI
pair at a new source SHA are required; the old CI is retained as failed evidence, not rerun.

### #269 stage C W8 follow-up (2026-11-07, validation pending)

P1 review found per-request registry re-reads across one Run. The fix pins the registry at driver entry and carries
it through preparation refresh, model-client lookup, retry policy and pinned automatic Compactor views. New synthetic
regressions cover a cooldown admission lease/body, DB refresh generation identity, tool continuation plus retry after
endpoint/body/policy replacement, and a proactive threshold/summary after live replacement. The existing deletion
regression now requires the current Run's retry to finish before the next Run reports missing connection.

P2 is guarded by live TUI context resolution and a real `/model` event regression for addition, threshold change
and removal. No real API, user database or OS clipboard is used. Passing results and exact-tip CI will be reported
separately; this entry is a test/implementation record, not a claim of completed validation.

### #269 W8 follow-up: focused results (2026-11-08 JST)

At `c62571fda5` on macOS arm64, the shared-slot run rebuilt the crate roots and asserted the actual filtered test
counts: lib live-connections 6 passed, integration live-connections 8 passed (including all five new review
regressions), proactive fault boundaries 21 passed, model-picker 11 passed. `cargo check --locked --tests` and
`cargo clippy --locked --all-targets -- -D warnings` passed. Python 206 tests, suite registration/watchdogs, language
audit with existing classifications and append-only record checks passed. No real provider or user data was used.

The retry fixtures initially waited for retries despite configuring zero retries; they now explicitly enable one
old-generation retry and disable it in the replacement definition. A shared-target run reported zero matching live
tests and is not counted as passing evidence. Rebuilding owned crate-root mtimes within the allocated slot and
asserting 6/8 matching tests produced the passing results above. No unrelated source or artifact was removed.

Run lifetime here means the current in-memory driver activation. Owner restart reconstructs a generation from the
startup configuration; no connection generation is persisted for crash recovery. Performance, real-provider behavior
and exhaustive concurrency schedules remain unverified. Full normal/all-OS CI results at the final source tip are
reported separately; no historical CI is reused as proof of these review fixes.

### #269 review CI: distinguish Turn completion from Run completion

Normal CI `42385503244` on `ee01cd6ff5` exposed a real fixture race: its generic `settled` helper waits for Turn
completion, not for the Run's final idle boundary. A subsequent message could therefore join the existing Run and
correctly retain the removed connection; the test then waited for a nonexistent new-Run recovery. Success-path
live-connection regressions now subscribe before querying Run state and wait for Run completion notifications,
without a fixed sleep. Recovery-path waits still use the original Turn helper. This preserves the Run-pinning
contract and checks an actually new Run. The failed CI is retained; a new tip requires new CI evidence.

## Recovery-wait message sends (#263)

Verified by focused tests: ordinary external CLI and model-origin message sends to a
live recovery-wait Turn are held with no wake; `run retry` reaccepts an external CLI
held message; `--resume-recovery` resumes from a model origin and records the shell
Origin as the recovery actor; human input still resumes; CLI default/flag mapping and
optional wire decoding are checked.

Not yet verified: the final Rust focused test/build and default/all-OS CI have not run
on the final tip. The language inventory audit completed; its existing 13 pending
Japanese source literals remain outside this change. A live TUI/chat terminal was not
manually driven; the preserved `human` flag path is covered through the same Control
send transaction.

### W8 review follow-up (#263 P1/P2)

- Caller-less human `message reply` routed back to its model sender is marked `human: true` and resumes that sender's live recovery-wait Turn. An authenticated model-origin reply stays non-human and is held. Covered end to end in `tests/reply.rs`.
- A caller-less explicit `message send --resume-recovery` records actor kind `external_cli`, not `human`; shell-origin resumes retain their authenticated shell actor. Covered by `tests/control_db.rs`.
- Verified locally with `cargo test --locked --test integration reply::human_reply_resumes_recovery_but_model_reply_does_not` and `cargo test --locked --test integration control_db::external_cli_explicit_recovery_resume_is_not_recorded_as_human`; CI pending on branch tip. IPC client and real-provider behavior not exercised.
## #259 small non-boundary restrictions (historical validation plan)

Planned synthetic coverage: any model can cancel another sender's queued input; any model can reply to any applied pending request; self-asks were accepted at the time (superseded by #370); a moved child accepts a new-parent send while its existing Run retains its original `owner_run_id`; rewind proceeds with known-unadmitted queued input but refuses when admission is unknown or the target has a live Run; unknown shell keys warn-and-ignore without a strict policy setting; exec shares the 8 MiB CLI stdin bound. No real API or user data. Commands/results and CI run IDs to be appended after validation.

## #370 separate human questions from Thread asks

- Focused coverage: model-shell CLI rejects a same-Thread ask with `invalid_argument` and guidance to omit `--thread`, without creating a duty. The reply integration tests cover named human questions and cross-Thread ask, list, reply, and cancellation.
- Full verification pending: the unfiltered `cargo test --locked --test integration` suite and automatic CI are unverified on the repaired branch. No installed-owner, IPC client, or TUI check was performed.


### #265 storage threshold read

- Verified configured `limits.data_warning_bytes` and `limits.data_max_bytes` are serialized by `storage.status` as `warning_bytes` and `limit_bytes`; existing measured totals, booleans and disk-free fields remain distinct. `tests/gc.rs::logical_capacity_and_physical_database_space_are_reported_separately` asserts threshold values and serialized response.
- Focused integration test `gc::logical_capacity_and_physical_database_space_are_reported_separately` passed on macOS. The read-only language inventory scanned 416 files; its fail-on-pending mode reports 16 pre-existing pending literals in unrelated files. Full test type-check and both CI variants are pending on the final branch tip. Client UI meter rendering, external consumers and non-macOS platforms remain unverified.
### #267 bounded index reclamation (validation pending)

The takeover reuses W2's bounded reclamation idea while reducing synchronization to a durable non-selectable
`removing` state. Tests cover removal flags and delayed float/int8 accounting, legacy protected candidates,
per-unit rollback versus prior committed progress, seven-row chunk/vector bounds, restart/reopen with no cursor,
post-decision metadata changes, quota oracle and EXPLAIN lookup plans. These are planned/implemented assertions,
not passing evidence yet. No real provider API or user database is used. Natural disk failures, maximum-dimension
large-space DROP latency and exhaustive concurrent schedules remain unverified.

### #267 focused validation evidence

On macOS arm64, `cargo check --locked --tests`, integration `index_space_gc::` (4 passed), lib `bounded_reclaim`
(2 passed), lib `index::shrink::tests::` (28 passed, 1 ignored) and strict all-target clippy passed through the shared
Rust slot. Python 206 tests passed after advancing strict schema readers to version 35. Layout/watchdog, language
classification and append-only record checks passed. The initial quota fixture omitted index metadata bytes; the
corrected oracle includes them and passed after reopen. Incorrect zero-match storage/shrink filters are not counted
as validation. Exact-tip CI remains the full-suite and migration handoff gate.

### #267 first full-CI feedback

Normal CI `42411973098` on `bc0cbc2933` failed migration compatibility fixtures: these construct older versions by
removing historical schema objects from a fresh database, leaving the new lookup indexes present. Migration 35 now
creates its two indexes idempotently, matching the fresh schema, and the explicit cache-diagnostic schema assertion
advances to 35. These are treated as real missing migration coverage, not flaky tests. Focused migration reruns and
a new exact-tip CI pair are required; the failed CI remains evidence and is not rerun.

### #267 W8 P2: exclude diagnostic COUNT from actual removal

Actual removal previously called the exact preview on the single DB worker before its transaction. That still
blocked foreground work in proportion to space size. Exact counts are now dry-run-only; actual removal returns
unknown quantities explicitly as null and `counts_exact: false`. A SQLite authorizer regression denies COUNT:
dry-run must fail under that guard while actual removal succeeds and commits its durable decision. This tests the
SQL boundary deterministically instead of relying on a timing threshold. Focused/CI validation is pending.


### #272 model-grouped bounded usage

- Model-grouped saved-attempt requests/cache ratio aggregate by persisted `model_id` using the existing bounded rowid candidate scan and page cursor. Summary records have no model attribution and are not read or assigned; summary fields report null/unknown. Synthetic regression and `EXPLAIN QUERY PLAN` check pending. Thread shell outcome aggregation is outside this stage.
## #262 Human decisions

- [x] `message ask` creates an applied pending reply receipt on the current Thread without a Run/Turn/wake; its change hint notifies `events.wait` observers, and the sender Turn can end (reply integration tests).
- [x] Human questions and Thread-targeted `--expect-reply` duties appear together, ordered and bounded, in `thread.get.awaiting_replies`; each item identifies recipient kind/Thread, excerpt, creation time and elapsed duration (frontend and reply integration tests).
- [x] `events.wait --thread` change hints allow a client to refresh only that Thread; `message.reply` answers through the existing path (reply integration test asserts the Thread change effect and answer correlation).
- [x] Human questions never generate Run-end reminder/ignored outcomes; Thread-targeted duties preserve them (reply reminder query excludes `to_human`; existing duty lifecycle tests pass).
- [x] `thread.list` count and TUI region include all pending replies; human mark identifies only human decision requests; region is current-Thread scoped and uses existing glyphs (summary/UI focused tests).
- [ ] Sender cancel, recipient deletion, 128 shared cap, no-schema migration, configuration bounds, and browser-facing presentation remain for final acceptance sweep. Archive clearing is verified by the reply integration test.
- [ ] Cross-Thread inbox uses an indexed keyset page before count/oldest aggregation; VM steps remain identical with 20 versus 5,000 pending Threads and archived candidates (W8 regression).
## External RPC contract and schema export (#244 A2/D)

Environment: local macOS, synthetic tests only. `cargo fmt --all --check`,
`cargo check --locked --tests`, the 62-operation coverage test, exact schema drift
test, local `$ref` resolution test, and protocol-3 handshake test passed. The
language audit passed for 416 files. The generated Draft 2020-12 artifact contains
62 operation mappings (excluding `events.wait`) and all 1,532 local references
resolve. Cross-OS CI remains pending. No real API or user data used.

### #270 planned/implemented acceptance

Synthetic coverage targets explicit-only registration, ordered common/Thread instruction items, unchanged shared
prefix bytes, file edits observed only by a newly prepared snapshot, missing optional AGENTS, file-size boundaries,
missing/nonregular/invalid-UTF-8 errors, path/list limits, live `config.set` adoption, same-Turn tool continuation,
next-Turn use and source metadata without bodies. No passing execution is claimed here yet. Real providers, cache
hit-rate measurements, adversarial filesystem races and user-consent UI workflows are outside these fixtures.

### #270 focused execution evidence

On macOS arm64, the shared-target `cargo check --locked --tests` passed. Filtered `extra_instructions` tests passed
four unit cases and two integration cases, including a real mock-HTTP tool continuation with live registration
updates and a visible missing-file failure with no provider request/snapshot. Python 206 tests, layout/watchdog,
language classification and append-only record checks passed. The initial standard check found test-only unused
Results and a clippy initializer warning; these are corrected and the full standard check is running again.

### #270 full local standard check

Shared-slot `sh scripts/check.sh` passed on macOS arm64: default unit tests 2423 passed/25 ignored, integration
1335 passed/19 ignored, plus doc/feature variants and the DB-observation feature regression. Strict clippy, format,
Python and layout checks in the standard script also passed. This establishes synthetic behavior only; no real
provider request or cache-hit-rate measurement was performed. Exact branch-tip CI remains the handoff gate.

### #270 W8 P1 correction (validation pending)

The first branch's successful CI did not catch raw AGENTS JSON colliding with the internal bundle marker. Regression
coverage now uses literal marker JSON with/without `local`, forged `extra` and the internal runtime framing prefix,
then replays each saved raw snapshot after file edits and checks that thread metadata does not expose forged sources.
Generated bundles use a writer-owned persisted digest-kind namespace; plain saved SHA-256 bodies are always literal.
Standalone request inspection follows the same saved-kind boundary. Fail-closed policy is retained with an explicit
model-independent repair/remove/retry procedure. New focused/CI evidence is required before handoff.

### #270 W8 correction focused results

On macOS arm64 against main `d138d162`, `cargo check --locked --tests`, five filtered extra-instruction unit tests,
two live-configuration integration tests, the request-inspection integration regression and strict all-target
clippy passed. The new unit regression exercises fresh preparation, saved raw snapshot replay after file changes,
source metadata and standalone request inspection for each of three colliding text fixtures. These results replace
any assumption that the first branch's CI covered content-kind collisions; new exact-tip full CI is the final gate.

### #270 review branch first CI feedback

CI `42444754237` on `f3f802c1d4` failed only the exported-protocol-schema equality regression: main's newly committed
schema export must include the added optional `ThreadDetails.instruction_sources` field. The schema is regenerated
with the branch's built CLI and its export regressions are rerun. This is a missing derived artifact, not a flaky
runtime test. The failed run remains evidence; a new tip and fresh CI pair are required.

### #274 acceptance (validation pending)

Synthetic regressions cover spill creation capturing call/execution/source IDs, eight-item truncation, absent
execution IDs, legacy unknown metadata, oversized metadata, shared list/window output with zero excerpts and
unchanged direct execution counts. EXPLAIN for the new lookup must show one node index SEARCH and no SCAN. Existing
window step-bound and compaction suites remain the broader compatibility checks. No passing result is asserted yet.

### #274 focused execution evidence

On macOS arm64 in the shared Rust slot, `cargo check --locked --tests` passed. Spill-source unit tests (2), existing
spill projection regression (1), full history-window integration module (8, including VM-step bounds), and protocol
schema export regressions (2) passed. The metadata point lookup's EXPLAIN has a node index SEARCH and no SCAN.
Strict all-target clippy, Python 206 tests, layout/watchdog and language/record audits passed. The committed protocol
schema is regenerated with this branch's CLI. No real API/user data was used. Exact-tip full CI is the handoff gate.


### #274 W8 P2 correction (validation pending)

Replace the payload JSON-extraction lookup with a bounded nullable column plus covering index, initialized only on
new spill creation. Migration 36 leaves legacy metadata unknown. A 16 MiB fixture compares exact VM counts with a
small payload; a separate authorizer forbids payload access and EXPLAIN/opcode assertions prohibit table hydration
and JSON calls. Full zero-excerpt history-window calls also compare small/large payload VM counts. These guards are
implemented, not passing evidence yet. The earlier no-SCAN assertion alone was insufficient to bound JSON work.

### #274 P2 focused runtime evidence

On macOS arm64, metadata unit tests (3), history-window module (9) and storage/migration integration module (24)
passed. The new 16 MiB metadata lookup succeeds with payload-column reads denied and equal VM counts; its query is a
covering SEARCH with neither DeferredSeek nor JSON function opcodes. Full zero-excerpt window calls also have equal
steady-state VM counts for 16-byte and 16 MiB payloads (statement caches warmed equally). Migration unit tests passed
21 cases with one ignored. Python 206 tests passed after completing fresh/migrated schema-36 version records. A
clippy-only nested-if finding is corrected; final strict clippy and exact-tip CI remain pending.

The final strict all-target clippy pass and rerun metadata unit tests (3) plus history-window tests (9) succeeded.
The only intervening edits are formatting and the equivalent let-chain save guard. No wire/schema-export shape
changed; protocol source metadata remains the same additive field. Exact-tip full CI follows on the review branch.

### #252 known-coverage rejection regression (validation pending)

Unit coverage targets a known closed rejection surviving 19 unrelated spill/active adoptions, then allowing a new or
grown closed source and resetting after adoption/new Turn. Mock-HTTP growing-Turn fixtures cover known coverage with
spillable outputs and known coverage with short non-spillable outputs, preserving active retries as new middle
sources arrive. Existing #248 unknown-coverage empty/provider-failure and explicit-compact checks remain in place.
No passing execution or real-user frequency/cost measurement is claimed yet.

### #252 counterfactual and focused execution

On macOS arm64, check-tests and two stage-block unit tests passed. Four mock-HTTP integration regressions passed
(known spilling, known short outputs, #248 unknown empty summary, unknown provider 400), as did all-target strict
clippy, Python 206, layout/watchdog and language/record audits.

An otherwise identical counterfactual enabling the old unknown-only closed block fails the new spilling regression:
closed/active rejections 8/2, summary requests 10, target-meeting spill stages 7. Restoring the fix yields 1/14,
summary requests 15, target-meeting spill stages 2. The short-output case stays 1/16 with 17 summary requests in both.
These are synthetic tokens/empty summaries, not representative cost measurements. The fix removes duplicate closed
work but permits the intended new-active-source work; it does not establish fewer total summary requests or savings.
The source was restored byte-for-byte after the counterfactual; no mutation mode enters the committed implementation.

### #260 load-triage continuation (validation pending)

Recent failed CI runs `42463993273` and `42456784613` contain deterministic branch migration/schema-export failures,
not evidence of the reported shell load failure. The earlier three fixes on `763a0c07` are already on main.

The slow-binary-output fixture still inferred a live foreground process from slow commits: after observing its first
batch it issued another control operation and asserted `running`, although natural exit could race that roundtrip.
The revised fixture emits the same 2 MiB, then waits for stdin EOF. It waits for every byte's committed batch record,
performs the control probe while the shell is held, and explicitly releases EOF. Natural exit, exact output and
batching assertions remain; no deadline or drain budget increases. Focused interrupt/background/output checks are
pending. This does not establish the cause of every historical E3 `failed` shell or real-user failure frequency.

### #260 initial focused results

On macOS arm64, all six turn-interruption tests, background-read isolation and the revised slow-DB binary output
fixture passed. The slow fixture completed in 0.50 s with every byte committed before the control liveness assertion;
this is not an unmodified-baseline run (the slot acquired after the fixture edit). The historical E3-only failed
shells were not reproduced by these eight cases, and no product defect or drain-deadline cause is inferred from
those passes. TUI/nested-owner targeted checks and repeated output-fixture runs are pending. The GC budget
measurement is also a default test and still needs separate focused verification; it was not part of these eight
initial cases.

The GC budget fixture now establishes foreground participation with a one-shot sent after its first committed
write, before measuring concurrent GC. The unchanged completion/deferral assertions and deadline still need the
focused GC run; task-spawn order is no longer used as proof of participation.

### #260 remaining named-path results

The TUI source-order/cancellation case passed (0.65 s). The nested-parent test passed every run/shell/owner/owner-kill
mode (5.00 s total), with one side effect, no replayed tool execution and zero live processes afterward. The revised
slow-output case passed three further runs (0.45/0.55/0.44 s). Check-tests and strict all-target clippy passed. Python
206 tests, language/record audits and layout/watchdog checks passed. These targeted local passes do not reproduce
historical E3 failures or constitute a saturation experiment; the GC focused check and fresh full CI remain pending.

### #260 deterministic ordering evidence and GC result

An isolated counterfactual removes the stdin hold and waits for the real natural-exit event before issuing the
control probe: the old liveness assertion fails with `exited` versus `running` (0.37 s). This forces a legal delayed
observer schedule without sleeping, proving the fixture premise invalid; it is not a reproduction of the historical
E3 `failed` terminal state. Restoring the event-gated source byte-for-byte passes (0.66 s). No counterfactual mode is
committed. The GC focused case passes with 2772 steps, 30 deferrals, 40001 scanned candidates and 308 concurrent
writes in 11.18 s. Deadlines, drain limits and assertions are unchanged. Fresh full CI remains the handoff gate.

### #260 W8 P2 correction (validation pending)

The first handshake revision weakened the responsiveness assertion by waiting for all output before probing.
Restore the probe after the first committed batch. The producer emits stdout, waits for an explicit stdin line,
and only then emits stderr; thus at least half the 2 MiB is still unavailable until the probe succeeds. Assert the
Thread-create response and positive/incomplete committed byte count before releasing the line and EOF. Do not assert
shell state at probe time: running/exited are both legal observer orderings. Exact output and final natural exit
remain mandatory. No sleep or increased deadline establishes this ordering; watchdogs only bound a broken test.

The corrected intermediate-output probe passed three focused runs and strict all-target clippy on macOS arm64.
The separate pre-correction full integration run passed 1343 cases with 19 ignored; it is not evidence for P2.
Language and append-only record audits pass. Fresh corrected-tip full CI remains required.
## #273 branch-relative usage and kind (verification pending)
## #273 branch-relative usage and kind (local verification complete; CI pending)

Acceptance targets: time lower bound and `--since-node` totals match; node and time selectors are mutually exclusive; wrong-path/deleted nodes are rejected; `until` remains exclusive; grouped and ungrouped totals share the resolved node time. Plan/steps pin exactly one indexed node lookup and no extra aggregate statements or candidate scan, with an explicit per-query VM step bound. Real `thread.fork` and `thread.rewind` branches report their recorded kinds; migrated/legacy rows remain `unknown`; kind is never inferred. Protocol schema drift check, CLI and Agent Guide examples must be current. Locally verified on this worktree: `cargo check --locked --tests`; focused query-plan/step-count, branch-kind, migration upgrade/integrity, fork/rewind, usage path/group/until, protocol selector, CLI conflict and exported-schema regressions; `cargo fmt --all`; language inventory; `git diff --check`; and test-layout check. Exact-tip default/all-OS CI pending.
## Live reasoning activity on events.wait (#275)

- [x] Clock and runtime regressions cover attempt start, elapsed, absent unknown byte count, cumulative UTF-8 reasoning bytes, thread filtering, status transitions, end hint and guard cleanup; live metadata contains no text field.
- [x] Activity is opt-in with `include_reasoning_activity`, independent of live model text; it shares the existing 16-attempt bound and attempt end advances the ordinary Thread change hint.
- [x] Paged activity snapshots contain no attempt state whose latest sequence exceeds that page cursor; tests page across attempt start and end.
- [x] Protocol 4 capability and Agent Guide are synchronized; read-only language audit scanned 417 files (1,376 pending literals, 1,840 localized and 1,671 test/log/serde literals); no source-language inventory change was needed.
- [ ] Exact-tip focused tests and standard/all-OS CI are green on the pushed tip.

### #276 independent Runs: incremental evidence (work in progress)

Stage-1 inventory and the seven simplification decisions are posted on issue #276. The branch is not ready for
handoff until corrected-tip normal and all-OS CI pass, and it must not land before v0.11.0.

- Storage: 25 focused tests pass, including fresh/upgrade schema identity, removal of the Run-owner column/index/
  cycle triggers, retained active-Run uniqueness and Thread DAG checks, and a synthetic v37→v38 upgrade with two
  reopens preserving Run/Turn IDs, shell ownership, actual pending expected-reply receipt metadata and FK validity.
- Shell/wait read model: all 15 focused tests pass after removing child rows/index probes/counts; shell ownership,
  output timing, wait scope and bounded SQL assertions remain. No performance gain is inferred from fewer queries.
- Wait observations: 19/20 initially pass; one transient-recovery cursor regression exposed the old child-event
  index/query name. The current correction uses local recovery events and migrates the event-kind index; rerun
  is pending. Self/ancestor/composed observations no longer reject cycles and retain normal timeout/cancellation.
- Python: 206 tests pass before the final schema artifact refresh. Language classifications are individually
  re-reviewed for changed shell/Watch source arms; six removed child literals lose their obsolete decisions.

Explicit RunEnded/TurnCompleted observation and bounded interrupted-wait records remain general inspection tools;
they are not the child delegation lifecycle. Reply duties use one recipient-tagged list. A Run owns shells only,
and Thread parentage remains organizational. New native shell/HTTP independence tests and completed-sender reply
admission are implemented but still await focused validation. The nested OS-owner cleanup cases are shell ownership
and intentionally unchanged. No real provider or user database is used.

### #276 Claude review: synthetic migration comparison

Command: `python3 scripts/dev/measure-run-owner-migration.py --base dc98c52cb3 --output /tmp/276-migration-comparison.json`.
Measured on macOS 26.3.1 arm64, Python 3.12.7 / SQLite 3.51.0, using identical copies of a synthetic schema-37 DB.
The DB contains exactly 1,000,000 completed Runs, one Thread, a star-shaped owner relation, and 512 separate 1 MiB
unrelated padding rows. Seed size: 797,499,392 bytes. Actual user Run counts and data distribution are unknown;
this fixture is not a claim to approximate a user's database. Setup/copy time is excluded from migration timing.

Both methods first remove the owner cycle triggers and owner index. `ALTER TABLE run DROP COLUMN owner_run_id`
fails after 1.2466110000386834 seconds: `error in table run after drop column: no such column: owner_run_id`.
The remaining table-level owner self-check prevents this method; failure time is not a successful migration time.
The table rebuild succeeds in 12.380933917011134 seconds, preserves all 1,000,000 Runs, and reports zero FK
violations. Result DB size: 869,429,248 bytes. The two non-owner Run indexes are recreated; owner indexes/triggers
are not. The rebuild is the valid minimal method among these two tested alternatives without writable-schema hacks,
payload rewriting or one-off compatibility machinery. Timings are observations on this synthetic Python/SQLite
environment, not predictions for real user databases or evidence for Rust's bundled SQLite performance.

The existing Rust synthetic upgrade regression verifies shell/Turn IDs and pending reply receipts over two reopens;
new schema/index and direct-self-wait changes still require the final focused checks and CI. Backup belongs to binary
replacement operations, not a new migration shim. A stopped preliminary fixture setup did not produce a measurement;
only the completed star-shaped fixture run supplies the numbers above.

### #276 reviewed implementation validation update

After rebasing onto main `0ac5087af2`, #275 already occupies protocol 4. The breaking #276 wire therefore uses
protocol **5**, retaining `events.reasoning_activity`; #280 comment 6722194384 supersedes the earlier v4 proposal.
The regenerated schema and 34 protocol tests pass. Strict all-target Clippy (`-D warnings`) passes. The injected
migration-38 failure regression passes, showing rollback and restored FK checking. The large-DB measurement above
covers the Run-DDL method only, not seed/copy work or all event-index work in migration 38.

Focused evidence: 20 wait tests, 9 reply integration tests (pending through recovery then explicit Run retry and
same-request reply), 4 independent-runtime tests with real child/grandchild shell PIDs, 4 shell-notice tests, and
34 work-panel tests pass. A native HTTP test covers replyless normal completion (including the retained one-time
reminder), explicit stop, and cancellation after the requesting Run completes; each outcome reaches a new requesting
Run's model input through normal delivery. Terminal `failed` is covered by the shared terminal helper's synthetic
DB test, not a real provider failure: retry exhaustion remains recoverable and must not be mislabeled terminal.
The actual final-SHA CI evidence will be reported separately; these focused passes do not claim a full-suite pass.

Correction to the preceding incremental count: the focused protocol suite contains **33** tests, not 34. All 33
passed against the regenerated version-5 artifact. The latest migration fixture repair also brings storage to
25/25, including legacy recovery event/index conversion and pending reply preservation over two reopens.

### #276 post-review limited count observation and FK rationale

Claude review comment 6723108515 authorizes only a read-only count observation. A previously explicitly approved DB
location was verified from the private task memo; it was opened once with `mode=ro`, timeout zero, a two-second
progress-handler ceiling and one short read transaction. Only three COUNTs were executed, without PRAGMA changes,
owner operations, copying or reading payload/settings/conversation content. Observed counts: **3,303 Runs**, **22,537
events**, **49 child_recovery_wait events**. No private path or identifiers are published. These supersede the earlier
unknown-count statement, not its honest historical measurement scope. The matched synthetic fixture reproduces these
three counts only, not real content/distributions or whole-user-DB byte size.

The event-kind UPDATE now runs before dropping `wait_recovery_thread`. Synthetic EXPLAIN reports `SCAN event USING
INDEX wait_recovery_thread` over the 49-row partial index, not the complete event table; the post-migration predicate
lookup reports `SEARCH event USING INDEX wait_recovery_thread (<expr>=?)`. The migration preserves IDs/payloads.

SQLite's documented generalized ALTER TABLE procedure (https://sqlite.org/lang_altertable.html, section 7) disables
FK enforcement before starting the transaction, rebuilds the table, runs foreign_key_check, commits, then reenables
FK enforcement. https://sqlite.org/foreignkeys.html states toggling enforcement inside a transaction is a no-op.
https://sqlite.org/pragma.html#pragma_foreign_key_check defines an explicit integrity inspection: it reports rows
violating foreign keys independently of whether mutation-time enforcement is enabled. OFF is therefore not a claim
of integrity and not a substitute for that check. `src/storage/migrate.rs::run` disables before BEGIN, executes the
DDL/copy and foreign_key_check inside the transaction, rejects any returned violation, commits only on success, then
restores FK enforcement on both success and error. Transaction drop rolls back on error before restoration.
`failed_run_rebuild_rolls_back_and_restores_foreign_keys` injects a DDL failure; the schema-38 upgrade fixture preserves
actual shell/Turn references and pending receipt IDs over two reopens. These fixtures support, rather than replace,
the official transaction/enforcement rationale. No one-off backup shim or writable-schema modification is used.

Matched-count synthetic measurement (same macOS/Python/SQLite environment as the earlier comparison): 3,303 Runs,
22,537 events with 49 legacy recovery events; seed 3,596,288 bytes, after rebuild 3,833,856 bytes. Run-DDL-only rebuild:
**0.01050916698295623 seconds**, 3,303 copied rows. Full migration-38 SQL transaction including event conversion,
indexes and version metadata: **0.011683542048558593 seconds**, legacy recovery 49→0 and local recovery 0→49,
22,488 unrelated events unchanged, FK violations zero. DROP COLUMN failed after 0.004264333052560687 seconds for the
same owner CHECK constraint. This successful timing excludes seed/copy setup and the separately reported FK query;
it is not a measurement of application startup/integrity scans or real DB performance. These small synthetic rows
match the authorized counts only; no claim is made about real payload sizes or distributions.
## #279 saved attempt response references — pending verification

- Separate #279 branch/worktree based on current `origin/main`; #278 remains untouched.
- Added an ordered, item-level `response_nodes` projection for durable attempt WorkItems from existing `output_item`→`assistant_response` nodes. Repeated node references preserve distinct output items; 64 eligible refs and 256 examined candidate rows are capped; `response_nodes_truncated` means an unexamined candidate or eligible overflow may remain, including when the published list is empty. There is no nested continuation.
- `end_message_node_id` remains final-Turn-only. No schema table, migration, worker, or adapter added. Protocol remains v4 because `status` was an opaque result and request/event contracts are unchanged.
- Synthetic tests cover commentary and final nodes, duplicate output items sharing a node, null and no-row results, eligible tails after 256 noneligible candidates, all-noneligible exact/overflow boundaries, VM-step counts before/after 100k extra rows, selected-path readback eligibility, the composite-key query plan, status projection, and durable change-clock cursor advancement.
- No live owner or billing APIs are used. Re-run review, light checks, push, and both CI matrices on the repaired SHA; the earlier e39c658 CI is not evidence for this P1 repair.

Post-W8 boundedness evidence: `bounded_terminal_sweeps_resume_all_senders_without_cross_run_scans_or_duplicates`
passes for completed/stopped/failed with 261 applied requests, two senders and 4,096 unrelated pending receipts on
other Runs of the same target. Each sweep examines at most 128 candidates, survives rollback and cursor loss on DB
reopen, settles all 261 exactly once, retains all unrelated held duties, and verifies indexed seek/no-sort plans and
less than 2,500 SQLite VM steps for each candidate-selection query. The fixed test pass budget is not a runtime cap.
`startup_maintenance_settles_terminal_reply_backlog_beyond_one_batch` starts a disposable Control with 261 saved
terminal requests and no run-ended signal; existing startup maintenance settles all requests and issues real local
mock HTTP input containing the outcome for each tested terminal state. The real user owner is not used or restarted.
Explicit FK-OFF detection, rollback/restoration and the legacy partial-index migration regression also pass. These
focused results precede the new final-SHA CI; the older 6cad05f0 CI is not evidence for the correction.
### #262 per-recipient reply-duty admission cap (validation in progress)

- The single limit constant is 16. Named and Thread-directed asks share one
  write-transaction guard; the query reads no more than 17 pending indexed rows.
- The 17th ask must return typed `reply_limit` with `limit` and `current_count`.
  The hint advises withdrawing a request you sent or waiting for a reply. A
  committed reply or cancellation must allow a subsequent ask. Ordinary sends
  do not create duties. Nothing deletes old over-limit data.
- Legacy reading must cap per-Thread aggregate samples and use the human partial
  index for candidate seeks with a receipt-sequence watermark. The EXPLAIN and
  5,000-Thread/off-page exclusion test must show bounded VM steps; a separate
  1,000-receipt same-Thread fixture verifies legacy over-limit readability and
  the per-Thread `LIMIT 17` plan.
- `count_saturated` is removed from implementation, schema and guidance. Protocol
  schema, error catalog, Agent Guide and CLI guidance describe the same 16 limit
  and recovery action.
- Synthetic fixtures only; no real database, provider or paid API is used. IPC client
  behavior and non-host OS local execution are not dynamically tested; exact-tip
  normal and all-OS CI remain the cross-platform gate.

### #262 CI fixture repair (2026-11-09, verification pending)

The 38fe69b standard run 42522587870 failed in tests; it is not a green gate.
Its logs exposed independent RAG-schema SQL contamination, invalid conversation
schema downgrade DDL, a removed baseline migration-37 additive-column guard,
and fixtures still assuming admission 128 or single-pass history completion.
Repairs retain admission 16, summary 17+/exact=false, synchronous deletion 16,
and durable receipt batches 128. The shared test-only history observer calls
successive bounded passes; rollback, row-bound and retained-body assertions
remain enabled. Pending-root fixtures now target live recipients; the existing
large deleted-recipient restart test checks eventual terminalization separately.

Local macOS synthetic fixtures (no live owner/provider): startup migrations,
activity migrations, RAG lock/ingest, owner preparation, retained-event upgrade,
client dispatch, F8 attachment projection, and schema14/15 upgrades pass.
Integration storage (24), hot-query migrations (6), reply (9), history GC (35,
plus one pre-existing manual measurement ignored), prune (13), and RAG store
(25) pass. Python policy/unit tests: 206 pass. The final focused run and exact-SHA
normal/all-OS CI remain required; these results do not qualify another SHA.

Full-branch language metadata audit against origin/main 292ccca (distinct from
reviewing only the 34-record follow-up): 495 changed records, all in #262-touched
sources: src/operations.rs 334 (including two new Awaiting label/help records),
src/ui/operations.rs 127, src/ui/threads.rs 34. All 493 existing categories are
unchanged; no records are removed. Outside the 34 explicitly re-reviewed Thread
rendering records, existing reasons are byte-identical. Every changed source
fingerprint matches the current scanner inventory. The two new labels have
matching En/Ja field-label/help arms. Thus the 1,064-line manifest diff is scoped
source-token pin maintenance, not an unrelated category rollback. The prior
34-record approval alone was not evidence for this full-branch comparison.

### #262 TUI Awaiting form follow-up

Independent review identified that the Thread-list catalogue/CLI exposed
`awaiting=human`, but the hand-written TUI form always sent None. The form now
uses the existing bilingual Awaiting field metadata and blank/human choices,
and passes the selected value through existing protocol validation. The focused
bilingual test checks blank=None, human=Some("human"), and rejection of an
invalid value. No new filter semantics, enum or admission-limit change is made.
Re-reviewed 127 existing src/ui/operations.rs labels: only their enclosing
source-token pin changes; all reasons and categories are preserved and the
English/Japanese label/help paths remain unchanged. Final exact-tip CI and
independent review are required again; 35103a6c CI does not qualify this change.

The 456e3060 normal run 42524524619 failed exactly one library test: strict
owner-form coverage found the Awaiting form key missing from metadata_id.
The follow-up binds that key to FieldId::Awaiting and uses the existing shared
Japanese label. The bilingual regression now also checks selected help metadata
and equality with the catalogue label in each language. The strict coverage
assertion remains unchanged. All integration/termination/crash-recovery targets
in that failed normal run passed; they do not make the entire run successful.
A new exact-SHA pair of CI runs and independent review are still required.

Synthetic schema 32-to-37 SQL migration: 3.683 ms in one in-memory run on macOS arm64 with SQLite 3.51.0 (two Threads, one node). This excludes binary startup and is not a production-scale estimate. Ledger and original columns were checked.

### v0.11.0 synthetic schema 32-to-38

A two-Thread, one-node in-memory fixture applied migrations 33-38 in 5.101 ms on macOS arm64, SQLite 3.51.0 (one run); migration ledger, retained columns and new indexes were checked. This excludes binary startup and is not a production-sized upgrade.
### #276 schema-39 follow-up after #262

Main `65dc4574` lands #262 as schema 38 (`0038_human_reply_pending`). #276 now follows it as schema **39**
(`0039_independent_runs`), retaining protocol **5** as directed. The SQL body is unchanged except version/name
metadata: Run rebuild, event UPDATE before old partial-index DROP, and `receipt_reply_run_pending` remain intact.
FK-disable/restore selection and the synthetic upgrade/rollback fixtures now target 38->39. Main's human pending
index, reply-limit behavior, count exactness and oldest timestamp are retained; these are upstream integration,
not invented changes to terminal continuation. The unified reply list and removed Run ownership fields remain.

The schema-38 evidence earlier in this record is historical, not validation of schema 39. A fresh synthetic run
uses base `65dc4574`, the previously authorized counts 3303/22537/49, and no new user DB reads. Environment remains
macOS 26.3.1 arm64 / Python 3.12.7 / SQLite 3.51.0. Seed: 3,600,384 bytes. Run-DDL-only rebuild:
0.018501916085369885 seconds, 3303 copied rows; full migration-39 SQL transaction: 0.03841533395461738 seconds,
3353 changed rows; result: 3,837,952 bytes, FK violations zero. Legacy recovery 49->0, local recovery 0->49,
unrelated events 22488 unchanged. DROP COLUMN fails on the existing owner CHECK after 0.0073168749222531915 seconds.
Old partial-index UPDATE plan and new recovery lookup plan remain indexed. Timing excludes fixture setup/copy and
separate FK checks, is not application startup or real-user DB timing, and matches counts only, not distributions.
Fresh final-SHA focused validation, normal/all-OS CI and W8 delta review are required separately.

### Correction: schema-39 FK check timing

The earlier statement that the pre-correction runner checked foreign keys inside its migration transaction was
incorrect. Through `dd88933623`, it committed the rebuild, restored enforcement, and only then ran the existing
startup pending-Full integrity check. That postcommit check did not prove commit rejection or rollback on an FK
violation; the previous failure fixture proved only DDL-error rollback and restoration. No claim of precommit
violation rejection should be inferred from those earlier passing tests or reports.

Following explicit Claude approval, migration 39 now calls the existing FK integrity check before transaction
commit. An outer restoration guard disables enforcement before BEGIN and reenables it only after the callback's
transaction has committed or rolled back, including panic unwinding. Other migrations and the existing postcommit
startup Full check remain unchanged. New synthetic tests require a genuine FK-violation error to leave the old
Run schema/index, version 38, absent ledger-39 entry and saved rows intact with enforcement ON; a separate panic
fixture requires rollback of a changed witness row and enforcement ON. Normal 38->39 and DDL-error checks remain.
These tests use disposable synthetic connections only; no further real DB access is involved.

### Final train follow-up: cache window and migration startup expectations

Base `9a63ad76972d01c7e50644345a33d7b80da94a2a`: the cache-window failure was the fixture's stale schema-38
assertion, not the comparison SQL. The production path still uses the shared bounded 33-turn completed-attempt CTE,
selects the current attempt and predecessor from that same window, and does not fall back after a missing entry.
Only the asserted schema version changes to 39; every existing window, coverage, missing-entry and VM-bound assertion
remains. Both cache comparison tests pass on the dedicated follow-up branch.

The startup failure is not just a 38->39 expectation bump: the approved migration-39 precommit FK check now rolls
back migration 39 for the synthetic orphan, so the failed upgrade correctly remains at schema 38 rather than the
latest schema 39. The fixture now requires pending Full metadata, a failing explicit Full check, preserved orphan
content, absent ledger 39 and another failed reopen retaining pending Full. Only after deleting the synthetic orphan
does the upgrade reach schema 39 and clear pending metadata. All four active migration-startup tests pass; the
manual snapshot benchmark remains ignored. No production cache, migration or integrity code changes are necessary.
Focused tests and `cargo fmt --all -- --check` pass through the shared Rust slot; language inventory passes with the
19 pre-existing pending entries unchanged. These are component results, not final-train all-OS evidence.
### #262/#276 Train: Transactional Reopen Evidence

Base `9a63ad76972d01c7e50644345a33d7b80da94a2a`. The earlier owner-reopen
fixture treated a post-shutdown outcome count as the synchronous deletion count.
Maintenance was already running and could commit additional GC transactions
before shutdown drained it. This is a stale observation boundary, not proof of
a 129-row deletion transaction. #276 does not remove shutdown's all-live-Run
sweep (`state::finish_drained_shutdown`); that prior hypothesis is corrected.
`reply::outcome_tx` can create a new independent Run for a live sender Thread,
so stopping the original Run does not suppress later outcomes.

The replacement fixture invokes real Store deletion before maintenance starts,
audits receipt transitions inside their write transactions, and injects failures
after partial synchronous and GC outcome insertion to check atomic rollback.
It records GC candidate/terminalization counts at each durable receipt-cursor
commit, requiring synchronous 16 and each GC batch at most 128. After committing
128 GC candidates (112 new outcomes), it closes the owner with one target still
pending, reopens, and uses the normal maintenance worker to finish the same job.
All 129 message IDs must have a unique correct event and one committed delivery
insertion to the sender Thread, including a new independent Run after reopen.
Seven unrelated pending receipts and all seven source bodies must survive.

Delivery insertion is audited transactionally: existing event retention may
legitimately delete pending delivery rows of stopped Runs. Requiring those rows
to exist forever would introduce another timing-dependent assertion. Actual
retained event payloads and recipient Thread/Run identities are still checked;
this is not a claim that an unavailable synthetic model consumed notifications.
No production, wire, migration or cap change is made. Exact focused/fmt/language
results accompany the component commit; this component does not run CI or push.

Observed focused audit: synchronous 16; GC committed (candidates, new terminals)
`[(128,112),(128,0),(8,1)]`. Reopen restarts conservative marking and re-examines
the prefix without duplicating outcomes. All 129 terminal transitions are unique,
each has one correct event/delivery insertion, and seven unrelated receipts and
bodies survive. Both injected partial failures roll back. The original sender
Run is stopped; the final post-reopen outcome targets a new independent Run.

## #282 Explicit Interactive Stdin

The pre-change synthetic regression
`default_closed_stdin_rejects_write_without_reopening_the_pipe` failed because
closed stdin returned an `Ok` write result with zero bytes and `status: closed`.
The new admission behavior returns `invalid_state` for closed writes and repeated
EOF, with default-closed/explicit-interactive guidance. Internal saved EOF intent
reapplication remains idempotent across handle registration; stop and partial
write outcomes retain their existing behavior. No protocol version or schema
change is introduced. This is an intentional pre-1.0 success-semantics change.

Local macOS validation: `cargo check --tests --locked`, shell integration suite
19 passed / 1 existing ignored, retransmission/terminal EOF integration 1 passed,
and shell lifecycle unit tests 9 passed. These are synthetic subprocess/mock
provider fixtures, not user stores or real-provider tests. Windows-specific
initial-input/default-EOF and repeated-EOF rejection tests were added but not
executed locally. An external IPC client source at `ba265c4771c824bb2b65c5f76dca912320cf4f10`
was searched for shell EOF/write and `Closed` success dependencies; none were
found in its tracked source/tests/scripts. Local `rg` was unavailable, so this
search used `git grep`. Cross-OS CI remains an integration gate.
## #284 selected request-history diagnostics (WIP)

Synthetic-only implementation; no private owner, history, or database was read.
Initial diagnostic matrix and existing strict-validator evidence are inherited
from the diagnosis author, not rerun as a private-incident reproduction. Local
new-contract red failed because the old failure had no structured details;
initial compile/path errors are retained separately and are not semantic red.
Fresh macOS aarch64 rust-slot checks: cargo check --tests passes. The 20-case
synthetic history matrix passes (one test, 2.31 s), including CLI details/hints,
SQLite distinction, byte-identical DB, independent compare prefixes and stale
prefix uncertainty. Existing strict ordering/replay negatives pass 2/2; new
unrelated-domain/SQLite error-boundary tests pass 2/2. Initial SQLite-failure
fixture construction hit a foreign-key constraint; deleting its synthetic calls
before dropping the synthetic table fixes the fixture, not product acceptance.
Layout/watchdog and diff checks pass. Language inventory exactly matches the
public base (including 1376 existing pending entries); --check therefore remains
nonzero and is not reported as a new language regression or a zero-pending pass.
No classifications, protocol schema, migration, model provider or runtime owner
are changed. Final format/check and strict Clippy (--locked --lib --tests --
-D warnings) pass on the author source. Independent review of product commit
13c7b0923cb407badc347e8d7d031b73be5a73fb approves the component with no new
P1/P2/privacy blocker: the reviewer independently ran the 20-case matrix (one
integration test), strict ordering tests 2/2 and error-boundary tests 2/2. Its
initial nonexistent test-target invocation failed before running product tests;
that failure is retained separately, not counted as green. Full suite/OS and
latest-base integration remain untested. This component does not contain the
later #286 normalization fix. No push or workflow dispatch is performed here.
### #287 Explicit Retry Acceptance And Outcome Guidance

Scope: existing CLI help/Guide and owner-free synthetic acceptance tests only.
Retry/resume acceptance remains machine JSON with existing Run/Turn IDs, not a
successful model answer. No response/exit-code/wire/migration change, new wait
flag, automatic observer, retry, resend or provider call is introduced.

The Guide follows the acknowledgement's exact Turn through `turn_completed`
snapshot state and `turn get` recovery reason/end message. It documents a
pre-retry durable cursor for repeated same-reason recovery, exact Run/Turn
filtering for independent Runs, unknown post-hoc/expired epochs, bounded held
input progress without an attempt, and saved-operation replay versus a new unit.
The synthetic fixture calls the real retry/recovery/public readback helpers;
success/stop facts are synthetic SQL, not end-to-end provider execution. Failure
is committed before observation, including one recovery with no attempt row.
An unrelated independent Run and a deleted cursor anchor test non-inference.
A separate real Store test exercises 129 held inputs, the 128-row admission unit,
same-operation receipt replay and a new explicit unit, without starting an owner.

Focused test counts, formatter/lint and language results are reported with the
exact component SHA. Full suite/3-OS CI are left to the final integration gate;
no real owner, ask, history body, model API or paid operation is used here.
### #289 Existing Held-Message Inspection Guidance

Base ff18f32640f0b41f042f034f4b1a3936a9abe92d. Help/Guide now point to the
ALREADY PUBLIC `message get` `context.hold_reason` and `history get --node` body
reader. The earlier diagnosis checked only top-level fields and incorrectly
reported the reason unavailable; this correction requires no new DTO field.
Held reason is not receipt termination, selected-path admission or proof of
body loss. The actual private incident remains unknown; rewind causality is not
asserted. Manual fresh resend can duplicate instructions on explicit resume.
No repair/resend, sender notice, automatic recovery or output-shape change is
introduced. The original #284/#289 diagnosis worktrees remain untouched.

Synthetic typed regression checks saved nested context and retained public body,
unchanged payload/receipt/path/event facts, without owner startup or tool/model
execution. CLI help regression checks both read commands and the duplicate-risk
warning. Exact test counts/fmt/language results accompany the component commit;
full suite and CI remain integration gates, not claimed local evidence.
## v0.11.1 version preparation (2026-11-09)

Scope: package/lock 0.11.1 and release records on reviewed #286 source
`ff18f32640f0b41f042f034f4b1a3936a9abe92d`; no additional product change.
The four-column [release draft](../development/release-v0.11.1-draft.md) separates
source implementation from unverified final-SHA execution. Version/lock and local
Markdown consistency checks are preparation evidence only, not Rust execution.
Ordinary three-OS CI, exact-main candidate build/checksums and upgrade from public
v0.11.0 remain pending. The upgrade helper now explicitly accepts old-version 0.11.0/schema 39 while
retaining its 0.10.0 default. Parser/source acceptance is distinct from the pending
public-binary execution.
No installed binary, actual owner/user data or paid provider is touched by this task.

### #283: confirmed stdin observations (component, not final train)

The work starts from #282 exact `7299e56784054f8b14404d12b0940ed352eadcbe` (source gate and limited independent
execution accepted separately). Its public closed-write/repeated-EOF rejection and private registration replay are
retained. #283 is a separate delta; neither Windows-native execution nor final all-OS validation follows from that
#282 acceptance. The release/hotfix branch does not include this work.

The owner's existing bounded shell-event channel transports pipe observations in pipe-lock order. A slot is reserved
before a write/EOF side effect. Facts are published before unlocking, but persistence acknowledgements are awaited
only after releasing the pipe lock. Normal write/EOF replies wait for commit; private registration reapplication
queues its fact without awaiting a collector that has not started. Initial input reserves a slot before writing and
publishes its confirmed result before initial-task completion. The collector retains output permits through the
mixed batch transaction, acknowledges after commit, drains facts before terminal completion, and records closed in
the completion transaction. No new worker/table/column is introduced.

Only nonempty Complete writes, including initial input, carry their actual actor completion timestamp. Empty writes,
EOF, partial/time-out and failed writes do not replace the last successful time. Saved `stdin_state` remains the
admission reservation; confirmed `shell_json.stdin_open` is distinct. Confirmed false is sticky, terminal rows are
closed, and old live rows without saved observations remain unknown. Observations never claim the child is reading.

Synthetic focused evidence covers initial-success preservation through terminal completion; real temporary-pipe
write/EOF acknowledgements, unlocked pipe during database waits, private nonblocking replay and strict public EOF;
get/status equality and timestamp stability; real frozen old decoder tolerance and new-record missing-field nulls.
The prior incomplete-output test required a fixture correction: it deliberately blocks the DB, so its write is now
spawned and awaited only after DB release. Its process-success/incomplete-output and cancellation-of-later-side-effect
assertions remain unchanged. An initial synchronous-write fixture hung waiting for the new acknowledgement; that
run was stopped and is not counted as passing evidence. The corrected collector tests pass (9, one existing ignored).
Additional full-channel/no-side-effect and failed-persistence acknowledgement tests and generated schema checks are
tracked separately; component results do not substitute for final exact-SHA independent review or all-OS CI.

Latest fact-focused run passes 12 tests, including the full-capacity channel preventing a native write side effect,
a real write fact surviving backpressure, and a failed persistence acknowledgement returning an error rather than
success. Locked `cargo check --tests` and format check pass; the task binary was copied in the build slot and used
to regenerate the protocol schema (only the two nullable observation fields). Language inventory passes with the
19 existing pending entries unchanged. Platform evidence remains local Unix only.

Review correction: the original pre-write channel-capacity reservation had no deadline/cancellation selection.
A bounded channel alone bounded memory, not waiting time. The corrected handle reservation selects stop/finished
and the configured write timeout before any pipe side effect. A full-channel synthetic test separately exercises
all three exits, verifies the pipe lock is released, observes no native input byte and no fabricated write fact.
Post-write acknowledgement remains a distinct persistence barrier; its pending/error result is never converted to
successful completion merely because the process has stopped. The new local stdin-focused run passes 13 tests;
locked test check and format check pass. These results do not clear independent-review or Windows/all-OS gates.

## #278 typed operation results — in progress

- Current base: protocol-v5 `ff18f32640f0b41f042f034f4b1a3936a9abe92d`; branch `issue-278/typed-results-rebased`. Old dirty WT and hash-verified private patch backup are preserved unchanged.
- Type current `status` (activity + memory modes), `shell.list`, `usage.get`, and `config.get` wire shapes without changing operation order/names, version, runtime, shell.write behavior, `thread.get` or `history.window`. `status` union discriminates by required structural fields and rejects ambiguous shapes instead of lossy untagged trial order.
- Test both actual status modes roundtrip, null/omitted fields, additive unknown fields, pre-#283 shell results, dynamic config values, provider usage details, and all four typed result operation schemas. Config/provider/group-key-dependent leaves remain open. No #283 stdin fields, #279 readback claims, or #286/release content are included.
- Post-`ad0ad5a7` compatibility delta: `StatusReply` retains typed structured-object fields plus flattened extras and raw JSON fallback for unusual persisted non-object values. `WorkItem.reply` is presence-aware: absent→omitted, wire null→null, object/raw→value; SQL-null is filtered by the existing projection and stays omitted. The synthetic fixture checks all three cases plus DB projection omission.
- Validation on nested-Option source: `cargo check --locked --tests` and fmt check passed (shell `17cd1aa4-de31-49f6-b47f-50d2a58d2c03`); raw status union 1/1 and DB projection 1/1 (shell `4f8b0f27-b663-4982-be89-c9c6dd326fc6`). Latest schema regenerated from Rust; protocol suite 41/41 including exact golden plus DB projection 1/1 (shell `b23e89fb-683f-43a5-be70-61346015ce8d`). S6 archive e73 evidence 36 protocol +1 DB belongs only to old e73 and is not transferred to the new null-preserving delta. Remaining gates: S6 review of exact new SHA, current-main rebase/privacy and delegated push/all-OS CI.

### #278/#283 actual typed-field composition

Compose accepted #283 `641ccdd9f4d9fdb34fff7c9e5838a03cf6b45bc1` and accepted #278
`d43e45e09d5174c981d63cee2a7b09d8c1a00ff2` without rewriting either source ref. Existing ShellDetails and WorkItem
fields survive the merge; ShellListItem explicitly declares the same default-null `stdin_open` and
`stdin_last_write_at` instead of leaving them in flattened unknown extras. Saved get/list/status projections and the
five canonical observation batches remain. The d43 fixtures now assert these known Option fields, while their
encoded-wire assertions and unknown-extension preservation remain unchanged. Pre-283 missing fields decode to
None and serialize as null, with both frozen old record decoders and the current typed list tested.

Local focused evidence: locked test check passes; stdin-focused 14 and work-status 15 pass; protocol 36 pass,
including generated-schema drift, typed status absent/null preservation and wire modes; compatibility 3 pass.
Schema export uses the copied binary built in the same Rust slot. After external owner replacement interrupted a
later command, its stopped/group-cleanup state was verified and only unfinished decoder/lint steps were resumed.
Strict all-target Clippy and format check pass. Limited lint annotations keep the existing unboxed Rust enum API
and explicit IoSession parameters rather than introducing unrelated runtime or wire changes. Actual main 8a87
composition, independent cross-review, Windows native and final all-OS CI remain separate gates. No CI is started.
### #285 model sender identity: component acceptance

Base public main `ff18f32640f0b41f042f034f4b1a3936a9abe92d`. A synthetic red test first observed only the two
messages where the required path is message/identity-notice/message/identity-notice. The green implementation uses
canonical existing saved MessageSender records, leaves label and sender JSON unchanged, and appends a complete ID
line only for eligible model senders. Optional existing event payloads and identity text are assembled separately.
Identity-only nodes use the existing message/developer representation without event/delivery rows or event metadata.
The same canonical eligibility drives batch admission ordering and notice assembly. Invalid saved JSON is handled
as unknown instead of being SQL-parsed as an identity. No owner authentication, DTO or protocol field is changed.

The matrix covers model with/without label, human, external CLI, unknown, null, incomplete, empty ID, control-character
ID and valid legacy Origin, across plain/expect-reply/reply paths (30 scenarios). It verifies original commands,
excerpts, labels and event payloads; identity exclusion; lossless ID escaping; event-row counts; unchanged saved DTOs;
deduplication and FK consistency. The plain-model batch test verifies adjacent ordering, rollback, no fabricated
events/deliveries, existing message node kind and exact developer payload through the actual model replay conversion.
Separate malformed JSON/array/null/non-string cases remain unknown. Existing sender-receipt, human-history and
admission transaction tests remain required; a previous incorrectly qualified filter ran zero tests and is excluded.
The focused matrix previously passed eight tests plus check/fmt, and named sender/history regressions each passed.
The final fresh source validation and independent exact-SHA review are recorded separately; no full/all-OS result
is inferred from these local synthetic tests. No real owner or user data is used.

### Short-lived shell registration / saved EOF replay repair

The full-suite failure on 6ed is separate from its successful layout repair. A deterministic synthetic handle with
an already-closed pipe and an expired weak fact sender reproduced `IoFailed: stdin fact consumer unavailable`.
The initial attachment fixture passed locally before repair, so that timing-dependent success is not presented as
a reproduction. The cause is private registration replay reserving a new fact even though EOF is already applied.
Private replay now returns without another reservation only when the pipe is already closed. Public strict EOF
continues to reject closed stdin, public recorded EOF still waits for commit, and private replay of an open pipe
still closes it and publishes a closed fact without waiting for the collector. The weak sender remains weak to
avoid retaining a sender which would prevent event EOF. Initial/write success facts and terminal commit ordering
are unchanged. A replay does not fabricate a new successful-write timestamp or suppress a storage error.

Local focused evidence: deterministic red failed once with the exact error; repaired ack tests pass 5, lifecycle
11 (including spawn-registration stop/EOF), authenticated attachment replay 1, and collector 9 (one existing
ignored). Test check, format and complete layout/watchdog policy pass. Two mistyped filters matched zero tests and
are excluded. Separate selected retry and proactive fixtures verify the previously truncated large-output path;
the independent prefix digest and operation-schema causes remain W8/W9 deltas rather than being claimed fixed
here. Full suite, final composed exact and all-OS CI remain separate gates; no skips or timeout increases are used.

### #284 canonical prefix repair after train CI failure

The integrated train CI exposed a product regression: inspection formatted the
boolean tombstone as false/true while persisted PathWitness uses numeric 0/1.
The author matrix repeated the same wrong encoding, so its prior green result
did not establish compatibility with saved nonempty witnesses. Earlier review
approval is not a waiver of this defect. Both product readers now share the
existing numeric stamp encoder; the prefix guard is retained. The matrix fixture
uses independently numeric bytes. A new regression compares persisted witnesses
against independent expected bytes for both tombstone values, accepts unchanged
nonempty prefixes, and rejects rewritten revisions. New tests and format/check
have not been executed for this repair; no slot/full-suite/CI was requested.

### Combined 6ed full-suite root repairs

Starting from 6ed, compose the private already-closed EOF replay repair b68, cherry-pick only prefix fix
40b84d6ce8327e7720c0b694b3cf039daf0126da (not its old ancestors), then merge schema-oracle fix 3b8441b.
The prefix fixture needed formatting, a local binding retaining the loaded path before borrowing its witness,
and removal of two redundant borrows. No hash oracle, false/true case, revision-rewrite rejection or nonempty
path assertion was weakened. Its production stamp encoding is unchanged by these fixture corrections.

On the combined source, exact loader-prefix 1, ack 5, 63-operation schema 1, request-inspect 2, cache diagnostics 3,
retry 1, proactive large-output 1 and lifecycle 11 pass. The request-inspect set includes the active-incomplete and
settled-corrupt-group oracle. Both false and true saved tombstones use an independent numeric-stamp hash through
the actual loader. Test check, strict all-target Clippy, format and complete layout/watchdog policy pass. A binary
built and copied in the same slot exports a schema byte-identical to the committed golden. The first prefix fixture
compile failed with a temporary witness borrow; a later strict lint failed on redundant borrows. Those logs remain
separate from the corrected successful runs. Old 6ed full-suite/all-OS failures remain recorded; these focused local
results do not establish full-suite or all-OS success. Independent combined-exact review and CI remain separate gates.


## Core #299 Bounded Readable Reasoning

Authority: `docs/design/effective-spec.md`, Responses-only initial increment;
qualification matrix: `docs/development/issue-299-readable-reasoning-plan.md`.
Public `reasoning_text` has exact leaf identity, UTF-8 bounded text and explicit
text_complete. All provider_opaque stays marker-only; no Anthropic authority is
inferred from compaction or provider internals. Database schema 40 is unchanged.

Local fixed-source checkpoint 00868527001be32d06cdedca053eb95d4d94e526:
cargo check --tests PASS; history::items 13 PASS; history_window_items 9 PASS / 1 FAIL.
The failure was the newly authored schema assertion using $defs instead of this
public schema document's definitions field; all runtime/order/UTF-8/privacy and
response/source-budget assertions preceding it passed. The assertion is corrected
without weakening variant/text_complete requirements. Original logs are preserved:
/tmp/core299-fixed-{check,unit,window}.log. Renewed validation and CI follow on the
next exact commit; this is not a full-suite, live provider, installed or IPC client claim.

Earlier ab3/c39 editor scripts failed their exact-pattern assertion before items
write; their shell continued because set-e was absent. Original stderr/logs are
retained in .local/private-reports/core299-source-integrity (outside Git). The fmt
race hypothesis was withdrawn after direct shell stderr/HEAD comparison. Restore
was limited to owned changes, fmt completed alone, then source committed/hashed
before checking. Those mutable/failed runs are never counted as green evidence.

## Core #298 Structural Tool Descriptor Initial Increment

Adopted contract: effective-spec + issue-298-structural-tools-plan; S6 design
60c68ede and leader explicit saved-name/call-ID authority precede implementation.
Tool descriptors contain only exact bounded structural name/call ID and closed
availability. Result name is never inferred. Detail availability means verified
execution routing only, not retained output. No arguments/results/opaque text,
global call join, new reader, #274 rewrite or database migration is authorized.

Actual local evidence (synthetic saved producers only): /tmp/core298-second-*.log:
check PASS, history items14 PASS, window17 PASS, relations5 PASS, generated-schema
golden1 PASS. Actual compaction spill_payload control1 PASS in
/tmp/core298-exact-compaction.log; bounded spill1 PASS and list/window preservation1
PASS in /tmp/core298-exact-spill-v3.log and core298-exact-spill-window.log.
First window15 PASS/1 FAIL exposed spill legacy-only descriptor omission; corrected
by admitting only exact copied tool items, not spill messages or private bodies.
Two incorrect filter names matched zero tests; those runs are not evidence. Source
control references are corrected in the plan. All original failed/zero logs remain.

Source/privacy/budget review of 831d0907 accepted by S6; subsequent change only fixes
documentation control names. Exact final CI/review/main adoption is still pending.
No IPC client consumption, installed Core, paid provider, private DB or UI success is
implied by these producer tests. Schema40 and installed owner remain unchanged.

## Outbound epoch metadata boundary (2026-11-13)

macOS arm64, local disposable SQLite and localhost synthetic summary server only.
Base: v0.13.0 main `c212ecb8e3f56e2f7e8cee0ee49f9e7bd942c3bd`.
The test-only checkpoint `9bfc5a2d30cbb45a20dd658e8c089dea6855c58c`
reproduced two original REDs (each exit 101, 0 passed / 1 failed):
`compaction::tests::adopted_summary_replay_responses_excludes_internal_epoch`
failed on `unknown parameter input[4].reasoning_epoch` after real synthetic
summary adoption, replay and final Responses JSON serialization;
`control::replay::tests::outbound_metadata_boundary_preserves_all_replay_shapes`
failed on leaked internal epoch metadata.

After the shared outbound-copy repair, those regressions passed. The focused
commands also passed all seven `control::replay::tests::` tests and the exact
`compaction::tests::active_turn_summary_leaves_original_nodes_edges_and_order_intact`
test (1 + 7 + 1 passed, no failures; all three commands exit 0). Assertions cover
absence of the reserved field on serialized input items, retained summary bytes
and content/message provenance, raw-role/item/output shapes, literal text and
tool JSON strings, call IDs, provider-local ID normalization, opaque signatures,
epoch eligibility, cache rebuilding, and original nodes/edges/order preservation.

Commands used the shared serial heavy/Rust slot, `CARGO_BUILD_JOBS=1`,
`RUST_TEST_THREADS=1`, and an 8192 MiB system-swap abort guard. Peak observed swap
was 3745.69 MiB for the adoption RED, 3632.62 MiB for the shape RED, and 3592.62 MiB
for the fixed focused run; no threshold abort occurred. This is local synthetic
source evidence, not real-provider acceptance, private-history attribution,
independent review, full-suite or three-OS CI, installation, or actual recovery.

The expanded independent-risk matrix then passed 15 focused tests (1 real-adoption
HTTP test, all 12 replay-module tests, 1 original-node preservation test, and 1
interleaved spill/provenance test; each command exit 0). The adoption test checks
exactly one summary request and one separate conversation POST, with a checked
localhost server validating the final body before responding: selected model,
phase sentinel, six final input items including the summary, mapped context role,
store/stream flags, output limit, and missing owned epoch fields. The raw saved
summary string is compared after adoption, after replay, and after HTTP send.
Historical saved-summary tests compare raw SQLite payload strings, revisions,
path and Thread state through cold/warm cache loads, a separately baselined
append, and database reopen. Same-name literal/schema/tool/opaque fields remain
exact, and same/mismatched/missing/malformed epochs plus `kept` prefix eligibility
are tested. Existing pair rejection and spill byte/source-order controls pass.
Two initial expanded-test setup errors used an empty default API root; only those
synthetic pure-wire fixtures were corrected to explicit localhost roots, without
changing production behavior or weakening preservation assertions.
Final `cargo check --tests` and `cargo fmt --check` also exited 0 on this source.

## #301 S1 Terminal Outcome Contract

- RED-first public localhost provider/context/protocol fixtures exercise real
  automatic reduction and require the same terminal fact in status, compact.list,
  existing thread.get last_compaction and one diagnostics event. Original
  production reports no new fact; test-only commits preserve that baseline.
- Preservation vectors include unchanged POST admissions, deterministic two-slot
  truth set, original return/path/epoch/committed facts and known/unknown usage.
  Fixed large synthetic sources avoid housekeeping dominating summary weights;
  any changed count must be compared to the original source, not retuned to pass.
- Strict decoder/schema negatives cover extra/private fields, provider codes,
  messages, future enums, unsafe/negative counts, invalid statuses, cross-field
  combinations, oversized/deep JSON and forged serialized capabilities.
- Same-token finalization preserves terminal facts and earlier committed stages;
  stale/missing tokens cannot recreate observations. Canonical/bounded display
  agrees, quarantines only malformed optional facts and leaves historical bytes.
- Existing cancellation, append/nonappend/ABA, attachment/prune/provenance,
  active-input, epoch, retry/halving and failure-slot controls remain required.
  Authored tests alone do not establish all fifteen real guard injection cases.
- Exact commands/exits, observed coverage gaps and source SHA are recorded in
  the task handoff; independent code review and same-SHA normal/three-OS CI
  remain landing gates. No parent metadata CI or source review transfers green.

### S1a Recovery Source Checks (2026-11-13)

Local macOS synthetic validation of the recording-only source passed:
`cargo check --tests`, `cargo test --locked --lib compaction:: -- --nocapture`
(171 passed), `cargo test --locked --lib s1_tests -- --nocapture` (6 passed),
and the exact integration test
`automatic_nonshrinking_summary_enters_recovery_without_adoption_or_resend`
(1 passed). Formatting ran before these checks. Commands used the shared serial
heavy/Rust slot with one build job/test thread and an 8192 MiB swap abort guard.

The six public tests cover provider 401/429/500 with zero configured retries,
protocol failure, final context refusal, and explicit owned-cause injection of
all fifteen canonical rejection reasons through the common observation boundary.
The latter checks identical status list/point, compact.list, thread.get and one
log per cause, no HTTP request, and unchanged path/epoch/deterministic slots;
it is not fifteen separate end-to-end runtime race reproductions. Real validator
and append/prune/cancel tests separately check guard branches and precedence.

Recovery retained the original missing-public-fact REDs in the test-only parent.
It also reproduced the unfinished overflow test's incorrect synthetic-stage-fact
expectation. Overflow has no Automatic stage token: its regression now requires
no synthetic outcome while checking the exact original error, one summary request,
usage, no adoption and recovery. Initial new prefix/metadata guard assertions
failed because the real nonappend-generation trigger rejects first. Production
ordering stayed unchanged; the metadata assertion now checks that actual first
guard, and the prefix-only negative explicitly injects a mismatched captured
witness without weakening or resetting generation triggers.

These focused results do not establish full-suite/clippy success, independent
source approval, exact-SHA normal/three-OS CI, deployment or live-provider recovery.
Those remain separate qualification gates reported with the final source SHA.

### S1a Schema Review Follow-Up

The complete local standard check on source
`343eeeb7fd2db3422675864aa2f980498892a6aa` exited 0: check --tests, Python 218,
format, strict clippy, library 2573 passed/25 ignored, integration 1394 passed/19
ignored, additional targets 14 passed/1 ignored and 9 passed/2 ignored, and the
feature-specific integration check 1 passed. Peak observed swap was 7609.2 MiB;
the guard did not abort. The linker emitted the existing large `__eh_frame`
warning. This result is specific to that original source, not a later schema fix
or integrated tree, and did not clear the independent schema finding.

A new real-generator schema/decoder parity test then reproduced that finding:
0 passed/1 failed, exit 101, on refused + transport + HTTP 401 + final group count 1.
The generated schema accepted the fact while the unchanged decoder rejected it;
this was an assertion RED, not a compile/dependency/harness failure. The parity
test uses generated protocol definitions and a standards validator, not a manually
edited schema or a selected-keyword imitation. Explicit positive/negative vectors
and the seven-reason/eight-origin/metadata matrix cover origin constraints, legal
HTTP/count combinations, null normalization, numeric bounds and forbidden secrets.
Repair qualification and the later main-merge/CI results remain separate gates.

The first fixed-source local qualification attempt stopped during compilation at
8204.1 MiB system swap, above the mandatory 8192 MiB guard; exit 124, command group
terminated and cleanup confirmed. No repaired test result or generated artifact
was produced. Local heavy work stays on hold, with no automatic restart.
An explicitly selected Ubuntu source-prepare mode verifies its exact expected SHA,
records commands/exit codes, generates schema from that source and runs the real
schema parity test. Failed commands fail the job and logs/artifacts are retained.
This is source preparation only, not normal/full/three-OS qualification. Applying
its generated artifact creates a later source SHA requiring its own review/checks.

Hosted source preparation completed successfully on exact source
`3ff3dc5d415f7d21a40b4772baf1f4155f3f5b3a` in
[run 43437256151](https://github.com/tya5/shellboy/actions/runs/43437256151).
Only the source-prepare job ran; toolchain, format, schema generation and the real
schema/decoder parity test each exited 0 (1 parity test passed, none failed).
The expected/checkout/event SHA manifest matched. Artifact 14044043449 ZIP digest
`7f142c3e13396a4c5200a6acad026991e4b3131aee69317d1308825cdf1ae428`
was verified against downloaded bytes. Its generated schema was adopted byte-for-
byte: 253656 bytes, SHA256
`ab9c0873063053b296bb197e41974b269ce8a2974714f6e1f07f72a0a8f8f513`.
The only semantic JSON delta is the six failed-variant reason conditionals.
This is artifact-generation/parity evidence, NOT normal/full/three-OS qualification
of the artifact-adoption commit or a later merged tree. Independent artifact-delta
review and final exact-source qualification remain required; no local heavy restart
or earlier SHA's full-suite result is implied.
## #304 Active Shell Listing Candidate

Original RED: test-only commit86e20bb891dadaeb1e58ebcb9dc8c19b7441dcef
on c212ecb8e3f56e2f7e8cee0ee49f9e7bd942c3bd. The actual public Store ShellList
path returned items=[]/scanned2000/scan_budget_reached=true with nine older
starting/running/stopping executions and2,205 newer terminal records; expected
one active row on the first limit1 page. macOS serial test exit101; no provider
or real shell launch. This is expected original failure evidence, not a pass.

Fix controls cover all three active states, global/Thread scope, public cursor
pages, redaction/no-receipt behavior, existing partial-index plans, VM work with
10,000 additional terminal rows, unknown/half-open times, insertion watermark,
current saved state changes and bounded filtered empty pages. The global plan
can scan/sort the active partial index; it is not constant-work in the number
of active executions. Hosted all-OS CI, independent review and installation are
separate pending gates; no real-user/provider behavior is asserted here.

### #301 S1b Stream Error Provenance (Source Checks In Progress)

The reviewed contract specifies one raw-frame terminal extractor shared by
Responses lookahead/handler and Chat normalization, exact paired numeric status
provenance, and no retry/halving/suppression/adoption change. An authentic
corrected source RED at the landed06670 baseline compiled and failed2 intended
T10 assertions (untyped Responses frame was not terminal; same-chunk malformed
data suffix overrode it); its EOF control passed. Command:
`cargo test --locked --lib model::s1b_red_tests -- --nocapture`, exit101, peak
swap1915.4MiB, guard not hit. Earlier initial fixture/cwd attempts are preserved
as setup errors, not counted as product REDs.

Current S1b focused validation on the fresh own worktree reports: parser/status /
first-terminal controls8/8 passed; generated-schema / paired-witness contract
controls3/3 passed; real automatic-compaction localhost public tests10/10 passed,
including Responses+Chat T10 one-POST provider_status400 with HTTP200 in the same
public fact, and Responses+Chat T11 EOF exactly3 scoped summary POSTs under R=2.
Linker warning about large `__eh_frame` remains disclosed. Conversation-level terminal-error tests for both `response_retry_partial`
settings and partial-EOF retry controls in `tests/response_retries.rs` passed in the
full standard run below. They verify retained partial text/completed-item identity,
zero shell execution, retry_partial false ->1 and true/R=2 ->3 without replaying
partial bytes. These assertions retain existing policy rather than introduce a new one.

An initial Chat public test stalled because its synthetic fixture classified an
omitted Chat `tools` field as a normal request; the Chat adapter omits empty tools
for summary calls. The bounded test classifier was corrected to treat missing or
empty Chat tools as the summary request, then the Chat T10 public control passed.
A temporary diagnostic filter typo selected zero tests and an intermediate
compile found a misplaced debug trace; neither is passed test evidence. Raw logs
are preserved separately. Full standard check, protocol schema regeneration/golden,
clippy and final exact-SHA independent review/three-OS CI are not yet claimed.

Current S1b source validation is distinct from S1a/full-suite qualification:
- Corrected RED `s1b-terminal-red-corrected` on landed06670 baseline:1 EOF control
  passed;2 T10 terminal assertions failed; exit101. The untyped top-level error
  remained nonterminal and a same-chunk malformed data suffix returned protocol.
  Compile succeeded; peak swap1915.4MiB, no guard stop. Earlier wrong-cwd and
  malformed test-frame attempts remain setup evidence only.
- Guarded `s1b-parser-and-schema-focused`: parser/status/first-terminal8 passed;
  S1a/S1b schema contract3 passed, including provider status pair differential
  vectors and non-deserializable ModelError witness; fmt passed.
- Guarded `s1b-public-focused2`: all ten S1a/S1b localhost public outcomes passed;
  Responses/Chat T10 each exactly1 summary POST and same provider_error public fact
  with actual HTTP200 / embedded provider400 stream_error_code; Responses/Chat T11
  genuine EOF each exactly3 summary POSTs under R=2, no inferred provider status.
- Guarded request-layer integration `s1b-partial-retry-controls2`: one terminal
  SSE with partial text+completed tool identity passes under both retry_partial
  settings with exactly1 POST, original partial facts retained, zero tool
  executions. Genuine EOF partial-output controls pass retry_partial=false ->1
  and retry_partial=true/R=2 ->3, no partial-byte/tool-ID replay and zero tool
  execution. Commands/individual results are retained in the named guarded logs.

These focused controls plus the guarded full standard command establish local S1b
validation, not full qualification. The final contract-matrix audit, independent
exact-source review, and normal/all-OS CI on the same commit remain pending. Existing
retry classifier and S2/S3 production code remain unchanged.


## #313 Conversation terminal stream retry (source only)

Baseline: `53b13af6d1cc3082dc4764dbb1165861ca126878`. The source patch limits
resend to a positively identified untyped Responses SSE error with a live
429/5xx witness, a proven output-free prefix, and no retained output. It uses the
existing conversation policy/state transitions. The HTTP status, durable witness,
and shared summary policy are separate from the live-only envelope discriminator.

Synthetic localhost test source covers 500 before output and metadata-only 429,
unchanged request bodies, failed-attempt evidence visible at the next POST, exact
POST count and terminal success. Negative cases include the duplicate root
`response` collision (same saved raw response and 500 witness, no resend),
malformed/duplicate metadata and error fields, ordinary 4xx, HTTP 200 JSON,
text/reasoning/tool output, and no tool execution. Additional source covers
zero/exhausted budgets, header-directed defer and stop, and the shared summary
classifier and saved-error authority vetoes. The follow-up to `74504f2148`
adds a positive queued-to-in-progress metadata prefix and no-resend controls
for nested failure, terminal/conflicting status, duplicate status/error,
unknown fields and wrapped frames. Those syntactically valid prefixes retain
the later genuine 500 witness. An invalid JSON prefix yields a protocol failure
with no witness from the unread terminal. Each negative fixture expects one POST.

Source-only validation: `git diff --check`, exact path scope, and a Python JSON
fixture/collision check, including classification of the deliberately malformed
fixture as invalid JSON. No Rust build, formatting check, test, CI, provider,
profile or real database run was performed on this change. After native admission,
run `cargo test --locked --lib live_untyped_terminal_authority_is_conversation_only_and_not_restorable`,
`cargo test --locked --test integration response_retries::untyped_terminal_sse`,
and `cargo test --locked --test integration response_retries::terminal_sse_error_vetoes_partial_retries_but_preserves_partial_facts`.
These selectors are pending, not passing evidence.

## S6a public settings baseline RED (2026-11-13; not product qualification)

Pinned source base: `9baa554e2fc0f8a7dfdaf51e7de705835adce638`.
All three commands compiled on macOS arm64 and selected one test before the
intended missing-surface assertion failed:

- `cargo test --test integration thread_spill_cli_accepts_real_argv_values`:
  Clap rejected actual `thread set --thread fixture --spill on` argv as an
  unknown argument. Execution `38cc15c9-dc69-483d-acbe-4d4e89e72245`.
- `cargo test --test integration thread_set_spill_wire_accepts_only_string_on_off_or_empty_clear`:
  `Request::from_value` rejected valid string value `on` as invalid request
  shape. Execution `d52f1923-94fb-4e32-85c7-e8c46ca32798`.
- `cargo test --test integration control_db::public_thread_get_reports_raw_spill_and_effective_default -- --exact`:
  current-worktree forced rebuild selected the test and failed because public
  `thread.get` lacked the raw spill field. Execution `8b79d1c5-0169-4985-905e-ca2605234341`.

The two earlier readback-filter invocations selected zero tests (executions
`6b312780-c778-4a1d-a66e-f07c0091828a` and
`a1e9edfc-645c-48f8-a80e-0ac2bf29efc4`); neither is counted as RED. These logs
are baseline evidence only, not a passing implementation check.

The first source-qualified `cargo check --tests` attempt did not reach Cargo:
`run-source-cargo.py` recorded source SHA
`04cd2ea526ae4e65c7be8a5a9a4f8208f89eb7ccc380685de6d5dc91759cd189`, selected
`clean-package`, then `cargo clean -p shellboy` refused because
`target-shared/CACHEDIR.TAG` is missing/invalid (receipt
`.local/private-reports/rust-source/1794595541551324000-64434.json`). No
implementation build result is available; do not bypass this guard. Separately,
Python sqlite3 / SQLite 3.53.0 executed only `migrations/0045_thread_spill_override.sql`
in an in-memory synthetic table: old row stayed NULL, 0/1 were accepted, and 2,
non-numeric text and 0.5 were rejected. This checks the DDL/CHECK only; it does
not verify Rust decoding, the migration runner, current-schema convergence or
product build.


## S6a History fork projection boundary (source review follow-up; not executed)

Source audit found no production `History::fork` call site; in-repository calls
are tests in `tests/history.rs`. `History::fork` now returns typed
`HistoryForkResult` with persisted identity/settings and raw nullable spill only,
not `ThreadDetails` or an effective policy. The public owner `thread.create`,
`thread.fork`, `thread.get`, and `thread.set` paths use the shared
`Store::project_thread_details` projector, which takes one `Config::current()`
copy and resolves Thread -> selected connection -> built-in on. The existing
config adoption path excludes spill from provider-client identity comparison.

Added or extended source oracles (not yet run):
`history_fork_returns_raw_spill_persistence_facts_only`,
`public_thread_get_resolves_live_connection_spill_with_raw_precedence`,
`live_connections_rebuild_only_changed_clients_and_keep_existing_generations`,
`spill_precedence_inheritance_revision_and_rollback_are_public`, and
`thread_rewind_cuts_the_path_and_keeps_the_tail_as_a_child_thread`. The public
config test covers unset + connection false, Thread false + connection true,
Thread true + connection false, clear, and live Config updates. The client unit
test checks `Arc` pool identity for a spill-only connection change. No Rust test
or build was run for this follow-up due the unresolved guarded target-cache
refusal described above.

## S6a source_prepare failure and rusqlite type correction (2026-11-13)

Hosted SOURCE PREPARE run `43499889653` on exact f7
`f7b586d699458ba9f4c653b9fba8b816e1b1debb` passed format, then failed
compiling `cargo run --locked -- protocol schema` with E0618 at
`src/storage.rs`: locked rusqlite `0.40.2` defines
`FromSqlError::InvalidType` as a unit variant, not a constructor taking the
actual SQLite type. No schema was generated, no schema-parity test ran, and no
artifact is available for adoption. Preserve the failure logs at
`ci-watch/20261113T201611Z-69439`.

The follow-up uses the exact locked API: the outer
`rusqlite::Error::FromSqlConversionFailure` carries the column index and expected
`Type::Integer`, with `FromSqlError::InvalidType` as the inner unit source. The
strict decoder still accepts only NULL and integer 0/1. Its negative oracle
covers integer 2, negative integer, TEXT, REAL and BLOB. These checks are authored
but unexecuted; request another one-shot SOURCE PREPARE only after source review.
### #301 S2a Refusal Halving (Unqualified Candidate)

Base: landed S1b `9baa554e2fc0f8a7dfdaf51e7de705835adce638`; source changes remain
uncommitted in `task/compaction-s2-failure-halving-8478`. S2a does not implement
S2b provider-scoped memory/CAS.

Corrected public RED on the baseline (`cargo test --locked --lib s2_ --
--nocapture`, execution `51f463d5-6475-49e1-9e54-de25740573a6`, exit101) showed
HTTP400/413/422 and trusted SSE400 stopped after1 POST rather than the required
three; actual401/403/404/429 plus typed context halved to3 rather than vetoing
at1. This is intentional product RED evidence. The earlier 4-case run also
reached the intended mismatches. One abandoned run hung on a quota fixture waiting
for a follow-on request after terminal quota; it was stopped, not treated as a
product result. The fixture was fixed to stop after the terminal local observation.

Guarded S2a validations (serial Rust slot):
- `cargo test --locked --lib s2_ -- --nocapture`, execution
  `75e95859-b7fb-4d7c-9024-72f8bf706174`, exit0:5 passed. Includes exact3 POST
  refusals for HTTP400/413/422 and HTTP200 trusted SSE400; 2 POST shorter-prefix
  success; 1 POST ineligible floor; 1 POST each actual401/403/404/429 with
  contradictory typed context; HTTP400 body code500 vs HTTP500 body code400
  controls. The quota vector was added and passed separately below.
- `cargo test --locked --lib s2_actual_auth_and_rate_status_veto_typed_context_halving
  -- --nocapture`, execution `a63e7328-beef-4cab-aa87-364bea381da1`, exit0:1 test
  passed all five status/quota vectors.
- `cargo test --locked --lib compaction::discard::schema_contract_tests --
  --nocapture`, execution `659fed61-a9a7-404f-8351-ae02d333a5ed`, exit0:3 passed,
  including generated schema/decoder minimum-reason/status-pair vectors and privacy.
- `cargo test --locked --lib compaction::single_request::tests:: -- --nocapture
  && cargo test --locked --lib t5_context_terminal_has_one_public_outcome --
  --nocapture`, execution `e72caa48-998e-4142-bbea-0582f8fef7b1`, exit0:11 selector
  unit tests and1 public context-regression test passed. The later zero/skew exact
  bound and schema rerun `75e95859-...` passed1 and3 tests respectively.
- `cargo check --locked --tests`, execution `56f5539e-d7b0-4d16-b1b6-9475694d8266`,
  exit0. It reported a temporary dead-code warning in the test-only compatibility
  adapter; the adapter was gated `cfg(test)` afterward and needs recheck.

These runs are on evolving source, not a committed/reviewed exact SHA. Formatting
was applied, but `cargo fmt -- --check` initially exited1 before that formatting;
rerun final formatter check and relevant tests after the last fixture/source edits.
Independent source review, full standard check, normal CI, three-OS CI and landing
remain pending. No real provider or installed owner was used.


### S2a Review-Fix Follow-Up (Unqualified)

The independent review of `1dd3a0942181f3cb43373e94f76b9c4d1e1f3ea4` required
complete HTTP-body evidence, the published schema artifact, and actual Retry-After
429 projection. Follow-up source changes gate numeric halving on
`http_error_complete` + provider kind + matching actual status, or `terminal_received`
+ 2xx + trusted provider SSE witness. Local public cases exercise interrupted
HTTP400 and byte-bounded truncated HTTP413; each stays at one POST, has no minimum
counts and writes no deterministic E. A real local 429 Retry-After header case
asserts one POST, `provider_error`/`provider_response`, HTTP429, and no stream pair.
The original complete body typed quota case remains present. The checked-in
`docs/reference/protocol.schema.json` was regenerated using `cargo run --locked --
protocol schema`; exact artifact parity passed.

Focused guarded results on evolving source: `cargo test --locked --lib t10_ --
--nocapture` passed5; `cargo test --locked --lib s2_ -- --nocapture` passed7;
`cargo test --locked --lib compaction::discard::schema_contract_tests --
--nocapture` passed3; the schema artifact integration parity test passed1. These
include the updated T10 SSE singleton expectations preserving S1b trusted pair
provenance, complete HTTP400/413/422, terminal SSE400, retries/success/floor,
actual auth/rate/quota vetoes, interrupted and truncated body negatives, and
HTTP body-code distinction. `cargo fmt -- --check` and `cargo check --locked
--tests` completed successfully in the standard sequence.

Full standard attempt `87e20a86-af2f-4923-9428-700ad1a6f2bc` exited101 before
reaching suite execution because Clippy rejected equal expectation branches in
the new fixture; corrected. The next standard attempt
`79687c55-c670-4ea9-a7c9-9ea775ebf14d` ran 2,602 tests but failed two T10
public expectations, which were updated because S2 explicitly admits terminal
2xx SSE numeric refusals. A follow-up complete standard run
`ed853ebe-a60a-4c8d-8072-497d275b85f1` passed format/check preflight and unit
tests through the observed output, but remained on one unrelated slow
`frontend::tools::batch_tests::collected_source_lookup_uses_existing_index_without_unrelated_relation_scan` test and was stopped after 215s with signal15. It has no successful
standard-script exit, and must not be counted as qualification. No CI was launched.
Current follow-up source is not yet committed or independently reviewed; do not
proceed to hosted CI or S2b until a successful standard exit and narrow rereview.


### e527 Full-Standard Result and S2a Fixture Correction (Pending Rereview)

The exact-SHA unchanged `sh scripts/check.sh` run `062c4177-849c-45f3-83d5-ad5c34ae63fd` terminated exit101 after 692.779s: 1394 passed, 2 failed, 19 ignored, 0 measured. Clippy/preflight passed. The isolated index-cost test had already passed 1/1 on unchanged e527 in 49.73s; max guarded swap was 1660.94 MiB. Its short process sample showed the test executing `Connection::execute`/SQLite B-tree insert operations in the 10,000-row transaction setup before the later measured SELECT; no test assertion failed. Full-suite occurrence also emitted `...collected_source_lookup_uses_existing_index_without_unrelated_relation_scan ... ok`. Original log and swap sample are preserved at `.local/private-reports/studio-current-20261113/s2a-e527-full-standard-retry.log` and `.local/private-reports/studio-current-20261113/s2a-e527-full-standard-retry-swap.tsv`.

The two full-suite failures were old fixture/oracle expectations, not isolated proof of a source regression. `proactive_provider_rejection_of_summaries_is_not_repeated_either` used complete HTTP400 + `invalid_request_error`; under S2 this is a numeric refusal and reaches the 4 bounded summary attempts/minimum outcome. Full-suite run recorded 17 report records: one original-E provider attempt (4 requests) and 16 deterministic no-provider suppressions. The original expectation of 17 provider calls was not valid for that status. Its fixture now uses actual HTTP401 auth veto so the original purpose—one provider request per later eligible report—remains testable, with explicit HTTP401 provider provenance, no halving metadata, and one model request/summary usage request per record. Dedicated S2a HTTP400 trial/minimum controls remain separate and unchanged.

`proactive_transient_summary_failure_retries_once_per_new_report` likewise used HTTP400+`invalid_request_error`, which is no longer transient under S2. It now uses HTTP500 to retain the intended transient retry purpose; no production behavior changed. Correctly selected exact focused commands both passed 1/1: `runtime_features::proactive_provider_rejection_of_summaries_is_not_repeated_either` (58.141s outer command) and `runtime_features::proactive_transient_summary_failure_retries_once_per_new_report` (0.676s). Earlier bare-name `--exact` attempts selected 0 tests and are not evidence; this was corrected with fully qualified names and explicit `running 1 test` output.

Test-only follow-up is pending independent delta review and a new SHA. The earlier e527 full-standard failures remain preserved; do not transfer its failed status to a future candidate or treat review as qualification. Full standard and hosted CI for the follow-up SHA remain pending.


## S6a Linux CI preflight failure and schema45 tooling corrections

Normal task CI run `43503155127` on artifact-adoption SHA
`8be4999b2c51be63790be2494380b7a4a201ce5d` stopped before Rust/Cargo at the
language-classification consistency step (exit 2): the reviewed fingerprint for
`src/ui/operations.rs:f2d90a0be0cb1b6e:2` changed after the internal `spill: None`
ThreadSetArgs constructor addition. This was source-context review maintenance,
not a UI string change or product behavior result. Leader reviewed the exact
before/after function scope and approved a narrow classification-record update;
no source exclusion or audit relaxation was made.

The first complete Python preflight recorded 223 tests: 2 failures and 13 errors.
All 13 errors were `test_error_catalog` cases failing at the same schema39..44
allowlist gate; the two failures were `test_compaction_effect` expecting version
44 and `test_public_release_upgrade_args` expecting exactly migrations1..44. No
other Python preflight errors occurred. The fix keeps an explicit read-only
catalogue allowlist through45 and rejects 38/46/999, derives current upgrade-tool
version from the Rust migration registry, extends migration verification to45,
and adds synthetic schema43->44->45 replay/convergence plus fresh-schema parity
and strict nullable 0/1 constraint tests. Migration43's retired summary columns
are verified absent in current schema, rather than weakening their historical
migration check. The compaction-effect fixture expectation now follows the
registered migration inventory.

Focused source-only Python suites pass: public-upgrade arguments/schema replay
9/9 (including malformed registry empty/duplicate/gap fail-closed and execution
of the real migration45 checks while current registry metadata is advanced to46), compaction-effect 3/3,
error-catalog 16/16, and release-upgrade parser/source checks 36/36. The full
`python3 -m unittest discover -s scripts/tests` rerun passes 226/226. Other
permitted preflights pass: language audit (438 files; 3,177 a / 1,668 b / 12 c /
4 protected), integration layout (119 suites once; watchdog policy clean), Linux
reuse gate 18/18, docs suites 1/1 + 2/2 + 7/7, pinned rustfmt check on changed
Rust paths, Python py_compile for touched scripts, and `git diff --check`. No Cargo
or target access occurred. The original 223/2F/13E receipt remains execution
`e0a3d73c-428b-4563-b05c-28f00e90ff2e`; this was preflight source-failure evidence,
not S6a Rust behavior. Full S6a Rust tests and normal CI retry remain pending.

## Raw Thread Override Inheritance Repair (2026-11-14)

Source scope: one raw override snapshot shared by child creation, fork and rewind;
no schema/migration or GC authority change. Initial guarded `cargo check --lib
--locked` exited 0 on source preparation. On committed source
`1f3b8a586c2f4bede469c49f6b7b6c4fd5517a1c`, formatting, production check,
integration build and the following six tests passed (6 selected, 0 failures,
0 ignored). These results do not qualify other SHAs or replace independent review:
`history::fork_and_rewind_inherit_raw_summary_overrides_without_flattening_null`,
`history::fork_override_snapshot_is_independent_and_rolls_back_atomically`,
`control_db::fork_inherits_raw_summary_overrides_and_clear_restores_connection_defaults`,
the two existing `control_db::thread_summary_parameters_*` regressions and the
existing persistence fork/AGENTS regression. They are registered in the ordinary
integration target. No real provider, installed owner or user data is involved.
Migration 43 documentation is corrected to state actual value loss, not recovery.

## Canonical Scope Identity Source Unit

Forward migration 46/current schema/runtime format v2 must be reviewed together.
Registered `compaction::a_state` and `storage::migrate::a_state_scope` tests cover
bounded long names, fixed independent framing vectors, ABA/first-known/rollback,
exact historical IDs, invalid non-TEXT preservation and conversion/checkpoint
atomicity. Driver preparation covers public ThreadSet with 257/8192-byte and
multibyte names under automatic threshold zero/enabled, exact request and saved
model names, synthetic completed response/path/receipt adoption and no GC attempt.
Integration `control_db::long_public_model_selection_round_trips_without_normalization`
covers real public create/set/get. These tests are authored; final native and
independent implementation results are recorded separately, not inferred from
contract approval or the distinct fork/docs b60 CI.

## Core v2.1 U1 Current-Path Closeout (follow-up source candidate)

Acceptance requires one final current-path/source-fact authority for automatic, manual,
active-Turn and context-limit summary results; multi-range spill replacements must
preserve unrelated current prefix/suffix and commit replacement/stage/FINISH atomically;
restore must splice one still-valid marker in current path while preserving outside
changes and rejecting changed/pruned sources, invalid retained anchors, and retained
anchors reordered relative to the marker's recorded original order before any deletion;
failure-memory
writes must remain bounded by cancellation, owner lifetime, identity and observed-slot
CAS without unrelated path veto. Obsolete no-emitter rejection variants and superseded
full-snapshot adoption descriptions must be retired without weakening explicit trim,
protection, tool-closure, cancellation or replay behavior.

Candidate base: `0ce8bfcd91c0755ee516ef98b09aa886284992ce`; follow-up branch:
`task/core-v21-unit-a-closeout-63724`. Deterministic source tests were added for spill-format
current-R adoption, restore outside-prefix/suffix preservation, changed-restore-source
rejection, and outside-R failure-memory append. They are authored but **not run**. Format, test-layout, watchdog-policy and whitespace
checks passed. Guarded `cargo check --tests` on `0de70de1` first failed at E0451 (private
request fields); a later guarded compile on `a322ee8d` failed at E0599 for three removed
reason enum members still listed by an exhaustive test. Both source causes have been
fixed in the current working candidate, which additionally centralizes multi-spill
reasoning epoch projection and rejects reordered retained restore anchors. No compile or
focused tests have yet completed on that corrected candidate. Native full qualification,
independent review and exact-SHA CI remain pending; do not transfer the frozen base SHA's
green.

### Corrected closeout focused result

Exact code SHA `0f4e9f5c24a4feb1f9da3047a58efc53fb5e919b` passed guarded
`cargo check --tests` on its parent `c622888c`, then the focused guard+slot suite on
0f4e9f5c: final R/spill/restore module 12/12, failure-scope CAS 1/1, active-spill
DROP_ALL replay 1/1 and canonical rejection projection 1/1. These are focused checks, not
full `scripts/check.sh`. The multi-interval test verifies one shared pre-drop epoch for
all replacement payloads and one current Thread epoch advance; the retained-anchor reorder
control verifies rejection before any path mutation. A nonfatal macOS compact-unwind linker
warning was emitted. Full standard, independent final-delta review, and exact-SHA required
CI for the final candidate remain pending.


## Core #324 deterministic Ubuntu test witnesses (candidate validation)

All three registered integration selectors passed individually on revised candidate source: `response_upload_recovery::refused_proxy_connections_exhaust_the_finite_retry_budget`, `response_retries::untyped_terminal_sse_retry_fails_closed_for_typed_or_nontransient_errors`, and `runtime_features::proactive_closed_spill_then_cancelled_summary_preserves_adoption`. The refused endpoint stays closed through the complete configured budget; the test verifies exactly nine attempts (initial plus eight retries), all native refused-connection transport failures before request-body bytes, then terminal `recovery_wait`. It does not claim later success in this test. The proactive fixture's report capture identifies the k-th committed `model_attempt` row for the accepted Turn using a test-owned Ordinary-request ordinal, not mutable state or a latest-row selector. The Driver awaits the full request response before returning to admission (`src/control/driver.rs:384-400, 548-586`), and each admission commits before send (`src/control/driver/request.rs:114-139, 408`). After resume, the inbox is drained with watchdog-protected `recv` until the request containing the unique resume input arrives; unrelated pre-Stop requests are dropped, and report evidence is keyed to that exact accepted Turn. Absence of Summary POSTs uses the persisted `summary.usage.<thread>.<id>` ledger: `UsageLedger::begin` saves and awaits its record before dispatch (`src/compaction/usage.rs:151-160`, `src/compaction/single_request.rs:599-602`). Each Summary ledger assertion carries a note that its witness changes to `model_attempt` with #328. The U2 Stop witness takes the exact Run's `model_attempt` count when RunStop acknowledges, then asserts it is unchanged after the Run settles. Source ordering: `src/control/driver/request.rs:116-135` awaits the transaction that inserts `model_attempt` at line 408; `src/control/driver.rs:390-399` calls `stream_response` only after attempt admission returns. The non-strict extra-root-response 500 remains fail-closed in the retry matrix; #315's strict one-key terminal retry-positive test remains separate. Exact-SHA CI run `44884264205` is RED on `abc5756f7fb5a387c9c4a51082fd4e53666a0f0e` in `runtime_features::compaction_failure_memory::legal_new_run_reopens_provider_failure_memory`; this local audit fixes the independent-Run identity witness. The whole-file audit was pushed as `b448df143a439882465e417d660fa05f070a3c87`; exact-SHA run `44890427963` was RED (Ubuntu: 1411 passed, 8 failed, 18 ignored). The failures exposed an omitted explicit Compact Summary in the per-Thread ledger total, a bad content-filter loop count, a prior Run-targeted agents event selected as idle, and two companion `current_context` calls keyed by Thread ID. Local corrections now pass all eight reported selectors individually; the corrected revision needs a new CI run. The full integration suite was not run.


## Core #325 CLI unique-prefix IDs (local evidence)

The owner `id.resolve` observation uses one shared resolver and reads at most nine raw ordered rows from existing range indexes for Thread, message, Run and shell execution IDs before filtering visibility/tombstones. Thread deletion follows existing Thread reads; message IDs use the existing `receipt_message_node` index. Fewer than nine scanned rows is complete and resolves exactly (0 `not_found`, 1 full ID, 2+ ambiguous with at most eight candidates); nine scanned rows always returns `prefix_too_short` with visible candidates and never claims uniqueness. No new DB schema/index, persisted state, or dependency is added.

The CLI shares one recursive target-ID resolver for all four ID kinds, including CLI aliases (`parent_id`, `recovery_run_id`) and nested wait conditions. Full 36-character IDs pass through without capability lookup; empty strings pass through unchanged so commands retain existing sentinel/rejection semantics. Nonempty values under 8 characters are rejected. Prefixes require the Welcome `id.resolve` capability; without it the CLI rejects before sending the query and directs callers to use a full ID/update the owner. Regular target wire commands still receive full IDs. Only `message reply` prefix-resolution `not_found` includes at most 16 pending duty IDs from the existing bounded read scoped to the caller Thread; other ID lookups keep plain `not_found`. Offline `thread request` inspection keeps full IDs and never calls the owner resolver.

Local verification on the #325 worktree: pinned `cargo fmt`, `cargo check --tests --locked`, `cargo clippy --locked --all-targets -- -D warnings`, `python3 scripts/check-test-layout.py`, five owner-range unit tests (including tombstone scan boundary and truncated candidate cap), capability preflight test, CLI resolver tests, CLI process end-to-end test, reply detail/receipt-free observation tests, and protocol schema drift test passed. The full integration suite was not run locally; hosted exact-SHA CI is the remaining qualification. Run `44907322580` on `2f4db9ef50f3887861f9a2d2826b53f2a91a5062` was RED only for unchanged `runtime::background_read_keeps_target_raw_separate_from_message_send_and_observer_output` (1426 passed, 1 failed, 18 ignored); that is tracked as #330, with cause investigation deferred and no rerun requested as a fix.


The first exact-SHA CI (`44905626185`, SHA `c67c646ac0f0e25533a6b6de75ad3b22dca47141`) exposed test-ratchet updates required for the additional read-only operation and capability, the new `not_found` CLI lookup result, and a legacy tool-repair test using short IDs at CLI boundaries. These tests were updated and pass focused local reruns. The compact-list count selector failed in that full CI run but passed four focused local repetitions; its cause remains unestablished. Do not treat the c67 RED as evidence for a later SHA.
## Core #326 IPC final frames

Purpose checks cover typed replies for owner-side failures, clean EOF without a reply, typed failure on extra peer input or a peer read error, final-frame lifetime, and accepted replies surviving fatal listener failure. Core checks do not establish Windows named-pipe delivery to an IPC client; the three exact-pair Windows cases must be verified against the same Core SHA.

## Core #327 attachment list pages (verification pending)

Purpose coverage adds a multi-page attachment list assertion for first-page and cursor continuation order, plus a direct observation counter assertion equal to the returned page length. On this candidate, paging/CLI/index-plan integration selectors passed 3/3, observation count passed 1/1, schema snapshot passed 1/1, and clippy `--all-targets -- -D warnings` passed. The full suite was not run; same-SHA hosted CI remains pending.

## #377 - Common instruction file warnings and live config edits

- A missing or invalid common file does not prevent capturing other configured
  files in order. `status` Run items and `thread get` surface a typed warning;
  same-Turn replay keeps the captured prompt and warning without re-reading it.
- With an owner still using an old list and a newer list already on disk,
  hash-checked `config set` returns `written: false` and
  `applied_to_running_owner: true`. A repeat against the adopted value is a
  true no-op. A real-machine live-owner follow-up is separate from the
  temporary-store witness; no installed-owner test is claimed.

## Core #433 awaiting-own-ask (local evidence)

Local macOS, temporary stores only. `control::driver::awaiting_own_ask_tests`
drives real `message ask`/`reply`/`cancel` commands and `driver::next` Run ends
(model adoption is simulated by marking the admitted receipts applied):

- ask back (to another Thread, and a named `--to` ask) then Run end: the duty is
  `awaiting_own_ask` with the exact blocker in `message list --awaiting`,
  `message get` and `pending_replies.awaiting_own_ask`; the earlier Run's
  `terminal_tx` and startup `terminal_batch_tx` sweeps leave it open;
- the answer starts a later Run; the duty is owned (`reply.owner_run_id`;
  delivery `run_id` unchanged) only when that Run admits the answer, and that
  Run's end without a reply ignores it without a reminder;
- a cancelled own ask reopens the duty; the Run admitting the outcome owns it,
  and that Run's reply settles it;
- an answer held, or an outcome left untargeted, while the asker's Run is
  stopping, and an outcome committed to a live Run that Stop settles before
  Turn preparation: Stop and the sweeps leave the duty open and unowned; the
  next Run admits the answer or notice, owns the duty, and ignores it at its end;
- a Turn interrupted after admitting the outcome notice settles it through the
  same notification settlement as adoption: the notice records that Run and
  leaves `reply_outcome_unadmitted`, and the duty stays owned by that Run;
- an ask older than the duty, and a duty without saved `admitted_at` (receipt
  admitted before this change), are not blocked: the ordinary reminder applies.

`open_duty_reads_seek_state_qualified_indexes_for_both_open_states` checks with
EXPLAIN QUERY PLAN that every open-duty read, the blocker search, reopening and
the owner-Run claim and settlement, and the rewind preview's open-ask count
and page search their partial index without a temporary B-tree.
No hosted CI, real owner, client or `exec --result reply` follow-through is
claimed; results are in the branch report.

## Core #445 artifact.read (local evidence)

Local macOS, temporary directories and stores only. `artifacts::content::tests`
read a synthetic web app folder: `index.html` and a nested relative file are
returned; `..`, an absolute path and (Unix) links resolving outside the folder
are refused as `path_outside_folder` while a link that stays inside and a
linked folder are followed; a `file:` URI and an absolute path return only that
file and refuse a `path`; `http:`, `https:`, relative, remote-host `file:` and
unknown URIs are refused before any file access; a file one byte over the limit
is `input_limit`; a sparse file one byte above the frame-derived effective
limit is refused by size with that `limit_bytes`, and a file at the limit
encodes into one frame with its envelope; the version lookup resolves only the exact saved version of
the named Thread. `cli_process::artifact_read_serves_a_published_app_folder_and_refuses_escapes`
runs the end-to-end path through a real owner and CLI: `artifact add --uri
shellboy-app:./kanban` stores an absolute folder, `artifact read` returns
`index.html` and `app.js`, `../secret` is refused, a later file version reads
alone while version 1 still serves the folder. Windows link handling, hosted CI
and any real client are not claimed.


## Core v0.18.0 source checkpoint cfe1aaa

The following automated results apply only to `cfe1aaafbceb22b4fff2e751c3fcfd69e7a2265d` (IPC 58), not the final candidate. Dates are UTC.

| Check | Status | Where | Command or method | Result | Date |
| --- | --- | --- | --- | --- | --- |
| Hosted CI: Linux | Verified | GitHub-hosted Ubuntu, [run 46199673831](https://github.com/tya5/shellboy/actions/runs/46199673831) | `python scripts/test-timings.py --output .local/ci-timings` in `Rust checks` | `check (ubuntu-latest)` passed on the exact SHA. | 2026-11-28 |
| Hosted CI: Windows | Verified | GitHub-hosted Windows, [run 46199673831](https://github.com/tya5/shellboy/actions/runs/46199673831) | `python scripts/test-timings.py --output .local/ci-timings` in `Rust checks` | `check (windows-latest)` passed on the exact SHA. | 2026-11-28 |
| Hosted CI: macOS | Verified | Two GitHub-hosted macOS shards, [run 46199673831](https://github.com/tya5/shellboy/actions/runs/46199673831) | `cargo test --locked "${targets[@]}" --no-run --message-format=json`, then `python scripts/test-timings.py --artifacts .local/ci-timings/cargo-artifacts.jsonl --output .local/ci-timings/shard-N` | Both macOS check jobs passed on the exact SHA. | 2026-11-28 |

[Run 46201662878](https://github.com/tya5/shellboy/actions/runs/46201662878)
reused the exact-SHA result from run 46199673831; its platform jobs did not
run again. No installed-binary, live-provider, terminal, or device result is
inferred from either run.
