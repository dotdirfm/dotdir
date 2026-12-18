//! Notebook text projection. The provider owns serialization and execution.
use super::*;
use crate::extension_window::{Peer, Reply};
use dotdir_extension_api::services::notebook::Notebook;
use serde_json::Value;

#[derive(Default)]
pub(super) struct Books(Vec<Book>);
struct Book {
    peer: Peer,
    workspace: Option<PathBuf>,
    data: Notebook,
    pending: Option<Value>,
    key: u64,
}
#[derive(Clone)]
pub(crate) struct Choice {
    key: u64,
    version: u64,
    index: Option<usize>,
    action: String,
}

impl Books {
    fn update(
        &mut self,
        peer: Peer,
        workspace: Option<PathBuf>,
        key: u64,
        data: Notebook,
    ) -> anyhow::Result<Option<Value>> {
        data.validate()?;
        self.0.retain(|b| b.peer.strong_count() > 0);
        let index = self
            .0
            .iter()
            .position(|b| b.peer.ptr_eq(&peer) && b.workspace == workspace && b.data.id == data.id);
        if let Some(i) = index {
            let b = &mut self.0[i];
            anyhow::ensure!(data.version >= b.data.version, "Outdated notebook");
            if data.closed {
                self.0.remove(i);
                return Ok(None);
            }
            b.data = data;
            return Ok(b.pending.take());
        }
        if !data.closed {
            anyhow::ensure!(self.0.len() < 16, "Too many open notebooks");
            self.0.push(Book {
                peer,
                workspace,
                data,
                pending: None,
                key,
            });
        }
        Ok(None)
    }
}

impl DotDir {
    pub(super) fn receive_notebook(
        &mut self,
        reply: Reply,
        value: Value,
        adapter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = if adapter {
            if self.trusted_peer_root(&reply.peer).is_none() {
                return reply.error(tr_static!(
                    "notebooks-receive-notebook-notebooks-require-a-trusted-workspace"
                ));
            }
            None
        } else {
            if !self.guest_workspace_trusted() {
                return reply.error(tr_static!(
                    "notebooks-receive-notebook-notebooks-require-a-trusted-workspace"
                ));
            }
            self.vscode_host.workspace().map(Path::to_owned)
        };
        let data = match serde_json::from_value::<Notebook>(value) {
            Ok(b) => b,
            Err(e) => return reply.error(e),
        };
        let show = data.show && !data.closed;
        let key = self.id();
        match self
            .notebooks
            .update(reply.peer.clone(), workspace, key, data)
        {
            Err(e) => reply.error(e),
            Ok(action) => {
                reply.send(json!(action));
                if matches!(
                    self.modal,
                    Some(Modal::QuickPick {
                        action: QuickPickAction::Notebook(_),
                        ..
                    })
                ) {
                    self.modal = Some(self.book_modal());
                    cx.notify();
                } else if show && self.modal.is_none() {
                    self.show_books(window, cx);
                }
            }
        }
    }
    fn book_available(&self, b: &Book) -> bool {
        if let Some(root) = &b.workspace {
            self.guest_workspace_trusted()
                && self.vscode_host.workspace() == Some(root.as_path())
                && b.peer.strong_count() > 0
                && !crate::policy::current().restricts_packages()
        } else {
            self.trusted_peer_root(&b.peer).is_some()
        }
    }
    fn book_modal(&self) -> Modal {
        let mut items = vec![];
        let mut choices = vec![];
        for book in self.notebooks.0.iter().filter(|b| self.book_available(b)) {
            let data = &book.data;
            let mut add =
                |label: String, detail: Option<String>, index: Option<usize>, action: &str| {
                    items.push(extension_adapter::QuickPickItem {
                        label,
                        description: Some(data.label.clone()),
                        detail,
                        separator: false,
                    });
                    choices.push(Choice {
                        key: book.key,
                        version: data.version,
                        index,
                        action: action.to_owned(),
                    });
                };
            for (i, c) in data.cells.iter().enumerate() {
                let n = i + 1;
                add(
                    crate::tr!(
                        "notebooks-book-modal-edit",
                        n = n,
                        language = c.language.to_string()
                    ),
                    Some(
                        c.text
                            .lines()
                            .next()
                            .unwrap_or("")
                            .chars()
                            .take(200)
                            .collect(),
                    ),
                    Some(i),
                    "edit",
                );
                if c.running {
                    add(
                        crate::tr!("notebooks-book-modal-cancel-cell", n = n),
                        None,
                        Some(i),
                        "cancel",
                    );
                } else if c.executable {
                    add(
                        crate::tr!("notebooks-book-modal-run-cell", n = n),
                        None,
                        Some(i),
                        "run",
                    );
                }
                for item in &c.status {
                    let action = item.action.as_ref().map(|id| format!("status:{id}"));
                    add(
                        format!("  {}", item.text),
                        None,
                        Some(i),
                        action.as_deref().unwrap_or("output"),
                    );
                }
                if c.renderable {
                    add(
                        crate::tr!("notebooks-book-modal-open-rendered-output-for-cell", n = n),
                        None,
                        Some(i),
                        "render",
                    );
                }
                for line in c.output.lines().take(100) {
                    add(format!("  → {line}"), None, Some(i), "output");
                }
            }
            add(
                if data.dirty {
                    tr_static!("notebooks-book-modal-save-changes")
                } else {
                    tr_static!("notebooks-book-modal-save-notebook")
                }
                .into(),
                None,
                None,
                "save",
            );
            if !data.dirty && !data.cells.iter().any(|c| c.running) {
                add(
                    tr_static!("notebooks-book-modal-close-notebook").into(),
                    None,
                    None,
                    "close",
                );
            }
        }
        Modal::QuickPick {
            request: extension_adapter::QuickPick {
                title: Some(tr_static!("notebooks-book-modal-notebook-cells-and-outputs").into()),
                place_holder: Some(
                    if items.is_empty() {
                        tr_static!("notebooks-book-modal-no-open-notebooks")
                    } else {
                        tr_static!("notebooks-book-modal-filter-cells-and-output")
                    }
                    .into(),
                ),
                items,
                match_on_description: true,
                match_on_detail: true,
            },
            action: QuickPickAction::Notebook(choices),
        }
    }
    pub(super) fn show_books(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_modal(self.book_modal(), window, cx);
    }
    fn book_index(&self, choice: &Choice) -> Option<usize> {
        self.notebooks.0.iter().position(|b| {
            b.key == choice.key && b.data.version == choice.version && self.book_available(b)
        })
    }
    pub(super) fn notebook_action(
        &mut self,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(i) = self.book_index(&choice) else {
            return;
        };
        let book = &self.notebooks.0[i];
        if choice.action == "edit" {
            let Some(cell) = choice.index.and_then(|idx| book.data.cells.get(idx)) else {
                return;
            };
            let text = cell.text.clone();
            let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 14));
            self.prompt(
                PromptKind::EditCell(choice, input.clone()),
                tr_static!("notebooks-notebook-action-edit-cell"),
                book.data.label.clone(),
                String::new(),
                window,
                cx,
            );
            input.update(cx, |state, cx| {
                state.set_value(text, window, cx);
                state.focus(window, cx);
            });
        } else if choice.action != "output"
            && let Err(e) = self.send_cell_action(choice, None)
        {
            self.error(e, cx);
        }
    }
    pub(super) fn update_cell(
        &mut self,
        choice: Choice,
        text: String,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.send_cell_action(choice, Some(text))
    }
    fn send_cell_action(&mut self, choice: Choice, text: Option<String>) -> anyhow::Result<()> {
        let i = self
            .book_index(&choice)
            .context("Notebook changed. Reopen this cell to edit it.")?;
        let book = &mut self.notebooks.0[i];
        let event = json!({"kind":"notebookAction","notebook":book.data.id,"version":choice.version,"index":choice.index,"action":choice.action,"text":text});
        if book.workspace.is_none() {
            let endpoint = book
                .peer
                .upgrade()
                .context("Notebook provider disconnected")?;
            (endpoint.0)(event);
        } else {
            anyhow::ensure!(book.pending.is_none(), "Notebook provider busy");
            book.pending = Some(event);
        }
        Ok(())
    }
}

#[::core::prelude::v1::test]
fn older_notebook_snapshot_cannot_close_a_newer_revision() {
    let owner = crate::extension_window::endpoint(|_| {});
    let mut books = Books::default();
    let value = |version, closed| {
        serde_json::from_value(
            json!({"id":"book","label":"Unit","version":version,"closed":closed}),
        )
        .unwrap()
    };
    books
        .update(Arc::downgrade(&owner), None, 1, value(3, false))
        .unwrap();
    assert!(
        books
            .update(Arc::downgrade(&owner), None, 2, value(2, true))
            .is_err()
    );
    assert_eq!(books.0.len(), 1);
    books
        .update(Arc::downgrade(&owner), None, 3, value(3, true))
        .unwrap();
    assert!(books.0.is_empty());
}
