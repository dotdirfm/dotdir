use super::*;
#[path = "text_search.rs"]
mod text_search;
use crate::icon_theme::IconKind;
use gpui_kit::{
    component::input::{Input, Rope},
    prelude::FluentBuilder,
};
use std::{cell::OnceCell, collections::HashSet, ops::Range};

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

struct Hit {
    position: lsp_types::Position,
    line: String,
    highlight: Range<usize>,
}
struct Group {
    path: Location,
    hits: Vec<Hit>,
}
impl Group {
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
    groups: Rc<OnceCell<Vec<Group>>>,
    collapsed: HashSet<usize>,
    selected: Option<(usize, usize)>,
}
impl Page {
    pub(crate) fn has_results(&self) -> bool {
        self.groups.get().is_some_and(|groups| !groups.is_empty())
    }
    pub(crate) fn matching_files(&self, cx: &App) -> Vec<(Location, bool)> {
        let query = self.search.read(cx).value().to_lowercase();
        self.groups
            .get()
            .into_iter()
            .flatten()
            .filter(|group| group.matches(&query))
            .map(|group| (group.path.clone(), false))
            .collect()
    }
    pub fn title(&self) -> String {
        if self.text_search.is_some() {
            return format!("Search · {}", self.symbol);
        }
        if self.symbol.is_empty() {
            "References".into()
        } else {
            format!("References · {}", self.symbol)
        }
    }
    pub fn duplicate(&self, id: u64, window: &mut Window, cx: &mut Context<DotDir>) -> Self {
        let query = self.search.read(cx).value();
        Self {
            id,
            search: Self::filter(id, query.to_string(), window, cx),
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
                .placeholder("Filter results by path")
                .default_value(query)
        });
        cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let Some(page) = this.reference_page(id) else {
                    return;
                };
                let query = page.search.read(cx).value().to_lowercase();
                if let Some(i) = page
                    .groups
                    .get()
                    .and_then(|groups| groups.iter().position(|g| g.matches(&query)))
                {
                    page.collapsed.remove(&i);
                    this.visit_reference(id, i, 0, window, cx);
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
    let start = vscode::offset_at(text, range.start)?;
    let row = range.start.line as usize;
    let end_line = text.line_end_offset(row);
    let end = if range.end.line == range.start.line {
        vscode::offset_at(text, range.end)?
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
                && !doc.saving
                && doc
                    .services
                    .buffers
                    .iter()
                    .any(|b| b.providers.borrow().formatting)
        });
        let menu = menu
            .menu_with_disabled(
                "Go to Definition",
                !caps.has_definition(),
                Box::new(edit::GoToDefinition),
            )
            .menu_with_disabled(
                "Go to Declaration",
                !has_declarations,
                Box::new(FindAt {
                    offset,
                    declaration: true,
                }),
            )
            .menu_with_disabled(
                "Find All References",
                !has_refs,
                Box::new(FindAt {
                    offset,
                    declaration: false,
                }),
            )
            .menu_with_disabled(
                "Show Code Actions",
                readonly || !caps.has_code_actions(),
                Box::new(edit::ToggleCodeActions),
            );
        let menu = if let Some(doc) = format {
            menu.separator()
                .menu_with_disabled(
                    "Format Code",
                    owner.formatter(doc, false).is_none(),
                    Box::new(FormatCode { choose: false }),
                )
                .menu("Format Code With…", Box::new(FormatCode { choose: true }))
        } else {
            menu
        };
        let menu = menu
            .separator()
            .menu_with_disabled("Cut", readonly || !caps.is_copyable(), Box::new(edit::Cut))
            .menu_with_disabled("Copy", !caps.is_copyable(), Box::new(edit::Copy))
            .menu_with_disabled("Paste", readonly, Box::new(edit::Paste))
            .separator()
            .menu("Select All", Box::new(edit::SelectAll));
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
        let groups = Rc::new(OnceCell::new());
        let id = self.id();
        let page = Page {
            id,
            search: Page::filter(id, String::new(), window, cx),
            symbol,
            text_search: None,
            groups: groups.clone(),
            collapsed: HashSet::new(),
            selected: None,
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
                                    (format!("Column {}", range.start.character + 1), 0..0)
                                });
                            Hit {
                                position: range.start,
                                line,
                                highlight,
                            }
                        })
                        .collect();
                    Group { path, hits }
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let _ = groups.set(load.await);
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        cx.notify();
    }

    fn install_results(&mut self, page: Page, cx: &mut Context<Self>) {
        let pane = 1 - self.active;
        self.open_request[pane] += 1;
        self.panes[pane].show_file_preview(
            Tab::new(TabContent::References(Box::new(page))),
            None,
            false,
            None,
        );
        self.release_unused_documents(cx);
        self.persist(cx);
    }

    pub(crate) fn render_references(&self, page: &Page, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = page.id;
        let body = div()
            .child(div().px_3().pt_2().child(Input::new(&page.search)))
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .text_color(p.fg)
            .text_size(px(13.));
        let Some(groups) = page.groups.get() else {
            return body
                .p_3()
                .child(if page.text_search.is_some() {
                    "Searching…"
                } else {
                    "Loading references…"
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
        let count = format!(
            "{} result{} in {} file{}",
            n,
            if n == 1 { "" } else { "s" },
            visible.len(),
            if visible.len() == 1 { "" } else { "s" }
        );
        let body = body.when_some(page.text_search.as_ref(), |body, status| {
            body.child(
                div()
                    .px_3()
                    .pt_2()
                    .text_color(p.secondary)
                    .child(status.summary.borrow().clone()),
            )
        });
        // Index only file headers. Large searches can have thousands of hits per file.
        let mut headers = Vec::with_capacity(visible.len());
        let mut row_count = 0;
        for &(i, g) in &visible {
            headers.push((row_count, i));
            row_count += 1;
            if !page.collapsed.contains(&i) {
                row_count += g.hits.len();
            }
        }
        let collapse = visible.iter().any(|(i, _)| !page.collapsed.contains(i));
        let view = cx.entity();
        let page = page.clone();
        body.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px_3()
                .py_2()
                .text_color(p.secondary)
                .child(count)
                .when(n > 0, |bar| {
                    bar.child(
                        div()
                            .id("send-results")
                            .cursor_pointer()
                            .text_color(p.accent)
                            .child("Send to Temporary Panel")
                            .on_click(cx.listener(move |this, _, w, cx| {
                                if let Some((pane, _)) = this.tab_position(id) {
                                    this.focus_pane(pane, w, cx);
                                    this.run("temp-send", w, cx);
                                }
                            })),
                    )
                })
                .when(n > 0, |bar| {
                    bar.child(
                        div()
                            .id("toggle-references")
                            .cursor_pointer()
                            .text_color(p.accent)
                            .child(if collapse {
                                "Collapse all"
                            } else {
                                "Expand all"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(page) = this.reference_page(id) {
                                    page.collapsed = if collapse {
                                        (0..page.groups.get().unwrap().len()).collect()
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
                            let g = &page.groups.get().unwrap()[i];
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
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some(j) = j {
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
                                    .child(
                                        div()
                                            .text_color(p.muted)
                                            .child((hit.position.line + 1).to_string()),
                                    )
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
                                row.child(if page.collapsed.contains(&i) {
                                    "›"
                                } else {
                                    "⌄"
                                })
                                .child(this.entry_icon(&name, IconKind::File, 16.))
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
                                                .map(|p| p.display())
                                                .unwrap_or_default(),
                                        ),
                                )
                                .child(g.hits.len().to_string())
                            }
                        })
                        .collect()
                })
            })
            .flex_1()
            .min_h_0(),
        )
        .into_any_element()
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
        page.selected = Some((i, j));
        let group = &page.groups.get().unwrap()[i];
        let (path, pos) = (group.path.clone(), group.hits[j].position);
        self.open_definition_preview(1 - pane, path, Some(pos), window, cx);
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
