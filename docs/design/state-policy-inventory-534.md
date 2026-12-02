# Step 1 - State inventory (#534)

Source-only snapshot: [Core main c9e7e8a](https://github.com/tya5/shellboy/tree/c9e7e8a8827d72a490bf60f7680a51f40bfd589e) and [Studio main 476be3a](https://github.com/tya5/shellboy-studio/tree/476be3abe7dd64651bccf334eb78e25d5c984bc1). No runtime or installed verification. For the standing rule and current exceptions, see [State policy](state-policy.md). Rows name user-facing kinds, not every backing table; derived state is identified separately. Proposed #531 layers are not existing storage.

**TOML timing shorthand.** **Owner Start**: edit by hand or `config set`; owner fields take effect only when the owner restarts and loads the file. **TUI Start**: edit by hand or `config set`; reopen the TUI using the edited file, without restarting an existing owner. The TUI loads TOML [before attach](https://github.com/tya5/shellboy/blob/c9e7e8a8827d72a490bf60f7680a51f40bfd589e/src/main.rs#L591); a running TUI does not reload it. Standalone consumers read their own config per invocation. **Connection**: hand edit or `config set`; no watcher. Owner adoption publishes a generation for the next Run (continuations/retries keep the current generation); independent catalogue/check work can use the current generation. **Every Connection row has an exception:** if the name is the owner's startup embedding connection, its whole definition remains pinned until restart even when used for conversation. **All live TOML rows:** a later accepted `config set` can adopt live differences from a prior hand edit, even without rewriting file bytes; `config get` observes but does not adopt. Evidence: [configuration guide](https://github.com/tya5/shellboy/blob/c9e7e8a8827d72a490bf60f7680a51f40bfd589e/docs/guides/configuration.md), [config loader](https://github.com/tya5/shellboy/blob/c9e7e8a8827d72a490bf60f7680a51f40bfd589e/src/app.rs), [field classification and adoption](https://github.com/tya5/shellboy/blob/c9e7e8a8827d72a490bf60f7680a51f40bfd589e/src/config_edit.rs), [generation and embedding pin](https://github.com/tya5/shellboy/blob/c9e7e8a8827d72a490bf60f7680a51f40bfd589e/src/model/http/clients.rs). Changes via `config set` use the selected owner's file, not a caller-supplied path.

| ID / state | Store and writer | First effect / divergence |
|---|---|---|
| F01 `data_dir` | TOML hand edit only; startup flags/env also select it | Next startup, subject to precedence; `config set` refuses to retarget an owner |
| F02 `default_connection` | TOML hand edit / `config set` | Live adoption, then new root creation; existing IDs and child inheritance unchanged |
| F03 `default_model` | TOML hand edit / `config set` | Like F02, not `thread set --model` |
| F04 `extra_instructions` | Ordered TOML path list; hand edit / `config set` | Live adoption, then next fresh Turn's instruction snapshot, not a retry; unlike Thread AGENTS path this is owner-wide |
| F05 `connections.<name>` registry | TOML hand edit / `config set` add or unset the named object | Connection; running default and embedding entry cannot be removed. Other removed IDs may put a referencing Thread in recovery on its next Run |
| C `api` | `connections.<name>.api` in TOML | Connection |
| C `models.include` | `connections.<name>.models.include` in TOML | Connection |
| C `models.exclude` | `connections.<name>.models.exclude` in TOML | Connection |
| C `base_url` | `connections.<name>.base_url` in TOML | Connection |
| C `api_key_env` | `connections.<name>.api_key_env` in TOML | Connection; the variable name is pinned, the value is a request-time input |
| C `api_key_header` | `connections.<name>.api_key_header` in TOML | Connection |
| C `default_effort` | `connections.<name>.default_effort` in TOML | Connection; not the DB-selected Thread effort |
| C `context_role` | `connections.<name>.context_role` in TOML | Connection |
| C `max_tokens` | `connections.<name>.max_tokens` in TOML | Connection; Thread override takes precedence |
| C `headers` | `connections.<name>.headers` in TOML | Connection |
| C `extra_body` | `connections.<name>.extra_body` in TOML | Connection |
| C `extra_headers` | `connections.<name>.extra_headers` in TOML | Connection |
| C `ssl_verify` | `connections.<name>.ssl_verify` in TOML | Connection |
| C `session_header` | `connections.<name>.session_header` in TOML | Connection |
| C `session_header_names` | `connections.<name>.session_header_names` in TOML | Connection |
| C `prompt_cache_key` | `connections.<name>.prompt_cache_key` in TOML | Connection |
| C `prompt_cache_diagnostics` | `connections.<name>.prompt_cache_diagnostics` in TOML | Connection |
| C `prompt_caching` | `connections.<name>.prompt_caching` in TOML | Connection |
| C `response_header_timeout_ms` | `connections.<name>.response_header_timeout_ms` in TOML | Connection |
| C `stream_idle_timeout_ms` | `connections.<name>.stream_idle_timeout_ms` in TOML | Connection |
| C `request_timeout_ms` | `connections.<name>.request_timeout_ms` in TOML | Connection |
| C `response_max_retries` | `connections.<name>.response_max_retries` in TOML | Connection |
| C `response_retry_max_delay_ms` | `connections.<name>.response_retry_max_delay_ms` in TOML | Connection |
| C `auto_trim_on_disconnect` | `connections.<name>.auto_trim_on_disconnect` in TOML | Connection |
| C `auto_at_tokens` | `connections.<name>.auto_at_tokens` in TOML | Connection; Thread override wins, global compaction fallback is startup-only |
| C `auto_compact_target_percent` | `connections.<name>.auto_compact_target_percent` in TOML | Connection |
| C `summary_max_chars` | `connections.<name>.summary_max_chars` in TOML | Connection |
| C `spill` | `connections.<name>.spill` in TOML | Connection; Thread override wins |
| S `embedding.connection` | TOML | Owner Start. Startup index identity/policy, unlike ordinary conversation generations |
| S `embedding.model` | TOML | Owner Start. Startup index identity/policy, unlike ordinary conversation generations |
| S `embedding.batch_max_inputs` | TOML | Owner Start. Startup index identity/policy, unlike ordinary conversation generations |
| S `embedding.batch_max_chars` | TOML | Owner Start. Startup index identity/policy, unlike ordinary conversation generations |
| S `shell.kind` | TOML | Owner Start. Subsequent launches use the loaded shell policy, not a per-launch file read |
| S `shell.executable` | TOML | Owner Start. Subsequent launches use the loaded shell policy, not a per-launch file read |
| S `shell.env` | TOML | Owner Start. Subsequent launches use the loaded shell policy, not a per-launch file read |
| S `shell.describe_calls` | TOML | Owner Start. Subsequent launches use the loaded shell policy, not a per-launch file read |
| S `retention.tool_raw_days` | TOML | Owner Start. Collection runs under loaded policy; not expiry of conversation history |
| S `retention.tool_raw_bytes` | TOML | Owner Start. Collection runs under loaded policy; not expiry of conversation history |
| S `retention.clipboard_days` | TOML | Owner Start. Collection runs under loaded policy; not expiry of conversation history |
| S `retention.clipboard_bytes` | TOML | Owner Start. Collection runs under loaded policy; not expiry of conversation history |
| S `limits.attachment_file_bytes` | TOML | Owner Start. Admission/read/conversion gates use loaded limits, not a mutation of quota counters |
| S `limits.attachment_request_bytes` | TOML | Owner Start. Admission/read/conversion gates use loaded limits, not a mutation of quota counters |
| S `limits.shell_raw_bytes` | TOML | Owner Start. Admission/read/conversion gates use loaded limits, not a mutation of quota counters |
| S `limits.tool_excerpt_bytes` | TOML | Owner Start. Admission/read/conversion gates use loaded limits, not a mutation of quota counters |
| S `limits.shell_stdin_bytes` | TOML | Owner Start. Admission/read/conversion gates use loaded limits, not a mutation of quota counters |
| S `limits.draft_bytes` | TOML | Owner Start. Admission/read/conversion gates use loaded limits, not a mutation of quota counters |
| S `limits.data_warning_bytes` | TOML | Owner Start. Admission/read/conversion gates use loaded limits, not a mutation of quota counters |
| S `limits.data_max_bytes` | TOML | Owner Start. Admission/read/conversion gates use loaded limits, not a mutation of quota counters |
| S `limits.disk_free_min_bytes` | TOML | Owner Start. Admission/read/conversion gates use loaded limits, not a mutation of quota counters |
| S `cache.body_bytes` | TOML | TUI Start. Client budget, not owner storage or total process memory |
| S `cache.layout_bytes` | TOML | TUI Start. Client budget, not owner storage or total process memory |
| S `cache.history_bytes` | TOML | Owner Start. Budgets for retained data, not saved state or total process memory |
| S `cache.attachment_base64_bytes` | TOML | Owner Start. Budgets for retained data, not saved state or total process memory |
| S `io.file_prepare_timeout_ms` | TOML | Owner Start. Timers and collection budgets use loaded policy |
| S `io.shell_write_timeout_ms` | TOML | Owner Start. Timers and collection budgets use loaded policy |
| S `io.term_grace_ms` | TOML | Owner Start. Timers and collection budgets use loaded policy |
| S `io.drain_timeout_ms` | TOML | Owner Start. Timers and collection budgets use loaded policy |
| S `io.self_reply_grace_ms` | TOML | Owner Start. Timers and collection budgets use loaded policy |
| S `io.shutdown_grace_ms` | TOML | Owner Start. Timers and collection budgets use loaded policy |
| S `io.output_buffer_bytes` | TOML | Owner Start. Timers and collection budgets use loaded policy |
| S `io.output_batch_bytes` | TOML | Owner Start. Timers and collection budgets use loaded policy |
| S `io.output_batch_ms` | TOML | Owner Start. Timers and collection budgets use loaded policy |
| S `workers.attachment` | TOML | Owner Start. Worker pools are built from loaded counts |
| S `workers.control_file` | TOML | Owner Start. Worker pools are built from loaded counts |
| S `indexing.auto_history` | TOML | Owner Start. Owner index scheduler uses loaded policy; manual index commands do not edit it |
| S `indexing.auto_kinds` | TOML | Owner Start. Owner index scheduler uses loaded policy; manual index commands do not edit it |
| S `indexing.concurrency` | TOML | Owner Start. Owner index scheduler uses loaded policy; manual index commands do not edit it |
| S `indexing.split_chars` | TOML | Owner Start. Owner index scheduler uses loaded policy; manual index commands do not edit it |
| S `indexing.retries` | TOML | Owner Start. Owner index scheduler uses loaded policy; manual index commands do not edit it |
| S `indexing.common_failure_pause_count` | TOML | Owner Start. Owner index scheduler uses loaded policy; manual index commands do not edit it |
| S `indexing.retry_delays_ms` | TOML | Owner Start. Owner index scheduler uses loaded policy; manual index commands do not edit it |
| S `ui.language` | TOML | TUI Start. TUI uses launch inputs; no in-place update of a running TUI |
| S `ui.max_fps` | TOML | TUI Start. TUI uses launch inputs; no in-place update of a running TUI |
| S `ui.live_work_rows` | TOML | TUI Start. TUI uses launch inputs; no in-place update of a running TUI |
| S `ui.held_input_rows` | TOML | TUI Start. TUI uses launch inputs; no in-place update of a running TUI |
| S `ui.awaiting_human_rows` | TOML | TUI Start. TUI uses launch inputs; no in-place update of a running TUI |
| S `ui.paste_fold_chars` | TOML | TUI Start. TUI uses launch inputs; no in-place update of a running TUI |
| S `ui.paste_fold_lines` | TOML | TUI Start. TUI uses launch inputs; no in-place update of a running TUI |
| S `ui.send_key` | TOML | TUI Start. TUI uses launch inputs; no in-place update of a running TUI |
| S `ui.newline_keys` | TOML | TUI Start. TUI uses launch inputs; no in-place update of a running TUI |
| S `ui.copy_backend` | TOML | TUI Start. TUI uses launch inputs; no in-place update of a running TUI |
| S `ui.palette` | TOML | TUI Start. TUI uses launch inputs; no in-place update of a running TUI |
| S `ui.bell` | TOML | TUI Start. TUI uses launch inputs; no in-place update of a running TUI |
| S `ui.program_status` | TOML | TUI Start. TUI uses launch inputs; no in-place update of a running TUI |
| S `ui.motion` | TOML | TUI Start. TUI uses launch inputs; no in-place update of a running TUI |
| S `logging.file_bytes` | TOML | Owner Start. Log writer uses startup rotation policy |
| S `logging.files` | TOML | Owner Start. Log writer uses startup rotation policy |
| S `compaction.auto_at_tokens` | TOML | Owner Start. Global fallback retained at startup unlike per-connection and per-Thread settings |
| S `compaction.summary_max_chars` | TOML | Owner Start. Global fallback retained at startup unlike per-connection and per-Thread settings |
| S `recovery.auto_retry_usage_limit` | TOML | Owner Start. Owner uses loaded recovery policy, distinct from per-Run transport retries |
| D01 `[[docs.sources]]` name/path | TOML hand edit; standalone `docs source add/update/remove`; selected owner `docs.source.add/remove` hash-checked, no IPC update | Standalone Docs reads file on next invocation; owner registry list reads the selected file. Disk-backed registry, not adopted as conversation config and not RAG registration |
| T01 Thread creation / fork / rewind | Conversation DB; `thread create/fork/rewind` | At commit; root takes live defaults, descendants copy settings on creation, not by continuous inheritance; rewind keeps original settings |
| T02 Thread title | DB; `thread set --title` | Committed readback now; empty clears explicit title, uses derived display |
| T03 Thread connection | DB; `thread set --connection` | Selection saved now, next safe request boundary; does not edit definition or replace a Run's captured generation |
| T04 Thread model | DB; `thread set --model` | Next safe request boundary; reasoning epoch advances; not new-root default |
| T05 Thread effort | DB; `thread set --effort` | Next safe request boundary; empty clears, no resurrection of prior model reasoning |
| T06 Thread cwd | DB; `thread set --cwd` | Saved now, future work uses it at the safe boundary; no AGENTS rediscovery or change to existing shell cwd |
| T07 Thread AGENTS reference | DB; `thread create/set/fork --agents`, validated against effective cwd | Next fresh Turn reads referenced file; retry of prepared Turn retains snapshot; unlike F04 this is one Thread reference |
| T08 Thread `max_tokens` | DB; `thread set --max-tokens` | Future conversation request replaces connection limit; clear inherits it |
| T09 Thread proactive threshold | DB; `thread set --auto-compact-at` | Next request-boundary check; zero disables, empty inherits connection then startup fallback |
| T10 Thread compaction target | DB; `thread set --auto-compact-target-percent` | Next applicable compaction boundary, not an edit of connection policy |
| T11 Thread summary size | DB; `thread set --summary-max-chars` | Next applicable compaction boundary, not the global limit |
| T12 Thread spill | DB; `thread set --spill` | Next automatic decision; null override inherits connection then built-in |
| T13 Parent | DB; `thread set --parent-thread` | At commit; reparent does not copy settings |
| T14 Tags | DB; `thread tag --add/--remove` | At commit, list/filter changes; no effect on future request settings |
| T15 Archive | DB; `thread archive/unarchive` | At commit, default list changes; history and receiving remain |
| T16 Deletion | DB; `thread delete` (preview is read-only) | Accepted deletion changes visibility; collection is separate; live/stopping work and pending duties have admission rules |
| R01 Schedules | DB; `schedule add/set/enable/disable/remove` | Saved now; future eligible occurrence uses policy; current execution is not rewritten, and passed disabled one-shot cannot be resumed |
| R02 Service definitions | Same schedule storage; `service add/set/start/stop/remove` | Named Thread resource saved now; process start/stop separate from definition receipt; current port/token are live endpoint facts, not reusable config |
| R03 Context commands | DB; `context add/set/remove` | Next newly prepared conversation request tail; provider retry reuses prepared tail. Thread scoped, not inherited; unlike instructions, not a fresh-Turn snapshot |
| R04 Artifact registration/version | DB; `artifact add/update` | Latest metadata changes at commit; update appends version, does not edit URI target bytes |
| R05 Attachment registration and selection | DB; `attachment add/remove/reload` and accepted input | Selection commits now; next preparation/adoption determines what is actually sent. Saved delivery evidence is not changed by selection |
| R06 Messages and reply duties | DB receipts and History; `message send/ask/reply/cancel` and reply-duty disposition | Acceptance/duty transition committed now; queue/admission decides when recipient/model sees input. An accepted send is not necessarily applied to a Turn |
| R07 Drafts and submitted snapshots | DB; `draft.save`, `draft.submit` and owner retention | Save/submit at commit; deferred admission/delivery separate; saved identity may survive body collection |
| R08 Selected history path and replacements | DB; accepted Turns append; `compact` adopts summaries/spills; `thread rewind` cuts the selected path and preserves the former path in a child | At successful commit, subsequent model requests use the changed path; this does not reclaim originals or rewrite historical provider requests |
| R08a Hold on replaced originals | DB; `thread prune --before NODE` (preview is read-only) | At commit, releases that Thread's hold and signals history GC; it does not rewrite the active path or delete bytes itself |
| R08b Collection of eligible originals | DB; owner history GC or explicit `storage collect --category history` | On collection, eligible originals are tombstoned and their pages freed for reuse; other live holds/pins can keep them. Does not change the active path or shrink the DB file |
| R09 Run/Turn and ordinary shell state | DB plus owner processes; run stop/restart, Turn interruption and shell actions | Accepted control is not exit; observed execution/Turn completion is separate; raw chunks have retention independent of saved conversation |
| R10 History index | Conversation DB; automatic worker, `index backfill/rebuild/retry/shrink/remove` | Search coverage changes as jobs commit or active space switches, not on command acceptance; configuration policy is S, index state is not |
| R11 Quota and operation receipts | Conversation DB; owner mutations/SQLite triggers and retention; no counter setter | Counters update with charged writes, receipts expose saved acceptance/terminal outcomes; change limits in S, reclaim via supported storage controls |
| X01 Credential value | Owner `credentials.toml` beside selected config; `credentials set/clear`, secret supplied on stdin | Next request (explicit owner update), subject to env precedence; guide documents restart for hand edits. Request-time value differs from Connection's generation-pinned variable/header definition |
| X02 Credential/process environment | Environment supplied by launcher/user | Request reads its own process environment; editing a parent shell cannot change a running owner's environment. Not a TOML field value |
| X03 Selected AGENTS and common instruction file bytes | User's filesystem; normal file edits, not `thread set` / `config set` | Reread at next fresh Turn; prepared Turn keeps captured copy; missing common file skipped, bad selected AGENTS can refuse preparation |
| X04 Registered Docs folder contents | User's filesystem; edit Markdown files outside Shellboy | Next standalone browse/search reads files; bundled guides change with binary; `docs index` is explicit export/index, not a watch |
| X05 Artifact URI contents and external attachments | External provider/filesystem; edit outside Core | URI registration is metadata, not contents; file preparation/reload and adoption determine observable attachment state, not config |
| X06 Standalone knowledge source registry and excludes | `rag.db`; `rag init`, `rag source add/remove` | Registry readback after write; no history DB modification. Changing excludes is not itself synchronization |
| X07 Extracted knowledge text/vectors | `rag.db`; `rag index` or `docs index` | Search reads saved revisions as indexing commits; external edits need indexing, failures may leave stale results; source removal does not delete originals |
| X08 Managed copied image/file bytes | Core-managed filesystem with DB lifecycle metadata; paste or `draft.image`, owner collection | Publication/registration saves managed bytes; later preparation references them; GC respects pins and retention. Not the external original |
| X09 In-memory caches and pins | Core/TUI memory plus owner runtime pins where needed; reads, navigation, admission, eviction | Usable while retained; neither setting a cache budget nor eviction deletes saved history; not authoritative user storage |
| X10 TUI resume anchor / follow-tail | Owner DB `view_state`, written by TUI through `draft.save` with view state | Reopen uses last saved view; distinct from unsaved in-memory viewport and from TUI startup preferences |
| X11 Studio Guide preference | Studio config dir `guide-preference.json`; bridge `GET/POST /guide-preference` | Saved opt-out read by bridge/UI registration; absent means enabled. Not a Core config field and not the instruction pointer |
| X12 Studio Guide pointer | Studio-owned file, separately registered as Core `extra_instructions` where supported | Bridge reconciliation uses public hash-checked config API, then F04/X03 rules apply; preference off is not removal of an existing pointer |
| X13 Studio browser preferences | Browser local storage `shellboy-studio.prefs`; changed through Studio UI | Client reads on app load and applies edits locally; distinct from the bridge-owned Guide opt-out. [Browser store](https://github.com/tya5/shellboy-studio/blob/476be3abe7dd64651bccf334eb78e25d5c984bc1/web/app/main.ts) |
| X14 Diagnostics and exported files | Diagnostic logs under selected data directory and explicit export destinations | Writer/app action creates output; retention/export policy is separate; neither is canonical settings or a resource edit |

Resource evidence: [CLI operations](https://github.com/tya5/shellboy/blob/c9e7e8a8827d72a490bf60f7680a51f40bfd589e/docs/guides/cli-reference.md), [owner schema and counter triggers](https://github.com/tya5/shellboy/blob/c9e7e8a8827d72a490bf60f7680a51f40bfd589e/src/storage/current.sql), [compose/view persistence](https://github.com/tya5/shellboy/blob/c9e7e8a8827d72a490bf60f7680a51f40bfd589e/src/control/db/compose.rs), [Docs registry](https://github.com/tya5/shellboy/blob/c9e7e8a8827d72a490bf60f7680a51f40bfd589e/docs/guides/docs.md), [standalone RAG](https://github.com/tya5/shellboy/blob/c9e7e8a8827d72a490bf60f7680a51f40bfd589e/docs/guides/rag.md), [Studio Guide preference and registration](https://github.com/tya5/shellboy-studio/blob/476be3abe7dd64651bccf334eb78e25d5c984bc1/src/guide_preference.rs). The notable inconsistencies are the mixed apply rules behind one TOML editor; a connection name whose timing depends on embedding use; Docs registrations and RAG registrations sharing folder-like concepts but not stores or adoption; and startup TUI preferences versus Studio's live bridge preference and DB-backed Thread view state. No watcher or automatic migration is implied.
