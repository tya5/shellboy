//! Operation-specific help; typed builders and actual field values stay local.
use super::*;
#[cfg(test)]
use crate::shared::operations::{Term, Text};
#[cfg(test)]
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
    fn origin(&self, field: &shellboy_tui::operation_kind::FormFieldMetadata) -> &'static str {
        if !self.follows_current && field.reference_origin {
            local!(
                self.language,
                "フォームを開いた参照先（編集値は自動変更しません）",
                "The reference when this form was opened; edits are not changed automatically"
            )
        } else {
            field.origin
        }
    }
    #[cfg(test)]
    pub(super) fn field_hint(&self) -> String {
        self.field_hint_with(self.render_metadata(false).field.as_ref())
    }
    pub(super) fn field_hint_with(
        &self,
        metadata: Option<&shellboy_tui::operation_kind::FormFieldMetadata>,
    ) -> String {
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
        let Some(metadata) = metadata else {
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
        if field.value.is_empty() && metadata.has_discovery {
            let help = metadata.discovery;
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
            self.origin(metadata)
        };
        match language {
            UiLanguage::Ja => format!("初期値: {origin}{sep}F1で入力条件とIDの探し方"),
            UiLanguage::En => format!(
                "Initial value: {origin}. F1 shows input requirements and where to find IDs."
            ),
        }
    }

    pub(super) fn help_lines(&self) -> Vec<Line<'static>> {
        use shellboy_protocol::startup::UiLanguage;
        let language = self.language;
        let sep = crate::ui::text_width::glyphs::separator();
        let metadata = self.render_metadata(true);
        let help = metadata.help.expect("requested form help");
        let mut lines = vec![
            Line::from(metadata.meaning),
            Line::from(metadata.effect),
            Line::from(format!("shellboy {}", metadata.path.join(" "))),
            Line::from(""),
        ];
        if self
            .fields
            .get(self.selected)
            .is_some_and(|field| field.name == "db")
        {
            let (label, meaning) = help.rag_db;
            lines.push(Line::from(format!("{label}{sep}{meaning}")));
            lines.push(Line::from(local!(language,
                "空欄は起動時data-dir/rag.db。相対パスはTUI起動場所が基準です。会話履歴DBとは別です。",
                "Empty uses launch data-dir/rag.db. Relative paths use the TUI launch directory. This is separate from the conversation history database.")));
        }
        if let Some(field) = metadata.field {
            let label = field.label;
            lines.push(Line::from(match language {
                UiLanguage::Ja => format!("選択項目: {label}"),
                UiLanguage::En => format!("Selected field: {label}"),
            }));
            lines.push(Line::from(field.help));
            if let Some(input) = self.fields.get(self.selected)
                && let FieldKind::Choice(choices) = input.kind
            {
                let choices = choices.join(" / ");
                lines.push(Line::from(match language {
                    UiLanguage::Ja => format!("このフォームの選択値: {choices}"),
                    UiLanguage::En => format!("Form choices: {choices}"),
                }));
            }
            let origin = self.origin(&field);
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
            lines.push(Line::from(field.kind));
            lines.push(Line::from(field.discovery));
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
        lines.extend(
            help.arguments
                .into_iter()
                .map(|(spelling, repeat, takes_value, default)| {
                    Line::from(shellboy_tui::command_diagnostics::argument_help(
                        language,
                        spelling,
                        repeat,
                        takes_value,
                        default,
                    ))
                }),
        );
        lines.push(Line::from(""));
        lines.push(Line::from(local!(
            language,
            "所有者・設定のパスは、このTUIを起動したときの選択に固定されています。",
            "Owner and configuration paths are fixed to the selection used to start this TUI."
        )));
        lines.extend(help.globals.into_iter().map(|(spelling, label, meaning)| {
            Line::from(shellboy_tui::command_diagnostics::global_argument_help(
                spelling, label, meaning,
            ))
        }));
        lines.push(Line::from(help.receipt));
        lines.push(Line::from(help.confirmation));
        lines.extend(shellboy_tui::command_diagnostics::operation_alias_help(
            help.aliases.into_iter().map(|path| path.join(" ")),
            language,
        ));
        lines.push(Line::from(""));
        lines.extend(help.terms.into_iter().map(Line::from));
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
