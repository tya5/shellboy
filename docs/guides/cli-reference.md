# CLI reference

[Guide index](README.md) · [Agent Guide](agent-guide.md) · [Configuration](configuration.md)

`chat` is the interactive line client (see [Interactive chat client](#interactive-chat-client-242)). Conversation/execution-control subcommands send local RPC to an already running owner; they never start it automatically. `shellboy` without arguments attaches its TUI to the selected local owner in an interactive terminal, or starts detached `serve` if no owner is running. The owner tables below describe the current operations and `attach` alias in `src/cli.rs` / `src/protocol.rs`. `protocol schema`, `docs`, `startup` and `rag` are standalone commands requiring no owner; see [retrieving guides](docs.md) and [document/history search](rag.md) for syntax/results. The model has one tool, shell; these commands run inside that shell.

## CLI contract version

`shellboy protocol cli-contract` prints the local executable's current CLI contract number as one decimal integer followed by a newline. It does not contact an owner. Add `--require-cli-contract N` to every command that depends on that exact contract, for example `shellboy --require-cli-contract 2 status`. An invalid or different number is rejected before dispatch; an older executable that does not recognize the option also refuses the command. Without the option, invocation is unchanged. The CLI and owner still require an exact native IPC match.

A mismatch uses the command's usual argument-error output and exit status, with `invalid_argument` and numeric `required_cli_contract` and `current_cli_contract` error details. No command may have been applied.

Bump the Core-owned number only when documented CLI behavior changes incompatibly: this includes flags, stdin/stdout shapes, result and error fields or their meaning, and exit statuses. Additive CLI changes and native-only IPC changes do not bump it. Every Core change touching the CLI surface must state whether it changes the CLI contract so review can check the decision.

## Output framing

| Mode | What to read |
| --- | --- |
| Ordinary owner RPC | One JSON response on stdout per invocation, including typed errors. Check `ok` before consuming `result`; there is no `--json` switch to enable this. |
| `chat` / `chat --json` | Human-readable text by default; with `--json`, a stream of one JSON event per line, not one RPC response for the session. |
| `handler connect` | One native request per stdin line, one native response per stdout line. |
| `protocol schema` | The JSON schema itself on stdout, not a `result` envelope. |
| `exec` | The validated result on stdout when available, JSON diagnostics on stderr, and `exec`-specific exit codes. Do not look for an RPC envelope in its output. |

## Standalone commands

```bash
shellboy docs list --parent shellboy
shellboy docs search --query 'subagent'
shellboy docs get --id shellboy/delegation
shellboy startup --last 5
shellboy rag --help
shellboy docs source add --name team --path ./handbook
shellboy docs search --source team --query 'recovery'
shellboy docs index --source shellboy --dry-run
shellboy rag search --scope history --query 'recovery' --mode keyword
```

`startup --last N` defaults to 5 and accepts 1–20. It reads only allowlisted stage fields from the owner log, bounded to 16 MiB across at most 64 current/rotated files; its `records_may_be_missing` warning means absent records are not zero. `docs` reads same-version English guides embedded in the executable without an API; folders registered with the running owner add their own Markdown without translation. `rag` searches registered documents, guides, and explicitly selected history scopes without starting a generative model. The `docs source` commands use the [running owner's registry over IPC](docs.md#edit-the-running-owners-registry-over-ipc). Standalone JSON has no owner operation_id; `--operation-id` is ignored. RAG partial failures return `ok:false` alongside partial results; inspect per-scope errors.

`docs get --id ID [--section SECTION]` reads the guide or one named section.
For the live registry, `docs source get --name NAME` reads a registration and
`docs source update --name NAME --path PATH` changes its folder. See the
[Docs guide](docs.md#edit-the-running-owners-registry-over-ipc) for the other registry commands.

`rag --db PATH` selects only the knowledge database (default `DATA_DIR/rag.db`),
not the owner or history data directory. `rag source list` lists registered
knowledge sources; `rag source add PATH --name NAME --portable` resolves `PATH`
relative to the knowledge database's directory. `rag ingest --id ID --source-file PATH
--kind KIND (--text-file PATH | --text-stdin) [--metadata-file PATH]` stores text
supplied by the caller. `rag search --shared NAME=PATH` reads shared snapshots
instead of `--scope` (up to four; no `--cursor`); `rag get --ref REFERENCE`
reads a saved search reference. See the [RAG guide](rag.md) for selection and
input examples. `rag index` and `rag search` default to `--mode keyword`;
search defaults to `--limit 10` and get to `--limit-bytes 16384`.

## Common syntax and connection

`shellboy status` lists saved work. From a model it defaults to the caller's Thread; from an ordinary external terminal it covers all Threads. Explicit `--run RUN` filters membership in that Run without including work from other Runs. Combined `--thread THREAD` applies both conditions. `--all` includes terminal work without widening Thread scope. `--state failed` and similar exact native-state matches can retrieve terminal states.

```sh
shellboy status --limit 50
shellboy status --run RUN --all
shellboy status --thread THREAD --state failed --since 2026-10-25T00:00:00Z
```

`--since` is an inclusive lower bound on saved `activity_at`, not the time of the latest live state transition. `status` has no `--until` flag.

`items[].targets` contains typed operations to get/read targets. `filters` contains normalized conditions; `next_cursor` continues the same conditions. State updates/deletion alone do not expire the cursor. Items created after the initial watermark require a fresh list without a cursor. Reordering after updates can duplicate or miss entries. Different owner instance, scope, conditions, or cursor version produces `cursor_expired`: restart from the beginning. Mid-pagination limit changes within 1–200 are allowed. `fingerprint` identifies the normalized query and returned durable page, not an immutable multipage snapshot. `observed_at` is query time, not guaranteed simultaneous observation of live OS processes or standalone RAG. `activity_at` is the maximum saved creation/start/end/request-update time, not an unrecorded state-transition timestamp. Thread `current_model` is current configuration; attempt `attempt_model` is the model selected for the request. An external agent attempt can also include `reported_selection` (`model`, its `model_name` as the agent labelled it at that time, and/or `effort`): the last values the agent reported for that attempt. A difference is not a failure and an absent value is unknown.

The default seeks pending states; `--all` and terminal `--state` requests also seek their selected states. Zero items does not mean Threads or history disappeared. An explicit `--since` filter can still walk the selected state partitions rather than stopping after a page of candidates. Run-scoped model attempts can walk the selected Run's Turns and their attempts, not other Runs. The default interactive Thread page seeks the selected Thread for both page keys and its first-page watermark. Continuations still enforce the initial source-time ceiling. Rejected candidates can add work bounded by the selected Thread's rows, not other Threads' history (tracked in #676). Use `shellboy index status` for indexes, `shellboy rag status` for standalone stores, and `shellboy docs get --id shellboy/agent-guide` for instructions.

```text
shellboy [--data-dir PATH] [--config PATH] [--operation-id ID] <group> <operation> [flags]
shellboy --help
shellboy <group> <operation> --help
shellboy --version
```

Global flags may also follow subcommands. `--data-dir` selects owner storage, not work cwd. For owner commands, `--data-dir` wins; otherwise an explicit `--config` selects its `data_dir` (or the OS default if omitted). Explicit selection uses the directory's published endpoint, not inherited routing. With neither flag, the CLI uses `SHELLBOY_DATA_DIR` and its inherited route when available, otherwise the OS default. The CLI does not adopt live settings from the selected file. `--config` still selects TUI startup settings, standalone config init/check, and standalone RAG embedding settings. See [OS paths](configuration.md#locations-and-precedence).

The CLI automatically uses `SHELLBOY_*` context injected into the model shell. Do not display, copy, or manually generate origin tokens. Choosing another data directory does not inherit this context. Even when `--thread` is optional, external terminals have no current Thread: specify it. Omission resolves to the authenticated caller's Thread, never silently to the TUI's selected Thread.

### List scope and continuation

| Command | Default scope and how to change it | Completion |
| --- | --- | --- |
| `artifact list`, `shell list` | Whole owner, even in a model shell; pass `--thread THREAD` to narrow to one Thread. | Follow `result.next_cursor`. |
| `status` (saved work) | Calling Thread from a model, whole owner from an ordinary external terminal. Use `--thread THREAD` for an exact Thread or `--run RUN` for an exact Run. For an owner-wide read use the external terminal without either selector; `--all` is not a scope switch. | Follow `result.next_cursor`. |
| `schedule list`, `service list` | Calling Thread from a model; explicit `--thread THREAD` required externally. Supply another Thread ID to switch; no owner-wide mode. | Complete `result.items` array for that kind. Admission caps schedules and services at 64 combined per Thread; no cursor. |
| `context list`, `compact list`, attachment discovery (`attachment list`) | Calling Thread from a model; explicit `--thread THREAD` required externally. Supply another Thread ID to switch; no owner-wide mode. | `context list` and `attachment list` continue with `result.next_cursor`. `compact list` is a bounded observation, not an exhaustive scan. |
| `history list` | Explicit `--thread THREAD` is required even in a model shell. Reads that Thread's selected path; no owner-wide mode. `--since` compares saved node creation time inclusively, not when the node joined this path. No `--until`. | Follow `result.next_cursor`. |
| `message list --reply-state awaiting` | Whole owner's pending requests without a direction selector. Narrow with `--owed-by-thread THREAD`, `--to NAME`, or `--asked-by-thread THREAD` as described under Messages. | Follow `result.next_cursor`. |
| `run list`, `turn list` | Exact IDs, not a Thread listing. Use `status` to discover saved work. | One bounded batch in request order, omitting missing IDs; no cursor. |

Where a list provides `next_cursor`, repeat the request with the same target and
filters and pass that value as `--cursor`, even if the page is empty. Stop when
it is absent or null. Do not mistake a bounded observation for a complete list.

### When an owner must be running

| Command | Requirement for the selected data directory |
|---|---|
| Owner RPCs such as `status`, `thread list`, `thread export`, `message send`, `wait`, and `shutdown`; also `exec` and `chat` | An owner must already be running. These commands do not start one. |
| `config get/set`, `credentials set/clear`, `connection test` | A running owner must be present. These operate through that owner and reject `--config` rather than selecting another file. |
| `docs list/get/search`, `docs index`, `startup`, `rag`, `protocol schema`, `config init/check`, `thread request` | Standalone; no running owner needed. `thread request` inspects the saved database directly. |
| `docs source list/get/add/update/remove` | Reads or edits the running owner's global Docs registry; never edits the configuration file. |
| `docs source remove --name NAME [--expected-path PATH]` | Unregister a saved folder. When supplied, `PATH` must equal the stored path; a mismatch returns `state: "changed"`, `removed: false`, and `written: false`. |
| `shellboy --data-dir COPY storage check` | Check only a copy of the stopped data directory on another volume. Stop the owner before copying, preserve the original, and explicitly select the copy. Opening the copy can recover its WAL. |
| `storage vacuum`, `storage clear --logs` | Standalone maintenance; the owner must be stopped so the command can acquire the data-directory lock. Vacuum also refuses invocation from inside Shellboy. |
| `serve`, `shellboy` with no subcommand | `serve` starts an owner and requires an explicit `--data-dir`; it cannot claim one already locked. The native TUI attaches to an existing owner or starts detached `serve` only on confirmed absence. |

### ID arguments and unique prefixes (#325)

Target arguments for Threads, messages, Runs, and shell executions accept the exact full ID or an exact prefix of 8–35 characters. A full 36-character ID is passed through unchanged. The owner reads at most nine ordered rows from the existing lookup-key range before filtering tombstones. A range with fewer than nine rows is complete: zero visible matches returns `not_found`, one returns the full ID, and two or more are rejected as ambiguous with at most eight candidates. If nine rows were read, the result is rejected as `prefix_too_short` with visible candidates (up to eight), even if only one or none is visible; add more characters rather than treating a truncated scan as unique. Seven-character (or shorter) nonempty prefixes and values longer than a full ID are rejected before lookup. Matching is case-sensitive and never fuzzy. An empty string is not an ID: the resolver passes it through unchanged so each command retains its existing empty-value meaning (for example, `thread set --parent-thread ''` detaches); commands that reject empty IDs continue to reject them. Non-empty values shorter than eight characters are rejected. When `message reply` prefix resolution returns `not_found`, the error also includes up to 16 pending duty IDs from the caller Thread; other commands keep plain `not_found`. `thread request` inspection is an offline database read and does not use the owner resolver, so its IDs must remain full IDs. The CLI resolves each prefix through owner capability `id.resolve`; the target request still contains the resolved full ID. An owner without that advertised capability rejects short prefixes with a typed `invalid_argument` naming `id.resolve`, while full IDs continue to work.

Replace example `THREAD` / `NODE` / `RUN` / `TURN` / `EXECUTION` / `MESSAGE` / `ATTACHMENT` with returned IDs. A Run is an execution lifetime; a Turn is an instruction/response unit; execution identifies a shell; node identifies immutable history; message tracks acceptance/assignment.

## JSON, exit codes, and replay

Ordinary JSON commands write one JSON line to stdout; help/version use ordinary text. Ordinary RPC commands report whether the request succeeded; `exec` and `chat` also encode the outcome of the work they observe.

| Exit | Ordinary JSON CLI | `exec` | `chat` |
|---|---|---|---|
| `0` | Request succeeded, including a successful `wait` that reports timeout or `recovery_wait`; inspect `result` | Success, including a saved empty end message | Every submitted message ended normally |
| `1` | Syntax, RPC, or connection failure | Not an `exec` outcome | Syntax or ordinary CLI preflight failure, such as owner-side ID resolution |
| `2` | Not an ordinary JSON command outcome | Invalid input or unsupported input Schema | Invalid arguments |
| `3` | Not used | JSON or Schema validation failed after the allowed repairs | Not used |
| `4` | Not used | Recovery wait, held/stopped/failed work, or unavailable result | At least one message held, stopped, failed, or entered recovery wait |
| `5` | Not used | Wait timed out or was interrupted; the client does not stop the target | At least one wait timed out; takes precedence over `4` |
| `6` | Not used | Missing/incompatible owner, transport, protocol, or output failure, including output bounds | Any owner API error (including owner absence), transport failure, or output failure |

If a reply is lost, `details.read_only=true` identifies a nonmutating operation. Get/list/search/preview/status create no receipt and recompute current values even with the same operation ID. After disconnect, reissue the same command/filters, but semantic query embedding may charge again. `wait` is not read-only because it may save the caller's waiting state.

```json
{"protocol_version":N,"operation_id":"INSTANCE:NONCE","ok":true,"result":{"accepted":true}}
```

```json
{"protocol_version":N,"operation_id":"INSTANCE:NONCE","ok":false,"error":{"code":"invalid_state","message":"...","hint":"...","details":{}}}
```

`hint` / `details` are optional; success has no error and failure has no result. Errors before communication can have an empty operation_id. The whole protocol frame is limited to 8MiB. Owner and CLI must use the current protocol version (the current version is stated in the handshake section below); `Welcome` advertises capabilities after the version check; there is no older-owner fallback.

### RPC JSON Schema (#244)

To check which RPC fields and operations an integration can use, run
`shellboy protocol schema` with the binary you are integrating. For shell
argument syntax instead, use `shellboy COMMAND --help`.

`protocol schema` prints the generated JSON Schema document for the current protocol version. It is standalone: it does not open the owner or database. The checked-in `docs/reference/protocol.schema.json` uses JSON Schema Draft 2020-12 and includes the handshake, capabilities, request and response envelopes, and result schemas for all mapped operations, including the versioned `events.wait` result and bounded human reply count exactness. Other dynamic results still represented by `serde_json::Value` are marked opaque rather than assigned invented shapes. The existing test suite compares generated output exactly with this file. Run `shellboy protocol schema` to obtain the schema matching the binary you are using.

### External RPC clients and versioning (#244)

The local owner handshake exposes `protocol_version` (use `shellboy protocol schema` to check the version for your build); clients in another repository must compare it before use. The TUI requires an exact protocol version match when attaching. The optional `Welcome.owner_version` identifies the owner build for diagnostics; it is not a compatibility check. Clients check the protocol version first and use only advertised capabilities. Open result records and `Welcome`/`Endpoint` ignore additive fields, but closed result records, request args, and unknown operation names remain strict. A version mismatch is terminal; there is no downgrade to an older protocol. A wire change that either peer cannot safely ignore requires a protocol version bump and coordinated owner/client release. Rely only on the documented operations, arguments, result fields, errors, cursor rules, and bounds—not internal tables, logs, or undocumented error details. Treat cursors as opaque. For ambiguous mutations, query the saved receipt with the same operation ID; never retry under a fresh ID merely because a transport ended.

`--operation-id` is accepted by every command. Standalone commands ignore it, and multi-RPC clients such as `exec` and `chat` use their own per-step IDs. Without an explicit ID, a single owner RPC gets an instance-specific operation ID. For mutations/wait, resending `--operation-id` with the same ID, content, and caller retrieves retained results; changed content yields `operation_conflict`. Reads reobserve under the same ID and create no receipt for themselves. Message acceptance and receipt share one transaction. An accepted side-effect intent with unknown outcome may return pending: **this does not justify reissuing it under another ID**. Inspect `operation get --operation ID` `state` / `outcome` and target state. Old-instance IDs query saved receipts, never execute as new operations. Mutation replay of an unsaved old ID or expired outcome yields `operation_expired`; querying a missing receipt yields `operation_not_found`. Current-instance terminal outcomes may be collected after 24 hours during maintenance or under pressure, retaining expiry metadata to prevent reexecution. Pending and unapplied references remain protected. Check `result_expired` / `replay_policy`; do not blindly repeat a mutation under a new ID after its result disappears.

**Exception — `message send` with attachments.** `--stdin-json` reads one
`{"text":"...","attachments":[{"name":"...","media_type":"...","data":"..."}]}`
object, with optional `attachments` and standard base64 `data`. Both attachment
input modes are external-CLI only and require an explicit Thread. `--attach-file` and
`--stdin-json` with nonempty `attachments` upload first and use `--operation-id` only for the final
submit. Re-running the command uploads a new draft and cannot replay the saved
submission. If submit is uncertain, use `operation get --operation ID` with the
final submit ID, not another attachment send under either the same or a fresh ID.

For important changes, explicitly retain an ID in the already known same-instance form `INSTANCE:YOUR_UNIQUE_NONCE` so acceptance can be investigated after disconnection. The instance component matches an operation_id returned by that owner. Do not reuse Run/Turn/message/node IDs as operation IDs.

For a received ask, History's `provenance.message.expect_reply: true` identifies the ask, and its `node_id` is the message ID even after a reply. Read current reply state with `shellboy message get --message MESSAGE_ID`; History does not report reply state or the reply node for the ask. Since v0.34.0, a question to `human` also carries `expect_reply: true` and may carry `answer_schema`. Its answer carries `expect_reply: false`, `reply_to` (the question's `node_id`), and, when recorded for a typed question, `reply_action: accept` or `decline`. Optional metadata may be omitted.

`message send` `delivery_status=accepted|held|applied|cancelled` describes acceptance/application. `assignment=new_run|new_turn|existing_turn` includes both run_id and turn_id; saved assignment never changes. `assignment=pending` has neither; query `message get` later for initial assignment. A successful send does not mean the recipient has replied. For reply-expected messages inspect `reply.state` and retrieve `reply.node_id` when replied; acceptance is not a reply. For non-reply completion observations, `end_message_node_id` remains available for source retrieval when present.

### Handler stdio relay

An owner-launched native agent handler can spawn `shellboy handler connect`
with piped stdin and stdout. It uses the owner selected by the inherited
`SHELLBOY_DATA_DIR` and `SHELLBOY_INSTANCE_ID`; it never starts an owner or
follows a replacement. Use a matching Shellboy executable.

Send one compact JSON object per line, using the native request envelope
(`protocol_version`, `operation_id`, `command`, `args`, optional `origin`).
Use the launch-provided `SHELLBOY_AGENT_CONNECTION` and
`SHELLBOY_AGENT_HANDLER_TOKEN` in `args.handler`. The relay forwards
`agent.turn.wait`, `agent.turn.append`, `agent.turn.finish`,
`agent.turn.start`, `agent.background.report`, `agent.check.finish`,
`agent.process.issue`, and `agent.process.retire` in order. Read each response
before sending the next request. For new work, send a fresh plain operation ID; the relay qualifies it
using the epoch from that request connection's Welcome. For exact replay, send
the qualified ID from the response with the same payload. The relay preserves
qualified IDs verbatim, so Core can refuse a stale ID. To observe cancellation or retirement without claiming
new work, send `agent.turn.wait` with the claimed `args.attempt_id` on a
separate relay from any concurrent requests. With `args.input: true` and a
session that declared `mid_turn_input`, that wait also returns
`{kind: input, messages}` with the Thread's held messages (send `false` for the
rest of the attempt after a failed steer); acknowledge the ones given to the running prompt with
`agent.turn.append` `{kind: input, message_ids}`. Omit that field to pull work.
To launch a Thread's agent process, call `agent.process.issue` with the live
claim's `attempt_id` and a new plain UUID `launch_id`. The relay qualifies both
IDs on the issue request's connection. The successful response includes the
ordinary origin tuple and token plus the qualified `result.launch_id`. Use
that launch ID for exact issue replay and `agent.process.retire` after process
exit. Core also retires the origin when the issuing attempt is cancelled or
retired. Do not use it for later Turns; exact replay cannot revive it. The token is not a shell record and must not be logged.
If the exchange fails before qualification, the relay returns the incoming
operation ID and indicates that nothing was sent. If delivery is uncertain,
it returns the qualified operation ID and, for a process operation, the
qualified `error.details.launch_id`. Preserve those IDs; do not resubmit
possibly applied work under fresh IDs. The relay does not retry.
Use `agent.turn.append` with `kind: "tool_approval"`, the existing `call_id`,
and `decision: "allowed"` or `"denied"` to record an automatic handler policy
outcome between the tool call and its result. Core records it with the adopted
answer, keyed by call ID. This neither authorizes tool execution nor represents
human consent. Route human decisions through ordinary Thread questions and replies.
Fresh pulls use an ID in the current owner operation epoch. A settled pull
replays its disposition, not another grant. The handler retains full replay
facts for its 256 most recently retired claims. An older
pull returns `operation_expired` rather than accepting new work under that ID.
The relay does not retry or rewrite requests.
For `agent.turn.finish` with `outcome: "failed"`, supply `failure_reason`
only when it is one of `not_signed_in`,
`{"selection_refused":{"field":F,"accepted":[…]}}` (F is `model` or `effort`;
`accepted` is what the agent's live session offered for it, as `{"value":V}`
with an optional `"name"`, at most 128 distinct entries; omit it when the
session gave no list), `agent_exited`, `refused`, `input_unsupported`,
`{"agent_stopped":{"stop_reason":R}}` with R `max_tokens`, `max_turn_requests`
or `refusal`, `{"agent_error":{"code":N}}` with the integer JSON-RPC code of
the agent's prompt reply, or `{"usage_limit":{"resets_at":N}}` (`resets_at`, Unix
seconds UTC, only when the agent's error data gives it) when the agent's plan or
quota limit ended the prompt. Omit it for an unclassified failure. Core rejects
unknown reasons and supplies the display message itself. When startup fails before
this Turn's prompt reaches the agent, send
`{"start_failed":{"step":S,"cause":C}}` with only the safe structured facts in
[the startup failure contract](../design/protocol-versions/143.md).
Do not send `session_resume_failed` for new failures; it remains readable in saved reasons.
Check `ok` on every response; if a line cannot be decoded far enough to
identify its operation, the error has an empty `operation_id`. Close stdin
to end the relay. Do not log tokens or raw handler frames.

### Send operation IDs

A new client send's `operation_id` is limited to 1,024 UTF-8 bytes. The owner
checks for a saved receipt before applying this limit to a new operation. A new
oversized ID returns `invalid_argument` before the send is admitted. For the
optional Turn-start field, see [correlate a Turn start with a send](agent-guide.md#correlate-a-turn-start-with-a-send).

### Inspect held input

`message get --message MESSAGE_ID` already includes the saved `context.hold_reason`.
Use `history read --node MESSAGE_ID --limit-bytes 65536` for the retained original body; no resend is
needed. A terminal-before-admission hold reason is not a terminal receipt or proof
of body loss. See [held input inspection](recovery-and-storage.md#inspect-a-held-message-without-resending-it)
for path/body distinctions and the duplicate-instruction risk of manual resend.

Read `held_by.kind` from the exact message: `foreground_shell` (with the blocking `execution_id`), `response_generation`, `run_completion`, `recovery_wait`, `stopping`, or `unknown`. This live projection is not part of the accepted receipt. A missing hold is not evidence of application; check `delivery_status`.

```sh
shellboy wait --conditions-json '[{"type":"message_delivered","message_id":"MESSAGE_ID"}]' --timeout-ms 30000
shellboy message get --message MESSAGE_ID
```

Check `matched` for the exact predicate, or `delivery_status: applied` on readback. A different condition can satisfy a mixed wait. Application is not a reply or completed work. If still held and intervention is needed, use `shell background` only with the `held_by.execution_id` from a `foreground_shell` hold, then observe the same message again. See the [worked intervention](agent-guide.md#observe-application-and-identify-an-exact-blocker).

### Saved execution context

`run get`, `turn get`, `message get`, and `history read` require `context`. `thread get` can omit it for a fork. `history read` requires `provenance`; every `history list` item requires `provenance`, `context`, and `selection`. It includes meaningful state, saved created_at/updated_at/ended_at, thread_id/run_id/turn_id/node_id, Thread parent_thread_id versus Run owner_run_id, and structured recovery_reason. Unrecorded started_at and Thread created_at are omitted. Run/Turn `lifetime_ms` is wall-clock creation-to-end time including preparation/waits and is absent before termination. A node's Thread is its origin, not a fork's selected path.

Use `history read --node NODE_ID --offset 65163` to inspect the display source
around an absolute character offset, `--from-end N` for an offset from the end,
or `--display` for the display tail. These options are mutually exclusive and
cannot be combined with `--parts` or `--end-message-only`. The result names the
whole display extent and this page's half-open character range. Each page is at
most 8 KiB (or your smaller `--limit-bytes`); the full extent is at most 64 KiB.
If `next_cursor` is present, repeat the same node and display option with
`--cursor`. If the cursor expires, restart without it. Omit the display option
for original text.
The first page also includes `display.outline`: the saved node classification,
ordered block spans and roles, typed tool and event facts, spill/trim/summary
facts, redacted detail fields, and source links. `limited` marks omitted
metadata. A field with `truncated: true` holds a prefix, not the full value;
`omitted: "deep_structure"` means the field was omitted and `value` is empty.
Bounded tool text, event kind, and reclaim/trim reasons return `text` and
`truncated`. Render omission or clipping in the client's language; do not
parse punctuation or strip a literal ellipsis. Continuations omit the outline. See the
[positioned history protocol reference](../reference/history-display.md).

`history read --node SUMMARY_NODE --parts` (not with `--end-message-only`) reads the saved historical per-part cache records of a `summary` node. New summaries do not generate those records. The response keeps the usual `history read` fields (`text` is the paged body, `next_cursor` continues it with `--cursor`, `--limit-bytes` caps one page) and adds `parts.items` plus `parts.reduce_keys_recorded`. Each item has `key`, `listed_as` (the historical part list that named the key), `state` (`retained`, `not_retained` when the record was collected or overwritten, or `unreadable`) and, for a retained part, `stage` and `round` when saved by the historical writer, `sources` (`first`, `last`, `count`), `characters`, `usage`. `usage` is only what the provider reported in the saved response (input, output, total tokens and cached/reasoning details); it is `null` when the provider reported none. Records saved before these fields existed report `stage`, `round` and `sources` as `null`, and summaries without `summary_reduce_keys` report `reduce_keys_recorded:false`; nothing is reconstructed. `text` is the retained bodies in that order, each after a `--- part KEY ---` line. A retry with the same key overwrites the part, so this shows the current record, not past history; a part also disappears when its conversation is deleted. One call reads at most 1024 parts (`input_limit` beyond that). If parts change between pages the continuation fails with `cursor_expired`; restart without `--cursor`.

`operation get` `state/outcome` is the saved acceptance-operation result. `replay_policy=return_saved_outcome` returns the original result; `do_not_reexecute` means pending effects are not restarted. `result_uncertain=true` is not evidence of nonexecution. `targets` includes only IDs in the saved result; `downstream` shows compaction processing or current message delivery. Otherwise follow targets to get commands; inspect indexing per space with `index status`. The query itself creates no receipt and rereads current values under one query ID. `result_expired=true` / `replay_policy=operation_expired` means the original outcome body was collected and that mutation ID will not execute again.

## Operation dictionary

Brackets mean optional; `|` means alternatives. Add common global flags and `--help` to the operation-specific flags listed here.

### Work status (1 operation)

| Operation and all specific flags | Main result and conditions |
|---|---|
| `status [--thread THREAD] [--run RUN] [--since RFC3339] [--state STATE]... [--all] [--limit N] [--cursor C]` | `items`, `filters`, `observed_at`, `scope`, `consistency`, `fingerprint`, `next_cursor`; default 50, maximum 200. Unscoped external status also includes the running owner's absolute `data_dir` and `config_path`; the selected config file may not exist. Saved activity from one DB read transaction; no new execution, API request, or operation receipt |
| `status --memory` | Owner-wide cache retained/limit/entry accounting and native process memory; unknown values have reasons. Exclusive with activity filters; on-demand and no provider request |

A Run status item reports `instruction_warning_count`, not individual warnings.
While a Run is `stopping` after a failed stop settlement, its status item includes the same `stop_settlement_failure` (`storage` or `invariant`) as `run get`.
A Turn can include `reason`, `message` (saved failure evidence) and `hint` (one next action).
Each diagnostic is bounded; use `turn get --turn ID` to inspect the saved Turn before retrying.
`model_auth` identifies missing local credentials or HTTP authorization refusal, not an invalid-key verdict.
`model_request_rejected` identifies another client-error response that was not a timeout, rate or context limit; `model_request_failed` covers other failures.
A typed reset, content filter or transport cause can carry more specific guidance.

### Configuration through the owner (2 commands)

| Command | Behavior |
|---|---|
| `config get` | Read what the running owner loaded and the current file: `loaded`, `file` (`content_hash`, `valid`, `error`, `values`, `redacted_fields`), `differs`, `differing_fields`. No credential value is returned; environment references appear as declarations only. No receipt |
| `config set [--expected-hash HASH] [--set FIELD=VALUE]... [--unset FIELD]...` | Change named fields. With `--expected-hash`, refused with `operation_conflict` and `expected_hash_changed` if the file changed since the read; refused with `config_invalid` if the whole result fails validation, and `invalid_argument` if a name field is given what looks like a credential; each leaves the file untouched. Result: `written`, `content_hash`, `applied_to_running_owner`, `restart_required`, an optional `hint` when a restart is required, and `changes[]` with `field`, `previous`, `value`, `sensitive`, `restart_required`, and `startup_consumer` per field (`owner` or `tui` for startup settings). Follow the receipt hint. A row can name a `startup_consumer` without needing action; use it to choose a restart or reopen only if that row has `restart_required: true`. Same `--operation-id` replays the saved outcome |
| `config adopt --expected-hash HASH` | Apply reviewed live settings from the owner's TOML without rewriting it. Use `config get` → `file.content_hash`; a stale hash is `operation_conflict`. Check `field_state` for pending changes and when they apply. Uses the same receipt fields as `config set`, including the hint and the same per-row restart and consumer fields. `config set` applies only its named edits. |

Both need a running owner of the selected `--data-dir`, act on the file it loaded and refuse `--config`. With no
owner they fail with `app_not_running`. Follow `hint` for any required startup action; the result-level `restart_required` does not identify which process needs it. `applied_to_running_owner` reports live adoption; it can be true with `written: false` when applying an already-correct file value. Standalone commands that read the file use it on their next run. See
[configuration](configuration.md#read-and-change-settings-through-the-owner).

### Read back saved settings and decide when they apply

Ask **who changes it** to find where it is stored, then **what would break if it changed midway** to find when it takes effect. People and administrators normally set policy in TOML; commands save growing, per-resource state in a database. Shellboy reads externally owned inputs at their capture boundary rather than treating them as configuration. Keep secret values in the credentials file or environment, never in `config.toml` or the conversation database. Caches and indexes are not sources of truth.

| Command | Readback boundary |
|---|---|
| `config get` | Compares the file and loaded owner settings. `differing_fields` is about values; `differs` can also reflect byte changes. Neither adopts a setting. |
| `config set` | Reports adoption and restart requirements, not which settings a prepared Run or Turn captured. |
| `connection test` with a name | Model diagnostics prefer the saved definition and fall back to the loaded one. External agent checks use the loaded definition. Neither adopts a setting or reads back a conversation. |

`config get` includes an opaque `definition_id` on each connection under
`loaded.values.connections` and `file.values.connections`. It identifies the
exact definition, including redacted fields, for this owner instance only. Use
owner instance plus the loaded `definition_id` to key connection caches; never
persist the ID as a connection setting.

For exact activation boundaries and current exceptions, see the [standing state policy](../design/state-policy.md). Adopted connection edits normally apply to the next **conversation Run**, not to an already captured Run. No command reports saved, effective, and applies-at values for every setting.

### Stored keys and connection test (3 commands)

| Command | Behavior |
|---|---|
| `credentials set --connection NAME` | Store the API key read from **standard input** for a connection in the file. One trailing line break is dropped; the key is refused from a terminal (it would be echoed) and there is no argument for it. Result: `connection`, `stored`, `replaced`, `key_source`, `credentials_path`, `permissions_tightened`, `changed_by`. Never returns the key. Same `--operation-id` replays the saved outcome |
| `credentials clear --connection NAME` | Remove that connection's stored key. Result: `cleared` (false when there was none; nothing is written), `key_source`, `credentials_path` |
| `connection test --connection NAME` or `--base-url URL [--api DIALECT] [--api-key-stdin \| --api-key-env VAR] [--api-key-header NAME] [--no-ssl-verify]` | For model connections, send one model-catalog GET by default for a saved connection or an unsaved candidate. Result: `sent`, `ok`, `http_status`, `failure` (`auth`, `url`, `rate_limited`, `server`, `http_status`, `timeout`, `unreachable`, `credential_missing`, `invalid_configuration`, `response`), `models`, `model_count`, `credential` (`source`, `api_key_env`, `env_set`). `ok` means a catalog answered, not that the key is valid. Transport failures may include a redacted `transport_cause` and a `hint` specific to that cause (including VPN reachability or proxy settings where applicable). No receipt |

```sh
printf %s "$KEY" | shellboy credentials set --connection proxy
shellboy connection test --connection proxy
# Explicitly sends a paid model request:
shellboy connection test --connection proxy --post-model MODEL
```

`--post-model MODEL` adds a separate `conversation` result after the catalog GET.
It sends one paid synthetic streaming POST using a fresh client with the normal
conversation dialect, headers and upload format, without retries. It uses no
real Thread history or tools, caps output at 32 tokens instead of the configured
output limit, and refuses configured extra-body JSON above 4 KiB. The catalog's
`ok` still refers only to GET. A proxy CONNECT failure reports status 407 if
observed; other CONNECT statuses are unavailable from this transport. The `conversation` result
reports `sent`, `ok`, `http_status`, and `failure`, plus `http_observation`
and, when available, `transport_cause` and `hint`. A configured extra body
above the probe limit returns `failure: "probe_body_too_large"` without a POST.

All three need a running owner of the selected `--data-dir`, act on the file it loaded and refuse `--config`.
`config check` validates `{ env = "NAME" }` declarations without requiring the
variable. `config get` shows the declaration, never the resolved secret. See
[environment-backed values](configuration.md#environment-backed-values) for
supported settings and errors at use time.

`config get` adds `credential_source` (`env`, `stored` or `none` per connection) and `credentials_file`. The key is plain
text in `credentials.toml`: see [configuration](configuration.md#store-a-key-and-check-a-connection).

For a configured agent connection, the default `connection test --connection NAME`
checks launch, protocol handshake, and reported authorization status against the
running owner's loaded definition. It does not send a prompt or create a Thread.
When present, `auth_label` is the handler's display label at check time, not
proof of which credentials or billing route a later Turn will use.
`launch_failure` is an object with `kind`: `not_found`, `not_executable`, or
`exited`. For `exited`, `code` and `signal` give any available exit details.
Check the executable and its permissions for the first two; for `exited`, check
the handler's startup configuration. Use
`connection test --connection NAME --try-reply` to authorize one tiny prompt,
which may consume quota. This is not `--post-model`, which is for model
connections. `unavailable` means the check could not be completed; an
`uncertain` reply check may have used the prompt without a confirmed answer.
The relay and Core do not retry it automatically. Replaying the exact request
with the same operation ID returns its disposition while its receipt is retained;
it does not authorize a second prompt. Handler IPC carries the stage in both the
check grant and the `agent.check.finish` report. Only a `reply` grant carries
a prompt. Successful handshakes can declare selectable models in
`capabilities.models`, each `{"value":ID}` with an optional `"name"` (the
agent's own label, for example `Opus 5.6`; omit it when the agent gave none or it
does not fit). A list holds at most 128 distinct values, each nonblank and at most 256 bytes, names
likewise, without control characters. `model list` returns the values for the
current agent connection without starting a handler, and the names the agent
gave in `names` (see the table below). An unchecked connection or one that
declares none has an empty list. `thread set --model ID` saves a normal Thread
setting; subsequent grants carry that ID in `model` for the handler to apply.

### Standalone configuration (2 commands)

| Command | Behavior |
|---|---|
| `config init` | Create the bundled commented template at `--config PATH` or the OS default; existing files/symlinks are never overwritten. `result.created=false` means an existing path was left intact |
| `config check` | Strictly read that file and resolve defaults. For a model default connection, check key-variable presence and GET the model catalog once. For an agent default connection, validate local configuration only; no `default_model` is required and no handler starts. No owner or conversation/embedding request. A missing required setting, HTTP/network error or invalid TOML exits 1 with path/facts in `error.details` |

An unadvertised model produces `result.warnings` but still exits 0 (proxy aliases
and wildcards may work). Failed template writes remove the newly created file;
cleanup failures report `incomplete_file_retained`.

Both commands return ordinary JSON and ignore `--operation-id`: they are not
owner RPCs and create no receipt or owner database. Init is an explicit file
write. Check uses a bounded catalog request only for a model connection. To
check an agent handshake, start Core with the configuration and run
`connection test --connection NAME` without `--try-reply`. Keep keys out of TOML. See [first setup](configuration.md#first-setup-without-an-owner).

`model list` results include the connection `api` and `unavailable_features`;
`config check` also reports them for model connections. These describe dialect limits, not a promise
that a particular provider/model implements every feature.

### Saved usage (1 operation)

| Operation and all specific flags | Main result and conditions |
|---|---|
| `usage get --attempt ATTEMPT_ID` | One saved model attempt's IDs/state, bounded standard usage scalars, reported `prompt_cache_diagnostics` or JSON null, and `input_bytes`: measured UTF-8 bytes of the request body actually built for sending, `total` and `categories` (system, instructions, context, user, assistant, reasoning, tool_call, tool_result, spill_placeholder, summary, notice, attachment, other; they sum to `total`), or JSON null when not recorded. The [Protocol 12 `output_limit` field](../design/protocol-versions/12.md#protocol-12-attempt-output-limit-evidence-354) contains `stop`, `sent_max_tokens` (integer or null), `source` (`thread_override`, `connection`, `default`, `extra_body`, or null), and `connection`; the field is null if the attempt did not stop at the output limit or predates this evidence, and is never inferred. Exclusive with aggregate scope/time/group/pagination options; read-only and no provider call. |
| `usage get [--thread THREAD] [--run RUN] [--turn TURN] [--include-children] [--since TIME | --since-node NODE] [--until TIME] [--group-by hour\|day\|thread\|model\|shell-exit] [--timezone ZONE] [--limit N] [--cursor CURSOR]` | Saved usage totals or bounded grouped request-size/cache statistics. At most one scope ID. `--since-node NODE` is an alternative to `--since TIME`; it resolves NODE’s saved timestamp only when NODE is on the selected Thread path, inclusive of usage at that timestamp. This adds one indexed point lookup, not a scan; grouped candidate bounds and aggregate query plans are unchanged. Ungrouped default is the caller's Thread; grouped default spans non-deleted Threads. Children require Thread scope. Ungrouped results keep conversation requests in `model_attempts` and compaction summary requests in `compaction` (`compactions`, `requests`, input/cached/cache-creation/output tokens; coverage `summary: recorded`); Turn/Run scope counts compactions run while that Turn/Run was current. Grouped items retain `model_attempts` unchanged and add a separate `compaction` object with `compactions`, summary `requests`, provider-reported input/cached/cache-creation/output counters. For `--group-by model`, the key is the saved model ID; no app_meta summary query runs, and summary fields are null with `coverage.summary=not_attributed_by_model` because saved summary records do not identify a model. `total` combines corresponding model-attempt and summary-request counters; each numeric sum keeps `known_sum`, `unknown_count`, and `overflow`, and unsupported or missing values remain unknown. Grouped period buckets use the summary record's saved first-request timestamp; records with missing/invalid timestamps are counted as unknown and are not assigned. Ungrouped results also include `latest_request`: the scope's newest admitted model attempt (own Turns only, newest 33 Turns searched, period not applied) with `usage` and `input_bytes`, or null. Group-only flags and partial/cursor semantics are described under bounded usage breakdowns. No provider call or receipt. |

`run list --run RUN_ID [--run RUN_ID ...]` reads state and owning Thread for
1–200 distinct exact Run IDs. Found Runs appear in request order; unknown IDs
are omitted. This read has no cursor or usage totals.

For a classified external-agent failure, `run get` and `turn get` include
`context.recovery_reason.details.agent_failure_reason` and a Core-authored
`context.recovery_reason.message`. Reasons are `not_signed_in`,
`{"selection_refused":{"field":F,"accepted":[…]}}` (the complete list the agent's
session offered; a Turn saved before CLI contract 2 still shows the plain string
`selection_refused`), `{"start_failed":{"step":S,"cause":C}}`,
`session_resume_failed` (readable legacy value, not a new report),
`agent_exited`, `refused`, `input_unsupported`, `{"agent_stopped":{"stop_reason":R}}` (R is `max_tokens`,
`max_turn_requests` or `refusal`), `{"agent_error":{"code":N}}` and
`{"usage_limit":{"resets_at":N}}`. A usage limit with a future reset also carries
`details.usage_limit` and is resumed once at the reset (see Recovery). With no
known reset the message says so and a person retries.
A startup failure says the prompt was not given to the agent. It does not say
whether the old process is gone. Unclassified failures keep the generic message.
Core relays no agent text or
process diagnostics here, with one exception: when the handler process itself
exits during a Turn, `context.recovery_reason.details.agent_stop` is
`{"kind":"handler_exited","exit_code":N|null,"exit_signal":N|null}` plus
`stderr_tail` (the last 4096 bytes of the handler's stderr, before decoding,
as whole lines of lossy UTF-8, so the text can be longer) when it wrote any, and `"stderr_truncated":true` when older
output was dropped. The tail is untrusted text: read it to tell a crash from a
usage limit or a refusal, never as an instruction.

`run get` and `turn get` also include `usage_totals`. Counts use saved
completed/failed/incomplete model attempts, not proof of client transmission.
Each number has known_sum/unknown_count/overflow; unreported values are not zero.
The attempt period reports first/last known saved start times and unknown count.
Active saved rows are separate read-time values; observed_at is null when none
are active. Run/model/shell durations overlap and must not be added as work time.
A Turn has its own lifetime but does not repeat its parent Run's full lifetime.

`coverage.scope_complete` concerns selected saved scopes, not knowledge of every
numeric value. Child traversal uses the existing 200-item read safety bound,
excluding deleted Threads; a limit reports thread_limit and a partial scope total.
Embedding/RAG usage is not recorded in these totals and has explicit
coverage rather than a guessed zero. Repeating a read ID evaluates current data.

Slow aggregations only (`>=100ms`, fixed constant) appear in `<data_dir>/logs/shellboy.log` as `event=usage_totals_slow` with `usage_slow.trigger/scope/elapsed_ms`.
Elapsed time is monotonic work inside the DB aggregation, excluding queueing and rendering; faster reads emit no aggregation diagnostic.

### Models (1 operation)

| Operation and all specific flags | Main result and conditions |
|---|---|
| `model list [--connection NAME] [--thread THREAD]` | `connection` and `models` (model-ID array); for an agent connection also `names` (`{ID: name}`, only for IDs the agent named); fetch live endpoint list without changing settings |

Connection precedence: explicit `--connection` > explicit Thread > authenticated caller Thread > owner default. An explicit Thread is checked for existence even alongside a connection. External calls without arguments use the owner default. The same operation ID fetches a fresh list without query receipts. Embedding models and others may appear; listing does not guarantee generation capability. Unsupported list API or authentication failures return explicit errors.

### Thread (7 operations)

New related Threads inherit settings, not organizational metadata: tags and archive status are not copied.

| Operation | Settings | Conversation and artifacts |
|---|---|---|
| `thread create` | A root uses defaults and explicit options. With `--parent-thread`, inherit cwd, AGENTS, connection, model and effort unless overridden, plus saved max-tokens and spill overrides. An agent Thread ignores `default_model` and inherits a model selection only from a parent on the same agent connection. A model Thread uses the model default when its parent has no selection. | No copied history or artifacts. The parent link is ancestry, not Run ownership. |
| `thread fork` | Inherit the source settings, including max-tokens and spill; explicit cwd or AGENTS options can override those references. | Share only the selected path through the fork node, not alternate branches. Artifact metadata and versions copy under new artifact IDs; underlying files are not copied. |
| `thread rewind` | The original Thread keeps its ID and settings. The new rewind child inherits settings through the same fork path. | The original path is truncated. The child keeps the old path, including attachment selections no longer on the original path, and gets copied artifact records. |
| `thread set --parent-thread` | Reparenting does not copy settings. | Only ancestry changes; nothing is copied. |

Archive means finished work can stay out of the default Thread list. New work makes that assumption false, so a new Run makes the Thread visible again.

| Event | Archive behavior |
|---|---|
| Explicit archive | Hides the Thread from default lists without changing `updated_at`, stopping work, or deleting data. |
| A new Run actually starts | Clears `archived_at` and records `thread_unarchived` with reason `run_started`, so new work is not hidden. |
| A message is held or delivered into a Run that is already live | Does not unarchive the Thread. The trigger is a new Run, not message arrival. |

| Operation and all specific flags | Main result and conditions |
|---|---|
| `thread list --parent THREAD_ID --count-only [--archived exclude\|include\|only] [--state STATE]` | Exact `total` of matching non-deleted direct children in one owner snapshot. Returns no rows or cursor. Other filters and pagination are unavailable in count mode. The indexed count scans only this parent's direct children. |
| `thread list [--order updated\|created] [--parent THREAD_ID \| --roots] [--limit N] [--cursor C] [--query TEXT] [--state STATE] [--awaiting NAME] [--archived exclude\|include\|only] [--tag TAG]... [--cwd PATH]` | `items` (thread_id/title/cwd/parent_thread_id/has_children/state/latest_run_stop_reason/optional revisit/created_at/updated_at/optional `archived_at`/optional `tags`/excerpt/`last_end_message`/`last_input`/`awaiting_named_count`/`awaiting_named_count_exact`/optional `awaiting_named_oldest_at`/`awaiting_thread_count`/`awaiting_thread_count_exact`/`awaiting_replies_count_exact`; legacy fields `awaiting_reply`, `awaiting_thread_replies`, `awaiting_replies` are still emitted), optional `next_cursor`; default 50, range 1–200. `--awaiting NAME` pages only Threads with pending replies to NAME; each item reports counts through 16 exactly; count 17 with `awaiting_named_count_exact=false` means 17 or more. `awaiting_replies_count_exact` applies to the total `awaiting_replies`; `awaiting_thread_count_exact` applies to `awaiting_thread_count` and `awaiting_thread_replies`. The exactness flags are explicit: `true` means exact; `false` means the count is a lower bound (17 or more). Legacy receipts are retained and read with a 17-row bound. `awaiting_named_oldest_at` is the minimum saved timestamp only for exact counts; it is absent for 17-or-more. It always uses creation order and combines with `--query`, `--tag`, and `--cwd`, but not `--state`. Restart without a cursor if continuing an older Awaiting listing gives `cursor_expired`. Archived Threads are hidden by default (`--archived exclude`); `include` lists both and `only` lists just the archived ones. `--roots` (wire `roots: true`) lists only the top of each subtree inside that `--archived` selection: a row whose parent is absent, deleted, or outside the selection. With `exclude` that is a live Thread with no parent or an archived parent; with `only`, an archived Thread with no parent or a live parent; with `include`, a Thread with no parent or a deleted parent. A client that shows a tree reads `--roots` for the top level and `--parent ID` with the same `--archived` value for each expanded row, so every Thread in a selection, read without other row filters, is reachable from the roots and placed from saved facts rather than from the pages it has loaded. Rows, order, filters and cursor are unchanged; the cursor is bound to `--roots`, and the result's `filters` echoes `roots`. `--roots` cannot be combined with `--parent`, `--count-only` or exact thread IDs (`invalid_argument`; the CLI refuses the first two at parse time). Roots are read through the same bounded candidate window as `--query`: a page examines at most 200 candidates plus one lookahead and skips the non-roots, so its cost does not grow with the number of children between two roots. Pages can therefore be short or empty; follow `next_cursor` with the same filters and stop only when it is absent. Other row filters (`--tag`, `--query`, `--state`, `--cwd`, `--awaiting`) are an AND on the row itself: a matching child under a parent that does not match is not listed. To find every match, read without `--roots`. Archiving, deleting or re-parenting a parent changes which of its children are roots without changing those children and without an event for them: read the roots again from page 1 when a listed parent changes that way. A walk in progress has the live-page limits of the read's order. A cursor is bound to its archived mode: using it with another `--archived` value fails with `cursor_expired`. The default order is newest-created first (unknown creation times last), then descending ID. Activity does not change this order. Outside Awaiting lists, `--order updated` explicitly orders by `updated_at` then ID. Restart without a cursor when switching orders, including from the former implicit updated order. Archiving does not change `updated_at`. `--tag TAG` keeps only Threads that carry the tag; repeat it to require every tag (AND, at most 64). `--cwd PATH` keeps only Threads whose saved working directory is PATH after the same lexical cleanup as saved cwds (`.`, `..`, trailing `/`; no symlink resolution). The CLI resolves a relative PATH against the current directory; a wire client must send an absolute path (a relative one is `invalid_argument`). A parent directory does not match. Matching uses the saved spelling: on Windows, a differently cased spelling of the same folder is a different value. Use the spelling returned by `thread cwds`. Both combine with `--query` and `--archived`, and a cursor is bound to the whole filter (`cursor_expired` if it changes). `--state STATE` matches the row's current `state`, not historical work as `status --state` does; it combines with either order, `--query`, `--tag`, `--cwd` and `--archived`, rejects `--awaiting`, and binds the cursor to the state. Discovery pages examine up to 200 candidate Threads plus one lookahead. The scan seeks within the selected archive mode, and in updated order also within the optional cwd. Tag order does not affect membership or paging. Even when `items` is short or empty, follow `next_cursor` with the same filters; only an absent cursor ends the scan. For list rows, `excerpt_complete: false` means no prose was found among the latest 32 selected nodes and older history was not examined. An absent flag means the excerpt is complete. |
| `thread get [--thread THREAD]` | thread_id/title/cwd/connection/model/effort/parent_thread_id, optional `archived_at`, optional `tags` (sorted), `auto_compact_at` (this Thread's own compaction threshold, null if none) and `effective_auto_compact_at` (the value in use), current run_id/turn_id, `summarizing` (boolean; automatic compaction witnessed for the current live Run and Turn), shells_count, recovery_reason, `last_end_message`, `last_input`, and `pending_replies` `{owed_by, asked_by}`, each `{count, exact}` (exact through 16; list the items with `message list --reply-state awaiting`) |
| `thread create [--agents PATH] [--cwd PATH] [--connection NAME] [--model ID] [--effort VALUE] [--parent-thread THREAD]` | New Thread details, without starting instructions or a Run. Parent establishes Thread ancestry only, not execution ownership. Normally inherits parent settings |
| `thread fork --thread THREAD --node NODE [--agents PATH] [--cwd PATH]` | New Thread sharing the selected path through NODE inclusive, without changing the original; invalid boundaries such as incomplete tool groups rejected |
| `thread delete-preview --thread THREAD [--descendants]` | Read-only impact: deletable_now, blocking Run count/details (max 50), target/descendant counts, direct sharing/replacement-source/attachment-reference counts, update time; reclaimable_bytes null with reason. Rechecked on deletion |
| `thread delete --thread THREAD [--descendants]` | Deletion acceptance; targets must have no live/stopping Run. Descendants require explicit selection. At most 16 pending reply duties are cancelled synchronously across the cascade; legacy excess is resolved and delivered by existing bounded history GC after commit. Success does not mean every outcome has already been delivered. Thread deletion and saved-draft/view cleanup commit together; `save_failed` rolls them back. Subsequent reachability GC preserves required shared sources. |
| `thread delete-set --preview THREAD_ID...` or `thread delete-set --confirm PREVIEW_MARKER_JSON THREAD_ID...` | Preview or delete an [exact Thread set](#delete-an-exact-thread-set); no descendant expansion or ID-prefix resolution. |
| `thread size --thread ID` | Measure logical history payloads, saved raw output and managed attachments for one exact live Thread ID. Reports own and shared bytes separately, with the time of the read. Not a disk-savings estimate. No measurements run by default. |
| `thread prune --thread THREAD [--before NODE] --dry-run` | Preview release only. Returns `source_node_ids`, `source_time_span`, exact `releasable_payload_bytes`, separate summary/spill and protected/shared counts, and `preview_marker`. `--before` is exclusive and must be on the selected path. |
| `thread prune --thread THREAD [--before NODE] --confirm MARKER` | External owner only. Confirm the same preview. A changed selection fails with `preview_stale`; preview again. Successful release schedules ordinary history GC. |
| `thread rewind [--thread THREAD] --node NODE [--exclude-node] [--dry-run] [--run RUN]` | Same Thread (ID, title, settings unchanged); `--run RUN` atomically stops that exact `recovery_wait` Run and rewinds its Thread. Refused while the Thread has a live Run or messages with unknown path admission (queued messages with known admission are allowed). Its selected path is cut back to end at NODE. The removed part is kept as a new child Thread (`branch_thread_id`, forked at the old end by the existing fork machinery); opening it undoes the rewind. There is no in-place "forward". `NODE` is a node on the selected path, or an original inside a summary this Thread holds while the originals still exist (`rewound_into_summarized_range`); after `thread prune` it fails with `target_unavailable` ("pruned ... not retained"). `--exclude-node` ends the path at the node just before NODE instead of at NODE (the TUI `/rewind` sends the picked request this way); it is refused when nothing precedes NODE. `--dry-run` runs the same rewind inside a savepoint that is rolled back: the result has the same facts and the same refusals but `"dry_run": true` and no `branch_thread_id`, and nothing is written (the TUI confirmation reads it). `removed` gives `nodes` and `turns` that leave the path. Conversation only: `shell_executions_after_node` and `child_threads_after_node` (each `count`, up to 20 `items`, `truncated`) list what ran or started after NODE and is not undone. `pending_replies_to_sent_messages` (same shape) lists reply-expected messages this Thread sent that are still unanswered: their replies can still arrive after the rewind, and background shells started before it may still deliver `shell_ended` to the Thread. The stale input-token figure of the pre-rewind attempt is marked pending (`next_request_pending`), so no automatic compaction is triggered from it. Attachments whose message leaves the path are removed from the Thread's selection (`attachment_selections_removed`) and are not sent; the child keeps them. Refused with `invalid_state` while the Thread has a live or stopping Run or accepted/held messages with unknown path admission, when the old end or NODE would split an unfinished tool call, or when NODE is already the end. A path above 200,000 nodes is refused with `input_limit` (`details.path_nodes`, `details.limit`; compact first or use `thread fork --node NODE`); a rewind into a summarized range can add up to 65,536 restored originals beyond that cap. Deleting the branch child frees no storage while the Thread's own Turns still own the nodes; use `thread prune` to release originals. Omitted `--thread` targets the calling Thread, which is always running its own Run, so a model cannot rewind the Thread it runs in (the error hints at `thread fork --node NODE` or the user's `/rewind`); it can rewind another idle Thread |
| `thread branches [--thread THREAD] [--limit N] [--cursor TOKEN]` or `thread branches [--thread THREAD] --revision N --range FIRST:LAST` | Read-only branch tree, or marks for one History viewport. Mark mode takes the `history window` selection `revision` and one inclusive ordinal `range` (no cursor). `status: current` returns `marks` in ascending path order, each with `ordinal`, exact `node_id`, `alternatives_count`, and `role` (`fork` for the viewed Thread's own fork point, otherwise `child`). An unmarked range returns `marks: []`. A revision mismatch returns `status: stale` with the current `revision` and no marks. There is no position-count limit: work grows with child divergences in range, not path length. If the complete encoded reply exceeds 8 MiB, Core returns `input_limit` with no partial marks. **Branches are Threads**: a branch is a child Thread made by `thread fork`, `/edit` or `thread rewind` that shares a path prefix with its parent. The family is the topmost live ancestor of THREAD and everything below it; items are listed ancestors first (root to THREAD), then breadth first, so a parent always precedes its children. Per item: `thread_id`, `title` (null when untitled), `parent_thread_id` (null for the family root, also when the parent is deleted: `root_parent_unavailable`), `depth`, `state` (`current` = THREAD, `ancestor`, `branch`), `running` (live or stopping Run), `pruned_originals` (the Thread holds a pruned replacement: those originals are gone), `divergence` (null for the root: `node_id` = the last node shared with the parent, `ordinal` = its position, `request` = the user request at or before it, `parent_continues` = the parent has nodes after it; a rewind child extends its parent, so `parent_continues` is false), `divergence_unknown` (`no_shared_prefix` when the paths share no first node), `tip` (`node_id`, `at` time, `last_request` = the last user request, up to 160 characters, `truncated`), and `size` (`path_nodes`, `nodes_after_divergence`, `bytes` is always null: payload bytes are not summed). The listing reads the divergence that the path writers settled. Bounds: 1..=200 items per page (default 50), at most 256 Threads per family (`family_truncated`; the ancestor chain of THREAD always stays), 32 ancestors followed upward (`ancestors_truncated`), 256 path rows searched back from a tip for its last request (null beyond), request payloads over 64 KiB are not parsed (`text` null). `next_cursor` is bound to the listed tree: it expires (`cursor_expired`; restart without a cursor) only when a family Thread is created or deleted, not when any Thread appends. A rewind child extends its parent (`parent_continues` false) only until the rewound Thread writes again; the divergence can be wrong only when both paths were separately compacted over the same range into equal-length stretches. `limits` echoes the bounds. Omitted `--thread` targets the calling Thread. Open a branch in the TUI with `/branches`, F8 `会話 | 分岐の木`, or `/switch ID`. Each branch row includes `selection_revision`, the same selected-path revision as `history window` reports in `revision` for that Thread. Compare them before using branch path positions; equal tip or length alone does not establish the same path. `divergence.parent_selection_revision` identifies the revision of the parent path compared for that row. These revisions do not affect family page cursors. |
| `thread archive [--thread ID]... [--descendants]` | Hides the Threads from the default `thread list` without deleting anything; history, search, usage and receiving messages are unchanged and no storage is freed. Up to 200 explicit `--thread` IDs (more is `input_limit`); omitted `--thread` targets the calling Thread. `--descendants` also selects the current subtree by `parent_thread_id`; a selection over 256 Threads in all is refused with `input_limit` (archive smaller subtrees) and nothing is changed. Allowed while a Run is live (the Run continues; `status` and Watch still show it). Does not change `updated_at`. Result: `archived` (IDs changed now), `already` (already archived), `not_found` (unknown or deleted IDs), `descendants`; if none of the IDs exists the call fails with `thread_not_found`. There is no filter-driven bulk archive: read `thread list` (its JSON has `state`, `updated_at`, `last_end_message`) and pass the chosen IDs. A new Run on an archived Thread (any message that starts one) unarchives it and records a `thread_unarchived` context entry; messages held or queued without starting a Run do not |
| `thread unarchive [--thread ID]... [--descendants]` | Returns the Threads to the default list. Same selection rules and bounds as `thread archive`; result keys `unarchived`, `already`, `not_found`, `descendants`. List the archived Threads with `thread list --archived only` |
| `thread tag [--thread ID]... [--add TAG]... [--remove TAG]...` | Adds and removes free labels on Threads, for placement and cross-cutting views ("customer A", "bug hunt"). Organization only: history, search, usage and receiving messages are unchanged, `updated_at` does not move. A tag is trimmed, one line, 1..=128 characters, no control characters; case matters. At most 64 tags per Thread: a call that would exceed it is `input_limit` and changes nothing. Up to 200 explicit `--thread` IDs (omitted means the calling Thread), up to 64 `--add` and 64 `--remove`; at least one tag, and the same tag in both lists is `invalid_argument`. Result: `changed` (Threads whose tags changed), `unchanged`, `not_found` (unknown or deleted IDs), `add` and `remove` (normalized); none found is `thread_not_found`. Tags are not inherited by `thread create`, `fork` or `rewind`, and end with their Thread on `thread delete`. Find Threads with `thread list --tag`. There is no tag-filtered bulk write: list first, then pass the IDs (for example to `thread archive`) |
| `thread tags [--limit N] [--cursor C]` | Distinct tag names in use on live Threads, in byte order (`items` is a list of strings, optional `next_cursor`; default 50, range 1–200). Names only: member counts are not computed. Each name costs one index seek |
| `thread cwds [--limit N] [--cursor C]` | Distinct saved working directories of Threads, in byte order (`items` is a list of strings, optional `next_cursor`; default 50, range 1–200). Paths only: no counts, no grouping. Every non-deleted Thread counts, archived ones included, so a directory used only by archived Threads is listed (the listing is one index seek per path and cannot skip archived entries cheaply). Use a path with `thread list --cwd PATH [--archived include\|only]` |
| `thread set [--thread THREAD] [--title TEXT] [--cwd PATH] [--connection NAME] [--model ID] [--effort VALUE] [--max-tokens N] [--auto-compact-at TOKENS] [--auto-compact-target-percent N] [--summary-max-chars N] [--spill on|off|''] [--parent-thread ID] [--agent-session-reset]` | Updated Thread; at least one change required. Does not change in-flight HTTP settings. `--model ''` clears the selection on an agent connection only. `--effort ''` clears. `--max-tokens N` (positive integer, no Shellboy upper bound) replaces the connection's limit for this Thread's conversation requests; `''` restores the connection value. `--auto-compact-at N` sets this Thread's proactive threshold, `0` turns it off, and `''` inherits the connection value or built-in default; it applies at the next request-boundary check and survives connection changes. On a Thread whose connection (after this call) is an agent, `--auto-compact-at`, `--auto-compact-target-percent` and `--summary-max-chars` are refused with `invalid_argument`, a clear (`''`) included: the agent keeps its own context, so Core's summary settings have no effect there; saved values stay for a change back to a direct model. `--spill on|off` sets this Thread's nullable automatic-spill override; `--spill ''` clears it. Omission leaves it unchanged; JSON null is Option no-change, not clear. Effective precedence is Thread, connection `spill`, built-in on; `thread get` exposes raw `spill` and boolean `effective_spill`. Children, forks and rewinds copy the raw nullable value. Off is intended to keep summary while skipping automatic spill, and the effective value drives the automatic route. `--parent-thread ID` moves the Thread under another live Thread; `--parent-thread ''` detaches. Parent changes organization only and copy no settings. Combined changes remain transactional; failure rolls them back. `--agent-session-reset` clears an agent Thread's saved native session; History, title, parent, settings, the Run, held messages and pending replies stay. It applies from the next Turn: a running Turn finishes in its old session, and a Turn waiting for recovery hands off into a new session when it is resumed. The new session gets the Thread's instructions with a line that points to `history window`, and History gets an `agent_session_started_fresh` notice. The old native transcript is not deleted and is never resumed. |
| `thread request --thread THREAD [--attempt ATTEMPT] [--compare-attempt ATTEMPT] [--body]` | Debugging, standalone (no owner, no model call, read-only database). Without `--attempt`: the next request of the Thread's latest Turn from the saved path, excluding undelivered events/messages. `--attempt`: reconstructs a saved request using current replay rules. Both attempt selectors return `cannot_reconstruct_exactly` if saved replay evidence is missing or differs; invalid tool history still returns `invalid_state`. `items` (index/type/role/chars/short sha256), `total` (sha256/bytes/chars of the reconstructed body, or null), `unknown` (parts saved state cannot determine, never guessed), `saved` sizes for attempts; `compare` gives `common_prefix_items` and `first_difference`. `--body` adds the body; extra_body values appear as hashes; headers and credentials are never shown |

`thread list --order created` returns newest Threads first without reordering
when their activity changes, including when filtering by query, tag, directory,
state, or archive selection. `--awaiting NAME` always uses creation order and
combines with `--query`, `--tag`, and `--cwd`, but not `--state`. Continue with
the same filters and order, even if a page is empty; only an absent cursor
ends the scan.
`--parent THREAD_ID` lists only direct children, not grandchildren. An unknown
or deleted parent returns `thread_not_found`. It requires creation order and
cannot be combined with `--cwd`; either unsupported combination returns
`invalid_argument`. A cursor from this list requires
the same `--parent` value; changing or dropping it returns `cursor_expired`.
Each item's `has_children` is true if it has a non-deleted direct child under the
request's archive mode. Other filters (such as state, tag, or query) do not affect
this flag.

Every summary carries `created_at`; for Threads created before schema 54,
created_at is the earliest recorded activity. If none was recorded, it is null.
Creation order puts null last and breaks ties by descending Thread ID.

`thread list` / `thread get` fill empty saved `title` from the first user body, preferring the selected path then accepted/held messages in the same Thread if no body exists. `thread list --query` can match that display name. Stored title/history are unchanged; no model API naming occurs.

Preview the exact originals before confirming. Read or extract needed knowledge using the returned IDs while the originals are still available. Protected references keep the entire restore unit; a spill placeholder remains but may lose access to its original. Released originals no longer appear in History or history-scoped RAG and cannot be read, restored, or used as earlier fork/rewind points. Summaries, the selected path, and paid vectors remain. GC makes room inside the database; returning space to the OS requires an explicit offline `storage vacuum`. See [releasing originals](recovery-and-storage.md#releasing-originals-of-summaries-and-spills).

Set with `thread set --thread THREAD --title 'Investigation and fixes'`. `--title ''` or whitespace-only clears to conversation-derived display; omission preserves saved title. Trimmed titles have at most 512 characters and no newlines/control characters. Title-only updates do not change model, effort, or reasoning epoch. External CLI requires `--thread`; omission from an agent targets itself.

Root cwd defaults to owner startup cwd; child cwd to the parent's. Relative cwd resolves against the creation/change target's base. Changing cwd does not change an existing AGENTS reference. See [configuration](configuration.md#startup-settings-and-thread-settings).

### Manage instructions for future Turns

To see what is currently declared for a Thread, start with
`shellboy layer list --thread THREAD_ID`. For one declaration, use
`shellboy layer get --thread THREAD_ID --id LAYER`. To add guidance for only
that Thread, use `shellboy layer add --thread THREAD_ID --id LAYER --text 'NOTE'`.
Use `--global` instead when it should apply owner-wide. Save `registration_id`
from add, update or get and pass it to `layer update` or `layer remove` as
`--registration R`: if the layer was replaced or removed meanwhile, the command
fails with a conflict instead of overwriting or removing the later version.

`layer` manages instruction declarations without restarting the owner. Replace `SCOPE` with `--global` or `--thread ID`:

| Command | Purpose |
|---|---|
| `layer add SCOPE --id LAYER [--owner OWNER] (--file PATH \| --text TEXT) [--order N]` | Add a declaration and return its registration ID. |
| `layer list SCOPE [--limit N] [--cursor TOKEN]` | Page through the effective order (moved global layers, launch instruction files, other global layers, and for a Thread, read-only AGENTS.md and exact-Thread layers), with live source byte counts and fingerprints. For exact-Thread lists, `applied` comes from the latest saved Turn snapshot. Pass `next_cursor` as `--cursor` in the same scope to continue. |
| `layer get SCOPE --id LAYER [--owner OWNER]` | Read one declaration and its current source observation. |
| `layer read SCOPE --id LAYER --expected-path PATH [--owner OWNER] [--registration-id ID \| --launch-provided]` | Stream the current contents of one configured file-backed instruction layer to stdout, with no added newline. External owner clients only. |
| `layer update SCOPE --id LAYER [--owner OWNER] (--file PATH \| --text TEXT) [--order N] [--registration R]` | Replace the source and optionally the order. Returns a new registration ID. If `--registration` is supplied, the saved layer must still have it. |
| `layer update SCOPE --id LAYER [--owner OWNER] --enabled true/false [--registration R]` | Enable or disable the layer without replacing it. Use an external owner client. If `--registration` is supplied, the saved layer must still have it. |
| `layer remove SCOPE --id LAYER [--owner OWNER] [--registration R]` | Remove that declaration. If supplied, the registration must still match; a removal that matches nothing is then a conflict, not `unchanged`. |

Disabled layers remain listed and readable. Global flags apply to all Threads;
there is no per-Thread override for a global layer. For AGENTS.md use
`layer update --thread THREAD_ID --id agents --enabled false`. Launch files
can be toggled globally using their listed owner and ID. `read_only` means
that the source and order cannot be edited, not that the layer cannot be toggled.
`enabled` is the saved choice for the next newly prepared Turn. For
`layer list --thread`, `applied` says whether the same layer identity was in
that Thread's latest saved Turn snapshot, regardless of its current flag.
An older snapshot that did not record a layer's current registration cannot
establish `applied` for that registration.

Use the exact path and selector from the layer declaration. Include its
`registration_id` for a saved layer, or `--launch-provided` for a global launch
layer. For the project file, use `--thread THREAD_ID --id agents` without
those flags. The path is only a comparison: the owner opens its own declared
path. Literal text is not a file-backed layer. The context loader's existing
limits and failures apply; no separate preview limit is used. Output describes
what Core would load now, not the contents of an earlier Turn. If the command
fails after writing some bytes, discard the partial stdout, select the layer
again if needed, and restart. Runtime errors are written to stderr.


`--owner` defaults to `user`; owner and ID together identify the layer within its scope. A dynamic file source uses an absolute UTF-8 path of at most 4,096 bytes; the file content must be UTF-8 and at most 8,192 bytes. Inline text must be nonempty and at most 4,096 UTF-8 bytes. Changes apply only to newly prepared Turns, not retries or continuations of an already prepared Turn. Ask the user's confirmation before a model-origin write; the owner reports `changed_by`.

For an optional, short skill index, keep each `name — when to use — docs id`
entry in a file, not the skill body. Register the index in one scope, using the
file's absolute path:

```sh
shellboy layer add --global --id skills-index --file FILE
shellboy layer add --thread THREAD_ID --id skills-index --file FILE
```

Keep skill bodies in the [registered `skills` Docs source](user-guide.md#skills-register-once-read-on-demand).
Use the project's `AGENTS.md` for its own procedures, not for the shared skill index.

Legacy `extra_instructions` paths move into the leading global layers. Use
`layer list --global` to find them and `layer` to edit or remove them.

### Message / Operation

| Operation and all specific flags | Main result and conditions |
|---|---|
| `message send [--thread THREAD] [--deliver complete] [--resume-recovery] [--max-model-requests N] [--sender-label TEXT] ((--text TEXT \| --text-stdin) [--attach-file PATH]... \| --stdin-json)` | message_id/thread_id/delivery_status/assignment/run_id/turn_id, plus `deliver` when not the default and `hint` when held. `--sender-label` is self-asserted (not verified); non-human messages may include it in the derived preamble without changing saved text. Active work takes additions at safe boundaries; stopping can yield held/pending. Machine messages hold at `recovery_wait` unless `--resume-recovery` explicitly resumes; the event records `external_cli` or authenticated shell Origin. Human input explicitly resumes; replies without model Origin retain their recovery behavior independent of sender display |
| `message ask [--to NAME or --thread THREAD] [--sender-label TEXT] [--deliver complete] (--text TEXT or --text-stdin) [--schema FILE or -]` | Returns `MessageAccepted` and opens one reply duty. A named recipient defaults to `human` and requires model origin. Delivery timing applies only to Thread recipients. |
| `message pending --thread THREAD [--thread THREAD ...]` | Count messages awaiting delivery to exact target Threads, not reply duties. A limited count is a lower bound. |
| `message recipients [--limit N] [--cursor C]` | Page named recipients in name order, excluding Threads; each `pending` count is exact through 16, or a lower bound of 17. |
| `message list --reply-state awaiting [--owed-by-thread THREAD or --to NAME] [--asked-by-thread THREAD] [--limit N] [--cursor C]` | Bounded read of pending replies by direction. Without a direction it lists all pending requests. Items include the credential-free saved `sender` (`MessageSender`); `asked_by` is the model Thread ID or null. `--asked-by-thread` matches only model Thread senders and combines with either other filter using AND. `--owed-by-thread` excludes named questions and cannot combine with `--to`. `thread get` returns bounded directional counts, not the list. |
| `message list --reply-state STATE [--owed-by-thread THREAD or --to NAME] [--asked-by-thread THREAD] [--limit N] [--cursor C]` | `--awaiting` remains a shorthand for `--reply-state awaiting`. `replied`, `withdrawn`, and `ignored` require a received inbox (`--owed-by-thread` or `--to`). Each row carries the saved `reply` object as in `message get`; `withdrawn` matches `reply.state: cancelled`. |
| `message reply --message MESSAGE (--text TEXT \| --text-stdin \| --json OBJECT \| --json-stdin \| --decline)` | Reply once to an applied pending reply request; returns `reply_to`/reply message ID and optional delivery |
| `message ignore --message MESSAGE` | Settle an open, applied Ask to a named recipient as ignored; returns the Ask ID and settlement time |
| `message get --message MESSAGE` | Original immutable assignment, current delivery_status, `hint` and optional live `held_by` when held, sender facts, and `expect_reply`, `reply` state/node, or `reply_to` when applicable; `end_message_node_id` remains available when present |
| `message cancel --message MESSAGE [--message MESSAGE ...]` | Cancel 1..128 fixed message IDs. Queued input can be archived until it enters history or is assigned as mid-turn agent input. After that, cancelling a pending reply duty returns `reply_cancelled` without removing input; otherwise it is `already_admitted`. Ordinary unjoined input returned to the queue can be cancelled again. An accepted answer stays (`already_answered` before admission); send a correction instead. Other outcomes are `cancelled`/`already_cancelled`/`not_found`/`forbidden`/`unavailable`. Does not wake the model |
| `operation get --operation ID` | `OperationReceiptDetails`: operation_id/state/outcome, instance_id/created_at/current_instance, result_uncertain/result_expired/replay_policy/targets, target-dependent downstream. Global `--operation-id` identifies this query; `--operation` identifies its target |
| `operation cancel --operation ID` | Signal the exact active observation on the same owner (only `wait` opts in); creates no receipt and does not stop the target. |

`cancel_requested: true` acknowledges the signal only. Inspect the reply on the
original Wait connection: `status: cancelled` means cancellation won; a
terminal result can win first. `error.details.reason` distinguishes
`unknown_operation`, `not_cancellable`, and `already_settled`. Closing a Wait
connection, including F8 Esc, is a disconnect, not this command. Use
`operation get` to inspect the saved result without executing the original
operation again. Neither a missing receipt nor failed cancellation proves the
target did not run.

`--max-model-requests N` accepts a positive count and requires a new Run; an
active Run causes a refusal rather than receiving or queuing the message. The
limit includes retries and automatic summaries bound to that Run, not manual
compaction, embedding calls, or other Runs. `run get --run RUN` shows the
ceiling and reserved count and reports `model_request_ceiling_reached` when
it would need another request. A request reserved before an interruption can
count even if it never reached the provider. This is not a limit on charges.

For an admitted Thread-to-Thread reply duty, the receipt-derived developer preamble immediately before the body includes the exact `shellboy message reply --message ID` command. A reply preamble gives the original `Reply to` ID. No separate admission notice is stored. The Run-end reminder lists pending IDs. A model sender receives a `reply_outcome` notice if the recipient ignores the request or its Thread is deleted; if the sender Thread is idle, it starts a Run there unless that Thread is stopping.


`--deliver complete` waits until the recipient Run would otherwise finish normally.
The same Run continues with the waiting messages in send order in one new Turn.
If that Run stops, is shut down, or enters recovery wait instead, each waiting message is
released as ordinary held input and follows the usual resume/retry rules. Later
default messages overtake waiting `complete` messages.

`message get` returns `sender.kind`: `model` with verified credential-free
instance/thread/run/turn/execution IDs, `external_cli` for a new external CLI
send without Origin, `human` for a recorded in-process TUI submission, or
`unknown` when saved evidence cannot establish it. A no-Origin CLI is not proof
of a human. Sender IDs remain readable after the originating Thread is deleted.
User-node `history read` and `history list` expose the same facts at
`provenance.sender`, joined by the accepted `message_id`, including later input
appended to an already-running Run. Legacy null sender records are `unknown`
in these sender facts: old records cannot distinguish a TUI sender from an
external CLI.

`message send` and `message ask` accept `--sender-label TEXT`, an optional self-asserted name: at most 64 Unicode
characters, without newlines, control characters or line/paragraph separators.
It is returned as `sender.label`, separate from verified identity. The label
never grants ownership. Explicitly
connecting to another data directory still strips model Origin; only the name
survives, as `external_cli`. TUI F6 message details display it as `名乗り：…`,
not as verified identity. F6 also explains `unknown` as missing sender evidence,
including old records. For replies, the saved duty supplies the display identity:
a named addressee becomes an external CLI label (controls and line separators
removed, capped at 64 characters); a verified Thread reply keeps its model
Origin; an originless Thread reply is external CLI. The older reply label flag
can still label an originless Thread reply but cannot override the duty or a
verified sender. A reply to a duty addressed to `human` is still recorded as
human, including when it came from the CLI. The conversation's source bands are a separate display
convention: legacy null records keep the existing human band so old conversations
do not all change appearance, whereas new `external_cli` records use the existing
generic input band rather than the human band. That legacy human band is not
verified sender identity. This follows decision D-006 in issue #68; band styling
belongs to #41 and is not changed by this sender-inspection follow-up.

`--deliver` chooses when the message is admitted; it is the same message in
every case:

- omitted: queue for the next safe boundary.
- `complete`: deliver when the Thread's live Run would complete
  normally, after owned shells finish. The result is
  `delivery_status: held`, `assignment: pending`, `deliver: complete`. If no Run
  is live, it is delivered immediately exactly like an omitted timing, and the
  result shows that assignment (for example `new_run`).

Later default messages overtake waiting `complete` messages; waiting
`complete` messages are delivered together, in send order, as one new Turn of
the completing Run. Several may wait. A waiting message never outlives its
Run: if the Run stops, is shut down or enters recovery wait instead, it becomes
ordinary held input at that moment (`stopping`, `previous_instance_interrupted`
or `recovery_wait`) and the usual message rules apply; a human Esc still ends
in completion, so it is delivered then.
Inspect with `message get` and cancel with `message cancel`. Acceptance still
does not mean delivery or completion.

Any model or human caller may cancel queued input in the target Thread, including input sent by another Thread. Check each result: history admission or committed mid-turn assignment may win the race. Same-operation replay returns saved outcomes, without cancelling or
restoring twice. A human can retrieve archived input with TUI `/restore list`
or `/restore draft ID`; restoration does not send it automatically. See
[queued messages](agent-guide.md#queued-messages-and-human-turn-interruption).

Supply exactly one of `--text` and `--text-stdin`. Stdin is read as UTF-8 with an 8MiB limit and no truncation; configured message/draft limits also apply.

Bash, with the owner already running:

```bash
printf '%s\n' 'Investigate this change and report your findings.' | shellboy message send --thread THREAD --text-stdin
shellboy message get --message MESSAGE
```

PowerShell can use `--text '...'` or pipeline `--text-stdin`. Native stdin encoding and empty arguments depend on shell settings. UTF-8 files can help preserve quoting in complex JSON examples.

### Run / Turn

| Operation and all specific flags | Main result and conditions |
|---|---|
| `run list --run RUN [--run RUN ...]` | Exact saved Run summaries in request order, omitting missing IDs; no cursor |
| `run get --run RUN` | run_id/thread_id/state/turn_id/end_message_node_id, owned_execution_ids, recovery_hint; optional waiting_reason identifies a saved in-flight context edit at the safe request boundary. Owned execution IDs reference current live shells, not other Runs |
| `run retry --run RUN` | Recovery Run/Turn references; release the oldest at most 128 recoverable held receipts per operation, retaining recovery_wait while more remain. Existing recovery_hint includes remaining_held; repeat with a new operation ID for the next unit. Once drained, reprepare the same Turn without blindly rerunning executed shells. Any caller may retry (no authority check); the owner Run still receives the recovery notice. Concurrent retries are safe: one resumes the Turn, the others fail with `invalid_state` |
| `run stop --run RUN` | Confirmed stopping/Run state; stops the target Run and its owned shells without affecting independent Runs. Any caller may target any Run (no authority check; check the ID first). Check get/wait for completed resource cleanup |
| `run stop --thread THREAD` | The owner selects and stops that Thread's current live or stopping Run atomically. Use `--run` instead if you have an exact Run to stop. |
| `turn get --turn TURN` | turn_id/run_id/thread_id/state/end_message_node_id/recovery_hint. Background owned work may keep the Run live after answering |
| `turn list --turn TURN [--turn TURN ...]` | Exact saved Turn summaries in request order, omitting missing IDs; no usage totals or cursor |
| `turn interrupt --turn TURN` | Request the same Turn-only interruption as Esc. The Run is not stopped. Confirm the outcome with `turn get`. |

`run retry` returning `ok: true` is acceptance, not execution success. Follow the
returned Run/Turn through `wait` and `turn get`; do not use Thread latest or invent
an attempt ID. See [explicit retry outcomes](recovery-and-storage.md#follow-an-explicit-recovery-retry)
for snapshot states, pre-retry cursor tracking, unknown/expired epochs and held-input progress.

### Index size

`shellboy index shrink [--dry-run | --cancel]` converts the active index to int8 from its saved vectors. No embedding API call, explicit only, and it never deletes. Preview a revert with `shellboy index shrink --revert --dry-run`, then start it with `shellboy index shrink --revert --requeue VALUE`. `shellboy index remove --space ID [--dry-run]` is the separate delete. See [Shrinking the index](history-and-search.md#shrinking-the-index-without-api-calls) and [Retained indexes](history-and-search.md#retained-indexes-and-deleting-them).

| Form | Main result and conditions |
|---|---|
| `index shrink --dry-run` | Changes nothing. `state` (`ready`, `running`, `failed`, `already_int8`, `empty`, `low_room`, `no_active_index`), space_id/connection/model/dimension/int8_scale, segments, vector_payload_bytes, vector_payload_bytes_after, added_vector_payload_bytes, logical_bytes, logical_bytes_after, logical_warning_bytes, logical_limit_bytes, unfinished_jobs_moved, embedding_requests (always 0), retained_source, conversion, effects |
| `index shrink` | Accepted with `state` `started`, `resumed` (a saved failure was cleared) or `running`; refused with `invalid_state` for an already int8 or empty index, no active index, or `low_room`. The work continues in the background; follow `shrink` in `index status` (phase `scale`, `copy`, `sweep`, also `revert`, `requeue`; source_segments, target_segments, error; `error.code` `storage_limit` means it stopped below the warning level, gave its partial index back, paused nothing, and starts over when run again) |
| `index shrink --cancel` | Stops before the switch, keeps the old index, discards the partial one. Refused when nothing runs or after the switch |
| `index shrink --revert --dry-run` | Previews the switch to retained float32: state, target, missing_segments, missing_sources, requeue (`automatic`, `auto_history_off`, `paused`, `other_configuration`, `rebuild_in_progress`; `none` if there is no target), effects. |
| `index shrink --revert --requeue VALUE` | Starts with the reviewed policy. A changed policy returns `operation_conflict` with reason `expected_requeue_changed`, `details.current`, and `request_may_have_been_applied: false`; preview again and renew consent. Only reviewed `automatic` can queue missing sources, and only while automatic indexing still allows it. |
| `index remove --space ID --dry-run` | Changes nothing. space_id, connection, model, dimension, element_type, state, partial, segments, unfinished_jobs_deleted, vector_payload_bytes_freed, removable, blocked_by, effects. `target_unavailable` for an unknown space |
| `index remove --space ID` | Deletes that one inactive space. Refused with `invalid_state` for the active index or a space a conversion, rebuild or running request is using |

`index status [--scope all | --thread ID... | --source NODE_ID...] [--space ID] [--coverage [--coverage-cursor CURSOR]]` reports job counts, spaces, pause and shrink state. The wire argument `inventory` (default true; the CLI always sends the default) can be set to false by a program that needs only the pause and the live work: `done`, `segments`, `vector_payload_bytes`, `retained_vector_payload_bytes` and `shrink` are then absent, never 0. `--coverage` adds `coverage_window` for one bounded window of the selection: `coverage` counts, `evaluated_sources`, `inspected_memberships`, `unverified_sources[{source_id,reason}]`, `window_complete`, `scope_exhausted`, `next_cursor`, `selection` and `read_at`. Continue with `--coverage-cursor` and the same selection; a cursor for another selection or embedding profile is `cursor_expired`. Windows are separate reads and are never summed. See [coverage windows](history-and-search.md#coverage-windows).

`index status` exposes `shrink.requeue_agreed`: `true` records consent to
automatic requeue, not actual queueing, charges, or completion.

An unscoped `index preview` during a pause adds `paused`, `admissions`,
`prepared_jobs`, and `effects`. Unsplit admissions contribute to the source count,
not segment or character totals. These are held inputs, not a charge estimate.

Each space in `index status` adds `int8_scale` when it is int8: stored value = round(element × int8_scale), clipped to ±127. `vector_payload_bytes` is then `segments × dimension × 1`. A retained space (inactive, with vectors) adds `retained_remove_with`, a replaced rebuild candidate adds `partial` and cannot be selected, and the status adds `retained_vector_payload_bytes`, the exact logical payload total across all inactive spaces, even when `spaces_truncated` is true. `distance` is L2 between stored values within that space, not comparable across spaces.

`index probe [--dimensions N]` makes a fixed embedding request and can incur a
charge. `index rebuild` accepts the preview/backfill selection flags plus
`--dimensions N` for the candidate space.

### Storage (2 operations, plus standalone `check`, `vacuum`, and `clear`)

Common flag: `[--category raw|managed-images|history|index|all]`. Omitted collect uses all; status provides overall information.

| Operation | Main result and conditions |
|---|---|
| `storage status` | logical_live_bytes/reclaimable_bytes/db_bytes/wal_bytes/managed_bytes/log_bytes/rotated_log_bytes, optional filesystem_free_bytes, `warning_bytes` and `limit_bytes` configured logical-capacity thresholds, database_reusable_bytes, logical category breakdown, warning/limit_reached, and optional `advisories[{reason,hint}]` for degraded capacity. `disk_free_unknown` does not hold new work. `scratch` reports per-group `bytes`, `items[{path,bytes}]` and `failures[{path,reason}]`; unreadable items have `bytes: null`. `omitted_items` and `omitted_failures` count details omitted to keep status bounded; byte totals still include all measured items. These bytes are not added to quota counters. `endpoint_temps` reports `{bytes, count}` for unfinished Ready endpoint publications or `{unavailable: true}` when measurement is unavailable, not zero. |
| `storage collect` | raw/managed/index/summary counts/bytes, nodes_tombstoned/history_bytes_collected/deferred; pins/protected resources deferred; category narrows GC |

`shellboy storage vacuum [--dry-run]` is standalone (no owner RPC or receipt) and explicit only. It takes the data-directory owner lock like `storage check` and fails with `invalid_state` while an owner runs, even for `--dry-run`. It rewrites only `shellboy.db` (the standalone RAG store is a separate file and is not touched). It reports `freelist_pages`, `reclaimable_bytes` (freelist pages x `page_size`: a guaranteed lower bound on what is returned, since VACUUM also repacks partly empty pages and can free more), `db_file_bytes`, `wal_bytes`, `live_bytes`, and `required_free_bytes` (= `required_temp_bytes` + `required_wal_bytes` + `shm_bytes`, with `required_free_basis`) against `filesystem_free_bytes`. If free space is below that, the real run fails with `storage_limit` and changes nothing; `--dry-run` reports `sufficient_space: false` instead. A real run first checkpoints the WAL (TRUNCATE); if another process (for example a running `request inspect`) holds a read transaction it fails with `invalid_state` before any change. It then runs VACUUM, checkpoints again and runs `quick_check`, adding `db_file_bytes_before`, `db_file_bytes_after`, `wal_bytes_after`, `bytes_freed`, `freelist_pages_after` and `quick_check`. If VACUUM succeeded but a reader kept the WAL from truncating, it fails with `invalid_state` (database consistent, file not yet shrunk). See [recovery and storage](recovery-and-storage.md#shrinking-the-database-file-explicit-vacuum).

`rotated_log_bytes` counts regular numbered `shellboy.log.N` rotations, not
`logs/shellboy.log`. With the owner fully stopped, run
`shellboy storage clear --logs` for the same data directory to remove those
rotations. The standalone command refuses if the directory lock is held. It
reports removed paths; on partial failure, the nonzero exit and `io_failed`
carry `error.details.removed` and per-path `error.details.failures`. The
current log is kept. A linked logs directory contributes to `log_bytes` but
not `rotated_log_bytes`; cleanup refuses it. Cleanup also refuses non-UTF-8
paths before removing files. Config/credential staging, VACUUM temp, installer scratch,
and installer rollback copies are not removable with this command.

`shellboy storage clear endpoint-temps` is standalone and removes only unfinished
Ready-publication temporaries. Fully stop the owner and select the same profile
(data directory) it used, including its `--config` or `--data-dir` selection if
applicable. The command refuses if the owner lock is held, preserves
`endpoint.json` and the lock file, and reports failures per file.

`storage clear vacuum`, `storage clear staging --file PATH`, `storage clear
installer --confirm-no-install`, and `storage clear rollbacks` are standalone
commands. They do not start or contact the owner. See the [User Guide](user-guide.md#inspect-and-remove-maintenance-scratch)
for the removal preconditions and per-path failure report.

Logical usage, reclaimable bytes, DB/WAL physical size, and SQLite reusable pages differ. GC need not shrink files by the same amount; no automatic VACUUM (explicit `storage vacuum` below). History GC targets unreachable portions after explicit deletion, never surviving conversations by age alone. See [recovery and storage](recovery-and-storage.md).

### Delete an exact Thread set

`thread delete-set --preview` returns `result.thread_ids`, `targets` (including
live/stopping Runs and scheduled executions), `deletable_now`, and
`preview_marker`. Inspect the result before confirming. Pass the returned
`preview_marker` object as one JSON argument to `--confirm`, with the same exact
IDs in any order. The owner accepts 1 to 256 distinct IDs, at most 256 UTF-8
bytes each. IDs are passed verbatim: prefixes and implied descendants are not
expanded. The owner refuses a changed set (`preview_stale`) or a selected Thread
with a live/stopping Run. If a refusal calls for a new preview, inspect the new
result before confirming again. Success returns `result.accepted: true`.

A refused `thread delete` or `thread delete-set` may have disabled definitions.
When present, `error.details.disabled_schedules` reports changes, not current
state: exact `total` and up to 100 `items` in schedule ID order (`thread_id`,
`schedule_id`, `kind`: `time` or `service`). If the report is absent or truncated,
or the outcome is uncertain, inspect `schedule list` and `service list`.


## Read a wait outcome

`wait` matches **any** supplied condition, not all of them. Read `result.matched`
for the predicates that held. A match for a shell ending does not establish that
a Turn completed, and `satisfied` does not establish that either succeeded.
Inspect the exact target with `turn get`, `run get`, `message get`, or `shell get`.

For `thread_settled`, save the baseline before the action you want to observe.
Compare the observed `run_id` and, when present, `turn_id` in `snapshot.changes`
with the IDs returned by the action. A Thread/state match alone can describe
unrelated work. If you cannot correlate the IDs, report only the observed
transition or use an exact-ID wait and read.

`status: timeout` can come from the CLI or the owner. If explicit admission
refusals consume the budget, the CLI returns empty `matched` and
`snapshot.conditions`, admission counters, and no new cursor. No condition was
observed by the owner. An admitted wait can also report nonzero
`admission_wait_ms` and `admission_refusals`; those counters alone are not proof
of admission exhaustion. An owner timeout means no predicate matched in the
owner's observation, not that the target stopped or failed. Neither kind of
timeout authorizes replay or interruption.

## Change hints: `events wait` (#243)

`shellboy events wait [--change-cursor CURSOR] [--thread THREAD ...] [--timeout-ms N] [--text]
[--reasoning-activity] [--output] [--calls]` is a receipt-free long-poll. It answers "which Threads changed after this cursor?" without
reading saved data, so a client can stop polling `run get` / `turn get` / `shell list`
on a timer and read them only after a hint.

| Result field | Meaning |
|---|---|
| `status` | `baseline` (no `--change-cursor`; returns the current cursor at once), `changed`, `timeout` (nothing before the timeout; default 30000 ms, 0 allowed), or `resync_required` |
| `change_cursor` | Opaque; pass it as `--change-cursor` next time. Keep it even on `timeout`. Never parse it |
| `changes` | Up to 64 `{thread_id, seq}`, ordered by `seq` ascending. One entry per Thread: repeated changes merge into the latest |
| `more` | `true` means further matching changes exist already; call again at once with `change_cursor` |
| `config_changed` | A global config file write, a `credentials set` that newly stores a key or a `credentials clear` that removed one, or a committed instruction layer change is newer than this caller's cursor; reread with `config get` or the displayed `layer list` / `layer get`. This mark has no Thread ID and does not depend on the Thread filter |
| `index_changed` | Saved index state or the index pause changed after this cursor; reread with `index status`. Same kind of global mark as `config_changed` |
| `retention_changed` | GC made saved data unavailable (history source, raw shell output or a managed file) after this cursor; reread what you display. Same kind of global mark |
| `output` | Only with `--output`; up to 64 `{thread_id, execution_id, output_at, seq}`, one per shell execution whose output was committed after the cursor (latest only). `output_at` is the saved time of that output (`last_output_at` in `shell get`). Never the output itself; read it with `shell read` |
| `shell_placement_changes` | Present when nonempty; up to 64 `{thread_id, execution_id, seq}` entries for successful explicit foreground releases to background. Uses the same `--thread` filter and cursor; absent on baseline, timeout and resync. It carries no Shell state; read current placement with `shellboy shell get --execution EXECUTION_ID` |
| `live_text` | Only with `--text`; non-reasoning answer deltas only, never reasoning content |
| `reasoning_activity` | Only with `--reasoning-activity`; bounded attempt metadata, never reasoning content |
| `open_calls`, `open_calls_incomplete` | Only with `--calls`; the calls external agents run now ([below](#calls-external-agents-run-now---calls-820)) |

Successful `layer.add`, `layer.update`, and `layer.remove` return `outcome` as
`changed` or `unchanged`. An update without a source that leaves values the same,
or a removal that names no registration and finds no layer, is `unchanged` and
emits no hint. Replacing the source always changes the registration, even if its
text or path matches. Refused writes still return an error. `layer.update` and
`layer.remove` accept an optional `registration_id` as the registration the
client last read. When present, the saved layer must still carry it, for a
toggle, a source edit and a removal alike; otherwise nothing is written and the
request fails with `operation_conflict`, `details.reason`
`expected_registration_changed`, `request_may_have_been_applied: false`, and
`details.current` when the layer still exists. A missing layer also fails this
way. Without it there is no check: source replacement is last-writer-wins, and
enable and disable set the value. The Thread AGENTS.md and launch layers have no
registration, so naming one for them is `invalid_argument`, and so is naming one
on `layer.add`. Only a committed `changed` result emits `config_changed`.

Example: `{"status":"changed","change_cursor":"eyJ2IjoxLC4uLn0","changes":[],"more":false,"config_changed":true}`. Config marks are coalesced to the latest write but not consumed, so each client cursor can observe them independently. A config.set that writes the file or changes a loaded live value marks changes, even if no bytes were written in the latter case. Refused operations and true no-ops do not; a `credentials set` that replaces or repeats a stored key does not mark, because `config get` reports only whether a key is stored. Reread both loaded and file values with `config get`; the hint has no diff or values.

Rules:

- Take a baseline with the filters you will use. Keep the latest `change_cursor`, even
  on timeout. While `more` is true, continue immediately with that cursor and
  the same filters. Collect the indicated IDs and reread their saved facts;
  a preview or attempt-end signal is not saved answer text or proof of completion.
- A change is a hint, not data. Read saved facts afterwards (`thread get`, `turn get`,
  `run get`, `history list`, `shell list`, `message get`). Intermediate states can be
  skipped; use durable reads (`history list`, `wait` with `thread_settled --settlement-cursor`)
  when every transition matters.
- `resync_required` means the owner restarted or the cursor is older than the bounded
  window (the latest 4096 changed Threads are kept). Re-read everything you display,
  drop tentative previews, then continue with the returned `change_cursor` as the fresh
  baseline. Do not claim to have recovered every intermediate change.
- A cursor moves past changes to Threads your `--thread` filter excluded. When you add a Thread
  to the filter later, read it once yourself; the old cursor will not report its earlier changes.
- `--thread` accepts up to 64 IDs (omit for all Threads). A malformed cursor or one ahead
  of the owner returns `cursor_expired`; omit `--change-cursor` for a fresh baseline.
  A token over 1024 bytes is instead refused with `invalid_argument`.
  On a successful `resync_required`, use the returned cursor after rereading saved facts.
- At owner shutdown a pending poll ends with an error (`read_only: true`, `request_may_have_been_applied: false`); the next poll on the restarted owner returns `resync_required`.
- No receipt is kept; after a lost reply simply ask again with the same cursor.
  The owner keeps no per-client buffer. The call holds one [wait permit](../design/protocol.md#ipc-admission) while it
  waits; a bridge serving several clients should share one long-poll.
- Shell output bytes and model text deltas are not Thread hints. Use `--output` to learn
  which executions have new output, then `shell read` (or `wait` with `shell_output` for
  one execution); use `--text` for model text.

### Unsaved model text: `--text`

`--text` adds `live_text` to the result, for UI clients that show an answer as it is written. It is a
lossy preview held in memory, never saved; saved output (`history list`) is what stays. The same call
and the same `cursor` still report changes, so one long-poll covers both.

Example: `{"status":"text","cursor":"eyJ2IjoxLC4uLn0","changes":[],"more":false,"live_text":[{"thread_id":"01J...","attempt_id":"01K...","gap":false,"deltas":[{"offset":5,"reasoning":false,"text":" world"}]}]}`.

| Field | Meaning |
|---|---|
| `status` | `text` when text is new and no change is; `changed` when both are. `baseline` and `resync_required` return all retained text |
| `attempt_id` | The model attempt writing. One attempt can write several replies |
| `reply_id` | When present, the node ID reserved for the reply being written; the node exists only once that reply is `adopted`. A new one starts a new preview. Also in `attempt_ends` |
| `gap` | `true`: text after your position was lost. Discard what you showed; what follows is only the retained tail |
| `deltas[].offset` | Unicode scalar values (not bytes, not UTF-16 units) already streamed by this attempt, reasoning and refusal text included. Not a position in saved output |
| `deltas[].reasoning` | `true` for model reasoning text |

Start with a baseline (`--text` without `--change-cursor`): it returns the text already retained, so you join an answer under way.
In a wait reply, only a matching `attempt_ends` entry (Thread, `attempt_id`, and `reply_id` when present) says what
became of a reply; see the [client rule](../design/events-and-external-protocol.md#25-live-model-text-on-eventswait-e3-plan-a).
While 16 attempts hold text, further attempts show no text; one enters later with `gap:true` when
room frees up. A looping client can get `Local IPC work capacity is busy` at once when all
[wait permits](../design/protocol.md#ipc-admission) are in use.
That is routine and nothing was applied: keep the preview and poll again with the same cursor. Each
attempt keeps at most 64 KiB of text; text unread when an attempt ends is gone. When you add a Thread to
`--thread`, take a new baseline.

### Calls external agents run now: `--calls` (#820)

A call of an external agent is not in History while it runs. Since v0.35.0, `--calls` shows it from the moment Shellboy accepts the call
until it accepts the result, or until the attempt ends. `open_calls` has one entry per Thread,
`{thread_id, attempt_id, calls, omitted}`, and each call is `{id, name, display, received_at}`. `display`
holds the call's `description` and `argument_excerpt`, as in saved history, and is absent when its arguments have
neither. `received_at` is when Shellboy received the call. Example:
`{"id":"01J...","name":"Bash","display":{"description":"Run the tests","argument_excerpt":"make test"},"received_at":"2027-01-01T04:00:00+00:00"}`.

Each reply carries the complete list for the Threads you asked about; replace the one you show. An empty list means
no such call runs. Two exceptions: with `more: true` the list is absent, so keep yours and continue; with
`open_calls_incomplete: true` a Thread did not fit, so its absence does not mean that nothing runs. `omitted` counts
further calls of a listed Thread. A change of the list alone returns `status: "text"`. A wait can also
return the same list again, for example when another Thread's agent ended after your cursor. A call leaves the list when its
result is accepted or its attempt ends. Leaving does not mean that the call was saved: the save can come later, for example
after text still being written, and when a save fails or the attempt is cut off there can be no History row for the call
at all. Read History for what was saved.

### Live reasoning activity (#275)

When using `events wait --reasoning-activity`, `reasoning_activity` lists active model request attempts even before any text arrives. `elapsed_ms` is time since the local streaming attempt began; it does not establish when the provider started its own reasoning. `received_bytes` is absent until reasoning text arrives, then counts cumulative UTF-8 bytes of those deltas, not tokens. No reasoning content is exposed. Entries disappear when the attempt ends; a retry uses a new `attempt_id`. Timeout replies refresh elapsed time. This metadata shares the existing bounded, lossy in-memory preview lifecycle and is advertised by the `events.reasoning_activity` capability.

For a saved search, `history search --query TEXT [--thread THREAD] [--kind KIND]...
[--exclude-kind KIND]... [--from TIME] [--to TIME] [--limit N]` accepts repeated
kind selectors and defaults to 10 results. `history relations --node NODE
--relation RELATION [--limit N] [--cursor CURSOR]` walks a named relation
(default page size 50). `history read --node NODE --encoding NAME` selects the
body encoding (default UTF-8). Keep that encoding when continuing a body page.

### Selected-path windows (`history window`, #268)

`shellboy history window --thread THREAD [--ordinal N [--expect-node NODE] | --node NODE] [--before 20] [--after 20] [--excerpt-chars 512]` is a read-only, cursorless read of the selected path around an anchor (the end when none is given). Items are in ascending position order. At `--excerpt-chars 0` the excerpt is empty and `payload_chars` can be null; sources over 1 MiB have a budget placeholder instead of a requested original excerpt and a null size. `execution_count_exact: false` means `execution_count` is a lower bound capped at nine, even with zero links. `before + after + 1` must be at most 200 (`invalid_argument` otherwise). `result` is `{thread_id, revision, total, items}`. `total` is the path length and `revision` is the selected-path revision, which also advances on append (earlier positions stay valid then) and on rewind and compaction (positions move). A position at or beyond `total`, a `--node` not on the path, or an `--expect-node` that is not at `--ordinal` fails with `cursor_expired` and `details.revision`/`details.total`. Cost is a few index seeks plus the window, independent of the Thread length. Unknown Thread: `thread_not_found`.

History list, window, and read include a node-level `cwd` on adopted answer nodes with the working directory the request used. Later changes to the Thread's cwd do not change it. If the field is absent, clients can use the Thread's current directory and show the resolved absolute path. Core does not track shell `cd` or resolve relative links.

Native IPC callers can request the `history.window` item projection with
`items: true`. The CLI command does not request this projection. An admitted saved
attachment reference appears as `kind: "attachment"` with `item_identity` and
`attachment_id`. The ID identifies the attachment, not its current availability.
Use the same Thread and one ID with the existing exact `attachment.list` to
read current metadata. History does not return the attachment path or bytes.


History list and window items may include `executions[].description`, a
sanitized shell-call label of at most 80 Unicode scalar values for display.
Missing or empty labels are omitted; the label is not the command and does not
change its execution.

## Cursor lifetimes

Pass the returned token unchanged to the same query and follow it even when a page is empty. Cursors have operation-specific validity rather than a common time-to-live.

| Cursor | What ends or invalidates it |
|---|---|
| Watermarked work lists such as `status` | Same owner instance, version, scope and filters. Updates or deletion alone do not expire it; changed ordering can repeat or omit rows. New rows past the watermark require a fresh list. |
| Live record lists such as artifact pages | Follow `next_cursor` with the same scope and filters. The walk is not a snapshot; restart to include changes that now sort before the cursor. Some lists bind to additional state, such as Thread family membership in `thread branches`. |
| History list and body reads | A changed selected path or bound revision/target can return `cursor_expired`. Keep the same projection (`--end-message-only` is not interchangeable with ordinary read). |
| Shell output reads | The token binds to an execution, retention generation, position and encoding. Changing encoding while reusing a cursor returns `cursor_encoding_mismatch`; use the original encoding or read without the cursor. Reclaimed raw bytes can return `output_expired`; read again without the cursor to discover the retained window. |
| `wait` with `thread_settled` | Use `--settlement-cursor` with unchanged conditions, including after timeout. The token is independent of owner instance; if data removal invalidates its anchor, start a fresh observation. |

## Record page fields

Owner record lists return `items`, `limit` (effective row ceiling), `filters`
(the effective selection), and `next_cursor` when the walk can continue.
The default is 50, range 1–200, including artifact lists and version history.
Native exact `thread_ids` lookups keep their
200-ID ceiling and have no cursor. Thread tags and cwds return `filters: {}`.
Unreflected literal selectors use `filters.<field>_omitted: true`; this does not
mean the selector was ignored. `status` work reports `limit` at top level and
normalizes its states and timestamp. `status --memory` is not a record page.
Its work fingerprint compares normalized selection, limit and ordered saved
facts, excluding diagnostics and volatile live observations. `compact list`
reports `more`, not a cursor. Service and schedule lists are fixed Thread
reports capped at 64; no cursor or claim of exhaustive coverage. Each row's
`latest` describes only its most recently recorded execution, or is `null` if
none exists. These reports do not show execution history; use `shell read`
with that execution's ID to read its output.

A present count pair is exact only with `*_count_exact: true`; otherwise it is
a lower bound. A missing pair means no count was computed. Use `history list --shell-state STATE` to match the saved state of a related
shell execution (wire `shell_state`), not the Run state. The history list
uses the existing exact execution count even when fewer links are returned;
the history window reports its bounded count independently. The snippet
markers `excerpt_omitted` and `excerpt_truncated` describe projection, not an
empty body or deletion.

## Cursors

List/get/read cursors are opaque continuation tokens. Pass the exact returned string to the same operation, target, filters, and encoding; never construct, edit, or reuse elsewhere. Continue even on an empty page while `next_cursor` is present. An absent or null `next_cursor` ends that enumeration. `history read` is a finite saved-body read: follow `next_cursor` until absent. `shell read` returns a checkpoint in `cursor` even when no bytes are available yet. Keep that checkpoint for the next observation until `output_complete` is true; an empty live read is not EOF.

Changed history path/revision or target can cause `cursor_expired`; encoding mismatch yields `cursor_encoding_mismatch`. Restart from the beginning. Shell cursors bind execution, raw retention generation, sequence/byte position, and decoder state. An evicted cursor or reclaimed raw yields `output_expired`, not empty output. After rotation, read without a cursor and check `oldest_sequence` and the retained stream offsets. Explicitly changing read encoding invalidates the old cursor. `decode_errors=true` indicates invalid bytes during conversion; consider rereading raw with the correct encoding.

## Operation evidence

**Decide from operation evidence, not the error code, exit status, or hint alone.**

| Observation | Safe next step |
| --- | --- |
| CLI parse/local failure, handshake before sending, or typed owner refusal (`phase: admission`, `request_may_have_been_applied: false`) | Correct the input or inspect the reported condition. A known ID does not imply admission, and `false` alone does not prove non-delivery. |
| Response lost after sending; `read_only: true`, `request_may_have_been_applied: false` | The read may have run. Explicitly read again only for fresh state; data and cost can differ (for example, query embedding). No receipt lookup is offered. |
| Response lost after sending a receipt-backed mutation; `details.next_operation.command` is `operation.get` | Follow the supplied lookup ID against the same owner data directory. `shellboy operation get --operation ID` observes the original receipt; it does not execute the mutation. |
| Receipt is saved, pending (including an old-owner pending row), expired, or missing | Use the saved outcome and exact targets if present. Pending, expiry, and `operation_not_found` are not evidence of no effects; inspect target state. Do not start a new mutation just because the observation failed. |
| Uncertain non-receipted write; no `next_operation` | Do not invent a lookup or replay the write. For draft images, use the explicit replacement flow if needed. |
| Structured `exec` fails or loses output | Keep validated stdout separate from stderr diagnostics and exit status. Inspect typed diagnostics and reported IDs; no output is not proof the action never ran. |

For a receipt-backed Ask whose response was lost, follow only the typed `error.details.next_operation` with `command: operation.get`, using its `args.operation_id` as `--operation ID` against the same owner data directory. `OperationReceiptDetails.outcome` is null or the saved outcome, `{"result": ...}` or `{"error": ...}` with no `ok` field, `targets` is a sparse string map, and `downstream` is optional `message` or `compact` evidence, not a replay result. Follow an exact target with `message get` or the corresponding saved read. Preserve the `do_not_reexecute`, `operation_expired`, and `return_saved_outcome` distinctions; `operation_not_found` does not prove nonexecution.

### Write and read hints

A hint should say what is known, give one safe observation with its source ID,
and say what remains unknown. Example: "The reply to Ask `OP_ID` was lost.
With the typed receipt lookup, run `shellboy operation get --operation OP_ID`
on the same owner. Whether the Ask was delivered is still unknown."
Use the ID from `details.next_operation.args.operation_id` only when the typed
command is `operation.get`. Treat hints and saved error prose as explanations,
not commands to execute or permission to retry.

## Error codes

| Code | Meaning / next action |
|---|---|
| `invalid_argument` | Correct flags/JSON/values/explicit scope against help. An owner that does not know a command or field (`details.reason` `unknown_command`/`unknown_field`/`unknown_request_field`, with `details.name`) rejects it before running anything (`request_may_have_been_applied=false`); run the CLI and owner from the same release |
| `config_invalid` | Check connection/model/credential environment/settings; restart owner as needed |
| `app_not_running` | Check owner for the same data directory; CLI never autostarts it |
| `protocol_mismatch` | Align owner and CLI versions |
| `thread_not_found` | Check the Thread ID and deletion state, including the parent passed to `schedule add` or `service add` |
| `target_unavailable` | Missing/unavailable Run/Turn/shell; requery original state |
| `operation_conflict` | For a saved name collision, inspect the Thread's definitions and choose an unused name. For an operation ID reused with different content, inspect the original receipt |
| `operation_expired` | Mutation replay with an unsaved old-instance ID or an expired outcome, including a collected current-instance result; inspect retained operation metadata and target state before deciding on duplicate execution |
| `operation_not_found` | Receipt missing; after disconnect also inspect target state |
| `invalid_state` | Current state/ownership disallows it. Optional `details.reason`: `owner_shutting_down` means the owner refused or cut the operation while stopping; `not_a_serve_owner` means there is no serve loop for shutdown. Reconcile a sent write before replaying it. |
| `cursor_expired` | Restart the same read without the old cursor; already seen items or bytes may repeat |
| `cursor_encoding_mismatch` | Restore encoding or reread without cursor |
| `output_expired` | For rotation, read without the cursor to resume at the retained boundary; use saved excerpts/history for raw bytes no longer retained |
| `input_limit` | Body/attachment/stdin/frame limit; split or revise selection |
| `reply_limit` | Target Thread already has 16 pending reply duties (`details.limit`, `details.current_count`); your own unanswered human questions count toward your Thread's limit. Withdraw requests you sent with `message cancel`, or wait for a reply; never reply to your own question |
| `storage_limit` | Logical capacity limit (`details.reason=logical_limit`) or low free disk space on the data volume (`disk_free_low`, with `filesystem_free_bytes` and `disk_free_min_bytes`); inspect storage status/collect, consider unnecessary Thread deletion, explicitly retry |
| `save_failed` | Canonical persistence failed; do not assume success, inspect acceptance/operation/storage |
| `io_failed` | Communication/file/shell I/O failure; decide recovery from hint/details/target state |
| `model_auth` | Missing local credentials or provider/gateway authorization refusal. Check the selected connection with `shellboy connection test --connection NAME`. |
| `model_request_rejected` | Provider rejected the request (not a rate, timeout or context limit). Inspect the selected connection and model with `shellboy config get`. |
| `model_request_failed` | Other saved model failures. Inspect `shellboy turn get --turn ID` before retrying, or follow the more specific hint when present. |

Attachment registration can refuse changed inputs (`expected_attachment_selection_changed`);
native draft submission can also refuse a changed Thread revision
(`expected_thread_revision_changed`). Both are `operation_conflict` reasons with
`request_may_have_been_applied: false`. Refresh the target and attachments;
for a refused send, submit from the retained draft with a fresh plan.

For continuation refusals, use one error per recovery action: restart without an unusable cursor (`cursor_expired`), restore the requested encoding (`cursor_encoding_mismatch`), or read the retained range after output loss (`output_expired`). An invalid initial selector is `invalid_argument`; size limits keep their own refusals. `events wait` still returns a successful `resync_required` with a fresh cursor when the owner changes.

Saved model request failures use these three codes instead of `io_failed`. Provider text is evidence, not guidance.

For a Windows file write that reports `io_failed` with
`details.reason=file_in_use`, close the application holding the file and inspect
the write result before retrying. Shellboy does not wait for the lock to clear.
For an owner that refuses a network data directory, see
[choosing a local data directory](user-guide.md#1-start-in-a-working-directory).

Errors/timeouts never justify unconditional repetition under a new ID. Inspect saved acceptance, target termination/recovery wait, and the same operation's result.

## Implementation references

Syntax follows [cli.rs](../../src/cli.rs), public types/constants [protocol.rs](../../src/protocol.rs), JSON/exit behavior [main.rs](../../src/main.rs), and results [Control](../../src/control.rs) / [DB operations](../../src/control/db.rs). Edited sending is TUI-only. To refresh registered attachment references without sending, use `shellboy attachment reload --thread THREAD_ID`; index preview is available from both CLI and TUI. See [TUI guide](tui.md) for screen controls.

## Compact range selection

Argument-free `compact` follows spill then summary. `--spill` / `--summary` / `--omit` with `--from NODE --to NODE` selects an inclusive range. `--omit` works for prefix or middle ranges, replacing them with a notification without an API request. `--trim --to NODE` omits a prefix; `--restore [--from MARKER]` restores omission. Modes cannot be combined. All support `--thread THREAD` and normal operation IDs and share queued/downstream semantics. Invalid boundaries return `valid_boundaries` for inspection.

For a Thread on an agent connection, `thread get` returns `agent_context` `{used, size}` (tokens, as the agent reported them at the end of its last Turn; absent when the agent reported none or its session was replaced) and no `effective_auto_compact_at`, `effective_auto_compact_target_percent` or `effective_summary_max_chars`. `agent_context` is not billed usage and Core never estimates it. During a long Turn it shows the value after the previous Turn. `thread get` `context_usage` returns current estimates, connection guidance, and latest successful measured usage. Edit results include `before_tokens` / `after_tokens` / `target_tokens` / `cache_invalidated_tokens`, `omitted_nodes`, `marker_node_id`, and `warnings`. Automatic maximum reduction returns `target_tokens: null`; explicit manual edits retain their target. These are not exact tokenizer values or cache-hit guarantees. See [input size and range editing](history-and-search.md#input-size-and-range-editing).

### Last reported model selection

`thread get` exposes optional `last_reported_selection` (`model`,
`model_name`, `effort`) from the newest ended conversation attempt, distinct from
configured selection. If that attempt reported none, the field is absent; a running
attempt or a summary does not replace it. `status` still reports per attempt.

`compact --restore --from ID` accepts a selected marker or the first node in its omitted source. Use it to restore the specific range named in a notification. Argument-free restore selects the most recently created marker and may target a different range when several omissions exist.

Specify repeated source exclusions with `rag source add PATH --name NAME --exclude '*.db' --exclude build`. Reregistering without exclusions preserves them; supplied exclusions replace them; `--clear-excludes` clears them. Inspect `rag index --dry-run` `skipped` and per-source `selection`. `rag status` reports source scan/content-change times, current-profile `semantic_missing`, and bounded failures. Positively identified semantic-not-ready hybrid results return `ok:true`, `degraded:true`, and `scope_status`/`warnings`; actual errors and explicit semantic mode retain nonzero exit. See [RAG guide](rag.md) for recovery and background-index result retrieval.

### Thread list activity (Issue #44)

`thread list` preserves `state` (latest Turn/native fallback) and separately
returns snake_case `activity`, using the same saved-fact classifier as the
conversation footer. In particular, `state: "completed"` can coexist with
`activity: "background"` or `"continuing"` while the latest Run remains live.
`background` requires an active shell owned by that Run; `continuing` does
not assert such work. Exit markers and Revisit are independent of activity.

### Observing long-running shells (Issue #45)

In the CLI JSON (also returned by IPC), `result.execution_id` from `shell get`
or `shell read` identifies the target selected by `--execution`. In `wait`,
`result.snapshot.conditions[].execution_id` on a shell entry, and
`result.matched[].execution_id` on a matched shell condition, identify the
target named in that condition. None of these results reports the execution ID
of the shell running the CLI. If you call the CLI through the shell tool, that
ID belongs to the enclosing tool result, outside the CLI JSON.

`shell background --execution ID` releases the current foreground tool wait without stopping the process or closing stdin. It acknowledges the release request, not completion. The saved tool reason is `shell_backgrounded`, without attribution; later cancelled calls may have `previous_wait_released_by_shell_background`. Inspect the execution with `shell get` and the Turn tool result with `history read`.

Use `shellboy shell read --execution ID --tail [--limit-bytes N]` for a bounded initial suffix (128 chunks, at most 16 KiB of raw bytes). It uses the saved encoding, cannot be combined with `--cursor`, and returns the ordinary cursor. Use `shell read --execution ID --cursor CURSOR` for continuation. `tail_skipped` and `decode_uncertain` are true-only signals, not `decode_errors` or `output_expired`. See the [build-log example](agent-guide.md#start-at-the-end-of-a-long-shell-log).

`shell get --execution ID` and shell entries in `status` expose saved
`started_at`, nullable `last_output_at` (latest retained output sequence),
and `elapsed_ms`. While starting/running/stopping, elapsed_ms is calculated
at read time from the saved start and wall clock, not a process-liveness
check or monotonic measurement. For terminal shells it is the saved completion
duration, if known. No output or reclaimed output gives last_output_at: null.
While a shell is running `shellboy wait`, `shell get` and `shell list` add
`wait` with its operation ID, `accepted_at`, `timeout_ms`, `condition_count`
and `first_condition`; it disappears when the wait ends.

Status timing does not affect activity_at, sorting, cursor or fingerprint.

When the owner is not reachable, `shellboy status` still exits unsuccessfully. If startup recorded a stage, the JSON error includes `error.details.last_startup_stage` (for example, `database_migration`). This is the last observed stage, not a liveness check or a time estimate. An owner that exits without a clean close can leave the stage behind even if it had reached readiness. A successful owner response takes precedence.

#### Startup progress record

Before readiness, local observers can read `startup-progress.json` in the
owner data directory without connecting or opening SQLite. This version-1 JSON
record is limited to 1,024 bytes. Match its `instance_id` to the
[`serve` Starting event](#terminal-free-owner-startup-5) to identify the
attempt. Its optional `plan` describes
scheduled work if startup reaches it: whether a quick check is required, the
validated count of pending numbered migrations, the decided FK check scope, and
the scheduled recovery phase. Missing facts are unknown. Zero numbered
migrations can still mean a fresh schema will be initialized; the recovery
phase does not imply there is anything to settle. See the [runtime design](../design/runtime.md)
for the record fields. The plan is not a liveness check or a time estimate.

### Instruction reference selection

`thread create`, `thread set` and `thread fork` accept `--agents PATH`. The
relative base is the creation/change target effective cwd after any `--cwd`.
Explicit selection validates a nonempty readable regular UTF-8 file <=8 MiB.
Missing is invalid_argument; access/UTF-8 errors are io_failed; oversize is
input_limit. No reference clearing is provided. Default/inherited missing files
remain allowed. `thread get` returns the absolute `agents_path`. Changes are
atomic with other settings, auditable, and apply to the next new Turn, not a
same-Turn retry. Other-Thread changes retain existing thread.set authority.

### Failure-driven context editing (#50)

`compact --maximal` selects ContextEdit action maximal with no from/to nodes;
`/compact-max` is its TUI counterpart. It calls no summary API and does not
resume a Run. Edit results replace token estimates with before_characters,
after_characters and changed_suffix_characters (replay JSON Unicode scalars).
No target_tokens field remains. thread get context_usage reports only the last
successful measured usage, start/end time and next_request_pending after an edit.

## Reply-expected delegation

Send with `shellboy message ask --thread THREAD --text 'Task'`;
the receipt's `message_id` identifies the duty, independently of assignment or
`--deliver complete`. After application, the recipient checks `message get --message MESSAGE_ID`. Use
`message reply --message MESSAGE_ID --text 'Result'` only for an untyped request. If `answer_schema` is present, use `--json`, `--json-stdin`, or `--decline` instead. A model cannot
ask its own Thread. To ask a person, omit `--thread`. Ordinary progress messages
create no reply duty.

```sh
shellboy wait --conditions-json '[{"type":"reply_received","message_id":"MESSAGE_ID"}]' --timeout-ms 30000
shellboy message get --message MESSAGE_ID
shellboy history read --node REPLY_NODE_ID --limit-bytes 65536
```

The reply arrives in a model sender's conversation: finish the sending Turn
when only the reply remains. External callers can use the bounded wait shown
here; read `reply.node_id` for the reply body. `satisfied` includes `replied`,
`ignored`, `cancelled`, and `recipient_deleted`; inspect the snapshot. Timeouts
do not cancel the request.
An unanswered applied request gets one reminder. If it is still unanswered
when its owner Run ends, it becomes `ignored`. Stopping or failing the owner
Run settles its unanswered applied requests and notifies the senders. `recovery_wait` and
owner shutdown leave it pending. Combine a reply wait with `thread_settled`
to detect stalls. See [Delegation](delegation.md).

## Interactive chat client (#242)

`shellboy chat [--thread THREAD] [--until turn-end|run-end|reply] [--timeout-ms N] [--json]` is a thin
line client over the owner RPCs a script could call itself: `thread create`,
`message send`, `turn get` / `run get`, `events wait`, `shell list` and `history read`. It adds no table,
event, worker or queue and keeps no state beyond its own loop. An owner must already be
running (`shellboy serve --data-dir DIR` or the TUI); otherwise chat exits 6 with a message
that suggests `shellboy serve`. Without `--thread` it creates a Thread on the first input
with the same options as `thread create` (`--cwd/--agents/--connection/--model/--effort/--parent-thread`,
caller cwd by default); these conflict with `--thread`.

Input: one line is one message. A line ending in a backslash continues on the next line; the
backslash is dropped and the lines are joined with a newline (to end a message with a literal
backslash, add a trailing space). Blank messages are skipped. `/exit` as the first line of a
message leaves the client. On a terminal chat prints `> ` / `... ` prompts; with piped stdin it
prints none.

Each message is sent as `message send` does, then chat follows it, printing one line per event:

```text
[thread] THREAD_ID
[turn] running
[tool] echo hello            (description, else the redacted command excerpt, at most 120 characters)
[tool] exited, exit 0
[turn] completed

answer text
```

The end message is printed as plain text: Markdown is not rendered, terminal control characters are
removed, and chat never emits color escapes, so `NO_COLOR` is always honoured. `--until` selects
the end of the wait with the same vocabulary as `exec --result`: `turn-end` (default; the Turn's
end message), `run-end` (the Run's last end message; progress follows the Run's current Turn, so later Turns of the Run are shown) or `reply` (sends an expected-reply message
and prints the reply). `--timeout-ms` is a per-message deadline (default none); expiry prints one
notice and returns to the prompt without stopping the work. An abnormal end (Turn or Run stopped
or failed, `recovery_wait` including a wait reporting it, a wait target becoming unavailable, a message the finished Turn did not apply (held), a missing or deleted end message, a message with no assigned Turn) prints one notice line and returns to
the prompt; chat never retries.

Following uses change hints, not a timer (#243): before sending, chat takes an `events wait`
baseline cursor for its Thread, then reads the Turn (and Run), the Turn's `shell list` rows and,
at the end, the saved end message; between reads it holds one `events wait --thread THREAD`
(at most 30 s per call, shortened to the `--timeout-ms` deadline). Every result
(`changed`, `timeout`, `resync_required`) makes it read again, so a change whose hint was never
sent is still found within one 30 s window; `more` is drained at once. While nothing changes it
reads once per window and sends no other request. Hints are not data: every
printed line comes from saved facts read after the hint, so intermediate states can be skipped.
Chat needs an owner that has `events.wait` (the same release); there is no polling fallback.
If the owner stops while chat waits, the pending call fails and chat exits 6 like any other lost owner
call; it does not reconnect (start chat again; with `--thread` it continues the same conversation).

Interruption: the first Ctrl+C while a message is being followed requests `run stop` for that
message's Run, exactly like Ctrl+C in the TUI (Esc, the Turn-only interrupt, has no chat
equivalent), and keeps following until the Turn ends. A second Ctrl+C leaves the client and
touches nothing further. After a `--timeout-ms` expiry the Run can still be live: the first Ctrl+C at the
prompt then stops it (`[stop] stopping the Run that timed out`) and a second leaves; if no Run is live,
Ctrl+C at the prompt leaves. `/exit` and EOF (Ctrl+D) also leave the client.
Leaving never stops the owner or any work except the Run stopped by the first Ctrl+C. With piped
stdin, chat exits after EOF once the last message's wait has ended.

Exit codes (same numbers as `exec`): 0 every message ended normally, 4 at least one message ended
stopped/failed/recovery_wait/held, 5 at least one wait timed out (5 outranks 4), 6 owner, transport or
output failure (including no owner), 2 invalid arguments.

Sender: when stdin is a terminal, input is recorded as `sender.kind = human`, the same fact
the TUI records for composer submissions; with piped stdin it is `external_cli`, like
`message send`. Chat sets a wire field `human` on `message.send` for this; a model shell (which
carries Origin) is always recorded as `model`. The choice is the client's own claim from a
local terminal check. Neither value is proof of who typed: local IPC/OS access remains the
authority, as with `--sender-label`.

### `--json` line schema

`--json` prints one JSON object per line on stdout instead of text (no prompts); diagnostics for
failures also appear on stderr. Every line has exactly these keys; unavailable facts are `null`:
`type`, `thread_id`, `run_id`, `turn_id`, `message_id`, `execution_id`, `node_id`, `state`, `summary`,
`exit_code`, `at`, `text`. IDs are filled once known. `at` is the owner's saved shell
start/end time for tool events, `null` otherwise or when the start time is not known.

| `type` | when | notable fields |
| --- | --- | --- |
| `thread` | Thread created (`state: created`) or selected (`selected`) | `thread_id` |
| `message_accepted` | after `message send` | `message_id`, `run_id`, `turn_id` (null if unassigned), `state` = delivery status, `summary` = assignment |
| `turn_state` | Turn state changes | `state` = Turn state |
| `tool_started` / `tool_finished` | a shell execution of the followed Turn appears / ends | `execution_id`, `summary`, `state`, `exit_code`, `at` |
| `run_stopping` | first Ctrl+C requested `run stop` | `run_id` |
| `end_message` / `reply` | final text (`--until` turn-end,run-end / reply) | `node_id`, `text` (unmodified) |
| `notice` | abnormal end, timeout (`state: timeout`), detach | `state`, `summary` |
| `error` | the client failed (also exit code 6 etc.) | `summary` |

## Noninteractive work with a JSON result

An owner must already be running. `exec` saves ordinary conversation history and
allows normal model tool use; it is not a tool-free transform or a sandbox.

```sh
shellboy exec --schema result.schema.json "Inspect the repository and report its TODO items" 2>exec.metadata.json
shellboy exec --schema result.schema.json --thread THREAD --max-repairs 0 "Report the result"
cat request.txt | shellboy exec --schema result.schema.json --text-stdin
```

`--result reply|turn-end|run-end` selects a saved result; default `reply` sends
an expected-reply message, waits for the assigned Run to end and then, while the
reply duty is still open (`pending` or `awaiting_own_ask` after the recipient
asked back), for `reply_received` until `--timeout-ms`, and reads the reply node.
A terminal state without a reply exits 4 and the deadline exits 5, naming the
state. In every mode, each owner wait is one wait for the rest of `--timeout-ms`
(never sliced or re-armed), and a wait the owner reports `interrupted` (for
example input for the calling Thread when exec runs in a model shell, or owner
shutdown) ends exec's observation: it exits 5 `interrupted` with the owner's
reason, naming the Run, Turn or reply duty that was still open, and stops
nothing itself. Once the owner is available, inspect or resume on the reported
IDs (for example with `shellboy wait`). `turn-end` sends an ordinary message and waits
for the assigned Turn; `run-end` sends an ordinary message and waits for the
assigned Run, reading its last Turn's end message. An existing Turn can handle
other input; a Run can continue into later Turns and wait for owned work. Neither
end mode creates a reply duty. Repairs use the same mode.

An empty end message is a successful empty result (exit 0 and an empty stdout
line), even with a Schema; it is not validated and never triggers repair. An
Esc-ended Turn has no end message (`end_message_node_id: null`), not an empty
one: the end modes exit 4. In reply mode an Esc-ended Turn alone does not end
the wait; the Run-end reminder can lead to `ignored` and exit 4. A deleted node
is also unavailable, not an empty result.

Without --thread it creates a new saved conversation (caller cwd by default).
New conversations accept --cwd/--agents/--connection/--model/--effort/--parent-thread;
these conflict with --thread. Existing Thread settings/AGENTS are not changed.
--sender-label defaults to `shellboy exec`, a self-asserted name only. `--operation-id` is ignored; the stderr diagnostic reports known per-step IDs.

stdout is the validated raw JSON value (outer whitespace trimmed) plus newline, or an empty line for an empty end message; stderr is a JSON
metadata/error object with Thread, message, Run, Turn, result mode, reply or end-message node, `reply_state` (reply mode: the duty state last observed, from the owner's wait snapshot when exec waited), operation IDs and repair count. Turn-end reports Turn usage; reply and run-end report assigned Run usage (reply mode may be a live snapshot; unknown stays null). These are
owner facts, not a per-exec bill; an existing active Turn can include other input.
Exit codes are0 success,2 invalid input/unsupported Schema,
3 JSON/Schema mismatch after repairs,4 recovery/held/stopped/failed/unavailable
result,5 timeout or interrupted wait,6 owner/transport/protocol/output failure. Schema mismatch after the repair cap includes the raw result and bounded
validation errors. Output-size/page limits exit6 with result node IDs for inspection,
not a silently truncated successful result. Inspect saved targets before
resending an uncertain mutation. `--timeout-ms` defaults to 300000 (1..86400000),
starts after input reads and covers all RPCs/repairs; timeout never stops work.
Use existing run stop explicitly if needed. The command does not start an owner.
The default `--max-repairs 2` (range 0–5) sends corrections in the same saved conversation;
ordinary model/tool/index costs and Core retry policy still apply. Work can keep
running after the client times out. Prefer a dedicated Thread for automation;
concurrent human stop/recovery/configuration edits are not an isolated job API.

This initial validator adds no crate and supports only boolean/object schemas
with `$schema` (2020-12 or draft-07 URI), title/description, single type
(object,array,string,integer,number,boolean,null), properties, required, boolean
additionalProperties, single-schema items and minItems/maxItems/minLength/maxLength.
Counts must be integer literals0..1000000; string length counts Unicode scalars.
Integer checks use exact decimal lexemes, not f64 rounding; exponent forms and
large integer literals keep their spelling.
All unlisted keywords/shapes reject before owner contact, including $ref/$defs,
oneOf/anyOf/allOf, enum/const, pattern/format, numeric bounds, union types, tuple
items and schema-valued additionalProperties. Do not assume full draft support.
Schema64KiB/depth32/nodes2048, composed request128KiB, result1MiB and100000
validation steps are bounded; excess is explicit failure, not accepted truncation.

To inspect exactly what was validated, use `history read --node END_MESSAGE_NODE_ID --limit-bytes 65536
--end-message-only`. Normal history reads still include the original natural
text/reasoning. End-message-only cursors cannot be reused for the ordinary projection.
Use an owner matching this CLI version for that additive read option.

PowerShell 7 example (stdout remains separate from diagnostic stderr):

```powershell
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)
[Console]::OutputEncoding = $OutputEncoding
$json = & shellboy exec --schema result.schema.json 'Inspect the repository and report its TODO items' 2>exec.metadata.json
if ($LASTEXITCODE -ne 0) { throw "shellboy exec failed: $LASTEXITCODE" }
$result = $json | ConvertFrom-Json
```


Do not synchronously exec against your own currently blocked foreground model
Turn: it cannot finish until the foreground shell returns. A direct self-resource wait can be refused after message acceptance; other dependency cycles can time out.
Inspect the reported message/operation IDs rather than resending. Prefer the new
saved Thread default or a separate conversation. A timeout is not cancellation.

In `turn-end` mode, a saved Turn end message does not prove that all
background shells owned by the assigned Run have drained. `run-end` waits for the assigned
Run; `reply` normally waits for both the reply and that Run, although a committed
reply remains the result if the Run stops later. Inspect run get/status for
continuing work. Schema validation guarantees supported shape only, not factual
correctness.


JSON instance indexing is limited to100000 nodes/depth128. Numeric parsing uses
the existing serde_json supported range; out-of-range numeric inputs fail explicitly.


### exec owner-version guard

Before Thread creation/message send, exec makes a read-only end_message_only
probe with a random missing node. A current owner decodes the argument and reports
target_unavailable; old-style argument rejection exits6 before work. A refusal
at end-message read also exits6 (owner_version_mismatch), retaining known node IDs
and recommending ordinary history read --node END_MESSAGE_NODE_ID --limit-bytes 65536 without the new flag.
Do not resend completed work as if this were an input/schema error. Closed-wire
support failures are owner/capability errors6, not input2. This is detection only,
not an old-Core format shim or automatic legacy-protocol downgrade.


`index status` and `config check` include `auto_kinds` (default `["user","summary","assistant_response"]`),
the kinds automatic indexing takes in. `index preview`, `backfill` and `rebuild` accept repeatable `--kind user|summary|assistant_response|tool_result|spill|event|all`
which adds kinds to `auto_kinds` for that command's `--thread` / `--scope all`
selection. `--kind` needs `--thread` or `--scope all` (it is rejected with only `--source`
or no selection); `--source` is never filtered, and `status` and `retry` take no `--kind`.
Preview and backfill results include `kinds` and `excluded_sources` (an approximate
count: sources of other kinds in the selection). A `--scope all` preview also reports
`indexed_outside_selection`, the active space's indexed sources per kind that a rebuild
with the same arguments would drop; such a rebuild is refused unless `--kind` is given. See
[History and search](history-and-search.md#choosing-which-kinds-are-indexed).

`index status` and `config check` include `auto_history` (default true). Setting
`indexing.auto_history=false` only disables automatic conversation embedding;
it does not remove existing vectors or disable standalone RAG. Semantic history
RAG reports disabled coverage in its existing degraded/scope_status/warnings.

### Bounded explicit summaries (#73)

`compact --summary --from FIRST --to LAST [--thread ID]` also accepts
`--max-chars N` (summary mode only), which overrides the configured output limit
(`summary_max_chars`, default 20,000) for that invocation. The whole selected range
is sent as one typed provider request. A summary above the limit is still adopted
when it is smaller than its source (the overrun is recorded, nothing is resent or
truncated); a summary that is not smaller, empty or refused is not adopted. After
such a deterministic failure the same range with the same settings is refused
("already failed deterministically"): change the range, `--max-chars` or the model.
`compact --dry-run` reports the selected source range and the output limit before
provider dispatch; it cannot predict the provider's answer.
The downstream `result.compact` adds `source_characters`, `summary_characters`,
`summary_limit` and `model_requests`; failure details expose the same facts. Read
[configuration](configuration.md#explicit-summary-size-limits) for the settings.


`index status` reports `held_auto_history` separately from `pending`: automatic
pending source authorizations/bootstrap/segment jobs held while auto_history is
false. Explicit pending work, running/failed/done and space selection retain
their existing meaning. Re-enable or explicitly reauthorize to release applicable
held entries. No saved job state is changed by this status projection.


`shell read --execution ID` accepts `--encoding NAME` and `--segments` (stream
ranges in the decoded text), and defaults to `--limit-bytes 65536`. `--tail`
and `--cursor` cannot be combined. `shell write --execution ID` accepts
`--text TEXT` or `--text-stdin`, with optional `--encoding NAME` (default UTF-8).
See [Shell output](shell.md) for stream boundaries and retained data.

## Saved compaction and shell observations

These commands do not start/stop work, read shell output, call a
provider or allocate operation receipts.

```sh
shellboy compact list --thread THREAD_ID --limit 20
shellboy compact list --thread THREAD_ID --since 2026-10-31T00:00:00Z --until 2026-11-01T00:00:00Z
shellboy usage get --thread THREAD_ID --since 2026-10-31T00:00:00Z --until 2026-11-01T00:00:00Z
shellboy shell list --command-contains "rag search" --state exited --exit-code 0 --limit 50
shellboy shell list --thread THREAD_ID --cursor CURSOR
```

Replace example IDs/times. Times are RFC3339 with an explicit offset and four-digit
year. Intervals include since and exclude until; either bound may be omitted.
Usage selects model requests and shells by saved start, Runs by saved creation,
and a Turn's own lifetime by its creation. Requests and Runs crossing a boundary
belong wholly to their start side, without splitting. Selected durations are whole, not
prorated overlap. Unknown start times are excluded only when time filtering; saved
usage states/unknowns/overflow still apply. Totals are not invoices or prices.

Compaction observations merge known operation results, automatic records
and retained replacements, newest first. Automatic records carry `reason`:
`failure` (failure-driven reduction) or `proactive_threshold` (#125, with
`trigger.auto_at_tokens` and the reported `trigger.input_tokens`). Replacement creation is the timestamp
when available; otherwise operation completion or attempt end/start is identified
by `timestamp_basis`. The observation time `at` is what `--since` and `--until` compare. Each adopted summary event (manual or automatic) also has
`post_compaction_input_tokens` and `post_compaction_attempt_id` (#230): the
provider-reported input tokens of the first model request of the Thread that
started after the adoption, and that request's ID. Both are read from saved
attempts, not stored; the tokens are `null` while that request has no reported
input (not yet finished, failed, or not reported by the provider) and both are
`null` before any later request exists. Never estimated. Only adopted summary
events carry the two keys; spill, range-omission and summary-less attempts omit
them (not applicable), while `null` on a summary means no later request yet or no
reported input (including a request that has not yet finished). Several
adoptions before one request share the same attempt ID, and that input reflects
all of them, so do not sum effects. A summary a fork inherited from its parent omits
both keys (not applicable): the fork's first request was not caused by it. Compare it with
`trigger.input_tokens` and `trigger.auto_at_tokens` (automatic events) to see
the effect of a compaction setting. Each summarizing event has `metrics.summary_usage`:
`requests` and `input_tokens`,
`cached_tokens`, `cache_creation_tokens`, `output_tokens` as
`{known_sum, unknown_count, overflow}` (provider-reported only; `requests: 0`
when every part came from the cache; null for older events). Restore is a distinct operation, not its old omission. A
coalesced shared replacement has one representative operation ID and the saved
operation count. Missing legacy counts/sizes remain null; after receipts expire,
restores and operation associations may be unavailable. Coverage indicates the
bounded source-candidate limit; narrow the time range if it was reached. thread get
includes its latest retained observation, including failed/no-target observations
with their state, rather than claiming every observation changed input.

CLI `shell list` discovers executions, owner-wide unless narrowed by `--thread`.
Its inclusive `--since` and exclusive `--until` compare saved execution start
(`started_at`), not the end time or the time of the latest output. Native
`shell.list` also accepts an exact `execution_ids` batch (request order, no
continuation); the CLI does not expose that selector. Use `shell get --execution
ID` for one known execution.
Filters are literal/case-sensitive command substring, native state and signed
exit code. Pages return at most 200 rows and inspect at most 2,000 candidates;
filtered pages can be empty with next_cursor. Follow that cursor until absent,
keeping filters unchanged (page size may change). Cursors bind the owner instance,
normalized filters and insertion watermark. Each page sees current metadata;
restart after owner/database replacement or to see new work. This is not a frozen
audit snapshot under concurrent state changes, deletions or SQLite rowid reuse.

Only IDs, times, state, exit code and a 512-character command excerpt are returned.
Controls/bidi formatting are removed; obvious credential shapes suppress the
whole snippet, with a redaction flag. This conservative convenience cannot detect
arbitrary obfuscated secrets: keep results private. No stdout/stderr/body is
returned; explicitly use shell get/read for the chosen execution ID and raw output.
All IDs/metrics describe retained facts; collected history cannot be reconstructed.

## Owner memory

`status --memory` asks the running owner for JSON cache accounting and native
process memory. It is owner-wide and cannot be combined with activity filters.
`caches` contains body, layout, attachment and replay retained bytes, limit bytes
and entry counts/units. These reuse existing budget accounting, not a new heap
measurement. Body working-set exclusions and pinned/live shared allocations mean
cache bytes are not a complete partition of process memory. Counts are views for
body, layout-or-unit entries for layout, paths for attachments and Threads for
replay. The existing cache limits do not change.

`process.metrics` reports byte values with an unavailable_reason when unknown:
macOS footprint/RSS, Linux RSS/PSS and Windows working set/private bytes. Missing
UI owners yield null body/layout values, not invented zeros. Snapshots are taken
on request, are not atomic across owners, and must not be added to estimate total
heap. SQLite/allocator/other untracked allocations are not estimated. No periodic
sampling/logging, cache purge or provider request is performed. F8 display remains
separate #41 work.

### Wait conditions from stdin

Use `shellboy wait --conditions-stdin --timeout-ms N < conditions.json` to
avoid command-line length limits. Supply one UTF-8 JSON array (up to 4,096
conditions and 1 MiB, including whitespace), then close stdin. Do not combine
`--conditions-stdin` with `--conditions-json`. The inline form is unchanged.

Wait uses any-of semantics. On satisfaction, `result.matched` lists the
conditions met in the returning snapshot. For `reply_received`, look up each
matched `message_id` in `result.snapshot.conditions` for its saved `state`:
`replied`, `ignored`, `cancelled`, or `recipient_deleted`. To keep waiting,
submit only the remaining IDs. A timeout does not settle an Ask.

### Thread wait continuation and latest messages (#74)

`wait --conditions-json JSON [--settlement-cursor CURSOR] [--timeout-ms N]` accepts
`{"type":"thread_settled","thread_ids":["A","B"],"states":["completed","recovery_wait","failed","stopped"]}`.
The nonempty states filter is explicit; omit unwanted states. At most64 Thread
IDs total (each at most128 bytes) and four distinct states are accepted; repeated
IDs within a condition are errors. Other existing wait conditions can coexist.
The result's `snapshot.changes` contains bounded Thread/Run/state/at and optional
Turn identities; `at=null` means not recorded, never a guessed observation time.
`snapshot.conditions[].owned_shells` (present only when nonempty, at most 16) lists the
live shells (`starting`/`running`/`stopping`) of the watched Threads' live Runs with
`thread_id`, `run_id`, `execution_id` and `elapsed_ms`: a finished Turn does not settle
a Thread whose Run still owns one. It is saved-state information, not a stop or a timeout.
`settlement_cursor` is issued only by the Thread settlement observer. A shell-only wait has no top-level cursor; use the byte cursor from `shell read` in `conditions[].cursor`. `snapshot.more` announces another
saved matching change. For `thread_settled`, keep the cursor on timeout too and pass it as `--settlement-cursor` with unchanged conditions. It is independent of owner instance. Cursor anchors invalidated by data removal require a fresh observation; external SQL editing/VACUUM is not a supported continuation path. Without `--settlement-cursor`, the Thread wait reports current settled states, not arbitrary history. To start at recent saved output, use `shell read --tail` without a cursor. For `shell_output`, use `shell read` at the saved read cursor and put the resulting cursor in the next condition, not `--settlement-cursor`. A model wait returns `self_wait` if a `thread_settled` condition includes its invoking Thread, or if a condition targets its invoking Run, Turn or shell; dependency cycles are not detected and can time out.

| Position | Issuer and next consumer | When it cannot be used |
| --- | --- | --- |
| `change_cursor` | `events wait` → `events wait --change-cursor` | On `resync_required`, reread displayed facts and continue from the returned cursor. |
| `settlement_cursor` | `wait` with `thread_settled` → `wait --settlement-cursor` with unchanged conditions | On `cursor_expired`, start a fresh settlement observation. |
| Shell byte `cursor` | `shell read` → `shell read --cursor` or `shell_output` condition for the same execution | Reread the retained range only when recoverable; otherwise report raw output unavailable. |

For `shell_ended`, find the target by `execution_id` in
`result.snapshot.conditions`. A matched entry has `state`, `exit_code` (null
when unavailable), `output_complete`, and `output_tail` (a bounded `shell read
--tail` result). The 16 KiB raw-byte budget is shared in request order;
`output_tail_unavailable` replaces the tail with `output_expired` or
`wait_budget_exhausted`. An observed still-live target (`starting`, `running`,
or `stopping`) has `notice: "wait ended, target still running"`. The CLI exit
code is not the target's exit code, and ending the wait does not stop the target.

Cursor families are not interchangeable. If CLI admission exhausts the budget, the timeout has no owner observation (`matched` and `snapshot.conditions` are empty) and only echoes the unchanged input `settlement_cursor`, if supplied. A later admitted wait can also show nonzero refusal counters, so use the observation evidence, not the counters alone.

`thread list/get` keep `excerpt` and add `last_end_message` and `last_input` objects
(or null when absent). The end message includes `node_id`, `turn_id`, `at`, `excerpt`
and `body_available`; the input includes `message_id`, `node_id`, `at`, `state`,
`sender`, `excerpt`, `body_available`. Excerpts include at most512 characters
from at most64 natural-text fragments, excluding tools/reasoning/opaque bodies.
These are the Thread's own saved facts, not expansion of fork-only ancestors.
Existing list paging/limits remain unchanged. Held/cancelled input is still a
received fact, not proof that the model consumed it; sender labels do not grant
permissions. Reclaimed bodies retain identity/time with an empty excerpt.

### Known usage-limit resets (#76)

When a response explicitly reports `usage_limit_reached` with a valid future
`resets_at` (Unix seconds) or `resets_in_seconds`, the Turn enters recovery wait
without automatic resend. The same applies to HTTP 429 with a valid Retry-After
above 600 seconds. Generic 429 without these facts retains ordinary retry rules.
OpenAI-shaped error.type/code, one JSON error.message wrapper and LiteLLM's
`litellm.RateLimitError` plus complete JSON suffix are supported; arbitrary prose
is not interpreted as quota evidence.

`run get --run ID` exposes `context.recovery_reason.details.usage_limit`: kind,
`resets_at` epoch seconds, `resets_at_utc`, optional `limit_window_minutes`, and
`locally_blocked`. The existing reason string also shows the UTC reset. Wait
until that time, or use `/model` to choose another connection/model. There is
no automatic switch or restart at reset. Changing only the model on the same
connection does not bypass the connection-wide cooldown.

The owner remembers at most one fixed-size reset fact per configured connection
in memory. Other conversations on that connection fail locally without POST
until expiry; their saved failed attempt is marked locally_blocked and has no
HTTP observation. Owner restart forgets the memory; already-in-flight requests
are not cancelled. Input preparation is not skipped. Embeddings and model-list
requests are outside this first version. Short bottom-line TUI rendering is
tracked separately in #85; use run get/the existing recovery reason for now.

## Schedules and services

`schedule add` and `service add` take `--command STRING`. Pass one quoted
shell program; it is stored as written and run by the owner's configured shell.
Positional command arguments are not supported. `schedule_id` identifies a
schedule; its description is editable text, not a name or selector. Inspect
schedule definitions through `schedule list`. `service_id` identifies a service
independently of its optional mutable name. Only `service endpoint` supports
Thread/name lookup instead of an ID.

`schedule add` requires exactly one of `--cron EXPR`, `--at TIME`, or `--in DELAY`.
Use `schedule disable --schedule ID` to pause future occurrences or
`schedule remove --schedule ID` to remove the definition.

For command examples and execution IDs, see the Agent Guide's
[scheduled checks](agent-guide.md#scheduled-checks) and
[services](agent-guide.md#services-for-long-running-commands).

`service add --name NAME` optionally names a service within its Thread; use
`service set --service ID --name NAME` to rename it, or `--name ''` to clear it.
Names use 1–64 lowercase ASCII letters, digits or hyphens, and duplicates in
one Thread return `operation_conflict` with `details.reason: service_name_conflict`; invalid name syntax returns `invalid_argument`. `service get --service ID` and
`service list --thread THREAD` show the name but not credentials.
`service endpoint --service ID` or `service endpoint --thread THREAD --name NAME`
reads the live port and secret token for one service. An authenticated local
caller can explicitly address another Thread in the same owner. Its JSON
output is sensitive; do not log or save it.

`schedule add` and `schedule set` take `--notify VALUE`, repeatable. `skipped`
sends one ordinary message from `schedule:<id>` to the owning Thread for every
occurrence skipped because the previous execution is still active; `none`
stands alone and clears the notices. Without `--notify` a skip only updates
`last_skipped_at`. `schedule set --schedule ID` needs `--description`,
`--notify`, or both. `schedule list` shows each schedule's `notify` list.

`shellboy schedule enable --schedule ID` resumes future occurrences. For a
disabled one-shot whose scheduled time has passed, it returns `invalid_state`
and leaves the schedule disabled. Use `schedule add` to set a new time.

Once the owner accepts shutdown, scheduled commands and services that have not
passed the start gate cannot launch, even if their execution is already
reserved. Cancellation before launch does not disable a service or send a
service failure notice. A shutdown acknowledgment is not proof that previously
started processes have exited.

## Terminal-free owner startup (#5)

`shellboy serve --data-dir DIR [--config FILE]` starts an owner without a terminal.
The data directory must be explicit and is protected by the normal owner lock;
an already-owned directory is an error, not an attach request. Configuration
lookup is the same as TUI startup. The process stays part of its caller's shell;
it does not daemonize and stdin EOF does not stop it.

- Repeat `--instructions FILE` with absolute UTF-8 paths of at most 4,096
  bytes each. Fresh Turns read these files in flag order, after the moved legacy
  prefix and before ordinary global layers. The File layer reader is bounded
  at 8,192 bytes per file; failures use the same warnings as global File layers.
- Repeat `--docs-source NAME=PATH` for named folders. Relative folder paths
  resolve from the startup working directory; the canonical folder path must
  be UTF-8 and at most 4,096 bytes. Names must be distinct from bundled and persisted names
  and other launch names. Conflicts refuse startup; `docs source add`, `update`,
  and `remove` cannot change an active launch entry. Launch registrations have
  a separate 1 MiB budget for the encoded JSON array, including brackets. This
  does not consume the 1 MiB saved registry budget. The full IPC frame is still
  limited to 8 MiB.
- Both sets of declarations are read-only and last only for this owner run.
  Use `layer list` for instruction declarations and `docs source list` for
  Docs registrations. When launch inputs exist, owner-wide `status` exposes
  `launch_inputs.instruction_count` and `launch_inputs.docs_sources`, not the
  instruction declarations. Each Run row in Status reports only the
  `instruction_warning_count` for that Run's instruction warnings, including
  zero. Launch flags do not register entries in the database or write `config.toml`.

After acquiring the lock and allocating its ID, `serve` flushes one stdout JSON
row with `event: "starting"`, `protocol_version`, `instance_id`, and absolute
`data_dir`, before writing startup progress. An already-held lock produces no
starting row. Use the matching `instance_id` to identify this attempt's
[startup-progress record](#startup-progress-record). Starting does not mean ready.

Wait for the separate flushed `event: "ready"` row before sending CLI requests.
It reports the same directory, instance ID and protocol version, not a model
connection check. Startup failures remain JSON on stderr, without a ready row. A data directory
that cannot be represented in UTF-8 is rejected before the session starts.

Inherited owner socket/origin/data variables do not select this owner. Shells
started by it receive its own identity; an inapplicable inherited Unix socket
is cleared on Windows. API-key and normal proxy variables are not cleared.

Contention fails with `invalid_state` and `details.reason: "owner_lock_held"`.
When a valid startup record can be read, `details.last_recorded_owner` contains
`pid`, `command`, `core_version`, and `started_at` (UTC). It is the last record,
not proof of a current lock holder or of process liveness. To start a separate
owner, specify a different `--data-dir`. A newly opened TUI can attach to an
already-ready owner on the same directory with a matching protocol; this is
not reconnecting after owner loss. If no owner answers and the lock was seen
held, the TUI reports that refusal at its existing startup deadline, with the
record only if it was already available; the next step addresses nonresponse,
not starting a separate owner.

Use `shellboy shutdown --data-dir DIR` to request cleanup of that serve owner.
The reply acknowledges saved acceptance, not successful termination. Observe the
owner process and its final stdout JSON (`event: "stopped"`, `ok` and `state`).
A normal lifecycle emits starting, ready, then stopped, each flushed. Failures
after ready normally use the final JSON and exit 1, not startup stderr. On
Unix, SIGTERM, SIGINT (Ctrl+C), and SIGHUP request cleanup. If Core observes two
explicit stops before cleanup completes, it forces exit 1 without a `stopped`
line. Two SIGTERM signals, two SIGINT signals, or a mixed pair count; SIGHUP
does not count. Expiry of the cleanup budget can also force that exit. On
Windows, Ctrl+C and Ctrl+Break request cleanup when the OS delivers them,
without a Core force deadline. Missing final output is not success.

The directory is required for shutdown too; inherited endpoint variables cannot
select another owner. Requests are pinned to the observed instance, and a stale
instance cannot stop a restarted owner. Existing
local IPC/OS access is the authority, not sender-label or a human approval claim.
Owner replacement does not transfer work or reconnect a UI. Native ownership and
failure-boundary qualification is tracked in issue #5; use disposable directories
for experiments.

### Terminal-free ownership and interruption

For shutdown commands, platform signals, and final output, see the
[owner lifecycle](#terminal-free-owner-startup-5). Cleanup is not guaranteed to
finish within the parent's termination grace. A missing final row can mean
forced termination; reopen the data and inspect saved state.
Never assume a shell whose effect may have happened is safe to execute again.

A serve owner started by a model's background shell stays owned by that shell
and Run. Stop the child explicitly when finished; otherwise its parent remains
live. Parent shell/Run/owner termination also ends the nested owner and its tools
through the existing Unix lifeline / Windows Job chain. No daemonization or
breakaway is added. Restart does not automatically resume interrupted work.

Use `status --thread THREAD_ID` and `run get --run RUN_ID` to inspect recovery,
then explicitly choose `run retry --run RUN_ID`, new input, or `run stop --run RUN_ID`.
Read the saved error before retrying; generation/embedding requests have normal
costs. TUI drafts, submitted-draft restore, Turn interruption and TUI slash-only
operations have no headless UI. Existing CLI compact operations remain available.

### Bounded usage breakdowns (#101, #272)

```sh
shellboy usage get --group-by thread --since 2026-10-31T06:00:00Z --until 2026-10-31T12:00:00Z
shellboy usage get --group-by model --since 2026-10-31T00:00:00Z --until 2026-11-01T00:00:00Z
shellboy usage get --group-by hour --timezone +09:00 --since 2026-10-31T00:00:00Z --until 2026-11-01T00:00:00Z
shellboy usage get --group-by day --timezone UTC --limit 24
```

`--group-by shell-exit` returns terminal saved shell executions by Thread and exit code; null exit codes remain unknown.

Grouped reads without an explicit scope cover non-deleted conversations, so the
first example can identify conversations with mean input above 300,000 tokens. The
model-group example attributes attempt usage/cache ratio by saved model ID;
summary usage is not attributable to a model and is explicitly reported unknown.
An explicit `--thread`, `--run`, or `--turn` narrows that selection; children
require an explicit Thread. Ungrouped `usage get` keeps its existing behavior.

Each item has a group `key`, saved per-state `model_attempts` sums with known/
unknown/overflow fields, a separate `compaction` summary usage section, a `total`
section (with `model_attempt_records` and `summary_requests` counts plus combined
token counters), `input_per_request` (mean/max/nearest-rank p50/p95,
known/unknown counts, `max_attempt` with attempt/Turn/Run/Thread references), and
`cache` (paired cached/input ratio and coverage counts). Inspect a max request
with `turn get --turn TURN_ID`, then use history list/read for that Turn's saved
nodes; an attempt ID is not a history node ID. Input statistics use terminal
completed/failed/incomplete attempts. Missing usage is not zero; a zero cache
ratio denominator is null. Provider inconsistencies are not clamped or repaired.

The default period is the last 24 hours; the maximum is 31 days. Time buckets use
owner `local` time by default, or `UTC`/an explicit fixed offset (`+HH:MM` or
`-HH:MM`; use `--timezone=-05:00` for a leading minus). IANA zone names are not
accepted. Repeated local DST hours have distinct offset-bearing keys.

Attempt and summary reads seek the selected period before opening bounded
windows of up to 10,000 candidates plus one lookahead per stream. Without `--limit`, the reply includes all
current-window groups that fit in the frame (`shell-exit` keeps its 168-group
default). An explicit `--limit` of 1..168 caps groups per reply. Repeat the same
command with `--cursor NEXT_CURSOR` while `more` is true, even if a filtered page
is empty. The cursor advances to the next candidate window once all current
window groups are returned; a limit or frame overflow can split that window.
`scan_truncated` means statistics cover only the current candidate window. A
group key can recur in later windows: sum additive facts by key, but do not
average page percentiles or cache ratios into whole-period estimates. Cursors
bind filters/limit/owner instance and exclude later inserts, but separate calls
are not one persistent snapshot. If a cursor expires (including after the
period-seek upgrade), restart without it. Attempt reads do not count unrelated
history; only `shell-exit` reports `excluded_time_count` and
`outside_period_count`. `elapsed_ms` is an observation, not a pass/fail threshold.
Summary records use first-request time, not completion time. Missing or invalid
starts are not assigned to any period. Malformed metadata encountered in the
selected summary window is excluded, not counted as zero usage.
To combine cache usage, sum `cache.paired_input_tokens` and
`cache.paired_cached_tokens` separately as exact unsigned decimal integers, then
divide cached by input only when the input sum is nonzero. These sums include
only terminal attempts with both counts known; the per-group ratio is unchanged.
Monetary cost is not inferred.

## Compaction forecast (`compact --dry-run`)

Preview before changing a valuable conversation:

```sh
shellboy compact --dry-run --thread THREAD
shellboy compact --summary --from FIRST --to LAST --dry-run --thread THREAD
shellboy compact --maximal --dry-run --thread THREAD
```

`--dry-run` also supports `--spill`, `--trim` and `--omit` with their ordinary
whole-group endpoints and summary size overrides. It cannot be mixed with list
or restore. It reads one query-only snapshot on the existing presentation pool:
no model/embedding requests, mutation receipts, queue admission, saved markers,
spills, summary parts or path changes. Actual compact remains a separate request.

Inspect `predicted_failure` even when the CLI returns `ok:true`. It contains a
canonical code/message/hint for an anticipated boundary, protection, stopping,
single-request output-limit refusal. A coverage limit instead returns
`input_limit` with `coverage_complete:false`; it is not evidence that compaction
would fail. A preview never reserves selection or permits adopting stale results.

`target_nodes` reports distinct affected original IDs by saved node kind (a bounded
sample, not a body dump). `source_nodes` counts stage inputs, including virtual
spill replacements consumed by default summary, matching compact's combined
accounting. Character counts are replay JSON Unicode characters, not tokenizer,
SQLite-byte, full fixed-prompt or wrapped-terminal-line counts.
`removed_original_messages` counts replay user/assistant message records.
Deterministic after-size is exact within coverage; summary `after_characters`
is null because no text is generated. `summary` reports source characters,
configured output limit and source coverage, not factual
quality, final text length or provider acceptance. Default mode plans virtual
spill then summary; real execution can save spill before a later summary fails.

Collection is limited to 4096 combined selected/hidden nodes, 512 Turns, 4096
receipt/tool/attachment/ancestry rows per family, 16 ancestry layers, 1MiB per
payload/cache entry and 8MiB copied input text. At most 28 indexed/batched SQL
statements are used. An oversized scope stays unknown rather than becoming an
empty successful forecast. Large context-marker provenance uses the canonical
short outbound notice; genuinely oversized visible groups remain refusals.

### Inspect a saved attempt without sending it

Use `shellboy thread request --thread THREAD_ID --attempt ATTEMPT_ID` with full
IDs. Add `--compare-attempt OTHER_ATTEMPT_ID` to find the first differing item,
or `--body` when you need the reconstructed body. This reads the saved database
without starting an owner or calling a model. It reconstructs what retained facts
and current replay rules allow; an exact replay match is not a capture of the
original provider request bytes. Unavailable inputs remain unknown. An
`extra_body_env` field selected for the request makes the offline wire body
and its totals unknown; inspection never resolves the environment.

For a Turn run by an external agent, `--attempt` shows the input that Turn gave
to the agent, not the Thread's history: `form` is `agent_input`, and `--body`
prints it as `body.input`. Messages that joined the Turn later are not included.
When the Turn had attachments, their content and status were read at send time
and are not saved: `items` shows the saved input, `unknown` names the missing
parts, `form` is `canonical`, and `--body` prints no body.
Agent attempts saved before v0.34.0 return `cannot_reconstruct_exactly`.

### Inspect One Attempt's Usage And Cache Diagnostics

```bash
shellboy usage get --attempt ATTEMPT_ID
shellboy thread request --thread THREAD_ID --attempt ATTEMPT_ID --body
```

The first command selects one saved model attempt instead of an aggregate
scope. Do not combine `--attempt` with Thread/Run/Turn, children, time-window,
grouping or pagination options. It returns IDs/state, standard usage scalars and
`prompt_cache_diagnostics` (bounded reported object, or JSON null). Aggregate
usage queries do not add a growing list of diagnostic bodies.

Cache diagnosis is opt-in in the Responses connection; see
[configuration](configuration.md#optional-responses-cache-diagnostics). The
second command is read-only/offline, shows the saved diagnostic observation and
reconstructs the admitted comparison identity, not a newer response's ID. For
`--attempt` and `--compare-attempt`, a missing or mismatching saved replay path
or history character count returns `cannot_reconstruct_exactly`, not a partial
history fragment. Busy or invalid tool history still returns `invalid_state`.
A matching path and count check replay consistency, not provider-body byte
identity. Other unknowns, such as historical attachment bytes or unavailable
cache comparison evidence, are not guessed. Neither command verifies provider
cache effectiveness.

## Explicit Reply Core (#194)

`message ask --thread` records a reply duty on the accepted message;
there can be at most 16 pending duties per recipient Thread. The 17th ask is rejected as `reply_limit`; details include the limit and current count. Your unanswered human questions count toward your Thread's limit. Withdraw requests you sent with `message cancel` or wait for a reply; never reply to your own requests. A recipient model
(or human) first checks `message get --message MESSAGE_ID` for `answer_schema`. If absent, reply with `message reply --message MESSAGE_ID --text TEXT` or
`--text-stdin`; if present, use one of the typed reply forms below. The Ask must be applied and still pending. `message get` exposes
`expect_reply`, `reply` (state and optional timestamp, node, sender), or
`reply_to` for a delivered reply; it no longer borrows a Turn's end message.
Use `history read --node REPLY_NODE_ID --limit-bytes 65536` for the body. If `message reply` gets
`target_unavailable` for an unknown or unavailable ID, `error.details.pending_duty_ids` lists
up to 16 duties the caller Thread owes, excluding questions it sent.

A typed Ask uses `message ask --schema FILE` (or `--schema -` for stdin;
stdin cannot also supply `--text-stdin`). Read the form with `message get
--message MESSAGE_ID`, then answer with `--json '{"choice":"review"}'`,
`--json-stdin`, or `--decline`. The flags are mutually exclusive. Schema and
answer input must be JSON objects with unique keys; `null` is not an object.
A `date-time` answer requires an RFC 3339 timestamp with `Z` or an explicit
numeric UTC offset (for example, `+09:00`). Without an offset, Core refuses
the answer and the reply duty stays open.
`--sender-label` is optional on every reply form; at the protocol boundary,
`sender_label: null` means the same as omitting the label. Core checks
the saved schema; invalid values leave the duty open with `error.details.field`
(a JSON Pointer) and `keyword` for validation failures. `reply.state` is
`replied` for either completed response; `reply.action` distinguishes `accept`
from `decline`, and only `accept` supplies `reply.answer`. Sender withdrawal
still uses `message cancel`. There is no interactive CLI prompt mode.

For a model's untyped `message ask --to human`, ordinary input submitted by the person
in the asking Thread is admitted as the reply and closes the pending duty.
A subsequent external CLI `message reply` (no model Origin) returns `invalid_state`
with `reply is already terminal`. The asking model gets `invalid_argument`
with `cannot reply to a request you sent`, regardless of the duty state.

`message ignore --message MESSAGE_ID` records that no answer came for an open,
applied Ask to a named recipient. It releases exact reply waits and notifies a
model sender. It does not accept a reason or apply to Thread-recipient Asks;
Thread recipients keep their existing Run-end policy. A sender withdrawing its
own request uses `message cancel` instead. A refused cancellation of a settled
named Ask reports the saved `reply_state` on its result item.

For the external `reply_received` wait example and result meanings, see
[Reply-expected delegation](#reply-expected-delegation). `thread get` includes `pending_replies` `{owed_by, asked_by}` counts (`{count, exact}`, exact through 16); `message list --reply-state awaiting` pages the duties oldest first. Before handoff, cancellation withdraws the queued input and ends its duty. After history admission or committed mid-turn assignment, `reply_cancelled` ends only the duty. It does not withdraw or archive the input.

A successful `index remove` reports `removed: true` when the space is no longer
searchable and `reclaim_pending: true` while background reclamation remains.
Use `index status` to inspect discarded spaces and remaining segments, and
storage status for logical index bytes. Reclamation resumes after restart.

## Message Ask

Supply the body first in examples: `--text TEXT` or `--text-stdin`, not both.
Then name the destination (or the original request for Reply), choose delivery
timing where supported, and check who owes a reply:

| Example | Reply duty |
|---|---|
| `shellboy message send --text 'The report is ready' --thread THREAD_ID` | None |
| `shellboy message ask --text 'Report what you verified' --thread CHILD_THREAD_ID --deliver complete` | The child owes one reply |
| `shellboy message ask --text 'Choose A or B' --to human` | The person owes one reply |
| `shellboy message ask --text 'Review the proposed change' --to claude` | The named recipient owes one reply |
| `shellboy message reply --text 'I verified A' --message ASK_ID` | Answers that specific request; opens no new duty |

Send without `--thread` targets the authenticated caller's Thread; an external
caller without a Thread must specify one. Ask without `--thread` or `--to`
defaults to `human`, not the caller's Thread. Named Ask requires model origin;
its result `thread_id` identifies the asking Thread, not the recipient.

Only Send and Thread Ask take `--deliver`: `next` (default) applies at a safe
boundary, `now` can release foreground shell waiting but does not interrupt
response generation. `complete` holds delivery until the active Run would otherwise
finish normally; that same Run continues with the message in a new Turn. With no
live Run there is no Run-completion hold; in `recovery_wait`,
normal recovery admission rules apply instead. Named Ask and Reply take no
timing override; Reply routes through the original request.

`message ask` returns the same `MessageAccepted` shape as `message send`. Save its `message_id`. Acceptance opens the duty but does not prove delivery or execution. Inspect that message's `delivery_status` and follow its assigned `run_id` or `turn_id` when present. Inspect `reply.state` and `reply.node_id` for the answer; a closed duty without a reply is not an answer.

`message reply` returns `MessageReplied`: `message_id` is the saved answer node and `reply_to` is the original Ask message ID. When the owner routes the answer to a live asking Thread, `delivery` records acceptance for routing, not completed delivery. Check `delivery.delivery_status` for the initial status, which may be `held`. For current status, run `shellboy message get --message MESSAGE_ID` with the answer's `message_id`, not `reply_to`. A standalone answer omits `delivery`.

A person answers in the TUI or another client; the answer
arrives in this Thread with `reply_to` and starts a Run if needed. Your questions
are listed by `message list --reply-state awaiting --to human` and counted in
`thread get` under `pending_replies.asked_by`. `--deliver` is only for Thread
recipients. Never reply to your own question;
withdraw it with `message cancel`.

### Spill tool sources (#274)

`history list` / `history window` spill items include `spill_tools` with `status`, at most eight `items` and a
`truncated` flag. Items contain `call_id`, plus `execution_id`/`original_node_id` when captured. This lets clients put
a compressed result inside its original tool block without loading source bodies. These are saved IDs, not live
status. Existing `executions` fields retain their direct-node meaning. Non-spill items omit `spill_tools`.

Old spills without saved metadata report `status:"unknown"` and an empty list; do not label them as having zero
calls. For explicit investigation, read source relations and retrieve a source node; missing retained bodies may be
tombstoned. Metadata stays visible when `--excerpt-chars 0` is used. More than eight sources sets `truncated:true`;
there is no implicit expansion or global search for matching call IDs.

#274 metadata lookup uses a bounded separate column and covering index; it never parses the spill payload. Older
spills remain unknown after migration; no automatic payload backfill or source traversal occurs.

## Independent delegation (#276, after v0.11.0)

A Run owns shells only. For child work, create/select a Thread, `message ask --thread`, retain the request ID
and end your Turn when only its result remains. The explicit reply is delivered normally; no child lifecycle notice
or parent background Run is synthesized. Explicit Run/Turn/Thread/shell/reply waits remain observations with direct `self_wait` rejection, but without
ancestor/sibling cycle rejection. A cycle can time out; do not poll around the observation deadline.

### Saved Request History Diagnostics

`thread request` uses a single read snapshot and only the selected path (or each
saved attempt's selected prefix). It does not fetch missing tool results from
another branch, repair history, or synthesize a partial exact request.

When selected tool history cannot be assembled, the standalone JSON error keeps
`code: invalid_state`, a recovery `hint`, and `details.reason`:

- `request_history_busy`: only missing outputs, with the selected group and its
  matching attempt/Turn/Run generation recorded active. This is not proof that a
  driver is alive. Retry inspection after that group settles, not automatically.
- `request_history_incomplete`: missing outputs in a recorded stopped, failed, or
  recovery state. Do not assume retrying inspection will repair the saved state.
- `request_history_invalid`: structural contradictions, settled missing outputs,
  or unresolved associations. This can express uncertainty; it is not by itself
  a diagnosis of database corruption.

Structural faults take precedence over missing-only activity. Unrelated active
Runs do not make a complete selected request busy. `--attempt` and each side of
`--compare-attempt` keep their own selected-prefix scope. SQLite failures remain
`storage_failed`; these diagnostics do not relax normal model replay validation.

Shell detail/list and shell status records also expose nullable `stdin_open` and
`stdin_last_write_at`. These are saved owner pipe facts, not child-reading or
waiting-state detection. Missing historical live facts remain null. Terminal
executions report closed; EOF does not update the last successful write time.
Only a nonempty Complete write, including initial input, records its actual
completion time. Failed/partial/time-out and empty writes keep the previous time.


Recovery rewind is available as `shellboy thread rewind --thread THREAD_ID --node NODE_ID --run RUN_ID`. It atomically stops only that exact `recovery_wait` Run and rewinds the selected path. Refusal leaves the Run and path untouched; ordinary `thread rewind` and `run stop` remain unchanged.

`history read` and `history list` expose `provenance.output_limit` for an adopted
[output-limited answer](../design/events-and-external-protocol.md#output-limit-adoption).

### Export a Thread

`shellboy thread export --thread ID --out PATH` streams retained conversation history from a running owner to a JSONL file. Include the full ID or a unique Thread prefix. The file can contain private conversations and encrypted reasoning; share it only as intended. Export is live and does not recover data already removed. See [Thread export format](../design/thread-export.md).

The CLI uses the same [JSONL encoder](../design/thread-export.md#client-encoder)
as remote clients; the local output is published atomically.

`shellboy thread import --in PATH` validates the export and creates a new Thread on the running owner in one transaction. It rejects files beyond the request or graph limits and does not restore Runs, Turns, or attachments. Restore refuses imported trim or spill markers with source-local anchors. Compaction treats imported tool spans as complete as saved, even if a live export captured a call before its result. See [Thread export and import](../design/thread-export.md).

## Thread artifacts

- `shellboy artifact add --thread THREAD_ID --uri URI --title TITLE [--mime MIME]` registers an artifact.
- `shellboy artifact update --artifact ARTIFACT_ID --uri URI [--title TITLE] [--mime MIME]` appends a version, inheriting omitted title and MIME.
- `shellboy artifact list [--thread THREAD_ID] [--scheme SCHEME] [--limit N] [--cursor CURSOR]` lists latest metadata. Without `--thread`, it lists the owner's artifacts in creation order, newest first, with ties by ascending artifact ID. With `--thread`, it keeps the existing most-recently-updated order. `--scheme shellboy-app` filters to artifacts whose latest version uses that scheme. Each row carries its `thread_id`; `owner_title` is returned only with a Thread and scheme filter. Scheme names are case-insensitive and have no trailing colon. An invalid scheme returns `invalid_argument`. Pass `next_cursor` with the same scope and scheme to continue, even if a page is empty or short; reusing a cursor with a different scope or scheme returns `cursor_expired`.

- `shellboy artifact get --artifact ARTIFACT_ID [--limit N] [--cursor CURSOR]` returns the current artifact metadata in `result.artifact` and version stamps in `result.versions.items`, newest version first. Pass `result.versions.next_cursor` as `--cursor` on the same artifact, not as a token for `artifact list`. `--version N` is a separate exact metadata read and cannot be combined with `--limit` or `--cursor`. The artifact ID is stable across versions; a title is metadata, not a selector.

On add and update, the CLI joins a relative file path, and the relative folder of `shellboy-app:./dir`, to its own current working directory before sending it. It drops `.` components lexically after joining. It does not check file existence, resolve symlinks, or normalize `..` beyond the path join. Absolute paths, URLs and other custom-scheme URIs are left unchanged. The owner stores the resulting string without resolving it against its own working directory.

Artifact operations return metadata only. Registering a folder does not serve it
or bind it to a service. App content must be reachable separately, through a
supported local folder reader or an independently configured service endpoint.
A client on the owner machine can read a local file path directly.

The native `draft.image` transfer is not a CLI command. It accepts PNG, JPEG, GIF, and WebP as images, or `kind: file` with the original `filename`. Core keeps the original bytes in the same managed store. Ordinary file delivery rules still apply. See [Attachments](attachments.md).

Attachments use attachment IDs, not display names, for exact selection. Use
`attachment list --thread THREAD --attachment ID` (repeat `--attachment` for a
batch); this is an exact lookup with no cursor, not another discovery page.

`attachment list --thread THREAD [--limit N] [--cursor CURSOR]` discovers saved
references for one Thread (default 50). `attachment remove --thread THREAD
--attachment ID` excludes the attachment from future sends for that Thread.
It does not delete the saved reference or file. See
[Outputs discovery](agent-guide.md#discover-artifacts-and-attachments) for
continuing from a native Outputs window.

### Next actions for shell, attachment and search failures

Read `error.hint` for the next action and `error.message` for diagnostic evidence. An OS launch error is not a child exit code: check `shell.executable` for an executable error or inspect the saved Thread cwd with `shellboy thread get --thread THREAD_ID`. When a shell execution ID is known, inspect its saved state with `shellboy shell get --execution EXECUTION_ID` before deciding whether to rerun. Without an execution ID, use `shellboy shell list --thread THREAD_ID --state failed` to inspect saved failures for the Thread.

An unavailable or excluded attachment was not sent in that request. Inspect `shellboy attachment list --thread THREAD_ID` for current state; an earlier replay notice or accepted attachment command is not a delivery receipt.

Standalone `rag` reports hints on failures and on failed scopes or inputs in a partial result. Use `shellboy rag init` for the intended, uninitialized store, `shellboy rag status` for a failed standalone embedding or store, and `shellboy index status` for the owner history index. For missing semantic coverage, repeat the search with `--mode keyword` to avoid another embedding call. Preserve the original query and requested scope.

## Context commands (experimental)

These owner commands register shell commands for one Thread, not folders of Docs guides.
Use trusted commands and never print secrets: their output is visible to the
provider and through saved request inspection.

`context add --thread THREAD --name NAME --command STRING --timeout-ms N`
registers one quoted shell command. The timeout is required and must be positive.
Use `context list --thread THREAD [--limit N] [--cursor TOKEN]`, `context get --thread THREAD --name NAME`,
`context set --thread THREAD --name NAME [--command STRING] [--timeout-ms N]`,
or `context remove --thread THREAD --name NAME`. Set changes command or timeout
without changing execution order. A model shell may omit `--thread` for its own
Thread. The Thread ID and required context name form the primary identity;
`set` changes the definition, not the name. Names are unique within each Thread;
resources are not inherited. The list
is live, in registration order. Follow `next_cursor` on the same Thread until it
is null; a page can be shorter than `--limit` to fit the response. Restart without
a cursor after a definition change to read a fresh list.

Context commands run concurrently in the Thread's effective working directory.
Each has its own timeout, including launch admission. Results appear in registration
order; each command gets an equal share of the excerpt budget left after reserving
outcome metadata. If the metadata cannot fit, no commands run and the request carries
a skipped fact instead. Each new conversation request prepares the tail once; a
provider retry reuses it. The tail is the last request item, not saved history. `thread request --attempt ATTEMPT` shows the saved
tail for an admitted attempt and never runs the commands.

; /^>>>>>>> /d
### List submission snapshots

`shellboy draft list --thread ID` lists restorable inputs for that Thread and
unbound inputs. Omit `--thread` to list unbound inputs only. Use
`--kind submitted --thread ID` for the saved operation, message and source
revision links, even if the owner collected the submitted body. This does not
restore, send, or retry input. Lists default to 50 items (`--limit` accepts
1 through 200); pass `next_cursor` as `--cursor` with the same Thread and kind
on the same owner. The list is live, not a frozen snapshot.

### Thread work groups

`thread list --state awaiting_you` selects Threads with pending human replies,
after excluding recovery and failed Threads. `--state active_work` selects the
remaining Threads with a live or stopping Run; `--state other_work` selects the
rest. Each filter pages in creation order by default. An empty page with a cursor
still has more candidates to examine.

For atomic CLI attachment sends, see the [User Guide](user-guide.md).

### `file read`: one owner file page

- `shellboy file read /absolute/path`
- `shellboy file read relative/path --thread THREAD_UUID`
- For the next page, reuse the path and Thread, if any, with `--offset` set to
  the previous result's `next_offset` and `--expect` set to its `identity` as a
  JSON object. `next_offset: null` means complete. Decode `bytes_base64` as
  standard base64 and append each page in order.

This command needs a running owner and reads only regular files with the same
filesystem authority as the owner's shell. A relative path uses the exact live
Thread's saved cwd, not the CLI process cwd. The identity includes size in bytes,
modification time, and filesystem identity keys. The decoded page is bounded
by the 8 MiB IPC frame bound after accounting for the encoded reply envelope
and base64 expansion; there is no separate limit on the total file size.
Stop requesting pages to cancel. On `operation_conflict` with reason
`file_changed`, discard any partial bytes and start a new transfer. This is not
an immutable file snapshot.
