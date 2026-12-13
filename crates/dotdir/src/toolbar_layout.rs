//! Serializable toolbar layout and action definitions. Extension IDs remain opaque.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Display {
    #[default]
    Icons,
    IconsAndText,
    LabelsBelow,
    Text,
    Hidden,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub(crate) struct Settings {
    pub(crate) display: Display,
    /// Ordered command IDs. "|" separates groups, "*" adds flexible space and "@panel" inserts the contextual group.
    pub(crate) layouts: BTreeMap<String, Vec<String>>,
}
pub(crate) const GLOBAL: &str = "Everywhere";
fn defaults(scope: &str) -> Vec<String> {
    let layout = match scope {
        GLOBAL => {
            "navigate-back navigate-forward | @panel * find-in-files palette extensions terminal settings"
        }
        "Files" => {
            "parent | new-file view edit | copy move rename mkdir trash | create-archive refresh"
        }
        "Archive" | "Remote" => {
            "parent | new-file view edit | copy move rename mkdir trash | refresh"
        }
        "Virtual" => "view refresh trash",
        "Processes" => "view refresh trash",
        "Temporary" => "view edit | copy move trash",
        "FileReferences" => "view edit | copy move",
        "Editor" => {
            "save undo redo | editor-find toggle-line-wrap | format-document code-actions definition references rename-symbol"
        }
        "Viewer" => "editor-find toggle-line-wrap toggle-line-numbers presentation",
        "Bytes" => "presentation",
        "Hex editor" => "save",
        "Images" => {
            "imageViewer.navigatePrev imageViewer.navigateNext | zoom-out zoom-fit zoom-actual zoom-in | presentation media-refresh"
        }
        "Video" => {
            "imageViewer.navigatePrev media-play-pause imageViewer.navigateNext | presentation media-refresh"
        }
        "Source Control" => "git-refresh git-stage-all git-commit | git-repository git-history",
        "Terminal" => "terminal-new terminal-clear panels",
        _ => "close-tab",
    };
    layout.split_whitespace().map(str::to_owned).collect()
}
impl Settings {
    pub fn visible(&self) -> bool {
        self.display != Display::Hidden
    }
    pub(crate) fn layout(&self, scope: &str) -> Vec<String> {
        self.layouts
            .get(scope)
            .cloned()
            .unwrap_or_else(|| defaults(scope))
    }
    pub(crate) fn actions(&self, scope: &str) -> Vec<String> {
        let mut all = self.layout(GLOBAL);
        let index = all
            .iter()
            .position(|id| id == "@panel")
            .unwrap_or(all.len());
        all.retain(|id| id != "@panel");
        let panel: Vec<_> = self
            .layout(scope)
            .into_iter()
            .filter(|id| matches!(id.as_str(), "|" | "*") || !all.contains(id))
            .collect();
        all.splice(index..index, panel);
        let mut seen = std::collections::HashSet::new();
        all.retain(|id| matches!(id.as_str(), "|" | "*") || seen.insert(id.clone()));
        all
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Command,
    EditorFind,
    ZoomActual,
    CodeActions,
    TerminalClear,
    Undo,
    Redo,
    TerminalNew,
    Presentation,
    AsMedia,
    AsText,
    AsHex,
    AsDump,
    AsAuto,
    ZoomIn,
    ZoomOut,
    ZoomFit,
    GitStageAll,
    GitRefresh,
    GitRepository,
    GitHistory,
    GitCommit,
    Separator,
    Space,
    Panel,
}
impl Action {
    pub(crate) fn resolve(id: &str) -> Self {
        EXTRA
            .iter()
            .find(|row| row.0 == id)
            .map_or(Self::Command, |row| row.2)
    }
}
pub(crate) const EXTRA: &[(&str, &str, Action)] = &[
    ("editor-find", "Find in Document", Action::EditorFind),
    ("zoom-actual", "Actual Size", Action::ZoomActual),
    ("code-actions", "Code Actions", Action::CodeActions),
    ("terminal-clear", "Clear Screen", Action::TerminalClear),
    ("undo", "Undo", Action::Undo),
    ("redo", "Redo", Action::Redo),
    ("terminal-new", "New Terminal", Action::TerminalNew),
    ("presentation", "Presentation", Action::Presentation),
    ("as-media", "Media", Action::AsMedia),
    ("as-text", "Text", Action::AsText),
    ("as-hex", "Hex", Action::AsHex),
    ("as-dump", "Dump", Action::AsDump),
    ("as-auto", "Automatic", Action::AsAuto),
    ("zoom-in", "Zoom In", Action::ZoomIn),
    ("zoom-out", "Zoom Out", Action::ZoomOut),
    ("zoom-fit", "Fit", Action::ZoomFit),
    (
        "git-stage-all",
        "Stage All Saved Changes",
        Action::GitStageAll,
    ),
    ("git-refresh", "Refresh", Action::GitRefresh),
    ("git-repository", "Repository…", Action::GitRepository),
    ("git-history", "History", Action::GitHistory),
    ("git-commit", "Commit Staged", Action::GitCommit),
    ("|", "Separator", Action::Separator),
    ("*", "Flexible Space", Action::Space),
    ("@panel", "Panel Actions", Action::Panel),
];
pub(crate) fn alternatives(id: &str) -> &'static [&'static str] {
    match id {
        "new-file" => &["new-file", "mkdir", "create-archive"],
        "view" => &["view", "quick-view", "view-hex", "view-dump"],
        "edit" => &["edit", "quick-edit", "edit-hex"],
        "copy" => &["copy", "copy-cursor", "copy-path"],
        "move" => &["move", "rename-move"],
        "trash" => &["trash", "delete-permanently"],
        "presentation" => &["as-auto", "as-media", "as-text", "as-hex", "as-dump"],
        _ => &[],
    }
}
pub(crate) fn compact_label(id: &str, title: &str) -> String {
    match id {
        "git-stage-all" => "Stage All",
        "editor-find" => "Find",
        "navigate-back" => "Back",
        "navigate-forward" => "Forward",
        "parent" => "Up",
        "new-file" => "New",
        "mkdir" => "Folder",
        "rename" => "Rename",
        "view" => "View",
        "edit" => "Edit",
        "copy" if title == "Extract Archive" => "Extract",
        "copy" => "Copy",
        "move" => "Move",
        "trash" if title == "Remove references" => "Remove",
        "trash" if title.contains("Terminate") => "Terminate",
        "trash" if title.starts_with("Delete") => "Delete",
        "trash" => "Trash",
        "create-archive" => "Archive",
        "find-in-files" => "Search",
        "palette" => "Commands",
        "settings" => "Settings",
        "terminal" => "Terminal",
        "extensions" => "Extensions",
        "format-document" => "Format",
        "toggle-line-wrap" => "Wrap",
        "toggle-line-numbers" => "Lines",
        "imageViewer.navigatePrev" => "Previous",
        "imageViewer.navigateNext" => "Next",
        "media-refresh" => "Refresh",
        "media-play-pause" => "Play / Pause",
        "definition" => "Definition",
        "references" => "References",
        "save" => "Save",
        _ => title,
    }
    .into()
}
pub(crate) struct Draft {
    pub(crate) settings: Settings,
    pub(crate) scope: &'static str,
    pub(crate) global: bool,
}
impl Draft {
    pub(crate) fn target(&self) -> &'static str {
        if self.global { GLOBAL } else { self.scope }
    }
    pub(crate) fn insert(&mut self, drag: &Drag, mut index: usize) {
        let scope = self.target();
        let mut list = self.settings.layout(scope);
        if let Some(from) = drag.from {
            if list.get(from) != Some(&drag.id) {
                return;
            }
            list.remove(from);
            if from < index {
                index -= 1
            }
        } else if !matches!(drag.id.as_str(), "|" | "*") && list.contains(&drag.id) {
            return;
        }
        list.insert(index.min(list.len()), drag.id.clone());
        self.settings.layouts.insert(scope.into(), list);
    }
    pub(crate) fn remove(&mut self, index: usize) {
        let scope = self.target();
        let mut list = self.settings.layout(scope);
        if index < list.len() && list[index] != "@panel" {
            list.remove(index);
            self.settings.layouts.insert(scope.into(), list);
        }
    }
}
#[derive(Clone)]
pub(crate) struct Drag {
    pub(crate) id: String,
    pub(crate) from: Option<usize>,
    pub(crate) label: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn customization_preserves_panel_slot_and_round_trips() {
        let mut d = Draft {
            settings: Settings::default(),
            scope: "Files",
            global: true,
        };
        let slot = defaults(GLOBAL).iter().position(|s| s == "@panel").unwrap();
        d.remove(slot);
        assert_eq!(d.settings.layout(GLOBAL)[slot], "@panel");
        let drag = |id: &str, from| Drag {
            id: id.into(),
            label: id.into(),
            from,
        };
        d.insert(&drag("copy", None), 0);
        d.global = false;
        d.insert(&drag("parent", Some(0)), usize::MAX);
        d.insert(&drag("ext.custom", None), 0);
        d.insert(&drag("ext.custom", None), 0);
        d.settings.display = Display::Hidden;

        let saved: Settings =
            serde_json::from_value(serde_json::to_value(&d.settings).unwrap()).unwrap();
        assert!(!saved.visible());
        let files = saved.actions("Files");
        assert_eq!(files[0], "copy");
        assert_eq!(files.iter().filter(|s| *s == "copy").count(), 1);
        assert_eq!(files.iter().filter(|s| *s == "ext.custom").count(), 1);
        assert_eq!(saved.layout("Files").last().unwrap(), "parent");
        assert!(!saved.actions("Editor").contains(&"ext.custom".into()));
    }
}
