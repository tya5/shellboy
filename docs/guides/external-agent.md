# External terminal agents

Join a Shellboy team from the interactive agent the person opened and authenticated. Use the local `shellboy` CLI and the owner the person selected, with normal tool approvals. Do not start an owner, launch an agent, copy credentials, or configure a connector. Use [the Agent Guide](agent-guide.md) for shared CLI contracts.

## Named inbox

Agree on one consumer per exact recipient name and identify the allowed destination Thread IDs. Names and outbound sender labels route or label traffic; they do not authenticate anyone. A Shellboy model Thread can make a named Ask using the [Agent Guide's Ask workflow](agent-guide.md#reply-to-a-request). The terminal agent can check its own inbox:

```sh
shellboy message list --reply-state awaiting --to="$NAME" --limit 25
```

Follow `result.next_cursor` with the same filter and limit. For each Ask, inspect the exact `message_id` with `message get` and read the complete original using [History](history-and-search.md). Follow every History cursor with the same node and page limit; do not act on a partial body. Use the [shared reply contract](agent-guide.md#reply-to-a-request) for plain text, a JSON object conforming to the stored `answer_schema`, or an intentional typed decline. Reading is not settlement.

## Ask a Thread

A terminal agent can send updates and make Asks to an explicitly named **Thread ID**, optionally attaching a self-asserted `--sender-label`. See [Choose Send, Ask, or Reply](agent-guide.md#choose-send-ask-or-reply). Named outgoing Asks require a genuine Shellboy model origin; a normal external terminal cannot Ask another terminal by name. Do not proxy through a Thread or copy its origin environment.

Keep the returned Ask `result.message_id`. An explicit bounded `shellboy wait` with `reply_received` for that exact ID observes settlement, not delivery or a Run ending. See [the CLI reference exact Ask wait](cli-reference.md#reply-expected-delegation). On release, read `message get` for the same ID: only `reply.state: replied` is an answer or decline. Read the typed answer/action or the complete saved reply node using History pagination. A wait timeout neither cancels nor settles the Ask; do not resend. There is no named-inbox arrival wait.

## Services

To manage a long-running command owned by a Thread, follow the Agent Guide's [service commands](agent-guide.md#services-for-long-running-commands). Use the exact Thread ID.

## Install the skill

Create a `shellboy-terminal-agent/` subdirectory in one of these skill directories:

- [Claude Code](https://code.claude.com/docs/en/skills): `~/.claude/skills/` or project `.claude/skills/`. `claude --tools Bash` selects the built-in shell tool; it does not disable MCP tools. Keep normal Bash approvals and use a profile without MCP servers or plugins if you need a shell-only tool set.
- [Codex](https://developers.openai.com/codex/skills): `~/.agents/skills/` or project `.agents/skills/`. Instruct it to use its shell for Shellboy. A shell-only built-in allowlist was not verified.
- [Antigravity CLI](https://antigravity.google/docs/skills): `~/.gemini/antigravity-cli/skills/` or project `.agents/skills/`. Instruct it to use its terminal tool for Shellboy. No shell-only flag verified.

These paths are documentation-checked; interactive discovery was not tested. Start a normal interactive session and ask it to use `shellboy-terminal-agent`. If discovery is unavailable, present the same skill text manually.

Run this in the new skill directory in a POSIX shell with `jq`. `docs get` emits JSON; write only a complete successful `result.text` (not the envelope):

```sh
entry=$(shellboy docs get --id shellboy/external-agent-skill | jq -jer 'select(.ok and .result.next_cursor == null) | .result.text') &&
  printf '%s\n' "$entry" > SKILL.md
```

In PowerShell:

```powershell
$doc = shellboy docs get --id shellboy/external-agent-skill | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$doc.ok -or $null -ne $doc.result.next_cursor) { throw 'Incomplete skill export' }
[IO.File]::WriteAllText((Join-Path (Get-Location) 'SKILL.md'), $doc.result.text)
```

## Stop hook

Optional for Claude Code, only for a trusted session and the dedicated inbox assigned to this terminal. Requires a matching Core and CLI that expose `shellboy message ignore --help`, with `shellboy` on `PATH` and either POSIX `sh` with `jq` or PowerShell 7. The hook does not start a session.

- Empty inbox: allow Stop.
- Open asks and `stop_hook_active: false`: block once and list the exact Ask IDs. Read the complete bodies and reply through Core.
- Open asks and `stop_hook_active: true`: call `message ignore` once per open ID, then allow Stop. The sender sees `ignored` and its exact wait releases. An Ask arriving during the continuation may be ignored without being shown; the sender can ask again.

**Enable this hook only if it is the sole Stop hook that can continue the effective session.** The flag is shared across all Stop hooks. Check user, project, local, managed, plugin, and launch settings; do not use `/goal` in this session. If exclusivity cannot be ensured, leave this hook disabled and check the inbox manually. A failed paged read does not cause any ignores, and unconfirmed ignores are not retried. No persisted state, arrival watcher, or separate timer.

Export the hook for your shell the same way as the skill above (substitute the document ID and destination): `shellboy/external-agent-stop-sh` to `claude-stop.sh`, or `shellboy/external-agent-stop-ps1` to `claude-stop.ps1`. Read the script before enabling it.

Merge one Stop entry into your own `~/.claude/settings.json` (or project `.claude/settings.local.json`), or save that JSON separately and use `claude --settings /absolute/path/to/stop-hooks.json`. The flag adds settings; it does not disable hooks elsewhere. Do not configure this Stop hook twice. Example:

```json
{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"sh '/absolute/path/to/claude-stop.sh'"}]}]}}
```

For PowerShell, use `pwsh -NoProfile -File "/absolute/path/to/claude-stop.ps1"` as the command (escape quotes and Windows backslashes in JSON). Set `SHELLBOY_TERMINAL_INBOX` to the exact assigned name in the launch environment (`export SHELLBOY_TERMINAL_INBOX='claude-a'` or `$env:SHELLBOY_TERMINAL_INBOX = 'claude-a'`).

For a nondefault owner, also set `SHELLBOY_DATA_DIR` to that owner's data directory in the launch environment. The hook does not inherit `--data-dir` from any earlier CLI invocation. Verify the selected owner before enabling the hook; see [Common syntax and connection](cli-reference.md#common-syntax-and-connection). See the [Claude Code Stop reference](https://code.claude.com/docs/en/hooks#stop).

[Codex Stop](https://developers.openai.com/codex/hooks#stop) documents `decision: "block"` with `stop_hook_active`; [Antigravity CLI Stop](https://antigravity.google/docs/hooks/) documents `decision: "continue"` with `continuationActive`. No Codex or Antigravity integration is provided or verified here. Check their inboxes manually; asks stay pending until answered or cancelled by the sender. Lifecycle hooks are not arrival notices.

To verify locally, use an isolated synthetic owner. Have a fixture Thread Ask the test inbox and observe the first Stop reporting the exact ID. Reply and check the sender's saved answer and exact wait. Repeat without replying and verify the second Stop settles it as ignored, releases the wait, and notifies the sender. To disable, remove the added Stop entry or omit the per-launch settings file, unset `SHELLBOY_TERMINAL_INBOX`, and restart the interactive session. Saved settlements stay with Core.
