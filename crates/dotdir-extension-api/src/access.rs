//! Host service access for DotDir guests. Providing a service grants no access to others.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Permission {
    DocumentsRead,
    DocumentsWrite,
    FilesystemRead,
    FilesystemWrite,
    Context,
    Storage,
    Status,
    Progress,
    Notifications,
    Notebooks,
    Debugging,
    Testing,
    Tasks,
    Terminal,
}
pub type Permissions = std::collections::BTreeSet<Permission>;

impl Permission {
    pub fn authorize(self, granted: &Permissions, allowed: bool, trusted: bool) -> Result<()> {
        ensure!(allowed, "Extension access revoked");
        ensure!(
            granted.contains(&self),
            "Missing extension permission {self:?}"
        );
        ensure!(
            trusted
                || !matches!(
                    self,
                    Self::FilesystemWrite
                        | Self::DocumentsWrite
                        | Self::Notebooks
                        | Self::Debugging
                        | Self::Tasks
                        | Self::Testing
                        | Self::Terminal
                ),
            "Workspace is not trusted"
        );
        Ok(())
    }
}

#[test]
fn permissions_are_explicit_and_never_override_policy_or_trust() {
    use Permission::*;
    assert!(Terminal.authorize(&[Terminal].into(), true, false).is_err());
    let set = Permissions::from([DocumentsRead, FilesystemWrite]);
    assert!(DocumentsRead.authorize(&set, true, false).is_ok());
    assert!(DocumentsRead.authorize(&set, false, true).is_err());
    assert!(DocumentsWrite.authorize(&set, true, true).is_err());
    assert!(FilesystemWrite.authorize(&set, true, false).is_err());
    assert!(FilesystemWrite.authorize(&set, true, true).is_ok());
    assert!(serde_json::from_str::<Permissions>(r#"["*"]"#).is_err());
}
