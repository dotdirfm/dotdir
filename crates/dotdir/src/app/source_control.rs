use super::*;
#[path = "source_control_provider.rs"]
pub(super) mod provider;
#[path = "repository_menu.rs"]
mod repository_menu;
use crate::git_client::{Action as GitAction, Change, FileChange, Group, Hunk, RecentCommit};
use crate::{app::prompt_ui::glyph, icon_theme::IconKind};
use dotdir_vcs_api::contribution::Feature;

const ROW_HEIGHT: f32 = 28.;
const HISTORY_LIMIT: usize = 40;

type HistoryResult = std::result::Result<Vec<RecentCommit>, String>;

struct History {
    head: String,
    pending: mpsc::Receiver<HistoryResult>,
    result: Option<HistoryResult>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChangeSection {
    Conflicts,
    Staged,
    Working,
}

impl ChangeSection {
    fn title(self) -> &'static str {
        match self {
            Self::Conflicts => tr_static!("source-control-title-conflicts"),
            Self::Staged => tr_static!("source-control-title-staged-changes"),
            Self::Working => tr_static!("source-control-title-changes"),
        }
    }

    fn includes(self, group: Group) -> bool {
        matches!(
            (self, group),
            (Self::Conflicts, Group::Conflict)
                | (Self::Staged, Group::Staged)
                | (Self::Working, Group::Unstaged | Group::Untracked)
        )
    }
}
use gpui_kit::{
    component::input::{Textarea, TextareaState},
    component::{
        IconName, Sizable,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
};
use std::ffi::OsStr;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ChangeSort {
    Name,
    #[default]
    Path,
    Status,
}

#[derive(Clone, Default)]
struct ListOptions {
    tree: bool,
    sort: ChangeSort,
    folded: Vec<(ChangeSection, PathBuf)>,
}

enum ListRow {
    Section(ChangeSection, usize, bool),
    Folder(ChangeSection, PathBuf, usize, bool),
    File(usize, usize),
}

type Entry<'a> = (usize, &'a Path, &'static str);

#[derive(Default)]
struct ChangeTree<'a> {
    directories: std::collections::BTreeMap<&'a OsStr, ChangeTree<'a>>,
    files: Vec<Entry<'a>>,
}

impl ListOptions {
    fn sorted(&self, files: &mut [Entry<'_>]) {
        files.sort_by(|(_, a, a_status), (_, b, b_status)| {
            match self.sort {
                ChangeSort::Name => a.file_name().cmp(&b.file_name()),
                ChangeSort::Path => a.cmp(b),
                ChangeSort::Status => a_status.cmp(b_status),
            }
            .then_with(|| a.cmp(b))
        });
    }

    fn rows<'a>(
        &self,
        section: ChangeSection,
        files: impl Iterator<Item = Entry<'a>>,
    ) -> Vec<ListRow> {
        if !self.tree {
            let mut files: Vec<_> = files.collect();
            self.sorted(&mut files);
            return files
                .into_iter()
                .map(|(i, _, _)| ListRow::File(i, 0))
                .collect();
        }
        let mut tree = ChangeTree::default();
        for entry @ (_, path, _) in files {
            let mut level = &mut tree;
            if let Some(parent) = path.parent() {
                for part in parent.components() {
                    level = level.directories.entry(part.as_os_str()).or_default();
                }
            }
            level.files.push(entry);
        }
        let mut rows = Vec::new();
        let mut pending = vec![(PathBuf::new(), 0, tree)];
        while let Some((path, depth, mut level)) = pending.pop() {
            if !path.as_os_str().is_empty() {
                let expanded = !self
                    .folded
                    .iter()
                    .any(|(group, dir)| *group == section && dir == &path);
                rows.push(ListRow::Folder(section, path.clone(), depth - 1, expanded));
                if !expanded {
                    continue;
                }
            }
            self.sorted(&mut level.files);
            rows.extend(
                level
                    .files
                    .into_iter()
                    .map(|(i, _, _)| ListRow::File(i, depth)),
            );
            pending.extend(
                level
                    .directories
                    .into_iter()
                    .rev()
                    .map(|(name, child)| (path.join(name), depth + 1, child)),
            );
        }
        rows
    }
}

fn reveal_row_action(button: Stateful<Div>) -> Stateful<Div> {
    button
        .opacity(0.)
        .group_hover("scm-file-row", |s| s.opacity(1.))
        .focus_visible(|s| s.opacity(1.))
}
pub(crate) struct Page {
    pub(super) features: Vec<Feature>,
    pub id: u64,
    pub root: PathBuf,
    pub message: Entity<TextareaState>,
    repository: repository_menu::State,
    confirm: Option<FileChange>,
    hunks: Option<(FileChange, Vec<Hunk>)>,
    collapsed: Vec<ChangeSection>,
    history_open: bool,
    history: Option<History>,
    _message_subscription: Subscription,
    external: Option<provider::State>,
    options: ListOptions,
}

pub(super) fn label(path: &Path) -> String {
    crate::display_name::display_name(&path.to_string_lossy()).into_owned()
}

impl Page {
    fn has_menu(&self) -> bool {
        self.features
            .iter()
            .any(|f| matches!(f, Feature::Branches | Feature::Remotes | Feature::Stash))
    }

    fn new(id: u64, root: PathBuf, window: &mut Window, cx: &mut Context<DotDir>) -> Self {
        let message = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder(crate::tr!("scm-message"))
        });
        let message_subscription = cx.subscribe(&message, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            id,
            features: crate::git_client::features(&root),
            root,
            message,
            _message_subscription: message_subscription,
            external: None,
            options: ListOptions::default(),
            repository: repository_menu::State::new(window, cx),
            confirm: None,
            hunks: None,
            collapsed: Vec::new(),
            history_open: true,
            history: None,
        }
    }
    pub(super) fn poll_history(&mut self, head: Option<&str>, cx: &Context<DotDir>) -> bool {
        if !self.history_open || !self.features.contains(&Feature::History) {
            return false;
        }
        let Some(head) = head else {
            return self.history.take().is_some();
        };
        if let Some(history) = &mut self.history
            && history.head == head
        {
            if history.result.is_some() {
                return false;
            }
            history.result = match history.pending.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(tr_static!(
                    "source-control-poll-history-history-worker-stopped"
                )
                .into())),
            };
            return history.result.is_some();
        }
        let root = self.root.clone();
        let tip = head.to_owned();
        let (sender, pending) = mpsc::channel();
        cx.background_executor()
            .spawn(async move {
                let _ = sender.send(
                    crate::git_client::recent_commits(&root, &tip, HISTORY_LIMIT)
                        .map_err(|error| error.to_string()),
                );
            })
            .detach();
        self.history = Some(History {
            head: head.to_owned(),
            pending,
            result: None,
        });
        true
    }

    pub(super) fn has_external_provider(&self) -> bool {
        self.external.is_some()
    }

    pub fn title(&self) -> String {
        crate::tr!(
            "scm-title",
            repo = label(Path::new(self.root.file_name().unwrap_or_default()))
        )
    }
    pub fn duplicate(&self, id: u64, window: &mut Window, cx: &mut Context<DotDir>) -> Self {
        let mut page = Self::new(id, self.root.clone(), window, cx);
        page.collapsed.clone_from(&self.collapsed);
        page.external = self.external.as_ref().map(provider::State::duplicate);
        page.options = self.options.clone();
        page.history_open = self.history_open;
        let value = self.message.read(cx).value();
        page.message
            .update(cx, |s, cx| s.set_value(value, window, cx));
        page
    }
}

enum Job {
    StageAll(Vec<FileChange>),
    File(FileChange, GitAction),
    Commit(String),
}

impl DotDir {
    pub(crate) fn open_source_control(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let location = self.pane_location(self.active);
        let git_root = location
            .local()
            .and_then(|folder| self.native_git.repository(folder))
            .map(|repo| repo.root.clone());
        if let Some((root, provider)) = location
            .local()
            .and_then(|folder| self.source_control_provider(folder))
            .filter(|(root, _)| {
                git_root
                    .as_ref()
                    .is_none_or(|git| root.starts_with(git) && root != git)
            })
        {
            let id = self.show_source_control(root, Some(provider), window, cx);
            self.run_external_source_control(id, dotdir_vcs_api::Request::Status, window, cx);
            return;
        }
        if let Some(root) = location
            .local()
            .and_then(|dir| self.native_git.ownership_blocked(dir))
        {
            self.prompt_git_trust(root.to_owned(), window, cx);
            return;
        }
        if let Some(error) = location
            .local()
            .and_then(|dir| self.native_git.scan_error(dir))
        {
            self.error(crate::tr!("scm-error", error = error), cx);
            return;
        }
        let Some(repo) = location
            .local()
            .and_then(|dir| self.native_git.repository(dir))
        else {
            self.error(crate::tr!("scm-no-provider"), cx);
            return;
        };
        self.show_source_control(repo.root.clone(), None, window, cx);
    }

    fn show_source_control(
        &mut self,
        root: PathBuf,
        provider: Option<provider::Provider>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        for (pane, p) in self.panes.iter().enumerate() {
            if let Some(index) = p.tabs.iter().position(
                |t| matches!(&t.content,TabContent::SourceControl(page) if page.root==root
                    && page.external.as_ref().map(|state| &state.provider.id) == provider.as_ref().map(|p| &p.id)),
            ) {
                let TabContent::SourceControl(page) = &p.tabs[index].content else { unreachable!() };
                let id = page.id;
                self.set_tab(pane, index, window, cx);
                return id;
            }
        }
        let pane = 1 - self.active;
        let id = self.id();
        let mut page = Page::new(id, root, window, cx);
        page.external = provider.map(provider::State::new);
        self.panes[pane].insert_after_active(Tab::new(TabContent::SourceControl(Box::new(page))));
        self.set_tab(pane, self.panes[pane].active, window, cx);
        id
    }

    fn scm_page(&mut self, id: u64) -> Option<&mut Page> {
        let (pane, index) = self.tab_position(id)?;
        match &mut self.panes[pane].tabs[index].content {
            TabContent::SourceControl(page) => Some(page),
            _ => None,
        }
    }

    fn run_git(&mut self, id: u64, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        if self.native_git.busy {
            return;
        }
        let Some(page) = self.scm_page(id) else {
            return;
        };
        let root = page.root.clone();
        let message = page.message.clone();
        let confirmed = page.confirm.take();
        page.hunks = None;
        if let Job::File(file, GitAction::Discard) = &job {
            if confirmed.as_ref() != Some(file) {
                return;
            }
            let path = root.join(&file.path);
            if self.documents.values().any(|doc| {
                (doc.dirty() || doc.saving())
                    && doc.path.local().is_some_and(|p| {
                        p == path || same_file::is_same_file(p, &path).unwrap_or(false)
                    })
            }) {
                self.error(
                    tr_static!("source-control-run-git-save-or-close-the-unsaved-editor"),
                    cx,
                );
                return;
            }
        }
        if matches!(job, Job::Commit(_)) && !self.settings.trusts(&root) {
            self.open_workspace_trust(Some(root), window, cx);
            return;
        }
        self.native_git.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (root, job, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = match &job {
                        Job::StageAll(files) => {
                            crate::git_client::stage_all(&root, files).map(|_| vec![])
                        }
                        Job::Commit(text) => crate::git_client::commit(&root, text).map(|_| vec![]),
                        Job::File(file, action) => {
                            crate::git_client::perform(&root, file, action.clone())
                        }
                    };
                    (root, job, result)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.native_git.busy = false;
                this.native_git.invalidate();
                this.refresh_git_diffs(&root);
                match result {
                    Err(e) => this.report_error("Git", &e, cx),
                    Ok(hunks) => match job {
                        Job::Commit(text) => {
                            if message.read(cx).value().as_str() == text {
                                message.update(cx, |s, cx| s.set_value("", window, cx));
                            }
                            this.status =
                                tr_static!("source-control-run-git-committed-staged-changes")
                                    .into();
                            this.refresh_all();
                        }
                        Job::File(file, GitAction::Hunks) => {
                            if let Some(page) = this.scm_page(id) {
                                page.hunks = Some((file, hunks));
                            }
                        }
                        Job::File(_, GitAction::Discard) => this.refresh_all(),
                        _ => {}
                    },
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_source_control(&self, page: &Page, cx: &Context<Self>) -> AnyElement {
        if let Some(state) = &page.external {
            return self.render_external_source_control(page, state, cx);
        }
        let id = page.id;
        let p = self.palette;
        let mut body = div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .text_color(p.fg)
            .text_size(px(13.))
            .gap_2()
            .p_3();
        if page.repository.visible {
            return self.render_repository_menu(page, cx);
        }
        let Some(repo) = self.native_git.snapshot(&page.root) else {
            if let Some(error) = self.native_git.scan_error(&page.root) {
                return body
                    .child(crate::tr!("scm-error", error = error))
                    .into_any_element();
            }
            return body.child(crate::tr!("scm-unavailable")).into_any_element();
        };
        let branch = repo.branch.clone();
        let root = label(&page.root);
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .pb_2()
                .border_b_1()
                .border_color(p.inactive_outline())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(
                            tr_static!("source-control-render-source-control-source-control"),
                        ))
                        .child(
                            div()
                                .id(("scm-branch", id))
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_size(px(11.))
                                .text_color(p.muted)
                                .children(glyph("git-branch"))
                                .child(div().truncate().child(branch))
                                .tooltip(move |w, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(root.clone())
                                        .build(w, cx)
                                }),
                        ),
                )
                .child(self.scm_icon(
                    ("scm-refresh", id),
                    "refresh",
                    tr_static!("source-control-render-source-control-refresh-git-status"),
                    move |this, _, cx| {
                        this.native_git.invalidate();
                        if let Some(page) = this.scm_page(id) {
                            page.history = None;
                        }
                        cx.notify();
                    },
                    cx,
                ))
                .when(page.has_menu(), |row| {
                    row.child(self.scm_icon(
                        ("scm-repository", id),
                        "ellipsis",
                        tr_static!("source-control-render-source-control-repository-actions"),
                        move |this, w, cx| {
                            this.repository_action(id, None, w, cx);
                        },
                        cx,
                    ))
                })
                .child(self.scm_list_options(page, cx)),
        );
        if repo.has_remote
            && page.features.contains(&Feature::Remotes)
            && self.config_catalog.properties.contains_key("git.autofetch")
        {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(self.button(
                        "auto-fetch",
                        self.auto_fetch_label(&page.root),
                        |this, w, cx| this.open_auto_fetch_settings(w, cx),
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(tr_static!("source-control-render-source-control-incoming-counts-use-the-last-fetched")),
                    ),
            );
        }
        if let Some((file, hunks)) = &page.hunks {
            let action = if file.group == Group::Staged {
                tr_static!("git-hunk-unstage")
            } else {
                tr_static!("git-hunk-stage")
            };
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.button(
                        "back-git",
                        tr_static!("source-control-render-source-control-back"),
                        move |this, _, cx| {
                            if let Some(page) = this.scm_page(id) {
                                page.hunks = None;
                            }
                            cx.notify()
                        },
                        cx,
                    ))
                    .child(label(&file.path)),
            );
            let mut list = div()
                .id(("git-hunks", id))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll();
            for (i, hunk) in hunks.iter().enumerate() {
                let file = file.clone();
                let h = hunk.clone();
                list = list.child(
                    div()
                        .mb_3()
                        .p_2()
                        .rounded_md()
                        .bg(p.secondary)
                        .child(self.button(
                            ("apply-hunk", i),
                            action,
                            move |this, w, cx| {
                                this.run_git(
                                    id,
                                    Job::File(file.clone(), GitAction::Apply(h.clone())),
                                    w,
                                    cx,
                                )
                            },
                            cx,
                        ))
                        .children(hunk.preview.lines().map(|line| {
                            div()
                                .text_color(if line.starts_with('-') {
                                    p.git.deleted
                                } else if line.starts_with('+') {
                                    p.git.added
                                } else {
                                    p.fg
                                })
                                .child(line.to_owned())
                        })),
                );
            }
            return body.child(list).into_any_element();
        }
        let staged = repo
            .files
            .iter()
            .filter(|file| file.group == Group::Staged)
            .count();
        let conflicts = repo.files.iter().any(|file| file.group == Group::Conflict);
        let busy = self.native_git.busy;
        let has_message = !page.message.read(cx).value().trim().is_empty();
        let can_commit = staged > 0 && !conflicts && !busy && has_message;
        let shortcut = if cfg!(target_os = "macos") {
            "⌘ Enter"
        } else {
            "Ctrl+Enter"
        };
        let status = if busy {
            crate::tr!("scm-busy")
        } else if conflicts {
            crate::tr!("scm-conflicts")
        } else if repo.files.is_empty() {
            crate::tr!("scm-clean")
        } else if staged == 0 {
            crate::tr!("scm-stage")
        } else if self.settings.trust_source(&page.root).is_none() {
            crate::tr!("scm-trust")
        } else {
            shortcut.to_owned()
        };
        let commit_label = if staged == 0 {
            crate::tr!("scm-commit")
        } else {
            crate::tr!("scm-commit-count", count = staged)
        };
        let commit = if can_commit {
            self.primary_button(
                ("scm-commit", id),
                commit_label,
                move |this, w, cx| {
                    this.commit_from_source_control(id, w, cx);
                },
                cx,
            )
            .w_full()
            .flex()
            .justify_center()
            .into_any_element()
        } else {
            div()
                .w_full()
                .flex()
                .justify_center()
                .rounded(px(3.))
                .border_1()
                .border_color(p.inactive_outline())
                .py(px(3.))
                .bg(p.secondary)
                .text_color(p.muted)
                .child(commit_label)
                .into_any_element()
        };
        let message = page.message.clone();
        if page.features.contains(&Feature::Commit) {
            body = body.child(
                div()
                    .id(("scm-compose", id))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .capture_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                        let key = e.keystroke.key.as_str();
                        let m = e.keystroke.modifiers;
                        if !e.is_held
                            && matches!(key, "enter" | "return")
                            && if cfg!(target_os = "macos") {
                                m.platform && !m.control
                            } else {
                                m.control && !m.platform
                            }
                            && !m.alt
                            && !m.shift
                            && message.read(cx).focus_handle(cx).is_focused(w)
                        {
                            w.prevent_default();
                            cx.stop_propagation();
                            this.commit_from_source_control(id, w, cx);
                        }
                    }))
                    .child(
                        Textarea::new(&page.message)
                            .aria_label(crate::tr!("scm-message"))
                            .bg(p.input)
                            .rounded_md()
                            .p_2(),
                    )
                    .child(commit)
                    .child(div().text_size(px(11.)).text_color(p.muted).child(status)),
            );
        }
        if let Some(file) = &page.confirm {
            let trash = file.group == Group::Untracked;
            let prompt = if trash {
                crate::tr!(
                    "source-control-render-source-control-move-to-trash-detail",
                    path = (label(&file.path)).to_string()
                )
            } else {
                crate::tr!(
                    "source-control-render-source-control-discard-unstaged-changes-to-this",
                    path = (label(&file.path)).to_string()
                )
            };
            let file = file.clone();
            body = body.child(
                div()
                    .p_2()
                    .rounded_md()
                    .bg(p.secondary)
                    .child(prompt)
                    .child(
                        div()
                            .mt_2()
                            .flex()
                            .gap_2()
                            .child(self.button(
                                "cancel-discard",
                                tr_static!("source-control-render-source-control-cancel"),
                                move |this, _, cx| {
                                    if let Some(page) = this.scm_page(id) {
                                        page.confirm = None;
                                    }
                                    cx.notify()
                                },
                                cx,
                            ))
                            .child(self.button(
                                "confirm-discard",
                                if trash {
                                    tr_static!("source-control-render-source-control-move-to-trash")
                                } else {
                                    tr_static!(
                                        "source-control-render-source-control-discard-changes"
                                    )
                                },
                                move |this, w, cx| {
                                    this.run_git(
                                        id,
                                        Job::File(file.clone(), GitAction::Discard),
                                        w,
                                        cx,
                                    )
                                },
                                cx,
                            )),
                    ),
            );
        }
        let mut rows = Vec::new();
        for section in [
            ChangeSection::Conflicts,
            ChangeSection::Staged,
            ChangeSection::Working,
        ] {
            let files: Vec<_> = repo
                .files
                .iter()
                .enumerate()
                .filter(|(_, file)| section.includes(file.group))
                .map(|(index, file)| (index, file.path.as_path(), file.change.badge()))
                .collect();
            if files.is_empty() {
                continue;
            }
            let expanded = !page.collapsed.contains(&section);
            rows.push(ListRow::Section(section, files.len(), expanded));
            if expanded {
                rows.extend(page.options.rows(section, files.into_iter()));
            }
        }
        let tree = page.options.tree;
        let features = page.features.clone();
        let history = features
            .contains(&Feature::History)
            .then(|| self.render_source_history(page, repo.head.as_deref(), cx));
        let view = cx.entity();
        let changes = if rows.is_empty() {
            div().flex_1().min_h_0().into_any_element()
        } else {
            uniform_list(("source-files", id), rows.len(), move |range, _, cx| {
                view.update(cx, |this, cx| {
                    range
                        .map(|i| match &rows[i] {
                            ListRow::Section(section, count, expanded) => {
                                let section = *section;
                                let mut heading =
                                    this.change_heading(id, i, section, *count, *expanded, cx);
                                if features.contains(&Feature::Staging)
                                    && section == ChangeSection::Working
                                    && !busy
                                    && !conflicts
                                {
                                    heading = heading.child(this.scm_icon(
                                        ("scm-stage-all", id),
                                        "add",
                                        tr_static!("source-control-render-source-control-stage-all-saved-changes"),
                                        move |this, w, cx| {
                                            let Some(root) =
                                                this.scm_page(id).map(|p| p.root.clone())
                                            else {
                                                return;
                                            };
                                            if let Some(repo) = this.native_git.snapshot(&root)
                                                && !repo
                                                    .files
                                                    .iter()
                                                    .any(|file| file.group == Group::Conflict)
                                            {
                                                this.run_git(
                                                    id,
                                                    Job::StageAll(repo.files.clone()),
                                                    w,
                                                    cx,
                                                );
                                            }
                                        },
                                        cx,
                                    ));
                                }
                                heading.into_any_element()
                            }
                            ListRow::Folder(section, path, depth, expanded) => this
                                .change_folder(id, i, *section, path, *depth, *expanded, cx)
                                .into_any_element(),
                            ListRow::File(index, depth) => this.source_row(
                                id,
                                *index,
                                &repo.root,
                                &features,
                                &repo.files[*index],
                                tree,
                                *depth,
                                cx,
                            ),
                        })
                        .collect()
                })
            })
            .flex_1()
            .min_h_0()
            .into_any_element()
        };
        body.child(changes).children(history).into_any_element()
    }

    fn scm_list_options(&self, page: &Page, cx: &Context<Self>) -> impl IntoElement {
        let id = page.id;
        let tree = page.options.tree;
        let sort = page.options.sort;
        let owner = cx.weak_entity();
        Button::new(("scm-view-options", id))
            .ghost()
            .xsmall()
            .icon(IconName::EllipsisVertical)
            .tooltip(tr_static!(
                "source-control-scm-list-options-view-and-sort-changes"
            ))
            .dropdown_menu(move |mut menu, _, _| {
                for (value, label) in [
                    (
                        false,
                        tr_static!("source-control-scm-list-options-view-as-list"),
                    ),
                    (
                        true,
                        tr_static!("source-control-scm-list-options-view-as-tree"),
                    ),
                ] {
                    let owner = owner.clone();
                    menu = menu.item(PopupMenuItem::new(label).checked(tree == value).on_click(
                        move |_, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                if let Some(page) = this.scm_page(id) {
                                    page.options.tree = value;
                                }
                                cx.notify();
                            });
                        },
                    ));
                }
                menu = menu.separator();
                for (value, label) in [
                    (
                        ChangeSort::Name,
                        tr_static!("source-control-scm-list-options-sort-by-name"),
                    ),
                    (
                        ChangeSort::Path,
                        tr_static!("source-control-scm-list-options-sort-by-path"),
                    ),
                    (
                        ChangeSort::Status,
                        tr_static!("source-control-scm-list-options-sort-by-status"),
                    ),
                ] {
                    let owner = owner.clone();
                    menu = menu.item(PopupMenuItem::new(label).checked(sort == value).on_click(
                        move |_, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                if let Some(page) = this.scm_page(id) {
                                    page.options.sort = value;
                                }
                                cx.notify();
                            });
                        },
                    ));
                }
                menu
            })
    }

    fn change_heading(
        &self,
        id: u64,
        index: usize,
        section: ChangeSection,
        count: usize,
        expanded: bool,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .w_full()
            .h(px(ROW_HEIGHT))
            .flex()
            .items_center()
            .bg(self.palette.secondary)
            .child(self.scm_section(
                index,
                section.title(),
                expanded,
                Some(count),
                move |this, _, cx| {
                    if let Some(page) = this.scm_page(id) {
                        if expanded {
                            if !page.collapsed.contains(&section) {
                                page.collapsed.push(section);
                            }
                        } else {
                            page.collapsed.retain(|&item| item != section);
                        }
                    }
                    cx.notify();
                },
                cx,
            ))
    }

    fn change_folder(
        &self,
        id: u64,
        index: usize,
        section: ChangeSection,
        path: &Path,
        depth: usize,
        expanded: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let dir = path.to_owned();
        let name = path
            .file_name()
            .map_or_else(|| label(path), |name| label(Path::new(name)));
        let p = self.palette;
        div()
            .id(("scm-folder", index))
            .role(Role::Button)
            .aria_expanded(expanded)
            .tab_index(0)
            .w_full()
            .h(px(ROW_HEIGHT))
            .flex()
            .items_center()
            .gap_2()
            .pl(px(12. + depth as f32 * 14.))
            .cursor_pointer()
            .hover(move |s| s.bg(p.secondary))
            .children(glyph(if expanded {
                "chevron-down"
            } else {
                "chevron-right"
            }))
            .child(self.entry_icon(
                &name,
                if expanded {
                    IconKind::ExpandedFolder
                } else {
                    IconKind::Folder
                },
                15.,
            ))
            .child(div().truncate().child(name))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(page) = this.scm_page(id) {
                    let folded = &mut page.options.folded;
                    if let Some(index) = folded
                        .iter()
                        .position(|(group, path)| *group == section && *path == dir)
                    {
                        folded.remove(index);
                    } else {
                        folded.push((section, dir.clone()));
                    }
                }
                cx.notify();
            }))
    }

    fn commit_from_source_control(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.scm_page(id) else {
            return;
        };
        let root = page.root.clone();
        let message = page.message.read(cx).value().to_string();
        if !message.trim().is_empty()
            && self.native_git.snapshot(&root).is_some_and(|repo| {
                repo.files.iter().any(|file| file.group == Group::Staged)
                    && !repo.files.iter().any(|file| file.group == Group::Conflict)
            })
        {
            self.run_git(id, Job::Commit(message), w, cx);
        }
    }

    fn scm_icon(
        &self,
        id: impl Into<ElementId>,
        icon: &'static str,
        label: &'static str,
        activate: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(label)
            .tab_index(0)
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .size(px(24.))
            .rounded_sm()
            .cursor_pointer()
            .hover(move |s| s.bg(p.selected).text_color(p.selected_fg.unwrap_or(p.fg)))
            .children(glyph(icon))
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx))
            .on_click(cx.listener(move |this, _, w, cx| activate(this, w, cx)))
    }

    fn scm_section(
        &self,
        index: usize,
        title: &'static str,
        expanded: bool,
        count: Option<usize>,
        activate: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        div()
            .id(("scm-section", index))
            .role(Role::Button)
            .aria_expanded(expanded)
            .tab_index(0)
            .h(px(ROW_HEIGHT))
            .flex_1()
            .min_w_0()
            .px_2()
            .flex()
            .gap_2()
            .items_center()
            .cursor_pointer()
            .font_weight(FontWeight::SEMIBOLD)
            .hover(move |s| s.bg(p.selected).text_color(p.selected_fg.unwrap_or(p.fg)))
            .children(glyph(if expanded {
                "chevron-down"
            } else {
                "chevron-right"
            }))
            .child(div().flex_1().truncate().child(title))
            .when_some(count, |row, count| {
                row.child(
                    div()
                        .px_1()
                        .rounded_sm()
                        .text_size(px(11.))
                        .bg(p.input)
                        .text_color(p.muted)
                        .child(count.to_string()),
                )
            })
            .on_click(cx.listener(move |this, _, w, cx| activate(this, w, cx)))
    }

    fn render_source_history(&self, page: &Page, head: Option<&str>, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let id = page.id;
        let mut history = div()
            .flex()
            .flex_col()
            .min_h_0()
            .border_t_1()
            .border_color(p.inactive_outline())
            .child(
                div()
                    .flex()
                    .items_center()
                    .bg(p.secondary)
                    .child(self.scm_section(
                        usize::MAX,
                        tr_static!("source-control-render-source-history-recent-commits"),
                        page.history_open,
                        None,
                        move |this, _, cx| {
                            if let Some(page) = this.scm_page(id) {
                                page.history_open = !page.history_open;
                            }
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.scm_icon(
                        ("scm-history-compare", id),
                        "history",
                        tr_static!("source-control-render-source-history-compare-revisions"),
                        move |this, w, cx| {
                            this.open_git_diff(
                                id,
                                crate::git_client::Comparison::Revisions {
                                    base: String::new(),
                                    target: "HEAD".into(),
                                },
                                w,
                                cx,
                            );
                        },
                        cx,
                    )),
            );
        if !page.history_open {
            return history;
        }
        let current = page
            .history
            .as_ref()
            .filter(|history| Some(history.head.as_str()) == head);
        let note = if head.is_none() {
            tr_static!("source-control-render-source-history-no-commits-yet").into()
        } else {
            match current.and_then(|history| history.result.as_ref()) {
                Some(Ok(commits)) if !commits.is_empty() => {
                    let list = div()
                        .id(("scm-history-list", id))
                        .min_h_0()
                        .flex_1()
                        .overflow_y_scroll()
                        .children(commits.iter().enumerate().map(|(index, commit)| {
                            let target = commit.id.clone();
                            let tooltip =
                                format!("{} · {}\n{}", &target[..8], commit.author, commit.summary);
                            div()
                                .id(("scm-revision", index))
                                .role(Role::Button)
                                .tab_index(0)
                                .h(px(ROW_HEIGHT))
                                .px_2()
                                .flex()
                                .items_center()
                                .gap_2()
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(p.selected).text_color(p.selected_fg.unwrap_or(p.fg))
                                })
                                .child(
                                    div()
                                        .relative()
                                        .w(px(14.))
                                        .h_full()
                                        .flex_shrink_0()
                                        .when(index > 0 || commits.len() > 1, |rail| {
                                            rail.child(
                                                div()
                                                    .absolute()
                                                    .left(px(6.))
                                                    .w(px(1.))
                                                    .top(px(if index == 0 {
                                                        ROW_HEIGHT / 2.
                                                    } else {
                                                        0.
                                                    }))
                                                    .bottom(px(if index + 1 == commits.len() {
                                                        ROW_HEIGHT / 2.
                                                    } else {
                                                        0.
                                                    }))
                                                    .bg(p.accent.opacity(0.45)),
                                            )
                                        })
                                        .child(
                                            div()
                                                .absolute()
                                                .left(px(3.))
                                                .top(px((ROW_HEIGHT - 7.) / 2.))
                                                .size(px(7.))
                                                .bg(if commit.merge || index == 0 {
                                                    p.bg
                                                } else {
                                                    p.accent
                                                })
                                                .border_1()
                                                .border_color(p.accent)
                                                .rounded_full(),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .when(index == 0, |row| {
                                            row.font_weight(FontWeight::SEMIBOLD)
                                        })
                                        .child(commit.summary.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.muted)
                                        .child(target[..8].to_owned()),
                                )
                                .tooltip(move |w, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(tooltip.clone())
                                        .build(w, cx)
                                })
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.open_git_diff(
                                        id,
                                        crate::git_client::Comparison::Revisions {
                                            base: String::new(),
                                            target: target.clone(),
                                        },
                                        w,
                                        cx,
                                    );
                                }))
                        }));
                    let preferred_height = ROW_HEIGHT * (commits.len() + 1) as f32;
                    return history
                        .h(px(preferred_height.min(240.)))
                        .max_h(relative(0.32))
                        .child(list);
                }
                Some(Ok(_)) => {
                    tr_static!("source-control-render-source-history-no-commits-yet").into()
                }
                Some(Err(error)) => crate::tr!(
                    "source-control-render-source-history-could-not-load-history",
                    error = error.to_string()
                ),
                None => tr_static!("source-control-render-source-history-loading-history").into(),
            }
        };
        history = history.child(
            div()
                .p_2()
                .text_size(px(11.))
                .text_color(p.muted)
                .child(note),
        );
        history
    }

    fn source_row(
        &self,
        id: u64,
        i: usize,
        root: &Path,
        features: &[Feature],
        file: &FileChange,
        tree: bool,
        depth: usize,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let path = root.join(&file.path);
        let full_path = label(&file.path);
        let name = file
            .path
            .file_name()
            .map_or_else(|| full_path.clone(), |name| label(Path::new(name)));
        let directory = (!tree)
            .then(|| file.path.parent())
            .flatten()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(label);
        let color = match file.change {
            Change::Untracked => p.git.untracked,
            Change::Added => p.git.added,
            Change::Modified | Change::Mixed => p.git.modified,
            Change::Deleted => p.git.deleted,
            Change::Renamed => p.git.renamed,
            Change::Conflict => p.git.conflict,
        };
        let description = match file.change {
            Change::Untracked => tr_static!("source-control-source-row-untracked"),
            Change::Added => tr_static!("source-control-source-row-added"),
            Change::Modified => tr_static!("source-control-source-row-modified"),
            Change::Deleted => tr_static!("source-control-source-row-deleted"),
            Change::Renamed => tr_static!("source-control-source-row-renamed"),
            Change::Conflict => tr_static!("source-control-source-row-conflict"),
            Change::Mixed => tr_static!("source-control-source-row-multiple-changes"),
        };
        let tooltip = file.previous.as_ref().map_or_else(
            || format!("{full_path} · {description}"),
            |old| format!("{} → {full_path} · {description}", label(old)),
        );
        let dirty = self
            .documents
            .values()
            .any(|d| d.dirty() && d.path.local() == Some(path.as_path()));
        let tooltip = if dirty {
            crate::tr!(
                "source-control-source-row-git-actions-use-the-saved-file",
                tooltip = tooltip.to_string()
            )
        } else {
            tooltip
        };
        let comparison = if !features.contains(&Feature::Diff) {
            None
        } else {
            match file.group {
                Group::Staged => Some(crate::git_client::Comparison::Staged {
                    path: file.path.clone(),
                    previous: file.previous.clone(),
                }),
                Group::Conflict => None,
                _ => Some(crate::git_client::Comparison::Working(file.path.clone())),
            }
        };
        let edit_path = path.clone();
        let mut row = div()
            .id(("scm-file-row", i))
            .group("scm-file-row")
            .w_full()
            .h(px(ROW_HEIGHT))
            .pl(px(12. + depth as f32 * 14.))
            .pr_2()
            .flex()
            .items_center()
            .gap_1()
            .hover(move |s| s.bg(p.secondary))
            .child(
                div()
                    .id(("git-file", i))
                    .role(Role::Button)
                    .tab_index(0)
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(move |s| s.text_color(p.accent))
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tooltip.clone()).build(w, cx)
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .child(self.entry_icon(&name, IconKind::File, 15.)),
                    )
                    .child(div().min_w_0().truncate().child(name))
                    .when_some(directory, |row, directory| {
                        row.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(p.muted)
                                .child(directory),
                        )
                    })
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Some(query) = &comparison {
                            this.open_git_diff(id, query.clone(), w, cx);
                        } else if let Some((pane, _)) = this.tab_position(id) {
                            this.open_definition_preview(
                                1 - pane,
                                path.clone().into(),
                                None,
                                w,
                                cx,
                            );
                        }
                    })),
            )
            .when(dirty, |r| {
                r.child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .child(tr_static!("source-control-source-row-unsaved")),
                )
            });
        if features.contains(&Feature::Staging) && !self.native_git.busy {
            let action =
                |key: &'static str, icon: &'static str, title: &'static str, action: GitAction| {
                    let file = file.clone();
                    reveal_row_action(self.scm_icon(
                        (key, i),
                        icon,
                        title,
                        move |this, w, cx| {
                            this.run_git(id, Job::File(file.clone(), action.clone()), w, cx)
                        },
                        cx,
                    ))
                };
            if file.group != Group::Conflict && file.change != Change::Deleted {
                row = row.child(reveal_row_action(self.scm_icon(
                    ("git-edit", i),
                    "open-preview",
                    tr_static!("source-control-source-row-open-file"),
                    move |this, w, cx| {
                        if let Some((pane, _)) = this.tab_position(id) {
                            this.open_definition_preview(
                                1 - pane,
                                edit_path.clone().into(),
                                None,
                                w,
                                cx,
                            );
                        }
                    },
                    cx,
                )));
            }
            if file.change == Change::Modified {
                row = row.child(action(
                    "hunks",
                    "diff",
                    tr_static!("source-control-source-row-stage-or-unstage-hunks"),
                    GitAction::Hunks,
                ));
            }
            if file.group == Group::Staged {
                row = row.child(action(
                    "unstage",
                    "remove",
                    tr_static!("source-control-source-row-unstage-file"),
                    GitAction::Unstage,
                ));
            } else {
                if file.group != Group::Conflict {
                    let file = file.clone();
                    row = row.child(reveal_row_action(self.scm_icon(
                        ("discard", i),
                        "discard",
                        if file.group == Group::Untracked {
                            tr_static!("source-control-source-row-move-file-to-trash")
                        } else {
                            tr_static!("source-control-source-row-discard-changes")
                        },
                        move |this, _, cx| {
                            if let Some(page) = this.scm_page(id) {
                                page.confirm = Some(file.clone());
                            }
                            cx.notify();
                        },
                        cx,
                    )));
                }
                row = row.child(action(
                    "stage",
                    "add",
                    tr_static!("source-control-source-row-stage-file"),
                    GitAction::Stage,
                ));
            }
        }
        row = row.child(
            div()
                .w(px(18.))
                .flex_shrink_0()
                .text_center()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(file.change.badge()),
        );
        row.into_any_element()
    }
}

impl DotDir {
    pub(super) fn git_toolbar_enabled(&self, id: &str) -> bool {
        let pane = &self.panes[self.active];
        let Some(TabContent::SourceControl(page)) = pane.tabs.get(pane.active).map(|t| &t.content)
        else {
            return false;
        };
        if page.external.is_some() {
            return false;
        }
        let supported = match id {
            "git-stage-all" => page.features.contains(&Feature::Staging),
            "git-commit" => page.features.contains(&Feature::Commit),
            "git-history" => {
                page.features.contains(&Feature::History) && page.features.contains(&Feature::Diff)
            }
            "git-repository" => page.has_menu(),
            _ => true,
        };
        if !supported {
            return false;
        }
        if id == "git-stage-all" {
            return !self.native_git.busy
                && self.native_git.snapshot(&page.root).is_some_and(|repo| {
                    repo.files.iter().any(|f| f.group != Group::Staged)
                        && !repo.files.iter().any(|f| f.group == Group::Conflict)
                });
        }
        !self.native_git.busy
            && (id != "git-commit"
                || self.native_git.snapshot(&page.root).is_some_and(|repo| {
                    repo.files.iter().any(|f| f.group == Group::Staged)
                        && !repo.files.iter().any(|f| f.group == Group::Conflict)
                }))
    }
    pub(super) fn git_toolbar_run(&mut self, action: &str, w: &mut Window, cx: &mut Context<Self>) {
        if !self.git_toolbar_enabled(action) {
            return;
        }
        let pane = &self.panes[self.active];
        let TabContent::SourceControl(page) = &pane.tabs[pane.active].content else {
            return;
        };
        let id = page.id;
        match action {
            "git-stage-all" => {
                if let Some(repo) = self.native_git.snapshot(&page.root) {
                    self.run_git(id, Job::StageAll(repo.files.clone()), w, cx)
                }
            }
            "git-refresh" => self.native_git.invalidate(),
            "git-repository" => self.repository_action(id, None, w, cx),
            "git-history" => self.open_git_diff(
                id,
                crate::git_client::Comparison::Revisions {
                    base: String::new(),
                    target: "HEAD".into(),
                },
                w,
                cx,
            ),
            "git-commit" => self.commit_from_source_control(id, w, cx),
            _ => {}
        }
    }
}
