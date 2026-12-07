use super::*;
use crate::terminal::{self, completion::Menu};
use gpui_kit::prelude::FluentBuilder;

impl DotDir {
    pub(super) fn set_command_draft(
        &self,
        value: String,
        caret: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Textarea resets its selection to zero on set_value. Whole-line
        // replacements end at the last byte. Inline completions may keep a suffix.
        let end = caret.unwrap_or(value.len());
        self.command_line.update(cx, |input, cx| {
            input.set_value(value, w, cx);
            input.set_selected_range(end..end, cx);
        });
    }

    pub(super) fn insert_prompt_file(
        &mut self,
        full: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.terminal_visible || !self.shell_busy(),
            "The current shell is busy"
        );
        let entry = self
            .directory(self.active)
            .and_then(|d| d.focused())
            .context("Choose a file or folder")?;
        let local = entry.path.local();
        anyhow::ensure!(
            local.is_none_or(|p| p.to_str().is_some()),
            "The shell requires a Unicode filename"
        );
        let name = if full {
            entry.path.input_path()
        } else if entry.parent {
            "..".into()
        } else {
            entry
                .path
                .file_name()
                .and_then(|s| s.to_str())
                .context("Missing filename")?
                .to_owned()
        };
        let executable = !entry.directory
            && local.is_some_and(|p| {
                p.metadata()
                    .is_ok_and(|m| terminal::completion::executable_file(&m, p))
            });
        let dialect = self
            .terminals
            .get(self.terminal_active)
            .map(|t| t.dialect.clone())
            .unwrap_or_else(|| {
                let shell = self
                    .configured_shell()
                    .map(str::to_owned)
                    .unwrap_or_else(terminal::system_shell);
                Path::new(&shell)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_ascii_lowercase()
            });
        let input = self.command_line.read(cx);
        let value = input.value();
        let selection = input.selected_range();
        let first = value[..selection.start]
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .trim()
            .is_empty();
        let mut text =
            terminal::prompt_path(&name, full, executable, first, &dialect, cfg!(windows))?;
        let reuse_space = value[selection.end..].starts_with(' ');
        let end = selection.start + text.len() + 1;
        if !reuse_space {
            text.push(' ');
        }
        self.command_line.update(cx, |s, cx| {
            s.replace(text, w, cx);
            if reuse_space {
                s.set_selected_range(end..end, cx);
            }
        });
        self.run("command-line", w, cx);
        Ok(())
    }

    pub(crate) fn sync_command_owner(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let id = self.terminals.get(self.terminal_active).map(|t| t.id);
        if id == self.command_owner {
            return;
        }
        let old = self.command_owner;
        self.command_owner = id;
        if old.is_none() {
            return;
        }
        if let Some(t) = self.terminals.iter_mut().find(|t| Some(t.id) == old) {
            t.prompt.draft = self.command_line.read(cx).value().to_string();
            t.prompt.edited();
        }
        let draft = self
            .terminals
            .get_mut(self.terminal_active)
            .map(|t| std::mem::take(&mut t.prompt.draft))
            .unwrap_or_default();
        self.set_command_draft(draft, None, w, cx);
    }

    pub(crate) fn shell_prompt_key(
        &mut self,
        e: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = e.modifiers;
        let key = e.key.as_str();
        let input = self.command_line.read(cx);
        if m.control
            || m.platform
            || m.alt
            || (m.shift && key != "tab")
            || !input.focus_handle(cx).is_focused(w)
        {
            return false;
        }
        let line = input.value().to_string();
        if key == "escape" && !line.is_empty() {
            // Discard the draft as well as any recalled entry or completion preview.
            if let Some(t) = self.terminals.get_mut(self.terminal_active) {
                t.prompt.edited();
                t.scroll_to_bottom();
            }
            self.command_line.update(cx, |s, cx| s.set_value("", w, cx));
            self.sync_line(w, cx);
            cx.notify();
            return true;
        }
        if line.contains('\n') {
            let cursor = input.cursor();
            if key == "up" && line[..cursor].contains('\n')
                || key == "down" && line[cursor..].contains('\n')
                || key == "tab"
            {
                return false;
            }
        }
        let at_end = input.cursor() == line.len();
        let unselected = input.selected_range().is_empty();
        if key == "tab"
            && let Some(t) = self.terminals.get_mut(self.terminal_active)
            && t.prompt.browsing_history()
        {
            t.prompt.edited();
        }
        self.sync_line(w, cx);
        let n = self.line_state.items.len();
        match key {
            "right" if at_end && unselected && !self.line_state.hint.is_empty() => {
                let value = line + &self.line_state.hint;
                self.set_command_draft(value, None, w, cx);
            }
            "escape" if n > 0 || !self.line_state.hint.is_empty() => {
                self.line_state.dismiss();
                self.line_state.hint.clear();
                self.paint_line(cx);
            }
            "down" | "up" if n > 0 => {
                let reverse = key == "up";
                self.line_state.index = Some(match self.line_state.index {
                    Some(i) => (i + if reverse { n - 1 } else { 1 }) % n,
                    None if reverse => n - 1,
                    None => 0,
                });
            }
            "tab" if n > 0 => self.accept_line_item(
                self.line_state
                    .index
                    .unwrap_or(if m.shift { n - 1 } else { 0 }),
                w,
                cx,
            ),
            "enter" if self.line_state.index.is_some() => {
                self.accept_line_item(self.line_state.index.unwrap(), w, cx)
            }
            _ => return self.shell_history_key(key, m.shift, line, at_end, w, cx),
        }
        cx.notify();
        true
    }
    fn shell_history_key(
        &mut self,
        key: &str,
        shift: bool,
        line: String,
        at_end: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let cwd = self.cwd(self.active);
        let Some(t) = self.terminals.get_mut(self.terminal_active) else {
            return false;
        };
        if t.prompt_directory().is_none() {
            return false;
        }
        let p = &mut t.prompt;
        let next = match key {
            "escape" => p.cancel(),
            "enter" if p.menu.is_some() => {
                p.edited();
                cx.notify();
                return true;
            }
            "up" | "down" | "tab" if p.menu.is_some() => {
                let menu = p.menu.as_mut().unwrap();
                let n = menu.items.len();
                menu.index = (menu.index + if key == "up" || shift { n - 1 } else { 1 }) % n;
                Some(menu.items[menu.index].clone())
            }
            "up" | "down" => p.history(&line, key == "up"),
            "tab" if at_end => {
                p.edited();
                let revision = p.revision;
                let id = t.id;
                let Some(request) = t.completion(cwd.clone(), line.clone()) else {
                    return false;
                };
                let task = cx
                    .background_executor()
                    .spawn(async move { request.collect() });
                let reverse = shift;
                cx.spawn_in(w, async move |this, cx| {
                    let items = task.await;
                    let _ = this.update_in(cx, |this, w, cx| {
                        let input = this.command_line.read(cx);
                        if items.is_empty()
                            || input.value().as_ref() != line.as_str()
                            || input.cursor() != line.len()
                            || !input.focus_handle(cx).is_focused(w)
                            || this.cwd(this.active) != cwd
                        {
                            return;
                        }
                        let Some(t) = this.terminals.get_mut(this.terminal_active) else {
                            return;
                        };
                        if t.id != id
                            || t.prompt.revision != revision
                            || t.prompt_directory().is_none()
                        {
                            return;
                        }
                        let index = if reverse { items.len() - 1 } else { 0 };
                        let value = items[index].clone();
                        if items.len() > 1 {
                            t.prompt.menu = Some(Menu {
                                original: line,
                                items,
                                index,
                            });
                        }
                        this.set_command_draft(value, None, w, cx);
                        cx.notify();
                    });
                })
                .detach();
                return true;
            }
            _ => return false,
        };
        let Some(value) = next else { return false };
        self.set_command_draft(value, None, w, cx);
        cx.notify();
        true
    }

    pub(crate) fn shell_menu(&self, w: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.command_line.read(cx).focus_handle(cx).is_focused(w) {
            return None;
        }
        let menu = self
            .terminals
            .get(self.terminal_active)
            .and_then(|t| t.prompt.menu.as_ref());
        let live = menu.is_none();
        let (count, index) = menu
            .map_or((self.line_state.items.len(), self.line_state.index), |m| {
                (m.items.len(), Some(m.index))
            });
        if count == 0 {
            return None;
        }
        let p = self.palette;
        let mut list = div()
            .absolute()
            .bottom(px(self.line_state.rows() as f32 * TERMINAL_ROW_HEIGHT + 8.))
            .left_0()
            .w_full()
            .max_w(px(480.))
            .rounded_md()
            .border_1()
            .border_color(p.border)
            .bg(p.dropdown_bg)
            .text_color(p.dropdown_fg)
            .shadow_md()
            .overflow_hidden();
        let start = index
            .unwrap_or_default()
            .saturating_sub(3)
            .min(count.saturating_sub(7));
        for i in start..count.min(start + 7) {
            let label = if let Some(menu) = menu {
                div().child(menu.items[i].clone())
            } else {
                let item = &self.line_state.items[i];
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .children(item.icon.as_deref().and_then(prompt_ui::glyph))
                    .child(if item.label.is_empty() {
                        item.insert_text.clone()
                    } else {
                        item.label.clone()
                    })
                    .child(
                        div()
                            .text_ellipsis()
                            .opacity(0.7)
                            .child(item.description.clone()),
                    )
            };
            list = list.child(
                div()
                    .id(("shell-choice", i))
                    .px(px(8.))
                    .py(px(3.))
                    .text_ellipsis()
                    .when(Some(i) == index, |s| {
                        s.bg(p.selected)
                            .text_color(p.selected_fg.unwrap_or(p.accent))
                    })
                    .hover(move |s| s.bg(p.selected))
                    .child(label)
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if live {
                            this.accept_line_item(i, w, cx);
                            return;
                        }
                        let Some(t) = this.terminals.get_mut(this.terminal_active) else {
                            return;
                        };
                        if let Some(value) =
                            t.prompt.menu.take().and_then(|m| m.items.get(i).cloned())
                        {
                            this.set_command_draft(value, None, w, cx);
                            cx.notify();
                        }
                    })),
            );
        }
        Some(deferred(list).into_any_element())
    }
}
