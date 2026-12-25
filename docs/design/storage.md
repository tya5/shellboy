# SQLite migration と専用worker

## Thread automatic-spill override (schema45, S6a)

Migration45 adds only `thread.spill_override`, nullable INTEGER with
`CHECK(spill_override IS NULL OR (typeof(spill_override)='integer' AND
spill_override IN (0,1)))`. Existing rows remain NULL (inherit); 0 is explicit
off and 1 explicit on. The current schema executes this migration in order and
must converge with upgrade44->45. Readers strictly decode only NULL/0/1. Child
creation, fork and rewind copy the source raw value in their existing transaction;
no parent traversal or extra table is added. The migration is source/synthetic
fixture only here, never an installed database operation.

Schema21 adds derived event-retention indexes; it does not rewrite event or
delivery data. See [GC](gc.md#dead-delivery-and-shell-event-retention-170).

## Startup observations (#191)

The startup screen and diagnostics must use the same fixed stage definitions.
The user-approved display reports total elapsed time and, only during an
existing-database migration, the current step out of the known number of
steps. Steps are not equal-cost and are not startup-wide progress. New and
already-current databases have no migration step count. When stage markers do
not fit, show the numeric count without markers. The startup trace uses fixed
stage classifications and numeric durations, never IDs, data or SQL. It is
bounded per startup, nonblocking, and best-effort through the existing rotating
diagnostics writer; a dropped record is not a zero-duration stage. Do not
perform additional full-table scans merely to derive a progress denominator.

## DB job timing (#164)

The DB worker observes each accepted job from queue admission through execution.
If either queue wait (excluding asynchronous admission wait) or execution takes
at least one second, it may enqueue a `db_job_slow` diagnostic containing only
the compiler-provided closure call-site name (at most 160 characters), queue
milliseconds and execution milliseconds. No job arguments, results, SQL or
conversation text are recorded. Closure names are diagnostic identifiers and
may change with the compiler. The worker allows at most ten observations per
fixed 60-second window, and the existing diagnostic queue and rotating log
remain bounded and best-effort. Diagnostics attach after DB initialization;
startup migration and checkpoint work are not jobs. DB shutdown drains jobs
before diagnostics shutdown; diagnostics may still be dropped under pressure.

For Store.execute, the call-site name includes a fixed protocol-command label
chosen by an exhaustive match on the protocol command enum. New variants must
supply a label at compile time. Status has its own label. The label is independent of request
arguments, origin, IDs and SQL. Existing run and queue timings are whole-job
measurements, not acceptance, dispatch or commit phase timings. The labels do
not change DB queue admission, diagnostic sampling or privacy bounds.

## DB worker activity visibility (#190)

Adopted 2026-11-03. Each dequeued job publishes an in-memory snapshot containing
the fixed `kind`, foreground/background lane, wall-clock start and monotonic
start used for elapsed time. The snapshot also exposes the existing bounded
no-progress kinds and deferral counts. A Tokio watch channel gives the frontend
the latest snapshot without querying or waiting on the DB writer queue; no state
is persisted and no worker is added.

The existing frontend tick observes an active job while it runs. Once its run
time reaches the existing one-second slow-job threshold, it emits at most one
`db_job_active` event per job, sharing the existing slow-job limiter. The
completion `db_job_slow` event retains final queue/run times. Both events contain
only fixed call-site labels, lane and elapsed durations, never SQL, arguments,
results or conversation content. The existing `db_job_no_progress` event and
state remain authoritative for no-progress; the UI shows its first sorted kind
in preference to a timed active job.

The first existing status/footer row places `DB <operation> <elapsed>` at its
right edge only after run time exceeds one second; a no-progress entry instead
shows `DB! <operation> no progress` (localized in Japanese). With no qualifying
activity it shows nothing. The display updates through the existing UI clock,
adds no row or setting, and may truncate lower-priority footer facts while
visible. This is observability, not a wall-clock completion guarantee.

## History GC diagnostics (#225)

The existing GC service publishes one content-free in-memory watch snapshot for
the current or most recent history pass. It contains the stage, cumulative
scanned work, budget deferrals, restarts, retained-over-budget node count, the
separate retained receipt and TEMP mark cleanup counts, pass start and last
committed cursor advance. The frontend coalesces updates; the UI
never queries the writer to display them. When no higher-priority DB activity is shown, the footer identifies an active
GC and points to F1; the DB / GC section at the top of the F1 or `/help` guide displays
the full details in English or Japanese, updating its clock once a second.
The elapsed pass clock freezes on completion; age since the last cursor advance
continues. These are observational counters, not a completion guarantee. The
snapshot is one bounded current-pass value and is discarded at process exit.

## DB writer occupancy: requester contract and backend safety net (#171)

Status: adopted (revision 2, approved 2026-11-02) and implemented on
`issue-171/db-step-budget`. Revision 1 protected the writer only on the
backend: two lanes plus a step budget. Review rejected that approach. In the incidents behind #164, the root cause was always
the *requester*:

- The index kept enqueuing while it was paused.
- `next_delay` rescanned every queue with no progress.
- GC reissued a 1–3 minute index-source query about every 2 minutes, and the
  query found 0 rows.

This revision makes a requester contract the primary mechanism. The backend
does two things: it keeps the UX cost of that contract small, and it catches
contract violations. Current-job visibility (start time and kind readable from
another thread) is specified separately in [#190](#db-worker-activity-visibility-190);
it does not change the requester contract or step budget.

### Problem (measured)

One OS thread runs every SQLite write job in FIFO order. Live `db_job_slow`
observations (macOS, one owner, 2026-11-02):

- Run time: up to 209,841 ms for `gc.GcService.collect`, 19,177 ms for
  `control.db.Store.collect_receipts`, 3,678 ms for `gc.GcService.raw_stats`,
  and 2,076 ms for `index.queue.recover_inflight`.
- Queue time: foreground kinds that run in 0–72 ms (`adopt_response`,
  `collect_shell`, `frontend.select_thread`) waited up to 209,851 ms behind
  them.

### Guarantee

The guarantee covers only waiting that background work causes:

- **Foreground:** a foreground job waits for the foreground jobs admitted
  before it, plus at most one background unit.
- **Background:** a background unit completes whenever foreground demand has a
  gap.
- **Under unbroken foreground load:** CI enforces the per-unit bound for every
  background kind on a large synthetic database. Repeated deferral of a kind is
  made visible as no-progress state and as a diagnostic.

Steps are the bound. No wall-clock duration is promised, and measured times are
recorded only as facts. Foreground jobs are outside this guarantee and must be
bounded individually. At adoption, the writer-side foreground jobs needing work
were listed in the separate issue (`control.db.Store.execute`,
`frontend.activity.read`, startup `recover_inflight`, `require_capacity`, the
receipt collection inside `reserve_with_limit`, `gc.GcService.details`). #172
bounds the receipt collection as described below; the other work has separate
scope. Contract rule 4 below says where those jobs should run instead.

### Requester contract (primary)

1. **Declared bounded unit.** A background request is issued only through
   `BackgroundRequester::unit(limit, op)`. The `limit` (a nonzero row or batch
   count) is passed into the closure. The closure must apply it as `LIMIT` on an
   indexed path: a keyset seek on rowid or a covering index, never a sort or
   scan of a whole table. An unbounded background request cannot be written
   without visibly ignoring `limit`. The plain `DbWorker::call` stays
   foreground-only. CI enforces the bound: for each background kind, a test on a
   large synthetic database asserts that the kind's normal unit uses at most
   `BACKGROUND_STEP_BUDGET` VM steps. A sanity query in the same test proves that
   a full scan of that fixture exceeds the budget, so an unbounded unit fails
   CI.
2. **At most one outstanding request per requester.** Each requester owns one
   non-`Clone` `BackgroundRequester`, and `unit` takes `&mut self`. The next
   request cannot be issued until the previous reply is received. The background
   lane's occupancy is therefore bounded by the number of requesters. The
   requesters are the maintenance task and the `indexing.concurrency` index
   workers.
3. **No work without progress.** Every unit reports `Progress::Advanced` or
   `Progress::Idle` (it found or did nothing).
   - After `Advanced`, the requester may issue the next unit immediately. The
     foreground-first lane keeps that from hurting UX.
   - After `Idle`, the requester may not repeat that kind on a timer. It waits
     for that kind's *change trigger* (see the table), or for a *deadline*
     computed from saved data when the work is age-based.
   - Triggers are coalescing in-process permits (`tokio::sync::Notify`), set by
     producers after their commit, the same pattern as the existing
     `index.wake()` and `availability_changed`.
   - Deadlines come from one indexed `MIN(...)` query, never a scan.
   - Startup marks every kind dirty once, and an explicit `storage collect`
     marks all GC kinds dirty, so a missed trigger costs at most until the next
     restart or explicit collect.
4. **Foreground requesters.**
   - Read-only views and queries go through reader WAL connections (the existing
     `presentation::work` path, bounded by its admission slots), not the writer
     worker, wherever the read does not have to be ordered with a write in the
     same Control step.
   - Writes stay small by construction: keyed or indexed, with any read inside
     them bounded.
   - Moving the existing heavy foreground reads is tracked in the separate
     issue. #171 adds only the rule and moves `gc.GcService.details` and the
     capacity totals (see below).

### Per-requester table

| Requester (kind) | Bounded unit | Trigger after `Idle` | UX impact of the constraint | Mitigation |
|---|---|---|---|---|
| Receipt collection (`Store::collect_receipts`) | rowid window of 1024 receipts, at most 128 changed; the `app_meta` `json_each` check uses a key range instead of `LIKE` (seekable) | (a) deadline: oldest eligible result is 24 h old (current instance) or 7 days old (old instances); (b) admission needs space | Admission can wait while background windows reclaim capacity | Retry admission after each window; reject only after an exhausted stable pass |
| GC raw retention (`collect_raw`: `raw_stats`, `raw_batch`, `begin_raw`, `raw_step`) | 128 executions on `shell_terminal_time` / 1 MiB of chunks per step; **`raw_stats` removed from the unit**: the total comes from an incrementally maintained raw-bytes counter | (a) capacity: shell output committed past the cap (producer: output save); (b) deadline: oldest retained terminal execution's `ended_at + tool_raw_days`; (c) while that deadline is unknown (new owner, nothing retained), the next Run-end or shell-completion signal (#451) | Reclaim starts after a trigger instead of within 60 s | Output producers signal only when the counter crosses the cap; work runs during idle gaps |
| GC history (`start_history`, `history_step`) | 128 rowids per stage (existing) | Thread deletion commit | Deleted Threads' space is reclaimed after the deletion signal, not on the next 60 s tick | Deletion signals immediately; steps run back to back |
| GC submitted drafts (`submission_retention::collect_batch`) | 128 drafts, `ORDER BY updated_at,id` on the submitted-state index | Draft submission admitted or cancelled (commit) | None visible | — |
| GC summary cache | keyset on `app_meta.key` from the last key, 128 keys | Source tombstones (history step that tombstoned >0, or Thread deletion) | Cache bytes freed later | Coalesced with the history trigger |
| GC index sources (issue-164 fix, 1044d64) | 128 nodes via the issue-164 bounded path | Node tombstone or payload removal committed (history/raw GC that advanced) | None | Coalesced with history/raw progress |
| GC inactive index spaces | 32 spaces (existing) | Space deactivation (`rebuild` completion, `select_space`) | None | — |
| Managed images (`collect_managed_observed`) | keyset on `managed_retention(state,created_at)`, 128 rows; total from the existing `gc_bytes_managed_file` sum | (a) clipboard image saved past `clipboard_bytes`; (b) deadline: oldest ready `created_at + clipboard_days`; (c) draft/attachment release (unpin) | Images may remain until their trigger | Unlink stays outside the DB (existing file workers) |
| Restart cleanup | one bounded startup transaction (stale pins) | Startup only | — | — |
| Index scheduler (`next_delay`) | one indexed `MIN(next_attempt_at)` over `jobs_ready` per unpaused space (no queue walk) | `wake()` on enqueue/authorization/adoption (existing); resume (`retry`, `select_space`); deadline = that minimum | **Paused: no timer at all** (today it polls every 30 s); resume is a signal | Existing wake sites already cover new work |
| Index authorization drain (`drain_authorization`) | `claim_authorization`, one row by key-range seek | New authorization (turn adoption `wake`); while paused the consumer discards one item per unit (`discard_paused`, #173) | Authorizations wait during a pause | Durable authorization rows keep the request; resume drains |
| Index claim and process (`process_key`, `capacity_allowed`) | `embedding.batch_max_inputs` claims via `jobs_ready` | Same as the scheduler | Catch-up after a burst is paced by one outstanding unit per worker | Back-to-back units while `Advanced`; HTTP dominates anyway |
| Capacity checks (`require_capacity` foreground, index `capacity_allowed` background) | O(1) read of incrementally maintained logical-byte counters (today: O(rows) covering-index sums on every model/shell start) | Not periodic: per request | Counters must stay exact | Counters maintained in the same transaction as each write (triggers, as `quota_counter` already does for receipts); see open question 1 |
| Storage status (`gc.GcService.details`) | Reader connection; logical totals from the same counters; raw protected/eligible split as a bounded lower bound | On request | Status is a snapshot at its read, not the writer's latest uncommitted state | Already labelled `reclaimable_is_lower_bound` |

`raw_stats`, the 60 s maintenance timer and the 30 s paused-index poll are
removed. The only remaining timers are data-derived deadlines.

### Asynchronous receipt pressure (#172)

If admission exceeds its budget, it does not collect receipts inside the
foreground transaction and does not immediately reject. The requester waits
asynchronously outside the SQLite worker while the existing receipt background
requester runs one bounded rowid window (1,024 visited rows, at most 128 changed
receipts, and at most 8 MiB of current result bodies validated). Admission is
retried after each completed window and succeeds as soon as capacity permits.
If another writer changes the database while the requester waits for the lane,
admission is retried before collecting further receipts. Regular receipt
maintenance releases the requester between windows so these retries can proceed.
Large request data is shared across attempts, and the request fingerprint is
computed once rather than reserialized and rehashed by every admission probe.
Deferred windows are retried without holding the writer. Pending and protected
receipts and malformed results retain their existing protection; a validation
byte-budget boundary resumes before the first unexamined candidate.

Only an exhausted pass followed by a still-failing admission returns
`storage_limit`. Concurrent writer changes invalidate an exhausted pass, which
then restarts before refusal. Under continuous writes or repeatedly deferred
windows, admission can wait longer; there is no wall-clock bound. Exact usage
accounting, per-candidate SQLite/JSON work, migration and writes still cost time.
The UI retains its existing accepting/sending state until admission completes;
no new indicator or protocol status is introduced.

### Backend (secondary): keep the constraints cheap, catch violations

- **Two lanes, foreground first.** These are bounded Tokio mpsc lanes, each with
  the existing capacity. Selection is strict alternation: after a foreground
  job, a waiting background unit goes next. When only one lane has work, that
  lane runs. Waiting uses a biased `select!` on a current-thread runtime owned
  by the DB thread. Shutdown closes both lanes and drains every admitted job.
  Admission is the send made under the admission lock that shutdown takes; a
  reserved lane slot is not admission. A request whose slot was reserved but
  not yet sent when shutdown closed admission gets `Closed` and never runs, so
  no accepted job is lost (#195). Tests observe admission by awaiting it, not
  by lane capacity, which already counts reserved slots.
  The idle checkpoint waits for both lanes to be empty. A background flood
  cannot fill foreground admission.
- **Idle-gap execution.** Because requesters issue their next `Advanced` unit
  immediately, and the lane rule interleaves foreground work, backlog work (GC
  reclaim, index catch-up) uses the writer's idle gaps without a timer.
- **Coalescing triggers.** Each trigger is one `Notify` permit per kind, so a
  burst of producer events becomes one wake. Producers signal after commit only,
  and the signal carries no data.
- **Incremental totals.** Capacity and raw totals are maintained in the same
  transaction as the writes that change them. This removes the O(rows) sums from
  both the capacity gate and GC.
- **Conditional step budget (safety net only).** For a background unit, the
  wrapper installs a progress handler and a commit hook (pinned rusqlite 0.40.2
  with its `hooks` feature: no new crate).
  - The handler interrupts only when the unit has exceeded
    `BACKGROUND_STEP_BUDGET` VM steps *and* a foreground job is waiting. An
    atomic counter of admitted foreground jobs not yet taken provides the second
    condition.
  - After the hit, every later step is interrupted, and every later commit is
    turned into a rollback. The open transaction is then rolled back, and the
    reply is `Deferred`, a typed outcome, never `save_failed`.
  - Hitting the budget means the requester broke rule 1. The worker emits
    `db_job_budget` (`kind`, `steps`, `queue_ms`, `run_ms`; at most 10 per
    60 s).
  - After `NO_PROGRESS_DEFERRALS = 2` consecutive deferrals of one kind with no
    completed unit in between, it emits `db_job_no_progress` and publishes the
    kind through the DB worker activity watch used by the TUI.
    Two is structural: every deferral already consumed a full budget slot, and
    the retry starts from the same committed state, so a second deferral shows
    the unit does not fit.
  - Steps that are not counted: Rust work between statements, fsync, and work
    inside a single virtual-table or SQL-function call.
- **Budget value by measurement.** `BACKGROUND_STEP_BUDGET` is the smallest power
  of two that is at least the largest healthy unit measured by the per-kind CI
  tests (bundled SQLite, file-backed WAL, recorded fixture). A preliminary data
  point, not the basis for the constant: about 72,500–106,700 VM steps per ms
  (system SQLite 3.51.0 in memory on the development Mac).

### Classification rule

A unit is background when rolling it back only delays independent maintenance.
A capacity-constrained admission may await such receipt reclamation outside the
writer; it does not depend on any particular window result and retries admission
after each one. Settlement of an external effect is never background.

Settlement of an external effect that has already happened is foreground, even
when a background requester issues it. An example is adopting or failing
embedding claims after the HTTP request was billed. Such settlement must be
bounded by construction. The lane is chosen by the requester, not by a shared
helper.

### Call-site classification (origin/main e124aed)

There are 180 non-test `call`/`try_call` sites. Background sites are listed
individually. Everything not listed as background is foreground. Kind names are
the `db_job_slow` names.

- **Background, budgeted:** `control.db.Store.collect_receipts`; the
  `gc.GcService.collect` loops and the `raw_batch`, `begin_raw`, `raw_step`,
  `start_history` and `history_step` jobs; `raw_stats`, which is replaced by a
  counter; the three `attachments.collect_managed_observed` jobs; and, in the
  index worker, `process_one_inner`, the `process_key` claim, the five
  `drain_authorization` jobs, `capacity_allowed`, `next_delay`, and the
  worker-reached `enqueue` / `load_source` / `enqueue_batch` path.
- **Foreground:**
  - Settlement: the `process_one` pause write, batch adoption,
    `handle_request_failure`, `fail_work` and `fail_initial_dimensions`.
  - Startup one-shots: `app.start_with_localized_progress`, the first
    `restart_cleanup` transaction, `recover_inflight` and
    `recover_authorization_progress`.
  - `require_capacity`.
  - Request handlers: every other `control.*`, `history.*`, `frontend.*`, and
    `compaction.*` site; index user commands and search; and attachment request
    paths.

### Implementation notes

- **Requester API.** `storage::BackgroundRequester::unit(limit, op)` is the only
  background entry; `DbWorker::call`/`try_call` stay foreground. Requesters:
  receipts (`Store`), GC (`GcService`, also held by tests that step history GC
  by hand via `GcService::hold`), managed images (`AttachmentService`), and the
  index worker (`IndexService`, one requester shared by its workers, so at most
  one scheduling unit is outstanding; settling claims whose HTTP request ran
  stays foreground). The DB job kind is the requester closure's call site.
- **Signals.** `maintenance::Signals` (one coalescing bit per kind plus one
  `Notify`) lives with the `DbWorker`, so every committing producer can mark
  it. A mark inside a writer job before its commit is safe: the single writer
  runs no maintenance unit until that job commits or rolls back, and a rollback
  costs one idle pass. Producers and their kinds:

  | Producer (after commit) | Kinds marked |
  |---|---|
  | Thread deletion (`ThreadDelete`) | History, SummaryCache, IndexSources, Managed, Drafts |
| Run terminal (driver retirement, driverless stop) and every saved shell completion | EndedRuns, with the Run id (`run_ended`) |
  | Shell completion saved | Raw |
  | Run retired (`retire_driver`) | Drafts, Raw (and EndedRuns above) |
  | Clipboard image saved ready, or its creation failed | Managed |
  | Runtime pins released (`PinLease` drop) | Managed, Raw |
  | Index space transitions (`select_space`, rebuild start, candidate activation on authorization drain or adoption, end or cancel of an int8 conversion). The pass takes only discarded partial candidates and spaces with no vectors, never a retained space with vectors ([gc](gc.md)) | InactiveSpaces |
  | `require_capacity` observing the logical cap | every GC kind (backstop) |
  | Startup (default `Signals`) and explicit `storage collect` | every kind / the category's kinds |

- **No timer safety sweep (review decision).** Startup recomputation and an
  explicit `storage collect` cover a forgotten signal. Storage growth itself is
  the backstop: `require_capacity` gates every model, shell, child, summary and
  index start, and when it observes the logical cap it marks every storage kind;
  receipt reservations directly request bounded background windows on pressure.
  A forgotten signal can delay reclaim, but cannot bypass the storage cap.
  Each producer has a test that it emits its signal.
- **Deadlines.** Receipt windows return the earliest future age eligibility of
  their rows; managed retention reads one `MIN(created_at)` seek on
  `managed_retention`; raw retention keeps the oldest retained execution's
  `ended + tool_raw_days` and the resume cursor for an age-only pass. The
  maintenance loop sleeps only until the earliest deadline or the next mark.
  The index worker sleeps until its earliest scheduled retry or a wake; while
  paused or idle it has no timer. The one remaining bounded fallback is the
  existing `next_delay` scan bound (256 rows), which clamps to 1..30 s.
- **Run-end retention (#170), targeted.** A Run's terminal commit (driver
  retirement or a driverless stop) and every saved shell completion call
  `Signals::run_ended(run)`, which queues the Run id (bounded at 1,024; beyond
  that the backlog sweep is marked instead) and marks `EndedRuns`. One
  `collect_ended_runs` unit deletes up to 64 of that Run's pending deliveries
  by seek on `delivery_pending(recipient_id,state)`, then visits that Run's
  shell events 32 at a time by seek on the schema22 partial index
  `event_run_shell_ended(target_run_id) WHERE kind='shell_ended'`, deleting an
  eligible event and its remaining dropped/processed deliveries. Work per Run
  end is proportional to that Run's rows, not the tables. A non-terminal Run is
  skipped. A deferred Run is re-queued at the front and restarted (units are
  idempotent). The #170 round-robin sweep over all rows runs only as
  `EventBacklog`: at startup (rows that predate this owner), on explicit
  `storage collect`, and on queue overflow.
- **Raw retention without `raw_stats`.** The raw total is the schema22
  counter. A raw pass touches no execution row only while it knows a future
  age deadline, the total is within `tool_raw_bytes`, no tombstone is pending,
  no pinned candidate is waiting and no rescan was requested (explicit
  collect). An unknown deadline is not idle (#451): a new owner's first raw
  signal scans from the start, and after a pass that left nothing retained the
  next signal scans only executions that ended after that pass's last
  position. See [GC](gc.md#raw-age-deadline-451). Windows are 32
  executions on `shell_terminal_time` with a row-value keyset
  `(COALESCE(ended_at,started_at), rowid)`. `protected_raw_bytes` is exact for
  a full pass from the start (explicit collect) and 0 otherwise.
  `gc.GcService.details` (`storage status`) runs the full split on a reader
  connection through `presentation::work`, not on the writer.
- **Rotated logs (#567).** The physical scan reports `rotated_log_bytes`
  separately from `log_bytes`. Only regular `shellboy.log.N` rotations count.
  The owner lock covers the diagnostic writer through its final flush, even
  when an observer stops waiting for shutdown. `storage clear --logs` is
  standalone and holds that same lock across selection and removal. It never
  removes the live log and records per-path failures without undoing successful
  removals. No new automatic cleanup policy or storage state is added.
- **Raw markers (#450, #481).** The marker is part of `shell_execution` and
  goes away with the execution. `RawMarkers` processes per-definition work
  saved in `app_meta` by completed collection or a superseding reservation.
  No startup or deletion sweep is needed. Units are
  at most 128 rows and save progress with their changes. See
  [GC](gc.md#raw-markers-and-thread-owned-executions-450).
- **Runtime pins (#450).** `Work::Pins` is the pin reconciliation. Why: a
  lease dropped without awaiting (cancellation, a lease held by a file
  worker) must still lose its rows, and a `creating` image of a save whose
  caller left must become reclaimable. Owner: the maintenance owner, on its
  existing wake; the lease's drop marks the kind. Bound: units of 128 rows
  visited with a saved cursor; the live-lease registry holds one prefix per
  operation in flight. Failure: the rows stay for a later pass. See
  [GC](gc.md#runtime-pin-release-and-crash-temporaries-450).
- **Schema22 (`0022_logical_usage_counters`).** Four `quota_counter` rows
  (`logical.history`, `logical.raw`, `logical.managed`, `logical.index`)
  maintained by AFTER INSERT/UPDATE OF/DELETE triggers on the 12 counted
  tables, plus `index_space` insert/delete/dimension changes. Migration 22 also
  adds the partial `event_run_shell_ended` index for targeted Run-end
  retention. They reproduce the
  former indexed sums exactly; the old sums remain only as a test oracle that
  is compared after mutation and rollback. `require_capacity_tx` is O(1). The
  partial index `attachment_delivery_operation(operation_id) WHERE status IN
  ('accepted','held')` makes the receipt-collection delivery probe a seek. The
  upgrade computes the counters once from saved rows in the migration
  transaction; IF NOT EXISTS / OR REPLACE keep downgrade fixtures simple.
  Writes to counted tables pay one counter UPDATE per trigger.
- **Index scheduling queries.** The authorization claim seeks the profile's
  byte-exact `index.auto.<profile>.` key range instead of `LIKE`. The job claim
  and batch fill read `jobs_ready` in `(next_attempt_at, rowid)` order instead of
  sorting every pending job by id.

### Measurement and the budget constant

Historical observation (2026-11-03; benchmark since removed): macOS (Apple
silicon development Mac), debug build, bundled SQLite, file-backed WAL database
in a temporary directory. Fixture: 20,000 live and 60,000 tombstoned nodes,
40,000 completed operation receipts (half from an old instance), 20,000
applied attachment deliveries, 20,000 terminal executions with distinct end
instants and one chunk each, 10,000 summary parts, 10,000 deleted and 1,000
ready managed images, 40,000 pending jobs scheduled in the future, 40,000
shell events of a live Run and 10 of an ended Run. The index profile is then
paused for one more scheduling round (`discard_paused`, #173). Nothing is
past a cap or an age, so every unit is a normal pass, not a bulk deletion.

Counted steps are multiples of `PROGRESS_GRANULARITY` (1,024), so kinds under
one interval read as 0. Largest unit per kind (one run; facts, not bounds):

| Kind | Max steps per unit | Units |
|---|---|---|
| `attachments::AttachmentService::collect_managed_observed` | 87,040 | 19 |
| `control::db::Store::collect_receipts` | 53,248 | 40 |
| `gc::GcService::collect_held` (drafts, history, summary, index sources, spaces) | 4,096 | 550 |
| `gc::GcService::collect_raw` | 1,024 | 627 |
| `gc::GcService::collect_ended_runs` (one ended Run, 10 events, with 40,000 events of a live Run present) | < 1,024 | 2 |
| `gc::GcService::collect_event_backlog` (40,000 events and deliveries) | < 1,024 | 1,251 |
| index `process_key` (`discard_paused` while paused, capacity, claim), `next_delay`, `drain_authorization`, `capacity_allowed_background`; `start_history_held` | < 1,024 | 1–3 each |

All 2,497 units took 3,832 ms in total (a fact, not a bound). The fixture
also holds 40,000 shell events with pending deliveries of a live Run; a full
event scan takes 439,296 steps.

`BACKGROUND_STEP_BUDGET = 2^17 = 131,072`: the smallest power of two at or
above the largest healthy unit (87,040). The same test proves the fixture is
large enough to expose unbounded work: full scans of the tables the kinds visit
take 179,200 steps (tombstoned nodes), 399,360 (receipts) and 359,424
(executions with chunks), all above the budget. The test asserts both facts.

Before the requester fixes in this change, the same fixture measured
368,640 steps for the index claim (sort of every pending job), then 49,152 for
its bootstrap `LIKE` over all `app_meta`, 49,152 for the authorization drain
(`LIKE` over all `app_meta`) and 120,832 (equal end
instants) to 200,704 for raw windows; each would have failed the assertion.
Remaining known limits: a run of executions with identical end instants
degrades the raw window to a filter within that run, and the
`next_delay` bootstrap read and submitted-draft batch are bounded only by
their live row counts. These are visible to the per-kind test if they grow.

The preliminary rate from the design phase (72,500–106,700 steps per ms,
system SQLite 3.51.0 in memory) suggests one budget slot is on the order of
a few milliseconds on the development Mac; this is not a guarantee.

### Validation

- Storage-level structural tests cover the backend:
  - A foreground job admitted while a synthetic endless background unit runs
    completes after exactly one budget slot (budget + one granularity, counted).
  - Writes and autocommit writes after the hit do not persist.
  - Without foreground demand, an over-budget unit runs to completion.
  - Lane alternation and draining both lanes at shutdown.
  - The no-progress threshold, with diagnostics limited and free of content.
- One CI test per background kind measures its unit's steps on a large synthetic
  database and asserts them against the budget.
- Requester tests: after an `Idle` unit, no further unit of that kind is issued
  until its trigger fires or its deadline passes. Each producer commit fires its
  trigger. A paused index issues no DB unit until resume.

### Review decisions (2026-11-02)

1. Running counters with triggers ship in #171 as migration 22 (renumbered after #170 took 21). Exact counters,
   not a cache with invalidation, make capacity checks constant-time.
2. The partial index on `attachment_delivery.operation_id` is in the same
   migration 22.
3. There is no timer safety sweep; see "No timer safety sweep" above. Each
   producer has a test that it emits its signal.
4. Only `gc.GcService.details` moves to a reader connection in #171. Other
   foreground reads move under #172.
5. The per-kind CI step test plus the runtime safety net is the enforcement of
   rule 1.
6. Selection between the lanes is strict alternation (no fairness constant).

## Current-only contract (Issue #33, 0.2.0)

`node.import_origin_json` is nullable: native nodes have NULL; imported nodes store a flat, oldest-to-newest array of inert source provenance. Its presence also marks the stored provider reasoning expired for replay, independent of epoch equality. See [Thread export and import](thread-export.md).

Historical schema checkpoint: v27. Migration 27 adds the interrupted embedding-job recovery index (#172); Migration 26 adds the pending reply partial index; Migration 25 adds the tool-group attempt lookup index for history execution links. Migration 15 adds derived readback indexes; 16 adds Thread observation indexes; 17 adds the parent-Thread covering index; 18 accounts for summary usage; 19 adds the completed-attempt scope index; 20 adds index-source GC lookup indexes; 21 adds event-retention lookup indexes; 22 adds the logical usage counters (#171); 23 adds bounded activity lookup indexes (#172); 24 drops the #36 Revisit metadata rows and adds the `receipt_run_completion` partial index (#187). Migration12 accounts for bounded Revisit
metadata;13 records selected-path admission;14 records Turn interruption and
indexes drafts. The existing `tool_result_node(node_id)` index from migration2
also covers retained result-source lookup after payload GC; the earlier #41
B+C work needs no additional index, while F adds the justified parent index. No new state table or runtime compatibility path is introduced. Fresh databases are created directly from `src/storage/current.sql`, the generated final shape of the schema (#753: no replayed `ALTER TABLE` or `DROP INDEX`), with the complete current ledger. Existing older-schema upgrades run only through the isolated startup migration runner; ordinary runtime readers require the current schema. The historic v6 receipt-accounting repair and attachment-origin reconstruction are not runtime compatibility mechanisms.

Before 1.0.0, release-specific backward-compatibility paths are not part of the contract. The general schema migration runner, `user_version`/ledger validation, and protocol-version checks remain. Earlier sections describing an old-format fallback, deprecated alias, metadata repair, or compatibility shim are historical and superseded by this section; they must not be used to justify a runtime fallback.

採用設計。履歴保存・所有lock・DB worker・migration・GCの確定境界を示す。初期の論理DDLは配布migrationではなく、現行schemaは `migrations/` を正本とする。初期設計資料は非同梱。

初回migrationを `migrations/0001_initial.sql` とし、33 core表を維持し、順序付き経路の `thread_path` とmigration ledgerを加える。配布版は論理候補に次の補強を加える。候補には確定契約を表せない箇所があるため、この差分を先に採用する。

- `schema_migration` ledger と `PRAGMA user_version=1` を同transactionで確定する。未知の将来版・版なしの既存表・ledger不一致は変更せず拒否する。空DBだけ初期化する。失敗時にDBを削除しない。
- Threadの採用経路は `thread_path(thread_id, ordinal, node_id)` に順序付きnode IDとして保存し、cursorだけで分岐を推定しない。`selection_revision` と `profile_revision` は準備・圧縮のCASに使い、元の `revision` は一般状態revisionとして残す。FKと順序uniqueに加え、アプリtransactionで隣接edgeとordinal連続性を検査する。
- `app_meta.root_revision` はGC root CAS用の全体revision。`turn.recovery_reason_json` は不確実状態の復旧理由を保持する。
- `receipt` は `generation`、`updated_at`、`hold_reason` を持ち、公開状態accepted/held/applied/cancelledで受理・保留・適用・送信前取消を表せる。内部のcancelled_before_requestはstate=cancelled、hold_reason=cancelled_before_requestとして保存する。保存済みRun/Turn割当は一度決まった後に変更できない。`operation_receipt` は現在instanceの冪等キーを保存する。state/世代/byte数/ordinal/JSONはSQLでも可能な範囲で検査する。
- run所有辺は挿入・更新双方で循環を拒否する。会話edgeも挿入・更新双方で到達性を検査する。生存owner・Turn割当・選択経路・同期wait辺との複合循環などはControlの同transaction検査を要する。
- 候補の不足index（Thread一覧更新順、原文保持時刻、managed/receipt回収）を補う。動的vec0表はIndexSpace登録時に固定sqlite-vec版で作り、33表に数えない。vecの外部キーcascadeは仮定しない。

`DbWorker::open` は専用OS threadで接続を作る。SQLite呼出し、migration、checkpoint、接続closeはそのthreadだけで行う。Tokio bounded mpscでclosureを順次配送し、oneshotで型付き結果を返す。`call` のキュー空き待ちはasyncなのでUI threadに置かずControl/taskから使う。`try_call` は即時受付または満杯を返す。個々のclosureは短いDB作業だけに限定し、ネットワーク・ファイル読取り・子待機を入れない。

接続前に固定sqlite-vec 0.1.9をauto extensionへ一度登録し、毎接続で実版を照合する。版確認は書込みPRAGMAより先に行い、未知DBをWALへ変換しない。許可DBにはWAL/FULL/FKを設定して実効値を読み戻す。新DB作成以外はmigration・版確認失敗でファイルを消さない。

`shutdown` は受付を閉じ、既受付のDB要求を順に処理してcheckpoint/closeまで確認する。OS threadのjoinはTokio blocking taskで行う。呼出し元はshutdown完了を待ってからowner file lockを解放する。 OwnerLockはDataOwnerと実DB writerのArc共有で保持し、最後の所有者のDropで明示unlockしてからFileを閉じる。Unixのfork→exec前やdupによる同一open-file-descriptionの別FDが残っても、正当owner終了後の排他を延長させない。writerがArcを保持する間はunlockしない。これは終了後の複製FD境界の補強であり、並列runtime試験の再取得失敗原因をforkと断定するものではない。handleのDropだけを正常終了の保証には使わない。channel消失でもworkerは接続を閉じる。panicしたDB closureはその要求を失敗にし、transactionが開いたままならrollbackして次要求へ進む。

検証は `tests/storage.rs`。配布migrationの再open/ledger/FK/integrity、durable receiptと同ID拒否・rollback、所有/DAG循環、世代CAS、未知DBバイト不変、固定vec insert/delete rollback、workerキューとshutdown順序を対象とする。SQLite FULLはOS/媒体のflush保証を拡張しない。電断・3 OS実機ゲートは別検証であり、この試験だけで完了扱いしない。

2026-10-24 macOS / Rust 1.99.1 で `cargo test --test storage` の8件が成功。`cargo clippy --test storage --lib -- -D warnings` も成功（その後の変更は数値CHECK補強とshutdown観測取消テスト追加）。未知schemaのmain DB byte不変、接続再open、実vec rollbackを確認した。実媒体電断・Windows/Linux・長時間負荷は未実施。

schema v2 (`0002_gc_indexes.sql`) はreceipt→message、replacement→output、tool_result→node、output_item→nodeの逆参照indexを追加する。v1の既存データを保ったまま短いmigration transactionで適用し、user_versionとledgerをともに更新する。未知の版・不一致ledgerは適用前に拒否する。GCの参照探索で全table scanを繰り返さないための追加であり、本文形式は変更しない。v1→v2保存試験を追加。

### Schema v3

`0003_context_indexes`は未処理のcontext_changed eventだけの部分indexとThread内Turn時系列indexを追加する。正常completedの採用時にcontext eventの`target_run_id`を消費したRunへ設定し、未処理indexから外す。通知原文・deliveryは残す。通信失敗ではNULLのままなので次の安全境界で再配送できる。v1/v2から保存データを保った段階migrationを適用する。


`0004_attachment_provenance` はThread別のattachment_delivery台帳と出典indexを追加する。確定attachment_refはINSERT/UPDATE triggerでNULL sourceを禁止し、既知sourceに順序付きattachment_ref要素を補完する。不明な旧出典には不確実性を明記した独立sourceを作り、各Threadで安全境界の採用を待つ。移行は単一transactionで行い、正常終了後のreopenで再生成しない。論理DDLのNOT NULLをSQLite既存表の強制再構築で実現する代わりに同等の書込み制約を使う。詳細は [添付の所属](attachment-provenance.md)。

## DB workerを越える操作エラー

採用是正（R1-1、2026-10-25）: `StorageError::Operation(Box<ApiError>)` はDB closure内で生じた
操作エラーをcode/message/hint/detailsのまま運ぶ。文字列へ変換してworker故障にしない。
共通の `StorageError::into_api_error` はこの値を返し、queue満杯・受付閉鎖・入力状態不一致を
`invalid_state` として扱う。SQLite/worker故障・panic・未commit transactionは `save_failed` を維持する。
対象不在は各queryの `optional()` 境界で判定し、NoRowsを全体で特定の対象エラーへ変換しない。
既存のConfigurationによるdomain用途は別途型付きへ置き換え、起動設定と状態競合を混同しない。
操作エラーでclosureが戻る場合も開いたtransactionはrollbackし、workerは後続操作を受けられる。
これは新たな永続型・schema・公開wireの追加ではなく、既存の操作結果を失わない内部transportである。

### SQLite failure scope

`SQLITE_FULL`, `SQLITE_BUSY`, `SQLITE_LOCKED`, and `SQLITE_INTERRUPT` are not proof that a write was rolled back or that an external effect did not occur. An observation may classify interruption as cancellation only from its own progress handler. The writer must stop on failed cleanup `ROLLBACK`, independently of the original error and of either SQLite code.

A committed receipt returns a historical outcome, not a new writer failure.
Replaying a saved storage error does not stop the current owner or impart SQLite
provenance to the result. Saved domain errors are returned unchanged; a failure
of the receipt lookup itself is classified at that lookup's storage boundary.

The usage-retry and schedule owners wait for the next existing trigger after a scoped read or pre-reservation failure. They do not keep a failed deadline armed. A committed schedule reservation must reach its existing terminal outcome, or the owner stops without replaying it. Reply reconciliation keeps its last committed cursor and waits for a real mark. A failed receipt collection pass drops its deadline and runs again at the next Run end, which marks receipts beside drafts and raw output. Turn and Run writes preserve the existing recovery state and ownership: a scoped failure cannot release a driver with unsettled admitted work. Reading the live Run to register a driver, and the pending-Turn check when a driver retires, stop the owner on any failure, because a committed live Turn would otherwise be left without a driver. Startup and shutdown are unchanged. No retry timer, new worker, or automatic replay is added.

### Schema v5（P3）

`0005_origin_credentials` は既存receipt/runtime intent/deliveryのoriginまたはsender JSONから既知の `token` fieldを除き、未完了wait metadataの `caller.token` も除く。識別子、operation fingerprint、保存結果、履歴payloadとshell原文は変更しない。JSON形式が壊れた旧metadataは保持して起動時の無関係なJSONエラーを避ける。migrationはDB worker上の単一transactionで適用し、schema version/ledgerを更新する。read-only RAG adapterも同ledgerを照合する。新規の型・表・event・worker・依存は増やさない。

この移行は論理的な資格情報除去であり、旧DB page・WAL・バックアップからの物理的な安全消去は保証しない。旧instanceのtokenは再起動で失効する。任意shell出力を改変しない境界は [Originの認証と保存](protocol.md#originの認証と保存境界p3w6) に従う。

### Schema v6（P2）

`0006_receipt_budget` はoperation_receiptへ非負のreserved_bytes列を追加する。runtime副作用前に同transactionで容量予約を保存し、結果確定で解放する。旧rowは0で、再起動後に旧workerを再実行せず未確定intentを維持する。既存tableを再構築せず、履歴形式・資格情報・原文を変更しない。予約と保持の契約は [operation](operation-observability.md)。 既存quota_counterに実metadata/result量とpending metadata量の導出row2件を置き、INSERT/UPDATE/DELETE trigger3件で同transaction内に更新する。current pendingの予約SUMだけは専用部分indexを使い、各要求で保存result全文を再走査しない。migration時に既存量から初期化し、通常起動で再初期化しない。新規table/workerはなく、counterは一次履歴ではない。

### 読取りsnapshotと終了時checkpoint（C9）

終了時のTRUNCATE checkpointは有限のbusy timeout内で試す。外部read-only接続が古いsnapshotを保持している場合、busy statusは未回収のWALを意味し、保存済みcommitの喪失とは扱わない。writerを正常closeし、WALを削除せずSQLiteの回収へ任せる。checkpointの実エラーとclose失敗は引き続き保存障害として返す。根拠は[SQLite checkpoint API](https://www.sqlite.org/c3ref/wal_checkpoint_v2.html)。

### Idle checkpointの頻度（C10.1）

The existing DB writer waits on both command lanes and, while its write-activity
sample is pending, a one-second deadline without writes. Only a changed
`total_changes` sample re-arms it. A ready command can run first; a read-only
command neither postpones nor starves an expired deadline. The timer attempts
a PASSIVE checkpoint without requiring another command. The connection's `total_changes` is a cheap activity
indicator, not a commit count or durability watermark; rollback can cause an
extra attempt. A complete attempt disarms the timer until further write
activity. Pinned readers and errors leave pending work; retries use the same
one-second minimum interval and do not block a reader or replace final shutdown.
`db_idle_checkpoint` records each attempt's `complete`, `incomplete`, or `error`
outcome. This does not change the default SQLite auto-checkpoint, commit sync,
shutdown TRUNCATE, clean marker, or startup integrity decisions.

#547(a) process-abort matrix (a committed update, no further writer command):

| Abort boundary | Main file alone | Unclean reopen with WAL |
| --- | --- | --- |
| Before the timed PASSIVE request | Old value | Committed update |
| After PASSIVE reports all frames copied | Committed update | Committed update |

This is a process-abort witness, not a power-loss durability test. There is no
new worker, public setting, schema change or persistent quiet certificate.
Reverting (a) restores checkpoint attempts only after commands; both saved
files and startup behavior are unchanged.

### Durable dirty units (#547 step b)

`[recovery].quiet_time_ms` is a positive integer (default **1000**). The sole
quiet deadline supplies both the checkpoint delay and the age requirement; no
second wait follows a complete checkpoint. The default preserves step (a)'s
scheduling, coalesces short write bursts, and gives an idle writer a prompt
resting point. The configured interval is included in `db_idle_checkpoint`.
This step does not change startup verification, including the unclean-upgrade
check, or infer a clean marker from the set.

The migration installs transaction-local INSERT, UPDATE, and DELETE triggers
for persistent Core tables. Direct Thread IDs mark the corresponding Thread
only when every direct Thread column on that table has a complete index with
that column first. Updates mark both sides when the key moves. `draft`, `event`,
and `shell_execution` lack that coverage and use rowid buckets instead. No
verification-only index is added. Otherwise the unit is a table and signed
rowid bucket of **256** rowids. This bounds the candidate count for a
sparse change without recording one key per adjacent insert. It does not bound
payload bytes. WITHOUT ROWID tables lacking a direct Thread key use their
leading primary-key column: `artifact_version` uses `artifact_id`, so its
verification range contains only one artifact's versions, with no separate
version cap. No current table needs an unscoped table fallback. A unit whose
rows were deleted verifies as no rows; missing or invalid tracking metadata is
not evidence of cleanliness.

Unlike [quota-counter reuse](gc.md#容量集計の本文読取り除去g4) (`gc.md:110`),
coverage here cannot rely on every past and future writer remembering to mark.
Schema triggers make marking atomic for all writes, including autocommit and
cascades. Bulk compaction and GC can still do keyed probes per affected row;
coalescing the stored marks does not remove that write-path cost. The dirty set
itself is excluded. Row-rewriting migrations may leave additional marks.
`rag.db` is a separate file with its own schema and rebuild checks; runtime
sqlite-vec shadow tables are also out of scope and remain subject to existing
SQLite integrity checks and index consistency/rebuild paths.

The writer retires the set only after a complete quiet PASSIVE checkpoint. A
failed clear stays armed. Offline VACUUM can renumber rowids: after its rewrite,
checkpoint and `quick_check`, retire and checkpoint the old set before restoring
an inherited clean marker. A failed or interrupted VACUUM leaves the marker
unclean, which retains the whole-scan obligation in step (d).

The retirement is a write on the writer connection, so it counts in
`total_changes()`. Integration fixtures therefore open the writer with
`DbWorker::open_with_manual_quiet` (Cargo feature `quiet-test-support`, enabled
for tests by the self dev-dependency): the quiet deadline never fires on its own
and read-only witnesses see only the writes of the code under test. A test that
exercises the idle checkpoint fires quiet explicitly. Production builds omit the
feature and keep the timed deadline.

| Abort boundary (step b) | Dirty units on reopen | Existing recovery decision |
| --- | --- | --- |
| Before mutation commit | No new mark or mutation | Unchanged |
| After mutation commit / before PASSIVE | Committed marks with mutation | Unchanged |
| Incomplete or failed PASSIVE | Marks remain; retry | Unchanged |
| After complete PASSIVE, before clear commit | Marks remain | Unchanged |
| After clear commit | Empty set, checkpointed data | Unchanged |
| VACUUM after marker invalidation, before clean publication | May contain old-layout buckets or be empty after retirement | Unclean; whole scan before trusting a rewritten layout |
| VACUUM completes and restores inherited clean marker | No old-layout buckets | Inherited clean decision |

### Scoped verification at unclean startup (#547)

An ordinary unclean start on the current schema verifies persisted dirty units
before admission, journal changes, or startup writes. A valid empty set needs
no data scan. A failed unit refuses startup with the integrity hint until #546
provides quarantine. A mark naming a dropped table requires the whole
`quick_check`; still verify all remaining scopes. Unreadable or invalid marks
refuse admission rather than being treated as an empty set. A valid scope with
no surviving rows passes.

The existing `owner.lock` JSON holder record has a typed `mode` (`serve` or
`vacuum`) and a boolean `verify_required`. Only a complete, validated `serve`
record with the bit clear permits the scoped path. The exact clean stamp is
unchanged. A missing, unreadable, legacy, malformed or unknown record, a
VACUUM record, or positive SQLite `CORRUPT`/`NOTADB` evidence retains the whole
`quick_check`. On a failed preflight, never clear that obligation. Inherited
unclean upgrades check the old schema before the first migration write; they
do not interpret old dirty units. Unclean VACUUM still checks before rewriting.

Thread scopes enumerate identities through each complete leading Thread index,
compare ordered identities from independent indexes where available, and seek
every candidate by its actual base rowid or clustered primary key. Bucket scopes
walk only their inclusive rowid range; WITHOUT ROWID scopes seek the leading
primary-key value. The base row supplies foreign-key operands and the expected
keys for each secondary index, including expressions and predicates for partial
indexes. Path links use the same scoped FK and index checks. Node buckets compare
stored hashes to the exact saved bytes where both body and hash exist. Legacy
null hashes and collected bodies have no comparable pair. No current table has
a named table-only fallback.

For surviving base rows, SQLite evaluates the CHECK expressions from the
stored table definition, including its NULL semantics, using the same bounded
scope. An ordinary dirty exit under WAL and `synchronous=FULL` leaves every
transaction committed or rolled back. This policy is not a power-loss or
media-corruption guarantee.

| Persistence boundary | Recovery after process abort |
| --- | --- |
| Truncate/write/sync the starting marker | Missing/partial or inherited full obligation takes `quick_check`; a complete ordinary serve record takes the scoped path. No writable SQLite step precedes the sync. |
| Mutation commit, PASSIVE completion, mark-clear commit | Marks commit with data; incomplete PASSIVE keeps marks; a committed clear cannot precede completed PASSIVE. |
| Read-only startup verification, or failed/invalid unit | Marks are unchanged; restart repeats checks; failure does not admit the owner. |
| Truncate/write/sync the corruption or post-verification record | Partial records fail safe. Corruption evidence remains set until a successful whole preflight; only then may a complete serve record permit scoped recovery. |
| VACUUM marker sync, initial checkpoint, rewrite commit, rewrite checkpoint, mark retirement commit/checkpoint, close | The VACUUM record retains the whole scan even if old-layout buckets or a committed clear remain. Only a verified, closed VACUUM may restore an inherited clean marker. |
| Truncate/write/sync the clean stamp | Missing/partial goes to full verification; a complete stamp is written only after SQLite closes successfully. |

No extra rowid-bucket marks are added for Thread writes. A base-first bucket
walk could detect surviving rows missing from their only searchable index, but
would not enumerate ghosts left by deletes, stale keys outside the searched
ranges, or damage in unmarked scopes. The exceptions' `quick_check` does not
prove full index/table agreement either. Manual `storage check` is the explicit
whole-database `integrity_check` (including missing and ghost index entries)
and `foreign_key_check`; it is not a certificate for application-level invariants.

### Schema v7（G4/G11）

`0007_usage_and_source_indexes`はlogical bytes集計用scalar index13本とbootstrap/autoの
node照合用partial expression index2本だけを追加する。新table/column/trigger/workerはない。
既存本文・payload_bytes・quota_counterを変更せず、旧DBの実本文からSQLiteが一度構築する。
ledger/user_versionと同transactionで確定し、失敗時は既存データとschemaをrollbackする。
writerとread-only RAGはmigration名/版の同じ内部constantを照合し、RAGへ別ledgerを複製しない。
通常起動は再構築しない。容量の算入境界と残るO(N)は[GC設計](gc.md#容量集計の本文読取り除去g4)、
不正JSON/他prefixの保全は[Index設計](index.md#source削除のmetadata照合g11)に従う。

## 開発途中v6のforward互換とdowngrade（PR1-13）

Historical: the development-v6 accounting workaround is superseded by Issue #33. Fresh databases use the complete current schema; do not recreate or infer partially developed schemas during normal open. Keep only the general migration runner and strict schema/ledger checks. Downgrade and release-specific compatibility are not promised.

## 共通のbyte digest（R2-8）

SHA-256 lowercase hexの共通化は既存の32byte digestを64文字へ変換する処理だけを共有する。各domainのserde順序/UTF-8 bytes/区切り/範囲/版fingerprintは呼出し側に残す。incremental file hashやcursor fingerprintの入力順序を一律に変えず、保存済みbody hash・receipt fingerprint・引用hash・embedding identity・docs cursorのbytesを維持する。標準UTF境界関数への置換もpage開始検証と無進捗拒否を維持し、上限や未知cursorを緩めない。


## Turn出典探索のcovering index（PR2-15、schema v9）

`0009_compaction_turn_indexes`は`node_turn ON node(turn_id,id)`と
`receipt_turn_source ON receipt(turn_id,target_thread_id,message_node_id)`の2本だけを追加する。
compaction seedのTurn所属node/legacy割当receiptを狭い範囲でseekし、無関係なreplacementの全走査を
避けるための導出indexである。node/receipt全row分の追加diskと書込み時のindex保守費用を負うが、
新しい一次情報・table・column・trigger・workerは作らない。利益/走査の限界は[compaction](compaction.md)参照。

schema v8以下からの初回upgradeで一度構築し、失敗時は両indexと新ledger/user_versionを同transactionで
rollbackする。既存migrationを改変せず、node本文/source/receipt割当/予約を保存したまま前進する。
旧binaryは従来どおり対応上限を超えるschemaを拒否する。read-only RAGも既存MIGRATION_NAMESを共用し、
別の版台帳や自動downgradeは追加しない。

operation receiptの終端結果には通常のSavedOutcome objectのほか、回収済み本文を示すJSON scalar `0`を許す。NULLのpendingとは区別し、ID/hash/origin/元terminal stateを同じrowに保持する。両replay入口でoperation_expiredへ投影し、同IDの変更を再実行しない。既存quota triggerで1byte markerとmetadataを計上する。新DDLは不要で、v0.1.2のschema9前進後だけ新形式を書き込む。旧binaryへ戻す手順と回収規則は [operation設計](operation-observability.md) を参照する。

## Hot query index（Issue #26、schema v10）

`0010_hot_query_indexes`でactive shellのowner/state、Threadごとの最新Run、terminal shellの時刻順の3本を追加する。計画・書込み費用と採用/見送りの根拠は[経路とhot query設計](history-adoption-performance.md)。既存rowは保持し、索引・ledger・user_versionを同一transactionで前進する。旧binaryの対応上限を超えるため自動downgradeはせず、戻す場合は更新前backupを別data-dirへ復元する。独立RAGのschema（現行は4）とは異なる版番号である。

## Schema v11 (Issue #33 review)

Startup-only `0011_current_index_metadata` drops the unused `receipt_turn_source` index and removes non-current `index.common_failures.*` counters. A valid counter must be a JSON object with a string cause and a nonnegative integer count; JSON scalar `0` is not a current counter. This derived reset preserves jobs, source data, saved pauses, and all current counters. It neither repairs missing query-profile identity nor authorizes embedding work. Fresh databases omit the dropped index and include ledger v11. Historic SQL stays in `migrations/`, referenced only by the startup migration module and explicit migration tests; ordinary Core fixtures use the current schema.


## Message path admission (schema13, #53)

Receipt gains constrained path_admission (unadmitted/admitted/unknown), separate
from response acknowledgement and original immutable assignment. Startup-only
migration13 uses saved positive admission evidence and marks other prior facts
unknown; Core reads the current column only. The existing state machine, tables,
worker ownership and payload accounting remain. See [message recovery](message-recovery.md).


## Pending Input And Turn Intent (Schema14, #52)

`0014_turn_interrupt` adds nullable turn.interrupt_requested_at and ordinary
draft indexes for state/Thread/newest-ID reads and submitted source-revision
watermarks. Fresh schema and the complete migration chain describe the same
columns/indexes. No table, durable queue version or new lifecycle state is added.

Existing draft rows hold separate frozen submitting/submitted snapshots and
archived cancellation source references. Submitted metadata binds operation ID,
source draft/revision and accepted message; editable rows remain independent.
Raw draft text and serialized metadata have separate bounded budgets as specified
in [pending messages](pending-messages.md). Existing full-payload byte accounting
and GC ownership remain effective. receipt.result_json stores explicit now and
bounded cancellation/delivery-context facts; original assignments stay immutable.
Historical admission classification remains isolated in migration13.


#60 retains only a bounded draft_submission binding in receipt.result_json after
terminal copy disposal; schema remains14. See pending-messages for the exact
unknown/submitting guards and the existing GC transaction lifecycle. Cancelled
archive references and original message/attachment storage remain unchanged.


## Saved readback indexes (#75, schema 15)

No new table, worker, queue, source-body copy or counter is introduced. Two shell
indexes cover normalized start-instant/ID and owner-Run/start-instant/ID. They
include terminal shells lacking tool links. The time keys use deterministic SQLite
built-ins only, preserve RFC3339 offsets/nanoseconds/leap seconds, and put unknown
starts last. Their SQL fragments and migration are checked by real query plans.
A partial operation-receipt index seeks queued compaction targets by Thread;
a partial attempt index seeks automatic-reduction observations by Turn. Both
partial predicates guard malformed optional JSON, including during startup upgrade.

On a synthetic 5,000 rows per indexed source, bundled SQLite with 4 KiB pages
reports B-tree sizes via dbstat: shell time 118,784 B, shell owner/time 139,264 B,
compaction receipt 221,184 B, automatic attempt 217,088 B. These are observations,
not quotas or size guarantees. Shell rows add two index entries; queued operation
receipts and automatic attempts add one eligible partial entry each. Startup index
construction and relevant writes have this explicit cost even when lists are not
used. Existing model/Run/Turn indexes serve usage periods; no redundant model index.

Read-only WAL connections share the existing two-slot presentation admission.
Normal mutations continue to use the writer. All source records/retention remain
unchanged. Upgrade from 14 appends only the migration ledger entry and indexes;
back up before opening with a new build. Old v0.4.0/schema14 binaries cannot open
schema 15, and no installed owner or user database is upgraded by validation.


### F parent lookup index (local schema17 candidate)

At origin/main a0f7022, conversation schema is16; its Thread observation
indexes remain unchanged. The F-only local candidate
adds `thread_parent(parent_thread_id,id)` in isolated startup migration0017.
Successor seeks for bounded descendant traversal require this covering index;
existing updated-at and Run indexes do not cover parent membership. It costs
one entry per Thread and index maintenance on parent/id changes. No table,
event, worker or queue is added. Fresh bootstrap and upgrade use the same index
and ledger. The upgrade transaction atomically commits DDL, ledger and version;
failed admission rolls them all back. Saved conversations are unchanged.
Before a release containing this upgrade, stop the owner and take a complete
data-directory backup (including any SQLite WAL/SHM files) before opening it
with the new binary. Older binaries reject schema17. Recheck main's actual
version and migration names immediately before F admission;17 is not reserved
against independent work. This primitive alone does not expose descendant UI.

## Last adopted attempt lookup (#142 part 1)

Cache diagnostics reuses the context display's bounded completed-attempt
selection over at most 33 recent Turns and the existing schema19 indexes.
There is no new migration, derived pointer, index or adoption write. Bounded
reported facts remain in the existing attempt manifest and GC accounting.

## Pending Reply Lookup (#194)

Provisional schema26 adds `receipt_reply_pending(target_thread_id)` for
`json_extract(result_json,'$.reply.state')='pending'`. Reply state remains in
acceptance receipts; the index supports the 128-duty cap and bounded Thread
lookup. Renumber this migration mechanically if another schema change lands
first. Run-end transitions are a subsequent implementation step.

## Reply lifecycle and deleted receipt ownership (#194 step 3, #197)

Pending replies are bounded to 128 per recipient and use receipt_reply_pending.
Normal Run completion checks applied pending duties: already-reminded messages
become ignored, and previously unreminded messages receive one durable
reminded_at/reminded_run_id fact and one reply_reminder event containing each
message ID and credential-free sender. Stopping or failing the recipient Run
settles its unanswered applied duties as `ignored` and notifies the sender.
Recovery wait and shutdown leave duties pending. The reminder is once per
message across restart.

Thread deletion terminalizes recipient duties in the delete transaction using
one target_thread_id-indexed lookup per deleted Thread, bounded by the 128-duty
cap. It does not scan sender JSON or all pending replies. Deleted model senders
are handled later in the existing history-GC receipt phase, at most 128 rows
per transaction: pending becomes cancelled with cancelled_by and
cancel_reason=sender_deleted before reclamation eligibility is checked. This
reuses the existing deletion-triggered collector and needs no migration or
sender index. Recipient deletion wins if both endpoints are deleted.
Terminal receipts with a live model sender remain owned
by that sender, while receipts targeting a live recipient remain recipient
owned. Other deleted-target receipts are reclaimed by history GC in at-most-128
row background transactions, before payload marking. See gc.md for visibility
and root retention; operation_receipt retention is unchanged.

### Reply foreground writer unit (#194, migration 26)

`MessageReply` declares one recipient-scoped foreground unit, not a background
VM-step guarantee. Receipt and sender tombstone reads are indexed lookups. Reply
writes at most one input node, one delivery receipt, one index authorization and
constant lifecycle metadata. Shared recovery performs at most 128 receipt
repairs and releases at most 128 oldest held receipts per explicit pass, using
`receipt_target` for recipient/state lookup and primary keys for writes. It no
longer runs global terminal repair from a send/reply transaction. New turn/run
creation and context events are constant-count; previous turn end uses the
existing thread/end index. Index authorization receives a singleton node list.
The legacy writer exemption list is not expanded.

### Migration-Scoped Foreign-Key Validation (#210)

The startup migration registry declares each migration's optional typed foreign-key
impact beside its version and SQL: `IndexOnly` or `Tables(&[...])`. No SQL text
classification is allowed. Missing metadata means a full foreign-key check.
`IndexOnly` means no existing FK relation can change (including nullable additions and new empty tables);
migrations 25-27 explicitly have this classification. Table metadata declares
all affected tables, including data/constraint changes. Validation checks those
surviving tables and their referencing child tables (transitively, discovered
from SQLite FK schema metadata, not SQL text). A changed parent must not hide
violations in an untouched child. A rebuild uses its declared scope before commit, and the persisted union is checked before readiness. Unknown classifications, empty table metadata,
and malformed/legacy pending markers conservatively require a full check.

Before the first upgrade transaction, persist the union of the entire outstanding
migration range and any prior pending scope in `integrity.migration_pending`.
Full dominates table scopes; index-only adds nothing. Persist even an index-only
scope: interrupted migrations must still resume schema/ledger validation before
clearing pending. On restart the saved scope applies even if user_version is
already current. Clear pending only after the selected check and remaining startup
integrity checks succeed; errors, cancellation or interruption retain it. Fresh
creation has no upgrade check. Ordinary current-schema reopen has no upgrade FK
scan. This policy is for applied schema migrations, not arbitrary package-version
changes without a migration. Manual `storage check` runs full SQLite
`integrity_check` and `foreign_key_check`. Ordinary unclean startup instead
verifies the persisted dirty units; the unclean-upgrade `quick_check` runs
before the first migration write. No new schema version or worker is added.
The dirty-unit migration adds an empty table with no foreign keys and installs
tracking triggers without rewriting existing rows. Its FK impact is `index-only`
(no new FK scan); it does not suppress the unclean pre-migration `quick_check`.

The reviewed registry initially marks only migrations25-27 as `IndexOnly` and
migration14 as `Tables([turn, draft])` (turn-column addition and draft indexes).
Migration30 (#229) and migration31 (#231) are also `IndexOnly`: a nullable `ADD COLUMN` without a foreign key whose existing rows are all NULL changes no relation, so no scan is needed. Migration34 (#222 stage 3) creates the new, empty `thread_tag` table (primary key `(thread_id, tag)`, foreign key to `thread`, index `(tag, thread_id)`) and the partial `threads_cwd_updated` index; it is also `IndexOnly` because no existing row can violate a constraint of an empty table. Tags are metadata: `thread delete` removes a Thread's rows in its own transaction, and the table is not a GC root. For #397, migrations 57–60 and 62 do not change existing FK relations; migration 61 rebuilds `schedule`, and its scope includes `schedule`, `shell_execution`, and their referencing descendants. Migrations 63 and 64 only create indexes over existing columns, including partial indexes; they change no FK relation. Migration `0069_instruction_snapshot_turns` (#450) only creates the `turn(instruction_snapshot_id)` index and is `IndexOnly`. Other undeclared entries remain full. Ledger/version writes are
inherent migration bookkeeping, not application-table changes requiring a scan.
An unrelated legacy orphan does not block a declared scoped upgrade; a violation
in the checked scope does.


## Windows owner directory (#392)

Owner I/O uses the resolved local directory, including local NTFS redirection
and junctions. The final symlink defense remains in place. UNC and mapped
network data directories are refused with `network_data_directory`; move the
data to a local folder for SQLite WAL. Publishing a new endpoint replaces a
stale endpoint atomically. A confirmed sharing or lock conflict is reported as
`io_failed` with `details.reason=file_in_use` where supported by the existing
file-write diagnostic boundary; it does not trigger a retry.

## Retained columns without active producers (#395)

New instruction snapshots do not persist mtime; the nullable column and old
values remain. `view_state` writes the anchor and follow-tail state, not draft
input. New rows use the existing `input_state_json` default; updates leave that
column alone. Draft contents remain in `draft.body_json`. No migration is needed.

## Storage capacity thresholds in status (#265)

`storage.status` reports the configured logical data warning threshold as `warning_bytes` and the admission limit as `limit_bytes`, alongside the existing observed live-byte total and `warning` / `limit_reached` booleans. These are the active owner's configured byte values, not measurements or estimates. The read adds two scalar fields and performs no extra database work; the UI can draw a meter only when both observed value and configured limit are reported. The separate filesystem free-space guard remains `disk_free_min_bytes` / `disk_free_state`.


`thread.list` with `awaiting` reads candidates from the live creation-order
keyset (`threads_created`), with an indexed `receipt_named_reply_pending`
existence predicate for the exact recipient in the same candidate statement. A count is exact through 16; 17 is a lower bound. The minimum
receipt timestamp is returned only for an exact count. Archive/deletion scope
is part of the candidate read; other list predicates apply before projection.
The older Thread-ID keyset cursor expires rather than being reinterpreted.

### Private credential and export files on Windows

New credentials and Thread export temporary files request a protected, private
DACL at creation. If the destination does not support ACLs, the existing write
workflow remains available. On completion, a broad or unverifiable file ACL is
reported as a warning, including when replacement preserved an existing
credential file's ACL. This does not modify the data directory or its existing
ACLs, and does not make a lossless export safe to share.

### Replay prefix revision (#465)

History owns `thread.replay_path_revision`. A true tail append preserves the
validated prefix. Non-tail path writes and edits to selected node payload,
tombstone, replacement, or admission-preamble facts invalidate it in the same
transaction, including on other Threads selecting a shared node. The existing
Replay entry reuses frames only when this revision and the conversion context
match; it seeks from the last validated ordinal, or reloads on a mismatch.
This does not change replay ordering, lease lifetime, or the wire contract.

Replay holds a tentative lease until the snapshot commits on the database lane;
a failed commit does not publish a reusable prefix. History stores kept
reasoning as exact Thread/epoch/node memberships; Replay checks only decoded
nodes, not the previously validated prefix. The replacement owner maintains
an indexed creation key on Thread memberships, so deciding whether a selected
attempt predates a replacement is an exact range seek.

## Offline VACUUM integrity (#543)

Dry-run opens read-only and leaves the owner marker untouched. Real VACUUM
holds the owner lock and synchronizes a dirty marker before opening SQLite
writable. An inherited dirty marker requires `quick_check`, a full
`foreign_key_check`, and verification of any installed dirty-unit set before
the first explicit checkpoint or rewrite. Errors or inherited dirtiness never
publish clean. Inherited clean is restored only after successful SQLite close.

## Existing dirty database startup (#543 F1)

Validate the version and ledger, then run `quick_check` on an inherited
unclean upgrade before changing journal mode or writing migration intent or
schema. Ordinary current-schema unclean starts use scoped verification. Startup and VACUUM preflight keep CHECK evaluation on a query-only
connection with last-close checkpointing disabled. Startup restores normal
write and close settings only after preflight succeeds; VACUUM closes its
preflight connection before opening the writer. Pending migration FK
verification still follows migration; a fresh
database keeps its post-bootstrap check.

## Startup diagnostics (#543)

The owner-lock row can include a Linux/macOS kernel boot UUID and an OS uptime
estimate (also available on Windows). These fields never affect verification.
The existing `interrupted_work` aggregate remains. Its diagnostic slices measure
main's existing capture Thread discovery, capture/publication, settlement/commit,
tool repair, and delivery repair in their original order and transaction. No
new client stages or recovery queries are introduced.

The test-only process-abort matrix for the safety changes:

| Boundary | Required restart observation |
| --- | --- |
| After dirty VACUUM preflight, before explicit checkpoint | The next owner still checks. |
| During VACUUM after replacing an inherited clean stamp | The next owner still checks; dry-run had not changed the marker. |
| After the dirty startup check, before migration | Old ledger and no pending FK intent; retry checks before migration. |
| In the first migration before commit | Old ledger and pending intent; retry checks before migration, completes the upgrade, and clears intent after FK verification. |

These exits prove process-abort behavior, not power-loss durability.

### Explicit maintenance scratch (#568)

`storage status` adds a read-only `scratch` inventory of the selected owner's
VACUUM and atomic staging paths, the installer temp and destination roots, and
installer rollback copies. Bytes are file lengths, separate from storage quotas;
only exact writer names are recognized. Directory entries are measured as they
are read. All groups share the remaining encoded frame space after sizing the
base response; only admitted details are retained, and omitted counts and measured
totals are reported. Inventory is not proof of inactivity.
`storage clear` selects one group. VACUUM removal holds the existing exact owner
lock; atomic stages require an exact writer-owned path and a dead PID. Installer
scratch requires explicit human confirmation because a child can outlive the
installer; a live installer still blocks removal. Rollback deletion reports the
OS outcome, using traditional deletion on Windows to respect mapped images.
On Unix, removal requires mutation authority on each opened directory; a
non-sticky group/other-writable directory or one owned by an unrelated user
is read-only to scratch maintenance, with the reason reported in status.
No cleanup runs automatically and no writer, lock protocol, or persisted state
is added.

## Startup interrupted work (#578)

Every start, including one after a clean shutdown, settles outstanding work before
ready. Discovery starts from live Runs and open Turns, tool recovery candidates,
staged capture headers, and the pending Wait key range. Global settlement uses
partial indexes for active executions and attempts, actionable attachment
deliveries, enabled services, and accepted or held message receipts. Capture
seeks open Turns and the latest Turn of each live Run, resolves Wait targets by
exact ID, and uses the receipt count maintained at assignment and removal.
Staged capture cleanup seeks each header and sweeps only its row-key range.
Held input and durable usage-limit waits remain eligible for the existing
recovery policies. The clean marker controls the integrity check, not whether
settlement runs. The one-time migration `0092_interrupted_work_indexes` can read
historical receipts to build indexes and initialize the count.

## Ready-publication temporary files (#565 part 3)

`storage status` reports a fixed `endpoint_temps` summary (bytes and count,
or unavailable). It reads file metadata only. Standalone `storage clear
endpoint-temps` selects exact Ready-publication temporary names under the same
opened directory that supplies the owner lock. The blocking publisher retains
its owner-lock share until its final write or unwind. Clear keeps that lock
through deletion, preserves `endpoint.json`, and reports failures per file.
No owner state, automatic cleanup, or new retention policy is introduced.
