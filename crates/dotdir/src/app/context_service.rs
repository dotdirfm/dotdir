//! Desktop adapter for the neutral context-key service.
use super::*;
use dotdir_extension_api::services::context::Service;
use serde_json::Value;

pub(super) struct ContextKeys<'a, 'b, 'c> {
    app: &'a DotDir,
    window: &'b Window,
    cx: &'c App,
}

impl<'a, 'b, 'c> ContextKeys<'a, 'b, 'c> {
    pub(super) fn new(app: &'a DotDir, window: &'b Window, cx: &'c App) -> Self {
        Self { app, window, cx }
    }

    fn values(&self) -> serde_json::Map<String, Value> {
        self.app.vscode_context(self.window, self.cx)
    }
}

impl Service for ContextKeys<'_, '_, '_> {
    fn keys(&mut self) -> Value {
        Value::Object(self.values())
    }

    fn evaluate(&mut self, when: &str) -> bool {
        let values = self.values();
        crate::vscode_when::Rule::parse(Some(when)).test(&values)
    }
}
