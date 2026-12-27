//! One invocation, one desktop-selected worktree. No guest-controlled path is
//! passed to the OS without an exact match against the signed declaration.
use super::*;
use dotdir_extension_api::access::Permissions;
use dotdir_provider_api::component::HostRequest;
use std::sync::atomic::{AtomicU8, Ordering};

fn leaf(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.ends_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

pub(super) fn validate(server: &Server, world: World) -> Result<()> {
    ensure!(
        server.files.len() <= 16 && server.files.iter().all(|name| leaf(name)),
        "Invalid worktree grants"
    );
    let source = server.tool.as_ref().and_then(|t| t.source.as_ref());
    ensure!(
        world == World::Zed
            || (source.is_none()
                && server.files.is_empty()
                && !server.configuration
                && server.labels.is_empty()),
        "Expected Zed server"
    );
    if let Some(source) = source {
        let url = url::Url::parse(source)?;
        ensure!(
            url.scheme() == "https"
                && url.has_host()
                && url.username().is_empty()
                && url.password().is_none()
                && url.fragment().is_none()
                && url.as_str() == source
                && source.len() <= 2048,
            "Invalid artifact source"
        );
    }
    Ok(())
}

pub(super) struct Grants {
    root: Option<PathBuf>,
    files: Vec<String>,
    artifact: Option<String>,
    stop: Cancellation,
    policy: Arc<crate::policy::Snapshot>,
    remaining: AtomicU8,
}

impl Grants {
    pub(super) fn new(
        service: &crate::native_language::Service,
        server: &Server,
        permissions: &Permissions,
        stop: &Cancellation,
        policy: Arc<crate::policy::Snapshot>,
    ) -> Self {
        // Component::load has already verified the digest of the installed
        // server.cjs. Only satisfy exact cache hits for the approved release.
        let artifact = service
            .server_approval
            .as_ref()
            .filter(|a| a.matches(service))
            .and_then(|_| server.tool.as_ref()?.source.clone());
        Self {
            root: service
                .component_workspace
                .as_ref()
                .filter(|_| permissions.contains(&Permission::FilesystemRead))
                .and_then(|p| p.canonicalize().ok()),
            files: server.files.clone(),
            artifact,
            stop: stop.clone(),
            policy,
            remaining: AtomicU8::new(16),
        }
    }

    fn live(&self) -> bool {
        !self.stop.cancelled() && Arc::ptr_eq(&self.policy, &crate::policy::current())
    }

    pub(super) fn handle(&self, req: HostRequest) -> Result<Value> {
        ensure!(
            self.live()
                && self
                    .remaining
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                    .is_ok(),
            "Component retired or service limit reached"
        );
        let reply = match req {
            HostRequest::ReadText { path } => {
                let root = self.root.as_deref().context("Worktree access denied")?;
                ensure!(leaf(&path) && self.files.contains(&path), "Undeclared file");
                Value::String(
                    read(root, &path).map_err(|_| anyhow::anyhow!("Worktree file unavailable"))?,
                )
            }
            HostRequest::Artifact { url, path } => {
                ensure!(
                    path == "server.cjs" && self.artifact.as_ref() == Some(&url),
                    "Artifact unavailable"
                );
                Value::Null
            }
        };
        ensure!(self.live(), "Component retired");
        Ok(reply)
    }
}

fn read(root: &Path, name: &str) -> Result<String> {
    const LIMIT: u64 = 64 << 10;
    let path = root.join(name);
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    ensure!(
        path.symlink_metadata()?.is_file() && path.canonicalize()? == path,
        "Invalid path"
    );
    let file = options.open(&path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= LIMIT && path.canonicalize()? == path,
        "Invalid worktree file"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(meta.nlink() == 1, "Linked file");
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(meta.file_attributes() & 0x400 == 0, "Reparse point");
    }
    let mut text = String::new();
    file.take(LIMIT + 1).read_to_string(&mut text)?;
    ensure!(text.len() <= LIMIT as usize, "Worktree file too large");
    Ok(text)
}

#[test]
fn worktree_grants_are_bounded_and_revocable() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let file = root.join("package.json");
    for invalid in [
        "",
        "..",
        ".",
        "./package.json",
        "../secret",
        "C:secret",
        r"one\file",
        "/tmp/x",
    ] {
        assert!(!leaf(invalid));
    }
    let stop = Cancellation::default();
    let grant = Grants {
        root: Some(root.clone()),
        files: vec!["package.json".into()],
        artifact: Some("https://example.org/file".into()),
        policy: crate::policy::current(),
        stop: stop.clone(),
        remaining: AtomicU8::new(7),
    };
    let read = |path: &str| {
        grant.handle(HostRequest::ReadText {
            path: path.to_owned(),
        })
    };
    fs::write(&file, b"local")?;
    assert_eq!(read("package.json")?, "local");
    assert!(read("other").is_err());
    fs::write(&file, vec![42; 65537])?;
    assert!(read("package.json").is_err());
    #[cfg(unix)]
    {
        fs::remove_file(&file)?;
        std::os::unix::fs::symlink("../outside", &file)?;
        assert!(read("package.json").is_err());
    }
    let get = |url: &str| {
        grant.handle(HostRequest::Artifact {
            url: url.into(),
            path: "server.cjs".into(),
        })
    };
    assert!(get("https://example.org/file").is_ok());
    assert!(get("https://example.org.evil/file").is_err());
    stop.cancel();
    assert!(get("https://example.org/file").is_err());
    Ok(())
}
