use super::*;
use crate::commands::panel::PanelCommand;

impl DotDir {
    pub(super) fn run_panel_command(
        &mut self,
        command: PanelCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use PanelCommand::*;
        let pane = self.active;
        match command {
            Move(direction) | Extend(direction) => {
                let layout = self.layout_for(pane, window);
                let selecting = command.extends_selection();
                if matches!(direction, Motion::Left | Motion::Right) {
                    if selecting
                        && matches!(
                            layout.presentation,
                            Presentation::Columns | Presentation::Details
                        )
                    {
                        return;
                    }
                    if layout.presentation == Presentation::Columns {
                        self.step_column(direction == Motion::Right, window, cx);
                        return;
                    }
                }
                let selection = self.shift_selection;
                if let Some(directory) = self.directory_mut(pane) {
                    if selecting {
                        self.shift_selection =
                            layout.extend_selection(directory, direction, selection);
                    } else {
                        layout.move_cursor(directory, direction);
                    }
                }
                self.update_column_preview(pane);
                self.reveal_column(pane, true);
            }
            View(mode) => self.set_presentation(pane, mode, window, cx),
            ToggleBrief => {
                let mode = if self.layout_for(pane, window).presentation == Presentation::Brief {
                    Presentation::Details
                } else {
                    Presentation::Brief
                };
                self.set_presentation(pane, mode, window, cx);
            }
            Sort(order) => {
                if let Some(directory) = self.directory_mut(pane) {
                    directory.sort = order;
                    let id = directory.id;
                    self.reload(id);
                }
            }
            Mark | MarkNext => {
                let layout = self.layout_for(pane, window);
                if let Some(directory) = self.directory_mut(pane) {
                    directory.toggle_mark();
                    if command == MarkNext {
                        directory.move_cursor(1);
                        layout.ensure_visible(directory);
                    }
                }
            }
            SelectGroup | UnselectGroup => self.open_group(command == SelectGroup, window, cx),
            SelectAll => {
                if let Some(directory) = self.directory_mut(pane) {
                    directory.select_all();
                }
            }
        }
    }

    fn step_column(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active;
        if forward {
            if let Some(entry) = self
                .directory(pane)
                .and_then(Directory::focused)
                .filter(|entry| !entry.directory)
                .cloned()
            {
                self.enter_possible_archive(pane, entry, None, window, cx);
                return;
            }
            self.update_column_preview(pane);
        }
        if let Some(browser) = self.browser_mut(pane) {
            let next = if forward {
                (browser.active + 1).min(browser.columns.len() - 1)
            } else {
                browser.active.saturating_sub(1)
            };
            browser.select_column(next);
        }
        self.reveal_column(pane, false);
        self.persist(cx);
    }
}
