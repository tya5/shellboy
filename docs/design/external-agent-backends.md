# External agent backends (#612)

## Goal and non-goals

Let a person select an external agent connection for a Thread and delegate one Turn at a time. Core still owns the Thread, Run, Turn, selected History, live preview, and reply duty. The handler owns interaction with the external agent and its session. This is the design draft for [#612](https://github.com/tya5/shellboy/issues/612), not an implementation or verification report.

Non-goals: a backend protocol or vendor SDK in Core; Model Context Protocol integration in Core; credential storage, collection, or login brokerage; shipping subscription login; auto-replies from final text; a second History or preview path; shared agent processes across Threads; a new shell service or treating external tool output as Shellboy shell executions. Existing model Threads change only at the backend dispatch point. This supersedes [#585](https://github.com/tya5/shellboy/issues/585).

## One end-to-end Turn

1. A person sends into a Thread configured for an agent connection. Core saves the input and establishes the Run and Turn through the normal admission path. First use starts the configured handler if it is not already running. Core owns one handler child per agent connection, not a user schedule or a service definition. Inspecting or editing the connection starts nothing; an explicit connection check counts as use.
2. The handler calls `agent.turn.wait`. Core answers with one eligible Turn and its captured input: exact Thread/Run/Turn identity, working directory, connection payload, instruction snapshot for session initialization, and saved `backend_session` if any. The handler starts or reattaches that Thread's agent. The handler owns one native agent process per Thread and supplies that Thread's CLI identity in the agent's environment. It starts one prompt only after obtaining the Turn. Mid-turn messages stay held at Core, then become the next prompt after Core records finish. Interrupt means cancel the current prompt, wait for its settlement or confirmed termination, then give the next eligible input as a new prompt. The prompts never overlap.
3. The handler reports text, tool calls, tool results and approvals with `agent.turn.append`. Native tools execute on the agent side. The handler owns permission policy; by default it allows requests under its configured policy, or it routes a decision through existing Thread questions when configured to ask. This is not an override of the native runner's sandbox or an authorization grant for Core commands.
4. Once the prompt settles, the handler submits `agent.turn.finish {outcome}` for that exact Turn. Core commits the result and retires the live attempt, then releases eligible held input to a fresh Turn. It does not report a Turn finished merely because the process replied or a client saw final text.
5. The external agent can explicitly run `shellboy message reply` for the original message using delegated reply authority issued by Core for the current claim. The Thread identity in the environment is not authority. Core retains the existing reply duty: its ordinary Run-end reminder/ignored settlement and reply wait behavior still apply. A finished Turn does not by itself end a still-live Run, and neither final text nor a successful finish is a reply.

## Core contract

| Boundary | Responsibility |
| --- | --- |
| Core owner | Owns one handler child per configured agent connection, regardless of Thread count. Starts it on first use (a delegated Turn or explicit check), restarts it on the next use after observed exit, and stops it at owner shutdown. Owns admissions, transitions, receipts, durable outcomes, and publication. |
| Handler | Is an IPC client. Owns one native agent process per Thread, the Thread identity in that process's environment, session lifecycle, mapping of updates and permissions, and determining when the prompt actually settled. It does not publish a competing Thread state. |
| `agent.turn.wait` | Pulls one work item from the current connection handler's queue: either a Turn claim or a connection check request. It can also return a timeout/cancellation observation without new work. Reuses the existing keyed wake/long poll and 30 s default. Claim is separate from wake; a timeout or lost transport is not permission to launch another copy. |
| `agent.turn.append` | Accepts repeated typed updates only from the current handler claim for the exact Turn/attempt. Returns cancellation or a typed refusal when the work no longer accepts appends. This is the existing live/History authority boundary, not a stream directly to Studio or TUI. |
| `agent.turn.finish` | Reports an outcome of the same claim. Core adjudicates it against the current saved fence and commits at most one terminal outcome. An acknowledgement cannot make an old outcome current. |
| `backend_session` | One nullable Thread field. The handler supplies an opaque reference; Core stores it for that Thread and never interprets it as a path, argument, credential or proof that the external session exists. The exact save/fencing boundary is an open design item below. |

### Claim acknowledgement and delegated reply authority

Core owns acknowledgement and replay. For a live handler generation, a repeated wait using the same claim operation identity returns the same grant or its current cancellation/settlement; it never grants a second execution. The handler treats repeated grants as the same work and dispatches at most one prompt for that claim, even if receipt of the grant was uncertain. Losing the handler generation is not a retry of the claim. Core also acknowledges each append by its operation identity, atomically with acceptance of that update. Exact replays return the prior disposition without republishing; reuse with different content is refused. These rules apply to live text as well as saved tool facts. After claim retirement an unresolved retry cannot create new effects.

Core issues delegated reply authority only for the exact live owner, handler generation, Thread, Run, Turn and claim. On `message reply`, Core authenticates that authority and checks the claim and original reply duty at admission. Core retires the grant when the claim is fenced or settled, the handler is lost or the owner shuts down. An old invocation cannot obtain a new claim's grant by presenting only the Thread ID, a retained process identity or a copied old grant. This is not a Shellboy shell origin; no `shell_execution` is created. How the handler makes this authority available to the native agent's CLI invocation is open; until it can bind the invocation to the exact claim, it cannot authorize the reply.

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
| `preparing` or `running` (Core) | Handler launch fails or handler exits | Existing recovery/settlement (Core) | Invalidate the claim and retain durable input/facts. A launch failure before claim has no native work to drain. After claim, handler exit alone does not prove native prompt termination. Restart the handler on next use, but withhold a successor prompt until there is evidence the exact prior execution settled or cannot continue. |
| Prior owner left active work | Owner restarts | Existing startup interruption recovery (Core); no live claim inherited | Invalidate old owner authority, keep committed facts and session reference, and leave handlers inert until use. Never resubmit an uncertain old prompt or treat an old PID as owned. Before admitting a successor, require saved settlement for the exact prompt or trustworthy confirmation that its native execution ended (for example, confirmed cleanup of the containment that owned it). If neither exists, refuse rather than overlap. Handler restart, elapsed time and IPC disconnect are not that evidence. |
| Fenced, terminal, or different owner/Thread | Late append, stale finish, repeated finish | Unchanged (Core) | Refuse stale work; an exact already-committed completion can be observed without re-applying it. No second answer or next Turn. |

## Config shape and validation

```toml
[connections.local_agent]
kind = "agent"
handler = { command = ["/path/to/handler", "--profile", "local"] }
# Handler-owned example value; Core does not interpret its meaning.
permission_policy = "ask"
```

`kind` selects the backend at the existing connection boundary. Only the `agent` variant uses `handler.command`; it is an argv array, not shell text. Validate the shared connection name/reference rules, discriminator, and a nonempty array of strings with a nonempty executable and no NUL. Reject unknown fields in the Core-owned `handler` wrapper. Every other field on the agent connection is handler-owned and passes opaquely, subject to common size/transport boundaries. Handler-level validation happens at use, including settings semantics and agent startup errors. Do not apply model HTTP/API-key/model-list validation to agent connections. Existing model declarations and validation remain unchanged. Values are not credentials; do not put secrets in opaque config or argv.

Policy lives in TOML and is adopted at the existing connection generation boundary; a save cannot retarget a live Turn. Core stores the handler-supplied session reference as a Thread record at commit. Instructions use the existing owner-backed Shellboy layer snapshot: deliver it once for a new external session, prepended to its first prompt by default. A handler can pass its own system-prompt option where supported; do not silently duplicate the same instructions or replace the agent's own instruction files. Reattaching is not itself a new session and does not resend the initial prompt. See [state policy](state-policy.md) and [connection config](config.md).

## Connection check

The neutral `agent.check {connection}` operation targets an exact configured agent connection. Core admits the person's request and puts it on the same queue as eligible Turn work: one queue per connection handler. The handler pulls a tagged check request on `agent.turn.wait`, runs the requested stage, and submits one result call for that check. Core matches the result to the exact request and handler and returns it to the requester. Core never pushes IPC; there is no second delivery path. A check never claims a Turn, uses a Thread session, or touches History. It is a diagnostic, not evidence that a later Turn will use the same configuration or succeed.

See the [connection-check decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7454160120).

| Stage | Trigger | Handler action and result |
| --- | --- | --- |
| 1. Launch and handshake | Default when a person requests a check | Start the backend and negotiate the protocol without a model call or quota use. Report whether it is launchable, whether the protocol version is supported, the declared capabilities, auth state (`signed_in`, `not_signed_in`, or `unknown`), and a diagnostic message. Use `unknown` when the backend cannot reliably report auth; never infer sign-in from a successful launch or handshake. |
| 2. Reply check | Separate, explicit person request only | Send one tiny prompt to verify that the backend returns a reply. The explicit request is consent for possible quota use. Never run it on save, periodically, as a fallback from stage 1, or automatically after stage 1 passes. Report whether an actual reply was received, separately from the stage 1 result. |

Studio shows both checks next to the connection, following the existing model-connection check placement, with distinct actions and results. Use **Try a reply** in Studio or an explicit CLI flag for stage 2; the default check is stage 1 in both clients. The exact request flag and result schema are open; neither client handles credentials.

## History and live attempts

| Handler reports | Core uses |
| --- | --- |
| Assistant text deltas | The current live attempt identity and ordinary preview notifications; save adopted text as `assistant_response` on the selected path. Preview is not permission to adopt late data. |
| Tool call | An item in `assistant_response` output, correlated by call ID using the existing tool projection. Preserve ordering of text and tool boundaries. |
| Tool result | Existing `tool_result` with the matching call ID. No shell execution ID, stdin, Shellboy raw-output file or background-shell controls for an externally run command. No spill of external shell executions. |
| Approval | Existing Thread question and reply facts when routed to a person. An automatic policy decision is correlated with its tool call, not represented as a human reply or a shell execution. Exact projection of that decision is open. |
| Finish | Ordinary Turn settlement, existing attempt-end publication and selected History readback. Existing records remain readable on failure; rejected/unconfirmed output must not look like an adopted final response. |

Studio and TUI already observe the preview-to-saved transition. Do not add backend-specific rendering, extra reads, a parallel transcript store, or fetch/replay the external transcript to fill a missing Core History record. Unsupported rewind, branch, compaction or usage-detail operations give a typed refusal or the existing `unknown` projection, as appropriate, not invented parity.

## Client changes and inert configuration

- **Picker, Studio and TUI:** The owner describes eligible connection kind; let the person select an agent connection through the existing Thread picker. Do not offer a model list, effort selector, or credential prompt for this connection merely because a model connection has one. Existing conversation layout, draft/send behavior, and output projections remain in place.
- **Studio editor, after picker:** Mock the agent connection form first. Edit kind and argv; preserve handler-owned values on an unrelated edit, and distinguish save from a check result, and expose both checks next to the connection using the model-connection pattern. Follow the existing owner-driven config result; no browser runner, backend-specific auth UI, or periodic reads. The exact opaque-settings presentation requires the editor mock and approval, not invented controls here.
- **No agent configured:** No handler, backend process, delegation waiter or new background work starts. Existing tests and model behavior are unchanged; add one causal witness that no handler starts. Planned implementation requires one nullable column and the normal IPC bump/upgrade and backup notice; this draft does not change any version, schema, or code.

## Open questions and deciding evidence

| Open design item | Fact or witness needed to settle it |
| --- | --- |
| When an adopted argv edit replaces a live connection handler | A two-Thread test on one connection plus an edit while one Turn is active: prove one connection handler, distinct native Thread environments, captured generation on active work, no duplicate claims, and no overlapping old and replacement handlers. |
| Claim/write identity and size bounds, including session reference save and ambiguous wait/append/finish replies | A fake handler drops a reply after each commit and reconnects; a stale owner/Thread cannot append; no duplicate prompt, tool result or final answer. Choose the smallest reuse of existing receipts/fences that passes without a new persistence lane. |
| Quiet cancellation delivery and native termination acknowledgement | Gate a prompt that sends no updates, interrupt or shut down, and observe cancellation on the existing wait path. Kill the handler during cancellation; demonstrate that cleanup and retirement of old ownership precede any replacement and that prompts never overlap. Record elapsed times as observations, not acceptance thresholds. |
| Exact check request flag, report fields, and which backends can attest auth without sending a prompt | A fake handler pulls a check and a Turn through the same wait path and settles each through its own result path. Verify no Turn or History change for a check, zero prompts for stage 1, `unknown` without auth evidence, and exactly one prompt after the explicit stage 2 request. Verify CLI and Studio distinguish the outcomes. |
| Transport of delegated reply authority to an exact native invocation | Gate a CLI call from the prior Turn until the next claim is live. Prove its reply is refused while a current authorized call settles the exact duty. A static Thread ID and an old grant must both fail. |
| Session-reference replacement, missing external session, and first-prompt layers when reattaching or switching connection/cwd | A fake create/reattach/missing session sequence proves which reference is committed and when. An instruction marker appears exactly once on a new session and is never resent merely because a handler reconnected. Do not silently start over with an empty session on an unresolved reference. |
| Partial tools/approvals at finish, and precise unsupported capabilities | Exercise tool call, approval, result, and late failure against existing History/live projections. Verify refusal/unknown where no exact semantic mapping exists and determine whether any approval detail fits an existing fact. |

Delivery order: this design; Core delegation with a trivial test handler; one Services backend end to end; Studio/TUI picker; Studio editor mock then implementation; more agents. A Core witness should prove send, wait, append, finish, retained/next input, and ordinary reply duty; separate witnesses cover cancellation, crash/restart, and no-agent-config. No live provider account is needed for automated checks.

## Appendix: ACP mapping (Services only)

The first handler is `shellboy-acp-client` in Services. It translates neutral Turn claims into ACP sessions and prompts; it does not expose protocol-specific commands or capability names to Core. Source and qualification references: [ACP initialization](https://agentclientprotocol.com/protocol/v1/initialization), [prompt turns](https://agentclientprotocol.com/protocol/v1/prompt-turn), [adapter findings decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7453973826), and [real-machine verification decision](https://github.com/tya5/shellboy/issues/612#issuecomment-7453981389). Adapter source snapshots inspected on 2026-12-06: [Claude](https://github.com/agentclientprotocol/claude-agent-acp/tree/2c2c6008bfbb2f510e3d5fafb7b1ef0ca94ce243), [Codex](https://github.com/agentclientprotocol/codex-acp/tree/c2fa0a4225df83c690daeff03b7834e93af54914), and [Gemini](https://github.com/google-gemini/gemini-cli/tree/8ba1fdb293b6647f5f66a0a2fe91cb590d16b6f6).

| Neutral boundary | ACP handler mapping |
| --- | --- |
| Initialize / reattach | Negotiate capabilities; `session/new` for a new Thread session, `session/load` only when supported for the saved ID (or negotiated resume equivalent). Replay is for agent reattachment, not a new stream of Core appends. Store the session identifier opaquely. |
| Run one prompt | `session/prompt` once for the claim. Even where concurrency exists, never send another prompt on that session before settlement: Claude queues, Codex v1 waits (v2 may steer), Gemini aborts the old prompt. |
| Append / cancel / finish | Translate live `session/update` text/call/result reports to appends. Answer `session/request_permission` in the handler, using existing Thread questions if configured. Translate a cancellation observation to `session/cancel` or its negotiated equivalent; finish with the settled outcome, not a send acknowledgement. |
| Connection check | Stage 1 maps launch and negotiated initialization to the neutral check result; report only auth status the adapter can actually attest, otherwise `unknown`. Stage 2 alone uses a tiny `session/prompt` to verify a reply, without touching a Thread session. |
| Native shell | The inspected Claude, Codex and Gemini paths execute their shell tools in the native agent, not via ACP `terminal/*`. Do not advertise client terminal capability as a way to redirect them. Report only their tool facts. |
| Initial instructions | Leave `CLAUDE.md` / `AGENTS.md` / `GEMINI.md` to the respective agent. Claude supports request system-prompt append; Codex appends developer instructions rather than replacing system instructions; Gemini has no request-scoped equivalent in the inspected adapter. Prepend the Shellboy snapshot to the first prompt by default; do not pass the same text twice. |

Automated tests and CI use a fake ACP agent. The separately authorized real-machine check is leader-only on the user's Mac, with `claude-agent-acp` and the user's existing Claude Code subscription login, API-key variables unset and auth source checked. That verifies a native-auth path for that run, not permission to ship third-party Claude-plan login. Login stays with the native agent; no credential brokerage or subscription feature in this design. See [Anthropic's Agent SDK guidance](https://code.claude.com/docs/en/agent-sdk/overview) and [authentication and credential use](https://code.claude.com/docs/en/legal-and-compliance#authentication-and-credential-use).
