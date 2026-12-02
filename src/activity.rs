//! Shared saved-work activity projection for CLI and human displays.
pub use shellboy_protocol::activity::ActivityPhase;

/// Pure projection of saved facts; never a lifecycle transition.
pub fn classify(
    run: Option<&str>,
    turn: Option<&str>,
    owned: bool,
    inflight: bool,
    retrying: bool,
    tools: bool,
) -> ActivityPhase {
    use ActivityPhase::*;
    match (run, turn) {
        (None, _) => Idle,
        (Some("stopping"), _) => Stopping,
        (Some("failed"), _) => Failed,
        (Some("stopped"), _) => Stopped,
        (Some("completed"), _) => Completed,
        (_, Some("recovery_wait")) => Recovery,
        (_, Some("preparing")) => Preparing,
        (_, Some("waiting")) => Waiting,
        (_, Some("running")) if inflight => AwaitingModel,
        (Some("live"), Some("running")) if retrying => Retrying,
        (_, Some("running")) if tools => Tools,
        (_, Some("running")) => Running,
        (Some("live"), Some("completed")) if owned => Background,
        (_, Some("failed")) => Failed,
        (_, Some("stopped")) => Stopped,
        (Some("live"), _) => Continuing,
        _ => Completed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_lifecycle_precedence_and_running_refinements() {
        use ActivityPhase::*;
        for (run, turn, owned, expected) in [
            (None, None, false, Idle),
            (Some("live"), Some("completed"), true, Background),
            (Some("live"), Some("completed"), false, Continuing),
            (Some("live"), None, true, Continuing),
            (Some("stopping"), Some("completed"), true, Stopping),
            (Some("completed"), Some("running"), true, Completed),
            (Some("failed"), Some("running"), true, Failed),
            (Some("stopped"), Some("recovery_wait"), true, Stopped),
            (Some("live"), Some("recovery_wait"), true, Recovery),
            (Some("live"), Some("waiting"), false, Waiting),
            (Some("live"), Some("preparing"), false, Preparing),
        ] {
            assert_eq!(classify(run, turn, owned, false, false, false), expected);
        }
        assert_eq!(
            classify(Some("live"), Some("running"), true, true, true, true),
            AwaitingModel
        );
        assert_eq!(
            classify(Some("live"), Some("running"), true, false, true, true),
            Retrying
        );
        assert_eq!(
            classify(Some("live"), Some("running"), true, false, false, true),
            Tools
        );
        assert_eq!(
            classify(Some("live"), Some("running"), true, false, false, false),
            Running
        );
        assert_eq!(serde_json::to_value(Background).unwrap(), "background");
        assert_eq!(
            Idle.column_label_for(crate::shared::startup::UiLanguage::En),
            "Idle"
        );
        assert_eq!(
            Idle.label_for(crate::shared::startup::UiLanguage::En),
            "Ready for input"
        );
        assert_eq!(
            Idle.column_label_for(crate::shared::startup::UiLanguage::Ja),
            "未実行"
        );
        assert_eq!(
            Idle.label_for(crate::shared::startup::UiLanguage::Ja),
            "入力できます"
        );
    }
}

/// Counts recorded by the failed attempt before a finite retry wait.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub struct AutomaticRetrySnapshot {
    pub number: u64,
    pub limit: u64,
    pub delay_ms: u64,
    pub partial_response_discarded: bool,
}
