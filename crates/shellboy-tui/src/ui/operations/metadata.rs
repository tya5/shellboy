//! Operation-specific help; typed builders and actual field values stay local.
use super::*;
#[cfg(test)]
use crate::shared::operations::Text;
use crate::shared::operations::{Discovery, FieldType, Term};
use crate::tui_catalogue_text::text_for;

#[cfg(test)]
pub(super) fn text(value: Text) -> &'static str {
    text_for(value, shellboy_protocol::startup::UiLanguage::Ja)
}

impl Form {
    #[cfg(test)]
    pub(super) fn verb(&self) -> &'static str {
        text(crate::shared::operations::enter_text(
            operation_for(self.operation).enter_verb(self.effect()),
        ))
    }
    fn origin(&self, origin: DefaultOrigin) -> &'static str {
        let language = self.language;
        if !self.follows_current
            && matches!(
                origin,
                DefaultOrigin::SelectedThread
                    | DefaultOrigin::SelectedRun
                    | DefaultOrigin::SelectedTurn
                    | DefaultOrigin::FocusedNode
                    | DefaultOrigin::FocusedExecution
            )
        {
            return local!(
                language,
                "フォームを開いた参照先（編集値は自動変更しません）",
                "The reference when this form was opened; edits are not changed automatically"
            );
        }
        match origin {
            DefaultOrigin::None => local!(language, "未指定", "Not specified"),
            DefaultOrigin::Required => {
                local!(language, "明示指定が必要", "Must be specified explicitly")
            }
            DefaultOrigin::Literal => {
                local!(language, "この操作の既定値", "This operation's default")
            }
            DefaultOrigin::SelectedThread => local!(
                language,
                "フォームを開いた会話",
                "The Thread when this form was opened"
            ),
            DefaultOrigin::SelectedRun => local!(
                language,
                "フォームを開いたRun",
                "The Run when this form was opened"
            ),
            DefaultOrigin::SelectedTurn => local!(
                language,
                "フォームを開いたTurn",
                "The Turn when this form was opened"
            ),
            DefaultOrigin::FocusedNode => local!(
                language,
                "フォーカスした履歴ノード",
                "The focused history node"
            ),
            DefaultOrigin::FocusedExecution => {
                local!(language, "フォーカスしたExecution", "The focused Execution")
            }
            DefaultOrigin::ReferencedMessage => {
                local!(language, "参照した入力ID", "The referenced input ID")
            }
            DefaultOrigin::ReferencedOperation => {
                local!(language, "参照した受付ID", "The referenced operation ID")
            }
            DefaultOrigin::TargetThreadSettings => local!(
                language,
                "対象Threadの保存設定",
                "The target Thread's saved settings"
            ),
            DefaultOrigin::ThreadThenOwnerConfig => local!(
                language,
                "対象Thread、所有者の既定設定の順",
                "The target Thread, then the owner's defaults"
            ),
            DefaultOrigin::ProcessCwd => {
                local!(language, "TUIの起動場所", "The TUI launch directory")
            }
            DefaultOrigin::ActiveIndexSpace => local!(
                language,
                "現在の有効索引領域",
                "The current active index space"
            ),
            DefaultOrigin::ConfiguredEmbedding => local!(
                language,
                "現在の埋め込み設定",
                "The current embedding configuration"
            ),
            DefaultOrigin::ParentOrOwnerDefaults => local!(
                language,
                "親Threadまたは所有者の既定設定",
                "The parent Thread or owner's defaults"
            ),
            DefaultOrigin::SavedShellEncoding => local!(
                language,
                "対象Executionに保存された文字コード",
                "The target Execution's saved encoding"
            ),
        }
    }
    pub(super) fn field_hint(&self) -> String {
        use shellboy_protocol::startup::UiLanguage;
        let language = self.language;
        let sep = crate::ui::text_width::glyphs::separator();
        let Some(field) = self.fields.get(self.selected) else {
            return String::new();
        };
        if field.name == "db" {
            return crate::ui::text_width::glyphs::decorate(local!(
                language,
                "空欄は起動時data-dir/rag.db | 相対パスは起動場所が基準 | F1で説明",
                "Empty uses the launch data-dir/rag.db; relative paths use the launch directory. F1 opens details."
            ));
        }
        if field.name == "input_mode" {
            return crate::ui::text_width::glyphs::decorate(local!(
                language,
                "fileは本文ファイル、inlineは本文入力。CLI stdin相当でも端末stdinは読みません | F1で説明",
                "file uses a text file; inline uses this form. The TUI does not read terminal stdin. F1 opens details."
            ));
        }
        let Some(metadata) = self.selected_metadata() else {
            return local!(
                language,
                "F1で入力条件を確認できます",
                "Press F1 for input requirements."
            )
            .into();
        };
        if field.value != field.initial_value {
            return crate::ui::text_width::glyphs::decorate(local!(
                language,
                "編集した値 | F1で入力条件とIDの探し方",
                "Edited value. F1 shows input requirements and where to find IDs."
            ));
        }
        let discovery = metadata.field.discovery;
        if field.value.is_empty() && discovery != Discovery::None {
            let help = text_for(discovery.text(), language);
            return match language {
                UiLanguage::Ja => format!("未入力{sep}{help}"),
                UiLanguage::En => format!("No value entered. {help}"),
            };
        }
        let origin = if !field.initial_value.is_empty()
            && matches!(
                field.kind,
                FieldKind::Choice(_) | FieldKind::Boolean | FieldKind::Number
            ) {
            local!(language, "このフォームの初期選択", "Initial form selection")
        } else {
            self.origin(metadata.default_origin)
        };
        match language {
            UiLanguage::Ja => format!("初期値: {origin}{sep}F1で入力条件とIDの探し方"),
            UiLanguage::En => format!(
                "Initial value: {origin}. F1 shows input requirements and where to find IDs."
            ),
        }
    }

    pub(super) fn help_lines(&self) -> Vec<Line<'static>> {
        use crate::shared::operations::{Confirmation, IdKind, RequestIdPolicy, Route};
        use shellboy_protocol::startup::UiLanguage;
        let language = self.language;
        let sep = crate::ui::text_width::glyphs::separator();
        let id = operation_for(self.operation);
        let spec = id.spec();
        let mut lines = vec![
            Line::from(text_for(id.meaning_text(), language)),
            Line::from(text_for(self.effect().text(), language)),
            Line::from(cli(self.operation)),
            Line::from(""),
        ];
        if self
            .fields
            .get(self.selected)
            .is_some_and(|field| field.name == "db")
        {
            let argument = crate::shared::operations::RAG_DB_ARGUMENT;
            let (label, meaning) = argument.localized(language);
            lines.push(Line::from(format!("{label}{sep}{meaning}")));
            lines.push(Line::from(local!(language,
                "空欄は起動時data-dir/rag.db。相対パスはTUI起動場所が基準です。会話履歴DBとは別です。",
                "Empty uses launch data-dir/rag.db. Relative paths use the TUI launch directory. This is separate from the conversation history database.")));
        }
        if let Some(field) = self.selected_metadata() {
            let label = text_for(field.field.label_text(id), language);
            lines.push(Line::from(match language {
                UiLanguage::Ja => format!("選択項目: {label}"),
                UiLanguage::En => format!("Selected field: {label}"),
            }));
            lines.push(Line::from(text_for(field.field.help_text(id), language)));
            if let Some(input) = self.fields.get(self.selected)
                && let FieldKind::Choice(choices) = input.kind
            {
                let choices = choices.join(" / ");
                lines.push(Line::from(match language {
                    UiLanguage::Ja => format!("このフォームの選択値: {choices}"),
                    UiLanguage::En => format!("Form choices: {choices}"),
                }));
            }
            let origin = self.origin(field.default_origin);
            lines.push(Line::from(match language {
                UiLanguage::Ja => format!("初期値の出所: {origin}"),
                UiLanguage::En => format!("Initial value source: {origin}"),
            }));
            if let Some(input) = self.fields.get(self.selected)
                && !matches!(input.kind, FieldKind::Multiline)
            {
                let initial = input.initial_value.chars().take(80).collect::<String>();
                lines.push(Line::from(match (language, initial.is_empty()) {
                    (UiLanguage::Ja, false) => format!("このフォームを開いたときの値: {initial}"),
                    (UiLanguage::En, false) => format!("Value when this form opened: {initial}"),
                    (_, true) => local!(
                        language,
                        "このフォームを開いたときの値: 未指定",
                        "Value when this form opened: not specified"
                    )
                    .into(),
                }));
            }
            if let Some(value) = field.tui_default {
                lines.push(Line::from(match language {
                    UiLanguage::Ja => format!("TUI既定: {value}"),
                    UiLanguage::En => format!("TUI default: {value}"),
                }));
            }
            if let Some(value) = field.cli_default {
                lines.push(Line::from(match language {
                    UiLanguage::Ja => format!("CLI既定: {value}"),
                    UiLanguage::En => format!("CLI default: {value}"),
                }));
            }
            if !field.choices.is_empty() {
                let choices = field.choices.join(" / ");
                lines.push(Line::from(match language {
                    UiLanguage::Ja => format!("選択値: {choices}"),
                    UiLanguage::En => format!("Choices: {choices}"),
                }));
            }
            let kind = match field.field.kind {
                FieldType::Id(kind) | FieldType::Ids(kind) => match kind {
                    IdKind::Thread => {
                        local!(language, "Thread ID（会話）", "Thread ID (conversation)")
                    }
                    IdKind::Run => local!(language, "Run ID（作業）", "Run ID (work)"),
                    IdKind::Turn => local!(
                        language,
                        "Turn ID（応答処理）",
                        "Turn ID (response interval)"
                    ),
                    IdKind::Node => local!(language, "Node ID（履歴ノード）", "Node ID (history)"),
                    IdKind::Message => local!(
                        language,
                        "Message ID（保存入力）",
                        "Message ID (saved input)"
                    ),
                    IdKind::Operation => local!(
                        language,
                        "Operation ID（受付要求）",
                        "Operation ID (receipt)"
                    ),
                    IdKind::Execution => local!(
                        language,
                        "Execution ID（OSコマンド実行）",
                        "Execution ID (OS command)"
                    ),
                    IdKind::Attachment => local!(
                        language,
                        "Attachment ID（添付参照）",
                        "Attachment ID (reference)"
                    ),
                    IdKind::Space => local!(language, "Space ID（索引領域）", "Space ID (index)"),
                },
                FieldType::Text => local!(language, "文字列", "Text"),
                FieldType::TextList => local!(language, "文字列の一覧", "List of text values"),
                FieldType::Multiline => local!(language, "複数行の本文", "Multiline text"),
                FieldType::Path => {
                    local!(language, "ファイル／フォルダのパス", "File or folder path")
                }
                FieldType::Signed => local!(
                    language,
                    "整数（負数を含みます）",
                    "Integer, including negative values"
                ),
                FieldType::Unsigned => local!(
                    language,
                    "0以上の整数（操作の上限に従います）",
                    "Non-negative integer, subject to operation limits"
                ),
                FieldType::Boolean => local!(language, "はい／いいえ", "Yes or no"),
                FieldType::Choice => local!(language, "候補から選択", "Choose from the options"),
                FieldType::Conditions => local!(
                    language,
                    "種類と対象IDを組み合わせた観測条件",
                    "Observation conditions combining kinds and target IDs"
                ),
                FieldType::Timestamp => local!(
                    language,
                    "タイムゾーン付きRFC3339日時",
                    "RFC3339 timestamp with timezone"
                ),
                FieldType::Cursor => local!(
                    language,
                    "同じ読み取り対象の続きcursor",
                    "Continuation cursor for the same read target"
                ),
            };
            lines.push(Line::from(kind));
            lines.push(Line::from(text_for(field.field.discovery.text(), language)));
        }
        lines.push(Line::from(""));
        if matches!(self.build, FormBuilder::Client(_)) {
            lines.extend([
                Line::from(local!(language, "このフォームの入力合計は1MiBまでです。ファイル入力の上限は各操作の既存規則に従います。", "Total form input is limited to 1 MiB. Each operation's existing file-input limit also applies.")),
                Line::from(local!(language, "相対パスはTUI起動場所が基準です。現在のThread cwdで暗黙に解決しません。", "Relative paths use the TUI launch directory, not the current Thread cwd.")),
                Line::from(local!(language, "config/data-dirは起動時の選択を使用します。設定の変更は現在の所有者へ即時反映しません。", "Config and data-dir are fixed at launch. Configuration changes do not immediately update the running owner.")),
            ]);
            if self.operation == OpKind::Exec {
                lines.push(Line::from(local!(language, "依頼本文は所有する入力欄から渡します。CLIの--text-stdin相当でも端末stdinは読みません。Schemaと依頼の合計は128KiBまでです。", "The request text comes from this form, not terminal stdin. The schema and request together are limited to 128 KiB.")));
            }
            if self.operation == OpKind::RagIngest {
                lines.push(Line::from(local!(language, "本文入力元fileはtext-file、inlineは所有する本文入力です。切替時はもう一方の本文／ファイル欄を空にします。端末stdinは読みません。", "file uses text-file; inline uses form text. Clear the other field when changing source. Terminal stdin is not read.")));
            }
        }
        lines.push(Line::from(local!(
            language,
            "CLIの入力項目",
            "CLI arguments"
        )));
        lines.extend(id.primary_cli().arguments.iter().map(|argument| {
            Line::from(shellboy_tui::command_diagnostics::argument_help(
                language,
                &argument.spelling,
                argument.repeat,
                argument.takes_value,
                argument.default.as_deref(),
            ))
        }));
        lines.push(Line::from(""));
        lines.push(Line::from(local!(
            language,
            "所有者・設定のパスは、このTUIを起動したときの選択に固定されています。",
            "Owner and configuration paths are fixed to the selection used to start this TUI."
        )));
        let globals = crate::shared::operations::GLOBAL_ARGUMENTS.iter().chain(
            (spec.route == Route::Rag).then_some(&crate::shared::operations::RAG_DB_ARGUMENT),
        );
        lines.extend(globals.map(|argument| {
            let (label, meaning) = argument.localized(language);
            Line::from(shellboy_tui::command_diagnostics::global_argument_help(
                argument.spelling,
                label,
                meaning,
            ))
        }));
        lines.push(Line::from(match id.request_id_policy() {
            RequestIdPolicy::OwnerOperation => local!(
                language,
                "この要求の受付IDはTUIが追跡します。参照する対象IDは入力欄で指定します。",
                "The TUI tracks this request's receipt ID. Enter target IDs separately."
            ),
            RequestIdPolicy::StandaloneUnavailable => local!(
                language,
                "この独立操作では単一のoperation-id指定は使用しません。",
                "A single operation-id is not used for this standalone operation."
            ),
            RequestIdPolicy::ComposedUnavailable => local!(
                language,
                "複数の要求を個別に追跡するため、単一のoperation-id指定は使用しません。",
                "Requests are tracked individually; a single operation-id is not used."
            ),
        }));
        lines.push(Line::from(match spec.confirmation {
            Confirmation::None => local!(language, "Enterで指定した操作を要求します。", "Enter requests the selected operation."),
            Confirmation::ThreadDeletePreview => local!(language, "削除対象と実行状態を確認してから削除します。", "Review deletion targets and running work before deleting."),
            Confirmation::IndexRemove => local!(language, "削除する索引と解放される量をdry-runで確認してから確定します。作り直すには埋め込みの費用がかかります。", "Review the dry run, then confirm. Recreating the index means paid embedding."),
            Confirmation::IndexCostPreview => local!(language, "対象件数と費用previewを確認してから索引を開始します。", "Review target counts and estimated cost before starting indexing."),
            Confirmation::PaidRequest => local!(language, "モデルAPIの利用や追加処理の費用が発生する場合があります。", "Model API use and additional processing may incur costs."),
            Confirmation::StorageCollect => local!(language, "指定した保存データの種類について回収を要求します。保護された参照は既存の回収規則に従います。", "Request collection of the specified saved data. Existing rules protect referenced data."),
            Confirmation::ContextEditPreview => local!(language, "編集する保存範囲と保護された作業を確認します。", "Review the saved range to edit and protected work before continuing."),
        }));
        lines.extend(shellboy_tui::command_diagnostics::operation_alias_help(
            crate::cli_catalogue::alias_paths(id),
            language,
        ));
        lines.push(Line::from(""));
        for term in [Term::Run, Term::Turn, Term::Message, Term::Execution] {
            lines.push(Line::from(text_for(term.text(), language)));
        }
        lines
    }
}
use super::super::i18n::local;

#[cfg(test)]
mod paired_message_tests {
    use super::*;
    use shellboy_protocol::startup::UiLanguage;

    #[test]
    fn catalogue_display_preserves_separator_when_terminal_measures_one_cell() {
        for (observed, separator) in [(Some(1), " · "), (Some(2), " | "), (None, " | ")] {
            crate::ui::text_width::set_terminal_width(observed);
            for language in [UiLanguage::Ja, UiLanguage::En] {
                let label =
                    crate::tui_catalogue_text::catalogue_label(OperationId::ConfigInit, language);
                assert!(
                    label.contains(separator),
                    "{observed:?} {language:?}: {label}"
                );
            }
        }
        crate::ui::text_width::clear_terminal_width();
    }

    #[test]
    fn global_argument_messages_preserve_cli_spelling() {
        for argument in crate::shared::operations::GLOBAL_ARGUMENTS
            .iter()
            .chain(std::iter::once(&crate::shared::operations::RAG_DB_ARGUMENT))
        {
            for language in [UiLanguage::Ja, UiLanguage::En] {
                let (label, meaning) = argument.localized(language);
                let rendered = shellboy_tui::command_diagnostics::global_argument_help(
                    argument.spelling,
                    label,
                    meaning,
                );
                assert!(rendered.starts_with(argument.spelling));
            }
        }
    }

    #[test]
    fn japanese_catalogue_fallbacks_remain_exact_and_english_is_defined() {
        fn verify(text: Text) {
            assert_eq!(
                text_for(text, UiLanguage::Ja),
                text.fallback,
                "{:?}",
                text.key
            );
            let en = text_for(text, UiLanguage::En);
            assert!(
                en.chars().all(|ch| ch.is_ascii()
                    || (matches!(text.key, crate::shared::operations::TextKey::Label(_))
                        && ch == '·')),
                "{:?}: {en}",
                text.key
            );
        }
        for &id in OperationId::ALL {
            verify(id.label_text());
            verify(id.meaning_text());
            let spec = id.spec();
            verify(spec.effect.text());
            verify(spec.effect.list_marker());
            verify(crate::shared::operations::enter_text(
                id.enter_verb(spec.effect),
            ));
            for &field in spec.fields {
                let field = spec.field(field).expect("catalogue field");
                verify(field.field.label_text(id));
                verify(field.field.help_text(id));
                verify(field.field.discovery.text());
            }
        }
        for term in [Term::Run, Term::Turn, Term::Message, Term::Execution] {
            verify(term.text());
        }
    }
}
