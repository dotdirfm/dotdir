//! Authority for an executable component comes from a signed provider's
//! declaration, never from a guest-supplied path, ID or list of permissions.
mod grants;
pub(crate) mod peers;
pub(crate) mod tools;
use super::*;
use dotdir_extension_api::access::Permission;
use dotdir_provider_api::{
    Cancellation, Worker,
    component::{MAX_BYTES, Operation, Reply, Request, World},
};
use serde_json::Value;
use std::{process::Command, time::Duration};

pub(crate) const RUNTIME: &str = "dotdirfm.wasm-runtime";

pub(super) struct Guest {
    manifest: Value,
    providers: Providers,
    component: Component,
}

pub(super) fn verified(root: &Path, id: &str, version: &str) -> Result<Option<Guest>> {
    let manifest = dotdir_extension_host::discovery::inventory(root)?;
    if manifest["dotdirNative"].get("component").is_none() {
        return Ok(None);
    }
    check_inventory(root, &manifest)?;
    dotdir_extension_host::discovery::check_manifest(root, &manifest)?;
    let identity = dotdir_extension_api::package::identity(&manifest)?;
    ensure!(
        format!("{}.{}", identity.publisher, identity.name) == id
            && identity.version == version
            && root.symlink_metadata()?.is_dir(),
        "Component identity changed"
    );
    let providers = providers(id, &manifest)?;
    let declaration = declaration(&manifest, &providers)?.context("Missing component")?;
    let component = Component::load(root, declaration)?;
    Ok(Some(Guest {
        manifest,
        providers,
        component,
    }))
}

impl Guest {
    pub(super) fn launch(self, directory: &Path, role: Capability) -> Result<ProviderLaunch> {
        ensure!(self.providers.contains(role), "Wrong component role");
        let runtime = crate::open_vsx::installed(directory)
            .remove(RUNTIME)
            .context("Missing WebAssembly runtime")?;
        let range = node_semver::Range::parse(
            self.manifest["dotdirDependencies"][RUNTIME]
                .as_str()
                .context("Missing runtime dependency")?,
        )?;
        ensure!(
            node_semver::Version::parse(&runtime.entry.version)?.satisfies(&range),
            "Incompatible WebAssembly runtime"
        );
        crate::open_vsx::verify_install(&runtime, &crate::policy::current())?;
        let worker = verify_provider(&runtime.root, &runtime.entry.version, RUNTIME)?;
        ensure!(
            worker.providers.contains(Capability::ComponentRuntime),
            "Invalid runtime"
        );
        Ok(ProviderLaunch {
            binary: cache_binary(directory, worker)?,
            digest: self.manifest["dotdirManifestSha256"].clone(),
            permissions: serde_json::from_value(
                self.manifest
                    .get("dotdirPermissions")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!([])),
            )?,
            component: Some(self.component),
        })
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Declaration {
    world: World,
    sha256: String,
    server: Option<Server>,
    #[serde(default, rename = "debugAdapters")]
    adapters: Vec<Adapter>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Adapter {
    pub command: String,
    pub id: String,
    pub binary: String,
    pub args: Vec<String>,
    pub setting: String,
    #[serde(default)]
    pub locators: Vec<String>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Server {
    #[serde(default, rename = "worktreeFiles")]
    files: Vec<String>,
    #[serde(default, rename = "workspaceConfiguration")]
    configuration: bool,
    #[serde(default)]
    labels: Vec<dotdir_provider_api::component::LabelTarget>,
    #[serde(default, rename = "settingsFor")]
    settings_for: Vec<String>,
    #[serde(default, rename = "settingsFrom")]
    settings_from: std::collections::BTreeMap<String, peers::Scope>,
    id: String,
    binary: String,
    tool: Option<tools::Tool>,
    args: Vec<String>,
}

pub(super) fn declaration(m: &Value, providers: &Providers) -> Result<Option<Declaration>> {
    let Some(value) = m["dotdirNative"].get("component") else {
        return Ok(None);
    };
    ensure!(
        m["dotdirNative"].get("platforms").is_none()
            && m["dotdirDependencies"][RUNTIME]
                .as_str()
                .is_some_and(|s| node_semver::Range::parse(s).is_ok()),
        "Components must depend on the shared WebAssembly runtime"
    );
    let declaration: Declaration = serde_json::from_value(value.clone())?;
    ensure!(
        declaration.sha256.len() == 64 && declaration.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid component digest"
    );
    ensure!(
        providers
            .iter()
            .all(|role| matches!(role, Capability::Commands | Capability::Language))
            && declaration.server.is_some() == providers.contains(Capability::Language),
        "Invalid component roles"
    );
    if !declaration.adapters.is_empty() {
        let mut commands = std::collections::BTreeSet::new();
        ensure!(
            declaration.world == World::Zed
                && providers.contains(Capability::Commands)
                && declaration.adapters.len() <= 16
                && m["dotdirPermissions"]
                    .as_array()
                    .is_some_and(|p| p.iter().any(|v| v == "debugging"))
                && m["dotdirPermissions"]
                    .as_array()
                    .is_some_and(|p| p.iter().any(|v| v == "context")),
            "Debug adapters require a Zed command and explicit debugging and context permissions"
        );
        for a in &declaration.adapters {
            ensure!(
                !a.id.is_empty()
                    && !a.setting.is_empty()
                    && !a.binary.is_empty()
                    && a.binary.len() <= 128
                    && !a.binary.starts_with('.')
                    && a.binary
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                    && a.args.len() <= 32
                    && a.args
                        .iter()
                        .all(|v| v.len() <= 256 && !v.chars().any(char::is_control))
                    && commands.insert(&a.command)
                    && m["contributes"]["guestCommands"]
                        .as_array()
                        .is_some_and(|c| c
                            .iter()
                            .any(|v| v["id"] == a.command && v["arguments"].is_null())),
                "Invalid debug adapter grant"
            );
        }
    }
    if let Some(server) = &declaration.server {
        grants::validate(server, declaration.world)?;
        peers::validate(server, declaration.world)?;
        let c = &m["contributes"]["languageService"];
        ensure!(
            m["contributes"].get("languageServices").is_none()
                && c["protocol"] == "lspV1"
                && c["executableSetting"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
                && c.get("projectInfo").is_none()
                && c.get("standardLibraries").is_none()
                && !server.id.is_empty()
                && !server.binary.is_empty()
                && server
                    .binary
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
                && server.binary != "."
                && server.binary != "..",
            "Invalid component language service"
        );
    }
    Ok(Some(declaration))
}

pub(crate) struct Component {
    declaration: Declaration,
    bytes: Vec<u8>,
}
impl Component {
    pub(super) fn load(root: &Path, declaration: Declaration) -> Result<Self> {
        let bytes = bytes(&root.join("extension.wasm"), MAX_BYTES as u64)?;
        ensure!(
            bytes.starts_with(b"\0asm\x0d\0\x01\0")
                && format!("{:x}", Sha256::digest(&bytes)) == declaration.sha256,
            "Component does not match signed package"
        );
        if let Some(tool) = declaration.server.as_ref().and_then(|s| s.tool.as_ref()) {
            node_semver::Range::parse(&tool.node)?;
            tool.check(root)?;
        }
        Ok(Self { declaration, bytes })
    }

    fn request(
        &self,
        binary: &Path,
        operation: Operation,
        stop: &Cancellation,
        grants: Option<grants::Grants>,
    ) -> Result<Reply> {
        ensure!(!stop.cancelled(), "Component cancelled");
        let timeout = match operation {
            Operation::Labels { .. } => 1,
            Operation::Additional { .. } => 10,
            _ => 30,
        };
        let mut worker = Worker::start(binary, "component")?;
        if let Some(grants) = grants {
            worker = worker.with_callback(move |workspace, request| {
                ensure!(workspace.is_none(), "Guest cannot choose workspace");
                grants.handle(serde_json::from_value(request)?)
            });
        }
        worker
            .request::<Result<Reply, String>>(
                &Request {
                    world: self.declaration.world,
                    module: STANDARD.encode(&self.bytes),
                    operation,
                },
                Duration::from_secs(timeout),
                stop,
            )?
            .map_err(anyhow::Error::msg)
    }

    pub(crate) fn adapter(&self, command: &str) -> Option<&Adapter> {
        self.declaration
            .adapters
            .iter()
            .find(|a| a.command == command)
    }
    pub(crate) fn debug(
        &self,
        runtime: &Path,
        adapter: &Adapter,
        config: Value,
        stop: &Cancellation,
    ) -> Result<Reply> {
        if config["request"] == "locator" {
            ensure!(
                adapter.locators.iter().any(|v| config["locator"] == *v),
                "Undeclared debug locator"
            );
        }
        self.request(
            runtime,
            Operation::Debug {
                adapter: adapter.id.clone(),
                binary: adapter.binary.clone(),
                config,
            },
            stop,
            None,
        )
    }

    pub(crate) fn arguments(
        &self,
        binary: &Path,
        id: String,
        spec: dotdir_provider_api::component::ArgumentSpec,
        args: Vec<String>,
        complete: bool,
        stop: &Cancellation,
    ) -> Result<Reply> {
        ensure!(
            self.declaration.world == World::Zed,
            "Expected a Zed component"
        );
        let reply = self.request(
            binary,
            Operation::Arguments {
                id,
                spec,
                args,
                complete,
            },
            stop,
            None,
        )?;
        ensure!(reply.valid_arguments(complete), "Invalid argument response");
        Ok(reply)
    }

    pub(crate) fn command(
        &self,
        binary: &Path,
        id: String,
        settings: Value,
        stop: &Cancellation,
    ) -> Result<String> {
        match self.request(binary, Operation::Command { id, settings }, stop, None)? {
            Reply::Message { text } => Ok(text),
            _ => anyhow::bail!("Expected a component command reply"),
        }
    }

    fn plan(
        &self,
        binary: &Path,
        settings: Value,
        stop: &Cancellation,
        grants: grants::Grants,
    ) -> Result<(Vec<String>, Option<Value>)> {
        let server = self
            .declaration
            .server
            .as_ref()
            .context("No language server grant")?;
        let approved_node = grants.node_plan();
        let reply = self.request(
            binary,
            Operation::LanguageServer {
                id: server.id.clone(),
                binary: server.binary.clone(),
                settings,
            },
            stop,
            Some(grants),
        )?;
        let Reply::Server {
            command,
            args,
            options,
        } = reply
        else {
            anyhow::bail!("Expected a language server plan")
        };
        ensure!(
            (server.binary == command && server.args == args)
                || approved_node.is_some_and(|(node, entry)| command == node
                    && args.first() == Some(&entry)
                    && args[1..] == server.args),
            "Unapproved language server command"
        );
        // The real script path is already present on the host-selected command.
        Ok((server.args.clone(), options))
    }
}

pub(crate) fn launch(
    service: &crate::native_language::Service,
    digest: &Value,
    context: crate::lsp::LaunchContext<'_>,
) -> Result<Command> {
    ensure!(context.trusted, "Component requires Workspace Trust");
    let policy = crate::policy::current();
    let launch = provider_launch(&service.root, &service.id, Capability::Language)?;
    ensure!(
        launch.digest == *digest && digest.is_string(),
        "Component registration changed"
    );
    let component = launch.component.context("Missing component")?;
    let server = component
        .declaration
        .server
        .as_ref()
        .context("Missing server grant")?;
    let mut command = tools::command(service, server)?;
    let settings = if launch.permissions.contains(&Permission::Context) {
        service.component_settings.clone()
    } else {
        Value::Null
    };
    ensure!(
        Arc::ptr_eq(&policy, &crate::policy::current()),
        "Component retired"
    );
    let mut grants = grants::Grants::new(
        service,
        server,
        &launch.permissions,
        context.stop,
        policy.clone(),
    );
    grants.bind_node(service, server, &command);
    let (args, options) = component.plan(&launch.binary, settings, context.stop, grants)?;
    ensure!(
        !context.stop.cancelled() && Arc::ptr_eq(&policy, &crate::policy::current()),
        "Component retired"
    );
    if let Some(options) = options {
        *context.options = options;
    }
    peers::supplement(
        service,
        server,
        context.options,
        true,
        context.stop,
        &policy,
    )?;
    command.args(args);
    Ok(command)
}

/// Invoked off the UI thread for a trusted session. Its cancellation token
/// is retired on trust loss or extension removal.
pub(crate) fn labels(
    service: &crate::native_language::Service,
    target: dotdir_provider_api::component::LabelTarget,
    items: Vec<dotdir_provider_api::component::LabelInput>,
    stop: &Cancellation,
) -> Result<Vec<Option<dotdir_provider_api::component::CodeLabel>>> {
    ensure!(!stop.cancelled(), "Retired session");
    let policy = crate::policy::current();
    let launch = provider_launch(&service.root, &service.id, Capability::Language)?;
    ensure!(
        Some(&launch.digest) == service.component_digest.as_ref() && launch.digest.is_string(),
        "Component changed"
    );
    let component = launch.component.context("Missing component")?;
    let server = component
        .declaration
        .server
        .as_ref()
        .filter(|s| s.labels.contains(&target))
        .context("Undeclared label hook")?;
    let count = items.len();
    let Reply::Labels { items } = component.request(
        &launch.binary,
        Operation::Labels {
            id: server.id.clone(),
            target,
            items,
        },
        stop,
        None,
    )?
    else {
        anyhow::bail!("Invalid labels response")
    };
    ensure!(
        items.len() <= count
            && !stop.cancelled()
            && Arc::ptr_eq(&policy, &crate::policy::current()),
        "Invalid or retired labels"
    );
    Ok(items)
}

pub(crate) fn configuration(
    service: &crate::native_language::Service,
    stop: &Cancellation,
) -> Result<Value> {
    ensure!(!stop.cancelled(), "Retired session");
    let policy = crate::policy::current();
    let launch = provider_launch(&service.root, &service.id, Capability::Language)?;
    ensure!(
        Some(&launch.digest) == service.component_digest.as_ref() && launch.digest.is_string(),
        "Component changed"
    );
    let component = launch.component.context("Missing component")?;
    let server = component
        .declaration
        .server
        .as_ref()
        .context("No configuration grant")?;
    let mut values = if server.configuration {
        own_configuration(
            service,
            stop,
            &launch.permissions,
            &launch.binary,
            &component,
            server,
            policy.clone(),
        )?
    } else {
        service.component_settings.clone()
    };
    peers::supplement(service, server, &mut values, false, stop, &policy)?;
    Ok(values)
}

fn own_configuration(
    service: &crate::native_language::Service,
    stop: &Cancellation,
    permissions: &dotdir_extension_api::access::Permissions,
    binary: &Path,
    component: &Component,
    server: &Server,
    policy: Arc<crate::policy::Snapshot>,
) -> Result<Value> {
    let settings = if permissions.contains(&Permission::Context) {
        service.component_settings.clone()
    } else {
        Value::Null
    };
    let grants = grants::Grants::new(service, server, permissions, stop, policy.clone());
    let reply = component.request(
        binary,
        Operation::Configuration {
            id: server.id.clone(),
            settings,
        },
        stop,
        Some(grants),
    )?;
    ensure!(
        !stop.cancelled() && Arc::ptr_eq(&policy, &crate::policy::current()),
        "Component retired"
    );
    let Reply::Configuration { settings } = reply else {
        anyhow::bail!("Invalid configuration response")
    };
    Ok(settings.unwrap_or_else(|| serde_json::json!({})))
}
