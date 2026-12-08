use portable_pty::CommandBuilder;
use serde_json::{Value, json};
use std::collections::VecDeque;

use sha2::{Digest, Sha256};
use std::path::Path;

#[derive(serde::Deserialize)]
struct Contribution {
    executables: Vec<String>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default, rename = "searchDirectories")]
    directories: std::collections::HashMap<String, Vec<String>>,
    prompt: Option<String>,
    startup: String,
    script: String,
}
pub(super) struct Provider {
    pub startup: String,
    pub prompt: Option<String>,
    script: String,
}

macro_rules! hook {
    ($name:literal,$file:literal) => {
        (
            crate::bundled::declaration(include_str!(concat!(
                "../../../../extensions/embedded/shell-",
                $name,
                "/extension.yaml"
            ))),
            $file,
            include_str!(concat!(
                "../../../../extensions/embedded/shell-",
                $name,
                "/",
                $file
            )),
        )
    };
}
type Hook = (
    dotdir_extension_api::ExtensionManifest,
    &'static str,
    &'static str,
);
static BUNDLED: std::sync::LazyLock<[Hook; 4]> = std::sync::LazyLock::new(|| {
    [
        hook!("bash", "integration.bash"),
        hook!("zsh", "integration.zsh"),
        hook!("fish", "integration.fish"),
        hook!("powershell", "integration.ps1"),
    ]
});

fn eligible(manifest: &dotdir_extension_api::ExtensionManifest) -> bool {
    let id = manifest.identity.id();
    if crate::bundled::check_external(&id).is_err() || !manifest.dependencies.is_empty() {
        return false;
    }
    let Some((base, _, _)) = BUNDLED
        .iter()
        .find(|(base, _, _)| base.identity.id().eq_ignore_ascii_case(&id))
    else {
        return true;
    };
    let version = |m: &dotdir_extension_api::ExtensionManifest| {
        m.identity
            .version()
            .and_then(|v| node_semver::Version::parse(v).ok())
    };
    version(manifest)
        .zip(version(base))
        .is_some_and(|(candidate, bundled)| candidate >= bundled)
}

// Discovery and launch share the same approval checks and precedence.
fn providers(profile: Option<&Path>, shell: Option<&str>) -> Vec<(Contribution, Provider)> {
    let mut result = Vec::new();
    let mut load = |manifest: &dotdir_extension_api::ExtensionManifest,
                    read: &dyn Fn(&str, &str) -> Option<String>| {
        if manifest.api_version != Some(1) || !manifest.runtimes.is_empty() {
            return;
        }
        let Some(group) = manifest.contributions.get("shellIntegrations") else {
            return;
        };
        let Ok(entries) = serde_json::from_value::<Vec<Contribution>>(group.clone()) else {
            return;
        };
        for entry in entries {
            if !matches!(
                entry.startup.as_str(),
                "bash" | "zsh" | "fish" | "powershell"
            ) || shell.is_some_and(|name| {
                !entry
                    .executables
                    .iter()
                    .any(|e| e.eq_ignore_ascii_case(name))
            }) {
                continue;
            }
            if let Some(script) = read(&manifest.identity.id(), &entry.script) {
                let provider = Provider {
                    prompt: entry.prompt.clone(),
                    startup: entry.startup.clone(),
                    script,
                };
                result.push((entry, provider));
            }
        }
    };
    if let Some(profile) = profile
        && let Some(approvals) = std::fs::read(profile.join("shell-integrations.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        && let Ok(entries) = std::fs::read_dir(profile.join("extensions"))
    {
        let mut paths = entries.flatten().map(|e| e.path()).collect::<Vec<_>>();
        paths.sort();
        // Loose hooks lack policy receipts. Packaged hooks also need an
        // explicit local approval for the exact manifest and script bytes.
        let policy = crate::policy::current();
        if policy.restricts_packages() {
            paths.clear();
        }
        let (packages, _) = crate::extension_inventory::approved_packages(
            &profile.join("extensions"),
            None,
            &policy,
        );
        for (id, (_, root, manifest)) in packages {
            if approvals.get(&id).is_some()
                && manifest["dotdirManifestSha256"].is_string()
                && manifest["contributes"]["shellIntegrations"].is_array()
                && manifest["dotdirDependencies"]
                    .as_object()
                    .is_none_or(|deps| deps.is_empty())
            {
                paths.push(root);
            }
        }
        for path in paths {
            let Ok(bytes) = dotdir_extension_host::discovery::portable_path(&path)
                .and_then(|p| Ok(std::fs::read(p)?))
            else {
                continue;
            };
            let Some(manifest) = dotdir_extension_api::manifest_bytes(&bytes)
                .ok()
                .filter(|raw| raw["runtime"] == "declarative")
                .and_then(|raw| dotdir_extension_api::ExtensionManifest::dotdir(raw).ok())
                .filter(eligible)
            else {
                continue;
            };
            load(&manifest, &|id, name| {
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
            });
        }
    }
    for (manifest, file, script) in BUNDLED.iter() {
        load(manifest, &|_, name| {
            (name == *file).then(|| script.to_string())
        });
    }
    result
}

pub(super) fn provider(shell: &str, profile: Option<&Path>) -> Option<Provider> {
    providers(profile, Some(shell))
        .into_iter()
        .next()
        .map(|(_, p)| p)
}

fn directory(value: &str) -> Option<std::path::PathBuf> {
    let path = if let Some(rest) = value.strip_prefix("${") {
        let (key, tail) = rest.split_once('}')?;
        let base = std::env::var_os(key)?;
        Path::new(&base).join(tail.trim_start_matches(['/', '\\']))
    } else {
        value.into()
    };
    path.is_absolute().then_some(path)
}

pub(crate) fn installed_shells(profile: Option<&Path>) -> Vec<(String, String)> {
    let dirs =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>();
    discover(profile, &dirs)
}

fn discover(profile: Option<&Path>, dirs: &[std::path::PathBuf]) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (entry, _) in providers(profile, None) {
        if cfg!(windows) && entry.startup != "powershell" {
            continue;
        }
        let extra = entry
            .directories
            .get(std::env::consts::OS)
            .into_iter()
            .flatten()
            .filter_map(|s| directory(s));
        for dir in dirs
            .iter()
            .filter(|p| p.is_absolute())
            .cloned()
            .chain(extra)
        {
            for name in &entry.executables {
                if Path::new(name).file_name().and_then(|n| n.to_str()) != Some(name.as_str()) {
                    continue;
                }
                let path = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
                let Some(text) = path.to_str() else { continue };
                if !path
                    .metadata()
                    .is_ok_and(|m| super::completion::executable_file(&m, &path))
                {
                    continue;
                }
                let Ok(real) = path.canonicalize() else {
                    continue;
                };
                // Keep the launch spelling: symlink names can select a shell dialect.
                if seen.insert((name.to_ascii_lowercase(), real)) {
                    found.push((
                        entry.label.clone().unwrap_or_else(|| name.clone()),
                        text.to_owned(),
                    ));
                }
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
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
    started: Option<std::time::Instant>,
    pub(super) last: super::variables::LastCommand,
    pub command: Option<String>,
    pub echo: Option<super::CommandEcho>,
    pub ready: bool,
    #[cfg(unix)]
    pub ready_since: Option<std::time::Instant>,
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
                self.started = Some(std::time::Instant::now());
                self.running = true;
                self.events
                    .push_back(json!({"line":self.command,"cwd":self.cwd}));
            } else if marker == "ready" {
                self.ready = self.integrated && !self.awaiting_start;
                if self.ready {
                    #[cfg(unix)]
                    {
                        self.ready_since = Some(std::time::Instant::now());
                    }
                    self.echo = None;
                }
            } else if let Some((code, cwd)) = marker.split_once(';') {
                if self.running {
                    let code = code.parse::<i32>().ok();
                    self.completion = code.map(i64::from);
                    self.last = super::variables::LastCommand {
                        code: self.completion,
                        duration: self.started.take().map(|s| s.elapsed()),
                    };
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
    assert_eq!(s.completion.take(), Some(1));
    assert_eq!(s.last.code, Some(1));
    assert!(s.last.duration.is_some());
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
    std::fs::write(root.join("extension.yaml"), manifest).unwrap();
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

#[test]
fn discovery_requires_approval_and_finds_custom_installations_without_execution() {
    use std::fs;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let ext = root.join("extensions/custom");
    let bin = root.join("custom tools");
    fs::create_dir_all(&ext).unwrap();
    fs::create_dir_all(&bin).unwrap();
    let exe = bin.join(format!("custom-shell{}", std::env::consts::EXE_SUFFIX));
    fs::write(&exe, "not a real shell").unwrap();
    let manifest = json!({
        "id":"custom","api_version":1,"runtime":"declarative",
        "shellIntegrations":[{
            "executables":["custom-shell","missing-shell"],"label":"Custom",
            "startup":"powershell","script":"hook",
            "searchDirectories":{(std::env::consts::OS):[bin,bin]}
        }]
    })
    .to_string();
    fs::write(ext.join("extension.yaml"), &manifest).unwrap();
    fs::write(ext.join("hook"), "hook").unwrap();
    let lookup = |dirs: &[std::path::PathBuf]| {
        discover(Some(root), dirs)
            .into_iter()
            .filter(|(label, _)| label == "Custom")
            .collect::<Vec<_>>()
    };
    assert!(lookup(&[]).is_empty());
    let digest = Sha256::digest(format!("{manifest}hook"));
    fs::write(
        root.join("shell-integrations.json"),
        json!({"custom":format!("{digest:x}")}).to_string(),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(lookup(&[]).is_empty());
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let expected = vec![("Custom".to_string(), exe.to_str().unwrap().to_owned())];
    assert_eq!(lookup(&[]), expected);
    assert_eq!(lookup(&[bin]), expected);
    fs::write(ext.join("hook"), "changed").unwrap();
    assert!(lookup(&[]).is_empty());
}

#[cfg(unix)]
#[test]
fn discovery_keeps_the_first_launch_path_and_distinct_installations() {
    let temp = tempfile::tempdir().unwrap();
    let a = temp.path().join("a");
    let b = temp.path().join("b");
    std::fs::create_dir(&a).unwrap();
    std::fs::create_dir(&b).unwrap();
    std::os::unix::fs::symlink("/bin/sh", a.join("bash")).unwrap();
    std::fs::copy("/bin/sh", b.join("bash")).unwrap();
    let found = discover(None, &[a.clone(), b.clone()]);
    for dir in [a, b] {
        assert!(found.contains(&("Bash".into(), dir.join("bash").to_str().unwrap().to_owned())));
    }
    assert!(directory("relative/bin").is_none());
    assert!(directory("${DOTDIR_MISSING_TEST_DIRECTORY}/bin").is_none());
}

#[test]
fn portable_bash_uses_the_same_contribution_and_requires_local_approval() {
    use std::fs;
    let profile = tempfile::tempdir().unwrap();
    let root = profile.path().join("extensions/bash");
    fs::create_dir_all(&root).unwrap();
    let bytes = include_bytes!("../../../../extensions/embedded/shell-bash/extension.yaml");
    fs::write(root.join("extension.yaml"), bytes).unwrap();
    fs::write(root.join("integration.bash"), "local script").unwrap();
    let lookup = || provider("bash", Some(profile.path())).unwrap();
    let bundled = provider("bash", None).unwrap();
    assert_eq!(lookup().script, bundled.script);
    let digest = Sha256::new()
        .chain_update(bytes)
        .chain_update(b"local script")
        .finalize();
    fs::write(
        profile.path().join("shell-integrations.json"),
        json!({"dotdir.shell-bash":format!("{digest:x}")}).to_string(),
    )
    .unwrap();
    assert_eq!(lookup().script, "local script");
    assert_eq!(lookup().prompt, bundled.prompt);
    fs::write(root.join("integration.bash"), "changed").unwrap();
    assert_eq!(lookup().script, bundled.script);
}

#[test]
fn installed_shell_requires_matching_package_and_separate_script_approval() {
    use std::fs;
    let profile = tempfile::tempdir().unwrap();
    let root = profile.path().join("extensions/bash/extension");
    fs::create_dir_all(&root).unwrap();
    let bytes = include_bytes!("../../../../extensions/embedded/shell-bash/extension.yaml");
    let m: Value = dotdir_extension_api::manifest_bytes(bytes).unwrap();
    let compat = json!({"publisher":"dotdir","name":"shell-bash","version":m["version"],
        "displayName":m["name"],"description":m["description"],"contributes":m["contributes"],
        "dotdirManifestSha256":format!("{:x}",Sha256::digest(bytes))});
    fs::write(root.join("package.json"), compat.to_string()).unwrap();
    fs::write(root.join("extension.yaml"), bytes).unwrap();
    fs::write(root.join("integration.bash"), "installed").unwrap();
    let lookup = || provider("bash", Some(profile.path())).unwrap().script;
    let bundled = provider("bash", None).unwrap().script;
    assert_eq!(lookup(), bundled);
    let digest = Sha256::new()
        .chain_update(bytes)
        .chain_update(b"installed")
        .finalize();
    fs::write(
        profile.path().join("shell-integrations.json"),
        json!({"dotdir.shell-bash":format!("{digest:x}")}).to_string(),
    )
    .unwrap();
    assert_eq!(lookup(), "installed");
    fs::write(root.join("package.json"), "{}").unwrap();
    assert_eq!(lookup(), bundled);
}

#[test]
fn older_hook_cannot_shadow_the_bundled_version() {
    let mut raw: Value = dotdir_extension_api::manifest_str(include_str!(
        "../../../../extensions/embedded/shell-bash/extension.yaml"
    ))
    .unwrap();
    for (version, expected) in [("0.9.9", false), ("1.0.0", true), ("1.1.0", true)] {
        raw["version"] = version.into();
        assert_eq!(
            eligible(&dotdir_extension_api::ExtensionManifest::dotdir(raw.clone()).unwrap()),
            expected
        );
    }
}
