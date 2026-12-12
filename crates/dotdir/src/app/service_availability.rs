//! Combine the selected release's declarations with the current inventory.
//! Registration means the host can dispatch a request, not that a process is running.
use super::DotDir;
use crate::open_vsx_features::{Feature, GuestService, Support};
use dotdir_extension_api::providers::Capability;

fn state(
    service: GuestService,
    installed: bool,
    block: Option<&str>,
    ready: impl FnOnce() -> Result<(), String>,
) -> (Support, String) {
    if matches!(service, GuestService::Unknown | GuestService::Browser) {
        return (
            Support::Unsupported,
            "No compatible host for this declaration.".into(),
        );
    }
    if !installed {
        return (Support::Declared, "This version is not installed.".into());
    }
    if let Some(reason) = block {
        return (Support::Blocked, reason.into());
    }
    match ready() {
        Ok(()) => (Support::Available, String::new()),
        Err(reason) => (Support::Blocked, reason),
    }
}
impl DotDir {
    pub(crate) fn service_availability(
        &self,
        declarations: &[(String, GuestService)],
    ) -> Vec<Feature> {
        let Some(entry) = self.market.selected.as_ref() else {
            return vec![];
        };
        let id = entry.id();
        let package = self.market.installed.get(&id);
        let installed =
            package.is_some_and(|p| self.market.installed_only || p.entry.version == entry.version);
        let mut block = self
            .config_catalog
            .policy_blocks
            .get(&id)
            .map(String::as_str);
        if let Some(p) = package {
            if p.verification_failed {
                block = Some("Package verification failed.")
            } else if p.incompatible {
                block = Some("Update this extension to use its services.")
            } else if p.requires_enablement && !p.projected && !self.settings.vscode.enabled(&id) {
                block = Some("Enable this extension to use its services.")
            }
        }
        let guest = self.extensions.iter().find(|e| e.manifest.id == id);
        let adapter = self.config_catalog.vscode_adapter.is_some();
        let allowed = !crate::policy::current().restricts_packages();
        declarations
            .iter()
            .map(|(label, service)| {
                let service = *service;
                use GuestService::*;
                let (support, detail) = state(service, installed, block, || {
                    let available = match service {
                        Native(Capability::Commands) | QuickJs => allowed && guest.is_some(),
                        Native(role) => self.native_services.provides(&id, role),
                        Access(permission) => {
                            let guest = guest.ok_or("No active command guest.")?;
                            return permission
                                .authorize(
                                    &guest.manifest.permissions,
                                    allowed,
                                    self.guest_workspace_trusted(),
                                )
                                .map_err(|e| e.to_string());
                        }
                        Adapter => adapter,
                        VsCode => {
                            if !adapter {
                                return Err("Install and enable VS Code Compatibility.".into());
                            }
                            let ext = self
                                .vscode_extensions
                                .iter()
                                .find(|e| e.id == id)
                                .ok_or("Extension has no active registration.")?;
                            if !ext.available(self.extension_workspace_trusted()) {
                                return Err("Disabled in Restricted Mode.".into());
                            }
                            true
                        }
                        Unknown | Browser => false,
                    };
                    if available {
                        Ok(())
                    } else {
                        Err("No active registration for this service.".into())
                    }
                });
                Feature {
                    label: label.clone(),
                    detail,
                    support,
                    setting_id: None,
                    markdown: false,
                    section: if matches!(service, Access(_)) {
                        "Host permissions"
                    } else {
                        "Runtime"
                    }
                    .into(),
                }
            })
            .collect()
    }
}

#[test]
fn availability_requires_the_selected_release_and_current_registration() {
    use crate::open_vsx_features::services;
    let list = services(
        &serde_json::json!({"dotdirNative":{"protocol":1,"capabilities":["commands"]},"contributes":{"guestCommands":[]},"dotdirPermissions":["status","bad"]}),
    );
    assert_eq!(list.len(), 3);
    let role = list[0].1;
    assert_eq!(role, GuestService::Native(Capability::Commands));
    assert_eq!(state(role, false, None, || panic!()).0, Support::Declared);
    assert_eq!(
        state(role, true, Some("Policy"), || panic!()).0,
        Support::Blocked
    );
    assert_eq!(state(role, true, None, || Ok(())).0, Support::Available);
    assert_eq!(
        state(list[1].1, true, None, || Err("Revoked".into())).0,
        Support::Blocked
    );
    assert_eq!(
        state(list[2].1, true, None, || panic!()).0,
        Support::Unsupported
    );
}
