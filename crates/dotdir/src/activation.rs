//! Workspace ownership is an upward lookup. Recursive activation globs search
//! downwards only inside the chosen workspace, never every ancestor's subtree.
use dotdir_core::copy::CancelToken;
use globset::{GlobBuilder, GlobMatcher};
use std::{
    fs,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Default)]
pub(crate) struct Markers(Arc<[Marker]>);

struct Marker {
    literal: Option<PathBuf>,
    // For **/*.sln, a directory containing foo.sln owns that solution.
    owner: Option<(PathBuf, GlobMatcher)>,
    matcher: GlobMatcher,
    depth: usize,
}

impl Markers {
    pub fn new<'a>(patterns: impl Iterator<Item = &'a str>) -> Self {
        let glob = |s: &str| {
            GlobBuilder::new(s)
                .literal_separator(true)
                .case_insensitive(cfg!(windows))
                .build()
                .ok()
                .map(|g| g.compile_matcher())
        };
        let special = |s: &str| s.contains(['*', '?', '[', '{']);
        Self(
            patterns
                .filter_map(|s| {
                    let s = s.trim_start_matches("./");
                    if s.is_empty()
                        || s.contains(['\\', '\0'])
                        || Path::new(s)
                            .components()
                            .any(|c| !matches!(c, Component::Normal(_)))
                    {
                        return None;
                    }
                    let owned = s.strip_prefix("**/").unwrap_or(s);
                    let (dir, name) = owned.rsplit_once('/').unwrap_or(("", owned));
                    Some(Marker {
                        literal: (!special(s)).then(|| s.into()),
                        owner: if special(dir) {
                            None
                        } else {
                            glob(name).map(|matcher| (dir.into(), matcher))
                        },
                        matcher: glob(s)?,
                        depth: if s.contains("**") {
                            usize::MAX
                        } else {
                            s.split('/').count()
                        },
                    })
                })
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn owner(&self, dir: &Path) -> Option<PathBuf> {
        if self.is_empty() {
            return None;
        }
        let home = dirs::home_dir();
        let mut owner = None;
        for ancestor in dir.ancestors() {
            if ancestor != dir && (ancestor.parent().is_none() || Some(ancestor) == home.as_deref())
            {
                break;
            }
            if self.0.iter().any(|marker| {
                if let Some(path) = &marker.literal {
                    return ancestor.join(path).exists();
                }
                marker.owner.as_ref().is_some_and(|(prefix, name)| {
                    fs::read_dir(ancestor.join(prefix))
                        .into_iter()
                        .flatten()
                        .flatten()
                        .any(|entry| name.is_match(Path::new(&entry.file_name())))
                })
            }) {
                owner = Some(ancestor.to_owned());
            }
            if Some(ancestor) == home.as_deref() || ancestor.join(".git").exists() {
                break;
            }
        }
        owner
    }
}

pub(crate) struct Rule {
    pub id: String,
    pub markers: Markers,
    pub startup: bool,
}

pub(crate) enum Event {
    Workspace(Option<PathBuf>),
    Activate(String, Option<PathBuf>),
}

pub(crate) fn discover(
    dir: Option<&Path>,
    rules: Vec<Rule>,
    cancel: &CancelToken,
    mut publish: impl FnMut(Event),
) {
    let mut ready = Vec::new();
    let mut pending = Vec::new();
    for Rule {
        id,
        markers,
        startup,
    } in rules
    {
        if cancel.is_cancelled() {
            return;
        }
        let owner = dir.and_then(|dir| markers.owner(dir));
        if owner.is_some() || startup {
            ready.push((id, owner));
        } else if markers.0.iter().any(|m| m.depth > 1 && m.literal.is_none()) {
            pending.push((id, markers));
        }
    }
    let workspace = ready
        .iter()
        .filter_map(|(_, root)| root.as_deref())
        .min_by_key(|p| p.components().count())
        .or_else(|| dir.and_then(settings_workspace))
        .or(dir)
        .map(Path::to_owned);
    publish(Event::Workspace(workspace.clone()));
    for (id, owner) in ready {
        publish(Event::Activate(id, owner.or_else(|| workspace.clone())));
    }
    let Some(root) = workspace.as_deref().filter(|_| !pending.is_empty()) else {
        return;
    };
    if root.parent().is_none() || dirs::home_dir().is_some_and(|home| home.starts_with(root)) {
        return;
    }
    let max_depth = pending
        .iter()
        .flat_map(|(_, markers)| markers.0.iter().map(|m| m.depth))
        .max();
    let walker = ignore::WalkBuilder::new(root)
        .hidden(false)
        .follow_links(false)
        .max_depth(max_depth.filter(|depth| *depth != usize::MAX))
        .filter_entry(|entry| {
            entry.depth() == 0
                || (entry.file_name() != ".git"
                    && !(entry.file_type().is_some_and(|t| t.is_dir())
                        && entry.path().join(".git").exists()))
        })
        .build();
    for entry in walker.flatten() {
        if cancel.is_cancelled() || pending.is_empty() {
            return;
        }
        if entry.depth() == 0 {
            continue;
        }
        let relative = entry.path().strip_prefix(root).unwrap();
        pending.retain(|(id, markers)| {
            if markers.0.iter().any(|m| m.matcher.is_match(relative)) {
                publish(Event::Activate(id.clone(), Some(root.to_owned())));
                false
            } else {
                true
            }
        });
    }
}

/// A repository or an explicit settings file identifies a local workspace even
/// when no installed extension contributes markers for it.
pub(crate) fn settings_workspace(dir: &Path) -> Option<&Path> {
    let home = dirs::home_dir();
    dir.ancestors()
        .take_while(|p| *p == dir || (p.parent().is_some() && Some(*p) != home.as_deref()))
        .find(|p| p.join(".git").exists() || crate::project_settings::path(p).is_file())
}

pub(crate) fn repository(dir: &Path) -> Option<&Path> {
    dir.ancestors().find(|p| p.join(".git").exists())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn solution_ownership_and_recursive_activation() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let src = root.join("project/src");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir(root.join("project/.git")).unwrap();
        for name in [
            "outside.sln",
            "project/project.slnx",
            "project/src/sub.slnf",
        ] {
            fs::write(root.join(name), "").unwrap();
        }
        let markers = Markers::new(["**/*.{sln,slnf,slnx}"].into_iter());
        assert_eq!(markers.owner(&src), Some(root.join("project")));
        let other = root.join("other");
        fs::create_dir_all(other.join("nested")).unwrap();
        fs::create_dir(other.join(".git")).unwrap();
        fs::write(other.join("nested/found.sln"), "").unwrap();
        assert_eq!(markers.owner(&other), None);
        let mut matches = Vec::new();
        let src = other.join("src");
        fs::create_dir(&src).unwrap();
        discover(
            Some(&src),
            vec![Rule {
                id: "ext".into(),
                markers,
                startup: false,
            }],
            &CancelToken::new(),
            |event| {
                if let Event::Activate(id, Some(dir)) = event {
                    matches.push((id, dir));
                }
            },
        );
        assert_eq!(matches, vec![("ext".into(), other)]);
    }
}
