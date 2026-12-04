use super::*;
#[path = "repository_menu.rs"]
mod repository_menu;
use dotdir_git::{Action as GitAction, Change, FileChange, Group, Hunk};
use gpui_kit::{
    component::input::{Textarea, TextareaState},
    prelude::FluentBuilder,
};

pub(crate) struct Page {
    pub id: u64,
    pub root: PathBuf,
    pub message: Entity<TextareaState>,
    repository: repository_menu::State,
    confirm: Option<FileChange>,
    hunks: Option<(FileChange, Vec<Hunk>)>,
}

pub(super) fn label(path: &Path) -> String {
    crate::display_name::display_name(&path.to_string_lossy()).into_owned()
}

impl Page {
    fn new(id: u64, root: PathBuf, window: &mut Window, cx: &mut App) -> Self {
        let message = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder("Commit message")
        });
        Self {
            id,
            root,
            message,
            repository: repository_menu::State::new(window, cx),
            confirm: None,
            hunks: None,
        }
    }
    pub fn title(&self) -> String {
        format!(
            "Source Control · {}",
            label(Path::new(self.root.file_name().unwrap_or_default()))
        )
    }
    pub fn duplicate(&self, id: u64, window: &mut Window, cx: &mut App) -> Self {
        let page = Self::new(id, self.root.clone(), window, cx);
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
        if let Some(error) = location
            .local()
            .and_then(|dir| self.native_git.scan_error(dir))
        {
            self.error(format!("Could not read Git status. {error}"), cx);
            return;
        }
        let Some(repo) = location
            .local()
            .and_then(|dir| self.native_git.repository(dir))
        else {
            self.error("No Git repository is available for this tab. Check Bundled Git Status in Settings.",cx);
            return;
        };
        let root = repo.root.clone();
        for (pane, p) in self.panes.iter().enumerate() {
            if let Some(index) = p.tabs.iter().position(
                |t| matches!(&t.content,TabContent::SourceControl(page) if page.root==root),
            ) {
                self.set_tab(pane, index, window, cx);
                return;
            }
        }
        let pane = 1 - self.active;
        let page = Page::new(self.id(), root, window, cx);
        self.panes[pane].insert_after_active(Tab::new(TabContent::SourceControl(Box::new(page))));
        self.set_tab(pane, self.panes[pane].active, window, cx);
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
                (doc.dirty() || doc.saving)
                    && doc.path.local().is_some_and(|p| {
                        p == path || same_file::is_same_file(p, &path).unwrap_or(false)
                    })
            }) {
                self.error(
                    "Save or close the unsaved editor before discarding this file.",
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
                        Job::StageAll(files) => dotdir_git::stage_all(&root, files).map(|_| vec![]),
                        Job::Commit(text) => dotdir_git::commit(&root, text).map(|_| vec![]),
                        Job::File(file, action) => dotdir_git::perform(&root, file, action.clone()),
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
                            this.status = "Committed staged changes".into();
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
                    .child(format!("Could not read Git status. {error}"))
                    .into_any_element();
            }
            return body
                .child("Repository status unavailable. Check the folder and Bundled Git Status in Settings.")
                .into_any_element();
        };
        if repo.has_remote {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.button(
                        "auto-fetch",
                        self.auto_fetch_label(&page.root),
                        |this, w, cx| this.open_auto_fetch_settings(w, cx),
                        cx,
                    ))
                    .child(
                        div()
                            .text_color(p.muted)
                            .child("Incoming counts use the last fetched upstream."),
                    ),
            );
        }
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(crate::app::prompt_ui::icon_label("$(git-branch)"))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(repo.branch.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_color(p.muted)
                        .child(label(&page.root)),
                )
                .child(self.button(
                    "git-actions",
                    "Repository…",
                    move |this, w, cx| this.repository_action(id, None, w, cx),
                    cx,
                ))
                .child(self.button(
                    "git-history",
                    "History…",
                    move |this, w, cx| {
                        this.open_git_diff(
                            id,
                            dotdir_git::Comparison::Revisions {
                                base: String::new(),
                                target: "HEAD".into(),
                            },
                            w,
                            cx,
                        )
                    },
                    cx,
                ))
                .child(self.button(
                    "refresh-git",
                    "Refresh",
                    |this, _, cx| {
                        this.native_git.invalidate();
                        cx.notify()
                    },
                    cx,
                )),
        );
        if let Some((file, hunks)) = &page.hunks {
            let verb = if file.group == Group::Staged {
                "Unstage"
            } else {
                "Stage"
            };
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.button(
                        "back-git",
                        "Back",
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
                            format!("{verb} hunk"),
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
        body = body.child(Textarea::new(&page.message).bg(p.input).rounded_md().p_2());
        let staged = repo
            .files
            .iter()
            .filter(|f| f.group == Group::Staged)
            .count();
        let conflicts = repo.files.iter().any(|f| f.group == Group::Conflict);
        let mut bar = div().flex().items_center().gap_2();
        if self.native_git.busy {
            bar = bar.child("Working…");
        } else if conflicts {
            bar = bar.child("Resolve and stage conflicts before committing.");
        } else if staged > 0 {
            let input = page.message.clone();
            bar = bar.child(self.primary_button(
                "git-commit",
                format!("Commit staged ({staged})"),
                move |this, w, cx| {
                    let text = input.read(cx).value().to_string();
                    this.run_git(id, Job::Commit(text), w, cx)
                },
                cx,
            ));
            if self.settings.trust_source(&page.root).is_none() {
                bar = bar.child("Commit requires trust because Git may run hooks.");
            }
        } else {
            bar = bar.child(if repo.files.is_empty() {
                "Working tree is clean."
            } else {
                "Stage saved changes to commit them."
            });
        }
        body = body.child(bar);
        if let Some(file) = &page.confirm {
            let trash = file.group == Group::Untracked;
            let prompt = if trash {
                format!("Move {} to Trash?", label(&file.path))
            } else {
                format!(
                    "Discard unstaged changes to {}? This restores the index version and cannot be undone.",
                    label(&file.path)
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
                                "Cancel",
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
                                    "Move to Trash"
                                } else {
                                    "Discard changes"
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
        enum Row {
            Heading(String),
            File(usize),
        }
        let mut rows = vec![];
        for (group, title) in [
            (Group::Conflict, "Conflicts"),
            (Group::Staged, "Staged changes"),
            (Group::Unstaged, "Changes"),
            (Group::Untracked, "Untracked files"),
        ] {
            let start = rows.len();
            rows.push(Row::Heading(String::new()));
            rows.extend(
                repo.files
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| f.group == group)
                    .map(|(i, _)| Row::File(i)),
            );
            let count = rows.len() - start - 1;
            if count == 0 {
                rows.pop();
            } else {
                rows[start] = Row::Heading(format!("{title}   {count}"));
            }
        }
        let view = cx.entity();
        body.child(
            uniform_list(("source-files", id), rows.len(), move |range, _, cx| {
                view.update(cx, |this, cx| {
                    range
                        .map(|i| match &rows[i] {
                            Row::Heading(title) => div()
                                .h(px(36.))
                                .flex()
                                .items_center()
                                .px_2()
                                .bg(p.secondary)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title.clone())
                                .into_any_element(),
                            Row::File(index) => {
                                this.source_row(id, i, &repo.root, &repo.files[*index], cx)
                            }
                        })
                        .collect()
                })
            })
            .flex_1()
            .min_h_0(),
        )
        .into_any_element()
    }

    fn source_row(
        &self,
        id: u64,
        i: usize,
        root: &Path,
        file: &FileChange,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let path = root.join(&file.path);
        let full_path = label(&file.path);
        let name = match (file.path.file_name(), file.path.parent()) {
            (Some(name), Some(parent))
                if !parent.as_os_str().is_empty() && file.previous.is_none() =>
            {
                format!("{}   {}", label(Path::new(name)), label(parent))
            }
            _ => full_path.clone(),
        };
        let name = file
            .previous
            .as_ref()
            .map_or(name.clone(), |old| format!("{} → {name}", label(old)));
        let dirty = self
            .documents
            .values()
            .any(|d| d.dirty() && d.path.local() == Some(path.as_path()));
        let comparison = match file.group {
            Group::Staged => Some(dotdir_git::Comparison::Staged {
                path: file.path.clone(),
                previous: file.previous.clone(),
            }),
            Group::Conflict => None,
            _ => Some(dotdir_git::Comparison::Working(file.path.clone())),
        };
        let edit_path = path.clone();
        let mut row = div()
            .w_full()
            .h(px(36.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .child(div().text_color(p.accent).child(file.change.badge()))
            .child(
                div()
                    .id(("git-file", i))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .cursor_pointer()
                    .hover(|s| s.text_color(p.accent))
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(full_path.clone()).build(w, cx)
                    })
                    .child(name)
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
            .when(dirty, |r| r.child("Unsaved · disk only"));
        if self.native_git.busy {
            return row.into_any_element();
        }
        let action = |key: &'static str, title: &'static str, action: GitAction| {
            let file = file.clone();
            self.button(
                (key, i),
                title,
                move |this, w, cx| this.run_git(id, Job::File(file.clone(), action.clone()), w, cx),
                cx,
            )
        };
        if file.group != Group::Conflict && file.change != Change::Deleted {
            row = row.child(self.button(
                ("git-edit", i),
                "Open",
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
            ));
        }
        if file.change == Change::Modified {
            row = row.child(action("hunks", "Hunks…", GitAction::Hunks));
        }
        if file.group == Group::Staged {
            row = row.child(action("unstage", "Unstage", GitAction::Unstage));
        } else {
            if file.group != Group::Conflict {
                let file = file.clone();
                row = row.child(self.button(
                    ("discard", i),
                    "Discard…",
                    move |this, _, cx| {
                        if let Some(page) = this.scm_page(id) {
                            page.confirm = Some(file.clone());
                        }
                        cx.notify()
                    },
                    cx,
                ));
            }
            row = row.child(action("stage", "Stage", GitAction::Stage));
        }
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
                dotdir_git::Comparison::Revisions {
                    base: String::new(),
                    target: "HEAD".into(),
                },
                w,
                cx,
            ),
            "git-commit" => {
                let message = page.message.read(cx).value().to_string();
                self.run_git(id, Job::Commit(message), w, cx)
            }
            _ => {}
        }
    }
}
