//! The local repository data shared by the two VS Code hosts.
use super::*;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

fn remote_url(url: Option<&str>) -> Option<String> {
    let url = url?;
    if let Some((scheme, rest)) = url.split_once("://") {
        let authority = rest.split('/').next()?;
        if authority.contains('@')
            && (scheme != "ssh" || authority.split('@').next()?.contains(':'))
        {
            return Some(format!("{scheme}://{}", &rest[authority.rfind('@')? + 1..]));
        }
    }
    Some(url.into())
}

fn describe(root: &Path) -> Result<Value> {
    let snapshot = Snapshot::read(root)?;
    let repo = Repository::open(root)?;
    let head = repo.head().ok();
    let mut branch = json!({"type":0});
    if !repo.head_detached()? {
        branch["name"] = json!(snapshot.branch);
    }
    if let Some(head) = head {
        branch["commit"] = json!(head.target().map(|id| id.to_string()));
        if head.is_branch()
            && let Ok(up) = Branch::wrap(head).upstream()
            && let Some((remote, name)) = up.get().shorthand().ok().and_then(|n| n.split_once('/'))
        {
            branch["upstream"] = json!({"remote":remote,"name":name,"commit":up.get().target().map(|id|id.to_string())});
        }
    }
    if let Some((ahead, behind)) = snapshot.tracking {
        branch["ahead"] = json!(ahead);
        branch["behind"] = json!(behind);
    }
    let mut refs = vec![];
    for reference in repo.references()? {
        let r = reference?;
        let kind = if r.is_branch() {
            0
        } else if r.is_remote() {
            1
        } else if r.is_tag() {
            2
        } else {
            continue;
        };
        let Ok(name) = r.shorthand() else { continue };
        let mut item = json!({"type":kind,"name":name,"commit":r.target().map(|id|id.to_string())});
        if kind == 1 {
            item["remote"] = json!(name.split('/').next());
        }
        refs.push(item);
    }
    refs.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    let mut remotes = vec![];
    for name in repo.remotes()?.iter().flatten().flatten() {
        let r = repo.find_remote(name)?;
        remotes.push(json!({"name":name,"fetchUrl":remote_url(r.url().ok()),"pushUrl":remote_url(r.pushurl().ok().flatten().or(r.url().ok())),"isReadOnly":false}));
    }
    let files: Vec<_> = snapshot
        .files
        .iter()
        .map(|f| {
            let (group, status) = match f.group {
                Group::Conflict => ("mergeChanges", "BOTH_MODIFIED"),
                Group::Staged => (
                    "indexChanges",
                    match f.change {
                        Change::Added => "INDEX_ADDED",
                        Change::Deleted => "INDEX_DELETED",
                        Change::Renamed => "INDEX_RENAMED",
                        _ => "INDEX_MODIFIED",
                    },
                ),
                Group::Untracked => ("workingTreeChanges", "UNTRACKED"),
                Group::Unstaged => (
                    "workingTreeChanges",
                    if f.change == Change::Deleted {
                        "DELETED"
                    } else {
                        "MODIFIED"
                    },
                ),
            };
            json!({"group":group,"status":status,"path":f.path,"previous":f.previous})
        })
        .collect();
    let submodules:Vec<_>=repo.submodules().unwrap_or_default().iter().map(|s|{
json!({"name":s.name().ok(),"path":s.path(),"url":remote_url(s.url().ok().flatten())})
}).collect();
    Ok(
        json!({"root":root,"HEAD":branch,"refs":refs,"remotes":remotes,"submodules":submodules,"files":files}),
    )
}

/// Only the host supplies the workspace and trust decision. Reads may discover
/// an enclosing repository, but a child workspace cannot authorize writes there.
pub fn extension_request(workspace: Option<&Path>, trusted: bool, params: &Value) -> Result<Value> {
    let Some(folder) = workspace else {
        ensure!(params["action"].is_null(), "No active Git workspace");
        return Ok(json!([]));
    };
    let folder = folder.canonicalize()?;
    let mut roots: Vec<_> = discover(&folder).into_iter().collect();
    for path in params["folders"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if let Ok(path) = Path::new(path).canonicalize()
            && path.starts_with(&folder)
            && let Some(root) = discover(&path)
            && !roots.contains(&root)
        {
            roots.push(root);
        }
    }
    if let Some(action) = params["action"].as_str() {
        ensure!(trusted, "Git changes require a trusted workspace");
        let root = Path::new(params["root"].as_str().context("Missing repository")?);
        ensure!(
            roots.iter().any(|p| p == root) && root.starts_with(&folder),
            "Repository outside the trusted workspace"
        );
        match action {
            "stage" | "unstage" => {
                let stage = action == "stage";
                let snapshot = Snapshot::read(root)?;
                let paths = params["paths"].as_array().context("Expected paths")?;
                ensure!(!paths.is_empty(), "Specify files to change");
                let mut files = vec![];
                for path in paths {
                    let relative =
                        Path::new(path.as_str().context("Invalid file")?).strip_prefix(root)?;
                    let file = snapshot
                        .files
                        .iter()
                        .find(|f| f.path == relative && (f.group == Group::Staged) != stage)
                        .context("No matching Git change")?;
                    if !files.contains(&file) {
                        files.push(file);
                    }
                }
                for file in files {
                    perform(
                        root,
                        file,
                        if stage {
                            Action::Stage
                        } else {
                            Action::Unstage
                        },
                    )?;
                }
            }
            "checkout" => {
                let branch = params["branch"].as_str().context("Missing local branch")?;
                Operation::Switch(branch.into()).run(root, params["current"].as_str())?;
            }
            "commit" => commit(
                root,
                params["message"]
                    .as_str()
                    .context("Missing commit message")?,
            )?,
            _ => bail!("Unsupported Git operation"),
        }
    }
    Ok(Value::Array(
        roots.iter().map(|p| describe(p)).collect::<Result<_>>()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_git_reads_and_writes() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let repo = Repository::init(&root)?;
        repo.remote("origin", "https://example@example.org/project")?;
        let child = root.join("src");
        std::fs::create_dir(&child)?;
        let file = child.join("sample");
        std::fs::write(&file, "sample")?;
        let state = extension_request(Some(&child), false, &json!({}))?;
        assert_eq!(
            state[0]["remotes"][0]["fetchUrl"],
            "https://example.org/project"
        );
        let stage = json!({"root":root,"action":"stage","paths":[file]});
        assert!(extension_request(Some(&root), false, &stage).is_err());
        assert!(extension_request(Some(&child), true, &stage).is_err());
        let staged = extension_request(Some(&root), true, &stage)?;
        assert_eq!(staged[0]["files"][0]["status"], "INDEX_ADDED");
        Ok(())
    }
}
