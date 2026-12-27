use super::*;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use std::cell::Cell;
#[path = "search_engine.rs"]
mod engine;
use engine::{ENCODINGS, MODES, Options, Query};

pub(super) struct Status {
    cancel: CancelToken,
    pub(super) done: Cell<bool>,
    pub(super) total: Cell<usize>,
    pub(super) paths: RefCell<Vec<(Location, bool)>>,
    pub(super) summary: RefCell<String>,
    errors: RefCell<Vec<String>>,
    expanded: Cell<bool>,
    query: Arc<Query>,
}
impl Status {
    pub(super) fn counting(&self) -> bool {
        self.query.counting()
    }
    pub(super) fn names_only(&self) -> bool {
        self.query.names_only()
    }
}
impl Drop for Status {
    fn drop(&mut self) {
        self.cancel.cancel()
    }
}
pub(crate) fn breadcrumb(path: &Location) -> String {
    match path {
        Location::Archive { member, .. } => format!(
            "{} → {}",
            breadcrumb(path.archive_source().unwrap()),
            member.display()
        ),
        _ => path.input_path(),
    }
}
pub(crate) struct Form {
    pub(crate) replace: bool,
    replacement: Entity<InputState>,
    mask: Entity<InputState>,
    exclude: Entity<InputState>,
    options: Options,
    selected: bool,
    error: String,
}
impl Form {
    pub fn new(
        workspace: &Workspace,
        show_hidden: bool,
        window: &mut Window,
        cx: &mut Context<DotDir>,
    ) -> Self {
        let mut options: Options = workspace
            .find_options()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| Options {
                hidden: !show_hidden,
                ..Default::default()
            });
        options.mode = options.mode.min(MODES.len() - 1);
        options.encoding = options.encoding.min(ENCODINGS.len() - 1);
        Self {
            replace: false,
            replacement: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(tr_static!("text-search-new-leave-empty-to-delete-matches"))
            }),
            mask: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(tr_static!("text-search-new-or-rs-src-toml"))
            }),
            exclude: cx
                .new(|cx| InputState::new(window, cx).default_value(options.exclude.clone())),
            options,
            selected: false,
            error: String::new(),
        }
    }
}
impl DotDir {
    fn find_root(&self) -> Location {
        let location = self.pane_location(self.active);
        if location.archive_source().is_some()
            || matches!(&location, Location::Provider(p) if p.scheme()=="sftp")
        {
            location
        } else {
            self.search_root().into()
        }
    }
    fn selected_roots(&self) -> Vec<Location> {
        self.directory(self.active)
            .map(|d| {
                d.selected()
                    .into_iter()
                    .filter(|e| e.directory)
                    .map(|e| e.path)
                    .collect()
            })
            .unwrap_or_default()
    }
    pub(in crate::app) fn init_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let root = self.find_root();
        if self.find.replace && self.find.options.mode == 2 {
            self.find.options.mode = 0;
        }
        self.find.error.clear();
        self.find.selected = false;
        self.path_input = Some(PathInput::new(
            PathMode::Directory,
            "find",
            root.clone(),
            Some(&root),
            &self.workspace.path_history("find"),
        ));
        self.dialog_input
            .update(cx, |s, cx| s.set_value(root.input_path(), w, cx));
        self.find.mask.update(cx, |s, cx| s.focus(w, cx));
    }
    fn find_fields(&self) -> [Entity<InputState>; 3] {
        [
            self.find.mask.clone(),
            self.search_content.clone(),
            self.find.exclude.clone(),
        ]
    }
    fn save_find(&mut self, cx: &mut Context<Self>) {
        self.find.options.exclude = self.find.exclude.read(cx).value().to_string();
        if let Err(e) = serde_json::to_string(&self.find.options)
            .map_err(anyhow::Error::from)
            .and_then(|s| self.workspace.save_find_options(&s))
        {
            self.error(e, cx)
        }
    }
    pub(crate) fn reset_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.find
            .replacement
            .update(cx, |s, cx| s.set_value("", w, cx));
        let old = std::mem::take(&mut self.find.options);
        self.find.options.histories = old.histories;
        self.find.options.hidden = !self.settings.show_hidden;
        for (field, value) in self.find_fields().into_iter().zip([
            String::new(),
            String::new(),
            self.find.options.exclude.clone(),
        ]) {
            field.update(cx, |s, cx| s.set_value(value, w, cx));
        }
        self.init_find(w, cx);
        self.save_find(cx);
        cx.notify();
    }
    pub(crate) fn find_key(
        &mut self,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        for (i, field) in self.find_fields().into_iter().enumerate() {
            if !field.read(cx).focus_handle(cx).is_focused(w) {
                continue;
            }
            let value = field.read(cx).value().to_string();
            let history = &mut self.find.options.histories[i];
            let pos = history.iter().position(|v| *v == value);
            let next = match k.key.as_str() {
                "up" => pos.map_or(0, |p| (p + 1).min(history.len().saturating_sub(1))),
                "down" => pos.unwrap_or(0).wrapping_sub(1),
                "delete" | "backspace" if k.modifiers.shift && pos.is_some() => {
                    let p = pos.unwrap();
                    history.remove(p);
                    p
                }
                _ => return false,
            };
            let next = history.get(next).cloned().unwrap_or_default();
            field.update(cx, |s, cx| s.set_value(next, w, cx));
            self.save_find(cx);
            return true;
        }
        false
    }
    pub(crate) fn find_form(&self, w: &Window, cx: &Context<Self>) -> AnyElement {
        let o = &self.find.options;
        let p = self.palette;
        let selected = self.selected_roots();
        let scopes = search_scopes(
            self.find_root(),
            self.browser(self.active).map(|b| b.columns[0].path.clone()),
            self.directory(1 - self.active).map(|d| d.path.clone()),
            !selected.is_empty(),
        );
        let value = self.dialog_input.read(cx).value();
        let current = scopes
            .iter()
            .find(|(_, path)| match path {
                None => self.find.selected,
                Some(path) => !self.find.selected && path.input_path() == value.as_ref(),
            })
            .map(|(name, _)| *name);
        let track = |id: &'static str| {
            let owner = cx.weak_entity();
            move |open: &bool, _: &mut Window, cx: &mut App| {
                let _ = owner.update(cx, |this, cx| {
                    if *open {
                        this.modal_dropdown_open = Some(id);
                        this.close_path_suggestions(cx);
                    } else if this.modal_dropdown_open == Some(id) {
                        this.modal_dropdown_open = None;
                    }
                    cx.notify()
                });
            }
        };
        let owner = cx.weak_entity();
        let scope = self
            .dropdown_button("find-scope", cx)
            .label(current.unwrap_or(tr_static!("text-search-find-form-custom-path")))
            .dropdown_menu(move |mut m, _, _| {
                for (label, path) in scopes.clone() {
                    let owner = owner.clone();
                    m = m.item(
                        PopupMenuItem::new(label)
                            .checked(current == Some(label))
                            .on_click(move |_, w, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.find.selected = path.is_none();
                                    this.find.error.clear();
                                    if let Some(path) = &path {
                                        this.path_input = Some(PathInput::new(
                                            PathMode::Directory,
                                            "find",
                                            this.find_root(),
                                            Some(path),
                                            &this.workspace.path_history("find"),
                                        ));
                                        this.dialog_input.update(cx, |s, cx| {
                                            s.set_value(path.input_path(), w, cx)
                                        });
                                    }
                                    cx.notify()
                                });
                            }),
                    );
                }
                m
            })
            .on_open_change(track("find-scope"));
        let owner = cx.weak_entity();
        let selected_encoding = o.encoding;
        let encoding = self
            .dropdown_button("find-encoding", cx)
            .label(ENCODINGS[o.encoding])
            .dropdown_menu(move |mut m, _, _| {
                for (i, &label) in ENCODINGS.iter().enumerate() {
                    let owner = owner.clone();
                    let checked = selected_encoding == i;
                    m = m.item(PopupMenuItem::new(label).checked(checked).on_click(
                        move |_, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.find.options.encoding = i;
                                this.find.error.clear();
                                cx.notify()
                            });
                        },
                    ));
                }
                m
            })
            .on_open_change(track("find-encoding"));
        let mask_help: &str = tr_static!("text-search-mask-help-separate-masks-with-or");
        let exclude_help: &str =
            tr_static!("text-search-exclude-help-use-masks-such-as-target-log-or");
        let content_help: &str =
            tr_static!("text-search-content-help-leave-empty-to-search-by-name");
        let replacement_help: &str = tr_static!("replace-help");
        let hint = |id: &'static str, title: &'static str, help: &'static str| {
            div().flex().items_center().gap_1().child(title).child(
                div()
                    .id(id)
                    .aria_label(help)
                    .size(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(p.muted)
                    .hover(move |s| s.text_color(p.fg))
                    .children(prompt_ui::glyph("info"))
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(help)
                            .max_w(px(320.))
                            .build(w, cx)
                    }),
            )
        };
        let toggle =
            |icon: &'static str, label: &'static str, active: bool, change: fn(&mut Form)| {
                self.compact_icon(label, icon, label)
                    .aria_selected(active)
                    .size(px(20.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(p.accent.opacity(if active { 0.30 } else { 0. }))
                    .text_color(if active { p.accent } else { p.muted })
                    .when(active, |v| v.bg(p.accent.opacity(0.11)))
                    .on_mouse_down(MouseButton::Left, |_, w, cx| {
                        w.prevent_default();
                        cx.stop_propagation()
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        change(&mut this.find);
                        this.find.error.clear();
                        cx.stop_propagation();
                        cx.notify()
                    }))
            };
        macro_rules! check {
            ($field:ident,$label:expr) => {
                self.dialog_checkbox(
                    stringify!($field),
                    $label,
                    o.$field,
                    |this, v, _, cx| {
                        this.find.options.$field = v;
                        cx.notify()
                    },
                    cx,
                )
            };
        }
        let col = || div().flex().flex_col().flex_1().min_w_0().gap_2();
        // Leave four pixels between the last toggle and the input edge.
        let toggles = || div().flex().items_center().gap(px(2.)).mr(px(-6.));
        let names = col()
            .child(hint(
                "mask-help",
                tr_static!("text-search-find-form-file-masks"),
                mask_help,
            ))
            .child(
                Input::new(&self.find.mask).suffix(
                    toggles()
                        .child(toggle(
                            "case-sensitive",
                            tr_static!("text-search-find-form-match-case-in-names"),
                            o.names_case,
                            |f| f.options.names_case ^= true,
                        ))
                        .child(toggle(
                            "quote",
                            tr_static!("text-search-find-form-treat-file-names-literally"),
                            o.literal_names,
                            |f| f.options.literal_names ^= true,
                        )),
                ),
            )
            .child(hint(
                "exclude-help",
                tr_static!("text-search-find-form-exclude-paths"),
                exclude_help,
            ))
            .child(Input::new(&self.find.exclude))
            .child(check!(
                recursive,
                tr_static!("text-search-find-form-include-subfolders")
            ))
            .child(check!(
                archives,
                tr_static!("text-search-find-form-search-in-archives")
            ))
            .child(check!(
                links,
                tr_static!("text-search-find-form-follow-symbolic-links")
            ))
            .child(check!(
                hidden,
                tr_static!("text-search-find-form-skip-hidden-entries")
            ))
            .child(check!(
                ignores,
                tr_static!("text-search-find-form-respect-ignore-files")
            ));
        let empty = self.search_content.read(cx).value().is_empty();
        let mut actions = toggles();
        if o.mode != 2 {
            actions = actions
                .child(toggle(
                    "case-sensitive",
                    tr_static!("text-search-find-form-match-case-in-text"),
                    o.text_case,
                    |f| f.options.text_case ^= true,
                ))
                .child(toggle(
                    "whole-word",
                    tr_static!("text-search-find-form-whole-words"),
                    o.words,
                    |f| f.options.words ^= true,
                ));
        }
        actions = actions
            .child(toggle(
                "regex",
                tr_static!("text-search-find-form-regular-expression-use-r-n-for-line"),
                o.mode == 1,
                |f| f.options.mode = if f.options.mode == 1 { 0 } else { 1 },
            ))
            .child(toggle(
                "file-binary",
                tr_static!("text-search-find-form-search-for-hex-bytes-e-g-00"),
                o.mode == 2,
                |f| {
                    f.options.mode = if f.options.mode == 2 { 0 } else { 2 };
                    f.replace = false
                },
            ));
        let mut body = col()
            .child(hint(
                "content-help",
                tr_static!("text-search-find-form-containing-optional"),
                content_help,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.search_content).suffix(actions)),
                    )
                    .when(o.mode != 2, |v| {
                        v.child(toggle(
                            "replace",
                            tr_static!("text-search-find-form-show-replacement-field"),
                            self.find.replace,
                            |f| f.replace ^= true,
                        ))
                    }),
            );
        if self.find.replace {
            body = body
                .child(hint(
                    "replacement-help",
                    tr_static!("text-search-find-form-replace-with"),
                    replacement_help,
                ))
                .child(
                    Input::new(&self.find.replacement).suffix(toggles().child(toggle(
                        "preserve-case",
                        tr_static!("text-search-find-form-preserve-case"),
                        o.preserve_case,
                        |f| f.options.preserve_case ^= true,
                    ))),
                );
        }
        if empty {
            body = body.child(check!(
                folders,
                tr_static!("text-search-find-form-include-matching-folders")
            ))
        } else {
            if o.mode != 2 {
                body = body
                    .child(tr_static!("text-search-find-form-encoding"))
                    .child(encoding)
            }
            body = body.child(check!(
                first,
                tr_static!("text-search-find-form-first-match-per-file")
            ));
        }
        let root = if self.find.selected {
            div().flex_1().child(
                selected
                    .iter()
                    .map(breadcrumb)
                    .collect::<Vec<_>>()
                    .join(", "),
            )
        } else {
            div()
                .flex_1()
                .min_w_0()
                .child(self.render_path_input(Input::new(&self.dialog_input), cx))
        };
        let fields = div()
            .flex()
            .gap_4()
            .when(w.viewport_size().width < px(580.), |v| v.flex_col())
            .child(names)
            .child(body);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(tr_static!("text-search-find-form-start-in"))
                    .child(scope)
                    .child(root),
            )
            .child(fields)
            .when(!self.find.replace, |v| {
                v.child(check!(
                    count_only,
                    tr_static!("text-search-find-form-count-only")
                ))
            })
            .when(!self.find.error.is_empty(), |v| {
                v.child(div().text_color(p.error).child(self.find.error.clone()))
            })
            .into_any_element()
    }
    fn query(&self, cx: &App) -> anyhow::Result<Query> {
        let roots = if self.find.selected {
            self.selected_roots()
        } else {
            let value = self.dialog_input.read(cx).value();
            let root = self.find_root();
            if value.as_ref() == root.input_path() {
                vec![root]
            } else {
                let value = crate::path_input::expand_variables(value.trim());
                let path = self
                    .path_input
                    .as_ref()
                    .context("Missing start folder")?
                    .resolve(&value)?;
                vec![if path.local().is_some()
                    && value.contains("!/")
                    && !path.local().unwrap().exists()
                {
                    self.bookmark_location(&value)?
                } else {
                    path
                }]
            }
        };
        let mut o = self.find.options.clone();
        o.exclude = self.find.exclude.read(cx).value().to_string();
        o.histories = Default::default();
        let regex = o.mode == 1;
        let mut q = Query::new(
            roots,
            &self.find.mask.read(cx).value(),
            &self.search_content.read(cx).value(),
            o,
        )?;
        if self.find.replace {
            anyhow::ensure!(
                !q.roots.iter().any(|r| matches!(r, Location::Provider(_))),
                tr_static!("search-remote-no-replace")
            );
            anyhow::ensure!(
                !self.search_content.read(cx).value().is_empty() && self.find.options.mode != 2,
                "Replacement requires a text or regular expression search"
            );
            let raw = self.find.replacement.read(cx).value().to_string();
            q.replacement = Some(if regex {
                let mut out = String::new();
                let mut chars = raw.chars();
                while let Some(c) = chars.next() {
                    if c == '\\' {
                        match chars.next() {
                            Some('n') => out.push('\n'),
                            Some('r') => out.push('\r'),
                            Some('t') => out.push('\t'),
                            Some('\\') => out.push('\\'),
                            Some(c) => {
                                out.push('\\');
                                out.push(c)
                            }
                            None => out.push('\\'),
                        }
                    } else {
                        out.push(c)
                    }
                }
                out
            } else {
                raw
            });
        }
        Ok(q)
    }
    pub(crate) fn begin_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let q = match self.query(cx) {
            Ok(q) => q,
            Err(e) => {
                self.find.error = format!("{e:#}");
                cx.notify();
                return;
            }
        };
        for (i, field) in self.find_fields().into_iter().enumerate() {
            let value = field.read(cx).value().to_string();
            if !value.is_empty() {
                let h = &mut self.find.options.histories[i];
                h.retain(|v| *v != value);
                h.insert(0, value);
                h.truncate(40)
            }
        }
        self.save_find(cx);
        self.workspace.update_path_history(|h| {
            for root in &q.roots {
                h.record("find", root, true)
            }
        });
        self.dismiss(w, cx);
        let id = self.id();
        let query = Arc::new(q);
        let groups = Rc::new(RefCell::new(Some(vec![])));
        let status = Self::search_status(query);
        let page = Page {
            id,
            symbol: if status.query.replacement.is_some() {
                crate::tr!(
                    "text-search-begin-search-replace",
                    query = status.query.label.to_string()
                )
            } else {
                status.query.label.clone()
            },
            text_search: Some(status.clone()),
            search: Page::filter(id, String::new(), w, cx),
            groups: groups.clone(),
            collapsed: HashSet::new(),
            pending: vec![],
            selected: None,
            scroll: Default::default(),
        };
        self.install_results(page, cx);
        self.collect_search(status, groups, cx)
    }
    fn search_status(query: Arc<Query>) -> Rc<Status> {
        Rc::new(Status {
            query,
            cancel: CancelToken::new(),
            done: Cell::new(false),
            total: Default::default(),
            paths: Default::default(),
            summary: RefCell::new(tr_static!("text-search-search-status-searching").into()),
            errors: Default::default(),
            expanded: Cell::new(false),
        })
    }
    fn collect_search(
        &self,
        status: Rc<Status>,
        groups: Rc<RefCell<Option<Vec<Group>>>>,
        cx: &mut Context<Self>,
    ) {
        // A viewer and a dirty editor can refer to the same file.
        let mut open = HashMap::new();
        for doc in self.documents.values() {
            if doc.dirty() || !open.contains_key(&doc.path) {
                open.insert(doc.path.clone(), doc.input.read(cx).text().clone());
            }
        }
        let fs = self.filesystems.clone();
        let query = status.query.clone();
        let cancel = status.cancel.clone();
        let weak = Rc::downgrade(&status);
        let (tx, rx) = async_channel::bounded(4);
        cx.background_executor()
            .spawn(async move {
                let _awake = crate::power::file_operation();
                engine::run(&query, fs, open, cancel, tx)
            })
            .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(batch) = rx.recv().await {
                let Some(status) = weak.upgrade() else { break };
                groups.borrow_mut().as_mut().unwrap().extend(batch.groups);
                status.total.set(batch.total);
                status.paths.borrow_mut().extend(batch.paths);
                *status.summary.borrow_mut() = batch.summary;
                *status.errors.borrow_mut() = batch.errors;
                status.done.set(batch.done);
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    pub(in crate::app) fn stop_visible_search(&self, cx: &mut Context<Self>) -> bool {
        for i in [self.active, 1 - self.active] {
            let p = &self.panes[i];
            if self.pane_visible(i)
                && let TabContent::References(page) = &p.tabs[p.active].content
                && let Some(s) = &page.text_search
                && !s.done.get()
                && !s.cancel.is_cancelled()
            {
                s.cancel.cancel();
                cx.notify();
                return true;
            }
        }
        false
    }
    pub(super) fn search_controls(&self, id: u64, s: &Rc<Status>, cx: &Context<Self>) -> Div {
        let mut bar = div().px_3().pt_2().flex().items_center().gap_2().child(
            div().flex_1().truncate().child(
                s.query
                    .roots
                    .iter()
                    .map(breadcrumb)
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        );
        if !s.errors.borrow().is_empty() {
            bar = bar.child(self.compact_action(
                "find-details",
                "warning",
                tr_static!("text-search-search-controls-skipped"),
                move |this, _, cx| {
                    if let Some(page) = this.reference_page(id)
                        && let Some(s) = &page.text_search
                    {
                        s.expanded.set(!s.expanded.get());
                        cx.notify()
                    }
                },
                cx,
            ))
        }
        bar = bar.child(self.compact_action(
            "find-control",
            if s.done.get() {
                "refresh"
            } else {
                "search-stop"
            },
            if s.done.get() {
                tr_static!("text-search-search-controls-refresh")
            } else {
                tr_static!("text-search-search-controls-stop")
            },
            move |this, _, cx| {
                let Some(page) = this.reference_page(id) else {
                    return;
                };
                let Some(old) = &page.text_search else { return };
                if !old.done.get() {
                    old.cancel.cancel();
                    return;
                }
                this.refresh_search(id, cx)
            },
            cx,
        ));
        div().child(bar).when(s.expanded.get(), |v| {
            v.child(
                div()
                    .id("find-errors")
                    .max_h(px(110.))
                    .overflow_y_scroll()
                    .child(s.errors.borrow().join("\n")),
            )
        })
    }
    fn refresh_search(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(page) = self.reference_page(id) else {
            return;
        };
        let old = page.text_search.as_ref().unwrap();
        let status = Self::search_status(old.query.clone());
        page.text_search = Some(status.clone());
        page.pending.clear();
        page.selected = None;
        page.collapsed.clear();
        page.groups = Rc::new(RefCell::new(Some(vec![])));
        let groups = page.groups.clone();
        self.collect_search(status, groups, cx);
        cx.notify();
    }
    pub(super) fn reveal_match(
        &mut self,
        pane: usize,
        path: Location,
        folder: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dir) = (if folder {
            Some(path.clone())
        } else {
            path.parent()
        }) else {
            return;
        };
        if self.directory(pane).is_none() {
            self.open_directory_tab(pane, dir, w, cx)
        } else {
            self.navigate(pane, dir, w, cx)
        }
        if !folder && let Some(d) = self.directory_mut(pane) {
            d.restore_name = Some(path.label());
            if let Some(i) = d.entries.iter().position(|e| e.path == path) {
                d.cursor = i;
            }
            let id = d.id;
            self.reload(id)
        }
    }
}

impl DotDir {
    pub(super) fn replacement_preview(
        &self,
        page: &Page,
        groups: &[Group],
        cx: &Context<Self>,
    ) -> Option<Div> {
        let s = page.text_search.as_ref()?;
        s.query.replacement.as_ref()?;
        let id = page.id;
        let p = self.palette;
        let mut box_ = div()
            .flex_none()
            .border_t_1()
            .border_color(p.muted)
            .p_3()
            .flex()
            .flex_col()
            .gap_2();
        let filter = page.search.read(cx).value().to_lowercase();
        let editable = |g: &Group, h: &Hit| {
            g.path.local().is_some() && h.target == Target::Text(None) && h.replacement.is_some()
        };
        let selected = page.selected.filter(|(i, _)| groups[*i].matches(&filter));
        if let Some((i, j)) = selected {
            let g = &groups[i];
            let h = &g.hits[j];
            let r = h.replacement.as_ref()?;
            box_ = box_
                .child(crate::tr!(
                    "text-search-replacement-preview-line",
                    path = g.path.input_path().to_string(),
                    lineNumber = h.position.line + 1
                ))
                .child(
                    div()
                        .id("replace-diff")
                        .max_h(px(180.))
                        .overflow_y_scroll()
                        .child(div().text_color(p.error).child(format!("− {}", r.before)))
                        .child(
                            div()
                                .text_color(p.git.added)
                                .child(format!("+ {}", r.after)),
                        ),
                );
            if !editable(g, h) {
                box_ = box_.child(tr_static!(
                    "text-search-replacement-preview-read-only-match"
                ))
            }
        } else {
            box_ = box_.child(tr_static!(
                "text-search-replacement-preview-select-a-match-to-preview-the"
            ))
        }
        if !s.done.get() {
            return Some(box_);
        }
        let mut buttons = div().flex().items_center().flex_wrap().gap_1();
        if !page.pending.is_empty() {
            let n = page.pending.len();
            buttons = buttons
                .child(crate::tr!(
                    "text-search-replacement-preview-apply-replacements-closed-files-will-be",
                    n = n
                ))
                .child(self.primary_button(
                    "apply-replacements",
                    tr_static!("text-search-replacement-preview-apply"),
                    move |this, w, cx| this.apply_replacements(id, w, cx),
                    cx,
                ))
                .child(self.button(
                    "cancel-replacements",
                    tr_static!("text-search-replacement-preview-cancel"),
                    move |this, _, cx| {
                        if let Some(page) = this.reference_page(id) {
                            page.pending.clear();
                            cx.notify()
                        }
                    },
                    cx,
                ));
        } else {
            let mut all = vec![];
            let mut file = vec![];
            let mut one = vec![];
            for (i, g) in groups
                .iter()
                .enumerate()
                .filter(|(_, g)| g.matches(&filter))
            {
                for (j, h) in g.hits.iter().enumerate() {
                    if editable(g, h) {
                        all.push((i, j));
                        if selected.is_some_and(|x| x.0 == i) {
                            file.push((i, j))
                        }
                        if selected == Some((i, j)) {
                            one.push((i, j))
                        }
                    }
                }
            }
            for (key, icon, label, targets) in [
                (
                    "replace-one",
                    "replace",
                    tr_static!("text-search-replacement-preview-replace-this-match"),
                    one,
                ),
                (
                    "replace-file",
                    "file",
                    tr_static!(
                        "text-search-replacement-preview-replace-listed-matches-in-this-file"
                    ),
                    file,
                ),
                (
                    "replace-all",
                    "replace-all",
                    tr_static!(
                        "text-search-replacement-preview-replace-all-listed-editable-matches"
                    ),
                    all,
                ),
            ] {
                if targets.is_empty() {
                    continue;
                }
                buttons = buttons.child(self.compact_action(
                    key,
                    icon,
                    label,
                    move |this, w, cx| {
                        if let Some(page) = this.reference_page(id) {
                            page.pending = targets.clone();
                            if key == "replace-one" {
                                this.apply_replacements(id, w, cx)
                            }
                            cx.notify()
                        }
                    },
                    cx,
                ))
            }
        }
        Some(box_.child(buttons))
    }
    fn apply_replacements(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.reference_page(id) else {
            return;
        };
        let result = (|| -> anyhow::Result<_> {
            let snapshot = page.groups.borrow();
            let groups = snapshot.as_ref().unwrap();
            let mut files = std::collections::BTreeMap::new();
            for (i, j) in std::mem::take(&mut page.pending) {
                let g = &groups[i];
                let h = &g.hits[j];
                anyhow::ensure!(h.target == Target::Text(None), "Read-only match");
                let path = g
                    .path
                    .local()
                    .ok_or_else(|| anyhow::anyhow!("Not a local file"))?;
                let uri = url::Url::from_file_path(path)
                    .map_err(|_| anyhow::anyhow!("Invalid path"))?
                    .as_str()
                    .parse()?;
                let r = h.replacement.as_ref().unwrap();
                files
                    .entry(i)
                    .or_insert_with(|| crate::extension_adapter::WorkspaceTextEdit {
                        uri,
                        digest: r.digest,
                        edits: vec![],
                    })
                    .edits
                    .push(r.edit.clone());
            }
            Ok(files.into_values().collect())
        })();
        let finished = move |view: &mut Self,
                             result: anyhow::Result<usize>,
                             cx: &mut Context<Self>| match result {
            Ok(_) => view.refresh_search(id, cx),
            Err(e) => view.error(
                crate::tr!(
                    "text-search-apply-replacements-replacement-failed-refresh-the-results",
                    e = format!("{e:#}")
                ),
                cx,
            ),
        };
        match result {
            Ok(files) => self.edit_text(files, w, cx, finished),
            Err(e) => finished(self, Err(e), cx),
        }
    }
}

fn search_scopes(
    root: Location,
    panel: Option<Location>,
    opposite: Option<Location>,
    selected: bool,
) -> Vec<(&'static str, Option<Location>)> {
    let mut scopes = vec![(
        tr_static!("text-search-search-scopes-current-folder"),
        Some(root.clone()),
    )];
    for (label, path) in [
        (tr_static!("text-search-search-scopes-panel-root"), panel),
        (
            tr_static!("text-search-search-scopes-parent-folder"),
            root.parent(),
        ),
        (
            tr_static!("text-search-search-scopes-opposite-panel"),
            opposite,
        ),
    ] {
        if let Some(path) = path
            && !matches!(&path, Location::Provider(p) if p.scheme()!="sftp" || p.mount_root().is_none())
            && !scopes.iter().any(|(_, v)| v.as_ref() == Some(&path))
        {
            scopes.push((label, Some(path)));
        }
    }
    if selected {
        scopes.push((
            tr_static!("text-search-search-scopes-selected-folders"),
            None,
        ))
    }

    scopes
}
#[cfg(test)]
#[::core::prelude::v1::test]
fn scopes_offer_distinct_destinations_and_keep_selection() {
    let root = Location::Local(PathBuf::from("project/src"));
    let scopes = search_scopes(root.clone(), Some(root.clone()), root.parent(), true);
    assert_eq!(
        scopes,
        vec![
            (
                tr_static!("text-search-search-scopes-current-folder"),
                Some(root.clone())
            ),
            (
                tr_static!("text-search-search-scopes-parent-folder"),
                root.parent()
            ),
            (
                tr_static!("text-search-search-scopes-selected-folders"),
                None
            )
        ]
    );
    let other = Location::Local(PathBuf::from("other"));
    let scopes = search_scopes(root, None, Some(other.clone()), false);
    assert_eq!(
        scopes.last(),
        Some(&(
            tr_static!("text-search-search-scopes-opposite-panel"),
            Some(other)
        ))
    );
}
