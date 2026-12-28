use super::*;
use wasmtime::component::{ComponentType, Lift};

pub(super) const HOST: &str = "dotdir:extension/host@1.0.0";
const ACTIONS: &str = "dotdir:extension/actions@1.0.0";

#[derive(ComponentType, Lift)]
#[component(record)]
struct Server {
    command: String,
    args: Vec<String>,
    #[component(name = "initialization-options")]
    options: Option<String>,
}

pub(super) fn link(linker: &mut Linker<State>) -> Result<()> {
    let mut host = linker.instance(HOST)?;
    host.func_wrap("setting", |s: StoreContextMut<State>, (key,): (String,)| {
        let value = match &s.data().operation {
            Operation::Debug { .. }
            | Operation::Arguments { .. }
            | Operation::Labels { .. }
            | Operation::Additional { .. }
            | Operation::Configuration { .. } => None,
            Operation::Command { settings, .. } | Operation::LanguageServer { settings, .. } => {
                settings.get(&key)
            }
        };
        Ok((value.map(|v| {
            v.as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| v.to_string())
        }),))
    })?;
    host.func_wrap("which", |s: StoreContextMut<State>, (name,): (String,)| {
        Ok((s.data().which(name),))
    })?;
    Ok(())
}

pub(super) fn call(instance: Instance, store: &mut Store<State>) -> Result<Reply> {
    let actions = instance
        .get_export_index(&mut *store, None, ACTIONS)
        .context("Expected DotDir actions v1")?;
    let export = |s: &mut Store<State>, name| {
        instance
            .get_export_index(s, Some(&actions), name)
            .context("Missing DotDir export")
    };
    match &store.data().operation {
        Operation::Debug { .. }
        | Operation::Arguments { .. }
        | Operation::Labels { .. }
        | Operation::Additional { .. }
        | Operation::Configuration { .. } => {
            anyhow::bail!("Expected a Zed operation")
        }
        Operation::Command { id, .. } => {
            let id = id.clone();
            let index = export(store, "run")?;
            let run = instance
                .get_typed_func::<(String,), (Result<String, String>,)>(&mut *store, &index)?;
            let text = run.call(store, (id,))?.0.map_err(anyhow::Error::msg)?;
            Ok(Reply::Message { text })
        }
        Operation::LanguageServer { id, .. } => {
            let id = id.clone();
            let index = export(store, "language-server")?;
            let start = instance
                .get_typed_func::<(String,), (Result<Server, String>,)>(&mut *store, &index)?;
            let server_plan = start.call(store, (id,))?.0.map_err(anyhow::Error::msg)?;
            server(server_plan.command, server_plan.args, server_plan.options)
        }
    }
}
