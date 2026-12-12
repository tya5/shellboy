//! Owner-independent product documentation.
mod index;
#[doc(hidden)]
pub mod registry;

mod sources;
use crate::{
    digest::sha256_hex as hash,
    protocol::{ApiError, ErrorCode},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use clap::Subcommand;
pub use index::execute as index;
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub use sources::{Registration, SourceCommand};

async fn owner_registry_call<T: serde::de::DeserializeOwned>(
    data: &std::path::Path,
    command: crate::protocol::Command,
    origin: Option<crate::protocol::Origin>,
) -> Result<Option<T>, ApiError> {
    match crate::ipc::call(data, command, None, origin).await {
        Err(error) if error.code == ErrorCode::AppNotRunning => Ok(None),
        Err(error) => Err(error),
        Ok(response) => {
            if let Some(error) = response.error {
                return Err(error);
            }
            response
                .result
                .and_then(|result| serde_json::from_value(result).ok())
                .map(Some)
                .ok_or_else(|| {
                    ApiError::new(
                        ErrorCode::InvalidState,
                        "Invalid owner Docs registry response",
                    )
                })
        }
    }
}

// Use one owner snapshot so multi-source reads preserve registry order and
// never mix registrations from separate owner requests.
async fn owner_rows(
    data: &std::path::Path,
    origin: Option<crate::protocol::Origin>,
    names: &[String],
) -> Result<Option<Vec<Registration>>, ApiError> {
    use crate::protocol::{
        Command, DocsSourceGetArgs, DocsSourceGetResult, DocsSourceListArgs, DocsSourceListResult,
    };
    let registration = |row: crate::protocol::DocsSourceEntry| Registration {
        name: row.name,
        path: row.path,
    };
    let mut custom = names.iter().filter(|name| name.as_str() != "shellboy");
    if let Some(name) = custom.next() {
        if custom.all(|other| other == name) {
            return Ok(owner_registry_call::<DocsSourceGetResult>(
                data,
                Command::DocsSourceGet(DocsSourceGetArgs { name: name.clone() }),
                origin,
            )
            .await?
            .map(|result| vec![registration(result.source)]));
        }
    } else if !names.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let rows = owner_registry_call::<DocsSourceListResult>(
        data,
        Command::DocsSourceList(DocsSourceListArgs {}),
        origin,
    )
    .await?;
    rows.map(|result| {
        let items: Vec<_> = result.items.into_iter().map(registration).collect();
        sources::selected(&items, names)?;
        Ok(items
            .into_iter()
            .filter(|row| names.is_empty() || names.contains(&row.name))
            .collect())
    })
    .transpose()
}

fn unavailable(names: Vec<String>) -> ApiError {
    ApiError::new(
        ErrorCode::AppNotRunning,
        "Custom Docs sources need a running owner",
    )
    .details(json!({"custom_sources":"owner_unavailable", "requested_sources": names}))
}

pub async fn read_from_owner(
    command: DocsRead,
    select_owner: impl FnOnce()
        -> Result<(std::path::PathBuf, Option<crate::protocol::Origin>), ApiError>,
) -> Value {
    let result = async {
        if sources::bundled_only(&command) {
            return sources::browse(command, &[], None);
        }
        let (data, origin) = select_owner()?;
        let (id, filters) = match &command {
            DocsRead::Get { id, sources, .. } => (Some(id.as_str()), sources),
            DocsRead::List {
                parent, sources, ..
            }
            | DocsRead::Search {
                parent, sources, ..
            } => (parent.as_deref(), sources),
        };
        let mut names = filters.clone();
        if let Some(name) = id.and_then(|id| id.split('/').next())
            && !names.iter().any(|existing| existing == name)
        {
            names.push(name.into());
        }
        let rows = owner_rows(&data, origin, &names).await?;
        if rows.is_none() && !names.is_empty() {
            names.retain(|name| name != "shellboy");
            return Err(unavailable(names));
        }
        let offline = rows.is_none();
        let mut result = crate::blocking_projection::work(move || {
            sources::browse(command, &rows.unwrap_or_default(), Some(&data))
        })
        .await??;
        if offline {
            result["custom_sources"] = json!("owner_unavailable");
        }
        Ok(result)
    }
    .await;
    sources::envelope(result)
}

#[derive(Debug, Clone, Subcommand)]
pub enum DocsCommand {
    /// Explicitly send documentation material to semantic retrieval.
    Index {
        #[arg(
            long = "source",
            conflicts_with = "all",
            required_unless_present = "all"
        )]
        sources: Vec<String>,
        #[arg(long)]
        all: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Manage guide folders registered with the running owner.
    Source {
        #[command(subcommand)]
        command: SourceCommand,
    },
    #[command(flatten)]
    Read(DocsRead),
}

#[derive(Clone, Debug, Subcommand)]
pub enum DocsRead {
    /// List immediate children of a documentation category.
    List {
        #[arg(long)]
        parent: Option<String>,
        #[arg(long = "source")]
        sources: Vec<String>,
        #[arg(long, default_value_t = 50)]
        limit: usize,
        #[arg(long)]
        cursor: Option<String>,
    },
    /// Read a guide or one of its sections.
    Get {
        #[arg(long)]
        id: String,
        #[arg(long = "source")]
        sources: Vec<String>,
        #[arg(long)]
        section: Option<String>,
        #[arg(long, default_value_t = 16384)]
        limit_bytes: usize,
        #[arg(long)]
        cursor: Option<String>,
    },
    /// Search guide sections for all query words in any order; use double quotes for a phrase.
    Search {
        #[arg(long)]
        query: String,
        #[arg(long)]
        parent: Option<String>,
        #[arg(long = "source")]
        sources: Vec<String>,
        #[arg(long, default_value_t = 10)]
        limit: usize,
        #[arg(long)]
        cursor: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct Document {
    pub id: String,
    pub parent_id: String,
    pub title: String,
    pub summary: String,
    pub text: String,
}

fn document(id: &str, parent: &str, title: &str, summary: &str, text: &str) -> Document {
    Document {
        id: id.into(),
        parent_id: parent.into(),
        title: title.into(),
        summary: summary.into(),
        text: text.into(),
    }
}

/// All actual guides, with stable logical IDs independent of repository paths.
pub fn documents() -> Vec<Document> {
    vec![
        document(
            "shellboy",
            "",
            "Shellboy guides",
            "Find guides by task and understand common terms",
            include_str!("../docs/guides/README.md"),
        ),
        document(
            "shellboy/readme",
            "shellboy",
            "Shellboy README",
            "Product overview and optional companion projects",
            include_str!("../README.md"),
        ),
        document(
            "shellboy/user-guide",
            "shellboy/start",
            "User Guide",
            "Start, chat, change models, and stop",
            include_str!("../docs/guides/user-guide.md"),
        ),
        document(
            "shellboy/agent-guide",
            "shellboy/start",
            "Agent Guide",
            "Model workflows, context and IDs, acceptance versus completion",
            include_str!("../docs/guides/agent-guide.md"),
        ),
        document(
            "shellboy/external-agent",
            "shellboy/start",
            "External terminal agents",
            "Join a team from a person-owned terminal, install the skill, and configure Stop",
            include_str!("../docs/guides/external-agent.md"),
        ),
        document(
            "shellboy/external-agent-skill",
            "shellboy/reference",
            "External terminal agent skill entry",
            "Export the thin SKILL.md entry",
            include_str!("../docs/guides/external-agent/SKILL.md"),
        ),
        document(
            "shellboy/external-agent-stop-sh",
            "shellboy/reference",
            "Claude Code Stop hook (POSIX sh)",
            "Export the POSIX Stop script",
            include_str!("../docs/guides/external-agent/claude-stop.sh"),
        ),
        document(
            "shellboy/external-agent-stop-ps1",
            "shellboy/reference",
            "Claude Code Stop hook (PowerShell)",
            "Export the PowerShell Stop script",
            include_str!("../docs/guides/external-agent/claude-stop.ps1"),
        ),
        document(
            "shellboy/docs",
            "shellboy/start",
            "Finding guides",
            "Browse docs, search, and retrieve versioned text",
            include_str!("../docs/guides/docs.md"),
        ),
        document(
            "shellboy/delegation",
            "shellboy/work",
            "Delegation and child agents",
            "Create children, assign work, report, wait, and track ownership",
            include_str!("../docs/guides/delegation.md"),
        ),
        document(
            "shellboy/shell",
            "shellboy/work",
            "shell",
            "Foreground/background work, execution IDs, stdin, and output",
            include_str!("../docs/guides/shell.md"),
        ),
        document(
            "shellboy/history-and-search",
            "shellboy/work",
            "History and search",
            "Originals, forks, search, indexing, summaries, and spill",
            include_str!("../docs/guides/history-and-search.md"),
        ),
        document(
            "shellboy/attachments",
            "shellboy/work",
            "Attachments",
            "Images and files, refresh, provenance, and exclusions",
            include_str!("../docs/guides/attachments.md"),
        ),
        document(
            "shellboy/recovery-and-storage",
            "shellboy/work",
            "Recovery and storage",
            "Stop, retry, inspect operations, delete, and run GC",
            include_str!("../docs/guides/recovery-and-storage.md"),
        ),
        document(
            "shellboy/configuration",
            "shellboy/reference",
            "Configuration",
            "API connections, models, storage paths, and TOML",
            include_str!("../docs/guides/configuration.md"),
        ),
        document(
            "shellboy/tui",
            "shellboy/reference",
            "TUI operations",
            "Keys, slash commands, completion, history, and display",
            include_str!("../docs/guides/tui.md"),
        ),
        document(
            "shellboy/rag",
            "shellboy/reference",
            "Standalone RAG",
            "Register material, ingest text, index, search scopes, and retrieve revisions",
            include_str!("../docs/guides/rag.md"),
        ),
        document(
            "shellboy/resource-usage",
            "shellboy/reference",
            "Resource usage",
            "Fake-model PSS and startup observations, process differences and reproduction",
            include_str!("../docs/guides/resource-usage.md"),
        ),
        document(
            "shellboy/cli-reference",
            "shellboy/reference",
            "CLI reference",
            "Command syntax, JSON, cursors, and errors",
            include_str!("../docs/guides/cli-reference.md"),
        ),
    ]
}
/// The bundled catalogue is immutable: build it, its version and the per-guide
/// parse results once per process instead of once per page request.
struct Bundled {
    docs: Vec<Document>,
    version: String,
    sections: Vec<std::sync::OnceLock<Vec<Section>>>,
    links: Vec<std::sync::OnceLock<Vec<Value>>>,
    hashes: Vec<std::sync::OnceLock<String>>,
}
static BUNDLED: std::sync::LazyLock<Bundled> = std::sync::LazyLock::new(|| {
    let docs = catalogue();
    let version = version(&docs);
    let sections = docs.iter().map(|_| Default::default()).collect();
    let links = docs.iter().map(|_| Default::default()).collect();
    let hashes = docs.iter().map(|_| Default::default()).collect();
    Bundled {
        docs,
        version,
        sections,
        links,
        hashes,
    }
});
fn catalogue() -> Vec<Document> {
    let mut docs = documents();
    for (id, title, summary) in [
        (
            "start",
            "Getting started",
            "Entry points for people and models",
        ),
        (
            "work",
            "Working",
            "Delegation, shell, history, attachments, and recovery",
        ),
        (
            "reference",
            "Reference",
            "Configuration, TUI, and CLI reference",
        ),
    ] {
        docs.push(document(&format!("shellboy/{id}"), "shellboy", title, summary, &format!("# {title}\n\n{summary}\n\nChoose a guide with `shellboy docs list --parent shellboy/{id}`.\n")));
    }
    docs.sort_by(|a, b| a.id.cmp(&b.id));
    docs
}
fn version(docs: &[Document]) -> String {
    let mut data = String::new();
    for d in docs {
        data.push_str(&d.id);
        data.push('\0');
        data.push_str(&d.parent_id);
        data.push('\0');
        data.push_str(&d.title);
        data.push('\0');
        data.push_str(&d.summary);
        data.push('\0');
        data.push_str(&d.text);
        data.push('\0');
    }
    format!("{}:{}", env!("CARGO_PKG_VERSION"), hash(&data))
}
fn category(id: &str) -> bool {
    matches!(
        id,
        "shellboy/start" | "shellboy/work" | "shellboy/reference"
    )
}
fn summary(d: &Document, version: &str) -> Value {
    json!({"id":d.id,"parent_id":d.parent_id,"kind":if category(&d.id){"category"}else{"guide"},"title":d.title,"summary":d.summary,"version":version,"content_hash":hash(&d.text)})
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor<T> {
    v: u8,
    version: String,
    scope: String,
    offset: T,
}
pub(crate) const DOCS_READ_MAX_BYTES: usize = 65536;
pub(crate) use sources::{DOCS_LIST_MAX, DOCS_SEARCH_MAX};

const CURSOR_BYTES: usize = 8192;

fn read_cursor(cursor: Option<&str>, version: &str, scope: &str) -> Result<usize, ApiError> {
    decode_cursor(cursor, version, scope)
}
fn decode_cursor<T: Default + serde::de::DeserializeOwned>(
    cursor: Option<&str>,
    version: &str,
    scope: &str,
) -> Result<T, ApiError> {
    let Some(cursor) = cursor else {
        return Ok(T::default());
    };
    if cursor.len() > CURSOR_BYTES {
        return Err(expired("Cursor is too large"));
    }
    let c: Cursor<T> = URL_SAFE_NO_PAD
        .decode(cursor)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(|| expired("Invalid cursor"))?;
    if c.v != 1 || c.version != version || c.scope != scope {
        return Err(expired(
            "Cursor belongs to different documentation or arguments",
        ));
    }
    Ok(c.offset)
}
fn next_cursor(version: &str, scope: &str, offset: impl Serialize) -> String {
    URL_SAFE_NO_PAD.encode(
        serde_json::to_vec(&Cursor {
            v: 1,
            version: version.into(),
            scope: scope.into(),
            offset,
        })
        .expect("cursor"),
    )
}
fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::InvalidArgument, message)
}
fn expired(message: &str) -> ApiError {
    ApiError::new(ErrorCode::CursorExpired, message)
}
fn missing(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::TargetUnavailable, message)
}

fn limit(value: usize, max: usize) -> Result<(), ApiError> {
    if value == 0 || value > max {
        Err(invalid(format!("Limit must be between 1 and {max}")))
    } else {
        Ok(())
    }
}
fn find<'a>(docs: &'a [Document], id: &str) -> Result<&'a Document, ApiError> {
    if id.is_empty() || id.len() > 256 {
        return Err(invalid("Document ID must contain 1 to 256 bytes"));
    }
    docs.iter()
        .find(|d| d.id == id)
        .ok_or_else(|| missing(format!("Unknown document ID {id}")))
}
fn descendant(d: &Document, parent: &str, docs: &[Document]) -> bool {
    let mut current = d.parent_id.as_str();
    for _ in 0..docs.len() {
        if current == parent {
            return true;
        }
        if current.is_empty() {
            break;
        }
        let Some(p) = docs.iter().find(|d| d.id == current) else {
            break;
        };
        current = &p.parent_id;
    }
    false
}

#[derive(Debug, Serialize)]
struct Section {
    id: String,
    title: String,
    start: usize,
    end: usize,
    level: u8,
}
fn slug(title: &str) -> String {
    title
        .to_lowercase()
        .chars()
        .filter_map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                Some(c)
            } else if c.is_whitespace() {
                Some('-')
            } else {
                None
            }
        })
        .collect()
}
fn sections(text: &str) -> Vec<Section> {
    let mut result: Vec<Section> = Vec::new();
    let mut active: Option<(String, usize, u8)> = None;
    for (event, range) in Parser::new(text).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                active = Some((String::new(), range.start, level as u8))
            }
            Event::Text(t) | Event::Code(t) => {
                if let Some((title, _, _)) = &mut active {
                    title.push_str(&t)
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some((title, start, level)) = active.take() {
                    let base = slug(&title);
                    let mut id = base.clone();
                    let mut suffix = 1;
                    while result.iter().any(|s| s.id == id) {
                        id = format!("{base}-{suffix}");
                        suffix += 1;
                    }
                    result.push(Section {
                        id,
                        title,
                        start,
                        end: text.len(),
                        level,
                    });
                }
            }
            _ => {}
        }
    }
    for i in 0..result.len() {
        if let Some(end) = result[i + 1..]
            .iter()
            .find(|s| s.level <= result[i].level)
            .map(|s| s.start)
        {
            result[i].end = end;
        }
    }
    result
}
fn link_target(path: &str) -> Option<&'static str> {
    Some(match path {
        "README.md" => "shellboy",
        "user-guide.md" => "shellboy/user-guide",
        "agent-guide.md" => "shellboy/agent-guide",
        "external-agent.md" => "shellboy/external-agent",
        "docs.md" => "shellboy/docs",
        "delegation.md" => "shellboy/delegation",
        "shell.md" => "shellboy/shell",
        "history-and-search.md" => "shellboy/history-and-search",
        "attachments.md" => "shellboy/attachments",
        "recovery-and-storage.md" => "shellboy/recovery-and-storage",
        "configuration.md" => "shellboy/configuration",
        "resource-usage.md" => "shellboy/resource-usage",
        "tui.md" => "shellboy/tui",
        "cli-reference.md" => "shellboy/cli-reference",
        "rag.md" => "shellboy/rag",
        _ => return None,
    })
}
fn links(d: &Document, docs: &[Document]) -> Vec<Value> {
    Parser::new(&d.text).filter_map(|event|{let Event::Start(Tag::Link{dest_url,..})=event else{return None};let target=dest_url.as_ref();let(path,section)=target.split_once('#').map_or((target,None),|(p,s)|(p,Some(s)));
        let id=if path.is_empty(){Some(d.id.as_str())}else{link_target(path.strip_prefix("./").unwrap_or(path))};
        if let Some(id)=id {let resolved=docs.iter().find(|doc|doc.id==id).is_some_and(|doc|section.is_none_or(|s|sections(&doc.text).iter().any(|sec|sec.id==s)));Some(json!({"href":target,"kind":"bundled","target_id":id,"section":section,"resolved":resolved}))}
        else {Some(json!({"href":target,"kind":if target.starts_with("https://")||target.starts_with("http://"){"external"}else{"repository"},"available_offline":false}))}
    }).collect()
}
// A lowercase scalar may expand (İ → i + combining dot); include its original
// scalar whenever any lowered byte overlaps the literal match.
fn original_span(text: &str, lower_start: usize, lower_end: usize) -> (usize, usize) {
    let mut lower_offset = 0;
    let mut start = None;
    let mut end = 0;
    for (offset, c) in text.char_indices() {
        let next = lower_offset + c.to_lowercase().map(char::len_utf8).sum::<usize>();
        if next > lower_start && lower_offset < lower_end {
            start.get_or_insert(offset);
            end = offset + c.len_utf8();
        }
        lower_offset = next;
        if lower_offset >= lower_end {
            break;
        }
    }
    (start.unwrap_or(0), end)
}
fn paginated(mut page: Value, cursor: Option<String>) -> Value {
    if let Some(cursor) = cursor {
        page.as_object_mut()
            .expect("document page object")
            .insert("next_cursor".into(), json!(cursor));
    }
    page
}

fn bundled_get(
    id: String,
    sources: Vec<String>,
    section: Option<String>,
    limit_bytes: usize,
    cursor: Option<String>,
) -> Result<Value, ApiError> {
    let bundled = &*BUNDLED;
    let docs = &bundled.docs;
    let version = bundled.version.as_str();
    limit(limit_bytes, DOCS_READ_MAX_BYTES)?;
    let d = find(docs, &id)?;
    let index = docs
        .iter()
        .position(|candidate| candidate.id == d.id)
        .expect("found document is in the catalogue");
    let content_hash = bundled.hashes[index].get_or_init(|| hash(&d.text));
    let sections = bundled.sections[index].get_or_init(|| sections(&d.text));
    let (start, end) = if let Some(s) = &section {
        let sec = sections
            .iter()
            .find(|sec| &sec.id == s)
            .ok_or_else(|| missing("Unknown section ID"))?;
        (sec.start, sec.end)
    } else {
        (0, d.text.len())
    };
    let scope =
        serde_json::to_string(&json!(["get", id, section, content_hash, sources])).expect("scope");
    let offset = if cursor.is_some() {
        read_cursor(cursor.as_deref(), version, &scope)?
    } else {
        start
    };
    if offset < start || offset > end || !d.text.is_char_boundary(offset) {
        return Err(expired("Invalid text offset"));
    }
    let page_end = d
        .text
        .floor_char_boundary(offset.saturating_add(limit_bytes).min(end));
    if page_end == offset && offset < end {
        return Err(invalid("Byte limit cannot hold the next UTF-8 character"));
    }
    Ok(paginated(
        json!({"id":d.id,"title":d.title,"version":version,"content_hash":content_hash,"fingerprint":content_hash,"text":&d.text[offset..page_end],"start":offset,"end":page_end,"total_bytes":d.text.len(),"section":section,"sections":sections,"links":bundled.links[index].get_or_init(|| links(d, docs))}),
        (page_end < end).then(|| next_cursor(version, &scope, page_end)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn execute(mut command: DocsRead) -> Result<Value, String> {
        match &mut command {
            DocsRead::List { sources, .. }
            | DocsRead::Get { sources, .. }
            | DocsRead::Search { sources, .. } => sources.push("shellboy".into()),
        }
        let response = sources::envelope(sources::browse(command, &[], None));
        if response["ok"] == true {
            Ok(response["result"].clone())
        } else {
            Err(response["error"]["code"].as_str().unwrap().into())
        }
    }

    #[tokio::test]
    async fn bundled_docs_read_does_not_resolve_an_owner() {
        let output = read_from_owner(
            DocsRead::List {
                parent: None,
                sources: vec!["shellboy".into()],
                limit: 50,
                cursor: None,
            },
            || panic!("bundled-only read must not resolve an owner"),
        )
        .await;
        assert_eq!(output["ok"], true, "{output}");
    }

    #[test]
    fn catalogue_is_connected_and_links_resolve() {
        let docs = catalogue();
        for d in &docs {
            assert_eq!(docs.iter().filter(|x| x.id == d.id).count(), 1);
            if !d.parent_id.is_empty() {
                assert!(docs.iter().any(|p| p.id == d.parent_id));
                assert!(descendant(d, "shellboy", &docs));
            }
            for link in links(d, &docs) {
                if link["kind"] == "bundled" {
                    assert_eq!(link["resolved"], true, "{} {link}", d.id);
                }
            }
        }
    }
    #[test]
    fn pages_reconstruct_unicode_and_reject_cross_document_cursor() {
        let mut cursor = None;
        let mut text = String::new();
        loop {
            let page = execute(DocsRead::Get {
                sources: Vec::new(),
                id: "shellboy/tui".into(),
                section: None,
                limit_bytes: 17,
                cursor: cursor.clone(),
            })
            .unwrap();
            text.push_str(page["text"].as_str().unwrap());
            cursor = page["next_cursor"].as_str().map(str::to_owned);
            if cursor.is_none() {
                break;
            }
            assert!(
                execute(DocsRead::Get {
                    sources: Vec::new(),
                    id: "shellboy/delegation".into(),
                    section: None,
                    limit_bytes: 17,
                    cursor: cursor.clone()
                })
                .unwrap_err()
                .starts_with("cursor_expired")
            );
        }
        assert!(
            text.contains("会話"),
            "the pagination fixture must exercise multibyte text"
        );
        assert_eq!(
            text,
            documents()
                .into_iter()
                .find(|d| d.id == "shellboy/tui")
                .unwrap()
                .text
        );
    }
    #[test]
    fn english_keyword_and_nested_scope() {
        let page = execute(DocsRead::Search {
            query: "subagent".into(),
            parent: Some("shellboy/work".into()),
            sources: Vec::new(),
            limit: 100,
            cursor: None,
        })
        .unwrap();
        assert!(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["id"] == "shellboy/delegation")
        );
        assert!(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|d| d["parent_id"] == "shellboy/work")
        );
    }
    #[test]
    fn bundled_search_keeps_score_order_across_pages() {
        let search = |limit, cursor| {
            execute(DocsRead::Search {
                query: "shellboy".into(),
                parent: None,
                sources: Vec::new(),
                limit,
                cursor,
            })
            .unwrap()
        };
        let first = search(1, None);
        let second = search(1, Some(first["next_cursor"].as_str().unwrap().into()));
        let combined = search(2, None);
        let best = &first["items"][0];
        let next = &second["items"][0];
        assert_ne!((&best["id"], &best["spans"]), (&next["id"], &next["spans"]));
        assert!(best["score"].as_u64().unwrap() >= next["score"].as_u64().unwrap());
        for (index, hit) in [best, next].into_iter().enumerate() {
            let expected = &combined["items"][index];
            assert_eq!(
                (&hit["id"], &hit["spans"]),
                (&expected["id"], &expected["spans"])
            );
            let guide = execute(DocsRead::Get {
                id: hit["id"].as_str().unwrap().into(),
                sources: Vec::new(),
                section: None,
                limit_bytes: 256,
                cursor: None,
            })
            .unwrap();
            assert_eq!(
                hit["content_hash"].as_str(),
                Some(guide["content_hash"].as_str().unwrap())
            );
        }
    }

    #[test]
    fn bundled_schedule_queries_reach_the_schedule_command_section() {
        let guide = documents()
            .into_iter()
            .find(|d| d.id == "shellboy/user-guide")
            .unwrap();
        // The section that documents the `schedule add` command, wherever it lives.
        let command = guide.text.find("schedule add").expect("documented command");
        let section = sections(&guide.text)
            .into_iter()
            .filter(|s| s.start <= command && command < s.end)
            .min_by_key(|s| s.end - s.start)
            .expect("command inside a section");
        for query in ["scheduler", "cron", "スケジュール"] {
            let page = execute(DocsRead::Search {
                query: query.into(),
                parent: None,
                sources: Vec::new(),
                limit: 20,
                cursor: None,
            })
            .unwrap();
            assert!(
                page["items"].as_array().unwrap().iter().any(|hit| {
                    hit["id"] == "shellboy/user-guide"
                        && hit["spans"][0]["start"]
                            .as_u64()
                            .is_some_and(|at| (section.start..section.end).contains(&(at as usize)))
                }),
                "query {query:?} did not reach the schedule section: {page}"
            );
        }
    }

    #[test]
    fn heading_parser_ignores_code_and_disambiguates() {
        let s = sections("# Same\n\n```\n# Hidden\n```\n## Same\n\n## 子\n");
        assert_eq!(
            s.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            vec!["same", "same-1", "子"]
        );
        assert_eq!(
            &"# Same\n\n```\n# Hidden\n```\n## Same\n\n## 子\n"[s[1].start..s[1].end],
            "## Same\n\n"
        );
    }
    #[test]
    fn section_pages_stay_inside_selected_heading() {
        let source = documents()
            .into_iter()
            .find(|d| d.id == "shellboy/delegation")
            .unwrap();
        let section = sections(&source.text)
            .into_iter()
            .find(|s| s.level == 2)
            .unwrap();
        let mut cursor = None;
        let mut text = String::new();
        loop {
            let page = execute(DocsRead::Get {
                sources: Vec::new(),
                id: source.id.clone(),
                section: Some(section.id.clone()),
                limit_bytes: 31,
                cursor,
            })
            .unwrap();
            assert!(page["start"].as_u64().unwrap() >= section.start as u64);
            assert!(page["end"].as_u64().unwrap() <= section.end as u64);
            text.push_str(page["text"].as_str().unwrap());
            cursor = page["next_cursor"].as_str().map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(text, source.text[section.start..section.end]);
    }
    #[test]
    fn list_and_search_cursor_conditions_are_bound() {
        let first = execute(DocsRead::List {
            parent: Some("shellboy/work".into()),
            sources: Vec::new(),
            limit: 1,
            cursor: None,
        })
        .unwrap();
        let cursor = first["next_cursor"].as_str().unwrap().to_owned();
        assert!(
            execute(DocsRead::List {
                parent: Some("shellboy/start".into()),
                sources: Vec::new(),
                limit: 1,
                cursor: Some(cursor.clone())
            })
            .is_err()
        );
        let second = execute(DocsRead::List {
            parent: Some("shellboy/work".into()),
            sources: Vec::new(),
            limit: 2,
            cursor: Some(cursor),
        })
        .unwrap();
        assert_ne!(first["items"][0]["id"], second["items"][0]["id"]);
        let first = execute(DocsRead::Search {
            query: "shellboy".into(),
            parent: None,
            sources: Vec::new(),
            limit: 1,
            cursor: None,
        })
        .unwrap();
        let cursor = first["next_cursor"].as_str().unwrap().to_owned();
        assert!(
            execute(DocsRead::Search {
                query: "shell".into(),
                parent: None,
                sources: Vec::new(),
                limit: 1,
                cursor: Some(cursor)
            })
            .is_err()
        );
        assert!(
            execute(DocsRead::Search {
                query: " ".into(),
                parent: None,
                sources: Vec::new(),
                limit: 1,
                cursor: None
            })
            .is_err()
        );
    }
    #[test]
    fn lowercase_expansion_keeps_original_utf8_span() {
        let text = "xİZ";
        assert_eq!(original_span(text, 2, 4), (1, 3));
        assert_eq!(original_span(text, 1, 5), (1, 4));
    }
    #[test]
    fn revision_and_argument_cursor_binding() {
        let c = next_cursor("old", "scope", 1);
        assert!(read_cursor(Some(&c), "new", "scope").is_err());
        assert!(read_cursor(Some(&c), "old", "other").is_err());
        assert!(
            execute(DocsRead::List {
                parent: None,
                sources: Vec::new(),
                limit: 201,
                cursor: None
            })
            .is_err()
        );
    }
}
