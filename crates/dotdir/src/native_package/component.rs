//! Authority for an executable component comes from a signed provider's
//! declaration, never from a guest-supplied path, ID or list of permissions.
use super::*;
use dotdir_extension_api::access::Permission;
use dotdir_provider_api::{
    Cancellation, Worker,
    component::{MAX_BYTES, Operation, Reply, Request, World},
};
use serde_json::Value;
use std::{process::Command, time::Duration};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Declaration {
    world: World,
    sha256: String,
    server: Option<Server>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Server {
    id: String,
    binary: String,
    args: Vec<String>,
}

pub(super) fn declaration(m: &Value, providers: &Providers) -> Result<Option<Declaration>> {
    let Some(value) = m["dotdirNative"].get("component") else {
        return Ok(None);
    };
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
    if let Some(server) = &declaration.server {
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
                && !server.binary.contains(['/', '\\'])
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
        Ok(Self { declaration, bytes })
    }

    fn request(&self, binary: &Path, operation: Operation, stop: &Cancellation) -> Result<Reply> {
        ensure!(!stop.cancelled(), "Component cancelled");
        let mut worker = Worker::start(binary, "component")?;
        worker
            .request::<Result<Reply, String>>(
                &Request {
                    world: self.declaration.world,
                    module: STANDARD.encode(&self.bytes),
                    operation,
                },
                Duration::from_secs(30),
                stop,
            )?
            .map_err(anyhow::Error::msg)
    }

    pub(crate) fn command(
        &self,
        binary: &Path,
        id: String,
        settings: Value,
        stop: &Cancellation,
    ) -> Result<String> {
        match self.request(binary, Operation::Command { id, settings }, stop)? {
            Reply::Message { text } => Ok(text),
            _ => anyhow::bail!("Expected a component command reply"),
        }
    }

    fn plan(
        &self,
        binary: &Path,
        settings: Value,
        stop: &Cancellation,
    ) -> Result<(Vec<String>, Option<Value>)> {
        let server = self
            .declaration
            .server
            .as_ref()
            .context("No language server grant")?;
        let reply = self.request(
            binary,
            Operation::LanguageServer {
                id: server.id.clone(),
                binary: server.binary.clone(),
                settings,
            },
            stop,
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
            server.binary == command && server.args == args,
            "Unapproved language server command"
        );
        Ok((args, options))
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
    let executable = service
        .external_executable
        .as_ref()
        .filter(|p| p.is_absolute() && p.is_file())
        .context("Configure an absolute language server executable in user settings")?;
    let settings = if launch.permissions.contains(&Permission::Context) {
        service.component_settings.clone()
    } else {
        Value::Null
    };
    ensure!(
        Arc::ptr_eq(&policy, &crate::policy::current()),
        "Component retired"
    );
    let (args, options) = component.plan(&launch.binary, settings, context.stop)?;
    ensure!(
        !context.stop.cancelled() && Arc::ptr_eq(&policy, &crate::policy::current()),
        "Component retired"
    );
    if let Some(options) = options {
        *context.options = options;
    }
    let mut command = worker_command(executable);
    command.args(args);
    Ok(command)
}
