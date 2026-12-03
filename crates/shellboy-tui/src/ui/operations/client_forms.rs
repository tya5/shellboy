//! Typed standalone forms. No terminal stdin, subprocess, file or DB access.
use super::*;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::operations::Route;
    use crate::{
        config_setup::ConfigCommand,
        docs::DocsRead,
        rag::{IngestKind, RagCommand, SearchMode, SourceCommand},
    };
    fn context() -> Context {
        Context {
            thread: "current".into(),
            cwd: PathBuf::from("/thread-cwd"),
            ..Default::default()
        }
    }
    fn set(form: &mut Form<Native>, name: &str, value: &str) {
        form.fields
            .iter_mut()
            .find(|field| field.name == name)
            .unwrap()
            .value = value.into();
    }
    fn fixture(kind: OpKind) -> Form<Native> {
        let mut form = Form::<Native>::new(kind, &context());
        for (name, value) in [
            ("schema", "schema.json"),
            ("text", "hello"),
            ("document", "document-id"),
            ("query", "needle"),
            ("path", "relative/materials"),
            ("source_name", "source name"),
            ("source", "source-id"),
            ("source_file", "source.pdf"),
            ("text_file", "extracted.txt"),
            ("reference", "saved-ref"),
        ] {
            if form.fields.iter().any(|field| field.name == name)
                && !(kind == OpKind::RagIngest && name == "text")
            {
                set(&mut form, name, value);
            }
        }
        form
    }
    fn client(form: &Form<Native>) -> ClientOperation {
        match form.invocation(Path::new("/thread-cwd")).unwrap() {
            Outcome::Client(operation) => operation,
            _ => panic!("expected actual typed client operation"),
        }
    }
    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }
    fn draw(operations: &Operations<Native>, width: u16, height: u16) {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| operations.draw(frame, frame.area(), 0))
            .unwrap();
    }
    #[test]
    fn mutations_require_explicit_confirmation_read_only_and_zero_field_forms_do_not_fake_inputs() {
        let mut operations = Operations::<Native>::new(context());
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
            Outcome::Client(ClientOperation::Config(ConfigCommand::Init))
        ));
        operations.select(OpKind::ConfigCheck);
        assert!(matches!(
            operations.key(key(KeyCode::Enter)),
            Outcome::Client(ClientOperation::Config(ConfigCommand::Check))
        ));
        let mut exec = fixture(OpKind::Exec);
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
    fn form_input_is_bounded_before_dispatch_and_wheel_only_moves_cached_focus_or_reader() {
        let mut ingest = fixture(OpKind::RagIngest);
        set(&mut ingest, "input_mode", "inline");
        set(&mut ingest, "text_file", "");
        set(&mut ingest, "text", &"x".repeat(1024 * 1024));
        assert!(ingest.invocation(Path::new("/")).is_err());
        let mut operations = Operations::<Native>::new(context());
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
