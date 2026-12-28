use super::*;
use crate::wasm_grammars::{FILES, reviewed::MAKE};

const PARSER: &str = "https://github.com/tree-sitter-grammars/tree-sitter-make/releases/download/v1.1.1/tree-sitter-make.wasm";

pub(super) fn make(src: &mut Source, out: &mut Package, manifest: &toml::Value) -> Result<Value> {
    ensure!(
        manifest["grammars"]["make"]["commit"].as_str()
            == Some("5e9e8f8ff3387b0edcaa90f46ddf3629f4cfeb1d"),
        "Unexpected grammar revision"
    );
    let mut language = json!({"id":"make","aliases":["Make"]});
    for (name, expected) in FILES.into_iter().zip(MAKE) {
        let data = if name == "parser.wasm" {
            let mut parser = Vec::new();
            crate::downloads::download(
                allowed,
                PARSER,
                dotdir_wasm::grammar::MAX_MODULE as u64,
                &mut parser,
            )?;
            parser
        } else {
            src.read(&format!("languages/make/{name}"))?
        };
        ensure!(
            format!("{:x}", Sha256::digest(&data)) == expected,
            "Unreviewed Make asset {name}"
        );
        if name == "config.toml" {
            let config: toml::Value = toml::from_str(std::str::from_utf8(&data)?)?;
            let mut filenames = vec![];
            let mut extensions = vec![];
            for s in config["path_suffixes"]
                .as_array()
                .context("Missing paths")?
            {
                let s = s.as_str().context("Invalid path suffix")?;
                if s.to_ascii_lowercase().ends_with("makefile") {
                    filenames.push(s);
                } else {
                    extensions.push(format!(".{s}"));
                }
            }
            language["filenames"] = json!(filenames);
            language["extensions"] = json!(extensions);
            language["firstLine"] = json!(config["first_line_pattern"]);
        }
        out.put(&format!("grammars/make/{name}"), &data)?;
    }
    out.put("parser.LICENSE", include_bytes!("make.LICENSE"))?;
    out.put("parser.SOURCE", PARSER.as_bytes())?;
    Ok(json!({"languages":[language],"wasmGrammars":[{"language":"make"}]}))
}

#[cfg(test)]
pub(super) fn verify(dir: &Path, package: &Installed) -> Result<()> {
    use crate::{extension_adapter::Settings, extension_inventory::Snapshot};
    let mut settings = Settings::default();
    assert!(Snapshot::scan(dir, &settings).services.grammars.is_empty());
    settings.enabled.push(package.entry.id());
    let snapshot = Snapshot::scan(dir, &settings);
    let g = snapshot
        .services
        .grammars
        .get("make")
        .with_context(|| format!("Grammar missing: {:?}", snapshot.diagnostics))?;
    assert!(g.hard_tabs);
    assert_eq!(g.editing["brackets"].as_array().unwrap().len(), 3);
    assert!(g.indent_after("all: one"));
    assert!(!g.indent_after("FOO = a"));
    let source = "all: one\n\t@echo Hi\n\none:\n\t@true\n";
    let rows = g.symbols(source)?;
    assert_eq!(
        rows.into_iter().map(|r| &source[r]).collect::<Vec<_>>(),
        ["all", "one"]
    );
    assert!(package.root.join("parser.LICENSE").is_file());
    let mut errors = vec![];
    let registry =
        crate::textmate::Grammars::from_packages(dir, &snapshot.packages, |e| errors.push(e));
    assert!(errors.is_empty(), "{errors:?}");
    crate::syntax::publish(&snapshot.services)?;
    assert_eq!(registry.parser_name(Path::new("Makefile"), None), "make");
    assert_eq!(registry.parser_name(Path::new("rules.mk"), None), "make");
    // A native DotDir package with another identity must use the same loader.
    let other = tempfile::tempdir()?;
    let root = other.path().join("demo.parser-1.0.0/extension");
    fs::create_dir_all(&root)?;
    fs::write(
        root.join("extension.yaml"),
        "format: 1\napi_version: 1\nid: demo.parser\nversion: '1.0.0'\nname: Make\nruntime: declarative\ncontributes:\n  wasmGrammars: [{ language: make }]\n",
    )?;
    fs::rename(package.root.join("grammars"), root.join("grammars"))?;
    settings.enabled = vec!["demo.parser".into()];
    assert!(
        Snapshot::scan(other.path(), &settings)
            .services
            .grammars
            .contains_key("make")
    );
    fs::write(root.join("grammars/make/highlights.scm"), "changed")?;
    let changed = Snapshot::scan(other.path(), &settings);
    assert!(changed.services.grammars.is_empty());
    crate::syntax::publish(&changed.services)?;
    assert!(crate::wasm_grammars::find("make").is_none());
    Ok(())
}
