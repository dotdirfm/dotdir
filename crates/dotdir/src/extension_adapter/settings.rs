use super::*;
use std::collections::BTreeSet;

#[derive(schemars::JsonSchema, Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
#[schemars(rename = "VSCodeSettings", deny_unknown_fields)]
pub(crate) struct Settings {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub component_servers: BTreeMap<String, crate::native_package::component::tools::Approval>,
    pub node: Option<PathBuf>,
    pub updates: crate::updates::Preferences,
    pub node_mirror: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    pub enabled: Vec<String>,
    #[schemars(with = "BTreeMap<String, Value>")]
    pub configuration: Map<String, Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[schemars(with = "BTreeMap<PathBuf, BTreeMap<String, Value>>")]
    pub workspaces: BTreeMap<PathBuf, Map<String, Value>>,
    #[serde(skip)]
    pub project_layers: BTreeMap<PathBuf, Map<String, Value>>,
    #[serde(skip)]
    #[schemars(skip)]
    pub native_languages: BTreeSet<String>,
}

const SHOW_INLAYS: &str = "editor.inlayHints.enabled";

impl Settings {
    pub fn workspace_layer(&self, root: &Path) -> Option<std::borrow::Cow<'_, Map<String, Value>>> {
        use std::borrow::Cow;
        match (self.workspaces.get(root), self.project_layers.get(root)) {
            (Some(fallback), Some(file)) if !fallback.is_empty() => Some(Cow::Owned(
                crate::project_settings::layer(Some(fallback), file),
            )),
            (fallback, file) => file.or(fallback).map(Cow::Borrowed),
        }
    }

    pub fn initial_layer(&self, root: &Path) -> Map<String, Value> {
        match crate::project_settings::read(root) {
            Ok(values) => crate::project_settings::layer(self.workspaces.get(root), &values),
            Err(_) => self
                .workspace_layer(root)
                .map(|v| v.into_owned())
                .unwrap_or_default(),
        }
    }

    pub fn show_inlay_hints(&self) -> bool {
        match self.configuration.get(SHOW_INLAYS) {
            Some(Value::Bool(enabled)) => *enabled,
            Some(Value::String(mode)) => mode != "off",
            _ => true,
        }
    }

    pub fn set_show_inlay_hints(&mut self, enabled: bool) {
        self.configuration.insert(
            SHOW_INLAYS.into(),
            Value::from(if enabled { "on" } else { "off" }),
        );
    }

    pub fn requires_host_reload(&self, next: &Self) -> bool {
        if self == next {
            return false;
        }
        // DotDir handles these changes directly without restarting unrelated servers.
        let mut previous = self.clone();
        previous.updates.clone_from(&next.updates);
        previous.project_layers.clone_from(&next.project_layers);
        previous.native_languages.clone_from(&next.native_languages);
        // Both extension hosts receive user settings live. Restarting here would
        // interrupt the extension awaiting its own configuration update.
        previous.configuration.clone_from(&next.configuration);
        previous != *next
    }

    pub fn enabled(&self, id: &str) -> bool {
        self.enabled
            .iter()
            .any(|entry| entry.eq_ignore_ascii_case(id))
    }
}
