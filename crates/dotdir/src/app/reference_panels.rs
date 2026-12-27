//! A collection owns references only. File operations always receive original locations.
use super::*;
use crate::virtual_panel::{Key, Listing, Row};
use dotdir_provider_api::panel::references::{self, Action, Edit, Handle};
use dotdir_temporary_panel::collections::{Checkpoint, Collections, checkpoint};
use std::collections::{HashMap, HashSet};

// The table lives for one edit. Only the host can turn a returned handle
// into an original (including an archive member or a remote location).
#[derive(Default)]
struct Handles {
    ids: HashMap<Location, Handle>,
    originals: Vec<(Location, bool)>,
}
impl Handles {
    fn issue(&mut self, path: Location, folder: bool) -> Handle {
        *self.ids.entry(path.clone()).or_insert_with(|| {
            let handle = Handle(self.originals.len());
            self.originals.push((path, folder));
            handle
        })
    }
    fn resolve(self, rows: Vec<references::Row>, columns: usize) -> anyhow::Result<Vec<Row>> {
        let mut seen = HashSet::new();
        rows.into_iter()
            .map(|r| {
                let (path, folder) = self
                    .originals
                    .get(r.handle.0)
                    .context("Unknown file reference")?;
                anyhow::ensure!(
                    seen.insert(r.handle) && r.cells.len() == columns,
                    "Invalid file-reference row"
                );
                Ok(Row {
                    key: Key::File(path.clone()),
                    folder: *folder,
                    cells: r.cells.into_iter().map(Into::into).collect(),
                })
            })
            .collect()
    }
}
enum Change {
    Add(Vec<(Location, bool)>),
    Restore(Vec<(Location, bool)>),
    Remove(HashSet<Location>),
}
impl Listing {
    fn collection() -> Self {
        Self::reference_panel(&crate::bundled::TEMPORARY)
    }
    fn change_references(&mut self, change: Change) -> anyhow::Result<()> {
        let binding = self
            .provider
            .and_then(|m| m.references.as_ref())
            .context("Not a reference panel")?;
        let mut table = Handles::default();
        let current = self
            .all_rows()
            .iter()
            .map(|r| {
                let path = self.original(&r.key).context("Missing file reference")?;
                Ok(references::Row {
                    handle: table.issue(path.clone(), r.folder),
                    cells: r.cells.iter().map(|c| c.text.clone()).collect(),
                })
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        let restore = matches!(change, Change::Restore(_));
        let edit = match change {
            Change::Remove(paths) => Edit::Remove(
                paths
                    .iter()
                    .filter_map(|p| table.ids.get(p).copied())
                    .collect(),
            ),
            Change::Add(entries) | Change::Restore(entries) => {
                let display = |s: String| crate::display_name::display_name(&s).into_owned();
                let entries = entries
                    .into_iter()
                    .map(|(path, directory)| references::Entry {
                        name: display(path.label()),
                        display_path: display(path.display()),
                        missing: path
                            .local()
                            .is_some_and(|p| matches!(p.try_exists(), Ok(false))),
                        directory,
                        handle: table.issue(path, directory),
                    })
                    .collect();
                if restore {
                    Edit::Restore(entries)
                } else {
                    Edit::Add(entries)
                }
            }
        };
        let rows = binding.provider.update(current, edit);
        let rows = table.resolve(rows, binding.schema.columns.len())?;
        self.refresh(rows);
        Ok(())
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
        let mut l = Self::restored_collection(entries)?;
        l.collection_id = Some(id);
        l.title = name;
        Ok(l)
    }
    pub(crate) fn saved_collection(&self) -> SavedTab {
        match checkpoint(self.collection_id, || self.entries()) {
            Checkpoint::Named(id) => SavedTab::NamedCollection { id },
            Checkpoint::Inline(entries) => SavedTab::Temporary { entries },
        }
    }
    pub(crate) fn restored_collection(entries: Vec<(SavedLocation, bool)>) -> anyhow::Result<Self> {
        let mut list = Self::collection();
        let restored = entries
            .into_iter()
            .filter_map(|(p, d)| {
                Some((
                    match p {
                        SavedLocation::Local(path) => Location::Local(path),
                        other => other.restore_file(&ARCHIVE_FORMATS)?,
                    },
                    d,
                ))
            })
            .collect();
        list.change_references(Change::Restore(restored))?;
        Ok(list)
    }
    fn remove_refs(&mut self, paths: HashSet<Location>) -> anyhow::Result<()> {
        if self.accepts_references() {
            return self.change_references(Change::Remove(paths));
        }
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
        Ok(())
    }
}
impl DotDir {
    pub(crate) fn reference_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.temp(self.active).is_none() {
            return;
        }
        match action {
            Action::SaveAs => self.run("temp-save", w, cx),
            Action::OpenCollection => self.run("temp-open", w, cx),
            Action::Reveal => self.run("temp-reveal", w, cx),
            // Never route reference deletion through a filesystem command.
            Action::RemoveReferences => self.remove_selected_references(cx),
        }
    }
    fn remove_selected_references(&mut self, cx: &mut Context<Self>) {
        let pane = self.active;
        let Some(list) = self.listing_mut(pane).filter(|l| l.accepts_references()) else {
            return;
        };
        let paths = list.originals(true).map(|(p, _)| p).collect();
        if let Err(e) = list.remove_refs(paths) {
            self.error(e, cx);
            return;
        }
        self.store_collection(self.panes[pane].tabs[self.panes[pane].active].id(), cx);
        self.persist(cx);
        cx.notify();
    }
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
                self.status =
                    tr_static!("reference-panels-pick-collection-no-saved-collections-use-save-as")
                        .into();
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
                    title: Some(
                        tr_static!("reference-panels-pick-collection-open-saved-collection").into(),
                    ),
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
                    l.title = l.provider.map_or("", |p| p.name()).into()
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
                self.error(crate::tr!("collection-save-failed", e = e.to_string()), cx)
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
            let message = crate::tr!(
                "reference-panels-forget-collection-enter-to-remove-the",
                name = name.to_string()
            );
            self.prompt(
                PromptKind::ForgetCollection(id, name),
                tr_static!("reference-panels-forget-collection-forget-saved-collection"),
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
            TabContent::Listing { snapshot, .. } if snapshot.accepts_references() => Some(snapshot),
            _ => None,
        }
    }
    fn open_temp(&mut self, pane: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.open_reference_panel(pane, &crate::bundled::TEMPORARY, w, cx)
    }
    pub(super) fn open_reference_panel(
        &mut self,
        pane: usize,
        provider: &'static crate::bundled::Linked,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.id();
        let tabs = &mut self.panes[pane].tabs;
        tabs.push(Tab::new(TabContent::Listing {
            id,
            snapshot: Listing::reference_panel(provider),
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
        if let Some(list) = self.listing_mut(pane).filter(|l| l.accepts_references()) {
            if let Err(e) = list.change_references(Change::Add(entries)) {
                self.error(e, cx);
                return;
            }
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
        let mut failure = None;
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
                        if let Err(e) = snapshot.remove_refs(paths) {
                            failure = Some(e);
                            continue;
                        }
                        if let Some(id) = snapshot.collection_id {
                            named.insert(id, *tab_id);
                        }
                        changed = true;
                    }
                }
            }
        }
        if let Some(e) = failure {
            self.error(e, cx);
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
                tr_static!("reference-panels-temp-command-save-collection-as"),
                tr_static!("reference-panels-temp-command-only-references-are-saved-changes-to")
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
                self.remove_selected_references(cx);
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
                    self.report_error(
                        tr_static!("reference-panels-temp-command-could-not-transfer-files"),
                        &e,
                        cx,
                    );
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
                        if matches!(id, "view" | "edit") {
                            FileTab::FromPanel {
                                source: self.panes[pane].tabs[self.panes[pane].active].id(),
                            }
                        } else {
                            FileTab::Preview {
                                after: self.preview_origin(pane),
                            }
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
    use super::{Change, Collections, Listing, Location, SavedTab};
    impl Listing {
        fn collect_paths(&mut self, entries: impl IntoIterator<Item = (Location, bool)>) {
            self.change_references(Change::Add(entries.into_iter().collect()))
                .unwrap()
        }
    }
    #[test]
    fn host_rejects_unissued_and_duplicate_handles() {
        use super::{Handle, Handles, references::Row};
        let row = || Row {
            handle: Handle(0),
            cells: vec!["/other".into()],
        };
        assert!(Handles::default().resolve(vec![row()], 1).is_err());
        let mut table = Handles::default();
        table.issue(Location::Local("/original".into()), false);
        assert!(table.resolve(vec![row(), row()], 1).is_err());
    }
    #[test]
    fn bundled_collection_uses_the_manifest_and_retains_focus_on_add() {
        let mut list = Listing::collection();
        assert_eq!(list.provider.unwrap().id(), "dotdir.temporary-panel");
        assert!(list.accepts_references() && list.guest.is_none() && list.native_owner.is_none());
        let paths = ["/a", "/b", "/c"].map(|p| Location::Local(p.into()));
        list.collect_paths(paths[..2].iter().cloned().map(|p| (p, false)));
        list.move_cursor("down");
        list.collect_paths(paths.iter().cloned().map(|p| (p, false)));
        assert_eq!(list.rows.len(), 3);
        assert_eq!(list.focused_original(), Some(&paths[1]));
        list.remove_refs([paths[1].clone()].into()).unwrap();
        assert_eq!(list.focused_original(), Some(&paths[2]));
    }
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
        list.remove_refs([path].into_iter().collect()).unwrap();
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
        l.remove_refs([b].into_iter().collect()).unwrap();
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
        assert!(db.delete_collection(a, "Alpha", "Beta").is_err());
        assert!(db.delete_collection(a, "Beta", "Beta").is_err());
        assert!(db.collection(a).is_ok());
        db.delete_collection(a, "Alpha", " Alpha ").unwrap();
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
        let mut restored = Listing::restored_collection(stored).unwrap();
        assert_eq!(restored.originals(false).collect::<Vec<_>>(), entries);
        assert_eq!(
            restored.rows[0].cells[1].text,
            match dotdir_i18n::locale() {
                "ru" => "Отсутствует",
                "zh-CN" => "缺失",
                _ => "Missing",
            }
        );
        restored.move_cursor("down");
        assert_eq!(restored.originals(true).next().unwrap(), entries[1]);
        restored.move_cursor("mark");
        restored.move_cursor("up");
        assert_eq!(restored.originals(true).next().unwrap(), entries[1]);
    }
}
