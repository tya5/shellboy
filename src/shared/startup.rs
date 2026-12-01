use serde::{Deserialize, Serialize};

/// Initialization observations, never saved as database state or events.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupStage {
    Configuration,
    OwnerLock,
    Database,
    DatabasePragmas,
    DatabaseMigration,
    DatabaseValidate,
    DatabaseForeignKeys,
    DatabaseQuickCheck,
    InterruptedWork,
    Control,
    Endpoint,
    Closing,
}

/// One existing startup watch carries both facts so coalescing cannot lose locale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartupProgress {
    pub stage: StartupStage,
    pub language: crate::config::UiLanguage,
    pub motion: crate::config::MotionMode,
    pub migration: Option<(u32, u32)>,
}
impl Default for StartupProgress {
    fn default() -> Self {
        Self {
            stage: StartupStage::Configuration,
            language: crate::config::UiLanguage::En,
            motion: crate::config::MotionMode::On,
            migration: None,
        }
    }
}
