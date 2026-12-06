use super::*;
use crate::path_input::{expand_variables, last_destination, list_paths};

impl DotDir {
    fn multiple_paths(&self) -> bool {
        match self.modal {
            Some(Modal::Prompt {
                kind: PromptKind::Mkdir(_),
                ..
            }) => self.mkdir_multiple,
            Some(Modal::Prompt {
                kind: PromptKind::Transfer { .. },
                ..
            }) => self.copy_multiple,
            _ => false,
        }
    }

    pub(crate) fn close_path_suggestions(&mut self, cx: &mut Context<Self>) -> bool {
        if self.overlay_visible() {
            return false;
        }
        if let Some(input) = &mut self.path_input
            && input.visible()
        {
            input.close();
            cx.notify();
            return true;
        }
        false
    }

    pub(crate) fn refresh_path_suggestions(
        &mut self,
        browse: bool,
        select_first: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = self.dialog_input.read(cx).value();
        let (_, fragment) = last_destination(&value, self.multiple_paths());
        let named = self.named_path_options(&fragment).ok().flatten();
        let split = fragment.rfind(['/', '\\']).map_or(0, |i| i + 1);
        let alias_parent = self.alias_target(&fragment[..split], false).ok().flatten();
        let Some(input) = &mut self.path_input else {
            return;
        };
        if input.history_key == "location" && !fragment.starts_with('@') && !browse && !select_first
        {
            input.close();
            return;
        }
        let filter = fragment.to_lowercase();
        input.lookup = None;
        input.cursor = None;
        input.open = true;
        input.query_value = value.to_string();
        input.select_when_ready = select_first;
        input.history = self
            .workspace
            .path_history(input.history_key)
            .into_iter()
            .filter(|v| browse || v.value.to_lowercase().contains(&filter))
            .collect();
        if select_first && !input.history.is_empty() {
            input.cursor = Some(0);
        }
        input.scroll.set_offset(point(px(0.), px(0.)));
        let query = if let Some(parent) = alias_parent {
            Ok((parent, fragment[split..].to_string()))
        } else {
            input.query(&expand_variables(&fragment), browse)
        };
        if let Some(paths) = named {
            input.paths = paths;
        } else if let Ok((directory, prefix)) = query {
            let hidden = self.settings.show_hidden || prefix.starts_with('.');
            if input
                .listing
                .as_ref()
                .is_some_and(|(path, show_hidden, _)| *path == directory && *show_hidden == hidden)
            {
                input.filter_listing(&prefix);
            } else {
                input.paths.clear();
                let mode = input.mode;
                let fs = self.filesystems.without_password_prompts();
                input.lookup = Some(cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(75))
                        .await;
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            let entries = list_paths(&directory, mode, &fs, hidden)?;
                            anyhow::Ok((directory, hidden, entries))
                        })
                        .await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        let Some(input) = &mut this.path_input else {
                            return;
                        };
                        input.listing = result.ok();
                        input.filter_listing(&prefix);
                        if input.select_when_ready
                            && input.cursor.is_none()
                            && input.value(0).is_some()
                        {
                            input.cursor = Some(0);
                            this.preview_path_selection(window, cx);
                        }
                        cx.notify();
                    });
                }));
            }
        } else {
            input.paths.clear();
        }
        if select_first && input.value(0).is_some() {
            input.cursor = Some(0);
        }
        if select_first {
            self.preview_path_selection(window, cx);
        }
        cx.notify();
    }

    fn preview_path_selection(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = &self.path_input else {
            return;
        };
        let Some(path) = input.cursor.and_then(|i| input.value(i)) else {
            return;
        };
        let (prefix, fragment) = last_destination(&input.query_value, self.multiple_paths());
        let shorthand;
        let path = if fragment.starts_with('@')
            && let Some(split) = fragment.rfind(['/', '\\'])
            && let Some(entry) = input
                .cursor
                .and_then(|i| i.checked_sub(input.history.len()))
                .and_then(|i| input.paths.get(i))
        {
            shorthand = format!("{}{}", &fragment[..=split], entry.label);
            &shorthand
        } else {
            path
        };
        let value = if self.multiple_paths() && path.contains([',', ';', '"']) {
            format!("{prefix}{}", quote_copy_destination(path))
        } else {
            format!("{prefix}{path}")
        };
        self.dialog_input.update(cx, |field, cx| {
            field.set_value(value, window, cx);
            // GPUI clamps this deferred offset to the measured single-line width on paint.
            field.set_scroll_offset(point(px(f32::MIN), px(0.)), cx);
        });
    }

    pub(crate) fn accept_path_suggestion(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = &mut self.path_input else {
            return;
        };
        input.cursor = Some(index);
        self.preview_path_selection(window, cx);
        self.path_input.as_mut().unwrap().close();
        self.dialog_input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub(crate) fn handle_path_input_key(
        &mut self,
        stroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .dialog_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            return false;
        }
        let Some(input) = &mut self.path_input else {
            return false;
        };
        let key = stroke.key.as_str();
        let mods = Modifiers {
            function: false,
            ..stroke.modifiers
        };
        if input.visible()
            && (key == "delete" || cfg!(target_os = "macos") && key == "backspace")
            && mods.shift
            && !mods.platform
            && !mods.alt
            && !mods.control
        {
            if let Some(i) = input.cursor.filter(|&i| i < input.history.len()) {
                let value = input.history.remove(i);
                self.workspace
                    .update_path_history(|h| h.remove(input.history_key, &value.value));
                input.cursor = (input.history.len() + input.paths.len())
                    .checked_sub(1)
                    .map(|last| i.min(last));
            }
        } else if mods.modified() {
            return false;
        } else if matches!(key, "up" | "down") {
            if !input.open {
                self.refresh_path_suggestions(true, true, window, cx);
                return true;
            }
            let count = input.history.len() + input.paths.len();
            input.select_when_ready = true;
            if count > 0 {
                let i = match (input.cursor, key) {
                    (None, "down") => 0,
                    (None, _) => count - 1,
                    (Some(i), "down") => (i + 1).min(count - 1),
                    (Some(i), _) => i.saturating_sub(1),
                };
                input.cursor = Some(i);
                input.scroll.scroll_to_item(
                    i + 1 + usize::from(!input.history.is_empty() && i >= input.history.len()),
                );
            }
        } else if input.visible() && key == "escape" {
            input.close();
        } else if input.open && matches!(key, "enter" | "tab") {
            let Some(i) = input
                .cursor
                .or_else(|| (key == "tab" && input.value(0).is_some()).then_some(0))
            else {
                return false;
            };
            self.accept_path_suggestion(i, window, cx);
        } else {
            return false;
        }
        self.preview_path_selection(window, cx);
        cx.notify();
        true
    }
}
