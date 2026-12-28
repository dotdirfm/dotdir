//! Shared parser capability. An enabled .dir package can supply any reviewed
//! bundle. Identity, catalog, and the archive's own checksums grant no trust.
use anyhow::{Context, Result, ensure};
use gpui_kit::component::highlighter::GrammarConfig;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    ops::ControlFlow,
    path::Path,
    sync::{Arc, LazyLock, RwLock},
    time::{Duration, Instant},
};
use tree_sitter::{ParseOptions, Query, QueryCursor, StreamingIterator};

pub const FILES: [&str; 6] = [
    "parser.wasm",
    "config.toml",
    "highlights.scm",
    "indents.scm",
    "brackets.scm",
    "outline.scm",
];
pub(crate) mod reviewed;
pub type Catalog = BTreeMap<String, Arc<Grammar>>;
static CURRENT: LazyLock<RwLock<Catalog>> = LazyLock::new(Default::default);
pub fn find(id: &str) -> Option<Arc<Grammar>> {
    CURRENT.read().unwrap().get(id).cloned()
}
pub fn publish(catalog: &Catalog) {
    *CURRENT.write().unwrap() = catalog.clone();
}
pub struct Grammar {
    revision: Value,
    pub config: GrammarConfig,
    pub editing: Value,
    pub hard_tabs: bool,
    parser: std::sync::Mutex<tree_sitter::Parser>,
    indent: Query,
    outline: Query,
}
pub fn load(root: &Path, manifest: &Value, rule: &Value) -> Result<Arc<Grammar>> {
    let id = rule["language"].as_str().context("Missing language")?;
    ensure!(
        !id.is_empty()
            && id.len() <= 64
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')),
        "Invalid grammar id"
    );
    let (symbol, hashes) = if let Some(files) = rule.get("files") {
        crate::native_package::verify_grammar_manifest(root, manifest)?;
        ensure!(
            manifest["contributes"]["wasmGrammars"]
                .as_array()
                .is_some_and(|rules| rules.contains(rule))
                && manifest["contributes"]["languages"]
                    .as_array()
                    .is_some_and(|languages| languages.iter().any(|l| l["id"] == id)),
            "Undeclared grammar"
        );
        (
            rule["parser"].as_str().context("Missing parser symbol")?,
            files.clone(),
        )
    } else {
        (id, reviewed::bundle(id).context("Unreviewed parser")?)
    };
    let pins = hashes.as_object().context("Missing file digests")?;
    ensure!(
        pins.keys().all(|n| FILES.contains(&n.as_str())),
        "Unknown grammar file"
    );
    let root = root.canonicalize()?;
    let dir = root.join("grammars").join(id);
    ensure!(
        dir.canonicalize()? == dir,
        "Grammar directory is redirected"
    );
    let mut files = Vec::new();
    for (index, name) in FILES.into_iter().enumerate() {
        if index >= 3 && !pins.contains_key(name) {
            files.push(Vec::new());
            continue;
        }
        let expected = pins
            .get(name)
            .and_then(Value::as_str)
            .context("Missing file digest")?;
        let size = if name == "parser.wasm" {
            dotdir_wasm::grammar::MAX_MODULE
        } else {
            256 * 1024
        };
        let bytes = crate::native_package::bytes(&dir.join(name), size as u64)?;
        ensure!(
            format!("{:x}", Sha256::digest(&bytes)) == expected,
            "Unreviewed {id}/{name}"
        );
        files.push(bytes);
    }
    let revision = json!([symbol, hashes]);
    if let Some(active) = find(id).filter(|g| g.revision == revision) {
        return Ok(active);
    }
    let text = |i: usize| std::str::from_utf8(&files[i]);
    let meta: toml::Value = toml::from_str(text(1)?)?;
    ensure!(
        meta.get("grammar").and_then(toml::Value::as_str) == Some(symbol),
        "Incorrect grammar identity"
    );
    let language = dotdir_wasm::grammar::language(symbol, &files[0])?;
    let mut parser = dotdir_wasm::grammar::parser()?;
    parser.set_language(&language)?;
    let indent = Query::new(&language, text(3)?)?;
    let pairs = Query::new(&language, text(4)?)?;
    let outline = Query::new(&language, text(5)?)?;
    // The reviewed brackets query has literal open/close captures. Keep
    // structural matching separate from automatic insertion in config.toml.
    let mut brackets = vec![];
    for i in 0..pairs.pattern_count() {
        let pattern = &text(4)?[pairs.start_byte_for_pattern(i)..pairs.end_byte_for_pattern(i)];
        let Some((a, b)) = pattern.split_once("@open") else {
            continue;
        };
        let open: String = serde_json::from_str(a.trim().trim_start_matches('('))?;
        let close: String =
            serde_json::from_str(b.split_once("@close").context("Missing close")?.0)?;
        brackets.push([open, close]);
    }
    let closing = meta
        .get("brackets")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|pair| pair.get("close").and_then(|v| v.as_bool()) == Some(true))
        .filter_map(|pair| {
            Some(json!([
                pair.get("start")?.as_str()?,
                pair.get("end")?.as_str()?
            ]))
        })
        .collect::<Vec<_>>();
    let editing = json!({"brackets":brackets,"autoClosingPairs":closing});
    let hard_tabs = meta.get("hard_tabs").and_then(|v| v.as_bool()) == Some(true);
    let mut config = GrammarConfig::new(id.to_owned(), language, vec![], text(2)?, "", "");
    config.parser_constructor = Some(dotdir_wasm::grammar::parser);
    config.prepare_queries()?;
    Ok(Arc::new(Grammar {
        revision,
        config,
        editing,
        hard_tabs,
        parser: std::sync::Mutex::new(parser),
        indent,
        outline,
    }))
}

impl Grammar {
    fn captures(
        &self,
        query: &Query,
        text: &str,
        capture: &str,
        limit: usize,
    ) -> Result<Vec<std::ops::Range<usize>>> {
        ensure!(text.len() <= 2 * 1024 * 1024, "Outline input exceeds limit");
        let mut parser = self
            .parser
            .try_lock()
            .map_err(|_| anyhow::anyhow!("Parser busy"))?;
        parser.reset();
        let start = Instant::now();
        let budget = Duration::from_millis(200);
        let mut cancel = |_: &tree_sitter::ParseState| {
            if start.elapsed() > budget {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let bytes = text.as_bytes();
        let tree = parser
            .parse_with_options(
                &mut |offset, _| bytes.get(offset..).unwrap_or_default(),
                None,
                Some(ParseOptions::new().progress_callback(&mut cancel)),
            )
            .context("Parser time limit")?;
        let mut cursor = QueryCursor::new();
        cursor.set_match_limit(4096);
        let mut matches = cursor.matches(query, tree.root_node(), bytes);
        let mut result = vec![];
        while let Some(m) = matches.next() {
            if start.elapsed() > budget {
                break;
            }
            for c in m.captures {
                if query.capture_names()[c.index as usize] == capture {
                    result.push(c.node.byte_range());
                    if result.len() >= limit {
                        return Ok(result);
                    }
                }
            }
        }
        Ok(result)
    }
    pub fn symbols(&self, text: &str) -> Result<Vec<std::ops::Range<usize>>> {
        self.captures(&self.outline, text, "name", 2048)
    }
    pub fn indent_after(&self, line: &str) -> bool {
        if line.len() > 4096 || line.starts_with('\t') {
            return false;
        }
        let input = format!("{line}\n");
        self.captures(&self.indent, &input, "indent", 1)
            .is_ok_and(|v| !v.is_empty())
    }
}

#[test]
fn rejects_unreviewed_grammars_before_compilation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for name in ["arbitrary", "../make", ""] {
        assert!(load(dir.path(), &Value::Null, &json!({"language":name})).is_err());
    }
    let path = dir.path().join("grammars/make");
    std::fs::create_dir_all(&path)?;
    std::fs::write(path.join("parser.wasm"), b"\0asm\x01\0\0\0")?;
    let error = load(dir.path(), &Value::Null, &json!({"language":"make"}))
        .err()
        .context("unexpectedly accepted parser")?;
    assert!(error.to_string().contains("Unreviewed make/parser.wasm"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::fs;
    fn fixture(root: &Path, parser: &[u8], query: &str) -> Result<Value> {
        let dir = root.join("grammars/example-json");
        fs::create_dir_all(&dir)?;
        let mut files = json!({});
        for (name, data) in [
            ("parser.wasm", parser),
            ("config.toml", b"grammar='json'"),
            ("highlights.scm", b"(string) @string"),
            ("outline.scm", query.as_bytes()),
        ] {
            fs::write(dir.join(name), data)?;
            files[name] = json!(format!("{:x}", Sha256::digest(data)));
        }
        let raw = serde_json::to_vec(
            &json!({"format":1,"api_version":1,"id":"example.grammar","name":"Example","version":"1.0.0","runtime":"declarative","contributes":{"languages":[{"id":"example-json"}],"wasmGrammars":[{"language":"example-json","parser":"json","files":files}]}}),
        )?;
        let key = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        crate::native_package::FIXTURE_KEY
            .with(|k| k.replace(Some(key.public_key().as_ref().into())));
        fs::write(root.join("extension.yaml"), &raw)?;
        fs::write(
            root.join("extension.sig"),
            key.sign(&[b"dotdir.grammar.package.v1\0yaml\0".as_slice(), &raw].concat())
                .as_ref(),
        )?;
        dotdir_extension_host::discovery::inventory_bytes(&raw)
    }
    fn read(root: &Path, m: &Value) -> Result<Arc<Grammar>> {
        load(root, m, &m["contributes"]["wasmGrammars"][0])
    }
    #[test]
    fn signed_files_and_identity_are_checked_before_compilation() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let m = fixture(root, b"invalid", "")?;
        assert!(
            read(root, &m)
                .err()
                .unwrap()
                .to_string()
                .contains("Invalid grammar module")
        );
        let mut other = m.clone();
        other["contributes"]["wasmGrammars"][0]["parser"] = json!("other");
        assert!(
            read(root, &other)
                .err()
                .unwrap()
                .to_string()
                .contains("changed")
        );
        fs::write(root.join("grammars/example-json/highlights.scm"), "changed")?;
        assert!(
            read(root, &m)
                .err()
                .unwrap()
                .to_string()
                .contains("Unreviewed")
        );
        fs::write(root.join("extension.sig"), [0; 64])?;
        assert!(
            read(root, &m)
                .err()
                .unwrap()
                .to_string()
                .contains("signature")
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires tree-sitter-json v0.24.8 release wasm"]
    fn signed_json_highlights_outline_refresh_and_removal() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let bytes = fs::read(std::env::var("DOTDIR_TEST_JSON_WASM")?)?;
        assert_eq!(
            format!("{:x}", Sha256::digest(&bytes)),
            "d2119fb98d5912719b13f9458574f8608d2d29dfbe45f6be1f860ea1fe2a2405"
        );
        let m = fixture(root, &bytes, "(pair key: (string) @name)")?;
        let g = read(root, &m)?;
        let mut catalog = Catalog::new();
        catalog.insert("example-json".into(), g.clone());
        publish(&catalog);
        assert!(Arc::ptr_eq(&g, &read(root, &m)?));
        assert_eq!(g.symbols(r#"{"x":4}"#)?, vec![1..4]);
        let new = fixture(root, &bytes, "(number) @name")?;
        let changed = read(root, &new)?;
        assert!(!Arc::ptr_eq(&g, &changed));
        assert_eq!(changed.symbols(r#"{"x":4}"#)?, vec![5..6]);
        publish(&Catalog::new());
        assert!(find("example-json").is_none());
        Ok(())
    }
}
