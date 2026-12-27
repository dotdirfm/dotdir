//! Keep Git I/O off the UI thread. Both panels share one scan per work tree.
use super::*;
use crate::git_client::{Change, Snapshot};

#[derive(Default, Clone, PartialEq, Eq)]
struct Request {
    folders: Vec<PathBuf>,
}

mod ownership;

#[derive(Clone, Debug, PartialEq, Eq)]
struct ScanError {
    root: PathBuf,
    message: String,
}

type Results = HashMap<PathBuf, (PathBuf, std::result::Result<Arc<Snapshot>, ScanError>)>;

impl Request {
    fn scan(&self) -> Results {
        let mut repos = HashMap::new();
        let mut results = Results::new();
        for folder in &self.folders {
            let Ok(dir) = folder.canonicalize() else {
                continue;
            };
            let Some(root) = crate::git_client::discover(&dir) else {
                continue;
            };
            let snapshot = repos.entry(root.clone()).or_insert_with(|| {
                crate::git_client::snapshot(&root)
                    .map(Arc::new)
                    .map_err(|e| ScanError {
                        root: root.clone(),
                        message: e.to_string(),
                    })
            });
            results.insert(folder.clone(), (dir, snapshot.clone()));
        }
        results
    }
}

#[derive(Default)]
pub(crate) struct NativeGit {
    request: Request,
    results: Results,
    // Keep the last completed scan available while navigation changes the set
    // of visible folders. Only reuse it after resolving the nearest work tree.
    previous: Results,
    pending: Option<mpsc::Receiver<(Request, Results, bool, Duration)>>,
    pub(super) busy: bool,
    next: Option<Instant>,
    next_poll: Option<Instant>,
    next_fetch_check: Option<Instant>,
}

impl NativeGit {
    pub(super) fn reuse(&mut self, folder: &Path, dir: PathBuf, root: Option<&Path>) {
        let cached = self
            .results
            .values()
            .chain(self.previous.values())
            .filter_map(|(_, v)| v.as_ref().ok())
            .find(|s| Some(s.root.as_path()) == root)
            .cloned();
        if let Some(repo) = cached {
            self.results.insert(folder.to_owned(), (dir, Ok(repo)));
        } else if self.repository(folder).is_some() {
            self.results.remove(folder);
        }
    }
    pub(crate) fn displayed_repository(&self, folder: &Path) -> Option<&Snapshot> {
        self.results
            .get(folder)
            .or_else(|| self.previous.get(folder))?
            .1
            .as_ref()
            .ok()
            .map(Arc::as_ref)
    }
    pub(super) fn remote_roots(&self) -> impl Iterator<Item = &PathBuf> {
        self.results
            .values()
            .filter_map(|(_, v)| v.as_ref().ok())
            .filter(|s| s.has_remote)
            .map(|s| &s.root)
    }
    pub(super) fn invalidate(&mut self) {
        self.pending = None;
        self.next = None;
        self.next_poll = None;
    }
    pub(super) fn snapshot(&self, folder: &Path) -> Option<Arc<Snapshot>> {
        self.results.get(folder)?.1.as_ref().ok().cloned()
    }
    pub(super) fn scan_error(&self, folder: &Path) -> Option<&str> {
        self.results
            .get(folder)?
            .1
            .as_ref()
            .err()
            .map(|e| e.message.as_str())
    }
    pub(crate) fn ownership_blocked(&self, folder: &Path) -> Option<&Path> {
        let error = self.results.get(folder)?.1.as_ref().err()?;
        ownership::is_owner_error(&error.message).then_some(error.root.as_path())
    }
    pub fn repository(&self, folder: &Path) -> Option<&Snapshot> {
        self.results.get(folder)?.1.as_ref().ok().map(Arc::as_ref)
    }

    // Match the canonical directory used by the scanner, even through a symlink.
    fn deleted_names(&self, directory: &Directory, hidden: bool) -> Vec<std::ffi::OsString> {
        let Some((dir, Ok(repo))) = directory
            .path
            .local()
            .and_then(|path| self.results.get(path))
        else {
            return vec![];
        };
        let Ok(relative) = dir.strip_prefix(&repo.root) else {
            return vec![];
        };
        let mut names: Vec<_> = repo
            .files
            .iter()
            .filter(|file| file.change == Change::Deleted && file.path.parent() == Some(relative))
            .filter_map(|file| file.path.file_name())
            .filter(|name| hidden || !name.to_string_lossy().starts_with('.'))
            .collect();
        if names.is_empty() {
            return vec![];
        }
        // A staged deletion can coexist with a newly created file at the same path.
        let present: std::collections::HashSet<_> = directory
            .entries
            .iter()
            .filter(|entry| !entry.deleted)
            .filter_map(|entry| entry.path.file_name())
            .collect();
        names.retain(|name| !present.contains(name));
        names.sort_unstable();
        names.dedup();
        names.into_iter().map(|name| name.to_owned()).collect()
    }

    fn sync_deleted(
        &self,
        directory: &mut Directory,
        hidden: bool,
        rules: &crate::sorting::Sorting,
    ) {
        if directory.loading || directory.error.is_some() {
            return;
        }
        let names = self.deleted_names(directory, hidden);
        let mut previous: Vec<_> = directory
            .entries
            .iter()
            .filter(|e| e.deleted)
            .filter_map(|e| e.path.file_name())
            .collect();
        previous.sort_unstable();
        if previous == names {
            return;
        }
        let Some(folder) = directory.path.local() else {
            return;
        };
        let cursor = directory.cursor_entry().map(|e| e.path.clone());
        let entries = Arc::make_mut(&mut directory.entries);
        entries.retain(|e| !e.deleted);
        let parent = entries
            .first()
            .is_some_and(|e| e.parent)
            .then(|| entries.remove(0));
        entries.extend(names.into_iter().map(|file| {
            let name = file.to_string_lossy().into_owned();
            Entry {
                deleted: true,
                path: folder.join(file).into(),
                hidden: name.starts_with('.'),
                name,
                directory: false,
                symlink: false,
                parent: false,
                loading: false,
                size: 0,
                modified: 0.,
                mode: 0,
            }
        }));
        rules.sort(entries, directory.sort);
        if let Some(entry) = parent {
            entries.insert(0, entry);
        }
        directory.cursor = cursor
            .and_then(|path| entries.iter().position(|e| e.path == path))
            .unwrap_or(directory.cursor.min(entries.len().saturating_sub(1)));
        // Invalidate mouse callbacks that captured indices before the merge.
        directory.generation += 1;
    }

    pub fn change(&self, directory: &Directory, entry: &Entry, retained: bool) -> Option<Change> {
        if entry.deleted {
            return Some(Change::Deleted);
        }
        if entry.parent {
            return None;
        }
        let path = directory.path.local()?;
        let (dir, repo) = self
            .results
            .get(path)
            .or_else(|| retained.then(|| self.previous.get(path)).flatten())?;
        repo.as_ref()
            .ok()?
            .change(&dir.join(entry.path.local()?.file_name()?))
    }
}

impl DotDir {
    pub(super) fn sync_deleted_entries(&mut self, only: Option<u64>) {
        for pane in &mut self.panes {
            for tab in &mut pane.tabs {
                let TabContent::Directory(browser) = &mut tab.content else {
                    continue;
                };
                for dir in &mut browser.columns {
                    let Some(folder) = dir
                        .path
                        .local()
                        .filter(|_| only.is_none_or(|id| dir.id == id))
                    else {
                        continue;
                    };
                    // Two tabs can show the same path. Keep both in sync even when
                    // switching tabs doesn't change the set of watched folders.
                    if only.is_none()
                        && !self.native_git.results.contains_key(folder)
                        && !dir.entries.iter().any(|e| e.deleted)
                    {
                        continue;
                    }
                    let rules = super::file_rules::load(
                        &self.config_catalog,
                        &self.settings.vscode,
                        dir.settings_root.as_deref(),
                    );
                    self.native_git
                        .sync_deleted(dir, self.settings.show_hidden, &rules);
                }
            }
        }
    }

    pub(super) fn view_deleted(
        &mut self,
        pane: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dir) = self.directory(pane) else {
            return false;
        };
        let Some(entry) = dir.cursor_entry().filter(|e| e.deleted) else {
            return false;
        };
        let Some((folder, Ok(repo))) = dir
            .path
            .local()
            .and_then(|p| self.native_git.results.get(p))
        else {
            return true;
        };
        let Some(relative) = folder
            .strip_prefix(&repo.root)
            .ok()
            .zip(entry.path.file_name())
            .map(|(dir, name)| dir.join(name))
        else {
            return true;
        };
        let repo = repo.clone();
        let uri = format!("git://HEAD/{}", relative.display());
        let path = entry.path.clone();
        let name = entry.name.clone();
        let listing = dir.id;
        self.panes[pane].begin_open();
        let request = self.panes[pane].request();
        let read = cx.background_executor().spawn(async move {
            crate::git_client::committed_text(
                &repo.root,
                &relative,
                repo.head.as_deref(),
                false,
                4 * 1024 * 1024,
            )
        });
        cx.spawn_in(window, async move |this, cx| {
            let text = read.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if this.active != pane
                    || this.panes[pane].request() != request
                    || this.has_dialog()
                    || !this.directory(pane).is_some_and(|dir| {
                        dir.id == listing
                            && dir
                                .cursor_entry()
                                .is_some_and(|e| e.deleted && e.path == path)
                    })
                {
                    return;
                }
                let Some(text) = text else {
                    this.error(crate::tr!("deleted-preview-unavailable"), cx);
                    return;
                };
                let input = this.virtual_editor(&name, text.into(), w, cx);
                let id = this.id();
                let mut tab = Tab::new(TabContent::Virtual {
                    id,
                    uri,
                    name: crate::tr!("tab-deleted", name = name),
                    input,
                    subscription: None,
                });
                tab.preview = true;
                let p = &mut this.panes[pane];
                let source = p.tabs[p.active].id();
                p.insert_after_active(tab);
                p.activate_preview(p.active, Some(source));
                this.begin_editor_layout(pane, source);
                this.release_unused_documents(cx);
                this.focus_pane(pane, w, cx);
                cx.notify();
            });
        })
        .detach();
        true
    }

    pub(super) fn prompt_git_trust(
        &mut self,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let detail = crate::tr!("git-trust-detail", path = root.display().to_string());
        let answer = window.prompt(
            PromptLevel::Warning,
            &crate::tr!("git-trust-title"),
            Some(&detail),
            &[
                PromptButton::cancel(crate::tr!("git-trust-cancel")),
                PromptButton::new(crate::tr!("git-trust-confirm")),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if !matches!(answer.await, Ok(1)) {
                return;
            }
            let result = cx
                .background_executor()
                .spawn(async move {
                    ownership::trust(&root)?;
                    crate::git_client::snapshot(&root)
                        .map_err(|e| crate::tr!("git-trust-retry", error = e.to_string()))?;
                    Ok::<(), String>(())
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.native_git.invalidate();
                if let Err(message) = result {
                    this.error(message, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn poll_native_git(&mut self, cx: &Context<Self>) -> bool {
        let now = Instant::now();
        if self.native_git.next_poll.is_some_and(|next| now < next) {
            return false;
        }
        self.native_git.next_poll = Some(now + Duration::from_millis(100));
        let mut request = Request::default();
        if crate::git_client::available()
            && self
                .settings
                .vscode
                .configuration
                .get("dotdir.git.enabled")
                .and_then(|v| v.as_bool())
                != Some(false)
        {
            for pane in 0..self.panes.len() {
                if let Some(browser) = self.browser(pane) {
                    request.folders.extend(
                        browser
                            .columns
                            .iter()
                            .filter_map(|d| d.path.local().map(Path::to_owned)),
                    );
                } else if let Some(path) = self.pane_location(pane).local() {
                    request.folders.push(path.to_owned());
                }
            }
            request.folders.sort();
            request.folders.dedup();
        }
        let state = &mut self.native_git;
        let mut changed = false;
        state.results.retain(|p, _| request.folders.contains(p));
        if state.request != request {
            if request.folders.is_empty() {
                state.previous.clear();
            }
            state.request = request;
            state.next = None;
            changed = true;
        }
        if let Some(rx) = &state.pending {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return changed,
                Ok((request, results, updated, elapsed)) if request == state.request => {
                    changed |= updated;
                    state.previous = results.clone();
                    state.results = results;
                    // Pick up external edits and ref changes without continuously scanning large trees.
                    state.next = Some(
                        Instant::now()
                            + (elapsed * 10).clamp(Duration::from_secs(2), Duration::from_secs(60)),
                    );
                }
                _ => {}
            }
            state.pending = None;
        }
        if !state.request.folders.is_empty() && state.next.is_none_or(|t| Instant::now() >= t) {
            let request = state.request.clone();
            let previous = state.results.clone();
            let (send, recv) = mpsc::channel();
            state.pending = Some(recv);
            cx.background_executor()
                .spawn(async move {
                    let start = Instant::now();
                    let results = request.scan();
                    let updated = results != previous;
                    let _ = send.send((request, results, updated, start.elapsed()));
                })
                .detach();
        }
        changed
    }
}

#[cfg(target_os = "macos")]
fn network_allows_fetch() -> bool {
    unsafe extern "C" {
        fn dotdir_network_allows_fetch() -> bool;
    }
    // The process-wide Network.framework monitor returns an atomic snapshot.
    unsafe { dotdir_network_allows_fetch() }
}
#[cfg(target_os = "linux")]
fn network_allows_fetch() -> bool {
    use gtk::gio::{NetworkMonitor, prelude::NetworkMonitorExt};
    !NetworkMonitor::default().is_network_metered()
}
#[cfg(windows)]
fn network_allows_fetch() -> bool {
    use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
    NetworkInformation::GetInternetConnectionProfile()
        .and_then(|p| p.GetConnectionCost())
        .is_ok_and(|c| {
            !matches!(
                c.NetworkCostType(),
                Ok(NetworkCostType::Fixed | NetworkCostType::Variable)
            ) && !c.Roaming().unwrap_or(false)
                && !c.OverDataLimit().unwrap_or(false)
        })
}

#[derive(Default)]
struct Timer {
    running: bool,
    finished: Option<Instant>,
    auth_failed: bool,
}
impl Timer {
    fn due(&self, now: Instant, period: Duration) -> bool {
        !self.running
            && !self.auth_failed
            && self
                .finished
                .is_none_or(|t| now.saturating_duration_since(t) >= period)
    }
    fn finish(&mut self, now: Instant, auth_failed: bool) {
        self.running = false;
        self.finished = Some(now);
        self.auth_failed = auth_failed;
    }
}

// Shared by windows so switching focus never starts a second fetch of the same work tree.
#[derive(Default)]
pub(crate) struct Schedule {
    timers: HashMap<PathBuf, Timer>,
    checked_prompt: bool,
}

fn policy(
    mode: Option<serde_json::Value>,
    period: Option<serde_json::Value>,
) -> Option<(bool, Duration)> {
    let all = match mode? {
        serde_json::Value::Bool(true) => false,
        serde_json::Value::String(s) if s == "all" => true,
        _ => return None,
    };
    let seconds = period.and_then(|v| v.as_f64()).unwrap_or(180.).max(1.);
    Some((
        all,
        Duration::try_from_secs_f64(seconds).unwrap_or(Duration::MAX),
    ))
}

fn fetch_policy(
    settings: &Settings,
    catalog: &crate::configuration::Catalog,
    root: &Path,
) -> Option<(bool, Duration)> {
    settings.trust_source(root)?;
    let get = |key| catalog.effective(key, &settings.vscode, Some(root), None);
    policy(get("git.autofetch"), get("git.autofetchPeriod"))
}

fn should_offer_fetch(settings: &Settings, root: &Path) -> bool {
    settings.trust_source(root).is_some()
        && !settings.vscode.configuration.contains_key("git.autofetch")
        && settings.vscode.project_layers.contains_key(root)
        && !settings
            .vscode
            .workspace_layer(root)
            .is_some_and(|layer| layer.contains_key("git.autofetch"))
}

impl DotDir {
    pub(super) fn auto_fetch_label(&self, root: &Path) -> String {
        if self.settings.trust_source(root).is_none() {
            return tr_static!("native-git-auto-fetch-label-auto-fetch-restricted").into();
        }
        match fetch_policy(&self.settings, &self.config_catalog, root) {
            Some((true, period)) => crate::tr!("fetch-all", seconds = period.as_secs_f64()),
            Some((false, period)) => crate::tr!("fetch-default", seconds = period.as_secs_f64()),
            None => tr_static!("native-git-auto-fetch-label-auto-fetch-off").into(),
        }
    }
    pub(super) fn poll_auto_fetch(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.native_git.next_fetch_check.is_some_and(|t| now < t) {
            return;
        }
        self.native_git.next_fetch_check = Some(now + Duration::from_secs(1));
        if !w.is_window_active() || self.native_git.busy {
            return;
        }
        let schedule = self.workspace.fetches();
        let roots = self
            .native_git
            .remote_roots()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        for root in roots {
            // Wait for the workspace layer, including an explicit local opt-out.
            if !self.project_revisions.contains_key(&root)
                || !self.settings.vscode.project_layers.contains_key(&root)
            {
                continue;
            }
            if !schedule.borrow().checked_prompt
                && !self.has_dialog()
                && should_offer_fetch(&self.settings, &root)
                && self.settings.trusts(&root)
            {
                // One attempt across windows per session, even after Ask Me Later.
                schedule.borrow_mut().checked_prompt = true;
                self.offer_auto_fetch(w, cx);
            }
            let Some((all, period)) = fetch_policy(&self.settings, &self.config_catalog, &root)
            else {
                schedule
                    .borrow_mut()
                    .timers
                    .retain(|p, t| p != &root || t.running);
                continue;
            };
            if schedule
                .borrow()
                .timers
                .get(&root)
                .is_some_and(|t| !t.due(now, period))
            {
                continue;
            }
            if self
                .workspace
                .other_windows(self.window_id)
                .into_iter()
                .filter_map(|w| w.upgrade())
                .any(|w| w.read(cx).native_git.busy)
                || !network_allows_fetch()
            {
                return;
            }
            if !self.settings.trusts(&root) {
                continue;
            }
            schedule
                .borrow_mut()
                .timers
                .entry(root.clone())
                .or_default()
                .running = true;
            let schedule = schedule.clone();
            cx.spawn(async move |this, cx| {
                let path = root.clone();
                let result = cx.background_executor()
                    .spawn(async move { crate::git_client::auto_fetch(&path, all) }).await;
                let auth = result.as_ref().is_err_and(crate::git_client::authentication_failed);
                schedule.borrow_mut().timers.entry(root.clone()).or_default().finish(Instant::now(), auth);
                let _ = this.update(cx, |this, cx| {
                    // A partially successful multi-remote fetch can also update refs.
                    this.native_git.invalidate();
                    if result.is_err() {
                        let reason = if auth {
                            tr_static!("native-git-poll-auto-fetch-authentication-failed-auto-fetch-paused-until-a")
                        } else {
                            tr_static!("native-git-poll-auto-fetch-auto-fetch-failed-will-retry-after-the")
                        };
                        this.extension_logs.append("dotdir.git", &format!("{} · {reason}", root.display()));
                    }
                    cx.notify();
                });
            }).detach();
        }
    }

    pub(crate) fn remote_succeeded(&mut self, root: &Path) {
        if !self.settings.trusts(root) {
            return;
        }
        {
            let schedule = self.workspace.fetches();
            let mut state = schedule.borrow_mut();
            let timer = state.timers.entry(root.to_owned()).or_default();
            timer.auth_failed = false;
            timer.finished = Some(Instant::now());
        }
    }
    fn offer_auto_fetch(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        match self.workspace.claim_fetch_prompt() {
            Ok(false) => return,
            Err(e) => {
                self.report_error("Git", &e, cx);
                return;
            }
            Ok(true) => {}
        }
        use crate::notifications::{MessageRequest, Severity, Toast};
        let (choice, answer) = async_channel::bounded(1);
        let request = MessageRequest {
            id: 0,
            command: None,
            activating: false,
            severity: Severity::Info,
            extension: "Git".into(),
            message: tr_static!(
                "native-git-offer-auto-fetch-would-you-like-dotdir-to-periodically"
            )
            .into(),
            detail: Some(
                tr_static!("native-git-offer-auto-fetch-this-updates-incoming-and-outgoing-commit")
                    .into(),
            ),
            actions: [
                tr_static!("native-git-offer-auto-fetch-yes"),
                tr_static!("native-git-offer-auto-fetch-no"),
                tr_static!("native-git-offer-auto-fetch-ask-me-later"),
            ]
            .map(String::from)
            .to_vec(),
        };
        Toast { choice, request }.present(&self.notifications, w, cx);
        cx.spawn(async move |this, cx| {
            let answer = answer.recv().await.ok().flatten();
            let _ = this.update(cx, |this, cx| {
                let result = match answer {
                    Some(0)
                        if !this
                            .settings
                            .vscode
                            .configuration
                            .contains_key("git.autofetch") =>
                    {
                        this.save_setting(
                            crate::configuration::Target {
                                key: "git.autofetch".into(),
                                workspace: None,
                                language: None,
                            },
                            Some(json!(true)),
                            cx,
                        )
                    }
                    Some(2) => this.workspace.defer_fetch_prompt(),
                    _ => Ok(()),
                };
                if let Err(e) = result {
                    this.report_error("Git", &e, cx);
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Timer, policy};
    use serde_json::json;
    use std::time::{Duration, Instant};

    #[test]
    fn trust_targets_the_scanned_root_even_when_browsing_a_subfolder() {
        let root = std::env::temp_dir().join("shared");
        let child = root.join("src");
        let mut state = super::NativeGit::default();
        state.results.insert(child.clone(), (child.clone(), Err(super::ScanError {
            root: root.clone(),
            message: "repository path '/other' is not owned by current user; class=Config (7); code=Owner (-36)".into(),
        })));
        assert_eq!(state.ownership_blocked(&child), Some(root.as_path()));
        assert!(state.ownership_blocked(&root).is_none());
    }

    #[test]
    fn deleted_rows_are_direct_missing_children_only() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .current_dir(&root)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            )
        };
        git(&["init", "-q"]);
        std::fs::create_dir(root.join("sub")).unwrap();
        let files = ["gone", ".hidden", "staged", "back", "sub/nested"];
        for file in files {
            std::fs::write(root.join(file), "old").unwrap();
        }
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.org",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "base",
        ]);
        for file in files {
            std::fs::remove_file(root.join(file)).unwrap();
        }
        git(&["add", "-u", "staged", "back"]);
        std::fs::write(root.join("back"), "replacement").unwrap();
        let mut state = super::NativeGit::default();
        state.results = super::Request {
            folders: vec![root.clone()],
        }
        .scan();
        let mut dir = super::Directory::new(1, super::Location::Local(root.clone()));
        dir.entries = super::read_directory(&root, true, dir.sort).unwrap().into();
        assert_eq!(state.deleted_names(&dir, false), ["gone", "staged"]);
        assert_eq!(
            state.deleted_names(&dir, true),
            [".hidden", "gone", "staged"]
        );
        let rules = crate::sorting::Sorting::default();
        state.sync_deleted(&mut dir, false, &rules);
        assert_eq!(
            dir.entries
                .iter()
                .filter(|e| !e.parent && !e.directory)
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>(),
            ["back", "gone", "staged"]
        );
        let entry = dir.entries.iter().position(|e| e.name == "gone").unwrap();
        dir.cursor = entry;
        assert!(dir.cursor_entry().unwrap().deleted);
        assert!(dir.focused().is_none());
        assert!(dir.selected().is_empty());
        dir.toggle_mark();
        assert!(dir.marked.is_empty());
        let head = state.repository(&root).unwrap().head.as_deref();
        for name in ["gone", "staged"] {
            assert_eq!(
                crate::git_client::committed_text(
                    &root,
                    std::path::Path::new(name),
                    head,
                    false,
                    1024
                )
                .as_deref(),
                Some("old")
            );
            assert!(!root.join(name).exists());
        }
        dir.select_all();
        assert!(
            !dir.marked
                .contains(&super::Location::Local(root.join("gone")))
        );
    }

    #[test]
    fn deleted_rows_follow_extension_sort_and_disappear_on_restore() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .current_dir(&root)
                .status()
                .unwrap()
                .success()
        );
        let mut dir = super::Directory::new(2, super::Location::Local(root.clone()));
        dir.sort = super::SortOrder::Extension;
        let mut entries = vec![];
        for name in ["last.css", "first.txt"] {
            entries.push(super::Entry {
                name: name.into(),
                path: root.join(name).into(),
                deleted: false,
                directory: false,
                symlink: false,
                size: 5,
                modified: 1.,
                hidden: false,
                parent: false,
                loading: false,
                mode: 0,
            });
        }
        dir.entries = entries.into();
        dir.cursor = 1;
        let mut state = super::NativeGit::default();
        let mut repo = crate::git_client::snapshot(&root).unwrap();
        repo.files.push(crate::git_client::FileChange {
            path: "demo.rs".into(),
            group: crate::git_client::Group::Unstaged,
            change: super::Change::Deleted,
            previous: None,
        });
        state
            .results
            .insert(root.clone(), (root, Ok(std::sync::Arc::new(repo))));
        let rules = crate::sorting::Sorting::default();
        state.sync_deleted(&mut dir, true, &rules);
        assert_eq!(
            dir.entries
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>(),
            ["last.css", "demo.rs", "first.txt"]
        );
        assert_eq!(dir.focused().unwrap().name, "first.txt");
        state.results.clear();
        state.sync_deleted(&mut dir, true, &rules);
        assert_eq!(dir.entries.len(), 2);
        assert_eq!(dir.focused().unwrap().name, "first.txt");
    }

    #[test]
    fn navigation_reuses_only_the_confirmed_work_tree() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let child = root.join("src");
        std::fs::create_dir(&child).unwrap();
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .arg(&root)
                .status()
                .unwrap()
                .success()
        );
        let file = child.join("new.rs");
        std::fs::write(&file, "fn main() {}").unwrap();
        let mut state = super::NativeGit::default();
        state.previous = super::Request {
            folders: vec![root.clone()],
        }
        .scan();
        let original = state.previous[&root].1.as_ref().unwrap().clone();
        state.reuse(
            &child,
            child.clone(),
            crate::git_client::discover(&child).as_deref(),
        );
        assert!(std::sync::Arc::ptr_eq(
            &original,
            &state.snapshot(&child).unwrap()
        ));
        assert_eq!(
            state.repository(&child).unwrap().change(&file),
            Some(crate::git_client::Change::Untracked)
        );
        std::fs::create_dir(child.join(".git")).unwrap();
        state.reuse(
            &child,
            child.clone(),
            crate::git_client::discover(&child).as_deref(),
        );
        assert!(state.repository(&child).is_none());
    }

    #[test]
    fn trust_is_required_even_with_global_or_workspace_opt_in() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let catalog = crate::configuration::Catalog::with_test_git();
        let mut settings = super::Settings::default();
        settings
            .vscode
            .configuration
            .insert("git.autofetch".into(), json!(true));
        let get = |s: &super::Settings| super::fetch_policy(s, &catalog, &root);
        assert_eq!(get(&settings), None);
        settings.trusted_folders.push(root.clone());
        assert_eq!(get(&settings), Some((false, Duration::from_secs(180))));
        settings
            .vscode
            .project_layers
            .entry(root.clone())
            .or_default()
            .insert("git.autofetch".into(), json!(false));
        assert_eq!(get(&settings), None);
        settings
            .vscode
            .project_layers
            .get_mut(&root)
            .unwrap()
            .insert("git.autofetch".into(), json!("all"));
        assert_eq!(get(&settings), Some((true, Duration::from_secs(180))));
        settings.trusted_folders.clear();
        assert_eq!(get(&settings), None);
    }

    #[test]
    fn offer_waits_for_trust_and_project_settings_and_respects_explicit_choices() {
        let mut s = super::Settings::default();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        s.trusted_folders.push(root.clone());
        assert!(!super::should_offer_fetch(&s, &root));
        s.vscode
            .project_layers
            .insert(root.clone(), Default::default());
        assert!(super::should_offer_fetch(&s, &root));
        s.vscode
            .project_layers
            .get_mut(&root)
            .unwrap()
            .insert("git.autofetch".into(), json!(false));
        assert!(!super::should_offer_fetch(&s, &root));
        s.vscode.project_layers.get_mut(&root).unwrap().clear();
        for value in [json!(true), json!(false), json!("all")] {
            s.vscode.configuration.insert("git.autofetch".into(), value);
            assert!(!super::should_offer_fetch(&s, &root));
        }
        s.vscode.configuration.clear();
        s.trusted_folders.clear();
        assert!(!super::should_offer_fetch(&s, &root));
    }
    #[test]
    fn auto_fetch_modes_and_cadence() {
        assert_eq!(policy(None, None), None);
        assert_eq!(policy(Some(json!(false)), None), None);
        assert_eq!(policy(Some(json!("true")), None), None);
        assert_eq!(
            policy(Some(json!(true)), None),
            Some((false, Duration::from_secs(180)))
        );
        assert_eq!(
            policy(Some(json!("all")), Some(json!(12))),
            Some((true, Duration::from_secs(12)))
        );
        let mut t = Timer::default();
        let now = Instant::now();
        let period = Duration::from_secs(180);
        assert!(t.due(now, period));
        t.running = true;
        assert!(!t.due(now + period, period));
        t.finish(now, false);
        assert!(!t.due(now + period - Duration::from_secs(1), period));
        assert!(t.due(now + period, period));
        t.finish(now, true);
        assert!(!t.due(now + period, period));
    }

    #[test]
    fn prompt_is_shared_and_remembered_unless_deferred() {
        use crate::state_db::StateDb;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state.sqlite3");
        let first = StateDb::open(&file).unwrap();
        let second = StateDb::open(&file).unwrap();
        assert!(first.claim_fetch_prompt().unwrap());
        assert!(!second.claim_fetch_prompt().unwrap());
        first.defer_fetch_prompt().unwrap();
        assert!(second.claim_fetch_prompt().unwrap());
        assert!(!StateDb::open(&file).unwrap().claim_fetch_prompt().unwrap());
    }
}

impl NativeGit {
    pub(super) fn gutter_base(
        &self,
        path: &Path,
    ) -> Option<(PathBuf, PathBuf, Option<String>, bool)> {
        let (dir, result) = self.results.get(path.parent()?)?;
        let repo = result.as_ref().ok()?;
        let file = dir.join(path.file_name()?);
        Some((
            repo.root.clone(),
            file.strip_prefix(&repo.root).ok()?.to_owned(),
            repo.head.clone(),
            matches!(
                repo.change(&file),
                Some(Change::Added | Change::Untracked | Change::Renamed)
            ),
        ))
    }
}
