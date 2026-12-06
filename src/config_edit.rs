//! Reading and changing the configuration file for `config.get` and `config.set`.
//! Every file function here blocks and must run on a bounded file worker.
//!
//! `fields` is the one list of what may leave the owner: `Connection`, `Shell` and
//! `Config` are destructured without `..`, so a new field does not compile until it
//! is classified. Errors never quote a value from the file or the request.
use crate::{
    config::{Config, ConfigValue, Connection, Shell, absolute},
    digest::sha256_hex,
    protocol::{
        ApiError, ConfigAppliesAt, ConfigChange, ConfigFieldState, ConfigStartupConsumer, ErrorCode,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use toml_edit::{DocumentMut, InlineTable, Item, Key, Table, TableLike};

/// Larger files are refused: a settings response must fit one protocol frame.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// Certified bound of a `config.set` result, checked before the file is replaced.
const MAX_RESULT_BYTES: usize = 512 * 1024;
const REDACTED: &str = "[redacted]";
/// Also matches a redacted `base_url` and a redacted name.
const REDACTED_MARK: &str = "[redacted";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    /// Not meant to hold a secret; a value with a known credential prefix is still hidden.
    Plain,
    /// Any value may be a secret: only the name leaves the owner.
    Secret,
    /// A declaration names an environment variable without containing its value.
    EnvReference,
    /// Userinfo, query and fragment never leave; nor does a credential-like path segment.
    Url,
    /// A variable or header name; hidden when it reads as a credential instead.
    Name,
}
/// May hold a secret's real value, so it has no Debug or Serialize.
struct Leaf {
    path: Vec<String>,
    value: Value,
    class: Class,
}
#[derive(Default)]
struct Fields(BTreeMap<String, Leaf>);
impl Fields {
    fn add(&mut self, path: &[&str], value: Value, class: Class) {
        let path: Vec<String> = path.iter().map(|part| (*part).to_owned()).collect();
        self.0
            .insert(field_name(&path), Leaf { path, value, class });
    }
    fn plain(&mut self, path: &[&str], value: impl Serialize) {
        let value = serde_json::to_value(value).unwrap_or(Value::Null);
        self.add(path, value, Class::Plain);
    }
    fn section(&mut self, name: &str, section: impl Serialize) {
        let Ok(Value::Object(section)) = serde_json::to_value(section) else {
            return;
        };
        for (key, value) in section {
            self.add(&[name, &key], value, Class::Plain);
        }
    }
    /// Only names are ever shown. The value stays here so a change can be detected,
    /// and an empty map stays visible as an empty object.
    fn secret_map(&mut self, path: &[&str], entries: impl Iterator<Item = (String, Value, Class)>) {
        let mut empty = true;
        for (name, value, class) in entries {
            empty = false;
            // A name can be a pasted secret too. The digest keeps it distinct and stable.
            let name = if looks_like_credential(&name) {
                format!("[redacted-name-{}]", &sha256_hex(&name)[..8])
            } else {
                name
            };
            let mut full = path.to_vec();
            full.push(&name);
            self.add(&full, value, class);
        }
        if empty {
            self.add(path, json!({}), Class::Plain);
        }
    }
}
fn secret_values(
    map: &BTreeMap<String, ConfigValue>,
) -> impl Iterator<Item = (String, Value, Class)> + '_ {
    map.iter().map(|(name, value)| {
        let class = match value {
            ConfigValue::Literal(_) => Class::Secret,
            ConfigValue::Env(_) => Class::EnvReference,
        };
        (name.clone(), json!(value), class)
    })
}
fn fields(config: &Config) -> BTreeMap<String, Leaf> {
    let Config {
        source: _,
        stored_keys: _,
        live_connections: _,
        data_dir,
        extra_instructions: _,
        instructions_move: _,
        default_connection,
        default_model,
        connections,
        embedding,
        shell,
        retention,
        limits,
        cache,
        io,
        workers,
        indexing,
        ui,
        logging,
        recovery,
        docs: _,
        docs_move: _,
    } = config;
    let mut out = Fields::default();
    out.plain(&["data_dir"], data_dir);
    out.plain(&["default_connection"], default_connection);
    out.plain(&["default_model"], default_model);
    if connections.is_empty() {
        out.plain(&["connections"], json!({}));
    }
    for (name, connection) in connections {
        connection_fields(&mut out, name, connection);
    }
    shell_fields(&mut out, shell);
    out.section("embedding", embedding);
    out.section("retention", retention);
    out.section("limits", limits);
    out.section("cache", cache);
    out.section("io", io);
    out.section("workers", workers);
    out.section("indexing", indexing);
    out.section("ui", ui);
    out.section("logging", logging);
    out.section("recovery", recovery);
    out.0
}
fn connection_fields(out: &mut Fields, name: &str, connection: &Connection) {
    if let Some(agent) = &connection.agent {
        out.plain(&["connections", name, "kind"], "agent");
        out.plain(
            &["connections", name, "handler", "command"],
            agent.command(),
        );
        return;
    }
    let Connection {
        agent: _,
        models,
        api,
        base_url,
        api_key_env,
        api_key_header,
        default_effort,
        context_role,
        max_tokens,
        headers,
        extra_body,
        extra_body_env,
        extra_headers,
        ssl_verify,
        session_header,
        session_header_names,
        prompt_cache_key,
        prompt_cache_diagnostics,
        prompt_caching,
        response_header_timeout_ms,
        stream_idle_timeout_ms,
        request_timeout_ms,
        response_max_retries,
        response_retry_max_delay_ms,
        auto_trim_on_disconnect,
        auto_at_tokens,
        auto_compact_target_percent,
        summary_max_chars,
        spill,
        credentials_file: _,
        stored_keys: _,
    } = connection;
    let at = |field| ["connections", name, field];
    out.plain(&at("api"), api);
    out.plain(&["connections", name, "models", "include"], &models.include);
    out.plain(&["connections", name, "models", "exclude"], &models.exclude);
    out.add(&at("base_url"), json!(base_url), Class::Url);
    out.add(&at("api_key_env"), json!(api_key_env), Class::Name);
    out.add(&at("api_key_header"), json!(api_key_header), Class::Name);
    out.plain(&at("default_effort"), default_effort);
    out.plain(&at("context_role"), context_role);
    out.plain(&at("max_tokens"), max_tokens);
    out.secret_map(&at("headers"), secret_values(headers));
    out.secret_map(
        &at("extra_body"),
        extra_body
            .iter()
            .map(|(k, v)| (k.clone(), v.clone(), Class::Secret)),
    );
    if !extra_body_env.is_empty() {
        out.secret_map(
            &at("extra_body_env"),
            extra_body_env
                .iter()
                .map(|(key, reference)| (key.clone(), json!(reference), Class::EnvReference)),
        );
    }
    out.secret_map(&at("extra_headers"), secret_values(extra_headers));
    out.plain(&at("ssl_verify"), ssl_verify);
    out.plain(&at("session_header"), session_header);
    out.plain(&at("session_header_names"), session_header_names);
    out.plain(&at("prompt_cache_key"), prompt_cache_key);
    out.plain(&at("prompt_cache_diagnostics"), prompt_cache_diagnostics);
    out.plain(&at("prompt_caching"), prompt_caching);
    out.plain(
        &at("response_header_timeout_ms"),
        response_header_timeout_ms,
    );
    out.plain(&at("stream_idle_timeout_ms"), stream_idle_timeout_ms);
    out.plain(&at("request_timeout_ms"), request_timeout_ms);
    out.plain(&at("response_max_retries"), response_max_retries);
    out.plain(
        &at("response_retry_max_delay_ms"),
        response_retry_max_delay_ms,
    );
    out.plain(&at("auto_trim_on_disconnect"), auto_trim_on_disconnect);
    out.plain(&at("auto_at_tokens"), auto_at_tokens);
    out.plain(
        &at("auto_compact_target_percent"),
        auto_compact_target_percent,
    );
    out.plain(&at("summary_max_chars"), summary_max_chars);
    out.plain(&at("spill"), spill);
}
fn shell_fields(out: &mut Fields, shell: &Shell) {
    let Shell {
        describe_calls,
        kind,
        executable,
        env,
    } = shell;
    out.plain(&["shell", "describe_calls"], describe_calls);
    out.plain(&["shell", "kind"], kind);
    out.plain(&["shell", "executable"], executable);
    out.secret_map(&["shell", "env"], secret_values(env));
}

/// Canonical TOML dotted key; quoted only where a part requires it.
fn field_name(path: &[String]) -> String {
    path.iter()
        .map(|part| Key::new(part.as_str()).display_repr().into_owned())
        .collect::<Vec<_>>()
        .join(".")
}
fn has_credential_prefix(value: &str) -> bool {
    const PREFIXES: [&str; 18] = [
        "sk-",
        "sk_",
        "pk_",
        "rk_",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "glpat-",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "xapp-",
        "hf_",
        "ya29.",
        "eyJ",
    ];
    let value = value.trim();
    let lower = value.to_ascii_lowercase();
    let bytes = value.as_bytes();
    let aws = bytes.len() == 20
        && (value.starts_with("AKIA") || value.starts_with("ASIA"))
        && bytes[4..]
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    let google = bytes.len() == 39 && value.starts_with("AIza");
    // Generated keys carry digits; names like `hf_token_for_my_proxy` usually don't.
    let prefixed = value.len() >= 16
        && bytes.iter().any(u8::is_ascii_digit)
        && PREFIXES.iter().any(|prefix| value.starts_with(prefix));
    lower.starts_with("bearer ") || lower.starts_with("basic ") || aws || google || prefixed
}
/// A protective heuristic for name fields: known key shapes and long opaque tokens.
/// It is never proof of either, so a refusal says how to proceed by hand.
pub fn looks_like_credential(value: &str) -> bool {
    let value = value.trim();
    has_credential_prefix(value)
        || (value.len() >= 32
            && value.bytes().any(|b| b.is_ascii_digit())
            && value.bytes().all(|b| b.is_ascii_alphanumeric()))
}
fn redact_url(value: &str) -> (Value, bool) {
    let Ok(mut url) = url::Url::parse(value) else {
        return (json!(REDACTED), true);
    };
    let mut redacted = !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some();
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.set_query(None);
    url.set_fragment(None);
    let segments: Vec<String> = url
        .path()
        .split('/')
        .map(|segment| {
            if looks_like_credential(segment) {
                redacted = true;
                REDACTED.to_owned()
            } else {
                segment.to_owned()
            }
        })
        .collect();
    if !redacted {
        // Keep the configured spelling when nothing had to be hidden.
        return (json!(value), false);
    }
    url.set_path(&segments.join("/"));
    (json!(url.as_str()), true)
}
fn scrub_plain(value: &Value, redacted: &mut bool) -> Value {
    match value {
        Value::String(text) if has_credential_prefix(text) => {
            *redacted = true;
            json!(REDACTED)
        }
        Value::Array(items) => {
            Value::Array(items.iter().map(|v| scrub_plain(v, redacted)).collect())
        }
        other => other.clone(),
    }
}
/// What may be returned for a leaf, and whether anything was hidden.
fn shown(leaf: &Leaf) -> (Value, bool) {
    match leaf.class {
        Class::Plain => {
            let mut redacted = false;
            let value = scrub_plain(&leaf.value, &mut redacted);
            (value, redacted)
        }
        Class::Secret => (json!(REDACTED), true),
        Class::EnvReference => {
            let hidden = leaf.value["env"]
                .as_str()
                .is_some_and(looks_like_credential);
            if hidden {
                (json!({"env": REDACTED}), true)
            } else {
                (leaf.value.clone(), false)
            }
        }
        Class::Url => leaf
            .value
            .as_str()
            .map_or((json!(REDACTED), true), redact_url),
        Class::Name => match leaf.value.as_str() {
            Some(name) if looks_like_credential(name) => (json!(REDACTED), true),
            _ => (leaf.value.clone(), false),
        },
    }
}
/// Nested values with every sensitive value replaced, and the paths that were.
fn view(config: &Config) -> (Value, Vec<String>) {
    let mut root = Map::new();
    let mut hidden = Vec::new();
    for (name, leaf) in fields(config) {
        let (value, redacted) = shown(&leaf);
        if redacted {
            hidden.push(name);
        }
        insert_nested(&mut root, &leaf.path, value);
    }
    (Value::Object(root), hidden)
}
fn insert_nested(root: &mut Map<String, Value>, path: &[String], value: Value) {
    let Some((last, parents)) = path.split_last() else {
        return;
    };
    let mut current = root;
    for part in parents {
        current = current
            .entry(part.clone())
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .expect("parents of a field are objects");
    }
    current.insert(last.clone(), value);
}

pub(crate) struct FileState {
    pub(crate) target: PathBuf,
    pub(crate) present: bool,
    pub(crate) bytes: Vec<u8>,
    pub(crate) hash: String,
    pub(crate) read_only: bool,
    /// Give the new file the replaced file's mode (the configuration file keeps its
    /// permissions). A file holding a secret sets this false, so the temporary file stays
    /// `0600` from creation and is never readable by others, not even before the replace.
    pub(crate) inherit_mode: bool,
}
fn file_error(message: &str, path: &Path) -> ApiError {
    ApiError::new(ErrorCode::IoFailed, message).details(json!({"config_path":path,"written":false}))
}
/// A symlink resolves to its file, so a linked dotfile stays linked after a write.
pub(crate) fn read_state(path: &Path) -> Result<FileState, ApiError> {
    let target = match std::fs::canonicalize(path) {
        Ok(target) => target,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if std::fs::symlink_metadata(path).is_ok() {
                return Err(file_error(
                    "The configuration path is a broken symbolic link",
                    path,
                ));
            }
            return Ok(FileState {
                target: path.to_owned(),
                present: false,
                bytes: Vec::new(),
                hash: sha256_hex([]),
                read_only: false,
                inherit_mode: true,
            });
        }
        Err(_) => return Err(file_error("Cannot resolve the configuration path", path)),
    };
    let file = std::fs::File::open(&target)
        .map_err(|_| file_error("Cannot open the configuration file", path))?;
    let read_only = file
        .metadata()
        .map_err(|_| file_error("Cannot inspect the configuration file", path))?
        .permissions()
        .readonly();
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| file_error("Cannot read the configuration file", path))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            format!("The configuration file exceeds {MAX_FILE_BYTES} bytes"),
        )
        .details(json!({"config_path":path,"written":false})));
    }
    Ok(FileState {
        target,
        present: true,
        hash: sha256_hex(&bytes),
        bytes,
        read_only,
        inherit_mode: true,
    })
}
/// Same strict rules as loading and `config check`, with the paths loading resolves.
pub(crate) fn parse_file(bytes: &[u8], path: &Path) -> Result<Config, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "The file is not valid UTF-8".to_owned())?;
    let config = Config::parse(text).map_err(|error| error.to_string())?;
    Ok(resolve_saved_paths(config, path))
}

fn resolve_saved_paths(mut config: Config, path: &Path) -> Config {
    if let (Some(executable), Some(parent)) = (&mut config.shell.executable, path.parent()) {
        *executable = absolute(executable, parent);
    }
    config
}

type MoveNotice = crate::config::retired::MoveNotice;
pub(crate) type MoveNotices = [(&'static str, Option<MoveNotice>); RETIRED_KEYS.len()];

struct RetiredKey {
    key: &'static str,
    field: &'static str,
    receipt: fn(&Config) -> Option<&crate::config::retired::MoveReceipt>,
    value: fn(&toml::Table) -> Option<&toml::Value>,
}

const RETIRED_KEYS: [RetiredKey; 2] = [
    RetiredKey {
        key: "docs.sources",
        field: "docs_source_move",
        receipt: |config| config.docs_move.as_ref(),
        value: |snapshot| snapshot.get("docs")?.get("sources"),
    },
    RetiredKey {
        key: "extra_instructions",
        field: "extra_instructions_move",
        receipt: |config| config.instructions_move.as_ref(),
        value: |snapshot| snapshot.get("extra_instructions"),
    },
];

pub(crate) fn move_notices(startup: &Config) -> Option<MoveNotices> {
    let path = &startup.source.as_ref()?.path;
    match read_state(path) {
        Ok(state) => {
            let snapshot = std::str::from_utf8(&state.bytes)
                .ok()
                .and_then(|text| toml::from_str::<toml::Table>(text).ok());
            Some(move_notices_from_snapshot(startup, path, snapshot.as_ref()))
        }
        Err(error) if error.code == ErrorCode::InputLimit => Some(unapplied_moves(startup, path)),
        Err(_) => None,
    }
}

fn unapplied_moves(startup: &Config, path: &Path) -> MoveNotices {
    RETIRED_KEYS.map(|descriptor| {
        let notice = (descriptor.receipt)(startup)
            .and_then(|receipt| receipt.not_applied_notice(descriptor.key, path));
        (descriptor.field, notice)
    })
}

fn move_notices_from_snapshot(
    startup: &Config,
    path: &Path,
    snapshot: Option<&toml::Table>,
) -> MoveNotices {
    RETIRED_KEYS.map(|descriptor| {
        let notice = || {
            (descriptor.receipt)(startup)?.notice(
                descriptor.key,
                path,
                (descriptor.value)(snapshot?)?,
            )
        };
        (descriptor.field, notice())
    })
}

// Deserialize independent views of the same syntax tree so a strict config
// rejection cannot erase a retired-key notice or lose the original error span.
fn inspect_snapshot(bytes: &[u8], path: &Path) -> (Option<toml::Table>, Result<Config, String>) {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return (None, Err("The file is not valid UTF-8".to_owned()));
    };
    let (snapshot, decoded) = match toml::de::DeTable::parse(text) {
        Ok(tree) => (
            toml::Table::deserialize(toml::de::Deserializer::from(tree.clone())).ok(),
            Config::decode_tree(tree),
        ),
        Err(error) => (None, Err(error)),
    };
    let config = Config::validate_decoded(text, decoded)
        .map(|config| resolve_saved_paths(config, path))
        .map_err(|error| error.to_string());
    (snapshot, config)
}

/// In-memory, owner-local key. The private session binder never leaves Core.
#[derive(Clone, Copy)]
pub(crate) struct DefinitionIdKey([u8; 32]);

impl DefinitionIdKey {
    pub(crate) fn new() -> Self {
        let mut key = [0; 32];
        for half in key.as_chunks_mut::<16>().0 {
            half.copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        }
        Self(key)
    }

    fn project(self, values: &mut Value, config: &Config) {
        for (name, connection) in &config.connections {
            let definition = if let Some(agent) = &connection.agent {
                agent.definition_digest(name)
            } else {
                sha256_hex(
                    serde_json::to_vec(&("model-definition-v1", name, connection))
                        .expect("connection definition serializes"),
                )
            };
            values["connections"][name]["definition_id"] = json!(self.id(definition.as_bytes()));
        }
    }

    fn id(self, message: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        // HMAC-SHA-256 with a fixed size key and SHA-256's 64-byte block.
        let mut inner = [0x36; 64];
        let mut outer = [0x5c; 64];
        for (i, byte) in self.0.into_iter().enumerate() {
            inner[i] ^= byte;
            outer[i] ^= byte;
        }
        let inner = Sha256::new()
            .chain_update(inner)
            .chain_update(message)
            .finalize();
        crate::digest::finish_sha256_hex(Sha256::new().chain_update(outer).chain_update(inner))
    }
}

/// Blocking read used by `config.get`; the key is unique to the serving owner.
pub(crate) fn read_owner(
    startup: &Config,
    key: DefinitionIdKey,
    revision: &mut SettingsRevision,
) -> Result<Value, ApiError> {
    read_with_key(startup, Some((key, revision)))
}

pub fn read(startup: &Config) -> Result<Value, ApiError> {
    read_with_key(startup, None)
}

fn read_with_key(
    startup: &Config,
    owner: Option<(DefinitionIdKey, &mut SettingsRevision)>,
) -> Result<Value, ApiError> {
    let loaded = &startup.current();
    let source = loaded.source.as_ref().ok_or_else(no_source)?;
    let state = read_state(&source.path).map_err(|mut error| {
        if error.code == ErrorCode::InputLimit
            && let Some(details) = &mut error.details
        {
            for (field, notice) in unapplied_moves(startup, &source.path) {
                if let Some(notice) = notice {
                    details[field] = json!(notice);
                }
            }
        }
        error
    })?;
    let (snapshot, parsed) = inspect_snapshot(&state.bytes, &source.path);
    let (mut loaded_values, loaded_hidden) = view(loaded);
    if let Some((key, _)) = owner.as_ref() {
        key.project(&mut loaded_values, loaded);
    }
    let credentials_path = crate::credential_store::path_beside(&source.path);
    let stored = crate::credential_store::inspect(&credentials_path);
    let stored_names = stored.names.as_ref().ok();
    let key_sources = |config: &Config| {
        let mut sources = Map::new();
        for (name, connection) in &config.connections {
            let present = stored_names.is_some_and(|names| names.contains(name));
            let source = connection.key_source(|var| std::env::var(var).ok(), present);
            sources.insert(name.clone(), json!(source));
        }
        Value::Object(sources)
    };
    let mut environment = Map::new();
    for connection in loaded.connections.values() {
        if let Some(name) = connection
            .api_key_env
            .as_deref()
            .filter(|name| !looks_like_credential(name))
        {
            environment.insert(
                name.to_owned(),
                json!(crate::config_setup::credential_set(name)),
            );
        }
    }
    let effective_fields = fields(loaded);
    let saved_fields = parsed.as_ref().ok().map(fields);
    let field_state = project_field_state(&effective_fields, saved_fields.as_ref(), |name| {
        let when = applies_at(name);
        (when, startup_consumer(name, when))
    });
    let differing_fields = saved_fields.as_ref().map(|_| {
        field_state
            .iter()
            .filter_map(|(name, state)| (state.pending_in_file == Some(true)).then_some(name))
            .collect::<Vec<_>>()
    });
    let has_unadopted_changes = saved_fields.as_ref().map(|_| {
        field_state
            .values()
            .any(|state| state.pending_in_file == Some(true) && is_live(state.applies_at))
    });
    let clients = startup.live_connections.clients(startup);
    let capture = clients.startup_embedding();
    let embedding_connection = capture.name.as_ref().map(|name| {
        let leaves = |definition: Option<&Connection>| {
            let mut out = Fields::default();
            if let Some(definition) = definition {
                connection_fields(&mut out, name, definition);
            }
            out.0
        };
        let initial = leaves(capture.selection.as_ref().map(|selection| &selection.definition));
        let saved = parsed.as_ref().ok().map(|config| leaves(config.connections.get(name)));
        let mut values = Map::new();
        for leaf in initial.values() {
            insert_nested(&mut values, &leaf.path[2..], shown(leaf).0);
        }
        let states = project_field_state(&initial, saved.as_ref(), |_| {
            (ConfigAppliesAt::Start, Some(ConfigStartupConsumer::Owner))
        });
        json!({"name": name, "values": capture.selection.as_ref().map(|_| values), "field_state": states})
    });
    let loaded_hash = source.content_hash.as_deref();
    let file_hash = state.present.then_some(state.hash.as_str());
    let (file_values, file_hidden, error) = match &parsed {
        Ok(config) => {
            let (mut values, hidden) = view(config);
            if let Some((key, _)) = owner.as_ref() {
                key.project(&mut values, config);
            }
            (values, hidden, Value::Null)
        }
        Err(message) => (Value::Null, Vec::new(), json!(message)),
    };
    let file_sources = parsed.as_ref().map_or(Value::Null, key_sources);
    let mut result = json!({
        "config_path": source.path,
        "loaded": {
            "present": source.present,
            "content_hash": loaded_hash,
            "values": loaded_values,
            "redacted_fields": loaded_hidden,
            // Presence in the owner's own environment; never the value.
            "credential_env_set": environment,
            // Where each connection's key comes from now: "env", "stored" or "none".
            "credential_source": key_sources(loaded),
        },
        "file": {
            "present": state.present,
            "content_hash": state.hash,
            "valid": parsed.is_ok(),
            "error": error,
            "values": file_values,
            "redacted_fields": file_hidden,
            "credential_source": file_sources,
        },
        // The stored-key file beside the configuration; its values are never read out.
        "credentials_file": {
            "path": credentials_path,
            "present": stored.present,
            "valid": stored.names.is_ok(),
            "error": stored.names.as_ref().err().map(ToString::to_string),
            "warning": stored.warning,
        },
        "differs": loaded_hash != file_hash,
        "differing_fields": differing_fields,
        "field_state": field_state,
        "embedding_connection": embedding_connection,
        "has_unadopted_changes": has_unadopted_changes,
        "restart": {"all_fields_require_restart": false},
    });
    if let Some((_, revision)) = owner {
        result["settings_precondition"] = json!(revision.observe(&state));
    }
    for (field, notice) in move_notices_from_snapshot(startup, &source.path, snapshot.as_ref()) {
        result[field] = json!(notice);
    }
    Ok(result)
}
/// The connection as the configuration file holds it now, and whether the file parses.
/// Blocking.
pub(crate) fn saved_connection(path: &Path, name: &str) -> Result<Option<Connection>, ApiError> {
    let state = read_state(path)?;
    connection_from_state(&state, path, name)
}

pub(crate) fn connection_from_state(
    state: &FileState,
    path: &Path,
    name: &str,
) -> Result<Option<Connection>, ApiError> {
    let config = parse_file(&state.bytes, path).map_err(|message| {
        ApiError::new(ErrorCode::ConfigInvalid, message).details(json!({"config_path":path}))
    })?;
    Ok(config.connections.get(name).cloned())
}
fn no_source() -> ApiError {
    ApiError::new(
        ErrorCode::InvalidState,
        "This owner was started without a configuration path",
    )
}
fn changed_names(before: &BTreeMap<String, Leaf>, after: &BTreeMap<String, Leaf>) -> Vec<String> {
    let mut names: Vec<String> = before.keys().chain(after.keys()).cloned().collect();
    names.sort();
    names.dedup();
    names.retain(|name| differs(before.get(name), after.get(name)));
    names
}

fn merge_deltas<'a>(
    saved: &'a [String],
    effective: &'a [String],
) -> impl Iterator<Item = (&'a String, bool, bool)> {
    use std::cmp::Ordering::*;
    let mut saved = saved.iter().peekable();
    let mut effective = effective.iter().peekable();
    std::iter::from_fn(move || match (saved.peek(), effective.peek()) {
        (None, None) => None,
        (Some(a), Some(b)) => match a.cmp(b) {
            Less => saved.next().map(|name| (name, true, false)),
            Greater => effective.next().map(|name| (name, false, true)),
            Equal => {
                effective.next();
                saved.next().map(|name| (name, true, true))
            }
        },
        (Some(_), None) => saved.next().map(|name| (name, true, false)),
        (None, Some(_)) => effective.next().map(|name| (name, false, true)),
    })
}

fn differs(before: Option<&Leaf>, after: Option<&Leaf>) -> bool {
    let old = before.map_or(&Value::Null, |leaf| &leaf.value);
    let new = after.map_or(&Value::Null, |leaf| &leaf.value);
    let nothing = |value: &Value| value.is_null() || value.as_object().is_some_and(Map::is_empty);
    old != new && !(nothing(old) && nothing(new))
}
fn project_field_state<'a>(
    effective: &'a BTreeMap<String, Leaf>,
    saved: Option<&'a BTreeMap<String, Leaf>>,
    policy: impl Fn(&str) -> (ConfigAppliesAt, Option<ConfigStartupConsumer>),
) -> BTreeMap<&'a String, ConfigFieldState> {
    effective
        .keys()
        .chain(saved.iter().flat_map(|fields| fields.keys()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|name| {
            let (applies_at, startup_consumer) = policy(name);
            let pending_in_file =
                saved.and_then(|saved| pending_in_file(name, effective.get(name), saved.get(name)));
            (
                name,
                ConfigFieldState {
                    applies_at,
                    startup_consumer,
                    pending_in_file,
                },
            )
        })
        .collect()
}

fn pending_in_file(name: &str, effective: Option<&Leaf>, saved: Option<&Leaf>) -> Option<bool> {
    // The selected data directory can be overridden by the startup caller.
    (name != "data_dir").then(|| differs(effective, saved))
}

/// What a finished `config.set` reports. `fields` holds names only, for the record.
#[derive(Debug)]
pub struct Applied {
    pub result: Value,
    pub written: bool,
    pub applied_to_running_owner: bool,
    pub fields: Vec<String>,
    pub(crate) hint: Option<&'static str>,
}
/// Blocking. Reads, compares the hash, validates the whole result, then replaces the file.
pub fn apply(
    path: &Path,
    expected_hash: &str,
    changes: &[ConfigChange],
) -> Result<Applied, ApiError> {
    apply_with(path, expected_hash, changes, |_| Ok(()))
}
/// `before_replace` runs with the finished temporary file; tests fail or race it here.
pub fn apply_with(
    path: &Path,
    expected_hash: &str,
    changes: &[ConfigChange],
    before_replace: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Result<Applied, ApiError> {
    apply_with_replace(path, expected_hash, changes, before_replace, replace_file)
}
/// `replace` takes (temporary, target, target exists); tests return OS failures from it.
pub fn apply_with_replace(
    path: &Path,
    expected_hash: &str,
    changes: &[ConfigChange],
    before_replace: impl FnOnce(&Path) -> std::io::Result<()>,
    replace: impl FnOnce(&Path, &Path, bool) -> std::io::Result<()>,
) -> Result<Applied, ApiError> {
    apply_runtime(
        path,
        Some(expected_hash),
        Some(changes),
        before_replace,
        replace,
        None,
        None,
    )
}

/// One observed saved-file stamp and a random, owner-local revision. The stamp
/// is never exposed through the token (the file may contain secrets).
pub(crate) struct SettingsRevision {
    token: uuid::Uuid,
    file: Option<(bool, String)>,
}

impl Default for SettingsRevision {
    fn default() -> Self {
        Self {
            token: uuid::Uuid::new_v4(),
            file: None,
        }
    }
}

impl SettingsRevision {
    fn observe(&mut self, state: &FileState) -> uuid::Uuid {
        if !self
            .file
            .as_ref()
            .is_some_and(|(present, hash)| *present == state.present && *hash == state.hash)
        {
            self.advance();
            self.file = Some((state.present, state.hash.clone()));
        }
        self.token
    }

    pub(crate) fn advance(&mut self) {
        self.token = uuid::Uuid::new_v4();
    }

    pub(crate) fn check(&mut self, token: &str, state: &FileState) -> Result<(), ApiError> {
        if uuid::Uuid::parse_str(token).ok() == Some(self.observe(state)) {
            Ok(())
        } else {
            Err(settings_changed())
        }
    }
}

pub(crate) fn settings_changed() -> ApiError {
    ApiError::new(
        ErrorCode::OperationConflict,
        "Settings changed; reopen the action",
    )
    .details(json!({"reason":"target_changed", "request_may_have_been_applied":false}))
}

pub(crate) fn apply_live(
    path: &Path,
    expected_hash: Option<&str>,
    changes: Option<&[ConfigChange]>,
    loaded: &Config,
    clients: &crate::model::http::HttpClients,
    settings: Option<(Option<&str>, &mut SettingsRevision)>,
) -> Result<Applied, ApiError> {
    apply_runtime(
        path,
        expected_hash,
        changes,
        |_| Ok(()),
        replace_file,
        Some((loaded, clients)),
        settings,
    )
}

fn apply_runtime(
    path: &Path,
    expected_hash: Option<&str>,
    changes: Option<&[ConfigChange]>,
    before_replace: impl FnOnce(&Path) -> std::io::Result<()>,
    replace: impl FnOnce(&Path, &Path, bool) -> std::io::Result<()>,
    runtime: Option<(&Config, &crate::model::http::HttpClients)>,
    mut settings: Option<(Option<&str>, &mut SettingsRevision)>,
) -> Result<Applied, ApiError> {
    let state = read_state(path)?;
    if let Some((token, revision)) = &mut settings {
        revision.observe(&state);
        if let Some(token) = token {
            revision.check(token, &state)?;
        }
    }
    if expected_hash.is_some_and(|expected| state.hash != expected) {
        return Err(conflict(&state.hash));
    }
    let text = std::str::from_utf8(&state.bytes).map_err(|_| {
        ApiError::new(
            ErrorCode::ConfigInvalid,
            "The configuration file is not valid UTF-8; fix it by hand first",
        )
        .details(json!({"written":false}))
    })?;
    let owner = runtime.map(|(loaded, clients)| loaded.with_generation(&clients.snapshot()));
    let mut plan = changes.map(parse_edits).transpose()?;
    let saved_candidate = plan
        .as_deref_mut()
        .map(|edits| edit_saved(text, edits, owner.as_ref()))
        .transpose()?;
    let edited = saved_candidate.as_deref().unwrap_or(text);
    // A bigger file could no longer be read back here, which would lock this out.
    if edited.len() as u64 > MAX_FILE_BYTES {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            format!(
                "The changed configuration would exceed {MAX_FILE_BYTES} bytes; nothing was written"
            ),
        )
        .details(json!({"written":false})));
    }
    let after = parse_candidate(edited.as_bytes(), path)?;
    let written = edited != text
        && (runtime.is_none()
            || toml::from_str::<toml::Value>(text).ok()
                != toml::from_str::<toml::Value>(edited).ok());
    let edited = if written { edited } else { text };
    let after_fields = fields(&after);
    let before_fields = plan
        .as_ref()
        .and_then(|_| parse_file(&state.bytes, path).ok())
        .as_ref()
        .map(fields);
    let empty = BTreeMap::new();
    let disk_names = plan
        .as_ref()
        .map(|_| changed_names(before_fields.as_ref().unwrap_or(&empty), &after_fields))
        .unwrap_or_default();
    let mut owner_fields = BTreeMap::new();
    let mut effective_fields = BTreeMap::new();
    let mut effective_names = Vec::new();
    let mut candidate = None;
    if let (Some((loaded, _)), Some(owner)) = (runtime, owner.as_ref()) {
        validate_required_connections(owner, &after)?;
        let mut effective = match &plan {
            Some(edits) => {
                let staged = stage_live(owner, edits, path)?;
                validate_required_connections(owner, &staged)?;
                staged
            }
            None => after,
        };
        for connection in effective.connections.values_mut() {
            connection.credentials_file = Some(crate::credential_store::path_beside(path));
            connection.stored_keys = loaded.stored_keys.clone();
        }
        owner_fields = fields(owner);
        effective_fields = fields(&effective);
        effective_names = changed_names(&owner_fields, &effective_fields);
        if plan.is_none() {
            effective_names.retain(|name| name != "data_dir");
        }
        candidate = Some(effective);
    }
    let mut hints = StartupHints::default();
    let mut applied = false;
    let mut entries = Vec::new();
    let mut names = Vec::new();
    for (name, saved, effective) in merge_deltas(&disk_names, &effective_names) {
        let when = applies_at(name);
        let live = is_live(when) && effective;
        if !saved && !live && plan.is_some() {
            continue;
        }
        let consumer = runtime.and_then(|_| startup_consumer(name, when));
        let restart_required = consumer.is_some()
            && pending_in_file(name, owner_fields.get(name), after_fields.get(name)) == Some(true);
        if restart_required {
            hints.record(consumer);
        }
        applied |= live;
        let pair = if saved {
            (
                before_fields.as_ref().map(|all| all.get(name)),
                after_fields.get(name),
            )
        } else {
            (Some(owner_fields.get(name)), effective_fields.get(name))
        };
        names.push(name.clone());
        entries.push(ChangeRow::new(
            name,
            pair,
            runtime.map(|_| Activation {
                live,
                consumer,
                restart_required,
            }),
        ));
    }
    let mut receipt = EditReceipt {
        config_path: path,
        written,
        previous_hash: &state.hash,
        content_hash: sha256_hex(edited),
        changes: entries,
        restart_required: runtime.map_or(written, |_| hints.owner || hints.tui),
        applied_to_running_owner: applied,
        warning: None,
    };
    // Checked before the replace: a saved outcome must never hide a finished write.
    if serde_json::to_vec(&receipt).map_or(usize::MAX, |bytes| bytes.len()) > MAX_RESULT_BYTES {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "This change would report more than the result bound; nothing was written. Change fewer fields at once",
        )
        .details(json!({"written":false})));
    }
    if written && state.read_only {
        return Err(ApiError::new(
            ErrorCode::IoFailed,
            "The configuration file is read-only; nothing was written",
        )
        .details(json!({"config_path":path,"written":false})));
    }
    if written {
        receipt.warning = replace_observed(
            path,
            &state,
            edited.as_bytes(),
            before_replace,
            replace,
            |current| {
                if let Some((token, revision)) = &mut settings {
                    revision.observe(current);
                    if let Some(token) = token {
                        revision.check(token, current)?;
                    }
                }
                Ok(())
            },
        )?;
    }
    if let (Some((_, clients)), Some(candidate)) = (runtime, candidate)
        && applied
    {
        if !written {
            let current = read_state(path)?;
            if let Some((token, revision)) = &mut settings {
                revision.observe(&current);
                if let Some(token) = token {
                    revision.check(token, &current)?;
                }
            }
            if current.hash != state.hash {
                return Err(conflict(&current.hash));
            }
        }
        clients.adopt(&candidate);
    }
    Ok(Applied {
        result: json!(receipt),
        written,
        applied_to_running_owner: applied,
        fields: names,
        hint: hints.hint(),
    })
}
fn parse_candidate(bytes: &[u8], path: &Path) -> Result<Config, ApiError> {
    parse_file(bytes, path).map_err(|message| {
        ApiError::new(ErrorCode::ConfigInvalid, message)
            .hint("Nothing was written or adopted. Correct the value; the whole file must pass the same rules as config check")
            .details(json!({"written": false}))
    })
}

fn validate_required_connections(owner: &Config, candidate: &Config) -> Result<(), ApiError> {
    for name in [
        owner.default_connection.as_deref(),
        owner.embedding.connection.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if !candidate.connections.contains_key(name) {
            return Err(ApiError::new(
                ErrorCode::ConfigInvalid,
                "Cannot remove the default or embedding connection",
            )
            .details(json!({"written": false})));
        }
    }
    Ok(())
}

fn stage_live(owner: &Config, edits: &[ParsedEdit<'_>], path: &Path) -> Result<Config, ApiError> {
    #[derive(Serialize)]
    struct Live<'a> {
        default_connection: &'a Option<String>,
        default_model: &'a Option<String>,
        connections: &'a BTreeMap<String, Connection>,
    }
    let staging_error = || {
        ApiError::new(
            ErrorCode::InvalidState,
            "Cannot stage the effective configuration",
        )
    };
    let mut doc: DocumentMut = toml::to_string(&Live {
        default_connection: &owner.default_connection,
        default_model: &owner.default_model,
        connections: &owner.connections,
    })
    .map_err(|_| staging_error())?
    .parse()
    .map_err(|_| staging_error())?;
    // Canonical staging has no formatting to preserve. Inline nested maps allow
    // the same editor to replace or unset them as a single explicitly named value.
    if let Some(connections) = doc.get_mut("connections").and_then(Item::as_table_mut) {
        for (_, item) in connections.iter_mut() {
            if let Some(table) = item.as_table_mut() {
                for (_, item) in table.iter_mut() {
                    if item.is_table() {
                        *item = std::mem::take(item)
                            .into_value()
                            .map_err(|_| staging_error())?
                            .into();
                    }
                }
            }
        }
    }
    for edit in edits {
        if is_live(applies_at(&edit.name)) {
            edit.apply(&mut doc, true)?;
        }
    }
    parse_candidate(doc.to_string().as_bytes(), path)
}

fn applies_at(name: &str) -> ConfigAppliesAt {
    use ConfigAppliesAt::*;
    match name {
        "default_connection" | "default_model" => Creation,
        "connections" => NextRun,
        _ if name.starts_with("connections.") => NextRun,
        _ => Start,
    }
}

fn startup_consumer(field: &str, when: ConfigAppliesAt) -> Option<ConfigStartupConsumer> {
    (when == ConfigAppliesAt::Start).then_some(if field.starts_with("ui.") {
        ConfigStartupConsumer::Tui
    } else {
        ConfigStartupConsumer::Owner
    })
}

fn is_live(when: ConfigAppliesAt) -> bool {
    matches!(
        when,
        ConfigAppliesAt::Creation | ConfigAppliesAt::NextRun | ConfigAppliesAt::NextTurn
    )
}

/// Compare every classified definition field, including secrets, without emitting it.
pub(crate) fn same_connection(a: &Connection, b: &Connection) -> bool {
    // Spill and catalog filters are read from the snapshot by Control,
    // not by the HTTP client.
    let mut left_connection = a.clone();
    let mut right_connection = b.clone();
    left_connection.spill = None;
    right_connection.spill = None;
    left_connection.models = Default::default();
    right_connection.models = Default::default();
    let mut left = Fields::default();
    let mut right = Fields::default();
    connection_fields(&mut left, "connection", &left_connection);
    connection_fields(&mut right, "connection", &right_connection);
    changed_names(&left.0, &right.0).is_empty()
}

#[derive(Serialize)]
struct EditReceipt<'a> {
    config_path: &'a Path,
    written: bool,
    previous_hash: &'a str,
    content_hash: String,
    changes: Vec<ChangeRow<'a>>,
    restart_required: bool,
    applied_to_running_owner: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<&'static str>,
}

#[derive(Serialize)]
struct ChangeRow<'a> {
    field: &'a str,
    sensitive: bool,
    restart_required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    applied_to_running_owner: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    startup_consumer: Option<Option<ConfigStartupConsumer>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<Value>,
}

struct Activation {
    live: bool,
    consumer: Option<ConfigStartupConsumer>,
    restart_required: bool,
}

impl<'a> ChangeRow<'a> {
    fn new(
        field: &'a str,
        (before, after): (Option<Option<&Leaf>>, Option<&Leaf>),
        activation: Option<Activation>,
    ) -> Self {
        let project = |leaf: Option<&Leaf>| leaf.map_or((Value::Null, false), shown);
        let previous = before.map(project);
        let (value, hidden) = project(after);
        let sensitive = hidden || previous.as_ref().is_some_and(|(_, hidden)| *hidden);
        Self {
            field,
            sensitive,
            restart_required: activation
                .as_ref()
                .is_none_or(|activation| activation.restart_required),
            applied_to_running_owner: activation.as_ref().map(|activation| activation.live),
            startup_consumer: activation.map(|activation| activation.consumer),
            previous: if sensitive {
                None
            } else {
                previous.map(|(value, _)| value)
            },
            value: (!sensitive).then_some(value),
        }
    }
}

#[derive(Default)]
struct StartupHints {
    owner: bool,
    tui: bool,
}
impl StartupHints {
    fn record(&mut self, consumer: Option<ConfigStartupConsumer>) {
        self.owner |= consumer == Some(ConfigStartupConsumer::Owner);
        self.tui |= consumer == Some(ConfigStartupConsumer::Tui);
    }
    fn hint(&self) -> Option<&'static str> {
        match (self.owner, self.tui) {
            (true, true) => {
                Some("Restart the owner and reopen the TUI to apply their saved startup settings.")
            }
            (true, false) => Some("Restart the owner to apply its saved startup settings."),
            (false, true) => Some("Reopen the TUI to apply its saved startup settings."),
            (false, false) => None,
        }
    }
}
pub(crate) fn conflict(current: &str) -> ApiError {
    ApiError::precondition_changed("hash", Some(json!(current)),
        "The configuration file changed since it was read; nothing was written")
        .hint("Read shellboy config get again, review the current values, and repeat the change with its content_hash and a new operation ID")
}

fn change_error(index: usize, message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::InvalidArgument, message)
        .details(json!({"change_index":index,"written":false}))
}
/// `field` must be safe to return: a name in the path is reported by its parent.
fn refused_name(index: usize, field: &str) -> ApiError {
    ApiError::new(
        ErrorCode::InvalidArgument,
        format!("{field} takes a name, and this value looks like a credential; it was not written and is not shown"),
    )
    .hint("Put the credential in the environment and set the variable's name here. If this really is a name, edit the file by hand and run shellboy config check")
    .details(json!({"reason":"credential_value_refused","change_index":index,"field":field,"written":false}))
}
fn has_placeholder(value: &Value) -> bool {
    match value {
        Value::String(text) => text.contains(REDACTED_MARK),
        Value::Array(items) => items.iter().any(has_placeholder),
        Value::Object(entries) => entries
            .iter()
            .any(|(key, item)| key.contains(REDACTED_MARK) || has_placeholder(item)),
        _ => false,
    }
}
fn has_credential_key(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().any(has_credential_key),
        Value::Object(entries) => entries
            .iter()
            .any(|(key, item)| looks_like_credential(key) || has_credential_key(item)),
        _ => false,
    }
}
fn check_names(path: &[String], value: &Value, index: usize) -> Result<(), ApiError> {
    if let Some(at) = path.iter().position(|part| looks_like_credential(part)) {
        let parent = if at == 0 {
            "The field path".to_owned()
        } else {
            field_name(&path[..at])
        };
        return Err(refused_name(index, &parent));
    }
    let name = field_name(path);
    if has_credential_key(value) {
        return Err(refused_name(index, &name));
    }
    let parts: Vec<&str> = path.iter().map(String::as_str).collect();
    let refuse = |text: &str| {
        if looks_like_credential(text) {
            Err(refused_name(index, &name))
        } else {
            Ok(())
        }
    };
    match parts.as_slice() {
        ["connections", _, "api_key_env" | "api_key_header"] => {
            refuse(value.as_str().unwrap_or_default())
        }
        ["connections", _, "session_header_names"] => {
            for item in value.as_array().into_iter().flatten() {
                refuse(item.as_str().unwrap_or_default())?;
            }
            Ok(())
        }
        ["connections", _] => {
            for (key, inner) in value.as_object().into_iter().flatten() {
                let mut inner_path = path.to_vec();
                inner_path.push(key.clone());
                check_names(&inner_path, inner, index)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}
fn toml_value(value: &Value, index: usize) -> Result<toml_edit::Value, ApiError> {
    Ok(match value {
        Value::Null => {
            return Err(change_error(
                index,
                "TOML has no null; remove the key instead",
            ));
        }
        Value::Bool(flag) => (*flag).into(),
        Value::String(text) => text.as_str().into(),
        Value::Number(number) => match (number.as_i64(), number.as_f64()) {
            (Some(integer), _) => integer.into(),
            (None, Some(float)) if number.is_f64() => float.into(),
            _ => {
                return Err(change_error(
                    index,
                    "The number is outside TOML's integer range",
                ));
            }
        },
        Value::Array(items) => {
            let mut array = toml_edit::Array::new();
            for item in items {
                array.push(toml_value(item, index)?);
            }
            array.into()
        }
        Value::Object(entries) => {
            let mut table = InlineTable::new();
            for (key, item) in entries {
                table.insert(key, toml_value(item, index)?);
            }
            table.into()
        }
    })
}
fn is_connection(path: &[String]) -> bool {
    path.len() == 2 && path[0] == "connections"
}
/// The table holding `path`'s last key; `create` adds missing tables on the way.
fn parent_table<'a>(
    doc: &'a mut DocumentMut,
    path: &[String],
    create: bool,
    index: usize,
) -> Result<Option<&'a mut dyn TableLike>, ApiError> {
    let mut current: &mut dyn TableLike = doc.as_table_mut();
    for part in &path[..path.len() - 1] {
        if !current.contains_key(part) {
            if !create {
                return Ok(None);
            }
            let mut table = Table::new();
            table.set_implicit(true);
            current.insert(part, Item::Table(table));
        }
        current = current
            .get_mut(part)
            .and_then(Item::as_table_like_mut)
            .ok_or_else(|| {
                change_error(index, "A parent of this field is not a table in the file")
            })?;
    }
    Ok(Some(current))
}
fn set_field(
    doc: &mut DocumentMut,
    path: &[String],
    value: &Value,
    index: usize,
    replace_saved_connection: bool,
) -> Result<(), ApiError> {
    let last = path.last().expect("parsed fields have a part");
    let header = (path.len() == 1 && !doc.as_table().contains_key(last))
        .then(|| file_header(doc))
        .flatten();
    let parent = parent_table(doc, path, true, index)?.expect("created");
    let old = parent.get(last).and_then(Item::as_array_of_tables);
    if let Some(rows) = value.as_array().filter(|rows| {
        old.is_some() || (!rows.is_empty() && rows.iter().all(|row| row["name"].is_string()))
    }) {
        let mut tables = toml_edit::ArrayOfTables::new();
        for row in rows {
            let name = row["name"]
                .as_str()
                .ok_or_else(|| change_error(index, "Expected a table with a name"))?;
            let fields = row.as_object().expect("named object");
            let mut table = old
                .and_then(|tables| {
                    tables
                        .iter()
                        .find(|table| table.get("name").and_then(Item::as_str) == Some(name))
                })
                .cloned()
                .unwrap_or_default();
            let removed: Vec<_> = table
                .iter()
                .filter(|(key, _)| !fields.contains_key(*key))
                .map(|(key, _)| key.to_owned())
                .collect();
            for key in removed {
                table.remove(&key);
            }
            for (key, json) in fields {
                let mut value = toml_value(json, index)?;
                if let Some(existing) = table.get(key).and_then(Item::as_value) {
                    *value.decor_mut() = existing.decor().clone();
                }
                table.insert(key, Item::Value(value));
            }
            tables.push(table);
        }
        if tables.is_empty() {
            parent.remove(last);
        } else {
            parent.insert(last, Item::ArrayOfTables(tables));
        }
        return Ok(());
    }
    match parent.get_mut(last) {
        Some(Item::Value(existing)) => {
            let mut new = toml_value(value, index)?;
            *new.decor_mut() = existing.decor().clone();
            *existing = new;
        }
        Some(existing) if replace_saved_connection => {
            let toml_edit::Value::InlineTable(table) = toml_value(value, index)? else {
                unreachable!("object is an inline table");
            };
            let mut table = table.into_table();
            if let Some(previous) = existing.as_table() {
                *table.decor_mut() = previous.decor().clone();
                table.set_position(previous.position());
            }
            *existing = Item::Table(table);
        }
        Some(_) => {
            return Err(change_error(
                index,
                "This field is a table in the file; set its fields one by one",
            ));
        }
        None if is_connection(path) && value.is_object() => {
            let mut table = Table::new();
            for (key, item) in value.as_object().into_iter().flatten() {
                table.insert(key, Item::Value(toml_value(item, index)?));
            }
            parent.insert(last, Item::Table(table));
        }
        None => {
            parent.insert(last, Item::Value(toml_value(value, index)?));
            if let (Some(header), Some(mut key)) = (header, parent.key_mut(last)) {
                key.leaf_decor_mut().set_prefix(header);
            }
        }
    }
    Ok(())
}
/// A root key prints before every table. With no root key yet, the file's opening
/// comment (up to a blank line) stays above it instead of ending up below it.
fn file_header(doc: &mut DocumentMut) -> Option<String> {
    let has_root_key = doc
        .as_table()
        .iter()
        .any(|(_, item)| item.is_value() || item.as_table().is_some_and(Table::is_dotted));
    if has_root_key {
        return None;
    }
    let mut first = None;
    next_position(doc.as_table(), None, &mut first);
    let Some(table) = first.and_then(|at| table_at(doc.as_table_mut(), at)) else {
        let trailing = doc.trailing().as_str().unwrap_or_default().to_owned();
        if !trailing.contains('#') {
            return None;
        }
        doc.set_trailing("");
        return Some(trailing);
    };
    let prefix = table.decor().prefix()?.as_str()?.to_owned();
    let (head, rest) = prefix.rsplit_once("\n\n")?;
    let rest = format!("\n{rest}");
    table.decor_mut().set_prefix(rest);
    Some(format!("{head}\n\n"))
}
fn remove_field(doc: &mut DocumentMut, path: &[String], index: usize) -> Result<(), ApiError> {
    let last = path.last().expect("parsed fields have a part");
    let position = owning_position(doc, path);
    let Some(parent) = parent_table(doc, path, false, index)? else {
        return Ok(());
    };
    match parent.get(last) {
        None => return Ok(()),
        Some(Item::Value(_)) => {}
        Some(_) if is_connection(path) => {
            parent.remove(last);
            return Ok(());
        }
        Some(_) => {
            return Err(change_error(
                index,
                "This field is a table in the file; remove its fields one by one",
            ));
        }
    }
    let keys: Vec<String> = parent.iter().map(|(key, _)| key.to_owned()).collect();
    let next = keys
        .iter()
        .skip_while(|key| *key != last)
        .skip(1)
        .find(|key| parent.get(key).is_some_and(Item::is_value))
        .cloned();
    let comment = parent
        .key(last)
        .and_then(|key| key.leaf_decor().prefix())
        .and_then(|prefix| prefix.as_str())
        .filter(|prefix| prefix.contains('#'))
        .map(str::to_owned);
    parent.remove(last);
    // A comment above the key often describes more than this key, so it stays.
    let Some(comment) = comment else {
        return Ok(());
    };
    if let Some(next) = next {
        let Some(mut key) = parent.key_mut(&next) else {
            return Ok(());
        };
        let old = key
            .leaf_decor()
            .prefix()
            .and_then(|prefix| prefix.as_str())
            .unwrap_or_default()
            .to_owned();
        key.leaf_decor_mut().set_prefix(comment + &old);
        return Ok(());
    }
    let mut best = None;
    next_position(doc.as_table(), position, &mut best);
    if let Some(table) = best.and_then(|at| table_at(doc.as_table_mut(), at)) {
        let old = table
            .decor()
            .prefix()
            .and_then(|prefix| prefix.as_str())
            .unwrap_or_default()
            .to_owned();
        table.decor_mut().set_prefix(comment + &old);
    } else {
        let old = doc.trailing().as_str().unwrap_or_default().to_owned();
        doc.set_trailing(comment + &old);
    }
    Ok(())
}
fn owning_position(doc: &DocumentMut, path: &[String]) -> Option<isize> {
    let mut table = Some(doc.as_table());
    let mut position = None;
    for part in &path[..path.len() - 1] {
        table = table
            .and_then(|table| table.get(part))
            .and_then(Item::as_table);
        if let Some(found) = table
            .filter(|table| !table.is_dotted())
            .and_then(Table::position)
        {
            position = Some(found);
        }
    }
    position
}
fn next_position(table: &Table, after: Option<isize>, best: &mut Option<isize>) {
    for (_, item) in table.iter() {
        let Some(table) = item.as_table() else {
            continue;
        };
        if !table.is_implicit()
            && !table.is_dotted()
            && let Some(position) = table.position()
            && after.is_none_or(|after| position > after)
            && best.is_none_or(|best| position < best)
        {
            *best = Some(position);
        }
        next_position(table, after, best);
    }
}
fn table_at(table: &mut Table, position: isize) -> Option<&mut Table> {
    for (_, item) in table.iter_mut() {
        let Some(table) = item.as_table_mut() else {
            continue;
        };
        if !table.is_implicit() && !table.is_dotted() && table.position() == Some(position) {
            return Some(table);
        }
        if let Some(found) = table_at(table, position) {
            return Some(found);
        }
    }
    None
}
/// Comments, order and untouched formatting survive. Pure; no file access.
struct ParsedEdit<'a> {
    index: usize,
    path: Vec<String>,
    name: String,
    value: Option<&'a Value>,
    whole_connection: bool,
}

fn parse_edits(changes: &[ConfigChange]) -> Result<Vec<ParsedEdit<'_>>, ApiError> {
    changes
        .iter()
        .enumerate()
        .map(|(index, change)| {
            let path: Vec<String> = Key::parse(&change.field)
                .map_err(|_| change_error(index, "field must be a TOML dotted key"))?
                .iter()
                .map(|key| key.get().to_owned())
                .collect();
            if path.first().is_some_and(|part| part == "docs") {
                return Err(change_error(
                    index,
                    "Use shellboy docs source commands to change Docs registrations",
                ));
            }
            if path
                .first()
                .is_some_and(|part| part == "extra_instructions")
            {
                return Err(change_error(
                    index,
                    "Use shellboy layer commands to change instructions",
                ));
            }
            Ok(ParsedEdit {
                index,
                name: field_name(&path),
                path,
                value: change.value.as_ref(),
                whole_connection: false,
            })
        })
        .collect()
}

impl ParsedEdit<'_> {
    fn apply(&self, doc: &mut DocumentMut, staging: bool) -> Result<(), ApiError> {
        let path = &self.path;
        let index = self.index;
        if path.first().is_some_and(|part| part == "data_dir") {
            return Err(change_error(
                index,
                "data_dir cannot be changed here: after a restart the owner would open another, possibly empty, data directory. Edit the file by hand and move the data yourself",
            ));
        }
        let Some(value) = self.value else {
            return remove_field(doc, path, index);
        };
        if has_placeholder(value) || path.iter().any(|part| part.contains(REDACTED_MARK)) {
            return Err(ApiError::new(ErrorCode::InvalidArgument,
                "This value is the placeholder config.get shows for a hidden value; writing it would replace the real one, so nothing was written")
                .hint("Send only the fields you are changing, with their real values")
                .details(json!({"reason":"redacted_placeholder_refused","change_index":index,"written":false})));
        }
        check_names(path, value, index)?;
        if staging
            && path.len() > 2
            && path[0] == "connections"
            && doc
                .get("connections")
                .and_then(Item::as_table_like)
                .and_then(|table| table.get(&path[1]))
                .is_none()
        {
            return Err(
                ApiError::new(ErrorCode::ConfigInvalid, "The connection is not in effect")
                    .hint(
                        "Use config adopt first or explicitly set the whole connection definition",
                    )
                    .details(json!({"written": false})),
            );
        }
        set_field(doc, path, value, index, self.whole_connection)
    }
}

pub fn edit_text(text: &str, changes: &[ConfigChange]) -> Result<String, ApiError> {
    edit_saved(text, &mut parse_edits(changes)?, None)
}

fn edit_saved(
    text: &str,
    edits: &mut [ParsedEdit<'_>],
    owner: Option<&Config>,
) -> Result<String, ApiError> {
    let mut doc: DocumentMut = text.parse().map_err(|_| {
        ApiError::new(ErrorCode::ConfigInvalid,
            "The configuration file has a TOML syntax error, so it cannot be edited; fix it by hand first")
            .details(json!({"written":false}))
    })?;
    for edit in edits {
        if is_connection(&edit.path) && edit.value.is_some_and(Value::is_object) {
            let name = &edit.path[1];
            let saved = doc
                .get("connections")
                .and_then(Item::as_table_like)
                .and_then(|connections| connections.get(name));
            if saved.is_some_and(|item| !item.is_value())
                && !owner.is_some_and(|owner| !owner.connections.contains_key(name))
            {
                return Err(change_error(
                    edit.index,
                    "This field is a table in the file; set its fields one by one",
                ));
            }
            edit.whole_connection = true;
        }
        edit.apply(&mut doc, false)?;
    }
    let edited = doc.to_string();
    // The parser normalizes line endings; a consistently CRLF file stays CRLF.
    let crlf = text.contains("\r\n") && text.matches('\n').count() == text.matches("\r\n").count();
    Ok(if crlf {
        edited.replace('\n', "\r\n")
    } else {
        edited
    })
}

/// `ReplaceFileW` without a backup name: the replaced file is gone and the
/// replacement remains under its own name.
const ERROR_UNABLE_TO_MOVE_REPLACEMENT: i32 = 1176;
/// The replaced file survives under a name Windows chose; the replacement remains.
const ERROR_UNABLE_TO_MOVE_REPLACEMENT_2: i32 = 1177;
/// Returns a warning when the file is in place but a replace was interrupted.
pub(crate) fn replace_atomically(
    path: &Path,
    state: &FileState,
    bytes: &[u8],
    before_replace: impl FnOnce(&Path) -> std::io::Result<()>,
    replace: impl FnOnce(&Path, &Path, bool) -> std::io::Result<()>,
) -> Result<Option<&'static str>, ApiError> {
    replace_observed(path, state, bytes, before_replace, replace, |_| Ok(()))
}

fn replace_observed(
    path: &Path,
    state: &FileState,
    bytes: &[u8],
    before_replace: impl FnOnce(&Path) -> std::io::Result<()>,
    replace: impl FnOnce(&Path, &Path, bool) -> std::io::Result<()>,
    observe: impl FnOnce(&FileState) -> Result<(), ApiError>,
) -> Result<Option<&'static str>, ApiError> {
    let target = &state.target;
    let parent = target
        .parent()
        .ok_or_else(|| file_error("The configuration path has no parent directory", path))?;
    if !state.present {
        std::fs::create_dir_all(parent)
            .map_err(|_| file_error("Cannot create the configuration directory", path))?;
    }
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temporary = parent.join(format!(
        ".{name}.pid-{}.{}.tmp",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    let prepared = write_temporary(&temporary, state, bytes)
        .and_then(|()| before_replace(&temporary))
        .map_err(|_| {
            file_error(
                "Cannot write the new configuration; the file is unchanged",
                path,
            )
        })
        .and_then(|()| {
            // The last look shrinks the race with another editor to this one step.
            let again = read_state(path)?;
            observe(&again)?;
            if again.hash != state.hash {
                return Err(conflict(&again.hash));
            }
            Ok(())
        });
    if let Err(error) = prepared {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    let warning = match replace(&temporary, target, state.present) {
        Ok(()) => None,
        Err(error) => {
            let code = error.raw_os_error();
            let result = match code {
                Some(
                    code @ (ERROR_UNABLE_TO_MOVE_REPLACEMENT | ERROR_UNABLE_TO_MOVE_REPLACEMENT_2),
                ) => {
                    // The temporary file may be the only copy: never delete it here.
                    finish_interrupted_replace(path, &temporary, target, code).map(Some)
                }
                _ => {
                    // Every other failure leaves both files under their own names.
                    let _ = std::fs::remove_file(&temporary);
                    Err(crate::atomic_file::file_in_use(&error).unwrap_or_else(|| {
                        file_error(
                            "Cannot replace the configuration file; it is unchanged",
                            path,
                        )
                    }))
                }
            };
            result.map_err(|mut failure| {
                if cfg!(windows)
                    && state.present
                    && let Some(code) = code
                {
                    let details = failure.details.as_mut().expect("replacement error details");
                    details["win32_error"] = json!(code);
                    if let Some(name) = replace_error_name(code) {
                        details["win32_error_name"] = json!(name);
                    }
                }
                failure
            })?
        }
    };
    #[cfg(unix)]
    if let Ok(directory) = std::fs::File::open(parent) {
        // The replace has happened; this only hardens it against power loss.
        let _ = directory.sync_all();
    }
    Ok(warning)
}
fn replace_error_name(code: i32) -> Option<&'static str> {
    Some(match code {
        5 => "ERROR_ACCESS_DENIED",
        32 => "ERROR_SHARING_VIOLATION",
        33 => "ERROR_LOCK_VIOLATION",
        1175 => "ERROR_UNABLE_TO_REMOVE_REPLACED",
        ERROR_UNABLE_TO_MOVE_REPLACEMENT => "ERROR_UNABLE_TO_MOVE_REPLACEMENT",
        ERROR_UNABLE_TO_MOVE_REPLACEMENT_2 => "ERROR_UNABLE_TO_MOVE_REPLACEMENT_2",
        _ => return None,
    })
}

fn finish_interrupted_replace(
    path: &Path,
    temporary: &Path,
    target: &Path,
    code: i32,
) -> Result<&'static str, ApiError> {
    let previous_survives = code == ERROR_UNABLE_TO_MOVE_REPLACEMENT_2;
    if std::fs::rename(temporary, target).is_ok() {
        return Ok(if previous_survives {
            "The replace was interrupted and finished with a plain move. The new file is in place; the previous version remains in the same directory under a name Windows chose, and the file's permissions may differ"
        } else {
            "The replace was interrupted and finished with a plain move. The new file is in place, but its permissions may differ from the previous file's"
        });
    }
    Err(ApiError::new(
        ErrorCode::IoFailed,
        if previous_survives {
            "Replacing the configuration file was interrupted: nothing is at its path. The new contents are in details.recovery_file and the previous version remains in the same directory under a name Windows chose"
        } else {
            "Replacing the configuration file was interrupted: nothing is at its path and the previous version is gone. The new contents are in details.recovery_file"
        },
    )
    .hint("Move details.recovery_file to details.config_path, then restart the owner. Without that, the next owner start finds no configuration at this path")
    .details(json!({
        "reason": "replace_interrupted",
        "config_path": path,
        "recovery_file": temporary,
        "previous_version_survives": previous_survives,
        "written": false,
    })))
}
fn write_temporary(temporary: &Path, state: &FileState, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = crate::atomic_file::create_new(temporary, cfg!(unix) || !state.inherit_mode)?;
    file.write_all(bytes)?;
    #[cfg(unix)]
    if state.present && state.inherit_mode {
        file.set_permissions(std::fs::metadata(&state.target)?.permissions())?;
    }
    #[cfg(not(unix))]
    let _ = state;
    file.sync_all()
}
/// Windows `ReplaceFileW` keeps the replaced file's ACL and attributes, which a
/// rename would lose. Errors 1176 and 1177 mean it stopped midway and the target is
/// no longer at its path; every other error leaves both files under their own names.
#[cfg(windows)]
pub fn replace_file(temporary: &Path, target: &Path, present: bool) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    if !present {
        return std::fs::rename(temporary, target);
    }
    let wide = |path: &Path| -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let (target, temporary) = (wide(target), wide(temporary));
    // SAFETY: both paths are NUL-terminated and outlive the call; the other
    // pointers are the documented optional nulls.
    let replaced = unsafe {
        windows_sys::Win32::Storage::FileSystem::ReplaceFileW(
            target.as_ptr(),
            temporary.as_ptr(),
            std::ptr::null(),
            0,
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    if replaced == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}
#[cfg(not(windows))]
pub fn replace_file(temporary: &Path, target: &Path, _present: bool) -> std::io::Result<()> {
    std::fs::rename(temporary, target)
}

#[cfg(test)]
#[test]
fn config_projection_distinguishes_environment_declarations_from_secret_literals() {
    let config = Config::parse(
        r#"
[connections.proxy]
base_url = 'https://example.invalid/v1'
headers = { X-Proxy-Token = { env = 'PROXY_TOKEN_NAME' } }
extra_body = { literal = { env = 'LITERAL_NOT_A_DECLARATION' } }
extra_body_env = { context = { env = 'CONTEXT_NAME' } }
[shell.env]
TOKEN = { env = 'AKIA0123456789ABCDEF' }
"#,
    )
    .unwrap();
    let (shown, _) = view(&config);
    assert_eq!(
        shown["connections"]["proxy"]["headers"]["X-Proxy-Token"],
        json!({"env":"PROXY_TOKEN_NAME"})
    );
    assert_eq!(
        shown["connections"]["proxy"]["extra_body_env"]["context"],
        json!({"env":"CONTEXT_NAME"})
    );
    assert_eq!(
        shown["connections"]["proxy"]["extra_body"]["literal"],
        REDACTED
    );
    assert_eq!(shown["shell"]["env"]["TOKEN"], json!({"env":REDACTED}));
}

#[cfg(test)]
#[test]
fn config_projection_reads_literal_handler_argv_and_scrubs_credential_values() {
    let config = Config::parse(
        r#"
[connections.local]
kind = 'agent'
handler.command = ['fixture tool', '--flag', 'a b', '']
[connections.scrubbed]
kind = 'agent'
handler.command = ['fixture', 'Bearer fixture-test-only']
"#,
    )
    .unwrap();
    let (shown, hidden) = view(&config);
    assert_eq!(
        shown["connections"]["local"]["handler"]["command"],
        json!(["fixture tool", "--flag", "a b", ""])
    );
    assert_eq!(
        shown["connections"]["scrubbed"]["handler"]["command"],
        json!(["fixture", REDACTED])
    );
    assert_eq!(hidden, ["connections.scrubbed.handler.command"]);
}
