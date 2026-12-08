use super::{Color, integration};
use alacritty_terminal::vte::ansi::Rgb;
use serde_json::Value;
use std::{fmt::Write, path::Path, sync::LazyLock};

const FALLBACK: &str = "{path}>";
pub(crate) fn basename(shell: &str) -> String {
    let name = shell
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).into()
}

#[derive(Default)]
pub(crate) struct Template {
    shell: String,
    dialect: String,
    default: Option<String>,
}

impl Template {
    pub(super) fn new(name: &str, provider: Option<&integration::Provider>) -> Self {
        Self {
            shell: name.into(),
            dialect: provider.map_or(name, |p| &p.startup).into(),
            default: provider.and_then(|p| p.prompt.clone()),
        }
    }

    pub(crate) fn discover(shell: &str, profile: Option<&Path>, enabled: bool) -> Self {
        let name = basename(shell);
        let provider = enabled
            .then(|| integration::provider(&name, profile))
            .flatten();
        Self::new(&name, provider.as_ref())
    }

    #[cfg(test)]
    pub(super) fn render(&self, path: &str, overrides: Option<&Value>) -> Prompt {
        let mut settings = serde_json::Map::new();
        if let Some(v) = overrides {
            settings.insert("dotdir.shellPrompts".into(), v.clone());
        }
        self.configured(
            path,
            &settings,
            &Default::default(),
            None,
            Default::default(),
        )
    }

    pub(crate) fn configured(
        &self,
        path: &str,
        settings: &serde_json::Map<String, Value>,
        presets: &super::presets::Presets,
        repo: Option<&crate::git_client::Snapshot>,
        last: super::variables::LastCommand,
    ) -> Prompt {
        let lookup = |key: &str| {
            [self.shell.as_str(), self.dialect.as_str(), "*"]
                .into_iter()
                .filter_map(|name| settings.get(key)?.get(name)?.as_str())
                .find(|s| !s.trim().is_empty() && s.len() <= 4096)
        };
        let default = self
            .default
            .as_deref()
            .filter(|s| !s.trim().is_empty() && s.len() <= 4096)
            .unwrap_or(FALLBACK);
        let custom = lookup("dotdir.shellPrompts").unwrap_or(default);
        let template = match lookup("dotdir.shellPromptPreset") {
            None | Some("custom") => custom,
            Some("default") => default,
            Some(id) => presets.get(id).unwrap_or(default),
        };
        expand_with(
            template.trim_end(),
            path,
            &self.shell,
            super::variables::Variables {
                repo,
                last,
                now: None,
            },
        )
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Style {
    pub fg: Option<Color>,
    pub bg: Option<Color>,
}

#[derive(Default)]
pub(crate) struct Prompt {
    pub clock_second: Option<i64>,
    pub text: String,
    pub spans: Vec<(std::ops::Range<usize>, Style)>,
}

impl Prompt {
    // Only generated SGR codes reach the emulator. Neither templates nor
    // interpolated paths are interpreted as terminal escapes or shell input.
    pub(super) fn ansi(&self) -> String {
        let mut out = String::new();
        for (range, style) in &self.spans {
            out.push_str("\x1b[0m");
            for (base, color) in [(38, style.fg), (48, style.bg)] {
                match color {
                    Some(Color::Indexed(i)) => write!(out, "\x1b[{base};5;{i}m").unwrap(),
                    Some(Color::Spec(c)) => {
                        write!(out, "\x1b[{base};2;{};{};{}m", c.r, c.g, c.b).unwrap()
                    }
                    _ => {}
                }
            }
            out.push_str(&self.text[range.clone()]);
        }

        out
    }
}

fn color(s: &str) -> Option<Color> {
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() != 6 {
            return None;
        }
        let n = u32::from_str_radix(hex, 16).ok()?;
        return Some(Color::Spec(Rgb {
            r: (n >> 16) as u8,
            g: (n >> 8) as u8,
            b: n as u8,
        }));
    }
    let (offset, name) = s.strip_prefix("bright-").map_or((0, s), |n| (8, n));
    [
        "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
    ]
    .iter()
    .position(|&n| n == name)
    .map(|i| Color::Indexed(offset + i as u8))
}

#[cfg(test)]
fn expand(input: &str, path: &str, shell: &str) -> Prompt {
    expand_with(input, path, shell, Default::default())
}

fn expand_with(
    mut input: &str,
    path: &str,
    shell: &str,
    mut vars: super::variables::Variables<'_>,
) -> Prompt {
    static USER: LazyLock<String> = LazyLock::new(|| {
        std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" })
            .or_else(|_| std::env::var("LOGNAME"))
            .unwrap_or_default()
    });
    static HOST: LazyLock<String> =
        LazyLock::new(|| sysinfo::System::host_name().unwrap_or_default());
    let mut prompt = Prompt::default();
    let mut style = Style::default();
    let mut push = |text: &str, style: Style| {
        if text.is_empty() {
            return;
        }
        let start = prompt.text.len();
        prompt.text.extend(
            crate::display_name::sanitize_label(text)
                .chars()
                .map(|c| if c.is_control() { '�' } else { c }),
        );
        prompt.spans.push((start..prompt.text.len(), style));
    };
    let mut conditions = Vec::new();
    let mut visible = true;
    while let Some((literal, rest)) = input.split_once('{') {
        if visible {
            push(literal, style);
        }
        if let Some(rest) = rest.strip_prefix('{') {
            if visible {
                push("{", style);
            }
            input = rest;
            continue;
        }
        let Some((key, rest)) = rest.split_once('}') else {
            if visible {
                push("{", style);
            }
            input = rest;
            break;
        };
        let raw = &input[literal.len()..input.len() - rest.len()];
        input = rest;
        if let Some(condition) = key.strip_prefix("if:") {
            conditions.push((visible, style));
            visible &= vars.condition(condition);
            continue;
        }
        if key == "else"
            && let Some(&(parent_visible, parent_style)) = conditions.last()
        {
            visible = parent_visible && !visible;
            style = parent_style;
            continue;
        }
        if key == "end"
            && let Some(previous) = conditions.pop()
        {
            (visible, style) = previous;
            continue;
        }
        if !visible {
            continue;
        }
        match key {
            "path" => push(path, style),
            "folder" => push(
                Path::new(path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(path),
                style,
            ),
            "user" => push(&USER, style),
            "host" => push(&HOST, style),
            "shell" => push(shell, style),
            "shortPath" => {
                let relative =
                    dirs::home_dir().and_then(|home| Path::new(path).strip_prefix(home).ok());
                if let Some(rel) = relative {
                    push(
                        Path::new("~")
                            .join(rel)
                            .to_string_lossy()
                            .trim_end_matches(std::path::MAIN_SEPARATOR),
                        style,
                    )
                } else {
                    push(path, style)
                }
            }
            "reset" => style = Style::default(),
            _ => match key.split_once(':') {
                Some((kind @ ("fg" | "bg"), name))
                    if name == "default" || color(name).is_some() =>
                {
                    if kind == "fg" {
                        style.fg = color(name)
                    } else {
                        style.bg = color(name)
                    }
                }
                _ => push(vars.value(key).as_deref().unwrap_or(raw), style),
            },
        }
    }
    if visible {
        push(input, style);
    }
    prompt.clock_second = vars.now.map(|now| now.timestamp());
    // Exactly one unstyled space separates the prompt and editable command.
    push(" ", Style::default());
    prompt
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn executable_then_adapter_then_shared_then_extension() {
        let t = Template::discover(r"C:\Tools\PwSh.EXE", None, true);
        let mut settings = json!({"*":"all", "powershell":"family", "pwsh":"{shell}"});
        assert_eq!(t.render("/", Some(&settings)).text, "pwsh ");
        settings["pwsh"] = "".into();
        assert_eq!(t.render("/", Some(&settings)).text, "family ");
        settings["powershell"] = Value::Null;
        assert_eq!(t.render("/", Some(&settings)).text, "all ");
        assert_eq!(t.render("/", None).text, "PS /> ");
        assert_eq!(
            Template::discover("other", None, true)
                .render("/", None)
                .text,
            "/> "
        );
    }

    #[test]
    fn paths_are_literal_and_cannot_inject_terminal_controls() {
        let p = expand(
            "{folder} {{user} {unknown}",
            "/tmp/{fg:red}\x1b[2J\n",
            "bash",
        );
        assert!(p.text.starts_with("{fg:red}"));
        assert!(p.text.ends_with(" {user} {unknown} "));
        assert!(!p.text.chars().any(char::is_control));
        assert!(!p.ansi().contains("\x1b[2J"));
        assert_eq!(expand("{folder}", "/", "bash").text, "/ ");
        if let Some(home) = dirs::home_dir() {
            assert_eq!(
                expand("{shortPath}", &home.to_string_lossy(), "bash").text,
                "~ "
            );
        }
    }

    #[test]
    fn live_and_transcript_styles_share_unicode_ranges_and_reset_before_input() {
        let p = expand("{fg:cyan}{bg:#123456}{folder}{reset}>", "/tmp/文", "zsh");
        assert_eq!(p.text, "文> ");
        let (range, style) = &p.spans[0];
        assert_eq!(&p.text[range.clone()], "文");
        assert_eq!(style.fg, Some(Color::Indexed(6)));
        assert_eq!(style.bg, color("#123456"));
        assert!(
            p.ansi()
                .contains("\x1b[38;5;6m\x1b[48;2;18;52;86m文\x1b[0m>")
        );
        assert!(p.ansi().ends_with("\x1b[0m "));
    }
}

#[cfg(test)]
mod dynamic_tests {
    use super::*;
    use crate::terminal::variables::{LastCommand, Variables};

    #[test]
    fn time_formats_invalid_formats_and_conditional_exit() {
        let now = chrono::Local::now();
        let vars = Variables {
            now: Some(now),
            last: LastCommand {
                code: Some(42),
                duration: Some(std::time::Duration::from_millis(123)),
            },
            repo: None,
        };
        let p = expand_with(
            "{date:%Y%m%d} {time:%H:%M} {time:%Q}{if:error} !{exit} {duration}{end}{if:vcs} hidden{if:error} x{end}{end}",
            "/",
            "bash",
            vars,
        );
        assert_eq!(
            p.text,
            format!("{} {{time:%Q}} !42 123ms ", now.format("%Y%m%d %H:%M"))
        );
        assert_eq!(p.clock_second, Some(now.timestamp()));
        let p = expand("{if:error}{time}{end}{if:vcs}({branch}){end}>", "/", "bash");
        assert_eq!(p.text, "> ");
        assert_eq!(p.clock_second, None);
    }

    #[test]
    fn repository_statistics_use_the_snapshot_and_omit_missing_tracking() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .current_dir(&root)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            )
        };
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(root.join("tracked"), "one").unwrap();
        git(&["add", "tracked"]);
        std::fs::write(root.join("tracked"), "two more").unwrap();
        std::fs::write(root.join("new"), "new").unwrap();
        let mut repo = crate::git_client::Snapshot::read(&root).unwrap();
        let render = |r: &crate::git_client::Snapshot| {
            expand_with(
                "{if:vcs}{vcs}{if:tracking} ({ahead}/{behind}){end}{end}",
                "/",
                "bash",
                Variables {
                    repo: Some(r),
                    ..Default::default()
                },
            )
            .text
        };
        assert_eq!(render(&repo), "main +1 ~1 ?1 ");
        repo.tracking = Some((2, 3));
        assert_eq!(render(&repo), "main +1 ~1 ?1 ↑2 ↓3 (2/3) ");
    }
}
