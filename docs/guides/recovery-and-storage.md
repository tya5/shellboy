# Recovery, stopping, and storage

[Guide index](README.md) / [User Guide](user-guide.md) / [Agent Guide](agent-guide.md)

When responses stop, inspect saved acceptance, Turn, and Run state before repeatedly sending the same request. Use the CLI in another terminal while the owner remains running. Examples below use Bash; replace IDs with values from actual responses.

## Terminal closure and operating-system exit

Ctrl+Q and `/quit` close the TUI client, not the owner. Normal quit drains
pending client saves. If a terminal-close notification is delivered, the client
can attempt the same cleanup; a forced exit, OS deadline, or power loss can
interrupt it. Closing just the client terminal does not stop owner Runs or
schedules. Relaunch with the same profile to recover the last saved draft and
view. An owner started explicitly with `serve` remains part of its caller's
shell; losing that shell is not the same as losing the TUI.

If the owner becomes unavailable, the TUI shows the connection error. Use
`/reconnect` only to check the original instance, or quit and relaunch if it
has exited. A replacement owner does not resume the old live work. Check
saved receipts and target state before deciding whether any work needs to be
repeated; an interrupted connection is not proof that a write did not happen.

On Unix, newly launched model shells have an owner-lifetime guardian: owner death
closes a private lifeline and requests KILL for that execution's process group.
This is not a stop-time guarantee. Processes deliberately escaping the group
(e.g. via `setsid`, or detached/nohup launch arrangements) may survive. Windows
continues to use its kill-on-close Job object. On Unix restart, interrupted active
executions are recorded as failed with
`previous_instance_interrupted_os_state_unverified`, not as confirmed OS stops;
exit status and group cleanup remain unknown. This also covers older executions
without a guardian. Startup does not signal stored PIDs/PGIDs or replay commands.

Windows console close uses the same bounded path when the OS delivers its event.
Logoff/shutdown delivery is best effort, particularly when GUI libraries suppress
console notifications. Native Windows desktop behavior is not established by
Unix tests. See the [OS termination design](../design/os-signal-shutdown.md) for
these platform limits. Ctrl+C inside the interactive TUI keeps its Run-stop role.

The Thread list marks the latest Run with `[exit]` / `Interrupted by app exit`
when its saved reason is `app_shutdown` or `previous_instance_interrupted`.
Explicit user stop and normal completion are unmarked. `thread list` exposes
`latest_run_stop_reason`; starting a new Run clears that indication naturally.
A Run kept in recovery wait across the exit is not stopped and not marked (see
[Resuming recovery wait](#resuming-recovery-wait)).
Opening an interrupted conversation and inspecting its record does not resume it.

## After an interrupted shell

On startup, Shellboy pairs adopted tool calls that lack a committed result,
including calls left in an already stopped Turn. `not_started` means the call
was still pending with no saved execution admission. `interrupted` means its
result is uncertain; it does not mean the command had no effects. Saved real
results are preserved. No command is automatically replayed.

Read the previous shutdown record and, when an execution ID is available, use
`shellboy shell get --execution EXECUTION_ID` and
`shellboy shell read --execution EXECUTION_ID` to inspect retained state/output.
Confirm external side effects before requesting another execution. Unapplied
shell-origin attachment deliveries from an interrupted group are cancelled;
already applied attachments and source files are preserved. You can send a new
instruction in the same Thread after restart.

## Distinguish acceptance from completion

```sh
shellboy thread list
shellboy thread get --thread THREAD_ID
shellboy message get --message MESSAGE_ID
shellboy turn get --turn TURN_ID
shellboy run get --run RUN_ID
```

| Observation | What it means | Avoid this confusion |
|---|---|---|
| CLI `ok: true` | The specified acceptance or query succeeded | Does not imply a successful model answer, shell, or indexing job |
| Message `accepted` / `held` | Body saved / saved with execution held | Do not duplicate it with another new send |
| Message `applied` | Included in model input | Answer may not be complete |
| Message `cancelled` | Instruction treated as cancelled | Investigate the cause before deciding the next instruction |
| `assignment: pending` | Run/Turn not assigned yet | Check `message get` rather than guessing IDs |
| Turn `completed` | Normal answer finalized | The Run's background shells may still be active |
| Run `live` | Execution lifetime continues | Includes waiting for owned background work after answering |
| Turn `recovery_wait` | Failure reason saved, awaiting an explicit decision | Time or configuration changes alone do not resume it; an owner stop or restart does not end it |

For a reply-expected request, inspect `message get` and retrieve `reply.node_id` when `reply.state` is `replied`. For a Turn or Run end message use its `end_message_node_id`. Follow `next_cursor` for long bodies. A stopped or Esc-ended Turn may have no end message; do not invent a result. Stopping the recipient Run resolves applied pending duties as `ignored`; `recovery_wait` leaves them pending.

In the TUI, start via F8 `待機 | 条件を観測` and cancel only observation with lowercase w in management or `/cancel-wait`. Esc closes the display and ends the active F8 Wait observation without stopping its target. Ctrl+C interrupts the current Thread instead; see [wait controls](tui.md#cancelling-observation-versus-interrupting-its-target).

Use `shellboy wait` to wait for execution. `timeout` does not mean the target stopped or failed. `satisfied` need not mean target success: inspect the returned snapshot and state. [Delegation](delegation.md) and [CLI reference](cli-reference.md) show JSON and state-dependent branches.

## Follow an explicit recovery retry

`run retry` and `message send --resume-recovery` acknowledge **acceptance, not
execution success**. Keep the returned `run_id` and `turn_id`; do not substitute
the Thread's latest Run/Turn, which can belong to other independent work. Retry
usually reprepares the same Turn, not a new Turn. A model attempt is allocated
later, so acceptance does not promise a new attempt ID or even a provider call.
The CLI response remains machine JSON; no human explanation is mixed into it.

```sh
shellboy run get --run RUN_ID
shellboy run retry --run RUN_ID
# Use only the acknowledgement's turn_id here:
shellboy wait --conditions-json '[{"type":"turn_completed","turn_id":"ACK_TURN_ID"}]' --timeout-ms 30000
shellboy turn get --turn ACK_TURN_ID
# Only if turn get returns end_message_node_id:
shellboy history read --node END_MESSAGE_NODE_ID --limit-bytes 65536
```

Read the wait snapshot's `state` and then saved Turn facts. `satisfied` can mean
`completed`, `failed` or `stopped`; only `completed` establishes normal answer
completion. `recovery_wait` means inspect `context.recovery_reason` (including
its saved code/message), not that retry succeeded. An observer `timeout` or
`interrupted` says nothing about target success and does not stop it. A Turn may
finish while its Run still owns background work; `run_ended` can wait longer
than the answer. Never infer success from a fixed sleep or an empty live preview.

### Recognize another same-reason failure

A repeated failure can have the same Turn ID, state and reason. For a fresh saved
transition, **before retrying**, capture a baseline with the existing wait API:

```sh
shellboy wait --conditions-json '[{"type":"thread_settled","thread_ids":["THREAD_ID"],"states":["completed","recovery_wait","failed","stopped"]}]' --timeout-ms 0
# Save result.settlement_cursor, then issue the explicit retry and keep its Run/Turn IDs.
shellboy run retry --run RUN_ID
shellboy wait --conditions-json '[{"type":"thread_settled","thread_ids":["THREAD_ID"],"states":["completed","recovery_wait","failed","stopped"]}]' --settlement-cursor BASELINE_CURSOR --timeout-ms 30000
```

Keep the conditions unchanged when reusing the cursor. Inspect returned changes,
match their `run_id` and (when present) `turn_id` to the acknowledgement, and read
that exact Turn. A recovery change is saved for each recovery generation, even
if the error repeats. Other independent work is only a wake hint; never call its
answer/failure this retry's result. Continue from the returned cursor when a
change belongs to another target. A `more` response can require further pages.
A terminal Run change may omit `turn_id`; inspect the acknowledged Turn instead
of assuming an answer. This is an observation route, not a new atomic retry
correlation token: concurrent callers can retry the same Turn again.

Without a pre-retry cursor (or another observed boundary), a post-hoc identical
state/reason cannot identify a retry epoch. On `cursor_expired`, take a fresh
snapshot and report that the intervening retry outcome is **unknown**; do not
silently claim that a new baseline proves an earlier attempt. Read retained
facts and explicitly decide the next action. Failure timestamps are facts, not
a reason to sleep or a guaranteed per-retry identity.

### Held input progress is not another model failure

A retry releases at most 128 recoverable held inputs. While more remain, the
Turn can stay in `recovery_wait`; `run get`/the acceptance `recovery_hint` can
include `remaining_held` inside its existing JSON-encoded string (parse that
string; it is not a new nested response object). This can be queue progress **without a new model
attempt**, not a repeated provider failure. An explicit next operation ID may
advance the next unit. Replaying the **same operation ID** returns its saved
acceptance, not a new unit and not the current Turn outcome. Use `operation get`
to resolve ambiguous receipt delivery, and `turn get`/wait for execution facts.
Do not automatically retry or resend input. In particular, a new input with
`--resume-recovery` is still an instruction, not a status query.

## Inspect a held message without resending it

A saved `delivery_status: held` does not say the original body was discarded.
Use the existing message ID to read saved delivery context and then its body:

```sh
shellboy message get --message MESSAGE_ID
shellboy history read --node MESSAGE_ID --limit-bytes 65536
```

`message get` already exposes `context.hold_reason`; it is not a new DTO field.
Inspect that existing field with the saved Run/Turn assignment and timestamps.
`terminal_before_path_admission` is a **held reason**: the assigned Run or Turn
ended before the input was admitted to the selected path. It is not a terminal
receipt state, an answer, proof of consumption or proof that the body was lost.
Saved context reports recorded facts, not the present OS/process state.

`history read` reads the retained node body and its provenance without submitting
another instruction. Follow `next_cursor` with `--cursor` for a paged body. An
unselected input can remain saved and readable without appearing on the current
recipient path or a rewind backup branch. A missing/unavailable body must be
reported as such; never reconstruct it from a guess. Message identity, path
membership and body availability are separate facts.

Stop/startup/drained shutdown can record this hold reason before a rewind.
Observing it after rewind does not establish rewind caused deletion. The private
incident's root cause remains unknown; the source and synthetic fixture do not
prove that its actual four inputs were retained or lost. The recipient TUI queue
can show held reasons/body excerpts, but this is not a new sender push notice.

An explicit human resume can admit eligible saved unadmitted input before its
new instruction, in bounded units. Retyping the old input under a fresh message
ID can therefore duplicate instructions when the original is admitted too.
Inspect saved facts first. These read commands neither repair nor resend, and
this guidance creates no automatic recovery, retry, sender event or new Run.
Do not infer automatic recovery for unrelated independent model sends or for
already-admitted history removed by rewind.

## Automatic retries for temporary model communication failures

Temporary communication failures trigger up to eight consecutive additional attempts by default. TUI `一時的なエラーのため再試行中` (retrying a temporary error) is a normal waiting display. Ctrl+C or stopping the Run cancels the wait. Exhausting the budget enters recovery wait with the latest error and count. Successful final-response adoption resets consecutive failures; this is not an eight-retry cap over an entire long conversation/tool loop.

Eligible failures include HTTP 429 and 5xx, temporary connection failures, disconnects, EOFs, and receive-idle timeouts. Conversations also retry a strictly recognized untyped Responses SSE error with code 429 or 500-599 before `[DONE]`, even after output. Typed terminals and other 4xx do not qualify for this exception; summaries do not use it. Partial output is saved for inspection, not replayed. Tool calls are not executed before final-response adoption. HTTP error bodies are distinct from model output.

If headers for HTTP 429/500/502/503/504 have arrived and reading their error body stalls or disconnects, the saved HTTP status still determines retry eligibility. HTTP 400/401/403 and similar responses do not retry solely because their body retrieval timed out.

Per-connection `response_max_retries = 0` disables automatic retries. `response_retry_max_delay_ms` caps exponential delay (default 60000); a server `Retry-After` has a separate ten-minute automatic-wait ceiling. See [configuration](configuration.md). Retries may duplicate charges when upstream processing already occurred. Failed attempts save the count, delay, and this possibility. Recovery wait after automatic retries does not resume merely with time. Retry-After over 600 seconds is preserved/displayed and enters recovery wait rather than being shortened to 600 seconds and resent.

A 429 whose body reports `usage_limit_reached` with a reset time (including when LiteLLM wraps it in a `litellm.RateLimitError` message) is not retried before that reset when it is later than the automatic retry schedule; the reset time is shown in the recovery reason.

An HTTP 429 also establishes an in-memory wait shared by work using the same
configured connection profile, including conversations, summaries, embeddings,
and model lists. Existing requests are not cancelled; waiting does not create a
new HTTP attempt or silently resend a request. Waiters are admitted FIFO, with
one probe after a cooldown; cancellation releases its place. At most 1,024
waiters per profile are retained, and excess or over-ten-minute waits are
reported as deferred. Separate configured profiles wait independently even if
they share an upstream quota and can each receive 429s. The owner forgets this
in-memory gate on restart. The separate default-on `[recovery]`
`auto_retry_usage_limit` policy uses a still-eligible Run's durable reset to admit
one `run retry`; it does not reconstruct the connection gate. The policy covers an agent Thread's `usage_limit` failure reason with a reported reset in the same way (#737). The policy decides only that retry: a Run waiting for it stays waiting across an owner stop or restart whatever the setting, like every recovery wait ([Resuming recovery wait](#resuming-recovery-wait)).

Partial output includes not only visible body text but reasoning items received via `response.output_item.added`, including encrypted reasoning (`encrypted_content`). Such an item is still recorded as partial output when an eligible failure retries.

Automatic retries can take a long time. If each attempt receives headers and then reaches the default 600-second receive-idle timeout without Retry-After, nine requests including the initial one plus 183 seconds of exponential delays take `600 × 9 + 183 = 5583 seconds` (about 93 minutes). This is not a total communication/processing deadline: reception resets the idle clock and Retry-After changes waits. Adjust `stream_idle_timeout_ms`, `response_max_retries`, or `response_retry_max_delay_ms`, or stop with Ctrl+C. `stream_idle_timeout_ms = 0` disables the idle deadline.

## When saving a submission fails

If saving the initial submission fails, its text remains in the draft. Resolve input-limit or queue-full causes before resending. A canonical DB `save_failed` normally stops new acceptance: do not repeatedly retry in place. The exception is a `save_failed` with `sqlite_primary_code` 13 (disk full), 5 (busy), 6 (locked) or 9 (interrupted) after which Shellboy keeps accepting requests: only that request failed and nothing from it was saved. Free space or let the contending work finish, then resend with the same operation ID. Save any unsaved text visible on screen before exiting; fix storage after stopping/shutdown. After restart, inspect drafts and acceptance that were actually persisted. Restoration of text held only in RAM is not guaranteed. If preparation or API startup fails after acceptance was saved, recover by inspecting the original message/Run/Turn. Creating another message differs from retrying the original Turn.

Draft revisions prevent slow responses from clearing a newer draft. See [TUI controls](tui.md) for `/restore REV` of a failed snapshot.

If the CLI reply was lost, follow the receipt lookup only when `error.details.next_operation.command` is `operation.get`. Pass the supplied `next_operation.args.operation_id` as an argument to `shellboy operation get --operation ID` against the same owner data directory. Do not evaluate the hint as a command or use a known ID alone as a reason to look up a receipt. `request_may_have_been_applied: true` means the outcome is unknown, not that the operation ran or failed.

A lost read (`read_only: true`) may already have run; another read is an explicit fresh observation. For a non-receipted write, do not invent a receipt lookup or replay the write. If there is no typed lookup or the process exited without returning JSON, inspect known Thread/Run state, `status --all`, and saved history as appropriate; do not automatically resend. See [Operation evidence](cli-reference.md#operation-evidence).

For `operation_not_found` / `operation_expired`, compare target get results and saved history. For `operation_conflict`, inspect differences between the existing receipt and the request. None justifies repeating an uncertain side effect under a new ID. For `save_failed`, preserve unsaved input and investigate persistence instead of repeatedly sending new mutations. A refusal confined to one request, as described in [When saving a submission fails](#when-saving-a-submission-fails), is the exception: after addressing the cause, resend it with the same operation ID.

Within the same instance, resending the same operation ID and same request returns the saved result without duplicate acceptance; changed content with the same ID yields `operation_conflict`. After restart, an old ID with a retained result for the same request also returns it without repeating side effects. Without its old record, it yields `operation_expired`. Never unconditionally resend uncertain shell input under a new ID.

Follow `operation get` `targets` to target queries. `downstream` reports a message's current delivery state or compact queued/running/completed/failed state and terminal outcome. Receipt `state=completed` is separate from downstream success. `result_uncertain` or `replay_policy=do_not_reexecute` does not indicate safe reexecution of uncertain effects. Queries themselves do not save receipts; even with the same query ID they observe current state.

Get-result `context.recovery_reason` is structured. Restart interruption with `result_uncertain=true` is not a confirmed failure, and recovery wait is not synonymous with failure. Read saved times/ownership without inferring unrecorded started_at or every state transition. Run/Turn `lifetime_ms` spans creation to termination including waits and is omitted before termination.

## Inspecting the previous shutdown record

After restart, opening a conversation that had background work shows `前回の終了時の記録` (previous shutdown record), with counts of work, response processing, commands, children, and interrupted wait observations. In F6 select that record and Enter for IDs/reasons or O for saved source. Entries labeled `前回の保存記録 | コマンド` (previous saved commands), `子の作業` (child work), and `前回の待機観測は中断済み` (previous wait observation interrupted) lead to individual targets. Use get commands or F8 for their current saved Run/Turn/shell state.

The shutdown record is a snapshot before stopping begins. Distinguish `予定した状態` (intended state) from actual cleanup outcome; uncertain external side effects remain uncertain. Ctrl+Q closes only the terminal client; it does not shut down the owner or create an owner shutdown record. An owner shutdown record describes intended cleanup, not confirmed external outcomes. Restart does not automatically rerun previous work: inspect saved targets, answers, and unapplied requests before choosing an action.

## Resuming recovery wait

The TUI preserves the cause and unapplied instructions below the conversation; other queries or configuration changes do not erase them. `/retry` retries current recovery wait with the same content; ordinary input sends a new instruction to resume. `/stop` or Ctrl+C stops current-conversation work. F8 Run/Turn details and retry/stop forms default to current work, never a Run ID inherited from an old management result.

Recovery wait is time awaiting human action, not continued model processing. An unknown failure stage is shown as unrecorded. Confirmed tool results are reused, but inspect details rather than interpreting that as a guarantee against reexecution of every uncertain side effect.

A recovery wait survives an owner stop, a crash and the next startup (#767). A live Run whose open Turn is in `recovery_wait`, with no interrupt requested, keeps its state, its saved reason and its accepted messages, and `run retry` resumes it after the restart as before. The shutdown record names only the work of that Run that did end (such as a background command), never the Run, its Turn or its messages, and the Thread list does not mark it `[exit]`. A kept wait does not prove that the last action did not happen: a retry can make the model or the agent do an external action again, exactly as a retry without a restart can. Core itself repeats nothing. A Run that was stopping, a Turn with a requested interrupt, and a Turn that was still running are stopped at restart.

1. Read recovery reasons/hints in `turn get` / `run get` / `thread get`.
2. Resolve the cause: fix a referenced file, check connection/model, or reclaim capacity.
3. Explicitly retry the recovery Turn in the same live Run.

```sh
shellboy run retry --run RUN_ID
```

Large held-input queues recover in ordered units of at most 128 receipts, not
by rejecting the queue. While older input remains, the Turn stays in
`recovery_wait`; `run get` / `run retry`'s `recovery_hint` and `thread get`'s
`recovery_reason` include `remaining_held`, which counts only inputs the next
retry can release. Repeat an explicit retry with a new
operation ID to advance the next unit. Replaying the same operation ID returns
its saved result and does not release another unit. New human input follows the
older held input; no remaining instructions are silently dropped. The final
unit lets the Turn resume normal preparation. Unknown-admission receipts still
require inspection rather than guessed delivery.

If a provider rejects an attachment, inspect `shellboy attachment list --thread
THREAD_ID`, then exclude the specific attachment before retrying:

```sh
shellboy attachment remove --thread THREAD_ID --attachment ATTACHMENT_ID
shellboy run retry --run RUN_ID
```

The TUI equivalents are `/attachments`, `/detach ATTACHMENT_ID`, and `/retry`.
In 0.6.1, retry also recovers a conversation stuck with `source is outside the
selected path` after a removed attachment's source was compacted; no migration
or manual data repair is required.
Exclusion does not delete the file; the model receives an exclusion notice
instead of its contents. Confirm the Thread, attachment, and recovery-wait Run
before acting. If removal is unavailable, an external file can instead be
moved or renamed by its owner so that the saved absolute path is unavailable;
the retry sends an unavailable notice. Do not move a managed or shared file
without checking its impact. Restoring the original path can cause later sends
to include it again and repeat the rejection. Neither workaround proves the
provider accepts other attachments.

An external human CLI or the direct owning parent decides recovery. Merely being an ancestor model or an independent chat does not confer the same authority. An ordinary parent message is not a retry. A human's new instruction can explicitly resume the same recovery Turn, but the command above clearly retries the original Turn after its cause is fixed.

`run retry` does not revive a terminal Run. After a stop, or a restart that stopped the Run, send a new instruction to create a new Run/Turn; a recovery wait kept across a restart is not terminal and can be retried. Restart never stops an old PID or automatically repeats shell side effects. Previously uncertain state becomes history/restart context.

For conversations that received HTTP 400 because histories mixed endpoint-specific item IDs, update, restart the owner, then `/retry` the recovery wait (it survives the restart) or send a new request in the same conversation. Saved history passes through new conversion on send, removing only endpoint-specific message/function_call IDs. Source remains intact; this does not guarantee resolution of other provider constraints such as reasoning items.

Explicit context-capacity overflow triggers automatic compaction and up to two retry stages. Communication failures are not guessed to be context overflow. Failure-driven reduction follows the consecutive retry budget as described below. For manual `/compact`, see [history and search](history-and-search.md).

## Interrupting and quitting

| Action | Meaning |
|---|---|
| TUI Esc, with no popup/completion/selection | Interrupt only the observed Turn; foreground shell moves to background; owned background work continues |
| TUI Ctrl+C | Request stopping the current Run, including owned background work |
| `shellboy run stop --run RUN_ID` | Accept stopping the specified Run and its owned shells |
| `shellboy shell stop --execution EXECUTION_ID` | Request stopping that shell |
| Ctrl+C during external CLI wait | Disconnect observation; target Run/shell continues |
| TUI Ctrl+Q or `/quit` | Drain client saves and close this client; owner work continues |
| `shellboy shutdown --data-dir DIR` | Request shutdown of that owner and its owned work; acknowledgment is not proof that cleanup finished |

Successful stop acceptance does not prove all PIDs were reaped. Wait for Run termination and inspect state when needed. Any caller may stop any Run; stopping a Run also stops only its own foreground and background shells. Check the Run ID first, because stopping another conversation's Run interrupts it. The operation receipt records the calling Origin.

After normal-shutdown grace expires, the TUI offers continued waiting or force quit. W/Enter waits for the same shutdown. F then Y explicitly forces exit; N/Esc cancels force confirmation. Force quit can leave unsaved client edits; it does not request owner shutdown.

If `shellboy run get --run RUN_ID` (or the Run's item in `shellboy status`) reports `stop_settlement_failure`, stop was not confirmed. For `storage`, inspect free space and permissions on the data directory. For `invariant`, record the Run ID and inspect owner diagnostics before trying again. Once the cause is addressed, if the same Run is still `stopping`, explicitly request its stop again and check `run get` for settlement. Do not replay the Run's input or infer its external effects from the stop receipt. A successful settlement clears the field.

If the owner cannot even save the stop failure, it stops new acceptance and drains owned work. The absence of a saved failure is not proof of settlement. Do not delete DB/lock files to force startup. Investigate storage and reconcile the Run after the owner is available. Other canonical DB persistence failures still stop new acceptance rather than continuing as display-only errors.

## Retention and collection

```sh
shellboy storage status
shellboy storage collect --category raw
shellboy storage collect --category managed-images
```

`collect` follows configured retention and reference protection; it does not unconditionally erase an entire category. Categories are `all` / `raw` / `managed-images` / `history` / `index`, default `all`. Read its result and `storage status` for reclaimed/protected amounts.

| Kind | Default handling |
|---|---|
| Conversation, answers, reasoning, summaries | No automatic expiry deletion |
| Shell pipe source | Terminal shells: seven days / total 1GiB; live work and pins protected |
| Managed files (including clipboard images and uploaded files) | Seven days / total 256MiB (`retention.clipboard_days`, `clipboard_bytes`); active selections, send pins, and saved drafts take precedence. Use `--category managed-images` for this shared category. |
| Terminal operation receipts | Eligible after 24 hours from creation or under receipt-budget pressure. Pending and unapplied references remain protected. After outcome collection, the ID/hash metadata still prevents reexecution. |
| External files/images | Path references; Shellboy GC never deletes external originals |
| Deleted-Thread history bodies | Reachability GC reclaims bodies no longer needed by live forks, summary sources, and similar references |

Preview impact before deleting a Thread. Preview starts neither deletion nor GC.

```sh
shellboy thread delete-preview --thread THREAD_ID
# Include descendants in the deletion target
shellboy thread delete-preview --thread THREAD_ID --descendants
```

`deletable_now` means selected targets have no live/stopping Run. Inspect blocking Runs, descendant counts, attachment references, direct sharing with other Threads, and direct sources of completed replacements. These counts are neither whole-GC reachability nor physical file counts. `reclaimable_bytes=null` with a reason means capacity is unestimated. Sharing or child Threads alone do not prohibit deletion. State may change after preview, so actual delete checks again within its transaction.

If blocked, stop the blocking Run and confirm its termination before deleting:

```sh
shellboy thread delete --thread THREAD_ID
```

`--descendants` also targets lineage children; verify the scope first. Shared fork paths and necessary provenance remain; tombstones retain reasons after collection. Dedicated bodies of deleted Threads are not guaranteed to remain readable forever.

## Releasing originals of summaries and spills

Compaction keeps originals by design. To release originals for one idle Thread, preview first:

```sh
shellboy thread prune --thread THREAD_ID --before NODE_ID --dry-run
```

Omit `--before` to include all eligible adopted replacements. Review the exact `source_node_ids`, their time span, and the logical original-payload bytes. Read the listed originals or ask a Thread to extract useful knowledge into your project's Docs source before confirming. Shared or protected restore units are skipped. If qualification exceeds its bound, pick an earlier boundary and preview again.

From an external owner client, confirm the same Thread and cut only when ready:

```sh
shellboy thread prune --thread THREAD_ID --before NODE_ID --confirm PREVIEW_MARKER
```

A `preview_stale` refusal means nothing was released; review a new preview. If the confirm reply is lost or the outcome is uncertain, follow the typed recovery instructions and check the original receipt with `shellboy operation get --operation OPERATION_ID`. Do not re-preview and resend to resolve an uncertain outcome. Successful release permanently removes original read/search and history-scoped RAG access, including restore and fork/rewind points into that range. Summaries and spill placeholders remain, but a released spill's original is no longer retrievable. The existing history GC reclaims the payload; optionally run `shellboy storage collect --category history` to observe reclamation. Prune retains paid vectors. Removing an entire eligible index space is a separate, explicit `index remove --space SPACE_ID` preview and confirmation. GC makes pages reusable; physical shrink is separate offline `storage vacuum`.

## Reading capacity figures

Key `storage status` fields:

| Value | Meaning |
|---|---|
| `logical_live_bytes` | Logical body/raw/index/managed-image usage; basis for capacity control |
| `db_bytes` / `wal_bytes` | Actual file sizes |
| `managed_bytes` / `log_bytes` | Physical managed-file/log sizes |
| `filesystem_free_bytes` | Filesystem free capacity, when available |
| `disk_free_min_bytes` / `disk_free_state` | `limits.disk_free_min_bytes` and where `filesystem_free_bytes` stands against it: `ok`, `warning` (below twice the minimum), `held` (below the minimum; new work is held), or `unknown` (the filesystem reported no free space; nothing is held and `filesystem_free_bytes` is omitted) |
| `reclaimable_bytes` | Lower bound on reclaimable capacity, not an exact estimate over all GC categories |

Default logical warning is 40GiB and maximum 50GiB. At the maximum, conversations are not automatically deleted: new work is rejected with `storage_limit` or enters recovery wait. Distinguish a body already accepted/saved from an operation rejected before acceptance. Stop, shutdown records, and GC remain allowed. Going below the limit after collection still requires explicit retry of a recovery Turn.

**Low disk space.** The proactive gate also holds new work when the volume that holds the data directory (a symlinked data directory is resolved to its target volume) has less than `limits.disk_free_min_bytes` free (default 5GiB). It is read from the OS on every check, so there is no stale value: held work resumes after you free space and explicitly retry (`run retry`, or the TUI retry), with no other step. The error is `storage_limit` with `details.reason` of `disk_free_low` (and `filesystem_free_bytes`, `disk_free_min_bytes`); the logical limit has `details.reason` of `logical_limit`. When both apply the logical limit is reported. Below twice the minimum nothing is held, but `storage status` shows `disk_free_state: warning`, and the TUI storage view (F8, which shows the `storage status` result) shows the same state. If the filesystem cannot report free space, nothing is held and `storage status` shows `unknown`. Stop, shutdown records, observation, GC and `storage collect` stay available while held. Automatic indexing is held too, but unlike the logical limit a low-disk hold saves no index pause and discards no queued work: claimed inputs are released and the queue is claimed again by itself once space returns (the worker re-checks every 30 seconds and on any wake), with no explicit index retry. An int8 conversion (`index shrink`) respects the same minimum: it is refused as `low_disk` when it would leave less than the minimum free, and a conversion that meets a short disk fails alone (no pause, partial candidate given back) and resumes with an explicit `index shrink`. Removing a retained index (`index remove`) frees space for reuse inside the database file and only `storage vacuum` shrinks the file; that is a person's decision, never a model's. While it waits, `storage status` shows `disk_free_state: held`; `index status` shows no pause because there is none. Collecting returns space to the database file, not to the OS; to get free bytes back, remove files outside Shellboy (or prune Threads, then `storage vacuum` once the volume has the space VACUUM needs) or lower `limits.disk_free_min_bytes` on a small disk. Limit: only new work is held. Commands already running in a model's shell keep writing, and a command the model starts after a free-space check can still write; they are not stopped.

**SQLite storage failures.** An actual SQLite `SQLITE_FULL` is distinct from the low-space gate. Free space on the data volume. For `SQLITE_BUSY` or `SQLITE_LOCKED`, let the contending work finish. `SQLITE_INTERRUPT` means a cancelled observation only when that observation caused the interruption; otherwise it is a failed operation. A failed schedule refresh does not remove the schedule or stop the owner when the failure is confined to that read. The next existing schedule trigger can refresh it; there is no new retry timer. A failed receipt collection pass runs again when the next Run ends. If a write may have taken effect but its outcome could not be saved, or if transaction cleanup failed, the owner stops. Inspect the saved operation or Run after restart before repeating anything. Startup or shutdown failures still prevent a ready or clean result.

Reclaiming SQLite bodies need not immediately shrink DB files. Reusable pages differ from OS free capacity. No automatic VACUUM runs; to shrink the file, use the explicit command below. Avoid copying/deleting DB/WAL/SHM separately while running; for backups shut down normally and handle the saved data as a whole.

### Shrinking the database file (explicit VACUUM)

After `thread prune` and the history GC (`shellboy storage collect --category history`) free pages inside `shellboy.db`, the file keeps its size. To return that space to the OS, stop Shellboy (the owner) and run, from a shell outside it:

```
shellboy --data-dir DIR storage vacuum --dry-run
shellboy --data-dir DIR storage vacuum
```

Nothing runs it automatically and there is no incremental or auto vacuum. It is refused (`invalid_state`) while any owner holds the data directory, so a model running inside Shellboy cannot run it; ask the user.

The preview (and the start of a real run) reports SQLite facts, not estimates: `reclaimable_bytes` is `freelist_count x page_size`, a guaranteed lower bound (VACUUM also repacks partly empty pages, so the file can shrink by more); `db_file_bytes` and `wal_bytes` are the current file sizes. The space VACUUM needs, `required_free_bytes`, is the sum of three parts, with `live_bytes = (page_count - freelist_count) x page_size`: `required_temp_bytes` = `live_bytes` (SQLite's temporary copy, placed in `DIR/tmp`; if that directory is on another device it is checked there separately), `required_wal_bytes` = `32 + live_pages x (page_size + 24)` (VACUUM writes every live page back through the WAL as one frame with a 24-byte header, plus the 32-byte WAL header), and `shm_bytes` (the current size of the `-shm` index file). This is an upper bound derived from how SQLite works, not a measurement of a particular run. If `filesystem_free_bytes` is smaller, the real run fails with `storage_limit` before touching the database.

A real run checkpoints the WAL (TRUNCATE) first and refuses (`invalid_state`, nothing changed) if another process, such as a running `shellboy request inspect` or a RAG history read, holds a read transaction on the database; then it runs VACUUM, checkpoints again, verifies `quick_check`, and reports `db_file_bytes_before`, `db_file_bytes_after` and `bytes_freed`. VACUUM is atomic: if it fails or the process is killed, SQLite restores the previous database; leftover files in `DIR/tmp` are temporary. If a reader appears during VACUUM so the WAL cannot be truncated afterwards, the command fails with `invalid_state` (database consistent, file not yet shrunk) instead of reporting success. Large databases take time and the owner cannot start meanwhile. Only the conversation DB `shellboy.db` is vacuumed; the standalone RAG store is a separate file that this command does not touch.

VACUUM rewrites the file in place, so its device/inode stays the same and history search references that bind the database file identity remain valid; if a platform changes the identity, those references are conservatively invalidated and a new search is needed. Nothing else is invalidated: VACUUM does not change node IDs, versions or content.

RAM body/layout/history/Base64-image cache budgets differ from storage retention. Zero caches do not delete conversations or impose a whole-application RSS cap including in-flight working memory. See [configuration](configuration.md) for each budget.

Even when logical capacity stops new indexing, semantic searches of existing indexes remain available. Query embedding may cost money; search alone neither resumes indexing nor backfills old data. Physical disk exhaustion and operation receipt-budget rejection have separate recovery procedures.

## Typed failures and next actions

Read the returned `code` and `hint`; use the saved failure and its details to
choose the next action rather than guessing from provider or operating-system prose.

| Evidence | Next action |
|---|---|
| Transport cause `dns` | Check the configured endpoint hostname and its DNS resolution. |
| Transport cause `proxy_connect` with status `407` | Check [proxy authentication](configuration.md#https-proxies-and-exclusions), not the model API key. |
| Credential write refused with `invalid_argument` and a configured `Authorization` header | Keep the credential where it is, or remove that header before switching to a stored key. See [credential setup](configuration.md#store-a-key-and-check-a-connection). |
| A confirmed configuration write reports `restart_required: true` | The flag does not identify the startup process. Follow the receipt hint. If reading individual changes, use `startup_consumer` only on rows with `restart_required: true`: reopen the TUI for `tui`, or restart the owner for `owner`. If the write outcome is unknown, inspect the saved setting before writing again. |
| Replacing an existing configuration file on Windows fails with `io_failed` | The error can include the original `details.win32_error` number and, for a recognized code, `details.win32_error_name`. For `file_in_use`, close programs using the file before trying again. For `replace_interrupted`, follow the recovery hint: move `details.recovery_file` to `details.config_path` and then restart the owner. Do not discard the recovery file; it may contain the only copy of the new contents. |
| Known refusal versus lost mutation reply | For a confirmed refusal, address its hint and edit the retained draft if needed. If the reply was lost, follow only `error.details.next_operation` with command `operation.get`: pass its `args.operation_id` to `shellboy operation get --operation ID` against the same owner data directory. Without that typed lookup, inspect the target without replaying the write. A known ID does not imply a receipt, and a missing receipt does not prove nothing ran. |
| Turn in `recovery_wait` after a context-limit failure | Preview without changing the conversation using the [read-only compaction forecast](cli-reference.md#compaction-forecast-compact---dry-run). To act, explicitly use `/compact-max` only when the saved recovery facts report `maximum_reduction_available: true`, or use `/edit` to revise the input. See [input size and range editing](history-and-search.md#input-size-and-range-editing). |

## Common problems

| Symptom / code | Check and response |
|---|---|
| `shellboy` not found | Build/install location and PATH ([installation](configuration.md)) |
| `app_not_running` | Check the data directory first. Start the intended owner with `serve`, or relaunch the TUI; an ordinary CLI request never autostarts the owner |
| Duplicate-start lock error | Use the owner already managing that data directory; explicitly choose another directory for a separate environment |
| `config_invalid` / missing credentials | Reported key, connection profile, API root, environment variable name; restart to read edited TOML |
| API balance/authentication/model error | Read saved provider reason and choose an available connection; no automatic other-provider fallback |
| `thread_not_found` / `target_unavailable` | Target ID, data directory, deletion/collection state |
| `invalid_state` | Inspect the current state; a terminal Run cannot be retried. |
| `self_wait` | A model cannot wait on its invoking Run, Turn, or shell, or include its authenticated caller Thread in `thread_settled`, even alongside other Threads. Indirect dependency cycles are not detected. |
| `operation_conflict` / `operation_expired` | Do not change content under one ID; query old work and never blindly resend uncertain effects |
| `cursor_expired` / `cursor_encoding_mismatch` | Restart list/body retrieval without cursor; do not reuse for another target/encoding |
| `output_expired` | For a cursor evicted by rotation, read without the cursor to recover the retained window. For missing bytes, inspect saved quotes/answers; never invent source |
| `input_limit` | Reported body/attachment/frame limit and target; no silent truncation |
| `reply_limit` | Target Thread already has 16 pending reply duties (`details.limit`, `details.current_count`); your own unanswered human questions count toward your Thread's limit. Withdraw requests you sent with `message cancel`, or wait for a reply; never reply to your own question |
| `storage_limit` | Inspect usage, reclaim according to retention or revise configuration, explicitly retry |
| `details.failure_kind: provider_policy` in the saved recovery reason | The provider filtered the response or refused the request. Core does not automatically resend or replace attachments. Review the saved reason before deciding whether to resume. |
| `save_failed` / `io_failed` | Free space, permissions, destination/reference state; distinguish unsaved input from saved acceptance |
| Search unavailable / few results | Embedding settings, selected space, index status; explicitly choose historical backfill |
| Model will not create a subagent | Give a real Agent Guide path to read; natural-language phrasing alone does not guarantee tool use |
| Enter conflicts with IME confirmation | Change send_key/newline_keys and restart; terminal preedit notification is not guaranteed |

Reports should include operation, target state, code, and conditions with secrets removed. Never share API keys, origin tokens, environment dumps, or full real conversations in logs. [CLI reference](cli-reference.md) lists fixed codes and JSON format.

## Diagnostic logs

Normal diagnostic logs are `logs/shellboy.log` in the data directory, with rotation. macOS default: `~/Library/Application Support/shellboy/data/logs/shellboy.log`. They record event names, timestamps, and target IDs for startup/shutdown and DB/model/shell failures, not continuous conversation bodies, API credentials, or complete error bodies.

Windows default: `%LOCALAPPDATA%\shellboy\data\logs\shellboy.log`. With a custom location, inspect that data directory. Model `model_failure` records fixed classification and `attempt_id`. `model_stream_difference` diagnoses streamed/final differences; alone it means neither failure nor recovery wait. Correlate Thread/Run/Turn/attempt IDs, then use `/received` in the same Thread for saved source/final response. Source contains conversation/tool arguments; do not share it externally unchanged.

TUI `message_send` traces individual submissions using `send.draft_id` / `revision` / `operation_id`. `queued` means the frontend took the request, `processing` means send processing began, `saved` means persistence succeeded, and `failed` includes owner admission refusals and does not identify the cause by itself. Check the TUI error for the refusal reason. Older releases, including v0.15.0 and v0.16.0, used `queue_full` for a full TUI send-preparation queue. Link saved `message_id` and Thread ID to history. `operation_id` also works in existing operation queries.

If `送信受付中` (accepting submission) persists, inspect the last stage: only `queued` precedes processing, `processing` precedes confirmed save, and `saved` without screen progress points toward notification/history-fetch/rendering investigation. `queued` does not record Enter or a rendered frame; `saved` does not prove visible reflection. Logging is best effort through the existing bounded asynchronous writer: disabled settings, capacity, or crashes may omit records. Absence alone proves neither nonacceptance nor cause. Body/attachment paths are not additionally logged.

Fatal aborts such as stack overflow bypass normal shutdown and may leave no cause text in the file. Terminal stderr, crash time, screen, and preceding actions also help investigation. Missing normal shutdown alone does not identify the cause.

### When operation receipt capacity rejects a request

A mutation rejected with `storage_limit` and receipt-budget guidance was not accepted. `shellboy status`, `storage status`, and `operation get --operation ID` observe capacity/saved work without creating a new receipt. Get/list/search/preview reread even under one ID rather than accumulating results. Repeated semantic query embedding may cost money. Wait retains a receipt because it saves Turn wait state.

The original mutation ID, identical request, and valid same caller can retrieve a retained result. Terminal results become collectible by internal maintenance 24 hours after created_at or under budget pressure. Pending and references from unapplied messages/attachments/compaction remain protected. After outcome collection, ID/hash metadata remains: resending that ID yields `operation_expired` without reexecuting changes. Inspect `result_expired` / `replay_policy`, target state, and history; never blindly repeat effects under a new ID. This does not bypass authentication for an expired Origin.

`run stop` / `shell stop` can use fixed headroom beyond the normal 256MiB. Inspect `control_headroom_bytes` / `control_limit_bytes` / `control_available_bytes`. If stop itself exhausts headroom, new IDs are rejected; TUI Ctrl+C and `/stop` remain receipt-free. Available bytes never guarantee acceptance of an arbitrary next request.

Expired-ID metadata counts against the same budget. If extreme mutation volume or protected entries fill it, end work normally and explicitly restart the owner to reclaim old terminal entries. Internal GC continues while preserving uncertainty for old pending work and protected references. No automatic restart or unauthorized pending deletion occurs. The 8MiB-per-outcome / normal-256MiB budgets are logical, not SQLite physical-size caps.

GC `managed_deleted` / `managed_failures` contain at most 128 details each. `managed_deleted_count` / `managed_failure_count` are real totals; `managed_details_truncated` indicates omitted details, not skipped collection work.

### Text received before failure

Text streamed on screen remains readable on recovery wait when saved source exists, labeled `途中で切れた応答（保存済み・会話には含めない）` (interrupted response, saved but excluded from conversation). `/received` reaches older failures and successful-response stream differences; Enter opens saved source. Attention color applies only during the original Turn's recovery wait, then becomes a normal notification after recovery/stop. Request excerpts and timestamps identify records. See [receive records](tui.md#reading-saved-receive-records) for paging. Preserving provisional text differs from adopting it into model retry input.

### Shutdown grace and Unix execution identity

On an explicit owner shutdown, wait for the owner process to exit before doing maintenance. Forcing the owner to exit while it is saving or stopping work can leave external effects uncertain. Unix stop checks owned-process records, but PGID inspection and signal delivery cannot atomically exclude OS ID reuse between them.

Processes detached outside the owned group with `setsid` or similar can survive stop. Complete cleanup is also not guaranteed for `nohup` use that detaches beyond ownership tracking. Shellboy does not track or maintain self-daemonized work across restarts.

## When HTTP reception stalls

After at least thirty seconds without observed reception for the same model request, conversation activity adds receiving-wait or elapsed-since-last-reception information. Receive notifications occur at most once per second, introducing less than a second of display difference. This does not assert that generation/reasoning stopped. Ctrl+C or `run stop` can stop it.

Responses use separate per-connection `response_header_timeout_ms` and `stream_idle_timeout_ms` deadlines. The first bounds waiting for response headers; after headers arrive, only the stream idle deadline applies to silent reception. Summary requests share these separate deadlines but remain outside conversation retry policy. At a conversation timeout, received text is preserved and retry/partial-output settings choose early large-input reduction, ordinary retry or recovery wait. Inspect the saved transport phase, elapsed milliseconds and configuration key. `stream_idle_timeout_ms` defaults to 600000; raise it for models with long post-header silence or use 0 to disable that idle deadline. It does not disable the header deadline. The fixed thirty-second connection deadline and manual cancellation remain. Unknown failures are not automatically resent. A before-body connection failure follows normal retry policy. The header deadline includes upload time. Eligible repeated failures use the same finite retry budget; reduction does not add a separate request allowance. Source consumption is not proof of peer delivery.

Embeddings, semantic search, and RAG use per-connection `request_timeout_ms` (default 60000, minimum 1000) as the total request deadline. Model lists use its minimum with 20000ms. Index-worker timeout follows existing bounded retries; repeated failures pause the space. Read the status reason, repair connection/settings, then explicitly retry. Owner changes require restart. Search CLI disconnection or owner shutdown also cancels remaining search HTTP requests.

## Investigating incomplete EOF

`EOF before response.completed` means Shellboy had not recognized a completed event when the HTTP body ended. This wording alone does not prove the API never sent one.

EOF failures save diagnostic fields in their reasons. These fields include `received_bytes`, `parsed_events` (parsed JSON count), `completed_items`, `done_markers`, `pending_line_bytes` / `pending_data_bytes` (unfinished tail), and fixed-category `last_event`. Inspect the same Turn/attempt reason through `/received` source and share these diagnostic values rather than the full body. Normal `model_failure` logs still contain classification and attempt ID, not automatic complete error bodies.

`last_event=untyped` means JSON lacked a string type; `done_markers` counts `[DONE]` markers. Neither proves a completed response. Nonzero bytes with zero parsed events can mean comments only, so avoid inferring a cause. Events lacking their final blank line remain incomplete and are not automatically committed as answers or tool execution.

## Failure-driven reduction (#50)

There is no pre-POST size policy or token estimate. With
`auto_trim_on_disconnect=true`, a first eligible transport/header/5xx failure
retries unchanged; from the second consecutive failure it attempts API-free
maximum safe omission. 429 and stream-idle reception timeouts retry without
that trigger. Explicit context-limit errors immediately reduce, with the
existing latest-spill/summary stage as a last resort on another overflow.
Every resend counts against response_max_retries (default eight), even after
reduction; zero disables automatic resends. Transient failures with no safe
candidates retry unchanged. Explicit overflow never resends unchanged input:
if maximum omission has no target, the final spill/summary stage is tried
immediately; absent/rejected/exhausted reduction enters recovery without a resend.
Successful responses reset the consecutive budget, so a long Turn can reduce
again after growing. Partial-output opt-out, stop and Retry-After safety remain.

When maximum omission is planned during a live Turn, every user message in that
Turn is retained verbatim as an anchor, including instructions delivered after
the initial request. Omissible work between those messages can still be
replaced by one notice; the request and later user messages are not silently
removed. This is separate from whether an interrupted request is retried.

While the model's latest response asked for a tool (the tool loop is still
open), Shellboy does not omit or spill earlier tool results: signed thinking is
bound to the exact history before it. In that state an explicit overflow
summarizes the active Turn instead (all its tool rounds become one summary, the
latest round as text, user instructions kept in the summary), else the earlier
Turns. The selected path after an active-Turn summary is
`[earlier Turns][request][summary]`. The omission after transient failures waits
and the failure retries
unchanged. If the provider still rejects replayed thinking as bound to a
different conversation, Shellboy resends once without earlier reasoning and
records it on the failed attempt.

Recovery shows the saved failure, retry count, last-failure time and transport
stage, plus protected request/latest-tool character/byte counts, known attachment
sizes and available actions in error details. Unknown sizes remain null. These
are facts, not a cause diagnosis or ranked recommendation. /compact-max needs
safe reducible context; /detach requires attachments; /restore requires an
omission marker. /retry, /edit, /model (selection) and /stop retain their existing
semantics. Inspect the facts in F8 if the minimal recovery line is clipped.
Settings reload still requires owner restart and is outside this change.

## When an interrupted tool group cannot be reconciled

Startup normally supplies missing interrupted tool results without rerunning
commands. If its saved source bindings or selected history are inconsistent,
Shellboy leaves that group unresolved and blocks that conversation locally
before contacting the model. Other conversations and the owner remain available.
Repeated restart does not repair missing or contradictory records.

Inspect the saved interruption/history records first. Continue from a known
complete point **before** the incomplete tool group with
`shellboy thread fork --thread THREAD --node EARLIER_NODE`, or remove the affected
conversation explicitly with `shellboy thread delete --thread THREAD`. A fork
inside an incomplete group is rejected; it cannot invent the missing results.
Files and external command effects are not rolled back by either operation.
Use `shellboy docs get --id shellboy/history-and-search` for history inspection
and fork boundaries.

A Thread whose saved cursor disagrees with its path cannot receive an
interruption snapshot. Startup records its Thread ID and a fixed reason in
diagnostics without logging its content, and continues with healthy conversations.
Actual database/I/O failures still stop startup instead of being treated as a
recoverable conversation defect.

Per-conversation isolation does not bypass database integrity checks. For example,
invalid JSON syntax in `turn.recovery_reason_json` violates its database CHECK.
Ordinary unclean startup detects it if the row is in a marked unit. A full-scan
exception or `shellboy storage check` can detect it outside the marked units.
Clean startup does not scan for this damage. Preserve the database
and inspect any reported storage/integrity failure; do not treat corruption as a
successfully isolated conversation defect.

## Manual database integrity check

Stop the owner and preserve the original data directory. Copy the entire
stopped directory, including the SQLite sidecars and managed files, to another
volume with enough free space. Run `shellboy --data-dir COPY storage check`
against the copy only, with the matching configuration. Do not run it on the
original. The command takes the copy's owner lock and runs SQLite `integrity_check`
and `foreign_key_check` without creating or migrating a database. It opens
SQLite read-write, so SQLite may recover WAL state even though the checks use
`query_only`.
Normal startup checks foreign keys after migrations. After an ordinary unclean
stop it checks the recently modified units, not the whole database. Unknown
recovery metadata, unclean upgrades or VACUUM, and corruption evidence retain
the whole `quick_check`, which does not verify full index/table agreement.
A successful check does not prove that every application-level invariant holds.

## End only a CLI Wait

Disconnect your own Wait, or use
`shellboy operation cancel --operation WAIT_OPERATION_ID` against the same owner
if you have the exact active Wait operation ID. This ends observation, not the
Run, Turn, or shell. Use the original target ID and an exact read to see its
current state; cancellation acceptance alone does not prove settlement.

## Find a saved submission without sending it again

Use `shellboy draft list --thread THREAD_ID` to find restorable inputs, or
`shellboy draft list --thread THREAD_ID --kind submitted` to trace a saved
submission to its message and operation. Neither restores or sends a draft.
Use `operation get --operation OPERATION_ID` to inspect an uncertain acceptance
before deciding whether to submit again.
