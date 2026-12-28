use super::*;
use crate::wasm_grammars::{FILES, reviewed};

const PARSER: &str = "https://github.com/tree-sitter-grammars/tree-sitter-make/releases/download/v1.1.1/tree-sitter-make.wasm";

const DOWNLOADS: &str = "https://raw.githubusercontent.com/dotdirfm/dotdir/3c547350b25a57fef7d784428cabdbc665f2f070/extensions/zed-parsers";

fn parser(id: &str, out: &mut Package, grammar: &toml::Value) -> Result<Vec<u8>> {
    let revision = grammar
        .get("commit")
        .or_else(|| grammar.get("rev"))
        .and_then(toml::Value::as_str);
    let mut bytes = vec![];
    let (commit, archive_hash) = match id {
        "make" => {
            ensure!(
                revision == Some("5e9e8f8ff3387b0edcaa90f46ddf3629f4cfeb1d"),
                "Unexpected grammar revision"
            );
            crate::downloads::download(
                allowed,
                PARSER,
                dotdir_wasm::grammar::MAX_MODULE as u64,
                &mut bytes,
            )?;
            out.put("parser.LICENSE", include_bytes!("make.LICENSE"))?;
            out.put("parser.SOURCE", PARSER.as_bytes())?;
            return Ok(bytes);
        }
        "just" => (
            "bb0c898a80644de438e6efe5d88d30bf092935cd",
            "a3242f59fac1ecb44c8963e8c22902af6ccf0f79659ddaaa0146cfdb71843311",
        ),
        "nginx" => (
            "9413233132d1787aa8d7e8f295ee20b55ba991de",
            "d53c6a3dc32ae629d53faa1488a7ae824936fa4c0bc16be8b07695a461eddbbf",
        ),
        _ => anyhow::bail!("Unknown parser"),
    };
    ensure!(revision == Some(commit), "Unexpected grammar revision");
    crate::downloads::download(
        allowed,
        &format!("{DOWNLOADS}/{id}.zip"),
        2 << 20,
        &mut bytes,
    )?;
    ensure!(
        format!("{:x}", Sha256::digest(&bytes)) == archive_hash,
        "Unexpected parser archive"
    );
    let mut bundle = Source::new(&bytes)?;
    for name in [
        "parser.LICENSE",
        "parser.SOURCE",
        "parser.tar.gz",
        "build.sh",
    ] {
        out.put(name, &bundle.read(name)?)?;
    }
    if id == "nginx" {
        out.put("GPL-3.0.txt", &bundle.read("GPL-3.0.txt")?)?;
    }
    bundle.read("parser.wasm")
}

pub(super) fn import(
    id: &str,
    src: &mut Source,
    out: &mut Package,
    manifest: &toml::Value,
) -> Result<Value> {
    let pins = reviewed::bundle(id).context("Unreviewed parser")?;
    let mut language = json!({"id":id});
    for name in FILES {
        let data = match (id, name) {
            (_, "parser.wasm") => parser(id, out, &manifest["grammars"][id])?,
            ("nginx", "indents.scm") => br#""{" @indent"#.to_vec(),
            ("nginx", "brackets.scm") => br#"("{" @open "}" @close)"#.to_vec(),
            ("nginx", "outline.scm") => b"(block_directive name: (directive) @name) @item".to_vec(),
            ("just", "brackets.scm") => br#"("(" @open ")" @close)"#.to_vec(),
            _ => src.read(&format!("languages/{id}/{name}"))?,
        };
        ensure!(
            pins[name] == format!("{:x}", Sha256::digest(&data)),
            "Unreviewed {id} asset {name}"
        );
        if name == "config.toml" {
            let config: toml::Value = toml::from_str(std::str::from_utf8(&data)?)?;
            let mut filenames = vec![];
            let mut extensions = vec![];
            for suffix in config["path_suffixes"]
                .as_array()
                .context("Missing paths")?
            {
                let s = suffix.as_str().context("Invalid path suffix")?;
                let lower = s.to_ascii_lowercase();
                if lower.ends_with("makefile")
                    || matches!(lower.as_str(), "justfile" | "nginx.conf")
                {
                    filenames.push(s);
                } else {
                    extensions.push(format!(".{s}"));
                }
            }
            language["aliases"] = json!([config["name"]]);
            language["filenames"] = json!(filenames);
            language["extensions"] = json!(extensions);
            if let Some(first) = config.get("first_line_pattern") {
                language["firstLine"] = json!(first);
            }
        }
        out.put(&format!("grammars/{id}/{name}"), &data)?;
    }
    Ok(json!({"languages":[language],"wasmGrammars":[{"language":id}]}))
}

#[cfg(test)]
pub(super) fn verify(id: &str, dir: &Path, package: &Installed) -> Result<()> {
    use crate::{extension_adapter::Settings, extension_inventory::Snapshot};
    let mut settings = Settings::default();
    assert!(Snapshot::scan(dir, &settings).services.grammars.is_empty());
    settings.enabled.push(package.entry.id());
    let snapshot = Snapshot::scan(dir, &settings);
    let g = snapshot
        .services
        .grammars
        .get(id)
        .with_context(|| format!("Grammar missing: {:?}", snapshot.diagnostics))?;
    let (source, names, paths): (&str, &[&str], &[&str]) = match id {
        "make" => {
            assert!(g.hard_tabs);
            assert_eq!(g.editing["brackets"].as_array().unwrap().len(), 3);
            assert!(g.indent_after("all: one"));
            assert!(!g.indent_after("FOO = a"));
            (
                "all: one\n\t@echo Hi\n\none:\n\t@true\n",
                &["all", "one"],
                &["Makefile", "rules.mk"],
            )
        }
        "just" => {
            assert!(g.indent_after("build:"));
            (
                "build:\n    echo ok\n\ncheck:\n    echo test\n",
                &["build", "check"],
                &["Justfile", "jobs.just"],
            )
        }
        "nginx" => {
            assert!(g.indent_after("server {"));
            assert!(!g.indent_after("listen 80;"));
            (
                "http { server { listen 80; } }",
                &["http", "server"],
                &["nginx.conf"],
            )
        }
        _ => unreachable!(),
    };
    assert!(!g.editing["autoClosingPairs"].as_array().unwrap().is_empty());
    assert_eq!(
        g.symbols(source)?
            .into_iter()
            .map(|r| &source[r])
            .collect::<Vec<_>>(),
        names
    );
    assert!(package.root.join("parser.LICENSE").is_file());
    let mut errors = vec![];
    let registry =
        crate::textmate::Grammars::from_packages(dir, &snapshot.packages, |e| errors.push(e));
    assert!(errors.is_empty(), "{errors:?}");
    crate::syntax::publish(&snapshot.services)?;
    for path in paths {
        assert_eq!(registry.parser_name(Path::new(path), None), id);
    }
    if id != "make" {
        assert!(package.root.join("parser.tar.gz").is_file());
        assert_ne!(registry.parser_name(Path::new("other.conf"), None), id);
        settings.enabled.clear();
        let disabled = Snapshot::scan(dir, &settings);
        crate::syntax::publish(&disabled.services)?;
        assert!(crate::wasm_grammars::find(id).is_none());
        settings.enabled.push(package.entry.id());
        fs::remove_dir_all(&package.root)?;
        let removed = Snapshot::scan(dir, &settings);
        assert!(removed.services.grammars.is_empty());
        return Ok(());
    }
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
