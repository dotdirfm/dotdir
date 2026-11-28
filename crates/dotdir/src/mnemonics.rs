use crate::app::DotDir;
use gpui_kit::*;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};

pub(crate) type Activate = Rc<dyn Fn(&mut DotDir, &mut Window, &mut Context<DotDir>)>;

#[derive(IntoElement)]
struct Label {
    text: SharedString,
    underline: Rc<Cell<Option<(usize, char)>>>,
}

impl RenderOnce for Label {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let text = StyledText::new(self.text);
        if !window.modifiers().alt {
            return text;
        }
        let style = HighlightStyle {
            underline: Some(UnderlineStyle {
                thickness: px(1.),
                ..Default::default()
            }),
            ..Default::default()
        };
        text.with_highlights(
            self.underline
                .get()
                .map(|(i, c)| (i..i + c.len_utf8(), style)),
        )
    }
}

struct Entry {
    text: SharedString,
    underline: Rc<Cell<Option<(usize, char)>>>,
    activate: Option<Activate>,
}

// GPUI normally reports a Latin key equivalent on non-Latin layouts. Also
// canonicalize Russian labels (and backends that report the Russian key itself).
fn key_position(c: char, layouts: &HashMap<char, char>) -> char {
    const RU: &str = "ёйцукенгшщзхъфывапролджэячсмитьбю";
    const US: &[u8] = b"`qwertyuiop[]asdfghjkl;'zxcvbnm,.";
    let c = c.to_lowercase().next().unwrap_or(c);
    layouts
        .get(&c)
        .copied()
        .unwrap_or_else(|| RU.chars().position(|r| r == c).map_or(c, |i| US[i] as char))
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn layout_positions() -> HashMap<char, char> {
    type Positions = HashMap<char, char>;
    unsafe extern "C" {
        fn dotdir_keyboard_layout_keys(
            record: extern "C" fn(*mut std::ffi::c_void, u32, u8),
            positions: *mut std::ffi::c_void,
        );
    }
    extern "C" fn record(context: *mut std::ffi::c_void, scalar: u32, ascii: u8) {
        let positions = unsafe { &mut *context.cast::<Positions>() };
        if let Some(c) = char::from_u32(scalar).filter(|c| c.is_alphabetic()) {
            positions
                .entry(c.to_lowercase().next().unwrap_or(c))
                .or_insert(char::from(ascii));
        }
    }
    let mut positions = Positions::new();
    // The native enumerator only invokes the callback synchronously on this thread.
    unsafe { dotdir_keyboard_layout_keys(record, std::ptr::from_mut(&mut positions).cast()) };
    positions
}

#[derive(Default)]
pub(crate) struct DialogMnemonics {
    collecting: Cell<bool>,
    entries: RefCell<Vec<Entry>>,
    layout_keys: RefCell<HashMap<char, char>>,
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    layout_id: RefCell<Option<String>>,
}

impl DialogMnemonics {
    pub fn begin(&self, active: bool, _layout_id: &str) {
        self.entries.borrow_mut().clear();
        self.collecting.set(active);
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        if !active {
            self.layout_id.borrow_mut().take();
        } else if self.layout_id.borrow().as_deref() != Some(_layout_id) {
            *self.layout_keys.borrow_mut() = layout_positions();
            *self.layout_id.borrow_mut() = Some(_layout_id.to_owned());
        }
    }

    pub fn reserve(&self, text: impl Into<SharedString>) {
        let text = text.into();
        let mut entries = self.entries.borrow_mut();
        if !entries.iter().any(|entry| entry.text == text) {
            entries.push(Entry {
                text,
                underline: Default::default(),
                activate: None,
            });
        }
    }

    pub fn label(&self, text: SharedString, activate: Activate) -> AnyElement {
        if !self.collecting.get() {
            return text.into_any_element();
        }
        let mut entries = self.entries.borrow_mut();
        let underline = if let Some(entry) = entries
            .iter_mut()
            .find(|entry| entry.text == text && entry.activate.is_none())
        {
            entry.activate = Some(activate);
            entry.underline.clone()
        } else {
            let underline = Rc::new(Cell::new(None));
            entries.push(Entry {
                text: text.clone(),
                underline: underline.clone(),
                activate: Some(activate),
            });
            underline
        };
        Label { text, underline }.into_any_element()
    }

    pub fn finish(&self) {
        self.collecting.set(false);
        let mut entries = self.entries.borrow_mut();
        entries.sort_by_key(|e| e.text.chars().count());
        let mut used = HashSet::new();
        let layouts = self.layout_keys.borrow();
        for entry in entries.iter() {
            let letter = entry
                .text
                .char_indices()
                .find(|(_, c)| c.is_alphabetic() && used.insert(key_position(*c, &layouts)));
            entry.underline.set(letter);
        }
    }

    pub fn action(&self, key: &Keystroke) -> Option<Activate> {
        if key.modifiers != Modifiers::alt() {
            return None;
        }
        let mut chars = key.key.chars();
        let layouts = self.layout_keys.borrow();
        let c = key_position(chars.next()?, &layouts);
        if chars.next().is_some() {
            return None;
        }
        self.entries
            .borrow()
            .iter()
            .find(|e| {
                e.underline
                    .get()
                    .is_some_and(|(_, label)| key_position(label, &layouts) == c)
            })?
            .activate
            .clone()
    }
}

impl DotDir {
    pub(crate) fn activate_dialog_label(
        &mut self,
        action: &Activate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.transfer_dropdown_open = None;
        action(self, window, cx);
        if !self.shutting_down {
            window.refresh();
        }
    }

    pub(crate) fn field_label(
        &self,
        control: ElementId,
        label: impl Into<SharedString>,
        action: Activate,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id((control, "label"))
            .cursor_pointer()
            .child(self.mnemonics.label(label.into(), action.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.activate_dialog_label(&action, window, cx);
            }))
    }

    pub(crate) fn input_label(
        &self,
        label: impl Into<SharedString>,
        input: &Entity<component::input::InputState>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let input = input.clone();
        self.field_label(
            ElementId::View(input.entity_id()),
            label,
            Rc::new(move |_, window, cx| input.update(cx, |input, cx| input.focus(window, cx))),
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Activate, DialogMnemonics, Keystroke, Rc};

    #[test]
    fn shortest_first_with_stable_ties_and_hidden_controls() {
        let bindings = DialogMnemonics::default();
        bindings.collecting.set(true);
        bindings.reserve("Save"); // This field is currently hidden.
        let noop: Activate = Rc::new(|_, _, _| {});
        for label in ["Save as", "Send", "Skip", "SS", "sss", "123"] {
            let _ = bindings.label(label.into(), noop.clone());
        }
        bindings.finish();
        let assignments = bindings
            .entries
            .borrow()
            .iter()
            .map(|e| (e.text.to_string(), e.underline.get().map(|(_, c)| c)))
            .collect::<Vec<_>>();
        assert_eq!(
            assignments,
            [
                ("SS", Some('S')),
                ("sss", None),
                ("123", None),
                ("Save", Some('a')),
                ("Send", Some('e')),
                ("Skip", Some('k')),
                ("Save as", Some('v'))
            ]
            .map(|(s, c)| (s.to_string(), c))
        );
        assert!(
            bindings
                .action(&Keystroke::parse("alt-a").unwrap())
                .is_none()
        );
        assert!(
            bindings
                .action(&Keystroke::parse("alt-e").unwrap())
                .is_some()
        );
        assert!(bindings.action(&Keystroke::parse("e").unwrap()).is_none());
    }

    #[test]
    fn localized_labels_share_key_positions_without_collisions() {
        let bindings = DialogMnemonics::default();
        bindings.collecting.set(true);
        let print: Activate = Rc::new(|_, _, _| {});
        let localized: Activate = Rc::new(|_, _, _| {});
        let _ = bindings.label("Print".into(), print.clone());
        let _ = bindings.label("Печать".into(), localized.clone());
        let _ = bindings.label("Загрузка".into(), Rc::new(|_, _, _| {}));
        bindings.finish();
        let entries = bindings.entries.borrow();
        assert_eq!(entries[0].underline.get(), Some((0, 'P')));
        assert_eq!(entries[1].underline.get(), Some((0, 'П')));
        // З is on the occupied P key. The next letter starts at byte 2.
        assert_eq!(entries[2].underline.get(), Some((2, 'а')));
        for (latin, russian, expected) in [("alt-p", "alt-з", print), ("alt-g", "alt-п", localized)]
        {
            let action = |s| bindings.action(&Keystroke::parse(s).unwrap()).unwrap();
            assert!(Rc::ptr_eq(&action(latin), &expected));
            assert!(Rc::ptr_eq(&action(russian), &expected));
        }
    }
}
