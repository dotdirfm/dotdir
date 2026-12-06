use portable_pty::CommandBuilder;
use serde_json::{Value, json};
use std::collections::VecDeque;

use sha2::{Digest, Sha256};
use std::path::Path;

#[derive(serde::Deserialize)]
struct Manifest {
    id: String,
    api_version: u32,
    runtime: String,
    #[serde(rename = "shellIntegrations")]
    providers: Vec<Contribution>,
}
#[derive(serde::Deserialize)]
struct Contribution {
    executables: Vec<String>,
    startup: String,
    script: String,
}
pub(super) struct Provider {
    pub startup: String,
    script: String,
}

fn resolve(
    shell: &str,
    bytes: &[u8],
    read: impl Fn(&str, &str) -> Option<String>,
) -> Option<Provider> {
    let manifest: Manifest = serde_json::from_slice(bytes).ok()?;
    if manifest.api_version != 1 || manifest.runtime != "declarative" {
        return None;
    }
    let entry = manifest
        .providers
        .into_iter()
        .find(|p| p.executables.iter().any(|e| e == shell))?;
    if !matches!(
        entry.startup.as_str(),
        "bash" | "zsh" | "fish" | "powershell"
    ) {
        return None;
    }
    Some(Provider {
        startup: entry.startup,
        script: read(&manifest.id, &entry.script)?,
    })
}

fn custom(shell: &str, profile: &Path) -> Option<Provider> {
    let approvals: Value =
        serde_json::from_slice(&std::fs::read(profile.join("shell-integrations.json")).ok()?)
            .ok()?;
    let root = profile.join("extensions");
    let mut paths = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .collect::<Vec<_>>();
    paths.sort();
    paths.into_iter().find_map(|path| {
        let bytes = std::fs::read(path.join("extension.json")).ok()?;
        resolve(shell, &bytes, |id, name| {
            let expected = approvals.get(id)?.as_str()?;
            let file = path.join(name).canonicalize().ok()?;
            if !file.starts_with(path.canonicalize().ok()?) || !file.is_file() {
                return None;
            }
            let script = std::fs::read_to_string(file).ok()?;
            let hash = Sha256::new()
                .chain_update(&bytes)
                .chain_update(script.as_bytes())
                .finalize();
            (format!("{hash:x}") == expected).then_some(script)
        })
    })
}

pub(super) fn provider(shell: &str, profile: Option<&Path>) -> Option<Provider> {
    macro_rules! bundled {
        ($name:literal,$file:literal) => {{
            const ROOT: &[u8] = include_bytes!(concat!(
                "../../../../extensions/embedded/shell-",
                $name,
                "/extension.json"
            ));
            resolve(shell, ROOT, |_, name| {
                (name == $file).then(|| {
                    include_str!(concat!(
                        "../../../../extensions/embedded/shell-",
                        $name,
                        "/",
                        $file
                    ))
                    .to_owned()
                })
            })
        }};
    }
    profile
        .and_then(|p| custom(shell, p))
        .or_else(|| bundled!("bash", "integration.bash"))
        .or_else(|| bundled!("zsh", "integration.zsh"))
        .or_else(|| bundled!("fish", "integration.fish"))
        .or_else(|| bundled!("powershell", "integration.ps1"))
}

// A per-terminal marker distinguishes our hooks from arbitrary OSC titles.
// Output is still untrusted, including command lines reported by the shell.
#[derive(Default)]
pub(super) struct Stream {
    prefix: Vec<u8>,
    pending: Vec<u8>,
    pub(super) running: bool,
    pub(super) progress: super::progress::Tracker,
    pub(super) completion: Option<i64>,
    pub command: Option<String>,
    pub echo: Option<super::CommandEcho>,
    pub ready: bool,
    pub awaiting_start: bool,
    pub integrated: bool,
    pub cwd: Option<String>,
    events: VecDeque<Value>,
    bytes: usize,
}
impl Stream {
    pub fn install(
        &mut self,
        cmd: &mut CommandBuilder,
        provider: &Provider,
    ) -> anyhow::Result<Option<tempfile::TempDir>> {
        if cfg!(windows) && provider.startup != "powershell" {
            return Ok(None);
        }
        let dir = tempfile::tempdir()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))?;
        }
        let key = crate::callback::token();
        self.prefix = format!("\x1b]633;DotDir;{key};").into_bytes();
        let write = |name: &str, text: &str| {
            std::fs::write(
                dir.path().join(name),
                text.replace("@KEY@", &key).replace(
                    "@MODE@",
                    if self.integrated {
                        "integrated"
                    } else {
                        "normal"
                    },
                ),
            )
        };
        if provider.startup == "zsh" {
            if let Some(old) = cmd.get_env("ZDOTDIR").map(|v| v.to_owned()) {
                cmd.env("DOTDIR_OLD_ZDOTDIR", old);
            }

            for name in [".zshenv", ".zprofile", ".zshrc", ".zlogin"] {
                let mut source = format!(
                    r#"
_dd_dir=$ZDOTDIR
if (( ${{+DOTDIR_OLD_ZDOTDIR}} )); then export ZDOTDIR=$DOTDIR_OLD_ZDOTDIR; else unset ZDOTDIR; fi
[[ ! -r ${{ZDOTDIR:-$HOME}}/{name} ]] || source "${{ZDOTDIR:-$HOME}}/{name}"
if (( ${{+ZDOTDIR}} )); then export DOTDIR_OLD_ZDOTDIR=$ZDOTDIR; else unset DOTDIR_OLD_ZDOTDIR; fi
"#
                );
                if name == ".zshrc" {
                    source.push_str(&provider.script);
                }
                if name == ".zlogin" {
                    source.push_str("\nunset DOTDIR_OLD_ZDOTDIR _dd_dir\n")
                } else if name == ".zshrc" {
                    source.push_str("\nif [[ -o login ]]; then export ZDOTDIR=$_dd_dir; else unset DOTDIR_OLD_ZDOTDIR _dd_dir; fi\n")
                } else {
                    source.push_str("\nexport ZDOTDIR=$_dd_dir\n")
                }
                write(name, &source)?;
            }
            cmd.env("ZDOTDIR", dir.path());
        } else if provider.startup == "fish" {
            write("integration.fish", &provider.script)?;
            cmd.env("DOTDIR_INIT", dir.path().join("integration.fish"));
            cmd.args([
                "--init-command",
                r#"source "$DOTDIR_INIT"; set -e DOTDIR_INIT"#,
            ]);
        } else if provider.startup == "powershell" {
            write("integration.ps1", &provider.script)?;
            cmd.env("DOTDIR_INIT", dir.path().join("integration.ps1"));
            cmd.args([
                "-NoExit",
                "-Command",
                ". $env:DOTDIR_INIT; Remove-Item Env:DOTDIR_INIT",
            ]);
        } else {
            write("bashrc", &provider.script)?;
            cmd.arg("--rcfile");
            cmd.arg(dir.path().join("bashrc"));
        }
        if self.integrated {
            cmd.env("DOTDIR_COMMANDS", dir.path().join("commands"));
        }
        Ok(Some(dir))
    }
    pub fn drain(&mut self) -> Vec<Value> {
        self.bytes = 0;
        self.events.drain(..).collect()
    }
    fn output(&mut self, n: usize) {
        if self.running && n > 0 && self.bytes < 4194304 {
            use base64::Engine;
            self.events.push_back(json!({"data":base64::engine::general_purpose::STANDARD.encode(&self.pending[..n])}));
            self.bytes += n;
        }
        self.pending.drain(..n);
    }
    pub fn feed(&mut self, input: &[u8]) -> Option<super::CommandEcho> {
        self.progress.feed(input);
        let mut echo = None;
        if self.prefix.is_empty() {
            return None;
        }
        self.pending.extend_from_slice(input);
        while !self.pending.is_empty() {
            let n = self
                .pending
                .iter()
                .position(|b| *b == 27)
                .unwrap_or(self.pending.len());
            if n > 0 {
                self.output(n);
                continue;
            }
            if self.prefix.starts_with(&self.pending) {
                break;
            }
            if !self.pending.starts_with(&self.prefix) {
                self.output(1);
                continue;
            }
            let Some(end) = self.pending.iter().position(|b| *b == 7) else {
                if self.pending.len() > 65536 {
                    self.output(1);
                    continue;
                }
                break;
            };
            let marker =
                String::from_utf8_lossy(&self.pending[self.prefix.len()..end]).into_owned();
            self.pending.drain(..=end);
            if let Some(line) = marker.strip_prefix("start;") {
                self.ready = false;
                echo = self.echo.take();
                self.command = Some(
                    echo.as_ref()
                        .map_or(line, |e| e.command.as_str())
                        .to_owned(),
                );
                self.awaiting_start = false;
                self.progress.current = None;
                self.completion = None;
                self.running = true;
                self.events.push_back(json!({"line":line,"cwd":self.cwd}));
            } else if marker == "ready" {
                self.ready = self.integrated && !self.awaiting_start;
                if self.ready {
                    self.echo = None;
                }
            } else if let Some((code, cwd)) = marker.split_once(';') {
                if self.running {
                    let code = code.parse::<i32>().ok();
                    self.completion = code.map(i64::from);
                    self.events.push_back(json!({"code":code}));
                }
                self.command = None;
                self.progress.current = None;
                self.running = false;
                self.cwd = Some(cwd.into());
            }
        }
        echo
    }
}

#[test]
fn fragmented_shell_markers_isolate_output() {
    let mut s = Stream {
        prefix: b"\x1b]test;".to_vec(),
        ..Default::default()
    };
    for b in b"prompt\x1b]test;0;/tmp\x07echo\x1b]test;start;false\x07x\x1b]test;1;/tmp\x07prompt" {
        s.feed(&[*b]);
    }
    assert_eq!(
        s.drain(),
        vec![
            json!({"line":"false","cwd":"/tmp"}),
            json!({"data":"eA=="}),
            json!({"code":1})
        ]
    );
    assert!(s.drain().is_empty());
    assert_eq!(s.completion, Some(1));
    s.feed(b"\x1b]test;start;true\x07");
    assert_eq!(s.completion, None);
    s.feed(b"\x1b]test;0;/tmp\x07");
    assert_eq!(s.completion, Some(0));
}

#[test]
fn providers_require_matching_approval_and_fall_back_after_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("extensions/test");
    std::fs::create_dir_all(&root).unwrap();
    let manifest = r#"{"id":"test","api_version":1,"runtime":"declarative","shellIntegrations":[{"executables":["mybash"],"startup":"bash","script":"hook"}]}"#;
    std::fs::write(root.join("extension.json"), manifest).unwrap();
    std::fs::write(root.join("hook"), "hello").unwrap();
    let lookup = || provider("mybash", Some(dir.path()));
    assert!(lookup().is_none());
    let digest = Sha256::digest(format!("{manifest}hello"));
    std::fs::write(
        dir.path().join("shell-integrations.json"),
        json!({"test":format!("{digest:x}")}).to_string(),
    )
    .unwrap();
    assert_eq!(lookup().unwrap().script, "hello");
    std::fs::write(root.join("hook"), "changed").unwrap();
    assert!(lookup().is_none());
    for shell in ["bash", "zsh", "fish", "powershell", "pwsh"] {
        assert!(provider(shell, None).unwrap().script.contains("@KEY@"));
    }
}

#[test]
fn progress_clears_at_the_shell_boundary_even_without_an_explicit_reset() {
    let mut s = Stream {
        prefix: b"\x1b]test;".to_vec(),
        ..Default::default()
    };
    s.feed(b"\x1b]test;start;build\x07");
    s.feed(b"\x1b]9;4;1;60\x07");
    assert_eq!(s.progress.current, Some(super::Progress::Running(Some(60))));
    s.feed(b"\x1b]test;0;/tmp\x07");
    assert_eq!(s.progress.current, None);
}
