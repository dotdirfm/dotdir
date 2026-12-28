//! An individual signed worker handles one invocation. No WASI resources,
//! filesystem, inherited environment or arbitrary process APIs are linked.
use super::{MIB, Runtime};
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use dotdir_provider_api::component::{MAX_BYTES, Operation, Reply, Request, World};
use wasmtime::{
    Store, StoreContextMut, StoreLimits, StoreLimitsBuilder,
    component::{Component, Instance, Linker},
};
mod dotdir;
mod zed;

struct State {
    calls: u8,
    limits: StoreLimits,
    operation: Operation,
}

impl State {
    fn which(&self, name: String) -> Option<String> {
        match &self.operation {
            Operation::Debug { binary, .. } | Operation::LanguageServer { binary, .. }
                if binary == &name =>
            {
                Some(name)
            }
            _ => None,
        }
    }
}

pub fn serve() -> Result<()> {
    ensure!(
        std::env::args().nth(1).as_deref() == Some("--dotdir-v1")
            && std::env::var("DOTDIR_SERVICE").as_deref() == Ok("component"),
        "Expected component worker protocol"
    );
    let request = dotdir_provider_api::recv(std::io::stdin().lock())?;
    let result = Runtime::new(None)
        .and_then(|runtime| invoke(&runtime, request))
        .map_err(|e| format!("{e:#}"));
    let result = match result {
        Err(reason) if reason.len() > MIB => Err("Component diagnostic too large".into()),
        other => other,
    };
    dotdir_provider_api::send(std::io::stdout().lock(), &result)
}

fn invoke(
    runtime: &Runtime,
    Request {
        world,
        module,
        operation,
    }: Request,
) -> Result<Reply> {
    ensure!(
        module.len() <= MAX_BYTES.div_ceil(3) * 4,
        "Component too large"
    );
    let bytes = STANDARD.decode(module)?;
    ensure!(
        bytes.len() <= MAX_BYTES && wasmparser::Parser::is_component(&bytes),
        "Expected a WebAssembly component"
    );
    if world == World::Zed {
        zed::check_version(&bytes)?;
    }

    let engine = &runtime.engine;
    let component = Component::from_binary(engine, &bytes)?;
    let mut linker = Linker::new(engine);
    match world {
        World::DotDir => dotdir::link(&mut linker)?,
        World::Zed => zed::link(&mut linker)?,
    }
    // Rust's WASIp2 adapter declares unused imports even for pure guests.
    // Unknown APIs are never satisfied with fake success values.
    for (name, _) in component.component_type().imports(engine) {
        if name.starts_with("wasi:cli/environment@0.2.") {
            linker
                .instance(name)?
                .func_wrap("get-environment", |_, ()| {
                    Ok((vec![(String::from("PWD"), String::from("/"))],))
                })?;
        }
        ensure!(
            name.starts_with("wasi:")
                || match world {
                    World::DotDir => name == dotdir::HOST,
                    World::Zed => zed::known(name),
                },
            "Unsupported component import {name}"
        );
    }
    linker.define_unknown_imports_as_traps(&component)?;
    let limits = StoreLimitsBuilder::new()
        .instances(16)
        .memories(2)
        .tables(8)
        .memory_size(64 * MIB)
        .table_elements(65536)
        .trap_on_grow_failure(true)
        .build();
    let mut store = Store::new(
        engine,
        State {
            limits,
            operation,
            calls: 0,
        },
    );
    store.limiter(|s| &mut s.limits);
    store.set_fuel(500_000_000)?;
    store.set_epoch_deadline(1);
    let instance = linker.instantiate(&mut store, &component)?;
    let reply = match world {
        World::DotDir => dotdir::call(instance, &mut store)?,
        World::Zed => zed::call(instance, &mut store)?,
    };
    ensure!(
        serde_json::to_vec(&reply)?.len() <= MIB,
        "Component reply too large"
    );
    Ok(reply)
}

fn server(command: String, args: Vec<String>, options: Option<String>) -> Result<Reply> {
    let options = options.map(|s| serde_json::from_str(&s)).transpose()?;
    Ok(Reply::Server {
        command,
        args,
        options,
    })
}

#[cfg(test)]
mod compatibility;
