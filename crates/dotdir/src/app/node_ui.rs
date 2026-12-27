use super::*;
use crate::node_runtime as node;
use gpui_kit::component::input::Input;

#[derive(Default)]
pub(crate) struct State {
    pub return_to_tools: bool,
    inventory: Vec<node::Runtime>,
    generation: u64,
    scanning: bool,
    versions: Vec<(node_semver::Version, bool)>,
    selected: Option<node_semver::Version>,
    confirm: Option<PathBuf>,
    pub pending: Option<String>,
    pub title: String,
    pub ranges: Vec<String>,
    pub message: String,
    pub busy: bool,
}
impl DotDir {
    pub(crate) fn scan_runtimes(&mut self, cx: &mut Context<Self>) {
        self.node_ui.generation += 1;
        self.node_ui.scanning = true;
        let generation = self.node_ui.generation;
        let preferred = self.settings.vscode.node.clone();
        let task = cx
            .background_executor()
            .spawn(async move { node::inventory(preferred.as_deref()) });
        cx.spawn(async move |this, cx| {
            let all = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.node_ui.generation != generation {
                    return;
                }
                this.node_ui.scanning = false;
                this.reconcile_runtimes(all);
                cx.notify();
            });
        })
        .detach();
    }
    fn reconcile_runtimes(&mut self, all: Vec<node::Runtime>) {
        let preferred = self.settings.vscode.node.as_deref();
        let mut used = std::collections::BTreeSet::new();
        if let Some(p) = preferred {
            used.insert(p.to_owned());
        }
        for ext in self.vscode_extensions.iter() {
            if let Ok(Some(r)) = node::choose(&all, preferred, &ext.ranges) {
                used.insert(r.path.clone());
            }
        }
        for (id, approval) in &self.settings.vscode.component_servers {
            if self
                .config_catalog
                .native_languages
                .get(id)
                .is_some_and(|s| approval.matches(s))
            {
                used.insert(approval.node.clone());
            }
        }
        node::cleanup(&all, &used);
        self.node_ui.inventory = all.into_iter().filter(|r| r.path.is_file()).collect();
    }
    pub(crate) fn check_node_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.node_ui.busy
            || self.node_ui.scanning
            || !matches!(self.modal, None | Some(Modal::ExtensionTools))
        {
            return;
        }
        let Some(id) = self.node_ui.pending.take() else {
            return;
        };
        let Some(ext) = self.vscode_extensions.iter().find(|e| e.id == id) else {
            return;
        };
        let ranges = ext.ranges.clone();
        let preferred = self.settings.vscode.node.as_deref();
        if matches!(
            node::choose(&self.node_ui.inventory, preferred, &ranges),
            Ok(Some(_))
        ) {
            return;
        }
        self.open_node_dialog(ext.title.clone(), ranges, window, cx);
    }
    pub(crate) fn open_node_dialog(
        &mut self,
        title: String,
        ranges: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.node_ui.return_to_tools = matches!(self.modal, Some(Modal::ExtensionTools));
        self.scan_runtimes(cx);
        self.node_ui.versions.clear();
        self.node_ui.selected = None;
        self.node_ui.confirm = None;
        self.node_ui.title = title;
        self.node_ui.ranges = ranges;
        if !self.node_ui.busy {
            self.node_ui.message.clear()
        }
        self.show_modal(Modal::NodeRuntime, window, cx);
        let base = self
            .settings
            .vscode
            .node_mirror
            .clone()
            .unwrap_or_else(|| node::OFFICIAL.into());
        self.dialog_input
            .update(cx, |s, cx| s.set_value(base, window, cx));
    }
    fn run_node_job(
        &mut self,
        job: impl FnOnce() -> anyhow::Result<Option<(PathBuf, bool)>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.node_ui.busy {
            return;
        }
        self.node_ui.busy = true;
        self.node_ui.message = tr_static!("node-ui-run-node-job-checking-node-js").into();
        let task = cx.background_executor().spawn(async move { job() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.node_ui.busy = false;
                this.node_ui.message = match result.and_then(|selected| {
                    let Some((path, preferred)) = selected else {
                        return Ok(String::new());
                    };
                    if preferred {
                        this.update_shared_settings(|s| s.vscode.node = Some(path.clone()), cx)?;
                    }
                    this.reload_shared_extensions(cx);
                    Ok(crate::tr!(
                        "node-ui-run-node-job-node-js-is-available-at",
                        path = path.display().to_string()
                    ))
                }) {
                    Ok(message) => message,
                    Err(e) => format!("{e:#}"),
                };
                this.status = this.node_ui.message.clone();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn download_node(&mut self, cx: &mut Context<Self>) {
        if self.node_ui.busy {
            return;
        }
        let base = self.dialog_input.read(cx).value().to_string();
        let ranges = self.node_ui.ranges.clone();
        let version = self.node_ui.selected.clone();
        self.run_node_job(
            move || {
                let v = match version {
                    Some(v) => v,
                    None => node::releases(base.trim(), &ranges)?[0].0.clone(),
                };
                Ok(Some((node::download(base.trim(), &v)?, false)))
            },
            cx,
        );
        self.node_ui.message =
            tr_static!("node-ui-download-node-downloading-node-js-and-verifying-the-release")
                .into();
    }
    fn pick_node(&mut self, archive: bool, cx: &mut Context<Self>) {
        let ranges = self.node_ui.ranges.clone();
        // Run native pickers on the UI executor.
        cx.spawn(async move |this, cx| {
            let Some(file) = rfd::AsyncFileDialog::new()
                .set_title(if archive {
                    tr_static!("node-ui-pick-node-select-official-node-archive")
                } else {
                    tr_static!("node-ui-pick-node-select-node-executable")
                })
                .pick_file()
                .await
            else {
                return;
            };
            let path = file.path().to_owned();
            let _ = this.update(cx, |this, cx| {
                this.run_node_job(
                    move || {
                        if archive {
                            return Ok(Some((node::offline(&path, &ranges)?, false)));
                        }
                        let version =
                            node::probe(&path).context("Could not read Node.js version")?;
                        anyhow::ensure!(
                            node::matches(&version, &ranges)?,
                            "Node {version} does not meet >=22.15 and {ranges:?}"
                        );
                        Ok(Some((path, true)))
                    },
                    cx,
                )
            });
        })
        .detach();
    }
    pub(crate) fn manage_node(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open_node_dialog(String::new(), vec![], w, cx)
    }
    pub(crate) fn list_node_versions(&mut self, cx: &mut Context<Self>) {
        if self.node_ui.busy {
            return;
        }
        let base = self.dialog_input.read(cx).value().to_string();
        let ranges = self.node_ui.ranges.clone();
        self.node_ui.busy = true;
        self.node_ui.message =
            tr_static!("node-ui-list-node-versions-loading-compatible-versions").into();
        self.node_ui.versions.clear();
        let requested = ranges.clone();
        let source = base.clone();
        let task = cx
            .background_executor()
            .spawn(async move { node::releases(source.trim(), &requested) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.node_ui.busy = false;
                this.node_ui.message.clear();
                match result {
                    Ok(list)
                        if this.node_ui.ranges == ranges
                            && this.dialog_input.read(cx).value().to_string() == base =>
                    {
                        this.node_ui.versions = list
                    }
                    Err(e) => this.node_ui.message = format!("{e:#}"),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn save_mirror(&mut self, cx: &mut Context<Self>) {
        let value = self.dialog_input.read(cx).value().to_string();
        let base = value.trim().trim_end_matches('/');
        let valid = url::Url::parse(base).is_ok_and(|url| {
            url.scheme() == "https"
                && url.host().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
        });
        self.node_ui.message = if !valid {
            tr_static!("node-ui-save-mirror-enter-an-https-distribution-url-without").into()
        } else {
            let mirror = (base != node::OFFICIAL).then(|| base.to_string());
            match self.update_shared_settings(|s| s.vscode.node_mirror = mirror, cx) {
                Ok(()) => {
                    tr_static!("node-ui-save-mirror-saved-the-default-distribution-source").into()
                }
                Err(e) => format!("{e:#}"),
            }
        };
        cx.notify();
    }
    fn prefer_node(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        self.node_ui.message = match self.update_shared_settings(|s| s.vscode.node = path, cx) {
            Ok(()) => tr_static!("node-ui-prefer-node-updated-runtime-preference").into(),
            Err(e) => format!("{e:#}"),
        };
        cx.notify();
    }
    fn assignments(&self, r: &node::Runtime) -> Vec<String> {
        let preferred = self.settings.vscode.node.as_deref();
        self.vscode_extensions
            .iter()
            .filter(|e| {
                node::choose(&self.node_ui.inventory, preferred, &e.ranges)
                    .ok()
                    .flatten()
                    .is_some_and(|v| v.path == r.path)
            })
            .map(|e| e.title.clone())
            .collect()
    }
    fn remove_node(&mut self, r: &node::Runtime, cx: &mut Context<Self>) {
        if self.node_ui.confirm.as_ref() != Some(&r.path) {
            self.node_ui.confirm = Some(r.path.clone());
            cx.notify();
            return;
        }
        self.node_ui.confirm = None;
        if !self.assignments(r).is_empty() || self.settings.vscode.node.as_ref() == Some(&r.path) {
            return;
        }
        self.node_ui.message = match node::remove(r) {
            Ok(()) => {
                self.reload_shared_extensions(cx);
                crate::tr!(
                    "node-ui-remove-node-removed-node-js",
                    version = r.version.to_string()
                )
            }
            Err(e) => format!("{e:#}"),
        };
        cx.notify();
    }
    pub(crate) fn node_detail(&self, id: &str, title: &str, cx: &Context<Self>) -> Option<Div> {
        let ext = self.vscode_extensions.iter().find(|e| e.id == id);
        let ranges = match ext {
            Some(e) => e.ranges.clone(),
            None => self.market.features.as_ref()?.as_ref().ok()?.node.clone()?,
        };
        let requirement = if ranges.is_empty() {
            ">=22.15".into()
        } else {
            ranges.join(" and ")
        };
        let (status, missing) = if self.node_ui.scanning {
            (
                tr_static!("node-ui-node-detail-checking-installed-versions").into(),
                false,
            )
        } else {
            match node::choose(
                &self.node_ui.inventory,
                self.settings.vscode.node.as_deref(),
                &ranges,
            ) {
                Ok(Some(r)) => (
                    format!(
                        "{} · {}",
                        r.version,
                        if r.managed {
                            "DotDir"
                        } else {
                            tr_static!("node-ui-node-detail-system")
                        }
                    ),
                    false,
                ),
                Ok(None) => (
                    tr_static!("node-ui-node-detail-no-compatible-runtime-installed").into(),
                    true,
                ),
                Err(e) => (format!("{e:#}"), true),
            }
        };
        let title = title.to_string();
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(if missing {
                            self.palette.error
                        } else {
                            self.palette.muted
                        })
                        .child(format!("Node.js {requirement}  ·  {status}")),
                )
                .child(self.button(
                    "node-details",
                    tr_static!("node-ui-node-detail-manage-node-js"),
                    move |s, w, cx| s.open_node_dialog(title.clone(), ranges.clone(), w, cx),
                    cx,
                )),
        )
    }
    fn runtime_row(&self, index: usize, r: &node::Runtime, cx: &Context<Self>) -> Div {
        let preferred = self.settings.vscode.node.as_ref() == Some(&r.path);
        let users = self.assignments(r);
        let compatible = node::matches(&r.version, &self.node_ui.ranges).unwrap_or(false);
        let mut row = div().flex().items_center().gap(px(8.)).child(format!(
            "{}   ·   {}{}",
            r.version,
            if r.managed {
                "DotDir"
            } else {
                tr_static!("node-ui-runtime-row-system")
            },
            if preferred {
                tr_static!("node-ui-runtime-row-preferred")
            } else if !compatible {
                tr_static!("node-ui-runtime-row-incompatible")
            } else {
                ""
            }
        ));
        if !self.node_ui.busy && !self.node_ui.scanning {
            if preferred || compatible {
                let path = (!preferred).then(|| r.path.clone());
                row = row.child(self.button(
                    ("node-prefer", index),
                    if preferred {
                        tr_static!("node-ui-runtime-row-use-automatic-selection")
                    } else {
                        tr_static!("node-ui-runtime-row-prefer")
                    },
                    move |s, _, cx| s.prefer_node(path.clone(), cx),
                    cx,
                ));
            }
            if r.managed && !preferred && users.is_empty() {
                let r = r.clone();
                row = row.child(self.button(
                    ("node-remove", index),
                    if self.node_ui.confirm.as_ref() == Some(&r.path) {
                        tr_static!("node-ui-runtime-row-confirm-removal")
                    } else {
                        tr_static!("node-ui-runtime-row-remove")
                    },
                    move |s, _, cx| s.remove_node(&r, cx),
                    cx,
                ));
            }
        }
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(10.))
            .rounded(px(5.))
            .bg(self.palette.input)
            .child(row)
            .child(div().text_size(px(12.)).child(r.path.display().to_string()))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(self.palette.muted)
                    .child(if users.is_empty() {
                        tr_static!("node-ui-runtime-row-no-assigned-extensions").into()
                    } else {
                        crate::tr!(
                            "node-ui-runtime-row-assigned",
                            assigned = users.len(),
                            status = (users.join(", ")).to_string()
                        )
                    }),
            )
    }
    pub(crate) fn render_node_dialog(&self, footer: &mut Option<Div>, cx: &Context<Self>) -> Div {
        let state = &self.node_ui;
        let mut body = div().flex().flex_col().flex_shrink_0().gap(px(10.));
        let mut requirements = vec![">=22.15".to_owned()];
        requirements.extend(state.ranges.clone());
        if !state.title.is_empty() && !state.scanning {
            body = body.child(crate::tr!(
                "node-ui-render-node-dialog-requires-node-js",
                name = state.title.to_string(),
                version = (requirements.join(" and ")).to_string()
            ));
            match node::choose(
                &state.inventory,
                self.settings.vscode.node.as_deref(),
                &state.ranges,
            ) {
                Ok(Some(r)) => {
                    body = body.child(crate::tr!(
                        "node-ui-render-node-dialog-selected-node-js",
                        version = r.version.to_string()
                    ))
                }
                Ok(None) => {
                    body = body.child(tr_static!(
                        "node-ui-render-node-dialog-no-compatible-runtime-is-installed-you"
                    ))
                }
                Err(e) => {
                    body = body.child(div().text_color(self.palette.error).child(format!("{e:#}")))
                }
            }
        } else {
            body = body.child(tr_static!(
                "node-ui-render-node-dialog-dotdir-prefers-the-newest-compatible-installed"
            ));
        }
        if state.scanning {
            body = body.child(tr_static!(
                "node-ui-render-node-dialog-checking-installed-versions"
            ));
        } else if state.inventory.is_empty() {
            body = body.child(tr_static!(
                "node-ui-render-node-dialog-no-node-js-executables-found"
            ))
        }
        for (i, r) in state.inventory.iter().enumerate() {
            body = body.child(self.runtime_row(i, r, cx));
        }
        if self.settings.vscode.node.is_some()
            && !state
                .inventory
                .iter()
                .any(|r| Some(&r.path) == self.settings.vscode.node.as_ref())
        {
            body = body.child(self.button(
                "node-clear",
                tr_static!("node-ui-render-node-dialog-clear-unavailable-preferred-executable"),
                |s, _, cx| s.prefer_node(None, cx),
                cx,
            ));
        }
        body = body
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr_static!("node-ui-render-node-dialog-install-into-dotdir")),
            )
            .child(tr_static!(
                "node-ui-render-node-dialog-distribution-url-official-source-or-https"
            ))
            .child(Input::new(&self.dialog_input))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(self.button(
                        "node-official",
                        tr_static!("node-ui-render-node-dialog-use-official-source"),
                        |s, w, cx| {
                            s.dialog_input
                                .update(cx, |input, cx| input.set_value(node::OFFICIAL, w, cx));
                            s.node_ui.versions.clear();
                            s.node_ui.selected = None;
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.button(
                        "node-save",
                        tr_static!("node-ui-render-node-dialog-save-as-default"),
                        |s, _, cx| s.save_mirror(cx),
                        cx,
                    )),
            );
        let mut actions = div().flex().flex_wrap().gap(px(8.));
        if !state.busy {
            let version = state
                .selected
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_else(|| {
                    tr_static!(
                        "node-ui-render-node-dialog-automatic-latest-compatible-lts-preferred"
                    )
                    .into()
                });
            body = body.child(self.button(
                "node-version",
                crate::tr!(
                    "node-ui-render-node-dialog-version",
                    version = version.to_string()
                ),
                |s, _, cx| {
                    if s.node_ui.versions.is_empty() {
                        s.list_node_versions(cx)
                    } else {
                        s.node_ui.versions.clear();
                        cx.notify()
                    }
                },
                cx,
            ));
            if !state.versions.is_empty() {
                let mut list = div()
                    .id("node-releases")
                    .max_h(px(180.))
                    .overflow_y_scroll()
                    .child(self.button(
                        "node-auto",
                        tr_static!("node-ui-render-node-dialog-automatic"),
                        |s, _, cx| {
                            s.node_ui.selected = None;
                            s.node_ui.versions.clear();
                            cx.notify()
                        },
                        cx,
                    ));
                for (i, (v, lts)) in state.versions.iter().enumerate() {
                    let v = v.clone();
                    list = list.child(div().child(self.button(
                        ("node-version-option", i),
                        format!("{v}{}", if *lts { "   LTS" } else { "" }),
                        move |s, _, cx| {
                            s.node_ui.selected = Some(v.clone());
                            s.node_ui.versions.clear();
                            cx.notify()
                        },
                        cx,
                    )));
                }
                body = body.child(list);
            }
            actions = actions
                .child(self.primary_button(
                    "node-download",
                    tr_static!("node-ui-render-node-dialog-download"),
                    |s, _, cx| s.download_node(cx),
                    cx,
                ))
                .child(self.button(
                    "node-archive",
                    tr_static!("node-ui-render-node-dialog-offline-archive"),
                    |s, _, cx| s.pick_node(true, cx),
                    cx,
                ))
                .child(self.button(
                    "node-local",
                    tr_static!("node-ui-render-node-dialog-select-executable"),
                    |s, _, cx| s.pick_node(false, cx),
                    cx,
                ));
        }
        actions = actions.child(self.button(
            "node-close",
            if !state.title.is_empty()
                && matches!(
                    node::choose(
                        &state.inventory,
                        self.settings.vscode.node.as_deref(),
                        &state.ranges
                    ),
                    Ok(None)
                )
            {
                tr_static!("node-ui-render-node-dialog-skip")
            } else {
                tr_static!("node-ui-render-node-dialog-close")
            },
            |s, w, cx| s.close_modal(w, cx),
            cx,
        ));
        *footer = Some(actions);
        body.child(
            div()
                .text_size(px(12.))
                .text_color(self.palette.muted)
                .child(tr_static!(
                    "node-ui-render-node-dialog-for-offline-installation-place-shasums256-txt-and"
                )),
        )
        .child(state.message.clone())
    }
}
