//! Only accept reviewed grammars after the host verifies its content pins.
//! Let Tree-sitter provide the grammar imports. No WASI linker is installed.
use anyhow::{Result, ensure};
use std::sync::LazyLock;
use tree_sitter::{
    Language, Parser, WasmStore,
    wasmtime::{Config, Engine, OptLevel},
};

pub const MAX_MODULE: usize = 4 * 1024 * 1024;
static ENGINE: LazyLock<Result<Engine>> = LazyLock::new(|| {
    let mut config = Config::new();
    config.cranelift_opt_level(OptLevel::None);
    Engine::new(&config)
});

// On macOS GCD workers can have a 512 KiB stack. Both opening a store
// (Tree-sitter's libc) and loading a grammar invoke the Wasmtime compiler.
fn compile<T: Send>(f: impl FnOnce(&Engine) -> Result<T> + Send) -> Result<T> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("grammar-compiler".into())
            .stack_size(12 * 1024 * 1024)
            .spawn_scoped(scope, move || {
                f(ENGINE.as_ref().map_err(|e| anyhow::anyhow!("{e:#}"))?)
            })?
            .join()
            .map_err(|_| anyhow::anyhow!("Grammar compiler failed"))?
    })
}

pub fn language(name: &str, bytes: &[u8]) -> Result<Language> {
    ensure!(
        !name.is_empty()
            && name.len() <= 64
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'),
        "Invalid parser symbol"
    );
    ensure!(
        bytes.len() <= MAX_MODULE && bytes.starts_with(b"\0asm\x01\0\0\0"),
        "Invalid grammar module"
    );
    compile(|engine| {
        let mut store = WasmStore::new(engine)?;
        let language = store.load_language(name, bytes)?;
        let mut parser = Parser::new();
        parser.set_wasm_store(store)?;
        parser.set_language(&language)?;
        Ok(language)
    })
}

pub fn parser() -> Result<Parser> {
    let mut p = Parser::new();
    p.set_wasm_store(compile(|engine| Ok(WasmStore::new(engine)?))?)?;
    Ok(p)
}

#[test]
fn rejects_components_and_invalid_names() {
    assert!(language("bad\0name", &[]).is_err());
    assert!(language("example", b"\0asm\x0d\0\x01\0").is_err());
}

#[test]
fn creates_a_store_on_a_small_stack() {
    std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(|| parser().unwrap())
        .unwrap()
        .join()
        .unwrap();
}

#[test]
#[ignore = "requires the reviewed tree-sitter-make v1.1.1 module"]
fn parses_make_with_static_wasmtime() -> Result<()> {
    let bytes = std::fs::read(std::env::var("DOTDIR_TEST_MAKE_WASM")?)?;
    let make = language("make", &bytes)?;
    let mut parser = parser()?;
    parser.set_language(&make)?;
    let tree = parser.parse("build:\n\techo built\n", None).unwrap();
    assert!(!tree.root_node().has_error());
    assert!(tree.root_node().to_sexp().contains("(rule "));
    Ok(())
}
