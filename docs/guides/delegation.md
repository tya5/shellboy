# Delegation and coordination

[Guide index](README.md) · [Agent Guide](agent-guide.md) · [CLI reference](cli-reference.md)

A child agent works in a child Thread, which runs independently of the parent Thread. The Thread hierarchy organizes history and settings, not
execution ownership. A Run owns shells only. Child work does not keep a parent Run alive, and stopping/retrying a
parent never stops/replays another Thread's Run. Application shutdown still stops every live Run independently.

## Identity and operations

Model shells inherit an authenticated Origin identifying the actual sender; do not copy or display its token.
External CLI calls have no implicit model Thread: select `--thread` and `--data-dir` explicitly where needed.
Thread parentage confers no additional authority. Shellboy assumes personal use; stop/retry/write operations are not
a host security boundary. Act only on work you were asked to handle, checking the exact ID first.

## Creating a child and sending a request

This example runs in the parent model's Bash shell. Replace `CHILD_THREAD_ID` and similar placeholders with actual IDs from each returned JSON. Check `ok` and result/error after each command; do not mechanically continue after a failure.

```bash
shellboy thread create --parent-thread "$SHELLBOY_THREAD_ID"
# Retain result.thread_id
shellboy message ask --thread CHILD_THREAD_ID --text 'Task: read-only audit of the parser. Make no changes. Return definite defects, supporting evidence, and the scope verified.'
# Retain result.message_id / assignment / run_id / turn_id
shellboy message get --message MESSAGE_ID
```

Use `shellboy message get --message MESSAGE_ID` to inspect the saved sender;
`history read --node MESSAGE_ID --limit-bytes 65536` / `history list` expose the same `provenance.sender`.
A verified model sender has originating instance/Thread/Run/Turn/execution IDs,
not merely the receiving Run's starter. A `label` is self-asserted and grants no
authority; `external_cli` does not prove human input, and legacy missing evidence
stays `unknown`. With `message send` or `message ask` across data directories, use `--sender-label` to
name yourself: Origin is stripped and the receiver sees an external CLI plus
that unverified name. Replies to a named duty use the saved addressee as the
display name, not a label chosen by the reply caller. Replies from an
authenticated Thread retain its Origin. Answers to human duties are still
recorded as human, including answers through the CLI.

Creation, sending, and retrieving the reply are separate steps. Distinguish create's `result.thread_id` as `CHILD_THREAD_ID`, send's `result.message_id` as `CHILD_MESSAGE_ID`, and the assigned `result.turn_id` as `CHILD_TURN_ID`. Do not try to retrieve the recipient's reply or shell output using the execution ID of the observing shell that ran send.

Use `shellboy status --thread CHILD_THREAD_ID` to list current stored state, then get individual objects using the returned Run/Turn/shell/message IDs. Thread hierarchy is organizational; independent Run stop/retry acts on that Run and its shells only.

Creating with a parent inherits cwd, AGENTS reference, connection, model, and effort. Corresponding create arguments can explicitly override cwd, connection, model, effort and the instruction reference (`--agents PATH`). Without `--agents`, changing cwd when creating a child still preserves its parent's AGENTS reference. The parent's entire history is not copied. Include needed text or node IDs to read through `history read` in the request. See [History and search](history-and-search.md) for independent Threads and history forks.

`assignment` is `new_run`, `new_turn`, `existing_turn`, or `pending`. With `pending`, no Run/Turn has been determined yet; do not wait on a nonexistent Turn. Track the same message with `message get`, inspect the `held` reason and the target's `thread get` / `run get`. Once assigned to a definite Run/Turn, a message is not later reassigned to different IDs. Do not bypass pending by sending a duplicate request.

## Waiting for replies

After the request is accepted, end your Turn when only the result remains. Delegation uses the saved reply-expected
message, not Run ownership. The explicit reply is delivered as ordinary conversation input and can start the next Turn/Run.
A reply is tied to the request message, not to the child's most recent final message. `message get` exposes the saved
reply state and `reply.node_id`, including while assignment remains pending; do not resend a duplicate request.
If a delegated Run parks and Core cannot resume it automatically, a `reply_recovery_wait` notice can wake the asker without closing the request. Read `run get` and `message get` before acting: the notice may be stale and grants no authority. Retry only if already authorized, safe to repeat, and not refused by usage policy. Otherwise tell the person, or tell your own asker with `message send`. Do not send the request again. A Turn that waits can still combine `reply_received` with `thread_settled`.

For an external observer, explicit `wait` with `reply_received` remains an inspection option, not the delegation lifecycle. Ordinary progress updates use `message send`.

The recipient Thread replies once the message is applied. A person may also answer in the TUI or another client; the asking model cannot reply on the recipient's behalf:

```bash
shellboy message reply --message CHILD_MESSAGE_ID --text 'Findings, evidence, and remaining work.'
```

A model reply is also delivered to the sender's conversation; an external CLI
sender reads the original receipt and reply node. If the recipient ends without
replying (`ignored`), or its Thread is deleted (`recipient_deleted`), a model
sender receives a `reply_outcome` notice in its live Run. If the sender Thread is idle, the notice starts a Run there unless that Thread is stopping. If an admitted
duty is cancelled, the recipient receives `reply_cancelled` at its next request
boundary, including ordinary activation after its previous Run ends. Progress reports remain ordinary
messages. `satisfied` is not necessarily success: inspect the reply snapshot's
`state` (`replied`, `ignored`, `cancelled`, or `recipient_deleted`). A pending
reply has no deadline; a timeout limits only that wait call. Before completing, the Run that admitted an unanswered applied request gives
it one reminder. The duty stays open while that Run continues; if it is still
unanswered when the owner Run ends, it becomes `ignored`. Human decision questions are distinct: they do not trigger
these outcomes. Asking back, to a person or another Thread, keeps a reply duty you
hold open while that question is unanswered (`awaiting_own_ask`, see the
[Agent Guide](agent-guide.md#reply-to-a-request)); tell your requester with
`message send` that you are blocked before ending the Run. A recovery-waiting Run leaves the reply pending; an actual terminal replyless normal completion, explicit stop or
terminal failure resolves it as `ignored` and delivers that outcome to the requesting Thread.
Use `thread_settled` for stalls and an explicit recovery decision; do not resend
the same request merely because it is held or the wait timed out. Cancellation
can withdraw a reply duty even after admission; inspect the receipt.

When only the child replies remain, end your Turn and let normal reply delivery
wake the Thread. If this Turn needs a reply, wait once with a timeout that fits
the child's work. This example allows 20 minutes. Multiple conditions use
**any** semantics:

```bash
shellboy wait --conditions-json '[{"type":"reply_received","message_id":"MESSAGE_A"},{"type":"reply_received","message_id":"MESSAGE_B"}]' --timeout-ms 1200000
```

Inspect `matched` and `snapshot.conditions` to see which requests settled.
Leave outstanding replies to normal delivery unless this Turn needs them, too. A wait can also combine `reply_received` with `thread_settled` for
`recovery_wait`, `failed`, or `stopped`. `interrupted` and `unavailable` require
inspection, not an assumption of success. A wait on the invoking Run, Turn, or shell returns `self_wait`. So does any `thread_settled` condition that includes the authenticated caller's Thread, even alongside other Threads. Indirect dependency cycles are not detected and can time out. Do not replace
normal reply delivery with a sleep loop. Ctrl+C or connection loss releases
the observation, not the target. Follow `next_cursor` for long reply nodes.

## Progress reports and lifetime

A child can inspect `parent_thread_id` in `thread get` and send a needed one-off progress report to its parent.

```bash
shellboy thread get
shellboy message send --thread PARENT_THREAD_ID --text 'Progress: read-only audit completed for 3 files; 1 remains. No changes. No reply needed.'
```

This is an ordinary message notification. A child need not wait for a reply to every report; the parent adopts it at a safe boundary. A progress report does not replace the requested reply. Completion of the child's answer and termination of its Run also differ. Background shells can keep a Run live after its Turn answers. If this Turn needs all of the child's owned work to finish, wait once for `run_ended` with a timeout that fits that work.

```bash
shellboy wait --conditions-json '[{"type":"run_ended","run_id":"TARGET_RUN_ID"}]' --timeout-ms 1200000
```

The sender's Run can complete while the recipient Thread continues independently. Stopping the sender's Run
stops only its own shells and does not stop the recipient's Run. Application exit stops every live Run independently. Never rely on a Thread's tree
position as a cleanup policy; select the exact Run or shell when a stop is needed.

After reading the results and waiting for the recipient Thread's Runs to end, the parent or user decides whether to retain the child.
Preview with `shellboy thread delete-preview --thread CHILD_THREAD_ID` (optionally `--descendants`), then use `shellboy thread delete --thread CHILD_THREAD_ID` with the same descendant selection only if deletable; deletion rechecks live/stopping Runs.
Deletion removes access to that child's conversation and excludes deleted Threads from usage totals (required shared sources may remain); retain children needed for audits or later cost checks.

## Deciding recovery
Ordinary external or model `message send` input stays held when the target Run is in
`recovery_wait`. Inspect `run get` / `thread get` and use `run retry` for the explicit
recovery boundary. Only pass `--resume-recovery` when the message itself is the reviewed
resume instruction; the `recovery_resumed` event records the caller actor. Human TUI/chat input and an
answer through `message reply` remain explicit resume actions.


```bash
shellboy run get --run RECIPIENT_RUN_ID
shellboy turn get --turn CHILD_TURN_ID
# After inspecting and fixing the cause, the parent, any other caller, or a human explicitly retries
shellboy run retry --run RECIPIENT_RUN_ID
# Alternatively, to discontinue
shellboy run stop --run RECIPIENT_RUN_ID
```

Retry and stop are alternatives; the example does not instruct running both consecutively. An ordinary model message to a child in `recovery_wait` is held, not substituted for automatic recovery. After restart, earlier Runs are not automatically executed again. A child in `recovery_wait` stays there across the restart, and its pending duties stay pending, until it is retried or stopped; a retry can repeat an external action the child already did. For a stopped child, decide on new execution using interruption information, stored end messages, reply states, and unprocessed messages. Retain IDs of unexecuted instruction messages when stopping.

In PowerShell, use `$env:SHELLBOY_THREAD_ID`. Adapt single-quoted JSON examples to the shell's argument passing; see [Shell](shell.md). These delegation command examples have not been verified on physical Windows hardware.

## Explicit observation of several Threads

For human/client inspection of completed or recovery-waiting work, an explicit bounded wait remains available.
Models delegating tasks normally finish their Turn and await reply delivery instead:

```sh
shellboy wait --conditions-json '[{"type":"thread_settled","thread_ids":["CHILD_A","CHILD_B"],"states":["completed","recovery_wait","failed","stopped"]}]'
```

Read `result.snapshot.changes` for the Thread/Run/state/stored time and keep
`result.settlement_cursor`, including after a timeout. Continue with the **same conditions**:

```sh
shellboy wait --conditions-json '[{"type":"thread_settled","thread_ids":["CHILD_A","CHILD_B"],"states":["completed","recovery_wait","failed","stopped"]}]' --settlement-cursor 'CURSOR'
```

`--settlement-cursor` catches saved transitions between calls, including a completed Run
followed by new work or recovery followed by resume. It survives owner restart.
`snapshot.more=true` means continue immediately with that cursor for the rest;
each reply contains at most64 changes and each request names at most64 Threads.
Without `--settlement-cursor` this is a current-state observation plus a new baseline, not a replay of all
past completions. An empty Thread has no settled Run. `satisfied` is not success:
inspect failed/stopped/recovery records before deciding what to do. The wait does
not stop or resume work. When a wait times out on a Thread whose Turn ended but whose
Run still owns a shell, `snapshot.conditions[].owned_shells` gives the `execution_id` and
`elapsed_ms`; inspect it with `shell get`. Changing conditions or losing a source anchor rejects
the cursor rather than silently skipping records. No background poller is needed.

ThreadList/Get also separate `last_end_message` (latest own Turn end message, with
Turn/node/time/excerpt) from `last_input` (latest durably accepted input, including
held/cancelled, with receipt state and credential-free sender/label). The latter
does not prove application or model completion. Existing `excerpt` is unchanged.
Labels remain self-asserted; inspect originals by node ID when needed.

## Leader's operating flow

Send an instruction with `message ask --thread T` and retain its
message ID. End the current Turn when only the result remains; the explicit reply is delivered to the sender
Thread normally. An external observer can wait for `reply_received`; after a timeout, reissue that observation rather
than the instruction. Inspect `message get` and retrieve `reply.node_id` for a
`replied` result. For `ignored`, inspect `last_end_message` and history for
diagnosis; it is not a substitute for a reply. Use `thread_settled`/`status`
for stalled or recovery-waiting work. Cancel an obsolete request with `message
cancel` (including after admission), and use ordinary messages for progress.
A separate `--deliver complete` "did you report?" reminder is unnecessary:
the Run-end reply reminder provides that check.

## Waiting for several Threads

For subagent requests, send each request with `message ask --thread`, retain its accepted message ID and end your Turn.
Normal explicit replies or terminal outcomes deliver the results to your Thread. External observers may use the
explicit conditions described in Waiting for replies; do not keep a parent Run alive for child lifecycle events.

## Check several saved IDs without rediscovering them

Use `shellboy run list --run RUN_A --run RUN_B` or
`shellboy turn list --turn TURN_A --turn TURN_B` when you already have those
IDs. Use `status --thread THREAD_ID` to discover work instead. To read open reply
obligations for selected Threads, use
`shellboy message pending --thread THREAD_A --thread THREAD_B`. For an exact
message, use `message get --message MESSAGE_ID`; a pending-list entry is not
proof that a submission was applied or that a reply arrived.

## Inspect or update a request context command

This experimental command is for short, trusted facts that a Thread needs on
newly prepared requests. Start with `shellboy context list --thread THREAD_ID`;
inspect a definition with `context get --thread THREAD_ID --name NAME`. With
approval, use `context set --thread THREAD_ID --name NAME --command 'pwd'` to
update that definition. The command runs with the owner's permissions; its
output can reach the model provider. Never use it to print secrets. See the
[context command reference](cli-reference.md#context-commands-experimental).
