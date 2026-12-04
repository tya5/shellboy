//! Owner-scoped connection registry. Readers retain one immutable generation.
use super::{Config, HttpModelClient, ModelError};
use crate::config::Connection;
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock, RwLock},
};

pub(crate) struct ClientSnapshot {
    pub(crate) connections: BTreeMap<String, crate::config::ConnectionKind>,
    pub(crate) default_connection: Option<String>,
    pub(crate) default_model: Option<String>,
    entries: BTreeMap<String, Result<HttpModelClient, ModelError>>,
}
impl ClientSnapshot {
    pub(crate) fn get(&self, name: &str) -> Result<HttpModelClient, ModelError> {
        self.entries.get(name).cloned().unwrap_or_else(|| {
            Err(ModelError::new(
                "config_invalid",
                "Connection is not configured",
            ))
        })
    }
}
#[derive(Clone)]
pub(crate) struct EmbeddingSelection {
    pub(crate) definition: Connection,
    pub(crate) client: Result<HttpModelClient, ModelError>,
}

impl ClientSnapshot {
    pub(crate) fn embedding_selection(&self, name: &str) -> Option<EmbeddingSelection> {
        Some(EmbeddingSelection {
            definition: self.connections.get(name)?.http()?.clone(),
            client: self.get(name),
        })
    }
}

pub(crate) struct StartupEmbedding {
    pub(crate) name: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) split_chars: usize,
    pub(crate) profile: Option<crate::index::ConfiguredProfile>,
    pub(crate) selection: Option<EmbeddingSelection>,
}

pub(crate) struct HttpClients {
    current: RwLock<Arc<ClientSnapshot>>,
    startup_embedding: Arc<StartupEmbedding>,
    diagnostics: OnceLock<crate::diagnostics::Diagnostics>,
}
impl HttpClients {
    pub(crate) fn new(config: &Config) -> Self {
        let initial = Arc::new(ClientSnapshot {
            connections: config.connections.clone(),
            default_connection: config.default_connection.clone(),
            default_model: config.default_model.clone(),
            entries: config
                .connections
                .iter()
                .filter_map(|(name, definition)| {
                    let connection = definition.http()?;
                    Some((
                        name.clone(),
                        HttpModelClient::for_connection(name, connection.clone()),
                    ))
                })
                .collect(),
        });
        let name = config.embedding.connection.clone();
        let model = config.embedding.model.clone();
        let split_chars = config.indexing.split_chars;
        let selection = name
            .as_deref()
            .and_then(|name| initial.embedding_selection(name));
        let profile = name
            .as_deref()
            .zip(model.as_deref())
            .zip(selection.as_ref())
            .map(|((name, model), selection)| {
                crate::index::ConfiguredProfile::new(
                    name,
                    model,
                    &selection.definition.base_url,
                    split_chars,
                )
            });
        let startup_embedding = Arc::new(StartupEmbedding {
            name,
            model,
            split_chars,
            profile,
            selection,
        });
        Self {
            current: RwLock::new(initial),
            startup_embedding,
            diagnostics: OnceLock::new(),
        }
    }
    pub(crate) fn pinned(&self, snapshot: Arc<ClientSnapshot>) -> Arc<Self> {
        Arc::new(Self {
            current: RwLock::new(snapshot),
            startup_embedding: self.startup_embedding.clone(),
            diagnostics: OnceLock::new(),
        })
    }
    pub(crate) fn startup_embedding(&self) -> &Arc<StartupEmbedding> {
        &self.startup_embedding
    }
    pub(crate) fn snapshot(&self) -> Arc<ClientSnapshot> {
        self.current.read().unwrap().clone()
    }
    /// Called under config_write, after durable replacement and before releasing it.
    pub(crate) fn adopt(&self, config: &Config) {
        let previous = self.snapshot();
        let connections = config.connections.clone();
        let entries = connections
            .iter()
            .filter_map(|(name, definition)| {
                let connection = definition.http()?;
                let client = if previous
                    .connections
                    .get(name)
                    .and_then(crate::config::ConnectionKind::http)
                    .is_some_and(|old| crate::config_edit::same_connection(old, connection))
                {
                    previous.get(name)
                } else {
                    HttpModelClient::for_connection(name, connection.clone())
                };
                if let (Ok(client), Some(diagnostics)) = (&client, self.diagnostics.get()) {
                    let _ = client.diagnostics.set(diagnostics.clone());
                }
                Some((name.clone(), client))
            })
            .collect();
        *self.current.write().unwrap() = Arc::new(ClientSnapshot {
            connections,
            default_connection: config.default_connection.clone(),
            default_model: config.default_model.clone(),
            entries,
        });
    }
    pub(crate) fn set_diagnostics(&self, diagnostics: crate::diagnostics::Diagnostics) {
        let _ = self.diagnostics.set(diagnostics.clone());
        for client in self.snapshot().entries.values().flatten() {
            let _ = client.diagnostics.set(diagnostics.clone());
        }
    }
    pub(crate) fn get(&self, name: &str) -> Result<HttpModelClient, ModelError> {
        self.snapshot().get(name)
    }
}

#[cfg(test)]
mod tests;
