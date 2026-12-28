use super::context_service::ContextKeys;
use super::document_service::Documents;
use super::*;
use crate::extension_window::Peer;
use crate::extension_window::Reply;
use dotdir_extension_api::services::context;
use dotdir_extension_api::services::document::{self, Service as _};
pub(crate) use dotdir_extension_api::services::{Folder, Request};
use serde_json::Value;
use url::Url;

pub(super) fn can_share_editor(
    shown: &HashMap<u64, Vec<Peer>>,
    id: u64,
    peer: &Peer,
    in_scope: bool,
) -> bool {
    in_scope
        || shown
            .get(&id)
            .is_some_and(|peers| peers.iter().any(|p| p.ptr_eq(peer)))
}

#[::core::prelude::v1::test]
fn transfer_visibility_is_specific_to_editor_and_host() {
    use std::sync::Arc;
    let a = crate::extension_window::endpoint(|_| {});
    let b = crate::extension_window::endpoint(|_| {});
    let shown = HashMap::from([(42, vec![Arc::downgrade(&a)])]);
    assert!(can_share_editor(&shown, 42, &Arc::downgrade(&a), false));
    assert!(!can_share_editor(&shown, 43, &Arc::downgrade(&a), false));
    assert!(!can_share_editor(&shown, 42, &Arc::downgrade(&b), false));
    assert!(can_share_editor(&shown, 42, &Arc::downgrade(&b), true));
}

#[derive(Default)]
pub(super) struct Requests {
    comparison: Option<Comparison>,
    routes: HashMap<String, (String, Peer)>,
    prompting_callback: bool,
    folders: HashMap<PathBuf, Vec<Folder>>,
    pub(super) shown: HashMap<u64, Vec<Peer>>,
    focused: bool,
    next_publish: Option<Instant>,
    published: Vec<(Peer, Published)>,
    // An opened document can exist before the extension gives it a tab.
    hidden: HashMap<u64, Vec<(Peer, u64)>>,
    pub(super) saves: HashMap<u64, (SaveReply, crate::extension_window::PathPrompt)>,
    // QuickJS subscription id per extension, keyed by the target document.
    pub(super) watches: HashMap<String, HashMap<u64, Watch>>,
}
impl Requests {
    pub(super) fn retains(&self, id: u64) -> bool {
        self.hidden.contains_key(&id)
    }
}

pub(super) struct Watch {
    pub(super) document: u64,
    pub(super) revision: Option<String>,
}

/// A deferred save reply. The caller's weak endpoint gates lifetime checks.
pub(super) struct SaveReply {
    peer: Peer,
    reply: Box<dyn FnOnce(Value) + 'static>,
}
impl SaveReply {
    pub(super) fn new(peer: Peer, reply: Box<dyn FnOnce(Value) + 'static>) -> Self {
        Self { peer, reply }
    }
    fn peer(&self) -> &Peer {
        &self.peer
    }
    fn live(&self) -> bool {
        self.peer.strong_count() > 0
    }
    fn send(self, value: Value) {
        (self.reply)(value);
    }
}

impl Document {
    pub(super) fn extension_uri(&self) -> Option<String> {
        if let Some((uri, _)) = &self.untitled {
            return Some(uri.clone());
        }
        Url::from_file_path(self.path.local()?).ok().map(Into::into)
    }

    pub(super) fn editor_language(&self) -> &str {
        self.requested_language()
            .or_else(|| self.untitled.as_ref().map(|(_, id)| id.as_str()))
            .or_else(|| self.services.primary().map(|b| b.language.as_str()))
            .unwrap_or_else(|| extension_adapter::language_id(self.path.name_path()))
    }

    fn option_snapshot(&self) -> Value {
        json!({"tabSize":self.editor_options.indent.tab_size,"indentSize":self.editor_options.indent.tab_size,"insertSpaces":!self.editor_options.indent.hard_tabs,"lineNumbers":u8::from(self.line_numbers),"cursorStyle":1})
    }
    pub(super) fn extension_snapshot(&self, cx: &App) -> Value {
        let editor = self.input.read(cx);
        let mut value = json!(extension_adapter::editor_snapshot(
            self.path.name_path(),
            self.version,
            editor.text(),
            editor.selected_range(),
            editor.is_selection_reversed()
        ));
        if let Some((before, action)) = editor.history_change() {
            value["history"] = json!({"from":format!("{}:{before}",self.id),"action":action});
        }
        value["encoding"] = json!(self.codec.name());
        value["options"] = self.option_snapshot();
        value["revision"] = json!(self.extension_revision(cx));
        value["uri"] = json!(self.extension_uri());
        value["isDirty"] = json!(self.dirty());
        value["languageId"] = json!(self.editor_language());
        value
    }

    pub(super) fn apply_selections(
        &self,
        version: u64,
        ranges: &[lsp_types::Range],
        cx: &mut App,
    ) -> bool {
        if self.version != version {
            return false;
        }
        self.input.update(cx, |editor, cx| {
            let text = editor.text();
            // Validate every UTF-16 endpoint before touching the editor.
            let Some(offsets) = dotdir_editor_core::selections(text, ranges) else {
                return false;
            };
            // Both editors keep the first selection as the primary one.
            let mut cursors = offsets.into_iter();
            let (range, reversed) = cursors.next().unwrap();
            editor.set_selected_range_with_direction(range, reversed, cx);
            for (range, reversed) in cursors {
                editor.add_selection_with_direction(range, reversed, cx);
            }
            true
        })
    }

    pub(super) fn extension_revision(&self, cx: &App) -> String {
        format!("{}:{}", self.id, self.input.read(cx).document_revision())
    }

    pub(super) fn apply_extension_edits(
        &mut self,
        revision: &str,
        edits: Vec<extension_adapter::Edit>,
        window: &mut Window,
        cx: &mut Context<DotDir>,
    ) -> bool {
        let id = self.id;
        let input = self.input.clone();
        input.update(cx, |editor, cx| {
            format!("{id}:{}", editor.document_revision()) == revision
                && extension_adapter::EditBatch::prepare(editor.text(), edits)
                    .is_some_and(|batch| batch.apply(editor, window, cx))
        })
    }
}

impl DotDir {
    pub(super) fn extension_document_id(&self, uri: &str) -> Option<u64> {
        let local = Url::parse(uri).ok()?.to_file_path().ok();
        self.documents
            .values()
            .find(|doc| {
                !doc.readonly
                    && match &local {
                        Some(path) => doc.path.local() == Some(path.as_path()),
                        None => doc.untitled.as_ref().is_some_and(|(key, _)| key == uri),
                    }
            })
            .map(|doc| doc.id)
    }

    /// Route command guest requests through the same document dispatch as
    /// the extension window. The guest gets a real endpoint, so replies, leases
    /// and visibility follow the existing host rules.
    pub(super) fn handle_guest_service(
        &mut self,
        extension: &str,
        id: u64,
        request: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(worker) = self.native_commands.get(extension)
            && !worker.claim(id)
        {
            return;
        }
        let Some(peer) = self.guest_peer(extension) else {
            return;
        };
        let Some(guest) = self.extensions.iter().find(|e| e.manifest.id == extension) else {
            return Reply { peer, id }.error(tr_static!(
                "extension-documents-handle-guest-service-extension-is-not-loaded"
            ));
        };
        let allowed = peer
            .upgrade()
            .is_some_and(|endpoint| endpoint.owns(extension))
            && !crate::policy::current().restricts_packages();
        let trusted = self.guest_workspace_trusted();
        use dotdir_extension_api::services::guest::{self, Call, Mode};
        let mode = if self.native_commands.get(extension).is_some() {
            Mode::Native
        } else {
            Mode::QuickJs
        };
        if let Some(root) = request.get("__debugWorkspace") {
            if !allowed
                || !trusted
                || self.native_commands.get(extension).is_none()
                || self.vscode_host.workspace().and_then(|p| p.to_str()) != root.as_str()
                || !guest
                    .manifest
                    .permissions
                    .contains(&dotdir_extension_api::access::Permission::Debugging)
            {
                self.debug_sessions.retire(&peer);
                return Reply { peer, id }.error(tr_static!("guest-debug-trust-required"));
            }
            if let Some(detail) = request["__debugConsent"].as_str() {
                return self.confirm_adapter(
                    Reply { peer, id },
                    extension,
                    detail,
                    request["adapterPath"].as_str().unwrap_or_default(),
                    window,
                    cx,
                );
            }
        }
        let (spec, call) =
            match guest::authorize(request, mode, &guest.manifest.permissions, allowed, trusted) {
                Ok(pair) => pair,
                Err(e) => return Reply { peer, id }.error(e),
            };
        let request = match call {
            Call::Window(action) => {
                return self.guest_window_call(extension, Reply { peer, id }, action, window, cx);
            }
            Call::Host(request) => request,
        };
        if let Request::Notebook { notebook } = request {
            return self.receive_notebook(Reply { peer, id }, notebook, false, window, cx);
        }
        if let Request::DebugSession { session } = request {
            if !self.guest_workspace_trusted() {
                return Reply { peer, id }.error(tr_static!("guest-debug-trust-required"));
            }
            return self.receive_debug(Reply { peer, id }, session, false, cx);
        }
        if let Request::PickTask { tasks } = request {
            return self.pick_guest_task(Reply { peer, id }, true, tasks, window, cx);
        }
        if let Request::PublishTests { controller } = request {
            return self.receive_tests(
                Reply { peer, id },
                Some(extension.to_string()),
                controller,
                cx,
            );
        }
        if let Request::Watch {
            id: watch,
            uri,
            enabled,
        } = request
        {
            let result = Documents::new(self, window, cx, peer.clone()).watch(
                extension,
                watch,
                uri.as_deref(),
                enabled,
            );
            return match result {
                Ok(value) => Reply { peer, id }.send(value),
                Err(error) => Reply { peer, id }.error(error),
            };
        }
        if spec.group == "files" {
            self.guest_filesystem_request(peer, id, request, cx);
            return;
        }
        self.extension_document_request(peer, id, request, window, cx)
    }

    fn guest_peer(&mut self, extension: &str) -> Option<Peer> {
        if let Some(endpoint) = self.guest_endpoints.get(extension) {
            return Some(std::sync::Arc::downgrade(endpoint));
        }
        let endpoint = if let Some(worker) = self.native_commands.get(extension) {
            let weak = Arc::downgrade(worker);
            crate::extension_window::endpoint(move |frame| {
                if let Some(worker) = weak.upgrade() {
                    worker.respond(frame)
                }
            })
        } else {
            let host = self.extension_host.clone()?;
            let owner = extension.to_owned();
            crate::extension_window::endpoint(move |frame| host.respond(owner.clone(), frame))
        };
        endpoint.authorize(false, false, None, [extension.to_owned()]);
        self.guest_endpoints
            .insert(extension.to_owned(), endpoint.clone());
        Some(std::sync::Arc::downgrade(&endpoint))
    }

    pub(super) fn resource_encoding(&self, path: &Path) -> Option<String> {
        self.resource_setting(path, "files.encoding")
            .and_then(|v| v.as_str().map(str::to_owned))
            .filter(|s| s != "utf8")
    }
    pub(super) fn resource_setting(&self, path: &Path, key: &str) -> Option<serde_json::Value> {
        let settings = &self.settings.vscode;
        let root = path
            .parent()
            .into_iter()
            .flat_map(Path::ancestors)
            .find(|p| {
                settings.project_layers.contains_key(*p)
                    || settings.workspaces.contains_key(*p)
                    || crate::project_settings::path(p).is_file()
            });
        // A file can be opened before the first workspace settings poll.
        let initial = root
            .filter(|r| !settings.project_layers.contains_key(*r))
            .map(|r| {
                let mut initial = settings.clone();
                if let Ok(values) = crate::project_settings::read(r) {
                    initial.project_layers.insert(r.to_owned(), values);
                }
                initial
            });
        let settings = initial.as_ref().unwrap_or(settings);
        self.config_catalog.runtime_value(
            key,
            settings,
            root,
            Some(extension_adapter::language_id(path)),
            self.settings.trusts(path),
        )
    }
    fn opened_for_extension(&mut self, id: u64, reply: Reply, cx: &App) {
        let mut value = self.documents[&id].extension_snapshot(cx);
        if let Some(owners) = self.extension_documents.hidden.get_mut(&id) {
            owners.retain(|(owner, _)| !owner.ptr_eq(&reply.peer));
            owners.push((reply.peer.clone(), reply.id));
            value["lease"] = json!(reply.id);
        }
        reply.send(value);
    }

    pub(super) fn poll_callback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.extension_documents.prompting_callback || self.vscode_extensions.is_empty() {
            return;
        }
        let Some(callback) = crate::callback::take(self.window_id, window.is_window_active())
        else {
            return;
        };
        let id = &callback.extension;
        if !self.settings.vscode.enabled(id) || !self.vscode_extensions.iter().any(|e| e.id == *id)
        {
            return;
        }
        cx.activate(true);
        window.activate_window();
        let answer = window.prompt(
            PromptLevel::Info,
            &crate::tr!(
                "extension-documents-poll-callback-open-an-external-link-in",
                id = id.to_string()
            ),
            Some(tr_static!(
                "extension-documents-poll-callback-continue-only-if-you-expected-this"
            )),
            &[
                gpui_kit::PromptButton::cancel(tr_static!(
                    "extension-documents-poll-callback-cancel"
                )),
                gpui_kit::PromptButton::new(tr_static!("extension-documents-poll-callback-open")),
            ],
            cx,
        );
        self.extension_documents.prompting_callback = true;
        cx.spawn(async move |this, cx| {
            let allowed = matches!(answer.await, Ok(1));
            let _ = this.update(cx, |this, cx| {
                this.extension_documents.prompting_callback = false;
                let id = callback.extension;
                if !allowed || !this.settings.vscode.enabled(&id) {
                    return;
                }
                this.check_extension_workspace(cx);
                if let Some(key) = callback.route
                    && let Some((owner, peer)) = this.extension_documents.routes.get(&key)
                {
                    if owner != &id {
                        return;
                    }
                    if let Some(endpoint) = peer.upgrade() {
                        (endpoint.0)(
                            json!({"kind":"uriCallback","extension":id,"uri":callback.uri}),
                        );
                        return;
                    }
                }
                if let Some(ext) = this
                    .vscode_extensions
                    .iter()
                    .find(|e| e.id == id && e.provides_language())
                {
                    let trusted = this.vscode_host.trusted;
                    if ext.available(trusted)
                        && let Some(root) = this.vscode_host.callback_root()
                        && this
                            .language_servers
                            .uri_callback(ext, root, trusted, &this.settings.vscode, callback.uri)
                            .is_ok()
                    {
                        return;
                    }
                    this.status = tr_static!(
                        "extension-documents-poll-callback-extension-unavailable-for-this-link"
                    )
                    .into();
                    cx.notify();
                    return;
                }
                if this
                    .vscode_host
                    .callback(
                        &this.settings.vscode,
                        &this.vscode_extensions,
                        id,
                        callback.uri,
                    )
                    .is_err()
                {
                    this.status = tr_static!(
                        "extension-documents-poll-callback-extension-unavailable-for-this-link"
                    )
                    .into();
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn extension_document_request(
        &mut self,
        peer: Peer,
        id: u64,
        request: Request,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reply = Reply { peer, id };
        if reply.peer.strong_count() == 0 {
            return;
        }
        if let Request::PublishTests { controller } = request {
            return self.receive_tests(reply, None, controller, cx);
        }
        if let Request::PickTask { tasks } = request {
            return self.pick_guest_task(reply, false, tasks, window, cx);
        }
        if let Request::DebugSession { session } = request {
            if self.trusted_peer_root(&reply.peer).is_none() {
                return reply.error(tr_static!("document-debug-trust-required"));
            }
            return self.receive_debug(reply, session, true, cx);
        }
        if let Request::Notebook { notebook } = request {
            return self.receive_notebook(reply, notebook, true, window, cx);
        }
        if matches!(request, Request::Watch { .. }) {
            return reply.error(tr_static!("document-watch-unavailable"));
        }
        let context = {
            let mut service = ContextKeys::new(self, window, cx);
            context::dispatch(&mut service, &request)
        };
        if let Some(value) = context {
            return reply.send(value);
        }
        let dispatched = {
            let mut service = Documents::new(self, window, cx, reply.peer.clone());
            document::dispatch(&mut service, &request)
        };
        if let Some(result) = dispatched {
            return match result {
                Ok(value) => reply.send(value),
                Err(error) => reply.error(error),
            };
        }
        if let Request::WorkspaceText { files } = request {
            let root = self
                .command_router
                .editor_peers()
                .find(|(p, _)| p.ptr_eq(&reply.peer))
                .and_then(|(_, c)| c.trusted_root());
            let allowed = root.is_some_and(|root| {
                self.settings.trusts(root)
                    && files.iter().all(|f| {
                        lsp::uri_to_path(&f.uri)
                            .and_then(|p| p.canonicalize().ok())
                            .is_some_and(|p| p.starts_with(root))
                    })
            });
            if !allowed {
                return reply.send(json!(false));
            }
            self.edit_text(files, window, cx, move |view, result, cx| {
                if let Err(e) = &result {
                    view.report_error(
                        tr_static!("extension-documents-extension-document-request-workspace-edit"),
                        e,
                        cx,
                    )
                }
                reply.send(json!(result.is_ok()))
            });
            return;
        }
        if let Request::Folders {
            root,
            mut folders,
            previous,
        } = request
        {
            let Some((_, owner)) = self
                .command_router
                .editor_peers()
                .find(|(p, c)| p.ptr_eq(&reply.peer) && c.project() == Some(root.as_path()))
            else {
                return reply.error(tr_static!(
                    "extension-documents-extension-document-request-workspace-changed"
                ));
            };
            let trusted = owner.trusted_root().is_some();
            let mut seen = std::collections::HashSet::new();
            for folder in &mut folders {
                let Ok(path) = folder.path.canonicalize() else {
                    return reply.error(tr_static!(
                        "extension-documents-extension-document-request-folder-unavailable"
                    ));
                };
                if !path.is_dir()
                    || !seen.insert(path.clone())
                    || trusted && !self.settings.trusts(&path)
                {
                    return reply.error(tr_static!("workspace-folder-duplicate-or-unavailable"));
                }
                folder.path = path;
            }
            let state = &mut self.extension_documents;
            if state.folders.get(&root) == previous.as_ref() {
                state.folders.insert(root.clone(), folders);
                for (_, last) in &mut state.published {
                    if last.project.as_ref() == Some(&root) {
                        last.project = None
                    }
                }
            }
            let event = json!({"kind":"folders","root":root,"folders":state.folders.get(&root),"grants":self.settings.trusted_folders});
            reply.send(event);
            return;
        }
        let mut request = request;
        if let Request::Open {
            encoding: Some(name),
            uri,
            ..
        } = &mut request
            && crate::encoding::Codec::named(name).is_err()
        {
            let path = Url::parse(uri)
                .ok()
                .and_then(|url| url.to_file_path().ok())
                .unwrap_or_default();
            *name = self
                .resource_encoding(&path)
                .unwrap_or_else(|| "utf8".into());
        }
        let uri = match &request {
            Request::Transcode {
                encode,
                content,
                encoding,
                uri,
            } => {
                use base64::{Engine, engine::general_purpose::STANDARD};
                let name = encoding
                    .clone()
                    .filter(|s| crate::encoding::Codec::named(s).is_ok())
                    .or_else(|| {
                        self.resource_encoding(
                            &Url::parse(uri.as_ref()?).ok()?.to_file_path().ok()?,
                        )
                    });
                let name = name.or_else(|| self.resource_encoding(Path::new("")));
                let result = (|| -> anyhow::Result<String> {
                    let codec = crate::encoding::Codec::named(name.as_deref().unwrap_or("utf8"))?;
                    if *encode {
                        Ok(STANDARD.encode(codec.encode(content)?))
                    } else {
                        let bytes = STANDARD.decode(content)?;
                        let text = crate::encoding::Codec::detect(&bytes, codec).decode(&bytes)?;
                        anyhow::ensure!(!text.contains('\0'), "Binary content");
                        Ok(text)
                    }
                })();
                return match result {
                    Ok(s) => reply.send(json!(s)),
                    Err(e) => reply.error(e),
                };
            }
            Request::Folders { .. } => unreachable!(),
            Request::WorkspaceText { .. } => unreachable!(),
            Request::Notebook { .. }
            | Request::DebugSession { .. }
            | Request::Snapshot { .. }
            | Request::PickTask { .. }
            | Request::PublishTests { .. } => unreachable!(),
            Request::SetSelection { .. } => unreachable!(),
            Request::Watch { .. } => unreachable!(),
            Request::ContextKeys | Request::EvaluateWhen { .. } => unreachable!(),
            Request::ExpandSnippet { source, vars } => {
                return reply.send(json!(EditorState::snippet_text(&source, &vars)));
            }
            Request::Languages => {
                return reply.send(json!(self.config_catalog.languages.languages()));
            }
            Request::ReadClipboard => {
                return reply.send(json!(
                    cx.read_from_clipboard()
                        .and_then(|c| c.text())
                        .unwrap_or_default()
                ));
            }
            Request::WriteClipboard { value } => {
                cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                return reply.send(Value::Null);
            }
            Request::Compare {
                original,
                modified,
                title,
            } => {
                let (Some(a), Some(b)) = (
                    self.extension_document_id(original),
                    self.extension_document_id(modified),
                ) else {
                    return reply.error(tr_static!("compare-open-documents-first"));
                };
                if let Some(old) = self
                    .extension_documents
                    .comparison
                    .take()
                    .and_then(|c| c.waiting)
                {
                    old.error(tr_static!(
                        "extension-documents-extension-document-request-comparison-replaced"
                    ))
                }
                self.extension_documents.comparison = Some(Comparison {
                    ids: [a, b],
                    title: title.clone(),
                    revision: String::new(),
                    info: Value::Null,
                    waiting: Some(reply),
                    pending: None,
                });
                self.extension_documents.next_publish = None;
                cx.notify();
                return;
            }
            Request::CallbackRoute { extension } => {
                let routes = &mut self.extension_documents.routes;
                routes.retain(|_, (_, peer)| peer.strong_count() > 0);
                let key = routes
                    .iter()
                    .find(|(_, (id, p))| id == extension && p.ptr_eq(&reply.peer))
                    .map(|(k, _)| k.clone())
                    .unwrap_or_else(|| format!("{}.{}", self.window_id, crate::callback::token()));
                routes.insert(key.clone(), (extension.clone(), reply.peer.clone()));
                return reply.send(json!(key));
            }
            Request::OpenExternal { value } => {
                let Some(url) = crate::markdown_view::external_url(value) else {
                    return reply.send(json!(false));
                };
                let opened = cx
                    .background_executor()
                    .spawn(async move { open::that(url).is_ok() });
                cx.spawn(async move |_, _| reply.send(json!(opened.await)))
                    .detach();
                return;
            }
            Request::PickPaths {
                save,
                directory,
                filters,
                title,
                files,
                folders,
                multiple,
            } => {
                let mut dialog = rfd::AsyncFileDialog::new().set_parent(window);
                if let Some(title) = title {
                    dialog = dialog.set_title(title);
                }
                if let Some(path) = directory {
                    if path.is_dir() {
                        dialog = dialog.set_directory(path);
                    } else {
                        if let Some(parent) = path.parent() {
                            dialog = dialog.set_directory(parent);
                        }
                        if let Some(name) = path.file_name() {
                            dialog = dialog.set_file_name(name.to_string_lossy());
                        }
                    }
                }
                for (name, extensions) in filters {
                    if !extensions.is_empty() {
                        dialog = dialog.add_filter(name, extensions);
                    }
                }
                let (save, files, folders, multiple) = (*save, *files, *folders, *multiple);
                let waiting = crate::extension_window::PathPrompt::new(reply.peer.clone());
                cx.spawn(async move |_, _| {
                    let _waiting = waiting;
                    let selected = match (save, files, folders, multiple) {
                        (true, ..) => dialog.save_file().await.map(|p| vec![p]),
                        #[cfg(target_os = "macos")]
                        (false, true, true, true) => dialog.pick_files_or_folders().await,
                        #[cfg(target_os = "macos")]
                        (false, true, true, false) => {
                            dialog.pick_file_or_folder().await.map(|p| vec![p])
                        }
                        // Windows and Linux native pickers use folder mode for mixed requests.
                        (false, _, true, true) => dialog.pick_folders().await,
                        (false, _, true, false) => dialog.pick_folder().await.map(|p| vec![p]),
                        (false, _, false, true) => dialog.pick_files().await,
                        (false, _, false, false) => dialog.pick_file().await.map(|p| vec![p]),
                    };
                    reply.send(json!(selected.map(|paths| {
                        paths
                            .into_iter()
                            .map(|p| p.path().to_owned())
                            .collect::<Vec<_>>()
                    })));
                })
                .detach();
                return;
            }

            Request::Release { lease } => {
                for owners in self.extension_documents.hidden.values_mut() {
                    owners.retain(|(peer, token)| *token != *lease || !peer.ptr_eq(&reply.peer));
                }
                self.poll_extension_documents(cx);
                return;
            }
            Request::Dirty { include_untitled } => {
                reply.send(json!(
                    self.documents
                        .values()
                        .filter(|d| d.dirty() && (*include_untitled || d.untitled.is_none()))
                        .filter_map(Document::extension_uri)
                        .collect::<Vec<_>>()
                ));
                return;
            }
            Request::Options { uri, .. }
            | Request::Selections { uri, .. }
            | Request::Reveal { uri, .. }
            | Request::SetLanguage { uri, .. }
            | Request::Open { uri, .. }
            | Request::Show { uri, .. }
            | Request::Snippet { uri, .. }
            | Request::Edit { uri, .. }
            | Request::Save { uri, .. } => uri,
            Request::ReadText { .. }
            | Request::ReadFile { .. }
            | Request::WriteText { .. }
            | Request::WriteFile { .. }
            | Request::Stat { .. }
            | Request::ReadDirectory { .. }
            | Request::CreateDirectory { .. }
            | Request::Delete { .. }
            | Request::Rename { .. }
            | Request::Copy { .. } => {
                unreachable!("filesystem requests are routed separately")
            }
        };
        let Some(id) = self.extension_document_id(uri) else {
            match request {
                Request::Open {
                    encoding,
                    uri,
                    content,
                    language,
                } => self
                    .open_extension_document(uri, content, language, encoding, reply, window, cx),
                Request::Edit { .. } | Request::Save { .. } => reply.send(Value::Null),
                _ => reply.error(tr_static!(
                    "extension-documents-extension-document-request-document-is-no-longer-open"
                )),
            }
            return;
        };
        match request {
            Request::Options { values, .. } => {
                let o = &mut self.documents.get_mut(&id).unwrap().editor_options;
                if let Some(n) = values["tabSize"].as_u64().filter(|n| (1..=32).contains(n)) {
                    o.size = Some(n as usize)
                }
                if values["tabSize"] == "auto" {
                    o.size = None
                }
                if let Some(b) = values["insertSpaces"].as_bool() {
                    o.spaces = Some(b)
                }
                if values["insertSpaces"] == "auto" {
                    o.spaces = None
                }
                if let Some(n) = values["lineNumbers"].as_u64().filter(|n| *n <= 1) {
                    o.lines = Some(n == 1)
                }
                self.sync_editor_options(window, cx);
                reply.send(json!(true))
            }
            Request::Selections {
                version, ranges, ..
            } => {
                let applied = self.documents[&id].apply_selections(version, &ranges, cx);
                reply.send(json!(applied));
            }
            Request::Reveal {
                range, alignment, ..
            } => {
                self.documents.get_mut(&id).unwrap().editor_options.reveal =
                    Some((range, alignment));
                self.sync_editor_options(window, cx);
                reply.send(json!(true))
            }
            Request::SetLanguage { language, .. } => {
                if !self.grammars.has_language(&language)
                    && !self
                        .config_catalog
                        .languages
                        .languages()
                        .contains(&language)
                {
                    return reply.error(tr_static!("document-unknown-language"));
                }
                if self.documents[&id].editor_language() != language {
                    let doc = self.documents.get_mut(&id).unwrap();
                    doc.clear_language_server(None, cx);
                    doc.language_override = Some(language.clone());
                    for editor in std::iter::once(&doc.input).chain(doc.inactive_editor()) {
                        editor.update(cx, |state, cx| {
                            self.grammars.configure_as(
                                doc.path.name_path(),
                                Some(&language),
                                state,
                                cx,
                            )
                        });
                    }
                    self.enable_language_server(id, cx);
                    cx.notify();
                }
                self.opened_for_extension(id, reply, cx)
            }
            Request::Transcode { .. } => unreachable!(),
            Request::Notebook { .. }
            | Request::DebugSession { .. }
            | Request::Snapshot { .. }
            | Request::PickTask { .. }
            | Request::PublishTests { .. } => unreachable!(),
            Request::Watch { .. } => unreachable!(),
            Request::ContextKeys | Request::EvaluateWhen { .. } => unreachable!(),
            Request::Open {
                uri,
                encoding: Some(name),
                ..
            } => {
                let codec = match crate::encoding::Codec::named(&name) {
                    Ok(c) => c,
                    Err(e) => return reply.error(e),
                };
                let doc = &self.documents[&id];
                if codec.name() == doc.codec.name() {
                    return self.opened_for_extension(id, reply, cx);
                }
                if doc.untitled.is_some() {
                    return reply.error(tr_static!("document-cannot-reopen-untitled"));
                }
                if doc.dirty() || doc.saving() {
                    return reply.error(tr_static!("document-encoding-pending-edits"));
                }
                self.open_extension_document(uri, None, None, Some(name), reply, window, cx)
            }
            Request::Open { .. } => self.opened_for_extension(id, reply, cx),
            Request::Show {
                column,
                preview,
                preserve_focus,
                selection,
                ..
            } => {
                let pane = match column {
                    -2 => 1 - self.active,
                    1 => 0,
                    2 => 1,
                    _ => self.active,
                };
                if let Some(range) = selection {
                    self.documents[&id].input.update(cx, |editor, cx| {
                        let text = editor.text();
                        let offset = |p| text.position_to_offset(&lsp::editor_position(text, p));
                        let start = offset(range.start);
                        editor.set_selected_range(start..offset(range.end).max(start), cx);
                    });
                }
                let target = if preview {
                    FileTab::Preview {
                        after: self.preview_origin(pane),
                    }
                } else {
                    FileTab::Permanent
                };
                let peers = self.extension_documents.shown.entry(id).or_default();
                if !peers.iter().any(|p| p.ptr_eq(&reply.peer)) {
                    peers.push(reply.peer.clone())
                }
                self.extension_documents.hidden.remove(&id);
                self.enable_language_server(id, cx);
                self.install_content_with_focus(
                    pane,
                    TabContent::Document(id),
                    target,
                    !preserve_focus,
                    window,
                    cx,
                );
                let mut value = self.documents[&id].extension_snapshot(cx);
                self.sync_editor_options(window, cx);
                value["options"] = self.documents[&id].option_snapshot();
                value["column"] = json!(pane + 1);
                reply.send(value);
            }
            Request::Snippet {
                revision,
                entries,
                source,
                before,
                after,
                ..
            } => {
                let input = self.documents[&id].input.clone();
                let ok = input.update(cx, |editor, cx| {
                    if format!("{id}:{}", editor.document_revision()) != revision {
                        return false;
                    }
                    let Some(entries) = entries
                        .into_iter()
                        .map(|e| {
                            Some((
                                extension_adapter::offset_at(editor.text(), e.range.start)?
                                    ..extension_adapter::offset_at(editor.text(), e.range.end)?,
                                source.clone(),
                                e.vars,
                            ))
                        })
                        .collect::<Option<Vec<_>>>()
                    else {
                        return false;
                    };
                    editor.insert_snippets(entries, vec![], before, after, window, cx)
                });
                let entity = cx.entity();
                cx.defer(move |cx| {
                    reply.send(
                        entity
                            .read(cx)
                            .documents
                            .get(&id)
                            .filter(|_| ok)
                            .map_or(Value::Null, |d| d.extension_snapshot(cx)),
                    )
                });
            }
            Request::SetSelection { .. } => unreachable!(),
            Request::Edit {
                uri,
                revision,
                edits,
            } => {
                Documents::new(self, window, cx, reply.peer.clone()).apply_edits(
                    &uri,
                    &revision,
                    edits,
                    Box::new(move |value| reply.send(value)),
                );
            }
            Request::Save { uri, save_as } => {
                Documents::new(self, window, cx, reply.peer.clone()).save(
                    &uri,
                    save_as,
                    Box::new(move |value| reply.send(value)),
                );
            }
            Request::WorkspaceText { .. }
            | Request::Folders { .. }
            | Request::ExpandSnippet { .. }
            | Request::Languages
            | Request::ReadClipboard
            | Request::WriteClipboard { .. }
            | Request::Compare { .. }
            | Request::CallbackRoute { .. }
            | Request::OpenExternal { .. }
            | Request::PickPaths { .. }
            | Request::Release { .. }
            | Request::Dirty { .. }
            | Request::ReadText { .. }
            | Request::ReadFile { .. }
            | Request::WriteText { .. }
            | Request::WriteFile { .. }
            | Request::Stat { .. }
            | Request::ReadDirectory { .. }
            | Request::CreateDirectory { .. }
            | Request::Delete { .. }
            | Request::Rename { .. }
            | Request::Copy { .. } => {
                unreachable!()
            }
        }
    }

    fn open_extension_document(
        &mut self,
        uri: String,
        content: Option<String>,
        language: Option<String>,
        encoding: Option<String>,
        reply: Reply,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(url) = Url::parse(&uri) else {
            return reply.error(tr_static!(
                "extension-documents-open-extension-document-invalid-document-uri"
            ));
        };
        if url.scheme() == "untitled" {
            let name = url
                .path()
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or(tr_static!(
                    "extension-documents-open-extension-document-untitled"
                ));
            let Ok(path) = ProviderPath::root("untitled")
                .checked_child(&self.id().to_string())
                .and_then(|p| p.checked_child(name))
            else {
                return reply.error(tr_static!("document-invalid-untitled-name"));
            };
            let encoding = encoding.or_else(|| self.resource_encoding(Path::new("")));
            let text = content.unwrap_or_default();
            let dirty = !text.is_empty();
            let codec = match crate::encoding::Codec::named(encoding.as_deref().unwrap_or("utf8")) {
                Ok(c) => c,
                Err(e) => return reply.error(e),
            };
            let id = self.create_text_document(
                codec,
                Location::Provider(path),
                text,
                ContentHash::new(b""),
                None,
                None,
                false,
                false,
                None,
                window,
                cx,
            );
            let doc = self.documents.get_mut(&id).unwrap();
            doc.untitled = Some((uri, language.unwrap_or_else(|| "plaintext".into())));
            if dirty {
                doc.invalidate_saved_version();
                doc.edited = true;
            }
            self.extension_documents.hidden.insert(id, Vec::new());
            return self.opened_for_extension(id, reply, cx);
        }
        let Ok(path) = url.to_file_path() else {
            return reply.error(tr_static!("document-local-or-untitled-required"));
        };
        let explicit = encoding.is_some();
        let encoding = encoding.or_else(|| self.resource_encoding(&path));
        let fs = self.filesystems.clone();
        let read = cx.background_executor().spawn(async move {
            let path = Location::Local(path.canonicalize()?);
            let file = hex_file::open_encoded(
                &path,
                false,
                ViewerPresentation::Auto,
                &fs,
                encoding.as_deref(),
            )?;
            Ok::<_, anyhow::Error>((path, file))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if reply.peer.strong_count() == 0 {
                    return;
                }
                let (path, file) = match result {
                    Ok(pair) => pair,
                    Err(error) => return reply.error(error),
                };
                let id = if let Some(doc) = this
                    .documents
                    .values()
                    .find(|d| !d.readonly && d.path == path)
                {
                    let id = doc.id;
                    if explicit {
                        let OpenedFile::Text {
                            codec,
                            text,
                            hash,
                            disk_revision,
                            ..
                        } = file
                        else {
                            return reply.error(tr_static!(
                                "extension-documents-open-extension-document-cannot-decode-document"
                            ));
                        };
                        let doc = this.documents.get_mut(&id).unwrap();
                        if doc.dirty() || doc.saving() {
                            return reply.error(tr_static!("document-changed-reopening"));
                        }
                        doc.codec = codec;
                        doc.last_disk_revision = disk_revision;
                        doc.reload(
                            TextUpdate {
                                text,
                                hash,
                                appended_lines: false,
                            },
                            window,
                            cx,
                        );
                        for b in &doc.services.buffers {
                            b.change(doc.input.read(cx).text().clone());
                        }
                    }
                    id
                } else {
                    let OpenedFile::Text {
                        codec,
                        text,
                        hash,
                        disk_revision,
                        remote_edit,
                        forced_text,
                    } = file
                    else {
                        return reply.error(tr_static!(
                            "extension-documents-open-extension-document-expected-a-text-file"
                        ));
                    };
                    let id = this.create_text_document(
                        codec,
                        path,
                        text,
                        hash,
                        disk_revision,
                        remote_edit,
                        false,
                        forced_text,
                        None,
                        window,
                        cx,
                    );
                    this.join_text(id, window, cx);
                    this.extension_documents.hidden.insert(id, Vec::new());
                    id
                };
                this.opened_for_extension(id, reply, cx);
            });
        })
        .detach();
    }

    pub(super) fn choose_document_destination(
        &mut self,
        id: u64,
        reply: Option<SaveReply>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let doc = &self.documents[&id];
        let directory = doc
            .path
            .local()
            .and_then(Path::parent)
            .map(Path::to_owned)
            .unwrap_or_else(|| self.cwd(self.active));
        let waiting = reply
            .as_ref()
            .map(|r| crate::extension_window::PathPrompt::new(r.peer().clone()));
        let picker = cx.prompt_for_new_path(
            &directory,
            doc.path.name_path().file_name().and_then(|s| s.to_str()),
        );
        cx.spawn_in(window, async move |this, cx| {
            let choice = picker.await;
            drop(waiting);
            if reply.as_ref().is_some_and(|r| !r.live()) {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                let path = match choice {
                    Ok(Ok(Some(path))) => path,
                    other => {
                        if let Ok(Err(error)) = other {
                            this.report_error(
                                tr_static!(
                                    "extension-documents-choose-document-destination-save-as"
                                ),
                                &error,
                                cx,
                            )
                        }
                        if let Some(reply) = reply {
                            reply.send(Value::Null)
                        }
                        return;
                    }
                };
                let target = Location::Local(path.canonicalize().unwrap_or(path));
                let occupied = this
                    .documents
                    .values()
                    .any(|d| d.id != id && !d.readonly && d.path == target);
                if occupied {
                    this.status = tr_static!("save-as-destination-already-open").into();
                }
                if occupied || this.documents.get(&id).is_none_or(|d| d.saving()) {
                    if let Some(reply) = reply {
                        reply.send(Value::Null)
                    }
                    return;
                }
                let doc = &this.documents[&id];
                let expected = (target == doc.path).then_some(doc.saved());
                this.save_to(id, target, expected, window, cx);
                if let Some(reply) = reply {
                    this.await_extension_save(id, reply)
                }
            });
        })
        .detach();
    }

    pub(super) fn await_extension_save(&mut self, id: u64, reply: SaveReply) {
        if self.documents.get(&id).is_some_and(|d| d.saving()) {
            let waiting = crate::extension_window::PathPrompt::new(reply.peer().clone());
            self.extension_documents.saves.insert(id, (reply, waiting));
        } else {
            reply.send(Value::Null)
        }
    }

    fn awaiting_save_choice(&self, id: u64) -> bool {
        matches!(&self.modal, Some(Modal::ExternalChange{id:pending,..} | Modal::Prompt{kind:PromptKind::SaveAs(pending),..}) if *pending==id)
    }

    pub(super) fn finish_extension_save(&mut self, id: u64, saved: bool, cx: &App) {
        if self.awaiting_save_choice(id) {
            return;
        }
        if let Some((reply, _waiting)) = self.extension_documents.saves.remove(&id) {
            reply.send(
                self.documents
                    .get(&id)
                    .filter(|_| saved)
                    .map_or(Value::Null, |doc| doc.extension_snapshot(cx)),
            );
        }
    }

    pub(super) fn poll_extension_documents(&mut self, cx: &App) {
        if let Some(id) = self
            .extension_documents
            .saves
            .keys()
            .copied()
            .find(|id| self.documents.get(id).is_none_or(|doc| !doc.saving()))
        {
            self.finish_extension_save(id, false, cx);
        }
        let hidden = &mut self.extension_documents.hidden;
        let count = hidden.len();
        hidden.retain(|_, owners| {
            owners.retain(|(p, _)| p.strong_count() > 0);
            !owners.is_empty()
        });
        if hidden.len() != count {
            self.release_unused_documents(cx)
        }
    }
}

#[derive(Default)]
struct Published {
    providers: Vec<lsp::command::Registration>,
    environment: Value,
    registry_sent: bool,
    project: Option<PathBuf>,
    window: Option<(bool, bool, u8, String)>,
    layout: Value,
    revisions: HashMap<u64, String>,
}

impl DotDir {
    pub(super) fn retiring_registry(&mut self) {
        let mut peers = Vec::new();
        for (peer, catalog) in self.command_router.editor_peers() {
            if let Some(endpoint) = peer.upgrade() {
                let entries = self
                    .config_catalog
                    .registry
                    .iter()
                    .filter(|(restricted, _)| catalog.allows_extension(*restricted))
                    .map(|(_, entry)| entry)
                    .collect::<Vec<_>>();
                (endpoint.0)(json!({"kind":"registry","entries":entries,"retiring":true}));
                peers.push(peer.clone());
            }
        }
        self.vscode_host.finish_transitions(&peers);
    }
    pub(super) fn trust_transition(&mut self, next: &Settings, revoked: bool) {
        for (_, last) in &mut self.extension_documents.published {
            last.project = None
        }
        self.extension_documents.folders.retain(|root, folders| {
            !next.trusts(root) || folders.iter().all(|f| next.trusts(&f.path))
        });
        if revoked {
            return;
        }
        let mut retiring = Vec::new();
        for (peer, catalog) in self.command_router.editor_peers() {
            if let Some(root) = catalog.project()
                && !self.settings.trusts(root)
                && next.trusts(root)
                && let Some(endpoint) = peer.upgrade()
            {
                (endpoint.0)(json!({"kind":"grantTrust","root":root}));
                retiring.push(peer.clone());
            }
        }
        self.vscode_host.finish_transitions(&retiring);
    }
    pub(super) fn publish_editors(&mut self, focused: bool, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self
            .extension_documents
            .next_publish
            .is_some_and(|next| now < next)
        {
            return;
        }
        self.extension_documents.next_publish = Some(now + Duration::from_millis(40));
        if focused && !self.extension_documents.focused {
            self.last_window_activity.set(now)
        }
        let previous = self
            .extension_documents
            .comparison
            .as_ref()
            .map(|p| (p.revision.clone(), p.pending.is_some()));
        self.refresh_comparison(cx);
        if previous
            != self
                .extension_documents
                .comparison
                .as_ref()
                .map(|p| (p.revision.clone(), p.pending.is_some()))
        {
            cx.notify()
        }
        self.extension_documents.focused = focused;
        let active = focused && self.last_window_activity.get().elapsed() < Duration::from_secs(60);
        let kind = match (self.palette.mode.is_dark(), self.palette.high_contrast) {
            (false, false) => 1,
            (true, false) => 2,
            (true, true) => 3,
            (false, true) => 4,
        };
        let theme = self
            .color_theme_name
            .as_deref()
            .unwrap_or(crate::theme::builtin(&self.settings.theme).label);
        let folders = &self.extension_documents.folders;
        self.extension_documents.shown.retain(|id, peers| {
            peers.retain(|p| p.strong_count() > 0);
            self.documents.contains_key(id) && !peers.is_empty()
        });
        let visible_panes = [self.pane_visible(0), self.pane_visible(1)];
        let cache = &mut self.extension_documents.published;
        cache.retain(|(peer, _)| peer.strong_count() > 0);
        for (peer, catalog) in self.command_router.editor_peers() {
            let Some(endpoint) = peer.upgrade() else {
                continue;
            };
            endpoint.3.expire();
            let index = cache
                .iter()
                .position(|(p, _)| p.ptr_eq(peer))
                .unwrap_or_else(|| {
                    cache.push((peer.clone(), Published::default()));
                    cache.len() - 1
                });
            let last = &mut cache[index].1;
            let config = &self.settings.vscode.configuration;
            let environment = json!({"dotdir.shell":config.get("dotdir.shell"),"dotdir.extensionLogLevel":config.get("dotdir.extensionLogLevel")});
            if environment != last.environment {
                (endpoint.0)(json!({"kind":"environment","values":environment}));
                last.environment = environment;
            }
            if !last.registry_sent {
                let entries = self
                    .config_catalog
                    .registry
                    .iter()
                    .filter(|(restricted, _)| catalog.allows_extension(*restricted))
                    .map(|(_, entry)| entry)
                    .collect::<Vec<_>>();
                (endpoint.0)(json!({"kind":"registry","entries":entries}));
                last.registry_sent = true;
            }
            if last.project.as_deref() != catalog.project() {
                last.project = catalog.project().map(Path::to_owned);
                if let Some(root) = catalog.project() {
                    let event = json!({"kind":"folders","root":root,"folders":folders.get(root),"grants":self.settings.trusted_folders});
                    (endpoint.0)(event);
                }
            }
            if !last.window.as_ref().is_some_and(|(f, a, k, t)| {
                (*f, *a, *k, t.as_str()) == (focused, active, kind, theme)
            }) {
                last.window = Some((focused, active, kind, theme.to_owned()));
                (endpoint.0)(
                    json!({"kind":"windowState","focused":focused,"active":active,"themeKind":kind,"theme":theme}),
                );
            }
            let mut visible = HashMap::new();
            let mut panes = Vec::new();
            for (p, pane) in self.panes.iter().enumerate() {
                let mut items = Vec::new();
                for (index, tab) in pane.tabs.iter().enumerate() {
                    let active = index == pane.active && visible_panes[p];
                    let label = match &tab.content {
                        TabContent::Welcome { .. } => tr_static!("pane-welcome-title").into(),
                        TabContent::Terminal { id, .. } => self.terminal_bridge.editor_title(*id),
                        TabContent::Webview(view) => view.panel.title.clone(),
                        TabContent::Custom(view) => view.path.label(),
                        TabContent::GitDiff(page) => page.title(),
                        TabContent::SourceControl(page) => page.title(),
                        TabContent::References(page) => page.title(),
                        TabContent::Settings(_) => {
                            tr_static!("extension-documents-publish-editors-settings").into()
                        }
                        _ => match &tab.content {
                            TabContent::Directory(d) => d.current().path.label(),
                            TabContent::Document(id) => self
                                .documents
                                .get(id)
                                .map(|d| d.path.label())
                                .unwrap_or_default(),
                            TabContent::Image { path, .. }
                            | TabContent::Hex { path, .. }
                            | TabContent::Media { path, .. } => path.label(),
                            _ => tr_static!("extension-documents-publish-editors-loading").into(),
                        },
                    };
                    let mut item = json!({"id":tab.id(),"active":active,"preview":tab.preview,"dirty":false,"label":label});
                    if let TabContent::Terminal { .. } = &tab.content {
                        item["terminal"] = json!(true);
                    }
                    if let TabContent::Webview(view) = &tab.content {
                        item["webviewType"] = json!(view.panel.view_type);
                    }
                    if let TabContent::Custom(view) = &tab.content
                        && let Some(uri) =
                            view.path.local().and_then(|p| Url::from_file_path(p).ok())
                    {
                        item["uri"] = json!(uri.as_str());
                        item["viewType"] = json!(view.view_type);
                        item["dirty"] = json!(view.dirty);
                    }
                    if let TabContent::Document(id) = &tab.content
                        && let Some(doc) = self.documents.get(id)
                        && let Some(uri) = doc.extension_uri()
                    {
                        item["uri"] = json!(uri);
                        item["dirty"] = json!(doc.dirty());
                        // Tab metadata spans both panes. Only send buffers within
                        // the receiving host's workspace and trust boundary.
                        let trusted = doc.restricted_folder.is_none()
                            && (doc.untitled.is_some()
                                || doc.path.local().is_some_and(|path| {
                                    self.settings.trust_source(path).is_some()
                                }));
                        if active
                            && can_share_editor(
                                &self.extension_documents.shown,
                                *id,
                                peer,
                                catalog.sees_editor(&uri, doc.path.local(), trusted),
                            )
                        {
                            let state = doc.input.read(cx);
                            let revision = format!(
                                "{}:{}:{:?}",
                                doc.id,
                                state.document_revision(),
                                doc.editor_language()
                            );
                            if let Some(pair) = &self.extension_documents.comparison
                                && pair.ids[1] == *id
                            {
                                item["diff"] = pair.info.clone()
                            }
                            item["options"] = doc.option_snapshot();
                            item["revision"] = json!(revision);
                            item["offsets"] = json!(state.selection_offsets());
                            item["rows"] = json!(state.visible_row_range());
                            visible.insert(tab.id(), (doc, revision));
                        }
                    }
                    items.push(item);
                }
                panes.push(items);
            }
            let mut event = json!({"kind":"editors","active":self.active,"panes":panes});
            if event == last.layout {
                continue;
            }
            last.layout = event.clone();
            last.revisions.retain(|id, _| visible.contains_key(id));
            for pane in event["panes"].as_array_mut().unwrap() {
                for item in pane.as_array_mut().unwrap() {
                    let id = item["id"].as_u64().unwrap();
                    let Some((doc, revision)) = visible.get(&id) else {
                        continue;
                    };
                    let state = doc.input.read(cx);
                    let text = state.text();
                    item["selections"]=Value::Array(state.selection_offsets().into_iter().map(|(a,b)|json!({
                        "anchor":lsp::wire_position(text,a),"active":lsp::wire_position(text,b)
                    })).collect());
                    let rows = state
                        .visible_row_range()
                        .filter(|r| !r.is_empty())
                        .map(|r| {
                            let last = (r.end - 1).min(text.lines_len().saturating_sub(1));
                            lsp_types::Range::new(
                                lsp_types::Position::new(r.start.min(last) as u32, 0),
                                lsp::wire_position(text, text.line_end_offset(last)),
                            )
                        });
                    item["ranges"] = json!(rows.into_iter().collect::<Vec<_>>());
                    if last.revisions.get(&id) != Some(revision) {
                        item["snapshot"] = doc.extension_snapshot(cx);
                        last.revisions.insert(id, revision.clone());
                    }
                }
            }
            (endpoint.0)(event);
        }
        self.publish_quickjs_document_changes(cx);
        self.sync_command_providers(cx);
        if let Some(pair) = &mut self.extension_documents.comparison
            && pair.info["isStale"] == false
            && let Some(reply) = pair.waiting.take()
        {
            reply.send(Value::Null)
        }
    }

    /// QuickJS subscriptions see revision changes even for documents in
    /// background tabs. The event carries no text; a callback reads the
    /// snapshot when it needs the buffer.
    fn publish_quickjs_document_changes(&mut self, cx: &App) {
        let Some(host) = self.extension_host.clone() else {
            return;
        };
        let documents = &self.documents;
        let extensions = &self.extensions;
        let watches = &mut self.extension_documents.watches;
        watches.retain(|extension, entries| {
            if !extensions.iter().any(|e| e.manifest.id == *extension) {
                return false;
            }
            entries.retain(|_, watch| documents.contains_key(&watch.document));
            !entries.is_empty()
        });
        let mut events = Vec::new();
        for (extension, entries) in watches.iter_mut() {
            let mut changed = HashMap::<u64, Value>::new();
            for watch in entries.values_mut() {
                let Some(doc) = documents.get(&watch.document) else {
                    continue;
                };
                let state = doc.input.read(cx);
                let revision = format!("{}:{}", doc.id, state.document_revision());
                if watch.revision.as_deref() == Some(revision.as_str()) {
                    continue;
                }
                watch.revision = Some(revision.clone());
                if changed.contains_key(&doc.id) {
                    continue;
                }
                let Some(uri) = doc.extension_uri() else {
                    continue;
                };
                let text = state.text();
                let selection = state.selected_range();
                let (anchor, active) = if state.is_selection_reversed() {
                    (selection.end, selection.start)
                } else {
                    (selection.start, selection.end)
                };
                changed.insert(
                    doc.id,
                    json!({
                        "kind": "documentChanged",
                        "uri": uri,
                        "revision": revision,
                        "isDirty": doc.dirty(),
                        "selection": {
                            "anchor": lsp::wire_position(text, anchor),
                            "active": lsp::wire_position(text, active),
                        }
                    }),
                );
            }
            for event in changed.into_values() {
                events.push((extension.clone(), event));
            }
        }
        for (extension, event) in events {
            host.notify(extension, event);
        }
    }
}

#[derive(Default)]
pub(super) struct Options {
    size: Option<usize>,
    spaces: Option<bool>,
    pub(super) lines: Option<bool>,
    pub(super) indent: gpui_kit::base::input::TabSize,
    applied: Option<(usize, bool, bool, EntityId)>,
    pub(super) reveal: Option<(lsp_types::Range, u8)>,
}
impl DotDir {
    pub(super) fn sync_editor_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for pane in &self.panes {
            let Some(TabContent::Document(id)) = pane.tabs.get(pane.active).map(|t| &t.content)
            else {
                continue;
            };
            let Some(doc) = self.documents.get_mut(id) else {
                continue;
            };
            let settings = &self.settings.vscode;
            let root = doc
                .services
                .primary()
                .map(|b| b.workspace_root())
                .or_else(|| {
                    doc.path
                        .local()?
                        .ancestors()
                        .find(|p| settings.project_layers.contains_key(*p))
                });
            let value = |key| {
                self.config_catalog.runtime_value(
                    key,
                    settings,
                    root,
                    Some(doc.editor_language()),
                    root.is_some_and(|p| self.settings.trust_source(p).is_some()),
                )
            };
            let size = doc.editor_options.size.unwrap_or_else(|| {
                value("editor.tabSize")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(2)
                    .clamp(1, 32) as usize
            });
            let spaces = doc.editor_options.spaces.unwrap_or_else(|| {
                value("editor.insertSpaces")
                    .and_then(|v| v.as_bool())
                    .unwrap_or_else(|| {
                        !crate::wasm_grammars::find(doc.editor_language())
                            .is_some_and(|g| g.hard_tabs)
                    })
            });
            let lines = doc
                .editor_options
                .lines
                .unwrap_or_else(|| value("editor.lineNumbers") == Some(json!("on")));
            let key = (size, spaces, lines, doc.input.entity_id());
            if doc.editor_options.applied != Some(key) {
                doc.editor_options.applied = Some(key);
                doc.line_numbers = lines;
                let indent = gpui_kit::base::input::TabSize {
                    tab_size: size,
                    hard_tabs: !spaces,
                };
                doc.editor_options.indent = indent;
                for input in std::iter::once(&doc.input).chain(doc.inactive_editor()) {
                    input.update(cx, |s, cx| {
                        s.set_tab_size(indent, cx);
                        s.set_line_number(lines, window, cx)
                    });
                }
            }
            for buffer in &doc.services.buffers {
                buffer.indent.set(doc.editor_options.indent);
            }
            if let Some((range, alignment)) = doc.editor_options.reveal {
                let done = doc.input.update(cx, |s, cx| {
                    let (Some(a), Some(b)) = (
                        extension_adapter::offset_at(s.text(), range.start),
                        extension_adapter::offset_at(s.text(), range.end),
                    ) else {
                        return true;
                    };
                    s.reveal_offsets(a..b, alignment, cx)
                });
                if done {
                    doc.editor_options.reveal = None
                }
            }
        }
    }
}
struct Comparison {
    ids: [u64; 2],
    title: String,
    revision: String,
    info: Value,
    waiting: Option<Reply>,
    pending: Option<mpsc::Receiver<(String, Value)>>,
}
fn line_changes(a: &str, b: &str) -> Value {
    let a = a.replace("\r\n", "\n");
    let b = b.replace("\r\n", "\n");
    let a = a.split('\n').collect::<Vec<_>>();
    let b = b.split('\n').collect::<Vec<_>>();
    let diff = similar::TextDiff::configure()
        .timeout(Duration::from_secs(2))
        .diff_slices(&a, &b);
    let range = |r: std::ops::Range<usize>| json!({"startLineNumber":r.start+1,"endLineNumberExclusive":r.end+1});
    let changes = diff.ops().iter().filter_map(|op| {
        let kind = match op.tag() {
            similar::DiffTag::Equal => return None,
            similar::DiffTag::Insert => 1,
            similar::DiffTag::Delete => 2,
            similar::DiffTag::Replace => 3,
        };
        Some(json!({"kind":kind,"original":range(op.old_range()),"modified":range(op.new_range())}))
    });
    Value::Array(changes.collect())
}
impl DotDir {
    fn refresh_comparison(&mut self, cx: &App) {
        let Some(pair) = self.extension_documents.comparison.as_mut() else {
            return;
        };
        if !pair.ids.iter().enumerate().all(|(i,id)|matches!(self.panes[i].tabs.get(self.panes[i].active).map(|t|&t.content),Some(TabContent::Document(d)) if d==id)&&self.documents.contains_key(id)){
 if let Some(reply)=pair.waiting.take(){reply.error(tr_static!("extension-documents-refresh-comparison-comparison-closed"))}
 self.extension_documents.comparison=None;return
 }
        let [a, b] = pair.ids.map(|id| &self.documents[&id]);
        let [left, right] = [a, b].map(|doc| doc.input.read(cx));
        let revision = format!("{}:{}", left.document_revision(), right.document_revision());
        if revision != pair.revision {
            pair.revision = revision.clone();
            pair.info = json!({"original":a.extension_uri(),"modified":b.extension_uri(),"changes":[],"isStale":true});
        }
        if let Some(rx) = &pair.pending {
            match rx.try_recv() {
                Ok((version, changes)) => {
                    pair.pending = None;
                    if version == revision {
                        pair.info["changes"] = changes;
                        pair.info["isStale"] = json!(false)
                    }
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => pair.pending = None,
            }
        }
        if pair.info["isStale"] == true {
            let (tx, rx) = mpsc::channel();
            pair.pending = Some(rx);
            let a = left.text().clone();
            let b = right.text().clone();
            cx.background_executor()
                .spawn(async move {
                    let _ = tx.send((revision, line_changes(&a.to_string(), &b.to_string())));
                })
                .detach();
        }
    }
    pub(crate) fn comparison_bar(&self, id: u64, cx: &Context<Self>) -> Option<AnyElement> {
        let pair = self.extension_documents.comparison.as_ref()?;
        let side = pair.ids.iter().position(|d| *d == id)?;
        let changes = pair.info["changes"].as_array()?;
        let label = if pair.info["isStale"] == true {
            "Comparing…".into()
        } else {
            crate::tr!(
                "extension-documents-comparison-bar-changes",
                title = pair.title.to_string(),
                count = changes.len()
            )
        };
        let mut row = div()
            .id(("comparison", id))
            .flex()
            .gap_2()
            .items_center()
            .overflow_x_scroll()
            .flex_shrink_0()
            .child(label);
        for (i, change) in changes.iter().enumerate() {
            let range = &change[["original", "modified"][side]];
            let line = range["startLineNumber"].as_u64()? as u32;
            let mark = match change["kind"].as_u64()? {
                1 => "+",
                2 => "−",
                _ => "~",
            };
            row = row.child(self.button(
                SharedString::from(format!("change-{id}-{i}")),
                format!("{mark} {line}"),
                move |this, w, cx| {
                    this.reveal_source_position(id, lsp_types::Position::new(line - 1, 0), w, cx)
                },
                cx,
            ));
        }
        Some(row.into_any_element())
    }
}
#[cfg(test)]
#[::core::prelude::v1::test]
fn comparison_ranges() {
    assert_eq!(line_changes("a\r\nb", "a\nb"), json!([]));
    let v = line_changes("a\nb\nc\nd\ne", "new\na\nB\nc\ne");
    assert_eq!(v[0]["kind"], 1);
    assert_eq!(v[0]["original"]["endLineNumberExclusive"], 1);
    assert_eq!(v[1]["kind"], 3);
    assert_eq!(v[1]["modified"]["startLineNumber"], 3);
    assert_eq!(v[2]["kind"], 2);
    assert_eq!(v[2]["modified"]["startLineNumber"], 5);
}

impl DotDir {
    pub(super) fn register_editor_providers(
        &mut self,
        peer: Peer,
        mut docs: Vec<lsp::command::Registration>,
    ) {
        let Some(endpoint) = peer.upgrade() else {
            return;
        };
        if let Some((_, published)) = self
            .extension_documents
            .published
            .iter_mut()
            .find(|(p, _)| p.ptr_eq(&peer))
        {
            docs.retain(|d| endpoint.owns(&d.owner));
            published.providers = docs;
        }
    }

    // Only attach callbacks to documents that the existing workspace/trust
    // filter actually shared with this peer. A URI supplied by a host is not a grant.
    fn sync_command_providers(&mut self, cx: &mut Context<Self>) {
        let mut changed = Vec::new();
        for doc in self.documents.values_mut() {
            let id = doc.id;
            if !doc
                .services
                .buffers
                .iter()
                .any(|b| b.command_registration().is_some())
                && !self
                    .extension_documents
                    .published
                    .iter()
                    .any(|(_, p)| !p.providers.is_empty())
            {
                continue;
            }
            let uri = doc.extension_uri();
            let editor = doc.input.read(cx);
            let prefix = format!("{id}:");
            let revision = format!("{prefix}{}", editor.document_revision());
            let mut wanted = Vec::new();
            for (peer, published) in &self.extension_documents.published {
                if published.providers.is_empty()
                    || !published.revisions.values().any(|s| s.starts_with(&prefix))
                {
                    continue;
                }
                for registration in &published.providers {
                    if Some(&registration.uri) == uri.as_ref()
                        && registration.revision.starts_with(&prefix)
                    {
                        wanted.push((peer, registration));
                    }
                }
            }
            let mut rebind = false;
            doc.services.buffers.retain(|b| {
                let Some((peer, handle)) = b.command_registration() else {
                    return true;
                };
                if let Some(i) = wanted.iter().position(|(p, r)| {
                    p.ptr_eq(peer)
                        && r.handle == handle
                        && r.owner == b.extension_id()
                        && r.uri == b.uri()
                }) {
                    let (_, r) = wanted.remove(i);
                    b.sync_command(r, r.revision == revision);
                    true
                } else {
                    b.close();
                    rebind = true;
                    false
                }
            });
            for (peer, r) in wanted {
                if r.revision != revision {
                    continue;
                }
                let root = doc
                    .path
                    .local()
                    .and_then(Path::parent)
                    .unwrap_or_else(|| Path::new(""))
                    .to_owned();
                if let Ok(b) = self.language_servers.command_buffer(
                    peer.clone(),
                    r,
                    id,
                    root,
                    editor.text().clone(),
                    doc.editor_language(),
                ) {
                    doc.services.buffers.push(b);
                    rebind = true;
                }
            }
            if rebind {
                doc.refresh_editing(cx);
                changed.push(id)
            }
        }
        for id in changed {
            self.bind_language_services(id, cx);
            cx.notify()
        }
    }
}
