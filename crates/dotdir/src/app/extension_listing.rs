use super::*;

impl DotDir {
    pub(crate) fn extension_selection(&self) -> (usize, Vec<Entry>) {
        let source = if self.directory(self.active).is_some() {
            self.active
        } else {
            1 - self.active
        };
        let selected = self
            .directory(source)
            .map(Directory::selected)
            .unwrap_or_default();
        (source, selected)
    }
    pub(super) fn guest_context(
        &self,
        id: &str,
        mut context: serde_json::Value,
    ) -> serde_json::Value {
        let root = self.vscode_host.workspace();
        context["__workspace"] = json!(root);
        let mut settings = serde_json::Map::new();
        if let Some((_, package)) = self
            .config_catalog
            .registry
            .iter()
            .find(|(blocked, p)| !*blocked && p["id"] == id)
        {
            let config = &package["packageJSON"]["contributes"]["configuration"];
            for group in config
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(std::slice::from_ref(config))
            {
                for key in group["properties"]
                    .as_object()
                    .into_iter()
                    .flat_map(|o| o.keys())
                {
                    if let Some(value) = self.config_catalog.runtime_value(
                        key,
                        &self.settings.vscode,
                        root,
                        None,
                        self.vscode_host.trusted,
                    ) {
                        settings.insert(key.clone(), value);
                    }
                }
            }
        }
        context["configuration"] = settings.into();
        context
    }
    fn extension_context(
        &self,
        target: Option<u64>,
    ) -> (serde_json::Value, crate::virtual_panel::FileRefs) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut files = crate::virtual_panel::FileRefs::default();
        if let Some((p, i)) = target.and_then(|id| self.tab_position(id))
            && let TabContent::Listing { snapshot, .. } = &self.panes[p].tabs[i].content
            && let Some(g) = &snapshot.guest
        {
            for (token, path, folder) in g.files.values() {
                files.insert(token.clone(), (path.clone(), *folder));
            }
        }
        let (source, selected) = self.extension_selection();
        let entries=selected.into_iter().map(|e|{
            let token=NEXT.fetch_add(1,Ordering::Relaxed).to_string();
            let value=json!({"name":e.name,"path":e.path.display(),"size":e.size,"directory":e.directory,"fileRef":token});
            files.insert(token,(e.path,e.directory));
            value
        }).collect::<Vec<_>>();
        (
            json!({"path":self.pane_location(source).display(),"oppositePath":self.pane_location(1-source).display(),"selected":entries}),
            files,
        )
    }
    pub fn invoke_extension(
        &mut self,
        extension: String,
        command: String,
        title: String,
        event: serde_json::Value,
        _cx: &mut Context<Self>,
    ) {
        let target = (!event.is_null())
            .then(|| {
                let pane = &self.panes[self.active];
                let tab = &pane.tabs[pane.active];
                matches!(&tab.content, TabContent::Panel { extension: e, command: c, .. }
                if e == &extension && c == &command)
                .then(|| tab.id())
            })
            .flatten();
        self.queue_extension(extension, command, title, event, target, true)
    }
    pub(super) fn queue_extension(
        &mut self,
        extension: String,
        command: String,
        title: String,
        event: serde_json::Value,
        target: Option<u64>,
        notify: bool,
    ) {
        let test_run = (event["type"] == "testRun")
            .then(|| event["run"].as_u64())
            .flatten();
        let opening = event.is_null();
        let target = if opening {
            self.guest_tabs(&extension, &command).first().copied()
        } else {
            target
        };
        let (context, files) = self.extension_context(target);
        let origin = (event["type"] == "commandLine").then(|| {
            let pane = &self.panes[self.active];
            (pane.tabs[pane.active].id(), self.pane_location(self.active))
        });
        let context = self.guest_context(&extension, context);
        let rx = if let Some(worker) = self.native_commands.get(&extension) {
            if self
                .pending_extensions
                .iter()
                .any(|job| job.extension == extension)
            {
                self.status =
                    tr_static!("extension-listing-queue-extension-command-worker-busy").into();
                return;
            }
            worker.invoke(
                command.clone(),
                context,
                event,
                self.guest_workspace_trusted(),
            )
        } else if let Some(host) = &self.extension_host {
            host.invoke(extension.clone(), command.clone(), context, event)
        } else {
            return;
        };
        self.pending_extensions.push_back(PendingExtension {
            test_run,
            origin,
            extension,
            command,
            title,
            target,
            notify,
            opening,
            files,
            rx,
        });
    }
    pub(crate) fn invoke_listing(&mut self, id: u64, action: Option<&str>, notify: bool) {
        let Some((p, i)) = self.tab_position(id) else {
            return;
        };
        let TabContent::Listing { snapshot, .. } = &self.panes[p].tabs[i].content else {
            return;
        };
        self.invoke_listing_event(id, snapshot.event(action), notify)
    }
    pub(crate) fn invoke_listing_event(&mut self, id: u64, event: serde_json::Value, notify: bool) {
        let Some((p, i)) = self.tab_position(id) else {
            return;
        };
        let TabContent::Listing { snapshot, .. } = &self.panes[p].tabs[i].content else {
            return;
        };
        if snapshot.native_owner.is_some() {
            self.enqueue_native(id, event);
            return;
        }
        let Some(g) = &snapshot.guest else { return };
        self.queue_extension(
            g.extension.clone(),
            g.command.clone(),
            snapshot.title.clone(),
            event,
            Some(id),
            notify,
        )
    }
    pub(super) fn guest_tabs(&self, e: &str, c: &str) -> Vec<u64> {
        self.panes
            .iter()
            .flat_map(|p| p.tabs.iter())
            .filter_map(|t| match &t.content {
                TabContent::Listing { id, snapshot } if snapshot.belongs_to(e, c) => Some(*id),
                _ => None,
            })
            .collect()
    }
    // Preserve order within each guest while allowing other guests to finish.
    pub(super) fn poll_extensions(&mut self) {
        let mut waiting = std::collections::HashSet::new();
        for _ in 0..self.pending_extensions.len() {
            let pending = self.pending_extensions.pop_front().unwrap();
            if waiting.contains(&pending.extension) {
                self.pending_extensions.push_back(pending);
                continue;
            }
            let result = match pending.rx.try_recv() {
                Ok(r) => r,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    waiting.insert(pending.extension.clone());
                    self.pending_extensions.push_back(pending);
                    continue;
                }
                Err(e) => Err(e.into()),
            };
            if let Some(run) = pending.test_run {
                self.finish_test_command(
                    &pending.extension,
                    run,
                    result.as_ref().err().map(ToString::to_string),
                );
            }
            if self.native_commands.get(&pending.extension).is_some() {
                self.guest_progress.remove(&pending.extension);
                self.guest_endpoints.remove(&pending.extension);
            }
            if pending
                .target
                .is_some_and(|id| self.tab_position(id).is_none())
            {
                continue;
            }
            let PendingExtension {
                origin,
                extension,
                command,
                title,
                target,
                notify,
                opening,
                files,
                ..
            } = pending;
            let _ = self.tx.send(Message::ExtensionReply {
                generation: self.extension_generation,
                origin,
                extension,
                command,
                title,
                target,
                notify,
                opening,
                files,
                result,
            });
        }
    }

    pub(super) fn refresh_visible_listings(&mut self) {
        let now = Instant::now();
        for pane in 0..self.panes.len() {
            if !self.pane_visible(pane) {
                continue;
            }
            let panel = &mut self.panes[pane];
            let Some(TabContent::Listing { id, snapshot }) =
                panel.tabs.get_mut(panel.active).map(|t| &mut t.content)
            else {
                continue;
            };
            if snapshot.native_owner.is_some() {
                continue;
            }
            let Some(guest) = &mut snapshot.guest else {
                continue;
            };
            if guest.next_refresh.is_none_or(|due| now < due)
                || self
                    .pending_extensions
                    .iter()
                    .any(|p| p.target == Some(*id))
            {
                continue;
            }
            // Only a successful snapshot arms the next timer. A failed provider
            // leaves the old rows visible and can be retried with Refresh.
            guest.next_refresh = None;
            let id = *id;
            self.invoke_listing(id, None, true);
        }
    }
}
