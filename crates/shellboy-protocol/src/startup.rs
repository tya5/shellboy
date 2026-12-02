use serde::{Deserialize, Serialize};

/// UI language is chosen once from configuration and never from the OS locale.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum UiLanguage {
    #[default]
    En,
    Ja,
}
/// Display motion only: `off` keeps every decoration on its static mark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MotionMode {
    #[default]
    On,
    Off,
}
#[derive(
    Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
#[serde(rename_all = "lowercase")]
pub enum PaletteMode {
    #[default]
    Dark,
    Light,
}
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
    pub language: UiLanguage,
    pub motion: MotionMode,
    pub migration: Option<(u32, u32)>,
}
impl Default for StartupProgress {
    fn default() -> Self {
        Self {
            stage: StartupStage::Configuration,
            language: UiLanguage::En,
            motion: MotionMode::On,
            migration: None,
        }
    }
}
