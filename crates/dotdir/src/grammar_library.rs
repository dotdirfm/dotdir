//! Product-signed native parsers. Queries and language associations live in YAML.
use crate::native_package as native;
use anyhow::{Context, Result, ensure};
use gpui_kit::component::highlighter::{GrammarConfig, LanguageRegistry};
use libloading::Library;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    ffi::{CString, c_char},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};

type Entry = unsafe extern "C" fn(*const c_char) -> *const ();
type Configs = Vec<(String, GrammarConfig)>;

fn query(root: &Path, hashes: &Value, path: &str) -> Result<String> {
    ensure!(
        Path::new(path)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_))),
        "Invalid query path"
    );
    let file = root.join(path).canonicalize()?;
    ensure!(file.starts_with(root), "Query outside package");
    let bytes = native::bytes(&file, 4 * 1024 * 1024)?;
    ensure!(
        hashes[path] == format!("{:x}", Sha256::digest(&bytes)),
        "Invalid query digest for {path}"
    );
    Ok(String::from_utf8(bytes)?)
}

fn load(root: &Path, id: &str, m: &Value) -> Result<Configs> {
    native::check_inventory(root, m)?;
    let root = root.canonicalize()?;
    let path = native::provider_binary(&root, id, crate::native_package::Capability::TreeSitter)?
        .canonicalize()?;
    let target = crate::open_vsx::target_platform().context("Unsupported platform")?;
    ensure!(
        m["dotdirNative"]["platforms"][target] == native::hash(&path)?,
        "Parser changed during discovery"
    );
    // Open trees can outlive a removed package. Retain each verified, digest-addressed
    // library for the process lifetime, including on partial registration failure.
    static LIBS: LazyLock<Mutex<HashMap<PathBuf, Library>>> = LazyLock::new(Default::default);
    let entry = {
        let mut libs = LIBS.lock().unwrap();
        if !libs.contains_key(&path) {
            // SAFETY: provider_binary checks enterprise policy and the product signature.
            libs.insert(path.clone(), unsafe { Library::new(&path)? });
        }
        unsafe { *libs[&path].get::<Entry>(b"dotdir_grammar_v2\0")? }
    };
    let groups = &m["contributes"];
    let mut pending = Vec::new();
    for rule in groups["treeSitterGrammars"]
        .as_array()
        .context("Missing grammars")?
    {
        let id = rule["language"].as_str().context("Missing language")?;
        let lang = groups["languages"]
            .as_array()
            .and_then(|a| a.iter().find(|l| l["id"] == id))
            .context("Undeclared language")?;
        let name = CString::new(rule["parser"].as_str().context("Missing parser")?)?;
        // SAFETY: v2 receives a live C string and returns static parser tables or null.
        let ptr = unsafe { entry(name.as_ptr()) };
        ensure!(!ptr.is_null(), "Unknown parser for {id}");
        let language = unsafe { tree_sitter::Language::from_raw(ptr.cast()) };
        tree_sitter::Parser::new().set_language(&language)?;
        let read = |key: &str| -> Result<String> {
            if rule.get(key).is_none() && key != "highlights" {
                return Ok(String::new());
            }
            query(
                &root,
                &m["dotdirNative"]["queries"],
                rule[key].as_str().context("Missing query path")?,
            )
        };
        let highlights = read("highlights")?;
        let injections = read("injections")?;
        let locals = read("locals")?;
        // Reading and authenticating the files on refresh is cheap compared
        // with recompiling unchanged queries for each open window.
        static VALID: LazyLock<Mutex<std::collections::HashSet<(usize, [u8; 32])>>> =
            LazyLock::new(Default::default);
        for source in [&highlights, &injections, &locals] {
            let key = (ptr as usize, Sha256::digest(source.as_bytes()).into());
            if !source.is_empty() && !VALID.lock().unwrap().contains(&key) {
                tree_sitter::Query::new(&language, source)?;
                VALID.lock().unwrap().insert(key);
            }
        }
        let config = GrammarConfig::new(
            id.to_owned(),
            language,
            rule["inject"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|s| s.to_owned().into())
                .collect(),
            &highlights,
            &injections,
            &locals,
        );
        pending.push((id.to_owned(), config.clone()));
        for alias in lang["aliases"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            pending.push((alias.to_owned(), config.clone()));
        }
    }
    ensure!(!pending.is_empty(), "Empty parser package");
    Ok(pending)
}

pub(crate) fn register(directory: &Path, enabled: &[String]) -> Result<()> {
    let (packages, _) =
        crate::extension_inventory::approved_packages(directory, None, &crate::policy::current());
    static DISPLACED: Mutex<Vec<(String, Option<GrammarConfig>)>> = Mutex::new(Vec::new());
    let mut replacements = Vec::new();
    let mut errors = Vec::new();
    for (id, (_, root, m)) in packages {
        if !enabled.iter().any(|entry| entry.eq_ignore_ascii_case(&id))
            || !m["contributes"]["treeSitterGrammars"].is_array()
        {
            continue;
        }
        match load(&root, &id, &m) {
            Ok(configs) => replacements.extend(configs),
            Err(e) => errors.push(format!("{id}: {e:#}")),
        }
    }
    LanguageRegistry::singleton().replace_group(&mut DISPLACED.lock().unwrap(), replacements);
    ensure!(errors.is_empty(), "{}", errors.join(", "));
    Ok(())
}

#[test]
fn query_requires_signed_contents_and_local_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let file = root.join("test.scm");
    std::fs::write(&file, "(identifier)").unwrap();
    let hashes = serde_json::json!({"test.scm":native::hash(&file).unwrap()});
    assert!(query(&root, &hashes, "test.scm").is_ok());
    std::fs::write(file, "changed").unwrap();
    assert!(query(&root, &hashes, "test.scm").is_err());
    assert!(query(&root, &hashes, "../test.scm").is_err());
}
