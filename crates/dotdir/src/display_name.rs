//! Shows file names without letting their characters misrepresent them.
//!
//! A name such as `invoice\u{202E}fdp.exe` renders as `invoiceexe.pdf`, and
//! invisible or control characters can make two different names look the same
//! or fake extra rows. Names shown in the interface pass through
//! [`display_name`], which replaces such characters with visible escapes, and
//! [`name_warning`] explains why a name was flagged.
use std::{borrow::Cow, fmt::Write};

/// Why a name needs the user's attention, or `None` for an ordinary name.
pub(crate) fn name_warning(name: &str) -> Option<&'static str> {
    let chars: Vec<char> = name.chars().collect();
    let mut reorders = false;
    let mut hidden = false;
    let mut control = false;
    for (index, &c) in chars.iter().enumerate() {
        if is_control(c) {
            control = true;
        } else if is_bidi_control(c) {
            reorders = true;
        } else if is_hidden(
            c,
            index.checked_sub(1).map(|i| chars[i]),
            chars.get(index + 1).copied(),
        ) {
            hidden = true;
        }
    }
    if reorders {
        Some(tr_static!(
            "display-name-name-warning-name-contains-characters-that-reverse-the"
        ))
    } else if control {
        Some(tr_static!(
            "display-name-name-warning-name-contains-control-characters"
        ))
    } else if hidden {
        Some(tr_static!(
            "display-name-name-warning-name-contains-invisible-characters"
        ))
    } else if name.contains('\u{FFFD}') {
        Some(tr_static!(
            "display-name-name-warning-name-is-not-valid-unicode-some"
        ))
    } else {
        None
    }
}

/// The name as it should be shown: characters that reorder text, are
/// invisible, or are control codes become visible escapes.
pub(crate) fn display_name(name: &str) -> Cow<'_, str> {
    escape(name, true)
}

/// Generic interface labels may contain line breaks and tabs, but never
/// characters that reorder or hide text.
pub(crate) fn sanitize_label(label: &str) -> Cow<'_, str> {
    escape(label, false)
}

fn escape(value: &str, names: bool) -> Cow<'_, str> {
    let chars: Vec<char> = value.chars().collect();
    let needs = |index: usize| {
        let c = chars[index];
        (is_control(c) && (names || !matches!(c, '\n' | '\t' | '\r')))
            || is_bidi_control(c)
            || is_hidden(
                c,
                index.checked_sub(1).map(|i| chars[i]),
                chars.get(index + 1).copied(),
            )
    };
    if !(0..chars.len()).any(needs) {
        return Cow::Borrowed(value);
    }
    let mut escaped = String::with_capacity(value.len() + 16);
    for (index, &c) in chars.iter().enumerate() {
        if !needs(index) {
            escaped.push(c);
        } else if (c as u32) < 0x20 {
            // Unicode control pictures: U+2400 SYMBOL FOR NULL and onwards.
            escaped.push(char::from_u32(0x2400 + c as u32).unwrap_or('\u{FFFD}'));
        } else if c == '\u{7F}' {
            escaped.push('\u{2421}');
        } else {
            let _ = write!(escaped, "\u{27E8}U+{:04X}\u{27E9}", c as u32);
        }
    }
    Cow::Owned(escaped)
}

fn is_control(c: char) -> bool {
    c.is_control()
}

/// Explicit directional formatting characters (UAX #9).
fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// Default-ignorable and blank-looking characters that are invisible in
/// most fonts. Joiners and variation selectors stay visible-as-is where a
/// legitimate script or emoji sequence needs them.
fn is_hidden(c: char, previous: Option<char>, next: Option<char>) -> bool {
    match c {
        // Zero width non-joiner shapes Arabic-script and Indic text.
        '\u{200C}' => !(previous.is_some_and(joins_script) && next.is_some_and(joins_script)),
        // Zero width joiner and emoji presentation selectors join emoji.
        '\u{200D}' => {
            !((previous
                .is_some_and(|c| is_pictographic(c) || c == char::from_u32(0xfe0f).unwrap())
                && next.is_some_and(is_pictographic))
                || (previous.is_some_and(joins_script) && next.is_some_and(joins_script)))
        }
        '\u{FE0E}' | '\u{FE0F}' => !previous.is_some_and(is_pictographic),
        '\u{00AD}'
        | '\u{034F}'
        | '\u{115F}'
        | '\u{1160}'
        | '\u{17B4}'
        | '\u{17B5}'
        | '\u{180B}'..='\u{180F}'
        | '\u{200B}'
        | '\u{2028}'
        | '\u{2029}'
        | '\u{2060}'..='\u{2064}'
        | '\u{206A}'..='\u{206F}'
        | '\u{3164}'
        | '\u{FE00}'..='\u{FE0D}'
        | '\u{FEFF}'
        | '\u{FFA0}'
        | '\u{FFF0}'..='\u{FFF8}'
        | '\u{1BCA0}'..='\u{1BCA3}'
        | '\u{1D173}'..='\u{1D17A}'
        | '\u{E0000}'..='\u{E0FFF}' => true,
        _ => false,
    }
}

fn joins_script(c: char) -> bool {
    matches!(c, '\u{0600}'..='\u{06FF}' | '\u{0750}'..='\u{077F}' | '\u{0900}'..='\u{0DFF}')
}

fn is_pictographic(c: char) -> bool {
    matches!(c, '\u{2190}'..='\u{2BFF}' | '\u{1F000}'..='\u{1FAFF}')
}

/// Extensions the operating system runs, installs, or follows as a link when
/// a file is opened. Checked on every platform: such files are often meant
/// for another system and copied across.
const LAUNCHABLE: &[&str] = &[
    // Windows programs, installers, scripts, shortcuts and control panels.
    "exe",
    "com",
    "bat",
    "cmd",
    "scr",
    "pif",
    "msi",
    "msp",
    "msix",
    "msixbundle",
    "appx",
    "appxbundle",
    "appinstaller",
    "lnk",
    "url",
    "website",
    "scf",
    "js",
    "jse",
    "vb",
    "vbs",
    "vbe",
    "wsf",
    "wsh",
    "wsc",
    "ps1",
    "psm1",
    "hta",
    "cpl",
    "reg",
    "appref-ms",
    "application",
    "msc",
    "inf",
    "gadget",
    "settingcontent-ms",
    "library-ms",
    "search-ms",
    "searchconnector-ms",
    "diagcab",
    "xll",
    "iqy",
    "slk",
    "chm",
    "hlp",
    "ins",
    "isp",
    "py",
    "pyw",
    "jar",
    // macOS scripts, installers and link files.
    "command",
    "tool",
    "terminal",
    "workflow",
    "action",
    "pkg",
    "mpkg",
    "scpt",
    "scptd",
    "applescript",
    "fileloc",
    "inetloc",
    "webloc",
    // Linux launchers and self-running packages.
    "sh",
    "bash",
    "zsh",
    "csh",
    "ksh",
    "desktop",
    "run",
    "appimage",
    "bin",
];

/// Why opening a file with the system handler could run code, or `None`
/// when it opens as a document. `mode` holds Unix permission bits.
pub(crate) fn launch_risk(name: &str, mode: u32) -> Option<String> {
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .filter(|extension| !extension.is_empty());
    if let Some(extension) = extension
        .as_deref()
        .filter(|extension| LAUNCHABLE.contains(extension))
    {
        return Some(crate::tr!(
            "display-name-launch-risk-its-real-file-type-is",
            extension = extension.to_string()
        ));
    }
    if cfg!(unix) && mode & 0o111 != 0 {
        return Some(tr_static!("display-name-launch-risk-it-is-marked-as-executable-so").into());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn right_to_left_override_is_escaped_and_flagged() {
        let name = "invoice\u{202E}fdp.exe";
        assert_eq!(display_name(name), "invoice\u{27E8}U+202E\u{27E9}fdp.exe");
        assert!(name_warning(name).is_some());
    }

    #[test]
    fn control_characters_become_control_pictures() {
        assert_eq!(display_name("a\nb\u{1b}[2J"), "a\u{240A}b\u{241B}[2J");
        assert_eq!(sanitize_label("line\nnext"), "line\nnext");
        assert_eq!(sanitize_label("x\u{2066}y"), "x\u{27E8}U+2066\u{27E9}y");
    }

    #[test]
    fn invisible_characters_are_shown() {
        let name = "re\u{200B}port.txt";
        assert_eq!(display_name(name), "re\u{27E8}U+200B\u{27E9}port.txt");
        assert_eq!(
            name_warning(name),
            Some(tr_static!(
                "display-name-name-warning-name-contains-invisible-characters"
            ))
        );
    }

    #[test]
    fn ordinary_names_are_untouched() {
        for name in [
            "report.pdf",
            "Отчёт.docx",
            "Солнце.txt",
            "Ήλιος.txt",
            "ПроектBeta.txt",
            "Δvalue.rs",
            "Отчёт v2.pdf",
            "日本語.txt",
            "فارسی\u{200C}ها.txt",
            "👨\u{200D}👩.png",
        ] {
            assert!(matches!(display_name(name), Cow::Borrowed(_)), "{name}");
            assert_eq!(name_warning(name), None, "{name}");
        }
    }

    #[test]
    fn lossy_names_are_flagged() {
        assert!(name_warning("bad\u{FFFD}.txt").is_some());
    }

    #[test]
    fn launchable_files_need_confirmation() {
        assert!(launch_risk("invoice\u{202E}fdp.exe", 0o644).is_some());
        assert!(launch_risk("Setup.MSI", 0o644).is_some());
        assert!(launch_risk("notes.pdf", 0o644).is_none());
        assert_eq!(launch_risk("tool", 0o755).is_some(), cfg!(unix));
    }
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct UnicodePolicy {
    disabled: bool,
    allowed: String,
}

impl UnicodePolicy {
    pub(crate) fn new(settings: &serde_json::Map<String, serde_json::Value>, scope: &str) -> Self {
        let policy = settings
            .get("dotdir.unicodeWarnings")
            .and_then(|v| v.get(scope));
        Self {
            disabled: policy.is_some_and(|v| v == false),
            allowed: policy
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned(),
        }
    }
    pub(crate) fn warnings(&self, text: &str, limit: usize) -> Vec<(usize, char, &'static str)> {
        use unicode_script::{Script, UnicodeScript};
        let mut out = Vec::new();
        if self.disabled || text.is_ascii() || limit == 0 {
            return out;
        }
        let mut prev = None;
        let mut chars = text.char_indices().peekable();
        let mut word = false;
        let mut latin = false;
        while let Some((i, c)) = chars.next() {
            if c.is_alphabetic() {
                if !word {
                    latin = text[i..]
                        .chars()
                        .take_while(|x| x.is_alphabetic())
                        .any(|x| x.script() == Script::Latin);
                }
                word = true;
            } else {
                word = false;
                latin = false;
            }
            let next = chars.peek().map(|p| p.1);
            let hidden = is_hidden(c, prev, next);
            prev = Some(c);
            if self.allowed.contains(c) {
                continue;
            }
            let reason = if is_bidi_control(c) {
                tr_static!("unicode-bidi")
            } else if hidden || (c.is_control() && !matches!(c, '\r' | '\n' | '\t')) {
                tr_static!("unicode-hidden")
            } else if latin && "АВЕКМНОРСТХУаеорсухіјѕӏΑΒΕΖΗΙΚΜΝΟΡΤΥΧοικνρτχ".contains(c)
            {
                tr_static!("unicode-mixed")
            } else {
                continue;
            };
            out.push((i, c, reason));
            if out.len() == limit {
                break;
            }
        }
        out
    }
}
pub(crate) fn detail(c: char, reason: &str) -> String {
    let name = unicode_names2::name(c)
        .map(|n| n.to_string())
        .unwrap_or_default();
    format!("U+{:04X} {name} — {reason}", c as u32)
}
#[test]
fn unicode_context_and_scopes() {
    let raw = "pаy.txt";
    let policy = UnicodePolicy::default();
    assert_eq!(policy.warnings(raw, 1)[0].0, 1);
    assert_eq!(display_name(raw), raw);
    for safe in [
        "Москва.txt",
        "中文.rs",
        "مرحبا",
        "می‌روم",
        "e\u{301}",
        "👩🏿‍💻",
        "🏳️‍🌈",
    ] {
        assert!(policy.warnings(safe, 10).is_empty(), "{safe}");
    }
    let config = serde_json::json!({"dotdir.unicodeWarnings":{"editor":"а","files":false}});
    let settings = config.as_object().unwrap();
    assert!(
        UnicodePolicy::new(settings, "editor")
            .warnings(raw, 1)
            .is_empty()
    );
    assert!(
        UnicodePolicy::new(settings, "files")
            .warnings("a\u{202e}", 1)
            .is_empty()
    );
    let w = policy.warnings("a\u{202e}\u{200b}", 2);
    assert_eq!(w.len(), 2);
    assert!(detail(w[0].1, w[0].2).contains("RIGHT-TO-LEFT OVERRIDE"));
}
