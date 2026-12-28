//! Typed subset of the Zed extension API 0.7.0 (WIT since_v0.6.0).
use super::*;
#[path = "dap.rs"]
mod dap;
#[path = "labels.rs"]
mod labels;
#[path = "language_tools.rs"]
mod language_tools;
use wasmtime::component::{ComponentType, Lift, Lower, Resource, ResourceType};

pub(super) fn check_version(bytes: &[u8]) -> Result<()> {
    let mut found = false;
    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        if let wasmparser::Payload::CustomSection(section) = payload?
            && section.name() == "zed:api-version"
        {
            ensure!(
                !found && section.data() == [0, 0, 0, 7, 0, 0],
                "Unsupported or repeated Zed API version"
            );
            found = true;
        }
    }
    ensure!(found, "Missing Zed API version");
    Ok(())
}

pub(super) fn known(name: &str) -> bool {
    name.starts_with("zed:extension/")
        || matches!(
            name,
            "worktree"
                | "project"
                | "key-value-store"
                | "get-settings"
                | "set-language-server-installation-status"
                | "download-file"
                | "make-file-executable"
        )
        || name.starts_with("[method]")
}

struct Worktree;

use dotdir_provider_api::component::HostRequest;

#[derive(ComponentType, Lift, Clone, Copy)]
#[component(enum)]
#[repr(u8)]
#[expect(
    dead_code,
    reason = "Wasmtime lifts these discriminants from the guest"
)]
enum Download {
    #[component(name = "gzip")]
    Gzip,
    #[component(name = "gzip-tar")]
    GzipTar,
    #[component(name = "zip")]
    Zip,
    #[component(name = "uncompressed")]
    Uncompressed,
}

fn request(s: &mut State, req: HostRequest) -> Result<serde_json::Value, String> {
    if s.calls >= 16
        || matches!(
            s.operation,
            Operation::Command { .. } | Operation::Arguments { .. }
        )
    {
        return Err("Component service denied".into());
    }
    s.calls += 1;
    dotdir_provider_api::callback(
        std::io::stdin().lock(),
        std::io::stdout().lock(),
        None,
        serde_json::to_value(req).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

#[derive(ComponentType, Lift)]
#[component(record)]
struct Location {
    #[component(name = "worktree-id")]
    id: u64,
    path: String,
}

pub(super) fn link(linker: &mut Linker<State>) -> Result<()> {
    language_tools::link(linker)?;
    let mut root = linker.root();
    root.resource("worktree", ResourceType::host::<Worktree>(), |_, _| Ok(()))?;
    root.func_wrap(
        "[method]worktree.read-text-file",
        |mut s: StoreContextMut<State>, (tree, path): (Resource<Worktree>, String)| {
            wasmtime::ensure!(
                tree.rep() == 1 && path.len() <= 255,
                "Invalid worktree request"
            );
            let result = request(s.data_mut(), HostRequest::ReadText { path }).and_then(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "Invalid worktree text".to_owned())
            });
            Ok((result,))
        },
    )?;
    root.func_wrap(
        "download-file",
        |mut s: StoreContextMut<State>, (url, path, kind): (String, String, Download)| {
            wasmtime::ensure!(
                url.len() <= 2048 && path.len() <= 255,
                "Invalid artifact request"
            );
            let result = if matches!(kind, Download::Uncompressed) {
                request(s.data_mut(), HostRequest::Artifact { url, path }).map(|_| ())
            } else {
                Err("Archive downloads denied".to_owned())
            };
            Ok((result,))
        },
    )?;
    root.func_wrap(
        "[method]worktree.which",
        |s: StoreContextMut<State>, (_tree, name): (Resource<Worktree>, String)| {
            Ok((s.data().which(name),))
        },
    )?;
    root.func_wrap(
        "[method]worktree.id",
        |_, (_tree,): (Resource<Worktree>,)| Ok((1u64,)),
    )?;
    root.func_wrap(
        "get-settings",
        |s: StoreContextMut<State>,
         (location, category, key): (Option<Location>, String, Option<String>)| {
            let result = match &s.data().operation {
                Operation::LanguageServer { id, settings, .. }
                | Operation::Additional { id, settings, .. }
                | Operation::Configuration { id, settings }
                    if category == "lsp"
                        && key.as_ref() == Some(id)
                        && location
                            .as_ref()
                            .is_some_and(|l| l.id == 1 && l.path.is_empty()) =>
                {
                    Ok(serde_json::json!({"settings":settings}).to_string())
                }
                _ => Err("Setting outside component scope".to_string()),
            };
            Ok((result,))
        },
    )?;
    Ok(())
}

#[derive(ComponentType, Lift)]
#[component(record)]
struct Command {
    command: String,
    args: Vec<String>,
    env: Vec<(String, String)>,
}

#[derive(ComponentType, Lower)]
#[component(record)]
struct Slash {
    name: String,
    description: String,
    #[component(name = "tooltip-text")]
    tooltip: String,
    #[component(name = "requires-argument")]
    requires_argument: bool,
}
#[derive(ComponentType, Lift)]
#[component(record)]
struct Range {
    start: u32,
    end: u32,
}
#[derive(ComponentType, Lift)]
#[component(record)]
struct Section {
    range: Range,
    label: String,
}
#[derive(ComponentType, Lift)]
#[component(record)]
struct Output {
    text: String,
    sections: Vec<Section>,
}

#[derive(ComponentType, Lift)]
#[component(record)]
struct Completion {
    label: String,
    #[component(name = "new-text")]
    text: String,
    #[component(name = "run-command")]
    run: bool,
}

fn configuration(result: Option<String>) -> Result<Reply> {
    let settings = result
        .map(|s| serde_json::from_str::<serde_json::Value>(&s))
        .transpose()?;
    ensure!(
        settings.as_ref().is_none_or(|v| v.is_object()),
        "Invalid workspace configuration"
    );
    Ok(Reply::Configuration { settings })
}

pub(super) fn call(instance: Instance, store: &mut Store<State>) -> Result<Reply> {
    instance
        .get_typed_func::<(), ()>(&mut *store, "init-extension")?
        .call(&mut *store, ())?;
    match &store.data().operation {
        Operation::Debug {
            adapter,
            binary,
            config,
        } => dap::plan(
            instance,
            adapter.clone(),
            binary.clone(),
            config.clone(),
            store,
        ),
        Operation::Labels { id, target, items } => {
            labels::call(instance, id.clone(), *target, items.clone(), store)
        }
        Operation::Additional {
            id,
            target,
            initialization,
            ..
        } => {
            let export = if *initialization {
                "language-server-additional-initialization-options"
            } else {
                "language-server-additional-workspace-configuration"
            };
            let args = (id.clone(), target.clone(), Resource::new_borrow(1));
            let result=instance.get_typed_func::<(String,String,Resource<Worktree>),(Result<Option<String>,String>,)>(&mut *store,export)?
                .call(store,args)?.0.map_err(anyhow::Error::msg)?;
            ensure!(
                result.as_ref().is_none_or(|s| s.len() <= 65536),
                "Additional settings too large"
            );
            configuration(result)
        }
        Operation::Configuration { id, .. } => {
            let id = id.clone();
            let config = instance
                .get_typed_func::<(String, Resource<Worktree>), (Result<Option<String>, String>,)>(
                    &mut *store,
                    "language-server-workspace-configuration",
                )?;
            let result = config
                .call(store, (id, Resource::new_borrow(1)))?
                .0
                .map_err(anyhow::Error::msg)?;
            configuration(result)
        }
        Operation::Command { id, .. } | Operation::Arguments { id, .. } => {
            use dotdir_provider_api::component::{OutputSection, Suggestion};
            let mut command = Slash {
                name: id.clone(),
                description: String::new(),
                tooltip: String::new(),
                requires_argument: false,
            };
            let mut arguments = Vec::new();
            let structured = if let Operation::Arguments {
                spec,
                args,
                complete,
                ..
            } = &store.data().operation
            {
                ensure!(spec.accepts(args, *complete), "Invalid command arguments");
                command.description = spec.description.clone();
                command.tooltip = spec.tooltip.clone();
                command.requires_argument = spec.required;
                arguments = args.clone();
                if *complete {
                    let func = instance
                        .get_typed_func::<(Slash, Vec<String>), (Result<Vec<Completion>, String>,)>(
                            &mut *store,
                            "complete-slash-command-argument",
                        )?;
                    let entries = func
                        .call(store, (command, arguments))?
                        .0
                        .map_err(anyhow::Error::msg)?;
                    let reply = Reply::Suggestions {
                        items: entries
                            .into_iter()
                            .take(128)
                            .map(|c| Suggestion {
                                label: c.label,
                                text: c.text,
                                run: c.run,
                            })
                            .collect(),
                    };
                    ensure!(reply.valid_arguments(true), "Invalid command completion");
                    return Ok(reply);
                }
                true
            } else {
                false
            };
            type SlashArgs = (Slash, Vec<String>, Option<Resource<Worktree>>);
            let run = instance.get_typed_func::<SlashArgs, (Result<Output, String>,)>(
                &mut *store,
                "run-slash-command",
            )?;
            let out = run
                .call(store, (command, arguments, None))?
                .0
                .map_err(anyhow::Error::msg)?;
            let reply = Reply::Output {
                text: out.text,
                sections: out
                    .sections
                    .into_iter()
                    .map(|s| OutputSection {
                        label: s.label,
                        range: s.range.start as usize..s.range.end as usize,
                    })
                    .collect(),
            };
            ensure!(reply.valid_arguments(false), "Invalid slash command output");
            if !structured && let Reply::Output { text, .. } = reply {
                return Ok(Reply::Message { text });
            }
            Ok(reply)
        }
        Operation::LanguageServer { id, .. } => {
            let id = id.clone();
            let start = instance
                .get_typed_func::<(String, Resource<Worktree>), (Result<Command, String>,)>(
                    &mut *store,
                    "language-server-command",
                )?;
            let plan = start
                .call(&mut *store, (id.clone(), Resource::new_borrow(1)))?
                .0
                .map_err(anyhow::Error::msg)?;
            ensure!(plan.env.is_empty(), "Guest environment denied");
            let options = instance
                .get_typed_func::<(String, Resource<Worktree>), (Result<Option<String>, String>,)>(
                    &mut *store,
                    "language-server-initialization-options",
                )?;
            let init = options
                .call(store, (id, Resource::new_borrow(1)))?
                .0
                .map_err(anyhow::Error::msg)?;
            server(plan.command, plan.args, init)
        }
    }
}
