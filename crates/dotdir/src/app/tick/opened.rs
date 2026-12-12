use super::*;

impl DotDir {
    pub(super) fn handle_opened_message(
        &mut self,
        request: u64,
        pane: usize,
        path: Location,
        readonly: bool,
        target: FileTab,
        byte_mode: ByteViewMode,
        hint: Option<crate::detection::Hint>,
        result: anyhow::Result<OpenedFile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = target.existing();
        let pane = match tab {
            Some(id) => {
                let Some((pane, index)) = self.tab_position(id) else {
                    return;
                };
                if !self.panes[pane].tabs[index].accepts_load(request) {
                    return;
                }
                pane
            }
            None if self.open_request[pane] == request => pane,
            None => return,
        };
        let source_position = if tab.is_none() {
            self.source_jump[pane]
                .take()
                .and_then(|(reply, position)| (request == reply).then_some(position))
        } else {
            None
        };
        if let Some(hint) = hint {
            if self.viewer_hints.len() >= 256 {
                self.viewer_hints.retain(|path, _| {
                    self.panes
                        .iter()
                        .flat_map(|p| &p.tabs)
                        .any(|t| match &t.content {
                            TabContent::Image { path: p, .. }
                            | TabContent::Hex { path: p, .. }
                            | TabContent::Media { path: p, .. } => p == path,
                            TabContent::Document(id) => {
                                self.documents.get(id).is_some_and(|d| &d.path == path)
                            }
                            TabContent::Directory(d) => {
                                d.current().path.archive_source() == Some(path)
                            }
                            _ => false,
                        })
                });
            }
            self.viewer_hints.insert(path.clone(), hint);
        }
        if tab.is_none() && !matches!(&result, Ok(OpenedFile::Text { .. })) {
            self.pending_navigation[pane] = None;
        }
        match result {
            Err(e) => {
                if let Some(id) = tab {
                    if let Some(tab) = self.panes[pane].tabs.iter_mut().find(|tab| tab.id() == id)
                        && let TabContent::Pending { error, .. } = &mut tab.content
                    {
                        *error = Some(e.to_string());
                        tab.previous_preview = None;
                        self.release_unused_documents(cx);
                    } else if !e.is::<UnlockCancelled>() {
                        self.report_error("Could Not Open File", &e, cx);
                    }
                } else if e.is::<UnlockCancelled>() {
                    self.status = e.to_string();
                } else {
                    self.report_error("Could Not Open File", &e, cx);
                }
            }
            Ok(OpenedFile::Presentation(mode)) => {
                self.status.clear();
                self.install_presentation(pane, path, target, mode, None, window, cx);
            }
            Ok(OpenedFile::Media(bytes)) => {
                self.status.clear();
                self.install_presentation(
                    pane,
                    path,
                    target,
                    ViewerPresentation::Media,
                    Some(bytes),
                    window,
                    cx,
                );
            }
            Ok(OpenedFile::Image(format, bytes)) => {
                let id = self.id();
                self.install_content(
                    pane,
                    TabContent::Image {
                        id,
                        path,
                        viewer: None,
                        image: Some(Arc::new(Image::from_bytes(format, bytes))),
                    },
                    target,
                    window,
                    cx,
                );
                if tab.is_none() {
                    self.status.clear();
                }
            }
            Ok(OpenedFile::Hex(file)) => {
                let buffer = self
                    .panes
                    .iter()
                    .flat_map(|pane| &pane.tabs)
                    .find_map(|tab| match &tab.content {
                        TabContent::Hex {
                            path: existing,
                            view,
                            ..
                        } if *existing == path => Some(view.read(cx).buffer.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| cx.new(|_| HexBuffer::new(file)));
                let id = tab.unwrap_or_else(|| self.id());
                let content = self.hex_content(id, path, buffer, readonly, byte_mode, window, cx);
                if let (FileTab::ByteMatch(offset), TabContent::Hex { view, .. }) =
                    (target, &content)
                {
                    view.update(cx, |v, cx| v.select(offset, window, cx));
                }
                self.install_content(pane, content, target, window, cx);
                if tab.is_none() {
                    self.status.clear();
                }
            }
            Ok(OpenedFile::Text {
                codec,
                forced_text,
                text,
                hash,
                disk_revision,
                remote_edit,
            }) => {
                // A second pane may have completed the same canonical path first.
                let id = if let Some(document) = self.documents.values_mut().find(|d| {
                    d.path == path && d.forced_text == forced_text && d.readonly == readonly
                }) {
                    if !readonly && let Err(error) = document.enable_editing() {
                        self.error(error, cx);
                        return;
                    }
                    document.id
                } else {
                    let settings_draft_root = self.settings_jump[pane]
                        .as_ref()
                        .filter(|(r, _)| {
                            *r == request
                                && disk_revision == Some(Err(std::io::ErrorKind::NotFound))
                        })
                        .and_then(|(_, target)| target.workspace.clone());
                    self.create_text_document(
                        codec,
                        path,
                        text,
                        hash,
                        disk_revision,
                        remote_edit,
                        readonly,
                        forced_text,
                        settings_draft_root,
                        window,
                        cx,
                    )
                };
                self.enable_language_server(id, cx);
                self.install_content(pane, TabContent::Document(id), target, window, cx);
                if tab.is_none()
                    && let Some((reply, target)) = self.settings_jump[pane].take()
                    && reply == request
                {
                    self.reveal_json_setting(id, target, window, cx);
                }
                if let Some(position) = source_position {
                    self.reveal_source_position(id, position, window, cx);
                }
                if tab.is_none() {
                    self.status.clear();
                }
            }
        }
    }
}
