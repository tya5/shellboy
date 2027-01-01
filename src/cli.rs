//! Human/model CLI syntax. Conversion produces the same typed operations as TUI.
use crate::protocol::Validate;
use crate::protocol::{self as wire, ApiError, ErrorCode};
use clap::{Args, CommandFactory, Parser, Subcommand};
use shellboy_tui::host::ConfigSlashAction;
use std::{
    future::Future,
    path::{Component, Path, PathBuf},
};
use tokio::io::{AsyncRead, AsyncReadExt};

pub const CLI_CONTRACT_VERSION: u32 = 2;

pub const MAX_STDIN_TEXT_BYTES: usize = wire::MAX_FRAME_BYTES;

/// Render experimental help from the same catalogue as the protocol schema.
pub fn command_with_stability() -> clap::Command {
    fn flag(command: clap::Command) -> clap::Command {
        let about = format!(
            "Experimental: {}",
            command
                .get_about()
                .map(ToString::to_string)
                .unwrap_or_default()
        );
        command.about(about)
    }
    let mut command = Cli::command();
    let mut groups = std::collections::BTreeSet::new();
    for id in crate::shared::operations::EXPERIMENTAL {
        let [group, leaf] = id.primary_cli().path else {
            continue;
        };
        groups.insert(*group);
        command = command.mut_subcommand(group, |group| group.mut_subcommand(leaf, flag));
    }
    for group in groups {
        command = command.mut_subcommand(group, flag);
    }
    command
}

fn cli_build_version() -> &'static str {
    static VERSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    VERSION.get_or_init(|| {
        format!(
            "{} (protocol {})",
            env!("CARGO_PKG_VERSION"),
            wire::PROTOCOL_VERSION
        )
    })
}

#[derive(Debug, Clone, Parser)]
#[command(
    name = "shellboy",
    version = cli_build_version(),
    about = "Native conversational agent",
    disable_help_subcommand = false,
    after_help = "Start here:\n  shellboy docs list\n  shellboy docs search --query background\n  shellboy docs get --id shellboy/agent-guide\n\nUse docs for operation guides, history for conversation evidence, and rag for explicit document/history search. Owner commands require the matching --data-dir; docs, startup and rag do not start an owner."
)]
pub struct Cli {
    /// Data directory for the owner and RAG defaults; independent from shell/thread cwd.
    #[arg(long, global = true)]
    pub data_dir: Option<PathBuf>,
    /// Configuration file for the owner or standalone RAG embeddings.
    #[arg(long, global = true)]
    pub config: Option<PathBuf>,
    /// Request ID. Mutations replay saved outcomes; observations read current state without a receipt.
    #[arg(long, global = true)]
    pub operation_id: Option<String>,
    /// Refuse to run unless the local CLI contract is exactly N.
    #[arg(long, global = true, value_name = "N")]
    pub require_cli_contract: Option<u32>,
    #[command(subcommand)]
    pub command: Option<CliCommand>,
}
#[derive(Debug, Clone, Default, Args)]
pub struct ServeArgs {
    /// Absolute instruction file for this owner only. Repeat to append in flag order.
    #[arg(long, value_name = "FILE")]
    pub instructions: Vec<PathBuf>,
    /// Named Docs folder for this owner only. Repeat for additional sources.
    #[arg(long, value_name = "NAME=PATH")]
    pub docs_source: Vec<String>,
}

#[derive(Debug, Clone, Subcommand)]
pub enum HandlerCommand {
    /// Read one native request per stdin line and write one response per stdout line.
    Connect,
}

#[derive(Debug, Clone, Subcommand)]
pub enum CliCommand {
    /// Start an owner without a terminal; requires an explicit --data-dir.
    Serve(ServeArgs),
    /// Inspect versioned RPC contracts and generated schemas.
    Protocol {
        #[command(subcommand)]
        command: ProtocolCommand,
    },
    /// Ask a terminal-free owner to shut down; requires an explicit --data-dir.
    Shutdown,
    /// Talk to a conversation line by line through a running owner; see docs for input and exit rules.
    Chat(crate::chat_client::ChatOptions),
    /// Run saved work noninteractively; validate only its final JSON answer locally.
    Exec(crate::exec_client::ExecOptions),
    /// Inspect recorded work; no model call or persistent job engine.
    Status(StatusOptions),
    /// Create or check a configuration without an owner; read or change it through one.
    Config {
        #[command(subcommand)]
        command: ConfigCliCommand,
    },
    /// Manage global or exact-Thread instruction layers through the owner.
    Layer {
        #[command(subcommand)]
        command: LayerCommand,
    },
    /// Store or remove an API key for a configured connection; needs a running owner.
    Credentials {
        #[command(subcommand)]
        command: CredentialsCommand,
    },
    /// Check a connection by asking its endpoint for the model catalog; needs a running owner.
    Connection {
        #[command(subcommand)]
        command: ConnectionCommand,
    },
    /// Relay handler JSONL requests to the launching owner.
    Handler {
        #[command(subcommand)]
        command: HandlerCommand,
    },
    /// Read saved model usage and separate timing totals; no model call.
    Usage {
        #[command(subcommand)]
        command: UsageCommand,
    },
    /// Read startup-stage timings from bounded diagnostic logs without starting an owner.
    Startup(crate::startup::StartupOptions),
    /// Read and search the guides bundled with this executable; no owner or API needed.
    Docs {
        #[command(subcommand)]
        command: crate::docs::DocsCommand,
    },
    /// Index documents and search explicit sources without starting an agent.
    Rag(crate::rag::RagOptions),
    /// List models advertised by an owner-configured connection.
    Model {
        #[command(subcommand)]
        command: ModelCommand,
    },
    /// List, inspect, create, fork, delete, or configure conversations.
    Thread {
        #[command(subcommand)]
        command: ThreadCommand,
    },
    /// Inspect saved submission snapshots without restoring them.
    Draft {
        #[command(subcommand)]
        command: DraftCommand,
    },
    /// Submit text or inspect its immutable assignment.
    Message {
        #[command(subcommand)]
        command: MessageCommand,
    },
    /// Inspect a previously accepted operation receipt.
    Operation {
        #[command(subcommand)]
        command: OperationCommand,
    },
    /// Inspect execution lifetime, explicitly recover a waiting Turn, or request stop.
    Run {
        #[command(subcommand)]
        command: RunCommand,
    },
    /// Inspect one answer interval and its saved answer node.
    Turn {
        #[command(subcommand)]
        command: TurnCommand,
    },
    /// Wait for any condition; timeout does not stop the target.
    Wait(WaitOptions),
    /// Wait for saved-state change hints (a cursor over per-Thread change order).
    Events {
        #[command(subcommand)]
        command: EventsCommand,
    },
    /// Read a bounded page of an owner-readable regular file.
    File {
        #[command(subcommand)]
        command: FileCommand,
    },
    /// Inspect original history and search the active embedding space.
    History {
        #[command(subcommand)]
        command: HistoryCommand,
    },
    /// Manage versioned artifact metadata owned by a Thread.
    Artifact {
        #[command(subcommand)]
        command: ArtifactCommand,
    },
    /// Manage long-running shell services owned by a Thread.
    Service {
        #[command(subcommand)]
        command: ServiceCommand,
    },
    /// manage Thread context commands.
    Context {
        #[command(subcommand)]
        command: ContextCommand,
    },
    /// Manage scheduled commands owned by a Thread.
    Schedule {
        #[command(subcommand)]
        command: ScheduleCommand,
    },
    /// Inspect and control existing shell executions; shell start is a model tool.
    Shell {
        #[command(subcommand)]
        command: ShellCommand,
    },
    /// Add, list, or remove path references for a conversation.
    Attachment {
        #[command(subcommand)]
        command: AttachmentCommand,
    },
    /// Attach a path; shorthand for attachment add --path PATH --kind KIND (image or file).
    Attach(AttachOptions),
    /// Request compaction at the next safe boundary.
    Compact(CompactOptions),
    /// Inspect and manage the owner conversation embedding index.
    Index {
        #[command(subcommand)]
        command: IndexCommand,
    },
    /// Inspect retention and explicitly collect eligible stored data.
    Storage {
        #[command(subcommand)]
        command: StorageCommand,
    },
}
#[derive(Debug, Clone, Subcommand)]
pub enum ProtocolCommand {
    /// Write the current protocol JSON Schema to standard output.
    Schema,
    /// Print the local executable's CLI contract number.
    CliContract,
}

#[derive(Debug, Clone, Subcommand)]
pub enum CredentialsCommand {
    /// Store the API key read from standard input for a connection (never from an argument).
    #[command(
        after_help = "Needs a running owner; --config does not select the file.\n  printf %s \"$KEY\" | shellboy credentials set --connection proxy\n\nThe key is read from standard input only, so it never appears in the process list or shell history; a terminal is refused so the key is not echoed. It is stored as plain text in credentials.toml beside config.toml (mode 0600 on Unix; on Windows the user profile's permissions apply). An environment variable named by api_key_env takes precedence. The reply never contains the key."
    )]
    Set(CredentialsOptions),
    /// Remove the stored key of a connection.
    Clear(CredentialsOptions),
}
#[derive(Debug, Clone, Args)]
pub struct CredentialsOptions {
    /// Connection name from the configuration file.
    #[arg(long)]
    pub connection: String,
}
#[derive(Debug, Clone, Subcommand)]
pub enum ConnectionCommand {
    /// Test the model catalog; a conversation POST requires explicit opt-in.
    #[command(
        after_help = "Needs a running owner; --config does not select the file.\n  shellboy connection test --connection proxy\n  printf %s \"$KEY\" | shellboy connection test --base-url https://api.example/v1 --api-key-stdin\n  shellboy connection test --base-url http://localhost:8080/v1 --api-key-env LOCAL_KEY\n\nReports http_status, the model IDs, whether api_key_env is set in the owner's environment, and a failure class (auth, url, unreachable, timeout, ...). By default only the catalog is tested. --post-model MODEL additionally sends one paid synthetic conversation request."
    )]
    Test(ConnectionTestOptions),
}
#[derive(Debug, Clone, Args)]
pub struct ConnectionTestOptions {
    /// A saved connection; otherwise describe a candidate with --base-url.
    #[arg(long, conflicts_with_all = ["base_url", "api", "api_key_stdin", "api_key_env", "api_key_header", "no_ssl_verify"])]
    pub connection: Option<String>,
    /// API root of a candidate that is not saved, e.g. https://proxy.example/v1.
    #[arg(long)]
    pub base_url: Option<String>,
    /// Dialect of the candidate: responses (default), chat_completions or anthropic_messages.
    #[arg(long)]
    pub api: Option<String>,
    /// Read the candidate's key from standard input (never from an argument).
    #[arg(long, conflicts_with = "api_key_env")]
    pub api_key_stdin: bool,
    /// Environment variable that holds the candidate's key in the owner's environment.
    #[arg(long)]
    pub api_key_env: Option<String>,
    /// Header that carries the key instead of Authorization: Bearer.
    #[arg(long)]
    pub api_key_header: Option<String>,
    /// Do not verify the candidate's HTTPS certificate.
    #[arg(long)]
    pub no_ssl_verify: bool,
    /// Also send one paid synthetic conversation POST to this model; never retried.
    #[arg(long)]
    pub post_model: Option<String>,
    /// Send one small prompt to a saved agent connection; may use quota.
    #[arg(long, requires = "connection", conflicts_with = "post_model")]
    pub try_reply: bool,
}
const MAX_STDIN_KEY_BYTES: usize = 8 * 1024;
/// One line from standard input; a single trailing line break is dropped.
async fn read_key<R: AsyncRead + Unpin>(reader: &mut R) -> Result<String, ApiError> {
    let mut bytes = Vec::new();
    reader
        .take((MAX_STDIN_KEY_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| ApiError::new(ErrorCode::IoFailed, "cannot read the key from stdin"))?;
    if bytes.len() > MAX_STDIN_KEY_BYTES {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "the key on stdin is too long",
        ));
    }
    let mut key =
        String::from_utf8(bytes).map_err(|_| invalid("the key on stdin must be valid UTF-8"))?;
    if key.ends_with('\n') {
        key.pop();
        if key.ends_with('\r') {
            key.pop();
        }
    }
    Ok(key)
}
#[derive(Debug, Clone, Subcommand)]
pub enum ConfigCliCommand {
    #[command(flatten)]
    Setup(crate::config_setup::ConfigCommand),
    /// Read what the running owner loaded and the current file; credential values are never returned.
    #[command(
        after_help = "Needs a running owner; --config does not select the file. Use the returned file.content_hash as --expected-hash for config set."
    )]
    Get,
    /// Change named configuration fields; connections/defaults apply live, except the embedding connection.
    #[command(
        after_help = "Needs a running owner; --config does not select the file.\n  shellboy config set --expected-hash HASH --set default_model=my-model --set ui.bell=false\n\nFIELD is a TOML dotted key, e.g. connections.proxy.base_url or connections.\"my.proxy\".base_url. For a dotted connection name, preserve the TOML quotes: --set 'connections.\"my.proxy\".base_url=https://example.test/v1'. VALUE is JSON when it parses as JSON and a plain string otherwise; write '\"123\"' for the string 123. Credentials stay in the environment: api_key_env takes a variable name."
    )]
    Set(ConfigSetOptions),
    /// Adopt hand edits for future work; startup settings still require a restart.
    Adopt {
        /// The current file.content_hash from config get.
        #[arg(long)]
        expected_hash: String,
    },
}
#[derive(Debug, Parser)]
#[command(name = "/config", disable_help_subcommand = true)]
struct ConfigSlash {
    #[command(subcommand)]
    verb: ConfigSlashVerb,
}

#[derive(Debug, Subcommand)]
enum ConfigSlashVerb {
    /// Read the running owner's loaded and current settings.
    Get,
    /// Update the running owner's settings with the current content hash.
    Set(ConfigSetOptions),
    /// Check configuration using the active session's paths.
    Check,
}

pub(crate) fn config_slash(text: &str) -> Result<ConfigSlashAction, String> {
    let words = shlex::split(text).ok_or_else(|| "Unclosed quote or escape".to_owned())?;
    let parsed = ConfigSlash::try_parse_from(
        std::iter::once("/config").chain(words.iter().map(String::as_str)),
    )
    .map_err(|error| error.to_string())?;
    let command = match parsed.verb {
        ConfigSlashVerb::Get => wire::Command::ConfigGet(wire::ConfigGetArgs {}),
        ConfigSlashVerb::Set(options) => {
            wire::Command::ConfigSet(options.into_args().map_err(|error| error.message)?)
        }
        ConfigSlashVerb::Check => return Ok(ConfigSlashAction::Check),
    };
    command.validate().map_err(|error| error.message)?;
    Ok(ConfigSlashAction::Owner(Box::new(command)))
}

#[derive(Debug, Clone, Args)]
pub struct ConfigSetOptions {
    /// file.content_hash from config get; refused if the file has changed since.
    #[arg(long)]
    pub expected_hash: Option<String>,
    /// FIELD=VALUE; repeatable.
    #[arg(long = "set", value_name = "FIELD=VALUE")]
    pub set: Vec<String>,
    /// Remove FIELD so its default applies; repeatable.
    #[arg(long = "unset", value_name = "FIELD")]
    pub unset: Vec<String>,
}
impl ConfigSetOptions {
    fn into_args(self) -> Result<wire::ConfigSetArgs, ApiError> {
        let mut changes = Vec::with_capacity(self.set.len() + self.unset.len());
        for item in self.set {
            let (field, text) = item
                .split_once('=')
                .ok_or_else(|| invalid("--set takes FIELD=VALUE"))?;
            let value = serde_json::from_str(text)
                .unwrap_or_else(|_| serde_json::Value::String(text.to_owned()));
            if value.is_null() {
                return Err(invalid(
                    "--set takes a value; use --unset FIELD to remove one",
                ));
            }
            changes.push(wire::ConfigChange {
                field: field.to_owned(),
                value: Some(value),
            });
        }
        changes.extend(
            self.unset
                .into_iter()
                .map(|field| wire::ConfigChange { field, value: None }),
        );
        Ok(wire::ConfigSetArgs {
            expected_hash: self.expected_hash,
            changes,
        })
    }
}
#[derive(Debug, Clone, Subcommand)]
pub enum EventsCommand {
    /// Long-poll: return which Threads changed after CURSOR, or time out. Re-read saved facts afterwards.
    Wait(EventsWaitOptions),
}
#[derive(Debug, Clone, Args)]
#[command(
    after_help = "Without --change-cursor the call returns a baseline cursor at once. Reuse result.change_cursor with --change-cursor. status=resync_required means re-read everything you show (owner restarted or the cursor fell out of the bounded window). Changes are hints that coalesce; read saved facts with thread get, history list, shell list, turn get. Up to 64 --thread filters. Clients must use an owner advertising the same protocol version. --text also returns unsaved answer text in live_text; reasoning content is excluded. --reasoning-activity returns active attempts without model text (status=text when an activity observation is new): a lossy preview for UI clients, never saved. reasoning_activity.elapsed_ms is local attempt elapsed time; received_bytes is observed UTF-8 reasoning bytes, not tokens, and is omitted while unknown. It never contains reasoning content. On gap=true, discard what you showed of that reply. What became of a reply comes only from attempt_ends, matched by Thread, attempt_id and reply_id (one attempt can write several replies): adopted means it is saved as node reply_id, so keep the text until you have read it; not_adopted means it was not saved. Saved output is what stays. --calls returns the calls external agents run now in open_calls (status=text when that list changed), complete for the asked Threads; it is absent while more=true: keep the list you have. omitted counts calls that did not fit, and open_calls_incomplete=true means a Thread was left out, so its absence does not mean that nothing runs."
)]
pub struct EventsWaitOptions {
    /// Cursor from a previous events wait; omit for a baseline.
    #[arg(long)]
    pub change_cursor: Option<String>,
    /// Only report this Thread; repeat for up to 64 Threads.
    #[arg(long = "thread")]
    pub thread_ids: Vec<String>,
    #[arg(long, default_value_t = wire::DEFAULT_WAIT_TIMEOUT_MS)]
    pub timeout_ms: u64,
    /// Also return unsaved non-reasoning answer text being written now (a lossy preview for UI clients).
    #[arg(long)]
    pub text: bool,
    /// Return bounded active-attempt metadata, never model text.
    #[arg(long)]
    pub reasoning_activity: bool,
    /// Also return which shell executions committed output (IDs only); read it with shell read.
    #[arg(long)]
    pub output: bool,
    /// Also return the calls external agents run now, each with its label and start time.
    #[arg(long)]
    pub calls: bool,
}
#[derive(Debug, Clone, Subcommand)]
pub enum UsageCommand {
    Get(UsageOptions),
}
#[derive(Debug, Clone, Args)]
pub struct UsageOptions {
    /// Inspect one saved attempt's usage, cache diagnostic and request byte facts.
    #[arg(long="attempt", conflicts_with_all=["thread_id","run_id","turn_id","include_children","since","since_node_id","until","group_by","timezone","limit","cursor"])]
    pub attempt_id: Option<String>,
    /// Return bounded saved-attempt groups instead of ungrouped totals.
    #[arg(long, value_parser = ["hour", "day", "thread", "model", "shell-exit"])]
    pub group_by: Option<String>,
    /// Bucket timezone: local (owner default), UTC, or a fixed +HH:MM/-HH:MM.
    #[arg(long, requires = "group_by")]
    pub timezone: Option<String>,
    /// Cap groups per response (1..=168). Omit for a frame-sized response; shell-exit defaults to 168.
    #[arg(long, requires = "group_by")]
    pub limit: Option<u32>,
    #[arg(long, requires = "group_by")]
    pub cursor: Option<String>,
    #[arg(long, conflicts_with = "since_node_id")]
    pub since: Option<String>,
    /// Start at this saved node; mutually exclusive with --since.
    #[arg(long = "since-node", conflicts_with = "since")]
    pub since_node_id: Option<String>,
    #[arg(long)]
    pub until: Option<String>,
    #[arg(long="thread", conflicts_with_all=["run_id","turn_id"])]
    pub thread_id: Option<String>,
    #[arg(long = "run", conflicts_with = "turn_id")]
    pub run_id: Option<String>,
    #[arg(long = "turn")]
    pub turn_id: Option<String>,
    #[arg(long="include-children", conflicts_with_all=["run_id","turn_id"])]
    pub include_children: bool,
}

#[derive(Debug, Clone, Subcommand)]
pub enum ModelCommand {
    List(ModelListOptions),
}
#[derive(Debug, Clone, Args)]
pub struct ModelListOptions {
    /// Connection name; otherwise use the target thread or owner default.
    #[arg(long)]
    pub connection: Option<String>,
    /// Thread whose connection to use; defaults to the authenticated caller.
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
}
#[derive(Debug, Clone, Subcommand)]
pub enum LayerCommand {
    Add(LayerWriteOptions),
    List(LayerListOptions),
    Get(LayerKeyOptions),
    /// Stream the current body of one exact file-backed instruction layer.
    Read(LayerReadOptions),
    Update(LayerUpdateOptions),
    Remove(LayerRemoveOptions),
}

#[derive(Debug, Clone, Args)]
pub struct LayerScopeOptions {
    #[arg(long, conflicts_with = "thread_id")]
    global: bool,
    #[arg(long = "thread")]
    thread_id: Option<String>,
}
impl LayerScopeOptions {
    fn args(self) -> Result<wire::LayerArgs, ApiError> {
        if !self.global && self.thread_id.is_none() {
            return Err(ApiError::new(
                wire::ErrorCode::InvalidArgument,
                "Select --global or --thread",
            ));
        }
        Ok(wire::LayerArgs {
            thread_id: self.thread_id,
            id: None,
            owner: None,
            file: None,
            text: None,
            order: None,
            registration_id: None,
            enabled: None,
        })
    }
}
#[derive(Debug, Clone, Args)]
pub struct LayerListOptions {
    #[command(flatten)]
    scope: LayerScopeOptions,
    #[arg(long, default_value_t = wire::DEFAULT_LIST_LIMIT)]
    limit: u32,
    #[arg(long)]
    cursor: Option<String>,
}

#[derive(Debug, Clone, Args)]
pub struct LayerKeyOptions {
    #[command(flatten)]
    scope: LayerScopeOptions,
    #[arg(long)]
    id: String,
    #[arg(long)]
    owner: Option<String>,
}
impl LayerKeyOptions {
    fn args(self) -> Result<wire::LayerArgs, ApiError> {
        let mut args = self.scope.args()?;
        args.id = Some(self.id);
        args.owner = self.owner;
        Ok(args)
    }
}
#[derive(Debug, Clone, Args)]
pub struct LayerReadOptions {
    #[command(flatten)]
    key: LayerKeyOptions,
    #[arg(long)]
    expected_path: String,
    #[arg(long)]
    registration_id: Option<String>,
    #[arg(long)]
    launch_provided: bool,
}
impl LayerReadOptions {
    fn args(self) -> Result<wire::LayerReadArgs, ApiError> {
        let key = self.key.args()?;
        Ok(wire::LayerReadArgs {
            thread_id: key.thread_id,
            owner: key.owner,
            id: key.id.expect("CLI layer ID"),
            expected_path: self.expected_path,
            registration_id: self.registration_id,
            launch_provided: self.launch_provided,
            cursor: None,
        })
    }
}
#[derive(Debug, Clone, Args)]
pub struct LayerWriteOptions {
    #[command(flatten)]
    key: LayerKeyOptions,
    #[arg(long, required_unless_present = "text", conflicts_with = "text")]
    file: Option<String>,
    #[arg(long)]
    text: Option<String>,
    #[arg(long, allow_hyphen_values = true)]
    order: Option<i64>,
}
impl LayerWriteOptions {
    fn args(self) -> Result<wire::LayerArgs, ApiError> {
        let mut args = self.key.args()?;
        args.file = self.file;
        args.text = self.text;
        args.order = self.order;
        Ok(args)
    }
}
#[derive(Debug, Clone, Args)]
pub struct LayerUpdateOptions {
    #[command(flatten)]
    key: LayerKeyOptions,
    #[arg(long, conflicts_with = "text")]
    file: Option<String>,
    #[arg(long)]
    text: Option<String>,
    #[arg(long, allow_hyphen_values = true)]
    order: Option<i64>,
    #[arg(long, action = clap::ArgAction::Set)]
    enabled: Option<bool>,
    #[arg(long = "registration")]
    registration_id: Option<String>,
}
impl LayerUpdateOptions {
    fn args(self) -> Result<wire::LayerArgs, ApiError> {
        let mut args = self.key.args()?;
        args.file = self.file;
        args.text = self.text;
        args.order = self.order;
        args.enabled = self.enabled;
        args.registration_id = self.registration_id;
        Ok(args)
    }
}
#[derive(Debug, Clone, Args)]
pub struct LayerRemoveOptions {
    #[command(flatten)]
    key: LayerKeyOptions,
    #[arg(long = "registration")]
    registration_id: Option<String>,
}

#[derive(Debug, Clone, Subcommand)]
pub enum ThreadCommand {
    List(ListOptions),
    Get(ThreadOptions),
    /// Measure the stored data referenced by one exact Thread.
    Size(ThreadSizeOptions),
    /// Save retained conversation history as a JSONL file.
    Export(crate::thread_export::ExportOptions),
    /// Create a new Thread from a verified JSONL export.
    Import {
        #[arg(long = "in")]
        input: PathBuf,
    },
    /// Create a saved Thread; send a message separately to start work.
    #[command(
        after_help = "Delegate from a parent model shell:\n  shellboy thread create --parent-thread THREAD_ID\n  shellboy message ask --thread CHILD_THREAD_ID --text 'Read-only audit; reply with findings and evidence'\n\nRead result.thread_id from create, then track the separate message_id/run_id/turn_id from ask; reply.state and reply.node_id identify the child's reply. Guide: shellboy docs get --id shellboy/delegation"
    )]
    Create(ThreadCreateOptions),
    Fork(ThreadForkOptions),
    Delete(ThreadDeleteOptions),
    /// Preview or confirm deletion of an exact set of Threads.
    DeleteSet(ThreadDeleteSetOptions),
    /// Release originals of eligible summaries and spills in this Thread (irreversible).
    #[command(
        after_help = "Preview with --dry-run. Omit --before to include all eligible replacements; otherwise the node is an exclusive cut on the current path. Read the listed originals and save any knowledge you want to keep before confirming with --confirm MARKER. A changed range requires a new preview. Paid vectors stay stored. GC makes pages reusable; physical shrink requires an explicit offline storage vacuum."
    )]
    Prune(ThreadPruneOptions),
    /// Cut this Thread's selected path back to a node; the removed part stays as a child Thread.
    #[command(
        after_help = "Same Thread, same ID and title; the path now ends at NODE:\n  shellboy thread rewind --thread THREAD_ID --node NODE_ID\n\nThe removed part is kept as a new child Thread (branch_thread_id in the result); opening it undoes the rewind. There is no in-place forward. NODE is a node on the selected path, or an original inside a summary this Thread holds (not after `thread prune`). Conversation only: shell executions and child Threads started after NODE are listed, not undone. Refused while the Thread has a live Run or messages with unknown path admission, so a model cannot rewind the Thread it is running in; it can rewind another idle Thread. `--run RUN_ID` instead atomically stops that exact recovery_wait Run and rewinds, refusing retained owners without cancelling them. It requires `--thread`; no Run is inferred. Attachments whose message leaves the path are not sent. `--dry-run` reports the same facts (removed range, what is not undone) without changing anything."
    )]
    Rewind(ThreadRewindOptions),
    /// Show the branch tree: Threads forked, edited or rewound from this one, and where they diverge.
    #[command(
        after_help = "A branch is a child Thread that shares a path prefix with its parent (fork, /edit, `thread rewind`). Read-only and bounded:\n  shellboy thread branches [--thread THREAD_ID] [--limit N] [--cursor TOKEN]\n\nItems are the Threads of the family of THREAD_ID (its topmost live ancestor and everything below), ancestors first then breadth first. Each item has: parent_thread_id, state (current, ancestor, branch), running, pruned_originals, divergence (the last node shared with the parent, its request, and whether the parent continues), tip (last request, time), size (path_nodes; bytes is null: not summed). Bounds: 256 Threads per family (family_truncated), 32 ancestors, 256 path rows searched for a last request, 160 excerpt characters, 1..=200 items per page. Open a branch with `shellboy thread get` or in the TUI (/switch ID); delete or prune it with `thread delete` / `thread prune`."
    )]
    Branches(ThreadBranchesOptions),
    /// Inspect deletion blockers and direct references without deleting anything.
    DeletePreview(ThreadDeleteOptions),
    /// Hide Threads from the default list without deleting anything; reversible.
    #[command(
        after_help = "Archive is organization only: history, search, usage and receiving messages are unchanged, and it frees no storage (`thread delete` is separate). Hidden from `thread list` unless `--archived include|only`. A new Run on an archived Thread unarchives it. Nothing is archived automatically.\n  shellboy thread archive --thread ID [--thread ID ...] [--descendants]\n\nUp to 200 explicit IDs; `--descendants` adds the current subtree (a selection over 256 Threads is refused with input_limit). Omitting --thread archives the calling Thread. To archive many finished Threads, list first, then pass the IDs:\n  shellboy thread list --limit 200\n  shellboy thread archive --thread ID1 --thread ID2\n\nAllowed while a Run is live (it keeps running; `status` and Watch still show it). Does not change updated_at, so list order does not move. Result: archived, already, not_found."
    )]
    Archive(ThreadArchiveOptions),
    /// Return archived Threads to the default list.
    #[command(
        after_help = "  shellboy thread unarchive --thread ID [--thread ID ...] [--descendants]\n\nSame selection rules as `thread archive`. Result: unarchived, already, not_found. Find archived Threads with `shellboy thread list --archived only`."
    )]
    Unarchive(ThreadArchiveOptions),
    /// Add or remove tags on Threads: free labels for placement and cross-cutting views.
    #[command(
        after_help = "Tags are organization only: history, search, usage and receiving messages are unchanged, and they never change updated_at. A Thread may carry at most 64 tags; a tag is one line of at most 128 characters without control characters (surrounding spaces are trimmed; case matters). Tags are not inherited by create, fork or rewind.\n  shellboy thread tag --thread ID [--thread ID ...] --add TAG [--add TAG ...] [--remove TAG ...]\n\nUp to 200 explicit IDs and up to 64 tags to add and to remove per call. Omitting --thread tags the calling Thread. Result: changed (Threads whose tags changed), unchanged, not_found. Find Threads with `shellboy thread list --tag TAG` (repeat for AND) and the names in use with `shellboy thread tags`. To archive everything with a tag, list first, then pass the IDs to `thread archive`."
    )]
    Tag(ThreadTagOptions),
    /// List the distinct tag names in use, in byte order (names only, no counts).
    #[command(
        after_help = "  shellboy thread tags [--limit N] [--cursor CURSOR]\n\nPages of at most 200 names; pass next_cursor back as --cursor. Tags on deleted Threads are not listed."
    )]
    Tags(ThreadTagsOptions),
    /// List the distinct saved working directories of Threads, in byte order (paths only, no counts).
    #[command(
        after_help = "  shellboy thread cwds [--limit N] [--cursor CURSOR]\n\nPages of at most 200 paths; pass next_cursor back as --cursor. Every non-deleted Thread counts, archived ones included, so a directory used only by archived Threads is listed. List its Threads with `shellboy thread list --cwd PATH [--archived include|only]`."
    )]
    Cwds(ThreadTagsOptions),
    Set(ThreadSetOptions),
    /// Debug: assemble a saved Thread's request without sending it; read-only, no owner.
    #[command(
        after_help = "Inspect what a Thread sends, for example to find where two requests diverge:\n  shellboy thread request --thread THREAD_ID\n  shellboy thread request --thread THREAD_ID --attempt ATTEMPT_ID --compare-attempt NEXT_ATTEMPT_ID\n\nOpens the data directory's database read-only and never calls a model. Items list type, role, characters and a short hash; --body adds the body JSON. Headers and credentials are never shown; configured extra_body values appear as hashes. Parts saved state cannot determine are reported as unknown."
    )]
    Request(crate::request_inspect::RequestOptions),
}
#[derive(Debug, Clone, Subcommand)]
pub enum DraftCommand {
    /// List restorable or submitted draft records without loading their bodies.
    List {
        #[arg(long)]
        thread: Option<String>,
        #[arg(long, value_parser = draft_list_kind_parser(), default_value = "restorable")]
        kind: wire::DraftListKind,
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=200))]
        limit: u32,
        #[arg(long)]
        cursor: Option<String>,
    },
}
#[derive(Debug, Clone, Subcommand)]
pub enum MessageCommand {
    /// Save an instruction; acceptance is separate from execution and answer completion.
    #[command(
        after_help = "Submit and follow the returned assignment:\n  shellboy message send --thread THREAD_ID --text 'Summarize the findings'\n  shellboy message get --message MESSAGE_ID\n  shellboy turn get --turn TURN_ID\n  shellboy history read --node END_MESSAGE_NODE_ID --limit-bytes 65536\n\nWith attachments from --attach-file or --stdin-json, inspect an uncertain final submit with operation get; do not rerun the send with the old or a fresh operation ID.\n\nUse only IDs returned for this request. pending has no assigned Turn yet; inspect the same message instead of sending it again. Guide: shellboy docs get --id shellboy/delegation"
    )]
    Send(MessageSendOptions),
    /// Request a reply from a named recipient or another Thread.
    #[command(
        after_help = "  shellboy message ask --thread CHILD_THREAD_ID --text 'Report what you verified'\n  shellboy message ask --to human --text 'Choose A or B'\n  shellboy message ask --to claude --text 'Review the proposed change'\n  shellboy message get --message MESSAGE_ID\n\nFor an Ask to human, their ordinary input in the asking Thread closes the pending duty. Acceptance opens one reply duty. It does not prove delivery, execution, or an answer. Check delivery_status on the same message, inspect assigned Run and Turn IDs when present, and use reply.state and reply.node_id to identify the actual reply. A cancelled or otherwise closed duty without a reply is not an answer. Named recipients require model origin; thread_id identifies the asking Thread. Guide: shellboy docs get --id shellboy/delegation"
    )]
    Ask(MessageAskOptions),
    /// List asks by reply state without marking them read.
    List(MessageListOptions),
    /// Count messages awaiting delivery to exact target Threads.
    Pending {
        #[arg(long = "thread", required = true)]
        thread_ids: Vec<String>,
    },
    /// List named recipients with pending asks and their bounded counts.
    Recipients {
        #[arg(long, default_value_t = wire::DEFAULT_LIST_LIMIT)]
        limit: u32,
        #[arg(long)]
        cursor: Option<String>,
    },
    /// Reply once to a received reply-expected message.
    #[command(
        after_help = "Do not reply to your own Ask. If ordinary input already answered a human Ask in its Thread, a later otherwise-authorized reply returns invalid_state: reply is already terminal."
    )]
    Reply(MessageReplyOptions),
    /// Settle an unanswered Ask to a named recipient as ignored.
    Ignore(MessageOptions),
    /// Inspect saved delivery facts; read the original body separately with history read.
    #[command(
        after_help = "  shellboy message get --message MESSAGE_ID\n  shellboy history read --node MESSAGE_ID --limit-bytes 65536\n\nInspect delivery_status and existing context.hold_reason. terminal_before_path_admission is a held reason: the assigned Run/Turn ended before path admission, not proof of receipt termination or body loss. Saved context is not live delivery proof; history read reads retained body without resending it. A missing body is unknown/unavailable, not permission to invent it.\nA rewind does not by itself prove these inputs were lost. Explicit human resume can admit eligible old held inputs, so a fresh manual resend can duplicate their instructions. Do not automatically repair, resend or create a new sender notice.\nGuide: shellboy docs get --id shellboy/recovery-and-storage"
    )]
    Get(MessageOptions),
    /// Cancel queued delivery or withdraw your pending reply request after delivery. Admitted history is retained.
    /// An accepted answer stays; send a correction instead.
    Cancel(MessageCancelOptions),
}
#[derive(Debug, Clone, Subcommand)]
pub enum OperationCommand {
    /// Inspect a receipt and downstream targets before repeating an uncertain mutation.
    #[command(
        after_help = "  shellboy operation get --operation OPERATION_ID\n\nUse error.details.operation_id if an automatically assigned ID was returned after a connection failure. An unavailable receipt does not prove the side effect never happened. This lookup allocates no receipt. --operation selects the saved receipt; global --operation-id only identifies this lookup request. Guide: shellboy docs get --id shellboy/recovery-and-storage"
    )]
    Get(OperationOptions),
    /// Cancel an exact in-flight observation, not the work it observes.
    Cancel(OperationOptions),
}
#[derive(Debug, Clone, Subcommand)]
pub enum RunCommand {
    /// Inspect native state, current Turn, ownership, and saved recovery reason.
    Get(RunOptions),
    /// Read state and owning Thread for exact Run IDs.
    List(RunListOptions),
    /// Explicitly retry a recovery-wait Turn after inspecting and fixing its cause.
    #[command(
        after_help = "Inspect first: shellboy run get --run RUN_ID\nThe response acknowledges acceptance, not execution success. Follow its exact run_id/turn_id, not the Thread's latest Turn:\n  shellboy wait --conditions-json '[{\"type\":\"turn_completed\",\"turn_id\":\"ACK_TURN_ID\"}]' --timeout-ms 30000\n  shellboy turn get --turn ACK_TURN_ID\nInspect snapshot.state, context.recovery_reason and end_message_node_id. satisfied is not necessarily success; recovery_wait requires another explicit decision. Timeout/interrupted observation does not stop the target. No attempt ID exists until model preparation.\nFor repeated same-reason recovery, capture a thread_settled cursor BEFORE retry; filter changes by the acknowledged Run/Turn. Without that baseline, or after cursor expiry, the retry epoch is unknown.\nRemaining held inputs can keep recovery_wait while a bounded 128-input unit progresses without a model call. Replaying the same operation ID returns the saved acknowledgement, not the next unit.\nGuide: shellboy docs get --id shellboy/recovery-and-storage\nAny caller may retry; act only on Runs you started or were asked to handle. Terminal Runs are not revived; do not repeat an unconfirmed side effect under a new ID."
    )]
    Retry(RunOptions),
    /// Request stopping this Run and its owned work; inspect state to confirm termination.
    Stop(RunStopOptions),
}
#[derive(Debug, Clone, Subcommand)]
pub enum TurnCommand {
    /// Inspect state and end_message_node_id; fetch the end message with history read.
    #[command(
        after_help = "  shellboy turn get --turn TURN_ID\n  shellboy history read --node END_MESSAGE_NODE_ID --limit-bytes 65536\n\nFetch only a returned end_message_node_id. A completed agent Turn may name a delegated step or have no end node; do not substitute older History. Guide: shellboy docs get --id shellboy/delegation"
    )]
    Get(TurnOptions),
    /// Read saved state and recovery facts for exact Turn IDs.
    List(TurnListOptions),
    /// Interrupt this Turn without stopping the Run.
    Interrupt(TurnOptions),
}
#[derive(Debug, Clone, Subcommand)]
pub enum FileCommand {
    /// Read a regular file page and return its identity and base64 bytes.
    Read(FileReadOptions),
}

#[derive(clap::Args, Debug, Clone)]
pub struct FileReadOptions {
    /// Absolute path on the owner, or a path relative to --thread's cwd.
    pub path: String,
    /// Exact Thread UUID for a relative path (not a prefix).
    #[arg(long = "thread", value_parser = clap::value_parser!(uuid::Uuid))]
    pub thread_id: Option<uuid::Uuid>,
    /// Byte offset returned by the previous page.
    #[arg(long, default_value_t = 0)]
    pub offset: u64,
    /// The previous page's identity as a JSON object.
    #[arg(long)]
    pub expect: Option<String>,
}

impl FileReadOptions {
    pub fn args(&self, thread_cwd: Option<&Path>) -> Result<wire::FileReadArgs, ApiError> {
        let path = Path::new(&self.path);
        let path = match (path.is_absolute(), self.thread_id, thread_cwd) {
            (true, None, _) => path.to_path_buf(),
            (false, Some(_), Some(cwd)) if cwd.is_absolute() && !self.path.is_empty() => {
                if path.has_root()
                    || matches!(
                        path.components().next(),
                        Some(std::path::Component::Prefix(_))
                    )
                {
                    return Err(invalid("File path must be relative to the Thread cwd"));
                }
                cwd.join(path)
            }
            _ => {
                return Err(invalid(
                    "Use an absolute file path, or a relative path with an exact --thread",
                ));
            }
        };
        let expected = self
            .expect
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|_| invalid("--expect must be a file identity JSON object"))?;
        let args = wire::FileReadArgs {
            path: path
                .to_str()
                .ok_or_else(|| invalid("File path must be UTF-8"))?
                .to_owned(),
            offset: self.offset,
            expected,
        };
        use crate::protocol::ValidateArgument;
        args.validate()?;
        Ok(args)
    }
}

#[derive(Subcommand, Debug, Clone)]
pub enum HistoryCommand {
    List(HistoryListOptions),
    /// Read the selected path around an end, position or node: bounded, no cursor.
    #[command(
        after_help = "  shellboy history window --thread THREAD_ID --before 20\n  shellboy history window --thread THREAD_ID --ordinal 4000 --before 10 --after 10\n\nWith no --ordinal/--node the window ends at the last node. Each item carries selection.ordinal; total is one past the last ordinal and revision changes on append, rewind and compaction. An append keeps every earlier position valid; a stale position fails with cursor_expired (details: revision, total). Pass --expect-node with --ordinal to detect a rewound or compacted path."
    )]
    Window(HistoryWindowOptions),
    Read(HistoryReadOptions),
    Search(SearchOptions),
    Relations(HistoryRelationsOptions),
}
#[derive(clap::Subcommand, Debug, Clone)]
pub enum ArtifactCommand {
    /// Add artifact metadata.
    Add {
        #[arg(long = "thread")]
        thread_id: String,
        #[arg(long)]
        uri: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        mime: Option<String>,
    },
    /// Update artifact metadata.
    Update {
        #[arg(long = "artifact")]
        artifact_id: String,
        #[arg(long)]
        uri: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        mime: Option<String>,
    },
    /// List artifact metadata.
    List {
        #[arg(long = "thread")]
        thread_id: Option<String>,
        #[arg(long)]
        scheme: Option<String>,
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long, default_value_t=wire::DEFAULT_LIST_LIMIT)]
        limit: u32,
    },
    /// Get artifact metadata.
    Get {
        #[arg(long = "artifact")]
        artifact_id: String,
        #[arg(id="artifact_version", long="version", conflicts_with_all=["limit", "cursor"])]
        version: Option<i64>,
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long)]
        limit: Option<u32>,
    },
    /// Remove artifact metadata.
    Remove {
        #[arg(long = "artifact")]
        artifact_id: String,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum ServiceCommand {
    /// Save and immediately start a service.
    Add {
        #[arg(long = "thread")]
        thread_id: Option<String>,
        #[arg(long)]
        cwd: Option<String>,
        #[arg(long)]
        description: Option<String>,
        /// Optional name unique in this Thread.
        #[arg(long)]
        name: Option<String>,
        /// A single shell command string, interpreted by the owner's configured shell.
        #[arg(long, allow_hyphen_values = true)]
        command: String,
    },
    List {
        #[arg(long = "thread")]
        thread_id: Option<String>,
    },
    /// Inspect one saved service without reading its endpoint.
    Get {
        #[arg(long = "service")]
        service_id: String,
    },
    /// Change the name; pass an empty string to clear it.
    Set {
        #[arg(long = "service")]
        service_id: String,
        #[arg(long)]
        name: String,
    },
    /// Read one live endpoint. Output contains a secret; do not log it.
    Endpoint {
        #[arg(long = "service", required_unless_present = "thread_id", conflicts_with_all = ["thread_id", "name"])]
        service_id: Option<String>,
        #[arg(long = "thread", requires = "name")]
        thread_id: Option<String>,
        #[arg(long, requires = "thread_id")]
        name: Option<String>,
    },
    Start {
        #[arg(long = "service")]
        service_id: String,
    },
    Stop {
        #[arg(long = "service")]
        service_id: String,
    },
    Remove {
        #[arg(long = "service")]
        service_id: String,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum ScheduleCommand {
    /// Add a scheduled shell command.
    Add(ScheduleAddOptions),
    /// Change a schedule's description, notices, or both.
    #[command(group(clap::ArgGroup::new("change").required(true).multiple(true).args(["description", "notify"])))]
    Set {
        #[arg(long = "schedule")]
        schedule_id: String,
        #[arg(long)]
        description: Option<String>,
        /// Owner notice to send to the Thread, repeatable; `none` clears them.
        #[arg(long, value_parser = schedule_notify_parser())]
        notify: Vec<wire::ScheduleNotify>,
    },
    Enable {
        #[arg(long = "schedule")]
        schedule_id: String,
    },
    Disable {
        #[arg(long = "schedule")]
        schedule_id: String,
    },
    Remove {
        #[arg(long = "schedule")]
        schedule_id: String,
    },

    /// List schedules and their latest saved results.
    List {
        #[arg(long = "thread")]
        thread_id: Option<String>,
    },
}

#[derive(Debug, Clone, Args)]
#[command(group(clap::ArgGroup::new("when").required(true).args(["cron", "at", "delay"])))]
#[command(
    after_help = "Bash: shellboy schedule add --in 10m --command 'echo ready'\nPowerShell: shellboy schedule add --in 10m --command 'Write-Output ready'"
)]
pub struct ScheduleAddOptions {
    #[arg(long = "thread")]
    thread_id: Option<String>,
    #[arg(long)]
    cron: Option<String>,
    #[arg(long)]
    at: Option<String>,
    #[arg(long = "in", value_parser=parse_schedule_delay)]
    delay: Option<u64>,
    #[arg(long)]
    cwd: Option<String>,
    #[arg(long)]
    description: Option<String>,
    /// Owner notice to send to the Thread, repeatable; `skipped` sends one ordinary message per skipped occurrence.
    #[arg(long, value_parser = schedule_notify_parser())]
    notify: Vec<wire::ScheduleNotify>,
    /// A single shell command string, interpreted by the owner's configured shell.
    #[arg(long, allow_hyphen_values = true)]
    command: String,
}

impl From<ServiceCommand> for wire::Command {
    fn from(command: ServiceCommand) -> Self {
        match command {
            ServiceCommand::Add {
                thread_id,
                cwd,
                description,
                name,
                command,
            } => Self::ServiceAdd(wire::ServiceAddArgs {
                thread_id,
                cwd,
                description,
                name,
                command,
            }),
            ServiceCommand::List { thread_id } => {
                Self::ServiceList(wire::ThreadTarget { thread_id })
            }
            ServiceCommand::Get { service_id } => {
                Self::ServiceGet(wire::ServiceTarget { service_id })
            }
            ServiceCommand::Set { service_id, name } => {
                Self::ServiceSet(wire::ServiceSetArgs { service_id, name })
            }
            ServiceCommand::Endpoint {
                service_id,
                thread_id,
                name,
            } => Self::ServiceEndpoint(wire::ServiceEndpointArgs {
                service_id,
                thread_id,
                name,
            }),
            ServiceCommand::Start { service_id } => {
                Self::ServiceStart(wire::ServiceTarget { service_id })
            }
            ServiceCommand::Stop { service_id } => {
                Self::ServiceStop(wire::ServiceTarget { service_id })
            }
            ServiceCommand::Remove { service_id } => {
                Self::ServiceRemove(wire::ServiceTarget { service_id })
            }
        }
    }
}

impl From<ScheduleCommand> for wire::Command {
    fn from(command: ScheduleCommand) -> Self {
        match command {
            ScheduleCommand::Add(a) => Self::ScheduleAdd(wire::ScheduleAddArgs {
                thread_id: a.thread_id,
                cron: a.cron,
                at: a.at,
                in_seconds: a.delay,
                cwd: a.cwd,
                description: a.description,
                notify: a.notify,
                command: a.command,
            }),
            ScheduleCommand::Set {
                schedule_id,
                description,
                notify,
            } => Self::ScheduleSet(wire::ScheduleSetArgs {
                schedule_id,
                description,
                notify: (!notify.is_empty()).then_some(notify),
            }),
            ScheduleCommand::Enable { schedule_id } => {
                Self::ScheduleEnable(wire::ScheduleTarget { schedule_id })
            }
            ScheduleCommand::Disable { schedule_id } => {
                Self::ScheduleDisable(wire::ScheduleTarget { schedule_id })
            }
            ScheduleCommand::Remove { schedule_id } => {
                Self::ScheduleRemove(wire::ScheduleTarget { schedule_id })
            }
            ScheduleCommand::List { thread_id } => {
                Self::ScheduleList(wire::ThreadTarget { thread_id })
            }
        }
    }
}

#[derive(Parser)]
#[command(name = "", disable_help_subcommand = true)]
struct ScheduledWorkSlash {
    #[command(subcommand)]
    command: ScheduledWorkCommand,
}

#[derive(Subcommand)]
enum ScheduledWorkCommand {
    Schedule {
        #[command(subcommand)]
        command: ScheduleCommand,
    },
    Service {
        #[command(subcommand)]
        command: ServiceCommand,
    },
}

pub(crate) fn scheduled_work_slash(text: &str) -> Result<wire::Command, String> {
    // Tokenize only; no shell, expansion, or execution takes place here.
    let words = shlex::split(text).ok_or_else(|| "Unclosed quote or escape".to_owned())?;
    let parsed = ScheduledWorkSlash::try_parse_from(
        std::iter::once("/").chain(words.iter().map(String::as_str)),
    )
    .map_err(|error| {
        scheduled_command_argument_error(ScheduledWorkSlash::command(), &error, &words)
            .unwrap_or_else(|| error.to_string())
    })?;
    Ok(match parsed.command {
        ScheduledWorkCommand::Schedule { command } => command.into(),
        ScheduledWorkCommand::Service { command } => command.into(),
    })
}

/// Explain rejected positional input without echoing unrelated flag values.
pub fn scheduled_command_argument_error(
    mut grammar: clap::Command,
    error: &clap::Error,
    words: &[String],
) -> Option<String> {
    use clap::error::{ContextKind, ContextValue, ErrorKind};
    if error.kind() != ErrorKind::UnknownArgument {
        return None;
    }
    let ContextValue::String(argument) = error.get(ContextKind::InvalidArg)? else {
        return None;
    };
    grammar.build();
    let mut words = words.iter().peekable();
    let work = declared_subcommand(&grammar, &mut words, true)?;
    if !matches!(work.get_name(), "schedule" | "service") {
        return None;
    }
    let add = declared_subcommand(work, &mut words, true)?;
    if add.get_name() != "add" {
        return None;
    }
    let mut received = Vec::new();
    while let Some(word) = words.next() {
        if word == "--" {
            received.extend(words);
            break;
        }
        if skip_declared_option(add, word, &mut words) {
            continue;
        }
        // An unknown option before any program word is a misspelled flag;
        // Clap's own diagnostic explains it better than the --command hint.
        if received.is_empty() && word.starts_with('-') && word != "-" {
            return None;
        }
        received.push(word);
    }
    if !received.contains(&argument) && argument != "--" {
        return None;
    }
    Some(format!(
        "Unexpected positional arguments: {received:?}. Pass the entire shell program as --command '...'"
    ))
}

pub enum DiagnosticFamily {
    Json,
    Exec,
    Serve,
}

impl DiagnosticFamily {
    /// Select framing only; Clap already rejected this invocation.
    pub fn rejected(mut grammar: clap::Command, words: &[String]) -> Self {
        grammar.build();
        match declared_subcommand(&grammar, &mut words.iter().peekable(), false)
            .map(clap::Command::get_name)
        {
            Some("serve") => Self::Serve,
            Some("exec") => Self::Exec,
            _ => Self::Json,
        }
    }

    pub fn parsed(command: Option<&CliCommand>) -> Self {
        match command {
            Some(CliCommand::Serve(_)) => Self::Serve,
            Some(CliCommand::Exec(_)) => Self::Exec,
            _ => Self::Json,
        }
    }
}

fn declared_subcommand<'a>(
    command: &'a clap::Command,
    words: &mut std::iter::Peekable<std::slice::Iter<'_, String>>,
    stop_at_terminator: bool,
) -> Option<&'a clap::Command> {
    while let Some(word) = words.next() {
        if stop_at_terminator && word == "--" {
            return None;
        }
        if skip_declared_option(command, word, words) || word.starts_with('-') {
            continue;
        }
        return command.find_subcommand(word);
    }
    None
}

// Diagnostic traversal for the CLI's single-value long options. A missing
// value must not consume the following option or the end-of-options marker.
fn skip_declared_option(
    command: &clap::Command,
    word: &str,
    words: &mut std::iter::Peekable<std::slice::Iter<'_, String>>,
) -> bool {
    let Some(long) = word.strip_prefix("--") else {
        return false;
    };
    let (name, inline) = long
        .split_once('=')
        .map_or((long, false), |(name, _)| (name, true));
    let Some(arg) = command
        .get_arguments()
        .find(|arg| arg.get_long() == Some(name))
    else {
        return false;
    };
    if !inline
        && arg.get_action().takes_values()
        && words.peek().is_some_and(|next| {
            next.as_str() != "--"
                && (next.as_str() == "-"
                    || !next.starts_with('-')
                    || arg.is_allow_hyphen_values_set())
        })
    {
        words.next();
    }
    true
}

fn parse_schedule_delay(input: &str) -> Result<u64, String> {
    let value = input.trim_end_matches(['s', 'm', 'h', 'd']);
    let scale = match &input[value.len()..] {
        "" | "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        _ => 0,
    };
    value
        .parse::<u64>()
        .ok()
        .and_then(|value| value.checked_mul(scale))
        .filter(|v| *v > 0)
        .ok_or_else(|| "Specify a positive duration, such as 10m".into())
}

#[derive(Debug, Clone, Subcommand)]
pub enum ShellCommand {
    /// List saved executions across conversations without reading their output.
    List(ShellListOptions),
    /// Inspect the original command, recorded context, native state, and output completion.
    #[command(
        after_help = "  shellboy shell get --execution WORK_EXECUTION_ID\n  shellboy shell read --execution WORK_EXECUTION_ID --limit-bytes 65536\n\nWORK_EXECUTION_ID comes from the shell tool that started the work. The shell running this observation has a different ID. Guide: shellboy docs get --id shellboy/shell"
    )]
    Get(ExecutionOptions),
    /// Read saved raw output for this execution; this does not start or retry work.
    #[command(
        after_help = "  shellboy shell read --execution WORK_EXECUTION_ID --limit-bytes 65536\n  shellboy shell read --execution WORK_EXECUTION_ID --cursor CURSOR --limit-bytes 65536\n\nUse result.cursor from the preceding read. Keep the same execution and encoding. Check result.text/raw_bytes/output_complete and shell get state. A send CLI process can legitimately output message acceptance JSON; its execution ID is separate from the requested work. Guide: shellboy docs get --id shellboy/shell"
    )]
    Read(ShellReadOptions),
    Write(ShellWriteOptions),
    Eof(ExecutionOptions),
    /// Release the foreground wait without stopping the shell.
    Background(ExecutionOptions),
    Stop(ExecutionOptions),
}
#[derive(Debug, Clone, Subcommand)]
pub enum AttachmentCommand {
    Add(AttachmentAddOptions),
    List(AttachmentListOptions),
    /// Re-read selected attachment files without starting a Turn or sending anything.
    Reload(AttachmentReloadOptions),
    Remove(AttachmentRemoveOptions),
}
#[derive(Debug, Clone, Subcommand)]
pub enum IndexCommand {
    /// Job counts, spaces and pause state; takes no --kind.
    #[command(
        after_help = "--coverage adds `coverage_window`: per-source coverage for one bounded window of the selected Threads, sources or --scope all. Continue with --coverage-cursor set to the window's `next_cursor` and the same selection. Windows are separate reads; do not add them up into a total."
    )]
    Status(IndexStatusOptions),
    /// Inspect candidate counts without embedding requests or starting jobs.
    Preview(IndexOptions),
    /// Start paid indexing of explicitly selected history. Check preview first.
    Backfill(IndexOptions),
    /// Clear an index pause or retry previously authorized failed work; takes no --kind.
    #[command(
        after_help = "Run index preview first. While paused, retry clears the pause and retries no failed work. The preview is a snapshot of held recovery work that may resume; unsplit admissions have unknown size, and new messages are indexed again if automatic indexing is enabled. A pause discards ordinary queued work, including revert work. Use index preview and index backfill to see and add missing work."
    )]
    Retry(IndexTargetOptions),
    /// Build a candidate index; embedding API costs may apply. Check preview first.
    Rebuild(IndexRebuildOptions),
    /// Send one fixed embedding input (may incur charges) and retain its result.
    Probe(IndexProbeOptions),
    /// Shrink the active index to a quarter of its vector bytes without any API call.
    #[command(
        after_help = "Explicit only; nothing converts automatically. Preview first, then run:\n  shellboy index shrink --dry-run\n  shellboy index shrink\n  shellboy index status   # progress in `shrink`, result in `spaces`\n\nConverts the stored vectors of the active index to 8-bit values (int8) with a scale taken from those vectors. No embedding API is called and no history is read. Search keeps using the old index until the new one is complete; a failure or `--cancel` leaves the old one in place, and running `index shrink` again resumes. Afterwards rank order changes slightly, `distance` has a different scale, and new embeddings and search queries use the same fixed scale (larger values saturate).\n\nShrink only converts and never deletes: the old index stays, counts as logical data, and frees no disk until you remove it with `index remove`. Preview the switch back with `--revert --dry-run`, then pass the reviewed value with `--revert --requeue VALUE`. Only `automatic` can queue missing sources and incur charges. A pause, a rebuild in progress, or a different active space stops further pages. Sources already queued follow ordinary automatic indexing, including any later space selection or rebuild. A pause can discard them; use `index preview` and `index backfill` to find and add missing work. Guide: shellboy docs get --id shellboy/history-and-search"
    )]
    Shrink(IndexShrinkOptions),
    /// Delete one inactive index for good; recreating it means paid embedding.
    #[command(
        after_help = "Preview first; only the named space is deleted:\n  shellboy index remove --space SPACE_ID --dry-run\n  shellboy index remove --space SPACE_ID\n\nFind retained spaces in `index status` (`retained_remove_with`). Refused for the active index and for a space a conversion, rebuild or running request is using. Conversation history is not touched. The database file shrinks only with `storage vacuum`."
    )]
    Remove(IndexRemoveOptions),
}
#[derive(Debug, Clone, Subcommand)]
pub enum StorageCommand {
    /// Check SQLite integrity and foreign keys while the owner is stopped.
    Check,
    /// Shrink shellboy.db by rewriting it (owner stopped; explicit only). Reports sizes first.
    #[command(
        after_help = "Run with the owner stopped; refused while an owner holds the data directory.\n  shellboy storage vacuum --dry-run\n  shellboy storage vacuum\n\nReports reclaimable bytes (freelist pages x page size), file/WAL sizes and the free space VACUUM needs, and refuses if the filesystem lacks it. Never runs automatically. Run after `thread prune` and `storage collect --category history`."
    )]
    Vacuum(VacuumOptions),
    /// Remove rotated diagnostic logs or one explicitly selected maintenance scratch group.
    Clear(ScratchClearOptions),
    Status(StorageOptions),
    Collect(StorageOptions),
}

#[derive(Debug, Clone, Args)]
pub struct ScratchClearOptions {
    #[arg(long, conflicts_with_all = ["group", "file", "confirm_no_install"])]
    pub logs: bool,
    #[arg(value_parser = storage_clear_target_parser(), required_unless_present = "logs")]
    pub group: Option<StorageClearTarget>,
    /// Exact staging path (required for staging; need not appear in storage status).
    #[arg(long, value_name = "PATH")]
    pub file: Option<PathBuf>,
    /// Confirm independently that no installer or surviving child uses the scratch.
    #[arg(long)]
    pub confirm_no_install: bool,
}

#[derive(Debug, Clone)]
pub enum StorageClearTarget {
    EndpointTemps,
    Scratch(crate::storage::ScratchGroup),
}

fn storage_clear_target_parser() -> impl clap::builder::TypedValueParser<Value = StorageClearTarget>
{
    use clap::{
        ValueEnum,
        builder::{PossibleValuesParser, TypedValueParser},
    };
    const ENDPOINT_TEMPS: &str = "endpoint-temps";
    let scratch = crate::storage::ScratchGroup::value_variants()
        .iter()
        .filter_map(ValueEnum::to_possible_value);
    PossibleValuesParser::new(scratch.chain([ENDPOINT_TEMPS.into()])).map(|name| {
        if name == ENDPOINT_TEMPS {
            StorageClearTarget::EndpointTemps
        } else {
            StorageClearTarget::Scratch(
                crate::storage::ScratchGroup::from_str(&name, false)
                    .expect("parser admits only known targets"),
            )
        }
    })
}

#[derive(Debug, Clone, Args)]
pub struct ListOptions {
    /// Count matching direct children without listing rows.
    #[arg(long, requires = "parent", conflicts_with_all = ["order", "limit", "cursor", "query", "awaiting", "tags", "cwd"])]
    pub count_only: bool,
    /// Only direct children of this Thread.
    #[arg(long, value_name = "THREAD_ID")]
    pub parent: Option<String>,
    /// Only top-level Threads of the --archived selection: no parent, or a parent that is deleted or outside the selection. Each child is listed by its parent's --parent read with the same selection.
    #[arg(long, conflicts_with_all = ["parent", "count_only"])]
    pub roots: bool,
    /// Sort by created (default, newest first) or updated; --awaiting always uses created order.
    /// Created pages are live: refresh page 1 for Threads above the cursor. A new Thread below the cursor, for example after a clock rollback, can appear once on a later page.
    #[arg(long, value_parser = thread_list_order_parser())]
    pub order: Option<wire::ThreadListOrder>,
    #[arg(long)]
    pub limit: Option<u32>,
    #[arg(long)]
    pub cursor: Option<String>,
    /// Only Threads where TEXT is one unbroken piece of the ID, title and working directory joined by spaces, ignoring case and the amount of white space. TEXT is not split into search terms.
    #[arg(long, value_name = "TEXT")]
    pub query: Option<String>,
    /// Only Threads with an unanswered question for this recipient name; combines with --query, --tag, and --cwd, but not --state.
    #[arg(long)]
    pub awaiting: Option<String>,
    /// Only Threads whose current list state matches; cannot be combined with --awaiting.
    #[arg(long, value_parser = thread_list_state_parser())]
    pub state: Option<wire::ThreadListState>,
    /// Archived Threads: exclude (default, hidden), include, or only.
    #[arg(long, value_parser = archived_filter_parser(), default_value = "exclude")]
    pub archived: wire::ArchivedFilter,
    /// Only Threads carrying this tag; repeat for AND (at most 64). Follow the cursor even if a filtered page is empty.
    #[arg(long = "tag")]
    pub tags: Vec<String>,
    /// Only Threads whose saved working directory is this path, compared after lexical cleanup (`.`, `..`, trailing `/`); a parent directory does not match. Relative paths resolve against the current directory.
    #[arg(long)]
    pub cwd: Option<PathBuf>,
}
#[derive(Debug, Clone, Args)]
pub struct ThreadTagOptions {
    /// Thread to change; repeat for up to 200. Omitted means the calling Thread.
    #[arg(long = "thread")]
    pub thread_ids: Vec<String>,
    /// Tag to add; repeat for up to 64.
    #[arg(long = "add")]
    pub add: Vec<String>,
    /// Tag to remove; repeat for up to 64.
    #[arg(long = "remove")]
    pub remove: Vec<String>,
}
#[derive(Debug, Clone, Args)]
pub struct ThreadTagsOptions {
    #[arg(long,default_value_t=wire::DEFAULT_LIST_LIMIT)]
    pub limit: u32,
    #[arg(long)]
    pub cursor: Option<String>,
}
#[derive(Debug, Clone, Args)]
pub struct ThreadArchiveOptions {
    /// Thread to archive; repeat for up to 200. Omitted means the calling Thread.
    #[arg(long = "thread")]
    pub thread_ids: Vec<String>,
    /// Also select the Thread's descendants (at most 256 Threads in all; larger selections are refused).
    #[arg(long)]
    pub descendants: bool,
}
#[derive(Debug, Clone, Args)]
#[command(
    after_help = "Examples:\n  shellboy status\n  shellboy status --memory\n  shellboy operation get --operation OPERATION_ID\n  shellboy status --thread THREAD\n  shellboy status --run RUN --all\n  shellboy status --state failed --since 2026-10-25T00:00:00Z\n\nActivity mode reads saved database facts only. --memory observes current owner cache accounting and native process memory. Neither mode starts model or RAG work.\nUse operation get --operation ID to inspect an operation receipt.\nGuide: shellboy docs get --id shellboy/agent-guide"
)]
pub struct StatusOptions {
    /// Query the running owner's cache accounting and native process memory.
    #[arg(long, conflicts_with_all = ["thread_id", "run_id", "since", "state", "all", "limit", "cursor"])]
    pub memory: bool,
    /// Exact Thread; model callers default to their own Thread.
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
    /// Filter work to this exact Run.
    #[arg(long = "run")]
    pub run_id: Option<String>,
    /// Recorded activity at or after RFC3339 time; not all state transitions are timestamped.
    #[arg(long)]
    pub since: Option<String>,
    /// Exact native state, repeatable; includes matching terminal states.
    #[arg(long = "state")]
    pub state: Vec<String>,
    /// Include terminal work as well as pending work.
    #[arg(long)]
    pub all: bool,
    #[arg(long, default_value_t = wire::DEFAULT_LIST_LIMIT)]
    pub limit: u32,
    #[arg(long)]
    pub cursor: Option<String>,
}
#[derive(Debug, Clone, Subcommand)]
pub enum CompactCommand {
    List(CompactListOptions),
}
#[derive(Debug, Clone, Args)]
pub struct CompactListOptions {
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
    #[arg(long)]
    pub since: Option<String>,
    #[arg(long)]
    pub until: Option<String>,
    #[arg(long, default_value_t = wire::DEFAULT_LIST_LIMIT)]
    pub limit: u32,
}
#[derive(Debug, Clone, Args)]
pub struct ShellListOptions {
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
    #[arg(long)]
    pub since: Option<String>,
    #[arg(long)]
    pub until: Option<String>,
    #[arg(long)]
    pub command_contains: Option<String>,
    #[arg(long)]
    pub state: Option<String>,
    #[arg(long, allow_negative_numbers = true)]
    pub exit_code: Option<i32>,
    #[arg(long, default_value_t = wire::DEFAULT_LIST_LIMIT)]
    pub limit: u32,
    #[arg(long)]
    pub cursor: Option<String>,
}
#[derive(Debug, Clone, Args)]
pub struct ThreadOptions {
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
}
#[derive(Debug, Clone, Args)]
pub struct ThreadSizeOptions {
    #[arg(long = "thread")]
    pub thread_id: String,
}
#[derive(Debug, Clone, Args)]
pub struct AttachmentReloadOptions {
    #[arg(long = "thread")]
    pub thread_id: String,
}
#[derive(Debug, Clone, Args)]
pub struct AttachmentListOptions {
    /// Read exact selections in the specified Thread; repeat for multiple IDs.
    #[arg(long = "attachment", requires = "thread_id", conflicts_with = "cursor")]
    pub attachment_ids: Vec<String>,
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
    #[arg(long, default_value_t = wire::DEFAULT_LIST_LIMIT)]
    pub limit: u32,
    #[arg(long)]
    pub cursor: Option<String>,
}
#[derive(Debug, Clone, Args)]
#[command(group(clap::ArgGroup::new("edit_action").args(["spill", "summary", "trim", "omit", "restore", "maximal"]).multiple(false)))]
pub struct CompactOptions {
    /// Forecast selection, replay characters and failures without changing saved work or calling a model.
    #[arg(long, conflicts_with = "restore")]
    pub dry_run: bool,
    #[command(subcommand)]
    pub command: Option<CompactCommand>,
    /// Override the requested summary output character limit.
    #[arg(long, requires = "summary")]
    pub max_chars: Option<u64>,
    /// Maximum API-free reduction outside protected work; no node IDs.
    #[arg(long)]
    pub maximal: bool,
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
    /// Spill completed tool groups in the exact inclusive node range; no model request.
    #[arg(long)]
    pub spill: bool,
    /// Summarize the exact inclusive node range using the configured model.
    #[arg(long)]
    pub summary: bool,
    /// Remove the selected prefix through --to, retaining provenance.
    #[arg(long)]
    pub trim: bool,
    /// Omit the exact inclusive node range, keeping the earlier and later path.
    #[arg(long)]
    pub omit: bool,
    /// Restore a trim marker (latest by default); retain all later nodes.
    #[arg(long)]
    pub restore: bool,
    /// Inclusive first source node; --restore also accepts a selected marker or its first omitted source.
    #[arg(long = "from", requires = "edit_action")]
    pub from_node_id: Option<String>,
    /// Inclusive last source node, or removed prefix end with --trim.
    #[arg(long = "to", requires = "edit_action")]
    pub to_node_id: Option<String>,
}
#[derive(Debug, Clone, Args)]
pub struct ThreadCreateOptions {
    /// Instruction file; relative to the target effective cwd.
    #[arg(long)]
    pub agents: Option<PathBuf>,
    #[arg(long)]
    pub cwd: Option<PathBuf>,
    #[arg(long)]
    pub connection: Option<String>,
    #[arg(long)]
    pub model: Option<String>,
    /// Empty string explicitly clears effort; omission inherits the default.
    #[arg(long)]
    pub effort: Option<String>,
    #[arg(long = "parent-thread")]
    pub parent_thread_id: Option<String>,
}
#[derive(Debug, Clone, Args)]
pub struct ThreadForkOptions {
    /// Instruction file; relative to the target effective cwd.
    #[arg(long)]
    pub agents: Option<PathBuf>,
    #[arg(long = "thread")]
    pub thread_id: String,
    #[arg(long = "node")]
    pub node_id: String,
    #[arg(long)]
    pub cwd: Option<PathBuf>,
}
#[derive(Debug, Clone, Args)]
pub struct ThreadDeleteOptions {
    #[arg(long = "thread")]
    pub thread_id: String,
    #[arg(long)]
    pub descendants: bool,
}
#[derive(Debug, Clone, Args)]
#[command(group(clap::ArgGroup::new("delete_set_action").required(true).args(["preview", "confirm"])))]
pub struct ThreadDeleteSetOptions {
    /// Show which Threads would be deleted without changing anything.
    #[arg(long)]
    pub preview: bool,
    /// Confirm with the exact preview_marker JSON object returned by --preview.
    #[arg(long, value_name = "PREVIEW_MARKER_JSON")]
    pub confirm: Option<String>,
    /// Exact Thread IDs; descendants are not added.
    #[arg(required = true, value_name = "THREAD_ID")]
    pub thread_ids: Vec<String>,
}
#[derive(Debug, Clone, Args)]
pub struct ThreadPruneOptions {
    /// Explicit target Thread.
    #[arg(long = "thread", required = true)]
    pub thread_id: Option<String>,
    /// Exclusive boundary on the selected path; omit to preview all eligible replacements.
    #[arg(long = "before")]
    pub before_node_id: Option<String>,
    /// Report exactly what can be released, without changing anything.
    #[arg(long, conflicts_with = "confirm", required_unless_present = "confirm")]
    pub dry_run: bool,
    /// Confirm the exact preview using its marker.
    #[arg(long)]
    pub confirm: Option<String>,
}
#[derive(Debug, Clone, Args)]
pub struct ThreadBranchesOptions {
    /// Target Thread; omitted means the calling Thread.
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
    #[arg(long, default_value_t = wire::DEFAULT_LIST_LIMIT)]
    pub limit: u32,
    #[arg(long)]
    pub cursor: Option<String>,
    /// History window revision (required with --range).
    #[arg(long, requires = "range", conflicts_with = "cursor")]
    pub revision: Option<u64>,
    /// Inclusive History ordinal range FIRST:LAST for the viewport.
    #[arg(long, requires = "revision", value_parser = parse_branch_range)]
    pub range: Option<wire::BranchMarkRange>,
}
fn parse_branch_range(value: &str) -> Result<wire::BranchMarkRange, String> {
    let invalid = || "expected an inclusive ordinal range FIRST:LAST".to_owned();
    let (first, last) = value.split_once(':').ok_or_else(invalid)?;
    Ok(wire::BranchMarkRange {
        first_ordinal: first.parse().map_err(|_| invalid())?,
        last_ordinal: last.parse().map_err(|_| invalid())?,
    })
}

#[derive(Debug, Clone, Args)]
pub struct ThreadRewindOptions {
    /// Target Thread; omitted means the calling Thread (refused while it is running).
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
    /// The node that becomes the end of the selected path.
    #[arg(long = "node")]
    pub node_id: String,
    /// Do not keep NODE: the node just before it becomes the end (rewind to before a request).
    #[arg(long)]
    pub exclude_node: bool,
    /// Report what the rewind would remove and not undo, without changing anything.
    #[arg(long)]
    pub dry_run: bool,
    /// Atomically stop this exact recovery_wait Run and rewind its Thread.
    #[arg(long = "run")]
    pub run_id: Option<String>,
}
#[derive(Debug, Clone, Args)]
pub struct ThreadSetOptions {
    /// Discard the saved agent session reference without deleting Thread History.
    #[arg(long)]
    pub agent_session_reset: bool,
    /// Instruction file; relative to the target effective cwd.
    #[arg(long)]
    pub agents: Option<PathBuf>,
    /// Display title; an empty string restores the automatic title.
    #[arg(long)]
    pub title: Option<String>,
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
    #[arg(long)]
    pub cwd: Option<PathBuf>,
    #[arg(long)]
    pub connection: Option<String>,
    #[arg(long)]
    pub model: Option<String>,
    /// Empty string explicitly clears effort.
    #[arg(long)]
    pub effort: Option<String>,
    /// Proactive compaction threshold in tokens for this Thread; 0 disables it, an empty string restores the connection value.
    #[arg(long, allow_hyphen_values = true)]
    pub auto_compact_at: Option<String>,
    /// Target percentage (1-100) of the proactive threshold that decides whether the previous compaction was deep enough; an empty string restores the connection or default value.
    #[arg(long, allow_hyphen_values = true)]
    pub auto_compact_target_percent: Option<String>,
    /// Maximum characters requested for one summary (positive integer); an empty string restores the connection or configured value.
    #[arg(long, allow_hyphen_values = true)]
    pub summary_max_chars: Option<String>,
    /// Model output limit (tokens, positive integer) for this Thread's requests, replacing the connection max_tokens; an empty string restores the connection or default value.
    #[arg(long, allow_hyphen_values = true)]
    pub max_tokens: Option<String>,
    /// Automatic spill policy for this Thread; on/off, with an empty string to inherit.
    #[arg(long)]
    pub spill: Option<String>,
    /// Move this Thread under another live Thread; an empty string detaches it (no parent). Live Runs keep their owner.
    #[arg(long = "parent-thread")]
    pub parent_thread_id: Option<String>,
}
#[derive(Debug, Clone, Default, Args)]
#[group(required = true, multiple = false)]
pub struct TextOptions {
    #[arg(long, conflicts_with = "text_stdin")]
    pub text: Option<String>,
    /// Read UTF-8 text from stdin, with a hard byte bound and no truncation.
    #[arg(long, conflicts_with = "text")]
    pub text_stdin: bool,
}
#[derive(Debug, Clone, Args)]
pub struct MessageSendOptions {
    /// Maximum model requests for a new Run; refuse if the Thread already has an active Run.
    #[arg(long)]
    pub max_model_requests: Option<std::num::NonZeroU32>,
    /// Explicitly resume recovery; acceptance is not execution success. Track the returned Turn with wait/turn get.
    #[arg(long)]
    pub resume_recovery: bool,
    /// Self-asserted name (at most 64 Unicode characters); grants no authority.
    #[arg(long)]
    pub sender_label: Option<String>,
    /// Recipient Thread; omit to send to your current Thread. This does not ask a person or require a reply.
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
    /// Omitted: the next safe boundary. complete: when the Thread's live Run
    /// would complete, or immediately if none is live.
    #[arg(long, value_parser = deliver_parser())]
    pub deliver: Option<wire::Deliver>,
    /// Transfer a local regular file with this message (repeatable; external CLI only).
    #[arg(long, requires = "thread_id", conflicts_with = "stdin_json")]
    pub attach_file: Vec<std::path::PathBuf>,
    /// Read a bounded JSON object with text and optional base64 attachments from stdin.
    #[arg(
        long,
        requires = "thread_id",
        group = "TextOptions",
        conflicts_with = "attach_file"
    )]
    pub stdin_json: bool,
    #[command(flatten)]
    pub text: TextOptions,
}
#[derive(Debug, Clone, Args)]
pub struct MessageListOptions {
    /// List pending reply duties.
    #[arg(
        long,
        required_unless_present = "reply_state",
        conflicts_with = "reply_state"
    )]
    pub awaiting: bool,
    /// Select asks by reply state. Terminal states require --owed-by-thread or --to.
    #[arg(long, value_parser = message_reply_state_parser())]
    pub reply_state: Option<wire::MessageListReplyState>,
    /// Requests received by this Thread (excludes named questions).
    #[arg(long = "owed-by-thread", conflicts_with = "to")]
    pub owed_by_thread_id: Option<String>,
    /// Requests this model Thread sent; combine with --to human for its human questions.
    #[arg(long = "asked-by-thread")]
    pub asked_by_thread_id: Option<String>,
    /// Questions addressed to this named recipient.
    #[arg(long)]
    pub to: Option<String>,
    #[arg(long, default_value_t = wire::DEFAULT_LIST_LIMIT)]
    pub limit: u32,
    #[arg(long)]
    pub cursor: Option<String>,
}
#[derive(Debug, Clone, Args)]
pub struct MessageAskOptions {
    /// Self-asserted name (at most 64 Unicode characters); grants no authority.
    #[arg(long)]
    pub sender_label: Option<String>,
    /// Named recipient; defaults to human when no Thread is given.
    #[arg(long, conflicts_with = "thread_id")]
    pub to: Option<String>,
    /// Thread whose reply you want (not your own). Omit to ask a person (--to human is the default).
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
    #[arg(long, value_parser = deliver_parser(), requires = "thread_id")]
    pub deliver: Option<wire::Deliver>,
    /// Read a typed answer schema from FILE, or from stdin with `-`.
    #[arg(long, value_name = "FILE|-")]
    pub schema: Option<PathBuf>,
    #[command(flatten)]
    pub text: TextOptions,
}
impl MessageAskOptions {
    fn into_command(
        self,
        text: String,
        answer_schema: Option<serde_json::Map<String, serde_json::Value>>,
    ) -> wire::Command {
        wire::Command::MessageAsk(wire::MessageAskArgs {
            answer_schema,
            human: false,
            sender_label: self.sender_label,
            thread_id: self.thread_id,
            to: self.to,
            deliver: self.deliver.unwrap_or_default(),
            text,
        })
    }
}

#[derive(Debug, Parser)]
#[command(name = "/ask")]
struct AskSlash {
    #[command(flatten)]
    options: MessageAskOptions,
}

pub(crate) fn ask_slash(text: &str) -> Result<wire::Command, String> {
    let words = shlex::split(text).ok_or_else(|| "Unclosed quote or escape".to_owned())?;
    let AskSlash { mut options } =
        AskSlash::try_parse_from(std::iter::once("/ask").chain(words.iter().map(String::as_str)))
            .map_err(|error| error.to_string())?;
    if options.schema.is_some() {
        return Err("Use shellboy message ask --schema for typed Asks.".into());
    }
    let text = options
        .text
        .text
        .take()
        .ok_or("Use shellboy message ask --text-stdin for piped text.")?;
    let command = options.into_command(inline_text(text).map_err(|error| error.message)?, None);
    command.validate().map_err(|error| error.message)?;
    Ok(command)
}

#[derive(Debug, Clone, Args)]
pub struct MessageReplyOptions {
    /// ID from a received message's `Reply expected` preamble. Withdraw your own requests with message cancel.
    #[arg(long = "message")]
    pub message_id: String,
    #[arg(long, hide = true)]
    pub sender_label: Option<String>,
    #[command(flatten)]
    pub reply: ReplyOptions,
}
#[derive(Debug, Clone, Args)]
#[group(required = true, multiple = false)]
pub struct ReplyOptions {
    #[arg(long)]
    pub text: Option<String>,
    /// Read a free-text answer from stdin.
    #[arg(long)]
    pub text_stdin: bool,
    /// Accept a typed Ask with one JSON object.
    #[arg(long, value_name = "OBJECT")]
    pub json: Option<String>,
    /// Accept a typed Ask with one JSON object read from stdin.
    #[arg(long)]
    pub json_stdin: bool,
    /// Decline a typed Ask without an answer.
    #[arg(long)]
    pub decline: bool,
}
#[derive(Debug, Clone, Args)]
pub struct MessageCancelOptions {
    #[arg(long = "message", required = true, num_args = 1, action = clap::ArgAction::Append)]
    pub message_ids: Vec<String>,
}
#[derive(Debug, Clone, Args)]
pub struct MessageOptions {
    #[arg(long = "message")]
    pub message_id: String,
}
#[derive(Debug, Clone, Args)]
pub struct OperationOptions {
    // A global argument with the same clap ID would propagate this lookup target
    // into Cli.operation_id and conflict with the operation being inspected.
    #[arg(long = "operation", id = "lookup_operation_id")]
    pub operation_id: String,
}
#[derive(Debug, Clone, Args)]
pub struct RunOptions {
    #[arg(long = "run")]
    pub run_id: String,
}
#[derive(Debug, Clone, Args)]
pub struct RunListOptions {
    #[arg(long = "run", required = true, num_args = 1)]
    pub run_ids: Vec<String>,
}
#[derive(Debug, Clone, Args)]
pub struct RunStopOptions {
    /// Stop the exact Run.
    #[arg(
        long = "run",
        required_unless_present = "thread_id",
        conflicts_with = "thread_id"
    )]
    pub run_id: Option<String>,
    /// Atomically stop the selected Thread's current live or stopping Run.
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
}
#[derive(Debug, Clone, Args)]
pub struct TurnOptions {
    #[arg(long = "turn")]
    pub turn_id: String,
}
#[derive(Debug, Clone, Args)]
pub struct TurnListOptions {
    #[arg(long = "turn", required = true, num_args = 1)]
    pub turn_ids: Vec<String>,
}
#[derive(Debug, Clone, Args)]
pub struct ExecutionOptions {
    /// ID returned by the shell tool that started the target command.
    #[arg(long = "execution")]
    pub execution_id: String,
}
#[derive(Debug, Clone, Args)]
#[command(
    after_help = "Wait once for a saved target. Choose a timeout that fits the work; a match returns early. The shell example allows 20 minutes for a build or test:\n  shellboy wait --conditions-json '[{\"type\":\"shell_ended\",\"execution_id\":\"WORK_EXECUTION_ID\"}]' --timeout-ms 1200000\n  shellboy wait --conditions-json '[{\"type\":\"turn_completed\",\"turn_id\":\"CHILD_TURN_ID\"}]' --timeout-ms 1200000\n  shellboy wait --conditions-json '[{\"type\":\"reply_received\",\"message_id\":\"MESSAGE_ID\"}]' --timeout-ms 1200000\n\nThread conditions: {\"type\":\"thread_settled\",\"thread_ids\":[\"A\",\"B\"],\"states\":[\"completed\",\"recovery_wait\",\"failed\",\"stopped\"]}. Reply condition: {\"type\":\"reply_received\",\"message_id\":\"MESSAGE_ID\"}. Use result.settlement_cursor with --settlement-cursor and unchanged conditions only for thread_settled. For shell_output, after satisfaction run shell read --execution ID --cursor CURSOR, then use the new read cursor inside the next shell_output condition (not --settlement-cursor).\n\nConditions use any semantics. timeout leaves the target running; satisfied means inspect target state, not guaranteed success. recovery_wait means inspect Run/Turn and choose recovery explicitly. Guide: shellboy docs get --id shellboy/delegation"
)]
pub struct WaitOptions {
    /// JSON array of typed wait conditions.
    #[arg(long)]
    pub conditions_json: Option<String>,
    /// Read the JSON condition array to EOF from stdin (at most 4,096 conditions and 1 MiB).
    #[arg(
        long,
        required_unless_present = "conditions_json",
        conflicts_with = "conditions_json"
    )]
    pub conditions_stdin: bool,
    /// Continue saved Thread transitions from a previous wait cursor.
    #[arg(long)]
    pub settlement_cursor: Option<String>,
    #[arg(long, default_value_t = wire::DEFAULT_WAIT_TIMEOUT_MS)]
    pub timeout_ms: u64,
}
#[derive(Debug, Clone, Args)]
pub struct HistoryListOptions {
    /// Maximum Unicode scalar characters in each excerpt; zero omits its content.
    #[arg(long, default_value_t=wire::DEFAULT_HISTORY_EXCERPT_CHARS, value_parser=clap::value_parser!(u32).range(0..=wire::MAX_HISTORY_EXCERPT_CHARS as i64))]
    pub excerpt_chars: u32,
    #[arg(long = "thread")]
    pub thread_id: String,
    #[arg(long,default_value_t=wire::DEFAULT_LIST_LIMIT)]
    pub limit: u32,
    #[arg(long)]
    pub cursor: Option<String>,
    /// Originating Run ID, including shared nodes selected by a fork.
    #[arg(long = "run")]
    pub run_id: Option<String>,
    /// Inclusive node creation time, RFC3339 with timezone.
    #[arg(long)]
    pub since: Option<String>,
    /// Related shell's saved native state (starting/running/stopping/exited/failed/stopped).
    #[arg(long = "shell-state")]
    pub shell_state: Option<String>,
}
#[derive(Debug, Clone, Args)]
pub struct HistoryWindowOptions {
    #[arg(long = "thread")]
    pub thread_id: String,
    /// Position on the selected path (0 is the first node); default is the end.
    #[arg(long, conflicts_with = "node_id")]
    pub ordinal: Option<u64>,
    /// Anchor at this node on the selected path.
    #[arg(long = "node")]
    pub node_id: Option<String>,
    /// With --ordinal: fail with cursor_expired unless this node still sits there.
    #[arg(long = "expect-node", requires = "ordinal")]
    pub expect_node_id: Option<String>,
    /// Items before the anchor; before + after + 1 is at most 200.
    #[arg(long, default_value_t = 20)]
    pub before: u32,
    /// Items after the anchor.
    #[arg(long, default_value_t = 20)]
    pub after: u32,
    /// Maximum Unicode scalar characters in each excerpt; zero omits its content.
    #[arg(long, default_value_t=wire::DEFAULT_HISTORY_EXCERPT_CHARS, value_parser=clap::value_parser!(u32).range(0..=wire::MAX_HISTORY_EXCERPT_CHARS as i64))]
    pub excerpt_chars: u32,
}
#[derive(Debug, Clone, Args)]
pub struct HistoryReadOptions {
    /// Read only the saved end message (final assistant message); exclude reasoning and commentary.
    #[arg(long)]
    pub end_message_only: bool,
    /// For a summary node: list its saved summary parts (map then reduce) with per-part range, stage, usage and paged bodies.
    #[arg(long, conflicts_with = "end_message_only")]
    pub parts: bool,
    /// Read the bounded display-source tail, rather than original text. The first display page includes a typed outline: block spans and roles, saved tool and event facts, spill/trim/summary facts, safe fields and links.
    #[arg(long, conflicts_with_all = ["offset", "from_end", "parts", "end_message_only"])]
    pub display: bool,
    /// Read the display source around this absolute character offset.
    #[arg(long, conflicts_with_all = ["from_end", "parts", "end_message_only"])]
    pub offset: Option<u64>,
    /// Read the display source around this character offset from its end.
    #[arg(long, conflicts_with_all = ["parts", "end_message_only"])]
    pub from_end: Option<u64>,
    /// Exact node ID. Repeat for a batch; body options require one node.
    #[arg(long = "node", required = true)]
    pub node_ids: Vec<String>,
    /// Read an original-body page with this byte limit.
    #[arg(long)]
    pub limit_bytes: Option<u32>,
    #[arg(long)]
    pub cursor: Option<String>,
    #[arg(long)]
    pub encoding: Option<String>,
}
fn wire_values<T: Copy + Send + Sync + 'static>(
    values: &'static [T],
    name: fn(T) -> &'static str,
) -> impl clap::builder::TypedValueParser<Value = T> {
    use clap::builder::{PossibleValuesParser, TypedValueParser};
    PossibleValuesParser::new(values.iter().copied().map(name)).map(move |value| {
        values
            .iter()
            .copied()
            .find(|&candidate| name(candidate) == value)
            .expect("possible values parser admits only mapped values")
    })
}
fn message_reply_state_parser()
-> impl clap::builder::TypedValueParser<Value = wire::MessageListReplyState> {
    use wire::MessageListReplyState as T;
    wire_values(T::VALUES, T::as_str)
}
fn thread_list_order_parser() -> impl clap::builder::TypedValueParser<Value = wire::ThreadListOrder>
{
    use wire::ThreadListOrder as T;
    wire_values(&[T::Updated, T::Created], thread_list_order_name)
}
pub(crate) fn thread_list_order_name(value: wire::ThreadListOrder) -> &'static str {
    match value {
        wire::ThreadListOrder::Updated => "updated",
        wire::ThreadListOrder::Created => "created",
    }
}
fn thread_list_state_parser() -> impl clap::builder::TypedValueParser<Value = wire::ThreadListState>
{
    wire_values(wire::THREAD_LIST_STATES, wire::thread_list_state_name)
}
fn archived_filter_parser() -> impl clap::builder::TypedValueParser<Value = wire::ArchivedFilter> {
    use wire::ArchivedFilter as T;
    wire_values(&[T::Exclude, T::Include, T::Only], T::as_str)
}
fn deliver_parser() -> impl clap::builder::TypedValueParser<Value = wire::Deliver> {
    use wire::Deliver as T;
    wire_values(&[T::Complete], T::as_str)
}
fn schedule_notify_parser() -> impl clap::builder::TypedValueParser<Value = wire::ScheduleNotify> {
    use wire::ScheduleNotify as T;
    wire_values(T::VALUES, T::as_str)
}
fn history_relation_parser() -> impl clap::builder::TypedValueParser<Value = wire::HistoryRelation>
{
    use wire::HistoryRelation as T;
    wire_values(T::VALUES, T::as_str)
}
#[derive(Debug, Clone, Args)]
pub struct HistoryRelationsOptions {
    #[arg(long = "node")]
    pub node_id: String,
    #[arg(long, value_parser = history_relation_parser())]
    pub relation: wire::HistoryRelation,
    #[arg(long, default_value_t = wire::DEFAULT_LIST_LIMIT)]
    pub limit: u32,
    #[arg(long)]
    pub cursor: Option<String>,
}
#[derive(Debug, Clone, Args)]
pub struct SearchOptions {
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
    #[arg(long = "kind")]
    pub kinds: Vec<String>,
    #[arg(long = "exclude-kind")]
    pub exclude_kinds: Vec<String>,
    #[arg(long)]
    pub from: Option<String>,
    #[arg(long)]
    pub to: Option<String>,
    #[arg(long)]
    pub query: String,
    #[arg(long, default_value_t = wire::DEFAULT_SEARCH_LIMIT)]
    pub limit: u32,
}
#[derive(Debug, Clone, Args)]
pub struct ShellReadOptions {
    /// Start at the latest bounded output instead of the retained beginning.
    #[arg(long, conflicts_with = "cursor")]
    pub tail: bool,
    /// Target work ID from shell start, separate from this observation shell ID.
    #[arg(long = "execution")]
    pub execution_id: String,
    /// result.cursor from the previous read of the same execution and encoding.
    #[arg(long)]
    pub cursor: Option<String>,
    #[arg(long)]
    pub encoding: Option<String>,
    /// Include stdout/stderr ranges in the returned text.
    #[arg(long)]
    pub segments: bool,
    #[arg(long,default_value_t=wire::MAX_BODY_BYTES)]
    pub limit_bytes: u32,
}
#[derive(Debug, Clone, Args)]
pub struct ShellWriteOptions {
    #[arg(long = "execution")]
    pub execution_id: String,
    #[command(flatten)]
    pub text: TextOptions,
    #[arg(long, default_value = wire::DEFAULT_ENCODING)]
    pub encoding: String,
}
// CLI spelling belongs here; protocol owns the vocabulary and wire names.
pub type AttachmentType = wire::AttachmentKind;
fn attachment_kind_parser() -> impl clap::builder::TypedValueParser<Value = wire::AttachmentKind> {
    use wire::AttachmentKind as T;
    wire_values(T::VALUES, T::as_str)
}
#[derive(Debug, Clone, Args)]
pub struct AttachmentAddOptions {
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
    /// Paths to register together; repeat --path for each file.
    #[arg(long = "path", required = true)]
    pub paths: Vec<PathBuf>,
    #[arg(long, value_parser = attachment_kind_parser())]
    pub kind: AttachmentType,
}
#[derive(Debug, Clone, Args)]
pub struct AttachOptions {
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
    pub path: PathBuf,
    #[arg(long, value_parser = attachment_kind_parser())]
    pub kind: AttachmentType,
}
#[derive(Debug, Clone, Args)]
pub struct AttachmentRemoveOptions {
    #[arg(long = "thread")]
    pub thread_id: Option<String>,
    #[arg(long = "attachment")]
    pub attachment_id: String,
}
// CLI spelling belongs here; protocol owns the vocabulary and wire names.
pub type Scope = wire::IndexScope;
fn index_scope_parser() -> impl clap::builder::TypedValueParser<Value = wire::IndexScope> {
    use wire::IndexScope as T;
    wire_values(T::VALUES, T::as_str)
}
#[derive(Debug, Clone, Args)]
pub struct IndexOptions {
    #[arg(long, value_parser = index_scope_parser())]
    pub scope: Option<Scope>,
    #[arg(long = "space")]
    pub space_id: Option<String>,
    /// Repeat to explicitly select historical conversations for indexing.
    #[arg(long = "thread")]
    pub thread_ids: Vec<String>,
    #[arg(long = "source")]
    pub source_ids: Vec<String>,
    /// Also take in these kinds from the selected Threads or all history
    /// (user, summary, assistant_response, tool_result, spill, event, or all).
    /// Repeat to add several; they add to `indexing.auto_kinds` for this command.
    #[arg(long = "kind")]
    pub kinds: Vec<String>,
}
#[derive(Debug, Clone, Args)]
pub struct IndexTargetOptions {
    #[arg(long, value_parser = index_scope_parser())]
    pub scope: Option<Scope>,
    #[arg(long = "space")]
    pub space_id: Option<String>,
    #[arg(long = "thread")]
    pub thread_ids: Vec<String>,
    #[arg(long = "source")]
    pub source_ids: Vec<String>,
}
#[derive(Debug, Clone, Args)]
pub struct IndexStatusOptions {
    #[command(flatten)]
    pub target: IndexTargetOptions,
    /// Also report the current coverage of one bounded window of the selection.
    #[arg(long)]
    pub coverage: bool,
    /// Continue coverage from the previous window's `next_cursor`.
    #[arg(long, requires = "coverage")]
    pub coverage_cursor: Option<String>,
}
impl From<IndexStatusOptions> for wire::IndexStatusArgs {
    fn from(value: IndexStatusOptions) -> Self {
        Self {
            scope: value.target.scope,
            space_id: value.target.space_id,
            thread_ids: value.target.thread_ids,
            source_ids: value.target.source_ids,
            coverage: value.coverage,
            coverage_cursor: value.coverage_cursor,
            inventory: true,
        }
    }
}
impl From<IndexTargetOptions> for wire::IndexArgs {
    fn from(value: IndexTargetOptions) -> Self {
        Self {
            dimensions: None,
            scope: value.scope,
            space_id: value.space_id,
            thread_ids: value.thread_ids,
            source_ids: value.source_ids,
            kinds: Vec::new(),
        }
    }
}
#[derive(Debug, Clone, Args)]
pub struct IndexRebuildOptions {
    #[command(flatten)]
    pub selection: IndexOptions,
    #[arg(long)]
    pub dimensions: Option<usize>,
}
fn index_requeue_parser() -> impl clap::builder::TypedValueParser<Value = wire::IndexRequeue> {
    use wire::IndexRequeue as T;
    wire_values(T::VALUES, T::as_str)
}
#[derive(Debug, Clone, Args)]
pub struct IndexShrinkOptions {
    /// Report the effect and sizes without changing anything.
    #[arg(long, conflicts_with = "cancel")]
    pub dry_run: bool,
    /// Stop a running conversion and discard its partial result.
    #[arg(long)]
    pub cancel: bool,
    /// Switch back to the retained float32 index this one was converted from.
    #[arg(long, conflicts_with = "cancel")]
    pub revert: bool,
    /// Start a revert with the requeue policy shown by --revert --dry-run.
    /// Only automatic agrees to potentially billable indexing of missing sources.
    #[arg(long, requires = "revert", conflicts_with_all = ["dry_run", "cancel"], value_parser = index_requeue_parser())]
    pub requeue: Option<wire::IndexRequeue>,
}
#[derive(Debug, Clone, Args)]
pub struct IndexRemoveOptions {
    /// The inactive index space to delete.
    #[arg(long = "space")]
    pub space_id: String,
    /// Report what would be deleted and the bytes freed without changing anything.
    #[arg(long)]
    pub dry_run: bool,
}
#[derive(Debug, Clone, Args)]
pub struct IndexProbeOptions {
    #[arg(long)]
    pub dimensions: Option<usize>,
}
impl From<IndexRebuildOptions> for wire::IndexArgs {
    fn from(value: IndexRebuildOptions) -> Self {
        Self {
            dimensions: value.dimensions,
            ..value.selection.into()
        }
    }
}
impl From<IndexOptions> for wire::IndexArgs {
    fn from(value: IndexOptions) -> Self {
        Self {
            dimensions: None,
            scope: value.scope,
            space_id: value.space_id,
            thread_ids: value.thread_ids,
            source_ids: value.source_ids,
            kinds: value.kinds,
        }
    }
}
// CLI spelling belongs here; protocol owns the vocabulary and wire names.
pub type Category = wire::StorageCategory;
fn storage_category_parser() -> impl clap::builder::TypedValueParser<Value = wire::StorageCategory>
{
    use wire::StorageCategory as T;
    wire_values(T::VALUES, |value| match value {
        T::ManagedImages => "managed-images",
        _ => value.as_str(),
    })
}
#[derive(Debug, Clone, Args)]
pub struct VacuumOptions {
    /// Report sizes and required space without changing anything.
    #[arg(long)]
    pub dry_run: bool,
}
#[derive(Debug, Clone, Args)]
pub struct StorageOptions {
    /// Category for collection; status always reports all categories.
    #[arg(long, value_parser = storage_category_parser())]
    pub category: Option<Category>,
}
impl From<StorageOptions> for wire::StorageArgs {
    fn from(value: StorageOptions) -> Self {
        Self {
            category: value.category,
        }
    }
}

#[derive(Clone)]
enum IdPathSegment {
    Key(String),
    Index(usize),
}
struct IdSlot {
    path: Vec<IdPathSegment>,
    kind: wire::IdKind,
    value: String,
}

fn id_kind_for_field(field: &str) -> Option<wire::IdKind> {
    match field {
        "thread_id" | "thread_ids" | "parent_thread_id" => Some(wire::IdKind::Thread),
        "message_id" | "message_ids" => Some(wire::IdKind::Message),
        "run_id" | "recovery_run_id" => Some(wire::IdKind::Run),
        "execution_id" => Some(wire::IdKind::ShellExecution),
        _ => None,
    }
}

fn collect_id_slots(
    value: &serde_json::Value,
    path: &mut Vec<IdPathSegment>,
    slots: &mut Vec<IdSlot>,
    opaque_arg: Option<&str>,
) {
    match value {
        serde_json::Value::Object(object) => {
            for (field, child) in object {
                if matches!(path.as_slice(), [IdPathSegment::Key(key)] if key == "args")
                    && opaque_arg == Some(field.as_str())
                {
                    continue;
                }
                if let Some(kind) = id_kind_for_field(field) {
                    // Empty values are command-level sentinels, not IDs.
                    match child {
                        serde_json::Value::String(id) => {
                            if id.is_empty() {
                                continue;
                            }
                            path.push(IdPathSegment::Key(field.clone()));
                            slots.push(IdSlot {
                                path: path.clone(),
                                kind,
                                value: id.clone(),
                            });
                            path.pop();
                        }
                        serde_json::Value::Array(ids) => {
                            for (index, id) in ids.iter().enumerate() {
                                if let serde_json::Value::String(id) = id {
                                    if id.is_empty() {
                                        continue;
                                    }
                                    path.push(IdPathSegment::Key(field.clone()));
                                    path.push(IdPathSegment::Index(index));
                                    slots.push(IdSlot {
                                        path: path.clone(),
                                        kind,
                                        value: id.clone(),
                                    });
                                    path.pop();
                                    path.pop();
                                }
                            }
                        }
                        _ => {}
                    }
                } else {
                    path.push(IdPathSegment::Key(field.clone()));
                    collect_id_slots(child, path, slots, opaque_arg);
                    path.pop();
                }
            }
        }
        serde_json::Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                path.push(IdPathSegment::Index(index));
                collect_id_slots(child, path, slots, opaque_arg);
                path.pop();
            }
        }
        _ => {}
    }
}

fn id_at_path_mut<'a>(
    value: &'a mut serde_json::Value,
    path: &[IdPathSegment],
) -> Option<&'a mut serde_json::Value> {
    let mut current = value;
    for segment in path {
        current = match segment {
            IdPathSegment::Key(key) => current.as_object_mut()?.get_mut(key)?,
            IdPathSegment::Index(index) => current.as_array_mut()?.get_mut(*index)?,
        };
    }
    Some(current)
}

/// Resolve a prefix using the same capability preflight for every online CLI client.
pub async fn resolve_owner_prefix(
    client: &crate::ipc::Client,
    origin: Option<&wire::Origin>,
    kind: wire::IdKind,
    prefix: String,
    include_pending_duties: bool,
) -> Result<String, ApiError> {
    let response = client
        .call_requiring_capability(
            wire::Command::IdResolve(wire::IdResolveArgs {
                kind,
                prefix,
                include_pending_duties,
            }),
            None,
            origin.cloned(),
            "id.resolve",
        )
        .await?;
    resolved_owner_id(response)
}

fn resolved_owner_id(response: wire::Response<serde_json::Value>) -> Result<String, ApiError> {
    if !response.ok {
        return Err(response.error.unwrap_or_else(|| {
            ApiError::new(
                ErrorCode::InvalidState,
                "Owner rejected ID resolution without an error",
            )
        }));
    }
    response
        .result
        .and_then(|result| result["id"].as_str().map(str::to_owned))
        .ok_or_else(|| ApiError::new(ErrorCode::InvalidState, "Owner returned no resolved ID"))
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ConversationIds {
    thread_id: Option<String>,
    parent_thread_id: Option<String>,
}

pub async fn resolve_conversation_ids(
    client: &crate::ipc::Client,
    origin: Option<&wire::Origin>,
    thread_id: &mut Option<String>,
    parent_thread_id: &mut Option<String>,
) -> Result<(), ApiError> {
    let resolved = resolve_id_arguments(
        ConversationIds {
            thread_id: thread_id.clone(),
            parent_thread_id: parent_thread_id.clone(),
        },
        |kind, prefix| resolve_owner_prefix(client, origin, kind, prefix, false),
    )
    .await?;
    *thread_id = resolved.thread_id;
    *parent_thread_id = resolved.parent_thread_id;
    Ok(())
}

/// Resolve target ID prefixes in typed CLI input except for exact-ID operations.
pub async fn resolve_id_arguments<T, F, Fut>(input: T, mut resolve_prefix: F) -> Result<T, ApiError>
where
    T: serde::Serialize + serde::de::DeserializeOwned,
    F: FnMut(wire::IdKind, String) -> Fut,
    Fut: Future<Output = Result<String, ApiError>>,
{
    let mut value = serde_json::to_value(&input)
        .map_err(|_| ApiError::new(ErrorCode::InvalidState, "Cannot inspect CLI target IDs"))?;
    let command = value.get("command").and_then(serde_json::Value::as_str);
    // The owner validates the literal IDs and binds the preview marker to that set.
    if matches!(
        command,
        Some("thread.delete_set" | "thread.delete_set_preview" | "thread.size")
    ) {
        return Ok(input);
    }
    let mut slots = Vec::new();
    // Typed application data is not a source of target IDs.
    let opaque_arg = crate::typed_ask::PAYLOADS
        .iter()
        .find(|payload| command == Some(payload.command))
        .map(|payload| payload.field);
    collect_id_slots(&value, &mut Vec::new(), &mut slots, opaque_arg);
    let mut prefixes = Vec::new();
    for slot in slots {
        match slot.value.chars().count() {
            36 => {}
            8..=35 => prefixes.push(slot),
            _ => {
                return Err(invalid("ID arguments must be a full UUID or an 8-character-or-longer prefix")
                    .hint("Pass the full ID or at least its first 8 characters")
                    .details(serde_json::json!({"reason":"id_prefix_too_short_or_long","minimum_prefix_chars":8,"full_id_chars":36})));
            }
        }
    }
    for slot in prefixes {
        let resolved = resolve_prefix(slot.kind, slot.value).await?;
        let Some(value) = id_at_path_mut(&mut value, &slot.path) else {
            return Err(ApiError::new(
                ErrorCode::InvalidState,
                "CLI ID argument path changed during resolution",
            ));
        };
        *value = serde_json::Value::String(resolved);
    }
    serde_json::from_value(value)
        .map_err(|_| ApiError::new(ErrorCode::InvalidState, "Resolved CLI command is invalid"))
}

impl Cli {
    pub async fn into_command(self, startup_cwd: &Path) -> Result<Option<wire::Command>, ApiError> {
        use std::io::IsTerminal;
        // A key typed at a terminal would be echoed; piping it is the only input path.
        if self.reads_key_from_stdin() && std::io::stdin().is_terminal() {
            return Err(invalid(
                "the key is read from standard input and is not accepted from a terminal, where it would be echoed; pipe it, e.g. printf %s \"$KEY\" | shellboy credentials set --connection NAME",
            ));
        }
        self.into_command_with_stdin(startup_cwd, &mut tokio::io::stdin())
            .await
    }
    fn reads_key_from_stdin(&self) -> bool {
        matches!(
            &self.command,
            Some(CliCommand::Credentials {
                command: CredentialsCommand::Set(_)
            }) | Some(CliCommand::Connection {
                command: ConnectionCommand::Test(ConnectionTestOptions {
                    api_key_stdin: true,
                    ..
                })
            })
        )
    }
    /// Injectable reader avoids process-global stdin manipulation in tests and
    /// permits callers to keep input handling outside the UI OS thread.
    pub async fn into_command_with_stdin<R: AsyncRead + Unpin>(
        self,
        startup_cwd: &Path,
        stdin: &mut R,
    ) -> Result<Option<wire::Command>, ApiError> {
        use wire::Command as C;
        let Some(command) = self.command else {
            return Ok(None);
        };
        let command = match command {
            CliCommand::Status(a) => C::Status(wire::StatusArgs {
                memory: a.memory,
                thread_id: a.thread_id,
                run_id: a.run_id,
                since: a.since,
                ended_after: None,
                state: a.state,
                all: a.all,
                limit: a.limit,
                cursor: a.cursor,
            }),
            CliCommand::Usage {
                command: UsageCommand::Get(a),
            } => C::UsageGet(wire::UsageGetArgs {
                attempt_id: a.attempt_id.map(String::into_boxed_str),
                group_by: a.group_by.map(String::into_boxed_str),
                timezone: a.timezone.map(String::into_boxed_str),
                limit: a.limit,
                cursor: a.cursor.map(String::into_boxed_str),
                since: a.since.map(String::into_boxed_str),
                since_node_id: a.since_node_id.map(String::into_boxed_str),
                until: a.until,
                thread_id: a.thread_id.map(String::into_boxed_str),
                run_id: a.run_id,
                turn_id: a.turn_id,
                include_children: a.include_children,
            }),
            CliCommand::Docs {
                command: crate::docs::DocsCommand::Source { command },
            } => {
                use crate::docs::SourceCommand;
                let path_arg = |path: PathBuf| {
                    startup_cwd
                        .join(path)
                        .into_os_string()
                        .into_string()
                        .map_err(|_| {
                            ApiError::new(
                                ErrorCode::InvalidArgument,
                                "Docs source path must be UTF-8",
                            )
                        })
                };
                match command {
                    SourceCommand::List => C::DocsSourceList(wire::DocsSourceListArgs {}),
                    SourceCommand::Get { name } => {
                        C::DocsSourceGet(wire::DocsSourceGetArgs { name })
                    }
                    SourceCommand::Add { name, path } => {
                        C::DocsSourceAdd(wire::DocsSourceAddArgs {
                            name,
                            path: path_arg(path)?,
                        })
                    }
                    SourceCommand::Update { name, path } => {
                        C::DocsSourceUpdate(wire::DocsSourceUpdateArgs {
                            name,
                            path: path_arg(path)?,
                        })
                    }
                    SourceCommand::Remove {
                        name,
                        expected_path,
                    } => C::DocsSourceRemove(wire::DocsSourceRemoveArgs {
                        name,
                        expected_path,
                    }),
                }
            }
            CliCommand::Serve(_)
            | CliCommand::Shutdown
            | CliCommand::Handler { .. }
            | CliCommand::Chat(_)
            | CliCommand::Exec(_)
            | CliCommand::Docs { .. }
            | CliCommand::Protocol { .. }
            | CliCommand::Startup(_)
            | CliCommand::Rag(_)
            | CliCommand::Config {
                command: ConfigCliCommand::Setup(_),
            } => {
                return Ok(None);
            }
            CliCommand::Credentials { .. } | CliCommand::Connection { .. }
                if self.config.is_some() =>
            {
                return Err(invalid(
                    "credentials and connection test act on the file the running owner loaded; --config cannot select another file. Choose the owner with --data-dir",
                ));
            }
            CliCommand::Credentials {
                command: CredentialsCommand::Set(a),
            } => C::CredentialsSet(wire::CredentialsSetArgs {
                connection: a.connection,
                value: read_key(stdin).await?,
            }),
            CliCommand::Credentials {
                command: CredentialsCommand::Clear(a),
            } => C::CredentialsClear(wire::CredentialsClearArgs {
                expected_hash: None,
                connection: a.connection,
            }),
            CliCommand::Connection {
                command: ConnectionCommand::Test(a),
            } => {
                let api = match a.api.as_deref() {
                    None => None,
                    Some(text) => Some(
                        serde_json::from_value(serde_json::Value::String(text.to_owned()))
                            .map_err(|_| {
                                invalid(
                                    "--api takes responses, chat_completions or anthropic_messages",
                                )
                            })?,
                    ),
                };
                if a.connection.is_none() && a.base_url.is_none() {
                    return Err(invalid("give --connection NAME or --base-url URL to test"));
                }
                C::ConnectionTest(wire::ConnectionTestArgs {
                    expected_hash: None,
                    connection: a.connection,
                    base_url: a.base_url,
                    api,
                    api_key: if a.api_key_stdin {
                        Some(read_key(stdin).await?)
                    } else {
                        None
                    },
                    api_key_env: a.api_key_env,
                    api_key_header: a.api_key_header,
                    ssl_verify: a.no_ssl_verify.then_some(false),
                    post_model: a.post_model,
                    try_reply: a.try_reply,
                })
            }
            CliCommand::Config { .. } if self.config.is_some() => {
                return Err(invalid(
                    "config get, config set and config adopt act on the running owner's file; --config cannot select another file. Choose the owner with --data-dir",
                ));
            }
            CliCommand::Config {
                command: ConfigCliCommand::Get,
            } => C::ConfigGet(wire::ConfigGetArgs {}),
            CliCommand::Config {
                command: ConfigCliCommand::Set(a),
            } => C::ConfigSet(a.into_args()?),
            CliCommand::Config {
                command: ConfigCliCommand::Adopt { expected_hash },
            } => C::ConfigAdopt(wire::ConfigAdoptArgs { expected_hash }),
            CliCommand::Model {
                command: ModelCommand::List(a),
            } => C::ModelList(wire::ModelListArgs {
                connection: a.connection,
                thread_id: a.thread_id,
            }),
            CliCommand::Layer { command } => match command {
                LayerCommand::Add(a) => C::LayerAdd(a.args()?),
                LayerCommand::List(a) => C::LayerList(wire::LayerListArgs {
                    thread_id: a.scope.args()?.thread_id,
                    limit: a.limit,
                    cursor: a.cursor,
                }),
                LayerCommand::Get(a) => C::LayerGet(a.args()?),
                LayerCommand::Read(a) => C::LayerRead(a.args()?),
                LayerCommand::Update(a) => C::LayerUpdate(a.args()?),
                LayerCommand::Remove(a) => {
                    let mut args = a.key.args()?;
                    args.registration_id = a.registration_id;
                    C::LayerRemove(args)
                }
            },
            CliCommand::Thread { command } => match command {
                ThreadCommand::Request(_) | ThreadCommand::Export(_) => return Ok(None),
                ThreadCommand::Import { input } => C::ThreadImport(wire::ThreadImportArgs {
                    document: crate::thread_import::read_file(&input)?,
                }),
                ThreadCommand::List(a) => C::ThreadList(wire::ThreadListArgs {
                    count_only: a.count_only,
                    parent: a.parent,
                    roots: a.roots,
                    root: None,
                    include_descendant_count: false,
                    include_activity: false,
                    include_availability: false,
                    thread_ids: None,
                    state: a.state,
                    order: a.order,
                    limit: a.limit,
                    cursor: a.cursor,
                    query: a.query,
                    awaiting: a.awaiting,
                    archived: a.archived,
                    tags: a.tags,
                    cwd: a
                        .cwd
                        .map(|path| {
                            if path.as_os_str().is_empty() {
                                Err(invalid("--cwd must not be empty"))
                            } else {
                                absolute_attachment(path, startup_cwd)
                            }
                        })
                        .transpose()?,
                }),
                ThreadCommand::Tag(a) => C::ThreadTag(wire::ThreadTagArgs {
                    thread_ids: a.thread_ids,
                    add: a.add,
                    remove: a.remove,
                }),
                ThreadCommand::Tags(a) => C::ThreadTags(wire::ThreadTagsArgs {
                    limit: a.limit,
                    cursor: a.cursor,
                }),
                ThreadCommand::Cwds(a) => C::ThreadCwds(wire::ThreadCwdsArgs {
                    limit: a.limit,
                    cursor: a.cursor,
                }),
                ThreadCommand::Archive(a) => C::ThreadArchive(wire::ThreadArchiveArgs {
                    thread_ids: a.thread_ids,
                    descendants: a.descendants,
                }),
                ThreadCommand::Unarchive(a) => C::ThreadUnarchive(wire::ThreadArchiveArgs {
                    thread_ids: a.thread_ids,
                    descendants: a.descendants,
                }),
                ThreadCommand::Size(a) => C::ThreadSize(wire::ThreadSizeArgs {
                    thread_id: a.thread_id,
                }),
                ThreadCommand::Get(a) => C::ThreadGet(crate::protocol::ThreadGetArgs {
                    include_execution: false,
                    thread_id: a.thread_id,
                    display: false,
                }),
                ThreadCommand::Create(a) => C::ThreadCreate(wire::ThreadCreateArgs {
                    agents: path_option(a.agents)?,
                    connection: a.connection,
                    cwd: path_option(a.cwd)?,
                    model: a.model,
                    effort: a.effort,
                    parent_thread_id: a.parent_thread_id,
                }),
                ThreadCommand::Fork(a) => C::ThreadFork(wire::ThreadForkArgs {
                    agents: path_option(a.agents)?,
                    thread_id: a.thread_id,
                    node_id: a.node_id,
                    cwd: path_option(a.cwd)?,
                }),
                ThreadCommand::Delete(a) => C::ThreadDelete(wire::ThreadDeleteArgs {
                    preview_marker: None,
                    thread_id: a.thread_id,
                    descendants: a.descendants,
                }),
                ThreadCommand::DeletePreview(a) => C::ThreadDeletePreview(wire::ThreadDeleteArgs {
                    preview_marker: None,
                    thread_id: a.thread_id,
                    descendants: a.descendants,
                }),
                ThreadCommand::DeleteSet(a) => match a.confirm {
                    Some(marker) => C::ThreadDeleteSet(wire::ThreadDeleteSetCommitArgs {
                        thread_ids: a.thread_ids,
                        preview_marker: serde_json::from_str(&marker).map_err(|_| {
                            invalid("confirm must be the preview_marker JSON object from --preview")
                        })?,
                    }),
                    None if a.preview => C::ThreadDeleteSetPreview(wire::ThreadDeleteSetArgs {
                        thread_ids: a.thread_ids,
                    }),
                    None => return Err(invalid("delete-set requires --preview or --confirm")),
                },
                ThreadCommand::Prune(a) => C::ThreadPrune(wire::ThreadPruneArgs {
                    thread_id: a.thread_id,
                    before_node_id: a.before_node_id,
                    dry_run: a.dry_run,
                    preview_marker: a.confirm,
                }),
                ThreadCommand::Branches(a) => C::ThreadBranches(wire::ThreadBranchesArgs {
                    thread_id: a.thread_id,
                    limit: a.limit,
                    cursor: a.cursor,
                    revision: a.revision,
                    range: a.range,
                }),
                ThreadCommand::Rewind(a) => C::ThreadRewind(wire::ThreadRewindArgs {
                    thread_id: a.thread_id,
                    node_id: a.node_id,
                    exclude_node: a.exclude_node,
                    dry_run: a.dry_run,
                    recovery_run_id: a.run_id,
                }),
                ThreadCommand::Set(a) => C::ThreadSet(Box::new(wire::ThreadSetArgs {
                    agent_session_reset: a.agent_session_reset,
                    agents: path_option(a.agents)?,
                    title: a.title,
                    connection: a.connection,
                    thread_id: a.thread_id,
                    cwd: path_option(a.cwd)?,
                    model: a.model,
                    effort: a.effort,
                    auto_compact_at: a.auto_compact_at,
                    auto_compact_target_percent: a.auto_compact_target_percent,
                    summary_max_chars: a.summary_max_chars,
                    max_tokens: a.max_tokens,
                    spill: a.spill,
                    parent_thread_id: a.parent_thread_id,
                })),
            },
            CliCommand::Draft {
                command:
                    DraftCommand::List {
                        thread,
                        kind,
                        limit,
                        cursor,
                    },
            } => C::DraftList(wire::DraftListArgs {
                thread_id: thread,
                kind,
                limit,
                cursor,
            }),
            CliCommand::Message { command } => match command {
                MessageCommand::Send(a) if a.stdin_json || !a.attach_file.is_empty() => {
                    return Err(invalid(
                        "Attachment input requires the external CLI transfer (#586)",
                    ));
                }
                MessageCommand::Send(a) => C::MessageSend(wire::MessageSendArgs {
                    max_model_requests: a.max_model_requests,
                    human: false,
                    resume_recovery: a.resume_recovery,
                    sender_label: a.sender_label,
                    thread_id: a.thread_id,
                    text: read_text(a.text, stdin).await?,
                    deliver: a.deliver.unwrap_or_default(),
                }),
                MessageCommand::Pending { thread_ids } => {
                    C::MessagePending(wire::MessagePendingArgs { thread_ids })
                }
                MessageCommand::Recipients { limit, cursor } => {
                    C::MessageRecipients(wire::MessageRecipientsArgs { limit, cursor })
                }
                MessageCommand::List(a) => C::MessageList(wire::MessageListArgs {
                    include_change_cursor: false,
                    reply_state: a.reply_state,
                    owed_by_thread_id: a.owed_by_thread_id,
                    asked_by_thread_id: a.asked_by_thread_id,
                    to: a.to,
                    limit: a.limit,
                    cursor: a.cursor,
                }),
                MessageCommand::Ask(mut a) => {
                    let schema = if let Some(path) = a.schema.take() {
                        let limit = crate::typed_ask::ASK_PAYLOAD.input_bytes;
                        if path == Path::new("-") && a.text.text_stdin {
                            return Err(invalid("--schema - conflicts with --text-stdin"));
                        }
                        Some(if path == Path::new("-") {
                            read_typed_json(stdin, limit).await?
                        } else {
                            let mut file = tokio::fs::File::open(startup_cwd.join(path))
                                .await
                                .map_err(|_| {
                                    ApiError::new(
                                        ErrorCode::IoFailed,
                                        "cannot read answer schema file",
                                    )
                                })?;
                            read_typed_json(&mut file, limit).await?
                        })
                    } else {
                        None
                    };
                    let text = read_text(std::mem::take(&mut a.text), stdin).await?;
                    a.into_command(text, schema)
                }
                MessageCommand::Reply(a) => {
                    use wire::{MessageReplyArgs as Reply, TypedMessageReply as Typed};
                    let MessageReplyOptions {
                        message_id,
                        sender_label,
                        reply,
                    } = a;
                    let limit = crate::typed_ask::REPLY_PAYLOAD.input_bytes;
                    let answer = if let Some(json) = reply.json {
                        Some(parse_typed_json(json.as_bytes(), limit)?)
                    } else if reply.json_stdin {
                        Some(read_typed_json(stdin, limit).await?)
                    } else {
                        None
                    };
                    C::MessageReply(if reply.decline {
                        Reply::Typed(Typed::Decline {
                            message_id,
                            sender_label,
                        })
                    } else if let Some(answer) = answer {
                        Reply::Typed(Typed::Accept {
                            message_id,
                            sender_label,
                            answer,
                        })
                    } else {
                        Reply::Text {
                            message_id,
                            sender_label,
                            text: read_text(
                                TextOptions {
                                    text: reply.text,
                                    text_stdin: reply.text_stdin,
                                },
                                stdin,
                            )
                            .await?,
                        }
                    })
                }
                MessageCommand::Get(a) => C::MessageGet(wire::MessageTarget {
                    source_thread_id: None,
                    message_id: a.message_id,
                }),
                MessageCommand::Ignore(a) => C::MessageIgnore(wire::MessageIgnoreArgs {
                    message_id: a.message_id,
                }),
                MessageCommand::Cancel(a) => C::MessageCancel(wire::MessageCancelArgs {
                    message_ids: a.message_ids,
                }),
            },
            CliCommand::Operation {
                command: OperationCommand::Cancel(a),
            } => C::OperationCancel(wire::OperationTarget {
                operation_id: a.operation_id,
            }),
            CliCommand::Operation {
                command: OperationCommand::Get(a),
            } => C::OperationGet(wire::OperationTarget {
                operation_id: a.operation_id,
            }),
            CliCommand::Run { command } => match command {
                RunCommand::Get(a) => C::RunGet(wire::RunTarget { run_id: a.run_id }),
                RunCommand::List(a) => C::RunList(wire::RunListArgs { run_ids: a.run_ids }),
                RunCommand::Retry(a) => C::RunRetry(wire::RunRetryArgs::exact(a.run_id)),
                RunCommand::Stop(a) => C::RunStop(match (a.run_id, a.thread_id) {
                    (Some(run_id), None) => wire::RunStopTarget::exact(run_id),
                    (None, Some(thread_id)) => wire::RunStopTarget::Thread {
                        thread_id,
                        expected_turn: None,
                    },
                    _ => return Err(invalid("Specify exactly one of --run or --thread")),
                }),
            },
            CliCommand::Turn {
                command: TurnCommand::Get(a),
            } => C::TurnGet(wire::TurnTarget { turn_id: a.turn_id }),
            CliCommand::Turn {
                command: TurnCommand::List(a),
            } => C::TurnList(wire::TurnListArgs {
                turn_ids: a.turn_ids,
            }),
            CliCommand::Turn {
                command: TurnCommand::Interrupt(a),
            } => C::TurnInterrupt(wire::TurnTarget { turn_id: a.turn_id }),
            CliCommand::Wait(a) => C::Wait(wire::WaitArgs {
                conditions: match a.conditions_json {
                    Some(json) => serde_json::from_str(&json).map_err(|_| {
                        invalid("conditions-json must be an array of typed wait conditions")
                    })?,
                    None => read_wait_conditions(stdin).await?,
                },
                timeout_ms: a.timeout_ms,
                settlement_cursor: a.settlement_cursor,
            }),
            CliCommand::Events {
                command: EventsCommand::Wait(a),
            } => C::EventsWait(wire::EventsWaitArgs {
                execution_thread_id: None,
                change_cursor: a.change_cursor,
                thread_ids: a.thread_ids,
                timeout_ms: a.timeout_ms,
                include_text: a.text,
                include_reasoning_activity: a.reasoning_activity,
                include_output: a.output,
                include_calls: a.calls,
                history_thread_ids: Vec::new(),
                outputs_thread_ids: Vec::new(),
                history_display: false,
                named_request_recipient: None,
                named_request_fence: None,
            }),
            CliCommand::File {
                command: FileCommand::Read(options),
            } => C::FileRead(options.args(None)?),
            CliCommand::History { command } => match command {
                HistoryCommand::List(a) => C::HistoryList(wire::HistoryListArgs {
                    excerpt_chars: a.excerpt_chars,
                    thread_id: a.thread_id,
                    limit: a.limit,
                    cursor: a.cursor,
                    run_id: a.run_id,
                    since: a.since,
                    shell_state: a.shell_state,
                }),
                HistoryCommand::Window(a) => C::HistoryWindow(wire::HistoryWindowArgs {
                    include_placement: false,
                    outstanding_operation_ids: Vec::new(),
                    terminal_reply_id: None,
                    include_observation: false,
                    observe_node_ids: Vec::new(),
                    items: false,
                    thread_id: a.thread_id,
                    ordinal: a.ordinal,
                    node_id: a.node_id,
                    expect_node_id: a.expect_node_id,
                    before: a.before,
                    after: a.after,
                    excerpt_chars: a.excerpt_chars,
                }),
                HistoryCommand::Read(mut a) => {
                    let body_mode = a.limit_bytes.is_some()
                        || a.encoding.is_some()
                        || a.cursor.is_some()
                        || a.parts
                        || a.end_message_only
                        || a.display
                        || a.offset.is_some()
                        || a.from_end.is_some();
                    if body_mode && a.node_ids.len() != 1 {
                        return Err(ApiError::new(
                            wire::ErrorCode::InvalidArgument,
                            "Body options require exactly one --node",
                        ));
                    }
                    C::HistoryRead(wire::HistoryReadArgs {
                        excerpt_chars: None,
                        node_ids: (!body_mode).then(|| std::mem::take(&mut a.node_ids)),
                        display: a
                            .offset
                            .map(|offset| wire::HistoryDisplayPosition::Absolute { offset })
                            .or_else(|| {
                                a.from_end
                                    .map(|offset| wire::HistoryDisplayPosition::FromEnd { offset })
                            })
                            .or(a.display.then_some(wire::HistoryDisplayPosition::Tail))
                            .map(|position| wire::HistoryDisplayRead {
                                position,
                                selection: None,
                            }),
                        end_message_only: a.end_message_only,
                        parts: a.parts,
                        node_id: a.node_ids.pop().unwrap_or_default(),
                        limit_bytes: a.limit_bytes.unwrap_or(wire::MAX_BODY_BYTES),
                        cursor: a.cursor,
                        encoding: a.encoding.unwrap_or_else(|| wire::DEFAULT_ENCODING.into()),
                    })
                }
                HistoryCommand::Search(a) => C::HistorySearch(wire::HistorySearchArgs {
                    query: a.query,
                    limit: a.limit,
                    thread_id: a.thread_id,
                    kinds: a.kinds,
                    exclude_kinds: a.exclude_kinds,
                    from: a.from,
                    to: a.to,
                }),
                HistoryCommand::Relations(a) => C::HistoryRelations(wire::HistoryRelationsArgs {
                    node_id: a.node_id,
                    relation: a.relation,
                    limit: a.limit,
                    cursor: a.cursor,
                }),
            },
            CliCommand::Artifact { command } => match command {
                ArtifactCommand::Add {
                    thread_id,
                    uri,
                    title,
                    mime,
                } => C::ArtifactAdd(wire::ArtifactAddArgs {
                    thread_id,
                    uri: artifact_uri_from_cli(uri, startup_cwd)?,
                    title,
                    mime,
                }),
                ArtifactCommand::Update {
                    artifact_id,
                    uri,
                    title,
                    mime,
                } => C::ArtifactUpdate(wire::ArtifactUpdateArgs {
                    artifact_id,
                    uri: artifact_uri_from_cli(uri, startup_cwd)?,
                    title,
                    mime,
                }),
                ArtifactCommand::List {
                    thread_id,
                    scheme,
                    cursor,
                    limit,
                } => C::ArtifactList(wire::ArtifactListArgs {
                    thread_id,
                    scheme,
                    cursor,
                    limit,
                }),
                ArtifactCommand::Get {
                    artifact_id,
                    version,
                    cursor,
                    limit,
                } => C::ArtifactGet(wire::ArtifactGetArgs {
                    artifact_id,
                    version,
                    cursor,
                    limit,
                }),
                ArtifactCommand::Remove { artifact_id } => {
                    C::ArtifactRemove(wire::ArtifactRemoveArgs { artifact_id })
                }
            },
            CliCommand::Service { command } => command.into(),
            CliCommand::Context { command } => command.into(),
            CliCommand::Schedule { command } => command.into(),
            CliCommand::Shell { command } => match command {
                ShellCommand::List(a) => C::ShellList(wire::ShellListArgs {
                    execution_ids: None,
                    active_run_ids: None,
                    thread_id: a.thread_id,
                    since: a.since,
                    until: a.until,
                    command_contains: a.command_contains,
                    state: a.state,
                    exit_code: a.exit_code,
                    limit: a.limit,
                    cursor: a.cursor,
                }),
                ShellCommand::Get(a) => C::ShellGet(wire::ExecutionTarget {
                    execution_id: a.execution_id,
                }),
                ShellCommand::Read(a) => C::ShellRead(wire::ShellReadArgs {
                    expected_owner: None,
                    tail: a.tail,
                    segments: a.segments,
                    execution_id: a.execution_id,
                    cursor: a.cursor,
                    encoding: a.encoding,
                    limit_bytes: a.limit_bytes,
                }),
                ShellCommand::Write(a) => C::ShellWrite(wire::ShellWriteArgs {
                    execution_id: a.execution_id,
                    text: read_text(a.text, stdin).await?,
                    encoding: a.encoding,
                }),
                ShellCommand::Background(a) => C::ShellBackground(wire::ExecutionTarget {
                    execution_id: a.execution_id,
                }),
                ShellCommand::Eof(a) => C::ShellEof(wire::ExecutionTarget {
                    execution_id: a.execution_id,
                }),
                ShellCommand::Stop(a) => C::ShellStop(wire::ExecutionTarget {
                    execution_id: a.execution_id,
                }),
            },
            CliCommand::Attachment { command } => match command {
                AttachmentCommand::Add(a) => C::AttachmentAdd(wire::AttachmentAddArgs {
                    thread_id: a.thread_id,
                    paths: a
                        .paths
                        .into_iter()
                        .map(|path| absolute_attachment(path, startup_cwd))
                        .collect::<Result<_, _>>()?,
                    kind: a.kind,
                }),
                AttachmentCommand::List(a) => C::AttachmentList(wire::AttachmentListArgs {
                    attachment_ids: (!a.attachment_ids.is_empty()).then_some(a.attachment_ids),
                    thread_id: a.thread_id,
                    limit: a.limit,
                    cursor: a.cursor,
                }),
                AttachmentCommand::Reload(a) => C::AttachmentReload(wire::AttachmentReloadArgs {
                    thread_id: a.thread_id,
                }),
                AttachmentCommand::Remove(a) => C::AttachmentRemove(wire::AttachmentRemoveArgs {
                    thread_id: a.thread_id,
                    attachment_id: a.attachment_id,
                }),
            },
            CliCommand::Attach(a) => C::AttachmentAdd(wire::AttachmentAddArgs {
                thread_id: a.thread_id,
                paths: vec![absolute_attachment(a.path, startup_cwd)?],
                kind: a.kind,
            }),
            CliCommand::Compact(a) => {
                if let Some(CompactCommand::List(list)) = a.command {
                    if a.dry_run
                        || a.spill
                        || a.summary
                        || a.trim
                        || a.omit
                        || a.restore
                        || a.maximal
                        || a.from_node_id.is_some()
                        || a.to_node_id.is_some()
                        || a.max_chars.is_some()
                    {
                        return Err(wire::ApiError::new(
                            wire::ErrorCode::InvalidArgument,
                            "compact list cannot be mixed with edit flags",
                        ));
                    }
                    let cmd = C::CompactList(wire::CompactListArgs {
                        thread_id: list.thread_id.or(a.thread_id),
                        since: list.since,
                        until: list.until,
                        limit: list.limit,
                    });
                    cmd.validate()?;
                    return Ok(Some(cmd));
                }

                if (a.max_chars.is_some()) && !a.summary {
                    return Err(invalid("summary limits require --summary"));
                }
                let action = if a.maximal {
                    Some(wire::ContextEditAction::Maximal)
                } else if a.spill {
                    Some(wire::ContextEditAction::Spill)
                } else if a.summary {
                    Some(wire::ContextEditAction::Summary)
                } else if a.trim {
                    Some(wire::ContextEditAction::Trim)
                } else if a.omit {
                    Some(wire::ContextEditAction::Omit)
                } else if a.restore {
                    Some(wire::ContextEditAction::Restore)
                } else {
                    None
                };
                if a.dry_run {
                    let cmd = C::CompactPreview(Box::new(wire::CompactPreviewArgs {
                        thread_id: a.thread_id,
                        action,
                        from_node_id: a.from_node_id,
                        to_node_id: a.to_node_id,
                        max_chars: a.max_chars,
                    }));
                    cmd.validate()?;
                    return Ok(Some(cmd));
                }
                match action {
                    Some(action) => C::ContextEdit(wire::ContextEditArgs {
                        thread_id: a.thread_id,
                        action,
                        from_node_id: a.from_node_id,
                        to_node_id: a.to_node_id,
                        max_chars: a.max_chars,
                    }),
                    None => C::Compact(wire::ThreadTarget {
                        thread_id: a.thread_id,
                    }),
                }
            }
            CliCommand::Index { command } => match command {
                IndexCommand::Status(a) => C::IndexStatus(a.into()),
                IndexCommand::Preview(a) => C::IndexPreview(a.into()),
                IndexCommand::Backfill(a) => C::IndexBackfill(a.into()),
                IndexCommand::Retry(a) => C::IndexRetry(a.into()),
                IndexCommand::Rebuild(a) => C::IndexRebuild(a.into()),
                IndexCommand::Shrink(a) => C::IndexShrink(wire::IndexShrinkArgs {
                    dry_run: a.dry_run,
                    cancel: a.cancel,
                    revert: a.revert,
                    requeue: a.requeue,
                }),
                IndexCommand::Remove(a) => C::IndexRemove(wire::IndexRemoveArgs {
                    space_id: a.space_id,
                    dry_run: a.dry_run,
                }),
                IndexCommand::Probe(a) => C::IndexProbe(wire::IndexProbeArgs {
                    dimensions: a.dimensions,
                }),
            },
            CliCommand::Storage { command } => match command {
                StorageCommand::Check => {
                    return Err(invalid("storage check is a standalone command"));
                }
                StorageCommand::Vacuum(_) => {
                    return Err(invalid("storage vacuum is a standalone command"));
                }
                StorageCommand::Clear(_) => {
                    return Err(invalid("storage clear is a standalone command"));
                }
                StorageCommand::Status(a) => C::StorageStatus(a.into()),
                StorageCommand::Collect(a) => C::StorageCollect(a.into()),
            },
        };
        command.validate()?;
        Ok(Some(command))
    }
}
fn invalid(message: &str) -> ApiError {
    ApiError::new(ErrorCode::InvalidArgument, message)
}
fn inline_text(text: String) -> Result<String, ApiError> {
    if text.len() > MAX_STDIN_TEXT_BYTES {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "text exceeds the CLI byte limit",
        ));
    }
    Ok(text)
}
async fn read_text<R: AsyncRead + Unpin>(
    options: TextOptions,
    reader: &mut R,
) -> Result<String, ApiError> {
    let max_bytes = MAX_STDIN_TEXT_BYTES;
    match (options.text, options.text_stdin) {
        (Some(text), false) => inline_text(text),
        (None, true) => {
            let mut bytes = Vec::new();
            reader
                .take((max_bytes + 1) as u64)
                .read_to_end(&mut bytes)
                .await
                .map_err(|_| ApiError::new(ErrorCode::IoFailed, "cannot read text from stdin"))?;
            if bytes.len() > max_bytes {
                return Err(ApiError::new(
                    ErrorCode::InputLimit,
                    "stdin text exceeds the CLI byte limit",
                ));
            }
            String::from_utf8(bytes).map_err(|_| invalid("stdin text must be valid UTF-8"))
        }
        _ => Err(invalid("specify exactly one of --text and --text-stdin")),
    }
}
async fn read_wait_conditions<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<Vec<wire::WaitCondition>, ApiError> {
    const MAX_BYTES: usize = 1024 * 1024;
    const MAX_CONDITIONS: usize = 4096;
    let mut bytes = Vec::new();
    reader
        .take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| {
            ApiError::new(
                ErrorCode::IoFailed,
                "cannot read wait conditions from stdin",
            )
        })?;
    if bytes.len() > MAX_BYTES {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "stdin wait conditions exceed 1 MiB",
        ));
    }
    let conditions: Vec<_> = serde_json::from_slice(&bytes)
        .map_err(|_| invalid("stdin must contain a JSON array of typed wait conditions"))?;
    if conditions.len() > MAX_CONDITIONS {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "stdin accepts at most 4,096 wait conditions",
        ));
    }
    Ok(conditions)
}

fn parse_typed_json(
    bytes: &[u8],
    limit: usize,
) -> Result<serde_json::Map<String, serde_json::Value>, ApiError> {
    crate::typed_ask::check_bytes(bytes.len(), limit)?;
    let invalid_json =
        || invalid("Expected one JSON object with unique keys within the nesting limit");
    let raw = serde_json::from_slice(bytes).map_err(|_| invalid_json())?;
    match crate::unique_json::materialize(raw, crate::typed_ask::MAX_JSON_DEPTH)
        .map_err(|_| invalid_json())?
    {
        serde_json::Value::Object(object) => Ok(object),
        _ => Err(invalid_json()),
    }
}
async fn read_typed_json<R: AsyncRead + Unpin>(
    reader: &mut R,
    limit: usize,
) -> Result<serde_json::Map<String, serde_json::Value>, ApiError> {
    let mut bytes = Vec::new();
    reader
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| ApiError::new(ErrorCode::IoFailed, "cannot read typed Ask JSON"))?;
    parse_typed_json(&bytes, limit)
}
fn path_string(path: PathBuf) -> Result<String, ApiError> {
    crate::input_path::utf8(&path)
        .map(str::to_owned)
        .map_err(invalid)
}
fn path_option(path: Option<PathBuf>) -> Result<Option<String>, ApiError> {
    path.map(path_string).transpose()
}
fn absolute_attachment(path: PathBuf, cwd: &Path) -> Result<String, ApiError> {
    if path.as_os_str().is_empty() {
        return Err(invalid("attachment path must not be empty"));
    }
    if !cwd.is_absolute() {
        return Err(invalid("CLI startup cwd must be absolute"));
    }
    let absolute = crate::input_path::relative_to(&path, cwd);
    // Lexical cleanup only: no metadata, symlink resolution, or existence check.
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    if !normalized.is_absolute() {
        return Err(invalid(
            "attachment path must resolve to an absolute path; drive-relative paths require an absolute path",
        ));
    }
    path_string(normalized)
}

/// Joins a relative schemeless path, or the relative folder of a `shellboy-app:`
/// URI, to the CLI's working directory, dropping lexical `.` components.
fn artifact_uri_from_cli(uri: String, cwd: &Path) -> Result<String, ApiError> {
    let scheme = crate::artifacts::uri_scheme(&uri);
    if let Some(name) = scheme
        && name.eq_ignore_ascii_case(crate::artifacts::APP_SCHEME)
    {
        let folder = &uri[name.len() + 1..];
        return Ok(format!(
            "{}:{}",
            crate::artifacts::APP_SCHEME,
            artifact_path_from_cli(folder, cwd)?
        ));
    }
    if scheme.is_some() {
        return Ok(uri);
    }
    artifact_path_from_cli(&uri, cwd)
}
fn artifact_path_from_cli(path: &str, cwd: &Path) -> Result<String, ApiError> {
    // Preserve Windows drive paths and UNC paths even on a Unix CLI, and vice versa.
    let drive = path.as_bytes().get(1) == Some(&b':') && path.as_bytes()[0].is_ascii_alphabetic();
    if path.is_empty()
        || Path::new(path).is_absolute()
        || path.starts_with('/')
        || path.starts_with(r"\\")
        || drive
    {
        return Ok(path.into());
    }
    let joined = cwd.join(path).into_os_string().into_string().map_err(|_| {
        ApiError::new(
            ErrorCode::InvalidArgument,
            "The absolute artifact path is not valid UTF-8",
        )
    })?;
    let mut normalized = String::with_capacity(joined.len());
    for segment in joined.split_inclusive(std::path::is_separator) {
        if segment
            .strip_suffix(std::path::is_separator)
            .unwrap_or(segment)
            != "."
        {
            normalized.push_str(segment);
        }
    }
    Ok(normalized)
}

#[derive(Debug, Clone, clap::Subcommand)]
pub enum ContextCommand {
    /// add Thread context definitions.
    Add {
        #[arg(long = "thread")]
        thread_id: Option<String>,
        #[arg(long)]
        name: String,
        #[arg(long)]
        command: String,
        #[arg(long)]
        timeout_ms: u32,
    },
    /// list Thread context definitions.
    List {
        #[arg(long = "thread")]
        thread_id: Option<String>,
        #[arg(long, default_value_t = wire::DEFAULT_LIST_LIMIT)]
        limit: u32,
        #[arg(long)]
        cursor: Option<String>,
    },
    /// get Thread context definitions.
    Get {
        #[arg(long = "thread")]
        thread_id: Option<String>,
        #[arg(long)]
        name: String,
    },
    /// set Thread context definitions.
    Set {
        #[arg(long = "thread")]
        thread_id: Option<String>,
        #[arg(long)]
        name: String,
        #[arg(long)]
        command: Option<String>,
        #[arg(long)]
        timeout_ms: Option<u32>,
    },
    /// remove Thread context definitions.
    Remove {
        #[arg(long = "thread")]
        thread_id: Option<String>,
        #[arg(long)]
        name: String,
    },
}
impl From<ContextCommand> for wire::Command {
    fn from(value: ContextCommand) -> Self {
        match value {
            ContextCommand::Add {
                thread_id,
                name,
                command,
                timeout_ms,
            } => Self::ContextAdd(wire::ContextAddArgs {
                thread_id,
                name,
                command,
                timeout_ms,
            }),
            ContextCommand::List {
                thread_id,
                limit,
                cursor,
            } => Self::ContextList(wire::ContextListArgs {
                thread_id,
                limit,
                cursor,
            }),
            ContextCommand::Get { thread_id, name } => {
                Self::ContextGet(wire::ContextTarget { thread_id, name })
            }
            ContextCommand::Set {
                thread_id,
                name,
                command,
                timeout_ms,
            } => Self::ContextSet(wire::ContextSetArgs {
                thread_id,
                name,
                command,
                timeout_ms,
            }),
            ContextCommand::Remove { thread_id, name } => {
                Self::ContextRemove(wire::ContextTarget { thread_id, name })
            }
        }
    }
}

fn draft_list_kind_parser() -> impl clap::builder::TypedValueParser<Value = wire::DraftListKind> {
    use wire::DraftListKind as T;
    wire_values(&[T::Restorable, T::Submitted], |value| match value {
        T::Restorable => "restorable",
        T::Submitted => "submitted",
    })
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod typed_ask_cli_tests {
    use super::*;

    #[tokio::test]
    async fn typed_ask_cli_keeps_payload_ids_opaque_and_rejects_conflicts() {
        assert!(
            Cli::try_parse_from([
                "shellboy",
                "message",
                "reply",
                "--message",
                "12345678",
                "--text",
                "x",
                "--decline"
            ])
            .is_err()
        );
        let cli = Cli::try_parse_from([
            "shellboy",
            "message",
            "reply",
            "--message",
            "12345678",
            "--json-stdin",
        ])
        .unwrap();
        let command = cli
            .into_command_with_stdin(Path::new("."), &mut &br#"{"thread_id":"x"}"#[..])
            .await
            .unwrap()
            .unwrap();
        let resolved = resolve_id_arguments(command, |kind, prefix| async move {
            assert_eq!(kind, wire::IdKind::Message);
            assert_eq!(prefix, "12345678");
            Ok("00000000-0000-0000-0000-000000000000".into())
        })
        .await
        .unwrap();
        let encoded = serde_json::to_value(resolved).unwrap();
        assert_eq!(encoded["args"]["answer"]["thread_id"], "x");
        assert_eq!(encoded["args"]["action"], "accept");
        assert!(parse_typed_json(b"null", 100).is_err());
        let cli = Cli::try_parse_from([
            "shellboy",
            "message",
            "ask",
            "--schema",
            "-",
            "--text-stdin",
        ])
        .unwrap();
        assert!(
            cli.into_command_with_stdin(Path::new("."), &mut tokio::io::empty())
                .await
                .is_err()
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod layer_registration_cli_tests {
    use super::*;

    #[tokio::test]
    async fn layer_update_sends_its_expected_registration() {
        for (extra, key) in [
            (["--enabled", "false"], "enabled"),
            (["--text", "note"], "text"),
        ] {
            let cli = Cli::try_parse_from(
                [
                    "shellboy",
                    "layer",
                    "update",
                    "--global",
                    "--id",
                    "fixture",
                    "--registration",
                    "R",
                ]
                .into_iter()
                .chain(extra),
            )
            .unwrap();
            let command = cli
                .into_command_with_stdin(Path::new("."), &mut tokio::io::empty())
                .await
                .unwrap()
                .unwrap();
            let encoded = serde_json::to_value(command).unwrap();
            assert_eq!(encoded["command"], "layer.update");
            assert_eq!(encoded["args"]["registration_id"], "R");
            assert!(encoded["args"].get(key).is_some());
        }
    }
}

mod attachment_send;
pub use attachment_send::send_with_attachments;
