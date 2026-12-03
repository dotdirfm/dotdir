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
            },
            window,
            cx,
        );
    }

    fn trust_reviewed_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::WorkspaceTrust {
            folder: Some(folder),
            trust_parent,
        }) = &self.modal
        else {
            return;
        };
        let result = grant_target(folder, *trust_parent)
            .map(Path::to_owned)
            .and_then(|target| {
                self.update_shared_settings(
                    |settings| {
                        if settings.trust_source(&target).is_none() {
                            settings.trusted_folders.push(target);
                        }
                    },
                    cx,
                )
            });
        match result {
            Ok(()) => self.close_modal(window, cx),
            Err(error) => self.report_error("Could Not Trust Folder", &error, cx),
        }
    }

    pub(crate) fn render_workspace_trust(
        &self,
        folder: Option<&Path>,
        trust_parent: bool,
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
                "You trust this folder"
            } else {
                "You are in Restricted Mode"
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
                    .border_color(if active { p.accent } else { p.border })
                    .p_3()
                    .child(heading(title))
                    .child(first)
                    .child(second)
            };
            let restricted_card = card(
                !trusted,
                "Restricted Mode",
                "Browse, edit, and save files.",
                "Extensions run only when they declare support. Some features and workspace settings are restricted.",
            );
            let trusted_card = card(
                trusted,
                "Trusted Folder",
                "Enabled language servers and extension commands can run.",
                "Project tools and build scripts can execute code with your permissions.",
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
                editor = editor.child(format!("Trust is inherited from {}", folder_label(root)));
            }
            if !trusted {
                if let Some(parent) = folder.parent() {
                    editor = editor
                        .child(self.dialog_checkbox(
                            "trust-parent",
                            "Trust the parent folder and all its subfolders",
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
                editor = editor.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(self.primary_button(
                            "keep-restricted",
                            "Continue in Restricted Mode",
                            |this, w, cx| this.close_modal(w, cx),
                            cx,
                        ))
                        .child(self.button(
                            "trust-reviewed",
                            if trust_parent {
                                "Trust Parent Folder"
                            } else {
                                "Trust Folder"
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
            .filter(|e| self.settings.vscode.enabled(&e.id))
            .collect();
        extensions.sort_by_cached_key(|e| (e.title.to_lowercase(), &e.id));
        let mut affected = div()
            .flex()
            .flex_col()
            .gap_2()
            .border_t_1()
            .border_color(p.border)
            .pt_3()
            .child(heading("Extensions in Restricted Mode"));
        let mut count = 0;
        for extension in extensions {
            use vscode::RestrictedSupport;
            let status = match extension.restricted_support() {
                RestrictedSupport::Full if extension.restricted_settings().is_empty() => continue,
                RestrictedSupport::Full | RestrictedSupport::Limited => "Limited",
                RestrictedSupport::Disabled => "Disabled",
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
                row = row.child(div().text_sm().text_color(p.muted).child(format!(
                    "Workspace values ignored for {}",
                    extension.restricted_settings().join(", ")
                )));
            }
            affected = affected.child(row);
        }
        if count == 0 {
            affected = affected.child(
                div()
                    .text_sm()
                    .child("No enabled extensions are limited or disabled by Restricted Mode."),
            );
        }
        editor = editor.child(affected);
        let mut grants = div()
            .flex()
            .flex_col()
            .gap_2()
            .border_t_1()
            .border_color(p.border)
            .pt_3()
            .child(heading("Trusted folders"));
        if self.settings.trusted_folders.is_empty() {
            grants = grants.child(
                div()
                    .text_sm()
                    .text_color(p.muted)
                    .child("No trusted folders."),
            );
        }
        for (i, root) in self.settings.trusted_folders.iter().enumerate() {
            let root = root.clone();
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
                            .child(folder_label(&root)),
                    )
                    .child(self.button(
                        ("remove-trust", i),
                        "Remove",
                        move |this, _, cx| {
                            if let Err(e) = this.update_shared_settings(
                                |s| s.trusted_folders.retain(|p| p != &root),
                                cx,
                            ) {
                                this.report_error("Could Not Remove Trusted Folder", &e, cx);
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
