//! UI-independent document operations shared by extension transports.
//! Implementations keep the live buffer, revision checks and undo guarantees
//! desktop-side; this module only defines the seam and the shared dispatch.
use crate::services::Request;
use lsp_types::Range;
use serde_json::Value;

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
}

/// Handle document requests that have no window, tab or dialog side effects.
/// Returns `None` for requests that stay with the desktop host (open/show/save,
/// window chrome, file-manager operations, and so on). Edits also stay with
/// the transport because their response is deferred until the editor settles
/// its dirty state.
pub fn dispatch(service: &mut dyn Service, request: &Request) -> Option<Result<Value, String>> {
    match request {
        Request::Snapshot { uri } => Some(service.snapshot(uri.as_deref())),
        Request::SetSelection { uri, range } => Some(service.set_selection(uri, range.clone())),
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
        assert_eq!(service.calls, ["snapshot", "setSelection"]);
    }
}
