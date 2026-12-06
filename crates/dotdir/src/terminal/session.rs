// Persist rendered content only. Never send historical output, input, or
// extension launch options to a new PTY.
use super::*;
use alacritty_terminal::index::{Column, Line};
use serde::{Deserialize, Serialize};
use std::{fmt::Write as _, path::PathBuf};

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Sessions {
    pub active: usize,
    pub tabs: Vec<Saved>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Saved {
    pub cwd: PathBuf,
    #[serde(default)]
    pub picked_shell: Option<String>,
    pub draft: String,
    history: Vec<String>,
    output: Vec<Run>,
}

#[derive(Serialize, Deserialize)]
struct Run {
    fg: Color,
    bg: Color,
    flags: u16,
    text: String,
}

fn color_code(out: &mut String, color: Color, base: u8) {
    match color {
        Color::Named(n) if (n as usize) < 16 => {
            let i = n as u8;
            write!(out, ";{}", base + i % 8 + if i >= 8 { 60 } else { 0 }).unwrap();
        }
        Color::Indexed(i) => write!(out, ";{};5;{i}", base + 8).unwrap(),
        Color::Spec(rgb) => write!(out, ";{};2;{};{};{}", base + 8, rgb.r, rgb.g, rgb.b).unwrap(),
        _ => (),
    }
}

const DIVIDER: &str = "--- Previous session ended ---";

impl Saved {
    pub(super) fn restore(&self, term: &mut Term<Listener>) -> completion::Prompt {
        let mut prompt = completion::Prompt::default();
        for line in &self.history {
            if !line
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
            {
                prompt.remember(line);
            }
        }
        prompt.draft = self.draft.clone();
        // Generate only SGR and line breaks, even for a modified database.
        let mut parser: Processor = Processor::new();
        let mut out = String::new();
        for (index, run) in self.output.iter().enumerate() {
            out.clear();
            out.push_str("\x1b[0");
            for (flag, code) in [
                (Flags::BOLD, 1),
                (Flags::DIM, 2),
                (Flags::ITALIC, 3),
                (Flags::UNDERLINE, 4),
                (Flags::INVERSE, 7),
                (Flags::STRIKEOUT, 9),
            ] {
                if run.flags & flag.bits() != 0 {
                    write!(out, ";{code}").unwrap();
                }
            }
            color_code(&mut out, run.fg, 30);
            color_code(&mut out, run.bg, 40);
            out.push('m');
            // The previous restore wrote its divider into the grid. Replace
            // trailing copies with one fresh divider, keeping earlier sessions.
            let mut text = run.text.as_str();
            if index + 1 == self.output.len() {
                while let Some(prefix) = text
                    .strip_suffix('\n')
                    .and_then(|s| s.strip_suffix(DIVIDER))
                {
                    if !prefix.is_empty() && !prefix.ends_with('\n') {
                        break;
                    }
                    text = prefix;
                }
            }
            for c in text.chars() {
                if c == '\n' {
                    out.push_str("\r\n")
                } else if !c.is_control() {
                    out.push(c)
                }
            }
            parser.advance(term, out.as_bytes());
        }
        if !self.output.is_empty() {
            parser.advance(term, format!("\x1b[0m{DIVIDER}\r\n").as_bytes());
        }
        prompt
    }
}

fn rendered(term: &Term<Listener>) -> Vec<Run> {
    let grid = term.grid();
    let mut runs = Vec::<Run>::new();
    let mut breaks = 0;
    for y in -(term.history_size() as i32)..term.screen_lines() as i32 {
        let row = &grid[Line(y)];
        let wrap = row[term.last_column()].flags.contains(Flags::WRAPLINE);
        let width = if wrap {
            term.columns()
        } else {
            (0..term.columns())
                .rev()
                .find(|&x| {
                    let c = &row[Column(x)];
                    c.c != ' '
                        || c.bg != Color::Named(NamedColor::Background)
                        || c.flags.contains(Flags::INVERSE)
                })
                .map_or(0, |x| x + 1)
        };
        for x in 0..width {
            let c = &row[Column(x)];
            if c.flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let flags = (c.flags
                & (Flags::BOLD
                    | Flags::DIM
                    | Flags::ITALIC
                    | Flags::UNDERLINE
                    | Flags::INVERSE
                    | Flags::STRIKEOUT))
                .bits();
            if !runs
                .last()
                .is_some_and(|r| (r.fg, r.bg, r.flags) == (c.fg, c.bg, flags))
            {
                runs.push(Run {
                    fg: c.fg,
                    bg: c.bg,
                    flags,
                    text: String::new(),
                });
            }
            let text = &mut runs.last_mut().unwrap().text;
            for _ in 0..breaks {
                text.push('\n')
            }
            breaks = 0;
            if c.flags.contains(Flags::HIDDEN) {
                text.push(' ')
            } else {
                text.push(c.c);
                if let Some(extra) = c.zerowidth() {
                    text.extend(extra)
                }
            }
        }
        if !wrap {
            breaks += 1
        }
    }
    if let Some(last) = runs.last_mut() {
        last.text.push('\n')
    }
    runs
}

impl Terminal {
    pub(crate) fn save_shell(&self) -> Saved {
        let cwd = self
            .stream
            .lock()
            .unwrap()
            .cwd
            .as_ref()
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| self.origin.clone());
        let mut term = self.term.lock().unwrap();
        let output = if term.mode().contains(TermMode::ALT_SCREEN) {
            // Alacritty exposes only the active grid. Preserve the full-screen
            // app if saving fails and we stay open (swap_alt clears it on entry).
            let alt = term.grid().clone();
            let selection = term.selection.clone();
            term.swap_alt();
            let output = rendered(&term);
            term.swap_alt();
            *term.grid_mut() = alt;
            term.selection = selection;
            output
        } else {
            rendered(&term)
        };
        Saved {
            picked_shell: self.picked_shell.clone(),
            cwd,
            output,
            draft: self.prompt.draft.clone(),
            history: self.prompt.history.iter().cloned().collect(),
        }
    }

    pub(crate) fn pending_on_exit(&self) -> bool {
        if self.closed.load(Ordering::Relaxed) {
            return false;
        }
        if self.command_running() || self.stream.lock().unwrap().echo.is_some() {
            return true;
        }
        #[cfg(unix)]
        if let Some(group) = self.master.as_ref().and_then(|m| m.process_group_leader()) {
            return self.pid().is_some_and(|pid| pid != group as u32);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab() -> Terminal {
        Terminal::virtual_tab(1, Path::new("."), "test")
    }

    #[test]
    fn session_round_trip_keeps_scrollback_colors_history_and_active_tab() {
        let mut t = tab();
        t.resize(24, 5);
        t.virtual_output("\x1b[31mfirst café 界\x1b[0m\r\n");
        for i in 0..40 {
            t.virtual_output(&format!("row {i}\r\n"));
        }
        t.picked_shell = Some("/opt/bin/fish".into());
        t.prompt.remember("echo saved\necho again");
        t.prompt.draft = "unfinished\nsecond".into();
        t.stream.lock().unwrap().cwd = Some(
            std::env::current_dir()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
        );
        let db = crate::state_db::StateDb::temporary().unwrap();
        db.save_terminals(
            12,
            &Sessions {
                active: 1,
                tabs: vec![tab().save_shell(), t.save_shell()],
            },
        )
        .unwrap();
        assert!(db.load_terminals(11).unwrap().tabs.is_empty());
        let saved = db.load_terminals(12).unwrap();
        assert_eq!(saved.active, 1);
        db.remove_window(12).unwrap();
        assert!(db.load_terminals(12).unwrap().tabs.is_empty());
        let second = &saved.tabs[1];
        assert_eq!(second.cwd, std::env::current_dir().unwrap());
        assert_eq!(second.picked_shell, t.picked_shell);
        let mut next = tab();
        next.prompt = second.restore(&mut next.term.lock().unwrap());
        assert_eq!(next.prompt.draft, "unfinished\nsecond");
        assert_eq!(
            next.prompt.history("", true).as_deref(),
            Some("echo saved\necho again")
        );
        let output = next.save_shell().output;
        assert_eq!(output[0].fg, Color::Named(NamedColor::Red));
        assert!(output[0].text.contains("first café 界"));
        assert!(output.iter().any(|r| r.text.contains("row 39")));
        assert!(next.virtual_info().unwrap().1.is_empty());
    }

    #[test]
    fn idle_restarts_share_one_divider_until_new_output_arrives() {
        let restore = |t: &Terminal| {
            let next = tab();
            t.save_shell().restore(&mut next.term.lock().unwrap());
            next
        };
        let transcript = |t: &Terminal| {
            t.save_shell()
                .output
                .into_iter()
                .map(|r| r.text)
                .collect::<String>()
        };
        let mut t = restore(&tab());
        assert!(transcript(&t).is_empty());
        t.virtual_output(&format!("first\r\n{DIVIDER}\r\n{DIVIDER}\r\n"));
        let mut next = restore(&restore(&t));
        assert_eq!(transcript(&next), format!("first\n{DIVIDER}\n"));
        next.virtual_output("\x1b[31msecond\x1b[0m\r\n");
        assert_eq!(
            transcript(&restore(&restore(&next))),
            format!("first\n{DIVIDER}\nsecond\n{DIVIDER}\n")
        );
    }

    #[test]
    fn full_screen_exit_keeps_normal_history_and_warns() {
        let mut t = tab();
        assert!(!t.pending_on_exit());
        t.virtual_output("normal\r\n\x1b[?1049hfullscreen");
        assert!(t.pending_on_exit());
        let saved = t.save_shell();
        assert!(saved.output[0].text.contains("normal"));
        assert!(!saved.output[0].text.contains("fullscreen"));
        assert!(
            t.snapshot()
                .iter()
                .flatten()
                .any(|r| r.text.contains("fullscreen"))
        );
        t.virtual_output("\x1b[?1049l");
        assert!(!t.pending_on_exit());
        t.stream.lock().unwrap().running = true;
        assert!(t.pending_on_exit());
        t.closed.store(true, Ordering::Relaxed);
        assert!(!t.pending_on_exit());
    }

    #[test]
    fn restored_output_cannot_query_the_terminal_or_start_commands() {
        let mut t = tab();
        t.virtual_output("ordinary text");
        let mut saved = t.save_shell();
        saved.output[0].text = "\x1b[6n\x1b]2;forged title\x07\r".into();
        let next = tab();
        saved.restore(&mut next.term.lock().unwrap());
        assert!(next.virtual_info().unwrap().1.is_empty());
        assert_ne!(*next.title.lock().unwrap(), "forged title");
    }
}
