#[cfg(test)]
mod astro;
mod bundled;
pub(crate) mod command;
pub(crate) mod command_files;
#[cfg(test)]
mod components;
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
        let active = self.sessions.get(&key).cloned();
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
                    .is_some_and(|b| !b.closed.get() && b.revision() == revision),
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

fn incremental_change(old: &Rope, new: &Rope) -> Option<Value> {
    let prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    if prefix == old.len() && prefix == new.len() {
        return None;
    }
    let mut prefix = old.char_to_byte_idx(old.byte_to_char_idx(prefix));
    if splits_crlf(old, prefix) || splits_crlf(new, prefix) {
        prefix -= 1;
    }
    let suffix = old
        .bytes_at(old.len())
        .reversed()
        .zip(new.bytes_at(new.len()).reversed())
        .take(old.len().min(new.len()) - prefix)
        .take_while(|(a, b)| a == b)
        .count();
    let old_end = old.len() - suffix;
    let mut old_boundary = old.char_to_byte_idx(old.byte_to_char_idx(old_end));
    if old_boundary < old_end {
        old_boundary = old.char_to_byte_idx(old.byte_to_char_idx(old_end) + 1);
    }
    let mut new_end = new.len() - (old.len() - old_boundary);
    if splits_crlf(old, old_boundary) || splits_crlf(new, new_end) {
        old_boundary += 1;
        new_end += 1;
    }
    Some(json!({
        "range": Range::new(wire_position(old, prefix), wire_position(old, old_boundary)),
        "text": new.slice(prefix..new_end).to_string(),
    }))
}

fn splits_crlf(text: &Rope, byte: usize) -> bool {
    byte > 0 && byte < text.len() && text.byte(byte - 1) == b'\r' && text.byte(byte) == b'\n'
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
    next_request: u64,
    documents: HashMap<u64, TrackedDocument>,
    requests: HashMap<u64, (Instant, Pending)>,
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
            next_request: 1,
            documents: HashMap::new(),
            requests: HashMap::new(),
            dependencies: HashMap::new(),
            projection_epoch: 0,
            standard_providers: None,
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
                if self.dependencies.remove(&uri).is_some() {
                    self.notify("textDocument/didClose", json!({"textDocument":{"uri":uri}}))?;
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
                self.notify("textDocument/didOpen", json!({
                    "textDocument": {"uri": uri, "languageId": language, "version": 1, "text": wire.to_string()},
                }))?;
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
                        self.requests.remove(&request);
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
                    self.notify(
                        "textDocument/didSave",
                        json!({"textDocument": {"uri": uri}}),
                    )?;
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
                    .insert(id, (Instant::now() + REQUEST_TIMEOUT, Pending::FileRename));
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
                    (
                        Instant::now() + REQUEST_TIMEOUT,
                        Pending::PrepareRename(reply, baseline),
                    ),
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
                    .insert(id, (Instant::now() + REQUEST_TIMEOUT, Pending::FileRename));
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
                        (
                            Instant::now() + REQUEST_TIMEOUT,
                            Pending::Query {
                                projection,
                                reply,
                                native,
                                command_document: matches!(
                                    method,
                                    "dotdir/executeCommand" | "dotdir/performCodeAction"
                                )
                                .then_some(id),
                            },
                        ),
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
        if let Some(request) = document.diagnostic {
            self.requests.remove(&request);
            self.notify("$/cancelRequest", json!({"id": request}))?;
        }
        self.notify(
            "textDocument/didClose",
            json!({"textDocument": {"uri": document.uri}}),
        )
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
                Some(view.refresh(&text)?)
            } else {
                incremental_change(&document.text, &text)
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
                    (
                        now + REQUEST_TIMEOUT,
                        Pending::Diagnostic {
                            document: id,
                            revision,
                        },
                    ),
                );
            }
        }
        Ok(())
    }

    fn expire_requests(&mut self) {
        let now = Instant::now();
        let expired = self
            .requests
            .iter()
            .filter_map(|(&id, (deadline, pending))| {
                ((*deadline <= now)
                    || matches!(pending, Pending::Query {reply,..} if reply.is_closed()) || matches!(pending,Pending::Query{projection:Some((_,_,epoch)),..} if *epoch!=self.projection_epoch))
                .then_some(id)
            })
            .collect::<Vec<_>>();
        for id in expired {
            if let Some((_, pending)) = self.requests.remove(&id) {
                match pending {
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
                            let _ =
                                reply.try_send(Err(anyhow!("Language server request timed out")));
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
    }

    fn command_edit_origin(&self, params: &Value) -> Option<(u64, i32)> {
        let request = params["command"].as_u64()?;
        let (
            _,
            Pending::Query {
                command_document: Some(id),
                ..
            },
        ) = self.requests.get(&request)?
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
                if !message["id"].is_null() {
                    self.write(json!({"jsonrpc":"2.0","id":message["id"],"error":{"code":-32601,"message":"Host service unavailable"}}))?;
                }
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
                                    let _ = outgoing.send(json!({"jsonrpc":"2.0", "id":id, "result":result}));
                                }),
                            });
                        }
                        Err(error) => self.respond(&message,json!({"error":error.to_string()}))?,
                    }
                }
                "dotdir/updateConfiguration" => {
                    let result = match serde_json::from_value::<crate::project_settings::Update>(message["params"].clone()) {
                        Ok(update) => update.reply(self.settings_root.as_deref(), self.settings_fallback.as_ref(), &self.excluded_settings),
                        Err(error) => json!({"error":error.to_string()}),
                    };
                    self.respond(&message,result)?;
                }
                "dotdir/archiveFile" if !message["id"].is_null() => {
                    if let Some(remote)=self.virtual_workspace.as_ref().and_then(|w|w.remote.as_ref()){
                        return remote.request(message,self.outgoing.clone())
                    }
                    let result = self.virtual_workspace.as_ref().context("No virtual workspace")
                        .and_then(|workspace| workspace.serve(&message["params"]));
                    match result {
                        Ok(value) => self.respond(&message, value)?,
                        Err(error) => self.write(json!({"jsonrpc":"2.0", "id":message["id"],
                            "error":{"code":-32000, "message":format!("{error:#}")}}))?,
                    }
                }
                "dotdir/filesystem" => notify(Notice::Filesystem {endpoint: self.filesystem.clone(), message: message["params"].clone()}),
                "dotdir/workspaceEdit" => {
                    let params = &message["params"];
                    let origin = if params["rename"].as_u64().is_some_and(|id| matches!(self.requests.get(&id), Some((_, Pending::FileRename)))) {
                        Some(WorkspaceEditOrigin::FileRename)
                    } else {
                        self.command_edit_origin(params).map(|(document, revision)| WorkspaceEditOrigin::Command { document, revision })
                    };
                    if let Some(origin) = origin
                        && let Ok(files) = serde_json::from_value(params["files"].clone())
                    {
                        let outgoing = self.outgoing.clone();
                        let id = message["id"].clone();
                        notify(Notice::WorkspaceEdit { origin, session: self.id, files,
                            respond: Box::new(move |result| {
                                let _ = outgoing.send(json!({"jsonrpc":"2.0", "id":id, "result":result}));
                            })
                        });
                    } else {
                        self.respond(&message, json!({"error":"The command or source document changed"}))?;
                    }
                }
                "dotdir/editorEdit" => {
                    let params=&message["params"];
                    if let Some((document, revision)) = self.command_edit_origin(params)
                        && let Ok(edits)=serde_json::from_value(params["edits"].clone()) {
                        let outgoing=self.outgoing.clone();
                        let id=message["id"].clone();
                        notify(Notice::EditorEdit { document,session:self.id, revision,edits,
                            respond:Box::new(move |accepted| {let _=outgoing.send(json!({"jsonrpc":"2.0","id":id,"result":accepted}));})
                        });
                    } else {self.respond(&message,json!(false))?;}
                }
                "dotdir/showVirtualDocument" => {
                    if let Ok(document) = serde_json::from_value::<VirtualDocument>(message["params"].clone())
                        && let Some((&source, _)) = self.documents.iter().find(|(_, doc)| doc.uri == document.source)
                    {
                        let outgoing = self.outgoing.clone();
                        let id = message["id"].clone();
                        let subscription = VirtualSubscription {session: self.id, view: document.view, outgoing: outgoing.clone()};
                        notify(Notice::ShowVirtualDocument { source, document, subscription, respond: Box::new(move |column| {
                            let _ = outgoing.send(json!({"jsonrpc":"2.0","id":id,"result":column}));
                        })});
                    } else { self.respond(&message, Value::Null)?; }
                }
                "dotdir/virtualDocumentChanged" => {
                    let params = &message["params"];
                    if let (Some(view), Some(text)) = (params["view"].as_u64(), params["text"].as_str()) {
                        notify(Notice::VirtualDocumentChanged { session: self.id, view, text: text.into() });
                    }
                }
                "dotdir/window" => {
                    let mut event = dotdir_extension_api::services::decode(message["params"].clone())?;
                    if let crate::extension_window::Event::Status {value:Some(item),..} = &mut event {
                        item.session = Some(self.id);
                    }
                    if let crate::extension_window::Event::Storage { id, extension, data } = &event {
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
                    let request: MessageRequest = serde_json::from_value(message["params"].clone())?;
                    request.log_to(&self.log);
                    notify(Notice::Notification(self.messages.open(request)));
                }
                "dotdir/prompt" => {
                    if let Some(update)=self.prompts.receive(serde_json::from_value(message["params"].clone())?) {
                        notify(Notice::Prompt(update));
                    }
                }
                "dotdir/editorProviders" => {
                    let params = &message["params"];
                    if let Some((&document, _)) = self.documents.iter().find(|(_, doc)| Some(doc.uri.as_str()) == params["uri"].as_str()) {
                        if let Ok(providers) = serde_json::from_value(params.clone()) {
                            notify(Notice::EditorProviders { session: self.id, document, providers });
                        }
                    }
                }
                "dotdir/setContext" => {
                    if let Some(key)=message["params"]["key"].as_str() {
                        let mut state=self.commands.write().unwrap();
                        if let Some(value)=message["params"].get("value").filter(|v|!v.is_null()) {
                            state.context.insert(key.into(),value.clone());
                        } else { state.context.remove(key); }
                        drop(state);
                        notify(Notice::CommandsChanged);
                    }
                }
                "dotdir/renameListener" => {
                    let mut state=self.commands.write().unwrap();
                    state.listens_for_rename=message["params"]["active"]==true;
                    state.creates=message["params"]["create"]==true;
                    state.deletes=message["params"]["delete"]==true;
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
                    if let Some((&document, tracked)) = self.documents.iter_mut().find(|(_, tracked)| {
                        tracked.ready_deadline.is_some() && Some(tracked.uri.as_str()) == message["params"]["uri"].as_str()
                    }) {
                        tracked.ready_deadline = None;
                        self.log.append("Language client ready");
                        notify(Notice::Ready { session: self.id, document });
                    }
                }
                "dotdir/activationFailed" => {
                    return Err(vscode::host_error(
                        message["params"]["message"].as_str().unwrap_or("Extension activation failed"),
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
                    let values=message["params"]["items"].as_array().into_iter().flatten().map(|item|{
                        item["section"].as_str().filter(|s|!s.is_empty()).map_or(&self.configuration,|section|section.split('.').fold(&self.configuration,|v,key|&v[key])).clone()
                    }).collect();
                    self.respond(&message,Value::Array(values))?;
                }
                // StandardConfiguration already sends changes for every section.
                "client/registerCapability" if message["params"]["registrations"].as_array().is_some_and(|rs|!rs.is_empty() && rs.iter().all(|r|r["method"]=="workspace/didChangeConfiguration"))=>self.respond(&message,Value::Null)?,
                "workspace/workspaceFolders" => self.respond(&message, self.workspace_folders.clone())?,
                "workspace/inlayHint/refresh"=>{self.refresh_inlays(notify);self.respond(&message,Value::Null)?;}
                "workspace/semanticTokens/refresh" => {
                    if let Some(providers)=self.standard_providers.as_mut()
                        && providers.semantic_tokens.is_some() {
                        providers.semantic_generation+=1;
                        for &document in self.documents.keys() {
                            notify(Notice::EditorProviders {session:self.id,document,providers:providers.clone()});
                        }
                    }
                    self.respond(&message,Value::Null)?;
                }
                "workspace/diagnostic/refresh" => {
                    for document in self.documents.values_mut() {
                        document.due = Some(Instant::now() + DEBOUNCE);
                    }
                    self.respond(&message, Value::Null)?;
                }
                "textDocument/publishDiagnostics" => {
                    if !self.pull_diagnostics {
                        let params = serde_json::from_value::<lsp_types::PublishDiagnosticsParams>(message["params"].clone())?;
                        let key = document_key(params.uri.as_str());
                        if let Some((&id, document)) = self.documents.iter().find(|(_, doc)| doc.uri == key)
                            && document.pending.is_none() && params.version.is_none_or(|v| v == document.revision)
                        {
                            send_diagnostics(notify, self.id, id, document, document.revision, params.diagnostics);
                        }
                    }
                }
                _ if !message["id"].is_null() => self.write(json!({
                    "jsonrpc":"2.0", "id": message["id"],
                    "error": {"code": -32601, "message": format!("DotDir does not support {method}")},
                }))?,
                _ => {}
            }
            return Ok(());
        }
        if let Some(request) = message["id"].as_u64()
            && let Some((_, pending)) = self.requests.remove(&request)
        {
            let result = response_result(message);
            match pending {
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
        for (&id, (deadline, _)) in &mut self.requests {
            if self.messages.waiting_on_command(id)
                || self.prompts.waiting(id)
                || self.window.waiting_for_path()
                || self.progress.waiting(id)
            {
                *deadline = now + REQUEST_TIMEOUT;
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
        let id = self.next_request;
        self.next_request += 1;
        self.write(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        Ok(id)
    }

    fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.write(json!({"jsonrpc": "2.0", "method": method, "params": params}))
    }

    fn respond(&self, message: &Value, result: Value) -> Result<()> {
        if !message["id"].is_null() {
            self.write(json!({"jsonrpc": "2.0", "id": message["id"], "result": result}))?;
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
        let id = self.next_request;
        self.next_request += 1;
        if self
            .write(json!({"jsonrpc":"2.0","id":id,"method":"shutdown"}))
            .is_ok()
        {
            let deadline = Instant::now() + Duration::from_millis(700);
            while let Ok(event) = self
                .receiver
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                if matches!(event, Event::Message(ref msg) if msg["id"].as_u64() == Some(id) && msg.get("method").is_none())
                {
                    let _ = self.write(json!({"jsonrpc":"2.0","method":"exit"}));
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

use dotdir_language_protocol::{read_message, write_message};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vscode::PrepareWorkspaceEdit;
    use std::fs;

    #[test]
    fn document_keys_decode_file_escapes_once() {
        let path = std::env::temp_dir().join("[...path] %5B.astro.tsx");
        let key = file_uri(&path).unwrap();
        let escaped = key.replace('[', "%5b").replace(']', "%5D");
        assert_eq!(document_key(&escaped), key);
        for uri in ["git:///a%5Bb%5D", "file:///a%5Bb%5D?revision=1"] {
            assert_eq!(document_key(uri), uri);
        }
    }

    #[test]
    fn edit_ranges_use_utf16_and_keep_crlf_boundaries() {
        let old = Rope::from("const s = '😀x';\r\nconst s2 = 'α';\r\n");
        let new = Rope::from("const s = '😀y';\r\nconst s2 = 'α';\r\n");
        let change = incremental_change(&old, &new).unwrap();
        assert_eq!(
            change,
            json!({"range":{"start":{"line":0,"character":13},"end":{"line":0,"character":14}}, "text":"y"})
        );
        assert_eq!(
            editor_position(&old, Position::new(0, 13)),
            Position::new(0, 12)
        );
        let change = incremental_change(&Rope::from("a\r\nb"), &Rope::from("a\nb")).unwrap();
        assert_eq!(
            change,
            json!({"range":{"start":{"line":0,"character":1},"end":{"line":1,"character":0}}, "text":"\n"})
        );
    }

    fn installed_extensions_root() -> PathBuf {
        std::env::var_os("DOTDIR_TEST_LSP_EXTENSIONS")
            .map(PathBuf::from)
            .unwrap_or_else(|| crate::profile::config().join("extensions"))
    }

    fn query(buffer: &Buffer, method: &'static str, line: u32, character: u32) -> Value {
        let (reply, result) = async_channel::bounded(1);
        buffer.connection.send(Event::Query {
            id: buffer.id,
            method,
            params: json!({"textDocument": {"uri": buffer.uri}, "position": {"line": line, "character": character}}),
            reply,
        }).unwrap();
        result.recv_blocking().unwrap().unwrap()
    }

    fn installed_typescript_sdk(extension: &vscode::Extension, executable: &str) -> PathBuf {
        fs::read_dir(extension.directory().join("node_modules/@typescript"))
            .unwrap()
            .filter_map(|entry| Some(entry.ok()?.path().join("lib")))
            .find(|dir| dir.join(executable).is_file())
            .expect("TypeScript SDK in the installed package")
    }

    #[test]
    #[ignore = "run scripts/test-json-marketplace.py in an isolated profile"]
    fn json_schema_completions_and_diagnostics_follow_unsaved_text() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let package = root.join("extensions/example");
        fs::create_dir_all(&package)?;
        fs::write(package.join("package.json"), json!({
            "name":"example","publisher":"fixture","version":"1.0.0",
            "contributes":{
                "configuration":{"properties":{"example.mode":{"type":"string","enum":["fast","slow"]}}},
                "jsonValidation":[{"fileMatch":[".toolrc","*.tool.json","!skip.tool.json"],"url":"./schema.json"}]
            }
        }).to_string())?;
        fs::write(
            package.join("schema.json"),
            r#"{"type":"object","properties":{"choice":{"$ref":"values.json"}}}"#,
        )?;
        fs::write(
            package.join("values.json"),
            r#"{"type":"string","enum":["first","second"]}"#,
        )?;
        let dir = root.join("extensions");
        let package = crate::open_vsx::install_from_vsix(
            &crate::profile::config().join("json.dotdirext"),
            &dir,
        )?;
        assert!(package.requires_enablement);
        let mut settings = vscode::Settings::default();
        assert!(
            vscode::discover_with_catalog(&dir, &settings)
                .1
                .json
                .provider
                .is_none()
        );
        settings.enabled.push(package.entry.id());
        let (_, catalog) = vscode::discover_with_catalog(&dir, &settings);
        assert!(
            catalog
                .json
                .language(&root.join("skip.tool.json"))
                .is_some()
        ); // still a JSON file
        let mut servers =
            LanguageServers::new(root.join("profile"), ExtensionLogs::default(), |_| {});
        let path = crate::project_settings::path(&root);
        let source = "{\n  // draft settings\n  \"[rust]\": {\n    \"example.mo\"\n  },\n}";
        let doc = servers
            .attach_json(
                1,
                &path,
                Rope::from(source),
                "jsonc",
                &root,
                false,
                &catalog,
            )
            .unwrap();
        let list = query(&doc, "textDocument/completion", 3, 15);
        let items = completion_items(
            &Rope::from(source),
            source.find("example.mo").unwrap() + 10,
            serde_json::from_value(list)?,
        );
        let key = items
            .iter()
            .find(|i| i.label == "example.mode")
            .context("Missing extension setting inside [rust]")?;
        assert!(!serde_json::to_string(&key.text_edit)?.contains("${1"));
        let check = |buffer: &Buffer| {
            query(buffer, "textDocument/diagnostic", 0, 0)["items"]
                .as_array()
                .unwrap()
                .clone()
        };
        doc.change(Rope::from(r#"{"[rust]":{"example.mode":"nope"},"editor.formatOnSave":"wrong","unknown.name":true}"#));
        let errors = check(&doc);
        assert_eq!(errors.len(), 3, "{errors:?}");
        doc.change(Rope::from(
            "{ // allowed\n \"[rust]\": {\"example.mode\": \"fast\",},}",
        ));
        assert!(check(&doc).is_empty());
        let native = servers
            .attach_json(
                5,
                &root.join("profile/settings.json"),
                Rope::from("{\n  \"show_hi\"\n}"),
                "json",
                &root,
                false,
                &catalog,
            )
            .unwrap();
        let completions = query(&native, "textDocument/completion", 1, 9);
        assert!(
            completions["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["label"] == "show_hidden")
        );
        native.change(Rope::from(r#"{"show_hidden":"yes","vscode":{"configuration":{"[rust]":{"example.mode":"nope"}}}}"#));
        assert_eq!(check(&native).len(), 2);
        native.change(Rope::from(
            serde_json::to_string(&crate::model::Settings::default())?.as_str(),
        ));
        assert!(check(&native).is_empty(), "{:?}", check(&native));
        let unrelated = servers
            .attach_json(
                6,
                &root.join("settings.json"),
                Rope::from(r#"{"show_hidden":"yes"}"#),
                "json",
                &root,
                false,
                &catalog,
            )
            .unwrap();
        assert!(check(&unrelated).is_empty());
        let target = root.join(".toolrc");
        let language = catalog
            .json
            .language(&target)
            .context("Extensionless schema association")?;
        let source = r#"{"choice": ""}"#;
        let tool = servers
            .attach_json(
                2,
                &target,
                Rope::from(source),
                language,
                &root,
                false,
                &catalog,
            )
            .unwrap();
        let values = query(&tool, "textDocument/completion", 0, 12);
        assert!(values.to_string().contains("second"), "{values}");
        assert!(!check(&tool).is_empty());
        tool.change(Rope::from(r#"{"choice":"second"}"#));
        assert!(check(&tool).is_empty());
        tool.change(Rope::from("{ // strict JSON\n}"));
        assert!(!check(&tool).is_empty());
        let excluded = servers
            .attach_json(
                3,
                &root.join("skip.tool.json"),
                Rope::from(source),
                "json",
                &root,
                false,
                &catalog,
            )
            .unwrap();
        assert!(check(&excluded).is_empty());
        fs::write(
            root.join("local-schema.json"),
            r#"{"type":"object","required":["projectKey"]}"#,
        )?;
        let explicit = r#"{"$schema":"./local-schema.json"}"#;
        excluded.change(Rope::from(explicit));
        assert!(check(&excluded).iter().any(|d| {
            d["message"]
                .to_string()
                .contains("outside the permitted folders")
        }));
        excluded.change(Rope::from(
            r#"{"$schema":"https://example.invalid/schema.json"}"#,
        ));
        assert!(
            check(&excluded)
                .iter()
                .any(|d| d["message"].to_string().contains("trusted workspace"))
        );
        let trusted = servers
            .attach_json(
                4,
                &root.join("other.json"),
                Rope::from(explicit),
                "json",
                &root,
                true,
                &catalog,
            )
            .unwrap();
        assert!(
            check(&trusted)
                .iter()
                .any(|d| d["message"].to_string().contains("projectKey"))
        );
        let service = &catalog.json.provider.as_ref().unwrap().service;
        assert!(service.language_binary()?.is_file());
        assert!(
            service.binary().is_err(),
            "must not launch under another protocol"
        );
        fs::write(service.root.join("extension.sig"), b"invalid")?;
        assert!(service.language_binary().is_err());
        assert!(
            vscode::discover_with_catalog(&dir, &settings)
                .1
                .json
                .provider
                .is_none()
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires the installed TypeScript 7 extension"]
    fn typescript_inlay_hints_signature_help_and_symbol_navigation() {
        exercise_navigation("typescriptteam.native-preview");
    }

    #[test]
    #[ignore = "requires the installed rust-analyzer extension"]
    fn rust_inlay_hints_signature_help_and_symbol_navigation() {
        exercise_navigation("rust-lang.rust-analyzer");
    }

    #[test]
    #[ignore = "requires the installed rust-analyzer extension"]
    fn two_rust_projects_reload_independent_inlay_settings() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let settings = vscode::Settings {
            enabled: vec!["rust-lang.rust-analyzer".into()],
            ..Default::default()
        };
        let packages = vscode::discover(&installed_extensions_root(), &settings);
        let extension = packages
            .iter()
            .find(|e| e.id == "rust-lang.rust-analyzer")
            .context("Install rust-analyzer")?;
        let mut servers =
            LanguageServers::new(root.join("profile"), ExtensionLogs::default(), |_| {});
        let source = "fn sum(first:i32,second:i32)->i32 {first+second}\nfn main(){ let total = sum(10,20); println!(\"{total}\"); }\n";
        let write_settings = |project: &Path, types: bool| -> Result<()> {
            let values = json!({"rust-analyzer.inlayHints.typeHints.enable":types, "rust-analyzer.inlayHints.parameterHints.enable":!types});
            fs::write(
                crate::project_settings::path(project),
                serde_json::to_string_pretty(&values)?,
            )?;
            Ok(())
        };
        let mut buffers = vec![];
        for (i, name) in ["left", "right"].iter().enumerate() {
            let project = root.join(name);
            fs::create_dir_all(project.join("src"))?;
            fs::create_dir(project.join(".vscode"))?;
            fs::write(
                project.join("Cargo.toml"),
                format!("[package]\nname='{name}'\nversion='0.1.0'\nedition='2024'\n"),
            )?;
            let file = project.join("src/main.rs");
            fs::write(&file, source)?;
            write_settings(&project, i == 0)?;
            buffers.push(
                servers
                    .attach_extension(
                        i as u64 + 1,
                        &file,
                        Rope::from(source),
                        "rust",
                        extension,
                        &settings,
                    )
                    .context("Rust workspace")?,
            );
        }
        assert_ne!(buffers[0].session(), buffers[1].session());
        for swap in [false, true] {
            for (i, buffer) in buffers.iter().enumerate() {
                let types = (i == 0) != swap;
                if swap {
                    let project = buffer.workspace_root();
                    write_settings(project, types)?;
                    let change = crate::project_settings::poll(project.to_owned(), None)
                        .context("settings read")?;
                    servers.configuration_changed(project, &change.values?);
                }
                let deadline = Instant::now() + Duration::from_secs(40);
                loop {
                    let params = json!({"textDocument":{"uri":buffer.uri()},"range":{"start":Position::new(0,0),"end":Position::new(2,0)}});
                    let hints = buffer
                        .request("textDocument/inlayHint", params)?
                        .recv_blocking()??;
                    let hints = hints.as_array().context("Expected inlay hints")?;
                    let has = |kind| hints.iter().any(|h| h["kind"].as_u64() == Some(kind));
                    if has(1) == types && has(2) != types {
                        break;
                    }
                    ensure!(
                        Instant::now() < deadline,
                        "Wrong hints for {}: {hints:?}",
                        buffer.workspace_root().display()
                    );
                    std::thread::sleep(Duration::from_millis(150));
                }
            }
        }
        Ok(())
    }

    fn exercise_navigation(id: &str) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let rust = id == "rust-lang.rust-analyzer";
        let (path, model, source, implementations) = if rust {
            fs::write(
                root.join("Cargo.toml"),
                "[package]\nname='navigation_test'\nversion='0.1.0'\nedition='2024'\n",
            )
            .unwrap();
            let dir = root.join("src");
            fs::create_dir(&dir).unwrap();
            let model = dir.join("model.rs");
            fs::write(&model, "// model\npub struct Packet;\npub trait Worker { fn work(&self, packet: Packet); }\n").unwrap();
            let implementations = ["First", "Second"].map(|name| {
                let path = dir.join(format!("{}.rs", name.to_lowercase()));
                fs::write(&path, format!("use crate::model::*;\npub struct {name};\nimpl Worker for {name} {{\n    fn work(&self, _: Packet) {{}}\n}}\n")).unwrap();
                path
            });
            (
                dir.join("lib.rs"),
                model,
                "mod model; mod first; mod second;\nuse model::*;\npub fn run(worker: &dyn Worker, packet: Packet) { /* 🦀 */ worker.work(packet); }\npub fn combine(left:u32,right:u32)->u32{left+right}\npub fn demo(){combine(1, 2);}\n",
                implementations,
            )
        } else {
            fs::write(
                root.join("tsconfig.json"),
                r#"{"compilerOptions":{"strict":true,"types":[]}}"#,
            )
            .unwrap();
            let model = root.join("model.ts");
            fs::write(&model, "// model\nexport interface Packet { value: number }\nexport interface Worker { work(packet: Packet): void }\n").unwrap();
            let implementations = ["First", "Second"].map(|name| {
                let path = root.join(format!("{name}.ts"));
                fs::write(&path, format!("import {{ Packet, Worker }} from './model';\nexport class {name} implements Worker {{\n    work(packet: Packet) {{}}\n}}\n")).unwrap();
                path
            });
            (
                root.join("entry.ts"),
                model,
                "import { Packet, Worker } from './model';\nexport function run(worker: Worker, packet: Packet) { /* 🦀 */ worker.work(packet); }\nexport function combine(left:number,right:number){return left+right}\ncombine(1, 2);\n",
                implementations,
            )
        };
        fs::write(&path, "// disk version\n").unwrap();
        let extensions =
            vscode::discover(&installed_extensions_root(), &vscode::Settings::default());
        let mut settings = vscode::Settings {
            enabled: vec![id.into()],
            ..Default::default()
        };
        let (extension, language) =
            vscode::language_extension(&extensions, &settings, &path).unwrap();
        if !rust {
            let sdk =
                installed_typescript_sdk(extension, if cfg!(windows) { "tsc.exe" } else { "tsc" });
            settings
                .configuration
                .insert("js/ts.experimental.useTsgo".into(), json!(true));
            settings
                .configuration
                .insert("js/ts.tsdk.path".into(), json!(sdk));
            settings
                .configuration
                .insert("js/ts.inlayHints.variableTypes.enabled".into(), json!(true));
        }
        let (tx, rx) = mpsc::channel();
        let mut servers =
            LanguageServers::new(root.join("profile"), ExtensionLogs::default(), move |n| {
                let _ = tx.send(n);
            });
        let text = Rope::from(source);
        let buffer = servers
            .attach_extension(
                1,
                &path,
                Rope::from("// disk version\n"),
                language,
                extension,
                &settings,
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(40);
        let mut generation = loop {
            match rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("navigation registrations")
            {
                Notice::EditorProviders { providers, .. }
                    if providers.semantic_tokens.is_some()
                        && providers.inlay_hints
                        && providers.implementation
                        && providers.type_definition
                        && providers.signature_help
                        && providers.document_symbols
                        && providers.workspace_symbols
                        && providers.signature_triggers.iter().any(|t| t == "(") =>
                {
                    break providers.semantic_generation;
                }
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        };
        buffer.change(text.clone());
        for (method, cursor, targets) in [
            (
                "textDocument/typeDefinition",
                "packet);",
                vec![(model.clone(), "Packet")],
            ),
            (
                "textDocument/implementation",
                "work(packet);",
                implementations.map(|p| (p, "work")).to_vec(),
            ),
        ] {
            let params = buffer.position_params(&text, source.rfind(cursor).unwrap() + 1);
            loop {
                let response = buffer
                    .request(method, params.clone())
                    .unwrap()
                    .recv_blocking()
                    .unwrap()
                    .unwrap();
                let locations: Vec<lsp_types::Location> =
                    serde_json::from_value(response.clone()).unwrap();
                if targets.iter().all(|(file, symbol)| {
                    let target_text = Rope::from(fs::read_to_string(file).unwrap());
                    locations.iter().any(|loc| {
                        if uri_to_path(&loc.uri).as_ref() != Some(file) {
                            return false;
                        }
                        let pos = editor_position(&target_text, loc.range.start);
                        let offset = target_text.position_to_offset(&pos);
                        target_text.slice(offset..).to_string().starts_with(symbol)
                    })
                }) {
                    break;
                }
                assert!(Instant::now() < deadline, "{method} targets: {response}");
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        let request = |method, params| {
            buffer
                .request(method, params)
                .unwrap()
                .recv_blocking()
                .unwrap()
                .unwrap()
        };
        // Ask for tokens from the unsaved buffer, including a call after a non-BMP character.
        loop {
            for notice in rx.try_iter() {
                if let Notice::EditorProviders { providers, .. } = notice {
                    generation = providers.semantic_generation;
                }
            }
            let value = request(
                "dotdir/semanticTokens",
                json!({
                    "textDocument": {"uri": buffer.uri()}, "version": buffer.revision(),
                    "generation": generation, "range": {
                        "start":{"line":0,"character":0}, "end":wire_position(&text, text.len())
                    }
                }),
            );
            let tokens: Option<crate::app::semantic_highlights::Tokens> =
                serde_json::from_value(value).expect("semantic tokens with the provider's legend");
            let highlights = tokens
                .map(|tokens| tokens.highlights(&text))
                .unwrap_or_default();
            let has_function = |symbol: &str| {
                let start = source.rfind(symbol).unwrap();
                let end = start + symbol.find('(').unwrap();
                highlights.iter().any(|(range, capture)| {
                    capture.as_ref() == "function"
                        && text.position_to_offset(&range.start) == start
                        && text.position_to_offset(&range.end) == end
                })
            };
            if has_function("combine(1, 2)") && has_function("work(packet);") {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "{id} failed to highlight calls: {highlights:?}"
            );
            std::thread::sleep(Duration::from_millis(150));
        }
        for (needle, trigger, parameter) in
            [("combine(", "(", "left"), ("combine(1,", ",", "right")]
        {
            let offset = source.rfind(needle).unwrap() + needle.len();
            let mut params = buffer.position_params(&text, offset);
            params["context"] = json!({"triggerKind":2,"triggerCharacter":trigger,"isRetrigger":parameter == "right"});
            let response = request("textDocument/signatureHelp", params);
            let label = response["label"].as_str().expect("signature label");
            let [start, end]: [usize; 2] =
                serde_json::from_value(response["highlight"].clone()).unwrap();
            assert!(label[start..end].contains(parameter), "{response}");
        }
        let outline = request(
            "dotdir/documentSymbols",
            json!({"textDocument":{"uri":buffer.uri()}}),
        );
        assert!(
            outline.as_array().unwrap().iter().any(|s| {
                s["name"].as_str().is_some_and(|n| n.starts_with("combine"))
                    && s["uri"] == buffer.uri()
                    && s["position"]["line"]
                        == source
                            .lines()
                            .position(|line| {
                                line.contains("fn combine") || line.contains("function combine")
                            })
                            .unwrap()
            }),
            "{outline}"
        );
        loop {
            let results = request("dotdir/workspaceSymbols", json!({"query":"Packet"}));
            if let Some(symbol) = results
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["name"] == "Packet")
            {
                let pos = if let Some(id) = symbol["resolve"].as_u64() {
                    request("dotdir/resolveWorkspaceSymbol", json!({"id":id}))["range"]["start"]
                        .clone()
                } else {
                    symbol["position"].clone()
                };
                let uri: lsp_types::Uri = serde_json::from_value(symbol["uri"].clone()).unwrap();
                assert_eq!(uri_to_path(&uri).as_ref(), Some(&model));
                assert_eq!(pos["line"], 1, "{symbol}");
                break;
            }
            assert!(Instant::now() < deadline, "Workspace symbols: {results}");
            std::thread::sleep(Duration::from_millis(150));
        }
        // Exercise the same viewport requests as the editor, including an unsaved edit
        // that moves every hint past a non-BMP character on the same line.
        for prefix in ["", "/* 🦀 */ "] {
            let binding = if rust { "let" } else { "const" };
            let draft = source.replace(
                "combine(1, 2);",
                &format!("{prefix}{binding} inferred = combine(1, 2);"),
            );
            let text = Rope::from(draft.as_str());
            buffer.change(text.clone());
            let call = draft.rfind("combine(1, 2)").unwrap();
            let pos = |at| wire_position(&text, at);
            let first = pos(call + "combine(".len());
            let second = pos(call + "combine(1, ".len());
            let variable = pos(draft.rfind("inferred =").unwrap() + "inferred".len());
            let range = json!({"start":Position::new(first.line,0),"end":pos(text.len())});
            loop {
                let hints = request(
                    "textDocument/inlayHint",
                    json!({"textDocument":{"uri":buffer.uri()},"range":range}),
                );
                let expected = [
                    (first, 2, "left"),
                    (second, 2, "right"),
                    (variable, 1, if rust { "u32" } else { "number" }),
                ];
                if expected.iter().all(|(pos, kind, name)| {
                    hints.as_array().unwrap().iter().any(|h| {
                        h["position"] == json!(pos)
                            && h["kind"] == *kind
                            && h["label"]
                                .as_str()
                                .is_some_and(|label| label.contains(name))
                    })
                }) {
                    break;
                }
                assert!(Instant::now() < deadline, "{id} inlay hints: {hints}");
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        let mut values = serde_json::Map::new();
        let name = if rust {
            "rust-analyzer.joinLines"
        } else {
            "typescript.native-preview.restart"
        };
        let command = extension
            .commands
            .iter()
            .find(|c| c.command == name)
            .unwrap();
        assert!(!command.in_palette(&values));
        buffer.extend_context(&mut values);
        assert!(buffer.command_available(name));
        assert!(command.in_palette(&values), "{name} with {values:?}");
        if rust {
            let shortcut = &command.shortcuts[0];
            assert_eq!(shortcut.key, "ctrl-shift-j");
            values.insert("editorLangId".into(), json!("rust"));
            assert!(!shortcut.when.test(&values));
            values.insert("editorTextFocus".into(), json!(true));
            assert!(shortcut.when.test(&values));
            values.insert("editorLangId".into(), json!("typescript"));
            assert!(!shortcut.when.test(&values));

            let draft = "pub fn demo() {\n    let n = 1 +\n        2;\n    let _ = n;\n}\n";
            let text = Rope::from(draft);
            let cursor = draft.find("+").unwrap() + 1;
            let result = buffer.execute_command(name, &text, cursor, cursor).unwrap();
            loop {
                if let Ok(result) = result.try_recv() {
                    panic!("Join Lines returned without an edit: {result:?}");
                }
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(Notice::EditorEdit {
                        document,
                        revision,
                        edits,
                        respond,
                        ..
                    }) => {
                        assert_eq!(document, 1);
                        assert_eq!(revision, buffer.revision());
                        let batch = vscode::EditBatch::prepare(&text, edits).unwrap();
                        let mut edited = draft.to_string();
                        edited.replace_range(batch.range, &batch.text);
                        assert!(edited.contains("1 + 2;"), "{edited}");
                        respond(true);
                        break;
                    }
                    Ok(Notice::Failed { error, .. }) => panic!("{error}"),
                    _ => assert!(Instant::now() < deadline, "Join Lines edit"),
                }
            }
            result.recv_blocking().unwrap().unwrap();
        }
    }

    #[test]
    fn completion_filter_respects_edit_ranges_filter_text_and_server_priority() {
        // Non-BMP character tests wire (UTF-16) to GPUI column conversion.
        let source = "/* 🦀 */ tools.ReA";
        let text = Rope::from(source);
        let start = wire_position(&text, source.find("tools").unwrap());
        let end = wire_position(&text, source.len());
        let response = serde_json::from_value(json!([
            {"label":"alpha","filterText":"tools.read","sortText":"2","textEdit":{"range":{"start":start,"end":end},"newText":"tools.read"}},
            {"label":"Reactor","sortText":"1"}, {"label":"tslib","preselect":true},
            {"label":"ReArrange","sortText":"0"}, {"label":"gReAt"}
        ])).unwrap();
        let items = completion_items(&text, source.len(), Some(response));
        assert_eq!(
            items.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(),
            ["ReArrange", "Reactor", "alpha", "gReAt"]
        );
        let Some(CompletionTextEdit::Edit(edit)) = &items[1].text_edit else {
            panic!("Missing fallback edit");
        };
        assert_eq!(
            text.slice(
                text.position_to_offset(&edit.range.start)
                    ..text.position_to_offset(&edit.range.end)
            )
            .to_string(),
            "ReA"
        );
        let Some(CompletionTextEdit::Edit(edit)) = &items[2].text_edit else {
            panic!("Missing server edit");
        };
        assert_eq!(
            text.slice(
                text.position_to_offset(&edit.range.start)
                    ..text.position_to_offset(&edit.range.end)
            )
            .to_string(),
            "tools.ReA"
        );
        let text = Rope::from("tools.");
        let items = completion_items(
            &text,
            text.len(),
            Some(serde_json::from_value(json!([{"label":"read"}])).unwrap()),
        );
        let Some(CompletionTextEdit::Edit(edit)) = &items[0].text_edit else {
            panic!("Missing insertion");
        };
        assert_eq!(
            edit.range,
            Range::new(Position::new(0, 6), Position::new(0, 6))
        );
    }

    #[test]
    #[ignore = "requires the installed TypeScript 7 extension"]
    fn typescript_import_completions_match_the_typed_module() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = root.join("context.ts");
        let source = "import { createContext } from \"rea\";";
        fs::write(&path, source).unwrap();
        fs::write(root.join("tsconfig.json"), "{}").unwrap();
        fs::write(
            root.join("helper.ts"),
            "/** A documented helper. */\nexport const dotdirAutoImport = 42;",
        )
        .unwrap();
        let packages = [
            "react",
            "react-reconciler",
            "@rollup/plugin-terser",
            "typescript",
            "tslib",
            "vitest",
        ];
        let mut deps = serde_json::Map::new();
        for package in packages {
            deps.insert(package.into(), json!("1.0.0"));
            let dir = root.join("node_modules").join(package);
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join("package.json"),
                json!({"name":package,"version":"1.0.0","types":"index.d.ts"}).to_string(),
            )
            .unwrap();
            fs::write(
                dir.join("index.d.ts"),
                "export const createContext: unknown;",
            )
            .unwrap();
        }
        fs::write(
            root.join("package.json"),
            json!({"dependencies":deps}).to_string(),
        )
        .unwrap();
        let mut settings = vscode::Settings {
            enabled: vec!["typescriptteam.native-preview".into()],
            ..Default::default()
        };
        let extensions = vscode::discover(&installed_extensions_root(), &settings);
        let (ext, language) = vscode::language_extension(&extensions, &settings, &path).unwrap();
        settings
            .configuration
            .insert("js/ts.experimental.useTsgo".into(), json!(true));
        settings.configuration.insert(
            "js/ts.tsdk.path".into(),
            json!(installed_typescript_sdk(
                ext,
                if cfg!(windows) { "tsc.exe" } else { "tsc" }
            )),
        );
        let mut servers =
            LanguageServers::new(root.join("profile"), ExtensionLogs::default(), |_| {});
        let text = Rope::from(source);
        let buffer = servers
            .attach_extension(1, &path, text.clone(), language, ext, &settings)
            .unwrap();
        let offset = source.rfind('"').unwrap();
        let mut params = buffer.position_params(&text, offset);
        params["context"] = json!({"triggerKind":1});
        let response = buffer
            .request("textDocument/completion", params)
            .unwrap()
            .recv_blocking()
            .unwrap()
            .unwrap();
        let items = completion_items(&text, offset, serde_json::from_value(response).unwrap());
        assert_eq!(
            items
                .iter()
                .map(|item| item.label.as_str())
                .collect::<Vec<_>>(),
            ["react", "react-reconciler"]
        );
        let Some(CompletionTextEdit::Edit(edit)) = &items[0].text_edit else {
            panic!("Expected a replacement edit")
        };
        let mut accepted = source.to_owned();
        accepted.replace_range(
            text.position_to_offset(&edit.range.start)..text.position_to_offset(&edit.range.end),
            &edit.new_text,
        );
        assert_eq!(accepted, r#"import { createContext } from "react";"#);

        let draft = "export const result = dotdirAuto";
        let text = Rope::from(draft);
        buffer.change(text.clone());
        let mut params = buffer.position_params(&text, draft.len());
        params["context"] = json!({"triggerKind": 1});
        let list = buffer
            .request("textDocument/completion", params)
            .unwrap()
            .recv_blocking()
            .unwrap()
            .unwrap();
        let item = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["label"] == "dotdirAutoImport")
            .expect("auto-import suggestion from helper.ts");
        let resolve = || {
            buffer
                .request("completionItem/resolve", item.clone())
                .unwrap()
                .recv_blocking()
                .unwrap()
                .unwrap()
        };
        let resolved = resolve();
        assert!(
            resolved["additionalTextEdits"]
                .to_string()
                .contains("import { dotdirAutoImport }"),
            "{resolved}"
        );
        assert!(
            resolved["detail"]
                .as_str()
                .is_some_and(|s| s.contains("./helper")),
            "{resolved}"
        );
        buffer.change(Rope::from("export const result = 1"));
        assert!(
            resolve().is_null(),
            "an item from an older version must expire"
        );
    }

    #[test]
    #[ignore = "requires the installed TypeScript 7 extension"]
    fn installed_typescript_formats_document_and_selection() {
        exercise_formatter("typescriptteam.native-preview");
    }

    #[test]
    #[ignore = "requires the installed rust-analyzer extension and nightly rustfmt"]
    fn installed_rust_analyzer_formats_document_and_selection() {
        exercise_formatter("rust-lang.rust-analyzer");
    }

    fn exercise_formatter(id: &str) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let rust = id == "rust-lang.rust-analyzer";
        let (path, first, second) = if rust {
            fs::write(
                root.join("Cargo.toml"),
                "[package]\nname='format_test'\nversion='0.1.0'\nedition='2024'\n",
            )
            .unwrap();
            fs::write(
                root.join("rust-toolchain.toml"),
                "[toolchain]\nchannel='nightly'\n",
            )
            .unwrap();
            fs::create_dir(root.join("src")).unwrap();
            (
                root.join("src/lib.rs"),
                "fn one()->i32{1+2}",
                "fn two()->i32{3+4}",
            )
        } else {
            fs::write(root.join("tsconfig.json"), "{}").unwrap();
            (
                root.join("source.ts"),
                "function one(){return 1+2;}",
                "function two(){return 3+4;}",
            )
        };
        fs::write(&path, "// on disk\n").unwrap();
        let extensions =
            vscode::discover(&installed_extensions_root(), &vscode::Settings::default());
        let mut settings = vscode::Settings {
            enabled: vec![id.into()],
            ..Default::default()
        };
        let (extension, language) =
            vscode::language_extension(&extensions, &settings, &path).unwrap();
        if rust {
            settings.configuration.insert(
                "rust-analyzer.server.extraEnv".into(),
                json!({"RUSTUP_TOOLCHAIN":"nightly"}),
            );
            settings.configuration.insert(
                "rust-analyzer.rustfmt.rangeFormatting.enable".into(),
                json!(true),
            );
        } else {
            let sdk =
                installed_typescript_sdk(extension, if cfg!(windows) { "tsc.exe" } else { "tsc" });
            settings
                .configuration
                .insert("js/ts.experimental.useTsgo".into(), json!(true));
            settings
                .configuration
                .insert("js/ts.tsdk.path".into(), json!(sdk));
        }
        let logs = ExtensionLogs::default();
        let (tx, rx) = mpsc::channel();
        let mut servers = LanguageServers::new(root.join("profile"), logs.clone(), move |notice| {
            let _ = tx.send(notice);
        });
        let buffer = servers
            .attach_extension(
                1,
                &path,
                Rope::from("// on disk\n"),
                language,
                extension,
                &settings,
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            match rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("formatter registrations")
            {
                Notice::EditorProviders { providers, .. }
                    if providers.formatting && providers.range_formatting =>
                {
                    break;
                }
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        let source = format!("{first}\n\n{second}\n");
        let text = Rope::from(source.as_str());
        buffer.change(text.clone());
        for whole_document in [false, true] {
            let range = (!whole_document).then_some(0..first.len());
            let (method, params) = buffer.formatting_params(&text, range);
            let result = buffer
                .request(method, params)
                .unwrap()
                .recv_blocking()
                .unwrap()
                .unwrap();
            let edits: Vec<lsp_types::TextEdit> = serde_json::from_value(result.clone()).unwrap();
            let batch =
                vscode::EditBatch::prepare(&text, edits.into_iter().map(Into::into).collect())
                    .unwrap_or_else(|| panic!("{method}: {result}\n{}", logs.snapshot()));
            let mut formatted = source.clone();
            formatted.replace_range(batch.range, &batch.text);
            assert!(formatted.contains("1 + 2"), "{method}: {formatted}");
            if whole_document {
                assert!(formatted.contains("3 + 4"), "{formatted}");
            } else {
                assert!(formatted.ends_with(&format!("{second}\n")), "{formatted}");
            }
        }
        assert_eq!(fs::read_to_string(path).unwrap(), "// on disk\n");
    }

    #[test]
    #[ignore = "requires DOTDIR_TEST_BINARY and installed Svelte"]
    fn bundled_typescript_with_svelte_companion() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = std::env::var_os("DOTDIR_TEST_TS_IMPORTER")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                fs::write(root.join("tsconfig.json"), "{}").unwrap();
                fs::write(root.join("api.ts"), "export interface Api {}").unwrap();
                let path = root.join("host.ts");
                fs::write(&path, "import type { Api } from './api';").unwrap();
                path
            });
        let text = Rope::from(fs::read_to_string(&path).unwrap().as_str());
        let settings = vscode::Settings {
            enabled: vec!["svelte.svelte-vscode".into()],
            ..Default::default()
        };
        let extensions = vscode::discover(&installed_extensions_root(), &settings);
        assert!(vscode::language_extension(&extensions, &settings, &path).is_none());
        let (tx, rx) = mpsc::channel();
        let mut servers = LanguageServers::new(root, ExtensionLogs::default(), move |n| {
            let _ = tx.send(n);
        });
        let mut project = servers.typescript_project(&path, "typescript").unwrap();
        project.trusted = true;
        let primary = servers
            .attach_typescript(
                project,
                1,
                &path,
                text.clone(),
                "typescript",
                std::env::var_os("DOTDIR_TEST_BINARY").unwrap().into(),
            )
            .unwrap();
        let mut services = Services::default();
        services.buffers.push(primary.clone());
        servers.attach_companions(
            &mut services,
            1,
            &path,
            &text,
            None,
            &extensions,
            &settings,
            |_| true,
        );
        assert_eq!(services.buffers.len(), 2);
        let companion = services.extension("svelte.svelte-vscode").unwrap().clone();
        let mut ready = HashSet::new();
        while ready.len() < 2 {
            match rx.recv_timeout(Duration::from_secs(25)).unwrap() {
                Notice::Ready { session, .. } => {
                    ready.insert(session);
                }
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => (),
            }
        }
        let definition = query(&primary, "textDocument/definition", 0, 15);
        eprintln!("Definition {definition}");
        assert!(definition.to_string().contains("file:"));
        for (i, b) in services.buffers.iter().enumerate() {
            b.report.replace(vec![Diagnostic {
                source: Some(b.server_name().into()),
                message: format!("issue {i}"),
                ..Default::default()
            }]);
        }
        services.merge_diagnostics();
        assert_eq!(primary.diagnostics().as_ref().unwrap().iter().count(), 2);
        services.remove(companion.session(), "disconnected");
        services.merge_diagnostics();
        assert_eq!(primary.diagnostics().as_ref().unwrap().iter().count(), 1);
        assert_eq!(
            query(&primary, "textDocument/definition", 0, 15),
            definition
        );
        primary.change(Rope::from(
            "function greet(name: string, count: number) {}\ngreet('Ada', 2);",
        ));
        let sig = query(&primary, "textDocument/signatureHelp", 1, 13);
        assert!(
            sig["signatures"][0]["label"]
                .as_str()
                .unwrap()
                .contains("count")
        );
        services.clear();
        assert!(primary.closed.get() && companion.closed.get());
    }

    #[test]
    fn combined_completions_keep_original_owner_and_wire_data() {
        let mut items = vec![];
        let mut seen = HashSet::new();
        for (session, labels) in [(11, ["common", "one"]), (12, ["common", "two"])] {
            let response = serde_json::from_value(json!(
                labels.map(|label| json!({"label":label,"data":{"list":1}}))
            ))
            .unwrap();
            append_completions(&mut items, &mut seen, session, 7, Some(response));
        }
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].data.as_ref().unwrap()["session"], 11);
        let data = items[2].data.as_ref().unwrap();
        assert_eq!(data["session"], 12);
        assert_eq!(data["revision"], 7);
        assert_eq!(data["original"]["data"], json!({"list":1}));
    }

    #[test]
    fn combines_locations_across_wire_formats_and_partial_failures() {
        let range = Range::default();
        let one = json!({"uri":"file:///one.ts","range":range});
        let links = json!([{"targetUri":"file:///one.ts","targetRange":range,"targetSelectionRange":range},{"targetUri":"file:///two.ts","targetRange":range,"targetSelectionRange":range}]);
        let results = futures_lite::future::block_on(combined_locations(vec![
            Task::ready(Ok(one)),
            Task::ready(Err(anyhow!("offline"))),
            Task::ready(Ok(links)),
        ]))
        .unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].target_uri.as_str(), "file:///one.ts");
    }

    #[test]
    fn native_typescript_languages() {
        for (ext, id) in [
            ("js", "javascript"),
            ("mjs", "javascript"),
            ("cjs", "javascript"),
            ("jsx", "javascriptreact"),
            ("ts", "typescript"),
            ("mts", "typescript"),
            ("cts", "typescript"),
            ("tsx", "typescriptreact"),
        ] {
            assert_eq!(
                crate::typescript::language(Path::new(&format!("file.{ext}"))),
                Some(id)
            );
        }
        assert_eq!(crate::typescript::language(Path::new("file.svelte")), None);
    }

    #[test]
    #[ignore = "set DOTDIR_TEST_BINARY to a built DotDir executable"]
    fn native_typescript_projects() {
        let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
        let temp = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let mut servers = LanguageServers::new(
            temp.path().into(),
            ExtensionLogs::default(),
            move |notice| {
                let _ = tx.send(notice);
            },
        );
        let mut open = Vec::new();
        for (id, name, ext) in [(1, "first", "tsx"), (2, "second", "js")] {
            let root = temp.path().canonicalize().unwrap().join(name);
            fs::create_dir_all(root.join("src")).unwrap();
            fs::write(root.join("tsconfig.json"),r#"{"compilerOptions":{"allowJs":true,"checkJs":true,"jsx":"preserve","types":[]}}"#).unwrap();
            let lib = root.join("lib.ts");
            fs::write(&lib, format!("export const data = {{ {name}: 42 }};")).unwrap();
            let path = root.join(format!("src/main.{ext}"));
            fs::write(&path, "").unwrap();
            let language = crate::typescript::language(&path).unwrap();
            let mut project = servers.typescript_project(&path, language).unwrap();
            assert_eq!(project.root, root);
            let text = Rope::from("import { data } from '../lib';\ndata.missing;");
            assert!(
                servers
                    .attach_typescript(
                        project.clone(),
                        id,
                        &path,
                        text.clone(),
                        language,
                        exe.clone()
                    )
                    .is_none()
            );
            project.trusted = true;
            let attach = |servers: &mut LanguageServers, id| {
                servers
                    .attach_typescript(
                        project.clone(),
                        id,
                        &path,
                        text.clone(),
                        language,
                        exe.clone(),
                    )
                    .unwrap()
            };
            let buffer = attach(&mut servers, id);
            let wait = |revision, missing| {
                let deadline = Instant::now() + Duration::from_secs(15);
                loop {
                    match rx
                        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                        .unwrap()
                    {
                        Notice::Failed { error, .. } => panic!("{error}"),
                        Notice::Diagnostics {
                            document,
                            revision: r,
                            items,
                            ..
                        } if document == id && r == revision => {
                            assert_eq!(
                                items.iter().any(|d| d.message.contains("missing")),
                                missing,
                                "{items:?}"
                            );
                            break;
                        }
                        _ => (),
                    }
                }
            };
            wait(1, true);
            assert!(
                query(&buffer, "textDocument/definition", 1, 2)
                    .to_string()
                    .contains(&file_uri(&lib).unwrap())
            );
            let response: CompletionResponse =
                serde_json::from_value(query(&buffer, "textDocument/completion", 1, 5)).unwrap();
            assert!(
                completion_items(
                    &text,
                    text.to_string().find("missing").unwrap(),
                    Some(response)
                )
                .iter()
                .any(|item| item.label == name)
            );
            buffer.change(Rope::from(
                format!("import {{ data }} from '../lib';\ndata.{name};").as_str(),
            ));
            wait(2, false);
            buffer.change(Rope::from("const value = (42).toFixed(2);"));
            let mut links = location_links(
                serde_json::from_value(query(&buffer, "textDocument/definition", 0, 21)).unwrap(),
            );
            let link = links.pop().unwrap();
            assert!(uri_to_path(&link.target_uri).is_none());
            let target = buffer.source_location(&link.target_uri).unwrap();
            assert!(!target.editable());
            let fs = crate::filesystems::Filesystems::new(ExtensionLogs::default());
            let source = String::from_utf8(target.read_preview(&fs).unwrap()).unwrap();
            let pos = link.target_selection_range.start;
            assert!(
                source.lines().nth(pos.line as usize).unwrap()[pos.character as usize..]
                    .starts_with("toFixed(")
            );
            let session = buffer.session();
            buffer.close();
            let reopened = attach(&mut servers, id + 10);
            assert_eq!(reopened.session(), session);
            assert!(
                query(&reopened, "textDocument/hover", 1, 2)
                    .to_string()
                    .contains(name)
            );
            open.push(reopened);
        }
        assert_ne!(open[0].session(), open[1].session());
        for buffer in open {
            buffer.close();
        }
        servers.expire_idle(Instant::now() + SESSION_IDLE_TIMEOUT + Duration::from_secs(1));
        assert!(servers.sessions.is_empty());
    }

    #[test]
    #[ignore = "requires the locally installed TypeScript 7 extension"]
    fn installed_typescript_diagnoses_new_tabs_in_an_active_project() {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().canonicalize().unwrap();
        let paths = if let Some(files) = std::env::var_os("DOTDIR_TEST_TYPESCRIPT_FILES") {
            std::env::split_paths(&files)
                .map(|path| path.canonicalize().unwrap())
                .collect::<Vec<_>>()
        } else {
            fs::write(
                project.join("tsconfig.json"),
                r#"{"compilerOptions":{"types":[],"jsx":"preserve","strict":true}}"#,
            )
            .unwrap();
            [
                ("demo", "first"),
                ("src", "second"),
                ("src", "third"),
                ("demo", "fourth"),
            ]
            .map(|(dir, name)| {
                fs::create_dir_all(project.join(dir)).unwrap();
                let path = project.join(dir).join(format!("{name}.tsx"));
                fs::write(&path, format!("export const {name}: number = \"wrong\";\n")).unwrap();
                path
            })
            .to_vec()
        };
        assert!(paths.len() >= 2);
        let root = std::env::var_os("DOTDIR_TEST_TYPESCRIPT_EXTENSIONS")
            .map(PathBuf::from)
            .unwrap_or_else(installed_extensions_root);
        let extensions = vscode::discover(&root, &vscode::Settings::default());
        let mut settings = vscode::Settings {
            enabled: vec!["typescriptteam.native-preview".into()],
            ..Default::default()
        };
        let (extension, _) = vscode::language_extension(&extensions, &settings, &paths[0]).unwrap();
        let executable = if cfg!(windows) { "tsc.exe" } else { "tsc" };
        let sdk = installed_typescript_sdk(extension, executable);
        settings.configuration.extend([
            ("js/ts.experimental.useTsgo".into(), Value::Bool(true)),
            ("js/ts.tsdk.path".into(), json!(sdk)),
        ]);

        let (events, notices) = mpsc::channel();
        let mut servers = LanguageServers::new(
            temp.path().into(),
            ExtensionLogs::default(),
            move |notice| {
                let _ = events.send(notice);
            },
        );
        let open = |servers: &mut LanguageServers, id, path: &Path| {
            let (extension, language) =
                vscode::language_extension(&extensions, &settings, path).unwrap();
            servers
                .attach_extension(
                    id,
                    path,
                    Rope::from(fs::read_to_string(path).unwrap()),
                    language,
                    extension,
                    &settings,
                )
                .unwrap()
        };
        let diagnostics = |mut pending: HashSet<u64>| {
            let deadline = Instant::now() + Duration::from_secs(15);
            while !pending.is_empty() {
                match notices.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(Notice::Diagnostics {
                        document,
                        revision: 1,
                        items,
                        ..
                    }) if items.iter().any(|item| {
                        item.severity == Some(lsp_types::DiagnosticSeverity::ERROR)
                    }) =>
                    {
                        pending.remove(&document);
                    }
                    Ok(Notice::Failed { error, .. }) => panic!("{error}"),
                    Ok(_) => {}
                    Err(error) => panic!("Waiting for diagnostics from tabs {pending:?}: {error}"),
                }
            }
        };

        let first = open(&mut servers, 1, &paths[0]);
        diagnostics(HashSet::from([1]));
        let buffers: Vec<_> = paths[1..]
            .iter()
            .enumerate()
            .map(|(index, path)| open(&mut servers, index as u64 + 2, path))
            .collect();
        assert!(
            buffers
                .iter()
                .all(|buffer| buffer.session() == first.session())
        );
        diagnostics((2..=paths.len() as u64).collect());

        let session = first.session();
        drop(first);
        servers.expire_idle(Instant::now() + SESSION_IDLE_TIMEOUT);
        drop(buffers);
        servers.expire_idle(Instant::now() + Duration::from_secs(29));
        let reopened = open(&mut servers, paths.len() as u64 + 1, &paths[1]);
        assert_eq!(reopened.session(), session);
        servers.expire_idle(Instant::now() + SESSION_IDLE_TIMEOUT);
        diagnostics(HashSet::from([paths.len() as u64 + 1]));

        reopened.close();
        servers.expire_idle(Instant::now() + SESSION_IDLE_TIMEOUT);
        let fresh = open(&mut servers, paths.len() as u64 + 2, &paths[0]);
        assert_ne!(fresh.session(), session);
        diagnostics(HashSet::from([paths.len() as u64 + 2]));
    }

    #[test]
    #[ignore = "requires the installed TypeScript 7 Native Preview SDK"]
    fn typescript_archive_resolves_virtual_files_and_unsaved_edits() {
        check_archive(false)
    }
    #[test]
    #[ignore = "run scripts/test-native-typescript-remote.py"]
    fn bundled_typescript_remote_mounts() {
        let base = std::env::var("DOTDIR_TEST_TS_HTTP").unwrap();
        assert!(base.starts_with("http://127.0.0.1:"));
        let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
        let temp = tempfile::tempdir().unwrap();
        let profiles:Vec<dotdir_remote::Profile>=serde_json::from_value(json!([
            {"name":"one","protocol":"s3","share":"bucket","endpoint":base,"user":"fixture","credentialId":"fixture","region":"us-east-1"},
            {"name":"two","protocol":"webdav","endpoint":format!("{base}/dav")}
        ])).unwrap();
        let mut fs = Filesystems::new(Default::default());
        fs.set_remote_profiles(&profiles, &temp.path().join("settings.json"));
        fs.use_test_remote_credentials(&profiles, "fixture")
            .unwrap();
        let mut servers =
            LanguageServers::new(temp.path().into(), ExtensionLogs::default(), |_| {});
        let path = |s: &str| {
            Location::Provider(crate::filesystems::ProviderPath::parse(s).unwrap().unwrap())
        };
        let main = "import { value } from './lib';\nexport const n: string = value;";
        let mut open = vec![];
        for (i, root) in ["s3://one", "webdav://two"].iter().enumerate() {
            let source = path(&format!("{root}/main.ts"));
            let dep = path(&format!("{root}/lib.ts"));
            let b = servers
                .attach_virtual(
                    i as u64 + 1,
                    &source,
                    Rope::from(main),
                    None,
                    &exe,
                    "typescript",
                    &Default::default(),
                    fs.clone(),
                )
                .unwrap();
            let def = query(&b, "textDocument/definition", 1, 26);
            let uri = def[0].get("targetUri").unwrap_or(&def[0]["uri"]);
            assert_eq!(
                b.source_location(
                    &serde_json::from_value(uri.clone()).unwrap_or_else(|_| panic!("{def}"))
                ),
                Some(dep.clone())
            );
            open.push((b, dep));
        }
        let errors = |b: &Buffer| query(b, "textDocument/diagnostic", 0, 0)["items"].clone();
        assert_ne!(open[0].0.session(), open[1].0.session());
        assert_eq!(errors(&open[0].0)[0]["code"], 2322);
        assert_eq!(errors(&open[1].0), json!([]));
        servers.virtual_text(&open[0].1, Some(Rope::from("export const value='edited'")));
        assert_eq!(errors(&open[0].0), json!([]));
        servers.virtual_text(&open[0].1, None);
        assert_eq!(errors(&open[0].0)[0]["code"], 2322);
        let remote = open[0]
            .0
            .connection
            .virtual_workspace
            .as_ref()
            .unwrap()
            .remote
            .as_ref()
            .unwrap();
        let (tx, rx) = mpsc::channel();
        let read = |path: &str| {
            remote
                .request(
                    json!({"id":"fixture","params":{"path":path,"operation":"readFile"}}),
                    tx.clone(),
                )
                .unwrap()
        };
        read("lib.ts");
        assert!(
            rx.recv_timeout(Duration::from_secs(3)).unwrap()["result"]
                .as_str()
                .unwrap()
                .contains("42")
        );
        read("../two/lib.ts");
        assert!(rx.recv_timeout(Duration::from_secs(3)).unwrap()["error"].is_object());
        read("slow.txt");
        let started = PathBuf::from(std::env::var_os("DOTDIR_TEST_TS_STARTED").unwrap());
        let deadline = Instant::now() + Duration::from_secs(5);
        while !started.exists() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(20));
        }
        servers.disconnect_remote();
        assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap()["error"].is_object());
        assert!(servers.virtual_sessions.is_empty());
        for (b, _) in open {
            assert!(!b.connection.running.load(Ordering::Relaxed));
        }
    }

    #[test]
    #[ignore = "requires DOTDIR_TEST_BINARY"]
    fn bundled_typescript_nested_archive() {
        check_archive(true)
    }
    fn check_archive(native: bool) {
        use crate::archive::Archive;
        use std::io::Write;
        use zip::{ZipWriter, write::SimpleFileOptions};

        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("project.zip");
        let config = r#"{"compilerOptions":{"strict":true,"paths":{"model":["./model.d.ts"]}},"files":["main.ts"]}"#;
        let lib = "export const count: number = 1;";
        let main = "import { count } from './lib';\n/* 😀 */ export const value: string = count;\nconst object = { answer: 42 }; object.answer;\n";
        let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
        for (name, text) in [
            ("project/tsconfig.json", config),
            ("project/main.ts", main),
            (
                "project/lib.ts",
                "import type { Count } from 'model'; export const count: Count = 1;",
            ),
            ("project/model.d.ts", "export type Count = number;"),
            ("loose/main.ts", main),
            ("loose/lib.ts", lib),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        if native {
            let content = fs::read(&path).unwrap();
            let mut outer = ZipWriter::new(fs::File::create(&path).unwrap());
            outer
                .start_file("inner.zip", SimpleFileOptions::default())
                .unwrap();
            outer.write_all(&content).unwrap();
            outer.finish().unwrap();
        }
        let pristine = fs::read(&path).unwrap();
        let archive = Archive::mount_location(path.clone().into(), &dotdir_zip::ZIP).unwrap();
        let archive = if native {
            Archive::mount_location(
                archive.resolve_archive_member("inner.zip").unwrap(),
                &dotdir_zip::ZIP,
            )
            .unwrap()
        } else {
            archive
        };
        let source = archive.resolve_archive_member("project/main.ts").unwrap();
        let dependency = archive.resolve_archive_member("project/lib.ts").unwrap();
        let settings = vscode::Settings {
            enabled: vec!["typescriptteam.native-preview".into()],
            ..Default::default()
        };
        let extensions = if native {
            vec![]
        } else {
            vscode::discover(&installed_extensions_root(), &settings)
        };
        let extension = (!native).then(|| {
            archive_typescript::extension(&source, &extensions, &settings)
                .unwrap()
                .0
        });
        let language = "typescript";
        let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap_or_default());
        let logs = ExtensionLogs::default();
        let mut servers = LanguageServers::new(temp.path().into(), logs, |_| {});
        let fs = Filesystems::new(Default::default());
        let buffer = servers
            .attach_virtual(
                1,
                &source,
                Rope::from(main),
                extension,
                &exe,
                language,
                &settings,
                fs.clone(),
            )
            .unwrap();
        let diagnostics = query(&buffer, "textDocument/diagnostic", 0, 0);
        let items = diagnostics["items"].as_array().unwrap();
        let assignment = items
            .iter()
            .find(|item| item["code"] == 2322)
            .expect("type mismatch from an imported ZIP entry");
        assert_eq!(
            assignment["range"]["start"],
            json!({"line": 1, "character": 22})
        );
        let definition = query(&buffer, "textDocument/definition", 1, 39);
        let target = definition[0]
            .get("targetUri")
            .unwrap_or(&definition[0]["uri"]);
        let uri: lsp_types::Uri =
            serde_json::from_value(target.clone()).unwrap_or_else(|_| panic!("{definition}"));
        assert_eq!(buffer.source_location(&uri), Some(dependency.clone()));
        let hover = query(&buffer, "textDocument/hover", 1, 39);
        assert!(hover["contents"].to_string().contains("number"), "{hover}");
        let completion = query(&buffer, "textDocument/completion", 2, 38);
        assert!(
            completion["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry["label"] == "answer")
        );

        let edited = "export const count: string = 'one';";
        servers.virtual_text(&dependency, Some(Rope::from(edited)));
        let after = query(&buffer, "textDocument/diagnostic", 0, 0);
        assert!(after["items"].as_array().unwrap().is_empty(), "{after}");
        servers.virtual_text(&dependency, None);
        assert!(
            query(&buffer, "textDocument/diagnostic", 0, 0)["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["code"] == 2322)
        );
        let loose = archive.resolve_archive_member("loose/main.ts").unwrap();
        let loose_lib = archive.resolve_archive_member("loose/lib.ts").unwrap();
        let loose_buffer = servers
            .attach_virtual(
                2,
                &loose,
                Rope::from(main),
                extension,
                &exe,
                language,
                &settings,
                fs,
            )
            .unwrap();
        assert!(
            query(&loose_buffer, "textDocument/diagnostic", 0, 0)["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["code"] == 2322)
        );
        servers.virtual_text(&loose_lib, Some(Rope::from(edited)));
        let loose_after = query(&loose_buffer, "textDocument/diagnostic", 0, 0);
        assert!(
            loose_after["items"].as_array().unwrap().is_empty(),
            "{loose_after}"
        );
        assert_eq!(std::fs::read(path).unwrap(), pristine);
        assert!(
            !buffer
                .connection
                .virtual_workspace
                .as_ref()
                .unwrap()
                .root
                .exists()
        );
    }

    #[test]
    fn closing_the_last_buffer_starts_a_cancelable_shutdown_deadline() {
        let (events, receiver) = mpsc::channel();
        let connection = Rc::new(Connection {
            protocol: Protocol::ExtensionHost,
            id: 1,
            root: PathBuf::new(),
            extension: "fixture".into(),
            name: "fixture".into(),
            events: Transport::Process(events),
            documents: Cell::new(0),
            idle_until: Cell::new(None),
            running: Arc::new(AtomicBool::new(true)),
            commands: Default::default(),
            virtual_workspace: None,
        });
        let open = |id| {
            Buffer::open(
                id,
                format!("file:///{id}"),
                Rope::from(""),
                "fixture",
                connection.clone(),
            )
            .unwrap()
        };
        let a = open(1);
        let b = open(2);
        a.close();
        assert!(connection.idle_until.get().is_none());
        b.close();
        let deadline = connection.idle_until.get().unwrap();
        assert!(connection.retain_until_idle(deadline - Duration::from_millis(1)));
        let c = open(3);
        assert!(connection.retain_until_idle(deadline));
        // GPUI can release already-closed editor handles later.
        drop((a, b));
        assert!(connection.idle_until.get().is_none());
        drop(c);
        assert!(!connection.retain_until_idle(connection.idle_until.get().unwrap()));
        assert!(matches!(receiver.try_iter().last(), Some(Event::Stop)));
    }

    #[test]
    fn workspace_markers_choose_nearest_matching_directory_for_the_language() {
        let temp = tempfile::tempdir().unwrap();
        let package = temp.path().join("extensions/fixture");
        fs::create_dir_all(&package).unwrap();
        fs::write(
            package.join("package.json"),
            r#"{"publisher":"test","name":"fixture","version":"1.0.0","main":"main.js"}"#,
        )
        .unwrap();
        let extensions = vscode::discover(&temp.path().join("extensions"), &Default::default());
        let mut markers = WorkspaceMarkers::bundled();
        markers
            .register(json!({"api_version": 1, "workspaceRootMarkers": [
                {"languages": ["fixture"], "files": ["project.cfg"]}
            ]}))
            .unwrap();
        let project = temp.path().join("project");
        let nested = project.join("packages/nested");
        let file = nested.join("src/code");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::create_dir(project.join(".git")).unwrap();
        fs::write(project.join("package.json"), "{}").unwrap();
        fs::write(nested.join("tsconfig.json"), "{}").unwrap();
        let root = |language| {
            Project::for_extension(&file, &extensions[0], markers.files(language))
                .unwrap()
                .root
        };
        assert_eq!(
            Project::marked_root(&file, None, markers.files("typescript")),
            Some(nested.clone())
        );
        assert!(
            Project::marked_root(
                &temp.path().join("loose.ts"),
                None,
                markers.files("typescript")
            )
            .is_none()
        );
        assert_eq!(root("typescript"), nested);
        assert_eq!(root("svelte"), nested);
        assert_eq!(root("fixture"), project);
        fs::write(nested.join("project.cfg"), "").unwrap();
        assert_eq!(root("fixture"), nested);
        fs::remove_file(nested.join("tsconfig.json")).unwrap();
        assert_eq!(root("typescript"), project);
        fs::create_dir(nested.join(".git")).unwrap();
        assert_eq!(root("typescript"), nested);
    }

    #[test]
    fn uses_manifest_workspace_markers_and_isolates_detached_files() {
        let temp = tempfile::tempdir().unwrap();
        let package = temp.path().join("extensions/fixture.language");
        fs::create_dir_all(&package).unwrap();
        fs::write(package.join("package.json"), json!({
            "publisher": "fixture", "name": "language", "version": "1.0.0", "main": "./main.js",
            "activationEvents": ["workspaceContains:project.toml", "workspaceContains:*/project.toml"],
            "contributes": {"languages": [{"id": "fixture", "extensions": [".src"]}]}
        }).to_string()).unwrap();
        let extensions = vscode::discover(
            &temp.path().join("extensions"),
            &vscode::Settings::default(),
        );
        let extension = &extensions[0];
        let root = temp.path().join("project");
        let path = root.join("src/lib.src");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(root.join("project.toml"), "").unwrap();
        assert_eq!(extension.language_for(&path), Some("fixture"));
        assert_eq!(
            Project::for_extension(&path, extension, &[]),
            Some(Project {
                trusted: false,
                root,
                detached: None
            })
        );
        let standalone = temp.path().join("example.src");
        assert_eq!(
            Project::for_extension(&standalone, extension, &[]),
            Some(Project {
                trusted: false,
                root: temp.path().into(),
                detached: Some(standalone),
            })
        );
    }

    #[test]
    #[ignore = "requires the locally installed rust-analyzer extension"]
    fn installed_rust_analyzer_serves_a_cargo_project() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"dotdir_lsp_probe\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        let file = root.join("src/lib.rs");
        let helper = root.join("src/helper.rs");
        let broken = root.join("src/broken.rs");
        let source =
            "mod helper;\npub fn example() -> u32 {\n    helper::answer()\n}\nmod broken;\n";
        let saved_error = "fn broken() { let _ = ; }\n";
        fs::write(&file, source).unwrap();
        fs::write(
            &helper,
            "/// The answer for this example.\npub fn answer() -> u32 { 42 }\n",
        )
        .unwrap();
        fs::write(&broken, saved_error).unwrap();

        let (events, notices) = mpsc::channel();
        let extensions =
            vscode::discover(&installed_extensions_root(), &vscode::Settings::default());
        let cargo = std::env::var_os("CARGO_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| dirs::home_dir().unwrap().join(".cargo"));
        let path = std::env::var_os("PATH").unwrap_or_default();
        let path = std::env::join_paths(
            std::iter::once(cargo.join("bin")).chain(std::env::split_paths(&path)),
        )
        .unwrap();
        let mut settings = vscode::Settings {
            enabled: vec!["rust-lang.rust-analyzer".into()],
            ..Default::default()
        };
        settings.configuration.insert(
            "rust-analyzer.server.extraEnv".into(),
            json!({"PATH": path.to_str().unwrap()}),
        );
        let (extension, language) =
            vscode::language_extension(&extensions, &settings, &file).unwrap();
        let mut servers = LanguageServers::new(
            temp.path().into(),
            ExtensionLogs::default(),
            move |notice| {
                let _ = events.send(notice);
            },
        );
        let owner = extension.markers.owner(file.parent().unwrap()).unwrap();
        assert_eq!(owner, root);
        assert!(
            servers
                .activate_extension(extension, owner, true, &settings)
                .is_empty()
        );
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            match notices
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap()
            {
                Notice::CommandsChanged => break,
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        let buffer = servers
            .attach_extension(1, &file, Rope::from(source), language, extension, &settings)
            .expect("rust-analyzer VS Code client");
        assert_eq!(servers.sessions.len(), 1);
        assert_eq!(buffer.extension_id(), "rust-lang.rust-analyzer");
        let other = servers
            .attach_extension(
                2,
                &helper,
                Rope::from(fs::read_to_string(&helper).unwrap()),
                language,
                extension,
                &settings,
            )
            .expect("analyzer for second document");
        assert_eq!(buffer.session(), other.session());
        let broken = servers
            .attach_extension(
                3,
                &broken,
                Rope::from(saved_error),
                language,
                extension,
                &settings,
            )
            .expect("analyzer for the document with a compiler error");
        assert_eq!(buffer.session(), broken.session());
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            match notices.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Notice::Diagnostics {
                    document: 3, items, ..
                }) if items.iter().any(|item| {
                    item.source.as_deref() == Some("rustc")
                        && item.severity == Some(lsp_types::DiagnosticSeverity::ERROR)
                }) =>
                {
                    break;
                }
                Ok(Notice::Failed { error, .. }) => panic!("{error}"),
                Ok(_) => {}
                Err(error) => panic!("No Rust compiler diagnostic arrived: {error}"),
            }
        }

        let helper_uri = file_uri(&helper).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let definition = query(&buffer, "textDocument/definition", 2, 14);
            let hover = query(&buffer, "textDocument/hover", 2, 14);
            let completion = query(&buffer, "textDocument/completion", 2, 12);
            let understood = definition.to_string().contains(&helper_uri)
                && hover.to_string().contains("answer")
                && completion.to_string().contains("answer");
            if understood {
                assert!(serde_json::from_value::<GotoDefinitionResponse>(definition).is_ok());
                assert!(serde_json::from_value::<Hover>(hover).is_ok());
                let answer = completion["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|item| {
                        item["label"]
                            .as_str()
                            .is_some_and(|label| label.starts_with("answer"))
                    })
                    .unwrap();
                let resolved = buffer
                    .request("completionItem/resolve", answer.clone())
                    .unwrap()
                    .recv_blocking()
                    .unwrap()
                    .unwrap();
                assert!(
                    resolved["documentation"]
                        .to_string()
                        .contains("The answer for this example"),
                    "{resolved}"
                );
                assert!(serde_json::from_value::<CompletionResponse>(completion).is_ok());
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Rust analysis was incomplete: {definition}, {hover}, {completion}"
            );
            std::thread::sleep(Duration::from_millis(200));
        }

        let expect_diagnostics = |revision, has_errors| {
            let deadline = Instant::now() + Duration::from_secs(15);
            loop {
                match notices
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .unwrap()
                {
                    Notice::Diagnostics {
                        document: 1,
                        revision: actual,
                        items,
                        ..
                    } if actual == revision => {
                        if items
                            .iter()
                            .any(|item| item.severity == Some(lsp_types::DiagnosticSeverity::ERROR))
                            == has_errors
                        {
                            break;
                        }
                    }
                    Notice::Failed { error, .. } => panic!("{error}"),
                    _ => {}
                }
            }
        };
        buffer.change(Rope::from(format!("{source}fn broken() {{ let _ = ; }}\n")));
        expect_diagnostics(2, true);
        buffer.change(Rope::from(source));
        expect_diagnostics(3, false);
        assert_eq!(fs::read_to_string(file).unwrap(), source);

        let text = buffer.text.borrow().clone();
        let view = buffer
            .execute_command("dotdir.view.rustDependencies", &text, 0, 0)
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match notices
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap()
            {
                Notice::Prompt(update)
                    if update
                        .request
                        .state
                        .as_ref()
                        .and_then(|s| s.rows.as_ref())
                        .is_some_and(|r| !r.is_empty()) =>
                {
                    update.route.event(json!({"kind":"hide"}));
                    break;
                }
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        view.recv_blocking().unwrap().unwrap();
        let at = source.find("example").unwrap();
        let reply = buffer
            .execute_command("dotdir.hierarchy.outgoing-calls", &text, at, at)
            .unwrap();
        for label in ["answer", "Open answer"] {
            let deadline = Instant::now() + Duration::from_secs(15);
            loop {
                if let Ok(result) = reply.try_recv() {
                    panic!("expected hierarchy picker for {label}, got {result:?}")
                }
                match notices.recv_timeout(Duration::from_millis(100)) {
                    Ok(Notice::Prompt(update)) => {
                        if let Some(row) = update
                            .request
                            .state
                            .as_ref()
                            .and_then(|s| s.rows.as_ref())
                            .and_then(|rows| rows.iter().find(|r| r.label == label))
                        {
                            update
                                .route
                                .event(json!({"kind":"selection","ids":[row.id]}));
                            update.route.event(json!({"kind":"accept"}));
                            break;
                        }
                    }
                    Ok(Notice::Failed { error, .. }) => panic!("{error}"),
                    _ => {}
                }
                assert!(Instant::now() < deadline, "missing hierarchy item {label}");
            }
        }
        let result = reply.recv_blocking().unwrap().unwrap();
        assert!(
            result["location"]["uri"]
                .as_str()
                .unwrap()
                .ends_with("/helper.rs"),
            "{result}"
        );
        assert_eq!(result["location"]["range"]["start"]["line"], 1);
        if std::env::var_os("DOTDIR_TEST_WEBVIEW_EXE").is_some() {
            buffer
                .execute_command("rust-analyzer.viewCrateGraph", &text, 0, 0)
                .unwrap()
                .recv_blocking()
                .unwrap()
                .unwrap();
        }
        assert!(!query(&buffer, "textDocument/hover", 2, 14).is_null());

        buffer.change(Rope::from("pub fn sample() -> u32 { 1 + 2 }"));
        let edited = exercise_code_action(&buffer, &notices, Position::new(0, 27), "Flip binary");
        assert!(edited.contains("2 + 1"), "{edited}");
    }

    #[test]
    fn standard_semantic_tokens_prefer_ranges_and_require_a_usable_legend() {
        let legend = json!({"tokenTypes":["function"],"tokenModifiers":[]});
        for (provider, expected) in [
            (
                json!({"range":{},"full":true,"legend":legend}),
                Some(SemanticMode::Range),
            ),
            (
                json!({"range":false,"full":{"delta":true},"legend":legend}),
                Some(SemanticMode::Full),
            ),
            (
                json!({"range":true,"legend":{"tokenTypes":[],"tokenModifiers":[]}}),
                None,
            ),
            (json!({"full":true}), None),
            (json!({"legend":legend}), None),
        ] {
            let mut providers = EditorProviders::default();
            providers.negotiate_semantics(&provider);
            assert_eq!(providers.semantic_tokens, expected);
            assert_eq!(providers.semantic_legend.is_some(), expected.is_some());
        }
    }

    #[test]
    #[ignore = "requires DOTDIR_TEST_BINARY"]
    fn bundled_typescript_unsaved_projection_roundtrip() {
        use dotdir_core::projection::{Output, Provider, Span};
        struct Template;
        impl Provider for Template {
            fn project(&self, _: &Path, source: &str) -> Result<Vec<Output>, String> {
                // Strip template delimiters and inject a synthetic Unicode prefix.
                let body = &source[2..source.len() - 2];
                let prefix = "/* 🦀 */ ";
                Ok(vec![Output {
                    id: "template".into(),
                    language: "typescriptreact".into(),
                    text: format!("{prefix}{body}"),
                    spans: vec![Span {
                        source: 2..source.len() - 2,
                        generated: prefix.len()..prefix.len() + body.len(),
                    }],
                }])
            }
        }
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(
            root.join("tsconfig.json"),
            r#"{"compilerOptions":{"jsx":"preserve"}}"#,
        )
        .unwrap();
        let path = root.join("Page.template");
        let virtual_path = root.join("Page.template.tsx");
        let (tx, rx) = mpsc::channel();
        let mut servers =
            LanguageServers::new(root.join("profile"), ExtensionLogs::default(), move |n| {
                let _ = tx.send(n);
            });
        let mut project = servers
            .typescript_project(&virtual_path, "typescriptreact")
            .unwrap();
        let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
        project.trusted = false;
        assert!(
            servers
                .attach_typescript(
                    project.clone(),
                    3,
                    &path,
                    Rope::from(""),
                    "typescriptreact",
                    exe.clone()
                )
                .is_none()
        );
        project.trusted = true;
        servers
            .projections
            .insert("template".into(), Arc::new(Template));
        let mut live = None;
        for name in ["first", "renamed"] {
            let source = format!("{{{{const {name} = 42; <div>{{{name}}}</div>}}}}");
            let text = Rope::from(source.as_str());
            let buffer = live.get_or_insert_with(|| {
                let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
                let b = servers
                    .attach_typescript(
                        project.clone(),
                        1,
                        &path,
                        text.clone(),
                        "typescriptreact",
                        exe,
                    )
                    .unwrap();
                loop {
                    match rx.recv_timeout(Duration::from_secs(20)).unwrap() {
                        Notice::EditorProviders { .. } => break,
                        Notice::Failed { error, .. } => panic!("{error}"),
                        _ => {}
                    }
                }
                b
            });
            buffer.change(text.clone());
            let cursor = source.rfind(name).unwrap() + 1;
            let pos = wire_position(&text, cursor);
            let reply = query(buffer, "textDocument/definition", pos.line, pos.character);
            let hit = &reply[0];
            assert_eq!(
                hit.get("targetUri").unwrap_or(&hit["uri"]),
                &json!(buffer.uri()),
                "{reply}"
            );
            let range: Range = serde_json::from_value(
                hit.get("targetSelectionRange")
                    .unwrap_or(&hit["range"])
                    .clone(),
            )
            .unwrap();
            assert_eq!(range.start.character as usize, source.find(name).unwrap());
            let hover = query(buffer, "textDocument/hover", 0, pos.character);
            assert!(hover.to_string().contains(name), "{hover}");
            assert!(!virtual_path.exists());
        }
        let other = root.join("Other.template");
        let other_buffer = servers
            .attach_typescript(
                project,
                2,
                &other,
                Rope::from("{{export const shared = 42;}}"),
                "typescriptreact",
                exe,
            )
            .unwrap();
        let source = "{{import {shared} from './Other.template'; shared;}}";
        let buffer = live.unwrap();
        buffer.change(Rope::from(source));
        let reply = query(
            &buffer,
            "textDocument/definition",
            0,
            source.rfind("shared").unwrap() as u32,
        );
        let hit = &reply[0];
        assert_eq!(
            hit.get("targetUri").unwrap_or(&hit["uri"]),
            &json!(other_buffer.uri()),
            "{reply}"
        );
        assert_eq!(
            hit.get("targetSelectionRange").unwrap_or(&hit["range"])["start"]["character"],
            15
        );
    }

    #[test]
    #[ignore = "requires DOTDIR_TEST_BINARY"]
    fn bundled_typescript_typing_annotation() {
        let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = if let Some(path) = std::env::var_os("DOTDIR_TEST_AUTH_FILE") {
            PathBuf::from(path)
        } else {
            fs::write(root.join("tsconfig.json"), "{}").unwrap();
            let path = root.join("auth.ts");
            fs::write(&path, "export const auth = {};").unwrap();
            path
        };
        let source = fs::read_to_string(&path).unwrap();
        let offset = source.find("const auth =").unwrap() + "const auth".len();
        let prefix = &source[..offset];
        let (tx, rx) = mpsc::channel();
        let mut servers = LanguageServers::new(
            root.join("profile"),
            ExtensionLogs::default(),
            move |notice| {
                let _ = tx.send(notice);
            },
        );
        let mut project = servers.typescript_project(&path, "typescript").unwrap();
        project.trusted = true;
        let b = servers
            .attach_typescript(
                project,
                1,
                &path,
                Rope::from(source.as_str()),
                "typescript",
                exe,
            )
            .unwrap();
        loop {
            match rx.recv_timeout(Duration::from_secs(20)).unwrap() {
                Notice::EditorProviders { .. } => break,
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        let line = prefix.matches('\n').count();
        let column = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
        for annotation in [": a", ": an", ": any"] {
            let mut text = source.clone();
            text.insert_str(offset, annotation);
            b.change(Rope::from(text.as_str()));
            let params = json!({"textDocument":{"uri":b.uri()},"position":{"line":line,"character":column+annotation.len()},"context":{"triggerKind":2,"triggerCharacter":annotation.chars().last().unwrap()}});
            let response = b
                .request("textDocument/completion", params)
                .unwrap()
                .recv_blocking()
                .unwrap()
                .unwrap();
            let items = response
                .as_array()
                .or_else(|| response["items"].as_array())
                .unwrap();
            assert!(items.iter().any(|item| item["label"] == "any"));
            if annotation == ": a" {
                let angle = items
                    .iter()
                    .find(|item| item["label"] == "ANGLE_instanced_arrays")
                    .expect("DOM completion");
                let resolved = b
                    .request("completionItem/resolve", angle.clone())
                    .unwrap()
                    .recv_blocking()
                    .unwrap()
                    .unwrap();
                assert_eq!(resolved["documentation"]["kind"], "markdown");
                assert!(
                    resolved["documentation"]["value"]
                        .as_str()
                        .unwrap()
                        .contains("WebGL")
                );
                assert!(
                    resolved["detail"]
                        .as_str()
                        .unwrap()
                        .contains("ANGLE_instanced_arrays")
                );
            }
        }
        let hover = query(&b, "textDocument/hover", line as u32, column as u32 - 1);
        assert!(hover.to_string().contains("any"));
        assert_eq!(fs::read_to_string(path).unwrap(), source);
    }

    #[test]
    #[ignore = "requires DOTDIR_TEST_BINARY"]
    fn bundled_typescript_settings_and_moves() {
        let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(
            root.join("tsconfig.json"),
            r#"{"compilerOptions":{"types":[]}}"#,
        )
        .unwrap();
        let old = root.join("lib.ts");
        let new = root.join("renamed.ts");
        fs::write(&old, "export function twice(n:number){return n*2}").unwrap();
        let path = root.join("main.ts");
        fs::write(&path, "// disk").unwrap();
        let source = "import {twice} from './lib';\nconst result=twice(2);\n";
        fs::write(root.join("closed.ts"), source).unwrap();
        let (tx, rx) = mpsc::channel();
        let mut servers = LanguageServers::new(
            root.join("profile"),
            ExtensionLogs::default(),
            move |notice| {
                let _ = tx.send(notice);
            },
        );
        let mut project = servers.typescript_project(&path, "typescript").unwrap();
        project.trusted = true;
        let b = servers
            .attach_typescript(
                project.clone(),
                1,
                &path,
                Rope::from(source),
                "typescript",
                exe.clone(),
            )
            .unwrap();
        let catalog = crate::configuration::Catalog::builtin();
        let mut settings = vscode::Settings::default();
        servers.configure_typescript(&catalog, &settings);
        loop {
            match rx.recv_timeout(Duration::from_secs(20)).unwrap() {
                Notice::EditorProviders { providers, .. } => {
                    b.providers.replace(providers);
                    break;
                }
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        let ask = |method: &'static str, params| {
            b.request(method, params)
                .unwrap()
                .recv_blocking()
                .unwrap()
                .unwrap()
        };
        let doc = json!({"uri":b.uri()});
        let info = ask("custom/projectInfo", json!({"textDocument":doc}));
        assert!(
            info["configFilePath"]
                .as_str()
                .unwrap_or_default()
                .ends_with("tsconfig.json"),
            "{info}"
        );
        let hints = || {
            ask(
                "textDocument/inlayHint",
                json!({"textDocument":doc,"range":{"start":{"line":0,"character":0},"end":{"line":2,"character":0}}}),
            )
        };
        assert_eq!(hints()[0]["label"][0]["value"], "n");
        settings.configuration.insert(
            "js/ts.inlayHints.parameterNames.enabled".into(),
            json!("none"),
        );
        servers.configure_typescript(&catalog, &settings);
        assert!(hints().as_array().is_none_or(Vec::is_empty));
        assert!(
            !ask(
                "textDocument/formatting",
                json!({"textDocument":doc,"options":{"tabSize":2,"insertSpaces":true}})
            )
            .as_array()
            .unwrap()
            .is_empty()
        );
        let list = ask(
            "textDocument/completion",
            json!({"textDocument":doc,"position":{"line":1,"character":15}}),
        );
        let item = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["label"] == "twice")
            .unwrap();
        let resolved = ask("completionItem/resolve", item.clone());
        assert!(resolved.to_string().contains("number"), "{resolved}");
        let mut listeners = RenameListeners::default();
        servers.collect_rename_listeners(&old, &new, &mut listeners);
        let (tx, rx) = mpsc::channel();
        listeners.prepare(&old, &new, tx);
        let batch = rx
            .into_iter()
            .find_map(|m| match m {
                MovePreparation::Edits(e) => Some(e),
                _ => None,
            })
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "// disk");
        assert_eq!(fs::read_to_string(root.join("closed.ts")).unwrap(), source);
        fs::rename(&old, &new).unwrap();
        assert_eq!(batch.into_files(&old, &new).unwrap().len(), 2);
        servers.restart_session(b.session());
        let next = servers
            .attach_typescript(project, 1, &path, Rope::from(source), "typescript", exe)
            .unwrap();
        assert_ne!(next.session(), b.session());
    }

    #[test]
    #[ignore = "requires DOTDIR_TEST_BINARY"]
    fn bundled_typescript_import_actions_and_quick_fixes() {
        let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(
            root.join("tsconfig.json"),
            r#"{"compilerOptions":{"types":[],"noUnusedLocals":true}}"#,
        )
        .unwrap();
        fs::write(
            root.join("lib.ts"),
            "export const zebra=0, apple=1, missing=2, unused=3;",
        )
        .unwrap();
        let path = root.join("main.ts");
        fs::write(&path, "// disk").unwrap();
        let source =
            "import { zebra, unused, apple } from './lib';\nconsole.log(apple, zebra, missing);\n";
        let text = Rope::from(source);
        let (tx, rx) = mpsc::channel();
        let mut servers = LanguageServers::new(
            root.join("profile"),
            ExtensionLogs::default(),
            move |notice| {
                let _ = tx.send(notice);
            },
        );
        let mut project = servers.typescript_project(&path, "typescript").unwrap();
        project.trusted = true;
        let b = servers
            .attach_typescript(project, 1, &path, text.clone(), "typescript", exe)
            .unwrap();
        let diagnostic = loop {
            match rx.recv_timeout(Duration::from_secs(20)).unwrap() {
                Notice::EditorProviders { providers, .. } => {
                    b.providers.replace(providers);
                }
                Notice::Diagnostics { items, .. } => {
                    let range = items
                        .iter()
                        .find(|d| d.message.contains("Cannot find name 'missing'"))
                        .map(|d| d.range);
                    b.report.replace(items);
                    if let Some(range) = range {
                        break range;
                    }
                }
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        };
        let full = Range::new(Position::new(0, 0), wire_position(&text, text.len()));
        for (kind, expected) in [
            ("source.organizeImports", "apple, zebra"),
            ("source.sortImports", "apple, unused, zebra"),
            ("source.removeUnusedImports", "zebra, apple"),
            ("quickfix", "missing"),
        ] {
            let range = if kind == "quickfix" {
                diagnostic
            } else {
                assert!(b.supports_source(kind));
                full
            };
            let params = b.native_action_params(range, kind).unwrap();
            let result = b
                .request("textDocument/codeAction", params)
                .unwrap()
                .recv_blocking()
                .unwrap()
                .unwrap();
            let actions: Vec<CodeAction> = serde_json::from_value(result).unwrap();
            let action = actions
                .into_iter()
                .find(|a| {
                    a.kind
                        .as_ref()
                        .is_some_and(|k| kind_matches(k.as_str(), kind))
                })
                .unwrap_or_else(|| panic!("missing {kind}"));
            assert!(action.edit.is_none());
            let mut changes: Vec<vscode::WorkspaceChange> =
                serde_json::from_value(action.data.unwrap()).unwrap();
            assert_eq!(changes.len(), 1);
            let vscode::WorkspaceChange::Text(file) = changes.pop().unwrap() else {
                panic!()
            };
            assert_eq!(file.uri.as_str(), b.uri());
            assert!(file.prepare(&Rope::from("changed")).is_err());
            let batch = file.prepare(&text).unwrap();
            let mut edited = source.to_string();
            edited.replace_range(batch.range, &batch.text);
            assert!(
                edited.lines().next().unwrap().contains(expected),
                "{kind}: {edited}"
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), "// disk");
        }
    }
    fn exercise_code_action(
        buffer: &Buffer,
        notices: &mpsc::Receiver<Notice>,
        pos: Position,
        title: &str,
    ) -> String {
        let actions = buffer.request("textDocument/codeAction", json!({
            "textDocument":{"uri":buffer.uri}, "version":buffer.revision(), "range":Range::new(pos,pos)
        })).unwrap().recv_blocking().unwrap().unwrap();
        let action = actions
            .as_array()
            .unwrap()
            .iter()
            .find(|action| {
                action["title"]
                    .as_str()
                    .is_some_and(|t| t.to_lowercase().contains(&title.to_lowercase()))
            })
            .unwrap_or_else(|| panic!("Missing {title}: {actions}"));
        let request = buffer.request("dotdir/performCodeAction", json!({
            "textDocument":{"uri":buffer.uri}, "anchor":pos,"active":pos,"action":action["data"]
        })).unwrap();
        accept_workspace_edit(buffer, notices, request)
    }

    fn accept_workspace_edit(
        buffer: &Buffer,
        notices: &mpsc::Receiver<Notice>,
        request: async_channel::Receiver<Result<Value>>,
    ) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(result) = request.try_recv() {
                panic!("Action finished without an edit: {result:?}");
            }
            let notice = notices.recv_timeout(Duration::from_millis(100));
            // rust-analyzer can open and show the live editor before applying an assist.
            if let Ok(Notice::Window(
                peer,
                crate::extension_window::Event::Document {
                    owner: _,
                    id,
                    request: operation,
                },
            )) = notice
            {
                use crate::app::extension_documents::Request;
                let revision = || format!("{}:{}", buffer.id, buffer.revision());
                let uri = match operation {
                    Request::Open { uri, .. } | Request::Show { uri, .. } => uri,
                    _ => panic!("unexpected document request"),
                };
                assert_eq!(uri, buffer.uri());
                let path = uri_to_path(&uri.parse().unwrap()).unwrap();
                let mut value = json!(vscode::editor_snapshot(
                    &path,
                    buffer.revision() as u64,
                    &buffer.text.borrow(),
                    0..0,
                    false
                ));
                value["uri"] = json!(uri);
                value["revision"] = json!(revision());
                value["isDirty"] = json!(true);
                value["column"] = json!(1);
                (peer.upgrade().unwrap().0)(
                    json!({"kind":"documentResponse","id":id,"value":value}),
                );
                continue;
            }
            if let Ok(Notice::WorkspaceEdit {
                session,
                origin: WorkspaceEditOrigin::Command { document, revision },
                mut files,
                respond,
            }) = notice
            {
                assert_eq!(
                    (session, document, revision),
                    (buffer.session(), buffer.id, buffer.revision())
                );
                assert_eq!(files.len(), 1);
                let vscode::WorkspaceChange::Text(file) = files.pop().unwrap() else {
                    panic!("expected text edit")
                };
                assert_eq!(file.uri.as_str(), buffer.uri());
                let draft = buffer.text.borrow().clone();
                let batch = file.prepare(&draft).unwrap();
                let mut edited = draft.to_string();
                edited.replace_range(batch.range, &batch.text);
                let updated = buffer
                    .acknowledge_workspace_text(&Rope::from(edited.as_str()))
                    .unwrap();
                respond(json!([updated]));
                request.recv_blocking().unwrap().unwrap();
                return edited;
            }
            assert!(
                Instant::now() < deadline,
                "Code action did not submit a workspace edit"
            );
        }
    }

    #[test]
    #[ignore = "requires Node.js 22.15 or newer"]
    fn both_node_hosts_read_contributed_defaults_and_scoped_overrides() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        fs::write(root.join("package.json"), "{}")?;
        let defaults = root.join("defaults");
        fs::create_dir(&defaults)?;
        let manifest = match std::env::var_os("DOTDIR_TEST_PYREFLY_MANIFEST") {
            Some(path) => fs::read(path)?,
            None => serde_json::to_vec(&json!({
                "publisher":"meta", "name":"pyrefly", "version":"1",
                "contributes":{"configurationDefaults":{
                    "basedpyright.disableLanguageServices":true,
                    "editor.semanticTokenColorCustomizations":{"rules":{"variable.readonly:python":{"bold":true}}}
                }}
            }))?,
        };
        fs::write(defaults.join("package.json"), manifest)?;
        for name in ["command", "language"] {
            let dir = root.join(name);
            fs::create_dir(&dir)?;
            let events = if name == "language" {
                vec!["onLanguage:typescript"]
            } else {
                vec![]
            };
            fs::write(dir.join("package.json"), json!({
                "publisher":"fixture","name":name,"version":"1","main":"main.cjs",
                "capabilities":{"untrustedWorkspaces":{"supported":"limited","restrictedConfigurations":["fixture.binary"]}},
                "activationEvents":events,"contributes":{"commands":[{"command":"fixture.inspect","title":"Inspect"}]}
            }).to_string())?;
            fs::write(
                dir.join("main.cjs"),
                r#"
                const assert = require('node:assert/strict');
                const v = require('vscode');
                exports.activate = context => v.commands.registerCommand('fixture.inspect', async () => {
                    await context.workspaceState.update('probe', {ok:true});
                    assert.deepEqual(context.workspaceState.get('probe'), {ok:true});
                    const config = v.workspace.getConfiguration('basedpyright');
                    const info = config.inspect('disableLanguageServices');
                    assert.equal(info.defaultValue, true);
                    assert.equal(info.globalValue, false);
                    assert.equal(info.workspaceValue, true);
                    assert.equal(config.get('disableLanguageServices'), true);
                    const editor = v.workspace.getConfiguration('editor', { languageId:'typescript' });
                    const rules = editor.get('semanticTokenColorCustomizations.rules');
                    assert.equal(rules['variable.readonly:python'].bold, true);
                    assert.equal(rules.function, '#123456');
                    assert.equal(editor.get('inlayHints.enabled'), 'off');
                    const scope = { languageId:'typescript' };
                    assert.equal(v.workspace.getConfiguration('fixture', scope).get('binary'), v.workspace.isTrusted ? 'project' : 'user');
                    if (!v.workspace.isTrusted) {
                        await assert.rejects(() => v.workspace.getConfiguration('fixture', scope).update('binary', 'changed', 2, true));
                    }
                    let changed = 0;
                    const sub = v.workspace.onDidChangeConfiguration(e => {
                        if (e.affectsConfiguration('fixture.setting', scope)) changed++;
                    });
                    for (const value of ['written', null, undefined]) {
                        await v.workspace.getConfiguration('fixture', scope).update('setting', value, 3, true);
                        assert.equal(v.workspace.getConfiguration('fixture', scope).inspect('setting')?.workspaceLanguageValue, value);
                    }
                    assert.equal(changed, 3);
                    if (!v.workspace.isTrusted) {
                        // The language host must see its own user writes immediately,
                        // even if the live notification also delivers the same values.
                        for (const [target,value] of [[v.ConfigurationTarget.Global,'python3'],[true,undefined]]) {
                            await v.workspace.getConfiguration('fixture', scope).update('setting', value, target, true);
                            const info = v.workspace.getConfiguration('fixture', scope).inspect('setting');
                            assert.equal(info?.globalLanguageValue, value);
                            assert.equal(info?.workspaceLanguageValue, undefined);
                        }
                        assert.equal(changed, 5);
                    }
                    sub.dispose();
                });
            "#,
            )?;
        }
        let mut settings = vscode::Settings {
            enabled: vec!["fixture.command".into(), "fixture.language".into()],
            ..Default::default()
        };
        let key = "basedpyright.disableLanguageServices";
        settings.configuration.insert(key.into(), json!(false));
        settings
            .configuration
            .insert("fixture.binary".into(), json!("user"));
        settings.configuration.insert(
            crate::configuration::SEMANTIC.into(),
            json!({"rules":{"function":"#123456"}}),
        );
        let workspace = settings.workspaces.entry(root.clone()).or_default();
        workspace.insert(key.into(), json!(true));
        fs::create_dir(root.join(".vscode"))?;
        fs::write(
            crate::project_settings::path(&root),
            r#"{
            // Shared by both hosts.
            "[typescript]":{"editor.inlayHints.enabled":"off","fixture.binary":"project",},
        }"#,
        )?;
        let packages = vscode::discover(&root, &settings);
        let path = root.join("file.ts");
        fs::write(&path, "")?;
        let text = Rope::from("");
        let (tx, events) = mpsc::channel();
        let mut host = vscode::Host::new(
            root.join("cache"),
            root.join("state.sqlite3"),
            ExtensionLogs::default(),
            move |e| {
                let _ = tx.send(e);
            },
        );
        host.set_workspace(Some(root.clone()), true, &settings)?;
        let ext = packages.iter().find(|e| e.id == "fixture.command").unwrap();
        let snapshot = vscode::editor_snapshot(&path, 1, &text, 0..0, false);
        host.run(
            &settings,
            &packages,
            ext.invocation(&ext.commands[0], 1, snapshot),
            1,
            text.clone(),
        )?;
        loop {
            match events.recv_timeout(Duration::from_secs(10))?.reply? {
                vscode::Reply::UpdateConfiguration {
                    id,
                    directory,
                    update,
                } => host.update_configuration(id, &directory, update, &settings)?,
                vscode::Reply::Done { error, .. } => {
                    if let Some(e) = error {
                        return Err(e.into());
                    }
                    break;
                }
                _ => {}
            }
        }
        let (tx, events) = mpsc::channel();
        let mut servers =
            LanguageServers::new(root.join("profile"), ExtensionLogs::default(), move |e| {
                let _ = tx.send(e);
            });
        let ext = packages
            .iter()
            .find(|e| e.id == "fixture.language")
            .unwrap();
        let project = servers.project_for(&path, ext, "typescript").unwrap();
        assert!(!project.trusted);
        let buffer = servers
            .attach_project(
                project,
                1,
                &path,
                text.clone(),
                "typescript",
                ext,
                &settings,
            )
            .unwrap();
        while !buffer.command_available("fixture.inspect") {
            if let Notice::Failed { error, .. } = events.recv_timeout(Duration::from_secs(10))? {
                bail!("{error}");
            }
        }
        let result = buffer.execute_command("fixture.inspect", &text, 0, 0)?;
        for remove in [false, true] {
            loop {
                match events.recv_timeout(Duration::from_secs(10))? {
                    Notice::UserConfiguration {
                        session,
                        update,
                        respond,
                    } => {
                        assert_eq!(servers.extension_session_trust(session), Some(false));
                        assert_eq!(update.key, "fixture.setting");
                        assert_eq!(update.language.as_deref(), Some("typescript"));
                        assert_eq!(update.remove, remove);
                        if remove {
                            settings.configuration.remove("[typescript]");
                        } else {
                            assert_eq!(update.value, "python3");
                            settings.configuration.insert(
                                "[typescript]".into(),
                                json!({"fixture.setting":update.value}),
                            );
                        }
                        servers.user_configuration_changed(&settings.configuration);
                        respond(json!({"values":settings.configuration}));
                        break;
                    }
                    Notice::Failed { error, .. } => bail!("{error}"),
                    _ => {}
                }
            }
        }
        result.recv_blocking()??;
        Ok(())
    }

    #[test]
    #[ignore = "requires Node.js 22.15 or newer"]
    fn workspace_create_delete_participants() -> Result<()> {
        use crate::operations::{Operation, OperationEvent, OperationKind};
        use dotdir_core::copy::CopyOptions;
        use sha2::{Digest, Sha256};
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        fs::write(root.join("package.json"), "{}")?;
        let ext = root.join("extension");
        fs::create_dir(&ext)?;
        fs::write(ext.join("package.json"),json!({"publisher":"fixture","name":"events","version":"1.0.0","main":"main.cjs","activationEvents":["onLanguage:typescript"],"contributes":{"commands":[{"command":"fixture.ready","title":"Ready"}]}}).to_string())?;
        fs::write(
            ext.join("main.cjs"),
            include_str!("../tests/fixtures/file-events.cjs"),
        )?;
        let settings = vscode::Settings {
            enabled: vec!["fixture.events".into()],
            ..Default::default()
        };
        let ext = vscode::discover(&root, &settings);
        let path = root.join("open.ts");
        fs::write(&path, "disk")?;
        fs::write(root.join("closed.ts"), "closed")?;
        let (tx, rx) = mpsc::channel();
        let mut servers =
            LanguageServers::new(root.join("profile"), Default::default(), move |n| {
                let _ = tx.send(n);
            });
        let b = servers
            .attach_extension(
                1,
                &path,
                Rope::from("disk"),
                "typescript",
                &ext[0],
                &settings,
            )
            .unwrap();
        while !b.command_available("fixture.ready") {
            if let Notice::Failed { error, .. } = rx.recv_timeout(Duration::from_secs(10))? {
                bail!("{error}")
            }
        }
        b.change(Rope::from("dirty"));
        let run = |op: Operation, cancel: bool, fail: bool| -> Result<usize> {
            let mut committed = 0;
            loop {
                match op.events.recv_timeout(Duration::from_secs(10))? {
                    OperationEvent::PrepareChange(kind, p, ready) => {
                        let mut listeners = RenameListeners::default();
                        servers.collect_file_listeners(&p, &p, Some(kind), &mut listeners);
                        if cancel {
                            op.token.cancel()
                        }
                        listeners.prepare_change(&p, kind, ready);
                    }
                    OperationEvent::Committed(kind, p, edits) => {
                        assert!(!cancel && !fail);
                        committed += 1;
                        assert_eq!(p.exists(), kind == FileChange::Create);
                        assert_eq!(edits.len(), 1);
                        let files = edits.into_iter().next().unwrap().into_files(&p, &p)?;
                        assert_eq!(files.len(), 2);
                        for f in files {
                            let expected = if uri_to_path(&f.uri).unwrap() == path {
                                "dirty"
                            } else {
                                "closed"
                            };
                            assert_eq!(
                                f.digest,
                                <[u8; 32]>::from(Sha256::digest(expected.as_bytes()))
                            );
                            assert_eq!(f.edits[0].new_text, format!("// {kind:?}\n"));
                        }
                        let mut listeners = RenameListeners::default();
                        servers.collect_file_listeners(&p, &p, Some(kind), &mut listeners);
                        listeners.committed(&p, kind);
                    }
                    OperationEvent::Settled(result) => {
                        assert_eq!(result.is_err(), fail, "{result:?}");
                        return Ok(committed);
                    }
                    _ => {}
                }
            }
        };
        let create = |name: &str, folder| {
            Operation::create_entry(
                2,
                root.clone().into(),
                vec![root.join(name).into()],
                folder,
                Filesystems::new(Default::default()),
            )
        };
        assert_eq!(run(create("new.ts", false), false, false)?, 1);
        assert_eq!(run(create("new.ts", false), false, false)?, 0);
        assert_eq!(run(create("folder", true), false, false)?, 1);
        assert_eq!(run(create("cancel.ts", false), true, false)?, 0);
        assert!(!root.join("cancel.ts").exists());
        let delete = |name: &str| {
            Operation::start(
                3,
                OperationKind::DeletePermanently,
                vec![root.join(name)],
                PathBuf::new(),
                CopyOptions::default(),
            )
        };
        assert_eq!(run(delete("missing"), false, true)?, 0);
        assert_eq!(run(delete("new.ts"), false, false)?, 1);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let log = fs::read_to_string(root.join("events"))?;
            if log.ends_with("didDelete new.ts\n") {
                assert_eq!(
                    log.lines()
                        .filter(|s| s.starts_with("did"))
                        .collect::<Vec<_>>(),
                    ["didCreate new.ts", "didCreate folder", "didDelete new.ts"]
                );
                break;
            }
            ensure!(Instant::now() < deadline, "{log}");
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires Node.js 22.15 or newer"]
    fn language_editing_provider_roundtrip() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let ext = root.join("extension");
        fs::create_dir(&ext)?;
        fs::write(ext.join("package.json"),json!({"name":"editing","publisher":"fixture","version":"1.0.0","main":"main.cjs","activationEvents":["onLanguage:typescript"],"contributes":{"commands":[{"command":"fixture.dispose","title":"Dispose"}]}}).to_string())?;
        fs::write(
            ext.join("main.cjs"),
            r#"
exports.activate = () => {
  const v = require('vscode');
  let calls = 0;
  const registrations = [
    v.languages.setLanguageConfiguration('typescript', {
      comments:{lineComment:{comment:'//',noIndent:true},blockComment:['/*','*/']},
      autoClosingPairs: [{open:'«',close:'»'}],
      indentationRules: {increaseIndentPattern:/BEGIN$/,decreaseIndentPattern:/^END/}
    }),
    v.languages.registerOnTypeFormattingEditProvider('typescript', {
      async provideOnTypeFormattingEdits(doc,pos,ch,options) {
        // Hold the second response until the debounced document change arrives.
        if (++calls === 2) await new Promise(resolve => {
          const listener = v.workspace.onDidChangeTextDocument(() => {
            listener.dispose();
            resolve();
          });
        });
        return [{range:new v.Range(0,0,0,0),newText:ch.repeat(options.tabSize)}];
      }
    }, ';'),
    v.languages.registerLinkedEditingRangeProvider('typescript', {
      provideLinkedEditingRanges() {
        return new v.LinkedEditingRanges([new v.Range(0,1,0,4),new v.Range(0,7,0,10)],/[a-z]+/);
      }
    })
  ];
  v.commands.registerCommand('fixture.dispose',()=>registrations.forEach(d=>d.dispose()));
};
"#,
        )?;
        let settings = vscode::Settings {
            enabled: vec!["fixture.editing".into()],
            ..Default::default()
        };
        let extensions = vscode::discover(&root, &settings);
        let path = root.join("source.ts");
        let text = Rope::from("<tag></tag>;");
        fs::write(&path, text.to_string())?;
        let (send, rx) = mpsc::channel();
        let mut servers =
            LanguageServers::new(root.join("profile"), ExtensionLogs::default(), move |n| {
                let _ = send.send(n);
            });
        let buffer = servers
            .attach_extension(
                1,
                &path,
                text.clone(),
                "typescript",
                &extensions[0],
                &settings,
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        let wait = |enabled| -> Result<EditorProviders> {
            loop {
                match rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))? {
                    Notice::EditorProviders { providers, .. }
                        if providers.linked_editing == enabled =>
                    {
                        return Ok(providers);
                    }
                    Notice::Failed { error, .. } => bail!("{error}"),
                    _ => {}
                }
            }
        };
        let p = wait(true)?;
        assert_eq!(p.on_type_triggers, vec![";"]);
        let config = p.language_configuration.unwrap();
        assert_eq!(config["comments"]["lineComment"]["noIndent"], true);
        assert_eq!(config["comments"]["blockComment"][1], "*/");
        assert_eq!(config["autoClosingPairs"][0]["close"], "»");
        assert_eq!(
            config["indentationRules"]["increaseIndentPattern"],
            "BEGIN$"
        );
        let links = query(&buffer, "textDocument/linkedEditingRange", 0, 2);
        assert_eq!(links["wordPattern"], "[a-z]+");
        assert_eq!(links["ranges"][1]["start"]["character"], 7);
        let format = || {
            buffer.request("textDocument/onTypeFormatting",json!({"textDocument":{"uri":buffer.uri},"position":{"line":0,"character":12},"ch":";","options":{"tabSize":2,"insertSpaces":true}}))
        };
        assert_eq!(format()?.recv_blocking()??[0]["newText"], ";;");
        let pending = format()?;
        let changed = Rope::from("<tag></tag>;x");
        buffer.change(changed.clone());
        assert!(pending.recv_blocking()??.is_null());
        buffer
            .execute_command("fixture.dispose", &changed, 0, 0)?
            .recv_blocking()??;
        let p = wait(false)?;
        assert!(p.language_configuration.is_none() && p.on_type_triggers.is_empty());
        Ok(())
    }

    #[test]
    #[ignore = "requires Node.js 22.15 or newer and Git"]
    fn native_git_dependency_in_language_host() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let repo = root.join("repo");
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q", "-b", "main"])
                .arg(&repo)
                .status()?
                .success()
        );
        fs::write(repo.join("sample"), "hello")?;
        let path = repo.join("source.ts");
        fs::write(&path, "")?;
        let ext = root.join("extension");
        fs::create_dir(&ext)?;
        fs::write(ext.join("package.json"),json!({"name":"client","publisher":"fixture","version":"1.0.0","main":"main.cjs","extensionDependencies":["vscode.git","vscode.git-base"],"activationEvents":["onLanguage:typescript"],"contributes":{"commands":[{"command":"fixture.run","title":"Run"}]}}).to_string())?;
        fs::write(
            ext.join("main.cjs"),
            include_str!("../tests/fixtures/native-git.cjs"),
        )?;
        let settings = vscode::Settings {
            enabled: vec!["fixture.client".into()],
            ..Default::default()
        };
        let extensions = vscode::discover(&root, &settings);
        let (send, notices) = mpsc::channel();
        let mut servers =
            LanguageServers::new(root.join("profile"), ExtensionLogs::default(), move |n| {
                let _ = send.send(n);
            });
        let text = Rope::from("");
        let buffer = servers
            .attach_extension(
                1,
                &path,
                text.clone(),
                "typescript",
                &extensions[0],
                &settings,
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !buffer.command_available("fixture.run") {
            if let Notice::Failed { error, .. } =
                notices.recv_timeout(deadline.saturating_duration_since(Instant::now()))?
            {
                bail!("{error}")
            }
        }
        buffer
            .execute_command("fixture.run", &text, 0, 0)?
            .recv_blocking()??;
        Ok(())
    }

    #[test]
    #[ignore = "requires Node.js 22.15 or newer"]
    fn language_host_serves_files_while_a_command_awaits_workspace_fs() -> Result<()> {
        use crate::filesystems::ProviderPath;
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let ext = root.join("extension");
        fs::create_dir(&ext)?;
        fs::write(ext.join("package.json"), json!({
            "name":"fs","publisher":"fixture","version":"1.0.0","main":"main.cjs","extensionDependencies":["fixture.helper"],
            "activationEvents":["onLanguage:typescript"],"contributes":{"commands":[{"command":"fixture.readVfs","title":"Read VFS"}]}
        }).to_string())?;
        let helper = root.join("helper");
        fs::create_dir(&helper)?;
        fs::write(helper.join("package.json"),json!({"publisher":"fixture","name":"helper","version":"1.0.0","main":"main.cjs","engines":{"node":">=22.15"}}).to_string())?;
        fs::write(helper.join("main.cjs"), "exports.activate=()=>process.pid")?;
        fs::write(
            ext.join("main.cjs"),
            concat!(
                "require('node:assert').equal(require('vscode').extensions.getExtension('fixture.helper').exports,process.pid);\n",
                include_str!("../tests/fixtures/workspace-fs.cjs")
            ),
        )?;
        let settings = vscode::Settings {
            enabled: vec!["fixture.fs".into(), "fixture.helper".into()],
            ..Default::default()
        };
        let extensions = vscode::discover(&root, &settings);
        let path = root.join("source.ts");
        fs::write(&path, "")?;
        let logs = ExtensionLogs::default();
        logs.append("fixture", "hello from the language host");
        let files = Filesystems::new(logs.clone());
        let (send, notices) = mpsc::channel();
        let mut servers = LanguageServers::new(root.join("profile"), logs, move |n| {
            let _ = send.send(n);
        });
        let text = Rope::from("");
        let buffer = servers
            .attach_extension(
                1,
                &path,
                text.clone(),
                "typescript",
                &extensions[0],
                &settings,
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let next = || notices.recv_timeout(deadline.saturating_duration_since(Instant::now()));
        while !buffer.command_available("fixture.readVfs")
            || files.check(&ProviderPath::root("test-mem")).is_err()
        {
            match next()? {
                Notice::Filesystem { endpoint, message } => {
                    files.handle_vscode_fs(endpoint, message)?;
                }
                Notice::Failed { error, .. } => bail!("{error}"),
                _ => {}
            }
        }
        let reply = buffer.execute_command("fixture.readVfs", &text, 0, 0)?;
        loop {
            if let Notice::Filesystem { endpoint, message } = next()? {
                let waiting =
                    message["op"] == "request" && message["params"]["method"] == "readFile";
                if waiting {
                    // The command is parked on its native read. A panel must still
                    // be able to call a provider in that very same Node process.
                    assert_eq!(
                        files.read_directory(&ProviderPath::root("test-mem"))?.len(),
                        1
                    );
                }
                files.handle_vscode_fs(endpoint, message)?;
                if waiting {
                    break;
                }
            }
        }
        reply.recv_blocking()??;
        let output = files.read_file(
            &ProviderPath::root("test-mem").child("from-log".into()),
            4096,
            &dotdir_core::copy::CancelToken::new(),
        )?;
        assert!(String::from_utf8(output)?.contains("hello from the language host"));
        Ok(())
    }

    #[test]
    #[ignore = "requires DOTDIR_TEST_BINARY and the installed TypeScript 7 extension"]
    fn switch_typescript_providers_with_unsaved_text() {
        use crate::typescript::{SETTING, Selection};
        let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = root.join("main.ts");
        fs::write(&path, "").unwrap();
        fs::write(root.join("tsconfig.json"), "{}").unwrap();
        fs::create_dir(root.join(".vscode")).unwrap();
        let extensions = vscode::discover(
            &std::env::var_os("DOTDIR_TEST_TYPESCRIPT_EXTENSIONS")
                .map(PathBuf::from)
                .unwrap_or_else(installed_extensions_root),
            &vscode::Settings::default(),
        );
        let mut settings = vscode::Settings {
            enabled: vec!["typescriptteam.native-preview".into()],
            ..Default::default()
        };
        let (ext, _) = vscode::language_extension(&extensions, &settings, &path).unwrap();
        let sdk = installed_typescript_sdk(ext, if cfg!(windows) { "tsc.exe" } else { "tsc" });
        settings
            .configuration
            .insert("js/ts.experimental.useTsgo".into(), json!(true));
        settings
            .configuration
            .insert("js/ts.tsdk.path".into(), json!(sdk));
        let catalog = crate::configuration::Catalog::builtin();
        let mut servers = LanguageServers::new(root.clone(), ExtensionLogs::default(), |_| {});
        let text = Rope::from("const unsaved = 123;\nunsaved;");
        let mut buffer: Option<Rc<Buffer>> = None;
        for mode in ["external", "bundled", "disabled", "auto"] {
            fs::write(
                root.join(".vscode/settings.json"),
                json!({(SETTING):mode}).to_string(),
            )
            .unwrap();
            settings
                .project_layers
                .insert(root.clone(), crate::project_settings::read(&root).unwrap());
            let selection = Selection::load(&root, "typescript", true, &catalog, &mut settings);
            let old = buffer.take().map(|b| {
                b.close();
                b.session()
            });
            buffer = match selection
                .mode
                .external(|| vscode::language_extension(&extensions, &settings, &path))
            {
                Ok(Some((ext, lang))) => {
                    servers.attach_extension(1, &path, text.clone(), lang, ext, &settings)
                }
                Ok(None) => {
                    let mut project = servers.typescript_project(&path, "typescript").unwrap();
                    project.trusted = true;
                    servers.attach_typescript(
                        project,
                        1,
                        &path,
                        text.clone(),
                        "typescript",
                        exe.clone(),
                    )
                }
                Err(_) => None,
            };
            if let Some(id) = old {
                servers.retire_unused(id);
            }
            if mode == "disabled" {
                assert!(buffer.is_none());
                assert!(servers.sessions.is_empty());
                continue;
            }
            let b = buffer.as_ref().unwrap();
            assert_eq!(servers.sessions.len(), 1);
            assert_eq!(
                b.extension_id(),
                if mode == "bundled" {
                    crate::typescript::ID
                } else {
                    "typescriptteam.native-preview"
                }
            );
            assert!(
                query(b, "textDocument/hover", 1, 2)
                    .to_string()
                    .contains("unsaved")
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), "");
        }
    }

    #[test]
    #[ignore = "requires the locally installed TypeScript 7 extension"]
    fn installed_typescript_serves_a_live_unsaved_buffer() {
        let root = std::env::var_os("DOTDIR_TEST_TYPESCRIPT_EXTENSIONS")
            .map(PathBuf::from)
            .unwrap_or_else(installed_extensions_root);
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().canonicalize().unwrap();
        let path = project.join("sample #1.ts");
        let input = "const answer: number = \"wrong\";\nanswer;\n\nimport { greet } from 'source-probe';\ngreet();\n";
        fs::write(&path, input).unwrap();
        fs::write(
            project.join("tsconfig.json"),
            r#"{"compilerOptions":{"types":[],"module":"NodeNext","moduleResolution":"NodeNext"}}"#,
        )
        .unwrap();
        let dependency = project.join("node_modules/source-probe");
        fs::create_dir_all(&dependency).unwrap();
        fs::write(
            dependency.join("package.json"),
            r#"{"name":"source-probe","version":"1.0.0","types":"index.d.ts","main":"index.js"}"#,
        )
        .unwrap();
        fs::write(
            dependency.join("index.d.ts"),
            "export function greet(): string;\n",
        )
        .unwrap();
        let implementation = dependency.join("index.js");
        fs::write(
            &implementation,
            "// Implementation\nexports.greet = function greet() { return 'hello'; };\n",
        )
        .unwrap();
        let (events, notices) = mpsc::channel();
        let extensions = vscode::discover(&root, &vscode::Settings::default());
        let mut settings = vscode::Settings {
            enabled: vec!["typescriptteam.native-preview".into()],
            ..Default::default()
        };
        let (extension, language) =
            vscode::language_extension(&extensions, &settings, &path).unwrap();
        let executable = if cfg!(windows) { "tsc.exe" } else { "tsc" };
        let sdk = installed_typescript_sdk(extension, executable);
        settings
            .configuration
            .insert("js/ts.experimental.useTsgo".into(), Value::Bool(true));
        settings
            .configuration
            .insert("js/ts.tsdk.path".into(), json!(sdk));
        let (statuses, project_status) = mpsc::channel();
        let mut typescript = LanguageServers::new(
            temp.path().into(),
            ExtensionLogs::default(),
            move |notice| {
                if let Notice::Window(
                    _,
                    crate::extension_window::Event::Status {
                        value: Some(item), ..
                    },
                ) = &notice
                {
                    let _ = statuses.send((item.text.clone(), item.busy, item.clickable));
                }
                let _ = events.send(notice);
            },
        );
        let buffer = typescript
            .attach_extension(1, &path, Rope::from(input), language, extension, &settings)
            .expect("TypeScript 7 VS Code client");
        assert_eq!(buffer.extension_id(), "typescriptteam.native-preview");
        let diagnostic = |document, revision, matches: &dyn Fn(&[Diagnostic]) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                match notices
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .unwrap()
                {
                    Notice::Diagnostics {
                        document: id,
                        revision: actual,
                        items,
                        ..
                    } if id == document && actual == revision && matches(&items) => break,
                    Notice::Failed { error, .. } => panic!("{error}"),
                    _ => {}
                }
            }
        };
        let has_type_error = |items: &[Diagnostic]| {
            items
                .iter()
                .any(|d| d.code == Some(lsp_types::NumberOrString::Number(2322)))
        };
        let deadline = Instant::now() + Duration::from_secs(8);
        let mut seen = Vec::new();
        loop {
            let status = project_status
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|_| {
                    panic!("Expected the clickable project configuration, received {seen:?}")
                });
            if status == ("tsconfig.json".into(), false, true) {
                break;
            }
            seen.push(status);
        }
        diagnostic(1, 1, &has_type_error);
        assert!(!query(&buffer, "textDocument/hover", 1, 2).is_null());
        assert!(!query(&buffer, "textDocument/definition", 1, 2).is_null());
        assert!(!query(&buffer, "textDocument/completion", 1, 2).is_null());

        let unsaved = Rope::from(
            input
                .replace("\"wrong\"", "42")
                .replace("answer", "unsavedAnswer"),
        );
        buffer.change(unsaved.clone());
        diagnostic(1, 2, &|items| items.is_empty());

        let output = "typescript.native-preview.output.focus";
        assert!(buffer.command_available(output));
        buffer
            .execute_command(output, &unsaved, 0, 0)
            .unwrap()
            .recv_blocking()
            .unwrap()
            .unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let notice = notices
                .recv_timeout(until.saturating_duration_since(Instant::now()))
                .expect("TypeScript should show its output channel");
            if matches!(
                notice,
                Notice::Window(
                    _,
                    crate::extension_window::Event::Output {
                        action: crate::extension_window::OutputAction::Show { .. },
                        ..
                    }
                )
            ) {
                break;
            }
        }

        let restart = "typescript.native-preview.restart";
        assert!(buffer.command_available(restart));
        buffer
            .execute_command(restart, &unsaved, 0, 0)
            .unwrap()
            .recv_blocking()
            .unwrap()
            .unwrap();
        assert!(
            query(&buffer, "textDocument/hover", 1, 2)
                .to_string()
                .contains("unsavedAnswer")
        );

        let go_to_source = |offset| {
            let value = buffer
                .execute_command(
                    "typescript.native-preview.goToSourceDefinition",
                    &unsaved,
                    offset,
                    offset,
                )
                .unwrap()
                .recv_blocking()
                .unwrap()
                .unwrap();
            serde_json::from_value::<vscode::LanguageCommandResult>(value).unwrap()
        };
        let reference = unsaved.to_string().rfind("greet").unwrap() + 1;
        let vscode::LanguageCommandResult::GoToLocation { location } = go_to_source(reference)
        else {
            panic!("Expected a source definition");
        };
        assert_eq!(uri_to_path(&location.uri).unwrap(), implementation);
        assert_eq!(location.range.start.line, 1);
        let whitespace = unsaved.to_string().find("\n\n").unwrap() + 1;
        assert!(matches!(
            go_to_source(whitespace),
            vscode::LanguageCommandResult::Status { message } if message == "No source definitions found."
        ));

        for accept in [false, true] {
            let command = buffer
                .execute_command("typescript.native-preview.selectVersion", &unsaved, 0, 0)
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                match notices
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .unwrap()
                {
                    Notice::Prompt(update) => {
                        let Some(row) = update
                            .request
                            .state
                            .as_ref()
                            .and_then(|s| s.rows.as_ref())
                            .and_then(|rows| {
                                rows.iter()
                                    .find(|item| item.label.contains("Use TypeScript 7"))
                            })
                        else {
                            continue;
                        };
                        assert!(row.detail.as_deref().unwrap().ends_with(executable));
                        if accept {
                            update
                                .route
                                .event(json!({"kind":"selection","ids":[row.id]}));
                            update.route.event(json!({"kind":"accept"}));
                        } else {
                            update.route.event(json!({"kind":"hide"}));
                        }
                        break;
                    }
                    Notice::Failed { error, .. } => panic!("{error}"),
                    _ => {}
                }
            }
            command.recv_blocking().unwrap().unwrap();
        }
        let configuration = crate::project_settings::read(&project).unwrap();
        assert_eq!(configuration["js/ts.experimental.useTsgo"], true);
        assert!(
            query(&buffer, "textDocument/hover", 1, 2)
                .to_string()
                .contains("unsavedAnswer")
        );
        buffer.change(Rope::from(input));
        diagnostic(1, 3, &has_type_error);
        assert_eq!(fs::read_to_string(&path).unwrap(), input);

        let session = buffer.session();
        drop(buffer);
        let clean = input.replace("\"wrong\"", "42");
        fs::write(&path, &clean).unwrap();
        let reopened = typescript
            .attach_extension(
                2,
                &path,
                Rope::from(clean.as_str()),
                language,
                extension,
                &settings,
            )
            .unwrap();
        assert_eq!(session, reopened.session());
        assert!(!query(&reopened, "textDocument/hover", 1, 2).is_null());
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match notices
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap()
            {
                Notice::Ready {
                    session,
                    document: 2,
                } if session == reopened.session() => break,
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        let missing_member = "export class Foo implements Bar {\n}\ninterface Bar { x: number; }\n";
        reopened.change(Rope::from(missing_member));
        diagnostic(2, 2, &|items| !items.is_empty());
        let edited = exercise_code_action(&reopened, &notices, Position::new(0, 14), "Bar");
        assert!(edited.contains("x: number;"), "{edited}");
        assert_ne!(edited, missing_member);
        assert_eq!(fs::read_to_string(&path).unwrap(), clean);

        fs::write(
            project.join("exports.ts"),
            "export const zebra = 1, apple = 2;",
        )
        .unwrap();
        let draft = "import { zebra, apple } from './exports';\nconsole.log(zebra); // unsaved\n";
        for (command, expected_import) in [
            ("typescript.native-preview.sortImports", "apple, zebra"),
            ("typescript.native-preview.removeUnusedImports", "zebra"),
        ] {
            let request = reopened
                .execute_command(command, &Rope::from(draft), 0, 0)
                .unwrap();
            let edited = accept_workspace_edit(&reopened, &notices, request);
            assert_eq!(edited, draft.replace("zebra, apple", expected_import));
            assert_eq!(fs::read_to_string(&path).unwrap(), clean);
        }

        // An editor or an outstanding LSP request can still hold the old
        // buffer after its tab has closed.
        let old_session = reopened.session();
        let mut replacement = typescript
            .attach_extension(3, &path, Rope::from(input), language, extension, &settings)
            .unwrap();
        assert_eq!(replacement.session(), old_session);
        drop(reopened);
        assert!(!query(&replacement, "textDocument/definition", 1, 2).is_null());
        diagnostic(3, 1, &has_type_error);

        fs::write(&path, input).unwrap();
        let neighbor_path = project.join("neighbor.ts");
        let neighbor_text = "export const neighbor = 1;\n";
        fs::write(&neighbor_path, neighbor_text).unwrap();
        let neighbor = typescript
            .attach_extension(
                4,
                &neighbor_path,
                Rope::from(neighbor_text),
                language,
                extension,
                &settings,
            )
            .unwrap();
        for id in 5..8 {
            replacement.close();
            let next = typescript
                .attach_extension(id, &path, Rope::from(input), language, extension, &settings)
                .unwrap();
            assert_eq!(next.session(), neighbor.session());
            replacement = next;
            diagnostic(id, 1, &has_type_error);
            assert!(!query(&replacement, "textDocument/definition", 1, 2).is_null());
        }
        drop(neighbor);
        for id in 8..11 {
            let previous_session = replacement.session();
            replacement.close();
            drop(replacement);
            replacement = typescript
                .attach_extension(id, &path, Rope::from(input), language, extension, &settings)
                .unwrap();
            assert_eq!(replacement.session(), previous_session);
            diagnostic(id, 1, &has_type_error);
            assert!(!query(&replacement, "textDocument/definition", 1, 2).is_null());
        }
    }

    #[test]
    #[ignore = "requires the installed Go extension, Go toolchain, gopls and Node.js"]
    fn installed_go_serves_a_module_and_tracks_unsaved_edits() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = root.join("sample.go");
        let helper = root.join("helper.go");
        let source = "package sample\nfunc Value() int { return Answer() }\nvar _ = missingValue\n";
        fs::write(
            root.join("go.mod"),
            "module example.test/sample\n\ngo 1.21\n",
        )
        .unwrap();
        fs::write(&path, source).unwrap();
        fs::write(&helper, "package sample\nfunc Answer() int { return 42 }\n").unwrap();
        let settings = vscode::Settings {
            enabled: vec!["golang.go".into()],
            ..Default::default()
        };
        let extensions = vscode::discover(&installed_extensions_root(), &settings);
        let (extension, language) = vscode::language_extension(&extensions, &settings, &path)
            .expect("the installed golang.go extension should handle .go files");
        let (events, notices) = mpsc::channel();
        let logs = ExtensionLogs::default();
        let mut servers = LanguageServers::new(root.join("profile"), logs.clone(), move |notice| {
            let _ = events.send(notice);
        });
        let buffer = servers
            .attach_extension(1, &path, Rope::from(source), language, extension, &settings)
            .unwrap();
        let expect_diagnostics = |revision, has_error| {
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                match notices.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(Notice::Diagnostics {
                        document: 1,
                        revision: actual,
                        items,
                        ..
                    }) if actual == revision
                        && if has_error {
                            items
                                .iter()
                                .any(|item| item.message.contains("undefined: missingValue"))
                        } else {
                            items.is_empty()
                        } =>
                    {
                        break;
                    }
                    Ok(Notice::Failed { error, .. }) => panic!("{error}\n{}", logs.snapshot()),
                    Ok(_) => {}
                    Err(error) => panic!("Go diagnostics: {error}\n{}", logs.snapshot()),
                }
            }
        };
        expect_diagnostics(1, true);
        let position = source.lines().nth(1).unwrap().find("Answer").unwrap() as u32 + 2;
        let definition = query(&buffer, "textDocument/definition", 1, position);
        assert!(
            definition.to_string().contains(&file_uri(&helper).unwrap()),
            "{definition}"
        );
        let hover = query(&buffer, "textDocument/hover", 1, position);
        assert!(hover.to_string().contains("Answer() int"), "{hover}");
        let completion = query(&buffer, "textDocument/completion", 1, position);
        let items = completion["items"]
            .as_array()
            .or_else(|| completion.as_array())
            .unwrap();
        assert!(
            items.iter().any(|item| item["label"] == "Answer"),
            "{completion}"
        );
        buffer.change(Rope::from(source.replace("missingValue", "42")));
        expect_diagnostics(2, false);
        assert_eq!(fs::read_to_string(path).unwrap(), source);
    }

    #[test]
    #[ignore = "requires Oxc, Node.js and DOTDIR_TEST_OXC_FILE in a project with oxlint"]
    fn installed_oxc_lints_with_directory_tabs() {
        let temp = tempfile::tempdir().unwrap();
        let path = PathBuf::from(std::env::var_os("DOTDIR_TEST_OXC_FILE").unwrap());
        let original = fs::read(&path).unwrap();
        let settings = vscode::Settings {
            enabled: vec!["oxc.oxc-vscode".into()],
            ..Default::default()
        };
        let extensions = vscode::discover(&installed_extensions_root(), &settings);
        let extension = extensions
            .iter()
            .find(|e| e.id == "oxc.oxc-vscode")
            .unwrap();
        let (tx, rx) = mpsc::channel();
        let logs = ExtensionLogs::default();
        let mut servers = LanguageServers::new(temp.path().into(), logs.clone(), move |event| {
            let _ = tx.send(event);
        });
        let buffer = servers
            .attach_extension(
                1,
                &path,
                Rope::from("export const example = { repeated: 1, repeated: 2 };"),
                "typescript",
                extension,
                &settings,
            )
            .unwrap();
        let mut published = false;
        let mut warned = false;
        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Notice::Window(peer, _)) if !published => {
                    (peer.upgrade().unwrap().0)(json!({"kind":"editors","active":0,"panes":[[
                        {"id":10,"label":"folder"},
                        {"id":11,"label":"source","uri":buffer.uri(),"active":true}
                    ],[]]}));
                    published = true;
                }
                Ok(Notice::Diagnostics {
                    document: 1,
                    revision: 1,
                    items,
                    ..
                }) if !warned && items.iter().any(|item| item.message.contains("repeated")) => {
                    warned = true;
                    buffer.change(Rope::from("export const example = { repeated: 1 };"));
                }
                Ok(Notice::Diagnostics {
                    document: 1,
                    revision: 2,
                    items,
                    ..
                }) if warned && items.is_empty() => break,
                Ok(Notice::Failed { error, .. }) => panic!("{error}\n{}", logs.snapshot()),
                Ok(_) => {}
                Err(error) => panic!(
                    "Oxc diagnostics (warned={warned}): {error}\n{}",
                    logs.snapshot()
                ),
            }
        }
        assert!(published);
        assert_eq!(fs::read(path).unwrap(), original);
    }

    #[test]
    #[ignore = "requires the installed Svelte extension and Node.js"]
    fn installed_svelte_with_directory_tabs() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = if let Some(file) = std::env::var_os("DOTDIR_TEST_SVELTE_FILE") {
            PathBuf::from(file)
        } else {
            fs::write(root.join("package.json"), "{}").unwrap();
            let path = root.join("App.svelte");
            fs::write(
                &path,
                "<script lang=\"ts\">let count = 1;</script><p>{count}</p>",
            )
            .unwrap();
            path
        };
        let source = fs::read_to_string(&path).unwrap();
        let name = source
            .split("let ")
            .skip(1)
            .filter_map(|s| s.split_whitespace().next())
            .find(|s| s.chars().all(char::is_alphanumeric))
            .unwrap();
        let offset = source.match_indices(name).nth(1).unwrap().0;
        let prefix = &source[..offset];
        let settings = vscode::Settings {
            enabled: vec!["svelte.svelte-vscode".into()],
            ..Default::default()
        };
        let extensions = vscode::discover(&installed_extensions_root(), &settings);
        let (extension, language) =
            vscode::language_extension(&extensions, &settings, &path).unwrap();
        let (tx, rx) = mpsc::channel();
        let mut servers = LanguageServers::new(
            root.join("profile"),
            ExtensionLogs::default(),
            move |event| {
                let _ = tx.send(event);
            },
        );
        let b = servers
            .attach_extension(
                1,
                &path,
                Rope::from(source.as_str()),
                language,
                extension,
                &settings,
            )
            .unwrap();
        let mut published = false;
        let mut ready = false;
        let deadline = Instant::now() + Duration::from_secs(30);
        while !published || !ready {
            match rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap()
            {
                Notice::Window(peer, _) if !published => {
                    (peer.upgrade().unwrap().0)(
                        json!({"kind":"editors","active":0,"panes":[[{"id":10,"label":"folder"},{"id":11,"label":"page","uri":b.uri(),"active":true}],[]]}),
                    );
                    published = true;
                }
                Notice::EditorProviders { providers, .. } if providers.references => ready = true,
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        let hover = query(
            &b,
            "textDocument/hover",
            prefix.matches('\n').count() as u32,
            prefix.rsplit('\n').next().unwrap().encode_utf16().count() as u32 + 1,
        );
        assert!(!hover.is_null(), "{hover}");
        let links = query(
            &b,
            "textDocument/definition",
            prefix.matches('\n').count() as u32,
            prefix.rsplit('\n').next().unwrap().encode_utf16().count() as u32 + 1,
        );
        assert!(
            links.as_array().is_some_and(|items| !items.is_empty()),
            "{links}"
        );
    }

    #[test]
    #[ignore = "requires the installed Svelte for VS Code extension and Node.js"]
    fn installed_svelte_navigates_to_an_imported_component() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir(root.join("demo")).unwrap();
        fs::create_dir(root.join("src")).unwrap();
        let path = root.join("demo/App.svelte");
        let component = root.join("src/Child.svelte");
        fs::write(&component, "<button>Click</button>").unwrap();
        fs::write(root.join("package.json"), "{}").unwrap();
        let source =
            "<script lang=\"ts\">\nimport Child from '../src/Child.svelte';\n</script>\n<Child />";
        fs::write(&path, source).unwrap();
        let settings = vscode::Settings {
            enabled: vec!["svelte.svelte-vscode".into()],
            ..Default::default()
        };
        let extensions = vscode::discover(&installed_extensions_root(), &settings);
        let (extension, language) =
            vscode::language_extension(&extensions, &settings, &path).unwrap();
        let (events, notices) = mpsc::channel();
        let mut servers = LanguageServers::new(
            root.join("profile"),
            ExtensionLogs::default(),
            move |event| {
                let _ = events.send(event);
            },
        );
        let buffer = servers
            .attach_extension(1, &path, Rope::from(source), language, extension, &settings)
            .unwrap();
        let child = servers
            .attach_extension(
                2,
                &component,
                Rope::from("<button>Click</button>"),
                language,
                extension,
                &settings,
            )
            .unwrap();
        assert_eq!(buffer.session(), child.session());
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            match notices
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap()
            {
                Notice::EditorProviders { providers, .. } if providers.references => break,
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        let locations = query(&buffer, "textDocument/definition", 3, 3);
        let links: Vec<LocationLink> = serde_json::from_value(locations).unwrap();
        assert!(
            links
                .iter()
                .any(|link| uri_to_path(&link.target_uri).as_ref() == Some(&component))
        );
    }

    #[test]
    #[ignore = "requires the installed Svelte for VS Code extension and Node.js"]
    fn installed_svelte_updates_unsaved_and_closed_importers_after_moves() {
        use crate::operations::{Operation, OperationEvent, OperationKind};
        use dotdir_core::copy::ConflictResolution;

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = root.join("App.svelte");
        let closed = root.join("other.ts");
        let component = root.join("Child.svelte");
        let folder = root.join("components");
        fs::create_dir(&folder).unwrap();
        fs::write(root.join("package.json"), "{}").unwrap();
        fs::write(root.join("tsconfig.json"), r#"{"include":["**/*.svelte","**/*.ts"],"compilerOptions":{"moduleResolution":"bundler","module":"esnext","allowJs":true}}"#).unwrap();
        let source =
            "<script lang=\"ts\">\nimport Child from './Child.svelte';\n</script>\n<Child />";
        let draft = format!("<!-- unsaved -->\n{source}");
        let peer = folder.join("Peer.svelte");
        fs::write(&peer, "<p>Peer</p>").unwrap();
        let other = "export { default as Child } from './Child.svelte'; export {default as Peer} from './components/Peer.svelte';\n";
        fs::write(&path, source).unwrap();
        fs::write(&component, "<button>Click</button>").unwrap();
        fs::write(&closed, other).unwrap();
        let settings = vscode::Settings {
            enabled: vec!["svelte.svelte-vscode".into()],
            ..Default::default()
        };
        let extensions = vscode::discover(&installed_extensions_root(), &settings);
        let (extension, language) =
            vscode::language_extension(&extensions, &settings, &path).unwrap();
        let (events, notices) = mpsc::channel();
        let mut servers = LanguageServers::new(
            root.join("profile"),
            ExtensionLogs::default(),
            move |event| {
                let _ = events.send(event);
            },
        );
        let buffer = servers
            .attach_extension(1, &path, Rope::from(source), language, extension, &settings)
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            match notices
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap()
            {
                Notice::EditorProviders { providers, .. } if providers.references => break,
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        let locations: Vec<LocationLink> =
            serde_json::from_value(query(&buffer, "textDocument/definition", 3, 3)).unwrap();
        assert!(
            locations
                .iter()
                .any(|link| uri_to_path(&link.target_uri).as_ref() == Some(&component))
        );
        buffer.change(Rope::from(draft.as_str()));

        let check_edits = |expected: &str, targets: usize| {
            let deadline = Instant::now() + Duration::from_secs(25);
            loop {
                match notices
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .unwrap_or_else(|e| {
                        panic!(
                            "No import edits for {expected}: {e}: {}",
                            servers.logs.snapshot()
                        )
                    }) {
                    Notice::WorkspaceEdit {
                        origin: WorkspaceEditOrigin::FileRename,
                        session,
                        files,
                        respond,
                    } => {
                        servers.validate_rename_edits(session, &files).unwrap();
                        assert_eq!(files.len(), targets, "Unexpected importers for {expected}");
                        let mut snapshots = Vec::new();
                        for change in files {
                            let vscode::WorkspaceChange::Text(file) = change else {
                                panic!("expected text edits")
                            };
                            let target = uri_to_path(&file.uri).unwrap();
                            let is_open = target == path;
                            let text = if is_open {
                                buffer.text.borrow().to_string()
                            } else {
                                assert_eq!(target, closed);
                                fs::read_to_string(&target).unwrap()
                            };
                            let batch =
                                file.prepare(&Rope::from(text.as_str()))
                                    .unwrap_or_else(|e| {
                                        panic!("{target:?} {:?} {text:?}: {e:#}", file.edits)
                                    });
                            let mut result = text;
                            result.replace_range(batch.range, &batch.text);
                            if is_open {
                                snapshots.push(
                                    buffer
                                        .acknowledge_workspace_text(&Rope::from(result.as_str()))
                                        .unwrap(),
                                );
                            } else {
                                fs::write(target, result).unwrap();
                            }
                        }
                        respond(json!(snapshots));
                        break;
                    }
                    Notice::Failed { error, .. } => panic!("{error}"),
                    _ => {}
                }
            }
        };
        let transfer = |sources: &[&Path], to: &Path, named: bool, cancel: bool| {
            let operation = Operation::transfer(
                1,
                OperationKind::Move,
                sources.iter().map(|p| Location::from(*p)).collect(),
                to.into(),
                Default::default(),
                Filesystems::new(Default::default()),
                named,
            );
            let mut committed = Vec::new();
            loop {
                match operation
                    .events
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap()
                {
                    OperationEvent::PrepareLocalMove {
                        source,
                        destination,
                        ready,
                    } => {
                        let mut listeners = RenameListeners::default();
                        servers.collect_rename_listeners(&source, &destination, &mut listeners);
                        listeners.prepare(&source, &destination, ready);
                    }
                    OperationEvent::LocalMoveCommitted {
                        source,
                        destination,
                        ..
                    } => {
                        let mut listeners = RenameListeners::default();
                        servers.collect_rename_listeners(&source, &destination, &mut listeners);
                        listeners.notify(&source, &destination);
                        check_edits(
                            destination.to_str().unwrap(),
                            if source == peer { 1 } else { 2 },
                        );
                        committed.push((source, destination));
                    }
                    OperationEvent::Conflict { reply, .. } => {
                        assert!(cancel);
                        reply.send(ConflictResolution::Cancel).unwrap();
                    }
                    OperationEvent::Settled(result) => {
                        if !cancel {
                            result.unwrap();
                        }
                        break;
                    }
                    _ => {}
                }
            }
            committed
        };
        let taken = root.join("Taken.svelte");
        fs::write(&taken, "existing").unwrap();
        assert!(transfer(&[&component], &taken, true, true).is_empty());
        assert!(component.exists());
        assert_eq!(fs::read_to_string(&taken).unwrap(), "existing");
        assert_eq!(fs::read_to_string(&closed).unwrap(), other);
        assert_eq!(buffer.text.borrow().to_string(), draft);

        let renamed = root.join("Renamed.svelte");
        for (from, to, destination, named, expected) in [
            (
                &component,
                &renamed,
                renamed.clone(),
                true,
                "./Renamed.svelte",
            ),
            (
                &renamed,
                &folder,
                folder.join("Renamed.svelte"),
                false,
                "./components/Renamed.svelte",
            ),
        ] {
            assert_eq!(
                transfer(&[from], to, named, false),
                vec![(from.clone(), destination)]
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), source);
            assert_eq!(
                buffer.text.borrow().to_string(),
                draft.replace("./Child.svelte", expected)
            );
            assert_eq!(
                fs::read_to_string(&closed).unwrap(),
                other.replace("./Child.svelte", expected)
            );
        }
        let both = root.join("both");
        let from = folder.join("Renamed.svelte");
        let paths = transfer(&[&from, &peer], &both, false, false);
        assert_eq!(paths.len(), 2);
        assert_eq!(
            fs::read_to_string(&closed).unwrap(),
            other
                .replace("./Child.svelte", "./both/Renamed.svelte")
                .replace("./components/Peer.svelte", "./both/Peer.svelte")
        );
    }

    #[test]
    #[ignore = "requires the installed rust-analyzer extension and Cargo"]
    fn installed_rust_analyzer_prepares_module_rename_before_move() -> Result<()> {
        use crate::operations::{Operation, OperationEvent, OperationKind};
        use dotdir_core::copy::ConflictResolution;

        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let src = root.join("src");
        fs::create_dir(&src)?;
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname='rename_probe'\nversion='0.1.0'\nedition='2024'\n",
        )?;
        let open = src.join("lib.rs");
        let closed = src.join("caller.rs");
        let old = src.join("widget.rs");
        let new = src.join("panel.rs");
        let saved = "mod widget;\nmod caller;\n";
        let draft = format!("// unsaved 🦀\n{saved}pub use widget::Widget;\n");
        let unopened = "use crate::widget::Widget;\npub fn make() -> Widget { Widget }\n";
        fs::write(&open, saved)?;
        fs::write(&closed, unopened)?;
        fs::write(&old, "pub struct Widget;\n")?;
        let settings = vscode::Settings {
            enabled: vec!["rust-lang.rust-analyzer".into()],
            ..Default::default()
        };
        let extensions = vscode::discover(&installed_extensions_root(), &settings);
        let (extension, language) =
            vscode::language_extension(&extensions, &settings, &open).unwrap();
        let logs = ExtensionLogs::default();
        let mut servers = LanguageServers::new(root.join("profile"), logs.clone(), |_| {});
        let buffer = servers
            .attach_extension(1, &open, Rope::from(saved), language, extension, &settings)
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        let module_uri = file_uri(&old).unwrap();
        loop {
            let locations = query(&buffer, "textDocument/definition", 0, 6);
            if locations.to_string().contains(&module_uri) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "rust-analyzer did not index widget.rs: {}",
                logs.snapshot()
            );
            std::thread::sleep(Duration::from_millis(150));
        }
        buffer.change(Rope::from(draft.as_str()));

        // Intercept the preparation reply so cancellation can be tested after
        // the real provider has returned both edits but before the file moves.
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Outcome {
            Cancel,
            DestinationChanged,
            Success,
        }

        for outcome in [
            Outcome::Cancel,
            Outcome::DestinationChanged,
            Outcome::Success,
        ] {
            let operation = Operation::transfer(
                1,
                OperationKind::Move,
                vec![old.clone().into()],
                new.clone().into(),
                Default::default(),
                Filesystems::new(Default::default()),
                true,
            );
            let mut committed = false;
            loop {
                match operation.events.recv_timeout(Duration::from_secs(25))? {
                    OperationEvent::PrepareLocalMove {
                        source,
                        destination,
                        ready,
                    } => {
                        let mut listeners = RenameListeners::default();
                        servers.collect_rename_listeners(&source, &destination, &mut listeners);
                        let (send, receive) = mpsc::channel();
                        listeners.prepare(&source, &destination, send);
                        let mut targets = 0;
                        for response in receive {
                            if let MovePreparation::Edits(batch) = &response {
                                targets += batch.files.len();
                            }
                            ready.send(response).unwrap();
                        }
                        assert_eq!(targets, 2, "{}", logs.snapshot());
                        assert!(old.is_file() && !new.exists());
                        assert_eq!(fs::read_to_string(&closed)?, unopened);
                        assert_eq!(buffer.text.borrow().to_string(), draft);
                        match outcome {
                            Outcome::Cancel => operation.token.cancel(),
                            Outcome::DestinationChanged => {
                                fs::write(&new, "created during preflight")?
                            }
                            Outcome::Success => {}
                        }
                    }
                    OperationEvent::Conflict { reply, .. } => {
                        reply.send(ConflictResolution::Cancel).unwrap();
                        panic!("unexpected conflict");
                    }
                    OperationEvent::LocalMoveCommitted {
                        source,
                        destination,
                        edits,
                    } => {
                        assert!(
                            outcome == Outcome::Success
                                && !source.exists()
                                && destination.is_file()
                        );
                        for batch in edits {
                            for file in batch.into_files(&source, &destination)? {
                                let path = uri_to_path(&file.uri).unwrap();
                                let mut text = if path == open {
                                    buffer.text.borrow().to_string()
                                } else {
                                    assert_eq!(path, closed);
                                    fs::read_to_string(&path)?
                                };
                                let change = file.prepare(&Rope::from(text.as_str()))?;
                                text.replace_range(change.range, &change.text);
                                if path == open {
                                    buffer.change(Rope::from(text));
                                } else {
                                    fs::write(path, text)?;
                                }
                            }
                        }
                        committed = true;
                    }
                    OperationEvent::Settled(result) => {
                        if outcome == Outcome::DestinationChanged {
                            assert!(
                                result
                                    .unwrap_err()
                                    .to_string()
                                    .contains("Destination changed")
                            );
                            assert_eq!(fs::read_to_string(&new)?, "created during preflight");
                            fs::remove_file(&new)?;
                        } else {
                            result?;
                        }
                        break;
                    }
                    _ => {}
                }
            }
            assert_eq!(committed, outcome == Outcome::Success);
            assert_eq!(fs::read_to_string(&open)?, saved);
            if outcome != Outcome::Success {
                assert!(old.is_file() && !new.exists());
                assert_eq!(fs::read_to_string(&closed)?, unopened);
                assert_eq!(buffer.text.borrow().to_string(), draft);
            } else {
                assert_eq!(
                    fs::read_to_string(&closed)?,
                    unopened.replace("widget", "panel")
                );
                assert_eq!(
                    buffer.text.borrow().to_string(),
                    draft.replace("widget", "panel")
                );
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires the installed Svelte for VS Code extension and Node.js"]
    fn installed_svelte_runs_in_restricted_mode() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = root.join("Example.svelte");
        let text = "<button>Click</button>";
        fs::write(&path, text).unwrap();
        fs::write(root.join("package.json"), "{}").unwrap();
        let settings = vscode::Settings {
            enabled: vec!["svelte.svelte-vscode".into()],
            workspaces: [(
                root.clone(),
                json!({
                    "svelte.language-server.runtime": root.join("missing-runtime"),
                    "svelte.language-server.ls-path": root.join("missing-server")
                })
                .as_object()
                .unwrap()
                .clone(),
            )]
            .into(),
            ..Default::default()
        };
        let extensions = vscode::discover(&installed_extensions_root(), &settings);
        let (extension, language) =
            vscode::language_extension(&extensions, &settings, &path).unwrap();
        assert_eq!(
            extension.restricted_support(),
            vscode::RestrictedSupport::Limited
        );
        let (events, notices) = mpsc::channel();
        let mut servers = LanguageServers::new(
            root.join("profile"),
            ExtensionLogs::default(),
            move |event| {
                let _ = events.send(event);
            },
        );
        let project = servers.project_for(&path, extension, language).unwrap();
        assert!(!project.trusted);
        let buffer = servers
            .attach_project(
                project,
                1,
                &path,
                Rope::from(text),
                language,
                extension,
                &settings,
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            match notices
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap()
            {
                Notice::EditorProviders { providers, .. } if providers.references => break,
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        let hover = query(&buffer, "textDocument/hover", 0, 3);
        assert!(hover.get("contents").is_some(), "{hover}");
    }

    #[test]
    #[ignore = "requires the installed Svelte for VS Code extension and Node.js"]
    fn installed_svelte_compiled_previews_follow_unsaved_source() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = root.join("Hello.svelte");
        let initial = "<h1>firstMarker</h1><style>h1 { color: coral; }</style>";
        fs::write(&path, initial).unwrap();
        fs::write(root.join("package.json"), "{}").unwrap();
        let settings = vscode::Settings {
            enabled: vec!["svelte.svelte-vscode".into()],
            ..Default::default()
        };
        let extensions = vscode::discover(&installed_extensions_root(), &settings);
        let (extension, language) =
            vscode::language_extension(&extensions, &settings, &path).unwrap();
        let (events, notices) = mpsc::channel();
        let logs = ExtensionLogs::default();
        let mut servers = LanguageServers::new(root.join("profile"), logs.clone(), move |event| {
            let _ = events.send(event);
        });
        let mut source = initial.to_string();
        let buffer = servers
            .attach_extension(
                1,
                &path,
                Rope::from(initial),
                language,
                extension,
                &settings,
            )
            .unwrap();
        let next = |deadline: Instant| match notices
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            Ok(Notice::Failed { error, .. }) => panic!("{error}"),
            Ok(notice) => notice,
            Err(error) => panic!("{error}\n{}", logs.snapshot()),
        };
        for (command, name, before, after) in [
            (
                "svelte.showCompiledCodeToSide",
                "preview.js",
                "firstMarker",
                "secondMarker",
            ),
            (
                "svelte.showCompiledCSSToSide",
                "preview.css",
                "coral",
                "tomato",
            ),
        ] {
            let deadline = Instant::now() + Duration::from_secs(30);
            while !buffer.command_available(command) {
                next(deadline);
            }
            let result = buffer
                .execute_command(command, &Rope::from(source.as_str()), 0, 0)
                .unwrap();
            let mut compiling = None;
            let subscription = loop {
                match next(deadline) {
                    Notice::Progress(task) if task.title == "Compiling..." => {
                        assert!(!task.notification && task.cancel.is_none());
                        compiling = Some(task.reports);
                    }
                    Notice::ShowVirtualDocument {
                        source,
                        document,
                        subscription,
                        respond,
                    } => {
                        assert_eq!(source, 1);
                        assert_eq!(document.uri, format!("svelte-compiled:///{name}"));
                        assert!(document.preview && document.preserve_focus);
                        assert_eq!(document.column, -2);
                        assert!(document.text.contains(before), "{}", document.text);
                        respond(Some(2));
                        break subscription;
                    }
                    _ => {}
                }
            };
            result.recv_blocking().unwrap().unwrap();
            // Svelte starts withProgress without returning it from the command.
            let compiling = compiling.expect("Svelte requested window progress");
            while !compiling.is_closed() {
                assert!(
                    Instant::now() < deadline,
                    "Compiling status remained active"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            source = source.replace(before, after);
            buffer.change(Rope::from(source.as_str()));
            loop {
                if let Notice::VirtualDocumentChanged {
                    session,
                    view,
                    text,
                } = next(deadline)
                    && session == buffer.session()
                    && view == subscription.view
                    && text.contains(after)
                {
                    assert!(!text.contains(before));
                    break;
                }
            }
        }
        assert_eq!(fs::read_to_string(path).unwrap(), initial);
    }

    #[test]
    #[ignore = "requires the locally installed Red Hat YAML extension and Node.js"]
    fn installed_yaml_validates_and_completes_against_a_local_schema() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().canonicalize().unwrap().join("sample.yml");
        let source = "# yaml-language-server: $schema=./schema.json\nreplicas: wrong\n";
        fs::write(&path, source).unwrap();
        fs::write(
            path.with_file_name("schema.json"),
            json!({
                "type": "object",
                "properties": {
                    "replicas": {"type": "integer", "description": "Number of instances"},
                    "image": {"type": "string"}
                }
            })
            .to_string(),
        )
        .unwrap();
        let (events, notices) = mpsc::channel();
        let extensions =
            vscode::discover(&installed_extensions_root(), &vscode::Settings::default());
        let mut settings = vscode::Settings {
            enabled: vec!["redhat.vscode-yaml".into()],
            ..Default::default()
        };
        settings
            .configuration
            .insert("yaml.schemaStore.enable".into(), Value::Bool(false));
        let (extension, language) =
            vscode::language_extension(&extensions, &settings, &path).unwrap();
        let mut servers = LanguageServers::new(
            temp.path().into(),
            ExtensionLogs::default(),
            move |notice| {
                let _ = events.send(notice);
            },
        );
        let buffer = servers
            .attach_extension(1, &path, Rope::from(source), language, extension, &settings)
            .unwrap();
        assert_eq!(buffer.extension_id(), "redhat.vscode-yaml");
        let expect_diagnostics = |revision, matches: &dyn Fn(&[Diagnostic]) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                match notices
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .unwrap()
                {
                    Notice::Diagnostics {
                        document: 1,
                        revision: actual,
                        items,
                        ..
                    } if actual == revision && matches(&items) => break,
                    Notice::Failed { error, .. } => panic!("{error}"),
                    _ => {}
                }
            }
        };
        expect_diagnostics(1, &|items| {
            items.iter().any(|item| item.message.contains("integer"))
        });
        let hover = query(&buffer, "textDocument/hover", 1, 2);
        assert!(
            hover["contents"]["value"]
                .as_str()
                .unwrap()
                .contains("Number of instances")
        );
        let completion = query(&buffer, "textDocument/completion", 2, 0);
        assert!(
            completion["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["label"] == "image")
        );

        buffer.change(Rope::from(source.replace("wrong", "2")));
        expect_diagnostics(2, &|items| items.is_empty());
        assert_eq!(fs::read_to_string(path).unwrap(), source);
    }
}
