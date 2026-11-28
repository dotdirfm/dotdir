use crate::{archive::SavedLocation, model::save_json};
use gpui_kit::{
    Context,
    component::input::{EditorState, Position, RopeExt},
    point, px,
};
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, path::Path};

const CAPACITY: usize = 256;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct CursorPosition {
    position: Position,
    scroll_x: f32,
    scroll_y: f64,
}

impl CursorPosition {
    pub fn capture(editor: &EditorState) -> Self {
        Self {
            position: editor.cursor_position(),
            scroll_x: editor.scroll_offset().x.into(),
            scroll_y: editor.scroll_y_f64(),
        }
    }

    pub fn restore(self, editor: &mut EditorState, cx: &mut Context<EditorState>) {
        let offset = editor.text().position_to_offset(&self.position);
        editor.set_selected_range(offset..offset, cx);
        self.restore_scroll(editor, cx);
    }

    pub fn restore_scroll(self, editor: &mut EditorState, cx: &mut Context<EditorState>) {
        editor.set_scroll_offset(point(px(self.scroll_x), px(0.)), cx);
        editor.set_scroll_y_f64(self.scroll_y, cx);
    }
}

#[derive(Default)]
pub(crate) struct CursorHistory {
    recent: VecDeque<(SavedLocation, CursorPosition)>,
    changed: bool,
}

impl CursorHistory {
    pub fn load(path: &Path) -> Self {
        let mut recent: VecDeque<_> = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        recent.truncate(CAPACITY);
        Self {
            recent,
            changed: false,
        }
    }

    pub fn get(&mut self, path: &SavedLocation) -> Option<CursorPosition> {
        let index = self.recent.iter().position(|(key, _)| key == path)?;
        let position = self.recent[index].1;
        if index != 0 {
            let entry = self.recent.remove(index).unwrap();
            self.recent.push_front(entry);
            self.changed = true;
        }
        Some(position)
    }

    pub fn record(&mut self, path: SavedLocation, position: CursorPosition) {
        if let Some(index) = self.recent.iter().position(|(key, _)| *key == path) {
            if self.recent[index].1 == position {
                return;
            }
            self.recent.remove(index);
        }
        self.recent.push_front((path, position));
        self.recent.truncate(CAPACITY);
        self.changed = true;
    }

    pub fn save(&mut self, path: &Path) -> anyhow::Result<()> {
        if self.changed {
            save_json(path, &self.recent)?;
            self.changed = false;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_history_evicts_the_least_recently_used_and_persists_positions() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("cursors.json");
        let position = CursorPosition {
            position: Position::new(3, 7),
            scroll_x: -12.,
            scroll_y: -35.,
        };
        let key = |index: usize| SavedLocation::Local(index.to_string().into());
        let mut history = CursorHistory::default();
        for index in 0..CAPACITY {
            history.record(key(index), position);
        }
        assert!(history.get(&key(0)) == Some(position));
        history.record(key(CAPACITY), position);
        history.save(&path).unwrap();

        let mut history = CursorHistory::load(&path);
        assert_eq!(history.recent.len(), CAPACITY);
        assert!(history.get(&key(0)) == Some(position));
        assert!(history.get(&key(1)).is_none());
    }
}
