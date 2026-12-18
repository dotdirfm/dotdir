// One request per process keeps cancellation and crash recovery local to a buffer.
use super::*;
use dotdir_core::projection::{Metadata, Output, Provider};
use std::{
    io::{Read, Write},
    process::Stdio,
};

#[derive(Clone)]
pub(super) struct External {
    binary: PathBuf,
    digest: String,
    epoch: Arc<AtomicU64>,
}
impl External {
    pub(super) fn new(binary: PathBuf) -> Result<Self> {
        Ok(Self {
            digest: crate::native_package::hash(&binary)?,
            binary,
            epoch: Default::default(),
        })
    }
    fn run(&self, path: &Path, text: &str) -> Result<(Vec<Output>, Metadata)> {
        let epoch = self.epoch.load(Ordering::Acquire);
        ensure!(
            text.len() <= 8 * 1024 * 1024,
            "Projection input exceeds 8 MiB"
        );
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .context("Invalid projection filename")?;
        let input = serde_json::to_vec(&(name, text))?;
        ensure!(
            crate::native_package::hash(&self.binary)? == self.digest,
            "Projection executable changed"
        );
        let mut child = crate::native_package::worker_command(&self.binary)
            .arg("--dotdir-project-v1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let writer = std::thread::spawn(move || stdin.write_all(&input));
        const LIMIT: u64 = 64 * 1024 * 1024;
        let reader = std::thread::spawn(move || {
            let mut data = Vec::new();
            stdout.take(LIMIT + 1).read_to_end(&mut data).map(|_| data)
        });
        let start = Instant::now();
        let status = (|| -> Result<_> {
            loop {
                ensure!(
                    epoch == self.epoch.load(Ordering::Acquire),
                    "Projection cancelled"
                );
                ensure!(
                    start.elapsed() < Duration::from_secs(10),
                    "Projection timed out"
                );
                if let Some(status) = child.try_wait()? {
                    return Ok(status);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        })();
        if status.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        ensure!(status?.success(), "Projection process failed");
        writer
            .join()
            .map_err(|_| anyhow::anyhow!("Projection writer failed"))??;
        let bytes = reader
            .join()
            .map_err(|_| anyhow::anyhow!("Projection reader failed"))??;
        ensure!(bytes.len() as u64 <= LIMIT, "Projection response too large");
        let (docs, meta): (Vec<Output>, Metadata) = serde_json::from_slice(&bytes)?;
        ensure!(
            docs.len() == 1 && docs[0].spans.len() <= 262144,
            "Invalid projection output"
        );
        ensure!(
            meta.imports
                .iter()
                .chain(meta.component.iter())
                .all(|r| docs[0].text.get(r.clone()).is_some())
                && meta
                    .diagnostics
                    .iter()
                    .all(|(r, _)| text.get(r.clone()).is_some()),
            "Invalid projection metadata"
        );
        Ok((docs, meta))
    }
}
impl Provider for External {
    fn bind(self: Arc<Self>, epoch: Arc<AtomicU64>) -> Option<Arc<dyn Provider>> {
        Some(Arc::new(Self {
            epoch,
            ..(*self).clone()
        }))
    }
    fn project(&self, path: &Path, text: &str) -> std::result::Result<Vec<Output>, String> {
        self.project_with_metadata(path, text).map(|v| v.0)
    }
    fn project_with_metadata(
        &self,
        path: &Path,
        text: &str,
    ) -> std::result::Result<(Vec<Output>, Metadata), String> {
        self.run(path, text).map_err(|e| {
            crate::tr!(
                "external-projection-project-with-metadata-native-projection-failed",
                e = format!("{e:#}")
            )
        })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn cancellation_and_crash_do_not_poison_next_request() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("fixture");
        std::fs::write(&exe,r#"#!/bin/sh
input=$(cat)
case "$input" in
 *slow*) touch "$0.started"; exec sleep 30 ;;
 *crash*) exit 1 ;;
 *) printf '%s' '[[{"id":"ok","language":"typescriptreact","text":"","spans":[]}],{"imports":[],"diagnostics":[],"component":null}]' ;;
esac
"#).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
        let provider = External::new(exe).unwrap();
        let copy = provider.clone();
        let task = std::thread::spawn(move || copy.run(Path::new("test"), "slow"));
        let start = Instant::now();
        while !tmp.path().join("fixture.started").exists() {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        provider.epoch.fetch_add(1, Ordering::Release);
        assert!(
            task.join()
                .unwrap()
                .err()
                .unwrap()
                .to_string()
                .contains("cancelled")
        );
        assert!(provider.run(Path::new("test"), "crash").is_err());
        assert!(provider.run(Path::new("test"), "ok").is_ok());
    }
}
