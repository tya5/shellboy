# Shellboy

**Ask an agent, and it owes you an answer. When it asks you, you owe one too.**

Shellboy is a terminal agent for everyday work. It uses your shell to read, edit, build and test, and it can ask another agent, or you, for an answer.

[![Latest release](https://img.shields.io/github/v/release/tya5/shellboy)](https://github.com/tya5/shellboy/releases/latest) [![License: MIT](https://img.shields.io/github/license/tya5/shellboy)](LICENSE) [![macOS arm64, Linux x64, Windows x64](https://img.shields.io/badge/platforms-macOS%20arm64%20%7C%20Linux%20x64%20%7C%20Windows%20x64-informational)](#download)

![Shellboy investigates a failing checkout test, reopens the conversation with the helper reply still owed, then asks you how to charge shipping and passes the test.](docs/assets/shellboy-demo.gif)

## Quick start

macOS (Apple Silicon) or Linux (x64, glibc):

```sh
curl -fsSL https://github.com/tya5/shellboy/releases/latest/download/install.sh | sh
```

Windows (x64), PowerShell:

```powershell
irm https://github.com/tya5/shellboy/releases/latest/download/install.ps1 | iex
```

To read the script first or install by hand, see [Download](#download). The installer verifies SHA-256 and needs no sudo. If the install directory is missing from PATH, add it as directed before continuing.

> **Safety:** Shellboy has no command sandbox or per-command approval. Model commands run with your OS account's privileges. Use a dedicated account, container, or VM for valuable work. [Safety model](docs/guides/user-guide.md#safety-model)

1. Run `shellboy config init` and open the `config_path` shown in its output. Set `base_url` to your API root (for example, `https://proxy.example/v1`) and `default_model` to your model ID. If a key is required, set `api_key_env` to the environment variable name and put the key itself in that variable. For a keyless endpoint, remove `api_key_env`. Optional: `shellboy config check` reads the model list without sending a conversation request. [First setup](docs/guides/configuration.md#first-setup-without-an-owner)
2. In a folder with a README you are happy to share with that endpoint, run `shellboy`.
3. At "Ready for input", type "Summarize this folder's README in three bullets. Do not change files." and press Enter. This sends a model request and may incur charges.

## What people ask it to do

| You type | What it can do |
| --- | --- |
| "I'm new here. Where does this app start?" | Reads the project and points you to the files |
| "The checkout test fails. Find out why and fix it." | Runs the test, looks for the cause, edits, runs it again |
| "Run the full build in the background and tell me how it ended." | Keeps the build running and its output saved |
| "Turn `notes.txt` into a checklist by owner." | Writes the task list from your meeting notes |
| "Every weekday at 8:30, run the report and tell this Thread if it fails." | Schedules your report command with a failure branch that messages the owning Thread |
| "Watch this log and wake up when an error appears." | Registers a watcher command that messages the Thread on a match |

<a name="ask-and-reply"></a>

## Every Ask is owed an answer

Only an **Ask** opens a reply duty; an ordinary message does not. Shellboy saves the question, who owes the reply, and how it ended. An open Ask can still be owed when you reopen Shellboy; that does not resume a stopped Run.

- **Agents and people, one record.** An agent can ask another agent or you. You can ask an agent. Who owes what is kept the same way.
- **Forgetting is noticed.** A Thread about to finish normally with an unanswered Ask is reminded once. If it still does not answer, the Ask is marked ignored and the asking Thread is told.
- **Asking back does not drop the first question.** If a helper needs your decision first, it still owes its own answer, and your reply can wake it.
- **The answer goes back to the agent that asked** and can start its next step. You do not carry messages between agents.

There is no deadline, and an answer is not guaranteed. Until one comes you can see who owes it; afterwards, whether it was answered or how it closed. [How asks work](docs/guides/user-guide.md#ask-and-reply)

<a name="what-makes-it-different"></a>

## Also worth knowing

- **It works while you are away.** Close the terminal and the work goes on, as long as your machine and Shellboy's background process keep running. [Schedules](docs/guides/user-guide.md#schedule-a-command) and [services](docs/guides/user-guide.md#keep-a-command-running) run shell commands, not model Turns. A command that messages its Thread, or a service failure notice, can start a Turn and cause a model request.
- **Bring the agent you already use.** Claude Code, or any terminal agent with shell access, can [ask a Shellboy Thread by ID and reply from its assigned inbox](docs/guides/external-agent.md).
- **Go back and check.** Conversations stay in local SQLite. Read retained command output instead of running it again, search indexed history, or [branch from an earlier point](docs/guides/history-and-search.md#forks-and-request-editing).
- **Your models, one executable.** Pick a [connection](docs/guides/configuration.md#conversation-api-dialect) with a compatible Responses, Chat Completions or Anthropic Messages endpoint. No language runtime or database server to install. In our December 2026 Linux test with a fake model, 20 conversations at once took about 82 MB of memory in total. [How it was measured, with other agents](docs/guides/resource-usage.md#december-26-2026-repeated-ubuntu-comparison-784).
- **Made of commands.** Shellboy supplies commands the agent can call from its shell, so the agent and you can combine them with your own tools: Find a `THREAD_ID` with `shellboy thread list`, then run `shellboy schedule list --thread THREAD_ID | jq '.result.items'`.

## Download

Use the [latest release](https://github.com/tya5/shellboy/releases/latest) for
macOS Apple Silicon, Linux x64, or native Windows x64. The installers verify SHA-256
and install without sudo. Download and read the script before running it:

Bash (macOS or Linux):

```bash
curl -fsSL https://github.com/tya5/shellboy/releases/latest/download/install.sh -o install.sh
cat install.sh
sh install.sh
export PATH="$HOME/.local/bin:$PATH"
```

Windows PowerShell 5.1 or PowerShell 7:

```powershell
Invoke-WebRequest -UseBasicParsing https://github.com/tya5/shellboy/releases/latest/download/install.ps1 -OutFile install.ps1
Get-Content .\install.ps1
.\install.ps1
$env:Path = "$env:LOCALAPPDATA\Programs\shellboy;$env:Path"
```

These PATH changes apply to the current terminal. Adjust the directory if you
used `SHELLBOY_INSTALL_DIR` or extracted the binary elsewhere. If PowerShell
blocks the script, you can use the manual download instead of changing your
execution policy. The shell launching Shellboy and the shell used for model
commands are separate choices; see [native Windows and WSL setup](docs/guides/configuration.md#starting-on-each-platform).
Inside WSL, use the Linux build.

For a manual install, download the matching archive and `SHA256SUMS` from the
**same release**. Check the hash before extracting. In the examples, replace
`VERSION` with the version in your downloaded filename and compare the result
with that filename's line in `SHA256SUMS`:

```bash
# macOS Apple Silicon
shasum -a 256 shellboy-VERSION-aarch64-apple-darwin.tar.gz
# Linux x64
sha256sum shellboy-VERSION-x86_64-unknown-linux-gnu.tar.gz
```

```powershell
Get-FileHash .\shellboy-VERSION-x86_64-pc-windows-msvc.zip -Algorithm SHA256
```

Extract the verified archive and put its executable directory on PATH. Check
which binary the terminal finds with `shellboy --version`. Release archives
include `THIRD-PARTY-NOTICES.html` at the archive root.

## Use it again

Shellboy opens to New conversation. With the same data directory, use `/threads`
or Ctrl+T and select a saved Thread to restore its draft and reading position. The
interface defaults to English; [Configuration](docs/guides/configuration.md)
explains `[ui] language` and how to select Japanese.

- [User Guide](docs/guides/user-guide.md) ([Japanese](docs/guides/user-guide.ja.md)) for everyday tasks.
- [Recovery and Storage](docs/guides/recovery-and-storage.md) if a request fails or you are unsure whether it was accepted.
- [Guide index](docs/guides/README.md) and [CLI Reference](docs/guides/cli-reference.md) for commands and examples. `shellboy docs list` works offline without an owner.
- [Agent Guide](docs/guides/agent-guide.md) for models working inside Shellboy: [Reply to a request](docs/guides/agent-guide.md#reply-to-a-request), [Ask the human for a decision](docs/guides/agent-guide.md#ask-the-human-for-a-decision), and [Ask another Thread for work](docs/guides/agent-guide.md#ask-another-thread-for-work).
- [Background shells](docs/guides/shell.md#foreground-and-background), [saved Thread state](docs/guides/user-guide.md#conversations-and-work-states), [TUI and CLI](docs/guides/user-guide.md#talking-without-the-tui), and [local storage](docs/guides/user-guide.md#storage-and-resources).
- [Acceptance vs. completion](docs/guides/recovery-and-storage.md#distinguish-acceptance-from-completion) and [typed failures](docs/guides/recovery-and-storage.md#typed-failures-and-next-actions).
- [Indexing](docs/guides/history-and-search.md#search-requires-a-separate-index), [retained originals](docs/guides/history-and-search.md#finding-and-reading-original-content), [execution output](docs/guides/history-and-search.md#linking-executions-and-history), and [compaction](docs/guides/history-and-search.md#compaction-and-spill).
- Optional: [Shellboy Studio](https://github.com/tya5/shellboy-studio) is a browser UI; [Shellboy Services](https://github.com/tya5/shellboy-services) provides service recipes, including Agent Client Protocol (ACP) integrations.

## Compatibility and upgrading

Shellboy is pre-1.0. The [release notes](https://github.com/tya5/shellboy/releases)
for the version you intend to run describe its supported behavior, configuration,
protocol and storage-schema changes. See [known limitations](docs/development/known-limitations.md)
for current limits and [verification records](docs/validation/acceptance.md) for
what has actually been tested.

### Upgrading

Before replacing an installation, read the target release notes, stop the owner
completely, and back up the selected data directory and configuration file,
which may be stored separately. For a `serve` owner, run
`shellboy shutdown --data-dir DIR`; an `accepted` response is not completion.
Wait for the owner process to exit (for example, for the terminal running
`serve` to return to its prompt) before copying files. The first
write-capable startup can upgrade its databases. Do not open upgraded data with
an older binary; to roll back, restore the pre-upgrade backup into a separate data
directory. Check the executable version and intended data directory before
starting the new owner. Replacing a file alone does not replace a running owner.

To remove Shellboy, see [Uninstall](docs/guides/user-guide.md#uninstall).

## Development

To build from source, follow [development setup](docs/development/setup.md) for
the pinned Rust toolchain, platform prerequisites, and checks. From the repository,
`cargo build --locked` builds the executable. See the
[effective specification](docs/design/effective-spec.md) and [AGENTS.md](AGENTS.md)
before contributing.

## License

[MIT](LICENSE)
