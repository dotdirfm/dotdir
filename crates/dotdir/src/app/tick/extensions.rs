use super::*;
use dotdir_extension_host::ExtensionReply;

impl DotDir {
    pub(super) fn handle_extension_reply(
        &mut self,
        origin: Option<(u64, Location)>,
        notify: bool,
        opening: bool,
        files: crate::virtual_panel::FileRefs,
        target: Option<u64>,
        extension: String,
        command: String,
        title: String,
        result: anyhow::Result<ExtensionReply>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Err(e) => {
                self.guest_progress.remove(&extension);
                self.extension_logs.append(&extension, &e.to_string());
                self.error(format!("Extension: {e}"), cx);
            }
            Ok(reply) => {
                if let (Some((id, location)), Some(path)) = (origin, reply.navigate) {
                    let pane = &self.panes[self.active];
                    if pane.tabs[pane.active].id() == id
                        && self.pane_location(self.active) == location
                    {
                        match self.resolve_directory(&path, true) {
                            Ok(path) => {
                                self.open_panel_location(self.active, path, false, window, cx)
                            }
                            Err(error) => self.error(error, cx),
                        }
                    }
                }
                if let Some(message) = reply.message {
                    self.extension_logs.append(&extension, &message);
                    self.status = message;
                }
                if notify {
                    for c in reply.refresh {
                        for id in self.guest_tabs(&extension, &c) {
                            if reply.listing.is_some() && target == Some(id) {
                                return;
                            }
                            self.invoke_listing(id, None, false);
                        }
                    }
                }
                if let Some(v) = reply.listing {
                    let existing =
                        target.or_else(|| self.guest_tabs(&extension, &command).first().copied());
                    let next = match crate::virtual_panel::Listing::from_guest(
                        extension, command, title, v, &files,
                    ) {
                        Ok(list) => list,
                        Err(e) => {
                            self.error(format!("Extension: {e}"), cx);
                            return;
                        }
                    };
                    if let Some(id) = existing {
                        if let Some((p, i)) = self.tab_position(id)
                            && let TabContent::Listing { snapshot, .. } =
                                &mut self.panes[p].tabs[i].content
                        {
                            snapshot.update_guest(next);
                            if opening {
                                self.set_tab(p, i, window, cx);
                            }
                        }
                    } else {
                        let p = 1 - self.active;
                        let id = self.id();
                        let i = self.panes[p].tabs.len();
                        self.panes[p]
                            .tabs
                            .push(Tab::new(TabContent::Listing { id, snapshot: next }));
                        self.set_tab(p, i, window, cx);
                    }
                    cx.notify();
                    return;
                }
                if let Some(node) = reply.panel {
                    let existing = if let Some(target) = target {
                        let Some(position) = self.tab_position(target) else {
                            return;
                        };
                        Some(position)
                    } else {
                        self.panes.iter().enumerate().find_map(|(pane, tabs)| {
                            tabs.tabs
                                .iter()
                                .position(|tab| {
                                    matches!(&tab.content, TabContent::Panel {
                                    extension: e, command: c, ..
                                } if e == &extension && c == &command)
                                })
                                .map(|index| (pane, index))
                        })
                    };
                    if let Some((p, i)) = existing {
                        if let TabContent::Panel { node: n, .. } =
                            &mut self.panes[p].tabs[i].content
                        {
                            *n = node;
                        }
                        self.panes[p].active = i;
                        self.focus_pane(p, window, cx);
                    } else {
                        let id = self.id();
                        let pane = 1 - self.active;
                        self.panes[pane].tabs.push(Tab::new(TabContent::Panel {
                            id,
                            title,
                            extension,
                            command,
                            node,
                        }));
                        self.panes[pane].active = self.panes[pane].tabs.len() - 1;
                        self.focus_pane(pane, window, cx);
                    }
                }
            }
        }
    }
}
