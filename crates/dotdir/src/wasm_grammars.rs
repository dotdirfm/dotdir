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
// Keep the approval independent of the manifest. See docs/zed-extensions.md.
pub const MAKE: [&str; 6] = [
    "1254d1e5787be8bb944d55d1f6552b6b2b7908272ed498013bfdc07bd7d042dd",
    "f4d32eac2883fc12beb68e17986e52929019c5336fb1e77ac3d2d885a32972c4",
    "31ba605b65ddeb592b083cf976a84b7d7096e4434fba9dd94715888bca34e36f",
    "6ba2a38888f79b9801f96ce34cd28db4357fb1aab0fac483d42293ede9906de4",
    "50acedcb957090379cd21761a617b5f44ebff2ceefda68b3d12119b3dfc51521",
    "c14c6de048cb71ff738f7682c71cca50dd10340f612b2a0bcca2758b56d11cb7",
];
pub type Catalog = BTreeMap<String, Arc<Grammar>>;
static CURRENT: LazyLock<RwLock<Catalog>> = LazyLock::new(Default::default);
pub fn find(id: &str) -> Option<Arc<Grammar>> {
    CURRENT.read().unwrap().get(id).cloned()
}
pub fn publish(catalog: &Catalog) {
    *CURRENT.write().unwrap() = catalog.clone();
}
pub struct Grammar {
    pub config: GrammarConfig,
    pub editing: Value,
    pub hard_tabs: bool,
    parser: std::sync::Mutex<tree_sitter::Parser>,
    indent: Query,
    outline: Query,
}
pub fn load(root: &Path, id: &str) -> Result<Arc<Grammar>> {
    let hashes = match id {
        "make" => MAKE,
        _ => anyhow::bail!("Unreviewed parser {id}"),
    };
    let root = root.canonicalize()?;
    let dir = root.join("grammars").join(id).canonicalize()?;
    ensure!(
        dir.starts_with(&root),
        "Grammar directory escapes its package"
    );
    let mut files = Vec::new();
    for (name, expected) in FILES.into_iter().zip(hashes) {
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
    // Each language currently has one approved revision. Reuse it only after
    // verifying all files again, including query changes and missing assets.
    if let Some(active) = find(id) {
        return Ok(active);
    }
    let text = |i: usize| std::str::from_utf8(&files[i]);
    let meta: toml::Value = toml::from_str(text(1)?)?;
    ensure!(
        meta["grammar"].as_str() == Some(id),
        "Incorrect grammar identity"
    );
    let language = dotdir_wasm::grammar::language(id, &files[0])?;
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
    let closing = meta["brackets"]
        .as_array()
        .context("Missing brackets")?
        .iter()
        .filter(|pair| pair.get("close").and_then(|v| v.as_bool()) == Some(true))
        .map(|pair| json!([pair["start"], pair["end"]]))
        .collect::<Vec<_>>();
    let editing = json!({"brackets":brackets,"autoClosingPairs":closing});
    let hard_tabs = meta.get("hard_tabs").and_then(|v| v.as_bool()) == Some(true);
    let mut config = GrammarConfig::new(id.to_owned(), language, vec![], text(2)?, "", "");
    config.parser_constructor = Some(dotdir_wasm::grammar::parser);
    config.prepare_queries()?;
    Ok(Arc::new(Grammar {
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
        assert!(load(dir.path(), name).is_err());
    }
    let path = dir.path().join("grammars/make");
    std::fs::create_dir_all(&path)?;
    std::fs::write(path.join("parser.wasm"), b"\0asm\x01\0\0\0")?;
    let error = load(dir.path(), "make")
        .err()
        .context("unexpectedly accepted parser")?;
    assert!(error.to_string().contains("Unreviewed make/parser.wasm"));
    Ok(())
}
