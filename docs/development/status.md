# Development status

## Core v0.35.0 publication (#825)

Core v0.35.0 was published on 2027-01-02 UTC at tag `4ffb6766`. See the [release Issue](https://github.com/tya5/shellboy/issues/825). No installed Core on a real data directory was checked.

- **Published:** [v0.35.0](https://github.com/tya5/shellboy/releases/tag/v0.35.0) tags `4ffb676683fc61cc932625e81540fcfbc8810419`, whose [source CI run 53266194849](https://github.com/tya5/shellboy/actions/runs/53266194849) passed. [Release run 53280100588](https://github.com/tya5/shellboy/actions/runs/53280100588) published the candidate of run `53271084127`. The six public files are byte-equal to the candidate; the SHA-256 of `SHA256SUMS` is `f9bdd1babfe2c3fa15b9d48c2445924764325f04ea023c38938c4947629683eb`, and that of the macOS arm64 executable is `839cc966b42d6195eef777049df9476fc8c7c418e0535d57a73fddc875bab4dc`. [Installers against the public release](https://github.com/tya5/shellboy/actions/runs/53280199714) passed on Ubuntu, macOS, Windows PowerShell and `pwsh`. Before publication, the synthetic macOS arm64 upgrade from v0.34.0 to the candidate passed (schema 108 before and after). Not tested: Threads on an external agent connection across the upgrade, a real provider or real data, and the upgrade on Linux and Windows.

## Core v0.34.0 publication (#817)

Core v0.34.0 was published on 2026-12-31 UTC at tag `b375cd88`. See the [release Issue](https://github.com/tya5/shellboy/issues/817). No installed Core on a real data directory was checked.

- **Published:** [v0.34.0](https://github.com/tya5/shellboy/releases/tag/v0.34.0) tags `b375cd88bf7d74322ec863c1b93df6e711bbe700`. [Release run 53058442374](https://github.com/tya5/shellboy/actions/runs/53058442374) published the candidate of run `53015031317`. The six public files, fetched without sign-in, are byte-equal to the candidate; the SHA-256 of `SHA256SUMS` is `75609a51b169e3e389c2b110e5b42511f1ff75a5a9159a49e863872ad4723da5`. [Installers against the public release](https://github.com/tya5/shellboy/actions/runs/53058544326) passed on Ubuntu, macOS, Windows PowerShell and `pwsh`. Before publication, the synthetic macOS arm64 upgrade from v0.33.0 to the candidate passed (schema 108 before and after). Not tested: Threads on an external agent connection across the upgrade, a real provider or real data, and the upgrade on Linux and Windows.

## Core v0.32.0 publication (#788)

Core v0.32.0 was published on 2026-12-28 at tag `86deb0f6`. See the [Core v0.32.0 acceptance record](../validation/acceptance.md#core-v0320-release-readiness). No installed Core on a real data directory was checked.

## Recent main landings (#790-#792)

- **Candidate copies (#790):** Equivalent live release-candidate copies are accepted; corruption testing uses one eligible candidate copy.
- **Upgrade fixtures (#791):** Unreachable upgrade schema choices are removed, the Unix-only witness requirement is documented, and tests own and reap explicit `serve` processes.
- **Cold-start benchmark teardown (#792):** Cold benchmark owners stop through instance-bound shutdown and are observed to exit; stale diagnostics are retired. Linux run `52284568057` witnesses successful cold starts only, not failed ones.

## Core v0.31.0 preparation

- **Feature release:** The release branch holds v0.30.1 and the changes on main since it: an agent Thread stopped by its plan's usage limit resumes once at the reset the agent reported (#737), the agent's own model names, accepted options and context use (#739, #745), `thread list --roots` (#732), the handler admission and stderr facts (#742, #733), the lighter index status read (#740, #743), the TUI header and History baseline fixes (#747, #694), agent tool calls saved without waiting for other calls (#757), a Run kept for its usage-limit reset that is no longer recorded as stopped when Core restarts (#768), a Run recorded as stopped, not completed, when Core shutdown ends its background work (#759), four duplicate integration tests deleted (#756) after the slowest CI tests were measured (#754), and `scripts/check-release-upgrade.py` checking an upgrade from v0.30.1 (#766). Native IPC moves from 132 to 136 and the CLI contract from 1 to 2; owner DB schema 105 is unchanged and there is no migration. The version is 0.31.0 in `Cargo.toml` and `Cargo.lock`, and the release notes are `docs/release-v0.31.0.md`. This is release preparation, not a tag or publication; hosted 3-OS qualification of the release commit is pending, and the readiness record is in [acceptance](../validation/acceptance.md#core-v0310-release-readiness).

## Core v0.30.1 preparation (#741)

- **Fix release (#738, #741):** The release branch holds v0.30.0, the documentation commit on main, and the handler admission fix: an agent handler's own requests are admitted under a per-handler bound of 4 instead of the shared `ordinary` and `wait` classes, so client load cannot refuse a running Turn's writes. Native IPC stays at 132, owner DB schema 105 and CLI contract 1. The release notes are `docs/release-v0.30.1.md`. This is release preparation, not a tag or publication; hosted 3-OS qualification of the release commit is pending.

## Recent main landings (#700-#730)

- **Reliable tests and lifecycle boundaries (#700-#703, #708-#709, #711, #716-#717):** The wall-clock test sweep and timing guard replace deadline-driven witnesses with causal observations; serving, shutdown, recovery, and test-shard behavior have additional exact lifecycle coverage. CI runner reports and the summary-race witness are also resolved.
- **Agent Threads and handoff (#713, #715, #720-#721, #725-#730):** Agent-owned background work can wake its Thread, Core renders delegated agent instructions, and delegated sessions report their own handshake capabilities. Agent Turn failures are typed; external tool history carries descriptions; long one-shot commands are documented; and capable handlers can receive mid-Turn input through the declared steering contract.
- **Committed reads and attachments (#704, #714, #718-#719, #722-#724):** Attachment and Outputs continuations remain valid across unrelated History appends, accepted calls settle when their owner disappears, and managed draft attachments use Core-issued IDs. Thread detail revisions advance on cwd changes, layer mutations are fenced by registration identity, and agent usage counters are documented.
- **Storage and startup (#710, #727):** Shared Cargo target reuse is documented as unreliable local evidence across worktree switches. Migration review now checks upgrade reads against existing rows, with a required reason for each such read.
- **Docs and release preparation (#705-#707, #712, #699 follow-up):** Agent guidance now covers document review images and reply rendering; the working-instructions wording describes Core behavior. The v0.29.0 and v0.30.0 release preparations are on main; no publication is implied.
- **Outputs and protocol (#698-#699, #729-#730):** Change events carry committed artifact and attachment facts for subscribed readers; the migration/recovery work updates saved attachment ordering and dirty-unit verification; delegated tool-call descriptions are preserved in history. Mid-Turn input follows the approved capability boundary.

## Split macOS library tests (#717, branch task/core-717-split-harness)

- **Harness split by test prefix (#717):** `scripts/test_shards.py` can split one harness across shards by libtest name prefix; macOS gets a third shard running `lib:shellboy`'s `control::` tests. The runner checks that the filters select exactly the planned part, so each test runs once per OS. Expected job times are in [setup](setup.md#locate-a-native-test-failure-623-629-717); hosted qualification is pending the landing batch.

## Recent main landings (#694, #695, #699)

- **Saved-title refresh witness (#694):** The attached-TUI regression test now waits on committed Thread settlement while replacement History is held, proving the updated title appears without extending deadlines or adding retries.
- **Proactive response fault witness (#695):** The test now waits until the first provider request proves driver registration before exercising the EOF case, preserving exact saved-attempt and POST-count checks without sleeps or longer timeouts.
- **Core v0.28.0 preparation (#699):** Main now contains the approved release cut's version, release notes, and acceptance record for IPC 123, DB schema 102, and CLI contract 1. This is release preparation, not publication or host acceptance.

## Recent main landings since #667

- **Provider and delegated execution (#661, #663, #665):** Reply reconciliation keeps canonical provider items while projecting compatible text for display; delegated handlers are isolated by connection and Thread. Agent Turns can start Run-owned background shells through the CLI with an accurate agent preamble.
- **Retry and request recovery (#666, #668):** An explicit human retry can make one request past a saved local usage-limit block. When a provider rejects new content for request-dependent reasons, Core replaces the added non-text payload with a recorded error and description rather than leaving the Thread stranded in recovery; policy refusals still stop for the person.
- **Bounded interactive reads (#662, #669, #676):** History Branches and Status reads use indexed, bounded paths on long-lived data. Status candidate walks are capped by page size and preserve scoped watermark and tie ordering.
- **Attachment handling (#671-#673, #679):** Inspection projects each source once and carries typed slot dispositions; replay distinguishes changed content from unsupported format and verifies bytes before reuse. Delegated attachment grant placements are bound before attempt admission. Witnesses retain behavior checks without private row-count assertions.
- **Cancellation and shell rows (#678, #681):** `thread.size` cancellation now has an authoritative admission point, so a stop arriving before registration is honored. Status Work items include bounded shell descriptions and commands so clients can render rows from one response.
- **History branch marks (#690, #691, #697):** Deleting a parent publishes surviving children whose marks changed. Branch-mark reads now answer one indexed ordinal range for a viewport, replacing the earlier span request and keeping the response bounded.
- **Migration tooling (#685, #696):** Migration registration, fresh-schema bootstrap, and history validation share generated inventory; the migration preview gate no longer starts a nested Cargo build.
- **Test reliability (#664, #675, #677, #680, #682-#684, #687, #692-#693):** Flaky timing and ordering witnesses now synchronize on the relevant public state or controlled events, covering background-shell notification, recovery, retry, inspection, and shutdown behavior without relying on wall-clock speed or dropped diagnostics.

## Recent main landings (#660, #667)

- **Public streamed-text boundary witness (#660, follow-up to #651):** A public wait witness now verifies partial live publication and exact continuation into the saved row under the same identity, including terminal overflow. It strengthens regression coverage without changing production behavior.
- **Attachment source selection (#667):** Attachment registration and startup backfill maintain immutable source hashes as indexed facts, avoiding repeated parsing of large request manifests during selection. Replay verifies current bytes before reusing an attachment, preserving its original position and visible omission behavior when the source changed or is unavailable.

## Recent main landings (#651, #655, #657)

- **Retained streamed text (#651):** Text deltas already shown to the person now commit as the attempt's commentary when it resolves to a tool call, or as its reply when it resolves to a reply. The committed node carries the live identity for in-place replacement; unpublished text is not retained.
- **Unfiltered selected execution facts (#655):** `events.wait` can opt into one authorized Thread's execution facts without narrowing ordinary delivery for other Threads, so clients can keep a single shared wait lane.
- **Named page continuation fence (#657):** Continuation pages now carry a comparable fence with the shared wait, allowing clients to reconcile a "Show more" response against concurrent named changes without exposing cursors or adding replay.

## Named page fence coverage in shared waits (#652)

A single `events.wait` can now report whether a named page fence has been crossed, so a client can safely join its page baseline to the shared change stream without decoding opaque cursors or opening a second wait lane. The bounded comparison distinguishes named facts before and after the fence while preserving ordinary coverage for other consumers; it adds no replay or retained images.


## Selected Thread execution facts (#650)

An opted-in `events.wait` for one selected Thread can now deliver its committed current Run/Turn identity and saved recovery state on the existing owner change cursor. This lets clients update Stop and recovery views without a shared detail refresh; exact `thread.get` remains the bounded baseline and repair path after initial load or a coverage gap. The image is scoped, bounded, and not retained for replay.


## Named Inbox request facts (#649)

Successful human-addressed request transitions now publish bounded, typed facts keyed by message ID and exact recipient, including receipt and reply disposition. Opted-in Inbox readers can update from the shared change cursor rather than rereading pages on every Thread hint; scoped coverage loss still calls for a bounded page read. Core does not infer answers, send bodies, or revocations.


## Fenced Active membership updates (#646)

Core can provide a fenced owner-wide Active baseline and publish committed membership transitions with bounded Thread summaries on the existing change stream. Clients can maintain Active membership without restarting a full walk for each change; if coalescing or a gap makes continuity uncertain, they resync from a bounded baseline.


## Thread detail revision in summary images (#647)

Thread summary after-images now carry a monotonic detail revision, advanced transactionally when saved settings or overrides actually change. Clients can compare the revision to decide when to reread Thread details; unchanged settings do not advance it, while derived fields continue to follow their own facts.


## Recent main landings (#642, #644, #648)

- **Committed History after-images (#642, slice 1):** Eligible pending event waits can receive bounded committed History append images with their node identity, avoiding an immediate `history.window` reread. Images follow the existing change clock and gap rules; uncommitted text remains on its live path.
- **Consistent CLI owner routing (#644):** An explicit owner selector routes the whole command to that owner's endpoint rather than inheriting a conflicting live-owner socket. Origin is qualified separately, avoiding accidental writes to another owner's data.
- **Bounded stdin wait conditions (#648):** `wait --conditions-stdin` accepts up to 4,096 conditions and 1 MiB, rejects combining stdin with inline JSON, and returns matches through the existing any-of wait contract. The CLI witness checks exact Ask IDs and saved reply dispositions.


## Core v0.27.0 release

No Core Issues landed in this interval. Core v0.27.0 is published; the release notes and publication guide now reflect the tagged release.


## Bounded Thread summary after-images (#638)

An eligible pending `events.wait` can receive a bounded canonical `ThreadSummary` image with a committed Thread-change hint. Clients can update an already-loaded same-scope row without an immediate read; images are neither cached nor replayed, and hints without an image do not imply deletion. The change clock remains the ordering source, with bounded reads needed to establish a baseline or recover gaps. History, files, child totals, and client-specific payloads remain outside the image.

## Uniform live-to-History identity (#637)

Every live event that becomes a saved History node now carries the exact node identity clients use to reconcile it, including attachment input status and exclusion notices. Clients can replace the live item with its committed History row by identity, without guessing or showing duplicates; the event stream remains bounded and ordered by Core's change clock.





## Recent main updates (#631, #633)

- **Shorter CI tests (#631):** The #629 cleanup continues by removing or simplifying remaining slow internal witnesses while retaining small public-outcome checks and controlled-clock behavior; the goal is to keep tests to a few seconds without skipping coverage.
- **Publication practice (#633):** The release guide now reflects the recorded hosted three-OS qualification and batched landing flow, including the macOS database-observation job, rather than requiring a redundant full local check.


## Delegated agent session continuity (#632)

When a delegated Turn starts a fresh backend session despite an existing binding, Core records a notice after the answer. A failed session load is reported as a typed failure instead of silently falling back to a new session.



## Recent main landings (#629, #630)

- **Faster native test checks (#629):** Expensive synthetic-size, timing, and step-budget witnesses have been replaced with small outcome-focused tests. Native CI shards are derived from Cargo metadata and balanced using measured harness timings; retry and restart witnesses wait for the exact Run they exercise. No tests are skipped and job limits are unchanged.
- **Live reply after attachment edits (#630):** The regression witness follows an already-accepted attachment through the next Turn boundary and verifies the original live reply reaches adoption at its existing position.


## Recent main landings (#622, #624, #625, #627, #628)

- **Stable conversation rows (#622):** Live answers and saved replies share a Core-assigned row identity and position, so clients replace the live row in place; queued inputs receive their position when consumed.
- **Reported agent selection (#624):** A delegated Turn can retain the model and effort the agent actually used, separately from the person's requested selection.
- **Agent authentication label (#625):** Connection checks can display a bounded, opaque handler-reported authentication label without Core-specific agent mappings.
- **Fresh reply placement (#627):** Attachment-removal commits now refresh the selection-revision witness used to qualify live reply positions, avoiding stale placement facts.
- **Scoped child recovery (#628):** Recovering an unowned child updates its details without reloading the selected parent conversation.


## Recent main landings (#614, #617, #623)

- **Settings preconditions (#614):** Connection tests and settings/credential changes can be bound to the exact configuration snapshot read by the client, refusing stale operations before provider calls or writes.
- **Scoped child recovery (#617):** Recovering a child Thread refreshes child details and parent counts without reloading the currently selected parent conversation.
- **macOS test-shard balance (#623):** The macOS qualification shards are rebalanced using measured test timings, preserving the existing job limit and test coverage.


## Recent main landings (#618, #619, #621)

- **Agent-only setup (#618):** An external-agent connection can be the default without a model API connection or `default_model`; agent-declared model options remain optional.
- **Collapsed child counts (#619):** Filtered `thread.list` rows include each Thread's direct child count, so clients can show counts without expanding the parent or loading the whole list.
- **Adopted answer publication (#621):** Core publishes the adopted-attempt event only after the History commit and includes bounded saved response-node IDs, so clients can replace live previews from durable readback rather than timing guesses.


## Recent main landings (#607, #620)

- **Conversation answer continuity (#607):** The TUI applies replies against the owner's selected conversation cut, preserving the answer across the streaming-to-committed transition instead of briefly clearing it.
- **Actionable agent failures (#620):** Failed delegated Turns expose a typed reason, such as authentication required, unsupported model/effort selection, or agent exit, without relaying raw agent text.


## Status since the previous update

No additional Core Issues have landed since #612. Main has since expanded the external-agent model reference and added user-facing setup and diagnostics guidance.

## External agent delegation (#612)

A person can configure an external agent connection for a Thread and delegate one Turn at a time. Core retains ownership of the Thread, Run, Turn, History, and reply duty; the handler manages the native agent session and reports its work through Core.

## Recent main landings (#597, #598, #603, #611)

- **Instruction layers (#597):** Owners can enable or disable registered layers; capture records the selected membership, and committed changes publish configuration hints.
- **Thread prune (#598):** People can inspect a bounded, read-only prune preview and explicitly confirm the exact revision-bound deletion; recovery remains bounded and restart-safe.
- **Owner status paths (#603):** External status reports resolved owner paths, enabling clients launched from another working directory to identify the active owner.
- **History working directory (#611):** Core records the adopted Turn working directory and uses exact history frames with bounded body text for history readers.


## Release version preflight (#595)

Release, candidate-installer, and upgrade checks now share an exact executable
version verifier, using the selected source's IPC schema. The v0.24.0 tag and
release gates are unchanged; this fix did not dispatch a release.

## Core v0.24.0 release candidate (#594)

The v0.24.0 release notes and readiness record are prepared on main. This is
not a published release: candidate CI, packages, installation, upgrade,
rollback, and physical-host checks remain outstanding.

## Interrupted-work startup discovery (#593)

Startup now begins interrupted-work recovery from indexed pending Runs, Turns,
recovery candidates, capture headers, and Waits instead of probing every Thread
and scanning the event table. What counts as interrupted work is unchanged.

## CLI contract version (#592)

Programs that depend on Core's documented CLI behavior can query its independent
contract number and require an exact match before dispatch. Native IPC changes
do not change the CLI contract unless the documented CLI behavior also changes.

## Exact-set Thread deletion CLI (#588)

The CLI binds the existing exact-set owner preview and confirmation operations.
The literal IDs and saved marker cross the existing IPC boundary unchanged.
There is no model-tool binding or change to the deletion policy.

## Recent main landings (#587, #588, #589, #591)

- **Named asks (#587):** A named recipient can explicitly ignore an ask; the existing
  Thread reply behavior is unchanged.
- **Exact-set Thread deletion (#588):** The CLI previews and confirms deletion of the
  same literal Thread ID set; details are recorded above.
- **Artifact content (#589):** Core no longer relays artifact contents, while artifact
  metadata remains available.
- **Shell readback test (#591):** The exact IPC witness now uses timestamps relative to
  the test run, so calendar aging cannot expire its retained output; product behavior
  is unchanged.

## Recent main landings (#582, #586, #590)

- **Instruction layer reads (#582):** The CLI and owner clients can read bounded pages
  of one currently declared instruction file. Core resolves the source; this is not an
  arbitrary path read.
- **CLI attachment sends (#586):** `message send` can include files with text in one
  atomic submission, using the selected owner's existing transfer and limits.
- **External terminal agents (#590):** Core bundles a guide, a thin skill entry, and
  optional shell and PowerShell Stop hooks for working with named asks. The POSIX hook
  was exercised; PowerShell and vendor sessions remain unverified.

## Native draft file transfer (#573)

The existing native transfer accepts named files as well as images. It commits
original bytes into the existing managed store; normal send preparation still
controls delivery. The existing clipboard retention settings cover both kinds.

## Draft image transfer (#571)

The existing native transfer stores original PNG, JPEG, GIF, and WebP bytes
with format-matched extensions. All four use the existing managed image pins,
retention, and collection; there is no new CLI command or persisted state.

## Current main

Core v0.19.0 is published (IPC 61, owner database migration 79).
Core main includes IPC 95 and uses owner database schema 87. See the
[v0.20.0 draft release notes](../release-v0.20.0.md),
[release readiness table](../validation/acceptance.md#core-v0200-release-readiness),
and [effective specification](../design/effective-spec.md).

- **Terminal and owner:** #311 landed. The TUI attaches to the selected owner or
  starts a detached one on confirmed absence. Quitting the TUI does not stop the
  owner. Relaunch restores the saved draft and view; losing the owner does not
  silently reconnect or resend. Wait cancellation does not stop the target.
- **History and view state:** #459 landed typed display truncation and omission.
  #450 items 6/8 landed byte-accounted inactive Thread views and exact clipboard
  target retention. If a draft save's anchor expires, the draft can still be
  saved while the previous view position is preserved. #483 and #486 landed
  test-only replacements or removals, not changes to those behaviors. #476 landed
  open-only, byte-accounted popup rasters.
- **Raw shell retention:** #481 item 1 stores raw retention markers on shell
  execution rows. Bounded settlement retires collected superseded schedule and
  service executions without a startup sweep and preserves the latest execution.
- **Docs, artifacts, and commands:** #479 landed owner configuration operations
  for Docs sources. #467 landed search/read fingerprints. #457 landed universal
  acceptance of the global operation ID flag, artifact MIME inheritance and
  page limits, and typed refusal of Thread self-waits. #421 Unit 1 names the
  `change_cursor` and `settlement_cursor` separately; the shell byte cursor is unchanged.

- **Compaction policy (#542):** owner-wide `[compaction].auto_at_tokens` and
  `summary_max_chars` are removed. Unset connection/Thread values use built-in
  defaults (200,000 tokens and 20,000 summary characters); legacy global keys
  are explicitly refused. See the #542 implementation branch and acceptance
  record for check status.

- **Windows headless shutdown (#545):** `serve` routes delivered console
  controls through the existing owner close path. Detached children still use
  IPC; the TUI's keyboard and native close handling are unchanged.

## Restart point

Start from published `origin/main` and use [#463](https://github.com/tya5/shellboy/issues/463)
for release decisions. Preserve the [exact-SHA hosted results and outstanding
acceptance checks](../validation/acceptance.md#core-v0180-release-readiness).
Do not treat branch CI, a scripted PTY, or a synthetic viewport as release acceptance.

Earlier checkpoints and branches are in the [development history](status-history.md).

## Received asks by reply state (#520)

`message list` can select open duties or terminal asks in a received inbox.
Rows use the saved reply facts returned by `message get`. The wire change is
numbered at landing. See the [validation record](../validation/acceptance.md#received-asks-by-reply-state-520).

## Owner Docs registry (#553 step 1)

The running owner stores global Docs registrations. Startup copies legacy TOML entries and the receipt together without changing the file. See [acceptance](../validation/acceptance.md#owner-docs-registry-553-step-1). Instruction migration and launch-scoped registrations are separate steps.
