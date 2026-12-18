//! Trial enablement exists only in the current window. A checkpoint can
//! resume a trial, but cannot grant trust, install or enable an extension.
use super::*;
use anyhow::{Result, ensure};
use std::collections::BTreeSet;
type Group = BTreeSet<String>;

fn groups(
    extensions: impl IntoIterator<Item = (String, Vec<String>)>,
    enabled: &[String],
) -> Vec<Group> {
    let eligible: Group = enabled.iter().map(|x| x.to_lowercase()).collect();
    let mut sets: Vec<Group> = vec![];
    for (id, deps) in extensions {
        let id = id.to_lowercase();
        if !eligible.contains(&id) || id.starts_with("dotdirfm.") {
            continue;
        }
        let mut group = Group::from([id]);
        group.extend(
            deps.into_iter()
                .map(|s| s.to_lowercase())
                .filter(|s| eligible.contains(s) && !s.starts_with("dotdirfm.")),
        );
        sets.retain(|existing| {
            if existing.is_disjoint(&group) {
                true
            } else {
                group.extend(existing.iter().cloned());
                false
            }
        });
        sets.push(group);
    }
    sets.sort();
    sets
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, PartialEq)]
pub(super) struct Trial {
    root: PathBuf,
    pub(super) original: Vec<String>,
    inventory: Vec<Group>,
    remaining: Vec<Group>,
    baseline: bool,
}
impl Trial {
    fn new(root: PathBuf, original: Vec<String>, inventory: Vec<Group>) -> Self {
        Self {
            root,
            original,
            remaining: inventory.clone(),
            inventory,
            baseline: true,
        }
    }
    fn valid(&self, fresh: &Self) -> bool {
        self.root == fresh.root
            && self.original == fresh.original
            && self.inventory == fresh.inventory
            && !self.remaining.is_empty()
            && self.remaining.windows(2).all(|p| p[0] < p[1])
            && self.remaining.iter().all(|g| self.inventory.contains(g))
            && (!self.baseline || self.remaining == self.inventory)
    }
    fn split(&self) -> usize {
        if self.baseline {
            self.remaining.len()
        } else {
            self.remaining.len().div_ceil(2)
        }
    }
    pub(super) fn filter(&self, enabled: &mut Vec<String>) {
        let groups = &self.remaining[..self.split()];
        enabled.retain(|id| !groups.iter().any(|g| g.contains(&id.to_lowercase())));
    }
    fn answer(&mut self, persists: bool) -> Outcome {
        let split = self.split();
        if self.baseline || self.remaining.len() == 1 {
            if persists {
                return Outcome::Uncertain;
            }
            if self.remaining.len() == 1 {
                return Outcome::Found(self.remaining[0].clone());
            }
            self.baseline = false;
        } else if persists {
            self.remaining.drain(..split);
        } else {
            self.remaining.truncate(split);
        }
        Outcome::Repeat
    }
    fn store(&self, path: &Path) -> Result<()> {
        let mut temp = tempfile::NamedTempFile::new_in(path.parent().context("profile")?)?;
        serde_json::to_writer(&mut temp, self)?;
        temp.as_file().sync_all()?;
        temp.persist(path)?;
        Ok(())
    }
}
enum Outcome {
    Repeat,
    Uncertain,
    Found(Group),
}

impl DotDir {
    fn trial_path(&self) -> PathBuf {
        self.settings_path.with_extension("bisect.json")
    }
    fn fresh_trial(&self) -> Trial {
        let original = self.workspace.snapshot().settings.vscode.enabled;
        let candidates = groups(
            self.vscode_extensions
                .iter()
                .map(|e| (e.id.clone(), e.dependencies.clone())),
            &original,
        );
        Trial::new(
            self.pane_location(self.active)
                .local()
                .unwrap_or(Path::new(""))
                .to_owned(),
            original,
            candidates,
        )
    }
    pub(super) fn guard_trial(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = &self.bisect
            && self.pane_location(self.active).local() != Some(&t.root)
        {
            self.restore_trial(cx);
            self.status = crate::tr!("bisect-paused");
        }
    }
    pub(super) fn trial_matches(&self) -> bool {
        self.bisect
            .as_ref()
            .is_some_and(|t| t.valid(&self.fresh_trial()))
    }
    pub(super) fn restore_trial(&mut self, cx: &mut Context<Self>) {
        if self.bisect.take().is_some() {
            self.settings.vscode.enabled = self.workspace.snapshot().settings.vscode.enabled;
            self.load_extensions(cx);
        }
    }
    fn run_trial(&mut self, t: Trial, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            t.valid(&self.fresh_trial()),
            "{}",
            tr_static!("bisect-changed")
        );
        t.store(&self.trial_path())?;
        self.settings.vscode.enabled = t.original.clone();
        t.filter(&mut self.settings.vscode.enabled);
        self.bisect = Some(t);
        self.load_extensions(cx);
        self.status = crate::tr!("bisect-test");
        cx.notify();
        Ok(())
    }
    pub(super) fn bisect_command(&mut self, reset: bool, w: &mut Window, cx: &mut Context<Self>) {
        let path = self.trial_path();
        if reset {
            self.restore_trial(cx);
            if let Err(e) = std::fs::remove_file(path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return self.error(e, cx);
            }
            self.status = crate::tr!("bisect-restored");
            return;
        }
        let fresh = self.fresh_trial();
        let active = self.bisect.clone();
        let resume = active.is_none() && path.exists();
        let trial = if let Some(t) = active.clone() {
            t
        } else if resume {
            let Ok(t) = std::fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .ok_or(())
            else {
                return self.error(tr_static!("bisect-changed"), cx);
            };
            t
        } else {
            fresh.clone()
        };
        if active.is_some() && self.vscode_extensions.is_empty() {
            return self.error(tr_static!("bisect-wait"), cx);
        }
        if fresh.inventory.is_empty() || fresh.root.as_os_str().is_empty() {
            return self.error(tr_static!("bisect-empty"), cx);
        }
        if !trial.valid(&fresh) {
            self.restore_trial(cx);
            return self.error(tr_static!("bisect-changed"), cx);
        }
        let mut buttons = vec![PromptButton::cancel(crate::tr!(
            "dialogs-render-modal-cancel"
        ))];
        let detail = if active.is_some() {
            buttons.push(PromptButton::new(crate::tr!("bisect-persists")));
            buttons.push(PromptButton::new(crate::tr!("bisect-gone")));
            crate::tr!("bisect-question", count = trial.remaining.len())
        } else {
            buttons.push(PromptButton::new(if resume {
                crate::tr!("bisect-resume")
            } else {
                crate::tr!("bisect-start")
            }));
            crate::tr!("bisect-explain", count = trial.remaining.len())
        };
        let answer = w.prompt(
            PromptLevel::Info,
            tr_static!("bisect"),
            Some(&detail),
            &buttons,
            cx,
        );
        cx.spawn_in(w, async move |this, cx| {
            let result = answer.await.unwrap_or(0);
            let _ = this.update_in(cx, |app, w, cx| {
                if app.bisect != active {
                    return;
                }
                if result == 0 {
                    return app.bisect_command(true, w, cx);
                }
                let mut trial = trial;
                if active.is_some() {
                    match trial.answer(result == 1) {
                        Outcome::Repeat => {}
                        outcome => {
                            app.bisect_command(true, w, cx);
                            if let Outcome::Found(group) = outcome {
                                app.show_suspect(group, w, cx);
                            } else {
                                app.error(tr_static!("bisect-uncertain"), cx)
                            }
                            return;
                        }
                    }
                }
                if let Err(e) = app.run_trial(trial, cx) {
                    app.restore_trial(cx);
                    app.error(e, cx)
                }
            });
        })
        .detach();
    }
    fn show_suspect(&mut self, group: Group, w: &mut Window, cx: &mut Context<Self>) {
        let mut buttons = vec![PromptButton::cancel(crate::tr!("bisect-keep"))];
        if group.len() == 1 {
            buttons.push(PromptButton::new(crate::tr!("bisect-disable")));
        }
        let names = group.iter().cloned().collect::<Vec<_>>().join(", ");
        let answer = w.prompt(
            PromptLevel::Info,
            tr_static!("bisect-result"),
            Some(&crate::tr!("bisect-suspect", names = names)),
            &buttons,
            cx,
        );
        cx.spawn_in(w, async move |this, cx| {
            if matches!(answer.await, Ok(1)) && group.len() == 1 {
                let _ = this.update(cx, |app, cx| {
                    if let Err(e) = app.update_shared_settings(
                        |s| {
                            s.vscode
                                .enabled
                                .retain(|id| !group.contains(&id.to_lowercase()))
                        },
                        cx,
                    ) {
                        app.error(e, cx)
                    }
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Group, Outcome, Trial, groups};
    use std::{fs, path::PathBuf};

    #[test]
    fn trials_restore_and_checkpoint_without_enabling_dependencies() {
        let enabled = ["a", "b", "c", "dotdirfm.vscode-adapter"]
            .map(str::to_owned)
            .to_vec();
        let sets = groups(
            vec![
                ("a".into(), vec!["b".into(), "off".into()]),
                ("c".into(), vec!["b".into()]),
                ("off".into(), vec![]),
                ("dotdirfm.vscode-adapter".into(), vec![]),
            ],
            &enabled,
        );
        assert_eq!(
            sets,
            vec![Group::from(["a".into(), "b".into(), "c".into()])]
        );
        let trial = Trial::new(PathBuf::from("/workspace"), enabled.clone(), sets);
        let mut effective = enabled.clone();
        trial.filter(&mut effective);
        assert_eq!(effective, ["dotdirfm.vscode-adapter"]);
        let profile = tempfile::tempdir().unwrap();
        let path = profile.path().join("bisect.json");
        trial.store(&path).unwrap();
        let mut restored: Trial = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert!(restored.valid(&trial));
        assert_eq!(restored.original, enabled);
        assert!(matches!(restored.answer(true), Outcome::Uncertain));
        restored.root.push("other");
        assert!(!restored.valid(&trial));
        assert!(trial.store(&profile.path().join("missing/trial")).is_err());
        assert!(groups(vec![], &enabled).is_empty());
    }
    #[test]
    fn one_culprit_needs_at_most_log_plus_two_reloads() {
        for n in [1usize, 2, 7, 32, 65] {
            let ids: Vec<String> = (0..n).map(|i| i.to_string()).collect();
            let sets = groups(ids.iter().cloned().map(|id| (id, vec![])), &ids);
            for culprit in &ids {
                let mut trial = Trial::new("/workspace".into(), ids.clone(), sets.clone());
                let mut rounds = 0;
                loop {
                    rounds += 1;
                    assert!(rounds <= n.next_power_of_two().ilog2() + 2);
                    let mut effective = trial.original.clone();
                    trial.filter(&mut effective);
                    let mut next: Trial =
                        serde_json::from_slice(&serde_json::to_vec(&trial).unwrap()).unwrap();
                    match next.answer(effective.contains(culprit)) {
                        Outcome::Found(g) => {
                            assert!(g.contains(culprit));
                            break;
                        }
                        Outcome::Repeat => trial = next,
                        Outcome::Uncertain => panic!(),
                    }
                }
            }
        }
    }
}
