use super::*;
use crate::when::Rule;
use gpui_kit::component::native_menu::NativeMenu;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Menus {
    entries: BTreeMap<String, Vec<Entry>>,
    labels: BTreeMap<String, String>,
}
struct Entry {
    when: Rule,
    group: String,
    order: f64,
    command: Option<String>,
    submenu: Option<String>,
}
impl Menus {
    pub(crate) fn read(package: &Value, keys: &mut std::collections::BTreeSet<String>) -> Self {
        let mut result = Self::default();
        let contributions = &package["contributes"];
        for item in contributions["submenus"].as_array().into_iter().flatten() {
            if let (Some(id), Some(label)) = (item["id"].as_str(), item["label"].as_str()) {
                result.labels.insert(id.into(), label.into());
            }
        }
        for (name, items) in contributions["menus"].as_object().into_iter().flatten() {
            for item in items.as_array().into_iter().flatten() {
                let group = item["group"].as_str().unwrap_or_default();
                let (group, order) = group
                    .rsplit_once('@')
                    .and_then(|(g, n)| Some((g, n.parse().ok()?)))
                    .unwrap_or((group, 0.));
                let when = Rule::parse(item["when"].as_str());
                when.configuration_keys(keys);
                result.entries.entry(name.clone()).or_default().push(Entry {
                    when,
                    group: group.into(),
                    order,
                    command: item["command"].as_str().map(String::from),
                    submenu: item["submenu"].as_str().map(String::from),
                });
            }
        }
        result
    }
}

#[derive(Clone, Debug, PartialEq, serde::Deserialize, schemars::JsonSchema, Action)]
#[action(namespace=dotdir)]
pub(crate) struct ResourceCommand {
    pane: usize,
    target: Target,
    command: String,
}
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize, schemars::JsonSchema)]
enum Target {
    Editor(u64),
    Explorer(u64, u64, usize),
}

#[derive(Clone, Debug, PartialEq, serde::Deserialize, schemars::JsonSchema, Action)]
#[action(namespace=dotdir)]
pub(crate) struct FileCommand {
    pane: usize,
    listing: (u64, u64),
    index: usize,
    command: String,
}

struct Resource {
    path: PathBuf,
    selected: Vec<PathBuf>,
    folder: bool,
    editor: Option<u64>,
}
impl Resource {
    fn arguments(&self) -> Option<Value> {
        let uri = |p: &PathBuf| url::Url::from_file_path(p).ok().map(String::from);
        let selection = if self.editor.is_none() {
            Some(self.selected.iter().map(uri).collect::<Option<Vec<_>>>()?)
        } else {
            None
        };
        Some(json!({"$dotdirMenuUri":uri(&self.path)?,"selection":selection}))
    }
    fn context(&self, values: &mut Map<String, Value>) {
        let editor = self.editor.is_some();
        for (k, v) in [
            ("explorerResourceIsFolder", json!(self.folder)),
            ("listMultiSelection", json!(self.selected.len() > 1)),
            ("filesExplorerFocus", json!(!editor)),
            ("explorerViewletFocus", json!(!editor)),
            ("listFocus", json!(!editor)),
            ("editorTextFocus", json!(editor)),
            ("editorFocus", json!(editor)),
            ("textInputFocus", json!(editor)),
        ] {
            values.insert(k.into(), v);
        }
    }
}

struct Row<'a> {
    entry: &'a Entry,
    label: &'a str,
    kind: Kind<'a>,
}
enum Kind<'a> {
    Command(&'a str, bool),
    Children(Vec<Row<'a>>),
}
fn rows<'a>(
    menus: &[&'a Menus],
    commands: &BTreeMap<&str, (&'a str, &'a str, bool)>,
    values: &Map<String, Value>,
    name: &str,
    stack: &mut Vec<String>,
) -> Vec<Row<'a>> {
    if stack.len() >= 12 || stack.iter().any(|s| s == name) {
        return vec![];
    }
    stack.push(name.into());
    let mut result = vec![];
    for menu in menus {
        for entry in menu
            .entries
            .get(name)
            .into_iter()
            .flatten()
            .filter(|e| e.when.test(values))
        {
            if let Some(id) = &entry.command {
                if let Some(&(command, label, enabled)) = commands.get(id.as_str()) {
                    result.push(Row {
                        entry,
                        label,
                        kind: Kind::Command(command, enabled),
                    });
                }
            } else if let Some(id) = &entry.submenu
                && let Some(label) = menus.iter().find_map(|m| m.labels.get(id))
            {
                let children = rows(menus, commands, values, id, stack);
                if !children.is_empty() {
                    result.push(Row {
                        entry,
                        label,
                        kind: Kind::Children(children),
                    })
                }
            }
        }
    }
    stack.pop();
    let rank = |s: &str| match s {
        "navigation" => 0,
        "" => 2,
        _ => 1,
    };
    result.sort_by(|a, b| {
        rank(&a.entry.group)
            .cmp(&rank(&b.entry.group))
            .then(a.entry.group.cmp(&b.entry.group))
            .then(a.entry.order.total_cmp(&b.entry.order))
            .then(a.label.cmp(b.label))
    });
    result
}
fn append(mut menu: NativeMenu, items: Vec<Row>, pane: usize, target: Target) -> NativeMenu {
    let mut group = None;
    for row in items {
        if group != Some(&row.entry.group) && !menu.is_empty() {
            menu = menu.separator()
        }
        group = Some(&row.entry.group);
        menu = match row.kind {
            Kind::Children(children) => menu.submenu(
                row.label.to_owned(),
                append(NativeMenu::new(), children, pane, target),
            ),
            Kind::Command(id, enabled) => menu.menu_with_disabled(
                row.label.to_owned(),
                !enabled,
                Box::new(ResourceCommand {
                    pane,
                    target,
                    command: id.into(),
                }),
            ),
        };
    }
    menu
}

fn select_context_target(dir: &mut Directory, index: usize) {
    if !dir.marked.contains(&dir.entries[index].path) {
        dir.marked.clear();
    }
    dir.cursor = index;
}
impl DotDir {
    pub(super) fn comment_actions(
        &self,
        owner: &str,
        menu: &str,
        values: &Map<String, Value>,
    ) -> Vec<(String, String)> {
        self.contributed_actions(Some(owner), menu, values)
    }
    pub(super) fn timeline_actions(&self, values: &Map<String, Value>) -> Vec<(String, String)> {
        self.contributed_actions(None, "timeline/item/context", values)
    }
    fn contributed_actions(
        &self,
        owner: Option<&str>,
        menu: &str,
        values: &Map<String, Value>,
    ) -> Vec<(String, String)> {
        let mut result = vec![];
        for ext in self
            .vscode_extensions
            .iter()
            .filter(|e| owner.is_none_or(|id| id == e.id) && self.settings.vscode.enabled(&e.id))
        {
            for entry in ext.menus.entries.get(menu).into_iter().flatten() {
                if entry.when.test(values)
                    && let Some(id) = &entry.command
                    && let Some(cmd) = ext
                        .commands
                        .iter()
                        .find(|c| &c.command == id && c.enabled.test(values))
                {
                    result.push((cmd.title.clone(), id.clone()));
                }
            }
        }
        result
    }
    fn menu_resource(&self, pane: usize, target: Target) -> Option<Resource> {
        Self::resource_in(&self.panes, pane, target, |id| {
            self.documents.get(&id)?.path.local().map(Path::to_owned)
        })
    }
    fn resource_in(
        panes: &[Pane],
        pane: usize,
        target: Target,
        document: impl Fn(u64) -> Option<PathBuf>,
    ) -> Option<Resource> {
        let panel = panes.get(pane)?;
        match (&panel.tabs.get(panel.active)?.content, target) {
            (TabContent::Document(id), Target::Editor(expected)) if *id == expected => {
                Some(Resource {
                    path: document(*id)?,
                    selected: vec![],
                    folder: false,
                    editor: Some(*id),
                })
            }
            (TabContent::Directory(d), Target::Explorer(id, generation, index)) => {
                let dir = d
                    .columns
                    .iter()
                    .find(|c| c.id == id && c.generation == generation)?;
                let entry = dir.entries.get(index)?;
                if entry.parent {
                    return None;
                }
                let path = entry.path.local()?.to_owned();
                let selected = if dir.marked.contains(&entry.path) {
                    dir.entries
                        .iter()
                        .filter(|e| !e.parent && dir.marked.contains(&e.path))
                        .map(|e| e.path.local().map(Path::to_owned))
                        .collect::<Option<Vec<_>>>()?
                } else {
                    vec![path.clone()]
                };
                Some(Resource {
                    path,
                    selected,
                    folder: entry.directory,
                    editor: None,
                })
            }
            _ => None,
        }
    }
    pub(crate) fn editor_resources(
        &self,
        menu: NativeMenu,
        pane: usize,
        id: u64,
        window: &Window,
        cx: &App,
    ) -> NativeMenu {
        self.resource_menu(menu, pane, Target::Editor(id), window, cx)
    }
    pub(crate) fn focus_context_entry(
        &mut self,
        pane: usize,
        column: usize,
        listing: (u64, u64),
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(browser) = self.browser_mut(pane) else {
            return false;
        };
        let Some(dir) = browser.columns.get(column) else {
            return false;
        };
        if (dir.id, dir.generation) != listing || index >= dir.entries.len() {
            return false;
        }
        browser.select_column(column);
        let dir = browser.current_mut();
        if dir.entries[index].parent {
            dir.cursor = index;
        } else {
            select_context_target(dir, index);
        }
        self.file_press = None;
        self.update_column_preview(pane);
        self.reveal_column(pane, true);
        self.focus_pane(pane, window, cx);
        self.persist(cx);
        cx.notify();
        true
    }
    pub(crate) fn explorer_resources(
        &self,
        pane: usize,
        listing: (u64, u64),
        index: usize,
        window: &Window,
        cx: &App,
    ) -> NativeMenu {
        let target = Target::Explorer(listing.0, listing.1, index);
        let Some(dir) = self.directory(pane) else {
            return NativeMenu::new();
        };
        let Some(entry) = dir.focused() else {
            return NativeMenu::new();
        };
        let local = if entry.parent {
            dir.path.local()
        } else {
            entry.path.local()
        };
        let mut opening = vec![(
            "open",
            if entry.parent {
                tr_static!("resource-menus-explorer-resources-go-to-parent-folder")
            } else {
                tr_static!("resource-menus-explorer-resources-open")
            }
            .to_owned(),
        )];
        opening.extend(crate::system_open::menu_actions(
            entry.directory,
            entry.parent,
            local,
            cx,
        ));
        if !entry.directory {
            opening.extend([
                (
                    "view",
                    tr_static!("resource-menus-explorer-resources-view").to_owned(),
                ),
                (
                    "edit",
                    tr_static!("resource-menus-explorer-resources-edit").to_owned(),
                ),
            ]);
        }
        let mut menu = NativeMenu::new();
        for (command, label) in opening {
            menu = menu.menu_with_disabled(
                label,
                !self.command_available(command, window, cx),
                Box::new(FileCommand {
                    pane,
                    listing,
                    index,
                    command: command.into(),
                }),
            );
        }
        if entry.parent {
            return menu;
        }
        for group in [
            &[
                (
                    "copy-path",
                    tr_static!("resource-menus-explorer-resources-copy-path"),
                ),
                ("copy", tr_static!("resource-menus-explorer-resources-copy")),
                ("move", tr_static!("resource-menus-explorer-resources-move")),
                (
                    "rename",
                    tr_static!("resource-menus-explorer-resources-rename"),
                ),
            ][..],
            &[
                (
                    "mkdir",
                    tr_static!("resource-menus-explorer-resources-new-folder"),
                ),
                (
                    "trash",
                    tr_static!("resource-menus-explorer-resources-move-to-trash"),
                ),
            ],
        ] {
            if !menu.is_empty() {
                menu = menu.separator();
            }
            for &(id, label) in group {
                menu = menu.menu_with_disabled(
                    label.to_owned(),
                    !self.command_available(id, window, cx),
                    Box::new(FileCommand {
                        pane,
                        listing,
                        index,
                        command: id.into(),
                    }),
                );
            }
        }
        self.resource_menu(menu, pane, target, window, cx)
    }
    fn resource_context(&self, r: &Resource, window: &Window, cx: &App) -> Map<String, Value> {
        let doc = r.editor.and_then(|id| self.documents.get(&id));
        let mut values = self.document_context(doc, Some(&r.path), window, cx);
        r.context(&mut values);
        values
    }
    fn menu_document(&self, r: &Resource, extension: &extension_adapter::Extension) -> Option<u64> {
        if r.editor.is_some() || !extension.provides_language() {
            return r.editor;
        }
        self.documents
            .values()
            .filter_map(|d| {
                let root = d.services.extension(&extension.id)?.workspace_root();
                r.path.starts_with(root).then_some((
                    d.path.local() == Some(r.path.as_path()),
                    root.components().count(),
                    d.id,
                ))
            })
            .max()
            .map(|(_, _, id)| id)
    }
    fn resource_menu(
        &self,
        menu: NativeMenu,
        pane: usize,
        target: Target,
        window: &Window,
        cx: &App,
    ) -> NativeMenu {
        let Some(r) = self.menu_resource(pane, target) else {
            return menu;
        };
        let values = self.resource_context(&r, window, cx);
        let mut menus = vec![];
        let mut commands = BTreeMap::new();
        for ext in self
            .vscode_extensions
            .iter()
            .filter(|e| self.settings.vscode.enabled(&e.id))
        {
            menus.push(&ext.menus);
            let doc = self
                .menu_document(&r, ext)
                .and_then(|id| self.documents.get(&id));
            for cmd in &ext.commands {
                let available = !ext.provides_language()
                    || doc
                        .and_then(|d| d.services.extension(&ext.id))
                        .is_some_and(|b| b.command_available(&cmd.command));
                commands.insert(
                    cmd.command.as_str(),
                    (
                        cmd.id.as_str(),
                        cmd.title.as_str(),
                        available && cmd.enabled.test(&values),
                    ),
                );
            }
        }
        let name = if r.editor.is_some() {
            "editor/context"
        } else {
            "explorer/context"
        };
        // Resolve portable menu entries within their owner. A matching command
        // ID from another runtime must never redirect a resource action.
        let mut menu = menu;
        for (owner, actions) in &self.config_catalog.script_actions {
            let local = self
                .script_commands()
                .filter(|(id, _)| *id == owner)
                .map(|(_, cmd)| {
                    (
                        cmd.command.as_str(),
                        (
                            cmd.id.as_str(),
                            cmd.title.as_str(),
                            cmd.enabled.test(&values),
                        ),
                    )
                })
                .collect();
            menu = append(
                menu,
                rows(&[&actions.menus], &local, &values, name, &mut vec![]),
                pane,
                target,
            );
        }
        append(
            menu,
            rows(&menus, &commands, &values, name, &mut vec![]),
            pane,
            target,
        )
    }
    pub(crate) fn run_file_menu(
        &mut self,
        a: &FileCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_dialog()
            || self.active != a.pane
            || !self.directory(a.pane).is_some_and(|d| {
                (d.id, d.generation) == a.listing
                    && d.cursor == a.index
                    && d.focused().is_some_and(|e| {
                        !e.parent || matches!(a.command.as_str(), "open" | "open-system")
                    })
            })
        {
            return;
        }
        if self.command_available(&a.command, window, cx) {
            self.run(&a.command, window, cx)
        }
    }
    pub(crate) fn run_resource_menu(
        &mut self,
        a: &ResourceCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_dialog() {
            return;
        }
        let Some(r) = self.menu_resource(a.pane, a.target) else {
            return;
        };
        let Some(args) = r.arguments() else { return };
        self.focus_pane(a.pane, window, cx);
        self.check_extension_workspace(cx);
        if a.command.starts_with("quickjs:") {
            let values = self.resource_context(&r, window, cx);
            self.run_script_action(&a.command, Some(args), &values, cx);
            return;
        }
        let Some(ext) = self
            .vscode_extensions
            .iter()
            .find(|e| e.commands.iter().any(|c| c.id == a.command))
        else {
            return;
        };
        let trusted =
            self.settings.trusts(&r.path) && r.selected.iter().all(|p| self.settings.trusts(p));
        if !ext.available(trusted) {
            self.open_workspace_trust(self.active_trust_folder(), window, cx);
            return;
        }
        let doc = self.menu_document(&r, ext);
        let values = self.resource_context(&r, window, cx);
        self.invoke_targeted(&a.command, Some(args), doc, values, window, cx);
    }
}

pub(super) fn path_context(values: &mut Map<String, Value>, path: &Path, language: &str) {
    for (k, v) in [
        ("resourceScheme", json!("file")),
        ("resourcePath", json!(path)),
        (
            "resourceFilename",
            json!(
                path.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
            ),
        ),
        ("resourceDirname", json!(path.parent())),
        (
            "resourceExtname",
            json!(
                path.extension()
                    .and_then(|n| n.to_str())
                    .map(|n| format!(".{n}"))
                    .unwrap_or_default()
            ),
        ),
        ("resourceLangId", json!(language)),
    ] {
        values.insert(k.into(), v);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BTreeMap, DotDir, Kind, Map, Menus, Pane, Resource, Tab, TabContent, Target, json,
        path_context, rows,
    };
    #[test]
    fn clicked_pane_and_listing_determine_arguments() {
        use crate::model::{DirectoryBrowser, read_directory};
        let temp = tempfile::tempdir().unwrap();
        let panes = [0, 1].map(|id| {
            let root = temp.path().join(id.to_string());
            std::fs::create_dir(&root).unwrap();
            for name in ["a.rs", "b.ts", "c.ts"] {
                std::fs::write(root.join(name), "").unwrap()
            }
            let mut browser = DirectoryBrowser::new(id, root.clone().into());
            let dir = browser.current_mut();
            dir.entries = read_directory(&root, true, Default::default())
                .unwrap()
                .into_iter()
                .filter(|e| !e.parent)
                .collect::<Vec<_>>()
                .into();
            dir.marked
                .extend(dir.entries[..2].iter().map(|e| e.path.clone()));
            Pane {
                opening: Default::default(),
                tabs: vec![
                    Tab::new(TabContent::Directory(browser)),
                    Tab::new(TabContent::Document(id)),
                ],
                active: 0,
            }
        });
        let mut panes = panes;
        for pane in 0..2 {
            let id = pane as u64;
            let root = temp.path().join(id.to_string());
            let get = |generation, index| {
                DotDir::resource_in(
                    &panes,
                    pane,
                    Target::Explorer(id, generation, index),
                    |_| None,
                )
            };
            let clicked = get(0, 1).unwrap();
            assert_eq!(clicked.path, root.join("b.ts"));
            assert_eq!(clicked.selected, [root.join("a.rs"), root.join("b.ts")]);
            assert_eq!(get(0, 2).unwrap().selected, [root.join("c.ts")]);
            assert!(get(1, 1).is_none());
            let TabContent::Directory(browser) = &mut panes[pane].tabs[0].content else {
                unreachable!()
            };
            let dir = browser.current_mut();
            super::select_context_target(dir, 1);
            assert_eq!(dir.cursor, 1);
            assert_eq!(dir.selected().len(), 2);
            super::select_context_target(dir, 2);
            assert_eq!(dir.selected().len(), 1);
            assert_eq!(dir.selected()[0].path, dir.entries[2].path);
            panes[pane].active = 1;
            let editor = DotDir::resource_in(&panes, pane, Target::Editor(id), |doc| {
                Some(temp.path().join(doc.to_string()).join("a.rs"))
            })
            .unwrap();
            assert_eq!(editor.path, root.join("a.rs"));
        }
    }
    #[test]
    fn resource_conditions_order_selection_and_nested_menus() {
        let entries = json!([
            {"command":"two","group":"edit@2"},
            {"command":"one","group":"edit@1","when":"resourceExtname == .ts"},
            {"submenu":"more","group":"navigation","when":"resourceExtname == .rs"}
        ]);
        let menus = Menus::read(
            &json!({"contributes":{"submenus":[{"id":"more","label":"More"}],"menus":{
                "editor/context":entries,"explorer/context":entries,
                "more":[{"command":"one"},{"submenu":"more"}]
            }}}),
            &mut Default::default(),
        );
        let commands = BTreeMap::from([
            ("one", ("one", "First", false)),
            ("two", ("two", "Second", true)),
        ]);
        for pane in 0..2 {
            for ext in ["ts", "rs"] {
                let path = std::env::temp_dir().join(format!("pane {pane}.{ext}"));
                for editor in [None, Some(7)] {
                    let r = Resource {
                        path: path.clone(),
                        selected: vec![path.clone(), path.with_extension("txt")],
                        folder: false,
                        editor,
                    };
                    let mut values = Map::new();
                    path_context(&mut values, &path, ext);
                    r.context(&mut values);
                    let name = if editor.is_some() {
                        "editor/context"
                    } else {
                        "explorer/context"
                    };
                    let result = rows(&[&menus], &commands, &values, name, &mut vec![]);
                    assert_eq!(result.len(), 2);
                    assert_eq!(result[1].label, "Second");
                    let first = if ext == "rs" {
                        let Kind::Children(children) = &result[0].kind else {
                            panic!()
                        };
                        assert_eq!(children.len(), 1);
                        &children[0]
                    } else {
                        &result[0]
                    };
                    assert!(matches!(first.kind, Kind::Command("one", false)));
                    let args = r.arguments().unwrap();
                    assert_eq!(
                        args["$dotdirMenuUri"],
                        url::Url::from_file_path(&path).unwrap().as_str()
                    );
                    if editor.is_some() {
                        assert!(args["selection"].is_null())
                    } else {
                        assert_eq!(args["selection"].as_array().unwrap().len(), 2)
                    }
                }
            }
        }
    }

    #[test]
    fn shared_actions_preserve_owner_localization_conditions_and_arguments() -> anyhow::Result<()> {
        use crate::{extension_actions::ActionManifest, vscode_nls::Locale};
        use serde_json::Value;
        let tmp = tempfile::tempdir()?;
        std::fs::write(
            tmp.path().join("package.nls.json"),
            r#"{"title":"Inspect"}"#,
        )?;
        std::fs::write(
            tmp.path().join("package.nls.fr.json"),
            r#"{"title":"Examiner"}"#,
        )?;
        let messages = Locale::detect(Some("fr")).manifest(tmp.path());
        let groups = json!({
            "commands":[{"command":"inspect","title":"%title%","enablement":"isWorkspaceTrusted"}],
            "keybindings":{"command":"inspect","key":"ctrl+i","when":"editorTextFocus","args":{"mode":"short"}},
            "menus":{"commandPalette":[{"command":"inspect","when":"config.tools.visible"}],
                     "explorer/context":[{"command":"inspect","when":"resourceExtname == .rs"}]}
        });
        for (runtime, owner) in [("quickjs", "one.tools"), ("vscode", "two.tools")] {
            let actions = serde_json::from_value::<ActionManifest>(groups.clone())?
                .translate(runtime, owner, &messages, &groups);
            let cmd = &actions.commands[0];
            assert_eq!(cmd.id, format!("{runtime}:{owner}:inspect"));
            assert_eq!(cmd.original_title.as_deref(), Some("Inspect"));
            assert_eq!(cmd.title, "Examiner");
            assert_eq!(cmd.shortcuts[0].args.as_ref().unwrap()["mode"], "short");
            let mut values = Map::new();
            assert!(!cmd.in_palette(&values));
            assert!(!cmd.shortcuts[0].when.test(&values));
            values.insert("config.tools.visible".into(), true.into());
            values.insert("editorTextFocus".into(), true.into());
            assert!(cmd.shortcuts[0].when.test(&values));
            assert!(!cmd.in_palette(&values));
            values.insert("isWorkspaceTrusted".into(), true.into());
            assert!(cmd.in_palette(&values));
            let commands =
                BTreeMap::from([("inspect", (cmd.id.as_str(), cmd.title.as_str(), true))]);
            let menu = |values: &Map<String, Value>| {
                rows(
                    &[&actions.menus],
                    &commands,
                    values,
                    "explorer/context",
                    &mut vec![],
                )
            };
            assert!(menu(&values).is_empty());
            values.insert("resourceExtname".into(), ".rs".into());
            assert!(matches!(menu(&values)[0].kind,Kind::Command(id,true) if id==cmd.id));
        }
        Ok(())
    }
}
