//! Exercise editor navigation, field retention, and projected list markers.
use super::*;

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
fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}
fn screen(operations: &Operations<TestHost<FixtureOperation>>) -> String {
    screen_at(operations, 120, 45)
}
fn screen_at(
    operations: &Operations<TestHost<FixtureOperation>>,
    width: u16,
    height: u16,
) -> String {
    let mut terminal =
        ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| operations.draw(frame, frame.area(), 0))
        .unwrap();
    // Continuation cells of a wide glyph are not independent characters.
    let mut text = String::new();
    for y in 0..height {
        let mut x = 0;
        while x < width {
            let symbol = terminal.backend().buffer()[(x, y)].symbol();
            text.push_str(symbol);
            x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
        }
        text.push('\n');
    }
    text
}
#[test]
fn action_cache_survives_paints_navigation_and_same_group_activity_changes() {
    let mut operations = Operations::<TestHost<FixtureOperation>>::new(context());
    let builds = operations.row_builds.get();
    for _ in 0..10 {
        let _ = screen(&operations);
        operations.key(key(KeyCode::Down));
        operations.key(key(KeyCode::Up));
    }
    assert_eq!(operations.row_builds.get(), builds);
    operations.refresh_activity(
        ActivityPhase::Idle,
        "different-run".into(),
        "different-turn".into(),
    );
    assert_eq!(operations.row_builds.get(), builds);
    operations.paste("index probe");
    assert_eq!(operations.rows(), [OpKind::IndexProbe]);
    assert_eq!(operations.row_builds.get(), builds + 1);
    let filtered = screen(&operations);
    assert!(!filtered.contains("その他の操作"));
    assert!(!filtered.contains("よく使う"));
    operations.key(key(KeyCode::Enter));
    assert_eq!(
        operations.form.as_ref().unwrap().operation,
        OpKind::IndexProbe
    );
}
#[test]
fn headers_never_become_actions_and_help_preserves_edits_and_references() {
    let mut operations = Operations::<TestHost<FixtureOperation>>::new(context());
    let actions = operations.rows().to_vec();
    let rendered = screen(&operations);
    assert!(rendered.contains("その他の操作"));
    operations.key(key(KeyCode::Home));
    for (index, expected) in actions.iter().enumerate() {
        assert_eq!(OpKind::ALL[operations.selected], *expected);
        if index == 0 || operations.section(actions[index - 1]) != operations.section(*expected) {
            let heading = match operations.section(*expected) {
                0 => "この会話で",
                1 => "よく使う",
                _ => "その他の操作",
            };
            assert!(
                screen(&operations).contains(heading),
                "group heading for {expected:?}"
            );
        }
        operations.key(key(KeyCode::Down));
    }
    operations.select(OpKind::RunGet);
    operations.paste("-edited");
    let before = operations
        .form
        .as_ref()
        .unwrap()
        .value("run")
        .unwrap()
        .to_owned();
    operations.key(key(KeyCode::F(1)));
    let help = screen(&operations);
    assert!(help.contains("CLIの入力項目"));
    assert!(help.contains("選択項目"));
    operations.key(key(KeyCode::End));
    let _ = screen_at(&operations, 70, 14);
    assert!(operations.form.as_ref().unwrap().help_scroll.get() > 0);
    operations.refresh_activity(ActivityPhase::Recovery, "new-run".into(), "new-turn".into());
    operations.key(key(KeyCode::Esc));
    assert_eq!(
        operations.form.as_ref().unwrap().value("run").unwrap(),
        before
    );
    assert!(!operations.form.as_ref().unwrap().help);
}

#[test]
fn list_discloses_saved_changes_and_runtime_control_before_opening_forms() {
    for (filter, expected, absent) in [
        ("thread set", "[saved]", "[runtime]"),
        ("run stop", "[runtime]", "[saved]"),
        ("run get", "", "[runtime]"),
    ] {
        let mut operations = Operations::<TestHost<FixtureOperation>>::new(context());
        operations.paste(filter);
        assert_eq!(operations.rows().len(), 1, "{filter}");
        let rendered = screen(&operations);
        let row = rendered
            .lines()
            .find(|line| {
                line.contains(
                    label_for::<TestHost<FixtureOperation>>(operations.rows()[0], UiLanguage::Ja)
                        .as_str(),
                )
            })
            .unwrap();
        assert!(row.contains(expected), "{filter}: {row}");
        assert!(!row.contains(absent), "{filter}: {row}");
        if filter == "run get" {
            assert!(!row.contains("[saved]"));
        }
        assert!(operations.form.is_none(), "markers precede any form");
    }
}
