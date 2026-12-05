use gpui_kit::{
    Context,
    component::input::{EditorState, Position, RopeExt},
    point, px,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct CursorPosition {
    position: Position,
    scroll_x: f32,
    scroll_y: f64,
}

impl CursorPosition {
    pub fn same_position(self, other: Self) -> bool {
        self.position == other.position
    }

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{archive::SavedLocation, state_db::StateDb};

    #[test]
    fn cursor_history_evicts_the_least_recently_used_and_persists_positions() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join(crate::state_db::FILENAME);
        let position = CursorPosition {
            position: Position::new(3, 7),
            scroll_x: -12.,
            scroll_y: -35.,
        };
        let key = |index: usize| SavedLocation::Local(index.to_string().into());
        let mut db = StateDb::open(&path).unwrap();
        for index in 0..256 {
            db.remember_cursor(key(index), position).unwrap();
        }
        assert!(db.restore_cursor(&key(0)).unwrap() == Some(position));
        db.remember_cursor(key(256), position).unwrap();
        drop(db);

        let db = StateDb::open(&path).unwrap();
        assert!(db.restore_cursor(&key(0)).unwrap() == Some(position));
        assert!(db.restore_cursor(&key(1)).unwrap().is_none());
    }
}
