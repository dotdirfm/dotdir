//! A collection owns references only. File operations always receive original locations.
use super::*;
use crate::virtual_panel::{Cell, Key, Listing, PanelAction, Provider, Row};
use std::collections::HashSet;

static TEMP: Provider = Provider {
    title: "Temporary Panel",
    columns: &[("Name", 0.32), ("Kind", 0.16), ("Original path", 0.52)],
    actions: &[
        PanelAction {
            label: "Save As…",
            run: |a, _, w, c| a.run("temp-save", w, c),
        },
        PanelAction {
            label: "Open…",
            run: |a, _, w, c| a.run("temp-open", w, c),
        },
        PanelAction {
            label: "Reveal original",
            run: |a, _, w, c| a.run("temp-reveal", w, c),
        },
        PanelAction {
            label: "Remove references",
            run: |a, _, w, c| a.run("trash", w, c),
        },
    ],
};
impl Listing {
    pub(crate) fn temporary(&self) -> bool {
        self.is_provider(&TEMP)
    }
    fn collection() -> Self {
        Listing::new(
            &TEMP,
            "temp://  ·  F5 adds references. Delete removes references only.".into(),
            vec![],
        )
    }
    fn collect_paths(&mut self, entries: impl IntoIterator<Item = (Location, bool)>) {
        let mut seen: HashSet<_> = self.all_rows().iter().map(|r| r.key.clone()).collect();
        let mut rows = self.all_rows().to_vec();
        for (path, folder) in entries {
            let key = Key::File(path.clone());
            if !seen.insert(key.clone()) {
                continue;
            }
            let missing = path
                .local()
                .is_some_and(|p| matches!(p.try_exists(), Ok(false)));
            let kind = if missing {
                "Missing"
            } else if folder {
                "Folder"
            } else {
                "File"
            };
            let display =
                |s: String| Cell::from(crate::display_name::display_name(&s).into_owned());
            rows.push(Row {
                key,
                folder,
                cells: vec![
                    display(path.label()),
                    Cell::from(kind.to_owned()),
                    display(path.display()),
                ],
            });
        }
        self.refresh(rows);
    }
    pub(crate) fn originals(&self, selected: bool) -> impl Iterator<Item = (Location, bool)> + '_ {
        let mut seen = HashSet::new();
        let marked = self.visible_marks() > 0;
        (if selected {
            self.rows.as_slice()
        } else {
            self.all_rows()
        })
        .iter()
        .enumerate()
        .filter(move |(i, r)| {
            !selected
                || if !marked {
                    *i == self.cursor
                } else {
                    self.marked.contains(&r.key)
                }
        })
        .filter_map(move |(_, r)| {
            let path = self.original(&r.key)?;
            seen.insert(path).then(|| (path.clone(), r.folder))
        })
    }
    fn entries(&self) -> Vec<(SavedLocation, bool)> {
        self.originals(false)
            .map(|(p, d)| (SavedLocation::from(&p), d))
            .collect()
    }
    pub(crate) fn load_named(db: &crate::state_db::StateDb, id: i64) -> anyhow::Result<Self> {
        let (name, entries) = db.collection(id)?;
        let mut l = Self::restored_collection(entries);
        l.collection_id = Some(id);
        l.title = name;
        Ok(l)
    }
    pub(crate) fn saved_collection(&self) -> SavedTab {
        if let Some(id) = self.collection_id {
            return SavedTab::NamedCollection { id };
        }
        SavedTab::Temporary {
            entries: self.entries(),
        }
    }
    pub(crate) fn restored_collection(entries: Vec<(SavedLocation, bool)>) -> Self {
        let mut list = Self::collection();
        list.collect_paths(entries.into_iter().filter_map(|(p, d)| {
            Some((
                match p {
                    SavedLocation::Local(path) => Location::Local(path),
                    other => other.restore_file(&ARCHIVE_FORMATS)?,
                },
                d,
            ))
        }));
        list
    }
    fn remove_refs(&mut self, paths: &HashSet<Location>) {
        self.refresh(
            self.all_rows()
                .iter()
                .filter(|r| self.original(&r.key).is_none_or(|p| !paths.contains(p)))
                .cloned()
                .collect(),
        );
        if let Some(g) = &mut self.guest {
            g.files.retain(|_, (_, p, _)| !paths.contains(p));
        }
    }
}
impl DotDir {
    pub(super) fn name_collection(
        &mut self,
        name: &str,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let l = self
            .temp(self.active)
            .context("Open a temporary panel first")?;
        let id = self
            .workspace
            .panel_db(|db| db.create_collection(name, &l.entries()))?;
        let l = self.listing_mut(self.active).unwrap();
        l.collection_id = Some(id);
        l.title = name.into();
        self.persist(cx);
        cx.notify();
        Ok(())
    }
    pub(super) fn open_collection(&mut self, id: i64, w: &mut Window, cx: &mut Context<Self>) {
        for pane in [self.active, 1 - self.active] {
            if let Some(i) = self.panes[pane].tabs.iter().position(|t| {
                matches!(&t.content, TabContent::Listing { snapshot, .. } if snapshot.collection_id == Some(id))
            }) {
                self.set_tab(pane, i, w, cx);
                return;
            }
        }
        match self.workspace.panel_db(|db| Listing::load_named(db, id)) {
            Ok(snapshot) => {
                let id = self.id();
                let pane = self.active;
                self.panes[pane]
                    .tabs
                    .push(Tab::new(TabContent::Listing { id, snapshot }));
                self.set_tab(pane, self.panes[pane].tabs.len() - 1, w, cx);
            }
            Err(e) => self.error(e, cx),
        }
    }
    fn pick_collection(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let names = match self.workspace.panel_db(|db| db.collections()) {
            Ok(v) if v.is_empty() => {
                self.status = "No saved collections. Use Save As in a temporary panel.".into();
                cx.notify();
                return;
            }
            Ok(v) => v,
            Err(e) => {
                self.error(e, cx);
                return;
            }
        };
        let (ids, items) = names
            .into_iter()
            .map(|(id, label)| {
                (
                    id,
                    extension_adapter::QuickPickItem {
                        label,
                        description: None,
                        detail: None,
                        separator: false,
                    },
                )
            })
            .unzip();
        self.show_modal(
            Modal::QuickPick {
                request: extension_adapter::QuickPick {
                    title: Some("Open Saved Collection".into()),
                    place_holder: None,
                    items,
                    match_on_description: false,
                    match_on_detail: false,
                },
                action: QuickPickAction::Collections(ids),
            },
            w,
            cx,
        )
    }
    fn apply_collection(&mut self, id: i64, rows: Option<&[Row]>, cx: &mut Context<Self>) {
        let mut changed = false;
        for tab in self.panes.iter_mut().flat_map(|p| &mut p.tabs) {
            if let TabContent::Listing { snapshot: l, .. } = &mut tab.content
                && l.collection_id == Some(id)
            {
                if let Some(rows) = rows {
                    l.refresh(rows.to_vec())
                } else {
                    l.collection_id = None;
                    l.title = TEMP.title.into()
                }
                changed = true;
            }
        }
        if changed {
            self.persist(cx);
            cx.notify()
        }
    }
    pub(super) fn sync_collection(
        &mut self,
        id: i64,
        rows: Option<&[Row]>,
        cx: &mut Context<Self>,
    ) {
        self.apply_collection(id, rows, cx);
        for window in self.workspace.other_windows(self.window_id) {
            let _ = window.update(cx, |other, cx| other.apply_collection(id, rows, cx));
        }
    }
    fn store_collection(&mut self, tab: u64, cx: &mut Context<Self>) {
        let Some((p, t)) = self.tab_position(tab) else {
            return;
        };
        let TabContent::Listing { snapshot: l, .. } = &self.panes[p].tabs[t].content else {
            return;
        };
        let Some(id) = l.collection_id else { return };
        match self
            .workspace
            .panel_db(|db| db.update_collection(id, &l.entries()))
        {
            Ok(()) => {
                let rows = l.all_rows().to_vec();
                self.sync_collection(id, Some(&rows), cx)
            }
            Err(e) => {
                self.sync_collection(id, None, cx);
                self.error(
                    format!(
                        "Could not save collection. References remain in the temporary panel. {e}"
                    ),
                    cx,
                )
            }
        }
    }
    pub(crate) fn forget_collection(
        &mut self,
        pane: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(l) = self.temp(pane)
            && let Some(id) = l.collection_id
        {
            let name = l.title.clone();
            let message = format!(
                "Enter “{name}” to remove the saved list. Open panels keep their references. Original files are unchanged."
            );
            self.prompt(
                PromptKind::ForgetCollection(id, name),
                "Forget saved collection",
                message,
                String::new(),
                w,
                cx,
            )
        }
    }
    pub(crate) fn file_listing(&self, pane: usize) -> Option<&Listing> {
        let panel = &self.panes[pane];
        match &panel.tabs.get(panel.active)?.content {
            TabContent::Listing { snapshot, .. } if snapshot.file_panel() => Some(snapshot),
            _ => None,
        }
    }
    pub(crate) fn temp(&self, pane: usize) -> Option<&Listing> {
        let panel = &self.panes[pane];
        match &panel.tabs.get(panel.active)?.content {
            TabContent::Listing { snapshot, .. } if snapshot.temporary() => Some(snapshot),
            _ => None,
        }
    }
    pub(crate) fn open_temp(&mut self, pane: usize, w: &mut Window, cx: &mut Context<Self>) {
        let id = self.id();
        let tabs = &mut self.panes[pane].tabs;
        tabs.push(Tab::new(TabContent::Listing {
            id,
            snapshot: Listing::collection(),
        }));
        self.set_tab(pane, self.panes[pane].tabs.len() - 1, w, cx);
    }
    pub(crate) fn collect_into(
        &mut self,
        pane: usize,
        entries: Vec<(Location, bool)>,
        cx: &mut Context<Self>,
    ) {
        if self.has_dialog() {
            return;
        }
        if let Some(list) = self.listing_mut(pane).filter(|l| l.temporary()) {
            list.collect_paths(entries);
            self.store_collection(self.panes[pane].tabs[self.panes[pane].active].id(), cx);
            self.persist(cx);
            cx.notify();
        }
    }
    pub(super) fn forget_moved(&mut self, sources: &[Location], cx: &mut Context<Self>) {
        if sources.is_empty() {
            return;
        }
        let mut named = std::collections::HashMap::new();
        let mut changed = false;
        for panel in &mut self.panes {
            for tab in &mut panel.tabs {
                if let TabContent::Listing {
                    snapshot,
                    id: tab_id,
                } = &mut tab.content
                    && snapshot.file_panel()
                {
                    let paths = snapshot
                        .originals(false)
                        .filter(|(p, _)| sources.iter().any(|source| p.is_within(source)))
                        .map(|(p, _)| p)
                        .collect::<HashSet<_>>();
                    if !paths.is_empty() {
                        snapshot.remove_refs(&paths);
                        if let Some(id) = snapshot.collection_id {
                            named.insert(id, *tab_id);
                        }
                        changed = true;
                    }
                }
            }
        }
        for id in named.into_values() {
            self.store_collection(id, cx)
        }
        if changed {
            self.persist(cx);
            cx.notify();
        }
    }
    pub(super) fn send_results_to_temp(
        &mut self,
        pane: usize,
        all: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(TabContent::References(page)) = self.panes[pane]
            .tabs
            .get(self.panes[pane].active)
            .map(|t| &t.content)
        else {
            return false;
        };
        if !page.has_results() {
            return true;
        }
        let entries = page.matching_files(all, cx);
        if entries.is_empty() {
            return true;
        }
        self.focus_pane(pane, w, cx);
        let other = 1 - pane;
        if self.temp(other).is_none() {
            self.open_temp(other, w, cx);
            self.focus_pane(pane, w, cx);
        }
        self.collect_into(other, entries, cx);
        true
    }
    pub(super) fn temp_command(
        &mut self,
        id: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pane = self.active;
        let other = 1 - pane;
        if id == "temp-open" {
            self.pick_collection(w, cx);
            return true;
        }
        if id == "temp-save" {
            self.prompt(
                PromptKind::SaveCollection,
                "Save collection as",
                "Only references are saved. Changes to this collection are saved automatically."
                    .into(),
                String::new(),
                w,
                cx,
            );
            return true;
        }
        if id == "temp-new" {
            self.open_temp(pane, w, cx);
            return true;
        }
        if id == "temp-send"
            || matches!(id, "copy" | "copy-cursor")
                && self.temp(other).is_some()
                && self.directory(pane).is_some()
        {
            if self.send_results_to_temp(pane, false, w, cx) {
                return true;
            }
            let Some(dir) = self.directory(pane) else {
                return true;
            };
            let entries = if id == "copy-cursor" {
                dir.focused()
                    .filter(|e| !e.parent)
                    .cloned()
                    .into_iter()
                    .collect()
            } else {
                dir.selected()
            };
            if self.temp(other).is_none() {
                self.open_temp(other, w, cx);
                self.focus_pane(pane, w, cx);
            }
            self.collect_into(
                other,
                entries.into_iter().map(|e| (e.path, e.directory)).collect(),
                cx,
            );
            return true;
        }
        let Some(list) = self.file_listing(pane) else {
            return false;
        };
        let Some(row) = list.rows.get(list.cursor) else {
            return false;
        };
        if id == "open"
            && let Some(action) = list.guest.as_ref().and_then(|g| g.default_action.clone())
        {
            let panel = &self.panes[pane];
            self.invoke_listing(panel.tabs[panel.active].id(), Some(&action), true);
            return true;
        }
        let Some(path) = list.original(&row.key).cloned() else {
            return false;
        };
        let folder = row.folder;
        let sources: Vec<_> = list.originals(true).map(|(p, _)| p).collect();
        match id {
            "trash" | "delete-permanently" => {
                if !list.temporary() {
                    return true;
                }
                self.listing_mut(pane)
                    .unwrap()
                    .remove_refs(&sources.into_iter().collect());
                self.store_collection(self.panes[pane].tabs[self.panes[pane].active].id(), cx);
                self.persist(cx);
                cx.notify();
            }
            "copy" | "move" => {
                if self.temp(other).is_some() {
                    if id == "copy" {
                        let entries = list.originals(true).collect();
                        self.collect_into(other, entries, cx);
                    }
                    return true;
                }
                let Some(dest) = self.directory(other).map(|d| d.path.clone()) else {
                    return true;
                };
                let Some(from) = sources.first().and_then(Location::parent) else {
                    return true;
                };
                if let Err(e) = self.drop_files(&sources, &from, dest, id == "move", w, cx) {
                    self.report_error("Could Not Transfer Files", &e, cx);
                }
            }
            "open-system" => self.open_system_location(&path, false, w, cx),
            "temp-reveal" => {
                if let Some(parent) = path.parent() {
                    self.navigate(other, parent, w, cx);
                    if let Some(d) = self.directory_mut(other) {
                        if let Some(i) = d.entries.iter().position(|e| e.path == path) {
                            d.cursor = i;
                        } else {
                            d.restore_name = Some(path.label());
                        }
                    }
                    self.reveal_column(other, false);
                    cx.notify();
                }
            }
            "open" | "view" | "edit" => {
                if folder {
                    self.navigate(pane, path, w, cx)
                } else {
                    self.open_document_into(
                        pane,
                        path,
                        id != "edit",
                        FileTab::Preview {
                            after: self.preview_origin(pane),
                        },
                        w,
                        cx,
                    )
                }
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Listing, Location, SavedTab};
    #[test]
    fn removing_references_leaves_originals_and_other_collections_intact() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("original");
        std::fs::write(&file, "before").unwrap();
        let path = Location::Local(file.clone());
        let mut list = Listing::collection();
        list.collect_paths([(path.clone(), false), (path.clone(), false)]);
        assert_eq!(list.rows.len(), 1);
        let other = list.duplicate();
        let original = list.originals(true).next().unwrap().0;
        std::fs::write(original.local().unwrap(), "after").unwrap();
        list.remove_refs(&[path].into_iter().collect());
        assert!(list.rows.is_empty());
        assert_eq!(other.rows.len(), 1);
        assert_eq!(std::fs::read_to_string(file).unwrap(), "after");
    }
    #[test]
    fn hidden_references_survive_edits_but_are_excluded_from_operations() {
        let mut l = Listing::collection();
        let a = Location::Local("/one/alpha".into());
        let b = Location::Local("/two/bravo".into());
        l.collect_paths([(a.clone(), false), (b.clone(), false)]);
        l.marked.insert(crate::virtual_panel::Key::File(a.clone()));
        l.filter_by("BRAVO");
        assert_eq!(l.originals(true).collect::<Vec<_>>(), [(b.clone(), false)]);
        l.remove_refs(&[b].into_iter().collect());
        assert!(l.rows.is_empty());
        assert_eq!(l.originals(false).next(), Some((a, false)));
    }
    #[test]
    fn named_lists_reopen_independently_and_only_store_references() {
        use crate::state_db::StateDb;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let file = dir.path().join("original");
        std::fs::write(&file, "before").unwrap();
        let mut l = Listing::collection();
        l.collect_paths([(Location::Local(file.clone()), false)]);
        l.filter_by("no match");
        let db = StateDb::open(&path).unwrap();
        let a = db.create_collection(" Alpha ", &l.entries()).unwrap();
        let b = db.create_collection("Beta", &l.entries()).unwrap();
        assert!(db.create_collection("Alpha", &[]).is_err());
        assert!(db.create_collection(" ", &[]).is_err());
        db.update_collection(b, &[]).unwrap();
        drop(db);
        std::fs::write(&file, "after").unwrap();
        let db = StateDb::open(&path).unwrap();
        assert_eq!(
            db.collections().unwrap(),
            [(a, "Alpha".into()), (b, "Beta".into())]
        );
        let reopened = Listing::load_named(&db, a).unwrap();
        assert!(matches!(reopened.saved_collection(),SavedTab::NamedCollection{id} if id==a));
        assert_eq!(reopened.entries(), l.entries());
        assert!(Listing::load_named(&db, b).unwrap().rows.is_empty());
        db.delete_collection(a).unwrap();
        assert!(Listing::load_named(&db, a).is_err());
        assert_ne!(db.create_collection("Alpha", &[]).unwrap(), a);
        assert_eq!(std::fs::read_to_string(file).unwrap(), "after");
    }
    #[test]
    fn session_round_trip_keeps_missing_paths_and_same_named_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut list = Listing::collection();
        let entries =
            ["one/file", "two/file"].map(|name| (Location::Local(dir.path().join(name)), false));
        list.collect_paths(entries.clone());
        let json = serde_json::to_vec(&list.saved_collection()).unwrap();
        let SavedTab::Temporary { entries: stored } = serde_json::from_slice(&json).unwrap() else {
            panic!()
        };
        let mut restored = Listing::restored_collection(stored);
        assert_eq!(restored.originals(false).collect::<Vec<_>>(), entries);
        assert_eq!(restored.rows[0].cells[1].text, "Missing");
        restored.move_cursor("down");
        assert_eq!(restored.originals(true).next().unwrap(), entries[1]);
        restored.move_cursor("mark");
        restored.move_cursor("up");
        assert_eq!(restored.originals(true).next().unwrap(), entries[1]);
    }
}
