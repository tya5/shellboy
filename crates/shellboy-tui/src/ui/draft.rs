//! Local attachment chips and canonical input order. No filesystem/DB work.
use crossterm::event::KeyCode;
use shellboy_protocol::draft::{DraftSnapshot, PasteFold, UiAttachment};
use unicode_segmentation::UnicodeSegmentation;

pub use shellboy_protocol::draft::MARKER;
pub trait DraftEditing {
    fn insert_text(&mut self, text: &str, pasted: bool, fold_id: Option<u64>);
    fn delete_at_cursor(&mut self, backwards: bool);
    fn move_cursor(&mut self, key: KeyCode);
    fn snap_cursor(&mut self, forward: bool);
    fn clear_text(&mut self);
    fn adjust_attachments(&mut self, start: usize, end: usize, added: usize);
    fn insert_attachment(&mut self, attachment: UiAttachment, position: usize);
    fn remove_attachment(&mut self, id: &str);
}
impl DraftEditing for DraftSnapshot {
    fn insert_text(&mut self, text: &str, pasted: bool, fold_id: Option<u64>) {
        self.snap_cursor(true);
        let start = self.cursor;
        adjust_folds(&mut self.folds, start, start, text.len());
        self.adjust_attachments(start, start, text.len());
        if pasted {
            self.typed_prefix = self.typed_prefix.min(start);
        } else if start <= self.typed_prefix {
            self.typed_prefix += text.len();
        }
        self.text.insert_str(start, text);
        self.cursor += text.len();
        if let Some(id) = fold_id {
            self.folds.push(PasteFold {
                id,
                start,
                end: start + text.len(),
                expanded: false,
            });
            self.folds.sort_by_key(|f| f.start);
        }
        self.literal_paste |= pasted;
        if !self.text.starts_with('/') {
            self.typed_prefix = 0;
        }
    }
    fn delete_at_cursor(&mut self, backwards: bool) {
        let (mut start, mut end) = if backwards {
            (prev_grapheme(&self.text, self.cursor), self.cursor)
        } else {
            (self.cursor, next_grapheme(&self.text, self.cursor))
        };
        for fold in self.folds.iter().filter(|fold| !fold.expanded) {
            if start < fold.end && end > fold.start {
                start = start.min(fold.start);
                end = end.max(fold.end);
            }
        }
        if start != end {
            adjust_folds(&mut self.folds, start, end, 0);
            self.adjust_attachments(start, end, 0);
            self.typed_prefix = if end <= self.typed_prefix {
                self.typed_prefix - (end - start)
            } else {
                self.typed_prefix.min(start)
            };
            self.text.replace_range(start..end, "");
            self.cursor = start;
            if !self.text.starts_with('/') {
                self.typed_prefix = 0;
            }
        }
    }
    fn move_cursor(&mut self, key: KeyCode) {
        match key {
            KeyCode::Left => self.cursor = prev_grapheme(&self.text, self.cursor),
            KeyCode::Right => self.cursor = next_grapheme(&self.text, self.cursor),
            KeyCode::Home => {
                self.cursor = self.text[..self.cursor].rfind('\n').map_or(0, |p| p + 1)
            }
            KeyCode::End => {
                self.cursor += self.text[self.cursor..]
                    .find('\n')
                    .unwrap_or(self.text.len() - self.cursor)
            }
            KeyCode::Up => move_vertical(self, false),
            KeyCode::Down => move_vertical(self, true),
            _ => return,
        }
        self.snap_cursor(matches!(key, KeyCode::Right | KeyCode::End | KeyCode::Down));
    }
    fn snap_cursor(&mut self, forward: bool) {
        if let Some(fold) = self
            .folds
            .iter()
            .find(|fold| !fold.expanded && fold.start < self.cursor && self.cursor < fold.end)
        {
            self.cursor = if forward { fold.end } else { fold.start };
        }
    }

    fn clear_text(&mut self) {
        self.attachments
            .sort_by_key(|a| a.position.unwrap_or(self.text.len()));
        self.text.clear();
        self.typed_prefix = 0;
        for attachment in &mut self.attachments {
            if attachment.position.is_some() {
                attachment.position = Some(self.text.len());
                self.text.push_str(MARKER);
            }
        }
        self.cursor = self.text.len();
        self.folds.clear();
    }
    fn adjust_attachments(&mut self, start: usize, end: usize, added: usize) {
        self.attachments.retain_mut(|attachment| {
            let Some(position) = attachment.position.as_mut() else {
                return true;
            };
            if *position >= end {
                *position = *position + added - (end - start);
                true
            } else {
                *position < start
            }
        });
    }
    fn insert_attachment(&mut self, mut attachment: UiAttachment, position: usize) {
        adjust_folds(&mut self.folds, position, position, MARKER.len());
        self.adjust_attachments(position, position, MARKER.len());
        self.typed_prefix = self.typed_prefix.min(position);
        self.text.insert_str(position, MARKER);
        if self.cursor >= position {
            self.cursor += MARKER.len();
        }
        attachment.position = Some(position);
        self.attachments.push(attachment);
    }
    fn remove_attachment(&mut self, id: &str) {
        let position = self
            .attachments
            .iter()
            .find(|a| a.id == id)
            .and_then(|a| a.position);
        if let Some(position) = position {
            let end = position + MARKER.len();
            adjust_folds(&mut self.folds, position, end, 0);
            self.adjust_attachments(position, end, 0);
            self.typed_prefix = self.typed_prefix.min(position);
            self.text.replace_range(position..end, "");
            if self.cursor > position {
                self.cursor = self.cursor.saturating_sub(MARKER.len()).max(position);
            }
        } else {
            self.attachments.retain(|a| a.id != id);
        }
    }
}

pub fn adjust_folds(folds: &mut Vec<PasteFold>, start: usize, end: usize, added: usize) {
    folds.retain_mut(|fold| {
        if end <= fold.start {
            fold.start = fold.start + added - (end - start);
            fold.end = fold.end + added - (end - start);
            true
        } else {
            fold.end <= start
        }
    });
}
pub fn prev_grapheme(text: &str, cursor: usize) -> usize {
    text[..cursor]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(i, _)| i)
}
fn next_grapheme(text: &str, cursor: usize) -> usize {
    text[cursor..]
        .grapheme_indices(true)
        .nth(1)
        .map_or(text.len(), |(i, _)| cursor + i)
}
fn move_vertical(draft: &mut DraftSnapshot, down: bool) {
    let start = draft.text[..draft.cursor].rfind('\n').map_or(0, |i| i + 1);
    let column = draft.text[start..draft.cursor].graphemes(true).count();
    let target = if down {
        draft.text[draft.cursor..]
            .find('\n')
            .map(|i| draft.cursor + i + 1)
    } else {
        start
            .checked_sub(1)
            .map(|end| draft.text[..end].rfind('\n').map_or(0, |i| i + 1))
    };
    if let Some(target) = target {
        let line = draft.text[target..].split('\n').next().unwrap_or("");
        draft.cursor = target
            + line
                .grapheme_indices(true)
                .nth(column)
                .map_or(line.len(), |(i, _)| i);
    }
}
