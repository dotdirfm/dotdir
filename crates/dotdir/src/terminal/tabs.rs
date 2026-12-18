//! Live shell ownership. The window owns focus, rendering and error presentation.
use super::{Terminal, session::Sessions};
use std::{
    ops::{Deref, Index, IndexMut},
    path::PathBuf,
    sync::atomic::Ordering,
};

#[derive(Default)]
pub(crate) struct TerminalTabs {
    tabs: Vec<Terminal>,
    selected: usize,
}

// Expose read access, but keep changes to membership and selection paired.
impl Deref for TerminalTabs {
    type Target = [Terminal];
    fn deref(&self) -> &Self::Target {
        &self.tabs
    }
}
impl Index<usize> for TerminalTabs {
    type Output = Terminal;
    fn index(&self, index: usize) -> &Terminal {
        &self.tabs[index]
    }
}
impl IndexMut<usize> for TerminalTabs {
    fn index_mut(&mut self, index: usize) -> &mut Terminal {
        &mut self.tabs[index]
    }
}
impl TerminalTabs {
    #[cfg(any(windows, target_os = "macos", test))]
    pub(crate) fn jobs(tabs: &[Terminal]) -> super::Jobs {
        let mut jobs = super::Jobs::default();
        for tab in tabs {
            jobs.failed |= tab.background_error();
            if let Some(progress) = tab.reported_progress() {
                jobs.add(progress);
            }
        }
        jobs
    }
    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, Terminal> {
        self.tabs.iter_mut()
    }
    pub fn selected(&self) -> usize {
        self.selected
    }
    pub fn active(&self) -> Option<&Terminal> {
        self.tabs.get(self.selected)
    }
    pub fn active_mut(&mut self) -> Option<&mut Terminal> {
        self.tabs.get_mut(self.selected)
    }
    pub fn position(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }
    pub fn select(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.selected = index;
        }
    }
    pub fn activate(&mut self, id: u64) -> bool {
        let Some(i) = self.position(id) else {
            return false;
        };
        self.select(i);
        true
    }
    pub fn insert(&mut self, tab: Terminal, activate: bool) {
        assert!(
            self.position(tab.id).is_none(),
            "duplicate live terminal ID"
        );
        if activate {
            self.selected = self.tabs.len();
        }
        self.tabs.push(tab);
    }
    pub fn close(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() {
            return false;
        }
        self.tabs.remove(index);
        self.selected = self
            .selected
            .saturating_sub(usize::from(index < self.selected))
            .min(self.tabs.len().saturating_sub(1));
        true
    }
    pub fn queue(&mut self, id: u64, cwd: PathBuf, command: String) -> anyhow::Result<()> {
        let tab = self
            .active_mut()
            .filter(|tab| tab.id == id)
            .ok_or_else(|| anyhow::anyhow!("The active terminal changed"))?;
        tab.run_when_ready(cwd, command)
    }
    pub fn take_ready_command(
        &mut self,
        index: usize,
    ) -> anyhow::Result<Option<(PathBuf, String)>> {
        self.tabs[index].take_ready_command()
    }
    pub fn poll_pending_command(&mut self, index: usize) -> anyhow::Result<bool> {
        self.tabs[index].poll_pending_command()
    }
    pub fn observe(&mut self, foreground: bool, visible: bool) -> (bool, bool) {
        let mut changed = false;
        let mut exited = false;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            changed |= tab.update_result(foreground, visible && self.selected == i);
            if !tab.exit_observed && tab.closed.load(Ordering::Relaxed) {
                tab.exit_observed = true;
                exited = true;
            }
        }
        (changed, exited)
    }
    pub fn snapshot(&self, include: impl Fn(u64) -> bool, draft: impl Fn() -> String) -> Sessions {
        let mut saved = Sessions::default();
        for (index, tab) in self.tabs.iter().enumerate() {
            // A remote shell must never resume as a local prompt.
            if tab.dialect == "ssh" || !include(tab.id) || tab.closed.load(Ordering::Relaxed) {
                continue;
            }
            let mut item = tab.save_shell();
            if index == self.selected {
                saved.active = saved.tabs.len();
                item.draft = draft();
            }
            saved.tabs.push(item);
        }
        saved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tab(id: u64) -> Terminal {
        Terminal::virtual_tab(id, std::path::Path::new("."), "test")
    }
    #[test]
    fn closing_before_selection_and_late_actions_preserve_the_remaining_session() {
        let mut tabs = TerminalTabs::default();
        for id in 1..=3 {
            tabs.insert(tab(id), id == 2);
        }
        assert!(tabs.close(0));
        assert_eq!(tabs.active().unwrap().id, 2);
        tabs[0].after_command = Some((".".into(), "old".into()));
        assert!(tabs.close(0));
        assert!(!tabs.activate(2));
        assert!(tabs.queue(2, ".".into(), "old".into()).is_err());
        assert_eq!(tabs.active().unwrap().id, 3);
        assert!(tabs.take_ready_command(0).unwrap().is_none());
        assert!(tabs.close(0));
        assert!(tabs.active().is_none());
    }
    #[test]
    fn snapshot_omits_exited_and_extension_sessions_and_reindexes_draft() {
        let mut tabs = TerminalTabs::default();
        for id in 1..=3 {
            tabs.insert(tab(id), id == 3);
        }
        tabs[0].virtual_finish(1);
        assert!(tabs.observe(false, false).1);
        assert!(!tabs.observe(false, false).1);
        let saved = tabs.snapshot(|id| id != 2, || "draft".into());
        assert_eq!(saved.active, 0);
        assert_eq!(saved.tabs.len(), 1);
        assert_eq!(saved.tabs[0].draft, "draft");
    }
}
