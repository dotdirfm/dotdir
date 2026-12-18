use super::*;
use crate::{
    configuration::{Property, Target},
    ui::text,
};
use gpui_kit::{
    base::{Checkbox, CheckboxState},
    component::input::Input,
    prelude::FluentBuilder,
};
use serde_json::Value;
use std::collections::BTreeSet;

#[path = "settings_controls.rs"]
mod settings_controls;
#[path = "settings_json.rs"]
mod settings_json;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Category {
    DotDir,
    Editor,
    Terminal,
    Updates,
    Extensions,
    Extension(String),
    Section(String, String),
}
impl Category {
    fn of(property: &Property) -> Self {
        match &property.extension {
            None if property.category == "Application Updates" => Self::Updates,
            None if property.category == "Terminal" => Self::Terminal,
            None => Self::Editor,
            Some(name) if name == &property.category => Self::Extension(name.clone()),
            Some(name) => Self::Section(name.clone(), property.category.clone()),
        }
    }
    fn label(&self) -> &str {
        match self {
            Self::DotDir => "DotDir",
            Self::Editor => tr_static!("settings-page-label-text-editor"),
            Self::Terminal => tr_static!("settings-page-label-terminal"),
            Self::Updates => tr_static!("settings-page-label-application-updates"),
            Self::Extensions => tr_static!("settings-page-label-extensions"),
            Self::Extension(name) => name,
            Self::Section(name, group) => group
                .strip_prefix(name)
                .and_then(|s| s.strip_prefix(" › "))
                .unwrap_or(group),
        }
    }
    fn contains(&self, property: &Property) -> bool {
        match self {
            Self::Extensions => property.extension.is_some(),
            Self::Extension(name) => property.extension.as_ref() == Some(name),
            Self::DotDir => false,
            Self::Editor | Self::Terminal | Self::Updates => Self::of(property) == *self,
            Self::Section(name, group) => {
                property.extension.as_ref() == Some(name) && property.category == *group
            }
        }
    }
}

pub(crate) struct Page {
    pub id: u64,
    pub root: Option<PathBuf>,
    pub search: Entity<InputState>,
    pub category: Category,
    pub expanded: BTreeSet<Category>,
    tree_focus: FocusHandle,
    tree_scroll: ScrollHandle,
    pub workspace: bool,
    edit: Option<InlineEdit>,
    limit: usize,
    _subscription: Subscription,
}
struct InlineEdit {
    field: Field,
    schema: Value,
    input: Entity<InputState>,
    error: Option<String>,
    _subscription: Subscription,
}

impl Page {
    fn select_category(
        &mut self,
        category: Category,
        window: &mut Window,
        cx: &mut Context<DotDir>,
    ) {
        self.category = category;
        self.edit = None;
        self.limit = 60;
        if !self.search.read(cx).value().is_empty() {
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
    }

    pub(super) fn new(
        id: u64,
        root: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<DotDir>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr_static!(
                "settings-page-new-search-settings-or-filter-by-lang-rust"
            ))
        });
        let subscription = cx.subscribe(&search, move |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                if let Some(page) = this.settings_page_mut(id) {
                    page.limit = 60;
                    page.edit = None;
                }
                cx.notify();
            }
        });
        Self {
            id,
            root,
            search,
            category: Category::DotDir,
            expanded: BTreeSet::new(),
            tree_focus: cx.focus_handle(),
            tree_scroll: ScrollHandle::new(),
            workspace: false,
            edit: None,
            limit: 60,
            _subscription: subscription,
        }
    }
}
impl DotDir {
    fn settings_page_mut(&mut self, id: u64) -> Option<&mut Page> {
        if self.floating.page.as_ref().is_some_and(|t| t.id() == id) {
            return match self.floating.page.as_mut()? {
                TabContent::Settings(page) => Some(page),
                _ => None,
            };
        }
        let (pane, index) = self.tab_position(id)?;
        match &mut self.panes[pane].tabs[index].content {
            TabContent::Settings(page) => Some(page),
            _ => None,
        }
    }

    pub(crate) fn configure_icons(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(prefix) = self
            .icon_theme
            .as_ref()
            .and_then(|t| t.preferences())
            .map(str::to_string)
        else {
            return self.pick_appearance(true, w, cx);
        };
        self.open_settings(None, w, cx);
        let pane = &mut self.panes[self.active];
        if let TabContent::Settings(page) = self
            .floating
            .page
            .as_mut()
            .unwrap_or(&mut pane.tabs[pane.active].content)
        {
            page.search.update(cx, |s, cx| s.set_value(prefix, w, cx));
            cx.notify();
        }
    }
    pub(crate) fn open_auto_fetch_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(None, w, cx);
        let pane = &mut self.panes[self.active];
        if let TabContent::Settings(page) = self
            .floating
            .page
            .as_mut()
            .unwrap_or(&mut pane.tabs[pane.active].content)
        {
            page.workspace = false;
            page.search
                .update(cx, |s, cx| s.set_value("git.autofetch", w, cx));
            cx.notify();
        }
    }
    pub(crate) fn open_settings(
        &mut self,
        key: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_dialog() {
            self.close_modal(window, cx);
        }
        self.panels_visible = true;
        let root = self
            .active_document()
            .and_then(|id| {
                let doc = self.documents.get(&id)?;
                doc.path.local()?;
                doc.native_language
                    .as_ref()
                    .map(|selection| selection.root.clone())
                    .or_else(|| {
                        doc.services
                            .primary()
                            .map(|b| b.workspace_root().to_owned())
                    })
            })
            .or_else(|| {
                let dir = self
                    .pane_location(self.active)
                    .local()?
                    .canonicalize()
                    .ok()?;
                Some(
                    self.vscode_host
                        .workspace()
                        .filter(|root| dir.starts_with(root))
                        .or_else(|| crate::activation::settings_workspace(&dir))
                        .unwrap_or(&dir)
                        .to_owned(),
                )
            });
        let existing = self.panes.iter().enumerate().find_map(|(pane, p)| {
            p.tabs
                .iter()
                .position(|t| matches!(&t.content,TabContent::Settings(page) if page.root==root))
                .map(|i| (pane, i))
        });
        let id = if let Some((pane, index)) = existing {
            self.clear_floating(cx);
            self.set_tab(pane, index, window, cx);
            self.panes[pane].tabs[index].id()
        } else if let Some(TabContent::Settings(page)) = &self.floating.page {
            let id = page.id;
            self.focus_floating(window, cx);
            id
        } else {
            let id = self.id();
            let page = Page::new(id, root, window, cx);
            self.show_floating(TabContent::Settings(Box::new(page)), window, cx);
            id
        };
        if let Some(key) = key
            && let Some(page) = self.settings_page_mut(id)
        {
            page.search
                .update(cx, |s, cx| s.set_value(format!("@id:{key}"), window, cx));
        }
    }

    pub(super) fn save_setting(
        &mut self,
        target: Target,
        value: Option<Value>,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        if let Some(root) = target.workspace {
            let update = crate::project_settings::Update {
                key: target.key,
                language: target.language,
                remove: value.is_none(),
                value: value.unwrap_or_default(),
            };
            let tx = self.tx.clone();
            let key = root.clone();
            crate::project_settings::enqueue(root.clone(), update, move |result| {
                let _ = tx.send(Message::ProjectSaved(key, result));
            })?;
            *self.project_writes.entry(root).or_default() += 1;
            cx.notify();
            return Ok(());
        }
        self.update_shared_settings(
            move |s| {
                let settings = &mut s.vscode;
                let layer = if let Some(language) = target.language {
                    let block = settings
                        .configuration
                        .entry(format!("[{language}]"))
                        .or_insert_with(|| json!({}));
                    let Some(layer) = block.as_object_mut() else {
                        return;
                    };
                    layer
                } else {
                    &mut settings.configuration
                };
                if let Some(v) = value {
                    layer.insert(target.key, v);
                } else {
                    layer.remove(&target.key);
                }
            },
            cx,
        )
    }
    pub(super) fn change_setting(
        &mut self,
        target: Target,
        value: Option<Value>,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = self.save_setting(target, value, cx) {
            self.report_error(
                tr_static!("settings-page-change-setting-could-not-save-setting"),
                &e,
                cx,
            );
        }
        cx.notify();
    }

    fn edit_setting(
        &mut self,
        id: u64,
        field: Field,
        schema: Value,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
        let subscription = cx.subscribe(&input, move |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.commit_inline_setting(id, cx);
            }
        });
        if let Some(page) = self.settings_page_mut(id) {
            page.edit = Some(InlineEdit {
                field,
                schema,
                input: input.clone(),
                error: None,
                _subscription: subscription,
            });
            input.update(cx, |s, cx| s.focus(window, cx));
            cx.notify();
        }
    }
    fn commit_inline_setting(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(page) = self.settings_page_mut(id) else {
            return;
        };
        let Some(edit) = &page.edit else {
            return;
        };
        let value = edit.input.read(cx).value();
        let field = edit.field.clone();
        let result = crate::configuration::parse_input(&edit.schema, &value)
            .and_then(|v| self.save_field(&field, Some(v), cx));
        if let Some(page) = self.settings_page_mut(id) {
            match result {
                Ok(()) => page.edit = None,
                Err(error) => {
                    if let Some(edit) = &mut page.edit {
                        edit.error = Some(error.to_string());
                    }
                }
            }
        }
        cx.notify();
    }

    fn settings_tree(&self, page: &Page, unfiltered: bool, cx: &Context<Self>) -> impl IntoElement {
        let id = page.id;
        let p = self.palette;
        let mut nav = div()
            .id(("settings-categories", id as usize))
            .role(Role::Tree)
            .aria_label(tr_static!(
                "settings-page-settings-tree-settings-categories"
            ))
            .track_focus(&page.tree_focus)
            .tab_index(0)
            .track_scroll(&page.tree_scroll)
            .flex()
            .flex_col()
            .w(px(145.))
            .max_w(relative(0.33))
            .min_h_0()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(p.border);
        let mut extensions = std::collections::BTreeMap::<String, BTreeSet<Category>>::new();
        for prop in self.config_catalog.properties.values() {
            if let Some(name) = &prop.extension {
                let sections = extensions.entry(name.clone()).or_default();
                if let section @ Category::Section(..) = Category::of(prop) {
                    sections.insert(section);
                }
            }
        }
        let mut branches = Vec::new();
        if !page.workspace {
            branches.push((Category::DotDir, 0, false));
        }
        branches.push((Category::Editor, 0, false));
        if !page.workspace {
            branches.push((Category::Terminal, 0, false));
            branches.push((Category::Updates, 0, false));
        }
        if !extensions.is_empty() {
            branches.push((Category::Extensions, 0, true));
            if page.expanded.contains(&Category::Extensions) {
                for (name, sections) in extensions {
                    let extension = Category::Extension(name);
                    let expanded = page.expanded.contains(&extension);
                    branches.push((extension, 1, !sections.is_empty()));
                    if expanded {
                        branches.extend(sections.into_iter().map(|section| (section, 2, false)));
                    }
                }
            }
        }
        let visible = Rc::new(branches);
        nav = nav.on_key_down(cx.listener({
            let visible = visible.clone();
            move |this, event: &KeyDownEvent, w, cx| {
                let Some(page) = this.settings_page_mut(id) else {
                    return;
                };
                let index = visible
                    .iter()
                    .position(|(c, _, _)| c == &page.category)
                    .unwrap_or(0);
                let (category, depth, branch) = &visible[index];
                let next = match event.keystroke.key.as_str() {
                    "up" => index.saturating_sub(1),
                    "down" => (index + 1).min(visible.len() - 1),
                    "home" => 0,
                    "end" => visible.len() - 1,
                    "right" if *branch && page.expanded.insert(category.clone()) => index,
                    "right" if *branch => (index + 1).min(visible.len() - 1),
                    "left" if page.expanded.remove(category) => index,
                    "left" => visible[..index]
                        .iter()
                        .rposition(|(_, d, _)| d < depth)
                        .unwrap_or(index),
                    "enter" | "space" => {
                        if *branch && !page.expanded.remove(category) {
                            page.expanded.insert(category.clone());
                        }
                        index
                    }
                    _ => return,
                };
                cx.stop_propagation();
                page.select_category(visible[next].0.clone(), w, cx);
                page.tree_scroll.scroll_to_item(next);
                cx.notify();
            }
        }));
        for (category, depth, branch) in visible.iter().cloned() {
            let expanded = page.expanded.contains(&category);
            nav = nav.child(
                div()
                    .id(SharedString::from(format!(
                        "settings-category-{category:?}"
                    )))
                    .role(Role::TreeItem)
                    .aria_label(category.label().to_owned())
                    .aria_selected(unfiltered && category == page.category)
                    .when(branch, |s| s.aria_expanded(expanded))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .py(px(4.))
                    .pl(px(4. + 10. * depth as f32))
                    .pr(px(4.))
                    .cursor_pointer()
                    .when(unfiltered && category == page.category, |s| {
                        s.bg(p.selected)
                    })
                    .child(div().w(px(14.)).flex_shrink_0().child(if !branch {
                        ""
                    } else if expanded {
                        "▾"
                    } else {
                        "▸"
                    }))
                    .child(text(category.label().to_owned()).min_w_0())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(page) = this.settings_page_mut(id) {
                            if branch && !page.expanded.remove(&category) {
                                page.expanded.insert(category.clone());
                            }
                            page.select_category(category.clone(), window, cx);
                            page.tree_focus.focus(window, cx);
                        }
                        cx.notify();
                    })),
            );
        }
        nav
    }
    pub(crate) fn render_settings_page(&self, page: &Page, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = page.id;
        let query = page.search.read(cx).value().trim().to_lowercase();
        let language = query
            .split_whitespace()
            .find_map(|s| s.strip_prefix("@lang:"))
            .filter(|s| !s.is_empty());
        let search = query
            .split_whitespace()
            .filter(|s| !s.starts_with("@lang:"))
            .collect::<Vec<_>>()
            .join(" ");
        let mut header = div().flex().flex_col().gap(px(6.)).p(px(8.)).child(
            Input::new(&page.search).aria_label(tr_static!(
                "settings-page-render-settings-page-search-settings"
            )),
        );
        let mut scopes = div().flex().items_center().gap(px(6.));
        for (workspace, label) in [
            (false, tr_static!("settings-page-render-settings-page-user")),
            (
                true,
                tr_static!("settings-page-render-settings-page-workspace"),
            ),
        ] {
            if workspace && page.root.is_none() {
                continue;
            }
            scopes = scopes.child(
                self.button(
                    ("settings-scope", usize::from(workspace)),
                    label,
                    move |this, _, cx| {
                        if let Some(page) = this.settings_page_mut(id) {
                            page.workspace = workspace;
                            page.edit = None;
                            if workspace
                                && matches!(
                                    page.category,
                                    Category::DotDir | Category::Terminal | Category::Updates
                                )
                            {
                                page.category = Category::Editor;
                            }
                        }
                        cx.notify();
                    },
                    cx,
                )
                .when(page.workspace == workspace, |s| s.bg(p.selected)),
            );
        }
        if let Some(root) = page.root.as_ref().filter(|_| page.workspace) {
            scopes = scopes.child(
                text(root.display().to_string())
                    .truncate()
                    .text_color(p.muted),
            );
        }
        header = header.child(scopes);
        let nav = self.settings_tree(page, query.is_empty(), cx);
        let mut body = div()
            .id(SharedString::from(format!(
                "settings-body-{id}-{}-{:?}",
                page.workspace, page.category
            )))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(12.))
            .child(
                text(if query.is_empty() {
                    page.category.label().to_owned()
                } else {
                    tr_static!("settings-page-render-settings-page-search-results").into()
                })
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .mb(px(8.)),
            );
        let native = (language.is_none()
            && !page.workspace
            && (page.category == Category::DotDir || !search.is_empty()))
        .then(|| self.native_settings(&search, cx))
        .flatten();
        let has_native = native.is_some();
        body = body.children(native);
        let scope = page.root.as_deref().filter(|_| page.workspace);
        let prefs = &self.settings.vscode;
        let restricted = scope.is_some_and(|root| !self.settings.trusts(root));
        let mut count = 0;
        let grouped = query.is_empty()
            && matches!(page.category, Category::Extensions | Category::Extension(_));
        let mut properties: Vec<_> = self.config_catalog.properties.iter().collect();
        if query.is_empty() && page.category == Category::Terminal {
            properties.sort_by(|(_, a), (_, b)| a.label.cmp(&b.label));
        } else if grouped {
            properties.sort_by(|(_, a), (_, b)| {
                a.extension
                    .cmp(&b.extension)
                    .then_with(|| a.category.cmp(&b.category))
            });
        }
        let mut last_group = None;
        for (key, prop) in properties {
            if query.is_empty() {
                if !page.category.contains(prop) {
                    continue;
                }
            } else if let Some(exact) = search.strip_prefix("@id:") {
                if !key.eq_ignore_ascii_case(exact) {
                    continue;
                }
            } else {
                let haystack = format!(
                    "{} {} {} {}",
                    key,
                    prop.category,
                    prop.label,
                    description(prop)
                )
                .to_lowercase();
                if !search
                    .split_whitespace()
                    .all(|word| haystack.contains(word))
                {
                    continue;
                }
            }
            if page.workspace
                && matches!(
                    prop.schema["scope"].as_str(),
                    Some("machine" | "application")
                )
            {
                continue;
            }
            count += 1;
            if count > page.limit {
                continue;
            }
            if grouped && last_group != Some(&prop.category) {
                if page.category.label() != prop.category {
                    body = body.child(
                        div()
                            .mt(px(8.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(17.))
                            .child(prop.category.clone()),
                    );
                }
                last_group = Some(&prop.category);
            }
            let target = Target {
                key: key.clone(),
                workspace: scope.map(Path::to_owned),
                language: language.map(str::to_owned),
            };
            let current = self.config_catalog.effective(key, prefs, scope, language);
            let explicit = target.explicit(prefs).is_some();
            let source = if explicit
                && restricted
                && self
                    .config_catalog
                    .restricted
                    .iter()
                    .any(|id| id == key || key.starts_with(&format!("{id}.")))
            {
                tr_static!("settings-page-render-settings-page-ignored-in-restricted-mode").into()
            } else if explicit && page.workspace {
                tr_static!("settings-page-render-settings-page-workspace-override").into()
            } else if explicit {
                tr_static!("settings-page-render-settings-page-user-override").into()
            } else if scope
                .and_then(|p| prefs.workspaces.get(p))
                .is_some_and(|m| m.contains_key(key))
            {
                tr_static!(
                    "settings-page-render-settings-page-inherited-from-profile-workspace-settings"
                )
                .into()
            } else if prefs.configuration.contains_key(key) {
                tr_static!("settings-page-render-settings-page-user-override").into()
            } else {
                self.config_catalog
                    .sources
                    .get(key)
                    .map(|source| {
                        crate::tr!(
                            "settings-page-render-settings-page-default-from",
                            source = source.to_string()
                        )
                    })
                    .unwrap_or_else(|| {
                        tr_static!("settings-page-render-settings-page-no-default").into()
                    })
            };
            let field = Field {
                target: target.clone(),
                part: Part::Whole,
            };
            let boolean = is_checkbox(&prop.schema);
            let mut row = div()
                .min_w_0()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.))
                .py(px(10.))
                .border_b_1()
                .border_color(p.border)
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(prop.label.clone())
                        .id(SharedString::from(format!("setting-label-{id}-{key}")))
                        .tooltip({
                            let key = key.clone();
                            move |w, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(key.clone()).build(w, cx)
                            }
                        }),
                );
            if !boolean && let Some(desc) = setting_description(&field, &prop.schema) {
                row = row.child(desc);
            }
            if key == "update.mode"
                && let Some(mode) = crate::policy::desktop_mode()
            {
                body = body.child(row.child(crate::tr!(
                    "settings-page-render-settings-page-locked-by-organization-policy-detail",
                    mode = mode.to_string()
                )));
                continue;
            }
            if key == "extensions.allowed"
                && let Some(summary) = crate::policy::managed_approvals()
            {
                body = body.child(
                    row.child(tr_static!(
                        "settings-page-render-settings-page-locked-by-organization-policy"
                    ))
                    .children(summary.lines().map(|line| div().child(line.to_owned()))),
                );
                continue;
            }
            row = row.child(self.setting_control(
                page,
                field,
                &prop.schema,
                current.as_ref(),
                &prop.label,
                cx,
            ));
            let footer = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(text(source).text_color(p.muted).text_size(px(11.)))
                .when(explicit, |s| {
                    s.child(self.button(
                        SharedString::from(format!("reset-{id}-{key}")),
                        tr_static!("settings-page-render-settings-page-reset"),
                        move |this, _, cx| this.change_setting(target.clone(), None, cx),
                        cx,
                    ))
                });
            row = row.child(footer);
            body = body.child(row);
        }
        if count == 0 && !has_native {
            body = body.child(
                text(tr_static!(
                    "settings-page-render-settings-page-no-matching-settings"
                ))
                .text_color(p.muted),
            );
        }
        if count > page.limit {
            body = body.child(self.button(
                ("more-settings", id as usize),
                crate::tr!(
                    "settings-page-render-settings-page-show-more-remaining",
                    remaining = count - page.limit
                ),
                move |this, _, cx| {
                    if let Some(page) = this.settings_page_mut(id) {
                        page.limit += 60;
                    }
                    cx.notify();
                },
                cx,
            ));
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(header)
            .child(div().flex().flex_1().min_h_0().child(nav).child(body))
            .into_any_element()
    }
}

use settings_controls::{Field, Part, is_checkbox, setting_description};

fn description(prop: &Property) -> &str {
    prop.schema["markdownDescription"]
        .as_str()
        .or_else(|| prop.schema["description"].as_str())
        .unwrap_or("")
}
fn display(v: &Value) -> String {
    v.as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v.to_string())
}

#[cfg(test)]
mod category_tests {
    use super::Category;
    #[test]
    fn terminal_settings_have_their_own_user_category() {
        let catalog = crate::configuration::Catalog::builtin();
        for key in [
            "dotdir.shell",
            "dotdir.shellIntegration",
            "dotdir.integratedPrompt",
            "dotdir.restoreTerminals",
            "dotdir.shellPromptPreset",
            "dotdir.shellPrompts",
            "terminal.integrated.cursorStyle",
            "terminal.integrated.cursorBlinking",
        ] {
            let p = &catalog.properties[key];
            assert!(Category::Terminal.contains(p), "{key}");
            assert!(!Category::Editor.contains(p));
            assert_eq!(p.schema["scope"], "application", "{key}");
        }
        assert_eq!(
            catalog.properties["terminal.integrated.cursorStyle"].schema["default"],
            "block"
        );
        assert_eq!(
            catalog.properties["terminal.integrated.cursorBlinking"].schema["default"],
            false
        );
    }

    #[test]
    fn desktop_updates_are_user_only() {
        let catalog = crate::configuration::Catalog::builtin();
        for key in [
            "update.mode",
            "dotdir.updateIntervalHours",
            "dotdir.updateNotifications",
        ] {
            let p = &catalog.properties[key];
            assert!(Category::Updates.contains(p));
            assert_eq!(p.schema["scope"], "application");
        }
    }
    #[test]
    fn contributed_git_settings_have_their_own_category() {
        let catalog = crate::configuration::Catalog::with_test_git();
        for key in ["git.autofetch", "git.autofetchPeriod", "dotdir.git.enabled"] {
            let property = &catalog.properties[key];
            assert!(Category::Extension("Git".into()).contains(property));
            assert!(!Category::Editor.contains(property));
        }
    }
}
