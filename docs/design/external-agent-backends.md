# External agent backends (#612)

## Goal and non-goals

Let a person select an external agent connection for a Thread and delegate one Turn at a time. Core still owns the Thread, Run, Turn, selected History, live preview, and reply duty. The handler owns interaction with the external agent and its session. This is the design draft for [#612](https://github.com/tya5/shellboy/issues/612), not an implementation or verification report.

Non-goals: a backend protocol or vendor SDK in Core; Model Context Protocol integration in Core; credential storage, collection, or login brokerage; shipping subscription login; auto-replies from final text; a second History or preview path; shared agent processes across Threads; a new shell service or treating external tool output as Shellboy shell executions. Existing model Threads change only at the backend dispatch point. This supersedes [#585](https://github.com/tya5/shellboy/issues/585).

## One end-to-end Turn

1. A person sends into a Thread configured for an agent connection. Core saves the input and establishes the Run and Turn through the normal admission path. First use starts that Thread's handler if it is not already running. Core owns one handler child per (agent connection, Thread), not a user schedule or a service definition, so one handler's exit, refusal or crash ends only that Thread's Turn ([#663](https://github.com/tya5/shellboy/issues/663)). Inspecting or editing the connection starts nothing; an explicit connection check counts as use.
2. The handler calls `agent.turn.wait`. Core answers with one eligible Turn and its captured input: exact Thread/Run/Turn identity, working directory, an instruction channel for session initialization, and a session mode. The handler starts or reattaches that Thread's agent. The handler owns one native agent process per Thread, supplies the Core-issued execution origin and selected owner endpoint in its environment, and puts `shellboy` on its `PATH`. It applies the Turn's selected options before starting one prompt for the claim. Mid-turn messages stay held at Core, then become the next prompt after Core records finish. Interrupt means cancel the current prompt, wait for its settlement or confirmed termination, then give the next eligible input as a new prompt. The prompts never overlap; a cycle the agent starts on its own counts as one prompt for this rule ([agent-started Turns](#agent-started-turns-713)).
   Before attempt admission, Core binds each prepared attachment manifest to the matching entry in the grant's `attachments` array. Its content starts at index 0 in that entry; ordinary model requests retain their own source positions.

3. The handler reports text, tool calls, tool results and approvals with `agent.turn.append`. Native tools execute on the agent side. The handler owns permission policy; by default it allows requests under its configured policy, or it routes a decision through existing Thread questions when configured to ask. This is not an override of the native runner's sandbox or an authorization grant for Core commands.
4. Once the prompt settles, the handler submits `agent.turn.finish {outcome}` for that exact Turn. Core commits the result and retires the live attempt, then releases eligible held input to a fresh Turn. It does not report a Turn finished merely because the process replied or a client saw final text.
5. The external agent can explicitly run `shellboy message reply` for the original message using the process execution origin, with the same admission as a running background shell of that Thread, during any Turn the Thread's handler holds ([#713](#agent-started-turns-713), [#720](#process-origin-lifetime-720)). The Thread identity alone is not authority. Core retains the existing reply duty: its ordinary Run-end reminder/ignored settlement and reply wait behavior still apply. A finished Turn does not by itself end a still-live Run, and neither final text nor a successful finish is a reply.

## Core contract

| Boundary | Responsibility |
| --- | --- |
| Core owner | Owns one handler child per (agent connection, Thread) and one per connection for explicit checks. Starts a Thread's handler on that Thread's first delegated Turn and the check handler on an explicit check, restarts either on its next use after observed exit, retires idle Thread handlers if the backend supports resume and the agent reports no pending background work, and stops all at owner shutdown. Idle non-resumable sessions stay with their original Thread until deletion or a connection change. A retired predecessor can delay only the next use of that slot. There is no pool, supervisor or restart policy. Records each handler exit status or signal as one `agent_handler_exited` diagnostic event (stderr is not retained). Owns admissions, transitions, receipts, durable outcomes, and publication. |
| Handler | Is an IPC client. Owns one native agent process per Thread, its CLI environment, session lifecycle, applying the captured options before a prompt, mapping updates and permissions, and determining when the prompt actually settled. It does not publish a competing Thread state. |
| `agent.turn.wait` | Pulls one work item from the calling handler's own queue: a Turn claim of its Thread, or (check handler) a connection check request. It can also return a timeout/cancellation observation without new work. Reuses the existing keyed wake/long poll and 30 s default. Claim is separate from wake; a timeout or lost transport is not permission to launch another copy. |
| `agent.turn.append` | Accepts repeated typed updates only from the current handler claim for the exact Turn/attempt. Returns cancellation or a typed refusal when the work no longer accepts appends. This is the existing live/History authority boundary, not a stream directly to Studio or TUI. |
| `agent.turn.finish` | Reports an outcome of the same claim. Core adjudicates it against the current saved fence and commits at most one terminal outcome. An acknowledgement cannot make an old outcome current. |
| `backend_session` | One nullable Thread field. The handler supplies an opaque reference; Core stores it for that Thread and never interprets it as a path, argument, credential or proof that the external session exists. Core binds it to the connection name and argv identity at the session append before the first prompt. |

### Handler containment and owner restart

Core starts the handler under the existing shell cleanup owner: Unix process group and lifeline, or Windows Job Object. Native agents are descendants in that same containment. Use the termination evidence Core already trusts for shell executions, not handler exit alone, IPC disconnect, or elapsed time. Agents that deliberately escape the process group or Job Object are unsupported. This reuses cleanup ownership without representing handler activity or native tools as Shellboy shell executions. Orderly shutdown closes admission before stopping and reaping handler containment. The next owner uses the usual interrupted-Turn recovery, never an old process ID or execution origin. See the [restart boundary decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7454973262).

### Pull-work acknowledgement and process origin

Core owns acknowledgement and replay. For a live handler generation, a repeated wait using the same claim operation identity returns the same grant or its current cancellation/settlement; it never grants a second execution. The handler treats repeated grants as the same work and dispatches at most one prompt for that claim, even if receipt of the grant was uncertain. Losing the handler generation is not a retry of the claim. Core applies each `agent.turn.append` once when received. A sender whose append outcome is uncertain does not resend it; it ends the Turn. Core keeps the settled steps and enters `recovery_wait`. After claim retirement an unresolved retry cannot create new effects. The same Core pull-work owner owns the check lifecycle, without a separate queue, coordinator, or retry loop.

At process launch, the handler supplies the issuing attempt’s execution origin (including Thread identity), the selected owner endpoint in the native process environment, and the `shellboy` executable on `PATH`. Reusing the process for another prompt does not grant it a new origin. The external agent uses its own shell to run `shellboy history list`, `shellboy thread get`, `shellboy message send` / `ask` / `reply`, and `shellboy wait` through the ordinary CLI and its operation-specific admission. Thread identity is attribution, not authority; the endpoint is routing, not authority. See the [agent-side CLI decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7454165491).

When the handler launches or relaunches a Thread's agent process, it requests an execution-scoped origin from Core for that Thread. Core issues the same owner-instance, Thread, Run, Turn and execution tuple plus token that it issues for a model shell. The handler passes it in the environment and the process's children inherit it as they do for a shell. The launch tuple remains fixed; it is not refreshed for later prompts. Core uses the existing exact-match origin validation and the existing operation-specific rules. This is a new issuance path, not a new reply authority mechanism or a recorded `shell_execution` for agent tools.

The origin is a process credential owned by the Thread's handler slot, not by the attempt that launched the process: it lives as long as that process and slot ([process origin lifetime](#process-origin-lifetime-720)). A Turn end, a Run end or an interrupt does not revoke it. A reported process exit, slot retirement, loss of handler ownership or owner restart does. The handler does not ask for a new origin for later prompts; a relaunched process gets its own. Issuance is not proof of a running child: the handler owns child occupancy and joins the old child before replacing it. After revocation, Core acknowledges exact exit reports while the launch admission receipt is retained. These receipts follow the ordinary time and pressure retention policy; a collected launch is not evidence that a child never ran. Core uses the ordinary exact-match validation and reply-duty rules. See the [origin-lifetime decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7463106895).

An attempt commits each completed step before acknowledging it. A ToolCall closes pending text; Finish closes the last text block. Calls that overlap, their results, and text received while those calls are open settle as one tool step. Each separately streamed text step uses a fresh live reply ID. Cancellation keeps completed steps and uses the existing kept-commentary disposition for painted unsettled text. The first committed step acknowledges attachment inclusion with its notice; a successful Finish with no steps does the same. A handler lost before either commit does not acknowledge inclusion. Only the open step counts toward the 1 MiB memory bound. The Turn grant reports settled step IDs and their count. If the handler is lost before Finish, the Turn enters recovery with those steps intact; a retry receives the original input without a session reference from an earlier Turn. Exceeding the open-step bound or losing that Thread's handler saves a typed `details.agent_stop` reason.

Core never initiates an IPC request to the handler. Cancellation is delivered in wait/append replies, including when an agent is quiet: the handler needs an outstanding observation path that can see cancellation while its prompt is running. Cancellation is not a browser poll or a new subscription protocol. Existing IPC frame and admission bounds apply; the specific payload and concurrency budgets still need to be selected. See [Control](control.md), [events and external protocol](events-and-external-protocol.md), and [reply duty](reply-expected-messages.md).

## Delegated Turn state table

This table specifies transitions, not a second durable state machine. `preparing`, `running`, `completed`, `stopped`, and recovery use the existing Core Turn authority. "Cancel requested" is a fence on an active Turn, not a new persisted enum. The handler's prompt status is an observation, never a second saved Turn. For rows involving failed or unconfirmed work, the design requires the existing interruption/recovery boundary; the exact public recovery reason/variant is not fixed here.

| Current state and owner | Event | Next state and owner | Boundary |
| --- | --- | --- | --- |
| No active Turn (Core) | Person sends, or Core releases eligible held input | `preparing` (Core) | Save accepted input and open the Turn through ordinary Run/Turn admission. |
| `preparing` (Core); no claim | Matching handler waits and takes work | `running` (Core); handler owns dispatch | Record one exact claim against the live Turn; obtain its immutable input. A waiter with no work times out without a transition. |
| `running` (Core); grant delivery unconfirmed | Same live handler retries the wait operation | Same claim (Core) | Recover the same grant or cancellation/settlement, never a second claim. The handler dispatches at most once for this claim. |
| `running` (Core); append reply unconfirmed | Same live handler repeats the identical append operation | `running` or already-settled state (Core) | Return the prior disposition without reapplying or republishing. A different body under the same identity is refused. |
| `running` (Core); one prompt (handler) | Valid append | `running` (Core) | Admit only for current claim and emit through the normal live path. A failed save is not a successful append. |
| `running` (Core) | Another message | `running` (Core), message held | The active prompt stays fixed; retain input for the next eligible Turn, in saved order. |
| `running` (Core) | Current finish reports normal completion | `completed` (Core) | Save the adopted answer/tool facts and terminal observation once, then consider a new Turn or usual Run settlement. |
| No active Turn, live Run kept by reported background work (Core) | Handler reports an agent-started cycle with `agent.turn.start` | `preparing` (Core), or a typed refusal | See [agent-started Turns](#agent-started-turns-713). The grant carries `trigger: agent`. |
| No active Turn, live Run kept by reported background work (Core) | Handler reports nothing pending, the process or handler exits, or the connection changes | Ordinary Run settlement (Core) | The driver decides again as when a Run's last shell ends. |
| `running` (Core) | Finish reports failure or uncertain outcome | Existing recovery/settlement (Core) | Preserve admitted facts and held input. Do not infer success or resend the prompt. |
| `preparing` (Core); no claim | Interrupt, Run stop or owner shutdown | `stopped` (Core) | Settle directly; there is nothing to signal or drain. Interrupt may release eligible input; Run stop and shutdown do not start a replacement. |
| `running` (Core); claim issued | Person interrupts this Turn | Cancel requested (Core) | Fence old output first; deliver cancellation on wait/append. A grant with an uncertain reply is a claim and is not assumed safe to replace. |
| Claimed Turn (Core) | Explicit Run stop or orderly owner shutdown | Cancel requested/draining (Core) | Close affected admissions, signal exact work and stop owned processes as applicable. Unlike interrupt, this does not start a replacement Turn in the stopping Run. When the slot reports pending background work, the drain retires the slot, which ends that work, before the Run's terminal state is recorded. |
| Cancel requested (Core); old prompt draining (handler) | Exact prompt settlement or confirmed termination | `stopped` or existing interruption recovery (Core) | Retire the old claim. Admit cancellation settlement, never a late success. If native stop is unconfirmed, do not launch a concurrent replacement for that Thread. |
| `preparing` or `running` (Core) | Handler launch fails or handler exits | Existing recovery/settlement (Core) | Invalidate the claim and retain durable input/facts. A launch failure before claim has no native work to drain. After claim, handler exit alone does not prove native prompt termination. Retire the old handler through the existing shell cleanup owner before starting a replacement on next use. |
| Prior owner left active work | Owner restarts | Existing startup interruption recovery (Core); no live claim inherited | Invalidate old owner authority, keep committed facts and session reference, and leave handlers inert until use. Never resubmit an uncertain old prompt or treat an old PID as owned. Use ordinary shell cleanup and startup interruption recovery before ordinary next-use admission. Do not add a durable claim marker, a per-Thread fail-closed lock, a separate termination receipt, or an explicit recovery action. |
| Fenced, terminal, or different owner/Thread | Late append, stale finish, repeated finish | Unchanged (Core) | Refuse stale work; an exact already-committed completion can be observed without re-applying it. No second answer or next Turn. |

## Config shape and validation

```toml
[connections.local_agent]
kind = "agent"
handler = { command = ["/path/to/handler", "/path/to/native-agent", "--permission-policy", "ask"] }
```

`kind` selects the backend at the existing connection boundary. An agent connection has only `kind` and `handler.command`. The command is an argv array, not shell text. Core validates the shared connection name/reference rules, discriminator, and a nonempty array of strings with a nonempty executable and no NUL. Reject unknown fields on the agent connection and in its handler wrapper. Pass the argv directly to the one handler process for the connection. The handler owns its argument syntax, including the native agent command and flags such as permission policy, and validates it at use. Core neither splits those arguments nor passes separate opaque settings. Do not apply model HTTP/API-key/model-list validation to agent connections. Existing model declarations and validation remain unchanged. Do not put secrets in argv. See the [argv decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7455209900).

Handler policy is stored in the TOML argv and is adopted at the existing connection generation boundary; a save cannot retarget a live Turn.

### Session continuation and handoff

At `agent.turn.wait`, a saved ID with the current connection name and argv identity gives `session: {mode: continue, id}`. An unusable identity, or no saved ID with prior selected History, gives `session: {mode: handoff}`. Otherwise the grant is `session: {mode: fresh}`. The ordinary `thread.set` field `agent_session_reset: true` (`shellboy thread set --thread THREAD_ID --agent-session-reset`) clears the ID without deleting History or touching native transcripts. Changing connections also clears the ID. Editing argv makes the old identity unusable without rewriting it.

After opening the session and before its first prompt, the handler calls `agent.turn.append` with `update: {kind: session, session: {start, id, cause?}}`. A continue accepts `loaded` with exactly the grant ID, or `handoff` with a new ID and typed `not_found`. Fresh accepts `fresh`; handoff accepts `handoff` without a handler-supplied cause. A matching loaded ID needs no new write. A fresh start or handoff atomically saves the opaque reference and identity and appends one `agent_session_started_fresh` History notice. Its `start` is `fresh` or `handoff`, with cause `not_found`, `identity_changed`, or `no_saved`. An empty field means `no_saved` regardless of why it was cleared. Finish settles the Turn without session fields.

The grant's `instructions` field is one string, or null when there is nothing to deliver. Core renders it from the Turn's captured instruction head with the same renderer that builds model input ([#715](https://github.com/tya5/shellboy/issues/715)): the captured Core preamble, then each layer text in model order (extra layers, the project `AGENTS.md`, then component layers), with file-backed layers wrapped in the same `Working instructions from "PATH" …` header, then the optional handoff line; the parts are joined by blank lines and empty parts are skipped. An agent Thread gets the same layers as a model Thread; only the system/developer item split is flattened into one text. Handlers pass the text through unchanged and do not re-join, reorder or re-wrap layers; the grant carries no raw head or separate handoff field. The handoff line is present on a handoff and on a continue with earlier History, in case the continue must hand off; it directs the agent to page `shellboy history window --thread THREAD_ID`, including any summary there. The handler delivers the text only when opening a new session. Neither the text nor the line is part of `input` or written to History. Core does not push earlier History, replace native instruction files, or reprime on reattachment.

Every attempt of a Turn uses the head captured once for that Turn: a retry of the same Turn reuses it whatever the backend, so `request inspect --attempt` reads an attempt's instructions through its Turn. A change that makes a same-Turn retry use a different head (for example a backend-specific preamble) must, in the same change, record each attempt's effective head in a form GC can seek by snapshot ID ([keyed GC](gc.md#shared-instruction-snapshots-450)) and migrate existing attempts to it ([#686](https://github.com/tya5/shellboy/issues/686)).

The adapter treats an explicit missing load capability or a typed not-found for the requested ID as `not_found` and opens a replacement within that claim. An ambiguous open failure reports `session_resume_failed`; it neither opens a replacement nor prompts. Core does not interpret vendor text. The person can then reset the reference to start from the Thread's History. A crash, cancellation or restart keeps a committed append and leaves an uncommitted one unapplied. The existing attempt fence rejects late appends. No prompt or instructions are replayed on owner restart, and native orphans are not deleted. There is no output gate, automatic Turn retry into a new session, or extra durable phase.

### Process origin lifetime (#720)

The agent's shell inherits the origin the handler supplied at process launch, and a running agent's environment cannot change. So the origin is a process credential: it lives as long as the agent process and its slot, never only one Turn ([decision](https://github.com/tya5/shellboy/issues/720)).

- **Revoked by:** a process exit report, slot retirement (resumable idle, connection or argv change, a Run stop that ends pending work, Thread deletion), loss of handler ownership, and owner restart (the table is in memory). Not by a Turn end, a Run end or an interrupt: a retained non-resumable session keeps its process and its origin.
- **During a Turn:** while the slot has a live claim (granted, admitted, not cancelled, not settled), a call with the origin is attributed to that claim's Run and Turn, in whatever Run of the Thread the claim belongs to.
- **Between Turns:** read-only commands are admitted with the launch tuple; other commands are refused. The agent's own follow-up reaches the Thread through `agent.turn.start`, not through shell writes.
- **Refusals,** each with its own message and `details.reason`: `other_instance` (issued by another owner instance), `revoked` (unknown, or its process, slot or handler ended), `other_thread` (issued to another Thread), `mismatch` (another field of the tuple differs), all `invalid_argument`; and `between_turns` (`invalid_state`) for a write with no live claim.

Not built: per-Turn environment injection, restarting the agent per Turn, a credential file, or any fallback identity.

### Agent-started Turns (#713)

**Goal.** An agent can end its reply while its own background work still runs, for example a background command or a monitor. When that work ends and the agent starts a cycle on its own, the follow-up appears in the same Run as an ordinary Turn, and `shellboy` calls made in that Turn work, including `message reply`. See the [user decision](https://github.com/tya5/shellboy/issues/713).

**End-to-end path.**
1. In a prompted Turn the agent starts a background command and ends its reply. The handler finishes the Turn with `background_pending: true`.
2. Core commits the Turn. The Run stays live and the Thread shows a live Run with no Turn, as it does for a model Thread with a background shell. The handler and its native process stay alive.
3. The command ends. The agent starts a cycle on its own. The handler calls `agent.turn.start` and does not read the agent's frames until Core answers; the pipe holds them, so the handler needs no buffer.
4. Core opens a Turn in the live Run and answers `started`. The handler's outstanding `agent.turn.wait` receives the grant with `trigger: "agent"`.
5. The handler sends no prompt and no session update. It maps the cycle's updates and permission requests to `agent.turn.append` for that claim.
6. The cycle ends. The handler finishes the Turn with the current `background_pending`. With nothing pending, the Run completes as today.

**Same shape as a model Thread.** "A completed Turn keeps a Run alive only for its own shell work or ordinary current-Run completion conditions" ([control.md:658-659](control.md)). A model Thread's background shell is Core-owned work, so the driver sees it in `shell_execution`. An agent's background work is invisible to Core, so the handler reports it, and the driver treats a reported `pending` exactly like an owned running shell: the Run stays live with no Turn, a Run stop ends the work, and a later cycle opens a Turn in that Run as a `shell_ended` delivery does for a model Thread.

**States and owners.**

| State | Owner | Where it lives | Changes |
| --- | --- | --- | --- |
| Pending background set (task IDs, kinds) | Handler (Services) | Handler memory | From the native agent's task events; see the Services contract below. Core never sees the set. |
| `background` flag of the Thread's slot | Core, from the handler's report | Core memory, on the per-Thread handler slot | Set by `agent.turn.finish {background_pending}` and `agent.background.report {pending}`. Cleared by a process exit report, handler exit, connection change, Run stop, Thread deletion or owner shutdown, which all retire the work with the slot or process. Lost on owner restart, with the handler. |
| Run stays live | Core driver | Derived at each Run decision | Idle (live Run, no Turn) while the slot flag is true, the handler is alive and its connection generation is current; otherwise the ordinary decision (reminder, Revisit, completion). |
| Wake Turn | Core | `turn` row, ordinary states | Opened by `agent.turn.start`; the slot remembers its ID in memory so the grant carries `trigger: "agent"`. |
| Process origin | Core, per slot | Core memory, `origins` table | Issued at launch during a claimed Turn. Valid while the process and slot live, the handler is alive and current; attributed to the slot's live claim (see below). |

**Admission of `agent.turn.start`.** One DB transaction that reuses the ordinary Run and Turn rules; it never overtakes queued input and never resumes what a person stopped or parked.

| Thread state when the start commits | Result | Existing rule reused |
| --- | --- | --- |
| Live Run, no active Turn, no pending delivery, no published prompted Turn on the slot | `started` with `run_id` and `turn_id`: a new Turn in the same Run | `create_turn_tx`, as the driver does for a pending delivery on a live Run |
| A Turn is preparing, running or waiting, a delivery for the Run is pending, or a prompted Turn is published to the slot | `refused`, `turn_active` | One native busy cycle is one Turn. The prompted Turn owns the cycle: the adapter merges a prompt into a running cycle or queues it (see the ACP appendix), so its output belongs to the prompted Turn. |
| A Turn is in `recovery_wait` | `refused`, `recovery_wait` | Machine input never resumes recovery (control.md:7). |
| Run stopping, or owner admission closing | `refused`, `stopping` | Ordinary stop and shutdown admission |
| No live Run | `refused`, `no_live_run` | A Run without pending work has completed, and with a resumable agent its process has stopped. A cycle after that is not carried (see ScheduleWakeup below). |
| Stale or retired handler, or superseded connection | Existing `exact_handler` / generation error | `require_agent_generation` |

A start is a mutation with an operation receipt: a repeat with the same operation ID returns the saved answer, never a second Turn (control.md:5). A wake Turn's grant carries no new prompt; any context notices admitted to it are in History as for any Turn. Reply duty is unchanged: a reply-expected message can be answered in a wake Turn because the Run is still live, and the ordinary Run-end reminder and `ignored` rules apply when the Run ends.

**Credentials owned by the slot.** The process origin is issued at launch during a live claim and is owned by the Thread's slot, not the attempt. Its lifetime and admission are in [process origin lifetime](#process-origin-lifetime-720); a `message send`, `ask` or `reply` made in a wake Turn belongs to the wake Turn.

**A wake Turn never waits for recovery.** Recovery keeps a person's input for a retry; a wake Turn has none. When a wake Turn fails (reported failure, handler exit, output limit, preparation error), Core settles it `failed` with the reason saved on the Turn, instead of `recovery_wait`. No retry grant for a wake Turn exists. The Run then follows the ordinary decision: it stays live while work is reported pending, otherwise it completes. The person continues by sending a message, which starts an ordinary prompted Turn. An interrupt settles a wake Turn `stopped` like any interrupted Turn.

**Crash, restart, cancel and late cases.**

| Case | Result |
| --- | --- |
| Turn ends with `background_pending: false` | A resumable handler is retired with its process origins; a retained non-resumable session keeps its process and origin ([#720](#process-origin-lifetime-720)). The Run completes or continues with held input. |
| Turn ends with `background_pending: true` | The Run stays live with no Turn; handler, process and origins stay. |
| Handler reports `pending: false` with no Turn open | The driver is nudged and the Run completes (or sends its ordinary reply reminder). A resumable handler is retired with its process origins; a retained non-resumable session keeps its process and origin ([#720](#process-origin-lifetime-720)). |
| Wake while the Run is live and idle | `started`; ordinary Turn in the same Run with `trigger: "agent"`. |
| A person's send commits first while work is pending | The send opens the prompted Turn in the same Run; a later `agent.turn.start` is refused `turn_active` and the cycle belongs to that prompt. |
| Lost reply to `agent.turn.start` | Repeat with the same operation ID; the saved answer is returned. |
| Person presses Stop during a prompted or wake Turn | The Turn is cancelled and its cancellation settles first (`stopped`). A stopping Run keeps no pending work: after the drain and before the Run's `stopped` is recorded, Core retires the slot whatever the finish reported, which ends the handler, the native process and its background work. A reader that sees the Run end never meets the slot. |
| Person presses Stop with no Turn open while work is pending | The ordinary drain stops the Run; after the drain and before recording `stopped`, Core retires the slot, ending the work. Pending work is never kept for a stopped Run, so no later wake can arrive. |
| Person interrupts a wake Turn | The cycle is cancelled and the Turn settles `stopped`; background work, the Run and the origin survive (control.md:452-454). Until the next claim the origin reads but cannot act. |
| Wake Turn fails or its handler exits | The Turn settles `failed` with its reason; no recovery (see above). |
| Native process exits while pending | Its `agent.process.retire` clears the flag; the driver is nudged and the Run completes. |
| Handler exits while pending, between Turns | The exit watcher nudges the driver; a dead handler counts as nothing pending, and the Run completes. |
| Connection or argv change while pending | The slot is invalidated and retired with its origins; the driver is nudged and the Run completes. |
| Thread deletion while pending | The existing slot retirement applies; the work ends with the slot. |
| Owner restart while pending | Handlers, the in-memory flag and origins end with the owner. An orderly shutdown stops the live Run through the ordinary owner-stop drain; an abrupt end leaves it to startup, which stops every live Run with `previous_instance_interrupted` and stops its open Turns (`state::interrupt_previous_work`). Either way the Run ends `stopped`, as for a model Thread whose background shell died with the owner. Nothing is replayed. |
| Late append or finish after cancel or retirement | The existing attempt fence refuses it. |
| A cycle with no output | A successful finish with no steps completes the Turn (see the attempt step rules above). |

**Not built.** No polling, timer or idle-retention clock. No new UI, notification kind, badge or setting: a wake Turn is shown like a model Thread's `shell_ended` wake. No vendor names in Core. No synthetic prompt or second prompt to fetch the follow-up. No table, column or queue: the flag and the wake Turn ID are two in-memory fields on the existing slot. No buffering of native output in the handler. A Claude Code ScheduleWakeup or cron job is not carried across the end of a Turn, because the adapter gives no pending signal for it; agents use `shellboy schedule` instead.

**Why these wire fields.** The Turn-end value rides on the existing `agent.turn.finish` (`background_pending`), so it is recorded atomically with the Turn end before the driver decides the Run. Changes between Turns need one small new call, `agent.background.report {handler, pending}`: `agent.turn.wait` is a long poll that can claim work, so a second concurrent pull to carry a flag could claim a second Turn; append and finish need a live attempt; `agent.process.retire` means the process exited. Opening a wake Turn needs `agent.turn.start {handler}`; no existing call creates a Turn for a handler. The grant gains `trigger` (`input` or `agent`).

**Services contract (`shellboy-acp-client`).** Not implemented in this change; Services follows it exactly.
1. **Pending set.** Per session, from ACP v1 AIR events. Add the task ID on `async_task_spawned` with `taskType` `shell` or `monitor`. A `taskType: turn` task is a cycle, not pending work.
2. **Ended tasks.** On `async_task_state_update` `completed`, `failed` or `stopped` for a `shell` or `monitor` task, mark it finished but keep it in the set until the agent's next cycle starts: the agent is notified of a finished task and that notification starts its next cycle.
3. **Turn end.** At every `agent.turn.finish`, send `background_pending` = the set is non-empty. Before computing it, remove every task that was already finished when the cycle being finished started.
4. **Between Turns.** With no Turn claimed, send `agent.background.report {pending}` only when non-empty-ness changes. Finished tasks stay in the set until a cycle consumes them (rule 5), so a task end alone never makes the set empty.
5. **Agent-started cycle.** When a `taskType: turn` cycle starts and no prompt is active, record the finished tasks present now as consumed by this cycle, call `agent.turn.start`, and do not read native frames until it answers.
   - `started`: the outstanding `agent.turn.wait` returns a grant with `trigger: "agent"` for that `turn_id`. Do not prompt, do not append a session update, do not deliver `instructions`. Map the cycle's updates and permission requests as for a prompt. When the cycle's task ends, remove the consumed tasks, then finish: `completed` → outcome completed, `failed` → outcome failed; usage unknown.
   - `refused: turn_active`: the cycle's frames belong to the prompt in flight (the adapter merges a prompt into the running cycle or queues it). Keep reading for that prompted Turn. Remove the consumed tasks when that cycle ends, before that Turn's finish.
   - `refused: no_live_run`, `stopping` or `recovery_wait`: send `session/cancel` for the cycle, clear the whole set, and send `agent.background.report {pending: false}`.
   - Any other error: send `session/cancel` for the cycle and keep the set; the next finish or report carries it.
6. **Cancellation.** On a cancellation observation for any Turn, send `session/cancel`; background tasks survive an interrupt. Finish with outcome cancelled and the current `background_pending`; Core ignores it when the Run was stopped.
7. **Process lifetime.** Keep the native process alive while the set is non-empty, even when the backend is resumable; Core retires the handler when the Run ends.
8. **Process exit.** When the native process exits, report `agent.process.retire` as today and clear the set; Core treats its pending work as gone.
9. **Credentials.** Pass the launch origin once; Core attributes later calls to the current claim. Do not request a new origin for a wake Turn.
10. **ACP v2 later.** `state_update.background` replaces the v1 events as the set, and running→idle with no outstanding prompt replaces `taskType: turn`. Core is unchanged.

Not verified on a live run: that every finished `shell` or `monitor` task is followed by a cycle. If none follows, the Run stays live until the next prompt's finish, Stop, or a process exit.
