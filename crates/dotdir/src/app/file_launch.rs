use super::*;

#[derive(Clone, Copy)]
pub(crate) enum LaunchTarget {
    System {
        folder: bool,
    },
    Shell {
        source: bool,
        session: Option<u64>,
        busy: bool,
    },
}

impl LaunchTarget {
    pub(crate) fn button(self) -> &'static str {
        match self {
            Self::System { .. } => tr_static!("file-launch-button-open-anyway"),
            Self::Shell {
                busy: true,
                source: true,
                ..
            } => tr_static!("file-launch-button-source-in-new-terminal"),
            Self::Shell { busy: true, .. } => tr_static!("file-launch-button-run-in-new-terminal"),
            Self::Shell { source: true, .. } => tr_static!("file-launch-button-source"),
            Self::Shell { .. } => tr_static!("file-launch-button-run"),
        }
    }
}

impl DotDir {
    pub(super) fn selected_shell_file(&self) -> Option<&Path> {
        if let Some(dir) = self.directory(self.active) {
            let e = dir.focused()?;
            return (!e.parent && !e.directory)
                .then(|| e.path.local())
                .flatten();
        }
        let list = self.file_listing(self.active)?;
        if list.rows.get(list.cursor)?.folder {
            return None;
        }
        list.focused_original()?.local()
    }

    pub(super) fn request_shell_file(
        &mut self,
        path: PathBuf,
        source: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .terminals
            .active()
            .filter(|t| !t.closed.load(std::sync::atomic::Ordering::Relaxed));
        let session = current.filter(|t| t.accepts_command()).map(|t| t.id);
        let busy = current.is_some() && session.is_none();
        let target = LaunchTarget::Shell {
            source,
            session,
            busy,
        };
        let name = crate::archive::display_local_path(&path);
        let warning = crate::display_name::name_warning(&name);
        if source || busy || warning.is_some() || self.settings.confirm_run_programs {
            let shown = crate::display_name::display_name(&name);
            let mut description = match (source, session.is_some()) {
                (true, true) => crate::tr!("shell-source", name = shown.as_ref()),
                (true, false) => crate::tr!("shell-source-new", name = shown.as_ref()),
                (false, true) => crate::tr!("shell-run", name = shown.as_ref()),
                (false, false) => crate::tr!("shell-run-new", name = shown.as_ref()),
            };
            if busy {
                description.push('\n');
                description.push_str(tr_static!("shell-busy"));
            }
            if source {
                description.push('\n');
                description.push_str(tr_static!("shell-warning"));
            }
            if let Some(reason) = warning {
                description.push_str(&format!("\n{reason}."))
            }
            self.skip_run_confirmation = false;
            self.prompt(
                PromptKind::OpenExternal {
                    path,
                    target,
                    can_skip: !source && !busy && warning.is_none(),
                },
                if source {
                    tr_static!("file-launch-request-shell-file-source-script")
                } else {
                    tr_static!("file-launch-request-shell-file-run-program")
                },
                description,
                String::new(),
                w,
                cx,
            );
        } else if let Err(e) = self.launch_target(path, target, w, cx) {
            self.error(e, cx)
        }
    }

    pub(super) fn launch_target(
        &mut self,
        path: PathBuf,
        target: LaunchTarget,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let (source, session) = match target {
            LaunchTarget::System { folder } => {
                self.launch_system(path, folder, cx);
                return Ok(());
            }
            LaunchTarget::Shell {
                source, session, ..
            } => (source, session),
        };
        let cwd = path.parent().context("Missing parent folder")?.to_owned();
        if let Some(id) = session {
            let t = self
                .terminals
                .active_mut()
                .filter(|t| t.id == id && t.accepts_command())
                .context("The selected shell is no longer idle. Try again.")?;
            let command = t.file_command(&path, source)?;
            t.submit_in(
                &cwd,
                &command,
                &self.settings.vscode.configuration,
                &self.config_catalog.prompts,
                self.native_git.displayed_repository(&cwd),
            )?;
        } else {
            let id = self.id();
            let mut t = self.spawn_shell(id, &cwd, &serde_json::Value::Null)?;
            let (cols, rows) = self.terminal_grid_size(w);
            t.resize(cols, rows);
            let command = t.file_command(&path, source)?;
            t.submit_in(
                &cwd,
                &command,
                &self.settings.vscode.configuration,
                &self.config_catalog.prompts,
                self.native_git.displayed_repository(&cwd),
            )?;
            self.terminals.insert(t, true);
        }
        self.focus_running_terminal(w, cx);
        self.persist(cx);
        Ok(())
    }
}
