//! Host service access for DotDir guests. Providing a service grants no access to others.
use crate::services::Request;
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
}
pub type Permissions = std::collections::BTreeSet<Permission>;

impl Permission {
    pub fn for_request(request: &Request) -> Result<Self> {
        use Request::*;
        Ok(match request {
            Snapshot { .. } | Watch { .. } => Self::DocumentsRead,
            Edit { .. } | SetSelection { .. } | Save { .. } => Self::DocumentsWrite,
            ReadText { .. } | ReadFile { .. } | Stat { .. } | ReadDirectory { .. } => {
                Self::FilesystemRead
            }
            WriteFile { .. }
            | WriteText { .. }
            | CreateDirectory { .. }
            | Delete { .. }
            | Rename { .. }
            | Copy { .. } => Self::FilesystemWrite,
            ContextKeys | EvaluateWhen { .. } => Self::Context,
            _ => anyhow::bail!("Unsupported guest service"),
        })
    }

    pub fn authorize(self, granted: &Permissions, allowed: bool, trusted: bool) -> Result<()> {
        ensure!(allowed, "Extension access revoked");
        ensure!(
            granted.contains(&self),
            "Missing extension permission {self:?}"
        );
        ensure!(
            trusted || !matches!(self, Self::FilesystemWrite | Self::DocumentsWrite),
            "Workspace is not trusted"
        );
        Ok(())
    }
}

#[test]
fn permissions_are_explicit_and_never_override_policy_or_trust() {
    use Permission::*;
    let set = Permissions::from([DocumentsRead, FilesystemWrite]);
    assert!(DocumentsRead.authorize(&set, true, false).is_ok());
    assert!(DocumentsRead.authorize(&set, false, true).is_err());
    assert!(DocumentsWrite.authorize(&set, true, true).is_err());
    assert!(FilesystemWrite.authorize(&set, true, false).is_err());
    assert!(FilesystemWrite.authorize(&set, true, true).is_ok());
    assert!(Permission::for_request(&Request::Languages).is_err());
    assert!(serde_json::from_str::<Permissions>(r#"["*"]"#).is_err());
}
