use super::*;
use plan::review::Page;

fn linked(changes: &[WorkspaceChange]) -> bool {
    let mut seen = HashSet::new();
    changes.iter().any(|change| match change {
        WorkspaceChange::Text(file) => !seen.insert(file.uri.as_str()),
        WorkspaceChange::Resource(_) => true,
    })
}

fn select(
    mut changes: Vec<WorkspaceChange>,
    choices: Vec<Vec<bool>>,
) -> Result<Vec<WorkspaceChange>> {
    ensure!(
        changes.len() == choices.len() && !linked(&changes),
        "Dependent edits"
    );
    for (change, keep) in changes.iter_mut().zip(choices) {
        let WorkspaceChange::Text(file) = change else {
            unreachable!()
        };
        ensure!(file.edits.len() == keep.len(), "Invalid selection");
        let mut keep = keep.into_iter();
        file.edits.retain(|_| keep.next() == Some(true));
    }
    changes.retain(|c| matches!(c,WorkspaceChange::Text(f) if !f.edits.is_empty()));
    ensure!(!changes.is_empty(), "{}", tr_static!("review-cancelled"));
    Ok(changes)
}

async fn ask(
    cx: &mut AsyncWindowContext,
    title: &str,
    detail: &str,
    labels: &[&str],
) -> Result<usize> {
    let mut buttons = vec![PromptButton::cancel(crate::tr!(
        "dialogs-render-modal-cancel"
    ))];
    buttons.extend(labels.iter().map(|s| PromptButton::new(s.to_string())));
    let answer = cx
        .prompt(PromptLevel::Info, title, Some(detail), &buttons)
        .await?;
    ensure!(answer > 0, "{}", tr_static!("review-cancelled"));
    Ok(answer)
}

async fn review(
    cx: &mut AsyncWindowContext,
    pages: &[Page],
    locked: bool,
) -> Result<Option<Vec<Vec<bool>>>> {
    let mut choices = Vec::new();
    let mut total = 0;
    for page in pages {
        let count = page.hunks.len();
        let title = crate::tr!("review-count", count = count);
        let show = tr_static!("review-details");
        let include = tr_static!("review-include");
        let skip = tr_static!("review-skip");
        let next = tr_static!("review-next");
        let labels = if locked {
            vec![next, show]
        } else {
            vec![include, show, skip]
        };
        let summary = format!(
            "{}\n{}\n{}",
            page.name,
            if locked {
                tr_static!("review-linked")
            } else {
                ""
            },
            page.hunks
                .iter()
                .take(2)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
        let labels = if count < 3 && (locked || count < 2) {
            if locked {
                vec![next]
            } else {
                vec![include, skip]
            }
        } else {
            labels
        };
        let answer = ask(cx, &title, &summary, &labels).await?;
        let mut keep = vec![answer == 1; count];
        if answer == 2 && count >= 2 {
            for (selected, hunk) in keep.iter_mut().zip(&page.hunks) {
                let options = if locked {
                    vec![next]
                } else {
                    vec![include, skip]
                };
                *selected = ask(cx, &page.name, hunk, &options).await? == 1;
            }
        }
        total += keep.iter().filter(|&&v| v).count();
        choices.push(keep);
    }
    ensure!(locked || total > 0, "{}", tr_static!("review-cancelled"));
    ask(
        cx,
        tr_static!("review-apply"),
        &crate::tr!("review-count", count = total),
        &[tr_static!("review-apply")],
    )
    .await?;
    Ok((!locked).then_some(choices))
}

impl DotDir {
    pub(in crate::app) fn review_workspace(
        &mut self,
        changes: Vec<WorkspaceChange>,
        atomic: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<usize>, &mut Context<Self>) + 'static,
    ) {
        if changes.len() == 1 && matches!(&changes[0],WorkspaceChange::Text(f) if f.edits.len()<=1)
        {
            return self.edit_workspace(changes, window, cx, done);
        }
        let open = self.open_for_edit(cx);
        let generation = self.extension_generation;
        let locked = atomic || linked(&changes);
        let task = cx.background_executor().spawn(async move {
            let pages = plan::review::pages(&changes, &open)?;
            Ok::<_, anyhow::Error>((changes, pages, open))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let (changes, pages, open) = task.await?;
                let choices = review(cx, &pages, locked).await?;
                let changes = match choices {
                    None => changes,
                    Some(choices) => select(changes, choices)?,
                };
                Ok::<_, anyhow::Error>((changes, open))
            }
            .await;
            let _ = this.update_in(cx, |view, window, cx| {
                match result.and_then(|(changes, open)| {
                    ensure!(
                        generation == view.extension_generation
                            && open
                                .iter()
                                .map(|o| &o.version)
                                .eq(view.open_for_edit(cx).iter().map(|o| &o.version)),
                        "{}",
                        tr_static!("review-stale")
                    );
                    Ok(changes)
                }) {
                    Ok(changes) => view.edit_workspace(changes, window, cx, done),
                    Err(e) => done(view, Err(e), cx),
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn fixture(path: &Path) -> WorkspaceChange {
        let edit = |start, end, label: &str| json!({"range":{"start":{"line":0,"character":start},"end":{"line":0,"character":end}},"newText":label});
        WorkspaceChange::Text(
            serde_json::from_value(json!({
                "uri":url::Url::from_file_path(path).unwrap().as_str(),
                "digest":<[u8;32]>::from(Sha256::digest("😀ab".as_bytes())),
                "edits":[edit(2,3,"X"),edit(3,4,"Y")]
            }))
            .unwrap(),
        )
    }
    #[::core::prelude::v1::test]
    fn preview_utf16_subset_and_stale_disk() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("example");
        fs::write(&path, "😀ab")?;
        let changes = vec![fixture(&path)];
        let pages = plan::review::pages(&changes, &[])?;
        assert_eq!(pages[0].hunks, ["1:3\n− a\n+ X", "1:4\n− b\n+ Y"]);
        assert_eq!(fs::read_to_string(&path)?, "😀ab");
        let subset = select(changes, vec![vec![false, true]])?;
        let WorkspaceChange::Text(file) = &subset[0] else {
            panic!()
        };
        assert_eq!(file.edits.len(), 1);
        assert_eq!(file.edits[0].new_text, "Y");
        assert!(select(vec![fixture(&path)], vec![vec![false, false]]).is_err());
        assert!(linked(&[fixture(&path), fixture(&path)]));
        fs::write(&path, "😀ac")?;
        assert!(plan::review::pages(&subset, &[]).is_err());
        assert_eq!(fs::read_to_string(path)?, "😀ac");
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn preview_dirty_buffer_and_overlap() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().canonicalize()?.join("example");
        fs::write(&path, "saved")?;
        let open = [Open {
            version: Version {
                window: 1,
                document: Some(1),
                revision: 1,
                path: path.clone(),
                busy: false,
                writable: true,
            },
            text: Some(Rope::from("😀ab")),
        }];
        assert_eq!(
            plan::review::pages(&[fixture(&path)], &open)?[0]
                .hunks
                .len(),
            2
        );
        let mut change = fixture(&path);
        let WorkspaceChange::Text(f) = &mut change else {
            panic!()
        };
        f.edits[1].range = f.edits[0].range;
        assert!(plan::review::pages(&[change], &open).is_err());
        assert_eq!(fs::read_to_string(path)?, "saved");
        Ok(())
    }
}
