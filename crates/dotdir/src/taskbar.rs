use crate::terminal::{Progress, Terminal};

pub(crate) struct FileProgress {
    pub fraction: Option<f32>,
    pub waiting: bool,
}

#[derive(Default)]
pub(crate) struct Taskbar {
    #[cfg(windows)]
    previous: Option<Progress>,
    failed: bool,
}

impl Taskbar {
    pub fn failed(&mut self) {
        self.failed = true;
    }

    pub(crate) fn jobs(
        &mut self,
        foreground: bool,
        tabs: &[Terminal],
        file: Option<FileProgress>,
    ) -> Jobs {
        self.failed &= !foreground;
        let mut jobs = Jobs {
            failed: self.failed,
            ..Default::default()
        };
        if let Some(file) = file {
            jobs.warning = file.waiting;
            jobs.add(Progress::Running(
                file.fraction
                    .map(|f| (f.clamp(0., 1.) * 100.).round() as u8),
            ));
        }
        for tab in tabs {
            jobs.failed |= tab.background_error();
            if let Some(progress) = tab.reported_progress() {
                jobs.add(progress);
            }
        }
        jobs
    }

    #[cfg(test)]
    fn progress(
        &mut self,
        foreground: bool,
        tabs: &[Terminal],
        file: Option<FileProgress>,
    ) -> Option<Progress> {
        self.jobs(foreground, tabs, file).progress()
    }

    #[cfg(windows)]
    pub fn sync(&mut self, window: &gpui_kit::Window, jobs: Jobs) {
        let current = jobs.progress();
        if current != self.previous && native::set(window, current).is_ok() {
            self.previous = current;
        }
    }
}

// Keep totals until the final render so every measured job has equal weight,
// even when several jobs share a window.
#[derive(Default, Clone, Copy)]
pub(crate) struct Jobs {
    sum: u64,
    count: u64,
    busy: bool,
    warning: bool,
    error: bool,
    failed: bool,
}

impl Jobs {
    fn add(&mut self, progress: Progress) {
        self.busy = true;
        let n = match progress {
            Progress::Running(None) => return,
            Progress::Running(Some(n)) => n,
            Progress::Warning(n) => {
                self.warning = true;
                n
            }
            Progress::Error(n) => {
                self.error = true;
                n
            }
        };
        self.sum += u64::from(n);
        self.count += 1;
    }

    #[cfg(any(target_os = "macos", test))]
    fn merge(mut self, other: Self) -> Self {
        self.sum += other.sum;
        self.count += other.count;
        self.busy |= other.busy;
        self.warning |= other.warning;
        self.error |= other.error;
        self.failed |= other.failed;
        self
    }

    fn progress(self) -> Option<Progress> {
        if self.failed {
            return Some(Progress::Error(100));
        }
        let percent = if self.count == 0 {
            100
        } else {
            ((self.sum + self.count / 2) / self.count) as u8
        };
        if self.error {
            Some(Progress::Error(percent))
        } else if self.warning {
            Some(Progress::Warning(percent))
        } else if self.busy {
            Some(Progress::Running((self.count != 0).then_some(percent)))
        } else {
            None
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) mod dock;

#[cfg(windows)]
mod native {
    use super::Progress;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{
        Foundation::HWND,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::Shell::*,
    };

    pub(super) fn set(
        window: &impl HasWindowHandle,
        progress: Option<Progress>,
    ) -> anyhow::Result<()> {
        let RawWindowHandle::Win32(handle) = window
            .window_handle()
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .as_raw()
        else {
            return Ok(());
        };
        let hwnd = HWND(handle.hwnd.get() as *mut _);
        let (state, value) = match progress {
            None => (TBPF_NOPROGRESS, None),
            Some(Progress::Running(None)) => (TBPF_INDETERMINATE, None),
            Some(Progress::Running(n)) => (TBPF_NORMAL, n),
            Some(Progress::Warning(n)) => (TBPF_PAUSED, Some(n.max(1))),
            Some(Progress::Error(n)) => (TBPF_ERROR, Some(n.max(1))),
        };
        // GPUI initializes COM on the window thread. Set the state last so a
        // value update cannot switch the error or paused bar back to normal.
        unsafe {
            let bar: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
            bar.HrInit()?;
            if let Some(n) = value {
                bar.SetProgressValue(hwnd, n.into(), 100)?;
            }
            bar.SetProgressState(hwnd, state)?;
        }
        Ok(())
    }
}

#[test]
fn aggregates_reported_tabs_and_acknowledges_background_failures() {
    let mut bar = Taskbar::default();
    let mut tabs = [1, 2, 3].map(|id| Terminal::virtual_tab(id, std::path::Path::new("."), "task"));
    tabs[0].virtual_output("\x1b]9;4;3\x07");
    assert_eq!(
        bar.progress(false, &tabs, None),
        Some(Progress::Running(None))
    );
    tabs[1].virtual_output("\x1b]9;4;1;20\x07");
    tabs[2].virtual_output("\x1b]9;4;1;80\x07");
    assert_eq!(
        bar.progress(false, &tabs, None),
        Some(Progress::Running(Some(50)))
    );
    tabs[2].virtual_finish(7);
    assert!(tabs[2].update_result(false, true));
    assert_eq!(bar.progress(false, &tabs, None), Some(Progress::Error(100)));
    tabs[2].update_result(true, false);
    assert_eq!(
        bar.progress(false, &tabs, None),
        Some(Progress::Running(Some(20)))
    );
    assert_eq!(tabs[2].unread_exit, Some(7));
    assert!(tabs[2].update_result(true, true));
    assert!(!tabs[2].update_result(true, false));
    assert_eq!(tabs[2].unread_exit, None);
    tabs[1].virtual_finish(0);
    tabs[1].update_result(true, false);
    assert_eq!(tabs[1].unread_exit, Some(0));
    tabs[0].virtual_output("\x1b]9;4;0\x07");
    assert_eq!(bar.progress(false, &tabs, None), None);
    tabs[0].virtual_output("\x1b]9;4;2;0\x07\x1b]9;4;0\x07");
    tabs[0].update_result(false, true);
    assert_eq!(bar.progress(false, &tabs, None), Some(Progress::Error(100)));
    tabs[0].update_result(true, true);
    assert_eq!(bar.progress(false, &tabs, None), None);
}

#[test]
fn file_jobs_share_the_bar_and_background_errors_survive_completion() {
    let mut bar = Taskbar::default();
    let file = |fraction, waiting| Some(FileProgress { fraction, waiting });
    let mut tabs = [Terminal::virtual_tab(1, std::path::Path::new("."), "build")];
    assert_eq!(
        bar.progress(true, &tabs, file(None, false)),
        Some(Progress::Running(None))
    );
    assert_eq!(
        bar.progress(true, &tabs, file(None, true)),
        Some(Progress::Warning(100))
    );
    assert_eq!(
        bar.progress(true, &tabs, file(Some(0.4), false)),
        Some(Progress::Running(Some(40)))
    );
    tabs[0].virtual_output("\x1b]9;4;1;80\x07");
    assert_eq!(
        bar.progress(true, &tabs, file(None, false)),
        Some(Progress::Running(Some(80)))
    );
    assert_eq!(
        bar.progress(true, &tabs, file(Some(0.4), true)),
        Some(Progress::Warning(60))
    );
    assert_eq!(
        bar.progress(true, &tabs, file(Some(0.4), false)),
        Some(Progress::Running(Some(60)))
    );
    bar.failed();
    for _ in 0..2 {
        assert_eq!(bar.progress(false, &tabs, None), Some(Progress::Error(100)));
    }
    assert_eq!(
        bar.progress(true, &tabs, None),
        Some(Progress::Running(Some(80)))
    );
    assert_eq!(bar.progress(false, &[], None), None);
    bar.failed();
    assert_eq!(bar.progress(true, &[], None), None);
}

#[test]
fn dock_weights_jobs_across_windows_and_drops_closed_window_errors() {
    let mut a = Jobs::default();
    a.add(Progress::Running(Some(10)));
    a.add(Progress::Running(Some(20)));
    let mut b = Jobs::default();
    b.add(Progress::Running(Some(90)));
    assert_eq!(a.merge(b).progress(), Some(Progress::Running(Some(40))));
    b.failed = true;
    assert_eq!(a.merge(b).progress(), Some(Progress::Error(100)));
    assert_eq!(a.progress(), Some(Progress::Running(Some(15))));
}
