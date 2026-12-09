use super::*;
use crate::extension_adapter::{PrepareWorkspaceEdit, WorkspaceTextEdit};
use anyhow::{Result, ensure};
use gpui_kit::component::input::Rope;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    io::{Read, Seek, Write},
};

// A moved entry may no longer exist. Resolve aliases in its parent path.
fn local_entry_path(path: &Path) -> PathBuf {
    // New nested folders may have missing parents. Preserve the final entry
    // itself, including symlinks being deleted.
    for parent in path.ancestors().skip(1) {
        if let Ok(base) = parent.canonicalize() {
            return base.join(path.strip_prefix(parent).unwrap());
        }
    }
    path.to_owned()
}

impl extension_adapter::PrepareWorkspaceEdit for WorkspaceTextEdit {
    fn prepare(&self, text: &Rope) -> Result<extension_adapter::EditBatch> {
        let mut hash = Sha256::new();
        for chunk in text.chunks() {
            hash.update(chunk.as_bytes());
        }
        ensure!(
            <[u8; 32]>::from(hash.finalize()) == self.digest,
            "Contents changed during workspace edit"
        );
        extension_adapter::EditBatch::prepare(
            text,
            self.edits.iter().cloned().map(Into::into).collect(),
        )
        .context("Language server returned invalid or overlapping text ranges")
    }
}

struct DiskEdit {
    path: PathBuf,
    file: File,
    original: String,
    replacement: String,
}

impl DiskEdit {
    fn prepare(path: PathBuf, edits: WorkspaceTextEdit) -> Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(&path)?;
        file.try_lock()?;
        let mut original = String::new();
        (&file).read_to_string(&mut original)?;
        let batch = edits.prepare(&Rope::from(original.as_str()))?;
        let mut replacement = original.clone();
        replacement.replace_range(batch.range, &batch.text);
        Ok(Self {
            path,
            file,
            original,
            replacement,
        })
    }

    fn check(&self, undo: bool) -> Result<()> {
        ensure!(
            same_file::Handle::from_file(self.file.try_clone()?)?
                == same_file::Handle::from_path(&self.path)?,
            "{} was replaced during workspace edit",
            self.path.display()
        );
        let mut reader = self.file.try_clone()?;
        reader.rewind()?;
        let expected = if undo {
            &self.replacement
        } else {
            &self.original
        };
        ensure!(
            ContentHash::from_file(&mut reader)? == ContentHash::new(expected.as_bytes()),
            "{} changed during workspace edit",
            self.path.display()
        );
        Ok(())
    }

    fn publish(&mut self, undo: bool) -> Result<()> {
        let path = self.path.clone();
        let original = self.file.try_clone()?;
        let next = if undo {
            &self.original
        } else {
            &self.replacement
        };
        // Keep the published identity for rollback. Never undo over a later edit.
        self.file = dotdir_core::replacement::replace_existing(
            &path,
            &original,
            |out| -> Result<()> {
                out.write_all(next.as_bytes())?;
                Ok(())
            },
            |out| {
                self.check(undo)?;
                out.try_lock()?;
                Ok(out.try_clone()?)
            },
        )?;
        Ok(())
    }

    fn commit(files: &mut [Self]) -> Result<()> {
        for edit in files.iter_mut() {
            edit.check(false)?;
        }
        for index in 0..files.len() {
            let edit = &mut files[index];
            if let Err(error) = edit.publish(false) {
                let failed = edit.path.clone();
                let mut failures = Vec::new();
                for edit in files[..index].iter_mut().rev() {
                    if let Err(error) = edit.publish(true) {
                        failures.push(format!("{}: {error}", edit.path.display()));
                    }
                }
                ensure!(
                    failures.is_empty(),
                    "Workspace edit failed for {}: {error}. Could not restore {}",
                    failed.display(),
                    failures.join(", ")
                );
                return Err(error).with_context(|| format!("Could not edit {}", failed.display()));
            }
        }
        Ok(())
    }
}

impl extension_adapter::ResourceEdit {
    fn apply(self, mut guard_path: impl FnMut(&Path, Option<&Path>) -> Result<()>) -> Result<bool> {
        use base64::Engine;
        use std::fs;
        use std::io::ErrorKind;
        let local = |uri: &lsp_types::Uri| -> Result<PathBuf> {
            let path = lsp::uri_to_path(uri).context("File operations require local files")?;
            ensure!(
                path.file_name().is_some(),
                "Cannot change a filesystem root"
            );
            Ok(path)
        };
        match self {
            Self::Create {
                uri,
                options,
                contents,
            } => {
                let path = local(&uri)?;
                if !options.overwrite
                    && options.ignore_if_exists
                    && fs::symlink_metadata(&path).is_ok()
                {
                    return Ok(false);
                }
                guard_path(&path, None)?;
                let data = base64::engine::general_purpose::STANDARD
                    .decode(contents.unwrap_or_default())?;
                let parent = path.parent().context("Missing parent folder")?;
                fs::create_dir_all(parent)?;
                let mut staged = tempfile::NamedTempFile::new_in(parent)?;
                staged.write_all(&data)?;
                if options.overwrite {
                    if let Ok(meta) = fs::symlink_metadata(&path)
                        && meta.is_file()
                    {
                        staged.as_file().set_permissions(meta.permissions())?;
                    }
                    staged.persist(&path)?;
                } else if let Err(error) = staged.persist_noclobber(&path) {
                    if !(options.ignore_if_exists && error.error.kind() == ErrorKind::AlreadyExists)
                    {
                        return Err(error.into());
                    }
                }
            }
            Self::Rename {
                uri,
                new_uri,
                options,
            } => {
                let from = local(&uri)?;
                let to = local(&new_uri)?;
                fs::symlink_metadata(&from)?;
                if from == to
                    || (!options.overwrite
                        && options.ignore_if_exists
                        && fs::symlink_metadata(&to).is_ok())
                {
                    return Ok(false);
                }
                guard_path(&from, Some(&to))?;
                guard_path(&to, None)?;
                if options.overwrite {
                    fs::rename(from, to)?;
                } else if let Err(error) = dotdir_core::rename_no_replace(&from, &to) {
                    if options.ignore_if_exists && error.kind() == ErrorKind::AlreadyExists {
                        return Ok(false);
                    }
                    return Err(error.into());
                }
            }
            Self::Delete { uri, options } => {
                let path = local(&uri)?;
                let meta = match fs::symlink_metadata(&path) {
                    Err(error)
                        if options.ignore_if_not_exists && error.kind() == ErrorKind::NotFound =>
                    {
                        return Ok(false);
                    }
                    result => result?,
                };
                guard_path(&path, None)?;
                if meta.is_dir() && options.recursive {
                    fs::remove_dir_all(path)?;
                } else if meta.is_dir() {
                    fs::remove_dir(path)?;
                } else {
                    fs::remove_file(path)?;
                }
            }
        }
        Ok(true)
    }
}

impl DotDir {
    pub(super) fn request_symbol(
        &mut self,
        id: u64,
        offset: usize,
        method: &'static str,
        name: Option<&str>,
        owner: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let doc = &self.documents[&id];
        let selected = match owner {
            Some(session) => doc.services.session(session),
            None if method == "textDocument/prepareRename" => doc
                .services
                .buffers
                .iter()
                .find(|b| b.providers.borrow().rename),
            None => doc.services.primary(),
        };
        let Some(buffer) = selected.cloned() else {
            return;
        };
        let text = doc.input.read(cx).text();
        let fallback = if method == "textDocument/prepareRename" {
            text.word_range(offset)
                .map(|range| text.slice(range).to_string())
        } else {
            None
        };
        let task = if matches!(
            method,
            "textDocument/references"
                | "textDocument/implementation"
                | "textDocument/declaration"
                | "textDocument/typeDefinition"
        ) {
            doc.services.locations(text, offset, method, cx)
        } else {
            buffer.symbol_request(text, offset, method, name, cx)
        };
        // Only preparation is speculative. Send the actual edit to the winning session once.
        let mut requests = vec![(buffer.clone(), buffer.revision(), task)];
        if method == "textDocument/prepareRename" {
            for candidate in &doc.services.buffers {
                if candidate.session() == buffer.session() || !candidate.providers.borrow().rename {
                    continue;
                }
                let task = candidate.symbol_request(text, offset, method, None, cx);
                requests.push((candidate.clone(), candidate.revision(), task));
            }
        }
        let navigation = cx.spawn_in(window, async move |this, cx| {
            let mut requests = requests.into_iter();
            let (buffer, revision, result) = loop {
                let (buffer, revision, task) = requests.next().unwrap();
                let result = task.await;
                if result.is_ok() || requests.len() == 0 {
                    break (buffer, revision, result);
                }
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(doc) = this.documents.get(&id) else {
                    return;
                };
                if this.active_document() != Some(id)
                    || this.has_dialog()
                    || !doc
                        .services
                        .session(buffer.session())
                        .is_some_and(|b| Rc::ptr_eq(b, &buffer))
                {
                    return;
                }
                buffer.change(doc.input.read(cx).text().clone());
                let result = (|| -> Result<()> {
                    let value = result?;
                    ensure!(
                        buffer.revision() == revision,
                        "Document changed. Run the command again."
                    );
                    match method {
                        "textDocument/references"
                        | "textDocument/implementation"
                        | "textDocument/declaration"
                        | "textDocument/typeDefinition" => {
                            let results: Vec<lsp_types::Location> = serde_json::from_value(value)?;
                            if method == "textDocument/references" {
                                let text = this.documents[&id].input.read(cx).text();
                                let symbol = text
                                    .word_range(offset)
                                    .map(|r| text.slice(r).to_string())
                                    .unwrap_or_default();
                                this.show_references(symbol, &buffer, results, window, cx);
                            } else {
                                this.show_symbol_locations(method, id, results, window, cx);
                            }
                        }
                        "textDocument/prepareRename" => {
                            let name: Option<String> = serde_json::from_value(value)?;
                            this.prompt(
                                PromptKind::RenameSymbol {
                                    id,
                                    session: buffer.session(),
                                    revision,
                                    offset,
                                },
                                "Rename Symbol",
                                "Enter the new name for this symbol across the project.".into(),
                                name.or(fallback).unwrap_or_default(),
                                window,
                                cx,
                            );
                            this.dialog_input.update(cx, |input, cx| {
                                input.set_selected_range(0..input.value().len(), cx);
                            });
                        }
                        "dotdir/renameSymbol" => {
                            let files = serde_json::from_value(value)?;
                            let count = this.apply_workspace_edits(files, window, cx)?;
                            this.status = format!("Renamed symbol in {count} file(s)");
                        }
                        _ => anyhow::bail!("Unknown language request: {method}"),
                    }
                    Ok(())
                })();
                if let Err(error) = result {
                    this.report_error(
                        match method {
                            "textDocument/references" => "Find References",
                            "textDocument/implementation" => "Go to Implementation",
                            "textDocument/declaration" => "Go to Declaration",
                            "textDocument/typeDefinition" => "Go to Type Definition",
                            _ => "Rename Symbol",
                        },
                        &error,
                        cx,
                    );
                }
                cx.notify();
            });
        });
        if method == "dotdir/renameSymbol" {
            navigation.detach();
        } else {
            self.documents.get_mut(&id).unwrap().services.navigation = Some(navigation);
        }
    }

    pub(super) fn open_symbol_target(
        &mut self,
        id: u64,
        target: lsp_types::Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        if let Some(path) = doc
            .services
            .buffers
            .iter()
            .find_map(|b| b.source_location(&target.uri))
        {
            self.open_definition_preview(self.active, path, Some(target.range.start), window, cx);
            return;
        }
        let buffers = doc.services.buffers.clone();
        cx.spawn(async move |this, cx| {
            for b in buffers {
                let Ok(Some(task)) = this.update(cx, |this, cx| {
                    let doc = this.documents.get(&id)?;
                    Some(b.query(
                        doc.input.read(cx).text(),
                        "dotdir/openNavigationTarget",
                        serde_json::json!(target),
                        cx,
                    ))
                }) else {
                    return;
                };
                if matches!(task.await, Ok(serde_json::Value::Bool(true))) {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.status = format!("Cannot open {}", target.uri.as_str());
                cx.notify();
            });
        })
        .detach();
    }

    fn show_symbol_locations(
        &mut self,
        method: &str,
        id: u64,
        mut locations: Vec<lsp_types::Location>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        locations
            .sort_by(|a, b| (a.uri.as_str(), a.range.start).cmp(&(b.uri.as_str(), b.range.start)));
        locations.dedup_by(|a, b| a.uri == b.uri && a.range.start == b.range.start);
        let title = match method {
            "textDocument/implementation" => "Implementations",
            "textDocument/declaration" => "Declarations",
            "textDocument/typeDefinition" => "Type definitions",
            _ => unreachable!(),
        };
        if locations.is_empty() {
            self.status = format!("No {} found", title.to_lowercase());
            return;
        }
        if let [target] = locations.as_slice() {
            self.open_symbol_target(id, target.clone(), window, cx);
            return;
        }
        let items = locations
            .iter()
            .map(|target| {
                let pos = target.range.start;
                let path = self.documents[&id]
                    .services
                    .buffers
                    .iter()
                    .find_map(|b| b.source_location(&target.uri))
                    .map(|p| p.display())
                    .unwrap_or_else(|| target.uri.as_str().to_owned());
                extension_adapter::QuickPickItem {
                    label: format!(
                        "{}:{}:{}",
                        path.rsplit(['/', '\\']).next().unwrap_or(&path),
                        pos.line + 1,
                        pos.character + 1
                    ),
                    description: None,
                    detail: Some(path),
                    separator: false,
                }
            })
            .collect();
        self.show_modal(
            Modal::QuickPick {
                request: extension_adapter::QuickPick {
                    title: Some(format!("{title} ({})", locations.len())),
                    place_holder: Some(format!("Filter {}", title.to_lowercase())),
                    items,
                    match_on_description: false,
                    match_on_detail: true,
                },
                action: QuickPickAction::Locations(id, locations),
            },
            window,
            cx,
        );
    }

    pub(super) fn apply_workspace_edits(
        &mut self,
        changes: Vec<extension_adapter::WorkspaceChange>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<usize> {
        let count = changes.len();
        ensure!(count > 0, "The language server returned no edits");
        let mut text = Vec::new();
        for change in changes {
            match change {
                extension_adapter::WorkspaceChange::Text(file) => text.push(file),
                extension_adapter::WorkspaceChange::Resource(resource) => {
                    if !text.is_empty() {
                        self.apply_workspace_text(std::mem::take(&mut text), window, cx)?;
                    }
                    self.apply_file_operation(resource, cx)?;
                }
            }
        }
        if !text.is_empty() {
            self.apply_workspace_text(text, window, cx)?;
        }
        Ok(count)
    }

    fn apply_file_operation(
        &mut self,
        edit: extension_adapter::ResourceEdit,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let others: Vec<_> = self
            .workspace
            .other_windows(self.window_id)
            .into_iter()
            .filter_map(|w| w.upgrade())
            .collect();
        let mut moved = HashMap::<u64, HashMap<u64, PathBuf>>::new();
        let guard = LOCAL_SAVE_LOCK.lock().unwrap();
        let applied = edit.apply(|path, destination| {
            let canonical = local_entry_path(path);
            let mut inspect = |view: &Self| -> Result<()> {
                for tab in view.panes.iter().flat_map(|p| &p.tabs) {
                    let Some((location, saving, _)) = view.file_changes(&tab.content, cx) else {
                        continue;
                    };
                    let Some(local) = location.local() else {
                        continue;
                    };
                    let resolved = local.canonicalize().unwrap_or_else(|_| local.to_owned());
                    let Some(relative) = local
                        .strip_prefix(path)
                        .ok()
                        .or_else(|| resolved.strip_prefix(&canonical).ok())
                    else {
                        continue;
                    };
                    if let (Some(to), TabContent::Document(id), false) =
                        (destination, &tab.content, saving)
                    {
                        let target = if relative.as_os_str().is_empty() {
                            to.to_owned()
                        } else {
                            to.join(relative)
                        };
                        moved.entry(view.window_id).or_default().insert(*id, target);
                    } else {
                        anyhow::bail!(
                            "Close open tabs under {} before replacing or deleting them",
                            path.display()
                        );
                    }
                }
                Ok(())
            };
            inspect(self)?;
            for other in &others {
                inspect(other.read(cx))?;
            }
            Ok(())
        })?;
        drop(guard);
        if applied && !moved.is_empty() {
            self.retarget_workspace_documents(&mut moved, cx);
            for other in others {
                other.update(cx, |view, cx| {
                    view.retarget_workspace_documents(&mut moved, cx)
                });
            }
        }
        Ok(())
    }

    pub(super) fn prepare_change(
        &self,
        kind: lsp::FileChange,
        path: &Path,
        ready: mpsc::Sender<lsp::MovePreparation>,
        cx: &Context<Self>,
    ) {
        let path = local_entry_path(path);
        self.file_listeners(&path, &path, Some(kind), cx)
            .prepare_change(&path, kind, ready);
    }
    pub(super) fn committed_change(
        &mut self,
        kind: lsp::FileChange,
        path: &Path,
        edits: Vec<lsp::PreparedRename>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = local_entry_path(path);
        if let Err(error) = self.apply_prepared_imports(edits, &path, &path, window, cx) {
            self.report_error("Could Not Apply File Edits", &error, cx)
        }
        self.file_listeners(&path, &path, Some(kind), cx)
            .committed(&path, kind);
    }
    pub(super) fn prepare_local_move(
        &self,
        source: &Path,
        destination: &Path,
        ready: mpsc::Sender<lsp::MovePreparation>,
        cx: &Context<Self>,
    ) {
        let old = local_entry_path(source);
        let new = local_entry_path(destination);
        self.rename_listeners(&old, &new, cx)
            .prepare(&old, &new, ready);
    }

    fn rename_listeners(
        &self,
        source: &Path,
        destination: &Path,
        cx: &Context<Self>,
    ) -> lsp::RenameListeners {
        self.file_listeners(source, destination, None, cx)
    }
    fn file_listeners(
        &self,
        source: &Path,
        destination: &Path,
        kind: Option<lsp::FileChange>,
        cx: &Context<Self>,
    ) -> lsp::RenameListeners {
        let mut listeners = lsp::RenameListeners::default();
        let mut collect = |view: &Self| {
            view.language_servers
                .collect_file_listeners(source, destination, kind, &mut listeners);
            for (peer, catalog) in view.command_router.editor_peers() {
                if let Some(root) = catalog.project() {
                    listeners.collect_command(
                        peer,
                        catalog,
                        source,
                        destination,
                        kind,
                        view.settings.trusted_path(root).is_some(),
                    );
                }
            }
            for doc in view.documents.values() {
                for buffer in &doc.services.buffers {
                    buffer.change(doc.input.read(cx).text().clone());
                }
            }
        };
        collect(self);
        for other in self
            .workspace
            .other_windows(self.window_id)
            .into_iter()
            .filter_map(|w| w.upgrade())
        {
            collect(other.read(cx));
        }
        listeners
    }

    pub(super) fn local_file_moved(
        &mut self,
        source: &Path,
        destination: &Path,
        edits: Vec<lsp::PreparedRename>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let old = local_entry_path(source);
        let new = local_entry_path(destination);
        let others: Vec<_> = self
            .workspace
            .other_windows(self.window_id)
            .into_iter()
            .filter_map(|w| w.upgrade())
            .collect();
        let mut moved = HashMap::<u64, HashMap<u64, PathBuf>>::new();
        let mut inspect = |view: &Self| {
            for (&id, doc) in view.documents.iter() {
                if let Some(path) = doc.path.local()
                    && let Some(relative) = path
                        .strip_prefix(source)
                        .ok()
                        .or_else(|| path.strip_prefix(&old).ok())
                {
                    let target = if relative.as_os_str().is_empty() {
                        new.clone()
                    } else {
                        new.join(relative)
                    };
                    moved.entry(view.window_id).or_default().insert(id, target);
                }
            }
        };
        inspect(self);
        for other in &others {
            inspect(other.read(cx));
        }
        self.retarget_workspace_documents(&mut moved, cx);
        for other in others {
            other.update(cx, |view, cx| {
                view.retarget_workspace_documents(&mut moved, cx)
            });
        }
        if let Err(error) = self.apply_prepared_imports(edits, &old, &new, window, cx) {
            self.report_error("Could Not Update Imports", &error, cx);
        }
        self.rename_listeners(&old, &new, cx).notify(&old, &new);
    }

    fn apply_prepared_imports(
        &mut self,
        edits: Vec<lsp::PreparedRename>,
        old: &Path,
        new: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let mut files = std::collections::BTreeMap::<String, WorkspaceTextEdit>::new();
        for batch in edits {
            for file in batch.into_files(old, new)? {
                let key = file.uri.as_str().to_owned();
                let Some(merged) = files.get_mut(&key) else {
                    files.insert(key, file);
                    continue;
                };
                ensure!(
                    merged.digest == file.digest,
                    "Import updates disagree about the original contents"
                );
                for edit in file.edits {
                    if !merged.edits.contains(&edit) {
                        merged.edits.push(edit);
                    }
                }
            }
        }
        if !files.is_empty() {
            self.apply_workspace_text(files.into_values().collect(), window, cx)?;
        }
        Ok(())
    }

    fn retarget_workspace_documents(
        &mut self,
        moved: &mut HashMap<u64, HashMap<u64, PathBuf>>,
        cx: &mut Context<Self>,
    ) {
        let Some(paths) = moved.remove(&self.window_id) else {
            return;
        };
        for (id, path) in paths {
            let doc = self.documents.get_mut(&id).unwrap();
            doc.clear_language_server(None, cx);
            doc.path = Location::Local(path);
            doc.last_disk_revision = None;
            for editor in std::iter::once(&doc.input).chain(doc.inactive_editor()) {
                editor.update(cx, |state, cx| {
                    self.grammars.configure(doc.path.name_path(), state, cx)
                });
            }
            self.enable_language_server(id, cx);
        }
        self.persist(cx);
        cx.notify();
    }

    pub(super) fn apply_workspace_text(
        &mut self,
        files: Vec<WorkspaceTextEdit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<usize> {
        let count = files.len();
        ensure!(count > 0, "The language server returned no edits");
        let mut seen = HashSet::new();
        let mut buffers = Vec::new();
        let mut disk = Vec::new();
        // Enumerate editors once, including duplicate tabs and other windows. Each
        // matching editor must accept the server's original text before any write.
        let mut editors: HashMap<PathBuf, Vec<_>> = HashMap::new();
        let mut busy = HashSet::new();
        let mut collect = |view: &Self| {
            for doc in view.documents.values().filter(|doc| !doc.readonly) {
                if let Some(path) = doc.path.local().and_then(|p| p.canonicalize().ok()) {
                    if doc.saving() {
                        busy.insert(path.clone());
                    }
                    editors
                        .entry(path)
                        .or_default()
                        .push((view.window_handle, doc.input.clone()));
                }
            }
            for tab in view.panes.iter().flat_map(|p| &p.tabs) {
                if matches!(&tab.content, TabContent::Hex { .. })
                    && let Some((path, saving, dirty)) = view.file_changes(&tab.content, cx)
                    && (saving || dirty)
                    && let Some(path) = path.local().and_then(|p| p.canonicalize().ok())
                {
                    busy.insert(path);
                }
            }
        };
        collect(self);
        for other in self
            .workspace
            .other_windows(self.window_id)
            .into_iter()
            .filter_map(|w| w.upgrade())
        {
            collect(other.read(cx));
        }

        let _guard = LOCAL_SAVE_LOCK.lock().unwrap();
        for edits in files {
            let path = lsp::uri_to_path(&edits.uri)
                .context("Workspace edits require local files")?
                .canonicalize()?;
            ensure!(
                seen.insert(path.clone()),
                "Duplicate workspace edit target: {}",
                path.display()
            );
            ensure!(
                !busy.contains(&path),
                "Pending changes or a save in progress for {}",
                path.display()
            );
            if let Some(open) = editors.remove(&path) {
                for (owner, editor) in open {
                    let batch = edits
                        .prepare(editor.read(cx).text())
                        .with_context(|| path.display().to_string())?;
                    buffers.push((owner, editor, batch));
                }
            } else {
                disk.push(
                    DiskEdit::prepare(path.clone(), edits)
                        .with_context(|| path.display().to_string())?,
                );
            }
        }
        DiskEdit::commit(&mut disk)?;
        drop(disk);
        drop(_guard);
        for (owner, editor, batch) in buffers {
            if owner == self.window_handle {
                editor.update(cx, |editor, cx| batch.apply(editor, window, cx));
            } else {
                owner.update(cx, |_, window, cx| {
                    editor.update(cx, |editor, cx| batch.apply(editor, window, cx))
                })?;
            }
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DiskEdit, Duration, ExtensionLogs, HashSet, Instant, LanguageServers, PathBuf, Result,
        Rope, WorkspaceTextEdit, extension_adapter, json, lsp,
    };
    use crate::extension_adapter::PrepareWorkspaceEdit;
    use std::fs;

    #[test]
    #[ignore = "requires the installed TypeScript 7 VS Code extension"]
    fn typescript_references_and_cross_file_rename() {
        exercise_symbols(false, false);
    }

    #[test]
    #[ignore = "requires the installed rust-analyzer VS Code extension"]
    fn rust_references_and_cross_file_rename() {
        exercise_symbols(true, false);
    }

    #[test]
    fn failed_second_publication_restores_the_first_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut edits = Vec::new();
        for name in ["first", "second"] {
            let path = dir.path().join(name);
            fs::write(&path, "old").unwrap();
            let edit=serde_json::from_value(json!({
                "uri":url::Url::from_file_path(&path).unwrap().as_str(),
                "digest":<[u8;32]>::from(<sha2::Sha256 as sha2::Digest>::digest(b"old")),
                "edits":[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":3}},"newText":"new"}]
            })).unwrap();
            edits.push(DiskEdit::prepare(path, edit).unwrap());
        }
        fs::hard_link(&edits[1].path, dir.path().join("alias")).unwrap();
        assert!(DiskEdit::commit(&mut edits).is_err());
        drop(edits);
        for name in ["first", "second", "alias"] {
            assert_eq!(fs::read(dir.path().join(name)).unwrap(), b"old");
        }
    }

    #[test]
    fn changed_second_file_prevents_all_disk_writes() {
        let temp = tempfile::tempdir().unwrap();
        let mut staged = Vec::new();
        for name in ["one.ts", "two.ts"] {
            let path = temp.path().join(name);
            fs::write(&path, "old").unwrap();
            let file: WorkspaceTextEdit = serde_json::from_value(json!({
                "uri": url::Url::from_file_path(&path).unwrap().as_str(),
                "digest": <[u8; 32]>::from(<sha2::Sha256 as sha2::Digest>::digest(b"old")),
                "edits": [{"range": {"start":{"line":0,"character":0}, "end":{"line":0,"character":3}}, "newText":"new"}]
            })).unwrap();
            staged.push(DiskEdit::prepare(path, file).unwrap());
        }
        // Use the locked handle so this also simulates drift on Windows.
        use std::io::{Seek, Write};
        staged[1].file.rewind().unwrap();
        staged[1].file.write_all(b"external change").unwrap();
        assert!(DiskEdit::commit(&mut staged).is_err());
        drop(staged);
        assert_eq!(
            fs::read_to_string(temp.path().join("one.ts")).unwrap(),
            "old"
        );
        assert_eq!(
            fs::read_to_string(temp.path().join("two.ts")).unwrap(),
            "external change"
        );
    }

    #[test]
    #[ignore = "requires Node.js 22.15 or newer"]
    fn node_workspace_file_operations_and_vfs_roundtrip() -> Result<()> {
        use crate::filesystems::{Filesystems, ProviderPath};
        use dotdir_core::copy::CancelToken;
        use std::sync::mpsc;
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let ext = root.join("extension-package");
        fs::create_dir(&ext)?;
        fs::write(ext.join("package.json"), json!({
            "name":"fs","publisher":"fixture","version":"1.0.0","main":"main.cjs",
            "activationEvents":["onFileSystem:test-mem"],
            "contributes":{"commands":[{"command":"fixture.exercise","title":"Exercise File API"}]}
        }).to_string())?;
        fs::write(
            ext.join("main.cjs"),
            include_str!("../../tests/fixtures/workspace-fs.cjs"),
        )?;
        let settings = extension_adapter::Settings {
            enabled: vec!["fixture.fs".into()],
            ..Default::default()
        };
        let extensions = extension_adapter::discover(&root, &settings);
        let logs = ExtensionLogs::default();
        logs.append("fixture", "hello from DotDir");
        let files = Filesystems::new(logs.clone());
        let (send, events) = mpsc::channel();
        let mut host = extension_adapter::Host::new(
            root.join("cache"),
            root.join("state.sqlite3"),
            logs,
            move |e| {
                let _ = send.send(e);
            },
        );
        host.set_workspace(Some(root.to_owned()), true, &settings)?;
        host.start(&settings, &extensions)?;
        let endpoint = host.filesystem().unwrap();
        let scheme = extensions[0].filesystem_schemes().next().unwrap();
        files.mount_extension(scheme, &endpoint, false)?;
        let folder = ProviderPath::root(scheme);
        let listed = files.read_directory(&folder)?;
        assert_eq!(listed.len(), 1);
        assert_eq!((&*listed[0].name, listed[0].size), ("probe #.bin", 3));
        // Startup can publish other notices before the provider registers.
        let message = loop {
            if let extension_adapter::Reply::Filesystem { message } =
                events.recv_timeout(Duration::from_secs(5))?.reply?
            {
                assert_eq!(message["op"], "register");
                break message;
            }
        };
        files.handle_extension_fs(endpoint.clone(), message)?;
        let path = folder.checked_child("probe #.bin")?;
        let cancel = CancelToken::new();
        assert_eq!(files.read_file(&path, 3, &cancel)?, [255, 0, 42]);
        assert!(files.read_file(&path, 2, &cancel).is_err());
        let (_, target) = files.open_remote_document(&path, &cancel)?;
        let target = target.unwrap();
        files.save_remote_document(&path, target.clone(), vec![9, 0], &cancel)?;
        assert!(
            files
                .save_remote_document(&path, target, vec![7], &cancel)
                .is_err()
        );
        let source = root.join("source.txt");
        fs::write(&source, "source")?;
        fs::write(root.join("remove"), "remove me")?;
        let text = Rope::from("source");
        let snapshot = || extension_adapter::editor_snapshot(&source, 1, &text, 0..0, false);
        let extension = &extensions[0];
        host.run(
            &settings,
            &extensions,
            extension.invocation(&extension.commands[0], 1, snapshot()),
            1,
            text.clone(),
        )?;
        loop {
            match events.recv_timeout(Duration::from_secs(5))?.reply? {
                extension_adapter::Reply::Filesystem { message } => {
                    files.handle_extension_fs(endpoint.clone(), message)?;
                }
                extension_adapter::Reply::WorkspaceEdit {
                    files, id, serial, ..
                } => {
                    assert_eq!(files.len(), 5);
                    for change in files {
                        match change {
                            extension_adapter::WorkspaceChange::Text(file) => {
                                let mut edits = [DiskEdit::prepare(
                                    lsp::uri_to_path(&file.uri).unwrap(),
                                    file,
                                )?];
                                DiskEdit::commit(&mut edits)?;
                            }
                            extension_adapter::WorkspaceChange::Resource(file) => {
                                file.apply(|_, _| Ok(()))?;
                            }
                        }
                    }
                    host.acknowledge(id, serial, Some(snapshot()))?;
                }
                extension_adapter::Reply::Done { error, .. } => {
                    if let Some(error) = error {
                        return Err(error.into());
                    }
                    break;
                }
                _ => {}
            }
        }
        assert!(!root.join("new.txt").exists() && !root.join("remove").exists());
        assert_eq!(fs::read(root.join("renamed.txt"))?, b"updated second");
        assert!(files.check(&folder).is_err());
        Ok(())
    }

    #[test]
    fn workspace_resource_options_protect_existing_files_and_nonempty_folders() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("entry");
        fs::create_dir(&path)?;
        fs::write(path.join("child"), "keep")?;
        let uri = url::Url::from_file_path(&path).unwrap().to_string();
        let apply = |kind: &str, options| -> Result<()> {
            serde_json::from_value::<extension_adapter::ResourceEdit>(
                json!({"kind":kind,"uri":uri,"options":options}),
            )?
            .apply(|_, _| Ok(()))
            .map(|_| ())
        };
        assert!(apply("delete", json!({})).is_err());
        apply("create", json!({"ignoreIfExists":true}))?;
        assert_eq!(fs::read(path.join("child"))?, b"keep");
        apply("delete", json!({"recursive":true}))?;
        assert!(apply("delete", json!({})).is_err());
        apply("delete", json!({"ignoreIfNotExists":true}))?;
        apply("create", json!({}))?;
        fs::write(&path, b"keep")?;
        assert!(apply("create", json!({})).is_err());
        assert_eq!(fs::read(&path)?, b"keep");
        apply("create", json!({"overwrite":true,"ignoreIfExists":true}))?;
        assert!(fs::read(&path)?.is_empty());
        Ok(())
    }

    #[test]
    #[ignore = "requires DOTDIR_TEST_BINARY"]
    fn bundled_typescript_references_and_cross_file_rename() {
        exercise_symbols(false, true);
    }

    fn exercise_symbols(rust: bool, native: bool) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (id, path, unopened, original, consumer) = if rust {
            fs::create_dir(root.join("src")).unwrap();
            fs::write(
                root.join("Cargo.toml"),
                "[package]\nname='probe'\nversion='0.1.0'\nedition='2024'\n",
            )
            .unwrap();
            (
                "rust-lang.rust-analyzer",
                root.join("src/lib.rs"),
                root.join("src/caller.rs"),
                "mod caller;\nmod draft;\npub fn original() -> u32 { 1 }\n",
                "pub fn caller() -> u32 { /* 🦀 */ crate::original() }\r\n",
            )
        } else {
            fs::write(
                root.join("tsconfig.json"),
                r#"{"compilerOptions":{"strict":true,"types":[]}}"#,
            )
            .unwrap();
            (
                "typescriptteam.native-preview",
                root.join("source.ts"),
                root.join("caller.ts"),
                "export function original() { return 1; }\n",
                "import { original } from './source';\r\n/* 🦀 */ original();\r\n",
            )
        };
        fs::write(&path, original).unwrap();
        fs::write(&unopened, consumer).unwrap();
        let draft = path.with_file_name(if rust { "draft.rs" } else { "draft.ts" });
        fs::write(&draft, "// unchanged on disk\n").unwrap();
        let draft_text = Rope::from(consumer);

        let text = Rope::from(format!("// unsaved change\n{original}"));
        let (tx, rx) = std::sync::mpsc::channel();
        let mut servers = LanguageServers::new(
            root.join("profile"),
            ExtensionLogs::default(),
            move |notice| {
                if let lsp::Notice::EditorProviders {
                    document: 1,
                    providers,
                    ..
                } = notice
                {
                    let _ = tx.send(providers.rename);
                }
            },
        );
        let (buffer, draft_buffer) = if native {
            let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
            let mut project = servers.typescript_project(&path, "typescript").unwrap();
            project.trusted = true;
            let first = servers.attach_typescript(
                project.clone(),
                1,
                &path,
                text.clone(),
                "typescript",
                exe.clone(),
            );
            let second = servers.attach_typescript(
                project,
                2,
                &draft,
                Rope::from("// unchanged on disk\n"),
                "typescript",
                exe,
            );
            (first.unwrap(), second.unwrap())
        } else {
            let extension_dir = std::env::var_os("DOTDIR_TEST_LSP_EXTENSIONS")
                .map(PathBuf::from)
                .unwrap_or_else(|| crate::profile::config().join("extensions"));
            let mut settings = extension_adapter::Settings {
                enabled: vec![id.into()],
                ..Default::default()
            };
            let extensions = extension_adapter::discover(&extension_dir, &settings);
            let (extension, language) =
                extension_adapter::language_extension(&extensions, &settings, &path).unwrap();
            if !rust {
                let sdk = fs::read_dir(extension.directory().join("node_modules/@typescript"))
                    .unwrap()
                    .flatten()
                    .map(|e| e.path().join("lib"))
                    .find(|p| {
                        p.join(if cfg!(windows) { "tsc.exe" } else { "tsc" })
                            .is_file()
                    })
                    .unwrap();
                settings
                    .configuration
                    .insert("js/ts.experimental.useTsgo".into(), json!(true));
                settings
                    .configuration
                    .insert("js/ts.tsdk.path".into(), json!(sdk));
            }
            let buffer = servers
                .attach_extension(1, &path, text.clone(), language, extension, &settings)
                .unwrap();
            let draft_buffer = servers
                .attach_extension(
                    2,
                    &draft,
                    Rope::from("// unchanged on disk\n"),
                    language,
                    extension,
                    &settings,
                )
                .unwrap();
            (buffer, draft_buffer)
        };
        if native {
            assert!(
                rx.recv_timeout(Duration::from_secs(15)).unwrap(),
                "Rename Symbol must be available in F1"
            );
        }
        draft_buffer.change(draft_text.clone());
        let offset = text.to_string().find("original").unwrap() + 2;
        let request = |method, extra: serde_json::Value| -> Result<serde_json::Value> {
            let mut params = buffer.position_params(&text, offset);
            params
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            buffer.request(method, params)?.recv_blocking()?
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let refs = request(
                "textDocument/references",
                json!({"context": {"includeDeclaration": true}}),
            )
            .and_then(|v| Ok(serde_json::from_value::<Vec<lsp_types::Location>>(v)?));
            if let Ok(refs) = &refs {
                let paths: HashSet<_> = refs
                    .iter()
                    .filter_map(|r| lsp::uri_to_path(&r.uri))
                    .collect();
                if paths.contains(&path) && paths.contains(&unopened) && paths.contains(&draft) {
                    break;
                }
            }
            assert!(
                Instant::now() < deadline,
                "Missing project references: {refs:?}"
            );
            std::thread::sleep(Duration::from_millis(200));
        }
        let prepared = request("textDocument/prepareRename", json!({})).unwrap();
        assert!(prepared.is_null() || prepared == "original", "{prepared}");
        let files: Vec<WorkspaceTextEdit> = serde_json::from_value(
            request("dotdir/renameSymbol", json!({"newName":"renamed"})).unwrap(),
        )
        .unwrap();
        assert_eq!(files.len(), 3);
        let mut disk = Vec::new();
        for file in files {
            let target = lsp::uri_to_path(&file.uri).unwrap();
            if target == path || target == draft {
                let text = if target == path { &text } else { &draft_text };
                let batch = file.prepare(text).unwrap();
                let mut result = text.to_string();
                result.replace_range(batch.range, &batch.text);
                assert_eq!(result, text.to_string().replace("original", "renamed"));
            } else {
                assert_eq!(target, unopened);
                disk.push(DiskEdit::prepare(target, file).unwrap());
            }
        }
        DiskEdit::commit(&mut disk).unwrap();
        drop(disk);
        assert_eq!(
            fs::read_to_string(unopened).unwrap(),
            consumer.replace("original", "renamed")
        );
        assert_eq!(fs::read_to_string(path).unwrap(), original);
        assert_eq!(fs::read_to_string(draft).unwrap(), "// unchanged on disk\n");
    }
}
