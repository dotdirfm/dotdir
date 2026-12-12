//! Path completion and persistent history for destination inputs.
use crate::{
    archive::{Location, SavedLocation},
    archive_formats::ARCHIVE_FORMATS,
    filesystems::{Filesystems, ProviderPath},
    model::{SortOrder, read_location},
};
use anyhow::{Context, Result};
use gpui_kit::{ScrollHandle, Task};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PathMode {
    Directory,
    File,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct HistoryEntry {
    key: String,
    #[cfg_attr(windows, serde(deserialize_with = "read_history_path"))]
    pub value: String,
    archive_root: Option<SavedLocation>,
    #[serde(default)]
    folder: Option<bool>,
}

// Older profiles stored the raw canonical path. Normalize the local part on
// load so filtering, deduplication and Shift+Delete use the same spelling.
#[cfg(windows)]
fn read_history_path<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    let value = String::deserialize(deserializer)?;
    if value.contains("://") {
        return Ok(value);
    }
    let (outer, suffix) = value.split_at(value.find("!/").unwrap_or(value.len()));
    Ok(format!(
        "{}{suffix}",
        crate::archive::windows_display_path(outer)
    ))
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct PathHistory(Vec<HistoryEntry>);

impl HistoryEntry {
    pub fn folder(&self) -> bool {
        self.folder.unwrap_or(self.key != "transfer/rename")
    }

    fn visible_in(&self, key: &str) -> bool {
        self.key == key
            || key
                .strip_prefix(&self.key)
                .is_some_and(|s| s.starts_with('/'))
    }
}

impl PathHistory {
    pub fn entries(&self, key: &str) -> Vec<HistoryEntry> {
        let mut seen = std::collections::HashSet::new();
        self.0
            .iter()
            .filter(|item| item.visible_in(key) && seen.insert(&item.value))
            .cloned()
            .collect()
    }

    pub fn record(&mut self, key: &str, path: &Location, folder: bool) {
        let value = path.input_path();
        let mut kept = 0;
        self.0.retain(|e| {
            if e.key != key {
                return true;
            }
            if e.value == value {
                return false;
            }
            kept += 1;
            kept < 40
        });
        self.0.insert(
            0,
            HistoryEntry {
                key: key.into(),
                value,
                folder: Some(folder),
                archive_root: path.archive_root().as_ref().map(Into::into),
            },
        );
    }

    pub fn remove(&mut self, key: &str, value: &str) {
        self.0.retain(|e| e.value != value || !e.visible_in(key));
    }
}

#[derive(Clone)]
pub(crate) struct PathSuggestion {
    pub label: String,
    pub value: String,
    pub folder: bool,
}

pub(crate) struct PathInput {
    pub mode: PathMode,
    pub history_key: &'static str,
    base: Location,
    archives: Vec<Location>,
    pub open: bool,
    pub history: Vec<HistoryEntry>,
    pub paths: Vec<PathSuggestion>,
    pub listing: Option<(Location, bool, Vec<PathSuggestion>)>,
    pub cursor: Option<usize>,
    pub scroll: ScrollHandle,
    pub lookup: Option<Task<()>>,
    pub select_when_ready: bool,
    pub query_value: String,
}

impl PathInput {
    pub fn new(
        mode: PathMode,
        history_key: &'static str,
        base: Location,
        initial: Option<&Location>,
        history: &[HistoryEntry],
    ) -> Self {
        let mut archives: Vec<_> = initial
            .into_iter()
            .chain([&base])
            .filter_map(Location::archive_root)
            .collect();
        for entry in history {
            if let Some(root) = entry
                .archive_root
                .clone()
                .and_then(|r| r.restore(&ARCHIVE_FORMATS))
                && !archives.contains(&root)
            {
                archives.push(root);
            }
        }
        archives.sort_by_key(|r| std::cmp::Reverse(r.input_path().len()));
        Self {
            mode,
            history_key,
            base,
            archives,
            open: false,
            history: vec![],
            paths: vec![],
            listing: None,
            cursor: None,
            scroll: Default::default(),
            lookup: None,
            select_when_ready: false,
            query_value: String::new(),
        }
    }

    pub fn visible(&self) -> bool {
        self.open && self.value(0).is_some()
    }

    pub fn close(&mut self) {
        self.open = false;
        self.cursor = None;
        self.lookup = None;
        self.select_when_ready = false;
    }

    pub fn resolve(&self, input: &str) -> Result<Location> {
        for archive in &self.archives {
            if let Some(member) = input.strip_prefix(&archive.input_path()) {
                return resolve_relative(archive, member);
            }
        }
        if Path::new(input).is_absolute() {
            #[cfg(windows)]
            return Ok(Location::Local(
                crate::archive::windows_display_path(input).into(),
            ));
            #[cfg(not(windows))]
            return Ok(Path::new(input).into());
        }
        if let Some(path) = ProviderPath::parse(input)? {
            return Ok(Location::Provider(path));
        }
        if input == "~" || input.starts_with("~/") {
            let home = dirs::home_dir().context("Home folder unavailable")?;
            return Ok(home.join(input.strip_prefix("~/").unwrap_or("")).into());
        }
        resolve_relative(&self.base, input)
    }

    pub fn query(&self, input: &str, browse: bool) -> Result<(Location, String)> {
        if browse && self.mode == PathMode::Directory {
            return Ok((self.resolve(input)?, String::new()));
        }
        let split = input.rfind(std::path::is_separator).map_or(0, |i| i + 1);
        let (parent, prefix) = input.split_at(split);
        let location = self.resolve(parent)?;
        let prefix = if browse {
            String::new()
        } else if matches!(location, Location::Provider(_)) {
            percent_encoding::percent_decode_str(prefix)
                .decode_utf8_lossy()
                .into_owned()
        } else {
            prefix.into()
        };
        Ok((location, prefix))
    }

    pub fn value(&self, index: usize) -> Option<&str> {
        if index < self.history.len() {
            return Some(&self.history[index].value);
        }
        self.paths
            .get(index - self.history.len())
            .map(|entry| entry.value.as_str())
    }
}

pub(crate) fn resolve_relative(base: &Location, input: &str) -> Result<Location> {
    if input.is_empty() {
        return Ok(base.clone());
    }
    match base {
        Location::Local(p) => {
            #[cfg(windows)]
            let input = crate::archive::windows_display_path(input);
            Ok(p.join(input).into())
        }
        Location::Provider(p) => Ok(Location::Provider(p.resolve(input)?)),
        Location::Archive { archive, member } => {
            let mut member = member.clone();
            for component in Path::new(input).components() {
                match component {
                    Component::CurDir => {}
                    Component::ParentDir => {
                        member.pop();
                    }
                    Component::Normal(name)
                        if name.to_str().is_some_and(crate::archive::valid_component) =>
                    {
                        member.push(name)
                    }
                    _ => anyhow::bail!("Invalid archive member path"),
                }
            }
            Ok(archive.location(member))
        }
    }
}

pub(crate) fn list_paths(
    directory: &Location,
    mode: PathMode,
    fs: &Filesystems,
    hidden: bool,
) -> Result<Vec<PathSuggestion>> {
    Ok(read_location(directory, fs, hidden, SortOrder::Name)?
        .into_iter()
        .filter(|e| !e.parent && (mode == PathMode::File || e.directory))
        .filter(|e| {
            e.path
                .file_name()
                .is_some_and(|name| name.to_str().is_some())
        })
        .map(|e| {
            let mut label = e.name;
            if e.directory {
                label.push(if e.path.local().is_some() {
                    std::path::MAIN_SEPARATOR
                } else {
                    '/'
                });
            }
            PathSuggestion {
                value: e.path.input_path(),
                label,
                folder: e.directory,
            }
        })
        .collect())
}

fn matching_paths(entries: &[PathSuggestion], prefix: &str) -> Vec<PathSuggestion> {
    let lower = prefix.to_lowercase();
    entries
        .iter()
        .filter(|entry| entry.label.to_lowercase().starts_with(&lower))
        .take(200)
        .cloned()
        .collect()
}

impl PathInput {
    pub fn filter_listing(&mut self, prefix: &str) {
        self.paths = self
            .listing
            .as_ref()
            .map(|(_, _, entries)| matching_paths(entries, prefix))
            .unwrap_or_default();
    }
}

/// Expand environment references once, after splitting a list into literal paths.
pub(crate) fn expand_variables(input: &str) -> std::borrow::Cow<'_, str> {
    static VARIABLE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(if cfg!(windows) {
            r"\$\{([A-Za-z_][A-Za-z0-9_]*)\}|\$([A-Za-z_][A-Za-z0-9_]*)|%([A-Za-z_][A-Za-z0-9_]*)%"
        } else {
            r"\$\{([A-Za-z_][A-Za-z0-9_]*)\}|\$([A-Za-z_][A-Za-z0-9_]*)"
        })
        .unwrap()
    });
    VARIABLE.replace_all(input, |caps: &regex::Captures<'_>| {
        let name = caps.iter().skip(1).flatten().next().unwrap().as_str();
        std::env::var(name).unwrap_or_else(|_| caps[0].to_owned())
    })
}

/// Split off the last destination without splitting quoted separators.
pub(crate) fn last_destination(input: &str, multiple: bool) -> (&str, String) {
    if !multiple {
        return ("", input.to_owned());
    }
    let mut quoted = false;
    let mut start = 0;
    for (i, c) in input.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' | ',' if !quoted => start = i + 1,
            _ => {}
        }
    }
    let rest = input[start..].trim_start();
    (
        &input[..input.len() - rest.len()],
        rest.trim_matches('"').replace("\"\"", "\""),
    )
}

#[cfg(test)]
mod tests {
    use super::{
        PathHistory, PathMode, last_destination, list_paths, matching_paths, resolve_relative,
    };
    use crate::{archive::Location, filesystems::Filesystems};
    #[test]
    fn windows_paths_in_editable_fields() {
        use crate::archive::windows_display_path;
        for (input, expected) in [
            (r"\\?\C:\Users\mike\Downloads", r"C:\Users\mike\Downloads"),
            (r"\\\\?\C:\Users\mike\Downloads", r"C:\Users\mike\Downloads"),
            (
                r"\\\\?\UNC\server\share\Downloads",
                r"\\server\share\Downloads",
            ),
            (
                r"\\?\C:\Progs\Far\Addons/\Colors",
                r"C:\Progs\Far\Addons\Colors",
            ),
            (
                r"\\?\UNC\server\share\Addons/\Colors",
                r"\\server\share\Addons\Colors",
            ),
            (r"//server/share//Colors/", r"\\server\share\Colors\"),
            (r"\\?\C:\", r"C:\"),
            (r"C:relative/child", r"C:relative\child"),
            (r"\\?\Volume{abc}\", r"\\?\Volume{abc}\"),
            (r"\\?\C:\trailing.", r"\\?\C:\trailing."),
        ] {
            assert_eq!(windows_display_path(input), expected);
        }
    }

    #[cfg(windows)]
    #[test]
    fn drilling_into_a_completed_windows_folder_and_loading_legacy_history() {
        use super::PathInput;
        use std::path::Path;
        for (canonical, visible) in [
            (r"\\?\C:\Progs\Far\Addons", r"C:\Progs\Far\Addons"),
            (r"\\?\UNC\server\share\Addons", r"\\server\share\Addons"),
        ] {
            let base = Location::from(Path::new(canonical));
            let field = PathInput::new(PathMode::Directory, "transfer", base.clone(), None, &[]);
            let (folder, prefix) = field
                .query(&format!("{}/Co", base.input_path()), false)
                .unwrap();
            assert_eq!(prefix, "Co");
            assert_eq!(
                resolve_relative(&folder, "Colors").unwrap().input_path(),
                format!(r"{visible}\Colors")
            );
            let json =
                serde_json::json!([{"key":"transfer","value":canonical,"archive_root":null}]);
            let mut history: PathHistory = serde_json::from_value(json).unwrap();
            assert_eq!(history.entries("transfer")[0].value, visible);
            history.remove("transfer", visible);
            assert!(history.entries("transfer").is_empty());
        }
    }

    #[test]
    fn history_merges_ancestors_in_recency_order_and_removes_visible_duplicates() {
        let mut h = PathHistory::default();
        for (key, value) in [
            ("transfer", "shared"),
            ("transfer/rename", "new"),
            ("transfer/rename", "shared"),
            ("transfer/x", "other"),
            ("trans", "unrelated"),
        ] {
            h.record(key, &Location::from(std::path::Path::new(value)), true);
        }
        let values = |h: &PathHistory, key| {
            h.entries(key)
                .into_iter()
                .map(|e| e.value)
                .collect::<Vec<_>>()
        };
        assert_eq!(values(&h, "transfer/rename"), ["shared", "new"]);
        assert_eq!(values(&h, "transfer"), ["shared"]);
        h.remove("transfer/rename", "shared");
        assert_eq!(values(&h, "transfer/rename"), ["new"]);
        assert_eq!(values(&h, "transfer/x"), ["other"]);
        let restored: PathHistory =
            serde_json::from_slice(&serde_json::to_vec(&h).unwrap()).unwrap();
        assert_eq!(values(&restored, "transfer/rename"), ["new"]);
    }

    #[test]
    fn completes_files_and_directories_without_losing_quoted_destinations() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join("Demo")).unwrap();
        std::fs::write(temp.path().join("debug.txt"), "").unwrap();
        let base: Location = temp.path().into();
        let fs = Filesystems::new(Default::default());
        let dirs = matching_paths(
            &list_paths(&base, PathMode::Directory, &fs, false).unwrap(),
            "de",
        );
        assert_eq!(dirs.len(), 1);
        assert!(dirs[0].label == format!("Demo{}", std::path::MAIN_SEPARATOR) && dirs[0].folder);
        let both = matching_paths(
            &list_paths(&base, PathMode::File, &fs, false).unwrap(),
            "de",
        );
        assert_eq!(both.len(), 2);
        assert!(!both[1].folder);
        let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        if let Ok(value) = std::env::var(variable) {
            assert_eq!(
                super::expand_variables(&format!("${variable}/child")),
                format!("{value}/child")
            );
            assert_eq!(
                super::expand_variables(&format!("${{{variable}}}/child")),
                format!("{value}/child")
            );
        }

        assert_eq!(
            both[1].value,
            resolve_relative(&base, "debug.txt").unwrap().input_path()
        );
        assert_eq!(
            last_destination(r#""a;""b"; "c;d"#, true),
            (r#""a;""b"; "#, "c;d".to_owned())
        );
    }
}
