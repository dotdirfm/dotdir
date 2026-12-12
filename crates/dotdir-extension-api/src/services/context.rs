//! UI-independent context-key operations shared by extension transports.
use crate::services::Request;
use serde_json::{Value, json};

/// Facts about the desktop, independent of trust, user settings or installed tools.
/// This is a fixed host policy, not an extension-controlled context value.
#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Environment {
    pub is_agent_managed: bool,
    pub is_telemetry_enabled: bool,
}

pub const ENVIRONMENT: Environment = Environment {
    is_agent_managed: false,
    is_telemetry_enabled: false,
};

pub trait Service {
    /// Current `when`-clause context keys.
    fn keys(&mut self) -> Value;
    /// Evaluate a `when` clause against the current context keys.
    fn evaluate(&mut self, when: &str) -> bool;
}

/// Handle context-key requests. Returns `None` for other verbs.
pub fn dispatch(service: &mut dyn Service, request: &Request) -> Option<Value> {
    match request {
        Request::ContextKeys => Some(service.keys()),
        Request::EvaluateWhen { when } => Some(json!(service.evaluate(when))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        calls: Vec<&'static str>,
    }
    impl Service for Fake {
        fn keys(&mut self) -> Value {
            self.calls.push("keys");
            json!({"editorLangId": "rust", "isMac": true})
        }
        fn evaluate(&mut self, when: &str) -> bool {
            self.calls.push("evaluate");
            when == "editorLangId == rust"
        }
    }

    #[test]
    fn dispatch_routes_only_context_operations() {
        let mut service = Fake::default();
        let keys = dispatch(&mut service, &Request::ContextKeys).unwrap();
        assert_eq!(keys["editorLangId"], "rust");
        let result = dispatch(
            &mut service,
            &Request::EvaluateWhen {
                when: "editorLangId == rust".into(),
            },
        )
        .unwrap();
        assert_eq!(result, Value::Bool(true));
        assert!(
            dispatch(
                &mut service,
                &Request::Dirty {
                    include_untitled: false
                }
            )
            .is_none()
        );
        assert_eq!(service.calls, ["keys", "evaluate"]);
    }
}
