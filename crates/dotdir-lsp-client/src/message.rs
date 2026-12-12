//! JSON-RPC envelopes used by LSP.
//!
//! Parameterless methods omit `params` entirely; some servers reject an
//! explicit `null`. Responses with a null ID are notifications and must not be
//! written back.

use anyhow::Result;
use lsp_types::{notification::Notification, request::Request};
use serde_json::{Value, json};

pub fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

/// Build a request from an `lsp-types` request definition.
pub fn typed_request<R: Request>(id: u64, params: &R::Params) -> Result<Value> {
    Ok(request(id, R::METHOD, serde_json::to_value(params)?))
}

/// Build a notification from an `lsp-types` notification definition.
pub fn typed_notification<N: Notification>(params: &N::Params) -> Result<Value> {
    Ok(notification(N::METHOD, serde_json::to_value(params)?))
}

/// Build a response to an `lsp-types` request definition.
pub fn typed_response<R: Request>(id: &Value, result: &R::Result) -> Result<Option<Value>> {
    Ok(response(id, serde_json::to_value(result)?))
}

pub fn request_without_params(id: u64, method: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method})
}

pub fn notification(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "method": method, "params": params})
}

pub fn notification_without_params(method: &str) -> Value {
    json!({"jsonrpc": "2.0", "method": method})
}

/// A response to a server request. Returns `None` when the message was a
/// notification and has no ID to answer.
pub fn response(id: &Value, result: Value) -> Option<Value> {
    (!id.is_null()).then(|| json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// An error response to a server request, with the same null-ID rule.
pub fn error_response(id: &Value, code: i64, message: impl Into<String>) -> Option<Value> {
    (!id.is_null()).then(|| {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": code, "message": message.into()},
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_requests_and_notifications_with_or_without_params() {
        assert_eq!(
            request(7, "textDocument/hover", json!({"line": 0})),
            json!({
                "jsonrpc": "2.0", "id": 7, "method": "textDocument/hover",
                "params": {"line": 0}
            })
        );
        assert_eq!(
            request_without_params(3, "shutdown"),
            json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"})
        );
        assert_eq!(
            notification("textDocument/didOpen", json!({"uri": "file:///a"})),
            json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": {"uri": "file:///a"}
            })
        );
        assert_eq!(
            notification_without_params("exit"),
            json!({"jsonrpc": "2.0", "method": "exit"})
        );
    }

    #[test]
    fn responses_skip_notifications() {
        assert_eq!(
            response(&json!(9), json!(null)),
            Some(json!({"jsonrpc": "2.0", "id": 9, "result": null}))
        );
        assert_eq!(
            response(&json!("request-id"), json!({"ok": true})),
            Some(json!({
                "jsonrpc": "2.0", "id": "request-id", "result": {"ok": true}
            }))
        );
        assert_eq!(response(&Value::Null, json!(null)), None);
        assert_eq!(
            error_response(&json!(4), -32601, "Unknown method"),
            Some(json!({
                "jsonrpc": "2.0", "id": 4,
                "error": {"code": -32601, "message": "Unknown method"}
            }))
        );
        assert_eq!(error_response(&Value::Null, -32601, "ignored"), None);
    }
    #[test]
    fn typed_builders_use_lsp_type_methods() {
        enum Echo {}
        impl lsp_types::request::Request for Echo {
            type Params = Value;
            type Result = Value;
            const METHOD: &'static str = "test/echo";
        }
        enum Notice {}
        impl lsp_types::notification::Notification for Notice {
            type Params = Value;
            const METHOD: &'static str = "test/notice";
        }

        assert_eq!(
            typed_request::<Echo>(1, &json!({"x": 1})).unwrap(),
            request(1, "test/echo", json!({"x": 1}))
        );
        assert_eq!(
            typed_notification::<Notice>(&json!({"x": 1})).unwrap(),
            notification("test/notice", json!({"x": 1}))
        );
        assert_eq!(
            typed_response::<Echo>(&json!(2), &json!({"ok": true})).unwrap(),
            response(&json!(2), json!({"ok": true}))
        );
    }
}
