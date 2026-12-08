//! Desktop adapter for the neutral document service. It owns the live editor
//! buffer, revision checks and UI context while the contract stays UI-free.
use super::extension_documents::Watch;
use super::*;
use dotdir_extension_api::services::document::{Reply, Service};
use serde_json::Value;

pub(super) struct Documents<'a, 'b> {
    app: &'a mut DotDir,
    window: &'a mut Window,
    cx: &'a mut Context<'b, DotDir>,
}

impl<'a, 'b> Documents<'a, 'b> {
    pub(super) fn new(
        app: &'a mut DotDir,
        window: &'a mut Window,
        cx: &'a mut Context<'b, DotDir>,
    ) -> Self {
        Self { app, window, cx }
    }

    fn document(&self, uri: Option<&str>) -> Option<u64> {
        match uri {
            Some(uri) => self.app.extension_document_id(uri),
            None => self
                .app
                .active_document()
                .filter(|id| self.app.documents.get(id).is_some_and(|doc| !doc.readonly)),
        }
    }
}

impl Service for Documents<'_, '_> {
    fn snapshot(&mut self, uri: Option<&str>) -> Result<Value, String> {
        match self.document(uri) {
            Some(id) => Ok(self.app.documents[&id].extension_snapshot(self.cx)),
            None if uri.is_none() => Ok(Value::Null),
            None => Err("No open document".into()),
        }
    }

    fn set_selection(&mut self, uri: &str, range: lsp_types::Range) -> Result<Value, String> {
        let id = self
            .app
            .extension_document_id(uri)
            .ok_or("Document is no longer open")?;
        let input = self.app.documents[&id].input.clone();
        let valid = input.update(&mut *self.cx, |editor, cx| {
            let text = editor.text();
            match (
                vscode::offset_at(text, range.start),
                vscode::offset_at(text, range.end),
            ) {
                (Some(start), Some(end)) => {
                    editor.set_selected_range(start..end.max(start), cx);
                    true
                }
                _ => false,
            }
        });
        if !valid {
            return Err("Invalid selection range".into());
        }
        Ok(self.app.documents[&id].extension_snapshot(self.cx))
    }

    fn watch(
        &mut self,
        extension: &str,
        id: u64,
        uri: Option<&str>,
        enabled: bool,
    ) -> Result<Value, String> {
        if !enabled {
            if let Some(entries) = self.app.extension_documents.watches.get_mut(extension) {
                entries.remove(&id);
            }
            return Ok(Value::Null);
        }
        let document = self.document(uri).ok_or("No open document")?;
        let doc = &self.app.documents[&document];
        let resolved = doc.extension_uri().ok_or("Document has no URI")?;
        let revision = doc.extension_revision(self.cx);
        let entries = self
            .app
            .extension_documents
            .watches
            .entry(extension.to_owned())
            .or_default();
        if !entries.contains_key(&id) && entries.len() >= 256 {
            return Err("Too many document subscriptions".into());
        }
        entries.insert(
            id,
            Watch {
                document,
                revision: Some(revision),
            },
        );
        Ok(json!(resolved))
    }

    fn apply_edits(
        &mut self,
        uri: &str,
        revision: &str,
        edits: Vec<dotdir_extension_api::services::Edit>,
        reply: Reply,
    ) {
        let app = &mut *self.app;
        let window = &mut *self.window;
        let cx = &mut *self.cx;
        let Some(id) = app.extension_document_id(uri) else {
            return reply(Value::Null);
        };
        let applied = app
            .documents
            .get_mut(&id)
            .is_some_and(|doc| doc.apply_extension_edits(revision, edits, window, cx));
        if !applied {
            return reply(Value::Null);
        }
        // InputEvent::Change updates dirty state at the end of this effect cycle.
        let entity = cx.entity();
        cx.defer(move |cx| {
            let this = entity.read(cx);
            reply(
                this.documents
                    .get(&id)
                    .map_or(Value::Null, |doc| doc.extension_snapshot(cx)),
            )
        });
    }
}
