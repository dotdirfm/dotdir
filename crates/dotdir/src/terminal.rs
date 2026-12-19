mod file;
mod tabs;
pub(crate) use tabs::TerminalTabs;
pub(crate) mod presets;
pub(crate) mod template;
mod variables;
pub(crate) use file::prompt_path;
mod progress;
#[cfg(any(windows, target_os = "macos", test))]
pub(crate) use progress::Jobs;
pub(crate) use progress::Progress;
pub(crate) mod session;
use alacritty_terminal::{
    event::{Event, EventListener},
    grid::{Dimensions, GridCell, Scroll},
    index::{Column, Line, Point},
    term::{Config, Term, TermMode, cell::Flags},
    vte::{
        ansi::Processor,
        ansi::{Color, NamedColor},
    },
};
use anyhow::Result;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::{
    io::{Read, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    sync::{Arc, Mutex, mpsc},
};

#[derive(Clone)]
pub struct Listener {
    reply: Arc<Mutex<Box<dyn Write + Send>>>,
    title: Arc<Mutex<String>>,
}
impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        match event {
            Event::PtyWrite(s) => {
                let _ = self.reply.lock().unwrap().write_all(s.as_bytes());
            }
            Event::Title(s) => *self.title.lock().unwrap() = s,
            _ => {}
        }
    }
}
#[derive(Clone, Copy)]
pub struct Size {
    pub cols: usize,
    pub rows: usize,
}
impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}
pub(crate) mod completion;
mod input;
mod integration;
pub(crate) use integration::installed_shells;
// Replace only the exact line echoed by the shell. Leave unexpected output,
// continuation prompts and interactive input untouched. Never send the
// presentation string to the shell or expose it as command output to extensions.
struct CommandEcho {
    command: String,
    sent: String,
    prefix: String,
}
impl CommandEcho {
    fn replacement(&self, term: &Term<Listener>) -> Option<String> {
        use alacritty_terminal::index::{Column, Line, Point};
        let cursor = term.grid().cursor.point;
        if cursor.column.0 != 0
            || cursor.line.0 <= 0
            || self
                .command
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
        {
            return None;
        }
        let end = Point::new(Line(cursor.line.0 - 1), term.last_column());
        let mut start = Point::new(end.line, Column(0));
        while start.line.0 > 0
            && term.grid()[Line(start.line.0 - 1)][term.last_column()]
                .flags
                .contains(Flags::WRAPLINE)
        {
            start.line.0 -= 1;
        }
        if term.bounds_to_string(start, end).trim_end() != self.sent.trim_end() {
            return None;
        }
        let rows = (cursor.line.0 - start.line.0) as usize;
        // Reset before erasing, since erase-to-end also uses the current background.
        Some(format!(
            "\x1b[0m{}{}{}\r\n",
            "\x1b[A\r\x1b[K".repeat(rows),
            self.prefix,
            self.command.replace('\n', "\r\n")
        ))
    }
}
struct PendingCommand {
    started: std::time::Instant,
    cwd: std::path::PathBuf,
    command: String,
    prefix: String,
}

pub struct Terminal {
    parser: Arc<Mutex<Processor>>,
    stream: Arc<Mutex<integration::Stream>>,
    pub submitted_from: Option<std::path::PathBuf>,
    pub prompt: completion::Prompt,
    pub(crate) dialect: String,
    hooks: Option<tempfile::TempDir>,
    pub interacted: bool,
    pub(crate) exit_observed: bool,
    exit_reported: bool,
    pub(crate) unread_exit: Option<i64>,
    background_error: bool,
    pub(crate) template: template::Template,
    pending_command: Option<PendingCommand>,
    after_command: Option<(std::path::PathBuf, String)>,
    wheel_remainder: f32,
    viewport: Option<usize>,
    pub(crate) prompt_rows: usize,
    scroll_back: usize,
    pub origin: std::path::PathBuf,
    pub id: u64,
    pub shell: String,
    pub(crate) picked_shell: Option<String>,
    pub title: Arc<Mutex<String>>,
    pub term: Arc<Mutex<Term<Listener>>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Option<Box<dyn MasterPty + Send>>,
    virtual_io: Option<Virtual>,
    child: Option<Box<dyn Child + Send + Sync>>,
    pub dirty: Arc<AtomicBool>,
    pub closed: Arc<AtomicBool>,
    exit_code: Option<u32>,
    size: Size,
    pub _notifications: mpsc::Receiver<()>,
}
pub(crate) fn system_shell() -> String {
    std::env::var("SHELL").unwrap_or_else(|_| {
        if cfg!(windows) {
            "powershell.exe".into()
        } else {
            "/bin/sh".into()
        }
    })
}

// Send a single editable shell command to the PTY. Literal line breaks and tabs
// would otherwise trigger Enter and completion before the block was complete.
fn submission(command: &str, dialect: &str) -> Result<String> {
    if !command.contains(['\n', '\t']) {
        return Ok(command.to_owned());
    }
    anyhow::ensure!(
        !command
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t')),
        "Unsupported control character in command"
    );
    let escaped = command
        .replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\t', "\\t");
    Ok(match dialect {
        "bash" | "zsh" | "ksh" => format!("builtin eval $'{}'", escaped.replace('\'', "\\'")),
        "sh" | "dash" | "ash" => format!(
            "eval \"$(printf '%b' '{}')\"",
            escaped.replace('\'', "'\\''")
        ),
        "fish" => {
            let body = command
                .replace('\\', "\\\\")
                .replace('\'', "\\'")
                .replace('\n', "'\\n'")
                .replace('\t', "'\\t'");
            format!("eval '{body}'")
        }
        "powershell" | "pwsh" => {
            // Dot-source in the interactive scope so assignments survive Enter.
            let mut body = String::new();
            for c in command.chars() {
                match c {
                    '\n' => body.push_str("' + [char]10 + '"),
                    '\t' => body.push_str("' + [char]9 + '"),
                    '\'' | '‘' | '’' | '‚' | '‛' => {
                        body.push_str(&format!("' + [char]{} + '", c as u32))
                    }
                    _ => body.push(c),
                }
            }
            format!(". ([scriptblock]::Create('{body}'))")
        }
        _ => anyhow::bail!("Multiline commands are unavailable in {dialect}"),
    })
}

impl Terminal {
    #[cfg(test)]
    pub fn spawn(id: u64, cwd: &Path, shell: Option<&str>) -> Result<Self> {
        Self::configured(id, cwd, &serde_json::json!({"shell":shell}), &[])
    }
    pub fn exit_code(&mut self) -> Option<u32> {
        if self.exit_code.is_none() {
            self.exit_code = self
                .child
                .as_mut()?
                .try_wait()
                .ok()
                .flatten()
                .map(|s| s.exit_code());
        }
        self.exit_code
    }
    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref()?.process_id()
    }
    #[cfg(test)]
    pub fn configured(
        id: u64,
        cwd: &Path,
        options: &serde_json::Value,
        environment: &[(String, u64, String)],
    ) -> Result<Self> {
        Self::launch(id, cwd, options, environment, None, true, false)
    }
    #[cfg(test)]
    pub fn launch(
        id: u64,
        cwd: &Path,
        options: &serde_json::Value,
        environment: &[(String, u64, String)],
        profile: Option<&Path>,
        enabled: bool,
        integrated: bool,
    ) -> Result<Self> {
        Self::launch_restored(
            id,
            cwd,
            options,
            environment,
            profile,
            enabled,
            integrated,
            None,
        )
    }
    pub fn launch_restored(
        id: u64,
        cwd: &Path,
        options: &serde_json::Value,
        environment: &[(String, u64, String)],
        profile: Option<&Path>,
        enabled: bool,
        integrated: bool,
        saved: Option<&session::Saved>,
    ) -> Result<Self> {
        let shell = options["shell"]
            .as_str()
            .map(String::from)
            .unwrap_or_else(system_shell);
        let size = Size {
            cols: 100,
            rows: 20,
        };
        let pair = native_pty_system().openpty(PtySize {
            rows: size.rows as u16,
            cols: size.cols as u16,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        let mut cmd = CommandBuilder::new(&shell);
        cmd.cwd(cwd);
        if options["strict"] == true {
            cmd.env_clear();
        } else {
            cmd.env("TERM", "xterm-256color");
            // Advertise our own OSC 9;4 support to Cargo and other tools.
            // A parent terminal's feature list describes a different emulator.
            cmd.env("TERM_FEATURES", "P");
        }
        if let Some(env) = options["env"].as_object() {
            for (key, value) in env {
                if let Some(value) = value.as_str() {
                    cmd.env(key, value);
                } else if value.is_null() {
                    cmd.env_remove(key);
                }
            }
        }
        for (key, kind, value) in environment {
            let old = cmd.get_env(key).unwrap_or_default().to_string_lossy();
            let next = match kind {
                1 => value.clone(),
                2 => format!("{old}{value}"),
                3 => format!("{value}{old}"),
                _ => continue,
            };
            cmd.env(key, next);
        }
        let mut stream = integration::Stream::default();
        stream.integrated = integrated;
        let name = template::basename(&shell);
        let provider = (enabled
            && (options["args"].is_null() || options["args"] == serde_json::json!([])))
        .then(|| integration::provider(&name, profile))
        .flatten();
        let hooks = provider
            .as_ref()
            .and_then(|p| stream.install(&mut cmd, p).ok().flatten());
        let dialect = provider
            .as_ref()
            .map(|p| p.startup.clone())
            .unwrap_or_else(|| name.clone());
        stream.integrated &= hooks.is_some();
        let stream = Arc::new(Mutex::new(stream));
        if let Some(args) = options["args"].as_array() {
            cmd.args(args.iter().filter_map(|a| a.as_str()));
        } else if let Some(arg) = options["args"].as_str() {
            cmd.arg(arg);
        } else if !cfg!(windows)
            && options["shell"].is_null()
            && !matches!(name.as_str(), "powershell" | "pwsh")
            && dialect != "powershell"
        {
            if provider.as_ref().is_some_and(|p| p.startup == "bash") && hooks.is_some() {
                cmd.env("DOTDIR_LOGIN", "1");
            } else {
                cmd.arg("-l");
            }
        }
        let child = pair.slave.spawn_command(cmd)?;
        drop(pair.slave);
        let writer = Arc::new(Mutex::new(pair.master.take_writer()?));
        let title = Arc::new(Mutex::new(
            options["name"]
                .as_str()
                .or_else(|| shell.rsplit(['/', '\\']).next())
                .unwrap_or("shell")
                .to_string(),
        ));
        let term = Arc::new(Mutex::new(Term::new(
            Config::default(),
            &size,
            Listener {
                reply: writer.clone(),
                title: title.clone(),
            },
        )));
        let prompt = saved
            .map(|s| s.restore(&mut term.lock().unwrap()))
            .unwrap_or_default();
        let dirty = Arc::new(AtomicBool::new(true));
        let closed = Arc::new(AtomicBool::new(false));
        let mut reader = pair.master.try_clone_reader()?;
        let (tx, notifications) = mpsc::channel();
        let (grid, changed, exited) = (term.clone(), dirty.clone(), closed.clone());
        let capture = stream.clone();
        let parser: Arc<Mutex<Processor>> = Arc::new(Mutex::new(Processor::new()));
        let reader_parser = parser.clone();
        std::thread::spawn(move || {
            let mut bytes = [0; 16384];
            loop {
                match reader.read(&mut bytes) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        // Process a command-start marker before any output following
                        // it in the same read. The real PTY still handles all input.
                        let mut stream = capture.lock().unwrap();
                        let mut parser = reader_parser.lock().unwrap();
                        let mut term = grid.lock().unwrap();
                        for part in bytes[..n].split_inclusive(|b| *b == 7) {
                            let echo = stream.feed(part);
                            parser.advance(&mut *term, part);
                            if let Some(echo) = echo
                                && let Some(display) = echo.replacement(&term)
                            {
                                parser.advance(&mut *term, display.as_bytes());
                            }
                        }
                        changed.store(true, Ordering::Relaxed);
                    }
                }
            }
            let mut parser = reader_parser.lock().unwrap();
            if parser.sync_timeout().sync_timeout().is_some() {
                parser.stop_sync(&mut *grid.lock().unwrap());
                changed.store(true, Ordering::Release);
            }
            exited.store(true, Ordering::Relaxed);
            let _ = tx.send(());
        });
        Ok(Self {
            id,
            stream,
            submitted_from: None,
            dialect,
            prompt,
            hooks,
            interacted: false,
            exit_observed: false,
            exit_reported: false,
            unread_exit: None,
            background_error: false,
            pending_command: None,
            after_command: None,
            wheel_remainder: 0.,
            prompt_rows: 1,
            viewport: None,
            scroll_back: 0,
            template: template::Template::new(&name, provider.as_ref()),
            origin: cwd.into(),
            shell,
            picked_shell: None,
            title,
            term,
            writer,
            parser,
            master: Some(pair.master),
            virtual_io: None,
            child: Some(child),
            dirty,
            closed,
            exit_code: None,
            size,
            _notifications: notifications,
        })
    }
    pub fn command_running(&self) -> bool {
        if self.closed.load(Ordering::Relaxed) {
            return false;
        }
        self.after_command.is_some() || self.shell_occupied()
    }
    fn shell_occupied(&self) -> bool {
        // A submitted line is already busy before the shell emits its start marker.
        let busy = {
            let stream = self.stream.lock().unwrap();
            stream.running || stream.echo.is_some()
        };
        // Alternate-screen programs also work without shell hooks.
        self.pending_command.is_some()
            || busy
            || self
                .term
                .lock()
                .unwrap()
                .mode()
                .contains(TermMode::ALT_SCREEN)
    }
    pub fn prompt_directory(&self) -> Option<std::path::PathBuf> {
        let stream = self.stream.lock().unwrap();
        if !stream.ready || self.closed.load(Ordering::Relaxed) {
            return None;
        }
        stream.cwd.as_ref().map(Into::into)
    }

    pub fn completion(&self, cwd: std::path::PathBuf, line: String) -> Option<completion::Request> {
        self.prompt_directory()?;
        Some(completion::Request {
            dialect: self.dialect.clone(),
            inventory: self.hooks.as_ref()?.path().join("commands"),
            cwd,
            line,
        })
    }
    pub(crate) fn accepts_command(&self) -> bool {
        self.after_command.is_none() && self.shell_ready()
    }

    pub(crate) fn can_wait(&self) -> bool {
        self.after_command.is_none()
            && self.stream.lock().unwrap().integrated
            && !self.closed.load(Ordering::Relaxed)
    }

    pub(crate) fn run_when_ready(
        &mut self,
        cwd: std::path::PathBuf,
        command: String,
    ) -> Result<()> {
        anyhow::ensure!(
            self.can_wait(),
            "This terminal cannot queue another command"
        );
        self.after_command = Some((cwd, command));
        Ok(())
    }

    pub(crate) fn take_ready_command(&mut self) -> Result<Option<(std::path::PathBuf, String)>> {
        if self.after_command.is_none() {
            return Ok(None);
        }
        if self.closed.load(Ordering::Relaxed) {
            self.after_command = None;
            anyhow::bail!("The terminal closed before the waiting command could run");
        }
        // Even after the exit marker, wait for the shell's separate ready marker.
        Ok(if self.shell_ready() {
            self.after_command.take()
        } else {
            None
        })
    }

    fn shell_ready(&self) -> bool {
        if self.prompt_directory().is_none() || self.shell_occupied() {
            return false;
        }
        // Bash and Zsh emit the prompt hook just before their line editor
        // disables PTY echo. Input sent in that gap is printed twice. Bound
        // the wait for shells deliberately running without a line editor.
        #[cfg(unix)]
        if !self.interacted
            && self
                .stream
                .lock()
                .unwrap()
                .ready_since
                .is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(250))
            && self
                .master
                .as_ref()
                .and_then(|m| m.get_termios())
                .is_some_and(|t| t.local_flags.contains(nix::sys::termios::LocalFlags::ECHO))
        {
            return false;
        }
        true
    }
    pub(crate) fn formatted_prompt(
        &self,
        path: &str,
        settings: &serde_json::Map<String, serde_json::Value>,
        presets: &presets::Presets,
        repo: Option<&crate::git_client::Snapshot>,
    ) -> template::Prompt {
        let last = self.stream.lock().unwrap().last;
        self.template
            .configured(path, settings, presets, repo, last)
    }

    #[cfg(test)]
    pub fn submit(&mut self, cwd: &Path, command: &str) -> Result<()> {
        self.submit_in(cwd, command, &Default::default(), &Default::default(), None)
    }

    pub(crate) fn submit_in(
        &mut self,
        cwd: &Path,
        command: &str,
        settings: &serde_json::Map<String, serde_json::Value>,
        presets: &presets::Presets,
        repo: Option<&crate::git_client::Snapshot>,
    ) -> Result<()> {
        let prefix = self
            .formatted_prompt(
                &crate::archive::display_local_path(cwd),
                settings,
                presets,
                repo,
            )
            .ansi();
        self.submit_prompt(cwd, command, prefix)
    }

    fn submit_prompt(&mut self, cwd: &Path, command: &str, prefix: String) -> Result<()> {
        anyhow::ensure!(
            self.pending_command.is_none(),
            "A command is already waiting for the shell"
        );
        // Before the first prompt, the PTY can echo input independently of the
        // shell, and startup scripts can consume it. Wait for the ready marker.
        if !self.interacted && self.stream.lock().unwrap().integrated && !self.accepts_command() {
            self.pending_command = Some(PendingCommand {
                started: std::time::Instant::now(),
                cwd: cwd.to_owned(),
                command: command.into(),
                prefix,
            });
            return Ok(());
        }
        self.submit_now(cwd, command, prefix)
    }

    pub(crate) fn poll_pending_command(&mut self) -> Result<bool> {
        let Some(pending) = self.pending_command.take() else {
            return Ok(false);
        };
        anyhow::ensure!(
            !self.interacted,
            "Command cancelled because the terminal received input"
        );
        anyhow::ensure!(
            !self.closed.load(std::sync::atomic::Ordering::Relaxed)
                && pending.started.elapsed().as_secs() < 10,
            "No shell prompt appeared. The command was not run."
        );
        if self.accepts_command() {
            self.submit_now(&pending.cwd, &pending.command, pending.prefix)?;
            return Ok(true);
        }
        self.pending_command = Some(pending);
        Ok(false)
    }
    fn submit_now(&mut self, cwd: &Path, command: &str, prefix: String) -> Result<()> {
        let mut line = submission(command, &self.dialect)?;
        if let Some(current) = self.prompt_directory() {
            if current != cwd && current.canonicalize().ok() != cwd.canonicalize().ok() {
                let path = cwd
                    .to_str()
                    .ok_or_else(|| anyhow::anyhow!("Shell folder is not UTF-8"))?;
                anyhow::ensure!(
                    !path.chars().chain(line.chars()).any(char::is_control),
                    "Cannot switch shell folders with control characters"
                );
                anyhow::ensure!(
                    self.dialect != "powershell" || !path.contains(['‘', '’', '‚', '‛']),
                    "Unsupported PowerShell quote in directory"
                );
                if self.dialect == "powershell"
                    && let Some(dir) = self.hooks.as_ref().map(|h| h.path())
                    && dir.join("commands.cwd-supported").is_file()
                {
                    // Keep the directory out of PSReadLine history and ConPTY repaints.
                    let request = serde_json::json!({"cwd":path,"command":line});
                    std::fs::write(dir.join("commands.cwd"), serde_json::to_vec(&request)?)?;
                } else {
                    line = self.in_directory(path, &line);
                }
            }
        }
        let remember = {
            let mut stream = self.stream.lock().unwrap();
            let submitting = stream.integrated && (stream.ready || stream.cwd.is_none());
            if submitting {
                // The initial prompt may arrive after the first command was queued.
                stream.echo = Some(CommandEcho {
                    command: command.into(),
                    sent: line.clone(),
                    prefix,
                });
                stream.awaiting_start = stream.cwd.is_none();
                self.submitted_from = Some(cwd.to_owned());
            }
            submitting
        };
        self.write(format!("{line}\r").as_bytes())?;
        if remember {
            self.prompt.remember(command);
        }
        Ok(())
    }

    fn in_directory(&self, path: &str, command: &str) -> String {
        if self.dialect == "powershell" {
            return format!(
                "try {{ Set-Location -LiteralPath '{}' -ErrorAction Stop }} catch {{ Write-Error $_; return }}; {}",
                path.replace('\'', "''"),
                command
            );
        }
        if self.dialect == "fish" {
            let quote = |s: &str| format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"));
            return format!("builtin cd -- {}; and eval {}", quote(path), quote(command));
        }
        let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
        format!(
            "builtin cd -- {} && builtin eval {}",
            quote(path),
            quote(command)
        )
    }

    pub fn shell_events(&self) -> (Option<String>, Vec<serde_json::Value>) {
        let mut s = self.stream.lock().unwrap();
        (s.cwd.clone(), s.drain())
    }
    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.interacted = true;
        self.send(bytes)
    }
    pub fn send(&mut self, bytes: &[u8]) -> Result<()> {
        self.stream.lock().unwrap().ready = false;
        self.scroll_back = 0;
        {
            let mut t = self.term.lock().unwrap();
            t.selection = None;
            t.scroll_display(Scroll::Bottom);
        }
        self.writer.lock().unwrap().write_all(bytes)?;
        Ok(())
    }
    pub fn resize(&mut self, cols: usize, rows: usize) {
        let (cols, rows) = (cols.max(2), rows.max(1));
        // ConPTY repaints its own copy of the buffer on resize, overwriting
        // integrated prompt echoes and losing rows when the window grows again.
        // Keep a stable backing height for line-oriented PowerShell sessions.
        // Interactive screen applications must see the actual viewport dimensions.
        let buffered = cfg!(windows)
            && self.dialect == "powershell"
            && self.stream.lock().unwrap().integrated
            && !self
                .term
                .lock()
                .unwrap()
                .mode()
                .intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE);
        self.viewport = buffered.then_some(rows);
        let rows = if buffered {
            rows.max(self.size.rows).max(64)
        } else {
            rows
        };
        if self.size.cols == cols && self.size.rows == rows {
            return;
        }
        self.size = Size { cols, rows };
        self.term.lock().unwrap().resize(self.size);
        if let Some(master) = &self.master {
            let _ = master.resize(PtySize {
                cols: cols as u16,
                rows: rows as u16,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
        self.dirty.store(true, Ordering::Relaxed);
    }
    pub fn clear_screen(&mut self) {
        // Clear the local display without sending keystrokes to the running process.
        let mut parser: Processor = Processor::new();
        self.scroll_back = 0;
        let mut term = self.term.lock().unwrap();
        term.scroll_display(Scroll::Bottom);
        parser.advance(&mut *term, b"\x1b[2J\x1b[3J\x1b[H");
        self.dirty.store(true, Ordering::Release);
    }
    pub fn scroll_to_bottom(&mut self) {
        self.scroll_back = 0;
        self.term.lock().unwrap().scroll_display(Scroll::Bottom);
    }
    pub fn scroll(&mut self, lines: i32) {
        let reserve_prompt = !self.command_running();
        let idle = self.prompt_directory().is_some();
        let mut t = self.term.lock().unwrap();
        let view = self.viewport_rows(&t, idle, reserve_prompt);
        let oldest = t.topmost_line().0;
        let target = view
            .first
            .saturating_sub(lines)
            .clamp(oldest, view.live_first);
        let offset = (view.live_first - target) as usize;
        self.scroll_back = offset.min(view.live_first.max(0) as usize);
        let delta = (offset - self.scroll_back) as i32 - t.grid().display_offset() as i32;
        t.scroll_display(Scroll::Delta(delta));
        self.dirty.store(true, Ordering::Relaxed);
    }
    pub fn paste(&mut self, text: &str) -> Result<()> {
        let bracketed = self
            .term
            .lock()
            .unwrap()
            .mode()
            .contains(TermMode::BRACKETED_PASTE);
        if bracketed {
            self.write(b"\x1b[200~")?;
        }
        self.write(text.replace('\x1b', "").as_bytes())?;
        if bracketed {
            self.write(b"\x1b[201~")?;
        }
        Ok(())
    }
    pub(crate) fn update_result(&mut self, foreground: bool, selected: bool) -> bool {
        let old = self.unread_exit;
        let (mut result, reported_error) = {
            let mut stream = self.stream.lock().unwrap();
            (
                stream.completion.take(),
                std::mem::take(&mut stream.progress.saw_error),
            )
        };
        if self.closed.load(Ordering::Relaxed)
            && !self.exit_reported
            && let Some(code) = self.exit_code()
        {
            self.exit_reported = true;
            result = Some(i64::from(code));
        }
        self.background_error = !foreground
            && (self.background_error || result.is_some_and(|code| code != 0) || reported_error);
        if foreground && selected {
            self.unread_exit = None;
        } else if result.is_some() {
            self.unread_exit = result;
        }
        old != self.unread_exit
    }

    #[cfg(any(windows, target_os = "macos", test))]
    pub(crate) fn background_error(&self) -> bool {
        self.background_error
    }

    pub(crate) fn reported_progress(&self) -> Option<Progress> {
        if self.closed.load(Ordering::Relaxed) {
            return None;
        }
        self.stream.lock().unwrap().progress.current
    }

    pub(crate) fn tab_progress(&self) -> Option<Progress> {
        self.reported_progress()
            .or_else(|| self.pending_on_exit().then_some(Progress::Running(None)))
    }
    pub fn tab_title(&self) -> String {
        let s = self.stream.lock().unwrap();
        s.command
            .as_ref()
            .or(s.cwd.as_ref())
            .cloned()
            .unwrap_or_else(|| self.title.lock().unwrap().clone())
    }
    fn live_top(&self, t: &Term<Listener>) -> usize {
        self.viewport.map_or(0, |rows| {
            (t.grid().cursor.point.line.0 as usize + 1).saturating_sub(rows)
        })
    }
    // Size the PTY for the entire panel even before a program starts. The
    // editable prompt borrows display rows only at the live end.
    fn viewport_rows(&self, t: &Term<Listener>, idle: bool, reserve_prompt: bool) -> ViewportRows {
        let capacity = self.viewport.unwrap_or(self.size.rows) as i32;
        if t.mode()
            .intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE)
        {
            return ViewportRows {
                first: 0,
                live_first: 0,
                count: capacity as usize,
                fixed: true,
            };
        }
        let grid = t.grid();
        let cursor = grid.cursor.point.line.0;
        // Keep deliberate blank lines and output below a repositioned cursor.
        // An idle integrated shell leaves its own empty prompt row behind.
        let minimum = cursor + i32::from(!idle);
        let limit = (self.live_top(t) as i32 + capacity).min(t.screen_lines() as i32);
        let end = (minimum..limit)
            .rev()
            .find(|&y| (0..grid.columns()).any(|x| !grid[Line(y)][Column(x)].is_empty()))
            .map_or(minimum, |y| y + 1);
        let oldest = t.topmost_line().0;
        let reserved = if reserve_prompt {
            self.prompt_rows as i32
        } else {
            0
        };
        let live_capacity = (capacity - reserved).max(1);
        let live_first = (end - live_capacity).max(oldest);
        let first = (live_first - (self.scroll_back + grid.display_offset()) as i32).max(oldest);
        let count = (end - first).min(if first < live_first {
            capacity
        } else {
            live_capacity
        }) as usize;
        ViewportRows {
            first,
            live_first,
            count,
            fixed: false,
        }
    }
    pub fn select(&self, (x, y): (usize, usize), start: bool) {
        use alacritty_terminal::{
            index::Side,
            selection::{Selection, SelectionType},
        };
        let reserve_prompt = !self.command_running();
        let idle = self.prompt_directory().is_some();
        let mut t = self.term.lock().unwrap();
        let view = self.viewport_rows(&t, idle, reserve_prompt);
        if view.count == 0 {
            return;
        }
        let y = y.min(view.count - 1);
        let point = Point::new(
            Line(view.first + y as i32),
            Column(x.min(self.size.cols - 1)),
        );
        let side = if x >= self.size.cols {
            Side::Right
        } else {
            Side::Left
        };
        if start {
            t.selection = Some(Selection::new(SelectionType::Simple, point, side));
        } else if let Some(s) = &mut t.selection {
            s.update(point, side);
        }
    }
    pub fn has_selection(&self) -> bool {
        self.term
            .lock()
            .unwrap()
            .selection
            .as_ref()
            .is_some_and(|s| !s.is_empty())
    }
    pub fn take_selection_text(&self) -> Option<String> {
        let mut term = self.term.lock().unwrap();
        let text = term.selection_to_string().filter(|s| !s.is_empty())?;
        // A second Ctrl+C should reach the foreground program.
        term.selection = None;
        Some(text)
    }
    #[cfg(test)]
    fn snapshot(&self) -> Vec<Vec<CellRun>> {
        self.display().rows
    }

    pub fn display(&self) -> TerminalDisplay {
        let reserve_prompt = !self.command_running();
        let idle = self.prompt_directory().is_some();
        let term = self.term.lock().unwrap();
        let view = self.viewport_rows(&term, idle, reserve_prompt);
        let first = view.first;
        let content = term.renderable_content();
        let mut rows = vec![Vec::<CellRun>::new(); view.count];
        let grid = term.grid();
        let before = Point::new(Line(first - 1), grid.last_column());
        for indexed in grid.iter_from(before).take(view.count * grid.columns()) {
            let y = indexed.point.line.0 - first;
            if y < 0 || y as usize >= rows.len() || indexed.flags.contains(Flags::WIDE_CHAR_SPACER)
            {
                continue;
            }
            let selected = content
                .selection
                .as_ref()
                .is_some_and(|s| s.contains(indexed.point));
            let cursor = (!idle
                && content.mode.contains(TermMode::SHOW_CURSOR)
                && content.cursor.point == indexed.point)
                .then_some((
                    indexed.point.column.0,
                    if indexed.flags.contains(Flags::WIDE_CHAR) {
                        2
                    } else {
                        1
                    },
                ));
            // Bold intensifies the original foreground only, before reverse video.
            let ink = match indexed.fg {
                Color::Named(n) if indexed.flags.contains(Flags::BOLD) && (n as usize) < 8 => {
                    Color::Named(n.to_bright())
                }
                c => c,
            };
            let (fg, bg) = if indexed.flags.contains(Flags::INVERSE) {
                (indexed.bg, ink)
            } else {
                (ink, indexed.bg)
            };
            let mut text = indexed.c.to_string();
            if let Some(extra) = indexed.zerowidth() {
                text.extend(extra);
            }
            let row = &mut rows[y as usize];
            if let Some(run) = row.last_mut().filter(|r| {
                r.fg == fg && r.bg == bg && r.cursor == cursor && r.selected == selected
            }) {
                run.text.push_str(&text);
            } else {
                row.push(CellRun {
                    text,
                    fg,
                    bg,
                    selected,
                    cursor,
                });
            }
        }
        TerminalDisplay {
            rows,
            scrolled: view.first < view.live_first,
            reserve_prompt: reserve_prompt && !view.fixed,
            fixed: view.fixed,
        }
    }
}
struct ViewportRows {
    first: i32,
    live_first: i32,
    count: usize,
    fixed: bool,
}
#[derive(Default)]
pub struct TerminalDisplay {
    pub rows: Vec<Vec<CellRun>>,
    pub scrolled: bool,
    pub reserve_prompt: bool,
    pub fixed: bool,
}
impl Drop for Terminal {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
        }
    }
}
#[derive(Clone)]
pub struct CellRun {
    pub text: String,
    pub fg: Color,
    pub bg: Color,
    pub selected: bool,
    /// Grid column and width in cells, independent of UTF-8 byte offsets.
    pub cursor: Option<(usize, usize)>,
}
pub fn color(
    color: Color,
    palette: &crate::theme::Palette,
    fallback: gpui_kit::Hsla,
) -> gpui_kit::Hsla {
    gpui_kit::rgb(match color {
        Color::Spec(c) => (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b),
        Color::Named(NamedColor::Foreground) => return palette.fg,
        Color::Named(NamedColor::Background) => return palette.bg,
        Color::Named(n) => return palette.ansi.get(n as usize).copied().unwrap_or(fallback),
        Color::Indexed(i) if i < 16 => return palette.ansi[i as usize],
        Color::Indexed(i) if i >= 232 => {
            let c = 8 + 10 * (i as u32 - 232);
            (c << 16) | (c << 8) | c
        }
        Color::Indexed(i) => {
            let n = i as u32 - 16;
            let c = |v| if v == 0 { 0 } else { 55 + 40 * v };
            (c(n / 36) << 16) | (c(n / 6 % 6) << 8) | c(n % 6)
        }
    })
    .into()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    pub(super) fn shell_options(shell: &str, root: &Path) -> serde_json::Value {
        use std::os::unix::fs::PermissionsExt;
        // Keep PSReadLine mutex files private to this PTY, even on runners
        // without a persistent login session under /run/user.
        std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o700)).unwrap();
        // Exercise the user startup hooks without distro-wide interactive
        // setup (e.g. completion security prompts) in the temporary profile.
        std::fs::write(root.join(".zshenv"), "unsetopt GLOBAL_RCS\n").unwrap();
        serde_json::json!({"shell":shell,"env":{
            "HOME":root,"ZDOTDIR":root,"XDG_CONFIG_HOME":root,"XDG_RUNTIME_DIR":root,
            "BASH_SILENCE_DEPRECATION_WARNING":"1"
        }})
    }

    pub(super) fn screen(t: &Terminal) -> String {
        let term = t.term.lock().unwrap();
        term.bounds_to_string(
            Point::new(Line(0), Column(0)),
            Point::new(term.bottommost_line(), term.last_column()),
        )
    }

    fn check_prompt(shell: &str) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let sub = root.join("a b's");
        std::fs::create_dir(&sub).unwrap();
        let options = shell_options(shell, &root);
        let mut t = Terminal::launch(1, &root, &options, &[], None, true, true).unwrap();
        let wait = |t: &Terminal, ready: bool| {
            let deadline = Instant::now() + Duration::from_secs(12);
            while t.prompt_directory().is_some() != ready {
                assert!(
                    Instant::now() < deadline,
                    "{shell}: {:?}",
                    t.prompt_directory()
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        // Simulate Enter with no terminal tab. Even if startup is slow, the
        // first command must appear exactly once, with the same prompt as later ones.
        let expected_prompt = |path: &Path| match shell {
            "/bin/bash" => format!("{}$ ", path.display()),
            "fish" => format!("{}❯ ", path.display()),
            "pwsh" => format!("PS {}> ", path.display()),
            _ => format!("{}> ", path.display()),
        };
        t.submit(&root, "echo first").unwrap();
        while t.pending_command.is_some() {
            t.poll_pending_command()
                .unwrap_or_else(|e| panic!("{shell}: {e}: {:?}", screen(&t)));
            std::thread::sleep(Duration::from_millis(10));
        }
        wait(&t, true);
        {
            let term = t.term.lock().unwrap();
            let screen = term.bounds_to_string(
                Point::new(Line(0), Column(0)),
                Point::new(term.bottommost_line(), term.last_column()),
            );
            assert!(
                screen.contains(&format!("{}echo first", expected_prompt(&root))),
                "{shell} {screen:?}"
            );
            assert_eq!(
                screen.matches("echo first").count(),
                1,
                "{shell} {screen:?}"
            );
            assert_eq!(
                screen.lines().filter(|line| line.trim() == "first").count(),
                1,
                "{shell} {screen:?}"
            );
        }
        // Submit one block while switching directories, then use its assignment
        // from the next submission to prove it ran in the interactive shell.
        let block = if shell.ends_with("pwsh") {
            "$ddValue = 'one'\n$ddValue += ' two'"
        } else if shell.ends_with("fish") {
            "set -g ddValue one\nset -g ddValue \"$ddValue two\""
        } else {
            "ddValue='one'\nddValue=\"$ddValue two\""
        };
        t.submit(&sub, block).unwrap();
        wait(&t, true);
        t.submit(&sub, "echo $ddValue > result").unwrap();
        wait(&t, true);
        assert_eq!(
            std::fs::read_to_string(sub.join("result")).unwrap().trim(),
            "one two",
            "{shell}"
        );
        assert!(
            t.shell_events().1.iter().any(|v| v["line"] == block),
            "{shell}"
        );

        let alias = if shell.ends_with("pwsh") {
            "Set-Alias ddhello Write-Output"
        } else {
            "alias ddhello='echo hello'"
        };
        t.submit(&root, "echo back").unwrap();
        wait(&t, true);
        t.submit(&root, alias).unwrap();
        wait(&t, true);
        assert!(
            t.completion(root.clone(), "ddhell".into())
                .unwrap()
                .collect()
                .contains(&"ddhello".to_string()),
            "{shell}"
        );
        let custom = serde_json::json!({"dotdir.shellPrompts":{"*":"{fg:cyan}{folder}{reset}!"}});
        t.submit_in(
            &sub,
            "echo hello",
            custom.as_object().unwrap(),
            &Default::default(),
            None,
        )
        .unwrap();
        wait(&t, true);
        assert_eq!(t.prompt_directory().unwrap().canonicalize().unwrap(), sub);
        {
            use alacritty_terminal::index::{Column, Line, Point};
            let term = t.term.lock().unwrap();
            let screen = term.bounds_to_string(
                Point::new(Line(0), Column(0)),
                Point::new(term.bottommost_line(), term.last_column()),
            );
            // Both an ordinary command and a directory-switch wrapper should
            // show the original input, with one space after the displayed path.
            assert!(
                screen.contains(&format!("{}{alias}", expected_prompt(&root))),
                "{shell} {screen:?}"
            );
            assert!(
                screen.lines().any(|line| line.trim() == "hello"),
                "{shell} {screen:?}"
            );
            let expected = format!("{}! echo hello", sub.file_name().unwrap().to_string_lossy());
            assert_eq!(screen.matches(&expected).count(), 1, "{shell} {screen:?}");
            assert!(
                !screen.contains("builtin eval") && !screen.contains("Set-Location -LiteralPath")
            );
        }
        let ps = shell.ends_with("pwsh");
        t.submit(&sub, if ps { "Read-Host" } else { "cat" })
            .unwrap();
        std::thread::sleep(Duration::from_millis(150));
        assert!(t.prompt_directory().is_none());
        assert!(t.command_running(), "{shell}");
        assert!(
            !t.accepts_command(),
            "never inject file commands into a busy shell"
        );
        t.write(b"interactive\r").unwrap();
        if !ps {
            t.write(b"\x04").unwrap();
        }
        wait(&t, true);
        assert!(!t.command_running(), "{shell}");
        let events = t.shell_events().1;
        assert!(events.iter().any(|v| v["code"] == 0));
        assert!(
            events
                .iter()
                .any(|v| v["line"] == if ps { "Read-Host" } else { "cat" })
        );
        t.submit(&sub, if ps { "Write-Error failed" } else { "false" })
            .unwrap();
        wait(&t, true);
        assert!(
            t.shell_events()
                .1
                .iter()
                .any(|v| v["code"].as_i64().is_some_and(|code| code != 0)),
            "{shell}"
        );

        let custom = serde_json::json!({"shell":shell,"args":["--version"]});
        let plain = Terminal::launch(2, &root, &custom, &[], None, true, true).unwrap();
        assert!(plain.hooks.is_none());
        assert!(plain.prompt_directory().is_none());
    }

    #[test]
    fn additional_shell_prompts() {
        for shell in ["fish", "pwsh"] {
            if std::process::Command::new(shell)
                .arg("--version")
                .output()
                .is_ok()
            {
                check_prompt(shell);
            }
        }
    }
    #[test]
    fn integrated_posix_prompts() {
        for shell in ["/bin/bash", "/bin/zsh"] {
            if Path::new(shell).exists() {
                check_prompt(shell);
            }
        }
    }

    #[test]
    fn terminal_defaults_follow_panel_colors_without_replacing_ansi() {
        for light in [true, false] {
            let p = crate::theme::Palette::fallback(light);
            assert_eq!(color(Color::Named(NamedColor::Background), &p, p.fg), p.bg);
            assert_eq!(color(Color::Named(NamedColor::Foreground), &p, p.bg), p.fg);
            assert_eq!(
                color(Color::Indexed(196), &p, p.bg),
                gpui_kit::Hsla::from(gpui_kit::rgb(0xff0000))
            );
        }
    }

    #[test]
    fn terminal_advertises_progress_unless_the_caller_overrides_the_environment() {
        let dir = tempfile::tempdir().unwrap();
        for (i, (strict, env, expected)) in [
            (false, serde_json::json!({}), "P"),
            (
                false,
                serde_json::json!({"TERM_FEATURES":"custom"}),
                "custom",
            ),
            (true, serde_json::json!({}), "unset"),
        ]
        .into_iter()
        .enumerate()
        {
            let options = serde_json::json!({
                "shell":"/bin/sh", "strict":strict, "env":env,
                "args":["-c",r#"printf '%s' "${TERM_FEATURES-unset}" > features"#]
            });
            let mut t = Terminal::configured(i as u64, dir.path(), &options, &[]).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while t.exit_code().is_none() {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(t.exit_code(), Some(0));
            assert_eq!(
                std::fs::read_to_string(dir.path().join("features")).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn extension_shells_have_separate_directories_and_environments() {
        let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
        let mut shells = vec![];
        for (i, dir) in dirs.iter().enumerate() {
            let mut terminal = Terminal::configured(
                i as u64,
                dir.path(),
                &serde_json::json!({"shell":"/bin/sh","args":[],"env":{"DOTDIR_TEST":"middle"}}),
                &[
                    ("DOTDIR_TEST".into(), 3, "before-".into()),
                    ("DOTDIR_TEST".into(), 2, format!("-{i}")),
                ],
            )
            .unwrap();
            terminal.write(b"echo $DOTDIR_TEST > result.txt\r").unwrap();
            shells.push(terminal);
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        for (i, dir) in dirs.iter().enumerate() {
            let expected = format!("before-middle-{i}\n");
            while std::fs::read_to_string(dir.path().join("result.txt")).ok()
                != Some(expected.clone())
            {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
    #[test]
    fn task_exit_code_survives_terminal_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let mut terminal = Terminal::configured(
            1,
            dir.path(),
            &serde_json::json!({"shell":"/bin/sh","args":["-c","exit 7"]}),
            &[],
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while terminal.exit_code().is_none() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(terminal.exit_code(), Some(7));
    }
    #[test]
    fn real_pty_flushes_during_silence_and_on_exit() {
        let dir = tempfile::tempdir().unwrap();
        let mut term = Terminal::configured(
            1,
            dir.path(),
            &serde_json::json!({"shell":"/bin/sh","args":["-c",
                "printf '\\033[?2026hSTALLED'; read -r line; printf '\\033[?2026hFINAL'"]}),
            &[],
        )
        .unwrap();
        let output = |t: &Terminal| {
            t.snapshot()
                .iter()
                .flatten()
                .map(|r| r.text.as_str())
                .collect::<String>()
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !output(&term).contains("STALLED") {
            assert!(Instant::now() < deadline, "silent PTY did not flush");
            term.poll_output(Instant::now());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!term.closed.load(Ordering::Relaxed));
        term.write(b"\r").unwrap();
        // Do not poll the parser again. Only the reader's EOF path can flush.
        while !term.closed.load(Ordering::Relaxed) {
            assert!(Instant::now() < deadline, "shell failed to exit");
            std::thread::sleep(Duration::from_millis(10));
        }
        let out = output(&term);
        for marker in ["STALLED", "FINAL"] {
            assert_eq!(out.matches(marker).count(), 1, "{out}");
        }
    }

    #[test]
    fn real_pty_handles_ansi_output_and_resize() {
        let dir = tempfile::tempdir().unwrap();
        let mut terminal = Terminal::spawn(1, dir.path(), Some("/bin/sh")).unwrap();
        terminal.resize(60, 8);
        terminal
            .write(b"printf '\\033[31mDOTDIR_PTY_OK\\033[0m\\n'\r")
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let rows = terminal.snapshot();
            assert!((1..=8).contains(&rows.len()));
            let output = rows
                .iter()
                .flatten()
                .map(|r| r.text.as_str())
                .collect::<String>();
            if output.contains("DOTDIR_PTY_OK")
                && rows
                    .iter()
                    .flatten()
                    .any(|r| r.fg == Color::Named(NamedColor::Red))
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "PTY output did not arrive: {output}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
struct Input(mpsc::Sender<String>);
impl Write for Input {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0
            .send(String::from_utf8_lossy(b).into_owned())
            .map_err(|_| std::io::ErrorKind::BrokenPipe)?;
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
struct Virtual {
    input: mpsc::Receiver<String>,
}
impl Terminal {
    pub fn virtual_tab(id: u64, cwd: &Path, name: &str) -> Self {
        let (tx, input) = mpsc::channel();
        let writer: Arc<Mutex<Box<dyn Write + Send>>> = Arc::new(Mutex::new(Box::new(Input(tx))));
        let title = Arc::new(Mutex::new(name.into()));
        let size = Size {
            cols: 100,
            rows: 20,
        };
        let term = Arc::new(Mutex::new(Term::new(
            Config::default(),
            &size,
            Listener {
                reply: writer.clone(),
                title: title.clone(),
            },
        )));
        Self {
            id,
            origin: cwd.into(),
            template: Default::default(),
            shell: "Extension".into(),
            picked_shell: None,
            title,
            term,
            writer,
            size,
            master: None,
            child: None,
            parser: Arc::new(Mutex::new(Processor::new())),
            virtual_io: Some(Virtual { input }),
            dirty: Arc::new(AtomicBool::new(true)),
            closed: Arc::new(AtomicBool::new(false)),
            exit_code: None,
            interacted: false,
            exit_observed: false,
            exit_reported: false,
            unread_exit: None,
            background_error: false,
            pending_command: None,
            after_command: None,
            wheel_remainder: 0.,
            prompt_rows: 1,
            viewport: None,
            scroll_back: 0,
            stream: Default::default(),
            submitted_from: None,
            dialect: String::new(),
            prompt: Default::default(),
            hooks: None,
            _notifications: mpsc::channel().1,
        }
    }
    // The PTY reader can block forever after DECSET 2026. Check VTE's
    // current deadline on the existing maintenance tick, never a stale timer.
    pub(crate) fn poll_output(&self, now: std::time::Instant) -> bool {
        if let Ok(mut parser) = self.parser.try_lock()
            && parser
                .sync_timeout()
                .sync_timeout()
                .is_some_and(|deadline| now >= deadline)
            && let Ok(mut term) = self.term.try_lock()
        {
            parser.stop_sync(&mut *term);
            self.dirty.store(true, Ordering::Release);
        }
        self.dirty.swap(false, Ordering::Acquire)
    }

    pub fn virtual_output(&mut self, text: &str) {
        if self.virtual_io.is_some() {
            self.stream.lock().unwrap().progress.feed(text.as_bytes());
            self.parser
                .lock()
                .unwrap()
                .advance(&mut *self.term.lock().unwrap(), text.as_bytes());
            self.dirty.store(true, Ordering::Relaxed);
        }
    }
    pub fn virtual_finish(&mut self, code: u32) {
        if self.virtual_io.is_some() {
            let mut parser = self.parser.lock().unwrap();
            if parser.sync_timeout().sync_timeout().is_some() {
                parser.stop_sync(&mut *self.term.lock().unwrap());
                self.dirty.store(true, Ordering::Release);
            }
            self.exit_code = Some(code);
            self.closed.store(true, Ordering::Relaxed)
        }
    }
    pub fn virtual_info(&self) -> Option<(serde_json::Value, Vec<String>)> {
        let io = self.virtual_io.as_ref()?;
        Some((
            serde_json::json!({"columns":self.size.cols,"rows":self.size.rows}),
            io.input.try_iter().collect(),
        ))
    }
}
#[test]
fn command_echo_resets_inherited_colors_before_erasing_and_printing() {
    let mut t = Terminal::virtual_tab(1, Path::new("."), "task");
    t.virtual_output("\x1b[31;44mold\r\nls\r\n");
    let echo = CommandEcho {
        command: "ls".into(),
        sent: "ls".into(),
        prefix: "/tmp> ".into(),
    };
    let display = echo.replacement(&t.term.lock().unwrap()).unwrap();
    t.virtual_output(&display);
    t.virtual_output("\x1b[32mfile");
    let term = t.term.lock().unwrap();
    let grid = term.grid();
    assert_eq!(grid[Line(0)][Column(0)].fg, Color::Named(NamedColor::Red));
    assert_eq!(grid[Line(1)][Column(0)].c, '/');
    for col in [0, 7, 12] {
        let cell = &grid[Line(1)][Column(col)];
        assert_eq!(cell.fg, Color::Named(NamedColor::Foreground));
        assert_eq!(cell.bg, Color::Named(NamedColor::Background));
    }
    assert_eq!(grid[Line(2)][Column(0)].fg, Color::Named(NamedColor::Green));
}

#[test]
fn virtual_terminal_handles_split_ansi_input_resize_and_exit() {
    let mut t = Terminal::virtual_tab(1, Path::new("."), "task");
    t.virtual_output("\x1b[3");
    t.virtual_output("2mhello");
    assert!(t.snapshot()[0].iter().any(|r| r.text.contains("hello")));
    t.resize(72, 12);
    t.write(b"x").unwrap();
    let (size, input) = t.virtual_info().unwrap();
    assert_eq!(size["columns"], 72);
    assert_eq!(input, ["x"]);
    assert!(t.virtual_info().unwrap().1.is_empty());
    assert!(t.pid().is_none());
    t.virtual_finish(7);
    assert_eq!(t.exit_code(), Some(7));
}

#[test]
fn full_screen_apps_keep_normal_backgrounds_and_bright_foregrounds() {
    let mut t = Terminal::virtual_tab(1, Path::new("."), "mc");
    assert!(!t.command_running());
    t.virtual_output("\x1b[?1049h\x1b[1;33;44mName\x1b[0;30;46mMenu");
    assert!(t.command_running());
    let rows = t.snapshot();
    let title = &rows[0][0];
    let menu = &rows[0][1];
    assert_eq!(title.fg, Color::Named(NamedColor::BrightYellow));
    assert_eq!(title.bg, Color::Named(NamedColor::Blue));
    for light in [true, false] {
        let p = crate::theme::Palette::fallback(light);
        assert!(color(title.bg, &p, p.bg).l < 0.4);
        assert!(color(title.fg, &p, p.fg).l > 0.6);
        assert!(color(menu.bg, &p, p.bg).l > color(menu.fg, &p, p.fg).l);
        assert_eq!(
            color(title.bg, &p, p.bg),
            color(Color::Indexed(4), &p, p.bg)
        );
    }
    t.virtual_output("\x1b[?1049l");
    assert!(!t.command_running());
}

#[test]
fn clear_removes_scrollback_without_sending_input_or_forgetting_commands() {
    let mut t = Terminal::virtual_tab(1, Path::new("."), "test");
    t.resize(10, 3);
    t.prompt.remember("echo first");
    t.virtual_output("first\r\nsecond\r\nthird\r\nlast");
    t.scroll(1);
    t.select((0, 0), true);
    t.select((4, 0), false);
    assert!(t.has_selection());
    t.clear_screen();
    assert!(!t.has_selection());
    assert_eq!(t.term.lock().unwrap().history_size(), 0);
    assert!(t.virtual_info().unwrap().1.is_empty());
    assert_eq!(t.prompt.history("", true).as_deref(), Some("echo first"));
    t.virtual_output("new");
    assert!(t.snapshot()[0][0].text.starts_with("new"));
}

#[test]
fn copy_joins_wrapped_lines_and_preserves_real_line_breaks() {
    let mut t = Terminal::virtual_tab(1, Path::new("."), "test");
    t.resize(5, 5);
    t.virtual_output("abcdef\r\nghi");
    t.select((0, 0), true);
    assert!(!t.has_selection());
    assert_eq!(t.take_selection_text(), None);
    t.select((3, 2), false);
    assert_eq!(t.take_selection_text().as_deref(), Some("abcdef\nghi"));
    assert!(t.virtual_info().unwrap().1.is_empty());
}

#[test]
fn prompt_row_is_available_to_scrollback_without_resizing_the_shell() {
    let mut t = Terminal::virtual_tab(1, Path::new("."), "test");
    t.resize(20, 4);
    t.virtual_output("one\r\ntwo");
    t.scroll(1);
    assert!(!t.display().scrolled);
    assert_eq!(t.snapshot().len(), 2);
    t.virtual_output("\r\nthree\r\nfour\r\nfive");
    assert!(t.snapshot()[0][0].text.starts_with("three"));
    t.scroll(1);
    let view = t.display();
    assert!(view.scrolled);
    assert_eq!(view.rows.len(), 4);
    assert!(view.rows[0][0].text.starts_with("two"));
    assert_eq!(t.size.rows, 4);
    t.select((0, 3), true);
    t.select((4, 3), false);
    assert_eq!(t.take_selection_text().as_deref(), Some("five"));
    t.scroll(100);
    assert!(t.snapshot()[0][0].text.starts_with("one"));
    t.scroll_to_bottom();
    assert!(!t.display().scrolled);
    assert_eq!(t.snapshot().len(), 3);
    t.prompt_rows = 3;
    assert_eq!(t.snapshot().len(), 1);
    t.prompt_rows = 1;
    t.stream.lock().unwrap().running = true;
    let running = t.display();
    assert!(!running.reserve_prompt);
    assert_eq!(running.rows.len(), 4);
    t.scroll(1);
    assert_eq!(t.snapshot().len(), 4);
    t.scroll_to_bottom();
    t.stream.lock().unwrap().running = false;
    assert!(t.display().reserve_prompt);
    assert_eq!(t.snapshot().len(), 3);
    assert_eq!(t.size.rows, 4);
}

#[test]
fn idle_prompt_replaces_empty_cursor_row_but_preserves_output_and_full_screen_grid() {
    let mut t = Terminal::virtual_tab(1, Path::new("."), "test");
    t.resize(20, 5);
    t.virtual_output("one\r\n\r\n");
    assert_eq!(
        t.viewport_rows(&t.term.lock().unwrap(), true, true).count,
        2
    );
    t.virtual_output("three\x1b[H");
    assert_eq!(
        t.viewport_rows(&t.term.lock().unwrap(), true, true).count,
        3
    );
    t.virtual_output("\x1b[?1049hmenu");
    let view = t.display();
    assert!(view.fixed && !view.scrolled);
    assert_eq!(view.rows.len(), 5);
    assert!(view.rows[0][0].text.starts_with("menu"));
}

#[test]
fn cursor_uses_grid_columns_and_respects_terminal_visibility() {
    let mut t = Terminal::virtual_tab(1, Path::new("."), "test");
    t.resize(20, 5);
    t.virtual_output("\x1b[?1049hé界\x1b[1;2H");
    let cursor = |t: &Terminal| t.display().rows.iter().flatten().find_map(|run| run.cursor);
    assert_eq!(cursor(&t), Some((1, 2)));
    t.virtual_output("\x1b[?25l");
    assert_eq!(cursor(&t), None);
    t.virtual_output("\x1b[?25h\x1b[1;4H");
    assert_eq!(cursor(&t), Some((3, 1)));
}

#[test]
fn selection_tracks_visible_rows() {
    let mut t = Terminal::virtual_tab(1, Path::new("."), "test");
    t.virtual_output("first\r\nsecond\r\nthird");
    t.viewport = Some(3);
    for (a, b) in [(0, 6), (6, 0)] {
        t.select((a, 0), true);
        t.select((b, 0), false);
        assert!(t.snapshot()[0][0].selected);
        assert!(t.has_selection());
        assert_eq!(t.take_selection_text().as_deref(), Some("second"));
        assert!(!t.has_selection());
        assert_eq!(t.take_selection_text(), None);
    }
    t.scroll(1);
    t.select((0, 0), true);
    t.select((5, 0), false);
    assert_eq!(t.take_selection_text().as_deref(), Some("first"));
}
#[cfg(windows)]
#[test]
fn powershell_vertical_resize() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let mut t = Terminal::launch(
        1,
        dir.path(),
        &serde_json::json!({"shell":"powershell.exe"}),
        &[],
        None,
        true,
        true,
    )
    .unwrap();
    t.resize(120, 20);
    let wait = |test: &dyn Fn() -> bool| {
        let end = Instant::now() + Duration::from_secs(15);
        while !test() {
            assert!(Instant::now() < end, "PowerShell timed out");
            std::thread::sleep(Duration::from_millis(30));
        }
    };
    wait(&|| t.prompt_directory().is_some());
    let title = t.tab_title();
    assert_eq!(
        Path::new(&title).canonicalize().unwrap(),
        dir.path().canonicalize().unwrap()
    );
    let sub = dir.path().join("Far folder's [test]");
    std::fs::create_dir(&sub).unwrap();
    let cmd = "1..10; Start-Sleep 3";
    t.submit(&sub, cmd).unwrap();
    let screen = |t: &Terminal| {
        t.snapshot()
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|r| r.text)
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    wait(&|| t.tab_title() == cmd && screen(&t).contains("\n10\n"));
    let before = screen(&t);
    assert!(before.contains("> 1..10; Start-Sleep 3"), "{before}");
    t.resize(120, 3);
    assert!(screen(&t).contains("10"));
    t.resize(120, 20);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(screen(&t), before);
    wait(&|| t.prompt_directory().is_some());
    assert_eq!(
        Path::new(&t.tab_title()).canonicalize().unwrap(),
        sub.canonicalize().unwrap()
    );
    // A native executable must inherit the requested working directory.
    t.submit(
        dir.path(),
        r#"& "$env:SystemRoot\System32\cmd.exe" /d /c "echo ok>launched.txt""#,
    )
    .unwrap();
    wait(&|| t.prompt_directory().is_some());
    assert!(dir.path().join("launched.txt").is_file());
    t.submit(&dir.path().join("missing"), "New-Item wrong-directory.txt")
        .unwrap();
    wait(&|| t.prompt_directory().is_some());
    assert!(!dir.path().join("wrong-directory.txt").exists());
    assert!(!screen(&t).contains("Set-Location"));
    assert!(!t.shell_events().1.iter().any(|event| {
        event["line"]
            .as_str()
            .is_some_and(|line| line.contains("Set-Location"))
    }));
}

#[test]
fn queued_command_waits_for_ready_and_cancels_on_input() {
    for interrupt in [false, true] {
        let mut t = Terminal::virtual_tab(1, Path::new("."), "shell");
        t.stream.lock().unwrap().integrated = true;
        t.submit(Path::new("."), "echo ready").unwrap();
        assert!(t.command_running());
        assert!(!t.poll_pending_command().unwrap());
        if interrupt {
            t.write(b"x").unwrap();
        }
        {
            let mut stream = t.stream.lock().unwrap();
            stream.cwd = Some(".".into());
            stream.ready = true;
        }
        assert!(!t.accepts_command());
        if interrupt {
            assert!(t.poll_pending_command().is_err());
            assert_eq!(t.virtual_info().unwrap().1, ["x"]);
        } else {
            assert!(t.poll_pending_command().unwrap());
            assert!(
                t.virtual_info()
                    .unwrap()
                    .1
                    .join("")
                    .starts_with("echo ready")
            );
        }
        assert!(!t.poll_pending_command().unwrap());
    }
}

#[test]
fn waiting_command_stays_with_shell_until_next_prompt() {
    let mut t = Terminal::virtual_tab(1, Path::new("."), "shell");
    assert!(!t.can_wait());
    {
        let mut stream = t.stream.lock().unwrap();
        stream.integrated = true;
        stream.running = true;
        stream.cwd = Some(".".into());
    }
    t.interacted = true;
    t.run_when_ready("work".into(), "echo next".into()).unwrap();
    assert!(
        t.run_when_ready("other".into(), "overwrite".into())
            .is_err()
    );
    assert!(t.take_ready_command().unwrap().is_none());
    t.stream.lock().unwrap().running = false;
    assert!(t.command_running());
    assert!(t.take_ready_command().unwrap().is_none());
    assert!(t.virtual_info().unwrap().1.is_empty());
    t.stream.lock().unwrap().ready = true;
    assert_eq!(
        t.take_ready_command().unwrap(),
        Some(("work".into(), "echo next".into()))
    );
    assert!(t.take_ready_command().unwrap().is_none());
    t.run_when_ready(".".into(), "never".into()).unwrap();
    t.closed.store(true, Ordering::Relaxed);
    assert!(t.take_ready_command().is_err());
    assert!(t.take_ready_command().unwrap().is_none());
}

#[test]
fn synchronized_output_obeys_current_deadline_and_eof() {
    let mut t = Terminal::virtual_tab(1, Path::new("."), "sync");
    let line = |t: &Terminal| {
        t.snapshot()[0]
            .iter()
            .map(|run| run.text.as_str())
            .collect::<String>()
            .trim_end()
            .to_string()
    };
    let deadline = |t: &Terminal| {
        t.parser
            .lock()
            .unwrap()
            .sync_timeout()
            .sync_timeout()
            .unwrap()
    };
    t.virtual_output("a\x1b[?20");
    t.virtual_output("26hb");
    let first = deadline(&t);
    assert_eq!(line(&t), "a");
    t.virtual_output("\x1b[?2026lc");
    assert_eq!(line(&t), "abc");
    t.virtual_output("\x1b[?2026hd");
    let second = deadline(&t);
    t.poll_output(first.min(second - std::time::Duration::from_nanos(1)));
    assert_eq!(line(&t), "abc");
    assert!(t.poll_output(second));
    assert!(!t.poll_output(second));
    assert_eq!(line(&t), "abcd");
    t.virtual_output("\x1b[?2026he");
    t.virtual_finish(0);
    assert_eq!(line(&t), "abcde");
}
