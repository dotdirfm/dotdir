use super::*;
use dotdir_vcs_api::{
    Capability, Change, PROTOCOL_ARG, Request, Response, Revision, Snapshot, relative_path,
};
use gpui_kit::component::input::Textarea;

#[derive(Clone, PartialEq, Eq)]
pub(in crate::app) struct Provider {
    pub id: String,
    label: String,
    package: PathBuf,
}

pub(super) struct State {
    pub provider: Provider,
    pub snapshot: Option<Arc<Snapshot>>,
    pub busy: bool,
    history: Option<Vec<Revision>>,
    details: Option<(String, String)>,
    confirm: Option<String>,
    notice: String,
}

impl State {
    pub(super) fn new(provider: Provider) -> Self {
        Self {
            provider,
            snapshot: None,
            busy: false,
            history: None,
            details: None,
            confirm: None,
            notice: String::new(),
        }
    }

    pub(super) fn duplicate(&self) -> Self {
        let mut copy = Self::new(self.provider.clone());
        copy.snapshot.clone_from(&self.snapshot);
        copy.history.clone_from(&self.history);
        copy
    }

    fn supports(&self, capability: Capability) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|s| s.capabilities.contains(&capability))
    }
}

pub(in crate::app) fn invoke(
    provider: &Provider,
    root: &Path,
    request: &Request,
) -> anyhow::Result<Response> {
    let exe = crate::native_package::provider_binary(
        &provider.package,
        &provider.id,
        crate::native_package::Capability::SourceControl,
    )?;
    let bytes = serde_json::to_vec(request)?;
    let output = dotdir_vcs_api::run(
        crate::native_package::worker_command(&exe)
            .arg(PROTOCOL_ARG)
            .arg(root),
        Some(&bytes),
        Duration::from_secs(130),
    )?;
    let response: Response = serde_json::from_slice(&output)?;
    match (&response, request) {
        (Response::Status(snapshot), Request::Status) => {
            for file in &snapshot.files {
                if file.path != "." {
                    relative_path(&file.path)?;
                }
            }
        }
        (Response::History { .. }, Request::History) => {}
        (Response::Text { .. }, Request::Diff { .. } | Request::Revision { .. }) => {}
        (Response::Text { .. }, operation) if operation.mutates() => {}
        _ => anyhow::bail!("Source Control provider returned an unexpected response"),
    }
    Ok(response)
}

impl DotDir {
    pub(super) fn source_control_provider(&self, folder: &Path) -> Option<(PathBuf, Provider)> {
        discover_provider(folder)
    }

    pub(super) fn run_external_source_control(
        &mut self,
        id: u64,
        request: Request,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.scm_page(id) else {
            return;
        };
        let Some(state) = &page.external else {
            return;
        };
        if state.busy || request.capability().is_some_and(|cap| !state.supports(cap)) {
            return;
        }
        let root = page.root.clone();
        let provider = state.provider.clone();
        let message = page.message.clone();
        if !self.settings.vscode.enabled(&provider.id) {
            self.error(tr_static!("source-control-provider-run-external-source-control-enable-this-source-control-extension-in"), cx);
            return;
        }
        if !self.settings.trusts(&root) {
            self.open_workspace_trust(Some(root), w, cx);
            return;
        }
        if request.mutates()
            && self.documents.values().any(|doc| {
                (doc.dirty() || doc.saving())
                    && doc.path.local().is_some_and(|path| {
                        path.starts_with(&root)
                            || path
                                .canonicalize()
                                .is_ok_and(|path| path.starts_with(&root))
                    })
            })
        {
            self.error(
                tr_static!("source-control-provider-run-external-source-control-save-or-close-unsaved-editors-in"),
                cx,
            );
            return;
        }
        let state = self.scm_page(id).unwrap().external.as_mut().unwrap();
        state.busy = true;
        state.notice.clear();
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let (request, response, refresh) = cx
                .background_executor()
                .spawn(async move {
                    let response = invoke(&provider, &root, &request);
                    // Failed operations can still modify part of the working copy.
                    let refresh = request
                        .mutates()
                        .then(|| invoke(&provider, &root, &Request::Status));
                    (request, response, refresh)
                })
                .await;
            let _ = this.update_in(cx, |this, w, cx| {
                if request.mutates() {
                    this.refresh_all();
                }
                let Some(state) = this.scm_page(id).and_then(|p| p.external.as_mut()) else {
                    return;
                };
                state.busy = false;
                match refresh {
                    Some(Ok(Response::Status(snapshot))) => {
                        state.snapshot = Some(Arc::new(snapshot))
                    }
                    Some(Err(error)) => {
                        state.snapshot = None;
                        state.notice = crate::tr!("vcs-provider-refresh-failed", error = error.to_string());
                    }
                    _ => {}
                }
                match response {
                    Ok(Response::Status(snapshot)) => state.snapshot = Some(Arc::new(snapshot)),
                    Ok(Response::History { revisions }) => state.history = Some(revisions),
                    Ok(Response::Text { text }) => match request {
                        Request::Diff { path } => state.details = Some((path, text)),
                        Request::Revision { revision } => {
                            state.details = Some((crate::tr!("source-control-provider-run-external-source-control-revision-r", revision = revision.to_string()), text))
                        }
                        request => {
                            state.history = None;
                            if state.notice.is_empty() {
                                state.notice = if text.trim().is_empty() {
                                    tr_static!("source-control-provider-run-external-source-control-operation-completed").into()
                                } else {
                                    text.trim().to_owned()
                                };
                            }
                            if let Request::Commit { message: sent } = request
                                && message.read(cx).value().as_str() == sent
                            {
                                message.update(cx, |state, cx| state.set_value("", w, cx));
                            }
                        }
                    },
                    Err(error) => {
                        if !state.notice.is_empty() {
                            state.notice.push('\n');
                        }
                        state.notice.push_str(&error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn commit_external(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.scm_page(id) else {
            return;
        };
        if !page.external.as_ref().is_some_and(can_commit) {
            return;
        }
        let message = page.message.read(cx).value().to_string();
        if !message.trim().is_empty() {
            self.run_external_source_control(id, Request::Commit { message }, w, cx);
        }
    }

    pub(super) fn render_external_source_control(
        &self,
        page: &Page,
        state: &State,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let id = page.id;
        let title = crate::tr!(
            "source-control-provider-render-external-source-control-source-control",
            name = state.provider.label.to_string()
        );
        let reference = state
            .snapshot
            .as_ref()
            .map_or_else(|| label(&page.root), |s| s.reference.clone());
        let mut body = div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .gap_2()
            .p_3()
            .text_color(p.fg)
            .text_size(px(13.))
            .child(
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
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(p.muted)
                                    .child(reference),
                            ),
                    )
                    .when(
                        state.supports(Capability::Update) && !state.busy,
                        |header| {
                            header.child(self.scm_icon(
                                ("scm-provider-update", id),
                                "cloud-download",
                                tr_static!("source-control-provider-render-external-source-control-update-working-copy"),
                                move |this, w, cx| {
                                    this.run_external_source_control(id, Request::Update, w, cx);
                                },
                                cx,
                            ))
                        },
                    )
                    .when(!state.busy, |header| {
                        header.child(self.scm_icon(
                            ("scm-provider-refresh", id),
                            "refresh",
                            tr_static!("source-control-provider-render-external-source-control-refresh-changes"),
                            move |this, w, cx| {
                                this.run_external_source_control(id, Request::Status, w, cx);
                            },
                            cx,
                        ))
                    })
                    .child(self.scm_list_options(page, cx)),
            );
        if state.busy {
            body = body.child(div().text_color(p.muted).child(tr_static!(
                "source-control-provider-render-external-source-control-working"
            )));
        }
        if !state.notice.is_empty() {
            let message = state.notice.lines().take(6).collect::<Vec<_>>().join("\n");
            body = body.child(div().p_2().bg(p.secondary).child(message));
        }
        if !self.settings.vscode.enabled(&state.provider.id) {
            return body
                .child(tr_static!("source-control-provider-render-external-source-control-enable-this-source-control-extension-in"))
                .into_any_element();
        }
        if !self.settings.trusts(&page.root) {
            let root = page.root.clone();
            return body
                .child(self.button(
                    ("scm-provider-trust", id),
                    tr_static!("source-control-provider-render-external-source-control-review-workspace-trust"),
                    move |this, w, cx| {
                        this.open_workspace_trust(Some(root.clone()), w, cx);
                    },
                    cx,
                ))
                .into_any_element();
        }
        if let Some((title, diff)) = &state.details {
            return body
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(self.button(
                            ("scm-provider-back", id),
                            tr_static!("source-control-provider-render-external-source-control-back-to-changes"),
                            move |this, _, cx| {
                                if let Some(state) =
                                    this.scm_page(id).and_then(|p| p.external.as_mut())
                                {
                                    state.details = None;
                                }
                                cx.notify();
                            },
                            cx,
                        ))
                        .child(title.clone()),
                )
                .child(
                    div()
                        .id(("scm-provider-diff", id))
                        .flex_1()
                        .min_h_0()
                        .overflow_scroll()
                        .font_family("Consolas")
                        .child(if diff.is_empty() {
                            tr_static!("source-control-provider-render-external-source-control-no-differences").into()
                        } else {
                            diff.clone()
                        }),
                )
                .into_any_element();
        }
        if let Some(path) = &state.confirm {
            let target = path.clone();
            body = body.child(
                div()
                    .p_2()
                    .bg(p.secondary)
                    .child(crate::tr!(
                        "vcs-provider-revert-confirm",
                        path = path.to_string()
                    ))
                    .child(
                        div()
                            .mt_2()
                            .flex()
                            .gap_2()
                            .child(self.button(
                                ("scm-provider-cancel", id),
                                tr_static!(
                                    "source-control-provider-render-external-source-control-cancel"
                                ),
                                move |this, _, cx| {
                                    if let Some(state) =
                                        this.scm_page(id).and_then(|p| p.external.as_mut())
                                    {
                                        state.confirm = None;
                                    }
                                    cx.notify();
                                },
                                cx,
                            ))
                            .child(self.button(
                                ("scm-provider-revert", id),
                                tr_static!(
                                    "source-control-provider-render-external-source-control-revert"
                                ),
                                move |this, w, cx| {
                                    let Some(state) =
                                        this.scm_page(id).and_then(|p| p.external.as_mut())
                                    else {
                                        return;
                                    };
                                    if state.confirm.take().as_deref() == Some(&target) {
                                        cx.notify();
                                        this.run_external_source_control(
                                            id,
                                            Request::Revert {
                                                path: target.clone(),
                                            },
                                            w,
                                            cx,
                                        );
                                    }
                                },
                                cx,
                            )),
                    ),
            );
        }
        if state.supports(Capability::Commit) {
            let message = page.message.clone();
            let shortcut = if cfg!(target_os = "macos") {
                "⌘ Enter"
            } else {
                "Ctrl+Enter"
            };
            let commit_ready = can_commit(state) && !message.read(cx).value().trim().is_empty();
            body = body.child(
                div()
                    .id(("scm-provider-compose", id))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .capture_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                        let m = e.keystroke.modifiers;
                        let modifier = if cfg!(target_os = "macos") {
                            m.platform && !m.control
                        } else {
                            m.control && !m.platform
                        };
                        if !e.is_held
                            && matches!(e.keystroke.key.as_str(), "enter" | "return")
                            && modifier
                            && !m.alt
                            && !m.shift
                            && message.read(cx).focus_handle(cx).is_focused(w)
                        {
                            w.prevent_default();
                            cx.stop_propagation();
                            this.commit_external(id, w, cx);
                        }
                    }))
                    .child(
                        Textarea::new(&page.message)
                            .aria_label(tr_static!("source-control-provider-render-external-source-control-commit-message"))
                            .bg(p.input)
                            .rounded_md()
                            .p_2(),
                    )
                    .when(commit_ready, |compose| {
                        compose.child(self.primary_button(
                            ("scm-provider-commit", id),
                            tr_static!("source-control-provider-render-external-source-control-commit-working-copy"),
                            move |this, w, cx| this.commit_external(id, w, cx),
                            cx,
                        ))
                    })
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(crate::tr!("vcs-provider-commit-all", shortcut = shortcut.to_string())),
                    ),
            );
        }

        let Some(snapshot) = state.snapshot.clone() else {
            return body.into_any_element();
        };
        let mut rows = Vec::new();
        for (section, conflict) in [
            (ChangeSection::Conflicts, true),
            (ChangeSection::Working, false),
        ] {
            let files = snapshot
                .files
                .iter()
                .enumerate()
                .filter(|(_, file)| (file.change == Change::Conflict) == conflict)
                .map(|(index, file)| (index, Path::new(&file.path), file.change.badge()));
            let files = page.options.rows(section, files);
            if files.is_empty() {
                continue;
            }
            let count = snapshot
                .files
                .iter()
                .filter(|file| (file.change == Change::Conflict) == conflict)
                .count();
            let expanded = !page.collapsed.contains(&section);
            rows.push(ListRow::Section(section, count, expanded));
            if expanded {
                rows.extend(files);
            }
        }
        let view = cx.entity();
        let options = page.options.clone();
        let capabilities = snapshot.capabilities.clone();
        let busy = state.busy;
        let root = page.root.clone();
        if rows.is_empty() {
            body = body.child(div().flex_1().text_color(p.muted).child(tr_static!(
                "source-control-provider-render-external-source-control-working-copy-is-clean"
            )));
        } else {
            body = body.child(
                uniform_list(
                    ("scm-provider-files", id),
                    rows.len(),
                    move |range, _, cx| {
                        view.update(cx, |this, cx| {
                            range
                                .map(|index| match &rows[index] {
                                    ListRow::Section(section, count, expanded) => this
                                        .change_heading(id, index, *section, *count, *expanded, cx)
                                        .into_any_element(),
                                    ListRow::Folder(section, path, depth, expanded) => this
                                        .change_folder(
                                            id, index, *section, path, *depth, *expanded, cx,
                                        )
                                        .into_any_element(),
                                    ListRow::File(i, depth) => this.external_file_row(
                                        id,
                                        *i,
                                        &snapshot.files[*i],
                                        &root,
                                        &capabilities,
                                        busy,
                                        options.tree,
                                        *depth,
                                        cx,
                                    ),
                                })
                                .collect()
                        })
                    },
                )
                .flex_1()
                .min_h_0(),
            );
        }

        if state.supports(Capability::History) {
            let mut section = div()
                .flex()
                .flex_col()
                .min_h_0()
                .border_t_1()
                .border_color(p.inactive_outline())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .h(px(ROW_HEIGHT))
                        .bg(p.secondary)
                        .child(
                            div()
                                .flex_1()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tr_static!("source-control-provider-render-external-source-control-recent-revisions")),
                        )
                        .when(!state.busy, |bar| {
                            bar.child(self.button(
                                ("scm-provider-history", id),
                                tr_static!("source-control-provider-render-external-source-control-load-history"),
                                move |this, w, cx| {
                                    this.run_external_source_control(id, Request::History, w, cx);
                                },
                                cx,
                            ))
                        }),
                );
            if let Some(history) = &state.history {
                section = section
                    .h(px((ROW_HEIGHT * (history.len() + 1) as f32).min(240.)))
                    .max_h(relative(0.35))
                    .child(
                        div()
                            .id(("scm-provider-revisions", id))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .children(history.iter().map(|revision| {
                                let number = revision.number;
                                let detail = format!("r{number} · {}", revision.author);
                                div()
                                    .id(("scm-provider-revision", number))
                                    .role(Role::Button)
                                    .tab_index(0)
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .h(px(ROW_HEIGHT))
                                    .px_2()
                                    .cursor_pointer()
                                    .hover(move |style| style.bg(p.secondary))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .truncate()
                                            .child(revision.summary.clone()),
                                    )
                                    .child(
                                        div().text_size(px(11.)).text_color(p.muted).child(detail),
                                    )
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.run_external_source_control(
                                            id,
                                            Request::Revision { revision: number },
                                            w,
                                            cx,
                                        );
                                    }))
                            })),
                    );
            }
            body = body.child(section);
        }
        body.into_any_element()
    }

    fn external_file_row(
        &self,
        id: u64,
        i: usize,
        file: &dotdir_vcs_api::File,
        root: &Path,
        capabilities: &[Capability],
        busy: bool,
        tree: bool,
        depth: usize,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let path = Path::new(&file.path);
        let name = path
            .file_name()
            .map_or_else(|| file.path.clone(), |name| label(Path::new(name)));
        let directory = (!tree)
            .then(|| path.parent())
            .flatten()
            .filter(|dir| !dir.as_os_str().is_empty())
            .map(label);
        let full = root.join(path);
        let can_open =
            file.path != "." && !matches!(file.change, Change::Missing | Change::Deleted);
        let can_diff = capabilities.contains(&Capability::Diff)
            && !matches!(file.change, Change::Untracked | Change::Missing);
        let target = file.path.clone();
        let change = file.change;
        let badge = match change {
            Change::Conflict | Change::Missing => p.git.conflict,
            Change::Added => p.git.added,
            Change::Deleted => p.git.deleted,
            Change::Modified => p.git.modified,
            Change::Untracked => p.git.untracked,
        };
        let detail = target.clone();
        let mut row = div()
            .id(("scm-provider-file", i))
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
                    .id(("scm-provider-open", i))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(can_diff || can_open, |el| {
                        el.role(Role::Button).tab_index(0).cursor_pointer()
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .child(self.entry_icon(&name, IconKind::File, 15.)),
                    )
                    .child(div().min_w_0().truncate().child(name))
                    .when_some(directory, |el, dir| {
                        el.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(p.muted)
                                .child(dir),
                        )
                    })
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(detail.clone()).build(w, cx)
                    })
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if can_diff {
                            this.run_external_source_control(
                                id,
                                Request::Diff {
                                    path: target.clone(),
                                },
                                w,
                                cx,
                            );
                        } else if can_open && let Some((pane, _)) = this.tab_position(id) {
                            this.open_definition_preview(
                                1 - pane,
                                full.clone().into(),
                                None,
                                w,
                                cx,
                            );
                        }
                    })),
            );
        if !busy && capabilities.contains(&Capability::Add) && change == Change::Untracked {
            let path = file.path.clone();
            row = row.child(reveal_row_action(self.scm_icon(
                ("scm-provider-add", i),
                "add",
                tr_static!("source-control-provider-external-file-row-add-to-version-control"),
                move |this, w, cx| {
                    this.run_external_source_control(id, Request::Add { path: path.clone() }, w, cx)
                },
                cx,
            )));
        }
        if !busy && capabilities.contains(&Capability::DeleteMissing) && change == Change::Missing {
            let path = file.path.clone();
            row = row.child(reveal_row_action(self.scm_icon(
                ("scm-provider-delete-missing", i),
                "remove",
                tr_static!(
                    "source-control-provider-external-file-row-schedule-missing-path-for-deletion"
                ),
                move |this, w, cx| {
                    this.run_external_source_control(
                        id,
                        Request::DeleteMissing { path: path.clone() },
                        w,
                        cx,
                    )
                },
                cx,
            )));
        }
        if !busy && capabilities.contains(&Capability::Revert) && change != Change::Untracked {
            let path = file.path.clone();
            row = row.child(reveal_row_action(self.scm_icon(
                ("scm-provider-undo", i),
                "discard",
                tr_static!("source-control-provider-external-file-row-revert-changes"),
                move |this, _, cx| {
                    if let Some(state) = this.scm_page(id).and_then(|p| p.external.as_mut()) {
                        state.confirm = Some(path.clone());
                    }
                    cx.notify();
                },
                cx,
            )));
        }
        row.child(
            div()
                .w(px(18.))
                .flex_shrink_0()
                .text_center()
                .text_color(badge)
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(change.badge()),
        )
        .into_any_element()
    }
}

fn can_commit(state: &State) -> bool {
    !state.busy
        && state.snapshot.as_ref().is_some_and(|snapshot| {
            snapshot.files.iter().any(|file| {
                matches!(
                    file.change,
                    Change::Added | Change::Deleted | Change::Modified
                )
            }) && !snapshot
                .files
                .iter()
                .any(|file| matches!(file.change, Change::Conflict | Change::Missing))
        })
}

pub(in crate::app) fn discover_provider(folder: &Path) -> Option<(PathBuf, Provider)> {
    let (root, id, label, package) = crate::git_client::working_copy(&folder.canonicalize().ok()?)?;
    Some((root, Provider { id, label, package }))
}
