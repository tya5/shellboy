//! Task-oriented help and contextual readouts, rendered by the shared popup reader.
use crate::{
    i18n::{Message, local},
    key_matches::key_matches,
    key_vocabulary::Action,
    theme,
};
use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};
use shellboy_protocol::startup::UiLanguage;

pub struct Page {
    pub title: &'static str,
    pub context: &'static str,
    content: Content,
}
impl Page {
    pub fn reader_body_bytes(&self) -> usize {
        match &self.content {
            Content::Fixed(lines) => crate::presentation::line_storage_bytes(lines),
            Content::Guide(rows) => {
                rows.capacity() * std::mem::size_of::<Row>()
                    + rows
                        .iter()
                        .map(|row| match row {
                            Row::Section(text) | Row::Note(text, _) => text.capacity(),
                            Row::Entry(key, text) => key.capacity() + text.capacity(),
                            Row::Blank => 0,
                        })
                        .sum::<usize>()
            }
        }
    }
}
enum Content {
    Fixed(Vec<Line<'static>>),
    Guide(Vec<Row>),
}
enum Row {
    Section(String),
    Entry(String, String),
    Note(String, UiLanguage),
    Blank,
}
struct Guide {
    rows: Vec<Row>,
    language: UiLanguage,
}

impl Page {
    pub fn info(title: &'static str, context: &'static str, text: String) -> Self {
        let text = crate::presentation::sanitize_plain(&text, 0).0;
        Self {
            title,
            context,
            content: Content::Fixed(
                text.lines()
                    .map(|line| Line::from(line.to_owned()))
                    .collect(),
            ),
        }
    }

    pub fn guide(
        language: UiLanguage,
        send_key: &str,
        newline_keys: &[String],
        details: &str,
        cache_bytes: [u64; 4],
    ) -> Self {
        let mut page = Guide {
            rows: Vec::new(),
            language,
        };
        page.section(local!(language, "よく使う操作", "Common actions"));
        for action in [Action::Send, Action::Newline] {
            page.entry(
                &action.binding(language, send_key, newline_keys),
                action.description(language),
            );
        }
        page.entry(
            "/ask --thread ID --text TEXT",
            local!(
                language,
                "別の会話に返信を依頼。通常の送信は返信を依頼しません",
                "Ask another conversation for a reply. Ordinary sends do not request replies"
            ),
        );
        page.entry(
            &format!(
                "F6 / {}",
                Action::Stop.binding(language, send_key, newline_keys)
            ),
            local!(
                language,
                "内容の詳細を確認 / Runと背景の作業を停止",
                "Inspect content / stop the Run and its background work"
            ),
        );
        page.entry(
            "F8",
            &match language {
                UiLanguage::Ja => {
                    format!("操作を選ぶ（例: {details}）")
                }
                UiLanguage::En => {
                    format!("Choose an action, e.g. {details}")
                }
            },
        );
        for action in [
            Action::Commands,
            Action::History,
            Action::Threads,
            Action::Interrupt,
            Action::Help,
        ] {
            page.entry(
                &action.binding(language, send_key, newline_keys),
                action.description(language),
            );
        }
        page.entry(
            "/help",
            local!(
                language,
                "操作ガイドを開く（F1と同じ）",
                "Open the operation guide (same as F1)"
            ),
        );
        page.section(local!(language, "回答をコピーする", "Copy an answer"));
        page.entry(
            &crate::text_width::glyphs::formatted!(
                "{} → {}",
                "{} > {}",
                Action::History.binding(language, send_key, newline_keys),
                Action::Copy.binding(language, send_key, newline_keys)
            ),
            local!(
                language,
                "焦点を当てた項目の原文を丸ごとコピーする",
                "Copy the complete original of the focused item"
            ),
        );
        page.entry(
            &crate::text_width::glyphs::formatted!(
                "{} → {}",
                "{} > {}",
                Action::History.binding(language, send_key, newline_keys),
                Action::Code.binding(language, send_key, newline_keys)
            ),
            Action::Code.description(language),
        );
        page.entry(
            crate::text_width::glyphs::select("o → c", "o > c"),
            local!(
                language,
                "詳細から原文を開き、表示中の原文ページをコピーする",
                "Open the original from details and copy the displayed page"
            ),
        );
        page.entry(
            "/copy",
            local!(language, "焦点（なければ読んでいる位置）のコードが1つならコピー、複数なら番号を選ぶ。コードなしなら本文全体", "Copy the only code block in the focused item (or reading position); choose a number if there are several, or copy the full text if there are none"),
        );
        page.entry(
            "/copy all",
            local!(
                language,
                "コードだけでなく本文全体をコピーする",
                "Copy the full text, not only code"
            ),
        );
        page.note(local!(language, "番号の表示は1始まり。/copy 項目ID 番号の指定は0始まりです。64KiBを超える本文はoで原文、nで続き、pで先頭を確認します。F2は見えている画面だけの範囲選択です。", "Displayed numbers start at 1; /copy item ID and number start at 0. For text over 64 KiB, use o for original, n for the next page, and p for the first. F2 selects only the visible terminal screen."));
        page.note(local!(
            language,
            "起動中の構造更新の段数は、起動全体の進行割合ではありません。",
            "Startup schema-update steps are not a percentage of overall startup."
        ));
        page.section(local!(
            language,
            "画像やファイルを添付する",
            "Attach images and files"
        ));
        page.entry(
            "/image",
            local!(
                language,
                "クリップボードの画像を下書きに添付する（送信はしない）",
                "Attach a clipboard image to the draft without sending it"
            ),
        );
        page.entry(
            local!(language, "/attach パス", "/attach PATH"),
            local!(
                language,
                "画像やファイルを下書きに添付する",
                "Attach an image or file to the draft"
            ),
        );
        page.note(local!(language, "普通の貼り付けは文字です。画像を取り出せない環境では /attach パス を使います。添付の印・状態は下書きで確認し、上限は設定のlimitsに従います。", "Ordinary paste is text. If clipboard images are unavailable, use /attach PATH. Check attachment marks and status in the draft; configured limits apply."));
        if !send_key.eq_ignore_ascii_case("Ctrl+U")
            && !newline_keys
                .iter()
                .any(|key| key.eq_ignore_ascii_case("Ctrl+U"))
        {
            page.entry(
                "Ctrl+U",
                local!(
                    language,
                    "現在の下書きと添付参照を消去する。送信済み依頼は保持",
                    "Clear the current draft and attachment references; sent requests are retained"
                ),
            );
        }
        if crate::key_matches::unbound(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('l'),
                crossterm::event::KeyModifiers::CONTROL,
            ),
            send_key,
            newline_keys,
        ) {
            page.entry("Ctrl+L", local!(language, "画面全体を描き直す。下書き・選択・表示位置は保持", "Redraw the entire screen without changing draft, selection, or reading position"));
        } else {
            page.entry(
                "Ctrl+L",
                local!(
                    language,
                    "画面再描画は無効（送信・改行キーの設定と重複）",
                    "Redraw is disabled because its key conflicts with send or newline"
                ),
            );
        }
        page.entry(
            "Ctrl+C",
            local!(
                language,
                "Runと所有する背景の作業を停止する",
                "Stop the Run and its background work"
            ),
        );
        page.entry(
            "/reconnect",
            local!(
                language,
                "再接続して未確認の操作結果を確認する。再送しない",
                "Reconnect and check unconfirmed operation receipts without resending"
            ),
        );
        page.entry(
            "Ctrl+Q / /quit",
            local!(
                language,
                "保存・停止処理をしてアプリを終了する",
                "Save and stop work before quitting the application"
            ),
        );
        page.entry(
            "/",
            crate::text_width::glyphs::localized!(
                language,
                "コマンド候補を表示。↑↓で選び、Tabで補完",
                "コマンド候補を表示。^vで選び、Tabで補完",
                "Show commands; select with ↑↓ and complete with Tab",
                "Show commands; select with ^v and complete with Tab"
            ),
        );

        page.section(local!(
            language,
            "会話を読む・切り替える",
            "Read and switch conversations"
        ));
        page.entry(
            local!(language, "ホイール", "Mouse wheel"),
            local!(
                language,
                "会話を上下にスクロールする",
                "Scroll the conversation up or down"
            ),
        );
        page.entry(
            "PgUp / PgDn",
            local!(
                language,
                "会話を画面単位で前後に読む",
                "Read the conversation one screen at a time"
            ),
        );
        page.entry(
            "Ctrl+End",
            local!(
                language,
                "会話の末尾へ戻り、新しい出力に追従する",
                "Return to the end and follow new output"
            ),
        );
        page.entry(
            "Ctrl+T",
            local!(
                language,
                "一覧/Watchを直前のモードで開く（/threadsは一覧）",
                "Open the last list or Watch mode (/threads opens the list)"
            ),
        );
        page.entry(
            local!(language, "一覧内 Tab", "List Tab"),
            local!(
                language,
                "一覧とWatchを切り替える。文字入力は絞り込み",
                "Switch between list and Watch; typing filters the list"
            ),
        );
        page.entry(
            "/threads active",
            local!(
                language,
                "復旧待ち・失敗・未読完了・実行中の作業を監視",
                "Watch recovery, failures, unread completions, and running work"
            ),
        );
        page.entry(
            "/threads descendants",
            local!(
                language,
                "現在の会話を親とする子孫の作業を監視",
                "Watch descendants of the current conversation"
            ),
        );
        let descendant_key = crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('d'),
            crossterm::event::KeyModifiers::ALT,
        );
        if !key_matches(send_key, descendant_key)
            && !newline_keys
                .iter()
                .any(|binding| key_matches(binding, descendant_key))
        {
            page.entry(
                "Alt+D",
                local!(
                    language,
                    "現在の会話の子孫をWatchで開く",
                    "Open descendants of the current conversation in Watch"
                ),
            );
        } else {
            page.entry(
                "Alt+D",
                local!(language, "子孫監視の短縮キーは無効（送信・改行と重複）。/threads descendants を使用", "Descendant Watch shortcut is disabled by a send/newline conflict; use /threads descendants"),
            );
        }
        page.entry(
            local!(language, "Watch内 Ctrl+S / Alt+R", "Watch Ctrl+S / Alt+R"),
            local!(
                language,
                "表示中のRunを停止／復旧待ちを再試行。確認対象が変われば未適用",
                "Stop a displayed Run or retry recovery; a changed target is not applied"
            ),
        );
        page.entry(
            local!(language, "Watch内 Alt+O / Enter", "Watch Alt+O / Enter"),
            local!(
                language,
                "保存出力を読む／会話を開く。削除は一覧側で操作",
                "Read saved output or open a conversation; delete from the list"
            ),
        );
        page.entry(
            local!(language, "一覧内 Delete / Ctrl+D", "List Delete / Ctrl+D"),
            local!(
                language,
                "選んだ会話の削除影響を確認する。まだ削除しない",
                "Review deletion effects for the selected conversation; this does not delete yet"
            ),
        );
        page.entry(
            local!(
                language,
                "一覧内 Ctrl+A / Ctrl+G",
                "List Ctrl+A / Ctrl+G"
            ),
            local!(
                language,
                "Ctrl+A: 選んだ会話と子孫をアーカイブ（一覧から隠すだけ。削除しない）。アーカイブ一覧では解除。Ctrl+G: 通常の一覧とアーカイブ一覧を切替え",
                "Ctrl+A: archive the selected conversation and its descendants (hidden, not deleted); in the archived list, unarchive. Ctrl+G: switch between the list and the archived list"
            ),
        );
        page.note(local!(language, "削除確認ではD/Spaceで子孫も含めるか変更。影響の取得中や実行中の作業がある場合はYで実行できません。Yで削除、N/Escで一覧へ戻ります。文字入力とBackspaceは一覧の絞り込みです。", "In deletion confirmation, D/Space toggles descendants. Y cannot execute while effects are loading or work is running. Y deletes; N/Esc returns to the list. Typing and Backspace filter the list."));
        page.note(local!(
            language,
            "macOSのノートのdeleteはBackspaceです。削除確認にはCtrl+Dかfn+deleteを使ってください。",
            "On macOS laptops delete is Backspace. Use Ctrl+D or fn+delete to confirm deletion."
        ));
        page.entry(
            "Ctrl+N",
            local!(
                language,
                "新しい会話の下書きを作る（/new）",
                "Create a new conversation draft (/new)"
            ),
        );
        page.entry(
            "/switch ID",
            local!(
                language,
                "指定した会話へ切り替える",
                "Switch to the specified conversation"
            ),
        );
        page.entry(
            crate::text_width::glyphs::select("↑ / ↓", "^ / v"),
            crate::text_width::glyphs::localized!(
                language,
                "入力の先頭行で送信履歴を呼び出す。↓で新しい履歴へ",
                "入力の先頭行で送信履歴を呼び出す。vで新しい履歴へ",
                "Recall sent history on the first input line; ↓ selects newer history",
                "Recall sent history on the first input line; v selects newer history"
            ),
        );
        page.note(crate::text_width::glyphs::localized!(
            language,
            "送信履歴の最新からさらに↓で、書きかけの下書きに戻ります。",
            "送信履歴の最新からさらにvで、書きかけの下書きに戻ります。",
            "Press ↓ after the newest sent entry to restore the unfinished draft.",
            "Press v after the newest sent entry to restore the unfinished draft."
        ));

        page.section(local!(
            language,
            "反映待ち・中断・復元",
            "Queued input, interruption, and recovery"
        ));
        page.entry(
            "/replies",
            local!(
                language,
                "返信待ちを確認。Enterで自分宛てに返信、他の宛先は依頼の状態を表示",
                "Open Pending replies; Enter replies to a request for you or opens Request status"
            ),
        );
        page.entry(
            "/queue",
            local!(
                language,
                "保存済みの反映待ち・保留入力を確認／取消",
                "Inspect or cancel saved queued and held input"
            ),
        );
        page.entry(
            "/restore list / /restore draft ID",
            local!(
                language,
                "保存した取消入力・未確定送信を復元",
                "Restore saved cancelled input or an unconfirmed send"
            ),
        );
        page.entry(
            "Esc",
            local!(
                language,
                "画面を閉じる。通常の会話ではTurnだけ中断",
                "Close a screen; in the conversation, interrupt only the Turn"
            ),
        );

        page.section(row_label(
            crate::presentation::rows::RowKind::LiveWork,
            language,
        ));
        page.entry(
            local!(language, "Shift+Tab / クリック", "Shift+Tab / click"),
            crate::text_width::glyphs::localized!(
                language,
                "入力欄の上にある作業を選ぶ。↑↓で移動",
                "入力欄の上にある作業を選ぶ。^vで移動",
                "Select work above the input; use ↑↓ to move",
                "Select work above the input; use ^v to move"
            ),
        );
        page.entry(
            local!(language, "Alt+W / 見出しクリック", "Alt+W / click heading"),
            local!(
                language,
                "作業の中身を開閉。開いた高さは ui.live_work_rows 行で固定",
                "Toggle work details; expanded height is fixed by ui.live_work_rows"
            ),
        );
        page.entry(
            local!(
                language,
                "作業内 Space / F6 / o",
                "Within work Space / F6 / o"
            ),
            local!(
                language,
                "shell出力の開閉／詳細フォーム／子の会話へ",
                "Toggle shell output, open details, or open a child conversation"
            ),
        );
        page.note(local!(language, "Escで入力へ戻ります。見出しには最古の作業と最後の出力の経過を表示し、折りたたみ中も残ります。画面が低く区画がない場合は状態欄に表示します。回答後も残る作業は保存時刻が基準です。抜粋を開いても実行・停止しません。", "Esc returns to input. The heading shows the oldest work and last output ages even when folded; when the screen is too short for the section, the status bar shows them instead. Work that remains after an answer uses saved timestamps. Opening an excerpt does not execute or stop work."));

        page.note(local!(language,
            "◉ は区画、⁂ は通知、$ はシェル、↳ は参照先。⋯ は省略や待機の印です。状態は文字で確認し、枝の線は並びだけを示します。",
            "◉ marks a section, ⁂ a notice, $ a shell, and ↳ a reference. ⋯ marks waiting or omitted detail. Read the state text; tree lines only show position."));

        page.section(local!(
            language,
            "内容・処理状況を調べる",
            "Inspect content and activity"
        ));
        page.entry(
            "F6",
            local!(
                language,
                "会話の内容を選び、詳細・原文・ID・回答の要求サイズを確認（/details）",
                "Select conversation content to inspect details, original, ID, and an answer's request size (/details)"
            ),
        );
        page.entry(
            "F7",
            local!(
                language,
                "現在の項目のリンクを確認・完全URLをコピー（/links）",
                "Inspect links in the current item and copy complete URLs (/links)"
            ),
        );
        page.entry(
            "F8",
            local!(
                language,
                "操作を選び、対象や引数をフォームで指定（/actions / /operations）",
                "Select an action and enter target and arguments in a form (/actions / /operations)"
            ),
        );
        page.entry(
            "/status thread",
            local!(
                language,
                "現在の会話の処理・背景コマンド・子の状態を確認",
                "Inspect the current conversation's work, background commands, and children"
            ),
        );
        page.entry(
            "/status",
            local!(
                language,
                "全会話の作業を確認。終了済みも見るには /status all",
                "Inspect work across conversations; use /status all to include finished work"
            ),
        );
        page.entry(
            "/config get /config set /config check",
            local!(
                language,
                "設定の取得・変更・確認。オプションはCLIと同じ",
                "Read, change, or check settings. Flags match the CLI"
            ),
        );
        page.entry(
            "/schedule list",
            local!(
                language,
                "スケジュールを一覧する。サブコマンドとオプションはCLIと同じ",
                "List schedules. Subcommands and flags match the CLI"
            ),
        );
        page.entry(
            "/service list",
            local!(
                language,
                "サービスを一覧する。サブコマンドとオプションはCLIと同じ",
                "List services. Subcommands and flags match the CLI"
            ),
        );
        page.entry(
            local!(language, "/search 検索語", "/search QUERY"),
            local!(
                language,
                "過去の会話を検索する",
                "Search past conversations"
            ),
        );
        page.entry(
            local!(language, "/received [ページ]", "/received [PAGE]"),
            local!(
                language,
                "失敗・ストリーム差分の受信記録を一覧し、原文を読む",
                "List failed and stream-difference receipts and read their originals"
            ),
        );
        page.note(crate::text_width::glyphs::localized!(
            language,
            "詳細画面: ↑↓で選択 → Enterで詳細。Oで原文、Cでコピー。",
            "詳細画面: ^vで選択 > Enterで詳細。Oで原文、Cでコピー。",
            "Details: select with ↑↓ and open with Enter. O opens the original; C copies.",
            "Details: select with ^v and open with Enter. O opens the original; C copies."
        ));
        page.note(local!(
            language,
            "回答が終わっても背景処理が続く場合があります。受付と処理完了は別です。",
            "Background work can continue after an answer. Acceptance and completion are distinct."
        ));

        page.section(local!(language, "失敗・復旧待ち", "Failures and recovery"));
        page.note(local!(language, "新しい復旧待ちは端末ベルで通知します（他の会話・子も対象、2秒以内はまとめます）。ui.bell = false で無効化できます。", "A terminal bell signals new recovery work, including other conversations and children; events within two seconds are grouped. Disable with ui.bell = false."));
        page.note(local!(language, "音・点滅・タブ表示は端末設定に従います。tmux等ではベルの通過設定が必要な場合があります。", "Sound, flashing, and tab indicators depend on terminal settings. Multiplexers such as tmux may need bell passthrough."));
        page.entry(
            "/retry",
            local!(
                language,
                "現在の復旧待ちを同じ内容で明示的に再試行する",
                "Explicitly retry the current recovery work with the same input"
            ),
        );
        page.entry(
            local!(language, "入力して送信", "Type and send"),
            local!(
                language,
                "新しい指示で再開する。元の指示と区別して保存",
                "Resume with a new instruction, saved separately from the original"
            ),
        );
        page.entry(
            "/stop / /cancel / Ctrl+C",
            local!(language, "現在の作業を停止する", "Stop the current work"),
        );
        page.note(local!(language, "原因と未反映指示は会話下部に残ります。F8で作業・応答処理の詳細を確認できます。", "The cause and pending instruction remain at the bottom of the conversation. F8 shows work and response details."));
        page.note(local!(
            language,
            "保存済みツール結果は再利用します。結果が不明な副作用は詳細で確認してください。",
            "Saved tool results are reused. Check details for side effects with unknown results."
        ));

        page.section(local!(
            language,
            "背景処理・待機",
            "Background work and waiting"
        ));
        page.entry(
            "Ctrl+B",
            local!(
                language,
                "手前で待っているshellコマンドを背景で継続（/background）",
                "Continue the foreground shell command in the background (/background)"
            ),
        );
        page.entry(
            "/cancel-wait",
            local!(
                language,
                "待機の観測だけをやめる。待機対象の処理は続く",
                "Stop observing the wait only; the target work continues"
            ),
        );
        page.note(local!(
            language,
            "Ctrl+Cは処理の中断です。待機の観測をやめる操作とは異なります。",
            "Ctrl+C interrupts work; it is different from stopping wait observation."
        ));

        page.section(local!(
            language,
            "モデル・作業フォルダー",
            "Model and working folder"
        ));
        page.entry(
            "/models",
            local!(
                language,
                "モデル一覧を開き、選んで変更する",
                "Open the model list and select a model"
            ),
        );
        page.entry(
            "/model",
            local!(
                language,
                "現在の接続・モデル・推論強度を確認する",
                "Inspect the current connection, model, and reasoning effort"
            ),
        );
        page.entry(
            local!(
                language,
                "/model 接続名 モデル名",
                "/model CONNECTION MODEL"
            ),
            local!(
                language,
                "接続とモデルを名前で指定して変更する",
                "Change connection and model by name"
            ),
        );
        page.entry(
            local!(language, "/effort 値", "/effort VALUE"),
            local!(
                language,
                "推論強度を変更。指定解除は /effort none",
                "Change reasoning effort; /effort none clears it"
            ),
        );
        page.entry(
            local!(language, "/agents [パス]", "/agents [PATH]"),
            local!(
                language,
                "指示ファイル参照を確認／変更する",
                "Inspect or change the instruction-file reference"
            ),
        );
        page.entry(
            "/cwd",
            local!(
                language,
                "現在の作業フォルダーを確認する",
                "Inspect the current working folder"
            ),
        );
        page.entry(
            local!(language, "/cwd パス", "/cwd PATH"),
            local!(
                language,
                "作業フォルダーを変更する",
                "Change the working folder"
            ),
        );

        page.section(local!(
            language,
            "添付・貼付け・コピー",
            "Attachments, paste, and copy"
        ));
        page.entry(
            local!(language, "/attach パス", "/attach PATH"),
            local!(language, "ファイルを添付する", "Attach a file"),
        );
        page.entry(
            "/attachments",
            local!(
                language,
                "添付の一覧・詳細を確認する",
                "Inspect the attachment list and details"
            ),
        );
        page.entry(
            local!(language, "/detach 添付ID", "/detach ATTACHMENT_ID"),
            local!(
                language,
                "指定した添付を外す",
                "Remove the specified attachment"
            ),
        );
        page.entry(
            "/reload-attachments",
            local!(
                language,
                "保存済みの添付を再読込する（モデルへは送信しない）",
                "Reload saved attachments without sending them to the model"
            ),
        );
        page.entry(
            "/image / /paste-image",
            local!(
                language,
                "クリップボードの画像を添付する",
                "Attach a clipboard image"
            ),
        );
        page.entry(
            "F3 / F4 / F5",
            local!(
                language,
                "最新の長文貼付けを確認 / 編集 / 削除する",
                "Inspect, edit, or remove the latest long paste"
            ),
        );
        page.entry(
            "/paste ID show",
            local!(
                language,
                "指定した貼付けを確認。編集はedit、削除はremove",
                "Inspect the specified paste; use edit to change it and remove to delete it"
            ),
        );
        page.entry(
            "/copy",
            local!(
                language,
                "現在の項目の原文をコピーする",
                "Copy the original of the current item"
            ),
        );
        page.entry(
            local!(
                language,
                "/copy 項目ID コード番号",
                "/copy ITEM_ID CODE_NUMBER"
            ),
            local!(
                language,
                "指定したコードをコピーする（番号は0始まり）",
                "Copy the specified code block (numbers start at 0)"
            ),
        );
        page.entry(
            "F2",
            local!(
                language,
                "端末の範囲選択・コピーへ切り替える（/select）",
                "Switch to terminal selection and copy (/select)"
            ),
        );
        page.note(local!(
            language,
            "長文の折りたたみ表示も、送信時は全文を送ります。",
            "Collapsed long pastes are sent in full."
        ));
        page.note(local!(
            language,
            "貼付けだけでは送信しません。貼付けた / から始まる文も本文として扱います。",
            "Pasting does not send. Pasted text beginning with / remains message text."
        ));

        page.section(local!(language, "会話の行の印", "Conversation row marks"));
        for kind in crate::presentation::rows::RowKind::ALL {
            let (mark, _, _) = kind.spec();
            page.entry(mark, row_label(kind, language));
        }
        page.note(local!(language, "背景は並行して続く shell です。経過は保存された開始時刻が基準です。通知を選んで Enter で元の行・子の会話へ移れます。", "Background means a shell continuing concurrently. Elapsed time uses the saved start time. Select a notice and press Enter to open its original row or child conversation."));
        page.note(
            local!(language, "種類の境目は空行で分け、続く tool は詰めて表示します。空行は選択対象ではありません。", "Blank lines separate kinds; consecutive tool rows stay together. Blank lines are not selectable."),
        );

        page.section(local!(
            language,
            "履歴の整理・検索の管理",
            "History and search management"
        ));
        page.entry(
            local!(language, "/fork [項目ID]", "/fork [ITEM_ID]"),
            local!(
                language,
                "指定位置から会話を分岐。省略時は閲覧位置を使う",
                "Fork the conversation at the specified position; defaults to the reading position"
            ),
        );
        page.entry(
            local!(language, "/edit [依頼の項目ID]", "/edit [REQUEST_ITEM_ID]"),
            local!(
                language,
                "以前の依頼を編集し、送信時に別の会話へ分岐する",
                "Edit a previous request and fork into a new conversation when sent"
            ),
        );
        page.entry(
            local!(language, "/branches [会話ID]", "/branches [THREAD_ID]"),
            local!(
                language,
                "分岐（fork・編集・巻き戻しで分かれた子会話）を木で表示。Enterで開く・Fで分岐・Pで原文を手放す。会話中の分岐点の行は履歴選択中に←→で見比べ、Enterで移る",
                "Show the branch tree (children made by fork, edit or rewind). Enter opens, F forks, P prunes. A branch point row in the conversation: with a history item selected, ←→ browse the alternatives and Enter opens one"
            ),
        );
        page.entry(
            local!(
                language,
                "/rewind [依頼の項目ID]",
                "/rewind [REQUEST_ITEM_ID]"
            ),
            local!(
                language,
                "同じ会話を以前の依頼の直前に戻す。実行前に消える範囲と戻らないものを確認する。切り取った部分は子会話に残る（実行中は不可。シェルの副作用は戻らない）",
                "Move this conversation back to just before an earlier request; confirms the removed range and what is not undone first. The removed part stays as a child conversation (not while running; shell side effects are not undone)"
            ),
        );
        page.entry(
            &crate::text_width::glyphs::formatted!(
                "{} → {}",
                "{} > {}",
                Action::History.binding(language, send_key, newline_keys),
                Action::Rewind.binding(language, send_key, newline_keys)
            ),
            local!(
                language,
                "選んだ依頼の手前まで戻す（/rewindと同じ。確認してから実行）",
                "Rewind to just before the selected request (same as /rewind; confirms first)"
            ),
        );
        page.entry(
            &Action::Undo.binding(language, send_key, newline_keys),
            local!(
                language,
                "戻した直後に押すと、切り取った枝の会話を開いて元に戻す",
                "Right after a rewind, opens the removed branch conversation to undo it"
            ),
        );
        page.entry(
            "/compact-max",
            local!(
                language,
                "APIなしで保護外を最大縮小（再試行は別操作）",
                "Shrink unprotected history without an API call; retry is separate"
            ),
        );
        page.entry(
            "/compact",
            local!(
                language,
                "会話の要約・圧縮を依頼する",
                "Request conversation summary and compaction"
            ),
        );
        page.entry(
            local!(language, "/restore（引数なし）", "/restore (no arguments)"),
            local!(
                language,
                "現在の会話で、縮小した入力範囲を元に戻す。後から付いた履歴も残す",
                "Restore compacted input in the current conversation while retaining later history"
            ),
        );
        page.entry(
            local!(language, "/reasoning [項目ID]", "/reasoning [ITEM_ID]"),
            local!(
                language,
                "モデルから返された推論テキストの表示を切り替える",
                "Toggle model-returned reasoning text"
            ),
        );
        page.entry(
            local!(language, "/restore 番号", "/restore NUMBER"),
            local!(
                language,
                "失敗時の下書きを復元する。番号は状態表示を参照",
                "Restore a failed-send draft; see status for its number"
            ),
        );
        page.entry(
            "/index status",
            local!(
                language,
                "検索索引の進み具合を確認する",
                "Inspect search indexing progress"
            ),
        );
        page.entry(
            "/index thread",
            local!(
                language,
                "現在の会話を索引管理の対象にする",
                "Manage indexing for the current conversation"
            ),
        );
        page.entry(
            "/index all",
            local!(
                language,
                "全会話を索引管理の対象にする",
                "Manage indexing for all conversations"
            ),
        );
        page.entry(
            crate::text_width::glyphs::select("/index threads ID…", "/index threads ID."),
            local!(
                language,
                "指定した会話を索引管理の対象にする",
                "Manage indexing for the specified conversation"
            ),
        );
        page.entry(
            local!(
                language,
                "/index space ID [対象]",
                "/index space ID [TARGET]"
            ),
            local!(
                language,
                "指定した埋め込み空間の索引を管理する",
                "Manage indexing in the specified embedding space"
            ),
        );
        page.note(local!(
            language,
            "索引の更新は対象・費用を確認してから実施します。",
            "Review target and cost before updating the index."
        ));
        page.note(local!(
            language,
            "⌕ 索引停止中は /index を開き、T で再試行します。",
            "When ⌕ shows an index pause, open /index and press T to retry."
        ));
        page.note(local!(
            language,
            "取りこぼしの復旧には preview と backfill を使います。",
            "Use preview and backfill to recover missed conversations."
        ));

        page.section(local!(
            language,
            "詳しいガイドを読む",
            "Read detailed guides"
        ));
        page.note(local!(
            language,
            "次のコマンドは端末のshellで使います。会話入力欄の / コマンドとは別です。",
            "Run these commands in a terminal shell, not in the conversation input."
        ));
        page.entry(
            "shellboy docs get --id shellboy/tui",
            local!(
                language,
                "画面操作の詳しい説明を読む",
                "Read detailed screen-operation documentation"
            ),
        );
        page.entry(
            "shellboy docs list",
            local!(language, "ほかのガイドを探す", "Find other guides"),
        );
        page.note(local!(
            language,
            "[ ] は省略可能な引数です。項目ID・パスなどは実際の値に置き換えます。",
            "[ ] denotes optional arguments. Replace item IDs and paths with actual values."
        ));

        page.section(local!(
            language,
            "参考：メモリに保持するデータの設定",
            "Reference: retained in-memory data settings"
        ));
        let [
            body_bytes,
            layout_bytes,
            history_bytes,
            attachment_base64_bytes,
        ] = cache_bytes;
        for (label, bytes) in [
            (
                local!(language, "本文・表示情報", "Bodies and display information"),
                body_bytes,
            ),
            (
                local!(language, "画面レイアウト", "Screen layout"),
                layout_bytes,
            ),
            (
                local!(language, "モデル送信用の履歴", "History for model requests"),
                history_bytes,
            ),
            (
                local!(
                    language,
                    "添付の送信用データ",
                    "Attachment data for sending"
                ),
                attachment_base64_bytes,
            ),
        ] {
            page.entry(label, &format!("{bytes} bytes"));
        }
        let total = u128::from(body_bytes)
            + u128::from(layout_bytes)
            + u128::from(history_bytes)
            + u128::from(attachment_base64_bytes);
        page.entry(local!(language, "合計", "Total"), &format!("{total} bytes"));
        page.note(local!(
            language,
            "保持量の設定です。処理中の作業領域などを含むアプリ全体の使用量ではありません。",
            "These are retention settings, not total application memory including work in progress."
        ));
        page.section(&Message::TerminalWidthHeading.render(language));
        page.note(
            &Message::TerminalWidth {
                observed: crate::text_width::terminal_width_observation(),
            }
            .render(language),
        );
        page.section(local!(language, "DB worker の状態", "DB worker status"));
        page.entry(
            "DB <operation> <elapsed>",
            local!(
                language,
                "処理が1秒を超える間だけ右端に表示。進捗なしは DB! <操作> 進捗なし。",
                "Shown at the right edge only while work exceeds one second; no progress is marked DB! <operation> no progress."
            ),
        );
        Self {
            title: local!(language, "ヘルプ", "Help"),
            context: crate::text_width::glyphs::localized!(
                language,
                "操作するときはEscで会話へ戻る · / でコマンド候補を表示",
                "操作するときはEscで会話へ戻る | / でコマンド候補を表示",
                "Esc returns to the conversation · / shows commands",
                "Esc returns to the conversation | / shows commands"
            ),
            content: Content::Guide(page.rows),
        }
    }
    pub fn lines(&self, width: u16) -> std::borrow::Cow<'_, [Line<'static>]> {
        use crate::text_width::UnicodeWidthStr;
        match &self.content {
            Content::Fixed(lines) => std::borrow::Cow::Borrowed(lines),
            Content::Guide(rows) => {
                let column = rows
                    .iter()
                    .filter_map(|row| match row {
                        Row::Entry(key, _) => Some(key.width()),
                        _ => None,
                    })
                    .max()
                    .unwrap_or(0)
                    .min(usize::from(width) / 5);
                std::borrow::Cow::Owned(
                    rows.iter()
                        .flat_map(|row| {
                            let key_style = Style::default()
                                .fg(theme::EMPHASIS)
                                .add_modifier(Modifier::BOLD);
                            match row {
                                Row::Blank => vec![Line::default()],
                                Row::Section(title) => vec![Line::from(Span::styled(
                                    title.clone(),
                                    Style::default()
                                        .fg(theme::SECTION_HEADING)
                                        .add_modifier(Modifier::BOLD),
                                ))],
                                Row::Entry(key, description) => {
                                    let columns = width >= 46;
                                    let description_indent = if columns { column + 4 } else { 2 };
                                    if columns && key.width() <= column {
                                        vec![Line::from(vec![
                                            Span::styled(
                                                format!(
                                                    "  {key}{}",
                                                    " ".repeat(column + 2 - key.width())
                                                ),
                                                key_style,
                                            ),
                                            Span::styled(
                                                description.clone(),
                                                Style::default().fg(theme::TEXT),
                                            ),
                                        ])]
                                    } else {
                                        vec![
                                            Line::from(Span::styled(format!("  {key}"), key_style)),
                                            Line::from(format!(
                                                "{}{description}",
                                                " ".repeat(description_indent)
                                            )),
                                        ]
                                    }
                                }
                                Row::Note(text, language) => vec![Line::from(format!(
                                    "  {}{text}",
                                    match language {
                                        UiLanguage::En => "Note: ",
                                        UiLanguage::Ja => "補足: ",
                                    }
                                ))],
                            }
                        })
                        .collect(),
                )
            }
        }
    }
}
pub fn footer(language: UiLanguage) -> &'static str {
    crate::text_width::glyphs::localized!(
        language,
        "Esc / Enter / F1 戻る · ↑↓ / PgUp / PgDn 閲覧",
        "Esc / Enter / F1 戻る | ^v / PgUp / PgDn 閲覧",
        "Esc / Enter / F1 Back · ↑↓ / PgUp / PgDn Scroll",
        "Esc / Enter / F1 Back | ^v / PgUp / PgDn Scroll"
    )
}
fn row_label(kind: crate::presentation::rows::RowKind, language: UiLanguage) -> &'static str {
    use crate::presentation::rows::RowKind::*;
    if language == UiLanguage::Ja {
        return kind.spec().1;
    }
    match kind {
        Human => "User",
        External => "External",
        Parent => "Parent",
        SelfModel => "Self",
        OtherModel => "Model",
        Revisit => "Revisit",
        Assistant => "Answer",
        ToolCall => "Tool call",
        Running => "Running",
        Unknown => "Unknown",
        Success => "Completed",
        Failure => "Failed",
        Cancelled => "Cancelled / not started",
        Notice => "Notice",
        Summary => "Summary",
        Spill => "Spilled",
        LiveWork => "Live work",
    }
}

impl Guide {
    fn section(&mut self, title: &str) {
        if !self.rows.is_empty() {
            self.rows.push(Row::Blank);
        }
        self.rows.push(Row::Section(title.to_owned()));
    }
    fn entry(&mut self, key: &str, description: &str) {
        self.rows
            .push(Row::Entry(key.to_owned(), description.to_owned()));
    }
    fn note(&mut self, text: &str) {
        self.rows.push(Row::Note(text.to_owned(), self.language));
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guide_columns_align_and_narrow_layout_keeps_notes_distinct() {
        let page = Page {
            title: "fixture",
            context: "fixture",
            content: Content::Guide(vec![
                Row::Entry("F1".into(), "操作ガイド".into()),
                Row::Entry("Ctrl+Q".into(), "保存して終了".into()),
                Row::Note("補足の情報".into(), UiLanguage::Ja),
            ]),
        };
        let wide = page.lines(80);
        let offsets = wide[..2]
            .iter()
            .map(|line| line.spans[0].width())
            .collect::<Vec<_>>();
        assert_eq!(offsets[0], offsets[1], "description columns must align");
        let narrow = page.lines(16);
        assert_eq!(
            narrow.len(),
            5,
            "narrow keys and explanations use separate rows"
        );
        assert!(
            narrow[4]
                .spans
                .iter()
                .any(|span| span.content.contains("補足:")),
            "notes are not keyboard bindings"
        );
    }
}

pub const HELP: &str = "操作するときはEscで会話へ戻る | / でコマンド候補を表示";
pub const HELP_EN: &str = "Press Esc to return to the conversation | / lists commands";

pub fn help_for(language: UiLanguage) -> &'static str {
    match language {
        UiLanguage::Ja => HELP,
        UiLanguage::En => HELP_EN,
    }
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod help_copy_tests {
    use shellboy_protocol::startup::UiLanguage;

    #[test]
    fn global_help_copy_follows_language() {
        assert!(super::help_for(UiLanguage::Ja).contains("会話へ戻る"));
        let english = super::help_for(UiLanguage::En);
        assert!(english.contains("conversation") && english.is_ascii());
    }
}
