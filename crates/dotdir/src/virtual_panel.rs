//! Interactive listings keep identity separate from display text and sort order.
use crate::model::{PanelLayout, PanelViewport, Presentation};
use crate::panels::{PanelCell, icon_cell, line_cell, panel_grid};
use crate::{
    app::{DotDir, TabContent},
    archive::Location,
    ui::text,
};
use dotdir_extension_host::RowPresentation;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::{prelude::FluentBuilder, *};
use std::collections::HashSet;

pub(crate) fn row_color(name: &str, p: crate::theme::Palette) -> Option<Hsla> {
    Some(match name {
        "foreground" | "editor.foreground" => p.fg,
        "descriptionForeground" | "disabledForeground" => p.muted,
        "focusBorder" | "textLink.foreground" => p.accent,
        "errorForeground" | "editorError.foreground" => p.error,
        "gitDecoration.addedResourceForeground" | "testing.iconPassed" => p.git.added,
        "gitDecoration.modifiedResourceForeground" | "editorWarning.foreground" => p.git.modified,
        "gitDecoration.untrackedResourceForeground" => p.git.untracked,
        "gitDecoration.deletedResourceForeground" => p.git.deleted,
        "gitDecoration.conflictingResourceForeground" => p.git.conflict,
        "gitDecoration.renamedResourceForeground" => p.git.renamed,
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq, serde::Deserialize, schemars::JsonSchema, Action)]
#[action(namespace=dotdir)]
pub(crate) enum FilterAction {
    Previous,
    Next,
    Close,
}

#[derive(Clone, Default)]
struct Filter {
    field: Option<(Entity<InputState>, std::rc::Rc<Subscription>)>,
    query: String,
    full: Option<Vec<Row>>,
    last_focus: Option<Key>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    File(Location),
    Guest(String),
}

#[derive(Clone)]
pub(crate) struct Cell {
    pub text: String,
    number: Option<serde_json::Number>,
}
impl From<String> for Cell {
    fn from(text: String) -> Self {
        Self { text, number: None }
    }
}
#[derive(Clone)]
pub(crate) struct Row {
    pub key: Key,
    pub folder: bool,
    pub cells: Vec<Cell>,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Layout {
    #[serde(default)]
    mode: Option<Presentation>,
    #[serde(default)]
    tree: bool,
    widths: Vec<f32>,
    hidden: HashSet<usize>,
    sort: Option<(usize, bool)>,
}
#[derive(Clone, Default)]
struct Columns {
    resized: bool,
    loaded: bool,
    editing: bool,
    widths: Vec<f32>,
    hidden: HashSet<usize>,
}
struct Resize(u64, usize);
impl Render for Resize {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
#[derive(Clone)]
pub(crate) struct Listing {
    pub native_owner: Option<String>,
    pub mode: Presentation,
    grid: std::cell::Cell<Option<PanelLayout>>,
    pub tree: bool,
    pub depths: Vec<usize>,
    pub collection_id: Option<i64>,
    filter: Filter,
    layout: Columns,
    pub(crate) provider: Option<&'static crate::bundled::Linked>,
    pub title: String,
    columns: Vec<(String, f32)>,
    pub guest: Option<Guest>,
    pub path: String,
    pub rows: Vec<Row>,
    pub cursor: usize,
    pub marked: HashSet<Key>,
    sort: Option<(usize, bool)>,
    scroll: std::cell::Cell<PanelViewport>,
}
pub(crate) type FileRefs = std::collections::HashMap<String, (Location, bool)>;
#[derive(Clone)]
pub(crate) struct Guest {
    single: bool,
    parents: std::collections::HashMap<String, String>,
    styles: std::collections::HashMap<String, RowPresentation>,
    pub next_refresh: Option<std::time::Instant>,
    pub files: std::collections::HashMap<String, (String, Location, bool)>,
    pub extension: String,
    pub command: String,
    actions: Vec<dotdir_extension_host::ListingAction>,
    pub default_action: Option<String>,
}
impl Listing {
    pub(crate) fn pending(owner: String, title: String) -> Self {
        let mut l = Self::empty();
        l.path = tr_static!("virtual-panel-pending-waiting-for-provider").into();
        l.title = title;
        l.native_owner = Some(owner);
        l
    }
    pub(crate) fn row_actions(&self) -> &[dotdir_extension_host::ListingAction] {
        self.rows
            .get(self.cursor)
            .and_then(|r| self.style(&r.key))
            .map_or(&[], |s| s.actions.as_slice())
    }
    pub(crate) fn row_command(
        &self,
        command: &str,
    ) -> Option<&dotdir_extension_host::ListingAction> {
        self.row_actions()
            .iter()
            .find(|a| a.command.as_deref() == Some(command))
    }
    fn single(&self) -> bool {
        self.guest.as_ref().is_some_and(|g| g.single)
    }
    pub(crate) fn accepts_references(&self) -> bool {
        self.provider.is_some()
    }
    pub(crate) fn reference_panel(provider: &'static crate::bundled::Linked) -> Self {
        let schema = &provider
            .references
            .as_ref()
            .expect("linked reference provider")
            .schema;
        let mut l = Self::from_guest(
            provider.id().into(),
            String::new(),
            provider.name().into(),
            schema.clone(),
            &FileRefs::default(),
        )
        .expect("validated empty reference schema");
        l.guest = None;
        l.provider = Some(provider);
        l
    }
    pub fn belongs_to(&self, e: &str, c: &str) -> bool {
        self.guest
            .as_ref()
            .is_some_and(|g| g.extension == e && g.command == c)
    }
    pub fn file_panel(&self) -> bool {
        self.accepts_references() || self.guest.as_ref().is_some_and(|g| !g.files.is_empty())
    }
    pub fn original<'a>(&'a self, key: &'a Key) -> Option<&'a Location> {
        match key {
            Key::File(p) => Some(p),
            Key::Guest(id) => Some(&self.guest.as_ref()?.files.get(id)?.1),
        }
    }
    pub fn focused_original(&self) -> Option<&Location> {
        self.original(&self.rows.get(self.cursor)?.key)
    }
    pub fn from_guest(
        extension: String,
        command: String,
        title: String,
        v: dotdir_extension_host::VirtualPanel,
        available: &FileRefs,
    ) -> anyhow::Result<Self> {
        v.validate()?;
        let mut parents = std::collections::HashMap::new();
        let hidden = v
            .columns
            .iter()
            .enumerate()
            .filter_map(|(i, c)| c.hidden.then_some(i))
            .collect();
        let mut files = std::collections::HashMap::new();
        for row in &v.rows {
            if let Some(parent) = &row.parent_id {
                parents.insert(row.id.clone(), parent.clone());
            }
            if let Some(token) = &row.file_ref {
                let (path, folder) = available
                    .get(token)
                    .ok_or_else(|| anyhow::anyhow!("Unknown or expired file reference"))?;
                files.insert(row.id.clone(), (token.clone(), path.clone(), *folder));
            }
        }
        let mut styles = std::collections::HashMap::new();
        let total: f32 = v.columns.iter().map(|c| f32::from(c.width)).sum();
        Ok(Self {
            native_owner: None,
            mode: Presentation::Details,
            grid: Default::default(),
            tree: false,
            depths: vec![],
            collection_id: None,
            filter: Default::default(),
            layout: Columns {
                hidden,
                ..Default::default()
            },
            provider: None,
            title,
            columns: v
                .columns
                .into_iter()
                .map(|c| (c.label, f32::from(c.width) / total))
                .collect(),
            path: v.description,
            rows: v
                .rows
                .into_iter()
                .map(|r| {
                    let style = r.presentation;
                    if style.icon.is_some() || style.color.is_some() || !style.actions.is_empty() {
                        styles.insert(r.id.clone(), style);
                    }
                    Row {
                        folder: files.get(&r.id).is_some_and(|f| f.2),
                        key: Key::Guest(r.id),
                        cells: r
                            .cells
                            .into_iter()
                            .map(|v| match v {
                                serde_json::Value::String(t) => t.into(),
                                serde_json::Value::Number(n) => Cell {
                                    text: n.to_string(),
                                    number: Some(n),
                                },
                                v => Cell {
                                    text: v["text"].as_str().unwrap().to_owned(),
                                    number: v["value"].as_number().cloned(),
                                },
                            })
                            .collect(),
                    }
                })
                .collect(),
            guest: Some(Guest {
                single: v.single_selection,
                parents,
                styles,
                next_refresh: v
                    .refresh_interval_ms
                    .map(|ms| std::time::Instant::now() + std::time::Duration::from_millis(ms)),
                files,
                extension,
                command,
                actions: v.actions,
                default_action: v.default_action,
            }),
            cursor: 0,
            marked: Default::default(),
            sort: None,
            scroll: Default::default(),
        })
    }
    pub fn update_guest(&mut self, next: Self) {
        if next.single() {
            self.marked.clear();
        }
        if self.columns != next.columns || self.guest.is_none() {
            self.provider = None;
            self.layout = next.layout;
            self.sort = None
        }
        self.columns = next.columns;
        self.guest = next.guest;
        self.path = next.path;
        self.title = next.title;
        self.refresh(next.rows);
    }
    fn style(&self, key: &Key) -> Option<&RowPresentation> {
        let Key::Guest(k) = key else { return None };
        self.guest.as_ref()?.styles.get(k)
    }
    fn context_event(&mut self, key: &Key, action: &str) -> Option<serde_json::Value> {
        let Key::Guest(k) = key else { return None };
        if !self.style(key)?.actions.iter().any(|a| a.id == action) {
            return None;
        }
        let i = self.rows.iter().position(|r| &r.key == key)?;
        self.select(i, false, false);
        Some(
            serde_json::json!({"type":"action","id":action,"focused":k,"selected":[k],"context":"row"}),
        )
    }
    pub fn event(&self, action: Option<&str>) -> serde_json::Value {
        let focused = self.rows.get(self.cursor).and_then(|r| match &r.key {
            Key::Guest(k) => Some(k),
            _ => None,
        });
        let selected = if self.visible_marks() == 0 {
            focused.into_iter().collect::<Vec<_>>()
        } else {
            self.rows
                .iter()
                .filter_map(|r| match &r.key {
                    Key::Guest(k) if self.marked.contains(&r.key) => Some(k),
                    _ => None,
                })
                .collect()
        };
        serde_json::json!({"type":if action.is_some(){"action"}else{"refresh"},"id":action,"focused":focused,"selected":selected})
    }
    fn empty() -> Self {
        Self {
            native_owner: None,
            mode: Presentation::Details,
            grid: Default::default(),
            tree: false,
            depths: vec![],
            collection_id: None,
            filter: Default::default(),
            layout: Default::default(),
            provider: None,
            title: String::new(),
            columns: vec![(tr_static!("virtual-panel-empty-name").into(), 1.)],
            guest: None,
            path: String::new(),
            rows: Vec::new(),
            cursor: 0,
            marked: HashSet::new(),
            sort: None,
            scroll: Default::default(),
        }
    }
    pub fn duplicate(&self) -> Self {
        let mut copy = Self {
            scroll: Default::default(),
            ..self.clone()
        };
        copy.filter.field = None;
        if copy.filter.full.is_some() {
            copy.filter_by("");
        }
        copy
    }
    pub(crate) fn all_rows(&self) -> &[Row] {
        self.filter.full.as_deref().unwrap_or(&self.rows)
    }
    pub(crate) fn visible_marks(&self) -> usize {
        if self.filter.full.is_none() {
            self.marked.len()
        } else {
            self.rows
                .iter()
                .filter(|r| self.marked.contains(&r.key))
                .count()
        }
    }
    pub(crate) fn filter_by(&mut self, query: &str) {
        self.filter.query = query.trim().to_lowercase();
        let rows = self.filter.full.take().unwrap_or_else(|| self.rows.clone());
        self.refresh(rows);
    }
    fn step_match(&mut self, back: bool) {
        let n = self.rows.len();
        if n > 0 {
            self.select(
                (self.cursor + if back { n - 1 } else { 1 }) % n,
                false,
                false,
            )
        }
    }
    pub fn refresh(&mut self, rows: Vec<Row>) {
        let key = self
            .rows
            .get(self.cursor)
            .map(|r| r.key.clone())
            .or_else(|| self.filter.last_focus.take());
        if !self.marked.is_empty() {
            let present: HashSet<_> = rows.iter().map(|r| &r.key).collect();
            self.marked.retain(|k| present.contains(k));
        }
        if self.filter.query.is_empty() {
            self.filter.full = None;
            self.rows = rows;
        } else {
            self.rows = rows
                .iter()
                .filter(|r| {
                    r.cells
                        .iter()
                        .any(|c| c.text.to_lowercase().contains(&self.filter.query))
                })
                .cloned()
                .collect();
            self.filter.full = Some(rows);
        }
        self.reorder(key.as_ref());
        self.filter.last_focus = if self.rows.is_empty() { key } else { None };
    }
    fn reorder(&mut self, key: Option<&Key>) {
        if let Some((i, desc)) = self.sort {
            self.rows.sort_by(|a, b| {
                let (a, b) = (&a.cells[i], &b.cells[i]);
                let order = match (&a.number, &b.number) {
                    (Some(a), Some(b)) => match (a.as_u64(), b.as_u64()) {
                        (Some(a), Some(b)) => a.cmp(&b),
                        _ => a.as_f64().unwrap().total_cmp(&b.as_f64().unwrap()),
                    },
                    _ => a.number.is_some().cmp(&b.number.is_some()),
                }
                .then_with(|| a.text.cmp(&b.text));
                if desc { order.reverse() } else { order }
            });
        }
        self.depths.clear();
        if self.tree
            && let Some(guest) = &self.guest
        {
            let ids: std::collections::HashMap<_, _> = self
                .rows
                .iter()
                .enumerate()
                .filter_map(|(i, r)| match &r.key {
                    Key::Guest(k) => Some((k, i)),
                    _ => None,
                })
                .collect();
            let mut children = vec![Vec::new(); self.rows.len()];
            let mut roots = Vec::new();
            for (i, r) in self.rows.iter().enumerate() {
                if let Key::Guest(k) = &r.key
                    && let Some(&j) = guest.parents.get(k).and_then(|p| ids.get(p))
                    && i != j
                {
                    children[j].push(i);
                } else {
                    roots.push(i);
                }
            }
            // Sorted siblings, orphan roots and a bounded, iterative walk even for cycles.
            let mut rows: Vec<_> = self.rows.drain(..).map(Some).collect();
            let mut stack = Vec::new();
            for root in roots.into_iter().chain(0..rows.len()) {
                stack.push((root, 0));
                while let Some((i, depth)) = stack.pop() {
                    let Some(row) = rows[i].take() else { continue };
                    stack.extend(children[i].iter().rev().map(|&j| (j, depth + 1)));
                    self.rows.push(row);
                    self.depths.push(depth);
                }
            }
        }
        self.cursor = self
            .rows
            .iter()
            .position(|r| Some(&r.key) == key)
            .unwrap_or(self.cursor.min(self.rows.len().saturating_sub(1)));
        self.reveal();
    }
    fn layout_key(&self) -> String {
        let owner = self.guest.as_ref().map(|g| (&g.extension, &g.command));
        serde_json::to_string(&(
            self.provider.map(|p| p.name()),
            owner,
            self.columns.iter().map(|c| &c.0).collect::<Vec<_>>(),
        ))
        .unwrap()
    }
    pub(crate) fn sort_options(&self) -> Vec<(String, bool)> {
        self.columns
            .iter()
            .enumerate()
            .map(|(i, c)| (c.0.clone(), self.sort.is_some_and(|(j, _)| i == j)))
            .collect()
    }
    fn width(&self, i: usize) -> f32 {
        self.layout
            .widths
            .get(i)
            .copied()
            .unwrap_or(self.columns[i].1)
    }
    fn visible(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.columns.len()).filter(|i| !self.layout.hidden.contains(i))
    }
    fn toggle_column(&mut self, i: usize) {
        if !self.layout.hidden.remove(&i) && self.visible().count() > 1 {
            self.layout.hidden.insert(i);
        }
    }
    fn snapshot_layout(&self) -> Layout {
        Layout {
            mode: Some(self.mode),
            tree: self.tree,
            widths: (0..self.columns.len()).map(|i| self.width(i)).collect(),
            hidden: self.layout.hidden.clone(),
            sort: self.sort,
        }
    }
    fn apply_layout(&mut self, l: Layout) {
        let n = self.columns.len();
        if l.widths.len() != n
            || l.widths.iter().any(|w| !w.is_finite() || *w <= 0.)
            || l.hidden.len() >= n
            || l.hidden.iter().any(|i| *i >= n)
            || l.sort.is_some_and(|(i, _)| i >= n)
        {
            return;
        }
        self.mode = l
            .mode
            .filter(|m| *m != Presentation::Columns)
            .unwrap_or(Presentation::Details);
        self.tree = l.tree;
        self.layout.widths = l.widths;
        self.layout.hidden = l.hidden;
        self.sort = l.sort;
        let key = self.rows.get(self.cursor).map(|r| r.key.clone());
        self.reorder(key.as_ref());
    }
    fn resize(&mut self, i: usize, x: f32, width: f32) {
        let Some(j) = self.visible().find(|k| *k > i) else {
            return;
        };
        if width <= 0. {
            return;
        }
        let total: f32 = self.visible().map(|k| self.width(k)).sum();
        let before: f32 = self
            .visible()
            .take_while(|k| *k < i)
            .map(|k| self.width(k))
            .sum();
        let pair = self.width(i) + self.width(j);
        let min = (36. * total / width).min(pair / 2.);
        let left = (x / width * total - before).clamp(min, pair - min);
        if self.layout.widths.is_empty() {
            self.layout.widths = self.columns.iter().map(|c| c.1).collect()
        }
        self.layout.resized = true;
        self.layout.widths[i] = left;
        self.layout.widths[j] = pair - left;
    }
    fn toggle_tree(&mut self) {
        self.tree = !self.tree;
        let key = self.rows.get(self.cursor).map(|r| r.key.clone());
        if !self.tree && self.sort.is_none() {
            self.rows
                .sort_by(|a, b| a.cells[0].text.cmp(&b.cells[0].text));
        }
        self.reorder(key.as_ref());
    }
    fn sort_by(&mut self, i: usize) {
        let key = self.rows.get(self.cursor).map(|r| r.key.clone());
        self.sort = Some((i, self.sort == Some((i, false))));
        self.reorder(key.as_ref());
    }
    fn viewport(&self) -> PanelViewport {
        let mut v = self.scroll.get();
        v.cursor = self.cursor;
        v.len = self.rows.len();
        v
    }
    fn reveal(&self) {
        if let Some(grid) = self.grid.get() {
            let mut view = self.viewport();
            grid.reveal(&mut view);
            self.scroll.set(view);
        }
    }
    fn scroll_pixels(&mut self, grid: PanelLayout, pixels: f32) -> bool {
        let mut view = self.viewport();
        let changed = grid.scroll_view(&mut view, pixels);
        self.cursor = view.cursor;
        self.scroll.set(view);
        changed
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
        let next = match crate::commands::panel::PanelCommand::parse(key) {
            Some(crate::commands::panel::PanelCommand::Move(motion)) => {
                let mut view = self.viewport();
                self.grid
                    .get()
                    .unwrap_or_else(|| PanelLayout::new(self.mode, 1., 260.))
                    .navigate(&mut view, motion);
                self.scroll.set(view);
                view.cursor
            }
            _ => match key {
                "mark" | "next" => {
                    self.select(self.cursor, true, false);
                    if id == "mark-next" {
                        self.select((self.cursor + 1).min(last), false, false)
                    }
                    return true;
                }
                "select-all" if !self.single() => {
                    self.marked = self.rows.iter().map(|r| r.key.clone()).collect();
                    return true;
                }
                _ => return false,
            },
        };
        self.select(next, false, key != id);
        true
    }
    fn select(&mut self, index: usize, toggle: bool, range: bool) {
        if index >= self.rows.len() {
            return;
        }
        if self.single() {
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
    pub(crate) fn restore_listing_layouts(&mut self, cx: &mut Context<Self>) {
        for tab in self.panes.iter_mut().flat_map(|p| &mut p.tabs) {
            if let TabContent::Listing { snapshot: l, .. } = &mut tab.content
                && (l.native_owner.is_none() || l.guest.is_some())
                && !l.layout.loaded
            {
                l.layout.loaded = true;
                if let Some(Some(saved)) = self.workspace.with_db(|db| db.layout(&l.layout_key())) {
                    l.apply_layout(saved);
                    cx.notify()
                }
            }
        }
    }
    pub(crate) fn listing(&self, pane: usize) -> Option<&Listing> {
        let panel = &self.panes[pane];
        match &panel.tabs.get(panel.active)?.content {
            TabContent::Listing { snapshot, .. } => Some(snapshot),
            _ => None,
        }
    }
    pub(crate) fn set_listing_view(&mut self, pane: usize, mode: Presentation) {
        if let Some(list) = self.listing_mut(pane)
            && mode != Presentation::Columns
        {
            list.mode = mode;
            list.grid.set(None);
            list.scroll.set(PanelViewport::default());
            list.layout.editing = false;
            self.save_listing_layout(pane);
        }
    }
    pub(crate) fn sort_listing(&mut self, pane: usize, index: usize) {
        if let Some(list) = self.listing_mut(pane)
            && index < list.columns.len()
        {
            list.sort_by(index);
            self.save_listing_layout(pane)
        }
    }
    fn save_listing_layout(&mut self, pane: usize) {
        let Some(l) = self.listing_mut(pane) else {
            return;
        };
        l.layout.loaded = true;
        let key = l.layout_key();
        let layout = l.snapshot_layout();
        self.workspace.with_db(|db| db.save_layout(&key, &layout));
    }
    pub(crate) fn listing_mut(&mut self, pane: usize) -> Option<&mut Listing> {
        let panel = &mut self.panes[pane];
        match &mut panel.tabs.get_mut(panel.active)?.content {
            TabContent::Listing { snapshot, .. } => Some(snapshot),
            _ => None,
        }
    }
    fn open_filter(&mut self, pane: usize, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        self.active = pane;
        let Some(list) = self.listing_mut(pane) else {
            return;
        };
        let (field, _) = list.filter.field.get_or_insert_with(|| {
            let input = cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(tr_static!("virtual-panel-open-filter-filter-all-columns"))
            });
            let sub = cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some((p, t)) = this.tab_position(id)
                    && let TabContent::Listing { snapshot, .. } = &mut this.panes[p].tabs[t].content
                    && snapshot.filter.field.as_ref().is_some_and(|f| f.0 == input)
                {
                    snapshot.filter_by(&input.read(cx).value());
                    cx.notify()
                }
            });
            (input, std::rc::Rc::new(sub))
        });
        field.update(cx, |s, cx| s.focus(w, cx));
        cx.notify();
    }
    fn close_filter(&mut self, pane: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(l) = self.listing_mut(pane) {
            l.filter.field = None;
            l.filter_by("");
        }
        self.focus_pane(pane, w, cx);
    }
    fn listing_row(
        &self,
        pane: usize,
        id: u64,
        cell: PanelCell,
        list: &Listing,
        total: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let index = cell.index;
        let height = cell.layout.cell_height;
        let p = self.palette;
        let row = &list.rows[index];

        let key = row.key.clone();
        let style = list.style(&key);
        let color = style.and_then(|s| row_color(s.color.as_deref()?, p));
        let icon = style.and_then(|s| crate::app::prompt_ui::icon_character(s.icon.as_deref()?));
        let icons = list.mode == Presentation::Icons;
        let details = list.mode == Presentation::Details;
        let target = key.clone();
        let item = div()
            .id(("row", index))
            .role(Role::ListBoxOption)
            .aria_label(row.cells[0].text.clone())
            .when(list.original(&key).is_some(), |s| {
                Self::collection_drag(s, pane, key.clone(), p, cx)
            });
        let item = cell
            .frame(item, p, |i| {
                list.rows
                    .get(i)
                    .is_some_and(|r| list.marked.contains(&r.key))
            })
            .when_some(color, |s, c| s.text_color(c));
        let name = row.cells[0].text.clone();
        let entry_icon = || {
            let size = if icons { 56. } else { 16. };
            if let Some(g) = icon {
                text(g)
                    .font_family("codicon")
                    .text_size(px(size))
                    .line_height(px(size))
                    .into_any_element()
            } else {
                use crate::icon_theme::IconKind;
                self.entry_icon(
                    &name,
                    if row.folder {
                        IconKind::Folder
                    } else {
                        IconKind::File
                    },
                    size,
                )
            }
        };
        let element = if icons {
            icon_cell(item, entry_icon()).child(crate::panels::icon_caption().child(name.clone()))
        } else if !details {
            line_cell(item, entry_icon()).child(
                text(name.clone())
                    .flex_1()
                    .min_w_0()
                    .when(row.folder, |s| s.font_weight(FontWeight::SEMIBOLD)),
            )
        } else {
            item.items_center()
                .h(px(height))
                .children(list.visible().enumerate().map(|(pos, i)| {
                    let c = &row.cells[i];
                    let label = match list.depths.get(index) {
                        Some(&depth) if depth > 0 && pos == 0 => format!(
                            "{}└ {}",
                            "  ".repeat(depth.saturating_sub(1).min(16)),
                            c.text
                        ),
                        _ => c.text.clone(),
                    };
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .w(relative(list.width(i) / total))
                        .px_2()
                        .min_w_0()
                        .overflow_hidden()
                        .when(
                            pos == 0 && (icon.is_some() || list.original(&key).is_some()),
                            |s| s.child(entry_icon()),
                        )
                        .child(text(label).min_w_0().truncate())
                }))
        }
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                this.focus_pane(pane, w, cx);
                if let Some(list) = this.listing_mut(pane)
                    && let Some(i) = list.rows.iter().position(|r| r.key == key)
                {
                    list.select(
                        i,
                        e.modifiers.platform || e.modifiers.control,
                        e.modifiers.shift,
                    );
                }
                if e.click_count == 2
                    && let Some(action) = this
                        .listing_mut(pane)
                        .and_then(|l| l.guest.as_ref()?.default_action.clone())
                {
                    this.invoke_listing(id, Some(&action), true);
                } else if e.click_count == 2
                    && (this.file_listing(pane).is_some()
                        || this
                            .listing(pane)
                            .is_some_and(|l| l.row_command("open").is_some()))
                {
                    this.run("open", w, cx);
                }
                cx.notify();
            }),
        );
        let original = list.original(&target).cloned();
        let folder = row.folder;
        let actions = style.map(|s| s.actions.clone()).unwrap_or_default();
        if original.is_none() && actions.is_empty() {
            return element.into_any_element();
        }
        let app = cx.weak_entity();
        element
            .context_menu(move |mut menu, _, cx| {
                if let Some(path) = &original {
                    for (command, label) in
                        crate::system_open::menu_actions(folder, false, path.local(), cx)
                    {
                        let app = app.clone();
                        let key = target.clone();
                        let path = path.clone();
                        menu = menu.item(PopupMenuItem::new(label).on_click(move |_, w, cx| {
                            let _ = app.update(cx, |this, cx| {
                                if this.has_dialog()
                                    || this.panes[pane]
                                        .tabs
                                        .get(this.panes[pane].active)
                                        .is_none_or(|t| t.id() != id)
                                {
                                    return;
                                }
                                let Some(list) = this.listing_mut(pane) else {
                                    return;
                                };
                                if list.original(&key) != Some(&path) {
                                    return;
                                }
                                let Some(index) = list.rows.iter().position(|r| r.key == key)
                                else {
                                    return;
                                };
                                list.cursor = index;
                                this.focus_pane(pane, w, cx);
                                this.run(command, w, cx);
                            });
                        }));
                    }
                }
                for action in &actions {
                    let app = app.clone();
                    let key = target.clone();
                    let action_id = action.id.clone();
                    menu = menu.item(PopupMenuItem::new(action.label.clone()).on_click(
                        move |_, w, cx| {
                            let _ = app.update(cx, |this, cx| {
                                if this.has_dialog()
                                    || this.panes[pane]
                                        .tabs
                                        .get(this.panes[pane].active)
                                        .is_none_or(|t| t.id() != id)
                                {
                                    return;
                                }
                                if let Some(event) = this
                                    .listing_mut(pane)
                                    .and_then(|l| l.context_event(&key, &action_id))
                                {
                                    this.focus_pane(pane, w, cx);
                                    this.request_row_action(id, event, w, cx);
                                }
                            });
                        },
                    ));
                }
                menu
            })
            .into_any_element()
    }
    pub(crate) fn render_listing(
        &self,
        pane: usize,
        id: u64,
        list: &Listing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        // Provider toolbars and filters take a variable number of rows. Use
        // the measured body, excluding the header, for whole-entry snapping.
        let grid = list
            .grid
            .get()
            .filter(|g| g.presentation == list.mode)
            .unwrap_or_else(|| self.layout_for(pane, window));
        list.grid.set(Some(grid));
        let mut viewport = list.viewport();
        grid.reveal(&mut viewport);
        let mut scroll_position = 0.;
        if list.mode == Presentation::Icons {
            let (position, animating) =
                viewport.icon_scroll_position(grid, cx.reduce_motion(), std::time::Instant::now());
            if animating {
                window.request_animation_frame();
            }
            scroll_position = position;
        }
        list.scroll.set(viewport);
        let view = cx.weak_entity();
        let details = list.mode == Presentation::Details;
        let total: f32 = list.visible().map(|i| list.width(i)).sum();
        let mut header = div()
            .id("listing-header")
            .flex()
            .bg(p.input)
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<Resize>, _, cx| {
                let Resize(owner, i) = *e.drag(cx);
                if owner == id
                    && let Some(l) = this.listing_mut(pane)
                {
                    l.resize(
                        i,
                        (e.event.position.x - e.bounds.left()).into(),
                        e.bounds.size.width.into(),
                    );
                    cx.notify();
                }
            }))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |this, _, _, _| {
                    if this
                        .listing_mut(pane)
                        .is_some_and(|l| std::mem::take(&mut l.layout.resized))
                    {
                        this.save_listing_layout(pane)
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _, _, _| {
                    if this
                        .listing_mut(pane)
                        .is_some_and(|l| std::mem::take(&mut l.layout.resized))
                    {
                        this.save_listing_layout(pane)
                    }
                }),
            );
        for i in list.visible() {
            let label = &list.columns[i].0;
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
                    .w(relative(list.width(i) / total))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .id(("sort", i))
                            .flex_1()
                            .px_2()
                            .min_w_0()
                            .truncate()
                            .cursor_pointer()
                            .child(format!("{label}{arrow}"))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.focus_pane(pane, w, cx);
                                if let Some(list) = this.listing_mut(pane) {
                                    list.sort_by(i);
                                    this.save_listing_layout(pane)
                                }
                                cx.notify();
                            })),
                    )
                    .when(Some(i) != list.visible().last(), |s| {
                        s.child(
                            div()
                                .id(("resize", i))
                                .w(px(8.))
                                .cursor_col_resize()
                                .text_color(p.muted)
                                .child("│")
                                .on_drag(Resize(id, i), |_, _, _, cx| cx.new(|_| Resize(0, 0))),
                        )
                    }),
            );
        }
        div()
            .id(("listing", id))
            .when(list.accepts_references(), |s| {
                Self::collection_drop(s, pane, cx)
            })
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .p_2()
            .capture_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                let key = e.keystroke.key.as_str();
                let m = e.keystroke.modifiers;
                if key == "f" && (m.platform || m.control) && !m.shift && !m.alt {
                    this.open_filter(pane, id, w, cx)
                } else if key == "escape"
                    && this
                        .listing_mut(pane)
                        .is_some_and(|l| l.filter.field.is_some())
                {
                    this.close_filter(pane, w, cx)
                } else if this
                    .listing_mut(pane)
                    .and_then(|l| l.filter.field.as_ref())
                    .is_some_and(|f| f.0.read(cx).focus_handle(cx).is_focused(w))
                    && matches!(key, "enter" | "return" | "up" | "down")
                {
                    if let Some(l) = this.listing_mut(pane) {
                        l.step_match(key == "up" || m.shift)
                    }
                } else {
                    return;
                }
                w.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }))
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                if this
                    .listing_mut(pane)
                    .and_then(|l| l.filter.field.as_ref())
                    .is_some_and(|f| f.0.read(cx).focus_handle(cx).is_focused(w))
                {
                    return;
                }
                this.pane_key(e, w, cx);
                let Some(list) = this.listing_mut(pane) else {
                    return;
                };
                let m = e.keystroke.modifiers;
                if m.platform || m.control || m.alt {
                    return;
                }
                if matches!(e.keystroke.key.as_str(), "enter" | "return")
                    && let Some(action) = list.guest.as_ref().and_then(|g| g.default_action.clone())
                {
                    this.invoke_listing(id, Some(&action), true);
                    cx.stop_propagation();
                    return;
                }
                let key = match e.keystroke.key.as_str() {
                    "home" => "first",
                    "end" => "last",
                    "space" | "insert" => "mark",
                    "pageup" => "page-up",
                    "pagedown" => "page-down",
                    k @ ("left" | "right" | "up" | "down") => k,
                    _ => return,
                };
                if m.shift && key != "mark" {
                    list.move_cursor(&format!("mark-{key}"));
                } else {
                    list.move_cursor(key);
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(text(list.title.clone()))
                    .when(list.native_owner.is_some() && list.guest.is_none(), |s| {
                        s.child(text(list.path.clone()).text_color(p.muted))
                    })
                    .when(
                        details && list.guest.as_ref().is_some_and(|g| !g.parents.is_empty()),
                        |s| {
                            let label = if list.tree {
                                tr_static!("virtual-panel-render-listing-flat-list")
                            } else {
                                tr_static!("virtual-panel-render-listing-tree")
                            };
                            s.child(self.button(
                                ("tree", id),
                                label,
                                move |this, w, cx| {
                                    this.focus_pane(pane, w, cx);
                                    if let Some(list) = this.listing_mut(pane) {
                                        list.toggle_tree();
                                        this.save_listing_layout(pane);
                                    }
                                    cx.notify();
                                },
                                cx,
                            ))
                        },
                    )
                    .when(list.collection_id.is_some(), |s| {
                        s.child(self.button(
                            ("forget", id),
                            tr_static!("virtual-panel-render-listing-forget"),
                            move |this, w, cx| this.forget_collection(pane, w, cx),
                            cx,
                        ))
                    })
                    .child(self.button(
                        ("filter", id),
                        tr_static!("virtual-panel-render-listing-filter"),
                        move |this, w, cx| this.open_filter(pane, id, w, cx),
                        cx,
                    ))
                    .child(div().flex_1())
                    .when(details, |s| {
                        s.child(self.button(
                            ("columns", id),
                            tr_static!("virtual-panel-render-listing-columns"),
                            move |this, w, cx| {
                                this.focus_pane(pane, w, cx);
                                if let Some(l) = this.listing_mut(pane) {
                                    l.layout.editing = !l.layout.editing;
                                }
                                cx.notify()
                            },
                            cx,
                        ))
                    })
                    .children(
                        list.guest
                            .iter()
                            .flat_map(|g| {
                                std::iter::once((
                                    tr_static!("virtual-panel-render-listing-refresh").to_owned(),
                                    None,
                                ))
                                .chain(
                                    g.actions
                                        .iter()
                                        .map(|a| (a.label.clone(), Some(a.id.clone()))),
                                )
                            })
                            .enumerate()
                            .map(|(i, (label, action))| {
                                self.button(
                                    ("guest-action", i),
                                    label,
                                    move |this, w, cx| {
                                        this.focus_pane(pane, w, cx);
                                        this.invoke_listing(id, action.as_deref(), true)
                                    },
                                    cx,
                                )
                            }),
                    )
                    .children(
                        list.provider
                            .and_then(|p| p.references.as_ref())
                            .into_iter()
                            .flat_map(|binding| {
                                binding
                                    .schema
                                    .actions
                                    .iter()
                                    .map(move |a| (a, binding.provider.action(&a.id).unwrap()))
                            })
                            .enumerate()
                            .map(|(i, (action, intent))| {
                                self.button(
                                    ("listing-action", i),
                                    action.label.clone(),
                                    move |this, w, cx| {
                                        this.focus_pane(pane, w, cx);
                                        if this.panes[pane].tabs[this.panes[pane].active].id() == id
                                        {
                                            this.reference_action(intent, w, cx);
                                        }
                                    },
                                    cx,
                                )
                            }),
                    ),
            )
            .child(text(list.path.clone()).truncate().text_color(p.muted))
            .when(list.layout.editing, |s| {
                s.child(div().flex().flex_wrap().gap_1().children(
                    list.columns.iter().enumerate().map(|(i, (label, _))| {
                        self.button(
                            ("visibility", i),
                            format!(
                                "{} {label}",
                                if list.layout.hidden.contains(&i) {
                                    "○"
                                } else {
                                    "✓"
                                }
                            ),
                            move |this, _, cx| {
                                if let Some(l) = this.listing_mut(pane) {
                                    l.toggle_column(i);
                                    this.save_listing_layout(pane);
                                }
                                cx.notify()
                            },
                            cx,
                        )
                    }),
                ))
            })
            .when_some(list.filter.field.as_ref(), |s, (field, _)| {
                s.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .key_context("ListingFilter")
                                .on_action(cx.listener(
                                    move |this, action: &FilterAction, w, cx| {
                                        if *action == FilterAction::Close {
                                            this.close_filter(pane, w, cx)
                                        } else if let Some(l) = this.listing_mut(pane) {
                                            l.step_match(*action == FilterAction::Previous)
                                        }
                                        cx.stop_propagation();
                                        cx.notify()
                                    },
                                ))
                                .child(Input::new(field).aria_label(tr_static!(
                                    "virtual-panel-render-listing-filter-all-columns"
                                ))),
                        )
                        .child(format!("{} / {}", list.rows.len(), list.all_rows().len()))
                        .children(
                            [
                                (tr_static!("virtual-panel-render-listing-previous"), true),
                                (tr_static!("virtual-panel-render-listing-next"), false),
                            ]
                            .into_iter()
                            .map(|(label, back)| {
                                self.button(
                                    (label, id),
                                    label,
                                    move |this, w, cx| {
                                        if let Some(l) = this.listing_mut(pane) {
                                            l.step_match(back)
                                        }
                                        this.open_filter(pane, id, w, cx)
                                    },
                                    cx,
                                )
                            }),
                        )
                        .child(self.button(
                            ("clear-filter", id),
                            tr_static!("virtual-panel-render-listing-close"),
                            move |this, w, cx| this.close_filter(pane, w, cx),
                            cx,
                        )),
                )
            })
            .when(details, |s| s.child(header))
            .child(
                div()
                    .id("listing-body")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .when(self.active == pane, |s| s.track_focus(&self.focus))
                    .when(
                        list.file_panel()
                            || list.native_owner.is_some()
                            || !list.row_actions().is_empty(),
                        |s| {
                            s.key_context(crate::system_open::file_context(
                                pane,
                                list.focused_original().is_some()
                                    && list.rows.get(list.cursor).is_some_and(|r| r.folder),
                                false,
                                list.focused_original().and_then(|p| p.local()),
                                window,
                                cx,
                            ))
                        },
                    )
                    .when(
                        !list.file_panel()
                            && list.native_owner.is_none()
                            && list.row_actions().is_empty(),
                        |s| s.key_context("ExtensionPane"),
                    )
                    .relative()
                    .overflow_hidden()
                    .child(
                        canvas(
                            move |bounds, _, cx| {
                                let width: f32 = bounds.size.width.into();
                                let height: f32 = bounds.size.height.into();
                                let measured = PanelLayout::body(grid.presentation, width, height);
                                if (measured.rows, measured.columns) != (grid.rows, grid.columns) {
                                    let _ = view.update(cx, |this, cx| {
                                        if this.panes[pane].tabs[this.panes[pane].active].id() == id
                                            && let Some(l) = this.listing(pane)
                                            && l.mode == measured.presentation
                                        {
                                            l.grid.set(Some(measured));
                                            cx.notify();
                                        }
                                    });
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .on_scroll(cx.listener(move |this, event: &ScrollEvent, w, cx| {
                        let Some(pixels) = this.panel_scroll_delta(grid, event) else {
                            return;
                        };
                        if this.panes[pane].tabs[this.panes[pane].active].id() != id {
                            return;
                        }
                        cx.stop_propagation();
                        if this
                            .listing_mut(pane)
                            .is_some_and(|l| l.scroll_pixels(grid, pixels))
                        {
                            cx.notify();
                            w.refresh();
                        }
                    }))
                    .child(panel_grid(
                        grid,
                        viewport.top,
                        scroll_position,
                        list.rows.len(),
                        p,
                        |index| {
                            self.listing_row(
                                pane,
                                id,
                                PanelCell {
                                    layout: grid,
                                    top: viewport.top,
                                    index,
                                    active: self.active == pane,
                                    interactive: true,
                                    cursor: index == list.cursor,
                                },
                                list,
                                total,
                                cx,
                            )
                        },
                    )),
            )
            .child(
                text(if list.single() {
                    crate::tr!(
                        "virtual-panel-render-listing-items",
                        count = list.rows.len(),
                        detail = list.path.to_string()
                    )
                } else if list.guest.is_some() {
                    {
                        let mut status = crate::tr!(
                            "virtual-panel-render-listing-items-marked",
                            count = list.rows.len(),
                            marked = list.visible_marks()
                        );
                        if let Some(path) = list.focused_original() {
                            status.push_str(" · ");
                            status.push_str(&crate::display_name::display_name(&path.display()))
                        }
                        status
                    }
                } else if let Some(row) = list.rows.get(list.cursor)
                    && let Key::File(path) = &row.key
                {
                    crate::tr!(
                        "virtual-panel-render-listing-marked",
                        marked = list.visible_marks(),
                        detail = path.display().to_string()
                    )
                } else {
                    tr_static!("virtual-panel-render-listing-no-items").into()
                })
                .truncate()
                .text_color(p.muted),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Cell, Key, Listing, Row};
    use crate::archive::Location;
    fn fixture(rows: Vec<Row>) -> Listing {
        let mut l = Listing::empty();
        l.rows = rows;
        l
    }
    fn row(path: &str, size: u64) -> Row {
        Row {
            folder: false,
            key: Key::File(Location::Local(path.into())),
            cells: vec![Cell {
                text: size.to_string(),
                number: Some(size.into()),
            }],
        }
    }
    #[test]
    fn layout_round_trip_and_schema_isolation() {
        let db = crate::state_db::StateDb::temporary().unwrap();
        let mut l = fixture(vec![]);
        l.columns
            .extend([("Other".into(), 1.), ("Third".into(), 1.)]);
        l.toggle_column(1);
        l.resize(0, 75., 100.);
        l.sort_by(2);
        db.save_layout(&l.layout_key(), &l.snapshot_layout())
            .unwrap();
        let mut restored = fixture(vec![]);
        assert!(db.layout(&restored.layout_key()).unwrap().is_none());
        restored.columns = l.columns.clone();
        restored.apply_layout(db.layout(&restored.layout_key()).unwrap().unwrap());
        assert_eq!(restored.visible().collect::<Vec<_>>(), [0, 2]);
        assert!(restored.width(0) > restored.width(2));
        assert_eq!(restored.sort, Some((2, false)));
        restored.toggle_column(0);
        restored.toggle_column(2);
        assert_eq!(restored.visible().count(), 1);
    }
    #[test]
    fn filter_survives_refresh_and_wraps_without_losing_hidden_marks() {
        let mut l = fixture(vec![row("a", 10), row("b", 21), row("c", 22)]);
        l.select(0, true, false);
        l.select(1, false, false);
        l.filter_by("2");
        assert_eq!(l.visible_marks(), 0);
        l.step_match(true);
        assert_eq!(l.cursor, 1);
        l.step_match(false);
        assert_eq!(l.cursor, 0);
        l.refresh(vec![row("c", 22), row("a", 10), row("b", 21)]);
        assert_eq!(l.cursor, 1);
        l.filter_by("absent");
        assert!(l.rows.is_empty());
        l.filter_by("");
        assert_eq!(l.cursor, 2);
        assert_eq!(l.visible_marks(), 1);
    }
    #[test]
    fn numeric_sort_and_refresh_follow_identity_even_for_duplicate_names() {
        let mut list = fixture(vec![row("a/file", 12), row("b/file", 2)]);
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
        let mut list = fixture(vec![row("a", 1), row("b", 2)]);
        list.select(1, false, true);
        let mut other = list.duplicate();
        other.select(0, true, false);
        assert_eq!(other.marked.len(), 1);
        assert_eq!(list.visible_marks(), 2);
        assert_eq!(list.cursor, 1);
    }
    #[test]
    fn context_targets_only_the_clicked_identity_and_rechecks_refresh() {
        let make = |actions: serde_json::Value| {
            Listing::from_guest("e".into(),"c".into(),"t".into(),serde_json::from_value(serde_json::json!({"columns":[{"label":"A"}],"rows":[{"id":"a","cells":[1]},{"id":"b","cells":[2],"icon":"check","color":"foreground","actions":actions}]})).unwrap(),&Default::default()).unwrap()
        };
        let mut l = make(serde_json::json!([{"id":"toggle","label":"Toggle"}]));
        l.select(0, true, false);
        let key = Key::Guest("b".into());
        assert_eq!(l.style(&key).unwrap().icon.as_deref(), Some("check"));
        let event = l.context_event(&key, "toggle").unwrap();
        assert_eq!(event["selected"], serde_json::json!(["b"]));
        assert_eq!(event["focused"], "b");
        l.update_guest(make(serde_json::json!([])));
        assert!(l.context_event(&key, "toggle").is_none());
    }
    #[test]
    fn guest_selection_survives_reordering_and_schema_changes() {
        let make = |v| {
            Listing::from_guest(
                "example".into(),
                "list".into(),
                "List".into(),
                serde_json::from_value(v).unwrap(),
                &Default::default(),
            )
            .unwrap()
        };
        let mut list = make(
            serde_json::json!({"columns":[{"label":"Name"},{"label":"Score"}],"rows":[{"id":"a","cells":["same",12]},{"id":"b","cells":["same",-1.5]}]}),
        );
        list.select(0, true, false);
        list.sort_by(1);
        assert_eq!(list.cursor, 1);
        list.update_guest(make(serde_json::json!({"columns":[{"label":"Name"}],"rows":[{"id":"b","cells":["other"]},{"id":"a","cells":["same"]}]})));
        assert_eq!(
            list.event(Some("run")),
            serde_json::json!({"type":"action","id":"run","focused":"a","selected":["a"]})
        );
        assert!(list.sort.is_none());
    }
    #[test]
    fn file_rows_require_issued_references_and_deduplicate_transfers() {
        let path = Location::Local("original".into());
        let spec: dotdir_extension_host::VirtualPanel =
            serde_json::from_value(serde_json::json!({"columns":[{"label":"Name"}],"rows":[
                {"id":"first","cells":["alias"],"fileRef":"issued"},
                {"id":"second","cells":["other"],"fileRef":"issued"},
                {"id":"plain","cells":["original"]}
            ]}))
            .unwrap();
        let make = |files: &super::FileRefs| {
            Listing::from_guest(
                "ext".into(),
                "cmd".into(),
                "Files".into(),
                spec.clone(),
                files,
            )
        };
        assert!(make(&Default::default()).is_err());
        let mut list = make(&[("issued".into(), (path.clone(), false))].into()).unwrap();
        assert_eq!(list.focused_original(), Some(&path));
        list.move_cursor("select-all");
        assert_eq!(
            list.originals(true).collect::<Vec<_>>(),
            vec![(path, false)]
        );
        assert!(list.original(&list.rows[2].key).is_none());
        assert_eq!(
            list.event(None)["selected"],
            serde_json::json!(["first", "second", "plain"])
        );
    }
    #[test]
    fn file_grid_round_trips_partial_pages_and_virtual_cursor() {
        use crate::model::{PanelLayout, Presentation};
        for mode in [
            Presentation::Brief,
            Presentation::Icons,
            Presentation::Details,
        ] {
            let grid = PanelLayout::new(mode, 742., 375.);
            for len in 0..110 {
                let top = usize::saturating_sub(len, grid.rows * grid.columns);
                let mut seen = Vec::new();
                for line in 0..grid.rows {
                    for col in 0..grid.columns {
                        let i = top + grid.cell_index(line, col);
                        if i < len {
                            seen.push(i);
                        }
                    }
                }
                seen.sort();
                assert_eq!(seen, (top..len).collect::<Vec<_>>());
            }
            let mut list = fixture((0..100).map(|i| row(&i.to_string(), i)).collect());
            list.mode = mode;
            list.grid.set(Some(grid));
            list.move_cursor("down");
            assert_eq!(
                list.cursor,
                if mode == Presentation::Icons {
                    grid.columns
                } else {
                    1
                }
            );
            list.move_cursor("right");
            assert_eq!(
                list.cursor,
                match mode {
                    Presentation::Icons => grid.columns + 1,
                    Presentation::Brief => grid.rows + 1,
                    _ => 1,
                }
            );
            let mut restored = fixture(vec![]);
            restored.apply_layout(list.snapshot_layout());
            assert_eq!(restored.mode, mode);
        }
    }

    #[test]
    fn provider_scroll_snaps_reveals_and_clamps_after_refresh() {
        use crate::model::{PanelLayout, Presentation};
        for mode in [
            Presentation::Brief,
            Presentation::Icons,
            Presentation::Details,
        ] {
            let g = PanelLayout::body(mode, 742., 375.);
            let mut l = fixture((0..101).map(|i| row(&i.to_string(), i)).collect());
            l.mode = mode;
            l.grid.set(Some(g));
            let stride = if mode == Presentation::Icons {
                g.columns
            } else {
                1
            };
            assert!(!l.scroll_pixels(g, g.cell_height * 0.3));
            assert!(l.scroll_pixels(g, g.cell_height * 0.3));
            assert_eq!((l.cursor, l.viewport().top), (stride, stride));
            assert!(l.move_cursor("last"));
            assert_eq!(l.cursor, 100);
            let max_top = 101usize.div_ceil(stride) * stride - g.rows * g.columns;
            assert_eq!(l.viewport().top, max_top);
            let resized = PanelLayout::body(mode, 900., 580.);
            l.grid.set(Some(resized));
            l.reveal();
            assert!(l.viewport().top + resized.rows * resized.columns > l.cursor);
            l.refresh(vec![row("100", 100)]);
            assert_eq!((l.cursor, l.viewport().top), (0, 0));
            assert!(!l.scroll_pixels(resized, 100.));
        }
    }
    #[test]
    fn brief_provider_moves_a_whole_column_at_the_edge() {
        use crate::model::{PanelLayout, Presentation};
        let mut l = fixture((0..21).map(|i| row(&i.to_string(), i)).collect());
        l.mode = Presentation::Brief;
        l.grid.set(Some(PanelLayout::body(l.mode, 500., 105.)));
        for _ in 0..2 {
            l.move_cursor("right");
        }
        assert_eq!((l.cursor, l.viewport().top), (8, 4));
        for _ in 0..2 {
            l.move_cursor("left");
        }
        assert_eq!((l.cursor, l.viewport().top), (0, 0));
    }
    #[test]
    fn guest_tree_sorts_by_value_and_keeps_orphans_and_cycles_once() {
        let make = |parent: &str| {
            Listing::from_guest(
                "e".into(),
                "c".into(),
                "t".into(),
                serde_json::from_value(serde_json::json!({
                    "columns":[{"label":"Name"},{"label":"Count","hidden":true}],
                    "rows":[{"id":"a","cells":["parent",99],"parentId":parent},
                        {"id":"b","cells":["ten",{"value":10,"text":"10 kg"}],"parentId":"a"},
                        {"id":"c","cells":["two",{"value":2,"text":"2 kg"}],"parentId":"a"}]
                }))
                .unwrap(),
                &Default::default(),
            )
            .unwrap()
        };
        let mut l = make("missing");
        assert_eq!(l.visible().count(), 1);
        l.select(1, true, false);
        l.sort_by(1);
        l.toggle_tree();
        assert_eq!(l.depths, [0, 1, 1]);
        assert_eq!(l.rows[1].cells[1].text, "2 kg");
        assert_eq!(l.cursor, 2);
        l.filter_by("ten");
        assert_eq!(l.depths, [0]);
        l.filter_by("");
        l.update_guest(make("b"));
        assert_eq!(l.rows.len(), 3);
        assert_eq!(l.event(None)["focused"], "b");
        assert_eq!(l.visible_marks(), 1);
    }
}
