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

type ClientBuilder = fn(&command_builders::Input<'_>, &Path) -> Result<ClientOperation, String>;

pub(super) fn new(operation: OpKind, c: &Context) -> Form {
    use Kind::*;
    let f = |name, label, value: &str, kind| Field::new(name, label, value, kind);
    let db = || f("db", "独立RAG DB（空=起動時data-dir/rag.db）", "", Text);
    let limit = |value| f("limit", "取得件数", value, Number);
    let cursor = || f("cursor", "続きcursor（空=先頭）", "", Text);
    let docparent = || f("doc_parent", "ガイド階層ID（空=起点）", "", Text);
    let docsources = || f("doc_sources", "ガイドの登録ソース", "", Multiline);
    let (fields, build): (Vec<Field>, ClientBuilder) = match operation {
        OpKind::ConfigInit => (Vec::new(), |_, _| {
            Ok(ClientOperation::Config(ConfigCommand::Init))
        }),
        OpKind::ConfigCheck => (Vec::new(), |_, _| {
            Ok(ClientOperation::Config(ConfigCommand::Check))
        }),
        OpKind::DocsList => (
            vec![docparent(), docsources(), limit("50"), cursor()],
            |form, _| {
                let limit = form.number("limit")?;
                bounded(limit, 1, DOCS_LIST_MAX, "件数", "Count", form.language)?;
                Ok(ClientOperation::Docs(DocsRead::List {
                    parent: form.optional("doc_parent")?,
                    sources: lines(form, "doc_sources")?,
                    limit,
                    cursor: form.optional("cursor")?,
                }))
            },
        ),
        OpKind::DocsGet => (
            vec![
                f("document", "文書ID", "", Text),
                docsources(),
                f("section", "見出し（任意）", "", Text),
                f("limit", "取得byte数", "16384", Number),
                cursor(),
            ],
            |form, _| {
                let limit_bytes = form.number("limit")?;
                bounded(
                    limit_bytes,
                    1,
                    DOCS_READ_MAX_BYTES,
                    "取得byte数",
                    "Read size in bytes",
                    form.language,
                )?;
                Ok(ClientOperation::Docs(DocsRead::Get {
                    sources: lines(form, "doc_sources")?,
                    id: required(form, "document")?,
                    section: form.optional("section")?,
                    limit_bytes,
                    cursor: form.optional("cursor")?,
                }))
            },
        ),
        OpKind::DocsSearch => (
            vec![
                f("query", "検索文字列", "", Text),
                docparent(),
                docsources(),
                limit("10"),
                cursor(),
            ],
            |form, _| {
                let limit = form.number("limit")?;
                bounded(limit, 1, DOCS_SEARCH_MAX, "件数", "Count", form.language)?;
                Ok(ClientOperation::Docs(DocsRead::Search {
                    query: required(form, "query")?,
                    parent: form.optional("doc_parent")?,
                    sources: lines(form, "doc_sources")?,
                    limit,
                    cursor: form.optional("cursor")?,
                }))
            },
        ),
        OpKind::Exec => (
            vec![
                f("schema", "JSON Schemaファイル（64KiBまで）", "", Text),
                f(
                    "thread",
                    "既存Thread（空=新規作成）",
                    c.thread.as_str(),
                    Text,
                ),
                f(
                    "agents",
                    "新規Threadの指示ファイル（既存Thread時は空）",
                    "",
                    Text,
                ),
                f("cwd", "新規Threadのcwd（空=起動場所）", "", Text),
                f("connection", "新規Threadの接続（任意）", "", Text),
                f("model", "新規Threadのモデル（任意）", "", Text),
                f("effort", "新規Threadの推論設定（none=解除）", "", Text),
                f("parent", "新規Threadの親（任意）", "", Text),
                f(
                    "text",
                    "依頼本文（CLI stdin相当もここへ入力）",
                    "",
                    Multiline,
                ),
                f("exec_result", "結果モード", "reply", Text),
                f(
                    "max_repairs",
                    "修復メッセージの最大回数（0〜5）",
                    "2",
                    Number,
                ),
                f(
                    "timeout",
                    "全体期限ms（対象を停止しません）",
                    "300000",
                    Number,
                ),
                f("sender_label", "送信者の表示名", "shellboy exec", Text),
            ],
            |form, _| {
                let thread_id = form.optional("thread")?;
                let create = ThreadCreateOptions {
                    agents: raw_path(form, "agents")?,
                    cwd: raw_path(form, "cwd")?,
                    connection: form.optional("connection")?,
                    model: form.optional("model")?,
                    effort: form.effort()?,
                    parent_thread_id: form.optional("parent")?,
                };
                if thread_id.is_some()
                    && (create.agents.is_some()
                        || create.cwd.is_some()
                        || create.connection.is_some()
                        || create.model.is_some()
                        || create.effort.is_some()
                        || create.parent_thread_id.is_some())
                {
                    return Err(local!(form.language, "既存Threadと新規Thread設定は併用できません。対象又は新規設定を消去してください", "An existing Thread cannot be combined with new Thread settings. Clear the target or the new settings.").into());
                }
                let text = required(form, "text")?;
                if text.trim().is_empty() || text.len() > 128 * 1024 {
                    return Err(local!(form.language, "依頼本文は空白以外を含む128KiB以内です。Schema込みの上限は実行前にも検証します", "The request must contain non-whitespace text and fit within 128 KiB. The combined schema limit is checked again before execution.").into());
                }
                let max_repairs = form.number("max_repairs")?;
                if max_repairs > 5 {
                    return Err(local!(
                        form.language,
                        "修復回数は0〜5です",
                        "The repair count must be 0 through 5."
                    )
                    .into());
                }
                let timeout_ms = form.number("timeout")?;
                if !(1..=86_400_000).contains(&timeout_ms) {
                    return Err(local!(
                        form.language,
                        "全体期限は1〜86400000msです",
                        "The total deadline must be 1 through 86400000 ms."
                    )
                    .into());
                }
                Ok(ClientOperation::Exec(ExecOptions {
                    result: match required(form, "exec_result")?.as_str() {
                        "reply" => crate::exec_client::ResultMode::Reply,
                        "turn-end" => crate::exec_client::ResultMode::TurnEnd,
                        "run-end" => crate::exec_client::ResultMode::RunEnd,
                        _ => {
                            return Err(local!(
                                form.language,
                                "結果モードはreply、turn-end、run-endです",
                                "Result mode must be reply, turn-end, or run-end."
                            )
                            .into());
                        }
                    },
                    schema: PathBuf::from(required(form, "schema")?),
                    thread_id,
                    create,
                    text: Some(text),
                    text_stdin: false,
                    max_repairs,
                    timeout_ms,
                    sender_label: required(form, "sender_label")?,
                }))
            },
        ),
        OpKind::RagInit => (vec![db()], |form, _| rag(form, RagCommand::Init, None)),
        OpKind::RagSourceAdd => (
            vec![
                db(),
                f("path", "資料フォルダ／ファイル", "", Text),
                f("source_name", "登録名", "", Text),
                f("excludes", "除外glob（1行1パターン）", "", Multiline),
                f("clear_excludes", "既存の除外を解除", "false", Boolean),
                f("portable", "資料DBからの相対パス", "false", Boolean),
            ],
            |form, _| {
                let exclude = lines(form, "excludes")?;
                let clear_excludes = form.boolean("clear_excludes")?;
                if clear_excludes && !exclude.is_empty() {
                    return Err(local!(
                        form.language,
                        "除外globの指定と既存除外の解除は併用できません",
                        "Exclusion globs and clearing existing exclusions cannot be combined."
                    )
                    .into());
                }
                rag(
                    form,
                    RagCommand::Source {
                        command: SourceCommand::Add {
                            portable: form.boolean("portable")?,
                            path: PathBuf::from(required(form, "path")?),
                            name: required(form, "source_name")?,
                            exclude,
                            clear_excludes,
                        },
                    },
                    None,
                )
            },
        ),
        OpKind::RagSourceList => (vec![db()], |form, _| {
            rag(
                form,
                RagCommand::Source {
                    command: SourceCommand::List,
                },
                None,
            )
        }),
        OpKind::RagSourceRemove => (
            vec![db(), f("source", "解除するソースID／登録名", "", Text)],
            |form, _| {
                rag(
                    form,
                    RagCommand::Source {
                        command: SourceCommand::Remove {
                            source: required(form, "source")?,
                        },
                    },
                    None,
                )
            },
        ),
        OpKind::RagIndex => (
            vec![
                db(),
                f(
                    "source",
                    "ソースID／名（空=登録資料、docs=同梱ガイド）",
                    "",
                    Text,
                ),
                f(
                    "dry_run",
                    "対象確認だけ（索引を変更しない）",
                    "false",
                    Boolean,
                ),
                f(
                    "search_mode",
                    "索引方式",
                    "keyword",
                    Choice(&["keyword", "semantic"]),
                ),
            ],
            |form, _| {
                let mode = match form.value("search_mode")? {
                    "keyword" => IndexMode::Keyword,
                    "semantic" => IndexMode::Semantic,
                    _ => {
                        return Err(local!(
                            form.language,
                            "索引方式を選択してください",
                            "Select an indexing mode."
                        )
                        .into());
                    }
                };
                rag(
                    form,
                    RagCommand::Index {
                        source: form.optional("source")?,
                        dry_run: form.boolean("dry_run")?,
                        mode,
                    },
                    None,
                )
            },
        ),
        OpKind::RagIngest => (
            vec![
                db(),
                f("document", "登録する文書ID", "", Text),
                f("source_file", "元ファイル", "", Text),
                f(
                    "ingest_kind",
                    "本文の種類",
                    "extracted",
                    Choice(&["extracted", "llm-explanation", "summary"]),
                ),
                f(
                    "input_mode",
                    "抽出済み本文の入力元",
                    "file",
                    Choice(&["file", "inline"]),
                ),
                f(
                    "text_file",
                    "抽出済み本文ファイル（本文入力時は空）",
                    "",
                    Text,
                ),
                f(
                    "text",
                    "抽出済み本文（CLI stdin相当・ファイル時は空）",
                    "",
                    Multiline,
                ),
                f(
                    "metadata_file",
                    "JSON metadataファイル（64KiBまで、任意）",
                    "",
                    Text,
                ),
            ],
            |form, _| {
                let kind = match form.value("ingest_kind")? {
                    "extracted" => IngestKind::Extracted,
                    "llm-explanation" => IngestKind::LlmExplanation,
                    "summary" => IngestKind::Summary,
                    _ => {
                        return Err(local!(
                            form.language,
                            "本文の種類を選択してください",
                            "Select a text kind."
                        )
                        .into());
                    }
                };
                let (text_file, text_stdin, owned) = match form.value("input_mode")? {
                    "file" => {
                        if !form.value("text")?.is_empty() {
                            return Err(local!(
                                form.language,
                                "本文ファイルを使うときは本文入力を消去してください",
                                "Clear the inline text when using a text file."
                            )
                            .into());
                        }
                        (
                            Some(PathBuf::from(required(form, "text_file")?)),
                            false,
                            None,
                        )
                    }
                    "inline" => {
                        if form.optional("text_file")?.is_some() {
                            return Err(local!(
                                form.language,
                                "本文を入力するときは本文ファイル欄を消去してください",
                                "Clear the text file field when entering inline text."
                            )
                            .into());
                        }
                        (None, true, Some(required(form, "text")?))
                    }
                    _ => {
                        return Err(local!(
                            form.language,
                            "本文の入力元を選択してください",
                            "Select a text input source."
                        )
                        .into());
                    }
                };
                rag(
                    form,
                    RagCommand::Ingest {
                        id: required(form, "document")?,
                        source_file: PathBuf::from(required(form, "source_file")?),
                        kind,
                        text_file,
                        text_stdin,
                        metadata_file: raw_path(form, "metadata_file")?,
                    },
                    owned,
                )
            },
        ),
        OpKind::RagStatus => (vec![db()], |form, _| rag(form, RagCommand::Status, None)),
        OpKind::RagInspect => (
            vec![db(), f("document", "文書ID", "", Text)],
            |form, _| {
                rag(
                    form,
                    RagCommand::Inspect {
                        id: required(form, "document")?,
                    },
                    None,
                )
            },
        ),
        OpKind::RagSearch => (
            vec![
                db(),
                f("query", "検索文字列", "", Text),
                f(
                    "rag_scopes",
                    "検索範囲（空=ガイドと登録資料、1行1指定）",
                    "",
                    Multiline,
                ),
                f("rag_shared", "共有資料DB（1行に名前=パス）", "", Multiline),
                f(
                    "search_mode",
                    "検索方式",
                    "keyword",
                    Choice(&["keyword", "semantic", "hybrid"]),
                ),
                limit("10"),
                cursor(),
            ],
            |form, _| {
                let mode = match form.value("search_mode")? {
                    "keyword" => SearchMode::Keyword,
                    "semantic" => SearchMode::Semantic,
                    "hybrid" => SearchMode::Hybrid,
                    _ => {
                        return Err(local!(
                            form.language,
                            "検索方式を選択してください",
                            "Select a search mode."
                        )
                        .into());
                    }
                };
                let limit = form.number("limit")?;
                if !(1..=100).contains(&limit) {
                    return Err(local!(
                        form.language,
                        "検索件数は1〜100です",
                        "The search limit must be 1 through 100."
                    )
                    .into());
                }
                rag(
                    form,
                    RagCommand::Search {
                        shared: lines(form, "rag_shared")?,
                        query: required(form, "query")?,
                        scope: lines(form, "rag_scopes")?,
                        mode,
                        limit,
                        cursor: form.optional("cursor")?,
                    },
                    None,
                )
            },
        ),
        OpKind::RagGet => (
            vec![
                db(),
                f("reference", "検索結果のref", "", Text),
                f("limit", "取得byte数", "16384", Number),
                cursor(),
            ],
            |form, _| {
                let limit_bytes = form.number("limit")?;
                if !(1..=65536).contains(&limit_bytes) {
                    return Err(local!(
                        form.language,
                        "取得byte数は1〜65536です",
                        "The read size must be 1 through 65536 bytes."
                    )
                    .into());
                }
                rag(
                    form,
                    RagCommand::Get {
                        reference: required(form, "reference")?,
                        limit_bytes,
                        cursor: form.optional("cursor")?,
                    },
                    None,
                )
            },
        ),
        // This branch builds the actual owner form; it never returns a client
        // stub or attempts a terminal/subprocess fallback.
        _ => return Form::new(operation, c),
    };
    Form {
        language: UiLanguage::Ja,
        operation,
        fields,
        build: FormBuilder::Client(build),
        selected: 0,
        conditions: Vec::new(),
        error: None,
        follows_current: false,
        help: false,
        help_scroll: std::cell::Cell::new(0),
        help_page: std::cell::Cell::new(1),
        client_confirmation: None,
        reader: std::cell::RefCell::new(popup::Reader::default()),
    }
}
fn required(form: &command_builders::Input<'_>, name: &str) -> Result<String, String> {
    let value = form.value(name)?;
    if value.is_empty() {
        Err(match form.language {
            UiLanguage::Ja => format!("{name}: 入力が必要です。F1で条件を確認してください"),
            UiLanguage::En => format!("{name}: A value is required. Press F1 for requirements."),
        })
    } else {
        Ok(value.into())
    }
}
fn raw_path(form: &command_builders::Input<'_>, name: &str) -> Result<Option<PathBuf>, String> {
    Ok(form.optional(name)?.map(PathBuf::from))
}
fn lines(form: &command_builders::Input<'_>, name: &str) -> Result<Vec<String>, String> {
    Ok(form
        .value(name)?
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}
fn bounded(
    value: usize,
    min: usize,
    max: usize,
    ja_label: &str,
    en_label: &str,
    language: UiLanguage,
) -> Result<(), String> {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(match language {
            UiLanguage::Ja => format!("{ja_label}は{min}〜{max}です"),
            UiLanguage::En => format!("{en_label} must be {min} through {max}"),
        })
    }
}
fn rag(
    form: &command_builders::Input<'_>,
    command: RagCommand,
    owned_stdin: Option<String>,
) -> Result<ClientOperation, String> {
    Ok(ClientOperation::Rag {
        options: RagOptions {
            db: raw_path(form, "db")?,
            command,
        },
        owned_stdin,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
