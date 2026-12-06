use super::{TermMode, Terminal};
use gpui_kit::Keystroke;

impl Terminal {
    // Trackpads often deliver several small deltas per row.
    pub fn wheel_lines(&mut self, delta: f32) -> i32 {
        self.wheel_remainder += delta;
        let lines = self.wheel_remainder.trunc();
        self.wheel_remainder -= lines;
        lines as i32
    }

    pub fn key_sequence(&self, stroke: &Keystroke) -> Option<String> {
        let mode = *self.term.lock().unwrap().mode();
        let m = stroke.modifiers;
        let key = stroke.key.as_str();
        if m.platform {
            return None;
        }
        let modifier = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.control as u8;
        let cursor = match key {
            "up" => "A",
            "down" => "B",
            "right" => "C",
            "left" => "D",
            "home" => "H",
            "end" => "F",
            _ => "",
        };
        if !cursor.is_empty() {
            return Some(if modifier != 1 {
                format!("\x1b[1;{modifier}{cursor}")
            } else if mode.contains(TermMode::APP_CURSOR) {
                format!("\x1bO{cursor}")
            } else {
                format!("\x1b[{cursor}")
            });
        }
        if mode.contains(TermMode::ALT_SCREEN)
            && let Some(n) = key
                .strip_prefix('f')
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|n| (1..=12).contains(n))
        {
            return Some(if n <= 4 {
                let suffix = ['P', 'Q', 'R', 'S'][n - 1];
                if modifier == 1 {
                    format!("\x1bO{suffix}")
                } else {
                    format!("\x1b[1;{modifier}{suffix}")
                }
            } else {
                let code = [15, 17, 18, 19, 20, 21, 23, 24][n - 5];
                if modifier == 1 {
                    format!("\x1b[{code}~")
                } else {
                    format!("\x1b[{code};{modifier}~")
                }
            });
        }
        let text = match key {
            "enter" => "\r".into(),
            "backspace" => "\x7f".into(),
            "tab" if m.shift => "\x1b[Z".into(),
            "tab" => "\t".into(),
            "escape" => "\x1b".into(),
            "insert" => "\x1b[2~".into(),
            "delete" => "\x1b[3~".into(),
            "pageup" => "\x1b[5~".into(),
            "pagedown" => "\x1b[6~".into(),
            k if m.control && k.len() == 1 => char::from(k.as_bytes()[0] & 31).to_string(),
            _ => stroke.key_char.clone().filter(|s| !s.is_empty())?,
        };
        Some(if m.alt { format!("\x1b{text}") } else { text })
    }

    pub fn tracks_mouse(&self) -> bool {
        self.term
            .lock()
            .unwrap()
            .mode()
            .intersects(TermMode::MOUSE_MODE)
    }

    // Coordinates are zero-based in the grid. Both xterm protocols use one-based cells.
    pub fn report_mouse(
        &mut self,
        code: u8,
        release: bool,
        x: usize,
        y: usize,
    ) -> anyhow::Result<()> {
        let mode = *self.term.lock().unwrap().mode();
        if !mode.intersects(TermMode::MOUSE_MODE) || x >= self.size.cols || y >= self.size.rows {
            return Ok(());
        }
        if code & 32 != 0
            && !mode.contains(TermMode::MOUSE_MOTION)
            && (code & 3 == 3 || !mode.contains(TermMode::MOUSE_DRAG))
        {
            return Ok(());
        }
        if mode.contains(TermMode::SGR_MOUSE) {
            let end = if release { 'm' } else { 'M' };
            return self.write(format!("\x1b[<{code};{};{}{end}", x + 1, y + 1).as_bytes());
        }
        let utf8 = mode.contains(TermMode::UTF8_MOUSE);
        let limit = if utf8 { 2015 } else { 223 };
        if x >= limit || y >= limit {
            return Ok(());
        }
        let mut bytes = b"\x1b[M".to_vec();
        bytes.push(32 + if release { code | 3 } else { code });
        for coord in [x + 33, y + 33] {
            if utf8 {
                bytes.extend_from_slice(
                    char::from_u32(coord as u32)
                        .unwrap()
                        .encode_utf8(&mut [0; 4])
                        .as_bytes(),
                )
            } else {
                bytes.push(coord as u8)
            }
        }
        self.write(&bytes)
    }
}

#[test]
fn terminal_input_follows_application_modes() {
    let mut t = Terminal::virtual_tab(1, std::path::Path::new("."), "mc");
    assert_eq!(t.wheel_lines(0.5), 0);
    assert_eq!(t.wheel_lines(0.5), 1);
    let key = |t: &Terminal, s: &'static str| t.key_sequence(&Keystroke::parse(s).unwrap());
    assert_eq!(key(&t, "down").unwrap(), "\x1b[B");
    t.report_mouse(0, false, 2, 3).unwrap();
    assert!(t.virtual_info().unwrap().1.is_empty());
    t.virtual_output("\x1b[?1049h\x1b[?1h\x1b[?1000h");
    assert_eq!(key(&t, "down").unwrap(), "\x1bOB");
    assert_eq!(key(&t, "tab").unwrap(), "\t");
    assert_eq!(key(&t, "shift-tab").unwrap(), "\x1b[Z");
    assert_eq!(key(&t, "f10").unwrap(), "\x1b[21~");
    t.report_mouse(0, false, 2, 3).unwrap();
    t.report_mouse(0, true, 2, 3).unwrap();
    t.virtual_output("\x1b[?1006h");
    t.report_mouse(0, false, 2, 3).unwrap();
    t.report_mouse(0, true, 2, 3).unwrap();
    t.report_mouse(65, false, 2, 3).unwrap();
    assert_eq!(
        t.virtual_info().unwrap().1,
        [
            "\x1b[M #$",
            "\x1b[M##$",
            "\x1b[<0;3;4M",
            "\x1b[<0;3;4m",
            "\x1b[<65;3;4M"
        ]
    );
}
