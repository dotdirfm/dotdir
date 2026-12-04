use portable_pty::CommandBuilder;
use serde_json::{Value, json};
use std::collections::VecDeque;

// A per-terminal marker distinguishes our hooks from arbitrary OSC titles.
// Output is still untrusted, including command lines reported by the shell.
#[derive(Default)]
pub(super) struct Stream {
    prefix: Vec<u8>,
    pending: Vec<u8>,
    running: bool,
    pub cwd: Option<String>,
    events: VecDeque<Value>,
    bytes: usize,
}
impl Stream {
    pub fn install(
        &mut self,
        cmd: &mut CommandBuilder,
        shell: &str,
    ) -> anyhow::Result<Option<tempfile::TempDir>> {
        if cfg!(windows) || !matches!(shell, "zsh" | "bash") {
            return Ok(None);
        }
        let dir = tempfile::tempdir()?;
        let key = crate::callback::token();
        self.prefix = format!("\x1b]633;DotDir;{key};").into_bytes();
        let write = |name: &str, text: &str| {
            std::fs::write(dir.path().join(name), text.replace("@KEY@", &key))
        };
        if shell == "zsh" {
            if let Some(old) = cmd.get_env("ZDOTDIR").map(|v| v.to_owned()) {
                cmd.env("DOTDIR_OLD_ZDOTDIR", old);
            }
            cmd.env("ZDOTDIR", dir.path());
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
                    source.push_str(include_str!("integration.zsh"));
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
        } else {
            write("bashrc", include_str!("integration.bash"))?;
            cmd.arg("--rcfile");
            cmd.arg(dir.path().join("bashrc"));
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
    pub fn feed(&mut self, input: &[u8]) {
        if self.prefix.is_empty() {
            return;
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
                self.running = true;
                self.events.push_back(json!({"line":line,"cwd":self.cwd}));
            } else if let Some((code, cwd)) = marker.split_once(';') {
                if self.running {
                    self.events
                        .push_back(json!({"code":code.parse::<i32>().ok()}));
                }
                self.running = false;
                self.cwd = Some(cwd.into());
            }
        }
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
}
