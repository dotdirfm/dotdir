use super::*;

pub(super) fn handles(id: &str) -> bool {
    matches!(
        id,
        "view-hex" | "view-dump" | "edit-hex" | "view" | "edit" | "quick-view" | "quick-edit"
    ) || (cfg!(target_os = "macos") && id == "remove-quarantine")
}

impl DotDir {
    /// Returns whether the command should stop dispatch before the final redraw.
    pub(super) fn run_view_command(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match id {
            "view-hex" | "view-dump" | "edit-hex" => {
                let mode = if id == "view-dump" {
                    ByteViewMode::Dump
                } else {
                    ByteViewMode::Hex
                };
                if let Some((_, view)) =
                    self.active_hex().filter(|(_, view)| view.read(cx).readonly)
                {
                    view.clone()
                        .update(cx, |view, cx| view.set_mode(mode, window, cx));
                }
                if let Some(path) = self
                    .directory(self.active)
                    .and_then(Directory::focused)
                    .filter(|entry| !entry.directory)
                    .map(|entry| entry.path.clone())
                {
                    self.open_file_into(
                        self.active,
                        path,
                        id != "edit-hex",
                        FileTab::Permanent,
                        Some(mode),
                        window,
                        cx,
                    );
                }
            }
            "view" | "edit" | "quick-view" | "quick-edit" => {
                if id == "view" && self.view_deleted(self.active, window, cx) {
                    return true;
                }
                if let Some(dir) = self.directory(self.active)
                    && let Some(e) = dir.focused()
                {
                    if e.directory {
                        if id == "view" {
                            let path = e.path_or_current(&dir.path).clone();
                            let request = self.id();
                            self.folder_sizes.start(
                                request,
                                path,
                                self.filesystems.archive_operation(),
                                self.tx.clone(),
                            );
                        }
                        cx.notify();
                        return true;
                    }
                    let e = e.clone();
                    let pane = if id.starts_with("quick-") {
                        1 - self.active
                    } else {
                        self.active
                    };
                    if id == "quick-view" {
                        self.start_preview(self.active, window, cx);
                        return true;
                    }
                    let origin = &self.panes[self.active];
                    let source = origin.tabs[origin.active].id();
                    let opposite = pane != self.active;
                    self.check_extension_workspace(cx);
                    if matches!(id, "edit" | "quick-edit")
                        && let Some(path) = e.path.local()
                        && let Some(command) = self.associated_editor(path)
                    {
                        if !opposite {
                            self.panes[pane].begin_open();
                            self.panes[pane].opening.custom_edit = Some((source, e.path.clone()));
                        }
                        self.invoke_vscode(
                            &command,
                            Some(json!({"path":path,"column":pane+1,"preview":true,
                                "oppositeSource": opposite.then_some(source)
                            })),
                            window,
                            cx,
                        );
                        return true;
                    }
                    self.open_document_into(
                        pane,
                        e.path,
                        id == "view",
                        if opposite {
                            FileTab::OppositeEdit { source }
                        } else {
                            FileTab::FromPanel { source }
                        },
                        window,
                        cx,
                    );
                }
            }
            #[cfg(target_os = "macos")]
            "remove-quarantine" => {
                if let Some(directory) = self.directory(self.active) {
                    let paths = directory
                        .selected()
                        .into_iter()
                        .filter_map(|entry| entry.path.local().map(Path::to_owned))
                        .collect();
                    let id = self.id();
                    if let Err(error) = self
                        .operation
                        .start(|| Operation::remove_quarantine(id, paths))
                    {
                        self.report_error(
                            tr_static!("view-commands-run-view-command-file-operation"),
                            &error,
                            cx,
                        );
                    };
                }
            }
            _ => {}
        }
        false
    }
}
