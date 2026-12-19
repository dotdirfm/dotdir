use anyhow::{Context, Result, bail, ensure};
use dotdir_core::copy::CancelToken;
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Seek},
    sync::Arc,
};
use url::Url;
use zeroize::Zeroizing;
pub mod askpass;
mod client;
pub mod forward;
pub mod ssh;
pub mod wire;
#[derive(schemars::JsonSchema, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    /// Provider scheme, such as `webdav` or a scheme contributed by an
    /// installed remote extension.
    pub protocol: String,
    pub name: String,
    /// Protocol-specific connection fields, declared by the provider.
    #[serde(flatten)]
    pub fields: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_id: Option<String>,
}

pub fn component(name: &str) -> bool {
    !name.is_empty()
        && !matches!(name, "." | "..")
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\'))
}

impl Profile {
    pub fn new_credential_id() -> String {
        uuid::Uuid::new_v4().to_string()
    }

    pub fn field(&self, id: &str) -> &str {
        self.fields.get(id).map_or("", String::as_str)
    }

    pub fn endpoint(&self) -> &str {
        self.field("endpoint")
    }

    pub fn root(&self) -> &str {
        self.field("root")
    }

    pub fn user(&self) -> &str {
        self.field("user")
    }

    pub fn share(&self) -> &str {
        self.field("share")
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            component(&self.protocol) && !self.protocol.contains(['@', '#', '?']),
            "Invalid remote protocol"
        );
        ensure!(
            component(&self.name) && !self.name.contains(['@', '#', '?']),
            "Enter a connection name without slashes or URL delimiters"
        );
        let root = self.root().trim_matches('/');
        ensure!(
            root.is_empty() || root.split('/').all(component),
            "Invalid remote root path"
        );

        if !self.endpoint().is_empty() {
            let endpoint = Url::parse(self.endpoint()).context("Enter a complete server URL")?;
            ensure!(endpoint.host().is_some(), "Enter a complete server URL");
            ensure!(
                endpoint.username().is_empty()
                    && endpoint.password().is_none()
                    && endpoint.query().is_none()
                    && endpoint.fragment().is_none(),
                "Use the credential fields for sign-in details"
            );
        }
        Ok(())
    }

    fn credential(&self, namespace: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(
            &format!("dev.dotdir.native.remote.{namespace}"),
            self.credential_id
                .as_deref()
                .context("Missing credential reference")?,
        )
        .context("Accessing the system credential store")
    }

    pub fn save_secret(&self, namespace: &str, secret: &str) -> Result<()> {
        ensure!(!secret.is_empty(), "Enter a password or secret access key");
        self.credential(namespace)?
            .set_password(secret)
            .context("Saving to the system credential store")
    }

    pub fn remove_secret(&self, namespace: &str) -> Result<()> {
        match self.credential(namespace)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(error).context("Removing the saved credential"),
        }
    }

    pub fn connect(
        &self,
        program: &std::path::Path,
        namespace: &str,
        cancel: &CancelToken,
    ) -> Result<Connection> {
        self.validate()?;
        let secret = if self.credential_id.is_some() {
            Zeroizing::new(
                self.credential(namespace)?
                    .get_password()
                    .context("Reading the saved credential")?,
            )
        } else {
            Zeroizing::new(String::new())
        };
        self.connect_with_secret(program, &secret, cancel)
    }

    pub fn connect_with_secret(
        &self,
        program: &std::path::Path,
        secret: &str,
        cancel: &CancelToken,
    ) -> Result<Connection> {
        self.validate()?;
        client::connect(program, self, secret, cancel, None)
    }
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub directory: bool,
    pub size: u64,
    pub modified_ms: u64,
}

pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

pub struct RemoteFile {
    pub size: u64,
    pub reader: Box<dyn ReadSeek>,
}

pub trait EditTarget: Send + Sync {
    fn save(&self, bytes: Vec<u8>, cancel: &CancelToken) -> Result<Arc<dyn EditTarget>>;
}

#[derive(Serialize, Deserialize, Clone, Debug, Eq, PartialEq)]
pub struct ObjectVersion {
    pub etag: String,
    pub modified_ms: u64,
    pub size: u64,
    pub directory: bool,
}

pub struct NativeTransfer<'a> {
    pub source: &'a ObjectVersion,
    pub previous: Option<&'a ObjectVersion>,
    pub moving: bool,
}

pub struct Upload<'a> {
    pub reader: &'a mut dyn ReadSeek,
    pub size: u64,
    pub previous: Option<&'a ObjectVersion>,
    pub progress: &'a mut dyn FnMut(u64),
}

/// How an upload claims its destination. This describes the request sent
/// to the server, which may have weaker semantics than a local filesystem.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadPublication {
    VersionCheckThenRename,
    WebDavMove,
    SmbRename,
    ConditionalObjectWrite,
}

pub trait Backend: Send + Sync {
    /// Last known health of the shared metadata session. Never probe the
    /// network or wait for a request from the rendering thread.
    fn metadata_connected(&self) -> bool {
        true
    }
    fn upload_publication(&self) -> UploadPublication;

    fn entries(&self, path: &str, cancel: &CancelToken) -> Result<Vec<Entry>>;
    fn open(&self, path: &str, cancel: &CancelToken) -> Result<RemoteFile>;
    fn open_snapshot(
        &self,
        path: &str,
        _: &ObjectVersion,
        cancel: &CancelToken,
    ) -> Result<RemoteFile> {
        self.open(path, cancel)
    }
    fn open_document(
        &self,
        path: &str,
        cancel: &CancelToken,
    ) -> Result<(RemoteFile, Option<Arc<dyn EditTarget>>)> {
        Ok((self.open(path, cancel)?, None))
    }
    fn upload_version(&self, _: &str, _: &CancelToken) -> Result<Option<ObjectVersion>> {
        bail!("This filesystem does not support uploads")
    }
    fn upload(&self, _: &str, _: Upload<'_>, _: &CancelToken) -> Result<()> {
        bail!("This filesystem does not support uploads")
    }
    fn create_dir(&self, path: &str, cancel: &CancelToken) -> Result<()>;
    fn remove(&self, path: &str, expected: &ObjectVersion, cancel: &CancelToken) -> Result<()>;
    fn transfer(&self, _: &str, _: &str, _: NativeTransfer<'_>, _: &CancelToken) -> Result<bool> {
        Ok(false)
    }
}

#[derive(Clone)]
pub struct Connection(pub Arc<dyn Backend>);

impl Connection {
    pub fn upload_publication(&self) -> UploadPublication {
        self.0.upload_publication()
    }

    pub fn entries(&self, path: &[String], cancel: &CancelToken) -> Result<Vec<Entry>> {
        ensure!(
            path.iter().all(|part| component(part)),
            "Invalid remote path"
        );
        self.0.entries(&path.join("/"), cancel)
    }

    pub fn open(&self, path: &[String], cancel: &CancelToken) -> Result<RemoteFile> {
        ensure!(
            !path.is_empty() && path.iter().all(|part| component(part)),
            "Invalid remote file"
        );
        self.0.open(&path.join("/"), cancel)
    }

    pub fn open_snapshot(
        &self,
        path: &[String],
        version: &ObjectVersion,
        cancel: &CancelToken,
    ) -> Result<RemoteFile> {
        self.0.open_snapshot(&file_key(path)?, version, cancel)
    }

    pub fn open_document(
        &self,
        path: &[String],
        cancel: &CancelToken,
    ) -> Result<(RemoteFile, Option<Arc<dyn EditTarget>>)> {
        ensure!(
            !path.is_empty() && path.iter().all(|part| component(part)),
            "Invalid remote file"
        );
        self.0.open_document(&path.join("/"), cancel)
    }

    pub fn upload_version(
        &self,
        path: &[String],
        cancel: &CancelToken,
    ) -> Result<Option<ObjectVersion>> {
        self.0.upload_version(&file_key(path)?, cancel)
    }

    pub fn upload(&self, path: &[String], upload: Upload<'_>, cancel: &CancelToken) -> Result<()> {
        self.0.upload(&file_key(path)?, upload, cancel)
    }

    pub fn create_dir(&self, path: &[String], cancel: &CancelToken) -> Result<()> {
        self.0.create_dir(&file_key(path)?, cancel)
    }

    pub fn remove(
        &self,
        path: &[String],
        expected: &ObjectVersion,
        cancel: &CancelToken,
    ) -> Result<()> {
        self.0.remove(&file_key(path)?, expected, cancel)
    }

    pub fn transfer(
        &self,
        from: &[String],
        to: &[String],
        operation: NativeTransfer<'_>,
        cancel: &CancelToken,
    ) -> Result<bool> {
        self.0
            .transfer(&file_key(from)?, &file_key(to)?, operation, cancel)
    }
}

fn file_key(path: &[String]) -> Result<String> {
    ensure!(
        !path.is_empty() && path.iter().all(|part| component(part)),
        "Invalid remote file"
    );
    Ok(path.join("/"))
}
