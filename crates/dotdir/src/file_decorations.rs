use crate::{extension_window::Peer, theme::Palette};
use gpui_kit::*;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};
#[derive(Default)]
pub struct Colors(pub HashMap<String, Hsla>);
impl Global for Colors {}
#[derive(serde::Deserialize)]
pub struct Decoration {
    path: PathBuf,
    badge: Option<String>,
    tooltip: Option<String>,
    color: Option<String>,
    propagate: bool,
}
struct Provider {
    peer: Peer,
    handle: u64,
    generation: u64,
    roots: Vec<PathBuf>,
    sent: HashSet<PathBuf>,
    items: Vec<Decoration>,
    index: HashMap<PathBuf, Vec<usize>>,
}
#[derive(Default)]
pub struct State {
    providers: Vec<Provider>,
    dirty: std::cell::Cell<bool>,
    visible: RefCell<HashSet<PathBuf>>,
}
impl State {
    pub fn begin(&self) {
        self.dirty.set(true);
        self.visible.borrow_mut().clear()
    }
    pub fn event(
        &mut self,
        peer: Peer,
        handle: u64,
        generation: u64,
        action: &str,
        roots: Vec<PathBuf>,
        items: Vec<Decoration>,
    ) {
        let matches = |p: &Provider| p.handle == handle && p.peer.ptr_eq(&peer);
        match action {
            "register" => {
                self.providers.retain(|p| !matches(p));
                self.dirty.set(true);
                self.providers.push(Provider {
                    peer,
                    handle,
                    generation,
                    roots,
                    sent: Default::default(),
                    items: vec![],
                    index: Default::default(),
                })
            }
            "remove" => self.providers.retain(|p| !matches(p)),
            "update" => {
                if let Some(p) = self
                    .providers
                    .iter_mut()
                    .find(|p| matches(p) && p.generation == generation)
                {
                    p.items = items;
                    p.index.clear();
                    for (i, item) in p.items.iter().enumerate() {
                        for path in item.path.ancestors() {
                            if !p.roots.iter().any(|r| path.starts_with(r)) {
                                break;
                            }
                            let ids = p.index.entry(path.into()).or_default();
                            if !ids.iter().any(|&j| {
                                let other = &p.items[j];
                                other.badge == item.badge
                                    && other.tooltip == item.tooltip
                                    && other.color == item.color
                            }) {
                                ids.push(i)
                            }
                            if !item.propagate {
                                break;
                            }
                        }
                    }
                }
            }
            _ => (),
        }
    }
    pub fn sync(&mut self) -> bool {
        let count = self.providers.len();
        let dirty = self.dirty.replace(false);
        self.providers.retain_mut(|p| {
            let Some(endpoint) = p.peer.upgrade() else {
                return false;
            };
            if !dirty {
                return true;
            }
            let visible = self.visible.borrow();
            let paths = visible
                .iter()
                .filter(|path| p.roots.iter().any(|r| path.starts_with(r)));
            if paths.clone().count() != p.sent.len()
                || !paths.clone().all(|path| p.sent.contains(path))
            {
                p.sent = paths.cloned().collect();
                (endpoint.0)(serde_json::json!({
                    "kind": "fileDecorationPaths",
                    "handle": p.handle,
                    "generation": p.generation,
                    "paths": p.sent
                }));
            }
            true
        });
        count != self.providers.len()
    }
    pub fn badges(&self, path: Option<&Path>, p: Palette, cx: &App) -> Option<Div> {
        let path = path?;
        if self.providers.is_empty() {
            return None;
        }
        if self.visible.borrow_mut().insert(path.into()) {
            self.dirty.set(true);
        }
        let mut row = div().flex().gap(px(3.)).flex_shrink_0().text_size(px(11.));
        let mut count = 0;
        for provider in &self.providers {
            for &i in provider.index.get(path).into_iter().flatten() {
                let item = &provider.items[i];
                let color = item
                    .color
                    .as_deref()
                    .and_then(|key| {
                        cx.global::<Colors>()
                            .0
                            .get(key)
                            .copied()
                            .or_else(|| crate::virtual_panel::row_color(key, p))
                    })
                    .unwrap_or(p.fg);
                let tip = item.tooltip.clone().unwrap_or_default();
                let mut badge = div()
                    .id(("file-decoration", count as usize))
                    .text_color(color)
                    .child(item.badge.clone().unwrap_or_else(|| "●".into()));
                if !tip.is_empty() {
                    badge = badge.tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                    })
                }
                row = row.child(badge);
                count += 1;
            }
        }
        (count > 0).then_some(row)
    }
}

#[cfg(test)]
#[core::prelude::v1::test]
fn file_decorations_scope_propagation_and_disconnect() {
    use std::sync::Arc;
    let (tx, rx) = std::sync::mpsc::channel();
    let endpoint = crate::extension_window::endpoint(move |msg| tx.send(msg).unwrap());
    let peer = Arc::downgrade(&endpoint);
    let mut state = State::default();
    state.event(
        peer.clone(),
        1,
        1,
        "register",
        vec!["project".into()],
        vec![],
    );
    state
        .visible
        .borrow_mut()
        .extend([PathBuf::from("project"), PathBuf::from("other")]);
    state.sync();
    state.sync();
    assert_eq!(
        rx.try_recv().unwrap()["paths"],
        serde_json::json!(["project"])
    );
    assert!(rx.try_recv().is_err());
    state.event(
        peer,
        1,
        1,
        "update",
        vec![],
        vec![Decoration {
            path: "project/src/a".into(),
            badge: Some("A".into()),
            tooltip: None,
            color: None,
            propagate: true,
        }],
    );
    let index = &state.providers[0].index;
    assert_eq!(index.len(), 3);
    assert!(index.contains_key(Path::new("project")));
    drop(endpoint);
    assert!(state.sync());
    assert!(state.providers.is_empty());
}
