//! Thread-list presentation; previews use the same Markdown parser as history.
use super::popup;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use super::test_host::{Facts, TestError, TestHost};
use super::theme;
use crate::markdown::plain_preview;
use crate::thread_patch::BrowserPatch;
use crate::thread_patch::WatchSummary;
use crate::ui::text_width::UnicodeWidthStr;
use crate::ui_action::UiAction;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::ui_update::UiUpdate;
use crate::watch::{
    BrowserMode, PreparedWatchDetail, WatchActionKind, WatchActionTarget, WatchPageInfo, WatchState,
};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Paragraph, Row, Table, TableState},
};
use shellboy_protocol::command_args::ArchivedFilter;
use shellboy_protocol::thread_reply::ThreadSummary;
use std::{
    cell::{OnceCell, RefCell},
    collections::{BTreeMap, BTreeSet, VecDeque},
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;

use crate::thread_patch::ThreadDisplayTime;
use shellboy_protocol::startup::UiLanguage;
#[derive(Clone, Copy)]
enum BrowserText {
    ResyncHistory,
    Limit,
    ResyncRange,
    ResyncDisplay,
    LoadingExcerpt,
    UnsupportedAction,
    DraftCannotDelete,
    DraftCannotArchive,
    WatchControls,
    ListControls,
    ListFullKeys,
    ListKeys,
    ListCompactKeys,
    ListSmallKeys,
    Back,
    MoreKey,
    ReconfirmSelection,
    ReconfirmRows,
    Conversation,
    Cwd,
    State,
    Updated,
    MissingParent,
    Cycle,
    Reconfirm,
    UnconfirmedFilter,
    Untitled,
    WatchKeys,
    MoreCandidates,
    LoadingWatch,
    NoWork,
    Empty,
    PageLimited,
}
impl BrowserText {
    fn render(self, language: UiLanguage) -> &'static str {
        use UiLanguage::{En, Ja};
        match (language, self) {
            (En, Self::ResyncHistory) => {
                "Resyncing: list update history reached its retention limit"
            }
            (Ja, Self::ResyncHistory) => "一覧の更新履歴が保持上限に達したため再同期します",
            (En, Self::Limit) => "Display limit: 2000 conversations. Type to filter.",
            (Ja, Self::Limit) => "表示上限2000件。文字入力で絞り込んでください",
            (En, Self::ResyncRange) => "Resyncing: list update range exceeded its limit",
            (Ja, Self::ResyncRange) => "一覧の更新範囲が上限を超えたため再同期します",
            (En, Self::ResyncDisplay) => "Resyncing: conversation display limit reached",
            (Ja, Self::ResyncDisplay) => "一覧の表示上限に達したため再同期します",
            (En, Self::LoadingExcerpt) => "Loading update",
            (Ja, Self::LoadingExcerpt) => "更新を取得中",
            (En, Self::UnsupportedAction) => {
                "This action is unavailable for the current target. Review its saved state and details."
            }
            (Ja, Self::UnsupportedAction) => {
                "現在の対象はこの操作を受け付けません。表示中の保存状態と詳細を確認してください"
            }
            (En, Self::DraftCannotDelete) => {
                "Unsent drafts cannot be deleted here. Open the draft to edit its text or attachments."
            }
            (Ja, Self::DraftCannotDelete) => {
                "未送信の下書きはこの一覧から削除できません。切り替えて本文や添付を編集してください"
            }
            (En, Self::DraftCannotArchive) => {
                "Unsent drafts cannot be archived here. Send the draft first or open it to edit."
            }
            (Ja, Self::DraftCannotArchive) => {
                "未送信の下書きはアーカイブできません。送信するか、切り替えて編集してください"
            }
            (En, Self::WatchControls) => {
                "Tab: List. Ctrl+S: Confirm stopping the target Run. Alt+R: Confirm retrying recovery. Alt+O: Saved output details. Watch does not delete conversations."
            }
            (Ja, Self::WatchControls) => {
                "Tab: 一覧へ。Ctrl+S: 対象Runの停止確認。Alt+R: 復旧対象の再試行確認。Alt+O: 保存出力の詳細。監視画面では削除しません。"
            }
            (En, Self::ListControls) => {
                "Left/Right: Fold or unfold children. Ctrl+R: Reload the list. Delete / Ctrl+D: Review deletion impact (does not delete yet). On macOS use fn+delete. In confirmation, D/Space toggles descendants, Y executes, N/Esc returns to the list. Ctrl+A: Archive the selected conversation and its descendants (hidden from this list, not deleted; reversible). Ctrl+G: Switch between this list and the archived list, where Ctrl+A unarchives. A new Run on an archived conversation unarchives it."
            }
            (Ja, Self::ListControls) => {
                "←→: 子の開閉。Ctrl+R: 一覧の再取得。Delete / Ctrl+D: 削除影響と確認を開く（まだ削除しません）。macOSのDeleteはfn+deleteで入力できます。確認画面のD/Spaceで子孫も含めるか変更し、Yで実行、N/Escで一覧へ戻ります。Ctrl+A: 選択した会話と子孫をアーカイブ（一覧から隠すだけで削除しません。元に戻せます）。Ctrl+G: この一覧とアーカイブ一覧を切替え、アーカイブ一覧ではCtrl+Aで解除します。アーカイブ済みの会話で新しいRunが始まると一覧へ戻ります。"
            }
            (En, Self::ListFullKeys) => crate::ui::text_width::glyphs::select(
                "Esc Back · ↑↓ Select · Enter Open · Ctrl+D Delete · Ctrl+A {A} · Ctrl+G {G} · Tab Watch · F1 Info",
                "Esc Back | ^v Select | Enter Open | Ctrl+D Delete | Ctrl+A {A} | Ctrl+G {G} | Tab Watch | F1 Info",
            ),
            (Ja, Self::ListFullKeys) => crate::ui::text_width::glyphs::select(
                "Esc戻る ↑↓選択 Enter切替 Delete/Ctrl+D削除 Ctrl+A{A} Ctrl+G{G} Tab監視 F1会話情報",
                "Esc戻る ^v選択 Enter切替 Delete/Ctrl+D削除 Ctrl+A{A} Ctrl+G{G} Tab監視 F1会話情報",
            ),
            (En, Self::ListKeys) => crate::ui::text_width::glyphs::select(
                "Esc Back · Enter Open · Ctrl+A {A} · F1 Info\nUp/Down Select · Ctrl+D Delete · Ctrl+G {G}",
                "Esc Back | Enter Open | Ctrl+A {A} | F1 Info\nUp/Down Select | Ctrl+D Delete | Ctrl+G {G}",
            ),
            (Ja, Self::ListKeys) => crate::ui::text_width::glyphs::select(
                "Esc戻る Enter切替 Ctrl+A{A} F1情報\n↑↓選択 Delete/Ctrl+D削除 Ctrl+G{G}",
                "Esc戻る Enter切替 Ctrl+A{A} F1情報\n^v選択 Delete/Ctrl+D削除 Ctrl+G{G}",
            ),
            (En, Self::ListCompactKeys) => crate::ui::text_width::glyphs::select(
                "Esc Back · Enter Open · Ctrl+D Delete\nUp/Down Select · F1 Info",
                "Esc Back | Enter Open | Ctrl+D Delete\nUp/Down Select | F1 Info",
            ),
            (Ja, Self::ListCompactKeys) => crate::ui::text_width::glyphs::select(
                "Esc戻る Enter切替 Ctrl+D削除\n↑↓選択 ←→開閉 F1情報",
                "Esc戻る Enter切替 Ctrl+D削除\n^v選択 <>開閉 F1情報",
            ),
            (En, Self::ListSmallKeys) => crate::ui::text_width::glyphs::select(
                "Esc Back · Enter Open\nCtrl+D Delete · F1 Info",
                "Esc Back | Enter Open\nCtrl+D Delete | F1 Info",
            ),
            (Ja, Self::ListSmallKeys) => "Esc戻る Enter切替\nCtrl+D削除 F1情報",
            (En, Self::Back) => "Esc Back",
            (Ja, Self::Back) => "Esc戻る",
            (En, Self::MoreKey) => {
                crate::ui::text_width::glyphs::select(" · PgDn More", " | PgDn More")
            }
            (Ja, Self::MoreKey) => " PgDn次頁",
            (En, Self::ReconfirmSelection) => crate::ui::text_width::glyphs::select(
                " · Reconfirming selection",
                " | Reconfirming selection",
            ),
            (Ja, Self::ReconfirmSelection) => {
                crate::ui::text_width::glyphs::select(" · 選択先を再確認中", " | 選択先を再確認中")
            }
            (En, Self::ReconfirmRows) => crate::ui::text_width::glyphs::select(
                " · Reconfirming previous rows",
                " | Reconfirming previous rows",
            ),
            (Ja, Self::ReconfirmRows) => crate::ui::text_width::glyphs::select(
                " · 前回の行を再確認中",
                " | 前回の行を再確認中",
            ),
            (En, Self::Conversation) => "Conversation",
            (Ja, Self::Conversation) => "会話",
            (En, Self::Cwd) => "Working folder",
            (Ja, Self::Cwd) => "作業場所",
            (En, Self::State) => "State",
            (Ja, Self::State) => "状態",
            (En, Self::Updated) => "Updated",
            (Ja, Self::Updated) => "更新",
            (En, Self::MissingParent) => "[Parent not in this list] ",
            (Ja, Self::MissingParent) => "[親は一覧外] ",
            (En, Self::Cycle) => "[Cycle] ",
            (Ja, Self::Cycle) => "[循環] ",
            (En, Self::Reconfirm) => "[Reconfirming] ",
            (Ja, Self::Reconfirm) => "[再確認中] ",
            (En, Self::UnconfirmedFilter) => "[Filter unconfirmed] ",
            (Ja, Self::UnconfirmedFilter) => "[検索未確認] ",
            (En, Self::Untitled) => "Untitled",
            (Ja, Self::Untitled) => "名称未設定",
            (En, Self::WatchKeys) => crate::ui::text_width::glyphs::select(
                "Tab List · Enter Open · Ctrl+S Confirm stop · Alt+R Confirm retry\nAlt+O Output · Ctrl+R Refresh · PgDn More · Details: 128 visible rows",
                "Tab List | Enter Open | Ctrl+S Confirm stop | Alt+R Confirm retry\nAlt+O Output | Ctrl+R Refresh | PgDn More | Details: 128 visible rows",
            ),
            (Ja, Self::WatchKeys) => crate::ui::text_width::glyphs::select(
                "Tab 一覧 · Enter 開く · Ctrl+S 停止確認 · Alt+R 再試行確認\nAlt+O 出力詳細 · Ctrl+R 更新 · PgDn 続き · 詳細は表示128件まで",
                "Tab 一覧 | Enter 開く | Ctrl+S 停止確認 | Alt+R 再試行確認\nAlt+O 出力詳細 | Ctrl+R 更新 | PgDn 続き | 詳細は表示128件まで",
            ),
            (En, Self::MoreCandidates) => crate::ui::text_width::glyphs::select(
                "More candidates available · PgDn to inspect",
                "More candidates available | PgDn to inspect",
            ),
            (Ja, Self::MoreCandidates) => crate::ui::text_width::glyphs::select(
                "続きの候補があります · PgDnで確認",
                "続きの候補があります | PgDnで確認",
            ),
            (En, Self::LoadingWatch) => "Loading watched work.",
            (Ja, Self::LoadingWatch) => {
                crate::ui::text_width::glyphs::select("監視対象を取得中…", "監視対象を取得中.")
            }
            (En, Self::NoWork) => "No work to display",
            (Ja, Self::NoWork) => "現在表示する作業はありません",
            (En, Self::Empty) => "No conversations",
            (Ja, Self::Empty) => "会話がありません",
            (En, Self::PageLimited) => {
                "\nCandidate inspection reached its limit. Check the next page."
            }
            (Ja, Self::PageLimited) => "\n候補検査は上限まで。続きのページを確認してください。",
        }
    }
}

#[derive(Clone, Copy)]
enum BrowserMessage<'a> {
    ListTitle {
        count: usize,
        fetched: usize,
        loading: bool,
        failed: bool,
        archived: bool,
    },
    WatchTitle {
        count: usize,
        descendants: bool,
        loading: bool,
    },
    Filter {
        query: &'a str,
        error: Option<&'a str>,
        notice: Option<&'a str>,
    },
    FetchFailure(&'a str),
    ExcerptFailure(&'a str),
    FailedFooter(&'a str),
    LimitedFooter(&'a str),
    PreviousExcerpt(&'a str),
    Excerpt {
        text: &'a str,
        reason: &'a str,
    },
    UnconfirmedTitle(&'a str),
    Parent(&'a str),
    Page {
        at: &'a str,
        limited: bool,
    },
    Info {
        thread: &'a ThreadSummary,
        title: &'a str,
        phase: &'a str,
        excerpt: &'a str,
        page: &'a str,
        controls: &'a str,
    },
    Detail {
        thread: &'a ThreadSummary,
        interrupted: bool,
    },
}
impl BrowserMessage<'_> {
    fn render(self, language: UiLanguage) -> String {
        use UiLanguage::{En, Ja};
        match (language, self) {
            (
                En,
                Self::ListTitle {
                    count,
                    fetched,
                    loading,
                    failed,
                    archived,
                },
            ) => crate::ui::text_width::glyphs::formatted!(
                "{} · {count} shown / {fetched} fetched{}",
                "{} | {count} shown / {fetched} fetched{}",
                if archived {
                    "Archived conversations"
                } else {
                    "Conversations"
                },
                if loading {
                    crate::ui::text_width::glyphs::select(" · Loading", " | Loading")
                } else if failed {
                    crate::ui::text_width::glyphs::select(" · Fetch failed", " | Fetch failed")
                } else {
                    ""
                }
            ),
            (
                Ja,
                Self::ListTitle {
                    count,
                    fetched,
                    loading,
                    failed,
                    archived,
                },
            ) => crate::ui::text_width::glyphs::formatted!(
                "{} · {count}件 / 取得{fetched}件{}",
                "{} | {count}件 / 取得{fetched}件{}",
                if archived {
                    "アーカイブ済みの会話"
                } else {
                    "会話一覧"
                },
                if loading {
                    crate::ui::text_width::glyphs::select(" · 読込み中", " | 読込み中")
                } else if failed {
                    crate::ui::text_width::glyphs::select(" · 取得失敗", " | 取得失敗")
                } else {
                    ""
                }
            ),
            (
                En,
                Self::WatchTitle {
                    count,
                    descendants: true,
                    loading,
                },
            ) => match count {
                1 => crate::ui::text_width::glyphs::formatted!(
                    "Descendant Watch · 1 conversation{}",
                    "Descendant Watch | 1 conversation{}",
                    if loading {
                        crate::ui::text_width::glyphs::select(" · Loading", " | Loading")
                    } else {
                        ""
                    }
                ),
                _ => crate::ui::text_width::glyphs::formatted!(
                    "Descendant Watch · {count} conversations{}",
                    "Descendant Watch | {count} conversations{}",
                    if loading {
                        crate::ui::text_width::glyphs::select(" · Loading", " | Loading")
                    } else {
                        ""
                    }
                ),
            },
            (
                En,
                Self::WatchTitle {
                    count,
                    descendants: false,
                    loading,
                },
            ) => match count {
                1 => crate::ui::text_width::glyphs::formatted!(
                    "Work Watch · 1 conversation{}",
                    "Work Watch | 1 conversation{}",
                    if loading {
                        crate::ui::text_width::glyphs::select(" · Loading", " | Loading")
                    } else {
                        ""
                    }
                ),
                _ => crate::ui::text_width::glyphs::formatted!(
                    "Work Watch · {count} conversations{}",
                    "Work Watch | {count} conversations{}",
                    if loading {
                        crate::ui::text_width::glyphs::select(" · Loading", " | Loading")
                    } else {
                        ""
                    }
                ),
            },
            (
                Ja,
                Self::WatchTitle {
                    count,
                    descendants: true,
                    loading,
                },
            ) => crate::ui::text_width::glyphs::formatted!(
                "子孫の監視 · {count}件{}",
                "子孫の監視 | {count}件{}",
                if loading {
                    crate::ui::text_width::glyphs::select(" · 読込み中", " | 読込み中")
                } else {
                    ""
                }
            ),
            (
                Ja,
                Self::WatchTitle {
                    count,
                    descendants: false,
                    loading,
                },
            ) => crate::ui::text_width::glyphs::formatted!(
                "作業の監視 · {count}件{}",
                "作業の監視 | {count}件{}",
                if loading {
                    crate::ui::text_width::glyphs::select(" · 読込み中", " | 読込み中")
                } else {
                    ""
                }
            ),
            (
                En,
                Self::Filter {
                    query,
                    error: Some(error),
                    ..
                },
            ) => crate::ui::text_width::glyphs::formatted!(
                "Fetch failed: {error} · Filter > {query}",
                "Fetch failed: {error} | Filter > {query}"
            ),
            (
                Ja,
                Self::Filter {
                    query,
                    error: Some(error),
                    ..
                },
            ) => crate::ui::text_width::glyphs::formatted!(
                "取得失敗 {error} · 検索 > {query}",
                "取得失敗 {error} | 検索 > {query}"
            ),
            (
                En,
                Self::Filter {
                    query,
                    notice: Some(notice),
                    ..
                },
            ) => crate::ui::text_width::glyphs::formatted!(
                "{notice} · Filter > {query}",
                "{notice} | Filter > {query}"
            ),
            (
                Ja,
                Self::Filter {
                    query,
                    notice: Some(notice),
                    ..
                },
            ) => crate::ui::text_width::glyphs::formatted!(
                "{notice} · 検索 > {query}",
                "{notice} | 検索 > {query}"
            ),
            (En, Self::Filter { query, .. }) => format!("Filter > {query}"),
            (Ja, Self::Filter { query, .. }) => format!("検索 > {query}"),
            (En, Self::ExcerptFailure(error)) => format!("Fetch failed: {error}"),
            (Ja, Self::ExcerptFailure(error)) => format!("取得失敗: {error}"),
            (En, Self::FetchFailure(error)) => format!("List refresh failed: {error}"),
            (Ja, Self::FetchFailure(error)) => format!("一覧の更新に失敗: {error}"),
            (En, Self::FailedFooter(error)) => {
                crate::ui::text_width::glyphs::formatted!(
                    "Fetch failed · Esc Back\nCtrl+R Refresh · {error}",
                    "Fetch failed | Esc Back\nCtrl+R Refresh | {error}"
                )
            }
            (Ja, Self::FailedFooter(error)) => {
                crate::ui::text_width::glyphs::formatted!(
                    "取得失敗 · Esc戻る\nCtrl+R再取得 · {error}",
                    "取得失敗 | Esc戻る\nCtrl+R再取得 | {error}"
                )
            }
            (En, Self::LimitedFooter(error)) => crate::ui::text_width::glyphs::formatted!(
                "Esc Back · {error}",
                "Esc Back | {error}"
            ),
            (Ja, Self::LimitedFooter(error)) => {
                crate::ui::text_width::glyphs::formatted!("Esc戻る · {error}", "Esc戻る | {error}")
            }
            (En, Self::PreviousExcerpt(text)) => {
                format!("Previous display (reconfirming selection)\n{text}")
            }
            (Ja, Self::PreviousExcerpt(text)) => format!("前回の表示（選択先を再確認中）\n{text}"),
            (En, Self::Excerpt { text: "", reason }) => crate::ui::text_width::glyphs::formatted!(
                "Excerpt unavailable · {reason}",
                "Excerpt unavailable | {reason}"
            ),
            (Ja, Self::Excerpt { text: "", reason }) => crate::ui::text_width::glyphs::formatted!(
                "抜粋は未取得 · {reason}",
                "抜粋は未取得 | {reason}"
            ),
            (En, Self::Excerpt { text, reason }) => {
                crate::ui::text_width::glyphs::formatted!(
                    "Previous excerpt (not updated) · {reason}\n{text}",
                    "Previous excerpt (not updated) | {reason}\n{text}"
                )
            }
            (Ja, Self::Excerpt { text, reason }) => {
                crate::ui::text_width::glyphs::formatted!(
                    "以前の抜粋（未更新） · {reason}\n{text}",
                    "以前の抜粋（未更新） | {reason}\n{text}"
                )
            }
            (En, Self::UnconfirmedTitle(title)) => format!("{title} (filter match unconfirmed)"),
            (Ja, Self::UnconfirmedTitle(title)) => format!("{title}（検索条件との一致は未確認）"),
            (En, Self::Parent(title)) => format!("Parent {title}"),
            (Ja, Self::Parent(title)) => format!("親 {title}"),
            (En, Self::Page { at, limited }) => format!(
                "\nCandidate page read: {at} (row state updates through later notifications){}",
                if limited {
                    BrowserText::PageLimited.render(En)
                } else {
                    ""
                }
            ),
            (Ja, Self::Page { at, limited }) => format!(
                "\n候補ページ取得: {at}（行の現在状態は後続通知で更新）{}",
                if limited {
                    BrowserText::PageLimited.render(Ja)
                } else {
                    ""
                }
            ),
            (
                En,
                Self::Info {
                    thread,
                    title,
                    phase,
                    excerpt,
                    page,
                    controls,
                },
            ) => format!(
                "Conversation ID: {}\nTitle: {title}\nWorking folder: {}\nParent conversation: {}\nState: {phase}\nNative state: {}\nLatest Run stop reason: {}\nUpdated: {}{}\n\n{excerpt}{page}\n\n{controls}\nType / Backspace to filter.",
                thread.thread_id,
                thread.cwd,
                thread.parent_thread_id.as_deref().unwrap_or("root"),
                thread.state,
                thread.latest_run_stop_reason.as_deref().unwrap_or("none"),
                thread.updated_at,
                thread
                    .archived_at
                    .as_deref()
                    .map(|at| format!("\nArchived: {at}"))
                    .unwrap_or_default()
            ),
            (
                Ja,
                Self::Info {
                    thread,
                    title,
                    phase,
                    excerpt,
                    page,
                    controls,
                },
            ) => format!(
                "会話ID: {}\nタイトル: {title}\n作業フォルダー: {}\n親の会話: {}\n状態: {phase}\nNative state: {}\nLatest Run stop reason: {}\n更新日時: {}{}\n\n{excerpt}{page}\n\n{controls}文字入力/Backspaceは絞り込みです。",
                thread.thread_id,
                thread.cwd,
                thread.parent_thread_id.as_deref().unwrap_or("root"),
                thread.state,
                thread.latest_run_stop_reason.as_deref().unwrap_or("none"),
                thread.updated_at,
                thread
                    .archived_at
                    .as_deref()
                    .map(|at| format!("\nアーカイブ日時: {at}"))
                    .unwrap_or_default()
            ),
            (
                En,
                Self::Detail {
                    thread,
                    interrupted,
                },
            ) => crate::ui::text_width::glyphs::formatted!(
                "{}ID {} · Parent {} · {}{}{}",
                "{}ID {} | Parent {} | {}{}{}",
                thread
                    .revisit
                    .as_ref()
                    .and_then(crate::presentation::revisit_label)
                    .map(|label| crate::ui::text_width::glyphs::formatted!(
                        "{label} · ",
                        "{label} | "
                    ))
                    .unwrap_or_default(),
                one_line(&thread.thread_id),
                thread
                    .parent_thread_id
                    .as_deref()
                    .map(one_line)
                    .unwrap_or_else(|| "none".into()),
                one_line(activity_label(thread, language)),
                format_reply_waits(
                    thread.awaiting_named_count,
                    thread.awaiting_named_count_exact,
                    thread.awaiting_thread_count,
                    language
                ),
                if interrupted {
                    crate::ui::text_width::glyphs::select(
                        " · Interrupted by app exit",
                        " | Interrupted by app exit",
                    )
                } else {
                    ""
                }
            ),
            (
                Ja,
                Self::Detail {
                    thread,
                    interrupted,
                },
            ) => crate::ui::text_width::glyphs::formatted!(
                "{}ID {} · 親 {} · {}{}{}",
                "{}ID {} | 親 {} | {}{}{}",
                thread
                    .revisit
                    .as_ref()
                    .and_then(crate::presentation::revisit_label)
                    .map(|label| crate::ui::text_width::glyphs::formatted!(
                        "{label} · ",
                        "{label} | "
                    ))
                    .unwrap_or_default(),
                one_line(&thread.thread_id),
                thread
                    .parent_thread_id
                    .as_deref()
                    .map(one_line)
                    .unwrap_or_else(|| "なし".into()),
                one_line(activity_label(thread, language)),
                format_reply_waits(
                    thread.awaiting_named_count,
                    thread.awaiting_named_count_exact,
                    thread.awaiting_thread_count,
                    language
                ),
                if interrupted {
                    crate::ui::text_width::glyphs::select(
                        " · アプリ終了による中断",
                        " | アプリ終了による中断",
                    )
                } else {
                    ""
                }
            ),
        }
    }
}

const FILTER_DELAY: Duration = Duration::from_millis(150);

#[derive(Clone, PartialEq, Eq)]
struct PresentationScope {
    mode: BrowserMode,
    archived: ArchivedFilter,
    root: Option<String>,
    filter: String,
}

struct CachedScope {
    key: PresentationScope,
    rows: Vec<(String, String)>,
    touched: Instant,
}

impl CachedScope {
    fn bytes(&self) -> usize {
        self.key.filter.capacity()
            + self.key.root.as_ref().map_or(0, String::capacity)
            + self.rows.capacity() * std::mem::size_of::<(String, String)>()
            + self
                .rows
                .iter()
                .map(|(id, title)| id.capacity() + title.capacity())
                .sum::<usize>()
    }
}

#[derive(Default)]
pub(super) struct ThreadBrowser {
    scope_cache: Vec<CachedScope>,
    presenting_cached: bool,
    current_rows_confirmed: bool,
    language: UiLanguage,
    paint: std::cell::Cell<Option<popup::PaintBounds>>,
    collapsed: BTreeSet<String>,
    mode: BrowserMode,
    /// List mode only: which archived Threads the list shows (the TUI uses Exclude or Only).
    archived: ArchivedFilter,
    descendant_root: Option<String>,
    descendant_count: Option<crate::selected_lineage::DescendantCount>,
    descendant_status: Option<String>,
    watch: RefCell<WatchState>,
    watch_summaries: BTreeMap<String, WatchSummary>,
    watch_scope_ids: BTreeSet<String>,
    watch_visible_ids: RefCell<Vec<String>>,
    watch_page_anchor: Option<(Option<String>, Option<usize>)>,
    watch_page_info: Option<WatchPageInfo>,
    display_times: BTreeMap<String, ThreadDisplayTime>,
    items: Vec<ThreadSummary>,
    visible: bool,
    selected: usize,
    filter: String,
    next_cursor: Option<String>,
    loading: bool,
    error: Option<String>,
    patch_error: Option<String>,
    notice: Option<String>,
    notice_en: Option<String>,
    unknown_archive_operations: VecDeque<String>,
    older_archive_operations_omitted: bool,
    notice_seen: std::cell::Cell<bool>,
    preferred: Option<String>,
    preferred_screen: Option<usize>,
    reconfirming_row: Option<String>,
    generation: u64,
    page_read_sequence: u64,
    complete_page_sequence: Option<u64>,
    row_versions: BTreeMap<String, (u64, bool)>,
    patch_overlay: BTreeSet<String>,
    limited_titles: BTreeSet<String>,
    stale_excerpts: BTreeSet<String>,
    excerpt_error: Option<(String, String)>,
    observed_scope: Option<BrowserObservation>,
    filter_deadline: Option<Instant>,
    tree: OnceCell<TreeCache>,
    tree_revision: u64,
    table_state: RefCell<TableState>,
    table_body_rows: std::cell::Cell<usize>,
    #[cfg(test)]
    tree_rebuilds: std::cell::Cell<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BrowserObservation {
    generation: u64,
    filter: String,
    selected: Option<String>,
    visible: bool,
    mode: BrowserMode,
    root: Option<String>,
    detail_ids: Vec<String>,
    detail_parent_ids: Vec<String>,
}
pub(super) enum ThreadOutcome<C> {
    None,
    Load(Box<UiAction<C>>),
    Open(String),
    Delete(String),
    /// Archive (`true`) or unarchive (`false`) a Thread and its descendants.
    Archive(String, bool),
    Info(String),
    WatchAction(WatchActionTarget),
}

struct TreeRow {
    index: usize,
    ancestors: Vec<bool>,
    depth: usize,
    last: bool,
    missing_parent: bool,
    cycle: bool,
    children: bool,
}

struct TreeCache {
    rows: Vec<TreeRow>,
    visible: Vec<usize>,
    positions: Vec<Option<usize>>,
    ids: BTreeMap<String, usize>,
    revision: u64,
}

impl ThreadBrowser {
    pub fn set_language(&mut self, language: UiLanguage) {
        self.language = language;
        self.watch.get_mut().set_language(language);
    }

    fn invalidate_tree(&mut self) {
        // Cached ordering is not painted geometry. A metadata patch and its
        // detail facts may arrive together before the next frame; the existing
        // on-screen IDs remain consumers until that frame replaces them.
        self.tree_revision = self.tree_revision.wrapping_add(1);
        self.tree.take();
    }
    fn selected_position(&self) -> Option<usize> {
        self.tree().positions.get(self.selected).copied().flatten()
    }
    fn selected_screen_row(&self) -> usize {
        self.selected_position()
            .unwrap_or(0)
            .saturating_sub(self.table_state.borrow().offset())
    }
    fn restore_screen_row(&self, screen_row: usize) {
        let position = self.selected_position();
        let mut state = self.table_state.borrow_mut();
        state.select(position);
        *state.offset_mut() = position.unwrap_or(0).saturating_sub(screen_row);
    }
    pub fn items(&self) -> &[ThreadSummary] {
        &self.items
    }
    /// A display-only name from the existing Threads list or its retained preview.
    pub(super) fn known_title(&self, id: &str) -> Option<String> {
        self.items
            .iter()
            .find(|row| row.thread_id == id)
            .map(|row| one_line(&row.title))
            .or_else(|| {
                self.scope_cache
                    .iter()
                    .filter_map(|scope| {
                        scope
                            .rows
                            .iter()
                            .find(|(key, _)| key == id)
                            .map(|(_, title)| (scope.touched, title))
                    })
                    .max_by_key(|(touched, _)| *touched)
                    .map(|(_, title)| title.clone())
            })
            .filter(|title| !title.is_empty())
    }
    pub fn visible(&self) -> bool {
        self.visible
    }
    pub fn selected(&self) -> usize {
        self.selected
    }
    pub fn filter(&self) -> &str {
        &self.filter
    }
    pub fn next_cursor(&self) -> Option<&str> {
        self.next_cursor.as_deref()
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    fn presentation_scope(&self) -> PresentationScope {
        PresentationScope {
            mode: self.mode,
            archived: self.archived,
            root: self
                .descendant_root
                .clone()
                .filter(|_| self.mode == BrowserMode::Watch),
            filter: self.filter.clone(),
        }
    }
    fn remember_scope_rows(&mut self) {
        if !self.visible || !self.current_rows_confirmed {
            return;
        }
        let key = self.presentation_scope();
        self.scope_cache.retain(|entry| entry.key != key);
        let rows = self
            .rows()
            .iter()
            .filter_map(|row| self.items.get(row.index))
            .filter(|row| !row.thread_id.starts_with("draft:"))
            .map(|row| (row.thread_id.clone(), one_line(&row.title)))
            .collect();
        self.scope_cache.push(CachedScope {
            key,
            rows,
            touched: Instant::now(),
        });
    }
    fn restore_scope_rows(&mut self) {
        let key = self.presentation_scope();
        self.presenting_cached = false;
        if let Some(entry) = self.scope_cache.iter_mut().find(|entry| entry.key == key) {
            entry.touched = Instant::now();
            self.presenting_cached = !entry.rows.is_empty();
        }
        if self.presenting_cached {
            // Cached rows never enter the action or observation tables.
            self.items = Vec::new();
            self.watch_summaries.clear();
            self.watch_scope_ids.clear();
            self.display_times.clear();
            self.selected = 0;
            self.invalidate_tree();
        }
    }
    fn preview_rows(&self) -> Option<&CachedScope> {
        self.presenting_cached
            .then(|| self.presentation_scope())
            .and_then(|key| self.scope_cache.iter().find(|entry| entry.key == key))
    }
    pub(super) fn cached_scope_bytes<H: super::Host>(&self) -> (usize, usize) {
        use std::mem::size_of;
        let active = self.items.capacity() * size_of::<ThreadSummary>()
            + self
                .items
                .iter()
                .map(|row| {
                    [
                        &row.thread_id,
                        &row.title,
                        &row.cwd,
                        &row.state,
                        &row.updated_at,
                        &row.excerpt,
                    ]
                    .into_iter()
                    .chain(row.parent_thread_id.iter())
                    .chain(row.created_at.iter())
                    .chain(row.archived_at.iter())
                    .chain(row.latest_run_stop_reason.iter())
                    .chain(row.awaiting_named_oldest_at.iter())
                    .chain(row.tags.iter())
                    .map(String::capacity)
                    .sum::<usize>()
                        + row.tags.capacity() * size_of::<String>()
                        + row
                            .last_input
                            .iter()
                            .chain(row.last_end_message.iter())
                            .map(H::json_retained_bytes)
                            .sum::<usize>()
                })
                .sum::<usize>();
        let active = active
            + self
                .watch_summaries
                .iter()
                .map(|(key, summary)| {
                    key.capacity()
                        + size_of::<(String, WatchSummary)>()
                        + 64
                        + crate::thread_patch::watch_summary_bytes(summary)
                })
                .sum::<usize>()
            + self.watch.borrow().summary_bytes();
        (
            active
                + self.scope_cache.capacity() * size_of::<CachedScope>()
                + self
                    .scope_cache
                    .iter()
                    .map(CachedScope::bytes)
                    .sum::<usize>(),
            active
                + self
                    .preview_rows()
                    .map_or(0, |entry| size_of::<CachedScope>() + entry.bytes()),
        )
    }
    pub(super) fn oldest_scope(&self) -> Option<Instant> {
        let pin = self.preview_rows().map(|entry| &entry.key);
        self.scope_cache
            .iter()
            .filter(|entry| Some(&entry.key) != pin)
            .map(|entry| entry.touched)
            .min()
    }
    pub(super) fn evict_oldest_scope(&mut self) -> Option<usize> {
        let oldest = self.oldest_scope()?;
        let pin = self.preview_rows().map(|entry| entry.key.clone());
        let index = self
            .scope_cache
            .iter()
            .position(|entry| entry.touched == oldest && Some(&entry.key) != pin.as_ref())?;
        let before = self.scope_cache.capacity();
        let bytes = self.scope_cache.swap_remove(index).bytes();
        self.scope_cache.shrink_to_fit();
        Some(bytes + (before - self.scope_cache.capacity()) * std::mem::size_of::<CachedScope>())
    }
    pub fn close(&mut self) {
        if !self.visible {
            return;
        }
        self.remember_scope_rows();
        self.presenting_cached = false;
        self.current_rows_confirmed = false;
        self.generation = self.generation.wrapping_add(1);
        self.reset_patch_evidence();
        self.next_cursor = None;
        self.items = Vec::new();
        self.watch_summaries.clear();
        self.watch_scope_ids.clear();
        self.display_times.clear();
        self.invalidate_tree();
        self.visible = false;
        self.filter_deadline = None;
        self.watch.get_mut().close();
        self.watch_visible_ids.get_mut().clear();
    }
    fn invalidate(&mut self, cursor: Option<String>) {
        self.current_rows_confirmed = false;
        self.next_cursor = cursor;
        self.watch_page_info = None;
        self.generation = self.generation.wrapping_add(1);
        self.watch
            .get_mut()
            .begin_generation(self.generation, false);
        self.watch_visible_ids.get_mut().clear();
        self.reset_patch_evidence();
        self.loading = true;
        self.error = None;
        self.notice = None;
        self.notice_en = None;
    }
    fn begin<C>(&mut self, cursor: Option<String>) -> UiAction<C> {
        self.filter_deadline = None;
        if cursor.is_none() {
            self.invalidate(None);
        } else {
            self.loading = true;
            self.error = None;
            self.notice = None;
            self.notice_en = None;
        }
        self.request(cursor)
    }
    pub(super) fn take_filter_request<C>(&mut self, now: Instant) -> Option<UiAction<C>> {
        if !self.visible
            || self
                .observed_scope
                .as_ref()
                .is_some_and(|scope| !scope.visible)
            || self.filter_deadline.is_none_or(|deadline| now < deadline)
        {
            return None;
        }
        self.filter_deadline = None;
        Some(self.request(self.next_cursor.clone()))
    }
    pub(super) fn filter_wait(&self, now: Instant) -> Option<Duration> {
        if !self.visible
            || self
                .observed_scope
                .as_ref()
                .is_some_and(|scope| !scope.visible)
        {
            return None;
        }
        self.filter_deadline
            .map(|deadline| deadline.saturating_duration_since(now))
    }
    fn request<C>(&self, cursor: Option<String>) -> UiAction<C> {
        UiAction::LoadThreads {
            cursor,
            filter: self.filter.clone(),
            generation: self.generation,
            mode: self.mode,
            archived: self.archived,
            descendant_root: self.descendant_root().map(str::to_owned),
        }
    }
    pub fn mode(&self) -> BrowserMode {
        self.mode
    }
    /// The richest key line whose archive-aware text really fits `footer_width`;
    /// templates are measured after the view's labels are substituted.
    fn list_footer_keys(&self, footer_width: usize) -> String {
        let fits =
            |text: &str| text.lines().map(|line| line.width()).max().unwrap_or(0) <= footer_width;
        [
            BrowserText::ListFullKeys,
            BrowserText::ListKeys,
            BrowserText::ListCompactKeys,
            BrowserText::ListSmallKeys,
        ]
        .into_iter()
        .map(|text| self.archive_key_labels(text.render(self.language)))
        .find(|text| fits(text))
        .unwrap_or_else(|| BrowserText::Back.render(self.language).to_owned())
    }
    /// Name the keys for the current view: archive/unarchive and where Ctrl+G goes.
    fn archive_key_labels(&self, keys: &str) -> String {
        let (archive, switch) = match (self.archived == ArchivedFilter::Only, self.language) {
            (false, UiLanguage::En) => ("Archive", "Archived"),
            (true, UiLanguage::En) => ("Unarchive", "List"),
            (false, UiLanguage::Ja) => ("アーカイブ", "アーカイブ一覧"),
            (true, UiLanguage::Ja) => ("アーカイブ解除", "会話一覧"),
        };
        keys.replace("{A}", archive).replace("{G}", switch)
    }
    pub fn archived(&self) -> ArchivedFilter {
        self.archived
    }
    fn retain_unknown_archive(&mut self, id: &str) {
        if self
            .unknown_archive_operations
            .iter()
            .any(|saved| saved == id)
        {
            return;
        }
        // Keep a full burst of command completions. Across bursts, disclose eviction.
        if self.unknown_archive_operations.len() == crate::action_channel::COMMAND_CAPACITY {
            self.unknown_archive_operations.pop_front();
            self.older_archive_operations_omitted = true;
        }
        self.unknown_archive_operations.push_back(id.to_owned());
    }

    fn archive_receipt_details(&self) -> Option<String> {
        if self.unknown_archive_operations.is_empty() {
            return None;
        }
        let mut details = super::i18n::local!(
            self.language,
            "未確認のアーカイブ操作: 再操作の前に照会してください",
            "Unknown archive outcomes: look up each request before retrying"
        )
        .to_owned();
        if self.older_archive_operations_omitted {
            details.push('\n');
            details.push_str(super::i18n::local!(
                self.language,
                "古い未確認の照会IDは表示上限により省略されています",
                "Older unknown request IDs are omitted due to the display limit"
            ));
        }
        for id in &self.unknown_archive_operations {
            details.push('\n');
            details.push_str(id);
        }
        Some(details)
    }

    /// Localized outcome of an archive or unarchive key, shown as the list notice.
    pub fn archive_result<H: super::Host>(
        &mut self,
        archive: bool,
        result: Result<usize, H::Error>,
    ) {
        let (ja, en) = match (archive, result) {
            (true, Ok(0)) => (
                "既にアーカイブ済みです".to_owned(),
                "Already archived".to_owned(),
            ),
            (true, Ok(count)) => (
                format!(
                    "{count}件の会話をアーカイブしました（削除ではありません）。Ctrl+Gで一覧を切り替え、Ctrl+Aで解除できます"
                ),
                format!(
                    "Archived {count} conversation(s); nothing was deleted. Ctrl+G switches lists and Ctrl+A unarchives"
                ),
            ),
            (false, Ok(0)) => (
                "既にアーカイブされていません".to_owned(),
                "Already not archived".to_owned(),
            ),
            (false, Ok(count)) => (
                format!("{count}件の会話のアーカイブを解除しました"),
                format!("Unarchived {count} conversation(s)"),
            ),
            (_, Err(ref error)) if let Some(operation) = H::unknown_archive(error) => {
                if let Some(id) = operation {
                    self.retain_unknown_archive(id);
                }
                (
                    "結果は未確認です (F1で照会ID)".to_owned(),
                    "Archive outcome unknown (F1 for ID)".to_owned(),
                )
            }
            (true, Err(error)) => (
                format!("アーカイブできませんでした: {error}"),
                format!("Could not archive: {error}"),
            ),
            (false, Err(error)) => (
                format!("アーカイブを解除できませんでした: {error}"),
                format!("Could not unarchive: {error}"),
            ),
        };
        self.notice = Some(ja);
        self.notice_en = Some(en);
        self.notice_seen.set(false);
    }
    pub fn set_descendant_count(
        &mut self,
        count: Option<crate::selected_lineage::DescendantCount>,
    ) {
        self.descendant_count = count;
    }
    pub fn set_descendant_status(&mut self, status: Option<String>) {
        self.descendant_status = status;
    }
    pub fn descendant_root(&self) -> Option<&str> {
        if self.mode == BrowserMode::Watch {
            self.descendant_root.as_deref()
        } else {
            None
        }
    }
    pub fn open_watch<C>(
        &mut self,
        filter: String,
        root: Option<String>,
        preferred: Option<String>,
    ) -> UiAction<C> {
        self.open_scope(BrowserMode::Watch, filter, root, vec![], preferred)
    }
    pub fn open<C>(
        &mut self,
        filter: String,
        drafts: Vec<ThreadSummary>,
        preferred: Option<String>,
    ) -> UiAction<C> {
        self.open_scope(BrowserMode::List, filter, None, drafts, preferred)
    }
    fn open_scope<C>(
        &mut self,
        mode: BrowserMode,
        filter: String,
        root: Option<String>,
        drafts: Vec<ThreadSummary>,
        preferred: Option<String>,
    ) -> UiAction<C> {
        self.remember_scope_rows();
        self.watch.get_mut().close();
        self.visible = true;
        self.mode = mode;
        self.archived = ArchivedFilter::Exclude;
        self.descendant_root = root;
        self.watch_visible_ids.get_mut().clear();
        self.watch_scope_ids.clear();
        self.filter = filter;
        self.preferred = preferred;
        self.preferred_screen = None;
        self.reconfirming_row = None;
        self.items = drafts;
        self.selected = 0;
        self.invalidate_tree();
        *self.table_state.get_mut() = TableState::default();
        self.table_body_rows.set(0);
        // Reopening must retain a deletion outcome that arrived while closed.
        // Filtering/paging still clears it through normal invalidation.
        let notice = self.notice.take().filter(|_| !self.notice_seen.get());
        let notice_en = self.notice_en.take().filter(|_| notice.is_some());
        let action = self.begin(None);
        self.restore_scope_rows();
        self.watch.get_mut().begin_generation(self.generation, true);
        self.notice = notice;
        self.notice_en = notice_en;
        action
    }
    pub fn failed(&mut self, generation: u64, error: String) {
        if generation == self.generation {
            self.loading = false;
            self.filter_deadline = None;
            self.error = Some(error);
        }
    }
    pub fn notice(&mut self, message: String) {
        self.notice = Some(message);
        self.notice_en = None;
        self.notice_seen.set(false);
    }

    fn notice_for_language(&self) -> Option<&str> {
        if self.language == shellboy_protocol::startup::UiLanguage::En {
            self.notice_en.as_deref().or(self.notice.as_deref())
        } else {
            self.notice.as_deref()
        }
    }
    /// Apply confirmed deletion facts without accepting an older list response
    /// that could put a removed row back. Preserve filtering and pagination.
    pub fn remove_deleted(&mut self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        let deleted: BTreeSet<_> = ids.iter().map(String::as_str).collect();
        for entry in &mut self.scope_cache {
            entry.rows.retain(|(id, _)| !deleted.contains(id.as_str()));
        }
        let position = self.selected_position().unwrap_or(0);
        let screen_row = self.selected_screen_row();
        let surviving_selection = self
            .items
            .get(self.selected)
            .filter(|thread| !deleted.contains(thread.thread_id.as_str()))
            .map(|thread| thread.thread_id.clone());
        let refresh_filter = self.visible && (self.loading || self.filter_deadline.is_some());
        self.generation = self.generation.wrapping_add(1);
        self.reset_patch_evidence();
        self.filter_deadline = refresh_filter.then(Instant::now);
        self.loading = refresh_filter;
        self.error = None;
        self.notice = None;
        self.notice_en = None;
        if self
            .preferred
            .as_ref()
            .is_some_and(|id| deleted.contains(id.as_str()))
        {
            self.clear_preferred();
        }
        if self
            .reconfirming_row
            .as_ref()
            .is_some_and(|id| deleted.contains(id.as_str()))
        {
            self.reconfirming_row = None;
        }
        self.items
            .retain(|thread| !deleted.contains(thread.thread_id.as_str()));
        let retained = self.items.iter().map(|row| row.thread_id.clone()).collect();
        self.watch
            .get_mut()
            .begin_generation(self.generation, false);
        self.watch.get_mut().prune_to(&retained);
        if !self.visible {
            self.watch.get_mut().close();
        }
        self.watch_summaries
            .retain(|id, _| !deleted.contains(id.as_str()));
        self.watch_scope_ids
            .retain(|id| !deleted.contains(id.as_str()));
        self.watch_visible_ids.get_mut().clear();
        self.watch_page_anchor = None;
        self.collapsed.retain(|id| !deleted.contains(id.as_str()));
        self.display_times
            .retain(|id, _| !deleted.contains(id.as_str()));
        self.invalidate_tree();
        let visible = self.visible_indices();
        self.selected = surviving_selection
            .and_then(|id| self.tree().ids.get(&id).copied())
            .filter(|index| visible.contains(index))
            .or_else(|| {
                visible
                    .get(position.min(visible.len().saturating_sub(1)))
                    .copied()
            })
            .unwrap_or(0);
        self.restore_screen_row(screen_row);
    }
    #[allow(clippy::too_many_arguments)]
    pub fn apply(
        &mut self,
        generation: u64,
        read_sequence: u64,
        requested_cursor: Option<String>,
        items: Vec<ThreadSummary>,
        display_times: Vec<ThreadDisplayTime>,
        next_cursor: Option<String>,
        drafts: Vec<ThreadSummary>,
        active: Option<String>,
    ) -> bool {
        if generation != self.generation
            || read_sequence < self.page_read_sequence
            || (requested_cursor.is_some() && requested_cursor != self.next_cursor)
        {
            return false;
        }
        if requested_cursor.is_none() {
            self.presenting_cached = false;
            self.current_rows_confirmed = true;
            let key = self.presentation_scope();
            self.scope_cache.retain(|entry| entry.key != key);
            self.scope_cache.shrink_to_fit();
        }
        if self.mode == BrowserMode::Watch {
            let id = self.preferred.clone().or_else(|| {
                self.items
                    .get(self.selected)
                    .map(|row| row.thread_id.clone())
            });
            self.watch_page_anchor = Some((
                id,
                self.preferred_screen
                    .or_else(|| self.selected_position().map(|_| self.selected_screen_row())),
            ));
        }
        let preferred = self.preferred.clone();
        let selected = preferred.clone().or_else(|| {
            self.items
                .get(self.selected)
                .map(|t| t.thread_id.clone())
                .or(active)
        });
        // An initial preferred selection has no previously displayed row to
        // anchor. Starting it at the top would hide earlier rows unnecessarily.
        let screen_row = self.preferred_screen.or_else(|| {
            self.items
                .get(self.selected)
                .filter(|thread| selected.as_deref() == Some(thread.thread_id.as_str()))
                .and_then(|_| self.selected_position())
                .map(|_| self.selected_screen_row())
        });
        let matched_preferred = preferred.as_ref().is_some_and(|id| {
            items
                .iter()
                .chain(drafts.iter())
                .any(|row| &row.thread_id == id)
                && self
                    .row_versions
                    .get(id)
                    .is_none_or(|(sequence, present)| *present && *sequence <= read_sequence)
        });
        let exhaustive =
            self.mode == BrowserMode::List && requested_cursor.is_none() && next_cursor.is_none();
        if exhaustive {
            if preferred.as_ref().is_some_and(|id| {
                !items
                    .iter()
                    .chain(drafts.iter())
                    .any(|row| &row.thread_id == id)
                    && !self
                        .row_versions
                        .get(id)
                        .is_some_and(|(sequence, present)| *present && *sequence > read_sequence)
            }) {
                self.clear_preferred();
            }
            if self.reconfirming_row.as_ref().is_some_and(|id| {
                !items
                    .iter()
                    .chain(drafts.iter())
                    .any(|row| &row.thread_id == id)
                    && !self
                        .row_versions
                        .get(id)
                        .is_some_and(|(sequence, present)| *present && *sequence > read_sequence)
            }) {
                self.reconfirming_row = None;
            }
            let returned = items
                .iter()
                .map(|row| row.thread_id.as_str())
                .collect::<BTreeSet<_>>();
            for (id, (sequence, present)) in &mut self.row_versions {
                if *sequence <= read_sequence && !returned.contains(id.as_str()) {
                    *sequence = read_sequence;
                    *present = false;
                }
            }
            self.complete_page_sequence = Some(
                self.complete_page_sequence
                    .map_or(read_sequence, |old| old.max(read_sequence)),
            );
            self.patch_overlay.retain(|id| {
                self.row_versions
                    .get(id)
                    .is_some_and(|(_, present)| *present)
            });
        }
        if requested_cursor.is_none() {
            self.items.retain(|row| {
                row.thread_id.starts_with("draft:")
                    || self.patch_overlay.contains(&row.thread_id)
                    || self.preferred.as_deref() == Some(row.thread_id.as_str())
                    || self.reconfirming_row.as_deref() == Some(row.thread_id.as_str())
                    || (!exhaustive
                        && self.watch.borrow().retains(&row.thread_id)
                        && shellboy_protocol::thread_filter::matches_filter(
                            &row.thread_id,
                            &row.title,
                            &row.cwd,
                            &self.filter,
                        ))
            });
        }
        let mut positions: BTreeMap<_, _> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, t)| (t.thread_id.clone(), i))
            .collect();
        for item in items.into_iter().chain(drafts) {
            if !item.thread_id.starts_with("draft:") {
                if self
                    .row_versions
                    .get(&item.thread_id)
                    .is_some_and(|(sequence, present)| {
                        *sequence > read_sequence || (!present && *sequence >= read_sequence)
                    })
                {
                    continue;
                }
                if !self.row_versions.contains_key(&item.thread_id)
                    && self.row_versions.len() >= 2000
                {
                    self.resync(
                        generation,
                        BrowserText::ResyncHistory.render(self.language).into(),
                    );
                    return false;
                }
                if self.reconfirming_row.as_deref() == Some(item.thread_id.as_str()) {
                    self.reconfirming_row = None;
                }
                self.row_versions
                    .insert(item.thread_id.clone(), (read_sequence, true));
                self.stale_excerpts.remove(&item.thread_id);
                self.limited_titles.remove(&item.thread_id);
                self.patch_overlay.remove(&item.thread_id);
            }
            if let Some(index) = positions.get(&item.thread_id) {
                self.items[*index] = item;
            } else if self.items.len() < 2000 {
                positions.insert(item.thread_id.clone(), self.items.len());
                self.items.push(item);
            }
        }
        self.sort_items();
        self.page_read_sequence = read_sequence;
        self.filter_deadline = None;
        self.invalidate_tree();
        self.update_times(display_times);
        self.loading = false;
        self.error = None;
        self.next_cursor = next_cursor;
        if self.items.len() >= 2000 && self.next_cursor.is_some() {
            self.error = Some(BrowserText::Limit.render(self.language).into());
        }
        self.selected = selected
            .and_then(|id| self.tree().ids.get(&id).copied())
            .unwrap_or_else(|| self.visible_indices().first().copied().unwrap_or(0));
        self.reveal(self.selected);
        if let Some(screen_row) = screen_row {
            self.restore_screen_row(screen_row);
        } else {
            let position = self.selected_position();
            let state = self.table_state.get_mut();
            state.select(position);
            *state.offset_mut() = 0;
        }
        if matched_preferred {
            self.clear_preferred();
        }
        true
    }
    fn clear_preferred(&mut self) {
        self.preferred = None;
        self.preferred_screen = None;
    }
    fn remember_selection(&mut self) {
        if self.preferred.is_none() {
            let selected = self
                .items
                .get(self.selected)
                .map(|row| row.thread_id.clone());
            let screen = self.selected_position().map(|_| self.selected_screen_row());
            if let Some(old) = self.reconfirming_row.take()
                && selected.as_deref() != Some(old.as_str())
            {
                self.items.retain(|row| row.thread_id != old);
                self.invalidate_tree();
                self.selected = selected
                    .as_ref()
                    .and_then(|id| self.items.iter().position(|row| &row.thread_id == id))
                    .unwrap_or(0);
            }
            self.preferred = selected;
            self.preferred_screen = screen;
            self.reconfirming_row = self
                .preferred
                .clone()
                .filter(|id| !id.starts_with("draft:"));
        }
    }
    fn reset_patch_evidence(&mut self) {
        self.page_read_sequence = 0;
        self.complete_page_sequence = None;
        self.row_versions.clear();
        self.patch_overlay.clear();
        self.limited_titles.clear();
        self.stale_excerpts.clear();
        self.excerpt_error = None;
        self.patch_error = None;
    }
    fn sort_items(&mut self) {
        self.items.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| b.thread_id.cmp(&a.thread_id))
        });
    }
    pub fn observe<C>(&mut self, visible: bool) -> Option<UiAction<C>> {
        let visible = visible && self.visible;
        if !visible {
            self.clear_watch_detail_scope();
        }
        if !visible && self.visible && self.loading && self.filter_deadline.is_none() {
            self.filter_deadline = Some(Instant::now());
        }
        let selected = visible
            .then(|| {
                self.preferred.clone().or_else(|| {
                    self.items
                        .get(self.selected)
                        .map(|row| row.thread_id.clone())
                })
            })
            .flatten()
            .filter(|id| !id.starts_with("draft:"));
        let detail_ids = if visible && self.mode == BrowserMode::Watch {
            self.watch_visible_ids.borrow().clone()
        } else {
            vec![]
        };
        let detail_parent_ids = detail_ids
            .iter()
            .filter_map(|id| {
                self.items
                    .iter()
                    .find(|row| &row.thread_id == id)
                    .and_then(|row| row.parent_thread_id.clone())
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .take(128)
            .collect::<Vec<_>>();
        let scope = BrowserObservation {
            generation: self.generation,
            filter: self.filter.clone(),
            selected: selected.clone(),
            visible,
            mode: self.mode,
            root: self.descendant_root().map(str::to_owned),
            detail_ids: detail_ids.clone(),
            detail_parent_ids: detail_parent_ids.clone(),
        };
        if self.observed_scope.as_ref() == Some(&scope)
            || (self.observed_scope.is_none() && !visible)
        {
            return None;
        }
        self.observed_scope = Some(scope);
        Some(UiAction::ObserveBrowser {
            generation: self.generation,
            filter: self.filter.clone(),
            selected,
            visible,
            mode: self.mode,
            descendant_root: self.descendant_root().map(str::to_owned),
            detail_ids,
            detail_parent_ids,
        })
    }
    pub fn resync(&mut self, generation: u64, reason: String) -> bool {
        self.resync_with_translation(generation, reason, None)
    }
    pub fn resync_with_translation(
        &mut self,
        generation: u64,
        reason: String,
        reason_en: Option<String>,
    ) -> bool {
        if generation != self.generation {
            return false;
        }
        self.remember_selection();
        self.invalidate(None);
        self.notice = Some(one_line(&reason.chars().take(512).collect::<String>()));
        self.notice_en =
            reason_en.map(|english| one_line(&english.chars().take(512).collect::<String>()));
        self.notice_seen.set(false);
        self.filter_deadline = Some(Instant::now());
        true
    }
    pub fn patch_failed(&mut self, generation: u64, error: String) {
        if generation != self.generation {
            return;
        }
        self.patch_error = Some(
            BrowserMessage::FetchFailure(&one_line(&error.chars().take(512).collect::<String>()))
                .render(self.language),
        );
        self.stale_excerpts.extend(
            self.items
                .iter()
                .filter(|row| !row.thread_id.starts_with("draft:"))
                .map(|row| row.thread_id.clone()),
        );
    }
    pub fn patch(&mut self, patch: BrowserPatch) -> bool {
        let BrowserPatch {
            generation,
            read_sequence,
            rows,
            display_times,
            missing_ids,
            limited_titles,
            excerpt,
            watch_summaries,
        } = patch;
        if generation != self.generation
            || self
                .complete_page_sequence
                .is_some_and(|floor| read_sequence < floor)
        {
            return false;
        }
        if rows.len() > 128 || missing_ids.len() > 128 || limited_titles.len() > 128 {
            return self.resync(
                generation,
                BrowserText::ResyncRange.render(self.language).into(),
            );
        }
        let added = rows
            .iter()
            .map(|row| &row.thread_id)
            .chain(missing_ids.iter())
            .filter(|id| !self.row_versions.contains_key(*id))
            .collect::<BTreeSet<_>>()
            .len();
        if self.row_versions.len() + added > 2000 {
            return self.resync(
                generation,
                BrowserText::ResyncHistory.render(self.language).into(),
            );
        }
        let selected = self.preferred.clone().or_else(|| {
            self.items
                .get(self.selected)
                .map(|row| row.thread_id.clone())
        });
        let position = self.selected_position().unwrap_or(0);
        let screen = self
            .preferred_screen
            .unwrap_or_else(|| self.selected_screen_row());
        let mut matched_preferred = false;
        let limited = limited_titles.into_iter().collect::<BTreeSet<_>>();
        let mut changed = false;
        let mut accepted = false;
        for row in rows {
            let id = row.thread_id.clone();
            if id.starts_with("draft:")
                || self
                    .row_versions
                    .get(&id)
                    .is_some_and(|(sequence, _)| *sequence > read_sequence)
            {
                continue;
            }
            accepted = true;
            let known_match = if limited.contains(&id) {
                shellboy_protocol::thread_filter::matches_filter(
                    &row.thread_id,
                    "",
                    "",
                    &self.filter,
                ) || shellboy_protocol::thread_filter::matches_filter(
                    "",
                    "",
                    &row.cwd,
                    &self.filter,
                )
            } else {
                shellboy_protocol::thread_filter::matches_filter(
                    &row.thread_id,
                    &row.title,
                    &row.cwd,
                    &self.filter,
                )
            };
            let uncertain = !known_match && limited.contains(&id);
            // List membership by archive state; Watch shows live work either way.
            let member = self.mode != BrowserMode::List
                || match self.archived {
                    ArchivedFilter::Exclude => row.archived_at.is_none(),
                    ArchivedFilter::Only => row.archived_at.is_some(),
                    ArchivedFilter::Include => true,
                };
            if !member || (!known_match && !uncertain) {
                changed |= self.remove_patch_row(&id, read_sequence);
                continue;
            }
            if self.reconfirming_row.as_deref() == Some(id.as_str()) {
                self.reconfirming_row = None;
                changed = true;
            }
            matched_preferred |= known_match && self.preferred.as_deref() == Some(id.as_str());
            self.row_versions.insert(id.clone(), (read_sequence, true));
            self.patch_overlay.insert(id.clone());
            if uncertain {
                self.limited_titles.insert(id.clone());
            } else {
                self.limited_titles.remove(&id);
            }
            let mut row = row;
            if let Some(existing) = self.items.iter_mut().find(|old| old.thread_id == id) {
                row.excerpt = existing.excerpt.clone();
                changed |= *existing != row;
                *existing = row;
            } else {
                if self.items.len() >= 2000 {
                    return self.resync(
                        generation,
                        BrowserText::ResyncDisplay.render(self.language).into(),
                    );
                }
                row.excerpt.clear();
                self.items.push(row);
                changed = true;
            }
            changed |= self.stale_excerpts.insert(id);
        }
        for id in missing_ids {
            if id.starts_with("draft:")
                || self
                    .row_versions
                    .get(&id)
                    .is_some_and(|(sequence, _)| *sequence > read_sequence)
            {
                continue;
            }
            accepted = true;
            changed |= self.remove_patch_row(&id, read_sequence);
        }
        self.sort_items();
        self.apply_watch_summaries(generation, read_sequence, watch_summaries);
        self.invalidate_tree();
        let visible = self.visible_indices();
        self.selected = selected
            .as_ref()
            .and_then(|id| self.tree().ids.get(id).copied())
            .filter(|index| visible.contains(index))
            .or_else(|| {
                visible
                    .get(position.min(visible.len().saturating_sub(1)))
                    .copied()
            })
            .unwrap_or(0);
        if matched_preferred {
            changed = true;
            if let Some(index) = selected
                .as_ref()
                .and_then(|id| self.tree().ids.get(id).copied())
            {
                self.selected = index;
                self.reveal(index);
            }
            self.clear_preferred();
        }
        self.restore_screen_row(screen);
        self.update_times(display_times);
        if let Some((id, result)) = excerpt
            && self
                .items
                .get(self.selected)
                .is_some_and(|row| row.thread_id == id)
            && self
                .row_versions
                .get(&id)
                .is_none_or(|(sequence, present)| *present && read_sequence >= *sequence)
        {
            accepted = true;
            match result {
                Ok(text) => {
                    if let Some(row) = self.items.iter_mut().find(|row| row.thread_id == id) {
                        changed |= row.excerpt != text;
                        row.excerpt = text;
                    }
                    changed |= self.stale_excerpts.remove(&id);
                    self.row_versions.insert(id.clone(), (read_sequence, true));
                    self.excerpt_error = None;
                }
                Err(error) => {
                    self.stale_excerpts.insert(id.clone());
                    self.excerpt_error =
                        Some((id, one_line(&error.chars().take(512).collect::<String>())));
                    changed = true;
                }
            }
        }
        if accepted {
            changed |= self.patch_error.take().is_some();
        }
        changed
    }
    fn remove_patch_row(&mut self, id: &str, sequence: u64) -> bool {
        let intent_changed =
            self.preferred.as_deref() == Some(id) || self.reconfirming_row.as_deref() == Some(id);
        if self.preferred.as_deref() == Some(id) {
            self.clear_preferred();
        }
        if self.reconfirming_row.as_deref() == Some(id) {
            self.reconfirming_row = None;
        }
        self.row_versions.insert(id.into(), (sequence, false));
        self.patch_overlay.remove(id);
        self.limited_titles.remove(id);
        self.stale_excerpts.remove(id);
        self.display_times.remove(id);
        let before = self.items.len();
        self.items.retain(|row| row.thread_id != id);
        intent_changed || before != self.items.len()
    }
    fn excerpt_text(&self, thread: &ThreadSummary) -> String {
        if (self.preferred.as_deref() == Some(thread.thread_id.as_str())
            || self.reconfirming_row.as_deref() == Some(thread.thread_id.as_str()))
            && !thread.thread_id.starts_with("draft:")
        {
            return BrowserMessage::PreviousExcerpt(&thread.excerpt).render(self.language);
        }
        if self.stale_excerpts.contains(&thread.thread_id) {
            let reason = self
                .excerpt_error
                .as_ref()
                .filter(|(id, _)| id == &thread.thread_id)
                .map(|(_, error)| BrowserMessage::ExcerptFailure(error).render(self.language))
                .unwrap_or_else(|| BrowserText::LoadingExcerpt.render(self.language).into());
            if thread.excerpt.is_empty() {
                return BrowserMessage::Excerpt {
                    text: "",
                    reason: &reason,
                }
                .render(self.language);
            }
            return BrowserMessage::Excerpt {
                text: &thread.excerpt,
                reason: &reason,
            }
            .render(self.language);
        }
        thread.excerpt.clone()
    }
    pub fn apply_watch_summaries(
        &mut self,
        generation: u64,
        sequence: u64,
        summaries: Vec<WatchSummary>,
    ) -> bool {
        if generation != self.generation || summaries.len() > 2000 {
            return false;
        }
        let anchor = self.watch_page_anchor.take().unwrap_or_else(|| {
            (
                self.items
                    .get(self.selected)
                    .map(|row| row.thread_id.clone()),
                self.selected_position().map(|_| self.selected_screen_row()),
            )
        });
        let ids = self
            .items
            .iter()
            .map(|row| row.thread_id.clone())
            .collect::<BTreeSet<_>>();
        self.watch_summaries.retain(|id, _| ids.contains(id));
        self.watch_scope_ids.retain(|id| ids.contains(id));
        let admitted = summaries
            .into_iter()
            .filter(|row| {
                ids.contains(&row.thread_id)
                    && self
                        .row_versions
                        .get(&row.thread_id)
                        .is_none_or(|(saved, present)| *present && *saved <= sequence)
            })
            .collect::<Vec<_>>();
        for row in &admitted {
            self.watch_summaries
                .insert(row.thread_id.clone(), row.clone());
            if self.mode == BrowserMode::Watch {
                self.watch_scope_ids.insert(row.thread_id.clone());
            }
        }
        let watch = self.watch.get_mut();
        watch.prune_to(&ids);
        let changed = watch.reconcile(generation, sequence, admitted);
        if self.mode == BrowserMode::Watch {
            self.restore_watch_anchor(anchor.0, anchor.1);
        }
        changed
    }
    pub fn apply_watch_page_info(
        &mut self,
        generation: u64,
        sequence: u64,
        info: WatchPageInfo,
    ) -> bool {
        if self.mode != BrowserMode::Watch
            || generation != self.generation
            || sequence != self.page_read_sequence
            || info.limited_titles.len() > 128
            || info.read_at.len() > 128
        {
            return false;
        }
        // A page may have accepted only some rows after a newer patch. Its
        // title witnesses cannot erase the newer row's uncertainty evidence.
        self.limited_titles.retain(|id| {
            !self
                .row_versions
                .get(id)
                .is_some_and(|(saved, present)| *present && *saved == sequence)
        });
        for id in &info.limited_titles {
            if self
                .row_versions
                .get(id)
                .is_some_and(|(saved, present)| *present && *saved <= sequence)
            {
                self.limited_titles.insert(id.clone());
            }
        }
        self.watch_page_info = Some(info);
        true
    }
    fn restore_watch_anchor(&mut self, id: Option<String>, screen: Option<usize>) {
        self.invalidate_tree();
        let visible = self.visible_indices();
        self.selected = id
            .and_then(|id| self.tree().ids.get(&id).copied())
            .filter(|index| visible.contains(index))
            .or_else(|| visible.first().copied())
            .unwrap_or(0);
        self.restore_screen_row(screen.unwrap_or(0));
    }
    pub(super) fn invalidate_paint(&mut self) {
        self.paint.set(None);
        self.clear_watch_detail_scope();
    }
    pub(super) fn clear_watch_detail_scope(&mut self) {
        self.watch_visible_ids.get_mut().clear();
    }
    pub fn apply_watch_details(
        &mut self,
        generation: u64,
        sequence: u64,
        details: Vec<PreparedWatchDetail>,
        missing_ids: Vec<String>,
    ) -> bool {
        if !self.visible
            || self.mode != BrowserMode::Watch
            || generation != self.generation
            || details.len() > 128
            || missing_ids.len() > 128
        {
            return false;
        }
        let scope = self
            .watch_visible_ids
            .borrow()
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>();
        let details = details
            .into_iter()
            .filter(|detail| {
                scope.contains(&detail.facts().thread_id)
                    && self
                        .row_versions
                        .get(&detail.facts().thread_id)
                        .is_none_or(|(saved, present)| *present && *saved <= sequence)
            })
            .collect::<Vec<_>>();
        let missing_ids = missing_ids
            .into_iter()
            .filter(|id| scope.contains(id))
            .collect::<Vec<_>>();
        let selected = self
            .items
            .get(self.selected)
            .map(|row| row.thread_id.clone());
        let screen = self.selected_screen_row();
        let mut changed = self
            .watch
            .get_mut()
            .apply_details(generation, sequence, details);
        for id in &missing_ids {
            if self
                .row_versions
                .get(id)
                .is_none_or(|(saved, _)| *saved <= sequence)
            {
                changed |= self.remove_patch_row(id, sequence);
            }
        }
        let actual_missing = missing_ids
            .into_iter()
            .filter(|id| {
                self.row_versions
                    .get(id)
                    .is_some_and(|(saved, present)| !*present && *saved <= sequence)
            })
            .collect::<Vec<_>>();
        changed |= self.watch.get_mut().remove(generation, &actual_missing);
        if changed && self.mode == BrowserMode::Watch {
            self.restore_watch_anchor(selected, Some(screen));
        }
        changed
    }
    pub fn watch_tick(&mut self, visible: bool, now: Instant) -> bool {
        if !visible || self.mode != BrowserMode::Watch {
            return false;
        }
        self.watch
            .get_mut()
            .tick(self.watch_visible_ids.get_mut(), now)
    }
    pub fn validates_watch_target(&self, target: &WatchActionTarget) -> bool {
        self.mode == BrowserMode::Watch && self.watch.borrow().validates(target)
    }
    pub fn mark_opened(&mut self, id: &str) {
        let selected = self
            .items
            .get(self.selected)
            .map(|row| row.thread_id.clone());
        let screen = self.selected_screen_row();
        let changed = self.watch.get_mut().mark_opened(id).is_some();
        if changed && self.mode == BrowserMode::Watch {
            self.restore_watch_anchor(selected, Some(screen));
        }
    }
    pub(super) fn paint_bounds(&self) -> Option<popup::PaintBounds> {
        self.paint.get()
    }
    pub(super) fn wheel(&mut self, delta: isize) -> bool {
        let visible = self.visible_indices();
        let Some(position) = visible.iter().position(|index| *index == self.selected) else {
            return false;
        };
        let next = popup::move_selection(position, delta, visible.len());
        if next == position {
            return false;
        }
        let index = visible[next];
        self.clear_preferred();
        self.clear_watch_detail_scope();
        self.selected = index;
        true
    }
    pub fn key<C>(&mut self, key: KeyEvent) -> ThreadOutcome<C> {
        self.key_at(key, Instant::now())
    }
    fn key_at<C>(&mut self, key: KeyEvent, now: Instant) -> ThreadOutcome<C> {
        if key.kind == KeyEventKind::Release {
            return ThreadOutcome::None;
        }
        if matches!(
            key.code,
            KeyCode::Up
                | KeyCode::Down
                | KeyCode::Home
                | KeyCode::End
                | KeyCode::PageUp
                | KeyCode::PageDown
        ) {
            self.clear_watch_detail_scope();
        }
        if key.code == KeyCode::Tab && key.modifiers.is_empty() {
            self.remember_scope_rows();
            self.remember_selection();
            self.mode = if self.mode == BrowserMode::List {
                BrowserMode::Watch
            } else {
                BrowserMode::List
            };
            self.invalidate_tree();
            let action = self.begin(None);
            self.restore_scope_rows();
            let scoped = self.mode == BrowserMode::Watch && self.descendant_root.is_some();
            if scoped {
                self.watch.get_mut().prune_to(&self.watch_scope_ids);
                if self
                    .preferred
                    .as_ref()
                    .is_some_and(|id| !self.watch_scope_ids.contains(id))
                {
                    self.clear_preferred();
                    self.reconfirming_row = None;
                }
            }
            let summaries = self
                .watch_summaries
                .values()
                .filter(|row| !scoped || self.watch_scope_ids.contains(&row.thread_id))
                .cloned()
                .collect();
            self.watch
                .get_mut()
                .reconcile(self.generation, 0, summaries);
            self.restore_watch_anchor(self.preferred.clone(), None);
            return ThreadOutcome::Load(Box::new(action));
        }
        if self.mode == BrowserMode::Watch {
            let kind = match key.code {
                KeyCode::Char('s') if key.modifiers == KeyModifiers::CONTROL => {
                    Some(WatchActionKind::Stop)
                }
                KeyCode::Char('r') if key.modifiers == KeyModifiers::ALT => {
                    Some(WatchActionKind::Retry)
                }
                KeyCode::Char('o') if key.modifiers == KeyModifiers::ALT => {
                    Some(WatchActionKind::Output)
                }
                _ => None,
            };
            if let Some(kind) = kind {
                return self
                    .items
                    .get(self.selected)
                    .and_then(|row| self.watch.borrow().action_target(&row.thread_id, kind))
                    .map(ThreadOutcome::WatchAction)
                    .unwrap_or_else(|| {
                        ThreadOutcome::Info(
                            BrowserText::UnsupportedAction.render(self.language).into(),
                        )
                    });
            }
        }
        if self.mode == BrowserMode::List
            && key.modifiers == KeyModifiers::CONTROL
            && matches!(key.code, KeyCode::Char('g' | 'G'))
        {
            self.remember_scope_rows();
            // The selection and action evidence do not carry across scopes.
            self.archived = if self.archived == ArchivedFilter::Only {
                ArchivedFilter::Exclude
            } else {
                ArchivedFilter::Only
            };
            self.clear_preferred();
            self.reconfirming_row = None;
            self.items.clear();
            self.selected = 0;
            self.invalidate_tree();
            *self.table_state.get_mut() = TableState::default();
            self.table_body_rows.set(0);
            let action = self.begin(None);
            self.restore_scope_rows();
            return ThreadOutcome::Load(Box::new(action));
        }
        if self.mode == BrowserMode::List
            && key.modifiers == KeyModifiers::CONTROL
            && matches!(key.code, KeyCode::Char('a' | 'A'))
        {
            self.clear_preferred();
            return self
                .items
                .get(self.selected)
                .map_or(ThreadOutcome::None, |thread| {
                    if thread.thread_id.starts_with("draft:") {
                        ThreadOutcome::Info(
                            BrowserText::DraftCannotArchive.render(self.language).into(),
                        )
                    } else {
                        ThreadOutcome::Archive(
                            thread.thread_id.clone(),
                            self.archived != ArchivedFilter::Only,
                        )
                    }
                });
        }
        if self.mode == BrowserMode::List
            && (key.code == KeyCode::Delete
                || (matches!(key.code, KeyCode::Char('d' | 'D'))
                    && key.modifiers == KeyModifiers::CONTROL))
        {
            self.clear_preferred();
            return self
                .items
                .get(self.selected)
                .map_or(ThreadOutcome::None, |thread| {
                    if thread.thread_id.starts_with("draft:") {
                        ThreadOutcome::Info(
                            BrowserText::DraftCannotDelete.render(self.language).into(),
                        )
                    } else {
                        ThreadOutcome::Delete(thread.thread_id.clone())
                    }
                });
        }
        if matches!(
            key.code,
            KeyCode::Up
                | KeyCode::Down
                | KeyCode::Home
                | KeyCode::End
                | KeyCode::Left
                | KeyCode::Right
        ) {
            self.clear_preferred();
        }
        let previous_filter_len = self.filter.len();
        let position = self.selected_position().unwrap_or(0);
        match key.code {
            KeyCode::Esc => self.close(),
            KeyCode::F(1) => {
                self.clear_preferred();
                let receipt = self.archive_receipt_details();
                if let Some(thread) = self.items.get(self.selected) {
                    let page = self
                        .watch_page_info
                        .as_ref()
                        .map(|info| {
                            BrowserMessage::Page {
                                at: &info.read_at,
                                limited: info.continuation_limited,
                            }
                            .render(self.language)
                        })
                        .unwrap_or_default();
                    let controls = if self.mode == BrowserMode::Watch {
                        BrowserText::WatchControls.render(self.language)
                    } else {
                        BrowserText::ListControls.render(self.language)
                    };
                    let title = if self.limited_titles.contains(&thread.thread_id) {
                        BrowserMessage::UnconfirmedTitle(&thread.title).render(self.language)
                    } else {
                        thread.title.clone()
                    };
                    let info = BrowserMessage::Info {
                        thread,
                        title: &title,
                        phase: activity_label(thread, self.language),
                        excerpt: &self.excerpt_text(thread),
                        page: &page,
                        controls,
                    }
                    .render(self.language);
                    return ThreadOutcome::Info(match receipt {
                        Some(receipt) => format!("{receipt}\n\n{info}"),
                        None => info,
                    });
                }
                if let Some(receipt) = receipt {
                    return ThreadOutcome::Info(receipt);
                }
            }
            KeyCode::Up => {
                if let Some(index) = self
                    .visible_indices()
                    .get(position.saturating_sub(1))
                    .copied()
                {
                    self.selected = index;
                }
            }
            KeyCode::Down => {
                if let Some(index) = self
                    .visible_indices()
                    .get((position + 1).min(self.visible_indices().len().saturating_sub(1)))
                    .copied()
                {
                    self.selected = index;
                }
            }
            KeyCode::Home => {
                if let Some(index) = self.visible_indices().first().copied() {
                    self.selected = index;
                }
            }
            KeyCode::End => {
                if let Some(index) = self.visible_indices().last().copied() {
                    self.selected = index;
                }
            }
            KeyCode::Left if self.mode == BrowserMode::Watch => {}
            KeyCode::Right if self.mode == BrowserMode::Watch => {}
            KeyCode::Left => {
                if !self.collapse(self.selected)
                    && let Some(parent) = self.parent_index(self.selected)
                {
                    self.selected = parent;
                    self.reveal(parent);
                }
            }
            KeyCode::Right => {
                if !self.expand(self.selected)
                    && let Some(thread) = self.items.get(self.selected)
                    && let Some(child) = self.items.iter().position(|t| {
                        t.thread_id != thread.thread_id
                            && t.parent_thread_id.as_deref() == Some(&thread.thread_id)
                    })
                {
                    self.selected = child;
                    self.reveal(child);
                }
            }
            KeyCode::Enter => {
                self.clear_preferred();
                if let Some(thread) = self.items.get(self.selected) {
                    let id = thread.thread_id.clone();
                    self.watch.get_mut().mark_opened(&id);
                    return ThreadOutcome::Open(id);
                }
            }
            KeyCode::PageDown => {
                if !self.loading
                    && self.items.len() < 2000
                    && let Some(cursor) = self.next_cursor.clone()
                {
                    return ThreadOutcome::Load(Box::new(self.begin(Some(cursor))));
                }
            }
            KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.remember_selection();
                return ThreadOutcome::Load(Box::new(self.begin(None)));
            }
            KeyCode::Backspace => {
                if let Some((at, _)) = self.filter.grapheme_indices(true).next_back() {
                    self.remember_scope_rows();
                    self.filter.truncate(at);
                }
            }
            KeyCode::Char(ch)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                if self.filter.chars().count() < 256 {
                    self.remember_scope_rows();
                    self.filter.push(ch);
                }
            }
            _ => return ThreadOutcome::None,
        }
        if self.filter.len() != previous_filter_len {
            self.clear_preferred();
            self.reconfirming_row = None;
            self.invalidate_tree();
            self.invalidate(None);
            self.restore_scope_rows();
            self.filter_deadline = Some(now + FILTER_DELAY);
        }
        ThreadOutcome::None
    }
    pub fn update_times(&mut self, times: Vec<ThreadDisplayTime>) {
        let threads = &self.items;
        let current: BTreeMap<_, _> = threads
            .iter()
            .map(|t| (t.thread_id.as_str(), t.updated_at.as_str()))
            .collect();
        self.display_times.retain(|id, time| {
            current
                .get(id.as_str())
                .is_some_and(|raw| *raw == time.raw_updated_at)
        });
        for time in times {
            if current
                .get(time.thread_id.as_str())
                .is_some_and(|raw| *raw == time.raw_updated_at)
            {
                self.display_times.insert(time.thread_id.clone(), time);
            }
        }
    }
    fn short_time(&self, thread: &ThreadSummary, width: usize) -> String {
        let value = self
            .display_times
            .get(&thread.thread_id)
            .filter(|time| time.raw_updated_at == thread.updated_at)
            .map(|time| {
                if width >= 11 {
                    time.date_time.as_str()
                } else {
                    time.time.as_str()
                }
            })
            .unwrap_or(&thread.updated_at);
        fit(&one_line(value), width)
    }
    fn tree(&self) -> &TreeCache {
        self.tree.get_or_init(|| {
            #[cfg(test)]
            self.tree_rebuilds.set(self.tree_rebuilds.get() + 1);
            self.build_tree()
        })
    }

    fn build_tree(&self) -> TreeCache {
        let threads = &self.items;
        if self.mode == BrowserMode::Watch {
            let ids = threads
                .iter()
                .enumerate()
                .map(|(index, row)| (row.thread_id.clone(), index))
                .collect::<BTreeMap<_, _>>();
            let visible = self
                .watch
                .borrow()
                .ordered_ids()
                .iter()
                .filter_map(|id| ids.get(id).copied())
                .collect::<Vec<_>>();
            let mut positions = vec![None; threads.len()];
            for (position, index) in visible.iter().enumerate() {
                positions[*index] = Some(position);
            }
            let rows = visible
                .iter()
                .map(|index| TreeRow {
                    index: *index,
                    ancestors: vec![],
                    depth: 0,
                    last: true,
                    missing_parent: false,
                    cycle: false,
                    children: false,
                })
                .collect();
            return TreeCache {
                rows,
                visible,
                positions,
                ids,
                revision: self.tree_revision,
            };
        }
        let ids: BTreeMap<_, _> = threads
            .iter()
            .enumerate()
            .map(|(i, t)| (t.thread_id.as_str(), i))
            .collect();
        let mut children = vec![Vec::new(); threads.len()];
        let mut roots = Vec::new();
        for (index, thread) in threads.iter().enumerate() {
            if let Some(parent) = thread
                .parent_thread_id
                .as_deref()
                .and_then(|id| ids.get(id))
                .copied()
            {
                children[parent].push(index);
            } else {
                roots.push(index);
            }
        }
        let mut seen = vec![false; threads.len()];
        let mut rows = Vec::new();
        // Every stack frame carries at most eight continuation marks. A deep or
        // cyclic graph therefore cannot overflow the stack or grow indentation.
        let mut stack: Vec<(usize, Vec<bool>, usize, bool, bool, bool)> = Vec::new();
        for &index in roots.iter().rev() {
            stack.push((index, Vec::new(), 0, true, true, false));
        }
        let mut remaining = 0;
        loop {
            if stack.is_empty() {
                while remaining < threads.len() && seen[remaining] {
                    remaining += 1;
                }
                if remaining == threads.len() {
                    break;
                }
                // Components with no root contain a cycle. Display it explicitly
                // instead of silently presenting one of its members as a root.
                stack.push((remaining, Vec::new(), 0, true, true, true));
            }
            let Some((index, ancestors, depth, last, visible, cycle)) = stack.pop() else {
                continue;
            };
            if seen[index] {
                continue;
            }
            seen[index] = true;
            let thread = &threads[index];
            if visible {
                rows.push(TreeRow {
                    index,
                    ancestors: ancestors.clone(),
                    depth,
                    last,
                    missing_parent: thread
                        .parent_thread_id
                        .as_deref()
                        .is_some_and(|id| !ids.contains_key(id)),
                    cycle,
                    children: !children[index].is_empty(),
                });
            }
            let show_children = visible && !self.collapsed.contains(&thread.thread_id);
            for (position, &child) in children[index].iter().enumerate().rev() {
                let mut continuation = ancestors.clone();
                if depth > 0 && continuation.len() < 8 {
                    continuation.push(!last);
                }
                stack.push((
                    child,
                    continuation,
                    depth.saturating_add(1),
                    position + 1 == children[index].len(),
                    show_children,
                    false,
                ));
            }
        }
        let visible: Vec<_> = rows.iter().map(|row| row.index).collect();
        let mut positions = vec![None; threads.len()];
        for (position, &index) in visible.iter().enumerate() {
            positions[index] = Some(position);
        }
        TreeCache {
            rows,
            visible,
            positions,
            ids: ids
                .into_iter()
                .map(|(id, index)| (id.to_owned(), index))
                .collect(),
            revision: self.tree_revision,
        }
    }

    fn rows(&self) -> &[TreeRow] {
        let tree = self.tree();
        debug_assert_eq!(tree.revision, self.tree_revision);
        &tree.rows
    }

    fn visible_indices(&self) -> &[usize] {
        &self.tree().visible
    }

    fn parent_index(&self, index: usize) -> Option<usize> {
        let threads = &self.items;
        let parent = threads.get(index)?.parent_thread_id.as_deref()?;
        self.tree()
            .ids
            .get(parent)
            .copied()
            .filter(|parent| *parent != index)
    }

    fn collapse(&mut self, index: usize) -> bool {
        let threads = &self.items;
        let Some(thread) = threads.get(index) else {
            return false;
        };
        if !threads
            .iter()
            .any(|child| child.parent_thread_id.as_deref() == Some(thread.thread_id.as_str()))
        {
            return false;
        }
        let changed = self.collapsed.insert(thread.thread_id.clone());
        if changed {
            self.invalidate_tree();
        }
        changed
    }

    fn expand(&mut self, index: usize) -> bool {
        let threads = &self.items;
        let changed = threads
            .get(index)
            .is_some_and(|thread| self.collapsed.remove(&thread.thread_id));
        if changed {
            self.invalidate_tree();
        }
        changed
    }

    fn reveal(&mut self, mut index: usize) {
        let mut seen = BTreeSet::new();
        while let Some(parent) = self.parent_index(index) {
            if !seen.insert(parent) {
                break;
            }
            self.expand(parent);
            index = parent;
        }
    }

    pub fn draw(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        active_thread: Option<&str>,
        notice_visible: bool,
    ) {
        if self.mode == BrowserMode::Watch {
            self.draw_watch(frame, area, active_thread);
            return;
        }
        let threads = &self.items;
        let selected_index = self.selected;
        let filter = &self.filter;
        let next_cursor = self.next_cursor.is_some();
        let loading = self.loading;
        let error = self.error.as_deref().or(self.patch_error.as_deref());
        let rows = self.rows();
        let title = BrowserMessage::ListTitle {
            count: rows.len(),
            fetched: threads.len(),
            loading,
            failed: error.is_some(),
            archived: self.archived == ArchivedFilter::Only,
        }
        .render(self.language);
        let footer_width = usize::from(area.width.saturating_sub(8).min(108));
        let footer_text = if let Some(error) =
            error.filter(|error| *error == BrowserText::Limit.render(self.language))
        {
            BrowserMessage::LimitedFooter(&one_line(error)).render(self.language)
        } else if let Some(error) = error {
            BrowserMessage::FailedFooter(&one_line(error)).render(self.language)
        } else {
            let mut keys = self.list_footer_keys(footer_width);
            if next_cursor {
                let last_width = keys.lines().next_back().unwrap_or_default().width();
                if last_width + BrowserText::MoreKey.render(self.language).width() <= footer_width {
                    keys.push_str(BrowserText::MoreKey.render(self.language));
                }
            }
            keys
        };
        let mut context = BrowserMessage::Filter {
            query: &one_line(filter),
            error: error.map(one_line).as_deref(),
            notice: self.notice_for_language().map(one_line).as_deref(),
        }
        .render(self.language);
        if self
            .preferred
            .as_ref()
            .is_some_and(|id| !id.starts_with("draft:"))
        {
            context.push_str(BrowserText::ReconfirmSelection.render(self.language));
        } else if self.reconfirming_row.is_some() || self.preview_rows().is_some() {
            context.push_str(BrowserText::ReconfirmRows.render(self.language));
        }
        let inner = popup::panel_recorded(frame, area, &title, &context, &footer_text, &self.paint);
        // Tiny popups omit their context row. Use the shared geometry rather
        // than consuming a notice which was never rendered on screen.
        if notice_visible
            && error.is_none()
            && self.notice.is_some()
            && inner.y > popup::body_area(area, "", &footer_text, None).y
        {
            self.notice_seen.set(true);
        }
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        if self.draw_preview(frame, inner) {
            return;
        }
        let detail_height = if inner.height >= 10 {
            4
        } else if inner.height >= 7 {
            2
        } else {
            0
        };
        let detail = Rect {
            y: inner.bottom().saturating_sub(detail_height),
            height: detail_height,
            ..inner
        };
        if detail_height > 0 {
            self.draw_detail(frame, detail, threads.get(selected_index));
        }
        let table_area = Rect {
            height: inner.height.saturating_sub(detail_height),
            ..inner
        };
        if table_area.height == 0 {
            return;
        }
        let width = usize::from(table_area.width);
        let (cwd_width, mut state_width, time_width) = if width >= 90 {
            (24, 8, 11)
        } else if width >= 64 {
            (16, 8, 11)
        } else if width >= 44 {
            (0, 8, 5)
        } else if width >= 20 {
            (0, 8, 0)
        } else {
            (0, 0, 0)
        };
        if state_width > 0 {
            state_width = rows
                .iter()
                .map(|row| activity_column_label(&threads[row.index], self.language).width())
                .max()
                .unwrap_or(0)
                .max(BrowserText::State.render(self.language).width())
                .min(width.saturating_sub(12));
        }
        let gaps =
            usize::from(cwd_width > 0) + usize::from(state_width > 0) + usize::from(time_width > 0);
        let title_width = width.saturating_sub(cwd_width + state_width + time_width + gaps);
        let mut columns = vec![Constraint::Length(title_width as u16)];
        let mut headers = vec![Cell::from(BrowserText::Conversation.render(self.language))];
        if cwd_width > 0 {
            columns.push(Constraint::Length(cwd_width as u16));
            headers.push(Cell::from(BrowserText::Cwd.render(self.language)));
        }
        if state_width > 0 {
            columns.push(Constraint::Length(state_width as u16));
            headers.push(Cell::from(BrowserText::State.render(self.language)));
        }
        if time_width > 0 {
            columns.push(Constraint::Length(time_width as u16));
            headers.push(Cell::from(BrowserText::Updated.render(self.language)));
        }
        let selected_visible = self.selected_position();
        let table_rows = rows.iter().map(|row| {
            let thread = &threads[row.index];
            let selected = row.index == selected_index;
            let current = active_thread == Some(thread.thread_id.as_str());
            let label = self.label(row, thread, selected, current, title_width);
            let status_style = activity_style(thread.activity);
            let mut cells = vec![Cell::from(label).style(status_style)];
            if cwd_width > 0 {
                cells.push(Cell::from(tail_path(&thread.cwd, cwd_width)));
            }
            if state_width > 0 {
                cells.push(
                    Cell::from(fit(
                        &one_line(activity_column_label(thread, self.language)),
                        state_width,
                    ))
                    .style(status_style),
                );
            }
            if time_width > 0 {
                cells.push(Cell::from(self.short_time(thread, time_width)));
            }
            Row::new(cells).style(if selected {
                popup::selected_style()
            } else {
                popup::normal_style()
            })
        });
        let table = Table::new(table_rows, columns)
            .column_spacing(1)
            .header(Row::new(headers).style(Style::default().fg(theme::MUTED)));
        let mut selection = self.table_state.borrow_mut();
        selection.select(selected_visible);
        // Show every row when the List fits, including after a reorder.
        // Overflowing lists keep their selected screen row and blank bottom.
        let body_rows = usize::from(table_area.height.saturating_sub(1));
        if body_rows > self.table_body_rows.replace(body_rows) || rows.len() <= body_rows {
            let max_offset = rows.len().saturating_sub(body_rows);
            let offset = selection.offset().min(max_offset);
            *selection.offset_mut() = offset;
        }
        frame.render_stateful_widget(table, table_area, &mut *selection);
    }

    fn label(
        &self,
        row: &TreeRow,
        thread: &ThreadSummary,
        selected: bool,
        current: bool,
        width: usize,
    ) -> String {
        let mut label = format!(
            "{}{}",
            if selected { ">" } else { " " },
            if current {
                crate::ui::text_width::glyphs::select("●", "*")
            } else {
                " "
            }
        );
        // Reserve enough room for a title at narrow widths. The ellipsis marks
        // omitted ancestor indentation while the local branch stays visible.
        let depth_budget = width.saturating_sub(14).min(16) / 2;
        let take = row.ancestors.len().min(depth_budget);
        for &continues in row.ancestors.iter().take(take) {
            label.push_str(if continues {
                crate::ui::text_width::glyphs::select("│ ", "| ")
            } else {
                "  "
            });
        }
        if row.depth > take + 1 {
            label.push_str(crate::ui::text_width::glyphs::select("… ", ". "));
        }
        if row.depth > 0 {
            label.push_str(crate::ui::text_width::glyphs::branch(row.last));
        }
        label.push_str(if row.children {
            if self.collapsed.contains(&thread.thread_id) {
                "> "
            } else {
                "v "
            }
        } else {
            "  "
        });
        if row.missing_parent {
            label.push_str(BrowserText::MissingParent.render(self.language));
        }
        if row.cycle {
            label.push_str(BrowserText::Cycle.render(self.language));
        }
        if interrupted_by_app_exit(thread) {
            label.push_str("[exit] ");
        }
        if (self.preferred.as_deref() == Some(thread.thread_id.as_str())
            || self.reconfirming_row.as_deref() == Some(thread.thread_id.as_str()))
            && !thread.thread_id.starts_with("draft:")
        {
            label.push_str(BrowserText::Reconfirm.render(self.language));
        }
        if self.limited_titles.contains(&thread.thread_id) {
            label.push_str(BrowserText::UnconfirmedFilter.render(self.language));
        }
        let title = one_line(&thread.title);
        let title = if title.width() == 0 {
            BrowserText::Untitled.render(self.language).to_owned()
        } else {
            title
        };
        let waits = format_reply_waits(
            thread.awaiting_named_count,
            thread.awaiting_named_count_exact,
            thread.awaiting_thread_count,
            self.language,
        );
        let waits_width = waits.width();
        label.push_str(&fit(&title, width.saturating_sub(waits_width)));
        label.push_str(&waits);
        if let Some(summary) = thread.revisit.as_ref()
            && let Some(revisit) = crate::presentation::revisit_label(summary)
        {
            // Keep the continuation visible even when the title is long.
            let reserve = revisit.width().saturating_add(3);
            if width > reserve + 4 && (!interrupted_by_app_exit(thread) || width >= 32) {
                label = fit(&label, width - reserve);
                label.push_str(crate::ui::text_width::glyphs::separator());
                label.push_str(&revisit);
            }
        }
        fit(&label, width)
    }

    fn draw_preview(&self, frame: &mut Frame<'_>, body: Rect) -> bool {
        let Some(cached) = self.preview_rows() else {
            return false;
        };
        let lines = cached
            .rows
            .iter()
            .take(body.height.into())
            .map(|(id, title)| {
                Line::from(if title.is_empty() {
                    id.as_str()
                } else {
                    title.as_str()
                })
            })
            .collect::<Vec<_>>();
        frame.render_widget(Paragraph::new(lines), body);
        true
    }

    fn draw_watch(&self, frame: &mut Frame<'_>, area: Rect, active_thread: Option<&str>) {
        let count = self.rows().len();
        let title = BrowserMessage::WatchTitle {
            count,
            descendants: self.descendant_root.is_some(),
            loading: self.loading,
        }
        .render(self.language);
        let mut context = BrowserMessage::Filter {
            query: &one_line(&self.filter),
            error: self
                .error
                .as_deref()
                .or(self.patch_error.as_deref())
                .map(one_line)
                .as_deref(),
            notice: self.notice_for_language().map(one_line).as_deref(),
        }
        .render(self.language);
        if let Some(label) = self.descendant_status.clone().or_else(|| {
            self.descendant_count
                .as_ref()
                .and_then(|count| count.label_in(self.language))
        }) {
            context.push_str(crate::ui::text_width::glyphs::separator());
            context.push_str(&label);
        }
        if self.preview_rows().is_some() {
            context.push_str(BrowserText::ReconfirmRows.render(self.language));
        }
        let footer = BrowserText::WatchKeys.render(self.language);
        let inner = popup::panel_recorded(frame, area, &title, &context, footer, &self.paint);
        if inner.height == 0 || inner.width == 0 {
            self.watch_visible_ids.borrow_mut().clear();
            return;
        }
        if self.draw_preview(frame, inner) {
            self.watch_visible_ids.borrow_mut().clear();
            return;
        }
        let height = if inner.width < 48 || inner.height < 2 {
            1
        } else {
            2
        };
        let capacity = usize::from(inner.height) / height;
        self.table_body_rows.set(capacity);
        if count <= capacity {
            // Formatting, rendering and visible-detail scope must share this offset.
            *self.table_state.borrow_mut().offset_mut() = 0;
        }
        let selected = self.selected_position();
        {
            let watch = self.watch.borrow();
            // Ratatui needs every row's height to resolve scrolling, but only
            // rows near the previous viewport or new selection need text.
            // Separate bands keep Home/End from formatting the intervening list.
            let row_count = self.rows().len();
            let offset = self
                .table_state
                .borrow()
                .offset()
                .min(row_count.saturating_sub(capacity));
            let margin = capacity.saturating_add(1);
            let visible_band = offset.saturating_sub(1)..offset.saturating_add(margin);
            let selection_band = selected.map(|index| {
                index.saturating_sub(margin)..index.saturating_add(margin).saturating_add(1)
            });
            let rows = self
                .rows()
                .iter()
                .enumerate()
                .filter_map(|(position, row)| {
                    if !visible_band.contains(&position)
                        && !selection_band
                            .as_ref()
                            .is_some_and(|band| band.contains(&position))
                    {
                        return Some(Row::default().height(height as u16));
                    }
                    let summary = &self.items[row.index];
                    let detail = watch.row(&summary.thread_id)?;
                    let current = active_thread == Some(summary.thread_id.as_str());
                    let chosen = row.index == self.selected;
                    let prefix = if chosen {
                        ">"
                    } else if current {
                        crate::ui::text_width::glyphs::select("●", "*")
                    } else {
                        crate::ui::text_width::glyphs::select("·", "|")
                    };
                    let pending = if self.preferred.as_deref() == Some(summary.thread_id.as_str())
                        || self.reconfirming_row.as_deref() == Some(summary.thread_id.as_str())
                    {
                        BrowserText::Reconfirm.render(self.language)
                    } else {
                        ""
                    };
                    let uncertainty = if self.limited_titles.contains(&summary.thread_id) {
                        BrowserText::UnconfirmedFilter.render(self.language)
                    } else {
                        ""
                    };
                    let (first, second) = watch_lines(
                        &detail,
                        self.language,
                        prefix,
                        pending,
                        uncertainty,
                        usize::from(inner.width),
                    );
                    let text = if height == 1 {
                        ratatui::text::Text::from(first)
                    } else {
                        ratatui::text::Text::from(vec![first, second])
                    };
                    let phase = match detail.category {
                        crate::watch::WatchCategory::Recovery => {
                            shellboy_protocol::activity::ActivityPhase::Recovery
                        }
                        crate::watch::WatchCategory::Failed => {
                            shellboy_protocol::activity::ActivityPhase::Failed
                        }
                        crate::watch::WatchCategory::Unread => {
                            shellboy_protocol::activity::ActivityPhase::Completed
                        }
                        crate::watch::WatchCategory::Active => {
                            shellboy_protocol::activity::ActivityPhase::Tools
                        }
                        crate::watch::WatchCategory::Background => {
                            shellboy_protocol::activity::ActivityPhase::Background
                        }
                        _ => shellboy_protocol::activity::ActivityPhase::Idle,
                    };
                    let style = if chosen {
                        activity_style(phase).bg(theme::SELECTION_BACKGROUND)
                    } else {
                        activity_style(phase)
                    };
                    Some(
                        Row::new(vec![Cell::from(text)])
                            .height(height as u16)
                            .style(style),
                    )
                })
                .collect::<Vec<_>>();
            if rows.is_empty() {
                frame.render_widget(
                    Paragraph::new(
                        if self.next_cursor.is_some()
                            || self
                                .watch_page_info
                                .as_ref()
                                .is_some_and(|info| info.continuation_limited)
                        {
                            BrowserText::MoreCandidates.render(self.language)
                        } else if self.loading {
                            BrowserText::LoadingWatch.render(self.language)
                        } else {
                            BrowserText::NoWork.render(self.language)
                        },
                    ),
                    inner,
                );
                self.watch_visible_ids.borrow_mut().clear();
                return;
            }
            let table = Table::new(rows, [Constraint::Min(1)]);
            let mut state = self.table_state.borrow_mut();
            state.select(selected);
            frame.render_stateful_widget(table, inner, &mut *state);
        }
        let offset = self.table_state.borrow().offset();
        let scope = self.watch.borrow_mut().visible_scope(offset, capacity);
        *self.watch_visible_ids.borrow_mut() = scope.ids;
    }
    fn draw_detail(&self, frame: &mut Frame<'_>, area: Rect, thread: Option<&ThreadSummary>) {
        let block = Block::default()
            .borders(Borders::TOP)
            .border_set(crate::ui::text_width::glyphs::border(popup::ASCII_BORDER));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let Some(thread) = thread else {
            frame.render_widget(
                Paragraph::new(BrowserText::Empty.render(self.language)),
                inner,
            );
            return;
        };
        let width = usize::from(inner.width);
        let lines = vec![
            Line::from(fit(&format!("cwd {}", one_line(&thread.cwd)), width)),
            Line::from(fit(
                &BrowserMessage::Detail {
                    thread,
                    interrupted: interrupted_by_app_exit(thread),
                }
                .render(self.language),
                width,
            )),
            Line::from(Span::styled(
                plain_preview(&self.excerpt_text(thread), width),
                Style::default().fg(theme::TEXT),
            )),
        ];
        frame.render_widget(Paragraph::new(lines), inner);
    }
}

fn interrupted_by_app_exit(thread: &ThreadSummary) -> bool {
    matches!(
        thread.latest_run_stop_reason.as_deref(),
        Some("previous_instance_interrupted" | "app_shutdown")
    )
}

fn one_line(text: &str) -> String {
    crate::presentation::sanitize_plain(&text.replace('\r', "\n"), 0)
        .0
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
std::thread_local! {
    static WATCH_LINE_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Keep factual state and clocks visible before fitting flexible source text.
/// Uses the same shared frame/table geometry as List; no additional row state.
fn watch_lines(
    row: &crate::watch::WatchRow<'_>,
    language: UiLanguage,
    marker: &str,
    pending: &str,
    uncertainty: &str,
    width: usize,
) -> (Line<'static>, Line<'static>) {
    #[cfg(test)]
    WATCH_LINE_BUILDS.with(|count| count.set(count.get() + 1));
    use ratatui::style::Modifier;
    let marker = fit(&format!("{marker} "), width);
    let status_width = row
        .status
        .width()
        .min(width.saturating_sub(marker.width()))
        .min((width / 3).max(6));
    let status = fit(row.status, status_width);
    let available = width.saturating_sub(marker.width() + status.width() + 3);
    let parent = if width >= 64 && !row.parent_title.is_empty() {
        fit(
            &BrowserMessage::Parent(row.parent_title).render(language),
            (width / 3).min(available.saturating_sub(12)),
        )
    } else {
        String::new()
    };
    let title_width = available.saturating_sub(if parent.is_empty() {
        0
    } else {
        parent.width() + 3
    });
    let title = fit(&format!("{pending}{uncertainty}{}", row.title), title_width);
    let title_padding = title_width.saturating_sub(title.width());
    let mut first = vec![
        Span::raw(marker),
        Span::styled(status, Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(crate::ui::text_width::glyphs::separator()),
        Span::raw(title),
    ];
    if !parent.is_empty() {
        first.push(Span::styled(
            crate::ui::text_width::glyphs::formatted!(
                "{} · {parent}",
                "{} | {parent}",
                " ".repeat(title_padding)
            ),
            Style::default().fg(theme::MUTED),
        ));
    }
    let clocks = match (row.secondary_age.is_empty(), row.state_age.is_empty()) {
        (true, _) => row.state_age.to_owned(),
        (_, true) => row.secondary_age.to_owned(),
        _ => crate::ui::text_width::glyphs::formatted!(
            "{} · {}",
            "{} | {}",
            row.secondary_age,
            row.state_age
        ),
    };
    let available = width.saturating_sub(2);
    let clocks = fit(&clocks, (width / 2).min(available));
    let mut second = vec![Span::raw("  ")];
    let detail_width = if clocks.is_empty() {
        available
    } else {
        let used = clocks.width() + 3;
        second.push(Span::styled(clocks, Style::default().fg(theme::MUTED)));
        second.push(Span::raw(crate::ui::text_width::glyphs::separator()));
        available.saturating_sub(used)
    };
    second.push(Span::styled(
        fit(row.secondary, detail_width),
        Style::default().fg(theme::MUTED),
    ));
    (Line::from(first), Line::from(second))
}

fn fit(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.into();
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for grapheme in text.graphemes(true) {
        let cells = grapheme.width();
        if used + cells + 1 > width {
            break;
        }
        out.push_str(grapheme);
        used += cells;
    }
    out.push_str(crate::ui::text_width::glyphs::ellipsis());
    out
}

fn tail_path(path: &str, width: usize) -> String {
    let path = one_line(path);
    if path.width() <= width {
        return path;
    }
    if width == 0 {
        return String::new();
    }
    let mut suffix = Vec::new();
    let mut used = 1;
    for grapheme in path.graphemes(true).rev() {
        let cells = grapheme.width();
        if used + cells > width {
            break;
        }
        suffix.push(grapheme);
        used += cells;
    }
    format!(
        "{}{}",
        crate::ui::text_width::glyphs::ellipsis(),
        suffix.into_iter().rev().collect::<String>()
    )
}

fn activity_column_label(thread: &ThreadSummary, language: UiLanguage) -> &str {
    if thread.thread_id.starts_with("draft:") {
        &thread.state
    } else {
        crate::watch::phase_label(thread.activity, language, false)
    }
}
fn format_reply_waits(human: u64, exact: bool, threads: u64, language: UiLanguage) -> String {
    let human = if exact {
        human.to_string()
    } else {
        format!("{human}+")
    };
    let has_human = human != "0";
    match language {
        UiLanguage::En if has_human && threads > 0 => {
            format!(" · {} human decisions · {} thread replies", human, threads)
        }
        UiLanguage::En if has_human => format!(" · {} human decisions", human),
        UiLanguage::En if threads > 0 => format!(" · {} thread replies", threads),
        UiLanguage::Ja if has_human && threads > 0 => {
            format!(" · 人の判断待ち{}件・スレッド返信待ち{}件", human, threads)
        }
        UiLanguage::Ja if has_human => format!(" · 人の判断待ち{}件", human),
        UiLanguage::Ja if threads > 0 => format!(" · スレッド返信待ち{}件", threads),
        _ => String::new(),
    }
}

fn activity_label(thread: &ThreadSummary, language: UiLanguage) -> &str {
    if thread.thread_id.starts_with("draft:") {
        &thread.state
    } else {
        crate::watch::phase_label(thread.activity, language, true)
    }
}
fn activity_style(phase: shellboy_protocol::activity::ActivityPhase) -> Style {
    use shellboy_protocol::activity::ActivityPhase::*;
    state_style(match phase {
        Preparing | AwaitingModel | Tools | Running | Continuing => "running",
        Retrying | Waiting | Background => "waiting",
        Stopping => "stopping",
        Recovery | Failed => "failed",
        Completed => "completed",
        _ => "idle",
    })
}

fn state_style(value: &str) -> Style {
    Style::default().fg(match value {
        "preparing" | "running" | "live" => theme::ACCENT,
        "waiting" | "stopping" => theme::WARNING,
        "recovery_wait" | "failed" => theme::ATTENTION,
        "completed" => theme::SUCCESS,
        // Inherit the row's foreground for inactive/unknown states so the
        // selected row keeps its contrasting foreground on light terminals.
        _ => return Style::default(),
    })
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
fn japanese_browser() -> ThreadBrowser {
    let mut browser = ThreadBrowser::default();
    browser.set_language(UiLanguage::Ja);
    browser
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
fn japanese_config() -> Facts {
    Facts {
        language: UiLanguage::Ja,
        ..Default::default()
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_glyphs_follow_policy_without_rewriting_filter_values() {
        use crate::ui::text_width::{self, UnicodeWidthStr};
        let raw = "user | · > → │";
        for (observed, arrows, separator) in [
            (Some(1), "↑↓", " · "),
            (Some(2), "^v", " | "),
            (None, "^v", " | "),
        ] {
            text_width::set_terminal_width(observed);
            for language in [UiLanguage::En, UiLanguage::Ja] {
                let keys = BrowserText::ListFullKeys.render(language);
                assert!(keys.contains(arrows), "{observed:?} {language:?}: {keys}");
                let filter = BrowserMessage::Filter {
                    query: raw,
                    error: Some(raw),
                    notice: None,
                }
                .render(language);
                assert_eq!(filter.matches(raw).count(), 2, "{filter}");
                assert!(filter.contains(separator), "{filter}");
                assert!(filter.width() <= 120);
                let title = BrowserMessage::UnconfirmedTitle(raw).render(language);
                assert!(title.contains(raw), "{title}");
            }
        }
        text_width::clear_terminal_width();
    }

    #[test]
    fn sibling_tree_glyphs_follow_width_and_preserve_titles() {
        use crate::ui::text_width::{self, UnicodeWidthStr};
        let title = "user | · → │ title";
        for policy in [Some(1), Some(2), None] {
            text_width::set_terminal_width(policy);
            for language in [UiLanguage::En, UiLanguage::Ja] {
                let mut first = thread("first", Some("parent"));
                first.title = title.into();
                let mut browser = ThreadBrowser {
                    items: vec![
                        thread("parent", None),
                        first,
                        thread("last", Some("parent")),
                    ],
                    ..japanese_browser()
                };
                browser.set_language(language);
                let rows = browser.rows();
                let first = rows
                    .iter()
                    .find(|row| browser.items[row.index].thread_id == "first")
                    .unwrap();
                let last = rows
                    .iter()
                    .find(|row| browser.items[row.index].thread_id == "last")
                    .unwrap();
                for width in [80, 120] {
                    let first_label =
                        browser.label(first, &browser.items[first.index], false, false, width);
                    let last_label =
                        browser.label(last, &browser.items[last.index], false, false, width);
                    let (middle, end) = if policy == Some(1) {
                        ("├─", "└─")
                    } else {
                        ("+-", "\\-")
                    };
                    assert!(first_label.contains(middle), "{policy:?} {first_label}");
                    assert!(last_label.contains(end), "{policy:?} {last_label}");
                    assert!(first_label.contains(title), "{first_label}");
                    assert!(first_label.width() <= width && last_label.width() <= width);
                    assert_eq!(browser.items[first.index].title, title);
                }
            }
        }
        text_width::clear_terminal_width();
    }

    #[test]
    fn sibling_tree_rows_distinguish_middle_and_last_with_invariant_marks() {
        let browser = ThreadBrowser {
            items: vec![
                thread("parent", None),
                thread("first", Some("parent")),
                thread("last", Some("parent")),
            ],
            ..japanese_browser()
        };
        let rows = browser.rows();
        let first = rows
            .iter()
            .find(|row| browser.items[row.index].thread_id == "first")
            .unwrap();
        let last = rows
            .iter()
            .find(|row| browser.items[row.index].thread_id == "last")
            .unwrap();
        let first_label = browser.label(first, &browser.items[first.index], false, false, 100);
        let last_label = browser.label(last, &browser.items[last.index], false, false, 100);
        assert!(first_label.contains("+-"), "{first_label}");
        assert!(last_label.contains("\\-"), "{last_label}");
    }

    #[test]
    fn ux_title_uses_the_same_conversation_term_as_its_rows() {
        let shown = text(&capture(&[thread("fixture", None)], 0, 60, 18, None));
        assert!(shown.contains("会話一覧 |"), "{shown}");
        assert!(!shown.contains("スレッド"));
        let mut browser = japanese_browser();
        browser.open_watch::<std::convert::Infallible>(String::new(), None, None);
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(60, 18)).unwrap();
        terminal
            .draw(|frame| browser.draw(frame, frame.area(), None, true))
            .unwrap();
        let watch = text(terminal.backend().buffer());
        assert!(watch.contains("作業の監視 |"), "{watch}");
        assert!(
            !watch.contains("会話一覧 |"),
            "List and Watch have distinct task meanings"
        );
    }
    #[test]
    fn ux_compact_read_failure_keeps_failure_and_return_visible_without_context_rows() {
        let shown = text(&capture(&[], 0, 35, 10, Some("fixture unavailable")));
        assert!(
            shown.contains("取得失敗") && shown.contains("Esc戻る"),
            "{shown}"
        );
    }
    #[test]
    fn narrow_footer_preserves_action_meanings_instead_of_naked_keys() {
        let rows = vec![thread("fixture", None)];
        for (width, height) in [(60, 18), (120, 38)] {
            let shown = text(&capture(&rows, 0, width, height, None));
            // The single-line wide footer trades Ctrl+R for the archive keys (F1 names it).
            let meanings: &[&str] = if width >= 100 {
                &["Esc戻る", "Enter切替", "F1会話情報", "Ctrl+Aアーカイブ"]
            } else {
                &["Esc戻る", "Enter切替", "F1情報", "Ctrl+Aアーカイブ"]
            };
            for meaning in meanings {
                assert!(
                    shown.contains(meaning),
                    "{width}x{height}: missing{meaning}: {shown}"
                );
            }
        }
        let tiny = text(&capture(&rows, 0, 35, 10, None));
        assert!(
            tiny.contains("Esc戻る") && tiny.contains("Enter切替"),
            "{tiny}"
        );
    }
    #[test]
    fn deletion_keys_only_request_confirmation_and_preserve_filter_editing() {
        let mut browser = ThreadBrowser {
            visible: true,
            items: vec![thread("first", None), thread("chosen", None)],
            selected: 1,
            filter: "query".into(),
            ..japanese_browser()
        };
        let generation = browser.generation();
        for key in [
            KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE),
            KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL),
        ] {
            assert!(
                matches!(browser.key::<std::convert::Infallible>(key), ThreadOutcome::Delete(id) if id == "chosen")
            );
            assert_eq!(browser.items.len(), 2, "confirmation is not deletion");
            assert_eq!(browser.filter(), "query");
            assert_eq!(browser.generation(), generation);
        }
        let release =
            KeyEvent::new_with_kind(KeyCode::Delete, KeyModifiers::NONE, KeyEventKind::Release);
        assert!(matches!(
            browser.key::<std::convert::Infallible>(release),
            ThreadOutcome::None
        ));
        browser
            .key::<std::convert::Infallible>(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        assert_eq!(browser.filter(), "queryd");
        browser
            .key::<std::convert::Infallible>(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        assert_eq!(browser.filter(), "query");
        browser.key::<std::convert::Infallible>(KeyEvent::new(
            KeyCode::Char('D'),
            KeyModifiers::SHIFT,
        ));
        browser
            .key::<std::convert::Infallible>(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
        assert_eq!(browser.filter(), "queryD ");
        browser
            .key::<std::convert::Infallible>(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        browser
            .key::<std::convert::Infallible>(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        assert_eq!(browser.filter(), "query");
        browser.items[1].thread_id = "draft:local".into();
        assert!(
            matches!(browser.key::<std::convert::Infallible>(KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE)),
            ThreadOutcome::Info(message) if message.contains("未送信の下書き"))
        );
        browser.items.clear();
        browser.invalidate_tree();
        assert!(matches!(
            browser.key::<std::convert::Infallible>(KeyEvent::new(
                KeyCode::Delete,
                KeyModifiers::NONE
            )),
            ThreadOutcome::None
        ));
    }

    #[test]
    fn confirmed_deletion_selects_visible_neighbor_and_fences_older_pages() {
        let mut browser = ThreadBrowser {
            visible: true,
            items: vec![
                thread("parent", None),
                thread("child", Some("parent")),
                thread("chosen", None),
                thread("next", None),
            ],
            selected: 2,
            filter: "fixture".into(),
            next_cursor: Some("page-two".into()),
            ..japanese_browser()
        };
        browser.collapsed.insert("parent".into());
        let old_generation = browser.generation();
        browser.remove_deleted(&["chosen".into()]);
        assert_eq!(browser.items[browser.selected].thread_id, "next");
        assert_eq!(browser.filter(), "fixture");
        assert_eq!(browser.next_cursor(), Some("page-two"));
        assert!(browser.collapsed.contains("parent"));
        assert!(!browser.apply(
            old_generation,
            0,
            None,
            vec![thread("chosen", None)],
            vec![],
            None,
            vec![],
            None
        ));
        assert!(!browser.items.iter().any(|row| row.thread_id == "chosen"));
        browser.remove_deleted(&["next".into()]);
        assert_eq!(browser.items[browser.selected].thread_id, "parent");
        browser.remove_deleted(&["parent".into()]);
        assert_eq!(browser.items[browser.selected].thread_id, "child");
        assert!(!browser.collapsed.contains("parent"));
        browser.remove_deleted(&["child".into()]);
        assert!(browser.items.is_empty());
        assert_eq!(browser.selected, 0);
    }

    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies UI clock samples for explicit scheduling boundaries or saved observation rows"
    )]
    fn deletion_keeps_surviving_selection_and_reschedules_only_pending_visible_reads() {
        let mut browser = ThreadBrowser {
            visible: true,
            loading: true,
            items: vec![thread("first", None), thread("chosen", None)],
            selected: 1,
            filter: "latest".into(),
            ..japanese_browser()
        };
        browser.remove_deleted(&["first".into()]);
        assert_eq!(browser.items[browser.selected].thread_id, "chosen");
        let generation = browser.generation();
        let due = browser
            .filter_deadline
            .expect("pending visible request has a deadline");
        assert!(
            matches!(browser.take_filter_request::<std::convert::Infallible>(due),
            Some(UiAction::LoadThreads { generation: g, cursor: None, filter,.. })
            if g == generation && filter == "latest")
        );
        assert!(
            browser
                .take_filter_request::<std::convert::Infallible>(due)
                .is_none()
        );
        browser.close();
        browser.remove_deleted(&["chosen".into()]);
        assert!(browser.filter_wait(crate::test_clock::std_now()).is_none());
        assert!(!browser.loading);
    }

    #[test]
    fn tiny_browser_does_not_consume_a_notice_whose_header_is_hidden() {
        let mut browser = japanese_browser();
        browser.notice("unseen deletion warning".into());
        browser.open::<std::convert::Infallible>(String::new(), vec![], None);
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(8, 5)).unwrap();
        terminal
            .draw(|frame| browser.draw(frame, frame.area(), None, true))
            .unwrap();
        assert!(!browser.notice_seen.get());
        browser.close();
        browser.open::<std::convert::Infallible>(String::new(), vec![], None);
        assert_eq!(browser.notice.as_deref(), Some("unseen deletion warning"));
    }

    #[test]
    fn deletion_notice_and_selected_information_keep_the_next_keys_visible() {
        let mut browser = ThreadBrowser {
            visible: true,
            items: vec![thread("chosen", None)],
            ..japanese_browser()
        };
        browser.notice("削除できません: 作業開始後に状態が変わりました".into());
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
        terminal
            .draw(|frame| browser.draw(frame, frame.area(), None, true))
            .unwrap();
        let shown = text(terminal.backend().buffer());
        assert!(shown.contains("削除できません"), "{shown}");
        assert!(!shown.contains("取得失敗"), "{shown}");
        assert!(shown.contains("Delete/Ctrl+D"), "{shown}");
        let ThreadOutcome::Info(info) = browser
            .key::<std::convert::Infallible>(KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE))
        else {
            panic!("selected item information expected");
        };
        for key in [
            "Delete / Ctrl+D",
            "fn+delete",
            "D/Space",
            "N/Esc",
            "Backspace",
        ] {
            assert!(info.contains(key), "{info}");
        }
    }

    #[test]
    fn prepared_times_are_bound_to_id_and_raw_revision_and_draw_only_reads_labels() {
        let mut row = thread("t", None);
        let mut tree = ThreadBrowser {
            items: vec![row.clone()],
            ..japanese_browser()
        };
        tree.update_times(vec![ThreadDisplayTime {
            thread_id: row.thread_id.clone(),
            raw_updated_at: row.updated_at.clone(),
            date_time: "12-31 23:59".into(),
            time: "23:59".into(),
        }]);
        assert_eq!(tree.short_time(&row, 11), "12-31 23:59");
        assert_eq!(tree.short_time(&row, 5), "23:59");
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
        terminal
            .draw(|frame| tree.draw(frame, frame.area(), None, true))
            .unwrap();
        assert!(text(terminal.backend().buffer()).contains("12-31 23:59"));
        row.updated_at = "UNKNOWN".into();
        assert_eq!(tree.short_time(&row, 11), "UNKNOWN");
        tree.items = vec![row.clone()];
        tree.invalidate_tree();
        tree.update_times(vec![]);
        assert!(tree.display_times.is_empty(), "stale labels are evicted");
        row.thread_id = "other".into();
        assert_eq!(tree.short_time(&row, 11), "UNKNOWN");
    }

    fn thread(id: &str, parent: Option<&str>) -> ThreadSummary {
        ThreadSummary {
            detail_revision: 0,
            has_children: false,
            title_fallback: None,
            descendants: None,
            title_truncated: false,
            activity_detail: None,
            latest_completion: None,
            awaiting_reply: 0,
            awaiting_thread_replies: 0,
            awaiting_named_count_exact: true,
            awaiting_named_count: 0,
            awaiting_thread_count: 0,
            awaiting_thread_count_exact: true,
            awaiting_replies_count_exact: true,
            awaiting_named_oldest_at: None,
            awaiting_replies: 0,
            archived_at: None,
            tags: Vec::new(),
            last_end_message: None,
            last_input: None,
            activity: shellboy_protocol::activity::ActivityPhase::Idle,
            latest_run_stop_reason: None,
            revisit: None,
            thread_id: id.into(),
            parent_thread_id: parent.map(Into::into),
            title: format!("会話 {id}"),
            cwd: format!("/workspace/{id}"),
            state: "running".into(),
            updated_at: "2026-10-25T09:30:00Z".into(),
            created_at: None,
            excerpt: "**選択した会話の抜粋**".into(),
            excerpt_complete: true,
        }
    }

    #[test]
    fn every_activity_fits_the_actual_state_column_without_using_selected_details() {
        use shellboy_protocol::activity::ActivityPhase::*;
        let phases = [
            Idle,
            Sending,
            Reflecting,
            Preparing,
            AwaitingModel,
            Retrying,
            Receiving,
            Tools,
            Running,
            Waiting,
            Background,
            Continuing,
            Stopping,
            Recovery,
            Failed,
            Stopped,
            Completed,
        ];
        for phase in phases {
            assert!(phase.column_label().width() <= 8, "{phase:?}");
            let mut item = thread("row44", None);
            item.title = "Fixture".into();
            item.activity = phase;
            // Native state intentionally differs: the column must use activity.
            item.state = "completed".into();
            for width in [
                28, 29, 35, 43, 44, 47, 48, 51, 52, 64, 67, 68, 71, 72, 90, 93, 94, 97, 98, 120,
            ] {
                for height in [10, 20] {
                    let buffer = capture(&[item.clone()], 0, width, height, None);
                    let (x, y) = (0..buffer.area.height)
                        .find_map(|y| {
                            (0..buffer.area.width.saturating_sub(2)).find_map(|x| {
                                (buffer[(x, y)].symbol() == "状"
                                    && buffer[(x + 2, y)].symbol() == "態")
                                    .then_some((x, y))
                            })
                        })
                        .unwrap_or_else(|| {
                            panic!(
                                "state header missing {phase:?} {width}x{height}\n{}",
                                text(&buffer)
                            )
                        });
                    // Measure the localized label in the actual first data row,
                    // never selected details or a historical fixed column width.
                    let mut shown = String::new();
                    let mut col = x;
                    while col < x + phase.column_label().width() as u16 {
                        let symbol = buffer[(col, y + 1)].symbol();
                        shown.push_str(symbol);
                        col += symbol.width().max(1) as u16;
                    }
                    assert_eq!(
                        shown.trim_end(),
                        phase.column_label(),
                        "{phase:?} {width}x{height}"
                    );
                    assert!(!shown.contains('.'));
                }
            }
        }
        assert_eq!(Background.column_label(), "背景処理");
        assert_eq!(Idle.column_label(), "未実行");
        assert_eq!(Background.label(), "回答済み背景処理中");
        assert_eq!(Idle.label(), "入力できます");
    }

    #[test]
    fn activity_column_does_not_confuse_completed_answer_with_completed_work() {
        let mut item = thread("background", None);
        item.state = "completed".into();
        item.activity = shellboy_protocol::activity::ActivityPhase::Background;
        assert_eq!(activity_label(&item, UiLanguage::Ja), item.activity.label());
        assert_ne!(activity_style(item.activity), state_style(&item.state));
        item.activity = shellboy_protocol::activity::ActivityPhase::Continuing;
        assert_eq!(activity_label(&item, UiLanguage::Ja), "実行継続中");
    }

    #[test]
    fn app_exit_marker_uses_only_latest_reason_and_refresh_clears_it() {
        use ratatui::{Terminal, backend::TestBackend};
        for reason in [
            Some("previous_instance_interrupted"),
            Some("app_shutdown"),
            Some("explicit_stop"),
            None,
        ] {
            let mut item = thread("t", None);
            item.title = "Work".into();
            item.state = if reason.is_some() {
                "stopped"
            } else {
                "completed"
            }
            .into();
            item.latest_run_stop_reason = reason.map(str::to_owned);
            let marked = matches!(
                reason,
                Some("previous_instance_interrupted" | "app_shutdown")
            );
            let mut browser = japanese_browser();
            browser.open::<std::convert::Infallible>(String::new(), vec![], Some("t".into()));
            assert!(browser.apply(
                browser.generation(),
                0,
                None,
                vec![item.clone()],
                vec![],
                None,
                vec![],
                None
            ));
            for width in [120, 24] {
                let mut terminal = Terminal::new(TestBackend::new(width, 20)).unwrap();
                terminal
                    .draw(|frame| browser.draw(frame, frame.area(), None, true))
                    .unwrap();
                let shown = text(terminal.backend().buffer());
                assert_eq!(
                    shown.contains("[exit]"),
                    marked,
                    "{reason:?}, width={width}"
                );
                if width == 120 {
                    assert_eq!(shown.contains("アプリ終了による中断"), marked);
                    assert!(
                        shown.contains(activity_label(&item, UiLanguage::Ja)),
                        "ordinary state must remain visible: {shown}"
                    );
                }
            }
            item.latest_run_stop_reason = None;
            item.state = "running".into();
            assert!(browser.apply(
                browser.generation(),
                0,
                None,
                vec![item],
                vec![],
                None,
                vec![],
                None
            ));
            let row = &browser.rows()[0];
            assert!(
                !browser
                    .label(row, &browser.items[0], true, false, 80)
                    .contains("[exit]")
            );
        }
    }

    #[test]
    fn revisit_row_reserves_space_and_clears_on_new_run() {
        let mut item = thread("t", None);
        item.title = "Long title ".repeat(20);
        item.revisit = Some(shellboy_protocol::history_reply::RevisitSummary {
            pending: true,
            consumed_count: 5,
        });
        let browser = ThreadBrowser {
            items: vec![item.clone()],
            ..japanese_browser()
        };
        let row = &browser.rows()[0];
        assert!(browser.label(row, &item, true, false, 90).contains("↻5+"));
        assert!(browser.label(row, &item, true, false, 24).contains("↻5+"));
        item.revisit = None;
        assert!(!browser.label(row, &item, true, false, 90).contains("↻"));
    }

    #[test]
    fn revisit_list_drawing_uses_shared_compact_label_in_both_languages_and_widths() {
        use shellboy_protocol::history_reply::RevisitSummary;
        let states = [
            (
                Some(RevisitSummary {
                    consumed_count: 3,
                    pending: false,
                }),
                Some("↻3"),
            ),
            (
                Some(RevisitSummary {
                    consumed_count: 3,
                    pending: true,
                }),
                Some("↻3+"),
            ),
            (
                Some(RevisitSummary {
                    consumed_count: 0,
                    pending: true,
                }),
                Some("↻0+"),
            ),
            (
                Some(RevisitSummary {
                    consumed_count: 0,
                    pending: false,
                }),
                None,
            ),
        ];
        for language in [UiLanguage::Ja, UiLanguage::En] {
            for width in [80, 120] {
                for (revisit, expected) in &states {
                    let mut row = thread("t03", None);
                    row.title = "Revisit fixture".into();
                    row.revisit = revisit.clone();
                    let rendered = text(&capture_in(&[row], 0, width, 20, None, language));
                    if let Some(expected) = expected {
                        assert!(
                            rendered.contains(expected),
                            "{language:?} {width}: {rendered}"
                        );
                    } else {
                        assert!(!rendered.contains("↻"), "{language:?} {width}: {rendered}");
                    }
                }
            }
        }
    }

    #[test]
    fn revisit_watch_drawing_uses_shared_compact_label_in_both_languages_and_widths() {
        use crate::thread_patch::WatchSummary;
        use crate::ui::text_width::UnicodeWidthStr;
        use crate::watch::{WatchDetail, WatchState};
        use shellboy_protocol::history_reply::RevisitSummary;
        let states = [
            (
                Some(RevisitSummary {
                    consumed_count: 3,
                    pending: false,
                }),
                Some("↻3"),
            ),
            (
                Some(RevisitSummary {
                    consumed_count: 3,
                    pending: true,
                }),
                Some("↻3+"),
            ),
            (
                Some(RevisitSummary {
                    consumed_count: 0,
                    pending: true,
                }),
                Some("↻0+"),
            ),
            (
                Some(RevisitSummary {
                    consumed_count: 0,
                    pending: false,
                }),
                None,
            ),
        ];
        for language in [UiLanguage::Ja, UiLanguage::En] {
            for width in [80_u16, 120_u16] {
                for (revisit, expected) in &states {
                    let mut state = WatchState::default();
                    state.set_language(language);
                    assert!(state.open(
                        1,
                        vec![WatchSummary {
                            thread_id: "t".into(),
                            title: "Watch fixture".into(),
                            phase: shellboy_protocol::activity::ActivityPhase::Completed,
                            updated_at: "saved".into(),
                            latest_run_id: Some("run".into()),
                            created_at: None,
                            interrupted: false,
                        }]
                    ));
                    let detail = WatchDetail {
                        thread_id: "t".into(),
                        latest_run_id: Some("run".into()),
                        answer_id: Some("answer".into()),
                        turn_id: Some("turn".into()),
                        turn_generation: Some(1),
                        phase: shellboy_protocol::activity::ActivityPhase::Completed,
                        parent_title: None,
                        state_age: None,
                        model_request_age: None,
                        work: None,
                        recovery_reason: None,
                        answer_preview: Some("answer".into()),
                        pending_messages: Some((0, true)),
                        refused_readers: Vec::new(),
                        shell_selection_limited: false,
                        revisit: revisit.clone(),
                    };
                    assert!(state.apply_detail(1, 1, detail.prepare()));
                    state.set_language(language);
                    let row = state.row("t").unwrap();
                    let (first, second) =
                        watch_lines(&row, language, " ", "", "", usize::from(width));
                    let rendered_lines = [first, second]
                        .into_iter()
                        .map(|line| {
                            line.spans
                                .into_iter()
                                .map(|span| span.content.into_owned())
                                .collect::<String>()
                        })
                        .collect::<Vec<_>>();
                    let rendered = rendered_lines.join("\n");
                    if let Some(expected) = expected {
                        assert!(
                            rendered.contains(expected),
                            "{language:?} {width}: {rendered}"
                        );
                    } else {
                        assert!(!rendered.contains("↻"), "{language:?} {width}: {rendered}");
                    }
                    for line in rendered_lines {
                        assert!(
                            line.width() <= usize::from(width),
                            "{language:?} {width}: {line}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn state_colors_survive_selection_narrow_widths_and_same_id_refresh() {
        use ratatui::{Terminal, backend::TestBackend};
        let states = [
            ("running", theme::ACCENT),
            ("preparing", theme::ACCENT),
            ("live", theme::ACCENT),
            ("waiting", theme::WARNING),
            ("stopping", theme::WARNING),
            ("recovery_wait", theme::ATTENTION),
            ("failed", theme::ATTENTION),
            ("completed", theme::SUCCESS),
            ("stopped", theme::MUTED),
            ("idle", theme::MUTED),
            ("draft", theme::MUTED),
            ("future_state", theme::MUTED),
        ];
        let items = states
            .iter()
            .enumerate()
            .map(|(i, (state, _))| {
                let mut item = thread(&format!("s{i}"), None);
                item.title = format!("Q{i:02}");
                item.state = (*state).into();
                item.activity = match *state {
                    "live" => shellboy_protocol::activity::ActivityPhase::Continuing,
                    "draft" | "future_state" => shellboy_protocol::activity::ActivityPhase::Idle,
                    "recovery_wait" => shellboy_protocol::activity::ActivityPhase::Recovery,
                    other => serde_json::from_value(serde_json::json!(other)).unwrap(),
                };
                item
            })
            .collect::<Vec<_>>();
        let mut tree = japanese_browser();
        tree.open::<std::convert::Infallible>(String::new(), vec![], Some("s7".into()));
        let generation = tree.generation();
        assert!(tree.apply(
            generation,
            0,
            None,
            items.clone(),
            vec![],
            None,
            vec![],
            None
        ));
        assert_eq!(
            tree.table_state.borrow().offset(),
            0,
            "first preferred selection has no prior viewport anchor"
        );
        let find_title = |buffer: &ratatui::buffer::Buffer, title: &str| {
            buffer
                .content
                .chunks(buffer.area.width as usize)
                .find_map(|row| {
                    row.windows(title.len())
                        .find(|cells| {
                            cells.iter().map(|cell| cell.symbol()).collect::<String>() == title
                        })
                        .map(|cells| cells[0].clone())
                })
                .expect("thread title visible")
        };
        for width in [120, 24] {
            let mut terminal = Terminal::new(TestBackend::new(width, 40)).unwrap();
            terminal
                .draw(|frame| tree.draw(frame, frame.area(), None, true))
                .unwrap();
            for (i, (_, color)) in states.iter().enumerate() {
                let cell = find_title(terminal.backend().buffer(), &format!("Q{i:02}"));
                assert_eq!(cell.fg, *color, "width={width}, state={}", states[i].0);
                if i == 7 {
                    assert_eq!(cell.bg, theme::SELECTION_BACKGROUND);
                }
            }
        }
        let mut refreshed = items;
        let refreshed_target = refreshed
            .iter_mut()
            .find(|row| row.thread_id == "s7")
            .unwrap();
        refreshed_target.state = "recovery_wait".into();
        refreshed_target.activity = shellboy_protocol::activity::ActivityPhase::Recovery;
        assert!(tree.apply(generation, 0, None, refreshed, vec![], None, vec![], None));
        assert_eq!(tree.items()[tree.selected()].thread_id, "s7");
        let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
        terminal
            .draw(|frame| tree.draw(frame, frame.area(), None, true))
            .unwrap();
        assert_eq!(
            find_title(terminal.backend().buffer(), "Q07").fg,
            theme::ATTENTION
        );
        let mut inactive = tree.items().to_vec();
        let inactive_target = inactive
            .iter_mut()
            .find(|row| row.thread_id == "s7")
            .unwrap();
        inactive_target.state = "idle".into();
        inactive_target.activity = shellboy_protocol::activity::ActivityPhase::Idle;
        assert!(tree.apply(generation, 0, None, inactive, vec![], None, vec![], None));
        terminal
            .draw(|frame| tree.draw(frame, frame.area(), None, true))
            .unwrap();
        let selected = find_title(terminal.backend().buffer(), "Q07");
        assert_eq!(selected.fg, theme::SELECTION_FOREGROUND);
        assert_eq!(selected.bg, theme::SELECTION_BACKGROUND);
    }

    #[test]
    fn forest_preserves_root_and_sibling_source_order_and_folds_descendants() {
        let threads = vec![
            thread("a2", Some("a")),
            thread("b", None),
            thread("a", None),
            thread("a1", Some("a")),
            thread("grand", Some("a2")),
        ];
        let mut tree = ThreadBrowser {
            items: threads.clone(),
            ..japanese_browser()
        };
        assert_eq!(tree.visible_indices(), [1, 2, 0, 4, 3]);
        assert_eq!(tree.parent_index(4), Some(0));
        assert!(tree.collapse(2));
        assert_eq!(tree.visible_indices(), [1, 2]);
        assert!(!tree.collapse(2));
        tree.reveal(4);
        assert_eq!(tree.visible_indices(), [1, 2, 0, 4, 3]);
        assert!(tree.collapse(0));
        assert_eq!(tree.visible_indices(), [1, 2, 0, 3]);
        assert!(tree.expand(0));
        assert!(!tree.collapse(4));
    }

    #[test]
    fn tree_cache_survives_paints_navigation_and_clock_labels_until_structure_changes() {
        let mut tree = ThreadBrowser {
            items: vec![
                thread("parent", None),
                thread("child", Some("parent")),
                thread("other", None),
            ],
            ..japanese_browser()
        };
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 20)).unwrap();
        for _ in 0..5 {
            terminal
                .draw(|frame| tree.draw(frame, frame.area(), None, true))
                .unwrap();
            tree.key::<std::convert::Infallible>(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
            tree.key::<std::convert::Infallible>(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
            tree.update_times(vec![]);
        }
        assert_eq!(
            tree.tree_rebuilds.get(),
            1,
            "paint, focus and clocks reuse the tree"
        );
        assert!(tree.collapse(0));
        assert_eq!(tree.visible_indices(), [0, 2]);
        assert_eq!(tree.tree_rebuilds.get(), 2);
        assert!(!tree.collapse(0));
        tree.rows();
        assert_eq!(
            tree.tree_rebuilds.get(),
            2,
            "a repeated collapse changes no facts"
        );
        let generation = tree.generation();
        assert!(tree.apply(
            generation,
            0,
            None,
            vec![thread("replacement", None)],
            vec![],
            None,
            vec![],
            None
        ));
        assert_eq!(tree.visible_indices(), [0]);
        assert_eq!(tree.items()[0].thread_id, "replacement");
        assert_eq!(tree.tree_rebuilds.get(), 3);
        assert!(!tree.apply(
            generation.wrapping_add(1),
            0,
            None,
            vec![],
            vec![],
            None,
            vec![],
            None
        ));
        tree.rows();
        assert_eq!(
            tree.tree_rebuilds.get(),
            3,
            "a rejected response changes no cache"
        );
    }

    #[test]
    fn refreshed_tree_and_removal_keep_selected_identity_and_table_screen_row() {
        let items = (0..60)
            .map(|index| thread(&format!("t{index:02}"), None))
            .collect::<Vec<_>>();
        let mut tree = ThreadBrowser {
            items: items.clone(),
            ..japanese_browser()
        };
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 20)).unwrap();
        tree.key::<std::convert::Infallible>(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
        terminal
            .draw(|frame| tree.draw(frame, frame.area(), None, true))
            .unwrap();
        for _ in 0..5 {
            tree.key::<std::convert::Infallible>(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        }
        terminal
            .draw(|frame| tree.draw(frame, frame.area(), None, true))
            .unwrap();
        let selected = tree.items()[tree.selected()].thread_id.clone();
        let screen_row = tree.selected_screen_row();
        assert!(tree.table_state.borrow().offset() > 0);
        let mut reordered = items;
        reordered.rotate_left(10);
        assert!(tree.apply(
            tree.generation(),
            0,
            None,
            reordered,
            vec![],
            None,
            vec![],
            None
        ));
        terminal
            .draw(|frame| tree.draw(frame, frame.area(), None, true))
            .unwrap();
        assert_eq!(tree.items()[tree.selected()].thread_id, selected);
        assert_eq!(tree.selected_screen_row(), screen_row);
        tree.remove_deleted(&["t10".into(), "t11".into()]);
        terminal
            .draw(|frame| tree.draw(frame, frame.area(), None, true))
            .unwrap();
        assert_eq!(tree.items()[tree.selected()].thread_id, selected);
        assert_eq!(tree.selected_screen_row(), screen_row);
        let position = tree.selected_position().unwrap();
        let next = tree.items()[tree.visible_indices()[position + 1]]
            .thread_id
            .clone();
        tree.remove_deleted(&[selected]);
        terminal
            .draw(|frame| tree.draw(frame, frame.area(), None, true))
            .unwrap();
        assert_eq!(tree.items()[tree.selected()].thread_id, next);
        assert_eq!(tree.selected_screen_row(), screen_row);
    }

    #[test]
    fn growing_the_browser_reveals_rows_that_now_fit_without_losing_selection() {
        let mut tree = ThreadBrowser {
            items: (0..12)
                .map(|index| thread(&format!("t{index:02}"), None))
                .collect(),
            ..japanese_browser()
        };
        tree.key::<std::convert::Infallible>(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
        let mut small =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 15)).unwrap();
        small
            .draw(|frame| tree.draw(frame, frame.area(), None, true))
            .unwrap();
        assert!(tree.table_state.borrow().offset() > 0);
        let rebuilds = tree.tree_rebuilds.get();
        let mut large =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 40)).unwrap();
        large
            .draw(|frame| tree.draw(frame, frame.area(), None, true))
            .unwrap();
        assert_eq!(tree.table_state.borrow().offset(), 0);
        assert_eq!(tree.items()[tree.selected()].thread_id, "t11");
        assert_eq!(
            tree.tree_rebuilds.get(),
            rebuilds,
            "resizing is not a tree mutation"
        );
        let shown = text(large.backend().buffer());
        for index in 0..12 {
            assert!(
                shown.contains(&format!("t{index:02}")),
                "all rows fit after resize"
            );
        }
    }

    #[test]
    fn deleting_rows_below_selection_keeps_its_screen_row_with_a_blank_bottom() {
        let mut tree = ThreadBrowser {
            items: (0..40)
                .map(|index| thread(&format!("t{index:02}"), None))
                .collect(),
            ..japanese_browser()
        };
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 20)).unwrap();
        tree.key::<std::convert::Infallible>(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
        terminal
            .draw(|frame| tree.draw(frame, frame.area(), None, true))
            .unwrap();
        for _ in 0..3 {
            tree.key::<std::convert::Infallible>(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        }
        terminal
            .draw(|frame| tree.draw(frame, frame.area(), None, true))
            .unwrap();
        assert_eq!(tree.items()[tree.selected()].thread_id, "t36");
        let screen_row = tree.selected_screen_row();
        let offset = tree.table_state.borrow().offset();
        assert!(offset > 0);
        tree.remove_deleted(&["t37".into(), "t38".into(), "t39".into()]);
        terminal
            .draw(|frame| tree.draw(frame, frame.area(), None, true))
            .unwrap();
        assert_eq!(tree.items()[tree.selected()].thread_id, "t36");
        assert_eq!(tree.selected_screen_row(), screen_row);
        assert_eq!(tree.table_state.borrow().offset(), offset);
    }

    #[test]
    fn missing_parents_cycles_and_deep_trees_are_explicit_and_bounded() {
        let mut threads = vec![
            thread("orphan", Some("missing")),
            thread("cycle-a", Some("cycle-b")),
            thread("cycle-b", Some("cycle-a")),
            thread("self", Some("self")),
        ];
        let mut tree = ThreadBrowser {
            items: threads.clone(),
            ..japanese_browser()
        };
        let rows = tree.rows();
        assert_eq!(rows.len(), 4);
        assert!(rows[0].missing_parent);
        assert_eq!(rows.iter().filter(|row| row.cycle).count(), 2);
        for index in 0..threads.len() {
            tree.reveal(index);
        }
        assert_eq!(tree.visible_indices().len(), 4);
        for i in 0..500 {
            let parent = (i > 0).then(|| format!("deep-{}", i - 1));
            threads.push(thread(&format!("deep-{i}"), parent.as_deref()));
        }
        tree.items = threads.clone();
        tree.invalidate_tree();
        let rows = tree.rows();
        assert_eq!(rows.len(), threads.len());
        assert!(rows.iter().all(|row| row.ancestors.len() <= 8));
        // Rooted components precede the intentionally malformed cycle fixtures.
        let last = rows
            .iter()
            .find(|row| threads[row.index].thread_id == "deep-499")
            .unwrap();
        let label = tree.label(last, &threads[last.index], true, false, 30);
        assert!(label.width() <= 30);
        assert!(label.contains('.'));
    }

    fn capture(
        threads: &[ThreadSummary],
        selected: usize,
        width: u16,
        height: u16,
        error: Option<&str>,
    ) -> ratatui::buffer::Buffer {
        capture_in(threads, selected, width, height, error, UiLanguage::Ja)
    }

    fn capture_in(
        threads: &[ThreadSummary],
        selected: usize,
        width: u16,
        height: u16,
        error: Option<&str>,
        language: UiLanguage,
    ) -> ratatui::buffer::Buffer {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| {
                frame.render_widget(
                    Paragraph::new("PRIVATE BACKGROUND MUST NOT LEAK"),
                    frame.area(),
                );
                ThreadBrowser {
                    items: threads.to_vec(),
                    selected,
                    filter: "検索語".into(),
                    error: error.map(str::to_owned),
                    language,
                    ..ThreadBrowser::default()
                }
                .draw(frame, frame.area(), Some("t03"), true);
            })
            .unwrap();
        terminal.backend().buffer().clone()
    }

    pub(super) fn text(buffer: &ratatui::buffer::Buffer) -> String {
        (buffer.area.y..buffer.area.bottom())
            .map(|y| {
                let mut line = String::new();
                let mut x = buffer.area.x;
                while x < buffer.area.right() {
                    let symbol = buffer[(x, y)].symbol();
                    line.push_str(symbol);
                    // Buffer reserves a blank continuation cell for a wide
                    // glyph; it is not a space in the actual terminal text.
                    x = x.saturating_add(symbol.width().max(1) as u16);
                }
                line
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn dense_drawing_uses_one_row_per_thread_and_fixed_selected_detail() {
        let threads: Vec<_> = (0..24).map(|i| thread(&format!("t{i:02}"), None)).collect();
        let buffer = capture(&threads, 3, 120, 36, None);
        let rendered = text(&buffer);
        assert!(
            !rendered
                .lines()
                .skip(2)
                .any(|line| line.contains("PRIVATE"))
        );
        assert!(
            rendered.contains("作業場所") && rendered.contains("状態") && rendered.contains("更新")
        );
        let title_rows: Vec<_> = rendered
            .lines()
            .filter(|line| line.contains("会話 t"))
            .collect();
        assert!(title_rows.len() >= 16 && title_rows.len() < 24);
        for pair in title_rows.windows(2) {
            let first = rendered.lines().position(|line| line == pair[0]).unwrap();
            let second = rendered.lines().position(|line| line == pair[1]).unwrap();
            assert_eq!(second, first + 1);
        }
        assert_eq!(rendered.matches("選択した会話の抜粋").count(), 1);
        assert_eq!(rendered.matches("ID t03").count(), 1);
        let selected = rendered
            .lines()
            .position(|line| line.contains(">*"))
            .unwrap() as u16;
        assert_eq!(
            buffer[(60, selected)].bg,
            popup::selected_style().bg.unwrap()
        );
    }

    #[test]
    fn drawing_follows_selection_at_narrow_width_and_reports_fetch_failure() {
        let mut threads: Vec<_> = (0..80).map(|i| thread(&format!("t{i:02}"), None)).collect();
        threads[79].title = "日本語🙂e\u{301}👨‍👩‍👧‍👦".repeat(20);
        for width in [1, 10, 24, 48, 80] {
            let buffer = capture(&threads, 79, width, 15, Some("proxy unavailable"));
            let rendered = text(&buffer);
            assert!(
                !rendered
                    .lines()
                    .skip(2)
                    .any(|line| line.contains("PRIVATE"))
            );
            assert!(!rendered.contains('\u{1b}'));
            if width >= 24 {
                assert!(rendered.contains('>'));
                assert!(rendered.contains("Ctrl+R"));
            }
        }
    }

    #[test]
    fn empty_or_invisible_metadata_title_never_leaves_a_blank_conversation_label() {
        let mut thread = ThreadSummary {
            detail_revision: 0,
            has_children: false,
            title_fallback: None,
            descendants: None,
            title_truncated: false,
            activity_detail: None,
            latest_completion: None,
            awaiting_reply: 0,
            awaiting_thread_replies: 0,
            awaiting_named_count_exact: true,
            awaiting_named_count: 0,
            awaiting_thread_count: 0,
            awaiting_thread_count_exact: true,
            awaiting_replies_count_exact: true,
            awaiting_named_oldest_at: None,
            awaiting_replies: 0,
            archived_at: None,
            tags: Vec::new(),
            last_end_message: None,
            last_input: None,
            activity: shellboy_protocol::activity::ActivityPhase::Idle,
            latest_run_stop_reason: None,
            revisit: None,
            thread_id: "blank-title".into(),
            title: String::new(),
            cwd: "/synthetic".into(),
            parent_thread_id: None,
            state: "idle".into(),
            updated_at: String::new(),
            created_at: None,
            excerpt: String::new(),
            excerpt_complete: true,
        };
        let mut tree = japanese_browser();
        for title in ["", " \n\t", "\u{1b}[31m\u{1b}[0m"] {
            thread.title = title.into();
            tree.items = vec![thread.clone()];
            tree.invalidate_tree();
            let row = &tree.rows()[0];
            assert!(
                tree.label(row, &thread, false, false, 50)
                    .contains("名称未設定")
            );
        }
    }

    #[test]
    fn preview_uses_markdown_text_and_collapses_block_boundaries() {
        let input = "# 見出し\n\n**太字**と[リンク](https://example.com) `x*y`\n\n- 項目\n- 次\n\n```rust\nlet x = 1;\n```";
        assert_eq!(
            plain_preview(input, 200),
            "見出し 太字とリンク x*y 項目 次 let x = 1;"
        );
        assert_eq!(
            plain_preview("a**b**c ![画像](image.png) \\*literal\\*", 200),
            "abc 画像 *literal*"
        );
    }

    #[test]
    fn preview_removes_terminal_sequences_and_normalizes_whitespace() {
        assert_eq!(
            plain_preview(" \u{1b}[31m赤\u{1b}[0m\t色\r\n次\r行\u{3000}終\u{7} ", 200),
            "赤 色 次 行 終"
        );
        assert_eq!(
            plain_preview("[label](https://example.com)\n\n次", 200),
            "label 次"
        );
        assert!(
            !plain_preview("\u{1b}]8;;https://example.com\u{7}表示\u{1b}]8;;\u{7}", 200)
                .contains('\u{1b}')
        );
    }

    #[test]
    fn preview_limits_graphemes_including_ellipsis_and_terminal_cells() {
        let text = "e\u{301}".repeat(81);
        let preview = plain_preview(&text, 200);
        assert_eq!(preview.graphemes(true).count(), 80);
        assert_eq!(preview, format!("{}.", "e\u{301}".repeat(79)));
        assert_eq!(plain_preview(&"x".repeat(80), 80), "x".repeat(80));
        assert_eq!(plain_preview("日本語🙂", 5), "日本.");
        assert_eq!(plain_preview("👨‍👩‍👧‍👦 日本語", 3), "👨‍👩‍👧‍👦.");
        assert_eq!(plain_preview("日本語", 1), ".");
        assert_eq!(plain_preview("abc", 0), "");
        assert_eq!(plain_preview("abc", 3), "abc");
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod filter_tests {
    use super::*;
    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies UI clock samples for explicit scheduling boundaries or saved observation rows"
    )]
    fn filter_burst_invalidates_old_pages_without_emitting_each_key() {
        let now = crate::test_clock::std_now();
        let mut browser = japanese_browser();
        browser.open::<std::convert::Infallible>(String::new(), vec![], None);
        let original = browser.generation();
        for (index, ch) in "日本語".chars().enumerate() {
            let outcome = browser.key_at::<std::convert::Infallible>(
                key(KeyCode::Char(ch)),
                now + std::time::Duration::from_millis(index as u64 * 40),
            );
            assert!(
                matches!(outcome, ThreadOutcome::None),
                "filter should coalesce instead of querying every key"
            );
        }
        assert_eq!(browser.filter(), "日本語");
        assert_eq!(browser.generation(), original + 3);
        assert!(
            !browser.apply(original, 0, None, vec![], vec![], None, vec![], None),
            "old page is stale immediately, before the delayed request"
        );
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies UI clock samples for explicit scheduling boundaries or saved observation rows"
    )]
    fn trailing_deadline_sends_only_the_latest_filter_once() {
        let now = crate::test_clock::std_now();
        let mut browser = japanese_browser();
        browser.open::<std::convert::Infallible>(String::new(), vec![], None);
        browser.key_at::<std::convert::Infallible>(key(KeyCode::Char('a')), now);
        browser.key_at::<std::convert::Infallible>(
            key(KeyCode::Char('b')),
            now + Duration::from_millis(100),
        );
        assert!(
            browser
                .take_filter_request::<std::convert::Infallible>(now + Duration::from_millis(249))
                .is_none()
        );
        let generation = browser.generation();
        assert!(
            matches!(browser.take_filter_request::<std::convert::Infallible>(now + Duration::from_millis(250)),
            Some(UiAction::LoadThreads { cursor: None, filter, generation: g,.. }) if filter == "ab" && g == generation)
        );
        assert!(
            browser
                .take_filter_request::<std::convert::Infallible>(now + Duration::from_secs(1))
                .is_none()
        );
        assert!(browser.filter_wait(now).is_none());
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies UI clock samples for explicit scheduling boundaries or saved observation rows"
    )]
    fn explicit_refresh_close_and_unchanged_filter_do_not_leave_delayed_queries() {
        let now = crate::test_clock::std_now();
        let mut browser = japanese_browser();
        browser.open::<std::convert::Infallible>(String::new(), vec![], None);
        let original = browser.generation();
        browser.key_at::<std::convert::Infallible>(key(KeyCode::Backspace), now);
        assert_eq!(browser.generation(), original);
        browser.key_at::<std::convert::Infallible>(key(KeyCode::Char('a')), now);
        assert!(matches!(
            browser.key_at::<std::convert::Infallible>(
                KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL),
                now
            ),
            ThreadOutcome::Load(_)
        ));
        assert!(
            browser
                .take_filter_request::<std::convert::Infallible>(now + Duration::from_secs(1))
                .is_none()
        );
        browser.key_at::<std::convert::Infallible>(key(KeyCode::Char('b')), now);
        browser.close();
        assert!(
            browser
                .take_filter_request::<std::convert::Infallible>(now + Duration::from_secs(1))
                .is_none()
        );
        assert!(browser.filter_wait(now).is_none());
        browser.open::<std::convert::Infallible>("x".repeat(256), vec![], None);
        let full = browser.generation();
        browser.key_at::<std::convert::Infallible>(key(KeyCode::Char('y')), now);
        assert_eq!(browser.generation(), full);
        assert!(
            browser
                .take_filter_request::<std::convert::Infallible>(now + Duration::from_secs(1))
                .is_none()
        );
        assert!(browser.filter().chars().count() == 256);
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies UI clock samples for explicit scheduling boundaries or saved observation rows"
    )]
    fn full_action_queue_retries_one_latest_filter_and_discards_superseded_requests() {
        use super::super::UiState;
        let now = crate::test_clock::std_now();
        let mut ui = UiState::<TestHost>::new(&japanese_config(), std::path::PathBuf::new());
        let initial =
            ui.thread_browser
                .open::<std::convert::Infallible>(String::new(), vec![], None);
        let (sender, _receiver) = crate::action_channel::channel::<std::convert::Infallible>(1);
        sender.try_send(initial).unwrap();
        ui.thread_browser
            .key_at::<std::convert::Infallible>(key(KeyCode::Char('a')), now);
        let requests = ui.take_deferred_actions_at(now + FILTER_DELAY);
        assert_eq!(
            requests
                .iter()
                .filter(|action| matches!(action,UiAction::LoadThreads {filter,..} if filter=="a"))
                .count(),
            1
        );
        assert_eq!(requests.iter().filter(|action|matches!(action,UiAction::ObserveBrowser {filter,visible:true,..} if filter=="a")).count(),1);
        for action in requests {
            ui.deferred_actions
                .push(sender.try_send(action).unwrap_err().into_inner());
        }
        for _ in 0..3 {
            let retry = ui.take_deferred_actions_at(now + FILTER_DELAY);
            assert_eq!(
                retry
                    .iter()
                    .filter(
                        |action| matches!(action,UiAction::LoadThreads {filter,..} if filter=="a")
                    )
                    .count(),
                1,
                "queue refusal retains one latest page request"
            );
            assert_eq!(retry.iter().filter(|action|matches!(action,UiAction::ObserveBrowser {filter,visible:true,..} if filter=="a")).count(),1,"queue refusal retains one latest visible scope");
            ui.deferred_actions.extend(retry);
        }
        ui.thread_browser.key_at::<std::convert::Infallible>(
            key(KeyCode::Char('b')),
            now + Duration::from_secs(1),
        );
        let changed_scope = ui.take_deferred_actions_at(now + Duration::from_secs(1));
        assert!(
            !changed_scope
                .iter()
                .any(|action| matches!(action, UiAction::LoadThreads { .. })),
            "superseded queued page must be dropped before deadline"
        );
        assert!(
            matches!(changed_scope.as_slice(),[UiAction::ObserveBrowser {filter,visible:true,..}] if filter=="ab")
        );
        assert!(
            matches!(&ui.take_deferred_actions_at(now + Duration::from_secs(2))[..],
            [UiAction::LoadThreads { filter, .. }] if filter == "ab")
        );
        assert!(
            ui.take_deferred_actions_at(now + Duration::from_secs(2))
                .is_empty()
        );
        ui.thread_browser.key_at::<std::convert::Infallible>(
            key(KeyCode::Char('c')),
            now + Duration::from_secs(3),
        );
        let request = ui.take_deferred_actions_at(now + Duration::from_secs(4));
        ui.deferred_actions.extend(request);
        ui.thread_browser.close();
        let closed = ui.take_deferred_actions_at(now + Duration::from_secs(4));
        assert!(
            !closed
                .iter()
                .any(|action| matches!(action, UiAction::LoadThreads { .. }))
        );
        assert!(matches!(
            closed.as_slice(),
            [UiAction::ObserveBrowser { visible: false, .. }]
        ));
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod patch_tests {
    use super::*;
    fn row(id: &str, title: &str, at: &str) -> ThreadSummary {
        ThreadSummary {
            detail_revision: 0,
            has_children: false,
            title_fallback: None,
            descendants: None,
            title_truncated: false,
            activity_detail: None,
            latest_completion: None,
            awaiting_reply: 0,
            awaiting_thread_replies: 0,
            awaiting_named_count_exact: true,
            awaiting_named_count: 0,
            awaiting_thread_count: 0,
            awaiting_thread_count_exact: true,
            awaiting_replies_count_exact: true,
            awaiting_named_oldest_at: None,
            awaiting_replies: 0,
            archived_at: None,
            tags: Vec::new(),
            last_end_message: None,
            last_input: None,
            thread_id: id.into(),
            title: title.into(),
            cwd: "/synthetic".into(),
            parent_thread_id: None,
            state: "idle".into(),
            activity: shellboy_protocol::activity::ActivityPhase::Idle,
            latest_run_stop_reason: None,
            revisit: None,
            updated_at: at.into(),
            created_at: None,
            excerpt: format!("saved excerpt {id}"),
            excerpt_complete: true,
        }
    }
    fn patch(
        browser: &ThreadBrowser,
        sequence: u64,
        rows: Vec<ThreadSummary>,
        missing: &[&str],
    ) -> BrowserPatch {
        BrowserPatch {
            generation: browser.generation,
            read_sequence: sequence,
            rows,
            display_times: vec![],
            missing_ids: missing.iter().map(|id| (*id).into()).collect(),
            limited_titles: vec![],
            excerpt: None,
            watch_summaries: vec![],
        }
    }
    fn initial(items: Vec<ThreadSummary>) -> ThreadBrowser {
        let mut browser = japanese_browser();
        browser.open::<std::convert::Infallible>(String::new(), vec![], None);
        assert!(browser.apply(
            browser.generation,
            10,
            None,
            items,
            vec![],
            Some("page-two".into()),
            vec![],
            None
        ));
        browser
    }
    #[test]
    fn reply_recipient_can_use_the_title_retained_after_closing_threads() {
        let at = "2026-11-02T00:00:00Z";
        let mut helper = row("helper", "Shipping\n audit", at);
        helper.parent_thread_id = Some("parent".into());
        let mut browser = initial(vec![row("parent", "Checkout", at), helper]);
        browser.close();
        assert!(browser.items().is_empty());
        assert_eq!(
            browser.known_title("helper").as_deref(),
            Some("Shipping audit")
        );
        assert_eq!(browser.known_title("unseen"), None);
    }
    #[test]
    fn additions_reorders_and_deletion_preserve_selected_screen_anchor_and_local_drafts() {
        let items = (0..40)
            .map(|n| {
                let mut saved = row(&format!("t{n:02}"), "topic", "2026-11-02T00:00:00Z");
                saved.created_at = Some(format!("2026-10-01T00:{n:02}:00Z"));
                saved
            })
            .collect();
        let mut browser = initial(items);
        browser
            .items
            .push(row("draft:local", "unsent draft", "2026-01-01"));
        browser.selected = browser
            .items
            .iter()
            .position(|row| row.thread_id == "t15")
            .unwrap();
        let position = browser.selected_position().unwrap();
        *browser.table_state.borrow_mut().offset_mut() = position - 4;
        let screen = browser.selected_screen_row();
        let mut created = row("new", "new topic", "2026-11-01T00:00:00Z");
        created.created_at = Some("2026-11-01T00:00:00Z".into());
        assert!(browser.patch(patch(&browser, 20, vec![created], &["t01"])));
        assert_eq!(browser.items[browser.selected].thread_id, "t15");
        assert_eq!(browser.selected_screen_row(), screen);
        assert_eq!(browser.items[0].thread_id, "new");
        assert!(
            browser
                .items
                .iter()
                .any(|row| row.thread_id == "draft:local")
        );
        assert!(!browser.items.iter().any(|row| row.thread_id == "t01"));
        assert_eq!(
            browser
                .items
                .iter()
                .filter(|row| row.thread_id == "new")
                .count(),
            1
        );
    }
    #[test]
    fn older_pages_cannot_undo_a_patch_or_missing_row_and_paging_keeps_generation() {
        let mut browser = initial(vec![
            row("a", "old a", "2026-01-01"),
            row("b", "old b", "2026-01-01"),
        ]);
        assert!(browser.patch(patch(
            &browser,
            20,
            vec![row("a", "new a", "2026-02-01")],
            &["b"]
        )));
        let generation = browser.generation;
        let outcome = browser
            .key::<std::convert::Infallible>(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
        assert!(
            matches!(outcome,ThreadOutcome::Load(action) if matches!(*action,UiAction::LoadThreads {generation:g,cursor:Some(ref c),..} if g==generation && c=="page-two"))
        );
        assert_eq!(browser.generation, generation);
        assert!(browser.apply(
            generation,
            15,
            Some("page-two".into()),
            vec![
                row("a", "stale a", "2026-01-01"),
                row("b", "stale b", "2026-01-01"),
                row("c", "older page c", "2025-01-01")
            ],
            vec![],
            None,
            vec![],
            None
        ));
        assert_eq!(
            browser
                .items
                .iter()
                .find(|row| row.thread_id == "a")
                .unwrap()
                .title,
            "new a"
        );
        assert!(!browser.items.iter().any(|row| row.thread_id == "b"));
        assert!(browser.items.iter().any(|row| row.thread_id == "c"));
        assert!(!browser.apply(
            generation,
            14,
            None,
            vec![row("b", "late first page", "2026-01-01")],
            vec![],
            None,
            vec![],
            None
        ));
        assert!(!browser.items.iter().any(|row| row.thread_id == "b"));
    }
    #[test]
    fn unknown_title_is_explicit_filter_uncertainty_and_known_nonmatches_are_removed() {
        let mut browser = initial(vec![row("old", "needle", "2026-01-01")]);
        browser.filter = "needle".into();
        let mut update = patch(
            &browser,
            20,
            vec![
                row("limited", "名称未設定（元本文の取得範囲外）", "2026-02-01"),
                row("old", "known nonmatch", "2026-01-01"),
                row(
                    "needle-id",
                    "名称未設定（元本文の取得範囲外）",
                    "2026-02-01",
                ),
            ],
            &[],
        );
        update.limited_titles = vec!["limited".into(), "needle-id".into()];
        assert!(browser.patch(update));
        assert!(!browser.items.iter().any(|row| row.thread_id == "old"));
        assert!(browser.limited_titles.contains("limited"));
        assert!(!browser.limited_titles.contains("needle-id"));
        let item = browser
            .items
            .iter()
            .find(|row| row.thread_id == "limited")
            .unwrap();
        let tree_row = browser
            .rows()
            .iter()
            .find(|row| browser.items[row.index].thread_id == "limited")
            .unwrap();
        assert!(
            browser
                .label(tree_row, item, false, false, 100)
                .contains("検索未確認")
        );
    }
    #[test]
    fn patches_preserve_collapse_and_selected_excerpt_distinguishes_stale_error_and_empty() {
        let parent = row("parent", "parent", "2026-01-01");
        let mut child = row("child", "child", "2026-01-01");
        child.parent_thread_id = Some("parent".into());
        let mut browser = initial(vec![parent, child, row("chosen", "chosen", "2026-01-01")]);
        browser.collapsed.insert("parent".into());
        browser.invalidate_tree();
        browser.selected = browser
            .items
            .iter()
            .position(|row| row.thread_id == "chosen")
            .unwrap();
        let mut changed = row("chosen", "chosen updated", "2026-02-01");
        changed.excerpt.clear();
        assert!(browser.patch(patch(&browser, 20, vec![changed], &[])));
        assert!(browser.collapsed.contains("parent"));
        let chosen = browser
            .items
            .iter()
            .find(|row| row.thread_id == "chosen")
            .unwrap();
        assert_eq!(chosen.excerpt, "saved excerpt chosen");
        assert!(
            browser
                .excerpt_text(chosen)
                .contains("以前の抜粋（未更新）")
        );
        let mut failed = patch(&browser, 21, vec![], &[]);
        failed.excerpt = Some(("chosen".into(), Err("fixture failure".into())));
        browser.patch(failed);
        assert!(
            browser
                .excerpt_text(&browser.items[browser.selected])
                .contains("取得失敗: fixture failure")
        );
        let mut empty = patch(&browser, 22, vec![], &[]);
        empty.excerpt = Some(("chosen".into(), Ok(String::new())));
        browser.patch(empty);
        assert!(browser.items[browser.selected].excerpt.is_empty());
        assert!(!browser.stale_excerpts.contains("chosen"));
        let mut old = patch(&browser, 21, vec![], &[]);
        old.excerpt = Some(("chosen".into(), Ok("stale late text".into())));
        browser.patch(old);
        assert!(browser.items[browser.selected].excerpt.is_empty());
    }
    #[test]
    fn observation_changes_once_for_selection_cover_and_close_without_paint_polling() {
        let mut browser = initial(vec![row("a", "a", "now"), row("b", "b", "now")]);
        assert!(matches!(
            browser.observe::<std::convert::Infallible>(true),
            Some(UiAction::ObserveBrowser { visible: true, .. })
        ));
        assert!(browser.observe::<std::convert::Infallible>(true).is_none());
        browser.key::<std::convert::Infallible>(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert!(
            matches!(browser.observe::<std::convert::Infallible>(true),Some(UiAction::ObserveBrowser {selected:Some(id),..}) if id=="a")
        );
        assert!(browser.observe::<std::convert::Infallible>(true).is_none());
        assert!(matches!(
            browser.observe::<std::convert::Infallible>(false),
            Some(UiAction::ObserveBrowser {
                selected: None,
                visible: false,
                ..
            })
        ));
        assert!(browser.observe::<std::convert::Infallible>(false).is_none());
        assert!(matches!(
            browser.observe::<std::convert::Infallible>(true),
            Some(UiAction::ObserveBrowser { visible: true, .. })
        ));
        browser.close();
        assert!(matches!(
            browser.observe::<std::convert::Infallible>(false),
            Some(UiAction::ObserveBrowser { visible: false, .. })
        ));
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies UI clock samples for explicit scheduling boundaries or saved observation rows"
    )]
    fn sequence_metadata_overflow_schedules_one_resync_and_retires_old_generation() {
        let mut browser = initial(vec![row("chosen", "chosen", "now")]);
        browser.items.push(row("draft:local", "draft", "now"));
        browser.filter = "filter".into();
        browser.collapsed.insert("parent".into());
        for n in 0..1999 {
            browser
                .row_versions
                .insert(format!("gone-{n}"), (10, false));
        }
        let generation = browser.generation;
        let update = patch(&browser, 20, vec![], &["one-more"]);
        assert!(browser.patch(update.clone()));
        assert_eq!(browser.generation, generation + 1);
        assert_eq!(browser.row_versions.len(), 0);
        assert_eq!(browser.patch_overlay.len(), 0);
        assert_eq!(browser.filter, "filter");
        assert!(browser.collapsed.contains("parent"));
        assert!(
            browser
                .items
                .iter()
                .any(|row| row.thread_id == "draft:local")
        );
        assert!(!browser.patch(update));
        assert!(matches!(
            browser.take_filter_request::<std::convert::Infallible>(
                crate::test_clock::std_now() + Duration::from_secs(1)
            ),
            Some(UiAction::LoadThreads { cursor: None, .. })
        ));
        assert!(
            browser
                .take_filter_request::<std::convert::Infallible>(
                    crate::test_clock::std_now() + Duration::from_secs(2)
                )
                .is_none()
        );
    }
    #[test]
    fn exhaustive_first_page_fences_unknown_old_patch_and_retires_old_absent_overlay() {
        let mut browser = initial(vec![row("kept", "kept", "2026-01-01")]);
        assert!(browser.patch(patch(
            &browser,
            15,
            vec![row("old-overlay", "old overlay", "2026-02-01")],
            &[]
        )));
        assert!(browser.patch(patch(
            &browser,
            30,
            vec![row("newer-overlay", "new overlay", "2026-03-01")],
            &[]
        )));
        let generation = browser.generation;
        assert!(browser.apply(
            generation,
            20,
            None,
            vec![row("kept", "fresh kept", "2026-01-01")],
            vec![],
            None,
            vec![],
            None
        ));
        assert!(
            !browser
                .items
                .iter()
                .any(|row| row.thread_id == "old-overlay")
        );
        assert!(
            browser
                .items
                .iter()
                .any(|row| row.thread_id == "newer-overlay")
        );
        browser.patch_failed(generation, "newer observer failure".into());
        let old = patch(
            &browser,
            10,
            vec![row("unknown", "deleted before page20", "2026-01-01")],
            &[],
        );
        assert!(!browser.patch(old));
        assert!(!browser.items.iter().any(|row| row.thread_id == "unknown"));
        assert!(
            browser.patch_error.is_some(),
            "stale reply must not clear newer consumer error"
        );
        assert!(!browser.patch(patch(&browser, 19, vec![], &["newer-overlay"])));
        assert!(
            browser
                .items
                .iter()
                .any(|row| row.thread_id == "newer-overlay")
        );
    }
    #[test]
    fn partial_pages_do_not_infer_absence_and_page_and_patch_errors_have_separate_owners() {
        let mut browser = initial(vec![row("kept", "kept", "2026-01-01")]);
        assert!(browser.apply(
            browser.generation,
            20,
            None,
            vec![row("kept", "kept", "2026-01-01")],
            vec![],
            Some("partial".into()),
            vec![],
            None
        ));
        assert!(browser.patch(patch(
            &browser,
            10,
            vec![row(
                "offpage",
                "older snapshot but not disproved",
                "2025-01-01"
            )],
            &[]
        )));
        let generation = browser.generation;
        browser.failed(generation, "current pagination failed".into());
        browser.patch_failed(generation, "patch failed".into());
        assert!(browser.patch(patch(
            &browser,
            30,
            vec![row("kept", "updated kept", "2026-02-01")],
            &[]
        )));
        assert!(browser.patch_error.is_none());
        assert_eq!(browser.error.as_deref(), Some("current pagination failed"));
        browser.patch_failed(generation, "new patch failed".into());
        assert!(!browser.patch(patch(
            &browser,
            29,
            vec![row("kept", "stale kept", "2026-01-01")],
            &[]
        )));
        assert!(browser.patch_error.is_some());
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies UI clock samples for explicit scheduling boundaries or saved observation rows"
    )]
    fn covered_pagination_retries_same_cursor_once_unless_success_was_already_accepted() {
        for completed in [false, true] {
            let mut browser = initial(vec![row("kept", "kept", "now")]);
            let generation = browser.generation;
            browser.observe::<std::convert::Infallible>(true);
            assert!(matches!(
                browser.key::<std::convert::Infallible>(KeyEvent::new(
                    KeyCode::PageDown,
                    KeyModifiers::NONE
                )),
                ThreadOutcome::Load(_)
            ));
            browser.observe::<std::convert::Infallible>(false);
            assert!(
                browser
                    .take_filter_request::<std::convert::Infallible>(
                        crate::test_clock::std_now() + Duration::from_secs(1)
                    )
                    .is_none(),
                "covered scope admits no retry"
            );
            if completed {
                assert!(browser.apply(
                    generation,
                    20,
                    Some("page-two".into()),
                    vec![row("next", "next", "earlier")],
                    vec![],
                    None,
                    vec![],
                    None
                ));
            }
            browser.observe::<std::convert::Infallible>(true);
            let retry = browser.take_filter_request::<std::convert::Infallible>(
                crate::test_clock::std_now() + Duration::from_secs(1),
            );
            if completed {
                assert!(retry.is_none());
            } else {
                assert!(
                    matches!(retry,Some(UiAction::LoadThreads {generation:g,cursor:Some(ref cursor),..}) if g==generation && cursor=="page-two")
                );
            }
            assert!(
                browser
                    .take_filter_request::<std::convert::Infallible>(
                        crate::test_clock::std_now() + Duration::from_secs(2)
                    )
                    .is_none()
            );
        }
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies UI clock samples for explicit scheduling boundaries or saved observation rows"
    )]
    fn covered_expired_filter_does_not_busy_poll_but_resume_keeps_one_request() {
        let mut browser = initial(vec![row("visible", "visible", "now")]);
        browser.observe::<std::convert::Infallible>(true);
        let now = crate::test_clock::std_now();
        browser.key_at::<std::convert::Infallible>(
            KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
            now,
        );
        browser.observe::<std::convert::Infallible>(false);
        let future = now + Duration::from_secs(1);
        assert!(
            browser.filter_wait(future).is_none(),
            "a covered popup must allow blocking terminal input"
        );
        assert!(
            browser
                .take_filter_request::<std::convert::Infallible>(future)
                .is_none()
        );
        browser.observe::<std::convert::Infallible>(true);
        assert_eq!(browser.filter_wait(future), Some(Duration::ZERO));
        assert!(
            browser
                .take_filter_request::<std::convert::Infallible>(future)
                .is_some()
        );
        assert!(
            browser
                .take_filter_request::<std::convert::Infallible>(future)
                .is_none()
        );
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies UI clock samples for explicit scheduling boundaries or saved observation rows"
    )]
    fn actual_ui_filter_covered_before_deadline_resumes_one_latest_page_request() {
        use super::super::UiState;
        use crossterm::event::Event;
        let mut ui = UiState::<TestHost>::new(&japanese_config(), std::path::PathBuf::new());
        ui.thread_browser = initial(vec![row("chosen", "answer", "now")]);
        ui.take_deferred_actions();
        ui.event(Event::Key(KeyEvent::new(
            KeyCode::Char('a'),
            KeyModifiers::NONE,
        )));
        ui.event(Event::Key(KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE)));
        assert!(ui.help_visible);
        let future = crate::test_clock::std_now() + Duration::from_secs(1);
        let covered = ui.take_deferred_actions_at(future);
        assert!(
            !covered
                .iter()
                .any(|action| matches!(action, UiAction::LoadThreads { .. })),
            "deadline while covered must not start a hidden page"
        );
        assert!(
            covered
                .iter()
                .any(|action| matches!(action, UiAction::ObserveBrowser { visible: false, .. }))
        );
        ui.event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        let resumed = ui.take_deferred_actions_at(future + Duration::from_secs(1));
        assert_eq!(
            resumed
                .iter()
                .filter(|action| matches!(action,UiAction::LoadThreads {filter,..} if filter=="a"))
                .count(),
            1
        );
        assert!(resumed.iter().any(|action|matches!(action,UiAction::ObserveBrowser {filter,visible:true,..} if filter=="a")));
        assert!(
            !ui.take_deferred_actions_at(future + Duration::from_secs(2))
                .iter()
                .any(|action| matches!(action, UiAction::LoadThreads { .. }))
        );
    }
    fn offpage() -> ThreadBrowser {
        let items = (0..80)
            .map(|n| row(&format!("t{n:03}"), "matching topic", "2026-10-01"))
            .collect();
        let mut browser = initial(items);
        browser.selected = browser
            .items
            .iter()
            .position(|row| row.thread_id == "t005")
            .unwrap();
        let position = browser.selected_position().unwrap();
        *browser.table_state.borrow_mut().offset_mut() = position - 5;
        browser
    }
    fn newest_page() -> Vec<ThreadSummary> {
        (30..80)
            .map(|n| row(&format!("t{n:03}"), "matching topic", "2026-10-01"))
            .collect()
    }
    #[test]
    fn resync_notice_selects_complete_copy_by_language_and_keeps_raw_notices() {
        let japanese = "会話一覧の変更対象を保持できませんでした。最新のページから再取得します";
        let english = "The change to the conversation list could not be retained. The latest page will be reloaded.";
        let mut browser = ThreadBrowser::default();
        let generation = browser.generation;
        assert!(browser.resync_with_translation(generation, japanese.into(), Some(english.into())));
        browser.language = shellboy_protocol::startup::UiLanguage::En;
        assert_eq!(browser.notice_for_language(), Some(english));
        assert!(browser.notice_for_language().unwrap().is_ascii());
        browser.language = shellboy_protocol::startup::UiLanguage::Ja;
        assert_eq!(browser.notice_for_language(), Some(japanese));
        browser.notice("Provider response: 原文維持".into());
        browser.language = shellboy_protocol::startup::UiLanguage::En;
        assert_eq!(
            browser.notice_for_language(),
            Some("Provider response: 原文維持")
        );
    }

    #[test]
    fn resync_and_ctrl_r_keep_one_counted_offpage_selected_row_until_exact_confirmation() {
        for refresh in [false, true] {
            let mut browser = offpage();
            let screen = browser.selected_screen_row();
            if refresh {
                browser.key::<std::convert::Infallible>(KeyEvent::new(
                    KeyCode::Char('r'),
                    KeyModifiers::CONTROL,
                ));
            } else {
                assert!(browser.resync(browser.generation, "bounded overflow".into()));
            }
            let generation = browser.generation;
            assert!(
                matches!(browser.observe::<std::convert::Infallible>(true),Some(UiAction::ObserveBrowser {selected:Some(id),..}) if id=="t005")
            );
            assert!(browser.apply(
                generation,
                20,
                None,
                newest_page(),
                vec![],
                Some("page-two".into()),
                vec![],
                None
            ));
            assert_eq!(
                browser.items.len(),
                51,
                "only one previous selected row is pinned"
            );
            assert_eq!(browser.items[browser.selected].thread_id, "t005");
            assert_eq!(browser.selected_screen_row(), screen);
            assert_eq!(browser.preferred.as_deref(), Some("t005"));
            let selected = &browser.items[browser.selected];
            let tree_row = browser
                .rows()
                .iter()
                .find(|row| row.index == browser.selected)
                .unwrap();
            assert!(
                browser
                    .label(tree_row, selected, true, false, 120)
                    .contains("再確認中")
            );
            assert!(browser.excerpt_text(selected).contains("前回の表示"));
            assert!(browser.patch(patch(
                &browser,
                21,
                vec![row("t005", "matching confirmed", "2026-10-01")],
                &[]
            )));
            assert_eq!(browser.items[browser.selected].thread_id, "t005");
            assert_eq!(browser.selected_screen_row(), screen);
            assert!(browser.preferred.is_none());
            assert!(browser.reconfirming_row.is_none());
            assert!(browser.items.len() <= 2000);
        }
    }
    #[test]
    fn initial_preferred_outside_first_page_is_observed_until_matching_patch_arrives() {
        let mut browser = japanese_browser();
        browser.open::<std::convert::Infallible>(String::new(), vec![], Some("outside".into()));
        assert!(
            matches!(browser.observe::<std::convert::Infallible>(true),Some(UiAction::ObserveBrowser {selected:Some(id),..}) if id=="outside")
        );
        assert!(browser.apply(
            browser.generation,
            20,
            None,
            newest_page(),
            vec![],
            Some("next".into()),
            vec![],
            None
        ));
        assert_eq!(browser.preferred.as_deref(), Some("outside"));
        assert!(
            browser.observe::<std::convert::Infallible>(true).is_none(),
            "same exact preferred consumer is not polled again"
        );
        assert!(browser.patch(patch(
            &browser,
            21,
            vec![row("outside", "matching outside", "2026-01-01")],
            &[]
        )));
        assert_eq!(browser.items[browser.selected].thread_id, "outside");
        assert!(browser.preferred.is_none());
    }
    #[test]
    fn authoritative_missing_nonmatch_or_exhaustive_page_retires_pending_selection() {
        for proof in 0..3 {
            let mut browser = offpage();
            browser.resync(browser.generation, "fixture".into());
            let generation = browser.generation;
            assert!(browser.apply(
                generation,
                20,
                None,
                newest_page(),
                vec![],
                Some("next".into()),
                vec![],
                None
            ));
            match proof {
                0 => {
                    browser.patch(patch(&browser, 21, vec![], &["t005"]));
                }
                1 => {
                    browser.filter = "needle".into();
                    browser.patch(patch(
                        &browser,
                        21,
                        vec![row("t005", "known nonmatch", "2026-10-01")],
                        &[],
                    ));
                }
                _ => {
                    browser.apply(
                        generation,
                        21,
                        None,
                        newest_page(),
                        vec![],
                        None,
                        vec![],
                        None,
                    );
                }
            }
            assert!(browser.preferred.is_none());
            assert!(browser.reconfirming_row.is_none());
            assert!(!browser.items.iter().any(|row| row.thread_id == "t005"));
            assert!(
                !matches!(browser.observe::<std::convert::Infallible>(true),Some(UiAction::ObserveBrowser {selected:Some(id),..}) if id=="t005")
            );
        }
    }
    #[test]
    fn deliberate_selection_cancels_autofocus_but_keeps_unconfirmed_row_label_until_refreshed() {
        let mut browser = offpage();
        browser.resync(browser.generation, "fixture".into());
        browser.apply(
            browser.generation,
            20,
            None,
            newest_page(),
            vec![],
            Some("next".into()),
            vec![],
            None,
        );
        browser.key::<std::convert::Infallible>(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        let chosen = browser.items[browser.selected].thread_id.clone();
        assert_ne!(chosen, "t005");
        assert!(browser.preferred.is_none());
        let old = browser
            .items
            .iter()
            .find(|row| row.thread_id == "t005")
            .unwrap();
        assert!(
            browser.excerpt_text(old).contains("再確認中"),
            "canceling autofocus cannot relabel old facts as fresh"
        );
        browser.patch(patch(
            &browser,
            21,
            vec![row("t005", "matching confirmed", "2026-10-01")],
            &[],
        ));
        assert_eq!(
            browser.items[browser.selected].thread_id, chosen,
            "late preferred result must not snap selection back"
        );
        assert!(browser.reconfirming_row.is_none());
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod archive_tests {
    use super::*;
    use crate::watch::BrowserMode;

    fn row(id: &str, archived: bool) -> ThreadSummary {
        ThreadSummary {
            detail_revision: 0,
            has_children: false,
            title_fallback: None,
            descendants: None,
            title_truncated: false,
            activity_detail: None,
            latest_completion: None,
            awaiting_reply: 0,
            awaiting_thread_replies: 0,
            awaiting_named_count_exact: true,
            awaiting_named_count: 0,
            awaiting_thread_count: 0,
            awaiting_thread_count_exact: true,
            awaiting_replies_count_exact: true,
            awaiting_named_oldest_at: None,
            awaiting_replies: 0,
            last_end_message: None,
            last_input: None,
            thread_id: id.into(),
            title: format!("title {id}"),
            cwd: "/synthetic".into(),
            parent_thread_id: None,
            state: "idle".into(),
            activity: shellboy_protocol::activity::ActivityPhase::Idle,
            latest_run_stop_reason: None,
            revisit: None,
            updated_at: "2026-10-01".into(),
            created_at: None,
            archived_at: archived.then(|| "2026-11-06T00:00:00Z".into()),
            tags: Vec::new(),
            excerpt: String::new(),
            excerpt_complete: true,
        }
    }
    fn ctrl(ch: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL)
    }
    fn opened(language: UiLanguage, items: Vec<ThreadSummary>) -> ThreadBrowser {
        let mut browser = ThreadBrowser::default();
        browser.set_language(language);
        browser.open::<std::convert::Infallible>(String::new(), vec![], None);
        assert!(browser.apply(
            browser.generation,
            10,
            None,
            items,
            vec![],
            None,
            vec![],
            None
        ));
        browser
    }
    fn patch(browser: &ThreadBrowser, rows: Vec<ThreadSummary>) -> BrowserPatch {
        BrowserPatch {
            generation: browser.generation,
            read_sequence: 20,
            rows,
            display_times: vec![],
            missing_ids: vec![],
            limited_titles: vec![],
            excerpt: None,
            watch_summaries: vec![],
        }
    }

    #[test]
    fn revisiting_cached_scope_paints_titles_without_restoring_action_evidence() {
        let mut browser = opened(UiLanguage::En, vec![row("a", false)]);
        let old_generation = browser.generation;
        browser.close();
        let request = browser.open::<std::convert::Infallible>(String::new(), vec![], None);
        assert!(
            matches!(request, UiAction::LoadThreads { cursor: None, generation, .. } if generation != old_generation)
        );
        assert!(paint(&browser, 80, 20).contains("title a"));
        assert!(matches!(
            browser.key::<std::convert::Infallible>(ctrl('a')),
            ThreadOutcome::None
        ));
        assert_eq!(browser.next_cursor(), None);
        assert!(
            browser.evict_oldest_scope().is_none(),
            "painted scope is pinned"
        );
        assert!(!browser.apply(
            old_generation,
            11,
            None,
            vec![row("old", false)],
            vec![],
            None,
            vec![],
            None
        ));
        browser.failed(browser.generation, "synthetic refresh refusal".into());
        let failed = paint(&browser, 100, 20);
        assert!(failed.contains("title a"));
        assert!(failed.contains("synthetic refresh refusal"));
        assert!(failed.contains("Ctrl+R"));
        assert!(matches!(
            browser.key::<std::convert::Infallible>(ctrl('r')),
            ThreadOutcome::Load(_)
        ));
        assert!(browser.apply(
            browser.generation,
            12,
            None,
            vec![row("fresh", false)],
            vec![],
            None,
            vec![],
            None
        ));
        let fresh = paint(&browser, 100, 20);
        assert!(fresh.contains("title fresh"));
        assert!(!fresh.contains("synthetic refresh refusal"));
        assert!(
            matches!(browser.key::<std::convert::Infallible>(ctrl('a')), ThreadOutcome::Archive(id, true) if id == "fresh")
        );
        browser.close();
        assert!(browser.evict_oldest_scope().is_some());
        browser.open::<std::convert::Infallible>(String::new(), vec![], None);
        assert!(!paint(&browser, 80, 20).contains("title fresh"));
    }

    #[test]
    fn ctrl_a_archives_the_selection_and_ctrl_g_switches_lists_without_carrying_rows() {
        let mut browser = opened(UiLanguage::En, vec![row("a", false), row("b", false)]);
        assert_eq!(browser.archived(), ArchivedFilter::Exclude);
        let selected = browser.items()[browser.selected()].thread_id.clone();
        assert!(matches!(
            browser.key::<std::convert::Infallible>(ctrl('a')),
            ThreadOutcome::Archive(id, true) if id == selected
        ));
        // Ctrl+G requests the archived list in a new generation and empties the rows.
        let before = browser.generation;
        let ThreadOutcome::Load(action) = browser.key::<std::convert::Infallible>(ctrl('g')) else {
            panic!("Ctrl+G must reload");
        };
        assert!(matches!(
            *action,
            UiAction::LoadThreads {
                archived: ArchivedFilter::Only,
                cursor: None,
                generation,
                ..
            } if generation == browser.generation && generation != before
        ));
        assert!(browser.items().is_empty());
        assert!(browser.apply(
            browser.generation,
            11,
            None,
            vec![row("z", true)],
            vec![],
            None,
            vec![],
            None
        ));
        // In the archived list the same key unarchives.
        assert!(matches!(
            browser.key::<std::convert::Infallible>(ctrl('a')),
            ThreadOutcome::Archive(id, false) if id == "z"
        ));
        let ThreadOutcome::Load(action) = browser.key::<std::convert::Infallible>(ctrl('g')) else {
            panic!("Ctrl+G must reload");
        };
        assert!(matches!(
            *action,
            UiAction::LoadThreads {
                archived: ArchivedFilter::Exclude,
                ..
            }
        ));
        // Plain letters still filter; only Control chords are archive keys.
        browser
            .key::<std::convert::Infallible>(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
        browser
            .key::<std::convert::Infallible>(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE));
        assert_eq!(browser.filter(), "ag");
        // Reopening the list returns to the default view.
        browser.key::<std::convert::Infallible>(ctrl('g'));
        assert_eq!(browser.archived(), ArchivedFilter::Only);
        browser.open::<std::convert::Infallible>(String::new(), vec![], None);
        assert_eq!(browser.archived(), ArchivedFilter::Exclude);
    }

    #[test]
    fn archive_keys_do_nothing_in_watch_and_refuse_unsent_drafts() {
        let mut browser = opened(UiLanguage::En, vec![row("a", false)]);
        browser.items.push(row("draft:x", false));
        browser.selected = 1;
        assert!(matches!(
            browser.key::<std::convert::Infallible>(ctrl('a')),
            ThreadOutcome::Info(_)
        ));
        browser.mode = BrowserMode::Watch;
        assert!(matches!(
            browser.key::<std::convert::Infallible>(ctrl('a')),
            ThreadOutcome::None
        ));
        let before = browser.archived();
        assert!(matches!(
            browser.key::<std::convert::Infallible>(ctrl('g')),
            ThreadOutcome::None
        ));
        assert_eq!(browser.archived(), before);
    }

    #[test]
    fn patches_follow_archive_membership_of_the_current_list() {
        let mut browser = opened(UiLanguage::En, vec![row("a", false), row("b", false)]);
        // Archiving elsewhere removes the row from the default list.
        assert!(browser.patch(patch(&browser, vec![row("a", true)])));
        assert_eq!(
            browser
                .items()
                .iter()
                .map(|r| r.thread_id.as_str())
                .collect::<Vec<_>>(),
            ["b"]
        );
        // An auto-unarchived Thread comes back as an ordinary row.
        assert!(browser.patch(patch(&browser, vec![row("a", false)])));
        assert_eq!(browser.items().len(), 2);
        // The archived list accepts only archived rows.
        browser.key::<std::convert::Infallible>(ctrl('g'));
        assert!(browser.apply(
            browser.generation,
            30,
            None,
            vec![row("z", true)],
            vec![],
            None,
            vec![],
            None
        ));
        let mut late = patch(&browser, vec![row("y", false), row("x", true)]);
        late.read_sequence = 40;
        browser.patch(late);
        let ids: Vec<_> = browser
            .items()
            .iter()
            .map(|r| r.thread_id.clone())
            .collect();
        assert!(ids.contains(&"x".to_owned()) && ids.contains(&"z".to_owned()));
        assert!(!ids.contains(&"y".to_owned()));
        // Unarchiving there removes the row from the archived list.
        let mut gone = patch(&browser, vec![row("z", false)]);
        gone.read_sequence = 50;
        browser.patch(gone);
        assert!(!browser.items().iter().any(|r| r.thread_id == "z"));
    }

    fn paint(browser: &ThreadBrowser, width: u16, height: u16) -> String {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| browser.draw(frame, frame.area(), None, true))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..height)
            .map(|y| {
                let mut line = String::new();
                let mut x = 0;
                while x < width {
                    let symbol = buffer[(x, y)].symbol();
                    line.push_str(symbol);
                    x += symbol.width().max(1) as u16;
                }
                line
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn views_name_archive_state_in_words_in_both_languages() {
        for (language, normal, archived, archive_key, unarchive_key, switch_to, switch_back) in [
            (
                UiLanguage::En,
                "Conversations",
                "Archived conversations",
                "Ctrl+A Archive",
                "Ctrl+A Unarchive",
                "Ctrl+G Archived",
                "Ctrl+G List",
            ),
            (
                UiLanguage::Ja,
                "会話一覧",
                "アーカイブ済みの会話",
                "Ctrl+Aアーカイブ",
                "Ctrl+Aアーカイブ解除",
                "Ctrl+Gアーカイブ一覧",
                "Ctrl+G会話一覧",
            ),
        ] {
            let mut browser = opened(language, vec![row("a", false)]);
            let screen = paint(&browser, 120, 14);
            assert!(
                screen.contains(normal) && !screen.contains(archived),
                "{language:?}\n{screen}"
            );
            assert!(
                screen.contains(archive_key) && screen.contains(switch_to),
                "{language:?}\n{screen}"
            );
            // Every width from 60 columns up shows both whole labels and F1.
            let f1 = if language == UiLanguage::En {
                "F1 Info"
            } else {
                "情報"
            };
            for width in [60, 80, 100, 110, 120] {
                let shown = paint(&browser, width, 14);
                assert!(
                    shown.contains(archive_key) && shown.contains(switch_to) && shown.contains(f1),
                    "{language:?} {width}\n{shown}"
                );
            }
            browser.key::<std::convert::Infallible>(ctrl('g'));
            browser.apply(
                browser.generation,
                11,
                None,
                vec![row("z", true)],
                vec![],
                None,
                vec![],
                None,
            );
            for width in [60, 80, 100, 110, 120] {
                let screen = paint(&browser, width, 14);
                assert!(screen.contains(archived), "{language:?} {width}\n{screen}");
                assert!(
                    screen.contains(unarchive_key)
                        && screen.contains(switch_back)
                        && screen.contains(if language == UiLanguage::En {
                            "F1 Info"
                        } else {
                            "情報"
                        }),
                    "{language:?} {width}\n{screen}"
                );
                assert!(!screen.contains("{A}") && !screen.contains("{G}"));
            }
        }
    }

    #[test]
    fn archive_results_are_reported_in_the_selected_language() {
        let mut browser = opened(UiLanguage::En, vec![row("a", false)]);
        browser.archive_result::<TestHost>(true, Ok(3));
        let screen = paint(&browser, 140, 14);
        assert!(screen.contains("Archived 3 conversation(s)"), "{screen}");
        browser.archive_result::<TestHost>(
            false,
            Err(TestError::new(
                shellboy_protocol::states::ErrorCode::IoFailed,
                "boom",
            )),
        );
        assert!(paint(&browser, 140, 14).contains("Could not unarchive: boom"));
        let mut ja = opened(UiLanguage::Ja, vec![row("a", false)]);
        ja.archive_result::<TestHost>(true, Ok(2));
        assert!(paint(&ja, 140, 14).contains("2件の会話をアーカイブしました"));
        ja.archive_result::<TestHost>(true, Ok(0));
        assert!(paint(&ja, 140, 14).contains("既にアーカイブ済みです"));
    }

    #[test]
    fn unknown_archive_receipts_are_visible_in_f1_details_at_eighty_columns() {
        let ids = [
            "00000000-0000-4000-8000-000000000001:00000000-0000-4000-8000-000000000002",
            "00000000-0000-4000-8000-000000000001:00000000-0000-4000-8000-000000000003",
        ];
        for (language, notice) in [
            (UiLanguage::En, "Archive outcome unknown"),
            (UiLanguage::Ja, "結果は未確認"),
        ] {
            let config = Facts {
                language,
                ..Default::default()
            };
            let mut ui = crate::ui::UiState::<TestHost>::new(&config, std::path::PathBuf::new());
            // A committed archive can leave the list empty before the lost reply is reported.
            ui.thread_browser = opened(language, vec![]);
            for (archive, id) in [(true, ids[0]), (false, ids[1])] {
                let error =
                    TestError::new(shellboy_protocol::states::ErrorCode::IoFailed, "lost reply")
                        .with_unknown_receipt(id);
                ui.thread_browser
                    .archive_result::<TestHost>(archive, Err(error));
            }
            let screen = paint(&ui.thread_browser, 80, 24);
            assert!(screen.contains(notice) && screen.contains("F1"), "{screen}");
            assert!(ids.iter().all(|id| !screen.contains(id)));
            ui.event(crossterm::event::Event::Key(KeyEvent::new(
                KeyCode::F(1),
                KeyModifiers::NONE,
            )));
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
            terminal
                .draw(|frame| crate::ui::draw(frame, &mut ui))
                .unwrap();
            let screen = super::tests::text(terminal.backend().buffer());
            // The framed reader can wrap across rows; every ID character must remain visible.
            let visible: String = screen
                .lines()
                .map(|line| {
                    line.trim_matches(|ch: char| {
                        !(ch.is_ascii_alphanumeric() || ch == '-' || ch == ':')
                    })
                })
                .collect();
            assert!(ids.iter().all(|id| visible.contains(id)), "{screen}");
        }
    }

    #[test]
    fn unknown_archive_receipt_details_disclose_older_omissions() {
        let mut browser = opened(UiLanguage::En, vec![]);
        let capacity = crate::action_channel::COMMAND_CAPACITY;
        for index in 0..capacity {
            browser.retain_unknown_archive(&format!("receipt-{index:04}"));
        }
        browser.retain_unknown_archive("receipt-0000");
        let full = browser.archive_receipt_details().unwrap();
        assert_eq!(
            full.lines().filter(|line| *line == "receipt-0000").count(),
            1
        );
        assert!(!full.contains("omitted"));
        let newest = format!("receipt-{capacity:04}");
        browser.retain_unknown_archive(&newest);
        let overflow = browser.archive_receipt_details().unwrap();
        assert!(overflow.contains("Older unknown request IDs are omitted"));
        assert!(!overflow.contains("receipt-0000"));
        assert_eq!(
            overflow
                .lines()
                .filter(|line| line.starts_with("receipt-"))
                .count(),
            capacity
        );
        assert_eq!(overflow.lines().last(), Some(newest.as_str()));
    }

    #[test]
    fn info_shows_the_archive_time_in_both_languages() {
        for (language, label) in [
            (UiLanguage::En, "Archived: 2026-11-06"),
            (UiLanguage::Ja, "アーカイブ日時: 2026-11-06"),
        ] {
            let mut browser = opened(language, vec![row("a", true)]);
            let ThreadOutcome::Info(text) = browser
                .key::<std::convert::Infallible>(KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE))
            else {
                panic!("F1 shows information");
            };
            assert!(text.contains(label), "{text}");
            assert!(
                text.contains("Ctrl+A"),
                "controls name the archive key: {text}"
            );
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod watch_integration_tests {
    use super::super::UiState;
    use super::*;
    use crate::watch::{WatchActionKind, WatchDetail};
    use crossterm::event::Event;
    fn row(id: &str, phase: shellboy_protocol::activity::ActivityPhase) -> ThreadSummary {
        ThreadSummary {
            detail_revision: 0,
            has_children: false,
            title_fallback: None,
            descendants: None,
            title_truncated: false,
            activity_detail: None,
            latest_completion: None,
            awaiting_reply: 0,
            awaiting_thread_replies: 0,
            awaiting_named_count_exact: true,
            awaiting_named_count: 0,
            awaiting_thread_count: 0,
            awaiting_thread_count_exact: true,
            awaiting_replies_count_exact: true,
            awaiting_named_oldest_at: None,
            awaiting_replies: 0,
            archived_at: None,
            tags: Vec::new(),
            last_end_message: None,
            last_input: None,
            thread_id: id.into(),
            title: format!("task {id}"),
            cwd: "/synthetic".into(),
            parent_thread_id: Some("parent".into()),
            state: "live".into(),
            activity: phase,
            latest_run_stop_reason: None,
            revisit: None,
            updated_at: "saved".into(),
            created_at: None,
            excerpt: String::new(),
            excerpt_complete: true,
        }
    }
    fn detail(
        id: &str,
        run: &str,
        phase: shellboy_protocol::activity::ActivityPhase,
        generation: u64,
    ) -> PreparedWatchDetail {
        WatchDetail {
            thread_id: id.into(),
            latest_run_id: Some(run.into()),
            answer_id: (phase == shellboy_protocol::activity::ActivityPhase::Completed)
                .then(|| format!("answer-{id}")),
            turn_id: Some(format!("turn-{id}")),
            turn_generation: Some(generation),
            phase,
            parent_title: Some("prepared parent".into()),
            state_age: None,
            model_request_age: None,
            work: None,
            recovery_reason: Some("saved recovery reason".into()),
            answer_preview: Some("saved final answer".into()),
            pending_messages: Some((0, true)),
            refused_readers: Vec::new(),
            shell_selection_limited: false,
            revisit: None,
        }
        .prepare()
    }
    fn browser() -> ThreadBrowser {
        use shellboy_protocol::activity::ActivityPhase::*;
        let mut browser = japanese_browser();
        browser.open_watch::<std::convert::Infallible>(String::new(), None, None);
        let rows = vec![
            row("recover", Recovery),
            row("active", Tools),
            row("done", Completed),
        ];
        let summaries = rows
            .iter()
            .map(|row| WatchSummary::prepare(row).with_run(Some(format!("run-{}", row.thread_id))))
            .collect();
        browser.apply(
            browser.generation,
            10,
            None,
            rows,
            vec![],
            None,
            vec![],
            None,
        );
        browser.apply_watch_summaries(browser.generation, 10, summaries);
        paint(&browser, 120, 28);
        browser.apply_watch_details(
            browser.generation,
            11,
            vec![
                detail("recover", "run-recover", Recovery, 1),
                detail("active", "run-active", Tools, 1),
                detail("done", "run-done", Completed, 1),
            ],
            vec![],
        );
        browser
    }
    fn paint(browser: &ThreadBrowser, width: u16, height: u16) -> String {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| browser.draw(frame, frame.area(), None, true))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let mut text = String::new();
        for y in 0..height {
            let mut x = 0;
            while x < width {
                let symbol = buffer[(x, y)].symbol();
                text.push_str(symbol);
                x += symbol.width().max(1) as u16;
            }
            text.push('\n');
        }
        text
    }
    #[test]
    fn watch_renders_prepared_rows_and_observes_only_painted_details_and_parents() {
        let mut browser = browser();
        let text = paint(&browser, 120, 28);
        assert!(text.contains("作業の監視"), "{text}");
        assert!(text.contains("復旧待ち"), "{text}");
        assert!(text.contains("saved recovery reason"));
        assert!(text.contains("prepared parent"));
        assert_eq!(
            browser.items[browser.visible_indices()[0]].thread_id,
            "recover"
        );
        let Some(UiAction::ObserveBrowser {
            mode,
            detail_ids,
            detail_parent_ids,
            ..
        }) = browser.observe::<std::convert::Infallible>(true)
        else {
            panic!()
        };
        assert_eq!(mode, BrowserMode::Watch);
        assert_eq!(detail_ids.len(), 3);
        assert_eq!(detail_parent_ids, ["parent"]);
        assert!(browser.observe::<std::convert::Infallible>(true).is_none());
        let narrow = paint(&browser, 36, 20);
        assert!(narrow.contains("監視"));
        assert!(
            !narrow.contains("saved recovery reason"),
            "narrow Watch uses one line per row"
        );
        assert!(
            !matches!(
                browser.key::<std::convert::Infallible>(KeyEvent::new(
                    KeyCode::Delete,
                    KeyModifiers::NONE
                )),
                ThreadOutcome::Delete(_)
            ),
            "deletion is List only"
        );
    }
    #[test]
    fn watch_keeps_a_thread_in_its_painted_row_when_it_becomes_active() {
        use shellboy_protocol::activity::ActivityPhase::{Idle, Tools};
        let mut ui = UiState::<TestHost>::new(&japanese_config(), std::path::PathBuf::new());
        let browser = &mut ui.thread_browser;
        browser.open_watch::<std::convert::Infallible>(String::new(), None, None);
        let generation = browser.generation;
        let mut older = row("a", Idle);
        older.created_at = Some("2026-11-28T10:00:00Z".into());
        older.updated_at = older.created_at.clone().unwrap();
        let mut newer = row("b", Idle);
        newer.created_at = Some("2026-11-28T11:00:00Z".into());
        newer.updated_at = newer.created_at.clone().unwrap();
        let rows = vec![older.clone(), newer];
        let summaries = rows.iter().map(WatchSummary::prepare).collect();
        assert!(browser.apply(generation, 10, None, rows, vec![], None, vec![], None));
        browser.apply_watch_summaries(generation, 10, summaries);
        let painted_row = |screen: &str, title: &str| {
            screen
                .lines()
                .position(|line| line.contains(title))
                .unwrap()
        };
        let before = paint(browser, 120, 28);
        let old_position = painted_row(&before, "task a");
        assert!(painted_row(&before, "task b") < old_position);
        older.activity = Tools;
        older.updated_at = "2026-11-28T12:00:00Z".into();
        let active = WatchSummary::prepare(&older).with_run(Some("run-a".into()));
        ui.apply(UiUpdate::BrowserPatch {
            patch: Box::new(BrowserPatch {
                generation,
                read_sequence: 11,
                rows: vec![older],
                display_times: vec![],
                missing_ids: vec![],
                limited_titles: vec![],
                excerpt: None,
                watch_summaries: vec![active],
            }),
        });
        let after = paint(&ui.thread_browser, 120, 28);
        assert_eq!(painted_row(&after, "task a"), old_position);
        assert_eq!(
            painted_row(&after, "task b"),
            painted_row(&before, "task b")
        );
        let mark = Tools.column_label();
        assert!(!before.lines().nth(old_position).unwrap().contains(mark));
        assert!(
            after.lines().nth(old_position).unwrap().contains(mark),
            "{after}"
        );
    }
    #[test]
    fn tab_keeps_selection_filter_and_seen_identity_snapshot_but_changes_real_page_mode() {
        use shellboy_protocol::activity::ActivityPhase::{Completed, Tools};
        let mut browser = browser();
        paint(&browser, 120, 28);
        browser.selected = browser
            .items
            .iter()
            .position(|row| row.thread_id == "done")
            .unwrap();
        browser.mark_opened("done");
        browser.filter = "task".into();
        let tab = KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE);
        for (mode, sequence) in [(BrowserMode::List, 20), (BrowserMode::Watch, 21)] {
            let ThreadOutcome::Load(action) = browser.key::<std::convert::Infallible>(tab) else {
                panic!("mode switch must request a page");
            };
            let UiAction::LoadThreads {
                mode: requested,
                generation,
                filter,
                cursor,
                ..
            } = *action
            else {
                panic!("expected Thread page request");
            };
            assert_eq!(requested, mode);
            assert_eq!(filter, "task");
            assert!(cursor.is_none());
            if mode == BrowserMode::Watch {
                assert!(paint(&browser, 120, 28).contains("task done"));
            }
            assert!(browser.apply(
                generation,
                sequence,
                None,
                vec![row("active", Tools), row("done", Completed)],
                vec![],
                None,
                vec![],
                None,
            ));
            assert_eq!(browser.items()[browser.selected()].thread_id, "done");
        }
        assert!(
            browser
                .watch
                .borrow()
                .seen_completions()
                .iter()
                .any(|key| key.run_id == "run-done" && key.answer_id == "answer-done")
        );
    }
    #[test]
    fn watch_empty_limited_page_keeps_explicit_next_cursor_and_scope() {
        let mut browser = japanese_browser();
        let request = browser.open_watch::<std::convert::Infallible>(
            "sparse".into(),
            Some("root".into()),
            None,
        );
        assert!(
            matches!(request,UiAction::LoadThreads {mode:BrowserMode::Watch,descendant_root:Some(root),..} if root=="root")
        );
        browser.apply(
            browser.generation,
            10,
            None,
            vec![],
            vec![],
            Some("continuation".into()),
            vec![],
            None,
        );
        browser.apply_watch_summaries(browser.generation, 10, vec![]);
        browser.notice("検査範囲に達しました。続きから確認できます".into());
        let text = paint(&browser, 100, 20);
        assert!(text.contains("続きの候補があります"));
        assert!(
            matches!(browser.key::<std::convert::Infallible>(KeyEvent::new(KeyCode::PageDown,KeyModifiers::NONE)),ThreadOutcome::Load(action) if matches!(&*action,UiAction::LoadThreads {cursor:Some(cursor),mode:BrowserMode::Watch,descendant_root:Some(root),..} if cursor=="continuation" && root=="root"))
        );
    }
    #[test]
    fn stop_and_retry_confirmations_capture_run_and_recovery_generation_without_late_retarget() {
        use shellboy_protocol::activity::ActivityPhase::Recovery;
        let mut ui = UiState::<TestHost>::new(&japanese_config(), std::path::PathBuf::new());
        ui.thread_browser = browser();
        ui.thread_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        assert!(
            matches!(&ui.confirmation,Some(super::super::Confirmation::Watch(target)) if target.run_id=="run-recover")
        );
        let generation = ui.thread_browser.generation;
        paint(&ui.thread_browser, 120, 28);
        ui.thread_browser.apply_watch_details(
            generation,
            20,
            vec![detail("recover", "replacement", Recovery, 2)],
            vec![],
        );
        assert!(
            ui.confirmation_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE))
                .is_empty()
        );
        ui.thread_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::ALT));
        paint(&ui.thread_browser, 120, 28);
        ui.thread_browser.apply_watch_details(
            generation,
            21,
            vec![detail("recover", "replacement", Recovery, 3)],
            vec![],
        );
        assert!(
            ui.confirmation_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE))
                .is_empty(),
            "old recovery must not retry a later recovery of the same Run"
        );
        ui.thread_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        assert!(
            matches!(ui.confirmation_key(KeyEvent::new(KeyCode::Char('y'),KeyModifiers::NONE)).as_slice(),[UiAction::WatchAction(target)] if target.kind==WatchActionKind::Stop && target.run_id=="replacement")
        );
    }
    #[test]
    fn descendant_hotkey_respects_custom_send_binding_and_scope_clears_for_f2() {
        let mut ui = UiState::<TestHost>::new(&japanese_config(), std::path::PathBuf::new());
        ui.select_thread("root".into());
        ui.viewport = Rect::new(0, 0, 100, 30);
        let actions = ui.event(Event::Key(KeyEvent::new(
            KeyCode::Char('d'),
            KeyModifiers::ALT,
        )));
        assert!(actions.iter().any(|action|matches!(action,UiAction::LoadThreads {mode:BrowserMode::Watch,descendant_root:Some(root),..} if root=="root")));
        let scope = ui.take_deferred_actions();
        let generation = scope
            .iter()
            .find_map(|action| match action {
                UiAction::ObserveDescendants { generation, roots } => {
                    assert_eq!(roots, &vec!["root".to_string()]);
                    Some(*generation)
                }
                _ => None,
            })
            .unwrap();
        ui.event(Event::Key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE)));
        assert!(ui.take_deferred_actions().iter().any(|action|matches!(action,UiAction::ObserveDescendants {generation:g,roots} if *g>generation && roots.is_empty())));
        let mut config = japanese_config();
        config.send_key = "Alt+D".into();
        let mut configured = UiState::<TestHost>::new(&config, std::path::PathBuf::new());
        configured.select_thread("root".into());
        configured.event(Event::Key(KeyEvent::new(
            KeyCode::Char('d'),
            KeyModifiers::ALT,
        )));
        assert!(
            !configured.thread_browser.visible(),
            "configured send shortcut has precedence over descendant Watch"
        );
    }
    #[test]
    fn external_deletion_advances_watch_generation_without_losing_surviving_live_details() {
        use shellboy_protocol::activity::ActivityPhase::Tools;
        let mut browser = browser();
        paint(&browser, 120, 28);
        let old_generation = browser.generation;
        browser.selected = browser
            .items
            .iter()
            .position(|row| row.thread_id == "active")
            .unwrap();
        browser.remove_deleted(&["recover".into()]);
        assert_ne!(browser.generation, old_generation);
        assert_eq!(browser.watch.borrow().generation(), browser.generation);
        assert!(browser.watch.borrow().row("recover").is_none());
        assert!(!browser.watch_summaries.contains_key("recover"));
        assert_eq!(browser.items[browser.selected].thread_id, "active");
        paint(&browser, 120, 28);
        assert!(!browser.apply_watch_details(
            old_generation,
            100,
            vec![detail("active", "stale", Tools, 1)],
            vec![]
        ));
        assert!(browser.apply_watch_details(
            browser.generation,
            1,
            vec![detail("active", "replacement", Tools, 1)],
            vec![]
        ));
        let target = browser
            .watch
            .borrow()
            .action_target("active", WatchActionKind::Stop)
            .unwrap();
        assert_eq!(target.run_id, "replacement");
        assert_eq!(target.browser_generation, browser.generation);
        paint(&browser, 120, 28);
        let Some(UiAction::ObserveBrowser { detail_ids, .. }) =
            browser.observe::<std::convert::Infallible>(true)
        else {
            panic!()
        };
        assert!(!detail_ids.iter().any(|id| id == "recover"));
    }

    #[test]
    fn queued_watch_details_are_rejected_after_cover_resize_and_scope_change() {
        use shellboy_protocol::activity::ActivityPhase::Tools;
        let mut ui = UiState::<TestHost>::new(&japanese_config(), std::path::PathBuf::new());
        ui.thread_browser = browser();
        paint(&ui.thread_browser, 120, 28);
        let generation = ui.thread_browser.generation;
        ui.help_visible = true;
        ui.apply(UiUpdate::WatchDetails {
            generation,
            read_sequence: 30,
            details: vec![detail("active", "covered", Tools, 1)],
            missing_ids: vec!["done".into()],
        });
        assert_eq!(
            ui.thread_browser
                .watch
                .borrow()
                .action_target("active", WatchActionKind::Stop)
                .unwrap()
                .run_id,
            "run-active"
        );
        assert!(ui.thread_browser.watch.borrow().row("done").is_some());
        ui.help_visible = false;
        ui.event(Event::Resize(1, 1));
        ui.apply(UiUpdate::WatchDetails {
            generation,
            read_sequence: 31,
            details: vec![detail("active", "resized", Tools, 1)],
            missing_ids: vec![],
        });
        assert_eq!(
            ui.thread_browser
                .watch
                .borrow()
                .action_target("active", WatchActionKind::Stop)
                .unwrap()
                .run_id,
            "run-active"
        );
        ui.event(Event::Resize(80, 9));
        ui.thread_browser.selected = ui
            .thread_browser
            .items
            .iter()
            .position(|row| row.thread_id == "done")
            .unwrap();
        paint(&ui.thread_browser, 80, 9);
        assert_eq!(
            ui.thread_browser.watch_visible_ids.borrow().as_slice(),
            ["done"]
        );
        // A newly painted small viewport replaces the old scope before a queued old read arrives.
        ui.apply(UiUpdate::WatchDetails {
            generation,
            read_sequence: 32,
            details: vec![
                detail("active", "offscreen", Tools, 1),
                detail("done", "fresh-done", Tools, 1),
            ],
            missing_ids: vec!["recover".into()],
        });
        assert_eq!(
            ui.thread_browser
                .watch
                .borrow()
                .action_target("active", WatchActionKind::Stop)
                .unwrap()
                .run_id,
            "run-active"
        );
        assert_eq!(
            ui.thread_browser
                .watch
                .borrow()
                .action_target("done", WatchActionKind::Stop)
                .unwrap()
                .run_id,
            "fresh-done"
        );
        assert!(ui.thread_browser.watch.borrow().row("recover").is_some());
    }
    #[test]
    fn watch_page_provenance_discloses_bounded_titles_without_overwriting_newer_patch_evidence() {
        let mut browser = browser();
        browser.limited_titles.insert("recover".into());
        browser.row_versions.insert("recover".into(), (30, true));
        assert!(browser.apply_watch_page_info(
            browser.generation,
            10,
            WatchPageInfo {
                read_at: "2026-10-31T10:00:00Z".into(),
                limited_titles: vec!["active".into()],
                continuation_limited: true,
            }
        ));
        assert!(
            browser.limited_titles.contains("recover"),
            "an older page cannot clear a newer patch's limited title"
        );
        assert!(browser.limited_titles.contains("active"));
        let text = paint(&browser, 120, 28);
        assert!(text.contains("検索未確認"));
        let ThreadOutcome::Info(info) = browser
            .key::<std::convert::Infallible>(KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE))
        else {
            panic!()
        };
        assert!(info.contains("候補ページ取得: 2026-10-31T10:00:00Z"));
        assert!(info.contains("行の現在状態は後続通知で更新"));
        assert!(info.contains("候補検査は上限まで"));
        assert!(!browser.apply_watch_page_info(
            browser.generation,
            9,
            WatchPageInfo {
                read_at: "old".into(),
                limited_titles: vec![],
                continuation_limited: false
            }
        ));
        assert_eq!(
            browser.watch_page_info.as_ref().unwrap().read_at,
            "2026-10-31T10:00:00Z"
        );
        browser.mode = BrowserMode::List;
        assert!(!browser.apply_watch_page_info(
            browser.generation,
            10,
            WatchPageInfo {
                read_at: "wrong mode".into(),
                limited_titles: vec![],
                continuation_limited: false
            }
        ));
    }
    #[test]
    fn coherent_metadata_then_detail_reply_preserves_actual_painted_scope_until_next_frame() {
        use shellboy_protocol::activity::ActivityPhase::Recovery;
        let mut ui = UiState::<TestHost>::new(&japanese_config(), std::path::PathBuf::new());
        ui.thread_browser = browser();
        paint(&ui.thread_browser, 120, 28);
        let generation = ui.thread_browser.generation;
        let changed = row("active", Recovery);
        let summary = WatchSummary::prepare(&changed).with_run(Some("new-recovery-run".into()));
        ui.apply(UiUpdate::BrowserPatch {
            patch: Box::new(BrowserPatch {
                generation,
                read_sequence: 40,
                rows: vec![changed],
                display_times: vec![],
                missing_ids: vec![],
                limited_titles: vec![],
                excerpt: None,
                watch_summaries: vec![summary],
            }),
        });
        assert!(
            ui.thread_browser
                .watch_visible_ids
                .borrow()
                .iter()
                .any(|id| id == "active"),
            "metadata cache invalidation cannot discard a currently painted consumer"
        );
        ui.apply(UiUpdate::WatchDetails {
            generation,
            read_sequence: 40,
            details: vec![detail("active", "new-recovery-run", Recovery, 7)],
            missing_ids: vec![],
        });
        let target = ui
            .thread_browser
            .watch
            .borrow()
            .action_target("active", WatchActionKind::Retry)
            .unwrap();
        assert_eq!(target.run_id, "new-recovery-run");
        assert_eq!(target.turn_generation, Some(7));
        // Explicit navigation retires the old painted window before a redraw.
        ui.thread_browser
            .key::<std::convert::Infallible>(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert!(ui.thread_browser.watch_visible_ids.borrow().is_empty());
        ui.apply(UiUpdate::WatchDetails {
            generation,
            read_sequence: 41,
            details: vec![detail("active", "late", Recovery, 8)],
            missing_ids: vec![],
        });
        assert_eq!(
            ui.thread_browser
                .watch
                .borrow()
                .action_target("active", WatchActionKind::Retry)
                .unwrap()
                .run_id,
            "new-recovery-run"
        );
        paint(&ui.thread_browser, 120, 28);
        ui.thread_browser.observe::<std::convert::Infallible>(false);
        assert!(
            ui.thread_browser.watch_visible_ids.borrow().is_empty(),
            "covering the popup retires painted consumers too"
        );
    }

    #[test]
    fn list_and_watch_wheel_select_rows_without_pagination_deletion_or_tree_actions() {
        let mut browser = browser();
        paint(&browser, 100, 30);
        let first = browser.selected;
        assert!(browser.wheel(1));
        assert_ne!(browser.selected, first);
        assert!(
            browser.watch_visible_ids.borrow().is_empty(),
            "wheel retires detail geometry until repaint"
        );
        assert!(browser.wheel(100));
        assert!(!browser.wheel(3));
        browser.key::<std::convert::Infallible>(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        browser.key::<std::convert::Infallible>(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
        paint(&browser, 100, 30);
        assert!(browser.wheel(-100));
        assert!(!browser.wheel(-3));
        assert_eq!(browser.mode, BrowserMode::List);
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies UI clock samples for explicit scheduling boundaries or saved observation rows"
    )]
    fn narrow_watch_keeps_state_and_age_when_title_or_command_is_long() {
        use crate::live_work_model::{LiveWorkRow, LiveWorkSnapshot, LiveWorkTarget};
        use crate::watch::{WatchAge, WatchAgeOrigin};
        use shellboy_protocol::activity::ActivityPhase;
        for width in [80, 140] {
            for phase in [ActivityPhase::Recovery, ActivityPhase::Background] {
                let mut browser = japanese_browser();
                browser.open_watch::<std::convert::Infallible>(String::new(), None, None);
                let mut item = row("probe", phase);
                item.title = if phase == ActivityPhase::Recovery {
                    "LONG_TITLE_".repeat(30)
                } else {
                    "Short title".into()
                };
                let summary = WatchSummary::prepare(&item).with_run(Some("run-probe".into()));
                let generation = browser.generation;
                assert!(browser.apply(
                    generation,
                    10,
                    None,
                    vec![item],
                    vec![],
                    None,
                    vec![],
                    None
                ));
                browser.apply_watch_summaries(generation, 10, vec![summary]);
                paint(&browser, width, 28);
                let mut facts = detail("probe", "run-probe", phase, 1).facts().clone();
                if phase == ActivityPhase::Recovery {
                    facts.state_age = Some(WatchAge {
                        elapsed_base: Duration::from_secs(123),
                        observed_at: crate::test_clock::std_now(),
                        origin: WatchAgeOrigin::SavedTransition,
                        saved_at: Some(chrono::Utc::now()),
                    });
                    facts.recovery_reason = Some("LONG_RECOVERY_REASON_".repeat(40));
                } else {
                    facts.work = Some(LiveWorkSnapshot {
                        run_id: "run-probe".into(),
                        rows: vec![LiveWorkRow {
                            description: None,
                            target: LiveWorkTarget::Shell {
                                execution_id: "probe-execution".into(),
                                turn_id: facts.turn_id.clone(),
                            },
                            label: format!("printf {}", "LONG_COMMAND_".repeat(80)),
                            state: "running".into(),
                            started_at: None,
                            elapsed_base: Some(Duration::from_secs(123)),
                            last_output_at: None,
                            wait_info: None,
                            output_age_base: None,
                        }],
                        shells: 1,
                        waits: Some(0),
                        overflow: 0,
                        counts_capped: false,
                        observed_at: crate::test_clock::std_now(),
                    });
                }
                assert!(browser.apply_watch_details(generation, 11, vec![facts.prepare()], vec![]));
                let text = paint(&browser, width, 28);
                assert!(
                    text.contains(phase.column_label()),
                    "activity disappeared at width{width}: {text}"
                );
                if phase == ActivityPhase::Recovery {
                    assert!(text.contains("LONG_TITLE"), "title disappeared: {text}");
                    assert!(
                        text.lines().any(|line| line.contains("復旧待ち")
                            && line.contains(':')
                            && line.contains("LONG_RECOVERY")),
                        "recovery age/detail disappeared: {text}"
                    );
                } else {
                    assert!(
                        text.lines().any(|line| line.contains("表示内最古の作業")
                            && line.contains("秒")
                            && line.contains("printf")),
                        "work age/command disappeared: {text}"
                    );
                }
            }
        }
    }
    #[test]
    fn fitting_watch_viewport_reconciles_anchor_offset_before_formatting_and_scope() {
        use shellboy_protocol::activity::ActivityPhase::Tools;
        let mut browser = japanese_browser();
        browser.open_watch::<std::convert::Infallible>(String::new(), None, None);
        let rows = ["a", "b", "c"]
            .into_iter()
            .map(|id| row(id, Tools))
            .collect::<Vec<_>>();
        let summaries = rows
            .iter()
            .map(|item| {
                WatchSummary::prepare(item).with_run(Some(format!("run-{}", item.thread_id)))
            })
            .collect();
        let generation = browser.generation;
        browser.apply(generation, 10, None, rows, vec![], None, vec![], None);
        browser.apply_watch_summaries(generation, 10, summaries);
        paint(&browser, 120, 28);
        let first = browser.items[browser.visible_indices()[0]].title.clone();
        browser.selected = browser.visible_indices()[1];
        *browser.table_state.get_mut().offset_mut() = 1;
        let text = paint(&browser, 120, 28);
        assert!(
            text.contains(&first),
            "fitting Watch must paint its first row: {text}"
        );
        assert_eq!(browser.table_state.borrow().offset(), 0);
        assert_eq!(browser.watch_visible_ids.borrow().len(), 3);
    }
    #[test]
    fn watch_formats_only_viewport_neighborhoods_and_keeps_actual_visible_rows() {
        use shellboy_protocol::activity::ActivityPhase::Tools;
        for width in [80, 140] {
            let mut browser = japanese_browser();
            browser.open_watch::<std::convert::Infallible>(String::new(), None, None);
            let rows = (0..2000)
                .map(|n| {
                    let mut item = row(&format!("{n:04}"), Tools);
                    item.title = format!("ROW_{n:04}");
                    item
                })
                .collect::<Vec<_>>();
            let summaries = rows
                .iter()
                .map(|item| {
                    WatchSummary::prepare(item).with_run(Some(format!("run-{}", item.thread_id)))
                })
                .collect();
            let generation = browser.generation;
            browser.apply(generation, 10, None, rows, vec![], None, vec![], None);
            browser.apply_watch_summaries(generation, 10, summaries);
            for key in [
                KeyCode::Home,
                KeyCode::End,
                KeyCode::PageUp,
                KeyCode::Up,
                KeyCode::PageDown,
                KeyCode::Down,
                KeyCode::Home,
            ] {
                browser.key::<std::convert::Infallible>(KeyEvent::new(key, KeyModifiers::NONE));
                WATCH_LINE_BUILDS.with(|count| count.set(0));
                let text = paint(&browser, width, 28);
                let capacity = browser.table_body_rows.get();
                let built = WATCH_LINE_BUILDS.with(std::cell::Cell::get);
                assert!(
                    built <= 4 * capacity + 8,
                    "formatted {built} rows for {capacity} viewport rows"
                );
                let ids = browser.watch_visible_ids.borrow();
                assert!(!ids.is_empty());
                for id in ids.iter() {
                    assert!(
                        text.contains(&format!("ROW_{id}")),
                        "visible {id} was not rendered at {width}: {text}"
                    );
                }
            }
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod language_tests {
    use super::*;
    use crate::ui::UiState;
    use crate::watch::WatchDetail;
    use shellboy_protocol::activity::ActivityPhase;

    fn record(id: &str, phase: ActivityPhase) -> ThreadSummary {
        ThreadSummary {
            detail_revision: 0,
            has_children: false,
            title_fallback: None,
            descendants: None,
            title_truncated: false,
            activity_detail: None,
            latest_completion: None,
            awaiting_reply: 0,
            awaiting_thread_replies: 0,
            awaiting_named_count_exact: true,
            awaiting_named_count: 0,
            awaiting_thread_count: 0,
            awaiting_thread_count_exact: true,
            awaiting_replies_count_exact: true,
            awaiting_named_oldest_at: None,
            awaiting_replies: 0,
            archived_at: None,
            tags: Vec::new(),
            last_end_message: None,
            last_input: None,
            revisit: None,
            thread_id: id.into(),
            title: format!("Task {id}"),
            cwd: "/synthetic".into(),
            parent_thread_id: None,
            state: "saved_native_state".into(),
            activity: phase,
            latest_run_stop_reason: None,
            updated_at: "saved".into(),
            created_at: None,
            excerpt: String::new(),
            excerpt_complete: true,
        }
    }
    fn populate(ui: &mut UiState<TestHost>, watch: bool) {
        use ActivityPhase::*;
        // All content is synthetic ASCII so the common checker can examine every cell.
        let browser = &mut ui.thread_browser;
        if watch {
            browser.open_watch::<std::convert::Infallible>(String::new(), None, None);
        } else {
            browser.open::<std::convert::Infallible>(String::new(), vec![], None);
        }
        let rows = [
            Recovery,
            Preparing,
            AwaitingModel,
            Background,
            Completed,
            Stopped,
        ]
        .into_iter()
        .enumerate()
        .map(|(index, phase)| record(&index.to_string(), phase))
        .collect::<Vec<_>>();
        let summaries = rows.iter().map(WatchSummary::prepare).collect();
        let generation = browser.generation;
        assert!(browser.apply(
            generation,
            1,
            None,
            rows.clone(),
            vec![],
            None,
            vec![],
            None
        ));
        if watch {
            browser.apply_watch_summaries(generation, 1, summaries);
            let details = rows
                .iter()
                .map(|row| {
                    WatchDetail {
                        thread_id: row.thread_id.clone(),
                        latest_run_id: Some(format!("run-{}", row.thread_id)),
                        answer_id: (row.activity == Completed)
                            .then(|| format!("answer-{}", row.thread_id)),
                        turn_id: None,
                        turn_generation: None,
                        phase: row.activity,
                        parent_title: None,
                        state_age: None,
                        model_request_age: None,
                        work: None,
                        recovery_reason: None,
                        answer_preview: None,
                        pending_messages: Some((0, true)),
                        refused_readers: Vec::new(),
                        shell_selection_limited: false,
                        revisit: None,
                    }
                    .prepare()
                })
                .collect();
            assert!(
                browser
                    .watch
                    .get_mut()
                    .apply_details(generation, 1, details)
            );
        }
    }
    #[test]
    fn list_is_registered_with_both_languages_and_terminal_width_policies() {
        fn configure(ui: &mut UiState<TestHost>) {
            populate(ui, false);
        }
        fn expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &[
                    "Conversations",
                    "Recovery needed",
                    "Awaiting model",
                    "Esc Back",
                    "Enter Open",
                    "Ctrl+D Delete",
                ],
                UiLanguage::Ja => &[
                    "会話一覧",
                    "復旧待ち",
                    "応答待ち",
                    "Esc戻る",
                    "Enter切替",
                    "Ctrl+D削除",
                ],
            }
        }
        super::super::i18n::verify_screen(configure, expected);
    }
    #[test]
    fn watch_is_registered_with_both_languages_and_terminal_width_policies() {
        fn configure(ui: &mut UiState<TestHost>) {
            populate(ui, true);
        }
        fn expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &[
                    "Work Watch",
                    "Recovery needed",
                    "Awaiting model",
                    "Owned-work details unavailable",
                    "Confirm stop",
                    "Confirm retry",
                    "Alt+O Output",
                ],
                UiLanguage::Ja => &[
                    "作業の監視",
                    "復旧待ち",
                    "応答待ち",
                    "所有する作業の詳細は未取得",
                    "停止確認",
                    "再試行確認",
                    "Alt+O 出力詳細",
                ],
            }
        }
        super::super::i18n::verify_screen(configure, expected);
    }
    #[test]
    fn descendant_watch_and_empty_states_are_registered() {
        fn descendant_count(ui: &mut UiState<TestHost>) -> u64 {
            populate(ui, true);
            ui.thread_browser.descendant_root = Some("root".into());
            let Some(UiAction::ObserveDescendants { generation, .. }) =
                ui.descendants
                    .observe::<std::convert::Infallible>(vec!["root".into()])
            else {
                panic!("new root must be observed");
            };
            ui.apply(UiUpdate::Descendants {
                generation,
                read_sequence: 1,
                counts: vec![crate::selected_lineage::DescendantCount {
                    root: "root".into(),
                    available: true,
                    active: 2,
                    recovery: 1,
                    truncated: false,
                    cycle: false,
                }],
                error: None,
            });
            generation
        }
        fn descendant(ui: &mut UiState<TestHost>) {
            descendant_count(ui);
        }
        fn stale(ui: &mut UiState<TestHost>) {
            let generation = descendant_count(ui);
            ui.apply(UiUpdate::Descendants {
                generation,
                read_sequence: 2,
                counts: vec![],
                error: Some("fixture refresh failure".into()),
            });
        }
        fn stale_expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &["Refresh failed", "Active 2"],
                UiLanguage::Ja => &["稼働2", "前回の値", "更新失敗"],
            }
        }
        fn descendant_expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &["Descendant Watch", "Confirm stop", "Active 2", "Recovery 1"],
                UiLanguage::Ja => &["子孫の監視", "停止確認", "稼働2", "復旧1"],
            }
        }
        fn empty(ui: &mut UiState<TestHost>) {
            let browser = &mut ui.thread_browser;
            browser.open::<std::convert::Infallible>(String::new(), vec![], None);
            assert!(browser.apply(
                browser.generation,
                1,
                None,
                vec![],
                vec![],
                None,
                vec![],
                None
            ));
        }
        fn empty_expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &["No conversations", "Filter >"],
                UiLanguage::Ja => &["会話がありません", "検索 >"],
            }
        }
        super::super::i18n::verify_screen(descendant, descendant_expected);
        super::super::i18n::verify_screen(stale, stale_expected);
        super::super::i18n::verify_screen(empty, empty_expected);
    }
    #[test]
    fn watch_title_counts_use_complete_singular_and_plural_messages() {
        for (count, phrase) in [
            (0, "0 conversations"),
            (1, "1 conversation"),
            (2, "2 conversations"),
        ] {
            for (descendants, heading) in [(false, "Work Watch"), (true, "Descendant Watch")] {
                let title = BrowserMessage::WatchTitle {
                    count,
                    descendants,
                    loading: false,
                }
                .render(UiLanguage::En);
                assert_eq!(title, format!("{heading} | {phrase}"));
            }
        }
    }
    #[test]
    fn footer_line_budget_preserves_dense_rows_and_never_clips_in_both_languages() {
        for policy in [Some(1), Some(2), None] {
            super::super::text_width::set_terminal_width(policy);
            for language in [UiLanguage::En, UiLanguage::Ja] {
                for archived in [ArchivedFilter::Exclude, ArchivedFilter::Only] {
                    let browser = ThreadBrowser {
                        language,
                        archived,
                        ..ThreadBrowser::default()
                    };
                    let unarchive = archived == ArchivedFilter::Only;
                    // Every footer threshold the draw code can reach.
                    for width in 8..=108usize {
                        let keys = browser.list_footer_keys(width);
                        assert!(!keys.contains('{'), "unsubstituted label: {keys}");
                        if width >= 17 {
                            assert!(
                                keys.lines().all(|line| line.width() <= width),
                                "{language:?} {archived:?} width {width}: {keys}"
                            );
                        }
                        // A tier that names an archive key names the whole label of
                        // the action it performs (never the opposite one).
                        if keys.contains("Ctrl+A") {
                            let label = match (language, unarchive) {
                                (UiLanguage::En, false) => "Ctrl+A Archive",
                                (UiLanguage::En, true) => "Ctrl+A Unarchive",
                                (UiLanguage::Ja, false) => "Ctrl+Aアーカイブ",
                                (UiLanguage::Ja, true) => "Ctrl+Aアーカイブ解除",
                            };
                            assert!(
                                keys.contains(label),
                                "{language:?} {archived:?} {width}: {keys}"
                            );
                            assert!(keys.contains("Ctrl+G"), "{keys}");
                            assert!(keys.contains("F1"), "F1 must survive: {keys}");
                        }
                    }
                    // Wide terminals get the single dense line; 60 columns the two-line one.
                    assert_eq!(browser.list_footer_keys(108).lines().count(), 1);
                    let medium = browser.list_footer_keys(60 - 8);
                    assert_eq!(medium.lines().count(), 2, "{language:?} {medium}");
                    assert!(medium.contains("Ctrl+A"), "{medium}");
                }
            }
        }
        super::super::text_width::clear_terminal_width();
    }
    #[test]
    fn actual_browser_borders_remain_aligned_in_both_modes_and_languages() {
        use ratatui::{Terminal, backend::TestBackend};
        for policy in [Some(1), Some(2), None] {
            super::super::text_width::set_terminal_width(policy);
            for width in [80, 120] {
                for language in [UiLanguage::En, UiLanguage::Ja] {
                    for watch in [false, true] {
                        let config = Facts {
                            language,
                            ..Default::default()
                        };
                        let mut ui = UiState::<TestHost>::new(&config, std::path::PathBuf::new());
                        populate(&mut ui, watch);
                        let mut terminal = Terminal::new(TestBackend::new(width, 30)).unwrap();
                        terminal
                            .draw(|frame| super::super::draw(frame, &mut ui))
                            .unwrap();
                        let bounds = ui.thread_browser.paint_bounds().unwrap().outer;
                        let buffer = terminal.backend().buffer();
                        for (x, left) in [(bounds.x, true), (bounds.right() - 1, false)] {
                            for (y, top) in [(bounds.y, true), (bounds.bottom() - 1, false)] {
                                let corner = if policy == Some(1) {
                                    match (left, top) {
                                        (true, true) => "┌",
                                        (false, true) => "┐",
                                        (true, false) => "└",
                                        (false, false) => "┘",
                                    }
                                } else {
                                    "+"
                                };
                                assert_eq!(buffer[(x, y)].symbol(), corner);
                            }
                            for y in bounds.y + 1..bounds.bottom() - 1 {
                                assert_eq!(
                                    buffer[(x, y)].symbol(),
                                    crate::ui::text_width::glyphs::vertical(),
                                    "{policy:?} {width} {language:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
        super::super::text_width::clear_terminal_width();
    }
    #[test]
    fn localized_details_preserve_native_values_and_source_text() {
        let mut row = record("日本語-ID", ActivityPhase::Stopped);
        row.title = "利用者の題名 ◉".into();
        row.state = "raw_native_日本語".into();
        row.cwd = "/原文/workspace".into();
        row.latest_run_stop_reason = Some("app_exit".into());
        row.awaiting_replies = 2;
        row.awaiting_reply = 1;
        row.awaiting_thread_replies = 1;
        row.awaiting_named_count = 1;
        row.awaiting_thread_count = 1;
        let labels = format_reply_waits(
            row.awaiting_reply,
            row.awaiting_named_count_exact,
            row.awaiting_thread_replies,
            UiLanguage::Ja,
        );
        assert!(labels.contains("人の判断待ち1件"), "{labels}");
        let labels = format_reply_waits(17, false, 1, UiLanguage::Ja);
        assert!(labels.contains("人の判断待ち17+件"), "{labels}");
        assert!(!labels.contains("人の判断待ち17件"), "{labels}");
        assert!(labels.contains("スレッド返信待ち1件"), "{labels}");
        let before = format!("{row:?}");
        for language in [UiLanguage::En, UiLanguage::Ja] {
            let info = BrowserMessage::Info {
                thread: &row,
                title: &row.title,
                phase: activity_label(&row, language),
                excerpt: "raw excerpt 日本語",
                page: "",
                controls: "",
            }
            .render(language);
            for raw in [&row.thread_id, &row.title, &row.cwd, &row.state] {
                assert!(info.contains(raw), "{info}");
            }
            assert!(info.contains("Native state: raw_native_日本語"));
            assert!(info.contains("Latest Run stop reason: app_exit"));
            assert!(info.contains("raw excerpt 日本語"));
            let detail = BrowserMessage::Detail {
                thread: &row,
                interrupted: false,
            }
            .render(language);
            assert!(
                detail.contains(if language == UiLanguage::Ja {
                    "人の判断待ち1件・スレッド返信待ち1件"
                } else {
                    "1 human decisions · 1 thread replies"
                }),
                "{detail}"
            );
        }
        assert_eq!(before, format!("{row:?}"));
    }
    #[test]
    fn failed_and_empty_watch_screens_preserve_recovery_controls() {
        fn failed(ui: &mut UiState<TestHost>) {
            let browser = &mut ui.thread_browser;
            browser.open::<std::convert::Infallible>(String::new(), vec![], None);
            browser.failed(browser.generation, "provider_unavailable".into());
        }
        fn failed_expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &[
                    "Fetch failed",
                    "Esc Back",
                    "Ctrl+R Refresh",
                    "provider_unavailable",
                ],
                UiLanguage::Ja => &[
                    "取得失敗",
                    "Esc戻る",
                    "Ctrl+R再取得",
                    "provider_unavailable",
                ],
            }
        }
        fn empty_watch(ui: &mut UiState<TestHost>) {
            let browser = &mut ui.thread_browser;
            browser.open_watch::<std::convert::Infallible>(String::new(), None, None);
            assert!(browser.apply(
                browser.generation,
                1,
                None,
                vec![],
                vec![],
                None,
                vec![],
                None
            ));
        }
        fn empty_expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &[
                    "Work Watch",
                    "No work to display",
                    "Confirm stop",
                    "Confirm retry",
                ],
                UiLanguage::Ja => &[
                    "作業の監視",
                    "現在表示する作業はありません",
                    "停止確認",
                    "再試行確認",
                ],
            }
        }
        super::super::i18n::verify_screen(failed, failed_expected);
        super::super::i18n::verify_screen(empty_watch, empty_expected);
    }
}
