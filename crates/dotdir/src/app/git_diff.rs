use super::source_control::label;
use super::*;
use crate::git_client::{Comparison, Line, Report};
use gpui_kit::component::input::Input;

type Response = std::result::Result<Arc<Report>, String>;

#[derive(Clone, PartialEq, Eq)]
enum Query {
    Git(Comparison),
    Files([compare_files::Input; 2]),
}

pub(crate) struct Page {
    pub id: u64,
    pub root: PathBuf,
    query: Query,
    base: Entity<InputState>,
    target: Entity<InputState>,
    result: Option<Response>,
    pending: Option<mpsc::Receiver<(Option<Response>, Duration)>>,
    next: Option<Instant>,
    scroll: UniformListScrollHandle,
    stop: usize,
    history: Vec<(String, String)>,
}

impl Page {
    fn new(id: u64, root: PathBuf, query: Query, w: &mut Window, cx: &mut App) -> Self {
        let (base, target) = match &query {
            Query::Git(Comparison::Revisions { base, target }) => (base.clone(), target.clone()),
            _ => Default::default(),
        };
        Self {
            id,
            root,
            query,
            base: cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(tr_static!("git-diff-new-first-parent"))
                    .default_value(base)
            }),
            target: cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(tr_static!("git-diff-new-commit-branch-or-tag"))
                    .default_value(target)
            }),
            result: None,
            pending: None,
            next: None,
            scroll: UniformListScrollHandle::new(),
            stop: 0,
            history: vec![],
        }
    }
    pub fn duplicate(&self, id: u64, w: &mut Window, cx: &mut App) -> Self {
        Self::new(id, self.root.clone(), self.query.clone(), w, cx)
    }
    pub fn title(&self) -> String {
        match &self.query {
            Query::Files(_) => tr_static!("compare-title").into(),
            Query::Git(Comparison::Working(p)) => {
                crate::tr!("git-diff-title-changes", name = (label(p)).to_string())
            }
            Query::Git(Comparison::Staged { path, .. }) => {
                crate::tr!("git-diff-title-staged", name = (label(path)).to_string())
            }
            Query::Git(Comparison::Revisions { target, .. }) => {
                let short = if target.len() == 40 && target.bytes().all(|b| b.is_ascii_hexdigit()) {
                    &target[..8]
                } else {
                    target
                };
                crate::tr!("git-diff-title-history", short = short.to_string())
            }
        }
    }
    fn refresh(&mut self) {
        // Drop the old receiver so a late result cannot replace a newer comparison.
        self.pending = None;
        self.next = None;
    }
    fn poll(&mut self, cx: &Context<DotDir>) -> bool {
        if let Some(rx) = &self.pending {
            let (result, elapsed) = match rx.try_recv() {
                Ok(value) => value,
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(_) => (
                    Some(Err(tr_static!(
                        "git-diff-poll-git-comparison-worker-stopped"
                    )
                    .into())),
                    Duration::ZERO,
                ),
            };
            self.pending = None;
            self.next = Some(
                Instant::now()
                    + (elapsed * 10).clamp(Duration::from_secs(2), Duration::from_secs(60)),
            );
            let Some(result) = result else {
                return false;
            };
            let count = result.as_ref().map_or(0, |r| r.stops.len());
            self.stop = self.stop.min(count.saturating_sub(1));
            self.result = Some(result);
            return true;
        }
        if self.next.is_some_and(|t| {
            matches!(
                self.query,
                Query::Files(_) | Query::Git(Comparison::Revisions { .. })
            ) || Instant::now() < t
        }) {
            return false;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let root = self.root.clone();
        let query = self.query.clone();
        let previous = self.result.clone();
        cx.background_executor()
            .spawn(async move {
                let start = Instant::now();
                let result = match query {
                    Query::Git(query) => crate::git_client::compare(&root, &query),
                    Query::Files(pair) => compare_files::compare(&pair),
                }
                .map(Arc::new)
                .map_err(|e| format!("{e:#}"));
                // Compare potentially large reports off the UI thread.
                let update = (previous.as_ref() != Some(&result)).then_some(result);
                let _ = tx.send((update, start.elapsed()));
            })
            .detach();
        false
    }
    fn compare_revisions(&mut self, base: String, target: String) {
        if let Query::Git(Comparison::Revisions {
            base: old,
            target: tip,
        }) = &self.query
            && (&base, &target) != (old, tip)
        {
            self.history.push((old.clone(), tip.clone()));
        }
        self.load_revisions(base, target);
    }
    fn load_revisions(&mut self, base: String, target: String) {
        self.query = Query::Git(Comparison::Revisions { base, target });
        self.result = None;
        self.stop = 0;
        self.scroll = UniformListScrollHandle::new();
        self.refresh();
    }
}

impl DotDir {
    pub(super) fn open_comparison(
        &mut self,
        pair: [compare_files::Input; 2],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active;
        let page = Page::new(self.id(), self.cwd(pane), Query::Files(pair), w, cx);
        self.panes[pane].insert_after_active(Tab::new(TabContent::GitDiff(Box::new(page))));
        self.set_tab(pane, self.panes[pane].active, w, cx);
        cx.notify();
    }
    pub(super) fn open_git_diff(
        &mut self,
        source: u64,
        query: Comparison,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((pane, index)) = self.tab_position(source) else {
            return;
        };
        let TabContent::SourceControl(page) = &self.panes[pane].tabs[index].content else {
            return;
        };
        let root = page.root.clone();
        let query = Query::Git(query);
        let pane = 1 - pane;
        let existing = self.panes[pane].tabs.iter().position(
            |t| matches!(&t.content,TabContent::GitDiff(d) if d.root==root && d.query==query),
        );
        let index = if let Some(i) = existing {
            if let TabContent::GitDiff(d) = &mut self.panes[pane].tabs[i].content {
                d.refresh();
            }
            i
        } else {
            let id = self.id();
            let mut tab = Tab::new(TabContent::GitDiff(Box::new(Page::new(
                id, root, query, w, cx,
            ))));
            tab.preview = true;
            let dest = &mut self.panes[pane];
            if let Some(i) = dest
                .tabs
                .iter()
                .position(|t| t.preview && matches!(t.content, TabContent::GitDiff(_)))
            {
                dest.tabs[i] = tab;
                i
            } else {
                dest.insert_after_active(tab);
                dest.active
            }
        };
        self.set_tab(pane, index, w, cx);
        cx.notify();
    }
    fn diff_page(&mut self, id: u64) -> Option<&mut Page> {
        let (p, i) = self.tab_position(id)?;
        match &mut self.panes[p].tabs[i].content {
            TabContent::GitDiff(d) => Some(d),
            _ => None,
        }
    }
    pub(super) fn refresh_git_diffs(&mut self, root: &Path) {
        for tab in self.panes.iter_mut().flat_map(|p| &mut p.tabs) {
            if let TabContent::GitDiff(page) = &mut tab.content
                && matches!(page.query, Query::Git(_))
                && page.root == root
            {
                page.refresh();
            }
        }
    }
    pub(super) fn poll_git_diffs(&mut self, cx: &Context<Self>) -> bool {
        let mut changed = false;
        for pane in &mut self.panes {
            match pane.tabs.get_mut(pane.active).map(|t| &mut t.content) {
                Some(TabContent::GitDiff(page)) => changed |= page.poll(cx),
                Some(TabContent::SourceControl(page)) if !page.has_external_provider() => {
                    let head = self
                        .native_git
                        .repository(&page.root)
                        .and_then(|repo| repo.head.as_deref());
                    changed |= page.poll_history(head, cx);
                }
                _ => {}
            }
        }
        changed
    }
    pub(crate) fn render_git_diff(&self, d: &Page, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = d.id;
        let mut body = div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .text_size(px(13.))
            .text_color(p.fg);
        if matches!(d.query, Query::Git(Comparison::Revisions { .. })) {
            let field = |input: &Entity<InputState>| {
                div()
                    .flex_1()
                    .min_w(px(110.))
                    .child(Input::new(input).bg(p.input).rounded_md())
            };
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(tr_static!("git-diff-render-git-diff-from"))
                    .child(field(&d.base))
                    .child(tr_static!("git-diff-render-git-diff-to"))
                    .child(field(&d.target))
                    .child(self.button(
                        "compare",
                        tr_static!("git-diff-render-git-diff-compare"),
                        move |this, _, cx| {
                            if let Some(d) = this.diff_page(id) {
                                let base = d.base.read(cx).value().trim().to_owned();
                                let target = d.target.read(cx).value().trim().to_owned();
                                d.compare_revisions(base, target);
                                cx.notify();
                            }
                        },
                        cx,
                    )),
            );
        }
        let mut bar = div().flex().gap_2().items_center().child(self.button(
            "reload-diff",
            tr_static!("git-diff-render-git-diff-refresh"),
            move |this, _, cx| {
                if let Some(d) = this.diff_page(id) {
                    d.refresh();
                    cx.notify();
                }
            },
            cx,
        ));
        if !d.history.is_empty() {
            bar = bar.child(self.button(
                "back-revision",
                tr_static!("git-diff-render-git-diff-back"),
                move |this, w, cx| {
                    if let Some(d) = this.diff_page(id)
                        && let Some((base, target)) = d.history.pop()
                    {
                        d.base.update(cx, |s, cx| s.set_value(base.clone(), w, cx));
                        d.target
                            .update(cx, |s, cx| s.set_value(target.clone(), w, cx));
                        d.load_revisions(base, target);
                        cx.notify();
                    }
                },
                cx,
            ));
        }
        let report = match &d.result {
            None => {
                return body
                    .child(tr_static!("git-diff-render-git-diff-loading-comparison"))
                    .into_any_element();
            }
            Some(Err(e)) => return body.child(bar).child(e.clone()).into_any_element(),
            Some(Ok(r)) => r.clone(),
        };
        if let Some(parent) = report.parent.clone() {
            bar = bar.child(self.button(
                "parent",
                tr_static!("git-diff-render-git-diff-parent-commit"),
                move |this, w, cx| {
                    if let Some(d) = this.diff_page(id) {
                        d.base.update(cx, |s, cx| s.set_value("", w, cx));
                        d.target
                            .update(cx, |s, cx| s.set_value(parent.clone(), w, cx));
                        d.compare_revisions(String::new(), parent.clone());
                        cx.notify();
                    }
                },
                cx,
            ));
        }
        let count = report.stops.len();
        if count > 1 {
            for (key, title, forward) in [
                (
                    "prev-change",
                    tr_static!("git-diff-render-git-diff-previous"),
                    false,
                ),
                (
                    "next-change",
                    tr_static!("git-diff-render-git-diff-next"),
                    true,
                ),
            ] {
                bar = bar.child(self.button(
                    key,
                    title,
                    move |this, _, cx| {
                        if let Some(d) = this.diff_page(id)
                            && let Some(Ok(r)) = &d.result
                            && !r.stops.is_empty()
                        {
                            d.stop = if forward {
                                (d.stop + 1) % r.stops.len()
                            } else {
                                (d.stop + r.stops.len() - 1) % r.stops.len()
                            };
                            d.scroll
                                .scroll_to_item(r.stops[d.stop], ScrollStrategy::Top);
                            cx.notify();
                        }
                    },
                    cx,
                ));
            }
            bar = bar.child(format!("{} / {count}", d.stop + 1));
        }
        body = body
            .child(bar)
            .child(div().text_color(p.muted).child(report.title.clone()));
        if report.lines.is_empty() {
            return body
                .child(tr_static!("git-diff-render-git-diff-no-differences"))
                .into_any_element();
        }
        let selected = report.stops.get(d.stop).copied();
        let number = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
        body.child(
            uniform_list(("git-diff", id), report.lines.len(), move |range, _, _| {
                range
                    .map(|i| {
                        let row = div()
                            .h(px(23.))
                            .px_2()
                            .whitespace_nowrap()
                            .font_family("Menlo");
                        let row = if selected == Some(i) {
                            row.border_l_2().border_color(p.accent)
                        } else {
                            row
                        };
                        match &report.lines[i] {
                            Line::File { old, new, status } => {
                                let name = match (old, new) {
                                    (Some(a), Some(b)) if a != b => {
                                        format!("{} → {}", label(a), label(b))
                                    }
                                    _ => new
                                        .as_ref()
                                        .or(old.as_ref())
                                        .map(|p| label(p))
                                        .unwrap_or_default(),
                                };
                                row.bg(p.secondary)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("{status}   {name}"))
                            }
                            Line::Note(text) => row.text_color(p.muted).child(text.clone()),
                            Line::Hunk(text) => row.text_color(p.accent).child(text.clone()),
                            Line::Text {
                                old,
                                new,
                                origin,
                                text,
                            } => {
                                let color = match origin {
                                    '-' => p.git.deleted,
                                    '+' => p.git.added,
                                    _ => p.fg,
                                };
                                row.flex()
                                    .child(div().text_color(p.muted).child(format!(
                                        "{:>6} {:>6}  ",
                                        number(*old),
                                        number(*new)
                                    )))
                                    .child(
                                        div().text_color(color).child(format!(
                                            "{origin} {}",
                                            text.replace('\t', "    ")
                                        )),
                                    )
                            }
                        }
                    })
                    .collect()
            })
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
            .track_scroll(&d.scroll)
            .flex_1()
            .min_h_0(),
        )
        .into_any_element()
    }
}
