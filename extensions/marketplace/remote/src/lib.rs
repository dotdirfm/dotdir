use anyhow::{Context, Result, bail, ensure};
use dotdir_core::copy::CancelToken;

use std::sync::Arc;
#[cfg(any(feature = "ftp", feature = "webdav", feature = "s3", feature = "smb"))]
use std::{future::Future, sync::LazyLock, time::Duration};

#[cfg(any(feature = "ftp", feature = "webdav", feature = "s3"))]
mod dal;
#[cfg(feature = "ftp")]
mod ftp;
#[cfg(feature = "smb")]
mod samba;
#[cfg(feature = "webdav")]
mod webdav;

pub use dotdir_remote_api::*;
mod server;
pub use server::serve;
trait Connect {
    fn connect_backend(&self, secret: &str, cancel: &CancelToken) -> Result<Connection>;
}
impl Connect for Profile {
    fn connect_backend(&self, secret: &str, cancel: &CancelToken) -> Result<Connection> {
        self.validate()?;
        #[cfg(any(feature = "webdav", feature = "s3"))]
        {
            static HTTP_SETUP: std::sync::Once = std::sync::Once::new();
            HTTP_SETUP.call_once(|| {
                let _ = rustls::crypto::ring::default_provider().install_default();
                opendal_http_transport_reqwest::install_default();
            });
        }
        let _ = (secret, cancel);
        match self.protocol {
            #[cfg(feature = "ftp")]
            Protocol::Ftp => Ok(Connection(Arc::new(ftp::Backend::new(self, secret)?))),
            #[cfg(feature = "webdav")]
            Protocol::WebDav => Ok(Connection(Arc::new(webdav::Backend::new(self, secret)?))),
            #[cfg(feature = "s3")]
            Protocol::S3 => Ok(Connection(Arc::new(dal::Backend::s3(self, secret)?))),
            #[cfg(feature = "smb")]
            Protocol::Smb => Ok(Connection(Arc::new(samba::Backend::connect(
                self, secret, cancel,
            )?))),
            #[allow(unreachable_patterns)]
            _ => bail!("{} support is disabled", self.protocol.label()),
        }
    }
}

#[cfg(any(feature = "ftp", feature = "smb", feature = "webdav"))]
fn staging_path(path: &str) -> String {
    let name = format!(".dotdir-upload-{}", uuid::Uuid::new_v4());
    path.rsplit_once('/')
        .map_or(name.clone(), |(parent, _)| format!("{parent}/{name}"))
}

#[cfg(any(feature = "ftp", feature = "smb", feature = "webdav"))]
fn pump(
    upload: &mut Upload<'_>,
    cancel: &CancelToken,
    mut write: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let mut bytes = vec![0; 256 * 1024];
    let mut offset = 0;
    while offset < upload.size {
        ensure!(!cancel.is_cancelled(), "Remote operation cancelled");
        let count = (upload.size - offset).min(bytes.len() as u64) as usize;
        upload.reader.read_exact(&mut bytes[..count])?;
        write(&bytes[..count])?;
        offset += count as u64;
        (upload.progress)(offset);
    }
    Ok(())
}

#[cfg(any(feature = "ftp", feature = "webdav", feature = "s3", feature = "smb"))]
static RUNTIME: LazyLock<std::io::Result<tokio::runtime::Runtime>> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("dotdir-remote")
        .enable_all()
        .build()
});

#[cfg(any(feature = "ftp", feature = "webdav", feature = "s3", feature = "smb"))]
fn run<T>(cancel: &CancelToken, future: impl Future<Output = Result<T>>) -> Result<T> {
    ensure!(!cancel.is_cancelled(), "Remote operation cancelled");
    let runtime = RUNTIME
        .as_ref()
        .map_err(|e| anyhow::anyhow!("Starting remote I/O: {e}"))?;
    runtime.block_on(async {
        tokio::select! {
            result = tokio::time::timeout(Duration::from_secs(30), future) => {
                result.context("Remote server timed out")?
            }
            _ = async {
                while !cancel.is_cancelled() {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            } => bail!("Remote operation cancelled"),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{Connect, Profile, Protocol};
    use dotdir_core::copy::CancelToken;
    use std::io::{Read, Seek, SeekFrom};

    #[test]
    #[cfg(feature = "webdav")]
    fn rejects_credentials_in_the_endpoint() {
        let profile: Profile = serde_json::from_str(
            r#"{
            "protocol":"webdav",
            "name":"office",
            "endpoint":"https://user:pw@server.example/dav"
        }"#,
        )
        .unwrap();
        assert!(profile.validate().is_err());
    }

    #[test]
    #[ignore = "requires local protocol servers configured in DOTDIR_TEST_REMOTE_PROFILES"]
    fn reads_and_seeks_on_configured_servers() {
        let profiles: Vec<Profile> = serde_json::from_slice(
            &std::fs::read(std::env::var_os("DOTDIR_TEST_REMOTE_PROFILES").unwrap()).unwrap(),
        )
        .unwrap();
        let secret = std::env::var("DOTDIR_TEST_REMOTE_SECRET").unwrap();
        let names: Vec<_> = profiles.iter().map(|profile| profile.protocol).collect();
        assert!(
            Protocol::ALL
                .into_iter()
                .all(|protocol| names.contains(&protocol))
        );
        let expected: Vec<_> = (0..2 * 1024 * 1024 + 17).map(|i| (i % 251) as u8).collect();
        for profile in profiles.into_iter() {
            let cancel = CancelToken::new();
            let connection = profile
                .connect_backend(&secret, &cancel)
                .unwrap_or_else(|error| panic!("Connecting to {}: {error:#}", profile.name));
            let listing = connection
                .entries(&[], &cancel)
                .unwrap_or_else(|error| panic!("Listing {}: {error:#}", profile.name));
            assert!(
                listing
                    .iter()
                    .any(|entry| entry.name == "folder" && entry.directory),
                "{}",
                profile.name
            );
            let path = ["folder".to_owned(), "sample.bin".to_owned()];
            let mut file = connection
                .open(&path, &cancel)
                .unwrap_or_else(|error| panic!("Opening {}: {error:#}", profile.name));
            assert_eq!(file.size, expected.len() as u64, "{}", profile.name);
            file.reader.seek(SeekFrom::End(-17)).unwrap();
            let mut suffix = [0; 17];
            file.reader
                .read_exact(&mut suffix)
                .unwrap_or_else(|error| panic!("Reading a range from {}: {error:#}", profile.name));
            assert_eq!(suffix, expected[expected.len() - 17..], "{}", profile.name);
            file.reader.rewind().unwrap();
            let mut contents = Vec::new();
            file.reader
                .read_to_end(&mut contents)
                .unwrap_or_else(|error| panic!("Streaming {}: {error:#}", profile.name));
            assert_eq!(contents, expected, "{}", profile.name);
            file.reader.rewind().unwrap();
            cancel.cancel();
            assert!(file.reader.read(&mut suffix).is_err(), "{}", profile.name);
            println!(
                "{} browsing, streaming, seeking, and cancellation passed",
                profile.name
            );
        }
    }
}
