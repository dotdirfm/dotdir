use super::*;
use crate::node_runtime as node;
use gpui_kit::component::input::Input;

#[derive(Default)]
pub(crate) struct State {
    pub pending: Option<String>,
    pub title: String,
    pub ranges: Vec<String>,
    pub message: String,
    pub busy: bool,
}
impl DotDir {
    pub(crate) fn reconcile_runtimes(&self) {
        let preferred = self.settings.vscode.node.as_deref();
        let all = node::inventory(preferred);
        let mut used = std::collections::BTreeSet::new();
        if let Some(p) = preferred {
            used.insert(p.to_owned());
        }
        for ext in &self.vscode_extensions {
            if let Ok(Some(r)) = node::choose(
                &all,
                preferred,
                &node::requirements(&self.vscode_extensions, &ext.id),
            ) {
                used.insert(r.path.clone());
            }
        }
        node::cleanup(&all, &used);
    }
    pub(crate) fn check_node_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.node_ui.busy
            || !matches!(self.modal, None | Some(Modal::Extensions | Modal::OpenVsx))
        {
            return;
        }
        let Some(id) = self.node_ui.pending.take() else {
            return;
        };
        let Some(ext) = self.vscode_extensions.iter().find(|e| e.id == id) else {
            return;
        };
        let ranges = node::requirements(&self.vscode_extensions, &id);
        let preferred = self.settings.vscode.node.as_deref();
        if matches!(
            node::choose(&node::inventory(preferred), preferred, &ranges),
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
        self.node_ui.message = "Checking Node.js…".into();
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
                    Ok(format!("Node.js is available at {}", path.display()))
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
        let base = self.dialog_input.read(cx).value().to_string();
        let ranges = self.node_ui.ranges.clone();
        self.run_node_job(
            move || {
                let releases = node::releases(base.trim(), &ranges)?;
                Ok(Some((node::download(base.trim(), &releases[0].0)?, false)))
            },
            cx,
        );
        self.node_ui.message =
            "Downloading and verifying the newest compatible release (LTS preferred)…".into();
    }
    fn pick_node(&mut self, archive: bool, cx: &mut Context<Self>) {
        let ranges = self.node_ui.ranges.clone();
        // Run native pickers on the UI executor.
        cx.spawn(async move |this, cx| {
            let Some(file) = rfd::AsyncFileDialog::new()
                .set_title(if archive {
                    "Select official Node archive"
                } else {
                    "Select Node executable"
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
    pub(crate) fn render_node_dialog(&self, cx: &Context<Self>) -> Div {
        let state = &self.node_ui;
        let mut requirements = vec![">=22.15".to_string()];
        requirements.extend(state.ranges.clone());
        let mut body=div().flex().flex_col().gap(px(10.))
            .child(format!("{} requires Node.js {}",state.title,requirements.join(" and ")))
            .child("Download into DotDir or select a preferred executable. Skipping leaves the extension installed.")
            .child("Distribution URL (official source or HTTPS mirror)")
            .child(Input::new(&self.dialog_input))
            .child("For offline installation, put SHASUMS256.txt and SHASUMS256.txt.sig beside the official archive.")
            .child(state.message.clone());
        let mut actions = div().flex().flex_wrap().gap(px(8.));
        if !state.busy {
            actions = actions
                .child(self.primary_button(
                    "node-download",
                    "Download",
                    |s, _, cx| s.download_node(cx),
                    cx,
                ))
                .child(self.button(
                    "node-archive",
                    "Offline archive…",
                    |s, _, cx| s.pick_node(true, cx),
                    cx,
                ))
                .child(self.button(
                    "node-local",
                    "Select executable…",
                    |s, _, cx| s.pick_node(false, cx),
                    cx,
                ));
        }
        actions = actions.child(self.button(
            "node-close",
            if state.message.is_empty() {
                "Skip"
            } else {
                "Close"
            },
            |s, w, cx| s.close_modal(w, cx),
            cx,
        ));
        body = body.child(actions);
        body
    }
}
