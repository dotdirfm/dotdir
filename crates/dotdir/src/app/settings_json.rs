//! Locate the setting in the active profile buffer. Stage a missing override as an
//! undoable editor insertion so opening the editor alone never changes the setting.
use super::*;
use jsonc_parser::{common::Ranged, parse_to_ast};

struct JsonEdit {
    insert: Option<(usize, String)>,
    selection: std::ops::Range<usize>,
}

fn locate(text: &str, keys: &[&str], initial: Value) -> anyhow::Result<JsonEdit> {
    let ast = parse_to_ast(text, &Default::default(), &Default::default())?;
    let mut node = ast.value.as_ref().context("Expected a settings object")?;
    for (i, key) in keys.iter().enumerate() {
        let object = node.as_object().context("Expected a settings object")?;
        if let Some(prop) = object.get(key) {
            node = &prop.value;
            continue;
        }
        let offset = object.start() + 1;
        let indent = "  ".repeat(i + 1);
        let mut addition = String::new();
        for (depth, name) in keys[i..].iter().enumerate() {
            addition.push_str(&format!(
                "\n{indent}{}{}: ",
                "  ".repeat(depth),
                serde_json::to_string(name)?
            ));
            if i + depth + 1 < keys.len() {
                addition.push('{');
            }
        }
        let start = offset + addition.len();
        let value_indent = "  ".repeat(keys.len());
        addition.push_str(
            &serde_json::to_string_pretty(&initial)?.replace('\n', &format!("\n{value_indent}")),
        );
        let end = offset + addition.len();
        for depth in (0..keys.len() - i - 1).rev() {
            addition.push_str(&format!("\n{indent}{}}}", "  ".repeat(depth)));
        }
        if object.properties.is_empty() {
            addition.push_str(&format!("\n{}", "  ".repeat(i)));
        } else {
            addition.push(',');
        }
        return Ok(JsonEdit {
            insert: Some((offset, addition)),
            selection: start..end,
        });
    }
    Ok(JsonEdit {
        insert: None,
        selection: node.start()..node.end(),
    })
}

impl DotDir {
    pub(crate) fn is_settings_file(&self, path: &Location) -> bool {
        path.local().is_some_and(|p| {
            p == self.settings_path
                || p.file_name() == self.settings_path.file_name()
                    && self
                        .settings_path
                        .canonicalize()
                        .is_ok_and(|canonical| p == canonical)
        })
    }
    pub(crate) fn reveal_json_setting(
        &mut self,
        id: u64,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        let mut keys = if target.workspace.is_some() {
            vec![]
        } else {
            vec!["vscode", "configuration"]
        };
        let selector = target.language.as_ref().map(|lang| format!("[{lang}]"));
        if let Some(selector) = selector.as_deref() {
            keys.push(selector);
        }
        keys.push(&target.key);
        let initial = self
            .config_catalog
            .effective(
                &target.key,
                &self.settings.vscode,
                target.workspace.as_deref(),
                target.language.as_deref(),
            )
            .unwrap_or(Value::Null);
        let result = doc.input.update(cx, |editor, cx| -> anyhow::Result<()> {
            let edit = locate(&editor.value(), &keys, initial)?;
            if let Some((offset, addition)) = edit.insert {
                editor.set_selected_range(offset..offset, cx);
                editor.replace(addition, window, cx);
            }
            editor.set_cursor_position(
                editor.text().offset_to_position(edit.selection.start),
                window,
                cx,
            );
            editor.set_selected_range(edit.selection, cx);
            Ok(())
        });
        if let Err(e) = result {
            // Keep the existing buffer intact when the user is midway through a JSON edit.
            self.report_error(
                tr_static!("settings-json-reveal-json-setting-could-not-locate-setting"),
                &e,
                cx,
            );
        }
    }

    pub(super) fn open_json_setting(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = if let Some(root) = &target.workspace {
            match crate::project_settings::checked_path(root) {
                Ok(path) => path,
                Err(e) => {
                    self.report_error(
                        tr_static!(
                            "settings-json-open-json-setting-could-not-open-workspace-settings"
                        ),
                        &e,
                        cx,
                    );
                    return;
                }
            }
        } else {
            if !self.settings_path.exists()
                && let Err(e) = self.workspace.update_settings(|_| {})
            {
                self.report_error(
                    tr_static!("settings-json-open-json-setting-could-not-open-settings-json"),
                    &e,
                    cx,
                );
                return;
            }
            self.settings_path
                .canonicalize()
                .unwrap_or_else(|_| self.settings_path.clone())
        };
        self.dock_floating(self.active, window, cx);
        let pane = self.active;
        let location = Location::Local(path.clone());
        if target.workspace.is_some()
            && !path.exists()
            && !self.documents.values().any(|d| d.path == location)
        {
            self.panes[pane].begin_open();
            let request = self.panes[pane].request();
            self.panes[pane].opening.settings_jump = Some((request, target));
            let text = "{}\n".to_owned();
            let _ = self.tx.send(Message::Opened {
                request,
                pane,
                path: location,
                readonly: false,
                target: FileTab::Permanent,
                byte_mode: Default::default(),
                hint: None,
                result: Ok(OpenedFile::Text {
                    codec: Default::default(),
                    forced_text: false,
                    hash: ContentHash::new(text.as_bytes()),
                    text,
                    disk_revision: Some(Err(std::io::ErrorKind::NotFound)),
                    remote_edit: None,
                }),
            });
            return;
        }
        self.open_source_at(pane, location, None, window, cx);
        if let Some(id) = self.active_document()
            && self.documents[&id].path.local() == Some(path.as_path())
        {
            self.reveal_json_setting(id, target, window, cx);
        } else {
            self.panes[pane].opening.settings_jump = Some((self.panes[pane].request(), target));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::locate;
    use serde_json::{Value, json};
    #[test]
    fn stage_only_the_requested_override_in_the_correct_scope() {
        let keys = ["vscode", "workspaces", "/täst", "ext.options"];
        let mut text = r#"{"vscode":{"configuration":{"ext.options":42}}}"#.to_string();
        let value = json!({"nested":[true]});
        let edit = locate(&text, &keys, value.clone()).unwrap();
        let (at, insertion) = edit.insert.unwrap();
        text.insert_str(at, &insertion);
        assert_eq!(
            serde_json::from_str::<Value>(&text[edit.selection.clone()]).unwrap(),
            value
        );
        let saved: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(saved["vscode"]["workspaces"]["/täst"]["ext.options"], value);
        assert_eq!(saved["vscode"]["configuration"]["ext.options"], 42);
        let existing = locate(&text, &keys, Value::Null).unwrap();
        assert!(existing.insert.is_none());
        assert_eq!(existing.selection, edit.selection);
    }
}
