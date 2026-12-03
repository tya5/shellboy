use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

pub fn key_matches(binding: &str, key: KeyEvent) -> bool {
    let mut parts: Vec<_> = binding.split('+').collect();
    let name = parts.pop().unwrap_or("");
    let mut modifiers = KeyModifiers::NONE;
    for part in parts {
        modifiers |= match part.to_ascii_lowercase().as_str() {
            "ctrl" => KeyModifiers::CONTROL,
            "alt" => KeyModifiers::ALT,
            "shift" => KeyModifiers::SHIFT,
            _ => return false,
        };
    }
    let code = match name.to_ascii_lowercase().as_str() {
        "enter" => KeyCode::Enter,
        "tab" => KeyCode::Tab,
        "backtab" => KeyCode::BackTab,
        "backspace" => KeyCode::Backspace,
        "delete" => KeyCode::Delete,
        "insert" => KeyCode::Insert,
        "esc" | "escape" => KeyCode::Esc,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" => KeyCode::PageUp,
        "pagedown" => KeyCode::PageDown,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "space" => KeyCode::Char(' '),
        _ => {
            if let Some(number) = name.strip_prefix('F').and_then(|n| n.parse().ok()) {
                KeyCode::F(number)
            } else if name.chars().count() == 1 {
                KeyCode::Char(name.chars().next().unwrap().to_ascii_lowercase())
            } else {
                return false;
            }
        }
    };
    let actual = if let KeyCode::Char(ch) = key.code {
        KeyCode::Char(ch.to_ascii_lowercase())
    } else {
        key.code
    };
    actual == code && key.modifiers == modifiers
}

/// Fixed UI shortcuts yield to configured send and newline bindings.
pub fn unbound(key: KeyEvent, send: &str, newline: &[String]) -> bool {
    !key_matches(send, key) && !newline.iter().any(|binding| key_matches(binding, key))
}
