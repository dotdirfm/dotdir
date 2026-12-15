use super::*;
use crate::{
    prompts::{self, Op, Route, State},
    ui::text,
};
use gpui_kit::{component::input::Input, prelude::FluentBuilder};

// VS Code labels can mix normal text and $(codicon) spans.
pub(crate) fn load_icon_font(cx: &App) {
    if let Err(error) =
        cx.text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(include_bytes!(
                "../../assets/codicons/codicon.ttf"
            ))])
    {
        eprintln!("Could not load quick input icons: {error}");
    }
}
pub(crate) fn icon_character(name: &str) -> Option<&'static str> {
    static GLYPHS: std::sync::LazyLock<HashMap<&str, &str>> = std::sync::LazyLock::new(|| {
        include_str!("../../assets/codicons/codicon.csv")
            .lines()
            .skip(1)
            .filter_map(|line| {
                let mut fields = line.split(',');
                Some((fields.next()?, fields.next()?))
            })
            .collect()
    });
    let name = name.split('~').next()?;
    GLYPHS.get(name).copied()
}
pub(crate) fn glyph(name: &str) -> Option<Div> {
    Some(text(icon_character(name)?).font_family("codicon"))
}
pub(crate) fn icon_label(mut value: &str) -> Div {
    let mut label = div().flex().min_w_0().overflow_hidden().items_center();
    while let Some((before, after)) = value.split_once("$(") {
        let Some((name, rest)) = after.split_once(')') else {
            break;
        };
        if let Some(prefix) = before.strip_suffix('\\') {
            label = label.child(text(format!("{prefix}$({name})")));
        } else {
            label = label.child(text(before.to_owned()));
            label = match glyph(name) {
                Some(icon) => label.child(icon),
                None => label.child(text(format!("$({name})"))),
            };
        }
        value = rest;
    }
    label.child(text(value.to_owned()))
}

pub(crate) struct Form {
    pub route: Route,
    pub state: State,
    pub input: Entity<InputState>,
    value: String,
    active: Option<u64>,
    selected: Vec<u64>,
    filtered: Vec<usize>,
    scroll: UniformListScrollHandle,
    _subscription: Subscription,
}

impl Drop for Form {
    fn drop(&mut self) {
        self.route.event(json!({"kind":"hide"}));
    }
}

impl Form {
    fn rows(&self) -> &[prompts::Row] {
        self.state.rows.as_deref().unwrap_or_default()
    }

    pub fn heading(&self) -> String {
        let title = self
            .state
            .title
            .as_deref()
            .unwrap_or(if self.state.kind == "pick" {
                tr_static!("prompt-ui-heading-select-an-option")
            } else {
                tr_static!("prompt-ui-heading-enter-a-value")
            });
        match (self.state.step, self.state.total_steps) {
            (Some(n), Some(total)) => format!("{title} ({n}/{total})"),
            (Some(n), None) => format!("{title} ({n})"),
            _ => title.into(),
        }
    }

    fn filter(&mut self, reveal: bool) {
        let query = self.value.to_lowercase();
        let mut filtered = Vec::new();
        let mut separator = None;
        for (index, row) in self.rows().iter().enumerate() {
            if row.separator {
                separator = Some(index);
                continue;
            }
            if row.always_show
                || query.is_empty()
                || row.label.to_lowercase().contains(&query)
                || self.state.match_on_description
                    && row
                        .description
                        .as_ref()
                        .is_some_and(|s| s.to_lowercase().contains(&query))
                || self.state.match_on_detail
                    && row
                        .detail
                        .as_ref()
                        .is_some_and(|s| s.to_lowercase().contains(&query))
            {
                filtered.extend(separator.take());
                filtered.push(index);
            }
        }
        self.filtered = filtered;
        let next = self
            .filtered
            .iter()
            .map(|&i| &self.rows()[i])
            .filter(|r| !r.separator);
        let active = self
            .active
            .filter(|id| next.clone().any(|r| r.id == *id))
            .or_else(|| next.clone().next().map(|r| r.id));
        self.activate(active, reveal);
    }

    fn activate(&mut self, id: Option<u64>, reveal: bool) {
        if self.active != id {
            self.active = id;
            self.route
                .event(json!({"kind":"active","ids":id.into_iter().collect::<Vec<_>>()}));
        }
        if reveal
            && let Some(i) = self
                .filtered
                .iter()
                .position(|&i| Some(self.rows()[i].id) == id)
        {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }

    fn change(&mut self, value: String) {
        if self.value != value {
            self.value = value;
            self.route.event(json!({"kind":"value","value":self.value}));
            if self.state.kind == "pick" {
                self.filter(true);
            }
        }
    }

    fn select(&mut self, ids: Vec<u64>) {
        if self.selected != ids {
            self.selected = ids;
            self.route
                .event(json!({"kind":"selection","ids":self.selected}));
        }
    }

    fn toggle(&mut self, id: u64) {
        let mut ids = self.selected.clone();
        if let Some(i) = ids.iter().position(|v| *v == id) {
            ids.remove(i);
        } else {
            ids.push(id);
        }
        self.select(ids);
    }

    pub fn accept(&mut self, cx: &mut Context<DotDir>) {
        if !self.state.enabled {
            return;
        }
        self.change(self.input.read(cx).value().to_string());
        if self.state.kind == "pick" && !self.state.can_select_many {
            let Some(id) = self.active else { return };
            self.select(vec![id]);
        }
        self.route.event(json!({"kind":"accept"}));
    }

    fn sync_input(
        &mut self,
        fields: &[String],
        first: bool,
        window: &mut Window,
        cx: &mut Context<DotDir>,
    ) {
        let changed = |key: &str| first || fields.iter().any(|f| f == key);
        self.input.update(cx, |s, cx| {
            s.set_disabled(!self.state.enabled, cx);
            if changed("password") {
                s.set_masked(self.state.password, window, cx);
            }
            if changed("placeholder") {
                s.set_placeholder(
                    self.state.placeholder.clone().unwrap_or_default(),
                    window,
                    cx,
                );
            }
            if changed("value") && s.value().as_ref() != self.state.value {
                self.value = self.state.value.clone();
                s.set_value(self.value.clone(), window, cx);
            }
            if changed("valueSelection") && self.state.kind == "input" {
                let value = s.value();
                let offset = |at: usize| {
                    let mut units = 0;
                    value
                        .char_indices()
                        .find_map(|(byte, c)| {
                            units += c.len_utf16();
                            (units > at).then_some(byte)
                        })
                        .unwrap_or(value.len())
                };
                if let Some([start, end]) = self.state.value_selection {
                    s.set_selected_range(offset(start)..offset(end.max(start)), cx);
                } else if first {
                    s.set_selected_range(0..value.len(), cx);
                }
            }
        });
        if changed("selectedItems") {
            self.selected = self.state.selected.clone();
        }
        if changed("activeItems") {
            self.active = self.state.active.first().copied();
        }
        if self.state.kind == "pick"
            && [
                "items",
                "activeItems",
                "value",
                "matchOnDescription",
                "matchOnDetail",
            ]
            .iter()
            .any(|key| changed(key))
        {
            if changed("items") {
                let valid: std::collections::HashSet<_> =
                    self.rows().iter().map(|r| r.id).collect();
                let ids = self
                    .selected
                    .iter()
                    .copied()
                    .filter(|id| valid.contains(id))
                    .collect();
                self.select(ids);
            }
            self.filter(!self.state.keep_scroll_position || changed("activeItems"));
        }
    }
}

impl DotDir {
    pub(super) fn extension_prompt(
        &mut self,
        update: prompts::Update,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompts::Update { route, request } = update;
        match request.op {
            Op::Hide => {
                if matches!(&self.modal,Some(Modal::ExtensionPrompt(f)) if f.route.matches(&route))
                {
                    self.close_modal(window, cx);
                }
            }
            Op::Show => {
                if self.has_dialog() && !matches!(&self.modal, Some(Modal::ExtensionPrompt(_))) {
                    route.event(json!({"kind":"hide"}));
                    return;
                }
                let Some(state) = request.state else { return };
                let input = cx.new(|cx| InputState::new(window, cx));
                let subscription = cx.subscribe_in(&input, window, |this, input, event, _, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Some(Modal::ExtensionPrompt(form)) = &mut this.modal
                        && input == &form.input
                    {
                        form.change(input.read(cx).value().to_string());
                        cx.notify();
                    }
                });
                let mut form = Box::new(Form {
                    route,
                    state,
                    input,
                    value: String::new(),
                    active: None,
                    selected: vec![],
                    filtered: vec![],
                    scroll: UniformListScrollHandle::new(),
                    _subscription: subscription,
                });
                form.sync_input(&[], true, window, cx);
                self.show_modal(Modal::ExtensionPrompt(form), window, cx);
            }
            Op::Update => {
                let Some(Modal::ExtensionPrompt(form)) = &mut self.modal else {
                    return;
                };
                if !form.route.matches(&route) {
                    return;
                }
                let Some(mut state) = request.state else {
                    return;
                };
                if state.rows.is_none() {
                    state.rows = form.state.rows.take();
                }
                form.state = state;
                form.sync_input(&request.fields, false, window, cx);
                cx.notify();
            }
        }
    }

    pub(crate) fn copy_terminal_selection(&self, cx: &mut Context<Self>) -> bool {
        let Some(text) = self
            .terminals
            .active()
            .and_then(Terminal::take_selection_text)
        else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        cx.notify();
        true
    }

    // The focused Input can consume Ctrl+Space as an editor binding before
    // raw key listeners run. Route picker navigation before binding resolution.
    pub(super) fn observe_prompt_keys(window: &Window, cx: &mut Context<Self>) -> Subscription {
        let handle = window.window_handle();
        let view = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            let key = event.keystroke.key.as_str();
            let modifiers = event.keystroke.modifiers;
            if window.window_handle() != handle {
                return;
            }
            if key.eq_ignore_ascii_case("c")
                && (modifiers.control || modifiers.platform)
                && !modifiers.alt
                && view
                    .update(cx, |this, cx| {
                        if this.has_dialog() {
                            return false;
                        }
                        let terminal = this.terminal_focus.is_focused(window);
                        let primary = if cfg!(target_os = "macos") {
                            modifiers.platform
                        } else {
                            modifiers.control
                        };
                        // An idle integrated shell returns focus to the command line
                        // even while the user is dragging across terminal output.
                        if !terminal {
                            let input = this.command_line.read(cx);
                            if !input.focus_handle(cx).is_focused(window)
                                || !input.selected_range().is_empty()
                            {
                                return false;
                            }
                            let draft = input.value();
                            if this.terminal_visible && this.copy_terminal_selection(cx) {
                                return true;
                            }
                            if primary && !modifiers.shift && !draft.is_empty() {
                                cx.write_to_clipboard(ClipboardItem::new_string(draft.to_string()));
                                return true;
                            }
                            return false;
                        }
                        this.terminal_visible
                            && (this.copy_terminal_selection(cx)
                                || (modifiers.control && modifiers.shift))
                    })
                    .unwrap_or(false)
            {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            // Global panel bindings run before the terminal's raw key listener.
            // Give the focused application first refusal on navigation and function keys.
            if !modifiers.platform
                && (matches!(
                    key,
                    "up" | "down"
                        | "left"
                        | "right"
                        | "tab"
                        | "home"
                        | "end"
                        | "pageup"
                        | "pagedown"
                        | "insert"
                        | "delete"
                        | "escape"
                        | "enter"
                        | "backspace"
                ) || key.starts_with('f') && key.len() > 1
                    || modifiers.control)
                && view
                    .update(cx, |this, cx| {
                        this.terminal_visible
                            && this.terminal_focus.is_focused(window)
                            && !this.has_dialog()
                            && (!modifiers.control || this.shell_busy())
                            // Let the normal keymap dispatch terminal focus and visibility
                            // even when a full-screen program consumes function keys.
                            && !matches!(
                                cx.key_bindings().borrow()
                                    .bindings_for_input(std::slice::from_ref(&event.keystroke), &window.context_stack()).0
                                    .first().and_then(crate::commands::binding_command),
                                Some("focus-terminal" | "terminal")
                            )
                            && this.send_terminal_key(&event.keystroke, cx)
                    })
                    .unwrap_or(false)
            {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            if matches!(
                key,
                "up" | "down" | "right" | "delete" | "backspace" | "enter" | "tab" | "escape"
            ) && view
                .update(cx, |this, cx| {
                    if !this.has_dialog() && this.shell_prompt_key(&event.keystroke, window, cx) {
                        return true;
                    }
                    if this.modal_dropdown_open.is_some() { return false; }
                    if matches!(this.modal, Some(Modal::Search)) {
                        return this.find_key(&event.keystroke, window, cx)
                            || this.handle_path_input_key(&event.keystroke, window, cx);
                    }
                    matches!(
                        this.modal,
                        Some(Modal::Prompt {
                            kind: PromptKind::Transfer { .. }
                                | PromptKind::Location
                                | PromptKind::Mkdir(_)
                                | PromptKind::NewFile(_),
                            ..
                        })
                    ) && !this.overlay_visible()
                        && this.handle_path_input_key(&event.keystroke, window, cx)
                })
                .unwrap_or(false)
            {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            if !matches!(
                key,
                "space" | "up" | "down" | "home" | "end" | "pageup" | "pagedown"
            ) || (Modifiers {
                function: false,
                ..modifiers
            })
            .modified()
                && !(key == "space" && modifiers == Modifiers::control())
            {
                return;
            }
            let consumed = view
                .update(cx, |this, cx| {
                    if this.overlay_visible() {
                        return false;
                    }
                    if key != "space"
                        && matches!(this.modal, Some(Modal::Palette | Modal::QuickPick { .. }))
                    {
                        let (count, page) = match &this.modal {
                            Some(Modal::QuickPick { request, action }) => (
                                action
                                    .matches(request, &this.dialog_input.read(cx).value())
                                    .len(),
                                PICKER_ROWS,
                            ),
                            _ => (this.filtered_commands(window, cx).len(), COMMAND_ROWS),
                        };
                        let last = count.saturating_sub(1);
                        let next = match key {
                            "home" => 0,
                            "end" => last,
                            "pageup" => this.palette_cursor.saturating_sub(page),
                            "pagedown" => this.palette_cursor.saturating_add(page).min(last),
                            "up" => this.palette_cursor.saturating_sub(1),
                            _ => (this.palette_cursor + 1).min(last),
                        };
                        if count > 0 && matches!(this.modal, Some(Modal::Palette)) {
                            this.command_scroll
                                .scroll_to_item(next, ScrollStrategy::Nearest);
                            cx.notify();
                        }
                        if this.palette_cursor != next {
                            this.palette_cursor = next;
                            this.preview_highlighted_theme(cx);
                            cx.notify();
                        }
                        return true;
                    }
                    this.prompt_key(key, modifiers.control, cx)
                })
                .unwrap_or(false);
            if consumed {
                window.prevent_default();
                cx.stop_propagation();
            }
        })
    }

    pub(crate) fn prompt_key(&mut self, key: &str, control: bool, cx: &mut Context<Self>) -> bool {
        let Some(Modal::ExtensionPrompt(f)) = &mut self.modal else {
            return false;
        };
        if f.state.kind != "pick" || !f.state.enabled {
            return false;
        }
        match key {
            "up" | "down" | "pageup" | "pagedown" => {
                let items: Vec<_> = f
                    .filtered
                    .iter()
                    .map(|&i| &f.rows()[i])
                    .filter(|r| !r.separator)
                    .map(|r| r.id)
                    .collect();
                if !items.is_empty() {
                    let index = items
                        .iter()
                        .position(|id| Some(*id) == f.active)
                        .unwrap_or(0);
                    let delta = match key {
                        "up" => -1,
                        "pageup" => -8,
                        "pagedown" => 8,
                        _ => 1,
                    };
                    f.activate(
                        Some(items[index.saturating_add_signed(delta).min(items.len() - 1)]),
                        true,
                    );
                }
            }
            "space" if f.state.can_select_many && (control || f.value.is_empty()) => {
                if let Some(id) = f.active {
                    f.toggle(id);
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(crate) fn prompt_button(
        &self,
        button: &prompts::Button,
        item: Option<u64>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = button.id;
        let label = if button.back {
            tr_static!("prompt-ui-prompt-button-back").into()
        } else if button.toggled == Some(true) {
            format!("✓ {}", button.label)
        } else {
            button.label.clone()
        };
        let tooltip = button.label.clone();
        let icon = button.icon.as_ref().and_then(|i| self.prompt_icon(i));
        div()
            .id(("prompt-button", id))
            .role(Role::Button)
            .aria_label(button.label.clone())
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
            })
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .rounded_sm()
            .bg(self.palette.secondary)
            .cursor_pointer()
            .children(icon)
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if let Some(Modal::ExtensionPrompt(f)) = &this.modal
                    && f.state.enabled
                {
                    f.route
                        .event(json!({"kind":"button","button":id,"item":item}));
                }
            }))
    }

    pub(super) fn prompt_icon(&self, icon: &prompts::Icon) -> Option<AnyElement> {
        let path = if self.palette.mode.is_dark() {
            &icon.dark
        } else {
            &icon.light
        };
        if let Some(path) = path {
            return Some(img(PathBuf::from(path)).size(px(16.)).into_any_element());
        }
        glyph(icon.name.as_deref()?).map(IntoElement::into_any_element)
    }

    fn prompt_row(&self, display: usize, cx: &Context<Self>) -> AnyElement {
        let Some(Modal::ExtensionPrompt(f)) = &self.modal else {
            return div().into_any_element();
        };
        let Some(row) = f.filtered.get(display).map(|&i| &f.rows()[i]) else {
            return div().into_any_element();
        };
        if row.separator {
            return div()
                .h_full()
                .border_b_1()
                .border_color(self.palette.inactive_outline())
                .child(text(row.label.clone()).text_color(self.palette.muted))
                .into_any_element();
        }
        let id = row.id;
        let mut heading = div().flex().items_center().gap_2();
        if f.state.can_select_many {
            heading = heading.child(if f.selected.contains(&id) {
                "☑"
            } else {
                "☐"
            });
        }
        let themed = row
            .resource
            .as_deref()
            .zip(row.icon.as_ref())
            .and_then(|(path, icon)| {
                let kind = match icon.name.as_deref()? {
                    "file" => crate::icon_theme::IconKind::File,
                    "folder" => crate::icon_theme::IconKind::Folder,
                    _ => return None,
                };
                let name = Path::new(path).file_name()?.to_str()?;
                Some(self.entry_icon(name, kind, 16.))
            });
        let body = heading
            .children(themed.or_else(|| row.icon.as_ref().and_then(|i| self.prompt_icon(i))))
            .child(icon_label(&row.label))
            .children(
                row.description
                    .as_ref()
                    .map(|s| icon_label(s).text_color(self.palette.muted)),
            );
        div()
            .id(("extension-option", id))
            .h_full()
            .role(Role::Button)
            .aria_label(row.label.clone())
            .flex()
            .items_center()
            .px_2()
            .gap_1()
            .rounded_sm()
            .when(f.active == Some(id), |d| d.bg(self.palette.selected))
            .cursor_pointer()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(body)
                    .children(row.detail.as_ref().map(|s| {
                        text(s.clone())
                            .text_size(px(11.))
                            .text_color(self.palette.muted)
                    })),
            )
            .children(
                row.buttons
                    .iter()
                    .map(|b| self.prompt_button(b, Some(id), cx)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(Modal::ExtensionPrompt(f)) = &mut this.modal
                    && f.state.enabled
                {
                    f.activate(Some(id), false);
                    if f.state.can_select_many {
                        f.toggle(id);
                    } else {
                        f.accept(cx);
                    }
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    pub(crate) fn prompt_content(
        &self,
        footer: &mut Option<Div>,
        f: &Form,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut content = div().flex().flex_col().gap_2();
        let buttons = |location| {
            div().flex().flex_wrap().gap_1().children(
                f.state
                    .buttons
                    .iter()
                    .filter(|b| b.location.unwrap_or(1) == location)
                    .map(|b| self.prompt_button(b, None, cx)),
            )
        };
        let label = f
            .state
            .placeholder
            .clone()
            .or(f.state.title.clone())
            .unwrap_or_else(|| tr_static!("prompt-ui-prompt-content-value").into());
        let input = Input::new(&f.input)
            .disabled(!f.state.enabled)
            .aria_label(label)
            .when(
                f.state.buttons.iter().any(|b| b.location == Some(3)),
                |input| input.suffix(buttons(3)),
            );
        content = content.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().flex_1().min_w_0().child(input))
                .when(
                    f.state.buttons.iter().any(|b| b.location == Some(2)),
                    |row| row.child(buttons(2)),
                ),
        );
        if let Some(prompt) = &f.state.prompt {
            content = content.child(text(prompt.clone()));
        }
        if let Some(v) = &f.state.validation {
            content = content.child(text(v.message.clone()).text_color(match v.severity {
                3 => self.palette.error,
                2 => self.palette.accent,
                _ => self.palette.fg,
            }));
        }
        if f.state.busy {
            content = content
                .child(gpui_kit::component::progress::Progress::new("prompt-busy").loading(true));
        }
        if f.state.kind == "pick" {
            if f.filtered.is_empty() && !f.state.busy {
                content = content.child(
                    text(tr_static!("prompt-ui-prompt-content-no-matching-options"))
                        .text_color(self.palette.muted),
                );
            } else if !f.filtered.is_empty() {
                let count = f.filtered.len();
                let height = if f.rows().iter().any(|r| r.detail.is_some()) {
                    44.
                } else {
                    30.
                };
                let view = cx.entity();
                content = content.child(
                    uniform_list("extension-options", count, move |range, _, cx| {
                        view.update(cx, |this, cx| {
                            range
                                .map(|n| div().h(px(height)).child(this.prompt_row(n, cx)))
                                .collect()
                        })
                    })
                    .track_scroll(&f.scroll)
                    .h(px(height * count.min(8) as f32)),
                );
            }
        }
        *footer = Some(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(self.button(
                    "prompt-cancel",
                    tr_static!("prompt-ui-prompt-content-cancel"),
                    |this, w, cx| this.close_modal(w, cx),
                    cx,
                ))
                .child(self.primary_button(
                    "prompt-ok",
                    tr_static!("prompt-ui-prompt-content-ok"),
                    |this, _, cx| {
                        if let Some(Modal::ExtensionPrompt(f)) = &mut this.modal {
                            f.accept(cx)
                        }
                    },
                    cx,
                )),
        );
        content.into_any_element()
    }
}

#[cfg(test)]
mod icon_font_tests {
    #[test]
    fn bundled_font_supports_gpui_measurement_and_all_named_icons() {
        let font = ttf_parser::Face::parse(include_bytes!("../../assets/codicons/codicon.ttf"), 0)
            .unwrap();
        let measure = font
            .glyph_index('m')
            .expect("macOS GPUI requires an m glyph");
        assert!(font.glyph_hor_advance(measure).unwrap() > 0);
        for row in include_str!("../../assets/codicons/codicon.csv")
            .lines()
            .skip(1)
        {
            let name = row.split(',').next().unwrap();
            let ch = super::icon_character(name).unwrap().chars().next().unwrap();
            assert!(font.glyph_index(ch).is_some(), "missing icon {name}");
        }
    }
}
