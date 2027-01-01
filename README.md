# Shellboy

**Ask in a conversation. Come back to the same one to change what it set up.**

Shellboy runs commands for you from a terminal conversation. Try asking, "Run the checkout test every night. If it fails, post the log here and investigate." While Core, Shellboy's background process, is running, the check can bring the agent back to this conversation.

![After reopening the checkout conversation, you can see the helper hasn't replied. Shellboy asks about shipping charges, then reruns the test.](docs/assets/shellboy-demo.gif)

- Ask it to run a failing test, edit the code and run the test again. Open the command to see what it did.
- An agent already running in another terminal can use the `shellboy` CLI to ask a particular conversation a question and fetch its reply. [External agents](docs/guides/external-agent.md)
- Shellboy is [MIT-licensed](LICENSE). Connect a supported model API or a compatible local server. API usage may cost money. [Connections](#connect)
- To use an installed agent such as Claude Code or Codex, configure a compatible handler. [Agent connections](docs/guides/user-guide.md#use-an-external-agent-connection)

> **Safety:** Commands run with Core's account permissions, without a sandbox or a prompt before each command. For a first test, use a restricted account, container or VM. [Safety model](docs/guides/user-guide.md#safety-model)

[![Latest release](https://img.shields.io/github/v/release/tya5/shellboy)](https://github.com/tya5/shellboy/releases/latest) [![License: MIT](https://img.shields.io/github/license/tya5/shellboy)](LICENSE) [![macOS arm64, Linux x64, Windows x64](https://img.shields.io/badge/platforms-macOS%20arm64%20%7C%20Linux%20x64%20%7C%20Windows%20x64-informational)](#download)

## Quick start

**1. Install.** To read the script or check the archive yourself first, use [Download](#download).

macOS (Apple Silicon) or Linux (x64, glibc):

```sh
curl -fsSL https://github.com/tya5/shellboy/releases/latest/download/install.sh | sh
```

Windows (x64), PowerShell:

```powershell
irm https://github.com/tya5/shellboy/releases/latest/download/install.ps1 | iex
```

If the install directory is missing from PATH, add it as the installer shows before continuing.

**2. Look around without a model (optional).** If you already have a configuration file, skip this step, because Shellboy would use its connection. Otherwise this opens Shellboy with a separate data folder. It says that no connection is configured, and nothing goes to a model. Press F1 for help and type `/quit` to leave.

```sh
shellboy --data-dir "$HOME/shellboy-look"
```

Core keeps running after `/quit`. Stop this one with:

```sh
shellboy shutdown --data-dir "$HOME/shellboy-look"
```

<a name="connect"></a>

**3. Connect a model.** Run `shellboy config init` and open the `config_path` it prints. The file has a block for OpenAI, Anthropic, OpenRouter, Ollama, LM Studio and an installed agent, all commented out. Uncomment one block and fill in your model ID. OpenAI, for example:

```toml
default_connection = "openai"
default_model = "YOUR_MODEL_ID"
[connections.openai]
api = "responses"
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"
```

If you already have a configuration file, `config init` leaves it unchanged. Take a block from [the examples](docs/guides/configuration.md#first-connection-examples) instead: set the `default_` lines at the top of your file and add the rest at the end.

If the block has an `api_key_env` line, set that variable in the terminal where you will start Shellboy. Ollama and LM Studio need no key. [Keys and other settings](docs/guides/configuration.md#first-setup-without-an-owner)

macOS or Linux:

```sh
export OPENAI_API_KEY='YOUR_KEY'
```

Windows PowerShell:

```powershell
$env:OPENAI_API_KEY = 'YOUR_KEY'
```

Then run `shellboy config check`. It reads the model catalog and sends no conversation. A pass does not prove that the model can answer or use tools. It also tells you if Core is already running on the same data directory. If so, [stop it](docs/guides/user-guide.md#stop-core-and-confirm-it-exited) so that the next start reads the new settings and key.

**4. Send a first request.** The working folder does not limit what commands can reach: they can read other files your account can read, including credentials, and use the network. "Do not change files" is a request to the model, not a lock. Use a restricted account or a disposable VM with no unrelated secrets.

In a folder whose README you are happy to share with that provider, run `shellboy`. Type "Summarize this folder's README in three bullets. Do not change files." and press Enter. This sends a model request and may incur charges.

We ran `shellboy config check` with each model block against a test server, not the real services. That reads the model list and sends no conversation.

An installed agent such as Claude Code or Codex needs a compatible handler; put its command in the `agent` block. New agent conversations don't use `default_model`. `shellboy config check` checks only the form of an agent's settings. To see whether the handler answers, start Core and run `shellboy connection test --connection agent`. [Set up an agent connection](docs/guides/user-guide.md#use-an-external-agent-connection)

## What people ask it to do

| You type | What it can do |
| --- | --- |
| "I'm new here. Where does this app start?" | Reads the project and points you to the files |
| "The checkout test fails. Find out why and fix it." | Runs the test, looks for the cause, edits the code and runs the test again |
| "Run the full build in the background and tell me how it ended." | Keeps the build running and saves its output |
| "Turn `notes.txt` into a checklist by owner." | Writes the task list from your meeting notes |
| "Every weekday at 8:30, run the report. Tell me here if it fails." | The scheduled command sends the error back to this conversation |
| "Watch this log and tell me here when an error appears." | A program watches the log and posts a message here when it finds an error |

<a name="ask-and-reply"></a>

## See who's still waiting for a reply

Use Ask when you need a reply. Shellboy saves who was asked and whether they answered. Ordinary messages aren't tracked this way. An open question can survive a restart, but stopped work doesn't resume.

- An agent can ask another agent or you, and you can ask an agent. An answer to an agent goes back to its conversation and can start its next step.
- If a helper needs your decision, its original task stays open while it waits. Your reply can bring it back.
- A helper finishing normally gets one reminder to answer; if it still doesn't, the requesting conversation is told.
- If **you** used `/ask` or the CLI, keep the message ID to fetch the reply.

There is no deadline, and an answer is not guaranteed. [How asks work](docs/guides/user-guide.md#ask-and-reply)

<a name="what-makes-it-different"></a>

## Also worth knowing

- Quit the terminal UI with `/quit`. Core can keep running checks while the computer is on. If you started `shellboy serve` yourself, leave that terminal open. [Schedules](docs/guides/user-guide.md#schedule-a-command) and [services](docs/guides/user-guide.md#keep-a-command-running) run shell commands; a check's message or a service failure can trigger a paid model request.
- Conversation history is saved locally in SQLite. Raw command output has [separate retention limits](docs/guides/user-guide.md#storage-and-resources). You can also [branch from an earlier point](docs/guides/history-and-search.md#forks-and-request-editing).
- Core supports Responses, Chat Completions and Anthropic Messages [APIs](docs/guides/configuration.md#conversation-api-dialect). It is one executable; there is no language runtime or database server to install.
- List a conversation's schedules with `shellboy schedule list --thread THREAD_ID`. The agent uses the same commands.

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

Shellboy opens to New conversation. To reopen a conversation, press Ctrl+T and select it. The interface is in English; [Configuration](docs/guides/configuration.md) explains how to select Japanese.

- [User Guide](docs/guides/user-guide.md) ([Japanese](docs/guides/user-guide.ja.md)) for everyday tasks.
- [Recovery and Storage](docs/guides/recovery-and-storage.md) if a request fails or you are unsure whether it was accepted.
- [Guide index](docs/guides/README.md) and [CLI Reference](docs/guides/cli-reference.md) for everything else. `shellboy docs list` reads the bundled guides without Core or a connection; its output is JSON.
- [Agent Guide](docs/guides/agent-guide.md) for models working inside Shellboy.
- Optional: [Shellboy Studio](https://github.com/tya5/shellboy-studio) is a browser UI; [Shellboy Services](https://github.com/tya5/shellboy-services) provides service recipes, including Agent Client Protocol (ACP) integrations.

## Compatibility and upgrading

Shellboy is pre-1.0. The [release notes](https://github.com/tya5/shellboy/releases) describe what each version changes in behavior, configuration, protocol and storage. See [known limitations](docs/development/known-limitations.md) for current limits and [verification records](docs/validation/acceptance.md) for what has been tested.

### Upgrading

1. Read the release notes of the version you are moving to.
2. [Stop Core and confirm it exited](docs/guides/user-guide.md#stop-core-and-confirm-it-exited) before making a backup, even if Core started in the background from the terminal UI.
3. Back up the data directory and the configuration file, which may be stored separately.
4. Replace the executable, check `shellboy --version` and the data directory you intend to use, then start it.

Starting the new version can upgrade the database. Do not open upgraded data with an older version. To roll back, restore the old backup into a separate data directory. Replacing the file does not replace a Core that is still running.

To remove Shellboy, see [Uninstall](docs/guides/user-guide.md#uninstall).

## Development

To build from source, follow [development setup](docs/development/setup.md) for
the pinned Rust toolchain, platform prerequisites, and checks. From the repository,
`cargo build --locked` builds the executable. See the
[effective specification](docs/design/effective-spec.md) and [AGENTS.md](AGENTS.md)
before contributing.

## License

[MIT](LICENSE)
