//! One layer contract backed by the existing config writer and exact-Thread storage.
use super::*;
use crate::{
    instructions::{Layer, LayerSource},
    protocol::{LayerArgs, LayerResult},
};
use rusqlite::{Connection, OptionalExtension, params};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Add,
    List,
    Get,
    Update,
    Remove,
}

fn result() -> LayerResult {
    LayerResult {
        layer: None,
        layers: None,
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

pub(super) fn scoped_layers(db: &Connection, thread: Option<&str>) -> rusqlite::Result<Vec<Layer>> {
    let mut stmt = db.prepare("SELECT id,owner,layer_order,source_json,registration_id FROM instruction_layer WHERE thread_id IS ?1 ORDER BY layer_order,id,owner")?;
    stmt.query_map([thread], |row| {
        let json: String = row.get(3)?;
        let source = serde_json::from_str(&json).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                3,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?;
        Ok(Layer {
            id: row.get(0)?,
            owner: row.get(1)?,
            order: row.get(2)?,
            source,
            registration_id: row.get(4)?,
        })
    })?
    .collect()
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

fn matches_key(layer: &Layer, args: &LayerArgs) -> bool {
    Some(layer.id.as_str()) == args.id.as_deref()
        && layer.owner == args.owner.as_deref().unwrap_or("user")
}

fn declaration(layer: &Layer, thread: Option<&str>, readonly: bool) -> Value {
    json!({"id":layer.id,"owner":layer.owner,"order":layer.order,"source":layer.source,
        "scope":if thread.is_some() { "thread" } else { "global" }, "thread_id":thread,
        "read_only":readonly, "registration_id":(!readonly).then(|| layer.revision())})
}

fn observed(layer: &Layer, thread: Option<&str>, readonly: bool) -> Value {
    let mut value = declaration(layer, thread, readonly);
    match layer
        .source
        .observe_with_project_limit(readonly && thread.is_some())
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

fn inspect_static(layers: &[Layer]) -> Vec<Value> {
    layers
        .iter()
        .map(|layer| {
            let mut value = observed(layer, None, true);
            value["scope"] = json!("static");
            value
        })
        .collect()
}

fn edit(
    layers: &mut Vec<Layer>,
    action: Action,
    args: &LayerArgs,
) -> Result<(LayerResult, Option<Layer>), ApiError> {
    let index = layers.iter().position(|layer| matches_key(layer, args));
    let mut reply = result();
    if action == Action::Remove {
        let removed = index
            .filter(|&i| {
                args.registration_id
                    .as_ref()
                    .is_none_or(|r| *r == layers[i].revision())
            })
            .map(|i| layers.remove(i));
        reply.removed = Some(removed.is_some());
        return Ok((reply, removed));
    }
    if action == Action::Add && index.is_some() {
        return Err(fail(
            ErrorCode::OperationConflict,
            "Instruction layer already exists",
        ));
    }
    if action == Action::Update && index.is_none() {
        return Err(missing());
    }
    let layer = Layer {
        id: args.id.clone().expect("validated ID"),
        owner: args.owner.clone().unwrap_or_else(|| "user".into()),
        source: args.source()?,
        order: args
            .order
            .or_else(|| index.map(|i| layers[i].order))
            .unwrap_or_default(),
        registration_id: Some(uuid::Uuid::new_v4().to_string()),
    };
    if let Some(i) = index {
        layers[i] = layer.clone();
    } else {
        layers.push(layer.clone());
    }
    reply.layer = Some(declaration(&layer, args.thread_id.as_deref(), false));
    Ok((reply, Some(layer)))
}

impl Control {
    pub(super) async fn layer_command(
        &self,
        action: Action,
        args: LayerArgs,
        caller: Option<&Origin>,
    ) -> Result<Value, ApiError> {
        let mut reply = if matches!(action, Action::List | Action::Get) {
            self.layer_read(action, args).await?
        } else {
            self.store.database.call(move |db| {
                let thread = args.thread_id.as_deref();
                let tx = db.transaction()?;
                let result = (|| -> Result<LayerResult, ApiError> {
                    if let Some(thread) = thread { agents(&tx, thread)?; }
                    let mut layers = scoped_layers(&tx, thread).map_err(storage_failure)?;
                    let (reply, changed) = edit(&mut layers, action, &args)?;
                    if let Some(layer) = changed {
                        if action == Action::Remove {
                            tx.execute("DELETE FROM instruction_layer WHERE thread_id IS ?1 AND owner=?2 AND id=?3", params![thread,layer.owner,layer.id]).map_err(storage_failure)?;
                        } else {
                            let source = serde_json::to_string(&layer.source).expect("validated source encodes");
                            tx.execute("INSERT INTO instruction_layer(thread_id,owner,id,registration_id,layer_order,source_json) VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT DO UPDATE SET registration_id=excluded.registration_id,layer_order=excluded.layer_order,source_json=excluded.source_json", params![thread,layer.owner,layer.id,layer.registration_id,layer.order,source]).map_err(storage_failure)?;
                        }
                    }
                    Ok(reply)
                })();
                if result.is_ok() { tx.commit()?; }
                Ok(result)
            }).await.map_err(crate::app::storage_error)??
        };
        if !matches!(action, Action::Get | Action::List) {
            reply.changed_by = caller.map(Origin::identity);
        }
        super::runtime::encode_result(
            reply,
            ErrorCode::InvalidState,
            "Cannot encode instruction layers",
        )
    }

    async fn layer_read(&self, action: Action, args: LayerArgs) -> Result<LayerResult, ApiError> {
        let exact = args.thread_id.clone();
        let (global, local) = self
            .store
            .database
            .call({
                let exact = exact.clone();
                move |db| {
                    Ok((|| -> Result<_, ApiError> {
                        let local = exact
                            .as_deref()
                            .map(|thread| -> Result<_, ApiError> {
                                Ok((
                                    agents(db, thread)?,
                                    scoped_layers(db, Some(thread)).map_err(storage_failure)?,
                                ))
                            })
                            .transpose()?;
                        let global = if action == Action::List || exact.is_none() {
                            scoped_layers(db, None).map_err(storage_failure)?
                        } else {
                            Vec::new()
                        };
                        Ok((global, local))
                    })())
                }
            })
            .await
            .map_err(crate::app::storage_error)??;
        let static_layers =
            crate::instructions::static_layers(&self.store.config.current().extra_instructions);
        self.store
            .instructions
            .file_work(move || {
                let mut reply = result();
                let inspect = |layers: &[Layer], thread: Option<&str>| {
                    layers
                        .iter()
                        .map(|layer| observed(layer, thread, false))
                        .collect::<Vec<_>>()
                };
                let agents_layer = |path| Layer {
                    id: "agents".into(),
                    owner: "user".into(),
                    order: 0,
                    registration_id: None,
                    source: LayerSource::File { path },
                };
                match (action, local) {
                    (Action::List, Some((path, scoped))) => {
                        let mut layers = inspect_static(&static_layers);
                        layers.extend(inspect(&global, None));
                        layers.push(observed(&agents_layer(path), exact.as_deref(), true));
                        layers.extend(inspect(&scoped, exact.as_deref()));
                        reply.layers = Some(layers);
                    }
                    (Action::List, None) => {
                        let mut layers = inspect_static(&static_layers);
                        layers.extend(inspect(&global, None));
                        reply.layers = Some(layers);
                    }
                    (Action::Get, Some((path, scoped))) => {
                        let agents = agents_layer(path);
                        reply.layer = Some(if matches_key(&agents, &args) {
                            observed(&agents, exact.as_deref(), true)
                        } else {
                            observed(
                                scoped
                                    .iter()
                                    .find(|l| matches_key(l, &args))
                                    .ok_or_else(missing)?,
                                exact.as_deref(),
                                false,
                            )
                        });
                    }
                    (Action::Get, None) => {
                        reply.layer = Some(observed(
                            global
                                .iter()
                                .find(|l| matches_key(l, &args))
                                .ok_or_else(missing)?,
                            None,
                            false,
                        ))
                    }
                    _ => unreachable!("read action"),
                }
                if serde_json::to_vec(&reply)
                    .expect("layer result encodes")
                    .len()
                    > crate::protocol::MAX_FRAME_BYTES - 1024 * 1024
                {
                    return Err(fail(
                        ErrorCode::InputLimit,
                        "Instruction layers exceed the response size limit",
                    ));
                }
                Ok(reply)
            })
            .await
    }
}
