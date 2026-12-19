//! SFTP v3 over OpenSSH stdio. Keep the process and protocol session together
//! for listings, seekable handles and staged uploads. No remote shell for I/O.
use super::{
    CancelToken, EditTarget, Entry, NativeTransfer, ObjectVersion, Profile, RemoteFile, Upload,
    UploadPublication, component, pump, run, ssh, staging_path,
};
use anyhow::{Context, Result, ensure};
use russh_sftp::{
    client::{SftpSession, error::Error, fs::File},
    protocol::{FileAttributes, OpenFlags, StatusCode},
};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read, Seek, SeekFrom},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    process::{Child, Command},
};

struct Session {
    client: SftpSession,
    root: String,
    _child: Child,
    reconnect: Option<Profile>,
}

#[derive(Clone)]
pub(super) struct Backend(Arc<Session>);

struct Reader {
    file: File,
    cancel: CancelToken,
    _keep_alive: Backend,
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        run(&self.cancel, async { Ok(self.file.read(buf).await?) }).map_err(io::Error::other)
    }
}
impl Seek for Reader {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        run(&self.cancel, async { Ok(self.file.seek(position).await?) }).map_err(io::Error::other)
    }
}

struct Document {
    backend: Backend,
    retry: AtomicBool,
    path: String,
    revision: ObjectVersion,
}
impl EditTarget for Document {
    fn save(&self, bytes: Vec<u8>, cancel: &CancelToken) -> Result<Arc<dyn EditTarget>> {
        let size = bytes.len() as u64;
        let mut reader = io::Cursor::new(bytes);
        // A lost reply may mean rename already succeeded. Never replay
        // automatically. Only a new save may reconnect and compare revisions.
        let backend = if self.retry.load(Ordering::Acquire)
            && let Some(profile) = &self.backend.0.reconnect
        {
            let next = Backend::connect(profile, cancel)?;
            ensure!(
                next.0.root == self.backend.0.root,
                tr_static!("ssh-changed")
            );
            next
        } else {
            self.backend.clone()
        };
        let revision = backend
            .publish(
                &self.path,
                Upload {
                    reader: &mut reader,
                    size,
                    previous: Some(&self.revision),
                    progress: &mut |_| {},
                },
                cancel,
            )
            .inspect_err(|_| self.retry.store(true, Ordering::Release))?;
        Ok(Arc::new(Self {
            backend,
            retry: AtomicBool::new(false),
            path: self.path.clone(),
            revision,
        }))
    }
}

impl Backend {
    pub(super) fn connect(profile: &Profile, cancel: &CancelToken) -> Result<Self> {
        let mut command = Command::new(ssh::executable());
        #[cfg(test)]
        if let Some(config) = profile.fields.get("fixture-config") {
            command.args(["-F", config, "-oBatchMode=yes"]);
        }
        // Independent file workers can open channels on the mount's
        // authenticated transport. Do not leave a background master running.
        #[cfg(unix)]
        if let Some(socket) = std::env::var_os("DOTDIR_SFTP_CONTROL") {
            command
                .args(["-oControlMaster=auto", "-oControlPersist=no", "-S"])
                .arg(socket)
                .env_remove("DOTDIR_SFTP_CONTROL");
        }
        command.args(ssh::arguments(profile, None)?);
        // SFTP owns stdin. Allow the user's graphical helper to handle host
        // verification and interactive prompts even without a display variable.
        if std::env::var_os("SSH_ASKPASS").is_some()
            && std::env::var_os("SSH_ASKPASS_REQUIRE").is_none()
        {
            command.env("SSH_ASKPASS_REQUIRE", "force");
        }
        #[cfg(windows)]
        command.creation_flags(0x08000000);
        Self::launch(command, profile.root(), Some(profile.clone()), cancel)
    }
    #[cfg(test)]
    fn start(command: Command, root: &str, cancel: &CancelToken) -> Result<Self> {
        Self::launch(command, root, None, cancel)
    }
    fn launch(
        mut command: Command,
        root: &str,
        reconnect: Option<Profile>,
        cancel: &CancelToken,
    ) -> Result<Self> {
        // First contact, password and MFA can require several human responses.
        super::run_bounded(cancel, 180, async {
            let mut child = command
                .kill_on_drop(true)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .context(tr_static!("ssh-client"))?;
            let stream = tokio::io::join(child.stdout.take().unwrap(), child.stdin.take().unwrap());
            let config = russh_sftp::client::Config {
                request_timeout_secs: 180,
                ..Default::default()
            };
            let client = SftpSession::new_with_config(stream, config)
                .await
                .context(tr_static!("ssh-auth"))?;
            client.set_timeout(russh_sftp::client::Config::default().request_timeout_secs);
            let root = client
                .canonicalize(if root.is_empty() { "." } else { root })
                .await?;
            ensure!(
                root.starts_with('/') && client.metadata(root.clone()).await?.is_dir(),
                tr_static!("ssh-folder")
            );
            Ok(Self(Arc::new(Session {
                client,
                root,
                _child: child,
                reconnect,
            })))
        })
    }
    fn path(&self, name: &str, cancel: &CancelToken) -> Result<String> {
        if name.is_empty() {
            return Ok(self.0.root.clone());
        }
        ensure!(name.split('/').all(component), tr_static!("ssh-folder"));
        let path = format!("{}/{}", self.0.root.trim_end_matches('/'), name);
        // Do not follow directory links when walking a remote tree.
        let parent = path.rsplit_once('/').unwrap().0;
        if !parent.is_empty() && parent != self.0.root {
            let actual = run(cancel, async {
                Ok(self.0.client.canonicalize(parent).await?)
            })?;
            ensure!(actual == parent, tr_static!("ssh-folder"));
        }
        Ok(path)
    }
    fn attrs(&self, path: &str, cancel: &CancelToken) -> Result<Option<FileAttributes>> {
        run(cancel, async {
            match self.0.client.symlink_metadata(path).await {
                Ok(a) => Ok(Some(a)),
                Err(Error::Status(status)) if status.status_code == StatusCode::NoSuchFile => {
                    Ok(None)
                }
                Err(e) => Err(e.into()),
            }
        })
    }
    fn reader(&self, path: &str, cancel: &CancelToken) -> Result<RemoteFile> {
        let meta = self
            .attrs(path, cancel)?
            .context(tr_static!("ssh-missing"))?;
        ensure!(meta.is_regular(), tr_static!("ssh-regular"));
        let file = run(cancel, async { Ok(self.0.client.open(path).await?) })?;
        Ok(RemoteFile {
            size: meta.len(),
            reader: Box::new(Reader {
                file,
                cancel: cancel.clone(),
                _keep_alive: self.clone(),
            }),
        })
    }
    // SFTP v3 timestamps have one-second granularity. A digest also detects
    // same-length edits made within that second.
    fn version(&self, path: &str, cancel: &CancelToken) -> Result<Option<ObjectVersion>> {
        let Some(a) = self.attrs(path, cancel)? else {
            return Ok(None);
        };
        let etag = if a.is_dir() {
            String::new()
        } else {
            let mut file = self.reader(path, cancel)?;
            let mut hash = Sha256::new();
            let count = io::copy(&mut file.reader, &mut hash)?;
            ensure!(count == a.len(), tr_static!("ssh-changed"));
            format!("{:x}", hash.finalize())
        };
        Ok(Some(ObjectVersion {
            etag,
            modified_ms: u64::from(a.mtime.unwrap_or_default()) * 1000,
            size: a.len(),
            directory: a.is_dir(),
        }))
    }
    fn publish(
        &self,
        name: &str,
        mut upload: Upload<'_>,
        cancel: &CancelToken,
    ) -> Result<ObjectVersion> {
        let path = self.path(name, cancel)?;
        let temp = self.path(&staging_path(name), cancel)?;
        let client = &self.0.client;
        let previous = upload.previous;
        let meta = self.attrs(&path, cancel)?;
        ensure!(
            meta.is_some() == previous.is_some() && meta.as_ref().is_none_or(|a| a.is_regular()),
            tr_static!("ssh-changed")
        );
        let mut attrs = FileAttributes::empty();
        attrs.permissions = Some(0o600);
        let mut out = run(cancel, async {
            Ok(client
                .open_with_flags_and_attributes(
                    temp.as_str(),
                    OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
                    attrs,
                )
                .await?)
        })?;
        let result = (|| -> Result<_> {
            let mut digest = Sha256::new();
            pump(&mut upload, cancel, |chunk| {
                digest.update(chunk);
                run(cancel, async {
                    out.write_all(chunk).await?;
                    Ok(())
                })
            })?;
            let staged = run(cancel, async {
                out.flush().await?;
                if let Some(mode) = meta.and_then(|m| m.permissions) {
                    let mut attrs = FileAttributes::empty();
                    attrs.permissions = Some(mode & 0o777);
                    out.set_metadata(attrs).await?;
                }
                let attrs = out.metadata().await?;
                out.close().await?;
                Ok(attrs)
            })?;
            ensure!(staged.len() == upload.size, tr_static!("ssh-changed"));
            ensure!(
                self.version(&path, cancel)?.as_ref() == previous,
                tr_static!("ssh-changed")
            );
            run(cancel, async {
                if previous.is_some() {
                    ensure!(
                        client.posix_rename(temp.as_str(), path.as_str()).await?,
                        tr_static!("ssh-replace")
                    );
                } else {
                    client.rename(temp.as_str(), path.as_str()).await?;
                }
                Ok(())
            })?;
            Ok(ObjectVersion {
                etag: format!("{:x}", digest.finalize()),
                size: upload.size,
                modified_ms: u64::from(staged.mtime.unwrap_or_default()) * 1000,
                directory: false,
            })
        })();
        if result.is_err() {
            let _ = run(&CancelToken::new(), async {
                Ok(client.remove_file(temp).await?)
            });
        }
        result
    }
}

impl super::Backend for Backend {
    fn upload_publication(&self) -> UploadPublication {
        UploadPublication::VersionCheckThenRename
    }
    fn entries(&self, name: &str, cancel: &CancelToken) -> Result<Vec<Entry>> {
        let path = self.path(name, cancel)?;
        ensure!(
            self.attrs(&path, cancel)?.is_some_and(|m| m.is_dir()),
            tr_static!("ssh-folder")
        );
        run(cancel, async {
            let entries = self.0.client.read_dir(path).await?;
            entries
                .map(|entry| {
                    let name = entry.file_name();
                    ensure!(component(&name), tr_static!("ssh-folder"));
                    let a = entry.metadata();
                    Ok(Entry {
                        name,
                        directory: a.is_dir(),
                        size: a.len(),
                        modified_ms: u64::from(a.mtime.unwrap_or_default()) * 1000,
                    })
                })
                .collect()
        })
    }
    fn open(&self, name: &str, cancel: &CancelToken) -> Result<RemoteFile> {
        self.reader(&self.path(name, cancel)?, cancel)
    }
    fn open_snapshot(
        &self,
        name: &str,
        version: &ObjectVersion,
        cancel: &CancelToken,
    ) -> Result<RemoteFile> {
        let path = self.path(name, cancel)?;
        let mut file = self.reader(&path, cancel)?;
        let mut hash = Sha256::new();
        ensure!(
            !version.directory
                && file.size == version.size
                && io::copy(&mut file.reader, &mut hash)? == version.size
                && format!("{:x}", hash.finalize()) == version.etag
                && self
                    .attrs(&path, cancel)?
                    .is_some_and(
                        |a| u64::from(a.mtime.unwrap_or_default()) * 1000 == version.modified_ms
                    ),
            tr_static!("ssh-changed")
        );
        file.reader.rewind()?;
        Ok(file)
    }
    fn open_document(
        &self,
        name: &str,
        cancel: &CancelToken,
    ) -> Result<(RemoteFile, Option<Arc<dyn EditTarget>>)> {
        let path = self.path(name, cancel)?;
        let mut file = self.reader(&path, cancel)?;
        let mut hash = Sha256::new();
        ensure!(
            io::copy(&mut file.reader, &mut hash)? == file.size,
            tr_static!("ssh-changed")
        );
        file.reader.rewind()?;
        let a = self
            .attrs(&path, cancel)?
            .context(tr_static!("ssh-missing"))?;
        let revision = ObjectVersion {
            etag: format!("{:x}", hash.finalize()),
            modified_ms: u64::from(a.mtime.unwrap_or_default()) * 1000,
            size: file.size,
            directory: false,
        };
        Ok((
            file,
            Some(Arc::new(Document {
                backend: self.clone(),
                retry: AtomicBool::new(false),
                path: name.to_owned(),
                revision,
            })),
        ))
    }
    fn upload_version(&self, name: &str, cancel: &CancelToken) -> Result<Option<ObjectVersion>> {
        self.version(&self.path(name, cancel)?, cancel)
    }
    fn upload(&self, name: &str, upload: Upload<'_>, cancel: &CancelToken) -> Result<()> {
        self.publish(name, upload, cancel).map(|_| ())
    }
    fn create_dir(&self, name: &str, cancel: &CancelToken) -> Result<()> {
        let path = self.path(name, cancel)?;
        run(cancel, async { Ok(self.0.client.create_dir(path).await?) })
    }
    fn remove(&self, name: &str, expected: &ObjectVersion, cancel: &CancelToken) -> Result<()> {
        let path = self.path(name, cancel)?;
        ensure!(
            self.version(&path, cancel)?.as_ref() == Some(expected),
            tr_static!("ssh-changed")
        );
        run(cancel, async {
            if expected.directory {
                self.0.client.remove_dir(path).await?;
            } else {
                self.0.client.remove_file(path).await?;
            }
            Ok(())
        })
    }
    fn transfer(
        &self,
        from: &str,
        to: &str,
        op: NativeTransfer<'_>,
        cancel: &CancelToken,
    ) -> Result<bool> {
        if !op.moving || op.previous.is_some() {
            return Ok(false);
        }
        let source = self.path(from, cancel)?;
        let target = self.path(to, cancel)?;
        ensure!(
            self.version(&source, cancel)?.as_ref() == Some(op.source),
            tr_static!("ssh-changed")
        );
        run(cancel, async {
            self.0.client.rename(source, target).await?;
            Ok(true)
        })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::Backend as _;
    use std::{fs, path::Path};

    #[test]
    fn openssh_subsystem_roundtrip() -> Result<()> {
        let Some(server) = [
            "/usr/libexec/sftp-server",
            "/usr/lib/openssh/sftp-server",
            "/usr/libexec/openssh/sftp-server",
        ]
        .into_iter()
        .find(|s| Path::new(s).exists()) else {
            if std::env::var_os("DOTDIR_REQUIRE_SFTP_SERVER").is_some() {
                anyhow::bail!("Missing sftp-server")
            }
            eprintln!("Skipping OpenSSH integration fixture, no local sftp-server");
            return Ok(());
        };
        let dir = tempfile::tempdir()?;
        let c = CancelToken::new();
        let backend = Backend::start(Command::new(server), dir.path().to_str().unwrap(), &c)?;
        backend.create_dir("test", &c)?;
        let name = "test/中文 it's $5.txt";
        let path = dir.path().join(name);
        let mut data = io::Cursor::new(vec![b'A'; 300_000]);
        let mut progress = 0;
        backend.upload(
            name,
            Upload {
                reader: &mut data,
                size: 300_000,
                previous: None,
                progress: &mut |n| progress = n,
            },
            &c,
        )?;
        assert_eq!(progress, 300_000);
        assert_eq!(backend.entries("test", &c)?[0].name, "中文 it's $5.txt");
        let (mut file, target) = backend.open_document(name, &c)?;
        file.reader.seek(SeekFrom::End(-2))?;
        let mut bytes = vec![];
        file.reader.read_to_end(&mut bytes)?;
        assert_eq!(bytes, b"AA");
        let target = target.unwrap().save(b"first".to_vec(), &c)?;
        let target = target.save(b"later".to_vec(), &c)?;
        let old = backend.upload_version(name, &c)?.unwrap();
        assert_eq!(backend.open_snapshot(name, &old, &c)?.size, 5);
        fs::write(&path, "other")?;
        assert!(backend.open_snapshot(name, &old, &c).is_err());
        assert!(target.save(b"wrong".to_vec(), &c).is_err());
        assert_eq!(fs::read(&path)?, b"other");
        assert_eq!(fs::read_dir(dir.path().join("test"))?.count(), 1);
        let previous = backend.upload_version(name, &c)?.unwrap();
        let op = NativeTransfer {
            source: &previous,
            previous: None,
            moving: true,
        };
        assert!(backend.transfer(name, "test/new", op, &c)?);
        backend.remove("test/new", &previous, &c)?;
        let dir_meta = backend.upload_version("test", &c)?.unwrap();
        backend.remove("test", &dir_meta, &c)?;
        std::os::unix::fs::symlink(dir.path(), dir.path().join("loop"))?;
        assert!(backend.entries("loop", &c).is_err());
        assert!(backend.open("../file", &c).is_err());
        let mut restricted = Command::new(server);
        restricted.arg("-R");
        let readonly = Backend::start(restricted, dir.path().to_str().unwrap(), &c)?;
        assert!(readonly.entries("", &c).is_ok());
        assert!(readonly.create_dir("denied", &c).is_err());
        assert!(!dir.path().join("denied").exists());
        c.cancel();
        assert!(backend.entries("", &c).is_err());
        Ok(())
    }
    #[test]
    #[ignore = "run with scripts/test-ssh.py and a disposable SSH server"]
    fn authenticated_ssh_fixture() -> Result<()> {
        let config = std::env::var("DOTDIR_TEST_SSH_CONFIG")?;
        let profile: Profile =
            serde_json::from_str(r#"{"protocol":"sftp","host":"fixture","name":"test"}"#)?;
        let c = CancelToken::new();
        let mut profile = profile;
        profile
            .fields
            .insert("fixture-config".into(), config.clone());
        let connect = || Backend::connect(&profile, &c);
        let mut interactive = Command::new(ssh::executable());
        interactive
            .args(["-F", &config])
            .args(ssh::arguments(&profile, None)?)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env("SSH_ASKPASS", Path::new(&config).with_file_name("askpass"));
        assert_eq!(
            Backend::start(interactive, "/", &c)?.entries("", &c)?.len(),
            4
        );
        // The server drops exactly one connection in each phase. Only
        // explicitly requested reads may start a new session.
        assert!(connect()?.entries("listing", &c).is_err());
        let started = std::time::Instant::now();
        let session = connect()?;
        let connected = started.elapsed();
        let list = std::time::Instant::now();
        assert_eq!(session.entries("listing", &c)?.len(), 1000);
        eprintln!(
            "SFTP loopback handshake_us={} list_1000_us={}",
            connected.as_micros(),
            list.elapsed().as_micros()
        );
        let mut data = vec![];
        assert!(
            session
                .open("preview", &c)?
                .reader
                .read_to_end(&mut data)
                .is_err()
        );
        let session = connect()?;
        let read = std::time::Instant::now();
        session.open("preview", &c)?.reader.read_to_end(&mut data)?;
        assert_eq!(data, vec![b'x'; 65536]);
        eprintln!(
            "SFTP loopback payload_bytes={} read_us={}",
            data.len(),
            read.elapsed().as_micros()
        );
        let backend = connect()?;
        let (_, edit) = backend.open_document("fixture.txt", &c)?;
        let edit = edit.unwrap();
        assert!(edit.save(vec![b'!'; 256 * 1024], &c).is_err());
        let mut original = String::new();
        connect()?
            .open("fixture.txt", &c)?
            .reader
            .read_to_string(&mut original)?;
        assert_eq!(original, "old");
        edit.save(b"saved remotely".to_vec(), &c)?;
        let (_, edit) = connect()?.open_document("lost-ack", &c)?;
        let edit = edit.unwrap();
        assert!(edit.save(b"new".to_vec(), &c).is_err());
        // Same size and possibly same mtime. The stale digest must still
        // block an explicit retry after the server committed the first save.
        assert!(edit.save(b"bad".to_vec(), &c).is_err());
        let mut via = profile.clone();
        via.fields.insert("host".into(), "via-jump".into());
        Backend::connect(&via, &c)?.open("fixture.txt", &c)?;
        drop(backend);
        let mut text = String::new();
        connect()?
            .open("fixture.txt", &c)?
            .reader
            .read_to_string(&mut text)?;
        assert_eq!(text, "saved remotely");
        let mut files_only = profile.clone();
        files_only.fields.insert("host".into(), "files-only".into());
        let mut contents = String::new();
        Backend::connect(&files_only, &c)?
            .open("fixture.txt", &c)?
            .reader
            .read_to_string(&mut contents)?;
        assert_eq!(contents, "saved remotely");
        let denied = std::process::Command::new(ssh::executable())
            .args(["-F", &config, "-oBatchMode=yes"])
            .args(ssh::arguments(
                &files_only,
                Some(&["remote folder".into()]),
            )?)
            .output()?;
        assert_eq!(denied.status.code(), Some(1));
        let output = std::process::Command::new(ssh::executable())
            .args(["-F", &config, "-oBatchMode=yes"])
            .args(ssh::arguments(&profile, Some(&["remote folder".into()]))?)
            .output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("shell-ok"));
        // Ignore the user and system known_hosts files entirely for the fixture.
        std::fs::write(
            Path::new(&config).with_file_name("known_hosts"),
            std::fs::read(Path::new(&config).with_file_name("rotated"))?,
        )?;
        assert!(connect().is_err(), "changed host key must fail closed");
        Ok(())
    }
}
