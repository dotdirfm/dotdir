// Windows Terminal / ConEmu OSC 9;4. Observe the stream without consuming
// output meant for the terminal emulator or shell integration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Progress {
    Running(Option<u8>),
    Error(u8),
    Warning(u8),
}

impl Progress {
    pub fn label(self) -> String {
        match self {
            Self::Running(None) => tr_static!("progress-label-running").into(),
            Self::Running(Some(n)) => crate::tr!("progress-label-running-n", n = n),
            Self::Error(n) => crate::tr!("progress-label-error", n = n),
            Self::Warning(n) => crate::tr!("progress-label-warning", n = n),
        }
    }
}

#[derive(Default)]
pub(super) struct Tracker {
    pub current: Option<Progress>,
    // An error and its reset can arrive between two UI ticks.
    pub(super) saw_error: bool,
    pending: Vec<u8>,
}

impl Tracker {
    pub fn feed(&mut self, input: &[u8]) {
        const PREFIX: &[u8] = b"\x1b]9;4;";
        if self.pending.is_empty() && !input.contains(&27) {
            return;
        }
        for &b in input {
            if self.pending.is_empty() && b != 27 {
                continue;
            }
            if b == b'\\' && self.pending.ends_with(b"\x1b") && self.pending.len() > 1 {
                self.pending.pop();
                self.finish();
            } else if b == 7 {
                self.finish();
            } else if b == 27 && !self.pending.starts_with(PREFIX) {
                self.pending.clear();
                self.pending.push(b);
            } else {
                self.pending.push(b);
                if self.pending.len() > 24
                    || (!PREFIX.starts_with(&self.pending) && !self.pending.starts_with(PREFIX))
                {
                    self.pending.clear();
                }
            }
        }
    }

    fn finish(&mut self) {
        if let Some(args) = self.pending.strip_prefix(b"\x1b]9;4;") {
            let mut fields = args.split(|b| *b == b';');
            let state = fields.next();
            let value = fields.next().unwrap_or_default();
            let percent = if value.is_empty() {
                Some(0)
            } else {
                std::str::from_utf8(value)
                    .ok()
                    .and_then(|s| s.parse::<u8>().ok())
                    .filter(|n| *n <= 100)
            };
            if fields.next().is_none() {
                self.current = match (state, percent) {
                    (Some(b"0"), _) => None,
                    (Some(b"1"), Some(n)) => Some(Progress::Running(Some(n))),
                    (Some(b"2"), Some(n)) => {
                        self.saw_error = true;
                        Some(Progress::Error(n))
                    }
                    (Some(b"3"), _) => Some(Progress::Running(None)),
                    (Some(b"4"), Some(n)) => Some(Progress::Warning(n)),
                    _ => self.current,
                }
            }
        }
        self.pending.clear();
    }
}

#[test]
fn fragmented_progress_and_both_terminators() {
    let mut t = Tracker::default();
    for b in b"text\x1b]9;4;1;65\x1b\\" {
        t.feed(&[*b])
    }
    assert_eq!(t.current, Some(Progress::Running(Some(65))));
    t.feed(b"\x1b]9;4;1;101\x07\x1b]0;title\x07");
    assert_eq!(t.current, Some(Progress::Running(Some(65))));
    t.feed(b"\x1b]9;4;2;42\x07");
    assert_eq!(t.current, Some(Progress::Error(42)));
    t.feed(b"\x1b]9;4;3\x07");
    assert_eq!(t.current, Some(Progress::Running(None)));
    t.feed(b"\x1b]9;4;4;99\x07");
    assert_eq!(t.current, Some(Progress::Warning(99)));
    t.feed(b"\x1b]9;4;0;0\x07");
    assert_eq!(t.current, None);
}

#[test]
fn extension_terminal_progress_is_independent_and_ends_with_the_tab() {
    let mut t = super::Terminal::virtual_tab(1, std::path::Path::new("."), "build");
    assert_eq!(t.tab_progress(), None);
    t.virtual_output("\x1b]9;4;1;");
    t.virtual_output("75\x07");
    assert_eq!(t.tab_progress(), Some(Progress::Running(Some(75))));
    t.virtual_finish(0);
    assert_eq!(t.tab_progress(), None);
}

// Keep totals until the final render so every measured job has equal weight,
// even when several jobs share a window.
#[cfg(any(windows, target_os = "macos", test))]
#[derive(Default, Clone, Copy)]
pub(crate) struct Jobs {
    sum: u64,
    count: u64,
    pub(crate) busy: bool,
    pub(crate) warning: bool,
    error: bool,
    pub(crate) failed: bool,
}

#[cfg(any(windows, target_os = "macos", test))]
impl Jobs {
    pub(crate) fn add(&mut self, progress: Progress) {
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
    pub(crate) fn merge(mut self, other: Self) -> Self {
        self.sum += other.sum;
        self.count += other.count;
        self.busy |= other.busy;
        self.warning |= other.warning;
        self.error |= other.error;
        self.failed |= other.failed;
        self
    }

    pub(crate) fn progress(self) -> Option<Progress> {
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
