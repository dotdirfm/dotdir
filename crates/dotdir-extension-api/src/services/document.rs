//! UI-independent document operations shared by extension transports.
//! Implementations keep the live buffer, revision checks and undo guarantees
//! desktop-side; this module only defines the seam and the shared dispatch.
use crate::services::{Edit, Request};
use lsp_types::Range;
use serde_json::Value;

/// Delivers the deferred result of a revision-checked edit.
pub type Reply = Box<dyn FnOnce(Value) + 'static>;

pub trait Service {
    /// Read the active document (`uri: None`) or one open document.
    fn snapshot(&mut self, uri: Option<&str>) -> Result<Value, String>;
    /// Move the selection of an open document without focusing it.
    fn set_selection(&mut self, uri: &str, range: Range) -> Result<Value, String>;
    /// Subscribe or unsubscribe a caller-scoped id to one document's changes.
    fn watch(
        &mut self,
        extension: &str,
        id: u64,
        uri: Option<&str>,
        enabled: bool,
    ) -> Result<Value, String>;
    /// Apply revision-checked edits. `reply` receives the new snapshot, or
    /// `Value::Null` when the document is not open, the revision is stale or
    /// the edit is otherwise rejected. The reply may run after this returns.
    fn apply_edits(&mut self, uri: &str, revision: &str, edits: Vec<Edit>, reply: Reply);
    /// Save an open document over its current target, or through the host's
    /// Save As flow. `reply` receives the saved snapshot or `Value::Null` when
    /// the save is rejected, cancelled or fails. The reply is deferred.
    fn save(&mut self, uri: &str, save_as: bool, reply: Reply);
}

/// Handle document requests that have no window, tab or dialog side effects.
/// Returns `None` for requests that stay with the desktop host (open/show,
/// window chrome, file-manager operations, and so on). Edits and saves are
/// called directly because their replies are deferred until the editor settles.
pub fn dispatch(service: &mut dyn Service, request: &Request) -> Option<Result<Value, String>> {
    match request {
        Request::Snapshot { uri } => Some(service.snapshot(uri.as_deref())),
        Request::SetSelection { uri, range } => Some(service.set_selection(uri, *range)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::Position;
    use serde_json::json;

    #[derive(Default)]
    struct Fake {
        calls: Vec<&'static str>,
    }
    impl Service for Fake {
        fn snapshot(&mut self, uri: Option<&str>) -> Result<Value, String> {
            self.calls.push("snapshot");
            Ok(json!(uri))
        }
        fn set_selection(&mut self, uri: &str, range: Range) -> Result<Value, String> {
            self.calls.push("setSelection");
            Ok(json!({"uri":uri,"start":range.start.line,"end":range.end.line}))
        }
        fn watch(
            &mut self,
            extension: &str,
            id: u64,
            uri: Option<&str>,
            enabled: bool,
        ) -> Result<Value, String> {
            self.calls.push("watch");
            Ok(json!({"extension":extension,"id":id,"uri":uri,"enabled":enabled}))
        }
        fn apply_edits(&mut self, uri: &str, revision: &str, edits: Vec<Edit>, reply: Reply) {
            self.calls.push("edit");
            reply(json!({"uri":uri,"revision":revision,"edits":edits.len()}))
        }
        fn save(&mut self, uri: &str, save_as: bool, reply: Reply) {
            self.calls.push("save");
            reply(json!({"uri":uri,"saveAs":save_as}))
        }
    }

    #[test]
    fn dispatch_routes_only_pure_document_operations() {
        let mut service = Fake::default();
        let snapshot = dispatch(&mut service, &Request::Snapshot { uri: None })
            .unwrap()
            .unwrap();
        assert_eq!(snapshot, Value::Null);
        let selection = dispatch(
            &mut service,
            &Request::SetSelection {
                uri: "file:///test".into(),
                range: Range::new(Position::new(1, 0), Position::new(2, 3)),
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(selection["uri"], "file:///test");
        assert_eq!(selection["start"], 1);
        assert_eq!(selection["end"], 2);
        assert_eq!(service.calls, ["snapshot", "setSelection"]);

        // Window, file-manager and subscription verbs stay with the host skin.
        assert!(
            dispatch(
                &mut service,
                &Request::Watch {
                    id: 7,
                    uri: None,
                    enabled: true
                }
            )
            .is_none()
        );
        assert!(
            dispatch(
                &mut service,
                &Request::Dirty {
                    include_untitled: false
                }
            )
            .is_none()
        );
        assert!(
            dispatch(
                &mut service,
                &Request::Save {
                    uri: "file:///test".into(),
                    save_as: false
                }
            )
            .is_none()
        );
        assert_eq!(service.calls, ["snapshot", "setSelection"]);
    }

    #[test]
    fn edits_reply_through_the_service_callback() {
        let mut service = Fake::default();
        let value = std::sync::Arc::new(std::sync::Mutex::new(None));
        let sink = value.clone();
        service.apply_edits(
            "file:///test",
            "1:0",
            Vec::new(),
            Box::new(move |reply| *sink.lock().unwrap() = Some(reply)),
        );
        let value = value.lock().unwrap();
        assert_eq!(value.as_ref().unwrap()["revision"], "1:0");
        assert_eq!(service.calls, ["edit"]);
    }

    #[test]
    fn saves_reply_through_the_service_callback() {
        let mut service = Fake::default();
        let value = std::sync::Arc::new(std::sync::Mutex::new(None));
        let sink = value.clone();
        service.save(
            "file:///test",
            true,
            Box::new(move |reply| *sink.lock().unwrap() = Some(reply)),
        );
        let value = value.lock().unwrap();
        assert_eq!(value.as_ref().unwrap()["saveAs"], true);
        assert_eq!(service.calls, ["save"]);
    }
}
