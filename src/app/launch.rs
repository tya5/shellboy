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
        if options.instructions.len() > 8 {
            return Err(ApiError::new(
                ErrorCode::InputLimit,
                "At most eight launch instruction files are allowed",
            ));
        }
        let layers = options
            .instructions
            .into_iter()
            .enumerate()
            .map(|(i, path)| {
                let source = LayerSource::File { path };
                source
                    .validate()
                    .map_err(|message| ApiError::new(ErrorCode::InvalidArgument, message))?;
                Ok(Layer {
                    id: format!("launch-{}", uuid::Uuid::new_v4()),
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
