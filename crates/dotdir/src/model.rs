use crate::archive::{Location, SavedLocation};
use crate::filesystems::Filesystems;
use dotdir_core::copy::CancelToken;
use dotdir_core::ops::{EntryInfo, EntryKind};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) const PANEL_MARGIN: f32 = 4.;
pub(crate) const PANEL_SPLITTER_WIDTH: f32 = 9.;
pub(crate) const OUTPUT_HEIGHT: f32 = 160.;
pub(crate) const TAB_HEIGHT: f32 = 28.;
pub(crate) const TERMINAL_ROW_HEIGHT: f32 = 18.;
pub(crate) const TERMINAL_PADDING: f32 = 4.;
pub(crate) const COMMAND_LINE_HEIGHT: f32 = TERMINAL_ROW_HEIGHT + 2. * TERMINAL_PADDING;
pub(crate) const TERMINAL_CHROME: f32 = TAB_HEIGHT + 2. * TERMINAL_PADDING;
pub(crate) const DEFAULT_TERMINAL_HEIGHT: f32 = TERMINAL_CHROME + 11. * TERMINAL_ROW_HEIGHT;

/// Only the text area snaps. Round the upper limit down so the last row fits.
pub(crate) fn snapped_terminal_height(requested: f32, available: f32) -> f32 {
    let rows = ((requested - TERMINAL_CHROME) / TERMINAL_ROW_HEIGHT).round();
    let limit = ((available - TERMINAL_CHROME) / TERMINAL_ROW_HEIGHT).floor();
    TERMINAL_CHROME + rows.clamp(4., limit.max(4.)) * TERMINAL_ROW_HEIGHT
}

const MIN_PANEL_WIDTH: f32 = 260.;

fn panel_space(viewport_width: f32) -> f32 {
    (viewport_width - 2. * PANEL_MARGIN - PANEL_SPLITTER_WIDTH).max(0.)
}

pub(crate) fn panel_widths(viewport_width: f32, split: f32) -> [f32; 2] {
    let width = panel_space(viewport_width);
    let min = MIN_PANEL_WIDTH.min(width / 2.);
    let left = (width * split).clamp(min, width - min);
    [left, width - left]
}

pub(crate) fn panel_split_at(viewport_width: f32, pointer_x: f32) -> Option<f32> {
    let width = panel_space(viewport_width);
    if width <= 2. * MIN_PANEL_WIDTH {
        return None;
    }
    const CENTER_SNAP_DISTANCE: f32 = 8.;
    if (pointer_x - viewport_width / 2.).abs() <= CENTER_SNAP_DISTANCE {
        return Some(0.5);
    }
    let left = pointer_x - PANEL_MARGIN - PANEL_SPLITTER_WIDTH / 2.;
    let min = MIN_PANEL_WIDTH / width;
    Some((left / width).clamp(min, 1. - min))
}

#[derive(Debug, Clone)]
pub struct Entry {
    /// Git reported a missing tracked path. Never pass this row to disk operations.
    pub deleted: bool,
    pub name: String,
    pub path: Location,
    pub directory: bool,
    pub symlink: bool,
    pub size: u64,
    pub modified: f64,
    pub hidden: bool,
    pub parent: bool,
    pub loading: bool,
    pub mode: u32,
}

impl Entry {
    // Size and system-open actions operate on the current folder for "..".
    // Navigation still follows the entry's actual parent path.
    pub fn path_or_current<'a>(&'a self, current: &'a Location) -> &'a Location {
        if self.parent { current } else { &self.path }
    }
}

fn parent_entry(path: &Location) -> Option<Entry> {
    Some(Entry {
        deleted: false,
        name: "..".into(),
        path: path.parent()?,
        directory: true,
        symlink: false,
        size: 0,
        modified: 0.,
        hidden: false,
        parent: true,
        loading: false,
        mode: 0,
    })
}

#[cfg(test)]
pub fn read_directory(path: &Path, hidden: bool, sort: SortOrder) -> anyhow::Result<Vec<Entry>> {
    read_sorted(path, hidden, sort, &Sorting::default(), &CancelToken::new())
}
use crate::sorting::Sorting;
fn read_sorted(
    path: &Path,
    hidden: bool,
    sort: SortOrder,
    rules: &Sorting,
    cancel: &CancelToken,
) -> anyhow::Result<Vec<Entry>> {
    let items = dotdir_core::ops::entries_cancellable(
        path.to_str()
            .ok_or_else(|| anyhow::anyhow!("Folder is not valid UTF-8"))?,
        cancel,
    )?
    .into_iter()
    .filter(|e| hidden || !e.hidden)
    .map(|e: EntryInfo| {
        // Join the exact name: the lossy display name could alias another file.
        let child = path.join(&e.file_name);
        Entry {
            deleted: false,
            directory: matches!(e.kind, EntryKind::Directory)
                || (matches!(e.kind, EntryKind::Symlink) && child.is_dir()),
            symlink: matches!(e.kind, EntryKind::Symlink),
            path: child.into(),
            name: e.name,
            size: e.size as u64,
            modified: e.mtime_ms,
            hidden: e.hidden,
            parent: false,
            loading: false,
            mode: e.mode,
        }
    })
    .collect::<Vec<_>>();
    Ok(sort_entries(&path.into(), items, sort, rules))
}

pub fn read_location(
    path: &Location,
    filesystems: &Filesystems,
    hidden: bool,
    sort: SortOrder,
) -> anyhow::Result<Vec<Entry>> {
    read_location_sorted(path, filesystems, hidden, sort, &Sorting::default())
}
pub fn read_location_sorted(
    path: &Location,
    filesystems: &Filesystems,
    hidden: bool,
    sort: SortOrder,
    rules: &Sorting,
) -> anyhow::Result<Vec<Entry>> {
    read_location_sorted_cancellable(path, filesystems, hidden, sort, rules, &CancelToken::new())
}
pub fn read_location_sorted_cancellable(
    path: &Location,
    filesystems: &Filesystems,
    hidden: bool,
    sort: SortOrder,
    rules: &Sorting,
    cancel: &CancelToken,
) -> anyhow::Result<Vec<Entry>> {
    if cancel.is_cancelled() {
        anyhow::bail!("Folder read cancelled");
    }
    match path {
        Location::Local(path) => read_sorted(path, hidden, sort, rules, cancel),
        Location::Archive { archive, member } => {
            let items = archive
                .list_cancellable(member, filesystems, cancel)?
                .into_iter()
                .filter_map(|(path, member)| {
                    let is_hidden = member.name.starts_with('.');
                    (hidden || !is_hidden).then_some(Entry {
                        deleted: false,
                        path,
                        name: member.name,
                        directory: member.directory,
                        symlink: member.symlink,
                        size: member.size,
                        modified: member.modified,
                        hidden: is_hidden,
                        parent: false,
                        loading: false,
                        mode: 0,
                    })
                })
                .collect();
            Ok(sort_entries(path, items, sort, rules))
        }
        Location::Provider(address) => {
            let items = filesystems
                .read_directory_cancellable(address, cancel)?
                .into_iter()
                .filter_map(|item| {
                    let is_hidden = item.name.starts_with('.');
                    (hidden || !is_hidden).then(|| Entry {
                        deleted: false,
                        path: Location::Provider(address.child(item.name.clone())),
                        name: item.name,
                        directory: item.directory,
                        size: item.size,
                        modified: item.modified_ms as f64,
                        hidden: is_hidden,
                        parent: false,
                        loading: false,
                        symlink: false,
                        mode: 0,
                    })
                })
                .collect();
            Ok(sort_entries(path, items, sort, rules))
        }
    }
}

fn sort_entries(
    path: &Location,
    mut items: Vec<Entry>,
    sort: SortOrder,
    rules: &Sorting,
) -> Vec<Entry> {
    rules.sort(&mut items, sort);
    if let Some(parent) = parent_entry(path) {
        items.insert(0, parent);
    }
    items
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum SortOrder {
    #[default]
    Name,
    Size,
    Modified,
    Extension,
}

/// Presentation is independent for each pane. Brief retains the original layout.
#[derive(
    schemars::JsonSchema, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum Presentation {
    #[default]
    Brief,
    Icons,
    Details,
    Columns,
}
impl Presentation {
    pub const ALL: [Self; 4] = [Self::Brief, Self::Icons, Self::Details, Self::Columns];
    pub fn label(self) -> &'static str {
        match self {
            Self::Brief => tr_static!("model-label-brief"),
            Self::Icons => tr_static!("model-label-large-icons"),
            Self::Details => tr_static!("model-label-details"),
            Self::Columns => tr_static!("model-label-columns"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    First,
    Last,
}

#[derive(Debug, Clone, Copy)]
pub struct PanelLayout {
    pub presentation: Presentation,
    pub rows: usize,
    pub columns: usize,
    pub cell_height: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct ShiftSelection {
    directory: u64,
    mark: bool,
}

impl PanelLayout {
    pub fn new(presentation: Presentation, width: f32, height: f32) -> Self {
        let header = if matches!(presentation, Presentation::Details | Presentation::Columns) {
            26.
        } else {
            0.
        };
        Self::body(presentation, width, height - header)
    }
    pub fn body(presentation: Presentation, width: f32, height: f32) -> Self {
        let cell_height = if presentation == Presentation::Icons {
            116.
        } else {
            26.
        };
        let rows = (height / cell_height).floor().max(1.) as usize;
        let columns = match presentation {
            Presentation::Brief => (width / 240.).floor().max(1.) as usize,
            Presentation::Icons => (width / 112.).floor().max(1.) as usize,
            _ => 1,
        };
        Self {
            presentation,
            rows,
            columns,
            cell_height,
        }
    }
    /// Brief fills a viewport downwards, icons fill each row across.
    pub fn cell_index(self, line: usize, column: usize) -> usize {
        if self.presentation == Presentation::Brief {
            column * self.rows + line
        } else {
            line * self.columns + column
        }
    }
    pub fn delta(self, command: Motion) -> isize {
        let row_major = self.presentation == Presentation::Icons;
        match command {
            Motion::Up => {
                if row_major {
                    -(self.columns as isize)
                } else {
                    -1
                }
            }
            Motion::Down => {
                if row_major {
                    self.columns as isize
                } else {
                    1
                }
            }
            Motion::Left => {
                if row_major {
                    -1
                } else if self.presentation == Presentation::Brief {
                    -(self.rows as isize)
                } else {
                    0
                }
            }
            Motion::Right => {
                if row_major {
                    1
                } else if self.presentation == Presentation::Brief {
                    self.rows as isize
                } else {
                    0
                }
            }
            Motion::PageUp => -((self.rows * self.columns) as isize),
            Motion::PageDown => (self.rows * self.columns) as isize,
            Motion::First | Motion::Last => 0,
        }
    }
    pub fn reveal(self, view: &mut PanelViewport) {
        if self.presentation != Presentation::Icons {
            let capacity = self.rows * self.columns;
            if view.cursor < view.top {
                view.top = view.cursor;
            }
            if view.cursor >= view.top + capacity {
                view.top = view.cursor + 1 - capacity;
            }
            view.top = view.top.min(view.len.saturating_sub(capacity));
            return;
        }
        let cursor_row = view.cursor / self.columns;
        let mut top_row = view.top / self.columns;
        if cursor_row < top_row {
            top_row = cursor_row;
        }
        if cursor_row >= top_row + self.rows {
            top_row = cursor_row + 1 - self.rows;
        }
        let total_rows = view.len.div_ceil(self.columns);
        view.top = top_row.min(total_rows.saturating_sub(self.rows)) * self.columns;
    }
    pub fn navigate(self, view: &mut PanelViewport, command: Motion) {
        // Brief columns are filled vertically. Crossing a viewport edge shifts
        // a whole column so the cursor keeps its screen row and column.
        if self.presentation == Presentation::Brief {
            let capacity = self.rows * self.columns;
            let max_top = view.len.saturating_sub(capacity);
            if command == Motion::Right && view.cursor >= view.top + capacity - self.rows {
                view.top = view.top.saturating_add(self.rows).min(max_top);
            } else if command == Motion::Left && view.cursor < view.top + self.rows {
                view.top = view.top.saturating_sub(self.rows).min(max_top);
            }
        }
        match command {
            Motion::First | Motion::Last => {
                view.icon_scroll = None;
                view.wheel_remainder = 0.;
                view.cursor = if command == Motion::First {
                    0
                } else {
                    view.len.saturating_sub(1)
                };
            }
            _ => {
                view.wheel_remainder = 0.;
                view.cursor = view
                    .cursor
                    .saturating_add_signed(self.delta(command))
                    .min(view.len.saturating_sub(1));
            }
        }
        self.reveal(view);
    }
    pub fn scroll_view(self, view: &mut PanelViewport, pixels: f32) -> bool {
        if !pixels.is_finite() {
            return false;
        }
        view.wheel_remainder += pixels / self.cell_height;
        let steps = view.wheel_remainder.round() as isize;
        view.wheel_remainder -= steps as f32;
        if steps == 0 {
            return false;
        }
        let previous = (view.cursor, view.top);
        let stride = if self.presentation == Presentation::Icons {
            self.columns
        } else {
            1
        };
        view.cursor = view
            .cursor
            .saturating_add_signed(steps.saturating_mul(stride as isize))
            .min(view.len.saturating_sub(1));
        let moved_rows = (view.cursor / stride) as isize - (previous.0 / stride) as isize;
        view.top = (view.top / stride).saturating_add_signed(moved_rows) * stride;
        self.reveal(view);
        previous != (view.cursor, view.top)
    }

    pub fn ensure_visible(self, directory: &mut Directory) {
        directory.update_view(|v| self.reveal(v))
    }
    pub fn move_cursor(self, directory: &mut Directory, command: Motion) {
        directory.update_view(|v| self.navigate(v, command))
    }
    pub fn scroll_pixels(self, directory: &mut Directory, pixels: f32) -> bool {
        directory.update_view(|v| self.scroll_view(v, pixels))
    }
    pub fn extend_selection(
        self,
        directory: &mut Directory,
        command: Motion,
        previous_selection: Option<ShiftSelection>,
    ) -> Option<ShiftSelection> {
        let start = directory.cursor;
        let focused = directory.cursor_entry()?;
        let selection = previous_selection
            .filter(|selection| selection.directory == directory.id)
            .unwrap_or_else(|| ShiftSelection {
                directory: directory.id,
                mark: !directory.marked.contains(&focused.path),
            });
        self.move_cursor(directory, command);
        let end = directory.cursor;
        // Single-step arrows mark entries as the cursor passes them. Jumps
        // also mark their destination, as does an arrow at the list boundary.
        let exclude_destination = start != end && matches!(command, Motion::Up | Motion::Down);
        for index in start.min(end)..=start.max(end) {
            let entry = &directory.entries[index];
            if entry.deleted || entry.parent || (exclude_destination && index == end) {
                continue;
            }
            if selection.mark {
                directory.marked.insert(entry.path.clone());
            } else {
                directory.marked.remove(&entry.path);
            }
        }
        Some(selection)
    }
}

/// Transient viewport state shared by directories and provider snapshots.
/// Identity, selection and the underlying records stay with the data source.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PanelViewport {
    pub top: usize,
    pub cursor: usize,
    pub len: usize,
    wheel_remainder: f32,
    icon_scroll: Option<IconScroll>,
}
impl PanelViewport {
    pub fn icon_scroll_position(
        &mut self,
        layout: PanelLayout,
        reduce_motion: bool,
        now: Instant,
    ) -> (f32, bool) {
        let target = (self.top / layout.columns) as f32;
        let max = self
            .len
            .div_ceil(layout.columns)
            .saturating_sub(layout.rows) as f32;
        let previous = self.icon_scroll.filter(|scroll| {
            !reduce_motion
                && scroll.rows == layout.rows
                && scroll.columns == layout.columns
                && scroll.target <= max
        });
        let scroll = if let Some(previous) = previous.filter(|scroll| scroll.target == target) {
            previous
        } else {
            IconScroll {
                from: previous.map_or(target, |scroll| scroll.position(now)),
                target,
                started: now,
                rows: layout.rows,
                columns: layout.columns,
            }
        };
        self.icon_scroll = Some(scroll);
        let position = scroll.position(now);
        (position, position != target)
    }
}
const ICON_SCROLL_DURATION: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, Copy)]
struct IconScroll {
    from: f32,
    target: f32,
    started: Instant,
    rows: usize,
    columns: usize,
}

impl IconScroll {
    fn position(self, now: Instant) -> f32 {
        let progress = (now.duration_since(self.started).as_secs_f32()
            / ICON_SCROLL_DURATION.as_secs_f32())
        .min(1.);
        self.target + (self.from - self.target) * (1. - progress).powi(3)
    }
}

pub(crate) const PREVIOUS_LISTING_DURATION: Duration = Duration::from_millis(100);

#[derive(Debug, Clone)]
struct PreviousListing {
    path: Location,
    entries: Arc<Vec<Entry>>,
    cursor: usize,
    top: usize,
    icon_scroll: Option<IconScroll>,
    marked: HashSet<Location>,
    retained_at: Instant,
}

#[derive(Debug, Clone)]
pub struct Directory {
    // Resolve symlinks on the listing worker, never on each paint.
    pub settings_root: Option<PathBuf>,
    pub canonical_folder: Option<PathBuf>,
    pub is_workspace_root: bool,
    pub id: u64,
    pub path: Location,
    pub entries: Arc<Vec<Entry>>,
    previous_listing: Option<PreviousListing>,
    pub(crate) show_parent: bool,
    pub cursor: usize,
    pub top: usize,
    wheel_remainder: f32,
    icon_scroll: Option<IconScroll>,
    pub marked: HashSet<Location>,
    pub generation: u64,
    pub loading: bool,
    pub error: Option<String>,
    pub restore_name: Option<String>,
    pub restore_top: Option<String>,
    pub sort: SortOrder,
    cancel: CancelToken,
}
impl Directory {
    pub fn new(id: u64, path: Location) -> Self {
        Self {
            id,
            path,
            entries: Arc::new(vec![]),
            settings_root: None,
            canonical_folder: None,
            is_workspace_root: false,
            previous_listing: None,
            show_parent: true,
            cursor: 0,
            top: 0,
            wheel_remainder: 0.,
            icon_scroll: None,
            marked: HashSet::new(),
            generation: 0,
            loading: false,
            error: None,
            restore_name: None,
            restore_top: None,
            sort: SortOrder::Name,
            cancel: CancelToken::new(),
        }
    }
    pub fn is_restricted(&self, settings: &Settings) -> bool {
        self.canonical_folder
            .as_deref()
            .is_some_and(|path| settings.trust_source(path).is_none())
    }
    /// Disk commands see only live entries. Navigation and preview can use the full list.
    pub fn focused(&self) -> Option<&Entry> {
        self.cursor_entry().filter(|e| !e.deleted)
    }
    pub fn cursor_entry(&self) -> Option<&Entry> {
        self.entries.get(self.cursor)
    }
    pub fn system_open_target(&self) -> Option<(Location, bool)> {
        let entry = self.focused()?;
        Some((entry.path_or_current(&self.path).clone(), entry.parent))
    }
    pub fn selected(&self) -> Vec<Entry> {
        if self.marked.is_empty() {
            self.focused()
                .filter(|e| !e.parent && !e.deleted)
                .cloned()
                .into_iter()
                .collect()
        } else {
            self.entries
                .iter()
                .filter(|e| !e.deleted && !e.parent && self.marked.contains(&e.path))
                .cloned()
                .collect()
        }
    }
    pub fn apply(&mut self, generation: u64, result: anyhow::Result<Vec<Entry>>) {
        if generation != self.generation {
            return;
        }
        self.loading = false;
        self.previous_listing = None;
        match result {
            Ok(mut entries) => {
                if !self.show_parent {
                    entries.retain(|entry| !entry.parent);
                }
                let restore = self
                    .restore_name
                    .take()
                    .or_else(|| self.cursor_entry().map(|e| e.name.clone()));
                self.cursor = restore
                    .and_then(|name| entries.iter().position(|e| e.name == name))
                    .unwrap_or(self.cursor.min(entries.len().saturating_sub(1)));
                if let Some(first) = self.restore_top.take() {
                    self.top = entries
                        .iter()
                        .position(|e| e.name == first)
                        .unwrap_or(self.cursor);
                }
                self.marked.retain(|p| entries.iter().any(|e| &e.path == p));
                self.entries = Arc::new(entries);
                self.error = None;
            }
            Err(e) => {
                self.error = Some(e.to_string());
            }
        }
    }
    pub fn navigate(&mut self, path: Location) {
        if self.path == path {
            return;
        }
        self.cancel.cancel();
        self.cancel = CancelToken::new();
        self.previous_listing = self.retain_listing(&path, Instant::now());
        let old = self.path.clone();
        self.restore_name = if old.parent().as_ref() == Some(&path) {
            old.file_name().map(|n| n.to_string_lossy().into_owned())
        } else {
            None
        };
        self.restore_top = None;
        self.path = path;
        self.canonical_folder = None;
        self.is_workspace_root = false;
        self.cursor = 0;
        self.top = 0;
        self.wheel_remainder = 0.;
        self.icon_scroll = None;
        self.marked.clear();
        self.entries = Arc::new(vec![]);
        self.error = None;
    }

    pub(crate) fn begin_loading(&mut self) {
        self.cancel.cancel();
        self.cancel = CancelToken::new();
        self.loading = true;
        self.error = None;
        if self.show_parent
            && self.entries.is_empty()
            && let Some(parent) = parent_entry(&self.path)
        {
            Arc::make_mut(&mut self.entries).insert(0, parent);
        }
    }

    pub(crate) fn cancel_listing(&mut self) {
        self.cancel.cancel();
        self.generation += 1;
        self.loading = false;
        self.previous_listing = None;
    }

    pub(crate) fn loading_cancel(&self) -> CancelToken {
        self.cancel.clone()
    }

    /// Add a display-only row after the parent entry while a listing loads.
    pub(crate) fn insert_loading_entry(&mut self) {
        if !self.loading {
            return;
        }
        let index = usize::from(self.entries.first().is_some_and(|entry| entry.parent));
        if self.entries.len() > index {
            return;
        }
        let path = self.path.clone();
        Arc::make_mut(&mut self.entries).insert(
            index,
            Entry {
                deleted: false,
                name: "Loading…".into(),
                path,
                directory: false,
                symlink: false,
                size: 0,
                modified: 0.,
                hidden: false,
                parent: false,
                loading: true,
                mode: 0,
            },
        );
    }

    fn retain_listing(&self, next: &Location, now: Instant) -> Option<PreviousListing> {
        if self.path.host_path().is_none() || next.host_path().is_none() {
            return None;
        }
        if self.entries.is_empty() {
            return self
                .previous_listing
                .as_ref()
                .filter(|previous| now < previous.retained_at + PREVIOUS_LISTING_DURATION)
                .cloned();
        }
        Some(PreviousListing {
            path: self.path.clone(),
            entries: self.entries.clone(),
            cursor: self.cursor,
            top: self.top,
            icon_scroll: self.icon_scroll,
            marked: self.marked.clone(),
            retained_at: now,
        })
    }

    pub(crate) fn retained_path(&self, now: Instant) -> Option<&Location> {
        self.previous_listing
            .as_ref()
            .filter(|p| now < p.retained_at + PREVIOUS_LISTING_DURATION)
            .map(|p| &p.path)
    }
    /// Called on the rendering copy. The live entries remain empty until the read completes.
    pub(crate) fn into_display(mut self, now: Instant) -> (Self, Option<Instant>) {
        let Some(previous) = self
            .previous_listing
            .take()
            .filter(|previous| now < previous.retained_at + PREVIOUS_LISTING_DURATION)
        else {
            return (self, None);
        };
        self.path = previous.path;
        self.entries = previous.entries;
        self.cursor = previous.cursor;
        self.top = previous.top;
        self.icon_scroll = previous.icon_scroll;
        self.marked = previous.marked;
        (self, Some(previous.retained_at))
    }
    pub fn move_cursor(&mut self, delta: isize) {
        self.wheel_remainder = 0.;
        self.cursor = self
            .cursor
            .saturating_add_signed(delta)
            .min(self.entries.len().saturating_sub(1));
    }

    fn update_view<T>(&mut self, update: impl FnOnce(&mut PanelViewport) -> T) -> T {
        let mut view = PanelViewport {
            cursor: self.cursor,
            top: self.top,
            len: self.entries.len(),
            wheel_remainder: self.wheel_remainder,
            icon_scroll: self.icon_scroll,
        };
        let result = update(&mut view);
        self.cursor = view.cursor;
        self.top = view.top;
        self.wheel_remainder = view.wheel_remainder;
        self.icon_scroll = view.icon_scroll;
        result
    }
    pub fn icon_scroll_position(
        &mut self,
        layout: PanelLayout,
        reduce_motion: bool,
        now: Instant,
    ) -> (f32, bool) {
        self.update_view(|view| view.icon_scroll_position(layout, reduce_motion, now))
    }
    pub fn reset_icon_scroll(&mut self) {
        self.icon_scroll = None;
    }
    pub fn ensure_visible(&mut self, rows: usize, columns: usize) {
        PanelLayout {
            presentation: Presentation::Brief,
            rows: rows.max(1),
            columns: columns.max(1),
            cell_height: 26.,
        }
        .ensure_visible(self);
    }
    pub fn toggle_mark(&mut self) {
        if let Some(entry) = self.focused().filter(|e| !e.parent && !e.deleted) {
            let path = entry.path.clone();
            if !self.marked.remove(&path) {
                self.marked.insert(path);
            }
        }
    }
    pub fn select_all(&mut self) {
        self.marked = self
            .entries
            .iter()
            .filter(|e| !e.parent && !e.deleted)
            .map(|e| e.path.clone())
            .collect();
    }
}

#[derive(Debug, Clone)]
pub(crate) struct DirectoryStop {
    pub path: Location,
    pub cursor: Option<String>,
    pub first: Option<String>,
}
impl DirectoryStop {
    fn capture(d: &Directory) -> Self {
        Self {
            path: d.path.clone(),
            cursor: d
                .restore_name
                .clone()
                .or_else(|| d.focused().map(|e| e.name.clone())),
            first: d
                .restore_top
                .clone()
                .or_else(|| d.entries.get(d.top).map(|e| e.name.clone())),
        }
    }
}
#[derive(Debug, Clone, Default)]
pub(crate) struct DirectoryHistory {
    back: Vec<DirectoryStop>,
    forward: Vec<DirectoryStop>,
}
impl DirectoryHistory {
    pub fn can_go(&self, back: bool) -> bool {
        if back {
            !self.back.is_empty()
        } else {
            !self.forward.is_empty()
        }
    }
    pub fn traverse(&mut self, current: &Directory, back: bool) -> Option<DirectoryStop> {
        let (from, to) = if back {
            (&mut self.back, &mut self.forward)
        } else {
            (&mut self.forward, &mut self.back)
        };
        let next = from.pop()?;
        to.push(DirectoryStop::capture(current));
        Some(next)
    }
}

/// Every column has its own cursor, selection, generation and watch ID.
/// File operations always use `current`, including when a child is being previewed.
#[derive(Debug, Clone)]
pub struct DirectoryBrowser {
    pub(crate) history: DirectoryHistory,
    pub id: u64,
    pub columns: Vec<Directory>,
    pub restored_scroll: f32,
    pub active: usize,
}
impl DirectoryBrowser {
    pub fn new(id: u64, path: Location) -> Self {
        Self {
            id,
            history: Default::default(),
            columns: vec![Directory::new(id, path)],
            restored_scroll: 0.,
            active: 0,
        }
    }
    pub fn record_destination(&mut self, path: &Location) {
        if &self.current().path == path {
            return;
        }
        let stop = DirectoryStop::capture(self.current());
        self.history.back.push(stop);
        if self.history.back.len() > 256 {
            self.history.back.remove(0);
        }
        self.history.forward.clear();
    }
    pub fn select_column(&mut self, index: usize) {
        if index != self.active {
            let Some(next) = self.columns.get(index) else {
                return;
            };
            self.record_destination(&next.path.clone());
            self.active = index;
        }
    }
    pub fn current(&self) -> &Directory {
        &self.columns[self.active]
    }
    pub fn current_mut(&mut self) -> &mut Directory {
        &mut self.columns[self.active]
    }
    pub fn reconcile(&mut self) {
        for index in 1..self.columns.len() {
            let parent = &self.columns[index - 1];
            // Restored columns load independently and can finish out of order.
            if parent.loading || parent.error.is_some() {
                continue;
            }
            if !parent
                .focused()
                .is_some_and(|entry| self.columns[index].path.matches_listing_entry(&entry.path))
            {
                self.columns.truncate(index);
                break;
            }
        }
        self.active = self.active.min(self.columns.len() - 1);
    }
    pub fn collapse(&mut self) {
        let mut current = self.columns.remove(self.active);
        if !current.show_parent {
            current.show_parent = true;
            if !current.entries.iter().any(|entry| entry.parent)
                && let Some(parent) = parent_entry(&current.path)
            {
                // Preserve the focused file and viewport when a child becomes
                // the first column (including when leaving Columns mode).
                if !current.entries.is_empty() {
                    current.cursor += 1;
                    current.top += 1;
                }
                Arc::make_mut(&mut current.entries).insert(0, parent);
            }
        }
        self.columns = vec![current];
        self.active = 0;
    }
    /// Keep an existing child and its cursor when the selected path is unchanged.
    /// Otherwise replace the entire branch to its right, rejecting stale reads by ID.
    pub fn preview(&mut self, child_id: u64) -> Option<u64> {
        let path = self
            .current()
            .focused()
            .filter(|e| !e.parent && !e.deleted)
            .and_then(|e| {
                if e.directory {
                    return Some(e.path.clone());
                }
                self.columns
                    .get(self.active + 1)
                    .filter(|child| {
                        child.path.archive_source().is_some()
                            && child.path.matches_listing_entry(&e.path)
                    })
                    .map(|child| child.path.clone())
            });
        self.preview_path(child_id, path)
    }
    pub fn preview_path(&mut self, child_id: u64, path: Option<Location>) -> Option<u64> {
        if self.columns.get(self.active + 1).map(|d| &d.path) == path.as_ref() {
            return None;
        }
        let previous = path.as_ref().and_then(|path| {
            self.columns
                .get(self.active + 1)?
                .retain_listing(path, Instant::now())
        });
        self.columns.truncate(self.active + 1);
        path.map(|path| {
            let mut child = Directory::new(child_id, path);
            child.previous_listing = previous;
            child.show_parent = false;
            child.sort = self.current().sort;
            self.columns.push(child);
            child_id
        })
    }
}

#[derive(schemars::JsonSchema, Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrustUsage {
    pub last_used: u64,
    pub follow_definitions: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added_from: Option<PathBuf>,
}

pub fn trust_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Workspace trust grants and their bookkeeping, persisted in the profile state database.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrustState {
    pub trusted_folders: Vec<PathBuf>,
    pub trust_usage: BTreeMap<PathBuf, TrustUsage>,
}

#[derive(schemars::JsonSchema, Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
#[schemars(deny_unknown_fields)]
pub struct Settings {
    pub toolbar: crate::toolbar_layout::Settings,
    pub theme: String,
    pub keymap: Option<String>,
    pub vim_mode: bool,
    /// Keep local text snapshots for recovery after saving.
    pub local_history: bool,
    /// File name or absolute path globs excluded from local history.
    pub local_history_exclude: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_theme: Option<crate::vscode_theme::ThemeSource>,
    pub icon_theme: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_theme_id: Option<String>,
    pub show_hidden: bool,
    pub presentations: [Presentation; 2],
    #[serde(skip)]
    pub(crate) source_digest: Option<[u8; 32]>,
    /// Preferred read-only viewer for each file extension or extensionless filename.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub viewer_presentations: BTreeMap<String, crate::viewer_presentation::Presentation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_font_family: Option<String>,
    pub font_size: f32,
    pub panel_wheel_sensitivity: u16,
    pub left: Vec<SavedLocation>,
    pub right: Vec<SavedLocation>,
    pub left_active: usize,
    pub right_active: usize,
    pub active_pane: usize,
    pub panel_split: f32,
    pub terminal_height: f32,
    pub archive_password_cache_minutes: u64,
    /// Largest remote archive to copy into the disposable local cache, in MB.
    /// Zero disables the cache.
    pub remote_archive_cache_mb: u64,
    /// Ask before Enter opens a program, script, installer or link file.
    pub confirm_run_programs: bool,
    /// Expand the viewer or editor across both panels when opening a file with F3 or F4.
    pub full_width_editor: bool,
    /// Folders whose code language servers and VS Code extensions may run,
    /// for example build scripts. Subfolders are trusted too. Loaded from the
    /// profile state database. Settings files never grant trust.
    #[serde(skip)]
    #[schemars(skip)]
    pub trusted_folders: Vec<PathBuf>,
    /// Last use and optional definition navigation policy for each explicit folder grant.
    #[serde(skip)]
    #[schemars(skip)]
    pub trust_usage: BTreeMap<PathBuf, TrustUsage>,
    #[serde(rename = "pathAliases", skip_serializing_if = "BTreeMap::is_empty")]
    pub path_aliases: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remote_connections: Vec<dotdir_remote::Profile>,
    pub vscode: crate::extension_adapter::Settings,
}
impl Default for Settings {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        Self {
            toolbar: Default::default(),
            theme: crate::theme::DEFAULT_THEME.into(),
            color_theme: None,
            keymap: None,
            vim_mode: false,
            local_history: false,
            local_history_exclude: vec![],
            icon_theme: None,
            icon_theme_id: None,
            show_hidden: true,
            presentations: [Presentation::Brief; 2],
            source_digest: None,
            viewer_presentations: BTreeMap::new(),
            ui_font_family: None,
            font_size: 13.,
            panel_wheel_sensitivity: 100,
            left: vec![SavedLocation::Local(home.clone())],
            right: vec![SavedLocation::Local(home)],
            left_active: 0,
            right_active: 0,
            active_pane: 0,
            panel_split: 0.5,
            terminal_height: DEFAULT_TERMINAL_HEIGHT,
            archive_password_cache_minutes: crate::archive_passwords::DEFAULT_MINUTES,
            remote_archive_cache_mb: 16,
            confirm_run_programs: true,
            full_width_editor: true,
            trusted_folders: Vec::new(),
            trust_usage: BTreeMap::new(),
            path_aliases: BTreeMap::new(),
            remote_connections: Vec::new(),
            vscode: Default::default(),
        }
    }
}

impl TrustState {
    pub fn maintain_trust(&mut self, now: u64, active: &[PathBuf]) -> bool {
        const TTL: u64 = 180 * 86400;
        let before = (self.trusted_folders.clone(), self.trust_usage.clone());
        let mut seen = HashSet::new();
        self.trusted_folders
            .retain(|root| seen.insert(root.clone()));
        for root in &self.trusted_folders {
            self.trust_usage.entry(root.clone()).or_insert(TrustUsage {
                last_used: now,
                ..Default::default()
            });
        }
        self.trusted_folders
            .retain(|root| now.saturating_sub(self.trust_usage[root].last_used) < TTL);
        // Keep grants oldest first, including visits within the same clock tick.
        for path in active {
            if let Some(root) = self.trust_source(path).map(Path::to_owned) {
                let promoted = self.trusted_folders.last() != Some(&root);
                if promoted {
                    self.trusted_folders.retain(|p| p != &root);
                    self.trusted_folders.push(root.clone());
                }
                let entry = self.trust_usage.get_mut(&root).unwrap();
                if promoted || now.saturating_sub(entry.last_used) >= 3600 {
                    entry.last_used = now;
                }
            }
        }
        let excess = self.trusted_folders.len().saturating_sub(500);
        self.trusted_folders.drain(..excess);
        let kept: HashSet<_> = self.trusted_folders.iter().collect();
        self.trust_usage.retain(|root, _| kept.contains(root));
        before.0 != self.trusted_folders || before.1 != self.trust_usage
    }

    pub fn follow_definition(&mut self, source: &Path, target: &Path, now: u64) {
        self.maintain_trust(now, &[source.to_owned()]);
        let Some(origin) = self.trust_source(source).map(Path::to_owned) else {
            return;
        };
        if !self.trust_usage[&origin].follow_definitions
            || self.trust_source(target).is_some()
            || source.starts_with(target)
            || target.parent().is_none()
            || dirs::home_dir().is_some_and(|home| home.starts_with(target))
        {
            return;
        }
        self.trust_usage.get_mut(&origin).unwrap().last_used = now;
        self.trusted_folders.push(target.to_owned());
        self.trust_usage.insert(
            target.to_owned(),
            TrustUsage {
                last_used: now,
                added_from: Some(origin),
                follow_definitions: false,
            },
        );
        self.maintain_trust(now, &[]);
    }

    pub fn remove_trust(&mut self, root: &Path) {
        self.trusted_folders.retain(|p| p != root);
        // A later click must not immediately undo an explicit revocation.
        if let Some(origin) = self.trust_usage.remove(root).and_then(|v| v.added_from)
            && let Some(entry) = self.trust_usage.get_mut(&origin)
        {
            entry.follow_definitions = false;
        }
    }

    /// The most specific saved grant covering an already canonicalized path.
    pub fn trust_source(&self, canonical: &Path) -> Option<&Path> {
        most_specific_trust(&self.trusted_folders, canonical)
    }
}

fn most_specific_trust<'a>(trusted_folders: &'a [PathBuf], canonical: &Path) -> Option<&'a Path> {
    trusted_folders
        .iter()
        .map(PathBuf::as_path)
        .filter(|root| root.is_absolute() && canonical.starts_with(root))
        .max_by_key(|root| root.components().count())
}

impl Settings {
    pub fn panel_wheel_sensitivity(&self) -> u16 {
        self.panel_wheel_sensitivity.clamp(10, 300)
    }

    pub fn panel_wheel_scale(&self) -> f32 {
        f32::from(self.panel_wheel_sensitivity()) / 100.
    }

    pub fn trust_state(&self) -> TrustState {
        TrustState {
            trusted_folders: self.trusted_folders.clone(),
            trust_usage: self.trust_usage.clone(),
        }
    }

    pub fn set_trust_state(&mut self, trust: TrustState) {
        self.trusted_folders = trust.trusted_folders;
        self.trust_usage = trust.trust_usage;
    }

    pub fn maintain_trust(&mut self, now: u64, active: &[PathBuf]) -> bool {
        let mut trust = self.trust_state();
        let changed = trust.maintain_trust(now, active);
        if changed {
            self.set_trust_state(trust);
        }
        changed
    }

    /// Whether code in `path` may run through language servers and extensions.
    pub fn trusts(&self, path: &Path) -> bool {
        self.trusted_path(path).is_some()
    }

    pub fn trusted_path(&self, path: &Path) -> Option<PathBuf> {
        let target = path.canonicalize().ok()?;
        self.trust_source(&target)?;
        Some(target)
    }

    /// The most specific saved grant covering an already canonicalized path.
    pub fn trust_source(&self, canonical: &Path) -> Option<&Path> {
        most_specific_trust(&self.trusted_folders, canonical)
    }

    pub fn presentation(&self, pane: usize) -> Presentation {
        self.presentations[pane]
    }
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        use sha2::Digest;
        let bytes = match std::fs::read(path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let mut settings: Self = serde_json::from_slice(&bytes)?;
        settings.source_digest = Some(sha2::Sha256::digest(&bytes).into());
        settings.normalize()?;
        Ok(settings)
    }
    fn normalize(&mut self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.font_size.is_finite()
                && self.panel_split.is_finite()
                && self.terminal_height.is_finite(),
            "Invalid window dimensions"
        );
        self.theme = crate::theme::builtin(&self.theme).id.into();
        self.font_size = self.font_size.clamp(10., 24.);
        self.panel_split = self.panel_split.clamp(0., 1.);
        self.remote_archive_cache_mb = self.remote_archive_cache_mb.min(512);
        self.active_pane = self.active_pane.min(1);
        Ok(())
    }
    pub fn save(&mut self, path: &Path) -> anyhow::Result<()> {
        use sha2::Digest;
        self.normalize()?;
        let bytes = serde_json::to_vec_pretty(self)?;
        publish_settings(path, &bytes, self.source_digest)?;
        self.source_digest = Some(sha2::Sha256::digest(&bytes).into());
        Ok(())
    }
}

/// Refuse linked settings targets and never consume a user-owned staging name.
fn publish_settings(path: &Path, bytes: &[u8], expected: Option<[u8; 32]>) -> anyhow::Result<()> {
    use dotdir_core::replacement::{Expected, replace_existing};
    use sha2::Digest;
    use std::{
        fs,
        io::{ErrorKind, Read, Write},
    };
    let parent = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let write = |file: &mut fs::File| -> anyhow::Result<()> {
        file.write_all(bytes)?;
        Ok(())
    };
    match path.symlink_metadata() {
        Ok(meta) => {
            anyhow::ensure!(meta.is_file(), "Settings must be a regular file");
            let file = fs::OpenOptions::new().read(true).write(true).open(path)?;
            file.try_lock()?;
            let mut raw = Vec::new();
            (&file).read_to_end(&mut raw)?;
            anyhow::ensure!(
                Some(sha2::Sha256::digest(&raw).into()) == expected,
                "Settings changed or failed to load. Reopen settings before saving."
            );
            replace_existing(path, &file, write, |_| {
                Expected::Existing(&meta).check(path)?;
                Ok(())
            })
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            anyhow::ensure!(
                expected.is_none(),
                "Settings file was removed. Reload before saving."
            );
            let mut staged = tempfile::NamedTempFile::new_in(parent)?;
            write(staged.as_file_mut())?;
            staged.as_file().sync_all()?;
            Expected::Missing.publish(&staged.into_temp_path(), path)?;
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

pub fn human_size(size: u64) -> String {
    if size < 1024 {
        return size.to_string();
    }
    let mut n = size as f64;
    let mut unit = "";
    for u in ["K", "M", "G", "T", "P"] {
        n /= 1024.;
        unit = u;
        if n < 1024. {
            break;
        }
    }
    format!("{n:.1} {unit}")
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_publication_preserves_unrelated_files_and_failed_writes() -> anyhow::Result<()> {
        use std::fs;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings.json");
        let sentinel = path.with_extension("tmp");
        fs::write(&sentinel, "sentinel")?;
        let mut settings = Settings::default();
        settings.save(&path)?;
        let before = fs::read(&path)?;
        settings.font_size = 24.;
        let file = fs::File::open(&path)?;
        file.lock()?;
        assert!(settings.save(&path).is_err());
        drop(file);
        assert_eq!(fs::read(&path)?, before);
        fs::hard_link(&path, dir.path().join("link"))?;
        assert!(settings.save(&path).is_err());
        fs::remove_file(dir.path().join("link"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};
            fs::set_permissions(&path, fs::Permissions::from_mode(0o640))?;
            let alias = dir.path().join("alias");
            symlink(&path, &alias)?;
            assert!(settings.save(&alias).is_err());
            fs::remove_file(alias)?;
        }
        assert_eq!(fs::read(&path)?, before);
        settings.save(&path)?;
        assert_eq!(fs::read(&sentinel)?, b"sentinel");
        assert_eq!(fs::read_dir(dir.path())?.count(), 2);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(path)?.permissions().mode() & 0o777, 0o640);
        }
        Ok(())
    }
    #[test]
    fn settings_reads_edits_and_reloads_share_validation() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings.json");
        let mut missing = Settings::load(&path)?;
        std::fs::write(&path, "{")?;
        assert!(Settings::load(&path).is_err());
        assert!(missing.save(&path).is_err());
        assert_eq!(std::fs::read(&path)?, b"{");
        std::fs::write(
            &path,
            r#"{"panel_split":2,"active_pane":4,"font_size":99,"theme":"unknown","remote_archive_cache_mb":1024,"trusted_folders":["/"]}"#,
        )?;
        let mut current = Settings::load(&path)?;
        assert_eq!(
            (
                current.font_size,
                current.panel_split,
                current.active_pane,
                current.remote_archive_cache_mb
            ),
            (24., 1., 1, 512)
        );
        assert!(current.trusted_folders.is_empty());
        let mut stale = current.clone();
        current.font_size = 4.;
        current.save(&path)?;
        assert_eq!(current.font_size, 10.);
        assert!(stale.save(&path).is_err());
        assert_eq!(Settings::load(&path)?.font_size, 10.);
        current.font_size = f32::NAN;
        assert!(current.save(&path).is_err());
        assert_eq!(Settings::load(&path)?.font_size, 10.);
        Ok(())
    }

    #[test]
    fn trust_is_never_serialized() {
        let a = PathBuf::from("a");
        let b = PathBuf::from("b");
        let mut settings = Settings::default();
        settings.trusted_folders.push(a);
        settings.trust_usage.insert(
            b,
            TrustUsage {
                last_used: 13,
                ..Default::default()
            },
        );
        let saved = serde_json::to_value(&settings).unwrap();
        assert!(saved.get("trusted_folders").is_none());
        assert!(saved.get("trust_usage").is_none());
    }

    #[test]
    fn navigation_trust_is_explicit_one_hop_and_revocable() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        let c = dir.path().join("c");
        let mut trust = TrustState::default();
        trust.trusted_folders.push(a.clone());
        trust.follow_definition(&a, &b, 10);
        assert!(trust.trust_source(&b).is_none());
        trust.trust_usage.get_mut(&a).unwrap().follow_definitions = true;
        trust.follow_definition(&a, dir.path(), 11);
        assert!(trust.trust_source(dir.path()).is_none());
        trust.follow_definition(&a.join("src/main.ts"), &b, 12);
        assert_eq!(trust.trust_source(&b), Some(b.as_path()));
        trust.follow_definition(&b, &c, 13);
        assert!(trust.trust_source(&c).is_none());
        trust.remove_trust(&b);
        trust.follow_definition(&a, &b, 14);
        assert!(trust.trust_source(&b).is_none());
    }

    #[test]
    fn trust_fields_are_not_advertised_in_the_settings_schema() {
        let generator = schemars::generate::SchemaSettings::draft07().into_generator();
        let schema = serde_json::to_value(generator.into_root_schema_for::<Settings>()).unwrap();
        let properties = &schema["properties"];
        assert!(properties.get("trusted_folders").is_none());
        assert!(properties.get("trust_usage").is_none());
        assert!(properties.get("theme").is_some());
    }

    #[test]
    fn trust_retention_preserves_recent_use_and_expires_old_grants() {
        let dir = tempfile::tempdir().unwrap();
        let root = |n: i32| dir.path().join(n.to_string());
        let mut trust = TrustState::default();
        trust.trusted_folders = (0..500).map(root).collect();
        trust.maintain_trust(100, &[]);
        trust.maintain_trust(100 + 86400, &[root(0).join("src")]);
        trust.trusted_folders.push(root(500));
        trust.maintain_trust(101 + 86400, &[]);
        assert_eq!(trust.trusted_folders.len(), 500);
        assert!(!trust.trust_usage.contains_key(&root(1)));
        let mut trust: TrustState =
            serde_json::from_str(&serde_json::to_string(&trust).unwrap()).unwrap();
        trust.maintain_trust(100 + 180 * 86400, &[]);
        assert_eq!(trust.trust_usage.len(), 2);
        assert!(trust.trust_source(&root(0)).is_some());
        trust.maintain_trust(101 + 181 * 86400, &[root(0)]);
        assert!(trust.trusted_folders.is_empty());
    }

    #[test]
    fn panel_restriction_tracks_grants_and_navigation() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let mut folder = Directory::new(1, Location::Local(root.join("alias")));
        let mut settings = Settings::default();
        assert!(!folder.is_restricted(&settings));
        folder.canonical_folder = Some(root.join("project/src"));
        assert!(folder.is_restricted(&settings));
        settings.trusted_folders.push(root.join("project"));
        assert!(!folder.is_restricted(&settings));
        settings.trusted_folders.clear();
        assert!(folder.is_restricted(&settings));
        folder.navigate(Location::Local(root));
        assert!(!folder.is_restricted(&settings));
    }

    #[test]
    fn trusted_folders_cover_their_subfolders_only() {
        let dir = tempfile::tempdir().unwrap();
        let trusted = dir.path().join("trusted");
        let other = dir.path().join("trusted-not");
        std::fs::create_dir_all(trusted.join("crate")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let settings = Settings {
            trusted_folders: vec![trusted.canonicalize().unwrap()],
            ..Default::default()
        };
        assert!(settings.trusts(&trusted.join("crate")));
        assert!(!settings.trusts(&other));
        assert!(!settings.trusts(&trusted.join("missing")));
        #[cfg(unix)]
        {
            let link = trusted.join("linked");
            std::os::unix::fs::symlink(&other, &link).unwrap();
            assert!(!settings.trusts(&link));
        }
        let child = trusted.join("crate").canonicalize().unwrap();
        let mut nested = settings;
        nested.trusted_folders.push(child.clone());
        assert_eq!(nested.trust_source(&child), Some(child.as_path()));
        nested.trusted_folders.pop();
        assert_eq!(
            nested.trust_source(&child),
            Some(trusted.canonicalize().unwrap().as_path())
        );
        nested.trusted_folders.clear();
        assert!(!nested.trusts(&child));
        assert!(!Settings::default().trusts(&trusted));
        assert!(Settings::default().confirm_run_programs);
        assert_eq!(Settings::default().remote_archive_cache_mb, 16);
    }

    // macOS filesystems reject names that are not valid UTF-8.
    #[cfg(target_os = "linux")]
    #[test]
    fn invalid_utf8_names_keep_their_own_paths() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let invalid = dir
            .path()
            .join(std::ffi::OsStr::from_bytes(b"report\xff.txt"));
        let lookalike = dir.path().join("report\u{FFFD}.txt");
        std::fs::write(&invalid, b"invalid").unwrap();
        std::fs::write(&lookalike, b"lookalike").unwrap();
        let entries = read_directory(dir.path(), true, SortOrder::default()).unwrap();
        let paths: Vec<_> = entries
            .iter()
            .filter(|entry| !entry.parent)
            .filter_map(|entry| entry.path.local().map(Path::to_path_buf))
            .collect();
        assert!(paths.contains(&invalid), "{paths:?}");
        assert!(paths.contains(&lookalike), "{paths:?}");
    }

    #[test]
    fn terminal_split_snaps_to_whole_rows_and_respects_available_space() {
        let h = DEFAULT_TERMINAL_HEIGHT;
        let row = TERMINAL_ROW_HEIGHT;
        assert_eq!(snapped_terminal_height(h + 8., 1000.), h);
        assert_eq!(snapped_terminal_height(h + 9., 1000.), h + row);
        assert_eq!(snapped_terminal_height(h - 10., 1000.), h - row);
        assert_eq!(snapped_terminal_height(999., h + row - 1.), h);
        assert_eq!(snapped_terminal_height(-1., 0.), TERMINAL_CHROME + 4. * row);
        assert_eq!(snapped_terminal_height(240., 1000.), h);
        assert!(snapped_terminal_height(900., 1000.) > 700.);
    }

    #[test]
    fn panel_split_tracks_the_pointer_and_preserves_minimum_widths() {
        let viewport = 1200.;
        for offset in [-8., 0., 8.] {
            assert_eq!(panel_split_at(viewport, viewport / 2. + offset), Some(0.5));
        }
        assert!(panel_split_at(viewport, viewport / 2. - 9.).unwrap() < 0.5);
        assert!(panel_split_at(viewport, viewport / 2. + 9.).unwrap() > 0.5);
        let pointer = 740.;
        let split = panel_split_at(viewport, pointer).unwrap();
        let [left, right] = panel_widths(viewport, split);
        assert!((left + PANEL_MARGIN + PANEL_SPLITTER_WIDTH / 2. - pointer).abs() < 0.01);
        assert_eq!(left + right, panel_space(viewport));
        assert_eq!(panel_widths(viewport, 0.)[0], MIN_PANEL_WIDTH);
        assert_eq!(panel_widths(viewport, 1.)[1], MIN_PANEL_WIDTH);
        assert_eq!(
            panel_split_at(viewport, -100.),
            Some(MIN_PANEL_WIDTH / panel_space(viewport))
        );
        assert_eq!(panel_widths(400., split), [panel_space(400.) / 2.; 2]);
        assert!(panel_split_at(400., pointer).is_none());
    }

    #[test]
    fn settings_default_to_an_even_split_and_restore_the_split() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        std::fs::write(&path, r#"{"theme":"ayu"}"#).unwrap();
        let mut settings = Settings::load(&path).unwrap();
        assert_eq!(settings.theme, crate::theme::DEFAULT_THEME);
        assert_eq!(settings.panel_split, 0.5);
        settings.theme = "daylight".into();
        settings.panel_split = 0.625;
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap().panel_split, 0.625);
        assert_eq!(Settings::load(&path).unwrap().theme, "daylight");
    }

    fn numbered_directory(count: usize) -> Directory {
        let mut directory = Directory::new(1, Path::new("/fixture").into());
        directory.entries = Arc::new(
            (0..count)
                .map(|i| Entry {
                    deleted: false,
                    name: format!("{i:03}.txt"),
                    path: PathBuf::from(format!("/fixture/{i:03}.txt")).into(),
                    directory: false,
                    symlink: false,
                    size: i as u64,
                    modified: 0.,
                    hidden: false,
                    parent: false,
                    loading: false,
                    mode: 0o644,
                })
                .collect(),
        );
        directory
    }

    #[test]
    fn directory_traversal_is_tab_local_and_restores_the_viewport() {
        let mut browser = DirectoryBrowser::new(1, Path::new("/fixture").into());
        browser.columns[0] = numbered_directory(5);
        browser.current_mut().cursor = 3;
        browser.current_mut().top = 2;
        let next = Location::from(Path::new("/other"));
        browser.record_destination(&next);
        browser.current_mut().navigate(next.clone());
        let mut history = std::mem::take(&mut browser.history);
        let previous = history.traverse(browser.current(), true).unwrap();
        assert_eq!(previous.cursor.as_deref(), Some("003.txt"));
        assert_eq!(previous.first.as_deref(), Some("002.txt"));
        browser.current_mut().navigate(previous.path);
        assert_eq!(
            history.traverse(browser.current(), false).unwrap().path,
            next
        );
        assert!(!DirectoryBrowser::new(9, next).history.can_go(true));
    }

    #[test]
    fn column_focus_records_visits_but_preview_and_refocus_do_not() {
        let mut b = DirectoryBrowser::new(1, Path::new("/root").into());
        b.columns
            .push(Directory::new(2, Path::new("/root/child").into()));
        assert!(!b.history.can_go(true));
        b.select_column(1);
        b.select_column(1);
        let mut history = std::mem::take(&mut b.history);
        assert_eq!(
            history.traverse(b.current(), true).unwrap().path,
            b.columns[0].path
        );
        assert!(!history.can_go(true));
        b.active = 0;
        b.history = history;
        b.select_column(0);
        assert!(b.history.can_go(false));
        b.record_destination(&Path::new("/another").into());
        assert!(!b.history.can_go(false));
    }

    #[test]
    fn navigating_keeps_a_read_only_snapshot_until_the_new_listing_or_deadline() {
        let mut directory = numbered_directory(5);
        directory.cursor = 3;
        directory.top = 2;
        directory.toggle_mark();
        let old_entries = directory.entries.clone();
        directory.navigate(Path::new("/next").into());
        directory.generation = 2;

        assert!(directory.focused().is_none());
        assert!(directory.selected().is_empty());
        let retained_at = directory.previous_listing.as_ref().unwrap().retained_at;
        let (display, retained) = directory.clone().into_display(retained_at);
        assert_eq!(retained, Some(retained_at));
        assert!(Arc::ptr_eq(&display.entries, &old_entries));
        assert_eq!(
            (display.cursor, display.top, display.marked.len()),
            (3, 2, 1)
        );

        directory.apply(1, Ok(vec![]));
        assert_eq!(
            directory.clone().into_display(retained_at).1,
            Some(retained_at)
        );
        assert_eq!(
            directory
                .retain_listing(
                    &Path::new("/another").into(),
                    retained_at + Duration::from_millis(50),
                )
                .map(|previous| previous.retained_at),
            Some(retained_at)
        );
        let (expired, retained) = directory
            .clone()
            .into_display(retained_at + PREVIOUS_LISTING_DURATION);
        assert!(retained.is_none() && expired.entries.is_empty());

        let current_entries = numbered_directory(2).entries;
        directory.apply(2, Ok(current_entries.as_ref().clone()));
        let (display, retained) = directory.into_display(retained_at);
        assert!(retained.is_none());
        assert_eq!(display.entries.len(), 2);
    }

    #[test]
    fn remote_navigation_drops_the_previous_listing_immediately() {
        let mut directory = numbered_directory(5);
        directory.navigate(Path::new("/pending").into());
        let remote = Location::Provider(crate::filesystems::ProviderPath::root("fixture"));
        directory.navigate(remote);
        let (display, retained) = directory.into_display(Instant::now());
        assert!(retained.is_none() && display.entries.is_empty());
    }

    #[test]
    fn cancelled_listing_ignores_late_results_and_preserves_selection() {
        let mut d = numbered_directory(4);
        d.cursor = 2;
        let before = d.entries.clone();
        d.begin_loading();
        let token = d.loading_cancel();
        let generation = d.generation;
        d.cancel_listing();
        d.apply(generation, Ok(vec![]));
        assert!(token.is_cancelled());
        assert!(!d.loading);
        assert!(std::sync::Arc::ptr_eq(&before, &d.entries));
        assert_eq!(d.cursor, 2);
    }

    #[test]
    fn loading_keeps_the_parent_entry_available_and_cancels_the_previous_read() {
        let mut directory = Directory::new(1, Path::new("/one/two").into());
        directory.begin_loading();
        directory.begin_loading();
        assert!(directory.loading);
        assert_eq!(directory.entries.len(), 1);
        assert!(directory.entries[0].parent);
        assert_eq!(directory.entries[0].path, Path::new("/one").into());
        assert_eq!(directory.cursor, 0);

        directory.apply(0, Err(anyhow::anyhow!("Access denied")));
        assert!(!directory.loading);
        assert_eq!(directory.error.as_deref(), Some("Access denied"));
        assert!(directory.entries[0].parent);

        let mut directory = Directory::new(2, Path::new("/one/two").into());
        directory.begin_loading();
        let cancelled = directory.loading_cancel();
        directory.begin_loading();
        assert!(cancelled.is_cancelled());

        let mut root = Directory::new(3, Path::new("/").into());
        root.begin_loading();
        assert!(root.entries.is_empty());
    }

    #[test]
    fn the_loading_row_follows_the_parent_entry() {
        let mut directory = Directory::new(1, Path::new("/one/two").into());
        directory.begin_loading();
        directory.insert_loading_entry();
        assert_eq!(directory.entries.len(), 2);
        assert!(directory.entries[0].parent);
        assert!(directory.entries[1].loading);
        assert_eq!(directory.cursor, 0);

        let mut directory = numbered_directory(2);
        directory.loading = true;
        directory.insert_loading_entry();
        assert_eq!(directory.entries.len(), 2);
        assert!(directory.entries.iter().all(|entry| !entry.loading));
    }

    #[test]
    fn icon_scroll_retargets_between_rows_and_respects_reduce_motion() {
        let mut directory = numbered_directory(100);
        let layout = PanelLayout::new(Presentation::Icons, 360., 250.);
        let now = Instant::now();
        let halfway = now + ICON_SCROLL_DURATION / 2;
        assert_eq!(
            directory.icon_scroll_position(layout, false, now),
            (0., false)
        );
        assert!(layout.scroll_pixels(&mut directory, layout.cell_height));
        assert_eq!((directory.cursor, directory.top), (3, 3));
        assert_eq!(
            directory.icon_scroll_position(layout, false, now),
            (0., true)
        );
        assert_eq!(
            directory.icon_scroll_position(layout, false, halfway),
            (0.875, true)
        );
        assert!(layout.scroll_pixels(&mut directory, layout.cell_height));
        assert_eq!((directory.cursor, directory.top), (6, 6));
        assert_eq!(
            directory.icon_scroll_position(layout, false, halfway),
            (0.875, true)
        );
        assert_eq!(
            directory.icon_scroll_position(layout, false, halfway + ICON_SCROLL_DURATION),
            (2., false)
        );
        assert!(layout.scroll_pixels(&mut directory, -layout.cell_height));
        assert_eq!(
            directory.icon_scroll_position(layout, true, halfway + ICON_SCROLL_DURATION),
            (1., false)
        );
    }

    #[test]
    fn brief_edge_navigation_scrolls_whole_columns_and_clamps_at_the_end() {
        let layout = PanelLayout {
            presentation: Presentation::Brief,
            rows: 10,
            columns: 3,
            cell_height: 26.,
        };
        let mut directory = numbered_directory(95);
        directory.cursor = 20; // first row of the last visible column
        layout.move_cursor(&mut directory, Motion::Right);
        assert_eq!((directory.cursor, directory.top), (30, 10));
        assert_eq!(directory.cursor - directory.top, 20);
        layout.move_cursor(&mut directory, Motion::Right);
        assert_eq!((directory.cursor, directory.top), (40, 20));
        directory.cursor = 23; // first visible column, fourth row
        layout.move_cursor(&mut directory, Motion::Left);
        assert_eq!((directory.cursor, directory.top), (13, 10));
        assert_eq!(directory.cursor - directory.top, 3);
        directory.top = 60;
        directory.cursor = 80;
        layout.move_cursor(&mut directory, Motion::Right);
        assert_eq!((directory.cursor, directory.top), (90, 65));
        layout.move_cursor(&mut directory, Motion::Right);
        assert_eq!((directory.cursor, directory.top), (94, 65));
        directory.cursor = 0;
        directory.top = 0;
        layout.move_cursor(&mut directory, Motion::Left);
        assert_eq!((directory.cursor, directory.top), (0, 0));
    }

    #[test]
    fn shift_arrows_keep_the_first_mark_action_for_mixed_entries() {
        let layout = PanelLayout::new(Presentation::Brief, 720., 260.);
        let mut directory = numbered_directory(5);
        directory.marked.insert(directory.entries[1].path.clone());

        let mut selection = None;
        for _ in 0..3 {
            selection = layout.extend_selection(&mut directory, Motion::Down, selection);
        }
        assert_eq!(directory.cursor, 3);
        assert_eq!(directory.marked.len(), 3);
        for entry in &directory.entries[..3] {
            assert!(directory.marked.contains(&entry.path));
        }

        // A new gesture starting from a marked entry removes marks throughout.
        directory.cursor = 2;
        directory.marked.remove(&directory.entries[1].path);
        let selection = layout.extend_selection(&mut directory, Motion::Up, None);
        let selection = layout.extend_selection(&mut directory, Motion::Up, selection);
        layout.extend_selection(&mut directory, Motion::Up, selection);
        assert_eq!(directory.cursor, 0);
        assert!(directory.marked.is_empty());
    }

    #[test]
    fn shift_jumps_apply_to_both_endpoints_and_every_entry_between() {
        let layout = PanelLayout::new(Presentation::Brief, 720., 260.);
        for (command, destination) in [
            (Motion::Right, 45),
            (Motion::Left, 25),
            (Motion::First, 0),
            (Motion::Last, 79),
            (Motion::PageUp, 5),
            (Motion::PageDown, 65),
        ] {
            let mut directory = numbered_directory(80);
            Arc::make_mut(&mut directory.entries)[0] = parent_entry(&directory.path).unwrap();
            let start = 35;
            directory.cursor = start;
            directory.top = 20;
            let expected = start.min(destination)..=start.max(destination);

            layout.extend_selection(&mut directory, command, None);
            assert_eq!(directory.cursor, destination, "{command:?}");
            assert!(directory.top <= destination);
            assert!(destination < directory.top + layout.rows * layout.columns);
            for (index, entry) in directory.entries.iter().enumerate() {
                assert_eq!(
                    directory.marked.contains(&entry.path),
                    !entry.parent && expected.contains(&index),
                    "{command:?}, entry {index}"
                );
            }

            directory.cursor = start;
            layout.extend_selection(&mut directory, command, None);
            assert!(directory.marked.is_empty(), "{command:?}");
        }
    }

    #[test]
    fn wheel_moves_cursor_and_viewport_together_without_changing_marks() {
        for presentation in [
            Presentation::Brief,
            Presentation::Details,
            Presentation::Columns,
        ] {
            let layout = PanelLayout {
                presentation,
                rows: 4,
                columns: if presentation == Presentation::Brief {
                    3
                } else {
                    1
                },
                cell_height: 26.,
            };
            let mut directory = numbered_directory(100);
            directory.marked.insert(directory.entries[7].path.clone());
            let marks = directory.marked.clone();
            assert!(layout.scroll_pixels(&mut directory, 26.));
            assert_eq!((directory.cursor, directory.top), (1, 1));
            directory.cursor = 7;
            directory.top = 6;
            assert!(layout.scroll_pixels(&mut directory, 52.));
            assert_eq!((directory.cursor, directory.top), (9, 8));
            assert!(layout.scroll_pixels(&mut directory, -26.));
            assert_eq!((directory.cursor, directory.top), (8, 7));
            layout.scroll_pixels(&mut directory, 26_000.);
            assert_eq!(directory.cursor, 99);
            assert_eq!(directory.top, 100 - layout.rows * layout.columns);
            assert!(!layout.scroll_pixels(&mut directory, 26.));
            layout.scroll_pixels(&mut directory, -26_000.);
            assert_eq!((directory.cursor, directory.top), (0, 0));
            assert!(!layout.scroll_pixels(&mut directory, -26.));
            assert_eq!(directory.marked, marks);
            assert!(!layout.scroll_pixels(&mut numbered_directory(0), 26.));
        }
    }

    #[test]
    fn wheel_sensitivity_scales_rows_and_keeps_fractional_motion() {
        let layout = PanelLayout {
            presentation: Presentation::Details,
            rows: 4,
            columns: 1,
            cell_height: 26.,
        };
        let settings = Settings {
            panel_wheel_sensitivity: 25,
            ..Settings::default()
        };
        let mut directory = numbered_directory(100);
        for _ in 0..4 {
            layout.scroll_pixels(
                &mut directory,
                3. * layout.cell_height * settings.panel_wheel_scale(),
            );
        }
        assert_eq!((directory.cursor, directory.top), (3, 3));
    }

    #[test]
    fn small_wheel_deltas_accumulate_and_keyboard_navigation_resets_them() {
        let layout = PanelLayout {
            presentation: Presentation::Details,
            rows: 4,
            columns: 1,
            cell_height: 26.,
        };
        let mut directory = numbered_directory(100);
        for _ in 0..4 {
            layout.scroll_pixels(&mut directory, 7.);
        }
        assert_eq!((directory.cursor, directory.top), (1, 1));
        for _ in 0..4 {
            layout.scroll_pixels(&mut directory, -7.);
        }
        assert_eq!((directory.cursor, directory.top), (0, 0));
        layout.scroll_pixels(&mut directory, 10.);
        layout.move_cursor(&mut directory, Motion::Down);
        assert!(!layout.scroll_pixels(&mut directory, 5.));
        assert_eq!(directory.cursor, 1);
        assert!(!layout.scroll_pixels(&mut directory, f32::NAN));
    }
    #[test]
    fn reload_preserves_cursor_marks_and_ignores_stale_results() {
        let temp = tempfile::tempdir().unwrap();
        for n in ["a", "b", "c"] {
            std::fs::write(temp.path().join(n), "x").unwrap();
        }
        let mut d = Directory::new(1, temp.path().into());
        d.generation = 1;
        d.apply(1, read_directory(temp.path(), true, SortOrder::Name));
        d.cursor = 2;
        d.toggle_mark();
        let path = d.focused().unwrap().path.clone();
        std::fs::write(temp.path().join("aa"), "x").unwrap();
        d.generation = 2;
        d.apply(1, Ok(vec![]));
        assert_eq!(d.entries.len(), 4);
        d.apply(2, read_directory(temp.path(), true, SortOrder::Name));
        assert_eq!(d.focused().unwrap().path, path);
        assert!(d.marked.contains(&path));
    }
    #[test]
    fn parent_cannot_be_selected_and_navigation_restores_child() {
        let temp = tempfile::tempdir().unwrap();
        let child = temp.path().join("child");
        std::fs::create_dir(&child).unwrap();
        let mut d = Directory::new(1, child.clone().into());
        d.generation = 1;
        d.apply(1, read_directory(&child, true, SortOrder::Name));
        assert_eq!(d.system_open_target(), Some((child.clone().into(), true)));
        let up = d.focused().unwrap();
        assert_eq!(up.path_or_current(&d.path), &d.path);
        assert_eq!(up.path, Location::Local(temp.path().into()));
        d.toggle_mark();
        assert!(d.selected().is_empty());
        d.navigate(temp.path().into());
        d.apply(1, read_directory(temp.path(), true, SortOrder::Name));
        assert_eq!(d.system_open_target(), Some((child.clone().into(), false)));
        assert_eq!(d.focused().unwrap().path, child.into());
    }
    #[test]
    fn pane_presentations_persist_independently() {
        let temp = tempfile::tempdir().unwrap();
        let settings_path = temp.path().join("settings.json");
        std::fs::write(
            &settings_path,
            serde_json::to_vec(&serde_json::json!({
                "left": [temp.path()], "right": [temp.path()]
            }))
            .unwrap(),
        )
        .unwrap();
        let mut settings = Settings::load(&settings_path).unwrap();
        assert_eq!(settings.presentation(0), Presentation::Brief);
        assert_eq!(settings.presentation(1), Presentation::Brief);
        settings.presentations = [Presentation::Icons, Presentation::Columns];
        settings.save(&settings_path).unwrap();
        let restored = Settings::load(&settings_path).unwrap();
        assert_eq!(restored.presentation(0), Presentation::Icons);
        assert_eq!(restored.presentation(1), Presentation::Columns);
    }
    #[test]
    fn icon_navigation_and_wheel_scrolling_track_grid_rows() {
        let temp = tempfile::tempdir().unwrap();
        for i in 0..50 {
            std::fs::write(temp.path().join(format!("{i:02}.txt")), "x").unwrap();
        }
        let mut directory = Directory::new(1, temp.path().into());
        directory.apply(0, read_directory(temp.path(), true, SortOrder::Name));
        let layout = PanelLayout::new(Presentation::Icons, 360., 250.);
        assert_eq!((layout.rows, layout.columns), (2, 3));
        assert_eq!(layout.delta(Motion::Down), 3);
        assert_eq!(layout.delta(Motion::Right), 1);
        directory.cursor = 19;
        layout.ensure_visible(&mut directory);
        assert_eq!(directory.top, 15);
        assert!(layout.scroll_pixels(&mut directory, layout.cell_height * 2.));
        assert_eq!((directory.cursor, directory.top), (25, 21));
        layout.move_cursor(&mut directory, Motion::Up);
        assert_eq!(directory.cursor, 22);
        assert!(directory.top <= 22 && directory.top + 6 > 22);
        assert_eq!(directory.top % 3, 0);
        let narrow = PanelLayout::new(Presentation::Icons, 0., 0.);
        assert_eq!((narrow.rows, narrow.columns), (1, 1));
    }
    #[test]
    fn signature_archive_keeps_parent_column() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("game.jsdos");
        std::fs::write(&file, b"PK\x03\x04abcdefgh").unwrap();
        let format = crate::detection::local_archive(&file).unwrap();
        assert_eq!(format.info().id, "dotdir.zip");
        let root = crate::archive::Archive::mount_location(file.clone().into(), format).unwrap();
        let mut browser = DirectoryBrowser::new(1, temp.path().into());
        browser
            .current_mut()
            .apply(0, read_directory(temp.path(), true, SortOrder::Name));
        browser.current_mut().cursor = browser
            .current()
            .entries
            .iter()
            .position(|e| e.path.local() == Some(&file))
            .unwrap();
        assert_eq!(browser.preview_path(2, Some(root.clone())), Some(2));
        browser.select_column(1);
        browser.reconcile();
        assert_eq!(browser.current().path, root);
        browser.select_column(0);
        assert_eq!(browser.preview(3), None);
        assert_eq!(browser.columns.len(), 2);
        std::fs::write(&file, b"ordinary text").unwrap();
        assert!(crate::detection::local_archive(&file).is_none());
    }

    #[test]
    fn columns_preview_without_changing_operation_target_and_discard_replaced_branches() {
        let temp = tempfile::tempdir().unwrap();
        let a = temp.path().join("a");
        let b = temp.path().join("b");
        std::fs::create_dir_all(a.join("nested")).unwrap();
        std::fs::create_dir(&b).unwrap();
        let mut browser = DirectoryBrowser::new(1, temp.path().into());
        browser
            .current_mut()
            .apply(0, read_directory(temp.path(), true, SortOrder::Name));
        browser.current_mut().cursor = browser
            .current()
            .entries
            .iter()
            .position(|e| e.path.local() == Some(&a))
            .unwrap();
        assert_eq!(browser.preview(2), Some(2));
        assert_eq!(browser.active, 0);
        assert_eq!(
            browser.current().selected()[0].path.local(),
            Some(a.as_path())
        );
        assert_eq!(browser.preview(99), None);
        assert_eq!(browser.columns[1].id, 2);
        browser.active = 1;
        browser
            .current_mut()
            .apply(0, read_directory(&a, true, SortOrder::Name));
        browser.current_mut().cursor = 0;
        assert_eq!(browser.preview(3), Some(3));
        browser.active = 0;
        browser.current_mut().cursor = browser
            .current()
            .entries
            .iter()
            .position(|e| e.path.local() == Some(&b))
            .unwrap();
        assert_eq!(browser.preview(4), Some(4));
        assert_eq!(browser.columns.len(), 2);
        assert_eq!(browser.columns[1].path, b.into());
        assert!(browser.columns[1].entries.is_empty());
        let retained_at = browser.columns[1]
            .previous_listing
            .as_ref()
            .unwrap()
            .retained_at;
        let (display, retained) = browser.columns[1].clone().into_display(retained_at);
        assert_eq!(retained, Some(retained_at));
        assert_eq!(display.entries[0].name, "nested");
        assert!(!browser.columns.iter().any(|d| matches!(d.id, 2 | 3)));
    }
    #[test]
    fn column_reconciliation_and_mode_change_keep_a_valid_active_directory() {
        let temp = tempfile::tempdir().unwrap();
        let a = temp.path().join("a");
        std::fs::create_dir(&a).unwrap();
        let mut browser = DirectoryBrowser::new(1, temp.path().into());
        browser
            .current_mut()
            .apply(0, read_directory(temp.path(), true, SortOrder::Name));
        browser.current_mut().cursor = 1;
        browser.preview(2);
        browser.active = 1;
        browser
            .current_mut()
            .apply(0, read_directory(&a, true, SortOrder::Name));
        let snapshot = browser.clone();
        browser.columns[0].cursor = 0;
        browser.reconcile();
        assert_eq!(browser.active, 0);
        assert_eq!(browser.columns.len(), 1);
        browser = snapshot;
        browser.collapse();
        assert_eq!(browser.id, 1);
        assert_eq!(browser.current().id, 2);
        assert_eq!(browser.current().path, a.into());
        assert_eq!((browser.active, browser.columns.len()), (0, 1));
    }
    #[test]
    fn only_the_first_column_has_a_parent_entry_and_collapse_restores_it() {
        let temp = tempfile::tempdir().unwrap();
        let child = temp.path().join("child");
        std::fs::create_dir_all(child.join("empty")).unwrap();
        std::fs::write(child.join("file.txt"), "test").unwrap();
        let mut browser = DirectoryBrowser::new(1, temp.path().into());
        browser
            .current_mut()
            .apply(0, read_directory(temp.path(), true, SortOrder::Name));
        assert!(browser.current().entries[0].parent);
        browser.current_mut().cursor = 1;
        browser.preview(2);
        browser.active = 1;
        browser
            .current_mut()
            .apply(0, read_directory(&child, true, SortOrder::Name));
        assert!(browser.current().entries.iter().all(|e| !e.parent));
        assert_eq!(browser.current().focused().unwrap().name, "empty");
        browser.current_mut().move_cursor(-1);
        assert_eq!(browser.current().cursor, 0);
        browser.preview(3);
        browser.active = 2;
        browser.current_mut().apply(
            0,
            read_directory(&child.join("empty"), true, SortOrder::Name),
        );
        assert!(browser.current().entries.is_empty());
        assert!(browser.current().focused().is_none());
        browser.active = 1;
        browser.current_mut().cursor = 1;
        browser
            .current_mut()
            .apply(0, read_directory(&child, true, SortOrder::Name));
        assert!(browser.current().entries.iter().all(|e| !e.parent));
        assert_eq!(browser.current().focused().unwrap().name, "file.txt");
        browser.collapse();
        assert!(browser.current().entries[0].parent);
        assert_eq!(browser.current().focused().unwrap().name, "file.txt");
        browser
            .current_mut()
            .apply(0, read_directory(&child, true, SortOrder::Name));
        assert_eq!(
            browser
                .current()
                .entries
                .iter()
                .filter(|e| e.parent)
                .count(),
            1
        );
        let root = read_directory(Path::new("/"), true, SortOrder::Name).unwrap();
        assert!(root.iter().all(|e| !e.parent));
    }
    #[test]
    fn validate_names() {
        for n in ["", ".", "..", "a/b", "a\\b", "a\0b"] {
            assert!(!valid_name(n));
        }
        assert!(valid_name("hello.txt"));
    }
}
