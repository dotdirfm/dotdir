use super::*;
use crate::terminal::completion::Menu;
use gpui_kit::prelude::FluentBuilder;

impl DotDir {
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
        self.command_line
            .update(cx, |s, cx| s.set_value(draft, w, cx));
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
        let at_end = input.cursor() == line.len();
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
                menu.index = (menu.index + if key == "up" || m.shift { n - 1 } else { 1 }) % n;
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
                let reverse = m.shift;
                cx.spawn_in(w, async move |this, cx| {
                    let items = task.await;
                    let _ = this.update_in(cx, |this, w, cx| {
                        let input = this.command_line.read(cx);
                        if items.is_empty()
                            || input.value().as_ref() != line.as_str()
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
                        this.command_line
                            .update(cx, |s, cx| s.set_value(value, w, cx));
                        cx.notify();
                    });
                })
                .detach();
                return true;
            }
            _ => return false,
        };
        let Some(value) = next else { return false };
        self.command_line
            .update(cx, |s, cx| s.set_value(value, w, cx));
        cx.notify();
        true
    }

    pub(crate) fn shell_menu(&self, w: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.command_line.read(cx).focus_handle(cx).is_focused(w) {
            return None;
        }
        let menu = self
            .terminals
            .get(self.terminal_active)?
            .prompt
            .menu
            .as_ref()?;
        let p = self.palette;
        let mut list = div()
            .absolute()
            .bottom(px(26.))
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
        let start = menu
            .index
            .saturating_sub(3)
            .min(menu.items.len().saturating_sub(7));
        for (i, value) in menu.items.iter().enumerate().skip(start).take(7) {
            let label = value.clone();
            list = list.child(
                div()
                    .id(("shell-choice", i))
                    .px(px(8.))
                    .py(px(3.))
                    .text_ellipsis()
                    .when(i == menu.index, |s| {
                        s.bg(p.selected)
                            .text_color(p.selected_fg.unwrap_or(p.accent))
                    })
                    .hover(move |s| s.bg(p.selected))
                    .child(label)
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .on_click(cx.listener(move |this, _, w, cx| {
                        let Some(t) = this.terminals.get_mut(this.terminal_active) else {
                            return;
                        };
                        if let Some(value) =
                            t.prompt.menu.take().and_then(|m| m.items.get(i).cloned())
                        {
                            this.command_line
                                .update(cx, |s, cx| s.set_value(value, w, cx));
                            cx.notify();
                        }
                    })),
            );
        }
        Some(deferred(list).into_any_element())
    }
}
