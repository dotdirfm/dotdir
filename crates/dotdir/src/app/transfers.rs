use super::*;
use crate::extension_window::Peer;
use serde_json::{Value, json};
#[derive(Default)]
pub(super) struct Transfers {
    clipboard_key: Option<String>,
    hosts: Vec<(Peer, Vec<Registration>)>,
    pending: Option<Pending>,
}
#[derive(serde::Deserialize)]
pub(crate) struct Registration {
    uri: String,
    modes: Vec<String>,
}
struct Pending {
    id: String,
    doc: u64,
    revision: String,
    selection: Vec<(usize, usize)>,
    text: String,
    drop_at: Option<usize>,
    peers: Vec<Peer>,
    waiting: Vec<Peer>,
    offers: Vec<(Peer, usize, Offer)>,
    picker: bool,
    chosen: Option<Peer>,
    started: Instant,
}
#[derive(serde::Deserialize)]
pub(crate) struct Offer {
    title: String,
    kind: Option<String>,
    yields: Vec<String>,
}
fn send(peer: &Peer, event: Value) {
    if let Some(p) = peer.upgrade() {
        (p.0)(event)
    }
}
impl Drop for Pending {
    fn drop(&mut self) {
        for p in &self.peers {
            send(p, json!({"kind":"transfer","mode":"cancel","id":self.id}))
        }
    }
}
impl DotDir {
    pub(super) fn transfer_register(&mut self, p: Peer, docs: Vec<Registration>) {
        self.transfers
            .hosts
            .retain(|(peer, _)| !peer.ptr_eq(&p) && peer.strong_count() > 0);
        self.transfers.hosts.push((p, docs));
    }
    fn transfer_peers(&self, id: u64, mode: &str) -> Vec<Peer> {
        let Some(doc) = self.documents.get(&id) else {
            return vec![];
        };
        let Some(uri) = doc.extension_uri() else {
            return vec![];
        };
        let trusted = doc.restricted_folder.is_none()
            && doc.path.local().is_some_and(|p| self.settings.trusts(p));
        self.transfers
            .hosts
            .iter()
            .filter(|(p, docs)| {
                p.strong_count() > 0
                    && docs
                        .iter()
                        .any(|d| d.uri == uri && d.modes.iter().any(|m| m == mode))
                    && self.command_router.editor_peers().any(|(peer, c)| {
                        peer.ptr_eq(p)
                            && super::extension_documents::can_share_editor(
                                &self.extension_documents.shown,
                                id,
                                peer,
                                c.sees_editor(&uri, doc.path.local(), trusted),
                            )
                    })
            })
            .map(|(p, _)| p.clone())
            .collect()
    }
    pub(crate) fn transfer_copy(&mut self, id: u64, cx: &mut Context<Self>) {
        let peers = self.transfer_peers(id, "paste");
        let Some(doc) = self.documents.get(&id) else {
            cx.propagate();
            return;
        };
        let editor = doc.input.read(cx);
        if peers.is_empty()
            || !editor.is_copyable()
            || editor.selected_range().is_empty()
            || editor.selection_offsets().len() != 1
        {
            cx.propagate();
            return;
        }
        let key = crate::callback::token();
        let text = editor.selected_text().to_string();
        let range = editor.selected_range();
        let event = json!({"kind":"transfer","mode":"copy","id":key,"uri":doc.extension_uri(),"text":text,"ranges":[{"start":lsp::wire_position(editor.text(),range.start),"end":lsp::wire_position(editor.text(),range.end)}]});
        self.transfers.clipboard_key = Some(key.clone());
        cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(text, key));
        for p in peers {
            send(&p, event.clone())
        }
        cx.stop_propagation();
    }
    pub(crate) fn transfer_paste(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            cx.propagate();
            return;
        };
        let Some(text) = item.text() else {
            cx.propagate();
            return;
        };
        if self.start_transfer(
            id,
            text,
            item.metadata()
                .filter(|key| Some(*key) == self.transfers.clipboard_key.as_ref())
                .cloned(),
            vec![],
            window,
            cx,
        ) {
            cx.stop_propagation()
        } else {
            cx.propagate()
        }
    }
    pub(crate) fn transfer_drop(
        &mut self,
        id: u64,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let text = paths
            .iter()
            .map(|p| p.to_string_lossy())
            .collect::<Vec<_>>()
            .join("\n");
        self.start_transfer(id, text, None, paths, window, cx);
        cx.stop_propagation();
    }
    fn start_transfer(
        &mut self,
        doc: u64,
        text: String,
        copy: Option<String>,
        paths: Vec<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let dropping = !paths.is_empty();
        let mode = if dropping { "drop" } else { "paste" };
        let peers = self.transfer_peers(doc, mode);
        if peers.is_empty() && !dropping {
            return false;
        }
        let d = &self.documents[&doc];
        if d.readonly {
            return false;
        }
        let editor = d.input.read(cx);
        let selection = editor.selection_offsets();
        let drop_at = dropping.then(|| editor.index_for_mouse_position(w.mouse_position()).0);
        let ranges=drop_at.map(|i|vec![(i,i)]).unwrap_or_else(||selection.clone()).into_iter().map(|(a,b)|json!({"start":lsp::wire_position(editor.text(),a.min(b)),"end":lsp::wire_position(editor.text(),a.max(b))})).collect::<Vec<_>>();
        let id = crate::callback::token();
        let event = json!({"kind":"transfer","mode":mode,"id":id,"uri":d.extension_uri(),"text":text,"copy":copy,"paths":paths,"ranges":ranges});
        for p in &peers {
            send(p, event.clone())
        }
        let plain = peers.is_empty();
        self.transfers.pending = Some(Pending {
            id,
            doc,
            revision: editor.document_revision().to_string(),
            selection,
            text,
            drop_at,
            waiting: peers.clone(),
            peers,
            offers: vec![],
            picker: false,
            chosen: None,
            started: Instant::now(),
        });
        if plain {
            self.transfer_choose(0, w, cx)
        }
        true
    }
    pub(crate) fn cancel_transfer(&mut self) -> bool {
        self.transfers.pending.take().is_some()
    }
    fn valid_transfer(&self, cx: &App) -> bool {
        self.transfers.pending.as_ref().is_some_and(|t|self.documents.get(&t.doc).is_some_and(|d|{
 let e=d.input.read(cx);!d.readonly&&e.document_revision().to_string()==t.revision&&e.selection_offsets()==t.selection&&self.panes.iter().any(|p|matches!(p.tabs.get(p.active).map(|t|&t.content),Some(TabContent::Document(id)) if *id==t.doc))
 }))
    }
    pub(super) fn poll_transfers(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = &self.transfers.pending else {
            return;
        };
        if !self.valid_transfer(cx)
            || t.picker
                && !matches!(
                    self.modal,
                    Some(Modal::QuickPick {
                        action: QuickPickAction::Transfer,
                        ..
                    })
                )
        {
            self.cancel_transfer();
            return;
        }
        if !t.picker && t.started.elapsed() > Duration::from_secs(15) {
            if t.chosen.is_some() {
                self.cancel_transfer();
            } else {
                self.transfer_choose(usize::MAX, w, cx)
            }
        }
    }
    pub(super) fn transfer_offers(
        &mut self,
        p: Peer,
        id: String,
        offers: Vec<Offer>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(t) = &mut self.transfers.pending else {
            return;
        };
        if t.id != id || !t.waiting.iter().any(|q| q.ptr_eq(&p)) {
            return;
        }
        t.waiting.retain(|q| !q.ptr_eq(&p));
        t.offers.extend(
            offers
                .into_iter()
                .enumerate()
                .map(|(i, o)| (p.clone(), i, o)),
        );
        if !t.waiting.is_empty() {
            return;
        }
        let kinds = t
            .offers
            .iter()
            .filter_map(|(_, _, o)| o.kind.clone())
            .collect::<Vec<_>>();
        t.offers.sort_by_key(|(_, _, o)| {
            o.yields.iter().any(|k| {
                kinds
                    .iter()
                    .any(|v| v == k || v.starts_with(&format!("{k}.")))
            })
        });
        if t.offers.len() < 2 {
            return self.transfer_choose(0, w, cx);
        }
        t.picker = true;
        let mut items = t
            .offers
            .iter()
            .map(|(_, _, o)| extension_adapter::QuickPickItem {
                label: o.title.clone(),
                description: o.kind.clone(),
                detail: None,
                separator: false,
            })
            .collect::<Vec<_>>();
        items.push(extension_adapter::QuickPickItem {
            label: "Plain Text".into(),
            description: None,
            detail: None,
            separator: false,
        });
        let title = if t.drop_at.is_some() {
            "Drop As"
        } else {
            "Paste As"
        };
        self.show_modal(
            Modal::QuickPick {
                request: extension_adapter::QuickPick {
                    title: Some(title.into()),
                    place_holder: None,
                    items,
                    match_on_description: false,
                    match_on_detail: false,
                },
                action: QuickPickAction::Transfer,
            },
            w,
            cx,
        );
    }
    pub(super) fn transfer_choose(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if !self.valid_transfer(cx) {
            self.cancel_transfer();
            return;
        }
        let t = self.transfers.pending.as_mut().unwrap();
        t.picker = false;
        t.started = Instant::now();
        if let Some((p, index, _)) = t.offers.get(index) {
            t.chosen = Some(p.clone());
            send(
                p,
                json!({"kind":"transfer","mode":"resolve","id":t.id,"index":index}),
            );
            return;
        }
        let t = self.transfers.pending.take().unwrap();
        self.documents[&t.doc].input.update(cx, |e, cx| {
            if let Some(i) = t.drop_at {
                e.set_selected_range(i..i, cx)
            }
            e.insert_clipboard(ClipboardItem::new_string(t.text.clone()), w, cx);
        });
    }
    pub(super) fn transfer_result(
        &mut self,
        p: Peer,
        id: String,
        files: Vec<extension_adapter::WorkspaceTextEdit>,
        error: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(t) = &self.transfers.pending else {
            return;
        };
        if t.id != id
            || !t.chosen.as_ref().is_some_and(|q| q.ptr_eq(&p))
            || !self.valid_transfer(cx)
        {
            return;
        }
        let target = self.documents[&t.doc].path.local().map(Path::to_owned);
        self.cancel_transfer();
        if let Some(error) = error {
            self.error(anyhow::anyhow!(error), cx);
            return;
        }
        let root = self
            .command_router
            .editor_peers()
            .find(|(q, _)| q.ptr_eq(&p))
            .and_then(|(_, c)| c.trusted_root());
        if !files.iter().all(|f| {
            lsp::uri_to_path(&f.uri).is_some_and(|path| {
                Some(&path) == target.as_ref()
                    || root.is_some_and(|r| {
                        self.settings.trusts(r)
                            && path.canonicalize().is_ok_and(|p| p.starts_with(r))
                    })
            })
        }) {
            self.error(
                anyhow::anyhow!("Transfer edit outside the trusted workspace"),
                cx,
            );
            return;
        }
        if let Err(e) = self.apply_workspace_edits(
            files
                .into_iter()
                .map(extension_adapter::WorkspaceChange::Text)
                .collect(),
            w,
            cx,
        ) {
            self.error(e, cx)
        }
    }
}
