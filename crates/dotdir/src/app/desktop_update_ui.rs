use super::*;
use crate::{
    desktop_update as update,
    notifications::{MessageRequest, Severity, Toast},
};
use std::sync::{LazyLock, Mutex};

#[derive(Default)]
struct State {
    started: Option<std::time::Instant>,
    last: Option<std::time::Instant>,
    busy: bool,
    ready: Option<update::Update>,
    result: Option<(bool, anyhow::Result<Option<update::Update>>)>,
}
static STATE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);
pub(super) fn ready() -> bool {
    if crate::policy::desktop_mode() == Some("none") {
        return false;
    }
    STATE
        .lock()
        .unwrap()
        .ready
        .as_ref()
        .is_some_and(|u| u.file.is_some())
}
impl DotDir {
    pub(super) fn update_mode(&self) -> &str {
        if let Some(mode) = crate::policy::desktop_mode() {
            return mode;
        }
        self.settings
            .vscode
            .configuration
            .get("update.mode")
            .and_then(|v| v.as_str())
            .unwrap_or("default")
    }
    pub(super) fn desktop_action(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        let current = STATE.lock().unwrap().ready.clone();
        if id == "desktop-notes" {
            cx.open_url(&update::notes(
                current
                    .as_ref()
                    .map_or(env!("CARGO_PKG_VERSION"), |u| u.version.as_str()),
            ));
            return;
        }
        if self.update_mode() == "none" {
            self.error(
                tr_static!(
                    "desktop-update-ui-desktop-action-application-updates-are-disabled-in-settings"
                ),
                cx,
            );
            return;
        }
        if id == "desktop-restart" {
            if !ready() {
                self.error(
                    tr_static!(
                        "desktop-update-ui-desktop-action-no-downloaded-update-use-download-update"
                    ),
                    cx,
                );
                return;
            }
            self.exit_application(false, ExitAction::InstallUpdate, w, cx);
            return;
        }
        self.start_desktop_check(true, id == "desktop-download", cx)
    }
    fn start_desktop_check(&mut self, manual: bool, download: bool, cx: &mut Context<Self>) {
        let mut s = STATE.lock().unwrap();
        if s.busy || s.result.is_some() {
            drop(s);
            if manual {
                self.error(
                    tr_static!(
                        "desktop-update-ui-start-desktop-check-an-update-check-is-already-running"
                    ),
                    cx,
                )
            }
            return;
        }
        cx.notify();
        s.busy = true;
        s.last = Some(std::time::Instant::now());
        drop(s);
        std::thread::spawn(move || {
            let result = update::check(download && update::official(), manual);
            let mut s = STATE.lock().unwrap();
            s.busy = false;
            s.result = Some((manual, result));
        });
    }
    pub(super) fn poll_desktop_update(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !w.is_window_active() {
            return;
        }
        let mode = self.update_mode();
        let config = &self.settings.vscode.configuration;
        let hours = config
            .get("dotdir.updateIntervalHours")
            .and_then(|v| v.as_u64())
            .unwrap_or(6)
            .clamp(1, 720);
        let notify = config
            .get("dotdir.updateNotifications")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let mut s = STATE.lock().unwrap();
        if mode == "none" {
            s.ready = None;
            s.result = None;
            return;
        }
        let first = s.started.is_none();
        let elapsed = s
            .started
            .get_or_insert_with(std::time::Instant::now)
            .elapsed();
        if first && update::official() {
            drop(s);
            let pending = update::directory().join("pending-version");
            if let Ok(v) = std::fs::read_to_string(&pending) {
                let _ = std::fs::remove_file(pending);
                if v != env!("CARGO_PKG_VERSION") {
                    self.error(
                        crate::tr!(
                            "desktop-update-ui-poll-desktop-update-dotdir-did-not-restart-into-the",
                            log = (update::directory().join("install.log").display()).to_string()
                        ),
                        cx,
                    );
                }
            }
            return;
        }
        let Some((manual, result)) = s.result.take() else {
            let due = s.last.is_none_or(|last| {
                mode == "default" && last.elapsed() >= Duration::from_secs(hours * 3600)
            });
            drop(s);
            if elapsed >= Duration::from_secs(10)
                && due
                && update::official()
                && matches!(mode, "default" | "start")
            {
                self.start_desktop_check(false, true, cx)
            }
            return;
        };
        if !manual && mode == "manual" {
            return;
        }
        let old = s.ready.as_ref().map(|u| u.version.clone());
        if let Ok(u) = &result {
            s.ready = u.clone()
        }
        drop(s);
        cx.notify();
        if mode == "none" || (!manual && !notify) {
            return;
        }
        let (message, action) = match result {
            Err(e) => {
                if manual {
                    self.report_error(tr_static!("desktop-update-ui-poll-desktop-update-could-not-check-for-dotdir-updates"), &e, cx)
                } else {
                    eprintln!("DotDir update: {e:#}")
                }
                return;
            }
            Ok(None) if !manual => return,
            Ok(None) => (
                tr_static!("desktop-update-ui-poll-desktop-update-dotdir-is-up-to-date").to_owned(),
                None,
            ),
            Ok(Some(u)) => {
                if !manual && old.as_ref() == Some(&u.version) {
                    return;
                }
                if u.file.is_some() {
                    (
                        crate::tr!(
                            "desktop-update-ui-poll-desktop-update-dotdir-is-ready-restart-to-install",
                            version = u.version.to_string()
                        ),
                        Some((
                            tr_static!("desktop-update-ui-poll-desktop-update-restart-and-update"),
                            "desktop-restart",
                        )),
                    )
                } else if update::official() {
                    (
                        crate::tr!(
                            "desktop-update-ui-poll-desktop-update-dotdir-is-available",
                            version = u.version.to_string()
                        ),
                        Some((
                            tr_static!("desktop-update-ui-poll-desktop-update-download"),
                            "desktop-download",
                        )),
                    )
                } else {
                    (
                        crate::tr!(
                            "desktop-update-manual-install",
                            version = u.version.to_string()
                        ),
                        Some((
                            tr_static!("desktop-update-ui-poll-desktop-update-downloads"),
                            "website",
                        )),
                    )
                }
            }
        };
        let (choice, answer) = async_channel::bounded(1);
        let mut actions = vec![];
        let mut ids = vec![];
        if let Some((label, id)) = action {
            actions.push(label.into());
            ids.push(id)
        }
        actions.push(tr_static!("desktop-update-ui-poll-desktop-update-release-notes").into());
        ids.push("desktop-notes");
        actions.push(tr_static!("desktop-update-ui-poll-desktop-update-later").into());
        let request = MessageRequest {
            id: 0,
            command: None,
            activating: false,
            severity: Severity::Info,
            extension: tr_static!("desktop-update-ui-poll-desktop-update-dotdir-updates").into(),
            message,
            detail: None,
            actions,
        };
        Toast { choice, request }.present(&self.notifications, w, cx);
        cx.spawn_in(w, async move |this, cx| {
            if let Ok(Some(i)) = answer.recv().await
                && let Some(id) = ids.get(i)
            {
                let _ = this.update_in(cx, |this, w, cx| {
                    if *id == "website" {
                        cx.open_url("https://dotdir.dev/")
                    } else {
                        this.desktop_action(id, w, cx)
                    }
                });
            }
        })
        .detach();
    }
}
pub(super) fn install() -> anyhow::Result<()> {
    let u = STATE
        .lock()
        .unwrap()
        .ready
        .clone()
        .ok_or_else(|| anyhow::anyhow!("No pending update"))?;
    update::install(&u)
}
