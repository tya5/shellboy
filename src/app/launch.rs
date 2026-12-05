//! Immutable declarations supplied by the process starting this owner.
use crate::{
    docs::{Registration, registry},
    instructions::{Layer, LayerSource},
    protocol::{ApiError, ErrorCode},
};
use std::path::Path;

#[derive(Default)]
pub(crate) struct LaunchInputs {
    pub layers: Vec<Layer>,
    pub docs: Vec<Registration>,
}

impl LaunchInputs {
    pub(super) fn prepare(options: crate::cli::ServeArgs, cwd: &Path) -> Result<Self, ApiError> {
        let mut occurrences = std::collections::HashMap::new();
        let layers = options
            .instructions
            .into_iter()
            .enumerate()
            .map(|(i, path)| {
                let source = LayerSource::File { path: path.clone() };
                source
                    .validate()
                    .map_err(|message| ApiError::new(ErrorCode::InvalidArgument, message))?;
                let digest =
                    crate::digest::sha256_hex(path.to_str().expect("validated UTF-8 path"));
                let occurrence = occurrences.entry(digest.clone()).or_insert(0);
                let id = format!("launch-{digest}-{occurrence}");
                *occurrence += 1;
                Ok(Layer {
                    id,
                    enabled: true,
                    owner: "launch".into(),
                    order: i as i64,
                    source,
                    registration_id: None,
                })
            })
            .collect::<Result<_, ApiError>>()?;
        let docs = registry::prepare_launch(options.docs_source, cwd)?;
        Ok(Self { layers, docs })
    }
}
