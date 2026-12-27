//! Typed subset of the Zed extension API 0.7.0 (WIT since_v0.6.0).
use super::*;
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

#[derive(ComponentType, Lift)]
#[component(record)]
struct Location {
    #[component(name = "worktree-id")]
    id: u64,
    path: String,
}

pub(super) fn link(linker: &mut Linker<State>) -> Result<()> {
    let mut root = linker.root();
    root.resource("worktree", ResourceType::host::<Worktree>(), |_, _| Ok(()))?;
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
                    if category == "lsp"
                        && key.as_ref() == Some(id)
                        && location.is_some_and(|l| l.id == 1 && l.path.is_empty()) =>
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

pub(super) fn call(instance: Instance, store: &mut Store<State>) -> Result<Reply> {
    instance
        .get_typed_func::<(), ()>(&mut *store, "init-extension")?
        .call(&mut *store, ())?;
    match &store.data().operation {
        Operation::Command { id, .. } => {
            let command = Slash {
                name: id.clone(),
                description: String::new(),
                tooltip: String::new(),
                requires_argument: false,
            };
            type SlashArgs = (Slash, Vec<String>, Option<Resource<Worktree>>);
            let run = instance.get_typed_func::<SlashArgs, (Result<Output, String>,)>(
                &mut *store,
                "run-slash-command",
            )?;
            let out = run
                .call(store, (command, vec![], None))?
                .0
                .map_err(anyhow::Error::msg)?;
            for section in out.sections {
                ensure!(
                    section.range.start <= section.range.end
                        && section.range.end as usize <= out.text.len()
                        && section.label.len() <= 4096,
                    "Invalid slash command section"
                );
            }
            Ok(Reply::Message { text: out.text })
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
