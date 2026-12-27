//! A visible provider tab leases one worker. Only the UI owns tab state and prompts.
use super::*;
use crate::{native_package::Service, virtual_panel::Listing};
use dotdir_provider_api::{
    Cancellation, Worker,
    panel::{ListingAction, Reply, Request, Response},
};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub(super) type Sessions = std::collections::HashMap<u64, Session>;
type Exchange = anyhow::Result<(Worker, Response)>;
#[derive(Default)]
pub(super) struct Session {
    worker: Option<Worker>,
    pending: Option<(bool, Receiver<Exchange>)>,
    queued: Option<Request>,
    cancel: Cancellation,
    due: Option<Instant>,
    started: bool,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}
impl Session {
    fn start(&mut self, service: Service, request: Request, cx: &Context<DotDir>) {
        let action = matches!(request, Request::Action { .. });
        let worker = self.worker.take();
        let cancel = self.cancel.clone();
        let (tx, rx) = mpsc::channel();
        self.pending = Some((action, rx));
        self.started = true;
        cx.background_executor()
            .spawn(async move {
                let result = (|| {
                    let mut worker = match worker {
                        Some(w) => w,
                        None => {
                            crate::extension_storage::worker(&service.root, &service.id, "panel")?
                        }
                    };
                    let reply =
                        worker.request::<Response>(&request, Duration::from_secs(5), &cancel)?;
                    Ok((worker, reply))
                })();
                let _ = tx.send(result);
            })
            .detach();
    }
    fn receive(&mut self) -> Option<(bool, anyhow::Result<Reply>)> {
        let (action, rx) = self.pending.as_ref()?;
        let action = *action;
        let result = match rx.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(e) => Err(e.into()),
            Ok(result) => result,
        };
        self.pending = None;
        let reply = match result {
            Ok((worker, reply)) => {
                self.worker = Some(worker);
                reply.map_err(anyhow::Error::msg)
            }
            Err(e) => {
                self.queued = None;
                self.due = None;
                Err(if action {
                    e.context("Panel action interrupted. Outcome unknown, refresh before retrying")
                } else {
                    e
                })
            }
        };
        Some((action, reply))
    }
    fn next(&mut self, now: Instant) -> Option<Request> {
        if self.pending.is_some() {
            return None;
        }
        if let Some(action) = self.queued.take() {
            return Some(action);
        }
        if !self.started || self.due.is_some_and(|t| t <= now) {
            self.due = None;
            Some(Request::Refresh {
                host: std::process::id(),
            })
        } else {
            None
        }
    }
}

#[derive(Clone)]
pub(crate) struct Target {
    tab: u64,
    generation: u64,
    focused: String,
    action: ListingAction,
}
impl Target {
    fn valid(&self, generation: u64, l: &Listing) -> bool {
        generation == self.generation
            && l.event(None)["focused"] == self.focused
            && l.row_actions().contains(&self.action)
    }
}
impl DotDir {
    pub(crate) fn registered_panels(&self) -> impl Iterator<Item = (&str, &str)> {
        self.native_services
            .panels()
            .map(|(s, title)| (s.id.as_str(), title))
    }
    pub(crate) fn open_native_panel(
        &mut self,
        pane: usize,
        owner: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(linked) =
            crate::bundled::find(owner).filter(|m| m.available && m.references.is_some())
        {
            self.open_reference_panel(pane, linked, w, cx);
            return;
        }
        let Some(title) = self
            .native_services
            .panels()
            .find(|(s, _)| s.id == owner)
            .map(|(_, title)| title.to_owned())
        else {
            return;
        };
        let existing = self.panes[pane].tabs.iter().position(|tab| {
            let TabContent::Listing { snapshot, .. } = &tab.content else {
                return false;
            };
            snapshot.native_owner.as_deref() == Some(owner)
        });
        let index = existing.unwrap_or_else(|| {
            let id = self.id();
            let tabs = &mut self.panes[pane].tabs;
            tabs.push(Tab::new(TabContent::Listing {
                id,
                snapshot: Listing::pending(owner.into(), title),
            }));
            tabs.len() - 1
        });
        self.set_tab(pane, index, w, cx);
        self.poll_native_panels(w, cx);
    }
    pub(super) fn panel_action_title(&self, id: &str) -> Option<&str> {
        Some(&self.listing(self.active)?.row_command(id)?.label)
    }
    pub(super) fn virtual_command(
        &mut self,
        command: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(owner) = command.strip_prefix("panel:") {
            self.open_native_panel(self.active, owner, w, cx);
            return true;
        }
        let Some(l) = self.listing(self.active) else {
            return false;
        };
        let p = &self.panes[self.active];
        let id = p.tabs[p.active].id();
        if command == "refresh" && l.native_owner.is_some() {
            self.invoke_listing(id, None, true);
            return true;
        }
        let Some(a) = l.row_command(command) else {
            return false;
        };
        self.request_row_action(id, l.event(Some(&a.id)), w, cx);
        true
    }
    pub(crate) fn request_row_action(
        &mut self,
        id: u64,
        event: serde_json::Value,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(l) = self.listing(self.active) else {
            return;
        };
        let Some(action) = l
            .row_actions()
            .iter()
            .find(|a| event["id"] == a.id)
            .cloned()
        else {
            return;
        };
        let Some(focused) = event["focused"].as_str() else {
            return;
        };
        let target = Target {
            tab: id,
            generation: self.extension_generation,
            focused: focused.to_owned(),
            action,
        };
        if let Some(message) = &target.action.confirmation {
            self.prompt(
                PromptKind::PanelAction(target.clone()),
                &target.action.label,
                message.clone(),
                String::new(),
                w,
                cx,
            );
        } else if let Err(e) = self.dispatch_row_action(target) {
            self.error(e, cx);
        }
    }
    pub(super) fn dispatch_row_action(&mut self, target: Target) -> anyhow::Result<()> {
        let p = &self.panes[self.active];
        anyhow::ensure!(
            p.tabs[p.active].id() == target.tab
                && self
                    .listing(self.active)
                    .is_some_and(|l| target.valid(self.extension_generation, l)),
            "Panel row changed. Select the item again."
        );
        let event = json!({"type":"action","id":target.action.id,"focused":target.focused,"selected":[target.focused],"context":"row"});
        self.invoke_listing_event(target.tab, event, true);
        Ok(())
    }
    pub(super) fn enqueue_native(&mut self, id: u64, event: serde_json::Value) {
        let Some(s) = self.native_panels.get_mut(&id) else {
            self.status =
                tr_static!("native-panels-enqueue-native-panel-provider-unavailable").into();
            return;
        };
        if event["type"] == "refresh" {
            s.due = Some(Instant::now());
            return;
        }
        if s.worker.is_none() && s.pending.is_none() {
            s.due = Some(Instant::now());
            self.status =
                tr_static!("native-panels-enqueue-native-refreshing-panel-try-the-action-again")
                    .into();
            return;
        }
        if s.queued.is_some() || matches!(s.pending, Some((true, _))) {
            self.status =
                tr_static!("native-panels-enqueue-native-panel-action-already-in-progress").into();
            return;
        }
        if let Ok(request @ Request::Action { .. }) = serde_json::from_value(event) {
            s.queued = Some(request);
        }
    }
    pub(super) fn poll_native_panels(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let visible = [0, 1].map(|p| {
            if !self.pane_visible(p) {
                return None;
            }
            let pane = &self.panes[p];
            let TabContent::Listing { id, snapshot } = &pane.tabs.get(pane.active)?.content else {
                return None;
            };
            Some((*id, snapshot.native_owner.clone()?))
        });
        self.native_panels
            .retain(|id, _| visible.iter().flatten().any(|(t, _)| t == id));
        for (pane, visible) in visible.into_iter().enumerate() {
            let Some((id, owner)) = visible else { continue };
            let Some((service, title)) = self
                .native_services
                .panels()
                .find(|(s, _)| s.id == owner)
                .map(|(s, t)| (s.clone(), t.to_owned()))
            else {
                self.native_panels.remove(&id);
                if let Some(l) = self.listing_mut(pane)
                    && (l.guest.is_some() || l.path != "Provider unavailable")
                {
                    *l = Listing::pending(owner, l.title.clone());
                    l.path =
                        tr_static!("native-panels-poll-native-panels-provider-unavailable").into();
                    cx.notify();
                }
                continue;
            };
            let session = self.native_panels.entry(id).or_default();
            if let Some((was_action, result)) = session.receive() {
                let handled = result.and_then(|reply| match reply {
                    Reply::Snapshot(v) => {
                        let due = v.refresh_interval_ms.map(|ms| Duration::from_millis(ms));
                        let next = Listing::from_guest(
                            owner.clone(),
                            "panel".into(),
                            title,
                            v,
                            &Default::default(),
                        )?;
                        self.listing_mut(pane).unwrap().update_guest(next);
                        self.native_panels.get_mut(&id).unwrap().due =
                            due.map(|d| Instant::now() + d);
                        Ok(())
                    }
                    Reply::Refresh => {
                        anyhow::ensure!(was_action, "Expected a panel snapshot");
                        self.native_panels.get_mut(&id).unwrap().due = Some(Instant::now());
                        Ok(())
                    }
                    _ if !was_action => anyhow::bail!("Expected a panel snapshot"),
                    _ if self.active != pane || self.has_dialog() => Ok(()),
                    Reply::Preview { name, text } => {
                        anyhow::ensure!(
                            name.len() <= 512
                                && !name.chars().any(char::is_control)
                                && text.len() <= 4 * 1024 * 1024,
                            "Invalid panel preview"
                        );
                        let input = self.virtual_editor("preview.txt", text.into(), w, cx);
                        let preview = self.id();
                        let mut tab = Tab::new(TabContent::Virtual {
                            id: preview,
                            uri: format!("panel://{owner}/{preview}"),
                            name,
                            input,
                            subscription: None,
                        });
                        tab.preview = true;
                        self.panes[pane].insert_after_active(tab);
                        let selected = self.panes[pane].active;
                        self.panes[pane].activate_preview(selected, Some(id));
                        self.release_unused_documents(cx);
                        self.focus_pane(pane, w, cx);
                        Ok(())
                    }
                    Reply::Reveal(path) => {
                        anyhow::ensure!(path.is_absolute(), "Expected an absolute local path");
                        let parent = path.parent().context("Missing parent")?;
                        let opposite = 1 - pane;
                        self.navigate(opposite, parent.into(), w, cx);
                        if let Some(dir) = self.directory_mut(opposite) {
                            if let Some(index) = dir
                                .entries
                                .iter()
                                .position(|e| e.path.local() == Some(path.as_path()))
                            {
                                dir.cursor = index;
                            } else {
                                dir.restore_name =
                                    path.file_name().map(|n| n.to_string_lossy().into_owned());
                            }
                        }
                        self.reveal_column(opposite, false);
                        Ok(())
                    }
                });
                if let Err(e) = handled {
                    if let Some(l) = self.listing_mut(pane)
                        && l.guest.is_none()
                    {
                        l.path = format!("{e:#}");
                    }
                    self.error(format!("{owner}: {e:#}"), cx);
                }
                cx.notify();
                continue;
            }
            if let Some(request) = session.next(Instant::now()) {
                session.start(service, request, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Instant, Listing, Request, Session, Target, json, mpsc};
    #[test]
    fn session_serializes_requests_and_never_replays_on_failure() {
        let now = Instant::now();
        let mut session = Session::default();
        assert!(matches!(session.next(now), Some(Request::Refresh { .. })));
        session.started = true;
        session.due = Some(now + Duration::from_secs(1));
        assert!(session.next(now).is_none());
        let (tx, rx) = mpsc::channel();
        session.pending = Some((true, rx));
        assert!(session.next(now + Duration::from_secs(2)).is_none());
        drop(tx);
        let (action, result) = session.receive().unwrap();
        assert!(action && result.is_err());
        assert!(session.next(now + Duration::from_secs(3)).is_none());
        let token = session.cancel.clone();
        drop(session);
        assert!(token.cancelled());
    }
    #[test]
    fn confirmation_binds_generation_identity_and_action() {
        let make = |id: &str, question: &str| {
            let v=serde_json::from_value(json!({"columns":[{"label":"Job"}],"rows":[{"id":id,"cells":["same"],"actions":[{"command":"trash","label":"Stop","id":"stop","confirmation":question}]}]})).unwrap();
            Listing::from_guest(
                "example.jobs".into(),
                "panel".into(),
                "Jobs".into(),
                v,
                &Default::default(),
            )
            .unwrap()
        };
        let l = make("1", "Stop?");
        let target = Target {
            tab: 1,
            generation: 4,
            focused: "1".into(),
            action: l.row_command("trash").unwrap().clone(),
        };
        assert!(target.valid(4, &l));
        assert!(!target.valid(5, &l));
        assert!(!target.valid(4, &make("2", "Stop?")));
        assert!(!target.valid(4, &make("1", "Force stop?")));
        assert!(l.row_command("view").is_none());
    }
}
