# TUI crate split (#307)

## Non-goals

- No implementation before [#311 Unit 5](tui-client.md) lands. This is a proposal for the split, not a change to the #311 cutover or its scope.
- No adapter framework, generic transport or repository trait, new wire commands, second parser, or second TUI. Keep the concrete native client. Do not move behavior while moving its implementation: no policy changes to endpoints, admission, receipts, validation, startup, shutdown, or rendering.
- No new owner, launcher, supervisor, fallback, retry, persistent state, or migration. Keep the same installed `shellboy` executable and its CLI, `serve`, and protocol schema entry points. Do not split storage, compaction, indexing, or model execution here.
- Do not make every `pub(crate)` item public or turn Core utilities into a miscellaneous shared crate. Keep tests with the contract they prove; do not give a TUI unit test a dependency on the owner to regain access to private fixtures.

## Step 4b Unit 5 Host contract

The client scheduler owns timing, worker admission, cancellation, and update delivery. Core's `tui_terminal::Native` owns selected-instance IPC, command/receipt policy, native resources, and error construction. Its methods do not expose an owner, wire envelope, or a configuration type to the scheduler.

Here `runner` refers to `crates/shellboy-tui/src/frontend/mod.rs` at Unit 4
`3c0cae1f2c9fb0e0ffa491269639f1ce521047c4`.

| Method | Owner | Inputs | Outputs  Replaces (Unit 4) | Production callers |
| --- | --- | --- | --- | --- | --- |
| `record_client_send` | Core diagnostics | Existing diagnostic resource, submission identity, milestone, optional Thread and result payload | Best-effort structural send event; does not imply durability. | runner:279 | `submit_announced` (three submission milestones) |
| `record_client_drain` | Core diagnostics | Existing diagnostic resource, stage, end flag and elapsed milliseconds | Best-effort frontend shutdown observation. | runner:3350 | the client drain stage recorder |
| `record_client_lineage` | Core diagnostics | Existing diagnostic resource and typed lineage observation | Existing thresholded slow-query diagnostic; no lineage text. | `frontend/view_read.rs:44` | `view_read` slow-lineage observation |
| `file_prepare_timeout_ms` | Core configuration | Borrowed configuration at the existing worker admission site | Existing timeout in milliseconds. | runner:2404, :2626, :2678 | image paste and both clipboard-copy admissions |
| `copy_backend` | Core configuration | Borrowed configuration at the existing copy admission site | Existing backend choice, carried opaquely to the worker. | runner:2625, :2677 | both clipboard-copy admissions |
| `capture_clipboard_png` | Core clipboard and bounded presentation work | Borrowed composition-owned clipboard, timeout and cancellation token | Encoded PNG or native error; the scheduler retains its clipboard worker permit. | runner:2409 | clipboard image paste worker |
| `copy_clipboard` | Core clipboard | Borrowed composition-owned clipboard, text, backend choice, size bound, timeout and cancellation token | `None` for native copy, `Some(bytes)` for the existing terminal request, or native error. | runner:2633, :2688 | direct text and canonical source copy workers |
| `save_draft` | Core draft persistence | Selected endpoint, Thread ID, owned draft, anchor and follow-tail bit | Accepted flag and optional typed anchor refusal, or native error; checks the restored-source fence. | runner:3709; `frontend/draft_saver.rs:47` | autosave worker |
| `draft_save_consumed` | Core draft receipt policy | Borrowed native save error | Whether a committed send consumed this exact draft revision, so autosave neither resurrects it nor replaces its refusal. | `frontend/draft_saver.rs:50` | autosave worker after native refusal |
| `upload_draft_image` | Core pin transport | Selected endpoint, draft ID and encoded image bytes | Existing attachment on commit, or native error; preserves begin/append/commit. | runner:2411 | clipboard image paste worker |
| `release_draft_image` | Core pin transport | Selected endpoint, draft and attachment IDs | Release result, or native error. | runner:828 | draft-image release dispatch |
| `copy_choices` | Core canonical copy reader | Selected endpoint, language and node ID | Existing bounded `CopyOffer` or native error. | runner:2447 | copy offer worker |
| `copy_text` | Core canonical copy reader | Selected endpoint, language, node ID, optional block and expected hash | Canonical copy bytes as text, or native error. | runner:2685 | canonical source copy worker |
| `submit_announced` | Core IPC and receipt admission | Selected directory and instance, typed command, operation-ID callback | Existing result payload or native error; callback runs before send and does not imply acceptance. | runner:3626 | shared send submission worker |
| `check_compose_connection` | Core selected-instance IPC | Selected endpoint | Whether the existing empty-reconciliation status request succeeded, or native error. | runner:3506 | `reconcile_compose` with no uncertain operations |
| `compose_receipt` | Core receipt policy | Selected endpoint and exact operation ID | Typed success (with the attachment ID when committed), typed failure, or an unavailable/unconfirmed error. No receipt payload or envelope leaves Core. | runner:3551 | `reconcile_compose` after exact-submission lookup |
| `uncertain_receipt_operation` | Core error policy | Borrowed native error | Borrowed exact operation ID only when the error carries an uncertain result and a receipt lookup. | runner:3463 | draft restore, autosave, paste, send receipt, edit receipt and disconnect notice |
| `compose_transport_error` | Core error policy | Borrowed native error | Whether the compose path must stop using that connection. | runner:3473 | draft saver and autosave, send and edit completion |
| `read_program_status` | Core selected-owner status reader | Selected directory and instance, selected Thread, session cutoff, viewed Run identities | Existing typed `program_status::Snapshot`, or native error. No status envelope or change to page bounds. | runner:946; `frontend/program_status.rs` | session program-status worker |

### Approved Unit 5 cutover call sites

Baseline `2a7e4dad951f4f1c58191042489378f051cffcea`; `runner` means
`crates/shellboy-tui/src/frontend/mod.rs` at that baseline. The callers below
are exhaustive. Reuse existing `error_code`, `error_message`, `error_details`,
and `selected_call`; do not export an IPC or CLI envelope.

| Host method | Decision owner | Inputs | Outputs | Current implementation replaced | Existing callers only |
| --- | --- | --- | --- | --- | --- |
| `request_management` | Core selected-instance IPC, receipt admission and cancellation policy | Selected endpoint, existing typed Command, existing observation cancellation token | Typed admission with success payload or native error, optional exact receipt ID, and existing uncertainty fact; cancellation remains a distinct failure. No IPC envelope. | `src/tui_host.rs:710` and `runner:427` | Show/refresh at `runner:656`; Execute/Manage at `runner:1484`; Rewind at `runner:1650`; follow-target at `runner:2482`. No new consumer or other command dispatch path. |
| `execute_client_operation` | Core standalone operation execution, path and provider/config policy | Existing typed `ClientOperation`, borrowed explicit config path (if any), data directory and cwd from the submitted context | Typed completion or native error, existing presentation payload and applicable exit-status fact, not the CLI envelope | `src/tui_client_operations.rs:21` and `:65` | `UiAction::ClientOperation`, `runner:1418` only; existing worker admission remains in TUI. |
| `client_operation_facts` | Core catalogue/effect policy; TUI owns hashing the existing observation identity and assigning its sequence | Borrowed `ClientOperation`, language, and existing observation scope/sequence at this call site | Exact catalogue label, inspect vs mutation fact, and bounded request identity when an observation is eligible. No catalogue type or raw request Debug data crosses. | `src/client_operation.rs:15`, `:50`; `runner:1394` and `:1407` use `crates/shellboy-tui/src/frontend/inspection_external.rs:164` | `UiAction::ClientOperation` label, admission notice and retained standalone observation only. |
| `command_title` | Core command catalogue | Borrowed typed Command and language | Existing localized title including owner-shutdown fallback | `runner:372`; `src/tui_catalogue_text.rs:5` | Execute/Manage `runner:1438` and follow-target `runner:2480`. |
| `read_activity` | Core selected header and native activity reads | Selected endpoint, borrowed config, Thread ID, original cancel token | Existing typed activity snapshot and the existing observation/counter/poll facts, or native error | `src/frontend/activity.rs:334` and `runner:1906` | Selected activity worker `runner:1937`; root `frontend::activity` / `progress` are unchanged Core APIs, not Host callers. |
| `project_activity` | Core joins native activity dependencies; TUI chooses when to refresh and renders | Same as `read_activity`, plus the already observed typed `Option<ThreadActivity>` | Same activity facts without re-reading the header | `src/frontend/activity.rs:346`; replace the copied Ui config at `runner:852` with the borrowed read-site facts | `crates/shellboy-tui/src/frontend/refresh.rs:117` only. Keep explicit absent activity distinct from a fresh header read. |
| `read_pending_queue` | Core selected, bounded native queue/duty reads | Selected endpoint, Thread ID, borrowed window pending facts, borrowed known submissions | Existing typed `PendingMessages` or native error | `crates/shellboy-tui/src/frontend/native_page.rs:19` | `crates/shellboy-tui/src/frontend/history_reader.rs:234`. No change to membership source or view revision. |
| `read_receipt_states` | Core reads and classifies saved native delivery states; TUI owns batch continuation | Selected endpoint and borrowed bounded list of message IDs | Existing ordered `(message ID, ReceiptStatus)` pairs or native error | `crates/shellboy-tui/src/frontend/native_page.rs:115` | `crates/shellboy-tui/src/frontend/refresh.rs:153`. Same batch cap and missing-row handling. |
| `read_watch_facts` | Core selected native reads; TUI assembles the page from those facts | Selected endpoint, borrowed visible `ThreadSummary` rows, language | Typed parent/live-work/pending/turn facts with the original per-row absences and failures; no owner or config object | `crates/shellboy-tui/src/frontend/watch_read.rs:37`; preserve preparation at `:174` on the presentation side | `crates/shellboy-tui/src/frontend/browser.rs:189`, with its existing cancel race and page bounds. |
| `shutdown_grace_ms` | Core config | Borrowed config at shutdown admission | Existing grace in milliseconds | `runner:3285` | Client drain only. Same graceful/force ownership. |
| `is_storage_failure` | Core error classification | Borrowed native error | Existing Boolean | `src/protocol.rs:98` | Draft-save failure at `runner:2777`. |
| `display_error` | Core error redaction/display policy; TUI owns report layout | Borrowed native error | Core's existing safe display text (not the native error object or an envelope) | `src/config_setup.rs:130` | Saved projection `runner:158`, failed save `runner:2780`, send receipt `runner:2908`, and Watch failure `crates/shellboy-tui/src/frontend/watch_read.rs:301`. |

Additional approved sites (line anchors at `db85bea2ec`):

| Host method | Decision owner | Inputs | Outputs | Current implementation replaced | Existing callers only |
| --- | --- | --- | --- | --- | --- |
| `cancel_messages` | Core cancellation IPC and receipt identity | Selected endpoint, message IDs | Optional notification ID and typed cancellation result or native error | `frontend/message_queue.rs:253` | `message_queue::cancel` only |
| `history_error_revision` | Core native error details | Borrowed error | Optional revision for the existing ordinal fence | `frontend/history_reader.rs:526` | `HistoryReader::window` only |
| `uncertain_deletion` | Core native error construction | Existing static diagnostic message | Native uncertain deletion error with existing marker | `frontend/thread_deletion.rs:31`, `:55` | `thread_deletion::{guard,run}` only |
| `validate_draft` | Core draft and attachment validation policy | Borrowed draft plus positions/restore bound or edited-input mode | Success or original ordered native validation error | `frontend/message_queue.rs:54`, `:178`; `frontend/mod.rs:1748` | `submission_snapshot`, `validate_restore`, and edited send invalid-cwd branch only |
| `selected_call` (existing) | Core selected IPC decode | Selected endpoint and typed command; Unit 5 adds only existing `DraftGet`, `DraftList`, `DraftRestore`, `AttachmentReload` calls | Existing typed result or native error; the four compose calls retain their malformed-response diagnostic | `src/tui_host.rs:819`; runner calls at `frontend/mod.rs:1557`, `:3595`; `frontend/message_queue.rs:64`, `:86`, `:170` | `selected_history::Owner::call` and `selected_events`; the four compose command sites move from `compose_call`, with no new IPC |
| `image_acquisition_error` | Core native error construction; TUI selects the existing localized suffix | Native error and borrowed suffix | Same native error with guidance appended to its message; other fields unchanged | `frontend/mod.rs:3672` at `7391f59ee9` | Clipboard paste acquisition/upload failure only |
| `report_error` | Core native report facts; TUI retains field assembly | Borrowed native error (code/message via existing accessors) | Borrowed optional hint and detail facts; no envelope | `frontend/mod.rs:505`, `:3036` at `7391f59ee9` | `prepare_management` and `BackgroundResult::Command` worker failure display only |
| `tool_excerpt_bytes` | Core configuration | Borrowed config at the original read | Existing byte limit | `frontend/mod.rs:2194` at `04c4a28e6a` plus the local generic runner conversion | `UiAction::LoadToolPreview` only; TUI applies both existing clamps |
| `management_filter_facts` | Core validates saved recovery hints; TUI assembles fields | Borrowed report payload with existing recovery hint | Existing typed filter facts and existing limited bit | `src/presentation/content_filter.rs:70` | Management report preparation only |
| `attachment_reload_uncertain` | Core native receipt uncertainty | Borrowed native error | Whether the request may have been applied | `frontend/management.rs:119` at `04c4a28e6a` | Attachment reload notice only |

Client shutdown returns a typed forced-drain result; composition creates the
existing native error. No shutdown Host method is added.

### Existing Host methods retained from Unit 4

These methods already existed at Unit 4. The line numbers refer to the Unit 4
`crates/shellboy-tui/src/host.rs`; no second binding or call path is introduced.
Caller paths are relative to `crates/shellboy-tui/src`.

| Host method | Decision owner | Inputs | Outputs | Unit 4 declaration | Production callers |
| --- | --- | --- | --- | --- | --- |
| `ask_slash` | Core command parsing | Slash argument | Typed ask Command or parse diagnostic | `:117` | `ui/mod.rs` |
| `attempt_input_bytes` | Core archive validation | Saved request text | Validated total and all 13 ordered category byte counts, or no measurement | `:99` | `ui/details.rs` |
| `awaiting_human_rows` | Core config | Borrowed live config | Awaiting-human row limit | `:66` | `ui/held_input.rs`, `ui/mod.rs` |
| `bell_enabled` | Core config | Borrowed live config | Bell enabled | `:77` | `frontend/mod.rs`, `ui/mod.rs` |
| `body_cache_bytes` | Core config | Borrowed live config | Body-cache byte bound | `:72` | `frontend/mod.rs`, `ui/history_interaction.rs`, `ui/mod.rs` |
| `build_form` | Core command builders | Builder and borrowed form input | Typed Command or client operation, or validation feedback | `:30` | `ui/operations.rs` |
| `clean_redraw` | Core config | Borrowed live config | Clean redraw setting | `:74` | `ui/redraw.rs` |
| `client_confirmation` | Core client operation policy | Operation and language | Optional confirmation facts | `:34` | `ui/mod.rs`, `ui/operations.rs` |
| `config_check` | Core CLI builder | None | Typed config-check client operation | `:113` | `ui/mod.rs` |
| `config_paths` | Core config | Borrowed live config | Borrowed explicit/resolved config paths | `:86` | `ui/chrome.rs` |
| `config_slash` | Core config command policy | Slash argument | Typed action or parse diagnostic | `:112` | `ui/mod.rs` |
| `configured_connection` | Core config | Borrowed config and optional connection name | Existing connection selection | `:88` | `ui/mod.rs`, `ui/models.rs` |
| `context_threshold` | Core config | Borrowed config and optional connection name and Thread threshold | Resolved context threshold | `:89` | `ui/mod.rs` |
| `decode_draft_text` | Core draft decoding | Text and owned attachment facts | Decoded draft text or diagnostic | `:58` | `ui/mod.rs` |
| `deletion_error_bytes` | Core native error policy | Borrowed native error | Retained bytes for deletion error | `:108` | `ui/thread_deletion.rs` |
| `deletion_uncertain` | Core native error policy | Borrowed native error | Uncertain deletion bit | `:105` | `ui/thread_deletion.rs` |
| `describe_calls` | Core config | Borrowed live config | Call description enabled | `:63` | `ui/mod.rs` |
| `detect_palette` | Core startup preferences | Configured palette mode | Detected terminal palette | `:57` | `ui/mod.rs`, `startup/terminal.rs` (Core) |
| `draft_bytes` | Core config | Borrowed live config | Draft byte bound | `:71` | `frontend/mod.rs`, `ui/composer.rs`, `ui/mod.rs` |
| `error` | Core native error policy | Code and static message | Native error | `:110` | `frontend/display_header.rs`, `frontend/draft_saver.rs`, `frontend/history_reader.rs`, `frontend/management.rs`, `frontend/message_queue.rs`, `frontend/mod.rs`, `frontend/received.rs`, `frontend/refresh.rs`, `frontend/view_read.rs`, `frontend/watch_action.rs`, `frontend/watch_page.rs`, `input_recall.rs`, `selected_browser.rs`, `selected_history.rs`, `selected_lineage.rs`, `selected_preview.rs`, `ui/mod.rs` |
| `error_code` | Core native error policy | Borrowed native error | Typed error code | `:102` | `frontend/draft_saver.rs`, `frontend/history_reader.rs`, `frontend/management.rs`, `frontend/mod.rs`, `ui/mod.rs`, `ui/thread_deletion.rs` |
| `error_details` | Core native error policy | Borrowed native error | Existing display details | `:100` | `ui/history_interaction.rs` |
| `error_message` | Core native error policy | Borrowed native error | Borrowed error message | `:101` | `frontend/history_reader.rs`, `frontend/management.rs`, `frontend/mod.rs`, `frontend/watch_read.rs`, `ui/mod.rs`, `ui/thread_deletion.rs` |
| `filter_reason` | Core saved filter facts | Borrowed filter facts | Borrowed optional reason | `:92` | `frontend/management.rs`, `ui/presentation.rs` |
| `filter_retained_bytes` | Core saved filter facts | Borrowed filter facts | Retained bytes | `:91` | `ui/view.rs` |
| `filter_verdicts` | Core saved filter facts | Borrowed filter facts | Ordered borrowed verdict labels and optional verdict values | `:93` | `frontend/management.rs`, `ui/presentation.rs` |
| `form_condition` | Core catalogue | Borrowed typed Wait conditions | Typed condition metadata | `:43` | `ui/operations.rs` |
| `form_definition` | Core catalogue | Operation kind | Static form definition and builder | `:26` | `ui/operations.rs` |
| `form_metadata` | Core catalogue | Operation kind and borrowed selected-field input | Selected-field and operation metadata | `:38` | `ui/operations.rs` |
| `held_input_rows` | Core config | Borrowed live config | Held-input row limit | `:65` | `ui/held_input.rs`, `ui/mod.rs` |
| `help_cache_limits` | Core config | Borrowed live config | Four existing cache limits | `:69` | `ui/help.rs` |
| `is_content_filter` | Core saved filter facts | Borrowed filter facts | Content filter verdict | `:96` | `frontend/management.rs`, `ui/presentation.rs` |
| `json_retained_bytes` | Core native retained-value accounting | Borrowed JSON value | Retained bytes | `:106` | `ui/thread_deletion.rs`, `ui/threads.rs` |
| `keyboard` | Core config | Borrowed live config | Borrowed keyboard protocol and bindings | `:54` | `ui/chrome.rs`, `ui/help.rs`, `ui/mod.rs` |
| `language` | Core config | Borrowed live config | Typed language | `:56` | `frontend/mod.rs`, `frontend/refresh.rs`, `ui/awaiting_human.rs`, `ui/branches.rs`, `ui/chrome.rs`, `ui/code_copy.rs`, `ui/help.rs`, `ui/history_interaction.rs`, `ui/live_work.rs`, `ui/message_queue.rs`, `ui/mod.rs`, `ui/models.rs`, `ui/overlay.rs`, `ui/rewind.rs`, `ui/thread_deletion.rs` |
| `layout_cache_bytes` | Core config | Borrowed live config | Layout-cache byte bound | `:73` | `ui/mod.rs` |
| `live_work_rows` | Core config | Borrowed live config | Live-work row limit | `:64` | `ui/live_work.rs`, `ui/mod.rs` |
| `max_fps` | Core config | Borrowed live config | Frame-rate limit | `:75` | `frontend/mod.rs`, `ui/mod.rs` |
| `model_defaults` | Core config | Borrowed live config | Existing typed model defaults | `:87` | `ui/mod.rs` |
| `motion_enabled` | Core config | Borrowed live config | Motion enabled | `:76` | `ui/mod.rs` |
| `operation_notice_error_bytes` | Core native error policy | Borrowed native error | Retained bytes for operation notice error | `:107` | `ui/view.rs` |
| `palette_mode` | Core config | Borrowed live config | Typed palette mode | `:62` | `ui/mod.rs` |
| `paste_fold_chars` | Core config | Borrowed live config | Paste-fold character threshold | `:67` | `ui/composer.rs`, `ui/mod.rs` |
| `paste_fold_lines` | Core config | Borrowed live config | Paste-fold line threshold | `:68` | `ui/composer.rs`, `ui/mod.rs` |
| `program_status_enabled` | Core config | Borrowed live config | Ordinary program-status enabled | `:79` | `ui/mod.rs` |
| `program_status_forced` | Core config | Borrowed live config | Forced program-status enabled | `:80` | `frontend/mod.rs`, `ui/mod.rs` |
| `projection_work` | Core bounded executor | Owned projection closure | Existing bounded result or native error | `:126` | `frontend/browser.rs`, `frontend/display_header.rs`, `frontend/history_reader.rs`, `frontend/mod.rs`, `frontend/received/list.rs`, `frontend/refresh.rs`, `frontend/streaming.rs`, `frontend/streams.rs`, `selected_browser.rs` |
| `record_terminal_width` | Core diagnostics | Diagnostics and optional width | Best-effort width observation | `:52` | `ui/mod.rs` |
| `record_ui_history` | Core diagnostics | Diagnostics, typed trace and optional Thread ID | Best-effort History trace | `:47` | `ui/mod.rs` |
| `scheduled_work_slash` | Core command parsing | Slash text | Typed scheduled-work Command or parse diagnostic | `:118` | `ui/mod.rs` |
| `slash_path` | Core path parsing | Argument and cwd | Resolved path and command input or path diagnostic | `:114` | `ui/mod.rs` |
| `stored_recovery_message` | Core saved recovery policy | Saved reason | Optional recovered reason | `:103` | `ui/view.rs` |
| `thread_details_label` | Core catalogue | Language | Thread details operation label | `:70` | `ui/help.rs` |
| `unknown_archive` | Core native error policy | Borrowed native error | Uncertain-archive fact and optional borrowed receipt ID | `:104` | `ui/threads.rs` |
| `welcome_setup` | Core configuration/setup policy | Borrowed config, connection and model | Typed setup report and existing notice | `:81` | `ui/chrome.rs`, `ui/mod.rs` |

## Cutover topology and proof

```text
shellboy (one binary; Core and composition) -> shellboy-tui, shellboy-protocol
shellboy-tui (UI, frontend, presentation)    -> shellboy-protocol
shellboy-protocol (wire contract)           -> no workspace dependency
```

[`tui_client::run_attached`](../../src/tui_client.rs) composes the already
handshaken endpoint, loaded configuration, clipboard, and command semaphore
(32 permits) and calls the TUI's `run_client::<Native>`. The concrete
[`tui_terminal::Native`](../../src/tui_terminal.rs) binding is Core's; the
runner reads borrowed values at their original use sites. Core owns resource
creation and the outer join; TUI owns scheduling, worker admission, receipt
continuation, cancellation and update delivery. Core retains the existing
`frontend::{ClipboardBackend, ClipboardFuture, activity, progress,
wait_for_shutdown}` definitions. Quit is a client exit, not an owner stop.

Prove the split by compiling TUI tests with only its own dependencies and
exercising real attached IPC from Core fixtures. Browser witnesses must cover
selected-instance list and exact reads, rendered rows, browser close followed
by a successful call to the same instance, then explicit owner shutdown.
A mock transport, compile-only run, or test run with zero matching tests does
not prove that behavior.

### Historical source inventory and planned edge owners

Inventory baseline: published `main` at `17374aee33b01edef86eb487804f74f166105f0e`. This snapshot has the Unit 4 archive slice but not the full cutover. Re-read this map at the Unit 5 tip; direct paths listed below are deletion gates or ownership decisions, not proof that they have already moved.

| Current edge and evidence | Owner at the boundary and reason |
| --- | --- |
| [`ui`](../../src/ui.rs) consumes `presentation::{NodePresentation, PresentationField}` and emits `UiAction`; [`frontend`](../../src/frontend.rs) drives `UiUpdate`, workers and reads; [`presentation`](../../src/presentation.rs) uses `ui::theme`, `text_width`, `code_copy_caption` and localization. | All of those remain internal to TUI. Keep ratatui types, editor/action/update state, selection generations, renderer, theme and copy affordances together. The cycle **inside** TUI is not a cross-crate defect. |
| `frontend` imports `DataOwner`, `Control`, `EngineEvent`, and `LocalServer`; [`browser_read`](../../src/frontend/browser_read.rs) still contains SQLite reads and [`browser`](../../src/frontend/browser.rs) exposes the embedded constructor. `main::run_tui` currently builds the fused composition. | Owner remains sole executor and DB/query owner. Unit 4 removes remaining local observation/mutation dependencies; Unit 5 removes the embedded startup/teardown glue. Client owns selected connection and receipt uncertainty; TUI owns its presentation and cancellation. No `Control`-shaped replacement API. |
| [`control/db/thread_summary`](../../src/control/db/thread_summary.rs) deserializes `ui::activity::AutomaticRetrySnapshot`; [`frontend/activity`](../../src/frontend/activity.rs) also reads retry bodies. | The serialized retry fact belongs to the owner activity/readback code that interprets saved events. If the final typed live read carries the same fields, their wire DTO belongs to protocol; otherwise keep the saved-event decoder in Core and the view countdown in TUI. Do not retain two definitions of the same serialized shape. |
| Core title, reply, history and description paths call `presentation::sanitize_plain` (for example [`control/db`](../../src/control/db.rs), [`history/branches`](../../src/history/branches.rs), [`thread_observation/latest`](../../src/thread_observation/latest.rs), [`program_status`](../../src/program_status.rs), [`tool_description`](../../src/tool_description.rs)). `sanitize_plain` returns `PresentationLink` and uses `terminal_links::valid_link_target`. | One terminal-neutral text sanitizer owns stripping, offset mapping, URL policy and sanitized link spans. Put the pure routine and its link-span data beside the shared text/description contract in the protocol leaf, not the ratatui backend. Owner callers use the same sanitized text; TUI converts link spans to rendered regions. Keep terminal hit-testing and `HyperlinkBackend` in TUI. Preserve CSI/OSC, offsets and supported targets. |
| [`gc`](../../src/gc.rs) uses `presentation::work`; [`config_setup`](../../src/config_setup.rs) uses UI-localized copy and glyphs; [`terminal_links`](../../crates/shellboy-tui/src/terminal_links.rs) uses UI width. | TUI owns width probing, glyphs and its blocking projection worker. GC's bounded blocking dispatch belongs to owner maintenance: reuse the existing neutral blocking primitive if it preserves the result and join/error contract; otherwise first move the existing primitive down without adding a new scheduling policy. Keep setup checking and credential access in Core; move only human terminal formatting (`SetupReport` rendering and TUI error rendering) beside its consumers. Move only a genuinely shared pure locale value/selector if the non-TUI CLI still needs it; it is not a reason for Core to import theme or `UiLanguage`'s rendering implementation. |
| [`protocol.rs`](../../src/protocol.rs) takes schema roots from `ipc`, `app` and `status`; results embed `ExecutionContext`, `ActivityPhase`, `OutputStream`, API/key-source enums, and status DTOs. `ApiError` also carries a non-wire `compaction_cause`. | Protocol owns the serialized definitions (including `Hello`, `Welcome`, endpoint descriptor, status shapes and context fact), and pure wire validation; owners of facts populate them. Keep SQL producers in their domain modules (`context`, `status`, etc.), and put the skipped compaction outcome in the owner execution error path, not a wire DTO. Keep the public `ApiError` code/details behavior. Share pure validators used by CLI/TUI/owner, but leave checks requiring owner state or implementation policy in their domain. Check [`protocol/validation.rs`](../../src/protocol/validation.rs) in particular: it calls credential, config, deletion, observation, usage and storage helpers. `request.validate()` is used on both sides; do not silently drop, duplicate or reorder validation to make the crate compile. |
| [`ipc.rs`](../../src/ipc.rs) contains both `serve_connection`/`Invocation` and `call_selected`/`read_endpoint`/`connect`; [`app::Endpoint`](../../src/app.rs) uses the owner-version decoder from IPC. | Protocol owns the handshake/endpoint shapes and optional metadata decoding. Client owns endpoint discovery, connection and peer checks, framing use, operation ID and uncertainty handling. `LocalServer`, admission, listener/namespace creation and the current owner build stamp remain owner-side. The client does not depend on `DataOwner`. Keep owner version derived from the owner executable build, not the protocol dependency version. |
| [`ui::operations`](../../src/ui/operations.rs), [`cli`](../../src/cli.rs), [`client_operation`](../../src/client_operation.rs), and the [`operations`](../../src/operations.rs) catalogue have overlapping command-facing uses. `UiState` still takes `Config`; `frontend` imports clipboard types from `attachments`. | Protocol owns command/result metadata that is already shared; CLI syntax and non-TUI command execution stay with their existing client/binary owners, not copied into TUI. If the same parser/conversion is called by TUI, put just its existing client-facing part in client. Client owns selected-profile and redacted settings values; TUI owns rendering preferences, clipboard acquisition and local image staging, owner owns attachment storage and pin transitions. No full owner config or credential store crossing into TUI; prove this against the landed Unit 5 startup signature. |
| Attached Core tests use [`tui_attached_fixture::fixture`](../../src/tui_attached_fixture.rs) for owner and IPC setup; typed UI witnesses use `UiState<Native>` with the `thread.get` activity (e.g. `readback/run_wait`, `control/driver/recovery_notification_tests`). | Owner-only fixture setup belongs to owner test support (the test-only statement counter `frontend::sql_trace` was removed in #447). Wire or terminal witnesses that need both sides belong to the existing binary integration harness; projection-only witnesses belong to TUI. Keep the test-only `trace_slot`/DB observation behavior without opening a production API. Finish by compiling the owner test targets without any TUI dependency; a path scan alone misses glob imports and macro expansion. |

## Landing prerequisites from #311

- **Unit 4, in full:** the landed native archive slice is not the gate. Finish selected-owner intervention and other mutations, bounded live/status/output reads, scoped notifications plus gap reload, instance fencing, and typed disconnect. Delete direct frontend DB/execution reads and the private `EngineEvent` subscription. Preserve local input and unknown operation IDs; stale Turn/execution IDs must not be used on a replacement. These changes settle the row/state types in `frontend`, `ui`, and the wire that #307 will relocate.
- **Unit 5, in full:** default native attach and one detached `serve` on confirmed absence; selected-profile/owner identity and startup diagnostics; explicit reconnect, Stop and Restart; client-only Quit/terminal loss and independent headless drain. Delete the fused `run_tui`/`run_with_*` owner lifecycle, listener and shutdown hooks, and owner-backed terminal configuration/width paths where superseded. Use the #311 cross-platform startup/termination witnesses before moving the entry point. This settles the launch signature and prevents moving a disappearing owner API into a new crate.
- **Foundation check:** confirm the Unit 3 draft/save/receipt code on the actual published base, not just a worker branch or an issue comment. Preserve its durable save and unknown-send reconciliation at the split. The inventory SHA above does not contain the Unit 3 task tip by ancestry or patch identity; it is not a landing claim. Recheck ownership and merge-sensitive paths against all landed units before implementation.

## Implementation order and evidence

1. **Sever reverse dependencies in the monolith.** After the gates, move the shared text/record definitions and test support to the owners in the map, one compiling patch per responsibility. Verify the existing sanitizer/localization and owner query tests, the focused TUI projection witnesses and `cargo check --tests --locked`. No package moves or behavior change. Check for Core-to-TUI references in production *and* tests before continuing.
2. **Make protocol a leaf.** Move the actual wire definitions, schema inputs and pure validators; stage owner-specific parts within Core first if a wire type still contains one. The current schema generator uses more than `Command`: preserve its result catalogue, optional owner version, schema metadata and version. Verify byte-for-byte schema output, catalogue tests, deserialization/validation and existing client/owner round trips. No protocol bump for a move. Keep a single definition; do not accept `protocol -> core` as a temporary edge.
3. **Extract the concrete client without a TUI move.** Move endpoint/handshake and call-side code once the protocol leaf is usable. Leave listener, owner admission and identity publication in Core. Run selected-endpoint, denied/mismatch and lost-response/receipt tests, plus the existing CLI/`serve` acceptance. Keep package checks for all affected targets green.
4. **Compile the browser slice separately.** Land the first proof above. The existing binary still drives the only production TUI; only the implementation location of the native browser reader changes. Check the new package alone and the existing independent-owner browser integration witness. Keep any remaining monolith UI dependency pointing toward TUI, not the other way around; if the boundary requires an owner import, stop and finish that #311 removal first.
5. **Move the rest of the TUI and finalize build topology.** Transfer `ui`, the client frontend and `presentation` together after removing the remaining Core imports. The existing executable composes the Core library and the TUI; keep CLI spelling, config resolution, packaged docs, test registration and release binary name stable. Update workspace commands, lockfile, language/test-layout inventory and CI paths in the same compiling patch. Verify `cargo check --workspace --tests --locked`, Core-only and TUI-only package tests, unchanged wire schema, and the existing real binary PTY/shutdown and three-OS acceptance in CI. No installed-binary changes. Do not declare the boundary complete until `cargo tree -p shellboy-tui` shows no Core or SQLite edge and `cargo test -p shellboy-core --lib --locked` does not build TUI.

The reason to split is build isolation, not deletion or line count. #307 records an 8 GB development machine and swap exceeding 31 GB; it does not establish that rustc caused the swap incident. A name-filtered `cargo test` today still compiles the whole library test crate. With the split, an owner implementation-only change does not require TUI in a Core-only check, and a TUI-only edit can test against already-built protocol/client dependencies without rebuilding Core. Wire/client changes invalidate their consumers; the shipping binary and end-to-end tests still build and link both sides. Splitting the Rust compilation unit makes a lower per-rustc peak plausible; the largest remaining crate, concurrent jobs, linker and cold workspace tests still matter. Cold builds can get slower (more links, Core lib and test variants). No new measurements were made and no memory percentage is promised. Accept the design by the direction of dependencies, one owner per contract and actual independent package build graphs, not the size of the diff.
