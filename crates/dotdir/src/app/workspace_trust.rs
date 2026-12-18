use super::*;
use gpui_kit::{component::Icon, prelude::FluentBuilder};

fn folder_label(path: &Path) -> String {
    crate::display_name::display_name(&crate::archive::display_local_path(path)).into_owned()
}

fn grant_target(folder: &Path, parent: bool) -> anyhow::Result<&Path> {
    anyhow::ensure!(
        folder.is_dir() && folder.canonicalize()? == folder,
        "This folder changed. Reopen Workspace Trust to review its location."
    );
    if parent {
        folder.parent().context("This folder has no parent")
    } else {
        Ok(folder)
    }
}

impl DotDir {
    pub(super) fn follow_definition_trust(
        &mut self,
        id: u64,
        destination: &Location,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        if doc.restricted_folder.is_some() {
            return;
        }
        let Some(source) = doc.path.local().and_then(|p| p.canonicalize().ok()) else {
            return;
        };
        let Some(origin) = self.settings.trust_source(&source) else {
            return;
        };
        if !self
            .settings
            .trust_usage
            .get(origin)
            .is_some_and(|entry| entry.follow_definitions)
        {
            return;
        }
        let Some(file) = destination
            .local()
            .and_then(|p| p.canonicalize().ok())
            .filter(|p| p.is_file())
        else {
            return;
        };
        let extension = extension_adapter::language_extension(
            &self.vscode_extensions,
            &self.settings.vscode,
            &file,
        );
        let (ext, language) = extension
            .map(|(e, l)| (Some(e), l))
            .unwrap_or_else(|| (None, extension_adapter::language_id(&file)));
        let Some(root) = self
            .language_servers
            .marked_root(&file, ext, language)
            .and_then(|p| p.canonicalize().ok())
        else {
            return;
        };
        if !file.starts_with(&root)
            || self.settings.trust_source(&root).is_some()
            || self.trust_schedule.blocks_automatic_trust(&root)
        {
            return;
        }
        if let Err(error) = self.workspace.follow_definition(&source, &root) {
            self.report_error(
                tr_static!(
                    "workspace-trust-follow-definition-trust-could-not-trust-definition-workspace"
                ),
                &error,
                cx,
            );
        } else {
            self.sync_workspace(cx);
        }
    }

    pub(super) fn active_trust_folder(&self) -> Option<PathBuf> {
        let tab = &self.panes[self.active]
            .tabs
            .get(self.panes[self.active].active)?
            .content;
        let folder = match tab {
            TabContent::Directory(d) => d.current().path.local()?,
            TabContent::Document(id) => {
                let doc = self.documents.get(id)?;
                let local = doc.path.local()?;
                doc.restricted_folder
                    .as_deref()
                    .or_else(|| doc.services.primary().map(|b| b.workspace_root()))
                    .or_else(|| local.parent())?
            }
            TabContent::GitDiff(page) => &page.root,
            TabContent::SourceControl(page) => &page.root,
            TabContent::Settings(page) => page.root.as_deref()?,
            TabContent::Hex { path, .. }
            | TabContent::Image { path, .. }
            | TabContent::Media { path, .. } => path.local()?.parent()?,
            _ => return None,
        };
        folder.canonicalize().ok().filter(|p| p.is_dir())
    }

    pub(crate) fn open_workspace_trust(
        &mut self,
        folder: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_modal(
            Modal::WorkspaceTrust {
                folder,
                trust_parent: false,
                expanded: false,
            },
            window,
            cx,
        );
    }

    fn trust_reviewed_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::WorkspaceTrust {
            folder: Some(folder),
            trust_parent,
            ..
        }) = &self.modal
        else {
            return;
        };
        let result = grant_target(folder, *trust_parent)
            .map(Path::to_owned)
            .and_then(|target| self.workspace.grant_trust(target));
        match result {
            Ok(()) => {
                self.sync_workspace(cx);
                self.close_modal(window, cx)
            }
            Err(error) => self.report_error(
                tr_static!("workspace-trust-trust-reviewed-folder-could-not-trust-folder"),
                &error,
                cx,
            ),
        }
    }

    pub(crate) fn render_workspace_trust(
        &self,
        folder: Option<&Path>,
        trust_parent: bool,
        expanded: bool,
        footer: &mut Option<Div>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.palette;
        let source = folder.and_then(|folder| self.settings.trust_source(folder));
        let trusted = source.is_some();
        let heading = |label: &'static str| div().font_weight(FontWeight::SEMIBOLD).child(label);
        let mut editor = div()
            .flex()
            .flex_shrink_0()
            .flex_col()
            .gap_3()
            .whitespace_normal();
        if let Some(folder) = folder {
            let mode = if trusted {
                tr_static!("workspace-trust-render-workspace-trust-you-trust-this-folder")
            } else {
                tr_static!("workspace-trust-render-workspace-trust-you-are-in-restricted-mode")
            };
            editor = editor
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::from(gpui_kit::assets::IconName::Shield).text_color(p.accent))
                        .child(heading(mode).text_size(px(20.))),
                )
                .child(div().child(folder_label(folder)));
            let stacked = window.viewport_size().width < px(700.);
            let card = |active, title, first, second| {
                div()
                    .min_w_0()
                    .when(!stacked, |card| card.flex_1())
                    .flex()
                    .flex_col()
                    .gap_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if active {
                        p.accent
                    } else {
                        p.inactive_outline()
                    })
                    .p_3()
                    .child(heading(title))
                    .child(first)
                    .child(second)
            };
            let restricted_card = card(
                !trusted,
                tr_static!("workspace-trust-render-workspace-trust-restricted-mode"),
                tr_static!("workspace-trust-render-workspace-trust-browse-edit-and-save-files"),
                tr_static!(
                    "workspace-trust-render-workspace-trust-extensions-run-only-when-they-declare"
                ),
            );
            let trusted_card = card(
                trusted,
                tr_static!("workspace-trust-render-workspace-trust-trusted-folder"),
                tr_static!(
                    "workspace-trust-render-workspace-trust-enabled-language-servers-and-extension-commands"
                ),
                tr_static!(
                    "workspace-trust-render-workspace-trust-project-tools-and-build-scripts-can"
                ),
            );
            editor = editor.child(
                div()
                    .flex()
                    .gap_2()
                    .when(stacked, |row| row.flex_col())
                    .child(restricted_card)
                    .child(trusted_card),
            );
            if let Some(root) = source.filter(|root| *root != folder) {
                editor = editor.child(crate::tr!(
                    "workspace-trust-render-workspace-trust-trust-is-inherited-from",
                    source = (folder_label(root)).to_string()
                ));
            }
            if let Some(root) = source {
                let enabled = self
                    .settings
                    .trust_usage
                    .get(root)
                    .is_some_and(|entry| entry.follow_definitions);
                let scope = folder_label(root);
                let root = root.to_owned();
                let toggle = self.dialog_checkbox(
                    "trust-definitions",
                    tr_static!("workspace-trust-render-workspace-trust-automatically-trust-external-workspaces-reached-by"),
                    enabled,
                    move |this, checked, _, cx| match this
                        .workspace
                        .set_trust_follow_definitions(&root, checked)
                    {
                        Ok(()) => {
                            this.sync_workspace(cx);
                            cx.notify();
                        }
                        Err(e) => this.report_error(tr_static!("workspace-trust-render-workspace-trust-workspace-trust"), &e, cx),
                    },
                    cx,
                );
                let warning = crate::tr!(
                    "workspace-trust-render-workspace-trust-applies-to-and-its-subfolders-a",
                    scope = scope.to_string()
                );
                editor = editor.child(toggle).child(div().text_sm().child(warning));
            }
            if !trusted {
                if let Some(parent) = folder.parent() {
                    editor = editor
                        .child(self.dialog_checkbox(
                            "trust-parent",
                            tr_static!("workspace-trust-render-workspace-trust-trust-the-parent-folder-and-all"),
                            trust_parent,
                            |this, checked, _, cx| {
                                if let Some(Modal::WorkspaceTrust { trust_parent, .. }) =
                                    &mut this.modal
                                {
                                    *trust_parent = checked;
                                }
                                cx.notify();
                            },
                            cx,
                        ))
                        .child(
                            div()
                                .text_sm()
                                .text_color(p.muted)
                                .child(folder_label(parent)),
                        );
                }
                *footer = Some(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(self.primary_button(
                            "keep-restricted",
                            tr_static!(
                                "workspace-trust-render-workspace-trust-continue-in-restricted-mode"
                            ),
                            |this, w, cx| this.close_modal(w, cx),
                            cx,
                        ))
                        .child(self.button(
                            "trust-reviewed",
                            if trust_parent {
                                tr_static!(
                                    "workspace-trust-render-workspace-trust-trust-parent-folder"
                                )
                            } else {
                                tr_static!("workspace-trust-render-workspace-trust-trust-folder")
                            },
                            |this, w, cx| this.trust_reviewed_folder(w, cx),
                            cx,
                        )),
                );
            }
        }
        let mut extensions: Vec<_> = self
            .vscode_extensions
            .iter()
            .filter(|e| expanded && self.settings.vscode.enabled(&e.id))
            .collect();
        extensions.sort_by_cached_key(|e| (e.title.to_lowercase(), &e.id));
        let mut affected = div()
            .flex()
            .flex_col()
            .gap_2()
            .border_t_1()
            .border_color(p.inactive_outline())
            .pt_3()
            .child(
                div()
                    .id("restricted-extensions")
                    .role(gpui_kit::Role::Button)
                    .aria_label(tr_static!(
                        "workspace-trust-render-workspace-trust-extensions-in-restricted-mode"
                    ))
                    .aria_expanded(expanded)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(crate::ui::icon(
                        if expanded {
                            gpui_kit::component::IconName::ChevronDown
                        } else {
                            gpui_kit::component::IconName::ChevronRight
                        },
                        p.fg,
                    ))
                    .child(heading(tr_static!(
                        "workspace-trust-render-workspace-trust-extensions-in-restricted-mode"
                    )))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(Modal::WorkspaceTrust { expanded, .. }) = &mut this.modal {
                            *expanded = !*expanded;
                            cx.notify();
                        }
                    })),
            );
        let mut count = 0;
        for extension in extensions {
            use extension_adapter::RestrictedSupport;
            let status = match extension.restricted_support() {
                RestrictedSupport::Full if extension.restricted_settings().is_empty() => continue,
                RestrictedSupport::Full | RestrictedSupport::Limited => {
                    tr_static!("workspace-trust-render-workspace-trust-limited")
                }
                RestrictedSupport::Disabled => {
                    tr_static!("workspace-trust-render-workspace-trust-disabled")
                }
            };
            count += 1;
            let mut row = div().flex().flex_col().gap_1().child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(extension.title.clone()),
                    )
                    .child(div().text_color(p.accent).child(status)),
            );
            if let Some(reason) = extension.restricted_description() {
                row = row.child(div().text_sm().child(reason));
            }
            if !extension.restricted_settings().is_empty() {
                row = row.child(div().text_sm().text_color(p.muted).child(crate::tr!(
                    "workspace-trust-render-workspace-trust-workspace-values-ignored-for",
                    key = (extension.restricted_settings().join(", ")).to_string()
                )));
            }
            affected = affected.child(row);
        }
        if expanded && count == 0 {
            affected = affected.child(div().text_sm().child(tr_static!(
                "workspace-trust-render-workspace-trust-no-enabled-extensions-are-limited-or"
            )));
        }
        editor = editor.child(affected);
        let mut grants = div()
            .flex()
            .flex_col()
            .gap_2()
            .border_t_1()
            .border_color(p.inactive_outline())
            .pt_3()
            .child(heading(tr_static!(
                "workspace-trust-render-workspace-trust-trusted-folders"
            )))
            .child(div().text_sm().child(tr_static!(
                "workspace-trust-render-workspace-trust-trust-expires-after-180-days-of"
            )));
        if self.settings.trusted_folders.is_empty() {
            grants = grants.child(div().text_sm().text_color(p.muted).child(tr_static!(
                "workspace-trust-render-workspace-trust-no-trusted-folders"
            )));
        }
        for (i, root) in self.settings.trusted_folders.iter().enumerate() {
            let root = root.clone();
            let origin = self
                .settings
                .trust_usage
                .get(&root)
                .and_then(|entry| entry.added_from.as_deref());
            grants = grants.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(source == Some(root.as_path()), |s| {
                                s.font_weight(FontWeight::SEMIBOLD)
                            })
                            .child(folder_label(&root)).when_some(origin,|row,origin|{
                                let name=folder_label(origin);
                                let note=crate::tr!("workspace-trust-render-workspace-trust-added-from-removing-this-grant", name = name.to_string());
                                row.child(div().text_sm().text_color(p.muted).child(note))
                            }),
                    )
                    .child(self.button(
                        ("remove-trust", i),
                        tr_static!("workspace-trust-render-workspace-trust-remove"),
                        move |this, _, cx| {
                            match this.workspace.remove_trust(&root) {
                                Ok(()) => {
                                    this.sync_workspace(cx);
                                }
                                Err(e) => {
                                    this.report_error(tr_static!("workspace-trust-render-workspace-trust-could-not-remove-trusted-folder"), &e, cx)
                                }
                            }
                            cx.notify();
                        },
                        cx,
                    )),
            );
        }
        editor.child(grants)
    }
}

#[cfg(test)]
mod tests {
    use super::grant_target;
    #[test]
    fn only_grant_the_reviewed_scope() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().canonicalize().unwrap();
        let folder = parent.join("project");
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(grant_target(&folder, false).unwrap(), folder);
        assert_eq!(grant_target(&folder, true).unwrap(), parent);
        std::fs::remove_dir(&folder).unwrap();
        assert!(grant_target(&folder, true).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&parent, &folder).unwrap();
            assert!(grant_target(&folder, false).is_err());
        }
    }
}
