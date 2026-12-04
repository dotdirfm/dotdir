//! Read-only repository comparisons. Never invoke external diff drivers.
use anyhow::{Context, Result, ensure};
use git2::{Delta, Diff, DiffFindOptions, DiffOptions, FileMode, Patch, Repository};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Comparison {
    Working(PathBuf),
    Staged {
        path: PathBuf,
        previous: Option<PathBuf>,
    },
    // Empty base selects the first parent, or the empty tree for an initial commit.
    Revisions {
        base: String,
        target: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    File {
        old: Option<PathBuf>,
        new: Option<PathBuf>,
        status: String,
    },
    Note(String),
    Hunk(String),
    Text {
        old: Option<u32>,
        new: Option<u32>,
        origin: char,
        text: String,
    },
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub title: String,
    pub parent: Option<String>,
    pub lines: Vec<Line>,
    pub stops: Vec<usize>,
}

fn options() -> DiffOptions {
    let mut opts = DiffOptions::new();
    opts.disable_pathspec_match(true).max_size(8 * 1024 * 1024);
    opts
}

pub fn compare(root: &Path, query: &Comparison) -> Result<Report> {
    let repo = Repository::open(root)?;
    ensure!(
        repo.workdir()
            .and_then(|p| p.canonicalize().ok())
            .as_deref()
            == Some(root),
        "Git work tree changed"
    );
    let mut report = Report::default();
    let mut opts = options();
    let mut diff = match query {
        Comparison::Working(path) => {
            report.title = "Index → Working tree (saved)".into();
            opts.pathspec(path)
                .include_untracked(true)
                .recurse_untracked_dirs(true)
                .show_untracked_content(true);
            repo.diff_index_to_workdir(None, Some(&mut opts))?
        }
        Comparison::Staged { path, previous } => {
            report.title = "HEAD → Index".into();
            opts.pathspec(path);
            if let Some(old) = previous {
                opts.pathspec(old);
            }
            let tree = match repo.head() {
                Ok(head) => Some(head.peel_to_tree()?),
                Err(e) if e.code() == git2::ErrorCode::UnbornBranch => None,
                Err(e) => return Err(e.into()),
            };
            repo.diff_tree_to_index(tree.as_ref(), None, Some(&mut opts))?
        }
        Comparison::Revisions { base, target } => {
            let resolve = |name: &str| repo.revparse_single(name)?.peel_to_commit();
            let to = resolve(target).with_context(|| format!("Cannot resolve {target}"))?;
            report.parent = to.parent_id(0).ok().map(|id| id.to_string());
            let from = if !base.is_empty() {
                Some(resolve(base).with_context(|| format!("Cannot resolve {base}"))?)
            } else if to.parent_count() > 0 {
                Some(to.parent(0)?)
            } else {
                None
            };
            let left = from
                .as_ref()
                .map(|c| c.id().to_string()[..8].to_owned())
                .unwrap_or_else(|| "Empty tree".into());
            report.title = format!(
                "{left} → {}   {}",
                &to.id().to_string()[..8],
                to.summary().ok().flatten().unwrap_or("")
            );
            let tree = from.map(|c| c.tree()).transpose()?;
            repo.diff_tree_to_tree(tree.as_ref(), Some(&to.tree()?), Some(&mut opts))?
        }
    };
    if !matches!(query, Comparison::Working(_)) {
        diff.find_similar(Some(DiffFindOptions::new().renames(true)))?;
    }
    render(&diff, &mut report)?;
    Ok(report)
}

fn render(diff: &Diff<'_>, report: &mut Report) -> Result<()> {
    let mut bytes = 0usize;
    for i in 0..diff.deltas().len() {
        if report.lines.len() >= 100_000 {
            report.lines.push(Line::Note("Comparison truncated".into()));
            break;
        }
        let patch = Patch::from_diff(diff, i)?;
        let d = diff.get_delta(i).unwrap();
        let a = d.old_file();
        let b = d.new_file();
        let old = a
            .path()
            .filter(|_| !matches!(d.status(), Delta::Added | Delta::Untracked))
            .map(Path::to_owned);
        let new = b
            .path()
            .filter(|_| d.status() != Delta::Deleted)
            .map(Path::to_owned);
        let mut status = match d.status() {
            Delta::Untracked | Delta::Added => "Added".into(),
            s => format!("{s:?}"),
        };
        if a.mode() != b.mode() && old.is_some() && new.is_some() {
            status.push_str(&format!(" · {:?} → {:?}", a.mode(), b.mode()));
        }
        let start = report.lines.len();
        report.stops.push(start);
        report.lines.push(Line::File { old, new, status });
        let note = if d.status() == Delta::Conflicted {
            Some("Resolve this conflict in the working file.")
        } else if a.mode() == FileMode::Commit || b.mode() == FileMode::Commit {
            Some("Submodule reference changed.")
        } else if a.is_binary() || b.is_binary() {
            Some("Binary or oversized file. No text preview.")
        } else if patch.as_ref().is_none_or(|p| p.num_hunks() == 0) {
            Some("No text changes.")
        } else {
            None
        };
        if let Some(note) = note {
            report.lines.push(Line::Note(note.into()));
            continue;
        }
        let patch = patch.unwrap();
        for h in 0..patch.num_hunks() {
            let (header, count) = patch.hunk(h)?;
            if h > 0 {
                report.stops.push(report.lines.len());
            }
            report.lines.push(Line::Hunk(
                String::from_utf8_lossy(header.header()).trim_end().into(),
            ));
            for n in 0..count {
                let line = patch.line_in_hunk(h, n)?;
                bytes += line.content().len();
                if bytes > 16 * 1024 * 1024 || report.lines.len() >= 100_000 {
                    report.lines.push(Line::Note(
                        "Comparison truncated at the display limit.".into(),
                    ));
                    return Ok(());
                }
                let text = String::from_utf8_lossy(line.content())
                    .trim_end_matches(['\r', '\n'])
                    .to_owned();
                let origin = line.origin();
                report.lines.push(if matches!(origin, ' ' | '-' | '+') {
                    Line::Text {
                        old: line.old_lineno(),
                        new: line.new_lineno(),
                        origin,
                        text,
                    }
                } else {
                    Line::Note(text.trim().into())
                });
            }
        }
    }
    Ok(())
}
