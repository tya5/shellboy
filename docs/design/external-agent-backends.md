# External agent backends (#612)

## Goal and non-goals

Let a person select an external agent connection for a Thread and delegate one Turn at a time. Core still owns the Thread, Run, Turn, selected History, live preview, and reply duty. The handler owns interaction with the external agent and its session. This is the design for [#612](https://github.com/tya5/shellboy/issues/612) with the [#674](https://github.com/tya5/shellboy/issues/674) extension below, not an implementation or verification report.

Non-goals: a backend protocol or vendor SDK in Core; Model Context Protocol integration in Core; credential storage, collection, or login brokerage; shipping subscription login; auto-replies from final text; a second History or preview path; shared agent processes across Threads; a new shell service or treating external tool output as Shellboy shell executions. Existing model Threads change only at the backend dispatch point. This supersedes [#585](https://github.com/tya5/shellboy/issues/585).

## One end-to-end Turn

1. A person sends into a Thread configured for an agent connection. Core saves the input and establishes the Run and Turn through the normal admission path. First use starts that Thread's handler if it is not already running. Core owns one handler child per (agent connection, Thread), not a user schedule or a service definition, so one handler's exit, refusal or crash ends only that Thread's Turn ([#663](https://github.com/tya5/shellboy/issues/663)). Inspecting or editing the connection starts nothing; an explicit connection check counts as use.
2. The handler calls `agent.turn.wait`. Core answers with one eligible Turn and its captured input: exact Thread/Run/Turn identity, working directory, instruction snapshot for session initialization, and saved `backend_session` if any. The handler starts or reattaches that Thread's agent. The handler owns one native agent process per Thread, supplies the Core-issued execution origin and selected owner endpoint in its environment, and puts `shellboy` on its `PATH`. It applies the Turn's selected options before starting one prompt for the claim. Mid-turn messages stay held at Core, then become the next prompt after Core records finish. Interrupt means cancel the current prompt, wait for its settlement or confirmed termination, then give the next eligible input as a new prompt. The prompts never overlap.
   Before attempt admission, Core binds each prepared attachment manifest to the matching entry in the grant's `attachments` array. Its content starts at index 0 in that entry; ordinary model requests retain their own source positions.

3. The handler reports text, tool calls, tool results and approvals with `agent.turn.append`. Native tools execute on the agent side. The handler owns permission policy; by default it allows requests under its configured policy, or it routes a decision through existing Thread questions when configured to ask. This is not an override of the native runner's sandbox or an authorization grant for Core commands.
4. Once the prompt settles, the handler submits `agent.turn.finish {outcome}` for that exact Turn. Core commits the result and retires the live attempt, then releases eligible held input to a fresh Turn. It does not report a Turn finished merely because the process replied or a client saw final text.
5. The external agent can explicitly run `shellboy message reply` for the original message using the process execution origin, with the same admission as a running background shell of that Thread, while the issuing attempt is active. The Thread identity alone is not authority. Core retains the existing reply duty: its ordinary Run-end reminder/ignored settlement and reply wait behavior still apply. A finished Turn does not by itself end a still-live Run, and neither final text nor a successful finish is a reply.

## Core contract

| Boundary | Responsibility |
| --- | --- |
| Core owner | Owns one handler child per (agent connection, Thread) and one per connection for explicit checks. Starts a Thread's handler on that Thread's first delegated Turn and the check handler on an explicit check, restarts either on its next use after observed exit, retires idle Thread handlers if the backend supports resume, and stops all at owner shutdown. Idle non-resumable sessions stay with their original Thread until deletion or a connection change. A retired predecessor can delay only the next use of that slot. There is no pool, supervisor or restart policy. Records each handler exit status or signal as one `agent_handler_exited` diagnostic event (stderr is not retained). Owns admissions, transitions, receipts, durable outcomes, and publication. |
| Handler | Is an IPC client. Owns one native agent process per Thread, its CLI environment, session lifecycle, applying the captured options before a prompt, mapping updates and permissions, and determining when the prompt actually settled. It does not publish a competing Thread state. |
| `agent.turn.wait` | Pulls one work item from the calling handler's own queue: a Turn claim of its Thread, or (check handler) a connection check request. It can also return a timeout/cancellation observation without new work. Reuses the existing keyed wake/long poll and 30 s default. Claim is separate from wake; a timeout or lost transport is not permission to launch another copy. |
| `agent.turn.append` | Accepts repeated typed updates only from the current handler claim for the exact Turn/attempt. Returns cancellation or a typed refusal when the work no longer accepts appends. This is the existing live/History authority boundary, not a stream directly to Studio or TUI. |
| `agent.turn.finish` | Reports an outcome of the same claim. Core adjudicates it against the current saved fence and commits at most one terminal outcome. An acknowledgement cannot make an old outcome current. |
| `backend_session` | One nullable Thread field. The handler supplies an opaque reference; Core stores it for that Thread and never interprets it as a path, argument, credential or proof that the external session exists. The exact save/fencing boundary is an open design item below. |

### Handler containment and owner restart

Core starts the handler under the existing shell cleanup owner: Unix process group and lifeline, or Windows Job Object. Native agents are descendants in that same containment. Use the termination evidence Core already trusts for shell executions, not handler exit alone, IPC disconnect, or elapsed time. Agents that deliberately escape the process group or Job Object are unsupported. This reuses cleanup ownership without representing handler activity or native tools as Shellboy shell executions. Orderly shutdown closes admission before stopping and reaping handler containment. The next owner uses the usual interrupted-Turn recovery, never an old process ID or execution origin. See the [restart boundary decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7454973262).

### Pull-work acknowledgement and process origin

Core owns acknowledgement and replay. For a live handler generation, a repeated wait using the same claim operation identity returns the same grant or its current cancellation/settlement; it never grants a second execution. The handler treats repeated grants as the same work and dispatches at most one prompt for that claim, even if receipt of the grant was uncertain. Losing the handler generation is not a retry of the claim. Core applies each `agent.turn.append` once when received. A sender whose append outcome is uncertain does not resend it; it ends the Turn. Core keeps the settled steps and enters `recovery_wait`. After claim retirement an unresolved retry cannot create new effects. The same Core pull-work owner owns the check lifecycle, without a separate queue, coordinator, or retry loop.

At process launch, the handler supplies the issuing attempt’s execution origin (including Thread identity), the selected owner endpoint in the native process environment, and the `shellboy` executable on `PATH`. Reusing the process for another prompt does not grant it a new origin. The external agent uses its own shell to run `shellboy history list`, `shellboy thread get`, `shellboy message send` / `ask` / `reply`, and `shellboy wait` through the ordinary CLI and its operation-specific admission. Thread identity is attribution, not authority; the endpoint is routing, not authority. See the [agent-side CLI decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7454165491).

When the handler launches or relaunches a Thread's agent process, it requests an execution-scoped origin from Core for that Thread. Core issues the same owner-instance, Thread, Run, Turn and execution tuple plus token that it issues for a model shell. The handler passes it in the environment and the process's children inherit it as they do for a shell. The launch tuple remains fixed; it is not refreshed for later prompts. Core uses the existing exact-match origin validation and the existing operation-specific rules. This is a new issuance path, not a new reply authority mechanism or a recorded `shell_execution` for agent tools.

The origin is scoped to the attempt for which it was issued. Core retires it when that attempt is cancelled or retired, even if the process stays live or the handler lost the launch response. A reported process exit, loss of handler ownership, or owner restart also invalidates it. The handler must not use the old origin for later prompts; this does not itself start or stop the process. Issuance is not proof of a running child: the handler owns child occupancy and joins the old child before replacing it. After revocation, Core acknowledges exact exit reports while the launch admission receipt is retained. These receipts follow the ordinary time and pressure retention policy; a collected launch is not evidence that a child never ran. Core uses the ordinary exact-match validation and reply-duty rules. See the [origin-lifetime decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7463106895).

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
| `running` (Core) | Finish reports failure or uncertain outcome | Existing recovery/settlement (Core) | Preserve admitted facts and held input. Do not infer success or resend the prompt. |
| `preparing` (Core); no claim | Interrupt, Run stop or owner shutdown | `stopped` (Core) | Settle directly; there is nothing to signal or drain. Interrupt may release eligible input; Run stop and shutdown do not start a replacement. |
| `running` (Core); claim issued | Person interrupts this Turn | Cancel requested (Core) | Fence old output first; deliver cancellation on wait/append. A grant with an uncertain reply is a claim and is not assumed safe to replace. |
| Claimed Turn (Core) | Explicit Run stop or orderly owner shutdown | Cancel requested/draining (Core) | Close affected admissions, signal exact work and stop owned processes as applicable. Unlike interrupt, this does not start a replacement Turn in the stopping Run. |
| Cancel requested (Core); old prompt draining (handler) | Exact prompt settlement or confirmed termination | `stopped` or existing interruption recovery (Core) | Retire the old claim. Admit cancellation settlement, never a late success. If native stop is unconfirmed, do not launch a concurrent replacement for that Thread. |
| `preparing` or `running` (Core) | Handler launch fails or handler exits | Existing recovery/settlement (Core) | Invalidate the claim and retain durable input/facts. A launch failure before claim has no native work to drain. After claim, handler exit alone does not prove native prompt termination. Retire the old handler through the existing shell cleanup owner before starting a replacement on next use. |
| Prior owner left active work | Owner restarts | Existing startup interruption recovery (Core); no live claim inherited | Invalidate old owner authority, keep committed facts and session reference, and leave handlers inert until use. Never resubmit an uncertain old prompt or treat an old PID as owned. Use ordinary shell cleanup and startup interruption recovery before ordinary next-use admission. Do not add a durable claim marker, a per-Thread fail-closed lock, a separate termination receipt, or an explicit recovery action. |
| Fenced, terminal, or different owner/Thread | Late append, stale finish, repeated finish | Unchanged (Core) | Refuse stale work; an exact already-committed completion can be observed without re-applying it. No second answer or next Turn. |

## Handler-initiated Turns (#674)

This design builds on the per-Thread handler slot in #663. It supersedes the
attempt-scoped origin, Finish-coupled session binding, and idle retirement rules
above for agent Threads once implemented. Until then, idle observations alone
are not Core work. Do not add a shell command, notification poller, second
queue, or backend-specific mechanism to Core.

### Admission, Run lifetime, and Stop

- The current slot handler may request admission for one **already started
  autonomous cycle** in its bound session. The request is
  a neutral control fact, not user input, a prompt, a shell completion, or a
  reply. Its opaque cycle identity is scoped to that slot generation. Core uses
  its ordinary operation receipt and the exact slot/cycle binding to return the
  same disposition for a retry, never a second Turn. A replaced handler, check
  handler, copied identifier, or old-owner receipt cannot create work.
- Serialize the decision with ordinary Thread admission and Run completion.
  When eligible, save the Turn through the existing writer and bind its exact
  claim before acknowledging admission. An idle, still-live Run receives the
  Turn without moving any duty, shell, or prior execution. If the previous Run
  completed normally before admission, open a new Run in the Thread; do not
  reopen the completed Run. Native background activity alone does not hold a
  Run open and does not count as a Core-owned shell. Thus the transaction order
  decides a race with normal completion, not the time of the agent's last prompt.
- If a Turn or its cancellation drain is active, eligible ordinary input is
  already next, or the Thread is in recovery, do not splice or displace work.
  Return the existing typed `InvalidState` refusal to the handler, with no
  History append and no second Core queue. Once a claim is admitted, the
  existing hold applies to subsequent input. The handler
  uses normal append/Finish and cancellation for the granted Turn, without
  sending a second prompt or recording a synthetic message.
- Interrupt fences and drains the current claim before ordinary admission can
  continue. Run stop, Thread deletion/change of backend, or owner shutdown first
  closes admission for affected work and invalidates its authority. A late wake
  from a stopped generation cannot start a replacement Run. For Run stop, retire
  that slot generation and ensure its containment is reaped before another use;
  do not infer that uncancelled native jobs stopped from a prompt reply alone.
  Normal Run completion is not Stop: retain the idle slot and native process so
  they can observe later work. Connection replacement, deletion and owner stop
  still join containment, and handler loss leaves recoverable saved facts rather
  than replaying the old cycle.
- An autonomous Turn in a live Run uses that Run's existing reply rules, including
  explicit `message reply`, waits, and the ordinary Run-end reminder/ignored
  decisions. A new Run gains no duty from a completed, stopped or failed Run.
  Admission does not create a duty, change its owner, consume a reminder, or
  turn a successful Finish or final text into a reply. Do not wake a stopped
  Run in order to answer an old duty.

### Process authority and saved session

Issue an owner-local, opaque origin at native process launch for the exact
Thread slot, handler generation, and launch identity. It is inherited, not
refreshed between Turns, and is separate from the handler claim. It has no
permanent Run or Turn authority. On each origin-authenticated CLI call, Core
looks up the origin and resolves the slot's exact current live, uncancelled
claim; derive Thread/Run/Turn from that claim, not caller-supplied IDs or the
launching Turn. Apply the usual operation-specific admission and fence the
resolved claim at the side-effect boundary. An operation admitted in one Turn
cannot migrate to a successor if it races settlement. No live claim means no
agent CLI authority; the credential cannot open a Turn. This is process-scoped
trust, not a separate origin for each native tool invocation. Retire the origin on launch exit, slot retirement or owner loss, not on normal
Turn settlement; cancel still fences the current claim immediately. Read-only
or out-of-process access under separate existing authority does not change.

On open or reattach the exact current handler binds the opaque session reference
in the existing `thread.backend_session` field through the ordinary Thread
writer, with the profile and reasoning-epoch fences used by Finish. Confirm
that write before a first prompt or output is authorized. Otherwise, a handler
lost between prompt and Finish could leave the next attach without the reference,
leading it to open a replacement session and repeat the native-tool instructions.
Repeating the same bind recovers its receipt; a mismatched or stale bind cannot
replace an existing reference. Keep the binding through cancellation,
failure and handler loss, independent of the last attempt. After containment is
reaped, a replacement can reattach on ordinary next use, without replaying an
uncertain old prompt. A missing or unresumable known session is a visible
recovery outcome, not authority to open an empty one. Intentional backend change
can clear the old binding through existing settings admission. Do not store
native history or origin credentials with the session reference.

### Prompt admission versus autonomous activity

One native busy cycle is one Turn. If the handler sees a cycle start without
an open prompt, it asks Core to admit a handler-initiated Turn. Core refuses if
a Turn is already running or input is held; once admitted, normal input hold
prevents further prompts until that Turn settles. A purely autonomous cycle
that Core did not admit does not publish content or permissions to Core.

An idle snapshot is not a reservation. If a prompt races a native autonomous
start and the agent merges the prompt into that cycle, the whole cycle belongs
to the prompted Turn. Route its output, permissions, and settlement through
that prompt's claim. Do not use a lifecycle bookend to discard part of an
already prompted cycle or to create a second Turn. Core does not implement a
wire-specific detector, an idle-only precondition, or a read-priority workaround.
The Services first slice keeps reading and logs purely autonomous lifecycle
metadata only; it does not forward a purely autonomous cycle before admission
exists. The [earlier wire analysis](https://github.com/tya5/shellboy/issues/674#issuecomment-7719382071)
explains the race; the [adopted decision](https://github.com/tya5/shellboy/issues/674#issuecomment-7720150556)
defines ownership when the agent merges a prompt.

### First-session instructions

Capture the usual owner-backed instruction layers for a genuinely new session,
with the neutral Shellboy roles, CLI and explicit reply rules. Include the
applicable parts of the [Agent Guide](../guides/agent-guide.md). Describe the
agent's own tools as native and tell it to use its own command tool to invoke
`shellboy` for ordinary CLI operations. Do not send
model-only instructions about the shell function, `execution_id` returned by
that function, or `background:true`. Do not replace native instruction files or
invent an agent CLI shell launch command. The model preamble remains unchanged.

Install the snapshot once with session initialization when supported, otherwise
prepend it once to the first prompt. Binding is not proof the first prompt or
its instructions were delivered. For the first-prompt-only path, use the exact
first-prompt claim and receipt: a proven-unsent first prompt can still carry the
snapshot; after uncertain delivery do not retry or re-inject it just because the
handler restarted. If the handler cannot attest a usable initialized session,
report recovery rather than silently omitting the snapshot or opening a new
session. Ordinary reattachment does not send it again.

### Acceptance evidence

Implemented instruction capture selects the admitted backend's preamble from
Core's shared guidance, preserves the Turn's frozen file layers across a
backend switch, and records the effective head before handing it to the
consumer. The fake grant checks native CLI reply guidance and the absence of
model-only tool instructions.

Pre-prompt binding uses `agent.session.bind` under the live handler claim.
The fake-handler witnesses cover identical and conflicting binds and recovery
after owner loss before Finish. First-session delivery once and omission on
reattach still require a native-peer witness. Admission and live-claim authority
remain design-only: their witnesses must cover a native follow-up without
another prompt, live-Run admission and normal completion, Stop and active/held
work, old-generation replay, and explicit CLI reply only under a live claim.

## Config shape and validation

```toml
[connections.local_agent]
kind = "agent"
handler = { command = ["/path/to/handler", "/path/to/native-agent", "--permission-policy", "ask"] }
```

`kind` selects the backend at the existing connection boundary. An agent connection has only `kind` and `handler.command`. The command is an argv array, not shell text. Core validates the shared connection name/reference rules, discriminator, and a nonempty array of strings with a nonempty executable and no NUL. Reject unknown fields on the agent connection and in its handler wrapper. Pass the argv directly to the one handler process for the connection. The handler owns its argument syntax, including the native agent command and flags such as permission policy, and validates it at use. Core neither splits those arguments nor passes separate opaque settings. Do not apply model HTTP/API-key/model-list validation to agent connections. Existing model declarations and validation remain unchanged. Do not put secrets in argv. See the [argv decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7455209900).

Handler policy is stored in the TOML argv and is adopted at the existing connection generation boundary; a save cannot retarget a live Turn. Core stores the handler-supplied session reference as a Thread record before prompting. First-session instructions include the [Shellboy Agent Guide](../guides/agent-guide.md) and the existing owner-backed Shellboy layer snapshot. Deliver them once for a new external session, prepended to its first prompt by default. A handler can pass its own system-prompt option where supported; do not silently duplicate the same instructions or replace the agent's own instruction files. Reattaching is not itself a new session and does not resend the initial prompt. See [state policy](state-policy.md) and [connection config](config.md).

### Connection capabilities

On handler connect and on check, the handler declares a neutral capability set for that connection (for example `cwd_change`, `resume`, `rewind`, `branch`, `model_options`, supported usage fields, and `mid_turn_input`). Core retains the latest declaration for the current connection generation and exposes the same facts to Studio and TUI through the owner. A declaration from a superseded configuration or handler is stale and cannot overwrite current facts. Viewing the facts does not start a handler or request a check. Retain at most the latest set for each configured connection; there is no durable cache or periodic probe.

The existing settings admission decides capability-gated settings edits from the stored set for the **resulting connection**, within the [ordinary settings writer](../../src/control/db.rs#L2227). If an edit changes both connection and cwd, the destination governs; a successful connection change starts a new backend session on the next prompt. On a resulting agent connection, a cwd change requires `cwd_change=true`. An explicit negative returns a typed unsupported reason; a missing or stale set returns a typed refusal with “Capabilities not known yet; run Check connection.” A refusal leaves the entire edit unapplied. A resulting model connection uses existing model admission. Studio and TUI use the same facts for controls. Core never forwards a settings edit, starts a handler for it, or runs another capability check after dispatch. See the [capability declaration decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7455418459) and the [settings admission decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7455544612).

### Selectable options

The handler reports agent-declared options in neutral form: option ID, display label, and allowed values. A connection check result is one way to carry these declarations. The Thread stores chosen values opaquely, like the existing model selection. Core captures them for the next prompt; the handler applies them before starting that prompt, never to a prompt already running. Only declared options and values are offered; unsupported or no-longer-allowed selections must not be silently substituted. The exact storage representation and reporting of changed declarations are open. See the [model and mode selection decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7454218313).

## Connection check

The neutral `agent.check {connection}` operation targets an exact configured agent connection. Core admits the person's request and puts it on the connection's check handler queue, which never holds Turn work. The handler pulls a tagged check request on `agent.turn.wait`, runs the requested stage, and submits one result call for that check. Core matches the result to the exact request and handler and returns it to the requester. Core never pushes IPC; there is no second delivery path. A check never claims a Turn, uses a Thread session, or touches History. It is a diagnostic, not evidence that a later Turn will use the same configuration or succeed.

Core assigns one request ID to the admitted check and binds it to the connection and stage. Re-asking with the same identity recovers the current disposition; do not enqueue again. A repeated pull from the same live handler recovers the same check, and the handler runs that ID at most once. An exact result is accepted once; a lost delivery or result acknowledgement can be recovered by replaying the saved disposition, including a result already delivered to the requester. A different stage or request under that identity is refused. If a stage-2 check has been granted and execution or its result is lost, report **uncertain**, not failed or eligible to run again. A replacement handler never reruns it on the original consent. A fresh stage-2 attempt requires a new explicit person request. No automatic retry, including on disconnect or restart. See the [connection-check decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7454160120).

| Stage | Trigger | Handler action and result |
| --- | --- | --- |
| 1. Launch and handshake | Default when a person requests a check | Start the backend and negotiate the protocol without a model call or quota use. Report whether it is launchable, whether the protocol version is supported, the declared capabilities, auth state (`signed_in`, `not_signed_in`, or `unknown`), and an optional typed `launch_failure`: `not_found`, `not_executable`, or `exited` with exit code or signal. Launch failure facts never include argv or process output. Use `unknown` when the backend cannot reliably report auth; never infer sign-in from a successful launch or handshake. |
| 2. Reply check | Separate, explicit person request only | Send one tiny prompt to verify that the backend returns a reply. The explicit request is consent for possible quota use. Never run it on save, periodically, as a fallback from stage 1, or automatically after stage 1 passes. Report whether an actual reply was received, separately from the stage 1 result. |

Studio shows both checks next to the connection, following the existing model-connection check placement, with distinct actions and results. Use **Try a reply** in Studio or an explicit CLI flag for stage 2; the default check is stage 1 in both clients. The exact request flag and result schema are open; neither client handles credentials.

## History and live attempts

| Handler reports | Core uses |
| --- | --- |
| Assistant text deltas | The current live attempt identity and ordinary preview notifications; save adopted text as `assistant_response` on the selected path. Preview is not permission to adopt late data. |
| Tool call | An item in `assistant_response` output, correlated by call ID using the existing tool projection. Preserve ordering of text and tool boundaries. |
| Tool result | Existing `tool_result` with the matching call ID. No shell execution ID, stdin, Shellboy raw-output file or background-shell controls for an externally run command. No spill of external shell executions. |
| Approval | Existing Thread question and reply facts when routed to a person. An automatic policy decision is correlated with its tool call, not represented as a human reply or a shell execution. Exact projection of that decision is open. |
| Finish and available attempt usage | Ordinary Turn and attempt settlement, existing attempt-end publication and selected History readback. Existing records remain readable on failure; rejected/unconfirmed output must not look like an adopted final response. |

The handler translates adapter evidence attributable to the exact attempt into the existing neutral usage projection: input, output, cached input, reasoning and other supported token counts. Agent-reported cost is not recorded. Core validates and records those facts with ordinary attempt settlement, using the same usage projection as the [model attempt writer](../../src/model/request_path.rs#L870). Analytics and Studio use ordinary usage readback; there is no separate agent ledger. Preserve reported zeroes, leave unavailable fields unknown, and never estimate values or assign cumulative session totals to a single attempt. See the [usage decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7455283918).

Studio and TUI already observe the preview-to-saved transition. Do not add backend-specific rendering, extra reads, a parallel transcript store, or fetch/replay the external transcript to fill a missing Core History record. Unsupported rewind, branch, compaction or usage-detail operations give a typed refusal or the existing `unknown` projection, as appropriate, not invented parity.

## Client changes and inert configuration

- **Picker, Studio and TUI:** The owner describes eligible connection kind; let the person select an agent connection through the existing Thread picker. Show the handler-declared options where the model picker is today; show no option controls if none are declared. Do not fall back to the model connection's model list, effort selector, or credential prompt. Existing conversation layout, draft/send behavior, and output projections remain in place.
- **Studio editor, after picker:** Use one handler-neutral External agent provider and one Command field for the full `handler.command`, including the executable and all arguments. Templates only prefill the field; Custom command leaves it empty. Do not split out handler flags or native agent arguments, show an Adapter row, or probe for the handler separately. Report a missing handler in the connection check result. Saving arguments and checking the saved connection are separate. Use the existing model-connection pattern and owner-driven config results; no browser runner, backend-specific auth UI, or periodic reads. See the [Studio editor decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7455229200).
- **No agent configured:** No handler, backend process, delegation waiter or new background work starts. Existing tests and model behavior are unchanged; add one causal witness that no handler starts. Planned implementation requires one nullable column and the normal IPC bump/upgrade and backup notice; this draft does not change any version, schema, or code.

## Open questions and deciding evidence

| Open design item | Fact or witness needed to settle it |
| --- | --- |
| When an adopted argv edit replaces a live Thread handler | A two-Thread test on one connection plus an edit while one Turn is active: prove one handler per Thread, captured generation on active work, no duplicate claims, and no overlapping old and replacement handlers for a Thread. |
| Claim/write identity and size bounds, including session reference save and ambiguous wait/append/finish replies | A fake handler drops a reply after each commit and reconnects; a stale owner/Thread cannot append; no duplicate prompt, tool result or final answer. Choose the smallest reuse of existing receipts/fences that passes without a new persistence lane. |
| Quiet cancellation delivery and native termination acknowledgement | Gate a prompt that sends no updates, interrupt or shut down, and observe cancellation on the existing wait path. Kill the handler during cancellation; demonstrate that cleanup and retirement of old ownership precede any replacement and that prompts never overlap. Record elapsed times as observations, not acceptance thresholds. |
| Exact check request flag, report fields, and which backends can attest auth without sending a prompt | A fake handler pulls a check and a Turn through the same wait path and settles each through its own result path. Verify no Turn or History change for a check, zero prompts for stage 1, `unknown` without auth evidence, and exactly one prompt after the explicit stage 2 request. Drop the pull/result replies and lose the handler after granting stage 2: prove replay of a recorded result or uncertainty, never a second prompt on the same consent. Verify CLI and Studio distinguish the outcomes. |
| Owner restart during a delegated prompt | With a fake handler and a live contained descendant, stop or lose the owner while the prompt is active. Observe the existing shell cleanup disposition for the process group and lifeline on Unix or Job Object on Windows, and ordinary startup interruption recovery of the old Turn. Verify the old origin is retired, the old prompt is not replayed, and new eligible work can start without overlap or a separate recovery action. Use process and Turn events, not elapsed time, to establish ordering. |
| Agent-side CLI endpoint reachability under native sandbox policy | In an adapter witness, the agent resolves `shellboy` and reaches the selected owner from its own shell without disabling sandboxing or widening unrelated access. Identify any narrowly scoped supported configuration, or report the adapter cannot perform the operation. Keep this separate from the process-origin lifecycle test. |
| Selectable-option persistence and per-adapter support | Start a prompt, save a changed value, then start the next prompt. Prove the running prompt keeps its original selection, the next uses the saved allowed value, and a backend declaring no options leaves the picker empty. Determine the smallest representation consistent with the schema scope. |
| Process origin issuance and retirement | Demonstrate an explicit reply to an open duty during the issuing attempt. After attempt settlement or cancellation, a reported exit, loss of handler ownership, or owner restart, the old origin must fail the usual exact-match check; a replacement gets a fresh execution origin. Verify Thread identity alone grants no write authority. |
| Session-reference replacement, missing external session, and first-prompt layers when reattaching or switching connections | A fake create/reattach/missing session sequence proves which reference is committed and when. An instruction marker appears exactly once on a new session and is never resent merely because a handler reconnected. Do not silently start over with an empty session on an unresolved reference. |
| Connection capability admission | Verify a cwd-only edit on an agent connection succeeds only with a current `cwd_change=true` declaration. An explicit negative returns unsupported; missing and stale sets return the Check connection guidance. In a combined connection + cwd edit, test switching from a denying connection to an allowing one and the reverse: the resulting connection decides, and a refusal leaves both fields unchanged. Verify a successful switch starts a fresh session only on the next prompt, no settings edit starts a handler or enqueues work, and an explicit check can publish fresh facts without creating a Thread session. |
| Usage through ordinary attempt settlement | Have a fake handler report exact attempt usage with a known nonzero field, a known zero, and other fields unavailable. After settlement, read the attempt and ordinary Analytics usage: supplied values are retained and missing values remain unknown. A second attempt whose adapter reports only cumulative session totals must not acquire per-attempt values from them. Replay finish and verify no double accounting. |
| Partial tools/approvals at finish, and precise unsupported capabilities | Exercise tool call, approval, result, and late failure against existing History/live projections. Verify refusal/unknown where no exact semantic mapping exists and determine whether any approval detail fits an existing fact. |

Delivery order: this design; Core delegation with a trivial test handler; one Services backend end to end; Studio/TUI picker; Studio editor mock then implementation; more agents. A Core witness should prove send, wait, append, finish, retained/next input, and ordinary reply duty; separate witnesses cover cancellation, crash/restart, and no-agent-config. No live provider account is needed for automated checks.

## Appendix: ACP mapping (Services only)

The first handler is `shellboy-acp-client` in Services. It translates neutral Turn claims into ACP sessions and prompts; it does not expose protocol-specific commands or capability names to Core. Source and qualification references: [ACP initialization](https://agentclientprotocol.com/protocol/v1/initialization), [prompt turns](https://agentclientprotocol.com/protocol/v1/prompt-turn), [adapter findings decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7453973826), and [real-machine verification decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7453981389). Adapter source snapshots inspected on 2026-12-06: [Claude](https://github.com/agentclientprotocol/claude-agent-acp/tree/2c2c6008bfbb2f510e3d5fafb7b1ef0ca94ce243), [Codex](https://github.com/agentclientprotocol/codex-acp/tree/c2fa0a4225df83c690daeff03b7834e93af54914), and [Gemini](https://github.com/google-gemini/gemini-cli/tree/8ba1fdb293b6647f5f66a0a2fe91cb590d16b6f6).

Studio's Claude Code, Codex, and Gemini CLI templates have protocol-neutral names and only prefill the full Command: `shellboy-acp-client claude-agent-acp`, `shellboy-acp-client codex-acp`, and `shellboy-acp-client gemini --acp`, respectively. The Services entry point defines the boundary between native agent arguments and handler flags; its parser supplies native argv and parsed policy to the ACP client library. Neither Studio nor Core interprets those flags.

| Neutral boundary | ACP handler mapping |
| --- | --- |
| Connection capabilities | Declare `cwd_change=false`: ACP cannot change a session's cwd, so refuse Thread cwd changes without reopening or replacing the session. Declare `resume` only if the native agent advertises `loadSession`. A different handler may declare `cwd_change=true` without a Core or UI change. |
| Initialize / reattach | Negotiate capabilities; `session/new` for a new Thread session, `session/load` only when supported for the saved ID (or negotiated resume equivalent). Replay is for agent reattachment, not a new stream of Core appends. Store the session identifier opaquely. |
| Run one prompt | `session/prompt` once for the claim. Even where concurrency exists, never send another prompt on that session before settlement: Claude queues, Codex v1 waits (v2 may steer), Gemini aborts the old prompt. |
| Append / cancel / finish | Translate live `session/update` text/call/result reports to appends. Answer `session/request_permission` in the handler, using existing Thread questions if configured. Translate a cancellation observation to `session/cancel` or its negotiated equivalent; finish with the settled outcome, not a send acknowledgement. |
| Connection check | Stage 1 maps launch and negotiated initialization to the neutral check result; report only auth status the adapter can actually attest, otherwise `unknown`. Stage 2 alone uses a tiny `session/prompt` to verify a reply, without touching a Thread session. |
| Attempt usage | Use adapter-specific evidence such as Claude Agent SDK usage exposed in `_meta` only when it identifies the exact attempt. Context occupancy and cumulative session cost from `usage_update` are not per-attempt totals. |
| Selectable options | Map advertised `configOptions` to neutral option IDs, labels and allowed values. Apply choices via `session/set_config_option` or `session/set_mode` before the next prompt where supported. Verify actual support per adapter; do not infer it from the protocol alone. |
| Native shell | The inspected Claude, Codex and Gemini paths execute their shell tools in the native agent, not via ACP `terminal/*`. Do not advertise client terminal capability as a way to redirect them. Report only their tool facts. |
| Initial instructions | Leave `CLAUDE.md` / `AGENTS.md` / `GEMINI.md` to the respective agent. Claude supports request system-prompt append; Codex appends developer instructions rather than replacing system instructions; Gemini has no request-scoped equivalent in the inspected adapter. Prepend the Shellboy Agent Guide and layer snapshot to the first prompt by default; do not pass the same text twice. |

Automated tests and CI use a fake ACP agent. The separately authorized real-machine check is leader-only on the user's Mac, with `claude-agent-acp` and the user's existing Claude Code subscription login, API-key variables unset and auth source checked. That verifies a native-auth path for that run, not permission to ship third-party Claude-plan login. Login stays with the native agent; no credential brokerage or subscription feature in this design. See [Anthropic's Agent SDK guidance](https://code.claude.com/docs/en/agent-sdk/overview) and [authentication and credential use](https://code.claude.com/docs/en/legal-and-compliance#authentication-and-credential-use).
