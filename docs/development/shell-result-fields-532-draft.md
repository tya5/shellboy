# Shell result fields (#532)

Design draft only. Not adopted; no implementation or runtime measurements.

## Step 1 - Field inventory (source only)

Baseline: published Core [`046bdb3d44`](https://github.com/tya5/shellboy/commit/046bdb3d442ebd3f2e2f845f308bc070db71ee57). No runs, traces, latency measurements, or token counts. Approximate sizes below are inner compact JSON bytes: `K` = key length + 3 bytes for quotes and colon, plus 0-1 comma byte; `U` = 38 for a quoted canonical UUID, `B` = 4-5 for a bool, `N` = decimal digits (or 4 for null), `T` = ~22-32 for a quoted timestamp, `S` = quoted string length after escaping, `J` = serialized object/array length. Thus `execution_id` with a UUID is ~53-54 bytes. Unbounded/opaque values are not assigned a typical size. Provider framing and nested JSON escaping are extra, and bytes are not tokens.

**Sources and boundaries.** [`driver.rs`: save_tool_result/run_shell/shell_result](https://github.com/tya5/shellboy/blob/046bdb3d442ebd3f2e2f845f308bc070db71ee57/src/control/driver.rs#L1178) saves a `function_call_output` whose string body is the shell result. An execution-linked row gains saved command/cwd/Thread/Run/Turn facts; a refusal without a linked execution cannot. [`tools.rs`](https://github.com/tya5/shellboy/blob/046bdb3d442ebd3f2e2f845f308bc070db71ee57/src/control/driver/tools.rs#L92) supplies errors, cancellation and dependency facts; [`compaction.rs`](https://github.com/tya5/shellboy/blob/046bdb3d442ebd3f2e2f845f308bc070db71ee57/src/compaction.rs#L1124) supplies omitted placeholders. CLI JSON is a separate nested payload: a `shell get/read/wait` invocation shows up as stdout in the outer shell result. The outer exit/ID belongs to the CLI process; the nested result is about its target. Humans/clients consume saved History or direct results, not the provider copy. Model uses below are decisions enabled by source/guide, not observed model behavior.

### Native model shell result (including conditional variants)

| Field | Model decision | Human/client use of corresponding full fact | Duplicate, derivation, or loss without it | Approx. bytes |
|---|---|---|---|---|
| item `type` | Treat as tool reply | Decode History item | Protocol role, not interchangeable with body status | K+22 |
| item `call_id` | Pair with request and sibling calls | Exact History pairing | Not derivable from execution ID, particularly pre-admission | K+S |
| item `output` | Decode shell body | Read saved tool result | String container, not the inner stdout field | K+S (escaped body) |
| `status` | Wait, review failure or continue | Present execution/result lifecycle | Cannot infer from exit alone; running, stopping, cancelled/error and terminal differ | K+S |
| `execution_id` | Exact get/read/wait/stop and distinguish enclosing CLI execution | Route to execution and log | Not `call_id`, `operation_id`, or an ID printed on stdout; losing it breaks exact recovery | K+U |
| `exit_code` | Decide actual command success, including nonzero target | Show exit outcome | Not status or output; null is not 0 | K+N |
| `exit_signal` | Identify signalled exit when numeric exit is absent | Display signal | Not safely recoverable from exit code or reason; exact get can supply it if saved | K+N |
| `forced` | Diagnose escalation, separate from successful exit/reap | Explain forced stop | Not implied by a signal or confirmed cleanup; exact get can supply saved value | K+B |
| `group_cleanup_confirmed` | Do not assume a process group is gone before retrying | Show cleanup certainty | Independent of exit, forced and completeness; dropping false/unknown risks unsafe repeats | K+B |
| `reason` | Distinguish release, stop, cancellation, and exceptional cleanup | Present stable diagnostic cause | Status alone cannot reconstruct; saved get reason is execution state, not a substitute for all tool-wait causes | K+S |
| `output_complete` | Know collection is complete vs partial; decide whether to read | Present completeness | Does not mean excerpt is unabridged, output retained, or exit successful | K+B |
| `output` | Inspect stdout/stderr excerpt (including nested CLI JSON) | Show retained tool excerpt | Not reproduced by state; saved raw may expire; config default excerpt budget 16 KiB before outer escaping | K+S |
| `output_read` | Resume at omitted boundary without losing a decoder-safe position | Expose copyable continuation | ID can start a fresh read, not recover the exact omitted-boundary cursor from text | K+S |
| `wait_release_outcome` | Separate inner wait outcome/release from process success | Inspect original tool-wait outcome | Not in `ShellDetails`; null adds no cause, non-null not inferred from exit | K+4 or S |
| `started_at` | Correlate external timeline; distinguish prior from current run | Start timestamp | Not elsewhere in body; get has saved start; elapsed does not locate wall time | K+T |
| `ended_at` | Correlate terminal observation with other events | End timestamp of original tool result | **Not in `ShellDetails`**; matching saved tool History retains it. Start plus elapsed is not exact end evidence | K+T or 4 |
| `elapsed_ms` | Diagnose surprising duration versus a watchdog/deadline | Show measured duration | Wall subtraction estimates, not equivalent to collector elapsed; get exposes elapsed with its own live/saved semantics | K+N |
| `command` | Verify what actually launched, especially after handoff/compaction | Inspect saved command | Original args can show intent if present, not saved execution proof; exact get has it | K+S |
| `cwd` | Verify actual launch location before acting on relative results | Inspect working directory | Defaults/context describe intent, not saved resolved cwd; exact get has it | K+S |
| `thread_id` | Confirm owner Thread before coordination | Link execution to Thread | Current Thread or caller environment is not saved owner proof; exact get has it | K+U |
| `run_id` | Confirm Run ownership and recovery target | Link execution to Run | Neither execution ID nor Thread implies a Run; exact get has it | K+U |
| `turn_id` | Confirm exact Turn, not just same Run | Link execution to Turn | A Run can contain multiple Turns; exact get has it | K+U |
| `background` | Distinguish explicitly launched background from released foreground wait | Show launch disposition | Running alone is ambiguous; later `foreground` is current placement, not original launch disposition | K+B |
| `cancel_remaining_calls` | Do not assume later calls in batch ran after foreground wait released | Explain batch interruption | Release reason suggests disposition; does not explicitly assert batch effect, and last/only call has no sibling witness | K+B |
| `executed` | With false, distinguish never executed from uncertain/failed | Show skipped call | `cancelled` alone not an exact non-execution witness | K+B |
| `message` | Understand refusal/cancellation and suggested action | Present explanatory text | Reason code partly overlaps; prose may preserve distinction (e.g. before native spawn) or guidance | K+S |
| `error` | Distinguish launch/validation failure from a child exit | Present saved refusal/error | Not covered by status; can be preflight text or an `ApiError` (members below) | K+S or J |
| `warning` | Fix ignored unknown parameters before relying on them | Explain accepted argument contract | Outcome doesn't list ignored args; original args alone don't prove what was ignored | K+S |
| `prerequisite` | Know what halted this call and what to inspect | Explain skipped call with prior result | Sibling results may be absent/omitted; dependency not implied by this call's own state | K+J |
| `prerequisite.call_id` | Identify prior call even without a work ID | Link to predecessor | Different from this item's call ID | K+S |
| `prerequisite.execution_id` | Inspect existing prerequisite; don't repeat it | Link prerequisite to retained output | Exact ID not derivable from either call ID | K+U |
| `prerequisite.state` | Distinguish predecessor continuing, settled, or error | Show predecessor state at cancellation | A subsequent get would give current state, not the original snapshot | K+S |
| `prerequisite.exit_code` | Distinguish predecessor nonzero exit | Explain failed dependency | Not implied by prerequisite state | K+N |
| `prerequisite.output_complete` | Recognize missing prerequisite output, not necessarily failure | Diagnose collection | Not implied by exit | K+B |
| `prerequisite.wait_release_outcome` | Recognize prior wait release independent of process exit | Diagnose why batch stopped | Get doesn't duplicate that tool-wait fact | K+S |
| compacted `omitted` | Don't mistake placeholder for empty stdout | Display omitted body | Not inferable from absence of text alone | K+B |
| compacted inner `call_id` | Correlate from detached body | Read a standalone placeholder | Duplicates outer item `call_id` in provider item; losing inner copy only loses body-alone convenience | K+S |
| compacted `output_bytes` | Size a read; not proof of retained bytes | Indicate the omitted excerpt byte count | Not derivable without original excerpt; not raw output size | K+N |
| compacted `original_node_id` | Exact original History read if retained | Link original node | Not derivable from execution ID; necessary for original tool-only facts | K+U |

Placeholder `status`, `exit_code`, `execution_id`, and optional `output_read` have the same uses as above. A compacted `output_read` starts at retained beginning, not the middle of the fresh excerpt. [Agent guide: exact target, omitted output, and continuing cursor](https://github.com/tya5/shellboy/blob/046bdb3d442ebd3f2e2f845f308bc070db71ee57/docs/guides/agent-guide.md#L322); [guide: cancelled prerequisites, clean-up, and launch identity](https://github.com/tya5/shellboy/blob/046bdb3d442ebd3f2e2f845f308bc070db71ee57/docs/guides/agent-guide.md#L809).

### CLI JSON (unchanged in this proposal)

`Response`/`ApiError`, `ShellDetails`/`ShellWait`, `ShellOutput`, and `WaitResult`/`WaitCondition` are in [`protocol.rs`](https://github.com/tya5/shellboy/blob/046bdb3d442ebd3f2e2f845f308bc070db71ee57/src/protocol.rs#L2960). Readback is assembled by [`output.rs`](https://github.com/tya5/shellboy/blob/046bdb3d442ebd3f2e2f845f308bc070db71ee57/src/control/output.rs#L348) and [`wait.rs`](https://github.com/tya5/shellboy/blob/046bdb3d442ebd3f2e2f845f308bc070db71ee57/src/control/wait.rs#L643). The loss column is counterfactual: the consumer would lose this signal if that CLI field disappeared; **none of the CLI fields are candidates for removal**.

| Field | Model decision | Direct client use | Duplicate, derivation, or loss without it | Approx. bytes |
|---|---|---|---|---|
| `protocol_version` | Recognize wire version when diagnosing mismatch | Decode/diagnose envelope | Not the OS process or target status | K+N |
| `operation_id` | Track exact CLI operation for diagnostics | Correlate replies and operation identity | Not target execution ID; can be caller-supplied | K+S |
| `ok` | Separate RPC success from result semantics | Branch envelope | Result/error presence overlaps in well-formed envelopes; not target exit | K+B |
| `result` | Inspect the payload, not outer status alone | Consume typed response | No substitute for result object | K+J |
| `error` | Inspect refusal (e.g. output expired), not exit | Display/route structured failure | `ok:false` alone not actionable | K+J |
| `error.code` | Choose recovery by typed failure | Programmatic classification | Not reproducible from text | K+S |
| `error.message` | Diagnose exact failure | Show diagnostic | Code alone loses details such as executable/cwd failure | K+S |
| `error.hint` | Follow provided next action | Show targeted guidance | May add a next step, not guaranteed derivable from code | K+S |
| `error.details` | Use typed detail where available | Inspect structured context | Not necessarily in message; keys vary by error | K+J |

**`shell get` (`result`).** See [CLI guide: shells and waits](https://github.com/tya5/shellboy/blob/046bdb3d442ebd3f2e2f845f308bc070db71ee57/docs/guides/cli-reference.md#L718).

| Field | Model decision | Direct client use | Duplicate, derivation, or loss without it | Approx. bytes |
|---|---|---|---|---|
| `execution_id` | Verify selected target | Stable lookup key | Request selector is expected ID, not result proof; outer ID differs | K+U |
| `run_id` | Verify Run owner when present | Link Run | Not derivable from Thread or execution; null can be legitimate | K+U or 4 |
| `thread_id` | Verify saved Thread | Link Thread | Local environment not ownership proof | K+U |
| `turn_id` | Verify originating Turn when present | Link Turn | Not derivable from Run | K+U |
| `state` | Observe live/terminal state | Show lifecycle | Not outcome or completeness; newer than any launch snapshot | K+S |
| `foreground` | Read current placement before acting | Display placement | Cannot infer from running or original `background` flag | K+B |
| `command` | Identify actual invocation, including nested CLI process | Show saved command | Args elsewhere show intent; no exact duplicate in the get result | K+S |
| `cwd` | Verify exact working directory | Show launch cwd | Not derivable from command | K+S |
| `schedule_id` | Identify scheduled work without relying on Run | Link schedule occurrence | Not from state or command | K+U |
| `started_at` | Place work on timeline | Show launch time | Duration isn't a timestamp | K+T |
| `last_output_at` | Distinguish last output from launch; null if unknown | Show progress age | Not derivable from `started_at`; no claim that quiet work is dead | K+T or 4 |
| `elapsed_ms` | Compare observed duration with plan | Show live/saved duration | Start plus local now isn't authoritative and elapsed may be absent | K+N |
| `stdin_open` | Decide whether stdin is open, closed or unknown | Enable/disable input | State alone not sufficient | K+B or 4 |
| `stdin_last_write_at` | Check last recorded stdin write | Show write recency | Not last output time; null not an invented timestamp | K+T or 4 |
| `exit_code` | Read actual target exit | Present exit status | Not CLI exit; absent need not mean success | K+N |
| `exit_signal` | Diagnose signal exit | Show saved signal | Not inferred from exit code | K+N |
| `forced` | Inspect stop escalation | Show forced action | Independent of successful reaping | K+B |
| `group_cleanup_confirmed` | Verify cleanup before rerun | Show cleanup evidence | Absent is unknown, not false or true | K+B |
| `reason` | Diagnose saved termination | Show lifecycle reason | Does not replace tool cancellation/release facts | K+S |
| `output_complete` | Decide need for output observation | Show collection completion | Not raw availability or page completeness | K+B |
| `settlement_detail` | Distinguish service endpoint retirement failure | Show specific saved settlement issue | Not inferable from process state alone | K+S |
| `wait` | Determine this live shell is itself waiting | Show nested wait actor | Absent without a live matching registration, not a generic process label | K+J |
| `wait.operation_id` | Identify observed wait, not its target | Correlate wait operation | Different from get operation and work ID | K+S |
| `wait.accepted_at` | Place wait admission on timeline | Show wait start | Not shell launch time | K+T |
| `wait.timeout_ms` | Interpret wait budget | Display configured budget | Not elapsed shell time | K+N |
| `wait.condition_count` | Detect additional unseen conditions | Display total watched | Cannot count from first condition alone | K+N |
| `wait.first_condition` | Inspect the first typed dependency | Show first target and optional cursor | Not the whole conditions list; tagged fields below | K+J |

`ShellDetails` does **not** carry `ended_at` or `wait_release_outcome` on this baseline.

**`shell read` (`result`) and `wait` shell `output_tail` (same `ShellOutput` DTO).**

| Field | Model decision | Direct client use | Duplicate, derivation, or loss without it | Approx. bytes |
|---|---|---|---|---|
| `execution_id` | Verify page belongs to selected execution | Bind log page | Outer shell ID differs; in a tail the enclosing shell snapshot repeats target ID | K+U |
| `text` | Inspect decoded evidence | Render log | Not reproducible from raw count or state | K+S |
| `segments` | Attribute spans to stdout/stderr if requested | Render channel-specific text | Combined text alone cannot recover channel boundaries | K+J |
| `segments[].stream` | Identify stdout vs stderr | Style/filter stream | Not derivable from offsets | K+S |
| `segments[].start_byte` | Locate decoded text span start | Slice log | Stream name is insufficient | K+N |
| `segments[].end_byte` | Locate decoded text span end | Slice log | Not necessarily adjacent to a next segment | K+N |
| `encoding` | Continue with same decoder; interpret text | Show effective encoding | May be saved default, not in request; cursor is opaque | K+S |
| `cursor` | Continue exact read or `shell_output` wait | Keep opaque position | Neither byte count nor other cursor families can reconstruct it | K+S |
| `raw_bytes` | Track actual page progress/read size | Byte accounting | Decoded UTF-8 length need not match | K+N |
| `oldest_sequence` | See retention boundary when reported | Diagnose log gaps | Not the continuation cursor | K+N |
| `stdout_start_offset` | See retained stdout start when reported | Report prefix loss | Cannot calculate from page length/decoded text | K+N |
| `stderr_start_offset` | See retained stderr start when reported | Report prefix loss | Independent of stdout offset | K+N |
| `output_complete` | Know collection status; still follow cursor for unread bytes | Mark completed collection | Often repeats enclosing wait shell flag, but not EOF or proof of success | K+B |
| `decode_errors` | Avoid treating undecodable text as exact bytes | Mark decode errors | Replacement text may not prove decoder error | K+B |
| `tail_skipped` | Know prefix wasn't read | Mark bounded suffix | Not expiry or lost decoder context | K+B |
| `decode_uncertain` | Qualify decoder context at suffix start | Mark uncertain suffix | Neither actual decode errors nor proof of retention loss | K+B |

**`wait` (`result`) for shell conditions**, including shell observations attached to a mixed `thread_settled` wait. Other target kinds retain their existing schemas. [CLI guide: wait snapshots and distinct cursors](https://github.com/tya5/shellboy/blob/046bdb3d442ebd3f2e2f845f308bc070db71ee57/docs/guides/cli-reference.md#L1126).

| Field | Model decision | Direct client use | Duplicate, derivation, or loss without it | Approx. bytes |
|---|---|---|---|---|
| `status` | Distinguish satisfied, timeout, cancelled/interrupted, recovery, unavailable | Show observation outcome | Not target state or success | K+S |
| `matched` | Find which conditions were satisfied | Show matched conditions | Snapshots alone don't prove match, especially byte-cursor conditions | K+J |
| `reason` | Explain why wait ended, often targets continue | Display reason | Status partly overlaps; prose adds the configured deadline or guidance | K+S |
| `hint` | Use next-step diagnostics when provided | Present wait admission guidance | May add information not in status | K+S |
| `admission_wait_ms` | Diagnose consumed wait budget | Observe admission contention | Not target elapsed or an observation witness | K+N |
| `admission_refusals` | Diagnose contention separately from target status | Count refusals | Nonzero doesn't prove no later admission | K+N |
| `settlement_cursor` | Continue Thread observation only | Save correct cursor | Not issued for shell-only wait; cannot replace shell byte cursor | K+S |
| `snapshot` | Look for actual observation, not wrapper success | Consume typed observation | An empty response may mean no owner observation | K+J |
| `snapshot.conditions` | Find exact watched shell entry | Render target rows | Matched list does not include all observed live shells | K+J |
| condition `type` | Distinguish requested `shell_ended`/`shell_output` or snapshot `shell` kind | Decode tagged union | A snapshot `shell` does not identify whether output or exit was requested | K+S |
| matched `execution_id` | Match exact observed work | Associate condition to target | Repeats ID in corresponding shell snapshot but identifies satisfaction, not just observation | K+U |
| matched `cursor` | Identify shell-output condition that was evaluated | Correlate condition | Echoes **input** position, not a newly issued output cursor | K+S |
| shell snapshot `execution_id` | Select exact result among mixed targets | Bind outcome | Same target as request/match, not outer CLI process | K+U |
| shell snapshot `run_id` | Identify saved owner Run when present | Link owner | Not computed from state or target ID | K+U or 4 |
| shell snapshot `state` | Determine target still live or terminal | Show observed lifecycle | Wait status/exit is independent | K+S |
| shell snapshot `exit_code` | Read target exit, including null | Show target outcome | Outer exit and `satisfied` are not target exit | K+N |
| shell snapshot `output_complete` | Qualify collection independently | Show output readiness | May also be in tail DTO; needed when no tail | K+B or 4 |
| shell snapshot `unavailable` | Distinguish removed/unavailable target | Mark unusable target | Overall unavailable doesn't identify the affected row | K+B |
| shell snapshot `notice` | Know wait ended while target remains live | Show non-stopping semantics | Liveness also in state, but loses immediate explicit guidance | K+S |
| shell snapshot `output_tail` | Inspect useful bounded suffix; continue from its cursor | Display snapshot/output | Not full output or recoverable from exit; shared 16 KiB raw budget | K+J |
| shell snapshot `output_tail_unavailable` | Distinguish expiry from budget exhaustion | Explain no tail | Absence alone conflates live, unavailable and exhausted; budget miss permits exact later read | K+S |
| `snapshot.changes` | Inspect saved Thread settlement observations in mixed wait | Render Thread changes | Not a shell byte cursor or a complete history scan | K+J |
| `snapshot.more` | Continue matching Thread changes | Page changed entries | Nonempty page doesn't imply a next one | K+B |
| `snapshot.thread_unavailable` | Distinguish unavailable Thread observations | Mark missing Thread side | Overall status may mask this detail in a mixed wait | K+B |
| `snapshot.conditions[].owned_shells` | See live shell dependencies of watched Thread/Run | Explain unsettled Run | Not implied by a completed Turn; bounded 16 rows | K+J |
| `owned_shells[].thread_id` | Bind dependency to selected Thread | Link Thread | Must not infer from list order | K+U |
| `owned_shells[].run_id` | Bind dependency to live Run | Link Run | Not derivable from Thread | K+U |
| `owned_shells[].execution_id` | Inspect/wait on exact shell | Link shell | Cannot derive from Run | K+U |
| `owned_shells[].elapsed_ms` | Judge observed dependency duration, not a timeout | Display age | Not the wait duration | K+N |

For `wait.first_condition`/`matched[]`, the `WaitCondition` union also supports non-shell selectors `message_id`, `thread_ids`, `states`, `turn_id`, and `run_id`; these are exact input selectors, not result facts. They and all other mixed-wait fields are unchanged. The whole CLI response can be abbreviated at the **outer tool excerpt boundary**; if so use the outer execution's `output_read`/`shell read` to recover the CLI stdout before choosing a work target. Do not apply a second filter to nested stdout.

## Step 2 - Proposal for user selection (design only)

**Recommend a lean projection only for ordinary successful foreground completions.** The eligibility test is positive, not "no failure I can see": `status=exited`, `exit_code=0`, `output_complete=true`, `group_cleanup_confirmed=true`, `forced=false`, `exit_signal=null`, `reason=null`, and `wait_release_outcome=null`, all explicitly present with the expected types. Missing, malformed, non-null, false cleanup, nonzero exit, incomplete output, or unfamiliar shapes preserve the full existing projection. Running (including background/release), stopping, cancelled, error, and compacted placeholder results stay full. This keeps diagnostics visible exactly where a model may need to wait, decide about recovery, or avoid repeating side effects. Do not infer process cleanup from exit state or force flags.

For the eligible result, move these fields to exact `shellboy shell get --execution EXECUTION_ID`. No fallback search, guessed identity, automatic read, or automatic retry. Do not grant authority to stop or retry merely because the ID matches. Each move loses immediate access:

| Field moved | Loss in the ordinary-success model copy | Exact on-demand source |
|---|---|---|
| `command` | No saved command echo alongside stdout; a prior tool call shows intent, not proof of what launched. Important when two CLI results look alike. | `result.command` |
| `cwd` | No immediate proof where relative paths were evaluated; don't assume today's cwd or infer from args. | `result.cwd` |
| `thread_id` | No immediate owner-Thread cross-check when correlating or handing off. | `result.thread_id` |
| `run_id` | No immediate Run ownership check; do not assume current Run or derive it from Thread. | `result.run_id` |
| `turn_id` | No immediate exact-Turn attribution; a matching Run is insufficient. | `result.turn_id` |
| `started_at` | No wall-clock start at a glance for timeline correlation. | `result.started_at` |
| `elapsed_ms` | No immediate collector duration for reporting, comparing with a watchdog, or explaining slowness. Do not substitute wall-clock subtraction. | `result.elapsed_ms` when available; if exact historic collector value matters, inspect the retained original tool result rather than assuming a live timing read is the same. |

Keep `ended_at` in this proposal: `shell get` does not expose it. Keep `wait_release_outcome` (including explicit null for now), `reason`, `exit_signal`, `forced`, and `group_cleanup_confirmed` even in the lean success form: the savings from suppressing ordinary values are not worth changing the meaning of absence in the first cut. Keep `execution_id`, `status`, `exit_code`, `output_complete`, the bounded `output`, `output_read` verbatim (including its cursor), the outer provider call pairing, and any warning. No changes to compacted-result provenance, omitted-output hints or cursor behavior. The exact ID plus retained result body are necessary even for a `shell get/read/wait` wrapper: the wrapper can exit 0 while its target failed, remains live, was unavailable, or was never observed.

**User choice:** (A) keep the current model projection and avoid an extra lookup when verifying launch identity, or (B) select the ordinary-success projection above. The cost of B is one additional exact read when launch evidence or timing is needed, not loss of stored evidence. For a row with three UUID owner fields, those three keys and values account for about 145-148 inner JSON bytes; command and path lengths vary, and start/duration add one timestamp plus one integer and their keys. This is arithmetic from field text, not a token, latency, or workload savings claim. Do not choose a broader drop policy until the user explicitly accepts the diagnostic tradeoff.

**If selected later:** apply one model-bound projection to positively identified saved shell tool-result items before provider framing and model-input budgeting, on both new requests and replay; never mutate the saved item. Do not infer the item type by parsing arbitrary stdout or applying a generic JSON filter. In particular, leave `shell get/read/wait` CLI stdout untouched: explicit readback must not itself trigger more readback by stripping the requested fields. Retain saved History, CLI/IPC responses, tool grouping/cancellation, authorization, and raw retention. Update the agent guide's launch comparison to say: when a lean result lacks the echo, fetch by the enclosing tool ID and verify command/cwd/owner before using that evidence; the inner CLI result's execution ID is still the work ID. No new key, setting, read endpoint, provider dependency, or background operation.

**Acceptance design, not run:** compare a saved full tool item and its model projection for ordinary success, preserving stdout including a nested CLI response; show abnormal outcomes/unknowns and original prerequisites remain unchanged. Cover running/released vs terminal, nonzero or signalled work despite wrapper success, incomplete output vs omitted excerpt, false/unavailable cleanup, cancellation before spawn, and exact get/read/wait recovery including byte cursor and compaction. Confirm fresh/replayed inputs make the same projection while saved History and client/CLI facts stay complete. No implementation before user choice.
