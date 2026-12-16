use super::{
    UiState,
    test_host::{Facts, TestHost},
};
use crate::ui_update::UiUpdate;
#[allow(
    clippy::disallowed_types,
    reason = "Supplies the render sample to a synchronous terminal bell fixture"
)]
use std::time::Instant;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
#[allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "Supplies the render sample to a synchronous terminal bell fixture"
)]
fn disabled_bell_is_silent_and_global_notification_keeps_ui_state() {
    for enabled in [false, true] {
        let config = Facts {
            bell: enabled,
            ..Default::default()
        };
        let mut ui = UiState::<TestHost>::new(&config, std::env::temp_dir());
        ui.insert("keep draft", false);
        ui.selection_mode = true;
        ui.help_visible = true;
        ui.dirty = false;
        let active = ui.active.clone();
        ui.apply(UiUpdate::RecoveryBell);
        let mut bytes = Vec::new();
        ui.bell.flush(&mut bytes, Instant::now()).unwrap();
        assert_eq!(bytes, if enabled { vec![7] } else { vec![] });
        assert_eq!(ui.active, active);
        assert_eq!(ui.view().draft.text, "keep draft");
        assert!(ui.selection_mode && ui.help_visible);
        assert!(!ui.dirty, "notification must not require a redraw");
    }
}
