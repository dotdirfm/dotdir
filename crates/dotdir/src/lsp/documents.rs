//! Standard LSP document sequencing.
//!
//! `dotdir-lsp-client` negotiates the `textDocumentSync` settings; this module
//! builds the open/change/save/close notifications that follow from them. The
//! application owns buffer identity: it decides which buffers exist, what text
//! belongs to a tracked document, and how a virtual document maps onto a
//! physical URI. It calls these builders with prepared snapshots only.

use super::*;
use dotdir_lsp_client::SyncSettings;

/// The document-synchronization subset of a server's capabilities.
#[derive(Clone, Copy)]
pub(super) struct DocumentSync {
    settings: SyncSettings,
}

impl Default for DocumentSync {
    fn default() -> Self {
        Self::new(SyncSettings::default())
    }
}

impl DocumentSync {
    pub(super) fn new(settings: SyncSettings) -> Self {
        Self { settings }
    }

    /// The `textDocument/didOpen` parameters, unless the server opted out of
    /// open/close notifications.
    pub(super) fn open(&self, uri: &str, language: &str, text: &str) -> Option<Value> {
        self.settings.open_close.then(|| {
            json!({
                "textDocument": {"uri": uri, "languageId": language, "version": 1, "text": text},
            })
        })
    }

    /// One content change, unless the server opted out of change notifications
    /// or the text is unchanged.
    pub(super) fn change(&self, old: &Rope, new: &Rope) -> Option<Value> {
        use lsp_types::TextDocumentSyncKind;
        if self.settings.kind == TextDocumentSyncKind::NONE {
            return None;
        }
        if self.settings.kind == TextDocumentSyncKind::FULL {
            let same = old.len() == new.len() && old.bytes().eq(new.bytes());
            return (!same).then(|| json!({"text": new.to_string()}));
        }
        incremental_change(old, new)
    }

    /// The `textDocument/didSave` parameters, unless the server opted out of
    /// save notifications. `text` is included only when the server asked for it.
    pub(super) fn save(&self, uri: &str, text: &str) -> Option<Value> {
        self.settings.save.then(|| {
            if self.settings.include_text {
                json!({"textDocument": {"uri": uri}, "text": text})
            } else {
                json!({"textDocument": {"uri": uri}})
            }
        })
    }

    /// The `textDocument/didClose` parameters, unless the server opted out of
    /// open/close notifications.
    pub(super) fn close(&self, uri: &str) -> Option<Value> {
        self.settings
            .open_close
            .then(|| json!({"textDocument": {"uri": uri}}))
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_notifications_follow_negotiated_settings() {
        let quiet = DocumentSync::new(SyncSettings::from_capabilities(&json!({
            "textDocumentSync": {"openClose": false, "save": false}
        })));
        assert_eq!(quiet.open("file:///a", "rust", "x"), None);
        assert_eq!(quiet.close("file:///a"), None);
        assert_eq!(quiet.save("file:///a", "x"), None);

        let text = DocumentSync::new(SyncSettings::from_capabilities(&json!({
            "textDocumentSync": {"change": 1, "save": {"includeText": true}}
        })));
        assert_eq!(
            text.open("file:///a", "rust", "x"),
            Some(json!({
                "textDocument": {
                    "uri": "file:///a", "languageId": "rust", "version": 1, "text": "x"
                }
            }))
        );
        assert_eq!(
            text.close("file:///a"),
            Some(json!({"textDocument": {"uri": "file:///a"}}))
        );
        assert_eq!(
            text.save("file:///a", "x"),
            Some(json!({"textDocument": {"uri": "file:///a"}, "text": "x"}))
        );

        let save = DocumentSync::new(SyncSettings::from_capabilities(
            &json!({"textDocumentSync": 2}),
        ));
        assert_eq!(
            save.save("file:///a", "x"),
            Some(json!({"textDocument": {"uri": "file:///a"}}))
        );
    }
}
