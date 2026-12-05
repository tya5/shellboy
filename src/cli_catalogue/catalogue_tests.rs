use super::*;
use crate::cli::Cli;
use clap::{CommandFactory, Parser};
use std::collections::{BTreeMap, BTreeSet};

fn executable_commands(
    command: &clap::Command,
    path: &mut Vec<String>,
    leaves: &mut BTreeMap<String, clap::Command>,
) {
    if command.get_name() == "help" {
        // clap's generated help navigator is parser UI, not an executable action.
        return;
    }
    // clap's actual executable contract includes optional-subcommand parents
    // such as `compact`, in addition to the usual executable leaves.
    if !path.is_empty()
        && (command.get_subcommands().next().is_none() || !command.is_subcommand_required_set())
    {
        assert!(leaves.insert(path.join(" "), command.clone()).is_none());
    }
    for child in command.get_subcommands() {
        path.push(child.get_name().to_owned());
        executable_commands(child, path, leaves);
        path.pop();
    }
}

#[test]
fn thread_set_spill_has_a_real_typed_cli_binding_and_clear_choice() {
    let spec = OperationId::ThreadSet.spec();
    let field = spec
        .field(FieldId::SpillPolicy)
        .expect("ThreadSet spill field");
    assert_eq!(field.field.kind, FieldType::Choice);
    assert_eq!(
        field.field.default_origin,
        DefaultOrigin::TargetThreadSettings
    );
    assert_eq!(field.choices, vec!["on", "off", ""]);
    let binding = OperationId::ThreadSet.primary_cli();
    assert!(binding.arguments.iter().any(|argument| {
        argument.spelling == "--spill" && argument.field == FieldId::SpillPolicy
    }));
}

#[test]
fn recovery_rewind_cli_run_binding_is_explicit_and_has_no_selected_run_default() {
    let spec = OperationId::ThreadRewind.spec();
    let field = spec
        .field(FieldId::RecoveryRun)
        .expect("recovery-only Run selector");
    assert_eq!(field.field.default_origin, DefaultOrigin::None);
    assert_eq!(field.field.kind, FieldType::Id(IdKind::Run));
    let binding = OperationId::ThreadRewind.primary_cli();
    let argument = binding
        .arguments
        .iter()
        .find(|argument| argument.spelling == "--run")
        .expect("explicit recovery selector flag");
    assert_eq!(argument.field, FieldId::RecoveryRun);
    assert!(argument.takes_value);
    assert_eq!(argument.default, None);
}

#[test]
fn explicit_cli_only_paths_do_not_require_generated_form_bindings() {
    let mut parser = Cli::command();
    parser.build();
    let mut leaves = BTreeMap::new();
    executable_commands(&parser, &mut vec![], &mut leaves);
    for name in ["serve", "shutdown", "storage check"] {
        let lifecycle = leaves
            .remove(name)
            .expect("tracked headless lifecycle path");
        for flag in ["instructions", "docs-source"] {
            assert_eq!(
                lifecycle
                    .get_arguments()
                    .any(|arg| arg.get_long() == Some(flag)),
                name == "serve",
                "{name} --{flag}",
            );
        }
        assert!(
            !CLI_BINDINGS
                .iter()
                .any(|binding| binding.path.join(" ") == name),
            "headless lifecycle must not be offered as a TUI form"
        );
    }
    // Terminal line client (#242): its own prompt loop, never a TUI form.
    let chat = leaves.remove("chat").expect("tracked chat path");
    assert!(
        chat.get_arguments()
            .any(|arg| arg.get_long() == Some("until"))
    );
    assert!(
        !CLI_BINDINGS
            .iter()
            .any(|binding| binding.path.join(" ") == "chat"),
        "chat must not be offered as a TUI form"
    );
    // Change-hint long-poll (#243): a scripting/bridge call, never a TUI form.
    assert!(leaves.remove("events wait").is_some());
    assert!(
        !CLI_BINDINGS
            .iter()
            .any(|binding| binding.path.join(" ") == "events wait"),
        "events wait must not be offered as a TUI form"
    );
    // Settings reads and writes (#266) and stored keys and connection test (#269): owner calls with no generated TUI form.
    for name in [
        "config get",
        "config set",
        "config adopt",
        "credentials set",
        "credentials clear",
        "connection test",
    ] {
        assert!(leaves.remove(name).is_some());
        assert!(
            !CLI_BINDINGS
                .iter()
                .any(|binding| binding.path.join(" ") == name),
            "{name} must not be offered as a TUI form"
        );
    }
    // Snapshot discovery is an explicit CLI read, not a generated TUI form.
    let draft_list = leaves
        .remove("draft list")
        .expect("tracked draft read path");
    let actual = draft_list
        .get_arguments()
        .filter(|arg| !matches!(arg.get_id().as_str(), "help" | "version"))
        .map(|arg| {
            format!(
                "--{}",
                arg.get_long().expect("draft list uses named options")
            )
        })
        .collect::<BTreeSet<_>>();
    let mut expected = ["--thread", "--kind", "--limit", "--cursor"]
        .map(str::to_owned)
        .into_iter()
        .collect::<BTreeSet<_>>();
    expected.extend(GLOBAL_ARGUMENTS.iter().map(|arg| arg.spelling.to_owned()));
    assert_eq!(actual, expected);
    assert!(
        !CLI_BINDINGS
            .iter()
            .any(|binding| binding.path.join(" ") == "draft list")
    );
    // Human decision requests (#262) are model-origin CLI operations, not TUI forms.
    assert!(leaves.remove("message ask").is_some());
    assert!(
        !CLI_BINDINGS
            .iter()
            .any(|binding| binding.path.join(" ") == "message ask")
    );
    // Standalone explicit maintenance (#238): owner-stopped, never a TUI form.
    let vacuum = leaves
        .remove("storage vacuum")
        .expect("tracked standalone vacuum path");
    let actual = vacuum
        .get_arguments()
        .filter(|arg| !matches!(arg.get_id().as_str(), "help" | "version"))
        .map(|arg| format!("--{}", arg.get_long().expect("named options only")))
        .collect::<BTreeSet<_>>();
    let mut expected = BTreeSet::from(["--dry-run".to_owned()]);
    expected.extend(GLOBAL_ARGUMENTS.iter().map(|arg| arg.spelling.to_owned()));
    assert_eq!(actual, expected);
    assert!(
        !CLI_BINDINGS
            .iter()
            .any(|binding| binding.path.join(" ") == "storage vacuum")
    );
    // Scratch cleanup is explicit local maintenance, not an owner operation.
    let clear = leaves
        .remove("storage clear")
        .expect("standalone scratch cleanup");
    for args in [
        &["--logs"][..],
        &["vacuum"][..],
        &["staging", "--file", "stage.tmp"][..],
        &["installer", "--confirm-no-install"][..],
        &["rollbacks"][..],
    ] {
        Cli::try_parse_from(
            ["shellboy", "storage", "clear"]
                .into_iter()
                .chain(args.iter().copied()),
        )
        .unwrap();
    }
    for args in [
        &[][..],
        &["--logs", "vacuum"][..],
        &["--logs", "--file", "stage.tmp"][..],
        &["--logs", "--confirm-no-install"][..],
    ] {
        assert!(
            Cli::try_parse_from(
                ["shellboy", "storage", "clear"]
                    .into_iter()
                    .chain(args.iter().copied())
            )
            .is_err()
        );
    }
    for flag in ["logs", "file", "confirm-no-install"] {
        assert!(
            clear
                .get_arguments()
                .any(|arg| arg.get_long() == Some(flag))
        );
    }
    assert!(
        !CLI_BINDINGS
            .iter()
            .any(|binding| binding.path == ["storage", "clear"])
    );
    // A standalone read-only debug client (#137), deliberately not a TUI form:
    // it reads the database directly and never routes through an owner.
    let request = leaves
        .remove("thread request")
        .expect("tracked standalone debug path");
    let actual = request
        .get_arguments()
        .filter(|arg| !matches!(arg.get_id().as_str(), "help" | "version"))
        .map(|arg| format!("--{}", arg.get_long().expect("named options only")))
        .collect::<BTreeSet<_>>();
    let mut expected = ["--thread", "--attempt", "--compare-attempt", "--body"]
        .map(str::to_owned)
        .into_iter()
        .collect::<BTreeSet<_>>();
    expected.extend(GLOBAL_ARGUMENTS.iter().map(|arg| arg.spelling.to_owned()));
    assert_eq!(actual, expected);
    assert!(
        !CLI_BINDINGS
            .iter()
            .any(|binding| binding.path == ["thread", "request"]),
        "the debug client must not be offered as a TUI form"
    );
    let import = leaves
        .remove("thread import")
        .expect("tracked import CLI path");
    assert!(
        import
            .get_arguments()
            .any(|arg| arg.get_long() == Some("in") && arg.is_required_set())
    );
    let export = leaves
        .remove("thread export")
        .expect("tracked export CLI path");
    for option in ["thread_id", "out"] {
        assert!(
            export
                .get_arguments()
                .any(|arg| arg.get_id() == option && arg.is_required_set())
        );
    }
    for path in ["protocol schema", "protocol cli-contract"] {
        let command = leaves
            .remove(path)
            .expect("tracked standalone inspection path");
        let actual = command
            .get_arguments()
            .filter(|arg| !matches!(arg.get_id().as_str(), "help" | "version"))
            .map(|arg| {
                format!(
                    "--{}",
                    arg.get_long().expect("inspection options are named")
                )
            })
            .collect::<BTreeSet<_>>();
        let expected = GLOBAL_ARGUMENTS
            .iter()
            .map(|arg| arg.spelling.to_owned())
            .collect();
        assert_eq!(actual, expected, "standalone inspection options for {path}");
        assert!(
            !CLI_BINDINGS
                .iter()
                .any(|binding| binding.path.join(" ") == path)
        );
    }
    // The startup timing inspector is standalone and intentionally has no TUI operation binding.
    let startup = leaves.remove("startup").expect("tracked startup CLI path");
    let actual = startup
        .get_arguments()
        .filter(|arg| !matches!(arg.get_id().as_str(), "help" | "version"))
        .map(|arg| format!("--{}", arg.get_long().expect("startup options are named")))
        .collect::<BTreeSet<_>>();
    let mut expected = ["--last"]
        .map(str::to_owned)
        .into_iter()
        .collect::<BTreeSet<_>>();
    expected.extend(GLOBAL_ARGUMENTS.iter().map(|arg| arg.spelling.to_owned()));
    assert_eq!(actual, expected);
    assert!(
        !CLI_BINDINGS
            .iter()
            .any(|binding| binding.path == ["startup"]),
        "standalone diagnostics must not be offered as a TUI form"
    );
}

#[test]
fn identities_are_complete_and_attach_is_the_only_explicit_alias() {
    let ids = OperationId::ALL.iter().copied().collect::<BTreeSet<_>>();
    assert_eq!(ids.len(), OperationId::ALL.len());
    assert_eq!(
        SPECS.iter().map(|spec| spec.id).collect::<BTreeSet<_>>(),
        ids
    );
    for id in OperationId::ALL {
        assert_eq!(
            CLI_BINDINGS
                .iter()
                .filter(|binding| binding.operation == *id && binding.alias_of.is_none())
                .count(),
            1
        );
        let spec = id.spec();
        assert!(!spec.label.trim().is_empty() && !spec.meaning.trim().is_empty());
        assert_eq!(id.label_text().key, TextKey::Label(*id));
        assert_eq!(id.meaning_text().key, TextKey::Meaning(*id));
        for &field in spec.fields {
            let field = spec.field(field).unwrap();
            assert!(!field.field.label.is_empty() && !field.field.help.is_empty());
            assert_eq!(
                field.field.label_text(*id).key,
                TextKey::FieldLabel(*id, field.field.id)
            );
            assert_eq!(
                field.field.help_text(*id).key,
                TextKey::FieldHelp(*id, field.field.id)
            );
            assert!(!field.field.discovery.text().fallback.is_empty());
        }
    }
    let aliases = CLI_BINDINGS
        .iter()
        .filter(|binding| binding.alias_of.is_some())
        .collect::<Vec<_>>();
    assert_eq!(aliases.len(), 1);
    assert_eq!(aliases[0].path, ["attach"]);
    assert_eq!(aliases[0].operation, OperationId::AttachmentAdd);
    assert_eq!(aliases[0].alias_of, Some(&["attachment", "add"][..]));
    assert_eq!(
        aliases[0]
            .arguments
            .iter()
            .find(|arg| arg.field == FieldId::Path)
            .unwrap()
            .spelling,
        "path"
    );
    let add_path = OperationId::AttachmentAdd
        .primary_cli()
        .arguments
        .iter()
        .find(|arg| arg.field == FieldId::Path)
        .unwrap();
    assert_eq!(add_path.spelling, "--path");
    assert!(add_path.repeat);
}

#[test]
fn read_only_run_meaning_send_verb_and_mode_effects_are_factual() {
    let run = OperationId::RunGet.spec();
    assert_eq!(run.effect, Effect::Inspect);
    assert_eq!(
        OperationId::RunGet.enter_verb(run.effect),
        shellboy_tui::key_hints::EnterVerb::Display
    );
    for id in OperationId::ALL {
        let verb = id.enter_verb(id.spec().effect);
        assert_eq!(
            verb == shellboy_tui::key_hints::EnterVerb::Send,
            *id == OperationId::MessageSend
        );
        assert!(
            !crate::shared::operations::enter_text(verb)
                .fallback
                .is_empty()
                && !id.spec().effect.text().fallback.is_empty()
        );
    }
    for mode in [CompactMode::Deferred, CompactMode::Summary] {
        assert_eq!(compact_effect(mode), Effect::RuntimeControl);
    }
    for mode in [
        CompactMode::Maximal,
        CompactMode::Spill,
        CompactMode::Trim,
        CompactMode::Omit,
        CompactMode::Restore,
    ] {
        assert_eq!(compact_effect(mode), Effect::SavedMutation);
    }
    assert_eq!(rag_index_effect(true), Effect::Inspect);
    assert_eq!(rag_index_effect(false), Effect::RuntimeControl);
    for term in [Term::Run, Term::Turn, Term::Message, Term::Execution] {
        let text = term.text();
        assert_eq!(text.key, TextKey::Term(term));
        assert!(text.fallback.ends_with('。'));
    }
}

#[test]
fn runtime_cli_flags_and_mutual_exclusions_are_not_lost_in_form_metadata() {
    for (args, id, field) in [
        (
            vec!["history", "read", "--node", "node", "--end-message-only"],
            OperationId::HistoryRead,
            FieldId::EndMessageOnly,
        ),
        (
            vec!["index", "rebuild", "--dimensions", "128"],
            OperationId::IndexRebuild,
            FieldId::Dimensions,
        ),
        (
            vec!["message", "cancel", "--message", "a", "--message", "b"],
            OperationId::MessageCancel,
            FieldId::Messages,
        ),
        (
            vec!["message", "send", "--deliver", "complete", "--text", "next"],
            OperationId::MessageSend,
            FieldId::Deliver,
        ),
        (
            vec!["exec", "--schema", "contract.json", "--thread", "t", "work"],
            OperationId::Exec,
            FieldId::Schema,
        ),
    ] {
        Cli::try_parse_from(std::iter::once("shellboy").chain(args)).unwrap();
        assert!(id.spec().field(field).is_some());
    }
    for args in [
        vec![
            "exec", "--schema", "s", "--thread", "t", "--model", "m", "work",
        ],
        vec!["message", "send", "--text", "x", "--text-stdin"],
        vec![
            "rag",
            "source",
            "add",
            "p",
            "--name",
            "n",
            "--exclude",
            "*.tmp",
            "--clear-excludes",
        ],
        vec!["usage", "get", "--run", "r", "--include-children"],
    ] {
        assert!(Cli::try_parse_from(std::iter::once("shellboy").chain(args)).is_err());
    }
    assert_eq!(
        OperationId::Exec.request_id_policy(),
        RequestIdPolicy::ComposedUnavailable
    );
    assert_eq!(
        OperationId::DocsGet.request_id_policy(),
        RequestIdPolicy::StandaloneUnavailable
    );
    assert_eq!(
        OperationId::ThreadGet.request_id_policy(),
        RequestIdPolicy::OwnerOperation
    );
}

#[test]
fn origins_describe_real_context_and_keep_cli_and_tui_defaults_distinct() {
    assert_eq!(
        OperationId::ThreadList
            .spec()
            .field(FieldId::Limit)
            .unwrap()
            .cli_default,
        Some("50")
    );
    assert_eq!(
        OperationId::ThreadList
            .spec()
            .field(FieldId::Limit)
            .unwrap()
            .tui_default,
        Some("20")
    );
    assert_eq!(
        OperationId::Status
            .spec()
            .field(FieldId::Limit)
            .unwrap()
            .tui_default,
        Some("50")
    );
    assert_eq!(
        OperationId::ThreadCreate
            .spec()
            .field(FieldId::Cwd)
            .unwrap()
            .default_origin,
        DefaultOrigin::ParentOrOwnerDefaults
    );
    assert_eq!(
        OperationId::Exec
            .spec()
            .field(FieldId::Cwd)
            .unwrap()
            .default_origin,
        DefaultOrigin::ProcessCwd
    );
    assert_eq!(
        OperationId::ShellRead
            .spec()
            .field(FieldId::Encoding)
            .unwrap()
            .default_origin,
        DefaultOrigin::SavedShellEncoding
    );
    assert_eq!(
        OperationId::HistorySearch
            .spec()
            .field(FieldId::Thread)
            .unwrap()
            .default_origin,
        DefaultOrigin::None
    );
    assert_eq!(
        OperationId::ThreadDelete.spec().confirmation,
        Confirmation::ThreadDeletePreview
    );
    assert_eq!(
        OperationId::IndexRebuild.spec().confirmation,
        Confirmation::IndexCostPreview
    );
    assert_eq!(
        OperationId::HistoryRead.spec().confirmation,
        Confirmation::None
    );
}

#[test]
fn globals_and_every_typed_field_have_complete_reachable_help_and_choices() {
    let mut spellings = BTreeSet::new();
    for argument in GLOBAL_ARGUMENTS
        .iter()
        .chain(std::iter::once(&RAG_DB_ARGUMENT))
    {
        assert!(argument.spelling.starts_with("--"));
        assert!(spellings.insert(argument.spelling));
        assert!(!argument.label.trim().is_empty());
        assert!(
            argument.meaning.ends_with('。'),
            "complete meaning for {}",
            argument.spelling
        );
    }
    assert_eq!(RAG_DB_ARGUMENT.spelling, "--db");
    assert!(RAG_DB_ARGUMENT.meaning.contains("DATA_DIR/rag.db"));
    let mut used = BTreeSet::new();
    for spec in SPECS {
        assert_eq!(
            spec.fields.iter().copied().collect::<BTreeSet<_>>().len(),
            spec.fields.len()
        );
        for &id in spec.fields {
            used.insert(id);
            let field = spec.field(id).unwrap();
            assert_eq!(field.field.id, id);
            assert!(field.field.help.ends_with('。'));
            if field.field.kind == FieldType::Choice {
                assert!(
                    !field.choices.is_empty(),
                    "{:?} {id:?} must expose its actual choices",
                    spec.id
                );
                assert_eq!(
                    field.choices.iter().collect::<BTreeSet<_>>().len(),
                    field.choices.len()
                );
            }
        }
    }
    assert_eq!(
        used,
        FIELD_SPECS
            .iter()
            .map(|field| field.id)
            .collect::<BTreeSet<_>>(),
        "no orphan field-help scaffolding"
    );
    assert_eq!(
        OperationId::Compact
            .spec()
            .field(FieldId::CompactAction)
            .unwrap()
            .choices,
        [
            "deferred", "maximal", "spill", "summary", "trim", "omit", "restore"
        ]
    );
    assert_eq!(
        OperationId::RagIndex
            .spec()
            .field(FieldId::SearchMode)
            .unwrap()
            .choices,
        ["keyword", "semantic"]
    );
    assert_eq!(
        OperationId::RagSearch
            .spec()
            .field(FieldId::SearchMode)
            .unwrap()
            .choices,
        ["keyword", "semantic", "hybrid"]
    );
}

#[test]
fn list_effect_markers_distinguish_changes_and_controls_before_opening_forms() {
    for (effect, expected) in [
        (Effect::Inspect, ""),
        (Effect::SavedMutation, "[変更] "),
        (Effect::RuntimeControl, "[制御] "),
    ] {
        let text = effect.list_marker();
        assert_eq!(text.key, TextKey::EffectMarker(effect));
        assert_eq!(text.fallback, expected);
    }
    assert_eq!(OperationId::CompactList.spec().effect, Effect::Inspect);
    assert_eq!(OperationId::ShellList.spec().effect, Effect::Inspect);
    assert_eq!(OperationId::Compact.spec().effect, Effect::RuntimeControl);
}

#[test]
fn executable_compact_parent_and_new_saved_read_flags_are_reachable() {
    for args in [
        vec!["compact"],
        vec![
            "compact",
            "list",
            "--thread",
            "t",
            "--since",
            "2026-10-30T00:00:00Z",
            "--until",
            "2026-10-31T00:00:00Z",
        ],
        vec![
            "shell",
            "list",
            "--thread",
            "t",
            "--command-contains",
            "printf",
            "--exit-code",
            "-1",
        ],
        vec!["status", "--memory"],
        vec![
            "usage",
            "get",
            "--since",
            "2026-10-30T00:00:00Z",
            "--until",
            "2026-10-31T00:00:00Z",
        ],
        vec![
            "wait",
            "--conditions-json",
            "[]",
            "--settlement-cursor",
            "opaque-cursor",
        ],
    ] {
        Cli::try_parse_from(std::iter::once("shellboy").chain(args)).unwrap();
    }
    assert!(Cli::try_parse_from(["shellboy", "status", "--memory", "--thread", "t"]).is_err());
    assert!(
        CLI_BINDINGS
            .iter()
            .any(|binding| binding.path == ["compact"])
    );
    assert!(
        CLI_BINDINGS
            .iter()
            .any(|binding| binding.path == ["compact", "list"])
    );
}

#[test]
fn headless_shutdown_has_no_tui_form_and_keeps_core_admission_boundary() {
    let command = crate::protocol::Command::OwnerShutdown(crate::protocol::OwnerShutdownArgs {
        instance_id: "current-owner".into(),
    });
    assert_eq!(OperationId::from_owner_command(&command), None);
}
