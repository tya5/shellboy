//! Typed standalone forms. No terminal stdin, subprocess, file or DB access.
use super::*;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    fn context() -> Context {
        Context::default()
    }
    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }
    fn draw(operations: &Operations<TestHost<FixtureOperation>>, width: u16, height: u16) {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| operations.draw(frame, frame.area(), 0))
            .unwrap();
    }
    #[test]
    fn mutations_require_explicit_confirmation_read_only_and_zero_field_forms_do_not_fake_inputs() {
        let mut operations = Operations::<TestHost<FixtureOperation>>::new(context());
        operations.select(OpKind::ConfigInit);
        assert!(operations.form.as_ref().unwrap().fields.is_empty());
        operations.key(key(KeyCode::Up));
        operations.paste("ignored");
        assert!(matches!(operations.key(key(KeyCode::Enter)), Outcome::None));
        assert!(
            operations
                .form
                .as_ref()
                .unwrap()
                .client_confirmation
                .is_some()
        );
        assert!(matches!(operations.key(key(KeyCode::Enter)), Outcome::None));
        assert!(matches!(operations.key(key(KeyCode::Esc)), Outcome::None));
        assert!(operations.form.is_some());
        assert!(
            operations
                .form
                .as_ref()
                .unwrap()
                .client_confirmation
                .is_none()
        );
        operations.key(key(KeyCode::Enter));
        assert!(matches!(
            operations.key(key(KeyCode::Char('y'))),
            Outcome::Client(FixtureOperation::Confirm(text)) if text.is_empty()
        ));
        operations.select(OpKind::ConfigCheck);
        assert!(matches!(
            operations.key(key(KeyCode::Enter)),
            Outcome::Client(FixtureOperation::Inspect)
        ));
        let mut exec = Form::<TestHost<FixtureOperation>>::new(OpKind::Exec, &context());
        assert!(matches!(
            exec.key(key(KeyCode::Enter), Path::new("/")),
            Outcome::None
        ));
        exec.insert("ignored during confirmation");
        assert_eq!(exec.value("text").unwrap(), "hello");
        assert!(matches!(
            exec.key(key(KeyCode::Char('n')), Path::new("/")),
            Outcome::None
        ));
        assert_eq!(exec.value("text").unwrap(), "hello");
    }
    #[test]
    fn wheel_only_moves_cached_focus_or_reader() {
        let mut operations = Operations::<TestHost<FixtureOperation>>::new(context());
        draw(&operations, 80, 24);
        assert!(operations.paint_bounds().is_some());
        let initial = operations.selected;
        assert!(!operations.wheel(-100));
        assert_eq!(operations.selected, initial);
        assert!(operations.wheel(2));
        assert!(operations.form.is_none());
        assert!(!operations.wheel(0));
        operations.select(OpKind::Exec);
        let values = operations
            .form
            .as_ref()
            .unwrap()
            .fields
            .iter()
            .map(|field| field.value.clone())
            .collect::<Vec<_>>();
        assert!(operations.wheel(1));
        assert_eq!(
            operations
                .form
                .as_ref()
                .unwrap()
                .fields
                .iter()
                .map(|field| field.value.clone())
                .collect::<Vec<_>>(),
            values
        );
        operations.key(key(KeyCode::F(1)));
        draw(&operations, 60, 14);
        assert!(operations.wheel(isize::MAX));
        let maximum = operations
            .form
            .as_ref()
            .unwrap()
            .reader
            .borrow()
            .bounds()
            .maximum;
        assert_eq!(operations.form.as_ref().unwrap().help_scroll.get(), maximum);
        assert!(!operations.wheel(1));
        assert!(operations.wheel(isize::MIN));
        assert_eq!(operations.form.as_ref().unwrap().help_scroll.get(), 0);
    }
}
