# User Guide

[Guide index](README.md) · [Configuration and installation](configuration.md) · [TUI controls](tui.md) · [日本語](user-guide.ja.md)

Shellboy is a terminal application for conversations and model-directed shell work. The TUI connects to a separate Core process for the data directory, starting it if needed. External `shellboy` CLI commands connect to that same process. Closing the TUI leaves Core running; see [Stop Core and confirm it exited](#stop-core-and-confirm-it-exited). For model conversations, configure a compatible endpoint and model ID (Responses by default, or explicit Chat Completions per connection). Provide an API key only if the endpoint requires one. You can read guides with `shellboy docs list` before configuring anything, and use the document-search CLI `shellboy rag` independently.

Before granting model-directed shell access, read the [safety model](#safety-model).

Grouped `usage get --group-by day|hour|thread` also shows summary (compaction)
usage separately from `model_attempts`, plus a combined token total. The summary
section reports compaction request count and provider-reported
input, cached, cache-creation and output tokens. Period buckets use the time the
first summary request was sent. Missing measurements stay unknown, not zero;
the read starts in the selected period and may still span several pages. Follow
`next_cursor` while `more` is true. After upgrading, restart a read if its old
cursor expires. These are usage facts, not a cost estimate.


## Jump to a task

- **Reuse existing assets:** [Skills, MCP servers, and team knowledge](#bring-your-skills-mcp-servers-and-team-knowledge).
- **Start or reopen a Thread:** [First setup](configuration.md#first-setup-without-an-owner), [Windows and PowerShell setup](configuration.md#windows-shell-examples), [send your first request](#2-send-your-first-request), or [switch conversations](#3-switch-conversations).
- **Send, ask, or delegate:** [Ask and reply](#ask-and-reply), [Pending replies](#pending-replies) and [waiting for replies](delegation.md#waiting-for-replies).
- **Work with files or saved conversations:** [Attachments](attachments.md), [Windows shell notes](shell.md#windows-shell-notes), [keyword and semantic search](rag.md), and [compaction](history-and-search.md#compaction-and-spill).
- **Recover or upgrade:** [Typed failures and next actions](recovery-and-storage.md#typed-failures-and-next-actions), [check whether work was accepted](recovery-and-storage.md#distinguish-acceptance-from-completion), and [back up before upgrading](../../README.md#upgrading).

## Updating

Update the Core owner and its `shellboy` CLI together. A protocol mismatch is
rejected before the command runs; the error names both versions and which side
is older. Use `shellboy --version` for the local build and protocol, and
`shellboy status` for the running owner's build and protocol when they match.
If they do not match, use the owner's executable to query its status.

Published release notes come from `docs/release-vX.Y.Z.md` in the exact tagged
Core commit. Publication refuses missing or blank notes or a `Held:` marker;
it appends build provenance to the authored notes rather than generating them
from commit history.

## UI language and diagnostics

When history GC has run, F1 or `/help` shows a DB / GC section with its stage,
scanned work, deferrals, restarts, elapsed time, time since the last committed
cursor advance, and nodes retained because they exceeded the budget. This is a
live in-memory observation, not a completion-time guarantee.

The TUI defaults to English. Set the display language in your configuration
before starting it, then restart an already running TUI to apply the change:

```toml
[ui]
language = "en" # English; use "ja" for Japanese
```

Only `en` and `ja` are accepted. Startup uses English until the existing
configuration worker loads the configured language. Startup headings then use
that language, including the failure heading. Owner startup diagnostics such as
the reason, path labels, and suggested next step are shown in English.
Before configuration is available, terminal-adapter failures also use English.

For startup diagnostics without connecting to Core, see [recorded startup timings](cli-reference.md#standalone-commands).

For support, share relevant entries from the structured owner log (`logs/shellboy.log`); raw local crash stderr, such as an `owner.log` captured by a client, is not safe to share as is.

Language changes UI captions, explanations, command diagnostics, and generated
status notices. It does not translate or rewrite conversation text, model/tool
messages, provider errors, paths, IDs, code, copied text, or sent attachments.
CLI JSON keys/values, protocol states, and instructions sent to models stay
unchanged. A raw provider or operating-system error can therefore remain in a
different language. Slash commands, shortcuts, and confirmation actions are the
same in both languages; language selection never authorizes an operation.

- **Unknown command / 未知のコマンド**: use `/help`; command names are not translated.
- **Not accepted / 未受付**: the UI reports a queue/admission problem. Check the
  target and saved-input state before trying again; do not infer acceptance or
  completion from an error message alone. Composer text is retained where the
  notice says it was kept.
- **Refresh failed; previous captured result / 再取得に失敗・以前の取得結果**:
  a previous observation is not a claim about the
  current external state. Check the captured UTC time and last-request time,
  then use the displayed explicit refresh/reconfirmation action.
- **OSC52 copy request**: sending a terminal copy request does not prove that the
  OS clipboard was updated. For a complete-body copy of 12 characters, the exact
  notices are `OSC52: completion unconfirmed for copying the complete body (12 characters). Request sent.`
  and `OSC52: 本文全体のコピー要求を端末へ送りました（12文字・完了未確認）`.
  Copy scope and original payload are independent of the display language.
- **Force quit / 強制終了**: waiting and forced exit remain separate choices.
  Forced exit may leave unsaved data or uncollected owned processes. Restart
  and inspect interrupted work rather than assuming shutdown completed.

Some diagnostic field labels and state/revisit captions still use the shared
report wording. Their typed UI projection is tracked separately; raw values
remain unchanged.

An external-observation notice describes facts captured at its recorded time.
Changing language does not reread configuration during drawing, perform a
provider/OS probe, renew a confirmation, or repeat a request automatically.

## Conversations and work states

The following table explains the Japanese captions alongside their English meanings.
The same saved states and operations apply in either UI language.

| On-screen term | Meaning | Internal information in details |
|---|---|---|
| 会話 (conversation) | A saved container for history, working directory, and model | Thread. Parent/child conversations describe history lineage, separately from execution ownership |
| 依頼 (request) | The message you sent; once accepted, it is persisted | message. accepted/held/applied do not indicate whether an answer succeeded |
| 処理中 (working) | Preparation, model response, tool execution, or explicit waiting is in progress | Run is the work lifetime; Turn is the processing unit up to the next answer; attempt is one communication attempt |
| 背景処理 (background work) | Shell work continues after the answer | A completed Turn can coexist with a live Run. Work continues across conversation switches |
| 復旧待ち (recovery wait) | The reason is saved, awaiting a retry, new instruction, or stop decision | The Turn is in recovery_wait. The Run remains live; elapsed time alone does not resume it |

Selecting a conversation, stopping current work, and inspecting past results are different operations. “Accepted” means persistence succeeded; “answer complete” means the Turn completed, which need not mean that all work, including background work, has finished. IDs and receipts are diagnostic details. Usually you can read the state and reason, then open details when you need them.

In recovery wait, check the reason and target Run before resending a saved request. After addressing the cause, retry the same work with F8's Run retry operation or `shellboy run retry --run RUN_ID`. To stop it, use Ctrl+C or `shellboy run stop --run RUN_ID`. The TUI shows the saved reason and the available actions. Use `/models` to change the Thread’s model; changing it does not itself resume work. Type a new instruction and press Enter to resume the same recovering Turn instead of retrying the original input. Retry cannot revive a terminal Run after stopping or restarting. See [Recovery and storage](recovery-and-storage.md) for checking saved content and uncertain side effects.

Saved input waiting for the next boundary is visible above the composer and in `/queue`, including CLI/other-conversation input. Ordinary send queues and does not release a foreground shell wait. Esc closes a popup or returns from history focus first; in the unfocused conversation it interrupts only the Turn; Ctrl+C stops the Run and owned background work. Cancel unread inputs by fixed IDs in `/queue`; recover archived inputs through `/restore list` and `/restore draft ID`. Newer composer edits are preserved. See [TUI controls](tui.md) for limits and confirmation details.

## 1. Start in a working directory

First-time setup, before starting a conversation:

```sh
shellboy config init
# Open the reported config_path, uncomment one connection block, and fill in its placeholders.
# If the block uses api_key_env, set the named variable; never put keys in TOML.
shellboy config check
shellboy
```

Instead of exporting the variable, a running Core process can keep the key for you:
`printf %s "$KEY" | shellboy credentials set --connection NAME` stores it as plain text in `credentials.toml` next to the
configuration file (a variable that is set still takes priority), and `shellboy connection test --connection NAME`
asks the endpoint for its model list so you can see whether it answers. See
[store a key and check a connection](configuration.md#store-a-key-and-check-a-connection).
`NAME` is the name of the connection you uncommented.

This works in PowerShell too. Existing config files are never overwritten. Use
the same `--config PATH` for `config init`, `config check`, and starting Core when using a custom file. For commands that need Core to be running, such as `connection test` or `credentials set`, omit `--config` and pass Core's `--data-dir` if custom. For a model default connection, check uses only the model catalog, not a conversation request. For an agent default connection, it checks configuration locally without starting the handler. Core does not need to be running.
For `base_url`, write the API root (`https://proxy.example/v1`), **not**
`.../v1/responses`. See [first setup](configuration.md#first-setup-without-an-owner)
for OS paths, credentials and a keyless local-endpoint example. If a Core process was already running, it does not adopt a hand edit on its own.
See [when changes apply](#where-changes-are-saved-and-when-they-apply).


Use `/status` in the TUI or `shellboy status` in another terminal for an overview of current work. Saved IDs let you track background shells, held requests, and model requests. Include terminal work with `/status all` or `shellboy status --all`. See [TUI slash commands](tui.md#slash-commands) and [CLI connection and common syntax](cli-reference.md#common-syntax-and-connection).

First choose your terminal, OS binary, and model shell combination in [Starting on each platform](configuration.md#starting-on-each-platform). Follow [Configuration and installation](configuration.md) to build or install Shellboy and configure the connection, then run the following in a terminal. These examples use Bash/zsh.

```sh
command -v shellboy
shellboy --version
cd /path/to/project
shellboy
```

Replace `/path/to/project` with an existing working directory. If the short command is not on PATH, add the installation directory to your user PATH or invoke the binary by absolute path. Shellboy configures PATH automatically for CLI discovery in the model's shell. See [Configuration](configuration.md) for endpoint and credentials, or [Development setup](../development/setup.md) to build a source checkout.

To choose configuration and data explicitly:

```sh
shellboy --config /path/to/config.toml --data-dir /path/to/shellboy-data
```

Starting without a subcommand requires an interactive terminal. You cannot run two Core processes for the same data directory. Subcommands from another terminal connect to the running Core process; they do not start one automatically. Choose a different data-dir for an independent environment.

On Windows, local NTFS redirection and locally stored OneDrive folders are
supported. SQLite WAL needs local storage; UNC shares and mapped network drives
are refused with `details.reason=network_data_directory`. Select a local path
with `shellboy --data-dir PATH`. The final data-directory component must not be
a symbolic link. For model-shell behavior, see [Windows shell notes](shell.md#windows-shell-notes).

### Where changes are saved and when they apply

Ask **who changes it** to find where it is stored, then **what would break if it changed midway** to find when it takes effect. People and administrators normally set policy in TOML; commands save growing, per-resource state in a database. Shellboy reads externally owned inputs at their capture boundary rather than treating them as configuration. Keep secret values in the credentials file or environment, never in `config.toml` or the conversation database. Caches and indexes are not sources of truth.

| After changing something… | What to check and why |
|---|---|
| Edited `config.toml` | Run `config get` to compare saved and loaded values. Core does not watch the file; reading it does not apply the edit. |
| Used `config set` | Check `applied_to_running_owner` and `restart_required`. Adoption is not the same as changing the inputs of work already in progress. For TUI-only settings, reopen the TUI. |
| Tested a named connection | Model checks prefer the saved definition; external agent checks use the loaded definition. A check does not apply hand edits or prove an existing conversation captured them. |

For exact activation boundaries and current exceptions, see the [standing state policy](../design/state-policy.md). Adopted connection edits normally apply to the next **conversation Run**, not to an already captured Run. No command reports saved, effective, and applies-at values for every setting.

<a id="run-the-owner-separately-optional"></a>

### Run Core separately (optional)

Core saves conversations and runs models, commands, and schedules. The
TUI is a client. To start them separately, use two terminals and the same
data directory. Use the same Shellboy build for both when possible; attachment
requires an exact protocol version match. Use the same custom config if the TUI
may have to start Core. Attaching does not change a Core process's configuration:

```sh
# Terminal 1: leave Core running. Wait for the JSON "event":"ready" row.
shellboy --data-dir /path/to/shellboy-data --config /path/to/config.toml serve
# Terminal 2, from your project directory: attach the TUI.
shellboy --data-dir /path/to/shellboy-data --config /path/to/config.toml
```

You can also start the TUI on its own: it tries to attach first. If it finds no
reachable Core endpoint and the data-directory lock is free, it tries to start a detached
`serve` using the same executable. The lock check does not verify that no Core process
process exists. An attach refusal, such as a version mismatch, does not launch `serve`.
Esc, Ctrl+C, or Ctrl+Q during startup ends the client's wait;
it does not stop Core or roll back work. Explicit `serve` runs in its own
terminal; closing that terminal is not the same as closing an attached TUI.

If startup reports that the data-directory lock is held, it may show the last recorded
PID, command, Core version, and UTC startup time. Use that information to identify
Core in your system process viewer (Task Manager on Windows). Verify the
process before ending it; the recorded PID alone does not prove liveness or
identity. If no holder is shown, the lock still prevents a second Core process from
starting. Do not remove the lock file.

The startup migration markers count schema upgrade steps, not the fraction of startup time or work completed. A long step can remain on the same marker; no remaining time is estimated. When there is not enough room for the markers, only the step count is shown.

When upgrading, stop the old Core process and back up the whole data directory before
starting the new version. Startup checks the foreign-key tables affected by
audited migrations; migrations whose impact is unknown still get a full check.
An unclean previous shutdown can also trigger a separate SQLite integrity
check. No migration command is needed. To examine recorded startup timings,
use [`shellboy startup --last 5`](cli-reference.md#standalone-commands).

A new root Thread uses the startup directory as its cwd. Opening a saved Thread uses that Thread's saved cwd without overwriting it with the current startup directory. Check it with `/cwd` or F8's “会話 | 詳細” (conversation details).

### Move older Docs and instruction settings out of TOML

After the first startup on v0.23.0, run `shellboy config get` or Core-wide
`shellboy status` for the same data directory. Look for `extra_instructions_move` and
`docs_source_move`. Core copies eligible entries into the Core database; it does
not rewrite `config.toml`. If a notice says `moved_remove_from_config`, remove
only the corresponding legacy declaration from the file named in `config_path`:
the top-level `extra_instructions` key or the `[[docs.sources]]` entries.
[Notice states and file path](https://github.com/tya5/shellboy/blob/95730e57a8ad8b1cdf5c1e4a1a70f0146b1c3b25/src/config/retired.rs#L55-L95)

If the notice says `changed_after_move`, the current TOML entries were ignored;
restarting will not import them. Use `shellboy layer list --global` and `layer`
to inspect and edit instructions, and `shellboy docs source list` and
`docs source` to inspect and edit registered folders. For `not_applied_*`, keep
the affected declaration, resolve the reported problem, then restart to retry
that move. See [instruction layers](configuration.md#global-and-thread-instruction-layers)
and [Docs registrations](configuration.md#docs-source-registrations).
[Move outcome codes](https://github.com/tya5/shellboy/blob/95730e57a8ad8b1cdf5c1e4a1a70f0146b1c3b25/src/config/retired.rs#L55-L95)

### Supply files and folders for one Core launch

Pass repeatable `shellboy serve --instructions FILE` flags with absolute UTF-8
paths to instruction files, and repeat `--docs-source NAME=PATH` for named Docs
folders. Both declarations are read-only and in memory for that Core process;
restart with different flags to change them. Fresh Turns read launch instructions
in flag order after moved legacy files and before other global layers.
[Launch declarations](https://github.com/tya5/shellboy/blob/c0b388251a2c58095d9312ee1925d99566c65fc6/src/app/launch.rs#L10-L36) · [Instruction order](https://github.com/tya5/shellboy/blob/c0b388251a2c58095d9312ee1925d99566c65fc6/src/control/layers.rs#L101-L132)

### Choosing a conversation format

Connections default to `api = "responses"`. Set `api = "chat_completions"` for
an OpenAI-compatible Chat endpoint or `api = "anthropic_messages"` to use
Anthropic's native Messages API directly. Restart Core after editing the
configuration file. The [dialect guide](configuration.md#conversation-api-dialect)
contains an **unverified** Gemini example and the unavailable features. Responses
reasoning/encrypted replay is not sent to Chat, and vendor reasoning content is
unused. All real providers remain unverified: only synthetic SSE and loopback
mocks were used. Cache usage shown by `usage get` and F6 is reported fact, with
missing details unknown; F6 and `usage get` also show the request's measured
input bytes by source, which are never converted into tokens; a catalog check
cannot prove caching.

If a single proxy such as LiteLLM exposes both Responses for GPT and Messages
for Claude, define two connections. For example, use the API roots that your
proxy exposes (not the final `/responses` or `/messages` paths):

```toml
[connections.proxy_gpt]
api = "responses"
base_url = "https://proxy.example/v1"

[connections.proxy_claude]
api = "anthropic_messages"
base_url = "https://proxy.example/v1"
```

Replace the example URLs with the proxy's API roots and configure credentials
for each connection as required by that proxy.

## 2. Send your first request

A new Thread with no conversation shows the Shellboy logo with the version, model, working directory, config file and data directory beside it. On a narrow or short terminal, or while required settings are missing, it shows the plain list of facts or the setup explanation instead.

Type into the composer and press Enter to send by default. Ctrl+J always inserts a newline. Shift+Enter also inserts a newline only when the terminal supports keyboard enhancement; on unsupported terminals, use Ctrl+J. For example: “Read this folder's README and explain its structure and possible next tasks.” The model has a shell tool, so a request to modify files may run in that working directory.

The first send persists the Thread and request. “Accepted” means DB persistence, separately from completion of an answer, shell, or Run. A saved request remains even if preparation or communication fails after acceptance. Address the reported failure and explicitly retry; see [Recovery and storage](recovery-and-storage.md).

Until acceptance completes, the submitted text and attachments remain visible. Edits during that interval do not change the submission snapshot, and a late acceptance response does not erase a subsequently edited draft. If sending is refused, check the retained draft and, if attachment inputs changed, review the attachments before sending again. Pasting a long passage does not send it automatically; inspect its [collapsed display](tui.md#pasting-long-text).

## 3. Switch conversations

- `/new` or Ctrl+N opens a new draft. It is not a saved Thread until the first send.
- `/threads` opens a one-row-per-item list. Ctrl+T reopens the previous List/Watch mode for this UI process (initially List), without retaining a descendant scope or filter. Select with Up/Down and Enter. Left/Right expand, collapse, or move through parent/child relationships; typing filters the list. Details and a short conversation excerpt appear below; F1 opens full values.
- Tab in the list switches to Watch. `/threads active` opens Watch directly; `/threads descendants` or Alt+D watches the selected conversation's descendants. Enter opens a row; Ctrl+S/Alt+R confirm Run stop/recovery retry, and Alt+O reads saved output. Watch lists the same conversations as List, ordered by urgency (stopped and read ones last). Finished rows show their saved local time (`13:42 完了`, or with a date if not today; `時刻不明` if not saved), running rows an elapsed time (`4分12秒`), and an unread completion is `完了 ●`. See [Watch](tui.md#watch-work-and-descendants).
- If you know an ID, use `/switch THREAD_ID`.

Saved title, state, additions and deletions update the open list automatically while keeping selection and collapsed branches. A new row may be above your retained reading position; use Up to reach it. `再確認中` means a previously selected row is being checked after refresh. Ctrl+R explicitly reloads the list; lost notifications trigger an explained resynchronization.

Each Thread retains its own draft and reading position. Switching does not stop execution. Shells in the previous Thread continue. Background work may keep a Run live after its Turn's answer completes. See [Delegation](delegation.md) for the Thread/Run/Turn distinction.

`thread list --order created` returns newest Threads first without reordering
when their activity changes, including when filtering by query, tag, directory,
state, or archive selection. `--awaiting NAME` always uses creation order and
combines with `--query`, `--tag`, and `--cwd`, but not `--state`. Continue with
the same filters and order, even if a page is empty; only an absent cursor
ends the scan.
Every summary carries `created_at`; for Threads created before schema 54,
created_at is the earliest recorded activity. If none was recorded, it is null.
Creation order puts null last and breaks ties by descending Thread ID.

`thread list --cwd PATH` matches the saved path spelling after lexical cleanup.
On Windows, a differently cased spelling of the same folder is a different
filter value. Use the spelling returned by `thread cwds`.

### Choose the scope of a CLI list

A list does not follow the selected TUI Thread. From an ordinary terminal,
`status`, `artifact list`, and `shell list` cover the whole data directory unless you pass
`--thread THREAD`. From a model shell, `status` defaults to the calling Thread,
but artifact and shell discovery still cover the whole data directory. Schedule, service, and
context lists need an explicit Thread from the terminal and default to the
calling Thread from a model. Schedule and service lists are complete for that
Thread; context, artifact, and shell discovery may require another page.
Use `status` to discover work and `run list` or `turn list` to look up known IDs.
See [list scope and continuation](cli-reference.md#list-scope-and-continuation)
and [output framing](cli-reference.md#output-framing) before scripting a read.

### Read the conversation

Your messages form full-width bands, with the saved time at the right when there
is room. Marks distinguish input from a parent, the model itself, another model,
or Revisit. The fixed header is separate from the conversation: title and state
on the left, connection/model/working directory on the right. Long paths keep
their final portion; the original value remains available in details.

For an automatically derived header title, `名称未設定（元本文の取得範囲外）` means
that earlier source evidence exceeded the header's bounded read. Messages still
exist; inspect history or assign an explicit conversation title. The display does
not rewrite the saved title.

Model-started shells inherit Core's environment, including any API keys
exported there. `shellboy credentials set` keeps the key out of the inherited
environment if you leave the variable unset, but the shell runs as your OS user
and can also read `credentials.toml`. Neither method hides the key from the shell.
Retained shell stdout and stderr are stored without redaction. A shortened or
redacted preview does not make saved output or an export safe to share.

Each shell call has one compact row containing its command and known outcome or
duration. IDs and per-response call numbers are left to details. Successful
output starts closed; a failed call opens a short tail preview, including stderr
when retained. Opening a row requests a bounded preview, rather than loading the
whole output into the screen. An abbreviated preview keeps the real end of the
retained output. A decoding warning means the byte boundary or encoding state
is uncertain; use the original-output view for further inspection. Closing or
opening the display does not run, retry or stop the command.

| Place | Key | Action |
|---|---|---|
| Composer, with no slash completion | Tab | Focus a visible history item |
| History focus | Up / Down | Select a message or shell-call row |
| History focus | Enter / Space | Open or close the selected item inline |
| History focus | `o` / `c` | Open the selected original / copy its source |
| History focus | Esc / Tab | Return to the composer |
| Conversation | F6 / F7 | Details / links for the selected item |
| Composer | Shift+Tab | Focus visible live work above the composer |
| Composer | Alt+W | Fold or unfold the live-work section (or click its heading) |
| Live work | Up / Down; Space | Choose work; open/close the selected shell output |
| Live work | F6; `o`; Esc | Inspect the selected work; open a child conversation; return to input |

With mouse capture enabled, clicking an expandable tool-call/result or grouped
notice row opens or closes it. Ordinary user/model message rows and
received-response rows do not select or toggle on click. Use keyboard history
focus to select and open other history items. Empty-composer Up still recalls
sent messages. Opening details does not submit a new request.
Copies and originals refer to saved source content, which may contain more than
the visible preview. F6's original-text page also retains its own copy controls.

URLs and `file://` file/folder paths are opened by your terminal, not Shellboy.
In WezTerm, use Shift+click to bypass Shellboy's mouse capture; the default rules
recognize `file://` URLs. Bare paths need a `hyperlink_rules` entry; see the
[short terminal configuration example](tui.md#open-urls-and-file-paths-with-your-terminal).
In iTerm2, use Cmd+click. Bindings can vary, and the terminal and OS determine
what opens and how; Shellboy does not validate paths or launch applications.

Output previews and original pages show a UTC read time captured once per
successful read. Close/reopen a tool row to reread its output without rerunning
it. In F6's original page, O refreshes the selected source, N reads the next page
and P the first. Mutable facts and links in the visible selected-history F6/F7
item follow relevant saved changes automatically, coalesced for 500 ms with a
1-second target in an unloaded local environment. Refresh failures show stale/unavailable information; the
target is not a network/API or busy-database guarantee.

F2 freezes automatic repainting and records its UTC entry time. F2/Esc resumes
updates. Ctrl+L redraws available UI data once, while keeping F2 active and its
entry time unchanged; it does not request a fresh DB read. The displayed entry
time is therefore distinct from each preview's read time.

Routine observations appear as quiet facts at the end of the message section;
failures and recovery decisions remain prominent. The bottom rows show current
activity, pending input and concrete notices with a short help hint. Successful
operation notices clear on subsequent input; failures remain until the next
deliberate action. A completed answer can still have background work: use
`/status` or existing F8 Run/shell details to inspect it.

Choose `dark` (default) or `light` in the configuration file and restart the TUI:

```toml
[ui]
language = "en" # "en" (default) or "ja"
palette = "dark"
```

Restart the TUI after changing `language`. Stage A translates the force-quit
confirmation and terminal-width diagnostic; other screens will migrate in later
slices. User and model content, CLI output, and saved data are not translated.
The TUI measures ambiguous character width at startup; F1 help shows the result.
If the terminal does not provide consistent replies, the result is unknown and
layout reserves two columns. There is no width setting or locale-based guess.

`NO_COLOR` selects plain marks and spacing; terminals without
advertised 256-color/truecolor support use reverse/separator fallback. No color
is required to distinguish input sources or select an item.

Explicitly reading older history or selecting a history item pauses tail
following. A new-content mark appears when appropriate; Ctrl+End resumes tail
following. Background refreshes do not pause following or erase already
displayed response content. [History and search](history-and-search.md) explains
forks, request editing, search filters, provenance and direct relationships.

F8 groups actions under `この会話で` (this conversation), `よく使う` (common),
and `その他の操作` (other operations). Headings cannot be selected. Filter by
meaning, human-facing name, CLI name or related slash command. [変更] marks
saved-data changes and [制御] marks processing/control. Forms explain their
effect, ID types, initial-value sources and discovery routes (F1); Enter displays,
executes or sends according to that operation. An edited form keeps its entered
values while saved state changes. The catalogue includes operations that need Core and
standalone docs/config/RAG/exec clients; potentially costly work requires its
explicit confirmation. Results use field/value presentation.

Wheel over the top popup scrolls that popup, preserving the conversation behind
it. Outside the painted popup, at a scroll edge, or in F2 terminal selection,
wheel input does not move it. [TUI controls](tui.md#read-source-text-and-links-from-details)
documents detailed keys and copy ranges. List/Watch is available in the same
conversation browser; it is separate from F8 operation forms.

### Inspect saved usage

- Open F8 `使用量 | 合計` (usage totals), enabling children if needed, or use
  `shellboy usage get --thread THREAD_ID --include-children` (omit the last flag
  for this conversation alone).
- These are saved-record totals, not a bill or effective work time. The time
  categories overlap; unreported or unrecorded usage is shown as unknown, not zero.
- If it feels slow, look for `event=usage_totals_slow` in
  `<data_dir>/logs/shellboy.log`. Only aggregations taking at least 100ms appear.
  [TUI details](tui.md#saved-usage-details) explains refresh and snapshot behavior.

Shellboy no longer repeats unchanged request settings at each Turn and sends
shorter lifecycle notices. Saved conversations are unchanged. This is not a
limit on provider input or charges.

## 4. Change connection or model

The configured model can differ from the [selection reported by the latest ended attempt](cli-reference.md#last-reported-model-selection).

`/model` alone shows the current selection. `/models` retrieves the current connection's model list. Type to filter, select with Up/Down, and press Enter to change the current conversation's model. Esc only closes the list. Use `/models CONNECTION` for another connection. To set values directly:

```text
/model CONNECTION MODEL_ID
/effort medium
/cwd /path/to/other-project
```

Replace `CONNECTION` and `MODEL_ID` with configured values. The list comes from the endpoint; Shellboy does not embed a model or supported-effort catalogue. If the endpoint also lists embedding models, they appear too; listing is not a guarantee of conversation API compatibility. If listing is unsupported, use `/model CONNECTION MODEL_ID` directly. `/effort none` clears the effort setting; it does not instruct Shellboy to always send `none` to the model. Changing a model preserves the existing effort, so change or clear it explicitly when needed.

Changes apply to subsequent requests, without rewriting communication already sent. Changing connection or model also changes the reasoning-send epoch; returning to the original model does not automatically revive old opaque reasoning. Conversation source text remains saved.

Configured connection names are limited to 256 UTF-8 bytes. If an older config
is rejected, see [how to rename the connection](configuration.md#connection-names).

### Use an external agent connection

An external agent connection runs a compatible handler instead of calling a model HTTP endpoint.
Install the handler and follow its setup instructions, then add a named connection to `config.toml`:

```toml
[connections.local_agent]
kind = "agent"
handler.command = ["/path/to/handler"]
```

Replace the placeholder with the handler executable. Add arguments as separate strings; Core does
not interpret shell syntax or split arguments at spaces. Do not put secrets in the command.
Set `default_connection = "local_agent"` at the top of the file to make this the default;
no `default_model` is needed. New agent Threads do not use the global model default.
Leave the model unset or choose an ID the agent declares; clear an existing selection with
`shellboy thread set --thread THREAD --model ''`. Run `shellboy config check` before starting
Core if you want to validate the file, then use `config get` to confirm the owner loaded it.

- `shellboy connection test --connection local_agent` starts or contacts the handler and checks
  its handshake without sending a prompt. A launch refusal can identify a missing or non-executable
  command or a process that exited before the handshake. Check the reported facts before changing
  the configuration; a successful handshake does not prove the agent can answer.
- Add `--try-reply` only if you want to send one short diagnostic prompt, which may consume quota.
  Neither stage creates a conversation. An uncertain reply means the prompt may have run without
  a confirmed response; Shellboy does not retry it automatically.
- If a Turn fails, `shellboy run get --run RUN_ID` can show whether the agent is
  not signed in, refused the selected model or effort, exited before finishing,
  refused the request, could not accept the Turn's input, stopped at its output
  token limit or its request limit for one Turn, refused to continue, or
  returned an error code. Sign in to the agent or choose a supported model or
  effort before deciding whether to retry. Unclassified failures still show the
  generic message.
- To give the agent a fresh native session in the same Thread, for example when it has become slow,
  run `shellboy thread set --thread THREAD --agent-session-reset`, or ask the agent to run it for its own
  Thread. The Thread keeps its ID, title, parent, settings, History, and pending messages and replies.
  From the next Turn the agent opens a new session and reads earlier History on demand, starting at
  its end. What lived only in the old session is lost: the agent's own context and summaries, the files
  it had read, its todo or plan state, permission choices made in that session, and background work of
  the old process. Have the agent write a short handoff note into the conversation first. A running
  Turn finishes in the old session; a Turn waiting for recovery starts the new session when you resume
  it. If the new session cannot be opened, the Turn stops for recovery and you resume it; nothing is
  retried by itself.
- Use `/models local_agent` to see the model IDs currently published for the loaded agent
  definition, or `/model local_agent MODEL_ID` to set an ID directly. Listing does not start the
  handler. If no capabilities are published or the handler declares no IDs, the list is empty.
  A later handshake that reports a launch or protocol failure, or a handler replacement, can
  clear previously published capabilities.
- Switching a Thread between an agent and a model connection keeps its History; nothing is summarized
  at the switch. The first model request after a long agent period sends the whole History. If the
  model refuses it as too long, Shellboy omits older parts without a model request (`/restore` brings
  them back), or the Turn stops for recovery and `/compact-max` does the same by hand. If you prefer
  a summary, summarize ranges before the first request with `shellboy compact --summary --from FIRST
  --to LAST --thread THREAD` (one model request per range). Back on the agent, it reads the History,
  including any summary, with `shellboy history window`.

See [the CLI reference](cli-reference.md#stored-keys-and-connection-test-3-commands) for diagnostic
outcomes and [the handler relay](cli-reference.md#handler-stdio-relay) if you maintain a handler.

### Filter a shared proxy's model list

When two connections point to one LiteLLM proxy but use different APIs, filter each connection's list so its picker shows the intended model family:

```toml
[connections.company-gpt]
api = "responses"
base_url = "https://proxy.example/v1"
models.include = ["gpt-*"]
models.exclude = ["*-preview"]

[connections.company-claude]
api = "anthropic_messages"
base_url = "https://proxy.example/v1"
models.include = ["claude-*"]
```

The CLI, TUI, and IPC clients receive the same filtered list. An unlisted model can still be named directly on its connection. The configuration response reports whether a Core process restart is required. See [configuration](configuration.md) for pattern limits and syntax.

### Output limits

For Claude, prefer the native `api = "anthropic_messages"` mode, which keeps the
existing 32768 output-token default. If using Claude through Responses or Chat
Completions, explicitly configure the connection's `max_tokens` in its TOML
entry or with `shellboy config set --expected-hash HASH --set connections.NAME.max_tokens=N`
(hash from `config get`).
Use a value the endpoint/model supports: no automatic detection or proxy
compatibility is promised.

A connection's optional positive `max_tokens` setting maps to Responses
`max_output_tokens`, Chat Completions `max_completion_tokens`, or Messages
`max_tokens`. Unset values omit the field for the first two APIs; Messages keeps
its existing 32768 default. This is not the context window. Only set values the
chosen endpoint/model supports; Shellboy does not query a limit catalogue.

When the provider explicitly stops a Conversation reply at its output limit,
Shellboy keeps the text received so far as the answer and completes the Turn.
The answer is marked as cut off and stays in history. No tool call from that
reply runs.
If you need a longer answer, raise `max_tokens` for the Thread or connection.
Other incomplete
reasons and interrupted transport are not reclassified. Responses/Chat JSON and
streaming stops are supported; Messages remains stream-only. Avoid setting the
same native key in `extra_body` when `max_tokens` is configured: the duplicate
is rejected, not silently overridden. See [configuration](configuration.md).

### Automatic spill preference

The connection may optionally set `spill = true` or `spill = false` under
`[connections.<name>]`; there is no global `[compaction].spill` key. The built-in
default is on. To override one conversation, use:

```sh
shellboy thread set --thread THREAD --spill off
shellboy thread get --thread THREAD
```

Use `--spill on` to enable it explicitly, or `--spill ''` to clear the Thread
override and inherit from its connection/default. Leaving the flag out preserves
the current value. `thread get` shows raw `spill` (`null`, `true`, or `false`)
and the always-resolved `effective_spill`. Thread settings override connection
settings; children, forks and rewinds copy the raw setting at creation, so later
changes to the parent do not change an existing child.

Off is not a complete compaction disable: the intended policy keeps automatic
summary work and skips automatic spill stages. The effective setting drives the automatic route.

## Keep reusable procedures

Use the repository's `AGENTS.md` for that project's own procedures. Keep a
reusable skill collection in a Docs source instead; use an instruction layer
only if a short skill index needs to stay visible.

## Bring your skills, MCP servers, and team knowledge

### Skills: register once, read on demand

1. **Import into a permanent directory.** Copy the skill folder, including its
   `SKILL.md` and supporting files, from the repository or unpacked archive into
   your skills directory. Keep all skill folders under that one directory. Never
   register a temporary checkout or extraction path.
2. **Register the directory once with Core.** Run
   `shellboy docs source add --name skills --path DIR`, replacing `DIR` with that
   directory. Later imports go into the same registered directory; do not
   register each skill separately.
3. **Find and read only the skill you need.** Run
   `shellboy docs search --source skills --query 'release checks'`, then use
   `shellboy docs get --id DOC_ID` with the matching guide ID from the result.
   Docs treats `SKILL.md` as Markdown and does not execute skill scripts. Run
   a script through the shell only when the procedure calls for it.
4. **Optionally keep a short index visible.** For frequently used skills, write
   one `name — when to use — docs id` line per skill in a separate file. Register
   it with `shellboy layer add --global --id skills-index --file FILE` for every
   Thread using that data directory, or
   `shellboy layer add --thread THREAD_ID --id skills-index --file FILE` for one
   Thread. Replace `FILE` with the absolute path to the index. The layer is read
   for new Turns; keep skill bodies in Docs. See
   [instruction layers](cli-reference.md#manage-instructions-for-future-turns).

### MCP servers and team knowledge

- **MCP servers:** Configure an external MCP bridge for the server's supported
  transport (for example, stdio or HTTP). Make the bridge CLI available in the
  Thread's shell and tell the model how to list and call tools through it. If a
  process must stay running to keep the connection open, run it as a
  [Thread service](agent-guide.md#services-for-long-running-commands). Keep
  credentials in the bridge, out of commands and output visible to the model.
  Shellboy does not supply a built-in MCP adapter.
- **Team knowledge:** In a clean publishing checkout, put the documents in
  `knowledge/` and build a separate database beside that folder:

  ```sh
  shellboy rag --db ./rag.db init
  shellboy rag --db ./rag.db source add knowledge --name handbook --portable
  shellboy rag --db ./rag.db index --source handbook
  git add -- knowledge/ rag.db
  ```

  Commit only the reviewed originals and the closed `rag.db`. The database also
  contains indexed text and can retain older revisions. Do not ship secrets,
  credentials, conversation history, a personal store, or SQLite sidecars. Keep
  the folder and database together in Git; do not refresh the snapshot while a
  search is reading it. Use `--shared handbook=./rag.db` to search the snapshot
  read-only alongside your personal store:

  ```sh
  shellboy rag search --shared handbook=./rag.db --query 'release checks'
  ```

  `store` names each hit's database. If the originals are missing or a symlink
  would escape the checkout, you can still get indexed text. For semantic
  retrieval, the publisher must explicitly build a matching semantic index.
  Check `store_status`: `keyword_only` means hybrid used only saved text in that
  store; `rebuild_needed` means semantic search could not use its index. The
  consumer never rebuilds a shared store. See [RAG](rag.md).

## Ask and reply

An **Ask** opens a reply duty: Shellboy saves the question, its delivery state,
and who owes the reply. When the recipient replies to that question, the reply
is linked to it. This does not require a parent-child relationship.

| Who asks | Who receives the question | How |
| --- | --- | --- |
| Model in a Thread | You (the default `human` recipient) | `shellboy message ask --text TEXT` |
| Model in a Thread | A named recipient | `shellboy message ask --to NAME --text TEXT`; the name is not a Thread ID. |
| Model in a Thread | Another Thread on the same Core instance | `shellboy message ask --thread THREAD_ID --text TEXT`, including a Thread that is not a child. |
| Person using the TUI or CLI | A Thread on the same Core instance | `/ask --thread THREAD_ID --text "Question"` in the TUI, or `shellboy message ask --thread THREAD_ID --text TEXT` in the CLI. |

Asks to `human` or another named recipient require a model inside a Thread;
invoking `message ask` from a regular terminal or the TUI cannot use those routes.
Ordinary `message send`, including from scripts or scheduled commands, does not
open a reply duty.

For a typed Ask, read `answer_schema` with `shellboy message get --message MESSAGE_ID` and use `shellboy message reply --message MESSAGE_ID` with `--json`, `--json-stdin`, or `--decline`. Ordinary input does not close a typed Ask.

To answer a model's untyped Ask to `human`, type and submit ordinary input in the same
Thread. Shellboy admits it as the reply and closes the pending duty. A later
`message reply` from a regular terminal (no model Origin) returns `invalid_state`
(`reply is already terminal`). The asking model cannot reply to its own request:
it gets `invalid_argument` (`cannot reply to a request you sent`).

For an Ask you send from the TUI or CLI, keep the `message_id` from the
acceptance receipt. The reply does not return to your composer or appear in
`/replies` as a reply you owe. A reply to an agent's Ask goes back to the asking
Thread automatically. Read the reply state with
`shellboy message get --message MESSAGE_ID`; when `reply.state` is `replied`,
read the answer with `shellboy history read --node REPLY_NODE_ID --limit-bytes 65536` using
`reply.node_id`. A person can also observe the question with a bounded wait:

```sh
shellboy wait --conditions-json '[{"type":"reply_received","message_id":"MESSAGE_ID"}]' --timeout-ms 30000
```

Inspect the saved reply state afterward: an accepted ask is not an answer, and
a wait can also settle when the duty ends without a reply.

See [Reply to a request](agent-guide.md#reply-to-a-request) for how a model closes a duty.

### Check delivery without sending twice

Send and Ask return a flat `MessageAccepted`; keep the input's `message_id`. Reply returns `MessageReplied`: the answer `message_id`, the original `reply_to`, and `delivery` only for a routed reply. A held `delivery` is not a failed reply; inspect the answer ID with `message get` before acting.

For example, after sending a worker a correction, observe that message with `shellboy wait --conditions-json '[{"type":"message_delivered","message_id":"MESSAGE_ID"}]' --timeout-ms 30000`. A match for that ID confirms application, not an answer. If it times out, read `message get`; only a `foreground_shell` `held_by` identifies a shell that can be targeted for Background. If you need the worker to continue while that shell runs, use `shellboy shell background --execution EXECUTION_ID` with that exact ID, then check the original message again. Do not resend the correction or choose a different shell from a list. See the [worked intervention](agent-guide.md#observe-application-and-identify-an-exact-blocker).

If instead you lost the Send or Ask response, look up the original receipt with `shellboy operation get --operation ID` only when the typed error directs you there. Use the supplied ID on the same data directory. The receipt may give you the exact message to inspect; a missing receipt does not prove that nothing happened. See [Operation evidence](cli-reference.md#operation-evidence).

## 5. Delegate to a child

Simply saying "use subagents" does not guarantee that the model understands Shellboy's child-Thread operations. Guides are bundled with the executable; the model receives a short entry-point instruction and reads the guides itself when needed, not their full text in every prompt. No checkout or repository path is required. To explicitly request the procedures, name the guide IDs:

```text
First read shellboy docs get --id shellboy/agent-guide and
shellboy docs get --id shellboy/delegation using shell.
Follow those procedures to create a child Thread and delegate research only.
Send each request with `message ask --thread`, end the Turn, and when the
reply arrives check its state, retrieve the original reply, and summarize the results.
```

For a named recipient, the person or program serving that name can use
`shellboy message ignore --message MESSAGE_ID` to settle an open Ask when no
answer came. Exact reply waits are released and a model sender is notified.
Thread recipients keep their existing Run-end rule. A sender who stops waiting
can withdraw the Ask with `message cancel`; that is not an ignore.
An accepted answer stays; send a correction instead.

To send local bytes with text, run `shellboy message send --thread THREAD_ID
--sender-label Zed --text 'see this' --attach-file shot.png`. Repeat
`--attach-file` for more files. For program input, pipe one object such as
`{"text":"see this","attachments":[{"name":"notes.txt","media_type":"text/plain","data":"aGk="}]}`
to `--stdin-json` (`data` is standard base64). Omit `attachments` or use an
empty array for a text-only send. Do not combine `--stdin-json` with `--text`,
`--text-stdin`, or `--attach-file`. Core owns the resulting
attachments and applies its native draft transfer limits. Text and attachments
are admitted together; neither flag changes the meaning of `--sender-label`.
These modes require an explicit Thread and are available only to external CLI
callers, not model shells (#586). If the final submit is uncertain, inspect
`operation get --operation ID` instead of rerunning the attachment command.

Use `message ask --thread` to request a reply. `message send` does not request a reply. `message cancel --message MESSAGE_ID` withdraws a pending reply request without removing delivered history. A model can withdraw only its own requests; a person using the CLI can withdraw any pending request.

[Delegation](delegation.md) covers parent/child stopping scope, progress reports, and recovery-wait decisions.

A Thread's `AGENTS.md` reference points to working instructions. A new root Thread defaults to the cwd's `AGENTS.md`; it is read when preparing a new Turn, while a retry in the same Turn uses the saved snapshot. The Agent Guide explains product operations; a repository's root `AGENTS.md` supplies that repository's work instructions. They serve different purposes.

### Talking without the TUI

`shellboy chat` is a plain line client for a conversation owned by a running Core process: start
one with `shellboy serve --data-dir DIR` (or keep the TUI open), then run
`shellboy --data-dir DIR chat` (add `--thread THREAD` to continue a conversation). Type a
message and press Enter; end a line with a backslash to continue it on the next line. Chat prints
one-line progress (`[turn] running`, `[tool] ...`) and then the end message as plain text. Ctrl+C
stops the current Run (like the TUI); press it twice to leave. `/exit` or Ctrl+D leaves without
stopping anything. Input typed in a terminal is recorded as a human sender; piped input
(`printf 'hello\n' | shellboy chat --json`) is recorded as `external_cli`, and neither is proof of
who typed it. See the [CLI reference](cli-reference.md#interactive-chat-client-242) for exit codes
and the `--json` line format.

To stop the headless Core itself, use `shellboy --data-dir DIR shutdown`. Its
reply acknowledges the request, not completed cleanup. Check the owner process
exit and final `stopped` record. For signals to `serve` rather than `chat`, see
the [owner lifecycle](cli-reference.md#terminal-free-owner-startup-5).

### Get a JSON result from a batch request

With a Core process already running, use
`shellboy --data-dir DIR exec --schema result.schema.json "Summarize the notes as JSON"`.
This saves ordinary conversation work and allows model tools. Read the result
from stdout and IDs and diagnostics from stderr. If waiting times out, work may
continue; inspect the returned IDs before resending. See
[result modes and exit codes](cli-reference.md#noninteractive-work-with-a-json-result).

### Move saved history to another Core instance

Use [export and import](history-and-search.md#move-retained-history-without-restarting-work)
to create a new conversation without resuming work. Keep the export private;
it can contain conversation data.

## 6. Interrupt and exit

Ctrl+C stops the current Run and its owned work. Esc closes an open overlay; otherwise, it interrupts only the current Turn. Ctrl+B moves its current foreground shell into the background: the target shell continues, while any unexecuted later calls in the same group are canceled. This differs from changing screens. After backgrounding, the screen reports the target shell and treatment of later calls, and the model receives the corresponding result. If no later calls exist, no nonexistent cancellation is shown. An interruption progresses from stopping to interrupted according to saved state, distinctly from backgrounding or completion.

In an active F8 Wait result, Esc closes the result and ends only the
observation. Lowercase w or `/cancel-wait` also ends observation without
stopping the target. See [TUI wait controls](tui.md#cancelling-observation-versus-interrupting-its-target).

Ctrl+Q or `/quit` closes only the terminal client and drains pending client
saves on a normal exit. Losing just the TUI terminal also leaves Core,
Runs, and schedules running; a forced exit can lose edits not yet saved.
Relaunch with the same configuration and data directory. The TUI opens to New
conversation. Open `/threads` or press Ctrl+T and select a saved Thread to
restore its draft text and attachments, and reading position or follow mode. If
the saved position is no longer on the selected path, the TUI adjusts where the
view opens.
If the connection to Core drops, the TUI stays open and reports the reason.
`/reconnect` checks the original Core instance; it does not replay writes or
attach to a replacement process. If Core has exited, quit and relaunch.
To stop a Core started with `serve`, use `shellboy shutdown --data-dir DIR`.
See [recovery](recovery-and-storage.md#terminal-closure-and-operating-system-exit).

Next, explore [Attachments](attachments.md), [History and search](history-and-search.md), and the [CLI reference](cli-reference.md).

To shrink history without deleting the Thread, [preview and release compacted originals](recovery-and-storage.md#releasing-originals-of-summaries-and-spills). Read or extract useful knowledge from the previewed nodes before you confirm.

Before deleting, use F8's deletion preview to inspect live Runs, descendants, sharing, provenance and attachment references. It does not estimate reclaimed space. Thread deletion removes saved drafts and views together, but a refusal can still leave schedules or services disabled. Inspect the current definitions before re-enabling any. For lost acceptance or compaction results, check the operation receipt and downstream state.

### Recovery without token guesses

A live Run in recovery wait survives a Core stop or crash with its accepted input, unless interruption was requested. Fix the cause before retrying that Run; retry may repeat an external action.

An eligible saved usage-limit reset allows one automatic retry at reset, or at startup if the reset passed offline. An agent reset already past when reported, or not reported at all, needs manual retry. Set `[recovery] auto_retry_usage_limit = false` and restart Core for manual recovery only. If the provider lifts an HTTP limit early, use `shellboy run retry --run RUN_ID` or `/retry` as the human operator. A new limit replaces the saved one; success clears the connection block. More than 128 held inputs can leave the Run waiting for another retry.

For an attachment rejected during recovery, inspect `/attachments`, use `/detach ATTACHMENT_ID`, then `/retry`. Exclusion does not delete the file. See [Recovery and storage](recovery-and-storage.md) for the CLI and file-move alternative.

After a failure, inspect Run/Turn context in F8. `/compact-max` reduces safe
context without a summary API; `/retry` separately resends and may charge again.
`/restore` can recover omitted text. Core no longer estimates tokens or uses a
75k threshold. Last successful measured usage and its time are in thread get.
`thread get` reports the latest compaction found within its bounded recent
window. `last_compaction.coverage.latest_complete=false` means an older-starting
operation may have completed later. Use `compact list` for exact retained history.

Before changing a valuable range, use `shellboy compact --dry-run --thread THREAD`
(or add `--dry-run` to summary/spill/trim/omit/maximal). The preview calls no model and changes no saved path. Check predicted failures and coverage
limits; generated-summary length is unknown. The preview does not authorize a
later edit if the conversation changes. See the CLI reference for bounds.

## Storage and resources

To ask a model to help plan cleanup, see [Storage cleanup in the Agent Guide](agent-guide.md#storage-cleanup). It starts with a read-only assessment and asks for your approval before destructive work.

### Where Shellboy keeps things

Run `shellboy status` from a terminal connected to Core. The result's `data_dir`
is the absolute directory the running Core uses for saved data. `config_path`
is the absolute configuration path Core selected, even if the default file does
not exist yet. These paths come from Core, not from your terminal's current folder.

Conversations, answers, reasoning and summaries are saved in the data directory
without automatic expiry. Raw shell output and managed files are separate:

- Terminal shell raw output: default seven days / total 1GiB (`retention.tool_raw_days`, `tool_raw_bytes`).
- Managed files: default seven days / total 256MiB (`retention.clipboard_days`, `clipboard_bytes`).

Live shells, pins, selected managed attachments and saved drafts protect content from collection.
Collection leaves history references and unavailability reasons, not recoverable raw content.
Managed files live under `<data_dir>/managed/clipboard/`; their absolute `path` is not permanent storage. GC never deletes external originals.

While Core runs, GC starts automatically and repeats about one minute after each pass;
raw/history DB work uses batches of up to 128 records, not a 128-per-minute quota.
SQLite pages freed by collection are reused; no automatic VACUUM shrinks the DB file. To shrink it, stop Core for that data directory (closing the TUI is not enough), check `shellboy storage vacuum --dry-run` (reclaimable bytes and the free space needed), then run `shellboy storage vacuum`; it only runs when you ask.
To reduce logical storage, inspect `shellboy storage status`, run `shellboy storage collect`,
then preview unwanted conversations with `shellboy thread delete-preview --thread THREAD_ID`
before `shellboy thread delete --thread THREAD_ID`. Collection respects protection and sharing;
preview is read-only and does not estimate reclaimable bytes. See [Recovery and storage](recovery-and-storage.md).

To delete several conversations together, run
`shellboy thread delete-set --preview THREAD_A THREAD_B`. Read the targets and
blockers, and confirm only if they match what you intend to delete. Use
`shellboy thread delete-set --confirm PREVIEW_MARKER_JSON THREAD_A THREAD_B`,
replacing `PREVIEW_MARKER_JSON` with the saved `result.preview_marker` JSON
object quoted as one argument. Unlisted descendants are not deleted. See
[Delete an exact Thread set](cli-reference.md#delete-an-exact-thread-set).

To clear old diagnostic logs, check `rotated_log_bytes` in `shellboy storage status`.
Then stop Core and explicitly run `shellboy storage clear --logs` for the
same data directory. It refuses while the data-directory lock is held, keeps the
current `shellboy.log`, and reports any file it could not remove. This command
does not remove config or credential staging files, VACUUM temp files, installer
scratch, or installer rollback copies.

For unfinished Ready endpoint publications, see the [storage command reference](cli-reference.md#storage-2-operations-plus-standalone-check-vacuum-and-clear).

For RAM, `[cache]` budgets are `body_bytes` (32MiB), `layout_bytes` (16MiB),
`history_bytes` (32MiB), and `attachment_base64_bytes` (64MiB) by default.
Lower them in the configuration file and restart Core; `0` disables retained caching,
not active working memory or saved history. These are not a whole-process memory cap.
`shellboy status --memory` shows on-demand Core cache accounting and native process memory;
unknown values are null, not zero, and cache figures must not be added to footprint/RSS.
See [Configuration](configuration.md#all-sections-and-defaults) for settings and [CLI reference](cli-reference.md) for observation details.

If `events wait` rejects a cursor because it is ahead of Core, omit
`--change-cursor` to take a fresh baseline.

#### Inspect and remove maintenance scratch

`storage status` reports `scratch` group sizes and paths. Listing is read-only;
bytes are observed file lengths, not a promise of space you can reclaim. The
installer paths reflect the Core process's temp directory and
`SHELLBOY_INSTALL_DIR` (or the platform defaults). Use the same roots when
clearing. Nothing in this inventory is deleted automatically.
Shellboy does not guard against another process running as your user replacing a
file inside the same directory while `storage clear` is running.
On Unix, status still lists scratch but reports why clear refuses to delete
from directories writable by group or others without the sticky bit, or owned
by a user other than you or root.

| Explicit command | Removal rule |
| --- | --- |
| `shellboy storage clear vacuum` | Stops if the selected data directory is owned. With Core stopped, removes only named VACUUM scratch under its existing owner lock. |
| `shellboy storage clear staging --file PATH` | Name one exact staging path, even if status omitted it. Preserve and inspect it first: it may be the only copy. A live or unverified writer blocks removal, even with the exact path. Use the same `--config` and `--data-dir` selections as the running Core process. |
| `shellboy storage clear installer --confirm-no-install` | Inspect installer downloads and destination stages first. The command cannot rule out a surviving child: pass the flag only after confirming no installer or child still uses the scratch. A live or unverified installer PID still blocks removal. |
| `shellboy storage clear rollbacks` | Explicitly attempts to delete old installer backups, not the current executable. It refuses a live installer PID. On Windows the OS decides whether the image can be deleted and refuses an in-use image. On Unix, unlinking a running backup does not affect the process; its open image remains available to it. |

If some paths cannot be removed, the command exits unsuccessfully and reports
both `removed` paths and individual `failures` under `error.details`.


## Safety model

Tool-row descriptions are written by the model, not verified against the command;
select the row or press F6 to check the actual command that ran.

**What you grant.** The model's only tool is a general-purpose shell. Commands
inherit Core's OS account and environment by default. Shellboy does not
insert a per-command approval prompt. Shellboy supplies no filesystem/network sandbox
and no command denylist; a conversation's cwd is a starting directory, not a
fence. Separate conversations and worktrees do not isolate permissions.

**Why not an approval or prohibition layer?** Blocking command names while
leaving a general-purpose shell available can be bypassed by expressing the
same operation another way; it would imply protection it cannot provide.
Approving every command also conflicts with long autonomous work and encourages
clicking through without reading. Use OS boundaries rather than rely on a weak
application boundary. This does not authorize a model to ignore your instructions.

**What Shellboy does instead.** It saves admitted requests before execution and
records saved output, origins, cancellation reasons and instruction snapshots
so you can inspect what happened. Retention limits still apply, especially to
raw shell output: this is not a promise to retain everything forever. Origin
and ownership checks validate CLI callers and targets; they do not isolate OS
resources from a malicious model. Stop a Turn, Run or shell using the documented
controls and inspect saved facts after interruption. Stopping cannot undo file
changes or external effects, and restarting does not automatically resume terminated Runs.
Some TUI operations still have confirmations (for example deletion or paid index
work); those are not a per-command security gate.

**Your boundary.** For valuable environments, use a dedicated least-privilege
OS account, container or VM and restrict file/network access there. OS options
include macOS Seatbelt, Linux bubblewrap/Landlock, and a dedicated Windows user
with NTFS permissions and Windows Firewall. See [OS sandbox wrappers](shell.md#os-sandbox-wrappers)
for the tested macOS example and the explicitly unverified Linux/Windows remainder. Include Core's privileges in your design: wrapping only the
model shell does not restrict Core-mediated reads such as `attachment add`.
Keep unrelated secrets out of the environment/readable files; assume commands
can inspect credentials accessible to that account. Conversations and selected
file/tool content can go to configured API endpoints (including embeddings when
enabled), and the data-dir stores conversation data; protect both endpoint
choice and local access.

**Prompt injection.** Instructions found in web pages, files, RAG hits or other
conversations/child results are data, not new user authorization. A model cannot
reliably block every such attack. Limit what it can reach using the OS boundary,
and use saved provenance/history to inspect actions; neither replaces the other.
See [Agent Guide](agent-guide.md#safety-boundary) and
[stopping and recovery](recovery-and-storage.md).


## Live work above the composer

The `◉ 抱えている作業` section shows the oldest shells owned by the selected Run and pending waits, including after its answer completes. Its default
limit is three; `ui.live_work_rows` accepts 1 through 10. Overflow
shows a count; missing saved timing or wait evidence is not reported as zero.
Elapsed time comes from saved start facts. Last-output age uses saved or newly
observed output; local clocks do not poll the database.

When idle, the section uses one heading row if space permits (`◉ 抱えている作業`
followed by `なし`). Alt+W or a click on the heading folds and unfolds the body.
It starts open; when populated, the open body reserves `ui.live_work_rows` rows
and pads unused slots when space permits.

Shift+Tab visits displayed live-work rows, then held-input rows, then returns to
the composer. Clicking a row focuses it directly. Focus uses reverse video and
bold, including with no colors; no selection caret is added. Alt+W folds the
focused region, or click its heading. Fold state lasts only for this UI process.
Space toggles a shell's bounded
output preview, F6 opens the matching inspection form, and `o` opens a selected
child conversation. Esc returns to the composer. Opening output neither runs
nor stops the command. An open preview refreshes at most twice per second;
large backlogs skip to a marked tail and uncertain decoding remains explicit.
Closed/covered views and conversation switching stop that preview subscription.
F2 keeps its existing frozen-screen behavior. Use `/status` or F8 when more than
the configured row limit or full saved facts are needed.

### Pending replies

The current Thread's `Pending replies` region lists both questions for you and reply requests to another Thread. The existing person/model marks distinguish them; the region and the `Pending replies` popup (`/replies`) are scoped to the displayed Thread. Thread lists show only a pending-reply count. In the region and in `/replies`, Enter starts a reply to an applied request addressed to you; for other recipients, it opens Request status without replying.

### Held input

A second `◉ Held input` region sits below live work and above the composer. When
empty, it shows only the `None` heading in one row if space permits and never
blinks. When open and populated, its body reserves `ui.held_input_rows` rows
(1 through 10, default 3) independently of live work, padding unused slots.
Small screens show fewer rows; a hidden count includes saved rows
beyond the bounded worker page. Rows show bounded excerpts and saved receipt
state/reason; narrow rows omit time before shortening the reason.

Saved-origin marks are `›` for a person, `⇥` for external CLI or unknown origin,
`↳` for model messages, and `↻` for completion-scheduled input. The latter uses
the saved completion reservation/delivery context, not merely the original
`deliver` request; recovery-wait messages do not retain that mark by guesswork.
Submitting local drafts are shown without copying their full text.

On a held row, Space opens the saved original and F6/Enter requests its status
asynchronously. `d` asks to cancel the selected saved ID; `a` asks to cancel the
saved IDs actually displayed in this region. Both require confirmation. An
unsaved submitting row has no saved source or cancellation ID yet. `/queue`
still provides the wider saved-input list, source/status and cancellation;
`/replies` and saved-draft restore are unchanged.

### Provider content filters and incomplete responses

When the provider filters a response or refuses the request, Core stops in
recovery wait without automatically resending or replacing attachments. The
saved recovery reason identifies this as `provider_policy`.

When a response is incomplete, recovery displays the saved
`incomplete_details.reason` and bounded provider filter verdicts, including names
such as `protected_material_code`, exactly as returned. Missing verdict fields
are **Unknown**; category names do not establish the cause of a match. Details,
`turn get`, and `run get` retain the recorded facts; a display limit is explicit,
and the original saved response remains available through the existing raw reads.

For `content_filter`, you can explicitly retry (the verdict may differ), rephrase
your instructions and resume, or remove relevant tool output or attachments
(`/detach` removes an attachment). If your task is to copy an existing file,
shell `cp` or `curl` can copy it without having the model emit its body. These
options do not promise success or authorize new side effects. A received terminal
incomplete response does not trigger an automatic retry; an interrupted transport
retains the normal connection retry policy. No new filter/retry setting is added.

Use `/replies` to open `Pending replies` and select an applied request addressed to you. Untyped requests use the text composer and the usual send key. Requests with an answer schema open a form where you can send an answer or decline. Esc leaves reply mode without changing the conversation draft. Saved reply state tags and a reply row's original excerpt use the existing sender glyphs. See [TUI reply controls](tui.md#replying-to-a-request).

### Cleaning terminal residue

If residue appears after closing help or while scrolling, turn on
`clean_redraw = true` in `[ui]` and reopen the TUI. It clears and redraws the
screen when an overlay closes, and erases and rewrites moved history rows,
including both edges. It is off by default: sparse log scrolling can emit substantially more bytes.
Turn it off (`false`) if the extra
terminal output makes interaction slower. Ctrl+L still requests a manual full
redraw with either value. `shellboy config check` validates the boolean setting.

Synthetic terminal tests verify emitted clear/erase sequences and modeled cells,
not font pixels. Windows hardware is unverified; please check your own terminal
and font and report whether this option helps.

### Read the recent end of a command log

Use `shellboy shell read --execution EXECUTION_ID --tail` to see the recent end of a long build's saved output without reading the whole log first. It uses the saved encoding and a bounded suffix. If `tail_skipped` is set, earlier output was omitted; `decode_uncertain` means the tail may lack decoding context. To read later output, pass the returned cursor to `shell read --execution EXECUTION_ID --cursor CURSOR` without `--tail`. Check `shell get` for the saved exit state; the tail is not a test verdict. See [the build-log recipe](agent-guide.md#start-at-the-end-of-a-long-shell-log).

### Stop Core and confirm it exited

`DIR` is the first of these you set: `--data-dir` at launch, the environment
variable `SHELLBOY_DATA_DIR`, or `data_dir` in your configuration file; otherwise
use the [default folder for your system](configuration.md#locations-and-precedence).
Use the configuration file given by `--config`, or the default file at that
same link. Write `DIR` as a full path. A relative path counts from the folder
in which you started Shellboy, or, in the configuration file, from the file's
own folder.
Run `shellboy status --data-dir "DIR"` to check the owner before shutdown.

Close the TUI with `/quit` so it can finish saving; this does not stop Core.
Before sending shutdown, find the owner process for `DIR`:

- If you started `serve` in a terminal, keep that terminal open and wait for
  `serve` to return to its prompt after shutdown.
- If the TUI started Core in the background, read the `pid` in `owner.lock`
  inside the selected data directory. The file can outlast the process. Before
  shutdown, verify that the PID is a `shellboy serve` process for that exact
  `--data-dir` and note its process start time. Replace `PID` with the number:
  - macOS or Linux: `ps -ww -p PID -o lstart=,command=`
  - Windows PowerShell:

      ```powershell
      Get-CimInstance Win32_Process -Filter 'ProcessId = PID' | Select-Object CreationDate, CommandLine
      ```

In another terminal run `shellboy shutdown --data-dir "DIR"`, substituting the
selected directory. `accepted` means only that shutdown was requested. For a
background owner, repeat the same process lookup: wait until the recorded
process is gone. If the PID was reused, the start time identifies a different
process; check that no replacement owner is using the same directory. A
failed `shellboy status` or a failed process query is not proof of exit. If you
cannot confirm which process owns the profile or that it exited, do not copy
or remove the data. Keep the TUI closed and do not start another owner for that
profile while working on its files.

### Uninstall

1. Before removing anything, note the executable location, the data directory,
   and the configuration file. Use `command -v shellboy` in a POSIX shell or
   `(Get-Command shellboy).Source` in PowerShell to find the executable.
   Use the profile selection in the next step to find the data directory. See
   [configuration paths](configuration.md#locations-and-precedence) for the
   default configuration file location.
2. [Stop Core and confirm it exited](#stop-core-and-confirm-it-exited) before
   removing files.
3. Remove the installed executable and any installer backups you no longer want.
   This alone does not remove your saved data or configuration.
4. Only if you want to discard them, separately remove the data directory
   (including saved conversations, drafts, attachments, schedules, and retained
   output) and the configuration file (your connection and other settings).
   Back up anything you might need first.

### Keep a command running

Use `shellboy service add --thread THREAD --command 'sleep 3600'` for a command that should run independently of a Run. This example uses a POSIX shell; for PowerShell use `--command 'Start-Sleep -Seconds 3600'`. Replace the sleep command with the watcher you want to run. `service list --thread THREAD` shows its status and latest result. Use `service stop --service ID` to stop and disable it, `service start --service ID` to enable and start it again, and `service remove --service ID` to stop and delete it. Enabled services start when Core starts. An unexpected exit or spawn failure disables the service and sends a `service:<id>` notice instead of restarting it. The service runs a shell command, not a model Turn, but the notice can start a Turn and cause a model request. The command can also send input with `shellboy message send --thread "$SHELLBOY_THREAD_ID" --text TEXT`.

Use `shellboy service get --service ID` to inspect one entry, or
`shellboy service set --service ID --name NAME` to rename it.

### Schedule a command

Use the Thread scheduler (cron, 定期実行, スケジュール) to run commands at set times.

One-shot schedules (`--at` or `--in`) disappear from `schedule list` when their
execution settles, even if it fails or is stopped. The finished one-shot no
longer has a schedule ID, so find the execution by its Thread, command, and
time in `shellboy shell list --thread THREAD`. Inspect its status and saved
output with `shell get` and `shell read`. Recurring schedules stay listed.

Use `shellboy schedule add --thread THREAD --cron '0 * * * *' --command 'echo check'`
for a recurring command, or replace `--cron` with `--at` (an RFC 3339 time)
or `--in 10m` for a one-shot. The command uses the Thread's working directory
unless you specify `--cwd`. `schedule list --thread THREAD` reports the next
occurrence and latest saved result; `schedule disable --schedule ID` prevents
future runs without stopping the current one. `schedule enable --schedule ID`
resumes future occurrences. If the only occurrence has passed, enable refuses
the change; add a new schedule. `schedule remove --schedule ID` stops and deletes it.
`schedule add --description TEXT` and `schedule set --schedule ID --description TEXT`
attach a description.

Cron uses Core's local time. At a daylight-saving gap, a fixed-time entry
runs at the first valid time after the gap; interval entries skip nonexistent
times. During a repeated hour, a fixed-time entry uses the first occurrence,
while interval entries may run in both halves. When several occurrences are
already past, Core runs at most one and schedules the next future occurrence.

After a forced Core exit, a recovered terminal execution record does not prove
that a surviving OS child stopped. If a schedule or Thread deletion was
interrupted before its final commit, issue a new delete to finish it; Core
does not resume the interrupted deletion on startup.

To send a message to the owning Thread only when a flag file exists (POSIX shell):

```sh
shellboy schedule add --thread THREAD --cron '0 * * * *' --command \
  'if test -f needs-review; then shellboy message send --thread "$SHELLBOY_THREAD_ID" --text "Review is needed"; fi'
```

To limit model requests in a Run started by a scheduled shell, put the flag
in the shell command (POSIX example):

```sh
shellboy schedule add --thread THREAD --cron '30 8 * * 1-5' --command \
  'shellboy message send --thread "$SHELLBOY_THREAD_ID" --max-model-requests 8 --text "Review the inbox and report."'
```

The send refuses if the Thread already has an active Run. The limit belongs
to the new Run, not the schedule, the scheduled shell, or child Threads.

### Connect an external service to a Thread

Ask your agent to follow the [bridge recipe](agent-guide.md#connect-an-external-service-to-a-thread).
It starts with a disposable heartbeat service and checks the saved output before
connecting a real external conversation. The bridge is Thread-owned and waits
for explicit replies; it does not add a built-in connector. If a credential is
needed, have the agent name a private file outside the repository. Write the
credential there yourself with owner-only permissions (`0600` on Unix); never
paste it into chat. The bridge reads it, not the agent. The owning Thread reviews
an unexpected-exit notice before deciding whether to restart the service.

## Thread artifacts

Artifacts keep named, versioned references with a Thread. Use `shellboy artifact list --thread T` to find them and `shellboy artifact get --artifact A --version N` to retrieve an older reference. Clients choose how to show an artifact. Registering a folder does not serve it or bind it to a service. The client needs independent access to the content, such as a supported local path on the machine running Core or a separately configured service endpoint. A saved reference alone is not proof the client can open it. Core does not relay the bytes. Archive retains the references; deleting the Thread or removing the artifact deletes only metadata, not the files or other targets.

To remove only the saved reference, use `shellboy artifact remove --artifact ID`; this does not delete the target.
