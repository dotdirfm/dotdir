//! Check the source catalogs, translated arguments and Rust call sites together.
use fluent_syntax::{ast::Entry, parser};
use proc_macro2::{TokenStream, TokenTree};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
use syn::{Expr, Lit, Token, parse::Parser, punctuated::Punctuated};

type Names = BTreeSet<String>;
type Keys = BTreeMap<String, Names>;

fn variables(value: &Value, names: &mut Names) {
    match value {
        Value::Object(map) if value["type"] == "VariableReference" => {
            names.insert(map["id"]["name"].as_str().unwrap().into());
        }
        Value::Object(map) => map.values().for_each(|v| variables(v, names)),
        Value::Array(items) => items.iter().for_each(|v| variables(v, names)),
        _ => {}
    }
}

fn read(file: &Path, english: bool) -> Keys {
    let text = fs::read_to_string(file).unwrap();
    let resource =
        parser::parse(text.as_str()).unwrap_or_else(|(_, e)| panic!("{}: {e:?}", file.display()));
    let mut keys = Keys::new();
    for entry in resource.body {
        if let Entry::Message(m) = entry {
            let id = m.id.name;
            if english {
                assert!(
                    m.comment
                        .is_some_and(|c| c.content.iter().any(|s| !s.trim().is_empty())),
                    "{}: add a translator comment above {id}",
                    file.display()
                );
            }
            let mut names = Names::new();
            variables(
                &serde_json::to_value(m.value.expect("message needs a value")).unwrap(),
                &mut names,
            );
            assert!(
                keys.insert(id.to_owned(), names).is_none(),
                "{}: duplicate {id}",
                file.display()
            );
        }
    }
    keys
}

// Descend into nested UI macros as well as ordinary Rust expressions.
fn calls(tokens: TokenStream, keys: &Keys, path: &Path) {
    let mut tr = false;
    let mut bang = false;
    for token in tokens {
        if let TokenTree::Group(group) = &token {
            if bang {
                let args = Punctuated::<Expr, Token![,]>::parse_terminated
                    .parse2(group.stream())
                    .unwrap();
                let mut args = args.into_iter();
                let Some(Expr::Lit(lit)) = args.next() else {
                    panic!("expected literal key")
                };
                let Lit::Str(key) = lit.lit else {
                    panic!("expected string")
                };
                let key = key.value();
                let mut names = Names::new();
                for arg in args {
                    let Expr::Assign(assign) = arg else {
                        panic!("expected named argument")
                    };
                    let Expr::Path(name) = *assign.left else {
                        panic!("expected argument name")
                    };
                    assert!(
                        names.insert(name.path.get_ident().unwrap().to_string()),
                        "duplicate argument in {key}"
                    );
                }
                assert_eq!(
                    keys.get(&key),
                    Some(&names),
                    "{}: missing English key or wrong arguments for {key}",
                    path.display()
                );
            }
            calls(group.stream(), keys, path);
        }
        bang = tr && matches!(&token,TokenTree::Punct(p) if p.as_char()=='!');
        tr = matches!(&token,TokenTree::Ident(i) if i=="tr" || i=="tr_static");
    }
}

#[test]
fn catalogs_and_call_sites() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    for base in ["crates", "extensions/marketplace", "extensions/embedded"] {
        // Native extensions may own nested crates, such as the JSON syntax library.
        for dir in walkdir::WalkDir::new(root.join(base))
            .min_depth(1)
            .max_depth(2)
            .into_iter()
            .map(Result::unwrap)
            .filter(|entry| entry.path().join("Cargo.toml").is_file())
        {
            let locales = dir.path().join("locales");
            if !locales.is_dir() {
                continue;
            }
            let english = read(&locales.join("en.ftl"), true);
            for file in fs::read_dir(&locales).unwrap().flatten() {
                let path = file.path();
                if !path.ends_with("en.ftl") && path.extension().is_some_and(|x| x == "ftl") {
                    let translated = read(&path, false);
                    for (key, names) in &translated {
                        assert_eq!(
                            english.get(key),
                            Some(names),
                            "{}: unknown key or mismatched placeholders in {key}",
                            path.display()
                        );
                    }
                    eprintln!("{}: {}/{}", path.display(), translated.len(), english.len());
                    for key in english.keys().filter(|k| !translated.contains_key(*k)) {
                        eprintln!(
                            "::warning file={}::Missing {key}, using English",
                            path.strip_prefix(root).unwrap().display()
                        );
                    }
                }
            }
            for file in walkdir::WalkDir::new(dir.path().join("src")) {
                let file = file.unwrap();
                let path = file.path();
                if path.extension().is_some_and(|x| x == "rs") {
                    let text = fs::read_to_string(path).unwrap();
                    if text.contains("tr!") || text.contains("tr_static!") {
                        calls(text.parse().unwrap(), &english, path);
                    }
                }
            }
        }
    }
}
