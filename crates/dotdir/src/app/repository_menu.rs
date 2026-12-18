use super::*;
use crate::git_client::{Operation, RepositoryMenu, StashAction};
use gpui_kit::component::{Sizable, input::Input, spinner::Spinner};

pub(super) struct State {
    pub visible: bool,
    menu: Option<RepositoryMenu>,
    branch: Entity<InputState>,
    message: Entity<InputState>,
    progress: Option<&'static str>,
    result: String,
    confirm: Option<Operation>,
}

impl State {
    pub fn new(w: &mut Window, cx: &mut App) -> Self {
        Self {
            visible: false,
            menu: None,
            branch: cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(tr_static!("repository-menu-new-new-branch-name"))
            }),
            message: cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(tr_static!("repository-menu-new-stash-message-optional"))
            }),
            progress: None,
            result: String::new(),
            confirm: None,
        }
    }
}

impl DotDir {
    pub(super) fn repository_action(
        &mut self,
        id: u64,
        action: Option<Operation>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.native_git.busy {
            return;
        }
        let Some(page) = self.scm_page(id) else {
            return;
        };
        let root = page.root.clone();
        let branch = page
            .repository
            .menu
            .as_ref()
            .and_then(|m| m.current.clone());
        if let Some(op) = &action {
            if !self.settings.trusts(&root) {
                self.open_workspace_trust(Some(root), w, cx);
                return;
            }
            if op.changes_worktree()
                && self.documents.values().any(|doc| {
                    (doc.dirty() || doc.saving())
                        && doc.path.local().is_some_and(|p| {
                            p.starts_with(&root)
                                || p.canonicalize().is_ok_and(|p| p.starts_with(&root))
                        })
                })
            {
                self.error(
                    tr_static!(
                        "repository-menu-repository-action-save-or-close-unsaved-editors-in"
                    ),
                    cx,
                );
                return;
            }
        }
        let page = self.scm_page(id).unwrap();
        page.confirm = None;
        page.hunks = None;
        let state = &mut page.repository;
        state.visible = true;
        state.confirm = None;
        state.result.clear();
        state.progress = Some(action.as_ref().map_or(
            tr_static!("repository-menu-repository-action-reading-repository"),
            Operation::progress,
        ));
        self.native_git.busy = true;
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let (root, action, result, menu) = cx
                .background_executor()
                .spawn(async move {
                    let result = action
                        .as_ref()
                        .map(|op| crate::git_client::run(&op, &root, branch.as_deref()))
                        .transpose();
                    let menu = crate::git_client::menu(&root);
                    (root, action, result, menu)
                })
                .await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.native_git.busy = false;
                this.native_git.invalidate();
                if action.is_some() {
                    this.refresh_git_diffs(&root);
                    this.refresh_all();
                }
                if let Some(page) = this.scm_page(id) {
                    let state = &mut page.repository;
                    state.progress = None;
                    state.menu = menu.as_ref().ok().cloned();
                    if let Ok(Some(output)) = &result {
                        state.result = if output.is_empty() {
                            tr_static!("repository-menu-repository-action-git-operation-completed")
                                .into()
                        } else {
                            output.clone()
                        };
                        if matches!(action, Some(Operation::Create(_))) {
                            state.branch.update(cx, |s, cx| s.set_value("", w, cx));
                        }
                        if matches!(action, Some(Operation::SaveStash { .. })) {
                            state.message.update(cx, |s, cx| s.set_value("", w, cx));
                        }
                    }
                }
                if result.is_ok()
                    && matches!(
                        action,
                        Some(Operation::Fetch(_) | Operation::Pull(_) | Operation::Push(_))
                    )
                {
                    this.remote_succeeded(&root);
                }
                if let Err(e) = result.and(menu) {
                    this.report_error("Git", &e, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_repository_menu(&self, page: &Page, cx: &Context<Self>) -> AnyElement {
        let id = page.id;
        let p = self.palette;
        let state = &page.repository;
        let mut body = div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .text_size(px(13.))
            .text_color(p.fg);
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(self.button(
                    "changes",
                    tr_static!("repository-menu-render-repository-menu-back-to-changes"),
                    move |this, _, cx| {
                        if let Some(page) = this.scm_page(id) {
                            page.repository.visible = false;
                            page.repository.confirm = None;
                        }
                        cx.notify();
                    },
                    cx,
                ))
                .child(div().flex_1().min_w_0().truncate().child(label(&page.root)))
                .child(self.button(
                    "refresh-repository",
                    tr_static!("repository-menu-render-repository-menu-refresh"),
                    move |this, w, cx| this.repository_action(id, None, w, cx),
                    cx,
                )),
        );
        if let Some(progress) = state.progress {
            return body
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Spinner::new().small())
                        .child(progress),
                )
                .into_any_element();
        }
        let Some(menu) = &state.menu else {
            return body
                .child(tr_static!(
                    "repository-menu-render-repository-menu-repository-unavailable-try-refresh"
                ))
                .into_any_element();
        };
        let row = || div().flex().items_center().gap_2().flex_wrap();
        let heading = |title: &'static str| {
            div()
                .mt_2()
                .p_1()
                .bg(p.secondary)
                .font_weight(FontWeight::SEMIBOLD)
                .child(title)
        };
        let field = |input: &Entity<InputState>| {
            div()
                .flex_1()
                .min_w(px(110.))
                .child(Input::new(input).bg(p.input).rounded_md())
        };
        let action = |key: &'static str, i: usize, title: &'static str, op: Operation| {
            self.button(
                (key, i),
                title,
                move |this, w, cx| {
                    if matches!(
                        op,
                        Operation::Push(_) | Operation::Stash(_, StashAction::Drop)
                    ) {
                        if let Some(page) = this.scm_page(id) {
                            page.repository.confirm = Some(op.clone());
                        }
                        cx.notify();
                    } else {
                        this.repository_action(id, Some(op.clone()), w, cx);
                    }
                },
                cx,
            )
        };
        if let Some(op) = state.confirm.clone() {
            let prompt = match &op {
                Operation::Push(r) => crate::tr!(
                    "repository-menu-render-repository-menu-push-to",
                    branch = (menu.current.as_deref().unwrap_or("HEAD")).to_string(),
                    remote = r.name.to_string(),
                    target = r.branch.as_deref().unwrap_or_default().to_string()
                ),
                Operation::Stash(s, _) => {
                    crate::tr!(
                        "repository-menu-render-repository-menu-permanently-drop-stash",
                        index = s.index.to_string(),
                        label = s.message.to_string()
                    )
                }
                _ => unreachable!(),
            };
            return body
                .child(prompt)
                .child(
                    row()
                        .child(self.button(
                            "cancel-operation",
                            tr_static!("repository-menu-render-repository-menu-cancel"),
                            move |this, _, cx| {
                                if let Some(page) = this.scm_page(id) {
                                    page.repository.confirm = None;
                                }
                                cx.notify();
                            },
                            cx,
                        ))
                        .child(self.button(
                            "confirm-operation",
                            if matches!(op, Operation::Push(_)) {
                                tr_static!("repository-menu-render-repository-menu-push")
                            } else {
                                tr_static!("repository-menu-render-repository-menu-drop-stash")
                            },
                            move |this, w, cx| this.repository_action(id, Some(op.clone()), w, cx),
                            cx,
                        )),
                )
                .into_any_element();
        }
        let mut list = div()
            .id(("repository", id))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        if !state.result.is_empty() {
            list = list.child(div().p_2().bg(p.secondary).child(state.result.clone()));
        }
        if !self.settings.trusts(&page.root) {
            list = list.child(
                tr_static!("repository-menu-render-repository-menu-repository-actions-require-workspace-trust-because"),
            );
        }
        use dotdir_vcs_api::contribution::Feature;
        if page.features.contains(&Feature::Remotes) {
            list = list.child(heading(tr_static!(
                "repository-menu-render-repository-menu-remotes"
            )));
            if menu.remotes.is_empty() {
                list = list.child(tr_static!(
                    "repository-menu-render-repository-menu-no-remotes-configured"
                ));
            }
            for (i, r) in menu.remotes.iter().enumerate() {
                let mut controls = row()
                    .child(
                        r.branch
                            .as_ref()
                            .map_or_else(|| r.name.clone(), |b| format!("{}/{b}", r.name)),
                    )
                    .child(action(
                        "fetch",
                        i,
                        tr_static!("repository-menu-render-repository-menu-fetch"),
                        Operation::Fetch(r.clone()),
                    ));
                if r.branch.is_some() {
                    controls = controls
                        .child(action(
                            "pull",
                            i,
                            tr_static!("repository-menu-render-repository-menu-pull-fast-forward"),
                            Operation::Pull(r.clone()),
                        ))
                        .child(action(
                            "push",
                            i,
                            if r.publish {
                                tr_static!("repository-menu-render-repository-menu-publish")
                            } else {
                                tr_static!("repository-menu-render-repository-menu-push-304")
                            },
                            Operation::Push(r.clone()),
                        ));
                }
                list = list.child(controls.my_1());
            }
        }
        if page.features.contains(&Feature::Stash) {
            let message = state.message.clone();
            let mut save = row().child(field(&message));
            for (key, title, untracked) in [
                (
                    "stash",
                    tr_static!("repository-menu-render-repository-menu-stash"),
                    false,
                ),
                (
                    "stash-all",
                    tr_static!("repository-menu-render-repository-menu-stash-with-untracked"),
                    true,
                ),
            ] {
                let message = message.clone();
                save = save.child(self.button(
                    key,
                    title,
                    move |this, w, cx| {
                        let message = message.read(cx).value().to_string();
                        this.repository_action(
                            id,
                            Some(Operation::SaveStash { message, untracked }),
                            w,
                            cx,
                        );
                    },
                    cx,
                ));
            }
            list = list
                .child(heading(tr_static!(
                    "repository-menu-render-repository-menu-stashes"
                )))
                .child(save.my_1());
            for s in &menu.stashes {
                let mut controls = row().child(format!("#{}  {}", s.index, s.message));
                for (key, title, verb) in [
                    (
                        "apply",
                        tr_static!("repository-menu-render-repository-menu-apply"),
                        StashAction::Apply,
                    ),
                    (
                        "pop",
                        tr_static!("repository-menu-render-repository-menu-pop"),
                        StashAction::Pop,
                    ),
                    (
                        "drop",
                        tr_static!("repository-menu-render-repository-menu-drop"),
                        StashAction::Drop,
                    ),
                ] {
                    controls = controls.child(action(
                        key,
                        s.index,
                        title,
                        Operation::Stash(s.clone(), verb),
                    ));
                }
                list = list.child(controls.my_1());
            }
        }
        if page.features.contains(&Feature::Branches) {
            let branch = state.branch.clone();
            list = list
                .child(heading(tr_static!(
                    "repository-menu-render-repository-menu-branches"
                )))
                .child(row().my_1().child(field(&branch)).child(self.button(
                    "create-branch",
                    tr_static!("repository-menu-render-repository-menu-create-and-switch"),
                    move |this, w, cx| {
                        let name = branch.read(cx).value().trim().to_owned();
                        this.repository_action(id, Some(Operation::Create(name)), w, cx);
                    },
                    cx,
                )));
            for (i, name) in menu.local.iter().enumerate() {
                let branch = row().my_1().child(name.clone());
                list = list.child(if Some(name) == menu.current.as_ref() {
                    branch.child(tr_static!("repository-menu-render-repository-menu-current"))
                } else {
                    branch.child(action(
                        "switch",
                        i,
                        tr_static!("repository-menu-render-repository-menu-switch"),
                        Operation::Switch(name.clone()),
                    ))
                });
            }
            if !menu.tracking.is_empty() {
                list = list.child(heading(tr_static!(
                    "repository-menu-render-repository-menu-remote-branches"
                )));
            }
            for (i, name) in menu.tracking.iter().enumerate() {
                list = list.child(row().my_1().child(name.clone()).child(action(
                    "track",
                    i,
                    tr_static!("repository-menu-render-repository-menu-track-and-switch"),
                    Operation::Track(name.clone()),
                )));
            }
        }
        body.child(list).into_any_element()
    }
}
