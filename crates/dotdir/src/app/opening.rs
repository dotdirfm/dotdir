use super::*;

impl DotDir {
    pub(crate) fn pick_welcome_file(
        &mut self,
        pane: usize,
        tab: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let choice = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let selection = choice.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let panel = &this.panes[pane];
                if panel.tabs[panel.active].id() != tab {
                    return;
                }
                match selection {
                    Ok(Ok(Some(mut paths))) if !paths.is_empty() => {
                        this.open_document(pane, paths.remove(0), false, window, cx);
                    }
                    Ok(Err(err)) => {
                        this.report_error(tr_static!("pane-welcome-picker-error"), &err, cx)
                    }
                    _ => {}
                }
            });
        })
        .detach();
    }

    pub fn open_document(
        &mut self,
        pane: usize,
        path: PathBuf,
        readonly: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_document_into(pane, path.into(), readonly, FileTab::Permanent, window, cx);
    }
    pub(super) fn open_entry(
        &mut self,
        pane: usize,
        entry: Entry,
        external: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if entry.deleted {
            self.view_deleted(pane, window, cx);
        } else if entry.directory {
            self.navigate(pane, entry.path, window, cx);
        } else if let Some(path) = entry
            .path
            .local()
            .filter(|p| crate::callback::is_dotdir_package(p))
        {
            self.confirm_extension_package(path.to_owned(), window, cx);
        } else {
            self.enter_possible_archive(pane, entry, Some(external), window, cx);
        }
    }

    // Right only enters containers. Enter and double-click retain their normal
    // file action if a bounded signature probe finds no archive.
    pub(super) fn enter_possible_archive(
        &mut self,
        pane: usize,
        entry: Entry,
        fallback: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(format) = ARCHIVE_FORMATS.for_path(entry.path.name_path()) {
            return self.enter_archive(pane, entry.path, format, window, cx);
        }
        let Some(path) = entry.path.local().map(Path::to_owned) else {
            if let Some(external) = fallback {
                self.open_regular_entry(pane, entry, external, window, cx)
            }
            return;
        };
        let Some(directory) = self.directory(pane) else {
            return;
        };
        let listing = directory.id;
        self.panes[pane].begin_open();
        let request = self.panes[pane].request();
        let probe = cx.background_executor().spawn(async move {
            let format = crate::detection::local_archive(&path);
            let run = format.is_none()
                && fallback == Some(true)
                && crate::system_open::runs_in_terminal(&path);
            (format, run)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (format, run) = probe.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.active != pane
                    || this.panes[pane].request() != request
                    || this.has_dialog()
                    || !this.directory(pane).is_some_and(|d| {
                        d.id == listing && d.focused().is_some_and(|e| e.path == entry.path)
                    })
                {
                    return;
                }
                if let Some(format) = format {
                    this.enter_archive(pane, entry.path, format, window, cx);
                } else if run && let Some(path) = entry.path.local() {
                    this.request_shell_file(path.to_owned(), false, window, cx);
                } else if let Some(external) = fallback {
                    this.open_regular_entry(pane, entry, external, window, cx);
                }
            });
        })
        .detach();
    }
    pub(super) fn enter_archive(
        &mut self,
        pane: usize,
        path: Location,
        format: &'static dyn dotdir_archive_api::ArchiveFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match Archive::mount_location(path, format) {
            Ok(root) => self.navigate(pane, root, window, cx),
            Err(error) => self.error(error, cx),
        }
    }
    pub(crate) fn open_system_location(
        &mut self,
        location: &Location,
        current_folder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = location.local() else {
            self.error(
                tr_static!("opening-open-system-location-open-with-system-default-requires-a"),
                cx,
            );
            return;
        };
        let metadata = match std::fs::metadata(path) {
            Ok(m) => m,
            Err(e) => {
                self.error(e, cx);
                return;
            }
        };
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        #[cfg(unix)]
        let mode = std::os::unix::fs::PermissionsExt::mode(&metadata.permissions());
        #[cfg(not(unix))]
        let mode = 0;
        let app = metadata.is_dir() && !current_folder && crate::system_open::is_application(path);
        let folder = metadata.is_dir() && !app;
        let risk = if app {
            Some(
                tr_static!("opening-open-system-location-this-is-a-macos-application-bundle")
                    .into(),
            )
        } else if folder {
            None
        } else {
            crate::display_name::launch_risk(&name, mode)
        };
        self.request_system_open(path.to_owned(), name, folder, risk, window, cx);
    }
    pub(super) fn request_system_open(
        &mut self,
        path: PathBuf,
        name: String,
        folder: bool,
        risk: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let warning = crate::display_name::name_warning(&name);
        let risk = risk.filter(|_| warning.is_some() || self.settings.confirm_run_programs);
        if warning.is_some() || risk.is_some() {
            // Never let a disguised name or a program open on a single keypress.
            let title = if risk.is_some() {
                tr_static!("opening-request-system-open-run-program")
            } else {
                tr_static!("opening-request-system-open-open-suspicious-file")
            };
            let shown = crate::display_name::display_name(&name);
            let mut description = crate::tr!(
                "opening-request-system-open-open-with-the-system",
                shown = shown.to_string()
            );
            for reason in [warning.map(|w| format!("{w}.")), risk]
                .into_iter()
                .flatten()
            {
                description.push('\n');
                description.push_str(&reason);
            }
            self.skip_run_confirmation = false;
            self.prompt(
                PromptKind::OpenExternal {
                    path,
                    target: LaunchTarget::System { folder },
                    // Disguised names always ask; only plain programs can opt out.
                    can_skip: warning.is_none(),
                },
                title,
                description,
                String::new(),
                window,
                cx,
            );
            return;
        }
        self.launch_system(path, folder, cx);
    }
    pub(super) fn launch_system(&mut self, path: PathBuf, folder: bool, cx: &mut Context<Self>) {
        let task = cx
            .background_executor()
            .spawn(async move { crate::system_open::launch(&path, folder) });
        cx.spawn(async move |this, cx| {
            if let Err(e) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.error(
                        crate::tr!(
                            "opening-launch-system-could-not-open-item",
                            e = e.to_string()
                        ),
                        cx,
                    )
                });
            }
        })
        .detach();
    }
    pub(super) fn open_regular_entry(
        &mut self,
        pane: usize,
        entry: Entry,
        external: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = entry.path.local().filter(|_| external) {
            let risk = crate::display_name::launch_risk(&entry.name, entry.mode);
            self.request_system_open(path.to_owned(), entry.name, false, risk, window, cx);
        } else {
            let readonly = entry.path.archive_member().is_some()
                || matches!(entry.path, Location::Provider(_));
            self.open_document_into(pane, entry.path, readonly, FileTab::Permanent, window, cx);
        }
    }
    pub(super) fn open_document_into(
        &mut self,
        pane: usize,
        path: Location,
        readonly: bool,
        target: FileTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_file_into(pane, path, readonly, target, None, window, cx);
    }

    pub(super) fn can_edit_remote_document(&self, path: &Location) -> bool {
        matches!(path, Location::Provider(path) if self.filesystems.can_edit_remote(path))
    }

    pub(super) fn viewer_filter(&self, path: &Location) -> Option<MediaFilter> {
        let bundled = MediaFilter::bundled();
        let builtin = bundled
            .matches(path.name_path())
            .then(|| (crate::media::VIEWER.priority, bundled.clone()));
        let extensions = self
            .extensions
            .iter()
            .flat_map(|e| &e.contributions)
            .filter_map(|c| c.viewer.as_ref())
            .filter_map(|v| {
                MediaFilter::new(&v.patterns)
                    .ok()
                    .filter(|f| f.matches(path.name_path()))
                    .map(|f| (v.priority, f))
            });
        builtin
            .into_iter()
            .chain(extensions)
            .max_by_key(|(priority, _)| *priority)
            .map(|(_, filter)| filter)
    }

    pub(crate) fn has_media_viewer(&self, path: &Location) -> bool {
        self.viewer_hints
            .get(path)
            .is_some_and(|h| h.image().is_some())
            || image_format(path).is_some()
            || self.viewer_filter(path).is_some()
    }

    pub(super) fn preferred_viewer(&self, path: &Location) -> ViewerPresentation {
        self.settings
            .viewer_presentations
            .get(&ViewerPresentation::file_type(path.name_path()))
            .copied()
            .unwrap_or_default()
    }

    pub(crate) fn viewer_menu(
        &self,
        tab: u64,
        path: &Location,
        current: ViewerPresentation,
        cx: &Context<Self>,
    ) -> ViewerMenu {
        ViewerMenu {
            owner: cx.weak_entity(),
            tab,
            path: path.clone(),
            current,
            archive: self.viewer_archive(path).is_some(),
            extension: self.provider(path).map(|v| v.2),
            preference: self.preferred_viewer(path),
            palette: self.palette,
        }
    }

    pub(crate) fn select_viewer_presentation(
        &mut self,
        tab: u64,
        path: &Location,
        mode: ViewerPresentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((pane, index)) = self.tab_position(tab) else {
            return;
        };
        if self.panes[pane].active != index {
            return;
        }
        let current = match &self.panes[pane].tabs[index].content {
            TabContent::Document(id) => self
                .documents
                .get(id)
                .filter(|d| d.readonly)
                .map(|d| &d.path),
            TabContent::Directory(b) => b.current().path.archive_source(),
            TabContent::Hex { path, view, .. } if view.read(cx).readonly => Some(path),
            TabContent::Image { path, .. } | TabContent::Media { path, .. } => Some(path),
            _ => None,
        };
        if current != Some(path) {
            return;
        }
        let key = ViewerPresentation::file_type(path.name_path());
        if let Err(error) = self.update_shared_settings(
            |settings| {
                if mode == ViewerPresentation::Auto {
                    settings.viewer_presentations.remove(&key);
                } else {
                    settings.viewer_presentations.insert(key, mode);
                }
            },
            cx,
        ) {
            self.error(error, cx);
            return;
        }
        self.focus_pane(pane, window, cx);
        self.open_file_into(
            pane,
            path.clone(),
            true,
            FileTab::Existing(tab),
            None,
            window,
            cx,
        );
    }

    pub(crate) fn viewer_archive(
        &self,
        path: &Location,
    ) -> Option<&'static dyn dotdir_archive_api::ArchiveFormat> {
        let name = self
            .viewer_hints
            .get(path)
            .and_then(|h| h.archive())
            .map(Path::new)
            .unwrap_or_else(|| path.name_path());
        ARCHIVE_FORMATS.for_path(name)
    }

    pub(super) fn install_presentation(
        &mut self,
        pane: usize,
        path: Location,
        target: FileTab,
        mode: ViewerPresentation,
        preloaded: Option<(dotdir_image_viewer::StillFormat, Vec<u8>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = target.existing();
        if mode == ViewerPresentation::Archive
            && let Some(format) = self.viewer_archive(&path)
        {
            match Archive::mount_location(path, format) {
                Ok(root) => {
                    let id = self.id();
                    self.install_content(
                        pane,
                        TabContent::Directory(DirectoryBrowser::new(id, root)),
                        target,
                        window,
                        cx,
                    );
                    self.reload(id);
                }
                Err(e) => self.error(e, cx),
            }
            return;
        }
        if mode == ViewerPresentation::Extension {
            if let Some(provider) = self.provider(&path) {
                if tab.is_none() {
                    self.panes[pane].begin_open();
                }
                let id = self.id();
                let owner = cx.weak_entity();
                let fs = self.filesystems.clone();
                let viewer = cx.new(|cx| {
                    native_viewer::View::new(owner, fs, path.clone(), provider, window, cx)
                });
                self.install_content(
                    pane,
                    TabContent::Image {
                        id,
                        path,
                        image: None,
                        viewer: Some(viewer),
                    },
                    target,
                    window,
                    cx,
                );
                return;
            }
        }
        if mode == ViewerPresentation::Media {
            if let Some(filter) = self
                .viewer_filter(&path)
                .or_else(|| preloaded.as_ref().map(|_| MediaFilter::bundled().clone()))
            {
                if tab.is_none() {
                    self.panes[pane].begin_open();
                }
                let id = tab.unwrap_or_else(|| self.id());
                let source = if tab.is_some() { 1 - pane } else { self.active };
                let sort = self.directory(source).map(|d| d.sort).unwrap_or_default();
                let parent = path.parent();
                let source_directory = self
                    .directory(source)
                    .filter(|d| {
                        Some(&d.path) == parent.as_ref()
                            || path.local().and_then(Path::parent).is_some_and(|parent| {
                                d.path
                                    .local()
                                    .and_then(|directory| directory.canonicalize().ok())
                                    .as_deref()
                                    == Some(parent)
                            })
                    })
                    .map(|d| (d.id, d.path.clone()));
                let view = cx.new(|cx| {
                    MediaViewer::new(
                        path.clone(),
                        self.filesystems.clone(),
                        filter,
                        self.settings.show_hidden,
                        sort,
                        preloaded,
                        window,
                        cx,
                    )
                });
                if tab
                    .and_then(|id| self.panes[pane].tabs.iter().find(|tab| tab.id() == id))
                    .is_some_and(|tab| tab.previous_preview.is_some())
                {
                    view.update(cx, |view, cx| view.set_visible(false, cx));
                }
                let subscription = cx.subscribe_in(
                    &view,
                    window,
                    move |this, view, event, window, cx| match event {
                        MediaEvent::AvailabilityChanged => cx.notify(),
                        MediaEvent::Close => {
                            if let Some((pane, index)) = this.tab_position(id)
                                && matches!(&this.panes[pane].tabs[index].content,
                                    TabContent::Media { view: current, .. } if current == view)
                            {
                                if pane != this.active
                                    || index != this.panes[pane].active
                                    || !this.escape_editor_layout(window, cx)
                                {
                                    this.request_close_tab(pane, id, window, cx);
                                }
                            }
                        }
                        MediaEvent::Changed => {
                            let Some((pane, index)) = this.tab_position(id) else {
                                return;
                            };
                            let target = &mut this.panes[pane].tabs[index];
                            let TabContent::Media {
                                path,
                                view: current,
                                ..
                            } = &mut target.content
                            else {
                                return;
                            };
                            if current.entity_id() != view.entity_id() {
                                return;
                            }
                            let new_path = view.read(cx).path.clone();
                            *path = new_path.clone();
                            let following = target.preview;
                            let (rows, columns) = this.layout(window);
                            let mut selected_path = None;
                            if (tab.is_none() || following)
                                && let Some((id, original_path)) = &source_directory
                                && let Some(directory) = this.directory_by_id(*id)
                                && &directory.path == original_path
                                && let Some(index) = directory
                                    .entries
                                    .iter()
                                    .position(|e| e.path.file_name() == new_path.file_name())
                            {
                                directory.cursor = index;
                                directory.ensure_visible(rows, columns);
                                selected_path = Some(directory.entries[index].path.clone());
                            }
                            if following {
                                // Keep the source spelling (e.g. /tmp versus /private/tmp).
                                // Decoder status changes must not restart the same preview.
                                this.panes[pane].tabs[index].preview_path =
                                    selected_path.or(Some(new_path));
                            }
                            if this.active == pane
                                && this.panes[pane].active == index
                                && !this.has_dialog()
                            {
                                this.focus_pane(pane, window, cx);
                            }
                            cx.notify();
                        }
                    },
                );
                self.install_content(
                    pane,
                    TabContent::Media {
                        id,
                        path,
                        view,
                        _subscription: subscription,
                    },
                    target,
                    window,
                    cx,
                );
                return;
            }
        }
        self.error(
            tr_static!("opening-install-presentation-the-requested-viewer-is-no-longer"),
            cx,
        );
    }
    pub(super) fn open_file_into(
        &mut self,
        pane: usize,
        path: Location,
        readonly: bool,
        target: FileTab,
        byte_mode: Option<ByteViewMode>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = target.existing();
        let path = match path {
            Location::Local(path) => Location::Local(path.canonicalize().unwrap_or(path)),
            archive => archive,
        };
        let mode = byte_mode.map(ViewerPresentation::from).unwrap_or_else(|| {
            if matches!(target, FileTab::EncodedPreview(..)) {
                return ViewerPresentation::Text;
            }
            if readonly {
                self.preferred_viewer(&path)
            } else {
                ViewerPresentation::Auto
            }
        });
        let force_text = mode == ViewerPresentation::Text;
        let byte_mode = mode.bytes();
        // A synchronous media or byte-mode switch must supersede outstanding reads too.
        let existing_request = tab.map(|id| {
            let generation = self.id();
            if let Some(t) = self.panes[pane].tabs.iter_mut().find(|t| t.id() == id) {
                t.load_request = generation;
            }
            generation
        });
        if let (Some(id), Some(mode)) = (tab, byte_mode)
            && let Some(TabContent::Hex {
                path: existing,
                view,
                ..
            }) = self.panes[pane]
                .tabs
                .iter()
                .find(|t| t.id() == id)
                .map(|t| &t.content)
            && *existing == path
            && view.read(cx).readonly == readonly
        {
            view.update(cx, |view, cx| view.set_mode(mode, window, cx));
            cx.notify();
            return;
        }
        let readonly = readonly || (!path.editable() && !self.can_edit_remote_document(&path));
        if let Some(mode) = byte_mode
            && tab.is_none()
            && let Some((index, view)) =
                self.panes[pane]
                    .tabs
                    .iter()
                    .enumerate()
                    .find_map(|(index, tab)| match &tab.content {
                        TabContent::Hex {
                            path: existing,
                            view,
                            ..
                        } if *existing == path
                            && view.read(cx).readonly == (readonly || path.local().is_none()) =>
                        {
                            Some((index, view.clone()))
                        }
                        _ => None,
                    })
        {
            view.update(cx, |view, cx| view.set_mode(mode, window, cx));
            if let FileTab::ByteMatch(offset) = target {
                view.update(cx, |v, cx| v.select(offset, window, cx));
            }
            self.set_tab(pane, index, window, cx);
            if let FileTab::FromPanel { source } = target {
                self.begin_editor_layout(pane, source);
            }
            return;
        }
        if matches!(mode, ViewerPresentation::Auto | ViewerPresentation::Text)
            && let Some(doc) = self
                .documents
                .values_mut()
                .find(|d| d.path == path && d.forced_text == force_text && d.readonly == readonly)
        {
            let id = doc.id;
            if !readonly && let Err(error) = doc.enable_editing() {
                self.error(error, cx);
                return;
            }
            self.enable_language_server(id, cx);
            if tab.is_none() {
                self.panes[pane].begin_open();
            }
            self.install_content(pane, TabContent::Document(id), target, window, cx);
            return;
        }
        if tab.is_none() {
            self.panes[pane].begin_open();
        }
        let request = existing_request.unwrap_or(self.panes[pane].request());
        let tx = self.tx.clone();
        let filesystems = self.filesystems.clone();
        if tab.is_none() {
            self.status = crate::tr!(
                "opening-open-file-into-opening",
                name = path.display().to_string()
            );
        }
        let encoding = match target {
            FileTab::EncodedPreview(_, encoding) => Some(encoding.to_owned()),
            _ => path.local().and_then(|p| self.resource_encoding(p)),
        };
        let catalog = self.config_catalog.clone();
        let enabled = self.settings.vscode.enabled.clone();
        let media = readonly && self.viewer_filter(&path).is_some();
        std::thread::spawn(move || {
            let mut hint = None;
            let mut probe =
                |file: &hex_file::HexFile, bytes: &[u8]| -> anyhow::Result<Option<OpenedFile>> {
                    let len = file.source.len();
                    let detected = hint.insert(catalog.hint(
                        path.name_path(),
                        bytes,
                        len == bytes.len() as u64,
                        &enabled,
                    ));
                    detected.open(&path, file, bytes, mode, media)
                };
            let result = hex_file::open_with(
                &path,
                readonly,
                mode,
                &filesystems,
                encoding.as_deref(),
                readonly.then_some(&mut probe),
            );
            let _ = tx.send(Message::Opened {
                request,
                pane,
                path,
                readonly,
                target,
                byte_mode: byte_mode.unwrap_or(if readonly {
                    ByteViewMode::Dump
                } else {
                    ByteViewMode::Hex
                }),
                hint,
                result,
            });
        });
    }
}
