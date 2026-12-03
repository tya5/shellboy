//! SQLite declarations for global and exact-Thread instruction layers.
use super::*;
use crate::{
    instructions::{CaptureLayer, Layer, ProjectLayer},
    protocol::{LayerArgs, LayerListArgs, LayerResult, Page, PageCursor},
};
use rusqlite::{Connection, OptionalExtension, params};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Add,
    Get,
    Update,
    Remove,
}

fn result() -> LayerResult {
    LayerResult {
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

// Prefix is also the first stage of the paged global view.
const STORED_LAYER_ORDER: &str = "moved_prefix DESC,layer_order,id,owner";

pub(crate) fn scoped_layers(db: &Connection, thread: Option<&str>) -> rusqlite::Result<Vec<Layer>> {
    let mut stmt = db.prepare(&format!("SELECT id,owner,layer_order,source_json,registration_id FROM instruction_layer WHERE thread_id IS ?1 ORDER BY {STORED_LAYER_ORDER}"))?;
    stmt.query_map([thread], read_layer)?.collect()
}

pub(super) fn capture_globals(
    db: &Connection,
    launch: &[Layer],
) -> rusqlite::Result<Vec<CaptureLayer>> {
    let mut rows = Vec::new();
    for stage in Stage::stages(None) {
        match stage {
            Stage::Launch => rows.extend(launch.iter().cloned().map(|layer| CaptureLayer {
                layer,
                launch_provided: true,
            })),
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
    })
}

fn agents(db: &Connection, thread: &str) -> Result<PathBuf, ApiError> {
    db.query_row(
        "SELECT agents_path FROM thread WHERE id=?1 AND deleted_at IS NULL",
        [thread],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .map_err(storage_failure)?
    .map(PathBuf::from)
    .ok_or_else(|| fail(ErrorCode::ThreadNotFound, "Thread not found"))
}

fn storage_failure(error: rusqlite::Error) -> ApiError {
    crate::storage::save_error(format!("database operation failed: {error}"))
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
            "read_only":matches!(self, Self::Project | Self::Launch), "registration_id":layer.registration_id});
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

pub(super) fn launch_declaration(layer: &Layer) -> Value {
    Stage::Launch.declaration(layer, None)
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
    match action {
        Action::Get => {
            if let Some(entry) = ProjectLayer::select(thread, owner, id)
                .map_err(|message| fail(ErrorCode::InvalidArgument, message))?
            {
                return Ok((
                    reply,
                    Some(PointRead {
                        layer: entry.declaration(project.expect("exact Thread path")),
                        project: Some(entry.into_owned()),
                    }),
                ));
            }
            let layer = tx.query_row("SELECT id,owner,layer_order,source_json,registration_id FROM instruction_layer WHERE thread_id IS ?1 AND owner=?2 AND id=?3", params![thread,owner,id], read_layer)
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
            reply.removed = Some(tx.execute("DELETE FROM instruction_layer WHERE thread_id IS ?1 AND owner=?2 AND id=?3 AND (?4 IS NULL OR registration_id=?4)", params![thread,owner,id,args.registration_id]).map_err(storage_failure)? != 0);
        }
        Action::Add | Action::Update => {
            let source = crate::protocol::validation::layer_source(args)?;
            let source_json = serde_json::to_string(&source).expect("validated source encodes");
            let registration = uuid::Uuid::new_v4().to_string();
            let sql = if action == Action::Add {
                "INSERT INTO instruction_layer(thread_id,owner,id,registration_id,layer_order,source_json) VALUES (?1,?2,?3,?4,COALESCE(?5,0),?6) ON CONFLICT DO NOTHING RETURNING layer_order"
            } else {
                "UPDATE instruction_layer SET registration_id=?4,layer_order=COALESCE(?5,layer_order),source_json=?6 WHERE thread_id IS ?1 AND owner=?2 AND id=?3 RETURNING layer_order"
            };
            let order = tx
                .query_row(
                    sql,
                    params![thread, owner, id, registration, args.order, source_json],
                    |row| row.get(0),
                )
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
            let layer = Layer {
                id: id.into(),
                owner: owner.into(),
                order,
                source,
                registration_id: Some(registration),
            };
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
        let thread = args.thread_id.clone();
        if thread.is_none()
            && let Some(layer) = self.launch.layers.iter().find(|layer| {
                args.owner.as_deref() == Some(&layer.owner) && args.id.as_deref() == Some(&layer.id)
            })
        {
            if action != Action::Get {
                return Err(fail(
                    ErrorCode::OperationConflict,
                    "Launch instruction files are read-only",
                ));
            }
            let layer = layer.clone();
            let mut reply = result();
            reply.layer = Some(
                self.store
                    .instructions
                    .file_work(move || Ok(Stage::Launch.observe(&layer, None)))
                    .await?,
            );
            return encode(reply);
        }
        let (mut reply, read) = self
            .store
            .database
            .call(move |db| {
                let tx = db.transaction()?;
                let reply = point(&tx, action, &args);
                if reply.is_ok() {
                    tx.commit()?;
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
        let rows = self
            .store
            .database
            .call({
                let exact = exact.clone();
                let launch = self.launch.clone();
                move |db| {
                    Ok(layer_page(
                        db,
                        exact.as_deref(),
                        anchor.as_ref(),
                        limit + 1,
                        &launch.layers,
                    ))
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
                    .map(|(stage, layer)| stage.observe(&layer, exact.as_deref()))
                    .collect();
                Ok(Page { items, next_cursor })
            })
            .await?;
        encode(page)
    }
}

fn layer_page(
    db: &Connection,
    exact: Option<&str>,
    anchor: Option<&Anchor>,
    fetch: usize,
    launch: &[Layer],
) -> Result<Vec<(Stage, Layer)>, ApiError> {
    let project = ProjectLayer::for_thread(exact)
        .map(|entry| agents(db, entry.thread).map(|path| entry.declaration(path)))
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
                page.extend(
                    launch
                        .iter()
                        .filter(|layer| after.is_none_or(|key| layer.order > key.1))
                        .take(left)
                        .cloned()
                        .map(|layer| (stage, layer)),
                );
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
    let mut stmt = db.prepare_cached(&format!("SELECT id,owner,layer_order,source_json,registration_id FROM instruction_layer WHERE thread_id IS ?1 AND moved_prefix=?2 AND (layer_order,id,owner)>(?3,?4,?5) ORDER BY {STORED_LAYER_ORDER} LIMIT ?6"))?;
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
