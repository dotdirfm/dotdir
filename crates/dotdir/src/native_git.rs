//! Keep Git I/O off the UI thread. Both panels share one scan per work tree.
use super::*;
use dotdir_git::{Change, Snapshot};

#[derive(Default, Clone, PartialEq, Eq)]
struct Request {
    folders: Vec<PathBuf>,
    trusted: Vec<PathBuf>,
}

type Results = HashMap<PathBuf, (PathBuf, Arc<Snapshot>)>;

impl Request {
    fn scan(&self) -> Results {
        let mut repos = HashMap::new();
        let mut results = Results::new();
        for folder in &self.folders {
            let Ok(dir) = folder.canonicalize() else {
                continue;
            };
            let Some(root) = dotdir_git::discover(&dir, &self.trusted) else {
                continue;
            };
            let snapshot = repos
                .entry(root.clone())
                .or_insert_with(|| Snapshot::read(&root).ok().map(Arc::new));
            if let Some(snapshot) = snapshot {
                results.insert(folder.clone(), (dir, snapshot.clone()));
            }
        }
        results
    }
}

#[derive(Default)]
pub(crate) struct NativeGit {
    request: Request,
    results: Results,
    pending: Option<mpsc::Receiver<(Request, Results, bool, Duration)>>,
    next: Option<Instant>,
    next_poll: Option<Instant>,
}

impl NativeGit {
    pub fn repository(&self, folder: &Path) -> Option<&Snapshot> {
        self.results.get(folder).map(|(_, repo)| repo.as_ref())
    }

    pub fn change(&self, directory: &Directory, entry: &Entry) -> Option<Change> {
        if entry.parent {
            return None;
        }
        let (dir, repo) = self.results.get(directory.path.local()?)?;
        repo.change(&dir.join(entry.path.local()?.file_name()?))
    }
}

impl DotDir {
    pub(super) fn poll_native_git(&mut self, cx: &Context<Self>) -> bool {
        let now = Instant::now();
        if self.native_git.next_poll.is_some_and(|next| now < next) {
            return false;
        }
        self.native_git.next_poll = Some(now + Duration::from_millis(100));
        let mut request = Request::default();
        if !self.settings.trusted_folders.is_empty()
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
        let trusted = if request.folders.is_empty() {
            &[][..]
        } else {
            self.settings.trusted_folders.as_slice()
        };
        let state = &mut self.native_git;
        let mut changed = false;
        if state.request.folders != request.folders || state.request.trusted != trusted {
            if state.request.trusted != trusted {
                state.results.clear();
            }
            state.results.retain(|p, _| request.folders.contains(p));
            request.trusted = trusted.to_vec();
            state.request = request;
            state.next = None;
            changed = true;
        }
        if let Some(rx) = &state.pending {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return changed,
                Ok((request, results, updated, elapsed)) if request == state.request => {
                    state.results = results;
                    changed |= updated;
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
