use crate::{
    app::{DotDir, Tab, TabContent},
    virtual_panel::{Cell, Key, Listing, PanelAction, Provider, Row},
};
use gpui_kit::{Context, Window};

pub(crate) const TITLE: &str = "Selection Inspector";
pub(crate) const SUMMARY_TITLE: &str = "Selection: Show Summary";
pub(crate) const INSPECT: &str = "selection.inspect";
pub(crate) const SUMMARY: &str = "selection.summary";

static PROVIDER: Provider = Provider {
    title: TITLE,
    columns: &[("Name", 0.5), ("Kind", 0.25), ("Size", 0.25)],
    actions: &[PanelAction {
        label: "Refresh selection",
        run: |app, pane, _, cx| app.refresh_selection_inspector(pane, cx),
    }],
};
impl DotDir {
    pub(crate) fn selection_snapshot(&self) -> Listing {
        let (pane, entries) = self.extension_selection();
        let location = self.pane_location(pane);
        let path = location
            .local()
            .map_or_else(|| location.display(), crate::archive::display_local_path);
        Listing::new(
            &PROVIDER,
            path,
            entries
                .into_iter()
                .map(|entry| Row {
                    key: Key::File(entry.path),
                    folder: entry.directory,
                    cells: vec![
                        crate::display_name::display_name(&entry.name)
                            .into_owned()
                            .into(),
                        String::from(if entry.directory { "Folder" } else { "File" }).into(),
                        Cell::number(entry.size, entry.size.to_string()),
                    ],
                })
                .collect(),
        )
    }

    pub(crate) fn open_selection_inspector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let snapshot = self.selection_snapshot();
        let existing = self.panes.iter().enumerate().find_map(|(pane, panel)| {
            panel
                .tabs
                .iter()
                .position(|tab| matches!(&tab.content, TabContent::Listing { snapshot,.. } if std::ptr::eq(snapshot.provider,&PROVIDER)))
                .map(|index| (pane, index))
        });
        let (pane, index) = if let Some((pane, index)) = existing {
            if let TabContent::Listing {
                snapshot: current, ..
            } = &mut self.panes[pane].tabs[index].content
            {
                current.path = snapshot.path;
                current.refresh(snapshot.rows);
            }
            (pane, index)
        } else {
            let pane = 1 - self.active;
            let id = self.id();
            let tabs = &mut self.panes[pane].tabs;
            tabs.push(Tab::new(TabContent::Listing { id, snapshot }));
            (pane, tabs.len() - 1)
        };
        self.set_tab(pane, index, window, cx);
    }

    pub(crate) fn refresh_selection_inspector(&mut self, pane: usize, cx: &mut Context<Self>) {
        let snapshot = self.selection_snapshot();
        let panel = &mut self.panes[pane];
        if let TabContent::Listing {
            snapshot: current, ..
        } = &mut panel.tabs[panel.active].content
        {
            current.path = snapshot.path;
            current.refresh(snapshot.rows);
            cx.notify();
        }
    }
}
