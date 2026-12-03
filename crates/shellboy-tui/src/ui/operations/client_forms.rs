//! Typed standalone forms. No terminal stdin, subprocess, file or DB access.
use super::super::i18n::local;
use super::*;
use crate::{
    cli::ThreadCreateOptions,
    config_setup::ConfigCommand,
    docs::{DOCS_LIST_MAX, DOCS_READ_MAX_BYTES, DOCS_SEARCH_MAX, DocsRead},
    exec_client::ExecOptions,
    rag::{IndexMode, IngestKind, RagCommand, RagOptions, SearchMode, SourceCommand},
};

fn safe(value: &str) -> String {
    shellboy_tui::presentation::sanitize_plain(&value.chars().take(256).collect::<String>(), 0).0
}
pub(super) fn confirmation_lines_for(
    operation: &ClientOperation,
    language: UiLanguage,
) -> Vec<Line<'static>> {
    let id = operation.catalogue();
    let mut lines = vec![
        Line::from(super::metadata::display_label(id, language)),
        Line::from(super::metadata::text_for(id.meaning_text(), language)),
        Line::from(super::metadata::text_for(
            operation.effect().text(),
            language,
        )),
        Line::from(""),
    ];
    match operation {
        ClientOperation::Config(_) => lines.extend([
            Line::from(local!(language,
                "起動時に選択した設定ファイルへ保存します。既存ファイルは上書きしません。",
                "Write to the configuration file selected at launch. Existing files are not overwritten.")),
            Line::from(local!(language,
                "現在の所有者の設定は変えません。編集した設定の反映は再起動時です。",
                "The running owner's settings do not change. Edited configuration takes effect on restart.")),
        ]),
        ClientOperation::Exec(options) => {
            let thread = match (language, options.thread_id.as_deref()) {
                (UiLanguage::Ja, Some(id)) => format!("既存Thread: {}", safe(id)),
                (UiLanguage::En, Some(id)) => format!("Existing Thread: {}", safe(id)),
                (_, None) => local!(language, "既存Thread: なし（新規作成）", "Existing Thread: none; create a new Thread").into(),
            };
            let repairs = options.max_repairs;
            let timeout = options.timeout_ms;
            let sep = crate::ui::text_width::glyphs::separator();
            let limits = match language {
                UiLanguage::Ja => format!("追加修復: 最大{repairs}回{sep}全体期限{timeout}ms"),
                UiLanguage::En => format!("Additional repairs: at most {repairs}; total deadline: {timeout} ms"),
            };
            lines.extend([
                Line::from(thread),
                Line::from(limits),
                Line::from(local!(language,
                    "モデルAPIとtoolの費用・副作用が発生する場合があります。修復は完了済み作用を巻き戻しません。",
                    "Model API calls and tools may incur costs or side effects. Repairs do not undo completed effects.")),
                Line::from(local!(language,
                    "期限や表示を閉じる操作だけでは対象Runを停止しません。受付IDは結果に個別に示します。",
                    "The deadline or closing this screen does not stop the target Run. Its receipt ID is shown separately in the result.")),
            ]);
        }
        ClientOperation::Rag { options, .. } => {
            let database = match (language, &options.db) {
                (UiLanguage::Ja, Some(path)) => format!("独立RAG DB: {}", safe(&path.to_string_lossy())),
                (UiLanguage::En, Some(path)) => format!("Independent RAG DB: {}", safe(&path.to_string_lossy())),
                (_, None) => local!(language, "独立RAG DB: 起動時data-dir/rag.db", "Independent RAG DB: launch data-dir/rag.db").into(),
            };
            lines.push(Line::from(database));
            if matches!(options.command, crate::rag::RagCommand::Index { mode: crate::rag::IndexMode::Semantic, .. }) {
                lines.push(Line::from(local!(language,
                    "semantic索引は埋め込みAPIを使用し、費用が発生する場合があります。",
                    "Semantic indexing uses the embedding API and may incur costs.")));
            }
            lines.push(Line::from(local!(language,
                "資料ファイル自体は削除しません。登録・索引の変更は独立RAG DBへ保存します。",
                "Source documents are not deleted. Registration and index changes are saved in the independent RAG database.")));
        }
        ClientOperation::Docs(_) => {}
    }
    lines.extend([
        Line::from(""),
        Line::from(local!(language,
            "相対パスはTUI起動場所を基準とします。設定・data-dirは起動時の選択を使います。",
            "Relative paths use the TUI launch directory. Configuration and data-dir are the selections made at launch.")),
        Line::from(local!(language,
            "Yで要求します。N/Escで入力内容を保ったまま戻ります。受付済みの処理は画面を閉じても取り消しません。",
            "Y submits the request. N/Esc returns with inputs intact. Closing the screen does not cancel accepted work.")),
    ]);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    fn context() -> Context {
        Context {
            thread: "current".into(),
            cwd: PathBuf::from("/thread-cwd"),
            ..Default::default()
        }
    }
    fn set(form: &mut Form, name: &str, value: &str) {
        form.fields
            .iter_mut()
            .find(|field| field.name == name)
            .unwrap()
            .value = value.into();
    }
    fn fixture(kind: OpKind) -> Form {
        let mut form = Form::new(kind, &context());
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
    fn client(form: &Form) -> ClientOperation {
        match form.invocation(Path::new("/thread-cwd")).unwrap() {
            Outcome::Client(operation) => operation,
            _ => panic!("expected actual typed client operation"),
        }
    }
    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }
    fn draw(operations: &Operations, width: u16, height: u16) {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| operations.draw(frame, frame.area(), 0))
            .unwrap();
    }
    #[test]
    fn docs_read_forms_forward_every_source_filter() {
        for kind in [OpKind::DocsList, OpKind::DocsGet, OpKind::DocsSearch] {
            let mut form = fixture(kind);
            set(&mut form, "doc_sources", "shellboy\nteam-notes");
            let sources = match client(&form) {
                ClientOperation::Docs(
                    DocsRead::List { sources, .. }
                    | DocsRead::Get { sources, .. }
                    | DocsRead::Search { sources, .. },
                ) => sources,
                _ => panic!("expected a docs read"),
            };
            assert_eq!(sources, ["shellboy", "team-notes"]);
        }
    }

    #[test]
    fn registered_client_forms_build_their_operation_and_show_field_help() {
        let clients = OpKind::ALL
            .iter()
            .copied()
            .filter(|kind| !OpKind::OWNER.contains(kind))
            .collect::<Vec<_>>();
        assert!(!clients.is_empty());
        for kind in clients {
            let mut form = fixture(kind);
            assert_eq!(client(&form).catalogue(), kind.catalogue(), "{kind:?}");
            for index in 0..form.fields.len() {
                form.selected = index;
                assert!(
                    form.selected_metadata().is_some() || form.fields[index].name == "db",
                    "{kind:?}: {}",
                    form.fields[index].name
                );
                assert!(!form.help_lines().is_empty());
            }
        }
    }
    #[test]
    fn every_client_form_field_has_an_english_label_without_changing_values() {
        for kind in OpKind::ALL
            .iter()
            .copied()
            .filter(|kind| !OpKind::OWNER.contains(kind))
        {
            let mut form = fixture(kind);
            let values: Vec<_> = form
                .fields
                .iter()
                .map(|field| field.value.clone())
                .collect();
            form.language = UiLanguage::En;
            for field in &form.fields {
                let label = form.field_label_for(field);
                assert!(label.is_ascii(), "{kind:?} {}: {label}", field.name);
            }
            assert_eq!(
                values,
                form.fields
                    .iter()
                    .map(|field| field.value.clone())
                    .collect::<Vec<_>>()
            );
        }
    }
    #[test]
    fn bounded_validation_selects_paired_labels_without_changing_bounds() {
        assert_eq!(
            bounded(0, 1, 200, "件数", "Count", UiLanguage::Ja).unwrap_err(),
            "件数は1〜200です"
        );
        assert_eq!(
            bounded(0, 1, 200, "件数", "Count", UiLanguage::En).unwrap_err(),
            "Count must be 1 through 200"
        );
        assert!(bounded(1, 1, 200, "件数", "Count", UiLanguage::En).is_ok());
        assert!(bounded(200, 1, 200, "件数", "Count", UiLanguage::Ja).is_ok());
    }
    #[test]
    fn exec_preserves_owned_text_raw_relative_paths_and_all_new_thread_options() {
        let mut form = fixture(OpKind::Exec);
        set(&mut form, "thread", "");
        for (field, value) in [
            ("agents", "AGENTS.md"),
            ("cwd", "work"),
            ("connection", "proxy"),
            ("model", "model"),
            ("effort", "none"),
            ("parent", "parent"),
            ("max_repairs", "5"),
            ("timeout", "1234"),
            ("sender_label", "operator"),
        ] {
            set(&mut form, field, value);
        }
        let ClientOperation::Exec(options) = client(&form) else {
            panic!()
        };
        assert_eq!(options.schema, PathBuf::from("schema.json"));
        assert_eq!(options.create.cwd, Some(PathBuf::from("work")));
        assert_eq!(options.create.agents, Some(PathBuf::from("AGENTS.md")));
        assert_eq!(options.create.connection.as_deref(), Some("proxy"));
        assert_eq!(options.create.model.as_deref(), Some("model"));
        assert_eq!(options.create.parent_thread_id.as_deref(), Some("parent"));
        assert_eq!(options.create.effort.as_deref(), Some(""));
        assert_eq!(options.text.as_deref(), Some("hello"));
        assert!(!options.text_stdin);
        assert_eq!(options.max_repairs, 5);
        assert_eq!(options.timeout_ms, 1234);
        assert_eq!(options.sender_label, "operator");
        set(&mut form, "thread", "existing");
        assert!(form.invocation(Path::new("/")).is_err());
        set(&mut form, "thread", "");
        set(&mut form, "max_repairs", "6");
        assert!(form.invocation(Path::new("/")).is_err());
    }
    #[test]
    fn rag_file_and_owned_inline_ingest_never_generate_unowned_stdin_or_silently_ignore_conflicts()
    {
        let mut form = fixture(OpKind::RagIngest);
        set(&mut form, "db", "knowledge.db");
        let ClientOperation::Rag {
            options,
            owned_stdin,
        } = client(&form)
        else {
            panic!()
        };
        assert_eq!(options.db, Some(PathBuf::from("knowledge.db")));
        assert!(owned_stdin.is_none());
        assert!(
            matches!(options.command,RagCommand::Ingest{text_stdin:false,text_file:Some(path),..}if path.as_path()==Path::new("extracted.txt"))
        );
        set(&mut form, "input_mode", "inline");
        set(&mut form, "text", "derived\nbody");
        assert!(form.invocation(Path::new("/")).is_err());
        set(&mut form, "text_file", "");
        set(&mut form, "metadata_file", "metadata.json");
        set(&mut form, "ingest_kind", "llm-explanation");
        let ClientOperation::Rag {
            options,
            owned_stdin,
        } = client(&form)
        else {
            panic!()
        };
        assert_eq!(owned_stdin.as_deref(), Some("derived\nbody"));
        assert!(
            matches!(options.command,RagCommand::Ingest{text_stdin:true,text_file:None,kind:IngestKind::LlmExplanation,metadata_file:Some(path),..}if path.as_path()==Path::new("metadata.json"))
        );
        set(&mut form, "input_mode", "file");
        assert!(form.invocation(Path::new("/")).is_err());
    }
    #[test]
    fn rag_modes_exclusions_repeated_scopes_and_dry_run_effect_match_actual_arguments() {
        let mut add = fixture(OpKind::RagSourceAdd);
        set(&mut add, "excludes", "a folder/**\nprivate/**");
        let ClientOperation::Rag { options, .. } = client(&add) else {
            panic!()
        };
        assert!(
            matches!(options.command,RagCommand::Source{command:SourceCommand::Add{exclude,..}}if exclude==["a folder/**","private/**"])
        );
        set(&mut add, "clear_excludes", "true");
        assert!(add.invocation(Path::new("/")).is_err());
        let mut search = fixture(OpKind::RagSearch);
        set(
            &mut search,
            "rag_scopes",
            "history\nhistory:thread\nsource:folder name",
        );
        set(&mut search, "search_mode", "hybrid");
        set(&mut search, "limit", "17");
        let ClientOperation::Rag { options, .. } = client(&search) else {
            panic!()
        };
        assert!(
            matches!(options.command,RagCommand::Search{scope,mode:SearchMode::Hybrid,limit:17, cursor: None,..}if scope==["history","history:thread","source:folder name"])
        );
        let mut shared_search = fixture(OpKind::RagSearch);
        set(&mut shared_search, "rag_shared", "team=./rag.db");
        let ClientOperation::Rag { options, .. } = client(&shared_search) else {
            panic!()
        };
        assert!(
            matches!(options.command, RagCommand::Search { shared, .. } if shared == ["team=./rag.db"])
        );
        let mut continuation = fixture(OpKind::RagSearch);
        set(&mut continuation, "query", "previous query");
        set(&mut continuation, "rag_scopes", "history:thread");
        set(&mut continuation, "search_mode", "keyword");
        set(&mut continuation, "cursor", "cursor-token");
        let ClientOperation::Rag { options, .. } = client(&continuation) else {
            panic!()
        };
        assert!(
            matches!(options.command, RagCommand::Search { cursor: Some(cursor), .. } if cursor == "cursor-token")
        );
        let mut index = fixture(OpKind::RagIndex);
        set(&mut index, "dry_run", "true");
        set(&mut index, "search_mode", "semantic");
        assert_eq!(index.effect(), Effect::Inspect);
        assert_eq!(client(&index).effect(), Effect::Inspect);
        assert_eq!(index.verb(), "表示");
    }
    #[test]
    fn mutations_require_explicit_confirmation_read_only_and_zero_field_forms_do_not_fake_inputs() {
        let mut operations = Operations::new(context());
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
        let mut operations = Operations::new(context());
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
