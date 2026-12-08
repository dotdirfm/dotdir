//! Only the product-signed Tree-sitter package may supply in-process native code.
use anyhow::{Context, Result, ensure};
use gpui_kit::component::highlighter::{GrammarConfig, LanguageRegistry};
use libloading::Library;
use std::{
    ffi::{CStr, c_char},
    path::Path,
    sync::OnceLock,
};

pub(crate) const PACKAGE: &str = "dotdirfm.tree-sitter";

#[derive(serde::Deserialize)]
struct Descriptor {
    name: String,
    aliases: Vec<String>,
    inject: Vec<String>,
    highlights: String,
    injections: String,
    locals: String,
}

type Entry = unsafe extern "C" fn(usize, *mut *const c_char) -> *const ();

pub(crate) fn register(directory: &Path, enabled: bool) -> Result<()> {
    if !enabled {
        return Ok(());
    }
    let (packages, _) =
        crate::extension_inventory::approved_packages(directory, None, &crate::policy::current());
    let (_, root, _) = packages
        .get(PACKAGE)
        .context("No approved Tree-sitter package")?;
    let path = crate::native_package::provider_binary(root, PACKAGE)?.canonicalize()?;
    // SAFETY: provider_binary checks enterprise policy, product signature, exact
    // package identity, protocol and the digest of this platform's private copy.
    let library = unsafe { Library::new(path)? };
    let mut pending = Vec::new();
    {
        // SAFETY: v1 returns static parser tables and NUL-terminated UTF-8 metadata.
        // On error pending languages drop before the library. On success retain
        // the library for the lifetime of the global registry and all open trees.
        let entry = unsafe { library.get::<Entry>(b"dotdir_grammar_v1\0")? };
        for index in 0..=256 {
            let mut metadata = std::ptr::null();
            let ptr = unsafe { entry(index, &mut metadata) };
            if ptr.is_null() {
                break;
            }
            ensure!(
                index < 256 && !metadata.is_null(),
                "Invalid grammar descriptor"
            );
            let d: Descriptor =
                serde_json::from_slice(unsafe { CStr::from_ptr(metadata) }.to_bytes())?;
            let language = unsafe { tree_sitter::Language::from_raw(ptr.cast()) };
            tree_sitter::Parser::new().set_language(&language)?;
            let config = GrammarConfig::new(
                d.name.clone(),
                language,
                d.inject.into_iter().map(Into::into).collect(),
                &d.highlights,
                &d.injections,
                &d.locals,
            );
            pending.push((d.name, config.clone()));
            for alias in d.aliases {
                pending.push((alias, config.clone()));
            }
        }
    }
    ensure!(!pending.is_empty(), "Empty Tree-sitter library");
    static LIBRARY: OnceLock<Library> = OnceLock::new();
    // Drop any temporary language handles before unloading a redundant library.
    if let Err(duplicate) = LIBRARY.set(library) {
        drop(pending);
        drop(duplicate);
        anyhow::bail!("Restart DotDir to change Tree-sitter packages");
    }
    for (name, config) in pending {
        LanguageRegistry::singleton().register(&name, &config);
    }
    Ok(())
}
