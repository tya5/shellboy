//! SQLite declarations for global and exact-Thread instruction layers.
use super::*;
use crate::{
    instructions::{CaptureLayer, Layer, LayerSource, ProjectLayer},
    protocol::{
        LayerArgs, LayerListArgs, LayerReadArgs, LayerReadCursor, LayerReadResult, LayerResult,
        MAX_FRAME_BYTES, Page, PageCursor,
    },
};
use rusqlite::{Connection, OptionalExtension, params};
use shellboy_protocol::layer::LayerMutationOutcome;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Add,
    Get,
    Update,
    Remove,
}

fn result() -> LayerResult {
    LayerResult {
        outcome: None,
        layer: None,
        removed: None,
        changed_by: None,
    }
}

fn fail(code: ErrorCode, message: &str) -> ApiError {
    ApiError::new(code, message)
}

fn missing() -> ApiError {
    fail(ErrorCode::NotFound, "Instruction layer not found")
}

/// An expected registration is an optimistic fence: the saved layer must still carry it.
/// A missing layer matches nothing. No expectation means no check.
fn require_registration(
    tx: &Connection,
    thread: Option<&str>,
    owner: &str,
    id: &str,
    expected: Option<&str>,
) -> Result<(), ApiError> {
    let Some(expected) = expected else {
        return Ok(());
    };
    let current: Option<Option<String>> = tx
        .query_row(
            "SELECT registration_id FROM instruction_layer WHERE thread_id IS ?1 AND owner=?2 AND id=?3",
            params![thread, owner, id],
            |row| row.get(0),
        )
        .optional()
        .map_err(storage_failure)?;
    let current = current.flatten();
    if current.as_deref() == Some(expected) {
        return Ok(());
    }
    Err(ApiError::precondition_changed(
        "registration",
        current.map(serde_json::Value::from),
        "The instruction layer changed since it was read; nothing was changed",
    ))
}

// Prefix is also the first stage of the paged global view.
const STORED_LAYER_ORDER: &str = "moved_prefix DESC,layer_order,id,owner";

pub(crate) fn scoped_layers(db: &Connection, thread: Option<&str>) -> rusqlite::Result<Vec<Layer>> {
    let mut stmt = db.prepare(&format!("SELECT id,owner,layer_order,source_json,registration_id,enabled FROM instruction_layer WHERE thread_id IS ?1 ORDER BY {STORED_LAYER_ORDER}"))?;
    stmt.query_map([thread], read_layer)?.collect()
}

pub(super) fn capture_globals(
    db: &Connection,
    launch: &[Layer],
) -> rusqlite::Result<Vec<CaptureLayer>> {
    let mut rows = Vec::new();
    for stage in Stage::stages(None) {
        match stage {
            Stage::Launch => {
                for layer in launch {
                    rows.push(CaptureLayer {
                        layer: launch_layer(db, layer)?,
                        launch_provided: true,
                    });
                }
            }
            Stage::Moved | Stage::Global => rows.extend(
                stored_segment(db, None, stage, None, -1)?
                    .into_iter()
                    .map(CaptureLayer::from),
            ),
            Stage::Project | Stage::Thread => unreachable!("global segments only"),
        }
    }
    Ok(rows)
}

fn read_layer(row: &rusqlite::Row<'_>) -> rusqlite::Result<Layer> {
    let source = serde_json::from_str(&row.get::<_, String>(3)?).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(error))
    })?;
    Ok(Layer {
        id: row.get(0)?,
        owner: row.get(1)?,
        order: row.get(2)?,
        source,
        registration_id: row.get(4)?,
        enabled: row.get(5)?,
    })
}

fn launch_layer(db: &Connection, layer: &Layer) -> rusqlite::Result<Layer> {
    let mut layer = layer.clone();
    layer.enabled = db.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM launch_instruction_disabled WHERE id=?1)",
        [&layer.id],
        |row| row.get(0),
    )?;
    Ok(layer)
}

fn agents(db: &Connection, thread: &str) -> Result<(PathBuf, bool), ApiError> {
    db.query_row(
        "SELECT agents_path,agents_enabled FROM thread WHERE id=?1 AND deleted_at IS NULL",
        [thread],
        |row| Ok((PathBuf::from(row.get::<_, String>(0)?), row.get(1)?)),
    )
    .optional()
    .map_err(storage_failure)?
    .ok_or_else(|| fail(ErrorCode::ThreadNotFound, "Thread not found"))
}

fn storage_failure(error: rusqlite::Error) -> ApiError {
    crate::storage::sqlite_api_error(&error, format!("database operation failed: {error}"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Moved,
    Global,
    Project,
    Thread,
    Launch,
}

impl Stage {
    const ORDER: [Self; 5] = [
        Self::Moved,
        Self::Launch,
        Self::Global,
        Self::Project,
        Self::Thread,
    ];

    fn scope(self, exact: Option<&str>) -> Option<&str> {
        if self.thread_scoped() { exact } else { None }
    }

    fn thread_scoped(self) -> bool {
        matches!(self, Self::Project | Self::Thread)
    }

    fn cursor_tag(self) -> u8 {
        match self {
            Self::Moved => 0,
            Self::Global => 1,
            Self::Project => 2,
            Self::Thread => 3,
            Self::Launch => 4,
        }
    }

    fn stages(exact: Option<&str>) -> impl Iterator<Item = Self> {
        Self::ORDER
            .into_iter()
            .filter(move |stage| exact.is_some() || !stage.thread_scoped())
    }

    fn saved(exact: Option<&str>) -> Self {
        if exact.is_some() {
            Self::Thread
        } else {
            Self::Global
        }
    }

    fn declaration(self, layer: &Layer, exact: Option<&str>) -> Value {
        let thread = self.scope(exact);
        let mut value = json!({"id":layer.id,"owner":layer.owner,"order":layer.order,"source":layer.source,
            "scope":if thread.is_some() { "thread" } else { "global" }, "thread_id":thread,
            "read_only":matches!(self, Self::Project | Self::Launch), "enabled":layer.enabled, "registration_id":layer.registration_id});
        if self == Self::Launch {
            value["launch_provided"] = true.into();
        }
        value
    }

    fn observe(self, layer: &Layer, exact: Option<&str>) -> Value {
        let mut value = self.declaration(layer, exact);
        match layer
            .source
            .observe_with_project_limit(self == Self::Project)
        {
            Ok(text) => {
                value["bytes"] = json!(text.len());
                value["hash"] = json!(crate::digest::sha256_hex(&text));
            }
            Err(reason) => {
                value["bytes"] = Value::Null;
                value["hash"] = Value::Null;
                value["skip_reason"] = json!(reason);
            }
        }
        value
    }
}

type Anchor = (Stage, i64, String, String);

struct PointRead {
    layer: Layer,
    project: Option<ProjectLayer<String>>,
}

fn point(
    tx: &Connection,
    action: Action,
    args: &LayerArgs,
) -> Result<(LayerResult, Option<PointRead>), ApiError> {
    let thread = args.thread_id.as_deref();
    let owner = args.owner.as_deref().unwrap_or("user");
    let id = args.id.as_deref().expect("validated layer ID");
    let project = thread.map(|thread| agents(tx, thread)).transpose()?;
    let mut reply = result();
    if let Some(entry) = ProjectLayer::select(thread, owner, id)
        .map_err(|message| fail(ErrorCode::InvalidArgument, message))?
    {
        let (path, was_enabled) = project.expect("exact Thread path");
        if action == Action::Get {
            return Ok((
                reply,
                Some(PointRead {
                    layer: entry.declaration(path, was_enabled),
                    project: Some(entry.into_owned()),
                }),
            ));
        }
        let enabled = args.enabled.expect("validated project toggle");
        if enabled != was_enabled {
            tx.execute(
                "UPDATE thread SET agents_enabled=?2 WHERE id=?1",
                params![entry.thread, enabled],
            )
            .map_err(storage_failure)?;
        }
        reply.outcome = Some((enabled != was_enabled).into());
        reply.layer = Some(Stage::Project.declaration(&entry.declaration(path, enabled), thread));
        return Ok((reply, None));
    }
    match action {
        Action::Get => {
            let layer = tx.query_row("SELECT id,owner,layer_order,source_json,registration_id,enabled FROM instruction_layer WHERE thread_id IS ?1 AND owner=?2 AND id=?3", params![thread,owner,id], read_layer)
                .optional().map_err(storage_failure)?.ok_or_else(missing)?;
            return Ok((
                reply,
                Some(PointRead {
                    layer,
                    project: None,
                }),
            ));
        }
        Action::Remove => {
            require_registration(tx, thread, owner, id, args.registration_id.as_deref())?;
            let removed = tx
                .execute(
                    "DELETE FROM instruction_layer WHERE thread_id IS ?1 AND owner=?2 AND id=?3",
                    params![thread, owner, id],
                )
                .map_err(storage_failure)?
                != 0;
            reply.removed = Some(removed);
            reply.outcome = Some(removed.into());
        }
        Action::Add | Action::Update => {
            if action == Action::Update {
                require_registration(tx, thread, owner, id, args.registration_id.as_deref())?;
            }
            let source = if args.file.is_some() || args.text.is_some() {
                Some(crate::protocol::validation::layer_source(args)?)
            } else {
                None
            };
            if action == Action::Update && source.is_none() {
                let saved = tx.query_row("SELECT id,owner,layer_order,source_json,registration_id,enabled FROM instruction_layer WHERE thread_id IS ?1 AND owner=?2 AND id=?3", params![thread,owner,id], read_layer)
                    .optional().map_err(storage_failure)?.ok_or_else(missing)?;
                if args.order.is_none_or(|order| order == saved.order)
                    && args.enabled.is_none_or(|enabled| enabled == saved.enabled)
                {
                    reply.layer = Some(Stage::saved(thread).declaration(&saved, thread));
                    reply.outcome = Some(LayerMutationOutcome::Unchanged);
                    return Ok((reply, None));
                }
            }
            let source_json = source
                .as_ref()
                .map(|source| serde_json::to_string(source).expect("validated source encodes"));
            // A toggle alone does not replace the registration or invalidate a selected file read.
            let registration = source.as_ref().map(|_| uuid::Uuid::new_v4().to_string());
            let sql = if action == Action::Add {
                "INSERT INTO instruction_layer(thread_id,owner,id,registration_id,layer_order,source_json,enabled) VALUES (?1,?2,?3,?4,COALESCE(?5,0),?6,COALESCE(?7,1)) ON CONFLICT DO NOTHING RETURNING id,owner,layer_order,source_json,registration_id,enabled"
            } else {
                "UPDATE instruction_layer SET registration_id=COALESCE(?4,registration_id),layer_order=COALESCE(?5,layer_order),source_json=COALESCE(?6,source_json),enabled=COALESCE(?7,enabled) WHERE thread_id IS ?1 AND owner=?2 AND id=?3 RETURNING id,owner,layer_order,source_json,registration_id,enabled"
            };
            let mut stmt = tx.prepare_cached(sql).map_err(storage_failure)?;
            let args = params![
                thread,
                owner,
                id,
                registration,
                args.order,
                source_json,
                args.enabled
            ];
            let layer = stmt
                .query_row(args, read_layer)
                .optional()
                .map_err(storage_failure)?
                .ok_or_else(|| {
                    if action == Action::Add {
                        fail(
                            ErrorCode::OperationConflict,
                            "Instruction layer already exists",
                        )
                    } else {
                        missing()
                    }
                })?;
            reply.outcome = Some(LayerMutationOutcome::Changed);
            reply.layer = Some(Stage::saved(thread).declaration(&layer, thread));
        }
    }
    Ok((reply, None))
}

impl Control {
    pub(super) async fn layer_command(
        &self,
        action: Action,
        args: LayerArgs,
        caller: Option<&Origin>,
    ) -> Result<Value, ApiError> {
        if args.enabled.is_some() && caller.is_some() {
            return Err(fail(
                ErrorCode::InvalidArgument,
                "Changing enabled requires external owner access",
            ));
        }
        let thread = args.thread_id.clone();
        if thread.is_none()
            && let Some(layer) = self.launch.layers.iter().find(|layer| {
                args.owner.as_deref() == Some(&layer.owner) && args.id.as_deref() == Some(&layer.id)
            })
        {
            if args.registration_id.is_some() {
                return Err(fail(
                    ErrorCode::InvalidArgument,
                    "Select the registration for a saved layer only",
                ));
            }
            let layer = layer.clone();
            if action == Action::Update && args.file.is_none() && args.text.is_none() {
                let enabled = args.enabled.expect("validated launch toggle");
                let clock = self.change_clock.clone();
                let (layer, changed) = self.store.database.call(move |db| {
                    let sql = if enabled {
                        "DELETE FROM launch_instruction_disabled WHERE id=?1"
                    } else {
                        "INSERT INTO launch_instruction_disabled(id) VALUES(?1) ON CONFLICT DO NOTHING"
                    };
                    let changed = db.execute(sql, [&layer.id])? != 0;
                    if changed {
                        clock.record_config_changed();
                    }
                    Ok((Layer { enabled, ..layer }, changed))
                }).await.map_err(crate::app::storage_error)?;
                let mut reply = result();
                reply.outcome = Some(changed.into());
                reply.layer = Some(Stage::Launch.declaration(&layer, None));
                reply.changed_by = caller.map(Origin::identity);
                return encode(reply);
            }
            if action != Action::Get {
                return Err(fail(
                    ErrorCode::OperationConflict,
                    "Launch instruction files are read-only",
                ));
            }
            let layer = self
                .store
                .database
                .call(move |db| Ok(launch_layer(db, &layer)?))
                .await
                .map_err(crate::app::storage_error)?;
            let mut reply = result();
            reply.layer = Some(
                self.store
                    .instructions
                    .file_work(move || Ok(Stage::Launch.observe(&layer, None)))
                    .await?,
            );
            return encode(reply);
        }
        let clock = self.change_clock.clone();
        let (mut reply, read) = self
            .store
            .database
            .call(move |db| {
                let tx = db.transaction()?;
                let reply = point(&tx, action, &args);
                if let Ok((result, _)) = &reply {
                    tx.commit()?;
                    if result.outcome == Some(LayerMutationOutcome::Changed) {
                        clock.record_config_changed();
                    }
                }
                Ok(reply)
            })
            .await
            .map_err(crate::app::storage_error)??;
        if let Some(read) = read {
            reply.layer = Some(
                self.store
                    .instructions
                    .file_work(move || {
                        Ok(match read.project {
                            Some(project) => {
                                Stage::Project.observe(&read.layer, Some(&project.thread))
                            }
                            None => Stage::saved(thread.as_deref())
                                .observe(&read.layer, thread.as_deref()),
                        })
                    })
                    .await?,
            );
        } else {
            reply.changed_by = caller.map(Origin::identity);
        }
        encode(reply)
    }

    async fn read_declaration(
        &self,
        args: LayerReadArgs,
    ) -> Result<(PathBuf, Option<PathBuf>), ApiError> {
        let stale = || {
            fail(
                ErrorCode::OperationConflict,
                "Instruction layer declaration changed; select it again",
            )
        };
        let layer = if args.launch_provided {
            let owner = args.owner.as_deref().unwrap_or("user");
            (
                self.launch
                    .layers
                    .iter()
                    .find(|layer| layer.owner == owner && layer.id == args.id)
                    .cloned()
                    .ok_or_else(missing)?,
                None,
            )
        } else {
            let key = LayerArgs {
                thread_id: args.thread_id,
                owner: args.owner,
                id: Some(args.id),
                order: None,
                file: None,
                text: None,
                registration_id: None,
                enabled: None,
            };
            self.store
                .database
                .call(move |db| {
                    Ok((|| {
                        let (_, read) = point(db, Action::Get, &key)?;
                        let read = read.expect("layer get resolves one declaration");
                        let cwd = read
                            .project
                            .map(|entry| {
                                db.query_row(
                                    "SELECT cwd FROM thread WHERE id=?1 AND deleted_at IS NULL",
                                    [&entry.thread],
                                    |row| row.get::<_, String>(0),
                                )
                                .map(PathBuf::from)
                                .map_err(storage_failure)
                            })
                            .transpose()?;
                        Ok::<_, ApiError>((read.layer, cwd))
                    })())
                })
                .await
                .map_err(crate::app::storage_error)??
        };
        let (layer, cwd) = layer;
        if layer.registration_id != args.registration_id {
            return Err(stale());
        }
        let LayerSource::File { path } = layer.source else {
            return Err(fail(
                ErrorCode::InvalidArgument,
                "Instruction layer is not file-backed",
            ));
        };
        if path.to_str() != Some(args.expected_path.as_str()) {
            return Err(stale());
        }
        Ok((path, cwd))
    }

    pub(super) async fn layer_read(
        &self,
        args: LayerReadArgs,
        operation_id: &str,
    ) -> Result<Value, ApiError> {
        let cursor = args.cursor.clone();
        let (path, cwd) = self.read_declaration(args).await?;
        let operation_id = operation_id.to_owned();
        let page = self
            .store
            .instructions
            .file_work(move || {
                if let Some(cwd) = cwd {
                    let loaded =
                        crate::instructions::load_project(&cwd, path)?.ok_or_else(missing)?;
                    return layer_read_page(&loaded.body, loaded.hash, cursor, &operation_id);
                }
                let body = LayerSource::File { path }.observe().map_err(|reason| {
                    use shellboy_protocol::thread_reply::InstructionWarningReason as Reason;
                    let code = match reason {
                        Reason::NotFound => ErrorCode::NotFound,
                        Reason::InputLimit => ErrorCode::InputLimit,
                        _ => ErrorCode::IoFailed,
                    };
                    fail(code, "Core could not load this instruction layer")
                        .details(json!({"reason":reason}))
                })?;
                layer_read_page(
                    &body,
                    crate::digest::sha256_hex(&body),
                    cursor,
                    &operation_id,
                )
            })
            .await?;
        encode(page)
    }

    pub(super) async fn layer_list(&self, args: LayerListArgs) -> Result<Value, ApiError> {
        let scope = format!("layer.list:{}", args.thread_id.as_deref().unwrap_or(""));
        let expired = || {
            fail(
                ErrorCode::CursorExpired,
                "cursor no longer matches this query",
            )
        };
        let anchor: Option<Anchor> = args
            .cursor
            .as_deref()
            .map(|token| {
                let cursor = PageCursor::decode(token, &scope, "", 0, None)?;
                let (tag, order, id, owner): (u8, i64, String, String) =
                    serde_json::from_str(&cursor.last_sort_key).map_err(|_| expired())?;
                let stage = Stage::stages(args.thread_id.as_deref())
                    .find(|stage| stage.cursor_tag() == tag)
                    .ok_or_else(expired)?;
                Ok::<_, ApiError>((stage, order, id, owner))
            })
            .transpose()?;
        let exact = args.thread_id;
        let limit = args.limit as usize;
        let (rows, applied) = self
            .store
            .database
            .call({
                let exact = exact.clone();
                let launch = self.launch.clone();
                move |db| {
                    let rows = layer_page(
                        db,
                        exact.as_deref(),
                        anchor.as_ref(),
                        limit + 1,
                        &launch.layers,
                    );
                    let rows = match rows {
                        Ok(rows) => rows,
                        Err(error) => return Ok(Err(error)),
                    };
                    let applied = if let Some(thread) = exact.as_deref() {
                        use crate::instructions::PageLayer;
                        let page: Vec<_> = rows
                            .iter()
                            .take(limit)
                            .map(|(stage, layer)| {
                                if *stage == Stage::Project {
                                    PageLayer::Project
                                } else {
                                    PageLayer::Layer {
                                        thread: stage.thread_scoped(),
                                        launch: *stage == Stage::Launch,
                                        owner: &layer.owner,
                                        id: &layer.id,
                                        registration: layer.registration_id.as_deref(),
                                    }
                                }
                            })
                            .collect();
                        Some(crate::instructions::latest_page_membership(
                            db, thread, &page,
                        )?)
                    } else {
                        None
                    };
                    Ok(Ok((rows, applied)))
                }
            })
            .await
            .map_err(crate::app::storage_error)??;
        let next_cursor = if rows.len() > limit {
            let (stage, layer) = &rows[limit - 1];
            Some(
                PageCursor {
                    version: 1,
                    scope,
                    filter: String::new(),
                    last_sort_key: serde_json::to_string(&(
                        stage.cursor_tag(),
                        layer.order,
                        &layer.id,
                        &layer.owner,
                    ))
                    .expect("layer cursor encodes"),
                    watermark: 0,
                    revision: 0,
                    encoding: None,
                }
                .encode()?,
            )
        } else {
            None
        };
        let page = self
            .store
            .instructions
            .file_work(move || {
                let items = rows
                    .into_iter()
                    .take(limit)
                    .enumerate()
                    .map(|(index, (stage, layer))| {
                        let mut item = stage.observe(&layer, exact.as_deref());
                        if let Some(applied) = &applied {
                            item["applied"] = json!(applied[index]);
                        }
                        item
                    })
                    .collect();
                Ok(Page { items, next_cursor })
            })
            .await?;
        encode(page)
    }
}

fn layer_read_page(
    body: &str,
    hash: String,
    cursor: Option<LayerReadCursor>,
    operation_id: &str,
) -> Result<LayerReadResult, ApiError> {
    let offset = if let Some(cursor) = cursor {
        if cursor.hash != hash {
            return Err(fail(
                ErrorCode::OperationConflict,
                "Instruction layer content changed; restart at the first page",
            ));
        }
        if cursor.offset >= body.len() || !body.is_char_boundary(cursor.offset) {
            return Err(fail(
                ErrorCode::InvalidArgument,
                "Invalid instruction layer byte offset",
            ));
        }
        cursor.offset
    } else {
        0
    };
    let mut page = LayerReadResult {
        text: String::new(),
        offset,
        bytes: body.len(),
        hash: hash.clone(),
        next_cursor: Some(LayerReadCursor {
            offset: body.len(),
            hash,
        }),
    };
    // Six encoded bytes per input byte cover JSON's longest escape, including controls.
    let overhead = serde_json::to_vec(&Response::success(operation_id, &page))
        .expect("layer envelope encodes")
        .len();
    let capacity = MAX_FRAME_BYTES.saturating_sub(overhead) / 6;
    let mut end = body.len().min(offset + capacity);
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    if end == offset && offset < body.len() {
        return Err(fail(
            ErrorCode::InvalidArgument,
            "Operation ID leaves no space for an instruction layer page",
        ));
    }
    page.text = body[offset..end].to_owned();
    if end == body.len() {
        page.next_cursor = None;
    } else if let Some(next) = &mut page.next_cursor {
        next.offset = end;
    }
    Ok(page)
}

fn layer_page(
    db: &Connection,
    exact: Option<&str>,
    anchor: Option<&Anchor>,
    fetch: usize,
    launch: &[Layer],
) -> Result<Vec<(Stage, Layer)>, ApiError> {
    let project = ProjectLayer::for_thread(exact)
        .map(|entry| agents(db, entry.thread).map(|path| entry.declaration(path.0, path.1)))
        .transpose()?;
    let mut page = Vec::with_capacity(fetch);
    // Segments preserve effective order without sorting or reading the other scopes.
    let stages = Stage::stages(exact);
    for stage in stages.skip_while(|stage| anchor.is_some_and(|key| *stage != key.0)) {
        let after = anchor.filter(|key| stage == key.0);
        let left = fetch - page.len();
        if left == 0 {
            break;
        }
        match stage {
            Stage::Launch => {
                for layer in launch
                    .iter()
                    .filter(|layer| after.is_none_or(|key| layer.order > key.1))
                    .take(left)
                {
                    page.push((stage, launch_layer(db, layer).map_err(storage_failure)?));
                }
            }
            Stage::Project => {
                if after.is_none()
                    && let Some(layer) = project.as_ref()
                {
                    page.push((stage, layer.clone()));
                }
            }
            Stage::Moved | Stage::Global | Stage::Thread => {
                page.extend(
                    stored_segment(db, exact, stage, after, left as i64)
                        .map_err(storage_failure)?
                        .into_iter()
                        .map(|layer| (stage, layer)),
                );
            }
        }
    }
    Ok(page)
}

fn stored_segment(
    db: &Connection,
    exact: Option<&str>,
    stage: Stage,
    after: Option<&Anchor>,
    limit: i64,
) -> rusqlite::Result<Vec<Layer>> {
    let (order, id, owner) = after.map_or((i64::MIN, "", ""), |key| {
        (key.1, key.2.as_str(), key.3.as_str())
    });
    let mut stmt = db.prepare_cached(&format!("SELECT id,owner,layer_order,source_json,registration_id,enabled FROM instruction_layer WHERE thread_id IS ?1 AND moved_prefix=?2 AND (layer_order,id,owner)>(?3,?4,?5) ORDER BY {STORED_LAYER_ORDER} LIMIT ?6"))?;
    stmt.query_map(
        params![
            stage.scope(exact),
            stage == Stage::Moved,
            order,
            id,
            owner,
            limit
        ],
        read_layer,
    )?
    .collect()
}

fn encode(value: impl serde::Serialize) -> Result<Value, ApiError> {
    super::runtime::encode_result(
        value,
        ErrorCode::InvalidState,
        "Cannot encode instruction layers",
    )
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod layer_read_tests {
    use super::*;
    use crate::ipc;

    #[tokio::test]
    async fn launch_layer_enabled_survives_restart_and_omission() {
        let root = tempfile::tempdir().unwrap();
        let cwd = root.path();
        let config = cwd.join("config.toml");
        let data = cwd.join("data");
        let file = cwd.join("launch.md");
        std::fs::write(&config, "").unwrap();
        std::fs::write(&file, "launch marker").unwrap();
        let mut saved_id = None;
        for paths in [vec![file.clone()], vec![], vec![file.clone()]] {
            let launched = !paths.is_empty();
            let owner = crate::app::DataOwner::start_with_localized_progress(
                Some(config.clone()),
                Some(data.clone()),
                cwd.into(),
                None,
                crate::cli::ServeArgs {
                    instructions: paths,
                    docs_source: vec![],
                },
                |_, _| Ok(()),
                |_, _, _| {},
            )
            .await
            .unwrap();
            let control = Control::new(&owner, cwd.into());
            let list = || {
                control.layer_list(LayerListArgs {
                    thread_id: None,
                    limit: 50,
                    cursor: None,
                })
            };
            let listed = list().await.unwrap();
            let items = listed["items"].as_array().unwrap();
            if !launched {
                assert!(items.is_empty());
            } else if let Some(id) = &saved_id {
                assert_eq!(items[0]["id"], *id);
                assert_eq!(items[0]["enabled"], false);
                assert_eq!(items[0]["bytes"], "launch marker".len());
            } else {
                assert_eq!(items[0]["enabled"], true);
                let id = items[0]["id"].as_str().unwrap().to_owned();
                let response = control
                    .request(Request::new(
                        format!(
                            "{}:{}",
                            control.store.operation_epoch.current(),
                            uuid::Uuid::new_v4()
                        ),
                        Command::LayerUpdate(LayerArgs {
                            thread_id: None,
                            id: Some(id.clone()),
                            owner: Some("launch".into()),
                            file: None,
                            text: None,
                            order: None,
                            registration_id: None,
                            enabled: Some(false),
                        }),
                    ))
                    .await;
                assert!(response.ok, "{:?}", response.error);
                assert_eq!(list().await.unwrap()["items"][0]["enabled"], false);
                saved_id = Some(id);
            }
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }
    }

    #[tokio::test]
    async fn layer_writes_publish_config_hint_only_after_commit() {
        let root = tempfile::tempdir().unwrap();
        let cwd = root.path();
        let config = cwd.join("config.toml");
        let data = cwd.join("data");
        std::fs::write(&config, "").unwrap();
        let owner = crate::app::DataOwner::start(Some(config), Some(data.clone()), cwd.into())
            .await
            .unwrap();
        let control = Control::new(&owner, cwd.into());
        let (send, receive) = tokio::sync::mpsc::channel(4);
        let server = ipc::LocalServer::bind(&owner, send).await.unwrap();
        let dispatch = tokio::spawn(control.clone().serve(receive));
        let data = &data;
        let observe = |change_cursor| async move {
            ipc::call(
                data,
                Command::EventsWait(crate::protocol::EventsWaitArgs {
                    change_cursor,
                    thread_ids: vec![],
                    timeout_ms: 0,
                    include_text: false,
                    include_reasoning_activity: false,
                    include_output: false,
                    include_calls: false,
                    history_thread_ids: Vec::new(),
                    outputs_thread_ids: Vec::new(),
                    execution_thread_id: None,
                    history_display: false,
                    named_request_recipient: None,
                    named_request_fence: None,
                }),
                None,
                None,
            )
            .await
            .unwrap()
            .result
            .unwrap()
        };
        let read = |command| async move { ipc::call(data, command, None, None).await.unwrap() };
        let cursor = |event: &Value| Some(event["change_cursor"].as_str().unwrap().to_owned());
        let key = LayerArgs {
            thread_id: None,
            id: Some("fixture".into()),
            owner: None,
            file: None,
            text: None,
            order: None,
            registration_id: None,
            enabled: None,
        };
        let add = LayerArgs {
            text: Some("test instructions".into()),
            ..key.clone()
        };
        let toggle = LayerArgs {
            enabled: Some(false),
            ..key.clone()
        };
        let position = || control.change_clock.snapshot(&[], false, false).0;
        let mut event = observe(None).await;
        for (command, ok, mark, enabled) in [
            (Command::LayerAdd(add.clone()), true, true, Some(true)),
            (Command::LayerAdd(add), false, false, Some(true)),
            (
                Command::LayerUpdate(toggle.clone()),
                true,
                true,
                Some(false),
            ),
            (Command::LayerUpdate(toggle), true, false, Some(false)),
            (Command::LayerRemove(key.clone()), true, true, None),
            (Command::LayerRemove(key.clone()), true, false, None),
        ] {
            let before = position();
            let response = read(command).await;
            assert_eq!(position(), before + u64::from(mark));
            assert_eq!(response.ok, ok, "{:?}", response.error);
            if ok {
                assert_eq!(
                    response.result.unwrap()["outcome"],
                    if mark { "changed" } else { "unchanged" }
                );
            }
            event = observe(cursor(&event)).await;
            assert_eq!(event["config_changed"], mark);
            let saved = read(Command::LayerGet(key.clone())).await;
            assert_eq!(
                saved.result.and_then(|v| v["layer"]["enabled"].as_bool()),
                enabled
            );
            assert_eq!(observe(cursor(&event)).await["config_changed"], false);
        }
        // The trigger permits INSERT and RETURNING, but the missing parent
        // makes COMMIT fail. Exercise the runtime handler directly so this
        // injected storage failure does not shut down the IPC fixture.
        control.store.database.call(|db| {
            db.execute_batch("CREATE TEMP TABLE layer_parent(id INTEGER PRIMARY KEY);
                 CREATE TEMP TABLE layer_child(id INTEGER REFERENCES layer_parent(id) DEFERRABLE INITIALLY DEFERRED);
                 CREATE TEMP TRIGGER layer_commit_refusal AFTER INSERT ON main.instruction_layer
                 BEGIN INSERT INTO layer_child VALUES(1); END;")?;
            Ok(())
        }).await.unwrap();
        let before = position();
        let failure = control
            .layer_command(
                Action::Add,
                LayerArgs {
                    text: Some("must roll back".into()),
                    ..key.clone()
                },
                None,
            )
            .await
            .unwrap_err();
        assert_eq!(failure.code, ErrorCode::SaveFailed);
        assert_eq!(position(), before);
        assert_eq!(observe(cursor(&event)).await["config_changed"], false);
        assert!(!read(Command::LayerGet(key)).await.ok);
        server.shutdown().await.unwrap();
        dispatch.await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    /// A saved layer that was added and then edited, so its first registration is stale.
    struct Replaced {
        _root: tempfile::TempDir,
        owner: crate::app::DataOwner,
        control: Arc<Control>,
        key: LayerArgs,
        stale: String,
        current: String,
    }

    fn registration(reply: &Value) -> String {
        reply["layer"]["registration_id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn replaced() -> Replaced {
        let root = tempfile::tempdir().unwrap();
        let cwd = root.path();
        let config = cwd.join("config.toml");
        std::fs::write(&config, "").unwrap();
        let owner = crate::app::DataOwner::start(Some(config), Some(cwd.join("data")), cwd.into())
            .await
            .unwrap();
        let control = Control::new(&owner, cwd.into());
        let key = LayerArgs {
            thread_id: None,
            id: Some("fixture".into()),
            owner: None,
            file: None,
            text: None,
            order: None,
            registration_id: None,
            enabled: None,
        };
        let text = |text: &str| LayerArgs {
            text: Some(text.into()),
            ..key.clone()
        };
        let added = control
            .layer_command(Action::Add, text("one"), None)
            .await
            .unwrap();
        let edited = control
            .layer_command(Action::Update, text("two"), None)
            .await
            .unwrap();
        let (stale, current) = (registration(&added), registration(&edited));
        assert_ne!(stale, current);
        Replaced {
            _root: root,
            owner,
            control,
            key,
            stale,
            current,
        }
    }

    impl Replaced {
        async fn write(&self, action: Action, args: LayerArgs) -> Result<Value, ApiError> {
            self.control.layer_command(action, args, None).await
        }

        /// The write was refused with the registration conflict and changed nothing.
        async fn refused(&self, action: Action, args: LayerArgs) {
            let before = self.control.change_clock.snapshot(&[], false, false).0;
            let error = self.write(action, args).await.unwrap_err();
            assert_eq!(error.code, ErrorCode::OperationConflict);
            let details = error.details.expect("conflict details");
            assert_eq!(details["reason"], "expected_registration_changed");
            assert_eq!(details["request_may_have_been_applied"], false);
            assert_eq!(details["current"], self.current);
            assert_eq!(
                self.control.change_clock.snapshot(&[], false, false).0,
                before
            );
            let saved = self.write(Action::Get, self.key.clone()).await.unwrap();
            assert_eq!(saved["layer"]["enabled"], true);
            assert_eq!(saved["layer"]["source"]["text"], "two");
            assert_eq!(registration(&saved), self.current);
        }

        async fn finish(self) {
            self.control.shutdown().await.unwrap();
            self.owner.shutdown().await.unwrap();
        }
    }

    #[tokio::test]
    async fn stale_registration_refuses_a_toggle() {
        let f = replaced().await;
        let args = LayerArgs {
            enabled: Some(false),
            registration_id: Some(f.stale.clone()),
            ..f.key.clone()
        };
        f.refused(Action::Update, args).await;
        f.finish().await;
    }

    #[tokio::test]
    async fn stale_registration_refuses_an_edit() {
        let f = replaced().await;
        let args = LayerArgs {
            text: Some("three".into()),
            registration_id: Some(f.stale.clone()),
            ..f.key.clone()
        };
        f.refused(Action::Update, args).await;
        f.finish().await;
    }

    #[tokio::test]
    async fn stale_registration_refuses_a_remove() {
        let f = replaced().await;
        let args = LayerArgs {
            registration_id: Some(f.stale.clone()),
            ..f.key.clone()
        };
        f.refused(Action::Remove, args).await;
        f.finish().await;
    }

    #[tokio::test]
    async fn matching_or_absent_registration_keeps_the_existing_behavior() {
        let f = replaced().await;
        let with = |args: LayerArgs| LayerArgs {
            registration_id: Some(f.current.clone()),
            ..args
        };
        let toggle = LayerArgs {
            enabled: Some(false),
            ..f.key.clone()
        };
        let toggled = f.write(Action::Update, with(toggle)).await.unwrap();
        assert_eq!(
            (toggled["outcome"].as_str(), registration(&toggled)),
            (Some("changed"), f.current.clone())
        );
        let edit = LayerArgs {
            text: Some("three".into()),
            ..f.key.clone()
        };
        let replaced = f.write(Action::Update, with(edit)).await.unwrap();
        let latest = registration(&replaced);
        assert_ne!(latest, f.current);
        let removed = f
            .write(
                Action::Remove,
                LayerArgs {
                    registration_id: Some(latest.clone()),
                    ..f.key.clone()
                },
            )
            .await
            .unwrap();
        assert_eq!(removed["removed"], true);
        // A selector that matches nothing is refused, not answered `unchanged`.
        for action in [Action::Remove, Action::Update] {
            let args = LayerArgs {
                enabled: (action == Action::Update).then_some(true),
                registration_id: Some(latest.clone()),
                ..f.key.clone()
            };
            let error = f.write(action, args).await.unwrap_err();
            assert_eq!(error.code, ErrorCode::OperationConflict);
            assert!(error.details.unwrap().get("current").is_none());
        }
        // No expectation, no check.
        let none = f.write(Action::Remove, f.key.clone()).await.unwrap();
        assert_eq!(
            (none["outcome"].as_str(), none["removed"].as_bool()),
            (Some("unchanged"), Some(false))
        );
        f.finish().await;
    }

    #[test]
    fn registration_expectation_is_for_saved_layer_update_and_remove_only() {
        let key = LayerArgs {
            thread_id: Some("thread".into()),
            id: Some("fixture".into()),
            owner: None,
            file: None,
            text: Some("note".into()),
            order: None,
            registration_id: Some("registration".into()),
            enabled: None,
        };
        assert!(Command::LayerAdd(key.clone()).validate().is_err());
        assert!(Command::LayerUpdate(key.clone()).validate().is_ok());
        assert!(
            Command::LayerUpdate(LayerArgs {
                registration_id: Some(String::new()),
                ..key.clone()
            })
            .validate()
            .is_err()
        );
        let toggle = LayerArgs {
            text: None,
            enabled: Some(false),
            ..key.clone()
        };
        assert!(Command::LayerUpdate(toggle.clone()).validate().is_ok());
        let project = LayerArgs {
            id: Some("agents".into()),
            ..toggle
        };
        assert!(
            Command::LayerUpdate(LayerArgs {
                registration_id: None,
                ..project.clone()
            })
            .validate()
            .is_ok()
        );
        assert!(Command::LayerUpdate(project).validate().is_err());
    }

    #[tokio::test]
    async fn layer_read_refuses_issued_shell_origin_that_can_read_metadata() {
        let root = tempfile::tempdir().unwrap();
        let cwd = root.path();
        let config = cwd.join("config.toml");
        let file = cwd.join("owner.md");
        let data = cwd.join("data");
        std::fs::write(&config, "").unwrap();
        std::fs::write(&file, "owner-only instruction body").unwrap();
        let owner = crate::app::DataOwner::start(Some(config), Some(data.clone()), cwd.into())
            .await
            .unwrap();
        let control = Control::new(&owner, cwd.into());
        let (send, receive) = tokio::sync::mpsc::channel(4);
        let server = ipc::LocalServer::bind(&owner, send).await.unwrap();
        let dispatch = tokio::spawn(control.clone().serve(receive));
        let origin = Origin {
            instance_id: owner.instance_id.clone(),
            thread_id: "fixture-thread".into(),
            run_id: "fixture-run".into(),
            turn_id: "fixture-turn".into(),
            execution_id: "fixture-shell".into(),
            token: "issued-test-token".into(),
        };
        // Exercise the owner IPC policy with a token already issued to a shell.
        control
            .origins
            .lock()
            .await
            .insert(origin.token.clone(), origin.clone().into());
        let mut key = LayerArgs {
            thread_id: None,
            id: Some("fixture".into()),
            owner: None,
            file: Some(file.to_str().unwrap().into()),
            text: None,
            order: None,
            registration_id: None,
            enabled: None,
        };
        let added = ipc::call(&data, Command::LayerAdd(key.clone()), None, None)
            .await
            .unwrap();
        assert!(added.ok, "{:?}", added.error);
        key.file = None;
        let observed = ipc::call(&data, Command::LayerGet(key), None, Some(origin.clone()))
            .await
            .unwrap();
        assert!(observed.ok, "{:?}", observed.error);
        let registration_id = observed.result.unwrap()["layer"]["registration_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let refusal = ipc::call(
            &data,
            Command::LayerRead(LayerReadArgs {
                thread_id: None,
                id: "fixture".into(),
                owner: None,
                launch_provided: false,
                registration_id: Some(registration_id),
                expected_path: file.to_str().unwrap().into(),
                cursor: None,
            }),
            None,
            Some(origin),
        )
        .await
        .unwrap();
        assert!(refusal.result.is_none());
        assert_eq!(
            refusal.error.unwrap().message,
            "Instruction layer bodies require external owner access"
        );
        server.shutdown().await.unwrap();
        dispatch.await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
}
