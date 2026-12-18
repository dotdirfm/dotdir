use super::*;
use crate::updates::{self as u, Decision, Event, Job};
use gpui_kit::prelude::FluentBuilder;

impl DotDir {
    pub(crate) fn change_updates(
        &mut self,
        f: impl FnOnce(&mut u::Preferences),
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = self.update_shared_settings(|s| f(&mut s.vscode.updates), cx) {
            self.error(e, cx);
            return;
        }
        let prefs = &self.settings.vscode.updates;
        let shared = self.workspace.updates();
        let mut s = shared.borrow_mut();
        let keep = |p: &u::Prepared| p.job.manual || prefs.auto(&p.job.entry.id(), false);
        let current = s.prompts.front().map(u::Prepared::identity);
        s.prompts.retain(keep);
        s.ready.take_if(|p| !keep(p));
        if current != s.prompts.front().map(u::Prepared::identity) {
            s.remember = false;
        }
        s.revision += 1;
        cx.notify();
    }
    pub(crate) fn check_updates(&mut self, all: bool, cx: &mut Context<Self>) {
        if let Err(e) = crate::policy::current().policy.distribution.extensions() {
            self.error(e, cx);
            return;
        }
        let shared = self.workspace.updates();
        let mut state = shared.borrow_mut();
        state.revision += 1;
        state.all |= all;
        if state.checking {
            return;
        }
        state.checking = true;
        state.status = tr_static!("update-ui-check-updates-checking-registries").into();
        let dir = self.extensions_directory();
        let prefs = self.settings.vscode.updates.clone();
        let tx = state.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Event::Checked(u::check(&dir, &prefs)));
            if let Ok(index) = crate::recommendations::fetch() {
                let _ = tx.send(Event::Recommendations(index));
            }
        });
        cx.notify();
    }
    pub(crate) fn request_update(&mut self, entry: open_vsx::Entry, cx: &mut Context<Self>) {
        if let Err(e) = crate::policy::current().policy.distribution.extensions() {
            self.error(e, cx);
            return;
        }
        let shared = self.workspace.updates();
        let mut s = shared.borrow_mut();
        s.revision += 1;
        s.versions = None;
        s.enqueue(Job {
            entry,
            manual: true,
            allow: false,
            apply_now: false,
        });
        cx.notify();
    }
    fn hosts_busy(&self) -> bool {
        self.market.operations.busy() || self.vscode_host.pending.is_some()
    }
    pub(super) fn poll_updates(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let shared = self.workspace.updates();
        let mut s = shared.borrow_mut();
        if crate::policy::current()
            .policy
            .distribution
            .extensions()
            .is_err()
        {
            if s.status != "Extension updates disabled by organization policy" {
                let revision = s.revision + 1;
                *s = u::State::new(Default::default());
                s.revision = revision;
                s.status = tr_static!(
                    "update-ui-poll-updates-extension-updates-disabled-by-organization-policy"
                )
                .into();
                cx.notify();
            }
            return;
        }
        if self.market.update_revision != s.revision {
            self.market.update_revision = s.revision;
            drop(s);
            if self.market_open() {
                self.sync_market_selection(cx);
            }
            cx.notify();
            return;
        }
        if !s.poll_due(Instant::now()) {
            return;
        }
        let dir = self.extensions_directory();
        let prefs = self.settings.vscode.updates.clone();
        if std::mem::take(&mut s.resume) && prefs.check && !s.cache.due(&prefs, u::now()) {
            // Profiles upgraded between scheduled checks have no index yet.
            if !s.cache.recommendations.current() && !s.checking {
                let tx = s.tx.clone();
                std::thread::spawn(move || {
                    if let Ok(index) = crate::recommendations::fetch() {
                        let _ = tx.send(Event::Recommendations(index));
                    }
                });
            }
            for entry in s.cache.available.values().cloned().collect::<Vec<_>>() {
                let id = entry.id();
                if prefs.auto(&id, false) && s.cache.deferred.get(&id) != Some(&entry.version) {
                    s.enqueue(Job {
                        entry,
                        manual: false,
                        allow: false,
                        apply_now: false,
                    });
                }
            }
        }
        if s.cache.due(&prefs, u::now()) && !s.checking && s.busy.is_none() && s.queue.is_empty() {
            drop(s);
            self.check_updates(false, cx);
            return;
        }
        if let Ok(event) = s.rx.try_recv() {
            s.next = Instant::now();
            s.revision += 1;
            match event {
                Event::Recommendations(index) => {
                    s.cache.recommendations = index;
                    if let Err(e) = self.workspace.save_updates(&s.cache) {
                        self.error(e, cx);
                    }
                }
                Event::Checked(results) => {
                    s.checking = false;
                    s.cache.deferred.clear();
                    let all = std::mem::take(&mut s.all);
                    let mut errors = vec![];
                    let old = std::mem::take(&mut s.cache.available);
                    for (id, r) in results {
                        match r {
                            Ok(Some(entry)) => {
                                if all || prefs.auto(&id, false) {
                                    s.enqueue(Job {
                                        entry: entry.clone(),
                                        manual: all,
                                        allow: false,
                                        apply_now: false,
                                    });
                                }
                                s.cache.available.insert(id, entry);
                            }
                            Ok(None) => {}
                            Err(e) => {
                                if let Some(entry) = old.get(&id) {
                                    s.cache.available.insert(id.clone(), entry.clone());
                                }
                                errors.push(format!("{id}: {e:#}"));
                            }
                        }
                    }
                    let cache = &mut s.cache;
                    cache
                        .needs_node
                        .retain(|id, v| cache.available.get(id).is_some_and(|e| e.version == *v));
                    s.cache.checked = u::now();
                    s.status = crate::tr!(
                        "update-ui-poll-updates-updates-available",
                        count = s.cache.available.len()
                    );
                    if !errors.is_empty() {
                        s.status.push_str(&crate::tr!(
                            "update-ui-poll-updates-checks-failed",
                            count = errors.len(),
                            error = (errors[0]).to_string()
                        ));
                    }
                    if let Err(e) = self.workspace.save_updates(&s.cache) {
                        s.status = e.to_string()
                    }
                }
                Event::Versions(id, result) => match result {
                    Ok(v) => {
                        s.status = String::new();
                        s.versions = Some((id, v))
                    }
                    Err(e) => s.status = format!("{e:#}"),
                },
                Event::Prepared(result) => {
                    let id = s.busy.take().unwrap_or_default();
                    match result {
                        Err(e) => {
                            s.status = crate::tr!(
                                "update-ui-poll-updates-kept",
                                id = id.to_string(),
                                e = format!("{e:#}")
                            );
                            self.report_extension_error(s.status.clone());
                        }
                        Ok(p) if !p.job.manual && !prefs.auto(&id, false) => {
                            s.status = crate::tr!(
                                "update-ui-poll-updates-kept-automatic-updates-are-off",
                                id = id.to_string()
                            )
                        }
                        Ok(p) if p.ranges.is_some() => {
                            s.cache
                                .needs_node
                                .insert(id.clone(), p.job.entry.version.clone());
                            if let Err(e) = self.workspace.save_updates(&s.cache) {
                                self.report_extension_error(e.to_string());
                            }
                            if !p.job.manual && prefs.policy(&id).runtime == Decision::Keep {
                                s.status = crate::tr!(
                                    "update-ui-poll-updates-kept-a-different-node-js-version",
                                    id = id.to_string()
                                )
                            } else {
                                s.prompts.push_back(*p);
                                s.status = crate::tr!(
                                    "update-ui-poll-updates-requires-node-js-approval",
                                    id = id.to_string()
                                );
                            }
                        }
                        Ok(p) => s.ready = Some(*p),
                    }
                }
            }
            drop(s);
            if self.market_open() {
                self.sync_market_selection(cx);
            }
            cx.notify();
            return;
        }
        if let Some(job) = s.begin_next() {
            let id = job.entry.id();
            s.status = crate::tr!(
                "update-ui-poll-updates-preparing",
                id = id.to_string(),
                version = job.entry.version.to_string()
            );
            let tx = s.tx.clone();
            let settings = self.settings.vscode.clone();
            let previous = s
                .staged
                .remove(&id)
                .filter(|p| p.job.entry.version == job.entry.version);
            std::thread::spawn(move || {
                let _ = tx.send(Event::Prepared(
                    u::prepare(&dir, &settings, job, previous).map(Box::new),
                ));
            });
            cx.notify();
            return;
        }
        let Some(ready) = s.ready.as_ref() else {
            return;
        };
        let others = self.workspace.other_windows(self.window_id);
        let busy = self.hosts_busy()
            || others
                .iter()
                .filter_map(|w| w.upgrade())
                .any(|w| w.read(cx).hosts_busy());
        if busy {
            return;
        }
        if !ready.job.apply_now
            && (self.language_servers.has_language_documents()
                || others
                    .iter()
                    .filter_map(|w| w.upgrade())
                    .any(|w| w.read(cx).language_servers.has_language_documents()))
        {
            let msg =
                tr_static!("update-ui-poll-updates-update-ready-waiting-for-language-documents");
            if s.status != msg {
                s.status = msg.into();
                s.revision += 1;
                cx.notify();
            }
            return;
        }
        let p = s.ready.take().unwrap();
        s.next = Instant::now();
        let id = p.job.entry.id();
        let version = p.job.entry.version.clone();
        let installed = open_vsx::installed(&dir);
        if !installed.get(&id).is_some_and(|old| {
            old.entry.version == p.from && (p.job.manual || prefs.auto(&id, old.local_vsix))
        }) {
            return;
        }
        if p.snapshot != u::snapshot(&installed)
            || p.enabled != self.settings.vscode.enabled
            || p.preferred != self.settings.vscode.node
        {
            s.enqueue(p.job.clone());
            s.staged.insert(id, p);
            return;
        }
        let pin = crate::extension_adapter::version_key(&version)
            < crate::extension_adapter::version_key(&p.from);
        let old = p.old.canonicalize().unwrap_or(p.old.clone());
        drop(s);
        let result = u::publish(&dir, p, |root| {
            let icons = self
                .settings
                .icon_theme
                .as_ref()
                .filter(|path| path.starts_with(&old))
                .map(|_| IconTheme::load(root, self.settings.icon_theme_id.as_deref()))
                .transpose()?;
            let color = self
                .settings
                .color_theme
                .as_ref()
                .filter(|c| c.path.starts_with(&old))
                .map(|c| {
                    let source =
                        ThemeSource::discover(root, self.settings.vscode.locale.as_deref())?
                            .into_iter()
                            .find(|s| s.label == c.label)
                            .context("Selected color theme is missing from the update")?;
                    ImportedTheme::load(source)
                })
                .transpose()?;
            self.workspace
                .apply_extension_settings(&id, pin, icons, color, cx)?;
            Ok(())
        });
        match result {
            Ok(()) => {
                {
                    let mut s = shared.borrow_mut();
                    s.revision += 1;
                    s.cache.available.remove(&id);
                    s.cache.needs_node.remove(&id);
                    s.cache.deferred.remove(&id);
                    s.status = crate::tr!(
                        "update-ui-poll-updates-installed",
                        id = id.to_string(),
                        version = version.to_string()
                    );
                    if let Err(e) = self.workspace.save_updates(&s.cache) {
                        s.status = e.to_string()
                    }
                }
                self.reload_shared_extensions(cx);
                self.market.selected = None;
                if self.market_open() {
                    self.sync_market_selection(cx);
                }
            }
            Err(e) => {
                let mut s = shared.borrow_mut();
                s.revision += 1;
                s.status = crate::tr!(
                    "update-ui-poll-updates-could-not-update",
                    id = id.to_string(),
                    e = format!("{e:#}")
                );
            }
        }
        cx.notify();
    }
    fn answer_runtime_update(
        &mut self,
        expected: &(String, String),
        choice: Option<Decision>,
        disable: bool,
        cx: &mut Context<Self>,
    ) {
        let shared = self.workspace.updates();
        let mut s = shared.borrow_mut();
        if !s.prompts.front().is_some_and(|p| p.identity() == *expected) {
            return;
        }
        let Some(mut p) = s.prompts.pop_front() else {
            return;
        };
        let id = p.job.entry.id();
        let remember = std::mem::take(&mut s.remember);
        s.status = crate::tr!(
            "update-ui-answer-runtime-update-kept",
            id = id.to_string(),
            version = p.from.to_string()
        );
        if choice == Some(Decision::Allow) {
            p.job.allow = true;
            p.job.apply_now = false;
            s.enqueue(p.job.clone());
            s.staged.insert(id.clone(), p);
        } else {
            s.cache
                .deferred
                .insert(id.clone(), p.job.entry.version.clone());
            if let Err(e) = self.workspace.save_updates(&s.cache) {
                s.status = e.to_string();
            }
        }
        s.revision += 1;
        drop(s);
        if remember && let Some(choice) = choice {
            self.change_updates(
                |prefs| prefs.extensions.entry(id.clone()).or_default().runtime = choice,
                cx,
            );
        }
        if disable && self.settings.vscode.enabled(&id) {
            self.toggle_vscode_extension(&id, cx);
        }
        cx.notify();
    }
    pub(crate) fn update_prompt(&self, cx: &Context<Self>) -> Option<Div> {
        let shared = self.workspace.updates();
        let s = shared.borrow();
        let p = s.prompts.front()?;
        let palette = self.palette;
        let range = p.ranges.as_ref()?.join(", ");
        let key = p.identity();
        let answer = |choice, disable| {
            let key = key.clone();
            move |a: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                a.answer_runtime_update(&key, choice, disable, cx)
            }
        };
        let heading = div()
            .flex()
            .items_center()
            .justify_between()
            .child(tr_static!(
                "update-ui-update-prompt-a-node-js-download-is-needed"
            ))
            .child(self.button("later-update", "×", answer(None, false), cx));
        let requirement = if range.is_empty() {
            String::new()
        } else {
            crate::tr!(
                "update-ui-update-prompt-matching",
                range = range.to_string()
            )
        };
        let message = crate::tr!(
            "update-ui-update-prompt-updating-from-to-requires-node-js-22-15",
            name = key.0.to_string(),
            old = p.from.to_string(),
            new = key.1.to_string(),
            requirement = requirement.to_string()
        );
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(self.primary_button(
                "allow-update",
                tr_static!("update-ui-update-prompt-download-and-update"),
                answer(Some(Decision::Allow), false),
                cx,
            ))
            .child(self.button(
                "keep-update",
                tr_static!("update-ui-update-prompt-keep-current-version"),
                answer(Some(Decision::Keep), false),
                cx,
            ))
            .when(self.settings.vscode.enabled(&key.0), |d| {
                d.child(self.button(
                    "disable-update",
                    tr_static!("update-ui-update-prompt-disable-extension"),
                    answer(Some(Decision::Keep), true),
                    cx,
                ))
            });
        let remember = self.dialog_checkbox(
            "remember-runtime",
            tr_static!("update-ui-update-prompt-remember-my-choice-for-this-extension"),
            s.remember,
            move |a, v, _, cx| {
                let shared = a.workspace.updates();
                let mut s = shared.borrow_mut();
                if s.prompts.front().is_some_and(|p| p.identity() == key) {
                    s.remember = v;
                    s.revision += 1;
                    cx.notify();
                }
            },
            cx,
        );
        Some(
            div()
                .absolute()
                .bottom(px(60.))
                .right(px(16.))
                .w(px(420.))
                .max_w_full()
                .rounded_lg()
                .border_1()
                .border_color(palette.border)
                .bg(palette.input)
                .text_color(palette.fg)
                .p_4()
                .flex()
                .flex_col()
                .gap_2()
                .occlude()
                .child(heading)
                .child(message)
                .child(remember)
                .child(buttons),
        )
    }
    pub(crate) fn update_settings_controls(&self, cx: &Context<Self>) -> Div {
        let p = &self.settings.vscode.updates;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(tr_static!(
                "update-ui-update-settings-controls-extension-updates"
            ))
            .child(self.dialog_checkbox(
                "check-updates",
                tr_static!("update-ui-update-settings-controls-check-for-extension-updates"),
                p.check,
                |a, v, _, cx| a.change_updates(|p| p.check = v, cx),
                cx,
            ))
            .child(self.dialog_checkbox(
                "auto-updates",
                tr_static!("update-ui-update-settings-controls-automatically-install-updates"),
                p.automatic,
                |a, v, _, cx| a.change_updates(|p| p.automatic = v, cx),
                cx,
            ))
            .child(crate::tr!(
                "update-ui-update-settings-controls-check-interval-in-hours",
                hours = (p.interval_hours.max(1)).to_string()
            ))
            .child(
                div()
                    .flex()
                    .gap_1()
                    .flex_wrap()
                    .children([1, 6, 12, 24, 168].map(|h| {
                        self.button(
                            SharedString::from(format!("interval-{h}")),
                            format!("{h}"),
                            move |a, _, cx| a.change_updates(|p| p.interval_hours = h, cx),
                            cx,
                        )
                        .when(h == p.interval_hours, |d| {
                            d.border_color(self.palette.accent)
                        })
                    })),
            )
    }
}
