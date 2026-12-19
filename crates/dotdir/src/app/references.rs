use super::*;
#[path = "text_search.rs"]
pub(crate) mod text_search;
use crate::icon_theme::IconKind;
use gpui_kit::{
    component::input::{Input, Rope},
    prelude::FluentBuilder,
};
use std::{cell::RefCell, collections::HashSet, ops::Range};

#[derive(Clone, Debug, PartialEq, serde::Deserialize, schemars::JsonSchema, Action)]
#[action(namespace=dotdir)]
pub(crate) struct FindAt {
    pub offset: usize,
    pub declaration: bool,
}

#[derive(Clone, Debug, PartialEq, serde::Deserialize, schemars::JsonSchema, Action)]
#[action(namespace=dotdir)]
pub(crate) struct FormatCode {
    pub choose: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Target {
    Text(Option<&'static str>),
    Byte(u64),
    Name(bool),
}
struct Replacement {
    digest: [u8; 32],
    edit: lsp_types::TextEdit,
    before: String,
    after: String,
}
struct Hit {
    replacement: Option<Replacement>,
    target: Target,
    position: lsp_types::Position,
    line: String,
    highlight: Range<usize>,
}
struct Group {
    revision: Option<crate::archive::ArchiveRevision>,
    path: Location,
    hits: Vec<Hit>,
}
impl Group {
    fn previews_replacement(&self, j: usize) -> bool {
        self.hits[j].replacement.is_some()
            && self.path.local().is_some()
            && self.hits[j].target == Target::Text(None)
    }
    fn matches(&self, query: &str) -> bool {
        query.is_empty() || self.path.display().to_lowercase().contains(query)
    }
}
#[derive(Clone)]
pub(crate) struct Page {
    pub id: u64,
    symbol: String,
    text_search: Option<Rc<text_search::Status>>,
    pub search: Entity<InputState>,
    groups: Rc<RefCell<Option<Vec<Group>>>>,
    collapsed: HashSet<usize>,
    pending: Vec<(usize, usize)>,
    selected: Option<(usize, usize)>,
    scroll: UniformListScrollHandle,
}
fn preserve_result_focus(_: &MouseDownEvent, window: &mut Window, cx: &mut App) {
    window.prevent_default();
    cx.stop_propagation();
}

fn result_count(names: bool, n: usize, files: usize) -> String {
    let grouped = |value: usize| {
        let mut digits = value.to_string();
        let len = digits.len();
        for offset in (3..len).step_by(3) {
            digits.insert(
                len - offset,
                if dotdir_i18n::locale().starts_with("ru") {
                    '\u{a0}'
                } else {
                    ','
                },
            );
        }
        digits
    };
    if names {
        crate::tr!("search-items-total", count = n, shown = grouped(n))
    } else {
        crate::tr!(
            "search-results-total",
            count = n,
            files = files,
            shown = grouped(n),
            fileTotal = grouped(files)
        )
    }
}
impl Page {
    #[cfg(test)]
    pub(crate) fn result_count(&self) -> usize {
        self.groups.borrow().as_ref().map_or(0, Vec::len)
    }

    pub(crate) fn counting(&self) -> bool {
        self.text_search.as_ref().is_some_and(|s| s.counting())
    }
    pub(crate) fn has_results(&self) -> bool {
        if let Some(s) = &self.text_search
            && s.counting()
        {
            return s.done.get() && !s.paths.borrow().is_empty();
        }
        self.groups
            .borrow()
            .as_ref()
            .is_some_and(|groups| !groups.is_empty())
    }
    pub(crate) fn matching_files(&self, all: bool, cx: &App) -> Vec<(Location, bool)> {
        if let Some(s) = &self.text_search
            && s.counting()
        {
            return s.paths.borrow().clone();
        }
        let query = self.search.read(cx).value().to_lowercase();
        self.groups
            .borrow()
            .as_ref()
            .into_iter()
            .flatten()
            .filter(|group| all || group.matches(&query))
            .map(|group| {
                (
                    group.path.clone(),
                    group
                        .hits
                        .first()
                        .is_some_and(|h| h.target == Target::Name(true)),
                )
            })
            .collect()
    }
    pub fn title(&self) -> String {
        if self.text_search.is_some() {
            return crate::tr!("references-title-search", query = self.symbol.to_string());
        }
        if self.symbol.is_empty() {
            tr_static!("references-title-references").into()
        } else {
            crate::tr!(
                "references-title-references-detail",
                name = self.symbol.to_string()
            )
        }
    }
    pub fn duplicate(&self, id: u64, window: &mut Window, cx: &mut Context<DotDir>) -> Self {
        let query = self.search.read(cx).value();
        Self {
            id,
            search: Self::filter(id, query.to_string(), window, cx),
            scroll: Default::default(),
            pending: vec![],
            ..self.clone()
        }
    }
    fn filter(
        id: u64,
        query: String,
        window: &mut Window,
        cx: &mut Context<DotDir>,
    ) -> Entity<InputState> {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr_static!("references-filter-filter-results-by-path"))
                .default_value(query)
        });
        cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(page) = this.reference_page(id)
            {
                page.pending.clear();
            }
            if matches!(event, InputEvent::PressEnter { .. }) {
                let Some(page) = this.reference_page(id) else {
                    return;
                };
                let query = page.search.read(cx).value().to_lowercase();
                let first = page
                    .selected
                    .filter(|(i, _)| {
                        page.groups
                            .borrow()
                            .as_ref()
                            .is_some_and(|gs| gs[*i].matches(&query))
                    })
                    .or_else(|| {
                        page.groups
                            .borrow()
                            .as_ref()
                            .and_then(|groups| groups.iter().position(|g| g.matches(&query)))
                            .map(|i| (i, 0))
                    });
                if let Some((i, j)) = first {
                    page.collapsed.remove(&i);
                    this.visit_reference(id, i, j, window, cx);
                }
            }
            cx.notify();
        })
        .detach();
        input
    }
}

// Keep the match visible even on long generated lines. LSP columns count UTF-16 units.
fn snippet(text: &Rope, range: lsp_types::Range) -> Option<(String, Range<usize>)> {
    let start = extension_adapter::offset_at(text, range.start)?;
    let row = range.start.line as usize;
    let end_line = text.line_end_offset(row);
    let end = if range.end.line == range.start.line {
        extension_adapter::offset_at(text, range.end)?
    } else {
        end_line
    };
    if end < start {
        return None;
    }
    let mut left = start.saturating_sub(64).max(text.line_start_offset(row));
    let mut right = start.saturating_add(256).min(end_line);
    while left < start && !text.is_char_boundary(left) {
        left += 1;
    }
    while right > start && !text.is_char_boundary(right) {
        right -= 1;
    }
    let prefix = text.slice(left..start).to_string();
    let mut line = prefix.trim_start().to_owned();
    let a = line.len();
    line.push_str(&text.slice(start..end.min(right)).to_string());
    let b = line.len();
    line.push_str(text.slice(end.min(right)..right).to_string().trim_end());
    if right < end_line {
        line.push('…');
    }
    Some((line, a..b))
}

pub(crate) fn editor_menu(
    editor: gpui_kit::component::input::Editor,
    state: &Entity<EditorState>,
    readonly: bool,
    has_refs: bool,
    has_declarations: bool,
    app: WeakEntity<DotDir>,
    pane: usize,
    id: u64,
) -> gpui_kit::component::input::Editor {
    let input = state.downgrade();
    editor.context_menu(move |menu, window, cx| {
        use gpui_kit::component::input as edit;
        let Some(input) = input.upgrade() else {
            return menu;
        };
        let state = input.read(cx);
        let caps = state.context_menu_capabilities();
        let offset = state
            .context_menu_offset()
            .unwrap_or_else(|| state.selected_range().start);
        let Some(view) = app.upgrade() else {
            return menu;
        };
        let owner = view.read(cx);
        let format = owner.documents.get(&id).filter(|doc| {
            !readonly
                && !doc.readonly
                && !doc.saving()
                && doc
                    .services
                    .buffers
                    .iter()
                    .any(|b| b.providers.borrow().formatting)
        });
        let menu = menu
            .menu_with_disabled(
                tr_static!("references-editor-menu-go-to-definition"),
                !caps.has_definition(),
                Box::new(edit::GoToDefinition),
            )
            .menu_with_disabled(
                tr_static!("references-editor-menu-go-to-declaration"),
                !has_declarations,
                Box::new(FindAt {
                    offset,
                    declaration: true,
                }),
            )
            .menu_with_disabled(
                tr_static!("references-editor-menu-find-all-references"),
                !has_refs,
                Box::new(FindAt {
                    offset,
                    declaration: false,
                }),
            )
            .menu_with_disabled(
                tr_static!("references-editor-menu-show-code-actions"),
                readonly || !caps.has_code_actions(),
                Box::new(edit::ToggleCodeActions),
            );
        let menu = if let Some(doc) = format {
            menu.separator()
                .menu_with_disabled(
                    tr_static!("references-editor-menu-format-code"),
                    owner.formatter(doc, false).is_none(),
                    Box::new(FormatCode { choose: false }),
                )
                .menu(
                    tr_static!("references-editor-menu-format-code-with"),
                    Box::new(FormatCode { choose: true }),
                )
        } else {
            menu
        };
        let menu = menu
            .separator()
            .menu_with_disabled(
                tr_static!("references-editor-menu-cut"),
                readonly || !caps.is_copyable(),
                Box::new(edit::Cut),
            )
            .menu_with_disabled(
                tr_static!("references-editor-menu-copy"),
                !caps.is_copyable(),
                Box::new(edit::Copy),
            )
            .menu_with_disabled(
                tr_static!("references-editor-menu-paste"),
                readonly,
                Box::new(edit::Paste),
            )
            .separator()
            .menu(
                tr_static!("references-editor-menu-select-all"),
                Box::new(edit::SelectAll),
            );
        owner.editor_resources(menu, pane, id, window, cx)
    })
}

impl DotDir {
    pub(crate) fn find_at(
        &mut self,
        declaration: bool,
        pane: usize,
        id: u64,
        offset: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tabs = &self.panes[pane];
        if !tabs
            .tabs
            .get(tabs.active)
            .is_some_and(|t| matches!(t.content, TabContent::Document(d) if d == id))
            || !self.documents[&id]
                .input
                .read(cx)
                .text()
                .is_char_boundary(offset)
        {
            return;
        }
        self.focus_pane(pane, window, cx);
        self.request_symbol(
            id,
            offset,
            if declaration {
                "textDocument/declaration"
            } else {
                "textDocument/references"
            },
            None,
            None,
            window,
            cx,
        );
    }

    pub(super) fn show_references(
        &mut self,
        symbol: String,
        buffer: &lsp::Buffer,
        results: Vec<lsp_types::Location>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut paths: HashMap<Location, Vec<lsp_types::Range>> = HashMap::new();
        for result in results {
            if let Some(path) = buffer.source_location(&result.uri) {
                paths.entry(path).or_default().push(result.range);
            }
        }
        let open: HashMap<_, _> = self
            .documents
            .values()
            .filter(|d| paths.contains_key(&d.path))
            .map(|d| (d.path.clone(), d.input.read(cx).text().clone()))
            .collect();
        let fs = self.filesystems.clone();
        let groups = Rc::new(RefCell::new(None));
        let id = self.id();
        let page = Page {
            id,
            search: Page::filter(id, String::new(), window, cx),
            symbol,
            text_search: None,
            groups: groups.clone(),
            collapsed: HashSet::new(),
            pending: vec![],
            selected: None,
            scroll: Default::default(),
        };
        self.install_results(page, cx);
        let load = cx.background_executor().spawn(async move {
            let mut paths: Vec<_> = paths.into_iter().collect();
            paths.sort_by_cached_key(|(path, _)| path.display());
            paths
                .into_iter()
                .map(|(path, mut ranges)| {
                    ranges.sort_by_key(|r| (r.start, r.end));
                    ranges.dedup();
                    let text = open.get(&path).cloned().or_else(|| {
                        let bytes = path.read_preview(&fs).ok()?;
                        Some(Rope::from(std::str::from_utf8(&bytes).ok()?))
                    });
                    let hits = ranges
                        .into_iter()
                        .map(|range| {
                            let (line, highlight) = text
                                .as_ref()
                                .and_then(|t| snippet(t, range))
                                .unwrap_or_else(|| {
                                    (
                                        crate::tr!(
                                            "references-show-references-column",
                                            column = range.start.character + 1
                                        ),
                                        0..0,
                                    )
                                });
                            Hit {
                                replacement: None,
                                target: Target::Text(None),
                                position: range.start,
                                line,
                                highlight,
                            }
                        })
                        .collect();
                    Group {
                        path,
                        hits,
                        revision: None,
                    }
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let rows = load.await;
            *groups.borrow_mut() = Some(rows);
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        cx.notify();
    }

    fn install_results(&mut self, page: Page, cx: &mut Context<Self>) {
        let pane = 1 - self.active;
        self.panes[pane].begin_open();
        self.panes[pane].show_file_preview(
            Tab::new(TabContent::References(Box::new(page))),
            None,
            false,
            None,
        );
        self.release_unused_documents(cx);
        self.persist(cx);
    }

    fn export_all_button(&self, id: u64, cx: &Context<Self>) -> Stateful<Div> {
        self.compact_action(
            "send-results",
            "files",
            tr_static!("references-export-all-button-send-all-results-to-temporary-panel"),
            move |this, w, cx| {
                if let Some((pane, _)) = this.tab_position(id) {
                    this.send_results_to_temp(pane, true, w, cx);
                }
            },
            cx,
        )
    }

    pub(crate) fn render_references(&self, page: &Page, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = page.id;
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .text_color(p.fg)
            .text_size(px(13.));
        if let Some(s) = &page.text_search
            && s.counting()
        {
            let count = result_count(s.names_only(), s.total.get(), s.paths.borrow().len());
            return body
                .child(self.search_controls(id, s, cx))
                .child(
                    div()
                        .p_3()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().text_size(px(20.)).child(count))
                        .when(page.has_results(), |row| {
                            row.child(self.export_all_button(id, cx))
                        }),
                )
                .child(
                    div()
                        .px_3()
                        .text_color(p.muted)
                        .child(s.summary.borrow().clone()),
                )
                .into_any_element();
        }
        let body = body.child(div().px_3().pt_2().child(Input::new(&page.search)));
        let snapshot = page.groups.borrow();
        let Some(groups) = snapshot.as_ref() else {
            return body
                .p_3()
                .child(if page.text_search.is_some() {
                    tr_static!("references-render-references-searching")
                } else {
                    tr_static!("references-render-references-loading-references")
                })
                .into_any_element();
        };
        let query = page.search.read(cx).value().to_lowercase();
        let visible: Vec<_> = groups
            .iter()
            .enumerate()
            .filter(|(_, g)| g.matches(&query))
            .collect();
        let n: usize = visible.iter().map(|(_, g)| g.hits.len()).sum();
        let names = visible
            .first()
            .is_some_and(|(_, g)| matches!(g.hits[0].target, Target::Name(_)));
        let count = result_count(names, n, visible.len());
        let all_ready =
            !groups.is_empty() && page.text_search.as_ref().is_none_or(|s| s.done.get());
        let filtered = !all_ready || visible.len() != groups.len();
        let body = body.when_some(page.text_search.as_ref(), |body, status| {
            body.child(self.search_controls(id, status, cx)).child(
                div()
                    .px_3()
                    .pt_2()
                    .text_color(p.muted)
                    .child(status.summary.borrow().clone()),
            )
        });
        // Index only file headers. Large searches can have thousands of hits per file.
        let mut headers = Vec::with_capacity(visible.len());
        let mut row_count = 0;
        for &(i, g) in &visible {
            headers.push((row_count, i));
            row_count += 1;
            if !page.collapsed.contains(&i) && !matches!(g.hits[0].target, Target::Name(_)) {
                row_count += g.hits.len();
            }
        }
        let collapse = visible.iter().any(|(i, _)| !page.collapsed.contains(i));
        let view = cx.entity();
        let scroll = page.scroll.clone();
        let page = page.clone();
        let preview = self.replacement_preview(&page, groups, cx);
        body.capture_key_down(cx.listener(move |this, event: &KeyDownEvent, w, cx| {
            let key = event.keystroke.key.as_str();
            if !matches!(key, "up" | "down") {
                return;
            }
            let Some(page) = this.reference_page(id) else {
                return;
            };
            let query = page.search.read(cx).value().to_lowercase();
            let snapshot = page.groups.borrow();
            let Some(groups) = snapshot.as_ref() else {
                return;
            };
            let rows = groups
                .iter()
                .enumerate()
                .filter(|(_, g)| g.matches(&query))
                .flat_map(|(i, g)| (0..g.hits.len()).map(move |j| (i, j)))
                .collect::<Vec<_>>();
            if rows.is_empty() {
                return;
            }
            let current = rows.iter().position(|v| Some(*v) == page.selected);
            let next = if key == "up" {
                current.map_or(rows.len() - 1, |n| n.saturating_sub(1))
            } else {
                current.map_or(0, |n| (n + 1).min(rows.len() - 1))
            };
            let (i, j) = rows[next];
            page.pending.clear();
            page.selected = Some((i, j));
            page.collapsed.remove(&i);
            let before: usize = groups[..i]
                .iter()
                .enumerate()
                .filter(|(_, g)| g.matches(&query))
                .map(|(k, g)| {
                    1 + if page.collapsed.contains(&k)
                        || matches!(g.hits[0].target, Target::Name(_))
                    {
                        0
                    } else {
                        g.hits.len()
                    }
                })
                .sum();
            page.scroll.scroll_to_item(
                before + usize::from(!matches!(groups[i].hits[0].target, Target::Name(_))) + j,
                ScrollStrategy::Nearest,
            );
            cx.notify();
            cx.stop_propagation();
            w.prevent_default();
        }))
        .child(
            div()
                .flex()
                .items_center()
                .px_3()
                .py_1()
                .gap_1()
                .text_color(p.muted)
                .child(div().flex_1().child(count))
                .when(all_ready, |bar| bar.child(self.export_all_button(id, cx)))
                .when(n > 0 && filtered, |bar| {
                    bar.child(self.compact_action(
                        "send-visible",
                        "filter",
                        tr_static!("references-render-references-send-visible-results-to-temporary-panel"),
                        move |this, w, cx| {
                            if let Some((pane, _)) = this.tab_position(id) {
                                this.send_results_to_temp(pane, false, w, cx);
                            }
                        },
                        cx,
                    ))
                })
                .when(n > 0 && !names, |bar| {
                    bar.child(
                        self.compact_icon(
                            "toggle-references",
                            if collapse {
                                "collapse-all"
                            } else {
                                "expand-all"
                            },
                            if collapse {
                                tr_static!("references-render-references-collapse-all")
                            } else {
                                tr_static!("references-render-references-expand-all")
                            },
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(page) = this.reference_page(id) {
                                page.collapsed = if collapse {
                                    (0..page.groups.borrow().as_ref().unwrap().len()).collect()
                                } else {
                                    HashSet::new()
                                };
                                cx.notify();
                            }
                        })),
                    )
                }),
        )
        .child(
            uniform_list(("references", id), row_count, move |range, _, cx| {
                view.update(cx, |this, cx| {
                    range
                        .map(|index| {
                            let (i, j) = reference_row(&headers, index);
                            let snapshot = page.groups.borrow();
                            let g = &snapshot.as_ref().unwrap()[i];
                            let name_only = matches!(g.hits[0].target, Target::Name(_));
                            let reveal = g.path.clone();
                            let hit_index = j.or(name_only.then_some(0));
                            let navigates = hit_index.is_some_and(|j| !g.previews_replacement(j));
                            let row = div()
                                .id(("reference", index))
                                .flex()
                                .items_center()
                                .gap_2()
                                .h(px(26.))
                                .px_3()
                                .cursor_pointer()
                                .overflow_hidden()
                                .hover(|s| s.bg(p.selected))
                                .when(navigates, |row| {
                                    row.on_mouse_down(MouseButton::Left, preserve_result_focus)
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some(j) = hit_index {
                                        this.visit_reference(id, i, j, window, cx);
                                    } else if let Some(page) = this.reference_page(id)
                                        && !page.collapsed.remove(&i)
                                    {
                                        page.collapsed.insert(i);
                                    }
                                    cx.notify();
                                }));
                            if let Some(j) = j {
                                let hit = &g.hits[j];
                                let style = HighlightStyle {
                                    background_color: Some(p.accent.opacity(0.22)),
                                    ..Default::default()
                                };
                                row.pl(px(32.))
                                    .when(page.selected == Some((i, j)), |s| s.bg(p.selected))
                                    .child(div().text_color(p.muted).child(match hit.target {
                                        Target::Byte(n) => format!("0x{n:X}"),
                                        Target::Name(_) => String::new(),
                                        Target::Text(_) => (hit.position.line + 1).to_string(),
                                    }))
                                    .child(
                                        div().truncate().child(
                                            StyledText::new(hit.line.clone())
                                                .with_highlights([(hit.highlight.clone(), style)]),
                                        ),
                                    )
                            } else {
                                let name = g
                                    .path
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned();
                                row.when(name_only && page.selected == Some((i, 0)), |s| {
                                    s.bg(p.selected)
                                })
                                .child(if name_only {
                                    ""
                                } else if page.collapsed.contains(&i) {
                                    "›"
                                } else {
                                    "⌄"
                                })
                                .child(this.entry_icon(
                                    &name,
                                    if g.hits[0].target == Target::Name(true) {
                                        IconKind::Folder
                                    } else {
                                        IconKind::File
                                    },
                                    16.,
                                ))
                                .child(div().text_color(p.accent).truncate().child(name))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(p.muted)
                                        .child(
                                            g.path
                                                .parent()
                                                .map(|p| text_search::breadcrumb(&p))
                                                .unwrap_or_default(),
                                        ),
                                )
                                .when(!name_only, |row| row.child(g.hits.len().to_string()))
                                .when(
                                    page.text_search.is_some(),
                                    |row| {
                                        row.child(
                                            this.compact_icon(
                                                ("reveal-match", i),
                                                "folder-opened",
                                                tr_static!("references-render-references-reveal-in-opposite-panel"),
                                            )
                                            .on_mouse_down(MouseButton::Left, preserve_result_focus)
                                            .on_click(
                                                cx.listener(move |this, _, w, cx| {
                                                    cx.stop_propagation();
                                                    if let Some((pane, _)) = this.tab_position(id) {
                                                        this.reveal_match(
                                                            1 - pane,
                                                            reveal.clone(),
                                                            false,
                                                            w,
                                                            cx,
                                                        )
                                                    }
                                                }),
                                            ),
                                        )
                                    },
                                )
                            }
                        })
                        .collect()
                })
            })
            .track_scroll(&scroll)
            .flex_1()
            .min_h_0(),
        )
        .children(preview)
        .into_any_element()
    }
    pub(crate) fn remote_result_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(key, "f3" | "f4") || self.has_dialog() {
            return false;
        }
        let pane = &self.panes[self.active];
        let Some(TabContent::References(page)) = pane.tabs.get(pane.active).map(|t| &t.content)
        else {
            return false;
        };
        if page.text_search.is_none() {
            return false;
        }
        let filter = page.search.read(cx).value().to_lowercase();
        let snapshot = page.groups.borrow();
        let Some(groups) = snapshot.as_ref() else {
            return false;
        };
        let Some((i, j)) = page
            .selected
            .filter(|(i, _)| groups.get(*i).is_some_and(|g| g.matches(&filter)))
            .or_else(|| {
                groups
                    .iter()
                    .position(|g| g.matches(&filter))
                    .map(|i| (i, 0))
            })
        else {
            return false;
        };
        let g = &groups[i];
        let Some(hit) = g.hits.get(j) else {
            return false;
        };
        if !matches!(&g.path,Location::Provider(p) if p.scheme()=="sftp") {
            return false;
        }
        let (id, path, pos, target) = (page.id, g.path.clone(), hit.position, hit.target);
        drop(snapshot);
        if let Some(page) = self.reference_page(id) {
            page.selected = Some((i, j));
            page.collapsed.remove(&i);
        }
        let dest = 1 - self.active;
        match target {
            Target::Name(true) | Target::Byte(_) => self.visit_reference(id, i, j, window, cx),
            Target::Name(false) => {
                self.open_document_into(dest, path, key == "f3", FileTab::Permanent, window, cx)
            }
            Target::Text(encoding) => self.open_position_preview(
                dest,
                path,
                Some(pos),
                PositionSource::RemoteResult {
                    encoding,
                    readonly: key == "f3",
                },
                window,
                cx,
            ),
        }
        true
    }
    fn visit_reference(
        &mut self,
        id: u64,
        i: usize,
        j: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((pane, _)) = self.tab_position(id) else {
            return;
        };
        let Some(page) = self.reference_page(id) else {
            return;
        };
        page.pending.clear();
        page.selected = Some((i, j));
        let snapshot = page.groups.borrow();
        let group = &snapshot.as_ref().unwrap()[i];
        if group.previews_replacement(j) {
            cx.notify();
            return;
        }
        let (path, pos) = (group.path.clone(), group.hits[j].position);
        let target = group.hits[j].target;
        let revision = group.revision;
        drop(snapshot);
        if let Some(revision) = revision
            && path
                .host_path()
                .and_then(|p| p.metadata().ok())
                .map(crate::archive::ArchiveRevision::from)
                != Some(revision)
        {
            self.error(
                tr_static!("references-visit-reference-the-archive-changed-or-disappeared-refresh"),
                cx,
            );
            return;
        }
        match target {
            Target::Text(encoding) => self.open_position_preview(
                1 - pane,
                path,
                Some(pos),
                PositionSource::Result(encoding),
                window,
                cx,
            ),
            Target::Byte(offset) => self.open_file_into(
                1 - pane,
                path,
                true,
                FileTab::ByteMatch(offset),
                Some(ByteViewMode::Dump),
                window,
                cx,
            ),
            Target::Name(folder) => self.reveal_match(1 - pane, path, folder, window, cx),
        }
    }
    fn reference_page(&mut self, id: u64) -> Option<&mut Page> {
        let (pane, index) = self.tab_position(id)?;
        match &mut self.panes[pane].tabs[index].content {
            TabContent::References(page) => Some(page),
            _ => None,
        }
    }
}

fn reference_row(headers: &[(usize, usize)], index: usize) -> (usize, Option<usize>) {
    let (start, group) = headers[headers.partition_point(|(row, _)| *row <= index) - 1];
    (group, (index - start).checked_sub(1))
}

#[cfg(test)]
mod tests {
    use super::{Rope, snippet};
    use lsp_types::{Position, Range};
    #[test]
    fn localized_totals() {
        let expected = match dotdir_i18n::locale() {
            "ru" => [
                "1 элемент",
                "2 элемента",
                "1\u{a0}005 результатов в 21 файле",
            ],
            "zh-CN" => ["1 项", "2 项", "21 个文件中有1,005 个结果"],
            _ => ["1 item", "2 items", "1,005 results in 21 files"],
        };
        assert_eq!(
            [
                super::result_count(true, 1, 1),
                super::result_count(true, 2, 2),
                super::result_count(false, 1005, 21)
            ],
            expected
        );
    }
    #[test]
    fn filtered_and_collapsed_groups_keep_their_original_targets() {
        let headers = [(0, 1), (1, 4), (4, 7)];
        assert_eq!(super::reference_row(&headers, 0), (1, None));
        assert_eq!(super::reference_row(&headers, 1), (4, None));
        assert_eq!(super::reference_row(&headers, 3), (4, Some(1)));
        assert_eq!(super::reference_row(&headers, 4), (7, None));
    }
    #[test]
    fn highlights_utf16_columns_after_trimming_and_clipping() {
        let text = Rope::from(format!(
            "first\r\n  {}😀target{}\r\n",
            "界".repeat(60),
            "界".repeat(120)
        ));
        let (line, span) = snippet(
            &text,
            Range::new(Position::new(1, 64), Position::new(1, 70)),
        )
        .unwrap();
        assert_eq!(&line[span], "target");
        assert!(line.ends_with('…'));
    }
    #[test]
    fn multiline_reference_highlights_first_line_and_stale_positions_fall_back() {
        let text = Rope::from("  value\nmore");
        let (line, span) =
            snippet(&text, Range::new(Position::new(0, 2), Position::new(1, 2))).unwrap();
        assert_eq!(&line[span], "value");
        assert!(snippet(&text, Range::new(Position::new(4, 0), Position::new(4, 1))).is_none());
    }
}
