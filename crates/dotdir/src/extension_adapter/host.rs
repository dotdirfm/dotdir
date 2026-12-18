use super::*;

fn wire_position(position: Position) -> dotdir_vscode_protocol::Position {
    dotdir_vscode_protocol::Position {
        line: position.line,
        character: position.character,
    }
}

pub(crate) fn editor_snapshot(
    path: &Path,
    version: u64,
    text: &Rope,
    selection: Range<usize>,
    reversed: bool,
) -> Snapshot {
    let (anchor, active) = if reversed {
        (selection.end, selection.start)
    } else {
        (selection.start, selection.end)
    };
    Snapshot {
        file_name: path.into(),
        language_id: language_id(path),
        version,
        text: text.to_string(),
        anchor: wire_position(position_at(text, anchor)),
        active: wire_position(position_at(text, active)),
    }
}

fn line_content(text: &Rope, row: usize) -> Range<usize> {
    let start = text.line_start_offset(row);
    let mut end = text.line_end_offset(row);
    if start < end && row + 1 < text.lines_len() && text.char_at(end - 1) == Some('\r') {
        end -= 1;
    }
    start..end
}

pub(crate) fn position_at(text: &Rope, offset: usize) -> Position {
    let point = text.offset_to_point(offset);
    let line = text.slice(line_content(text, point.row));
    let column = line.byte_to_utf16_idx(point.column.min(line.len()));
    Position::new(point.row as u32, column as u32)
}

pub(crate) fn offset_at(text: &Rope, position: Position) -> Option<usize> {
    let row = position.line as usize;
    if row >= text.lines_len() {
        return None;
    }
    let range = line_content(text, row);
    let line = text.slice(range.clone());
    let column = position.character as usize;
    if column > line.len_utf16() {
        return None;
    }
    let byte = line.utf16_to_byte_idx(column);
    (line.byte_to_utf16_idx(byte) == column).then_some(range.start + byte)
}

pub(crate) trait PrepareWorkspaceEdit {
    fn prepare(&self, text: &Rope) -> Result<EditBatch>;
}
pub(crate) struct EditBatch {
    edits: Vec<(Range<usize>, String)>,
    pub range: Range<usize>,
    pub text: String,
}

impl EditBatch {
    pub fn prepare(source: &Rope, edits: Vec<Edit>) -> Option<Self> {
        let mut edits = edits
            .into_iter()
            .map(|edit| {
                let start = offset_at(source, edit.start)?;
                let end = offset_at(source, edit.end)?;
                (start <= end).then_some((start..end, edit.text))
            })
            .collect::<Option<Vec<_>>>()?;
        edits.sort_by_key(|(range, _)| (range.start, range.end));
        let start = edits.first()?.0.start;
        let mut end = start;
        let mut text = String::new();
        for (range, replacement) in &edits {
            if range.start < end {
                return None;
            }
            text.extend(source.slice(end..range.start).chunks());
            text.push_str(replacement);
            end = range.end;
        }
        Some(Self {
            edits,
            range: start..end,
            text,
        })
    }

    pub fn translate(&self, offset: usize) -> usize {
        let mut delta = 0isize;
        for (range, text) in &self.edits {
            if offset < range.start {
                break;
            }
            if offset < range.end {
                return range.start.saturating_add_signed(delta)
                    + (offset - range.start).min(text.len());
            }
            delta += text.len() as isize - range.len() as isize;
        }
        offset.saturating_add_signed(delta)
    }

    pub(crate) fn apply(
        self,
        editor: &mut EditorState,
        window: &mut Window,
        cx: &mut Context<EditorState>,
    ) -> bool {
        if editor
            .text()
            .slice(self.range.clone())
            .bytes()
            .eq(self.text.bytes())
        {
            return false;
        }
        let selection = editor.selected_range();
        let reversed = editor.is_selection_reversed();
        let translated = self.translate(selection.start)..self.translate(selection.end);
        editor.unmark_text(window, cx);
        editor.set_selected_range(self.range, cx);
        editor.replace(self.text, window, cx);
        editor.set_selected_range_with_direction(translated, reversed, cx);
        true
    }
}

// Optional API consumers need live JavaScript objects, including callbacks and
// synchronous methods. Load the provider like a declared dependency, only on demand.
pub(crate) fn optional_packages(
    extensions: &[Extension],
    settings: &Settings,
    id: &str,
    trusted: bool,
    node: &str,
) -> Result<Value> {
    let version = node_semver::Version::parse(node)?;
    let mut pending = vec![id];
    let mut seen = std::collections::HashSet::new();
    let mut packages = Vec::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let ext = extensions
            .iter()
            .find(|e| e.id == id && settings.enabled(id) && e.available(trusted))
            .with_context(|| {
                crate::tr!(
                    "host-optional-packages-is-unavailable-in-this-workspace",
                    id = id.to_string()
                )
            })?;
        ensure!(
            crate::node_runtime::matches(&version, &ext.ranges)?,
            "{id} is incompatible with Node {node}"
        );
        crate::open_vsx::check_host_package(&ext.root)?;
        pending.extend(
            ext.dependencies
                .iter()
                .filter(|dep| !super::adapter::provides_dependency(dep) || settings.enabled(dep))
                .map(String::as_str),
        );
        packages.push(ext.package());
    }
    Ok(serde_json::to_value(packages)?)
}

pub(crate) struct Host {
    pub(super) listeners: std::collections::BTreeSet<u64>,
    save_id: u64,
    save_reply: Option<async_channel::Sender<SaveEdits>>,
    pub trusted: bool,
    excluded: Vec<String>,
    directory: Option<PathBuf>,
    initialized: bool,
    saving_process: u64,
    next_process: u64,
    pub(super) processes: BTreeMap<u64, Process>,
    pub(super) routes: BTreeMap<String, u64>,
    unavailable: BTreeMap<String, String>,
    current: u64,
    pub pending: Option<Pending>,
    notify: Arc<dyn Fn(Event) + Send + Sync>,
    cache: PathBuf,
    state_database: PathBuf,
    logs: ExtensionLogs,
}

impl Host {
    pub fn new(
        cache: PathBuf,
        state_database: PathBuf,
        logs: ExtensionLogs,
        notify: impl Fn(Event) + Send + Sync + 'static,
    ) -> Self {
        Self {
            initialized: false,
            saving_process: 0,
            directory: None,
            trusted: false,
            excluded: Vec::new(),
            next_process: 0,
            listeners: Default::default(),
            save_id: 0,
            save_reply: None,
            processes: Default::default(),
            routes: Default::default(),
            unavailable: Default::default(),
            current: 0,
            pending: None,
            notify: Arc::new(notify),
            cache,
            state_database,
            logs,
        }
    }

    pub fn start(&mut self, settings: &Settings, extensions: &[Extension]) -> Result<()> {
        if self.initialized {
            return Ok(());
        }
        let preferred = settings.node.as_deref();
        let all = crate::node_runtime::inventory(preferred);
        let mut groups: BTreeMap<PathBuf, Vec<CommandPackage>> = BTreeMap::new();
        self.unavailable.clear();
        // A dependency may contribute languages and still export an API needed
        // by a command extension. Those JS objects must live in the same host.
        let eligible: BTreeMap<_, _> = extensions
            .iter()
            .filter(|e| settings.enabled(&e.id) && e.available(self.trusted))
            .map(|e| (e.id.as_str(), e))
            .collect();
        let mut pending: Vec<_> = eligible
            .values()
            .copied()
            .filter(|e| !e.provides_language())
            .collect();
        let mut included = std::collections::BTreeSet::new();
        while let Some(ext) = pending.pop() {
            if included.insert(ext.id.as_str()) {
                pending.extend(
                    ext.dependencies
                        .iter()
                        .filter_map(|id| eligible.get(id.as_str()).copied()),
                );
            }
        }
        for ext in extensions
            .iter()
            .filter(|e| included.contains(e.id.as_str()))
        {
            crate::open_vsx::check_host_package(&ext.root)?;
            if self.routes.contains_key(&ext.id) {
                continue;
            }
            match crate::node_runtime::choose(&all, preferred, &ext.ranges) {
                Ok(Some(r)) => groups
                    .entry(r.path.clone())
                    .or_default()
                    .push(ext.package()),
                result => {
                    let reason = result.err().map(|e| format!("{e:#}")).unwrap_or_else(|| {
                        crate::tr!(
                            "host-start-no-installed-node-js-matches-22-15-and",
                            ranges = format!("{:?}", ext.ranges)
                        )
                    });
                    self.unavailable.insert(ext.id.clone(), reason);
                }
            }
        }
        self.excluded = extensions
            .first()
            .map(|e| e.catalog.excluded_workspace_keys(self.trusted))
            .unwrap_or_default();
        let adapter_root = extensions
            .first()
            .and_then(|e| e.catalog.vscode_adapter.as_deref());
        for (node, packages) in groups {
            self.next_process += 1;
            let id = self.next_process;
            let process = match crate::node_runtime::retain(&node).and_then(|_| {
                Process::start(
                    id,
                    &node,
                    &self.cache,
                    &self.logs,
                    &self.notify,
                    adapter_root,
                )
            }) {
                Ok(p) => p,
                Err(e) => {
                    for p in packages {
                        self.unavailable.insert(p.extension, format!("{e:#}"));
                    }
                    continue;
                }
            };
            process.window.authorize(
                false,
                self.trusted,
                Some(self.state_database.clone()),
                packages.iter().map(|p| p.extension.clone()),
            );
            for p in &packages {
                self.routes.insert(p.extension.clone(), id);
            }
            self.processes.insert(id, process);
            self.current = id;
            self.send(Request::Initialize {
                storage: self.state_database.with_file_name("vscode-storage"),
                packages,
                trusted: self.trusted,
                restricted: self.excluded.clone(),
                configuration: extensions
                    .first()
                    .map(|e| e.catalog.defaults.clone())
                    .unwrap_or_default(),
                overrides: settings.configuration.clone(),
            })?;
        }
        self.initialized = true;
        self.refresh_configuration(
            self.directory
                .as_deref()
                .map(|p| settings.initial_layer(p))
                .unwrap_or_default(),
        )
    }
    pub fn select_extension(&mut self, id: &str) -> Result<()> {
        if let Some(error) = self.unavailable.get(id) {
            bail!("{id}: {error}")
        }
        self.current = *self.routes.get(id).with_context(|| {
            crate::tr!(
                "host-select-extension-extension-is-unavailable-in-this-workspace",
                id = id.to_string()
            )
        })?;
        Ok(())
    }
    pub fn select_process(&mut self, id: u64) -> bool {
        if !self.is_current(id) {
            return false;
        }
        self.current = id;
        true
    }
    fn broadcast(&self, request: impl Fn() -> Request) -> Result<()> {
        for p in self.processes.values() {
            p.input
                .send(request())
                .map_err(|_| anyhow::anyhow!("VS Code extension host disconnected"))?;
        }
        Ok(())
    }
    pub fn refresh_configuration(&mut self, values: Map<String, Value>) -> Result<()> {
        self.broadcast(|| Request::Workspace {
            directory: self.directory.clone(),
            values: values.clone(),
        })
    }
    pub fn refresh_user_configuration(&mut self, settings: &Settings) -> Result<()> {
        self.broadcast(|| Request::UserConfiguration {
            overrides: settings.configuration.clone(),
        })
    }
    pub fn configuration_result(&mut self, id: u64, result: Value) -> Result<()> {
        self.send(Request::ConfigurationResult { id, result })
    }

    pub fn update_configuration(
        &mut self,
        id: u64,
        root: &Path,
        update: crate::project_settings::Update,
        settings: &Settings,
    ) -> Result<()> {
        let result = if self.workspace() == Some(root) {
            update.reply(Some(root), settings.workspaces.get(root), &self.excluded)
        } else {
            serde_json::json!({"error":"Workspace changed"})
        };
        self.send(Request::ConfigurationResult { id, result })
    }

    pub fn workspace(&self) -> Option<&Path> {
        self.directory.as_deref()
    }

    pub fn set_workspace(
        &mut self,
        directory: Option<PathBuf>,
        trusted: bool,
        settings: &Settings,
    ) -> Result<()> {
        if self.trusted != trusted {
            self.reset();
            self.trusted = trusted;
        }
        if self.directory == directory {
            return Ok(());
        }
        self.save_reply = None;
        self.directory = directory.clone();
        if !self.processes.is_empty() {
            let values = directory
                .as_ref()
                .map(|p| settings.initial_layer(p))
                .unwrap_or_default();
            self.refresh_configuration(values)?;
        }
        Ok(())
    }

    pub fn restore_panel(
        &mut self,
        settings: &Settings,
        extensions: &[Extension],
        id: &str,
        data: Value,
    ) -> Result<()> {
        self.start(settings, extensions)?;
        self.select_extension(id)?;
        self.send(Request::RestorePanel(data))
    }
    pub fn callback_root(&self) -> Option<PathBuf> {
        self.directory.clone()
    }
    pub fn callback(
        &mut self,
        settings: &Settings,
        extensions: &[Extension],
        extension: String,
        uri: String,
    ) -> Result<()> {
        self.start(settings, extensions)?;
        self.select_extension(&extension)?;
        self.send(Request::UriCallback { extension, uri })
    }
    pub fn activate(
        &mut self,
        settings: &Settings,
        extensions: &[Extension],
        id: &str,
    ) -> Result<()> {
        self.start(settings, extensions)?;
        self.select_extension(id)?;
        self.send(Request::Activate {
            extension: id.into(),
        })
    }

    pub fn filesystem(&self) -> Option<Arc<Endpoint>> {
        Some(self.processes.get(&self.current)?.filesystem.clone())
    }

    pub fn run(
        &mut self,
        settings: &Settings,
        extensions: &[Extension],
        invocation: Invocation,
        document: impl Into<Option<u64>>,
        text: Rope,
    ) -> Result<()> {
        ensure!(
            self.pending.is_none(),
            "A VS Code extension command is already running"
        );
        self.start(settings, extensions)?;
        self.select_extension(&invocation.extension)?;
        let id = invocation.id;
        let version = invocation
            .editor
            .as_ref()
            .map_or(0, |editor| editor.version);
        self.logs
            .source(&invocation.extension, "VS Code commands")
            .append(&crate::tr!(
                "host-run-running",
                name = invocation.command.to_string()
            ));
        let extension = invocation.extension.clone();
        let command = invocation.command.clone();
        self.send(Request::Run(invocation))?;
        self.pending = Some(Pending {
            id,
            document: document.into(),
            version,
            text,
            extension,
            command,
            deadline: Instant::now() + TIMEOUT,
        });
        Ok(())
    }

    pub fn window_peer(&self) -> Option<crate::extension_window::Peer> {
        self.processes
            .get(&self.current)
            .map(|p| Arc::downgrade(&p.window))
    }
    pub fn process_id(&self) -> Option<u64> {
        self.processes.get(&self.current).map(|p| p.id)
    }
    pub fn is_current(&self, process: u64) -> bool {
        self.processes.contains_key(&process)
    }
    pub fn save_listener(&mut self, active: bool) {
        if active {
            self.listeners.insert(self.current);
        } else {
            self.listeners.remove(&self.current);
        }
    }
    pub fn next_save_host(&mut self, after: u64) -> Option<u64> {
        let id = *self.listeners.range((after + 1)..).next()?;
        self.current = id;
        Some(id)
    }
    pub fn prompt(&mut self, request: crate::prompts::Request) -> Option<crate::prompts::Update> {
        self.processes
            .get_mut(&self.current)?
            .prompts
            .receive(request)
    }

    pub fn progress(
        &mut self,
        request: crate::extension_progress::Request,
    ) -> Option<crate::extension_progress::Task> {
        let process = self.processes.get_mut(&self.current)?;
        let input = process.input.clone();
        process.progress.receive(request, move |id| {
            let _ = input.send(Request::CancelProgress { id });
        })
    }

    pub fn notification(&mut self, request: MessageRequest) -> Option<Toast> {
        request.log_to(&self.logs.source(&request.extension, "VS Code commands"));
        Some(
            self.processes
                .get_mut(&self.current)?
                .messages
                .open(request),
        )
    }

    pub fn expire(&mut self) -> Option<Pending> {
        for process in self.processes.values_mut() {
            if let Some(pending) = &mut self.pending
                && (process.messages.waiting_on_command(pending.id)
                    || process.prompts.waiting(pending.id)
                    || process.progress.waiting(pending.id)
                    || process.window.waiting_for_path())
            {
                pending.deadline = Instant::now() + TIMEOUT;
            }
            for (id, choice) in process.messages.take_answers() {
                let _ = process.input.send(Request::MessageChoice { id, choice });
            }
        }
        if Instant::now() < self.pending.as_ref()?.deadline {
            return None;
        }
        let id = *self.routes.get(&self.pending.as_ref()?.extension)?;
        self.disconnect(id)
    }

    pub fn will_save(
        &mut self,
        editor: Snapshot,
        dirty: bool,
    ) -> Result<async_channel::Receiver<SaveEdits>> {
        self.save_id += 1;
        let (reply, receiver) = async_channel::bounded(1);
        self.send(Request::WillSave {
            id: self.save_id,
            editor,
            dirty,
        })?;
        self.saving_process = self.current;
        self.save_reply = Some(reply);
        Ok(receiver)
    }

    pub fn receive_save_edits(&mut self, id: u64, edits: SaveEdits) {
        if self.current == self.saving_process
            && self.save_id == id
            && let Some(reply) = self.save_reply.take()
        {
            let _ = reply.try_send(edits);
        }
    }

    pub fn context(&self) -> Map<String, Value> {
        let mut values = Map::new();
        for p in self.processes.values() {
            values.extend(p.context.clone())
        }
        values
    }
    pub fn set_context(&mut self, key: String, value: Option<Value>) {
        if let Some(p) = self.processes.get_mut(&self.current) {
            if let Some(value) = value {
                p.context.insert(key, value);
            } else {
                p.context.remove(&key);
            }
        }
    }
    pub fn disconnect(&mut self, id: u64) -> Option<Pending> {
        let pending = self
            .pending
            .take_if(|p| self.routes.get(&p.extension) == Some(&id));
        self.processes.remove(&id);
        self.routes.retain(|_, owner| *owner != id);
        self.listeners.remove(&id);
        if self.saving_process == id {
            self.save_reply = None;
        }
        self.initialized = false;
        pending
    }
    // A command host normally dies immediately on reset. Let the queued lifecycle event
    // reach its listeners before retiring it. Revocations never take this path.
    pub fn finish_transitions(&mut self, peers: &[crate::extension_window::Peer]) {
        let retiring: Vec<_> = self
            .processes
            .extract_if(.., |_, p| {
                peers
                    .iter()
                    .any(|peer| peer.ptr_eq(&Arc::downgrade(&p.window)))
            })
            .collect();
        if !retiring.is_empty() {
            std::thread::spawn(move || {
                let mut retiring = retiring;
                for _ in 0..100 {
                    retiring.retain_mut(|(_, p)| matches!(p.child.try_wait(), Ok(None)));
                    if retiring.is_empty() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            });
        }
    }
    pub fn reset(&mut self) {
        self.listeners.clear();
        self.save_reply = None;
        self.initialized = false;
        self.pending = None;
        self.processes.clear();
        self.routes.clear();
        self.unavailable.clear();
    }

    pub fn acknowledge(&mut self, id: u64, serial: u64, editor: Option<Snapshot>) -> Result<()> {
        self.send(Request::Ack {
            id,
            serial,
            editor,
            error: None,
        })
    }
    pub fn acknowledge_workspace(
        &mut self,
        id: u64,
        serial: u64,
        result: Result<Snapshot>,
    ) -> Result<()> {
        let (editor, error) = match result {
            Ok(snapshot) => (Some(snapshot), None),
            Err(e) => (None, Some(format!("{e:#}"))),
        };
        self.send(Request::Ack {
            id,
            serial,
            editor,
            error,
        })
    }

    fn send(&mut self, request: Request) -> Result<()> {
        let sent = self
            .processes
            .get(&self.current)
            .is_some_and(|process| process.input.send(request).is_ok());
        if !sent {
            self.disconnect(self.current);
            bail!("VS Code extension host disconnected");
        }
        Ok(())
    }
}

pub(super) struct Process {
    context: Map<String, Value>,
    window: Arc<crate::extension_window::Endpoint>,
    messages: MessageRequests,
    progress: crate::extension_progress::Host,
    prompts: crate::prompts::Host,
    filesystem: Arc<Endpoint>,
    id: u64,
    pub(super) child: Child,
    input: mpsc::Sender<Request>,
}

impl Process {
    fn start(
        id: u64,
        node: &Path,
        cache: &Path,
        logs: &ExtensionLogs,
        notify: &Arc<dyn Fn(Event) + Send + Sync>,
        adapter_root: Option<&Path>,
    ) -> Result<Self> {
        // A file manager can be launched from any directory, including an untrusted project.
        std::fs::create_dir_all(cache).context("Preparing the extension host directory")?;
        let script = adapter::program(adapter_root)?;
        let mut child = extension_node(node)
            .env_remove("DOTDIR_VSCODE_LANGUAGE")
            .env("NODE_COMPILE_CACHE", cache)
            .arg(&*script)
            .current_dir(cache)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| {
                crate::tr!(
                    "host-start-starting-the-vs-code-host-with",
                    runtime = node.display().to_string()
                )
            })?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        logs.capture(
            "VS Code commands".into(),
            child.stderr.take().expect("piped stderr"),
        );
        let (input, requests) = mpsc::channel();
        let fs_input = input.clone();
        let filesystem = Endpoint::new(move |message| {
            let _ = fs_input.send(Request::Filesystem {
                message: dotdir_extension_api::services::frame(message),
            });
        });
        let scope = filesystem.workspace_scope.clone();
        let notify_write = notify.clone();
        std::thread::spawn(move || {
            let mut writer = BufWriter::new(stdin);
            for request in requests {
                match &request {
                    Request::Initialize { trusted, .. } => scope.lock().unwrap().1 = *trusted,
                    Request::Workspace { directory, .. } => {
                        scope.lock().unwrap().0 = directory.clone()
                    }
                    _ => {}
                }
                let mut send = || -> Result<()> {
                    serde_json::to_writer(&mut writer, &request)?;
                    writer.write_all(b"\n")?;
                    writer.flush()?;
                    Ok(())
                };
                if let Err(error) = send() {
                    notify_write(Event {
                        process: id,
                        reply: Err(error.context("Sending to the VS Code host")),
                    });
                    break;
                }
            }
        });
        let prompt_input = input.clone();
        let prompts = crate::prompts::Host::new(move |event| {
            let _ = prompt_input.send(Request::PromptEvent { event });
        });
        let window = {
            let tx = input.clone();
            crate::extension_window::endpoint(move |event| {
                let _ = tx.send(Request::Window {
                    event: dotdir_extension_api::services::frame(event),
                });
            })
        };
        let storage_peer = Arc::downgrade(&window);
        let fs_replies = Arc::downgrade(&filesystem);
        let notify = notify.clone();
        std::thread::spawn(move || {
            let _script = script;
            let mut reader = BufReader::new(stdout);
            let mut line = Vec::new();
            loop {
                let mut reply = read_reply(&mut reader, &mut line);
                if let Ok(Reply::Filesystem { message }) = &mut reply
                    && fs_replies
                        .upgrade()
                        .is_some_and(|fs| fs.receive_result(message))
                {
                    continue;
                }
                if let Ok(Reply::Window {
                    event:
                        crate::extension_window::Event::Storage {
                            id,
                            extension,
                            data,
                        },
                }) = &reply
                {
                    if let Some(peer) = storage_peer.upgrade() {
                        crate::extension_storage::serve(&peer, *id, extension, data);
                    }
                    continue;
                }
                let ended = reply.is_err();
                notify(Event { process: id, reply });
                if ended {
                    break;
                }
            }
        });
        Ok(Self {
            id,
            child,
            context: Map::new(),
            window,
            input,
            filesystem,
            prompts,
            messages: Default::default(),
            progress: Default::default(),
        })
    }
}

pub(crate) static HOST_IDENTITY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
pub(crate) fn extension_node(node: &Path) -> Command {
    let mut command = node_command(node);
    command.env(
        "DOTDIR_SERVICE_PROTOCOL",
        dotdir_extension_api::services::VERSION.to_string(),
    );
    command.env("DOTDIR_INTERACTIVE_SERVICES", "1");
    command.env("DOTDIR_LOCAL_MUTATIONS", "1");
    if let Some(identity) = HOST_IDENTITY.get() {
        command.env("DOTDIR_HOST_IDENTITY", identity);
    }
    command
}
pub(crate) fn node_command(node: &Path) -> Command {
    let mut command = background_command(node);
    command.env_remove("NODE_OPTIONS");
    if let Ok(exe) = std::env::current_exe() {
        #[cfg(test)]
        command.env("DOTDIR_TEST_HIDE_WEBVIEWS", "1");
        #[cfg(test)]
        let exe = std::env::var_os("DOTDIR_TEST_WEBVIEW_EXE")
            .map(PathBuf::from)
            .unwrap_or(exe);
        command.env("DOTDIR_WEBVIEW_EXE", exe);
    }
    command
}

pub(crate) use dotdir_core::process::background_command;

impl Drop for Process {
    fn drop(&mut self) {
        self.filesystem.disconnect();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read_reply(reader: &mut impl BufRead, line: &mut Vec<u8>) -> Result<Reply> {
    line.clear();
    let bytes = reader.take(MAX_REPLY_BYTES + 1).read_until(b'\n', line)?;
    ensure!(
        bytes > 0,
        "VS Code extension host exited. Check that Node.js 22.15 or newer is installed"
    );
    ensure!(
        bytes as u64 <= MAX_REPLY_BYTES && line.last() == Some(&b'\n'),
        "Invalid or oversized VS Code extension host message"
    );
    serde_json::from_slice(line).context("Reading the VS Code extension host reply")
}
