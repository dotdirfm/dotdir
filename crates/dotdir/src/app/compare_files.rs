use super::*;
use crate::{
    encoding::Codec,
    git_client::{Line, Report},
};
use anyhow::{Result, ensure};
use std::io::Read;

pub(super) const MAX: usize = 4 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Input {
    Disk(PathBuf, Codec),
    Text(String, Arc<str>),
}

impl Input {
    fn label(&self) -> String {
        match self {
            Self::Disk(path, _) => path.display().to_string(),
            Self::Text(label, _) => label.clone(),
        }
    }

    fn read(&self) -> Result<Arc<str>> {
        let text = match self {
            Self::Text(_, text) => text.clone(),
            Self::Disk(path, codec) => read_text(path, *codec)?.into(),
        };
        ensure!(
            text.len() <= MAX && text.lines().take(100_001).count() <= 100_000,
            tr_static!("compare-size")
        );
        ensure!(!text.contains('\0'), tr_static!("compare-binary"));
        Ok(text)
    }
}

pub(super) fn read_text(path: &Path, fallback: Codec) -> Result<String> {
    let meta = path.metadata()?;
    ensure!(meta.is_file(), tr_static!("compare-files-only"));
    ensure!(meta.len() <= MAX as u64, tr_static!("compare-size"));
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX, tr_static!("compare-size"));
    Codec::detect(&bytes, fallback)
        .decode(&bytes)
        .context(tr_static!("compare-binary"))
}

pub(super) fn compare([a, b]: &[Input; 2]) -> Result<Report> {
    let mut report = Report {
        title: format!("{} → {}", a.label(), b.label()),
        ..Default::default()
    };
    let (old, new) = (a.read()?, b.read()?);
    let diff = similar::TextDiff::configure()
        .timeout(Duration::from_secs(2))
        .diff_lines(old.as_ref(), new.as_ref());
    for group in diff.grouped_ops(3) {
        report.stops.push(report.lines.len());
        let first = &group[0];
        report.lines.push(Line::Hunk(format!(
            "@@ -{} +{} @@",
            first.old_range().start + 1,
            first.new_range().start + 1
        )));
        for change in group.iter().flat_map(|op| diff.iter_changes(op)) {
            let raw = change.value();
            let text = if let Some(line) = raw.strip_suffix('\n') {
                line.replace('\r', "␍")
            } else {
                format!("{raw} ⏎̸")
            };
            report.lines.push(Line::Text {
                old: change.old_index().map(|i| i as u32 + 1),
                new: change.new_index().map(|i| i as u32 + 1),
                origin: match change.tag() {
                    similar::ChangeTag::Insert => '+',
                    similar::ChangeTag::Delete => '-',
                    similar::ChangeTag::Equal => ' ',
                },
                text,
            });
        }
    }
    Ok(report)
}

impl DotDir {
    fn panel_input(&self, pane: usize) -> Option<Input> {
        let d = self.directory(pane)?;
        Some(Input::Disk(
            d.entries.get(d.cursor)?.path.local()?.to_owned(),
            Codec::default(),
        ))
    }

    pub(super) fn compare_command(
        &mut self,
        command: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pair = match command {
            "compare-panels" => self
                .panel_input(self.active)
                .zip(self.panel_input(1 - self.active)),
            "compare-marked" => self.directory(self.active).and_then(|d| {
                if d.marked.len() != 2 {
                    return None;
                }
                let mut files = d.entries.iter().filter(|e| d.marked.contains(&e.path));
                let mut next = || {
                    Some(Input::Disk(
                        files.next()?.path.local()?.to_owned(),
                        Codec::default(),
                    ))
                };
                next().zip(next())
            }),
            "compare-clipboard" => {
                let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else {
                    return self.error(tr_static!("compare-empty-clipboard"), cx);
                };
                let current = self
                    .active_document()
                    .and_then(|id| self.buffer_input(id, cx))
                    .or_else(|| self.panel_input(self.active));
                current.map(|a| {
                    (
                        a,
                        Input::Text(tr_static!("compare-clipboard-label").into(), text.into()),
                    )
                })
            }
            _ => self.active_document().and_then(|id| {
                let d = self.documents.get(&id)?;
                Some((
                    Input::Disk(d.path.local()?.to_owned(), d.codec),
                    self.buffer_input(id, cx)?,
                ))
            }),
        };
        if let Some((a, b)) = pair {
            self.open_comparison([a, b], w, cx);
        } else {
            self.error(tr_static!("compare-files-only"), cx);
        }
    }

    pub(super) fn buffer_input(&self, id: u64, cx: &App) -> Option<Input> {
        let d = self.documents.get(&id)?;
        Some(Input::Text(
            format!("{} · {}", d.path.display(), tr_static!("compare-buffer")),
            d.input.read(cx).text().to_string().into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn text(value: &str) -> Input {
        Input::Text("draft".into(), value.into())
    }
    #[::core::prelude::v1::test]
    fn compare_files_numbers_changes_and_handles_missing_newline() {
        let r = compare(&[text("first\n二\n"), text("first\n二")]).unwrap();
        assert_eq!(r.stops, [0]);
        assert!(matches!(
            r.lines[2],
            Line::Text {
                origin: '-',
                old: Some(2),
                new: None,
                ..
            }
        ));
        assert!(matches!(
            r.lines[3],
            Line::Text {
                origin: '+',
                old: None,
                new: Some(2),
                ..
            }
        ));
        assert!(
            compare(&[text("abc"), text("abc")])
                .unwrap()
                .lines
                .is_empty()
        );
    }
    #[::core::prelude::v1::test]
    fn compare_files_handles_insert_delete_and_separate_hunks() {
        for (a, b, sign) in [("", "x\n", '+'), ("x\n", "", '-')] {
            let r = compare(&[text(a), text(b)]).unwrap();
            assert!(matches!(r.lines[1],Line::Text{origin,..} if origin==sign));
        }
        let gap = "unchanged\n".repeat(12);
        let r = compare(&[text(&format!("a\n{gap}b")), text(&format!("c\n{gap}d"))]).unwrap();
        assert_eq!(r.stops.len(), 2);
    }
    #[::core::prelude::v1::test]
    fn compare_files_bounds_and_rejects_binary() {
        assert!(text("a\0b").read().is_err());
        assert!(text(&"a".repeat(MAX + 1)).read().is_err());
        let root = tempfile::tempdir().unwrap();
        let a = root.path().join("тест.txt");
        std::fs::write(&a, "saved").unwrap();
        let r = compare(&[Input::Disk(a.clone(), Codec::default()), text("draft")]).unwrap();
        assert!(!r.lines.is_empty());
        assert_eq!(std::fs::read_to_string(a).unwrap(), "saved");
    }
}
