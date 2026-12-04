//! Interactive listings keep identity separate from display text and sort order.
use crate::{
    app::{DotDir, TabContent},
    archive::Location,
    ui::text,
};
use gpui_kit::{prelude::FluentBuilder, *};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Process(dotdir_processes::Identity),
    File(Location),
}

#[derive(Clone)]
pub(crate) struct Cell {
    pub text: String,
    number: Option<u64>,
}
impl From<String> for Cell {
    fn from(text: String) -> Self {
        Self { text, number: None }
    }
}
impl Cell {
    pub fn number(n: u64, text: String) -> Self {
        Self {
            text,
            number: Some(n),
        }
    }
}
#[derive(Clone)]
pub(crate) struct Row {
    pub key: Key,
    pub folder: bool,
    pub cells: Vec<Cell>,
}
pub(crate) struct PanelAction {
    pub label: &'static str,
    pub run: fn(&mut DotDir, usize, &mut Window, &mut Context<DotDir>),
}
pub(crate) struct Provider {
    pub title: &'static str,
    pub columns: &'static [(&'static str, f32)],
    pub actions: &'static [PanelAction],
}
#[derive(Clone)]
pub(crate) struct Listing {
    pub provider: &'static Provider,
    pub path: String,
    pub rows: Vec<Row>,
    pub cursor: usize,
    pub marked: HashSet<Key>,
    sort: Option<(usize, bool)>,
    scroll: UniformListScrollHandle,
}
impl Listing {
    pub fn new(provider: &'static Provider, path: String, rows: Vec<Row>) -> Self {
        Self {
            provider,
            path,
            rows,
            cursor: 0,
            marked: HashSet::new(),
            sort: None,
            scroll: Default::default(),
        }
    }
    pub fn duplicate(&self) -> Self {
        Self {
            scroll: Default::default(),
            ..self.clone()
        }
    }
    pub fn refresh(&mut self, rows: Vec<Row>) {
        let key = self.rows.get(self.cursor).map(|r| r.key.clone());
        self.rows = rows;
        self.reorder(key.as_ref());
        if !self.marked.is_empty() {
            let present: HashSet<_> = self.rows.iter().map(|r| &r.key).collect();
            self.marked.retain(|k| present.contains(k));
        }
    }
    fn reorder(&mut self, key: Option<&Key>) {
        if let Some((i, desc)) = self.sort {
            self.rows.sort_by(|a, b| {
                let (a, b) = (&a.cells[i], &b.cells[i]);
                let order = a.number.cmp(&b.number).then_with(|| a.text.cmp(&b.text));
                if desc { order.reverse() } else { order }
            });
        }
        self.cursor = self
            .rows
            .iter()
            .position(|r| Some(&r.key) == key)
            .unwrap_or(self.cursor.min(self.rows.len().saturating_sub(1)));
    }
    fn sort_by(&mut self, i: usize) {
        let key = self.rows.get(self.cursor).map(|r| r.key.clone());
        self.sort = Some((i, self.sort == Some((i, false))));
        self.reorder(key.as_ref());
        self.reveal();
    }
    fn reveal(&self) {
        if !self.rows.is_empty() {
            self.scroll
                .scroll_to_item(self.cursor, ScrollStrategy::Nearest)
        }
    }
    pub(crate) fn find_prefix(&mut self, query: &str) {
        if let Some(i) = self.rows.iter().position(|r| {
            r.cells
                .first()
                .is_some_and(|c| c.text.to_lowercase().starts_with(query))
        }) {
            self.select(i, false, false)
        }
    }
    pub(crate) fn move_cursor(&mut self, id: &str) -> bool {
        let key = id.strip_prefix("mark-").unwrap_or(id);
        let last = self.rows.len().saturating_sub(1);
        let next = match key {
            "up" => self.cursor.saturating_sub(1),
            "down" => (self.cursor + 1).min(last),
            "first" => 0,
            "last" => last,
            "page-up" => self.cursor.saturating_sub(10),
            "page-down" => (self.cursor + 10).min(last),
            "mark" | "next" => {
                self.select(self.cursor, true, false);
                if id == "mark-next" {
                    self.select((self.cursor + 1).min(last), false, false)
                }
                return true;
            }
            "select-all" if !self.processes() => {
                self.marked = self.rows.iter().map(|r| r.key.clone()).collect();
                return true;
            }
            _ => return false,
        };
        self.select(next, false, key != id);
        true
    }
    fn select(&mut self, index: usize, toggle: bool, range: bool) {
        if index >= self.rows.len() {
            return;
        }
        if self.processes() {
            self.cursor = index;
            self.reveal();
            return;
        }
        if range {
            self.marked.extend(
                self.rows[self.cursor.min(index)..=self.cursor.max(index)]
                    .iter()
                    .map(|r| r.key.clone()),
            );
        } else if toggle {
            let key = &self.rows[index].key;
            if !self.marked.remove(key) {
                self.marked.insert(key.clone());
            }
        }
        self.cursor = index;
        self.reveal();
    }
}

impl DotDir {
    pub(crate) fn listing_mut(&mut self, pane: usize) -> Option<&mut Listing> {
        let panel = &mut self.panes[pane];
        match &mut panel.tabs.get_mut(panel.active)?.content {
            TabContent::Listing { snapshot, .. } => Some(snapshot),
            _ => None,
        }
    }
    pub(crate) fn render_listing(
        &self,
        pane: usize,
        id: u64,
        list: &Listing,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let view = cx.entity();
        let mut header = div().flex().px_2().gap_2().bg(p.input);
        for (i, &(label, width)) in list.provider.columns.iter().enumerate() {
            let arrow = match list.sort {
                Some((j, desc)) if j == i => {
                    if desc {
                        " ↓"
                    } else {
                        " ↑"
                    }
                }
                _ => "",
            };
            header = header.child(
                div()
                    .id(("column", i))
                    .w(relative(width))
                    .min_w_0()
                    .truncate()
                    .cursor_pointer()
                    .child(format!("{label}{arrow}"))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.focus_pane(pane, w, cx);
                        if let Some(list) = this.listing_mut(pane) {
                            list.sort_by(i)
                        }
                        cx.notify();
                    })),
            );
        }
        div()
            .id(("listing", id))
            .when(list.temporary(), |s| Self::collection_drop(s, pane, cx))
            .when(self.active == pane, |s| s.track_focus(&self.focus))
            .key_context(if list.temporary() || list.processes() {
                "FilePane"
            } else {
                "ExtensionPane"
            })
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .p_2()
            .on_key_down(cx.listener(Self::pane_key))
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, _, cx| {
                let Some(list) = this.listing_mut(pane) else {
                    return;
                };
                let m = e.keystroke.modifiers;
                if m.platform || m.control || m.alt {
                    return;
                }
                let last = list.rows.len().saturating_sub(1);
                let (i, toggle) = match e.keystroke.key.as_str() {
                    "up" => (list.cursor.saturating_sub(1), false),
                    "down" => ((list.cursor + 1).min(last), false),
                    "home" => (0, false),
                    "end" => (last, false),
                    "space" | "insert" => (list.cursor, true),
                    _ => return,
                };
                list.select(i, toggle, m.shift);
                cx.stop_propagation();
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(text(list.provider.title))
                    .child(div().flex_1())
                    .children(list.provider.actions.iter().enumerate().map(|(i, action)| {
                        self.button(
                            ("listing-action", i),
                            action.label,
                            move |this, w, cx| {
                                this.focus_pane(pane, w, cx);
                                (action.run)(this, pane, w, cx)
                            },
                            cx,
                        )
                    })),
            )
            .child(text(list.path.clone()).truncate().text_color(p.muted))
            .child(header)
            .child(
                uniform_list(
                    ("listing-rows", id),
                    list.rows.len(),
                    move |range, _, cx| {
                        view.update(cx, |this, cx| {
                            let Some(list) = this.listing_mut(pane) else {
                                return Vec::new();
                            };
                            range
                                .filter_map(|index| {
                                    let row = list.rows.get(index)?;
                                    let key = row.key.clone();
                                    Some(
                                        div()
                                            .id(("row", index))
                                            .w_full()
                                            .when(list.temporary(), |s| {
                                                Self::collection_drag(s, pane, key.clone(), p, cx)
                                            })
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .px_2()
                                            .h(px(26.))
                                            .when(list.marked.contains(&key), |s| s.bg(p.marked))
                                            .when(index == list.cursor, |s| {
                                                s.border_1().border_color(p.accent)
                                            })
                                            .children(row.cells.iter().enumerate().map(|(i, c)| {
                                                text(c.text.clone())
                                                    .w(relative(list.provider.columns[i].1))
                                                    .min_w_0()
                                                    .truncate()
                                            }))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(
                                                    move |this, e: &MouseDownEvent, w, cx| {
                                                        this.focus_pane(pane, w, cx);
                                                        if let Some(list) = this.listing_mut(pane)
                                                            && let Some(i) = list
                                                                .rows
                                                                .iter()
                                                                .position(|r| r.key == key)
                                                        {
                                                            list.select(
                                                                i,
                                                                e.modifiers.platform
                                                                    || e.modifiers.control,
                                                                e.modifiers.shift,
                                                            );
                                                        }
                                                        if e.click_count == 2
                                                            && (this.temp(pane).is_some()
                                                                || this
                                                                    .process_list(pane)
                                                                    .is_some())
                                                        {
                                                            this.run("open", w, cx);
                                                        }
                                                        cx.notify();
                                                    },
                                                ),
                                            ),
                                    )
                                })
                                .collect()
                        })
                    },
                )
                .w_full()
                .track_scroll(&list.scroll)
                .flex_1()
                .min_h_0(),
            )
            .child(
                text(if list.processes() {
                    format!(
                        "{} processes  ·  {}",
                        list.rows.len(),
                        list.rows
                            .get(list.cursor)
                            .and_then(|r| r.cells.first())
                            .map_or("", |c| c.text.as_str())
                    )
                } else if let Some(row) = list.rows.get(list.cursor)
                    && let Key::File(path) = &row.key
                {
                    format!("{} marked · {}", list.marked.len(), path.display())
                } else {
                    "No items".into()
                })
                .truncate()
                .text_color(p.muted),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Cell, Key, Listing, Provider, Row};
    use crate::archive::Location;
    static TEST: Provider = Provider {
        title: "Test",
        columns: &[("Size", 1.)],
        actions: &[],
    };
    fn row(path: &str, size: u64) -> Row {
        Row {
            folder: false,
            key: Key::File(Location::Local(path.into())),
            cells: vec![Cell::number(size, size.to_string())],
        }
    }
    #[test]
    fn numeric_sort_and_refresh_follow_identity_even_for_duplicate_names() {
        let mut list = Listing::new(
            &TEST,
            String::new(),
            vec![row("a/file", 12), row("b/file", 2)],
        );
        list.select(0, true, false);
        list.sort_by(0);
        assert_eq!(list.cursor, 1);
        list.sort_by(0);
        assert_eq!(list.cursor, 0);
        list.refresh(vec![row("b/file", 100), row("a/file", 3)]);
        assert_eq!(list.cursor, 1);
        assert!(list.marked.contains(&list.rows[1].key));
        list.refresh(vec![row("b/file", 100)]);
        assert_eq!(list.cursor, 0);
        assert!(list.marked.is_empty());
        list.refresh(vec![]);
        list.select(0, true, false);
        assert!(list.marked.is_empty());
    }
    #[test]
    fn duplicated_tabs_have_independent_selections() {
        let mut list = Listing::new(&TEST, String::new(), vec![row("a", 1), row("b", 2)]);
        list.select(1, false, true);
        let mut other = list.duplicate();
        other.select(0, true, false);
        assert_eq!(other.marked.len(), 1);
        assert_eq!(list.marked.len(), 2);
        assert_eq!(list.cursor, 1);
    }
}
