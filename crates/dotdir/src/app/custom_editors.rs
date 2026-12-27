use super::*;
use crate::extension_window::Peer;

pub(crate) struct View {
    pub id: u64,
    pub path: Location,
    pub view_type: String,
    pub dirty: bool,
    pub text: bool,
    pub editable: bool,
    pub multiple: bool,
    pub backup: bool,
    pub(super) peer: Peer,
    pub(super) handle: u64,
    pub webview: Option<Box<webview_tabs::Panel>>,
    last: Option<(u64, u64, bool)>,
}
impl View {
    pub fn send(&self, action: &str) {
        if let Some(p) = self.peer.upgrade() {
            (p.0)(json!({"kind":"custom","handle":self.handle,"action":action}));
        }
    }
}
impl Drop for View {
    fn drop(&mut self) {
        self.send("detach")
    }
}
impl DotDir {
    pub(super) fn custom_event(
        &mut self,
        peer: Peer,
        handle: u64,
        action: &str,
        data: serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = data["oppositeSource"].as_u64();
        for pane in 0..2 {
            for (index, tab) in self.panes[pane].tabs.iter_mut().enumerate() {
                if let TabContent::Custom(v) = &mut tab.content
                    && v.handle == handle
                    && peer.ptr_eq(&v.peer)
                {
                    if action == "reveal" {
                        if let Some(source) = source {
                            tab.opposite_file = Some(OppositeFile {
                                source,
                                modified: v.dirty,
                            });
                        }
                        if data["pin"] == true {
                            tab.make_permanent();
                        }
                        self.select_custom_tab(pane, index, window, cx);
                        return;
                    }
                    if action == "closed" {
                        let id = tab.id();
                        self.close_tab(pane, id, window, cx);
                        return;
                    }
                    v.dirty = data["dirty"] == true;
                    if v.dirty {
                        tab.mark_edited()
                    }
                    cx.notify();
                    return;
                }
            }
        }
        if action != "open" {
            return;
        }
        let Some(path) = data["path"].as_str() else {
            return;
        };
        let pane = if data["column"] == 2 { 1 } else { 0 };
        let dirty = data["dirty"] == true;
        let mut tab = Tab::new(TabContent::Custom(Box::new(View {
            id: self.id(),
            path: PathBuf::from(path).into(),
            view_type: data["viewType"].as_str().unwrap_or_default().into(),
            dirty,
            text: data["text"] == true,
            editable: data["editable"] == true,
            multiple: data["multiple"] == true,
            backup: data["backup"] == true,
            peer,
            handle,
            webview: None,
            last: None,
        })));
        tab.opposite_file = source.map(|source| OppositeFile {
            source,
            modified: dirty,
        });
        if data["preview"] == true {
            let after = self.preview_origin(pane);
            self.panes[pane].show_file_preview(tab, None, dirty, after)
        } else {
            self.panes[pane].insert_after_active(tab)
        }
        self.release_unused_documents(cx);
        self.select_custom_tab(pane, self.panes[pane].active, window, cx);
    }

    fn select_custom_tab(
        &mut self,
        pane: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = &mut self.panes[pane];
        let origin = panel.opening.custom_edit.take().filter(|(_,path)| {
            matches!(&panel.tabs[index].content, TabContent::Custom(v) if &v.path == path)
        });
        self.set_tab(pane, index, window, cx);
        if let Some((source, _)) = origin {
            self.begin_editor_layout(pane, source);
        }
    }
    pub(super) fn sync_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut closed = vec![];
        for (pane, p) in self.panes.iter_mut().enumerate() {
            for tab in &mut p.tabs {
                let TabContent::Custom(view) = &mut tab.content else {
                    continue;
                };
                let Some(peer) = view.peer.upgrade() else {
                    closed.push((
                        pane,
                        view.id,
                        (view.dirty && !view.text).then(|| view.path.display()),
                    ));
                    continue;
                };
                if view.text
                    && let Some(doc) = self
                        .documents
                        .values()
                        .find(|d| d.path == view.path && !d.readonly)
                {
                    let key = (doc.id, doc.version, doc.dirty());
                    if view.last != Some(key) {
                        view.last = Some(key);
                        (peer.0)(
                            json!({"kind":"custom","action":"snapshot","handle":view.handle,"snapshot":doc.extension_snapshot(cx)}),
                        );
                        if doc.dirty() {
                            tab.mark_edited()
                        }
                    }
                }
            }
        }
        for (pane, id, unsaved) in closed {
            self.close_tab(pane, id, window, cx);
            if let Some(path) = unsaved {
                self.error(
                    crate::tr!(
                        "custom-editors-sync-custom-the-extension-stopped-with-unsaved-changes",
                        path = path.to_string()
                    ),
                    cx,
                );
            }
        }
    }
    pub(super) fn associated_editor(&self, path: &Path) -> Option<String> {
        let settings = self.config_catalog.runtime_value(
            "workbench.editorAssociations",
            &self.settings.vscode,
            self.vscode_host.workspace(),
            None,
            self.settings.trusts(path),
        );
        let matches = |pattern: &str| {
            globset::GlobBuilder::new(pattern)
                .case_insensitive(true)
                .build()
                .ok()
                .is_some_and(|g| {
                    let m = g.compile_matcher();
                    m.is_match(path) || path.file_name().is_some_and(|name| m.is_match(name))
                })
        };
        let preferred = settings
            .as_ref()
            .and_then(|v| v.as_object())
            .and_then(|map| map.iter().rev().find(|(pattern, _)| matches(pattern)))
            .and_then(|(_, v)| v.as_str());
        for (ext, cmd) in self.commands_for_document(None) {
            let Some(kind) = cmd.command.strip_prefix("dotdir.custom.") else {
                continue;
            };
            let Some(editor) = ext.custom_editors.iter().find(|v| v["viewType"] == kind) else {
                continue;
            };
            if preferred.map_or_else(
                || {
                    editor["priority"] != "option"
                        && editor["selector"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .any(|s| s["filenamePattern"].as_str().is_some_and(matches))
                },
                |p| p == kind,
            ) {
                return Some(cmd.id.clone());
            }
        }
        None
    }
}
