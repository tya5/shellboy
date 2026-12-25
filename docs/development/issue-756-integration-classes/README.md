Classification of the six most expensive integration modules (reading only; nothing was run, no code changed). Seconds come from the artifacts of CI run 51716001425 (main `fa40c5102`, the landing batch after #753 step 1); all `file:line` references are at `fa40c5102`. Every per-test row is in the table below; the long form of each module (what the test proves, what it needs, its real-time waits, the lower test that proves the same) is in `docs/development/issue-756-integration-classes/<module>.md` on branch `design/core-756-integration-classes`.

Method: every test of the six files was read, its owner starts and real processes were counted, and each "a lower test proves the same" claim names the lower test (file:line). Groups are the ones of this Issue: 1 storage / crash / reopen / real process, 2 joint through the real owner, 2-merge = group 2 whose owner could be shared with another test, 3 pure decision with its own function, 4 duplicate.

## 1. Modules (test seconds in the integration shard; share = module seconds / sum of the shard's integration test seconds)

| module | tests | macOS s (share) | Linux s (share) | Windows s (share) | group 1 | group 2 | 2-merge | group 3 | group 4 | #754 |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| runtime_features | 56 | 273.8 (8.3%) | 277.3 (8.5%) | 268.6 (8.4%) | 11 | 33 | 7 | 4 | 1 | 0 |
| response_retries | 43 | 219.9 (6.7%) | 221.2 (6.8%) | 252.8 (7.9%) | 3 | 18 | 16 | 3 | 3 | 0 |
| attachment_provenance | 19 | 222.8 (6.8%) | 171.9 (5.3%) | 184.1 (5.7%) | 5 | 4 | 6 | 1 | 1 | 2 (106.6 / 74.1 / 75.3 s) |
| exec_client | 36 | 167.5 (5.1%) | 168.0 (5.2%) | 169.8 (5.3%) | 4 | 6 | 24 | 0 | 1 | 0 |
| runtime (unix only) | 27 | 145.5 (4.4%) | 185.8 (5.7%) | 0 | 7 | 20 | 0 | 0 | 0 | 0 |
| index | 68 | 150.8 (4.6%) | 124.5 (3.8%) | 135.7 (4.2%) | 12 | 39 | 0 | 14 | 3 | 0 |
| **six modules** | 249 | **1180.3 (35.9%)** | **1148.7 (35.3%)** | **1011.0 (31.5%)** | 42 | 120 | 53 | 22 | 9 | 2 |

(Shard totals: 3286.6 / 3251.0 / 3207.8 s. Test seconds are wall times of tests that run 3 to 4 at a time, so a "saved second" below is a second of thread time, not of shard wall time. The exec_client fixture self-test (0 s, no group) is in the test count only; two tests of attachment_provenance are #754 and are left alone.)

## 2. What the seconds are made of (the same in all six modules)

- **Real-time waits are not the cost.** No test in `runtime_features`, `attachment_provenance` or `exec_client` sleeps. Everything waits on events behind a 60 s watchdog, and the replies of the fake provider are held by the test, so the provider is instant. The deliberate real waits are few and listed here: `response_retries` about 4.9 s per OS (4 tests wait a real 1 s: `connection_cooldown_revalidates…` on `Retry-After: 1`, `unknown_429_keeps_retry_policy…` because the fixture passes cap 60_000 and the 429 gate floor is then 1 s, `short_explicit_usage_limit…`, `server_retry_after_is_honored…`; `stalled_empty_or_partial…` waits 3 x 300 ms on a real idle deadline), `index` 2 s (`stalled_embeddings…`, two real 1 s HTTP deadlines), `runtime` (`stalled_stream…` a real 1000 ms idle deadline), the Ctrl+C tests of `exec_client` (the 250 ms `self_reply_grace_ms` before a RunStop, one real 300 ms timeout). Controlled clocks that already exist: `response_retry_max_delay_ms` (10 ms in most tests), tokio paused time (`start_paused` in `successful_connection_probe…`, pause/advance in `explicit_usage_limit…`, `chat_timeout…`, `chat_follow…`). Four of the five `response_retries` waits can go with test-side edits only (see step 3).
- **The cost is the number of owners (or fixtures) and the real processes.** 36 owner starts in `attachment_provenance`, 61 in `response_retries`; each test builds its own `DataOwner` (config load, lock, diagnostics writer, real SQLite file, loopback proxy) and many also run a real `shell` child. How much one owner start+stop costs cannot be told from the code. I only have upper bounds from the cheapest test that does one owner lifecycle: 0.8 / 1.8 / 2.1 s (runtime_features), 2.0 / 2.2 / 2.6 (attachment_provenance), 2.1 / 2.7 / 2.2 (exec_client), 1.8 / 3.6 / - (runtime), 1.0 / 2.2 / 2.4 (response_retries), 0.3 / 0.5 / 0.3 (index fixture, no owner). Every "owner merge" figure below is that bound times the owners removed; it is not a measurement and may be much smaller. Whole-test deletes and move-downs are exact (the test's own seconds).
- **Few duplicates.** 9 of 249 tests are group 4 (duplicates). Most of the module is group 2: the test is the only proof of a Driver or owner decision that has no direct function to call.

## 3. Proposal, ordered by saved seconds (macOS / Linux / Windows). "Saved" = the seconds of the tests removed or moved; owner merges are upper bounds

### Step 1: delete or move down whole tests (exact seconds, about 77 s macOS = 2.3% of a shard's thread time)

| # | test (module) | action | saved s | the test that still proves the outcome |
|--:|---|---|---|---|
| 1 | `content_filter_recovery_readback_and_real_ui_are_bilingual_and_keep_unknowns` (runtime_features) | move down: language x width rendering is lower; fold the saved-hint readback and the IPC projection (verdicts true/false) into `content_filter_terminal_preserves_facts_without_automatic_retry` (already loops both streaming modes) | up to 16.7 / 16.9 / 15.5 (floor 8.4 = 2 of its 4 owners; the cost of the added assertions is not knowable) | `crates/shellboy-tui/src/ui/presentation/i18n_tests.rs:780`, `src/presentation/content_filter.rs:48` and `:88`, and `tests/runtime_features.rs:5785` |
| 2 | `proactive_threshold_does_not_fire_below_threshold_or_when_disabled` (runtime_features) | move down: the decision is one inline condition in `preflight` (`src/control/driver/proactive.rs:127-131`); name it as a function in the same module (no visibility change) and test it next to the existing `spill_route` tests (`:16`, `:23`) | 15.2 / 13.6 / 15.2 (3 owners x 3 turns for one comparison) | `thread_auto_compact_override_replaces_the_connection_threshold_for_that_thread` (`tests/runtime_features.rs:4640`) and `proactive_threshold_compacts_once_at_the_next_boundary` (`:4448`); the "log holds no conversation text" assertion moves into `:4640` |
| 3 | `schema49_migrated_legacy_summary_reopens_as_user_before_newer_user_in_outbound_input` (attachment_provenance) | delete, after one order assertion is added to `schema47_owner_startup_processes_first_message_and_keeps_another_thread_working` (conditional: no single test asserts the order for a migrated row today) | 8.9 / 7.2 / 8.3 | `src/storage/migrate.rs:1706` (conversion), `tests/attachment_provenance.rs:2325` (old DB through an owner), `:1581-1600` (order for a current summary) |
| 4 | `retry_budget_is_exact_and_zero_disables_retries` (response_retries) | delete as duplicate | 7.7 / 6.9 / 7.9 | `untyped_terminal_sse_uses_the_same_budget_including_zero_and_exhaustion` (`tests/response_retries.rs:1902`, same limits 0 and 2, same request counts, same `recovery_wait`), `:158-162` (HTTP 503 exhaustion with limit 2), `src/control/driver/retry.rs:376` (`RetryBudget::delay`, limit 8 and 0). Judgement call: limit 0 over plain HTTP 503 is then proved only through the SSE path |
| 5 | `proactive_summary_failure_stale_report_is_no_target` (runtime_features) | delete as duplicate | 5.9 / 5.7 / 5.3 | `tests/runtime_features.rs:5027` (failed attempt + closed slot), `src/control/driver/proactive/fault_tests.rs:2351` (stale report -> no_target, #A not poisoned), `src/compaction/usage.rs:137` (unknown usage) |
| 6 | `server_retry_after_is_honored_independently_of_short_exponential_cap` (response_retries) | delete as duplicate (also removes a real 1 s wait) | 5.1 / 4.0 / 4.8 | `src/control/driver/retry.rs:460` and `:446` (cap rule), `tests/response_retries.rs:1939` and `:279` (saved delay) |
| 7 | `repeated_identical_unknown_provider_or_protocol_failures…` (index) | drop the `protocol=false` iteration | up to 5.3 / 4.4 / 4.8 (about half by symmetry, not measured) | `tests/index.rs:2016`, `:2849`, `:234`; the `protocol=true` iteration keeps the recovery |
| 8 | `request_replacement_never_resends_on_policy_stops` (attachment_provenance; not a #754 test) | drop the `MessagesPolicy` case, add a direct test of the pure `classify` (`src/model/dialect/request_rejection.rs:10`, none today) | about 4.3 / 3.3 / 3.7 (one case of four at the mean share; not separable) | `tests/anthropic_messages.rs:304`; the `ResponsesFiltered`, `ResponsesPolicy` and `ChatPolicy` cases stay |
| 9 | `default_retry_budget_survives_seven_explicit_proxy_failures` (response_retries) | delete as duplicate | 4.3 / 4.5 / 6.2 | `tests/config.rs:509-514` (default 8), `tests/response_retries.rs:1902` and `:109`, `retry.rs:376` |
| 10 | `run_end_returns_assigned_runs_last_end_message` (exec_client) | delete as duplicate | 4.2 / 3.7 / 2.9 | `tests/exec_client.rs:1051` `run_end_selects_last_turn_after_processing_turn` (same `answer()` path and outcome) |
| 11 | `unreadable_working_instructions_recover_without_an_outbound_header` (runtime_features) | move the permission-denied case down to the instruction loader test | 3.5 / 2.8 / - | `tests/runtime_features.rs:641` (owner outcome of an unreadable AGENTS.md) + the loader case |
| 12 | four tests of index: `configured_auto_kinds_choose_what_is_registered` (2.3), `three_exhausted_common_failures_pause_other_jobs…` (1.9, judgement: its headline is a counter migration), `auth_pauses_immediately…` (0.3), two move-downs (0.6) | delete / move down | 5.1 / 5.0 / 5.1 | `tests/index.rs:3611`, `:3759`, `tests/config.rs:1091` (`auto_includes`); `src/index/worker_cleanup_tests.rs:44`; `tests/index.rs:1881` and `tests/index/pause.rs:19`; `tests/index.rs:1968`, `:2849` |

Step 1 total: about 77 / 70 / 71 s of thread time (rows 1-6, 9-12 at their full seconds), up to 86 / 78 / 80 s with rows 7 and 8 (unmeasured halves). Row 2 is the only one that needs a (pure-function) code edit; all others are test edits.

### Step 2: merge owners (upper bounds, not measurements; failure of one merged body hides the later ones of its pool, and merged tests are coupled to one proxy inbox)

| module | what shares one owner | owners removed | at most (mac / Linux / Win) |
|---|---|--:|---|
| exec_client | Pool B (`one_corrective…`, `recovery_wait…`, `empty_end_message…`, `native_stdout…`, `validated_numeric…`), E1 (4 run-end/reply tests), E2 (3 reply-duty tests), F1 (3 Ctrl+C chat tests), F3 (2 run-end chat tests, dropping the duplicate turn-end 400 half), E3, F2, F4, F5, G | 18 | 37.8 / 48.6 / 39.6 |
| runtime | Pool A (6 tests with the plain config), Pool B (6 IPC + real `shellboy` CLI tests, `cold_history…` last), the loops of `expected_reply_terminal_and_cancel_outcomes…` and `explicit_foreground_wait…` | 13 | 23.4 / 46.8 / - |
| response_retries | Pool B (11 tests, 17 owners -> 1), `stalled_empty_or_partial…` (3 -> 1), `output_limit_stop…`, the two ceiling tests, the two terminal-SSE tests; the 429 half of `disabled_automatic…` moves down to `src/model/request_path.rs:249` / `retry.rs:640` | 22 | tight 22.0 / 48.4 / 52.8; loose 74.6 / 77.2 / 86.5 |
| attachment_provenance | the five `issue_158_*` / `unavailable_new_attachment_…` tests (6 -> 1); the two iterations of `corrupt_attachment_source_or_duplicate_reference…` | 6 | 12.0 / 13.2 / 15.6 |
| runtime_features | Pool A (6 tests), `working_instruction_header…` (2 Threads, 1 owner) | 6 | 4.8 / 10.8 / 12.6 |
| index | five small guests into existing tests (fixture only) | 5 | 1.5 / 2.5 / 1.5 |

Every merged test keeps its own assertions; owner-wide queries (`count`, `senders()`) must be scoped to the Thread (test-side edit). Sum of the bounds: about 100 s (tight) to 155 s (loose) of macOS thread time; they are not additive in wall time. Because the bound per owner is unmeasured, do one module first (suggest `exec_client`, 18 owners, nothing else in it moves) and read its before/after seconds from the next batch before doing the others.

### Step 3: real waits (test-side only, no product change)

- `connection_cooldown_revalidates_model_before_second_thread_sends` (1 s): use the `start_paused` + `advance` pattern of `tests/response_retries.rs:1563`; do not shorten the Retry-After (a short cooldown would race the `ThreadSet`).
- `unknown_429_keeps_retry_policy_without_inferred_usage_limit` (1 s): pass cap 10 instead of 60_000 (the setting most tests use).
- `short_explicit_usage_limit_keeps_the_normal_retry_schedule` (1 s): needs cap 60_000, so only the paused-clock pattern removes it.
- `stalled_embeddings_retry_then_pause_and_manual_retry_restores_pending_work` (index, 2 s): the timer is `tokio::time::sleep_until` and a paused-clock + loopback precedent exists (`src/model/http/clients/tests.rs:607`); whether paused time is safe with the DbWorker thread in the loop cannot be told from the code and would have to be tried.
- Not proposed: the 300 ms idle deadline of `stalled_empty_or_partial…` and the 1000 ms one of `stalled_stream…` in `runtime` (real loopback I/O; the deadline logic already has a controlled clock at `src/model/http/deadline.rs:556`/`:581`), the 250 ms RunStop grace of the Ctrl+C tests (a product wait, no test sets it).

## 4. Kept on purpose

- Group 1 (42 tests, about 164 s macOS): real processes, locks, kills, restarts, reopen, GC. No lower test can show them. Example: `headless_background_parent_stop_preserves_containment_and_saved_shutdown_without_reexecution` (9.2 s).
- Group 2 without a duplicate: the only proof of a Driver or owner decision that is inline in async code (budget reset call site, ceiling, trim activation, usage-limit blocking, strict append, all `proactive_*` end-to-end tests). The nearest lower tests prove only part of the outcome, so deleting them would delete the last proof.
- `startup_maintenance…` (runtime, 13.3 s macOS): the only proof of paging over 128 rows. 128 is a product constant; it is not made variable and the test is kept.
- Group 3 in `index` (14 tests, 21.0 s): the decisions are inline (streak reset, retry jitter, `selected_kinds`, `kinds_not_auto_indexed`, full-rebuild guard) and have no direct test, so moving them down first needs a named function; not proposed here.
- The two #754 tests of `attachment_provenance` (106.6 s macOS, 55% of its module) are not touched.

## 5. Not built / not proposed

No fake database, no in-memory stand-in, no product constant made variable, no visibility change only for a test, no new setting, no shared setup (#753), no change to the tests listed in #754. Row 2 of step 1 names an existing inline condition as a function in its own module; it is the only code edit and it changes no visibility.

## 6. Also found (not part of the proposal)

- `successful_tool_groups_reset_consecutive_budget_but_context_overflow_does_not` (`tests/response_retries.rs:109`) has "context_overflow" in its name but never sends an overflow reply; either the name or the missing half is wrong.
- `second_eligible_failure_reduces_but_first_retry_is_unchanged` (`tests/response_retries.rs:455`) sets a real 500 ms header/idle deadline that is never meant to fire; on a loaded runner it could (the 5000 ms of its siblings removes that exposure).
- `chat_second_ctrl_c_during_follow…` (`tests/exec_client.rs:2741`) asserts only `code == 0 || code == 4`, and its fixture comment about a "short pause" does not match the code.
- The CI per-test seconds cannot split owner start from test body; if step 2 is done, adding a per-phase timing to the test fixture would be a separate Issue.

## 7. Per-test table (all 249 tests; ordered by macOS seconds inside each module; "grp" 2m = 2-merge)

#### runtime_features

| mac s | Linux s | Win s | test | grp | proposal |
|--:|--:|--:|---|---|---|
| 16.7 | 16.9 | 15.5 | content_filter_recovery_readback_and_real_ui_are_bilingual_and_keep_unknowns | 2 | move down — merge: the language x width rendering is already proved by… |
| 15.2 | 13.6 | 15.2 | proactive_threshold_does_not_fire_below_threshold_or_when_disabled | 3 | move down — the decision is the inline condition attempt_consumed //… |
| 9.2 | 10.7 | 17.7 | headless_background_parent_stop_preserves_containment_and_saved_shutdown_without_reexecution | 1 | keep — real processes, lock, kill; no lower test can show it) |
| 8.4 | 7.9 | 9.3 | proactive_provider_500_retries_for_a_new_active_range | 2 | keep — fault_tests.rs:2205 proves new-range-new-Summary only for the… |
| 8.0 | 6.1 | 7.8 | turn_requests_strictly_append_and_mid_turn_changes_are_appended | 2 | keep — no lower test of strict append found: grep 'strict' in src/tests… |
| 7.8 | 5.2 | 5.7 | working_instruction_header_preserves_empty_and_original_snapshots | 2-merge | merge owners — header-line and body-bytes (incl. body "") are already asserted… |
| 7.6 | 8.7 | 7.0 | proactive_first_known_a_at_target_spills_closed_groups_only | 2 | keep — route choice is pure spill_route, proactive.rs:313, tested at… |
| 7.4 | 6.9 | 4.9 | proactive_retries_when_a_new_older_turn_becomes_eligible | 2 | keep — fault_tests.rs:2205 proves the same for the ACTIVE phase slot; the… |
| 7.2 | 6.1 | 5.4 | proactive_shallow_summary_does_not_continue_below_threshold | 2 | keep |
| 7.1 | 6.8 | 7.6 | proactive_next_closed_summary_resummarizes_prior_summary_with_new_older_turn | 2 | keep — no lower test of re-summarizing a prior summary found) |
| 7.1 | 7.7 | 8.2 | proactive_resumes_when_an_older_complete_tool_group_becomes_reducible | 2 | keep — race-tolerant by design; no lower test of the open-loop prefix rule… |
| 6.9 | 5.9 | 5.6 | proactive_spill_only_without_closed_candidates_leaves_current_turn | 2 | keep — Thread-delete cleanup of compact.* keys not proved elsewhere) |
| 6.6 | 6.0 | 6.5 | content_filter_terminal_preserves_facts_without_automatic_retry | 2 | keep — receives the readback/IPC assertions of the 4-owner test above) |
| 6.5 | 5.7 | 6.6 | stopping_recovery_cancels_an_inflight_manual_summary_without_adopting_it | 2 | keep — no lower test of manual-summary cancel by Run stop found) |
| 6.2 | 7.1 | 6.0 | proactive_attempt_runs_one_summary_operation_and_keeps_its_usage | 2 | keep — summary_usage assertions repeat src/compaction/usage.rs:137, but… |
| 6.1 | 6.3 | - | shell_created_agents_waits_for_next_turn_and_survives_a_new_startup_cwd | 1 | keep — restart + real shell; reopen is group 1) |
| 6.0 | 5.6 | 5.0 | explicit_agents_changes_wait_for_new_turn_and_retry_keeps_snapshot | 2 | keep — snapshot semantics at loader level: tests/instructions.rs:4; owner… |
| 6.0 | 5.5 | 7.3 | required_description_schema_keeps_missing_and_empty_model_output_executable | 2 | keep — schema/execution joint; no lower test found by grep… |
| 5.9 | 5.7 | 5.3 | proactive_summary_failure_stale_report_is_no_target | 4 | delete as duplicate — a) failed attempt, closed failure slot, Turn continues:… |
| 5.6 | 4.8 | 5.2 | reopened_provider_history_replays_without_item_ids_after_explicit_http_recovery | 1 | keep — id stripping itself is proved at tests/replay_cache.rs:469… |
| 5.4 | 5.1 | 5.5 | responses_session_header_uses_stable_thread_uuid_and_distinct_child_and_fork_ids | 2-merge | merge owners — with the other thread-scoped tests (pool A below); header per… |
| 5.3 | 4.9 | 3.6 | proactive_threshold_compacts_once_at_the_next_boundary | 2 | keep |
| 5.3 | 4.7 | - | shell_projection_preserves_saved_result_and_public_readback_across_turns | 2 | keep — no other test compares replay output with the saved shell result… |
| 5.2 | 5.4 | 6.5 | thread_auto_compact_override_replaces_the_connection_threshold_for_that_thread | 2 | keep — decision values proved at tests/control_db.rs:3593 and… |
| 5.1 | 6.7 | 8.0 | both_overflow_retries_preserve_call_groups_and_never_execute_saved_tools_twice | 2 | keep — src/control/driver/overflow_tests.rs:24/:82 cover progress rules… |
| 5.0 | 5.3 | 3.5 | proactive_large_protected_turn_is_a_local_no_target_attempt | 2 | keep |
| 4.6 | 4.5 | 3.1 | model_a_b_a_never_revives_prior_reasoning_but_preserves_canonical_dag | 2 | keep — replay rule proved at tests/replay_cache.rs:368; epoch bump at… |
| 4.5 | 4.4 | 5.1 | draft_references_and_first_message_commit_together_and_changed_missing_files_never_reuse_stale_data | 2 | keep — also tests/attachment_provenance.rs, tests/attachments.rs mention… |
| 4.4 | 5.2 | 6.1 | automatic_nonshrinking_summary_enters_recovery_without_adoption_or_resend | 2 | keep |
| 4.4 | 4.6 | 5.2 | sender_label_reaches_the_request_only_when_present_and_not_human | 3 | keep — decision is the pure render at src/control/replay/admission.rs:55… |
| 4.3 | 4.7 | 5.3 | auto_compact_override_changed_in_flight_applies_at_next_boundary | 2 | keep |
| 4.3 | 5.0 | 3.4 | compact_list_records_the_summary_parameters_in_effect | 2 | keep — summary_usage assertion also made in the two neighbours; metrics… |
| 4.1 | 4.5 | 5.2 | mid_turn_omission_reemits_the_current_context_once | 2 | keep |
| 3.9 | 3.9 | 4.2 | context_observations_wait_for_a_request_boundary_and_survive_failed_http | 2 | keep |
| 3.9 | 3.8 | 5.0 | description_raw_arguments_survive_adoption_and_next_model_request_byte_exact | 2 | keep — no lower byte-exact test found by grep RAW_DESCRIPTION) |
| 3.8 | 3.9 | 4.4 | editing_first_request_forks_an_empty_prefix_and_accepts_once_with_new_settings | 2 | keep |
| 3.5 | 3.5 | 3.8 | actual_unicode_request_input_characters_are_saved_before_http_and_retained_with_usage | 2-merge | merge owners — pool A) |
| 3.5 | 2.8 | - | unreadable_working_instructions_recover_without_an_outbound_header | 3 | move down — loader decision InstructionLoader::prepare… |
| 3.4 | 3.6 | 4.0 | edited_request_refuses_active_run_without_stopping_it | 2-merge | merge owners — pool A) |
| 3.4 | 5.1 | - | explicit_summary_boundary_waits_after_foreground_and_not_for_background_completion | 2 | keep |
| 3.4 | 3.2 | 3.5 | thread_get_reports_uncertain_context_for_a_large_saved_thread | 1 | keep — storage query; lower bounded-read tests at… |
| 3.3 | 2.8 | 2.3 | overflow_without_any_target_in_an_open_tool_loop_recovers_without_resend | 2 | keep |
| 3.1 | 3.0 | 2.6 | thread_list_count_only_counts_a_provider_admitted_child | 2-merge | merge owners — pool A); count_only + archive filters are proved at… |
| 2.9 | 3.5 | 1.1 | preparation_failure_preserves_accepted_message_and_retry_reuses_its_turn | 2 | keep |
| 2.8 | 3.2 | 5.0 | headless_stop_and_reopen_preserve_a_saved_tool_effect | 1 | keep — real process kill/restart) |
| 2.5 | 4.7 | 4.1 | issue_271_spill_shortfall_waits_until_threshold_recrossing | 2 | keep |
| 2.3 | 3.5 | 2.9 | failed_response_usage_is_saved_without_provider_appendices_or_audit_loss | 2-merge | merge owners — pool A) |
| 2.1 | 3.1 | 1.8 | manual_compact_accepts_during_http_wait_and_adopts_without_starting_an_extra_turn | 2 | keep |
| 1.6 | 2.3 | 2.7 | headless_cli_discovers_recovery_wait_retries_and_stops_without_automatic_post | 1 | keep |
| 1.4 | 2.0 | 2.3 | headless_native_startup_kills_keep_committed_facts | 1 | keep — process kill at startup cut) |
| 1.1 | 1.3 | 2.2 | owner_restart_runs_one_overdue_conditional_cli_message_then_advances | 1 | keep |
| 0.9 | 1.5 | 1.4 | history_observation_reports_only_ended_turns_in_its_cut | 3 | keep — decision is ended_turn_ids,… |
| 0.8 | 0.6 | 0.9 | headless_shutdown_final_output_loss_is_not_success | 1 | keep |
| 0.8 | 1.8 | 2.1 | invalid_second_tool_does_not_prevent_valid_call_and_each_receives_a_result | 2-merge | merge owners — pool A); its 0.8 s macOS total bounds one owner start+stop |
| 0.0 | 0.0 | 0.0 | headless_native_cutpoint_helper | 1 | keep — required by the test above) |
| 0.0 | 0.0 | 0.0 | headless_shutdown_requires_explicit_directory | 1 | keep — 0.0 s) |

#### response_retries

| mac s | Linux s | Win s | test | grp | proposal |
|--:|--:|--:|---|---|---|
| 10.8 | 10.3 | 12.4 | losing_an_empty_response_body_retries_before_any_successful_response_bytes (:170) | 2-merge | merge owners — 3 owners -> one shared Pool-B owner (3 Threads; shares with the… |
| 10.4 | 10.0 | 10.5 | stalled_empty_or_partial_response_retries (:241) | 2-merge | merge owners — 3 owners -> 1 (3 Threads, same config); still proves timeout ->… |
| 9.7 | 11.1 | 13.5 | thinking_binding_rejection_is_resent_once_without_reasoning_and_recorded (:1283) | 2 | keep — the inline binding decision, request_path.rs:832-838, has no direct… |
| 8.6 | 8.5 | 9.7 | disabled_automatic_reduction_and_rate_limits_preserve_input (:511) | 3 | move down — the (trim on, 429) iteration: eligible_trim_failure… |
| 8.0 | 6.1 | 7.7 | output_limit_stop_matches_wire_in_live_ends_and_saved_usage (:1650) | 2-merge | merge owners — 2 cases as 2 Threads in one owner (events are Thread-filtered); the… |
| 7.7 | 6.9 | 7.9 | retry_budget_is_exact_and_zero_disables_retries (:89) | 4 | delete as duplicate — untyped_terminal_sse_uses_the_same_budget_including_zero_and_exhaust… |
| 7.4 | 6.4 | 7.5 | permanent_http_and_successful_protocol_failures_are_not_retried (:226) | 2-merge | merge owners — into the Pool B owner (2 Threads). The same-outcome proofs that… |
| 7.4 | 6.5 | 5.7 | overflow_trim_keeps_every_user_input_of_the_active_turn (:718) | 2 | keep — end-to-end of #182/#185;… |
| 7.1 | 7.1 | 6.8 | transient_http_errors_retry_consumed_error_bodies_with_bounded_backoff (:13) | 2-merge | merge owners — into Pool B (2 Threads; scope the incomplete_response count query… |
| 7.1 | 5.9 | 6.3 | strict_untyped_terminal_after_full_response_and_reasoning_item_retries (:1789) | 2-merge | merge owners — into Pool B (2 Threads). The classification… |
| 6.6 | 5.7 | 6.8 | owner_start_rediscovers_overdue_usage_limit_once (:2151) | 1 | keep — owner start + reopen; drive with an injected clock is proved at… |
| 6.1 | 4.9 | 6.0 | owner_restart_clears_connection_cooldown_without_resuming_old_work (:1485) | 1 | keep — reopen; the gate is in-memory per owner: RateGate::new,… |
| 5.8 | 6.2 | 7.4 | human_retry_usage_limit_observes_early_reset_and_unblocks_the_connection (:1097) | 2 | keep — not shareable: usage-limit slot is connection-wide; no lower test… |
| 5.4 | 6.9 | 8.6 | successful_tool_groups_reset_consecutive_budget_but_context_overflow_does_not (:109) | 2-merge | merge owners — into Pool B (1 owner shared; attempts() already turn-scoped; shell… |
| 5.4 | 4.7 | 5.4 | successful_connection_probe_releases_queued_threads_without_serializing_requests (:1564) | 2 | keep — rate-gate logic itself is lower:… |
| 5.3 | 6.8 | 7.1 | untyped_terminal_sse_uses_the_same_budget_including_zero_and_exhaustion (:1902) | 2 | keep — superset of the deleted retry_budget_is_exact...). |
| 5.1 | 4.0 | 4.8 | server_retry_after_is_honored_independently_of_short_exponential_cap (:337) | 4 | delete as duplicate — a) cap does not shorten a server wait: retry.rs:460… |
| 5.0 | 4.4 | 5.6 | model_request_ceiling_reservation_survives_owner_restart (:2470) | 1 | keep — reopen; no other test of the reserved-count recovery: grep… |
| 4.9 | 5.5 | 5.8 | human_retry_usage_limit_from_header_survives_a_transient_response (:1170) | 2 | keep — not shareable: usage-limit slot). |
| 4.9 | 5.0 | 5.8 | connection_cooldown_revalidates_model_before_second_thread_sends (:1428) | 2 | keep — and take the existing start_paused + advance(1 s) pattern of :1563… |
| 4.7 | 4.6 | 5.1 | explicit_usage_limit_recovers_without_resend_blocks_other_thread_and_expires (:1036) | 2 | keep — the local-block expiry unit is src/model/http/clients/tests.rs:608;… |
| 4.6 | 4.0 | 4.6 | second_eligible_failure_reduces_but_first_retry_is_unchanged (:455) | 2 | keep — the trim eligibility function has a direct test, retry.rs:640, but… |
| 4.5 | 3.7 | 4.2 | partial_retry_is_audited_outside_selected_history_and_never_replayed_or_executed (:381) | 2-merge | merge owners — into Pool B (scope its shell/incomplete node queries by thread). |
| 4.4 | 3.7 | 4.8 | model_request_ceiling_stops_before_resending (:2401) | 2-merge | merge owners — with model_request_ceiling_allows_normal_completion (2 Threads,… |
| 4.3 | 4.5 | 6.2 | default_retry_budget_survives_seven_explicit_proxy_failures (:423) | 4 | delete as duplicate — the default value 8 is pinned at tests/config.rs:509-514; the… |
| 4.3 | 6.3 | 7.7 | a_long_turn_defers_the_large_input_trim_while_its_tool_loop_is_open (:630) | 2 | keep — #182 deferral is only observable end to end). |
| 4.1 | 7.2 | 8.1 | untyped_terminal_sse_honors_real_retry_after_and_stop (:1939) | 2-merge | merge owners — into Pool B (2 Threads; the stop test only stops its own Run). |
| 4.0 | 3.3 | 4.2 | owner_shutdown_cancels_a_persisted_retry_wait_without_another_request (:312) | 2 | keep — no other shutdown-during-wait test; not shareable: it shuts the… |
| 3.9 | 4.6 | 4.9 | unknown_429_keeps_retry_policy_without_inferred_usage_limit (:1248) | 2 | keep — change the fixture argument 60_000 -> 10 (existing setting, no… |
| 3.9 | 3.8 | 3.7 | short_explicit_usage_limit_keeps_the_normal_retry_schedule (:1220) | 3 | keep — only proof of "short reset keeps retrying" through the Driver; a… |
| 3.9 | 3.7 | 4.1 | genuine_eof_partial_output_retries_and_never_executes_saved_tools (:2036) | 2-merge | merge owners — with… |
| 3.8 | 3.3 | 4.1 | model_filter_changes_catalog_not_direct_model_execution (:2172) | 2 | keep — pattern matching is direct-tested at src/config/model_filter.rs:95;… |
| 3.8 | 3.5 | 4.2 | explicit_overflow_reduces_immediately_within_the_same_retry_budget (:488) | 2 | keep — classification is retry.rs:609; the Driver reduction is only here). |
| 3.7 | 3.9 | 5.3 | manual_maximum_is_api_free_and_recovery_retry_uses_the_new_model (:528) | 2 | keep — . |
| 3.6 | 3.2 | 3.9 | model_request_ceiling_allows_normal_completion (:2436) | 2-merge | merge owners — with model_request_ceiling_stops_before_resending. |
| 3.6 | 3.7 | 4.5 | metadata_and_partial_output_transport_loss_retry_by_default_without_executing_tools (:195) | 2-merge | merge owners — into Pool B (shell query scoped by thread). Facts (transport kind,… |
| 3.3 | 3.8 | 4.7 | connection_cooldown_blocks_other_thread_and_stop_remains_responsive (:1371) | 2 | keep — gate cancel is unit-tested at rate_gate.rs:496; the RunStop join is… |
| 3.1 | 3.2 | 3.2 | typed_terminal_sse_error_does_not_retry_and_preserves_partial_facts (:1990) | 2-merge | merge owners — with… |
| 2.6 | 2.2 | 2.4 | server_retry_after_over_ten_minutes_is_deferred_instead_of_shortened (:356) | 3 | merge owners — into Pool B. Not a delete: the saved message text… |
| 2.5 | 2.6 | 2.6 | unreducible_explicit_overflow_recovers_without_any_resend (:899) | 2 | keep — overflow_tests.rs:82 covers only the progress rule; distinct from… |
| 2.1 | 3.2 | 3.3 | stop_cancels_a_persisted_retry_wait_without_another_request (:279) | 2 | keep — the SSE variant in :1939 asserts the stop too but not… |
| 1.5 | 3.1 | 2.9 | untyped_terminal_sse_retry_does_not_apply_to_http_200_json (:1879) | 2-merge | merge owners — into Pool B (shares with… |
| 1.0 | 3.2 | 2.8 | untyped_terminal_sse_does_not_retry_after_invalid_json (:1852) | 2-merge | merge owners — into Pool B. |

#### attachment_provenance

| mac s | Linux s | Win s | test | grp | proposal |
|--:|--:|--:|---|---|---|
| 66.6 | 39.2 | 37.8 | request_replacement_uses_adopted_baseline_after_month_of_failures | 2 | #754 (not touched) |
| 40.0 | 34.9 | 37.5 | request_replacement_handles_only_documented_content_errors | 2 | #754 (not touched) |
| 17.1 | 13.3 | 14.8 | request_replacement_never_resends_on_policy_stops | 3 | move down — 1 case of 4): delete the MessagesPolicy case. Its outcome stays… |
| 9.6 | 8.1 | 10.2 | compacted_attachment_source_is_replaced_without_sending_its_file_entity | 1 | keep — reopen and byte-identical saved provenance are storage; the notice… |
| 9.0 | 6.8 | 8.5 | corrupt_attachment_source_or_duplicate_reference_fails_before_any_http_request | 2-merge | merge owners — the two loop iterations use different Threads and no owner-wide… |
| 8.9 | 7.2 | 8.3 | schema49_migrated_legacy_summary_reopens_as_user_before_newer_user_in_outbound_input | 4 | delete as duplicate — after folding ONE assertion into the other test (today no single… |
| 8.8 | 6.9 | 8.2 | issue_158_recovery_can_remove_or_move_rejected_attachment_before_retry | 2-merge | merge owners — the two iterations (and the issue_158_*/unavailable_new_attachment… |
| 7.8 | 7.2 | 7.7 | missing_and_excluded_states_replace_bytes_at_the_source_slot | 2 | keep — service-level analogues: tests/attachments.rs:1161… |
| 7.6 | 6.2 | 7.8 | separate_sources_same_path_model_switch_fork_and_owner_restart_preserve_order | 1 | keep — restart = group 1; service-level analogue tests/attachments.rs:1226… |
| 6.9 | 6.3 | 6.3 | saved_file_and_tool_history_survives_switching_between_responses_and_messages | 2 | keep — the dialect encoders are pure: file_block/image_block… |
| 6.7 | 5.6 | 6.8 | schema47_owner_startup_processes_first_message_and_keeps_another_thread_working | 1 | keep — storage migration and reopen = group 1; also receives the order… |
| 6.2 | 6.0 | 7.1 | attachment_replay_uses_the_source_hash_before_and_after_restart | 1 | keep — restart = group 1; the hash decision is proved lower at… |
| 5.0 | 4.2 | 4.6 | unavailable_new_attachment_is_consumed_by_success_without_a_fabricated_sent_hash | 2-merge | merge owners — family F). Partial duplicate only of the SQL half:… |
| 4.6 | 3.7 | 4.4 | issue_158_unknown_binary_is_unavailable_not_sent_and_can_be_converted | 2-merge | merge owners — family F). Content classification is a pure fn with a direct test:… |
| 4.4 | 4.4 | 4.9 | original_order_survives_multiple_turns_and_manifest_matches_real_http_positions | 2 | keep — asserts the owner-wide replay_cache_stats (:850), so it cannot… |
| 4.0 | 3.1 | 3.3 | issue_158_utf8_unknown_extensions_send_as_text | 2-merge | merge owners — family F); classification itself: mime_type src/attachments.rs:1859… |
| 3.9 | 3.8 | - | authenticated_shell_attachment_is_replayed_once_after_every_result_in_its_tool_group | 1 | keep — real process + IPC + DB trigger; the group-wait decision is proved… |
| 3.7 | 2.8 | 3.3 | issue_158_unknown_binary_image_is_not_sent | 2-merge | merge owners — family F). Classification: ImageFormat::sniff… |
| 2.0 | 2.2 | 2.6 | attachment_add_refuses_the_whole_batch_when_a_file_exceeds_the_limit | 2 | keep — cheapest test of the module; aggregate cap is also proved at the… |

#### exec_client

| mac s | Linux s | Win s | test | grp | proposal |
|--:|--:|--:|---|---|---|
| 11.3 | 12.4 | 12.9 | end_mode_interruption_sends_one_wait_and_leaves_the_target_running | 2-merge | merge owners — E3): run both modes on one owner (drain the fixture-wide… |
| 10.1 | 9.3 | 11.4 | reply_mode_interruption_after_a_reopen_leaves_the_duty_open | 2-merge | merge owners — E2) with reply_mode_waits_while_the_recipient_awaits_its_own_ask… |
| 8.6 | 8.1 | 8.6 | chat_run_end_provider_failure_and_recovery_wait_end_with_four_not_a_polling_loop | 2-merge | merge owners — F3): 400 and 500 on one owner, and also with… |
| 8.4 | 7.3 | 6.4 | reply_mode_waits_while_the_recipient_awaits_its_own_ask | 2-merge | merge owners — E2) with the two other duty tests (see… |
| 7.8 | 7.7 | 6.8 | chat_and_exec_resolve_thread_and_parent_prefixes_before_targeting | 2 | keep — the two call sites (src/main.rs:307, src/exec_client.rs:897) and… |
| 6.4 | 7.4 | 7.2 | chat_piped_json_session_with_tool_progress_and_multiline_input | 2-merge | merge owners — F4) with chat_terminal_input_records_human_... once senders()… |
| 6.1 | 5.3 | 4.8 | reply_mode_reports_a_cancelled_duty_from_the_wait_snapshot | 2-merge | merge owners — E2). Lower: src/exec_client.rs:731… |
| 5.7 | 6.2 | 4.2 | chat_run_end_mode_waits_for_the_run_and_reports_abnormal_end_as_four | 2-merge | merge owners — F3) and drop the second half as duplicate: exit 4 + a notice on a… |
| 5.7 | 4.6 | 4.0 | reply_mode_returns_explicit_reply_not_end_message | 2-merge | merge owners — E1) with input_added_..., run_end_selects_last_turn_...,… |
| 5.7 | 5.4 | 4.4 | run_end_selects_last_turn_after_processing_turn | 2-merge | merge owners — E1); this test is also the proof kept for the deleted… |
| 5.4 | 5.2 | 5.3 | chat_resync_required_rereads_and_follows_to_the_end | 2-merge | merge owners — F2) with chat_state_change_without_a_hint_is_found_after_a_timeout… |
| 5.3 | 5.0 | 4.2 | chat_ctrl_c_stops_the_run_then_second_ctrl_c_leaves | 2-merge | merge owners — F1) with the other two Ctrl+C tests. Keep both halves: the second… |
| 5.3 | 6.2 | 7.5 | external_ignore_settles_named_ask_and_notifies_waiting_model | 2 | keep — no lower test of the same outcome. tests/cli_process.rs:742-826… |
| 5.0 | 4.6 | 6.9 | chat_terminal_input_records_human_and_prints_progress_and_plain_end_message | 2-merge | merge owners — F4) with chat_piped_json_... (scope senders() to the Thread). The… |
| 4.4 | 3.7 | 4.6 | chat_timeout_exits_five_without_stopping_work | 2-merge | merge owners — F5) with chat_follow_reads_the_turn_after_the_wait_returns (the two… |
| 4.4 | 4.4 | 5.6 | input_added_to_an_active_turn_waits_for_its_real_answer | 2-merge | merge owners — E1) |
| 4.4 | 4.6 | 4.8 | one_corrective_message_can_produce_a_valid_result | 2-merge | merge owners — B) with recovery_wait_is_not_an_implicit_retry_or_success,… |
| 4.4 | 3.8 | 2.2 | validated_numeric_json_spelling_is_not_rounded_by_the_client | 1 | merge owners — B). Lower tests prove acceptance only… |
| 4.3 | 4.6 | 3.8 | chat_ctrl_c_at_the_prompt_stops_a_run_left_live_by_a_timeout_then_second_leaves | 2-merge | merge owners — F1). The real 300 ms could use the paused-clock technique of :2325… |
| 4.2 | 4.5 | 4.8 | chat_second_ctrl_c_during_follow_leaves_without_further_stops | 2-merge | merge owners — F1). Note: despite its name it does not count RunStop calls, and… |
| 4.2 | 4.2 | 5.2 | refused_repair_ask_reports_no_earlier_reply_state | 2 | keep — the reset sits inline in execute (src/exec_client.rs:907), could be… |
| 4.2 | 3.7 | 2.9 | run_end_returns_assigned_runs_last_end_message | 4 | delete as duplicate — tests/exec_client.rs:1051… |
| 4.1 | 4.5 | 5.1 | chat_state_change_without_a_hint_is_found_after_a_timeout | 2-merge | merge owners — F2) with chat_resync_required_.... Not a duplicate of it: only this… |
| 4.1 | 4.4 | 4.9 | esc_ended_processing_turn_exits_four | 2-merge | merge owners — E1). Mapping TurnState::Stopped/Failed -> exit 4 is inline at… |
| 3.7 | 4.1 | 3.7 | chat_follow_reads_the_turn_after_the_wait_returns | 2-merge | merge owners — F5) with chat_timeout_exits_five_... |
| 3.7 | 3.8 | 4.4 | empty_end_message_succeeds_even_with_schema | 2-merge | merge owners — B). The skip is inline at src/exec_client.rs:919 (if… |
| 3.7 | 3.8 | 3.2 | final_read_refusal_after_work_is_owner_error_with_answer_ids_and_no_resend | 2 | keep — the status/message mapping is proved lower at… |
| 3.6 | 4.0 | 4.0 | native_stdout_is_only_validated_utf8_final_json_and_sender_is_recorded | 1 | merge owners — B): its DB assertion is Thread-scoped (receipt_senders(db,… |
| 3.1 | 3.2 | 3.6 | recovery_wait_is_not_an_implicit_retry_or_success | 2-merge | merge owners — B). Mapping TurnState::RecoveryWait -> exit 4 is inline at… |
| 2.8 | 2.7 | 2.6 | missing_thread_is_input_error_not_a_provider_call | 2-merge | merge owners — G) with old_owner_is_rejected_before_creating_or_sending_work: run… |
| 2.7 | 2.6 | 2.4 | chat_existing_turn_message_that_is_not_applied_is_a_held_notice | 2 | keep — the decision is Chat::completed/held (src/chat_client.rs:518, :531)… |
| 2.5 | 2.7 | 2.7 | old_owner_is_rejected_before_creating_or_sending_work | 2-merge | merge owners — G): host missing_thread_.... Ordering (probe before any create) is… |
| 2.1 | 3.9 | 4.0 | bounded_repairs_stay_in_history_and_report_raw_answer_on_schema_failure | 2 | keep — loop bound/exit 3 only proved here (src/exec_client.rs:922); it… |
| 0.1 | 0.1 | 0.5 | absent_owner_and_unsupported_schema_have_distinct_stderr_only_failures | 1 | keep — 0.1 s); the unknown-flag part is also asserted at… |
| 0.0 | 0.0 | 0.2 | chat_without_owner_exits_six_and_suggests_serve | 1 | keep — 0.0 s) |
| 0.0 | 0.0 | 0.0 | mock_provider_accepts_eof_before_a_request | n/a | keep — 0.0 s); nothing to save |

#### runtime

| mac s | Linux s | Win s | test | grp | proposal |
|--:|--:|--:|---|---|---|
| 14.9 | 18.0 | - | expected_reply_terminal_and_cancel_outcomes_deliver_http_after_sender_run_ended (:3636) | 2 | merge owners — within the test: 3 -> 1 (iterations already use fresh Threads and… |
| 13.3 | 21.8 | - | startup_maintenance_settles_terminal_reply_backlog_beyond_one_batch (:3806) | 2 | keep — . Lower tests exist for one batch (src/control/reply.rs:1439… |
| 9.3 | 10.9 | - | explicit_foreground_wait_is_durable_and_human_backgrounding_releases_only_the_turn (:3373) | 2 | merge owners — within the test: 2 -> 1 (the two iterations are sequential and each… |
| 7.3 | 7.6 | - | real_shell_cli_backgrounds_only_the_execution_named_by_the_message_hold (:2407) | 2 | merge owners — Pool B, run late: it leaves two cat shells running until close).… |
| 7.2 | 9.7 | - | background_of_a_single_shell_notifies_ui_and_model_without_cancelled_calls (:2641 -> assert_background_notice(false) :2646) | 2 | keep — . Owner-wide subscribe() events are counted (notices == 1, :2788)… |
| 6.0 | 9.7 | - | cold_history_keeps_the_identity_of_a_replied_cross_thread_ask (:491) | 1 | merge owners — Pool B, as the last section: the cold read needs the owner closed).… |
| 5.9 | 7.8 | - | background_read_keeps_target_raw_separate_from_message_send_and_observer_output (:642) | 2 | merge owners — Pool B). Token-not-persisted counts (:795-798) are owner-wide… |
| 5.4 | 7.1 | - | background_keeps_the_first_shell_alive_and_cancels_remaining_calls_with_notice (:2637 -> assert_background_notice(true)) | 2 | keep — same reasons). Overlap checked: the saved cancellation facts… |
| 5.4 | 6.3 | - | real_shell_cli_may_write_and_stop_an_independent_runs_shell_and_run (:2127) | 2 | merge owners — Pool B). Leaves nothing running (victim stopped). No lower test… |
| 5.2 | 7.4 | - | accepted_send_operation_id_is_projected_after_driver_admission (:173) | 2 | merge owners — Pool A). It keeps its assertions (all scoped by node/Thread id).… |
| 5.0 | 5.2 | - | ordinary_input_does_not_wake_foreground_and_stop_reaps_background_shell (:1010) | 2 | merge owners — Pool A); scope the final running-shells count (:1118) to its Run. |
| 4.9 | 6.8 | - | binary_shell_output_survives_natural_exit (:1619) | 1 | keep — own owner-wide config). Lower shell tests use tiny outputs… |
| 4.9 | 5.2 | - | graceful_context_revision_does_not_adopt_a_late_model_response (:3270) | 1 | keep — shutdown and restart are the subject). |
| 4.8 | 5.1 | - | missing_attachment_and_deleted_draft_targets_leave_other_work_alive (:2922) | 2 | merge owners — Pool B); scope the state='running' single-row query (:2944). No… |
| 4.6 | 5.9 | - | graceful_shutdown_captures_real_shell_wait_once_and_replays_context_after_gc_restart (:3055) | 1 | keep — restart/shutdown is the subject). |
| 4.5 | 4.8 | - | real_shell_cli_starts_independent_child_without_parent_retention_or_lifecycle_notices (:2298) | 2 | merge owners — Pool B). Ends with requests.try_recv().is_err() on the shared proxy… |
| 4.3 | 5.6 | - | incomplete_attempt_is_preserved_retry_reuses_turn_instruction_snapshot_and_tools_do_not_repeat (:1338) | 2 | keep — not mergeable: AGENTS.md in the shared cwd would change other… |
| 4.1 | 4.3 | - | raw_save_failure_stops_admission_reaps_shell_and_reports_failed_shutdown (:1556) | 1 | keep — fault injection ends the owner; storage failure is the subject). |
| 4.0 | 4.1 | - | stalled_stream_enters_durable_recovery_and_preserves_received_text_without_replay (:3534) | 2 | keep — . A shorter value is possible (the setting exists) but 1000 is also… |
| 3.9 | 4.3 | - | omitted_shell_output_resumes_exactly_after_the_shown_head (:821) | 2 | merge owners — Pool A). Not deletable: the cut/cursor decision is… |
| 3.7 | 5.2 | - | retry_executes_both_foreground_calls_without_a_spurious_interrupt (:1276) | 2 | merge owners — Pool A). No other test found for two foreground calls after a Retry… |
| 3.5 | 3.8 | - | thread_service_file_trigger_sends_through_ipc_and_drains (:3906) | 2 | keep — own owner-wide config, control.start()). The expiry error itself… |
| 3.3 | 3.8 | - | shell_output_wait_wakes_after_commit_while_shell_and_model_remain_blocked (:1816) | 2 | keep — needs a silent owner: the held HTTP continuation exists so that no… |
| 3.2 | 4.5 | - | accepted_message_proxy_shell_final_and_reopen_preserve_original (:893) | 1 | keep — reopen and owner-wide counts output_chunk, model_attempt, delivery,… |
| 3.0 | 3.6 | - | incomplete_response_created_after_gc_roots_survives_sweep (:1126) | 1 | keep — owner-wide GC requester hold). tests/gc.rs:119 (interleaved root… |
| 2.1 | 3.7 | - | background_completion_before_answer_is_durable_and_reaches_a_model_boundary_once (:1480) | 2 | merge owners — Pool A). |
| 1.8 | 3.6 | - | stdin_operation_retransmission_writes_once_and_wait_any_observes_completion (:1943) | 2 | merge owners — Pool A); scope COUNT(*) FROM shell_execution = 1 (:2109) to its… |

#### index

| mac s | Linux s | Win s | test | grp | proposal |
|--:|--:|--:|---|---|---|
| 5.9 | 4.0 | 5.2 | full_raw_middle_is_indexed_in_bounded_segments_and_gc_marker_blocks_new_work | 1 | keep — raw reader pages are only crossed by a text > 128 KB, so a smaller… |
| 5.3 | 4.4 | 4.8 | repeated_identical_unknown_provider_or_protocol_failures_pause_without_auto_retry | 2 | delete as duplicate — half: drop the protocol=false iteration. Still proven by… |
| 4.3 | 4.1 | 4.1 | stalled_embeddings_retry_then_pause_and_manual_retry_restores_pending_work | 2 | keep — . Timeout kind and its classification are already proved lower… |
| 3.3 | 1.9 | 2.1 | partially_failed_candidate_is_visible_and_retry_completes_before_switch | 2 | keep — explicit_length_error... proves only the single-source failure half) |
| 3.2 | 2.2 | 2.6 | raw_gc_keeps_canonical_quote_and_attachment_vectors_including_legacy_witnesses | 1 | keep |
| 3.2 | 2.3 | 2.5 | deleted_thread_exclusive_nodes_disappear_before_gc_while_live_roots_and_unknown_owners_stay | 2 | keep — ownership rules are SQL in the search reader, not a function; the… |
| 3.2 | 2.3 | 1.9 | intervening_unknown_failure_and_success_break_exhausted_transient_streaks | 3 | keep — . Decision is the streak rule: failure_cause… |
| 3.1 | 2.2 | 2.4 | model_switch_selects_only_successful_new_work_and_keeps_old_space_restorable | 2 | keep |
| 3.1 | 1.8 | 2.0 | pause_regressions::historical_pause_without_saved_time_stays_unknown_and_stable | 1 | merge owners — run as a final phase of… |
| 3.0 | 2.1 | 2.3 | pause_regressions::pause_time_and_identity_survive_reads_service_restart_and_turn_observations | 1 | keep — host of the merge above) |
| 2.9 | 2.0 | 2.2 | decoding_change_atomically_invalidates_all_spaces_without_touching_raw_or_generation | 1 | keep |
| 2.9 | 1.9 | 2.3 | real_thread_delete_hides_path_only_sources_until_gc_reclaims_payload_and_ownership_rows | 2 | keep |
| 2.9 | 1.9 | 2.2 | newly_finalized_only_no_implicit_backfill_and_real_vec_search | 2 | keep — the basic index joint) |
| 2.8 | 2.2 | 2.5 | management_keeps_raw_coverage_unverified_and_space_history_visible | 2 | keep |
| 2.8 | 2.0 | 2.1 | paused_candidate_inflight_result_keeps_old_active_until_explicit_retry_finishes | 2 | keep |
| 2.8 | 1.9 | 2.3 | new_finalized_sources_during_rebuild_are_caught_up_before_switch | 2 | keep |
| 2.8 | 1.8 | 2.1 | filtered_search_returns_the_matching_kind_even_when_an_excluded_result_is_closer | 2 | keep — filter is SQL in the reader; reader.rs tests do not filter by kind… |
| 2.5 | 2.5 | 2.8 | search_scope_is_selected_path_plus_transitive_completed_replacement_sources | 2 | keep |
| 2.7 | 1.7 | 1.9 | fee_preview_credits_completed_length_split_children_without_api_or_new_jobs | 2 | merge owners — same setup as… |
| 2.7 | 2.0 | 2.1 | changing_split_chars_changes_space_and_fee_preview_without_implicit_backfill | 2 | keep |
| 2.7 | 2.0 | 2.2 | paused_discard_is_recovered_by_scope_all_backfill | 2 | keep — lower claim.rs:357… |
| 2.7 | 1.6 | 2.0 | billing_failure_pauses_before_next_input_and_explicit_retry_keeps_authorized_scope | 2 | keep — this is the test that proves the credentials pause -> no replay ->… |
| 2.6 | 2.0 | 2.1 | rebuild_switches_and_source_retirement_hides_paid_vectors | 2 | keep |
| 2.6 | 1.8 | 2.1 | queued_authorization_of_a_now_excluded_kind_is_consumed_without_blocking_activation | 2 | keep |
| 2.6 | 1.7 | 1.9 | encoding_change_preserves_canonical_quote_without_reembedding | 2 | keep |
| 2.6 | 1.8 | 1.9 | durable_new_authorization_is_cheap_transactional_and_survives_service_restart | 2 | keep |
| 2.6 | 1.8 | 2.1 | changing_uncoded_400_details_do_not_bypass_the_terminal_failure_breaker | 3 | keep — . Decision failure_cause (src/index/failure.rs:12) is directly… |
| 2.5 | 1.7 | 2.1 | decoding_change_rejects_inflight_result_and_ascii_can_be_explicitly_reindexed | 1 | keep |
| 2.5 | 2.2 | 2.5 | logical_quota_pauses_index_work_but_preserves_semantic_reads_and_pause_state | 2 | keep |
| 2.5 | 1.7 | 1.9 | missing_query_marker_is_rejected_without_http_or_read_repair | 2 | keep — pure part query_profile_key at identity.rs:955 is tested; error… |
| 2.5 | 1.9 | 2.1 | raw_retention_during_inflight_embedding_does_not_resurrect_vectors | 1 | keep |
| 2.4 | 3.9 | 4.2 | paused_or_inactive_inflight_space_keeps_fixed_input_for_explicit_same_space_retry | 2 | keep — the two iterations differ in setup: pause vs another space selected) |
| 2.4 | 1.4 | 1.7 | automatic_indexing_takes_user_summary_and_assistant_response_by_default | 2 | keep — decision Indexing::auto_includes config.rs:737 has a direct test… |
| 2.4 | 2.0 | 2.3 | explicit_length_error_splits_finitely_and_rebuild_failure_preserves_old_space | 2 | keep — host of the merge with fee_preview...) |
| 2.3 | 1.8 | 2.0 | explicit_kinds_add_to_preview_and_backfill_exactly | 3 | keep — . Decision IndexService::selected_kinds (src/index/source.rs:29)… |
| 2.3 | 1.9 | 2.3 | management_coverage_is_scoped_read_only_and_rejects_stale_versions | 2 | keep — lower saved_view.rs coverage tests use their own fixtures; same… |
| 2.3 | 1.9 | 2.2 | search_excludes_stale_raw_generation_encoding_and_sequence_before_ranking | 2 | keep — reader.rs:486 covers only the retention-generation case) |
| 2.3 | 1.7 | 1.9 | configured_auto_kinds_choose_what_is_registered | 4 | delete as duplicate — automatic_indexing_takes_user_summary_and_assistant_response_by_defa… |
| 2.2 | 2.0 | 2.2 | explicit_length_split_breaks_the_exhausted_transient_streak | 3 | keep — reset at failure.rs:170 has no direct test; see… |
| 2.1 | 1.8 | 1.9 | scope_status_names_kinds_that_are_not_indexed_automatically | 3 | merge owners — guest of explicit_source_ids_are_never_filtered_by_kind (same… |
| 2.1 | 1.6 | 1.1 | invalid_kind_is_rejected_and_retry_takes_no_kind | 3 | merge owners — host for index_status_reports_auto_kinds and unknown_index_space...… |
| 2.1 | 1.8 | 1.9 | legacy_canonical_bootstrap_inflight_survives_raw_gc | 1 | keep |
| 2.0 | 2.0 | 2.2 | query_identity_survives_split_changes_and_never_silently_rebinds_endpoints | 2 | keep — pure part query_profile_key tested at identity.rs:955; the saved… |
| 2.0 | 1.8 | 2.1 | full_rebuild_that_would_drop_indexed_kinds_is_refused_and_previewed | 3 | keep — decision is inline at src/index/mod.rs:1101; counts from SQL) |
| 2.0 | 1.8 | 2.0 | search_returns_distinct_nodes_when_the_top_chunks_share_a_source | 2 | keep |
| 2.0 | 1.8 | 1.9 | explicit_source_ids_are_never_filtered_by_kind | 3 | keep — host of the merge with scope_status_names...) |
| 2.0 | 2.0 | 1.5 | interrupted_rebuild_fence_stays_visible_across_retry_and_restart | 1 | keep |
| 1.9 | 1.9 | 2.2 | search_time_bounds_use_absolute_instants_and_current_source_witnesses | 2 | keep — no pure instant-comparison function found) |
| 1.9 | 1.7 | 2.0 | paused_finalizations_are_consumed_without_http_or_accumulation | 2 | keep |
| 1.9 | 1.6 | 1.7 | three_exhausted_common_failures_pause_other_jobs_and_unknown_errors_do_not | 4 | delete as duplicate — old_integer_reset_migrates_before_real_workers_and_exhausted_failure… |
| 1.9 | 1.6 | 1.6 | startup_removes_obsolete_paused_cleanup_keys | 1 | keep |
| 1.9 | 1.7 | 1.7 | history_search_hit_omits_the_creating_send_operation_id | 2 | keep |
| 1.8 | 1.7 | 2.3 | automatic_history_off_keeps_vectors_and_explicit_work_and_standalone_rag | 2 | keep |
| 1.7 | 1.7 | 1.9 | stale_embedding_result_cannot_resurrect_deleted_source | 2 | keep |
| 1.6 | 1.5 | 1.4 | history_search_stops_returning_an_indexed_original_after_prune | 2 | keep |
| 1.4 | 1.5 | 1.4 | index_context_is_transactional_deduplicated_and_never_copies_provider_secrets | 1 | keep |
| 1.3 | 1.3 | 1.0 | index_status_reports_auto_kinds | 3 | merge owners — guest of invalid_kind_is_rejected_and_retry_takes_no_kind. Default… |
| 0.9 | 1.9 | 2.1 | query_embedding_caller_disconnect_releases_stalled_http_and_allows_next_query | 2 | keep |
| 0.9 | 1.9 | 1.9 | auto_history_status_separates_held_admissions_bootstrap_and_jobs | 2 | keep |
| 0.7 | 1.3 | 1.4 | vector_chunk_and_job_adoption_roll_back_together_on_db_failure | 1 | keep |
| 0.6 | 1.2 | 1.6 | transient_retry_uses_configured_delay_and_unknown_errors_do_not_split | 3 | keep — decision inline at failure.rs:210-223; the window check has no… |
| 0.5 | 1.1 | 0.6 | unknown_index_space_is_a_nonfatal_target_error_and_worker_remains_usable | 2 | merge owners — guest of invalid_kind_is_rejected_and_retry_takes_no_kind (run it… |
| 0.3 | 0.6 | 0.7 | auto_history_off_holds_bootstrap_until_explicit_backfill | 2 | keep — the "no space yet -> empty degraded report, 0 H" case is not… |
| 0.3 | 0.6 | 0.7 | auth_pauses_immediately_and_manual_retry_resumes_without_auto_replay | 4 | delete as duplicate — billing_failure_pauses_before_next_input_and_explicit_retry_keeps_au… |
| 0.3 | 0.6 | 0.3 | answer_and_reasoning_are_separate_and_opaque_or_binary_is_not_embedded | 3 | move down — decision is history::search_bodies… |
| 0.3 | 0.5 | 0.5 | a_different_unknown_cause_breaks_the_same_cause_streak | 3 | move down — add failure_cause(unknown_a) != failure_cause(unknown_b) to… |
| 0.0 | 0.0 | 0.0 | kinds_need_a_thread_or_all_selection | 3 | keep — is the direct test of validation.rs:1724 already) |
| 0.0 | 0.0 | 0.0 | unicode_split_is_bounded_nonoverlapping_and_prefers_paragraphs | 3 | keep — is the direct test already) |