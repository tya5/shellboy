use super::*;
use crate::shared::operations::CompactMode;

impl Form {
    pub(super) fn effect(&self) -> Effect {
        if self.operation == OpKind::RagIndex {
            return crate::shared::operations::rag_index_effect(
                self.boolean("dry_run").unwrap_or(false),
            );
        }
        if self.operation != OpKind::Compact {
            return operation_for(self.operation).spec().effect;
        }
        let mode = match self.value("action").unwrap_or("deferred") {
            "maximal" => CompactMode::Maximal,
            "spill" => CompactMode::Spill,
            "summary" => CompactMode::Summary,
            "trim" => CompactMode::Trim,
            "omit" => CompactMode::Omit,
            "restore" => CompactMode::Restore,
            _ => CompactMode::Deferred,
        };
        crate::shared::operations::compact_effect(mode)
    }
    pub(super) fn metadata_id(&self, name: &str) -> Option<FieldId> {
        Some(match name {
            "thread" => FieldId::Thread,
            "run" if self.operation == OpKind::ThreadRewind => FieldId::RecoveryRun,
            "run" => FieldId::Run,
            "turn" => FieldId::Turn,
            "attempt" => FieldId::Attempt,
            "node" => FieldId::Node,
            "before" => FieldId::Before,
            "ordinal" => FieldId::Ordinal,
            "expect_node" => FieldId::ExpectNode,
            "items_before" => FieldId::ItemsBefore,
            "items_after" => FieldId::ItemsAfter,
            "parent" => FieldId::Parent,
            "message" => FieldId::Message,
            "messages" => FieldId::Messages,
            "operation" => FieldId::Operation,
            "execution" => FieldId::Execution,
            "query" => FieldId::Query,
            "group_by" => FieldId::GroupBy,
            "timezone" => FieldId::Timezone,
            "limit" if self.operation == OpKind::UsageGet => FieldId::GroupLimit,
            "cursor" => FieldId::Cursor,
            "limit"
                if matches!(
                    self.operation,
                    OpKind::HistoryRead | OpKind::ShellRead | OpKind::DocsGet | OpKind::RagGet
                ) =>
            {
                FieldId::LimitBytes
            }
            "limit" => FieldId::Limit,
            "since" => FieldId::Since,
            "until" => FieldId::Until,
            "settlement_cursor" => FieldId::SettlementCursor,
            "memory" => FieldId::Memory,
            "command_contains" => FieldId::CommandContains,
            "exit_code" => FieldId::ExitCode,
            "state" if self.operation == OpKind::Status => FieldId::States,
            "state" => FieldId::State,
            "all" => FieldId::All,
            "children" => FieldId::IncludeChildren,
            "agents" => FieldId::Agents,
            "cwd" => FieldId::Cwd,
            "connection" => FieldId::Connection,
            "model" => FieldId::Model,
            "effort" => FieldId::Effort,
            "auto_compact_at" => FieldId::AutoCompactAt,
            "auto_compact_target_percent" => FieldId::AutoCompactTargetPercent,
            "summary_max_chars" => FieldId::SummaryMaxChars,
            "spill" => FieldId::SpillPolicy,
            "max_tokens" => FieldId::MaxTokens,
            "title" | "title_mode" => FieldId::Title,
            "descendants" => FieldId::Descendants,
            "archived" => FieldId::Archived,
            "order" => FieldId::ThreadListOrder,
            "awaiting" => FieldId::Awaiting,
            "tags" => FieldId::Tags,
            "add_tags" => FieldId::AddTags,
            "remove_tags" => FieldId::RemoveTags,
            "sender_label" => FieldId::SenderLabel,
            "deliver" => FieldId::Deliver,
            "resume_recovery" => FieldId::ResumeRecovery,
            "max_model_requests" => FieldId::MaxModelRequests,
            "text" => FieldId::Text,
            "condition" | "target" => FieldId::Conditions,
            "settled_states" => FieldId::SettlementStates,
            "timeout" => FieldId::Timeout,
            "excerpt_chars" => FieldId::ExcerptChars,
            "end_message_only" => FieldId::EndMessageOnly,
            "parts" => FieldId::Parts,
            "display" => FieldId::Display,
            "offset" => FieldId::DisplayOffset,
            "from_end" => FieldId::DisplayFromEnd,
            "encoding" => FieldId::Encoding,
            "relation" => FieldId::Relation,
            "kinds" => FieldId::Kinds,
            "exclude_kinds" => FieldId::ExcludeKinds,
            "from" => FieldId::From,
            "to" => FieldId::To,
            "path" => FieldId::Path,
            "kind" => FieldId::AttachmentKind,
            "attachment" => FieldId::Attachment,
            "action" => FieldId::CompactAction,
            "from_node" => FieldId::FromNode,
            "to_node" => FieldId::ToNode,
            "max_chars" => FieldId::SummaryMaxChars,
            "scope" => FieldId::IndexScope,
            "space" => FieldId::Space,
            "threads" => FieldId::Threads,
            "sources" => FieldId::Sources,
            "index_kinds" => FieldId::IndexKinds,
            "dimensions" => FieldId::Dimensions,
            "category" => FieldId::Category,
            "schema" => FieldId::Schema,
            "max_repairs" => FieldId::MaxRepairs,
            "exec_result" => FieldId::ExecResult,
            "doc_parent" => FieldId::DocParent,
            "doc_sources" => FieldId::DocSources,
            "document" => FieldId::Document,
            "section" => FieldId::Section,
            "source" => FieldId::Source,
            "source_name" => FieldId::SourceName,
            "excludes" => FieldId::Excludes,
            "clear_excludes" => FieldId::ClearExcludes,
            "portable" => FieldId::RagPortable,
            "dry_run" => FieldId::DryRun,
            "cancel" => FieldId::ShrinkCancel,
            "revert" => FieldId::ShrinkRevert,
            "exclude_node" => FieldId::ExcludeNode,
            "search_mode" => FieldId::SearchMode,
            "ingest_kind" => FieldId::IngestKind,
            "source_file" => FieldId::SourceFile,
            "text_file" | "input_mode" => FieldId::TextFile,
            "metadata_file" => FieldId::MetadataFile,
            "rag_scopes" => FieldId::RagScopes,
            "rag_shared" => FieldId::RagShared,
            "reference" => FieldId::Reference,
            _ => return None,
        })
    }
    pub(super) fn selected_metadata(&self) -> Option<crate::shared::operations::OperationField> {
        let field = self.fields.get(self.selected)?;
        operation_for(self.operation)
            .spec()
            .field(self.metadata_id(field.name)?)
    }
    pub(super) fn new(operation: OpKind, c: &Context) -> Self {
        use Kind::*;
        let f = |name, label, value, kind| Field::new(name, label, value, kind);
        let thread = || f("thread", "会話ID", c.thread.clone(), Text);
        let node = || f("node", "node ID", c.node.clone(), Text);
        let run = || f("run", "作業ID", c.run.clone(), Text);
        let execution = || f("execution", "execution ID", c.execution.clone(), Text);
        let optional_thread = thread;
        let list = || {
            vec![
                f("limit", "件数", MANAGEMENT_LIST_LIMIT.to_string(), Number),
                f("cursor", "続きcursor（空=先頭）", String::new(), Text),
            ]
        };
        let index_fields = |operation: OpKind| {
            let mut fields = vec![
                f(
                    "scope",
                    "対象（空=未指定）",
                    if operation == OpKind::IndexStatus {
                        String::new()
                    } else {
                        "threads".into()
                    },
                    Choice(INDEX_SCOPE_CHOICES),
                ),
                f("space", "索引領域ID（空=現在）", String::new(), Text),
                f("threads", "会話ID（空白区切り）", c.thread.clone(), Text),
                f("sources", "出典node ID（空白区切り）", String::new(), Text),
                f(
                    "index_kinds",
                    "追加する種類（空白区切り・空=設定どおり）",
                    String::new(),
                    Text,
                ),
            ];
            // Retry resumes already-authorized work and status counts jobs; neither takes kinds.
            if matches!(operation, OpKind::IndexRetry | OpKind::IndexStatus) {
                fields.retain(|field| field.name != "index_kinds");
            }
            fields
        };
        let (fields, build): (Vec<Field>, BuildCommand) = match operation {
            OpKind::Exec
            | OpKind::ConfigInit
            | OpKind::ConfigCheck
            | OpKind::DocsList
            | OpKind::DocsGet
            | OpKind::DocsSearch
            | OpKind::RagInit
            | OpKind::RagSourceAdd
            | OpKind::RagSourceList
            | OpKind::RagSourceRemove
            | OpKind::RagIndex
            | OpKind::RagIngest
            | OpKind::RagStatus
            | OpKind::RagInspect
            | OpKind::RagSearch
            | OpKind::RagGet => return standalone_builders::new(operation, c),
            OpKind::ThreadList => (
                {
                    let mut v = list();
                    v.push(f("query", "絞込み", String::new(), Text));
                    v.push(f(
                        "awaiting",
                        OperationId::ThreadList
                            .spec()
                            .field(FieldId::Awaiting)
                            .expect("Thread list Awaiting field metadata")
                            .field
                            .label,
                        String::new(),
                        Choice(&["", "human"]),
                    ));
                    v.push(f(
                        "order",
                        "並び順",
                        "created".into(),
                        Choice(&["created", "updated"]),
                    ));
                    v.push(f(
                        "archived",
                        "アーカイブ済み（空=隠す）",
                        String::new(),
                        Choice(&["", "include", "only"]),
                    ));
                    v.push(f(
                        "tags",
                        "タグ（コンマ区切り・すべてを持つ）",
                        String::new(),
                        Text,
                    ));
                    v.push(f("cwd", "作業場所（空=絞らない）", String::new(), Text));
                    v
                },
                |form, cwd| {
                    Ok(Command::ThreadList(ThreadListArgs {
                        parent: None,
                        root: None,
                        include_descendant_count: false,
                        include_activity: false,
                        include_availability: false,
                        thread_ids: None,
                        state: None,
                        order: if form.optional("order")?.as_deref() == Some("updated") {
                            crate::protocol::ThreadListOrder::Updated
                        } else {
                            crate::protocol::ThreadListOrder::default()
                        },
                        limit: form.number("limit")?,
                        cursor: form.optional("cursor")?,
                        query: form.optional("query")?,
                        awaiting: form.optional("awaiting")?,
                        archived: form
                            .optional("archived")?
                            .and_then(|value| ArchivedFilter::parse(&value))
                            .unwrap_or_default(),
                        tags: comma_list(form, "tags")?,
                        cwd: form.path("cwd", cwd)?,
                    }))
                },
            ),
            OpKind::ShellList => (
                vec![
                    thread(),
                    f("since", "開始日時", String::new(), Text),
                    f("until", "終了日時（未満）", String::new(), Text),
                    f("command_contains", "コマンドを含む", String::new(), Text),
                    f("state", "状態", String::new(), Text),
                    f("exit_code", "終了コード", String::new(), Number),
                    f("limit", "件数", "50".into(), Number),
                    f("cursor", "続きcursor", String::new(), Text),
                ],
                |form, _| {
                    Ok(Command::ShellList(ShellListArgs {
                        execution_ids: None,
                        active_run_ids: None,
                        thread_id: form.optional("thread")?,
                        since: form.optional("since")?,
                        until: form.optional("until")?,
                        command_contains: form.optional("command_contains")?,
                        state: form.optional("state")?,
                        exit_code: form.optional_number("exit_code")?,
                        limit: form.number("limit")?,
                        cursor: form.optional("cursor")?,
                    }))
                },
            ),
            OpKind::CompactList => (
                vec![
                    thread(),
                    f("since", "開始日時", String::new(), Text),
                    f("until", "終了日時（未満）", String::new(), Text),
                    f("limit", "件数", "50".into(), Number),
                ],
                |form, _| {
                    Ok(Command::CompactList(CompactListArgs {
                        thread_id: form.optional("thread")?,
                        since: form.optional("since")?,
                        until: form.optional("until")?,
                        limit: form.number("limit")?,
                    }))
                },
            ),
            OpKind::ThreadGet => (vec![thread()], |form, _cwd| {
                Ok(Command::ThreadGet(crate::protocol::ThreadGetArgs {
                    thread_id: form.thread_target()?.thread_id,
                    display: false,
                }))
            }),
            OpKind::ThreadBranches => (
                vec![
                    thread(),
                    f("limit", "件数", DEFAULT_LIST_LIMIT.to_string(), Number),
                    f("cursor", "続きcursor（空=先頭）", String::new(), Text),
                ],
                |form, _cwd| {
                    Ok(Command::ThreadBranches(ThreadBranchesArgs {
                        thread_id: Some(form.owned("thread")?),
                        limit: form.number("limit")?,
                        cursor: form.optional("cursor")?,
                    }))
                },
            ),
            OpKind::UsageGet => (
                vec![
                    thread(),
                    f(
                        "attempt",
                        "モデル試行ID（他の指定は空に）",
                        String::new(),
                        Text,
                    ),
                    f("since", "開始日時", String::new(), Text),
                    f("until", "終了日時（未満）", String::new(), Text),
                    f("run", "作業ID（指定時は会話を空に）", String::new(), Text),
                    f(
                        "turn",
                        "応答処理ID（指定時は会話を空に）",
                        String::new(),
                        Text,
                    ),
                    f("children", "子会話を含む", "false".into(), Boolean),
                    f(
                        "group_by",
                        "内訳（空=合計）",
                        String::new(),
                        Choice(&["", "hour", "day", "thread"]),
                    ),
                    f("timezone", "時間帯（内訳指定時）", String::new(), Text),
                    f("limit", "区切り上限（内訳指定時）", String::new(), Number),
                    f("cursor", "続きcursor（同じ内訳）", String::new(), Text),
                ],
                |form, _cwd| {
                    Ok(Command::UsageGet(UsageGetArgs {
                        attempt_id: form.optional("attempt")?.map(String::into_boxed_str),
                        since: form.optional("since")?.map(String::into_boxed_str),
                        since_node_id: None,
                        until: form.optional("until")?,
                        thread_id: form.thread_target()?.thread_id.map(String::into_boxed_str),
                        run_id: form.optional("run")?,
                        turn_id: form.optional("turn")?,
                        include_children: form.boolean("children")?,
                        group_by: form.optional("group_by")?.map(String::into_boxed_str),
                        timezone: form.optional("timezone")?.map(String::into_boxed_str),
                        limit: form.optional_number("limit")?,
                        cursor: form.optional("cursor")?.map(String::into_boxed_str),
                    }))
                },
            ),
            OpKind::ThreadCreate => (
                vec![
                    f("cwd", "作業場所（空=継承/既定）", String::new(), Text),
                    f("agents", "AGENTS参照（空=継承/既定）", String::new(), Text),
                    f("connection", "接続（空=継承）", String::new(), Text),
                    f("model", "モデル（空=継承）", String::new(), Text),
                    f("effort", "推論強度（none=解除）", String::new(), Text),
                    f("parent", "親会話（空=独立）", String::new(), Text),
                ],
                |form, cwd| {
                    Ok(Command::ThreadCreate(ThreadCreateArgs {
                        agents: form.optional("agents")?,
                        cwd: form.target_path("cwd", cwd)?,
                        connection: form.optional("connection")?,
                        model: form.optional("model")?,
                        effort: form.effort()?,
                        parent_thread_id: form.optional("parent")?,
                    }))
                },
            ),
            OpKind::ThreadFork => (
                vec![
                    thread(),
                    node(),
                    f("cwd", "作業場所（空=継承）", String::new(), Text),
                    f("agents", "AGENTS参照（空=継承）", String::new(), Text),
                ],
                |form, cwd| {
                    Ok(Command::ThreadFork(ThreadForkArgs {
                        agents: form.optional("agents")?,
                        thread_id: form.owned("thread")?,
                        node_id: form.owned("node")?,
                        cwd: form.target_path("cwd", cwd)?,
                    }))
                },
            ),
            OpKind::ThreadPrune => (
                vec![
                    thread(),
                    f(
                        "before",
                        "この履歴ノードより前（選択パス上）",
                        c.node.clone(),
                        Text,
                    ),
                    f("dry_run", "実行対象だけを確認", "true".into(), Boolean),
                ],
                |form, _cwd| {
                    Ok(Command::ThreadPrune(ThreadPruneArgs {
                        thread_id: Some(form.owned("thread")?),
                        before_node_id: form.owned("before")?,
                        dry_run: form.boolean("dry_run")?,
                    }))
                },
            ),
            OpKind::ThreadRewind => (
                vec![
                    thread(),
                    node(),
                    f(
                        "exclude_node",
                        "このノードを含めず直前で止める",
                        "false".into(),
                        Boolean,
                    ),
                    f("dry_run", "実行対象だけを確認", "false".into(), Boolean),
                    f(
                        "run",
                        "復旧停止対象Run（任意・明示のみ）",
                        String::new(),
                        Text,
                    ),
                ],
                |form, _cwd| {
                    Ok(Command::ThreadRewind(ThreadRewindArgs {
                        thread_id: Some(form.owned("thread")?),
                        node_id: form.owned("node")?,
                        exclude_node: form.boolean("exclude_node")?,
                        dry_run: form.boolean("dry_run")?,
                        recovery_run_id: form.optional("run")?,
                    }))
                },
            ),
            OpKind::ThreadArchive | OpKind::ThreadUnarchive => (
                vec![
                    thread(),
                    f("descendants", "子孫も対象", "false".into(), Boolean),
                ],
                |form, _cwd| {
                    let args = ThreadArchiveArgs {
                        thread_ids: vec![form.owned("thread")?],
                        descendants: form.boolean("descendants")?,
                    };
                    Ok(if form.operation == OpKind::ThreadArchive {
                        Command::ThreadArchive(args)
                    } else {
                        Command::ThreadUnarchive(args)
                    })
                },
            ),
            OpKind::ThreadTag => (
                vec![
                    thread(),
                    f(
                        "add_tags",
                        "付けるタグ（コンマ区切り）",
                        String::new(),
                        Text,
                    ),
                    f(
                        "remove_tags",
                        "外すタグ（コンマ区切り）",
                        String::new(),
                        Text,
                    ),
                ],
                |form, _cwd| {
                    Ok(Command::ThreadTag(ThreadTagArgs {
                        thread_ids: vec![form.owned("thread")?],
                        add: comma_list(form, "add_tags")?,
                        remove: comma_list(form, "remove_tags")?,
                    }))
                },
            ),
            OpKind::ThreadTags => (list(), |form, _cwd| {
                Ok(Command::ThreadTags(ThreadTagsArgs {
                    limit: form.number("limit")?,
                    cursor: form.optional("cursor")?,
                }))
            }),
            OpKind::ThreadCwds => (list(), |form, _cwd| {
                Ok(Command::ThreadCwds(ThreadCwdsArgs {
                    limit: form.number("limit")?,
                    cursor: form.optional("cursor")?,
                }))
            }),
            OpKind::ThreadDelete => (
                vec![
                    thread(),
                    f("descendants", "子孫も対象", "false".into(), Boolean),
                ],
                |form, _cwd| {
                    Ok(Command::ThreadDelete(ThreadDeleteArgs {
                        preview_marker: None,
                        thread_id: form.owned("thread")?,
                        descendants: form.boolean("descendants")?,
                    }))
                },
            ),
            OpKind::ThreadSet => (
                vec![
                    thread(),
                    f(
                        "title_mode",
                        "タイトル操作",
                        "keep".into(),
                        Choice(&["keep", "set", "auto"]),
                    ),
                    f("title", "タイトル（set時）", String::new(), Text),
                    f("cwd", "新cwd（空=変更なし）", String::new(), Text),
                    f("agents", "AGENTS参照（空=変更なし）", String::new(), Text),
                    f("connection", "接続（空=変更なし）", String::new(), Text),
                    f("model", "モデル（空=変更なし）", String::new(), Text),
                    f(
                        "effort",
                        "effort（空=変更なし/none=解除）",
                        String::new(),
                        Text,
                    ),
                    f(
                        "auto_compact_at",
                        "自動要約の閾値（空=変更なし/0=停止/none=接続の値へ）",
                        String::new(),
                        Text,
                    ),
                    f(
                        "auto_compact_target_percent",
                        "Target percent (empty=no change/none=inherit)",
                        String::new(),
                        Text,
                    ),
                    f(
                        "summary_max_chars",
                        "Summary output characters (empty=no change/none=inherit)",
                        String::new(),
                        Text,
                    ),
                    f(
                        "max_tokens",
                        "出力上限（空=変更なし/none=接続の値へ）",
                        String::new(),
                        Text,
                    ),
                    f(
                        "parent",
                        "親会話（空=変更なし/none=親なし）",
                        String::new(),
                        Text,
                    ),
                ],
                |form, cwd| {
                    Ok(Command::ThreadSet(Box::new(ThreadSetArgs {
                        agents: form.optional("agents")?,
                        title: match form.value("title_mode")? {
                            "set" => Some(form.owned("title")?),
                            "auto" => Some(String::new()),
                            "keep" => None,
                            _ => {
                                return Err(local!(
                                    form.language,
                                    "タイトル操作を選択してください",
                                    "Select a title action"
                                )
                                .into());
                            }
                        },
                        thread_id: form.optional("thread")?,
                        cwd: form.target_path("cwd", cwd)?,
                        connection: form.optional("connection")?,
                        model: form.optional("model")?,
                        effort: form.effort()?,
                        auto_compact_at: form.clearable("auto_compact_at")?,
                        auto_compact_target_percent: form
                            .clearable("auto_compact_target_percent")?,
                        summary_max_chars: form.clearable("summary_max_chars")?,
                        max_tokens: form.clearable("max_tokens")?,
                        spill: None,
                        parent_thread_id: form.clearable("parent")?,
                    })))
                },
            ),
            OpKind::MessageSend => (
                vec![
                    thread(),
                    f("resume_recovery", "回復待ちを解除", "false".into(), Boolean),
                    f(
                        "max_model_requests",
                        "Model request ceiling",
                        String::new(),
                        Number,
                    ),
                    f("text", "依頼本文（Ctrl+J改行）", String::new(), Multiline),
                    f(
                        "sender_label",
                        "送信者の表示名（任意）",
                        String::new(),
                        Text,
                    ),
                    f(
                        "deliver",
                        "届けるとき（空=次の区切り）",
                        String::new(),
                        Choice(&["", "complete"]),
                    ),
                ],
                |form, _cwd| {
                    Ok(Command::MessageSend(MessageSendArgs {
                        max_model_requests: form.optional_number("max_model_requests")?,
                        human: false,
                        resume_recovery: form.boolean("resume_recovery")?,
                        sender_label: form.optional("sender_label")?,
                        deliver: form
                            .optional("deliver")?
                            .and_then(|value| Deliver::parse(&value))
                            .unwrap_or_default(),
                        thread_id: form.optional("thread")?,
                        text: form.owned("text")?,
                    }))
                },
            ),
            OpKind::MessageReply => (
                vec![
                    f("message", "message ID", c.message.clone(), Text),
                    f("text", "Reply", String::new(), Multiline),
                    f("sender_label", "Sender label", String::new(), Text),
                ],
                |form, _cwd| {
                    Ok(Command::MessageReply(MessageReplyArgs {
                        message_id: form.owned("message")?,
                        text: form.owned("text")?,
                        sender_label: form.optional("sender_label")?,
                    }))
                },
            ),
            OpKind::MessageGet => (
                vec![f("message", "message ID", c.message.clone(), Text)],
                |form, _cwd| {
                    Ok(Command::MessageGet(MessageTarget {
                        source_thread_id: None,
                        message_id: form.owned("message")?,
                    }))
                },
            ),
            OpKind::MessageCancel => (
                vec![f(
                    "messages",
                    "取消する入力ID（空白区切り）",
                    String::new(),
                    Text,
                )],
                |form, _| {
                    Ok(Command::MessageCancel(MessageCancelArgs {
                        message_ids: form
                            .value("messages")?
                            .split_whitespace()
                            .map(str::to_owned)
                            .collect(),
                    }))
                },
            ),
            OpKind::OperationGet => (
                vec![f("operation", "operation ID", c.operation.clone(), Text)],
                |form, _cwd| {
                    Ok(Command::OperationGet(OperationTarget {
                        operation_id: form.owned("operation")?,
                    }))
                },
            ),
            OpKind::RunGet => (vec![run()], |form, _cwd| {
                Ok(Command::RunGet(form.run_target()?))
            }),
            OpKind::RunRetry => (
                { vec![f("run", "現在の作業ID", c.current_run.clone(), Text)] },
                |form, _cwd| {
                    Ok(Command::RunRetry(crate::protocol::RunRetryArgs::exact(
                        form.run_target()?.run_id,
                    )))
                },
            ),
            OpKind::RunStop => (
                { vec![f("run", "現在の作業ID", c.current_run.clone(), Text)] },
                |form, _cwd| {
                    Ok(Command::RunStop(crate::protocol::RunStopTarget::exact(
                        form.run_target()?.run_id,
                    )))
                },
            ),
            OpKind::TurnGet => (
                vec![f("turn", "応答処理ID", c.turn.clone(), Text)],
                |form, _cwd| {
                    Ok(Command::TurnGet(TurnTarget {
                        turn_id: form.owned("turn")?,
                    }))
                },
            ),
            OpKind::Wait => (
                vec![
                    f(
                        "condition",
                        "観測する条件",
                        "turn_completed".into(),
                        Choice(&[
                            "turn_completed",
                            "run_ended",
                            "shell_ended",
                            "shell_output",
                            "thread_settled",
                        ]),
                    ),
                    f("target", "対象ID", c.turn.clone(), Text),
                    f("cursor", "出力観測の開始cursor", String::new(), Text),
                    f(
                        "settlement_cursor",
                        "前回waitのsettlement_cursor",
                        String::new(),
                        Text,
                    ),
                    f(
                        "settled_states",
                        "会話の観測状態（空白区切り）",
                        crate::shared::operations::DEFAULT_SETTLEMENT_STATES.into(),
                        Text,
                    ),
                    f(
                        "timeout",
                        "観測の待機上限 ms",
                        DEFAULT_WAIT_TIMEOUT_MS.to_string(),
                        Number,
                    ),
                ],
                |form, _cwd| {
                    Ok({
                        let mut conditions = form.conditions.to_vec();
                        if !form.value("target")?.is_empty() {
                            if conditions.len() >= 64 {
                                return Err(local!(
                                    form.language,
                                    "待機条件は最大64件です",
                                    "At most 64 wait conditions are allowed"
                                )
                                .into());
                            }
                            conditions.push(form.condition()?);
                        }
                        Command::Wait(WaitArgs {
                            conditions,
                            timeout_ms: form.number("timeout")?,
                            settlement_cursor: form.optional("settlement_cursor")?,
                        })
                    })
                },
            ),
            OpKind::HistoryList => (
                {
                    let mut v = vec![thread()];
                    v.extend(list());
                    v.extend([
                        f("run", "作業（空=全体）", String::new(), Text),
                        f("since", "開始日時（RFC3339）", String::new(), Text),
                        f("state", "状態（空=全体）", String::new(), Text),
                        f(
                            "excerpt_chars",
                            "抜粋文字数（0=省略）",
                            "512".into(),
                            Number,
                        ),
                    ]);
                    v
                },
                |form, _cwd| {
                    Ok(Command::HistoryList(HistoryListArgs {
                        excerpt_chars: form.number("excerpt_chars")?,
                        thread_id: form.owned("thread")?,
                        limit: form.number("limit")?,
                        cursor: form.optional("cursor")?,
                        run_id: form.optional("run")?,
                        since: form.optional("since")?,
                        shell_state: form.optional("state")?,
                    }))
                },
            ),
            OpKind::HistoryRead => (
                vec![
                    node(),
                    f(
                        "end_message_only",
                        "終了メッセージのみ",
                        "false".into(),
                        Boolean,
                    ),
                    f("parts", "要約partの一覧", "false".into(), Boolean),
                    f("display", "表示ソースの末尾", "false".into(), Boolean),
                    f("offset", "表示ソースの位置", String::new(), Number),
                    f(
                        "from_end",
                        "表示ソースの末尾からの位置",
                        String::new(),
                        Number,
                    ),
                    f("limit", "取得byte数", "65536".into(), Number),
                    f("cursor", "続きcursor", String::new(), Text),
                    f("encoding", "encoding", DEFAULT_ENCODING.into(), Text),
                ],
                |form, _cwd| {
                    let end_message_only = form.boolean("end_message_only")?;
                    let parts = form.boolean("parts")?;
                    let positions = [
                        form.boolean("display")?
                            .then_some(HistoryDisplayPosition::Tail),
                        form.optional_number("offset")?
                            .map(|offset| HistoryDisplayPosition::Absolute { offset }),
                        form.optional_number("from_end")?
                            .map(|offset| HistoryDisplayPosition::FromEnd { offset }),
                    ];
                    let mut selected = positions.into_iter().flatten();
                    let position = selected.next();
                    if selected.next().is_some()
                        || (position.is_some() && (end_message_only || parts))
                    {
                        return Err(local!(
                            form.language,
                            "表示ソースの末尾・位置・末尾からの位置は一つだけ選び、要約partや終了メッセージと併用しないでください",
                            "Choose only one of display source tail, offset or offset from end, without summary parts or end message only"
                        )
                        .into());
                    }
                    Ok(Command::HistoryRead(HistoryReadArgs {
                        excerpt_chars: None,
                        node_ids: None,
                        display: position.map(|position| HistoryDisplayRead {
                            position,
                            selection: None,
                        }),
                        end_message_only,
                        parts,
                        node_id: form.owned("node")?,
                        limit_bytes: form.number("limit")?,
                        cursor: form.optional("cursor")?,
                        encoding: form.owned("encoding")?,
                    }))
                },
            ),
            OpKind::HistorySearch => (
                vec![
                    f("query", "検索語", String::new(), Text),
                    f("limit", "件数", DEFAULT_SEARCH_LIMIT.to_string(), Number),
                    f("thread", "会話（空=全体）", String::new(), Text),
                    f("kinds", "種類（空白区切り）", String::new(), Text),
                    f(
                        "exclude_kinds",
                        "除外する種類（空白区切り）",
                        String::new(),
                        Text,
                    ),
                    f("from", "開始日時（RFC3339・含む）", String::new(), Text),
                    f("to", "終了日時（RFC3339・含まない）", String::new(), Text),
                ],
                |form, _cwd| {
                    Ok(Command::HistorySearch(HistorySearchArgs {
                        query: form.owned("query")?,
                        limit: form.number("limit")?,
                        thread_id: form.optional("thread")?,
                        kinds: form
                            .value("kinds")?
                            .split_whitespace()
                            .map(str::to_owned)
                            .collect(),
                        exclude_kinds: form
                            .value("exclude_kinds")?
                            .split_whitespace()
                            .map(str::to_owned)
                            .collect(),
                        from: form.optional("from")?,
                        to: form.optional("to")?,
                    }))
                },
            ),
            OpKind::ShellGet => (vec![execution()], |form, _cwd| {
                Ok(Command::ShellGet(form.execution_target()?))
            }),
            OpKind::ShellRead => (
                vec![
                    execution(),
                    f("cursor", "続きcursor", String::new(), Text),
                    f("encoding", "文字コード（空=保存値）", String::new(), Text),
                    f("limit", "取得byte数", "65536".into(), Number),
                ],
                |form, _cwd| {
                    Ok(Command::ShellRead(ShellReadArgs {
                        // Tail and stream ranges are CLI/wire opt-ins.
                        expected_owner: None,

                        tail: false,
                        segments: false,
                        execution_id: form.owned("execution")?,
                        cursor: form.optional("cursor")?,
                        encoding: form.optional("encoding")?,
                        limit_bytes: form.number("limit")?,
                    }))
                },
            ),
            OpKind::ShellStop => (vec![execution()], |form, _cwd| {
                Ok(Command::ShellStop(form.execution_target()?))
            }),
            OpKind::AttachmentAdd => (
                vec![
                    optional_thread(),
                    f(
                        "path",
                        "絶対パスまたは作業場所からの相対パス",
                        String::new(),
                        Text,
                    ),
                    f(
                        "kind",
                        "添付の種類",
                        "file".into(),
                        Choice(ATTACHMENT_CHOICES),
                    ),
                ],
                |form, cwd| {
                    Ok(Command::AttachmentAdd(AttachmentAddArgs {
                        thread_id: form.optional("thread")?,
                        paths: vec![form.path("path", cwd)?.unwrap_or_default()],
                        kind: AttachmentKind::parse(form.value("kind")?).ok_or(local!(
                            form.language,
                            "添付kindを選択してください",
                            "Select an attachment kind"
                        ))?,
                    }))
                },
            ),
            OpKind::AttachmentList => (vec![thread()], |form, _cwd| {
                Ok(Command::AttachmentList(
                    crate::protocol::AttachmentListArgs {
                        attachment_ids: None,
                        thread_id: form.thread_target()?.thread_id,
                        limit: crate::protocol::DEFAULT_LIST_LIMIT,
                        cursor: None,
                    },
                ))
            }),
            OpKind::AttachmentRemove => (
                vec![
                    thread(),
                    f("attachment", "attachment ID", String::new(), Text),
                ],
                |form, _cwd| {
                    Ok(Command::AttachmentRemove(AttachmentRemoveArgs {
                        thread_id: form.optional("thread")?,
                        attachment_id: form.owned("attachment")?,
                    }))
                },
            ),
            OpKind::Compact => {
                (
                    vec![
                        thread(),
                        f(
                            "action",
                            "圧縮・編集方法",
                            "deferred".into(),
                            Choice(&[
                                "deferred", "maximal", "spill", "summary", "trim", "omit",
                                "restore",
                            ]),
                        ),
                        f("from_node", "範囲先頭node ID", String::new(), Text),
                        f("to_node", "範囲末尾node ID", String::new(), Text),
                        f(
                            "max_chars",
                            "要約文字数上限（空=設定値）",
                            String::new(),
                            Number,
                        ),
                    ],
                    |form, _| {
                        let action = match form.value("action")? {
                            "deferred" => {
                                if form.optional("from_node")?.is_some()
                                    || form.optional("to_node")?.is_some()
                                    || form.optional("max_chars")?.is_some()
                                {
                                    return Err(
                                    local!(form.language, "範囲を指定するときは圧縮・編集方法を選択してください", "Select a compaction or editing method when specifying a range").into()
                                );
                                }
                                return Ok(Command::Compact(form.thread_target()?));
                            }
                            "summary" => ContextEditAction::Summary,
                            "maximal" => ContextEditAction::Maximal,
                            "spill" => ContextEditAction::Spill,
                            "trim" => ContextEditAction::Trim,
                            "omit" => ContextEditAction::Omit,
                            "restore" => ContextEditAction::Restore,
                            _ => {
                                return Err(local!(
                                    form.language,
                                    "圧縮・編集方法を選択してください",
                                    "Select a compaction or editing method"
                                )
                                .into());
                            }
                        };
                        Ok(Command::ContextEdit(ContextEditArgs {
                            thread_id: form.optional("thread")?,
                            action,
                            from_node_id: form.optional("from_node")?,
                            to_node_id: form.optional("to_node")?,
                            max_chars: form.optional_number("max_chars")?,
                        }))
                    },
                )
            }
            OpKind::IndexStatus => (index_fields(operation), |form, _cwd| {
                Ok(Command::IndexStatus(form.index_args()?.into()))
            }),
            OpKind::IndexPreview => (index_fields(operation), |form, _| {
                Ok(Command::IndexPreview(form.index_args()?))
            }),
            OpKind::IndexProbe => (
                vec![f(
                    "dimensions",
                    "要求次元（空=設定値）",
                    String::new(),
                    Number,
                )],
                |form, _| {
                    Ok(Command::IndexProbe(IndexProbeArgs {
                        dimensions: form.optional_number("dimensions")?,
                    }))
                },
            ),
            OpKind::IndexShrink => (
                vec![
                    f("dry_run", "実行対象だけを確認", "true".into(), Boolean),
                    f("cancel", "実行中の変換をやめる", "false".into(), Boolean),
                    f("revert", "元の索引へ戻す", "false".into(), Boolean),
                ],
                |form, _| {
                    Ok(Command::IndexShrink(IndexShrinkArgs {
                        dry_run: form.boolean("dry_run")?,
                        cancel: form.boolean("cancel")?,
                        revert: form.boolean("revert")?,
                    }))
                },
            ),
            OpKind::IndexRemove => (
                vec![
                    f("space", "索引領域ID", String::new(), Text),
                    f("dry_run", "実行対象だけを確認", "true".into(), Boolean),
                ],
                |form, _| {
                    Ok(Command::IndexRemove(IndexRemoveArgs {
                        space_id: form.owned("space")?,
                        dry_run: form.boolean("dry_run")?,
                    }))
                },
            ),
            OpKind::IndexBackfill => (index_fields(operation), |form, _cwd| {
                Ok(Command::IndexBackfill(form.index_args()?))
            }),
            OpKind::IndexRetry => (index_fields(operation), |form, _cwd| {
                Ok(Command::IndexRetry(form.index_args()?))
            }),
            OpKind::IndexRebuild => (
                {
                    let mut fields = index_fields(operation);
                    fields.push(f(
                        "dimensions",
                        "要求次元（空=設定値）",
                        String::new(),
                        Number,
                    ));
                    fields
                },
                |form, _cwd| Ok(Command::IndexRebuild(form.index_args()?)),
            ),
            OpKind::StorageStatus => (
                vec![f(
                    "category",
                    "保存データの種類",
                    "all".into(),
                    Choice(STORAGE_CHOICES),
                )],
                |form, _cwd| Ok(Command::StorageStatus(form.storage_args()?)),
            ),
            OpKind::StorageCollect => (
                vec![f(
                    "category",
                    "保存データの種類",
                    "all".into(),
                    Choice(STORAGE_CHOICES),
                )],
                |form, _cwd| Ok(Command::StorageCollect(form.storage_args()?)),
            ),
            OpKind::ModelList => (
                vec![
                    optional_thread(),
                    f("connection", "接続（空=会話/既定）", String::new(), Text),
                ],
                |form, _cwd| {
                    Ok(Command::ModelList(ModelListArgs {
                        connection: form.optional("connection")?,
                        thread_id: form.optional("thread")?,
                    }))
                },
            ),
            OpKind::HistoryRelations => (
                vec![
                    node(),
                    f(
                        "relation",
                        "関係",
                        "previous".into(),
                        Choice(HistoryRelation::NAMES),
                    ),
                    f("limit", "件数", DEFAULT_LIST_LIMIT.to_string(), Number),
                    f("cursor", "続きcursor（空=先頭）", String::new(), Text),
                ],
                |form, _cwd| {
                    Ok(Command::HistoryRelations(HistoryRelationsArgs {
                        node_id: form.owned("node")?,
                        relation: HistoryRelation::parse(form.value("relation")?).ok_or(local!(
                            form.language,
                            "関係を選択してください",
                            "Select a relationship"
                        ))?,
                        limit: form.number("limit")?,
                        cursor: form.optional("cursor")?,
                    }))
                },
            ),
            OpKind::HistoryWindow => (
                vec![
                    thread(),
                    f("ordinal", "位置（空=末尾）", String::new(), Text),
                    f("node", "node ID（空=末尾）", String::new(), Text),
                    f(
                        "expect_node",
                        "位置にあるはずのnode ID",
                        String::new(),
                        Text,
                    ),
                    f("items_before", "前の件数", "20".into(), Number),
                    f("items_after", "後の件数", "20".into(), Number),
                    f(
                        "excerpt_chars",
                        "抜粋文字数（0=省略）",
                        "512".into(),
                        Number,
                    ),
                ],
                |form, _cwd| {
                    Ok(Command::HistoryWindow(HistoryWindowArgs {
                        include_observation: false,
                        observe_node_ids: Vec::new(),
                        items: false,
                        thread_id: form.owned("thread")?,
                        ordinal: form.optional_number("ordinal")?,
                        node_id: form.optional("node")?,
                        expect_node_id: form.optional("expect_node")?,
                        before: form.number("items_before")?,
                        after: form.number("items_after")?,
                        excerpt_chars: form.number("excerpt_chars")?,
                    }))
                },
            ),
            OpKind::ThreadDeletePreview => (
                vec![
                    thread(),
                    f("descendants", "子孫も対象", "false".into(), Boolean),
                ],
                |form, _cwd| {
                    Ok(Command::ThreadDeletePreview(ThreadDeleteArgs {
                        preview_marker: None,
                        thread_id: form.owned("thread")?,
                        descendants: form.boolean("descendants")?,
                    }))
                },
            ),
            OpKind::Status => (
                vec![
                    f(
                        "memory",
                        "メモリを観測（絞込みと併用不可）",
                        "false".into(),
                        Boolean,
                    ),
                    f("thread", "会話（空=全体）", c.thread.clone(), Text),
                    f("run", "所有作業（空=指定なし）", String::new(), Text),
                    f("since", "記録日時以降（RFC3339）", String::new(), Text),
                    f("state", "保存された状態（空白区切り）", String::new(), Text),
                    f("all", "終端状態を含む", "false".into(), Boolean),
                    f("limit", "件数", DEFAULT_LIST_LIMIT.to_string(), Number),
                    f("cursor", "続きcursor", String::new(), Text),
                ],
                |form, _cwd| {
                    Ok(Command::Status(StatusArgs {
                        memory: form.boolean("memory")?,
                        thread_id: form.optional("thread")?,
                        run_id: form.optional("run")?,
                        since: form.optional("since")?,
                        ended_after: None,
                        state: form
                            .value("state")?
                            .split_whitespace()
                            .map(str::to_owned)
                            .collect(),
                        all: form.boolean("all")?,
                        limit: form.number("limit")?,
                        cursor: form.optional("cursor")?,
                    }))
                },
            ),
        };
        Self {
            language: UiLanguage::Ja,
            operation,
            fields,
            build: FormBuilder::Owner(build),
            selected: 0,
            conditions: Vec::new(),
            error: None,
            follows_current: c.follows_current,
            help: false,
            help_scroll: std::cell::Cell::new(0),
            help_page: std::cell::Cell::new(1),
            client_confirmation: None,
            reader: std::cell::RefCell::new(popup::Reader::default()),
        }
    }
    pub(super) fn value(&self, name: &str) -> Result<&str, String> {
        field_value(
            self.fields
                .iter()
                .map(|field| (field.name, field.value.as_str())),
            self.language,
            name,
        )
    }
    #[cfg(test)]
    pub(super) fn optional(&self, name: &str) -> Result<Option<String>, String> {
        let value = self.value(name)?;
        Ok((!value.is_empty()).then(|| value.to_owned()))
    }
    pub(super) fn boolean(&self, name: &str) -> Result<bool, String> {
        boolean(self.value(name)?, self.language, name)
    }
    pub(super) fn condition(&self) -> Result<WaitCondition, String> {
        self.with_build_input(Path::new(""), |input| input.condition())
    }
    fn with_build_input<T>(&self, cwd: &Path, build: impl FnOnce(&Input<'_>) -> T) -> T {
        let fields = self
            .fields
            .iter()
            .map(|field| (field.name, field.value.as_str()))
            .collect::<Vec<_>>();
        build(&Input(FormInput {
            operation: self.operation,
            language: self.language,
            fields: &fields,
            conditions: &self.conditions,
            cwd,
        }))
    }
    pub(super) fn invocation(&self, cwd: &Path) -> Result<Outcome, String> {
        match self.build {
            FormBuilder::Owner(_) => self.command(cwd).map(Outcome::Execute),
            FormBuilder::Client(build) => {
                if self
                    .fields
                    .iter()
                    .map(|field| field.value.len())
                    .sum::<usize>()
                    > 1024 * 1024
                {
                    return Err(local!(
                        self.language,
                        "フォームの入力合計は1MiBまでです。本文ファイル入力も利用できます",
                        "Total form input is limited to 1 MiB. A text file can also be used."
                    )
                    .into());
                }
                self.with_build_input(cwd, |input| build(input, input.cwd))
                    .map(Outcome::Client)
            }
        }
    }
    pub(super) fn command(&self, cwd: &Path) -> Result<Command, String> {
        let FormBuilder::Owner(build) = self.build else {
            return Err(local!(
                self.language,
                "この操作は独立クライアントとして実行します",
                "This operation runs as a standalone client"
            )
            .into());
        };
        let command = self.with_build_input(cwd, |input| build(input, input.cwd))?;
        command.validate().map_err(|e| e.to_string())?;
        Ok(command)
    }
}

/// Core validation helpers over the borrowed production projection.
pub(super) struct Input<'a>(FormInput<'a>);
impl<'a> std::ops::Deref for Input<'a> {
    type Target = FormInput<'a>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl Input<'_> {
    pub(super) fn value(&self, name: &str) -> Result<&str, String> {
        field_value(self.fields.iter().copied(), self.language, name)
    }
    pub(super) fn optional(&self, name: &str) -> Result<Option<String>, String> {
        let value = self.value(name)?;
        Ok((!value.is_empty()).then(|| value.to_owned()))
    }
    pub(super) fn number<T: std::str::FromStr>(&self, name: &str) -> Result<T, String> {
        self.value(name)?.parse().map_err(|_| match self.language {
            UiLanguage::Ja => format!("{name}: 正の数値を入力してください"),
            UiLanguage::En => format!("{name}: Enter a positive number"),
        })
    }
    pub(super) fn optional_number<T: std::str::FromStr>(
        &self,
        name: &str,
    ) -> Result<Option<T>, String> {
        self.optional(name)?
            .map(|value| {
                value.parse().map_err(|_| match self.language {
                    UiLanguage::Ja => format!("{name}: 数値を入力してください"),
                    UiLanguage::En => format!("{name}: Enter a number"),
                })
            })
            .transpose()
    }
    pub(super) fn boolean(&self, name: &str) -> Result<bool, String> {
        boolean(self.value(name)?, self.language, name)
    }
    pub(super) fn path(&self, name: &str, cwd: &Path) -> Result<Option<String>, String> {
        self.optional(name)?
            .map(|value| {
                let path = crate::input_path::relative_to(Path::new(&value), cwd);
                crate::input_path::utf8(&path)
                    .map(str::to_owned)
                    .map_err(|_| {
                        match self.language { UiLanguage::Ja => format!("{name}: パスはUTF-8で表現できる必要があります。操作は送信していません"), UiLanguage::En => format!("{name}: The path must be representable as UTF-8. The operation was not submitted.") }
                    })
            })
            .transpose()
    }

    pub(super) fn target_path(&self, name: &str, cwd: &Path) -> Result<Option<String>, String> {
        // Check representability locally, but leave relative resolution to Control:
        // this form may target a Thread other than the currently displayed one.
        self.path(name, cwd)?;
        self.optional(name)
    }

    /// Optional text where `none` becomes the empty string that clears the saved value.
    pub(super) fn clearable(&self, name: &str) -> Result<Option<String>, String> {
        Ok(self.optional(name)?.map(|value| {
            if value == "none" {
                String::new()
            } else {
                value
            }
        }))
    }
    pub(super) fn effort(&self) -> Result<Option<String>, String> {
        self.clearable("effort")
    }
    pub(super) fn condition(&self) -> Result<WaitCondition, String> {
        let id = self.value("target")?.to_owned();
        if id.is_empty() {
            return Err(local!(
                self.language,
                "待機対象IDが必要です",
                "A wait target ID is required"
            )
            .into());
        }
        Ok(match self.value("condition")? {
            "thread_settled" => WaitCondition::ThreadSettled {
                thread_ids: id.split_whitespace().map(str::to_owned).collect(),
                states: self
                    .value("settled_states")?
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect(),
            },
            "turn_completed" => WaitCondition::TurnCompleted { turn_id: id },
            "run_ended" => WaitCondition::RunEnded { run_id: id },
            "shell_ended" => WaitCondition::ShellEnded { execution_id: id },
            "shell_output" => WaitCondition::ShellOutput {
                execution_id: id,
                cursor: self.value("cursor")?.into(),
            },
            _ => {
                return Err(local!(
                    self.language,
                    "待機条件typeが無効です",
                    "The wait condition type is invalid"
                )
                .into());
            }
        })
    }
    pub(super) fn owned(&self, name: &str) -> Result<String, String> {
        Ok(self.value(name)?.to_owned())
    }
    fn thread_target(&self) -> Result<ThreadTarget, String> {
        Ok(ThreadTarget {
            thread_id: self.optional("thread")?,
        })
    }
    fn run_target(&self) -> Result<RunTarget, String> {
        Ok(RunTarget {
            run_id: self.owned("run")?,
        })
    }
    fn execution_target(&self) -> Result<ExecutionTarget, String> {
        Ok(ExecutionTarget {
            execution_id: self.owned("execution")?,
        })
    }
    fn index_args(&self) -> Result<IndexArgs, String> {
        Ok(IndexArgs {
            kinds: if matches!(self.operation, OpKind::IndexRetry | OpKind::IndexStatus) {
                Vec::new()
            } else {
                self.value("index_kinds")?
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect()
            },
            dimensions: if self.operation == OpKind::IndexRebuild {
                self.optional_number("dimensions")?
            } else {
                None
            },
            scope: match self.value("scope")? {
                "" => None,
                value => Some(IndexScope::parse(value).ok_or(local!(
                    self.language,
                    "scopeを選択してください",
                    "Select a scope"
                ))?),
            },
            space_id: self.optional("space")?,
            thread_ids: self
                .value("threads")?
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
            source_ids: self
                .value("sources")?
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
        })
    }
    fn storage_args(&self) -> Result<StorageArgs, String> {
        Ok(StorageArgs {
            category: Some(
                StorageCategory::parse(self.value("category")?).ok_or(local!(
                    self.language,
                    "categoryを選択してください",
                    "Select a category"
                ))?,
            ),
        })
    }
}
fn field_value<'a>(
    mut fields: impl Iterator<Item = (&'static str, &'a str)>,
    language: UiLanguage,
    name: &str,
) -> Result<&'a str, String> {
    fields
        .find(|field| field.0 == name)
        .map(|field| field.1)
        .ok_or_else(|| match language {
            UiLanguage::Ja => {
                format!("必要な入力欄（{name}）が見つかりません。操作は送信していません")
            }
            UiLanguage::En => {
                format!("Required field {name} is missing. The operation was not submitted.")
            }
        })
}
fn boolean(value: &str, language: UiLanguage, name: &str) -> Result<bool, String> {
    value.parse().map_err(|_| match language {
        UiLanguage::Ja => format!("{name}: true / false を選択してください"),
        UiLanguage::En => format!("{name}: Select true or false"),
    })
}
