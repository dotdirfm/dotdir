use super::*;
use gpui_kit::Hsla;
use gpui_kit::component::input::{
    GutterDecoration, GutterDecorationCollection, OverviewRulerDecoration,
    OverviewRulerDecorationCollection, OverviewRulerLane,
};
use similar::{DiffTag, TextDiff};
use std::ops::Range;

use super::source_control::provider::{Provider, discover_provider, invoke};
use dotdir_vcs_api::{Capability, Change, Request, Response};

const LIMIT: usize = 4 * 1024 * 1024;

#[derive(Clone, PartialEq)]
enum Base {
    Git((PathBuf, PathBuf, Option<String>, bool)),
    External(PathBuf, PathBuf, Provider, Instant),
}

type Found = Option<(PathBuf, PathBuf, Provider)>;
#[derive(Default)]
pub(super) struct Discovery {
    query: Option<(PathBuf, Vec<String>)>,
    next: Option<Instant>,
    pending: Option<mpsc::Receiver<Found>>,
    found: Found,
}

impl Discovery {
    fn poll(&mut self, path: &Path, directory: &Path, enabled: &[String]) -> Option<Base> {
        if !enabled.iter().any(|id| {
            id.get(..9)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("dotdirfm."))
        }) {
            *self = Self::default();
            return None;
        }
        if !self
            .query
            .as_ref()
            .is_some_and(|(p, e)| p == path && e == enabled)
        {
            *self = Self {
                query: Some((path.to_owned(), enabled.to_vec())),
                ..Default::default()
            };
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(found) => {
                    self.found = found;
                    self.pending = None;
                    self.next = Some(
                        Instant::now()
                            + Duration::from_secs(if self.found.is_some() { 15 } else { 120 }),
                    );
                }
                Err(mpsc::TryRecvError::Disconnected) => *self = Self::default(),
                Err(_) => (),
            }
        }
        if self.pending.is_none() && self.next.is_none_or(|n| Instant::now() >= n) {
            let path = path.to_owned();
            let directory = directory.to_owned();
            let enabled = enabled.to_vec();
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            std::thread::spawn(move || {
                let find = || {
                    let (root, provider) = discover_provider(path.parent()?, &directory, &enabled)?;
                    let file = path.canonicalize().ok()?;
                    Some((
                        root.clone(),
                        file.strip_prefix(root).ok()?.to_owned(),
                        provider,
                    ))
                };
                let _ = tx.send(find());
            });
        }
        let (root, path, provider) = self.found.clone()?;
        Some(Base::External(root, path, provider, self.next?))
    }
}

// A provider's unified diff describes the saved file. Reverse it in memory
// to recover the original, then compare that with the current editor buffer.
fn original(saved: &str, patch: &str) -> Option<String> {
    let saved = saved.replace("\r\n", "\n");
    if patch.trim().is_empty() {
        return Some(saved);
    }
    let patch = patch.replace("\r\n", "\n");
    let patch = patch.split("\nProperty changes on: ").next()?;
    let start = patch
        .match_indices("--- ")
        .find(|(i, _)| *i == 0 || patch.as_bytes()[i - 1] == b'\n')?
        .0;
    let patch = diffy::Patch::from_str(&patch[start..]).ok()?;
    diffy::apply(&saved, &patch.reverse()).ok()
}

impl Base {
    fn read(&self) -> Option<String> {
        match self {
            Self::Git((root, path, head, new_file)) => {
                crate::git_client::committed_text(root, path, head.as_deref(), *new_file, LIMIT)
            }
            Self::External(root, path, provider, _) => {
                let Response::Status(status) = invoke(provider, root, &Request::Status).ok()?
                else {
                    return None;
                };
                if !status.capabilities.contains(&Capability::Diff) {
                    return None;
                }
                let file = root.join(path);
                if file.canonicalize().ok()? != file || file.metadata().ok()?.len() > LIMIT as u64 {
                    return None;
                }
                let saved = std::fs::read_to_string(file).ok()?;
                let Some(change) = status.files.iter().find(|f| Path::new(&f.path) == path) else {
                    return Some(saved);
                };
                if matches!(change.change, Change::Added | Change::Untracked) {
                    return Some(String::new());
                }
                let Response::Text { text } = invoke(
                    provider,
                    root,
                    &Request::Diff {
                        path: change.path.clone(),
                    },
                )
                .ok()?
                else {
                    return None;
                };
                original(&saved, &text).filter(|s| s.len() <= LIMIT)
            }
        }
    }
}

type Marks = Vec<(Range<usize>, usize)>;
type Key = (Base, u64);
type ResultSet = (Key, Option<Arc<str>>, Marks);

fn diff(old: &str, new: &str) -> Marks {
    let mut offsets = vec![0];
    let lines = |s: &str| s.replace("\r\n", "\n");
    for line in new.split_inclusive('\n') {
        offsets.push(offsets.last().unwrap() + line.len());
    }
    let a = lines(old);
    let b = lines(new);
    let diff = TextDiff::configure()
        .timeout(Duration::from_millis(200))
        .diff_lines(&a, &b);
    diff.ops()
        .iter()
        .filter_map(|op| {
            let kind = match op.tag() {
                DiffTag::Equal => return None,
                DiffTag::Insert => 0,
                DiffTag::Replace => 1,
                DiffTag::Delete => 2,
            };
            let r = op.new_range();
            Some((offsets[r.start]..offsets[r.end], kind))
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Visibility {
    gutter: bool,
    ruler: bool,
}
impl Visibility {
    fn from_setting(value: Option<&str>) -> Self {
        Self {
            gutter: !matches!(value, Some("none" | "overview" | "minimap")),
            ruler: !matches!(value, Some("none" | "gutter" | "minimap")),
        }
    }
}

struct ViewMarks {
    gutter: GutterDecorationCollection,
    ruler: OverviewRulerDecorationCollection,
    applied: Option<([Hsla; 3], Visibility)>,
}

#[derive(Default)]
pub(super) struct Gutter {
    wanted: Option<(Key, Instant)>,
    pending: Option<mpsc::Receiver<ResultSet>>,
    cached: Option<ResultSet>,
    views: HashMap<gpui_kit::EntityId, ViewMarks>,
}

impl Gutter {
    pub(super) fn attach(&mut self, editor: &Entity<EditorState>, cx: &mut App) {
        // GPUI reserves the lane only while a collection exists, even if empty.
        // Keep it for the lifetime of this view, including clean and untracked files.
        let marks = editor.update(cx, |e, cx| {
            e.set_gutter_decorations_width(px(4.), cx);
            ViewMarks {
                gutter: e.create_gutter_decorations_collection(vec![], cx),
                ruler: e.create_overview_ruler_decorations_collection(vec![], cx),
                applied: None,
            }
        });
        self.views.insert(editor.entity_id(), marks);
    }
}

impl DotDir {
    pub(super) fn poll_gutters(&mut self, cx: &mut App) {
        let directory = self.extensions_directory();
        let mut seen = Vec::new();
        for pane in &self.panes {
            let Some(TabContent::Document(id)) = pane.tabs.get(pane.active).map(|t| &t.content)
            else {
                continue;
            };
            if seen.contains(id) {
                continue;
            }
            seen.push(*id);
            let Some(doc) = self.documents.get_mut(id) else {
                continue;
            };
            let settings = &self.settings.vscode;
            let root = doc
                .services
                .primary()
                .map(|b| b.workspace_root())
                .or_else(|| {
                    doc.path.local()?.ancestors().find(|p| {
                        settings.project_layers.contains_key(*p)
                            || settings.workspaces.contains_key(*p)
                    })
                });
            let setting = self.config_catalog.runtime_value(
                "scm.diffDecorations",
                settings,
                root,
                None,
                doc.restricted_folder.is_none(),
            );
            let visible = Visibility::from_setting(setting.as_ref().and_then(|v| v.as_str()));
            let key = doc
                .path
                .local()
                .filter(|_| visible.gutter || visible.ruler)
                .and_then(|p| {
                    let git = self.native_git.gutter_base(p);
                    let external =
                        doc.gutter_provider
                            .poll(p, &directory, &self.settings.vscode.enabled);
                    match external {
                        Some(Base::External(ref root, ..))
                            if self.settings.trust_source(root).is_some()
                                && git.as_ref().is_none_or(|g| {
                                    root.components().count() > g.0.components().count()
                                }) =>
                        {
                            external
                        }
                        _ => git.map(Base::Git),
                    }
                })
                .filter(|_| doc.input.read(cx).text().len() <= LIMIT)
                .map(|base| (base, doc.input.read(cx).document_revision()));
            let editors = [Some(doc.input.clone()), doc.inactive_editor().cloned()];
            let g = &mut doc.gutter;
            g.views
                .retain(|id, _| editors.iter().flatten().any(|e| e.entity_id() == *id));
            for view in g.views.values_mut() {
                if view
                    .applied
                    .is_some_and(|(_, previous)| key.is_none() || previous != visible)
                {
                    view.gutter.set(vec![], cx);
                    view.ruler.set(vec![], cx);
                    view.applied = None;
                }
            }
            let Some(key) = key else {
                g.wanted = None;
                g.cached = None;
                g.pending = None;
                continue;
            };
            if g.wanted.as_ref().map(|v| &v.0) != Some(&key) {
                g.wanted = Some((key.clone(), Instant::now()));
            }
            if let Some(rx) = &g.pending {
                match rx.try_recv() {
                    Ok(result) => {
                        g.pending = None;
                        if result.0 == key {
                            for view in g.views.values_mut() {
                                view.applied = None;
                            }
                        }
                        g.cached = Some(result);
                    }
                    Err(mpsc::TryRecvError::Disconnected) => g.pending = None,
                    Err(_) => (),
                }
            }
            if let Some((_, _, marks)) = g.cached.as_ref().filter(|r| r.0 == key) {
                let colors = self.palette.gutter;
                for view in g.views.values_mut() {
                    if view.applied != Some((colors, visible)) {
                        view.gutter.set(
                            if !visible.gutter {
                                vec![]
                            } else {
                                marks
                                    .iter()
                                    .map(|(r, k)| {
                                        GutterDecoration::new(r.clone()).with_color(colors[*k])
                                    })
                                    .collect()
                            },
                            cx,
                        );
                        view.ruler.set(
                            if !visible.ruler {
                                vec![]
                            } else {
                                marks
                                    .iter()
                                    .map(|(range, kind)| {
                                        OverviewRulerDecoration::new(range.clone())
                                            .with_lane(OverviewRulerLane::Left)
                                            .with_color(colors[*kind])
                                    })
                                    .collect()
                            },
                            cx,
                        );
                        view.applied = Some((colors, visible));
                    }
                }
            } else if g.pending.is_none()
                && g.wanted.as_ref().unwrap().1.elapsed() >= Duration::from_millis(120)
            {
                let text = doc.input.read(cx).text().clone();
                let cached = g
                    .cached
                    .as_ref()
                    .filter(|r| r.0.0 == key.0)
                    .map(|r| r.1.clone());
                let (tx, rx) = mpsc::channel();
                g.pending = Some(rx);
                std::thread::spawn(move || {
                    let base = cached.unwrap_or_else(|| key.0.read().map(Arc::from));
                    let marks = base
                        .as_ref()
                        .map(|old| diff(old, &text.to_string()))
                        .unwrap_or_default();
                    let _ = tx.send((key, base, marks));
                });
            }
        }
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn marks_use_live_utf8_offsets_and_ignore_crlf_differences() {
    assert_eq!(
        diff("a\nb\nc\nd\n", "é\r\nb\r\nd\r\ne\r\n"),
        vec![(0..4, 1), (7..7, 2), (10..13, 0)]
    );
    assert_eq!(diff("gone", ""), vec![(0..0, 2)]);
    assert!(diff("same\n", "same\r\n").is_empty());
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn provider_diff_includes_unsaved_changes() {
    let patch = "Index: file.txt\n=========\n--- file.txt\t(revision 4)\n+++ file.txt\t(working copy)\n@@ -1,2 +1,2 @@\n-old\n+saved\n keep\n";
    let base = original("saved\nkeep\n", patch).unwrap();
    assert_eq!(base, "old\nkeep\n");
    assert_eq!(
        diff(&base, "saved\nkeep\nnew\n"),
        vec![(0..6, 1), (11..15, 0)]
    );
    assert!(original("unrelated", patch).is_none());
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn change_indicator_locations() {
    for (setting, gutter, ruler) in [
        (None, true, true),
        (Some("all"), true, true),
        (Some("overview"), false, true),
        (Some("gutter"), true, false),
        (Some("none"), false, false),
    ] {
        assert_eq!(
            Visibility::from_setting(setting),
            Visibility { gutter, ruler }
        );
    }
}
