use super::*;
use crate::input_path::{FOLDER_WALK_MAX_DEPTH, FOLDER_WALK_MAX_ENTRIES};
use crate::{
    config::{PathEnvironment, resolve_config_path},
    config_edit,
    protocol::{ApiError, ConfigChange, ErrorCode, PROTOCOL_VERSION},
};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Component, Path, PathBuf},
};

pub(crate) const DOCS_LIST_MAX: usize = 200;
pub(crate) const DOCS_SEARCH_MAX: usize = 100;
const TEXT_WORK: usize = 65536;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DocsConfig {
    pub sources: Vec<Registration>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Registration {
    pub name: String,
    pub path: PathBuf,
}
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name != "shellboy"
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
impl DocsConfig {
    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        let mut names = HashSet::new();
        if self.sources.iter().any(|row| {
            !valid_name(&row.name)
                || !row.path.is_absolute()
                || row.path.to_str().is_none_or(|p| p.len() > 4096)
                || !names.insert(&row.name)
        }) {
            return Err(
                "Expected unique, non-reserved names and absolute UTF-8 paths (up to 4096 bytes)",
            );
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Subcommand)]
pub enum SourceCommand {
    Add {
        #[arg(long)]
        name: String,
        #[arg(long)]
        path: PathBuf,
    },
    List,
    Get {
        #[arg(long)]
        name: String,
    },
    Update {
        #[arg(long)]
        name: String,
        #[arg(long)]
        path: PathBuf,
    },
    Remove {
        #[arg(long)]
        name: String,
    },
}
fn refusal(code: ErrorCode, message: impl Into<String>) -> ApiError {
    ApiError::new(code, message)
}
fn registration_command(
    command: SourceCommand,
    mut settings: DocsConfig,
    path: &Path,
    cwd: &Path,
    expected_hash: &str,
) -> Result<Value, ApiError> {
    let (name, folder, add) = match command {
        SourceCommand::List => return Ok(json!({"items":settings.sources})),
        SourceCommand::Get { name } => {
            return settings
                .sources
                .iter()
                .find(|row| row.name == name)
                .map(|row| json!({"source":row}))
                .ok_or_else(|| refusal(ErrorCode::TargetUnavailable, "Unknown docs source"));
        }
        SourceCommand::Add { name, path } => (name, Some(path), true),
        SourceCommand::Update { name, path } => (name, Some(path), false),
        SourceCommand::Remove { name } => (name, None, false),
    };
    if !valid_name(&name) {
        return Err(refusal(
            ErrorCode::InvalidArgument,
            "Invalid or reserved docs source name",
        ));
    }
    let existing = settings.sources.iter().position(|row| row.name == name);
    if !add && existing.is_none() {
        return Err(refusal(ErrorCode::TargetUnavailable, "Unknown docs source"));
    }
    let output = if let Some(folder) = folder {
        let candidate = cwd.join(folder);
        let folder = if existing.is_some_and(|i| settings.sources[i].path == candidate) {
            candidate
        } else {
            fs::canonicalize(candidate)
                .map_err(|_| refusal(ErrorCode::TargetUnavailable, "Docs folder is unavailable"))?
        };
        if let Some(i) = existing {
            if settings.sources[i].path == folder {
                return Ok(json!({"source":settings.sources[i],"written":false}));
            }
            if add {
                return Err(refusal(
                    ErrorCode::OperationConflict,
                    "The source already has a different path; use docs source update",
                ));
            }
        }
        if !folder.is_dir() {
            return Err(refusal(
                ErrorCode::InvalidArgument,
                "Docs source must be a folder",
            ));
        }
        let source = Registration { name, path: folder };
        match existing {
            Some(i) => settings.sources[i] = source.clone(),
            None => settings.sources.push(source.clone()),
        }
        json!({"source":source,"written":true})
    } else {
        json!({"source":settings.sources.remove(existing.expect("checked above")),"removed":true,"written":true})
    };
    settings
        .validate()
        .map_err(|e| refusal(ErrorCode::InputLimit, e))?;
    config_edit::apply(
        path,
        expected_hash,
        &[ConfigChange {
            field: "docs.sources".into(),
            value: Some(json!(settings.sources)),
        }],
    )?;
    Ok(output)
}

#[derive(Debug)]
enum ObservationError {
    Api(ApiError),
    Label(&'static str),
}

impl From<ApiError> for ObservationError {
    fn from(error: ApiError) -> Self {
        Self::Api(error)
    }
}

impl ObservationError {
    fn report(&self) -> String {
        match self {
            Self::Label(label) => (*label).into(),
            Self::Api(error) => {
                let code = json!(error.code);
                format!(
                    "{}: {}",
                    code.as_str().expect("error code string"),
                    error.message
                )
            }
        }
    }
}

pub fn configured_response(command: DocsRead, explicit: Option<&Path>, cwd: &Path) -> Value {
    // Explicit bundled scope is also the recovery route for broken config.
    let bundled_only = match &command {
        DocsRead::Get { id, sources, .. } => {
            is_bundled(id) && sources.iter().all(|s| s == "shellboy")
        }
        DocsRead::List {
            parent, sources, ..
        }
        | DocsRead::Search {
            parent, sources, ..
        } => {
            (parent.as_deref().is_some_and(is_bundled) || !sources.is_empty())
                && sources.iter().all(|s| s == "shellboy")
        }
    };
    envelope(if bundled_only {
        browse(command, &[], None)
    } else {
        load_sources(explicit, cwd)
            .and_then(|(path, _, settings)| browse(command, &settings.sources, Some(&path)))
    })
}

pub fn source_response(command: SourceCommand, explicit: Option<&Path>, cwd: &Path) -> Value {
    envelope(
        load_sources(explicit, cwd).and_then(|(path, state, settings)| {
            registration_command(command, settings, &path, cwd, &state.hash)
        }),
    )
}

pub(crate) fn owner_source(
    command: SourceCommand,
    path: &Path,
    expected_hash: Option<&str>,
) -> Result<Value, ApiError> {
    let state = config_edit::read_state(path)?;
    if let Some(expected) = expected_hash
        && state.hash != expected
    {
        return Err(config_edit::conflict(&state.hash));
    }
    let settings = config_edit::parse_file(&state.bytes, path)
        .map_err(|_| refusal(ErrorCode::ConfigInvalid, "Cannot load docs sources"))?
        .docs;
    if matches!(command, SourceCommand::List) {
        return Ok(json!({"items":settings.sources,"content_hash":state.hash}));
    }
    // IPC accepts absolute source paths only. No caller cwd or config override.
    registration_command(command, settings, path, Path::new(""), &state.hash)
}

fn envelope(result: Result<Value, ApiError>) -> Value {
    match result {
        Ok(result) => json!({"protocol_version":PROTOCOL_VERSION,"ok":true,"result":result}),
        Err(error) => json!({"protocol_version":PROTOCOL_VERSION,"ok":false,"error":error}),
    }
}

pub(super) fn load_sources(
    explicit: Option<&Path>,
    cwd: &Path,
) -> Result<(PathBuf, config_edit::FileState, DocsConfig), ApiError> {
    let path = resolve_config_path(explicit, cwd, &PathEnvironment::current())
        .map_err(|e| refusal(ErrorCode::ConfigInvalid, e.to_string()))?;
    let state = config_edit::read_state(&path)?;
    let settings = config_edit::parse_file(&state.bytes, &path)
            .map_err(|_| refusal(ErrorCode::ConfigInvalid,
                "Cannot load docs sources. For bundled recovery guides use docs list --source shellboy or docs get --id shellboy/configuration"))?
            .docs;
    Ok((path, state, settings))
}

fn is_bundled(id: &str) -> bool {
    id.split('/').next() == Some("shellboy")
}

fn canonical_root(path: &Path) -> Result<PathBuf, ApiError> {
    fs::canonicalize(path).map_err(io_error)
}

fn io_error(_: std::io::Error) -> ApiError {
    missing("Docs folder or file is unavailable")
}
fn under(root: &Path, relative: &str) -> Result<PathBuf, ApiError> {
    let mut path = root.to_owned();
    if !relative.is_empty() {
        for part in relative.split('/') {
            if part.is_empty()
                || part.contains('\\')
                || !matches!(
                    Path::new(part).components().collect::<Vec<_>>().as_slice(),
                    [Component::Normal(_)]
                )
            {
                return Err(invalid("Invalid docs path"));
            }
            path.push(part);
            if fs::symlink_metadata(&path)
                .map_err(io_error)?
                .file_type()
                .is_symlink()
            {
                return Err(missing("Docs does not follow symbolic links"));
            }
        }
    }
    let resolved = fs::canonicalize(&path).map_err(io_error)?;
    if resolved != path || !resolved.starts_with(root) {
        return Err(missing("Docs path changed or resolves outside its root"));
    }
    Ok(resolved)
}

fn prefix(path: &Path, offset: usize, max: usize) -> Result<(String, bool), ApiError> {
    let mut file = File::open(path).map_err(io_error)?;
    file.seek(SeekFrom::Start(offset as u64))
        .map_err(io_error)?;
    let mut bytes = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    let more = bytes.len() > max;
    bytes.truncate(max);
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(error) if more && error.error_len().is_none() => {
            std::str::from_utf8(&bytes[..error.valid_up_to()]).expect("checked UTF-8 prefix")
        }
        Err(_) => return Err(missing("Docs guide is not UTF-8")),
    };
    if more && text.is_empty() {
        return Err(invalid("Byte limit cannot hold the next UTF-8 character"));
    }
    Ok((text.to_owned(), more))
}

fn metadata(text: &str, fallback: &str) -> (String, String) {
    let mut title = None;
    let mut summary = None;
    let mut capture = None;
    let mut value = String::new();
    for event in Parser::new(text) {
        match event {
            Event::Start(Tag::Heading { .. }) if title.is_none() && capture.is_none() => {
                capture = Some(true);
                value.clear();
            }
            Event::Start(Tag::Paragraph) if summary.is_none() && capture.is_none() => {
                capture = Some(false);
                value.clear();
            }
            Event::Text(t) | Event::Code(t) if capture.is_some() => value.push_str(&t),
            Event::SoftBreak | Event::HardBreak if capture.is_some() => value.push(' '),
            Event::End(TagEnd::Heading(_)) if capture == Some(true) => {
                title = Some(value.trim().to_owned());
                capture = None;
            }
            Event::End(TagEnd::Paragraph) if capture == Some(false) => {
                summary = Some(value.trim().to_owned());
                capture = None;
            }
            _ => {}
        }
        if title.is_some() && summary.is_some() {
            break;
        }
    }
    (
        title
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| fallback.into()),
        summary.unwrap_or_default(),
    )
}

const TOO_WIDE: &str = "too_wide";

fn sorted_names(path: &Path) -> Result<Vec<std::ffi::OsString>, ObservationError> {
    use crate::input_path::FOLDER_WALK_MAX_ENTRIES as CAP;
    let mut names = fs::read_dir(path)
        .map_err(io_error)?
        .take(CAP + 1)
        .map(|entry| entry.map(|entry| entry.file_name()).map_err(io_error))
        .collect::<Result<Vec<_>, _>>()?;
    if names.len() > CAP {
        return Err(ObservationError::Label(TOO_WIDE));
    }
    names.sort_unstable_by(|a, b| a.as_encoded_bytes().cmp(b.as_encoded_bytes()));
    Ok(names)
}

fn child(
    root: &Path,
    parent: &str,
    name: &std::ffi::OsStr,
) -> Result<Option<(String, PathBuf, bool)>, ApiError> {
    let Some(name) = name.to_str().filter(|name| !name.contains('\\')) else {
        return Ok(None);
    };
    let rel = child_path(parent, name);
    // The parent was checked when opening its sorted name list. Do not follow a child symlink.
    let meta = fs::symlink_metadata(root.join(&rel)).map_err(io_error)?;
    if !(meta.is_dir() || (meta.is_file() && name.ends_with(".md"))) {
        return Ok(None);
    }
    let path = under(root, &rel)?;
    Ok(Some((rel, path, meta.is_dir())))
}

fn list_directory(
    root: &Path,
    id: &str,
    tail: &str,
    count: usize,
    cursor: Option<&str>,
    version: &str,
    scope: &str,
) -> Result<Value, ApiError> {
    let path = under(root, tail)?;
    let scope = format!("{scope}:{}", revision(&path));
    let mut offset = read_cursor(cursor, version, &scope)?;
    let names = match sorted_names(&path) {
        Ok(names) => names,
        Err(reason) => {
            return Ok(paginated(
                json!({"version":version,"items":[],"unavailable":[{"id":id,"reason":reason.report()}]}),
                None,
            ));
        }
    };
    if offset > names.len() {
        return Err(expired("Offset is outside list"));
    }
    let mut items = Vec::new();
    let source = id.split('/').next().expect("source ID");
    for name in names.iter().skip(offset).take(DOCS_LIST_MAX) {
        offset += 1;
        let Ok(Some((rel, path, directory))) = child(root, tail, name) else {
            continue;
        };
        let id = child_path(source, &rel);
        if directory {
            items.push(branch(&id, true, version));
        } else if let Ok(item) = file_view(&id, &path, version) {
            items.push(item);
        }
        if items.len() == count {
            break;
        }
    }
    Ok(paginated(
        json!({"version":version,"items":items}),
        (offset < names.len()).then(|| next_cursor(version, &scope, offset)),
    ))
}

fn child_path(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.into()
    } else {
        format!("{parent}/{name}")
    }
}

pub(super) fn preview(row: &Registration) -> Value {
    let mut count = 0;
    let mut bytes = 0u64;
    let observed = (|| {
        let root = canonical_root(&row.path)?;
        let mut walk = FolderWalk::default();
        walk.enter(String::new(), &root);
        let mut directories = BTreeMap::new();
        for _ in 0..=FOLDER_WALK_MAX_ENTRIES {
            match walk.step(&root, &mut directories)? {
                WalkStep::Done => return Ok(()),
                WalkStep::Directory(rel, path) => walk.enter(rel, &path),
                WalkStep::File(_, path) => {
                    prefix(&path, 0, TEXT_WORK)?;
                    count += 1;
                    bytes = bytes.saturating_add(fs::metadata(path).map_err(io_error)?.len());
                }
                WalkStep::Unavailable(_, reason) => return Err(reason),
                WalkStep::Advanced => {}
            }
        }
        Err(ObservationError::Label("work_limit"))
    })();
    let mut result =
        json!({"source":row.name,"files":count,"bytes":bytes,"complete":observed.is_ok()});
    if let Err(reason) = observed {
        result["reason"] = json!(reason.report());
    }
    result
}

fn revision(path: &Path) -> String {
    let Ok(meta) = fs::metadata(path) else {
        return "0000000000000000".into();
    };
    hash(format!("{}:{:?}", meta.len(), meta.modified().ok()))[..16].into()
}
fn readable_sections(head: &str, truncated: bool) -> Vec<Section> {
    let mut headings = sections(head);
    if truncated {
        headings.retain(|section| section.end < head.len());
    }
    headings
}

fn attach_reader(
    hit: &mut Value,
    guide: &str,
    section: Option<&Section>,
    fingerprint: &str,
    config: Option<&Path>,
) {
    hit["ref"] = json!(match section {
        Some(section) => format!("docs:{guide}#{}", section.id),
        None => format!("docs:{guide}"),
    });
    hit["indexed_fingerprint"] = json!(fingerprint);
    let mut args = Vec::new();
    if let Some(config) = config {
        let Some(config) = config.to_str() else {
            hit["owner_read"] = json!({"unavailable": "config_path_not_unicode"});
            return;
        };
        args.extend(["--config", config]);
    }
    args.extend(["docs", "get", "--id", guide]);
    if let Some(section) = section {
        args.extend(["--section", &section.id]);
    }
    hit["owner_read"] = json!({"program":"shellboy", "args":args});
}

fn source_for<'a>(id: &str, rows: &'a [Registration]) -> Result<&'a Registration, ApiError> {
    let name = id.split('/').next().unwrap_or_default();
    rows.iter()
        .find(|row| row.name == name)
        .ok_or_else(|| missing("Unknown docs source"))
}
fn file_view(id: &str, path: &Path, version: &str) -> Result<Value, ApiError> {
    let (text, _) = prefix(path, 0, TEXT_WORK)?;
    let (title, summary) = metadata(&text, id.rsplit('/').next().unwrap_or(id));
    Ok(
        json!({"id":id,"parent_id":id.rsplit_once('/').map(|p|p.0),"kind":"guide","title":title,"summary":summary,"version":version}),
    )
}
fn branch(id: &str, available: bool, version: &str) -> Value {
    let (parent, title) = id.rsplit_once('/').unwrap_or(("", id));
    json!({"id":id,"parent_id":parent,"kind":"category","title":title,"summary":"","version":version,"availability":if available {json!({"state":"available"})} else {json!({"state":"unavailable","reason":"folder_unavailable"})}})
}

fn browse(
    command: DocsRead,
    rows: &[Registration],
    config: Option<&Path>,
) -> Result<Value, ApiError> {
    let version = hash(serde_json::to_vec(&json!([BUNDLED.version, rows])).expect("version"));
    let version = version.as_str();
    if let DocsRead::Get { id, sources, .. } = &command {
        selected(rows, sources)?;
        let name = id.split('/').next().unwrap_or_default();
        if !included(sources, name) {
            return Err(missing("Guide is outside the selected sources"));
        }
    }
    match command {
        DocsRead::Get {
            id,
            sources,
            section,
            limit_bytes,
            cursor,
        } if !is_bundled(&id) => {
            limit(limit_bytes, DOCS_READ_MAX_BYTES)?;
            let source = source_for(&id, rows)?;
            let root = canonical_root(&source.path)?;
            let path = under(&root, id.split_once('/').map_or("", |p| p.1))?;
            let kind = fs::metadata(&path).map_err(io_error)?;
            if kind.is_dir() {
                return Ok(branch(&id, true, version));
            }
            if !kind.is_file() || !id.ends_with(".md") {
                return Err(missing("Unknown docs guide"));
            }
            let fingerprint = revision(&path);
            let scope = hash(
                serde_json::to_vec(&json!(["get", id, section, fingerprint, sources]))
                    .expect("scope"),
            );
            let offset = read_cursor(cursor.as_deref(), version, &scope)?;
            if offset as u64 > kind.len() {
                return Err(expired("File offset out of range"));
            }
            let (head, truncated) = prefix(&path, 0, TEXT_WORK)?;
            let headings = readable_sections(&head, truncated);
            let (start, end) = match &section {
                None => (
                    0,
                    usize::try_from(kind.len())
                        .map_err(|_| refusal(ErrorCode::InputLimit, "File too large"))?,
                ),
                Some(section) => {
                    let found = headings.iter().find(|s| s.id == *section).ok_or_else(|| {
                        missing("Section has no complete boundary in the first 64 KiB")
                    })?;
                    (found.start, found.end)
                }
            };
            let offset = if cursor.is_some() { offset } else { start };
            if !(start..=end).contains(&offset) {
                return Err(expired("Invalid section offset"));
            }
            let text = if offset == end {
                String::new()
            } else {
                prefix(&path, offset, limit_bytes.min(end - offset))?.0
            };
            let page_end = offset + text.len();
            let (title, _) = metadata(&head, id.rsplit('/').next().unwrap_or(&id));
            Ok(paginated(
                json!({"id":id,"title":title,"version":version,"text":text,"start":offset,"end":page_end,"total_bytes":kind.len(),"fingerprint":fingerprint,"section":section,"sections":headings,"links":[]}),
                (page_end < end && page_end > offset)
                    .then(|| next_cursor(version, &scope, page_end)),
            ))
        }
        DocsRead::List {
            parent,
            sources,
            limit: count,
            cursor,
        } => {
            limit(count, DOCS_LIST_MAX)?;
            selected(rows, &sources)?;
            let scope = hash(serde_json::to_vec(&json!(["list", parent, sources])).expect("scope"));
            let mut items = Vec::new();
            if let Some(id) = &parent {
                if is_bundled(id) {
                    if included(&sources, "shellboy") {
                        items = bundled_list(Some(id))?;
                    }
                } else {
                    let source = source_for(id, rows)?;
                    if included(&sources, &source.name) {
                        let tail = id.split_once('/').map_or("", |p| p.1);
                        let root = canonical_root(&source.path)?;
                        return list_directory(
                            &root,
                            id,
                            tail,
                            count,
                            cursor.as_deref(),
                            version,
                            &scope,
                        );
                    }
                }
            } else {
                if included(&sources, "shellboy") {
                    items = bundled_list(None)?;
                }
            }
            let registered = rows
                .iter()
                .filter(|r| parent.is_none() && included(&sources, &r.name));
            let offset = read_cursor(cursor.as_deref(), version, &scope)?;
            let total = items.len() + registered.clone().count();
            if offset > total {
                return Err(expired("Offset is outside list"));
            }
            let end = (offset + count).min(total);
            let registered_skip = offset.saturating_sub(items.len());
            let mut page: Vec<_> = items.into_iter().skip(offset).take(count).collect();
            page.extend(
                registered
                    .skip(registered_skip)
                    .take(count - page.len())
                    .map(|row| {
                        branch(
                            &row.name,
                            canonical_root(&row.path).is_ok_and(|p| fs::read_dir(p).is_ok()),
                            version,
                        )
                    }),
            );
            Ok(paginated(
                json!({"version":version,"items":page}),
                (end < total).then(|| next_cursor(version, &scope, end)),
            ))
        }
        DocsRead::Search {
            query,
            parent,
            sources,
            limit: count,
            cursor,
        } => search(
            query,
            parent,
            sources,
            count,
            cursor,
            (rows, config),
            version,
        ),
        DocsRead::Get {
            id,
            sources,
            section,
            limit_bytes,
            cursor,
        } => bundled_get(id, sources, section, limit_bytes, cursor),
    }
}
fn included(filters: &[String], name: &str) -> bool {
    filters.is_empty() || filters.iter().any(|s| s == name)
}
pub(super) fn selected(rows: &[Registration], filters: &[String]) -> Result<(), ApiError> {
    if filters
        .iter()
        .any(|name| name != "shellboy" && !rows.iter().any(|row| &row.name == name))
    {
        return Err(missing("Unknown docs source filter"));
    }
    Ok(())
}
fn bundled_list(parent: Option<&str>) -> Result<Vec<Value>, ApiError> {
    let bundled = &*BUNDLED;
    if let Some(id) = parent {
        find(&bundled.docs, id)?;
    }
    Ok(bundled
        .docs
        .iter()
        .filter(|doc| doc.parent_id == parent.unwrap_or_default())
        .map(|doc| summary(doc, &bundled.version))
        .collect())
}

#[derive(Default, Serialize, Deserialize)]
struct FolderWalk {
    path: String,
    levels: Vec<(String, usize)>,
}

enum WalkStep {
    Directory(String, PathBuf),
    File(String, PathBuf),
    Unavailable(String, ObservationError),
    Advanced,
    Done,
}

impl FolderWalk {
    fn enter(&mut self, path: String, folder: &Path) {
        self.path = path;
        self.levels.push((revision(folder), 0));
    }

    fn leave(&mut self) {
        self.levels.pop();
        self.path.truncate(if self.levels.is_empty() {
            0
        } else {
            self.path.rfind('/').unwrap_or(0)
        });
    }

    fn step(
        &mut self,
        root: &Path,
        dirs: &mut BTreeMap<String, Vec<std::ffi::OsString>>,
    ) -> Result<WalkStep, ApiError> {
        use std::collections::btree_map::Entry;
        let Some((saved, next)) = self.levels.last_mut() else {
            return Ok(WalkStep::Done);
        };
        let names = match dirs.entry(self.path.clone()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let names = match under(root, &self.path) {
                    Ok(path) => {
                        if revision(&path) != *saved {
                            return Err(expired("Docs folder changed"));
                        }
                        sorted_names(&path)
                    }
                    Err(error) => Err(error.into()),
                };
                match names {
                    Ok(names) => entry.insert(names),
                    Err(reason) => {
                        let path = self.path.clone();
                        self.leave();
                        return Ok(WalkStep::Unavailable(path, reason));
                    }
                }
            }
        };
        if *next > names.len() {
            return Err(expired("Invalid folder position"));
        }
        let Some(name) = names.get(*next) else {
            dirs.remove(&self.path);
            self.leave();
            return Ok(if self.levels.is_empty() {
                WalkStep::Done
            } else {
                WalkStep::Advanced
            });
        };
        *next += 1;
        Ok(match child(root, &self.path, name) {
            Ok(Some((rel, path, false))) => WalkStep::File(rel, path),
            Ok(Some((rel, path, true))) if self.levels.len() <= FOLDER_WALK_MAX_DEPTH => {
                WalkStep::Directory(rel, path)
            }
            Ok(Some((rel, _, true))) => {
                WalkStep::Unavailable(rel, ObservationError::Label("depth_limit"))
            }
            Ok(None) => WalkStep::Advanced,
            Err(reason) => WalkStep::Unavailable(
                child_path(&self.path, &name.to_string_lossy()),
                reason.into(),
            ),
        })
    }
}

#[derive(Default, Serialize, Deserialize)]
struct SearchMark {
    matched: bool,
    incomplete: bool,
    bundled: usize,
    source: usize,
    walk: FolderWalk,
    file: Option<(String, SectionPosition, String)>,
}

const MAX_SEARCH_TERMS: usize = u16::BITS as usize;
const MAX_SEARCH_QUERY_BYTES: usize = 4096;

fn search_terms(query: &str) -> Result<Vec<String>, ApiError> {
    let mut terms = Vec::new();
    let mut add = |term: &str| {
        if terms.len() == MAX_SEARCH_TERMS {
            return Err(invalid(
                "Docs search accepts at most 16 words or quoted phrases",
            ));
        }
        terms.push(term.to_lowercase());
        Ok(())
    };
    let mut parts = query.split('"');
    while let Some(words) = parts.next() {
        for word in words.split_whitespace() {
            add(word)?;
        }
        if let Some(phrase) = parts.next() {
            if parts.clone().next().is_none() {
                return Err(invalid("Close the quoted search phrase"));
            }
            if !phrase.trim().is_empty() {
                add(phrase)?;
            }
        }
    }
    if terms.is_empty() {
        return Err(invalid("Query must contain a word or quoted phrase"));
    }
    Ok(terms)
}

// Offsets are file bytes. The overlap is reread for phrases, never for heading detection.
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
struct SectionPosition {
    offset: usize,
    overlap: usize,
    found: u16,
    fence: isize,
    continued_line: bool,
    delimiter: Option<FenceDelimiter>,
    heading: Option<usize>,
}

struct SectionHit<'a> {
    excerpt: &'a str,
    start: usize,
    end: usize,
    score: usize,
    heading: Option<usize>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct FenceDelimiter {
    run: isize,
    tail: bool,
}

impl FenceDelimiter {
    fn start(line: &str, fence: isize) -> Option<(Self, &str)> {
        let trimmed = line.trim_start_matches(' ');
        let sign = match trimmed.as_bytes().first()? {
            b'`' => 1,
            b'~' => -1,
            _ => return None,
        };
        if line.len() - trimmed.len() > 3 || (fence != 0 && sign != fence.signum()) {
            return None;
        }
        Some((
            Self {
                run: sign,
                tail: false,
            },
            &trimmed[1..],
        ))
    }

    fn extend(mut self, fragment: &str, fence: isize) -> Option<Self> {
        let marker = if self.run > 0 { b'`' } else { b'~' };
        let width = if self.tail {
            0
        } else {
            fragment.bytes().take_while(|&b| b == marker).count()
        };
        self.run = self.run.saturating_add(self.run.signum() * width as isize);
        let tail = &fragment[width..];
        self.tail |= !tail.is_empty();
        if fence != 0
            && !tail
                .bytes()
                .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
            || fence == 0 && marker == b'`' && tail.contains('`')
        {
            return None;
        }
        Some(self)
    }

    fn finish(self, fence: &mut isize) {
        if *fence == 0 && self.run.unsigned_abs() >= 3 {
            *fence = self.run;
        } else if *fence != 0 && self.run.unsigned_abs() >= fence.unsigned_abs() {
            *fence = 0;
        }
    }
}

fn section_heading(line: &str) -> bool {
    let trimmed = line.trim_start_matches(' ');
    let width = trimmed.bytes().take_while(|&byte| byte == b'#').count();
    line.len() - trimmed.len() <= 3
        && (1..=6).contains(&width)
        && (trimmed.len() == width || trimmed[width..].starts_with([' ', '\t', '\r', '\n']))
}

fn scan_sections<'a>(
    text: &'a str,
    base: usize,
    more: bool,
    terms: &[String],
    overlap_bytes: usize,
    pos: &mut SectionPosition,
    limit: usize,
) -> Vec<SectionHit<'a>> {
    let offset = pos.offset - base;
    let mut hits = Vec::new();
    let mut section = 0;
    let mut at = offset;
    let mut fence = pos.fence;
    let full = u16::MAX >> (MAX_SEARCH_TERMS - terms.len());
    // Prefer complete lines; a long line still makes bounded forward progress.
    let fresh = &text[offset..];
    let end = if more {
        fresh.rfind('\n').map_or(text.len(), |end| offset + end + 1)
    } else {
        text.len()
    };
    let record = |start: usize, end: usize, found: &mut u16, heading| {
        if *found == full || start == end {
            return None;
        }
        let content = &text[start..end];
        let lowered = content.to_lowercase();
        let mut anchor = None;
        let mut score = 0;
        for (index, term) in terms.iter().enumerate() {
            let mut matches = lowered.match_indices(term);
            if let Some((at, _)) = matches.next() {
                *found |= 1 << index;
                anchor = anchor.or(Some((at, at + term.len())));
                score += 1 + matches.count();
            }
        }
        if *found != full {
            return None;
        }
        let (start_in_fold, end_in_fold) = anchor?;
        let (from, to) = original_span(content, start_in_fold, end_in_fold);
        let before = content.ceil_char_boundary(from.saturating_sub(96));
        let after = content.floor_char_boundary(to.saturating_add(192).min(content.len()));
        Some(SectionHit {
            excerpt: &content[before..after],
            start: base + start + from,
            end: base + start + to,
            score,
            heading,
        })
    };
    for line in text[offset..end].split_inclusive('\n') {
        let continued = at == offset && pos.continued_line;
        let complete = line.ends_with('\n') || !more;
        let delimiter = if continued {
            pos.delimiter
                .take()
                .and_then(|pending| pending.extend(line, fence))
        } else {
            FenceDelimiter::start(line, fence).and_then(|(new, rest)| new.extend(rest, fence))
        };
        if complete {
            if let Some(delimiter) = delimiter {
                delimiter.finish(&mut fence);
            }
        } else {
            pos.delimiter = delimiter;
        }
        if !continued && fence == 0 && section_heading(line) {
            if let Some(hit) = record(section, at, &mut pos.found, pos.heading) {
                hits.push(hit);
            }
            if hits.len() == limit {
                *pos = SectionPosition {
                    offset: base + at,
                    ..SectionPosition::default()
                };
                return hits;
            }
            section = at;
            pos.found = 0;
            pos.heading = Some(base + at);
        }
        at += line.len();
    }
    if let Some(hit) = record(section, end, &mut pos.found, pos.heading) {
        hits.push(hit);
    }
    pos.offset = base + end;
    pos.overlap = end - text.ceil_char_boundary(section.max(end.saturating_sub(overlap_bytes)));
    pos.fence = fence;
    pos.continued_line = end > 0 && text.as_bytes()[end - 1] != b'\n';
    hits
}

fn heading_at<'a>(
    headings: &'a [Section],
    hit: &SectionHit<'_>,
    text: &str,
    terms: &[String],
) -> Option<&'a Section> {
    let start = hit.heading?;
    let heading = headings.iter().find(|heading| heading.start == start)?;
    let content = text.get(heading.start..heading.end)?.to_lowercase();
    terms
        .iter()
        .all(|term| content.contains(term))
        .then_some(heading)
}

fn search_hit(id: &str, title: &str, parent: &str, version: &str, hit: SectionHit<'_>) -> Value {
    json!({"id":id,"title":title,"parent_id":parent,"version":version,"excerpt":hit.excerpt,"spans":[{"start":hit.start,"end":hit.end}],"score":hit.score})
}
fn search(
    query: String,
    parent: Option<String>,
    sources: Vec<String>,
    count: usize,
    cursor: Option<String>,
    registry: (&[Registration], Option<&Path>),
    version: &str,
) -> Result<Value, ApiError> {
    let (rows, config) = registry;
    limit(count, DOCS_SEARCH_MAX)?;
    if query.trim().is_empty() || query.len() > MAX_SEARCH_QUERY_BYTES {
        return Err(invalid("Query must contain 1 to 4096 bytes"));
    }
    selected(rows, &sources)?;
    if let Some(id) = &parent {
        if id.len() > 4096 {
            return Err(invalid("Docs parent ID exceeds 4096 bytes"));
        }
        if is_bundled(id) {
            find(&BUNDLED.docs, id)?;
        } else {
            source_for(id, rows)?;
        }
    }
    let scope =
        hash(serde_json::to_vec(&json!(["search-atx", query, parent, sources])).expect("scope"));
    let root_rel = parent
        .as_deref()
        .and_then(|p| p.split_once('/'))
        .map_or("", |p| p.1);
    let mut pos: SearchMark = decode_cursor(cursor.as_deref(), version, &scope)?;
    let depth = if pos.walk.path == root_rel {
        Some(0)
    } else {
        let tail = if root_rel.is_empty() {
            Some(pos.walk.path.as_str())
        } else {
            pos.walk
                .path
                .strip_prefix(root_rel)
                .and_then(|tail| tail.strip_prefix('/'))
        };
        tail.map(|tail| tail.split('/').count())
    };
    if (!pos.walk.levels.is_empty()
        && (depth.is_none_or(|n| n > FOLDER_WALK_MAX_DEPTH || n + 1 != pos.walk.levels.len())
            || pos
                .file
                .as_ref()
                .is_some_and(|(name, _, _)| name.contains('/'))))
        || (pos.walk.levels.is_empty()
            && (!pos.walk.path.is_empty()
                || pos
                    .file
                    .as_ref()
                    .is_some_and(|(name, _, _)| name != root_rel)))
    {
        return Err(expired("Invalid search position"));
    }
    let terms = search_terms(&query)?;
    let overlap_bytes = query.len() * 4;
    let mut hits = Vec::new();
    let mut unavailable = Vec::new();
    let mut work = 0;
    let bundled = &BUNDLED.docs;
    let mut bundled_hits: Vec<_> = bundled
        .iter()
        .enumerate()
        .filter(|(_, d)| {
            included(&sources, "shellboy")
                && !category(&d.id)
                && parent
                    .as_ref()
                    .is_none_or(|p| d.id == *p || descendant(d, p, bundled))
        })
        .flat_map(|(index, d)| {
            let fingerprint = BUNDLED.hashes[index].get_or_init(|| hash(&d.text));
            let headings = BUNDLED.sections[index].get_or_init(|| sections(&d.text));
            scan_sections(
                &d.text,
                0,
                false,
                &terms,
                overlap_bytes,
                &mut SectionPosition::default(),
                usize::MAX,
            )
            .into_iter()
            .map({
                let terms = &terms;
                move |section| {
                    let anchor = heading_at(headings, &section, &d.text, terms);
                    let mut found = search_hit(&d.id, &d.title, &d.parent_id, version, section);
                    attach_reader(&mut found, &d.id, anchor, fingerprint, None);
                    found["content_hash"] = json!(fingerprint);
                    found
                }
            })
        })
        .collect();
    bundled_hits.sort_by(|a, b| {
        b["score"]
            .as_u64()
            .cmp(&a["score"].as_u64())
            .then_with(|| a["id"].as_str().cmp(&b["id"].as_str()))
    });
    if pos.bundled > bundled_hits.len() || pos.source > rows.len() {
        return Err(expired("Invalid search position"));
    }
    let bundled_count = bundled_hits.len();
    hits.extend(bundled_hits.into_iter().skip(pos.bundled).take(count));
    pos.bundled += hits.len();
    let cursor_fits = |mark: &SearchMark| next_cursor(version, &scope, mark).len() <= CURSOR_BYTES;
    let mut dirs = BTreeMap::new();
    let mut current_root = None;
    while pos.source < rows.len() && hits.len() < count && work < DOCS_SEARCH_MAX {
        let row = &rows[pos.source];
        if !included(&sources, &row.name)
            || parent
                .as_ref()
                .is_some_and(|p| p.split('/').next() != Some(row.name.as_str()))
        {
            pos.source += 1;
            work += 1;
            continue;
        }
        if current_root
            .as_ref()
            .is_none_or(|(source, _)| *source != pos.source)
        {
            dirs.clear();
            match canonical_root(&row.path) {
                Ok(root) => current_root = Some((pos.source, root)),
                Err(_) => {
                    unavailable.push(branch(&row.name, false, version));
                    pos.walk = FolderWalk::default();
                    pos.file = None;
                    pos.source += 1;
                    work += 1;
                    continue;
                }
            }
        }
        let (_, root) = current_root.as_ref().expect("opened source root");
        if let Some((name, mut position, rev)) = pos.file.take() {
            let offset = position
                .offset
                .checked_sub(position.overlap)
                .filter(|_| position.overlap <= overlap_bytes)
                .ok_or_else(|| expired("Invalid search overlap"))?;
            work += 1;
            let rel = child_path(&pos.walk.path, &name);
            let observation = under(root, &rel).and_then(|path| {
                let meta = fs::metadata(&path).map_err(io_error)?;
                Ok((path, meta))
            });
            let (path, meta) = match observation {
                Ok(value) => value,
                Err(reason) => {
                    unavailable
                        .push(json!({"source":row.name,"path":rel,"reason":ObservationError::from(reason).report()}));
                    pos.advance_source_if_idle();
                    continue;
                }
            };
            if revision(&path) != rev
                || offset as u64 > meta.len()
                || !meta.is_file()
                || !rel.ends_with(".md")
            {
                return Err(expired("Invalid or changed docs file"));
            }
            let (text, more) = match prefix(&path, offset, TEXT_WORK) {
                Ok(value) => value,
                Err(reason) => {
                    unavailable
                        .push(json!({"source":row.name,"path":rel,"reason":ObservationError::from(reason).report()}));
                    pos.advance_source_if_idle();
                    continue;
                }
            };
            let id = format!("{}/{rel}", row.name);
            let (dir, basename) = id.rsplit_once('/').expect("guide id");
            if position.overlap > text.len() || !text.is_char_boundary(position.overlap) {
                return Err(expired("Invalid search position"));
            }
            let title = if offset == 0 {
                metadata(&text, basename).0
            } else {
                basename.into()
            };
            let headings = if offset == 0 {
                readable_sections(&text, more)
            } else {
                Vec::new()
            };
            for section in scan_sections(
                &text,
                offset,
                more,
                &terms,
                overlap_bytes,
                &mut position,
                count - hits.len(),
            ) {
                let anchor = heading_at(&headings, &section, &text, &terms);
                let mut found = search_hit(&id, &title, dir, version, section);
                attach_reader(&mut found, &id, anchor, &rev, config);
                hits.push(found);
            }
            if more || position.offset < offset + text.len() {
                pos.file = Some((name, position, rev));
            } else {
                pos.advance_source_if_idle();
            }
            continue;
        }
        work += 1;
        if pos.walk.levels.is_empty() {
            match under(root, root_rel) {
                Ok(path) if path.is_dir() => {
                    if !pos.admit_folder(root_rel, &path, &cursor_fits) {
                        unavailable.push(long_path(&row.name, root_rel));
                        continue;
                    }
                }
                Ok(path) if path.is_file() && root_rel.ends_with(".md") => {
                    if !pos.admit_file((root_rel.into(), revision(&path)), &cursor_fits) {
                        unavailable.push(long_path(&row.name, root_rel));
                    }
                    continue;
                }
                _ => {
                    unavailable.push(branch(&row.name, false, version));
                    pos.source += 1;
                    continue;
                }
            }
        }
        match pos.walk.step(root, &mut dirs)? {
            WalkStep::Directory(rel, path) => {
                if !pos.admit_folder(&rel, &path, &cursor_fits) {
                    unavailable.push(long_path(&row.name, &rel));
                }
            }
            WalkStep::File(rel, path) => {
                let name = rel.rsplit('/').next().expect("guide filename");
                if !pos.admit_file((name.into(), revision(&path)), &cursor_fits) {
                    unavailable.push(long_path(&row.name, &rel));
                }
            }
            WalkStep::Unavailable(path, reason) => {
                unavailable.push(json!({"source":row.name,"path":path,"reason":reason.report()}));
                pos.advance_source_if_idle();
            }
            WalkStep::Done => pos.source += 1,
            WalkStep::Advanced => {}
        }
    }
    pos.matched |= !hits.is_empty();
    pos.incomplete |= !unavailable.is_empty();
    let next = (pos.source < rows.len() || pos.bundled < bundled_count)
        .then(|| next_cursor(version, &scope, &pos));
    let mut result =
        json!({"version":version,"mode":"keyword","items":hits,"unavailable":unavailable});
    if next.is_none() && !pos.matched {
        let scope: Vec<_> = std::iter::once("shellboy")
            .chain(rows.iter().map(|row| row.name.as_str()))
            .filter(|name| included(&sources, name))
            .filter(|name| {
                parent
                    .as_deref()
                    .is_none_or(|id| id.split('/').next() == Some(*name))
            })
            .collect();
        if pos.incomplete {
            result["selected_sources"] = json!(scope);
            result["complete"] = json!(false);
            result["hint"] =
                json!("No match in the content searched; some content was unavailable.");
        } else {
            result["searched_sources"] = json!(scope);
            result["hint"] = json!("No section contained all the words; try fewer words.");
        }
    }
    Ok(paginated(result, next))
}

impl SearchMark {
    fn admit_folder(&mut self, rel: &str, path: &Path, fits: &impl Fn(&Self) -> bool) -> bool {
        self.walk.enter(rel.into(), path);
        self.walk.levels.last_mut().expect("entered folder").1 = FOLDER_WALK_MAX_ENTRIES;
        if fits(self) {
            self.walk.levels.last_mut().expect("entered folder").1 = 0;
            return true;
        }
        self.walk.leave();
        self.advance_source_if_idle();
        false
    }

    fn admit_file(&mut self, (name, rev): (String, String), fits: &impl Fn(&Self) -> bool) -> bool {
        // Reserve the full offset width at entry so a later chunk always fits.
        self.file = Some((
            name,
            SectionPosition {
                offset: usize::MAX,
                overlap: MAX_SEARCH_QUERY_BYTES * 4,
                found: u16::MAX,
                fence: isize::MIN,
                continued_line: false,
                delimiter: Some(FenceDelimiter {
                    run: isize::MIN,
                    tail: false,
                }),
                heading: Some(usize::MAX),
            },
            rev,
        ));
        if fits(self) {
            self.file.as_mut().expect("admitted file").1 = SectionPosition::default();
            return true;
        }
        self.file = None;
        self.advance_source_if_idle();
        false
    }

    fn advance_source_if_idle(&mut self) {
        if self.walk.levels.is_empty() {
            self.source += 1;
        }
    }
}

fn long_path(source: &str, path: &str) -> Value {
    json!({"source":source,"path":path,"reason":"path_too_long"})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_non_unicode_reader_scope_does_not_hide_the_search_hit() {
        use std::os::unix::ffi::OsStrExt;
        let root = tempfile::tempdir().unwrap();
        let content = "# Guide\n\n## Reading\n\nnative-config-witness\n";
        fs::write(root.path().join("a.md"), content).unwrap();
        fs::write(root.path().join("b.md"), content).unwrap();
        let rows = [Registration {
            name: "local".into(),
            path: root.path().to_owned(),
        }];
        let config = Path::new(std::ffi::OsStr::from_bytes(b"native-\xff.toml"));
        let read = |cursor| {
            browse(
                DocsRead::Search {
                    query: "native-config-witness".into(),
                    parent: None,
                    sources: vec!["local".into()],
                    limit: 1,
                    cursor,
                },
                &rows,
                Some(config),
            )
            .unwrap()
        };
        let first = read(None);
        let cursor = first["next_cursor"].as_str().unwrap().to_owned();
        for (page, file) in [(first, "a.md"), (read(Some(cursor)), "b.md")] {
            let hit = &page["items"][0];
            assert!(
                hit["ref"]
                    .as_str()
                    .unwrap()
                    .starts_with(&format!("docs:local/{file}"))
            );
            let original = browse(
                DocsRead::Get {
                    id: format!("local/{file}"),
                    sources: vec![],
                    section: None,
                    limit_bytes: 1024,
                    cursor: None,
                },
                &rows,
                Some(config),
            )
            .unwrap();
            assert_eq!(original["text"], content);
            assert!(hit["indexed_fingerprint"].is_string());
            assert_eq!(hit["indexed_fingerprint"], original["fingerprint"]);
            assert_eq!(hit["owner_read"]["unavailable"], "config_path_not_unicode");
            assert!(hit["owner_read"].get("args").is_none());
        }
    }

    #[cfg(unix)]
    #[test]
    fn deep_escaped_search_resumes_with_the_production_cursor_limit() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap();
        let component = "\"".repeat(180);
        let relative = [component.as_str(); 3].join("/");
        let deep = path.join(&relative);
        fs::create_dir_all(deep.join(format!("z{component}"))).unwrap();
        fs::write(deep.join("a.md"), "cursor-witness").unwrap();
        fs::write(deep.join("b.md"), "cursor-witness").unwrap();
        let rows = [Registration {
            name: "local".into(),
            path,
        }];
        let search = |cursor| {
            search(
                "cursor-witness".into(),
                Some("local".into()),
                vec!["local".into()],
                1,
                cursor,
                (&rows, None),
                "fixture",
            )
            .unwrap()
        };
        let first = search(None);
        assert_eq!(first["items"][0]["id"], format!("local/{relative}/a.md"));
        let cursor = first["next_cursor"].as_str().unwrap();
        let second = search(Some(cursor.into()));
        assert_eq!(second["items"][0]["id"], format!("local/{relative}/b.md"));
    }

    #[cfg(unix)]
    #[test]
    fn search_refuses_an_oversized_file_marker_and_keeps_its_sibling() {
        let root = tempfile::tempdir_in("/tmp").unwrap();
        let path = root.path().canonicalize().unwrap();
        let component = "\x01".repeat(26);
        let relative = vec![component.as_str(); 26].join("/");
        let deep = path.join(&relative);
        fs::create_dir_all(&deep).unwrap();
        let oversized = "\x01".repeat(246) + ".md";
        fs::write(deep.join(&oversized), "cursor-witness").unwrap();
        fs::write(deep.join("a.md"), "cursor-witness").unwrap();
        fs::write(deep.join("b.md"), "cursor-witness").unwrap();
        let rows = [Registration {
            name: "local".into(),
            path,
        }];
        let search = |cursor| {
            browse(
                DocsRead::Search {
                    query: "cursor-witness".into(),
                    parent: Some("local".into()),
                    sources: vec!["local".into()],
                    limit: 1,
                    cursor,
                },
                &rows,
                None,
            )
            .unwrap()
        };
        let page = search(None);
        assert_eq!(
            page["unavailable"],
            json!([{"source":"local","path":format!("{relative}/{oversized}"),"reason":"path_too_long"}])
        );
        assert_eq!(page["items"][0]["id"], format!("local/{relative}/a.md"));
        let cursor = page["next_cursor"].as_str().expect("next sibling cursor");
        assert!(cursor.len() <= CURSOR_BYTES);
        let resumed = search(Some(cursor.into()));
        assert_eq!(resumed["items"][0]["id"], format!("local/{relative}/b.md"));
        assert!(resumed["unavailable"].as_array().unwrap().is_empty());
    }

    fn section_search(
        query: &str,
        rows: &[Registration],
        cursor: Option<String>,
    ) -> Result<Value, ApiError> {
        search(
            query.into(),
            Some("local".into()),
            vec!["local".into()],
            DOCS_SEARCH_MAX,
            cursor,
            (rows, None),
            "fixture",
        )
    }

    fn registered_guide(text: &str) -> (tempfile::TempDir, [Registration; 1]) {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap();
        fs::write(path.join("guide.md"), text).unwrap();
        (
            root,
            [Registration {
                name: "local".into(),
                path,
            }],
        )
    }

    #[test]
    fn search_requires_all_words_in_one_section_in_any_order() {
        let (_root, rows) = registered_guide(
            "alpha\n# First\nBETA\n\n````md\n# Not a heading\n````\nALPHA\n# Second\nbeta\n# Third\nalpha\n",
        );
        let page = section_search("alpha beta", &rows, None).unwrap();
        let items = page["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["ref"], "docs:local/guide.md#first");
    }

    #[test]
    fn search_keeps_quoted_words_together() {
        let (_root, rows) = registered_guide(
            "# Separate\nlaunch the service now through the shell\n# Phrase\nShell can LAUNCH SERVICE\n",
        );
        let page = section_search(r#""launch service" shell"#, &rows, None).unwrap();
        let items = page["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["ref"], "docs:local/guide.md#phrase");
    }

    #[test]
    fn registered_section_match_survives_a_chunk_and_page_boundary() {
        let query = r#"alpha "quoted phrase""#;
        let initial = "# Guide\n";
        // Split the phrase at the first byte seam, then place the other word
        // beyond a whole traversal budget so restoring the found bits matters.
        let text = initial.to_owned()
            + &"x".repeat(TEXT_WORK - initial.len() - 6)
            + "quoted phrase\n"
            + &"padding\n".repeat(DOCS_SEARCH_MAX * TEXT_WORK / "padding\n".len())
            + "\nalpha\n# Other\nalpha\n";
        let (_root, rows) = registered_guide(&text);
        let mut cursor = None;
        let mut resumed = false;
        let mut hits = Vec::new();
        loop {
            resumed |= cursor.is_some();
            let page = section_search(query, &rows, cursor).unwrap();
            hits.extend(
                page["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .cloned()
                    .map(|hit| (resumed, hit)),
            );
            cursor = page["next_cursor"].as_str().map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
        let [(true, hit)] = hits.as_slice() else {
            panic!("expected one hit after resuming search, got {hits:?}");
        };
        let pointer = hit["ref"].as_str().unwrap();
        assert_eq!(pointer, "docs:local/guide.md");
        assert_readable_pointer(pointer, &rows, &["alpha", "quoted phrase"]);
    }

    fn assert_readable_pointer(pointer: &str, rows: &[Registration], terms: &[&str]) {
        let path = pointer.strip_prefix("docs:").unwrap();
        let (id, section) = path
            .split_once('#')
            .map_or((path, None), |(id, section)| (id, Some(section)));
        let mut text = String::new();
        let mut cursor = None;
        loop {
            let page = browse(
                DocsRead::Get {
                    id: id.into(),
                    sources: vec![],
                    section: section.map(str::to_owned),
                    limit_bytes: DOCS_READ_MAX_BYTES,
                    cursor,
                },
                rows,
                None,
            )
            .unwrap();
            text.push_str(page["text"].as_str().unwrap());
            cursor = page["next_cursor"].as_str().map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
        let text = text.to_lowercase();
        assert!(terms.iter().all(|term| text.contains(term)), "{pointer}");
    }

    #[test]
    fn search_pointer_opens_the_matched_atx_section_or_document() {
        let (_root, rows) = registered_guide(
            "preamble
# Parent
searchneedle
> ## Nested
> searchword
# Sibling
",
        );
        let text = "# Large
searchneedle
"
        .to_owned()
            + &"x".repeat(TEXT_WORK)
            + "
searchword
";
        fs::write(rows[0].path.join("large.md"), text).unwrap();
        fs::write(
            rows[0].path.join("setext.md"),
            "# Parent\nsearchneedle\n\nSibling\n=======\nsearchword\n",
        )
        .unwrap();
        for (parent, query, expected) in [
            (
                "local",
                "searchword searchneedle",
                vec![
                    "docs:local/guide.md#parent",
                    "docs:local/large.md",
                    "docs:local/setext.md",
                ],
            ),
            ("shellboy/docs", "semantic search", vec![]),
        ] {
            let page = browse(
                DocsRead::Search {
                    query: query.into(),
                    parent: Some(parent.into()),
                    sources: vec![],
                    limit: 100,
                    cursor: None,
                },
                &rows,
                None,
            )
            .unwrap();
            let hits = page["items"].as_array().unwrap();
            assert!(!hits.is_empty());
            assert!(page.get("next_cursor").is_none());
            if !expected.is_empty() {
                assert_eq!(
                    hits.iter()
                        .map(|hit| hit["ref"].as_str().unwrap())
                        .collect::<Vec<_>>(),
                    expected
                );
            }
            for hit in hits {
                let pointer = hit["ref"].as_str().unwrap();
                let terms: Vec<_> = query.split_whitespace().collect();
                assert_readable_pointer(pointer, &rows, &terms);
            }
        }
    }

    #[test]
    fn split_fence_delimiter_does_not_turn_code_into_a_section() {
        let text = "# Guide
alpha
```
```"
        .to_owned()
            + &" ".repeat(TEXT_WORK)
            + "not a closer
# Code
beta
```
# Other
";
        let (_root, rows) = registered_guide(&text);
        let page = section_search("alpha beta", &rows, None).unwrap();
        assert_eq!(page["items"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn terminal_empty_search_reports_incomplete_coverage() {
        let (_root, mut rows) = registered_guide(
            "# Guide
alpha
",
        );
        rows[0].path.push("unavailable");
        let page = section_search("notfound", &rows, None).unwrap();
        assert_eq!(page["items"], json!([]));
        assert_eq!(page["selected_sources"], json!(["local"]));
        assert_eq!(page["complete"], false);
        assert!(page.get("searched_sources").is_none());
        assert!(!page["unavailable"].as_array().unwrap().is_empty());
    }

    #[test]
    fn terminal_empty_search_names_its_sources_and_offers_a_hint() {
        let (_root, rows) = registered_guide("# First\nalpha\n# Second\nbeta\n");
        let page = section_search("alpha beta", &rows, None).unwrap();
        assert_eq!(page["items"], json!([]));
        assert_eq!(page["searched_sources"], json!(["local"]));
        assert!(page["hint"].as_str().is_some_and(|hint| !hint.is_empty()));
    }

    #[test]
    fn search_refuses_more_than_sixteen_terms() {
        let (_root, rows) = registered_guide("alpha\n");
        let sixteen_terms = "alpha ".repeat(16);
        assert_eq!(
            section_search(&sixteen_terms, &rows, None).unwrap()["items"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let error = section_search(&(sixteen_terms + "beta"), &rows, None).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidArgument);
    }

    #[test]
    fn over_cap_folder_reports_its_branch_and_keeps_healthy_docs_visible() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap();
        fs::create_dir(path.join("a-wide")).unwrap();
        fs::create_dir(path.join("b-healthy")).unwrap();
        for i in 0..=crate::input_path::FOLDER_WALK_MAX_ENTRIES {
            File::create(path.join("a-wide").join(i.to_string())).unwrap();
        }
        fs::write(path.join("b-healthy/guide.md"), "# Branch witness\n").unwrap();
        let rows = [Registration {
            name: "local".into(),
            path,
        }];
        let list = |parent: &str| {
            browse(
                DocsRead::List {
                    parent: Some(parent.into()),
                    sources: vec![],
                    limit: 20,
                    cursor: None,
                },
                &rows,
                None,
            )
            .unwrap()
        };
        assert_eq!(list("local/a-wide")["unavailable"][0]["reason"], "too_wide");
        assert_eq!(
            list("local/b-healthy")["items"][0]["id"],
            "local/b-healthy/guide.md"
        );
        let search = browse(
            DocsRead::Search {
                query: "Branch witness".into(),
                parent: Some("local".into()),
                sources: vec!["local".into()],
                limit: 20,
                cursor: None,
            },
            &rows,
            None,
        )
        .unwrap();
        assert_eq!(search["unavailable"][0]["reason"], "too_wide");
        assert_eq!(search["items"][0]["id"], "local/b-healthy/guide.md");
    }

    #[test]
    fn registration_and_ownerless_browse_share_the_same_config() {
        let root = tempfile::tempdir().unwrap();
        let cwd = root.path().canonicalize().unwrap();
        let config = cwd.join("config.toml");
        let folder = cwd.join("skills");
        fs::create_dir_all(folder.join("demo")).unwrap();
        fs::write(
            folder.join("demo/SKILL.md"),
            "# Literal heading\n\nLook up frobnicate here.\n",
        )
        .unwrap();
        let run = |command| configured_response(command, Some(&config), &cwd);
        let manage = |command| source_response(command, Some(&config), &cwd);
        let add = || SourceCommand::Add {
            name: "recipes".into(),
            path: "skills".into(),
        };
        assert_eq!(manage(add())["result"]["written"], true);
        assert_eq!(manage(add())["result"]["written"], false);
        assert!(
            fs::read_to_string(&config)
                .unwrap()
                .contains("[[docs.sources]]")
        );
        let list = run(DocsRead::List {
            parent: Some("recipes/demo".into()),
            sources: vec!["shellboy".into(), "recipes".into()],
            limit: 1,
            cursor: None,
        });
        assert_eq!(list["result"]["items"][0]["title"], "Literal heading");
        assert_eq!(
            list["result"]["items"][0]["summary"],
            "Look up frobnicate here."
        );
        let get = |sources| {
            run(DocsRead::Get {
                id: "recipes/demo/SKILL.md".into(),
                sources,
                section: None,
                limit_bytes: 64,
                cursor: None,
            })
        };
        assert_eq!(
            get(vec!["shellboy".into()])["error"]["code"],
            "target_unavailable"
        );
        assert_eq!(
            get(vec!["shellboy".into(), "recipes".into()])["result"]["text"],
            "# Literal heading\n\nLook up frobnicate here.\n"
        );
        let query = run(DocsRead::Search {
            parent: None,
            sources: vec!["recipes".into()],
            query: "frobnicate".into(),
            limit: 1,
            cursor: None,
        });
        assert_eq!(query["result"]["items"][0]["id"], "recipes/demo/SKILL.md");
        fs::rename(&folder, cwd.join("moved")).unwrap();
        let list = run(DocsRead::List {
            parent: None,
            sources: Vec::new(),
            limit: 50,
            cursor: None,
        });
        assert_eq!(list["result"]["items"][0]["id"], "shellboy");
        assert_eq!(
            list["result"]["items"][1]["availability"]["state"],
            "unavailable"
        );
        assert_eq!(
            manage(SourceCommand::Remove {
                name: "recipes".into()
            })["ok"],
            true
        );
        assert!(cwd.join("moved/demo/SKILL.md").is_file());
    }
}
