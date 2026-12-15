use super::*;
use gpui_kit::component::popover::{Popover, PopoverState};

#[derive(Clone, PartialEq)]
pub(super) enum Part {
    Whole,
    Member(String),
    Item { index: usize, original: Rc<Value> },
}
#[derive(Clone)]
pub(super) struct Field {
    pub target: Target,
    pub part: Part,
}
impl Field {
    fn id(&self) -> SharedString {
        let suffix = match &self.part {
            Part::Whole => String::new(),
            Part::Member(key) => format!("/{key}"),
            Part::Item { index, .. } => format!("/{index}"),
        };
        format!("setting-{}{}", self.target.key, suffix).into()
    }
    fn same(&self, other: &Field) -> bool {
        self.target.key == other.target.key
            && self.target.workspace == other.target.workspace
            && self.part == other.part
    }
    fn child(&self, part: Part) -> Self {
        Self {
            target: self.target.clone(),
            part,
        }
    }
}

pub(super) fn is_checkbox(schema: &Value) -> bool {
    schema["type"] == "boolean" && !schema["enum"].is_array()
}

fn scalar(s: &Value) -> bool {
    s["enum"].as_array().is_some_and(|values| {
        !values.is_empty() && values.iter().all(|v| !v.is_array() && !v.is_object())
    }) || matches!(
        s["type"].as_str(),
        Some("string" | "integer" | "number" | "boolean")
    ) && !s["enum"].is_array()
}

fn wrapped(s: &str) -> Div {
    div()
        .min_w_0()
        .whitespace_normal()
        .child(crate::display_name::sanitize_label(s).into_owned())
}
pub(super) fn setting_description(field: &Field, s: &Value) -> Option<AnyElement> {
    if let Some(md) = s["markdownDescription"].as_str().filter(|s| !s.is_empty()) {
        Some(
            div()
                .min_w_0()
                .w_full()
                .whitespace_normal()
                .child(crate::markdown_view::extension_markdown(
                    SharedString::from(format!("description-{}", field.id())),
                    md.to_owned(),
                ))
                .into_any_element(),
        )
    } else {
        s["description"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(|s| wrapped(s).into_any_element())
    }
}

fn patched_value(
    part: &Part,
    current: Option<&Value>,
    explicit: Option<&Value>,
    value: Option<Value>,
) -> anyhow::Result<Option<Value>> {
    match part {
        Part::Whole => Ok(value),
        Part::Member(name) => {
            let mut object = explicit
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if let Some(value) = value {
                object.insert(name.clone(), value);
            } else {
                object.remove(name);
            }
            Ok((!object.is_empty()).then_some(Value::Object(object)))
        }
        Part::Item { index, original } => {
            anyhow::ensure!(
                current == Some(original.as_ref()),
                "The list changed. Reopen the item to edit its current value."
            );
            let mut list = original.as_array().context("Expected a list")?.clone();
            match value {
                Some(v) if *index == list.len() => list.push(v),
                Some(v) if *index < list.len() => list[*index] = v,
                None if *index < list.len() => {
                    list.remove(*index);
                }
                _ => anyhow::bail!("This item no longer exists"),
            }
            Ok(Some(Value::Array(list)))
        }
    }
}

impl DotDir {
    pub(super) fn save_field(
        &mut self,
        field: &Field,
        value: Option<Value>,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let prefs = &self.settings.vscode;
        let target = &field.target;
        let current = self.config_catalog.effective(
            &target.key,
            prefs,
            target.workspace.as_deref(),
            target.language.as_deref(),
        );
        let next = patched_value(&field.part, current.as_ref(), target.explicit(prefs), value)?;
        if let Some(list) = next.as_ref().and_then(Value::as_array)
            && matches!(field.part, Part::Item { .. })
        {
            let schema = &self
                .config_catalog
                .properties
                .get(&target.key)
                .context("This setting is no longer installed")?
                .schema;
            anyhow::ensure!(
                schema["minItems"]
                    .as_u64()
                    .is_none_or(|n| list.len() as u64 >= n)
                    && schema["maxItems"]
                        .as_u64()
                        .is_none_or(|n| list.len() as u64 <= n),
                "List length is outside the allowed range"
            );
            anyhow::ensure!(
                schema["uniqueItems"] != true
                    || list.iter().enumerate().all(|(i, v)| !list[..i].contains(v)),
                "List items must be unique"
            );
        }
        self.save_setting(target.clone(), next, cx)
    }
    fn submit_field(&mut self, field: &Field, value: Option<Value>, cx: &mut Context<Self>) {
        if let Err(e) = self.save_field(field, value, cx) {
            self.report_error(
                tr_static!("settings-controls-submit-field-could-not-save-setting"),
                &e,
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn setting_control(
        &self,
        page: &Page,
        field: Field,
        schema: &Value,
        value: Option<&Value>,
        name: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        if scalar(schema) {
            return self.scalar_control(page, field, schema, value, name, cx);
        }
        let p = self.palette;
        if schema["type"] == "object"
            && let Some(props) = schema["properties"].as_object()
            && !props.is_empty()
            && props.values().all(scalar)
            && value.is_none_or(|v| {
                v.as_object()
                    .is_some_and(|m| m.keys().all(|k| props.contains_key(k)))
            })
        {
            let checks = props.values().all(is_checkbox);
            let mut table = div().flex().flex_col().min_w_0().w_full();
            if !checks {
                table = table.child(
                    div()
                        .flex()
                        .px(px(5.))
                        .py(px(3.))
                        .bg(p.command_bg)
                        .child(
                            div()
                                .w(relative(0.40))
                                .child(tr_static!("settings-controls-setting-control-item")),
                        )
                        .child(tr_static!("settings-controls-setting-control-value")),
                );
            }
            let prefs = &self.settings.vscode;
            let explicit = field.target.explicit(prefs);
            for (idx, (key, sub)) in props.iter().enumerate() {
                let member = field.child(Part::Member(key.clone()));
                let mut row = div()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .gap(px(4.))
                    .px(px(5.))
                    .py(px(3.))
                    .when(idx % 2 == 1, |s| s.bg(p.input));
                if !checks {
                    let label = sub["title"].as_str().unwrap_or(key);
                    row = row.child(wrapped(label).w(relative(0.40)).flex_shrink_0());
                }
                let current = value
                    .and_then(|v| v.get(key))
                    .or_else(|| sub.get("default"));
                row = row.child(div().flex_1().min_w_0().child(self.scalar_control(
                    page,
                    member.clone(),
                    sub,
                    current,
                    key,
                    cx,
                )));
                if explicit.is_some_and(|v| v.get(key).is_some()) {
                    row = row.child(self.button(
                        SharedString::from(format!("reset-{}", member.id())),
                        tr_static!("settings-controls-setting-control-reset"),
                        move |this, _, cx| this.submit_field(&member, None, cx),
                        cx,
                    ));
                }
                table = table.child(row);
            }
            if schema["additionalProperties"] != false {
                table = table.child(self.json_edit_button(field, cx));
            }
            return table.into_any_element();
        }
        if schema["type"] == "array"
            && scalar(&schema["items"])
            && let Some(list) = value.and_then(Value::as_array)
        {
            let mut rows = div().flex().flex_col().items_start().w_full().gap(px(3.));
            let original = Rc::new(Value::Array(list.clone()));
            for (index, item) in list.iter().enumerate() {
                let entry = field.child(Part::Item {
                    index,
                    original: original.clone(),
                });
                rows = rows.child(
                    div()
                        .flex()
                        .w_full()
                        .items_start()
                        .gap(px(5.))
                        .child(div().min_w_0().flex_1().child(self.scalar_control(
                            page,
                            entry.clone(),
                            &schema["items"],
                            Some(item),
                            name,
                            cx,
                        )))
                        .child(self.button(
                            SharedString::from(format!("remove-{}", entry.id())),
                            tr_static!("settings-controls-setting-control-remove"),
                            move |this, _, cx| this.submit_field(&entry, None, cx),
                            cx,
                        )),
                );
            }
            let entry = field.child(Part::Item {
                index: list.len(),
                original,
            });
            let sub = &schema["items"];
            let edit = page.edit.as_ref().is_some_and(|d| d.field.same(&entry));
            if edit || sub["enum"].is_array() {
                rows = rows.child(self.scalar_control(
                    page,
                    entry,
                    sub,
                    None,
                    tr_static!("settings-controls-setting-control-add-item"),
                    cx,
                ));
            } else {
                let sub = sub.clone();
                rows = rows.child(self.button(
                    SharedString::from(format!("add-{}", field.id())),
                    tr_static!("settings-controls-setting-control-add-item"),
                    {
                        let id = page.id;
                        move |this, w, cx| {
                            if is_checkbox(&sub) {
                                this.submit_field(&entry, Some(Value::Bool(false)), cx);
                            } else {
                                this.edit_setting(
                                    id,
                                    entry.clone(),
                                    sub.clone(),
                                    String::new(),
                                    w,
                                    cx,
                                );
                            }
                        }
                    },
                    cx,
                ));
            }
            return rows.into_any_element();
        }
        self.json_edit_button(field, cx)
    }

    fn json_edit_button(&self, field: Field, cx: &Context<Self>) -> AnyElement {
        div()
            .flex()
            .child(self.button(
                field.id(),
                tr_static!("settings-controls-json-edit-button-edit-in-settings-json"),
                move |this, w, cx| this.open_json_setting(field.target.clone(), w, cx),
                cx,
            ))
            .into_any_element()
    }

    fn scalar_control(
        &self,
        page: &Page,
        field: Field,
        schema: &Value,
        value: Option<&Value>,
        name: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let id = page.id;
        let element = field.id();
        if let Some(edit) = page.edit.as_ref().filter(|d| d.field.same(&field)) {
            return div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(Input::new(&edit.input).aria_label(name.to_owned()))
                .children(edit.error.as_ref().map(|e| wrapped(e).text_color(p.error)))
                .child(
                    div()
                        .flex()
                        .gap(px(4.))
                        .child(self.button(
                            ("save-setting", id as usize),
                            tr_static!("settings-controls-scalar-control-save"),
                            move |this, _, cx| this.commit_inline_setting(id, cx),
                            cx,
                        ))
                        .child(self.button(
                            ("cancel-setting", id as usize),
                            tr_static!("settings-controls-scalar-control-cancel"),
                            move |this, _, cx| {
                                if let Some(page) = this.settings_page_mut(id) {
                                    page.edit = None;
                                }
                                cx.notify();
                            },
                            cx,
                        )),
                )
                .into_any_element();
        }
        if let Some(values) = schema["enum"].as_array() {
            let choices: Vec<_> = values
                .iter()
                .enumerate()
                .map(|(i, v)| Choice {
                    value: v.clone(),
                    label: schema["enumItemLabels"]
                        .get(i)
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .unwrap_or_else(|| {
                            if v.as_str() == Some("") {
                                r#""""#.into()
                            } else {
                                display(v)
                            }
                        }),
                    markdown: schema["markdownEnumDescriptions"]
                        .get(i)
                        .and_then(Value::as_str)
                        .is_some(),
                    description: schema["markdownEnumDescriptions"]
                        .get(i)
                        .and_then(Value::as_str)
                        .or_else(|| schema["enumDescriptions"].get(i).and_then(Value::as_str))
                        .unwrap_or_default()
                        .to_owned(),
                })
                .collect();
            let current = values.iter().position(|v| Some(v) == value);
            let label = current
                .map(|i| choices[i].label.clone())
                .unwrap_or_else(|| {
                    if value.is_none() && matches!(field.part, Part::Item { .. }) {
                        tr_static!("settings-controls-scalar-control-add-item").into()
                    } else {
                        value.map(display).unwrap_or_else(|| {
                            tr_static!("settings-controls-scalar-control-select").into()
                        })
                    }
                });
            let weak = cx.weak_entity();
            return div()
                .flex()
                .child(
                    Popover::new(element.clone())
                        .trigger(
                            self.dropdown_button(element, cx)
                                .label(label)
                                .accessibility_label(name.to_owned()),
                        )
                        .content(move |_, window, cx| {
                            let popup = cx.weak_entity();
                            window.use_keyed_state("choices", cx, |window, cx| {
                                let focus = cx.focus_handle();
                                let focus_menu = focus.clone();
                                window.defer(cx, move |w, cx| focus_menu.focus(w, cx));
                                let scroll = ScrollHandle::new();
                                scroll.scroll_to_item(current.unwrap_or(0));
                                ChoiceMenu {
                                    field: field.clone(),
                                    choices: choices.clone(),
                                    cursor: current.unwrap_or(0),
                                    scroll,
                                    focus,
                                    popup,
                                    view: weak.clone(),
                                    palette: p,
                                }
                            })
                        }),
                )
                .into_any_element();
        }
        if is_checkbox(schema) {
            let checked = value.and_then(Value::as_bool).unwrap_or(false);
            let view = cx.weak_entity();
            let desc = if matches!(field.part, Part::Member(_))
                && schema["markdownDescription"].is_null()
            {
                let label = schema["description"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(|s| format!("{s} ({name})"))
                    .unwrap_or_else(|| name.to_owned());
                Some(wrapped(&label).into_any_element())
            } else {
                setting_description(&field, schema)
            };
            return Checkbox::new(element)
                .accessibility_label(name.to_owned())
                .flex()
                .w_full()
                .items_start()
                .gap(px(8.))
                .checked(checked)
                .child(
                    div()
                        .flex_shrink_0()
                        .size(px(17.))
                        .rounded(px(3.))
                        .mt(px(1.))
                        .border_1()
                        .border_color(if checked { p.accent } else { p.checkbox_border })
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(checked, |s| {
                            s.bg(p.accent).text_color(p.accent_fg).child("✓")
                        }),
                )
                .when_some(desc, |s, desc| {
                    s.child(div().flex_1().min_w_0().child(desc))
                })
                .on_change(move |v, _, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.submit_field(
                            &field,
                            Some(Value::Bool(v == CheckboxState::Checked)),
                            cx,
                        )
                    });
                })
                .into_any_element();
        }
        let draft = value.map(display).unwrap_or_default();
        let schema = schema.clone();
        div()
            .flex()
            .min_w_0()
            .child(
                self.button(
                    element,
                    if draft.is_empty() {
                        tr_static!("settings-controls-scalar-control-edit").into()
                    } else {
                        draft.clone()
                    },
                    move |this, w, cx| {
                        this.edit_setting(id, field.clone(), schema.clone(), draft.clone(), w, cx)
                    },
                    cx,
                )
                .max_w_full()
                .truncate(),
            )
            .into_any_element()
    }
}

#[derive(Clone)]
struct Choice {
    value: Value,
    label: String,
    description: String,
    markdown: bool,
}

struct ChoiceMenu {
    choices: Vec<Choice>,
    field: Field,
    cursor: usize,
    focus: FocusHandle,
    scroll: ScrollHandle,
    popup: WeakEntity<PopoverState>,
    view: WeakEntity<DotDir>,
    palette: crate::theme::Palette,
}
impl ChoiceMenu {
    fn accept(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(choice) = self.choices.get(index) {
            let _ = self.popup.update(cx, |s, cx| s.dismiss(window, cx));
            let _ = self.view.update(cx, |this, cx| {
                this.submit_field(&self.field, Some(choice.value.clone()), cx)
            });
        }
    }
}
impl Render for ChoiceMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let mut list = div()
            .id("options")
            .role(Role::ListBox)
            .aria_label(tr_static!("settings-controls-render-setting-options"))
            .max_h(px(200.))
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        for (i, choice) in self.choices.iter().enumerate() {
            list = list.child(
                div()
                    .id(("choice", i))
                    .role(Role::ListBoxOption)
                    .aria_label(choice.label.clone())
                    .aria_selected(i == self.cursor)
                    .px(px(6.))
                    .py(px(3.))
                    .cursor_pointer()
                    .when(i == self.cursor, |s| s.bg(p.selected))
                    .child(wrapped(&choice.label))
                    .on_hover(cx.listener(move |this, hover, _, cx| {
                        if *hover && this.cursor != i {
                            this.cursor = i;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| this.accept(i, window, cx))),
            );
        }
        let choice = &self.choices[self.cursor];
        div()
            .id("settings-options")
            .track_focus(&self.focus)
            .w(px(300.).min(window.viewport_size().width - px(44.)))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(list)
            .when(!choice.description.is_empty(), |s| {
                let body = if choice.markdown {
                    crate::markdown_view::extension_markdown(
                        ("option-description", self.cursor),
                        choice.description.clone(),
                    )
                    .into_any_element()
                } else {
                    wrapped(&choice.description).into_any_element()
                };
                s.child(
                    div()
                        .id("option-footer")
                        .max_h(px(160.))
                        .overflow_y_scroll()
                        .border_t_1()
                        .border_color(p.border)
                        .pt(px(5.))
                        .child(body),
                )
            })
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, w, cx| {
                let last = this.choices.len() - 1;
                match event.keystroke.key.as_str() {
                    "up" => this.cursor = this.cursor.saturating_sub(1),
                    "down" => this.cursor = (this.cursor + 1).min(last),
                    "home" => this.cursor = 0,
                    "end" => this.cursor = last,
                    "enter" | "space" => this.accept(this.cursor, w, cx),
                    "escape" => {
                        let _ = this.popup.update(cx, |s, cx| s.dismiss(w, cx));
                    }
                    _ => return,
                }
                cx.stop_propagation();
                this.scroll.scroll_to_item(this.cursor);
                cx.notify();
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{Part, patched_value};
    use serde_json::json;
    use std::rc::Rc;
    #[test]
    fn editing_object_members_only_overrides_the_edited_property() {
        let current = json!({"a":true,"b":false,"c":4});
        let explicit = json!({"c":4});
        let field = Part::Member("a".into());
        let update =
            patched_value(&field, Some(&current), Some(&explicit), Some(json!(false))).unwrap();
        assert_eq!(update, Some(json!({"a":false,"c":4})));
        assert_eq!(
            patched_value(&field, Some(&current), update.as_ref(), None).unwrap(),
            Some(explicit)
        );
        assert_eq!(
            patched_value(&field, None, Some(&json!({"a":true})), None).unwrap(),
            None
        );
    }
    #[test]
    fn list_indices_are_bound_to_the_displayed_list() {
        let list = Rc::new(json!(["a", "b"]));
        let item = Part::Item {
            index: 1,
            original: list.clone(),
        };
        assert_eq!(
            patched_value(&item, Some(&list), None, None).unwrap(),
            Some(json!(["a"]))
        );
        assert!(patched_value(&item, Some(&json!(["x", "a", "b"])), None, None).is_err());
    }
}
