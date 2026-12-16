use super::{Context, FormSubmission, Host, Native, OpKind, OwnerInput, set};
use crate::{
    client_operation::ClientOperation,
    docs::DocsRead,
    rag::{IngestKind, RagCommand, SearchMode, SourceCommand},
    shared::operations::{Effect, Route},
    tui_catalogue_text::operation_for,
};
use std::path::{Path, PathBuf};

fn context() -> Context {
    Context {
        thread: "current".into(),
        cwd: PathBuf::from("/thread-cwd"),
        ..Default::default()
    }
}

fn fixture(kind: OpKind) -> OwnerInput {
    let mut form = OwnerInput::new(kind, &context());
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
fn client(form: &OwnerInput) -> ClientOperation {
    match form.invocation(Path::new("/thread-cwd")).unwrap() {
        FormSubmission::Client(operation) => operation,
        _ => panic!("expected actual typed client operation"),
    }
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn registered_client_forms_build_their_operation_and_show_field_help() {
    let clients = OpKind::ALL
        .iter()
        .copied()
        .filter(|kind| operation_for(*kind).spec().route != Route::Owner)
        .collect::<Vec<_>>();
    assert!(!clients.is_empty());
    for kind in clients {
        let form = fixture(kind);
        assert_eq!(client(&form).catalogue(), operation_for(kind), "{kind:?}");
        for field in &form.fields {
            let metadata = form.with_input(&context().cwd, |input| {
                Native::form_metadata(input, Some(field.name), true)
            });
            assert!(
                metadata.field.is_some() || field.name == "db",
                "{kind:?}: {}",
                field.name
            );
        }
    }
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn rag_file_and_owned_inline_ingest_never_generate_unowned_stdin_or_silently_ignore_conflicts() {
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
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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
    assert_eq!(client(&index).effect(), Effect::Inspect);
    assert_eq!(
        index.metadata(None).verb,
        shellboy_tui::key_hints::EnterVerb::Display
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn oversized_owned_ingest_is_rejected_before_dispatch() {
    let mut form = fixture(OpKind::RagIngest);
    set(&mut form, "input_mode", "inline");
    set(&mut form, "text_file", "");
    set(&mut form, "text", &"x".repeat(1024 * 1024));
    assert!(form.invocation(Path::new("/")).is_err());
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn required_document_is_rejected_in_both_languages() {
    use shellboy_protocol::startup::UiLanguage;
    use shellboy_tui::operation_kind::FormInput;

    let form = OwnerInput::new(OpKind::DocsGet, &context());
    for language in [UiLanguage::En, UiLanguage::Ja] {
        let result = form.with_input(Path::new("/"), |input| {
            Native::build_form(form.builder, FormInput { language, ..input })
        });
        assert!(result.is_err(), "document is required in {language:?}");
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn native_client_confirmation_distinguishes_mutating_and_read_only_forms() {
    use shellboy_protocol::startup::UiLanguage;
    for (kind, requires_confirmation) in [
        (OpKind::ConfigInit, true),
        (OpKind::ConfigCheck, false),
        (OpKind::Exec, true),
    ] {
        let operation = client(&fixture(kind));
        let confirmation = Native::client_confirmation(&operation, UiLanguage::En);
        assert_eq!(
            confirmation.requires_confirmation, requires_confirmation,
            "{kind:?}"
        );
    }
}
