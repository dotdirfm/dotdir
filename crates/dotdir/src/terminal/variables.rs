use chrono::{DateTime, Local};
use std::{fmt::Write, time::Duration};

#[derive(Default, Clone, Copy)]
pub(crate) struct LastCommand {
    pub code: Option<i64>,
    pub duration: Option<Duration>,
}

#[derive(Default)]
pub(super) struct Variables<'a> {
    pub repo: Option<&'a crate::git_client::Snapshot>,
    pub last: LastCommand,
    pub now: Option<DateTime<Local>>,
}

impl Variables<'_> {
    pub fn condition(&self, key: &str) -> bool {
        match key {
            "vcs" => self.repo.is_some(),
            "dirty" => self.repo.is_some_and(|r| r.count > 0),
            "tracking" => self.repo.is_some_and(|r| r.tracking.is_some()),
            "last" => self.last.duration.is_some(),
            "error" => self.last.code.is_some_and(|c| c != 0),
            _ => false,
        }
    }

    pub fn value(&mut self, key: &str) -> Option<String> {
        let (name, format) = key
            .split_once(':')
            .map_or((key, None), |(n, f)| (n, Some(f)));
        if matches!(name, "date" | "time") {
            let now = self.now.get_or_insert_with(Local::now);
            let fmt = format.unwrap_or(if name == "date" {
                "%Y-%m-%d"
            } else {
                "%H:%M:%S"
            });
            let mut text = String::new();
            // Invalid user formats must never panic inside the render loop.
            write!(text, "{}", now.format(fmt)).ok()?;
            return Some(text);
        }
        if key == "exit" {
            return Some(self.last.code.map(|c| c.to_string()).unwrap_or_default());
        }
        if key == "duration" {
            return Some(
                self.last
                    .duration
                    .map(|d| {
                        if d.as_secs() == 0 {
                            format!("{}ms", d.as_millis())
                        } else {
                            format!("{:.1}s", d.as_secs_f64())
                        }
                    })
                    .unwrap_or_default(),
            );
        }
        if !matches!(
            key,
            "vcs"
                | "branch"
                | "repo"
                | "changes"
                | "staged"
                | "unstaged"
                | "untracked"
                | "conflicts"
                | "ahead"
                | "behind"
        ) {
            return None;
        }
        let Some(r) = self.repo else {
            return Some(String::new());
        };
        let counts = &r.counts;
        Some(match key {
            "branch" => r.branch.clone(),
            "repo" => r
                .root
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            "changes" => r.count.to_string(),
            "staged" => counts.staged.to_string(),
            "unstaged" => counts.unstaged.to_string(),
            "untracked" => counts.untracked.to_string(),
            "conflicts" => counts.conflicts.to_string(),
            "ahead" => r.tracking.map(|v| v.0.to_string()).unwrap_or_default(),
            "behind" => r.tracking.map(|v| v.1.to_string()).unwrap_or_default(),
            _ => {
                let mut text = r.branch.clone();
                let (ahead, behind) = r.tracking.unwrap_or_default();
                for (symbol, count) in [
                    ("+", counts.staged),
                    ("~", counts.unstaged),
                    ("?", counts.untracked),
                    ("!", counts.conflicts),
                    ("↑", ahead),
                    ("↓", behind),
                ] {
                    if count > 0 {
                        write!(text, " {symbol}{count}").unwrap();
                    }
                }
                text
            }
        })
    }
}
