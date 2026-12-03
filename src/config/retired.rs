//! Typed startup outcomes for retired TOML keys.
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct MoveReceipt(MoveOutcome);

#[derive(Clone, Debug)]
enum MoveOutcome {
    Committed { path: String, hash: String },
    InvalidLegacy,
    Conflict,
    OverBudget(u64),
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct MoveNotice {
    key: String,
    config_path: PathBuf,
    state: MoveState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    limit_bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum MoveState {
    MovedRemoveFromConfig,
    ChangedAfterMove,
    NotAppliedOverBudget,
    NotAppliedInvalidLegacy,
    NotAppliedConflict,
}

pub(crate) fn digest(value: &toml::Value) -> String {
    crate::digest::sha256_hex(value.to_string())
}

impl MoveReceipt {
    pub(crate) fn committed(path: String, hash: String) -> Self {
        Self(MoveOutcome::Committed { path, hash })
    }

    pub(crate) fn invalid_legacy() -> Self {
        Self(MoveOutcome::InvalidLegacy)
    }

    pub(crate) fn conflict() -> Self {
        Self(MoveOutcome::Conflict)
    }

    pub(crate) fn over_budget(limit: u64) -> Self {
        Self(MoveOutcome::OverBudget(limit))
    }

    pub(crate) fn notice(
        &self,
        key: &str,
        path: &std::path::Path,
        value: &toml::Value,
    ) -> Option<MoveNotice> {
        match &self.0 {
            MoveOutcome::Committed {
                path: original,
                hash,
            } => Some(MoveNotice {
                key: key.into(),
                config_path: path.into(),
                state: if path.to_string_lossy() == original.as_str() && digest(value) == *hash {
                    MoveState::MovedRemoveFromConfig
                } else {
                    MoveState::ChangedAfterMove
                },
                limit_bytes: None,
            }),
            _ => self.not_applied_notice(key, path),
        }
    }

    pub(crate) fn not_applied_notice(
        &self,
        key: &str,
        path: &std::path::Path,
    ) -> Option<MoveNotice> {
        let (state, limit_bytes) = match self.0 {
            MoveOutcome::Conflict => (MoveState::NotAppliedConflict, None),
            MoveOutcome::InvalidLegacy => (MoveState::NotAppliedInvalidLegacy, None),
            MoveOutcome::OverBudget(limit) => (MoveState::NotAppliedOverBudget, Some(limit)),
            MoveOutcome::Committed { .. } => return None,
        };
        Some(MoveNotice {
            key: key.into(),
            config_path: path.into(),
            state,
            limit_bytes,
        })
    }
}

/// A validated contribution, or a diagnostic that requires no write.
pub(crate) enum PreparedMove<T> {
    Pending { path: String, hash: String, rows: T },
    Settled(MoveReceipt),
}

impl<T> PreparedMove<T> {
    pub(crate) fn contribute(
        self,
        insert: impl FnOnce(&str, &str, T) -> Result<(), crate::storage::StorageError>,
    ) -> Result<MoveReceipt, crate::storage::StorageError> {
        match self {
            Self::Pending { path, hash, rows } => {
                insert(&path, &hash, rows)?;
                Ok(MoveReceipt::committed(path, hash))
            }
            Self::Settled(receipt) => Ok(receipt),
        }
    }
}
