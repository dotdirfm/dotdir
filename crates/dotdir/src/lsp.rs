//! Language-server client and per-language session management.
//!
//! Ownership:
//! - `LanguageServers` selects a connection for a language/project partition
//!   and expires idle connections. The application owns the live editor buffer,
//!   unsaved text and undo history.
//! - `Connection` owns one language server's stdio transport, tracked
//!   documents, pending requests and idle-shutdown deadline. Responses are
//!   matched by request ID; late replies and released documents are ignored.
//!   `dotdir-lsp-client` provides the framing, JSON-RPC envelopes and generic
//!   pending-request table; this module supplies deadlines and pending state.
//! - `documents` constructs open/change/save/close notifications from the
//!   server's negotiated `textDocumentSync` options: full, incremental or no
//!   changes; open/close; and save with or without text. Buffer identity,
//!   trust and virtual-document mapping stay in the application.
//! - `Buffer` is the application-facing view of one document in a session: the
//!   text snapshot and revision sent to the server, provider capabilities,
//!   diagnostics and pending actions. The application feeds it changes and
//!   remains responsible for workspace trust and virtual-document mapping.
//! - Connections record whether they are standard servers or extension
//!   adapters. Adapter-only methods are rejected on standard connections.
//! - Closing the last buffer starts a cancelable shutdown deadline; reopening
//!   cancels it.
//!
//! Protocol, session and provider tests live in `tests.rs`; see #386.

#[cfg(test)]
mod astro;
mod bundled;
pub(crate) mod command;
pub(crate) mod command_files;
#[cfg(test)]
mod components;
mod documents;
mod external_projection;
mod market_projections;
mod native_edits;
mod projection;
use crate::{
    archive::Location,
    archive_typescript::{self, OpenFiles, Workspace},
    extension_logs::{ExtensionLogs, LogSource},
    filesystems::{Filesystems, vscode_fs::Endpoint},
    notifications::{MessageRequest, MessageRequests, Toast},
    vscode,
};
use anyhow::{Context as _, Result, anyhow, bail, ensure};
pub(crate) use bundled::Registration;
use gpui_kit::{
    App, Entity, SharedString, Task, Window,
    base::input::DiagnosticSet,
    component::input::{
        CodeActionProvider, CompletionProvider, DefinitionProvider, EditorState, Rope, RopeExt,
    },
};
use lsp_types::{
    CodeAction, CompletionContext, CompletionResponse, CompletionTextEdit, Diagnostic,
    GotoDefinitionResponse, Hover, LocationLink, Position, Range,
};
use serde_json::{Value, json};
use std::{
    cell::{Cell, Ref, RefCell},
    collections::{HashMap, HashSet},
    io::{BufReader, BufWriter},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    rc::Rc,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use url::Url;

const SESSION_IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const DEBOUNCE: Duration = Duration::from_millis(250);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const ACTIVATION_TIMEOUT: Duration = Duration::from_secs(30);

use bundled::StandardProviders;
use documents::DocumentSync;
pub use dotdir_extension_api::services::language::{EditorProviders, SemanticMode};
fn semantic_capabilities() -> Value {
    json!({
        "requests":{"range":true,"full":true},
        "formats":["relative"],
        "tokenTypes":["namespace","type","class","enum","interface","struct","typeParameter",
            "parameter","variable","property","enumMember","event","function","method","macro",
            "keyword","modifier","comment","string","number","regexp","operator","decorator","label"],
        "tokenModifiers":["declaration","definition","readonly","static","deprecated","abstract",
            "async","modification","documentation","defaultLibrary","local"],
        "multilineTokenSupport":false,
        "overlappingTokenSupport":false
    })
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VirtualDocument {
    pub uri: String,
    pub name: String,
    pub text: String,
    pub column: i32,
    pub preview: bool,
    pub preserve_focus: bool,
    pub selection: Option<Range>,
    view: u64,
    source: String,
}

/// The host only re-reads a provider while at least one native tab uses its view.
pub struct VirtualSubscription {
    pub session: u64,
    pub view: u64,
    outgoing: mpsc::Sender<Value>,
}

impl Drop for VirtualSubscription {
    fn drop(&mut self) {
        let _ = self.outgoing.send(
            json!({"jsonrpc":"2.0", "method":"dotdir/closeVirtualDocument",
            "params":{"view":self.view}}),
        );
    }
}

pub enum WorkspaceEditOrigin {
    Command { document: u64, revision: i32 },
    FileRename,
}

pub enum Notice {
    Window(
        crate::extension_window::Peer,
        crate::extension_window::Event,
    ),
    Notification(Toast),
    Progress(crate::extension_progress::Task),
    Filesystem {
        endpoint: Arc<Endpoint>,
        message: Value,
    },
    ShowVirtualDocument {
        source: u64,
        document: VirtualDocument,
        subscription: VirtualSubscription,
        respond: Box<dyn FnOnce(Option<usize>) + Send>,
    },
    VirtualDocumentChanged {
        session: u64,
        view: u64,
        text: String,
    },
    CommandsChanged,
    PerformCodeAction {
        session: u64,
        document: u64,
        action: CodeAction,
    },
    UserConfiguration {
        session: u64,
        update: crate::project_settings::Update,
        respond: Box<dyn FnOnce(Value) + Send>,
    },
    WorkspaceEdit {
        session: u64,
        origin: WorkspaceEditOrigin,
        files: Vec<vscode::WorkspaceChange>,
        respond: Box<dyn FnOnce(Value) + Send>,
    },
    EditorEdit {
        document: u64,
        session: u64,
        revision: i32,
        edits: Vec<vscode::Edit>,
        respond: Box<dyn FnOnce(bool) + Send>,
    },
    EditorProviders {
        session: u64,
        document: u64,
        providers: EditorProviders,
    },
    Prompt(crate::prompts::Update),
    Ready {
        session: u64,
        document: u64,
    },
    Diagnostics {
        session: u64,
        document: u64,
        revision: i32,
        items: Vec<Diagnostic>,
    },
    Failed {
        session: u64,
        error: String,
    },
}

type Notify = Arc<dyn Fn(Notice) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Project {
    pub(crate) trusted: bool,
    pub(crate) root: PathBuf,
    detached: Option<PathBuf>,
}

pub(crate) struct WorkspaceMarkers(HashMap<String, Vec<String>>);

impl WorkspaceMarkers {
    pub fn bundled() -> Self {
        let mut markers = Self(HashMap::new());
        let manifest =
            include_str!("../../../extensions/embedded/javascript-workspace/extension.yaml");
        markers
            .register(
                dotdir_extension_api::manifest_str(manifest).expect("bundled workspace manifest"),
            )
            .expect("valid bundled workspace markers");
        markers
    }

    pub fn register(&mut self, manifest: Value) -> Result<()> {
        #[derive(serde::Deserialize)]
        struct Rule {
            languages: Vec<String>,
            files: Vec<String>,
        }
        #[derive(serde::Deserialize)]
        struct Manifest {
            api_version: u32,
            #[serde(rename = "workspaceRootMarkers")]
            workspace_root_markers: Vec<Rule>,
        }
        let manifest: Manifest = serde_json::from_value(crate::bundled::service_data(manifest)?)?;
        ensure!(
            manifest.api_version == dotdir_extension_host::API_VERSION,
            "Unsupported extension API version"
        );
        for rule in &manifest.workspace_root_markers {
            ensure!(
                !rule.languages.is_empty() && rule.languages.iter().all(|s| !s.is_empty()),
                "Expected language IDs for workspace markers"
            );
            ensure!(
                !rule.files.is_empty()
                    && rule.files.iter().all(|name| {
                        Path::new(name).file_name() == Some(name.as_ref())
                            && !name.contains(['/', '\\', ':', '\0'])
                    }),
                "Workspace markers must be literal file names"
            );
        }
        for rule in manifest.workspace_root_markers {
            for language in rule.languages {
                let files = self.0.entry(language).or_default();
                for name in &rule.files {
                    if !files.contains(name) {
                        files.push(name.clone());
                    }
                }
            }
        }
        Ok(())
    }

    fn files(&self, language: &str) -> &[String] {
        self.0.get(language).map(Vec::as_slice).unwrap_or_default()
    }
}

impl Project {
    fn contains(&self, path: &Path) -> bool {
        self.detached.is_none()
            && path.starts_with(&self.root)
            && crate::activation::repository(path.parent().unwrap_or(path))
                .is_none_or(|repo| self.root.starts_with(repo))
    }

    fn for_extension(
        path: &Path,
        extension: &vscode::Extension,
        contributed: &[String],
    ) -> Option<Self> {
        Self::discover(path, Some(extension), contributed)
    }

    fn marked_root(
        path: &Path,
        extension: Option<&vscode::Extension>,
        contributed: &[String],
    ) -> Option<PathBuf> {
        let parent = path.parent()?;
        let requires_marker = extension.is_some_and(|ext| !ext.markers.is_empty());
        let owner = extension.and_then(|ext| ext.markers.owner(parent));
        owner
            .as_deref()
            .or_else(|| {
                parent.ancestors().find(|dir| {
                    contributed.iter().any(|name| dir.join(name).is_file())
                        || (!requires_marker && dir.join(".git").exists())
                })
            })
            .or_else(|| {
                (!requires_marker)
                    .then(|| crate::activation::settings_workspace(parent))
                    .flatten()
            })
            .map(Path::to_owned)
    }

    fn discover(
        path: &Path,
        extension: Option<&vscode::Extension>,
        contributed: &[String],
    ) -> Option<Self> {
        let parent = path.parent()?;
        let requires_marker = extension.is_some_and(|ext| !ext.markers.is_empty());
        let marked = Self::marked_root(path, extension, contributed);
        let workspace = marked
            .as_deref()
            .or_else(|| (!requires_marker).then_some(parent));
        Some(Self {
            trusted: false,
            root: workspace.unwrap_or(parent).into(),
            detached: workspace.is_none().then(|| path.into()),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Protocol {
    Standard,
    ExtensionHost,
}

pub(crate) struct Launch {
    pub protocol: Protocol,
    pub name: String,
    pub script: Option<Box<dyn FnOnce() -> Result<tempfile::TempPath> + Send>>,
    pub command: Box<dyn FnOnce() -> Result<Command> + Send>,
    pub options: Value,
}

pub struct LanguageServers {
    pub(crate) projections: HashMap<String, Arc<dyn dotdir_core::projection::Provider>>,
    config: PathBuf,
    logs: ExtensionLogs,
    pub(crate) workspace_markers: WorkspaceMarkers,
    sessions: HashMap<(String, Project), Rc<Connection>>,
    active_workspaces: HashMap<String, Project>,
    virtual_sessions: HashMap<Location, Rc<Connection>>,
    virtual_files: OpenFiles,
    next_session: u64,
    notify: Notify,
}

impl LanguageServers {
    pub fn projected(&self, path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| self.projections.contains_key(e))
    }

    pub fn new(
        config: PathBuf,
        logs: ExtensionLogs,
        notify: impl Fn(Notice) + Send + Sync + 'static,
    ) -> Self {
        Self {
            config,
            logs,
            projections: HashMap::new(),
            workspace_markers: WorkspaceMarkers::bundled(),
            sessions: HashMap::new(),
            active_workspaces: HashMap::new(),
            virtual_sessions: HashMap::new(),
            virtual_files: OpenFiles::default(),
            next_session: 0,
            notify: Arc::new(notify),
        }
    }

    #[cfg(test)]
    pub fn collect_rename_listeners(
        &self,
        source: &Path,
        destination: &Path,
        listeners: &mut RenameListeners,
    ) {
        self.collect_file_listeners(source, destination, None, listeners)
    }
    pub fn collect_file_listeners(
        &self,
        source: &Path,
        destination: &Path,
        kind: Option<FileChange>,
        listeners: &mut RenameListeners,
    ) {
        for connection in self.sessions.values() {
            if connection.running.load(Ordering::Relaxed)
                && {
                    let state = connection.commands.read().unwrap();
                    match kind {
                        None => state.listens_for_rename,
                        Some(FileChange::Create) => state.creates,
                        Some(FileChange::Delete) => state.deletes,
                    }
                }
                && (source.starts_with(&connection.root)
                    || destination.starts_with(&connection.root))
            {
                let key = (connection.extension.clone(), connection.root.clone());
                let selected = listeners.0.entry(key).or_insert_with(|| connection.clone());
                if connection.documents.get() > selected.documents.get() {
                    *selected = connection.clone();
                }
            }
        }
    }

    pub fn validate_rename_edits(
        &self,
        session: u64,
        files: &[vscode::WorkspaceChange],
    ) -> Result<()> {
        let connection = self
            .sessions
            .values()
            .find(|c| c.id == session && c.running.load(Ordering::Relaxed))
            .context("The originating extension session has closed")?;
        for file in files {
            let vscode::WorkspaceChange::Text(file) = file else {
                bail!("Import updates require text edits");
            };
            let path = uri_to_path(&file.uri)
                .context("Import updates require local files")?
                .canonicalize()?;
            ensure!(
                path.starts_with(&connection.root),
                "Import update outside the workspace: {}",
                path.display()
            );
        }
        Ok(())
    }

    pub fn expire_idle(&mut self, now: Instant) {
        self.sessions.retain(|(id, project), connection| {
            if self.active_workspaces.get(id) == Some(project) {
                connection.running.load(Ordering::Relaxed)
            } else {
                connection.retain_until_idle(now)
            }
        });
        self.virtual_sessions
            .retain(|_, connection| connection.retain_until_idle(now));
    }

    pub fn retire_unused(&mut self, session: u64) {
        self.sessions.retain(|(id, project), connection| {
            if connection.id != session
                || connection.documents.get() != 0
                || self.active_workspaces.get(id) == Some(project)
            {
                return true;
            }
            connection.stop();
            false
        });
    }

    pub fn has_language_documents(&self) -> bool {
        self.sessions
            .values()
            .chain(self.virtual_sessions.values())
            .any(|c| c.documents.get() > 0 && c.running.load(Ordering::Relaxed))
    }
    pub fn forget_extension_sessions(&mut self) {
        // Pending editor requests can outlive a session reset, including trust revocation.
        for connection in self.sessions.values().chain(self.virtual_sessions.values()) {
            connection.stop();
        }
        self.active_workspaces.clear();
        self.sessions.clear();
        self.virtual_sessions.clear();
    }

    pub fn virtual_text(&mut self, path: &Location, text: Option<Rope>) {
        let Some(root) = archive_typescript::root(path) else {
            return;
        };
        let mut files = self.virtual_files.write().unwrap();
        let changed = match text {
            Some(text) => {
                files.insert(path.clone(), text);
                true
            }
            None => files.remove(path).is_some(),
        };
        drop(files);
        if changed
            && let Some(connection) = self.virtual_sessions.get(&root)
            && let Some(file) = connection
                .virtual_workspace
                .as_ref()
                .and_then(|workspace| workspace.file_path(path))
        {
            if let Location::Provider(p) = path
                && let Some(remote) = connection
                    .virtual_workspace
                    .as_ref()
                    .and_then(|w| w.remote.as_ref())
                && !self.virtual_files.read().unwrap().contains_key(path)
            {
                remote.invalidate(p.clone());
            }
            let _ = connection.send(Event::VirtualChanged(file));
        }
    }

    pub fn attach_virtual(
        &mut self,
        id: u64,
        path: &Location,
        text: Rope,
        extension: Option<&vscode::Extension>,
        executable: &Path,
        language: &str,
        settings: &vscode::Settings,
        filesystems: Filesystems,
    ) -> Result<Rc<Buffer>> {
        let root = archive_typescript::root(path).context("Expected a virtual workspace")?;
        self.expire_idle(Instant::now());
        self.virtual_files
            .write()
            .unwrap()
            .insert(path.clone(), text.clone());
        let wanted = extension.map_or(crate::typescript::ID, |e| e.id.as_str());
        let connection = if let Some(active) = self
            .virtual_sessions
            .get(&root)
            .filter(|c| c.extension == wanted)
            .cloned()
        {
            active
        } else {
            self.next_session += 1;
            let workspace = Arc::new(Workspace::new(
                root.clone(),
                &self.config,
                self.next_session,
                filesystems,
                self.virtual_files.clone(),
            )?);
            let project = Project {
                trusted: false,
                root: workspace.root.clone(),
                detached: None,
            };
            let (provider, launch) = match extension {
                Some(ext) => (ext.id.clone(), archive_typescript::launch(ext, settings)),
                None => (
                    crate::typescript::ID.into(),
                    crate::typescript::launch_at(
                        executable.to_owned(),
                        Some(workspace.root.clone()),
                    ),
                ),
            };
            let connection = Connection::start(
                self.next_session,
                provider,
                launch,
                project,
                Some(workspace),
                self.logs.clone(),
                self.notify.clone(),
            );
            self.virtual_sessions.insert(root, connection.clone());
            connection
        };
        let file = connection
            .virtual_workspace
            .as_ref()
            .and_then(|workspace| workspace.file_path(path))
            .and_then(|path| file_uri(&path))
            .context("Invalid virtual document URI")?;
        Buffer::open(id, file, text, language, connection)
    }

    pub(crate) fn attach_json(
        &mut self,
        id: u64,
        path: &Path,
        text: Rope,
        language: &str,
        root: &Path,
        trusted: bool,
        catalog: &crate::configuration::Catalog,
    ) -> Option<Rc<Buffer>> {
        let project = Project {
            root: root.into(),
            trusted,
            detached: None,
        };
        let profile_path = self.config.join("settings.json");
        let profile = path == profile_path
            || (path.file_name() == profile_path.file_name()
                && profile_path.canonicalize().is_ok_and(|p| p == path));
        let provider = catalog.json.provider.as_ref()?;
        self.attach_bundled(
            Registration {
                id: &provider.service.id,
                restricted_mode: provider.restricted,
            },
            profile.then_some("dotdir.profile-json"),
            project,
            id,
            path,
            text,
            language,
            || crate::json_language::launch(provider, catalog, trusted, profile),
        )
    }

    pub(crate) fn attach_companions(
        &mut self,
        services: &mut Services,
        id: u64,
        path: &Path,
        text: &Rope,
        requested: Option<&str>,
        extensions: &[vscode::Extension],
        settings: &vscode::Settings,
        trusted: impl Fn(&Path) -> bool,
    ) {
        for ext in extensions {
            if self.projected(path)
                && ext
                    .language_match(path)
                    .is_some_and(|(score, _)| score >= 2)
            {
                continue;
            }
            if !settings.enabled(&ext.id) || services.extension(&ext.id).is_some() {
                continue;
            }
            let Some(language) = (match requested {
                Some(id) => ext
                    .match_id(id)
                    .filter(|(score, _)| *score < 2 || crate::typescript::by_id(id).is_none())
                    .map(|(_, id)| id),
                None => ext.companion_language(path),
            }) else {
                continue;
            };
            let Some(mut project) = self.project_for(path, ext, language) else {
                continue;
            };
            project.trusted = trusted(&project.root);
            if !ext.available(project.trusted) {
                continue;
            }
            if let Some(buffer) =
                self.attach_project(project, id, path, text.clone(), language, ext, settings)
            {
                services.buffers.push(buffer);
            }
        }
    }

    pub(crate) fn typescript_project(&self, path: &Path, language: &str) -> Option<Project> {
        Project::discover(path, None, self.workspace_markers.files(language))
    }

    pub(crate) fn attach_typescript(
        &mut self,
        project: Project,
        id: u64,
        path: &Path,
        text: Rope,
        language: &str,
        executable: PathBuf,
    ) -> Option<Rc<Buffer>> {
        self.attach_bundled(
            crate::typescript::PROVIDER,
            None,
            project,
            id,
            path,
            text,
            language,
            || crate::typescript::launch(executable),
        )
    }

    pub(crate) fn marked_root(
        &self,
        path: &Path,
        extension: Option<&vscode::Extension>,
        language: &str,
    ) -> Option<PathBuf> {
        Project::marked_root(path, extension, self.workspace_markers.files(language))
    }

    pub(crate) fn project_for(
        &self,
        path: &Path,
        extension: &vscode::Extension,
        language: &str,
    ) -> Option<Project> {
        let project =
            Project::for_extension(path, extension, self.workspace_markers.files(language))?;
        Some(
            self.active_workspaces
                .get(&extension.id)
                .filter(|workspace| project.detached.is_some() && workspace.contains(path))
                .cloned()
                .unwrap_or(project),
        )
    }

    #[cfg(test)]
    pub fn attach_extension(
        &mut self,
        id: u64,
        path: &Path,
        text: Rope,
        language: &str,
        extension: &vscode::Extension,
        settings: &vscode::Settings,
    ) -> Option<Rc<Buffer>> {
        let mut project = self.project_for(path, extension, language)?;
        project.trusted = true;
        self.attach_project(project, id, path, text, language, extension, settings)
    }

    pub(crate) fn attach_project(
        &mut self,
        project: Project,
        id: u64,
        path: &Path,
        text: Rope,
        language: &str,
        extension: &vscode::Extension,
        settings: &vscode::Settings,
    ) -> Option<Rc<Buffer>> {
        if !extension.available(project.trusted) {
            return None;
        }
        let uri = file_uri(path)?;
        let connection = self.extension_connection(extension, project, settings);
        Buffer::open(id, uri, text, language, connection).ok()
    }

    pub fn leave_workspace(&mut self) {
        for (id, project) in self.active_workspaces.drain() {
            if let Some(connection) = self.sessions.get(&(id, project))
                && connection.documents.get() == 0
            {
                connection
                    .idle_until
                    .set(Some(Instant::now() + SESSION_IDLE_TIMEOUT));
            }
        }
    }

    pub fn restore_panel(
        &mut self,
        extension: &vscode::Extension,
        root: PathBuf,
        trusted: bool,
        settings: &vscode::Settings,
        data: Value,
    ) -> Result<()> {
        let project = Project {
            trusted,
            root,
            detached: None,
        };
        let connection = self.extension_connection(extension, project.clone(), settings);
        self.active_workspaces.insert(extension.id.clone(), project);
        connection.send(Event::RestorePanel(data))
    }
    pub fn uri_callback(
        &mut self,
        extension: &vscode::Extension,
        root: PathBuf,
        trusted: bool,
        settings: &vscode::Settings,
        uri: String,
    ) -> Result<()> {
        let project = Project {
            trusted,
            root,
            detached: None,
        };
        let connection = self.extension_connection(extension, project.clone(), settings);
        self.active_workspaces.insert(extension.id.clone(), project);
        connection.send(Event::UriCallback(
            json!({"extension":extension.id,"uri":uri}),
        ))
    }
    pub fn activate_extension(
        &mut self,
        extension: &vscode::Extension,
        root: PathBuf,
        trusted: bool,
        settings: &vscode::Settings,
    ) -> Vec<u64> {
        if !extension.available(trusted) {
            return Vec::new();
        }
        let project = Project {
            trusted,
            root,
            detached: None,
        };
        let connection = self.extension_connection(extension, project.clone(), settings);
        // A document can open before a downward glob search finds its workspace.
        let detached = self
            .sessions
            .iter()
            .filter_map(|((id, old), conn)| {
                (id == &extension.id
                    && conn.documents.get() > 0
                    && old.detached.as_ref().is_some_and(|p| project.contains(p)))
                .then_some(conn.id)
            })
            .collect();
        self.active_workspaces.insert(extension.id.clone(), project);
        let _ = connection.send(Event::Activate);
        detached
    }

    pub fn configuration_roots(&self) -> impl Iterator<Item = &PathBuf> {
        self.sessions
            .iter()
            .filter(|((_, p), conn)| p.detached.is_none() && conn.virtual_workspace.is_none())
            .map(|((_, p), _)| &p.root)
    }

    pub fn configure_typescript(
        &self,
        catalog: &crate::configuration::Catalog,
        settings: &vscode::Settings,
    ) {
        for ((id, project), connection) in &self.sessions {
            if (id == crate::typescript::ID || id == "dotdir.projected-typescript")
                && project.trusted
            {
                let _ = connection.send(Event::StandardConfiguration(
                    crate::typescript::preferences(catalog, settings, &project.root),
                ));
            }
        }
    }

    pub fn disconnect_remote(&mut self) {
        self.virtual_sessions.retain(|root, c| {
            if matches!(root, Location::Provider(_)) {
                c.stop();
                false
            } else {
                true
            }
        });
        self.virtual_files
            .write()
            .unwrap()
            .retain(|p, _| !matches!(p, Location::Provider(_)));
    }
    pub fn restart_session(&mut self, id: u64) {
        for connection in self.sessions.values().chain(self.virtual_sessions.values()) {
            if connection.id == id {
                connection.stop();
            }
        }
        self.virtual_sessions.retain(|_, c| c.id != id);
        self.sessions.retain(|_, c| c.id != id);
    }

    pub fn extension_session_trust(&self, session: u64) -> Option<bool> {
        self.sessions.iter().find_map(|((_, project), conn)| {
            (conn.id == session && conn.protocol == Protocol::ExtensionHost)
                .then_some(project.trusted)
        })
    }

    pub fn user_configuration_changed(&self, values: &crate::configuration::Values) {
        for conn in self
            .sessions
            .values()
            .filter(|c| c.protocol == Protocol::ExtensionHost)
        {
            let _ = conn.send(Event::UserConfiguration(json!(values)));
        }
    }

    pub fn configuration_changed(&self, root: &Path, values: &crate::configuration::Values) {
        for ((_, p), conn) in &self.sessions {
            if p.detached.is_none() && conn.virtual_workspace.is_none() && p.root == root {
                let _ = conn.send(Event::WorkspaceConfiguration(json!(values)));
            }
        }
    }

    fn extension_connection(
        &mut self,
        extension: &vscode::Extension,
        project: Project,
        settings: &vscode::Settings,
    ) -> Rc<Connection> {
        let key = (extension.id.clone(), project);
        self.expire_idle(Instant::now());
        // A dead process cannot serve new buffers; launch a fresh session
        // instead of routing requests into a closed transport.
        let active = self.sessions.get(&key).cloned().filter(|c| c.running());
        if let Some(active) = active {
            active
        } else {
            let mut launch = extension.language_launch(settings, &self.config, key.1.trusted);
            launch.options["isTrusted"] = json!(key.1.trusted);
            let root = &key.1.root;
            if key.1.detached.is_none() {
                launch.options["workspaceOverrides"] = json!(settings.initial_layer(root));
                launch.options["workspaceFallback"] = json!(settings.workspaces.get(root));
            }
            launch.options["excludedWorkspaceKeys"] =
                json!(extension.catalog.excluded_workspace_keys(key.1.trusted));
            self.next_session += 1;
            let connection = Connection::start(
                self.next_session,
                key.0.clone(),
                launch,
                key.1.clone(),
                None,
                self.logs.clone(),
                self.notify.clone(),
            );
            self.sessions.insert(key, connection.clone());
            connection
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileChange {
    Create,
    Delete,
}
pub enum MovePreparation {
    Listening,
    Edits(PreparedRename),
}

pub struct PreparedRename {
    root: PathBuf,
    files: Vec<vscode::WorkspaceTextEdit>,
}

impl PreparedRename {
    /// Resolve edits to the moved entry (or its children) at their committed paths.
    pub fn into_files(self, old: &Path, new: &Path) -> Result<Vec<vscode::WorkspaceTextEdit>> {
        let mut files = self.files;
        for file in &mut files {
            let path = uri_to_path(&file.uri).context("Import updates require local files")?;
            ensure!(
                path.starts_with(&self.root),
                "Import update outside the workspace: {}",
                path.display()
            );
            let target = match path.strip_prefix(old) {
                Ok(relative) if relative.as_os_str().is_empty() => new.to_owned(),
                Ok(relative) => new.join(relative),
                Err(_) => path,
            }
            .canonicalize()?;
            ensure!(
                target.starts_with(&self.root),
                "Import update outside the workspace: {}",
                target.display()
            );
            file.uri = file_uri(&target)
                .context("Invalid import update path")?
                .parse()?;
        }
        Ok(files)
    }
}

struct RenameReply {
    ready: mpsc::Sender<MovePreparation>,
    root: PathBuf,
}

#[derive(Default)]
pub struct RenameListeners(
    HashMap<(String, PathBuf), Rc<Connection>>,
    command_files::Participants,
);

impl RenameListeners {
    pub fn prepare(self, source: &Path, destination: &Path, ready: mpsc::Sender<MovePreparation>) {
        let (Some(old_uri), Some(new_uri)) = (file_uri(source), file_uri(destination)) else {
            return;
        };
        let files = json!([{"oldUri":old_uri, "newUri":new_uri}]);
        self.prepare_files(files, "dotdir/prepareRename", ready)
    }
    pub fn prepare_change(
        self,
        path: &Path,
        kind: FileChange,
        ready: mpsc::Sender<MovePreparation>,
    ) {
        if let Some(uri) = file_uri(path) {
            self.prepare_files(
                json!([uri]),
                match kind {
                    FileChange::Create => "dotdir/prepareCreate",
                    FileChange::Delete => "dotdir/prepareDelete",
                },
                ready,
            )
        }
    }
    pub fn committed(self, path: &Path, kind: FileChange) {
        if let Some(uri) = file_uri(path) {
            self.dispatch(
                match kind {
                    FileChange::Create => "dotdir/didCreate",
                    FileChange::Delete => "dotdir/didDelete",
                },
                &json!([uri]),
                None,
            );
            for c in self.0.into_values() {
                let _ = c.send(Event::Committed(kind, uri.clone()));
            }
        }
    }
    fn prepare_files(
        self,
        files: Value,
        method: &'static str,
        ready: mpsc::Sender<MovePreparation>,
    ) {
        // Signal interest, then retain a sender until each host has synchronized.
        if !self.0.is_empty() || !self.1.is_empty() {
            let _ = ready.send(MovePreparation::Listening);
        }
        self.dispatch(method, &files, Some(&ready));
        for connection in self.0.into_values() {
            let reply = RenameReply {
                ready: ready.clone(),
                root: connection.root.clone(),
            };
            let _ = connection.send(Event::PrepareRename {
                method,
                files: files.clone(),
                reply,
            });
        }
    }

    pub fn notify(self, source: &Path, destination: &Path) {
        if let (Some(old_uri), Some(new_uri)) = (file_uri(source), file_uri(destination)) {
            self.dispatch(
                "dotdir/didRenameFiles",
                &json!([{"oldUri":old_uri,"newUri":new_uri}]),
                None,
            );
            for connection in self.0.into_values() {
                let _ = connection.send(Event::FilesRenamed {
                    old_uri: old_uri.clone(),
                    new_uri: new_uri.clone(),
                });
            }
        }
    }
}

fn file_uri(path: &Path) -> Option<String> {
    Url::from_file_path(path).ok().map(Into::into)
}

// Servers may escape characters such as brackets in Astro route names.
// Use the same spelling as file_uri without touching the filesystem: the
// document may exist only in memory. Preserve non-file identities verbatim.
fn document_key(uri: &str) -> std::borrow::Cow<'_, str> {
    if uri.starts_with("file:")
        && uri.contains('%')
        && let Ok(url) = Url::parse(uri)
        && url.query().is_none()
        && url.fragment().is_none()
        && let Ok(path) = url.to_file_path()
        && let Some(key) = file_uri(&path)
    {
        return key.into();
    }
    uri.into()
}

pub fn uri_to_path(uri: &lsp_types::Uri) -> Option<PathBuf> {
    let url = Url::parse(uri.as_str()).ok()?;
    if url.scheme() != "file" {
        return None;
    }
    url.to_file_path().ok()
}

/// Ordered by preference. Session IDs identify owners independently of order.
#[derive(Default)]
pub struct Services {
    pub navigation: Option<Task<()>>,
    pub buffers: Vec<Rc<Buffer>>,
    pub failures: Vec<String>,
}
impl Services {
    pub fn primary(&self) -> Option<&Rc<Buffer>> {
        self.buffers.first()
    }
    pub fn session(&self, id: u64) -> Option<&Rc<Buffer>> {
        self.buffers.iter().find(|b| b.session() == id)
    }
    pub fn extension(&self, id: &str) -> Option<&Rc<Buffer>> {
        self.buffers.iter().find(|b| b.extension_id() == id)
    }
    pub fn clear(&mut self) {
        for b in self.buffers.drain(..) {
            b.close();
        }
        self.navigation = None;
        self.failures.clear();
    }
    pub fn remove(&mut self, id: u64, error: &str) {
        if let Some(i) = self.buffers.iter().position(|b| b.session() == id) {
            let b = self.buffers.remove(i);
            b.close();
            self.failures.push(format!("{} · {error}", b.server_name()));
        }
    }
    pub fn status(&self) -> String {
        let mut owners = std::collections::HashSet::new();
        self.buffers
            .iter()
            .filter(|b| {
                b.command_registration().is_none() || owners.insert(b.extension_id().to_owned())
            })
            .map(|b| {
                let name = b.server_name();
                let count = b.report.borrow().len();
                if !b.ready.get() {
                    format!("Starting {name}…")
                } else {
                    match count {
                        0 => name.into(),
                        1 => format!("{name} · 1 diagnostic"),
                        _ => format!("{name} · {count} diagnostics"),
                    }
                }
            })
            .chain(self.failures.iter().cloned())
            .collect::<Vec<_>>()
            .join("  |  ")
    }
    pub fn merge_diagnostics(&self) {
        let Some(first) = self.primary() else { return };
        let mut seen = std::collections::BTreeSet::new();
        let mut items = vec![];
        for b in &self.buffers {
            for item in b.report.borrow().iter() {
                if seen.insert((
                    item.range.start,
                    item.range.end,
                    item.severity,
                    item.source.clone(),
                    item.message.clone(),
                )) {
                    items.push(item.clone());
                }
            }
        }
        for buffer in self.buffers.iter().skip(1) {
            buffer.set_diagnostics(buffer.report.borrow().clone());
        }
        first.set_diagnostics(items);
    }
}
impl Drop for Services {
    fn drop(&mut self) {
        self.clear();
    }
}

pub struct Buffer {
    projection_epoch: Option<Arc<AtomicU64>>,
    pub ready: Cell<bool>,
    pub report: RefCell<Vec<Diagnostic>>,
    pub language: String,
    id: u64,
    uri: String,
    connection: Rc<Connection>,
    closed: Cell<bool>,
    pub providers: RefCell<EditorProviders>,
    text: RefCell<Rope>,
    revision: Cell<i32>,
    diagnostics: RefCell<Option<DiagnosticSet>>,
    code_actions: RefCell<Option<ListedActions>>,
    action_generation: Cell<u64>,
    pub indent: Cell<gpui_kit::base::input::TabSize>,
    next_action_request: Cell<u64>,
}

struct ListedActions {
    range: std::ops::Range<usize>,
    actions: Vec<CodeAction>,
}

/// Whether a reply captured at `revision` still describes the current buffer.
/// Late replies for a closed or edited buffer are dropped rather than applied
/// to unrelated text.
fn accepts_result(current: i32, revision: i32, closed: bool) -> bool {
    !closed && current == revision
}

impl Buffer {
    pub fn workspace_root(&self) -> &Path {
        &self.connection.root
    }
    fn open(
        id: u64,
        uri: String,
        text: Rope,
        language: &str,
        connection: Rc<Connection>,
    ) -> Result<Rc<Self>> {
        Self::open_with_provider(id, uri, text, language, connection, None)
    }
    fn open_with_provider(
        id: u64,
        uri: String,
        text: Rope,
        language: &str,
        connection: Rc<Connection>,
        provider: Option<projection::Factory>,
    ) -> Result<Rc<Self>> {
        let projection_epoch = provider.as_ref().map(|_| Arc::new(AtomicU64::new(0)));
        let provider = provider.map(|p| {
            p.clone()
                .bind(projection_epoch.clone().unwrap())
                .unwrap_or(p)
        });
        connection.send(Event::Open {
            provider,
            id,
            uri: uri.clone(),
            language: language.into(),
            text: text.clone(),
        })?;
        connection.documents.set(connection.documents.get() + 1);
        connection.idle_until.set(None);
        Ok(Rc::new(Self {
            projection_epoch,
            language: language.into(),
            id,
            uri,
            connection,
            ready: Cell::new(false),
            report: RefCell::default(),
            closed: Cell::new(false),
            providers: RefCell::default(),
            text: RefCell::new(text),
            revision: Cell::new(1),
            diagnostics: RefCell::new(None),
            code_actions: RefCell::new(None),
            action_generation: Cell::new(0),
            indent: Default::default(),
            next_action_request: Cell::new(0),
        }))
    }

    pub fn source_location(&self, uri: &lsp_types::Uri) -> Option<Location> {
        if uri
            .scheme()
            .is_some_and(|s| s.as_str() == crate::filesystems::BUNDLED_SCHEME)
        {
            return crate::filesystems::ProviderPath::parse(uri.as_str())
                .ok()
                .flatten()
                .map(Location::Provider);
        }
        let path = uri_to_path(uri)?;
        if let Some(workspace) = &self.connection.virtual_workspace {
            return workspace.location(&path);
        }
        Some(path.into())
    }

    pub fn close(&self) {
        if !self.closed.replace(true) {
            if let Some(epoch) = &self.projection_epoch {
                epoch.fetch_add(1, Ordering::Relaxed);
            }
            let _ = self.connection.send(Event::Close(self.id));
            let remaining = self.connection.documents.get() - 1;
            self.connection.documents.set(remaining);
            if remaining == 0 {
                if self
                    .connection
                    .virtual_workspace
                    .as_ref()
                    .is_some_and(|w| w.remote.is_some())
                {
                    self.connection.stop();
                }
                self.connection
                    .idle_until
                    .set(Some(Instant::now() + SESSION_IDLE_TIMEOUT));
            }
        }
    }

    pub fn uri(&self) -> &str {
        &self.uri
    }

    pub fn session(&self) -> u64 {
        self.connection.id
    }

    pub fn server_name(&self) -> &str {
        &self.connection.name
    }

    pub(crate) fn standard_lsp(&self) -> bool {
        self.connection.protocol == Protocol::Standard
    }

    pub fn extension_id(&self) -> &str {
        &self.connection.extension
    }

    pub fn revision(&self) -> i32 {
        self.revision.get()
    }

    pub(crate) fn diagnostics(&self) -> Ref<'_, Option<DiagnosticSet>> {
        self.diagnostics.borrow()
    }

    pub(crate) fn set_diagnostics(&self, items: Vec<Diagnostic>) {
        let diagnostics = (!items.is_empty()).then(|| {
            let mut diagnostics = DiagnosticSet::new(&self.text.borrow());
            diagnostics.extend(items);
            diagnostics
        });
        self.diagnostics.replace(diagnostics);
        self.invalidate_code_actions();
    }

    pub(crate) fn invalidate_code_actions(&self) {
        self.code_actions.borrow_mut().take();
        self.action_generation.set(self.action_generation.get() + 1);
    }

    pub(crate) fn action_generation(&self) -> u64 {
        self.action_generation.get()
    }

    pub(crate) fn has_code_actions(&self, range: &std::ops::Range<usize>) -> bool {
        self.code_actions
            .borrow()
            .as_ref()
            .is_some_and(|list| &list.range == range && !list.actions.is_empty())
    }

    pub fn change(&self, text: Rope) {
        self.change_with_history(text, None);
    }

    pub fn change_with_history(&self, text: Rope, history: Option<&'static str>) {
        let mut previous = self.text.borrow_mut();
        // Editor snapshots share rope chunks. Comparing their identity avoids
        // rescanning the document when a query and the change event see the same edit.
        let same_snapshot = previous.len() == text.len()
            && previous
                .chunks()
                .zip(text.chunks())
                .all(|(old, new)| std::ptr::eq(old, new));
        if !same_snapshot {
            if let Some(epoch) = &self.projection_epoch {
                epoch.fetch_add(1, Ordering::Relaxed);
            }
            let revision = self.revision.get() + 1;
            self.revision.set(revision);
            self.report.borrow_mut().clear();
            self.diagnostics.borrow_mut().take();
            self.invalidate_code_actions();
            *previous = text.clone();
            let _ = self.connection.send(Event::Change {
                history,
                id: self.id,
                revision,
                text,
            });
        }
    }

    /// The workspace-edit acknowledgement publishes this snapshot immediately.
    /// Flush this revision before any subsequent edit can coalesce with it.
    pub(crate) fn acknowledge_workspace_text(&self, text: &Rope) -> Result<Value> {
        self.change(text.clone());
        self.connection.send(Event::Flush(self.id))?;
        Ok(json!({"uri": self.uri, "version": self.revision(), "text": text.to_string()}))
    }

    pub fn save(&self) {
        let _ = self.connection.send(Event::Save(self.id));
    }

    pub(crate) fn extend_context(&self, values: &mut serde_json::Map<String, Value>) {
        if self.connection.running.load(Ordering::Relaxed) {
            values.extend(self.connection.commands.read().unwrap().context.clone());
        }
    }

    pub fn command_available(&self, command: &str) -> bool {
        if self.command_registration().is_some() {
            let p = self.providers.borrow();
            return !self.closed.get()
                && match command {
                    "dotdir.colorPresentation" => p.document_colors,
                    "dotdir.hierarchy.incoming-calls" | "dotdir.hierarchy.outgoing-calls" => {
                        p.call_hierarchy
                    }
                    "dotdir.hierarchy.supertypes" | "dotdir.hierarchy.subtypes" => p.type_hierarchy,
                    _ => false,
                };
        }
        self.connection.running.load(Ordering::Relaxed)
            && self
                .connection
                .commands
                .read()
                .unwrap()
                .ids
                .contains(command)
    }

    pub fn execute_command(
        &self,
        command: &str,
        text: &Rope,
        anchor: usize,
        active: usize,
    ) -> Result<async_channel::Receiver<Result<Value>>> {
        self.execute_command_with_args(command, text, anchor, active, None)
    }

    pub fn execute_command_with_args(
        &self,
        command: &str,
        text: &Rope,
        anchor: usize,
        active: usize,
        args: Option<Value>,
    ) -> Result<async_channel::Receiver<Result<Value>>> {
        ensure!(
            self.command_available(command),
            "Command is no longer available"
        );
        self.change(text.clone());
        let mut params = self.command_params(text, anchor, active);
        params["command"] = json!(command);
        params["arguments"] = json!(args.into_iter().collect::<Vec<_>>());
        self.request("dotdir/executeCommand", params)
    }

    pub(crate) fn command_params(&self, text: &Rope, anchor: usize, active: usize) -> Value {
        json!({
            "textDocument": {"uri": self.uri},
            "anchor": wire_position(text, anchor), "active": wire_position(text, active),
        })
    }

    pub(crate) fn request(
        &self,
        method: &'static str,
        params: Value,
    ) -> Result<async_channel::Receiver<Result<Value>>> {
        ensure!(!self.closed.get(), "Editor is closed");
        let (reply, receiver) = async_channel::bounded(1);
        self.connection.send(Event::Query {
            id: self.id,
            method,
            params,
            reply,
        })?;
        Ok(receiver)
    }

    pub(crate) fn query(
        self: &Rc<Self>,
        text: &Rope,
        method: &'static str,
        params: Value,
        cx: &App,
    ) -> Task<Result<Value>> {
        self.change(text.clone());
        let revision = self.revision();
        let receiver = match self.request(method, params) {
            Ok(receiver) => receiver,
            Err(error) => return Task::ready(Err(error)),
        };
        let buffer = Rc::downgrade(self);
        cx.spawn(async move |_| {
            let value = receiver
                .recv()
                .await
                .context("Language server disconnected")??;
            ensure!(
                buffer
                    .upgrade()
                    .is_some_and(|b| { accepts_result(b.revision(), revision, b.closed.get()) }),
                "Language server result is for a previous revision"
            );
            Ok(value)
        })
    }

    pub fn hover(
        self: &Rc<Self>,
        text: &Rope,
        offset: usize,
        cx: &App,
    ) -> Task<Result<Option<Hover>>> {
        let request = self.query(
            text,
            "textDocument/hover",
            self.position_params(text, offset),
            cx,
        );
        cx.spawn(async move |_| Ok(serde_json::from_value(request.await?)?))
    }

    pub(crate) fn formatting_params(
        &self,
        text: &Rope,
        selection: Option<std::ops::Range<usize>>,
    ) -> (&'static str, Value) {
        let indent = self.indent.get();
        let mut params = json!({"textDocument": {"uri": self.uri}, "options": {"tabSize": indent.tab_size, "insertSpaces": !indent.hard_tabs}});
        if let Some(selection) = selection {
            params["range"] = json!(Range::new(
                wire_position(text, selection.start),
                wire_position(text, selection.end)
            ));
            ("textDocument/rangeFormatting", params)
        } else {
            ("textDocument/formatting", params)
        }
    }

    pub fn formatting(
        self: &Rc<Self>,
        text: &Rope,
        selection: Option<std::ops::Range<usize>>,
        cx: &App,
    ) -> Task<Result<Option<vscode::EditBatch>>> {
        let (method, params) = self.formatting_params(text, selection);
        let request = self.query(text, method, params, cx);
        let text = text.clone();
        cx.spawn(async move |_| {
            let edits = serde_json::from_value::<Option<Vec<lsp_types::TextEdit>>>(request.await?)?
                .unwrap_or_default();
            if edits.is_empty() {
                return Ok(None);
            }
            Ok(Some(
                vscode::EditBatch::prepare(&text, edits.into_iter().map(Into::into).collect())
                    .context("Formatter returned invalid or overlapping edits")?,
            ))
        })
    }

    pub fn symbol_request(
        self: &Rc<Self>,
        text: &Rope,
        offset: usize,
        method: &'static str,
        new_name: Option<&str>,
        cx: &App,
    ) -> Task<Result<Value>> {
        let mut params = self.position_params(text, offset);
        match method {
            "textDocument/references" => params["context"] = json!({"includeDeclaration": true}),
            "dotdir/renameSymbol" => params["newName"] = json!(new_name),
            _ => {}
        }
        self.query(text, method, params, cx)
    }

    pub(crate) fn position_params(&self, text: &Rope, offset: usize) -> Value {
        json!({"textDocument": {"uri": self.uri}, "position": wire_position(text, offset)})
    }

    pub(crate) fn supports_source(&self, kind: &str) -> bool {
        self.standard_lsp()
            && self
                .providers
                .borrow()
                .supported_code_action
                .split_whitespace()
                .any(|k| kind_matches(k, kind))
    }

    pub(crate) fn native_action_params(&self, range: Range, kind: &str) -> Option<Value> {
        let report = self.report.borrow();
        let diagnostics: Vec<_> = report
            .iter()
            .filter(|d| d.range.start <= range.end && range.start <= d.range.end)
            .collect();
        if kind == "quickfix" && diagnostics.is_empty() {
            return None;
        }
        Some(
            json!({"textDocument":{"uri":self.uri},"range":range,"context":{"only":[kind],"diagnostics":diagnostics}}),
        )
    }

    pub(crate) fn list_code_actions(
        self: &Rc<Self>,
        text: &Rope,
        range: std::ops::Range<usize>,
        cx: &App,
    ) -> Task<Result<Vec<CodeAction>>> {
        self.change(text.clone());
        if let Some(list) = self
            .code_actions
            .borrow()
            .as_ref()
            .filter(|list| list.range == range)
        {
            return Task::ready(Ok(list.actions.clone()));
        }
        let revision = self.revision();
        let generation = self.action_generation();
        let request_id = self.next_action_request.get() + 1;
        self.next_action_request.set(request_id);
        let wire_range = Range::new(
            wire_position(text, range.start),
            wire_position(text, range.end),
        );
        let params = if self.standard_lsp() {
            let Some(params) = self.native_action_params(wire_range, "quickfix") else {
                return Task::ready(Ok(Vec::new()));
            };
            params
        } else {
            json!({"textDocument":{"uri":self.uri},"version":revision,"range":wire_range})
        };
        let request = self.query(text, "textDocument/codeAction", params, cx);
        let buffer = Rc::downgrade(self);
        cx.spawn(async move |_| {
            let mut actions: Vec<CodeAction> =
                serde_json::from_value::<Option<_>>(request.await?)?.unwrap_or_default();
            let buffer = buffer.upgrade().context("Editor is closed")?;
            ensure!(
                buffer.action_generation() == generation,
                "Code actions expired"
            );
            actions.sort_by_key(|action| action.is_preferred != Some(true));
            for action in &mut actions {
                action.data = Some(json!({"revision": revision, "wire": action.data.take()}));
            }
            if buffer.next_action_request.get() == request_id {
                *buffer.code_actions.borrow_mut() = Some(ListedActions {
                    range,
                    actions: actions.clone(),
                });
            }
            Ok(actions)
        })
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.close();
    }
}

pub struct EditorProvider(pub Rc<Buffer>, pub Vec<Rc<Buffer>>);

pub(crate) fn kind_matches(actual: &str, requested: &str) -> bool {
    actual == requested
        || actual
            .strip_prefix(requested)
            .is_some_and(|suffix| suffix.starts_with('.'))
}

fn location_links(response: Option<GotoDefinitionResponse>) -> Vec<LocationLink> {
    let convert = |location: lsp_types::Location| LocationLink {
        origin_selection_range: None,
        target_uri: location.uri,
        target_range: location.range,
        target_selection_range: location.range,
    };
    match response {
        None => vec![],
        Some(GotoDefinitionResponse::Scalar(location)) => vec![convert(location)],
        Some(GotoDefinitionResponse::Array(locations)) => {
            locations.into_iter().map(convert).collect()
        }
        Some(GotoDefinitionResponse::Link(links)) => links,
    }
}

async fn combined_locations(requests: Vec<Task<Result<Value>>>) -> Result<Vec<LocationLink>> {
    let mut seen = HashSet::new();
    let mut links = vec![];
    let mut error = None;
    let mut answered = false;
    for request in requests {
        match request.await.and_then(|v| Ok(serde_json::from_value(v)?)) {
            Ok(value) => {
                answered = true;
                for link in location_links(value) {
                    if seen.insert((link.target_uri.clone(), link.target_selection_range)) {
                        links.push(link);
                    }
                }
            }
            Err(e) => error = Some(e),
        }
    }
    if !answered && let Some(e) = error {
        return Err(e);
    }
    Ok(links)
}

impl Services {
    pub fn locations(
        &self,
        text: &Rope,
        offset: usize,
        method: &'static str,
        cx: &App,
    ) -> Task<Result<Value>> {
        let requests = self
            .buffers
            .iter()
            .filter(|b| {
                let p = b.providers.borrow();
                match method {
                    "textDocument/references" => p.references,
                    "textDocument/implementation" => p.implementation,
                    "textDocument/declaration" => p.declaration,
                    "textDocument/typeDefinition" => p.type_definition,
                    _ => false,
                }
            })
            .map(|b| b.symbol_request(text, offset, method, None, cx))
            .collect();
        cx.spawn(async move |_| {
            let locations = combined_locations(requests)
                .await?
                .into_iter()
                .map(|l| lsp_types::Location::new(l.target_uri, l.target_selection_range))
                .collect::<Vec<_>>();
            Ok(json!(locations))
        })
    }
}

pub struct ActionProvider(pub Rc<Buffer>);
impl CodeActionProvider for ActionProvider {
    fn id(&self) -> SharedString {
        format!("dotdir-lsp-{}", self.0.session()).into()
    }

    fn code_actions(
        &self,
        state: Entity<EditorState>,
        range: std::ops::Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<CodeAction>>> {
        let editor = state.read(cx);
        self.0.list_code_actions(
            editor.text(),
            crate::quick_actions::action_range(&self.0, editor.text(), range),
            cx,
        )
    }

    fn perform_code_action(
        &self,
        _: Entity<EditorState>,
        action: CodeAction,
        _: bool,
        _: &mut Window,
        _: &mut App,
    ) -> Task<Result<()>> {
        // The owning window applies workspace changes after GPUI releases its editor lease.
        Task::ready(
            self.0
                .connection
                .send(Event::PerformCodeAction(self.0.id, action)),
        )
    }
}

impl DefinitionProvider for EditorProvider {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<LocationLink>>> {
        let requests = self
            .1
            .iter()
            .filter(|b| b.providers.borrow().definition != Some(false))
            .map(|b| {
                b.query(
                    text,
                    "textDocument/definition",
                    b.position_params(text, offset),
                    cx,
                )
            })
            .collect();
        let text = text.clone();
        cx.spawn(async move |_| {
            let mut links = combined_locations(requests).await?;
            for link in &mut links {
                if let Some(range) = link.origin_selection_range.as_mut() {
                    *range = editor_range(&text, *range);
                }
                // DotDir handles both local and cross-file jumps. Keep the target
                // in UTF-16 until the destination editor converts it exactly once.
            }
            Ok(links)
        })
    }
}

impl CompletionProvider for EditorProvider {
    fn inline_completion(
        &self,
        text: &Rope,
        offset: usize,
        trigger: lsp_types::InlineCompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<lsp_types::InlineCompletionResponse>> {
        let mut params = self.0.position_params(text, offset);
        params["context"] = json!(trigger);
        let tasks = self
            .1
            .iter()
            .filter(|b| b.providers.borrow().inline_completion)
            .map(|b| {
                (
                    b.session(),
                    b.query(text, "textDocument/inlineCompletion", params.clone(), cx),
                )
            })
            .collect::<Vec<_>>();
        let text = text.clone();
        cx.spawn(async move |_| {
            let mut items = vec![];
            for (session, task) in tasks {
                let Ok(value) = task.await else { continue };
                let Ok(candidates) =
                    serde_json::from_value::<Vec<lsp_types::InlineCompletionItem>>(value)
                else {
                    continue;
                };
                for mut item in candidates {
                    if let Some(r) = &mut item.range {
                        r.start = editor_position(&text, r.start);
                        r.end = editor_position(&text, r.end);
                    }
                    if let Some(c) = &mut item.command {
                        c.arguments.get_or_insert_default().push(json!(session));
                    }
                    items.push(item);
                }
            }
            Ok(lsp_types::InlineCompletionResponse::Array(items))
        })
    }
    fn accepted_inline(&self, command: lsp_types::Command, text: &Rope, cx: &mut App) {
        let Some(args) = command.arguments else {
            return;
        };
        if let Some(buffer) = self
            .1
            .iter()
            .find(|b| Some(b.session()) == args.get(1).and_then(Value::as_u64))
        {
            let request = buffer.query(text, "dotdir/acceptInline", json!({"id":args.first()}), cx);
            cx.spawn(async move |_| {
                let _ = request.await;
            })
            .detach();
        }
    }

    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        trigger: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let mut params = self.0.position_params(text, offset);
        // GPUI sends the accumulated query as triggerCharacter while typing.
        // The protocol field describes only the character that triggered this request.
        let mut trigger = trigger;
        if trigger.trigger_kind == lsp_types::CompletionTriggerKind::TRIGGER_CHARACTER {
            trigger.trigger_character = text
                .chars_at(offset)
                .reversed()
                .next()
                .map(|ch| ch.to_string());
        }
        params["context"] = json!(trigger);
        let requests = self
            .1
            .iter()
            .filter(|b| b.providers.borrow().completion != Some(false))
            .map(|b| {
                (
                    b.session(),
                    b.query(text, "textDocument/completion", params.clone(), cx),
                    b.revision(),
                )
            })
            .collect::<Vec<_>>();
        let text = text.clone();
        cx.spawn(async move |_| {
            let mut items = vec![];
            let mut seen = HashSet::new();
            let mut error = None;
            let mut answered = false;
            for (session, request, revision) in requests {
                let response: Option<CompletionResponse> =
                    match request.await.and_then(|v| Ok(serde_json::from_value(v)?)) {
                        Ok(response) => {
                            answered = true;
                            response
                        }
                        Err(e) => {
                            error = Some(e);
                            continue;
                        }
                    };
                append_completions(&mut items, &mut seen, session, revision, response);
            }
            if !answered && let Some(error) = error {
                return Err(error);
            }
            Ok(CompletionResponse::Array(completion_items(
                &text,
                offset,
                Some(CompletionResponse::Array(items)),
            )))
        })
    }

    fn resolve_completion_item(
        &self,
        text: &Rope,
        item: &lsp_types::CompletionItem,
        cx: &mut App,
    ) -> Option<Task<Result<lsp_types::CompletionItem>>> {
        let data = item.data.as_ref()?;
        let owner = self
            .1
            .iter()
            .find(|b| Some(b.session()) == data["session"].as_u64())?;
        owner.change(text.clone());
        if data["revision"] != owner.revision() {
            return None;
        }
        let original = data.get("original")?;
        let can_resolve = if owner.standard_lsp() {
            owner.providers.borrow().completion_resolve
        } else {
            original["data"]["list"].as_u64().is_some()
        };
        if !can_resolve {
            return None;
        }
        let request = owner.query(text, "completionItem/resolve", original.clone(), cx);
        let text = text.clone();
        let mut item = item.clone();
        Some(cx.spawn(async move |_| {
            if let Some(resolved) =
                serde_json::from_value::<Option<lsp_types::CompletionItem>>(request.await?)?
            {
                item.detail = resolved.detail.or(item.detail);
                item.documentation = resolved.documentation.or(item.documentation);
                if let Some(mut edits) = resolved.additional_text_edits {
                    for edit in &mut edits {
                        edit.range = editor_range(&text, edit.range);
                    }
                    item.additional_text_edits = Some(edits);
                }
            }
            Ok(item)
        }))
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        if self
            .1
            .iter()
            .all(|b| b.providers.borrow().completion == Some(false))
        {
            return false;
        }
        if matches!(self.0.language.as_str(), "json" | "jsonc") && matches!(new_text, "\"" | ":") {
            return true;
        }
        let mut chars = new_text.chars();
        chars
            .next()
            .is_some_and(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '$' | '.'))
            && chars.next().is_none()
    }
}

fn append_completions(
    items: &mut Vec<lsp_types::CompletionItem>,
    seen: &mut HashSet<String>,
    session: u64,
    revision: i32,
    response: Option<CompletionResponse>,
) {
    let candidates = match response {
        Some(CompletionResponse::Array(items)) => items,
        Some(CompletionResponse::List(list)) => list.items,
        None => return,
    };
    for mut item in candidates {
        let key = json!([
            item.label,
            item.kind,
            item.detail,
            item.label_details,
            item.insert_text,
            item.text_edit,
            item.additional_text_edits,
            item.command
        ])
        .to_string();
        if !seen.insert(key) {
            continue;
        }
        if item.data.is_some() {
            item.data = Some(json!({"session":session,"revision":revision,"original":item}));
        }
        items.push(item);
    }
}

fn completion_items(
    text: &Rope,
    offset: usize,
    response: Option<CompletionResponse>,
) -> Vec<lsp_types::CompletionItem> {
    let candidates = match response {
        Some(CompletionResponse::List(list)) => list.items,
        Some(CompletionResponse::Array(items)) => items,
        None => return vec![],
    };
    let ident = |ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '$');
    let prefix_bytes: usize = text
        .chars_at(offset)
        .reversed()
        .take_while(|ch| ident(*ch))
        .map(char::len_utf8)
        .sum();
    let fallback_start = offset - prefix_bytes;
    let position = wire_position(text, offset);
    let fallback = wire_position(text, fallback_start);
    let mut prefixes = HashMap::new();
    let mut ranked = Vec::new();
    for mut item in candidates {
        let range = match item.text_edit.as_ref() {
            Some(CompletionTextEdit::Edit(edit)) => Some(edit.range),
            Some(CompletionTextEdit::InsertAndReplace(edit)) => Some(edit.insert),
            None => None,
        };
        let start = range
            .filter(|r| r.start.line == position.line && r.start <= position && position <= r.end)
            .map_or(fallback, |r| r.start);
        let query = prefixes.entry(start.character).or_insert_with(|| {
            let start = text.position_to_offset(&editor_position(text, start));
            text.slice(start..offset).to_string().to_lowercase()
        });
        let candidate = item
            .filter_text
            .as_deref()
            .unwrap_or(&item.label)
            .to_lowercase();
        let rank = if query.is_empty() {
            4
        } else if candidate == *query {
            0
        } else if candidate.starts_with(query.as_str()) {
            1
        } else if candidate.contains(query.as_str()) {
            2
        } else {
            let mut letters = candidate.chars();
            if !query.chars().all(|c| letters.any(|l| l == c)) {
                continue;
            }
            3
        };
        if item.text_edit.is_none() {
            // Make the replacement independent of where GPUI opened the popup.
            item.text_edit = Some(CompletionTextEdit::Edit(lsp_types::TextEdit {
                range: Range::new(fallback, position),
                new_text: item.insert_text.as_ref().unwrap_or(&item.label).clone(),
            }));
        }
        if item.detail.as_ref() == Some(&item.label) {
            item.detail = None;
        }
        ranked.push((rank, item));
    }
    ranked.sort_by(|(a_rank, a), (b_rank, b)| {
        a_rank
            .cmp(b_rank)
            .then_with(|| {
                b.preselect
                    .unwrap_or(false)
                    .cmp(&a.preselect.unwrap_or(false))
            })
            .then_with(|| {
                a.sort_text
                    .as_ref()
                    .unwrap_or(&a.label)
                    .cmp(b.sort_text.as_ref().unwrap_or(&b.label))
            })
            .then_with(|| a.label.cmp(&b.label))
    });
    let mut items: Vec<_> = ranked.into_iter().map(|(_, item)| item).collect();
    for item in &mut items {
        if let Some(edit) = &mut item.text_edit {
            match edit {
                CompletionTextEdit::Edit(edit) => edit.range = editor_range(text, edit.range),
                CompletionTextEdit::InsertAndReplace(edit) => {
                    edit.insert = editor_range(text, edit.insert);
                    edit.replace = editor_range(text, edit.replace);
                }
            }
        }
        if let Some(edits) = &mut item.additional_text_edits {
            for edit in edits {
                edit.range = editor_range(text, edit.range);
            }
        }
    }
    items
}

// GPUI Kit counts Unicode scalars while the servers use UTF-16 code units.
pub(crate) fn wire_position(text: &Rope, byte: usize) -> Position {
    let point = text.offset_to_point(byte);
    let character = text.slice_line(point.row).byte_to_utf16_idx(point.column);
    Position::new(point.row as u32, character as u32)
}

pub fn editor_position(text: &Rope, position: Position) -> Position {
    let row = (position.line as usize).min(text.lines_len().saturating_sub(1));
    let line = text.slice_line(row);
    let byte = line.utf16_to_byte_idx((position.character as usize).min(line.len_utf16()));
    Position::new(row as u32, line.byte_to_char_idx(byte) as u32)
}

fn editor_range(text: &Rope, range: Range) -> Range {
    Range::new(
        editor_position(text, range.start),
        editor_position(text, range.end),
    )
}

#[derive(Default)]
struct CommandState {
    listens_for_rename: bool,
    creates: bool,
    deletes: bool,
    ids: HashSet<String>,
    context: serde_json::Map<String, Value>,
}

enum Transport {
    Process(mpsc::Sender<Event>),
    Command(command::Route),
}
struct Connection {
    protocol: Protocol,
    root: PathBuf,
    documents: Cell<usize>,
    idle_until: Cell<Option<Instant>>,
    id: u64,
    extension: String,
    name: String,
    events: Transport,
    running: Arc<AtomicBool>,
    commands: Arc<RwLock<CommandState>>,
    virtual_workspace: Option<Arc<Workspace>>,
}

impl Connection {
    fn start(
        id: u64,
        extension: String,
        launch: Launch,
        project: Project,
        virtual_workspace: Option<Arc<Workspace>>,
        logs: ExtensionLogs,
        notify: Notify,
    ) -> Rc<Self> {
        let (events, receiver) = mpsc::channel();
        let running = Arc::new(AtomicBool::new(true));
        let commands = Arc::new(RwLock::new(CommandState::default()));
        let log = logs.source(&extension, &format!("{} #{id}", launch.name));
        let connection = Rc::new(Self {
            protocol: launch.protocol,
            root: project
                .root
                .canonicalize()
                .unwrap_or_else(|_| project.root.clone()),
            documents: Cell::new(0),
            idle_until: Cell::new(Some(Instant::now() + SESSION_IDLE_TIMEOUT)),
            id,
            extension,
            name: launch.name.clone(),
            events: Transport::Process(events.clone()),
            running: running.clone(),
            commands: commands.clone(),
            virtual_workspace: virtual_workspace.clone(),
        });
        std::thread::spawn(move || {
            log.append(&format!("Starting in {}", project.root.display()));
            let result = (launch.command)().and_then(|mut command| {
                let script = launch.script.map(|load| load()).transpose()?;
                if let Some(path) = &script {
                    command.arg(path);
                }
                let mut server = Server::start(
                    id,
                    launch.protocol == Protocol::ExtensionHost
                        && launch.options["extension"].is_string(),
                    command,
                    &project.root,
                    events,
                    receiver,
                    log.clone(),
                    commands,
                    virtual_workspace,
                )?;
                server.run(
                    &project,
                    launch.options,
                    launch.protocol == Protocol::Standard,
                    &notify,
                )
            });
            running.store(false, Ordering::Relaxed);
            if let Err(error) = result {
                log.error(&format!("{error:#}"));
                notify(Notice::Failed {
                    session: id,
                    error: format!("{}: {error}", launch.name),
                });
            } else {
                log.append("Stopped");
            }
        });
        connection
    }

    fn running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    fn retain_until_idle(&self, now: Instant) -> bool {
        if self
            .idle_until
            .get()
            .is_some_and(|deadline| deadline <= now)
        {
            self.stop();
        }
        self.running.load(Ordering::Relaxed)
    }

    fn stop(&self) {
        if let Some(remote) = self
            .virtual_workspace
            .as_ref()
            .and_then(|w| w.remote.as_ref())
        {
            remote.cancel();
        }
        if self.running.swap(false, Ordering::Relaxed) {
            let _ = self.send(Event::Stop);
        }
    }

    fn send(&self, event: Event) -> Result<()> {
        match &self.events {
            Transport::Process(tx) => tx
                .send(event)
                .map_err(|_| anyhow!("Language server is unavailable")),
            Transport::Command(route) => route.send(event),
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.stop();
    }
}

type Reply = async_channel::Sender<Result<Value>>;

enum Event {
    UserConfiguration(Value),
    WorkspaceConfiguration(Value),
    StandardConfiguration(Value),
    Committed(FileChange, String),
    PrepareRename {
        method: &'static str,
        files: Value,
        reply: RenameReply,
    },
    FilesRenamed {
        old_uri: String,
        new_uri: String,
    },
    RestorePanel(Value),
    UriCallback(Value),
    Activate,
    VirtualChanged(PathBuf),
    PerformCodeAction(u64, CodeAction),
    Open {
        provider: Option<projection::Factory>,
        id: u64,
        uri: String,
        language: String,
        text: Rope,
    },
    Change {
        history: Option<&'static str>,
        id: u64,
        revision: i32,
        text: Rope,
    },
    Flush(u64),
    Save(u64),
    Close(u64),
    Query {
        id: u64,
        method: &'static str,
        params: Value,
        reply: Reply,
    },
    Message(Value),
    Disconnected(String),
    Stop,
}

struct TrackedDocument {
    view: Option<projection::View>,
    uri: String,
    text: Rope,
    revision: i32,
    pending: Option<(i32, Rope)>,
    due: Option<Instant>,
    diagnostic: Option<u64>,
    ready_deadline: Option<Instant>,
}

enum Pending {
    PrepareRename(RenameReply, Option<native_edits::Baseline>),
    FileRename,
    Query {
        document: u64,
        projection: Option<(u64, &'static str, u64)>,
        reply: Reply,
        command_document: Option<u64>,
        native: Option<native_edits::Response>,
    },
    Diagnostic {
        document: u64,
        revision: i32,
    },
}

#[path = "typescript_alias.rs"]
mod typescript_alias;
// Standard language servers do not acquire extension privileges by speaking
// private RPC. Archive bridges only need file reads and lifecycle notifications.
fn allows_host_method(adapter: bool, virtual_workspace: bool, method: &str) -> bool {
    adapter
        || !method.starts_with("dotdir/")
        || (virtual_workspace
            && matches!(
                method,
                "dotdir/archiveFile" | "dotdir/documentReady" | "dotdir/activationFailed"
            ))
}

#[test]
fn standard_servers_cannot_call_adapter_services() {
    for method in [
        "dotdir/window",
        "dotdir/filesystem",
        "dotdir/updateConfiguration",
        "dotdir/editorEdit",
    ] {
        assert!(!allows_host_method(false, false, method));
        assert!(!allows_host_method(false, true, method));
        assert!(allows_host_method(true, false, method));
    }
    assert!(allows_host_method(false, true, "dotdir/archiveFile"));
    assert!(allows_host_method(false, false, "workspace/configuration"));
}

struct Server {
    dependencies: HashMap<String, projection::Dependency>,
    sync: DocumentSync,
    projection_epoch: u64,
    window: Arc<crate::extension_window::Endpoint>,
    settings_root: Option<PathBuf>,
    settings_fallback: Option<crate::configuration::Values>,
    excluded_settings: Vec<String>,
    messages: MessageRequests,
    progress: crate::extension_progress::Host,
    filesystem: Arc<Endpoint>,
    id: u64,
    child: Child,
    outgoing: mpsc::Sender<Value>,
    receiver: mpsc::Receiver<Event>,
    documents: HashMap<u64, TrackedDocument>,
    requests: client::Requests<Pending>,
    standard_providers: Option<EditorProviders>,
    configuration: Value,
    prepare_rename: bool,
    pull_diagnostics: bool,
    workspace_folders: Value,
    log: LogSource,
    commands: Arc<RwLock<CommandState>>,
    prompts: crate::prompts::Host,
    virtual_workspace: Option<Arc<Workspace>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.filesystem.disconnect();
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

impl Server {
    fn start(
        id: u64,
        extension_host: bool,
        mut command: Command,
        root: &Path,
        events: mpsc::Sender<Event>,
        receiver: mpsc::Receiver<Event>,
        log: LogSource,
        commands: Arc<RwLock<CommandState>>,
        virtual_workspace: Option<Arc<Workspace>>,
    ) -> Result<Self> {
        let program = command.get_program().to_os_string();
        if virtual_workspace.is_none() {
            command.current_dir(root);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("Could not start {}", Path::new(&program).display()))?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        log.capture(child.stderr.take().expect("piped stderr"));
        let (outgoing, queue) = mpsc::channel();
        let fs_out = outgoing.clone();
        let filesystem = Endpoint::new(move |params| {
            let _ =
                fs_out.send(json!({"jsonrpc":"2.0","method":"dotdir/filesystem","params":dotdir_extension_api::services::frame(params)}));
        });
        let git_scope = filesystem.git_scope.clone();
        let git_folder = root.to_owned();
        let aliases = (virtual_workspace.is_none()
            && command
                .get_args()
                .eq([dotdir_language_protocol::PROTOCOL, "serve"].map(std::ffi::OsStr::new)))
        .then(|| Arc::new(RwLock::new(typescript_alias::Aliases::default())));
        let outgoing_aliases = aliases.clone();
        let write_events = events.clone();
        std::thread::spawn(move || {
            let mut stream = BufWriter::new(stdin);
            for mut message in queue {
                if let Some(map) = &outgoing_aliases {
                    map.write().unwrap().outgoing(&mut message)
                }
                if extension_host && message["method"] == "initialize" {
                    *git_scope.lock().unwrap() = (
                        Some(git_folder.clone()),
                        message["params"]["initializationOptions"]["isTrusted"] == true,
                    );
                }
                if let Err(error) = write_message(&mut stream, &message) {
                    let _ = write_events.send(Event::Disconnected(error.to_string()));
                    break;
                }
            }
        });
        let fs_replies = Arc::downgrade(&filesystem);
        std::thread::spawn(move || {
            let mut stream = BufReader::new(stdout);
            loop {
                match read_message(&mut stream) {
                    Ok(mut message) => {
                        if let Some(map) = &aliases {
                            map.read().unwrap().incoming(&mut message)
                        }
                        if extension_host && message["method"] == "dotdir/filesystem" {
                            message["params"] = match dotdir_extension_api::services::decode(
                                message["params"].take(),
                            ) {
                                Ok(payload) => payload,
                                Err(error) => {
                                    let _ = events.send(Event::Disconnected(error.to_string()));
                                    break;
                                }
                            };
                            if fs_replies
                                .upgrade()
                                .is_some_and(|fs| fs.receive_result(&mut message["params"]))
                            {
                                continue;
                            }
                        }
                        if events.send(Event::Message(message)).is_err() {
                            break;
                        }
                    }
                    Err(error) => {
                        let _ = events.send(Event::Disconnected(error.to_string()));
                        break;
                    }
                }
            }
        });
        let prompt_tx = outgoing.clone();
        let prompts = crate::prompts::Host::new(move |event| {
            let _ = prompt_tx
                .send(json!({"jsonrpc":"2.0","method":"dotdir/promptEvent","params":event}));
        });
        Ok(Self {
            id,
            child,
            filesystem,
            window: {
                let tx = outgoing.clone();
                crate::extension_window::endpoint(move |event| {
                    let _ =
                        tx.send(json!({"jsonrpc":"2.0","method":"dotdir/window","params":dotdir_extension_api::services::frame(event)}));
                })
            },
            outgoing,
            receiver,
            documents: HashMap::new(),
            requests: client::Requests::new(),
            dependencies: HashMap::new(),
            projection_epoch: 0,
            standard_providers: None,
            sync: DocumentSync::default(),
            configuration: Value::Null,
            prepare_rename: false,
            pull_diagnostics: false,
            workspace_folders: Value::Null,
            settings_root: None,
            settings_fallback: None,
            excluded_settings: Vec::new(),
            log,
            commands,
            prompts,
            messages: Default::default(),
            progress: Default::default(),
            virtual_workspace,
        })
    }

    fn run(
        &mut self,
        project: &Project,
        options: Value,
        standard_lsp: bool,
        notify: &Notify,
    ) -> Result<()> {
        let root_uri = file_uri(&project.root).context("Invalid language server project path")?;
        let name = project
            .root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        self.settings_root = (project.detached.is_none() && self.virtual_workspace.is_none())
            .then(|| project.root.clone());
        self.settings_fallback = options["workspaceFallback"].as_object().cloned();
        self.excluded_settings =
            serde_json::from_value(options["excludedWorkspaceKeys"].clone()).unwrap_or_default();
        self.workspace_folders = if project.detached.is_none() {
            json!([{"uri": root_uri, "name": name}])
        } else {
            json!([])
        };
        let root_uri = project.detached.is_none().then_some(root_uri);
        if !standard_lsp && let Some(id) = options["extension"].as_str() {
            let dependencies = options["dependencies"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| p["extension"].as_str());
            let database = options["storage"]
                .as_str()
                .map(|base| std::path::Path::new(base).with_file_name(crate::state_db::FILENAME));
            self.window.authorize(
                true,
                options["isTrusted"] == true,
                database,
                std::iter::once(id).chain(dependencies).map(str::to_owned),
            );
        }
        let init = self.request(
            "initialize",
            json!({
                "clientInfo": {"name": "DotDir"},
                "processId": std::process::id(),
                "rootUri": root_uri,
                "workspaceFolders": self.workspace_folders,
                "initializationOptions": options,
                "capabilities": {
                    "general": {"positionEncodings": ["utf-16"]},
                    "workspace": {"configuration": true, "workspaceFolders": true,
                        "semanticTokens":{"refreshSupport":true},"inlayHint":{"refreshSupport":true},"fileOperations":{"willRename":true},
                        "diagnostics": {"refreshSupport": true}},
                    "textDocument": {
                        "semanticTokens":semantic_capabilities(),"inlayHint":{},
                        "codeAction":{"codeActionLiteralSupport":{"codeActionKind":{"valueSet":["quickfix","source","source.organizeImports","source.sortImports","source.removeUnusedImports"]}}},
                        "rename":{"prepareSupport":true,"prepareSupportDefaultBehavior":1},
                        "signatureHelp":{"contextSupport":true,"signatureInformation":{"activeParameterSupport":true,"parameterInformation":{"labelOffsetSupport":true}}},
                        "completion": {"contextSupport": true,"completionItem":{"snippetSupport":true,"documentationFormat":["markdown","plaintext"]}},
                        "definition": {"linkSupport": true},
                        "hover": {"contentFormat": ["markdown", "plaintext"]},
                        "diagnostic": {"dynamicRegistration": false}
                    }
                }
            }),
        )?;
        let mut waiting = Vec::new();
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        loop {
            let event = self
                .receiver
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .context("Timed out initializing language server")?;
            match event {
                Event::Message(message)
                    if message["id"].as_u64() == Some(init) && message.get("method").is_none() =>
                {
                    let response = response_result(message)?;
                    let capabilities = &response["capabilities"];
                    ensure!(
                        capabilities["positionEncoding"]
                            .as_str()
                            .unwrap_or("utf-16")
                            == "utf-16",
                        "Unsupported language server position encoding"
                    );
                    self.pull_diagnostics = capabilities["diagnosticProvider"].is_object();
                    self.sync = DocumentSync::from_capabilities(capabilities);
                    if standard_lsp {
                        self.prepare_rename =
                            capabilities["renameProvider"]["prepareProvider"] == true;
                        self.commands.write().unwrap().listens_for_rename =
                            capabilities["workspace"]["fileOperations"]["willRename"].is_object();
                        let providers = EditorProviders::standard(capabilities);
                        self.standard_providers = Some(providers);
                    }
                    break;
                }
                Event::Message(message) => self.handle_message(message, notify)?,
                Event::Disconnected(error) => bail!("{error}"),
                Event::Stop => return Ok(()),
                other => waiting.push(other),
            }
            ensure!(
                Instant::now() < deadline,
                "Timed out initializing language server"
            );
        }
        self.notify("initialized", json!({}))?;
        for event in waiting {
            self.handle_event(event, notify)?;
        }

        loop {
            match self.receiver.recv_timeout(Duration::from_millis(35)) {
                Ok(Event::Stop) => return self.shutdown(),
                Ok(event) => self.handle_event(event, notify)?,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            }
            self.flush_due()?;
            self.finish_messages()?;

            self.expire_requests();
            let now = Instant::now();
            ensure!(
                !self
                    .documents
                    .values()
                    .any(|doc| doc.ready_deadline.is_some_and(|deadline| now >= deadline)),
                "Timed out activating the language extension"
            );
        }
    }

    fn handle_event(&mut self, event: Event, notify: &Notify) -> Result<()> {
        match event {
            Event::PerformCodeAction(document, action) => {
                notify(Notice::PerformCodeAction {
                    session: self.id,
                    document,
                    action,
                });
            }
            Event::StandardConfiguration(values) => {
                if self.configuration != values {
                    self.configuration = values;
                    self.notify(
                        "workspace/didChangeConfiguration",
                        json!({"settings":self.configuration}),
                    )?;
                    self.refresh_inlays(notify);
                }
            }
            Event::UserConfiguration(values) => {
                self.notify("dotdir/userConfigurationChanged", values)?
            }
            Event::WorkspaceConfiguration(values) => {
                if self.standard_providers.is_none() {
                    self.notify("dotdir/configurationChanged", values)?;
                }
            }
            Event::RestorePanel(params) => self.notify("dotdir/restorePanel", params)?,
            Event::UriCallback(params) => self.notify("dotdir/uriCallback", params)?,
            Event::Activate => self.notify("dotdir/activate", Value::Null)?,
            Event::VirtualChanged(path) => {
                if self.standard_providers.is_some() {
                    self.notify(
                        "workspace/didChangeWatchedFiles",
                        json!({"changes":[{"uri":file_uri(&path),"type":2}]}),
                    )?;
                } else {
                    self.notify("dotdir/archiveChanged", json!({"uri": file_uri(&path)}))?;
                }
            }
            Event::Open {
                provider,
                id,
                uri,
                language,
                text,
            } => {
                let view = if let Some(provider) = provider {
                    self.projection_epoch += 1;
                    Some(projection::View::new(
                        provider,
                        uri.clone(),
                        &text,
                        self.settings_root.as_deref(),
                    )?)
                } else {
                    None
                };
                let uri = if view.is_some() {
                    format!("{uri}.tsx")
                } else {
                    uri
                };
                let wire = view.as_ref().map_or(&text, |v| &v.text);
                let projected = view.is_some();
                let language = if projected {
                    "typescriptreact"
                } else {
                    &language
                };
                if self.dependencies.remove(&uri).is_some()
                    && let Some(params) = self.sync.close(&uri)
                {
                    self.notify("textDocument/didClose", params)?;
                }
                // A server tracks documents by URI. Retire any older buffer
                // before opening its replacement, even if the editor still
                // holds references to the older buffer.
                if let Some(old) = self
                    .documents
                    .iter()
                    .find_map(|(&id, document)| (document.uri == uri).then_some(id))
                {
                    self.close_document(old)?;
                }
                if let Some(params) = self.sync.open(&uri, language, &wire.to_string()) {
                    self.notify("textDocument/didOpen", params)?;
                }
                self.documents.insert(
                    id,
                    TrackedDocument {
                        view,
                        uri,
                        text,
                        revision: 1,
                        pending: None,
                        due: Some(Instant::now()),
                        diagnostic: None,
                        ready_deadline: self
                            .standard_providers
                            .is_none()
                            .then(|| Instant::now() + ACTIVATION_TIMEOUT),
                    },
                );
                if let Some(providers) = &self.standard_providers {
                    notify(Notice::EditorProviders {
                        session: self.id,
                        document: id,
                        providers: if projected {
                            projection::capabilities(providers)
                        } else {
                            providers.clone()
                        },
                    });
                    notify(Notice::Ready {
                        session: self.id,
                        document: id,
                    });
                }
            }
            Event::Change {
                id,
                revision,
                text,
                history,
            } => {
                // Keep history operations separate from adjacent debounced typing.
                let history = history.filter(|_| self.standard_providers.is_none());
                if history.is_some() {
                    self.flush_document(id)?;
                }
                if let Some(document) = self.documents.get_mut(&id) {
                    if document.view.is_some() {
                        self.projection_epoch += 1;
                    }
                    document.pending = Some((revision, text));
                    document.due = Some(Instant::now() + DEBOUNCE);
                    if let Some(request) = document.diagnostic.take() {
                        self.requests.take(request);
                        self.notify("$/cancelRequest", json!({"id": request}))?;
                    }
                }
                if history.is_some() {
                    self.flush_history(id, history)?;
                }
            }
            Event::Flush(id) => self.flush_document(id)?,
            Event::Save(id) => {
                self.flush_document(id)?;
                if let Some(document) = self.documents.get_mut(&id) {
                    let uri = document.uri.clone();
                    document.due = Some(Instant::now());
                    if let Some(params) = self.sync.save(&uri, &document.text.to_string()) {
                        self.notify("textDocument/didSave", params)?;
                    }
                }
            }
            Event::Close(id) => {
                self.close_document(id)?;
            }
            Event::Committed(kind, uri) => {
                self.flush_pending_documents()?;
                let method = match kind {
                    FileChange::Create => "dotdir/didCreate",
                    FileChange::Delete => "dotdir/didDelete",
                };
                let id = self.request(method, json!({"files":[uri]}))?;
                self.requests
                    .insert(id, Instant::now() + REQUEST_TIMEOUT, Pending::FileRename);
            }
            Event::PrepareRename {
                method,
                files,
                reply,
            } => {
                self.flush_pending_documents()?;
                let baseline = self
                    .standard_providers
                    .is_some()
                    .then(|| native_edits::Baseline::capture(&self.documents));
                let method = if baseline.is_some() {
                    "workspace/willRenameFiles"
                } else {
                    method
                };
                let id = self.request(method, json!({"files":files}))?;
                self.requests.insert(
                    id,
                    Instant::now() + REQUEST_TIMEOUT,
                    Pending::PrepareRename(reply, baseline),
                );
            }
            Event::FilesRenamed { old_uri, new_uri } => {
                self.flush_pending_documents()?;
                if self.standard_providers.is_some() {
                    self.notify(
                        "workspace/didChangeWatchedFiles",
                        json!({"changes":[{"uri":old_uri,"type":3},{"uri":new_uri,"type":1}]}),
                    )?;
                    return Ok(());
                }
                let id = self.request(
                    "dotdir/didRenameFiles",
                    json!({"files":[{"oldUri":old_uri,"newUri":new_uri}]}),
                )?;
                self.requests
                    .insert(id, Instant::now() + REQUEST_TIMEOUT, Pending::FileRename);
            }
            Event::Query {
                id,
                method,
                params,
                reply,
            } => {
                if !reply.is_closed() && self.documents.contains_key(&id) {
                    if self.documents[&id].view.is_some()
                        || matches!(
                            method,
                            "textDocument/references"
                                | "textDocument/prepareRename"
                                | "textDocument/codeAction"
                                | "dotdir/performCodeAction"
                                | "dotdir/executeCommand"
                                | "dotdir/workspaceSymbols"
                                | "dotdir/renameSymbol"
                                | "textDocument/implementation"
                                | "textDocument/declaration"
                                | "textDocument/typeDefinition"
                        )
                    {
                        self.flush_pending_documents()?;
                    } else {
                        self.flush_document(id)?;
                    }
                    if self.documents[&id].view.is_some() {
                        self.sync_dependencies()?;
                    }
                    let mut params = params;
                    if method == "textDocument/definition"
                        && let Some(location) = self.documents[&id].import_definition(&params)
                    {
                        let _ = reply.try_send(Ok(location));
                        return Ok(());
                    }
                    let projection = self.documents[&id]
                        .view
                        .as_ref()
                        .map(|_| (id, method, self.projection_epoch));
                    if self.documents[&id]
                        .project_request(method, &mut params)
                        .is_none()
                    {
                        let _ = reply.try_send(Ok(Value::Null));
                        return Ok(());
                    }
                    let (method, native) = match (self.standard_providers.is_some(), method) {
                        (true, "textDocument/prepareRename") => {
                            if !self.prepare_rename {
                                let _ = reply.try_send(Ok(Value::Null));
                                return Ok(());
                            }
                            (
                                method,
                                Some(native_edits::Response::Prepare(
                                    self.documents[&id].text.clone(),
                                )),
                            )
                        }
                        (true, "textDocument/codeAction") => (
                            method,
                            Some(native_edits::Response::Actions(
                                native_edits::Baseline::capture(&self.documents),
                            )),
                        ),
                        (true, "dotdir/renameSymbol") => (
                            "textDocument/rename",
                            Some(native_edits::Response::Rename(
                                native_edits::Baseline::capture(&self.documents),
                            )),
                        ),
                        _ => (method, None),
                    };
                    let request = self.request(method, params)?;
                    self.requests.insert(
                        request,
                        Instant::now() + REQUEST_TIMEOUT,
                        Pending::Query {
                            document: id,
                            projection,
                            reply,
                            native,
                            command_document: matches!(
                                method,
                                "dotdir/executeCommand" | "dotdir/performCodeAction"
                            )
                            .then_some(id),
                        },
                    );
                }
            }
            Event::Message(message) => self.handle_message(message, notify)?,
            Event::Disconnected(error) => bail!("{error}"),
            Event::Stop => {}
        }
        Ok(())
    }

    fn flush_pending_documents(&mut self) -> Result<()> {
        let pending: Vec<_> = self
            .documents
            .iter()
            .filter(|(_, d)| d.pending.is_some())
            .map(|(&id, _)| id)
            .collect();
        for document in pending {
            self.flush_document(document)?;
        }
        Ok(())
    }

    fn close_document(&mut self, id: u64) -> Result<()> {
        let Some(document) = self.documents.remove(&id) else {
            return Ok(());
        };
        if document.view.is_some() {
            self.projection_epoch += 1;
        }
        // Replies for a closed document can no longer be applied, so cancel
        // them instead of waiting for the timeout.
        let pending = self
            .requests
            .iter()
            .filter_map(|(request, entry)| match &entry.pending {
                Pending::Diagnostic { document, .. } | Pending::Query { document, .. }
                    if *document == id =>
                {
                    Some(request)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        for request in pending {
            self.requests.take(request);
            self.notify("$/cancelRequest", json!({"id": request}))?;
        }
        if let Some(params) = self.sync.close(&document.uri) {
            self.notify("textDocument/didClose", params)?;
        }
        Ok(())
    }

    fn flush_document(&mut self, id: u64) -> Result<()> {
        self.flush_history(id, None)
    }

    fn flush_history(&mut self, id: u64, history: Option<&str>) -> Result<()> {
        let Some(document) = self.documents.get_mut(&id) else {
            return Ok(());
        };
        if let Some((revision, text)) = document.pending.take() {
            let change = if let Some(view) = &mut document.view {
                view.refresh(&text, &self.sync)?
            } else {
                self.sync.change(&document.text, &text)
            };
            document.text = text;
            document.revision = revision;
            if let Some(change) = change {
                let uri = document.uri.clone();
                let mut params = json!({
                    "textDocument": {"uri": uri, "version": revision}, "contentChanges": [change],
                });
                if let Some(action) = history {
                    params["dotdirHistory"] = json!(action);
                }
                self.notify("textDocument/didChange", params)?;
            }
        }
        Ok(())
    }

    fn flush_due(&mut self) -> Result<()> {
        let now = Instant::now();
        let due = self
            .documents
            .iter()
            .filter(|(_, doc)| doc.due.is_some_and(|due| due <= now))
            .map(|(&id, _)| id)
            .collect::<Vec<_>>();
        for id in due {
            self.flush_document(id)?;
            if self.documents[&id].view.is_some() {
                self.sync_dependencies()?;
            }
            let document = self.documents.get_mut(&id).expect("tracked document");
            document.due = None;
            if self.pull_diagnostics && document.diagnostic.is_none() {
                let uri = document.uri.clone();
                let revision = document.revision;
                let request = self.request(
                    "textDocument/diagnostic",
                    json!({"textDocument": {"uri": uri}}),
                )?;
                self.documents.get_mut(&id).unwrap().diagnostic = Some(request);
                self.requests.insert(
                    request,
                    now + REQUEST_TIMEOUT,
                    Pending::Diagnostic {
                        document: id,
                        revision,
                    },
                );
            }
        }
        Ok(())
    }

    fn expire_requests(&mut self) {
        let now = Instant::now();
        let epoch = self.projection_epoch;
        let expired = self.requests.expire_by(|_, entry| {
            entry.deadline <= now
                || matches!(&entry.pending, Pending::Query { reply, .. } if reply.is_closed())
                || matches!(
                    &entry.pending,
                    Pending::Query { projection: Some((_, _, at)), .. } if *at != epoch
                )
        });
        for (id, entry) in expired {
            match entry.pending {
                Pending::PrepareRename(..) => {
                    self.log.error("Timed out synchronizing before file move")
                }
                Pending::FileRename => self.log.error("Import update timed out"),
                Pending::Query {
                    reply, projection, ..
                } => {
                    if projection.is_some_and(|(_, _, epoch)| epoch != self.projection_epoch) {
                        let _ = reply.try_send(Ok(Value::Null));
                    } else {
                        let _ = reply.try_send(Err(anyhow!("Language server request timed out")));
                    }
                }
                Pending::Diagnostic { document, .. } => {
                    if let Some(document) = self.documents.get_mut(&document) {
                        document.diagnostic = None;
                    }
                }
            }
            let _ = self.notify("$/cancelRequest", json!({"id": id}));
        }
    }

    fn command_edit_origin(&self, params: &Value) -> Option<(u64, i32)> {
        let request = params["command"].as_u64()?;
        let entry = self.requests.get(request)?;
        let Pending::Query {
            command_document: Some(id),
            ..
        } = &entry.pending
        else {
            return None;
        };
        let doc = self.documents.get(id)?;
        let revision = doc.pending.as_ref().map_or(doc.revision, |(next, _)| *next);
        (params["uri"].as_str() == Some(doc.uri.as_str())
            && params["version"].as_i64() == Some(i64::from(revision)))
        .then_some((*id, revision))
    }

    fn refresh_inlays(&mut self, notify: &Notify) {
        if let Some(providers) = self.standard_providers.as_mut()
            && providers.inlay_hints
        {
            providers.inlay_generation += 1;
            for &document in self.documents.keys() {
                notify(Notice::EditorProviders {
                    session: self.id,
                    document,
                    providers: providers.clone(),
                });
            }
        }
    }

    fn handle_message(&mut self, message: Value, notify: &Notify) -> Result<()> {
        if let Some(method) = message["method"].as_str() {
            if !allows_host_method(
                self.window.is_adapter(),
                self.virtual_workspace.is_some(),
                method,
            ) {
                self.respond_error(&message["id"], -32601, "Host service unavailable")?;
                return Ok(());
            }
            match method {
                "dotdir/updateUserConfiguration" if self.standard_providers.is_none() => {
                    match serde_json::from_value(message["params"].clone()) {
                        Ok(update) => {
                            let outgoing = self.outgoing.clone();
                            let id = message["id"].clone();
                            notify(Notice::UserConfiguration {
                                session: self.id,
                                update,
                                respond: Box::new(move |result| {
                                    let _ = outgoing
                                        .send(json!({"jsonrpc":"2.0", "id":id, "result":result}));
                                }),
                            });
                        }
                        Err(error) => self.respond(&message, json!({"error":error.to_string()}))?,
                    }
                }
                "dotdir/updateConfiguration" => {
                    let result = match serde_json::from_value::<crate::project_settings::Update>(
                        message["params"].clone(),
                    ) {
                        Ok(update) => update.reply(
                            self.settings_root.as_deref(),
                            self.settings_fallback.as_ref(),
                            &self.excluded_settings,
                        ),
                        Err(error) => json!({"error":error.to_string()}),
                    };
                    self.respond(&message, result)?;
                }
                "dotdir/archiveFile" if !message["id"].is_null() => {
                    if let Some(remote) = self
                        .virtual_workspace
                        .as_ref()
                        .and_then(|w| w.remote.as_ref())
                    {
                        return remote.request(message, self.outgoing.clone());
                    }
                    let result = self
                        .virtual_workspace
                        .as_ref()
                        .context("No virtual workspace")
                        .and_then(|workspace| workspace.serve(&message["params"]));
                    match result {
                        Ok(value) => self.respond(&message, value)?,
                        Err(error) => {
                            self.respond_error(&message["id"], -32000, format!("{error:#}"))?
                        }
                    }
                }
                "dotdir/filesystem" => notify(Notice::Filesystem {
                    endpoint: self.filesystem.clone(),
                    message: message["params"].clone(),
                }),
                "dotdir/workspaceEdit" => {
                    let params = &message["params"];
                    let origin = if params["rename"].as_u64().is_some_and(|id| {
                        self.requests
                            .get(id)
                            .is_some_and(|entry| matches!(entry.pending, Pending::FileRename))
                    }) {
                        Some(WorkspaceEditOrigin::FileRename)
                    } else {
                        self.command_edit_origin(params)
                            .map(|(document, revision)| WorkspaceEditOrigin::Command {
                                document,
                                revision,
                            })
                    };
                    if let Some(origin) = origin
                        && let Ok(files) = serde_json::from_value(params["files"].clone())
                    {
                        let outgoing = self.outgoing.clone();
                        let id = message["id"].clone();
                        notify(Notice::WorkspaceEdit {
                            origin,
                            session: self.id,
                            files,
                            respond: Box::new(move |result| {
                                let _ = outgoing
                                    .send(json!({"jsonrpc":"2.0", "id":id, "result":result}));
                            }),
                        });
                    } else {
                        self.respond(
                            &message,
                            json!({"error":"The command or source document changed"}),
                        )?;
                    }
                }
                "dotdir/editorEdit" => {
                    let params = &message["params"];
                    if let Some((document, revision)) = self.command_edit_origin(params)
                        && let Ok(edits) = serde_json::from_value(params["edits"].clone())
                    {
                        let outgoing = self.outgoing.clone();
                        let id = message["id"].clone();
                        notify(Notice::EditorEdit {
                            document,
                            session: self.id,
                            revision,
                            edits,
                            respond: Box::new(move |accepted| {
                                let _ = outgoing
                                    .send(json!({"jsonrpc":"2.0","id":id,"result":accepted}));
                            }),
                        });
                    } else {
                        self.respond(&message, json!(false))?;
                    }
                }
                "dotdir/showVirtualDocument" => {
                    if let Ok(document) =
                        serde_json::from_value::<VirtualDocument>(message["params"].clone())
                        && let Some((&source, _)) = self
                            .documents
                            .iter()
                            .find(|(_, doc)| doc.uri == document.source)
                    {
                        let outgoing = self.outgoing.clone();
                        let id = message["id"].clone();
                        let subscription = VirtualSubscription {
                            session: self.id,
                            view: document.view,
                            outgoing: outgoing.clone(),
                        };
                        notify(Notice::ShowVirtualDocument {
                            source,
                            document,
                            subscription,
                            respond: Box::new(move |column| {
                                let _ =
                                    outgoing.send(json!({"jsonrpc":"2.0","id":id,"result":column}));
                            }),
                        });
                    } else {
                        self.respond(&message, Value::Null)?;
                    }
                }
                "dotdir/virtualDocumentChanged" => {
                    let params = &message["params"];
                    if let (Some(view), Some(text)) =
                        (params["view"].as_u64(), params["text"].as_str())
                    {
                        notify(Notice::VirtualDocumentChanged {
                            session: self.id,
                            view,
                            text: text.into(),
                        });
                    }
                }
                "dotdir/window" => {
                    let mut event =
                        dotdir_extension_api::services::decode(message["params"].clone())?;
                    if let crate::extension_window::Event::Status {
                        value: Some(item), ..
                    } = &mut event
                    {
                        item.session = Some(self.id);
                    }
                    if let crate::extension_window::Event::Storage {
                        id,
                        extension,
                        data,
                    } = &event
                    {
                        crate::extension_storage::serve(&self.window, *id, extension, data);
                    } else {
                        notify(Notice::Window(Arc::downgrade(&self.window), event));
                    }
                }
                "dotdir/progress" => {
                    let outgoing = self.outgoing.clone();
                    if let Some(task) = self.progress.receive(serde_json::from_value(message["params"].clone())?, move |id| {
                        let _ = outgoing.send(json!({"jsonrpc":"2.0","method":"dotdir/cancelProgress","params":{"id":id}}));
                    }) {
                        notify(Notice::Progress(task));
                    }
                }
                "dotdir/showMessage" => {
                    let request: MessageRequest =
                        serde_json::from_value(message["params"].clone())?;
                    request.log_to(&self.log);
                    notify(Notice::Notification(self.messages.open(request)));
                }
                "dotdir/prompt" => {
                    if let Some(update) = self
                        .prompts
                        .receive(serde_json::from_value(message["params"].clone())?)
                    {
                        notify(Notice::Prompt(update));
                    }
                }
                "dotdir/editorProviders" => {
                    let params = &message["params"];
                    if let Some((&document, _)) = self
                        .documents
                        .iter()
                        .find(|(_, doc)| Some(doc.uri.as_str()) == params["uri"].as_str())
                    {
                        if let Ok(providers) = serde_json::from_value(params.clone()) {
                            notify(Notice::EditorProviders {
                                session: self.id,
                                document,
                                providers,
                            });
                        }
                    }
                }
                "dotdir/setContext" => {
                    if let Some(key) = message["params"]["key"].as_str() {
                        let mut state = self.commands.write().unwrap();
                        if let Some(value) = message["params"].get("value").filter(|v| !v.is_null())
                        {
                            state.context.insert(key.into(), value.clone());
                        } else {
                            state.context.remove(key);
                        }
                        drop(state);
                        notify(Notice::CommandsChanged);
                    }
                }
                "dotdir/renameListener" => {
                    let mut state = self.commands.write().unwrap();
                    state.listens_for_rename = message["params"]["active"] == true;
                    state.creates = message["params"]["create"] == true;
                    state.deletes = message["params"]["delete"] == true;
                }
                "dotdir/commandsChanged" => {
                    if let Ok(commands) =
                        serde_json::from_value(message["params"]["commands"].clone())
                    {
                        self.commands.write().unwrap().ids = commands;
                        notify(Notice::CommandsChanged);
                    }
                }
                "dotdir/documentReady" => {
                    if let Some((&document, tracked)) =
                        self.documents.iter_mut().find(|(_, tracked)| {
                            tracked.ready_deadline.is_some()
                                && Some(tracked.uri.as_str()) == message["params"]["uri"].as_str()
                        })
                    {
                        tracked.ready_deadline = None;
                        self.log.append("Language client ready");
                        notify(Notice::Ready {
                            session: self.id,
                            document,
                        });
                    }
                }
                "dotdir/activationFailed" => {
                    return Err(vscode::host_error(
                        message["params"]["message"]
                            .as_str()
                            .unwrap_or("Extension activation failed"),
                        message["params"]["stack"].as_str(),
                    ));
                }
                "window/logMessage" => {
                    let params = &message["params"];
                    if let Some(message) = params["message"].as_str() {
                        if params["type"].as_u64() == Some(1) {
                            self.log.error(message);
                        } else {
                            self.log.append(message);
                        }
                    }
                }
                "workspace/configuration" => {
                    let values = message["params"]["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|item| {
                            item["section"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .map_or(&self.configuration, |section| {
                                    section
                                        .split('.')
                                        .fold(&self.configuration, |v, key| &v[key])
                                })
                                .clone()
                        })
                        .collect();
                    self.respond(&message, Value::Array(values))?;
                }
                // StandardConfiguration already sends changes for every section.
                "client/registerCapability"
                    if message["params"]["registrations"]
                        .as_array()
                        .is_some_and(|rs| {
                            !rs.is_empty()
                                && rs
                                    .iter()
                                    .all(|r| r["method"] == "workspace/didChangeConfiguration")
                        }) =>
                {
                    self.respond(&message, Value::Null)?
                }
                "workspace/workspaceFolders" => {
                    self.respond(&message, self.workspace_folders.clone())?
                }
                "workspace/inlayHint/refresh" => {
                    self.refresh_inlays(notify);
                    self.respond(&message, Value::Null)?;
                }
                "workspace/semanticTokens/refresh" => {
                    if let Some(providers) = self.standard_providers.as_mut()
                        && providers.semantic_tokens.is_some()
                    {
                        providers.semantic_generation += 1;
                        for &document in self.documents.keys() {
                            notify(Notice::EditorProviders {
                                session: self.id,
                                document,
                                providers: providers.clone(),
                            });
                        }
                    }
                    self.respond(&message, Value::Null)?;
                }
                "workspace/diagnostic/refresh" => {
                    for document in self.documents.values_mut() {
                        document.due = Some(Instant::now() + DEBOUNCE);
                    }
                    self.respond(&message, Value::Null)?;
                }
                "textDocument/publishDiagnostics" => {
                    if !self.pull_diagnostics {
                        let params = serde_json::from_value::<lsp_types::PublishDiagnosticsParams>(
                            message["params"].clone(),
                        )?;
                        let key = document_key(params.uri.as_str());
                        if let Some((&id, document)) =
                            self.documents.iter().find(|(_, doc)| doc.uri == key)
                            && document.pending.is_none()
                            && params.version.is_none_or(|v| v == document.revision)
                        {
                            send_diagnostics(
                                notify,
                                self.id,
                                id,
                                document,
                                document.revision,
                                params.diagnostics,
                            );
                        }
                    }
                }
                _ if !message["id"].is_null() => self.respond_error(
                    &message["id"],
                    -32601,
                    format!("DotDir does not support {method}"),
                )?,
                _ => {}
            }
            return Ok(());
        }
        if let Some(request) = message["id"].as_u64()
            && let Some(entry) = self.requests.take(request)
        {
            let result = response_result(message);
            match entry.pending {
                Pending::PrepareRename(reply, baseline) => {
                    match result.and_then(|value| {
                        let value = match baseline {
                            Some(_) if value.is_null() || value == json!({}) => json!([]),
                            Some(base) => base.edits(value)?,
                            None => value,
                        };
                        Ok(serde_json::from_value::<Vec<vscode::WorkspaceTextEdit>>(
                            value,
                        )?)
                    }) {
                        Ok(files) if !files.is_empty() => {
                            let _ = reply.ready.send(MovePreparation::Edits(PreparedRename {
                                root: reply.root,
                                files,
                            }));
                        }
                        Ok(_) => {}
                        Err(error) => self
                            .log
                            .error(&format!("Could not prepare import updates: {error:#}")),
                    }
                }
                Pending::FileRename => {
                    if let Err(error) = result {
                        self.log.error(&format!("Import update failed: {error:#}"));
                    }
                }
                Pending::Query {
                    reply,
                    native,
                    projection,
                    ..
                } => {
                    let result = if let Some((id, method, epoch)) = projection {
                        result.and_then(|value| self.project_reply(id, method, epoch, value))
                    } else {
                        result
                    };
                    let result = if let Some(adapter) = native {
                        result.and_then(|value| adapter.convert(value))
                    } else {
                        result
                    };
                    let _ = reply.try_send(result);
                }
                Pending::Diagnostic {
                    document: id,
                    revision,
                } => {
                    if let Some(document) = self.documents.get_mut(&id) {
                        document.diagnostic = None;
                        if document.pending.is_none()
                            && document.revision == revision
                            && let Ok(report) = result
                            && let Some(items) = report.get("items").cloned()
                            && let Ok(items) = serde_json::from_value::<Vec<Diagnostic>>(items)
                        {
                            send_diagnostics(notify, self.id, id, document, revision, items);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn finish_messages(&mut self) -> Result<()> {
        if !self.window.waiting_for_path()
            && self.messages.is_empty()
            && !self.prompts.is_open()
            && self.progress.is_empty()
        {
            return Ok(());
        }
        let now = Instant::now();
        let mut blocked = self.messages.waiting_on_activation()
            || self.prompts.activating()
            || self.progress.activating();
        for (id, entry) in self.requests.iter_mut() {
            if self.messages.waiting_on_command(id)
                || self.prompts.waiting(id)
                || self.window.waiting_for_path()
                || self.progress.waiting(id)
            {
                entry.deadline = now + REQUEST_TIMEOUT;
                blocked = true;
            }
        }
        // didOpen runs on the same JS dispatch queue as the awaiting command.
        if blocked {
            for doc in self.documents.values_mut() {
                if let Some(deadline) = &mut doc.ready_deadline {
                    *deadline = now + ACTIVATION_TIMEOUT;
                }
            }
        }
        for (id, choice) in self.messages.take_answers() {
            self.notify("dotdir/messageChoice", json!({"id":id,"choice":choice}))?;
        }
        Ok(())
    }

    fn request(&mut self, method: &str, mut params: Value) -> Result<u64> {
        // Normalize after initialization, even for queries queued during startup.
        // VS Code hosts do this per registered completion provider in JS.
        if method == "textDocument/completion"
            && let Some(providers) = &self.standard_providers
        {
            providers.normalize_completion(&mut params);
        }
        let id = self.requests.next_id();
        self.write(client::request(id, method, params))?;
        Ok(id)
    }

    fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.write(client::notification(method, params))
    }

    fn respond(&self, message: &Value, result: Value) -> Result<()> {
        if let Some(response) = client::response(&message["id"], result) {
            self.write(response)?;
        }
        Ok(())
    }

    fn respond_error(&self, id: &Value, code: i64, message: impl Into<String>) -> Result<()> {
        if let Some(response) = client::error_response(id, code, message) {
            self.write(response)?;
        }
        Ok(())
    }

    fn write(&self, message: Value) -> Result<()> {
        self.outgoing
            .send(message)
            .map_err(|_| anyhow!("Language server disconnected"))
    }

    fn shutdown(&mut self) -> Result<()> {
        // Parameterless LSP methods omit params. tsrs rejects explicit null.
        let id = self.requests.next_id();
        if self
            .write(client::request_without_params(id, "shutdown"))
            .is_ok()
        {
            let deadline = Instant::now() + Duration::from_millis(700);
            while let Ok(event) = self
                .receiver
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                if matches!(event, Event::Message(ref msg) if msg["id"].as_u64() == Some(id) && msg.get("method").is_none())
                {
                    let _ = self.write(client::notification_without_params("exit"));
                    for _ in 0..20 {
                        if self.child.try_wait()?.is_some() {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    break;
                }
                if Instant::now() >= deadline {
                    break;
                }
            }
        }
        Ok(())
    }
}

fn send_diagnostics(
    notify: &Notify,
    session: u64,
    id: u64,
    document: &TrackedDocument,
    revision: i32,
    mut items: Vec<Diagnostic>,
) {
    document.map_diagnostics(&mut items);
    for item in &mut items {
        item.range = editor_range(&document.text, item.range);
    }
    // The editor builds its sorted range index in this order.
    items.sort_by_key(|item| (item.range.start.line, item.range.start.character));
    notify(Notice::Diagnostics {
        session,
        document: id,
        revision,
        items,
    });
}

fn response_result(mut message: Value) -> Result<Value> {
    if let Some(error) = message.get("error") {
        return Err(vscode::host_error(
            error["message"]
                .as_str()
                .unwrap_or("Language server request failed"),
            error["data"]["stack"].as_str(),
        ));
    }
    Ok(message["result"].take())
}

use dotdir_lsp_client as client;
use dotdir_lsp_client::{read_message, write_message};

#[cfg(test)]
mod tests;
