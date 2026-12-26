use super::*;

states!(StorageCategory {
    Raw => "raw", ManagedImages => "managed_images", History => "history", Index => "index", All => "all"
});
states!(IndexScope { Threads => "threads", All => "all" });
args!(#[derive(Default)] UsageGetArgs { #[serde(default)] attempt_id: Option<Box<str>>, #[serde(default)] since: Option<Box<str>>, #[serde(default)] since_node_id: Option<Box<str>>, #[serde(default)] until: Option<String>, #[serde(default)] thread_id: Option<Box<str>>, #[serde(default)] run_id: Option<String>, #[serde(default)] turn_id: Option<String>, #[serde(default)] include_children: bool, #[serde(default)] group_by: Option<Box<str>>, #[serde(default)] timezone: Option<Box<str>>, #[serde(default)] limit: Option<u32>, #[serde(default)] cursor: Option<Box<str>> });
args!(ModelListArgs { #[serde(default)] connection: Option<String>, #[serde(default)] thread_id: Option<String> });
args!(IdResolveArgs {
    kind: IdKind,
    prefix: String,
    #[serde(default, skip_serializing_if = "is_false")]
    include_pending_duties: bool
});
args!(#[derive(Default)] IndexArgs { #[serde(default, skip_serializing_if = "Option::is_none")] dimensions: Option<usize>, #[serde(default)] scope: Option<IndexScope>, #[serde(default)] space_id: Option<String>, #[serde(default)] thread_ids: Vec<String>, #[serde(default)] source_ids: Vec<String>, #[serde(default, skip_serializing_if = "Vec::is_empty")] kinds: Vec<String> });
args!(IndexStatusArgs { #[serde(default)] scope: Option<IndexScope>, #[serde(default)] space_id: Option<String>, #[serde(default)] thread_ids: Vec<String>, #[serde(default)] source_ids: Vec<String>, #[serde(default, skip_serializing_if = "is_false")] #[schemars(description = "Also report `coverage_window`: one bounded window of per-source coverage for the selected scope.")] coverage: bool, #[serde(default, skip_serializing_if = "Option::is_none")] #[schemars(description = "`coverage_window.next_cursor` of the previous window; requires `coverage` and the same selection.")] coverage_cursor: Option<String>, #[serde(default = "crate::wire_defaults::default_true", skip_serializing_if = "crate::wire_defaults::is_true")] #[schemars(description = "Default true. False leaves out the inventory counts (`done`, `spaces[].segments`, `spaces[].vector_payload_bytes`, `retained_vector_payload_bytes`, `shrink`), which grow with the indexed history; they are then absent, never 0.")] inventory: bool });
args!(StorageArgs { #[serde(default)] category: Option<StorageCategory> });
args!(StatusArgs { #[serde(default)] memory: bool, #[serde(default)] thread_id: Option<String>, #[serde(default)] run_id: Option<String>, #[serde(default)] since: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] ended_after: Option<String>, #[serde(default)] state: Vec<String>, #[serde(default)] all: bool, #[serde(default = "list_limit")] limit: u32, #[serde(default)] cursor: Option<String> });
// Receipt-free long-poll over the owner's in-memory change clock (#243).
args!(ConfigGetArgs {});
args!(ConfigAdoptArgs {
    expected_hash: String
});
args!(DocsSourceListArgs {});
args!(DocsSourceGetArgs { name: String });
args!(DocsSourceAddArgs {
    name: String,
    path: String
});
args!(DocsSourceUpdateArgs {
    name: String,
    path: String
});
args!(DocsSourceRemoveArgs {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expected_path: Option<String>
});
args!(ConfigSetArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expected_hash: Option<String>,
    changes: Vec<ConfigChange>
});
args!(CredentialsClearArgs {
    connection: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expected_hash: Option<String>
});
args!(OwnerShutdownArgs {
    instance_id: String
});
args!(#[derive(Default)] IndexProbeArgs { #[serde(default, skip_serializing_if = "Option::is_none")] dimensions: Option<usize> });
args!(IndexRemoveArgs {
    space_id: String,
    #[serde(default)]
    dry_run: bool
});
states!(IndexRequeue {
    Automatic => "automatic",
    Paused => "paused",
    AutoHistoryOff => "auto_history_off",
    OtherConfiguration => "other_configuration",
    RebuildInProgress => "rebuild_in_progress",
});
args!(
    #[derive(Default)]
    IndexShrinkArgs {
        #[serde(default)]
        dry_run: bool,
        #[serde(default)]
        cancel: bool,
        #[serde(default)]
        revert: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        requeue: Option<IndexRequeue>
    }
);

/// One named change to the configuration file. `field` is a TOML dotted key;
/// a missing or null `value` removes the key so its default applies again.
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigChange {
    pub field: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

/// The key is write-only: Debug and every reply leave it out.
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CredentialsSetArgs {
    pub connection: String,
    pub value: String,
}

/// Test a saved connection by `connection`, or a candidate that is not saved by
/// `base_url` (with optional `api`, `api_key` or `api_key_env`, `api_key_header`,
/// `ssl_verify`). Exactly one of the two forms.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectionTestArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<crate::Api>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_header: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssl_verify: Option<bool>,
    /// Opt in to one paid synthetic conversation POST after the catalog GET.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_model: Option<String>,
    /// Explicit consent for one tiny reply check on a saved agent connection.
    #[serde(default, skip_serializing_if = "crate::wire_defaults::is_false")]
    pub try_reply: bool,
}

impl IndexStatusArgs {
    /// The index selection the coverage window is scoped to.
    pub fn selection(&self) -> IndexArgs {
        IndexArgs {
            dimensions: None,
            scope: self.scope,
            space_id: self.space_id.clone(),
            thread_ids: self.thread_ids.clone(),
            source_ids: self.source_ids.clone(),
            kinds: Vec::new(),
        }
    }
}

impl From<IndexArgs> for IndexStatusArgs {
    fn from(value: IndexArgs) -> Self {
        Self {
            scope: value.scope,
            space_id: value.space_id,
            thread_ids: value.thread_ids,
            source_ids: value.source_ids,
            coverage: false,
            coverage_cursor: None,
            inventory: true,
        }
    }
}

impl Default for IndexStatusArgs {
    fn default() -> Self {
        IndexArgs::default().into()
    }
}

impl Default for StatusArgs {
    fn default() -> Self {
        Self {
            memory: false,
            thread_id: None,
            run_id: None,
            since: None,
            ended_after: None,
            state: Vec::new(),
            all: false,
            limit: DEFAULT_LIST_LIMIT,
            cursor: None,
        }
    }
}

/// A value may be a header or environment value, so Debug shows only its name.
impl std::fmt::Debug for ConfigChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfigChange")
            .field("field", &self.field)
            .field("value", &self.value.as_ref().map(|_| "[redacted]"))
            .finish()
    }
}

impl std::fmt::Debug for CredentialsSetArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialsSetArgs")
            .field("connection", &self.connection)
            .field("value", &"[redacted]")
            .finish()
    }
}

impl std::fmt::Debug for ConnectionTestArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionTestArgs")
            .field("connection", &self.connection)
            .field("base_url", &self.base_url.as_ref().map(|_| "[redacted]"))
            .field("api", &self.api)
            .field("api_key", &self.api_key.as_ref().map(|_| "[redacted]"))
            .field("api_key_env", &self.api_key_env)
            .field("api_key_header", &self.api_key_header)
            .field("ssl_verify", &self.ssl_verify)
            .field("post_model", &self.post_model)
            .field("try_reply", &self.try_reply)
            .finish()
    }
}
