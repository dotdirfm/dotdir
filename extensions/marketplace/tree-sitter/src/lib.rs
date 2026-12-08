//! Only static C parser tables cross the library boundary. Language metadata
//! and queries are declared in extension.yaml and verified by the host.
use std::ffi::{CStr, c_char};

/// # Safety
/// The caller supplies a valid NUL-terminated parser name and keeps this
/// library loaded while any returned language or derived tree is in use.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dotdir_grammar_v2(name: *const c_char) -> *const () {
    if name.is_null() {
        return std::ptr::null();
    }
    let language = match unsafe { CStr::from_ptr(name) }.to_bytes() {
        b"json" => tree_sitter_json::LANGUAGE,
        b"markdown" => tree_sitter_md::LANGUAGE,
        b"markdown_inline" => tree_sitter_md::INLINE_LANGUAGE,
        b"toml" => tree_sitter_toml_ng::LANGUAGE,
        b"yaml" => tree_sitter_yaml::LANGUAGE,
        b"rust" => tree_sitter_rust::LANGUAGE,
        b"go" => tree_sitter_go::LANGUAGE,
        b"c" => tree_sitter_c::LANGUAGE,
        b"javascript" => tree_sitter_javascript::LANGUAGE,
        b"python" => tree_sitter_python::LANGUAGE,
        b"bash" => tree_sitter_bash::LANGUAGE,
        b"css" => tree_sitter_css::LANGUAGE,
        b"typescript" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
        b"perl" => ts_parser_perl::LANGUAGE,
        _ => return std::ptr::null(),
    };
    unsafe { (language.into_raw())() }
}

#[test]
fn every_declared_parser_and_query_works() {
    let m: serde_json::Value = serde_saphyr::from_str(include_str!("../extension.yaml")).unwrap();
    let groups = &m["contributes"];
    let mut ids = std::collections::HashSet::new();
    for rule in groups["treeSitterGrammars"].as_array().unwrap() {
        let id = rule["language"].as_str().unwrap();
        assert!(ids.insert(id));
        let name = std::ffi::CString::new(rule["parser"].as_str().unwrap()).unwrap();
        let ptr = unsafe { dotdir_grammar_v2(name.as_ptr()) };
        assert!(!ptr.is_null(), "{id}");
        let language = unsafe { tree_sitter::Language::from_raw(ptr.cast()) };
        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&language).unwrap();
        assert!(parser.parse("sample", None).is_some());
        for key in ["highlights", "injections", "locals"] {
            if let Some(path) = rule[key].as_str() {
                let query = std::fs::read_to_string(path).unwrap();
                tree_sitter::Query::new(&language, &query)
                    .unwrap_or_else(|e| panic!("{id} {key}: {e}"));
            }
        }
    }
    assert_eq!(ids.len(), 14);
    for l in groups["languages"].as_array().unwrap() {
        assert!(ids.contains(l["id"].as_str().unwrap()));
    }
}
