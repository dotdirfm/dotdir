//! Drag files between directory listings, windows, and the desktop.
use super::*;
use crate::{archive::Location, theme::Palette};
use std::{borrow::Cow, cell::OnceCell, collections::HashSet, time::Duration};

pub(crate) struct FilePress {
    pub listing: (u64, u64),
    pub index: usize,
    pub before_modifier_click: Option<HashSet<Location>>,
}

#[derive(Clone)]
pub(crate) struct Transfer {
    folders: HashSet<Location>,
    sources: Vec<Location>,
    directory: Location,
}

// GPUI builds a drag listener for each visible row. Capture the source entries
// only once the actual drag starts so switching tabs cannot change the payload.
#[derive(Default)]
pub(crate) struct FileDrag {
    transfer: OnceCell<Transfer>,
    native_paths: OnceCell<FileDragPaths>,
}

pub(crate) struct TabHover {
    pane: usize,
    tab: u64,
    _timer: Task<()>,
}

pub(crate) trait DraggedFiles {
    fn references(&self) -> Vec<(Location, bool)>;
    fn transfer_for(&self, destination: &Location) -> Option<Cow<'_, Transfer>>;

    fn moving(&self, window: &Window) -> bool {
        window.modifiers().shift
    }
}

impl DraggedFiles for FileDrag {
    fn references(&self) -> Vec<(Location, bool)> {
        self.transfer
            .get()
            .map(|t| {
                t.sources
                    .iter()
                    .map(|p| (p.clone(), t.folders.contains(p)))
                    .collect()
            })
            .unwrap_or_default()
    }
    fn transfer_for(&self, _: &Location) -> Option<Cow<'_, Transfer>> {
        self.transfer.get().map(Cow::Borrowed)
    }
}

impl DraggedFiles for ExternalPaths {
    fn references(&self) -> Vec<(Location, bool)> {
        self.paths()
            .iter()
            .filter(|p| p.is_absolute() && p.file_name().is_some())
            .map(|p| (Location::from(p.as_path()), p.is_dir()))
            .collect()
    }
    // GPUI normalizes native file drops to mouse events without modifier flags.
    fn moving(&self, _window: &Window) -> bool {
        #[cfg(target_os = "windows")]
        {
            unsafe extern "system" {
                fn GetAsyncKeyState(key: i32) -> i16;
            }
            unsafe {
                GetAsyncKeyState(0x10 /* VK_SHIFT */) < 0
            }
        }
        #[cfg(target_os = "macos")]
        {
            #[link(name = "CoreGraphics", kind = "framework")]
            unsafe extern "C" {
                fn CGEventSourceFlagsState(state: i32) -> u64;
            }
            // Combined session event flags, kCGEventFlagMaskShift.
            unsafe { CGEventSourceFlagsState(0) & (1 << 17) != 0 }
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            _window.modifiers().shift
        }
    }

    fn transfer_for(&self, destination: &Location) -> Option<Cow<'_, Transfer>> {
        // Shell search results and desktop selections can span multiple folders.
        let mut seen = HashSet::new();
        let sources: Vec<_> = self
            .paths()
            .iter()
            .filter(|p| {
                p.is_absolute()
                    && p.file_name().is_some()
                    && p.parent() != destination.local()
                    && seen.insert(*p)
            })
            .map(|p| Location::from(p.as_path()))
            .collect();
        let directory = sources.first()?.parent()?;
        Some(Cow::Owned(Transfer {
            folders: HashSet::new(),
            sources,
            directory,
        }))
    }
}

struct Preview {
    label: Option<String>,
    offset: Point<Pixels>,
    palette: Palette,
}
impl Render for Preview {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let mut preview = div();
        if let Some(label) = &self.label {
            let op = if window.modifiers().shift {
                tr_static!("file-drag-render-move")
            } else {
                tr_static!("file-drag-render-copy")
            };
            preview = preview
                .relative()
                .left(self.offset.x + px(10.))
                .top(self.offset.y + px(10.))
                .flex()
                .px(px(8.))
                .py(px(3.))
                .rounded(px(4.))
                .bg(p.bg)
                .border_1()
                .border_color(p.accent)
                .text_color(p.fg)
                .text_size(px(12.))
                .child(text(format!("{op} · {label}")));
        }
        preview
    }
}

impl DotDir {
    fn start_file_drag(
        &mut self,
        listing: (u64, u64),
        index: usize,
    ) -> Option<(Transfer, Option<FileDragPaths>, String)> {
        self.file_tab_hover = None;
        let press = self.file_press.take()?;
        if press.listing != listing || press.index != index || self.has_dialog() {
            return None;
        }
        let dir = self.directory_by_id(listing.0)?;
        if dir.generation != listing.1 {
            return None;
        }
        let entry = dir.entries.get(index)?;
        // Shift-click extends the range immediately. A Shift-drag moves the
        // selection as it stood before that click.
        if let Some(before) = press.before_modifier_click {
            dir.marked = before;
        }
        if entry.parent {
            return None;
        }
        let entries = if dir.marked.contains(&entry.path) {
            dir.entries
                .iter()
                .filter(|e| !e.parent && dir.marked.contains(&e.path))
                .collect::<Vec<_>>()
        } else {
            vec![entry]
        };
        let native_paths = dir.path.local().map(|_| {
            FileDragPaths::new(
                entries
                    .iter()
                    .filter_map(|e| Some((e.path.local()?.to_owned(), e.directory))),
            )
        });
        let sources: Vec<_> = entries.iter().map(|e| e.path.clone()).collect();
        let label = if sources.len() == 1 {
            crate::display_name::display_name(&entry.name).into_owned()
        } else {
            crate::tr!("file-drag-start-file-drag-items", count = sources.len())
        };
        Some((
            Transfer {
                folders: entries
                    .iter()
                    .filter(|e| e.directory)
                    .map(|e| e.path.clone())
                    .collect(),
                sources,
                directory: dir.path.clone(),
            },
            native_paths,
            label,
        ))
    }

    pub(crate) fn collection_drop(
        item: Stateful<Div>,
        pane: usize,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        item.on_drop(cx.listener(move |this, drag: &FileDrag, _, cx| {
            this.collect_into(pane, drag.references(), cx)
        }))
        .on_drop(cx.listener(move |this, drag: &ExternalPaths, _, cx| {
            this.collect_into(pane, drag.references(), cx)
        }))
    }
    pub(crate) fn collection_drag(
        item: Stateful<Div>,
        pane: usize,
        key: crate::virtual_panel::Key,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let app = cx.weak_entity();
        item.on_drag(FileDrag::default(), move |drag, offset, _, cx| {
            let label = app.upgrade().and_then(|app| {
                let list = app.read(cx).file_listing(pane)?;
                let entries = if list.marked.contains(&key) {
                    list.originals(true).collect::<Vec<_>>()
                } else {
                    let row = list.rows.iter().find(|r| r.key == key)?;
                    let path = list.original(&key)?;
                    vec![(path.clone(), row.folder)]
                };
                let directory = entries.first()?.0.parent()?;
                let label = if entries.len() == 1 {
                    crate::display_name::display_name(&entries[0].0.label()).into_owned()
                } else {
                    crate::tr!("file-drag-collection-drag-items", count = entries.len())
                };
                if entries.iter().all(|(p, _)| p.local().is_some()) {
                    let _ = drag.native_paths.set(FileDragPaths::new(
                        entries
                            .iter()
                            .filter_map(|(p, d)| Some((p.local()?.to_owned(), *d))),
                    ));
                }
                let _ = drag.transfer.set(Transfer {
                    directory,
                    folders: entries
                        .iter()
                        .filter(|(_, d)| *d)
                        .map(|(p, _)| p.clone())
                        .collect(),
                    sources: entries.into_iter().map(|(p, _)| p).collect(),
                });
                Some(label)
            });
            cx.new(|_| Preview {
                label,
                offset,
                palette,
            })
        })
        .external_drag_payload(|drag: &FileDrag, _, _| {
            drag.native_paths
                .get()
                .cloned()
                .map(ExternalDragPayload::Files)
        })
    }
    pub(super) fn file_drag_source(
        &self,
        item: Stateful<Div>,
        listing: (u64, u64),
        index: usize,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let app = cx.weak_entity();
        let palette = self.palette;
        item.on_drag(FileDrag::default(), move |drag, offset, _, cx| {
            let label = app
                .update(cx, |this, cx| {
                    let (transfer, paths, label) = this.start_file_drag(listing, index)?;
                    if let Some(paths) = paths {
                        let _ = drag.native_paths.set(paths);
                    }
                    let _ = drag.transfer.set(transfer);
                    cx.notify();
                    Some(label)
                })
                .ok()
                .flatten();
            cx.new(|_| Preview {
                label,
                offset,
                palette,
            })
        })
        .external_drag_payload(|drag: &FileDrag, _, _| {
            drag.native_paths
                .get()
                .cloned()
                .map(ExternalDragPayload::Files)
        })
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn export_windows_drag(
        event: &DragMoveEvent<FileDrag>,
        w: &mut Window,
        cx: &mut App,
    ) {
        use std::os::windows::ffi::OsStrExt;
        if Bounds::new(Point::default(), w.viewport_size()).contains(&event.event.position) {
            return;
        }
        let Some(paths) = event.drag(cx).native_paths.get() else {
            return;
        };
        let Ok(count) = u32::try_from(paths.entries().len()) else {
            return;
        };
        let wide: Vec<Vec<u16>> = paths
            .entries()
            .iter()
            .map(|(p, _)| p.as_os_str().encode_wide().chain(Some(0)).collect())
            .collect();
        let pointers: Vec<_> = wide.iter().map(|p| p.as_ptr()).collect();
        unsafe extern "C" {
            fn dotdir_queue_shell_drag(paths: *const *const u16, count: u32) -> i32;
        }
        // The Shell builds an owned data object before the UTF-16 buffers go out of scope.
        if unsafe { dotdir_queue_shell_drag(pointers.as_ptr(), count) } != 0 {
            cx.stop_active_drag(w);
        }
    }

    pub(super) fn file_drop_target(
        &self,
        item: Stateful<Div>,
        listing: (u64, u64),
        row: Option<usize>,
        folder: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let item = item.when(folder, |s| {
            s.drag_over::<FileDrag>(move |s, _, _, _| s.bg(p.selected))
                .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(p.selected))
        });
        let target = move |this: &mut DotDir| {
            let target = this.directory_by_id(listing.0)?;
            if target.generation != listing.1 {
                return None;
            }
            match row {
                Some(index) if folder => target.entries.get(index).map(|e| e.path.clone()),
                _ => Some(target.path.clone()),
            }
        };
        item.on_drop(cx.listener(move |this, drag: &FileDrag, w, cx| {
            if let Some(dest) = target(this) {
                this.finish_file_drop(drag, dest, w, cx);
            }
        }))
        .on_drop(cx.listener(move |this, drag: &ExternalPaths, w, cx| {
            if let Some(dest) = target(this) {
                this.finish_file_drop(drag, dest, w, cx);
            }
        }))
    }

    fn finish_file_drop(
        &mut self,
        drag: &impl DraggedFiles,
        dest: Location,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.file_tab_hover = None;
        if self.has_dialog() || self.operation.active().is_some() {
            return;
        }
        if let Some(transfer) = drag.transfer_for(&dest) {
            let moving = drag.moving(w);
            w.activate_window();
            if let Err(e) =
                self.drop_files(&transfer.sources, &transfer.directory, dest, moving, w, cx)
            {
                self.report_error(
                    tr_static!("file-drag-finish-file-drop-could-not-transfer-files"),
                    &e,
                    cx,
                );
            }
        }
    }

    pub(crate) fn drop_files_on_tab(
        &mut self,
        pane: usize,
        id: u64,
        drag: &impl DraggedFiles,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_dialog() || self.operation.active().is_some() {
            return;
        }
        let Some((index, tab)) = self.panes[pane]
            .tabs
            .iter()
            .enumerate()
            .find(|(_, tab)| tab.id() == id)
        else {
            return;
        };
        if matches!(&tab.content,TabContent::Listing{snapshot,..} if snapshot.accepts_references())
        {
            self.set_tab(pane, index, w, cx);
            self.collect_into(pane, drag.references(), cx);
            return;
        }
        let TabContent::Directory(browser) = &tab.content else {
            return;
        };
        let dest = browser.current().path.clone();
        self.set_tab(pane, index, w, cx);
        self.finish_file_drop(drag, dest, w, cx);
    }

    fn tab_at_pointer(&self, pane: usize, pointer: Point<Pixels>) -> Option<usize> {
        let strip = &self.tab_strip_scrolls[pane].handle;
        if !strip.bounds().contains(&pointer) {
            return None;
        }
        let in_strip = pointer - strip.offset();
        (0..self.panes[pane].tabs.len()).find(|&i| {
            strip
                .bounds_for_item(i)
                .is_some_and(|b| b.contains(&in_strip))
        })
    }

    pub(crate) fn hover_file_drag_over_tabs(
        &mut self,
        pane: usize,
        position: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = self
            .tab_at_pointer(pane, position)
            .filter(|&i| self.panes[pane].active != i || self.active != pane)
            .map(|i| self.panes[pane].tabs[i].id());
        let hover = &mut self.file_tab_hover;
        let owns_timer = hover.as_ref().is_some_and(|h| h.pane == pane);
        let Some(tab) = tab else {
            if owns_timer {
                hover.take();
            }
            return;
        };
        if owns_timer && hover.as_ref().is_some_and(|h| h.tab == tab) {
            return;
        }
        let timer = cx.spawn_in(w, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let _ = cx.update(|w, cx| {
                let _ = this.update(cx, |this, cx| {
                    if cx.has_active_drag()
                        && !this.has_dialog()
                        && let Some(i) = this.tab_at_pointer(pane, w.mouse_position())
                        && this.panes[pane].tabs[i].id() == tab
                    {
                        this.set_tab(pane, i, w, cx);
                    }
                });
            });
        });
        *hover = Some(TabHover {
            pane,
            tab,
            _timer: timer,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{DraggedFiles, ExternalPaths, Location};

    #[test]
    fn shell_drop_preserves_files_from_multiple_folders_and_ignores_self_copies() {
        let temp = tempfile::tempdir().unwrap();
        let dest = temp.path().join("target");
        let a = temp.path().join("first/a.txt");
        let b = temp.path().join("second/b.txt");
        let paths = ExternalPaths(
            [a.clone(), dest.join("already-here"), b.clone(), a.clone()]
                .into_iter()
                .collect(),
        );
        let destination = Location::from(dest);
        let transfer = paths.transfer_for(&destination).unwrap();
        assert_eq!(transfer.sources, vec![Location::from(a), Location::from(b)]);
        assert!(
            ExternalPaths::default()
                .transfer_for(&destination)
                .is_none()
        );
    }
}
