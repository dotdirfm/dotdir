use std::{
    collections::{BTreeSet, VecDeque},
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(crate) struct Prompt {
    pub draft: String,
    pub(super) history: VecDeque<String>,
    browsing: Option<(usize, String)>,
    pub menu: Option<Menu>,
    pub revision: u64,
}
pub(crate) struct Menu {
    pub original: String,
    pub items: Vec<String>,
    pub index: usize,
}
impl Prompt {
    pub fn suggestion(&self, line: &str) -> String {
        if line.is_empty() {
            return String::new();
        }
        self.history
            .iter()
            .rev()
            .find_map(|s| {
                s.strip_prefix(line)
                    .filter(|v| !v.is_empty() && !v.contains(['\n', '\r']))
            })
            .unwrap_or_default()
            .to_owned()
    }
    pub fn edited(&mut self) {
        self.browsing = None;
        self.menu = None;
        self.revision = self.revision.wrapping_add(1);
    }
    pub fn remember(&mut self, line: &str) {
        self.edited();
        if line.starts_with(char::is_whitespace)
            || line.len() > 16384
            || self.history.back().is_some_and(|s| s == line)
        {
            return;
        }
        self.history.push_back(line.into());
        if self.history.len() > 500 {
            self.history.pop_front();
        }
    }
    pub fn browsing_history(&self) -> bool {
        self.browsing.is_some()
    }
    pub fn history(&mut self, current: &str, up: bool) -> Option<String> {
        let len = self.history.len();
        let (i, draft) = self
            .browsing
            .take()
            .unwrap_or_else(|| (len, current.into()));
        let next = if up {
            i.saturating_sub(1)
        } else {
            (i + 1).min(len)
        };
        if next == len {
            return (i != len).then_some(draft);
        }
        // A pending Tab request must not reopen its menu over recalled input.
        self.revision = self.revision.wrapping_add(1);
        self.browsing = Some((next, draft));
        self.history.get(next).cloned()
    }
    pub fn cancel(&mut self) -> Option<String> {
        self.menu
            .take()
            .map(|m| m.original)
            .or_else(|| self.browsing.take().map(|(_, draft)| draft))
    }
}

pub(crate) struct Request {
    pub dialect: String,
    pub inventory: PathBuf,
    pub cwd: PathBuf,
    pub line: String,
}
fn bare(c: char) -> bool {
    c.is_alphanumeric() || "_-./+".contains(c)
}
pub(crate) fn quote(s: &str, dialect: &str) -> String {
    if s.chars().all(bare) {
        return s.into();
    }
    let escaped = match dialect {
        "powershell" => s.replace('\'', "''"),
        "fish" => s.replace('\\', "\\\\").replace('\'', "\\'"),
        _ => s.replace('\'', "'\\''"),
    };
    format!("'{escaped}'")
}
fn executable(e: &std::fs::DirEntry) -> bool {
    let Ok(m) = e.metadata().or_else(|_| std::fs::metadata(e.path())) else {
        return false;
    };
    if m.is_symlink() {
        return std::fs::metadata(e.path()).is_ok_and(|m| executable_file(&m, &e.path()));
    }
    executable_file(&m, &e.path())
}
pub(crate) fn executable_file(m: &std::fs::Metadata, _path: &Path) -> bool {
    if !m.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        m.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        _path.extension().is_some_and(|s| {
            matches!(
                s.to_string_lossy().to_ascii_lowercase().as_str(),
                "exe" | "cmd" | "bat" | "com" | "ps1"
            )
        })
    }
}
impl Request {
    // Only complete simple tokens. Never pass the draft to a shell parser.
    pub fn collect(self) -> Vec<String> {
        let ps = self.dialect == "powershell";
        let split = self
            .line
            .rfind(char::is_whitespace)
            .map_or(0, |i| i + self.line[i..].chars().next().unwrap().len_utf8());
        let (head, word) = self.line.split_at(split);
        if !self
            .line
            .chars()
            .all(|c| bare(c) || c == ' ' || (ps && ":\\".contains(c)))
        {
            return vec![];
        }
        let mut result = BTreeSet::new();
        let matches = |s: &str, p: &str| {
            s.starts_with(p) || (ps && s.to_ascii_lowercase().starts_with(&p.to_ascii_lowercase()))
        };
        if head.trim().is_empty() && !word.contains(['/', '\\']) {
            let mut inventory = String::new();
            if let Ok(f) = std::fs::File::open(self.inventory) {
                let _ = f.take(512 * 1024).read_to_string(&mut inventory);
            }
            let mut lines = inventory.lines();
            let paths = lines
                .next()
                .map(Into::into)
                .or_else(|| std::env::var_os("PATH"))
                .unwrap_or_default();
            let mut add = |s: &str| {
                if matches(s, word) && s.chars().all(bare) && !s.is_empty() && !s.starts_with("_dd")
                {
                    result.insert(format!("{head}{s}"));
                }
            };
            for name in lines {
                add(name)
            }
            for dir in std::env::split_paths(&paths).take(128) {
                for e in std::fs::read_dir(self.cwd.join(dir))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .take(20000)
                {
                    if let Some(s) = e.file_name().to_str()
                        && matches(s, word)
                        && executable(&e)
                    {
                        add(s)
                    }
                }
            }
        }
        let (base, prefix) =
            word.split_at(word.rfind(std::path::is_separator).map_or(0, |i| i + 1));
        for e in std::fs::read_dir(self.cwd.join(base))
            .into_iter()
            .flatten()
            .flatten()
            .take(20000)
        {
            let Some(name) = e.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if (ps && name.contains(['‘', '’', '‚', '‛']))
                || name.chars().any(char::is_control)
                || (!prefix.starts_with('.') && name.starts_with('.'))
                || !matches(&name, prefix)
            {
                continue;
            }
            let dir = e.path().is_dir();
            if (head.trim() == "cd" && !dir) || (head.trim().is_empty() && base.is_empty() && !dir)
            {
                continue;
            }
            let suffix = if dir { "/" } else { "" };
            result.insert(format!(
                "{head}{}",
                quote(&format!("{base}{name}{suffix}"), &self.dialect)
            ));
        }
        result.into_iter().take(256).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_suffix_is_recent_private_and_single_line() {
        let mut p = Prompt::default();
        for s in ["echo old", "echo new", "echo more\nexit", " secret"] {
            p.remember(s)
        }
        assert_eq!(p.suggestion("echo "), "new");
        assert_eq!(p.suggestion(" "), "");
        assert_eq!(p.suggestion(""), "");
    }
    #[test]
    fn recalling_named_folders_stays_in_history_until_the_draft_or_an_edit() {
        let mut p = Prompt::default();
        for line in ["ls", "cd::work", "cd:work", "echo hi"] {
            p.remember(line);
        }
        let mut line = "draft".to_owned();
        for (up, expected) in [
            (true, "echo hi"),
            (true, "cd:work"),
            (true, "cd::work"),
            (true, "ls"),
            (false, "cd::work"),
            (false, "cd:work"),
            (false, "echo hi"),
            (false, "draft"),
        ] {
            line = p.history(&line, up).unwrap();
            assert_eq!(line, expected);
            assert_eq!(p.browsing_history(), expected != "draft");
        }
        p.history("draft", true);
        p.history("echo hi", true);
        p.edited();
        assert!(!p.browsing_history());
    }
    #[test]
    fn history_is_private_and_restores_the_draft() {
        let mut a = Prompt::default();
        let mut b = Prompt::default();
        for s in ["first", "second", "second", " private"] {
            a.remember(s)
        }
        assert_eq!(b.history("", true), None);
        assert_eq!(a.history("draft", true).as_deref(), Some("second"));
        assert_eq!(a.history("second", true).as_deref(), Some("first"));
        assert_eq!(a.history("first", false).as_deref(), Some("second"));
        assert_eq!(a.history("second", false).as_deref(), Some("draft"));
        a.history("draft", true);
        assert_eq!(a.cancel().as_deref(), Some("draft"));
    }
    #[test]
    fn suggestions_quote_paths_and_never_evaluate_drafts() {
        let d = tempfile::tempdir().unwrap();
        let inventory = d.path().join("commands");
        std::fs::write(&inventory, "missing\nMyAlias\nevil;exit\n").unwrap();
        std::fs::create_dir(d.path().join("two words")).unwrap();
        std::fs::write(d.path().join("two's"), "").unwrap();
        let get = |dialect: &str, line: &str| {
            Request {
                dialect: dialect.into(),
                line: line.into(),
                inventory: inventory.clone(),
                cwd: d.path().into(),
            }
            .collect()
        };
        assert_eq!(get("powershell", "myal"), ["MyAlias"]);
        assert_eq!(get("zsh", "cd tw"), ["cd 'two words/'"]);
        assert!(get("fish", "echo $(touch marker)").is_empty());
        assert!(get("bash", "evil").is_empty());
        assert!(!d.path().join("marker").exists());
        assert_eq!(quote("two's", "powershell"), "'two''s'");
        assert_eq!(quote("two's", "fish"), "'two\\'s'");
        assert_eq!(quote("two's", "bash"), "'two'\\''s'");
    }
}
