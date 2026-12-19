use super::*;

impl DotDir {
    pub(super) fn ssh_forward(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(tunnel) = &self.ssh_forward {
            let title = crate::tr!(
                "ssh-forward-owner",
                name = tunnel.profile.name.clone(),
                host = tunnel.profile.field("host").to_owned()
            );
            let route = format!(
                "127.0.0.1:{} → 127.0.0.1:{}",
                tunnel.ports.local, tunnel.ports.remote
            );
            let info = if tunnel.failed() {
                format!("{route}\n{}", tr_static!("ssh-forward-failed"))
            } else {
                route
            };
            let answer = w.prompt(
                PromptLevel::Info,
                &title,
                Some(&info),
                &[
                    PromptButton::cancel(crate::tr!("dialogs-render-modal-cancel")),
                    PromptButton::new(crate::tr!("ssh-forward-stop")),
                    PromptButton::new(crate::tr!("ssh-forward-retry")),
                ],
                cx,
            );
            cx.spawn_in(w, async move |this, cx| {
                let Ok(choice @ (1 | 2)) = answer.await else {
                    return;
                };
                let _ = this.update_in(cx, |app, _, cx| {
                    let Some(tunnel) = app.ssh_forward.take() else {
                        return;
                    };
                    let profile = tunnel.profile.clone();
                    let ports = tunnel.ports;
                    drop(tunnel);
                    if choice == 2 {
                        if !app.settings.remote_connections.contains(&profile) {
                            return app.error(tr_static!("ssh-select"), cx);
                        }
                        match dotdir_remote::forward::Forward::start(profile, ports) {
                            Ok(next) => app.ssh_forward = Some(next),
                            Err(e) => app.report_error(tr_static!("ssh-forward"), &e, cx),
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        let Location::Provider(path) = self.pane_location(self.active) else {
            return self.error(tr_static!("ssh-select"), cx);
        };
        let Some(profile) = self
            .settings
            .remote_connections
            .iter()
            .find(|p| {
                path.scheme() == "sftp"
                    && p.protocol == "sftp"
                    && path.mount_root().is_some_and(|m| m.name() == Some(&p.name))
            })
            .cloned()
        else {
            return self.error(tr_static!("ssh-select"), cx);
        };
        let title = crate::tr!(
            "ssh-forward-owner",
            name = profile.name.clone(),
            host = profile.field("host").to_owned()
        );
        self.prompt(
            PromptKind::SshForward(profile),
            &title,
            crate::tr!("ssh-forward-info"),
            "8080:3000".into(),
            w,
            cx,
        );
    }

    pub(super) fn ssh_terminal(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Location::Provider(path) = self.pane_location(self.active) else {
            return self.error(tr_static!("ssh-select"), cx);
        };
        let Some(mount) = path.mount_root() else {
            return self.error(tr_static!("ssh-select"), cx);
        };
        let Some(profile) = self.settings.remote_connections.iter().find(|p| {
            p.protocol == "sftp" && path.scheme() == "sftp" && mount.name() == Some(&p.name)
        }) else {
            return self.error(tr_static!("ssh-select"), cx);
        };
        let args = match dotdir_remote::ssh::arguments(profile, path.relative_to(&mount)) {
            Ok(args) => args,
            Err(e) => return self.error(e, cx),
        };
        let host = profile.field("host").to_owned();
        let title = crate::tr!("ssh-terminal-confirm", host = host.clone());
        let answer = w.prompt(
            PromptLevel::Info,
            &title,
            Some(&path.to_string()),
            &[
                PromptButton::cancel(crate::tr!("dialogs-render-modal-cancel")),
                PromptButton::new(crate::tr!("ssh-terminal")),
            ],
            cx,
        );
        cx.spawn_in(w,async move|this,cx|{
            if !matches!(answer.await,Ok(1)){return}
            let _=this.update_in(cx,|app,w,cx|{
                let options=json!({"shell":dotdir_remote::ssh::executable(),"args":args,"name":format!("SSH · {host}")});
                let cwd=dirs::home_dir().unwrap_or_else(std::env::temp_dir);
                // Do not inherit environment overrides or shell hooks from extensions.
                match Terminal::launch_restored(app.id(),&cwd,&options,&[],None,false,false,None){
                    Ok(t)=>{app.terminals.insert(t,true);app.focus_running_terminal(w,cx);}
                    Err(e)=>app.report_error(tr_static!("ssh-terminal"),&e,cx),
                }
            });
        }).detach();
    }

    pub(crate) fn clear_terminal(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = self.terminals.active_mut() {
            t.clear_screen();
            if let Err(e) = self.save_shells(cx) {
                self.report_error(
                    tr_static!(
                        "terminal-commands-clear-terminal-could-not-clear-saved-terminal-output"
                    ),
                    &e,
                    cx,
                );
            }
            cx.notify();
        }
    }

    pub(crate) fn remove_terminal(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.terminals.close(index) {
            return;
        }
        if self.terminals.is_empty() && self.terminal_visible {
            self.terminal_visible = false;
            self.panels_visible = true;
            if self.terminal_focus.is_focused(window) {
                self.focus_pane(self.active, window, cx);
            }
            self.persist(cx);
        }
        self.sync_command_owner(window, cx);
        if let Err(e) = self.save_shells(cx) {
            self.report_error(
                tr_static!("terminal-commands-remove-terminal-could-not-update-saved-terminals"),
                &e,
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn ensure_terminal(&mut self, cx: &mut Context<Self>) -> bool {
        !self.terminals.is_empty() || self.new_terminal(cx)
    }
    pub(crate) fn new_terminal(&mut self, cx: &mut Context<Self>) -> bool {
        self.new_terminal_with(None, cx)
    }
    pub(super) fn new_terminal_with(
        &mut self,
        shell: Option<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let id = self.id();
        let options = shell
            .as_ref()
            .map(|path| json!({"shell":path}))
            .unwrap_or_default();
        match self.spawn_shell(id, &self.cwd(self.active), &options) {
            Ok(mut t) => {
                t.picked_shell = shell;
                self.terminals.insert(t, true);
                true
            }
            Err(e) => {
                self.error(e, cx);
                false
            }
        }
    }
    pub(super) fn sync_shell_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.terminal_visible
            || self.has_dialog()
            || !self.terminal_focus.is_focused(window)
            || self.shell_busy()
        {
            return;
        }
        let Some(t) = self.terminals.active_mut() else {
            return;
        };
        let Some(cwd) = t.prompt_directory() else {
            return;
        };
        // Only follow an explicitly submitted command in the original local panel.
        // Never use a reported path to grant trust or send another command.
        if let Some(origin) = t.submitted_from.take()
            && cwd != origin
            && cwd.is_absolute()
            && self.directory(self.active).is_some()
            && self.pane_location(self.active).local() == Some(origin.as_path())
            && cwd.is_dir()
            && cwd.canonicalize().ok() != origin.canonicalize().ok()
        {
            self.navigate_with_focus(self.active, Location::Local(cwd), false, window, cx);
        }
        self.command_line
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    pub(crate) fn shell_busy(&self) -> bool {
        self.terminals
            .active()
            .is_some_and(Terminal::command_running)
    }
    // An idle integrated shell transfers keyboard focus from its output to the prompt.
    pub(crate) fn terminal_has_focus(&self, window: &Window, cx: &App) -> bool {
        self.terminal_focus.is_focused(window)
            || self
                .command_line
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
    }

    pub(super) fn focus_terminal_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.terminals.active_mut()
            && t.prompt_directory().is_some()
            && !t.command_running()
        {
            t.scroll_to_bottom();
            self.command_line.update(cx, |s, cx| s.focus(window, cx));
        } else {
            self.terminal_focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn focus_running_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.terminal_visible = true;
        self.terminal_focus.focus(window, cx);
        cx.notify();
    }
    pub fn execute_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let command = self.command_line.read(cx).value().to_string();
        if command.trim().is_empty() {
            return;
        }
        match self.dispatch_line(command.trim_start(), window, cx) {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) => {
                self.error(e, cx);
                return;
            }
        }
        if self.shell_busy() {
            if matches!(self.pane_location(self.active), Location::Provider(_)) {
                self.error(
                    tr_static!(
                        "terminal-commands-execute-shell-shell-commands-require-a-local-folder"
                    ),
                    cx,
                );
                return;
            }
            let t = &self.terminals[self.terminals.selected()];
            let id = t.id;
            let cwd = self.cwd(self.active);
            let can_wait = t.can_wait();
            let mut choices = vec![
                gpui_kit::PromptButton::new(crate::tr!("busy-new")),
                gpui_kit::PromptButton::cancel(crate::tr!("busy-cancel")),
            ];
            if can_wait {
                choices.push(gpui_kit::PromptButton::new(crate::tr!("busy-wait")));
            }
            let detail = if can_wait {
                tr_static!("terminal-commands-execute-shell-start-another-session-now-or-wait")
            } else {
                tr_static!(
                    "terminal-commands-execute-shell-this-session-cannot-queue-another-command"
                )
            };
            let answer = window.prompt(
                PromptLevel::Info,
                tr_static!("terminal-commands-execute-shell-terminal-is-busy"),
                Some(detail),
                &choices,
                cx,
            );
            cx.spawn_in(window, async move |this, cx| {
                let Ok(choice @ (0 | 2)) = answer.await else {
                    return;
                };
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.terminals.active().map(|t| t.id) != Some(id)
                        || this.command_line.read(cx).value().as_str() != command.as_str()
                        || this.cwd(this.active) != cwd
                    {
                        return;
                    }
                    if choice == 0 {
                        let shell = this.terminals[this.terminals.selected()]
                            .picked_shell
                            .clone();
                        if !this.new_terminal_with(shell, cx) {
                            return;
                        }
                        this.run_shell_line(&command, window, cx);
                    } else {
                        if let Err(e) = this.terminals.queue(id, cwd, command) {
                            this.error(e, cx);
                            return;
                        }
                        this.terminal_visible = true;
                        this.persist(cx);
                        this.terminal_focus.focus(window, cx);
                        this.command_line
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        cx.notify();
                    }
                });
            })
            .detach();
            return;
        }
        let integrated = self
            .terminals
            .active()
            .and_then(Terminal::prompt_directory)
            .is_some();
        if !integrated && !command.contains('\n') && (command == "cd" || command.starts_with("cd "))
        {
            let path = if command == "cd" {
                "~"
            } else {
                command[3..].trim()
            };
            match self.resolve_directory(path, false) {
                Ok(path) => self.navigate(self.active, path, window, cx),
                Err(error) => {
                    self.error(error, cx);
                    return;
                }
            }
        } else {
            return self.run_shell_line(&command, window, cx);
        }
        self.command_line
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    pub(super) fn submit_shell_line(
        &mut self,
        index: usize,
        cwd: &Path,
        command: &str,
        window: &mut Window,
    ) -> anyhow::Result<()> {
        let (cols, rows) = self.terminal_grid_size(window);
        let t = &mut self.terminals[index];
        t.resize(cols, rows);
        t.submit_in(
            cwd,
            command,
            &self.settings.vscode.configuration,
            &self.config_catalog.prompts,
            self.native_git.displayed_repository(cwd),
        )
    }

    fn run_shell_line(&mut self, command: &str, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.pane_location(self.active), Location::Provider(_)) {
            self.error(
                tr_static!(
                    "terminal-commands-run-shell-line-shell-commands-require-a-local-folder"
                ),
                cx,
            );
            return;
        }
        if !self.ensure_terminal(cx) {
            return;
        }
        self.terminal_visible = true;
        self.persist(cx);
        if let Err(error) = self.submit_shell_line(
            self.terminals.selected(),
            &self.cwd(self.active),
            command,
            window,
        ) {
            self.error(error, cx);
            return;
        }
        self.terminal_focus.focus(window, cx);
        self.command_line
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }
    pub fn terminal_key(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke.key;
        let m = event.keystroke.modifiers;
        if m.platform && key == "v" {
            if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text())
                && let Some(t) = self.terminals.active_mut()
            {
                let _ = t.paste(&text);
            }
            cx.stop_propagation();
            return;
        }
        if m.platform {
            return;
        }
        if self.send_terminal_key(&event.keystroke, cx) {
            cx.stop_propagation();
        }
    }
    pub(super) fn send_terminal_key(
        &mut self,
        stroke: &gpui_kit::Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(t) = self.terminals.active_mut() else {
            return false;
        };
        let Some(text) = t.key_sequence(stroke) else {
            return false;
        };
        self.terminal_cursor_since = Instant::now();
        self.terminal_cursor_hidden = false;
        if let Err(e) = t.write(text.as_bytes()) {
            self.error(e, cx);
        }
        true
    }
    pub fn pane_key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        if let Some(text) = &event.keystroke.key_char {
            if text.chars().any(char::is_control) || text == " " {
                return;
            }
            if self.last_typeahead.elapsed() > Duration::from_millis(900) {
                self.typeahead.clear();
            }
            self.last_typeahead = Instant::now();
            self.typeahead.push_str(text);
            let query = self.typeahead.to_lowercase();
            if let Some(list) = self.listing_mut(self.active) {
                list.find_prefix(&query);
                cx.notify();
                return;
            }
            if let Some(d) = self.directory_mut(self.active)
                && let Some(index) = d
                    .entries
                    .iter()
                    .position(|e| e.name.to_lowercase().starts_with(&query))
            {
                d.cursor = index;
            }
            self.update_column_preview(self.active);
            self.reveal_column(self.active, true);
            cx.notify();
        }
    }
}
