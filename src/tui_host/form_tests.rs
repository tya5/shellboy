//! Verify catalogue-backed form submission through the production Host binding.
use super::{Context, FieldSeed, Host, Native, OpKind};
use crate::protocol::{
    Command, CommandPolicy, ContextEditAction, Deliver, HistoryDisplayPosition, WaitCondition,
};
use shellboy_protocol::startup::UiLanguage;
use shellboy_tui::key_hints::EnterVerb;
use shellboy_tui::operation_kind::{FormInput, FormMetadata, FormSubmission};
use std::path::{Path, PathBuf};

struct OwnerInput {
    kind: OpKind,
    fields: Vec<FieldSeed>,
    builder: <Native as Host>::FormBuilder,
}

impl OwnerInput {
    fn new(kind: OpKind, context: &Context) -> Self {
        let (fields, builder, _, _) = Native::form_definition(kind, context);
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

    fn invocation(
        &self,
        cwd: &Path,
    ) -> Result<FormSubmission<crate::client_operation::ClientOperation>, String> {
        self.with_input(cwd, |input| Native::build_form(self.builder, input))
    }

    fn command(&self, cwd: &Path) -> Result<Command, String> {
        match self.invocation(cwd)? {
            FormSubmission::Owner(command) => Ok(*command),
            FormSubmission::Client(_) => panic!("expected an owner command"),
        }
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
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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
        assert_eq!(form.metadata(None).verb, EnterVerb::Execute);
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
        OwnerInput::new(OpKind::RunGet, &c).metadata(None).verb,
        EnterVerb::Display
    );
    assert_eq!(
        OwnerInput::new(OpKind::MessageSend, &c).metadata(None).verb,
        EnterVerb::Send
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn every_operation_builds_its_independent_wire_contract_and_distinct_target_arguments() {
    use serde_json::json;
    let id = |n| format!("00000000-0000-4000-8000-{n:012}");
    let context = Context {
        thread: id(1),
        node: id(2),
        message: id(3),
        operation: id(4),
        run: id(5),
        current_run: id(6),
        turn: id(7),
        execution: id(8),
        cwd: PathBuf::from("/tmp"),
        ..Default::default()
    };
    // Independent public-wire expectations, not derived from enum labels,
    // builder functions, or repeated identical target fixtures.
    let expected = [
        (
            OpKind::ThreadList,
            "thread.list",
            json!({"limit":20,"query":"synthetic text"}),
        ),
        (OpKind::ThreadGet, "thread.get", json!({"thread_id":id(1)})),
        (
            OpKind::ThreadBranches,
            "thread.branches",
            json!({"thread_id":id(1),"limit":50}),
        ),
        (
            OpKind::UsageGet,
            "usage.get",
            json!({"thread_id":id(1),"run_id":null,"turn_id":null,"include_children":false}),
        ),
        (
            OpKind::ThreadCreate,
            "thread.create",
            json!({"model":"model"}),
        ),
        (
            OpKind::ThreadFork,
            "thread.fork",
            json!({"thread_id":id(1),"node_id":id(2)}),
        ),
        (
            OpKind::ThreadDelete,
            "thread.delete",
            json!({"thread_id":id(1),"descendants":false}),
        ),
        (
            OpKind::ThreadPrune,
            "thread.prune",
            json!({"thread_id":id(1),"before_node_id":id(2),"dry_run":true}),
        ),
        (
            OpKind::ThreadRewind,
            "thread.rewind",
            json!({"thread_id":id(1),"node_id":id(2)}),
        ),
        (
            OpKind::ThreadArchive,
            "thread.archive",
            json!({"thread_ids":[id(1)]}),
        ),
        (
            OpKind::ThreadUnarchive,
            "thread.unarchive",
            json!({"thread_ids":[id(1)]}),
        ),
        (
            OpKind::ThreadTag,
            "thread.tag",
            json!({"thread_ids":[id(1)],"add":["a"]}),
        ),
        (OpKind::ThreadTags, "thread.tags", json!({"limit":20})),
        (OpKind::ThreadCwds, "thread.cwds", json!({"limit":20})),
        (
            OpKind::ThreadSet,
            "thread.set",
            json!({"thread_id":id(1),"model":"model"}),
        ),
        (
            OpKind::MessageSend,
            "message.send",
            json!({"thread_id":id(1),"text":"synthetic text"}),
        ),
        (
            OpKind::MessageReply,
            "message.reply",
            json!({"message_id":id(3),"text":"synthetic text"}),
        ),
        (
            OpKind::MessageGet,
            "message.get",
            json!({"message_id":id(3)}),
        ),
        (
            OpKind::OperationGet,
            "operation.get",
            json!({"operation_id":id(4)}),
        ),
        (OpKind::RunGet, "run.get", json!({"run_id":id(5)})),
        (OpKind::RunRetry, "run.retry", json!({"run_id":id(6)})),
        (OpKind::RunStop, "run.stop", json!({"run_id":id(6)})),
        (OpKind::TurnGet, "turn.get", json!({"turn_id":id(7)})),
        (
            OpKind::Wait,
            "wait",
            json!({"conditions":[{"type":"turn_completed","turn_id":id(7)}],"timeout_ms":30000}),
        ),
        (
            OpKind::HistoryList,
            "history.list",
            json!({"thread_id":id(1),"limit":20}),
        ),
        (
            OpKind::HistoryRead,
            "history.read",
            json!({"node_id":id(2),"limit_bytes":65536,"encoding":"UTF-8"}),
        ),
        (
            OpKind::HistorySearch,
            "history.search",
            json!({"query":"synthetic text","limit":10,"thread_id":null}),
        ),
        (
            OpKind::ShellList,
            "shell.list",
            json!({"thread_id":id(1),"limit":50}),
        ),
        (OpKind::ShellGet, "shell.get", json!({"execution_id":id(8)})),
        (
            OpKind::ShellRead,
            "shell.read",
            json!({"execution_id":id(8),"limit_bytes":65536}),
        ),
        (
            OpKind::ShellStop,
            "shell.stop",
            json!({"execution_id":id(8)}),
        ),
        (
            OpKind::AttachmentAdd,
            "attachment.add",
            json!({"thread_id":id(1),"paths":[context.cwd.join("synthetic.txt").to_string_lossy()],"kind":"file"}),
        ),
        (
            OpKind::AttachmentList,
            "attachment.list",
            json!({"thread_id":id(1)}),
        ),
        (
            OpKind::AttachmentRemove,
            "attachment.remove",
            json!({"thread_id":id(1),"attachment_id":id(9)}),
        ),
        (
            OpKind::CompactList,
            "compact.list",
            json!({"thread_id":id(1),"limit":50}),
        ),
        (OpKind::Compact, "compact", json!({"thread_id":id(1)})),
        (
            OpKind::IndexStatus,
            "index.status",
            json!({"scope":null,"thread_ids":[id(1)]}),
        ),
        (
            OpKind::IndexBackfill,
            "index.backfill",
            json!({"scope":"threads","thread_ids":[id(1)]}),
        ),
        (
            OpKind::IndexRetry,
            "index.retry",
            json!({"scope":"threads","thread_ids":[id(1)]}),
        ),
        (
            OpKind::IndexRebuild,
            "index.rebuild",
            json!({"scope":"threads","thread_ids":[id(1)]}),
        ),
        (
            OpKind::StorageStatus,
            "storage.status",
            json!({"category":"all"}),
        ),
        (
            OpKind::StorageCollect,
            "storage.collect",
            json!({"category":"all"}),
        ),
        (OpKind::ModelList, "model.list", json!({"thread_id":id(1)})),
        (
            OpKind::HistoryRelations,
            "history.relations",
            json!({"node_id":id(2),"relation":"previous","limit":50}),
        ),
        (
            OpKind::HistoryWindow,
            "history.window",
            json!({"thread_id":id(1),"before":20,"after":20}),
        ),
        (
            OpKind::ThreadDeletePreview,
            "thread.delete_preview",
            json!({"thread_id":id(1),"descendants":false}),
        ),
        (
            OpKind::Status,
            "status",
            json!({"thread_id":id(1),"limit":50,"all":false}),
        ),
        (
            OpKind::MessageCancel,
            "message.cancel",
            json!({"message_ids":[id(3)]}),
        ),
        (
            OpKind::IndexPreview,
            "index.preview",
            json!({"scope":"threads","thread_ids":[id(1)]}),
        ),
        (OpKind::IndexProbe, "index.probe", json!({})),
        (
            OpKind::IndexShrink,
            "index.shrink",
            json!({"dry_run":true,"cancel":false,"revert":false}),
        ),
        (
            OpKind::IndexRemove,
            "index.remove",
            json!({"space_id":"space-id","dry_run":true}),
        ),
    ];
    // Expected durable intentions, independent of dispatch ownership and
    // the read-only classifier: wait also owns saved lifecycle state.
    let receipt_commands = std::collections::HashSet::from([
        "thread.create",
        "thread.fork",
        "thread.delete",
        "thread.rewind",
        "thread.archive",
        "thread.unarchive",
        "thread.tag",
        "thread.set",
        "message.send",
        "message.reply",
        "message.cancel",
        "run.retry",
        "run.stop",
        "wait",
        "shell.stop",
        "attachment.add",
        "attachment.remove",
        "compact",
        "index.backfill",
        "index.retry",
        "index.rebuild",
        "index.probe",
        "index.shrink",
        "index.remove",
        "storage.collect",
    ]);
    let mut names = std::collections::HashSet::new();
    for (operation, name, args) in expected {
        assert!(names.insert(name), "duplicate wire contract {name}");
        let mut form = OwnerInput::new(operation, &context);
        let mut fields = std::collections::HashSet::new();
        for field in &mut form.fields {
            assert!(
                fields.insert(field.name),
                "duplicate field in {name}: {}",
                field.name
            );
            if field.value.is_empty() {
                field.value = match field.name {
                    "text" | "query" => "synthetic text".into(),
                    "space" => "space-id".into(),
                    "path" => "synthetic.txt".into(),
                    "attachment" => id(9),
                    "messages" => id(3),
                    "model" => "model".into(),
                    "add_tags" => "a".into(),
                    _ => String::new(),
                };
            }
        }
        let command = form
            .command(&context.cwd)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(command.name(), name);
        assert_eq!(
            crate::shared::operations::OperationId::from_owner_command(&command),
            Some(crate::tui_catalogue_text::operation_for(operation)),
            "form and result must use the same typed operation identity"
        );
        use crate::protocol::CommandRoute;
        assert_eq!(
            command.route(),
            if name == "status" {
                CommandRoute::StatusProjection
            } else if matches!(
                name,
                "model.list"
                    | "thread.delete"
                    | "shell.stop"
                    | "shell.get"
                    | "shell.read"
                    | "wait"
                    | "history.search"
                    | "index.status"
                    | "index.preview"
                    | "index.probe"
                    | "index.shrink"
                    | "index.remove"
                    | "index.backfill"
                    | "index.retry"
                    | "index.rebuild"
                    | "storage.status"
                    | "storage.collect"
            ) {
                CommandRoute::Runtime
            } else {
                CommandRoute::Database
            }
        );
        assert_eq!(
            command.requires_receipt(),
            receipt_commands.contains(name),
            "{name} receipt contract"
        );
        assert_eq!(
            command.runtime_cancellable(),
            matches!(
                name,
                "model.list"
                    | "history.search"
                    | "index.backfill"
                    | "index.rebuild"
                    | "index.retry"
                    | "index.preview"
                    | "index.probe"
                    | "index.shrink"
                    | "index.remove"
                    | "storage.collect"
                    | "storage.status"
                    | "shell.get"
                    | "shell.read"
            )
        );
        assert_eq!(
            command.runtime_allowed_while_stopping(),
            matches!(name, "shell.stop")
        );
        assert_eq!(
            command.changes_context(),
            matches!(
                name,
                "thread.create"
                    | "thread.fork"
                    | "thread.rewind"
                    | "thread.archive"
                    | "thread.unarchive"
                    | "thread.tag"
                    | "thread.delete"
                    | "thread.set"
                    | "message.send"
                    | "message.reply"
                    | "message.cancel"
                    | "run.retry"
                    | "run.stop"
                    | "attachment.add"
                    | "attachment.remove"
                    | "compact"
            )
        );
        assert_eq!(
            command.is_read_only(),
            matches!(
                name,
                "status"
                    | "model.list"
                    | "thread.list"
                    | "thread.get"
                    | "thread.branches"
                    | "thread.tags"
                    | "thread.cwds"
                    | "usage.get"
                    | "shell.list"
                    | "compact.list"
                    | "thread.delete_preview"
                    | "thread.prune"
                    | "message.get"
                    | "operation.get"
                    | "run.get"
                    | "turn.get"
                    | "history.list"
                    | "history.window"
                    | "history.read"
                    | "history.search"
                    | "history.relations"
                    | "shell.get"
                    | "shell.read"
                    | "attachment.list"
                    | "index.status"
                    | "index.preview"
                    | "storage.status"
            )
        );
        let actual = serde_json::to_value(command).unwrap();
        assert_eq!(actual["command"], name);
        for (key, value) in args.as_object().unwrap() {
            assert_eq!(&actual["args"][key], value, "{name} argument {key}");
        }
    }
    assert!(
        receipt_commands.is_subset(&names),
        "every receipt operation has a form fixture"
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn history_filters_and_delete_boolean_keep_the_public_contract() {
    let context = Context {
        thread: "thread".into(),
        ..Default::default()
    };
    let mut history = OwnerInput::new(OpKind::HistoryList, &context);
    for (name, value) in [
        ("run", "run"),
        ("since", "2026-10-25T00:00:00Z"),
        ("state", "running"),
    ] {
        history
            .fields
            .iter_mut()
            .find(|field| field.name == name)
            .unwrap()
            .value = value.into();
    }
    assert!(
        matches!(history.command(&context.cwd).unwrap(), Command::HistoryList(args)
        if args.run_id.as_deref() == Some("run") && args.since.as_deref() == Some("2026-10-25T00:00:00Z") && args.shell_state.as_deref() == Some("running"))
    );
    history
        .fields
        .iter_mut()
        .find(|field| field.name == "state")
        .unwrap()
        .value = "applied".into();
    assert!(
        history
            .command(&context.cwd)
            .unwrap_err()
            .contains("saved shell execution state")
    );
    for operation in [OpKind::ThreadDelete, OpKind::ThreadDeletePreview] {
        let mut form = OwnerInput::new(operation, &context);
        for value in ["true", "false", ""] {
            form.fields
                .iter_mut()
                .find(|field| field.name == "descendants")
                .unwrap()
                .value = value.into();
            match form.command(&context.cwd) {
                Ok(Command::ThreadDelete(args) | Command::ThreadDeletePreview(args)) => {
                    assert_eq!(args.descendants, value == "true")
                }
                Err(_) => assert!(value.is_empty()),
                other => panic!("unexpected command: {other:?}"),
            }
            if value.is_empty() {
                assert!(form.command(&context.cwd).is_err());
            }
        }
    }
}

#[path = "client_form_policy.rs"]
mod client_form_policy;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn thread_list_form_projects_awaiting_help_and_bounds_the_typed_filter() {
    let cwd = Path::new("/");
    let mut form = OwnerInput::new(OpKind::ThreadList, &Context::default());
    for language in [UiLanguage::Ja, UiLanguage::En] {
        let metadata = form
            .with_input(cwd, |input| {
                Native::form_metadata(FormInput { language, ..input }, Some("awaiting"), true)
            })
            .field
            .expect("awaiting field metadata");
        assert!(!metadata.label.is_empty());
        assert!(!metadata.help.is_empty());
    }
    let Command::ThreadList(args) = form.command(cwd).unwrap() else {
        panic!("thread list command")
    };
    assert_eq!(args.awaiting, None);
    for value in ["human".to_owned(), "thread".to_owned(), "n".repeat(256)] {
        set(&mut form, "awaiting", &value);
        let Command::ThreadList(args) = form.command(cwd).unwrap() else {
            panic!("thread list command")
        };
        assert_eq!(args.awaiting, Some(value));
    }
    set(&mut form, "awaiting", &"n".repeat(257));
    assert!(form.command(cwd).is_err());
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn missing_fields_are_rejected_but_a_blank_optional_connection_is_accepted() {
    let context = Context::default();
    let cwd = Path::new("/");
    let mut create = OwnerInput::new(OpKind::ThreadCreate, &context);
    set(&mut create, "connection", "");
    assert!(
        matches!(create.command(cwd).unwrap(), Command::ThreadCreate(args) if args.connection.is_none())
    );
    create.fields.retain(|field| field.name != "connection");
    assert!(create.command(cwd).unwrap_err().contains("connection"));
    let mut read = OwnerInput::new(OpKind::ThreadGet, &context);
    read.fields.retain(|field| field.name != "thread");
    assert!(read.command(cwd).unwrap_err().contains("thread"));
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn operation_metadata_projects_real_list_markers_and_delete_warning() {
    let context = context();
    use crate::shared::operations::{Confirmation, Effect};
    use crate::tui_catalogue_text::{operation_for, text_for};
    for (kind, effect) in [
        (OpKind::ThreadSet, Effect::SavedMutation),
        (OpKind::RunStop, Effect::RuntimeControl),
        (OpKind::RunGet, Effect::Inspect),
    ] {
        assert_eq!(operation_for(kind).spec().effect, effect);
        assert_eq!(
            OwnerInput::new(kind, &context).metadata(None).list_marker,
            text_for(effect.list_marker(), UiLanguage::Ja)
        );
    }
    assert_eq!(
        operation_for(OpKind::ThreadDelete).spec().confirmation,
        Confirmation::ThreadDeletePreview
    );
    let form = OwnerInput::new(OpKind::ThreadDelete, &context);
    for language in [UiLanguage::En, UiLanguage::Ja] {
        let facts = form.with_input(&context.cwd, |input| {
            Native::form_metadata(FormInput { language, ..input }, Some("thread"), true)
        });
        assert!(!facts.help.expect("help requested").confirmation.is_empty());
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn status_and_title_forms_reject_cleared_and_unknown_choices() {
    let context = context();
    for (kind, field, valid) in [
        (OpKind::Status, "all", "false"),
        (OpKind::ThreadSet, "title_mode", "keep"),
    ] {
        let mut form = OwnerInput::new(kind, &context);
        if kind == OpKind::ThreadSet {
            set(&mut form, "model", "fixture-model");
        }
        for invalid in ["", "unknown"] {
            set(&mut form, field, invalid);
            assert!(form.command(&context.cwd).is_err());
        }
        set(&mut form, field, valid);
        form.command(&context.cwd)
            .unwrap_or_else(|error| panic!("{kind:?}: {error}"));
    }
}
