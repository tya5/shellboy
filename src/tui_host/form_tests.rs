//! Verify catalogue-backed form submission through the production Host binding.
use super::{Context, FieldSeed, Host, Native, OpKind};
use crate::protocol::{Command, ContextEditAction, Deliver, HistoryDisplayPosition, WaitCondition};
use shellboy_protocol::startup::UiLanguage;
use shellboy_tui::operation_kind::{FormInput, FormMetadata, FormSubmission};
use std::path::{Path, PathBuf};

struct OwnerInput {
    kind: OpKind,
    fields: Vec<FieldSeed>,
    builder: <Native as Host>::FormBuilder,
}

impl OwnerInput {
    fn new(kind: OpKind, context: &Context) -> Self {
        let (fields, builder, _, standalone) = Native::form_definition(kind, context);
        assert!(!standalone);
        Self {
            kind,
            fields,
            builder,
        }
    }

    fn with_input<T>(&self, cwd: &Path, use_input: impl FnOnce(FormInput<'_>) -> T) -> T {
        let fields: Vec<_> = self
            .fields
            .iter()
            .map(|seed| (seed.name, seed.value.as_str()))
            .collect();
        use_input(FormInput {
            operation: self.kind,
            language: UiLanguage::Ja,
            fields: &fields,
            conditions: &[],
            cwd,
        })
    }

    fn command(&self, cwd: &Path) -> Result<Command, String> {
        self.with_input(cwd, |input| {
            match Native::build_form(self.builder, input)? {
                FormSubmission::Owner(command) => Ok(command),
                FormSubmission::Client(_) => panic!("expected an owner command"),
            }
        })
    }

    fn metadata(&self, name: Option<&str>) -> FormMetadata {
        self.with_input(Path::new(""), |input| {
            Native::form_metadata(input, name, false)
        })
    }
}

fn context() -> Context {
    Context {
        thread: "thread".into(),
        run: "run".into(),
        current_run: "run".into(),
        turn: "turn".into(),
        node: "node".into(),
        cwd: PathBuf::from("/tmp"),
        follows_current: true,
        ..Default::default()
    }
}
fn set(form: &mut OwnerInput, name: &str, value: &str) {
    form.fields
        .iter_mut()
        .find(|field| field.name == name)
        .unwrap()
        .value = value.into();
}
#[test]
fn six_new_owner_forms_build_real_commands_and_preserve_optional_arguments() {
    let c = context();
    let mut cancel = OwnerInput::new(OpKind::MessageCancel, &c);
    set(&mut cancel, "messages", "first second");
    assert!(
        matches!(cancel.command(&c.cwd).unwrap(),Command::MessageCancel(args)if args.message_ids==["first","second"])
    );
    set(&mut cancel, "messages", "");
    assert!(cancel.command(&c.cwd).is_err());
    let mut deferred = OwnerInput::new(OpKind::MessageSend, &c);
    set(&mut deferred, "text", "next instruction");
    set(&mut deferred, "deliver", "complete");
    set(&mut deferred, "resume_recovery", "false");
    assert!(
        matches!(deferred.command(&c.cwd).unwrap(),Command::MessageSend(args)if args.deliver==Deliver::Complete&&args.text=="next instruction")
    );
    assert!(
        matches!(OwnerInput::new(OpKind::IndexPreview,&c).command(&c.cwd).unwrap(),Command::IndexPreview(args)if args.thread_ids==["thread"])
    );
    let mut probe = OwnerInput::new(OpKind::IndexProbe, &c);
    set(&mut probe, "dimensions", "256");
    assert!(
        matches!(probe.command(&c.cwd).unwrap(),Command::IndexProbe(args)if args.dimensions==Some(256))
    );
    set(&mut probe, "dimensions", "0");
    assert!(probe.command(&c.cwd).is_err());
}

#[test]
fn previously_missing_flags_have_typed_effects() {
    let c = context();
    let mut send = OwnerInput::new(OpKind::MessageSend, &c);
    set(&mut send, "text", "hello");
    set(&mut send, "sender_label", "operator");
    set(&mut send, "deliver", "complete");
    set(&mut send, "resume_recovery", "true");
    assert!(matches!(
        send.command(&c.cwd).unwrap(),
        Command::MessageSend(args) if args.resume_recovery
    ));
    assert!(
        matches!(send.command(&c.cwd).unwrap(),Command::MessageSend(args)if args.resume_recovery&&args.deliver==Deliver::Complete&&args.sender_label.as_deref()==Some("operator"))
    );
    let mut history = OwnerInput::new(OpKind::HistoryRead, &c);
    set(&mut history, "end_message_only", "true");
    assert!(
        matches!(history.command(&c.cwd).unwrap(),Command::HistoryRead(args)if args.end_message_only)
    );
    let mut rebuild = OwnerInput::new(OpKind::IndexRebuild, &c);
    set(&mut rebuild, "dimensions", "512");
    assert!(
        matches!(rebuild.command(&c.cwd).unwrap(),Command::IndexRebuild(args)if args.dimensions==Some(512))
    );
    let mut usage = OwnerInput::new(OpKind::UsageGet, &c);
    set(&mut usage, "run", "other-run");
    assert!(usage.command(&c.cwd).is_err());
    set(&mut usage, "thread", "");
    assert!(
        matches!(usage.command(&c.cwd).unwrap(),Command::UsageGet(args)if args.thread_id.is_none()&&args.run_id.as_deref()==Some("other-run"))
    );
    set(&mut usage, "turn", "other-turn");
    assert!(usage.command(&c.cwd).is_err());
}

#[test]
fn history_read_form_selects_one_display_position_like_the_cli() {
    let c = context();
    let position = |values: &[(&str, &str)]| {
        let mut form = OwnerInput::new(OpKind::HistoryRead, &c);
        for (name, value) in values {
            set(&mut form, name, value);
        }
        form.command(&c.cwd).map(|command| match command {
            Command::HistoryRead(args) => args.display.map(|display| display.position),
            other => panic!("unexpected command {other:?}"),
        })
    };
    assert_eq!(position(&[]), Ok(None));
    assert_eq!(
        position(&[("display", "true")]),
        Ok(Some(HistoryDisplayPosition::Tail))
    );
    assert_eq!(
        position(&[("offset", "40")]),
        Ok(Some(HistoryDisplayPosition::Absolute { offset: 40 }))
    );
    assert_eq!(
        position(&[("from_end", "7")]),
        Ok(Some(HistoryDisplayPosition::FromEnd { offset: 7 }))
    );
    for conflict in [
        &[("display", "true"), ("offset", "1")][..],
        &[("offset", "1"), ("from_end", "1")],
        &[("from_end", "1"), ("parts", "true")],
        &[("display", "true"), ("end_message_only", "true")],
    ] {
        assert!(position(conflict).is_err(), "{conflict:?}");
    }
}

#[test]
fn all_compact_modes_use_existing_range_validation_and_effect_verbs() {
    let c = context();
    for (mode, from, to) in [
        ("deferred", "", ""),
        ("maximal", "", ""),
        ("spill", "a", "b"),
        ("summary", "a", "b"),
        ("trim", "", "b"),
        ("omit", "a", "b"),
        ("restore", "a", ""),
    ] {
        let mut form = OwnerInput::new(OpKind::Compact, &c);
        set(&mut form, "action", mode);
        set(&mut form, "from_node", from);
        set(&mut form, "to_node", to);
        let command = form.command(&c.cwd).unwrap();
        match command {
            Command::Compact(_) => assert_eq!(mode, "deferred"),
            Command::ContextEdit(args) => {
                assert_eq!(
                    args.action,
                    serde_json::from_value::<ContextEditAction>(serde_json::json!(mode)).unwrap()
                )
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(form.metadata(None).verb_label, "実行");
    }
    for (mode, from, to) in [
        ("deferred", "a", ""),
        ("maximal", "a", "b"),
        ("spill", "a", ""),
        ("summary", "", ""),
        ("trim", "a", "b"),
        ("restore", "", "b"),
    ] {
        let mut form = OwnerInput::new(OpKind::Compact, &c);
        set(&mut form, "action", mode);
        set(&mut form, "from_node", from);
        set(&mut form, "to_node", to);
        assert!(form.command(&c.cwd).is_err(), "{mode}");
    }
    assert_eq!(
        OwnerInput::new(OpKind::RunGet, &c)
            .metadata(None)
            .verb_label,
        "表示"
    );
    assert_eq!(
        OwnerInput::new(OpKind::MessageSend, &c)
            .metadata(None)
            .verb_label,
        "送信"
    );
}

#[test]
fn compact_summary_limits_match_new_main_and_reject_other_modes() {
    let c = context();
    let mut form = OwnerInput::new(OpKind::Compact, &c);
    set(&mut form, "action", "summary");
    set(&mut form, "from_node", "a");
    set(&mut form, "to_node", "b");
    set(&mut form, "max_chars", "1200");
    let Command::ContextEdit(args) = form.command(&c.cwd).unwrap() else {
        panic!("summary command required")
    };
    assert_eq!(args.max_chars, Some(1200));
    for mode in ["deferred", "maximal", "spill", "trim", "omit", "restore"] {
        set(&mut form, "action", mode);
        assert!(form.command(&c.cwd).is_err(), "{mode}");
    }
    set(&mut form, "action", "summary");
    for value in ["0", "9223372036854775808", "NaN", "inf", "-1"] {
        set(&mut form, "max_chars", value);
        assert!(form.command(&c.cwd).is_err(), "{value}");
    }
}

#[test]
fn readback_periods_memory_and_resumable_settlement_use_current_typed_args() {
    let c = context();
    let mut shells = OwnerInput::new(OpKind::ShellList, &c);
    set(&mut shells, "exit_code", "-1");
    set(&mut shells, "command_contains", "printf");
    assert!(
        matches!(shells.command(&c.cwd).unwrap(), Command::ShellList(args)
        if args.exit_code == Some(-1) && args.command_contains.as_deref() == Some("printf"))
    );
    for kind in [OpKind::UsageGet, OpKind::CompactList] {
        let mut form = OwnerInput::new(kind, &c);
        set(&mut form, "since", "2026-10-30T00:00:00Z");
        set(&mut form, "until", "2026-10-31T00:00:00Z");
        let value = serde_json::to_value(form.command(&c.cwd).unwrap()).unwrap();
        assert_eq!(value["args"]["since"], "2026-10-30T00:00:00Z");
        assert_eq!(value["args"]["until"], "2026-10-31T00:00:00Z");
    }
    let mut memory = OwnerInput::new(OpKind::Status, &c);
    set(&mut memory, "memory", "true");
    assert!(
        memory.command(&c.cwd).is_err(),
        "memory conflicts with selected Thread filter"
    );
    set(&mut memory, "thread", "");
    assert!(matches!(memory.command(&c.cwd).unwrap(), Command::Status(args) if args.memory));
    let mut wait = OwnerInput::new(OpKind::Wait, &c);
    let metadata = wait.metadata(Some("settled_states")).field.unwrap();
    assert_eq!(
        metadata.tui_default,
        Some(crate::shared::operations::DEFAULT_SETTLEMENT_STATES)
    );
    set(&mut wait, "condition", "thread_settled");
    set(&mut wait, "target", "thread-a thread-b");
    set(&mut wait, "settled_states", "completed recovery_wait");
    set(&mut wait, "settlement_cursor", "previous-wait-cursor");
    let Command::Wait(args) = wait.command(&c.cwd).unwrap() else {
        panic!()
    };
    assert_eq!(
        args.settlement_cursor.as_deref(),
        Some("previous-wait-cursor")
    );
    assert!(
        matches!(&args.conditions[0], WaitCondition::ThreadSettled {thread_ids, states}
        if thread_ids == &["thread-a", "thread-b"] && states == &["completed", "recovery_wait"])
    );
}

#[test]
fn grouped_usage_form_preserves_catalogue_fields_optional_defaults_and_typed_values() {
    let context = Context::default();
    let mut form = OwnerInput::new(OpKind::UsageGet, &context);
    let Command::UsageGet(default) = form.command(std::path::Path::new(".")).unwrap() else {
        panic!("usage")
    };
    assert!(
        default.group_by.is_none()
            && default.timezone.is_none()
            && default.limit.is_none()
            && default.cursor.is_none()
    );
    for (field, value) in [
        ("group_by", "thread"),
        ("timezone", "UTC"),
        ("limit", "12"),
        ("cursor", "opaque"),
    ] {
        set(&mut form, field, value);
    }
    let Command::UsageGet(args) = form.command(std::path::Path::new(".")).unwrap() else {
        panic!("usage")
    };
    assert_eq!(args.group_by.as_deref(), Some("thread"));
    assert_eq!(args.timezone.as_deref(), Some("UTC"));
    assert_eq!(args.limit, Some(12));
    assert_eq!(args.cursor.as_deref(), Some("opaque"));
    assert!(args.thread_id.is_none());
}

#[test]
fn registered_owner_forms_have_fields_and_projected_metadata() {
    let context = context();
    for &kind in OpKind::ALL.iter() {
        use crate::shared::operations::Route;
        if crate::tui_catalogue_text::operation_for(kind).spec().route != Route::Owner {
            continue;
        }
        let input = OwnerInput::new(kind, &context);
        assert!(!input.fields.is_empty(), "{kind:?}");
        for field in &input.fields {
            assert!(
                input.metadata(Some(field.name)).field.is_some(),
                "{kind:?}: {}",
                field.name
            );
        }
    }
}

#[test]
fn retry_and_stop_target_the_current_run_not_a_past_reference() {
    let context = Context {
        run: "past-reference".into(),
        current_run: "current-recovery".into(),
        ..Default::default()
    };
    assert!(
        matches!(OwnerInput::new(OpKind::RunGet,&context).command(&context.cwd).unwrap(), Command::RunGet(target) if target.run_id == "past-reference")
    );
    for kind in [OpKind::RunRetry, OpKind::RunStop] {
        assert!(
            matches!(OwnerInput::new(kind,&context).command(&context.cwd).unwrap(), Command::RunRetry(crate::protocol::RunRetryArgs { run_id, .. }) | Command::RunStop(crate::protocol::RunStopTarget::Run { run_id, .. }) if run_id == "current-recovery")
        );
    }
}

#[test]
fn search_form_has_explicit_optional_scope_and_typed_filters() {
    let context = Context {
        thread: "current-thread".into(),
        ..Default::default()
    };
    let mut form = OwnerInput::new(OpKind::HistorySearch, &context);
    set(&mut form, "query", "needle");
    assert!(
        matches!(form.command(&context.cwd).unwrap(), Command::HistorySearch(a) if a.thread_id.is_none())
    );
    set(&mut form, "thread", "target");
    set(&mut form, "kinds", "user assistant");
    set(&mut form, "exclude_kinds", "tool");
    set(&mut form, "from", "2026-01-01T00:00:00Z");
    assert!(
        matches!(form.command(&context.cwd).unwrap(), Command::HistorySearch(a) if a.thread_id.as_deref()==Some("target") && a.kinds == ["user", "assistant"] && a.exclude_kinds == ["tool"] && a.from.is_some())
    );
    set(&mut form, "to", "invalid");
    assert!(form.command(&context.cwd).is_err());
}

#[cfg(unix)]
#[test]
fn form_paths_reject_non_utf8_base_without_changing_representable_absolute_targets() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    let cwd = std::env::temp_dir().join(OsString::from_vec(b"bad-\xff".to_vec()));
    let context = Context {
        cwd: cwd.clone(),
        thread: "thread".into(),
        ..Default::default()
    };
    for (kind, field) in [(OpKind::ThreadSet, "cwd"), (OpKind::AttachmentAdd, "path")] {
        let mut form = OwnerInput::new(kind, &context);
        form.fields
            .iter_mut()
            .find(|input| input.name == field)
            .unwrap()
            .value = "relative".into();
        assert!(form.command(&cwd).unwrap_err().contains("UTF-8"));
        let valid = std::env::temp_dir().join("valid-target");
        form.fields
            .iter_mut()
            .find(|input| input.name == field)
            .unwrap()
            .value = valid.to_str().unwrap().into();
        let command = form.command(&cwd).unwrap();
        match command {
            Command::ThreadSet(args) => assert_eq!(args.cwd.as_deref(), valid.to_str()),
            Command::AttachmentAdd(args) => assert_eq!(args.paths, [valid.to_str().unwrap()]),
            _ => panic!("wrong operation"),
        }
    }
}

#[test]
fn agents_forms_preserve_relative_target_paths() {
    let context = Context {
        thread: "target".into(),
        node: "source".into(),
        ..Default::default()
    };
    for kind in [OpKind::ThreadCreate, OpKind::ThreadFork, OpKind::ThreadSet] {
        let mut form = OwnerInput::new(kind, &context);
        form.fields
            .iter_mut()
            .find(|f| f.name == "agents")
            .unwrap()
            .value = "roles/coder.md".into();
        let value = serde_json::to_value(form.command(&context.cwd).unwrap()).unwrap();
        assert_eq!(value["args"]["agents"], "roles/coder.md");
    }
}

#[test]
fn title_form_distinguishes_keep_set_and_auto() {
    let context = Context::default();
    let mut form = OwnerInput::new(OpKind::ThreadSet, &context);
    set(&mut form, "model", "unchanged-model");
    assert!(
        matches!(form.command(&context.cwd).unwrap(), Command::ThreadSet(a) if a.title.is_none())
    );
    set(&mut form, "title_mode", "set");
    set(&mut form, "title", "調査");
    assert!(
        matches!(form.command(&context.cwd).unwrap(), Command::ThreadSet(a) if a.title.as_deref() == Some("調査"))
    );
    set(&mut form, "title_mode", "auto");
    assert!(
        matches!(form.command(&context.cwd).unwrap(), Command::ThreadSet(a) if a.title.as_deref() == Some(""))
    );
}

#[test]
fn parent_form_distinguishes_unchanged_detach_and_move() {
    let context = Context::default();
    let mut form = OwnerInput::new(OpKind::ThreadSet, &context);
    set(&mut form, "model", "unchanged-model");
    // Empty leaves the parent alone.
    assert!(
        matches!(form.command(&context.cwd).unwrap(), Command::ThreadSet(a) if a.parent_thread_id.is_none())
    );
    // `none` detaches (the wire value is the empty string).
    set(&mut form, "parent", "none");
    assert!(
        matches!(form.command(&context.cwd).unwrap(), Command::ThreadSet(a) if a.parent_thread_id.as_deref() == Some(""))
    );
    // An ID moves the Thread under it.
    set(&mut form, "parent", "new-parent-id");
    assert!(
        matches!(form.command(&context.cwd).unwrap(), Command::ThreadSet(a) if a.parent_thread_id.as_deref() == Some("new-parent-id"))
    );
    // A move alone is a valid thread.set (no other field needed).
    set(&mut form, "model", "");
    assert!(
        matches!(form.command(&context.cwd).unwrap(), Command::ThreadSet(a) if a.parent_thread_id.is_some() && a.model.is_none())
    );
}
