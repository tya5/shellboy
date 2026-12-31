# Reply-expected messages (#194)

Status: **Implemented on main** (originally landed in the migration-26
integration, 2026-11-03). This design turns the user's decisions on #194
(comments marked "決定" and the answers to the memo's
questions, 2026-11-03) into a concrete design, lists every existing behaviour
it touches, records the answered questions under [Decisions](#decisions) and
ends with a landable [implementation plan](#implementation-plan). Points the
user did not decide explicitly are marked **Judgement** and are also in the
[decision log](../development/decisions.md).

## Summary

A sender can ask with `shellboy message ask` (`--thread ID` or `--to NAME`). The
recipient Thread's model (or a human) answers it once with `shellboy message reply --message ID`. The reply is
attached to the original message for every sender kind and, when the sender is
a model, is also delivered to the sender's Thread as an ordinary message.
`wait` gains one condition, `reply_received`. A Run that tries to complete with
an unanswered reply-expected message is woken once; the second time the message
becomes `ignored`. Delegation, `exec` and the leader's flow all use this one
mechanism. The Turn's last assistant text stops being treated as "the answer to
a message": `message get` loses `answer_node_id`, and Run/Turn/Thread
projections keep the same fact under the name "end message". `exec` chooses
what it returns with `--result reply|turn-end|run-end` (default `reply`).

## Decisions this design implements

| # | User decision (2026-11-03) | Where |
|---|---|---|
| D1 | Wake once at Run end; on the second detection record "ignored" as a stored notice, release waits, notify the sender | [Run-end rule](#run-end-rule) |
| D2 | `message ask --thread ID`, combinable with `--deliver complete` (originally the `message send --expect-reply` flag, replaced by #317) | [CLI](#cli) |
| D3 | One reply per message; replying clears the pending state; progress uses ordinary messages | [Reply operation](#message-reply) |
| D4 | The recipient Thread's model replies; a human may also reply from the TUI if that is simpler | [Who may reply](#authority), [Human reply](#human-reply) |
| D5 | Recipient Thread deleted: release waits and notify the sender | [Outcomes](#outcomes) |
| D6 | External senders wait with `wait reply_received`; four release reasons; `--timeout-ms` bounds only that call; pending replies have no deadline; `exec` and "thread request" become `message ask` + `reply_received` | [Wait](#wait-condition-reply_received), [exec](#exec) |
| D7 | Delegation is unified onto this mechanism | [Delegation mapping](#delegation-mapping) |
| D8 | Replace every `answer_node_id` use without compatibility paths | [Implementation plan](#implementation-plan) |
| D9 | `exec --result reply\|turn-end\|run-end`, default `reply`; `turn-end`/`run-end` send an ordinary message with no reply duty | [exec](#exec) |
| D10 | An empty end message is a normal response: a successful empty result, exit 0 in every mode, also with `--schema`; validation and repairs apply only to non-empty text (refined by the user) | [exec](#empty-end-message-and-no-end-message) |
| D11 | A Turn ended by Esc produced no end message: treated like a stopped Turn, exit 4, in every `--result` mode that reads an end message | [exec](#empty-end-message-and-no-end-message) |
| Q1–Q17 | Answers to the memo's questions | [Decisions](#decisions) |
| Earlier comments | Sender may cancel; cancelled recipient is notified through the existing event mechanism; fail-safe count cap reusing an existing queue bound; reply carries the original ID; both messages are stored in the DB and read on demand | [Data model](#data-model) |

## Awaiting an answer to an own ask (#433)

Decision A (user, 2026-11-26) and the owner rule on #433. Reply-duty settlement
in `control::reply` is the single owner of a duty's lifecycle, with one state set:

| Set | States |
|---|---|
| open (owed) | `pending`, `awaiting_own_ask` |
| terminal (never reopens) | `replied`, `ignored`, `cancelled`, `recipient_deleted` |

Every path uses that rule: an ask blocks a duty while the ask is open; `message
reply` and `message cancel` accept a duty in either open state; Thread deletion
settles open duties; a `reply_received` wait ends only at a terminal state; the
Run-end rule and the terminal-Run sweeps settle only `pending` duties of the Run
that owns them.

- **Evidence.** Path admission saves `reply.admitted_at` on a pending duty. At
  the [Run-end rule](#run-end-rule), before the reminder/ignore step, a duty with
  that evidence becomes `awaiting_own_ask` when its Thread has an open ask it sent
  (`created_at`) after `admitted_at`; `reply.blocking_message_id` names the oldest
  such ask. A duty admitted before this evidence was saved is never blocked. The
  ask is read in the same transaction from index `receipt_pending_asked`.
- **Reopening.** When the blocking ask becomes terminal (answered, cancelled,
  ignored, recipient deleted), the transaction that saves its answer or
  `reply_outcome` for the asker also returns each duty awaiting it to `pending`
  with `reply.reopened_after` naming the ask. The duty has no owner Run yet.
- **Owner Run.** `reply.owner_run_id` is the only owner. The live Run that first
  appends a request sets it in the append transaction; the same operation is used
  at Turn start, mid-Turn, on carry and on recovery. It takes an ownerless reopened
  duty when appending the answer to its exact question or linking that question's
  outcome to this Run and Turn. Merely offering input does not assign a duty.
  Without a Run, an idle attachment does not append ordinary messages or pass
  an earlier accepted message; the next Run admits them in order. Held messages
  from a stopped Run do not block attachments. Staged named questions keep their
  separate admission rule.
  A model must use the recorded Run when one exists; Thread authority for an
  ownerless open duty and a person's reply are unchanged.
- **Outcome notice until admission.** A `reply_outcome` event stays untargeted
  (`target_run_id` empty) until a Run admits it; the one notification settlement
  (`message_delivery::settle_notification_tx`, used by adoption and by Turn
  interruption) then records that Run.
  Its delivery to the live or newly started Run is only the wake. If that Run
  stops first, Turn preparation of the Thread's next runnable Turn offers every
  unadmitted outcome (index `reply_outcome_unadmitted`), with no new wake or
  timer, exactly like untargeted context observations. The original delivery
  `run_id` and `turn_id` are receipt history, not reply ownership.
  Run end, explicit stop and the startup sweep settle only pending duties of
  their owner Run, so neither an earlier Run nor a Run that never admitted the
  answer settles a reopened or awaiting duty.
- **One wake.** The answer or outcome is the reopened duty's one wake: if the
  owner Run reaches the Run-end rule with the duty unanswered and no other later
  open own ask, it becomes `ignored` without a reminder.
- **Reads.** `message list --awaiting` items and `message get` carry the saved
  `reply` object; `thread get.pending_replies.awaiting_own_ask` lists up to 16
  `{message_id, blocking_message_id}` pairs. Open-duty reads use partial indexes
  over both open states (migration `0067_open_reply_duties`); the bound is the
  existing 16-duty cap per Thread, which counts both open states.

Not built: a timer, a per-Thread setting, a nesting limit, a new event fact, or
any change to replies that were actually given. Clients own how they word the
waiting duty. `exec --result reply` keeps waiting while the duty is open
([#441](#exec)), so a recipient that asks back and ends its Run does not end
the exec.

## Facts found while reading the code

These correct or sharpen assumptions in the issue thread.

1. **Message receipts are not collected after 24 hours.** The 24-hour /
   pressure collection applies to `operation_receipt` outcome bodies (CLI
   operation idempotency, `src/control/receipt.rs`). The message `receipt` table
   has no deletion path outside tests; a row lives as long as the database, and
   its message node is a GC root while the target Thread is not deleted
   (`src/history/reachability.rs`). Reply state stored on the message receipt
   therefore needs **no GC exemption**. The only GC question is how the reply
   node stays rooted; see [Reply node](#reply-node).
2. **`thread request` is not a send-and-wait command.** It is the standalone,
   read-only debug command that rebuilds a saved request
   (`src/request_inspect.rs`). Nothing in it reads an answer. The send-and-wait
   pattern the issue means is the delegation recipe "send, wait
   `turn_completed`, read `answer_node_id`". This memo redefines that recipe and
   leaves the debug command unchanged (decision Q1).
3. **`message get`'s `answer_node_id` is the answer of the Turn the message was
   assigned to**, not a reply to that message (`message_details` joins
   `turn.answer_node_id`). Several messages assigned to one Turn all report the
   same node; a message admitted mid-Turn reports whatever the Turn said last.
   This is the defect the reply link replaces.
4. **The model never sees message IDs or senders today.** A received message is
   replayed as plain `user` text. A model cannot reply to a message it cannot
   name, so admission must add a short notice carrying the ID (see
   [Model-visible notices](#model-visible-notices)).
5. **The 16-duty admission cap is distinct from existing 128-row windows.** The
   pending-message projection (`/queue`, 128 rows), `message cancel` (1..128 IDs)
   and the pre-integration interrupted-message recovery use 128. There is no
   total cap on ordinary queued messages. The integration replaces the old
   recovery refusal with oldest-first progressing units; see the recovery
   decision at the end of this document. Pending reply duties have a separate
   per-recipient cap of 16.
6. **The #187 completion hook** is `driver::next`, in the branch where no Turn,
   pending input, event or owned work remains: `revisit::release_tx` runs and,
   if it found nothing, `state::complete_idle_run`. The shutdown gate already
   skips starting new work there.
7. **A completed Turn can have no end message.** A Turn that a human ends
   with Esc is set `completed` without an `answer_node_id` and ends through the
   normal `driver::next` completion (control.md #52). Only
   `state::complete_answer_turn` writes the node, and it keeps the Turn open
   while the Turn has unapplied accepted receipts.
8. **`history read --final-answer-only` is not redundant with ordinary reads.**
   Ordinary `history read` of an assistant node flattens reasoning and natural
   text; the projection returns only the last `final_answer` (or unphased)
   assistant message and has its own cursor scope. Today it fails with
   `target_unavailable` when the node holds no such message.
9. **Error codes.** `ErrorCode` has no `forbidden` or `not_found`; unknown
   wait targets and unknown messages are `target_unavailable`. `forbidden` and
   `not_found` exist only as `message cancel` per-item outcomes.
10. **exec waits on IDs fixed at send.** It reads `MessageAccepted.run_id` /
    `turn_id`; an unassigned send is exit 4 `held`. `thread_settled` without a
    cursor reports current settled states, so it would match an earlier Run of
    an existing Thread.

## Data model

All state lives in rows that already exist. No table, worker, queue or
in-memory registry is added.

### Saved fields

| Fact | Where | Shape |
|---|---|---|
| Reply-expected flag | original message's `receipt.result_json` | `"expect_reply": true` (absent = false). Also in the saved `MessageAccepted` acknowledgement and the operation fingerprint |
| Pending-reply state | same `receipt.result_json` | `"reply": {"state": "pending"}` written at send |
| Outcome | same object | `state` ∈ `pending` / `replied` / `ignored` / `cancelled` / `recipient_deleted`, plus `at` (saved time) for any terminal state |
| Reply link (forward) | same object | `"node_id"` of the reply node and `"by"` (credential-free `MessageSender` of the replier) when `replied` |
| Reminder fact | same object | `"reminded_at"`, `"reminded_run_id"` after the one Run-end wake |
| Cancellation actor | same object | `"cancelled_by"` (existing actor shape) and `"cancel_reason"` (`sender` or `sender_deleted`) when `cancelled` |
| Reply link (reverse) | the reply's own delivery receipt (model senders only) | `"reply_to": ORIGINAL_MESSAGE_ID` in its `result_json` |

`receipt.state` (`accepted`/`held`/`applied`/`cancelled`) keeps its current
meaning — admission of the message into the recipient's history — and is
independent of `reply.state`. A message can be `applied` with `reply.state =
pending`.

### Reply node

The reply body is one ordinary `user` node
(`{"role":"user","content":[{"type":"input_text","text":…}]}`), the same shape
`message send` writes, authorised for indexing the same way. One node serves
both deliveries:

- **Sender is a model:** the reply is also an ordinary message to the sender's
  Thread, so the node is that delivery receipt's `message_node_id`. The
  existing receipt root keeps it while the sender's Thread lives; the delivery
  assigns its `turn_id` as for any message.
- **Sender is `external_cli`, `human` or `unknown`:** there is no receiving
  Thread. The node's `turn_id` is set to the original receipt's assigned Turn
  in the recipient Thread. The existing Turn root then keeps it exactly as
  long as the original message (until the recipient Thread is deleted). This is
  why a reply requires the original to be `applied` (it then has a Turn).

`message get` follows `reply.node_id` for every sender kind. If the sender
Thread of a model-sent message is later deleted, its copy of the reply can be
collected; `message get` then reports the body as unavailable with the existing
`body_available=false` convention rather than inventing content.

History provenance for a reply `user` node identifies the replier using the
credential-free `reply.by` saved on the original receipt when the reply has no
ordinary delivery receipt (external CLI, human, or unknown sender). When a model
sender receives the same reply node through ordinary delivery, its receipt
sender is the same replier identity and is used as the provenance source. The
node remains an ordinary `user` node in the recipient Thread; sender identity is
provenance, not a distinct node kind.

### Outcomes

Each Ask settles once. Core records the terminal state and time, releases
exact reply waits, and delivers any applicable notice. The decision belongs to:

| Side | Decision | Route |
|---|---|---|
| Recipient | Answer or decline | `message reply` |
| Recipient side | No answer came | Thread recipient: D1. Named recipient: `message ignore --message ID` on an open, applied Ask. |
| Sender | Withdraw the Ask, including after the sender's own timeout | `message cancel` |

Core does not decide when to ignore for a named recipient. The named route
requires no caller identity, accepts no reason, and does not apply to
Thread-recipient Asks. A settled Ask cannot be settled again.

| Outcome | Trigger | Saved where |
|---|---|---|
| `replied` | `message reply` commits | original `reply` object; reply node; delivery receipt for model senders |
| `ignored` | Thread recipient: D1 or terminal Run settlement; named recipient: `message ignore` | original `reply` object; notice to a model sender |
| `cancelled` | sender (or a human) runs `message cancel` while pending; also when the sender's Thread is deleted (`cancel_reason: sender_deleted`, decision Q4) | original `reply` object; notice to the recipient if it had already received the message |
| `recipient_deleted` | `thread delete` of the recipient Thread while pending | original `reply` object; first 16 duties are transitioned in the deletion transaction, remaining legacy duties by existing history-GC batches; notice to a model sender is delivered after that batch commits |

Every terminal transition happens in one DB transaction on the existing DB
worker, after which the existing wait `Notify` and `Changed` fire. The delete
request commits a durable history-GC job; its success does not promise every
legacy outcome has already been delivered. GC processes at most 128 receipt
candidates per transaction and dispatches sender wakes after commit. Terminal
states never change again.

### Fail-safe cap

A `message ask` is rejected with typed `reply_limit` when the receiving Thread already has 16 pending duties (for a named ask, the asking Thread's own receipt). The count is read with an indexed `LIMIT 17` inside the same write transaction as receipt insertion. The error includes `details.limit` and `details.current_count` and directs the caller to withdraw a request it sent, or wait for a reply. This per-Thread cap covers both named asks and Thread-directed asks. Legacy over-limit rows are preserved; reads remain bounded.

### Migration 26

Main is at schema 24 (`0024_revisit_messages.sql`). The Run-end check, the cap
check and the `thread get` list all ask "pending reply-expected messages of
Thread T". Without an index that scans every receipt the Thread ever received,
at every Run completion, which the hot-query rules forbid. Migration 26 adds
only:

```sql
CREATE INDEX receipt_reply_pending ON receipt(target_thread_id)
  WHERE json_extract(result_json,'$.reply.state')='pending';
INSERT INTO schema_migration(version,name) VALUES(26,'0026_reply_expected');
PRAGMA user_version=26;
```

It moves no data. Message lookups by ID use the existing
`receipt_message_node` index. `src/storage/current.sql`,
`scripts/check-release-upgrade.py` and `scripts/error_catalog.py` move to schema
25. The internal column `turn.answer_node_id` keeps its name (renaming it would
touch every SQL string and the #74 index for no behavioural gain); only public
names change.

## CLI

### `message ask`

```
message ask (--thread THREAD [--deliver complete] | --to NAME)
            (--text TEXT | --text-stdin)
```

- `--thread` asks another Thread: an ordinary message plus a reply duty on the
  receiving Thread. It combines freely with every `--deliver` timing; admission
  timing and the reply state are independent.
- `--to NAME` (conflicts with `--thread`; `--deliver` requires `--thread`) asks
  a named recipient, `human` when neither is given, and needs a calling model
  Thread. The duty is recorded on the asking Thread's own receipt.
- A model asking its own Thread is rejected with `invalid_argument` (#370). Omit
  `--thread` to ask a person instead.
- Rejected (`reply_limit`) at the cap above.
- The result carries `"expect_reply": true`; `message send` has no
  `--expect-reply` flag, so an ordinary send never creates a reply duty.

### `message reply`

```
message reply --message ID (--text TEXT | --text-stdin) [--sender-label TEXT]
```

One transaction:

1. Load the original receipt. Unknown ID → `target_unavailable` (as
   `message get`). No `expect_reply` → `invalid_argument`.
2. Authority (see [Authority](#authority)); failure → `invalid_state` with
   `details.reason = "not_recipient"`. No new error code is added: the
   `ErrorCode` set has no `forbidden`/`not_found` (those exist only as
   `message cancel` per-item outcomes).
3. `receipt.state` must be `applied` (the recipient has received it), else
   `invalid_state` with `details.delivery_status`.
4. `reply.state` must be `pending`, else `invalid_state` with
   `details.reply_state` (covers double replies, cancelled, ignored and deleted).
5. Check `limits.draft_bytes`. Write the reply node.
6. Set `reply = {state: replied, at, node_id, by}`.
7. If the original sender is a model whose Thread is not deleted, deliver the
   same node to that Thread through the ordinary `assign_message` path
   (default timing), with `reply_to` in the delivery receipt. All ordinary
   rules apply: new Run, new or existing Turn, held while stopping or in
   recovery wait.

Result: `{reply_to, message_id, delivery}` where `message_id` is the reply
node ID and `delivery` is the ordinary `MessageAccepted` when step 7 ran, or
absent. It is a mutation: same-ID replay returns the saved result, a changed
body under the same operation ID is `operation_conflict`, and a re-issue under a
new ID after the operation outcome expired hits step 4, so a reply is never
duplicated.

### How a model lists pending reply-expected messages

`message list --awaiting` pages pending duties with at most one direction
filter (none lists every pending duty, oldest first): `--owed-by-thread THREAD` (Thread-directed asks it must answer), `--asked-by-thread
THREAD` (asks it sent, named or Thread-directed) or `--to NAME` (asks to that
name). Items are `{message_id, created_at, asked_by, sender, recipient, excerpt}`,
oldest first, with `--limit` / `--cursor`. `thread get` returns
`pending_replies.owed_by` / `.asked_by` as `{count, exact}`, exact through 16.
Bodies are read with
`message get` / `history read --node`. Besides that, every reply-expected message
is announced with its ID when admitted, and the Run-end reminder lists the
remaining ones, so a model that lost the ID to compaction can recover it.

For a received inbox, `--reply-state replied`, `withdrawn`, or `ignored`
requires `--owed-by-thread THREAD` or `--to NAME`. `--asked-by-thread THREAD`
may further narrow either scope. `withdrawn` selects saved `cancelled` replies;
it does not rename their state. Rows carry the saved `reply` object, including
`node_id` when replied. `--reply-state awaiting` selects the same open duties as
`--awaiting`. Cursors bind to the effective reply state and direction filters.
Terminal pages seek over partial receipt indexes keyed by inbox, saved state and
`(created_at, id)` (migration `0082_message_reply_inbox_seek`). A sender filter
narrows the matching inbox range; no separate reply state is stored.

### Human reply

Humans have no Origin, so they may reply to any message through the CLI
immediately (`shellboy message reply --message ID --text …` from another
terminal). The TUI adds a small reply mode in this issue (decision Q7, **Judgement**: landed last, after the CLI path):

- `/replies` opens a shared-framework popup listing the current Thread's
  pending reply items (recipient kind/Thread, sender, excerpt, elapsed time).
- Enter on an untyped item puts the composer into text reply mode. The next
  submit sends `message.reply` instead of `message.send`; Esc leaves the mode.
- Enter on a typed item opens one reply session. It reads the exact saved Ask
  through the existing bounded History pipeline and retains one page against
  the popup body budget. The final page enables editing and Accept; an
  unavailable question allows Decline only.
- While submitting, the session waits for its correlated result. A definitive
  field refusal restores editing and focuses the reported field. An uncertain
  operation receipt preserves the draft in a read-only recovery state with
  lookup details. Core validates and settles typed answers.

### `message get`

Removes `answer_node_id`. Adds, only when relevant:

- `expect_reply: true`;
- `reply: {state, at?, node_id?, by?, reminded_at?}`;
- `reply_to: ORIGINAL_ID` when the message is itself a reply delivered to a
  model sender.

Reading the reply body is `history read --node REPLY_NODE_ID`, as for any node.

For a named ask, `named_recipient` is the exact saved name (including `human`
for the human inbox). It is read from the same receipt as `reply.state` and
is omitted for Thread asks, ordinary sends, and reply messages. The recipient
does not change once admitted; no reply-side recipient parameter is needed.

名前宛ての依頼では、`named_recipient` に保存済みの名前をそのまま返します。
人間の受信箱は `human` です。名前は `reply.state` と同じ受理記録から取得します。
Thread 宛ての依頼、通常メッセージ、返信では省略します。宛先は受理後に変更
されないため、返信の指定項目は増えません。

### `message cancel`

An accepted answer stays; send a correction instead.

For a reply-expected message with
`reply.state = pending`:

- still queued (not yet admitted): cancelled exactly as today; `reply.state`
  becomes `cancelled` in the same transaction; the recipient never saw it, so
  it gets no notice;
- already admitted: new per-item outcome `reply_cancelled` (today this is
  `already_admitted`). History is untouched; `reply.state` becomes `cancelled`
  and the recipient gets a notice.

Authority is the existing cancel rule: a model may cancel only messages sent by
its own Thread; a human may cancel any. Cancellation still never wakes the
recipient.

### `wait` condition `reply_received`

```json
{"type":"reply_received","message_id":"MESSAGE_ID"}
```

- Registration errors: unknown ID → `target_unavailable` with
  `details.target_id` (the existing unknown-wait-target rule); message without
  `expect_reply` → `invalid_argument`.
- Satisfied when `reply.state` is not `pending`. `status` is `satisfied` for all
  four reasons; the reason is in the snapshot:
  `{"type":"reply","message_id","state":"replied|ignored|cancelled|recipient_deleted","reply_node_id"?,"at"}`.
  As with `turn_completed`, satisfied does not mean success.
- `--timeout-ms` bounds only that call (D6). A pending reply has no deadline.
- Dependency cycles (including two models waiting on each other) are not detected and can time out. See [Wait](wait.md).
- Any number of waiters on one message are all released by the one state
  change; each re-reads the DB.
- A reply delivered as a message to a model caller that is waiting in a
  foreground shell would also set the existing `interrupted` condition. When the
  arriving receipt is the reply to a waited message, `satisfied` takes
  precedence.
- It combines with other conditions under the existing any semantics, for
  example `thread_settled` with `recovery_wait/failed/stopped` to stop waiting
  when the recipient stalls (the release reasons do not include those, D6).

## Run-end rule

D1 is the Thread recipient's ignore policy. The named route does not use it.

Placed in `driver::next`, in the completion branch, immediately after
`revisit::release_tx` returns no Turn (so waiting `--deliver complete` messages
are always delivered first), and skipped once the shutdown start gate is closed
(as Revisit is):

1. `P` = the receipts with `reply.state = pending` and `state = applied` that
   this Run owns (seek `receipt_reply_pending` by Thread, then compare the owner, see
   [#433](#awaiting-an-answer-to-an-own-ask-433)). Queued or held
   reply-expected messages are not in `P`: the model has not seen them.
2. `P` empty → complete the Run as today.
3. A message in `P` whose Thread has a later open own ask becomes
   `awaiting_own_ask` (#433), clears its owner, and leaves `P`.
4. Each remaining duty with no reminder and no reopening gets its one reminder.
   A single `reply_reminder` event lists those duties; it starts another Turn.
   All duties still owned by the Run stay open while it continues.
5. If no reminder is due, complete the Run and mark every remaining duty it
   owns `ignored` in the same transaction, releasing waits and notifying model
   senders.

Steps 1–5 run in the transaction that would otherwise call
`state::complete_idle_run`, so a reply or cancel committed concurrently is
ordered against them on the DB worker. This extends the "Run continue/normal
end" row of [Control](control.md#状態境界の規範表): the completion check order
becomes unfinished Turn, owned work, unprocessed notices, waiting `complete`
messages, then pending replies. The rule "an answer alone does not complete a
Run" is unchanged; a pending reply is one more reason to continue, bounded to
one extra Turn per message.

"Once" is per message, not per Run. A message reminded in a Run that is later
stopped is not reminded again in the next Run (decision Q9). A human Esc does
not suppress the reminder, matching #187's rule that Esc does not suppress
completion delivery: Esc ends the Turn through the normal `driver::next`
completion (control.md #52), so the rule above runs. Because the reminder is
once per message, a second Esc after the reminder Turn lets the Run complete and
marks the messages `ignored`. While a reminder Turn runs, the TUI shows it (the
`reply_reminder` event row, rendered like other wake events) so a human can see
why the Run continued (decision Q11). A stopped or failed recipient Run settles
its unanswered applied duties as `ignored` and notifies the sender. Recovery
wait and shutdown leave duties pending; the recipient may reply after resuming,
and the sender may cancel while the duty is pending (decision Q2).

## Delivery of the reply

- **Attached to the original, every sender kind:** the `reply` object on the
  original receipt (`message get`, `wait reply_received`).
- **Model senders additionally:** an ordinary message to the sender's Thread,
  with the replier as its verified sender and `reply_to` saved on its receipt.
  It wakes or starts work like any message from that sender.
- **No sender inbox is created** for external or human senders (D6).

### Model-visible notices

At replay conversion, the selected received body gets a deterministic developer
preamble derived from its admitted receipt: sender kind and model Thread identity,
unverified display label, exact reply command for requests, or original message ID
for replies. No human-only duty is projected into model input. Mutable reply status,
body excerpts, and neighboring nodes are not inputs. History keeps the original
body and receipt-derived provenance; no new annotation node is stored. Legacy
admission nodes keep their raw path positions but do not contribute model input or
conversation display items.

Other notices:

| Notice | Event | Wakes? |
|---|---|---|
| Run-end reminder | new kind `reply_reminder`, delivered to the completing Run | yes, by construction (it is the reason the Run continues). Payload: IDs, sender kinds and times only, no bodies |
| Sender cancelled an admitted message | `context_changed` with payload kind `reply_cancelled` | no; delivered at the recipient's next request boundary (existing rule) |
| `ignored` / `recipient_deleted` to a model sender | new kind `reply_outcome`, delivered to the sender Thread's live Run | yes, as a `reply_outcome` event. If the sender Thread is idle, it starts a Run there unless the Thread is stopping (Q6) |

New event kinds `reply_reminder` and `reply_outcome` are bounded per message
(at most one reminder entry and one outcome each), owned by the existing event
and delivery rows, and retained/collected by the existing #170 event retention.

### TUI rendering

Option B is adopted (decision Q17): no new mark is introduced and no decided
mark changes (the shared row vocabulary `◉ ⁂ $ ↳ ⋯ ├─└─` is unchanged).

| Row | Rendering |
|---|---|
| Reply on the sender's Thread | ordinary user-style row with the sender glyph chosen by the existing source rules (`↳` for a parent/model sender, and so on), followed by a label and the original's excerpt cut to the row width: `↳ 子 · 返事: 「Task: read-only…」` (English UI: `Reply: "Task: read-only…"`) |
| Original on the recipient's Thread | the existing row, with a state tag after the existing sender label: `返事待ち` / `返事済み` / `返事なし` / `取消` / `相手削除` (English: `awaiting reply` / `replied` / `ignored` / `cancelled` / `recipient deleted`) |
| Queued reply-expected message (`/queue`, rows above the composer) | the same `返事待ち` / `awaiting reply` tag |

Tags and labels go through the typed UI message boundary (#139), so both UI
languages are covered. The assistant row label `回答` is unchanged
(**Judgement**, decision Q10): the rename to "end message" is limited to
public field names, and the memo gave no recommendation to change UI wording.

## End message (renamed answer)

The Turn's final assistant node remains a saved fact, renamed in public
contracts from "answer" to "end message" so it is no longer read as a reply:

| Today | Design |
|---|---|
| `turn get` / `run get` `answer_node_id` | `end_message_node_id` |
| `wait` turn snapshot `answer_node_id` | `end_message_node_id` |
| `thread list/get` `last_answer` | `last_end_message` (same fields: `node_id`, `turn_id`, `at`, `excerpt`, `body_available`) |
| `status` item `answer_node_id` | run/turn/attempt items: `end_message_node_id`; message items: `reply_node_id` (from the receipt, no longer the Turn's answer) |
| interruption context `answer_node_id` | `end_message_node_id` |
| `message get` `answer_node_id` | removed; see `reply` |
| `history read --final-answer-only` / `HistoryReadArgs.final_answer_only` / cursor scope `history.read.final_answer` | `--end-message-only` / `end_message_only` / `history.read.end_message` (same projection; see [Decisions](#decisions) Q12) |
| `exec` diagnostics `answer_node_id` | `reply_node_id` or `end_message_node_id`, by `--result` mode |

Guides describe it as "the last assistant message of the Turn; not a reply and
not proof of success".

### exec

`exec` gains one option (decision Q14 / D9):

```
exec --schema FILE [--result reply|turn-end|run-end] [--thread ID] ...
```

`--result` is client-side only: it selects which saved fact exec reads and
validates. It adds no wire field and no owner behaviour. The default is
`reply`. All three modes keep the existing Schema, repair, timeout and
sender-label rules; repairs are sent in the same mode.

| Mode | Send | Wait | Result text |
|---|---|---|---|
| `reply` (default) | `message ask --thread` | `run_ended` on the Run the message was assigned to, then `reply_received` on the message while its duty is open (#441) | the reply node (`message get` → `reply.node_id` → `history read --node`) |
| `turn-end` | ordinary `message send`, no reply duty | `turn_completed` on the Turn the message was assigned to | that Turn's end message (`turn get` → `end_message_node_id` → `history read --end-message-only`) |
| `run-end` | ordinary `message send`, no reply duty | `run_ended` on the Run the message was assigned to | that Run's end message (`run get` → `end_message_node_id` → `history read --end-message-only`) |

The composed request keeps today's "return ONLY one JSON value matching this
Schema" contract. In `reply` mode it says to put that value in the reply to
this message (the receipt-derived preamble carries the message ID and the command
form); in `turn-end` / `run-end` mode it says to make it the final message, as
today. All modes keep today's checks: the send must be assigned (`run_id` and,
for `turn-end`, `turn_id` present), otherwise exit 4 `held`; the message must be
`applied` before its result is read.

**Open duty in `reply` mode (#441, decision 2026-11-26).** When the assigned Run
ends (completed, or stopped or failed with the message applied), exec classifies
the saved reply duty from `message get` with the owner's single open-state rule
(`control::reply::is_open`); a duty that already ended is returned without a
wait. Only while it is open (`pending`, or `awaiting_own_ask` after the recipient
asked back, #433) exec submits one `reply_received` wait for the rest of its
`--timeout-ms` (no slices, no re-arm, no retry or fallback read) and classifies
that wait's snapshot of the message the same way. A wait that times out with the
duty open is exec's deadline result (exit 5 `timeout`); an `interrupted` wait
(input for the calling Thread) ends exec's observation with exit 5
`interrupted`, leaving the target and its duty untouched; exec's Run-end and
Turn-end waits follow the same rule (#446). Both name the state
from that snapshot, also as the diagnostic's typed `reply_state`. Exec dispatches on the wait's status first: only `satisfied` returns the
ended duty from its snapshot; every other result (`unavailable`, `recovery_wait`,
or a snapshot that is missing or contradicts the status) is `owner_error`
(exit 6). Exec returns the reply
node once `replied`; a terminal state without a reply (`ignored`, `cancelled`,
`recipient_deleted`) exits 4 `reply_unavailable`, naming the state. No timer or
owner behaviour is added.

**Which end message.** Both modes read the saved end message of a Turn: the
last assistant node of a Turn that completed normally. A Turn ended by Esc
has none (see below).

- `turn-end` reads the Turn the message was assigned to (`MessageAccepted.turn_id`,
  the same value `message get` shows). That is the Turn that processed the
  message. If the message joined an already running Turn (`existing_turn`),
  that Turn's end message can also respond to other input, as today. A Turn
  stays open while it has unapplied accepted receipts, so its end message is
  always produced after the message was applied. exec returns as soon as that
  Turn completes, even if the Run then continues.
- `run-end` reads the Run the message was assigned to and waits for that Run
  to end. The Run's end message is the end message of its **last** Turn, the
  value `run get` already derives (latest Turn by creation order). A Run can
  hold several Turns after the one that processed the message: Turns started
  by `--deliver complete` messages released at completion (#187), the Run-end
  reminder Turn for any pending reply-expected message in that Thread (from
  any sender), Turns for later messages or wake events, and the Run also waits
  for its own foreground and background shells. Delegated Threads do not keep
  this Run live. `run-end` therefore returns what the Thread
  said last before going idle; `turn-end` returns what it said when it
  finished this message. Neither mode creates a reply duty, so neither mode
  causes a reminder for its own message.

#### Empty end message and no end message

Two user decisions (D10, D11) separate these cases:

- **Empty end message (D10, refined by the user).** The Turn produced an end
  message whose text is empty, for example a node holding only reasoning. That
  is a normal response and a successful empty result: exec exits 0 with an
  empty stdout line in every mode that reads an end message, including when
  `--schema` is given. Schema validation and repairs apply only to non-empty
  text, so an empty end message is never a mismatch and never triggers a
  repair. Exit 0 therefore means "valid JSON, or an empty end message".
  `history read --end-message-only` returns empty text for such a node instead
  of today's `target_unavailable`.
- **No end message (D11).** The Turn completed without producing an end
  message at all: a Turn ended by Esc completes with `end_message_node_id`
  null (fact 7). There is no result to return, so it is treated like a stopped
  Turn: exit 4 `execution_unavailable` under the existing
  stopped/held/failed/unavailable rule, with `end_message_node_id: null` in the
  diagnostics. It is never turned into empty text.

Per mode:

| Mode | Empty end message | No end message (Esc) |
|---|---|---|
| `reply` | not applicable: the result is the reply, and reply text follows the non-empty `message send` text rule | not applicable: an Esc-ended Turn does not end the wait; the Run-end rule reminds once, then `ignored` → exit 4 |
| `turn-end` | the processing Turn's end message is empty → exit 0, empty result, no validation or repair (also with `--schema`) | the processing Turn was ended by Esc → exit 4 |
| `run-end` | the Run's last Turn's end message is empty → exit 0, empty result, no validation or repair (also with `--schema`) | the Run's last Turn was ended by Esc → exit 4, even if an earlier Turn of the Run had an end message |

A deleted (tombstoned) node is also exit 4, as today: the saved fact is
unavailable.

#### Exit codes

| Exit | `reply` | `turn-end` | `run-end` |
|---|---|---|---|
| 0 | valid JSON in the reply | valid JSON in the Turn's end message, or an empty end message (D10) | valid JSON in the Run's end message, or an empty end message (D10) |
| 2 | input error (unchanged) | same | same |
| 3 | mismatch after repairs (unchanged) | same, non-empty text only | same, non-empty text only |
| 4 | held at send; `recovery_wait` (duty remains pending); reply `ignored` (including an unanswered applied duty when the recipient Run stops or fails), `cancelled`, `recipient_deleted` | held at send; Turn `recovery_wait`, `stopped`, `failed`; Turn ended by Esc with no end message (D11); Thread deleted; node tombstoned | held at send; Run in recovery wait (the `run_ended` wait reports `recovery_wait`), `stopped`, `failed`; last Turn ended by Esc with no end message (D11); Thread deleted; node tombstoned |
| 5 | client deadline; the message stays pending and the Run-end rule later marks it `ignored` unless answered | client deadline (unchanged) | client deadline (unchanged) |
| 6 | owner/transport/protocol/output failure (unchanged) | same | same |

`turn-end` and `run-end` never produce the reply outcomes (`ignored`,
`cancelled`, `recipient_deleted`), because they create no reply duty.
**Judgement:** they keep exit 4 for the execution failures exit 4 already
covers today (held, recovery wait, stopped, failed, unavailable). The user's
statement that these modes "never exit with code 4" is read as "never exit 4
for an ignored reply"; giving held/stopped/failed a new code would change the
existing contract for no benefit. Recheck if the user meant the literal reading.

In `reply` mode, a reply that is committed wins over a later stop: exec reads
`message get` after the wait and succeeds if `reply.state` is `replied`, even
when the Run has since ended. When the Run completes normally the reply state
is already terminal (the Run-end rule marks unanswered messages `ignored`
before completion), so `run_ended` cannot leave exec without an outcome. exec
uses `run_ended` of the assigned Run rather than `thread_settled`, because
`thread_settled` without a cursor would match an earlier failed Run of an
existing `--thread`.

#### Diagnostics and owner guard

Diagnostics replace `answer_node_id` with `reply_node_id` (`reply`) or
`end_message_node_id` (`turn-end`, `run-end`), and add `result: MODE`. Usage
facts stay saved owner facts, not a bill: `turn-end` keeps today's Turn-scoped
`turn_usage`; `run-end` reports the ended Run's `usage_totals`; `reply` reports
the assigned Run's `usage_totals` as observed when the reply was read (the Run
may still be live, so this is a snapshot). **Judgement:** the memo and issue
did not specify usage per mode.

The owner-version probe changes from a `final_answer_only` read to a
`wait reply_received` on a random ID, made before any work in
every mode: a current owner rejects it with `target_unavailable` (unknown
target, as today's probe expects), an older owner
rejects the unknown condition (exit 6 `owner_version_mismatch`). `reply_received`
and the end-message rename land before the exec change (see the plan), so one
probe covers all modes. A refusal at the end-message read still exits 6 with
the known IDs and the advice to use ordinary `history read --node`.

Behaviour change of the default: the model must call `shellboy message reply`.
A model that only writes a final text gets one reminder Turn and then exec
exits 4 `ignored`. `--result turn-end` keeps today's "final text" behaviour
for callers that want it.

## Authority

| Action | Model caller | Human / external CLI (no Origin) |
|---|---|---|
| `message ask` | ordinary send authority; cannot ask its own Thread (#370) | ordinary send authority |
| `message reply` | only for a Thread-directed request received by its Thread (any Run of it), never a request it sent. A parent cannot reply for its child; a fork cannot reply for its source | any message |
| cancel the pending reply | only messages its own Thread sent (existing rule) | any message |
| `wait reply_received` | any message; no dependency-cycle check | any message |

## Delegation mapping

Every flow in `docs/guides/delegation.md` and the Agent Guide.

| Current flow | Today | New | Lost? |
|---|---|---|---|
| Create child | `thread create --parent-thread` | unchanged | no |
| Assign work | `message send --thread CHILD --text …` | `message ask --thread CHILD --text …` | no |
| Check assignment / pending | `message get` (`assignment`, `held` reason) | unchanged; also shows `reply.state` | no |
| Wait for one child | `wait turn_completed CHILD_TURN` | `wait reply_received CHILD_MESSAGE` (+ `thread_settled` for recovery/stop if wanted) | no; waits on the specific request rather than whichever Turn answered |
| Wait for any of several | several `turn_completed` (any) or `thread_settled` with cursor | several `reply_received` (any); `thread_settled` + cursor unchanged | no |
| Get the result | `turn get` → `answer_node_id` → `history read` | the reply arrives in the parent's own conversation as a message; or `message get` → `reply.node_id` → `history read` | no; the result is now the child's deliberate reply, not its last text |
| Child finished without a result | parent sees an answer node or none | reminder once, then `ignored` notice wakes the parent; `last_end_message` still readable | no; failure is now explicit |
| Progress reports | child `message send --thread PARENT` (ordinary) | unchanged; ordinary messages (D3) | no |
| Wait for all owned work to drain | `wait run_ended` | unchanged | no |
| Recovery decision | `run get` / `turn get` / `run retry` / `run stop` | the duty stays pending in `recovery_wait` and can be answered after retry; stopping the Run instead resolves it as `ignored` | no |
| Stop a child | `run stop --run CHILD_RUN` | an unanswered applied duty becomes `ignored` and the parent is notified (Q2) | no |
| After restart | interruption context + stored answers + unprocessed messages | same, with `message list --awaiting` and reply states instead of answers; a duty of a recipient kept in `recovery_wait` stays pending (#767) | no |
| Delete child | `thread delete-preview` / `thread delete` | unchanged; up to 16 pending replies become `recipient_deleted` synchronously; legacy excess is completed by bounded history GC and the parent is notified after each committed batch | no |
| Overview | `thread get` `last_answer` / `last_input` | `last_end_message` / `last_input`, plus `pending_replies` counts | no |
| "Make sure you report before finishing" via `--deliver complete` | leader's workaround | unnecessary: the Run-end rule is that check | removed |

### Leader's operational flow

| Step | Today | New |
|---|---|---|
| Send instruction | `message send --thread T --text …` (external CLI) | `message ask --thread T --text …` |
| Check completion | `wait thread_settled` / `status`, then `thread get` `last_answer` and history | `wait reply_received` (re-issue after timeout), then `message get` → reply node; `thread_settled` / `status` unchanged for stalls |
| Model ended without reporting | leader inspects the last answer and guesses | explicit `ignored`; `last_end_message` and history remain for diagnosis |
| Withdraw an instruction | `message cancel` while still queued | same, and also after admission (`reply_cancelled`, the model is told) |
| Progress | read history / `status` | unchanged (no external inbox) |

Nothing that can be done today becomes impossible; the only removed step is the
manual "did you report?" Revisit.

## Gap analysis

Each existing behaviour touching messages, answers, delegation, wait, exec or
"thread request", checked against this design. **Decided** = covered by a user
decision (D1–D11 or an answered question); **Design** = settled by this
adopted design (explanation given); **Judgement** =
decided here without an explicit user answer (see [Decisions](#decisions)).

| # | Existing behaviour | Status | Treatment |
|---|---|---|---|
| G1 | Operation-ID idempotency of `message send` | Design | `expect_reply` joins the request fingerprint; same ID with `message send` versus `message ask` = `operation_conflict` |
| G2 | Idempotency of `message reply` | Design | ordinary mutation receipt; replay returns saved result; expiry is safe because `reply.state` blocks a second reply |
| G3 | Idempotency of `wait` | Design | unchanged; `reply_received` is stored in `wait.pending` metadata like other conditions and survives restart as an `interrupted_wait` node |
| G4 | `held` with `stopping` | Design | reply state is independent of delivery; the message is replyable only once `applied`; sender may cancel meanwhile |
| G5 | `held` with `recovery_wait` | Decided | stays pending; not a release reason (D6, Q2); exec adds `run_ended` of the assigned Run, guides add `thread_settled` |
| G6 | `held` with `previous_instance_interrupted` | Design | stays pending across restart; admitted on explicit resume; the 128 resume bound is unchanged |
| G7 | `--deliver complete` | Decided | combinable (D2); no reply-specific effect |
| G8 | `--deliver complete` and Run-end ordering | Design | waiting `complete` messages are delivered first; the reminder is checked only when none wait, so a `complete` message can still be answered before any reminder |
| G9 | Forks (`thread fork`) | Decided | receipts stay with the original target Thread; the fork shares the node but cannot reply and has no reminder (Q13) |
| G10 | Compaction replacing original or reply nodes | Design | node rows stay (receipt and Turn roots), so `message get` and `history read` still work; the model regains IDs from `message list --awaiting` and the reminder |
| G11 | Attachments in replies | Decided | No attachments; a reply is untyped text or a typed Ask settlement. Send attachments as an ordinary message (Q8) |
| G12 | Who may reply | Decided | recipient model (D4) and humans; parent-for-child not allowed (Q5) |
| G13 | Who may cancel | Decided | sender may cancel (decided); authority reuses the existing cancel rule |
| G14 | Human reply in TUI | Decided | CLI works at once; TUI reply mode in this issue, last step (Q7) |
| G15 | Receipt GC and capacity pressure | Design | message receipts are not collected (fact 1); reply node rooted by receipt or Turn; operation-outcome expiry handled by G2; reply bodies count toward logical history like any message |
| G16 | Recipient Thread deleted | Decided | at most 16 `recipient_deleted` transitions in the deletion transaction; legacy excess by durable 128-candidate history-GC batches before receipt collection; waits released and model sender notified after each commit (D5, #262 accepted delayed-delivery contract) |
| G17 | Sender Thread deleted | Decided | pending duties it sent become `cancelled` (`cancel_reason: sender_deleted`) before the receiver admits the input or during history GC; admitted recipients are notified (Q4) |
| G18 | Two replies racing | Design | single DB lane; first commit wins; the second gets `invalid_state` `reply_state=replied` |
| G19 | Reply vs cancel vs Run-end races | Design | same serialisation; whichever commits first decides the outcome |
| G20 | Reply to a cancelled / ignored / deleted message | Decided | rejected with `details.reply_state`; the model can send an ordinary message instead (Q3) |
| G21 | Independent Runs (#276) | Design | replies use ordinary send rules and do not create Run ownership; a reply does not require the sender’s Run to remain live |
| G22 | `run stop` cascade | Decided | descendants stop; their unanswered applied duties become `ignored` and the senders are notified (Q2) |
| G23 | Esc Turn interruption | Decided | reminder still applies once, as #187 delivery does; shown in the TUI (Q11) |
| G24 | App shutdown | Design | reminder skipped once the start gate closes; nothing becomes `ignored` at shutdown |
| G25 | TUI pending queue | Design | "reply expected" tag on queued reply-expected rows; admitted pending replies appear under `/replies` |
| G26 | Search and history indexing | Design | reply node indexed like any message node; scoped to the sender Thread (model senders) or the recipient Thread (others). `history list` provenance of a reply without a delivery receipt shows sender `unknown`; `message get` of the original gives `reply.by` |
| G27 | `exec` exit codes and timeouts | Decided | `--result` modes and exit table in [exec](#exec) (Q14, D9, D10, D11) |
| G28 | Multiple waiters on one message | Design | all released by one transition |
| G29 | Messages sent with `message send` | Design | unchanged except `message get` drops `answer_node_id` |
| G30 | Wait `interrupted` from an arriving receipt | Design | `satisfied` wins when the arriving receipt is the awaited reply |
| G31 | Wait cycles | Superseded | Current waits do not detect dependency cycles; see [Wait](wait.md) |
| G32 | Model asking its own Thread | Decided | rejected with `invalid_argument` (#370) |
| G33 | Child completion before Revisit boundary | Superseded by #302 | Child lifecycle events no longer wake a parent Run. Completion is handled by owner state, independently of user messages. |
| G34 | Thread title derived from first user body | Design | a reply node on a sender Thread is a user node like any message; no special case |
| G35 | `thread request` debug command | Decided | unchanged; it shows the new notice nodes in rebuilt requests (Q1) |
| G36 | `history read --final-answer-only` | Judgement | kept and renamed `--end-message-only`, because `exec --result turn-end\|run-end` needs it (see Q12) |
| G37 | Watch views (`/threads active`) using the answer for "completed / unseen" | Design | same fact, renamed end message; no behaviour change |
| G38 | Logical capacity at send | Design | reply text uses the existing `draft_bytes` limit and capacity admission |
| G39 | Sender label on replies | Design | `--sender-label` accepted, self-asserted as today |
| G40 | Cross-data-directory sends | Design | sender is `external_cli`; reply attached to the original only; the remote side waits with `reply_received` against this owner |

## Implementation plan

No aliases (pre-1.0, D8). Each step lands on `main` on its own, with
`sh scripts/check.sh`, its own tests on temporary stores and the local HTTP
mock, and the guide/design changes for what it ships (guides are embedded by
`src/docs.rs`, so guide edits travel with the code). No step needs a paid API.
Protocol version stays 2 (new commands and conditions are rejected by an older
owner, as with #187). The internal column `turn.answer_node_id` keeps its name.

### Step 1 — Rename "answer" to "end message" (no behaviour change)

Public names only: `answer_node_id` → `end_message_node_id` on Run, Turn, wait
turn snapshot, `status` run/turn/attempt items, interruption context; `last_answer` →
`last_end_message`; `history read --final-answer-only` → `--end-message-only`
(`HistoryReadArgs.end_message_only`, cursor scope `history.read.end_message`);
exec diagnostics `answer_node_id` → `end_message_node_id` and its probe/refusal
text. `message get` `answer_node_id` stays until step 2.

- Protocol/Core: `src/protocol.rs` (RunDetails, TurnDetails, ThreadSummary,
  ThreadDetails, HistoryReadArgs), `src/control/db.rs`,
  `src/control/db/thread_summary.rs`, `src/control/state.rs`,
  `src/control/wait.rs`, `src/control/interruption.rs`, `src/status.rs`,
  `src/status/observation.rs`, `src/thread_observation.rs`,
  `src/thread_observation/latest.rs`, `src/history.rs`, `src/cli.rs`,
  `src/exec_client.rs`, `src/usage_totals.rs`.
- Frontend: `src/frontend/watch_page.rs`, `src/frontend/watch_read.rs`,
  `src/frontend/inspection_saved.rs`, `src/frontend/inspection_lifecycle.rs`,
  `src/frontend/inspection_lists.rs`, `src/frontend/inspection_read.rs`,
  `src/frontend/header.rs`, `src/frontend/browser.rs`,
  `src/frontend/management.rs`, `src/frontend/notices.rs`, `src/frontend.rs`,
  `src/presentation/events.rs`, `src/presentation/messages.rs`,
  `src/presentation/projection/envelopes.rs`, `src/ui.rs`, `src/ui/threads.rs`,
  `src/ui/presentation.rs`, `src/presentation/fields.rs` (the `回答node ID`
  field label follows the field to `終了メッセージnode ID`; the `回答` row label is
  unchanged, Q10).
- Tests: `tests/exec_client.rs`, `tests/thread_observation.rs`,
  `tests/work_status.rs`, `tests/ui_thread_deletion.rs`,
  `tests/message_recovery.rs`, `tests/ui.rs`, `tests/thread_browser.rs`,
  `tests/docs_proxy.rs`, `tests/docs_cli.rs`, `tests/cache_diagnostics.rs`,
  `src/frontend/inspection_tests.rs`, `src/control/driver/preparation_tests.rs`,
  `src/control/driver/revisit_tests.rs`, `src/tui_client_operations.rs`
  tests.
- Benchmark: `scripts/bench/footprint.py`.
- Guides: `cli-reference.md`, `delegation.md`, `agent-guide.md`,
  `recovery-and-storage.md`.
- Designs: `thread-observation.md`, `protocol.md`, `cli.md` (#65 sections and
  owner guard), `conversation-redesign.md`, `effective-spec.md` (#65 and #74
  paragraphs).

### Step 2 — Schema 26 and the reply core

`message ask` (originally a `message send --expect-reply` flag in `MessageSendArgs`, `MessageAccepted`,
the operation fingerprint), `message reply` (`Command::MessageReply`,
`"message.reply"`), the reply node and its two deliveries, `message get`
`expect_reply` / `reply` / `reply_to` (removes `answer_node_id`), `status`
message items `answer_node_id` → `reply_node_id`,
`wait reply_received` (condition, snapshot, precedence over
`interrupted`), `message cancel` outcome `reply_cancelled` and its
`context_changed` notice, `thread get` pending reply counts (now `pending_replies.owed_by` / `.asked_by`, #317); receipt-derived request/reply preambles and the 16-duty `reply_limit` admission cap. At this step #259 allowed model self-targets and cross-thread reply/cancel actors;
#370 later disallowed model self-asks.
Pending replies have no Run-end effect yet; nothing uses them until step 4/5.

- Schema: `migrations/0026_reply_expected.sql`, `src/storage/current.sql`,
  `src/storage/migrate.rs`, `src/storage.rs`, `scripts/check-release-upgrade.py`,
  `scripts/tests/test_release_upgrade.py`, `scripts/error_catalog.py`.
- Core: new `src/control/reply.rs` (state transitions, reply operation,
  notices); `src/protocol.rs` (MessageSendArgs, MessageAccepted,
  MessageReplyArgs, MessageDetails, MessageCancelOutcome, WaitCondition,
  ThreadDetails), `src/cli.rs`, `src/control/db.rs` (dispatch,
  `message_details`, thread details), `src/status.rs`,
  `src/status/observation.rs` (message items), `src/control/message_delivery.rs`
  (`mark_admitted_tx` notice helper), `src/control/pending_messages.rs`,
  `src/control/wait.rs`, `src/operations.rs` (operation targets for the new
  mutation).
- Tests: new `tests/reply.rs`; `src/control/pending_messages/tests.rs`,
  `src/control/wait/thread_tests.rs` additions.
- Guides: `cli-reference.md` (send flag, `message reply`, `message get`,
  `wait`, cancel outcome, `thread get`).
- Designs: `protocol.md`, `cli.md`, `wait.md`, `pending-messages.md`,
  `storage.md`, `effective-spec.md` (schema 26 in "Current conversation
  storage").

### Step 3 — Run-end rule and terminal outcomes

The reminder/`ignored` rule in the completion branch after
`revisit::release_tx`; event kinds `reply_reminder` and `reply_outcome`
(rendered as wake/notice rows, the reminder visibly, Q11); `recipient_deleted`
and sender-deletion `cancelled` in the Thread deletion transaction (Q4);
`reply_outcome` starts a Run when the sender is idle and not stopping
(Q6); retention of the new events by the existing #170 rules.

- Core: `src/control/reply.rs`, `src/control/driver.rs`,
  `src/control/revisit.rs`, `src/control/state.rs`, `src/deletion.rs`,
  `src/gc.rs` (only if the retention query enumerates kinds).
- Frontend: `src/presentation/events.rs`, `src/frontend/notices.rs`,
  `src/ui/presentation.rs`.
- Tests: `tests/reply.rs` (reminder then `ignored`, Esc then reminder then
  second Esc, ordering with waiting `complete` messages, settlement as
  `ignored` on stop or failure, preservation of pending duties during recovery
  wait or shutdown, deletion both ways, multiple waiters, restart with a pending wait),
  `src/control/driver/revisit_tests.rs`.
- Guides: `agent-guide.md` (how to see and answer reply-expected messages).
- Designs: `control.md` (Run continue/complete row), `revisit.md` (ordering
  note), `gc.md` if kinds are listed.

### Step 4 — `exec --result`

`--result reply|turn-end|run-end` (default `reply`) as in [exec](#exec): the
per-mode send/wait/read, the empty-end-message rule in the
`--end-message-only` projection (`src/history.rs` returns empty text instead
of `target_unavailable`) and in exec (empty text exits 0; no end-message node
exits 4, D11), the exit
table, per-mode diagnostics and the `reply_received` owner probe.

- Code: `src/exec_client.rs`, `src/history.rs`.
- Tests: `tests/exec_client.rs` (each mode's success; reply `ignored`,
  `cancelled`, recovery and timeout exits; turn-end vs run-end with a
  `--deliver complete` message and with a reminder Turn; empty end message →
  exit 0 with empty stdout and no repair message sent, with `--schema`; Esc-ended Turn (turn-end) and Esc-ended last Turn
  (run-end) → exit 4; probe against a refusing owner).
- Guides: `cli-reference.md` (exec section and owner guard).
- Designs: `cli.md` (#65 exec section, owner guard), `effective-spec.md`
  (#65 paragraph).

### Step 5 — Delegation and leader flow on replies

No code. Rewrite the delegation recipe as in
[Delegation mapping](#delegation-mapping): `message ask --thread` assignment,
`wait reply_received` (+ `thread_settled` for stalls), the reply as the result,
`ignored` as explicit failure; remove the "did you report?" `--deliver complete`
workaround.

- Guides: `delegation.md`, `agent-guide.md`, `recovery-and-storage.md`,
  `user-guide.md` and `user-guide.ja.md` only if they describe delegation
  results.
- Tests: `tests/docs_cli.rs`, `tests/docs_proxy.rs` if they pin guide text.

### Step 6 — TUI (option B, reply mode)

Reply row label and excerpt, state tags on the original row and in `/queue`
(Q17, option B), `/replies` popup and composer reply mode (Q7).

- Code: `src/frontend/message_metadata.rs` (`reply_to`, reply state),
  `src/presentation/messages.rs`, `src/frontend/message_queue.rs`,
  `src/ui/message_queue.rs`, `src/ui/composer.rs`, `src/ui/help.rs`,
  `src/ui.rs` (slash command and popup), `src/tui_client_operations.rs`
  (`message.reply` submit), the typed UI message catalogue for both languages.
- Scripts/tests: `scripts/check-row-kinds.py` if row kinds are enumerated,
  `tests/ui.rs`, VT-simulator tests for the popup and the mode line.
- Guides: `tui.md`, `user-guide.md` and `user-guide.ja.md` (reply mode).

## Size

Rough, to be replaced by the real diff: step 1 mechanical; step 2 about +600
lines with one index; step 3 about +200; step 4 net small (the Turn-polling
loop becomes one wait per mode); step 5 docs only; step 6 about +350.

## Simplicity estimate

Removed (2): the "answer of a message" (message → Turn answer) and the
leader's "did you report?" Revisit workaround. exec's Turn-polling loop is
replaced by one wait per mode. The final-answer projection stays (renamed),
because `--result turn-end|run-end` uses it. The "answer" vocabulary becomes
"end message" (rename, no new concept).

Added (7): the `message ask` reply duty, the per-message reply state (five values), the
`message reply` operation, the `reply_received` wait condition, the Run-end
reminder rule, two event kinds (`reply_reminder`, `reply_outcome`) with three
notice payload kinds on existing paths, and the client-only `exec --result`
option.

Net, the design adds concepts, but every request/result flow (delegation, exec,
leader) goes through one path instead of three, and "did the recipient answer
this request" becomes a saved fact instead of an inference from Turn text.

## Verification plan

Integration tests on temporary stores with the local HTTP mock: send with each
`--deliver` timing; reply by the recipient model through the shell CLI; reply by
a human (no Origin); delivery to a model sender (new Run, existing Turn, held);
rejection paths (double reply, not applied, foreign Thread, fork, self target,
cap 16/17); Run-end reminder then `ignored` with sender notice and wait
release; ordering with waiting `complete` messages; cancel before and after
admission; recipient deletion; restart with a pending wait; multiple waiters;
bounded wait without dependency-cycle rejection; exec in each `--result` mode (success, `ignored`, timeout,
recovery, empty end message (exit 0) and Esc-ended Turn (exit 4), turn-end vs run-end with a
`--deliver complete` message and a reminder Turn); EXPLAIN QUERY PLAN for the
pending-reply index. No timing assertions; no paid API.

## Decisions

The memo's 17 questions, as answered by the user on #194 (2026-11-03). Q2, Q11
and Q14 were answered individually; the user accepted the memo's
recommendation for every other question, and chose option B for Q17. Where
the memo gave no single recommendation, the choice made here is marked
**Judgement** and logged in the [decision log](../development/decisions.md).

| # | Question | Decision |
|---|---|---|
| Q1 | What "thread request" means | The send-and-wait delegation recipe. The `thread request` debug command stays unchanged |
| Q2 | Stopped or stuck recipient | When the recipient Run completes, stops, or fails, unanswered applied duties become `ignored` and the sender is notified. `recovery_wait` is not terminal: the duty stays pending and the recipient may reply after resuming; the sender may cancel while it is pending |
| Q3 | Late reply after `ignored` / `cancelled` | Rejected with `details.reply_state`; the model can send an ordinary message instead |
| Q4 | Sender's Thread deleted | Its pending duties become `cancelled` (`cancel_reason: sender_deleted`) before input admission or during history GC. Withdraw unadmitted input unless already handed off; such a handoff may join without a reply instruction or be withdrawn if returned. Notify recipients that already admitted the request. |
| Q5 | Who may reply | Only the receiving Thread's model, or a human. A parent cannot reply for its child |
| Q6 | `ignored` when the asking model is idle | Start a Run in the asking Thread unless it is stopping |
| Q7 | TUI reply mode | Included in this issue (`/replies`, composer reply mode). **Judgement:** the memo asked "now or later" without a recommendation; the mode is in scope but lands last (step 6), after the CLI path that humans can already use |
| Q8 | Attachments | No attachments in either untyped text replies or typed Ask settlements |
| Q9 | Reminder count | Once per message for its whole life, not per Run |
| Q10 | Names | Public names `end_message_node_id`, `last_end_message`. **Judgement:** the TUI assistant row label `回答` is unchanged (the memo gave no recommendation; UI wording is not changed without approval). The detail field label `回答node ID` follows its field to `終了メッセージnode ID` |
| Q11 | Esc | User: after Esc ends a Turn, an unanswered message is still reminded once at Run end. The reminder is once per message, so a second Esc lets the Run end; the TUI shows that a reminder is running |
| Q12 | Remove `history read --final-answer-only` | **Judgement:** not removed. The recommendation assumed exec would stop using it, but the user's Q14 answer (`--result turn-end\|run-end`) needs the end-message projection. It is renamed `--end-message-only` with the rest of the "answer" vocabulary |
| Q13 | Forks | A fork does not inherit the duty to reply; only the original Thread can reply |
| Q14 | exec strictness | User: replaced by `exec --result reply\|turn-end\|run-end`, default `reply`. `reply` reminds once and then exits 4 `ignored`; `turn-end` and `run-end` send an ordinary message with no reply duty and never produce the reply outcomes. See [exec](#exec) |
| Q15 | Cap (superseded by #262 user decision, 2026-11-08) | 16 pending duties per recipient Thread; the 17th ask is refused with `reply_limit` and details containing limit/current_count. Withdraw a request you sent, or wait for a reply |
| Q16 | Asking yourself | Superseded by #370: a model cannot ask its own Thread |
| Q17 | TUI glyph | Option B: no new mark; a label after the existing glyph. See [TUI rendering](#tui-rendering) |
| D10 | Empty end message (user, after Q14; refined) | A successful empty result: exit 0 in every mode, also with `--schema`; Schema validation and repairs apply only to non-empty text. Exit 0 means valid JSON or an empty end message |
| D11 | Turn ended by Esc, no end message (user, correcting an earlier judgement) | Not the same as empty: no result, treated like a stopped Turn, exit 4 |

Other judgements made while finalizing (not covered by a user answer):

- **exec exit 4 in `turn-end` / `run-end`.** These modes keep exit 4 for the
  execution failures it already covers (held, recovery wait, stopped, failed,
  unavailable); only the reply outcomes cannot occur. Recheck if the user's
  "never exit 4" was meant literally.
- **exec `reply` mode waits on `run_ended` of the assigned Run**, not
  `thread_settled`, so an earlier failed Run of an existing Thread does not end
  the wait.
- **Usage diagnostics per mode** (Turn usage, Run usage, observed Run usage).
- **Error codes** follow the existing set: unknown targets are
  `target_unavailable`, authority failures `invalid_state` with
  `details.reason`; no `forbidden`/`not_found` error code is added.

### Recovery queue units after integration with main (2026-11-03)

The pending reply-duty admission cap is not a general held-message admission bound.
Ordinary sends can accumulate more than 128 held receipts; UI/readback windows
also do not enforce admission. Per the user's decision, recovery must not refuse
an oversized queue. Explicit send/retry releases the oldest 128 per pass and
retains the remainder. The Turn stays in recovery_wait while work remains, so a
fresh send/retry can progress after interruption/restart. New input is held
behind the older queue. Each unit commits atomically, and a stale generation
cannot release a second unit. Existing status retains the remaining held queue;
only after the final unit does the Turn become preparing. Global startup repair
is not part of this foreground unit.

`thread get`'s existing `recovery_reason` and `run get`/`run retry`'s existing
`recovery_hint` include `remaining_held` while the Turn is recovery_wait. This is
an exact status-readback count of inputs eligible for retry, using the same
selection as the recovery batch. Unknown or otherwise ineligible input is not
counted. Admission does not count the queue. No separate queue or worker is added.

The ordered unit merges current-Turn recovery_wait input with terminal-Run
interrupted input before LIMIT, rather than allocating separate source quotas.
Older Turns of the same still-live Run remain isolated: retrying the current
Turn is not permission to revive stale/imported assignments from another Turn.


## Human decision requests (#262, 2026-11-07)

A model may ask the user for a decision with `shellboy message ask --text ...`.
The question reuses a reply-expected receipt; no new table, worker, queue or
timeout is introduced. Schema 38 adds a partial index solely for bounded
cross-Thread human inbox paging; see [storage](storage.md). The pending receipt
records `to_human=true`; reply state remains `pending` until a human reply,
sender cancellation or recipient Thread deletion. Questions do not
create a Run, deliver to a model, trigger Run-end reminders, or become ignored.
They count toward the same 16 pending-reply cap.

`thread get` exposes unified pending duties for that Thread; `thread list` exposes
only their count. The TUI renders the same per-Thread list in its `Pending replies`
region; existing person/model marks distinguish recipient kind. Its fixed body
height is configured by `ui.awaiting_human_rows` (1..=10, default 1). It reuses
the established `◉` region heading and `›` human mark; no new glyph is added. Overflow is summarized
and remains accessible through existing `/replies` actions. Answering uses the
existing `message reply` flow, including the existing reply mark and reply notice.

On answer, the receipt resolves and the answer is admitted to that Thread as an
ordinary human message, starting a Run if none is live. Cancellation is terminal
without a wake; recipient deletion resolves as `recipient_deleted` through the
existing bounded history-GC receipt phase. Up to 16 duties in a deletion cascade
are resolved in the delete transaction; legacy excess is resolved by later GC
batches before receipt collection. Delete success does not wait for those later
sender deliveries; each committed batch dispatches its stable-ID outcomes after
commit, and no delivery deadline is promised. Asking an archived Thread unarchives it with reason
`question_asked`, consistent with the reply-resume unarchive behavior.

For the literal recipient `human`, History read/list/window and live append
project the question's `expect_reply` and optional `answer_schema` from its own
receipt, without requiring a Turn. Its answer carries `reply_to` and the saved
typed `reply_action` (`accept` or `decline`) when known. No current reply state
is projected onto the question. If the question is unavailable to History read
or the receipts contradict one another, the answer body is unchanged and its
relation is absent. Export and other recipients are unchanged.

Question admission has no separate persisted duty column. The existing receipt
facts are sufficient: a current `MessageAsk` is `state='applied'`,
`path_admission='unadmitted'`, `to_human=true`, and reply `pending`. The bounded
question frontier selects only applied, unadmitted human questions whose reply
is still pending or replied, preserving source order ahead of newer caller work.
Appending the question changes its existing `path_admission` to `admitted` in
the same transaction. Receipt cancellation changes receipt `state`; cancellation
or recipient/sender deletion changes the reply state. Those canonical terminal
facts remove work from the frontier without another per-question state.

The schema-48 migration records the supported historical published-writer
contract: `state='applied'` and strict JSON boolean `to_human=true` were
committed atomically with insertion into the selected path. It maps those rows
to `path_admission='admitted'`, regardless of reply state or current path
membership; rewind and reply terminalization do not undo ever-admission. Other
receipt states and non-human messages are not rewritten. This supports databases
produced by that published writer. It does not claim that every database sharing
schema47 was produced only by that writer; the unpublished staged-question
development store is outside this migration contract and must not be reset or
automatically repaired by this predicate.

A model that has an outstanding reply duty while asking the human must tell its
requester it is blocked before ending its Run; the human question itself is not
a reason to pause or abandon that reply duty.

## Thread-scoped reply inbox (#262, unified for web/TUI)

`thread.get` returns `ThreadDetails.pending_replies`: directional counts
`owed_by` (Thread-directed asks the Thread must answer) and `asked_by` (asks it
sent), each `{count, exact}` and exact through 16. The items come from
`message.list` (`message list --awaiting`) with one of `owed_by`, `asked_by` or
`to`, paged by saved creation time with `limit` / `cursor`. Each item has
`message_id`, `created_at`, `asked_by` (the asking model Thread or null),
`sender`, `recipient` (`{kind:"name",name}` or `{kind:"thread",thread_id}`) and
a bounded first-line `excerpt`. `thread.get` is already refreshed by
`events.wait --thread THREAD_ID`; clients reload only that Thread after a change
hint. Answering uses existing `message.reply` with `message_id` and text. The
caller must read `recipient.kind`, not infer it from sender or Thread identity.
A thread-targeted duty is not a human notification.

For cross-Thread web inboxes, `thread.list awaiting=human` pages only Threads
with human-directed pending receipts. Schema 38 adds
`receipt_human_reply_pending(target_thread_id, created_at)` as a partial index
on pending human replies, so the listing starts from qualifying receipts and
never scans the Thread table. Recursive indexed keyset seeks select at most
`limit+1` candidate Thread IDs. Each candidate's aggregate reads at most 17
pending rows. Counts through 16 are exact; a 17-row result is the lower bound
17+ with `awaiting_named_count_exact=false`, never an assertion of exactly 17.
The minimum `created_at` is reported only when the full pending set was observed
(up to 16); with 17+ rows oldest is unknown/null, not an arrival-order guess.
Archived/deleted candidates are filtered from the bounded candidate page, and
the cursor advances by the last examined key, so exclusions cannot cause an
unbounded search. The cursor is live, not a snapshot: v2 is scoped to the human
inbox and archived mode; v1 snapshot cursors are rejected. Keys arriving before
the cursor are deferred to a fresh listing; future keys may be seen in the
current traversal. The filter is exclusive with query, tags, cwd, and state. Stress
fixtures pin candidate-query VM steps with many late-arrival Threads and exercise
state churn.


The TUI `Pending replies` region is the same unified per-Thread list. It uses the
existing human mark for a human recipient; Thread-targeted duties retain the
existing model mark. `thread list` exposes the count of all pending duties in its ordinary listing;
`thread list awaiting=human` is a separate cross-Thread human inbox view.
Overflow remains reachable through `/replies`. Human questions alone are
suppressed from Run-end reminders and `ignored`; other-Thread duties keep the
existing rules.

## Adopted G21 replacement (#276)

Reply-expected messages are the single delegation contract. Create/select a child Thread, send an accepted request
from `message ask`, retain its message ID and finish the current Turn if only that result remains. The recipient
replies to the exact applied message once; ordinary reply delivery resumes the sender Thread through the existing
message path. Progress is an ordinary message. No Run owns another Run, no parent background state is retained by a
child, and child answer/end/progress/recovery notifications are not automatically forwarded. Run-end unanswered
request reminders remain. Human decision questions and sender provenance are unchanged.

Thread-get exposes the directional `pending_replies` counts; `message list --awaiting` lists the items, whose `recipient` distinguishes
named/thread duties. The duplicate `awaiting_human`, `awaiting_reply` and `awaiting_thread_replies` lists are removed.

## W8 correction: bounded terminal settlement and restart

A terminal Run's first indexed batch is not its completion guarantee. `receipt_reply_run_pending(run_id,state)`
partially indexes non-human pending duties, so direct Run completion/stop seeks at most 128 applied candidates
without scanning pending receipts belonging to other Runs on the same Thread. There is no new recipient cap.

The existing maintenance task also sweeps the durable pending receipts on startup and committed Run-end signals.
Each background unit selects at most 128 candidates *before* checking Run/state eligibility. Two indexed keyset
seeks on `receipt_reply_pending(target_thread_id,rowid)` avoid OFFSET, post-filter LIMIT and sorting. An in-memory
cursor advances after commit; rollback keeps the previous cursor and restart loses it safely, restarting the sweep.
A new terminal signal during an active sweep requests another sweep to catch eligibility changes behind the cursor.
The requester yields at existing background-unit boundaries and observes shutdown between units. Idle live/recovery
requests do not cause repeated sweeps without a new signal. Receipt CAS and the deterministic outcome event ID make
revisiting a committed batch idempotent. Delivery admission and the post-commit quiet wakes use the existing ordinary
message mechanism. No new table, queue, worker or durable cursor is introduced. The schema-39 independent-Runs migration gains
only the partial Run/pending index; wire remains protocol 5.

### Recovery is not a reply outcome

A manual recovery wait may notify the model Threads whose applied, pending
requests belong to that Run. One `reply_recovery_wait` notice groups their own
request IDs per Turn generation. A later Retry failure is a distinct notice;
a reply, cancellation or terminal outcome does not retract old notices. The
notice neither claims a duty nor changes its state or retry authority.
