# Historical development ledger

This dated work log preserves branch handoffs and point-in-time validation notes. It is not the current product status; see [status.md](status.md) for the current main snapshot. Historical statements below are intentionally retained as records of what was known at the time.

## Model-grouped usage (#272; W8 approved, latest-main revalidation)

Adds `usage.get --group-by model` using saved attempt model IDs and the existing
10,000-rowid candidate window, group page limit and cursor. It intentionally skips
the app_meta summary-usage read: saved summary records have no model ID, so their
counts/tokens are explicitly unknown for model groups rather than misattributed.
Thread-level shell exit-code trends and model-shell joins remain a separate stage.
W8 review approved this bounded model-grouping slice for landing. Revalidating the
focused tests and query plan on current `origin/main`; CI will run on the fresh branch.
Thread-level shell exit-code aggregation is the next separate issue step.


## Recovery-wait external CLI messages (#263; branch issue-263/review-fixes-1)

Non-human `message send` inputs remain held at a live `recovery_wait` Turn by
default; `--resume-recovery` explicitly resumes the same Turn and records a distinct
`external_cli` actor (shell-origin callers retain shell identity). Caller-less human
`message reply` is marked as human input when delivered back to its model sender, so
it resumes that sender's recovery Turn; model-origin replies remain non-human and held.
Tests: `tests/reply.rs` covers human/model reply behavior; `tests/control_db.rs` checks
external CLI actor provenance. Focused local tests passed. Final SHA `9a07276e5a5344037829b4670cbac32486cb6242` passed default CI `42397206194` and all-OS CI `42397208374`. W8 P1/P2 addressed; IPC client/provider behavior not exercised.

## Secretary stack memo (docs only; on branch doc/secretary-stack)

[Secretary stack](../design/secretary-stack.md) records the user's 2026-11-07 decisions, where
each generic layer lives, per-issue status at `5e140d3011`, risks, real-machine Windows checks and
the on-site recipe outline. Nothing was run. No guide changed. Resume: section 7 of the memo lists
guide text to add as #259, #261, #262, #253, #254 land, and section 8 lists stale text to fix.

## No stop/retry authority check (#256; on branch issue-256/retry-authority, CI pending)

`authorize_owned_run` and all its uses are removed: any caller may stop or retry any
Run and write/EOF/stop any shell. Ownership still drives notices and the stop cascade.
Tests: `tests/control_db.rs` (non-owner stop with receipt origin, retry race, replay),
`tests/runtime.rs` (real shell CLI stops another Run). Docs: thread-organization,
guides, decisions. Resume: CI on the branch tip, then owner review.
## Confirmation staleness removed (#257; on branch issue-257/confirm-staleness, CI pending)

Other Threads' Changed events no longer invalidate an open delete/index confirmation; the stale
variants, `ConfirmationSourcesChanged` and `confirmation_revision` are gone, `accepted_*` is kept and
not cleared on Changed. Queued-input cancel (`/queue` D/A) takes effect without Y. Owner marker and
live-Run refusal unchanged and now covered by a UI refusal test. Docs: TUI guide, thread-browser
design, effective spec, decisions, acceptance. Agent Guide unaffected (TUI-only; the model CLI
`message cancel` is unchanged). Resume: check CI on the branch tip; TUI was not driven by hand.
## Never-ending background shell (#255; on branch issue-255/stuck-shell, CI pending)

Reproduced on a temporary data dir with a loopback mock provider (test
`never_ending_background_shell_keeps_run_live_is_named_everywhere_and_is_reclaimed_by_run_stop`):
a Turn starts `until false; do sleep 1; done` with `background:true` and ends. The Run stays `live`
as documented, and `run get`, `thread get`, `status`, `shell list` and Run stop already name or
reclaim the shell. The one gap: a parent's `wait thread_settled` that timed out said only "targets
continue". It now adds `snapshot.conditions[].owned_shells` (execution ID, Run, elapsed ms; at most 16;
omitted when empty) from saved state. No new mechanism, glyph or automatic stop. The TUI owned-work
panel already showed the row, state and elapsed time; a paint test now pins that. Agent Guide, shell,
CLI reference and delegation guides updated. Details and the by-surface table: acceptance.md. Resume:
CI on the exact tip, all OSes.
## Automatic indexing kinds (#254; branch issue-254/index-targets-2)

New `[indexing] auto_kinds` (default `["user","summary","assistant_response"]`; words `user`, `summary`,
`assistant_response`, `tool_result`, `spill`, `event`; restart to change; reported by
`index status` and `config check`). Only listed kinds are registered when finalized;
summaries are now registered automatically (they never were before); tool results and
event notices no longer are by default. `index preview|backfill|rebuild` take repeatable
`--kind` (or `all`) to add kinds for `--thread` / `--scope all` selections (rejected with only
`--source` or no selection; `--source` is never filtered; `status` and `retry` take no
`--kind`). The TUI has the same: `/index all kinds all`, `/index thread kinds tool_result`, and a
"kinds" form field. Results carry `kinds`, `excluded_sources` and, for `--scope all`,
`indexed_outside_selection`: a full `rebuild --scope all` without `--kind` is refused when the
active space holds other kinds (they would be dropped on activation). The TUI coverage view
follows the same kind selection. Search `scope_status` lists `auto_kinds` /
`kinds_not_auto_indexed` and says keyword search covers every kind; the Agent Guide covers
`shell list --command-contains`, `next_cursor` meaning and a pagination loop. No schema, table,
queue or worker change; existing vectors and already-queued jobs are untouched. Measurements:
docs/validation/acceptance.md. CI results are the Actions runs on the branch tip. Resume:
owner review; the owner decides when to restart with the new default and whether to backfill
anything. After #253 lands, regenerate `scripts/dev/language-classifications.json` on rebase.
## Thread re-parenting (#222 stage 2; on branch issue-222/reparent, CI pending)

`thread set --parent ID|''` (wire `thread.set.parent_id`, F8 `親会話`) moves a Thread with its subtree
under another live Thread or detaches it. No schema change. Cycle check by a bounded ancestor
walk (1,024 steps) in the write transaction; live Runs keep their owner (no ownership transfer);
`changed_threads` is the moved Thread, old parent and new parent; `updated_at` is untouched; a
`thread_parent` context entry is recorded; the result carries `parent_change`. Docs: cli-reference,
tui, thread-browser, protocol, delegation (ownership wording), agent-guide, thread-organization
"Stage 2 as implemented"; decision D-222-2. Stage 2 is on main (0352bdb3e6). Pin was dropped by the user.

## Thread tags and cwd filter (#222 stage 3; on branch issue-222/tags-4, CI on the branch tip)

Migration 34 (`0034_thread_tags`; 33 is #253) adds `thread_tag(thread_id, tag)` with the `(tag, thread_id)` index and the partial
index `threads_cwd_updated`. New operations `thread.tag` / `shellboy thread tag --thread ID... --add TAG... --remove TAG...`
(up to 200 IDs, 64 tags each way, 64 tags per Thread) and `thread.tags` (distinct names, paged), `thread list --tag TAG...` (AND)
and `--cwd PATH` (lexically cleaned, absolute), and `tags` in `thread list` / `thread get` items. Tags change only `thread_tag` and `revision`
(`updated_at` untouched), are not inherited and end with their Thread. TUI: operation palette forms only; no browser filter, no new
glyph. Docs: cli-reference, protocol, cli, effective-spec, agent-guide, thread-browser, thread-organization "Stage 3 as
implemented", decision D-222-3, acceptance, publication (checker defaults to schema 34). Not done: tag rename/merge, OR filter,
counts, tags on browser/Watch rows. `thread cwds` lists the distinct saved cwds (archived Threads included, deleted not). The user chose to
leave the TUI browser filter for later; stage 3 is done. Resume point: all-OS CI on the final SHA, then owner review; the
release draft (`release-v0.10.0-draft.md`) does not list migrations 33-34 or stages 2-3 yet.
## Int8 index conversion (#253; on branch issue-253/int8-index-2, CI pending)
## Int8 index conversion (#253; on branch issue-253/int8-index-4, CI pending)

`shellboy index shrink [--dry-run|--cancel]` (`index.shrink`) converts the active float32 space to a new int8 space without any API call, through the existing candidate lifecycle and index workers (`src/index/shrink.rs`, durable record `index.shrink.<space>`). Migration 33: nullable `index_space.int8_scale`, logical bytes by element size, index `chunks_job`. New embeddings and queries in that space use the saved scale and saturate at ±127. Shrink never deletes; old spaces with vectors, after a conversion or a rebuild, stay until `index remove --space ID`, and maintenance and `storage collect` take only discarded int8 candidates and empty spaces; a replaced rebuild candidate is kept as `partial` and cannot be selected. `index shrink --revert` switches back. Measurements: 1/4 scan bytes, 98.77% top-10 agreement on real vectors with chunks as proxy queries. The user's real database was read only (`mode=ro`) and not converted; the conversion there is the user's decision. Migration number may need renumbering if #222 stage 2 lands first. Not done: `/index` screen key, cold-cache timing, real-query quality. Resume: exact-tip default and all-OS CI.
## Free-space guard and 50 GiB data limit (#261; on branch issue-261/disk-guard, CI pending)

`limits.data_warning_bytes` / `data_max_bytes` default to 40 / 50 GiB. New `limits.disk_free_min_bytes`
(default 5 GiB, positive; no relation to the data limits) holds new work in the same gate
(`require_capacity_tx`, now also `require_capacity_with(db, config, free)`) when the volume holding
`shellboy.db` has less free space: `storage_limit` with `details.reason = disk_free_low`
(`logical_limit` for the data limit; the logical limit wins when both apply). The free value is read
from the OS on every call (`src/gc/disk.rs`), no cache, no worker/queue. Unknown free space never
holds. `storage status` adds `disk_free_min_bytes` and `disk_free_state` (`ok|warning|held|unknown`,
warning below 2x the minimum); the TUI storage view carries the same as `physical_observation.sample.disk_guard`
(no new glyph). Stop, terminal records, observation, GC and `storage collect` stay un-gated. `index shrink` also refuses (`low_disk`) and fails alone on a short disk. Index worker: `disk_free_low` saves no pause and keeps the queue (claims deferred, 30 s re-check); only the logical limit pauses. Not
stopped: commands a model's shell already runs. `src/control/driver.rs:1` comment fixed. Tests:
`gc::disk::tests::*`, `low_disk_holds_the_turn_and_explicit_retry_resumes_after_space_returns`,
`disk_free_minimum_defaults_and_old_data_limits_still_load`. Cost and checks are in
docs/validation/acceptance.md. Resume: exact-tip default and all-OS CI.

## Chat follows by change hints (#243 stage C; on branch issue-243/chat-events, CI pending)

`src/chat_client.rs` no longer polls once a second: it takes an `events.wait` baseline cursor before
each send, reads Turn/Run/`shell list` facts, then holds one `events.wait --thread` (30 s max, cut to
the `--timeout-ms` deadline) and reads again after every result including `timeout` (safety net: a missing hint costs at most one
30 s window); `more` is drained. No core change, no new operation, no fallback for an owner without `events.wait`
(same-release rule; pre-1.0 policy), no reconnect after owner loss (exit 6 as before). A closed
Ctrl+C channel no longer spins the loop. Tests: `chat_idle_follow_holds_one_events_wait_and_reads_nothing`,
`chat_resync_required_rereads_and_follows_to_the_end`, `chat_state_change_without_a_hint_is_found_after_a_timeout` and the existing `chat_*` suite. Measured numbers
are in docs/validation/acceptance.md. Agent Guide: only the chat sentence changed (models do not
use chat). Resume: exact-tip default and all-OS CI.

## Live model text on `events.wait` (#243 E3 plan A; on branch issue-243/text-deltas-3)

`events.wait` / `shellboy events wait --text` can return unsaved model text in `live_text` with the same
cursor as change hints. In-memory and lossy, with explicit `gap`; held in `ChangeClock`, limited to 64 KiB counted per
attempt and 16 attempts (not a memory bound; see acceptance.md), freed by a guard when the attempt's stream ends. No worker, queue, table or
dependency. Deltas use a separate `text_changed` Notify and `events.wait` completions skip the `changed` notify until
admission closes, so `wait` loops and plain polls are not woken. Past 16 attempts newcomers wait; incumbents keep their previews. Design:
events-and-external-protocol.md 2.5; decisions D-243-2; facts in acceptance.md. Not done: plan B, `status --memory`
reporting, and the IPC client itself. The two flawed landed tests found while validating this (`stopping_run_is_announced`,
`chat_resync_required_rereads_and_follows_to_the_end`) were fixed and shipped separately in v0.10.0; see D-243-3. Other load failures listed in
acceptance.md are out of scope and left to be filed. Resume point: CI on the branch tip, then owner review.

## Unit-length embeddings (#250; on branch issue-250/normalize-embeddings, CI pending)

All provider embeddings are normalized to unit L2 length in the model HTTP client before storage or comparison. Synthetic-vector tests only; no real API. Docs: search design, history guide, agent guide, decisions. Resume: check CI on the branch tip.
## Thread archive (#222 stage 1; on branch issue-222/archive-r2, CI pending)

Migration 32 adds nullable `thread.archived_at` and the partial list indexes
`threads_visible_updated` / `threads_archived_updated`. New operations
`thread.archive` / `thread.unarchive` (up to 200 explicit IDs, `--descendants`
capped at 256 Threads in all, no filter-driven bulk write), `thread list
--archived exclude|include|only` (cursors bound to the mode), `archived_at` in
summaries and `thread get`. Archive is metadata only: `updated_at` is untouched,
a live Run does not block it, and a new Run clears it (`thread_unarchived` context
entry). TUI: Ctrl+A archives the selected conversation with its descendants (or
unarchives in the archived list), Ctrl+G toggles the archived list; the archived
state is shown with words. Design: thread-organization.md "Stage 1 as
implemented"; decisions D-222-1. Stages 2-4 (re-parent, tags, pin) are not started.
Known: Ctrl+A on a subtree of 129-256 conversations overflows the browser's 128-entry
changed-ID set (`src/frontend/browser.rs`), so the list resyncs with a "change could not be
retained" notice; the list is correct, only the notice is misleading. The key choice (Ctrl+A,
Ctrl+G) goes back to the user (D-222-1 follow-up). Resume point: CI on the final SHA, then owner review.
## Change hints `events.wait` (#243 stage B; on branch issue-243/events-wait, CI pending)
## Change hints `events.wait` (#243 stage B; on branch issue-243/events-wait-2, review fixes applied, CI pending)

`Control` keeps an in-memory, bounded (4096 Threads) change clock advanced from
`Control::changed`; `events.wait` / `shellboy events wait` long-polls it (receipt-free, no
DB access, ordinary request slot, models allowed). Cursor = owner instance id + sequence;
other instance or a cursor below the eviction floor returns `resync_required`. Tests:
`src/control/change_clock.rs` units and `tests/events_wait.rs` (ordering, merging, paging,
resume, resync after restart, timeout, disconnect/shutdown, one test per mutation family).
Missing `changed()` found and fixed: queued/held `message.send`, `thread.prune`, `attachment.add` (not live), the post-`next()` commit in the driver (review F1), `run.stop` stopping.
Not done: protocol 3/capabilities (A2), schema (D), live text
deltas (E3, user wants them in Web M1, plan A first). See D-243-1.
## Repeated rejected closed summary (#248; on branch issue-248/repeat-gate, CI pending)
## Repeated rejected summaries (#248; on branch issue-248/repeat-gate-r3, CI pending)

A failed (not cancelled) closed or active summary stage is blocked for the rest of the
Turn under unknown coverage, held Run-locally in `ProactiveBudget` (D-248-1). Visible as
`skipped: blocked_by_earlier_rejection` in `compact list`. Open: finding 2a (over-limit
cached reduce output), known-coverage repeats and empty no-safe-reduction passes (follow-up
issues). Resume: land after CI; #248 stays open until the follow-ups are split out.

## Repeated rejected summaries (#248; on branch issue-248/repeat-gate-r2, CI pending)

Guard remembers deterministic closed and active summary rejections per Turn under unknown
coverage and keeps them through active-only adoptions (D-248-1), with an integration
regression test and a guard unit test. Open: 2a (over-limit cached reduce
output, no code change) is reported in the validation record. Resume: land after CI.

## External RPC contract and schema export (#244 A1/A2/D; branch issue-244/rpc-contract-a2d)

Main contains A1 typed pre-execution rejection and #243 B/C/E3 plan A. This
branch implements the adopted A2 protocol-3 handshake/capability policy, strict
request versus tolerant result records, and D's generated command/result schema
with exact drift test. Dynamic JSON results stay opaque; `events.wait` is not in
the schema map. Focused checks and CI evidence are tracked in the validation
ledger; no completion claim until both CI workflows pass.

## Documentation-only CI skip (#245; on branch issue-245/docs-only-ci, not yet landed)

`reuse` emits `docs_only`; documentation-only main pushes skip the three-OS
cargo checks and run `docs-checks` (language audit and the two document Python
tests). `docs/guides/` (embedded by Rust) always forces the full run. Decision
unit-tested; branch workflow_dispatch proves parsing and the full path. The
skip on a real main push is not yet observed. Details: setup.md.
## Startup app_meta range scans (#219; on branch issue-219/app-meta-range, CI pending)

Startup interrupted-work recovery (`src/app.rs`) used `key LIKE 'compact.pending.%' OR
key LIKE 'compact.inflight.%'` (SELECT and DELETE) and `key LIKE 'wait.pending.%'`
(DELETE). LIKE cannot use the `app_meta` primary key, so each was a full scan of the
summary.part.* / index.* rows. They are now primary-key ranges (`key>='p.' AND key<'p/'`).
Measured on the user's v0.9.0 startup: interrupted_work 1,207 ms, of which 660 ms was
that one SELECT/DELETE pair (49,730 fullscan steps); the after-fix time is not measured
here (unit test checks plan and result equality only). Other LIKE uses on app_meta are
not on the startup path and were left unchanged.

## Branch view (#237; on branch issue-237/branch-view, CI pending)

Branches are Threads (no tables, no migration). `shellboy thread branches [--thread T]
[--limit N] [--cursor C]` (wire `thread.branches`, OperationId `ThreadBranches`, F8
`会話 | 分岐の木`) is a read-only, paged tree of T's family with divergence node, tip
last request, time, size (`path_nodes`; `bytes` null), state, running and
pruned flags. TUI: the inline marker `↳ p/n ⋯ current|branch "excerpt"` after the node
where branches diverge (history item selected: left/right preview, Enter opens), and
the `/branches` panel (`ui/branches.rs`: Enter open, F fork, P prune form, N more).
Bounds: 256 Threads per family, 32 ancestors, 200 items per page, 256 rows to find a
last request, 160-character excerpts, markers on pages of at most 128 nodes. Only
existing glyphs are used (`◉ ↳ ⋯ ├─ └─ │` and their fallbacks). Tests:
`src/history/branches/tests.rs`, `src/ui/branches/tests.rs`,
`ui::history_interaction` branch tests, `tests/thread_branches.rs`. Decision:
D-237-1. Not done: compare, markers on live-streamed tail nodes (they appear on the
next page read), live refresh of an open panel (reopen to read again). Resume point:
exact-tip default and all-OS CI.

## Interactive chat client (#242; on branch issue-242/chat, not yet landed)

`shellboy chat [--thread T] [--until turn-end|run-end|reply] [--timeout-ms N] [--json]`
(`src/chat_client.rs`) is a thin client over existing owner RPCs: no table, event, worker or
queue. One line is one message (trailing backslash continues; `/exit`/EOF leaves); progress comes
from polling Turn/Run state and the Turn's `shell list` rows; the end message prints as plain text.
Ctrl+C = `run stop` of the followed Run (TUI Ctrl+C), second leaves. Exit codes 0/2/4/5/6 as exec.
One wire addition: optional `human` on `message.send` (default false) so a terminal stdin records
`sender.kind = human` like the TUI; piped stdin records `external_cli`; model Origin always wins.
Tests (tests/exec_client.rs `chat_*`): piped JSON session with tool progress and multi-line input,
terminal sender human plus plain output, Ctrl+C stop and prompt exit, timeout 5, run-end and
failed-Turn exit 4, no-owner exit 6. Not tested: `--until reply` end to end (needs a model
shell calling `message reply`), a real terminal and real SIGINT. Resume point: exact-tip default
and all-OS CI.


## Storage vacuum (#238; landed on main 16f39d38, default and all-OS CI passed)

`shellboy storage vacuum [--dry-run]` (standalone, `src/storage/vacuum.rs`): owner.lock
required (refused with `invalid_state` while an owner runs), conversation DB only
(`rag` store untouched), reports freelist x page_size, file/WAL sizes and the free
space needed (temp copy + WAL frames + shm, basis in the output), refuses with `storage_limit`
when short, then checkpoint(TRUNCATE) -> VACUUM -> checkpoint -> quick_check and
before/after sizes. No schema, setting or table change. In-place VACUUM keeps the
file inode, a reader holding the WAL is detected (refused before, error after), so docs-and-rag history references stay valid (unix test). Tests: five unit
tests in `vacuum.rs` and `cli_process::storage_vacuum_cli_*`. Resume point:
exact-tip default and all-OS CI.
## Search speed (#240; landed on main 8b5fc238, default and all-OS CI passed)

Two measured fixes: `searchable` checks the live root first and falls back to the
full rule only when false; `ranked_hits` does one vec0 scan of `min(count, 4096)`
and replays the former k doubling stages over the ordered rows, building hit
provenance only for returned nodes. Tests: `two_stage_searchable_equals_full_rule_on_synthetic_graphs`
and `single_scan_equals_doubling_rescans`. Before/after on the owner-DB copy is
in the #240 comment. Not done: `DELETED_OWNER` cost when roots are false
(follow-up issue); eligibility/witness steps (low share).

## Thread rewind (#236; in progress on branch issue-236/thread-rewind)

`shellboy thread rewind [--thread T] --node NODE` (wire `thread.rewind`, OperationId
`ThreadRewind`, TUI `/rewind [USER_NODE_ID]` = just before that request). Branches
are Threads: the old full path becomes a child via `fork_thread`, T keeps ID and
title and gets `select_path` of the prefix; no table or migration. Refused while T
has a live Run or queued messages (so a model cannot rewind the Thread it runs in),
at an unfinished tool group, or above 200,000 path nodes. Into a summarized range
while originals exist; pruned/reclaimed ranges fail as target_unavailable.
Attachment selections of removed messages are deleted. Result lists shell executions
and child Threads after NODE (count + 20). Cost measured in decisions D-236-1.
Tests: `tests/thread_rewind.rs`. Resume point: exact-tip default and all-OS CI.

## Thread prune (#235; landed on main 90c388ad, default and all-OS CI passed)

`shellboy thread prune [--thread T] --before NODE [--dry-run]` (wire `thread.prune`,
OperationId `ThreadPrune`) releases a Thread's hold on the originals of adopted
summaries and spills (nested included) before NODE. No schema change: it sets
`replacement.state='pruned'`, bumps `root_revision`, enqueues a history `gc_job` and
marks the same maintenance work thread delete marks. Reachability: pruned
replacements are skipped in the GC provenance lookup, the sweep revalidation and
`searchable`; Turn ownership no longer protects a source of a pruned replacement
the same Thread holds. Replacements held by other live Threads are skipped and
counted; originals on other paths, pins and receipts survive. `history get` of a
released original and `compact --restore` of its summary fail with a pruned /
not-retained error. Tests: `tests/thread_prune.rs` plus a restore-guard unit test.
Resume point: exact-tip default and all-OS CI, then integration.

## macOS-only local test failures (#234; landed on main b278088a, default and all-OS CI passed)

Root cause for both tests: the native-shell guardian (`src/shell/unix_lifeline.rs`)
closed inherited descriptors by walking `0..sysconf(_SC_OPEN_MAX)` on macOS (no
`close_range`). With a raised soft limit (`ulimit -n` 1048576 on the dev machine;
256 on CI) this takes long, so the guardian kept `owner.lock` after an owner kill
(restart: "data directory already has an owner") and shell start was delayed (the
`tui_recovery` merge test). Reproduced by `ulimit -n 256` (pass) vs `1048576`
(fail); env, locale and HOME were not factors. Fix: macOS lists open descriptors
with `proc_pidinfo(PROC_PIDLISTFDS)`; the walk remains the fallback. Unit test
`close_from_closes_open_descriptors_without_walking_the_limit`. Resume point: CI on
the final SHA, then owner review.

## Compaction marker and post-compaction input (#230; landed on main 57421d61, default and all-OS CI passed)

`compact list` adopted summaries carry `post_compaction_input_tokens` and
`post_compaction_attempt_id`, derived at read time with no storage (D-230-1). The
conversation shows one collapsed `⬦` row per adopted summary (auto and manual,
En/Ja) and a `⁂` note after the response that triggered a skipped, failed or
spill-only automatic attempt; see [tui-presentation](../design/tui-presentation.md).
No 10% growth rule exists in the product, so the note states the eligible-content gate
(D-230-2). Not verified on a real terminal or a live provider; synthetic render
and read tests only. Resume point: CI on the final SHA, then owner review.
## Summary parts reader and GC (#232 C1, #233; branch `issue-232/parts-reader`)

Reduce parts now store `sources` (ordered union of inputs) and parts store
`stage`/`round`; the summary node stores `summary_reduce_keys`. The summary-cache
sweep also collects parts whose `sources` is missing, empty or invalid.
`history get --node SUMMARY --parts` reads them (CLI only; the TUI form gained
the matching `parts` field). S2 (fork reuses parent map parts) is tested and
holds. Resume point: CI on the final SHA, then owner review. TUI view is later.
## Summary part size and reduce rounds (#231; implemented, CI passed)

Migration 31 adds nullable `thread.segment_chars` / `thread.reduce_rounds`; the former constants
`SEGMENT_CHARS` (64,000) and `REDUCE_ROUNDS` (4) resolve `[compaction]` -> `connections.<name>`
-> `thread set --segment-chars/--reduce-rounds` -> `compact --summary --segment-chars/--reduce-rounds`
like the #229 threshold (bounds 2,000..=1,000,000 and 1..=16, D-231-1). Results and `compact list`
metrics record the values used; the dry-run echoes them; the Agent Guide documents the
observe/change/re-measure method without target numbers. The upgrade checker now targets schema 31.
Independent review found no code bugs; doc fixes applied. Default and all-OS CI passed on the final tip (run IDs in the hand-off). Resume point: owner review and landing.

## Per-Thread auto-compaction threshold (#229; implemented, CI pending)

Migration 30 adds nullable `thread.auto_compact_at`; `thread set --auto-compact-at N|0|''`
overrides the connection / `[compaction]` threshold per Thread (design:
[compaction](../design/compaction.md)). The upgrade checker now defaults to public v0.8.3 (schema 29)
and target 30. Resume point: CI on the final SHA, then owner review.

## Active-attempt recovery index (#219; implemented, CI pending)

Migration 29 adds the partial `model_attempt_active_recovery` index so startup
`interrupt_previous_attempts` no longer scans every attempt. Measurements and
decision: [acceptance](../validation/acceptance.md), [decisions](decisions.md).
The upgrade checker now defaults to public v0.8.2 (schema 28) and target 29.
Resume point: CI on the final SHA, then owner review.

## Welcome logo (#228)

Empty-thread welcome shows a 39-column ASCII logo with five info rows (version, model, cwd, config, data) when the body is at least 64 columns by 7 rows (inner); otherwise the previous vertical welcome. Resume point: CI on the branch tip, then owner review.

## Automatic compaction attempt record after post-commit failure (#226; implemented, CI pending)

Implemented per the [adopted design](../design/compaction.md#automatic-attempt-receipt):
a provisional `unknown` record in the witness transaction, a fixed-size stage fact
(and the calibrated provisional pending target) inside each stage's adoption
transaction, W2/W4 keeping the facts, the two uncalibrated call sites recorded
and checkpointed, and Thread deletion removing the witness. No new table, key,
worker or migration. Synthetic fault-injection tests and the measured per-stage
cost (210-249 us, debug build) are in the design and in the validation record.
Resume point: CI results for the final SHA, then owner review.

## Partial-spill summary cancellation (#215 review follow-up)

An additive fix on top of the author tip preserves committed spill/source metadata
when a later summary is cancelled. The attempt records adoption, summary rejection
and cancellation, persists the usual guard and pending calibrated target, then
returns the original cancellation error. Deterministic closed- and active-spill
regressions hold the summary HTTP response pending while stopping the Run.
On macOS through `rust-slot`, both cancellation regressions, all 16 proactive
integration cases, `cargo check --locked --tests`, formatting and strict
all-target Clippy pass. Exact-tip default/three-OS CI results are reported
separately on #215; no live provider, installed binary or owner data is used.
Storage-failure/remeasurement recovery is a separate
unverified risk, not claimed fixed by this follow-up.
## History GC budget resumption (#225; in progress)

Adaptive history stages retain oversized indivisible nodes, and an in-memory GC snapshot is visible in the F1 guide. Index deletion remains atomic with tombstoning because retry-fee observations do not filter tombstoned jobs. Retained receipt and TEMP mark cleanups are counted in the F1 snapshot (review HOLD follow-up). Deferred batches regrow after pressure ends, with backoff for failed growth. Focused macOS tests and synthetic sustained writes pass; final-SHA default and all-OS CI results are reported on #225. Resume point: fast-forward main after CI, or address CI failures.

## Startup timing CLI (#212)

Implemented read-only `shellboy startup [--last N]` over bounded owner diagnostics, with no owner startup or new storage/workers. W8 review found the SemVer prerelease comparison defect (`0.7.2-rc.1` to `0.7.2`); a follow-up now uses SemVer ordering and adds RC/final, reverse-direction, and build-metadata regression cases. On macOS via `rust-slot`, formatting, all 15 startup-related unit tests, the synthetic-log CLI integration test, strict all-target Clippy, `cargo check --locked --tests`, test-layout, and diff checks pass. Regression cases cover RC-to-final, reverse direction, and build metadata. Default CI `41756884318` and all-OS CI `41758068617` pass on source-code tip `3b3c2e3d2fbc5bc2a40244abda4ae086ae7ed643`; a later documentation-only validation note is being checked on its own final tip.

## Shell unknown argument policy

Warn is the default; strict rejects individual calls. Argument failures no longer cancel otherwise valid calls in the same group. See [Control design](../design/control.md#shell-argument-policy). Three-OS CI and independent review are pending.
## Nonblocking terminal capability queries (#192, implementation pending)

The adopted target removes `ui.ambiguous_width` and measures on every launch
without delaying the first frame. The capability reader, asynchronous cache
updates, input filtering, config removal, release note and requested fake
terminal tests remain unimplemented. Some glyphs are rendered directly as Unicode
East Asian Neutral rather than ASCII; arbitrary terminal behavior is unverified.


## #194 step 1: "answer" renamed to "end message" (branch `issue-194/step1-end-message`)

Public names only, no behaviour change, no aliases, no migration (internal
column `turn.answer_node_id` keeps its name): Run/Turn details, wait Turn
snapshot, `status` items, interruption context and exec diagnostics now say `end_message_node_id`;
ThreadList/Get say `last_end_message`; `history get --end-message-only`
(`HistoryGetArgs.end_message_only`, cursor scope `history.get.end_message`).
The F6 field label is `終了メッセージnode ID`; the `回答` row label is unchanged.
`message get` keeps `answer_node_id` (and its `回答node ID` label) until step 2.
The `status` item field is shared by all kinds, so message items also say
`end_message_node_id` (the assigned Turn's end message) until step 2 replaces
them with `reply_node_id`. Resume point: step 2 (schema 25 and the reply core).
## Request input byte accounting (#186, branch `issue-186/input-byte-accounting`)

Each conversation attempt saves measured UTF-8 bytes of its sent body by source
(13 categories, exact sum) as `input_bytes` in the attempt manifest; no table,
migration or setting. `usage get --attempt` and ungrouped `usage get`
(`latest_request`) expose it beside provider-reported tokens, and F6 shows it
for each model answer (approved option 3). See
[input byte accounting](../design/input-byte-accounting.md). Rebased onto main
after #180; replay category uses #180's `spill_marker`. Next: 3-OS CI, review.
## Signed reasoning and history edits (#182, branch `issue-182/thinking-edit-guard`)

Every replacement now keeps reasoning before its earliest edited position and
stops reasoning after it (`history::select_path`, epoch plus `app_meta` kept
set). Proactive compaction summarizes earlier Turns first, then the active Turn
as one summary carrying the latest tool round as text (#181's epoch advance and
retained suffix removed). Spill and trims wait for a closed tool loop; overflow
before that uses the active-Turn summary. A documented thinking-binding 400 is
resent once with reasoning dropped and recorded. Design:
[compaction](../design/compaction.md#summary-adoption),
decision D-189. Validation: see acceptance. No paid provider call. Next:
coordinator merge; real Claude behaviour remains unvalidated.

## Final benchmark after #183 (2026-11-03, branch `bench/final-2026-11-03`)

Paid real-model before/after (same day, back to back, release builds, N=1):
main `c090fa79` 42.81% vs `2669c1ba` 79.43% cached/input excluding the first
request; uncached input -55%. Other agents reuse the 2026-11-02 #151 rows (not
re-measured). Fake-model CI resource runs 41552141436 / 41553439861 show no
material change. Report: [bench-report-2026-11-03](../validation/bench-report-2026-11-03.md).
Next: none for #183; further agent re-measurement needs a new approval.
## Nested item-row indentation (#179, rebased on `4a302c9d`; validation pending)
## Nested item-row indentation (#179, rebased on `ee1c1c37`; validation pending)

A shared presentation helper adds two-space hanging indentation to nested body
rows while preserving span styles and viewport widths; below three cells it
omits indentation rather than overflowing. Conversation body/reasoning
hints, opened owned-work notices and captured output, pending-input excerpts, and
management preview bodies use it. Compact queue excerpts remain single-row and
clip to width. Headers, event/tool rows, notices and source-preserving guide
prose keep their existing structure. Bilingual narrow/wide
regressions cover evicted/Details hints, the shared indenter and management
preview. Local cargo checks and exact-tip CI remain pending.
## Reply-expected messages design (#194, awaiting approval)
## Reply-expected messages design (#194, adopted, not implemented)

Branch `issue-194/reply-design`: the design
[reply-expected-messages](../design/reply-expected-messages.md) is adopted with
the user's answers to all 17 questions (Q2, Q11, Q14 individually; the rest as
recommended; option B for the glyph) and the `exec --result
reply|turn-end|run-end` design, including the user's rules that an empty end
message is a successful empty result (exit 0, even with `--schema`) and an
Esc-ended Turn has none
(exit 4). Judgements made without an explicit answer are
marked in the memo and logged in decisions. Documentation only; nothing is
implemented or verified. Resume point: implementation step 1 (rename "answer"
to "end message") on a new branch, then steps 2–6 in order.

## Saved Turn context line (#183, branch `issue-183/append-context`)

The per-request `Shellboy context v1` tail item is now a saved `context` node,
appended at the Turn start, after a mid-Turn setting change and after a
replacement removed it; requests within a Turn are strict appends. Loopback
evidence and checks are in acceptance; 3-OS CI 41545744676 passed on `d71c1e76`.
The approved paid re-measurement (#151 harness, `gpt-6.1-terra`, N=1) gave a
cached/input ratio of 84.34% excluding the first request, against 49.76% on main
`c090fa79`; details in acceptance and on #183. Paid cache-hit re-measurement (#151
conditions) awaits the user's approval.
## Mid-Turn summary design (#181, awaiting review)
## Mid-Turn summary design (#181, implementation on hold)
## Mid-Turn active-Turn summary (#181, branch CI pending)
## Recovery trim keeps Turn inputs (#185, stacked on #181)

Branch `issue-185/keep-turn-inputs`: the overflow-recovery maximum omission now
retains every user message of the active Turn (request and mid-Turn messages)
verbatim, and its notice says so. See
[compaction](../design/compaction.md#limits-and-readback).

## Mid-Turn active-Turn summary (#181, branch CI passed)

Proactive compaction now replaces the oldest eligible run of whole groups inside
a long active Turn with one developer summary instead of the ordinary summary,
keeping the request, later user messages and the latest complete tool group
onward. Adoption starts a new reasoning epoch. See
[compaction](../design/compaction.md#other-path-edits). No
migration or setting. 3-OS CI run 41535174896 passed. Next: merge sequencing with
issue-183/append-context and #180 (coordinator). #182 is separate.
## Revisit as a delivery timing (#187, rebased on fd23d321; CI in acceptance)

Revisit is `message send --deliver complete`: an ordinary message held as a
receipt and released into the receipt path when the Thread's live Run would
complete, or delivered immediately when none is live. It never outlives its
Run: stop, shutdown and recovery wait hand it to the ordinary held-input rules. `--deliver now` replaces
`--now`. The `revisit` commands, `revisit` event kind, per-Run app_meta state,
`limits.revisit_max_per_run`, `revisit_limit_reached` and the Revisit capture
diagnostic are removed. Migration 24 drops the old metadata and adds
`receipt_run_completion`. Validation status is in acceptance.
## F8 action list scrollbar (#176)

The grouped action list uses the shared popup list and scrollbar. Section
headings remain display-only; selection, marker, colors, labels, and input
routing remain unchanged. Synthetic viewport checks and native CI are recorded
in the handoff; physical-terminal behavior remains unverified.
## #177 Tool Row Disclosure and Click Targets

Command and Details previews follow tool-row disclosure. Mouse toggles are limited
to tool and notice rows; user, assistant, and received-response rows remain inert.
The running-work section keeps its independent click behavior. Links and key
handling are unchanged. The branch is rebased onto current main (fd23d321, with
c090fa79 as an ancestor). Formatting and the focused presentation (24), Details
(2), and history-interaction (15) tests pass. The branch is pushed on `issue-177/tool-row-disclosure`. Final-tip GitHub
Actions run `41561161744` succeeded across Windows, macOS, and Ubuntu on the
UI/code/test SHA `499e764407`. This commit only updates the validation record;
no UI code, symbols, or wording change.
## DB worker activity statusbar (#190)

The user approved the right-edge indicator with a strict greater-than-one-second
visibility condition, localized English/Japanese strings and help, and no new
footer row. The implementation uses a separate in-memory snapshot/watch path.
Local formatting, `cargo check --tests` and focused tests pass. Handoff is gated
on a rebase to current `origin/main` and green three-OS CI; record the exact
commit and CI run on #190.

## Paused index consumption (#173)

The consumer deletes paused pending/failed work without provider requests,
replacing #164 admission blocking and persisted cleanup cursors. Scope-all and
Thread-scoped preview/backfill can recover unindexed sources.

## Index-source GC scan (#164, branch CI pending)

`GcService::collect` found deleted/payload-less nodes owning index rows with a
correlated embedding_job scan per node (measured 64-210 s DB jobs on the user's
owner, every other DB job queued behind). Migration 0020 adds `jobs_source` and
the partial `nodes_index_gc`; the query is unchanged and now seeks only
deleted/payload-less nodes. Plan asserted in `gc::tests`; see acceptance.
## Dead delivery retention (#170, in progress)

History maintenance incrementally removes terminal-Run pending deliveries and
only unreferenced shell completion events. Rebased after #163 onto 72f163d5:
#164 retains schema20 and event retention uses schema21. Fresh-tip checks and
CI are tracked in the handoff; prior CI did not test the restack.
## DB worker lanes and background step budget (#171, design review)
## DB writer occupancy (#171, design revision 2 in review)
## DB writer occupancy (#171, implemented; branch CI pending)

Requester contract and backend safety net per the [storage design](../design/storage.md#db-writer-occupancy-requester-contract-and-backend-safety-net-171):
background DB work only through `BackgroundRequester` units with a declared
bound, one outstanding unit per requester, signal- or deadline-driven
maintenance (no 60 s GC timer, no 30 s paused-index poll), schema22 logical
usage counters (O(1) capacity gate) and the pending-delivery operation index,
`storage status` on a reader connection, foreground/background lanes with
strict alternation, and the conditional step budget with `db_job_budget` /
`db_job_no_progress` diagnostics and no-progress state. Occupancy visibility is
implemented on the #190 branch; heavy foreground jobs (#172) remain separate.
See acceptance.

## Bounded index wake-delay read (#164, branch CI pending)

`read_next_delay` no longer scans queues while the profile (not only the endpoint
family) is paused, walks pending jobs per eligible space through jobs_ready with
a 256-row bound and 1..30 s conservative fallback, and reads bootstrap rows by
byte-exact key range. Focused macOS checks passed; see acceptance.
## DB job timing (#164)

Slow accepted DB jobs now report a bounded call-site identifier, queue wait and
execution time via best-effort diagnostics. No conversation content is logged.
Synthetic checks cover fast and slow jobs, privacy and emission limits; CI and
integration are tracked separately in acceptance.
## Drain while paused (#164, superseded by #173)

The #164 hotfix blocked automatic history admission while paused or while
`auto_history` was false. Its persisted cleanup state discarded pending automatic
jobs, their `index.input.*`, automatic `index.bootstrap.*`, and pending
`index.auto.*` in 128-row/key transactions, and reported
`discarded_auto_pending` in `index status`. #173 replaces that behavior with
paused-consumer discarding and removes that status field. The separate #164
`read_next_delay` fix remains in place. Validation used synthetic temp-DB tests;
real large-backlog behavior was not measured.

## Automatic compaction activity (#165, in progress)

The selected footer uses the existing activity snapshot to distinguish active
proactive compaction from explicit context-edit waits, using the reported trigger
and actual start time. A bounded diagnostic event pair supports timing analysis.
Validation and outstanding physical/CI coverage are recorded in acceptance.

## Attachment MIME and recovery (#158, in progress)

The v0.5.0 and v0.6.0 synthetic loopback reproductions both resend historical
attachments; moving the rejected external file or explicitly excluding it before
retry recovered the v0.6.0 fixture. Content-based MIME classification and
recovery regression coverage use content-based MIME detection. The user approved
and the implementation uses the existing unavailable notice for unknown binary
attachments. Focused macOS checks passed; branch CI and integration are pending.
See acceptance for confirmed checks and untested cases.

## Proactive compaction retries (#153)

A non-adopted proactive attempt no longer disables its entire Run. Retry requires
provider-reported input growth of ceil(auto_at_tokens/10), with all existing
unknown/stale usage checks and ordinary summary protections unchanged. New
synthetic loopback tests cap tool calls at nine and check same-Run adoption after
a rejection, bounded repeated failures, and missing/decreasing/insufficient usage.
Review follow-up records reducing spill-only success even if the small summary is
rejected, retaining summary failure usage and the retry gate. The current Turn's
model prose and reasoning still cannot be summarized by this path; this is a
separate unresolved limitation, not a new design decision. Updated tests and CI
results are recorded separately in acceptance.
See acceptance for evidence and untested cases.

## #152 Status Surfaces And Detail Headings

Application-owned cache percentages, attachment status/failure guidance,
empty-conversation prompts and F6 field-group headings follow UI language. As
requested, the empty input border no longer has an attachment hint; the welcome
hint is retained. User/provider labels and values, attachment identifiers/paths,
copied values and glyph width fallbacks remain unchanged. The UI audit queue is separately enumerable;
its pending count is not a Stage C zero gate. See validation for evidence and
remaining checks.

## Request inspection (#137)

Branch issue-137/request-inspect adds `shellboy thread request`, a standalone
read-only client that rebuilds a Thread's next request or a saved attempt's
request without sending it. Attempt manifests now record the replayed path
witness and cwd. tests/request_inspect.rs checks byte equality with what a
loopback model received and that consecutive tool-loop requests repeat the
previous items except the trailing context line. Used on a copied user database
for the 2026-11-01 cache stall: all consecutive requests of the two affected
Threads were append-only (body sizes matched the saved byte counts), so the
stall is provider-side; see the decision record.
## macOS frontend CI readiness (#138, CI half)

The paired-header/browser fixtures establish a committed title baseline through
real CLI/Changed rather than assuming an initial tick produces CurrentView.
Windows run41342038037 attempt1 exposed that the previous readiness boundary
could wait forever after idle activity stopped polling; its retry passed.
The delayed real-update regression holds the matching committed snapshot until
the browser adopts the title, then releases and verifies selected adoption.
All 16 shared-snapshot/count/no-reload assertions remain unchanged; no timeout
or product behavior changes. Qualification and failure history are tracked in
[frontend stability](../validation/frontend-stability.md). Three consecutive
Windows passes at the same SHA (all-OS dispatches) are required before handoff.
Local checks and exact-SHA CI evidence are reported separately; the earlier
Linux/macOS passes do not qualify the new candidate. W3's separate local-only
investigation is outside this change.
## Resource-usage guide (#116 stage 3)

The English `shellboy/resource-usage` guide publishes stage-1 and stage-2
observations from run 41307629104 with exact measured source, binary hash,
agent versions, runner/date, process/feature differences and reproduction.
It separates the two jobs' runners and startup definitions; it makes no ranking
or real-model claim. The new bundled reference guide retains existing IDs and
requires no owner or API. Source measurements are verified public artifacts,
not new benchmark executions; branch qualification is recorded in acceptance
and the exact-SHA CI handoff. Stage 2 at `4d6f128a` supplied the input; the guide
branch is rebased onto its integrated equivalent on main `3faff898`.

## Schema 18 release-upgrade validation

The synthetic upgrade helper defaults to published v0.5.0/schema 17 and candidate
schema 18, while retaining explicit historical paths. A macOS arm64 run with the
verified public binary and an exact-source candidate passed the 17 -> 18
fixture; native Linux/Windows binary upgrades and future releases remain
untested. See acceptance for evidence; branch CI and independent review precede
integration.

## v0.5.0 published

The reviewer published annotated tag `v0.5.0` at main `02fda155` on 2026-11-01.
Native release builds, assembly and publication passed; candidate installer
checks passed on four OS/shell combinations. Public checksums verify all five
files. The reviewer replaced the installed binary after backing up data.
[Publication](publication.md#v050-publication-2026-11-01) records the runs and
byte comparisons; [acceptance](../validation/acceptance.md#v050-publication-validation)
records the macOS synthetic upgrades and untested public installer/Linux/Windows
upgrade paths.

## Windows CI speed (#136)

Branch issue-136/win-speed: per-test durations in timing results, cached bundled
docs catalogue, one-commit index fixture inserts, and Defender exclusion plus
`TEMP` on the work volume for the Windows job. Windows Tests step, Windows-only
four-thread runs (seconds): before 462/572/655 (docs-test 59-106 s, index test
47-69 s); code fixes alone 546/558/621 (runner variance dominated by build
195-293 s); with runner I/O change 295/322/391 (Clippy 119-139, timing gate
16-19 versus 42-89). Resume point: review; final three-OS run on the final SHA.

## Compaction summary request usage (#133)

Branch issue-133/summary-usage records provider-reported usage (input, cached,
cache_creation, output; unknown stays unknown) of every compaction summary
request in one `app_meta summary.usage.<thread>.<uuid>` record per compaction
(D-020; migration 0018 only extends the GC accounting index). `usage get` adds a
separate `compaction` section (coverage `summary: recorded`); `compact list`
events carry `metrics.summary_usage`. Design in compaction.md, evidence in
acceptance. Resume point: review and integration of that branch.

## Prompt caching hint (#127)

Branch issue-127/cache adds the common cache hint (`dialect::CacheHint`) and
connection `prompt_caching` (default true, opt-out). Messages gets explicit
5-minute `cache_control` on the last tool, the system block and the conversation
tail before the per-request context line (3 of 4 breakpoints; no top-level
automatic caching, see the #127 decision); Responses and Chat send nothing new.
`cache_control` is a reserved Messages `extra_body` key. Saved usage gains
`input_tokens_details.cache_creation_tokens`. Fixture evidence in acceptance;
3-OS CI on the pushed branch and the approved live check (second request
cache_read > 0) remain. Resume point: review and integration of that branch.

## Proactive threshold compaction (#125)

Branch issue-125/proactive adds `[compaction] auto_at_tokens` (default 200,000,
connection override, 0 disables). At the next safe request boundary after a
completed attempt whose provider-reported input tokens reach it, the Driver runs
the argument-free compact; one non-adopted attempt ends proactive tries for the
Run. Records reuse `automatic_trim_attempt` with `reason=proactive_threshold`,
visible in `compact list`. No estimate, table, worker, queue or timer. Design in
compaction.md, D-019 in decisions. Local evidence is recorded in acceptance;
3-OS CI on the pushed branch is the remaining qualification. Resume point:
review and integration of that branch.

## Footer context size (#130)

Branch issue-130/ctxbar shows `↑入力/閾値 ↓出力 キャッシュ%` at the end of the footer's
first row from the saved latest-attempt usage. The existing bounded
`read_context_usage_tx` now also runs inside the current-view snapshot; the
threshold is `auto_at_tokens_for` of the view's connection at render time. No new
query, table, worker or clock redraw. Guide: tui.md "Context size in the footer".
Local unit/render tests only; 3-OS CI on the pushed branch is the remaining check.

## Historical v0.5.0 release preparation
## Compact read-only forecast (#113)

The author branch adds CLI compact --dry-run for default, summary, spill, trim,
omit and maximal, routed to compact.preview on the existing presentation pool.
No receipt, queue, model request, marker/spill write or path adoption is used.
Forecasts reuse canonical pure policy and replay size; generated summary length
is unknown and collection overflow is unavailable coverage, not false success.
Read coverage is bounded to4096 combined nodes,512 Turns,8MiB input text and28
collection statements. Backward indexed ancestry avoids lifetime seed scans.
Registered tests include real held-writer IPC with a counted loopback endpoint.
Current local evidence passes14 unit cases,1 registered IPC case and strict tests
Clippy. Final exact-source standard/native3OS CI remains pending. No real
provider/user data is used, and no full local standard suite is claimed.


## #172: asynchronous receipt pressure (in progress)

The user rejected temporary `storage_limit` on a partial cleanup. Admission now
waits outside the writer for bounded background receipt windows and retries
after each; only an exhausted pass that still lacks capacity returns the
existing error. Concurrent writes restart an exhausted pass. The existing
accepting UI status is retained. On macOS against the pre-landing #171 branch,
`cargo check --tests`, 10 receipt unit tests (one ignored), eight waiting and
fingerprint tests, five run-action tests, six AGENTS/reference tests, one
accepting-footer test, 170 Python tests, test layout, formatting and five
focused integration tests passed, as did two draft and first-send tests and one
attachment-plan test. The exact usage sum and elapsed time remain unbounded.
Rebased onto #171 landing `c090fa799`; the activity migration is 23. Combined
post-rebase Rust, schema-upgrade, footer, GC and focused integration checks
passed on macOS; three-OS CI remains pending. Synthetic write-step
remeasurement against the landed schema 22 is recorded in
[acceptance](../validation/acceptance.md#activity-index-write-cost-after-171-landing-2026-11-03-synthetic).

## v0.5.0 release preparation

Preparation is rebased without conflicts onto main `a3e00bed` with #101, #117,
#120 stage1, #119 extras and #121 context role included. Package/lock version is
0.5.0; notes cover E/F/G, shell labels, headless owners, usage, scrolling reversal
and connection-specific settings. Current configuration guides and source match
the notes; Claude via LiteLLM recommends context_role=user. Stage1 adds no native
Messages/opaque provider-block support. Final branch checks/CI precede handoff.
The broader #41 and unmerged followups are not claimed complete. Candidate
validation is planned in [publication](publication.md#candidate-validation-plan-not-results);
reviewer dispatch and actual publication are separate. Release-artifact builds
and installers have not run. Private macOS0.5.0 binary at source0c9535fe passes
public14 -> 17 and staged synthetic16 -> 17 PTY upgrades, preserving saved data,
ledger/index facts, pending work, usage and RAG3, plus mock exec/clean shutdown.
Nine SQL/WAL unit tests pass. Public v0.4.0 is schema14, not16; staging is labeled
synthetic. Preparation-branch native3OS CI and exact final-candidate upgrade checks
remain pending; maina3e00bed's CI41266782750 attempt1 is green but is not the
preparation branch's qualification. Build/release/tag/install need separate
explicit permission; this task performs no new local Rust build.
## Retained source observation (#108, qualification pending)

Author wiring now extends G's retained detail/current metadata split to relation
and search references, shell pages and completed waits. Uses the existing
inspection admission owner/presentation pool, history observation and exact-ID
raw/lifecycle batches; no new worker/queue/command/schema. Shared metadata budget
is256KiB, <=200 targets and <=4 SQL statements; original query/body/cursor/outcome
remain immutable, refresh never repeats search/raw/wait. G base811852f is retained
in history; current preparation is rebased onto #107 main03bf8570.
Lightweight qualification passes check --tests, retained14/raw3 at sourced225f8ec,
and registered IPC2 at test-only correctionf78663e4. Source/type and test operation
ID failures remain in acceptance. Full standard/native CI are pending on the
pushed branch; #107-main rebase and both-family focused qualification pass.
Refreshed exact-source standard/native3OS CI is still required before handoff.
Reviewer priority requires returning to release preparation when #117 lands.

## G latest-main admission batch

G54e377b is published; native3OS CI41251630243 succeeds: Linux2329/0/34,
macOS2328/0/35 and Windows2191/0/26. Reviewer6550616411 and the user's latest
instruction approve the single G main batch after latest-main standard and
exact-integrated-SHA3OS checks. Mergef96f5a2 includes main4035457 with
#72/#97/#112/#114, without textual conflicts. This merge is not qualified by
54e377b's older results. A fixed-date navigation fixture crossed the normal seven-day GC cutoff in
v32/v33; test-onlyfbf0d5c uses one fresh captured UTC instant without changing
GC, retention, assertions or watchdogs. Its focused verification passes1/0.
Final full-standard/exact-SHA qualification and the authoritative admission
transition are reported on [#41](https://github.com/tya5/shellboy/issues/41).

Known context/latest-compaction lifetime growth and query/catalogue followups
are tracked in #115 by explicit reviewer/user decision; they do not block G and
are not claimed fixed. #107–#109 registration remains a separate coordinator
batch after G main. No new release, install or user-data change is part of G.

## Historical G54e377b qualification before final admission

Production source5ba1cdd passes native standard2326/0/35 (library1350,
integration957, termination12, crash7), Python71, layout95/watchdog, formatting
and strict all-target Clippy. The17 tested Rust file hashes were checked before
splitting design485be1b, header339223e, SQL witnesses5244ebe, retained history
and pending-cursor fix e7e4602, and production P3 collector5ba1cdd.
Test-only7984c0c sends11 existing mutations through public local IPC with exact
origin/operation IDs; the actual F8 suite14/0 and strict all-target Clippy pass.
Synthetic GC/path preparation is still labeled synthetic, not claimed CLI GC.

Native popup-wheel smoke at80x24/140x40 passes Help, catalogue, unsubmitted form
and docs-list structured metadata down/up, retains draft, and keeps synthetic
node count0. Binary9fef9ea6 is unchanged throughout. Earlier failed preflight
v28 incorrectly required a footer hint that disappears for a nonempty composer;
v29 fixes only that driver predicate and preserves all movement assertions.
No real provider/clipboard/user-data use. P6a8bbcf0 remains the source-qualified
original-reader/cache count checkpoint; relevant original-reader/wheel code is
unchanged. No new timing or variance gate is introduced.

The final profile-integrated standard on6c8eeca exits0:2326/0/35, Python71,
layout95/watchdog/fmt/strict all-target Clippy (v30). The G-only65-commit
gitleaks scan throughdeeb2b0 finds0 leaks. Reconciled G1–G11 and per-route
evidence in the current plan; older open paragraphs remain historical.
Latest main1ac2277 (#106 driver retirement/accepted stop) merges cleanly
at8f0ad72. Its announced sequential standard v31 exits0:2328 passed/0 failed/
35 ignored (library1352, integration957, termination12, crash7), Python71,
layout95/watchdog/fmt/strict all-target Clippy. Only development/validation docs
changed after that code freeze; src/scripts/Cargo/workflow diff against8f0ad72
is empty. The independent read-only completion audit found no retained-G product
blocker; it does not replace native checks. G1–G11 local evidence is reconciled.
G review/publication, exact-source3OS and main admission remain open. Offloaded #107–#109 are not G completion gates.
The actual adapter/type handoff is #107 comment6549946520, linked from108/109;
it explicitly distinguishes missing batch APIs and test-only helpers.


## Historical pre-v27 offload checkpoint (superseded by qualification above)

The2026-11-01 user explicitly authorizes independent issues outside #41, with
non-overlapping files/functions, countable completion and G ordering. #107 owns
saved list/status work; #108 owns remaining retained reference/page/wait work;
#109 owns confirmation invalidation and external/native snapshot labels. Each
reserves active G/shared files to the coordinator and requires G main before
module/typed glue/test registration and integrated qualification. Preparation
may be parallel; unregistered modules are not a passing implementation.

G keeps its existing inspectors, in-progress retained HistoryGet/List, reader/SQL
hardening, P3/count and final review/exact-source3OS/main gates. Local agents
prepared header scalar bounds and honest lifecycle/context cost tests in G-owned
files, then stopped editing; their private patches are preserved. Those additions
are not yet compiled. History's previous v25 checks passed domain4/capture2/
cache1/UI15/actual frontend13 (35 total), but strict Clippy found one collapsible
if. The correction, immutable opened-page preservation, readonly initial history
routing and header/query additions are newer unqualified source. No current full
standard or P6 success is inferred from earlier checkpoints. Next: format and
run one announced shared-target pipeline on the combined stable source.


## Historical G native P6 count checkpointa8bbcf0

Four native Unix PTY cases pass at80/140 columns for keyboard/wheel:600 events
per10s,65536 original bytes,219–241 draws, zero warm-reader rebuilds; peak1493
rows/446375 bytes stays within cache bounds. Keyboard UI+draw p95 observations
are8.599/8.777ms versus original36.836/39.427ms; wheel6.132/12.485ms has no
supported original baseline. Durations do not gate acceptance. Private source,
raw terminal/results and hashes remain local; instrumentation restores exactly.
At this checkpoint the shared target/debug/shellboy held private instrumentation.
The later v29 popup smoke uses a rebuilt ordinary binary (hash in acceptance).
Installed binary is untouched. See acceptance for exact source/hash/counts and preflight failure.

P6 is a qualified checkpoint, not all G: remaining saved routes, header/SQL bounds,
shared-consumer P3, all-popup native wheel and review/three-OS/main gates remain.
No new build directory/copy, dependency, product instrumentation or push.


## G latest-main integration78abbf8: qualification running

The G branch now includes origin/mainca317a8 (#88 saved notification links and
#97 exact command-description/source behavior). Both operation-form/help and
notification-reference PTY procedures survive the setup-document conflict;
measurement instructions use the shared target directly rather than executable
copies. Driver, preview reader/streams/tools, conversation insets, serve and OS
signals match main byte-for-byte. Index auto_history guards remain in place.

The announced shared-target `RUST_TEST_THREADS=2 sh scripts/check.sh` exits0:
Python71, layout95/watchdog, formatting and strict all-target Clippy pass; native
Rust2308 passed/0 failed/35 ignored (library1332, integration957, termination12,
crash7; main/three examples0). Evidence: private
issue-41-g-mainca317-standard-v21.log. Rust source78abbf8 remained unchanged
through the check;21342a9 only records documentation. No three-OS claim follows.
Continue the complete G saved-route inventory, header/SQL bounds and P3/P6/native
gates. P6's new private driver preserves historical baseline evidence, uses the
shared target directly, restores temporary instrumentation with hash checks and
replaces superseded latency/bin gates with source/event/frame/cache counts.
Only that driver's syntax/count-policy checks pass so far; no current native P6
result is claimed. No push, main admission, installed binary or user data change.


## G latest-compaction display resource envelope

Source18b2b5f implements design7e87880: canonical compaction capture is shared
with a display-only SQLite value/progress envelope and pre-copy text budget.
An owned limit makes only `last_compaction` unknown with a field witness; other
Thread facts remain live and full CLI readback stays unchanged. The guard
restores connection limits and removes its callback before the shared snapshot
continues. This adds no schema, worker, queue or public API.

Native macOS readback15/0, actual frontend inspection12/0, strict all-target
Clippy and layout95/watchdog checks pass. The source/oversize/aggregate/cleanup
cases include continued queries in the same transaction and real ThreadSet
refresh with an oversized compaction record. An initial synthetic UPDATE omitted
its app_meta key predicate; fixing the fixture preserves all assertions.
These are focused checks, not a new full-standard or three-OS result. G9
indexed-query/header bounds, remaining reactive inventory, P3/P6/native-wheel
and review/admission gates remain open. Latest origin/mainca317a8 has been
fetched but is not yet merged into this checkpoint. No push/install/user data.


## G Thread compaction preparation after readonly capture

Source35f45ce splits canonical compaction readback into raw capture and pure
preparation. Thread inspection now decodes/merges/orders/formats compaction facts
after its readonly snapshot; CLI list uses the same phases. Native readback10/0,
actual frontend inspections12/0 and strict all-target Clippy pass. The held-writer
F8 fixture also retains its nonempty foreign restore result, alongside the
bounded latest-message facts. No new query is used to infer a spill count;
integer/boolean/float/string/overflow cases retain canonical numeric semantics.

Last-compaction source-copy and total SQL-work/query limits still need G9
qualification. This structural result does not establish those bounds or close
the remaining G5/P3/P6/native-wheel/review/3OS/main gates. No migration, push,
installation, release or user-data change.

## G bounded latest Thread message facts

Core raw-read/preparation refactor6280bca and display integrationc3608f0 share
canonical input/answer semantics. Display scalars are capped before copying and
the two payload walks plus sender JSON share64KiB. Unknown excerpts/senders
carry exact limit witnesses while saved body availability/originals remain.
Preparation runs after the readonly snapshot; CLI wrappers keep their unlimited
source/scalar contract. Native domain8/0, actual inspection12/0 and strict
all-target Clippy pass. The real F8 foreign-Thread fixture receives its source
facts while another connection holds an immediate writer transaction. No
additional schema, worker, queue or public API was introduced.

This is not complete Thread/G9 qualification: compaction/header source and total
query bounds remain (compaction preparation was subsequently split above),
together with the remaining G5 retained-page
inventory, P3/P6/native-wheel and eventual review/3OS/main admission. The earlier
full-standard/native-form evidence belongs to its recorded source. No push,
installation, release or user-data change.

## G integration with main805efc9: local standard checkpoint

Merged main's #87 canonical code-copy/contextual help and #102 saved boundary
waits without dropping G's painted popup geometry, lazy readers or live
inspection. Rust source51772d2 passes the native standard2276/0/35, Python70,
layout95, watchdog/fmt and strict all-target Clippy. Details/chooser/help merge
seams have explicit regressions; Run inspection reuses the canonical wait reader
in its shared readonly snapshot. No migration or public operation was added.

A subsequent actual Unix PTY reproduces F1 reaching general help instead of
the operation form's promised ID explanation. Its local follow-up preserves
form-owned F1 and general-help layering elsewhere. Another follow-up removes
the viewing-Thread fallback when a human explicitly clears the ThreadGet target;
reply ownership must not authorize a target. Focused UI449/0/3, actual frontend
inspection11/0 and strict all-target Clippy pass at54dac64; the preceding full standard does not qualify this later
source. Native form/help8x4 and canonical-copy8x4 checks pass against the
fresh shared-target binary18f9a813 (not installed/user data). Manual capture
review then finds misleading common form/help bottom hints. Follow-upcb1d480
uses the catalogue EnterVerb/help context, and strengthens the native bottom-row
assertions. Atcb1d480, UI450/0/3, strict all-target Clippy, Python70 and the
strengthened32-form native matrix now pass; captured read/execute/send/help
hints were inspected. Remaining G5 status/list/history/readback observation,
G9 bounds/query work, native matrix/P3/P6 and review/3OS/main admission remain
open. G is local; no push/release/install or user-data change.

## G saved-inspection composition (local checkpoint, not admission)

The initial twelve saved-target groups now join the existing readonly view
admission instead of repeating whole Control requests. Metadata uses dirty
500ms admission; usage and physical samples retain independent dirty3s cadence.
The UI keeps target/field identity and old observations on failure. A monotonic
visibility revision and one scalar priority-hide slot prevent saturated ordinary
input or a delayed show from reviving a hidden observer. Initial submitted
reads retain their input-acknowledgment contract.

Real frontend/form tests exposed missing attachment-removal, pending-reservation
and managed-GC availability notifications; these now reuse existing committed
signals. IndexService has one separate bounded saved-change permit, independent
of its worker wake. No new public operation, schema, worker or job engine.
Native library1282/0/15 and strict all-target Clippy pass on the combined working
source now committed at5f17374. The first full standard passes Python/layout/
Clippy and library but fails one integration fixture (951 passed/1 failed/17
ignored): it waits for a generic Status instead of the newly correlated expired
detail failure. The corrected exact regression now passes1/0 in native integration. See
acceptance and the G1–G12 ledger for remaining scope.

G5 is not closed: status, generic lists and retained history/readback mutable
facts still need their own bounded observations. G9 SQL/scalar work, P3/P6,
native layouts and reviewer/3OS/main admission remain open. This checkpoint
preceded main805efc9's #87/#102 integration, recorded separately above. No push,
release, installation or user-data change is authorized by this checkpoint.

## Exact-SHA CI reuse (#92)

Main push may reuse actual first-attempt successful three-OS native checks on
its exact SHA via the read-only Actions API. Missing or failed API evidence runs
all checks, and manual dispatch always runs native checks. The reviewer approved
reuse only; Windows retains the original single job/four test threads. Rejected
split experiments and #95 failures are retained in acceptance. Native unsplit
qualification and live main-push reuse remain pending on the reuse-only source.
## Terminal-free owner startup (#5 stage 2)

serve now requires an explicit data directory and reuses owner_session without
a terminal or TUI. Readiness is one flushed stdout JSON row after binding IPC
and starting its dispatcher; startup failures use stderr. EOF is not a stop.
Process tests cover inherited owner variables, CLI availability, duplicate locks
and output isolation. Shutdown/signals and parent/process crash checks remain
stages 3/4; Core review and exact-source integration are tracked in #5.

## Shared owner bootstrap (#5 stage 1)

Owner assembly and partial-startup cleanup now live in `owner_session`, outside
the TUI frontend. The existing TUI adapter, cancellation and delivery tests move
with their implementation. No headless command or shutdown behavior is added
in this structural stage. Stage evidence and integration are tracked in #5.

## Explicit usage-limit recovery (#76)

Known future usage-limit resets now bypass automatic resend/reduction and enter
existing recovery wait with UTC reset/window facts in run get and reason text.
One shared fixed-size in-memory slot per configured connection blocks later
generation POSTs until expiry; owner restart forgets it. Unknown 429 retains
normal retries. Bottom-line TUI work is deferred to #85; activity/chrome are
unchanged. Loopback/virtual-clock checks pass; exact-source CI is tracked in #76.

## CI observation ordering (#89)

Three intermittent observations are traced to test boundaries: index-context
metadata can commit independently of preview; starting-stop acknowledgment is
not live-handle publication; shutdown diagnostics can be dropped at admission.
Tests now fence registration and observe saved facts/notifications, and use
native/process cleanup instead of requiring log presence. No production shell
or lifeline ordering, timeout, retry or assert-on-durable-result is relaxed.
Exact-source native CI and integration results are tracked in issue #89.

## Shell metadata palette follow-up (#83)

The shared row table now chooses muted routine shell metadata versus attention
for failure/nonzero exits/cancellation. Static headers and cached live seconds
share that rule, with unchanged NO_COLOR metadata. Native 80-column PTY checks
cover dark/light/plain/fallback; evidence and limits are recorded in acceptance.

## Storage/resource guide refresh (#81)

Both User Guides summarize current retention, automatic collection, storage
cleanup, cache budgets and on-demand owner memory. Delegation uses bundled guide
IDs; usage/Esc explanations now align across languages. The Agent Guide warns
against relying on retained raw output or managed paths. F8 naming stays with #41.
Documentation validation and implementation sources are recorded in acceptance.

## On-demand owner memory (#80)

CLI status --memory returns existing body/layout/attachment/replay cache accounting
and native process metrics through existing UI delivery and control-file slots.
Unknown values remain null with reasons. No periodic sampler, cap changes or new
work queue/worker is introduced. Synthetic cache-growth/held-writer/on-demand tests
pass; native exact-source checks are tracked in #80. F8 display stays with #41.

## Attachment list file admission review (#79)

Read-only attachment rows now leave the projection closure and its connection
before path metadata/open work starts. File checks share existing control-file
admission with AGENTS/cwd preparation; no additional pool or queue is created.
Targeted attachment tests pass; standard/native validation is recorded in #79.

## Managed clipboard paths (#79)

Managed images use the existing path field in CLI results and current request
metadata. Attachment list observes lifecycle/filesystem availability outside the
writer lane. Permissions, successful-send hashes and reclamation rules are shared
with existing attachment behavior. Targeted synthetic tests pass; exact-source
standard/native checks are tracked in #79. F6 path display is delegated to #41
because its published display branch overlaps; no rendering changes are included.

## README overview (#78)

The user selected candidate C: 89 colors, mean original-channel error about
1.0/255, with no visually discernible difference confirmed by the user. The
621,395-byte PNG is after the README title with alt text; intro/Features remain.
Original and comparison files stay outside Git. Optimization hashes, layout
checks and their limits are recorded in acceptance; exact-source CI is in #78.

## Noncontrolling EOF test observation

Only the noncontrolling-PTY EOF shutdown test now treats best-effort diagnostic
rows as optional. Durable tool/Run/shell state and native process cleanup remain
mandatory. Other termination tests and runtime logging/shutdown are unchanged;
validation and original/same-SHA rerun history are recorded in issue #75.

## Readback follow-up (#75)

Shell snippets also suppress secret-access-key flags, sshpass password arguments,
attached -p values and generic credential-suffix assignments. Usage documentation
states explicitly that boundary-crossing lifetimes belong to their start side.
Targeted synthetic redaction checks pass; final standard/native CI evidence is
recorded in issue #75. No user database or installed runtime is changed.

## Saved readback (#75, unreleased main)

CLI now reads retained compaction observations, latest compaction in thread get,
saved-start usage periods, and cross-conversation shell metadata with bounded
redacted snippets/cursors. Heavy observations share the two-slot presentation
admission on read-only WAL snapshots. Schema 15 adds four derived indexes only;
no new tables/workers/queues. Local standard check passes; exact-source native CI
is tracked in issue #75. Public v0.4.0 and installed binaries remain unchanged.

## #73 review fixes / D-017

Map cache identity is independent of output limits and retains the pre-#73 key.
Independent configured map/reduce budgets default to 128/16, with uncached-map
preflight before HTTP. All summary paths, including automatic stage 2, share
reduce/size rejection and existing recovery behavior. Omission commands honor
user settings. Local checks pass; exact-source native CI is tracked in issue #73.

## #73 bounded explicit summaries

Range summaries now consolidate chronological parts into one bounded text,
with D-015 defaults, per-call overrides and finite shared map/reduce requests.
Oversize/nonshrinking results retain the original path; omission notices favor
bounded source lookup. Config check and guides expose the new settings.
Local loopback and standard checks pass; see issue #73 for exact-source main CI. See the
[validation evidence](../validation/acceptance.md#73-bounded-explicit-summary-qualification).

## v0.4.0 published (#70)

v0.4.0 is public from the approved annotated tag at `dae2ba1` (2026-10-31 JST).
The exact-source ordinary three-OS CI and tag-triggered release workflow pass.
All public assets/checksums, both latest installer scripts, extracted native
startup and temporary public one-line installations pass on three OSes
(Windows PowerShell 5.1/7). The retained notes match the published body.
See [publication evidence](publication.md#v040-publication-2026-10-31-jst)
and the [validation record](../validation/acceptance.md#v040-publication-verification-70).
User installation is separately authorized; owner restart remains a user action.

## #65 owner-version guard and validation-record repair

Exec checks the required final-answer read argument before creating/sending work.
A refused projection is an owner/version error6, not user input error2; saved IDs
and the ordinary history get recovery hint prevent accidental resubmission if
support is lost after execution. Core formats/execution are unchanged.
The complete acceptance history has been restored; detailed qualification and
repair provenance live in the validation record, not copied into this overview.

## #65 exec client: local qualification complete

A thin noninteractive client composes existing Thread/message/wait/answer reads,
with local bounded Schema-subset validation, at most two default corrective
messages, stdout-result/stderr-metadata separation and explicit failure codes.
Default creates a saved Thread; existing active Runs accept queued input. No new
Core execution mechanism/table/worker/queue/dependency or owner auto-start.
A final-only history read projection excludes reasoning without changing ordinary
history text and binds its own cursor scope. Unhandled Schema features reject
before contact. Nine loopback native CLI cases pass locally (paged70KiB UTF-8/stdin,
reasoning exclusion, bounded repairs/history, recovery, non-stopping timeout,
active-Turn tool boundary, missing Thread/owner/input and exact numeric spelling).
Native macOS arm64/Rust1.99.1 RUST_TEST_THREADS=2 full standard check passes
**1713 passed / 0 failed / 32 ignored** before Chat integration, layout91, Python6,
fmt and strict Clippy.
Four Schema unit regressions and final-only/default cursor preservation pass.
After rebase onto Chat sourcee65baaa, exact source6b2f5c9 passes **1719/0/32**,
layout92, Python6, fmt and strict Clippy in the same environment. Only appended
document histories conflicted; both are retained and runtime patches unchanged.
No dependency/feature changes remain. Native main CI is pending.
## #41 D2 live work (local functional qualification)

Source807ac97 adds owned shell/child/wait rows, saved timing and bounded live
output in independently reviewable local commits552e325/39b81cc/9bf7369/51a1eda/
761c232/45b8b15/78511d4. New work, recovery/completion and no-Driver child stops
notify the owning view without adding a model wake for metadata. The accepted
selected projection seals at most3 child dependencies; existing500ms reads and
postcommit output markers drive display updates. No new table/worker/queue,
public operation or migration is introduced.

Final native macOS arm64/Rust1.99.1 standard passes **1,777/0/32**
(library891/integration876/termination7/crash3), layout90/Python6/fmt/strict
Clippy. Actual shell commit/rollback markers, snapshot-clock races, decoder
continuity, stale/hidden output, owned/wait proof and delivery pressure are
covered. Six actual PTYs (80/140 columns ×dark/light/NO_COLOR) verify the shell
row after Turn completion, CLI-driven output updates and removal after stop.
English/Japanese User Guides, TUI guide and built-in help describe the controls.
See [live-work qualification](../validation/conversation-redesign-live-work.md)
for historical failures, the wide-cell harness correction and exact limits.

D is not closed: P2's native ten-minute CPU/draw/DB counters, hidden-output P5,
combined multi-consumer P3 and applicable OS/visual admission gates remain open.
The three-second PTY transport samples and simulated600-second UI-clock test
are explicitly not those native performance results. E ID-summary patches,
F Watch/descendants and G catalogue/forms/popups remain. Changes are local;
no push, installed executable update, release, paid API or default-store change.

## #41 D1 actual SQL batching and raw header (locally qualified)

Commits2f2e39b/5000b05/ee369f6/92e9450 separate tool/sender/recovery SQL batches
from raw-header preparation. Merge46963c9 integrates main1b559b9's submitted-copy
retention, Thread-scoped fences and setup fixes. Final558b870 fixes physical join
order and skips non-user title windows. Native macOS/Rust1.99.1 standard passes
**1,745/0/32** (library859, integration876, termination7, crash3), layout90,
Python6, formatting and strict all-target Clippy.

Real SQLite traces verify tool direct/projected50-node reads in2 statements,
whole-group scopes in3, sender tool scopes in2/user scopes in4, recovery50-event
scopes in1 and raw headers in1/3. Collision/ambiguity, original provenance,
GC source lookup, sparse ordinals, byte caps and old-query parity are covered.
Header/title and initial draft JSON prepare after DB release. Bounded earlier
source loss is explicit rather than replaced with a later title. CLI behavior
and conversation schema14 remain; the existing node-source index suffices.

The same-main128-node/50-tool P3 comparison retains1 worker job while SQL
executions fall176→26. Worker p50 is4.813→3.334ms and p95 is9.826→4.359ms in this
instrumented local sample. VM work still rises16,602→22,632; no global SQL/CPU
speedup or every-surface P3 completion is claimed. An intermediate61,255-VM plan
was investigated and corrected; a minimal-schema missing-index assumption was
rejected before any schema change. Full evidence and limits are in
[qualification](../validation/conversation-redesign-shared-read.md#d1-actual-sql-batches-and-bounded-raw-headers).

Next: D live-work/clock/output, E ID-restricted browser patches, F Watch/descendants
and G catalogue/forms/popups, plus full planner and applicable performance/native
gates. These changes remain local: no push, installed update, release, paid API
or default-data change.

## #41 D0 shared current-view read (locally qualified)

Local foundation commits6d1e04a/54fd089/635cd9b/e6b1cfc extract connection reads
and off-DB preparation. Commitf43f7dd consumes those helpers in one current-view
transaction: receipts, Thread/page and paired pending, source/tool/recovery/usage,
received audits and activity. The selected consumer shares one500ms start deadline
and one in-flight refresh; paused tool facts are scoped to that transaction.
The UI applies coherent generation/read revisions without dropping paid text,
original sender evidence or #58 shrink/stale diagnostics. No new worker/table/queue.

Separate commit55cdc67 caches Thread tree structure/ID maps and retains selected
identity and screen row through refresh/removal; first preferred selection and
viewport growth have explicit regressions. This is E's cache foundation only,
not E's batched external-change projection or Watch implementation.

The first shared-read library run found2 failures (818 passed/13 ignored): an
old Thread-only notification expectation and a real initial-viewport regression.
Both are corrected; additional audits restore event-kind filtering and paired
history diagnostics. Latest main throughbb7e29b, including #59's explanation and
#69's standalone setup, is integrated. Source67f6f09 now passes the standard check:
**1,711 passed /0 failed /32 ignored**, layout90/Python6/fmt/strict Clippy.
The first integrated check's2 stale observer failures and their correction remain
in the [qualification record](../validation/conversation-redesign-shared-read.md).
All4 real separate-CLI/GC reactivity tests pass in that final suite.

Actual128-node/50-tool observation now verifies7→1 DB jobs per selected refresh;
worker p95 is3.675→3.940ms, so no SQL-time speedup is claimed. Source identity is
checked after rejecting one shared-cache artifact mix-up. At that D0 checkpoint, per-node helper SQL and the reused
ThreadDetails title scan remained open. D1 above implements their actual batches
and frontend raw-title boundary; global multi-consumer gates still remain open.
See the qualification.

Next: D live-work/clock/output behavior,
E/F list/watch/descendants,
and G catalogue/forms/general popups. Visible source-detail reads are still their
existing separate finite consumer; activity polling also remains until D's next
unit. Do not claim every-surface1job/500ms or P2/P4/P5/P6 completion. These commits
are local only; no installed update, release, paid API or default-data change.

## #41 E prerequisite: external deletion notifications (local)

Commit161b4c9 returns exact committed singleton/cascade deletion targets through
existing Changed effects, with no effects on replay/rejection/rollback. Two real
Store/Control regression tests pass. Follow-up standard check at161b4c9 succeeds:
**1,713 passed /0 failed /32 ignored**, layout90/Python6/fmt/strict Clippy.
E browser patch consumers and native Windows/Linux qualification remain unfinished. This adds no schema, event type,
worker, queue or lifecycle policy.

## #60 Medium follow-up: indexed Thread-scoped receipt fences

Autosave, selection and archive fences now constrain receipt.target_thread_id to
the receiving/current Thread. The existing receipt_target index limits JSON reads;
there is no schema/migration/new index. A regression verifies Thread isolation
and EXPLAIN QUERY PLAN SEARCH (not SCAN) for the actual generated fence SQL.
Native macOS arm64/Rust1.99.1 RUST_TEST_THREADS=2 standard check passes1699/0/32,
layout90, Python6, fmt and strict Clippy. Native main CI remains pending.

## #60: bounded submission facts and terminal copy disposal

Existing receipt.result_json holds only a bounded four-field submission binding.
Known admission/cancellation removes the correlated submitted copy transactionally;
submitting/unknown, editable drafts and cancellation archives are retained.
Autosave/editable/submitting restoration and queue correlation consult the receipt
facts after the copy is gone. Ordinary history/all GC backfills at most128 old
eligible copies per pass. No schema/table/column/worker/queue/setting is added.

Native macOS arm64/Rust1.99.1 full standard checks pass **1688 passed / 0 failed /
32 ignored** before integration, layout89, Python6, fmt and strict all-target Clippy, with
RUST_TEST_THREADS=2. Eight new regressions cover bounded body-free markers,
admission/deletion rollback, known/unknown retention,16 repeated sends with
logical storage drops, exact receipt replay after copy disposal, durable DB reopen,
130-copy GC batches and cancelled text/attachment restoration without sending
after GC. Initial full validation found two old frontend tests that required
permanent copies; they now check retained receipt facts, positive admission,
canonical text, independent edits and known-versus-uncertain copy lifetime.
After integration with #69 base bd75c9a, exact source7d34cbe passes **1698/0/32**,
layout90, Python6, fmt and strict all-target Clippy. Its first full run failed the
unchanged PTY unpaused-index repaint; the same-SHA/same-environment full rerun
passes. That failure is retained, not claimed fixed. Native main CI is pending.
Source-draft watermark checks may scan receipt JSON; no O(1) lookup or physical
SQLite shrink is promised. Real user data and physical terminal are untested.

## #59 review follow-up: legacy sender explanation (D-006)

The CLI reference and protocol design distinguish legacy null's historical human
conversation band from evidence-based unknown in sender facts/F6. New external
CLI records already use the generic input category; the previous blanket claim
of unchanged conversation rendering is removed. F6 keeps sender.kind=unknown
and adds an explanation for absent evidence, including old records. Source
classification, band styling and #41 renderer/refresh code are untouched.
The full local standard check passes1680/0/32 with RUST_TEST_THREADS=2,
layout89, Python6, fmt and strict Clippy. Two preceding default-concurrency
checks failed the unchanged PTY index-status/model-wait fixture; both are retained,
not claimed fixed. Physical-terminal F6 remains untested; final main CI is pending.

Windows watchdog follow-up f07ac85 main CI41072990263 passes all three OSes on
its first attempt, following repeated native Windows branch qualification.

## Windows retry fixture watchdog follow-up

The two response retry fixture files share60s progress/cleanup watchdogs and
notification-driven persisted-state waits. Product timers, retry/phase/count
assertions and intentional timed absence/outage checks stay unchanged. Main
b16f414 run41063015359 attempts1/2 remain failed evidence; the long-Turn arrival
guard was already60s, so its cause is not established. Its third attempt passed;
the two preceding failures remain evidence. Native macOS standard checks pass
1666/0/32. Exact source3b45c3c passed two independent manual Windows four-thread
runs,41067174706 and41067200942, both first attempts. After #41 main integration,
combined d72155f also passes two Windows runs41069488710/41069483605; the latter
needed a same-SHA failed-job rerun for an unrelated clients test. Local combined
check passed1679/0/32 after an unchanged PTY footer failure. Both failure histories
are retained in acceptance; final main CI is pending.

## #59: saved sender inspection and self-asserted names

`message get` and user-node `history get/list` provenance expose the original
receipt sender, including additions to an active Run. Verified model Origin IDs
are credential-free and survive sender-Thread deletion; new external CLI input
is `external_cli`, trusted in-process TUI submissions are recorded `human`, and
legacy missing/incomplete evidence is `unknown`. Optional `--sender-label` is
bounded to 64 Unicode scalar values without controls/line separators, stored in
existing receipt JSON and displayed as a distinct self-asserted name only in F6
details. No table/schema migration or label-based authority is added.

The existing source-metadata classifier recognizes recorded `human` objects to
preserve its established conversation category; it ignores label. Historical
null's existing conversation convention remains separate from unknown CLI/F6
sender facts. No renderer/layout/index-refresh redesign or new conversation
badge is included. CLI, Agent Guide and delegation instructions explain sender
inspection and cross-data-dir Origin stripping/naming.

Native macOS arm64/Rust1.99.1 standard check passes **1,666 passed / 0 failed /
32 ignored**, layout88, Python6, format and strict all-target Clippy. Synthetic
checks cover owner-issued Origin/forgery rejection, appended receipt provenance,
deleted sender IDs, external labeled/unlabeled input, trusted human submissions,
legacy unknown, Unicode/control label limits, unchanged cancellation/recovery
authority, credential exclusion, cross-data-dir real CLI and F6 TestBackend.
Native Windows/Linux CI and physical-terminal sender-details checks are pending;
see [acceptance](../validation/acceptance.md#59-sender-inspection-and-labels).

## #41 B+C freshness shipped; D shared-read refactor next

The structural/interaction subset shipped on main b0e3c29 with three-OS
CI41057195099 green. Review6523314574 correctly identified unfinished B+C
freshness; it was explicitly recorded and reported in issue comment6523388336.

Follow-up sourcefd968e5 (including main ed40f33/#59) implements scoped reactive F6/F7 facts, new-result
source membership, GC availability notifications, snapshot read/freeze times,
and bounded rereads that preserve known paid text on failure. External CLI
header/queue/footer mutations and real raw/history GC are tested without later
UI input. Local standard: **1,679 passed / zero failed / 32 ignored**;
layout89, Python6, formatting and strict all-target Clippy pass.

The final binary passes six actual macOS PTY width/palette conditions, including
fixed F2 time and preview read time; UI p95 is3.974ms (baseline2.110ms).
The merged #59 sender regression preserves kind/name after a source snapshot;
external_cli and historical-null display conventions match comment6524373262.
See [qualification](../validation/conversation-redesign-bc.md) for exact source,
measurements and limits. Main17c4271 now passes three-OS CI41068514157. Downloaded exact-SHA artifacts
confirm Linux1,680/0/31, macOS1,679/0/32 and Windows1,563/0/24
(passed/failed/ignored; Windows threads4). This qualifies the follow-up itself,
not merely the earlier b0e3c29 structural source.

The [BC-R1–R6 ledger](issue-41-plan.md#bc-freshness-follow-up-review6523314574)
is complete through its native main gate. Next is D's shared current-view
read refactor before adding live-work rendering. D–G, global refresh
consolidation and their performance/freshness gates remain open; #41 stays open.
An external-delete notification producer gap is explicitly tracked under E.
This task did not replace the installed binary, create a release/tag, call a
paid API or modify default user data. The separate v0.3.0 publication below is
source8fb885d and does not include the later #41 main increments.

## v0.3.0 published (#62)

[v0.3.0](https://github.com/tya5/shellboy/releases/tag/v0.3.0) was published
2026-10-30 at 12:38:45Z with tag source
`8fb885d843a39069aac80fa63708b5c70df0531c`. The retained
[release-body file](release-v0.3.0-draft.md) now matches the published body;
its historical filename does not mean the release is still a draft.
Cargo/lock version is 0.3.0; README remains version-independent.

Anonymous HTTPS downloads of public `SHA256SUMS` and all three archives pass
SHA-256 verification; all three archives extract. The public macOS arm64 binary
reports `shellboy 0.3.0` on macOS 26.3.1. The isolated
[native public-byte smoke](https://github.com/tya5/shellboy/actions/runs/41058668366)
passes on Windows Server 2025 x64, Ubuntu 22.04 x64 and macOS 15.8.2 arm64:
each anonymously downloads the public manifest/archive, verifies pinned hashes,
extracts and runs `--version` with the exact result `shellboy 0.3.0`. Candidate
build/launch evidence is separate because the published archive hashes differ. See
[publication evidence](publication.md#v030-publication-2026-10-30) for exact hashes.
No installed binary or real user data was changed by this cleanup.

Earlier synthetic qualification used the public checksum-verified v0.2.0 macOS
binary to create a schema11 store via owned PTYs/local mock API, then tested a
candidate0.3.0 backup upgrade to schema14, searches/usage/new work and RAG3.
That candidate qualification does not establish migration success for every
public OS binary or real providers/terminals. See acceptance for method/limits.
Cleanup standard check on native macOS arm64/Rust1.99.1 passes **1,658 passed /
0 failed / 32 ignored**, layout88, Python6, format and strict all-target Clippy.
The prior PTY repaint failure passed unchanged in fresh validation and cleanup
checks; its cause is unresolved, not claimed fixed. The isolated validation
workflow is not a main CI change. Physical-terminal and real-provider checks
on every OS remain untested.

## #61: current user and agent guidance

Documentation-only, single-conversation update: CLI reference includes send
--now and fixed-ID message cancellation, EN/JA User Guide usage is three user
points, and both languages explain the same safety assumptions, rationale,
application guarantees/limits, user responsibilities and prompt-injection risk.
Agent Guide adds safety reminders and usage get; TUI guide records user-confirmed
macOS WezTerm Shift+click. Existing refresh details stay in the TUI guide.
No runtime/CLI/schema/test changes or root README edits. Defer three-OS sandbox
recipes until actually validated; tools and owner-mediated-access limits are
named without untested profiles or network rules. Local checks and guide-source
hash verification pass; post-rebase standard/main CI are separate final gates.

## #58 diagnostic review follow-up

Ordinary history/window refreshes are filtered before diagnostic queue admission.
Only node-count reduction, follow changes, stale replies and body eviction emit
history records. The regression drives 200 unchanged UI refreshes plus growth
and verifies exactly the four meaningful records; silent refreshes do not
increment dropped-record counters even under contention.

Native macOS arm64/Rust1.99.1 `sh scripts/check.sh` passes: **1,610 passed /
0 failed / 31 ignored**, layout88, Python6, format and strict all-target Clippy.
This is the current combined source on main c6397b1 (#50 included), distinct
from #58's earlier 1,614-test checkpoint. Main CI41041115046 at source75152eb passes all three native OS jobs;
issue58 is closed for this logging-only correction. #41 changes remain isolated on their work branch;
the installed binary and user data are unchanged.

## #50 review follow-up

Explicit overflow now resends only after an adopted reduction. A no-target
maximum edit immediately tries the existing final spill/summary stage; rejected,
no-target or exhausted reduction enters recovery without an unchanged POST.
The reason includes automatic_reduction_unavailable. Transient retry policy is
unchanged. Review items 2-4 fix the sample configuration, remove obsolete Guide
estimation advice and bound the manual-edit test's wait with a 60-second watchdog.
Local standard check: 7 groups / 1,610 passed / 0 failed / 31 ignored, layout88,
Python6, fmt/strict Clippy. Native manual Windows and final main CI are later gates.

## History retention and conversation redesign (#58 then #41)

#58 runtime/tests at `7478074` (including post-result notification80de5f0)
pass the macOS arm64/Rust1.99.1 standard check: **1,614 passed / 0 failed /
31 ignored**, layout88, Python6, formatting and strict all-target Clippy.
Gitleaks passes. Final real macOS PTYs80x40/140x40 retain already-painted paid
messages and exited results through three held next-response gaps, with tiny
shared cache; explicit pause/return-to-tail behavior passes. No paid API or
user-store operation is included. See [acceptance](../validation/acceptance.md).

Standalone main e8c1ff2 passes native CI41034892332 on Linux1,615/macOS1,614/
Windows1,499 with zero failures; artifact SHAs match. Issue58 is closed with final
results. Its source is the prerequisite for the #41 branch.
The installed binary remains main1fec7f0, including #47/#52/#53/#56, and is not
changed by this source work. #41 design is now adopted on issue-41/conversation;
complete B+C conversation/inline interaction is next. G's added operation catalogue,
form clarity, headings and popup-wheel requirements are in the full ledger.

[The #41 delivery plan](issue-41-plan.md) tracks the full body/comments including
staged-main instruction6518940167. Finish #58 independently first, then adopt
and implement complete usable increments. Each receives separate commits,
standard checks and successful main three-OS CI; partial delivery does not close
#41. English migration #35 follows it.

## #50: failure facts, not token estimates

First small implementation removes calibration, 75k, compact_hint_tokens and
pre-POST reduction. Maximum reduction and explicit context overflow share the
normal consecutive retry budget; successful responses reset it. /compact-max
and compact --maximal reuse safe API-free omission. Context edits report replay
characters; thread get exposes measured usage and times only. Recovery remains
a minimal factual line/F8 details, not a redesigned screen ahead of #41/#58.
Single-conversation implementation/self-review; no delegated work.
Local standard check passes 7 Rust groups / 1,588 passed / 0 failed / 31 ignored,
layout 88 / Python 6 / fmt / strict all-target Clippy. Native Windows pre-push CI
and final main CI are separate gates; no success is claimed before observation.
See [solo record](issue-50-solo-trial.md) and acceptance for limits.

## Pending Message Publication (#52)

The review corrections at `6e62349` pass the complete local standard check
(macOS arm64/Rust1.99.1:1,572/0/29, layout88, Python6, fmt, strict Clippy) and
manual native Windows CI[41019801385](https://github.com/tya5/shellboy/actions/runs/41019801385):
**1,457 passed / 0 failed / 21 ignored**, artifact source SHA verified, threads4.
The new interrupted unfinished-group regression ran on Windows. Commit582ec70
fixes the busy loop without modifying saved pairs or introducing polling;beace3d
uses reactive test observations and fixes the guide typo. Submitted draft cleanup
is deferred with replay/watermark constraints in decisions.md. Gitleaks passes.

The correction is qualified for the user-authorized main push. Main CI remains
an independent exact-source gate; final run links/results are recorded on issue52.
Previous CI failures and the unchanged-source reviewer rerun are retained in
acceptance, rather than being overwritten by this successful qualification.
No #52 installed-binary change or release is included.

#53/#56 are published on main `b686ec1`, with successful exact-SHA native CI
41005281669 (Linux1,527 / macOS1,526 / Windows1,411 passed, zero failures).
Both issues are closed after review. The installed optimized local binary is
that main53/56 source, SHA-256
`7bbc7a0264ffe993fa8a66741c311f6adf2f2d6c4ee5351de6bc66cca55fc3b9`;
help/version/offline-guide checks pass. It does not contain #52.

#52 implementation `74592a9` and native-scenario tests `47e6751` pass the local
macOS arm64 / Rust1.99.1 standard check: layout88, Python6, format, strict
all-target Clippy and **1,571 passed / 0 failed / 29 ignored**. Schema14 uses
one nullable Turn-intent scalar and two indexes on existing drafts; no new table,
worker, poller or queue. Pending UI, per-ID cancellation/durable restore, frozen
send correlation, explicit immediate delivery and human-only Turn interruption
are implemented. An additional compaction fix preserves absent owner fences
without invalidating ordinary queued input or adding a counter.

Earlier, the separate issue52 branch at `33936cf` passed the required manual native
Windows qualification [41015832578](https://github.com/tya5/shellboy/actions/runs/41015832578):
1,456 passed / 0 failed / 21 ignored, four test threads, artifact source SHA
verified. All six new real HTTP/shell Turn-interruption/quiet-delivery scenarios
and three native-gate/binding tests ran successfully on Windows. Final independent
backend, UI and Core/native reviews found no concrete blocker. Main admission is
authorized and qualified at that checkpoint; the subsequent main three-OS CI
and later review corrections are recorded separately. No #52 release or installed-binary update is claimed.

#42/#43/#55 remain published on main343c2d6, with successful exact-SHA CI
41001556952 and review-result comments; all three are closed. Those results do
not validate #52's new native behavior.

## Reviewed index integration into main5350fc8

Reviews #42/#43/#55 have no Medium findings. Merge51a819f preserves current
main usage changes and index changes; native macOS standard checks pass with
1,504 passed, zero failed, 28 ignored, six Python tests and strict Clippy/fmt.
The #43 batch deadline guidance is added without changing defaults/algorithms.
See [review dispositions](index-review-follow-up.md). Main publication is
authorized; exact new main CI is the closure gate. Prior branch-native results
remain separately identified historical checkpoints. #53/#56/#52 work is on
a separate branch and is not included here.

## Current integration: index operations and main usage accounting

The reviewed index branch at `e12ab8f` is being combined with origin/main
`5350fc8`, which includes the usage-accounting work recorded below. Latest
reviews for #42/#43/#55 report no Medium findings. The combined tree's standard
checks are pending; the earlier three-OS index result validates `ae9bc19`, not
this new combination. Both sets of earlier checkpoint records are retained below.

The user has authorized main push after integration and verification. Issue
closure still waits for successful main CI on the integrated source. No tag,
release, paid provider test or default-user-store operation is implied.

## Previous index-branch checkpoint: implemented, pushed and native-verified

The reviewed index branch `issue-42-43-55/index` is pushed. Exact source
`ae9bc19` passes [manual CI40996181881](https://github.com/tya5/shellboy/actions/runs/40996181881)
on all three OSes: Linux1,499 / macOS1,498 / Windows1,386 passed, zero failed;
ignored27/28/20. Windows uses four test threads. All baseline16fe4aa test identities
and ignored sets remain, with 30 additional active cases per OS. Native macOS
standard checks also pass (1,498/0/28, six Python gates, 85 registered suites,
formatting and strict all-target Clippy). See [acceptance](../validation/acceptance.md).

Main contains #57 at `16fe4aa`, with
[push CI40995235000](https://github.com/tya5/shellboy/actions/runs/40995235000)
successful on all three OSes. Branch push of ae9bc19 started no automatic run;
explicit workflow_dispatch selected that branch and completed all three jobs.
CI runs automatically only on main push; retained manual inputs/jobs are unchanged.
Tags/releases require an exact green main SHA and separate user authorization.

The index code includes canonical Windows repairs from main5234f94. The earlier
failed b22a30a Windows run is retained; the duplicate local alternative34ca8d3
was abandoned and not published. Index implementation/tests and UI are split
across meaningful commits, followed by current-main integration. Remaining work
is review and separately authorized main integration of the index changes.
During final handoff, origin/main advanced to `5350fc8` with another session's
usage-accounting work (CI40997452704 still in progress). That later feature is
outside the native-verified index branch. Integrating index into current main
remains a separate review/combined-check step; do not attribute its success to
the already verified ae9bc19 baseline.

No paid provider test, default-user reindex/GC, installed-binary update, tag or
release is included. Subsequent evidence-only updates do not change the verified
Rust, bundled guides or workflow source and do not trigger automatic branch CI.

## Issues #42/#43/#55: pre-main-repair combined local checkpoint

Origin/main `c0f1ad9`, containing #48/#51, is now merged into the local index
branch at merge `80caf38`. The combined tree passes macOS standard checks:
1,498 passed, zero failed, 28 ignored; formatting and strict all-target Clippy
also pass. The earlier 1,482-pass result belongs only to pre-merge `f9d3ee7`.
No native CI or installed-binary verification is claimed for this combination.

Work is isolated on `issue-42-43-55/index`; user data and the installed binary
are unchanged. The adopted [index operation design](../design/index-operations.md)
covers saved pause observations/recovery preview, deterministic bounded batches,
explicit dimension candidates/probes and space payload facts. Existing workers,
spaces and app_meta own the work; no table, queue, dependency or poller is added.

The pre-merge implementation tree at `f9d3ee7` passed macOS standard
checks: 1,482 passed, zero failed, 28 ignored; all-target strict Clippy and
formatting succeeded on that tree. Real PTY recovery verified saved stop time, target counts,
Y confirmation and S status refresh. Mock HTTP covers deterministic batches,
first-dimension validation, refusal/transient/late replies, persisted query/ingest
mode, probe receipts and explicit inactive-space GC. Tests are split by issue;
Core request-mode/claim plumbing is shared because batching must carry the
space's frozen mode. See [acceptance](../validation/acceptance.md).

The default batch count remains one; users opt in with documented caps. No paid
API calls, user-store rebuild/GC, installed-binary update or release was performed.
At this checkpoint the index branch had not been pushed and native CI
authorization was pending. Later b22a30a results and current manual-CI permission
are recorded above; main's successful #46 CI does not validate index changes.

Separately, the reviewed #46 measurement branch was fast-forwarded into main at
`a949688` and pushed on user instruction. Main CI
[40987103680](https://github.com/tya5/shellboy/actions/runs/40987103680) succeeded
on all three OSes; #46 is closed.
The three index issues were not included in that push.

The #48/#51 sections below retain their original local integration and review
checkpoints. Their historical publication restrictions and base descriptions
record those stages; current combined integration is described above.

## #49 Then #47: Standard Usage And Accounting

#49 implements the shared five-number whitelist, guarded SQL scalar reads for
large saved usage and normalization of known provider-envelope usage in completed,
failed/incomplete, stream-audit and summary copies. Exact source `ad9343ce` passes
local macOS standard checks: layout82, Python6, format, strict Clippy and Rust
7 groups / 1,474 passed / 0 failed / 28 ignored. No existing usage rewrite migration
or Core cleanup automation is added. Task-boundary cleanup is Agent Guide guidance;
real-model dogfood and new exact-source native CI are unverified. Independent
review and latest-main integration checks are separate gates.

The existing non-2xx HTTP path remains diagnostic-only in #49. #47's latest
measurement-first scope reads saved states/numbers only and does not extend it.
The former write-time/period design is superseded. Read-only SQL plus CLI/get and
scoped UI detail-cache wiring is implemented; no schema, producer/state/driver
hooks or period API. Initial and varied optimized query measurements pass the
approved extreme-size~500ms direction; metadata-inclusive46eabea release projections pass the approved direction
(varied Thread412-433ms median). Latest UI P2/full-standard/independent/native
gates remain separate. Exact c4b2337 passes the final local standard check
(Rust7groups1495/0/30ignored, layout82/Python6/format/strict Clippy), independently
confirmed alongside usage27/0/3, selection1/0 and all-UI78/0/1. The reported UI
P2s and index confirmation regression are resolved. Parent-approved docs clarify
that explicit F8 usage/get forms refresh on Changed, while followed references
and F6 pages are one-shot/cached snapshots with explicit re-query and no freshness
deadline. Final wording/surface review, new exact documentation checks and
latest-main integration/native CI remain separate gates. Latest mandatory
UI cooldown is3s using the existing500ms tick, one pending/inflight; slow-only
>=100ms diagnostics use existing shellboy.log with typed non-content fields.
The focused usage suite passes27/0/3 ignored with synthetic clocks/data/logs.
Unrecorded summary/embedding coverage is explicit. Stop after #47 main exact CI;
#50 and other new work are not authorized until a new post-restart instruction.

## #51/#48: Windows CI fixture and diagnostic repair

Repair-branch CI run `40991269818` at `0cf9c405` clears the earlier two lib failures
and completes all harnesses with failed-name diagnostics, but Windows exposes
one further mixed-separator expectation in the persistence-only history fork
test. Its expected inherited path now joins `project` and `AGENTS.md` as separate
components; full path equality, explicit-override rejection and atomicity checks
remain intact. A read-only search of all #51/#48 added Rust test path comparisons
finds no other unresolved same-kind expectation. Raw CLI/form relative strings,
fixed mock response paths and filesystem-write inputs intentionally stay unchanged.
The focused history test and pre-commit standard check pass locally on macOS:
layout82, Python6, format, strict Clippy and Rust 7 groups / 1,468 passed /
0 failed / 28 ignored. No runner or production change is added. The current #57 publication rule supersedes the earlier branch-CI gate:
after independent review, fetch/rebase onto latest origin/main and pass the local
standard check before a normal main push; then verify exact-SHA main three-OS CI.
Branch dispatch is optional for platform-specific concern, not a required gate.
Do not admit unrelated work while main CI is red. Workflow changes are out of scope.

Main source `c0f1ad984be7a5d64d9dfbab4189cd3ba0438151` failed Windows in both
attempts of run `40988162209`. The two native failures are portable-expectation
bugs in `explicit_agents_resolution_inheritance_validation_and_receipt_replay`
and `empty_conversation_explains_actual_bindings_cwd_and_unobserved_agents`:
Windows-native separators differed from slash-containing expected strings.
Expected values now use Path components; production normalization/rendering and
the full equality/rendered-label assertions are unchanged.

The timing runner's raw artifacts were already UTF-8 and recoverable. A cp1252
console error while printing the failed log tail interrupted harness-result
recording. The separately scoped repair uses UTF-8 stdout/stderr and libtest
listing decoding, saves the native harness result before diagnostics, and prints
all failed names as ASCII-safe lines before the unchanged tail. A strict-ASCII
child-runner regression fails against the old script and passes after repair,
retaining full Unicode logs, exit 101/names and runner exit 1.

Focused macOS fixture tests and six Python self-checks pass. The clean exact
repair `ff84d81682e477db91aa34be751609081cdb535b` also passes the local standard
check: layout82, Python6, format, strict all-target Clippy, Rust 7 groups /
1,468 passed / 0 failed / 28 ignored. Independent review approves `ff84d81`;
repair-branch native CI was not yet verified at that checkpoint. Neither failed
c0f attempt is relabeled successful. The earlier publication order required
reviewed local checks, repair-branch CI,
then latest-main reconciliation and main CI. That mandatory branch-CI gate is
superseded by the #57 rule above; the failed runs remain failed evidence.
The integrator alone handles authorized pushes. No force push, issue close,
release, installed-binary update or GitHub post is authorized.


## Issue #48: working-instruction provenance

Combined local integration on the independently approved #51 documentation
base `f46fa2e` passes at exact `702cef9`: 82-suite layout, five Python checks,
format, strict Clippy and Rust 7 groups / 1,468 passed / 0 failed / 28 ignored.
The #48 two-commit range-diff is unchanged, and independent new-SHA review
repeats the header and full runtime_features suites without findings. This is
still the #46 branch-based local integration, not origin/main adoption or CI.

The actual instruction developer message now starts with one metadata line:
JSON-quoted fixed Turn source path, user-editability, new-Turn rereading and
same-Turn snapshot reuse. The following LF separates the original unmodified
body. JSON/control/Unicode line-separator escaping prevents a path from adding
another header line. Snapshot body/hash/size/storage, roles, precedence and
permissions remain unchanged, including empty/missing/read-failure behavior.
The Agent Guide explains configured references and authorized conflict handling
without implying every file lives in cwd or promising automatic exceptions.

Coder validation at exact `120218c` on the approved #51/#46 local base `872c4b8`
passes layout82, Python5, format, strict all-target Clippy and the full Rust
suite: 7 groups / 1,468 passed / 0 failed / 28 ignored. Header unit tests pass
2/2 and the unified runtime_features suite passes 22/22, including #51 tests
strengthened to parse the heading/path and assert byte-exact original bodies.
Independent review approves `120218c` with the same focused results; integration
on the newer #51 documentation base is a separate exact-SHA gate. This is not a claim
of origin/main tracking, new three-OS CI, physical-terminal verification or
improved real-model/user behavior. No push, GitHub post or installed-owner
replacement is performed. See [acceptance](../validation/acceptance.md).


## Issue #51: local integration on the completed #46 branch

The original nine-commit series through `7f425e8` is preserved. A separate
`issue-51/on-46` branch rebases it onto exact #46 source `a949688`, whose native
CI [40982193189](https://github.com/tya5/shellboy/actions/runs/40982193189)
passes all three OS check jobs. This is local advance integration, not completed
origin/main adoption: remote main was still `0469ca0` when the base was chosen.

The nine commits retain their meanings. Four documentation insertion conflicts
retain both designs and validation histories. Existing test files are already
registered as modules in #46's single integration harness; no new target/file is
needed. The first rebased source `144721f` fails Clippy because six new runtime
calls lack the Control argument added by #46's diagnostic helper. Test-only
`872c4b8` supplies that argument without changing production behavior or assertions.

At exact `872c4b8`, macOS arm64 / Rust 1.99.1 standard checks with four test
threads pass layout registration (82 suites), five Python checks, format, strict
Clippy and Rust tests: 7 harness groups / 1,464 passed / 0 failed / 28 ignored.
Independent post-rebase approval is tracked separately. These grouped counts
are not missing suites; the added idle-effects unit test explains the extra pass
relative to the historical 1,463 checkpoint. See [acceptance](../validation/acceptance.md).

Push, new CI dispatch and installed-binary updates remain unauthorized. Once #46
lands on main, compare the actual origin/main base and determine whether another
rebase/review/check is required. The overlapping #48 change has separate
worktrees and commits and is not included in this #51 result.

## Issue #51: explicit instruction references

Control/CLI thread create, set and fork support `--agents`; TUI create/fork/
settings forms and `/agents [PATH]` select or display the reference. Explicit
files receive bounded strict validation, revision-checked atomic mutation and
actor/path/time audit. Cwd-only updates never rediscover instructions. A running
Turn keeps its durable body and reference-path snapshot; reference-change events
wait for the next new Turn without delaying unrelated context notifications.

Independent review approves production implementation through `bfd96f5` after
three P2 fixes: unsaved TUI adoption, DB-only History helper boundaries and
rejected UI admission releasing its pending selection. Unsaved selection now
retains the origin draft and correlates results/rejections with draft,
generation and one request ID; first send reuses the created Thread.

The coder's clean `bfd96f5` macOS standard check passes: format, strict all-target
Clippy, 86 test groups / 1,462 passed / 0 failed / 28 ignored. A subsequent
src-only regression additionally proves child/Control fork overrides select a
*distinct* file rather than merely inheriting the same path; its focused test
passes and its test/documentation commit `9ddb49d` is independently approved.
The exact integrated `9ddb49d` also passes the macOS standard check: format,
strict all-target Clippy, 86 groups / 1,463 passed / 0 failed / 28 ignored.
This includes the additional distinct-reference test; it is separate from the
older 1,462-test production-code evidence. See
[acceptance](../validation/acceptance.md). Main and remotes remain unchanged;
push, GitHub posting, installed-binary updates, physical-terminal evaluation
and three-OS CI remain unperformed in this task's local-only scope.


### External Review Follow-Up

The external [review](https://github.com/tya5/shellboy/issues/51#issuecomment-6511989087)
and [ordering/test follow-up](https://github.com/tya5/shellboy/issues/51#issuecomment-6512018897)
are read as findings, not independent test execution. Replace the #51 idle
assertion based on a 100 ms receive timeout with a saved Run-ended boundary and
Thread-scoped Run/Turn/attempt ID/state comparisons. A src unit regression also
checks that settings return no driver/retry wake effects and create no delivery
or history node before the next Turn. Production behavior is unchanged.
The focused src effect test and loopback runtime test each pass once on macOS
arm64 / Rust 1.99.1, as does strict lib/runtime Clippy. The earlier exact-SHA
whole-suite results remain historical checkpoints, not post-rebase evidence.

Three Low observations are recorded only, outside closing conditions: agents-only
selection increments profile_revision (including same-path selection); initial
create/fork audits describe default/inherited-to-selected references even when
the prior reference was never used; adding an optional field spreads constructor
updates because argument structs do not all implement Default. No production
changes for these observations are included.

Land #46 first, then rebase #51 onto origin/main and adapt its existing tests to
#46's final integration-binary layout. Do not transplant or resolve predicted
conflicts before #46 lands. Re-run standard checks after rebase and retain the
physical-terminal/native-platform limits. This publication sequence is not push
authorization; push, main changes and GitHub posting remain on hold.


## Issue #46: measured native test performance completed

The reviewed measurement branch `issue-46/test-performance` was pushed and
subsequently fast-forwarded into main at `a949688` on user instruction. Main
three-OS CI 40987103680 succeeds; #46 is closed. Ordinary integration links fall from 82 to 3; registration, normalized
identity and ignored-set checks retain every original test. Historical schema
fixture setup is batched, while unproven index seed batching was discarded.
Shared runtime/retry fixture guards now use bounded phase diagnostics and
existing change notifications. Product behavior, durability and dependencies
are unchanged.

Exact source `03ceac1` succeeds in
[three-OS CI 40980978976](https://github.com/tya5/shellboy/actions/runs/40980978976):
Linux 1,453 / macOS 1,452 / Windows 1,341 passed, zero failed. Windows uses four test
threads. Its Tests/job timing is 285 / 379s, compared with 640 / 888s at the pulled
baseline `0469ca0`. All same-OS inventories and ignored sets match. Earlier failed
four-thread candidates and their fixture repairs remain in the
[investigation](issue-46-ci-performance.md); successful retries do not overwrite
failed evidence.

The [acceptance record](../validation/acceptance.md) records exact sources,
runner/measurement limits and the final benchmark. The evidence update is docs
only; subsequent workflow results must be identified by their own SHA. No release or installed-binary update is part of this task.

## Issue #44 review follow-up: readable activity column

The external review's Medium finding is addressed by 99982d7: a separate
column label (at most eight display cells) and an eight-cell reservation even
in narrow layouts. Background is explicitly background work, idle is not-yet-run;
full detail/footer labels and JSON classification remain unchanged. The actual
state cells, not selected details, are checked for all 17 phases at 20 terminal
widths and two heights. macOS standard checks pass: 86 groups / 1,452 passed /
0 failed / 28 ignored. Exact-SHA native CI for this follow-up is confirmed
separately after push. The Low wall-clock ordering limitation is recorded and
unchanged. Issue closure and installed-binary replacement are not part of this
follow-up.

## Issue #45: read-time shell observations

Shell get and bounded status pages now share the saved start/output timing
reader. Live duration is a read-time wall-clock observation; terminal duration
remains the saved monotonic completion measurement. Unknown/collected output is
null. Status fingerprint, cursor and sort keys exclude the new observations.
Focused work-status tests pass (13 tests before the bulk-shell fixture was
added), including output retention, read-only status, stable fingerprint and
get/status agreement. Primary-key query-plan and clock-boundary tests pass.
Combined macOS standard check passes 86 groups / 1,451 passed / 0 failed /
28 ignored. CI 40951871499 at 68f4f5d succeeds on Linux/macOS/Windows;
Tests-step passed totals are 1,452/1,451/1,340 respectively. The 1,001-shell
bounded status fixture also passes. See the [single-conversation trial
record](issue-44-45-solo-trial.md) for request/token accounting and limitations.
Later documentation changes require their own exact-SHA CI confirmation.

## Issue #44: unified saved activity

Thread list and conversation activity now share one pure classifier. Native
ThreadSummary.state is unchanged; activity is separately available in JSON
and used for list labels, colors and details. The query keeps one latest-Run
seek and uses the existing shell/child ownership indexes. Focused list/footer
fixtures, query-plan assertions and browser tests pass; 2,000 synthetic
background Threads across 40 pages took 279 ms in the macOS debug fixture.
Combined full-suite and three-OS CI validation is successful at 68f4f5d;
see the #45 entry and acceptance record. Later documentation commits are not
covered by that earlier exact-SHA CI.

## Issue #40: remaining low-severity fixes

No-safe-reduction failures now retain ordinary retry eligibility and finite
budgets without spending the reduction allowance. Failed attempts preserve the
structured reduction diagnosis even when an ordinary retry recovers. The
loopback Responses regression suite passes (22 passed, 1 intentionally ignored);
Index storage-stop reasons now use the same snake_case codes as search details;
the library suite passes (627 passed, 10 ignored). Draft backlog rejection now
distinguishes a stopped worker from transient pressure, without promising an
automatic retry for a rejected snapshot. Admission/coalescing and shutdown
ownership are unchanged. The coder's macOS standard check passes: format,
strict all-target Clippy, 86 test groups / 1,443 passed / 0 failed / 28 ignored.
Independent review approves all three implementation commits with focused
re-execution. The integrator's separate macOS standard check at `e01d397` also
passes 86 groups / 1,443 passed / 0 failed / 28 ignored. The reviewed series
through `8ff6c46` is pushed to `issue-40/integration`;
[native CI 40916772603](https://github.com/tya5/shellboy/actions/runs/40916772603)
passes all three OS jobs (Linux 1,444 / macOS 1,443 / Windows 1,332 passed,
zero failed). Later documentation commits require their own review/CI boundary;
see
[acceptance](../validation/acceptance.md) and the
[Shellboy trial record](issue-40-shellboy-trial.md).

## Issues #36–#39 review follow-up (2026-10-30)

Review fixes are committed separately by issue: #36 `ce2f101`, #37 `b1979b6`,
#39 `f5769f0` plus formatting-only `0288bc1`, and #38 `d245d5c` plus IPC-readiness fixture `9e4f8ea`. The
[follow-up record](issue-36-39-follow-up.md) tracks every review finding,
partial adoption and deferred wording/UI work. Strict current-format state and
SQLite integrity checks remain in force; no new table or recovery engine was
added.

The reviewer-provided interactive zsh PTY reproduction confirms duplicate HUP
as the premature-force cause. Baseline exits in about 0.1 seconds with unfinished
Run/shell state; current bash and zsh finish in about 2.1 seconds with stopped
Run/shell state and no orphan matches. The reviewer withdrew M2 after correcting
its process-wait script; it is not claimed as a newly fixed normal-close defect.

The macOS standard check passes format, strict all-target Clippy and all tests:
86 groups / 1,442 passed / 0 failed / 28 ignored. Platform limits are recorded in
[acceptance](../validation/acceptance.md). Work remains local; no installed
binary replacement, push or release is part of this review round.

## Revisit, resilient exit and interrupted-conversation visibility (2026-10-30)

Issues #36/#38/#39 and the #37 review are implemented locally. Revisit reserves
one bounded instruction per live Run, delivers it through ordinary developer
events at normal completion, and exposes count/pending facts in Run/status,
Thread list and the activity footer. Stop/shutdown/restart do not resume it;
interrupted reservations remain inspectable. The optional per-Run limit defaults
to unlimited. See [Revisit](../design/revisit.md).

Delivered TERM/HUP, terminal loss and Windows console-close notifications use
bounded existing shutdown; second signals/deadlines force exit. The latest Run's
saved app-exit reason marks interrupted Threads without a new state or automatic
resumption. See [OS termination](../design/os-signal-shutdown.md) and
[Thread browser](../design/thread-browser.md).

The #37 review now isolates structural group/cursor failures while other Threads
remain usable, keeps SQL/global metadata errors fatal with context, and repairs
against post-startup stopped shell facts. No live collector is guessed complete.
Conversation schema 12 extends derived metadata byte accounting; protocol 2 is
unchanged. The macOS standard check passes format, strict all-target Clippy and all tests:
86 groups / 1,430 passed / 0 failed / 28 ignored. Actual Unix PTY termination
checks also pass separately with two test threads. [Acceptance](../validation/acceptance.md) separates final results
from remaining native-platform and real-model evaluation limits. Changes remain
local; no push, release or installed-binary replacement has been performed.


## Issue #37: interrupted tool-group recovery (2026-10-29)

Startup now completes missing current-format tool results, including groups
whose Turn was already terminalized. Original results and DAG edges are retained;
new results distinguish no admission from uncertain side effects and never
repeat OS work. Replay normalizes output adjacency without rewriting saved
history, including current spills. Unapplied authenticated shell-origin
attachments are cancelled before group completion, while applied refs/files
are preserved. See [design](../design/tool-group-recovery.md) and
[verification](../validation/acceptance.md).

Tests use synthetic temporary data and loopback HTTP. Actual Unix SIGKILL,
restored storage-write failure, pending/partial/old terminal/child groups,
restart idempotence, GC tombstones and cross-Thread attachment policy are covered.
The macOS standard check passes: format, strict all-target Clippy and all tests
(82 groups / 1395 passed / 0 failed / 27 ignored). Windows/Linux native
execution and physical TUI force-quit are not claimed. SIGTERM/SIGHUP shutdown handling remains #38.
Current work is local; no release or installed binary update is part of #37.

## v0.2.0 published; #32–#34 review follow-up completed (2026-10-29)

[Shellboy v0.2.0](https://github.com/tya5/shellboy/releases/tag/v0.2.0) is published
from verified tag/source `4a5eb3e`. Windows x64, macOS ARM64 and Linux x64 archives
plus SHA256SUMS are publicly downloadable. All three optimized native builds,
version/help smoke checks and the publisher succeeded in
[release run 40813637451](https://github.com/tya5/shellboy/actions/runs/40813637451).

The [18-item follow-up](issue-32-34-follow-up.md) covers #32–#34's new reviews.
Retry/resumption/connection classification, optional bounded reduction, indexed
scope membership, overlapping rank votes, deletion errors, receipt/save failure
visibility and bounded stop/shutdown evidence are implemented. Local standard
checks pass 80 groups / 1,380 / 0 / 26 ignored; final
[native CI](https://github.com/tya5/shellboy/actions/runs/40812283328) passes Linux
1,381 / macOS1,380 / Windows1,277, zero failed. Each OS also passes the separate
closed-proxy diagnostic and two fresh attachment processes. Earlier fixture
failures, measurement conditions and limits remain in [acceptance](../validation/acceptance.md).

Public HTTPS downloads of all archives match their published SHA-256 hashes.
Windows ZIP integrity and AMD64 PE, Linux ELF64 and macOS ARM64 are checked.
The installed `~/.local/bin/shellboy` is the official macOS release binary,
verified as 0.2.0 and byte-identical to the downloaded artifact. Its ten-chat
HTTP+PTY, docs33 and RAG CLI13 checks also pass, using temporary data and local
mocks. The previous binary is backed up locally; no default datastore migration
or automatic restart of the previously running owner is performed. Exit the
old owner normally and start the new version to adopt protocol2/schema11.

The original intermittent attachment-watchdog cause remains unproven: no
recurrence is observed in the tagged-source samples, not a claim that repetition
fixed a product defect. Representative provider latency/retry tuning remains
unmeasured; defaults eight/120 seconds are provisional with revisit conditions.
Exact peer delivery/socket reuse and company-proxy/physical GUI behavior are
not inferred from loopback or CLI checks.


## Issue #34 and #32/#33 follow-up: pushed, three-OS CI passed (2026-10-29)

Implementation and test follow-up `b8f1f84` are pushed to `main`.
[Native CI 40804700576](https://github.com/tya5/shellboy/actions/runs/40804700576)
passes format, strict all-target Clippy and all-target tests on all three OSes:
Linux **1,367 passed / 0 failed / 24 ignored**, macOS **1,366 / 0 / 25**,
Windows **1,263 / 0 / 19**, each across 80 groups. The dedicated Windows
overflow-recovery diagnostic also passes once separately; do not double-count
it as an additional distinct regression. See [acceptance](../validation/acceptance.md).

Early maximum safe reduction, explicit-hint pre-POST checks, shared Thread
keyword/semantic scope, a separate header deadline and truthful transport
facts are implemented. Repeated known-incomplete uploads stop in recovery.
The #32 autosave/receipt and #33 index-stop/store-upgrade review findings are
fixed. See [issue #34](issue-34-plan.md) and [review round 5](review-round-5.md).

Native findings are tracked rather than hidden: the explicit RAG writer lease
release in `f659197` passes ownership tests and 280 local parallel cases;
FIFO fixtures no longer depend on per-item timers. `b8f1f84` separates IPC
notification and whole-owner cleanup bounds and strengthens synthetic attachment
preconditions/diagnostics. All those cases pass the final native run. The exact
cause of the earlier attachment watchdogs remains unproven; a green rerun is
not evidence of a transport fix.

The current production executable also passes ten-chat HTTP+PTY, docs33 and
RAG CLI13. Local format/strict Clippy/full tests pass 1,366 cases; the later
fixture-only changes additionally pass their focused 19 cases. No external
model API or default user data is used. No release or installed-binary update
is included.

Representative operational retry/default tuning remains unmeasured; count
eight and the two-minute header deadline are provisional with recorded revisit
conditions. Source consumption does not prove peer delivery; exact socket reuse
is unknown. Historical loopback failure and post-reboot baseline evidence remain
separately attributed in acceptance and decisions.


## Review round 4: fixes committed, whole-suite gate unresolved (2026-10-29)

The reviews of `e977dfe` confirm #19/#20/#27/#30/#31 are resolved. #32's four
new findings are addressed in `7fb41d9`: shutdown persistence precedes UI waits,
autosave is independent of UI capacity, receipt scans repeat fairly and Clone
cannot consume the main reserve. #33's Medium and eight Low findings are
addressed in `c6f2b39`, including schema-11 counter migration and failure/pause
preservation. `8368874` changes only local HTTP mock transport behavior.

Focused storage, index-worker, IPC, frontend and RAG checks pass; see the
[tracking record](review-round-4.md) and [acceptance](../validation/acceptance.md)
for exact evidence and unsuccessful attempts. The final standard check passed format, strict Clippy and compilation, but
ended with two failed library cases and one stuck summary case after the other
591 finished (579 passed / 2 failed / 10 ignored). See acceptance for names and
the limited baseline comparison. The manual HTTP+PTY initial-delta observation remains unsuccessful;
prior whole-suite/manual success below is historical. No push, release or
installed-binary update is part of this request. All seven issues remain open
pending their push and native three-OS CI gate.


## Latest comments and #32 / #33: verified locally (2026-10-29)

The latest comments supersede parts of the previously verified batch below.
Implementation is committed locally as `02b994a` (#32/shutdown delivery) and
`0a72f9c` (#33 and review corrections). The final standard check passed format,
all-target strict Clippy and **76 groups / 1,334 passed / 0 failed / 24 ignored**.
The [tracking plan](issue-32-33-plan.md) covers every item.
The documentation catalogue remains English; only the User Guide retains a
Japanese translation. Search language is not prescribed. Runtime UI language is
unchanged.

#32 reserves bounded main-loop delivery capacity and preserves priority actions
through receipt batches and shutdown. #33 isolates startup migrations, removes
runtime compatibility branches and deprecated CLI/config entries, and advances
the wire protocol to 2. Existing conversation schema 10 and RAG schema 3 remain;
no automatic paid index rebuild or changes to user data are performed.

Additional actual-executable checks passed: offline docs 33, RAG CLI 13,
macOS deletion PTY 5, and local HTTP/PTY 10 conversations with exact canonical
outputs. The isolated ten-thread delivery test passed (action p50 6.50ms, p95
6.84ms, lagged 0, seven 250ms UI pauses). These are synthetic observations, not
production latency guarantees. Links, schema equivalence and secret scans passed.

Push, release, three-OS CI and installed-binary updates are outside this request.
The intended next release is 0.2.0; the package remains at the last released
version until release preparation. Earlier sections below are historical results.

## Latest reviews #19/#20/#27/#30/#31 (2026-10-29; verified locally)

All four Medium and eight Low findings from #31 are resolved or adopted as
recorded choices in the [tracking table](issue-31-documentation-review.md),
including the added pre-1.0.0 no-shim policy in AGENTS. Runtime UI language and the
system prompt remain unchanged. Recovery discovery and guide/real-operation
navigation are covered by cross-component regressions.

The reopened-issue re-review confirms prior Medium fixes. Its additional Low
findings now have bounded fixes or recorded limitations in the
[tracking plan](reopened-19-20-27-30.md): stopped-admission warning, deletion unwind
recovery, complete warning-path test, symlink-root protection, precise key/sync
wording, readonly repair/charge hint and worker wakeup notification. Explicit-force
presentation remains best effort. Exceptional full-reserve priority delay is
tracked separately in Issue #32 rather than claimed solved.

The final standard check passed **76 groups / 1,322 passed / 0 failed / 24
ignored**, including strict Clippy and format. Offline docs (33 checks), actual
RAG CLI (13 scenarios) and the separate ten-thread delivery pressure fixture
passed, along with five deletion PTY scenarios and ten HTTP-mock/PTY
conversations. Current acceptance records distinguish native-platform and terminal
coverage. Changes remain local: no push, release, version bump, installed binary
replacement, paid API or user-data modification. Issue closing gates still require
push and three-OS CI.

## Issue #20 clarification for 0.2.0 (2026-10-29; verified locally)

The updated ticket withdraws Windows legacy-key compatibility. Removed the
lookup and its two retention tests; corrected the adopted specification, RAG
design, English/Japanese guides and the Low 2 disposition. Windows uses current
slash keys and earlier indexes must be recreated. No user index is modified.
Format and all-target strict Clippy passed, as did four focused RAG/docs test
groups (40 passed, 0 failed) and 33 actual offline docs checks. The full-suite
result below belongs to earlier `deee3e1`, before this follow-up. No push, release,
version bump, installed-binary update or user-data change occurred.


## Reopened #19/#20/#27/#30 (2026-10-29; local verification complete)

All four Medium findings are fixed. Deletion cleanup write failures stop owner
admission while preserving confirmed deletion plus warning; file extraction
failures no longer block unrelated RAG removals; readonly search errors do not
stop the writer; root/worker UI updates share one ordered bounded outbox.
Every Low finding has a fix or explicit disposition in the
[reopened-issue plan](reopened-19-20-27-30.md).

The final standard check passed: **76 groups / 1,315 passed / 0 failed / 24
ignored**, with format and strict all-target Clippy. Additional delivery pressure,
actual-executable RAG (13 scenarios), offline docs (33 checks), deletion PTY
(5 scenarios) and local HTTP+PTY (10 completed conversations) passed. See
[acceptance](../validation/acceptance.md) for measurements and untested cases.

Changes are local commits only. Current-task Windows/Linux CI and push are not
performed; issues remain open pending their requested push/three-OS gates. No
release, installed-binary replacement, paid API call or user-data change occurred.
The pre-existing English documentation commit remains on the same local branch.
Below are historical records of earlier tasks/releases.

## English documentation defaults (2026-10-29; complete locally)

All 13 unsuffixed product guides are English. Twelve Japanese user-facing counterparts use `.ja.md`; the Agent Guide is English only. Root README/AGENTS and documentation entry points are English. Existing guide IDs remain stable; bundled docs metadata/categories and the RAG docs scope use English. Japanese guide files remain in source/release archives rather than adding a second runtime catalogue.

The [language policy and UI evaluation](../design/documentation-language.md) recommends an English-default UI with an explicit Japanese startup choice in a later task. No UI implementation, locale configuration, Core state, database, or system prompt changes are included. The current installed/published 0.1.6 is unchanged; these are local source changes, with no push/release/install requested in this task.

Translation review, 713 relative links/50 heading fragments, and command-flag/TOML checks passed. Format and all-target strict Clippy passed; focused docs/RAG tests passed in 7 groups (52 passed, 0 failed). Actual offline docs passed 33 checks / 13 guides / 3 categories / 127 bundled links, plus explicit English catalogue/Agent Guide and Unicode-literal checks. See [acceptance](../validation/acceptance.md) for scope and limits. Work is committed locally without push, release, or installed-binary changes. Earlier sections below describe previous work.

## v0.1.6公開・常用更新完了

#19〜#30の設計・実装・検証を完了し、検証済みsource `025388c`を[v0.1.6](https://github.com/tya5/shellboy/releases/tag/v0.1.6)として公開しました。最終ローカル標準checkは76群1,296 passed / 0 failed / 24 ignored、[3 OS CI](https://github.com/tya5/shellboy/actions/runs/40712696984)はWindows 1,195 / macOS 1,296 / Linux 1,297 passed・全OS failed 0。性能用6種類を別途実行し、実HTTP+PTY 10会話・削除PTY 5項目・RAG CLI 10項目・docs 33項目も成功しました。

廃止予定の配布runnerを`42c9519`でmacOS 15へ変更し、既存tagを固定して再ビルドするdispatchを追加。[配布workflow](https://github.com/tya5/shellboy/actions/runs/40717582688)は全4 jobが成功し、全buildが同じ025388cを使ったことを確認済みです。全3 archiveの認証なし取得・checksum・同梱内容・CPU形式、macOS版のminos 14.0とversion/help/offline Guideを確認しました。

常用`~/.local/bin/shellboy`も公開0.1.6へ原子的に更新し、旧0.1.5はGit管理外へ保持。配置後SHA-256は`ed1bd720e676e1ba3d4c0f74a268327bf82d04f4a1cf74703253cf26876d0d87`で配布版と一致。既定データ・設定・稼働processは変更しておらず、再起動から適用されます。次回起動前にbackupが必要なDB移行はREADMEに明記しています。

全12 Issueへ完了コメントを残しcloseしました。[追跡表](issue-19-30-plan.md)、[判断記録](decisions.md)、[検証範囲・未実施](../validation/acceptance.md)を参照してください。以下は作業当時の記録です。

## Issue #19〜#23の追補（ローカル検証済み、未公開）

- #19: 削除成功と後片付け警告の分離、閉じた一覧の失敗通知、重複削除抑止、過去のgeneration履歴に依存しない有限候補、画像失敗の二重表示と確認キーを修正。
- #20: sourceの永続除外glob、既定dot/self-DB除外、unsupportedのskipped分類、完全scanだけのremoved判定、独立RAG schema 1→2の除外列migration。
- #21: scope別の検索実施状態・不足量・回復手順と集約警告。確認済み未準備だけのhybrid成功で、実エラーを隠さない。
- #22: source別の走査/内容更新時刻・現profileの不足chunk数・上限付き失敗一覧、failed/staleの区別、semantic dry-runの量と課金可能性。最終結果は既存shell wait/readで回収するガイド。
- #23: 0〜4096の抜粋制限とpayload_chars。既定512と既存JSONを維持し、forkの生成元/採用先を潰す重複削除は見送り。0指定の固定fixtureで出力量を測定する。

採用設計・ガイド・[判断記録](decisions.md)を更新しました。新しいCore操作・表・worker・queue・eventはありません。globsetの固定依存と独立RAGの除外列だけを追加しています。標準checkは73群1,274 passed / 0 failed / 19 ignoredで成功し、CLI 10項目・macOS PTY 5項目・同梱docs 33項目も確認しました。詳細は[acceptance](../validation/acceptance.md)。既定データ・設定・稼働process・常用binaryは変更していません。利用者の追加指示により対象を#19〜#30へ拡大し、全件完了後にpush・0.1.6公開・常用binary更新へ進みます。#24〜#30は設計・変更前測定の準備中です。


## 常用ローカルバイナリ更新（2026-10-28）

利用者の指示により、`~/.local/bin/shellboy`を公開macOS ARM64版0.1.5へ更新しました。公開archiveのSHA-256を再照合し、archive内の実行ファイルを同じdirectory内の一時fileから原子的に配置。旧binaryはGit管理外へ退避しました。配置後のSHA-256一致、version=0.1.5、help、オフラインAgent Guideが正常終了することを確認済みです。既定データ・設定・稼働processは変更せず、再起動から適用されます。以下の常用0.1.4の記述は公開直後の記録です。


## v0.1.5公開完了

検証済みsource `25d53bd` をタグ `v0.1.5` としてpushしました。#16〜#18のレビュー追補と#19の会話一覧からの削除を含みます。[native CI](https://github.com/tya5/shellboy/actions/runs/40604076661)は各71群、Windows 1,140 passed / 0 failed / 14 ignored、macOS 1,245 / 0 / 19、Linux 1,246 / 0 / 18で成功。fmt・全target strict Clippyも3 OSで成功しました。

[配布workflow](https://github.com/tya5/shellboy/actions/runs/40605371702)は全4 jobが成功し、[v0.1.5](https://github.com/tya5/shellboy/releases/tag/v0.1.5)を公開しました。Windows ZIPを含む3 archiveの認証なし取得・SHA-256一致・同梱内容・CPU形式、取得したmacOS版のversion/help/オフラインguideを確認済みです。#16〜#19へCI・公開結果をコメントしています。既定データ・設定・稼働process・常用0.1.4 binaryは変更していません。検証の詳細は[acceptance](../validation/acceptance.md)を参照。以下の未公開・未実施の記述は作業当時の記録です。


## Issue #16〜#19: レビュー追補と会話一覧の削除（未公開）

#16〜#18のレビューは`641da47`で対応しました。現在依頼の後ろの作業省略通知、対象markerを特定した復元、mode別の境界候補、実際の添付除外だけの警告、縮小を採用しなかった理由の保存を追加しています。コミット再分割をしない理由、旧履歴の入力見積もりの限界、明示summaryの扱いは[判断記録](decisions.md)へ残しました。

#19は`92a875f`と`68e2f98`へ実装しました。既存Coreの削除影響照会・削除を会話一覧のDelete／Ctrl+Dから呼びます。対象タイトルと影響を確認し、子孫削除は既定false、D／Spaceで再照会、Yで実行、N／Escで取消し。現在会話は新しい下書きへ、背景会話は一覧の隣へ移ります。遅い一覧応答・保存・画像取得で削除済み状態を復活させない整理も含みます。新しいCore操作・永続表・worker・queue・event・依存は追加していません。

最終source `31822c0` の標準 `sh scripts/check.sh` は終了0。fmt・全target strict Clippy・71群1,245 passed / 0 failed / 19 ignoredで成功しました。staged差分と公開基点以降の追加履歴のgitleaksは検出0。 macOS PTYの5項目と同梱docs 33 CLI確認も成功。[acceptance](../validation/acceptance.md)に根拠を記録しました。利用者の追加指示により、検証後にpush・3 OS CI・v0.1.5の公開へ進みます。既定データ・設定・稼働process・インストール済み0.1.4は変更しません。


## Issue #16〜#18（未公開）

2026-10-28、#16〜#18の更新コメント（途中範囲omit）を取り込み、`e8153f6`へ実装・設計・ガイド・回帰試験をコミットしました。構造移動は`5ee28ba`へ分離。共通境界検証、切断後の決定論的縮小、範囲指定spill/summary/omit・prefix trim・復元、入力見積もり、TUIの縮小概要と`/restore`に対応しています。新規table/worker/queue/event/依存はありません。

最終の標準checkはfmt・全target strict Clippy・70群1,219 passed / 0 failed / 19 ignoredで成功。CLI helpと同梱guideの実行、差分と追加2commitのgitleaks検出0を確認しました。[acceptance](../validation/acceptance.md)に根拠と未実施を記録。会社proxyの大context切断率改善・Windows実機は未確認です。省略元の要約はmarker全体単位、復元後も添付は自動再送しません。既定データ・設定・稼働process・インストール済み0.1.4を変更せず、push/releaseは行っていません。


更新: 2026-10-27。検証済みsource `60847e3` を [v0.1.4](https://github.com/tya5/shellboy/releases/tag/v0.1.4) として公開しました。#15と#4/#9/#10/#11/#13/#14のレビュア指摘、#12の復旧通知を含みます。[最終3 OS CI](https://github.com/tya5/shellboy/actions/runs/40516537195) と [配布ビルド・起動確認・公開](https://github.com/tya5/shellboy/actions/runs/40518207186) は成功しました。全archiveの認証なし取得・SHA-256・同梱内容・CPU種別を確認済みです。

ローカルbinaryも公開macOS版0.1.4へ更新し、配布版とのSHA-256一致とhelp/version/同梱ガイドを確認しました。binary SHA-256は `c014c22c4c0b9f09abd57dbbb90f576e5772dd71da48c5e2d662440df76723d4`。設定・既定DB・利用中processは変更せず、再起動から適用されます。v0.1.3と同じschema v9を使い、新設定を記入した後に旧版へ戻す際は新項目を除いてください。過去の未公開・未実施の記述は当時の記録で、最終公開結果は [acceptance](../validation/acceptance.md) を参照してください。

## v0.1.4: Issue #15とレビュア指摘への対応

#15のThread session header、任意prompt_cache_key、正確なattemptに結び付くcached_tokensのF6表示を実装しました。#4/#9/#10の文書と再描画試験、#11のHTTP error本文timeout再試行、#13の要求文脈整理、#14の正常SSE後の有限drainと会話経路のpool検証を含みます。追加レビューで見つかった使用量SQLの巨大値の一時複製、drain取消し時の受信推論欠落も修正しました。新schema・依存・worker・queueは追加していません。

最終標準checkは70群1,179 passed / 0 failed / 19 ignored、fmtと全target strict Clippy、履歴/差分の秘密情報検査が成功しました。LiteLLM/lunaの合成4要求も成功し、header有効/無効とも2回目に23,040/23,267 cached_tokensを確認しました。header単体の改善効果とは断定しません。初回pushのCIはLinux/macOS成功、Windowsの既存checkpoint観測試験1件が失敗したため、登録と更新の競合・idle機会の待機を試験側で修正しました。製品の保存処理は変えず、fmt・全target strict Clippyと対象3件が成功しました。次のWindows CIではcheckpointが成功し、別の既存管理画面試験で終了待ちだけがtimeoutしたため、fixture cleanupの共通化・直接await・進捗診断を追加し、Windowsの独立DB fixture同時数を2へ抑えました。製品の終了処理と明示的な並行性試験は変更しません。最終3 OS CIは全70群ずつ成功し、v0.1.4の公開と全archiveの実取得・checksum検証、ローカル更新まで完了しました。公開結果は [acceptance](../validation/acceptance.md) に記録しています。既定データ・設定・利用中processは変更しません。

## v0.1.3公開時の記録

更新: 2026-10-27。検証済みcommit `bbb9758` を [v0.1.3](https://github.com/tya5/shellboy/releases/tag/v0.1.3) として公開しました。#6/#7/#8、Thread一覧の状態色、起動取消し試験の安定化を含みます。ローカル標準checkは70群1,127 passed / 0 failed / 15 ignored、[3 OSのnative CI](https://github.com/tya5/shellboy/actions/runs/40482476917) と [配布ビルド・起動確認・公開](https://github.com/tya5/shellboy/actions/runs/40484109212) はすべて成功しました。全archiveの認証なしダウンロード・SHA-256・同梱内容を確認し、ローカルbinaryも公開macOS版0.1.3へ更新しました。設定・既定DB・利用中ownerは変更していません。

v0.1.2と同じschema v9・保存先・既存CLIを使い、既存設定は編集せず引き継げます。新しい設定項目を記入した後にv0.1.2へ戻す際は、新項目を除いてください。旧tag・配布物は保持しています。以下の個別変更節にある未実施・未公開は当該変更時点の記録で、公開時点の最終結果は [検証状況](../validation/acceptance.md) のv0.1.3節を参照してください。

## ローカル試用バイナリ更新（2026-10-27）

利用者の指示で、`90cf354`までの修正を含む検証済みdebug binaryを`~/.local/bin/shellboy`へ原子的に配置しました。ビルド元と配置後のSHA-256一致、help/version、同梱設定ガイドの取得を確認済みです。旧binaryはGit管理外へ退避しました。表示versionは未リリースのため0.1.3のままですが、EOF修正と#9/#4/#10〜#14を含みます。起動中のprocessは切り替えず、次回起動から適用されます。設定・既定DB・push/releaseは変更していません。

## Issue #14: ownerのHTTPクライアント再利用（未リリース）

#13を`1bcc19a`へ分けた後、Store所有の接続別client表を会話・要約・索引・意味検索・モデル一覧で共有しました。idle poolは45秒、APIキー/headerは要求ごとに解決し、SSE terminalでの終了時点は維持します。HTTP(S) proxy/no-proxyの環境設定変更は再起動後の反映です。独立RAGとテストのconstructorは維持し、新worker/queue/永続表は増やしていません。

mockの複数要求1 TCP、Control経由の再利用、設定分離、資格情報差替え、接続の再確立が成功。実binary/PTYでも、keep-aliveと通知した接続を予告なく閉じるmockに対し、同じTurnが2本目のTCPで正常完了しました。LiteLLM/lunaの合成4要求は約1.36〜1.49秒で完了しましたが、速度優位の証明とはしません。最終標準checkはfmt・全target strict Clippy・70群1,164 passed / 0 failed / 18 ignoredが成功しました。最終sourceの63.18秒outage試験とベルPTY再確認も成功しています。詳細と未実施は [acceptance](../validation/acceptance.md) へ記録します。インストール済みbinary・既定データ・push/releaseは変更していません。

## Issue #13: HTTP受信の事実と再試行判定を整理（未リリース）

#11/#12を`1a1ab57`へ分けた後、HTTP層の再送許可をResponseFactsへ置換し、Driverの1関数で対象を判定する構成へ整理しました。event分類を共有し、期限を時間管理だけにし、非stream JSON読取とGET/POST送信を共通化しました。保存形式・再試行挙動・接続clientの寿命は変えていません。

対象8群564 passed / 0 failed / 4 ignored。http.rsの製品部分746→308行、response_attempt166→95行、HTTP層の再送許可生成4→0か所です。型付き事実と通常moduleへの分割であり、全module合計行数の削減とは主張しません。最終静的検査は [acceptance](../validation/acceptance.md) へ記録します。次は#14の接続別client再利用です。

## Issue #11/#12: 長時間の再試行と復旧ベル（未リリース）

会話の自動再試行を連続失敗予算へ変更し、正常応答の採用成功でリセットします。既定8回・指数待機上限60秒、metadataのみの切断/timeoutと部分応答の切断も対象にしました。部分応答は原文を保全して会話入力から除外し、response_retry_partial=falseで後者を無効化できます。Retry-Afterを600秒まで短縮せず待ち、超過は指定時間を示して復旧します。

既定有効のui.bellは復旧CASのcommit後だけBELを出し、背景/子会話も対象に2秒で集約します。起動済み状態・停止・自動再試行待機では鳴らしません。新しい表・永続状態・worker・queue・依存は追加していません。既存broadcastはbest effortです。

対象8群562件、別枠の61秒proxy障害（実測63.15秒）からの自動復帰、実binary/macOS PTYの有効/無効BEL数1/0を確認しました。最終静的検査と検証範囲は [acceptance](../validation/acceptance.md) に記録します。続いて#13は動作を維持するHTTP整理、#14は接続client再利用として独立commitで進めます。push・release・インストール済みbinaryの更新は行いません。

## Issue #10: 接続先固有の履歴item ID（未リリース）

送信用copyからmessage/function_callの直下idだけを外し、call_id・phase・status・未知フィールド・同epoch reasoningを維持します。通常履歴・wrapper・直接role・保存済みspillに共通適用し、adapter版を2へ上げました。元DBとspill原文は書き換えません。

既存DBの再オープン、生存owner内のHTTP400復旧待ち→明示/retry、実spillの再送、旧adapter cacheの再構築を確認しました。対象6群553 passed / 0 failed / 3 ignored、最終all-target strict Clippy・fmtが成功しました。owner再起動で停止する旧Runをretryする新仕様は加えていません。同じThreadの履歴を使った新しい依頼は現行変換を使います。ローカルLiteLLM/lunaの合成2要求は正常完了しましたが、reasoningは返らず、その実provider再送とWindows社内proxyは未検証です。最終テスト結果は [検証状況](../validation/acceptance.md) に記録します。push・release・インストール済みbinaryの更新は行いません。

## Issue #4: 環境別の起動ガイドとPATH（未リリース）

設定ガイドに端末・起動元shell・モデル用shellの区別と、Windows PowerShell/Git Bash、mintty、WSL、macOS/Linuxの構成を追加しました。PowerShell 7とGit BashのTOML例、避けるランチャー、Windows版からWSL shellを使う構成が対象外であることを示します。minttyはConPTY対応があるため一律非対応とはせず、未検証の構成として案内します。

モデル用shellのPATHは自動設定される実装へ説明を修正しました。macOSの実binaryを配置先なしの親PATHから絶対パスで起動し、モデルのBashから短いCLI名でversion/docsを実行できました。ガイド単体8件と最終CLI3件、TOML例3件、相対リンク検査が成功しました。Windows/WSLの対話実機は未実施です。製品Rustコード・設定・保存データ・公開版・ローカルbinaryの変更はありません。

## Issue #9: Ctrl+Lの全画面再描画（未リリース）

通常UI・一覧・詳細・popup・選択固定中のCtrl+Lで、状態を保持して画面と差分buffer・リンク領域を無効化します。送信/改行へ同じキーを割り当てた場合は設定を優先し、helpへ無効理由を表示します。再描画予約はbool一つへ集約し、既存max_fpsで処理します。Core操作・表・worker・queue・依存は増やしていません。

実PTYで物理cursor照会待ちを検出したため、同一viewportのresize経路でclear相当を行います。最終5群549 passed / 0 failed / 3 ignoredとall-target strict Clippy・fmtが成功しました。GUI端末の視覚確認とWindows実機検証は未実施です。保存データ・公開版・インストール済みbinaryは変更していません。

## EOF実装監査とSSE framing修正（未リリース）

Windows/v0.1.2のEOF頻発報告を受け、自前parserで先頭BOMとCR単独改行によるcompleted取りこぼしを再現し、修正しました。BOMの単一completed streamは報告と同じEOF文言、CR単独はpartial EOFです。通常のcreated先行streamではBOMだけで頻発を説明できず、会社Windowsの実原因は未確定です。HTTP受信loopにEOF通知の追い越しやWindows専用parserは見つかっていません。

既存の完成条件・tool採用・retry条件は維持し、EOFに本文なしの受信/解析カウンタと固定分類を追加します。対象8群529件（重複排除）と最終all-target strict Clippy・fmtが成功しました。修正はローカルsourceのみで、公開済み0.1.3とインストール済みbinaryには未反映です。検証範囲と環境の区別は [検証状況](../validation/acceptance.md) に記録しています。


TUI、同一ownerへ接続するCLI、Responses互換通信、shell、親子の会話と実行、待機、分岐履歴、要約・スピル、添付、埋め込み索引、GC、同梱ガイド、独立RAGを実装しています。責務と対象外は [適用仕様](../design/effective-spec.md) に記載します。

## Thread一覧の状態色（v0.1.3）

取得済みの状態に応じてタイトルと状態欄を色分けしました。実行/準備/稼働はシアン、待機/停止処理中は黄色、復旧待ち/失敗は赤、完了は緑、それ以外は通常の前景色です。文字・親子/現在Threadのmarker・選択背景は維持し、狭い画面でもタイトル色を使います。一覧page更新で同じIDの状態が変わると色も変わります。Core・一覧取得/更新の契約は変更していません。対象テスト13件が成功しました。検証範囲は [検証状況](../validation/acceptance.md) に記録します。

## Issue #6: 受信記録の注意表示（v0.1.3）

途中で切れた応答のpreviewは、元Turnが現在復旧待ちの間だけ注意色にし、回復・停止・処理再開後は通常通知へ変えます。空本文の非表示、監査原文、元Turn・source ID、モデル再送対象外は維持します。スクロール位置を固定している本文窓にも最新の表示分類を反映し、通常通知の省略groupで本文を隠しません。

受信一覧は通常のRust子moduleへ投影を分け、ローカル時刻・同Turnの元依頼の有限抜粋・保存状態で見分けられるようにしました。ページ32件と原文への導線は維持しています。新しいCore状態・表・worker・event・依存は追加していません。対象6群571件と最終all-target strict Clippy・fmtが成功しました。検証結果と未実施は [検証状況](../validation/acceptance.md) に記録します。

## Issue #7: 未受信時の有限再試行（v0.1.3）

#8のHTTP期限・受信観測を利用して、会話の未受信一時失敗だけを既定2回再試行します。接続別の回数・待機上限、Retry-After、取消し可能な待機、既存attemptへの失敗/回数/重複課金可能性の記録とTUIの回数表示を追加しました。予算はTurn/generation内で共有し、tool成功やcontext圧縮では復活させません。受信済み断片、timeout、認証・形式エラーは再送しません。新しい表・worker・queue・EngineEvent・依存は追加していません。

`3569524` の標準checkは70群1,120 passed / 0 failed / 15 ignoredで成功しました。対象9群535件も成功していますが二重計上しません。その後の上限到達時のTUI段階名の補正は対象4群474件と最終all-target strict Clippy・fmtが成功しました。全体結果と最終表示差分の検証範囲は [検証状況](../validation/acceptance.md) に記録します。先行 `13b96a1` の [CI](https://github.com/tya5/shellboy/actions/runs/40449915241) は3 OSとも成功しましたが、今回#7のnative CI成功には読み替えません。利用者の設定・保存データ・利用中owner・インストール済みbinaryは変更していません。

## 公開後のWindows CI失敗の切分け（v0.1.3）

文書のみのcommit `211750e` の [CI 40420705214](https://github.com/tya5/shellboy/actions/runs/40420705214) はmacOS/Linux成功、Windowsで起動取消し試験1件が失敗しました。v0.1.2の3 OS成功は当時の記録として維持します。旧試験の外部SQLite writer解除を2.3秒遅らせるとmacOSでも同じエラーを再現でき、製品の2秒のbusy timeoutと試験の通知待ちが競合する条件を確認しました。Windowsで実際に発生した待機時間は未確定です。

起動進捗callbackの同じ呼出しで取消す試験へ変更し、実移行完了・close・owner解放・endpoint未公開を検証します。受付済みwriterの所有保持は既存storage試験で別に保証します。製品のtimeoutや取消し順序は変更していません。検証結果は [検証状況](../validation/acceptance.md) に記録します。`305e088` のpush前標準checkは全69群1,103 passed / 0 failed / 15 ignoredで成功しました。修正後のWindows native CI結果、release、Issue #3のクローズは本記録時点では未確認・未実施です。

## Issue #8: HTTP停滞対策（v0.1.3）

接続別のHTTP期限を共通化しました。会話・要約は無受信600秒（0で無効）、embeddingは要求全体60秒、モデル一覧は同設定と20秒の短い方です。ヘッダー待ち・本文・エラー本文を対象とし、timeoutには段階・経過・設定名を残します。索引は既存retry/pauseへ渡し、検索には呼出し元切断・owner停止を伝播します。TUIは30秒以上の無受信を既存footerへ補足し、途中本文は復旧待ちでも保全します。新しい表・worker・queue・依存は追加していません。

`6aeac45` の標準checkは69群1,102 passed / 0 failed / 15 ignored。その後の `32e3359` はHTTPエラー本文の非永続受信通知だけを補強し、単体・HTTP関連473件と最終all-target strict Clippy・fmtが成功しました。対象を分けた証拠は [検証状況](../validation/acceptance.md) に記載します。高推論の実proxy測定はHTTP400で成立せず、600秒は変更可能な暫定既定値です。未受信時の自動retryは別Issue #7として分離しています。既定DB・設定・実行中owner・インストール済みbinaryは変更していません。

## レビュー対応goal

v0.1.1公開後、利用者の指示でレビュー対応を再開しました。製品はこのリポジトリ、非公開台帳・旧証拠監査は独立したローカルGitへ置きます。台帳に追加指摘19件も含め、古い定型完了文を個別根拠へ直し、反証や確認不足の親項目は検証待ちへ戻して再検証しました。旧hashを公開hashへ読み替えません。

索引選択・巨大raw参照・停止receipt・検索identity・末尾cursorに加え、復旧CASとTurn作成の共通化、LiveRegistryの所有境界、Core通知の表示責務、Turn境界SQLの索引化を実装しました。TUIは保存本文の取得まで受信済み表示を保持し、中断・ツール・エラーを構造化して表示します。長い出力の省略・折返しを含め、原文との位置対応を修正しました。

`f488196` の単体試験428件が成功しました。実WezTermセルで復旧→retry、複数tool、正式な終了記録のgroupとF6原文を確認し、現行UI経路のrelease負荷測定3回と実PTY14回も成功しました。画像取得はOS側の失敗で未実施です。条件は [検証状況](../validation/acceptance.md) に記録しています。標準checkは全68群・1,058成功・失敗0、台帳の全終端gateも成功しました。219項目は217完了・Windows実機なし2環境対象外で、判断待ちはありません。レビュー完了時点ではローカルcommitのみでした。利用者の指示により、後続の追加レビュー対応を含めてv0.1.2として公開しました。v0.1.1のtag・配布物は保持し、既定設定/DBを変更する操作は行いません。

## v0.1.2公開完了

受信本文の位置・重複表示、RAG rawの一括検証走査、管理画面の詳細表示、起動診断、macOSユーザー一時領域、Quit受付後のtool起動抑止を修正しました。Issue #3は観測のreceipt除外、現instanceの終端結果の期限切れ保護、`operation get`への照会統合で対応しています。追加レビュー7項目は全件の検証を終え、判断理由は [判断記録](decisions.md) に残しています。

`~/.local/bin/shellboy`も公開済みmacOS版0.1.2へ更新し、配布版とのSHA-256一致とhelp/versionを確認しました。設定・既定DB・利用中のprocessは変更していません。次回起動から新バイナリが使われます。schema v9更新後は旧版で同じDBを開けないため、戻す可能性がある場合は起動前に整合backupを用意してください。詳細はリリースノートを参照してください。

## v0.1.1公開完了

v0.1.0以降の修正を、検証済みcommit `e55da58` のtag `v0.1.1` として公開しました。最終Responsesの採用と受信済み本文の保持、Windowsの隠し環境変数、Unix IPCの自動配置、Enter直後の送信状態・診断が対象です。3 OSのnative CIはWindows 925件、macOS/Linux各1,025件成功。Windows x64・macOS ARM64・Linux x64のrelease buildと起動確認、全archiveの公開ダウンロードとSHA-256照合も成功しました。初版のtag・配布物は置換していません。

ローカルの `~/.local/bin/shellboy` も、公開済みmacOS版を検証して配置しました。当該リリース時点の `shellboy --version` は0.1.1でした。実行中processの停止や設定・履歴の変更はしていません。CI・配布物の確認範囲は [検証状況](../validation/acceptance.md) に記録します。

## Enter直後の送信状態

ローカル試用用に `796437e` の開発ビルドをユーザーの `~/.local/bin/shellboy` へ配置し、ビルド元とのSHA-256一致、配置後のhelp/versionを確認しました。未作成だったShellboy設定へ既存のLiteLLM接続設定を引き継ぎました。旧履歴の移行や実行中processの切替はしていません。

Enterを押した時点で既存ステータス行に「送信受付中」を表示し、同じアニメーション時計で動かします。保存成功後は対応message IDを履歴で確認するまで「保存済み・表示待ち」を表示します。すでにRun/Turnが進んでいる場合はその段階を主表示に維持し、表示待ちを併記します。複数送信・経過時間・失敗時の入力保持と、通知順序の前後・高速完了・会話切替を扱います。

既存の有限診断writerへmessage_sendを追加し、draft ID/revision・実際のoperation ID・保存message IDを関連付けます。保存成功をUI通知前に記録するため、保存前の待ちと通知・履歴・描画側の問題の切り分けに使えます。本文・添付pathのログや新しいCore状態・表・workerは追加しません。設計は [実行状態表示](../design/tui-activity-indicator.md)、調査手順は [診断ログ](../guides/recovery-and-storage.md#diagnostic-logs) を参照してください。

macOSで対象8 suiteの441 passed / 0 failed / 3 ignored、strict Clippy、fmt/diff、同梱docs検証、staged秘密情報スキャンが成功しました。詳細と未実施範囲は [検証状況](../validation/acceptance.md) に記録します。修正はv0.1.1へ含めて公開しました。利用中ownerは変更していません。

## 初版公開後のストリーム修正

途中の受信JSONと最終responseの差だけで復旧待ちにする独自照合を廃止し、検証済み最終responseを採用する方針へ変更しました。途中・最終の差は保存証跡と本文を含まない診断ログへ残し、ツールは最終responseの採用成功後だけ実行します。不正な最終応答・通信失敗等は既存の復旧対象です。

受信済み回答と平文推論を復旧待ちでも参照できる表示、再起動後の保存原文、全受信記録を辿るTUI `/received` を追加しました。成功時のメタデータ差だけでは回答を二重表示しません。既存worker・表・Core状態を増やさず、Thread削除後は従来のGCで本文を回収します。

修正sourceはcommit `d170da6` です。macOSの標準チェックは全68 suite、1,008 passed / 0 failed / 15 ignoredで成功しました。最終表示コードのstrict lib Clippy、同梱docsの33 CLI確認/13 guides/3 categories/116 links、秘密情報スキャンも成功しました。詳細は [検証状況](../validation/acceptance.md) を参照してください。公開済みv0.1.0の配布物は変更していません。会社のWindows・社内API proxyによる実機再検証は未実施で、以下の初版検証結果とは区別します。

## Windows隠し環境変数の修正

[Issue #1](https://github.com/tya5/shellboy/issues/1)へ対応し、`=::`、`=ExitCode`等を含む継承環境をshellへ渡せる検査へ変更しました。空名・NUL・名前の途中の`=`は引き続き拒否し、診断へは値を含めず変数名だけを有界・escape付きで表示します。環境値の`=`やUTF-16 code unit、設定envの名前制約は維持します。

macOSで共通UTF-16組立の4試験、対象strict Clippy、fmt/diffが成功しました。Windows専用のPowerShell起動回帰もv0.1.1のnative CIで成功しました。修正はv0.1.1へ含めて公開しています。詳細は [検証状況](../validation/acceptance.md) に記録しています。

## WSL/LinuxのIPC起動条件の修正

[Issue #2](https://github.com/tya5/shellboy/issues/2)へ対応し、XDG_RUNTIME_DIRが使えない環境でもOS一時領域に専用0700 socket directoryを自動で用意します。固定hashや保存先祖先の権限への依存を除き、接続両側のpeer uid照合、モデルshellへのSHELLBOY_SOCKET伝播、既存endpoint.json経由の人向けCLI接続を揃えました。別data-dir指定やinstance不一致で別ownerへfallbackしません。

mkdir前に予定pathを記録し、locatorのみ・空directory・bind後の各段階で落ちた場合も次回起動で検証して回収します。別owner・改変file・symlink・未知の内容は削除しません。Unix保存先は0700へ限定し、親の権限は変更しません。macOSで対象5 suiteの430件、umask002/XDGなしの複合条件の追加確認、strict Clippy、同梱docs検証が成功しました。詳細は [検証状況](../validation/acceptance.md) に記録しています。Linux native CIもv0.1.1で成功し、配布物を公開しました。WSL実機・別uidの実processでの確認は未実施です。

## 初版公開の完了範囲

- package・実行名・Rust参照・環境変数・既定保存先・製品名付き識別子をShellboyへ統一しました。旧名や旧保存形式の互換は追加していません。
- 利用者指定のMIT Licenseを追加しました。既存のインストール・設定・保存データは変更していません。
- 既存履歴はローカルに保持し、公開用には当初選別した320ファイルから独立したGit履歴を作成しました。非公開資料・過去レビュー・個人の画像やログは同梱していません。
- 未統合だった復旧表示修正を別commitで取り込み、元の保存JSON・完全値のコピーを維持しました。
- 公開用ソースでfmt・全target Clippy・67テスト群を実行し、982 passed / 0 failed / 15 ignoredでした。同梱docsのオフライン確認も成功しました。
- 公開用Gitの全履歴をgitleaksで検査し、検出0件でした。詳細は [検証状況](../validation/acceptance.md)、公開範囲と判断は [公開構成](publication.md) と [判断記録](decisions.md) を参照してください。

接続ごとの `ssl_verify`（既定true）を初版へ追加しました。HTTP(S)プロキシ/NO_PROXYはライブラリの既存環境変数を使い、設定ガイドにBash/PowerShell例を記載しています。TLS変更後のnative CIはWindows 891件、macOS/Linux各986件が成功しました。配布物は3 OSでrelease buildとhelp/versionを確認し、全archiveの公開ダウンロードとSHA-256照合も成功しました。後続のWindows試験待機上限調整は製品コードを変更しておらず、別commitの検証として [記録](../validation/acceptance.md) します。

改名前の作業履歴と公開用の新履歴は分離しています。名称変更・公開準備は旧goal全体の完遂とは扱いません。レビュー対応goalはv0.1.1公開後に再開しました。

Windows/Linuxのnative検証はGitHub Actionsで実施しました。実provider API、実IME・OS clipboard、各端末GUIの再検証は今回未実施です。既知の制限は [一覧](known-limitations.md)、レビュー台帳は [運用](maintenance.md) に記載します。

## Guide follow-up (#67, 2026-10-30)

Documentation only: the delegation guide now gives the parent/user the completed
child retention decision, preview-before-delete procedure and usage/audit tradeoff;
the User Guide fixes `at least 100ms`. The English shell guide contains a macOS
Seatbelt wrapper checked through a real synthetic model shell and isolated owner,
with direct-write/network tests, owner CLI calls and process-group stopping.
The English/Japanese User Guides link to it. Linux bubblewrap capability passes
an Ubuntu branch-only probe, but its complete proxy/IPC wrapper is deferred and
no executable Linux recipe is claimed. Windows gives unverified least-privilege
account/ACL, egress-policy and VM alternatives, not a shell-wrapper recipe.
See [verified and unverified scope](../validation/acceptance.md#guide-follow-up-67).
No Rust code, installed binary, real database, real provider or Release changes.

## First-run configuration guidance (#69, 2026-10-30)

Standalone `config init` exclusively creates the bundled commented template at
the selected path and leaves existing files/symlinks intact. `config check` needs
no owner/database, strictly loads that path, reports missing defaults/credential
variable names without values, and only GETs the bounded model catalog. API-root
suffix errors and 404 explain `/v1` versus `/v1/responses`; exact template
placeholders remain unfinished setup, not a ready configuration.

The existing empty welcome and send/recovery notices show Japanese setup facts,
path, minimal example and next steps; the welcome remains visible after a
rejected unsaved first send. Rendering architecture and source/history semantics
are unchanged. Guides (including the Japanese User Guide) and installer output
use init -> edit/set environment -> check -> restart/start. Keyless loopback
configuration and precedence are documented. AGENTS existence display is deferred
because it needs worker-fed observations and overlaps #41. No schema, toolchain,
provider login, interactive wizard, real-provider tests or Release changes.
See [validation](../validation/acceptance.md#first-run-configuration-69).

## Chat Completions conversation dialect (#64, 2026-10-31)

Connections select `api=responses` (default) or `chat_completions`. One HTTP-edge
adapter maps stateless requests/replay and bounded SSE into the existing Core
contract. Storage, schema, lifecycle, tools and retry/reduction/recovery remain
shared; only common input-character diagnostics delegate dialect projection to
the client. Catalog/check results disclose API and unsupported features.

Synthetic wire and loopback checks cover text, grouped fragmented tools and tool
results/images, reported/absent cache usage, length/incomplete/EOF, controlled-clock
timeout, 503/429 retries and explicit context reduction through real Core. Saved
usage and the shared F6 field projector retain cached-token facts and unknowns.
Usage received before a missing DONE is retained on failure, without adopting
incomplete output. The full local standard check (RUST_TEST_THREADS=2) passes,
including unchanged Responses tests. Ordinary exact-source native CI remains a
separate integration gate. No provider is live-tested; Gemini/caching and vendor
reasoning/tool metadata remain unverified/unsupported as documented. Anthropic's
OpenAI facade, extra_body/cached_content, native vendor APIs and provider login
are outside this version. No installed binary or real owner/data is changed.

## Chat wire tolerance review (#64 / #68 D-010, 2026-10-31)

The edge adapter accepts complete stop-terminated tool calls, repeated full
declared shell names, missing call ids derived stably from response id/index,
and omitted choices on usage chunks. Original finish reason, source identity,
derivation/repetition/omission facts are retained in output-item metadata so
normal Core persistence keeps them. Core execution, groups, storage and retry
policies remain unchanged. Incomplete calls and missing both identities are not
repaired. Four separate synthetic traces and negative/replay/persistence checks
pass locally; standard local validation and final native CI are separate gates.
No real-provider test, installed binary or user configuration is changed.

## OSC7501 terminal status (#54, 2026-10-31)

Default-on ui.program_status publishes generic root and at most32 nonidle Thread
records through the existing terminal writer between frames. Existing
activity::classify remains the only lifecycle classifier; no conversation/status
row rendering, worker/process/poller/queue/table/dependency is added. Aggregate
counts include overflow; done/seen handling is ephemeral and acknowledges actual
selected UI snapshots. Historical completion is not invented as new unseen work.

Local unit/transport and native disposable-PTY checks cover grammar/base64/UTF-8,
controls/bidi/format removal and all byte/id limits, all phase mappings/priority,
counts beyond32, diff suppression, eviction/idle/root clear, strict off mode,
selection acknowledgment and model-shell OSC isolation. tmux3.6a isolated-parser
smoke ignores a valid OSC report without corrupting printable text. This does
not qualify receiver GUI behavior: kitty/cmux/herdr, Terminal.app and WezTerm
visual acceptance remain unverified. Standard/rebased native gates are separate.


## OSC7501 review follow-up (#54, 2026-10-31)

The projection now opens a short-lived read-only SQLite connection inside the
existing two-slot presentation blocking pool, under existing frontend read
admission. It does not enqueue projection SQL on the persistence worker. One
read transaction keeps aggregate rows, retained titles and seen pruning on a
single snapshot; the connection closes after each read. A failed projection
preserves the last published snapshot/seen identities and marks status dirty
for retry at the existing coalescing opportunity, without another Changed event.
No schema, lifecycle classifier, worker, poller or frame/drawing change is added.

Focused native regressions pass for failure/retry and 10,000 synthetic Threads
with 9,999 Runs/Turns/model attempts while the persistence worker holds an
uncommitted update. Ten read-only projections take 100.828-120.397ms each
(mean 110.796ms) on native macOS ARM64/Rust 1.99.1 debug; these are observations,
not latency gates. The full metadata scan remains O(Thread count), now off the
writer queue. The full local standard check passes 1,737/0/32, layout 93, Python 7,
fmt and strict all-target Clippy; the disposable-PTY on/off/shell-OSC regression
passes through this reader. Final rebased/native CI remain separate gates.
Physical receiver behavior is not newly qualified by this fix.


## Semantic history retrieval guidance (#71, 2026-10-31)

Agent Guide now gives five concrete uses for indexed meaning, including recovery,
repeatable work and decision rationale across conversations. It distinguishes
known-ID/current-Turn reads, query-embedding cost, global versus Thread scope,
index coverage and historical evidence versus current user authority/state.
Omission notices retain keyword retrieval and add semantic history search only
with both embedding settings. No search is executed by the notice. The subsequent required4 switch below
controls automatic indexing independently of these retrieval suggestions. The one-week manual observation plan is recorded
in issue71 comment6535408537; rollout, not merely main CI, starts the window.
Native macOS ARM64/Rust1.99.1 focused tests and full local standard check pass
(1,739/0/32, layout93, Python9, fmt/strict Clippy). New tests use60-second watchdogs
only, never latency assertions. Final rebased source and three-OS CI are separate
gates. No paid provider query, real user data, new telemetry or worker is involved.


## Independent history-index switch (#71 required4)

indexing.auto_history is a strict bool, default true. False blocks new automatic
node/raw authorization and holds already pending automatic jobs/bootstrap inputs.
Existing vectors stay queryable; explicit backfill/rebuild/probe, prepared-failure
retry and standalone RAG remain available. No worker/table/queue is added.
HistorySearch returns an items/auto_history/degraded/scope_status object (not a
bare array), exposing potentially missing newer sources. Keyword is unchanged.
Index status and config check show the flag; one-week observation decides whether
to change its default later, not whether to remove embedding configuration.
Native mock tests and full standard check pass; actual usefulness still needs
the post-rollout week. Active-index-only deletion has no existing CLI; the guide
states inactive-space GC limits rather than recommending unsafe DB deletion.

## #41 D2-only latest-main integration (local, 2026-10-31)

37e0929 integrates reviewed D2 through4ce6913 with main7393ccb. E/F/G source
and migrations15/16 are absent; conversation schema remains14. #71 index policy
and #73 bounded summaries remain intact. Exact-source standard recheck passes
1827/0/32, layout93/Python9/fmt/strict all-target Clippy. The first standard
failed an existing parent-shell PTY diagnostic assertion after durable cleanup;
the same-source focused rerun and full standard rerun pass. No causal fix or
intermittent-failure diagnosis is claimed. Main three-OS CI and current-source
long measurements remain unverified; no push or installation was performed.

## Index-status review follow-up (#71)

IndexStatus defaults its additive policy fields on decode only (auto_history
false, held_auto_history zero); actual owner configuration remains default true.
Status separates automatic pending authorizations/bootstrap/jobs held by the off
policy into held_auto_history, leaving explicit pending and running/failed/done
unchanged. Space selection retains its prior scope. No queue/schema/worker,
indexing admission, history-search output shape or installed binary is changed.
Focused mock and wire tests pass; final standard/rebased and native CI are
separate gates. Existing seven-day observation remains a reviewer rollout task.

### D2-only latest mainb581283 qualification

2e6973d retains latest #71/#73 corrections and reviewed slow-runner wait
watchdogs, with no E/F/G or migrations15/16. The new exact-source macOS standard
exits0:1835/0/32 (lib915/integration910/termination7/crash3), layout93/Python9/
fmt/strict all-target Clippy. Both native parent-shell cleanup variants pass.
This does not explain the earlier intermittent missing-signal diagnostic.
Local main contains D2 only; push and main three-OS CI remain unperformed.

### E-only readonly admission follow-up (qualification pending)

The isolated E increment now collects visible current-view/browser patches and
explicit browser pages through short-lived query-only WAL snapshots on the
existing finite presentation pool. One shared progress permit covers raw reads;
paired facts use an admission-time sequence. Hidden receipt delivery and CLI page
semantics are unchanged. Focused held-writer, cancellation, stale-snapshot and
transient-error tests have been added but not yet executed for this source.
Canonical initial-page title/excerpt scans remain a known cost; no global SQL or
P3/P5 performance success is inferred. Main admission and native/3-OS evidence
remain pending independent review.


### #41 E-only candidate after delegated-reviewer main update

Work is isolated on `issue-41/e-admission`; F/G and schema15/16 are absent.
Main4a6b839 is merged, retaining #71/#73 and the #54 conditional tick. Visible
conversation/browser patch and explicit browser-page reads now use finite
readonly snapshots rather than the persistence queue. The public E admission
ledger is in `issue-41-plan.md`; functional proof and P3/P5 measurement gates are
separate rows.

Native macOS PTY checks pass at80/140 columns in dark/light/NO_COLOR using
synthetic stores and no API requests: external rename, unloaded addition with
stable selected screen anchor, deletion and normal shutdown. These are terminal
captures, not physical Windows UX or a performance measurement. The first harness
incorrectly expected an inserted row above the retained viewport anchor to be
painted immediately; the corrected check requires the new count and stable
anchor before navigating to the new row. A separate cleanup predicate race in
the harness was also corrected; neither failure was hidden as a product fix.

Initial standard check passed1880/0/32. During final harness-level #77 alignment,
one intermediate run failed strict Clippy on duplicate helper registration;
that wiring is fixed. The next complete run exposed an existing first-send
fixture equating a pending-derived title with path admission (914 integration
successes/1 failure). A deterministic readonly pre/post-admission test and an
explicit admission wait are being qualified; no final-candidate success is yet
claimed. Preserve both failed logs. E is not pushed. Long P2/P5 tooling remains a
separate local branch, including a P5 window with List actually visible.


### #41 E + main #75 qualification

Sourcea0d8865 includes main15037c1 and passes the complete native macOS standard
check:1891 passed/0 failed/32 ignored (lib965/13 ignored, integration916/17,
termination7/1, crash3/1), layout93, Python9, fmt and strict all-target Clippy.
The deterministic pending-title/admission regression and the corrected first-send
fixture both pass. The earlier failures remain recorded above; this result does
not erase them. Main #75 ordinary three-OS run41157762817 also succeeds, distinct
from this local E result.

E itself adds no schema change; #75 supplies schema15. Later F parent/view-lookup
migration proposals must be renumbered at admission (currently16/17). Final E
native binary qualification is being repeated after the merge. E remains local;
P3 comparison and full P5 windows are pending. Required copy/paste/code-block and
image discovery additions are tracked under G-C1–G-C6, without G implementation.


### E+#75 native follow-up

The explicit `cargo build --locked --bin shellboy` at sourcea0d8865 and all six
native macOS PTY cases pass after the #75 merge (80/140 × dark/light/NO_COLOR).
The binary SHA-256 is8cd9c247d4deb445c0789eaa7ed499b88d1830a7ff86000e78d300a46a599bbf.
Real CLI rename/add/delete updates the open List without manual reload; adding
an earlier row retains the selected screen anchor, changes the count, and makes
the new row selectable by Up. Every fixture exits0; no paid/default-store or
clipboard action occurs. This supersedes the pre-#75 native scope for these
specific behaviors, not physical Windows UX or full performance acceptance.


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


### E CI comparison reported; main admission remains open

[Full source-qualified values and ordinary CI failures](https://github.com/tya5/shellboy/issues/41#issuecomment-6538392801)
are reported for run41160746679: dispatch-time main912b2e2 versus candidateCBC.
All12Unix before/after pairs have valid600s P2 /60s P5/P5-list windows and source /
harness /binary witnesses. Ordinary macOS succeeds; Linux1890/2/31 and
Windows1769/1/24 fail. The overall run remains red; native job success is only
fixture validity, not acceptance of every performance target.

All24windows have0UI read-task admissions,0UI writer jobs and0readonly opens;
all16P5windows have0draws. P2 has600draws/600s, but macOS80 has maximum2draws per
1s bin in both versions (main6 such bins, E35). Linux P5 attains about50commits/s;
macOS observes16.62–17.77, below the40commit condition, with multiple retained
lines per saved chunk. Do not replace committed batches with line counts or
quietly reinterpret strict redraw/CPU targets. Linux P5 CPU rises0.0720–0.7816pp
in this single comparison; no causal regression or no-worse guarantee is inferred.
AttachmentService::collect_managed is recorded as an unclassified maintenance
caller20times/P2 and2times/P5 in both subjects; all DB work is not zero.

Separate E-only local cut68304cc includes latest mainc950b44 and both CI follow-up
repairs. Its complete native macOS standard passes1891/0/32, Python11/layout93 /
fmt/strict Clippy. It has not been pushed or qualified by new Linux/Windows CI.
Its performance is not relabelled with CBC's measurements. Remote measurement
branch staysCBC; no main push, release, install or default-data change occurred.
P3, Mac40Hz qualification, strict clock-bin interpretation and F/G remain open.
Claude's later main-admission approval is required; #41 is not complete.

## Shared test watchdogs (#77, 2026-10-31)

Non-#41 fixture guards now use tests/support/watchdog.rs: one60-second budget,
label/call-site diagnostics, synchronous barrier/PTY guards and explicit virtual
clock tests. The classifier, product deadlines/graces, schema and dependencies
are unchanged. File groups are committed independently. Short quiet windows use
post-operation channel/connection counts or explicit blocked-future polls;
attachment preparation now waits for existing Changed notifications. Native PTY
capture waits for actual labels/colors, drains output while awaiting saved index
state, and does not infer idle from a short no-output window.

Five native force-kill milestones exercise saved-result retention, uncommitted
rollback, interrupted/not-started repair and idempotent reopen. Unix SIGKILL was
qualified locally; the Windows Job-object path awaits native branch CI.
The standard layout gate now runs the lexical test deadline policy and its
reasoned, fingerprint/count-bounded allowance list.135 existing occurrences in
#41-owned files remain deferred, not fixed;14 deliberate shared-guard, injected
clock or non-gating measurement occurrences are documented separately. #41 was
notified; only minimal cfg(test) lib-module wiring overlaps its current files.
Local targeted tests and Python mutation tests pass; final full/rebased checks,
two complete native branch runs and main CI are independent pending gates.

## E canonical-main integration checkpoint (2026-10-31)

Local E0b7bd73 includes main0d4f63a (#77 shared watchdog policy and #79 managed
paths) through79d8be2. Complete native macOS standard check passes1904/0/32,
Python18/layout93/fmt/strict Clippy. See acceptance for per-target counts and
exact-source limits. E8–E10 ledger rows now distinguish repaired local success
from publishedCBC's failed Linux/Windows jobs and partial P2/P5 qualification.

Latest #41 comment6538457249 is tracked as B-S1–B-S3: one item-kind spacing
policy, nonselectable padding with consistent scroll/focus geometry, and80-column
PTY/P1 proof. It is an optional separate B presentation follow-up after E,
not silently included in E or treated as implemented. F/G remain independent.
Remote measurement branch remainsCBC; subsequent publication/main admission
awaits delegated-reviewer approval. No installed binary or user data changed.

## P3 evidence correction during E follow-up (2026-10-31)

Retained original baseline/candidate SQL proves that the historical B+C P3
fixture used a completed Run, despite its record saying live. Corrected the
qualification text and added an explicit limit; original measurements remain
completed-Run observations. New E P3 must record actual lifecycle states and
List/selected-conversation consumers. This documentation correction does not
change frozen CI candidate7c6f4d6 or infer any pending test success.

## Approved E repaired-source CI launched (2026-10-31)

Reviewer Claude explicitly approved issue-41/e-ci-followup77 at7c6f4d6, ordinary
three-OS checks and formal Linux/macOS P2/P5 at both widths. Pushed only that
branch; main and oldCBC branch remain unchanged. The exact candidate is frozen.
Active corrected workflow:41166258538, baseline0d4f63a6bcf90fa9d8b30d8598f7b8e8ca8e52bd,
candidate7c6f4d6e4ee12f0e6bd906504626d781ba751c13, P5 producers3 both subjects,
P2 producer1. Existing Windows test-performance job stays disabled. Windows
native TUI fixture still explicitly unavailable, not a native performance pass.

Initial41166177038 used a short baseline SHA; checkout interpreted it as branch/
tag and failed before measurement. Preserved that failure and cancelled duplicate
ordinary jobs, then corrected only the input to the same full commit SHA. This is
an invocation correction, not a retry that converts a failed product assertion.
The new run has passed checkout/instrumentation and is building measurement
binaries; ordinary Linux/macOS tests and Windows Clippy are in progress at this
checkpoint. No paired-snapshot or P2/P5 success is claimed yet. Results must
separate producer3 from the original producer1 run41160746679. Main admission
still needs separate later review approval. No release/install/user-data change.

Private P3 measurement preparation uses two additional detached checkouts and
synthetic128-node/50-tool/50-Thread data with asserted live Run/completed Turn.
It will compare direct refresh+explicit List read with E's paired read and count
writer closure time separately from readonly connection lifetime. No P3 result
is inferred from its compilation or from the parallel CI windows.

## E repaired-source branch checks green on3OS (2026-10-31)

Ordinary jobs in41166258538 pass at7c6f4d6: Linux1905/0/31,
macOS1904/0/32, Windows1780/0/24. Artifact source hashes and the actual
16-mutation paired-snapshot success line were verified on all3. CBC's original
Linux/Windows failures stay recorded; the Linux raw-save fixture now also passes.
Formal Unix P2/P5 remain in their acknowledged observation windows. Report values
separately for producer3 versus original producer1; no cross-run CPU attribution.

P3 preparation is moving to normal-release subject binaries so cfg(test) helper
paths do not affect the measured production read pipeline. Preserved and stopped
the initial libtest-only build before any accepted observation; no zero-test
selector or compilation is counted as P3 success. The normal binary uses only
private temporary hooks, asserted synthetic state/population, per-sample saved
title changes and the shared60s deadlock guard. This is a direct read-pipeline
cost fixture, not a UI event-loop or future F/G/all-consumer performance claim.

## E P3 direct-read observations retained (2026-10-31)

New E qualification record documents source-matched normal-release30-sample
read-path observations, including higher after wall time and0 writer/1 readonly
connection. It explicitly leaves P3 open because service startup/caller scope
is not yet matched between legacy CLI and paired refresh. Next P3 iteration
must initialize the same services, classify actual closures and verify saved
lifecycle facts after observations. It must not substitute direct-read timing
for actual Changed-to-paint or future F/G/global coalescing. The first wrong
page-count assumption and stale shared-target build were rejected and retained.
No product/runtime format change or main push was made for the measurements.

## E producer3 formal comparison reported (2026-10-31)

Approved frozen7c6f4d6 workflow41166258538 is entirely green. Ordinary3OS repair
and full12pair/24window witness checks pass. P5 all16 windows meet40commits/s,
including Mac53.98–57.05 (Linux150), with0 display reads/draws. Full table,
originalproducer1 separation and limits are in E qualification and #41 report
6539050643. P2 strict-bin/CPU and P3 matched-services/caller gates remain open;
F/G and optional spacing remain independent. Continue local matched-P3 work
while the delegated reviewer considers results. E main admission is not approved
by this CI result alone; main and installed binaries remain unchanged.

## New mandatory owned-work requirements tracked (2026-10-31)

Latest #41 comments through6539059651 are recorded as D3-M/L/C/N/W rows in the
plan, including superseded box/state-suppression proposals. Final heading is
`◉ 抱えている作業`, all row states remain visible, role colors are shared,
row capacity becomes bounded configuration, and saved wait conditions/deadlines
and notification source navigation require completion. They are not included in
E7c6f4d6 or covered by its default-three-row formal results. Preserve current wait
0=immediate/default30000ms semantics; a comment's infinite-wait suggestion is not
adopted as a contract change. Design/implementation and maximum-capacity/native
proof remain independent pending work; no new Core table is justified.

## User-approved #41 scope correction (6539106715)

#41 now finishes at the existing E/F/G main admissions plus their ledgers/P2–P6
measurements. Added display work is transferred to #83–#87, owned by Shellboy's
work thread; #85–#87 wait until F/G land, #83/#84 may proceed independently.
The plan's G-C/B-S/D3 inventories are marked transferred rather than left as
Codex completion gates. No transferred feature was implemented. Preserve those
other threads' future main changes; keep the frozen E CI candidate unchanged.
E main admission is still separately approval-gated after producer3 review.
Current local work remains E's matched-services/caller-classified P3 measurement.

## E own P3 scope qualified (2026-10-31)

Matched services/caller components and actual real-CLI/Changed/frontend/drawn
view at0b7bd73 now qualify the E selected+List scope. Actual16 large-fixture
mutations each use1 RO snapshot,1 shared-sequence observation/patch and0 List
reload, with p95 observed-event-to-draw496.6643ms. The direct old work comprises
2 UI writer closures plus1–2 index scheduler reads; E has0 UI writer/1 RO.
Read latency is not advertised as lower; exact costs and environment limits are
in E qualification. Full F/G combined-consumer P3 and P2/P4/P6 remain future
original #41 work. #83–#87 additions stay outside this assignment.
Next: reconcile latest main (#82), complete the local combined-source standard
check and await the separate E main approval. No additional push/install/data
change. Archived F extraction points are mapped privately without touching its
combined branch or beginning G publication.


## Unix owner-death shell lifetime (#82, 2026-10-31)

A per-execution native guardian holds a close-on-exec owner lifeline and a status
socket, reserves the execution PGID with its live PID, and waits outside both
model and owner groups. EOF requests group KILL. A short-lived setup child is
reaped before publication; no runtime worker, queue, table or dependency is added.
The owner and guardian each retain two FDs per execution; launch-only descriptors
and native ownership/cleanup bounds are recorded in the Shell design.

Unix restart records interrupted active shells as failed with
previous_instance_interrupted_os_state_unverified, without inventing exit/signal
or confirmed group cleanup. Existing terminal outputs and Windows startup/Job
handling are unchanged. Normal owner Ctrl+Q/SIGTERM routing and TERM/grace/KILL
policy are preserved; raw shell status/reap acknowledgment is native-adapter work.

Native macOS mock/real-process tests pass for two independent shell groups under
owner-PID and owner-group KILL, real owner restart with no replay, natural exit /
late stop, exec failure/script fallback, and normal signal/PTY shutdown. Direct
Bash signal/exit oracles also pass. Full local standard checks have passed; final
rebased checks and Linux/macOS/Windows CI remain separate gates. No installed
binary, real owner/data, release or paid provider is used. Escaped groups and
stop-time guarantees remain outside scope; no stored-PID cleanup is attempted.

## Typed slash commands with pasted arguments (#84)

The composer tracks a transient manually entered leading prefix. A complete
typed command name still dispatches with pasted arguments; pasted names remain
literal and show a keyed warning/retyping hint. Long paste folding and explicit
send remain unchanged. Core, protocol and persisted draft formats are unchanged.
The minimum version omits a confirmation dialog and per-character provenance;
reloaded/recalled source text stays conservative. Local standard checks and
eight native PTY sessions pass; native CI/integration are tracked in #84 and
acceptance, separately from unmeasured P1 latency and physical terminals.

## Latest-main E local preparation (2026-10-31)

Main2327636 (main CI41171514740 green) includes #79/#82/#84 and is merged into
the local E admission candidate. The #84 leading-command provenance/input paths
are retained; no #83–#87 feature is implemented by this work. Conflict resolution
only concatenates existing decision/status/acceptance records; Rust auto-merges.
Combined-source standard check is next. Published measurement7c6f4d6 remains
frozen; main, installed binaries and user data are not changed. The new merge
will have its own test/source record and does not inherit exact-source timing
claims from0b/7c. E publication still requires the promised separate approval.

## F local planning boundary

A dedicated F-only preparation branch based on E10d6df8 now carries the F1–F16
requirement/proof ledger. It is planning only: no F implementation or publication,
no G import, no transferred display work. Parent E remains pending its combined
standard result and separate main approval. Before F admission, update to the
actually admitted main and recheck schema/index numbering. Old combined-source
results are not evidence for this branch. This preserves main admission order
while making the next reviewable unit concrete during independent E checks.

## F session-state primitive local draft

On the F-only branch, copied the existing pure Watch/session state primitive
from archivea410fb3 into ui/watch and registered the ordinary UI module. It
contains no I/O, Core storage or new command. No Watch action/read/UI mode is
exposed yet; this is not a usable-F or admission claim. Focused ui::watch tests pass7/0/0 on native macOS (990 filtered out); this
is the isolated state primitive, not the full standard or a usable Watch screen.
E branch/main/public measurement refs remain unchanged. The primitive must later
absorb relevant archived corrections and the F ledger gates before publication.


## F saved-summary primitive local draft

The F-only preparation branch now shares saved Run/Turn activity decoding and
optional summary identities with future readonly lineage/Watch consumers. Public
ThreadSummary output and the exact-ID query boundary are retained. Native macOS
focused `cargo test --locked --lib control::db::thread_summary::` passes 3/0/0
(994 filtered out), including saved identity assertions and bounded query-plan
coverage; formatting passes. This is not a full standard check or a working
Watch screen. Two dead-code warnings identify helpers/identity fields whose F
consumers are not wired yet; resolve them through actual consumers before the
strict Clippy/admission gate, without suppressing unfinished work. No schema,
new public operation, publication or user-data change is included. E admission
remains separately approval-gated; #83–#87 remain outside #41.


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


## F Watch page-generation/session primitive

Ported the archived pure session generation/pruning/completion-evidence helpers
and bounded descendant labels. A generation change can retain the open-session
read rows while rejecting late old-generation details; a new session clears
that retention without erasing seen identities. Unknown/exact-zero/truncated
counts remain distinct. Native macOS `cargo test --locked --lib watch` passes
30/0/0 (997 filtered):9 session/UI tests,9 detail-reader tests,9 discovery-page
fixture tests and3 shared-helper tests. This includes2 new state tests. The new
retention fixture now observes the visible row before opening it, matching the
actual retention contract; the initial missing-observation failure is retained.
Watch frontend/overlay wiring and native UI proof remain pending.


## F bounded slow-lineage diagnostics

The existing bounded diagnostics writer accepts a single numeric/boolean
LineageQuerySlow aggregate only at >=50ms, with at most2 roots/514 discovered
witnesses and saturating elapsed microseconds. Fast reads log nothing, and
ordinary events omit the optional payload. No content, per-descendant event,
new queue or worker is added. Native macOS `cargo test --locked --lib diagnostics::`
passes6/0/0 (1021 filtered), including existing history transition-only logging,
shutdown, usage and repair diagnostics. The new async test uses the common60s
watchdog. No actual slow workload or P4 timing gate is claimed by this test.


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


## F private exact-target action boundary

The F candidate adds private ExpectedRun/RunAction guards around the existing
canonical stop/retry transaction and operation receipt. The displayed latest
Thread/Run/Turn/generation is compared atomically before dispatch; replay retains
original effects semantics. Output ownership is checked on a readonly display
snapshot. An existing live-marker accessor admits at most128 Watch executions
without a database query, new worker or queue. No public CLI/wire or saved table
is added. Core owns this narrow guard because a frontend precheck cannot close
the read/write race.

On the combined prepared runtime source, all5 mutation-guard tests pass as part
of the standard check: exact stop/retry, no repeated replay effects, replacement/
generation/deleted/invalid witness rejection, absent-Turn and rollback cases.
The new tests use the canonical60s watchdog. This evidence describes the combined
F runtime tree, not every intermediate extraction commit in isolation.


## F runtime UI/broker connected locally

The prepared F runtime connects List/Watch mode, scoped discovery, actual painted
row/parent witnesses, visible clocks, session unread state, exact confirmations
and wheel routing. Current conversation, browser and descendant tickets share
the existing single progress lane/readonly snapshot and500ms admission; E's
same-deadline priority is retained. Changed/overflow events drive bounded scope
proof or resync; output hints compare only visible in-memory execution markers.
UI detail/count adoption is fenced by visibility, generation and read sequence.
No G forms, inspector models or transferred #83–#87 features are included.

Standard checks on the combined prepared source pass1981 Rust tests/0 failures/
35ignored, Python18, layout93, watchdog policy, formatter and strict Clippy on
native macOS/Rust1.99.1. This includes an actual blocked-writer test pairing the
selected view/browser with an unowned descendant count in one read sequence,
all10 Watch widget/integration tests and the5 private mutation tests. Exact
source/proof and remaining native/performance/guide gates are recorded next;
local success is not F main admission or native Windows/physical-terminal proof.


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


## F actual scoped Watch/CLI proof

An actual separate CLI/local IPC/Control/Frontend/Ratatui fixture now covers
unowned descendant admission, parent-title dependency, recovery and terminal
counts without candidate-page reload or parent-conversation reload. Metadata,
painted details and counts share one sequence. A real confirmed retry packet is
delayed across a separate CLI retry/recovery: the old generation is rejected
and exactly2 model attempts exist, with no third HTTP request. Action failures
now retain the action title and explicit unapplied status. Native macOS focused
case passes1/0/0 (939 filtered), using only loopback mock HTTP and temporary data;
observed event-to-paint477/496/494ms are observations, not performance pass guards.
Canonical60s watchdogs/readiness replace imported15s limits. This source has not
yet received a new full standard check or native three-OS/physical-terminal proof.


## F help/guide/completion preparation

Added explicit Watch/subscope completion candidates and help, keeping an exact
`/threads` completion first. Candidate prefix matching handles registered command
phrases without a hard-coded whitespace exception; other filter arguments stay
literal and #84's typed-command provenance remains in force. Help reports Alt+D
collision with configured send/newline keys. English TUI/User/Agent and Japanese
User Guide explain actions, unread/limits and CLI versus human-view scope.
Focused composer suite passes13/0/0 (1045 filtered) on native macOS, including
existing paste provenance and real Tab/help/dispatch contracts. The imported
help token check now validates consecutive command words, retaining exact-token
boundaries for names containing spaces. Full standard after embedded-guide
changes is pending. F work is saved separately while approved E admission takes
priority; no F main admission or installed/default-data change.

## E latest-main local checks complete

Merge10d6df8 includes main2327636 (#79/#82/#84). Standard native macOS passes
1915/0/33, Python18/layout93/watchdog/fmt/strict Clippy. The unchanged upstream
#84 actual-PTY checker passes8 configurations/80 captures using8 local mock
requests. Main-relative diff secret scan is clean. Combined-source qualification
and exact timing/OS limits are in acceptance; do not reuse old SHA timing claims.
E is locally reviewable and publication still waits for separate approval.
F has a separate local planning-only branch0d375f0 with F1–F16 requirement/proof
rows; no F/G code or transferred #83–#87 work is bundled into E. No additional
push, release, install or user-data change has occurred.

### #83 conversation rows: local qualification complete, review pending

Single EAW=N mark/label/color and spacing table; live/saved background shell
facts and saved-start clocks; factual notifications and Enter source navigation.
No Core/protocol/storage or #86 region rendering change. Standard check passes
1,887 Rust tests / 0 failures / 33 ignored; actual final native PTY passes
8 sessions / 56 completed screens across 80/140, dark/light/NO_COLOR/vt100.
Incremental P1 against main e933054: worst p95 5.135ms, largest delta1.747ms;
all three interleaved pairs meet 8ms/+2ms. Details and failures are in acceptance.
Branch three-OS CI/review/main admission are not claimed by local validation.
Missing names and off-window source lookup are explicitly deferred to #88.

## Thread observation and #82 review follow-up (#74, 2026-10-31)

The separate #82 follow-up binds startup shell snapshot facts instead of SQL
source replacement. Inclusive close_from(2) clarifies that guardian stderr is
already closed; regression tests cover EOF before guardian release and normal
release/reap/output-drain completion. Unix snapshot failed/unverified JSON and
non-Unix stopped/no-OS-claim behavior are asserted directly.

Thread wait adds64-target/64-change bounds, explicit settled-state filters and an
instance-independent scoped cursor. Indexed Run/recovery streams retain finish/
restart and recovery/resume transitions between calls. Root recovery retains the
same existing fact without delivery. ThreadList/Get keep excerpt and separate
own-final-answer from received-input/sender facts. Schema16 adds only four lookup
indexes. #80/#83 main work is preserved; no rendering or composer logic changes.

Focused SQL-plan, gap/restart, cycle, schema-upgrade, CLI and loopback observations
pass during implementation; final combined standard/native gates are reported
by exact SHA in issue74, separately from these focused results. The first version
omits a subscription/UI watcher, idle-without-Run state and fork-only ancestor
answer expansion. Excerpts bound returned text/fragments, not all JSON parsing.
No paid provider, installed binary, owner restart or user data is used/changed.


## Approved E admission refresh

Reviewer/user approval6540583854 permits E admission only after latest-main
standard checks and exact-candidate three-OS CI. The fetched main is a0f7022
(descends from requested8e5d5f9), including #74's schema16/indexed observations
and the #83/#84/#89 changes. Merge preserves the new canonical last-answer/input
projections alongside E's shared summary/readonly bounded display contract.
The row vocabulary and composer are unchanged from this main. Combined-source
validation is pending; no CI result or performance value is inherited by this
new merge. F remains separately saved at b41135c, not included in E.


## F preparation against E admission candidate

Local F merges E candidate d0a92bf, including main a0f7022 and #83/#84/#89.
The main row vocabulary is retained; F adds only its scoped completion hints
to the current composer. Main schema16 Thread observation indexes are retained;
the unpublished F parent index is now migration17. Whole-target cargo check
passes on native macOS; combined standard checks and native CI are pending.
E exact-candidate CI41181650657 is running; neither E nor F is admitted by
this preparation record. F publication follows E admission; F main still needs
review, and G remains separate. No installed binary or user data is changed.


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


## F cancellation qualification follow-up

Published F67cc688 ordinary CI41182628647 is green: Linux2017/0/34,
macOS2016/0/35, Windows1885/0/26; exact artifact source SHA and actual scoped
Watch/paired-snapshot test successes were checked. Native macOS Watch PTY
passes8 conditions/56 captures on that code. F remains outside main pending
completion of the retained qualification rows and reviewer approval.

F4 review of shared-slot cancellation found an empty/fully closed plan could
stay queued and later open SQLite before discarding results. The new regression
fails on the published source (no speed timeout): an empty visible plan waits
for a zero-capacity read semaphore. The follow-up retires that waiter only when
all consumers close, and checks ownership again at the worker's pre-open
boundary. Core and lifecycle mutations are unchanged; no new task/queue/worker.
Focused Frontend tests with the fix pass249/0/3, including both new cancellation
checks. An additional partial-consumer SQL fixture preserves the visible child
count after Watch closes. Combined standard/CI qualification of this final
source remains pending; the earlier published CI is not relabelled.


## F follow-up qualification and parallel handoff

F950c9ed passes the isolated-target native macOS standard:2019/0/35,
Python18 and all format/Clippy/layout/watchdog checks. All3 new cancellation
tests are present in the compiled inventory and pass. The stale shared-target
attempt is excluded. Exact-source ordinary3OS CI41187246963 is running.
Main remains unchanged; F main admission still needs reviewer approval.

Formal Linux/macOS P2/P5 CI41186128587 measures baseline d0a92bf and
F67cc688, including candidate-only Watch; the local2s smoke is fixture proof
only. Native P3 combined-consumer characterization is in progress.

The specified2,000-row Watch allocation profile and its limits are recorded in
[F qualification](../validation/conversation-redesign-f.md).
It does not confuse the64KiB source budget with total UI memory or claim RSS.
Parallel Shellboy #85–#87/#90 and issue5 coordination follows
[the current plan](issue-41-plan.md#parallel-admission-coordination-6541457457).
G uses #87 if already admitted; the later side resolves the named overlaps.


## Latest-main F admission preparation

F integrates main9b4ae34, retaining #76 usage/cooldown behavior and #92
exact-SHA CI reuse. Source950c9ed ordinary3OS CI41187246963 is green; the
combined source is not yet qualified. F's next migration remains17 (main16).
F retains #83's row vocabulary, #84 paste/composer and #71/#54 conditions.
Native P3 across List/global Watch/scoped Watch and Program Status on/off is
now characterized at67cc688 in the F record; native long CI41186128587 is
still executing. No F/G main admission or installed-binary change is implied.


## F Watch field priority and visible formatting follow-up

The narrow Watch regression reproduced missing state/work-age text with long
source titles or commands. Presentation now reserves those factual fields
before flexible text. A separate 2,000-row algorithmic regression reproduced
formatting all rows for an eight-row viewport. The follow-up keeps fixed-height
Ratatui placeholders offscreen and formats neighborhoods around the previous
viewport and current selection, preserving Home/End scrolling. Focused and
combined qualification of this follow-up are in progress; previous successful
CI and performance observations retain their original source SHAs.

Integrated F source ecfa56b (including main9b4ae34) separately passes the native
macOS standard:2,024 Rust tests,0 failed,35 ignored; the compiled inventory
contains all3 cancellation regressions. The #92 CI-reuse Node suite passes12.
This result precedes the Watch field/viewport follow-up and does not qualify
that newer source. Published F950c9ed exact-source3OS CI41187246963 is green.

The combined Watch module passes12 focused tests, including both regressions
at80/140 columns and Home/End/Page navigation. The first compile emitted an
unused doc-comment warning; the comment now annotates its intended helper.
The standard check for the final source remains pending.
## Reusable developer record checker (#94.1)

The standard-library record-delta tool emits one JSON line for baseline/current
record lengths and additions/deletions. It fails closed on removed lines or
unreadable inputs, without fetching or editing records. Usage is in setup;
Python fixture validation and the scripts-only scope are in acceptance.

## Shared disposable PTY helper (#94.2)

Reusable standard-library transport/VT cells replace the #84 inline Terminal
and pyte dependency. The CLI owns temporary paths and fixes OSC52, with bounded
key actions and loopback-only configuration. Native captures and replay are used
immediately on #84/#91 fixtures; limits and failed observations are in acceptance.
This is developer tooling only; product Rust, schema and workflows are unchanged.


## F latest-main owner-session reconciliation

F3242027 merges main2b3cd91, including issue5 stage1's common owner_session
module and #94 developer helpers. The moved startup module differs from main
only by F's parent-index drop in its older-schema fixture. Main's bootstrap,
worker ownership and cleanup remain unchanged. F's migration is still17 after
checking main16. The design now removes the superseded wait-for-F/G scheduling
sentence as well as retaining the coordination plan. Final standard/native CI
and reviewer admission remain pending; no F/G main admission occurred.


## F candidate4b61c0f published for final source CI

F-only branch issue-41/f-standalone-prep now publishes4b61c0f. Latest-main
native standard:2,026/0/35, Python39; Node12/0 and secret scan succeed. Native
Watch passes8 conditions/56 stages; native P3 all6 modes/status cases pass96
measured actual CLI changes with one shared read per edit (plus existing
Program Status when on). Failed relative-path fixture attempts remain distinct.
See the F qualification record for source/binary witnesses and measurements.
Exact-source3OS CI41193738579 and fresh long P2/P5 comparison41193740385 are
running. F main is not authorized yet; G and transferred UI issues remain out
of this candidate. Adopt #95's reviewed guard when its integration reaches main.


## F source4b61c0f Linux/macOS artifact audit

Ordinary CI41193738579 Linux/macOS succeeds. Downloaded exact-source logs
verify2,027/0/34 and2,026/0/35 respectively, including all7 targeted regressions.
Windows tests and long P2/P5 CI41193740385 remain live. Current F ledger now
reflects the published source and native evidence rather than its old prototype
checkpoint. Native P4 query/observer blobs match the measured source; its native
checkbox is now checked with explicit scope. No F/G main admission occurred.


## F source4b61c0f ordinary3OS gate complete

CI41193738579 now succeeds on all3 OSes. Artifacts verify exact-source
Linux2,027/0/34, macOS2,026/0/35 and Windows1,895/0/26, including all7 targeted
regression lines per OS. Long P2/P5 remains live; no F main approval/admission.
Ignored private G preflight records current CLI/catalogue/migration differences
and backs up both existing archive layers without changing the root index/tree.
G extraction/admission remains ordered after F.
## Folded-history manual navigation (#93)

Latest-main 5fc5cc0 synthetic regressions reproduce hidden-output hydration,
edge-focus nonprogress and zero-distance follow resumption. The repair keeps
manual navigation separate from presentation hydration, preserves its direction
at a zero-height scroll range without changing existing projection budgets. Typed closed results remain known
summary rows; expanded/prose sources retain source-window reads and anchors.

Production changes are localized to ui/view.rs and ui/history_interaction.rs. ui.rs has one changed filter in
prepare_visible_render_width (line1728 on this base), skipping closed-result
hydration. F overlap was acknowledged by the user; worker4 receives the final
line mapping with a review-required branch. No Core/protocol/schema change,
installed binary, user data or clipboard operation is involved. Final local
standard/native gates remain separate; CI and main integration belong to worker4.
The corrected real PTY regression passes: older command witness before and after
saved model completion/separate CLI refresh, follow stays false, normal exit0.
A final unchanged-production5fc5cc0 comparison with that same fixture fails,
confirming the latest-main reproduction rather than assuming the user hypothesis.
Full latest-main local validation passes1,960/0/33, layout94, Python18, fmt/Clippy
and watchdog policy. Native wheel/paused-update/shutdown passes; worker4 owns
review-required integration/CI. The src/ui.rs change is only line1728 in
prepare_visible_render_width (function1697-1795), no rendering logic rewrite.


## F follows main folded-history fix0a7e521

F incorporates main0a7e521 (#93) while preserving its separately published
4b61c0f source/performance witnesses. The only conflict was appended design
text; both F read-admission/row-design and #93 navigation contracts are kept.
The one ui.rs hydration filter and history_interaction/view changes follow
main unchanged. No new Core/protocol/migration or G work is included. New
combined-source standard/CI remain required; earlier3OS success is not relabelled.


## F mode-memory audit correction

The source27e7733 including main #93 passes native standard2,033/0/35,
Python39, strict Clippy/fmt/layout/watchdog; secret scan4b61c0f..27e7733 scans5
commits/no leaks. This success predates the following correction.

The retained session-mode requirement was missed: Ctrl+T always called the
explicit-List slash route. Actual native PTY at frozen4b61c0f reopens List after
Watch, contradicting expected Watch; captured cells/raw output and exit0 remain.
Two earlier private harness imports/config preflights failed before product
startup and are not that product reproduction. The UI key path now reuses the
existing mode enum and global Watch/List routes. Explicit /threads stays List;
new UI starts List; old descendant root/filter is cleared. No new saved/Core
state or worker/queue. The focused actual-key/slash/Tab regression passes1/0.
Help and English/Japanese user guides match the corrected contract. Final
combined-source standard/native/CI still need qualification before publication.
## Exact batch text replacement (#94.3)

The standard-library stdin-JSON source editor validates all file/rule matches
before staging any changes. Nonunique/missing matches never partially edit a
batch. Same-file rules are sequential; explicit roots, UTF-8/newline preservation,
atomic renames, guarded rollback and reported recovery originals bound failures.
The helper is already used to edit its own implementation/tests. Developer
scripts only; Core/storage/protocol/clipboard and installed binaries are untouched.

#94.3's JSON-only submission is superseded by the user's literal-block revision.
Use --blocks/--marker for normal whole-line changes and JSON for substrings;
both feed the same all-or-nothing match preflight. Quoted-heredoc and delimiter
failure checks are included. The superseded b2c5b186 must not be integrated.
## Input band structure and external mark review (#91)

Input rows separate the source mark, canonical body, and optional muted metadata.
Sender labels use existing bounded receipt facts and display identity; wrapping
and source/copy operations do not absorb decoration. Every span receives only
the band background override. The external mark remains provisional (⤷ / ⇥ / ⤳).
Native validation and the clipboard-fixture incident are recorded in acceptance.
Main integration is blocked pending user choice; CI/integration belongs to worker4.

### Final #91 branch qualification (2026-10-31)

On the #76/E/#74 main baseline, the final standard check passes 1,956 Rust tests
and 20 Python tests. Three external-mark candidates pass 18 native PTY sessions;
A is restored and independently recaptured. Source/binary evidence and earlier
failed attempts are in acceptance. User mark selection still blocks main;
worker4 owns CI/integration and the user owns issue closure.

## #91 selected external-input mark

The user selected B (⇥) on 2026-10-31. The common External/外から row and the PTY
driver default now use B; an explicit regression assertion binds mark/label/CJK
width. The prior A branch remains historical, not the integration candidate.
The selected branch is being requalified and sent to worker4 as visually approved.


## F source3c6d9f3 corrected-mode qualification

Latest-main source3c6d9f3 (mainafe4c08, #91/#93) passes native standard2,037/0/35,
Python41, strict Clippy/fmt/layout/watchdog. All8 targeted regression lines
are present. Node12/0, secret scan12 commits/no leaks and record-delta pass.
Native frozen debug binary passes8 Ctrl+T mode-reopen PTY conditions, all exit0;
source/binary witnesses and prior negative/config preflights remain in the F
qualification record. Corrected F publication/exact3OS follows this result.
Long4b61c0f measurement41193740385 is still live and not relabelled. No main
admission, G implementation, installed-binary or user-store change occurred.


## F ready for count-policy review6543044236

Adopt the user/reviewer count-only acceptance policy. All32 full run41193740385
windows are audited: silent work has0 display DB jobs/reads and bounded total
600/601-or-lower draws within actual elapsed-second opportunities; all20 P5
windows53.993–150 commits/s have0 draws/display reads. Existing non-UI/Core
maintenance remains separately counted. Timing/CPU and P3/P4 values are records,
not pass/fail thresholds. No variance/strict-bin rerun is needed.

F feature sourcef286c5b3OS CI41196986922 is fully green, actual artifact source/
zero failures/all8 required successes verified: Linux2,038/0/34, macOS2,037/0/35,
Windows1,905/0/26. Preserve but exclude local strict-clock5847799; do not dispatch
optional profile81c6f37. Current cleanup changes only policy docs and the ignored
P4 observation test (retain SQL/cardinality assertions, remove timing assertion).
F review can proceed on this concrete feature/count packet. Main admission still
needs reviewer approval and then-current main reconciliation; G remains later.
## #96: foreground publication and closing send projections

Two source-order counterexamples are fenced: a running foreground process was
observable before its release receiver, and post-commit display reads could
retain send slots after Quit while remaining accepted inputs needed to save.
The original assertions/timeouts remain; native fixed-order red/green tests and
existing end-to-end recovery/closing tests pass locally. #91 band rendering is
not the originating path. Core review and exact-source native CI are tracked in
#96; original CI did not record all registration/pool-admission events.


## F admission preparation while review6543263300 is pending

Feature/count review requested on publishedf538430. The next local admission
candidate integrates mainf1e2a16, preserving #96 foreground-release publication
and cancelled post-commit projection fences and #94.3 literal-block helper.
Merge has no conflicts; main's driver/update-delivery and #91 presentation
files match exactly. F's schema remains17 over main16. Standard and exact-source
ordinary3OS gates follow this source before any main push. No new performance
measurement/strict-bin analysis is scheduled. The strict-clock prototype and
optional measurement profile remain outside this candidate; G remains later.


## F review qualification update

Published F review source f538430 passed all three native CI platforms in
41200362560 (Linux2038/0/34, macOS2037/0/35, Windows1905/0/26), with exact
source/artifact/targeted success verification. Local preparation dcfe4ba,
including mainf1e2a16, passed standard2039/0/35 and Python66. See the
[F source-qualified record](../validation/conversation-redesign-f.md#f-review-source-ci-and-latest-main-local-qualification).
F main approval is still pending; dcfe4ba has no remote exact-source gate yet.
No further performance repeat is needed under6543044236. Retain #95's reviewed
admission fix when integrated; G starts after F main. No main/install/data change.
## Tool-row correction (#98)

The user requested restoration of B's normal-row ID policy and truthful foreground
classification. Compact tool rows no longer prefix execution-ID fragments; exact
identity/source/detail references are retained. Background is derived only from
positive background/release facts. The user also requested #91-style separate
left body/right metadata, with noncritical metadata yielding to body and attention
facts retained. Runtime elapsed painting preserves the separated body and metadata.
Validation is pending the serialized Rust slot and native three-state PTY check;
this entry is not a claim of completed acceptance or #97's selected inspection UI.

#98 final qualification supersedes the pending-validation note: standard check
passes on main f1e2a16 with serialized single-job Cargo, and eight native PTY
conditions cover actual foreground/background/completed shells plus focused
opened/closed rows. The final focus fallback is bold, not a new left marker;
headings keep their columns. Opened notices use the shared muted indentation.
#99's preview lifetime/closed-error issue remains separate and requires review.
#95's third pinned-tool observation is a fixture navigation-intent ordering error:
pause before dispatching a non-tail window, not after waiting for its reply.
Two-order pure-state coverage and the original retained-body assertions remain;
no UI retention change or longer guard is used for that case.

## #95 ordinary Windows return: periodic selected-read echo

The failed ordinary run is not overridden by three green split runs on the same
old candidate. A fixed-order test exposes periodic ticks requeuing the selected
Thread while its Changed read is already in flight. The derived tick request now
consults the existing refreshing set; real Changed/epoch handling stays intact.
The strict original 16-edit paired observation test remains byte-identical and
passes three native macOS runs. Exact final checks and new native qualification
are tracked in #95; no claim that the old Windows schedule was fully traced.


## F approved: integrated source qualified locally; #100 retained separately

Approval6543719886 permits F main after exact integrated-source3OS CI. Source
2b9514e includes main9fd7b1c display changes and #95 tick/pending-read guards;
standard2047/0/35, Python66 passes. The same test-only #100 screen reproduction
fails cycle0 in F (membership intact, row hidden until reopen), not watchdog;
worker1 owns its correction after F admission per the approval. Do not confuse
the passing membership regression with a visual fix. The
[F qualification](../validation/conversation-redesign-f.md#approved-f-on-main9fd7b1c-with-95-and-100-qualification)
records both outcomes. Exact-source3OS and main push follow; no release/install.
After F, start G on then-current main without waiting for #87 (6543753689);
later side reconciles overlap, and G P6 time is observation only.


## F shipped; G standalone admission started

F main isfff20766ee0792770df3d9bf542ab0305fd1f6c2 after reviewer6543719886
and exact-source3OS CI41204955956: Linux2048/0/34, macOS2047/0/35,
Windows1914/0/26. Artifact source/failures/targeted successes checked; remote main
verified. #100 remains reproducible in F, assigned to worker1 after admission;
no screen-fix claim is made. G work starts on this main in its own branch.
The [G1–G12 admission ledger](issue-41-plan.md#g-standalone-admission-ledger-on-f-mainfff2076)
tracks scope/extraction/current evidence.6543753689 cancels waiting for #87;
later integration reconciles overlaps. P6 times are observations only. Archive
staged/unstaged work is preserved, not bulk-merged. G remains unqualified.


## G1 catalogue foundation, before runtime form wiring

Extracted the ordinary typed catalogue and current-clap parity tests from the
preserved archive. Current61 operations/62 executable spellings include both
compact and compact list, shell list, status memory, usage periods and wait after.
Native targeted catalogue tests:8 passed/0 failed, with no ignored tests or
compiler warnings in the final run. The initial6-test run passed with two unused
marker warnings; explicit effect-marker vocabulary coverage removes those gaps.
Only the test build registers the metadata at this boundary; G2 will connect the
runtime forms. No successful unsupported operation or delivered-G claim is made.
No full-standard/native-form/CI qualification is claimed for this foundation.
#100 overlap notice6544035614 records later popup/overlay/frontend seams; retain
its subsequent F-based fix. G remains independent and unqualified.


## G typed forms/client checkpoint333fd9d

G now connects61 operations (45 owner forms/16 standalone builders) to actual
clients, typed effects/verbs, nonselectable action headings and field help.
Owned RAG input, popup foundation and forms are separate commits. Native combined
library check1124/0/15 passes, including35 forms and scoped client notification/
RAG provenance tests; see [acceptance](../validation/acceptance.md#g-forms-and-standalone-client-local-checkpoint333fd9d).
Fullstandard/native forms/3OS are not yet G-qualified. Next: centralize the old
frontend result-title match, complete popup wheel/cache ownership, then saved
reactive inspectors and the remaining G1–G12 gates. #100's independent fix must
be retained. No G push/main/release/install/user-data change.


## G1–G4 local standard checkpointf9c2d73

Typed catalogue/forms/results now share the operation identity; top-popup wheel
ownership, confirmation replacement and bounded lazy wrapped readers are wired.
Native standard2089/0/35 and Python66/strict Clippy pass. Earlier title-expectation
failures and their corrected identity/body-preserving integration results are
recorded in [acceptance](../validation/acceptance.md#g1g4-local-standard-atf9c2d73-not-g-admission).
This is not G admission or native-terminal/P6 success. Next finish remaining
layout-cache/native observations and G5's full saved-fact coverage/shared readonly
reads, with private domain-helper rationale and query/index evidence before code
adoption. The archive12-target enum is incomplete evidence for status/history/
readback inventory; no blanket F8 snapshot exception is accepted. Retain #100's
independent fix. G remains local/unqualified for main; no install/data changes.
## Remaining approved #95 work on admitted F

F already contains periodic-poll and pending-selected admission guards. Retain
that frontend unchanged; do not replay the E browser state over F. A separate
candidate adds only the still-missing approved HTTP header classification/tests
and backward-navigation fixture/regression. #100 remains a separate review.
Source-retention proof, fresh local checks and exact SHA are reported in #95.
## Terminal-owned URL and file opening (#103)

The TUI guide and both User Guides explain terminal link gestures, default
WezTerm file URLs and optional bare-path rules. The Agent Guide asks for absolute
file URLs only when asking a user to open a file/folder. No path detector,
existence check, launcher or product setting is added; source/bundle validation
limits and the user's terminal observation are separated in acceptance.
## #100 fitting viewport correction on admitted F

The preserved E process reproduction still fails on F fff2076 while F's
2b9514e membership test passes. List retains row data but can hide a promoted
row above an unnecessary offset. List and Watch now reconcile the actual offset
when all rows fit; Watch does so before bounded formatting/detail scope.
Membership, F admission guards and overflow anchors are unchanged. Fresh local
checks and the exact reviewed candidate are reported in issue #100.

## G5 first readonly saved-metadata extraction

G has merged main d29e0fc, including #100's List/Watch fit-offset correction.
Explicit shell get, message get and explicit-Run Revisit get now collect bounded
saved facts through the existing readonly snapshot/presentation pool. Canonical
Revisit decoding and encoding validation are shared, with no new Core command,
worker, receipt, table or migration. Eight targeted tests pass, including the
actual management route while the writer is intentionally blocked; the combined
native library has1143 passed/0 failed/15 ignored and strict library Clippy passes.
See the source-qualified acceptance record. This is an initial explicit read,
not completed G5/G6 live subscriptions/shared admission. Next extract bounded
Run/Turn facts and wire exact target notifications/shared admission, preserving
F/#95 and #100. G remains local; no main push, release, install or user data change.

## G5 bounded Run/Turn initial reads

Explicit Run/Turn detail reads now use readonly snapshots and retain canonical
saved usage totals in the same transaction. Reason/lifetime decoding and usage
scope-unavailable semantics are shared with existing domain helpers. Scalar/JSON
copy and owned-ID lists are finite; foreign targets and deleted-scope markers
remain exact. Current native standard2109/0/35, Python66 and strict all-target
Clippy pass; observed fixture failures/corrections are retained in acceptance.
This qualifies the extraction, not G's live subscriptions/shared admission. The
latest-Turn equal-time ordering needs G9's existing-index extension/qualification;
no schema change is included here. Next connect the saved-target observer and
joint read plan, then complete remaining saved-domain coverage and native/P6
counts. Root archive is preserved; G remains local with no installed/user-data
change. Latest fetched main remains d29e0fc, already merged with #100 retained.

## G8 exact operation saved facts

Operation result reads now use the readonly snapshot/presentation pool. Saved
acceptance and current message/compact downstream are distinct; the receipt
primary key and unique pending-message operation key determine identity. The
canonical receipt envelope/expiry decoder is shared. Targeted21/0, receipt10/0/1,
operation integration11/0/1 and strict library Clippy pass; full standard on this
new unit remains unqualified. Next complete bounded attachment/reference facts,
then connect the saved-target observer/joint read plan without bypassing G's full
mutable-result inventory. G remains local, not admitted, and does not alter
installed binaries or user data.

## G8 saved attachment and source-reference checkpoint

Bounded attachment-list facts and exact (Thread,attachment) reads are now wired
to management/reference dispatch. Exact reads work outside the list cohort and
never use the viewer as target fallback. Source references reach canonical saved
history text; current native file availability remains explicit CLI observation.
The common result collector reserves scope/count/read-limit/time facts before
large arrays under unchanged field/byte limits. Shared managed-file precedence
preserves CLI semantics. Native standard2124/0/35, Python66 and strict all-target
Clippy pass, including actual frontend operation→foreign attachment→source.
See acceptance for retained red tests and their corrections. Next connect these
readers to the saved-target observer/joint read plan and complete remaining
index/storage/deletion/status/history/readback freshness and G9/G10/G11/G12 gates.
G remains local, not admitted; no release/install/user-data change.

## G7 storage observation extraction

Storage's initial UI read now collects finite saved category/retention/pin facts
through readonly WAL snapshots and prepares them off the DB lane. One explicit
physical sample uses the existing GC file pool and its configured deadline;
read time and per-field completeness remain separate. No worker/queue/table/
protocol/index is added. Core placement and numeric caps are adopted in the
conversation design. Native GC tests8/0, blocked-writer route1/0 and strict library
Clippy pass; full standard/integration/live observers remain unqualified for this
new source. Latest fetched main66d2746 includes #5 Windows termination changes;
merge it after this independent local checkpoint and preserve F/#95/#100 guards.
Next continue the saved-target observer/joint read plan and remaining domain
coverage. G remains local; no release/install/user-data change.
### #5 stage 2 resumed on F

The startup-only candidate is rebased onto admitted F. Ready/error JSON and
explicit data-dir use the common bootstrap; the stage 3 shutdown draft remains
separate. Owner reload/work transfer, UI reconnect and late attach are excluded
per the latest issue #5 scope. Final qualification and submission live in #5.
## Preview lifetime and closed disclosure (#99, in progress)

Implementation removes the 1-second preview deadline and pairs each UI request
with an ItemState-owned cancellation token. Thread/generation/revision fences,
read-slot and byte limits remain. Renderer occurrences use the canonical best
outcome for one disclosure key; exact empty result members no longer become
independent placeholders. Synthetic counterexample, virtual-clock cancellation,
and actual DB-worker-gate tests are prepared. A marked disposable real-TUI
example gates its DB worker for open/close/reopen verification without a paid
provider or clipboard access. This is uncompiled until the serialized Rust slot
is released and is not yet a validated submission. Review remains required.

#99 qualification supersedes the earlier in-progress note: the latest-main
focused DB/virtual-clock/no-raw tests, standard check and rebuilt marked fixture
pass. Eight native conditions confirm open/close/reopen with the actual DB worker
held, then three unrelated Changed events without new UI preview requests or a
moving observation notice. The implementation remains review-required; source
and verification details are recorded in the issue comment, not as design history.
## Conflict forecast helper (#104)

Small Python helper uses Git2.40+ --attr-source for committed union attributes.
Four synthetic cases and full standard check pass; coordinator review/CI are pending.

## #5 stage 3: explicit owner shutdown

The candidate adds instance-bound shutdown acceptance and session-owned cleanup,
Unix signal reception separated from TUI force/deadline policy, and final JSON.
It retains existing receipt, snapshot, repair and process-ownership boundaries.
Review, counted-fault evidence and native qualification are tracked in issue #5;
parent background/nested Job coverage remains stage 4, not an inferred result.

### #5 stage 3 cfg portability correction

TUI termination maps the shared Unix signal type only on Unix; Windows keeps its
existing Source directly. No TUI policy, protocol or shutdown ordering changes.
The pure-stage3 resubmission excludes stage4 and unlanded UI work; checks in #5.

## G synchronized with main66d2746 atb9c29f2

Main's #5 shutdown/Unix cfg and #99 preview lifetime changes are merged. Preserve
them when continuing G; do not replay the archive frontend over current files.
Typed catalogue captions classify the new headless-only OwnerShutdown explicitly;
serve/shutdown are separately inventoried lifecycle commands, not fake TUI forms.
Native library1186/0/15, the selected storage/history-detail integration1/0 and
strict all-target Clippy pass. This is not a new full-standard/3OS claim. G5/G6
notifications/visibility/late/cancel/shared admission, remaining G7 domain reads,
and G9–G12 gates are open. No G push/main admission/release/install/user-data change.

## G7 saved deletion review checkpoint

Generic F8 deletion previews now read bounded saved facts on readonly snapshots;
the dedicated exact confirmation/execution remains unchanged. Domain ownership,
limits, unknown negative evidence, positive blockers and512-byte scalar rejection
are explicit. Common review metadata stays visible beside dense lists without
raising output caps. Native standard2160/0/35 and Python70/strict all-target
Clippy pass on main66d2746 plus current G. See acceptance for exact harnesses and
scope. No live-observer/P3/P6/native-screen/three-OS completion follows from this.
Next finish remaining index/context saved reads and connect the existing bounded
observer/shared admission, with status/history/readback inventory still mandatory.
G remains local; no main admission/push/release/install/user-data change.

## G7 saved index observation checkpoint

The initial F8 IndexStatus route now uses one readonly WAL snapshot for bounded
saved metadata and source coverage, followed by existing presentation work.
Canonical CLI classification/body extraction is shared; management spaces,
coverage and definitions remain available. Window counts are explicitly local
to the current finite membership window, with null unknowns and separate lower
bounds. No provider probe, source authorization, raw-output decode or receipt.
Targeted index13/0, blocked-writer route1/0 and strict library Clippy pass on
native macOS. The existing edit-adapter frontend integration passes1/0, retaining index
spaces/coverage/definitions and absence of a receipt link. Canonical index tests pass42/0/1; the complete standard check was interrupted by SIGTERM during all-target Clippy;
no current full-standard or three-OS qualification is claimed.
G5/G6 live notification/shared admission, context/status/history/readback coverage
and G9–G12 remain open. G remains local; no push/main/release/install/data change.

## Local build storage consolidation

Per the user request, completed E/F measurement target directories and copied
executables were removed after checking that no process used them. G's retired
output directory was removed only after its standard-check process exited.
The deletion inventory totals40.78GiB of logical output; filesystem free space
is a separate observation, about124GiB afterward (APFS sharing means these
figures need not differ by the logical total). Local measurement sources,
uncommitted instrumentation, archive patches, logs and result JSON remain.
All subsequent local Cargo/measurement commands use the clone's root target
directory and CARGO_INCREMENTAL=0, never a per-measurement build directory.
The local environment helper is outside Git; setup documents the portable
common-repository calculation. No push/install/user-data change.

The resumed standard check was not interrupted: library passed, but native
integration failed946/1/17 at the real TUI index-status repaint assertion.
The bounded projection places pause state below expanded fields; investigate
and retain the actual-screen assertion. This is a product presentation issue
until disproved, not a reason to remove the assertion. Full standard remains
unqualified; its private log survives the build-output cleanup.

## G saved-index status visibility correction

The resumed native PTY failure was a presentation regression, not an obsolete
expectation. The common report ordering now keeps primary lifecycle/pause and
destructive permission facts ahead of expanded coverage/count sections, without
changing pointer identity, caps or full detail. Dense-field regressions2/0 and
the unchanged actual PTY flow1/0 pass using the single root target. The preceding
failed standard remains recorded; a fresh full check is still required.
Latest main has advanced to5321310, including #85/#91; merge it before the next
G checkpoint and preserve its footer/header/real-PTY corrections.
## Attempt-scoped footer facts (#85)

The shared Core classifier/protocol stays unchanged. Internal selected-view facts
now keep tool overlap and saved attempt/group age anchors separately; UI timing
uses the existing monotonic sampling/Animation cadence, not another scheduler.
Both receive/snapshot delivery orders retain a bounded candidate. Transport
reception is not assistant text progress. Historical recovery reasons stop owning
the footer after saved resolution; structured driver recovery errors invalidate
the reactive view rather than becoming sticky independent operation notices.

Eight native temporary-owner PTY conditions pass through the shared #94 Terminal
helper:80/140 columns, dark/light/NO_COLOR/vt100,64 completed screens. Tests include
header/body gates, a synthetic saved running-group overlap marker (not an OS shell
execution claim), external CLI retry, success and typed usage-limit recovery.
P1 comparison and final standard/rebase checks remain independent pending gates;
worker4 owns review-required CI/integration. #87 key hints remain worker3-owned.
Final serialized validation on source6303d91/mainafe4c08 passes1,972/0/33,
Python41/layout94/fmt/strict Clippy/policy. Rebuilt native PTYs pass all8/64 again
with resolved historical panels retained. Quiet P1 passes all three matched pairs;
loaded-host failures remain recorded. CI/main admission belongs to worker4.
User follow-ups to #85 are in progress: shared translated-unit elapsed formatter
across footer/tool/owned-work/notices, plus terminal saved-ended_at time/date.
71bbad0 admission was put on HOLD; a new ref will supersede the rebased branch.
CPU/p95 are observations only under the latest policy, not acceptance gates.
Final F/#98/#100 integration source passes full standard gate and rebuilt native
8-condition fixture. Shared elapsed/end-time follow-up is ready for review; latest
results/source and conflict resolution are recorded in #85, with coordinator CI
still separate. No quiet-slot remeasurement or own CI/main push was performed.
#85 admission-notification follow-up passes its fixed-order red/green and original
browser row assertions; full checked source on2954dda passes2,078/0/35 and
rebuilt8-condition fixture. Current-main integration/Windows qualification remain
coordinator gates. Detailed failure/source/order evidence is in#85.
## #5 stage 4 candidate

Parent-owned background serve and nested-tool lifecycle checks, native bootstrap/
snapshot/pre-DB-close cutpoints and CLI recovery workflow are prepared. Serve
adds Unix INT to graceful termination without changing TUI policy; repeated TERM
in drain is not forced termination. Qualification and native-OS limits are in #5.

## #91 band extent follow-up (in progress)

Cell-level baseline captures precede product edits: 80/140 and odd widths,
dark/light/NO_COLOR, plus live loopback input and scrolling. These synthetic
inputs did not reproduce the reported one-cell-short continuation; their bands
already occupy x=1 through width-2. Header text reaching both outer cells is
confirmed. The correction enforces background extent from source identity rather
than the final styled span, explicitly resets normal background edges, and uses
one theme inset for full-width header color with inset text. Synthetic short-line
and band-to-plain replacement tests are prepared. No candidate Rust check/build
has run yet. This is not a causal claim about the user's physical-terminal case.

#91 band-extent follow-up supersedes its pending-check note: code 3670eac on main
19b9f87 passes the standard check (Rust2058 / Python66, zero failures), nine chrome
checks and the bin/visual-fixture build. Fresh intercepted-OSC52 PTY/VT captures
pass 27 width/palette/fallback conditions, with live input and scroll-return in
21 of them. The user-terminal continuation symptom was not reproduced in the
baseline; exact geometry is enforced without claiming that symptom's root cause.
Fresh release P1 profiling and native non-macOS/physical-terminal validation
remain untested. #99 and #87 retain their separate review/qualification scope.

## G index checkpoint on latest main; build storage cleaned

Source0a5569b merges main5321310 without reverting #99/#85/#91/#5. The full native
macOS standard now passes2194/0/35 (library1223, integration952, termination_signals12,
tool_group_crash_recovery7); Python70, layout95, watchdog/fmt, strict all-target
Clippy and commit secret scan pass. This supersedes the current qualification
status of the interrupted/failed attempts, whose records remain intact. The
unchanged real PTY index-refresh assertion passes after0d36d78.

User-authorized cleanup removed40.78GiB logical retired .local outputs plus
24978 files/39.7GiB in the idle root Cargo target. The workspace now occupies
about2.7GiB (.local2.6GiB); observed free disk is162GiB. These are different
logical/filesystem observations, not an assertion that APFS sharing is absent.
Cargo clean itself succeeded; a following du of the now-absent target returned
ENOENT, as expected. Source worktrees, uncommitted instrumentation, both archive
patch layers and private logs/results remain. No installed binary or user data
was changed. Future builds use only root target and are announced in #41 before
long Rust/clippy work to coordinate the sandbox's serial queue.

Next connect the extracted readonly facts to G5/G6 visibility/notifications/shared
admission, finish context/status/history/readback coverage and G9–G12 evidence.
The expanded command-level inventory prevents blanket snapshot exemptions.
No G push/main/release/install/user-data admission is claimed.

## G context-usage shared read checkpoint

Canonical Compactor::context_metrics and future readonly display reads now share
one private compaction reader and formatter. Latest completed/current profile/
model/rowid ordering, replacement-time comparison and unknown usage semantics
are retained. Raw usage JSON never crosses the DB boundary; only normalized
scalars do. Canonical calls impose no new saved-cell limit. Display callers
may request1..512-byte cells; oversize means InputLimit before owned String
materialization, not an empty identity or invented zero. Preparation returns
captured Thread/profile/model separately for later settings-aware adoption.

Native targeted tests5/0 plus the existing canonical large-usage/baseline
regression1/0 and strict library Clippy pass. An initial `context_metrics`
name filter matched zero tests; it is not counted as evidence and was replaced
by the actual existing regression name. No fresh full-standard/three-OS success
is claimed for this new source. The2194-test standard belongs to0a5569b.
G5/G6 live wiring and G9 query-cost/index qualification remain open; no new
Core operation/schema/worker/queue. Build start was posted to #41; the sequential
clean rebuild used only root target (about1.9GiB afterward). No G push/install.
## Context-edit driver wait (#102)

Saved summary end time matches the reported request gap; current/afe4c08 source
shares the existing Thread boundary. Draft exposes protected inflight reason in
run get/footer, with no new lifecycle state. Gated SSE/background reproduction,
virtual-clock and malformed/terminal tests are written but not yet compiled.
#99 owns preview read/fetched-at behavior; no duplicate fix here. Evidence in#102.
Targeted saved-wait/virtual-clock/footer/gated-SSE cases and final standard/bin
qualification pass on main66d2746. Review/merged-source CI remain coordinator
gates; actual source/result and fixture corrections are recorded in#102.

### #102 review correction: auxiliary witness damage

Missing/malformed inflight metadata, receipts, or action facts now omit only
`waiting_reason`; SQL failures still propagate. One table-driven regression
checks Run get's shared `run_details` result/JSON and selected activity projection
for eight damaged/missing witness cases. No boundary ordering or source mutation
was added. Review correction is formatted and diff-checked; its Rust regression
and standard check are deferred to the next allocated gate, not claimed passed.
## Contextual bottom-row guidance (#87, stage 1)

Readonly detail case handling is followed by a UI-only key vocabulary and cached
2-4-action hints for composer, running Turn, history/live-work focus, selection,
completions and popup modes. Configured send/newline keys are projected; notices
retain priority and hints are right-aligned with whole-action reduction to F1.
F1 can cover and return to a popup without discarding it. Help puts copying and
attachments near the start; empty composer and /image discovery teach explicit
image acquisition without probing the clipboard. Recovery contents/active filter
and activity facts remain with #85. Validation and remaining scope are recorded
in acceptance; this is not completion of #87's canonical code-copy chooser,
numbered block targets, bare /copy preference, complete-block retrieval, copy
counts or image-failure alternatives. Core/schema/protocol remain unchanged.

### #87 Remaining Canonical Copy And Image Guidance (In Progress)

The existing Details overlay now hosts a bounded, cancellation-owned code chooser.
Bare `/copy` prefers a sole complete canonical code block; B/digits select multiple
blocks without entering a node ID, and `/copy all` preserves whole-body access.
Complete assistant code surfaces show numbered captions, copy feedback includes
Unicode counts, and clipboard image failures retain facts and suggest `/attach`.
Canonical page/source/clipboard limits are explicit; source digests reject changed
numbered targets. New parser, ownership, source-limit and real-DB tests are written.
These additional changes have passed formatting/static layout only, not compilation,
standard checks or real PTY qualification yet. Earlier stage-1 validation does not
qualify these additional paths. Rust qualification is queued after #91 and W2 work.
## #97 description-label candidate

Optional bounded shell descriptions and opt-out definition/display gating are
implemented as ordinary metadata over existing call/shell history. Existing item
focus/disclosure and original paging expose commands; cache keys derive from
those existing inputs rather than independent interaction state. Source/SSE/UI
and paging tests are prepared; compilation, PTY and final checks are pending.

### #97 local qualification

The description-label candidate passes local type/targeted/SSE/paging checks,
12 copied-binary PTY cases and the standard check. Failure history and exact
source/results are recorded in issue #97. Core/UI review, native CI and main
integration remain pending; no real-provider or general security claim is made.

### #97 raw replay review correction

Received shell arguments remain verbatim in response, adopted node, tool_call
and subsequent model input. Only execution deserialization/display labels are
80-character bounded; no normalization or truncation marker is persisted.
Updated exact-source qualification is recorded in issue #97 after its next lease.

## #88 notification references: native qualification complete, review required

The UI-only bounded metadata projection and exact original-reference navigation
are implemented on landed #87/main805efc9. At8f9e457, the corrected16-case native
PTY matrix passed (80/140 columns, dark/light/NO_COLOR/vt100, shell/child),
including exact original access, duplicate short names, reactive rename while
paused and deletion without input. Latest-HEAD standard checks then passed2116
Rust tests (0 failures,35 ignored),70 Python tests, layout94, fmt and clippy.
Review is required; this is not cross-OS qualification or reviewer acceptance.
The following earlier failed attempts remain part of the validation history.
Synthetic unit cases cover identity, rename/delete, query counts/plans and stale
dependency ownership. First native
qualification passed formatting, integration layout (94 suites) and 70 Python
tests, then stopped at clippy compilation: the new exact-original UI test was
placed in a sibling module without its fixture/key helpers (E0425). The test is
moved into the existing helper-owning module. Second qualification at8097b1d
passed full standard checks (2116 Rust tests, 0 failures, 35 ignored; 70 Python
tests) and binary/fixture build. The 80-column dark shell PTY reached the exact
out-of-window original, and the child PTY displayed its current name. That child
case then hit the 60-second watchdog waiting for the wrong pause label: Tab
selects history and pauses follow (observed original/copy hints and down arrow),
whereas the expected freeze label belongs to F2 display freeze. The harness now
checks the selected-history hint plus paused-follow arrow. The third chain
subsequently qualified all16 cases, superseding that earlier partial result.
The first failed chain ran no Rust tests/build/PTY. Python SQLite3.51 synthetic
metadata/query-plan observations remain separate non-Rust evidence. No Core
event, protocol or storage schema is changed. P1 remains deferred and non-gating.

## #105 Line-Table Debug Information: Frozen Measurement Complete

The profile-only frozen5ecbebc/7a4bfc88 pair passed one cold standard check per
side (2125 Rust tests/35 ignored,71 Python tests), reducing allocated target size
18.94% (5.5G to4.5G). A post-snapshot panic preserved source-line stack locations;
both temporary targets and the probe were deleted. Release/test layout is
unchanged. The task branch is rebased onto landed #88/mainca317a8; latest-source
standard qualification and3-OS CI remain pending. See acceptance/decisions and
issue105 for frozen provenance; older pair results are not substituted.
## #72 External Error Catalogue: First Version Awaiting Standard Qualification

The optional Python tool implements explicit build/refresh, deterministic bounded
failure signatures, same-Thread/Turn observed recovery associations, top/similar
statistics and exact source IDs. No Rust Core, owner startup, UI/G, conversation
schema or automatic instructions are changed. Twelve synthetic cases and all83
Python tests pass; a10,000-execution synthetic build/changed-fact refresh observed
1.324/1.399 seconds (not gates). Full standard/native cross-OS qualification and
review remain pending. Only temporary synthetic data was read during validation.

### #72 Windows Resource-Lifetime Follow-Up

Batch30 native Windows failed with20 Python WinError32 errors at SQLite staging
publication/cleanup; Linux/macOS passed. The author corrects the writer's missing
close and audits query/fixture cursor ownership, without retries/GC/sleeps/error
suppression. All15 targeted catalogue tests pass locally, including3 explicit
retained-handle/fault regressions. Refreshed full-standard/native Windows checks
remain pending. Original failure history remains in acceptance and issue72.

## Shell description required generation follow-up (#97)

When describe_calls is enabled, generated shell schema now requires description
alongside command. Opt-out removes both property and required entry. Inbound
missing/empty descriptions remain executable and display command fallback; raw
arguments are unchanged. Schema/label tests and a synthetic two-call real shell
execution/replay fixture are authored. Shared-slot Rust checks are pending.

## Bounded grouped usage (#101)

Source implementation adds grouped usage get over saved model attempts only,
with exact known-input statistics and paired cache ratios. Existing readonly
presentation-pool routing is reused; no new table/worker/queue/producer hook.
Schema18 adds one justified derived period-seek index. Synthetic exact numbers,
unknowns/states/scopes, row/group caps, cursor scope/watermark, EXPLAIN, upgrade
preservation, CLI and writer-held dispatch coverage are authored. Rust remains
unrun pending the shared-slot grant; no performance or native-OS claim yet.

#101 review update: schema18/index and upgrade fixture are withdrawn, not shipped.
Use current UTC started_at string comparisons over capped primary-rowid pages;
report excluded-time/outside-period counts. Added query-plan/count proof without
new schema objects. Rust qualification is still pending the assigned shared slot.

#101 qualified sourcefda663e4/base1ac2277e: explicit-manifest own-path recompilation
and positive12+1+1 targeted gates passed, then full standard2144/0/35 plus
Python71/layout94/fmt/strict Clippy. No schema/migration/index remains. The
prior cb8 Clippy size failure and stopped00d3 zero-match artifacts remain invalid
history, not passes. Only own entry-file mtimes changed to force qualification;
shared artifacts were not deleted. Native3OS integration remains coordinator-owned.

## #86 owned-work section (in progress)

The section now has a named heading, theme-aware marks, numbered rows, and a
validated `ui.live_work_rows` limit (1..10, default 3). Wait rows describe a
bounded first saved condition and an approximate timeout, fold the validated
caller shell, and link to a visible target by row number. No persistence or
protocol changes are introduced. This is local work pending rebase, review and
branch CI; the separate #90 animation work is not included.

The current macOS arm64 synthetic checks, observations and outstanding gates are
recorded in [acceptance](../validation/acceptance.md#86-owned-work-section).

## #90 one motion per region

Branch `issue-90/motion` on main `63952ab2`: `ui.motion` (on/off), one
`Animation` clock for status shimmer/pulse, the single conversation spinner
(`ui/motion.rs::select`) and the owned-work heading blink. Spinner shape uses the
braille candidate until the user picks from real PTY samples. Checks and gaps are
recorded in [acceptance](../validation/acceptance.md#90-one-motion-per-region).

## #122 guarded Thread deletion

Implemented optional `ThreadDeleteArgs.preview_marker` (bounded count plus sorted
ID digest), typed `preview_stale`, shared bounded observation selection, and
transaction-local compare before deleting the exact compared vector. Unmarked
CLI/old-client behavior is unchanged. Browser and operation-form confirmation
carry the reviewed marker; stale execution refreshes preview and requires a new
Y. No marker is issued for incomplete target coverage. Schema17/RAG3/protocol2
and worker/queue/admission budgets are unchanged. Local focused checks pass;
exact pushed-SHA standard/native3OS CI remains required before handoff.
## #132 compact-list automatic reason

Two-line projector fix mirrors the saved automatic reason (or unchanged failure
fallback) into metrics.reason while preserving top-level reason. Real proactive
boundary/adoption regression is RED then GREEN; readback10 and proactive3 pass
locally. No SQL, budget, storage/trigger/schema or worker changes. Exact-source
native3OS CI is required before handoff.
## #123 external observation retention

The owner/frontend regression covers a model catalog success followed
by a failed explicit refresh, an index cost preview success followed by a failed
explicit refresh, and an unrelated saved change while index or deletion
confirmations are open. The index view retains the previous same-scope preview as stale evidence;
the failed or invalidated preview never authorizes a cost-bearing operation.
Core and protocol are unchanged. Validation is recorded in acceptance; 3-OS
branch CI and independent review are required before integration.

Recovery transitions now persist their actual failure time in the existing
reason and durable recovery event; no new state table or background reader is
introduced. Older reasons retain Watch's existing unknown-time fallback.

## #118 stage 2, ownership boundary (partial)

Design/state-transition table precedes implementation. Baseline 19/0 passed.
ThreadView/VisualScroll's 20 stored fields now have one Navigation owner;
all current transitions and six doubtful characterization expectations remain.
Ownership-only local check --tests, characterization19 and view-unit regressions
pass. This intermediate movement is not the completed state machine: writes137,
scroll401 vs baseline395, fields20 are not improvements. Next replace flags with
explicit states and split orchestration; do not claim completion from relocation.
The pre-existing frontend watchdog allowance fingerprint follows only the field
access change: no deadline, guard count or assertion was weakened.

### #118 structural checkpoint ready for branch CI

Ownership movement, state enums, bounded scroll-step extraction and atomic read
starts are separate structural commits, with characterizations unchanged at each
boundary. Full-field metrics161 ->155 combined sites, scroll395 ->307, fields20
->18 (wrappers not double-counted). Fresh check/fmt and scrolling6/0 plus
stream/refresh11/0 integration regressions pass (57f169e8). Source/checkpoint
encapsulation and all six individually committed behaviour fixes remain; this
is an explicitly partial delivery, not the completed #118 stage 2.

## Reproducible Resource Observations (#116, Stage 1)

`scripts/bench/footprint.py` provides cost-free Linux owner-tree PSS after five
fixed concurrent rounds for N=1/5/10/20, plus a separate disposable-TUI PTY
startup/input-echo observation. An opt-in `footprint` input on `ci.yml` records
release-binary JSON artifacts; memory and time have no acceptance thresholds.
No Core changes, credentials, real-provider mode or other-agent comparison is
included. Reproduction, exact workload/provenance and measurement limits are in
`scripts/bench/README.md`. Stage 2 still requires separate user authorization.

## Cross-Agent Fake-Model Comparison (#116, Stage 2)

`scripts/bench/compare.py` runs Shellboy (stage-1 runner), Claude Code 2.1.316,
Codex CLI 0.166.0, opencode 1.19.5 and jcode v0.99.1 on one Linux runner against
`scripts/bench/fake_model.py` (Responses, Chat Completions and Anthropic
Messages SSE; bounded tool calls). `install_agents.py` installs pinned versions
without login and records provenance. The same opt-in `footprint` dispatch runs
the `compare` job and uploads `agent-comparison-linux-<SHA>/result.json`; there
are no thresholds. All five agents completed the workload in CI (see
acceptance). Resume point: stage 3 (publication) needs a separate decision;
real-model use stays out of scope.
## #118 event-driven next boundary (CI pending)

NavigationEvent selects epoch, mode and projection settlement; ReadEvent reduces
owned read intent atomically. Persistent moved/rebase bools and independently
writable initialized/row state are replaced by phase discriminants. Full-field
metrics161 ->91 (approved155 ->91), fields20 ->15, scroll395 ->237. Helper
counts all entry/event calls, payload fields and whole-state take/replacements.
#131 fixed section height and viewport fixtures are retained on main275eb122.
Strict/local19+45+6+11 pass; six doubtful behaviours remain for separate commits.

## #118 six doubtful cases: behaviour boundary (2026-11-01)

Three fixes follow the approved 91-site structural boundary: true-tail Down no
longer rewrites anchor/request fence; reverse input survives an unsatisfied cached
move; failed/rejected reads no longer add old displacement to an explicit retry.
Three reviewed contracts are retained with the doubtful markers removed and
stronger tests: Tab intentionally pauses focused history, frame projection
publishes derived geometry, and true EOF displays a full page without changing
the paused source anchor. The mutating operation is named `project_viewport`.

Each case has an isolated commit (test-only followups complete the EOF regression
and correct Tab's blank-row filling expectation). Same helper after each case:
combined91 / scroll237 / stored15, versus the approved structural boundary
91 / 237 / 15. Production navigation/read code shrinks; new lines are regression
coverage and decision/evidence records. Local focused checks and strict Clippy
pass; exact-SHA branch CI evidence accompanies the handoff. This is not a claim
that #118 is merged or entirely closed.
## 2026-11-01 - #142 Part 1: Optional Responses Cache Diagnostic Facts

- Implements only the reviewer-requested cache diagnosis half of #142; the issue
  comment defers sticky headers. No sticky routing/capture, provider-specific
  behavior, real-provider request, dependency or new background service is added.
- Responses connections default `prompt_cache_diagnostics` to false. When
  enabled with `prompt_caching`, requests use the same Thread's immediately
  preceding adopted response ID, without invented provider/model filters.
  Missing IDs omit the options; failed/incomplete/stale/cancelled attempts do
  not advance the identity. Forks do not inherit an adoption of their own.
- Conversation schema 20 adds a nullable FK to the latest adopted attempt plus
  its deletion index. Startup migration backfills completed attempts only;
  runtime reads are bounded PK probes, with no lookup when the feature is off.
  Existing attempt manifest ownership/byte accounting retain bounded request
  witnesses and reported diagnostics; aggregate usage readers are unchanged.
- `usage get --attempt` and the existing F8 usage surface use one read-only
  scalar-projection reader. `thread request --attempt` exposes saved facts and
  reconstructs the admitted comparison rather than a newer identity; changed
  settings/missing witnesses are unknown, never inferred absence or a cache hit.
- Local validation: all-target `cargo check` and warning-clean all-target
  Clippy; focused cache/adoption/frontend/witness tests (40 pass, one existing
  ignored fixture), operation/form tests (50 pass), JSON/SSE loopback suites
  (2 pass), strict config, wire selector and original #137 inspection test.
  Previous focused migration tests (25 integration + 4 library), state tests
  (11), bounded attempt reader and CLI selector also pass. Python helpers:
  122 pass; test-layout and diff checks pass. All Cargo runs use `rust-slot`.
- Scope-linked maintenance: box only the rare management-confirmation payload
  to preserve enum-size bounds; advance synthetic upgrade helper/default and
  current-only error catalogue guard to schema 20. Python fixtures do not claim
  an actual published-binary/PTY 17-to-20 upgrade.
- Remaining at this record: post-rebase light checks, task-branch push approval,
  Linux/macOS branch CI and formal integrator handoff. Windows/3-OS batch,
  independent review, main inclusion and physical terminal/provider behavior
  remain unverified. Delivery acceptance is not review or integration approval.

### #142 Post-Rebase Local Evidence

The task rebases onto `acb476bc8d51745f9d17f2b01877137da88c6e8b` and keeps #141's
schema19 context-attempt index. The diagnostic pointer therefore uses isolated
migration20; both source changes and both historical fixture sets are retained.
After that rebase: Python 122 pass; all-target `cargo check`; 40 cache-related
library cases (one existing ignored), the bounded attempt reader, JSON/SSE
loopback suites (2), storage integration (25) and library (4), and CLI selector
all pass again. Worktree is not pushed: explicit task-branch push approval was
requested; full branch CI and formal integrator handoff remain pending. No
Windows/native public-binary upgrade/physical-terminal/provider claim is added.

### #142 Task-Branch CI Admission

Reviewer approves the task-branch push and CI dispatch. A fresh fetch/rebase
keeps base `acb476bc8d51745f9d17f2b01877137da88c6e8b`; the source-equivalent
`abb91c5b` tree passes all-target check, 40 cache-related library cases (one
existing ignored), and both loopback suites again before push. This record-only
follow-up admits the branch to Linux/macOS CI; success, independent review and
integration are not claimed by this pending-CI record. Main remains exclusively
the integrator's responsibility.

### #142 First Branch-CI Findings

Both initial Linux/macOS dispatches fail tests, not formatting/Clippy: seven
historical-version fixture preparations retain the new schema20 column/index
while rewinding their ledger/version, and one F8 fixture still tabs through the
old field positions. Remove schema20 assets when synthesizing old fixtures and
account for the new optional selector in that F8 test. Production migration,
reader, UI behavior and timeouts are not loosened. Focused cancellation/startup,
F8, hot-query upgrade/rollback, index reset, recovery and read-only RAG cases now
pass (10 cases). Full exact-head CI is still required on the repair.

The unchanged #141 long-thread status-bar test also hits its 60-second watchdog
in one branch-CI run and one local invocation; a separate temporary-screen
observation passes with the expected saved usage. The observation is removed;
this timing-sensitive failure is not claimed fixed and is retained as a limit
for the final uninstrumented focused run, branch CI and integration batch.

### #142 Review Revision: No Derived Identity State

Reviewer returns `6b687296` and replaces the derived-pointer design: remove
migration0020, the Thread column/index, adoption write, backfill and every
schema20-specific helper/fixture change. Schema/bootstrap/migrations and those
support files now match main schema19 exactly. Rebase onto `6a3291a` succeeds.
Use the same extracted selection CTE as #141 context display, including its
current connection/model scope: at most 33 recent Turns, one completed-index
seek per Turn and a bounded reduction of witnesses. No witness in that window
means no comparison/options; no older-window scan or identity guess. The
one-line D-142 revision supersedes the former pointer and cross-scope contract.
Reported fact normalization, saved request witness, attempt reader/F8, default
opt-out and sticky deferral remain unchanged. New Native tests cover 33/34,
missing/oversized ID without fallback, scope/read-only behavior, index keys and
VM work after 5000 older Turns plus retained completed/failed attempt depth.
Final focused verification and new exact-head CI/handoff are pending at this
record. The previous successful branch CI is evidence only for the rejected
head. A fresh review branch will be pushed without rewriting its old remote.

The final review source passes local fmt/all-target check, cache43+one existing
ignored, JSON/SSE2 and original #137 inspection1; the preceding focused revision
also passes context10/storage24/hot-query5. Python121, layout102 and diff checks
pass. Next inspection now skips comparison selection when disabled, with a
missing-index positive/negative control. Push the non-force review1 branch and
require its new exact-SHA CI, not the prior rejected head's success.

## Non-UI English wording (#152 task 1)

Core blank-title fallbacks are now `Untitled` / `Unsent`; startup data-directory
and IPC errors/hints and model-facing summary headings are always English.
Fallback titles are read-time values, not stored defaults. Explicit stored titles
and existing summary bodies remain verbatim. Summary prompt v2 separates new
cache entries without migrating old data. UI modules and intentional Japanese
fixtures are outside this task. Focused validation is recorded in acceptance;
full language-mixing audit and bilingual acceptance belong to later #152 work.
## Stage C Language Inventory (#152)

The read-only Rust string inventory and synthetic lexer/classification tests
are prepared on the #152 audit branch, rebased onto W6 mainb12a8291. Initial
classification is recorded in the [Stage C table](../validation/language-audit-stage-c.md).
Conservative category (c) is not zero and is not a confirmed-defect count.
B-5/B-6 files remain read-only until #149/#150 land. W6 owns the four
Core/startup/compaction English-only files; W1 owns this inventory and final
mixing/rendering/plural/3-OS acceptance, which is not yet claimed. #138's three
same-SHA Windows observations passed and #138 is on main. The independent
protected canonical-token category now requires individual canonical and UI
projection evidence; no unknown tokens have been reclassified just to reach
zero. W8/#156 owns the live_work separator restoration; coordinate before edits.

### Stage C Product Copy Review, Batch 2 (#152, Next Release Only)

Two additional confirmed untranslated production strings are the temporary IPC
namespace failure message/hint in `src/ipc/server/endpoint/namespace.rs`. This
independent batch changes only their language and adds a pure preservation test.
The six copy-worker literals are in a separate batch. No B5/B6/W8 source is
changed. This batch is excluded from 0.6.0; CI evidence is reported separately.
## #152 Post-0.6.0 Product Review

Copy batch 1 and IPC batch 2 were rebased onto the final 0.6.0 main snapshot
358ed63, with fresh Linux/macOS branch CI 41369858817 and 41370110532 successful
at exact tips 6335def7 and 4580a4fb. The eight confirmed diagnostic literals are
handoff candidates, not declared landed here. The follow-up per-file table is
in validation/language-audit-stage-c.md; 83 thread/watch Ja-resource literals
were reread without blanket source-file exemptions or manifest refreshes.

Branch issue-152/product-child-phase-review-3 addresses one further UI-only
projection gap: canonical child phase labels passed through in English owned
work rows. W8 confirmed no #157 overlap before this edit. Canonical state,
classifiers, source bytes, glyph policy and filesystem behavior remain unchanged.
Local focused checks and exact-tip CI qualify this candidate separately; the
resume point is their evidence and review. #149/#150 dependent ranges and final
Stage C mixed-language/three-OS acceptance remain pending.
### Stage C Product Copy Review, Batch 1 (#152, Next Release Only)

The user excluded Stage C product changes from0.6.0 while approving the inventory
tooling. On its approved checkpoint, first production review confirms6 raw copy
worker diagnostic literals in `src/frontend/copying.rs` reach the copy picker or
failure notices without English projection. Review returned the English-only
6335def7 candidate because the key hints are UI messages, not Core diagnostics.
Corrected batch1 uses the loaded UI language, restores all six pre-batch Japanese
sentences for Ja and uses ASCII parentheses in En. The caller/language boundary
is documented in the UI language design; no CLI/wire route uses this worker.
Codes, guards, limits, key hints and source reasons/copy bytes stay unchanged.
Local fmt/check, four copy unit tests and the injected original-body integration
passed. Corrected-tip CI/review, not the withdrawn candidate's CI, qualifies it.
B5/B6 files remain deferred until landing; W8's separator work is untouched.
Focused tests and exact branch CI evidence are recorded in acceptance; the rest
of the unresolved inventory is not a confirmed-defect count or a StageC completion claim.

## #159: bounded content-filter recovery facts (in progress)

Implementation projects provider verdict names/values into the existing saved
recovery reason and preserves original attempt/audit response JSON. Missing facts
stay unknown; UI guidance is bilingual and raw Turn/Run hints/copy values remain
unchanged by display projection. No new setting or automatic retry policy change.
A local loopback mock baseline with retry budget 8 verifies one attempt for
terminal incomplete JSON/SSE, not repeated POSTs. Latest-main (3fe829a9) native
macOS validation passes: check, strict Clippy, ten focused unit tests and two
integrated mock tests (JSON/SSE, both languages, absent verdicts, Turn/Run readback,
80/120-column real UI). JSON-looking provider strings remain opaque, even though
the generic safe-detail viewer independently expands container-like strings.
Layout/watchdog checks and 134 Python checks pass. Branch CI is pending.
No real API, clipboard, installation or release used.

### #159 after landed #160 (2026-11-02)

Rebased the four approved filter commits onto confirmed main b0265deb (#160),
all patches equal and no conflicts. Main records and all #160 source/test/guide
changes remain intact. Fresh shared-slot locked/two-thread macOS fmt/check/Clippy,
ten filter unit and two filter integration tests pass. Both named #160 attachment
regressions also pass (one each); zero-test selectors are not accepted as evidence.
Task CI and formal exact-SHA handoff are pending; no runtime/policy/config change
is introduced by this documentation-only restack evidence.
### Resource benchmark request bytes and storage (#116 stage 4)

The comparison records each fake-provider HTTP body length and per-conversation
summary, plus the after-fifth-round temporary data footprint. The generated table
and source/runner/measurement limitations are in `docs/guides/resource-usage.md`.
Run 41381063988 attempt 2 completed all five agents and all four N values; its
comparison artifact is 13113493939, measured source 8d3201e3. Attempt 1's Codex
PSS sample failed on changing process membership; the same SHA's comparison was
rerun without changing the measurement guard. Real-provider tokens, repeated-run
variance and physical-terminal behavior remain unverified.
### #152 Product Batch4: Watch Page Notices

Read-only producer/consumer review confirms2generated Watch discovery notices
were fixed Japanese in default En. The leaf watch_page module now captures the
loaded UI language and localizes those complete messages, preserving original
Ja plus source/page/cursor/bound/hash/sequence behavior. New regressions cover
the real read entry, both locales,0/1/2/10source rows and bounded continuation.
Focused local checks and exact-tip CI are reported separately.

#149 landing is confirmed at79166408 with3-OS integration CI41380530706. #150
remains deferred, including draft_saver omitted from the old ownership table;
the unpublished overlapping prototype is not an integration candidate. Final
Stage C coverage, dynamic/source provenance and remaining(c)review are pending.
### v0.6.1 release preparation

The 0.6.1 preparation branch updates the package version and keeps a draft
release note in `docs/development/release-v0.6.1-draft.md`. Its cutoff is not
selected; only landed changes are described and schema/upgrade guidance must
be rechecked at the eventual cutoff. Candidate builds, upgrade verification,
tagging and publication remain separate gates.

The subsequently selected v0.6.1 source cutoff is
`49d68c63896cbd660740793c07eec88927388cf4`, including #160 and #159. The
#116 Stage 4 benchmark is not included in this cutoff.

The user subsequently moved the v0.6.1 source cutoff to
`2b366e32ce70ceb76984a0e53cab2f26451107d5`, including #116 Stage 4 and #152
batch 4. The draft records both additions.
## #150 review follow-up (2026-11-02, validation in progress)

Review of ed93ee18 requested English ASCII punctuation, full copy messages per
scope/outcome, English-only post-TUI stderr and exact guide quotations. The fix
keeps Japanese notices, raw payloads, clipboard behavior, glyph selection, config
and admission/shutdown guards unchanged. CopyScope no longer owns a duplicate
Japanese label map; complete messages live in frontend::ui_diagnostics. Both user
guides quote the exact freshness label and 12-character OSC52 example. New tests
cover copy plural/count/outcome variants, ASCII English, preview sentence joins,
raw error preservation and guide quotations. Fresh native macOS shared-slot
validation passes: check, strict all-target Clippy, diagnostics4, mock clipboard1,
startup5, management15, owner-session5 and integration UI86 (one preexisting
ignored). Layout/watchdog checks and Python134 pass; exact candidate CI is pending.
The first Clippy run caught a production import used only by tests; it is now
scoped to the test module, without suppressing any lint.
State-label/report localization is explicitly deferred by review instruction:
https://github.com/tya5/shellboy/issues/152#issuecomment-6569021575 .
No real provider API, clipboard, user data, installed binary or release modified.

### #150 after v0.6.1 prep main landing (2026-11-02)

Restacked user-approved 027e455e onto landed release prep main45c34c75.
Retained #159 raw filter extraction, locale routing and both regression modules
when resolving management.rs; twelve other patches remain range-diff equal.
Both original main and #150 records have zero removed lines. Fresh macOS shared
slot/locked/two-thread fmt/check/Clippy passed, with diagnostics4, clipboard1,
startup5, management18, content-filter unit10/integration2, layout102/watchdog
and Python146 passing. Exact task CI/formal handoff are pending; earlier
027e455e CI does not validate this restack. No new feature/policy/config change.

### #157 restack after #150 (2026-11-02)

Restacked the approved width-aware glyph restoration onto main 89c570a1.
Resolved localization and glyph conflicts together, preserving raw values and
both English and Japanese. Public compatibility constants and API remain intact;
the inventory is in `docs/development/glyphs-issue-157-inventory.md`.
Exact restack task CI and Windows integration CI remain pending.

### #152 Language Audit Fingerprint Scope And Consistency

Review fingerprints now bind to enclosing functions or standalone const/static
items, falling back to the full file for unrecognized contexts. This isolates
sibling edits while retaining same-function predicates; external dependencies and
duplicate ordinals remain a documented human-review obligation. The 25 prior
Message::render (a) entries were individually checked on main7f5f8897 after
#157 and retain (a); only then were their hashes migrated. CI validates decision
consistency without imposing the unresolved (c) zero gate. Local and CI evidence
and untested cases are kept separately in acceptance.

### #152 Product Batch5: Deletion Cleanup Storage Warning

One generated Ja-only storage warning reached the already-localized deletion
status. The leaf thread_deletion formatter now uses loaded UI language, preserving
the exact original Ja sentence and the underlying error display. SaveFailed
classification, irreversible Core deletion, rollback/tombstone observation,
admission closure, cleanup/shutdown and limits remain unchanged.

Fresh local macOS fmt/check/focused Clippy,10deletion tests and145Python tests
passed. Actual fault injection covers both configured locales and final UI status;
exact-tip CI is reported separately. No #150/#157 production range changes.
Watch recovery projection now defers with #157; panic/queue messages requiring
root edits remain pending. No manifest adoption or final Stage C gate is claimed.
### #152 Product Batch6: Draft Worker Notice

Following #150 landing at89c570a1 and exact3OS CI41399417402, review of the
actual current leaf found one remaining fixed-Ja worker-stopped notice. Localize
only that generated complete notice using captured startup UI language; preserve
Ja and unchanged #150 recovery/rejection advice. No #157/shared-presentation
production file is edited. The old pre150 prototype remains superseded.

Initial macOS fmt/check/focused Clippy and5 draft_saver tests passed; expanded
coverage adds real default/En/Ja config,0/1/2/10 retained drafts, ordered full
outbox release, once-per-Thread notification, Unicode snapshots and shutdown.
Final extended-test and exact-tip CI evidence are reported separately. Python
146/tooling audit passed; no final Stage C acceptance is claimed.
### #163 Unix IPC Namespace Failure And Fallback

Unix startup aggregates bounded, path-free candidate rejection reasons and
counts (with errno/error kind where available), and gives actionable permission
or length guidance. After the existing temporary candidates fail, a random
namespace directly under the validated data directory is the final candidate.
The same private-mode, owner, protected-ancestor, non-symlink, path-length and
identity/lease checks apply; endpoint publication and cleanup retain their
ordering. Windows named pipes and configuration are unchanged. Validation
results and untested environments are reported separately in acceptance.

### #169 Persisted Index Pause In The Footer (In Progress)

The selected conversation footer projects the saved index pause through the
existing read-only activity snapshot; the draft view uses a bounded snapshot
when initialized or notified. The endpoint-family key takes precedence
over the configured profile key; absent keys do not imply a pause. The footer
uses fixed bilingual classifications rather than provider prose. Pause-change
notifications request a fresh snapshot without reading the database on render.
`auto_history=false` alone does not create a badge; the current interpretation
shows a real persisted pause if one exists, as confirmed by the user; the
wording does not depend on that setting.
Focused macOS checks, including an isolated synthetic PTY, passed on main
99d10a78 after the direct-fact-read change. After #165 landed on 4b9c665e, the
author rebased while preserving automatic-compaction and index-pause facts; ten
focused library tests and an isolated PTY passed, including coexistence with
actual phase and context spans. The superseded task CI failed Linux and macOS
clippy on three unit-valued test bindings, now corrected. A second task CI passed
macOS but failed the Ubuntu synthetic PTY after switching conversations; the
initial activity read now includes the saved pause fact; pause notifications
invalidate only stale initial reads, leaving ordinary progress epochs stable.
An active stale initial read also requeues a fresh refresh. Fresh macOS checks
passed: `cargo check --tests`, thirteen focused library tests, one headless
integration test, and one isolated CLI PTY test. Exact-tip task CI remains pending.
Display classifies the saved value directly rather than depending on the
#173-removed drain helper. `pause::facts` supplies timestamp and identity, not
the display reason, so its unused result is not part of this projection. #173 landed on main at `c1d61d19` after 3 OS CI 41503286455; the
#169 author rebased. Fresh macOS checks passed: `cargo check --tests`, thirteen
focused library tests, one headless integration test, and one isolated CLI PTY
test. The pre-#173 task CI 41505082629 passed on Ubuntu and macOS but is
superseded; its Ubuntu job included the initial-selection and real synthetic PTY
regressions. Fresh exact-tip task CI, handoff, and post-integration behavior
remain pending.

### #174 Owned-work heading and status (In Progress)

Based on #169 `87d80574`, the owned-work heading shows the existing oldest and
last-output age text even when folded. Its status-bar summary is retained only
when the current frame gives the section zero height. The bilingual help
explains both locations. The other status facts are not removed; their overlap
and help coverage are documented in issue #174 for user decisions. Local
macOS type checking and three focused tests passed; exact-tip task CI,
integration handoff, and three-OS integration CI remain pending.

## Usage-limit retry cutoff (#188, local checks passed; CI pending)

Issue #188 compares explicit provider resets with remaining automatic retry waits. Long resets go directly to existing recovery wait; short resets allow only budgeted retries through the matching shared local guard. No guessed reset or new setting. Post-rebase `cargo fmt --all -- --check`, `cargo check --tests`, the short- and long-reset integration tests, the retry-window, bypass-lifecycle and shared-cache unit tests, and Python checks passed. Run three-OS CI on the pushed exact tip and record its result in the handoff; see [model HTTP](../design/model-http.md).
### #151 Resource Evidence (In Progress)

The resource guide records the previously completed three-repeat in-flight PSS
observations and clarifies that cold interactive startup includes owner startup.
These are historical fake-model measurements, not new provider measurements.
The historical sampler is not yet integrated into main; the guide identifies
its exact source and workflow. Review and integration CI remain pending.
### #152 stage C: Watch resource classification (2026-11-02)

Reviewed 33 `src/ui/watch.rs` Japanese UI literals on main
`9e822267d4` as Japanese arms of `WatchText::render` and
`WatchMessage::render`; each typed variant has a separate English arm. The
source remains unchanged from the earlier review base. No product source,
symbols or dynamic values changed. Other assigned files and cross-boundary
source-value provenance are not covered by this classification. Task CI is
pending.
### #152 stage C: Thread browser resource classification (2026-11-02)

Re-reviewed 79 `src/ui/threads.rs` Japanese UI literals on main
`9e822267d4` as Japanese arms of `BrowserText::render` and
`BrowserMessage::render` with separate English variants. Intervening changes
were limited to compact Revisit rendering and tests; the reviewed localized
resource arms were unchanged. No product resource, canonical symbol or dynamic
value changed. Other assigned files and cross-boundary source-value provenance
remain under review.
### #152 Received List Language Slice

The bounded received-record list uses the startup UI language for generated
headings, page controls, state labels and missing-text hints. Request and
received excerpts remain source text, subject to the existing sanitization and
length limits. This is one Stage C slice, not the full language audit.

### #152 rows, projection, and received-list batch (2026-11-03)

Localized received-list generated text follows UI language; source request and
excerpt data remain unchanged. Added bilingual coverage for row labels and
projection-generated titles, keeping canonical Japanese values and source
payloads intact. Scoped classification leaves only the unused
`NOTICE_SOURCE_OUTSIDE_WINDOW` candidate pending; see acceptance for exact
counts. Three-OS CI is pending.

### #152 Frontend Reader Localization (In Progress)

History detail facts, Watch bounded fallbacks, and streaming rebase notices use
the configured UI language. Persisted titles, bodies, and raw errors remain
unchanged. Validation and three-OS CI for this batch are pending.

## #152 Presentation-core English default (validation pending)

The scoped presentation-core slice makes the public tool/call heading defaults
English while retaining an explicit Japanese renderer; it also carries the
selected UI language through safe-detail recursion and uses English for the
trim marker's machine-facing title. Related inspection/management consumers and
language-specific regressions are updated. Only `cargo fmt --all -- --check`
and `git diff --check` are run locally per the current shared build-slot policy;
exact-tip three-OS CI is pending. This is one #152 batch, not final issue
acceptance.

### v0.7.0 release preparation

The 0.7.0 preparation branch updates the package version and finalizes the
release notes in `docs/development/release-v0.7.0-draft.md` (renamed from the
unversioned draft). The source cutoff is main
`0ca891bf3fa1ba6b826547cf683ce688365e9677`. Candidate builds, upgrade
verification, tagging and publication remain separate gates.

### v0.7.0 published (2026-11-03)

Annotated tag `v0.7.0` was published at main `abe16a34` at 2026-11-03T09:03:20Z
(release run 41607818833; candidate run 41606289933). The synthetic upgrade check
from public v0.6.1 passed with conversation schema 24 and RAG schema 4 after
`rag init`. Anonymous download and `SHA256SUMS` verification covered all six
public files. Details are in [publication](publication.md#v070-publication-2026-11-03).

## Slow-DB TUI submission responsiveness (#198)

Branch `hotfix/tui-db-stall`, based on main `f864c313`. The send worker, not the
UI thread, waits for DB admission/preparation. Previously the composer cleared
only on the saved receipt/projection, and the DB debug item reserved the entire
footer width before fitting the phase. Local pending snapshots now own submitted
input immediately; next-input editing is independent, failed submissions restore
only an unchanged composer, and late commits cannot clear newer edits. The phase
keeps its cells ahead of the unchanged DB debug item. Per the user's update,
label rewriting is out of scope; #172 review is deferred. No DB schema or Core
lifecycle change. Validation and untested scope are recorded in acceptance.
The disappearing phase also traced to `fit_spans`: its whole-label whitespace
normalization discarded a shimmer's first space span and then the remaining
phase. Span fitting now preserves whitespace/style and clips by cell width.
Local strict Clippy, 760 UI unit tests and the deterministic bilingual DB-gate
frontend regression passed. Delayed edit confirmations bind the pending request
and an untouched restored revision; draft-image retention includes both local
owners. Full UI integration and exact-tip three-OS CI are still pending at this
record point; this branch is not integrated into main.
The final local UI integration subset passed (86 tests; 1 existing ignored).
Handoff still requires the final pushed tip's 3-OS CI, not an earlier run.
### #194 Step 2: Explicit Reply Core

The reply-expected send flag, ordered durable admission notices, 128 pending
reply cap, explicit reply mutation, reply receipt fields, reply waits, admitted
duty cancellation, and Thread awaiting-reply projection are implemented on the
step-1 base. Migration 25 is provisional until integration ordering is known.
Run-end reminders/deletion outcomes and exec modes belong to subsequent steps.
Synthetic local validation is in progress; three-OS CI and integration remain
pending. No real-provider measurements are involved.

### #194 Step 3 and #197: Reply Lifecycle and Receipt Reclamation

Implemented durable once-per-message Run-end reminders with per-message sender
facts, then ignored outcomes; stopped/recovery work retains pending duties.
Recipient transitions and outcomes are in the deletion transaction; sender-deleted cancellation is deferred to the bounded history-GC receipt phase.
History GC now scans a finite receipt horizon in batches of at most 128 before
marking, retaining pending duties and live endpoint ownership. The branch stays
based on approved step 2, separate from the 0.7.0 release. Synthetic validation
and task CI are in progress; no real provider calls are part of this work.

### #194 Step 6: Reply TUI

Option B retains source glyphs and adds bilingual saved reply-state tags and
reply excerpts. `/replies` reuses the Thread-scoped bounded message popup;
applied requests enter a per-view, text-only composer mode using message.reply.
The existing submission acknowledgement path preserves failed and newer drafts.
Synthetic rendering and source-projection validation are in progress; final task
CI and review are required. No provider measurements or main integration.

## #194 step 6 port onto #198 (main 226c4f6d)

Rebased the authored reply chain onto the landed local-first composer hotfix.
Reply command PendingSend uses cleared_draft and restored_revision; submitted
text still clears locally before any DB result, while command acknowledgements
preserve newer input and failures restore only the untouched composer. Main's
#198 ordinary-send, attachment, autosave and edited-confirmation behavior is
retained. Added bilingual delayed-reply success/failure state/render coverage.
Native focused checks and default-scope CI remain pending at this record point.
No migration renumbering: the latest user order is hotfix index 25, then #194
26 and #172 27 after the hotfix lands; wait for that integration instruction.

#194 rebased validation update (2026-11-03): strict locked all-target Clippy,
27 send-state unit tests, one foreground DB-stall regression, seven reply
integration tests, and 190 Python script tests passed on macOS. Publication
remains blocked on approval for a new non-rewriting remote branch; no push,
new CI, migration renumbering, or integration is claimed.

## #194 chain on 0.7.1: migration 26 integration checkpoint (2026-11-03)

Steps 2/3/6 are rebased onto e3e32fcc; W3 step4 exec-reply and W9 step5 guides
are included. Schema26 follows the unchanged history index25; #172 remains27.
All guards, migration fixtures and upgrade scripts are reconciled. Main's
non-reply end_message_node_id retrieval and #198 local-first input are retained.

The user explicitly rejected oversized recovery refusal. Audit found the
reply-duty cap does not bound ordinary held messages; recovery now uses ordered
128-row units and a recoverable remainder, with remaining_held in existing
recovery status. The writer exemption ratchet is not expanded. A real-command
129-held queue send/retry/replay integration test and strict Clippy passed before
owner restart. Full final-tree local checks were restarted after interruption;
no interrupted execution is claimed successful. W8 second review and exact-tip
three-OS CI remain gates before W4 integration. #194/#197 closing comments wait
until the reviewed chain is on main.

#209 calibrated proactive target is under development on its task branch.
The target uses paired provider usage and request-character measurements;
verification, loop regression and three-OS CI results are pending. It is not
approved or integrated.
- #172: startup index recovery uses bounded indexed pages before workers start; a single oversized bootstrap record runs alone.
- #172: startup index recovery uses bounded indexed pages before workers start. New bootstrap Work records are capped at the existing 1 MiB recovery byte budget; oversized legacy records are deleted before payload selection and receive a compact recorded reason instead of running as an unbounded unit.
- #172: startup index recovery uses bounded indexed pages before workers start. Oversized work is split to the 1 MiB serialized limit. Identifiable legacy sources return to the existing held-aware admission path; unidentifiable work leaves a visible manual-rebuild requirement. No automatic full rebuild is triggered. Validation and CI are recorded in the handoff.

## #172 review follow-up on 461685ff

An isolated follow-up branch preserves original recovery authorization separately
from pause-retention provenance, commits enqueue barrier release independently
of failure recording/activation, and localizes a neutral manual-rebuild reason
only in management/details display. Migration stays 25 until integration after
the 0.7.1 hotfix and #194; #172 has the exact file checklist for renumbering this
migration to 26. Existing whole-Vec authorization recovery is tracked in #203,
not changed. W3 hotfix files/worktrees are out of scope. Native focused checks
and final default-scope CI remain pending at this record point.

#172 numbering clarification: the older 25-to-26 checklist is superseded by the
latest instruction to wait for explicit hotfix-landed confirmation, then plan
hotfix 25 / #194 26 / #172 27. No renumbering is performed in this follow-up.
Publication targets the requested baseline 461685ff and its existing remote
branch, preserving review ancestry rather than rebasing these migration changes
onto main before the separately coordinated integration.

#172 final-source local validation (2026-11-03): strict locked all-target Clippy,
67 index unit tests (two manual measurements ignored), two bilingual
manual-rebuild tests, 190 Python tests and 12 CI-reuse Node tests passed on macOS.
Language classification and integration layout/watchdog checks also passed.
Findings 1-3 are committed with tests; finding 4 remains open as #203. Default
CI on this requested baseline selects Linux; dispatch and outcome are pending.

#172 migration integration: recovery index is migration 27 after history index 25
and pending-reply index 26. Synthetic upgrade checks cover starts 24, 25, and
26; W3 recovery authorization, independent barrier release, bounded bootstrap
records, and bilingual status remain in the rebased branch.

#211: shutdown PTY observation now tracks persistent cells at completed frames,
with readiness-driven reads and bounded VT/screen diagnostics. Production grace,
input and shutdown behavior are unchanged. Local checks and native 50-before /
50-after observations are pending; W8 owns review and landing.

#211 follow-up: hosted native arm64 macOS run 41721976597 attempt 3 completed
50 baseline and 50 first-fix repetitions: 11 baseline failures, one first-fix
failure. In 24 fixed logs the rendered marker was absent from action-relative
raw output. The remaining failure was after the notice prefix, in child exit
waiting; its cause is not established by the available log. The helper now
continues readiness-driven draining through child exit and emits bounded VT
and screen diagnostics on exit failure. A real PTY writer exceeding capacity
covers this observation gap. New-tip checks and a fresh full comparison remain
pending; the first tip's successful 3-OS CI does not cover this follow-up.

#210 follow-up: migration impact is now explicit typed metadata in the startup
registry. The pending scope is persisted/unioned before migration, index-only
ranges skip FK scans, table scopes include referencing child dependencies, and
missing/legacy metadata falls back to full checking. Startup errors retain
pending validation even at the current schema version. Focused scope/startup/policy tests pass (6+4+3); a closed-snapshot clean startup
comparison measured 11.170/11.905/10.257s with the previous full policy versus
0.096/0.085/0.161s with explicit index-only skip. These isolate FK policy on
identical startup code, not UI-ready latency or cold-cache performance. See the
#210 acceptance record for stage times, controls and CI handoff evidence.
#151 objection 7 documentation-only follow-up: the resource guide now preserves
run 41526337673's completed Shellboy serve/TUI-hosted cases alongside the failed
compare/overall status. N=20 median observed maximum PSS was 34,223 versus 28,576
KiB across different owners/cases, not a TUI increment or improvement. Later
run 41553439861 passed compare but is a separate experiment, not a repair of the
TUI result. The bundled-guide check requires the table, source SHAs and limits.
Only the approved guide/status/acceptance/docs_cli files change; no runtime,
new benchmark, jcode execution or raw-artifact publication. Local macOS format,
locked check/tests, binary build and the focused bundled-guide test passed;
layout/watchdog and language gates passed. Final-tip default then explicit
three-OS CI is reported in the issue handoff; W8 reviews and lands.
Artifact 13123328064 permanent storage is outside this change and goes
to the reviewer's morning report, not an implementation or publication here.
## #192 session-owned input continuation

Continue W4's adopted design and filter on a task-isolated branch rebased onto
226c4f6d. Replace blocking Unix capability helpers with one session-owned reader;
Windows native console input sends no VT probes. Implementation and validation
are pending. #194 is accepted and frozen until explicit hotfix-landed notice;
no migration changes are included here.

#192 session integration: startup and normal UI share the same input owner;
queries precede the first draw without awaiting replies. Late measurements
invalidate width-keyed display caches, redraw, and persist via the existing
owner guard off the UI thread. Cached width is only the initial baseline.
macOS strict Clippy and focused decoder/filter/PTY/restoration tests passed;
three-OS CI and further error-retention coverage follow in the next stage.

#192 macOS CI follow-up: the exact `8e5cc49f` CI failed the force-shutdown PTY
Esc-return transition. Protected local reproduction traced Darwin `POLLNVAL`
for `/dev/tty`, followed by `WouldBlock`, starving idle Escape finalization.
The macOS `select` readiness correction passed strict all-target Clippy,
focused decoder/readiness tests and three consecutive protected-binary shutdown
PTY runs; other Unix retains `poll` with explicit invalid-descriptor errors.
Landing remains blocked pending corrected-tip local checks, W8 re-review and
exact-tip three-OS CI. Shared-target test artifacts must be rebuilt from current
crate roots and copied before invoking subprocess tests.
### #152 reconcile-34: operation catalogue language boundary (2026-11-03)

Owner decision: preserve `src/operations.rs` Japanese strings as UI catalogue
source, not model input. Consumer inspection found the typed labels/meanings and
field labels/help flow to the TUI projection in `src/ui/operations.rs` and
`src/ui/operations/metadata.rs`; global argument metadata is rendered there as
well. No model-request/tool-description/prompt/system-message/CLI-JSON consumer
was found. A direct frontend operation-title consumer was changed to use the
selected-language label helper.

All 320 Japanese catalogue literals are individually source-hash classified as
reviewed UI-side text. The current exact-source audit on main `ce4310d969` plus
the current reconcile-34 source tree reports `a=2916, b=1576, c=0, protected=4`; strict `--check` passes; the four protected records retain canonical and projection evidence. English
Catalogue fallback, global argument and frontend title tests pass. The current
source also passes `cargo check --tests` and the full library suite (2,019 passed,
20 ignored); current focused localization tests pass. Strict audit `--check`
returns zero category-c records; four protected records retain provenance.
Other branch verdicts are in the current #152 issue table. Default-scope CI,
formal acceptance, physical PTY and integration-tip all-OS CI remain open.
### #152 DB activity language audit

The DB worker status labels already choose English/Japanese pairs for every
known operation. This batch pins the 54 Japanese arms as localized UI resources
and adds exhaustive language-pair coverage; unknown operation identifiers keep
the neutral fallback. No operation kind or persisted data changes.
- #152 reconciliation: deletion/key-hint/count audit evidence recorded against current main in `docs/validation/language-audit-stage-c.md`; this is not Stage C completion.

## #214 bounded bootstrap recovery seek

Bootstrap recovery now selects each candidate with one effective lower key
bound: inclusive prefix for the first lookup and exclusive processed cursor
thereafter. Count and input-byte limits also apply before oversized legacy
handling, which starts in a separate page. The existing page transaction,
notification/yield boundary and explicit-retry/paid-work policy are unchanged.
Authorization recovery (#203) remains a separate branch/scope.

Synthetic regressions cover early/late/exhausted cursors on 10,000 pending
records, exact-prefix and adjacent-range boundaries, read-only VM-step probes,
an instruction guard on the actual page function, byte/count limits, restart
and per-page rollback. Native macOS arm64 local checks passed locked test
compilation, the five new bootstrap regressions and seven existing metadata
regressions; Python 197 tests, layout/watchdog and language checks also passed.
Strict Clippy and exact-tip CI results are tracked in the issue handoff.
#203: authorization recovery uses bounded keyset pages; synthetic tests cover restart, corrupt and oversized records. Validation pending.

2026-11-03 #203 follow-up: authorization recovery uses a single seek lower bound per query; late-page work is checked with SQLite VM-step counters on synthetic data. Three-OS CI is tracked on the published tip.

## #203 current-main recovery takeover

The six authorization-recovery commits through `7ea40b2637` are replayed on
main containing #211 and #214, on a new task branch rather than the author's
branch. They change `index.auto.` recovery and its startup caller only; #214's
bootstrap candidate selector, bounded page function and regression module are
unchanged. The shared count/byte constants retain the same values. Cherry-picks
apply without conflicts; focused and exact-tip native CI results are pending.

Old CI `41705246248` attempt 1 is inspected directly, not inferred from its name:
its sole integration failure is the blocked-worker force-exit test, waiting for
a raw contiguous `W/Enter:` before force confirmation. The saved PTY diff writes
`W/Enter` on row 14 and jumps to column 14 for `Keep waiting`, without writing
the colon. This matches the #211 raw-marker/differential-screen failure signature,
not an authorization-recovery assertion. It is not the separately unexplained
post-notice child-exit timeout. The old diagnostic retains only start/tail bytes,
so it does not reconstruct every earlier screen cell or prove all old failures
share one cause. #211's persistent screen/frame helper and output draining are
already ancestors of this task; no shutdown implementation is changed here.
#213 reply usability: adopted design confirms reply bodies are ordinary `user`
nodes on the recipient-side Turn when there is no sender Thread; that design
intent was reported on the issue before implementation. The design now states
how history provenance obtains the credential-free replier identity from
`reply.by` for replies without a delivery receipt. `wait --help` now documents
`reply_received` with its `message_id` example, and the CLI reference includes
the same invocation as the delegation guide. Focused local tests and default /
all-OS hosted CI are pending; W8 owns review and landing.


## Ubuntu shell-output failures: cause correction in progress (2026-11-04)

The earlier drain hypothesis was incomplete and its first candidate was wrong.
The first confirmed-group drain candidate used
`group_confirmed.then_some(drain_timeout)`, which enables the timeout precisely
when cleanup is confirmed; the correct predicate is the inverse. Local focused
tests passed after correcting it. A subsequent Ubuntu comparison still ran a
stale integration executable: all four source paths shared one Cargo target and
the candidate build reported `fresh=true`, while logs lacked the committed
candidate diagnostics and fixture. The comparison workflow now uses isolated
Cargo target directories and fails if candidate repetitions fail. Correct exact-
source Ubuntu evidence is pending.

The leading-dash test had a separate invalid fixture: `/bin/echo` is a
coreutils multicall executable on Ubuntu and rejects being invoked under the
symlink name `-x` (`Security violation: Requested utility '-x' does not match
executable name .../coreutils/echo`). This is not Bash option parsing. The
fixture now uses a small executable script named `-x`; the local focused test
passes. Correct isolated-target Ubuntu evidence and CI are pending.
## Optional clean redraw (#216, in progress)
## Optional clean redraw (#216)

Implemented one strict startup boolean `ui.clean_redraw` (proposed default OFF).
Overlay dismissal shares Ctrl+L's full-clear/resize path; moved visible history
rows are erased and rewritten through both physical edges inside the existing
OSC 8 backend, without duplicate diff writes. Ctrl+L is independent of the switch.
The scroll implementation is isolated in a separate commit. No glyph vocabulary,
platform branch, periodic redraw, thread, queue or dependency is added.

[Investigation and measurements](../validation/clean-redraw/README.md) include the
per-file EAW/source/literal inventory, actual-help width-mismatch and scroll-edge
surrogates, and production backend bytes at 80/100/120 columns. Dense output can
shrink, but sparse log scrolling adds 975--1921 bytes (+53.7%--127.0%); thus opt-in
is proposed, with the owner retaining the final default decision. Windows
hardware/font pixels remain unverified. Local fmt, 11 redraw tests, seven backend
tests, ten config-setup tests, the strict boolean test, locked check --tests and
strict all-target Clippy pass. Python 198, layout 105/watchdog and inventory
regeneration pass. The unclassified language inventory has existing pending
literals, so its zero-pending --check is not a pass. Current-main revalidation and exact-tip CI
remain pending; W8 owns review and landing.
## Grouped summary usage (#217)

Grouped `usage get` now scans retained summary-usage metadata in a separate
10,000-row rowid window with its own cursor watermark, groups by the saved first
request timestamp, and retains existing model-attempt fields. Each group adds
`compaction` (compaction/request/map/reduce counts and summary token counters)
and `total` combined token counters. Missing and malformed evidence is not
coerced to zero. The TUI labels model attempts, summary usage and combined total
as distinct sections. Synthetic tests cover half-open period boundaries,
missing/invalid timestamps and values, malformed metadata, no summary records,
and cursor continuation. Focused macOS tests passed (2/2), and a clean
`cargo check --tests` passed. Formatting, diff and 105-suite layout checks pass.
Push and default/all-OS CI remain pending. CLI
reference, English/Japanese User Guides and Agent Guide updated.
## #219 proposal 1: indexed interrupted tool-group candidates

Implementation replaces startup's completed-history scan with a transactionally
maintained candidate marker. Schema migration 28 backfills existing databases;
fresh schema installs the same triggers. Design and tests cover crash atomicity,
legacy rows, candidate equivalence, and bounded keyset enumeration. Default CI
41876622989 passed on pre-rebase SHA `3fdaee53565d822a666ffa90f9e743e1f55052c2`.
All-OS run 41878748584 attempts 2-4 failed only on two Ubuntu integration
tests (`slow_database_batches_binary_shell_output_without_losing_natural_exit_tail`
and `leading_dash_command_is_a_script_not_a_bash_option`); Windows and macOS
passed. Current main CI 41886037207 passed on
`44acf9555bdc4d3b5c5c6f4bf82ed398c9aa34b3`, so the two recurring Ubuntu test
failures did not reproduce on that baseline. The branch has been rebased onto
that main commit; final-tip CI remains pending. A later read-only snapshot of
the local schema-27 database (59,471 groups)
measured legacy candidate enumeration at 0.598 s on the first pass and 0.206 s
warm; after migration 28, marker enumeration took 55 microseconds and 12
microseconds, with zero candidates. Migration took 0.141 s and the temporary
snapshot was deleted. A separate same-copy rollback-safe comparison timed the
`interrupt_previous_work` body at 1.097229 s with the legacy full-predicate query
and 37.912 ms with marker lookup; both reported zero repaired, unresolved, and
retired groups. Timing excludes transaction begin/rollback and migration. This
local arm64 macOS observation is not a startup promise. Final-tip default and
all-OS CI remain pending.
## #218 Held Input Behavior In Progress

The visually unchanged shared-region checkpoints `07f78f2` and `74cddc5` have
passed default CI (`41868419181` / `41873034564`). The subsequent behavior stage
adds bounded saved-origin/completion facts to current-input reads, a persistent
held-input region, shared row painting/focus styles, independent strict
`ui.held_input_rows`, stable displayed IDs and existing asynchronous source/status/
cancellation paths. User/configuration/TUI guides describe the new controls.
Old compact painting helpers remain until the separate cleanup stage.

Local synthetic checks currently pass 11 held-region, 22 saved-input UI,
12 key-hint and 26 overlay tests. Language audit still reports the existing
1215 pending literals (not a zero-pending audit); its 28 helper tests pass.
The original live-work fingerprint remains pinned: after explicitly asserting
and reversing only the approved focus delta and canonicalizing equivalent
empty cells, all 864 cases match the unchanged original digest. A temporary
per-cell comparison with the checkpoint renderer confirmed that the earlier
Debug mismatch was `None` versus `Some(" ")`, not a visible/style difference.
That temporary renderer is removed; the standalone live-work 33, held 11,
shared-region 3, queue 22, worker 10 and strict held-row config integration tests
pass, as does locked test compilation. The five disconnected old compact helpers
still warn as unused until their separate cleanup. The behavior checkpoint has
no pushed-commit CI result yet. Cleanup, final-tip default/all-OS CI, final
measurements and W8 review/integration remain outstanding. No Windows font-pixel
claim is made.

### #218 Separate Compact-Removal Stage

Behavior is checkpointed at `553a426`. Subsequent cleanup removes disconnected
compact-only count/height/label/body/draw helpers and ports their width, grapheme,
control-text and large-draft tests to shared fitting/held drawing. It retains
saved-input status/source/cancel, replies, archives and bounded excerpts.
Independent post-removal metrics are in `validation/held-regions/`.
Cleanup validation passes 22 queue and 11 held tests, formatting, and strict
all-target locked Clippy. Final-tip default/all-OS CI is still pending; neither
stage-1 CI nor the behavior checkpoint implies feature acceptance or landing.

### #218 Palette Self-Review And Final Local Rebuild

A separate follow-up makes held metadata use the approved muted palette color,
with Dark/Light, selected/unselected and NO_COLOR cell regressions. The rebuilt
local suite passes 12 held, 33 live-work (including the original normalized
864-case fingerprint), 3 shared-region, 22 queue, 10 saved-input worker,
12 key-hint and 26 overlay tests. An earlier shared-target reuse ran zero held
and region tests and is explicitly excluded as evidence. Locked compilation
and strict all-target Clippy pass with warnings denied before branch CI.
The final palette measurement retains prior snapshots; held is 664/13/4 and
live/shared/held totals 3532 lines, not a simplicity/performance claim.

### #218 First Final-Tip CI Is Red

`41884515961` on `1ba45e4` fails Ubuntu assertions. Scroll/input fixtures omitted
the new five-row region; migration preserves their original history viewport,
row/page/source/resize checks rather than weakening the assertions. Dedicated
local UI/scroll and the two separately failing shell-output tests are being run.
No all-OS dispatch or final acceptance yet; no production scroll/shell source
change is part of this fixture migration.

Corrected fixtures now pass locally: 19 scroll-characterization, 4 input,
6 integration scrolling and 88 integration UI cases (1 ignored). Both CI-failing
shell cases pass individually on macOS; the Linux failure remains unexplained,
not dismissed as flaky. Next: strict local checks and new exact-tip default CI.
fresh schema installs the same triggers. Design and decision records document
crash atomicity, candidate equivalence, keyset bounds, and read-only snapshot
measurements. The 69-test `recovery_` lib filter and fresh-schema bootstrap check pass; default and all-OS CI are pending on the pushed tip.

## #219 proposals 2/3 follow-up (in progress)

On a single disposable read-only-source `VACUUM INTO` snapshot of the local
schema-27 database (3.5 GiB, 60,840 groups), migration 28 was applied before
measuring. The snapshot had nine interrupted-work Threads, one pending wait,
zero candidate groups, and one active attempt. `THREADS_WITH_INTERRUPTED_WORK`
with its correlated wait branch took 603 ms first / 114 ms warm median;
`WAIT_SNAPSHOT` over those Threads took 30 / 18 ms; `TOOL_CALL_SNAPSHOT` took
309 / 258 ms (zero rows); active-attempt cleanup took 295 / 30 ms (one row).
Full context capture plus `interrupt_previous_work` measured 1,796 ms before
and 881 ms after the proposed marker-backed query changes, on the same copy and
rollback-safe Rust harness; both captures had zero failures and both repairs
reported zero repaired/unresolved/retired groups. The copy was deleted. The
measurement breakdown and index rationale are posted to #219 comment
6644330052. Candidate-backed call snapshot and thread selection are implemented
with a synthetic equivalence fixture; focused test and hosted checks pending.
## #221 Markdown fallback (in progress)

Raw Markdown fallback reproduced for an anchor inside a `source_exact` block, a
render-width mismatch, and a rendered projection dropped by the 64 KiB metadata
bound. The display keeps the worker-rendered bounded source window for mid-block
anchors, retries an omitted projection once per view/width/anchor, and now shows
a readable plain-source fallback instead of an updating-only placeholder when
metadata remains unavailable. Fallback text is capped at 8 KiB total per node,
anchored near the selected source position, and marks omitted extents. Explicitly
anchored history reads use an 8 KiB window (versus the 64 KiB unanchored body
window); when the anchor is inside a fenced code block, the window retains its
opening fence and may extend up to 64 KiB. A synthetic worker measurement
rendered a 64,329-byte full body in 18 ms and its 4,841-byte anchor window in
2 ms (single local run; not a benchmark). Raw Markdown reported in real history
remains undiagnosed. Regression coverage includes long and multiple blocks,
anchor selection, metadata omission, width changes, and the retained resize
worker request. Focused tests and full validation are in progress.

## #215 post-commit data-safety owner scope

The owner narrows the gate to retained path/originals/provenance, committed
reasoning epoch, complete adoption and usable subsequent automatic or manual
compaction. No journal is adopted. Per-instance cfg(test) checkpoints inject
actual token cancellation after COMMIT and before the next stage, independent
storage error propagation, and target remeasurement failure. A separate case
rejects the production cleanup DELETE after a synthetic non-storage boundary
error. All four automatic boundaries are covered. Ordinary builds have no hooks.
On macOS through rust-slot, all sixteen boundary cases (four matrix tests), the
unchanged sixteen proactive integration regressions, cargo check with locked
tests, formatting and strict all-target Clippy pass. This includes normal Control
ContextEdit queue/boundary/downstream completion after owner reopen and validated
interruption-only suffix/revision accounting. Exact-tip native CI is pending.
Best-effort diagnostics are follow-up work, not a promise of successful writes
to failing storage. No production inconsistency was exposed in this synthetic
sample, and no production recovery fix or journal is claimed.
## #224 Stage 1 observability (landed)

Stage 1 landed on main at ab1a7197f7981875b9bbe9939964cf96efb15b75, with
independent review and successful exact-tip default and all-OS CI. Connection
waiting (stage 2) is separate; budgeted summary retries and parallel summary
requests (stage 3) are described below.

## #224 stage 2 connection-scoped waiting (in progress)

The owner-adopted per-profile FIFO cooldown is implemented across conversation,
summary, embedding and model-catalog requests. Waiters are bounded and removed
on cancellation; a completed non-429 probe releases the cooldown, and feedback
is fenced so stale completions cannot clear newer 429s. Actual admission waits are
recorded in existing attempt and summary observations. The state is in memory,
not shared across configured profiles, and is forgotten on restart. Each index
claim and selected search space is revalidated after waiting. Stage 3 summary
retry and parallel summary requests are described below.

Synthetic macOS focused checks pass for shared and isolated profiles, FIFO and
cancellation, long waits, no-send embedding/source fences, summary wait and
selection changes, proactive post-spill cancellation, #76/#188 regressions and
#215 fault cases. Independent review, exact-tip native CI and integration handoff
remain pending; no live-provider behavior is claimed.

## #224 stage 3 summary retry and parallel summary requests (in progress)

Summary map and reduce requests retry 429 and transient failures inside the
existing request budgets through the stage-2 gate (shared classifier in
`model::retry_class`; usage limits never retried; cached parts never
re-requested). The uncached map requests of one summary, and the batches of one
reduce round, are launched together with no concurrency counter; results return
in original order. Adaptive concurrency was dropped. Synthetic focused tests
cover retry, budget, usage limit, ordering, gate waiting, interleaving and
cancellation. Measurement (fake provider, fixed 100 ms per request, macOS
arm64 debug, synthetic 895 s shape, 11 requests in both modes, three runs):
serial 1352/1343/1365 ms, parallel 336/337/338 ms. This says nothing about a
real provider. The measurement test and its test-only serial switch were
removed after these numbers were recorded; the figures are not reproducible
from the tree. Review follow-ups applied on `issue224-stage3-v2` (rebased on
origin/main 46ce2f06, migration 29): single budget check, reduce failures
carry the same hint as maps, committed tests for a fatal failure with a
sibling in flight and for split ordering, design text states which failures
cancel in-flight requests. Resume point: exact-tip default and all-OS CI, then
integration; no live-provider behavior is claimed.

## #246 One-key rewind (in progress)

`r` on a selected request in the history focus, and `/rewind`, now read the owner's
facts with `thread rewind --dry-run` (the real rewind in a rolled-back savepoint;
adds `removed` nodes/turns) and show a confirmation (removed range; shell executions
after the request, file changes not undone, child conversations, pending replies;
undoable as a branch). Y rewinds, N/Esc writes nothing. Afterwards the footer notice
offers Alt+U, which opens the removed branch. Tests: dry run writes nothing and
reports the real rewind's facts, key dispatch and conflicts, confirmation text in
both languages across terminal width policies and 100/60/40/28 columns, cancel, undo.
Decision D-246-1 (review fixes applied: undo offer expiry, empty-draft check, late-result handling, attachment and late-arrival lines in the confirmation, wider no-write dump). Resume point: exact-tip default and all-OS CI, then integration.
Not claimed: a real terminal run (macOS Option-as-Meta for Alt+U is unverified).

## #266 Configuration read and write

`config.get`, `config.set` and the CLI `config get`, `config set` are implemented through the owner:
`src/config_edit.rs`, `src/control/config_ops.rs`, new dependency `toml_edit` (D-266). No field is hot-applied;
every changed field reports that it needs a restart. There is no
standalone edit path and no TUI form. Independent review fixes are on `issue-266/config-rw-2`. Resume point: exact-tip default and all-OS CI, then integration. The #265
`config.get` item is covered by this.

## #269 Connection setup, stages A and B

Implemented through the owner: `credentials.set`, `credentials.clear`, `connection.test` and the CLI `credentials set|clear`,
`connection test`; `config.get` gains `credential_source` and `credentials_file`. Stored keys live in
`credentials.toml` beside `config.toml` (`src/credential_store.rs`, `src/control/credential_ops.rs`); the lookup is in
`Connection::credentials_with` and `HttpModelClient::headers`. No schema change, migration, table, worker, event, queue
or dependency (D-269). A key stored now applies to the next request; a new or changed connection still needs an owner
restart. Stage C (applying `connections` without a restart) is investigated and planned in D-269, not implemented.
Branch `issue-269/connection-setup-4` (rebased on origin/main after #243 E3; `api_key_header` no longer needs `api_key_env`; review fixes applied); not pushed to main, no PR. Resume point: exact-tip default and all-OS CI, then
integration.
Not claimed: Windows behaviour (permissions, `ReplaceFileW` on `credentials.toml`), a real terminal refusing a typed
key, a real provider, IPC client use.

## History execution descriptions

History execution links expose an optional TUI-formatted shell description to
`history list` and `history window`; existing command and execution fields are
unchanged.
## #269 stage C: live connections (in progress, 2026-11-07)

Adds atomic generations to the existing shared HTTP registry, retains in-flight clients and startup embedding
identity, and adopts ordinary connections/defaults under `config_write` after durable file replacement. TUI uses
registry snapshots; missing Run connections use `config_invalid` recovery. No worker/table/queue additions.
Tests and final-tip CI are pending; this entry supersedes the historical A+B-only stage-C-not-implemented status
only after validation reported in acceptance. Client-visible response changes are specified in the protocol design.

### #269 stage C focused checks (2026-11-07)

The nine live-connection regressions and existing config-edit (31) / credential (21) suites passed on macOS at
`366bda0d76`; counts overlap in one credential regression. See acceptance for commands and scope. A+B has now landed
at `69b2af9227`; stage C will be rebased under a new branch name and checked at its final tip. CI/landing is not yet
claimed by this progress entry.

### #269 stage C W8 follow-up (2026-11-07)

Review identified mixed connection generations across a Run. The follow-up pins its start-time generation through
admission, tool continuations, retry and automatic summaries; TUI current-generation threshold/model regressions are
added. Focused local checks and exact-tip CI are pending. Earlier successful stage C CI did not establish this case.

### #269 W8 follow-up focused validation (2026-11-08 JST)

Run-pinned admission/body/summary/retry and TUI model/threshold regressions passed (6 lib + 8 integration), along
with 21 proactive fault and 11 model-picker cases, check-tests, strict clippy and language audit. See acceptance for
fixture corrections and shared-target evidence limits. Exact-tip normal and all-OS CI remain the handoff gate.

## #259 remove small non-boundary restrictions (in progress, branch issue-259/remove-constraints)

Removed caller/recipient-based guards in reply/cancel, the self-target `--expect-reply` gate, and the new-parent send refusal for a still-owned live subordinate Run (ownership remains unchanged). Rewind now allows definitely unadmitted queued input but keeps the live-Run and unknown-admission safety guards. Removed configurable strict unknown-shell-key rejection; unknown keys are ignored with bounded warnings, while duplicate and malformed arguments remain rejected. `exec` input now shares the CLI 8 MiB stdin frame bound instead of 128 KiB. Focused checks pending.
## Storage status capacity thresholds (#265; branch issue-265/storage-threshold-read)

`storage.status` now reports configured logical capacity `warning_bytes` and
`limit_bytes` alongside the existing measured bytes and threshold booleans. These
two scalar values let external clients display the capacity meter without a DB
scan. Focused integration regression passed. The read-only language inventory
scanned 416 files; it reports 16 pre-existing pending literals in unrelated
files (the fail-on-pending gate remains red). Full test type-check and default/all-OS
CI are pending. Per-Thread storage and usage-by-model remain outside this bounded
change.
### #267 bounded index reclamation takeover

W2's uncommitted reclaim work was inspected and selectively reused in a new owned task worktree. The revised design
separates the durable `removing` decision from existing maintenance reclamation and avoids an epoch table. Bounded
float/int8, reopen/resume, rollback and indexed-lookup regressions are being validated. No passing CI is claimed yet.

## #262 — human decision requests

Implementation is being developed against schema 34. It reuses the pending reply receipt, with `to_human=true` in `message.ask` acceptance and the saved receipt. There is no new table, migration, worker or queue. The client wire read is `thread.get` → `awaiting_replies` (per Thread, bounded at 128), with `recipient_kind`, `recipient_thread_id`, `excerpt`, `created_at`, `elapsed_ms`, `delivery_status` and `reminded`; answer via `message.reply`. `events.wait --thread` is the change hint. Focused verification: frontend inbox 10 tests; summary 5; reply lifecycle 9; localized detail 1. The archived-question regression was added and reply tests pass. The final reply suite (including archived Thread ask), `cargo check --tests`, and TUI region test pass. Remaining: final acceptance sweep, rebase, and CI.

### #270 common instruction files

Implementing explicit `extra_instructions`, bounded fail-closed observation in the existing file lane, next-Turn
snapshot/live config adoption and source inspection. Focused fixtures cover ordered prefixes, captured-body reuse,
file bounds and live edits across a tool continuation. Full validation and CI evidence are pending; no green claim.

#270 focused six regressions and the full local standard check pass. The remaining handoff gate is the pushed tip's
normal and all-OS CI. Explicit common files use existing snapshot/file-worker/config adoption paths; no schema added.

#260 continuation investigates the historical load-sensitive integration cases from main `aee6ab96`. A remaining
slow-DB fixture liveness race is replaced by a committed-byte/explicit-EOF handshake. Focused checks are pending;
recent unrelated migration/schema failures are kept separate from load evidence.

## #273 branch-relative usage and kind (in progress)

Adds `usage get --since-node NODE`, resolving one selected-path node timestamp to the existing inclusive time lower bound; it is mutually exclusive with `--since`. Grouped reads resolve to that Thread instead of the all-Thread default. Aggregate candidate and statement plan are unchanged. `thread.branches` reports persisted `fork`/`rewind`; old unrecorded branches report `unknown`. Nullable branch_kind migration 37. Focused query-plan/step-count, provenance, migration and request-path regressions pass on the current worktree, as does `cargo check --locked --tests`. The exported protocol schema regression also passes. The post-rebase `cargo check --locked --tests` and all focused regressions pass, including migration 37 after main migration 36 and exported schema. Format, test-layout and normal language audit pass; exact-tip CI remains pending. Protocol, CLI reference, and Agent Guide updated.

## Post-snapshot main ledger

The following handoffs arrived in the six commits between the original docs branch base and `482e7ead`. They are retained for provenance only; their point-in-time statuses are not current.

## No stop/retry authority check (#256; on branch issue-256/retry-authority, CI pending)

`authorize_owned_run` and all its uses are removed: any caller may stop or retry any
Run and write/EOF/stop any shell. Ownership still drives notices and the stop cascade.
Tests: `tests/control_db.rs` (non-owner stop with receipt origin, retry race, replay),
`tests/runtime.rs` (real shell CLI stops another Run). Docs: thread-organization,
guides, decisions. Resume: CI on the branch tip, then owner review.
## Confirmation staleness removed (#257; on branch issue-257/confirm-staleness, CI pending)

Other Threads' Changed events no longer invalidate an open delete/index confirmation; the stale
variants, `ConfirmationSourcesChanged` and `confirmation_revision` are gone, `accepted_*` is kept and
not cleared on Changed. Queued-input cancel (`/queue` D/A) takes effect without Y. Owner marker and
live-Run refusal unchanged and now covered by a UI refusal test. Docs: TUI guide, thread-browser
design, effective spec, decisions, acceptance. Agent Guide unaffected (TUI-only; the model CLI
`message cancel` is unchanged). Resume: check CI on the branch tip; TUI was not driven by hand.
## Never-ending background shell (#255; on branch issue-255/stuck-shell, CI pending)

Reproduced on a temporary data dir with a loopback mock provider (test
`never_ending_background_shell_keeps_run_live_is_named_everywhere_and_is_reclaimed_by_run_stop`):
a Turn starts `until false; do sleep 1; done` with `background:true` and ends. The Run stays `live`
as documented, and `run get`, `thread get`, `status`, `shell list` and Run stop already name or
reclaim the shell. The one gap: a parent's `wait thread_settled` that timed out said only "targets
continue". It now adds `snapshot.conditions[].owned_shells` (execution ID, Run, elapsed ms; at most 16;
omitted when empty) from saved state. No new mechanism, glyph or automatic stop. The TUI owned-work
panel already showed the row, state and elapsed time; a paint test now pins that. Agent Guide, shell,
CLI reference and delegation guides updated. Details and the by-surface table: acceptance.md. Resume:
CI on the exact tip, all OSes.
## Automatic indexing kinds (#254; branch issue-254/index-targets-2)

New `[indexing] auto_kinds` (default `["user","summary","assistant_response"]`; words `user`, `summary`,
`assistant_response`, `tool_result`, `spill`, `event`; restart to change; reported by
`index status` and `config check`). Only listed kinds are registered when finalized;
summaries are now registered automatically (they never were before); tool results and
event notices no longer are by default. `index preview|backfill|rebuild` take repeatable
`--kind` (or `all`) to add kinds for `--thread` / `--scope all` selections (rejected with only
`--source` or no selection; `--source` is never filtered; `status` and `retry` take no
`--kind`). The TUI has the same: `/index all kinds all`, `/index thread kinds tool_result`, and a
"kinds" form field. Results carry `kinds`, `excluded_sources` and, for `--scope all`,
`indexed_outside_selection`: a full `rebuild --scope all` without `--kind` is refused when the
active space holds other kinds (they would be dropped on activation). The TUI coverage view
follows the same kind selection. Search `scope_status` lists `auto_kinds` /
`kinds_not_auto_indexed` and says keyword search covers every kind; the Agent Guide covers
`shell list --command-contains`, `next_cursor` meaning and a pagination loop. No schema, table,
queue or worker change; existing vectors and already-queued jobs are untouched. Measurements:
docs/validation/acceptance.md. CI results are the Actions runs on the branch tip. Resume:
owner review; the owner decides when to restart with the new default and whether to backfill
anything. After #253 lands, regenerate `scripts/dev/language-classifications.json` on rebase.
## Thread re-parenting (#222 stage 2; on branch issue-222/reparent, CI pending)

`thread set --parent ID|''` (wire `thread.set.parent_id`, F8 `親会話`) moves a Thread with its subtree
under another live Thread or detaches it. No schema change. Cycle check by a bounded ancestor
walk (1,024 steps) in the write transaction; live Runs keep their owner (no ownership transfer);
`changed_threads` is the moved Thread, old parent and new parent; `updated_at` is untouched; a
`thread_parent` context entry is recorded; the result carries `parent_change`. Docs: cli-reference,
tui, thread-browser, protocol, delegation (ownership wording), agent-guide, thread-organization
"Stage 2 as implemented"; decision D-222-2. Stage 2 is on main (0352bdb3e6). Pin was dropped by the user.

## Thread tags and cwd filter (#222 stage 3; on branch issue-222/tags-4, CI on the branch tip)

Migration 34 (`0034_thread_tags`; 33 is #253) adds `thread_tag(thread_id, tag)` with the `(tag, thread_id)` index and the partial
index `threads_cwd_updated`. New operations `thread.tag` / `shellboy thread tag --thread ID... --add TAG... --remove TAG...`
(up to 200 IDs, 64 tags each way, 64 tags per Thread) and `thread.tags` (distinct names, paged), `thread list --tag TAG...` (AND)
and `--cwd PATH` (lexically cleaned, absolute), and `tags` in `thread list` / `thread get` items. Tags change only `thread_tag` and `revision`
(`updated_at` untouched), are not inherited and end with their Thread. TUI: operation palette forms only; no browser filter, no new
glyph. Docs: cli-reference, protocol, cli, effective-spec, agent-guide, thread-browser, thread-organization "Stage 3 as
implemented", decision D-222-3, acceptance, publication (checker defaults to schema 34). Not done: tag rename/merge, OR filter,
counts, tags on browser/Watch rows. `thread cwds` lists the distinct saved cwds (archived Threads included, deleted not). The user chose to
leave the TUI browser filter for later; stage 3 is done. Resume point: all-OS CI on the final SHA, then owner review; the
release draft (`release-v0.10.0-draft.md`) does not list migrations 33-34 or stages 2-3 yet.
## Int8 index conversion (#253; on branch issue-253/int8-index-2, CI pending)
## Int8 index conversion (#253; on branch issue-253/int8-index-4, CI pending)

`shellboy index shrink [--dry-run|--cancel]` (`index.shrink`) converts the active float32 space to a new int8 space without any API call, through the existing candidate lifecycle and index workers (`src/index/shrink.rs`, durable record `index.shrink.<space>`). Migration 33: nullable `index_space.int8_scale`, logical bytes by element size, index `chunks_job`. New embeddings and queries in that space use the saved scale and saturate at ±127. Shrink never deletes; old spaces with vectors, after a conversion or a rebuild, stay until `index remove --space ID`, and maintenance and `storage collect` take only discarded int8 candidates and empty spaces; a replaced rebuild candidate is kept as `partial` and cannot be selected. `index shrink --revert` switches back. Measurements: 1/4 scan bytes, 98.77% top-10 agreement on real vectors with chunks as proxy queries. The user's real database was read only (`mode=ro`) and not converted; the conversion there is the user's decision. Migration number may need renumbering if #222 stage 2 lands first. Not done: `/index` screen key, cold-cache timing, real-query quality. Resume: exact-tip default and all-OS CI.
## Free-space guard and 50 GiB data limit (#261; on branch issue-261/disk-guard, CI pending)

`limits.data_warning_bytes` / `data_max_bytes` default to 40 / 50 GiB. New `limits.disk_free_min_bytes`
(default 5 GiB, positive; no relation to the data limits) holds new work in the same gate
(`require_capacity_tx`, now also `require_capacity_with(db, config, free)`) when the volume holding
`shellboy.db` has less free space: `storage_limit` with `details.reason = disk_free_low`
(`logical_limit` for the data limit; the logical limit wins when both apply). The free value is read
from the OS on every call (`src/gc/disk.rs`), no cache, no worker/queue. Unknown free space never
holds. `storage status` adds `disk_free_min_bytes` and `disk_free_state` (`ok|warning|held|unknown`,
warning below 2x the minimum); the TUI storage view carries the same as `physical_observation.sample.disk_guard`
(no new glyph). Stop, terminal records, observation, GC and `storage collect` stay un-gated. `index shrink` also refuses (`low_disk`) and fails alone on a short disk. Index worker: `disk_free_low` saves no pause and keeps the queue (claims deferred, 30 s re-check); only the logical limit pauses. Not
stopped: commands a model's shell already runs. `src/control/driver.rs:1` comment fixed. Tests:
`gc::disk::tests::*`, `low_disk_holds_the_turn_and_explicit_retry_resumes_after_space_returns`,
`disk_free_minimum_defaults_and_old_data_limits_still_load`. Cost and checks are in
docs/validation/acceptance.md. Resume: exact-tip default and all-OS CI.

## Chat follows by change hints (#243 stage C; on branch issue-243/chat-events, CI pending)

`src/chat_client.rs` no longer polls once a second: it takes an `events.wait` baseline cursor before
each send, reads Turn/Run/`shell list` facts, then holds one `events.wait --thread` (30 s max, cut to
the `--timeout-ms` deadline) and reads again after every result including `timeout` (safety net: a missing hint costs at most one
30 s window); `more` is drained. No core change, no new operation, no fallback for an owner without `events.wait`
(same-release rule; pre-1.0 policy), no reconnect after owner loss (exit 6 as before). A closed
Ctrl+C channel no longer spins the loop. Tests: `chat_idle_follow_holds_one_events_wait_and_reads_nothing`,
`chat_resync_required_rereads_and_follows_to_the_end`, `chat_state_change_without_a_hint_is_found_after_a_timeout` and the existing `chat_*` suite. Measured numbers
are in docs/validation/acceptance.md. Agent Guide: only the chat sentence changed (models do not
use chat). Resume: exact-tip default and all-OS CI.

## Live model text on `events.wait` (#243 E3 plan A; on branch issue-243/text-deltas-3)

`events.wait` / `shellboy events wait --text` can return unsaved model text in `live_text` with the same
cursor as change hints. In-memory and lossy, with explicit `gap`; held in `ChangeClock`, limited to 64 KiB counted per
attempt and 16 attempts (not a memory bound; see acceptance.md), freed by a guard when the attempt's stream ends. No worker, queue, table or
dependency. Deltas use a separate `text_changed` Notify and `events.wait` completions skip the `changed` notify until
admission closes, so `wait` loops and plain polls are not woken. Past 16 attempts newcomers wait; incumbents keep their previews. Design:
events-and-external-protocol.md 2.5; decisions D-243-2; facts in acceptance.md. Not done: plan B, `status --memory`
reporting, and the IPC client itself. The two flawed landed tests found while validating this (`stopping_run_is_announced`,
`chat_resync_required_rereads_and_follows_to_the_end`) were fixed and shipped separately in v0.10.0; see D-243-3. Other load failures listed in
acceptance.md are out of scope and left to be filed. Resume point: CI on the branch tip, then owner review.

## Unit-length embeddings (#250; on branch issue-250/normalize-embeddings, CI pending)

All provider embeddings are normalized to unit L2 length in the model HTTP client before storage or comparison. Synthetic-vector tests only; no real API. Docs: search design, history guide, agent guide, decisions. Resume: check CI on the branch tip.
## Thread archive (#222 stage 1; on branch issue-222/archive-r2, CI pending)

Migration 32 adds nullable `thread.archived_at` and the partial list indexes
`threads_visible_updated` / `threads_archived_updated`. New operations
`thread.archive` / `thread.unarchive` (up to 200 explicit IDs, `--descendants`
capped at 256 Threads in all, no filter-driven bulk write), `thread list
--archived exclude|include|only` (cursors bound to the mode), `archived_at` in
summaries and `thread get`. Archive is metadata only: `updated_at` is untouched,
a live Run does not block it, and a new Run clears it (`thread_unarchived` context
entry). TUI: Ctrl+A archives the selected conversation with its descendants (or
unarchives in the archived list), Ctrl+G toggles the archived list; the archived
state is shown with words. Design: thread-organization.md "Stage 1 as
implemented"; decisions D-222-1. Stages 2-4 (re-parent, tags, pin) are not started.
Known: Ctrl+A on a subtree of 129-256 conversations overflows the browser's 128-entry
changed-ID set (`src/frontend/browser.rs`), so the list resyncs with a "change could not be
retained" notice; the list is correct, only the notice is misleading. The key choice (Ctrl+A,
Ctrl+G) goes back to the user (D-222-1 follow-up). Resume point: CI on the final SHA, then owner review.
## Change hints `events.wait` (#243 stage B; on branch issue-243/events-wait, CI pending)
## Change hints `events.wait` (#243 stage B; on branch issue-243/events-wait-2, review fixes applied, CI pending)

`Control` keeps an in-memory, bounded (4096 Threads) change clock advanced from
`Control::changed`; `events.wait` / `shellboy events wait` long-polls it (receipt-free, no
DB access, ordinary request slot, models allowed). Cursor = owner instance id + sequence;
other instance or a cursor below the eviction floor returns `resync_required`. Tests:
`src/control/change_clock.rs` units and `tests/events_wait.rs` (ordering, merging, paging,
resume, resync after restart, timeout, disconnect/shutdown, one test per mutation family).
Missing `changed()` found and fixed: queued/held `message.send`, `thread.prune`, `attachment.add` (not live), the post-`next()` commit in the driver (review F1), `run.stop` stopping.
Not done: protocol 3/capabilities (A2), schema (D), live text
deltas (E3, user wants them in Web M1, plan A first). See D-243-1.
## Repeated rejected closed summary (#248; on branch issue-248/repeat-gate, CI pending)
## Repeated rejected summaries (#248; on branch issue-248/repeat-gate-r3, CI pending)

A failed (not cancelled) closed or active summary stage is blocked for the rest of the
Turn under unknown coverage, held Run-locally in `ProactiveBudget` (D-248-1). Visible as
`skipped: blocked_by_earlier_rejection` in `compact list`. Open: finding 2a (over-limit
cached reduce output), known-coverage repeats and empty no-safe-reduction passes (follow-up
issues). Resume: land after CI; #248 stays open until the follow-ups are split out.

## Repeated rejected summaries (#248; on branch issue-248/repeat-gate-r2, CI pending)

Guard remembers deterministic closed and active summary rejections per Turn under unknown
coverage and keeps them through active-only adoptions (D-248-1), with an integration
regression test and a guard unit test. Open: 2a (over-limit cached reduce
output, no code change) is reported in the validation record. Resume: land after CI.

## External RPC contract and schema export (#244 A1/A2/D; branch issue-244/rpc-contract-a2d)

Main contains A1 typed pre-execution rejection and #243 B/C/E3 plan A. This
branch implements the adopted A2 protocol-3 handshake/capability policy, strict
request versus tolerant result records, and D's generated command/result schema
with exact drift test. Dynamic JSON results stay opaque; `events.wait` is not in
the schema map. Focused checks and CI evidence are tracked in the validation
ledger; no completion claim until both CI workflows pass.

## Documentation-only CI skip (#245; on branch issue-245/docs-only-ci, not yet landed)

`reuse` emits `docs_only`; documentation-only main pushes skip the three-OS
cargo checks and run `docs-checks` (language audit and the two document Python
tests). `docs/guides/` (embedded by Rust) always forces the full run. Decision
unit-tested; branch workflow_dispatch proves parsing and the full path. The
skip on a real main push is not yet observed. Details: setup.md.
## Startup app_meta range scans (#219; on branch issue-219/app-meta-range, CI pending)

Startup interrupted-work recovery (`src/app.rs`) used `key LIKE 'compact.pending.%' OR
key LIKE 'compact.inflight.%'` (SELECT and DELETE) and `key LIKE 'wait.pending.%'`
(DELETE). LIKE cannot use the `app_meta` primary key, so each was a full scan of the
summary.part.* / index.* rows. They are now primary-key ranges (`key>='p.' AND key<'p/'`).
Measured on the user's v0.9.0 startup: interrupted_work 1,207 ms, of which 660 ms was
that one SELECT/DELETE pair (49,730 fullscan steps); the after-fix time is not measured
here (unit test checks plan and result equality only). Other LIKE uses on app_meta are
not on the startup path and were left unchanged.

## Branch view (#237; on branch issue-237/branch-view, CI pending)

Branches are Threads (no tables, no migration). `shellboy thread branches [--thread T]
[--limit N] [--cursor C]` (wire `thread.branches`, OperationId `ThreadBranches`, F8
`会話 | 分岐の木`) is a read-only, paged tree of T's family with divergence node, tip
last request, time, size (`path_nodes`; `bytes` null), state, running and
pruned flags. TUI: the inline marker `↳ p/n ⋯ current|branch "excerpt"` after the node
where branches diverge (history item selected: left/right preview, Enter opens), and
the `/branches` panel (`ui/branches.rs`: Enter open, F fork, P prune form, N more).
Bounds: 256 Threads per family, 32 ancestors, 200 items per page, 256 rows to find a
last request, 160-character excerpts, markers on pages of at most 128 nodes. Only
existing glyphs are used (`◉ ↳ ⋯ ├─ └─ │` and their fallbacks). Tests:
`src/history/branches/tests.rs`, `src/ui/branches/tests.rs`,
`ui::history_interaction` branch tests, `tests/thread_branches.rs`. Decision:
D-237-1. Not done: compare, markers on live-streamed tail nodes (they appear on the
next page read), live refresh of an open panel (reopen to read again). Resume point:
exact-tip default and all-OS CI.

## Interactive chat client (#242; on branch issue-242/chat, not yet landed)

`shellboy chat [--thread T] [--until turn-end|run-end|reply] [--timeout-ms N] [--json]`
(`src/chat_client.rs`) is a thin client over existing owner RPCs: no table, event, worker or
queue. One line is one message (trailing backslash continues; `/exit`/EOF leaves); progress comes
from polling Turn/Run state and the Turn's `shell list` rows; the end message prints as plain text.
Ctrl+C = `run stop` of the followed Run (TUI Ctrl+C), second leaves. Exit codes 0/2/4/5/6 as exec.
One wire addition: optional `human` on `message.send` (default false) so a terminal stdin records
`sender.kind = human` like the TUI; piped stdin records `external_cli`; model Origin always wins.
Tests (tests/exec_client.rs `chat_*`): piped JSON session with tool progress and multi-line input,
terminal sender human plus plain output, Ctrl+C stop and prompt exit, timeout 5, run-end and
failed-Turn exit 4, no-owner exit 6. Not tested: `--until reply` end to end (needs a model
shell calling `message reply`), a real terminal and real SIGINT. Resume point: exact-tip default
and all-OS CI.


## Storage vacuum (#238; landed on main 16f39d38, default and all-OS CI passed)

`shellboy storage vacuum [--dry-run]` (standalone, `src/storage/vacuum.rs`): owner.lock
required (refused with `invalid_state` while an owner runs), conversation DB only
(`rag` store untouched), reports freelist x page_size, file/WAL sizes and the free
space needed (temp copy + WAL frames + shm, basis in the output), refuses with `storage_limit`
when short, then checkpoint(TRUNCATE) -> VACUUM -> checkpoint -> quick_check and
before/after sizes. No schema, setting or table change. In-place VACUUM keeps the
file inode, a reader holding the WAL is detected (refused before, error after), so docs-and-rag history references stay valid (unix test). Tests: five unit
tests in `vacuum.rs` and `cli_process::storage_vacuum_cli_*`. Resume point:
exact-tip default and all-OS CI.
## Search speed (#240; landed on main 8b5fc238, default and all-OS CI passed)

Two measured fixes: `searchable` checks the live root first and falls back to the
full rule only when false; `ranked_hits` does one vec0 scan of `min(count, 4096)`
and replays the former k doubling stages over the ordered rows, building hit
provenance only for returned nodes. Tests: `two_stage_searchable_equals_full_rule_on_synthetic_graphs`
and `single_scan_equals_doubling_rescans`. Before/after on the owner-DB copy is
in the #240 comment. Not done: `DELETED_OWNER` cost when roots are false
(follow-up issue); eligibility/witness steps (low share).

## Thread rewind (#236; in progress on branch issue-236/thread-rewind)

`shellboy thread rewind [--thread T] --node NODE` (wire `thread.rewind`, OperationId
`ThreadRewind`, TUI `/rewind [USER_NODE_ID]` = just before that request). Branches
are Threads: the old full path becomes a child via `fork_thread`, T keeps ID and
title and gets `select_path` of the prefix; no table or migration. Refused while T
has a live Run or queued messages (so a model cannot rewind the Thread it runs in),
at an unfinished tool group, or above 200,000 path nodes. Into a summarized range
while originals exist; pruned/reclaimed ranges fail as target_unavailable.
Attachment selections of removed messages are deleted. Result lists shell executions
and child Threads after NODE (count + 20). Cost measured in decisions D-236-1.
Tests: `tests/thread_rewind.rs`. Resume point: exact-tip default and all-OS CI.

## Thread prune (#235; landed on main 90c388ad, default and all-OS CI passed)

`shellboy thread prune [--thread T] --before NODE [--dry-run]` (wire `thread.prune`,
OperationId `ThreadPrune`) releases a Thread's hold on the originals of adopted
summaries and spills (nested included) before NODE. No schema change: it sets
`replacement.state='pruned'`, bumps `root_revision`, enqueues a history `gc_job` and
marks the same maintenance work thread delete marks. Reachability: pruned
replacements are skipped in the GC provenance lookup, the sweep revalidation and
`searchable`; Turn ownership no longer protects a source of a pruned replacement
the same Thread holds. Replacements held by other live Threads are skipped and
counted; originals on other paths, pins and receipts survive. `history get` of a
released original and `compact --restore` of its summary fail with a pruned /
not-retained error. Tests: `tests/thread_prune.rs` plus a restore-guard unit test.
Resume point: exact-tip default and all-OS CI, then integration.

## macOS-only local test failures (#234; landed on main b278088a, default and all-OS CI passed)

Root cause for both tests: the native-shell guardian (`src/shell/unix_lifeline.rs`)
closed inherited descriptors by walking `0..sysconf(_SC_OPEN_MAX)` on macOS (no
`close_range`). With a raised soft limit (`ulimit -n` 1048576 on the dev machine;
256 on CI) this takes long, so the guardian kept `owner.lock` after an owner kill
(restart: "data directory already has an owner") and shell start was delayed (the
`tui_recovery` merge test). Reproduced by `ulimit -n 256` (pass) vs `1048576`
(fail); env, locale and HOME were not factors. Fix: macOS lists open descriptors
with `proc_pidinfo(PROC_PIDLISTFDS)`; the walk remains the fallback. Unit test
`close_from_closes_open_descriptors_without_walking_the_limit`. Resume point: CI on
the final SHA, then owner review.

## Compaction marker and post-compaction input (#230; landed on main 57421d61, default and all-OS CI passed)

`compact list` adopted summaries carry `post_compaction_input_tokens` and
`post_compaction_attempt_id`, derived at read time with no storage (D-230-1). The
conversation shows one collapsed `⬦` row per adopted summary (auto and manual,
En/Ja) and a `⁂` note after the response that triggered a skipped, failed or
spill-only automatic attempt; see [tui-presentation](../design/tui-presentation.md).
No 10% growth rule exists in the product, so the note states the eligible-content gate
(D-230-2). Not verified on a real terminal or a live provider; synthetic render
and read tests only. Resume point: CI on the final SHA, then owner review.
## Summary parts reader and GC (#232 C1, #233; branch `issue-232/parts-reader`)

Reduce parts now store `sources` (ordered union of inputs) and parts store
`stage`/`round`; the summary node stores `summary_reduce_keys`. The summary-cache
sweep also collects parts whose `sources` is missing, empty or invalid.
`history get --node SUMMARY --parts` reads them (CLI only; the TUI form gained
the matching `parts` field). S2 (fork reuses parent map parts) is tested and
holds. Resume point: CI on the final SHA, then owner review. TUI view is later.
## Summary part size and reduce rounds (#231; implemented, CI passed)

Migration 31 adds nullable `thread.segment_chars` / `thread.reduce_rounds`; the former constants
`SEGMENT_CHARS` (64,000) and `REDUCE_ROUNDS` (4) resolve `[compaction]` -> `connections.<name>`
-> `thread set --segment-chars/--reduce-rounds` -> `compact --summary --segment-chars/--reduce-rounds`
like the #229 threshold (bounds 2,000..=1,000,000 and 1..=16, D-231-1). Results and `compact list`
metrics record the values used; the dry-run echoes them; the Agent Guide documents the
observe/change/re-measure method without target numbers. The upgrade checker now targets schema 31.
Independent review found no code bugs; doc fixes applied. Default and all-OS CI passed on the final tip (run IDs in the hand-off). Resume point: owner review and landing.

## Per-Thread auto-compaction threshold (#229; implemented, CI pending)

Migration 30 adds nullable `thread.auto_compact_at`; `thread set --auto-compact-at N|0|''`
overrides the connection / `[compaction]` threshold per Thread (design:
[compaction](../design/compaction.md)). The upgrade checker now defaults to public v0.8.3 (schema 29)
and target 30. Resume point: CI on the final SHA, then owner review.

## Active-attempt recovery index (#219; implemented, CI pending)

Migration 29 adds the partial `model_attempt_active_recovery` index so startup
`interrupt_previous_attempts` no longer scans every attempt. Measurements and
decision: [acceptance](../validation/acceptance.md), [decisions](decisions.md).
The upgrade checker now defaults to public v0.8.2 (schema 28) and target 29.
Resume point: CI on the final SHA, then owner review.

## Welcome logo (#228)

Empty-thread welcome shows a 39-column ASCII logo with five info rows (version, model, cwd, config, data) when the body is at least 64 columns by 7 rows (inner); otherwise the previous vertical welcome. Resume point: CI on the branch tip, then owner review.

## Automatic compaction attempt record after post-commit failure (#226; implemented, CI pending)

Implemented per the [adopted design](../design/compaction.md#automatic-attempt-receipt):
a provisional `unknown` record in the witness transaction, a fixed-size stage fact
(and the calibrated provisional pending target) inside each stage's adoption
transaction, W2/W4 keeping the facts, the two uncalibrated call sites recorded
and checkpointed, and Thread deletion removing the witness. No new table, key,
worker or migration. Synthetic fault-injection tests and the measured per-stage
cost (210-249 us, debug build) are in the design and in the validation record.
Resume point: CI results for the final SHA, then owner review.

## Partial-spill summary cancellation (#215 review follow-up)

An additive fix on top of the author tip preserves committed spill/source metadata
when a later summary is cancelled. The attempt records adoption, summary rejection
and cancellation, persists the usual guard and pending calibrated target, then
returns the original cancellation error. Deterministic closed- and active-spill
regressions hold the summary HTTP response pending while stopping the Run.
On macOS through `rust-slot`, both cancellation regressions, all 16 proactive
integration cases, `cargo check --locked --tests`, formatting and strict
all-target Clippy pass. Exact-tip default/three-OS CI results are reported
separately on #215; no live provider, installed binary or owner data is used.
Storage-failure/remeasurement recovery is a separate
unverified risk, not claimed fixed by this follow-up.
## History GC budget resumption (#225; in progress)

Adaptive history stages retain oversized indivisible nodes, and an in-memory GC snapshot is visible in the F1 guide. Index deletion remains atomic with tombstoning because retry-fee observations do not filter tombstoned jobs. Retained receipt and TEMP mark cleanups are counted in the F1 snapshot (review HOLD follow-up). Deferred batches regrow after pressure ends, with backoff for failed growth. Focused macOS tests and synthetic sustained writes pass; final-SHA default and all-OS CI results are reported on #225. Resume point: fast-forward main after CI, or address CI failures.

## Startup timing CLI (#212)

Implemented read-only `shellboy startup [--last N]` over bounded owner diagnostics, with no owner startup or new storage/workers. W8 review found the SemVer prerelease comparison defect (`0.7.2-rc.1` to `0.7.2`); a follow-up now uses SemVer ordering and adds RC/final, reverse-direction, and build-metadata regression cases. On macOS via `rust-slot`, formatting, all 15 startup-related unit tests, the synthetic-log CLI integration test, strict all-target Clippy, `cargo check --locked --tests`, test-layout, and diff checks pass. Regression cases cover RC-to-final, reverse direction, and build metadata. Default CI `41756884318` and all-OS CI `41758068617` pass on source-code tip `3b3c2e3d2fbc5bc2a40244abda4ae086ae7ed643`; a later documentation-only validation note is being checked on its own final tip.

## Shell unknown argument policy

Warn is the default; strict rejects individual calls. Argument failures no longer cancel otherwise valid calls in the same group. See [Control design](../design/control.md#shell-argument-policy). Three-OS CI and independent review are pending.
## Nonblocking terminal capability queries (#192, implementation pending)

The adopted target removes `ui.ambiguous_width` and measures on every launch
without delaying the first frame. The capability reader, asynchronous cache
updates, input filtering, config removal, release note and requested fake
terminal tests remain unimplemented. Some glyphs are rendered directly as Unicode
East Asian Neutral rather than ASCII; arbitrary terminal behavior is unverified.


## #194 step 1: "answer" renamed to "end message" (branch `issue-194/step1-end-message`)

Public names only, no behaviour change, no aliases, no migration (internal
column `turn.answer_node_id` keeps its name): Run/Turn details, wait Turn
snapshot, `status` items, interruption context and exec diagnostics now say `end_message_node_id`;
ThreadList/Get say `last_end_message`; `history get --end-message-only`
(`HistoryGetArgs.end_message_only`, cursor scope `history.get.end_message`).
The F6 field label is `終了メッセージnode ID`; the `回答` row label is unchanged.
`message get` keeps `answer_node_id` (and its `回答node ID` label) until step 2.
The `status` item field is shared by all kinds, so message items also say
`end_message_node_id` (the assigned Turn's end message) until step 2 replaces
them with `reply_node_id`. Resume point: step 2 (schema 25 and the reply core).
## Request input byte accounting (#186, branch `issue-186/input-byte-accounting`)

Each conversation attempt saves measured UTF-8 bytes of its sent body by source
(13 categories, exact sum) as `input_bytes` in the attempt manifest; no table,
migration or setting. `usage get --attempt` and ungrouped `usage get`
(`latest_request`) expose it beside provider-reported tokens, and F6 shows it
for each model answer (approved option 3). See
[input byte accounting](../design/input-byte-accounting.md). Rebased onto main
after #180; replay category uses #180's `spill_marker`. Next: 3-OS CI, review.
## Signed reasoning and history edits (#182, branch `issue-182/thinking-edit-guard`)

Every replacement now keeps reasoning before its earliest edited position and
stops reasoning after it (`history::select_path`, epoch plus `app_meta` kept
set). Proactive compaction summarizes earlier Turns first, then the active Turn
as one summary carrying the latest tool round as text (#181's epoch advance and
retained suffix removed). Spill and trims wait for a closed tool loop; overflow
before that uses the active-Turn summary. A documented thinking-binding 400 is
resent once with reasoning dropped and recorded. Design:
[compaction](../design/compaction.md#summary-adoption),
decision D-189. Validation: see acceptance. No paid provider call. Next:
coordinator merge; real Claude behaviour remains unvalidated.

## Final benchmark after #183 (2026-11-03, branch `bench/final-2026-11-03`)

Paid real-model before/after (same day, back to back, release builds, N=1):
main `c090fa79` 42.81% vs `2669c1ba` 79.43% cached/input excluding the first
request; uncached input -55%. Other agents reuse the 2026-11-02 #151 rows (not
re-measured). Fake-model CI resource runs 41552141436 / 41553439861 show no
material change. Report: [bench-report-2026-11-03](../validation/bench-report-2026-11-03.md).
Next: none for #183; further agent re-measurement needs a new approval.
## Nested item-row indentation (#179, rebased on `4a302c9d`; validation pending)
## Nested item-row indentation (#179, rebased on `ee1c1c37`; validation pending)

A shared presentation helper adds two-space hanging indentation to nested body
rows while preserving span styles and viewport widths; below three cells it
omits indentation rather than overflowing. Conversation body/reasoning
hints, opened owned-work notices and captured output, pending-input excerpts, and
management preview bodies use it. Compact queue excerpts remain single-row and
clip to width. Headers, event/tool rows, notices and source-preserving guide
prose keep their existing structure. Bilingual narrow/wide
regressions cover evicted/Details hints, the shared indenter and management
preview. Local cargo checks and exact-tip CI remain pending.
## Reply-expected messages design (#194, awaiting approval)
## Reply-expected messages design (#194, adopted, not implemented)

Branch `issue-194/reply-design`: the design
[reply-expected-messages](../design/reply-expected-messages.md) is adopted with
the user's answers to all 17 questions (Q2, Q11, Q14 individually; the rest as
recommended; option B for the glyph) and the `exec --result
reply|turn-end|run-end` design, including the user's rules that an empty end
message is a successful empty result (exit 0, even with `--schema`) and an
Esc-ended Turn has none
(exit 4). Judgements made without an explicit answer are
marked in the memo and logged in decisions. Documentation only; nothing is
implemented or verified. Resume point: implementation step 1 (rename "answer"
to "end message") on a new branch, then steps 2–6 in order.

## Saved Turn context line (#183, branch `issue-183/append-context`)

The per-request `Shellboy context v1` tail item is now a saved `context` node,
appended at the Turn start, after a mid-Turn setting change and after a
replacement removed it; requests within a Turn are strict appends. Loopback
evidence and checks are in acceptance; 3-OS CI 41545744676 passed on `d71c1e76`.
The approved paid re-measurement (#151 harness, `gpt-6.1-terra`, N=1) gave a
cached/input ratio of 84.34% excluding the first request, against 49.76% on main
`c090fa79`; details in acceptance and on #183. Paid cache-hit re-measurement (#151
conditions) awaits the user's approval.
## Mid-Turn summary design (#181, awaiting review)
## Mid-Turn summary design (#181, implementation on hold)
## Mid-Turn active-Turn summary (#181, branch CI pending)
## Recovery trim keeps Turn inputs (#185, stacked on #181)

Branch `issue-185/keep-turn-inputs`: the overflow-recovery maximum omission now
retains every user message of the active Turn (request and mid-Turn messages)
verbatim, and its notice says so. See
[compaction](../design/compaction.md#limits-and-readback).

## Mid-Turn active-Turn summary (#181, branch CI passed)

Proactive compaction now replaces the oldest eligible run of whole groups inside
a long active Turn with one developer summary instead of the ordinary summary,
keeping the request, later user messages and the latest complete tool group
onward. Adoption starts a new reasoning epoch. See
[compaction](../design/compaction.md#other-path-edits). No
migration or setting. 3-OS CI run 41535174896 passed. Next: merge sequencing with
issue-183/append-context and #180 (coordinator). #182 is separate.
## Revisit as a delivery timing (#187, rebased on fd23d321; CI in acceptance)

Revisit is `message send --deliver complete`: an ordinary message held as a
receipt and released into the receipt path when the Thread's live Run would
complete, or delivered immediately when none is live. It never outlives its
Run: stop, shutdown and recovery wait hand it to the ordinary held-input rules. `--deliver now` replaces
`--now`. The `revisit` commands, `revisit` event kind, per-Run app_meta state,
`limits.revisit_max_per_run`, `revisit_limit_reached` and the Revisit capture
diagnostic are removed. Migration 24 drops the old metadata and adds
`receipt_run_completion`. Validation status is in acceptance.
## F8 action list scrollbar (#176)

The grouped action list uses the shared popup list and scrollbar. Section
headings remain display-only; selection, marker, colors, labels, and input
routing remain unchanged. Synthetic viewport checks and native CI are recorded
in the handoff; physical-terminal behavior remains unverified.
## #177 Tool Row Disclosure and Click Targets

Command and Details previews follow tool-row disclosure. Mouse toggles are limited
to tool and notice rows; user, assistant, and received-response rows remain inert.
The running-work section keeps its independent click behavior. Links and key
handling are unchanged. The branch is rebased onto current main (fd23d321, with
c090fa79 as an ancestor). Formatting and the focused presentation (24), Details
(2), and history-interaction (15) tests pass. The branch is pushed on `issue-177/tool-row-disclosure`. Final-tip GitHub
Actions run `41561161744` succeeded across Windows, macOS, and Ubuntu on the
UI/code/test SHA `499e764407`. This commit only updates the validation record;
no UI code, symbols, or wording change.
## DB worker activity statusbar (#190)

The user approved the right-edge indicator with a strict greater-than-one-second
visibility condition, localized English/Japanese strings and help, and no new
footer row. The implementation uses a separate in-memory snapshot/watch path.
Local formatting, `cargo check --tests` and focused tests pass. Handoff is gated
on a rebase to current `origin/main` and green three-OS CI; record the exact
commit and CI run on #190.

## Paused index consumption (#173)

The consumer deletes paused pending/failed work without provider requests,
replacing #164 admission blocking and persisted cleanup cursors. Scope-all and
Thread-scoped preview/backfill can recover unindexed sources.

## Index-source GC scan (#164, branch CI pending)

`GcService::collect` found deleted/payload-less nodes owning index rows with a
correlated embedding_job scan per node (measured 64-210 s DB jobs on the user's
owner, every other DB job queued behind). Migration 0020 adds `jobs_source` and
the partial `nodes_index_gc`; the query is unchanged and now seeks only
deleted/payload-less nodes. Plan asserted in `gc::tests`; see acceptance.
## Dead delivery retention (#170, in progress)

History maintenance incrementally removes terminal-Run pending deliveries and
only unreferenced shell completion events. Rebased after #163 onto 72f163d5:
#164 retains schema20 and event retention uses schema21. Fresh-tip checks and
CI are tracked in the handoff; prior CI did not test the restack.
## DB worker lanes and background step budget (#171, design review)
## DB writer occupancy (#171, design revision 2 in review)
## DB writer occupancy (#171, implemented; branch CI pending)

Requester contract and backend safety net per the [storage design](../design/storage.md#db-writer-occupancy-requester-contract-and-backend-safety-net-171):
background DB work only through `BackgroundRequester` units with a declared
bound, one outstanding unit per requester, signal- or deadline-driven
maintenance (no 60 s GC timer, no 30 s paused-index poll), schema22 logical
usage counters (O(1) capacity gate) and the pending-delivery operation index,
`storage status` on a reader connection, foreground/background lanes with
strict alternation, and the conditional step budget with `db_job_budget` /
`db_job_no_progress` diagnostics and no-progress state. Occupancy visibility is
implemented on the #190 branch; heavy foreground jobs (#172) remain separate.
See acceptance.

## Bounded index wake-delay read (#164, branch CI pending)

`read_next_delay` no longer scans queues while the profile (not only the endpoint
family) is paused, walks pending jobs per eligible space through jobs_ready with
a 256-row bound and 1..30 s conservative fallback, and reads bootstrap rows by
byte-exact key range. Focused macOS checks passed; see acceptance.
## DB job timing (#164)

Slow accepted DB jobs now report a bounded call-site identifier, queue wait and
execution time via best-effort diagnostics. No conversation content is logged.
Synthetic checks cover fast and slow jobs, privacy and emission limits; CI and
integration are tracked separately in acceptance.
## Drain while paused (#164, superseded by #173)

The #164 hotfix blocked automatic history admission while paused or while
`auto_history` was false. Its persisted cleanup state discarded pending automatic
jobs, their `index.input.*`, automatic `index.bootstrap.*`, and pending
`index.auto.*` in 128-row/key transactions, and reported
`discarded_auto_pending` in `index status`. #173 replaces that behavior with
paused-consumer discarding and removes that status field. The separate #164
`read_next_delay` fix remains in place. Validation used synthetic temp-DB tests;
real large-backlog behavior was not measured.

## Automatic compaction activity (#165, in progress)

The selected footer uses the existing activity snapshot to distinguish active
proactive compaction from explicit context-edit waits, using the reported trigger
and actual start time. A bounded diagnostic event pair supports timing analysis.
Validation and outstanding physical/CI coverage are recorded in acceptance.

## Attachment MIME and recovery (#158, in progress)

The v0.5.0 and v0.6.0 synthetic loopback reproductions both resend historical
attachments; moving the rejected external file or explicitly excluding it before
retry recovered the v0.6.0 fixture. Content-based MIME classification and
recovery regression coverage use content-based MIME detection. The user approved
and the implementation uses the existing unavailable notice for unknown binary
attachments. Focused macOS checks passed; branch CI and integration are pending.
See acceptance for confirmed checks and untested cases.

## Proactive compaction retries (#153)

A non-adopted proactive attempt no longer disables its entire Run. Retry requires
provider-reported input growth of ceil(auto_at_tokens/10), with all existing
unknown/stale usage checks and ordinary summary protections unchanged. New
synthetic loopback tests cap tool calls at nine and check same-Run adoption after
a rejection, bounded repeated failures, and missing/decreasing/insufficient usage.
Review follow-up records reducing spill-only success even if the small summary is
rejected, retaining summary failure usage and the retry gate. The current Turn's
model prose and reasoning still cannot be summarized by this path; this is a
separate unresolved limitation, not a new design decision. Updated tests and CI
results are recorded separately in acceptance.
See acceptance for evidence and untested cases.

## #152 Status Surfaces And Detail Headings

Application-owned cache percentages, attachment status/failure guidance,
empty-conversation prompts and F6 field-group headings follow UI language. As
requested, the empty input border no longer has an attachment hint; the welcome
hint is retained. User/provider labels and values, attachment identifiers/paths,
copied values and glyph width fallbacks remain unchanged. The UI audit queue is separately enumerable;
its pending count is not a Stage C zero gate. See validation for evidence and
remaining checks.

## Request inspection (#137)

Branch issue-137/request-inspect adds `shellboy thread request`, a standalone
read-only client that rebuilds a Thread's next request or a saved attempt's
request without sending it. Attempt manifests now record the replayed path
witness and cwd. tests/request_inspect.rs checks byte equality with what a
loopback model received and that consecutive tool-loop requests repeat the
previous items except the trailing context line. Used on a copied user database
for the 2026-11-01 cache stall: all consecutive requests of the two affected
Threads were append-only (body sizes matched the saved byte counts), so the
stall is provider-side; see the decision record.
## macOS frontend CI readiness (#138, CI half)

The paired-header/browser fixtures establish a committed title baseline through
real CLI/Changed rather than assuming an initial tick produces CurrentView.
Windows run41342038037 attempt1 exposed that the previous readiness boundary
could wait forever after idle activity stopped polling; its retry passed.
The delayed real-update regression holds the matching committed snapshot until
the browser adopts the title, then releases and verifies selected adoption.
All 16 shared-snapshot/count/no-reload assertions remain unchanged; no timeout
or product behavior changes. Qualification and failure history are tracked in
[frontend stability](../validation/frontend-stability.md). Three consecutive
Windows passes at the same SHA (all-OS dispatches) are required before handoff.
Local checks and exact-SHA CI evidence are reported separately; the earlier
Linux/macOS passes do not qualify the new candidate. W3's separate local-only
investigation is outside this change.
## Resource-usage guide (#116 stage 3)

The English `shellboy/resource-usage` guide publishes stage-1 and stage-2
observations from run 41307629104 with exact measured source, binary hash,
agent versions, runner/date, process/feature differences and reproduction.
It separates the two jobs' runners and startup definitions; it makes no ranking
or real-model claim. The new bundled reference guide retains existing IDs and
requires no owner or API. Source measurements are verified public artifacts,
not new benchmark executions; branch qualification is recorded in acceptance
and the exact-SHA CI handoff. Stage 2 at `4d6f128a` supplied the input; the guide
branch is rebased onto its integrated equivalent on main `3faff898`.

## Schema 18 release-upgrade validation

The synthetic upgrade helper defaults to published v0.5.0/schema 17 and candidate
schema 18, while retaining explicit historical paths. A macOS arm64 run with the
verified public binary and an exact-source candidate passed the 17 -> 18
fixture; native Linux/Windows binary upgrades and future releases remain
untested. See acceptance for evidence; branch CI and independent review precede
integration.

## v0.5.0 published

The reviewer published annotated tag `v0.5.0` at main `02fda155` on 2026-11-01.
Native release builds, assembly and publication passed; candidate installer
checks passed on four OS/shell combinations. Public checksums verify all five
files. The reviewer replaced the installed binary after backing up data.
[Publication](publication.md#v050-publication-2026-11-01) records the runs and
byte comparisons; [acceptance](../validation/acceptance.md#v050-publication-validation)
records the macOS synthetic upgrades and untested public installer/Linux/Windows
upgrade paths.

## Windows CI speed (#136)

Branch issue-136/win-speed: per-test durations in timing results, cached bundled
docs catalogue, one-commit index fixture inserts, and Defender exclusion plus
`TEMP` on the work volume for the Windows job. Windows Tests step, Windows-only
four-thread runs (seconds): before 462/572/655 (docs-test 59-106 s, index test
47-69 s); code fixes alone 546/558/621 (runner variance dominated by build
195-293 s); with runner I/O change 295/322/391 (Clippy 119-139, timing gate
16-19 versus 42-89). Resume point: review; final three-OS run on the final SHA.

## Compaction summary request usage (#133)

Branch issue-133/summary-usage records provider-reported usage (input, cached,
cache_creation, output; unknown stays unknown) of every compaction summary
request in one `app_meta summary.usage.<thread>.<uuid>` record per compaction
(D-020; migration 0018 only extends the GC accounting index). `usage get` adds a
separate `compaction` section (coverage `summary: recorded`); `compact list`
events carry `metrics.summary_usage`. Design in compaction.md, evidence in
acceptance. Resume point: review and integration of that branch.

## Prompt caching hint (#127)

Branch issue-127/cache adds the common cache hint (`dialect::CacheHint`) and
connection `prompt_caching` (default true, opt-out). Messages gets explicit
5-minute `cache_control` on the last tool, the system block and the conversation
tail before the per-request context line (3 of 4 breakpoints; no top-level
automatic caching, see the #127 decision); Responses and Chat send nothing new.
`cache_control` is a reserved Messages `extra_body` key. Saved usage gains
`input_tokens_details.cache_creation_tokens`. Fixture evidence in acceptance;
3-OS CI on the pushed branch and the approved live check (second request
cache_read > 0) remain. Resume point: review and integration of that branch.

## Proactive threshold compaction (#125)

Branch issue-125/proactive adds `[compaction] auto_at_tokens` (default 200,000,
connection override, 0 disables). At the next safe request boundary after a
completed attempt whose provider-reported input tokens reach it, the Driver runs
the argument-free compact; one non-adopted attempt ends proactive tries for the
Run. Records reuse `automatic_trim_attempt` with `reason=proactive_threshold`,
visible in `compact list`. No estimate, table, worker, queue or timer. Design in
compaction.md, D-019 in decisions. Local evidence is recorded in acceptance;
3-OS CI on the pushed branch is the remaining qualification. Resume point:
review and integration of that branch.

## Footer context size (#130)

Branch issue-130/ctxbar shows `↑入力/閾値 ↓出力 キャッシュ%` at the end of the footer's
first row from the saved latest-attempt usage. The existing bounded
`read_context_usage_tx` now also runs inside the current-view snapshot; the
threshold is `auto_at_tokens_for` of the view's connection at render time. No new
query, table, worker or clock redraw. Guide: tui.md "Context size in the footer".
Local unit/render tests only; 3-OS CI on the pushed branch is the remaining check.

## Historical v0.5.0 release preparation
## Compact read-only forecast (#113)

The author branch adds CLI compact --dry-run for default, summary, spill, trim,
omit and maximal, routed to compact.preview on the existing presentation pool.
No receipt, queue, model request, marker/spill write or path adoption is used.
Forecasts reuse canonical pure policy and replay size; generated summary length
is unknown and collection overflow is unavailable coverage, not false success.
Read coverage is bounded to4096 combined nodes,512 Turns,8MiB input text and28
collection statements. Backward indexed ancestry avoids lifetime seed scans.
Registered tests include real held-writer IPC with a counted loopback endpoint.
Current local evidence passes14 unit cases,1 registered IPC case and strict tests
Clippy. Final exact-source standard/native3OS CI remains pending. No real
provider/user data is used, and no full local standard suite is claimed.


## #172: asynchronous receipt pressure (in progress)

The user rejected temporary `storage_limit` on a partial cleanup. Admission now
waits outside the writer for bounded background receipt windows and retries
after each; only an exhausted pass that still lacks capacity returns the
existing error. Concurrent writes restart an exhausted pass. The existing
accepting UI status is retained. On macOS against the pre-landing #171 branch,
`cargo check --tests`, 10 receipt unit tests (one ignored), eight waiting and
fingerprint tests, five run-action tests, six AGENTS/reference tests, one
accepting-footer test, 170 Python tests, test layout, formatting and five
focused integration tests passed, as did two draft and first-send tests and one
attachment-plan test. The exact usage sum and elapsed time remain unbounded.
Rebased onto #171 landing `c090fa799`; the activity migration is 23. Combined
post-rebase Rust, schema-upgrade, footer, GC and focused integration checks
passed on macOS; three-OS CI remains pending. Synthetic write-step
remeasurement against the landed schema 22 is recorded in
[acceptance](../validation/acceptance.md#activity-index-write-cost-after-171-landing-2026-11-03-synthetic).

## v0.5.0 release preparation

Preparation is rebased without conflicts onto main `a3e00bed` with #101, #117,
#120 stage1, #119 extras and #121 context role included. Package/lock version is
0.5.0; notes cover E/F/G, shell labels, headless owners, usage, scrolling reversal
and connection-specific settings. Current configuration guides and source match
the notes; Claude via LiteLLM recommends context_role=user. Stage1 adds no native
Messages/opaque provider-block support. Final branch checks/CI precede handoff.
The broader #41 and unmerged followups are not claimed complete. Candidate
validation is planned in [publication](publication.md#candidate-validation-plan-not-results);
reviewer dispatch and actual publication are separate. Release-artifact builds
and installers have not run. Private macOS0.5.0 binary at source0c9535fe passes
public14 -> 17 and staged synthetic16 -> 17 PTY upgrades, preserving saved data,
ledger/index facts, pending work, usage and RAG3, plus mock exec/clean shutdown.
Nine SQL/WAL unit tests pass. Public v0.4.0 is schema14, not16; staging is labeled
synthetic. Preparation-branch native3OS CI and exact final-candidate upgrade checks
remain pending; maina3e00bed's CI41266782750 attempt1 is green but is not the
preparation branch's qualification. Build/release/tag/install need separate
explicit permission; this task performs no new local Rust build.
## Retained source observation (#108, qualification pending)

Author wiring now extends G's retained detail/current metadata split to relation
and search references, shell pages and completed waits. Uses the existing
inspection admission owner/presentation pool, history observation and exact-ID
raw/lifecycle batches; no new worker/queue/command/schema. Shared metadata budget
is256KiB, <=200 targets and <=4 SQL statements; original query/body/cursor/outcome
remain immutable, refresh never repeats search/raw/wait. G base811852f is retained
in history; current preparation is rebased onto #107 main03bf8570.
Lightweight qualification passes check --tests, retained14/raw3 at sourced225f8ec,
and registered IPC2 at test-only correctionf78663e4. Source/type and test operation
ID failures remain in acceptance. Full standard/native CI are pending on the
pushed branch; #107-main rebase and both-family focused qualification pass.
Refreshed exact-source standard/native3OS CI is still required before handoff.
Reviewer priority requires returning to release preparation when #117 lands.

## G latest-main admission batch

G54e377b is published; native3OS CI41251630243 succeeds: Linux2329/0/34,
macOS2328/0/35 and Windows2191/0/26. Reviewer6550616411 and the user's latest
instruction approve the single G main batch after latest-main standard and
exact-integrated-SHA3OS checks. Mergef96f5a2 includes main4035457 with
#72/#97/#112/#114, without textual conflicts. This merge is not qualified by
54e377b's older results. A fixed-date navigation fixture crossed the normal seven-day GC cutoff in
v32/v33; test-onlyfbf0d5c uses one fresh captured UTC instant without changing
GC, retention, assertions or watchdogs. Its focused verification passes1/0.
Final full-standard/exact-SHA qualification and the authoritative admission
transition are reported on [#41](https://github.com/tya5/shellboy/issues/41).

Known context/latest-compaction lifetime growth and query/catalogue followups
are tracked in #115 by explicit reviewer/user decision; they do not block G and
are not claimed fixed. #107–#109 registration remains a separate coordinator
batch after G main. No new release, install or user-data change is part of G.

## Historical G54e377b qualification before final admission

Production source5ba1cdd passes native standard2326/0/35 (library1350,
integration957, termination12, crash7), Python71, layout95/watchdog, formatting
and strict all-target Clippy. The17 tested Rust file hashes were checked before
splitting design485be1b, header339223e, SQL witnesses5244ebe, retained history
and pending-cursor fix e7e4602, and production P3 collector5ba1cdd.
Test-only7984c0c sends11 existing mutations through public local IPC with exact
origin/operation IDs; the actual F8 suite14/0 and strict all-target Clippy pass.
Synthetic GC/path preparation is still labeled synthetic, not claimed CLI GC.

Native popup-wheel smoke at80x24/140x40 passes Help, catalogue, unsubmitted form
and docs-list structured metadata down/up, retains draft, and keeps synthetic
node count0. Binary9fef9ea6 is unchanged throughout. Earlier failed preflight
v28 incorrectly required a footer hint that disappears for a nonempty composer;
v29 fixes only that driver predicate and preserves all movement assertions.
No real provider/clipboard/user-data use. P6a8bbcf0 remains the source-qualified
original-reader/cache count checkpoint; relevant original-reader/wheel code is
unchanged. No new timing or variance gate is introduced.

The final profile-integrated standard on6c8eeca exits0:2326/0/35, Python71,
layout95/watchdog/fmt/strict all-target Clippy (v30). The G-only65-commit
gitleaks scan throughdeeb2b0 finds0 leaks. Reconciled G1–G11 and per-route
evidence in the current plan; older open paragraphs remain historical.
Latest main1ac2277 (#106 driver retirement/accepted stop) merges cleanly
at8f0ad72. Its announced sequential standard v31 exits0:2328 passed/0 failed/
35 ignored (library1352, integration957, termination12, crash7), Python71,
layout95/watchdog/fmt/strict all-target Clippy. Only development/validation docs
changed after that code freeze; src/scripts/Cargo/workflow diff against8f0ad72
is empty. The independent read-only completion audit found no retained-G product
blocker; it does not replace native checks. G1–G11 local evidence is reconciled.
G review/publication, exact-source3OS and main admission remain open. Offloaded #107–#109 are not G completion gates.
The actual adapter/type handoff is #107 comment6549946520, linked from108/109;
it explicitly distinguishes missing batch APIs and test-only helpers.


## Historical pre-v27 offload checkpoint (superseded by qualification above)

The2026-11-01 user explicitly authorizes independent issues outside #41, with
non-overlapping files/functions, countable completion and G ordering. #107 owns
saved list/status work; #108 owns remaining retained reference/page/wait work;
#109 owns confirmation invalidation and external/native snapshot labels. Each
reserves active G/shared files to the coordinator and requires G main before
module/typed glue/test registration and integrated qualification. Preparation
may be parallel; unregistered modules are not a passing implementation.

G keeps its existing inspectors, in-progress retained HistoryGet/List, reader/SQL
hardening, P3/count and final review/exact-source3OS/main gates. Local agents
prepared header scalar bounds and honest lifecycle/context cost tests in G-owned
files, then stopped editing; their private patches are preserved. Those additions
are not yet compiled. History's previous v25 checks passed domain4/capture2/
cache1/UI15/actual frontend13 (35 total), but strict Clippy found one collapsible
if. The correction, immutable opened-page preservation, readonly initial history
routing and header/query additions are newer unqualified source. No current full
standard or P6 success is inferred from earlier checkpoints. Next: format and
run one announced shared-target pipeline on the combined stable source.


## Historical G native P6 count checkpointa8bbcf0

Four native Unix PTY cases pass at80/140 columns for keyboard/wheel:600 events
per10s,65536 original bytes,219–241 draws, zero warm-reader rebuilds; peak1493
rows/446375 bytes stays within cache bounds. Keyboard UI+draw p95 observations
are8.599/8.777ms versus original36.836/39.427ms; wheel6.132/12.485ms has no
supported original baseline. Durations do not gate acceptance. Private source,
raw terminal/results and hashes remain local; instrumentation restores exactly.
At this checkpoint the shared target/debug/shellboy held private instrumentation.
The later v29 popup smoke uses a rebuilt ordinary binary (hash in acceptance).
Installed binary is untouched. See acceptance for exact source/hash/counts and preflight failure.

P6 is a qualified checkpoint, not all G: remaining saved routes, header/SQL bounds,
shared-consumer P3, all-popup native wheel and review/three-OS/main gates remain.
No new build directory/copy, dependency, product instrumentation or push.


## G latest-main integration78abbf8: qualification running

The G branch now includes origin/mainca317a8 (#88 saved notification links and
#97 exact command-description/source behavior). Both operation-form/help and
notification-reference PTY procedures survive the setup-document conflict;
measurement instructions use the shared target directly rather than executable
copies. Driver, preview reader/streams/tools, conversation insets, serve and OS
signals match main byte-for-byte. Index auto_history guards remain in place.

The announced shared-target `RUST_TEST_THREADS=2 sh scripts/check.sh` exits0:
Python71, layout95/watchdog, formatting and strict all-target Clippy pass; native
Rust2308 passed/0 failed/35 ignored (library1332, integration957, termination12,
crash7; main/three examples0). Evidence: private
issue-41-g-mainca317-standard-v21.log. Rust source78abbf8 remained unchanged
through the check;21342a9 only records documentation. No three-OS claim follows.
Continue the complete G saved-route inventory, header/SQL bounds and P3/P6/native
gates. P6's new private driver preserves historical baseline evidence, uses the
shared target directly, restores temporary instrumentation with hash checks and
replaces superseded latency/bin gates with source/event/frame/cache counts.
Only that driver's syntax/count-policy checks pass so far; no current native P6
result is claimed. No push, main admission, installed binary or user data change.


## G latest-compaction display resource envelope

Source18b2b5f implements design7e87880: canonical compaction capture is shared
with a display-only SQLite value/progress envelope and pre-copy text budget.
An owned limit makes only `last_compaction` unknown with a field witness; other
Thread facts remain live and full CLI readback stays unchanged. The guard
restores connection limits and removes its callback before the shared snapshot
continues. This adds no schema, worker, queue or public API.

Native macOS readback15/0, actual frontend inspection12/0, strict all-target
Clippy and layout95/watchdog checks pass. The source/oversize/aggregate/cleanup
cases include continued queries in the same transaction and real ThreadSet
refresh with an oversized compaction record. An initial synthetic UPDATE omitted
its app_meta key predicate; fixing the fixture preserves all assertions.
These are focused checks, not a new full-standard or three-OS result. G9
indexed-query/header bounds, remaining reactive inventory, P3/P6/native-wheel
and review/admission gates remain open. Latest origin/mainca317a8 has been
fetched but is not yet merged into this checkpoint. No push/install/user data.


## G Thread compaction preparation after readonly capture

Source35f45ce splits canonical compaction readback into raw capture and pure
preparation. Thread inspection now decodes/merges/orders/formats compaction facts
after its readonly snapshot; CLI list uses the same phases. Native readback10/0,
actual frontend inspections12/0 and strict all-target Clippy pass. The held-writer
F8 fixture also retains its nonempty foreign restore result, alongside the
bounded latest-message facts. No new query is used to infer a spill count;
integer/boolean/float/string/overflow cases retain canonical numeric semantics.

Last-compaction source-copy and total SQL-work/query limits still need G9
qualification. This structural result does not establish those bounds or close
the remaining G5/P3/P6/native-wheel/review/3OS/main gates. No migration, push,
installation, release or user-data change.

## G bounded latest Thread message facts

Core raw-read/preparation refactor6280bca and display integrationc3608f0 share
canonical input/answer semantics. Display scalars are capped before copying and
the two payload walks plus sender JSON share64KiB. Unknown excerpts/senders
carry exact limit witnesses while saved body availability/originals remain.
Preparation runs after the readonly snapshot; CLI wrappers keep their unlimited
source/scalar contract. Native domain8/0, actual inspection12/0 and strict
all-target Clippy pass. The real F8 foreign-Thread fixture receives its source
facts while another connection holds an immediate writer transaction. No
additional schema, worker, queue or public API was introduced.

This is not complete Thread/G9 qualification: compaction/header source and total
query bounds remain (compaction preparation was subsequently split above),
together with the remaining G5 retained-page
inventory, P3/P6/native-wheel and eventual review/3OS/main admission. The earlier
full-standard/native-form evidence belongs to its recorded source. No push,
installation, release or user-data change.

## G integration with main805efc9: local standard checkpoint

Merged main's #87 canonical code-copy/contextual help and #102 saved boundary
waits without dropping G's painted popup geometry, lazy readers or live
inspection. Rust source51772d2 passes the native standard2276/0/35, Python70,
layout95, watchdog/fmt and strict all-target Clippy. Details/chooser/help merge
seams have explicit regressions; Run inspection reuses the canonical wait reader
in its shared readonly snapshot. No migration or public operation was added.

A subsequent actual Unix PTY reproduces F1 reaching general help instead of
the operation form's promised ID explanation. Its local follow-up preserves
form-owned F1 and general-help layering elsewhere. Another follow-up removes
the viewing-Thread fallback when a human explicitly clears the ThreadGet target;
reply ownership must not authorize a target. Focused UI449/0/3, actual frontend
inspection11/0 and strict all-target Clippy pass at54dac64; the preceding full standard does not qualify this later
source. Native form/help8x4 and canonical-copy8x4 checks pass against the
fresh shared-target binary18f9a813 (not installed/user data). Manual capture
review then finds misleading common form/help bottom hints. Follow-upcb1d480
uses the catalogue EnterVerb/help context, and strengthens the native bottom-row
assertions. Atcb1d480, UI450/0/3, strict all-target Clippy, Python70 and the
strengthened32-form native matrix now pass; captured read/execute/send/help
hints were inspected. Remaining G5 status/list/history/readback observation,
G9 bounds/query work, native matrix/P3/P6 and review/3OS/main admission remain
open. G is local; no push/release/install or user-data change.

## G saved-inspection composition (local checkpoint, not admission)

The initial twelve saved-target groups now join the existing readonly view
admission instead of repeating whole Control requests. Metadata uses dirty
500ms admission; usage and physical samples retain independent dirty3s cadence.
The UI keeps target/field identity and old observations on failure. A monotonic
visibility revision and one scalar priority-hide slot prevent saturated ordinary
input or a delayed show from reviving a hidden observer. Initial submitted
reads retain their input-acknowledgment contract.

Real frontend/form tests exposed missing attachment-removal, pending-reservation
and managed-GC availability notifications; these now reuse existing committed
signals. IndexService has one separate bounded saved-change permit, independent
of its worker wake. No new public operation, schema, worker or job engine.
Native library1282/0/15 and strict all-target Clippy pass on the combined working
source now committed at5f17374. The first full standard passes Python/layout/
Clippy and library but fails one integration fixture (951 passed/1 failed/17
ignored): it waits for a generic Status instead of the newly correlated expired
detail failure. The corrected exact regression now passes1/0 in native integration. See
acceptance and the G1–G12 ledger for remaining scope.

G5 is not closed: status, generic lists and retained history/readback mutable
facts still need their own bounded observations. G9 SQL/scalar work, P3/P6,
native layouts and reviewer/3OS/main admission remain open. This checkpoint
preceded main805efc9's #87/#102 integration, recorded separately above. No push,
release, installation or user-data change is authorized by this checkpoint.

## Exact-SHA CI reuse (#92)

Main push may reuse actual first-attempt successful three-OS native checks on
its exact SHA via the read-only Actions API. Missing or failed API evidence runs
all checks, and manual dispatch always runs native checks. The reviewer approved
reuse only; Windows retains the original single job/four test threads. Rejected
split experiments and #95 failures are retained in acceptance. Native unsplit
qualification and live main-push reuse remain pending on the reuse-only source.
## Terminal-free owner startup (#5 stage 2)

serve now requires an explicit data directory and reuses owner_session without
a terminal or TUI. Readiness is one flushed stdout JSON row after binding IPC
and starting its dispatcher; startup failures use stderr. EOF is not a stop.
Process tests cover inherited owner variables, CLI availability, duplicate locks
and output isolation. Shutdown/signals and parent/process crash checks remain
stages 3/4; Core review and exact-source integration are tracked in #5.

## Shared owner bootstrap (#5 stage 1)

Owner assembly and partial-startup cleanup now live in `owner_session`, outside
the TUI frontend. The existing TUI adapter, cancellation and delivery tests move
with their implementation. No headless command or shutdown behavior is added
in this structural stage. Stage evidence and integration are tracked in #5.

## Explicit usage-limit recovery (#76)

Known future usage-limit resets now bypass automatic resend/reduction and enter
existing recovery wait with UTC reset/window facts in run get and reason text.
One shared fixed-size in-memory slot per configured connection blocks later
generation POSTs until expiry; owner restart forgets it. Unknown 429 retains
normal retries. Bottom-line TUI work is deferred to #85; activity/chrome are
unchanged. Loopback/virtual-clock checks pass; exact-source CI is tracked in #76.

## CI observation ordering (#89)

Three intermittent observations are traced to test boundaries: index-context
metadata can commit independently of preview; starting-stop acknowledgment is
not live-handle publication; shutdown diagnostics can be dropped at admission.
Tests now fence registration and observe saved facts/notifications, and use
native/process cleanup instead of requiring log presence. No production shell
or lifeline ordering, timeout, retry or assert-on-durable-result is relaxed.
Exact-source native CI and integration results are tracked in issue #89.

## Shell metadata palette follow-up (#83)

The shared row table now chooses muted routine shell metadata versus attention
for failure/nonzero exits/cancellation. Static headers and cached live seconds
share that rule, with unchanged NO_COLOR metadata. Native 80-column PTY checks
cover dark/light/plain/fallback; evidence and limits are recorded in acceptance.

## Storage/resource guide refresh (#81)

Both User Guides summarize current retention, automatic collection, storage
cleanup, cache budgets and on-demand owner memory. Delegation uses bundled guide
IDs; usage/Esc explanations now align across languages. The Agent Guide warns
against relying on retained raw output or managed paths. F8 naming stays with #41.
Documentation validation and implementation sources are recorded in acceptance.

## On-demand owner memory (#80)

CLI status --memory returns existing body/layout/attachment/replay cache accounting
and native process metrics through existing UI delivery and control-file slots.
Unknown values remain null with reasons. No periodic sampler, cap changes or new
work queue/worker is introduced. Synthetic cache-growth/held-writer/on-demand tests
pass; native exact-source checks are tracked in #80. F8 display stays with #41.

## Attachment list file admission review (#79)

Read-only attachment rows now leave the projection closure and its connection
before path metadata/open work starts. File checks share existing control-file
admission with AGENTS/cwd preparation; no additional pool or queue is created.
Targeted attachment tests pass; standard/native validation is recorded in #79.

## Managed clipboard paths (#79)

Managed images use the existing path field in CLI results and current request
metadata. Attachment list observes lifecycle/filesystem availability outside the
writer lane. Permissions, successful-send hashes and reclamation rules are shared
with existing attachment behavior. Targeted synthetic tests pass; exact-source
standard/native checks are tracked in #79. F6 path display is delegated to #41
because its published display branch overlaps; no rendering changes are included.

## README overview (#78)

The user selected candidate C: 89 colors, mean original-channel error about
1.0/255, with no visually discernible difference confirmed by the user. The
621,395-byte PNG is after the README title with alt text; intro/Features remain.
Original and comparison files stay outside Git. Optimization hashes, layout
checks and their limits are recorded in acceptance; exact-source CI is in #78.

## Noncontrolling EOF test observation

Only the noncontrolling-PTY EOF shutdown test now treats best-effort diagnostic
rows as optional. Durable tool/Run/shell state and native process cleanup remain
mandatory. Other termination tests and runtime logging/shutdown are unchanged;
validation and original/same-SHA rerun history are recorded in issue #75.

## Readback follow-up (#75)

Shell snippets also suppress secret-access-key flags, sshpass password arguments,
attached -p values and generic credential-suffix assignments. Usage documentation
states explicitly that boundary-crossing lifetimes belong to their start side.
Targeted synthetic redaction checks pass; final standard/native CI evidence is
recorded in issue #75. No user database or installed runtime is changed.

## Saved readback (#75, unreleased main)

CLI now reads retained compaction observations, latest compaction in thread get,
saved-start usage periods, and cross-conversation shell metadata with bounded
redacted snippets/cursors. Heavy observations share the two-slot presentation
admission on read-only WAL snapshots. Schema 15 adds four derived indexes only;
no new tables/workers/queues. Local standard check passes; exact-source native CI
is tracked in issue #75. Public v0.4.0 and installed binaries remain unchanged.

## #73 review fixes / D-017

Map cache identity is independent of output limits and retains the pre-#73 key.
Independent configured map/reduce budgets default to 128/16, with uncached-map
preflight before HTTP. All summary paths, including automatic stage 2, share
reduce/size rejection and existing recovery behavior. Omission commands honor
user settings. Local checks pass; exact-source native CI is tracked in issue #73.

## #73 bounded explicit summaries

Range summaries now consolidate chronological parts into one bounded text,
with D-015 defaults, per-call overrides and finite shared map/reduce requests.
Oversize/nonshrinking results retain the original path; omission notices favor
bounded source lookup. Config check and guides expose the new settings.
Local loopback and standard checks pass; see issue #73 for exact-source main CI. See the
[validation evidence](../validation/acceptance.md#73-bounded-explicit-summary-qualification).

## v0.4.0 published (#70)

v0.4.0 is public from the approved annotated tag at `dae2ba1` (2026-10-31 JST).
The exact-source ordinary three-OS CI and tag-triggered release workflow pass.
All public assets/checksums, both latest installer scripts, extracted native
startup and temporary public one-line installations pass on three OSes
(Windows PowerShell 5.1/7). The retained notes match the published body.
See [publication evidence](publication.md#v040-publication-2026-10-31-jst)
and the [validation record](../validation/acceptance.md#v040-publication-verification-70).
User installation is separately authorized; owner restart remains a user action.

## #65 owner-version guard and validation-record repair

Exec checks the required final-answer read argument before creating/sending work.
A refused projection is an owner/version error6, not user input error2; saved IDs
and the ordinary history get recovery hint prevent accidental resubmission if
support is lost after execution. Core formats/execution are unchanged.
The complete acceptance history has been restored; detailed qualification and
repair provenance live in the validation record, not copied into this overview.

## #65 exec client: local qualification complete

A thin noninteractive client composes existing Thread/message/wait/answer reads,
with local bounded Schema-subset validation, at most two default corrective
messages, stdout-result/stderr-metadata separation and explicit failure codes.
Default creates a saved Thread; existing active Runs accept queued input. No new
Core execution mechanism/table/worker/queue/dependency or owner auto-start.
A final-only history read projection excludes reasoning without changing ordinary
history text and binds its own cursor scope. Unhandled Schema features reject
before contact. Nine loopback native CLI cases pass locally (paged70KiB UTF-8/stdin,
reasoning exclusion, bounded repairs/history, recovery, non-stopping timeout,
active-Turn tool boundary, missing Thread/owner/input and exact numeric spelling).
Native macOS arm64/Rust1.99.1 RUST_TEST_THREADS=2 full standard check passes
**1713 passed / 0 failed / 32 ignored** before Chat integration, layout91, Python6,
fmt and strict Clippy.
Four Schema unit regressions and final-only/default cursor preservation pass.
After rebase onto Chat sourcee65baaa, exact source6b2f5c9 passes **1719/0/32**,
layout92, Python6, fmt and strict Clippy in the same environment. Only appended
document histories conflicted; both are retained and runtime patches unchanged.
No dependency/feature changes remain. Native main CI is pending.
## #41 D2 live work (local functional qualification)

Source807ac97 adds owned shell/child/wait rows, saved timing and bounded live
output in independently reviewable local commits552e325/39b81cc/9bf7369/51a1eda/
761c232/45b8b15/78511d4. New work, recovery/completion and no-Driver child stops
notify the owning view without adding a model wake for metadata. The accepted
selected projection seals at most3 child dependencies; existing500ms reads and
postcommit output markers drive display updates. No new table/worker/queue,
public operation or migration is introduced.

Final native macOS arm64/Rust1.99.1 standard passes **1,777/0/32**
(library891/integration876/termination7/crash3), layout90/Python6/fmt/strict
Clippy. Actual shell commit/rollback markers, snapshot-clock races, decoder
continuity, stale/hidden output, owned/wait proof and delivery pressure are
covered. Six actual PTYs (80/140 columns ×dark/light/NO_COLOR) verify the shell
row after Turn completion, CLI-driven output updates and removal after stop.
English/Japanese User Guides, TUI guide and built-in help describe the controls.
See [live-work qualification](../validation/conversation-redesign-live-work.md)
for historical failures, the wide-cell harness correction and exact limits.

D is not closed: P2's native ten-minute CPU/draw/DB counters, hidden-output P5,
combined multi-consumer P3 and applicable OS/visual admission gates remain open.
The three-second PTY transport samples and simulated600-second UI-clock test
are explicitly not those native performance results. E ID-summary patches,
F Watch/descendants and G catalogue/forms/popups remain. Changes are local;
no push, installed executable update, release, paid API or default-store change.

## #41 D1 actual SQL batching and raw header (locally qualified)

Commits2f2e39b/5000b05/ee369f6/92e9450 separate tool/sender/recovery SQL batches
from raw-header preparation. Merge46963c9 integrates main1b559b9's submitted-copy
retention, Thread-scoped fences and setup fixes. Final558b870 fixes physical join
order and skips non-user title windows. Native macOS/Rust1.99.1 standard passes
**1,745/0/32** (library859, integration876, termination7, crash3), layout90,
Python6, formatting and strict all-target Clippy.

Real SQLite traces verify tool direct/projected50-node reads in2 statements,
whole-group scopes in3, sender tool scopes in2/user scopes in4, recovery50-event
scopes in1 and raw headers in1/3. Collision/ambiguity, original provenance,
GC source lookup, sparse ordinals, byte caps and old-query parity are covered.
Header/title and initial draft JSON prepare after DB release. Bounded earlier
source loss is explicit rather than replaced with a later title. CLI behavior
and conversation schema14 remain; the existing node-source index suffices.

The same-main128-node/50-tool P3 comparison retains1 worker job while SQL
executions fall176→26. Worker p50 is4.813→3.334ms and p95 is9.826→4.359ms in this
instrumented local sample. VM work still rises16,602→22,632; no global SQL/CPU
speedup or every-surface P3 completion is claimed. An intermediate61,255-VM plan
was investigated and corrected; a minimal-schema missing-index assumption was
rejected before any schema change. Full evidence and limits are in
[qualification](../validation/conversation-redesign-shared-read.md#d1-actual-sql-batches-and-bounded-raw-headers).

Next: D live-work/clock/output, E ID-restricted browser patches, F Watch/descendants
and G catalogue/forms/popups, plus full planner and applicable performance/native
gates. These changes remain local: no push, installed update, release, paid API
or default-data change.

## #41 D0 shared current-view read (locally qualified)

Local foundation commits6d1e04a/54fd089/635cd9b/e6b1cfc extract connection reads
and off-DB preparation. Commitf43f7dd consumes those helpers in one current-view
transaction: receipts, Thread/page and paired pending, source/tool/recovery/usage,
received audits and activity. The selected consumer shares one500ms start deadline
and one in-flight refresh; paused tool facts are scoped to that transaction.
The UI applies coherent generation/read revisions without dropping paid text,
original sender evidence or #58 shrink/stale diagnostics. No new worker/table/queue.

Separate commit55cdc67 caches Thread tree structure/ID maps and retains selected
identity and screen row through refresh/removal; first preferred selection and
viewport growth have explicit regressions. This is E's cache foundation only,
not E's batched external-change projection or Watch implementation.

The first shared-read library run found2 failures (818 passed/13 ignored): an
old Thread-only notification expectation and a real initial-viewport regression.
Both are corrected; additional audits restore event-kind filtering and paired
history diagnostics. Latest main throughbb7e29b, including #59's explanation and
#69's standalone setup, is integrated. Source67f6f09 now passes the standard check:
**1,711 passed /0 failed /32 ignored**, layout90/Python6/fmt/strict Clippy.
The first integrated check's2 stale observer failures and their correction remain
in the [qualification record](../validation/conversation-redesign-shared-read.md).
All4 real separate-CLI/GC reactivity tests pass in that final suite.

Actual128-node/50-tool observation now verifies7→1 DB jobs per selected refresh;
worker p95 is3.675→3.940ms, so no SQL-time speedup is claimed. Source identity is
checked after rejecting one shared-cache artifact mix-up. At that D0 checkpoint, per-node helper SQL and the reused
ThreadDetails title scan remained open. D1 above implements their actual batches
and frontend raw-title boundary; global multi-consumer gates still remain open.
See the qualification.

Next: D live-work/clock/output behavior,
E/F list/watch/descendants,
and G catalogue/forms/general popups. Visible source-detail reads are still their
existing separate finite consumer; activity polling also remains until D's next
unit. Do not claim every-surface1job/500ms or P2/P4/P5/P6 completion. These commits
are local only; no installed update, release, paid API or default-data change.

## #41 E prerequisite: external deletion notifications (local)

Commit161b4c9 returns exact committed singleton/cascade deletion targets through
existing Changed effects, with no effects on replay/rejection/rollback. Two real
Store/Control regression tests pass. Follow-up standard check at161b4c9 succeeds:
**1,713 passed /0 failed /32 ignored**, layout90/Python6/fmt/strict Clippy.
E browser patch consumers and native Windows/Linux qualification remain unfinished. This adds no schema, event type,
worker, queue or lifecycle policy.

## #60 Medium follow-up: indexed Thread-scoped receipt fences

Autosave, selection and archive fences now constrain receipt.target_thread_id to
the receiving/current Thread. The existing receipt_target index limits JSON reads;
there is no schema/migration/new index. A regression verifies Thread isolation
and EXPLAIN QUERY PLAN SEARCH (not SCAN) for the actual generated fence SQL.
Native macOS arm64/Rust1.99.1 RUST_TEST_THREADS=2 standard check passes1699/0/32,
layout90, Python6, fmt and strict Clippy. Native main CI remains pending.

## #60: bounded submission facts and terminal copy disposal

Existing receipt.result_json holds only a bounded four-field submission binding.
Known admission/cancellation removes the correlated submitted copy transactionally;
submitting/unknown, editable drafts and cancellation archives are retained.
Autosave/editable/submitting restoration and queue correlation consult the receipt
facts after the copy is gone. Ordinary history/all GC backfills at most128 old
eligible copies per pass. No schema/table/column/worker/queue/setting is added.

Native macOS arm64/Rust1.99.1 full standard checks pass **1688 passed / 0 failed /
32 ignored** before integration, layout89, Python6, fmt and strict all-target Clippy, with
RUST_TEST_THREADS=2. Eight new regressions cover bounded body-free markers,
admission/deletion rollback, known/unknown retention,16 repeated sends with
logical storage drops, exact receipt replay after copy disposal, durable DB reopen,
130-copy GC batches and cancelled text/attachment restoration without sending
after GC. Initial full validation found two old frontend tests that required
permanent copies; they now check retained receipt facts, positive admission,
canonical text, independent edits and known-versus-uncertain copy lifetime.
After integration with #69 base bd75c9a, exact source7d34cbe passes **1698/0/32**,
layout90, Python6, fmt and strict all-target Clippy. Its first full run failed the
unchanged PTY unpaused-index repaint; the same-SHA/same-environment full rerun
passes. That failure is retained, not claimed fixed. Native main CI is pending.
Source-draft watermark checks may scan receipt JSON; no O(1) lookup or physical
SQLite shrink is promised. Real user data and physical terminal are untested.

## #59 review follow-up: legacy sender explanation (D-006)

The CLI reference and protocol design distinguish legacy null's historical human
conversation band from evidence-based unknown in sender facts/F6. New external
CLI records already use the generic input category; the previous blanket claim
of unchanged conversation rendering is removed. F6 keeps sender.kind=unknown
and adds an explanation for absent evidence, including old records. Source
classification, band styling and #41 renderer/refresh code are untouched.
The full local standard check passes1680/0/32 with RUST_TEST_THREADS=2,
layout89, Python6, fmt and strict Clippy. Two preceding default-concurrency
checks failed the unchanged PTY index-status/model-wait fixture; both are retained,
not claimed fixed. Physical-terminal F6 remains untested; final main CI is pending.

Windows watchdog follow-up f07ac85 main CI41072990263 passes all three OSes on
its first attempt, following repeated native Windows branch qualification.

## Windows retry fixture watchdog follow-up

The two response retry fixture files share60s progress/cleanup watchdogs and
notification-driven persisted-state waits. Product timers, retry/phase/count
assertions and intentional timed absence/outage checks stay unchanged. Main
b16f414 run41063015359 attempts1/2 remain failed evidence; the long-Turn arrival
guard was already60s, so its cause is not established. Its third attempt passed;
the two preceding failures remain evidence. Native macOS standard checks pass
1666/0/32. Exact source3b45c3c passed two independent manual Windows four-thread
runs,41067174706 and41067200942, both first attempts. After #41 main integration,
combined d72155f also passes two Windows runs41069488710/41069483605; the latter
needed a same-SHA failed-job rerun for an unrelated clients test. Local combined
check passed1679/0/32 after an unchanged PTY footer failure. Both failure histories
are retained in acceptance; final main CI is pending.

## #59: saved sender inspection and self-asserted names

`message get` and user-node `history get/list` provenance expose the original
receipt sender, including additions to an active Run. Verified model Origin IDs
are credential-free and survive sender-Thread deletion; new external CLI input
is `external_cli`, trusted in-process TUI submissions are recorded `human`, and
legacy missing/incomplete evidence is `unknown`. Optional `--sender-label` is
bounded to 64 Unicode scalar values without controls/line separators, stored in
existing receipt JSON and displayed as a distinct self-asserted name only in F6
details. No table/schema migration or label-based authority is added.

The existing source-metadata classifier recognizes recorded `human` objects to
preserve its established conversation category; it ignores label. Historical
null's existing conversation convention remains separate from unknown CLI/F6
sender facts. No renderer/layout/index-refresh redesign or new conversation
badge is included. CLI, Agent Guide and delegation instructions explain sender
inspection and cross-data-dir Origin stripping/naming.

Native macOS arm64/Rust1.99.1 standard check passes **1,666 passed / 0 failed /
32 ignored**, layout88, Python6, format and strict all-target Clippy. Synthetic
checks cover owner-issued Origin/forgery rejection, appended receipt provenance,
deleted sender IDs, external labeled/unlabeled input, trusted human submissions,
legacy unknown, Unicode/control label limits, unchanged cancellation/recovery
authority, credential exclusion, cross-data-dir real CLI and F6 TestBackend.
Native Windows/Linux CI and physical-terminal sender-details checks are pending;
see [acceptance](../validation/acceptance.md#59-sender-inspection-and-labels).

## #41 B+C freshness shipped; D shared-read refactor next

The structural/interaction subset shipped on main b0e3c29 with three-OS
CI41057195099 green. Review6523314574 correctly identified unfinished B+C
freshness; it was explicitly recorded and reported in issue comment6523388336.

Follow-up sourcefd968e5 (including main ed40f33/#59) implements scoped reactive F6/F7 facts, new-result
source membership, GC availability notifications, snapshot read/freeze times,
and bounded rereads that preserve known paid text on failure. External CLI
header/queue/footer mutations and real raw/history GC are tested without later
UI input. Local standard: **1,679 passed / zero failed / 32 ignored**;
layout89, Python6, formatting and strict all-target Clippy pass.

The final binary passes six actual macOS PTY width/palette conditions, including
fixed F2 time and preview read time; UI p95 is3.974ms (baseline2.110ms).
The merged #59 sender regression preserves kind/name after a source snapshot;
external_cli and historical-null display conventions match comment6524373262.
See [qualification](../validation/conversation-redesign-bc.md) for exact source,
measurements and limits. Main17c4271 now passes three-OS CI41068514157. Downloaded exact-SHA artifacts
confirm Linux1,680/0/31, macOS1,679/0/32 and Windows1,563/0/24
(passed/failed/ignored; Windows threads4). This qualifies the follow-up itself,
not merely the earlier b0e3c29 structural source.

The [BC-R1–R6 ledger](issue-41-plan.md#bc-freshness-follow-up-review6523314574)
is complete through its native main gate. Next is D's shared current-view
read refactor before adding live-work rendering. D–G, global refresh
consolidation and their performance/freshness gates remain open; #41 stays open.
An external-delete notification producer gap is explicitly tracked under E.
This task did not replace the installed binary, create a release/tag, call a
paid API or modify default user data. The separate v0.3.0 publication below is
source8fb885d and does not include the later #41 main increments.

## v0.3.0 published (#62)

[v0.3.0](https://github.com/tya5/shellboy/releases/tag/v0.3.0) was published
2026-10-30 at 12:38:45Z with tag source
`8fb885d843a39069aac80fa63708b5c70df0531c`. The retained
[release-body file](release-v0.3.0-draft.md) now matches the published body;
its historical filename does not mean the release is still a draft.
Cargo/lock version is 0.3.0; README remains version-independent.

Anonymous HTTPS downloads of public `SHA256SUMS` and all three archives pass
SHA-256 verification; all three archives extract. The public macOS arm64 binary
reports `shellboy 0.3.0` on macOS 26.3.1. The isolated
[native public-byte smoke](https://github.com/tya5/shellboy/actions/runs/41058668366)
passes on Windows Server 2025 x64, Ubuntu 22.04 x64 and macOS 15.8.2 arm64:
each anonymously downloads the public manifest/archive, verifies pinned hashes,
extracts and runs `--version` with the exact result `shellboy 0.3.0`. Candidate
build/launch evidence is separate because the published archive hashes differ. See
[publication evidence](publication.md#v030-publication-2026-10-30) for exact hashes.
No installed binary or real user data was changed by this cleanup.

Earlier synthetic qualification used the public checksum-verified v0.2.0 macOS
binary to create a schema11 store via owned PTYs/local mock API, then tested a
candidate0.3.0 backup upgrade to schema14, searches/usage/new work and RAG3.
That candidate qualification does not establish migration success for every
public OS binary or real providers/terminals. See acceptance for method/limits.
Cleanup standard check on native macOS arm64/Rust1.99.1 passes **1,658 passed /
0 failed / 32 ignored**, layout88, Python6, format and strict all-target Clippy.
The prior PTY repaint failure passed unchanged in fresh validation and cleanup
checks; its cause is unresolved, not claimed fixed. The isolated validation
workflow is not a main CI change. Physical-terminal and real-provider checks
on every OS remain untested.

## #61: current user and agent guidance

Documentation-only, single-conversation update: CLI reference includes send
--now and fixed-ID message cancellation, EN/JA User Guide usage is three user
points, and both languages explain the same safety assumptions, rationale,
application guarantees/limits, user responsibilities and prompt-injection risk.
Agent Guide adds safety reminders and usage get; TUI guide records user-confirmed
macOS WezTerm Shift+click. Existing refresh details stay in the TUI guide.
No runtime/CLI/schema/test changes or root README edits. Defer three-OS sandbox
recipes until actually validated; tools and owner-mediated-access limits are
named without untested profiles or network rules. Local checks and guide-source
hash verification pass; post-rebase standard/main CI are separate final gates.

## #58 diagnostic review follow-up

Ordinary history/window refreshes are filtered before diagnostic queue admission.
Only node-count reduction, follow changes, stale replies and body eviction emit
history records. The regression drives 200 unchanged UI refreshes plus growth
and verifies exactly the four meaningful records; silent refreshes do not
increment dropped-record counters even under contention.

Native macOS arm64/Rust1.99.1 `sh scripts/check.sh` passes: **1,610 passed /
0 failed / 31 ignored**, layout88, Python6, format and strict all-target Clippy.
This is the current combined source on main c6397b1 (#50 included), distinct
from #58's earlier 1,614-test checkpoint. Main CI41041115046 at source75152eb passes all three native OS jobs;
issue58 is closed for this logging-only correction. #41 changes remain isolated on their work branch;
the installed binary and user data are unchanged.

## #50 review follow-up

Explicit overflow now resends only after an adopted reduction. A no-target
maximum edit immediately tries the existing final spill/summary stage; rejected,
no-target or exhausted reduction enters recovery without an unchanged POST.
The reason includes automatic_reduction_unavailable. Transient retry policy is
unchanged. Review items 2-4 fix the sample configuration, remove obsolete Guide
estimation advice and bound the manual-edit test's wait with a 60-second watchdog.
Local standard check: 7 groups / 1,610 passed / 0 failed / 31 ignored, layout88,
Python6, fmt/strict Clippy. Native manual Windows and final main CI are later gates.

## History retention and conversation redesign (#58 then #41)

#58 runtime/tests at `7478074` (including post-result notification80de5f0)
pass the macOS arm64/Rust1.99.1 standard check: **1,614 passed / 0 failed /
31 ignored**, layout88, Python6, formatting and strict all-target Clippy.
Gitleaks passes. Final real macOS PTYs80x40/140x40 retain already-painted paid
messages and exited results through three held next-response gaps, with tiny
shared cache; explicit pause/return-to-tail behavior passes. No paid API or
user-store operation is included. See [acceptance](../validation/acceptance.md).

Standalone main e8c1ff2 passes native CI41034892332 on Linux1,615/macOS1,614/
Windows1,499 with zero failures; artifact SHAs match. Issue58 is closed with final
results. Its source is the prerequisite for the #41 branch.
The installed binary remains main1fec7f0, including #47/#52/#53/#56, and is not
changed by this source work. #41 design is now adopted on issue-41/conversation;
complete B+C conversation/inline interaction is next. G's added operation catalogue,
form clarity, headings and popup-wheel requirements are in the full ledger.

[The #41 delivery plan](issue-41-plan.md) tracks the full body/comments including
staged-main instruction6518940167. Finish #58 independently first, then adopt
and implement complete usable increments. Each receives separate commits,
standard checks and successful main three-OS CI; partial delivery does not close
#41. English migration #35 follows it.

## #50: failure facts, not token estimates

First small implementation removes calibration, 75k, compact_hint_tokens and
pre-POST reduction. Maximum reduction and explicit context overflow share the
normal consecutive retry budget; successful responses reset it. /compact-max
and compact --maximal reuse safe API-free omission. Context edits report replay
characters; thread get exposes measured usage and times only. Recovery remains
a minimal factual line/F8 details, not a redesigned screen ahead of #41/#58.
Single-conversation implementation/self-review; no delegated work.
Local standard check passes 7 Rust groups / 1,588 passed / 0 failed / 31 ignored,
layout 88 / Python 6 / fmt / strict all-target Clippy. Native Windows pre-push CI
and final main CI are separate gates; no success is claimed before observation.
See [solo record](issue-50-solo-trial.md) and acceptance for limits.

## Pending Message Publication (#52)

The review corrections at `6e62349` pass the complete local standard check
(macOS arm64/Rust1.99.1:1,572/0/29, layout88, Python6, fmt, strict Clippy) and
manual native Windows CI[41019801385](https://github.com/tya5/shellboy/actions/runs/41019801385):
**1,457 passed / 0 failed / 21 ignored**, artifact source SHA verified, threads4.
The new interrupted unfinished-group regression ran on Windows. Commit582ec70
fixes the busy loop without modifying saved pairs or introducing polling;beace3d
uses reactive test observations and fixes the guide typo. Submitted draft cleanup
is deferred with replay/watermark constraints in decisions.md. Gitleaks passes.

The correction is qualified for the user-authorized main push. Main CI remains
an independent exact-source gate; final run links/results are recorded on issue52.
Previous CI failures and the unchanged-source reviewer rerun are retained in
acceptance, rather than being overwritten by this successful qualification.
No #52 installed-binary change or release is included.

#53/#56 are published on main `b686ec1`, with successful exact-SHA native CI
41005281669 (Linux1,527 / macOS1,526 / Windows1,411 passed, zero failures).
Both issues are closed after review. The installed optimized local binary is
that main53/56 source, SHA-256
`7bbc7a0264ffe993fa8a66741c311f6adf2f2d6c4ee5351de6bc66cca55fc3b9`;
help/version/offline-guide checks pass. It does not contain #52.

#52 implementation `74592a9` and native-scenario tests `47e6751` pass the local
macOS arm64 / Rust1.99.1 standard check: layout88, Python6, format, strict
all-target Clippy and **1,571 passed / 0 failed / 29 ignored**. Schema14 uses
one nullable Turn-intent scalar and two indexes on existing drafts; no new table,
worker, poller or queue. Pending UI, per-ID cancellation/durable restore, frozen
send correlation, explicit immediate delivery and human-only Turn interruption
are implemented. An additional compaction fix preserves absent owner fences
without invalidating ordinary queued input or adding a counter.

Earlier, the separate issue52 branch at `33936cf` passed the required manual native
Windows qualification [41015832578](https://github.com/tya5/shellboy/actions/runs/41015832578):
1,456 passed / 0 failed / 21 ignored, four test threads, artifact source SHA
verified. All six new real HTTP/shell Turn-interruption/quiet-delivery scenarios
and three native-gate/binding tests ran successfully on Windows. Final independent
backend, UI and Core/native reviews found no concrete blocker. Main admission is
authorized and qualified at that checkpoint; the subsequent main three-OS CI
and later review corrections are recorded separately. No #52 release or installed-binary update is claimed.

#42/#43/#55 remain published on main343c2d6, with successful exact-SHA CI
41001556952 and review-result comments; all three are closed. Those results do
not validate #52's new native behavior.

## Reviewed index integration into main5350fc8

Reviews #42/#43/#55 have no Medium findings. Merge51a819f preserves current
main usage changes and index changes; native macOS standard checks pass with
1,504 passed, zero failed, 28 ignored, six Python tests and strict Clippy/fmt.
The #43 batch deadline guidance is added without changing defaults/algorithms.
See [review dispositions](index-review-follow-up.md). Main publication is
authorized; exact new main CI is the closure gate. Prior branch-native results
remain separately identified historical checkpoints. #53/#56/#52 work is on
a separate branch and is not included here.

## Current integration: index operations and main usage accounting

The reviewed index branch at `e12ab8f` is being combined with origin/main
`5350fc8`, which includes the usage-accounting work recorded below. Latest
reviews for #42/#43/#55 report no Medium findings. The combined tree's standard
checks are pending; the earlier three-OS index result validates `ae9bc19`, not
this new combination. Both sets of earlier checkpoint records are retained below.

The user has authorized main push after integration and verification. Issue
closure still waits for successful main CI on the integrated source. No tag,
release, paid provider test or default-user-store operation is implied.

## Previous index-branch checkpoint: implemented, pushed and native-verified

The reviewed index branch `issue-42-43-55/index` is pushed. Exact source
`ae9bc19` passes [manual CI40996181881](https://github.com/tya5/shellboy/actions/runs/40996181881)
on all three OSes: Linux1,499 / macOS1,498 / Windows1,386 passed, zero failed;
ignored27/28/20. Windows uses four test threads. All baseline16fe4aa test identities
and ignored sets remain, with 30 additional active cases per OS. Native macOS
standard checks also pass (1,498/0/28, six Python gates, 85 registered suites,
formatting and strict all-target Clippy). See [acceptance](../validation/acceptance.md).

Main contains #57 at `16fe4aa`, with
[push CI40995235000](https://github.com/tya5/shellboy/actions/runs/40995235000)
successful on all three OSes. Branch push of ae9bc19 started no automatic run;
explicit workflow_dispatch selected that branch and completed all three jobs.
CI runs automatically only on main push; retained manual inputs/jobs are unchanged.
Tags/releases require an exact green main SHA and separate user authorization.

The index code includes canonical Windows repairs from main5234f94. The earlier
failed b22a30a Windows run is retained; the duplicate local alternative34ca8d3
was abandoned and not published. Index implementation/tests and UI are split
across meaningful commits, followed by current-main integration. Remaining work
is review and separately authorized main integration of the index changes.
During final handoff, origin/main advanced to `5350fc8` with another session's
usage-accounting work (CI40997452704 still in progress). That later feature is
outside the native-verified index branch. Integrating index into current main
remains a separate review/combined-check step; do not attribute its success to
the already verified ae9bc19 baseline.

No paid provider test, default-user reindex/GC, installed-binary update, tag or
release is included. Subsequent evidence-only updates do not change the verified
Rust, bundled guides or workflow source and do not trigger automatic branch CI.

## Issues #42/#43/#55: pre-main-repair combined local checkpoint

Origin/main `c0f1ad9`, containing #48/#51, is now merged into the local index
branch at merge `80caf38`. The combined tree passes macOS standard checks:
1,498 passed, zero failed, 28 ignored; formatting and strict all-target Clippy
also pass. The earlier 1,482-pass result belongs only to pre-merge `f9d3ee7`.
No native CI or installed-binary verification is claimed for this combination.

Work is isolated on `issue-42-43-55/index`; user data and the installed binary
are unchanged. The adopted [index operation design](../design/index-operations.md)
covers saved pause observations/recovery preview, deterministic bounded batches,
explicit dimension candidates/probes and space payload facts. Existing workers,
spaces and app_meta own the work; no table, queue, dependency or poller is added.

The pre-merge implementation tree at `f9d3ee7` passed macOS standard
checks: 1,482 passed, zero failed, 28 ignored; all-target strict Clippy and
formatting succeeded on that tree. Real PTY recovery verified saved stop time, target counts,
Y confirmation and S status refresh. Mock HTTP covers deterministic batches,
first-dimension validation, refusal/transient/late replies, persisted query/ingest
mode, probe receipts and explicit inactive-space GC. Tests are split by issue;
Core request-mode/claim plumbing is shared because batching must carry the
space's frozen mode. See [acceptance](../validation/acceptance.md).

The default batch count remains one; users opt in with documented caps. No paid
API calls, user-store rebuild/GC, installed-binary update or release was performed.
At this checkpoint the index branch had not been pushed and native CI
authorization was pending. Later b22a30a results and current manual-CI permission
are recorded above; main's successful #46 CI does not validate index changes.

Separately, the reviewed #46 measurement branch was fast-forwarded into main at
`a949688` and pushed on user instruction. Main CI
[40987103680](https://github.com/tya5/shellboy/actions/runs/40987103680) succeeded
on all three OSes; #46 is closed.
The three index issues were not included in that push.

The #48/#51 sections below retain their original local integration and review
checkpoints. Their historical publication restrictions and base descriptions
record those stages; current combined integration is described above.

## #49 Then #47: Standard Usage And Accounting

#49 implements the shared five-number whitelist, guarded SQL scalar reads for
large saved usage and normalization of known provider-envelope usage in completed,
failed/incomplete, stream-audit and summary copies. Exact source `ad9343ce` passes
local macOS standard checks: layout82, Python6, format, strict Clippy and Rust
7 groups / 1,474 passed / 0 failed / 28 ignored. No existing usage rewrite migration
or Core cleanup automation is added. Task-boundary cleanup is Agent Guide guidance;
real-model dogfood and new exact-source native CI are unverified. Independent
review and latest-main integration checks are separate gates.

The existing non-2xx HTTP path remains diagnostic-only in #49. #47's latest
measurement-first scope reads saved states/numbers only and does not extend it.
The former write-time/period design is superseded. Read-only SQL plus CLI/get and
scoped UI detail-cache wiring is implemented; no schema, producer/state/driver
hooks or period API. Initial and varied optimized query measurements pass the
approved extreme-size~500ms direction; metadata-inclusive46eabea release projections pass the approved direction
(varied Thread412-433ms median). Latest UI P2/full-standard/independent/native
gates remain separate. Exact c4b2337 passes the final local standard check
(Rust7groups1495/0/30ignored, layout82/Python6/format/strict Clippy), independently
confirmed alongside usage27/0/3, selection1/0 and all-UI78/0/1. The reported UI
P2s and index confirmation regression are resolved. Parent-approved docs clarify
that explicit F8 usage/get forms refresh on Changed, while followed references
and F6 pages are one-shot/cached snapshots with explicit re-query and no freshness
deadline. Final wording/surface review, new exact documentation checks and
latest-main integration/native CI remain separate gates. Latest mandatory
UI cooldown is3s using the existing500ms tick, one pending/inflight; slow-only
>=100ms diagnostics use existing shellboy.log with typed non-content fields.
The focused usage suite passes27/0/3 ignored with synthetic clocks/data/logs.
Unrecorded summary/embedding coverage is explicit. Stop after #47 main exact CI;
#50 and other new work are not authorized until a new post-restart instruction.

## #51/#48: Windows CI fixture and diagnostic repair

Repair-branch CI run `40991269818` at `0cf9c405` clears the earlier two lib failures
and completes all harnesses with failed-name diagnostics, but Windows exposes
one further mixed-separator expectation in the persistence-only history fork
test. Its expected inherited path now joins `project` and `AGENTS.md` as separate
components; full path equality, explicit-override rejection and atomicity checks
remain intact. A read-only search of all #51/#48 added Rust test path comparisons
finds no other unresolved same-kind expectation. Raw CLI/form relative strings,
fixed mock response paths and filesystem-write inputs intentionally stay unchanged.
The focused history test and pre-commit standard check pass locally on macOS:
layout82, Python6, format, strict Clippy and Rust 7 groups / 1,468 passed /
0 failed / 28 ignored. No runner or production change is added. The current #57 publication rule supersedes the earlier branch-CI gate:
after independent review, fetch/rebase onto latest origin/main and pass the local
standard check before a normal main push; then verify exact-SHA main three-OS CI.
Branch dispatch is optional for platform-specific concern, not a required gate.
Do not admit unrelated work while main CI is red. Workflow changes are out of scope.

Main source `c0f1ad984be7a5d64d9dfbab4189cd3ba0438151` failed Windows in both
attempts of run `40988162209`. The two native failures are portable-expectation
bugs in `explicit_agents_resolution_inheritance_validation_and_receipt_replay`
and `empty_conversation_explains_actual_bindings_cwd_and_unobserved_agents`:
Windows-native separators differed from slash-containing expected strings.
Expected values now use Path components; production normalization/rendering and
the full equality/rendered-label assertions are unchanged.

The timing runner's raw artifacts were already UTF-8 and recoverable. A cp1252
console error while printing the failed log tail interrupted harness-result
recording. The separately scoped repair uses UTF-8 stdout/stderr and libtest
listing decoding, saves the native harness result before diagnostics, and prints
all failed names as ASCII-safe lines before the unchanged tail. A strict-ASCII
child-runner regression fails against the old script and passes after repair,
retaining full Unicode logs, exit 101/names and runner exit 1.

Focused macOS fixture tests and six Python self-checks pass. The clean exact
repair `ff84d81682e477db91aa34be751609081cdb535b` also passes the local standard
check: layout82, Python6, format, strict all-target Clippy, Rust 7 groups /
1,468 passed / 0 failed / 28 ignored. Independent review approves `ff84d81`;
repair-branch native CI was not yet verified at that checkpoint. Neither failed
c0f attempt is relabeled successful. The earlier publication order required
reviewed local checks, repair-branch CI,
then latest-main reconciliation and main CI. That mandatory branch-CI gate is
superseded by the #57 rule above; the failed runs remain failed evidence.
The integrator alone handles authorized pushes. No force push, issue close,
release, installed-binary update or GitHub post is authorized.


## Issue #48: working-instruction provenance

Combined local integration on the independently approved #51 documentation
base `f46fa2e` passes at exact `702cef9`: 82-suite layout, five Python checks,
format, strict Clippy and Rust 7 groups / 1,468 passed / 0 failed / 28 ignored.
The #48 two-commit range-diff is unchanged, and independent new-SHA review
repeats the header and full runtime_features suites without findings. This is
still the #46 branch-based local integration, not origin/main adoption or CI.

The actual instruction developer message now starts with one metadata line:
JSON-quoted fixed Turn source path, user-editability, new-Turn rereading and
same-Turn snapshot reuse. The following LF separates the original unmodified
body. JSON/control/Unicode line-separator escaping prevents a path from adding
another header line. Snapshot body/hash/size/storage, roles, precedence and
permissions remain unchanged, including empty/missing/read-failure behavior.
The Agent Guide explains configured references and authorized conflict handling
without implying every file lives in cwd or promising automatic exceptions.

Coder validation at exact `120218c` on the approved #51/#46 local base `872c4b8`
passes layout82, Python5, format, strict all-target Clippy and the full Rust
suite: 7 groups / 1,468 passed / 0 failed / 28 ignored. Header unit tests pass
2/2 and the unified runtime_features suite passes 22/22, including #51 tests
strengthened to parse the heading/path and assert byte-exact original bodies.
Independent review approves `120218c` with the same focused results; integration
on the newer #51 documentation base is a separate exact-SHA gate. This is not a claim
of origin/main tracking, new three-OS CI, physical-terminal verification or
improved real-model/user behavior. No push, GitHub post or installed-owner
replacement is performed. See [acceptance](../validation/acceptance.md).


## Issue #51: local integration on the completed #46 branch

The original nine-commit series through `7f425e8` is preserved. A separate
`issue-51/on-46` branch rebases it onto exact #46 source `a949688`, whose native
CI [40982193189](https://github.com/tya5/shellboy/actions/runs/40982193189)
passes all three OS check jobs. This is local advance integration, not completed
origin/main adoption: remote main was still `0469ca0` when the base was chosen.

The nine commits retain their meanings. Four documentation insertion conflicts
retain both designs and validation histories. Existing test files are already
registered as modules in #46's single integration harness; no new target/file is
needed. The first rebased source `144721f` fails Clippy because six new runtime
calls lack the Control argument added by #46's diagnostic helper. Test-only
`872c4b8` supplies that argument without changing production behavior or assertions.

At exact `872c4b8`, macOS arm64 / Rust 1.99.1 standard checks with four test
threads pass layout registration (82 suites), five Python checks, format, strict
Clippy and Rust tests: 7 harness groups / 1,464 passed / 0 failed / 28 ignored.
Independent post-rebase approval is tracked separately. These grouped counts
are not missing suites; the added idle-effects unit test explains the extra pass
relative to the historical 1,463 checkpoint. See [acceptance](../validation/acceptance.md).

Push, new CI dispatch and installed-binary updates remain unauthorized. Once #46
lands on main, compare the actual origin/main base and determine whether another
rebase/review/check is required. The overlapping #48 change has separate
worktrees and commits and is not included in this #51 result.

## Issue #51: explicit instruction references

Control/CLI thread create, set and fork support `--agents`; TUI create/fork/
settings forms and `/agents [PATH]` select or display the reference. Explicit
files receive bounded strict validation, revision-checked atomic mutation and
actor/path/time audit. Cwd-only updates never rediscover instructions. A running
Turn keeps its durable body and reference-path snapshot; reference-change events
wait for the next new Turn without delaying unrelated context notifications.

Independent review approves production implementation through `bfd96f5` after
three P2 fixes: unsaved TUI adoption, DB-only History helper boundaries and
rejected UI admission releasing its pending selection. Unsaved selection now
retains the origin draft and correlates results/rejections with draft,
generation and one request ID; first send reuses the created Thread.

The coder's clean `bfd96f5` macOS standard check passes: format, strict all-target
Clippy, 86 test groups / 1,462 passed / 0 failed / 28 ignored. A subsequent
src-only regression additionally proves child/Control fork overrides select a
*distinct* file rather than merely inheriting the same path; its focused test
passes and its test/documentation commit `9ddb49d` is independently approved.
The exact integrated `9ddb49d` also passes the macOS standard check: format,
strict all-target Clippy, 86 groups / 1,463 passed / 0 failed / 28 ignored.
This includes the additional distinct-reference test; it is separate from the
older 1,462-test production-code evidence. See
[acceptance](../validation/acceptance.md). Main and remotes remain unchanged;
push, GitHub posting, installed-binary updates, physical-terminal evaluation
and three-OS CI remain unperformed in this task's local-only scope.


### External Review Follow-Up

The external [review](https://github.com/tya5/shellboy/issues/51#issuecomment-6511989087)
and [ordering/test follow-up](https://github.com/tya5/shellboy/issues/51#issuecomment-6512018897)
are read as findings, not independent test execution. Replace the #51 idle
assertion based on a 100 ms receive timeout with a saved Run-ended boundary and
Thread-scoped Run/Turn/attempt ID/state comparisons. A src unit regression also
checks that settings return no driver/retry wake effects and create no delivery
or history node before the next Turn. Production behavior is unchanged.
The focused src effect test and loopback runtime test each pass once on macOS
arm64 / Rust 1.99.1, as does strict lib/runtime Clippy. The earlier exact-SHA
whole-suite results remain historical checkpoints, not post-rebase evidence.

Three Low observations are recorded only, outside closing conditions: agents-only
selection increments profile_revision (including same-path selection); initial
create/fork audits describe default/inherited-to-selected references even when
the prior reference was never used; adding an optional field spreads constructor
updates because argument structs do not all implement Default. No production
changes for these observations are included.

Land #46 first, then rebase #51 onto origin/main and adapt its existing tests to
#46's final integration-binary layout. Do not transplant or resolve predicted
conflicts before #46 lands. Re-run standard checks after rebase and retain the
physical-terminal/native-platform limits. This publication sequence is not push
authorization; push, main changes and GitHub posting remain on hold.


## Issue #46: measured native test performance completed

The reviewed measurement branch `issue-46/test-performance` was pushed and
subsequently fast-forwarded into main at `a949688` on user instruction. Main
three-OS CI 40987103680 succeeds; #46 is closed. Ordinary integration links fall from 82 to 3; registration, normalized
identity and ignored-set checks retain every original test. Historical schema
fixture setup is batched, while unproven index seed batching was discarded.
Shared runtime/retry fixture guards now use bounded phase diagnostics and
existing change notifications. Product behavior, durability and dependencies
are unchanged.

Exact source `03ceac1` succeeds in
[three-OS CI 40980978976](https://github.com/tya5/shellboy/actions/runs/40980978976):
Linux 1,453 / macOS 1,452 / Windows 1,341 passed, zero failed. Windows uses four test
threads. Its Tests/job timing is 285 / 379s, compared with 640 / 888s at the pulled
baseline `0469ca0`. All same-OS inventories and ignored sets match. Earlier failed
four-thread candidates and their fixture repairs remain in the
[investigation](issue-46-ci-performance.md); successful retries do not overwrite
failed evidence.

The [acceptance record](../validation/acceptance.md) records exact sources,
runner/measurement limits and the final benchmark. The evidence update is docs
only; subsequent workflow results must be identified by their own SHA. No release or installed-binary update is part of this task.

## Issue #44 review follow-up: readable activity column

The external review's Medium finding is addressed by 99982d7: a separate
column label (at most eight display cells) and an eight-cell reservation even
in narrow layouts. Background is explicitly background work, idle is not-yet-run;
full detail/footer labels and JSON classification remain unchanged. The actual
state cells, not selected details, are checked for all 17 phases at 20 terminal
widths and two heights. macOS standard checks pass: 86 groups / 1,452 passed /
0 failed / 28 ignored. Exact-SHA native CI for this follow-up is confirmed
separately after push. The Low wall-clock ordering limitation is recorded and
unchanged. Issue closure and installed-binary replacement are not part of this
follow-up.

## Issue #45: read-time shell observations

Shell get and bounded status pages now share the saved start/output timing
reader. Live duration is a read-time wall-clock observation; terminal duration
remains the saved monotonic completion measurement. Unknown/collected output is
null. Status fingerprint, cursor and sort keys exclude the new observations.
Focused work-status tests pass (13 tests before the bulk-shell fixture was
added), including output retention, read-only status, stable fingerprint and
get/status agreement. Primary-key query-plan and clock-boundary tests pass.
Combined macOS standard check passes 86 groups / 1,451 passed / 0 failed /
28 ignored. CI 40951871499 at 68f4f5d succeeds on Linux/macOS/Windows;
Tests-step passed totals are 1,452/1,451/1,340 respectively. The 1,001-shell
bounded status fixture also passes. See the [single-conversation trial
record](issue-44-45-solo-trial.md) for request/token accounting and limitations.
Later documentation changes require their own exact-SHA CI confirmation.

## Issue #44: unified saved activity

Thread list and conversation activity now share one pure classifier. Native
ThreadSummary.state is unchanged; activity is separately available in JSON
and used for list labels, colors and details. The query keeps one latest-Run
seek and uses the existing shell/child ownership indexes. Focused list/footer
fixtures, query-plan assertions and browser tests pass; 2,000 synthetic
background Threads across 40 pages took 279 ms in the macOS debug fixture.
Combined full-suite and three-OS CI validation is successful at 68f4f5d;
see the #45 entry and acceptance record. Later documentation commits are not
covered by that earlier exact-SHA CI.

## Issue #40: remaining low-severity fixes

No-safe-reduction failures now retain ordinary retry eligibility and finite
budgets without spending the reduction allowance. Failed attempts preserve the
structured reduction diagnosis even when an ordinary retry recovers. The
loopback Responses regression suite passes (22 passed, 1 intentionally ignored);
Index storage-stop reasons now use the same snake_case codes as search details;
the library suite passes (627 passed, 10 ignored). Draft backlog rejection now
distinguishes a stopped worker from transient pressure, without promising an
automatic retry for a rejected snapshot. Admission/coalescing and shutdown
ownership are unchanged. The coder's macOS standard check passes: format,
strict all-target Clippy, 86 test groups / 1,443 passed / 0 failed / 28 ignored.
Independent review approves all three implementation commits with focused
re-execution. The integrator's separate macOS standard check at `e01d397` also
passes 86 groups / 1,443 passed / 0 failed / 28 ignored. The reviewed series
through `8ff6c46` is pushed to `issue-40/integration`;
[native CI 40916772603](https://github.com/tya5/shellboy/actions/runs/40916772603)
passes all three OS jobs (Linux 1,444 / macOS 1,443 / Windows 1,332 passed,
zero failed). Later documentation commits require their own review/CI boundary;
see
[acceptance](../validation/acceptance.md) and the
[Shellboy trial record](issue-40-shellboy-trial.md).

## Issues #36–#39 review follow-up (2026-10-30)

Review fixes are committed separately by issue: #36 `ce2f101`, #37 `b1979b6`,
#39 `f5769f0` plus formatting-only `0288bc1`, and #38 `d245d5c` plus IPC-readiness fixture `9e4f8ea`. The
[follow-up record](issue-36-39-follow-up.md) tracks every review finding,
partial adoption and deferred wording/UI work. Strict current-format state and
SQLite integrity checks remain in force; no new table or recovery engine was
added.

The reviewer-provided interactive zsh PTY reproduction confirms duplicate HUP
as the premature-force cause. Baseline exits in about 0.1 seconds with unfinished
Run/shell state; current bash and zsh finish in about 2.1 seconds with stopped
Run/shell state and no orphan matches. The reviewer withdrew M2 after correcting
its process-wait script; it is not claimed as a newly fixed normal-close defect.

The macOS standard check passes format, strict all-target Clippy and all tests:
86 groups / 1,442 passed / 0 failed / 28 ignored. Platform limits are recorded in
[acceptance](../validation/acceptance.md). Work remains local; no installed
binary replacement, push or release is part of this review round.

## Revisit, resilient exit and interrupted-conversation visibility (2026-10-30)

Issues #36/#38/#39 and the #37 review are implemented locally. Revisit reserves
one bounded instruction per live Run, delivers it through ordinary developer
events at normal completion, and exposes count/pending facts in Run/status,
Thread list and the activity footer. Stop/shutdown/restart do not resume it;
interrupted reservations remain inspectable. The optional per-Run limit defaults
to unlimited. See [Revisit](../design/revisit.md).

Delivered TERM/HUP, terminal loss and Windows console-close notifications use
bounded existing shutdown; second signals/deadlines force exit. The latest Run's
saved app-exit reason marks interrupted Threads without a new state or automatic
resumption. See [OS termination](../design/os-signal-shutdown.md) and
[Thread browser](../design/thread-browser.md).

The #37 review now isolates structural group/cursor failures while other Threads
remain usable, keeps SQL/global metadata errors fatal with context, and repairs
against post-startup stopped shell facts. No live collector is guessed complete.
Conversation schema 12 extends derived metadata byte accounting; protocol 2 is
unchanged. The macOS standard check passes format, strict all-target Clippy and all tests:
86 groups / 1,430 passed / 0 failed / 28 ignored. Actual Unix PTY termination
checks also pass separately with two test threads. [Acceptance](../validation/acceptance.md) separates final results
from remaining native-platform and real-model evaluation limits. Changes remain
local; no push, release or installed-binary replacement has been performed.


## Issue #37: interrupted tool-group recovery (2026-10-29)

Startup now completes missing current-format tool results, including groups
whose Turn was already terminalized. Original results and DAG edges are retained;
new results distinguish no admission from uncertain side effects and never
repeat OS work. Replay normalizes output adjacency without rewriting saved
history, including current spills. Unapplied authenticated shell-origin
attachments are cancelled before group completion, while applied refs/files
are preserved. See [design](../design/tool-group-recovery.md) and
[verification](../validation/acceptance.md).

Tests use synthetic temporary data and loopback HTTP. Actual Unix SIGKILL,
restored storage-write failure, pending/partial/old terminal/child groups,
restart idempotence, GC tombstones and cross-Thread attachment policy are covered.
The macOS standard check passes: format, strict all-target Clippy and all tests
(82 groups / 1395 passed / 0 failed / 27 ignored). Windows/Linux native
execution and physical TUI force-quit are not claimed. SIGTERM/SIGHUP shutdown handling remains #38.
Current work is local; no release or installed binary update is part of #37.

## v0.2.0 published; #32–#34 review follow-up completed (2026-10-29)

[Shellboy v0.2.0](https://github.com/tya5/shellboy/releases/tag/v0.2.0) is published
from verified tag/source `4a5eb3e`. Windows x64, macOS ARM64 and Linux x64 archives
plus SHA256SUMS are publicly downloadable. All three optimized native builds,
version/help smoke checks and the publisher succeeded in
[release run 40813637451](https://github.com/tya5/shellboy/actions/runs/40813637451).

The [18-item follow-up](issue-32-34-follow-up.md) covers #32–#34's new reviews.
Retry/resumption/connection classification, optional bounded reduction, indexed
scope membership, overlapping rank votes, deletion errors, receipt/save failure
visibility and bounded stop/shutdown evidence are implemented. Local standard
checks pass 80 groups / 1,380 / 0 / 26 ignored; final
[native CI](https://github.com/tya5/shellboy/actions/runs/40812283328) passes Linux
1,381 / macOS1,380 / Windows1,277, zero failed. Each OS also passes the separate
closed-proxy diagnostic and two fresh attachment processes. Earlier fixture
failures, measurement conditions and limits remain in [acceptance](../validation/acceptance.md).

Public HTTPS downloads of all archives match their published SHA-256 hashes.
Windows ZIP integrity and AMD64 PE, Linux ELF64 and macOS ARM64 are checked.
The installed `~/.local/bin/shellboy` is the official macOS release binary,
verified as 0.2.0 and byte-identical to the downloaded artifact. Its ten-chat
HTTP+PTY, docs33 and RAG CLI13 checks also pass, using temporary data and local
mocks. The previous binary is backed up locally; no default datastore migration
or automatic restart of the previously running owner is performed. Exit the
old owner normally and start the new version to adopt protocol2/schema11.

The original intermittent attachment-watchdog cause remains unproven: no
recurrence is observed in the tagged-source samples, not a claim that repetition
fixed a product defect. Representative provider latency/retry tuning remains
unmeasured; defaults eight/120 seconds are provisional with revisit conditions.
Exact peer delivery/socket reuse and company-proxy/physical GUI behavior are
not inferred from loopback or CLI checks.


## Issue #34 and #32/#33 follow-up: pushed, three-OS CI passed (2026-10-29)

Implementation and test follow-up `b8f1f84` are pushed to `main`.
[Native CI 40804700576](https://github.com/tya5/shellboy/actions/runs/40804700576)
passes format, strict all-target Clippy and all-target tests on all three OSes:
Linux **1,367 passed / 0 failed / 24 ignored**, macOS **1,366 / 0 / 25**,
Windows **1,263 / 0 / 19**, each across 80 groups. The dedicated Windows
overflow-recovery diagnostic also passes once separately; do not double-count
it as an additional distinct regression. See [acceptance](../validation/acceptance.md).

Early maximum safe reduction, explicit-hint pre-POST checks, shared Thread
keyword/semantic scope, a separate header deadline and truthful transport
facts are implemented. Repeated known-incomplete uploads stop in recovery.
The #32 autosave/receipt and #33 index-stop/store-upgrade review findings are
fixed. See [issue #34](issue-34-plan.md) and [review round 5](review-round-5.md).

Native findings are tracked rather than hidden: the explicit RAG writer lease
release in `f659197` passes ownership tests and 280 local parallel cases;
FIFO fixtures no longer depend on per-item timers. `b8f1f84` separates IPC
notification and whole-owner cleanup bounds and strengthens synthetic attachment
preconditions/diagnostics. All those cases pass the final native run. The exact
cause of the earlier attachment watchdogs remains unproven; a green rerun is
not evidence of a transport fix.

The current production executable also passes ten-chat HTTP+PTY, docs33 and
RAG CLI13. Local format/strict Clippy/full tests pass 1,366 cases; the later
fixture-only changes additionally pass their focused 19 cases. No external
model API or default user data is used. No release or installed-binary update
is included.

Representative operational retry/default tuning remains unmeasured; count
eight and the two-minute header deadline are provisional with recorded revisit
conditions. Source consumption does not prove peer delivery; exact socket reuse
is unknown. Historical loopback failure and post-reboot baseline evidence remain
separately attributed in acceptance and decisions.


## Review round 4: fixes committed, whole-suite gate unresolved (2026-10-29)

The reviews of `e977dfe` confirm #19/#20/#27/#30/#31 are resolved. #32's four
new findings are addressed in `7fb41d9`: shutdown persistence precedes UI waits,
autosave is independent of UI capacity, receipt scans repeat fairly and Clone
cannot consume the main reserve. #33's Medium and eight Low findings are
addressed in `c6f2b39`, including schema-11 counter migration and failure/pause
preservation. `8368874` changes only local HTTP mock transport behavior.

Focused storage, index-worker, IPC, frontend and RAG checks pass; see the
[tracking record](review-round-4.md) and [acceptance](../validation/acceptance.md)
for exact evidence and unsuccessful attempts. The final standard check passed format, strict Clippy and compilation, but
ended with two failed library cases and one stuck summary case after the other
591 finished (579 passed / 2 failed / 10 ignored). See acceptance for names and
the limited baseline comparison. The manual HTTP+PTY initial-delta observation remains unsuccessful;
prior whole-suite/manual success below is historical. No push, release or
installed-binary update is part of this request. All seven issues remain open
pending their push and native three-OS CI gate.


## Latest comments and #32 / #33: verified locally (2026-10-29)

The latest comments supersede parts of the previously verified batch below.
Implementation is committed locally as `02b994a` (#32/shutdown delivery) and
`0a72f9c` (#33 and review corrections). The final standard check passed format,
all-target strict Clippy and **76 groups / 1,334 passed / 0 failed / 24 ignored**.
The [tracking plan](issue-32-33-plan.md) covers every item.
The documentation catalogue remains English; only the User Guide retains a
Japanese translation. Search language is not prescribed. Runtime UI language is
unchanged.

#32 reserves bounded main-loop delivery capacity and preserves priority actions
through receipt batches and shutdown. #33 isolates startup migrations, removes
runtime compatibility branches and deprecated CLI/config entries, and advances
the wire protocol to 2. Existing conversation schema 10 and RAG schema 3 remain;
no automatic paid index rebuild or changes to user data are performed.

Additional actual-executable checks passed: offline docs 33, RAG CLI 13,
macOS deletion PTY 5, and local HTTP/PTY 10 conversations with exact canonical
outputs. The isolated ten-thread delivery test passed (action p50 6.50ms, p95
6.84ms, lagged 0, seven 250ms UI pauses). These are synthetic observations, not
production latency guarantees. Links, schema equivalence and secret scans passed.

Push, release, three-OS CI and installed-binary updates are outside this request.
The intended next release is 0.2.0; the package remains at the last released
version until release preparation. Earlier sections below are historical results.

## Latest reviews #19/#20/#27/#30/#31 (2026-10-29; verified locally)

All four Medium and eight Low findings from #31 are resolved or adopted as
recorded choices in the [tracking table](issue-31-documentation-review.md),
including the added pre-1.0.0 no-shim policy in AGENTS. Runtime UI language and the
system prompt remain unchanged. Recovery discovery and guide/real-operation
navigation are covered by cross-component regressions.

The reopened-issue re-review confirms prior Medium fixes. Its additional Low
findings now have bounded fixes or recorded limitations in the
[tracking plan](reopened-19-20-27-30.md): stopped-admission warning, deletion unwind
recovery, complete warning-path test, symlink-root protection, precise key/sync
wording, readonly repair/charge hint and worker wakeup notification. Explicit-force
presentation remains best effort. Exceptional full-reserve priority delay is
tracked separately in Issue #32 rather than claimed solved.

The final standard check passed **76 groups / 1,322 passed / 0 failed / 24
ignored**, including strict Clippy and format. Offline docs (33 checks), actual
RAG CLI (13 scenarios) and the separate ten-thread delivery pressure fixture
passed, along with five deletion PTY scenarios and ten HTTP-mock/PTY
conversations. Current acceptance records distinguish native-platform and terminal
coverage. Changes remain local: no push, release, version bump, installed binary
replacement, paid API or user-data modification. Issue closing gates still require
push and three-OS CI.

## Issue #20 clarification for 0.2.0 (2026-10-29; verified locally)

The updated ticket withdraws Windows legacy-key compatibility. Removed the
lookup and its two retention tests; corrected the adopted specification, RAG
design, English/Japanese guides and the Low 2 disposition. Windows uses current
slash keys and earlier indexes must be recreated. No user index is modified.
Format and all-target strict Clippy passed, as did four focused RAG/docs test
groups (40 passed, 0 failed) and 33 actual offline docs checks. The full-suite
result below belongs to earlier `deee3e1`, before this follow-up. No push, release,
version bump, installed-binary update or user-data change occurred.


## Reopened #19/#20/#27/#30 (2026-10-29; local verification complete)

All four Medium findings are fixed. Deletion cleanup write failures stop owner
admission while preserving confirmed deletion plus warning; file extraction
failures no longer block unrelated RAG removals; readonly search errors do not
stop the writer; root/worker UI updates share one ordered bounded outbox.
Every Low finding has a fix or explicit disposition in the
[reopened-issue plan](reopened-19-20-27-30.md).

The final standard check passed: **76 groups / 1,315 passed / 0 failed / 24
ignored**, with format and strict all-target Clippy. Additional delivery pressure,
actual-executable RAG (13 scenarios), offline docs (33 checks), deletion PTY
(5 scenarios) and local HTTP+PTY (10 completed conversations) passed. See
[acceptance](../validation/acceptance.md) for measurements and untested cases.

Changes are local commits only. Current-task Windows/Linux CI and push are not
performed; issues remain open pending their requested push/three-OS gates. No
release, installed-binary replacement, paid API call or user-data change occurred.
The pre-existing English documentation commit remains on the same local branch.
Below are historical records of earlier tasks/releases.

## English documentation defaults (2026-10-29; complete locally)

All 13 unsuffixed product guides are English. Twelve Japanese user-facing counterparts use `.ja.md`; the Agent Guide is English only. Root README/AGENTS and documentation entry points are English. Existing guide IDs remain stable; bundled docs metadata/categories and the RAG docs scope use English. Japanese guide files remain in source/release archives rather than adding a second runtime catalogue.

The [language policy and UI evaluation](../design/documentation-language.md) recommends an English-default UI with an explicit Japanese startup choice in a later task. No UI implementation, locale configuration, Core state, database, or system prompt changes are included. The current installed/published 0.1.6 is unchanged; these are local source changes, with no push/release/install requested in this task.

Translation review, 713 relative links/50 heading fragments, and command-flag/TOML checks passed. Format and all-target strict Clippy passed; focused docs/RAG tests passed in 7 groups (52 passed, 0 failed). Actual offline docs passed 33 checks / 13 guides / 3 categories / 127 bundled links, plus explicit English catalogue/Agent Guide and Unicode-literal checks. See [acceptance](../validation/acceptance.md) for scope and limits. Work is committed locally without push, release, or installed-binary changes. Earlier sections below describe previous work.

## v0.1.6公開・常用更新完了

#19〜#30の設計・実装・検証を完了し、検証済みsource `025388c`を[v0.1.6](https://github.com/tya5/shellboy/releases/tag/v0.1.6)として公開しました。最終ローカル標準checkは76群1,296 passed / 0 failed / 24 ignored、[3 OS CI](https://github.com/tya5/shellboy/actions/runs/40712696984)はWindows 1,195 / macOS 1,296 / Linux 1,297 passed・全OS failed 0。性能用6種類を別途実行し、実HTTP+PTY 10会話・削除PTY 5項目・RAG CLI 10項目・docs 33項目も成功しました。

廃止予定の配布runnerを`42c9519`でmacOS 15へ変更し、既存tagを固定して再ビルドするdispatchを追加。[配布workflow](https://github.com/tya5/shellboy/actions/runs/40717582688)は全4 jobが成功し、全buildが同じ025388cを使ったことを確認済みです。全3 archiveの認証なし取得・checksum・同梱内容・CPU形式、macOS版のminos 14.0とversion/help/offline Guideを確認しました。

常用`~/.local/bin/shellboy`も公開0.1.6へ原子的に更新し、旧0.1.5はGit管理外へ保持。配置後SHA-256は`ed1bd720e676e1ba3d4c0f74a268327bf82d04f4a1cf74703253cf26876d0d87`で配布版と一致。既定データ・設定・稼働processは変更しておらず、再起動から適用されます。次回起動前にbackupが必要なDB移行はREADMEに明記しています。

全12 Issueへ完了コメントを残しcloseしました。[追跡表](issue-19-30-plan.md)、[判断記録](decisions.md)、[検証範囲・未実施](../validation/acceptance.md)を参照してください。以下は作業当時の記録です。

## Issue #19〜#23の追補（ローカル検証済み、未公開）

- #19: 削除成功と後片付け警告の分離、閉じた一覧の失敗通知、重複削除抑止、過去のgeneration履歴に依存しない有限候補、画像失敗の二重表示と確認キーを修正。
- #20: sourceの永続除外glob、既定dot/self-DB除外、unsupportedのskipped分類、完全scanだけのremoved判定、独立RAG schema 1→2の除外列migration。
- #21: scope別の検索実施状態・不足量・回復手順と集約警告。確認済み未準備だけのhybrid成功で、実エラーを隠さない。
- #22: source別の走査/内容更新時刻・現profileの不足chunk数・上限付き失敗一覧、failed/staleの区別、semantic dry-runの量と課金可能性。最終結果は既存shell wait/readで回収するガイド。
- #23: 0〜4096の抜粋制限とpayload_chars。既定512と既存JSONを維持し、forkの生成元/採用先を潰す重複削除は見送り。0指定の固定fixtureで出力量を測定する。

採用設計・ガイド・[判断記録](decisions.md)を更新しました。新しいCore操作・表・worker・queue・eventはありません。globsetの固定依存と独立RAGの除外列だけを追加しています。標準checkは73群1,274 passed / 0 failed / 19 ignoredで成功し、CLI 10項目・macOS PTY 5項目・同梱docs 33項目も確認しました。詳細は[acceptance](../validation/acceptance.md)。既定データ・設定・稼働process・常用binaryは変更していません。利用者の追加指示により対象を#19〜#30へ拡大し、全件完了後にpush・0.1.6公開・常用binary更新へ進みます。#24〜#30は設計・変更前測定の準備中です。


## 常用ローカルバイナリ更新（2026-10-28）

利用者の指示により、`~/.local/bin/shellboy`を公開macOS ARM64版0.1.5へ更新しました。公開archiveのSHA-256を再照合し、archive内の実行ファイルを同じdirectory内の一時fileから原子的に配置。旧binaryはGit管理外へ退避しました。配置後のSHA-256一致、version=0.1.5、help、オフラインAgent Guideが正常終了することを確認済みです。既定データ・設定・稼働processは変更せず、再起動から適用されます。以下の常用0.1.4の記述は公開直後の記録です。


## v0.1.5公開完了

検証済みsource `25d53bd` をタグ `v0.1.5` としてpushしました。#16〜#18のレビュー追補と#19の会話一覧からの削除を含みます。[native CI](https://github.com/tya5/shellboy/actions/runs/40604076661)は各71群、Windows 1,140 passed / 0 failed / 14 ignored、macOS 1,245 / 0 / 19、Linux 1,246 / 0 / 18で成功。fmt・全target strict Clippyも3 OSで成功しました。

[配布workflow](https://github.com/tya5/shellboy/actions/runs/40605371702)は全4 jobが成功し、[v0.1.5](https://github.com/tya5/shellboy/releases/tag/v0.1.5)を公開しました。Windows ZIPを含む3 archiveの認証なし取得・SHA-256一致・同梱内容・CPU形式、取得したmacOS版のversion/help/オフラインguideを確認済みです。#16〜#19へCI・公開結果をコメントしています。既定データ・設定・稼働process・常用0.1.4 binaryは変更していません。検証の詳細は[acceptance](../validation/acceptance.md)を参照。以下の未公開・未実施の記述は作業当時の記録です。


## Issue #16〜#19: レビュー追補と会話一覧の削除（未公開）

#16〜#18のレビューは`641da47`で対応しました。現在依頼の後ろの作業省略通知、対象markerを特定した復元、mode別の境界候補、実際の添付除外だけの警告、縮小を採用しなかった理由の保存を追加しています。コミット再分割をしない理由、旧履歴の入力見積もりの限界、明示summaryの扱いは[判断記録](decisions.md)へ残しました。

#19は`92a875f`と`68e2f98`へ実装しました。既存Coreの削除影響照会・削除を会話一覧のDelete／Ctrl+Dから呼びます。対象タイトルと影響を確認し、子孫削除は既定false、D／Spaceで再照会、Yで実行、N／Escで取消し。現在会話は新しい下書きへ、背景会話は一覧の隣へ移ります。遅い一覧応答・保存・画像取得で削除済み状態を復活させない整理も含みます。新しいCore操作・永続表・worker・queue・event・依存は追加していません。

最終source `31822c0` の標準 `sh scripts/check.sh` は終了0。fmt・全target strict Clippy・71群1,245 passed / 0 failed / 19 ignoredで成功しました。staged差分と公開基点以降の追加履歴のgitleaksは検出0。 macOS PTYの5項目と同梱docs 33 CLI確認も成功。[acceptance](../validation/acceptance.md)に根拠を記録しました。利用者の追加指示により、検証後にpush・3 OS CI・v0.1.5の公開へ進みます。既定データ・設定・稼働process・インストール済み0.1.4は変更しません。


## Issue #16〜#18（未公開）

2026-10-28、#16〜#18の更新コメント（途中範囲omit）を取り込み、`e8153f6`へ実装・設計・ガイド・回帰試験をコミットしました。構造移動は`5ee28ba`へ分離。共通境界検証、切断後の決定論的縮小、範囲指定spill/summary/omit・prefix trim・復元、入力見積もり、TUIの縮小概要と`/restore`に対応しています。新規table/worker/queue/event/依存はありません。

最終の標準checkはfmt・全target strict Clippy・70群1,219 passed / 0 failed / 19 ignoredで成功。CLI helpと同梱guideの実行、差分と追加2commitのgitleaks検出0を確認しました。[acceptance](../validation/acceptance.md)に根拠と未実施を記録。会社proxyの大context切断率改善・Windows実機は未確認です。省略元の要約はmarker全体単位、復元後も添付は自動再送しません。既定データ・設定・稼働process・インストール済み0.1.4を変更せず、push/releaseは行っていません。


更新: 2026-10-27。検証済みsource `60847e3` を [v0.1.4](https://github.com/tya5/shellboy/releases/tag/v0.1.4) として公開しました。#15と#4/#9/#10/#11/#13/#14のレビュア指摘、#12の復旧通知を含みます。[最終3 OS CI](https://github.com/tya5/shellboy/actions/runs/40516537195) と [配布ビルド・起動確認・公開](https://github.com/tya5/shellboy/actions/runs/40518207186) は成功しました。全archiveの認証なし取得・SHA-256・同梱内容・CPU種別を確認済みです。

ローカルbinaryも公開macOS版0.1.4へ更新し、配布版とのSHA-256一致とhelp/version/同梱ガイドを確認しました。binary SHA-256は `c014c22c4c0b9f09abd57dbbb90f576e5772dd71da48c5e2d662440df76723d4`。設定・既定DB・利用中processは変更せず、再起動から適用されます。v0.1.3と同じschema v9を使い、新設定を記入した後に旧版へ戻す際は新項目を除いてください。過去の未公開・未実施の記述は当時の記録で、最終公開結果は [acceptance](../validation/acceptance.md) を参照してください。

## v0.1.4: Issue #15とレビュア指摘への対応

#15のThread session header、任意prompt_cache_key、正確なattemptに結び付くcached_tokensのF6表示を実装しました。#4/#9/#10の文書と再描画試験、#11のHTTP error本文timeout再試行、#13の要求文脈整理、#14の正常SSE後の有限drainと会話経路のpool検証を含みます。追加レビューで見つかった使用量SQLの巨大値の一時複製、drain取消し時の受信推論欠落も修正しました。新schema・依存・worker・queueは追加していません。

最終標準checkは70群1,179 passed / 0 failed / 19 ignored、fmtと全target strict Clippy、履歴/差分の秘密情報検査が成功しました。LiteLLM/lunaの合成4要求も成功し、header有効/無効とも2回目に23,040/23,267 cached_tokensを確認しました。header単体の改善効果とは断定しません。初回pushのCIはLinux/macOS成功、Windowsの既存checkpoint観測試験1件が失敗したため、登録と更新の競合・idle機会の待機を試験側で修正しました。製品の保存処理は変えず、fmt・全target strict Clippyと対象3件が成功しました。次のWindows CIではcheckpointが成功し、別の既存管理画面試験で終了待ちだけがtimeoutしたため、fixture cleanupの共通化・直接await・進捗診断を追加し、Windowsの独立DB fixture同時数を2へ抑えました。製品の終了処理と明示的な並行性試験は変更しません。最終3 OS CIは全70群ずつ成功し、v0.1.4の公開と全archiveの実取得・checksum検証、ローカル更新まで完了しました。公開結果は [acceptance](../validation/acceptance.md) に記録しています。既定データ・設定・利用中processは変更しません。

## v0.1.3公開時の記録

更新: 2026-10-27。検証済みcommit `bbb9758` を [v0.1.3](https://github.com/tya5/shellboy/releases/tag/v0.1.3) として公開しました。#6/#7/#8、Thread一覧の状態色、起動取消し試験の安定化を含みます。ローカル標準checkは70群1,127 passed / 0 failed / 15 ignored、[3 OSのnative CI](https://github.com/tya5/shellboy/actions/runs/40482476917) と [配布ビルド・起動確認・公開](https://github.com/tya5/shellboy/actions/runs/40484109212) はすべて成功しました。全archiveの認証なしダウンロード・SHA-256・同梱内容を確認し、ローカルbinaryも公開macOS版0.1.3へ更新しました。設定・既定DB・利用中ownerは変更していません。

v0.1.2と同じschema v9・保存先・既存CLIを使い、既存設定は編集せず引き継げます。新しい設定項目を記入した後にv0.1.2へ戻す際は、新項目を除いてください。旧tag・配布物は保持しています。以下の個別変更節にある未実施・未公開は当該変更時点の記録で、公開時点の最終結果は [検証状況](../validation/acceptance.md) のv0.1.3節を参照してください。

## ローカル試用バイナリ更新（2026-10-27）

利用者の指示で、`90cf354`までの修正を含む検証済みdebug binaryを`~/.local/bin/shellboy`へ原子的に配置しました。ビルド元と配置後のSHA-256一致、help/version、同梱設定ガイドの取得を確認済みです。旧binaryはGit管理外へ退避しました。表示versionは未リリースのため0.1.3のままですが、EOF修正と#9/#4/#10〜#14を含みます。起動中のprocessは切り替えず、次回起動から適用されます。設定・既定DB・push/releaseは変更していません。

## Issue #14: ownerのHTTPクライアント再利用（未リリース）

#13を`1bcc19a`へ分けた後、Store所有の接続別client表を会話・要約・索引・意味検索・モデル一覧で共有しました。idle poolは45秒、APIキー/headerは要求ごとに解決し、SSE terminalでの終了時点は維持します。HTTP(S) proxy/no-proxyの環境設定変更は再起動後の反映です。独立RAGとテストのconstructorは維持し、新worker/queue/永続表は増やしていません。

mockの複数要求1 TCP、Control経由の再利用、設定分離、資格情報差替え、接続の再確立が成功。実binary/PTYでも、keep-aliveと通知した接続を予告なく閉じるmockに対し、同じTurnが2本目のTCPで正常完了しました。LiteLLM/lunaの合成4要求は約1.36〜1.49秒で完了しましたが、速度優位の証明とはしません。最終標準checkはfmt・全target strict Clippy・70群1,164 passed / 0 failed / 18 ignoredが成功しました。最終sourceの63.18秒outage試験とベルPTY再確認も成功しています。詳細と未実施は [acceptance](../validation/acceptance.md) へ記録します。インストール済みbinary・既定データ・push/releaseは変更していません。

## Issue #13: HTTP受信の事実と再試行判定を整理（未リリース）

#11/#12を`1a1ab57`へ分けた後、HTTP層の再送許可をResponseFactsへ置換し、Driverの1関数で対象を判定する構成へ整理しました。event分類を共有し、期限を時間管理だけにし、非stream JSON読取とGET/POST送信を共通化しました。保存形式・再試行挙動・接続clientの寿命は変えていません。

対象8群564 passed / 0 failed / 4 ignored。http.rsの製品部分746→308行、response_attempt166→95行、HTTP層の再送許可生成4→0か所です。型付き事実と通常moduleへの分割であり、全module合計行数の削減とは主張しません。最終静的検査は [acceptance](../validation/acceptance.md) へ記録します。次は#14の接続別client再利用です。

## Issue #11/#12: 長時間の再試行と復旧ベル（未リリース）

会話の自動再試行を連続失敗予算へ変更し、正常応答の採用成功でリセットします。既定8回・指数待機上限60秒、metadataのみの切断/timeoutと部分応答の切断も対象にしました。部分応答は原文を保全して会話入力から除外し、response_retry_partial=falseで後者を無効化できます。Retry-Afterを600秒まで短縮せず待ち、超過は指定時間を示して復旧します。

既定有効のui.bellは復旧CASのcommit後だけBELを出し、背景/子会話も対象に2秒で集約します。起動済み状態・停止・自動再試行待機では鳴らしません。新しい表・永続状態・worker・queue・依存は追加していません。既存broadcastはbest effortです。

対象8群562件、別枠の61秒proxy障害（実測63.15秒）からの自動復帰、実binary/macOS PTYの有効/無効BEL数1/0を確認しました。最終静的検査と検証範囲は [acceptance](../validation/acceptance.md) に記録します。続いて#13は動作を維持するHTTP整理、#14は接続client再利用として独立commitで進めます。push・release・インストール済みbinaryの更新は行いません。

## Issue #10: 接続先固有の履歴item ID（未リリース）

送信用copyからmessage/function_callの直下idだけを外し、call_id・phase・status・未知フィールド・同epoch reasoningを維持します。通常履歴・wrapper・直接role・保存済みspillに共通適用し、adapter版を2へ上げました。元DBとspill原文は書き換えません。

既存DBの再オープン、生存owner内のHTTP400復旧待ち→明示/retry、実spillの再送、旧adapter cacheの再構築を確認しました。対象6群553 passed / 0 failed / 3 ignored、最終all-target strict Clippy・fmtが成功しました。owner再起動で停止する旧Runをretryする新仕様は加えていません。同じThreadの履歴を使った新しい依頼は現行変換を使います。ローカルLiteLLM/lunaの合成2要求は正常完了しましたが、reasoningは返らず、その実provider再送とWindows社内proxyは未検証です。最終テスト結果は [検証状況](../validation/acceptance.md) に記録します。push・release・インストール済みbinaryの更新は行いません。

## Issue #4: 環境別の起動ガイドとPATH（未リリース）

設定ガイドに端末・起動元shell・モデル用shellの区別と、Windows PowerShell/Git Bash、mintty、WSL、macOS/Linuxの構成を追加しました。PowerShell 7とGit BashのTOML例、避けるランチャー、Windows版からWSL shellを使う構成が対象外であることを示します。minttyはConPTY対応があるため一律非対応とはせず、未検証の構成として案内します。

モデル用shellのPATHは自動設定される実装へ説明を修正しました。macOSの実binaryを配置先なしの親PATHから絶対パスで起動し、モデルのBashから短いCLI名でversion/docsを実行できました。ガイド単体8件と最終CLI3件、TOML例3件、相対リンク検査が成功しました。Windows/WSLの対話実機は未実施です。製品Rustコード・設定・保存データ・公開版・ローカルbinaryの変更はありません。

## Issue #9: Ctrl+Lの全画面再描画（未リリース）

通常UI・一覧・詳細・popup・選択固定中のCtrl+Lで、状態を保持して画面と差分buffer・リンク領域を無効化します。送信/改行へ同じキーを割り当てた場合は設定を優先し、helpへ無効理由を表示します。再描画予約はbool一つへ集約し、既存max_fpsで処理します。Core操作・表・worker・queue・依存は増やしていません。

実PTYで物理cursor照会待ちを検出したため、同一viewportのresize経路でclear相当を行います。最終5群549 passed / 0 failed / 3 ignoredとall-target strict Clippy・fmtが成功しました。GUI端末の視覚確認とWindows実機検証は未実施です。保存データ・公開版・インストール済みbinaryは変更していません。

## EOF実装監査とSSE framing修正（未リリース）

Windows/v0.1.2のEOF頻発報告を受け、自前parserで先頭BOMとCR単独改行によるcompleted取りこぼしを再現し、修正しました。BOMの単一completed streamは報告と同じEOF文言、CR単独はpartial EOFです。通常のcreated先行streamではBOMだけで頻発を説明できず、会社Windowsの実原因は未確定です。HTTP受信loopにEOF通知の追い越しやWindows専用parserは見つかっていません。

既存の完成条件・tool採用・retry条件は維持し、EOFに本文なしの受信/解析カウンタと固定分類を追加します。対象8群529件（重複排除）と最終all-target strict Clippy・fmtが成功しました。修正はローカルsourceのみで、公開済み0.1.3とインストール済みbinaryには未反映です。検証範囲と環境の区別は [検証状況](../validation/acceptance.md) に記録しています。


TUI、同一ownerへ接続するCLI、Responses互換通信、shell、親子の会話と実行、待機、分岐履歴、要約・スピル、添付、埋め込み索引、GC、同梱ガイド、独立RAGを実装しています。責務と対象外は [適用仕様](../design/effective-spec.md) に記載します。

## Thread一覧の状態色（v0.1.3）

取得済みの状態に応じてタイトルと状態欄を色分けしました。実行/準備/稼働はシアン、待機/停止処理中は黄色、復旧待ち/失敗は赤、完了は緑、それ以外は通常の前景色です。文字・親子/現在Threadのmarker・選択背景は維持し、狭い画面でもタイトル色を使います。一覧page更新で同じIDの状態が変わると色も変わります。Core・一覧取得/更新の契約は変更していません。対象テスト13件が成功しました。検証範囲は [検証状況](../validation/acceptance.md) に記録します。

## Issue #6: 受信記録の注意表示（v0.1.3）

途中で切れた応答のpreviewは、元Turnが現在復旧待ちの間だけ注意色にし、回復・停止・処理再開後は通常通知へ変えます。空本文の非表示、監査原文、元Turn・source ID、モデル再送対象外は維持します。スクロール位置を固定している本文窓にも最新の表示分類を反映し、通常通知の省略groupで本文を隠しません。

受信一覧は通常のRust子moduleへ投影を分け、ローカル時刻・同Turnの元依頼の有限抜粋・保存状態で見分けられるようにしました。ページ32件と原文への導線は維持しています。新しいCore状態・表・worker・event・依存は追加していません。対象6群571件と最終all-target strict Clippy・fmtが成功しました。検証結果と未実施は [検証状況](../validation/acceptance.md) に記録します。

## Issue #7: 未受信時の有限再試行（v0.1.3）

#8のHTTP期限・受信観測を利用して、会話の未受信一時失敗だけを既定2回再試行します。接続別の回数・待機上限、Retry-After、取消し可能な待機、既存attemptへの失敗/回数/重複課金可能性の記録とTUIの回数表示を追加しました。予算はTurn/generation内で共有し、tool成功やcontext圧縮では復活させません。受信済み断片、timeout、認証・形式エラーは再送しません。新しい表・worker・queue・EngineEvent・依存は追加していません。

`3569524` の標準checkは70群1,120 passed / 0 failed / 15 ignoredで成功しました。対象9群535件も成功していますが二重計上しません。その後の上限到達時のTUI段階名の補正は対象4群474件と最終all-target strict Clippy・fmtが成功しました。全体結果と最終表示差分の検証範囲は [検証状況](../validation/acceptance.md) に記録します。先行 `13b96a1` の [CI](https://github.com/tya5/shellboy/actions/runs/40449915241) は3 OSとも成功しましたが、今回#7のnative CI成功には読み替えません。利用者の設定・保存データ・利用中owner・インストール済みbinaryは変更していません。

## 公開後のWindows CI失敗の切分け（v0.1.3）

文書のみのcommit `211750e` の [CI 40420705214](https://github.com/tya5/shellboy/actions/runs/40420705214) はmacOS/Linux成功、Windowsで起動取消し試験1件が失敗しました。v0.1.2の3 OS成功は当時の記録として維持します。旧試験の外部SQLite writer解除を2.3秒遅らせるとmacOSでも同じエラーを再現でき、製品の2秒のbusy timeoutと試験の通知待ちが競合する条件を確認しました。Windowsで実際に発生した待機時間は未確定です。

起動進捗callbackの同じ呼出しで取消す試験へ変更し、実移行完了・close・owner解放・endpoint未公開を検証します。受付済みwriterの所有保持は既存storage試験で別に保証します。製品のtimeoutや取消し順序は変更していません。検証結果は [検証状況](../validation/acceptance.md) に記録します。`305e088` のpush前標準checkは全69群1,103 passed / 0 failed / 15 ignoredで成功しました。修正後のWindows native CI結果、release、Issue #3のクローズは本記録時点では未確認・未実施です。

## Issue #8: HTTP停滞対策（v0.1.3）

接続別のHTTP期限を共通化しました。会話・要約は無受信600秒（0で無効）、embeddingは要求全体60秒、モデル一覧は同設定と20秒の短い方です。ヘッダー待ち・本文・エラー本文を対象とし、timeoutには段階・経過・設定名を残します。索引は既存retry/pauseへ渡し、検索には呼出し元切断・owner停止を伝播します。TUIは30秒以上の無受信を既存footerへ補足し、途中本文は復旧待ちでも保全します。新しい表・worker・queue・依存は追加していません。

`6aeac45` の標準checkは69群1,102 passed / 0 failed / 15 ignored。その後の `32e3359` はHTTPエラー本文の非永続受信通知だけを補強し、単体・HTTP関連473件と最終all-target strict Clippy・fmtが成功しました。対象を分けた証拠は [検証状況](../validation/acceptance.md) に記載します。高推論の実proxy測定はHTTP400で成立せず、600秒は変更可能な暫定既定値です。未受信時の自動retryは別Issue #7として分離しています。既定DB・設定・実行中owner・インストール済みbinaryは変更していません。

## レビュー対応goal

v0.1.1公開後、利用者の指示でレビュー対応を再開しました。製品はこのリポジトリ、非公開台帳・旧証拠監査は独立したローカルGitへ置きます。台帳に追加指摘19件も含め、古い定型完了文を個別根拠へ直し、反証や確認不足の親項目は検証待ちへ戻して再検証しました。旧hashを公開hashへ読み替えません。

索引選択・巨大raw参照・停止receipt・検索identity・末尾cursorに加え、復旧CASとTurn作成の共通化、LiveRegistryの所有境界、Core通知の表示責務、Turn境界SQLの索引化を実装しました。TUIは保存本文の取得まで受信済み表示を保持し、中断・ツール・エラーを構造化して表示します。長い出力の省略・折返しを含め、原文との位置対応を修正しました。

`f488196` の単体試験428件が成功しました。実WezTermセルで復旧→retry、複数tool、正式な終了記録のgroupとF6原文を確認し、現行UI経路のrelease負荷測定3回と実PTY14回も成功しました。画像取得はOS側の失敗で未実施です。条件は [検証状況](../validation/acceptance.md) に記録しています。標準checkは全68群・1,058成功・失敗0、台帳の全終端gateも成功しました。219項目は217完了・Windows実機なし2環境対象外で、判断待ちはありません。レビュー完了時点ではローカルcommitのみでした。利用者の指示により、後続の追加レビュー対応を含めてv0.1.2として公開しました。v0.1.1のtag・配布物は保持し、既定設定/DBを変更する操作は行いません。

## v0.1.2公開完了

受信本文の位置・重複表示、RAG rawの一括検証走査、管理画面の詳細表示、起動診断、macOSユーザー一時領域、Quit受付後のtool起動抑止を修正しました。Issue #3は観測のreceipt除外、現instanceの終端結果の期限切れ保護、`operation get`への照会統合で対応しています。追加レビュー7項目は全件の検証を終え、判断理由は [判断記録](decisions.md) に残しています。

`~/.local/bin/shellboy`も公開済みmacOS版0.1.2へ更新し、配布版とのSHA-256一致とhelp/versionを確認しました。設定・既定DB・利用中のprocessは変更していません。次回起動から新バイナリが使われます。schema v9更新後は旧版で同じDBを開けないため、戻す可能性がある場合は起動前に整合backupを用意してください。詳細はリリースノートを参照してください。

## v0.1.1公開完了

v0.1.0以降の修正を、検証済みcommit `e55da58` のtag `v0.1.1` として公開しました。最終Responsesの採用と受信済み本文の保持、Windowsの隠し環境変数、Unix IPCの自動配置、Enter直後の送信状態・診断が対象です。3 OSのnative CIはWindows 925件、macOS/Linux各1,025件成功。Windows x64・macOS ARM64・Linux x64のrelease buildと起動確認、全archiveの公開ダウンロードとSHA-256照合も成功しました。初版のtag・配布物は置換していません。

ローカルの `~/.local/bin/shellboy` も、公開済みmacOS版を検証して配置しました。当該リリース時点の `shellboy --version` は0.1.1でした。実行中processの停止や設定・履歴の変更はしていません。CI・配布物の確認範囲は [検証状況](../validation/acceptance.md) に記録します。

## Enter直後の送信状態

ローカル試用用に `796437e` の開発ビルドをユーザーの `~/.local/bin/shellboy` へ配置し、ビルド元とのSHA-256一致、配置後のhelp/versionを確認しました。未作成だったShellboy設定へ既存のLiteLLM接続設定を引き継ぎました。旧履歴の移行や実行中processの切替はしていません。

Enterを押した時点で既存ステータス行に「送信受付中」を表示し、同じアニメーション時計で動かします。保存成功後は対応message IDを履歴で確認するまで「保存済み・表示待ち」を表示します。すでにRun/Turnが進んでいる場合はその段階を主表示に維持し、表示待ちを併記します。複数送信・経過時間・失敗時の入力保持と、通知順序の前後・高速完了・会話切替を扱います。

既存の有限診断writerへmessage_sendを追加し、draft ID/revision・実際のoperation ID・保存message IDを関連付けます。保存成功をUI通知前に記録するため、保存前の待ちと通知・履歴・描画側の問題の切り分けに使えます。本文・添付pathのログや新しいCore状態・表・workerは追加しません。設計は [実行状態表示](../design/tui-activity-indicator.md)、調査手順は [診断ログ](../guides/recovery-and-storage.md#diagnostic-logs) を参照してください。

macOSで対象8 suiteの441 passed / 0 failed / 3 ignored、strict Clippy、fmt/diff、同梱docs検証、staged秘密情報スキャンが成功しました。詳細と未実施範囲は [検証状況](../validation/acceptance.md) に記録します。修正はv0.1.1へ含めて公開しました。利用中ownerは変更していません。

## 初版公開後のストリーム修正

途中の受信JSONと最終responseの差だけで復旧待ちにする独自照合を廃止し、検証済み最終responseを採用する方針へ変更しました。途中・最終の差は保存証跡と本文を含まない診断ログへ残し、ツールは最終responseの採用成功後だけ実行します。不正な最終応答・通信失敗等は既存の復旧対象です。

受信済み回答と平文推論を復旧待ちでも参照できる表示、再起動後の保存原文、全受信記録を辿るTUI `/received` を追加しました。成功時のメタデータ差だけでは回答を二重表示しません。既存worker・表・Core状態を増やさず、Thread削除後は従来のGCで本文を回収します。

修正sourceはcommit `d170da6` です。macOSの標準チェックは全68 suite、1,008 passed / 0 failed / 15 ignoredで成功しました。最終表示コードのstrict lib Clippy、同梱docsの33 CLI確認/13 guides/3 categories/116 links、秘密情報スキャンも成功しました。詳細は [検証状況](../validation/acceptance.md) を参照してください。公開済みv0.1.0の配布物は変更していません。会社のWindows・社内API proxyによる実機再検証は未実施で、以下の初版検証結果とは区別します。

## Windows隠し環境変数の修正

[Issue #1](https://github.com/tya5/shellboy/issues/1)へ対応し、`=::`、`=ExitCode`等を含む継承環境をshellへ渡せる検査へ変更しました。空名・NUL・名前の途中の`=`は引き続き拒否し、診断へは値を含めず変数名だけを有界・escape付きで表示します。環境値の`=`やUTF-16 code unit、設定envの名前制約は維持します。

macOSで共通UTF-16組立の4試験、対象strict Clippy、fmt/diffが成功しました。Windows専用のPowerShell起動回帰もv0.1.1のnative CIで成功しました。修正はv0.1.1へ含めて公開しています。詳細は [検証状況](../validation/acceptance.md) に記録しています。

## WSL/LinuxのIPC起動条件の修正

[Issue #2](https://github.com/tya5/shellboy/issues/2)へ対応し、XDG_RUNTIME_DIRが使えない環境でもOS一時領域に専用0700 socket directoryを自動で用意します。固定hashや保存先祖先の権限への依存を除き、接続両側のpeer uid照合、モデルshellへのSHELLBOY_SOCKET伝播、既存endpoint.json経由の人向けCLI接続を揃えました。別data-dir指定やinstance不一致で別ownerへfallbackしません。

mkdir前に予定pathを記録し、locatorのみ・空directory・bind後の各段階で落ちた場合も次回起動で検証して回収します。別owner・改変file・symlink・未知の内容は削除しません。Unix保存先は0700へ限定し、親の権限は変更しません。macOSで対象5 suiteの430件、umask002/XDGなしの複合条件の追加確認、strict Clippy、同梱docs検証が成功しました。詳細は [検証状況](../validation/acceptance.md) に記録しています。Linux native CIもv0.1.1で成功し、配布物を公開しました。WSL実機・別uidの実processでの確認は未実施です。

## 初版公開の完了範囲

- package・実行名・Rust参照・環境変数・既定保存先・製品名付き識別子をShellboyへ統一しました。旧名や旧保存形式の互換は追加していません。
- 利用者指定のMIT Licenseを追加しました。既存のインストール・設定・保存データは変更していません。
- 既存履歴はローカルに保持し、公開用には当初選別した320ファイルから独立したGit履歴を作成しました。非公開資料・過去レビュー・個人の画像やログは同梱していません。
- 未統合だった復旧表示修正を別commitで取り込み、元の保存JSON・完全値のコピーを維持しました。
- 公開用ソースでfmt・全target Clippy・67テスト群を実行し、982 passed / 0 failed / 15 ignoredでした。同梱docsのオフライン確認も成功しました。
- 公開用Gitの全履歴をgitleaksで検査し、検出0件でした。詳細は [検証状況](../validation/acceptance.md)、公開範囲と判断は [公開構成](publication.md) と [判断記録](decisions.md) を参照してください。

接続ごとの `ssl_verify`（既定true）を初版へ追加しました。HTTP(S)プロキシ/NO_PROXYはライブラリの既存環境変数を使い、設定ガイドにBash/PowerShell例を記載しています。TLS変更後のnative CIはWindows 891件、macOS/Linux各986件が成功しました。配布物は3 OSでrelease buildとhelp/versionを確認し、全archiveの公開ダウンロードとSHA-256照合も成功しました。後続のWindows試験待機上限調整は製品コードを変更しておらず、別commitの検証として [記録](../validation/acceptance.md) します。

改名前の作業履歴と公開用の新履歴は分離しています。名称変更・公開準備は旧goal全体の完遂とは扱いません。レビュー対応goalはv0.1.1公開後に再開しました。

Windows/Linuxのnative検証はGitHub Actionsで実施しました。実provider API、実IME・OS clipboard、各端末GUIの再検証は今回未実施です。既知の制限は [一覧](known-limitations.md)、レビュー台帳は [運用](maintenance.md) に記載します。

## Guide follow-up (#67, 2026-10-30)

Documentation only: the delegation guide now gives the parent/user the completed
child retention decision, preview-before-delete procedure and usage/audit tradeoff;
the User Guide fixes `at least 100ms`. The English shell guide contains a macOS
Seatbelt wrapper checked through a real synthetic model shell and isolated owner,
with direct-write/network tests, owner CLI calls and process-group stopping.
The English/Japanese User Guides link to it. Linux bubblewrap capability passes
an Ubuntu branch-only probe, but its complete proxy/IPC wrapper is deferred and
no executable Linux recipe is claimed. Windows gives unverified least-privilege
account/ACL, egress-policy and VM alternatives, not a shell-wrapper recipe.
See [verified and unverified scope](../validation/acceptance.md#guide-follow-up-67).
No Rust code, installed binary, real database, real provider or Release changes.

## First-run configuration guidance (#69, 2026-10-30)

Standalone `config init` exclusively creates the bundled commented template at
the selected path and leaves existing files/symlinks intact. `config check` needs
no owner/database, strictly loads that path, reports missing defaults/credential
variable names without values, and only GETs the bounded model catalog. API-root
suffix errors and 404 explain `/v1` versus `/v1/responses`; exact template
placeholders remain unfinished setup, not a ready configuration.

The existing empty welcome and send/recovery notices show Japanese setup facts,
path, minimal example and next steps; the welcome remains visible after a
rejected unsaved first send. Rendering architecture and source/history semantics
are unchanged. Guides (including the Japanese User Guide) and installer output
use init -> edit/set environment -> check -> restart/start. Keyless loopback
configuration and precedence are documented. AGENTS existence display is deferred
because it needs worker-fed observations and overlaps #41. No schema, toolchain,
provider login, interactive wizard, real-provider tests or Release changes.
See [validation](../validation/acceptance.md#first-run-configuration-69).

## Chat Completions conversation dialect (#64, 2026-10-31)

Connections select `api=responses` (default) or `chat_completions`. One HTTP-edge
adapter maps stateless requests/replay and bounded SSE into the existing Core
contract. Storage, schema, lifecycle, tools and retry/reduction/recovery remain
shared; only common input-character diagnostics delegate dialect projection to
the client. Catalog/check results disclose API and unsupported features.

Synthetic wire and loopback checks cover text, grouped fragmented tools and tool
results/images, reported/absent cache usage, length/incomplete/EOF, controlled-clock
timeout, 503/429 retries and explicit context reduction through real Core. Saved
usage and the shared F6 field projector retain cached-token facts and unknowns.
Usage received before a missing DONE is retained on failure, without adopting
incomplete output. The full local standard check (RUST_TEST_THREADS=2) passes,
including unchanged Responses tests. Ordinary exact-source native CI remains a
separate integration gate. No provider is live-tested; Gemini/caching and vendor
reasoning/tool metadata remain unverified/unsupported as documented. Anthropic's
OpenAI facade, extra_body/cached_content, native vendor APIs and provider login
are outside this version. No installed binary or real owner/data is changed.

## Chat wire tolerance review (#64 / #68 D-010, 2026-10-31)

The edge adapter accepts complete stop-terminated tool calls, repeated full
declared shell names, missing call ids derived stably from response id/index,
and omitted choices on usage chunks. Original finish reason, source identity,
derivation/repetition/omission facts are retained in output-item metadata so
normal Core persistence keeps them. Core execution, groups, storage and retry
policies remain unchanged. Incomplete calls and missing both identities are not
repaired. Four separate synthetic traces and negative/replay/persistence checks
pass locally; standard local validation and final native CI are separate gates.
No real-provider test, installed binary or user configuration is changed.

## OSC7501 terminal status (#54, 2026-10-31)

Default-on ui.program_status publishes generic root and at most32 nonidle Thread
records through the existing terminal writer between frames. Existing
activity::classify remains the only lifecycle classifier; no conversation/status
row rendering, worker/process/poller/queue/table/dependency is added. Aggregate
counts include overflow; done/seen handling is ephemeral and acknowledges actual
selected UI snapshots. Historical completion is not invented as new unseen work.

Local unit/transport and native disposable-PTY checks cover grammar/base64/UTF-8,
controls/bidi/format removal and all byte/id limits, all phase mappings/priority,
counts beyond32, diff suppression, eviction/idle/root clear, strict off mode,
selection acknowledgment and model-shell OSC isolation. tmux3.6a isolated-parser
smoke ignores a valid OSC report without corrupting printable text. This does
not qualify receiver GUI behavior: kitty/cmux/herdr, Terminal.app and WezTerm
visual acceptance remain unverified. Standard/rebased native gates are separate.


## OSC7501 review follow-up (#54, 2026-10-31)

The projection now opens a short-lived read-only SQLite connection inside the
existing two-slot presentation blocking pool, under existing frontend read
admission. It does not enqueue projection SQL on the persistence worker. One
read transaction keeps aggregate rows, retained titles and seen pruning on a
single snapshot; the connection closes after each read. A failed projection
preserves the last published snapshot/seen identities and marks status dirty
for retry at the existing coalescing opportunity, without another Changed event.
No schema, lifecycle classifier, worker, poller or frame/drawing change is added.

Focused native regressions pass for failure/retry and 10,000 synthetic Threads
with 9,999 Runs/Turns/model attempts while the persistence worker holds an
uncommitted update. Ten read-only projections take 100.828-120.397ms each
(mean 110.796ms) on native macOS ARM64/Rust 1.99.1 debug; these are observations,
not latency gates. The full metadata scan remains O(Thread count), now off the
writer queue. The full local standard check passes 1,737/0/32, layout 93, Python 7,
fmt and strict all-target Clippy; the disposable-PTY on/off/shell-OSC regression
passes through this reader. Final rebased/native CI remain separate gates.
Physical receiver behavior is not newly qualified by this fix.


## Semantic history retrieval guidance (#71, 2026-10-31)

Agent Guide now gives five concrete uses for indexed meaning, including recovery,
repeatable work and decision rationale across conversations. It distinguishes
known-ID/current-Turn reads, query-embedding cost, global versus Thread scope,
index coverage and historical evidence versus current user authority/state.
Omission notices retain keyword retrieval and add semantic history search only
with both embedding settings. No search is executed by the notice. The subsequent required4 switch below
controls automatic indexing independently of these retrieval suggestions. The one-week manual observation plan is recorded
in issue71 comment6535408537; rollout, not merely main CI, starts the window.
Native macOS ARM64/Rust1.99.1 focused tests and full local standard check pass
(1,739/0/32, layout93, Python9, fmt/strict Clippy). New tests use60-second watchdogs
only, never latency assertions. Final rebased source and three-OS CI are separate
gates. No paid provider query, real user data, new telemetry or worker is involved.


## Independent history-index switch (#71 required4)

indexing.auto_history is a strict bool, default true. False blocks new automatic
node/raw authorization and holds already pending automatic jobs/bootstrap inputs.
Existing vectors stay queryable; explicit backfill/rebuild/probe, prepared-failure
retry and standalone RAG remain available. No worker/table/queue is added.
HistorySearch returns an items/auto_history/degraded/scope_status object (not a
bare array), exposing potentially missing newer sources. Keyword is unchanged.
Index status and config check show the flag; one-week observation decides whether
to change its default later, not whether to remove embedding configuration.
Native mock tests and full standard check pass; actual usefulness still needs
the post-rollout week. Active-index-only deletion has no existing CLI; the guide
states inactive-space GC limits rather than recommending unsafe DB deletion.

## #41 D2-only latest-main integration (local, 2026-10-31)

37e0929 integrates reviewed D2 through4ce6913 with main7393ccb. E/F/G source
and migrations15/16 are absent; conversation schema remains14. #71 index policy
and #73 bounded summaries remain intact. Exact-source standard recheck passes
1827/0/32, layout93/Python9/fmt/strict all-target Clippy. The first standard
failed an existing parent-shell PTY diagnostic assertion after durable cleanup;
the same-source focused rerun and full standard rerun pass. No causal fix or
intermittent-failure diagnosis is claimed. Main three-OS CI and current-source
long measurements remain unverified; no push or installation was performed.

## Index-status review follow-up (#71)

IndexStatus defaults its additive policy fields on decode only (auto_history
false, held_auto_history zero); actual owner configuration remains default true.
Status separates automatic pending authorizations/bootstrap/jobs held by the off
policy into held_auto_history, leaving explicit pending and running/failed/done
unchanged. Space selection retains its prior scope. No queue/schema/worker,
indexing admission, history-search output shape or installed binary is changed.
Focused mock and wire tests pass; final standard/rebased and native CI are
separate gates. Existing seven-day observation remains a reviewer rollout task.

### D2-only latest mainb581283 qualification

2e6973d retains latest #71/#73 corrections and reviewed slow-runner wait
watchdogs, with no E/F/G or migrations15/16. The new exact-source macOS standard
exits0:1835/0/32 (lib915/integration910/termination7/crash3), layout93/Python9/
fmt/strict all-target Clippy. Both native parent-shell cleanup variants pass.
This does not explain the earlier intermittent missing-signal diagnostic.
Local main contains D2 only; push and main three-OS CI remain unperformed.

### E-only readonly admission follow-up (qualification pending)

The isolated E increment now collects visible current-view/browser patches and
explicit browser pages through short-lived query-only WAL snapshots on the
existing finite presentation pool. One shared progress permit covers raw reads;
paired facts use an admission-time sequence. Hidden receipt delivery and CLI page
semantics are unchanged. Focused held-writer, cancellation, stale-snapshot and
transient-error tests have been added but not yet executed for this source.
Canonical initial-page title/excerpt scans remain a known cost; no global SQL or
P3/P5 performance success is inferred. Main admission and native/3-OS evidence
remain pending independent review.


### #41 E-only candidate after delegated-reviewer main update

Work is isolated on `issue-41/e-admission`; F/G and schema15/16 are absent.
Main4a6b839 is merged, retaining #71/#73 and the #54 conditional tick. Visible
conversation/browser patch and explicit browser-page reads now use finite
readonly snapshots rather than the persistence queue. The public E admission
ledger is in `issue-41-plan.md`; functional proof and P3/P5 measurement gates are
separate rows.

Native macOS PTY checks pass at80/140 columns in dark/light/NO_COLOR using
synthetic stores and no API requests: external rename, unloaded addition with
stable selected screen anchor, deletion and normal shutdown. These are terminal
captures, not physical Windows UX or a performance measurement. The first harness
incorrectly expected an inserted row above the retained viewport anchor to be
painted immediately; the corrected check requires the new count and stable
anchor before navigating to the new row. A separate cleanup predicate race in
the harness was also corrected; neither failure was hidden as a product fix.

Initial standard check passed1880/0/32. During final harness-level #77 alignment,
one intermediate run failed strict Clippy on duplicate helper registration;
that wiring is fixed. The next complete run exposed an existing first-send
fixture equating a pending-derived title with path admission (914 integration
successes/1 failure). A deterministic readonly pre/post-admission test and an
explicit admission wait are being qualified; no final-candidate success is yet
claimed. Preserve both failed logs. E is not pushed. Long P2/P5 tooling remains a
separate local branch, including a P5 window with List actually visible.


### #41 E + main #75 qualification

Sourcea0d8865 includes main15037c1 and passes the complete native macOS standard
check:1891 passed/0 failed/32 ignored (lib965/13 ignored, integration916/17,
termination7/1, crash3/1), layout93, Python9, fmt and strict all-target Clippy.
The deterministic pending-title/admission regression and the corrected first-send
fixture both pass. The earlier failures remain recorded above; this result does
not erase them. Main #75 ordinary three-OS run41157762817 also succeeds, distinct
from this local E result.

E itself adds no schema change; #75 supplies schema15. Later F parent/view-lookup
migration proposals must be renumbered at admission (currently16/17). Final E
native binary qualification is being repeated after the merge. E remains local;
P3 comparison and full P5 windows are pending. Required copy/paste/code-block and
image discovery additions are tracked under G-C1–G-C6, without G implementation.


### E+#75 native follow-up

The explicit `cargo build --locked --bin shellboy` at sourcea0d8865 and all six
native macOS PTY cases pass after the #75 merge (80/140 × dark/light/NO_COLOR).
The binary SHA-256 is8cd9c247d4deb445c0789eaa7ed499b88d1830a7ff86000e78d300a46a599bbf.
Real CLI rename/add/delete updates the open List without manual reload; adding
an earlier row retains the selected screen anchor, changes the count, and makes
the new row selectable by Up. Every fixture exits0; no paid/default-store or
clipboard action occurs. This supersedes the pre-#75 native scope for these
specific behaviors, not physical Windows UX or full performance acceptance.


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


### E CI comparison reported; main admission remains open

[Full source-qualified values and ordinary CI failures](https://github.com/tya5/shellboy/issues/41#issuecomment-6538392801)
are reported for run41160746679: dispatch-time main912b2e2 versus candidateCBC.
All12Unix before/after pairs have valid600s P2 /60s P5/P5-list windows and source /
harness /binary witnesses. Ordinary macOS succeeds; Linux1890/2/31 and
Windows1769/1/24 fail. The overall run remains red; native job success is only
fixture validity, not acceptance of every performance target.

All24windows have0UI read-task admissions,0UI writer jobs and0readonly opens;
all16P5windows have0draws. P2 has600draws/600s, but macOS80 has maximum2draws per
1s bin in both versions (main6 such bins, E35). Linux P5 attains about50commits/s;
macOS observes16.62–17.77, below the40commit condition, with multiple retained
lines per saved chunk. Do not replace committed batches with line counts or
quietly reinterpret strict redraw/CPU targets. Linux P5 CPU rises0.0720–0.7816pp
in this single comparison; no causal regression or no-worse guarantee is inferred.
AttachmentService::collect_managed is recorded as an unclassified maintenance
caller20times/P2 and2times/P5 in both subjects; all DB work is not zero.

Separate E-only local cut68304cc includes latest mainc950b44 and both CI follow-up
repairs. Its complete native macOS standard passes1891/0/32, Python11/layout93 /
fmt/strict Clippy. It has not been pushed or qualified by new Linux/Windows CI.
Its performance is not relabelled with CBC's measurements. Remote measurement
branch staysCBC; no main push, release, install or default-data change occurred.
P3, Mac40Hz qualification, strict clock-bin interpretation and F/G remain open.
Claude's later main-admission approval is required; #41 is not complete.

## Shared test watchdogs (#77, 2026-10-31)

Non-#41 fixture guards now use tests/support/watchdog.rs: one60-second budget,
label/call-site diagnostics, synchronous barrier/PTY guards and explicit virtual
clock tests. The classifier, product deadlines/graces, schema and dependencies
are unchanged. File groups are committed independently. Short quiet windows use
post-operation channel/connection counts or explicit blocked-future polls;
attachment preparation now waits for existing Changed notifications. Native PTY
capture waits for actual labels/colors, drains output while awaiting saved index
state, and does not infer idle from a short no-output window.

Five native force-kill milestones exercise saved-result retention, uncommitted
rollback, interrupted/not-started repair and idempotent reopen. Unix SIGKILL was
qualified locally; the Windows Job-object path awaits native branch CI.
The standard layout gate now runs the lexical test deadline policy and its
reasoned, fingerprint/count-bounded allowance list.135 existing occurrences in
#41-owned files remain deferred, not fixed;14 deliberate shared-guard, injected
clock or non-gating measurement occurrences are documented separately. #41 was
notified; only minimal cfg(test) lib-module wiring overlaps its current files.
Local targeted tests and Python mutation tests pass; final full/rebased checks,
two complete native branch runs and main CI are independent pending gates.

## E canonical-main integration checkpoint (2026-10-31)

Local E0b7bd73 includes main0d4f63a (#77 shared watchdog policy and #79 managed
paths) through79d8be2. Complete native macOS standard check passes1904/0/32,
Python18/layout93/fmt/strict Clippy. See acceptance for per-target counts and
exact-source limits. E8–E10 ledger rows now distinguish repaired local success
from publishedCBC's failed Linux/Windows jobs and partial P2/P5 qualification.

Latest #41 comment6538457249 is tracked as B-S1–B-S3: one item-kind spacing
policy, nonselectable padding with consistent scroll/focus geometry, and80-column
PTY/P1 proof. It is an optional separate B presentation follow-up after E,
not silently included in E or treated as implemented. F/G remain independent.
Remote measurement branch remainsCBC; subsequent publication/main admission
awaits delegated-reviewer approval. No installed binary or user data changed.

## P3 evidence correction during E follow-up (2026-10-31)

Retained original baseline/candidate SQL proves that the historical B+C P3
fixture used a completed Run, despite its record saying live. Corrected the
qualification text and added an explicit limit; original measurements remain
completed-Run observations. New E P3 must record actual lifecycle states and
List/selected-conversation consumers. This documentation correction does not
change frozen CI candidate7c6f4d6 or infer any pending test success.

## Approved E repaired-source CI launched (2026-10-31)

Reviewer Claude explicitly approved issue-41/e-ci-followup77 at7c6f4d6, ordinary
three-OS checks and formal Linux/macOS P2/P5 at both widths. Pushed only that
branch; main and oldCBC branch remain unchanged. The exact candidate is frozen.
Active corrected workflow:41166258538, baseline0d4f63a6bcf90fa9d8b30d8598f7b8e8ca8e52bd,
candidate7c6f4d6e4ee12f0e6bd906504626d781ba751c13, P5 producers3 both subjects,
P2 producer1. Existing Windows test-performance job stays disabled. Windows
native TUI fixture still explicitly unavailable, not a native performance pass.

Initial41166177038 used a short baseline SHA; checkout interpreted it as branch/
tag and failed before measurement. Preserved that failure and cancelled duplicate
ordinary jobs, then corrected only the input to the same full commit SHA. This is
an invocation correction, not a retry that converts a failed product assertion.
The new run has passed checkout/instrumentation and is building measurement
binaries; ordinary Linux/macOS tests and Windows Clippy are in progress at this
checkpoint. No paired-snapshot or P2/P5 success is claimed yet. Results must
separate producer3 from the original producer1 run41160746679. Main admission
still needs separate later review approval. No release/install/user-data change.

Private P3 measurement preparation uses two additional detached checkouts and
synthetic128-node/50-tool/50-Thread data with asserted live Run/completed Turn.
It will compare direct refresh+explicit List read with E's paired read and count
writer closure time separately from readonly connection lifetime. No P3 result
is inferred from its compilation or from the parallel CI windows.

## E repaired-source branch checks green on3OS (2026-10-31)

Ordinary jobs in41166258538 pass at7c6f4d6: Linux1905/0/31,
macOS1904/0/32, Windows1780/0/24. Artifact source hashes and the actual
16-mutation paired-snapshot success line were verified on all3. CBC's original
Linux/Windows failures stay recorded; the Linux raw-save fixture now also passes.
Formal Unix P2/P5 remain in their acknowledged observation windows. Report values
separately for producer3 versus original producer1; no cross-run CPU attribution.

P3 preparation is moving to normal-release subject binaries so cfg(test) helper
paths do not affect the measured production read pipeline. Preserved and stopped
the initial libtest-only build before any accepted observation; no zero-test
selector or compilation is counted as P3 success. The normal binary uses only
private temporary hooks, asserted synthetic state/population, per-sample saved
title changes and the shared60s deadlock guard. This is a direct read-pipeline
cost fixture, not a UI event-loop or future F/G/all-consumer performance claim.

## E P3 direct-read observations retained (2026-10-31)

New E qualification record documents source-matched normal-release30-sample
read-path observations, including higher after wall time and0 writer/1 readonly
connection. It explicitly leaves P3 open because service startup/caller scope
is not yet matched between legacy CLI and paired refresh. Next P3 iteration
must initialize the same services, classify actual closures and verify saved
lifecycle facts after observations. It must not substitute direct-read timing
for actual Changed-to-paint or future F/G/global coalescing. The first wrong
page-count assumption and stale shared-target build were rejected and retained.
No product/runtime format change or main push was made for the measurements.

## E producer3 formal comparison reported (2026-10-31)

Approved frozen7c6f4d6 workflow41166258538 is entirely green. Ordinary3OS repair
and full12pair/24window witness checks pass. P5 all16 windows meet40commits/s,
including Mac53.98–57.05 (Linux150), with0 display reads/draws. Full table,
originalproducer1 separation and limits are in E qualification and #41 report
6539050643. P2 strict-bin/CPU and P3 matched-services/caller gates remain open;
F/G and optional spacing remain independent. Continue local matched-P3 work
while the delegated reviewer considers results. E main admission is not approved
by this CI result alone; main and installed binaries remain unchanged.

## New mandatory owned-work requirements tracked (2026-10-31)

Latest #41 comments through6539059651 are recorded as D3-M/L/C/N/W rows in the
plan, including superseded box/state-suppression proposals. Final heading is
`◉ 抱えている作業`, all row states remain visible, role colors are shared,
row capacity becomes bounded configuration, and saved wait conditions/deadlines
and notification source navigation require completion. They are not included in
E7c6f4d6 or covered by its default-three-row formal results. Preserve current wait
0=immediate/default30000ms semantics; a comment's infinite-wait suggestion is not
adopted as a contract change. Design/implementation and maximum-capacity/native
proof remain independent pending work; no new Core table is justified.

## User-approved #41 scope correction (6539106715)

#41 now finishes at the existing E/F/G main admissions plus their ledgers/P2–P6
measurements. Added display work is transferred to #83–#87, owned by Shellboy's
work thread; #85–#87 wait until F/G land, #83/#84 may proceed independently.
The plan's G-C/B-S/D3 inventories are marked transferred rather than left as
Codex completion gates. No transferred feature was implemented. Preserve those
other threads' future main changes; keep the frozen E CI candidate unchanged.
E main admission is still separately approval-gated after producer3 review.
Current local work remains E's matched-services/caller-classified P3 measurement.

## E own P3 scope qualified (2026-10-31)

Matched services/caller components and actual real-CLI/Changed/frontend/drawn
view at0b7bd73 now qualify the E selected+List scope. Actual16 large-fixture
mutations each use1 RO snapshot,1 shared-sequence observation/patch and0 List
reload, with p95 observed-event-to-draw496.6643ms. The direct old work comprises
2 UI writer closures plus1–2 index scheduler reads; E has0 UI writer/1 RO.
Read latency is not advertised as lower; exact costs and environment limits are
in E qualification. Full F/G combined-consumer P3 and P2/P4/P6 remain future
original #41 work. #83–#87 additions stay outside this assignment.
Next: reconcile latest main (#82), complete the local combined-source standard
check and await the separate E main approval. No additional push/install/data
change. Archived F extraction points are mapped privately without touching its
combined branch or beginning G publication.


## Unix owner-death shell lifetime (#82, 2026-10-31)

A per-execution native guardian holds a close-on-exec owner lifeline and a status
socket, reserves the execution PGID with its live PID, and waits outside both
model and owner groups. EOF requests group KILL. A short-lived setup child is
reaped before publication; no runtime worker, queue, table or dependency is added.
The owner and guardian each retain two FDs per execution; launch-only descriptors
and native ownership/cleanup bounds are recorded in the Shell design.

Unix restart records interrupted active shells as failed with
previous_instance_interrupted_os_state_unverified, without inventing exit/signal
or confirmed group cleanup. Existing terminal outputs and Windows startup/Job
handling are unchanged. Normal owner Ctrl+Q/SIGTERM routing and TERM/grace/KILL
policy are preserved; raw shell status/reap acknowledgment is native-adapter work.

Native macOS mock/real-process tests pass for two independent shell groups under
owner-PID and owner-group KILL, real owner restart with no replay, natural exit /
late stop, exec failure/script fallback, and normal signal/PTY shutdown. Direct
Bash signal/exit oracles also pass. Full local standard checks have passed; final
rebased checks and Linux/macOS/Windows CI remain separate gates. No installed
binary, real owner/data, release or paid provider is used. Escaped groups and
stop-time guarantees remain outside scope; no stored-PID cleanup is attempted.

## Typed slash commands with pasted arguments (#84)

The composer tracks a transient manually entered leading prefix. A complete
typed command name still dispatches with pasted arguments; pasted names remain
literal and show a keyed warning/retyping hint. Long paste folding and explicit
send remain unchanged. Core, protocol and persisted draft formats are unchanged.
The minimum version omits a confirmation dialog and per-character provenance;
reloaded/recalled source text stays conservative. Local standard checks and
eight native PTY sessions pass; native CI/integration are tracked in #84 and
acceptance, separately from unmeasured P1 latency and physical terminals.

## Latest-main E local preparation (2026-10-31)

Main2327636 (main CI41171514740 green) includes #79/#82/#84 and is merged into
the local E admission candidate. The #84 leading-command provenance/input paths
are retained; no #83–#87 feature is implemented by this work. Conflict resolution
only concatenates existing decision/status/acceptance records; Rust auto-merges.
Combined-source standard check is next. Published measurement7c6f4d6 remains
frozen; main, installed binaries and user data are not changed. The new merge
will have its own test/source record and does not inherit exact-source timing
claims from0b/7c. E publication still requires the promised separate approval.

## F local planning boundary

A dedicated F-only preparation branch based on E10d6df8 now carries the F1–F16
requirement/proof ledger. It is planning only: no F implementation or publication,
no G import, no transferred display work. Parent E remains pending its combined
standard result and separate main approval. Before F admission, update to the
actually admitted main and recheck schema/index numbering. Old combined-source
results are not evidence for this branch. This preserves main admission order
while making the next reviewable unit concrete during independent E checks.

## F session-state primitive local draft

On the F-only branch, copied the existing pure Watch/session state primitive
from archivea410fb3 into ui/watch and registered the ordinary UI module. It
contains no I/O, Core storage or new command. No Watch action/read/UI mode is
exposed yet; this is not a usable-F or admission claim. Focused ui::watch tests pass7/0/0 on native macOS (990 filtered out); this
is the isolated state primitive, not the full standard or a usable Watch screen.
E branch/main/public measurement refs remain unchanged. The primitive must later
absorb relevant archived corrections and the F ledger gates before publication.


## F saved-summary primitive local draft

The F-only preparation branch now shares saved Run/Turn activity decoding and
optional summary identities with future readonly lineage/Watch consumers. Public
ThreadSummary output and the exact-ID query boundary are retained. Native macOS
focused `cargo test --locked --lib control::db::thread_summary::` passes 3/0/0
(994 filtered out), including saved identity assertions and bounded query-plan
coverage; formatting passes. This is not a full standard check or a working
Watch screen. Two dead-code warnings identify helpers/identity fields whose F
consumers are not wired yet; resolve them through actual consumers before the
strict Clippy/admission gate, without suppressing unfinished work. No schema,
new public operation, publication or user-data change is included. E admission
remains separately approval-gated; #83–#87 remain outside #41.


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


## F Watch page-generation/session primitive

Ported the archived pure session generation/pruning/completion-evidence helpers
and bounded descendant labels. A generation change can retain the open-session
read rows while rejecting late old-generation details; a new session clears
that retention without erasing seen identities. Unknown/exact-zero/truncated
counts remain distinct. Native macOS `cargo test --locked --lib watch` passes
30/0/0 (997 filtered):9 session/UI tests,9 detail-reader tests,9 discovery-page
fixture tests and3 shared-helper tests. This includes2 new state tests. The new
retention fixture now observes the visible row before opening it, matching the
actual retention contract; the initial missing-observation failure is retained.
Watch frontend/overlay wiring and native UI proof remain pending.


## F bounded slow-lineage diagnostics

The existing bounded diagnostics writer accepts a single numeric/boolean
LineageQuerySlow aggregate only at >=50ms, with at most2 roots/514 discovered
witnesses and saturating elapsed microseconds. Fast reads log nothing, and
ordinary events omit the optional payload. No content, per-descendant event,
new queue or worker is added. Native macOS `cargo test --locked --lib diagnostics::`
passes6/0/0 (1021 filtered), including existing history transition-only logging,
shutdown, usage and repair diagnostics. The new async test uses the common60s
watchdog. No actual slow workload or P4 timing gate is claimed by this test.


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


## F private exact-target action boundary

The F candidate adds private ExpectedRun/RunAction guards around the existing
canonical stop/retry transaction and operation receipt. The displayed latest
Thread/Run/Turn/generation is compared atomically before dispatch; replay retains
original effects semantics. Output ownership is checked on a readonly display
snapshot. An existing live-marker accessor admits at most128 Watch executions
without a database query, new worker or queue. No public CLI/wire or saved table
is added. Core owns this narrow guard because a frontend precheck cannot close
the read/write race.

On the combined prepared runtime source, all5 mutation-guard tests pass as part
of the standard check: exact stop/retry, no repeated replay effects, replacement/
generation/deleted/invalid witness rejection, absent-Turn and rollback cases.
The new tests use the canonical60s watchdog. This evidence describes the combined
F runtime tree, not every intermediate extraction commit in isolation.


## F runtime UI/broker connected locally

The prepared F runtime connects List/Watch mode, scoped discovery, actual painted
row/parent witnesses, visible clocks, session unread state, exact confirmations
and wheel routing. Current conversation, browser and descendant tickets share
the existing single progress lane/readonly snapshot and500ms admission; E's
same-deadline priority is retained. Changed/overflow events drive bounded scope
proof or resync; output hints compare only visible in-memory execution markers.
UI detail/count adoption is fenced by visibility, generation and read sequence.
No G forms, inspector models or transferred #83–#87 features are included.

Standard checks on the combined prepared source pass1981 Rust tests/0 failures/
35ignored, Python18, layout93, watchdog policy, formatter and strict Clippy on
native macOS/Rust1.99.1. This includes an actual blocked-writer test pairing the
selected view/browser with an unowned descendant count in one read sequence,
all10 Watch widget/integration tests and the5 private mutation tests. Exact
source/proof and remaining native/performance/guide gates are recorded next;
local success is not F main admission or native Windows/physical-terminal proof.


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


## F actual scoped Watch/CLI proof

An actual separate CLI/local IPC/Control/Frontend/Ratatui fixture now covers
unowned descendant admission, parent-title dependency, recovery and terminal
counts without candidate-page reload or parent-conversation reload. Metadata,
painted details and counts share one sequence. A real confirmed retry packet is
delayed across a separate CLI retry/recovery: the old generation is rejected
and exactly2 model attempts exist, with no third HTTP request. Action failures
now retain the action title and explicit unapplied status. Native macOS focused
case passes1/0/0 (939 filtered), using only loopback mock HTTP and temporary data;
observed event-to-paint477/496/494ms are observations, not performance pass guards.
Canonical60s watchdogs/readiness replace imported15s limits. This source has not
yet received a new full standard check or native three-OS/physical-terminal proof.


## F help/guide/completion preparation

Added explicit Watch/subscope completion candidates and help, keeping an exact
`/threads` completion first. Candidate prefix matching handles registered command
phrases without a hard-coded whitespace exception; other filter arguments stay
literal and #84's typed-command provenance remains in force. Help reports Alt+D
collision with configured send/newline keys. English TUI/User/Agent and Japanese
User Guide explain actions, unread/limits and CLI versus human-view scope.
Focused composer suite passes13/0/0 (1045 filtered) on native macOS, including
existing paste provenance and real Tab/help/dispatch contracts. The imported
help token check now validates consecutive command words, retaining exact-token
boundaries for names containing spaces. Full standard after embedded-guide
changes is pending. F work is saved separately while approved E admission takes
priority; no F main admission or installed/default-data change.

## E latest-main local checks complete

Merge10d6df8 includes main2327636 (#79/#82/#84). Standard native macOS passes
1915/0/33, Python18/layout93/watchdog/fmt/strict Clippy. The unchanged upstream
#84 actual-PTY checker passes8 configurations/80 captures using8 local mock
requests. Main-relative diff secret scan is clean. Combined-source qualification
and exact timing/OS limits are in acceptance; do not reuse old SHA timing claims.
E is locally reviewable and publication still waits for separate approval.
F has a separate local planning-only branch0d375f0 with F1–F16 requirement/proof
rows; no F/G code or transferred #83–#87 work is bundled into E. No additional
push, release, install or user-data change has occurred.

### #83 conversation rows: local qualification complete, review pending

Single EAW=N mark/label/color and spacing table; live/saved background shell
facts and saved-start clocks; factual notifications and Enter source navigation.
No Core/protocol/storage or #86 region rendering change. Standard check passes
1,887 Rust tests / 0 failures / 33 ignored; actual final native PTY passes
8 sessions / 56 completed screens across 80/140, dark/light/NO_COLOR/vt100.
Incremental P1 against main e933054: worst p95 5.135ms, largest delta1.747ms;
all three interleaved pairs meet 8ms/+2ms. Details and failures are in acceptance.
Branch three-OS CI/review/main admission are not claimed by local validation.
Missing names and off-window source lookup are explicitly deferred to #88.

## Thread observation and #82 review follow-up (#74, 2026-10-31)

The separate #82 follow-up binds startup shell snapshot facts instead of SQL
source replacement. Inclusive close_from(2) clarifies that guardian stderr is
already closed; regression tests cover EOF before guardian release and normal
release/reap/output-drain completion. Unix snapshot failed/unverified JSON and
non-Unix stopped/no-OS-claim behavior are asserted directly.

Thread wait adds64-target/64-change bounds, explicit settled-state filters and an
instance-independent scoped cursor. Indexed Run/recovery streams retain finish/
restart and recovery/resume transitions between calls. Root recovery retains the
same existing fact without delivery. ThreadList/Get keep excerpt and separate
own-final-answer from received-input/sender facts. Schema16 adds only four lookup
indexes. #80/#83 main work is preserved; no rendering or composer logic changes.

Focused SQL-plan, gap/restart, cycle, schema-upgrade, CLI and loopback observations
pass during implementation; final combined standard/native gates are reported
by exact SHA in issue74, separately from these focused results. The first version
omits a subscription/UI watcher, idle-without-Run state and fork-only ancestor
answer expansion. Excerpts bound returned text/fragments, not all JSON parsing.
No paid provider, installed binary, owner restart or user data is used/changed.


## Approved E admission refresh

Reviewer/user approval6540583854 permits E admission only after latest-main
standard checks and exact-candidate three-OS CI. The fetched main is a0f7022
(descends from requested8e5d5f9), including #74's schema16/indexed observations
and the #83/#84/#89 changes. Merge preserves the new canonical last-answer/input
projections alongside E's shared summary/readonly bounded display contract.
The row vocabulary and composer are unchanged from this main. Combined-source
validation is pending; no CI result or performance value is inherited by this
new merge. F remains separately saved at b41135c, not included in E.


## F preparation against E admission candidate

Local F merges E candidate d0a92bf, including main a0f7022 and #83/#84/#89.
The main row vocabulary is retained; F adds only its scoped completion hints
to the current composer. Main schema16 Thread observation indexes are retained;
the unpublished F parent index is now migration17. Whole-target cargo check
passes on native macOS; combined standard checks and native CI are pending.
E exact-candidate CI41181650657 is running; neither E nor F is admitted by
this preparation record. F publication follows E admission; F main still needs
review, and G remains separate. No installed binary or user data is changed.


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


## F cancellation qualification follow-up

Published F67cc688 ordinary CI41182628647 is green: Linux2017/0/34,
macOS2016/0/35, Windows1885/0/26; exact artifact source SHA and actual scoped
Watch/paired-snapshot test successes were checked. Native macOS Watch PTY
passes8 conditions/56 captures on that code. F remains outside main pending
completion of the retained qualification rows and reviewer approval.

F4 review of shared-slot cancellation found an empty/fully closed plan could
stay queued and later open SQLite before discarding results. The new regression
fails on the published source (no speed timeout): an empty visible plan waits
for a zero-capacity read semaphore. The follow-up retires that waiter only when
all consumers close, and checks ownership again at the worker's pre-open
boundary. Core and lifecycle mutations are unchanged; no new task/queue/worker.
Focused Frontend tests with the fix pass249/0/3, including both new cancellation
checks. An additional partial-consumer SQL fixture preserves the visible child
count after Watch closes. Combined standard/CI qualification of this final
source remains pending; the earlier published CI is not relabelled.


## F follow-up qualification and parallel handoff

F950c9ed passes the isolated-target native macOS standard:2019/0/35,
Python18 and all format/Clippy/layout/watchdog checks. All3 new cancellation
tests are present in the compiled inventory and pass. The stale shared-target
attempt is excluded. Exact-source ordinary3OS CI41187246963 is running.
Main remains unchanged; F main admission still needs reviewer approval.

Formal Linux/macOS P2/P5 CI41186128587 measures baseline d0a92bf and
F67cc688, including candidate-only Watch; the local2s smoke is fixture proof
only. Native P3 combined-consumer characterization is in progress.

The specified2,000-row Watch allocation profile and its limits are recorded in
[F qualification](../validation/conversation-redesign-f.md).
It does not confuse the64KiB source budget with total UI memory or claim RSS.
Parallel Shellboy #85–#87/#90 and issue5 coordination follows
[the current plan](issue-41-plan.md#parallel-admission-coordination-6541457457).
G uses #87 if already admitted; the later side resolves the named overlaps.


## Latest-main F admission preparation

F integrates main9b4ae34, retaining #76 usage/cooldown behavior and #92
exact-SHA CI reuse. Source950c9ed ordinary3OS CI41187246963 is green; the
combined source is not yet qualified. F's next migration remains17 (main16).
F retains #83's row vocabulary, #84 paste/composer and #71/#54 conditions.
Native P3 across List/global Watch/scoped Watch and Program Status on/off is
now characterized at67cc688 in the F record; native long CI41186128587 is
still executing. No F/G main admission or installed-binary change is implied.


## F Watch field priority and visible formatting follow-up

The narrow Watch regression reproduced missing state/work-age text with long
source titles or commands. Presentation now reserves those factual fields
before flexible text. A separate 2,000-row algorithmic regression reproduced
formatting all rows for an eight-row viewport. The follow-up keeps fixed-height
Ratatui placeholders offscreen and formats neighborhoods around the previous
viewport and current selection, preserving Home/End scrolling. Focused and
combined qualification of this follow-up are in progress; previous successful
CI and performance observations retain their original source SHAs.

Integrated F source ecfa56b (including main9b4ae34) separately passes the native
macOS standard:2,024 Rust tests,0 failed,35 ignored; the compiled inventory
contains all3 cancellation regressions. The #92 CI-reuse Node suite passes12.
This result precedes the Watch field/viewport follow-up and does not qualify
that newer source. Published F950c9ed exact-source3OS CI41187246963 is green.

The combined Watch module passes12 focused tests, including both regressions
at80/140 columns and Home/End/Page navigation. The first compile emitted an
unused doc-comment warning; the comment now annotates its intended helper.
The standard check for the final source remains pending.
## Reusable developer record checker (#94.1)

The standard-library record-delta tool emits one JSON line for baseline/current
record lengths and additions/deletions. It fails closed on removed lines or
unreadable inputs, without fetching or editing records. Usage is in setup;
Python fixture validation and the scripts-only scope are in acceptance.

## Shared disposable PTY helper (#94.2)

Reusable standard-library transport/VT cells replace the #84 inline Terminal
and pyte dependency. The CLI owns temporary paths and fixes OSC52, with bounded
key actions and loopback-only configuration. Native captures and replay are used
immediately on #84/#91 fixtures; limits and failed observations are in acceptance.
This is developer tooling only; product Rust, schema and workflows are unchanged.


## F latest-main owner-session reconciliation

F3242027 merges main2b3cd91, including issue5 stage1's common owner_session
module and #94 developer helpers. The moved startup module differs from main
only by F's parent-index drop in its older-schema fixture. Main's bootstrap,
worker ownership and cleanup remain unchanged. F's migration is still17 after
checking main16. The design now removes the superseded wait-for-F/G scheduling
sentence as well as retaining the coordination plan. Final standard/native CI
and reviewer admission remain pending; no F/G main admission occurred.


## F candidate4b61c0f published for final source CI

F-only branch issue-41/f-standalone-prep now publishes4b61c0f. Latest-main
native standard:2,026/0/35, Python39; Node12/0 and secret scan succeed. Native
Watch passes8 conditions/56 stages; native P3 all6 modes/status cases pass96
measured actual CLI changes with one shared read per edit (plus existing
Program Status when on). Failed relative-path fixture attempts remain distinct.
See the F qualification record for source/binary witnesses and measurements.
Exact-source3OS CI41193738579 and fresh long P2/P5 comparison41193740385 are
running. F main is not authorized yet; G and transferred UI issues remain out
of this candidate. Adopt #95's reviewed guard when its integration reaches main.


## F source4b61c0f Linux/macOS artifact audit

Ordinary CI41193738579 Linux/macOS succeeds. Downloaded exact-source logs
verify2,027/0/34 and2,026/0/35 respectively, including all7 targeted regressions.
Windows tests and long P2/P5 CI41193740385 remain live. Current F ledger now
reflects the published source and native evidence rather than its old prototype
checkpoint. Native P4 query/observer blobs match the measured source; its native
checkbox is now checked with explicit scope. No F/G main admission occurred.


## F source4b61c0f ordinary3OS gate complete

CI41193738579 now succeeds on all3 OSes. Artifacts verify exact-source
Linux2,027/0/34, macOS2,026/0/35 and Windows1,895/0/26, including all7 targeted
regression lines per OS. Long P2/P5 remains live; no F main approval/admission.
Ignored private G preflight records current CLI/catalogue/migration differences
and backs up both existing archive layers without changing the root index/tree.
G extraction/admission remains ordered after F.
## Folded-history manual navigation (#93)

Latest-main 5fc5cc0 synthetic regressions reproduce hidden-output hydration,
edge-focus nonprogress and zero-distance follow resumption. The repair keeps
manual navigation separate from presentation hydration, preserves its direction
at a zero-height scroll range without changing existing projection budgets. Typed closed results remain known
summary rows; expanded/prose sources retain source-window reads and anchors.

Production changes are localized to ui/view.rs and ui/history_interaction.rs. ui.rs has one changed filter in
prepare_visible_render_width (line1728 on this base), skipping closed-result
hydration. F overlap was acknowledged by the user; worker4 receives the final
line mapping with a review-required branch. No Core/protocol/schema change,
installed binary, user data or clipboard operation is involved. Final local
standard/native gates remain separate; CI and main integration belong to worker4.
The corrected real PTY regression passes: older command witness before and after
saved model completion/separate CLI refresh, follow stays false, normal exit0.
A final unchanged-production5fc5cc0 comparison with that same fixture fails,
confirming the latest-main reproduction rather than assuming the user hypothesis.
Full latest-main local validation passes1,960/0/33, layout94, Python18, fmt/Clippy
and watchdog policy. Native wheel/paused-update/shutdown passes; worker4 owns
review-required integration/CI. The src/ui.rs change is only line1728 in
prepare_visible_render_width (function1697-1795), no rendering logic rewrite.


## F follows main folded-history fix0a7e521

F incorporates main0a7e521 (#93) while preserving its separately published
4b61c0f source/performance witnesses. The only conflict was appended design
text; both F read-admission/row-design and #93 navigation contracts are kept.
The one ui.rs hydration filter and history_interaction/view changes follow
main unchanged. No new Core/protocol/migration or G work is included. New
combined-source standard/CI remain required; earlier3OS success is not relabelled.


## F mode-memory audit correction

The source27e7733 including main #93 passes native standard2,033/0/35,
Python39, strict Clippy/fmt/layout/watchdog; secret scan4b61c0f..27e7733 scans5
commits/no leaks. This success predates the following correction.

The retained session-mode requirement was missed: Ctrl+T always called the
explicit-List slash route. Actual native PTY at frozen4b61c0f reopens List after
Watch, contradicting expected Watch; captured cells/raw output and exit0 remain.
Two earlier private harness imports/config preflights failed before product
startup and are not that product reproduction. The UI key path now reuses the
existing mode enum and global Watch/List routes. Explicit /threads stays List;
new UI starts List; old descendant root/filter is cleared. No new saved/Core
state or worker/queue. The focused actual-key/slash/Tab regression passes1/0.
Help and English/Japanese user guides match the corrected contract. Final
combined-source standard/native/CI still need qualification before publication.
## Exact batch text replacement (#94.3)

The standard-library stdin-JSON source editor validates all file/rule matches
before staging any changes. Nonunique/missing matches never partially edit a
batch. Same-file rules are sequential; explicit roots, UTF-8/newline preservation,
atomic renames, guarded rollback and reported recovery originals bound failures.
The helper is already used to edit its own implementation/tests. Developer
scripts only; Core/storage/protocol/clipboard and installed binaries are untouched.

#94.3's JSON-only submission is superseded by the user's literal-block revision.
Use --blocks/--marker for normal whole-line changes and JSON for substrings;
both feed the same all-or-nothing match preflight. Quoted-heredoc and delimiter
failure checks are included. The superseded b2c5b186 must not be integrated.
## Input band structure and external mark review (#91)

Input rows separate the source mark, canonical body, and optional muted metadata.
Sender labels use existing bounded receipt facts and display identity; wrapping
and source/copy operations do not absorb decoration. Every span receives only
the band background override. The external mark remains provisional (⤷ / ⇥ / ⤳).
Native validation and the clipboard-fixture incident are recorded in acceptance.
Main integration is blocked pending user choice; CI/integration belongs to worker4.

### Final #91 branch qualification (2026-10-31)

On the #76/E/#74 main baseline, the final standard check passes 1,956 Rust tests
and 20 Python tests. Three external-mark candidates pass 18 native PTY sessions;
A is restored and independently recaptured. Source/binary evidence and earlier
failed attempts are in acceptance. User mark selection still blocks main;
worker4 owns CI/integration and the user owns issue closure.

## #91 selected external-input mark

The user selected B (⇥) on 2026-10-31. The common External/外から row and the PTY
driver default now use B; an explicit regression assertion binds mark/label/CJK
width. The prior A branch remains historical, not the integration candidate.
The selected branch is being requalified and sent to worker4 as visually approved.


## F source3c6d9f3 corrected-mode qualification

Latest-main source3c6d9f3 (mainafe4c08, #91/#93) passes native standard2,037/0/35,
Python41, strict Clippy/fmt/layout/watchdog. All8 targeted regression lines
are present. Node12/0, secret scan12 commits/no leaks and record-delta pass.
Native frozen debug binary passes8 Ctrl+T mode-reopen PTY conditions, all exit0;
source/binary witnesses and prior negative/config preflights remain in the F
qualification record. Corrected F publication/exact3OS follows this result.
Long4b61c0f measurement41193740385 is still live and not relabelled. No main
admission, G implementation, installed-binary or user-store change occurred.


## F ready for count-policy review6543044236

Adopt the user/reviewer count-only acceptance policy. All32 full run41193740385
windows are audited: silent work has0 display DB jobs/reads and bounded total
600/601-or-lower draws within actual elapsed-second opportunities; all20 P5
windows53.993–150 commits/s have0 draws/display reads. Existing non-UI/Core
maintenance remains separately counted. Timing/CPU and P3/P4 values are records,
not pass/fail thresholds. No variance/strict-bin rerun is needed.

F feature sourcef286c5b3OS CI41196986922 is fully green, actual artifact source/
zero failures/all8 required successes verified: Linux2,038/0/34, macOS2,037/0/35,
Windows1,905/0/26. Preserve but exclude local strict-clock5847799; do not dispatch
optional profile81c6f37. Current cleanup changes only policy docs and the ignored
P4 observation test (retain SQL/cardinality assertions, remove timing assertion).
F review can proceed on this concrete feature/count packet. Main admission still
needs reviewer approval and then-current main reconciliation; G remains later.
## #96: foreground publication and closing send projections

Two source-order counterexamples are fenced: a running foreground process was
observable before its release receiver, and post-commit display reads could
retain send slots after Quit while remaining accepted inputs needed to save.
The original assertions/timeouts remain; native fixed-order red/green tests and
existing end-to-end recovery/closing tests pass locally. #91 band rendering is
not the originating path. Core review and exact-source native CI are tracked in
#96; original CI did not record all registration/pool-admission events.


## F admission preparation while review6543263300 is pending

Feature/count review requested on publishedf538430. The next local admission
candidate integrates mainf1e2a16, preserving #96 foreground-release publication
and cancelled post-commit projection fences and #94.3 literal-block helper.
Merge has no conflicts; main's driver/update-delivery and #91 presentation
files match exactly. F's schema remains17 over main16. Standard and exact-source
ordinary3OS gates follow this source before any main push. No new performance
measurement/strict-bin analysis is scheduled. The strict-clock prototype and
optional measurement profile remain outside this candidate; G remains later.


## F review qualification update

Published F review source f538430 passed all three native CI platforms in
41200362560 (Linux2038/0/34, macOS2037/0/35, Windows1905/0/26), with exact
source/artifact/targeted success verification. Local preparation dcfe4ba,
including mainf1e2a16, passed standard2039/0/35 and Python66. See the
[F source-qualified record](../validation/conversation-redesign-f.md#f-review-source-ci-and-latest-main-local-qualification).
F main approval is still pending; dcfe4ba has no remote exact-source gate yet.
No further performance repeat is needed under6543044236. Retain #95's reviewed
admission fix when integrated; G starts after F main. No main/install/data change.
## Tool-row correction (#98)

The user requested restoration of B's normal-row ID policy and truthful foreground
classification. Compact tool rows no longer prefix execution-ID fragments; exact
identity/source/detail references are retained. Background is derived only from
positive background/release facts. The user also requested #91-style separate
left body/right metadata, with noncritical metadata yielding to body and attention
facts retained. Runtime elapsed painting preserves the separated body and metadata.
Validation is pending the serialized Rust slot and native three-state PTY check;
this entry is not a claim of completed acceptance or #97's selected inspection UI.

#98 final qualification supersedes the pending-validation note: standard check
passes on main f1e2a16 with serialized single-job Cargo, and eight native PTY
conditions cover actual foreground/background/completed shells plus focused
opened/closed rows. The final focus fallback is bold, not a new left marker;
headings keep their columns. Opened notices use the shared muted indentation.
#99's preview lifetime/closed-error issue remains separate and requires review.
#95's third pinned-tool observation is a fixture navigation-intent ordering error:
pause before dispatching a non-tail window, not after waiting for its reply.
Two-order pure-state coverage and the original retained-body assertions remain;
no UI retention change or longer guard is used for that case.

## #95 ordinary Windows return: periodic selected-read echo

The failed ordinary run is not overridden by three green split runs on the same
old candidate. A fixed-order test exposes periodic ticks requeuing the selected
Thread while its Changed read is already in flight. The derived tick request now
consults the existing refreshing set; real Changed/epoch handling stays intact.
The strict original 16-edit paired observation test remains byte-identical and
passes three native macOS runs. Exact final checks and new native qualification
are tracked in #95; no claim that the old Windows schedule was fully traced.


## F approved: integrated source qualified locally; #100 retained separately

Approval6543719886 permits F main after exact integrated-source3OS CI. Source
2b9514e includes main9fd7b1c display changes and #95 tick/pending-read guards;
standard2047/0/35, Python66 passes. The same test-only #100 screen reproduction
fails cycle0 in F (membership intact, row hidden until reopen), not watchdog;
worker1 owns its correction after F admission per the approval. Do not confuse
the passing membership regression with a visual fix. The
[F qualification](../validation/conversation-redesign-f.md#approved-f-on-main9fd7b1c-with-95-and-100-qualification)
records both outcomes. Exact-source3OS and main push follow; no release/install.
After F, start G on then-current main without waiting for #87 (6543753689);
later side reconciles overlap, and G P6 time is observation only.


## F shipped; G standalone admission started

F main isfff20766ee0792770df3d9bf542ab0305fd1f6c2 after reviewer6543719886
and exact-source3OS CI41204955956: Linux2048/0/34, macOS2047/0/35,
Windows1914/0/26. Artifact source/failures/targeted successes checked; remote main
verified. #100 remains reproducible in F, assigned to worker1 after admission;
no screen-fix claim is made. G work starts on this main in its own branch.
The [G1–G12 admission ledger](issue-41-plan.md#g-standalone-admission-ledger-on-f-mainfff2076)
tracks scope/extraction/current evidence.6543753689 cancels waiting for #87;
later integration reconciles overlaps. P6 times are observations only. Archive
staged/unstaged work is preserved, not bulk-merged. G remains unqualified.


## G1 catalogue foundation, before runtime form wiring

Extracted the ordinary typed catalogue and current-clap parity tests from the
preserved archive. Current61 operations/62 executable spellings include both
compact and compact list, shell list, status memory, usage periods and wait after.
Native targeted catalogue tests:8 passed/0 failed, with no ignored tests or
compiler warnings in the final run. The initial6-test run passed with two unused
marker warnings; explicit effect-marker vocabulary coverage removes those gaps.
Only the test build registers the metadata at this boundary; G2 will connect the
runtime forms. No successful unsupported operation or delivered-G claim is made.
No full-standard/native-form/CI qualification is claimed for this foundation.
#100 overlap notice6544035614 records later popup/overlay/frontend seams; retain
its subsequent F-based fix. G remains independent and unqualified.


## G typed forms/client checkpoint333fd9d

G now connects61 operations (45 owner forms/16 standalone builders) to actual
clients, typed effects/verbs, nonselectable action headings and field help.
Owned RAG input, popup foundation and forms are separate commits. Native combined
library check1124/0/15 passes, including35 forms and scoped client notification/
RAG provenance tests; see [acceptance](../validation/acceptance.md#g-forms-and-standalone-client-local-checkpoint333fd9d).
Fullstandard/native forms/3OS are not yet G-qualified. Next: centralize the old
frontend result-title match, complete popup wheel/cache ownership, then saved
reactive inspectors and the remaining G1–G12 gates. #100's independent fix must
be retained. No G push/main/release/install/user-data change.


## G1–G4 local standard checkpointf9c2d73

Typed catalogue/forms/results now share the operation identity; top-popup wheel
ownership, confirmation replacement and bounded lazy wrapped readers are wired.
Native standard2089/0/35 and Python66/strict Clippy pass. Earlier title-expectation
failures and their corrected identity/body-preserving integration results are
recorded in [acceptance](../validation/acceptance.md#g1g4-local-standard-atf9c2d73-not-g-admission).
This is not G admission or native-terminal/P6 success. Next finish remaining
layout-cache/native observations and G5's full saved-fact coverage/shared readonly
reads, with private domain-helper rationale and query/index evidence before code
adoption. The archive12-target enum is incomplete evidence for status/history/
readback inventory; no blanket F8 snapshot exception is accepted. Retain #100's
independent fix. G remains local/unqualified for main; no install/data changes.
## Remaining approved #95 work on admitted F

F already contains periodic-poll and pending-selected admission guards. Retain
that frontend unchanged; do not replay the E browser state over F. A separate
candidate adds only the still-missing approved HTTP header classification/tests
and backward-navigation fixture/regression. #100 remains a separate review.
Source-retention proof, fresh local checks and exact SHA are reported in #95.
## Terminal-owned URL and file opening (#103)

The TUI guide and both User Guides explain terminal link gestures, default
WezTerm file URLs and optional bare-path rules. The Agent Guide asks for absolute
file URLs only when asking a user to open a file/folder. No path detector,
existence check, launcher or product setting is added; source/bundle validation
limits and the user's terminal observation are separated in acceptance.
## #100 fitting viewport correction on admitted F

The preserved E process reproduction still fails on F fff2076 while F's
2b9514e membership test passes. List retains row data but can hide a promoted
row above an unnecessary offset. List and Watch now reconcile the actual offset
when all rows fit; Watch does so before bounded formatting/detail scope.
Membership, F admission guards and overflow anchors are unchanged. Fresh local
checks and the exact reviewed candidate are reported in issue #100.

## G5 first readonly saved-metadata extraction

G has merged main d29e0fc, including #100's List/Watch fit-offset correction.
Explicit shell get, message get and explicit-Run Revisit get now collect bounded
saved facts through the existing readonly snapshot/presentation pool. Canonical
Revisit decoding and encoding validation are shared, with no new Core command,
worker, receipt, table or migration. Eight targeted tests pass, including the
actual management route while the writer is intentionally blocked; the combined
native library has1143 passed/0 failed/15 ignored and strict library Clippy passes.
See the source-qualified acceptance record. This is an initial explicit read,
not completed G5/G6 live subscriptions/shared admission. Next extract bounded
Run/Turn facts and wire exact target notifications/shared admission, preserving
F/#95 and #100. G remains local; no main push, release, install or user data change.

## G5 bounded Run/Turn initial reads

Explicit Run/Turn detail reads now use readonly snapshots and retain canonical
saved usage totals in the same transaction. Reason/lifetime decoding and usage
scope-unavailable semantics are shared with existing domain helpers. Scalar/JSON
copy and owned-ID lists are finite; foreign targets and deleted-scope markers
remain exact. Current native standard2109/0/35, Python66 and strict all-target
Clippy pass; observed fixture failures/corrections are retained in acceptance.
This qualifies the extraction, not G's live subscriptions/shared admission. The
latest-Turn equal-time ordering needs G9's existing-index extension/qualification;
no schema change is included here. Next connect the saved-target observer and
joint read plan, then complete remaining saved-domain coverage and native/P6
counts. Root archive is preserved; G remains local with no installed/user-data
change. Latest fetched main remains d29e0fc, already merged with #100 retained.

## G8 exact operation saved facts

Operation result reads now use the readonly snapshot/presentation pool. Saved
acceptance and current message/compact downstream are distinct; the receipt
primary key and unique pending-message operation key determine identity. The
canonical receipt envelope/expiry decoder is shared. Targeted21/0, receipt10/0/1,
operation integration11/0/1 and strict library Clippy pass; full standard on this
new unit remains unqualified. Next complete bounded attachment/reference facts,
then connect the saved-target observer/joint read plan without bypassing G's full
mutable-result inventory. G remains local, not admitted, and does not alter
installed binaries or user data.

## G8 saved attachment and source-reference checkpoint

Bounded attachment-list facts and exact (Thread,attachment) reads are now wired
to management/reference dispatch. Exact reads work outside the list cohort and
never use the viewer as target fallback. Source references reach canonical saved
history text; current native file availability remains explicit CLI observation.
The common result collector reserves scope/count/read-limit/time facts before
large arrays under unchanged field/byte limits. Shared managed-file precedence
preserves CLI semantics. Native standard2124/0/35, Python66 and strict all-target
Clippy pass, including actual frontend operation→foreign attachment→source.
See acceptance for retained red tests and their corrections. Next connect these
readers to the saved-target observer/joint read plan and complete remaining
index/storage/deletion/status/history/readback freshness and G9/G10/G11/G12 gates.
G remains local, not admitted; no release/install/user-data change.

## G7 storage observation extraction

Storage's initial UI read now collects finite saved category/retention/pin facts
through readonly WAL snapshots and prepares them off the DB lane. One explicit
physical sample uses the existing GC file pool and its configured deadline;
read time and per-field completeness remain separate. No worker/queue/table/
protocol/index is added. Core placement and numeric caps are adopted in the
conversation design. Native GC tests8/0, blocked-writer route1/0 and strict library
Clippy pass; full standard/integration/live observers remain unqualified for this
new source. Latest fetched main66d2746 includes #5 Windows termination changes;
merge it after this independent local checkpoint and preserve F/#95/#100 guards.
Next continue the saved-target observer/joint read plan and remaining domain
coverage. G remains local; no release/install/user-data change.
### #5 stage 2 resumed on F

The startup-only candidate is rebased onto admitted F. Ready/error JSON and
explicit data-dir use the common bootstrap; the stage 3 shutdown draft remains
separate. Owner reload/work transfer, UI reconnect and late attach are excluded
per the latest issue #5 scope. Final qualification and submission live in #5.
## Preview lifetime and closed disclosure (#99, in progress)

Implementation removes the 1-second preview deadline and pairs each UI request
with an ItemState-owned cancellation token. Thread/generation/revision fences,
read-slot and byte limits remain. Renderer occurrences use the canonical best
outcome for one disclosure key; exact empty result members no longer become
independent placeholders. Synthetic counterexample, virtual-clock cancellation,
and actual DB-worker-gate tests are prepared. A marked disposable real-TUI
example gates its DB worker for open/close/reopen verification without a paid
provider or clipboard access. This is uncompiled until the serialized Rust slot
is released and is not yet a validated submission. Review remains required.

#99 qualification supersedes the earlier in-progress note: the latest-main
focused DB/virtual-clock/no-raw tests, standard check and rebuilt marked fixture
pass. Eight native conditions confirm open/close/reopen with the actual DB worker
held, then three unrelated Changed events without new UI preview requests or a
moving observation notice. The implementation remains review-required; source
and verification details are recorded in the issue comment, not as design history.
## Conflict forecast helper (#104)

Small Python helper uses Git2.40+ --attr-source for committed union attributes.
Four synthetic cases and full standard check pass; coordinator review/CI are pending.

## #5 stage 3: explicit owner shutdown

The candidate adds instance-bound shutdown acceptance and session-owned cleanup,
Unix signal reception separated from TUI force/deadline policy, and final JSON.
It retains existing receipt, snapshot, repair and process-ownership boundaries.
Review, counted-fault evidence and native qualification are tracked in issue #5;
parent background/nested Job coverage remains stage 4, not an inferred result.

### #5 stage 3 cfg portability correction

TUI termination maps the shared Unix signal type only on Unix; Windows keeps its
existing Source directly. No TUI policy, protocol or shutdown ordering changes.
The pure-stage3 resubmission excludes stage4 and unlanded UI work; checks in #5.

## G synchronized with main66d2746 atb9c29f2

Main's #5 shutdown/Unix cfg and #99 preview lifetime changes are merged. Preserve
them when continuing G; do not replay the archive frontend over current files.
Typed catalogue captions classify the new headless-only OwnerShutdown explicitly;
serve/shutdown are separately inventoried lifecycle commands, not fake TUI forms.
Native library1186/0/15, the selected storage/history-detail integration1/0 and
strict all-target Clippy pass. This is not a new full-standard/3OS claim. G5/G6
notifications/visibility/late/cancel/shared admission, remaining G7 domain reads,
and G9–G12 gates are open. No G push/main admission/release/install/user-data change.

## G7 saved deletion review checkpoint

Generic F8 deletion previews now read bounded saved facts on readonly snapshots;
the dedicated exact confirmation/execution remains unchanged. Domain ownership,
limits, unknown negative evidence, positive blockers and512-byte scalar rejection
are explicit. Common review metadata stays visible beside dense lists without
raising output caps. Native standard2160/0/35 and Python70/strict all-target
Clippy pass on main66d2746 plus current G. See acceptance for exact harnesses and
scope. No live-observer/P3/P6/native-screen/three-OS completion follows from this.
Next finish remaining index/context saved reads and connect the existing bounded
observer/shared admission, with status/history/readback inventory still mandatory.
G remains local; no main admission/push/release/install/user-data change.

## G7 saved index observation checkpoint

The initial F8 IndexStatus route now uses one readonly WAL snapshot for bounded
saved metadata and source coverage, followed by existing presentation work.
Canonical CLI classification/body extraction is shared; management spaces,
coverage and definitions remain available. Window counts are explicitly local
to the current finite membership window, with null unknowns and separate lower
bounds. No provider probe, source authorization, raw-output decode or receipt.
Targeted index13/0, blocked-writer route1/0 and strict library Clippy pass on
native macOS. The existing edit-adapter frontend integration passes1/0, retaining index
spaces/coverage/definitions and absence of a receipt link. Canonical index tests pass42/0/1; the complete standard check was interrupted by SIGTERM during all-target Clippy;
no current full-standard or three-OS qualification is claimed.
G5/G6 live notification/shared admission, context/status/history/readback coverage
and G9–G12 remain open. G remains local; no push/main/release/install/data change.

## Local build storage consolidation

Per the user request, completed E/F measurement target directories and copied
executables were removed after checking that no process used them. G's retired
output directory was removed only after its standard-check process exited.
The deletion inventory totals40.78GiB of logical output; filesystem free space
is a separate observation, about124GiB afterward (APFS sharing means these
figures need not differ by the logical total). Local measurement sources,
uncommitted instrumentation, archive patches, logs and result JSON remain.
All subsequent local Cargo/measurement commands use the clone's root target
directory and CARGO_INCREMENTAL=0, never a per-measurement build directory.
The local environment helper is outside Git; setup documents the portable
common-repository calculation. No push/install/user-data change.

The resumed standard check was not interrupted: library passed, but native
integration failed946/1/17 at the real TUI index-status repaint assertion.
The bounded projection places pause state below expanded fields; investigate
and retain the actual-screen assertion. This is a product presentation issue
until disproved, not a reason to remove the assertion. Full standard remains
unqualified; its private log survives the build-output cleanup.

## G saved-index status visibility correction

The resumed native PTY failure was a presentation regression, not an obsolete
expectation. The common report ordering now keeps primary lifecycle/pause and
destructive permission facts ahead of expanded coverage/count sections, without
changing pointer identity, caps or full detail. Dense-field regressions2/0 and
the unchanged actual PTY flow1/0 pass using the single root target. The preceding
failed standard remains recorded; a fresh full check is still required.
Latest main has advanced to5321310, including #85/#91; merge it before the next
G checkpoint and preserve its footer/header/real-PTY corrections.
## Attempt-scoped footer facts (#85)

The shared Core classifier/protocol stays unchanged. Internal selected-view facts
now keep tool overlap and saved attempt/group age anchors separately; UI timing
uses the existing monotonic sampling/Animation cadence, not another scheduler.
Both receive/snapshot delivery orders retain a bounded candidate. Transport
reception is not assistant text progress. Historical recovery reasons stop owning
the footer after saved resolution; structured driver recovery errors invalidate
the reactive view rather than becoming sticky independent operation notices.

Eight native temporary-owner PTY conditions pass through the shared #94 Terminal
helper:80/140 columns, dark/light/NO_COLOR/vt100,64 completed screens. Tests include
header/body gates, a synthetic saved running-group overlap marker (not an OS shell
execution claim), external CLI retry, success and typed usage-limit recovery.
P1 comparison and final standard/rebase checks remain independent pending gates;
worker4 owns review-required CI/integration. #87 key hints remain worker3-owned.
Final serialized validation on source6303d91/mainafe4c08 passes1,972/0/33,
Python41/layout94/fmt/strict Clippy/policy. Rebuilt native PTYs pass all8/64 again
with resolved historical panels retained. Quiet P1 passes all three matched pairs;
loaded-host failures remain recorded. CI/main admission belongs to worker4.
User follow-ups to #85 are in progress: shared translated-unit elapsed formatter
across footer/tool/owned-work/notices, plus terminal saved-ended_at time/date.
71bbad0 admission was put on HOLD; a new ref will supersede the rebased branch.
CPU/p95 are observations only under the latest policy, not acceptance gates.
Final F/#98/#100 integration source passes full standard gate and rebuilt native
8-condition fixture. Shared elapsed/end-time follow-up is ready for review; latest
results/source and conflict resolution are recorded in #85, with coordinator CI
still separate. No quiet-slot remeasurement or own CI/main push was performed.
#85 admission-notification follow-up passes its fixed-order red/green and original
browser row assertions; full checked source on2954dda passes2,078/0/35 and
rebuilt8-condition fixture. Current-main integration/Windows qualification remain
coordinator gates. Detailed failure/source/order evidence is in#85.
## #5 stage 4 candidate

Parent-owned background serve and nested-tool lifecycle checks, native bootstrap/
snapshot/pre-DB-close cutpoints and CLI recovery workflow are prepared. Serve
adds Unix INT to graceful termination without changing TUI policy; repeated TERM
in drain is not forced termination. Qualification and native-OS limits are in #5.

## #91 band extent follow-up (in progress)

Cell-level baseline captures precede product edits: 80/140 and odd widths,
dark/light/NO_COLOR, plus live loopback input and scrolling. These synthetic
inputs did not reproduce the reported one-cell-short continuation; their bands
already occupy x=1 through width-2. Header text reaching both outer cells is
confirmed. The correction enforces background extent from source identity rather
than the final styled span, explicitly resets normal background edges, and uses
one theme inset for full-width header color with inset text. Synthetic short-line
and band-to-plain replacement tests are prepared. No candidate Rust check/build
has run yet. This is not a causal claim about the user's physical-terminal case.

#91 band-extent follow-up supersedes its pending-check note: code 3670eac on main
19b9f87 passes the standard check (Rust2058 / Python66, zero failures), nine chrome
checks and the bin/visual-fixture build. Fresh intercepted-OSC52 PTY/VT captures
pass 27 width/palette/fallback conditions, with live input and scroll-return in
21 of them. The user-terminal continuation symptom was not reproduced in the
baseline; exact geometry is enforced without claiming that symptom's root cause.
Fresh release P1 profiling and native non-macOS/physical-terminal validation
remain untested. #99 and #87 retain their separate review/qualification scope.

## G index checkpoint on latest main; build storage cleaned

Source0a5569b merges main5321310 without reverting #99/#85/#91/#5. The full native
macOS standard now passes2194/0/35 (library1223, integration952, termination_signals12,
tool_group_crash_recovery7); Python70, layout95, watchdog/fmt, strict all-target
Clippy and commit secret scan pass. This supersedes the current qualification
status of the interrupted/failed attempts, whose records remain intact. The
unchanged real PTY index-refresh assertion passes after0d36d78.

User-authorized cleanup removed40.78GiB logical retired .local outputs plus
24978 files/39.7GiB in the idle root Cargo target. The workspace now occupies
about2.7GiB (.local2.6GiB); observed free disk is162GiB. These are different
logical/filesystem observations, not an assertion that APFS sharing is absent.
Cargo clean itself succeeded; a following du of the now-absent target returned
ENOENT, as expected. Source worktrees, uncommitted instrumentation, both archive
patch layers and private logs/results remain. No installed binary or user data
was changed. Future builds use only root target and are announced in #41 before
long Rust/clippy work to coordinate the sandbox's serial queue.

Next connect the extracted readonly facts to G5/G6 visibility/notifications/shared
admission, finish context/status/history/readback coverage and G9–G12 evidence.
The expanded command-level inventory prevents blanket snapshot exemptions.
No G push/main/release/install/user-data admission is claimed.

## G context-usage shared read checkpoint

Canonical Compactor::context_metrics and future readonly display reads now share
one private compaction reader and formatter. Latest completed/current profile/
model/rowid ordering, replacement-time comparison and unknown usage semantics
are retained. Raw usage JSON never crosses the DB boundary; only normalized
scalars do. Canonical calls impose no new saved-cell limit. Display callers
may request1..512-byte cells; oversize means InputLimit before owned String
materialization, not an empty identity or invented zero. Preparation returns
captured Thread/profile/model separately for later settings-aware adoption.

Native targeted tests5/0 plus the existing canonical large-usage/baseline
regression1/0 and strict library Clippy pass. An initial `context_metrics`
name filter matched zero tests; it is not counted as evidence and was replaced
by the actual existing regression name. No fresh full-standard/three-OS success
is claimed for this new source. The2194-test standard belongs to0a5569b.
G5/G6 live wiring and G9 query-cost/index qualification remain open; no new
Core operation/schema/worker/queue. Build start was posted to #41; the sequential
clean rebuild used only root target (about1.9GiB afterward). No G push/install.
## Context-edit driver wait (#102)

Saved summary end time matches the reported request gap; current/afe4c08 source
shares the existing Thread boundary. Draft exposes protected inflight reason in
run get/footer, with no new lifecycle state. Gated SSE/background reproduction,
virtual-clock and malformed/terminal tests are written but not yet compiled.
#99 owns preview read/fetched-at behavior; no duplicate fix here. Evidence in#102.
Targeted saved-wait/virtual-clock/footer/gated-SSE cases and final standard/bin
qualification pass on main66d2746. Review/merged-source CI remain coordinator
gates; actual source/result and fixture corrections are recorded in#102.

### #102 review correction: auxiliary witness damage

Missing/malformed inflight metadata, receipts, or action facts now omit only
`waiting_reason`; SQL failures still propagate. One table-driven regression
checks Run get's shared `run_details` result/JSON and selected activity projection
for eight damaged/missing witness cases. No boundary ordering or source mutation
was added. Review correction is formatted and diff-checked; its Rust regression
and standard check are deferred to the next allocated gate, not claimed passed.
## Contextual bottom-row guidance (#87, stage 1)

Readonly detail case handling is followed by a UI-only key vocabulary and cached
2-4-action hints for composer, running Turn, history/live-work focus, selection,
completions and popup modes. Configured send/newline keys are projected; notices
retain priority and hints are right-aligned with whole-action reduction to F1.
F1 can cover and return to a popup without discarding it. Help puts copying and
attachments near the start; empty composer and /image discovery teach explicit
image acquisition without probing the clipboard. Recovery contents/active filter
and activity facts remain with #85. Validation and remaining scope are recorded
in acceptance; this is not completion of #87's canonical code-copy chooser,
numbered block targets, bare /copy preference, complete-block retrieval, copy
counts or image-failure alternatives. Core/schema/protocol remain unchanged.

### #87 Remaining Canonical Copy And Image Guidance (In Progress)

The existing Details overlay now hosts a bounded, cancellation-owned code chooser.
Bare `/copy` prefers a sole complete canonical code block; B/digits select multiple
blocks without entering a node ID, and `/copy all` preserves whole-body access.
Complete assistant code surfaces show numbered captions, copy feedback includes
Unicode counts, and clipboard image failures retain facts and suggest `/attach`.
Canonical page/source/clipboard limits are explicit; source digests reject changed
numbered targets. New parser, ownership, source-limit and real-DB tests are written.
These additional changes have passed formatting/static layout only, not compilation,
standard checks or real PTY qualification yet. Earlier stage-1 validation does not
qualify these additional paths. Rust qualification is queued after #91 and W2 work.
## #97 description-label candidate

Optional bounded shell descriptions and opt-out definition/display gating are
implemented as ordinary metadata over existing call/shell history. Existing item
focus/disclosure and original paging expose commands; cache keys derive from
those existing inputs rather than independent interaction state. Source/SSE/UI
and paging tests are prepared; compilation, PTY and final checks are pending.

### #97 local qualification

The description-label candidate passes local type/targeted/SSE/paging checks,
12 copied-binary PTY cases and the standard check. Failure history and exact
source/results are recorded in issue #97. Core/UI review, native CI and main
integration remain pending; no real-provider or general security claim is made.

### #97 raw replay review correction

Received shell arguments remain verbatim in response, adopted node, tool_call
and subsequent model input. Only execution deserialization/display labels are
80-character bounded; no normalization or truncation marker is persisted.
Updated exact-source qualification is recorded in issue #97 after its next lease.

## #88 notification references: native qualification complete, review required

The UI-only bounded metadata projection and exact original-reference navigation
are implemented on landed #87/main805efc9. At8f9e457, the corrected16-case native
PTY matrix passed (80/140 columns, dark/light/NO_COLOR/vt100, shell/child),
including exact original access, duplicate short names, reactive rename while
paused and deletion without input. Latest-HEAD standard checks then passed2116
Rust tests (0 failures,35 ignored),70 Python tests, layout94, fmt and clippy.
Review is required; this is not cross-OS qualification or reviewer acceptance.
The following earlier failed attempts remain part of the validation history.
Synthetic unit cases cover identity, rename/delete, query counts/plans and stale
dependency ownership. First native
qualification passed formatting, integration layout (94 suites) and 70 Python
tests, then stopped at clippy compilation: the new exact-original UI test was
placed in a sibling module without its fixture/key helpers (E0425). The test is
moved into the existing helper-owning module. Second qualification at8097b1d
passed full standard checks (2116 Rust tests, 0 failures, 35 ignored; 70 Python
tests) and binary/fixture build. The 80-column dark shell PTY reached the exact
out-of-window original, and the child PTY displayed its current name. That child
case then hit the 60-second watchdog waiting for the wrong pause label: Tab
selects history and pauses follow (observed original/copy hints and down arrow),
whereas the expected freeze label belongs to F2 display freeze. The harness now
checks the selected-history hint plus paused-follow arrow. The third chain
subsequently qualified all16 cases, superseding that earlier partial result.
The first failed chain ran no Rust tests/build/PTY. Python SQLite3.51 synthetic
metadata/query-plan observations remain separate non-Rust evidence. No Core
event, protocol or storage schema is changed. P1 remains deferred and non-gating.

## #105 Line-Table Debug Information: Frozen Measurement Complete

The profile-only frozen5ecbebc/7a4bfc88 pair passed one cold standard check per
side (2125 Rust tests/35 ignored,71 Python tests), reducing allocated target size
18.94% (5.5G to4.5G). A post-snapshot panic preserved source-line stack locations;
both temporary targets and the probe were deleted. Release/test layout is
unchanged. The task branch is rebased onto landed #88/mainca317a8; latest-source
standard qualification and3-OS CI remain pending. See acceptance/decisions and
issue105 for frozen provenance; older pair results are not substituted.
## #72 External Error Catalogue: First Version Awaiting Standard Qualification

The optional Python tool implements explicit build/refresh, deterministic bounded
failure signatures, same-Thread/Turn observed recovery associations, top/similar
statistics and exact source IDs. No Rust Core, owner startup, UI/G, conversation
schema or automatic instructions are changed. Twelve synthetic cases and all83
Python tests pass; a10,000-execution synthetic build/changed-fact refresh observed
1.324/1.399 seconds (not gates). Full standard/native cross-OS qualification and
review remain pending. Only temporary synthetic data was read during validation.

### #72 Windows Resource-Lifetime Follow-Up

Batch30 native Windows failed with20 Python WinError32 errors at SQLite staging
publication/cleanup; Linux/macOS passed. The author corrects the writer's missing
close and audits query/fixture cursor ownership, without retries/GC/sleeps/error
suppression. All15 targeted catalogue tests pass locally, including3 explicit
retained-handle/fault regressions. Refreshed full-standard/native Windows checks
remain pending. Original failure history remains in acceptance and issue72.

## Shell description required generation follow-up (#97)

When describe_calls is enabled, generated shell schema now requires description
alongside command. Opt-out removes both property and required entry. Inbound
missing/empty descriptions remain executable and display command fallback; raw
arguments are unchanged. Schema/label tests and a synthetic two-call real shell
execution/replay fixture are authored. Shared-slot Rust checks are pending.

## Bounded grouped usage (#101)

Source implementation adds grouped usage get over saved model attempts only,
with exact known-input statistics and paired cache ratios. Existing readonly
presentation-pool routing is reused; no new table/worker/queue/producer hook.
Schema18 adds one justified derived period-seek index. Synthetic exact numbers,
unknowns/states/scopes, row/group caps, cursor scope/watermark, EXPLAIN, upgrade
preservation, CLI and writer-held dispatch coverage are authored. Rust remains
unrun pending the shared-slot grant; no performance or native-OS claim yet.

#101 review update: schema18/index and upgrade fixture are withdrawn, not shipped.
Use current UTC started_at string comparisons over capped primary-rowid pages;
report excluded-time/outside-period counts. Added query-plan/count proof without
new schema objects. Rust qualification is still pending the assigned shared slot.

#101 qualified sourcefda663e4/base1ac2277e: explicit-manifest own-path recompilation
and positive12+1+1 targeted gates passed, then full standard2144/0/35 plus
Python71/layout94/fmt/strict Clippy. No schema/migration/index remains. The
prior cb8 Clippy size failure and stopped00d3 zero-match artifacts remain invalid
history, not passes. Only own entry-file mtimes changed to force qualification;
shared artifacts were not deleted. Native3OS integration remains coordinator-owned.

## #86 owned-work section (in progress)

The section now has a named heading, theme-aware marks, numbered rows, and a
validated `ui.live_work_rows` limit (1..10, default 3). Wait rows describe a
bounded first saved condition and an approximate timeout, fold the validated
caller shell, and link to a visible target by row number. No persistence or
protocol changes are introduced. This is local work pending rebase, review and
branch CI; the separate #90 animation work is not included.

The current macOS arm64 synthetic checks, observations and outstanding gates are
recorded in [acceptance](../validation/acceptance.md#86-owned-work-section).

## #90 one motion per region

Branch `issue-90/motion` on main `63952ab2`: `ui.motion` (on/off), one
`Animation` clock for status shimmer/pulse, the single conversation spinner
(`ui/motion.rs::select`) and the owned-work heading blink. Spinner shape uses the
braille candidate until the user picks from real PTY samples. Checks and gaps are
recorded in [acceptance](../validation/acceptance.md#90-one-motion-per-region).

## #122 guarded Thread deletion

Implemented optional `ThreadDeleteArgs.preview_marker` (bounded count plus sorted
ID digest), typed `preview_stale`, shared bounded observation selection, and
transaction-local compare before deleting the exact compared vector. Unmarked
CLI/old-client behavior is unchanged. Browser and operation-form confirmation
carry the reviewed marker; stale execution refreshes preview and requires a new
Y. No marker is issued for incomplete target coverage. Schema17/RAG3/protocol2
and worker/queue/admission budgets are unchanged. Local focused checks pass;
exact pushed-SHA standard/native3OS CI remains required before handoff.
## #132 compact-list automatic reason

Two-line projector fix mirrors the saved automatic reason (or unchanged failure
fallback) into metrics.reason while preserving top-level reason. Real proactive
boundary/adoption regression is RED then GREEN; readback10 and proactive3 pass
locally. No SQL, budget, storage/trigger/schema or worker changes. Exact-source
native3OS CI is required before handoff.
## #123 external observation retention

The owner/frontend regression covers a model catalog success followed
by a failed explicit refresh, an index cost preview success followed by a failed
explicit refresh, and an unrelated saved change while index or deletion
confirmations are open. The index view retains the previous same-scope preview as stale evidence;
the failed or invalidated preview never authorizes a cost-bearing operation.
Core and protocol are unchanged. Validation is recorded in acceptance; 3-OS
branch CI and independent review are required before integration.

Recovery transitions now persist their actual failure time in the existing
reason and durable recovery event; no new state table or background reader is
introduced. Older reasons retain Watch's existing unknown-time fallback.

## #118 stage 2, ownership boundary (partial)

Design/state-transition table precedes implementation. Baseline 19/0 passed.
ThreadView/VisualScroll's 20 stored fields now have one Navigation owner;
all current transitions and six doubtful characterization expectations remain.
Ownership-only local check --tests, characterization19 and view-unit regressions
pass. This intermediate movement is not the completed state machine: writes137,
scroll401 vs baseline395, fields20 are not improvements. Next replace flags with
explicit states and split orchestration; do not claim completion from relocation.
The pre-existing frontend watchdog allowance fingerprint follows only the field
access change: no deadline, guard count or assertion was weakened.

### #118 structural checkpoint ready for branch CI

Ownership movement, state enums, bounded scroll-step extraction and atomic read
starts are separate structural commits, with characterizations unchanged at each
boundary. Full-field metrics161 ->155 combined sites, scroll395 ->307, fields20
->18 (wrappers not double-counted). Fresh check/fmt and scrolling6/0 plus
stream/refresh11/0 integration regressions pass (57f169e8). Source/checkpoint
encapsulation and all six individually committed behaviour fixes remain; this
is an explicitly partial delivery, not the completed #118 stage 2.

## Reproducible Resource Observations (#116, Stage 1)

`scripts/bench/footprint.py` provides cost-free Linux owner-tree PSS after five
fixed concurrent rounds for N=1/5/10/20, plus a separate disposable-TUI PTY
startup/input-echo observation. An opt-in `footprint` input on `ci.yml` records
release-binary JSON artifacts; memory and time have no acceptance thresholds.
No Core changes, credentials, real-provider mode or other-agent comparison is
included. Reproduction, exact workload/provenance and measurement limits are in
`scripts/bench/README.md`. Stage 2 still requires separate user authorization.

## Cross-Agent Fake-Model Comparison (#116, Stage 2)

`scripts/bench/compare.py` runs Shellboy (stage-1 runner), Claude Code 2.1.316,
Codex CLI 0.166.0, opencode 1.19.5 and jcode v0.99.1 on one Linux runner against
`scripts/bench/fake_model.py` (Responses, Chat Completions and Anthropic
Messages SSE; bounded tool calls). `install_agents.py` installs pinned versions
without login and records provenance. The same opt-in `footprint` dispatch runs
the `compare` job and uploads `agent-comparison-linux-<SHA>/result.json`; there
are no thresholds. All five agents completed the workload in CI (see
acceptance). Resume point: stage 3 (publication) needs a separate decision;
real-model use stays out of scope.
## #118 event-driven next boundary (CI pending)

NavigationEvent selects epoch, mode and projection settlement; ReadEvent reduces
owned read intent atomically. Persistent moved/rebase bools and independently
writable initialized/row state are replaced by phase discriminants. Full-field
metrics161 ->91 (approved155 ->91), fields20 ->15, scroll395 ->237. Helper
counts all entry/event calls, payload fields and whole-state take/replacements.
#131 fixed section height and viewport fixtures are retained on main275eb122.
Strict/local19+45+6+11 pass; six doubtful behaviours remain for separate commits.

## #118 six doubtful cases: behaviour boundary (2026-11-01)

Three fixes follow the approved 91-site structural boundary: true-tail Down no
longer rewrites anchor/request fence; reverse input survives an unsatisfied cached
move; failed/rejected reads no longer add old displacement to an explicit retry.
Three reviewed contracts are retained with the doubtful markers removed and
stronger tests: Tab intentionally pauses focused history, frame projection
publishes derived geometry, and true EOF displays a full page without changing
the paused source anchor. The mutating operation is named `project_viewport`.

Each case has an isolated commit (test-only followups complete the EOF regression
and correct Tab's blank-row filling expectation). Same helper after each case:
combined91 / scroll237 / stored15, versus the approved structural boundary
91 / 237 / 15. Production navigation/read code shrinks; new lines are regression
coverage and decision/evidence records. Local focused checks and strict Clippy
pass; exact-SHA branch CI evidence accompanies the handoff. This is not a claim
that #118 is merged or entirely closed.
## 2026-11-01 - #142 Part 1: Optional Responses Cache Diagnostic Facts

- Implements only the reviewer-requested cache diagnosis half of #142; the issue
  comment defers sticky headers. No sticky routing/capture, provider-specific
  behavior, real-provider request, dependency or new background service is added.
- Responses connections default `prompt_cache_diagnostics` to false. When
  enabled with `prompt_caching`, requests use the same Thread's immediately
  preceding adopted response ID, without invented provider/model filters.
  Missing IDs omit the options; failed/incomplete/stale/cancelled attempts do
  not advance the identity. Forks do not inherit an adoption of their own.
- Conversation schema 20 adds a nullable FK to the latest adopted attempt plus
  its deletion index. Startup migration backfills completed attempts only;
  runtime reads are bounded PK probes, with no lookup when the feature is off.
  Existing attempt manifest ownership/byte accounting retain bounded request
  witnesses and reported diagnostics; aggregate usage readers are unchanged.
- `usage get --attempt` and the existing F8 usage surface use one read-only
  scalar-projection reader. `thread request --attempt` exposes saved facts and
  reconstructs the admitted comparison rather than a newer identity; changed
  settings/missing witnesses are unknown, never inferred absence or a cache hit.
- Local validation: all-target `cargo check` and warning-clean all-target
  Clippy; focused cache/adoption/frontend/witness tests (40 pass, one existing
  ignored fixture), operation/form tests (50 pass), JSON/SSE loopback suites
  (2 pass), strict config, wire selector and original #137 inspection test.
  Previous focused migration tests (25 integration + 4 library), state tests
  (11), bounded attempt reader and CLI selector also pass. Python helpers:
  122 pass; test-layout and diff checks pass. All Cargo runs use `rust-slot`.
- Scope-linked maintenance: box only the rare management-confirmation payload
  to preserve enum-size bounds; advance synthetic upgrade helper/default and
  current-only error catalogue guard to schema 20. Python fixtures do not claim
  an actual published-binary/PTY 17-to-20 upgrade.
- Remaining at this record: post-rebase light checks, task-branch push approval,
  Linux/macOS branch CI and formal integrator handoff. Windows/3-OS batch,
  independent review, main inclusion and physical terminal/provider behavior
  remain unverified. Delivery acceptance is not review or integration approval.

### #142 Post-Rebase Local Evidence

The task rebases onto `acb476bc8d51745f9d17f2b01877137da88c6e8b` and keeps #141's
schema19 context-attempt index. The diagnostic pointer therefore uses isolated
migration20; both source changes and both historical fixture sets are retained.
After that rebase: Python 122 pass; all-target `cargo check`; 40 cache-related
library cases (one existing ignored), the bounded attempt reader, JSON/SSE
loopback suites (2), storage integration (25) and library (4), and CLI selector
all pass again. Worktree is not pushed: explicit task-branch push approval was
requested; full branch CI and formal integrator handoff remain pending. No
Windows/native public-binary upgrade/physical-terminal/provider claim is added.

### #142 Task-Branch CI Admission

Reviewer approves the task-branch push and CI dispatch. A fresh fetch/rebase
keeps base `acb476bc8d51745f9d17f2b01877137da88c6e8b`; the source-equivalent
`abb91c5b` tree passes all-target check, 40 cache-related library cases (one
existing ignored), and both loopback suites again before push. This record-only
follow-up admits the branch to Linux/macOS CI; success, independent review and
integration are not claimed by this pending-CI record. Main remains exclusively
the integrator's responsibility.

### #142 First Branch-CI Findings

Both initial Linux/macOS dispatches fail tests, not formatting/Clippy: seven
historical-version fixture preparations retain the new schema20 column/index
while rewinding their ledger/version, and one F8 fixture still tabs through the
old field positions. Remove schema20 assets when synthesizing old fixtures and
account for the new optional selector in that F8 test. Production migration,
reader, UI behavior and timeouts are not loosened. Focused cancellation/startup,
F8, hot-query upgrade/rollback, index reset, recovery and read-only RAG cases now
pass (10 cases). Full exact-head CI is still required on the repair.

The unchanged #141 long-thread status-bar test also hits its 60-second watchdog
in one branch-CI run and one local invocation; a separate temporary-screen
observation passes with the expected saved usage. The observation is removed;
this timing-sensitive failure is not claimed fixed and is retained as a limit
for the final uninstrumented focused run, branch CI and integration batch.

### #142 Review Revision: No Derived Identity State

Reviewer returns `6b687296` and replaces the derived-pointer design: remove
migration0020, the Thread column/index, adoption write, backfill and every
schema20-specific helper/fixture change. Schema/bootstrap/migrations and those
support files now match main schema19 exactly. Rebase onto `6a3291a` succeeds.
Use the same extracted selection CTE as #141 context display, including its
current connection/model scope: at most 33 recent Turns, one completed-index
seek per Turn and a bounded reduction of witnesses. No witness in that window
means no comparison/options; no older-window scan or identity guess. The
one-line D-142 revision supersedes the former pointer and cross-scope contract.
Reported fact normalization, saved request witness, attempt reader/F8, default
opt-out and sticky deferral remain unchanged. New Native tests cover 33/34,
missing/oversized ID without fallback, scope/read-only behavior, index keys and
VM work after 5000 older Turns plus retained completed/failed attempt depth.
Final focused verification and new exact-head CI/handoff are pending at this
record. The previous successful branch CI is evidence only for the rejected
head. A fresh review branch will be pushed without rewriting its old remote.

The final review source passes local fmt/all-target check, cache43+one existing
ignored, JSON/SSE2 and original #137 inspection1; the preceding focused revision
also passes context10/storage24/hot-query5. Python121, layout102 and diff checks
pass. Next inspection now skips comparison selection when disabled, with a
missing-index positive/negative control. Push the non-force review1 branch and
require its new exact-SHA CI, not the prior rejected head's success.

## Non-UI English wording (#152 task 1)

Core blank-title fallbacks are now `Untitled` / `Unsent`; startup data-directory
and IPC errors/hints and model-facing summary headings are always English.
Fallback titles are read-time values, not stored defaults. Explicit stored titles
and existing summary bodies remain verbatim. Summary prompt v2 separates new
cache entries without migrating old data. UI modules and intentional Japanese
fixtures are outside this task. Focused validation is recorded in acceptance;
full language-mixing audit and bilingual acceptance belong to later #152 work.
## Stage C Language Inventory (#152)

The read-only Rust string inventory and synthetic lexer/classification tests
are prepared on the #152 audit branch, rebased onto W6 mainb12a8291. Initial
classification is recorded in the [Stage C table](../validation/language-audit-stage-c.md).
Conservative category (c) is not zero and is not a confirmed-defect count.
B-5/B-6 files remain read-only until #149/#150 land. W6 owns the four
Core/startup/compaction English-only files; W1 owns this inventory and final
mixing/rendering/plural/3-OS acceptance, which is not yet claimed. #138's three
same-SHA Windows observations passed and #138 is on main. The independent
protected canonical-token category now requires individual canonical and UI
projection evidence; no unknown tokens have been reclassified just to reach
zero. W8/#156 owns the live_work separator restoration; coordinate before edits.

### Stage C Product Copy Review, Batch 2 (#152, Next Release Only)

Two additional confirmed untranslated production strings are the temporary IPC
namespace failure message/hint in `src/ipc/server/endpoint/namespace.rs`. This
independent batch changes only their language and adds a pure preservation test.
The six copy-worker literals are in a separate batch. No B5/B6/W8 source is
changed. This batch is excluded from 0.6.0; CI evidence is reported separately.
## #152 Post-0.6.0 Product Review

Copy batch 1 and IPC batch 2 were rebased onto the final 0.6.0 main snapshot
358ed63, with fresh Linux/macOS branch CI 41369858817 and 41370110532 successful
at exact tips 6335def7 and 4580a4fb. The eight confirmed diagnostic literals are
handoff candidates, not declared landed here. The follow-up per-file table is
in validation/language-audit-stage-c.md; 83 thread/watch Ja-resource literals
were reread without blanket source-file exemptions or manifest refreshes.

Branch issue-152/product-child-phase-review-3 addresses one further UI-only
projection gap: canonical child phase labels passed through in English owned
work rows. W8 confirmed no #157 overlap before this edit. Canonical state,
classifiers, source bytes, glyph policy and filesystem behavior remain unchanged.
Local focused checks and exact-tip CI qualify this candidate separately; the
resume point is their evidence and review. #149/#150 dependent ranges and final
Stage C mixed-language/three-OS acceptance remain pending.
### Stage C Product Copy Review, Batch 1 (#152, Next Release Only)

The user excluded Stage C product changes from0.6.0 while approving the inventory
tooling. On its approved checkpoint, first production review confirms6 raw copy
worker diagnostic literals in `src/frontend/copying.rs` reach the copy picker or
failure notices without English projection. Review returned the English-only
6335def7 candidate because the key hints are UI messages, not Core diagnostics.
Corrected batch1 uses the loaded UI language, restores all six pre-batch Japanese
sentences for Ja and uses ASCII parentheses in En. The caller/language boundary
is documented in the UI language design; no CLI/wire route uses this worker.
Codes, guards, limits, key hints and source reasons/copy bytes stay unchanged.
Local fmt/check, four copy unit tests and the injected original-body integration
passed. Corrected-tip CI/review, not the withdrawn candidate's CI, qualifies it.
B5/B6 files remain deferred until landing; W8's separator work is untouched.
Focused tests and exact branch CI evidence are recorded in acceptance; the rest
of the unresolved inventory is not a confirmed-defect count or a StageC completion claim.

## #159: bounded content-filter recovery facts (in progress)

Implementation projects provider verdict names/values into the existing saved
recovery reason and preserves original attempt/audit response JSON. Missing facts
stay unknown; UI guidance is bilingual and raw Turn/Run hints/copy values remain
unchanged by display projection. No new setting or automatic retry policy change.
A local loopback mock baseline with retry budget 8 verifies one attempt for
terminal incomplete JSON/SSE, not repeated POSTs. Latest-main (3fe829a9) native
macOS validation passes: check, strict Clippy, ten focused unit tests and two
integrated mock tests (JSON/SSE, both languages, absent verdicts, Turn/Run readback,
80/120-column real UI). JSON-looking provider strings remain opaque, even though
the generic safe-detail viewer independently expands container-like strings.
Layout/watchdog checks and 134 Python checks pass. Branch CI is pending.
No real API, clipboard, installation or release used.

### #159 after landed #160 (2026-11-02)

Rebased the four approved filter commits onto confirmed main b0265deb (#160),
all patches equal and no conflicts. Main records and all #160 source/test/guide
changes remain intact. Fresh shared-slot locked/two-thread macOS fmt/check/Clippy,
ten filter unit and two filter integration tests pass. Both named #160 attachment
regressions also pass (one each); zero-test selectors are not accepted as evidence.
Task CI and formal exact-SHA handoff are pending; no runtime/policy/config change
is introduced by this documentation-only restack evidence.
### Resource benchmark request bytes and storage (#116 stage 4)

The comparison records each fake-provider HTTP body length and per-conversation
summary, plus the after-fifth-round temporary data footprint. The generated table
and source/runner/measurement limitations are in `docs/guides/resource-usage.md`.
Run 41381063988 attempt 2 completed all five agents and all four N values; its
comparison artifact is 13113493939, measured source 8d3201e3. Attempt 1's Codex
PSS sample failed on changing process membership; the same SHA's comparison was
rerun without changing the measurement guard. Real-provider tokens, repeated-run
variance and physical-terminal behavior remain unverified.
### #152 Product Batch4: Watch Page Notices

Read-only producer/consumer review confirms2generated Watch discovery notices
were fixed Japanese in default En. The leaf watch_page module now captures the
loaded UI language and localizes those complete messages, preserving original
Ja plus source/page/cursor/bound/hash/sequence behavior. New regressions cover
the real read entry, both locales,0/1/2/10source rows and bounded continuation.
Focused local checks and exact-tip CI are reported separately.

#149 landing is confirmed at79166408 with3-OS integration CI41380530706. #150
remains deferred, including draft_saver omitted from the old ownership table;
the unpublished overlapping prototype is not an integration candidate. Final
Stage C coverage, dynamic/source provenance and remaining(c)review are pending.
### v0.6.1 release preparation

The 0.6.1 preparation branch updates the package version and keeps a draft
release note in `docs/development/release-v0.6.1-draft.md`. Its cutoff is not
selected; only landed changes are described and schema/upgrade guidance must
be rechecked at the eventual cutoff. Candidate builds, upgrade verification,
tagging and publication remain separate gates.

The subsequently selected v0.6.1 source cutoff is
`49d68c63896cbd660740793c07eec88927388cf4`, including #160 and #159. The
#116 Stage 4 benchmark is not included in this cutoff.

The user subsequently moved the v0.6.1 source cutoff to
`2b366e32ce70ceb76984a0e53cab2f26451107d5`, including #116 Stage 4 and #152
batch 4. The draft records both additions.
## #150 review follow-up (2026-11-02, validation in progress)

Review of ed93ee18 requested English ASCII punctuation, full copy messages per
scope/outcome, English-only post-TUI stderr and exact guide quotations. The fix
keeps Japanese notices, raw payloads, clipboard behavior, glyph selection, config
and admission/shutdown guards unchanged. CopyScope no longer owns a duplicate
Japanese label map; complete messages live in frontend::ui_diagnostics. Both user
guides quote the exact freshness label and 12-character OSC52 example. New tests
cover copy plural/count/outcome variants, ASCII English, preview sentence joins,
raw error preservation and guide quotations. Fresh native macOS shared-slot
validation passes: check, strict all-target Clippy, diagnostics4, mock clipboard1,
startup5, management15, owner-session5 and integration UI86 (one preexisting
ignored). Layout/watchdog checks and Python134 pass; exact candidate CI is pending.
The first Clippy run caught a production import used only by tests; it is now
scoped to the test module, without suppressing any lint.
State-label/report localization is explicitly deferred by review instruction:
https://github.com/tya5/shellboy/issues/152#issuecomment-6569021575 .
No real provider API, clipboard, user data, installed binary or release modified.

### #150 after v0.6.1 prep main landing (2026-11-02)

Restacked user-approved 027e455e onto landed release prep main45c34c75.
Retained #159 raw filter extraction, locale routing and both regression modules
when resolving management.rs; twelve other patches remain range-diff equal.
Both original main and #150 records have zero removed lines. Fresh macOS shared
slot/locked/two-thread fmt/check/Clippy passed, with diagnostics4, clipboard1,
startup5, management18, content-filter unit10/integration2, layout102/watchdog
and Python146 passing. Exact task CI/formal handoff are pending; earlier
027e455e CI does not validate this restack. No new feature/policy/config change.

### #157 restack after #150 (2026-11-02)

Restacked the approved width-aware glyph restoration onto main 89c570a1.
Resolved localization and glyph conflicts together, preserving raw values and
both English and Japanese. Public compatibility constants and API remain intact;
the inventory is in `docs/development/glyphs-issue-157-inventory.md`.
Exact restack task CI and Windows integration CI remain pending.

### #152 Language Audit Fingerprint Scope And Consistency

Review fingerprints now bind to enclosing functions or standalone const/static
items, falling back to the full file for unrecognized contexts. This isolates
sibling edits while retaining same-function predicates; external dependencies and
duplicate ordinals remain a documented human-review obligation. The 25 prior
Message::render (a) entries were individually checked on main7f5f8897 after
#157 and retain (a); only then were their hashes migrated. CI validates decision
consistency without imposing the unresolved (c) zero gate. Local and CI evidence
and untested cases are kept separately in acceptance.

### #152 Product Batch5: Deletion Cleanup Storage Warning

One generated Ja-only storage warning reached the already-localized deletion
status. The leaf thread_deletion formatter now uses loaded UI language, preserving
the exact original Ja sentence and the underlying error display. SaveFailed
classification, irreversible Core deletion, rollback/tombstone observation,
admission closure, cleanup/shutdown and limits remain unchanged.

Fresh local macOS fmt/check/focused Clippy,10deletion tests and145Python tests
passed. Actual fault injection covers both configured locales and final UI status;
exact-tip CI is reported separately. No #150/#157 production range changes.
Watch recovery projection now defers with #157; panic/queue messages requiring
root edits remain pending. No manifest adoption or final Stage C gate is claimed.
### #152 Product Batch6: Draft Worker Notice

Following #150 landing at89c570a1 and exact3OS CI41399417402, review of the
actual current leaf found one remaining fixed-Ja worker-stopped notice. Localize
only that generated complete notice using captured startup UI language; preserve
Ja and unchanged #150 recovery/rejection advice. No #157/shared-presentation
production file is edited. The old pre150 prototype remains superseded.

Initial macOS fmt/check/focused Clippy and5 draft_saver tests passed; expanded
coverage adds real default/En/Ja config,0/1/2/10 retained drafts, ordered full
outbox release, once-per-Thread notification, Unicode snapshots and shutdown.
Final extended-test and exact-tip CI evidence are reported separately. Python
146/tooling audit passed; no final Stage C acceptance is claimed.
### #163 Unix IPC Namespace Failure And Fallback

Unix startup aggregates bounded, path-free candidate rejection reasons and
counts (with errno/error kind where available), and gives actionable permission
or length guidance. After the existing temporary candidates fail, a random
namespace directly under the validated data directory is the final candidate.
The same private-mode, owner, protected-ancestor, non-symlink, path-length and
identity/lease checks apply; endpoint publication and cleanup retain their
ordering. Windows named pipes and configuration are unchanged. Validation
results and untested environments are reported separately in acceptance.

### #169 Persisted Index Pause In The Footer (In Progress)

The selected conversation footer projects the saved index pause through the
existing read-only activity snapshot; the draft view uses a bounded snapshot
when initialized or notified. The endpoint-family key takes precedence
over the configured profile key; absent keys do not imply a pause. The footer
uses fixed bilingual classifications rather than provider prose. Pause-change
notifications request a fresh snapshot without reading the database on render.
`auto_history=false` alone does not create a badge; the current interpretation
shows a real persisted pause if one exists, as confirmed by the user; the
wording does not depend on that setting.
Focused macOS checks, including an isolated synthetic PTY, passed on main
99d10a78 after the direct-fact-read change. After #165 landed on 4b9c665e, the
author rebased while preserving automatic-compaction and index-pause facts; ten
focused library tests and an isolated PTY passed, including coexistence with
actual phase and context spans. The superseded task CI failed Linux and macOS
clippy on three unit-valued test bindings, now corrected. A second task CI passed
macOS but failed the Ubuntu synthetic PTY after switching conversations; the
initial activity read now includes the saved pause fact; pause notifications
invalidate only stale initial reads, leaving ordinary progress epochs stable.
An active stale initial read also requeues a fresh refresh. Fresh macOS checks
passed: `cargo check --tests`, thirteen focused library tests, one headless
integration test, and one isolated CLI PTY test. Exact-tip task CI remains pending.
Display classifies the saved value directly rather than depending on the
#173-removed drain helper. `pause::facts` supplies timestamp and identity, not
the display reason, so its unused result is not part of this projection. #173 landed on main at `c1d61d19` after 3 OS CI 41503286455; the
#169 author rebased. Fresh macOS checks passed: `cargo check --tests`, thirteen
focused library tests, one headless integration test, and one isolated CLI PTY
test. The pre-#173 task CI 41505082629 passed on Ubuntu and macOS but is
superseded; its Ubuntu job included the initial-selection and real synthetic PTY
regressions. Fresh exact-tip task CI, handoff, and post-integration behavior
remain pending.

### #174 Owned-work heading and status (In Progress)

Based on #169 `87d80574`, the owned-work heading shows the existing oldest and
last-output age text even when folded. Its status-bar summary is retained only
when the current frame gives the section zero height. The bilingual help
explains both locations. The other status facts are not removed; their overlap
and help coverage are documented in issue #174 for user decisions. Local
macOS type checking and three focused tests passed; exact-tip task CI,
integration handoff, and three-OS integration CI remain pending.

## Usage-limit retry cutoff (#188, local checks passed; CI pending)

Issue #188 compares explicit provider resets with remaining automatic retry waits. Long resets go directly to existing recovery wait; short resets allow only budgeted retries through the matching shared local guard. No guessed reset or new setting. Post-rebase `cargo fmt --all -- --check`, `cargo check --tests`, the short- and long-reset integration tests, the retry-window, bypass-lifecycle and shared-cache unit tests, and Python checks passed. Run three-OS CI on the pushed exact tip and record its result in the handoff; see [model HTTP](../design/model-http.md).
### #151 Resource Evidence (In Progress)

The resource guide records the previously completed three-repeat in-flight PSS
observations and clarifies that cold interactive startup includes owner startup.
These are historical fake-model measurements, not new provider measurements.
The historical sampler is not yet integrated into main; the guide identifies
its exact source and workflow. Review and integration CI remain pending.
### #152 stage C: Watch resource classification (2026-11-02)

Reviewed 33 `src/ui/watch.rs` Japanese UI literals on main
`9e822267d4` as Japanese arms of `WatchText::render` and
`WatchMessage::render`; each typed variant has a separate English arm. The
source remains unchanged from the earlier review base. No product source,
symbols or dynamic values changed. Other assigned files and cross-boundary
source-value provenance are not covered by this classification. Task CI is
pending.
### #152 stage C: Thread browser resource classification (2026-11-02)

Re-reviewed 79 `src/ui/threads.rs` Japanese UI literals on main
`9e822267d4` as Japanese arms of `BrowserText::render` and
`BrowserMessage::render` with separate English variants. Intervening changes
were limited to compact Revisit rendering and tests; the reviewed localized
resource arms were unchanged. No product resource, canonical symbol or dynamic
value changed. Other assigned files and cross-boundary source-value provenance
remain under review.
### #152 Received List Language Slice

The bounded received-record list uses the startup UI language for generated
headings, page controls, state labels and missing-text hints. Request and
received excerpts remain source text, subject to the existing sanitization and
length limits. This is one Stage C slice, not the full language audit.

### #152 rows, projection, and received-list batch (2026-11-03)

Localized received-list generated text follows UI language; source request and
excerpt data remain unchanged. Added bilingual coverage for row labels and
projection-generated titles, keeping canonical Japanese values and source
payloads intact. Scoped classification leaves only the unused
`NOTICE_SOURCE_OUTSIDE_WINDOW` candidate pending; see acceptance for exact
counts. Three-OS CI is pending.

### #152 Frontend Reader Localization (In Progress)

History detail facts, Watch bounded fallbacks, and streaming rebase notices use
the configured UI language. Persisted titles, bodies, and raw errors remain
unchanged. Validation and three-OS CI for this batch are pending.

## #152 Presentation-core English default (validation pending)

The scoped presentation-core slice makes the public tool/call heading defaults
English while retaining an explicit Japanese renderer; it also carries the
selected UI language through safe-detail recursion and uses English for the
trim marker's machine-facing title. Related inspection/management consumers and
language-specific regressions are updated. Only `cargo fmt --all -- --check`
and `git diff --check` are run locally per the current shared build-slot policy;
exact-tip three-OS CI is pending. This is one #152 batch, not final issue
acceptance.

### v0.7.0 release preparation

The 0.7.0 preparation branch updates the package version and finalizes the
release notes in `docs/development/release-v0.7.0-draft.md` (renamed from the
unversioned draft). The source cutoff is main
`0ca891bf3fa1ba6b826547cf683ce688365e9677`. Candidate builds, upgrade
verification, tagging and publication remain separate gates.

### v0.7.0 published (2026-11-03)

Annotated tag `v0.7.0` was published at main `abe16a34` at 2026-11-03T09:03:20Z
(release run 41607818833; candidate run 41606289933). The synthetic upgrade check
from public v0.6.1 passed with conversation schema 24 and RAG schema 4 after
`rag init`. Anonymous download and `SHA256SUMS` verification covered all six
public files. Details are in [publication](publication.md#v070-publication-2026-11-03).

## Slow-DB TUI submission responsiveness (#198)

Branch `hotfix/tui-db-stall`, based on main `f864c313`. The send worker, not the
UI thread, waits for DB admission/preparation. Previously the composer cleared
only on the saved receipt/projection, and the DB debug item reserved the entire
footer width before fitting the phase. Local pending snapshots now own submitted
input immediately; next-input editing is independent, failed submissions restore
only an unchanged composer, and late commits cannot clear newer edits. The phase
keeps its cells ahead of the unchanged DB debug item. Per the user's update,
label rewriting is out of scope; #172 review is deferred. No DB schema or Core
lifecycle change. Validation and untested scope are recorded in acceptance.
The disappearing phase also traced to `fit_spans`: its whole-label whitespace
normalization discarded a shimmer's first space span and then the remaining
phase. Span fitting now preserves whitespace/style and clips by cell width.
Local strict Clippy, 760 UI unit tests and the deterministic bilingual DB-gate
frontend regression passed. Delayed edit confirmations bind the pending request
and an untouched restored revision; draft-image retention includes both local
owners. Full UI integration and exact-tip three-OS CI are still pending at this
record point; this branch is not integrated into main.
The final local UI integration subset passed (86 tests; 1 existing ignored).
Handoff still requires the final pushed tip's 3-OS CI, not an earlier run.
### #194 Step 2: Explicit Reply Core

The reply-expected send flag, ordered durable admission notices, 128 pending
reply cap, explicit reply mutation, reply receipt fields, reply waits, admitted
duty cancellation, and Thread awaiting-reply projection are implemented on the
step-1 base. Migration 25 is provisional until integration ordering is known.
Run-end reminders/deletion outcomes and exec modes belong to subsequent steps.
Synthetic local validation is in progress; three-OS CI and integration remain
pending. No real-provider measurements are involved.

### #194 Step 3 and #197: Reply Lifecycle and Receipt Reclamation

Implemented durable once-per-message Run-end reminders with per-message sender
facts, then ignored outcomes; stopped/recovery work retains pending duties.
Recipient transitions and outcomes are in the deletion transaction; sender-deleted cancellation is deferred to the bounded history-GC receipt phase.
History GC now scans a finite receipt horizon in batches of at most 128 before
marking, retaining pending duties and live endpoint ownership. The branch stays
based on approved step 2, separate from the 0.7.0 release. Synthetic validation
and task CI are in progress; no real provider calls are part of this work.

### #194 Step 6: Reply TUI

Option B retains source glyphs and adds bilingual saved reply-state tags and
reply excerpts. `/replies` reuses the Thread-scoped bounded message popup;
applied requests enter a per-view, text-only composer mode using message.reply.
The existing submission acknowledgement path preserves failed and newer drafts.
Synthetic rendering and source-projection validation are in progress; final task
CI and review are required. No provider measurements or main integration.

## #194 step 6 port onto #198 (main 226c4f6d)

Rebased the authored reply chain onto the landed local-first composer hotfix.
Reply command PendingSend uses cleared_draft and restored_revision; submitted
text still clears locally before any DB result, while command acknowledgements
preserve newer input and failures restore only the untouched composer. Main's
#198 ordinary-send, attachment, autosave and edited-confirmation behavior is
retained. Added bilingual delayed-reply success/failure state/render coverage.
Native focused checks and default-scope CI remain pending at this record point.
No migration renumbering: the latest user order is hotfix index 25, then #194
26 and #172 27 after the hotfix lands; wait for that integration instruction.

#194 rebased validation update (2026-11-03): strict locked all-target Clippy,
27 send-state unit tests, one foreground DB-stall regression, seven reply
integration tests, and 190 Python script tests passed on macOS. Publication
remains blocked on approval for a new non-rewriting remote branch; no push,
new CI, migration renumbering, or integration is claimed.

## #194 chain on 0.7.1: migration 26 integration checkpoint (2026-11-03)

Steps 2/3/6 are rebased onto e3e32fcc; W3 step4 exec-reply and W9 step5 guides
are included. Schema26 follows the unchanged history index25; #172 remains27.
All guards, migration fixtures and upgrade scripts are reconciled. Main's
non-reply end_message_node_id retrieval and #198 local-first input are retained.

The user explicitly rejected oversized recovery refusal. Audit found the
reply-duty cap does not bound ordinary held messages; recovery now uses ordered
128-row units and a recoverable remainder, with remaining_held in existing
recovery status. The writer exemption ratchet is not expanded. A real-command
129-held queue send/retry/replay integration test and strict Clippy passed before
owner restart. Full final-tree local checks were restarted after interruption;
no interrupted execution is claimed successful. W8 second review and exact-tip
three-OS CI remain gates before W4 integration. #194/#197 closing comments wait
until the reviewed chain is on main.

#209 calibrated proactive target is under development on its task branch.
The target uses paired provider usage and request-character measurements;
verification, loop regression and three-OS CI results are pending. It is not
approved or integrated.
- #172: startup index recovery uses bounded indexed pages before workers start; a single oversized bootstrap record runs alone.
- #172: startup index recovery uses bounded indexed pages before workers start. New bootstrap Work records are capped at the existing 1 MiB recovery byte budget; oversized legacy records are deleted before payload selection and receive a compact recorded reason instead of running as an unbounded unit.
- #172: startup index recovery uses bounded indexed pages before workers start. Oversized work is split to the 1 MiB serialized limit. Identifiable legacy sources return to the existing held-aware admission path; unidentifiable work leaves a visible manual-rebuild requirement. No automatic full rebuild is triggered. Validation and CI are recorded in the handoff.

## #172 review follow-up on 461685ff

An isolated follow-up branch preserves original recovery authorization separately
from pause-retention provenance, commits enqueue barrier release independently
of failure recording/activation, and localizes a neutral manual-rebuild reason
only in management/details display. Migration stays 25 until integration after
the 0.7.1 hotfix and #194; #172 has the exact file checklist for renumbering this
migration to 26. Existing whole-Vec authorization recovery is tracked in #203,
not changed. W3 hotfix files/worktrees are out of scope. Native focused checks
and final default-scope CI remain pending at this record point.

#172 numbering clarification: the older 25-to-26 checklist is superseded by the
latest instruction to wait for explicit hotfix-landed confirmation, then plan
hotfix 25 / #194 26 / #172 27. No renumbering is performed in this follow-up.
Publication targets the requested baseline 461685ff and its existing remote
branch, preserving review ancestry rather than rebasing these migration changes
onto main before the separately coordinated integration.

#172 final-source local validation (2026-11-03): strict locked all-target Clippy,
67 index unit tests (two manual measurements ignored), two bilingual
manual-rebuild tests, 190 Python tests and 12 CI-reuse Node tests passed on macOS.
Language classification and integration layout/watchdog checks also passed.
Findings 1-3 are committed with tests; finding 4 remains open as #203. Default
CI on this requested baseline selects Linux; dispatch and outcome are pending.

#172 migration integration: recovery index is migration 27 after history index 25
and pending-reply index 26. Synthetic upgrade checks cover starts 24, 25, and
26; W3 recovery authorization, independent barrier release, bounded bootstrap
records, and bilingual status remain in the rebased branch.

#211: shutdown PTY observation now tracks persistent cells at completed frames,
with readiness-driven reads and bounded VT/screen diagnostics. Production grace,
input and shutdown behavior are unchanged. Local checks and native 50-before /
50-after observations are pending; W8 owns review and landing.

#211 follow-up: hosted native arm64 macOS run 41721976597 attempt 3 completed
50 baseline and 50 first-fix repetitions: 11 baseline failures, one first-fix
failure. In 24 fixed logs the rendered marker was absent from action-relative
raw output. The remaining failure was after the notice prefix, in child exit
waiting; its cause is not established by the available log. The helper now
continues readiness-driven draining through child exit and emits bounded VT
and screen diagnostics on exit failure. A real PTY writer exceeding capacity
covers this observation gap. New-tip checks and a fresh full comparison remain
pending; the first tip's successful 3-OS CI does not cover this follow-up.

#210 follow-up: migration impact is now explicit typed metadata in the startup
registry. The pending scope is persisted/unioned before migration, index-only
ranges skip FK scans, table scopes include referencing child dependencies, and
missing/legacy metadata falls back to full checking. Startup errors retain
pending validation even at the current schema version. Focused scope/startup/policy tests pass (6+4+3); a closed-snapshot clean startup
comparison measured 11.170/11.905/10.257s with the previous full policy versus
0.096/0.085/0.161s with explicit index-only skip. These isolate FK policy on
identical startup code, not UI-ready latency or cold-cache performance. See the
#210 acceptance record for stage times, controls and CI handoff evidence.
#151 objection 7 documentation-only follow-up: the resource guide now preserves
run 41526337673's completed Shellboy serve/TUI-hosted cases alongside the failed
compare/overall status. N=20 median observed maximum PSS was 34,223 versus 28,576
KiB across different owners/cases, not a TUI increment or improvement. Later
run 41553439861 passed compare but is a separate experiment, not a repair of the
TUI result. The bundled-guide check requires the table, source SHAs and limits.
Only the approved guide/status/acceptance/docs_cli files change; no runtime,
new benchmark, jcode execution or raw-artifact publication. Local macOS format,
locked check/tests, binary build and the focused bundled-guide test passed;
layout/watchdog and language gates passed. Final-tip default then explicit
three-OS CI is reported in the issue handoff; W8 reviews and lands.
Artifact 13123328064 permanent storage is outside this change and goes
to the reviewer's morning report, not an implementation or publication here.
## #192 session-owned input continuation

Continue W4's adopted design and filter on a task-isolated branch rebased onto
226c4f6d. Replace blocking Unix capability helpers with one session-owned reader;
Windows native console input sends no VT probes. Implementation and validation
are pending. #194 is accepted and frozen until explicit hotfix-landed notice;
no migration changes are included here.

#192 session integration: startup and normal UI share the same input owner;
queries precede the first draw without awaiting replies. Late measurements
invalidate width-keyed display caches, redraw, and persist via the existing
owner guard off the UI thread. Cached width is only the initial baseline.
macOS strict Clippy and focused decoder/filter/PTY/restoration tests passed;
three-OS CI and further error-retention coverage follow in the next stage.

#192 macOS CI follow-up: the exact `8e5cc49f` CI failed the force-shutdown PTY
Esc-return transition. Protected local reproduction traced Darwin `POLLNVAL`
for `/dev/tty`, followed by `WouldBlock`, starving idle Escape finalization.
The macOS `select` readiness correction passed strict all-target Clippy,
focused decoder/readiness tests and three consecutive protected-binary shutdown
PTY runs; other Unix retains `poll` with explicit invalid-descriptor errors.
Landing remains blocked pending corrected-tip local checks, W8 re-review and
exact-tip three-OS CI. Shared-target test artifacts must be rebuilt from current
crate roots and copied before invoking subprocess tests.
### #152 reconcile-34: operation catalogue language boundary (2026-11-03)

Owner decision: preserve `src/operations.rs` Japanese strings as UI catalogue
source, not model input. Consumer inspection found the typed labels/meanings and
field labels/help flow to the TUI projection in `src/ui/operations.rs` and
`src/ui/operations/metadata.rs`; global argument metadata is rendered there as
well. No model-request/tool-description/prompt/system-message/CLI-JSON consumer
was found. A direct frontend operation-title consumer was changed to use the
selected-language label helper.

All 320 Japanese catalogue literals are individually source-hash classified as
reviewed UI-side text. The current exact-source audit on main `ce4310d969` plus
the current reconcile-34 source tree reports `a=2916, b=1576, c=0, protected=4`; strict `--check` passes; the four protected records retain canonical and projection evidence. English
Catalogue fallback, global argument and frontend title tests pass. The current
source also passes `cargo check --tests` and the full library suite (2,019 passed,
20 ignored); current focused localization tests pass. Strict audit `--check`
returns zero category-c records; four protected records retain provenance.
Other branch verdicts are in the current #152 issue table. Default-scope CI,
formal acceptance, physical PTY and integration-tip all-OS CI remain open.
### #152 DB activity language audit

The DB worker status labels already choose English/Japanese pairs for every
known operation. This batch pins the 54 Japanese arms as localized UI resources
and adds exhaustive language-pair coverage; unknown operation identifiers keep
the neutral fallback. No operation kind or persisted data changes.
- #152 reconciliation: deletion/key-hint/count audit evidence recorded against current main in `docs/validation/language-audit-stage-c.md`; this is not Stage C completion.

## #214 bounded bootstrap recovery seek

Bootstrap recovery now selects each candidate with one effective lower key
bound: inclusive prefix for the first lookup and exclusive processed cursor
thereafter. Count and input-byte limits also apply before oversized legacy
handling, which starts in a separate page. The existing page transaction,
notification/yield boundary and explicit-retry/paid-work policy are unchanged.
Authorization recovery (#203) remains a separate branch/scope.

Synthetic regressions cover early/late/exhausted cursors on 10,000 pending
records, exact-prefix and adjacent-range boundaries, read-only VM-step probes,
an instruction guard on the actual page function, byte/count limits, restart
and per-page rollback. Native macOS arm64 local checks passed locked test
compilation, the five new bootstrap regressions and seven existing metadata
regressions; Python 197 tests, layout/watchdog and language checks also passed.
Strict Clippy and exact-tip CI results are tracked in the issue handoff.
#203: authorization recovery uses bounded keyset pages; synthetic tests cover restart, corrupt and oversized records. Validation pending.

2026-11-03 #203 follow-up: authorization recovery uses a single seek lower bound per query; late-page work is checked with SQLite VM-step counters on synthetic data. Three-OS CI is tracked on the published tip.

## #203 current-main recovery takeover

The six authorization-recovery commits through `7ea40b2637` are replayed on
main containing #211 and #214, on a new task branch rather than the author's
branch. They change `index.auto.` recovery and its startup caller only; #214's
bootstrap candidate selector, bounded page function and regression module are
unchanged. The shared count/byte constants retain the same values. Cherry-picks
apply without conflicts; focused and exact-tip native CI results are pending.

Old CI `41705246248` attempt 1 is inspected directly, not inferred from its name:
its sole integration failure is the blocked-worker force-exit test, waiting for
a raw contiguous `W/Enter:` before force confirmation. The saved PTY diff writes
`W/Enter` on row 14 and jumps to column 14 for `Keep waiting`, without writing
the colon. This matches the #211 raw-marker/differential-screen failure signature,
not an authorization-recovery assertion. It is not the separately unexplained
post-notice child-exit timeout. The old diagnostic retains only start/tail bytes,
so it does not reconstruct every earlier screen cell or prove all old failures
share one cause. #211's persistent screen/frame helper and output draining are
already ancestors of this task; no shutdown implementation is changed here.
#213 reply usability: adopted design confirms reply bodies are ordinary `user`
nodes on the recipient-side Turn when there is no sender Thread; that design
intent was reported on the issue before implementation. The design now states
how history provenance obtains the credential-free replier identity from
`reply.by` for replies without a delivery receipt. `wait --help` now documents
`reply_received` with its `message_id` example, and the CLI reference includes
the same invocation as the delegation guide. Focused local tests and default /
all-OS hosted CI are pending; W8 owns review and landing.


## Ubuntu shell-output failures: cause correction in progress (2026-11-04)

The earlier drain hypothesis was incomplete and its first candidate was wrong.
The first confirmed-group drain candidate used
`group_confirmed.then_some(drain_timeout)`, which enables the timeout precisely
when cleanup is confirmed; the correct predicate is the inverse. Local focused
tests passed after correcting it. A subsequent Ubuntu comparison still ran a
stale integration executable: all four source paths shared one Cargo target and
the candidate build reported `fresh=true`, while logs lacked the committed
candidate diagnostics and fixture. The comparison workflow now uses isolated
Cargo target directories and fails if candidate repetitions fail. Correct exact-
source Ubuntu evidence is pending.

The leading-dash test had a separate invalid fixture: `/bin/echo` is a
coreutils multicall executable on Ubuntu and rejects being invoked under the
symlink name `-x` (`Security violation: Requested utility '-x' does not match
executable name .../coreutils/echo`). This is not Bash option parsing. The
fixture now uses a small executable script named `-x`; the local focused test
passes. Correct isolated-target Ubuntu evidence and CI are pending.
## Optional clean redraw (#216, in progress)
## Optional clean redraw (#216)

Implemented one strict startup boolean `ui.clean_redraw` (proposed default OFF).
Overlay dismissal shares Ctrl+L's full-clear/resize path; moved visible history
rows are erased and rewritten through both physical edges inside the existing
OSC 8 backend, without duplicate diff writes. Ctrl+L is independent of the switch.
The scroll implementation is isolated in a separate commit. No glyph vocabulary,
platform branch, periodic redraw, thread, queue or dependency is added.

[Investigation and measurements](../validation/clean-redraw/README.md) include the
per-file EAW/source/literal inventory, actual-help width-mismatch and scroll-edge
surrogates, and production backend bytes at 80/100/120 columns. Dense output can
shrink, but sparse log scrolling adds 975--1921 bytes (+53.7%--127.0%); thus opt-in
is proposed, with the owner retaining the final default decision. Windows
hardware/font pixels remain unverified. Local fmt, 11 redraw tests, seven backend
tests, ten config-setup tests, the strict boolean test, locked check --tests and
strict all-target Clippy pass. Python 198, layout 105/watchdog and inventory
regeneration pass. The unclassified language inventory has existing pending
literals, so its zero-pending --check is not a pass. Current-main revalidation and exact-tip CI
remain pending; W8 owns review and landing.
## Grouped summary usage (#217)

Grouped `usage get` now scans retained summary-usage metadata in a separate
10,000-row rowid window with its own cursor watermark, groups by the saved first
request timestamp, and retains existing model-attempt fields. Each group adds
`compaction` (compaction/request/map/reduce counts and summary token counters)
and `total` combined token counters. Missing and malformed evidence is not
coerced to zero. The TUI labels model attempts, summary usage and combined total
as distinct sections. Synthetic tests cover half-open period boundaries,
missing/invalid timestamps and values, malformed metadata, no summary records,
and cursor continuation. Focused macOS tests passed (2/2), and a clean
`cargo check --tests` passed. Formatting, diff and 105-suite layout checks pass.
Push and default/all-OS CI remain pending. CLI
reference, English/Japanese User Guides and Agent Guide updated.
## #219 proposal 1: indexed interrupted tool-group candidates

Implementation replaces startup's completed-history scan with a transactionally
maintained candidate marker. Schema migration 28 backfills existing databases;
fresh schema installs the same triggers. Design and tests cover crash atomicity,
legacy rows, candidate equivalence, and bounded keyset enumeration. Default CI
41876622989 passed on pre-rebase SHA `3fdaee53565d822a666ffa90f9e743e1f55052c2`.
All-OS run 41878748584 attempts 2-4 failed only on two Ubuntu integration
tests (`slow_database_batches_binary_shell_output_without_losing_natural_exit_tail`
and `leading_dash_command_is_a_script_not_a_bash_option`); Windows and macOS
passed. Current main CI 41886037207 passed on
`44acf9555bdc4d3b5c5c6f4bf82ed398c9aa34b3`, so the two recurring Ubuntu test
failures did not reproduce on that baseline. The branch has been rebased onto
that main commit; final-tip CI remains pending. A later read-only snapshot of
the local schema-27 database (59,471 groups)
measured legacy candidate enumeration at 0.598 s on the first pass and 0.206 s
warm; after migration 28, marker enumeration took 55 microseconds and 12
microseconds, with zero candidates. Migration took 0.141 s and the temporary
snapshot was deleted. A separate same-copy rollback-safe comparison timed the
`interrupt_previous_work` body at 1.097229 s with the legacy full-predicate query
and 37.912 ms with marker lookup; both reported zero repaired, unresolved, and
retired groups. Timing excludes transaction begin/rollback and migration. This
local arm64 macOS observation is not a startup promise. Final-tip default and
all-OS CI remain pending.
## #218 Held Input Behavior In Progress

The visually unchanged shared-region checkpoints `07f78f2` and `74cddc5` have
passed default CI (`41868419181` / `41873034564`). The subsequent behavior stage
adds bounded saved-origin/completion facts to current-input reads, a persistent
held-input region, shared row painting/focus styles, independent strict
`ui.held_input_rows`, stable displayed IDs and existing asynchronous source/status/
cancellation paths. User/configuration/TUI guides describe the new controls.
Old compact painting helpers remain until the separate cleanup stage.

Local synthetic checks currently pass 11 held-region, 22 saved-input UI,
12 key-hint and 26 overlay tests. Language audit still reports the existing
1215 pending literals (not a zero-pending audit); its 28 helper tests pass.
The original live-work fingerprint remains pinned: after explicitly asserting
and reversing only the approved focus delta and canonicalizing equivalent
empty cells, all 864 cases match the unchanged original digest. A temporary
per-cell comparison with the checkpoint renderer confirmed that the earlier
Debug mismatch was `None` versus `Some(" ")`, not a visible/style difference.
That temporary renderer is removed; the standalone live-work 33, held 11,
shared-region 3, queue 22, worker 10 and strict held-row config integration tests
pass, as does locked test compilation. The five disconnected old compact helpers
still warn as unused until their separate cleanup. The behavior checkpoint has
no pushed-commit CI result yet. Cleanup, final-tip default/all-OS CI, final
measurements and W8 review/integration remain outstanding. No Windows font-pixel
claim is made.

### #218 Separate Compact-Removal Stage

Behavior is checkpointed at `553a426`. Subsequent cleanup removes disconnected
compact-only count/height/label/body/draw helpers and ports their width, grapheme,
control-text and large-draft tests to shared fitting/held drawing. It retains
saved-input status/source/cancel, replies, archives and bounded excerpts.
Independent post-removal metrics are in `validation/held-regions/`.
Cleanup validation passes 22 queue and 11 held tests, formatting, and strict
all-target locked Clippy. Final-tip default/all-OS CI is still pending; neither
stage-1 CI nor the behavior checkpoint implies feature acceptance or landing.

### #218 Palette Self-Review And Final Local Rebuild

A separate follow-up makes held metadata use the approved muted palette color,
with Dark/Light, selected/unselected and NO_COLOR cell regressions. The rebuilt
local suite passes 12 held, 33 live-work (including the original normalized
864-case fingerprint), 3 shared-region, 22 queue, 10 saved-input worker,
12 key-hint and 26 overlay tests. An earlier shared-target reuse ran zero held
and region tests and is explicitly excluded as evidence. Locked compilation
and strict all-target Clippy pass with warnings denied before branch CI.
The final palette measurement retains prior snapshots; held is 664/13/4 and
live/shared/held totals 3532 lines, not a simplicity/performance claim.

### #218 First Final-Tip CI Is Red

`41884515961` on `1ba45e4` fails Ubuntu assertions. Scroll/input fixtures omitted
the new five-row region; migration preserves their original history viewport,
row/page/source/resize checks rather than weakening the assertions. Dedicated
local UI/scroll and the two separately failing shell-output tests are being run.
No all-OS dispatch or final acceptance yet; no production scroll/shell source
change is part of this fixture migration.

Corrected fixtures now pass locally: 19 scroll-characterization, 4 input,
6 integration scrolling and 88 integration UI cases (1 ignored). Both CI-failing
shell cases pass individually on macOS; the Linux failure remains unexplained,
not dismissed as flaky. Next: strict local checks and new exact-tip default CI.
fresh schema installs the same triggers. Design and decision records document
crash atomicity, candidate equivalence, keyset bounds, and read-only snapshot
measurements. The 69-test `recovery_` lib filter and fresh-schema bootstrap check pass; default and all-OS CI are pending on the pushed tip.

## #219 proposals 2/3 follow-up (in progress)

On a single disposable read-only-source `VACUUM INTO` snapshot of the local
schema-27 database (3.5 GiB, 60,840 groups), migration 28 was applied before
measuring. The snapshot had nine interrupted-work Threads, one pending wait,
zero candidate groups, and one active attempt. `THREADS_WITH_INTERRUPTED_WORK`
with its correlated wait branch took 603 ms first / 114 ms warm median;
`WAIT_SNAPSHOT` over those Threads took 30 / 18 ms; `TOOL_CALL_SNAPSHOT` took
309 / 258 ms (zero rows); active-attempt cleanup took 295 / 30 ms (one row).
Full context capture plus `interrupt_previous_work` measured 1,796 ms before
and 881 ms after the proposed marker-backed query changes, on the same copy and
rollback-safe Rust harness; both captures had zero failures and both repairs
reported zero repaired/unresolved/retired groups. The copy was deleted. The
measurement breakdown and index rationale are posted to #219 comment
6644330052. Candidate-backed call snapshot and thread selection are implemented
with a synthetic equivalence fixture; focused test and hosted checks pending.
## #221 Markdown fallback (in progress)

Raw Markdown fallback reproduced for an anchor inside a `source_exact` block, a
render-width mismatch, and a rendered projection dropped by the 64 KiB metadata
bound. The display keeps the worker-rendered bounded source window for mid-block
anchors, retries an omitted projection once per view/width/anchor, and now shows
a readable plain-source fallback instead of an updating-only placeholder when
metadata remains unavailable. Fallback text is capped at 8 KiB total per node,
anchored near the selected source position, and marks omitted extents. Explicitly
anchored history reads use an 8 KiB window (versus the 64 KiB unanchored body
window); when the anchor is inside a fenced code block, the window retains its
opening fence and may extend up to 64 KiB. A synthetic worker measurement
rendered a 64,329-byte full body in 18 ms and its 4,841-byte anchor window in
2 ms (single local run; not a benchmark). Raw Markdown reported in real history
remains undiagnosed. Regression coverage includes long and multiple blocks,
anchor selection, metadata omission, width changes, and the retained resize
worker request. Focused tests and full validation are in progress.

## #215 post-commit data-safety owner scope

The owner narrows the gate to retained path/originals/provenance, committed
reasoning epoch, complete adoption and usable subsequent automatic or manual
compaction. No journal is adopted. Per-instance cfg(test) checkpoints inject
actual token cancellation after COMMIT and before the next stage, independent
storage error propagation, and target remeasurement failure. A separate case
rejects the production cleanup DELETE after a synthetic non-storage boundary
error. All four automatic boundaries are covered. Ordinary builds have no hooks.
On macOS through rust-slot, all sixteen boundary cases (four matrix tests), the
unchanged sixteen proactive integration regressions, cargo check with locked
tests, formatting and strict all-target Clippy pass. This includes normal Control
ContextEdit queue/boundary/downstream completion after owner reopen and validated
interruption-only suffix/revision accounting. Exact-tip native CI is pending.
Best-effort diagnostics are follow-up work, not a promise of successful writes
to failing storage. No production inconsistency was exposed in this synthetic
sample, and no production recovery fix or journal is claimed.
## #224 Stage 1 observability (landed)

Stage 1 landed on main at ab1a7197f7981875b9bbe9939964cf96efb15b75, with
independent review and successful exact-tip default and all-OS CI. Connection
waiting (stage 2) is separate; budgeted summary retries and parallel summary
requests (stage 3) are described below.

## #224 stage 2 connection-scoped waiting (in progress)

The owner-adopted per-profile FIFO cooldown is implemented across conversation,
summary, embedding and model-catalog requests. Waiters are bounded and removed
on cancellation; a completed non-429 probe releases the cooldown, and feedback
is fenced so stale completions cannot clear newer 429s. Actual admission waits are
recorded in existing attempt and summary observations. The state is in memory,
not shared across configured profiles, and is forgotten on restart. Each index
claim and selected search space is revalidated after waiting. Stage 3 summary
retry and parallel summary requests are described below.

Synthetic macOS focused checks pass for shared and isolated profiles, FIFO and
cancellation, long waits, no-send embedding/source fences, summary wait and
selection changes, proactive post-spill cancellation, #76/#188 regressions and
#215 fault cases. Independent review, exact-tip native CI and integration handoff
remain pending; no live-provider behavior is claimed.

## #224 stage 3 summary retry and parallel summary requests (in progress)

Summary map and reduce requests retry 429 and transient failures inside the
existing request budgets through the stage-2 gate (shared classifier in
`model::retry_class`; usage limits never retried; cached parts never
re-requested). The uncached map requests of one summary, and the batches of one
reduce round, are launched together with no concurrency counter; results return
in original order. Adaptive concurrency was dropped. Synthetic focused tests
cover retry, budget, usage limit, ordering, gate waiting, interleaving and
cancellation. Measurement (fake provider, fixed 100 ms per request, macOS
arm64 debug, synthetic 895 s shape, 11 requests in both modes, three runs):
serial 1352/1343/1365 ms, parallel 336/337/338 ms. This says nothing about a
real provider. The measurement test and its test-only serial switch were
removed after these numbers were recorded; the figures are not reproducible
from the tree. Review follow-ups applied on `issue224-stage3-v2` (rebased on
origin/main 46ce2f06, migration 29): single budget check, reduce failures
carry the same hint as maps, committed tests for a fatal failure with a
sibling in flight and for split ordering, design text states which failures
cancel in-flight requests. Resume point: exact-tip default and all-OS CI, then
integration; no live-provider behavior is claimed.

## #246 One-key rewind (in progress)

`r` on a selected request in the history focus, and `/rewind`, now read the owner's
facts with `thread rewind --dry-run` (the real rewind in a rolled-back savepoint;
adds `removed` nodes/turns) and show a confirmation (removed range; shell executions
after the request, file changes not undone, child conversations, pending replies;
undoable as a branch). Y rewinds, N/Esc writes nothing. Afterwards the footer notice
offers Alt+U, which opens the removed branch. Tests: dry run writes nothing and
reports the real rewind's facts, key dispatch and conflicts, confirmation text in
both languages across terminal width policies and 100/60/40/28 columns, cancel, undo.
Decision D-246-1 (review fixes applied: undo offer expiry, empty-draft check, late-result handling, attachment and late-arrival lines in the confirmation, wider no-write dump). Resume point: exact-tip default and all-OS CI, then integration.
Not claimed: a real terminal run (macOS Option-as-Meta for Alt+U is unverified).

## #266 Configuration read and write

`config.get`, `config.set` and the CLI `config get`, `config set` are implemented through the owner:
`src/config_edit.rs`, `src/control/config_ops.rs`, new dependency `toml_edit` (D-266). No field is hot-applied;
every changed field reports that it needs a restart. There is no
standalone edit path and no TUI form. Independent review fixes are on `issue-266/config-rw-2`. Resume point: exact-tip default and all-OS CI, then integration. The #265
`config.get` item is covered by this.

## #269 Connection setup, stages A and B

Implemented through the owner: `credentials.set`, `credentials.clear`, `connection.test` and the CLI `credentials set|clear`,
`connection test`; `config.get` gains `credential_source` and `credentials_file`. Stored keys live in
`credentials.toml` beside `config.toml` (`src/credential_store.rs`, `src/control/credential_ops.rs`); the lookup is in
`Connection::credentials_with` and `HttpModelClient::headers`. No schema change, migration, table, worker, event, queue
or dependency (D-269). A key stored now applies to the next request; a new or changed connection still needs an owner
restart. Stage C (applying `connections` without a restart) is investigated and planned in D-269, not implemented.
Branch `issue-269/connection-setup-4` (rebased on origin/main after #243 E3; `api_key_header` no longer needs `api_key_env`; review fixes applied); not pushed to main, no PR. Resume point: exact-tip default and all-OS CI, then
integration.
Not claimed: Windows behaviour (permissions, `ReplaceFileW` on `credentials.toml`), a real terminal refusing a typed
key, a real provider, IPC client use.

## History execution descriptions

History execution links expose an optional TUI-formatted shell description to
`history list` and `history window`; existing command and execution fields are
unchanged.
## #269 stage C: live connections (in progress, 2026-11-07)

Adds atomic generations to the existing shared HTTP registry, retains in-flight clients and startup embedding
identity, and adopts ordinary connections/defaults under `config_write` after durable file replacement. TUI uses
registry snapshots; missing Run connections use `config_invalid` recovery. No worker/table/queue additions.
Tests and final-tip CI are pending; this entry supersedes the historical A+B-only stage-C-not-implemented status
only after validation reported in acceptance. Client-visible response changes are specified in the protocol design.

### #269 stage C focused checks (2026-11-07)

The nine live-connection regressions and existing config-edit (31) / credential (21) suites passed on macOS at
`366bda0d76`; counts overlap in one credential regression. See acceptance for commands and scope. A+B has now landed
at `69b2af9227`; stage C will be rebased under a new branch name and checked at its final tip. CI/landing is not yet
claimed by this progress entry.

### #269 stage C W8 follow-up (2026-11-07)

Review identified mixed connection generations across a Run. The follow-up pins its start-time generation through
admission, tool continuations, retry and automatic summaries; TUI current-generation threshold/model regressions are
added. Focused local checks and exact-tip CI are pending. Earlier successful stage C CI did not establish this case.

### #269 W8 follow-up focused validation (2026-11-08 JST)

Run-pinned admission/body/summary/retry and TUI model/threshold regressions passed (6 lib + 8 integration), along
with 21 proactive fault and 11 model-picker cases, check-tests, strict clippy and language audit. See acceptance for
fixture corrections and shared-target evidence limits. Exact-tip normal and all-OS CI remain the handoff gate.

## #259 remove small non-boundary restrictions (in progress, branch issue-259/remove-constraints)

Removed caller/recipient-based guards in reply/cancel, the self-target `--expect-reply` gate, and the new-parent send refusal for a still-owned live subordinate Run (ownership remains unchanged). Rewind now allows definitely unadmitted queued input but keeps the live-Run and unknown-admission safety guards. Removed configurable strict unknown-shell-key rejection; unknown keys are ignored with bounded warnings, while duplicate and malformed arguments remain rejected. `exec` input now shares the CLI 8 MiB stdin frame bound instead of 128 KiB. Focused checks pending.
## Storage status capacity thresholds (#265; branch issue-265/storage-threshold-read)

`storage.status` now reports configured logical capacity `warning_bytes` and
`limit_bytes` alongside the existing measured bytes and threshold booleans. These
two scalar values let external clients display the capacity meter without a DB
scan. Focused integration regression passed. The read-only language inventory
scanned 416 files; it reports 16 pre-existing pending literals in unrelated
files (the fail-on-pending gate remains red). Full test type-check and default/all-OS
CI are pending. Per-Thread storage and usage-by-model remain outside this bounded
change.
### #267 bounded index reclamation takeover

W2's uncommitted reclaim work was inspected and selectively reused in a new owned task worktree. The revised design
separates the durable `removing` decision from existing maintenance reclamation and avoids an epoch table. Bounded
float/int8, reopen/resume, rollback and indexed-lookup regressions are being validated. No passing CI is claimed yet.

## #262 — human decision requests

Implementation is being developed against schema 34. It reuses the pending reply receipt, with `to_human=true` in `message.ask` acceptance and the saved receipt. There is no new table, migration, worker or queue. The client wire read is `thread.get` → `awaiting_replies` (per Thread, bounded at 128), with `recipient_kind`, `recipient_thread_id`, `excerpt`, `created_at`, `elapsed_ms`, `delivery_status` and `reminded`; answer via `message.reply`. `events.wait --thread` is the change hint. Focused verification: frontend inbox 10 tests; summary 5; reply lifecycle 9; localized detail 1. The archived-question regression was added and reply tests pass. The final reply suite (including archived Thread ask), `cargo check --tests`, and TUI region test pass. Remaining: final acceptance sweep, rebase, and CI.

### #270 common instruction files

Implementing explicit `extra_instructions`, bounded fail-closed observation in the existing file lane, next-Turn
snapshot/live config adoption and source inspection. Focused fixtures cover ordered prefixes, captured-body reuse,
file bounds and live edits across a tool continuation. Full validation and CI evidence are pending; no green claim.

#270 focused six regressions and the full local standard check pass. The remaining handoff gate is the pushed tip's
normal and all-OS CI. Explicit common files use existing snapshot/file-worker/config adoption paths; no schema added.

#260 continuation investigates the historical load-sensitive integration cases from main `aee6ab96`. A remaining
slow-DB fixture liveness race is replaced by a committed-byte/explicit-EOF handshake. Focused checks are pending;
recent unrelated migration/schema failures are kept separate from load evidence.

## #273 branch-relative usage and kind (in progress)

Adds `usage get --since-node NODE`, resolving one selected-path node timestamp to the existing inclusive time lower bound; it is mutually exclusive with `--since`. Grouped reads resolve to that Thread instead of the all-Thread default. Aggregate candidate and statement plan are unchanged. `thread.branches` reports persisted `fork`/`rewind`; old unrecorded branches report `unknown`. Nullable branch_kind migration 37. Focused query-plan/step-count, provenance, migration and request-path regressions pass on the current worktree, as does `cargo check --locked --tests`. The exported protocol schema regression also passes. The post-rebase `cargo check --locked --tests` and all focused regressions pass, including migration 37 after main migration 36 and exported schema. Format, test-layout and normal language audit pass; exact-tip CI remains pending. Protocol, CLI reference, and Agent Guide updated.

### #275 live reasoning activity

`events.wait --reasoning-activity` returns bounded active-attempt metadata independently of `--text`: request attempt elapsed time and cumulative observed reasoning UTF-8 bytes (unknown until deltas arrive), without reasoning content. It reuses the existing in-memory change clock, attempt cap and stream guard; no saved data or worker added. `events.reasoning_activity` advertises support. `cargo check --locked --tests` and focused clippy pass. Clock/runtime unit regressions pass. The first standard CI found a missing generated schema registration and a test expectation mismatch; both are fixed. Protocol-v4 schema is regenerated with the `events.wait` request option and the `events.reasoning_activity` capability; all 32 protocol integration tests pass. Exact-tip focused change-clock (19), events-text (9 plus 1 ignored), and events-wait (17) suites pass; the CLI independent-opt-in test passes. The language audit scanned 417 files with no inventory change. Push and exact-tip standard/all-OS CI remain pending.
The previous branch-by-branch ledger is retained in [status history](status-history.md) as a point-in-time archive; its branch names, pending checks, and handoffs are not current status.


---

# Development status

## Core v0.18.0 release preparation

Published checkpoint: `cb6ab137fc38667aa00c8ba94d41b89873dbbe96`, IPC 54,
owner database migration 78. This is the preparation baseline, not a tag or
release. See the [effective specification](../design/effective-spec.md) and the
[validation record](../validation/acceptance.md#core-v0180-release-preparation).

### What landed since v0.17.0

- **The TUI is a protocol client.** #311 landed at `41f9f9d` (IPC 53). It
  attaches to the owner for the selected data directory or starts a detached
  owner. Quitting the TUI or losing the terminal does not stop the owner or
  its live work. Relaunch restores the saved draft and view. Owner loss is
  shown as a disconnect, not an automatic reconnect or resend. The TUI has
  no embedded owner or private SQL. The selected History observation is
  coherent; header and sidebar reads have independent freshness checks.
- **Operation and work evidence.** The owner reports typed operation receipts,
  delivery and Stop outcomes, and reply duties that stay open during an
  ask-back. New sends use safe-boundary or completion delivery, not immediate
  delivery. Wait cancellation ends observation, not the target Run. Schedule
  skip notices are opt-in; named service endpoint lookup does not start work.
- **Docs, artifacts, and Context.** Bundled and registered Markdown can be
  browsed offline. #479 adds list, add, and remove against the running owner's
  selected config with a stale-edit check (IPC 54). Artifact reads and scheme
  filters landed. Experimental per-Thread Context commands landed, followed
  by explicit opaque result declarations at the protocol boundary (`3f27d666`),
  with no change to command behavior. #474 documents skills, external MCP
  bridges, and explicitly selected team knowledge stores.
- **Retention and resource bounds.** Landed changes include operation-epoch
  rollover, shell descriptor admission, instruction snapshot reuse, raw-output
  age retention, stale pin cleanup, adopted attachment omission, and reduced
  replay work for long histories. The numbered migrations and IPC notes record
  the persisted and wire changes.

### Restart point

Resume from published `origin/main`. The [#463 release tracking list](https://github.com/tya5/shellboy/issues/463)
tracks #450 items 6/8, #476, #459, and #448. Keep #476 stacked on #450;
record the exact hosted result before landing and add each release-note entry
only after its change lands. #467 is not required for this release; #481 is
post-release work, and item 4 was withdrawn. Qualify the actual release
candidate separately. The real-host swap remains open on #311; native terminal
and device acceptance are not implied by hosted CI. This docs update makes no
installed-binary change and does not tag or publish a release.

## Historical work records

The entries below preserve their original branch and verification status.
They are not the current release checklist.

## Core #451 raw age retention starts without a collect

Branch `task/core451-raw-retention-start`, stacked on
`task/core450-growth-1-4-7`. The raw cursor treats an unknown age deadline as
"scan" instead of idle: a new owner's first raw signal learns the oldest
retained output's deadline, and after a pass that left nothing retained the
next Run-end or shell-completion signal reads only later outputs. Pin-held
candidates keep the resume position. Not landed.

## Core #450 items 1, 4 and 7: long-running growth

Branch `task/core450-growth-1-4-7`. (1) A Turn with an unchanged instruction
observation references the previous Turn's snapshot row; history GC's
`instructions` stage deletes snapshots no Turn references (migration
`0069_instruction_snapshot_turns` adds the Turn index). (4) Raw GC deletes
`raw_tombstone` markers whose execution is gone and collected, superseded
schedule/service executions with their markers; the latest execution of each
definition stays. One marker owner (`Work::RawMarkers`) settles them from
requests persisted in `app_meta` by the producing transaction, so a deferred or
interrupted unit resumes from a saved position (rows visited). (7) Every
`runtime_pin` row belongs to a `PinLease` registered as live; a dropped lease
marks `Work::Pins` and the maintenance owner deletes pins whose lease is not
live and fails `creating` images of finished saves, in bounded units (no
release queue, slots or retry). Startup removes crash-left
`tmp/<uuid>.png.tmp` in one forward scan of bounded visits. Not landed. Raw age retention not arming without a
collect or capacity excess is #451 (stacked branch above); items 2, 3, 5, 6 and 8 remain.

## Core #449 opt-in notice for skipped schedule occurrences

Branch `task/core449-schedule-skip-notice`: `schedule add/set --notify skipped`
saves the notice on the definition (migration `0068_schedule_notify`,
`schedule.notify_json`; `--notify none` clears it; `schedule list` shows it).
An occurrence skipped because the previous execution is still active then sends
one owner notice from `schedule:<id>` in the transaction that advances
`next_at`, keyed `schedule-skipped:<schedule>:<scheduled_at>`; a key already
saved sends nothing. Default stays silent. Not landed.

## Core #445 artifact.read and the URI scheme contract

Branch `task/core445-artifact-read`: `artifact.read` returns one regular file of
an exact artifact version as base64. The owner applies the scheme contract
(`shellboy-app:` folder by relative path, `file:`/absolute path as one file,
everything else refused), bounded by the smaller of `limits.attachment_file_bytes`
and what fits one reply frame (refused by size before reading). The read runs on the attachment blocking-file pool.
`artifact add/update --uri shellboy-app:./dir` joins the folder to the CLI cwd and drops `.` components lexically.
Protocol notes in `protocol-versions/next-445.md`; no schema migration. Not
landed. The 8 MiB reply frame caps reads below the 20 MiB default
`attachment_file_bytes`; no ranged read (decided 11/26).

## Core #441 exec waits while the reply duty is open

Branch `task/core441-exec-wait-open-duty`: `exec --result reply` classifies the
saved duty with `control::reply::is_open` and returns an ended duty without a
wait. An open duty (`pending` or `awaiting_own_ask`) gets one `reply_received`
wait for the rest of the deadline: `satisfied` returns the reply or exits 4 on a
terminal state without one; the deadline (5 `timeout`) and input for the calling
Thread (5 `interrupted`) name the state from the wait's snapshot and leave the
duty open; any other result is `owner_error` (6). Not landed.

## Core #433 reply duties awaiting an own ask

Branch `task/core433-awaiting-own-ask`: a reply duty whose Thread asks back and
ends its Run becomes `awaiting_own_ask`; the asker's Run that receives the
answer or outcome owes it again, and ignores it if that Run ends unanswered. One
open/terminal state rule in `control::reply` drives blocking, reply, cancel,
deletion and settlement; migration `0067_open_reply_duties` widens the
open-duty indexes and adds the owner-Run index. Landed (Protocol 43, migration
67). The exec follow-up is #441.

## Core #421 Unit 2: operation evidence

The public result registry describes the existing `operation.get` envelope as `OperationReceiptDetails`. Receipt storage and replay are unchanged; client adoption is separate.

## Core v0.16.0 release preparation

The [release notes](../release-v0.16.0.md) describe the published main source
used for the preparation branch. This branch does not tag or publish a release.

## Earlier main contract checkpoint

Owner schema 65, standalone RAG schema 5, IPC 26. See the
[effective specification](../design/effective-spec.md) and numbered migrations.
The #379 Guide pass landed; the numbered protocol notes remain canonical.

- #386/#388: explicit opt-in conversation probe and typed transport evidence;
  diagnostic secret protection and advisory credential permissions are landed.
  This does not establish Windows device acceptance or make exports share-safe.
- #391: held Revisit receipts do not block ordinary active-Turn input.
- #392: Windows local redirection, network-directory refusal, sharing-conflict
  diagnostics, and effective shell PATH handling are landed.
- #395: unused confirmation capture and the duplicate DB no-progress reader
  are gone; new snapshots omit mtime, and view state uses the existing input
  column default. No schema change.
- #397: declared scopes govern startup FK checks including rebuild precommit.
  The source audit is not a measured SQL speedup or a startup-progress feature.

Older preparation and qualification sections below are historical snapshots,
not statements of branch or release status today.

## Core #385 resend assembly

The selected-path replay loader limits working assembly independently of cache
retention. A request beyond the bound enters existing Turn recovery with a
typed `input_limit`; no shortened history is sent. See the
[replay design](../design/replay-cache.md#resend-assembly-limit-385).

## Core #311 client cutover (4d) checkpoint

The cutover is not started in code. 4c (`draft.list`, submitted outcome on
the draft record) and 4g (`attachment.reload`) are restacked on 4e/4f. The
TUI still owns `Control`: several private reads and wakes have no protocol
read yet. They are listed in
[the TUI client design](../design/tui-client.md#unit-4d-cutover-gaps);
resume when each has an approved owner read.

Slice 2 (live work) is on `task/core311-4d-s2-live`: shell waits on
`shell.list`/`shell.get`, the index pause from `index.status` and context
usage from the display `thread.get` replace the TUI's wait registry, pause and
context-usage private reads
([design](../design/tui-client.md#live-work-and-header-facts-4d-slice-2)).
Slice 2b (`task/core311-4d-s2b-activity`) moves the rest of the activity
to the owner's `thread.get` `activity`, shared with the window observation,
and live work to `shell.list`/`shell.get`; the activity snapshot read and the
TUI live-work SQL are deleted.
Slice 3 (wakes): the TUI's only owner wake is its owner-wide `events.wait`,
now with `index_changed`, `retention_changed` and opt-in `output` entries.
The private index, GC availability, owner-state and display-output wakes and
the in-process output markers are deleted. Runtime receipts settle through the
matching mark or their target's Thread.

Slice 4 (management) is implemented on `task/core311-4d-s4-management`: F8
shows the owner's result of the command it ran, with no in-process reads or
refresh; `index status --coverage` carries the coverage window; F8 Storage
shows `storage status`. Continue with slice 5 once slices 1-3 land.

## Core #311 selected history client (4e/4f)

The TUI's selected view, history pages, windows, rebases, saved-message
install and node hydration read the native window observation and positioned
display extents, ordered by the owner's `read_sequence`. The private history
queries, the client payload projection, the refresh snapshot and the private
queue and receipt readers are gone. See
[the TUI client design](../design/tui-client.md#unit-4e4f-selected-window-client)
for the remaining separate private reads.

## Core #311 saved change delivery

The TUI now consumes saved Thread invalidation through instance-fenced native
`events.wait`, without a private saved-change fallback. A cursor gap schedules
bounded readback in the existing scopes. Live preview and operational diagnostics
still use the embedded paths; this is not the final client cutover.

Schedule and Service list reads use the connected native owner without a
direct fallback. The remaining native reader and subscription migrations
precede the detached startup and typed disconnect cutover in Unit 5.

## Core #311 native Thread archive

Thread List and management archive/unarchive use the selected native owner.
Thread List still acts on the displayed Thread ID and its descendants, and
reports the number of changed IDs. There is no in-process mutation fallback.
Launch, subscriptions, disconnect and draft handling are unchanged.

## Core #311 exact-ID intervention

Ctrl+B and `/background` target the foreground execution observed in the
current conversation; Esc targets the observed Turn. Both dispatch native
#402 commands to the selected owner. If no foreground execution is observed,
backgrounding reports a local failure and makes no owner request; a rejected
slash command keeps the original input. This slice does not change launch,
subscription, or disconnect behavior.

## Core #382 attachment replay prefixes

Attachment source slots no longer carry changing status text. Successfully
adopted requests save the bounded non-binary suffix before the response. Binary
changes, lost authorization, and availability or budget transitions take
precedence over cache stability. No schema or protocol change.

## Core #381 IPC client read bounds

State-filtered Thread pages have a bounded candidate scan, status chooses SQL
page keys before projection, and list reply counts disclose lower bounds.
See [the protocol changes](../design/protocol-versions/19.md).
## Core #381 history reads (items 7 and 8)

Window sources and execution candidates are bounded independently of response size. Exact saved JSON audit bodies read byte ranges; decoded and parts projections retain their full-rebuild fallback. No migration or stored projection.

## Core #379 CLI and guide audit fixes

Shell waits resolve the owning Thread like `shell get`, including service executions without a Run. The CLI help and guides now distinguish direct self-waits from dependency cycles, live config adoption from restart-only changes, owner RPC selection from startup config, and Thread wait cursors from shell read cursors. They also explain rotation recovery and quoting dotted connection names. No schema or protocol number change.

## Core v0.15.0 published

Core [v0.15.0](https://github.com/tya5/shellboy/releases/tag/v0.15.0) was published
from `318abee0609eeb3b15a3a21b74b85f816c7d3ea0`. Post-release main moved to
`0.16.0-dev`.

Core [v0.14.0](https://github.com/tya5/shellboy/releases/tag/v0.14.0) was published on 2026-11-23 from tag commit `b644b3c`; see the [release notes](release-v0.14.0-draft.md).
- #377: skip unreadable common instruction files with typed Run warnings; hash-checked config edits reconcile stale live values without rewriting unchanged files.

## Core #370 asking a person versus asking a Thread

A model ask addressed to its own Thread is refused with `invalid_argument`
and a hint to omit `--thread` when asking a person. Ordinary sends and named
questions keep their routing. CLI help and the Agent Guide explain the distinction.
## Core #376 CI check speed

The standard checks run the same feature-only DB observation test in a small
external harness instead of linking the full integration suite again. The
collected-source query test still adds 10,000 unrelated relations to the real
schema and checks the same VM-step bound and index; its seed uses bounded tool
groups to avoid quadratic recovery-trigger work. No tests were skipped and no timeouts changed.
The four independent live PTY scenarios are separately scheduled by libtest
with the existing thread budget. The stream test waits for an opted-in reader
to observe the reasoning delta before asserting that the opt-out view has no
change, removing a fixed 30-second negative wait. No new scheduler or shared
database, and no watchdog or platform gate changes.
Hosted before/after timing awaits the next green all-OS landing run.


Hosted Unix checks reuse the real CLI built by the normal test suite for
fallback-namespace verification before running the separate DB-observation
feature build. Hosted timing savings are not yet verified.

## Core #309 pending message tests

Cancellation ID validation and the send request's default delivery mode are
now tested at the protocol boundary. The cancellation test still checks
outcomes, replay, and archived references without probing the history GC
predicate directly. The retired-copy test still checks space reclaimed and
exact replay after admission, without asserting the database schema version.

## Core #309 preparation tests

The settled-completion test now runs in `state::tests` against the database
schema directly, without an owner, Control, or HTTP. The stop tests check the
saved receipt reason and that concurrent stops start no model attempt, rather
than asserting write order or generation counts. The shell-background and
connection-reload tests retain their behavior checks without a scratch-file
assertion or a pointer-identity check.

## Core #309 headless shutdown witnesses

The headless signal test checks that repeated TERM during a Ctrl-C-initiated
drain still allows a clean exit and reopening. Dedicated forced-owner-death
tests cover shutdown crash boundaries; headless startup interruption remains
a separate witness.

## Core #356 per-version protocol files

Bundle `bundle/core-wire-a` moves the per-version sections of
`docs/design/protocol.md` and `events-and-external-protocol.md` (protocols
5–15; 9 is a pointer to its #346 note) verbatim into
`docs/design/protocol-versions/N.md`; `protocol.md` keeps one pointer line. A
wire patch now adds `protocol-versions/next-<issue>.md`, and
`scripts/land-protocol.py` merges those into `N.md`, deletes them and rewrites
links. Links to the version title target the file, so a later batch addition
does not break them. Stray in-file headings are numbered in place. Rule:
[setup](setup.md#protocol-number-at-landing-356). Tests:
`scripts/tests/test_land_protocol.py`.

## Core #309 compaction fault tests

Removed duplicate cancellation and deletion witnesses and retired-write assertions. The existing fault matrix covers all four cancellation stages; production code and shared fixtures are unchanged.

## Core #309 compaction failure tests

The former runtime new-Run failure-memory witness is superseded by the direct
compaction test with real persisted Run and Turn boundaries. Existing provider
classification, retry, and same-scope suppression witnesses remain; older
validation records naming the removed runtime test are historical.

## Core #359 migration numbers at landing

Branch `task/core359-land-migrations` (on #356) extends
`scripts/land-protocol.py`: `next_<slug>` migrations are numbered main + 1, + 2, …
in batch commit order in the same commit as the protocol bump. The table-rebuild
list (39, 51, 52, 53) moved from `storage::migrate` and
`check-release-upgrade.py` into a first-line marker in those four SQL files;
the release-upgrade choices, the error catalogue's supported range and two
script tests now derive the current schema instead of naming it. Rule:
[setup](setup.md#migration-numbers-at-landing-359). Tests:
`scripts/tests/test_land_migrations.py`. Next: the integration owner uses it on
the first batch with two migrations and records the result.

## Core #356 protocol number at landing

Branch `task/core356-land-protocol` adds `scripts/land-protocol.py` and its
synthetic-repository tests (`scripts/tests/test_land_protocol.py`: no wire
change, schema definition change, `Protocol next (#12)` heading only, second
run, version two ahead). The rule is in
[setup](setup.md#protocol-number-at-landing-356). Mentions inside a code span
and the docs' own rule text are not rewritten; `#protocol-12-` anchors are.
No Rust source changed. Next: the integration owner runs it on the first batch
with a wire change and records the result.

## Core #348 Thread-owned services

Services share the timed-schedule table, maintenance dispatch, and shell cleanup. The owner preserves enabled services across shutdown and startup, but does not restart them after their own exit. The collector rotates output for Thread-owned executions only. See [Thread-owned shell definitions](../design/thread-owned-shells.md).

## Core #324 deterministic Ubuntu integration witnesses

The candidate branch `task/core324-nondeterministic-tests` is based directly on
`origin/main` at `116e82e5965dbc2c736849659f9f48db21788873`. The corrected
candidate `44a072334dcf3a44cc3d135c3d07bcc8eba693b7` passed normal Core CI run
`44895968872`; the 23bd095a SHA is a historical RED (run `44894914451`), not current.
The refused-endpoint
test leaves its loopback port closed for the complete finite retry budget and
checks the initial attempt plus all eight configured retries, all with zero body
bytes sent. It makes no later-success claim. The proactive fixture documents
that proxy arrival orders only against the committed attempt admission, not later
attempt state; report capture selects the k-th committed `model_attempt` row for
an accepted Turn by the test-owned Ordinary-request ordinal. The Driver awaits
one request attempt through response handling before admitting the next; the
proxy body carries no attempt ID. Summary absence uses the persisted per-Thread
Summary-usage `requests` ledger; `UsageLedger::begin` commits it before the Summary
POST (`src/compaction/usage.rs:151-160`, `src/compaction/single_request.rs:599-602`),
with a comment that these witnesses move to the unified #328 request pipeline. The U2 Stop test records the exact Run's model-attempt
count at RunStop acknowledgement and compares it after that Run settles; `control/driver/request.rs:116-135` awaits durable attempt admission
(the `model_attempt` insert at line 408) before `control/driver.rs:390-399`
starts the HTTP request. The test therefore uses the existing DB admission record,
not mock-proxy parsing order, as the Stop witness. The retry matrix still retains
the non-strict root-`response` metadata 500 as fail-closed; the #315 strict
one-key terminal retry-positive test remains separate. No product source,
protocol, state, table or dependency changed.

The resumed U2 request is selected by its unique input text after `recv`; unrelated
already-admitted inbox entries are dropped. Its report evidence is bound to the
Turn returned by that exact `send_accepted`. On the current candidate, pinned
formatting and `cargo check --tests --locked` passed. All three registered focused
selectors passed individually: refused finite-budget exhaustion, typed/nontransient
terminal retry refusal, U2 stopped-spill adoption, plus the later failing-Run identity
case and the affected proactive ordinal fixtures. Pinned formatting, test compilation,
all-target Clippy and `python3 scripts/check-test-layout.py` pass on current local
source. Exact-SHA CI run `44884264205` is RED on parent `abc5756f7fb5a387c9c4a51082fd4e53666a0f0e`
in `legal_new_run_reopens_provider_failure_memory`; its bad independent-Run equality
was replaced locally with record/request-owned identity. The whole-file audit was pushed as `b448df143a439882465e417d660fa05f070a3c87`.
Exact-SHA CI run `44890427963` was RED (Ubuntu: 1411 passed, 8 failed, 18 ignored):
four scope-summary assertions omitted one later explicit Compact Summary from the
Thread ledger total; the bilingual content-filter count used the wrong loop count;
the idle agents-reference query selected a prior Run-targeted event; and one
companion context helper still passed the Thread ID instead of the accepted Turn.
These were corrected locally, and all eight reported selectors now pass focused
re-runs. Exact-SHA CI run `44892130126` passed on `a8d97b5843746f6cd18708222776b3364e0458ca`.
Reviewer round 3 traced the intermittent 3-attempt versus 1-attempt result but did
not establish a concrete cause. The proposed HTTP chunk-boundary explanation was
retracted: complete SSE frames are buffered and terminal classification should not
vary with Body chunking. The chunking fixture change is reverted; the retry test keeps
its original assertion/verdict. Its assertion message now includes bounded per-attempt
`model_attempt` state, saved classification fields from `error_json`, and HTTP
`rate_observation` facts for #329 investigation. The whole-file audit remains intact.
The attempt diagnostics and restored fixture framing passed focused validation. The
historical 23bd095a RED (run `44894914451`) came from a shared Fixture helper comparing
all HTTP request-log rows against attempts for only one Turn; the corrected 44a07233
source restored the helper and passed CI run `44895968872`. Reviewer follow-up now
removes nonpersisted evidence fields, bounds diagnostics by whole attempt records,
restores the original proxy assertion, and corrects this status. The full integration
suite was not run locally.


## Core #325 CLI unique-prefix IDs

The shared CLI target-ID resolver, owner `id.resolve` observation and reply-not-found pending-duty details are implemented from landed base `7aa240f7386f9186ed0a0aeace9892b2cb9390d7`. The resolver covers Thread/message/Run/shell execution fields (including `parent_id` and recovery `run_id` wire aliases); full IDs stay exact, nonempty prefixes are 8–35 characters, and empty strings pass through as command sentinels rather than IDs. Wire target commands receive resolved full IDs only. Owner resolution reads at most nine raw ordered rows from existing lookup indexes before visibility filtering; a full nine-row sample is conservatively `prefix_too_short`, never a uniqueness result. It adds no database schema/index, dependency or persisted state. Protocol remains v6; `Welcome` advertises `id.resolve`, and the CLI checks it before sending a prefix query. Reply not-found details reuse the bounded pending-reply read scoped to the authenticated caller Thread; only `message reply` prefix not-found includes these candidates. Offline `thread request` inspection remains full-ID-only.

Pinned fmt, `cargo check --tests --locked`, Clippy with `-D warnings`, test-layout and focused resolver/CLI/IPC/reply/protocol-schema selectors passed locally. Exact-SHA run `44905626185` on `c67c646ac0f0e25533a6b6de75ad3b22dca47141` was RED (1423 passed, 4 failed, 18 ignored). The two ratchets and protocol expectation were updated for the new read-only command/capability; the missing Thread CLI expectation now reflects `not_found`; the tool-repair fixture now supplies full IDs at CLI boundaries. Those selectors pass locally. The compact-list selector, which failed once in that full CI run, passed four isolated repetitions locally; no cause was established. Exact-SHA run `44907322580` on `2f4db9ef50f3887861f9a2d2826b53f2a91a5062` was RED only in unchanged `runtime::background_read_keeps_target_raw_separate_from_message_send_and_observer_output` (`tests/runtime.rs:334`; 1426 passed, 1 failed, 18 ignored). This failure is tracked as #330; it is unchanged from the landed base/path and is deferred without a rerun-as-fix or diagnosis. The current small follow-up implements Claude's nine-raw-row truncation rule, reply-prefix duty candidates and offline inspection exclusion; its exact-SHA CI is required. The complete integration suite was not run locally.

## #315 Retry after partial output (owner-policy successor)

The latest owner decision removes `response_retry_partial` and permits strict
untyped Responses SSE terminal retries after output for conversations. The
previous local/CI candidate is historical, not validation of this successor.
Independent source review and separately admitted validation are the next gates.

## Core U2 proactive Driver/Stop causal repair (complete qualification pending)

The clean source delta is six files on parent `49f6c8fdeae90205808f14f7e816fba56a679601`; immutable final patch SHA-256 `f353a7ab28fccde07d0e60fcca43c363c3b6345b1d171c76d724cc1868fc9235` is in `.local/private-reports/studio-current-20261113/closed-stop-uninstrumented-final-clean-20261118/`. The independent bounded source closure is `.local/leader/core-u2-closed-stop-2915ecb-causal-repair-review-20261118.md` (SHA-256 `533d6873e0052714fd9d71f8f0c08accc0559093dcf5ceb48200770cfc7bfad0`); its prior review variants and the instrumented correlated trace remain separate immutable evidence.

The repair serializes live-Run selection with registry publication, retains Thread-owned job join identity across replacement slots, removes slots only when inactive/not joining/job-free, and rechecks exact Run ownership at no-driver Stop's Thread-boundary admission. Exact same-Run active Drivers own their Stop; retained inactive jobs join only after releasing the boundary; different replacement Runs are not cancelled by the old Run. Natural completed Runs retain background work. No new worker, table, public protocol, or production cancellation policy was added. The original integrated contract remains; the invalid direct/manual-FINISH diagnostic fixture is retired from source.

**Clean-source evidence.** On uninstrumented bytes, pinned `fmt --check` and `cargo check --locked --tests` passed in execution `6affffc3-677f-416e-bfb6-2bb276511190` (exit 0, cleanup confirmed). The exact original registered integration selector `runtime_features::proactive_closed_spill_then_cancelled_summary_preserves_adoption` passed in execution `4e022876-0da4-49d0-8a76-4b992d3ddabf` (exit 0, cleanup confirmed; 1 passed, 0 failed, 1432 filtered; 1.59s; max owned RSS 2499.36 MiB/footprint 2706.76 MiB under 8192 MiB). The exact output log SHA-256 is `2e424b13964a2df757a39849d793e168800b6bd7bd4e88d21bc583a5dc8f46b9`. It records report Turn `93b6d31a-b73d-4a21-acd7-05aba8cc1a72`, attempt `3c41e219-0047-4d44-9ea1-b189681d2da2`, GC token `f9181070-0678-4a03-9120-a49868ce2a12`, terminal cancelled/nonprovisional row with matching token, and trigger Run `3e7b2e29-60f3-468e-ad27-b9cdf9763023` stopped. This clean-selector evidence is distinct from the earlier instrumented trace receipt.

Full normal/test suite, DB-observation selector, strict all-target Clippy, complete-unit source review and platform CI are not yet qualified on the final committed SHA. Earlier REDs, the `06c`/`7f4` interruptions, historical misses and unrelated U2 STOP remain separate; no push, release or incident-wide acceptance is recorded.


## CORE301 current-main GC port candidate (not main state)

The isolated worktree `task/core301-single-request-port-63724` is based on
`c0c1d82767f061c60c2f4d46673a3cfa30560145`. C8 spill-custody source is
`a5f9b0afd6c02ef0e5314a65720c110d2df29430`; the C3 paired pre-FINISH rejection /
postcommit storage acceptance cell is `08f2602019ee313203ebba86c27319dd49af0c71`,
with formatter follow-up `86e3631ba290dba1a0b29d1708be984f0a597b6c`. The initial C3
bounded review in `.local/leader/core301-2cc731-fault-pair-bounded-review.md` (SHA-256
`db20f044921f7d5a58be9cdf8581c094eddadefa82cc7094fc322919b2bfb4a4`) was later
corrected by `.local/leader/core301-c3-provenance-correction.md` (SHA-256
`bedbfd7aee62165ce29ce792cd8dd2d4e46e62ffbe4b700dd10692863f8a41d6`), which found
failure-path loss of the captured trigger's run/boundary provenance. The corrective
bounded review is now closed on exact source commit `143953a95001484881703ea291c2bdd572c5e0e5`
and complete SHA `7749ff01173da4de0145a231ecd7fd87a373c9fb`; closure artifact
`.local/leader/core301-7749-captured-trigger-provenance-closure.md` has SHA-256
`8b2bdd5cabea054d3853d1e2e9ab5cad444ab4c5e63ca5869bac20e07844a0e7`, with no new
scoped P1/P2. Its finite scope limits remain explicit in that artifact.

C3 runs the true SQL-triggered `Fault::RejectFact` inside adoption (pre-FINISH
rollback) and matched `Fault::Storage` at its postcommit checkpoint for the same
`ActiveSummary` scenario. Both go through the shared path/epoch/source/restart oracle;
the test compares the exact five-field immutable trigger identity, not unrelated
per-attempt `run_id` / boundary metadata. It requires failed/no active-summary stage
fact versus adopted/committed stage fact. The duplicate ActiveSummary cases were
removed only from the two separate fault loops; other scenarios and unique cancellation,
storage, remeasurement, persistent-write, retired-write, `RejectFinal`, routing and
restart controls remain.

**Qualification receipts.** C8 full `sh scripts/check.sh` passed on
`618a2af8dcfbd846d453bf105839f458421e1328` (execution
`03601035-cd39-40d9-9529-835a4e8a2ffe`, exit 0, cleanup confirmed); it predates C3
and does not qualify the C3 candidate. On `dbae793745428dad57eb37d7ed3942c97427dd57`,
layout and Python checks (228 tests), formatting and strict all-target Clippy passed;
the full all-target Rust test executable exited 101 after 2,647 passed, 1 failed and
25 ignored. The sole failure was the new C3 cell's whole-trigger comparison. Source
review then established the reason was not harmless per-attempt variation: W0 captures
`run_id` and optional `a_boundary`, but the pre-FINISH terminal path reconstructed the
trigger from five numeric locals and `attempt::finish_tx` replaced the provisional
record, dropping those captured provenance fields. The independent correction is
`.local/leader/core301-c3-provenance-correction.md` (SHA-256
`bedbfd7aee62165ce29ce792cd8dd2d4e46e62ffbe4b700dd10692863f8a41d6`). The original
red receipt remains `core301-standard-check-dbae7937-63724.log` / `-result.json`;
execution `93b82444-1ad6-457b-ab23-c3ecc0173924`, exit 101, cleanup confirmed.

The follow-up complete `sh scripts/check.sh` on `abf339fe90b28b8a75d534b51e9c2c7d8dd5b2e5`
passed (execution `d4c44659-b586-4ba7-8310-e25092cbbf54`, exit 0, cleanup confirmed):
layout, Python 228, fmt, strict all-target Clippy, library 2,648/0/25 ignored,
integration 1,415/0/19 ignored, other targets 14/0/1 ignored and 9/0/2 ignored,
and exact `test-db-observation` selector 1/1. However, abf used only cross-run numeric
trigger projection and did not assert or preserve each attempt's own run/boundary
provenance; it is NOT qualification for the now-confirmed P2. Its log/result/resources
are `core301-standard-check-abf339fe-63724.*`.

The repair makes `begin_tx` return its exact captured trigger (including `run_id` and
observed `a_boundary`) and uses that same value for terminal W4 persistence. No fallback
JSON merge or current-state boundary reread is used. The paired oracle keeps the five
shared numeric fields for cross-run equality, checks each record's `run_id` against its
own model-attempt turn and its observed boundary shape, and asserts distinct run IDs;
an attempt-level unit checks exact captured-trigger survival through terminal finish.
The independent review notes that boundary type/shape at integration is not itself an
independent original-token comparison; exact-token equality is checked at the writer
unit and supported by one-value source dataflow. The current complete SHA
`7749ff01173da4de0145a231ecd7fd87a373c9fb` passed guarded `sh scripts/check.sh`:
execution `a643b931-bc15-42b2-ac31-9bbbc051e7df`, exit 0, cleanup confirmed after
1,008.298s. It ran layout, Python 228, fmt, strict all-target Clippy, library
2,649 passed / 0 failed / 25 ignored, integration 1,415 / 0 / 19 ignored, additional
targets 14 / 0 / 1 ignored and 9 / 0 / 2 ignored, and the exact
`test-db-observation` selector 1/1. Owned peak RSS 2,375.25 MiB / footprint
4,540.30 MiB under the 8,192 MiB limit; no stop by swap. See
`core301-standard-check-7749ff01-63724.log`, `-result.json`, and `-resources.tsv`.
Three-OS CI and main integration remain pending. Earlier C7.1, C8, dbae red, and
abf green/nonqual receipts remain scoped to their exact SHAs; all original reds remain
visible.

C6-3 selected-source facts authority uses the captured `GcSourceFacts` and checks
group-completeness agreement; C6-2 sequencing retains active spill custody when later
summary work fails and permits active spill only after closed-summary `NoTarget`.
HTTP source and migrations remain unchanged from c0. #306 saved-attempt provenance is
design-only in `.local/private-reports/studio-current-20261113/
core306-saved-attempt-provenance-design-20261115.md`; no #306 implementation is in
this worktree.

The former 21:45 native/review and 23:00 main goals and revised 22:00 freeze checkpoint
were missed. The revised 23:15 one-OS standard/review checkpoint is met at 22:53 JST on
`7749ff`; the 00:30 same-SHA three-OS CI/main target remains pending and at risk. No
push, CI dispatch or landing is recorded yet in this status snapshot. Time does not
waive the remaining gates or authorize unrelated installed-binary, DB-migration or
owner-restart actions. Do not infer final readiness from prior candidate receipts.

## Core #306 saved-attempt provenance producer (in progress; separate from #301)

The sole #306 worktree is `shellboy-worktrees/core306-saved-attempt-provenance-63724`,
branch `issue-306-saved-attempt-provenance-63724`, based on landed main
`031c034edc970f37c02f031c81989b931fbf506d`. Contract commit
`06bf1ae9ef07ab2eddd599c25dfb004975a2798e`; producer/DTO/test/schema commit
`576c76f18031d71c2f89af41ed62cf18b8a74af4`; status/acceptance commit
`d4ddcdcf9408d270535942c22cf716069d0e62a0`. Producer is optional and history-node
only; no schema/index/writer/migration/cache/UI-local state change, and canonical
`(node_id,item_identity)` remains unchanged. Consumer contract was sent to existing
Client owner f797 (message `9b504772-1834-4d63-8690-fdb6e0e290f8`); no client source
was edited.

**Review.** Bounded source review accepted exact d4dd/source 576c with no scoped
P1/P2. Artifact `.local/leader/core306-d4dd-saved-attempt-source-review.md`, SHA-256
`148cc0b20a0877789950d622839ba92381ae99ea91d47bb7f19bfde111063a4c`. It explicitly
limits the query guarantee: index range for one selected node and <=36-byte Rust
scalar result, but matching SQLite row count and temporary DISTINCT storage are not
fixed. This is not a universal CPU/OOM/performance bound or client end-to-end
consumer/retirement proof.

**Qualification.** Five exact producer/DTO/schema controls and guarded
`cargo check --locked --tests` passed; receipts are in the private ledger. However,
first full guarded `sh scripts/check.sh` on d4dd was RED (execution
`8196dc7d-4992-410a-8068-f1c3d3268d7f`, exit 101, cleanup confirmed): library
2,652 passed/25 ignored; integration 1,415 passed/1 failed/19 ignored. Sole failure
was existing `history_metadata_links_real_executions_and_preserves_fork_origin`
fixture's three matching `'attempt'` literals, not valid UUIDs. Strict production
validation correctly returns InvalidState. A narrow test-only repair changes those
three references to fixed canonical UUID `00000000-0000-4000-8000-000000000001`; no
source behavior or assertion is weakened. The feature selector was skipped after
the integration failure. The new fixture-fix SHA is not yet committed or
qualified; a fresh full `sh scripts/check.sh` must run first on its final clean tip.
Three-OS CI and main landing remain pending. No installed Core/DB, restart,
deployment/release operation is in scope or performed.

Hybrid knowledge searches were degraded because semantic indexes are incomplete;
project/global keyword fallback had no matching records. No re-index/embedding call
was made. Read-only design source:
`.local/private-reports/studio-current-20261113/core306-saved-attempt-provenance-design-20261115.md`
(SHA-256 `e4e941a4d459c492706c588e27a9a426d9d57ed84d528b7f76aa5d2509649c5e`).

## v0.11.0 preparation


Release preparation updates the package version and synthetic upgrade checker from public schema 32 to 35. Publication, tagging, exact-candidate upgrade and installation remain separate reviewer-controlled gates. See [draft notes](release-v0.11.0-draft.md).

## Model-grouped usage (#272; W8 approved, latest-main revalidation)

## Main

The current main implements the adopted reply-expected lifecycle (#194), protocol 4 with strict requests, tolerant result records, capability metadata and a generated schema (#244/#275), change-hint waits with separately opt-in answer text and reasoning activity (#243/#275), model-grouped and grouped compaction usage (#272), and branch-relative usage with branch provenance (#273). Thread archive/re-parent/tags and the bounded maintenance/recovery work described by the effective spec are also landed. The exact-tip validation for #275 (standard and all-OS CI) remains pending in the current main status record; other environment-specific limits are in [acceptance](../validation/acceptance.md). The design index links adopted contracts; individual designs may include historical proposal material, which is identified in context rather than representing current behavior.

## Branch work

Open pull request #223 (`issue-217/compaction-usage`, head `3c7491264d993441e5f3d35628079fa7f05a4853`) proposes grouped compaction usage totals. Grouped compaction usage is already present on main from `16784db966`; the PR is not treated as product state beyond its reviewed delta. Other local or remote branches are not treated as product state unless an open PR or an explicit current handoff identifies them.

## Not verified by repository CI

CI is not evidence of real-provider behavior, physical-terminal behavior, production-database performance, or release readiness unless a validation record names that environment and exact SHA. Current acceptance limitations and evidence are tracked in [acceptance](../validation/acceptance.md); do not infer these checks from an adopted design or a passing build.

The prior branch-by-branch ledger, including entries added to main after the original snapshot, is retained in [status history](status-history.md); its handoffs and pending-check notes are not current status.

#276 is in progress: the inventory and seven scoped simplification decisions are posted, independent Run admission/
stop/wait/UI paths and schema 38 are implemented incrementally, and focused validation is ongoing. General explicit
Run/Turn observations remain; delegation is expected-reply delivery rather than a supervised live parent Run.
Handoff requires both normal and all-OS CI on the final rebased tip; landing is after v0.11.0.
## #262 bounded human reply duties (verification in progress)

Admission is 16 per recipient; legacy summaries report 17+ with exact=false.
Deletion resolves at most 16 synchronously and continues durably in existing
history-GC batches of 128. Schema38 adds only the human-pending partial index.
The historical status ledger is not reintroduced. Current focused repairs cover
RAG/conversation schema separation, migration fixtures and eventual GC completion.
Exact-tip independent review and normal/all-OS CI remain required; failed older
runs are not success evidence. See acceptance.md for validation scope.

## #284 request-history diagnostics

Implementation uses an isolated public-main base and synthetic fixtures only.
Existing invalid_state reasons distinguish selected active missing outputs,
interrupted missing outputs and invalid/unresolved history. Strict model replay
and read-only snapshot/prefix boundaries are retained. Fresh check and focused
matrix/strict-replay/error-boundary tests pass, as do final format/check/strict
Clippy. Independent review approves product commit 13c7b0923c with five focused
tests independently passing. Full CI and integration with later main fixes
remain pending; no private incident cause is claimed.
## v0.11.1 preparation checkpoint (2026-11-09)

The version-only task starts from `ff18f32640f0b41f042f034f4b1a3936a9abe92d`.
Only #286 outbound assistant replay normalization is in scope; package/lock move
to 0.11.1 without a protocol/schema change. See the
[release preparation and upgrade plan](release-v0.11.1-draft.md).
Exact version-commit native CI, candidate artifacts and public-v0.11.0 upgrade
remain unverified here. This entry is not publication, installed-binary swap or
real-provider/affected-Thread recovery evidence. Existing checkpoints remain historical.

## #278 typed operation results (in progress)

Rebuilding isolated `issue-278/typed-results-rebased` from public protocol-v5 `ff18f32640f0b41f042f034f4b1a3936a9abe92d`. Old dirty WT remains untouched; its patch is backed up privately with verified SHA-256 `43d01e6738e506a0e663eeaa27b4649d9f4de177a63556c3c2586e88d4d5951a`. Types only the four current operations status/shell.list/usage.get/config.get; excludes `src/model/http.rs`, #283 future stdin fields, and stale #279 body-separation assertions. Config/provider/group-key-dependent leaves remain open. `status` models its two existing JSON modes via untagged union. Protocol v5 remains unchanged. Generated schema and initial focused tests passed. A follow-up raw `StatusReply` JSON fallback after `ad0ad5a7` preserves unusual non-object legacy reply values and explicit null-vs-omitted behavior; Exact nested-Option follow-up check/fmt, typed status-union, work_status, schema golden, and full protocol suite pass. S6 old e73 archive count (36 protocol +1 status DB) belongs only to e73, not this null-preserving delta. Current tip is a separate follow-up commit after validation; S6 review and delegated current-main rebase/push/CI remain.

### #296 Saved Item Projection Candidate

The author candidate adds opt-in ordered saved items to history.window under the
adopted Claude1528 contract. Default legacy reads are unchanged. Source/byte guard,
projection, actual producer/schema oracle, privacy and response-budget rewindow
checks are separate focused gates; see the current effective-spec candidate section.
Earlier v2 new-executor/cursor/deadline proposals were rejected and are historical
only. Local red compile failures are not runtime-negative successes. Candidate
source/tests do not establish release adoption, all-OS CI or actual-owner acceptance.
Core0.11.2 publication follows independent exact review and hosted CI; owner updates
are exclusively outside Claude after publication, never author shell operations.

### Per-Thread output limit (branch `feat/thread-max-tokens`, local only)

`thread set --max-tokens N` stores a per-Thread output limit (schema 44, nullable
`thread.max_tokens`, positive integer). It replaces the connection `max_tokens` for
conversation requests in all three APIs, is inherited by child Threads and forks,
and is reported as `max_tokens` / `effective_max_tokens`. Summary requests keep the
connection value. Focused unit/integration tests and the pinned schema-43 upgrade
ran locally on macOS; the full `scripts/check.sh`, all-OS CI and a real provider
were not run. Not pushed.

### v0.13.0 Candidate (per-Thread output limit)

Adds `thread set --max-tokens` (schema 44). See [release notes](release-v0.13.0-draft.md).
Independent review found no correctness bug; its documentation and early-clash
follow-ups are included. Tag and publication follow exact-SHA all-OS CI.

### v0.13.1 Candidate (release-only preparation)

The published `v0.13.0` tag (`c212ecb8e3f56e2f7e8cee0ee49f9e7bd942c3bd`) is an
ancestor of current remote main `3cbc9a1f295dc246d2dab9d3e0a603a32caa1de0`. This
candidate changes only the Cargo package/lock version and release documentation;
protocol remains 5 and schema is 49. See [release notes](release-v0.13.1-draft.md).
No build, test, hosted CI or candidate workflow was run for this preparation.

The intended tag is `v0.13.1`, on the final exact main SHA. Qualification requires
independent review and same-SHA three-OS CI, followed by `.github/workflows/release.yml`
with `release_tag=v0.13.1` and `candidate_ref=<exact main SHA>` for native
build/package, smoke, installer checks and candidate provenance. This candidate
route does not tag or publish. Tag/publication require separate explicit approval.

### v0.12.0 Candidate (#303 single-request compaction)

#303 landed on main at cf9b662d0c (exact-SHA all-OS CI success, two independent
reviews). See [release notes](release-v0.12.0-draft.md). The version bump, candidate
build verification, tag and publication follow; installation on a real data
directory is a separate approved step (schema 42 to 43, backup first).

### v0.11.2 Qualification Candidate

See [candidate notes](release-v0.11.2-draft.md). The combined #296 producer and
isolated two-file guard tree has focused six-producer/two-guard test success and a
check pass. Actual generated schema/fixture export, final artifact freshness,
independent exact review, hosted same-SHA CI and release/owner acceptance remain
separate gates. This entry does not replace historical failures or earlier records.

### #296 Actual Producer And Schema Qualification

The existing public Store.execute read-lane request reproduced nested-BEGIN on
87d266 and passed on corrected bdc852. One pinned single-slot run passed seven
focused tests and standard Draft 2020-12 validation of six actual synthetic results,
including legacy omission, response-budget suffix and rewindow/public route; six
invalid mutations were rejected. The public protocol schema is copied byte-exactly
from that same producer export. Previous compile failures, bare-connection-only
success, rejected schema export and source-routing corrections remain recorded;
they are not silently reclassified as passes. Final exact review, hosted all-OS CI,
publication and actual installed-owner acceptance are still separate gates.


## #299 Responses Readable Reasoning Initial Increment

Owner branch issue-299/readable-reasoning; baseline 45e91c6c. Formal spec ff9bbe
preceded payload implementation. Exposes only exact qualified Responses reasoning
summary/content leaves; all provider opaque remains marker-only. No schema migration,
installed binary change, private DB, live provider or paid request. Focused source
and response-budget/privacy controls are in history/items and history_window_items.
Independent plan condition S6 a824 accepted; implementation review / exact-SHA
all-OS CI are still required. See acceptance.md for actual failed and passed runs.

## Core #298 Bounded Structural Tools

Owner issue-298/structural-tools, baseline05e358. Approved typed saved call name /
call IDs only, closed descriptor/detail availability, shared response byte ledger,
canonical identity/execution authority unchanged. Synthetic producers and protocol
schema golden pass; first spill omission and zero-filter mistakes are retained in
acceptance history. S6 source gate accepted; exact final CI/main remains pending.
No #274 reader rewrite, #297 sender edit, schema40 or installed change.

## Outbound replay metadata boundary (2026-11-13)

The narrow source repair from v0.13.0 main preserves saved summary metadata while
excluding `reasoning_epoch` from outbound canonical input items at the shared
replay-copy boundary. Original REDs reproduced the invalid field; fifteen focused
synthetic tests passed after repair (see the validation record). This is not an
installed-owner change or successful provider recovery; independent review,
full-suite and exact-SHA three-OS CI remain separate gates.

### #301 S1 Terminal Recording (Source Qualification)

A recording-only unit replaces the current generic discard observation with a
single bounded rejected/failed outcome. It retains all fifteen reachable guards,
original two-slot deterministic policy and existing scheduling/retry/adoption.
The adopted wire/privacy/paired-test contract is
[Terminal Compaction Recording](issue-301-s1-recording-contract.md).
Public RED evidence exists before implementation; qualification, independent
exact-source review and this unit's own normal/three-OS CI are separate gates.
No SSE parser/halving/suppression/adoption relaxation/progress UI or installed
Core change belongs to this unit.

### #301 S2a Refusal Halving (Unqualified Candidate)

S1b is landed at `9baa554e2fc0f8a7dfdaf51e7de705835adce638`. The fresh S2a
worktree is based on that exact tip. S2a currently adds complete actual HTTP
400/413/422 and trusted 2xx SSE refusal classification, a bounded weighted
whole-group retry to singleton, auth/quota veto before typed-context handling,
and the new schema-bounded `rejected_at_minimum` outcome. Minimum failures write
the original E through the existing deterministic slot; prior failure categories
and suppression semantics remain unchanged. Existing context halving and weighted
selection remain unchanged;
provider-keyed memory/CAS (S2b) is not implemented.

Synthetic public REDs were observed at the landed-S1b base. Focused S2a public,
status-provenance and veto controls now pass, together with schema/decoder
parity, weighted zero/skew bound, context regression and `cargo check --tests`.
The first exact-SHA review requested changes. Follow-up source now gates numeric
HTTP refusal halving on complete bounded body + provider classification, preserves
terminal trusted SSE evidence, adds interrupted/truncated body negatives, maps an
actual Retry-After 429 quota veto to provider_error with HTTP status, and regenerates
the checked-in protocol schema. Focused controls and artifact parity pass. The full
standard attempt initially caught stale T10 expectations for the newly contracted
SSE halving; after updating those, a repeat reached a slow unrelated test and was
stopped without a standard exit. Exact-source narrow rereview and a successful
standard check remain pending; no hosted CI/landing is authorized yet. S2b remains
separate and unimplemented. No provider, owner or private database operation.

S1a schema-review follow-up is an UNQUALIFIED source-preparation candidate while
local heavy builds are held by the 8192 MiB swap guard. The real schema mismatch
RED is reproduced; shared schema/decoder constraints are authored but await hosted
generation/parity evidence and a later committed artifact. Source preparation is
not standard/all-OS qualification or permission to land the current candidate.

The schema-preparation run on `3ff3dc5d` now supplies verified generated bytes and
one passing real schema/decoder parity test; those exact bytes are adopted in the
follow-up source. This does not qualify the artifact-adoption or integrated tree:
independent delta review and exact-final-source standard/three-OS CI remain open.
## #304 Active Shell Readback Candidate

Candidate source isolates starting/running/stopping candidates with the existing
active partial index before the saved-history scan limit. The public regression
on c212ecb8 plus test-only86e20bb891 reproduced an empty first page after2,205
newer terminal rows. Unfiltered/terminal listing, cursor watermark, saved owner
scope and privacy projection remain unchanged. Scoped/global active query-plan,
terminal-growth and current-state pagination controls accompany the fix.
This is a source candidate, not independently reviewed/CI-qualified main or an
installed owner update. Exact execution evidence is reported separately.


## S6a settings branch (in progress; not main state)

`task/compaction-s6a-settings-6372` is based on `9baa554e2fc0f8a7dfdaf51e7de705835adce638`.
The current branch adds settings/persistence for the S6a contract; it does not
implement or qualify automatic runtime-off routing. That remains gated on S2b
integration and separate review. Baseline public REDs were observed for real CLI
parsing, `Request::from_value`, and synthetic-database `thread.get`; see the
S6a entries in [acceptance](../validation/acceptance.md). Current guarded
`cargo check --tests` did not run: the source-cargo helper selected
`clean-package`, but `cargo clean` refused because shared `target-shared` lacks a
valid `CACHEDIR.TAG`. No target metadata was repaired or bypassed; source build
qualification is pending the approved cache-boundary correction.
### S2a e527 Standard Failure Follow-Up

The review-approved e527 correction passed the isolated indexed-cost test and its occurrence later passed in full standard. Full `scripts/check.sh` on exact e527 nevertheless exited101: 1394 passed, 2 failed, 19 ignored. Both failures were traced to HTTP400 fixtures that changed category under S2's numeric refusal rule: the per-report rejection test now uses an actual HTTP401 veto, and the transient retry test now uses HTTP500. The 400 deterministic trial control remains in the S2a matrix. Focused fully qualified tests have each passed one selected case. This is test-oracle/fixture correction only; no S2 production behavior changed. A new SHA, narrow delta rereview, full standard pass and then hosted CI remain required.

### Raw Thread Override Inheritance Repair

The shared typed raw-override snapshot now feeds both child creation and
fork/rewind branches. It carries target/output overrides along with threshold,
max-token and spill values without resolving NULL defaults. Registered history
and public Store regressions cover inheritance, clearing, parent independence
and transactional rollback. Guarded native validation of the committed source
passed production library check, integration test build and six selected tests
(6 passed, 0 failed, 0 ignored). Exact final documentation-commit validation is
recorded separately in the handoff; no CI, independent approval, landing or
runtime deployment is claimed. The separate long-model identity/conversion work
remains design/RED-fixture preparation outside this unit.

### Canonical Scope Identity Preparation

The successor identity branch carries typed framed identities, current-only v2
facts and forward migration 46 with a startup-only v1 converter. Valid causal
fields are preserved; invalid raw rows stay unchanged. Registered synthetic
conversion/ledger rollback and public long-model admission/completion regressions
are authored. Initial compile caught and corrected a SQLite usize parameter;
initial test build caught an incorrect fixture DTO method. Original failures are
preserved. Focused final-SHA validation and independent implementation review are
pending; no full, CI, installed migration or deployment qualification is claimed.

## Core v2.1 U1 Final-Path Closeout (source preparation; unqualified)

A follow-up source worktree, `task/core-v21-unit-a-closeout-63724`, is prepared from
native-green-but-not-yet-CI-qualified `0ce8bfcd91c0755ee516ef98b09aa886284992ce`.
The frozen/pushed U1 worktree is not edited. The follow-up routes multi-range spill
replacements through `FinalAdoption` against current R, gives restore a current-marker
splice with unchanged source facts and current prefix/suffix preservation, and narrows
manual failure-memory writes to cancellation/owner lifetime plus slot CAS. The former
full-snapshot validator is named for strict explicit edits (trim), not summary adoption;
three never-emitted nonappend/prefix/tail reason variants are removed. The operative v2.1 source contract is in `docs/design/compaction.md`; superseded
design narratives remain recoverable through Git history.

`cargo fmt --all` and `cargo fmt --all -- --check` passed via the pinned worktree toolchain
and shared rust-slot; `git diff --check` passed. A first formatter attempt from the wrong
working directory used the sandbox stable toolchain and failed because its rustfmt
component is absent; it changed nothing. No component was installed. The first guarded `cargo check --tests` attempt on `0de70de1` exited 1 before Cargo because
the nested shell redundantly changed to a relative worktree path; it consumed no build
resources and is not source evidence. The next guarded run on `0de70de1` reached Rust and
exited 101 at E0451 because `FinalAdoption` request fields were private to `summary`; the
exact compiler log/resource receipt is saved at
`.local/private-reports/studio-current-20261113/core-v21-u1-closeout-check-0de70de1-r2.log`
and its adjacent `-result.json` / `-resources.tsv`. The first follow-up compile failure was fixed by making the request fields `pub(super)`.
A guarded check on `a322ee8d` then reached Rust and exited 101 because the exhaustive
`all_canonical_guard_causes` test still referenced the three removed rejection variants;
that stale test-only list is now updated. Exact report:
`.local/private-reports/studio-current-20261113/core-v21-u1-closeout-check-a322ee8d.log`
with adjacent result/resources files. The next source hunk also unifies active spill's
multi-interval R replacements under one current-path reasoning projection, increments
the live projected epoch once for DROP_ALL, and stamps every spill payload with the same
final epoch; the separate caller-side snapshot epoch write is removed. Restore validates
retained-anchor positions in original order before descending-index removal and rejects
reordering with typed `SourceChanged`. The operative docs now state the actual awaited
U1 driver and isolate nonblocking launch/reuse as planned U2. These fixes are authored,
formatted and committed at the current follow-up head; no corrected-SHA compile/focused
suite/fullnormal has completed yet. The separate `0ce8` three-OS workflow is green and
does not transfer to this candidate.


### U1 Closeout Reviewer Corrections and Focused Evidence

Independent review of immutable `0de70de1ff74c40e0b4da34a4bf7b16bdcf28e0f` returned
REVISE with three P2s. Source report `.local/leader/core-v21-u1-closeout-0de-independent-review-20261116.md` has SHA-256
`b18251718d2528e006fc5c2091ca33b0b3011c49acc84601fc4c39fa939d495a`. The three
findings are: active spill's captured `snapshot.epoch + 1` after shared current projection;
restore removal order failing to validate retained positions before reverse deletion; and
operative docs claiming U2 nonblocking/reuse behavior while U1 driver still awaits
`maybe_compact_with_run_stop`. The exact `0de` native failure remains the earlier E0451
followed by stale deleted-enum test references, not a green candidate.

Current follow-up source adds a single batch final-adoption authority for multi-interval
spill. It computes one live current-path projection, selects the full path once, then
performs active DROP_ALL from that projection: all spill payloads share the projected
pre-drop epoch, then the kernel advances the Thread once and clears keep so old signed
reasoning remains non-replayable. Restore now checks retained-anchor order in
`replacement_ids` before any removal and only then removes verified positions descending;
a reorder is a typed `SourceChanged` rejection before path mutation. Current docs describe
the actually awaited U1 driver and explicitly mark nonblocking launch/reuse as planned U2.

Guarded `cargo check --tests` on commit `c622888c050e8264ba61d90fd44f982d7b7f4417`
passed (exit0; log/resource receipt `.local/private-reports/studio-current-20261113/core-v21-u1-closeout-check-c622888c.*`). The next guarded focused group on that SHA ran the
`final_r_adoption_tests` filter: 11 passed, 1 failed in fixture setup with SQLite
`conversation edge cycle` while trying to create the reordered path through `history::select_path`;
the other three filters in the `&&` group were not reached. This is a test-fixture setup
RED, not evidence against the source rejection path. Its log/resource receipt is
`.local/private-reports/studio-current-20261113/core-v21-u1-closeout-focused-c622888c.*`;
cleanup was confirmed and the remaining slot is free. The fixture is being changed to seed
a valid path then directly install the adversarial `thread_path` order, avoiding edge creation.
No corrected-SHA focused result or full standard result is yet claimed.

The corrected focused group on `ac06f3d4` passed the `final_r_adoption_tests` module
12/12, including reordered retained-anchor rejection and the two-interval current-epoch
projection. The next `same_captured_e...` filter passed 1/1. The following existing
`staged_active_spill_drops_all_prior_reasoning_atomically` regression failed because the
first batch implementation stamped spill output with the final incremented epoch, making
its signed reasoning replayable. That contradicts the accepted DROP_ALL effect. The shared
kernel now stamps all batch payloads with the single projected pre-drop epoch, verifies
that `select_path` recomputes the same keep/epoch, then increments the Thread epoch once,
clears keep and leaves payloads stale for replay. This is in the unvalidated working
correction; rerun of the complete focused group is pending. Original `ac06` focused RED
log/resource receipt remains saved at `core-v21-u1-closeout-focused-ac06f3d4.*`.

The first rerun on `5b6455bf` reached the focused tests and passed the entire
`final_r_adoption_tests` module (12/12) plus `same_captured_e_reopens_for_new_real_run_and_turn_scope`
(1/1). The existing active-spill replay control then failed: stamping replacements with
the *new* Thread epoch re-enabled their signed reasoning. The kernel was corrected so all
active-spill replacements retain the single current projected pre-drop epoch; the kernel
then increments the Thread once and clears keep, intentionally making those payloads stale
for replay. This preserves the existing DROP_ALL effect while removing the captured-epoch
caller write. The new multi-spill test asserts all replacements share that projected epoch
and the Thread is exactly one newer. A follow-up compile caught a missing local test
accumulator; fixed in the next working-tree edit. These are distinct compile/test REDs and
remain preserved. The corrected candidate must rerun compile and all four focused groups.

### Corrected Source/Focused Candidate (pending full standard)

After preserving the earlier 0de and a322 RED receipts, current U1 closeout source SHA
`0f4e9f5c24a4feb1f9da3047a58efc53fb5e919b` (parent `5b6455bff018d3c391ba0fa8fb3d7c073525b58c`)
now passes guarded `cargo check --tests` at `c622888c` and the complete guarded focused
group on exact code SHA `0f4e9f5c`: `final_r_adoption_tests` 12/12, manual failure-memory
positive 1/1, staged active-spill DROP_ALL replay 1/1, and canonical public rejection
projection 1/1 (15 selected; 0 failed). Test build emitted the nonfatal linker warning
that `__eh_frame` exceeded compact unwind offset encoding. Guarded focused peak RSS
2385.44 MiB / footprint 4148.91 MiB under 8192 MiB; shell cleanup confirmed; both Rust
slots free.

The shared batch kernel now keeps each active-spill replacement payload at the one
current *pre-drop* projection epoch, validates the keep-set projection through
`select_path`, then advances the Thread exactly once and clears keep in the same
transaction. This intentional one-step payload/Thread epoch difference makes signed
reasoning in spill outputs stale and non-replayable; no captured snapshot epoch is written
by a caller. The two-interval regression verifies all spill payloads share that projection
and current epoch advances once. The retained-anchor regression now installs a valid base
path and directly fixtures the adversarial current `thread_path` permutation (to avoid
tripping conversation-edge cycle guards); it confirms typed rejection without path writes.

`docs/design/compaction.md` now separates U1's actual awaited driver from planned U2; no
nonblocking or natural-Run reuse behavior is claimed as current. Full standard on the
current exact final source SHA, independent closure review, and same-SHA three-OS CI are
still pending. Earlier failed attempts and their logs remain preserved; no result is
transferred from 0ce or any intermediate closeout SHA.

## Core #326 IPC final frames

A connection task owns one correlated final reply, distinguishes clean peer EOF from read errors or extra input, and holds the connection after writing until peer EOF or explicit shutdown. Listener failure does not itself cancel accepted connections. Windows client exact-pair qualification is separate from Core checks.

## Core #327 attachment list pages

`attachment.list` now uses a bounded keyset query in `(selected_order,id)` order, returns `Page<AttachmentDetails>`, and performs filesystem path observations only on the page items. The cursor is bound to Thread, selection revision, and a captured ordering watermark; CLI supports `--limit` and `--cursor`. Focused paging/CLI/index-plan tests (3/3), the path-observation count unit test (1/1), and protocol schema snapshot test (1/1) pass locally; hosted CI remains pending.

## Historical status text restored during the #481 landing

The archived checkpoint above already preserves 898 of the 901 lines that
`2a0124dd` restored to `status.md`. These are the three variant lines, retained
verbatim as evidence of that landing, not as current guidance:

```text
collected, superseded schedule/service executions; #481 moves the marker
onto its execution row, removing the startup sweep; the latest execution of each
## Current main contract checkpoint
```
