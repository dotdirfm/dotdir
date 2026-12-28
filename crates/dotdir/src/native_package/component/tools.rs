//! An extension can name a server, but only the desktop selects a process.
//! The optional bundled script requires separate approval of this signed release.
use super::*;
use crate::{extension_adapter::Settings, native_language::Service, node_runtime as node};
use std::ffi::OsStr;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub(crate) struct Approval {
    digest: String,
    pub node: PathBuf,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Tool {
    pub node: String,
    pub source: Option<String>,
    pub npm: Option<Npm>,
    pub sha256: String,
    #[serde(default)]
    helpers: std::collections::BTreeMap<String, String>,
}

#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Npm {
    pub name: String,
    pub version: String,
    pub entry: String,
}
impl Npm {
    pub fn validate(&self) -> Result<()> {
        let part = |p: &str| {
            !p.is_empty()
                && p != "."
                && p != ".."
                && p.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        };
        let valid = if let Some(scoped) = self.name.strip_prefix('@') {
            scoped
                .split_once('/')
                .is_some_and(|(scope, name)| part(scope) && part(name))
        } else {
            part(&self.name)
        };
        ensure!(
            valid
                && self.name.len() <= 214
                && self.version.len() <= 128
                && node_semver::Version::parse(&self.version)
                    .is_ok_and(|v| v.to_string() == self.version)
                && self.entry.len() <= 255
                && self.entry.split('/').all(part),
            "Invalid npm tool declaration"
        );
        Ok(())
    }
    pub fn script(&self) -> String {
        format!("node_modules/{}/{}", self.name, self.entry)
    }
}

impl Tool {
    pub(super) fn check(&self, root: &Path) -> Result<PathBuf> {
        let path = root.join("server.cjs");
        let data = bytes(&path, 16 << 20)?;
        ensure!(
            !data.is_empty() && format!("{:x}", Sha256::digest(&data)) == self.sha256,
            "Language server does not match signed package"
        );
        ensure!(self.helpers.len() <= 8, "Too many language server helpers");
        for (name, hash) in &self.helpers {
            ensure!(
                name.ends_with("-helper.js")
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
                "Invalid language server helper filename"
            );
            let data = bytes(&root.join(name), 2 << 20)?;
            ensure!(
                !data.is_empty() && &format!("{:x}", Sha256::digest(&data)) == hash,
                "Language server helper does not match signed package"
            );
        }
        Ok(path)
    }
}

impl Approval {
    pub(crate) fn matches(&self, service: &Service) -> bool {
        service.component_digest.as_ref().and_then(Value::as_str) == Some(self.digest.as_str())
    }
}

pub(crate) fn install(service: &Service, settings: &Settings) -> Result<Approval> {
    let policy = crate::policy::current();
    ensure!(settings.enabled(&service.id), "Extension disabled");
    let launch = provider_launch(&service.root, &service.id, Capability::Language)?;
    ensure!(
        Some(&launch.digest) == service.component_digest.as_ref(),
        "Component changed"
    );
    let tool = launch
        .component
        .and_then(|c| c.declaration.server)
        .and_then(|s| s.tool)
        .context("Missing language server tool")?;
    let ranges = [tool.node];
    let preferred = settings.node.as_deref();
    if node::choose(&node::inventory(preferred), preferred, &ranges)?.is_none() {
        policy.policy.distribution.node()?;
        let base = settings.node_mirror.as_deref().unwrap_or(node::OFFICIAL);
        let (version, _) = node::releases(base, &ranges)?
            .into_iter()
            .next()
            .context("No compatible Node.js release")?;
        node::download(base, &version)?;
    }
    let node = node::resolve(preferred, &ranges)?.canonicalize()?;
    ensure!(
        Arc::ptr_eq(&policy, &crate::policy::current()),
        "Policy changed"
    );
    Ok(Approval {
        digest: launch.digest.as_str().context("Missing digest")?.to_owned(),
        node,
    })
}

fn executable(path: &Path) -> bool {
    if !path.is_absolute() || !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(windows)]
    {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    }
    #[cfg(not(any(unix, windows)))]
    true
}

pub(crate) fn discover(binary: &str, path: &OsStr, workspace: &Path) -> Option<PathBuf> {
    let root = workspace.canonicalize().ok()?;
    let name = if cfg!(windows) && !binary.to_ascii_lowercase().ends_with(".exe") {
        format!("{binary}.exe")
    } else {
        binary.to_owned()
    };
    std::env::split_paths(path)
        .filter(|p| p.is_absolute())
        .find_map(|dir| {
            let dir = dir.canonicalize().ok()?;
            if dir.starts_with(&root) {
                return None;
            }
            let candidate = dir.join(&name);
            if !executable(&candidate) || candidate.canonicalize().ok()?.starts_with(&root) {
                return None;
            }
            Some(candidate)
        })
}

pub(super) fn command(service: &Service, server: &Server) -> Result<Command> {
    if let Some(path) = &service.external_executable {
        ensure!(
            executable(path),
            "{}",
            crate::tr!("component-server-invalid-override")
        );
        return Ok(worker_command(path));
    }
    if let Some(workspace) = &service.component_workspace
        && let Some(path) = std::env::var_os("PATH")
        && let Some(path) = discover(&server.binary, &path, workspace)
    {
        return Ok(worker_command(&path));
    }
    if let Some(tool) = &server.tool
        && let Some(grant) = service
            .server_approval
            .as_ref()
            .filter(|g| g.matches(service))
        && executable(&grant.node)
    {
        let script = tool.check(&service.root)?;
        let version = node::probe(&grant.node).context("Unable to start Node.js")?;
        ensure!(
            node::matches(&version, std::slice::from_ref(&tool.node))?,
            "Incompatible Node.js"
        );
        let mut cmd = worker_command(&grant.node);
        cmd.env_remove("NODE_OPTIONS")
            .env_remove("NODE_PATH")
            .arg(script);
        return Ok(cmd);
    }
    anyhow::bail!(
        "{}",
        crate::tr!(
            "component-server-missing",
            binary = server.binary.clone(),
            setting = service.executable_setting.clone().unwrap_or_default()
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_search_excludes_workspaces_and_relative_entries() -> Result<()> {
        let root = tempfile::tempdir()?;
        let workspace = root.path().join("workspace");
        fs::create_dir(&workspace)?;
        let exe = format!("fixture{}", std::env::consts::EXE_SUFFIX);
        let file = root.path().join(&exe);
        fs::write(&file, b"test")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert!(!executable(&file));
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755))?;
        }
        fs::copy(&file, workspace.join(&exe))?;
        let first = std::env::join_paths([Path::new("."), workspace.as_path()])?;
        assert!(discover("fixture", &first, &workspace).is_none());
        let path = std::env::join_paths([workspace.as_path(), root.path()])?;
        assert_eq!(
            discover("fixture", &path, &workspace),
            Some(file.canonicalize()?)
        );
        Ok(())
    }
    #[test]
    fn server_helpers_are_bound_to_signed_digests() -> Result<()> {
        let root = tempfile::tempdir()?;
        let digest = format!("{:x}", Sha256::digest(b"ok"));
        let mut tool = Tool {
            source: None,
            npm: None,
            node: ">=22".into(),
            sha256: digest.clone(),
            helpers: [("scanner-helper.js".into(), digest.clone())].into(),
        };
        fs::write(root.path().join("server.cjs"), b"ok")?;
        let path = root.path().join("scanner-helper.js");
        assert!(tool.check(root.path()).is_err());
        fs::write(&path, b"ok")?;
        tool.check(root.path())?;
        fs::write(&path, b"changed")?;
        assert!(tool.check(root.path()).is_err());
        fs::write(&path, b"ok")?;
        tool.helpers = [("./scanner-helper.js".into(), digest)].into();
        assert!(tool.check(root.path()).is_err());
        Ok(())
    }

    #[test]
    fn server_payload_is_bound_to_signed_digest() -> Result<()> {
        let root = tempfile::tempdir()?;
        let tool = Tool {
            source: None,
            npm: None,
            helpers: Default::default(),
            node: ">=22".into(),
            sha256: format!("{:x}", Sha256::digest(b"ok")),
        };
        let path = root.path().join("server.cjs");
        assert!(tool.check(root.path()).is_err());
        fs::write(&path, b"ok")?;
        assert_eq!(tool.check(root.path())?, path);
        fs::write(&path, b"changed")?;
        assert!(tool.check(root.path()).is_err());
        Ok(())
    }
}
