//! Version 1 exports only static C grammar pointers and UTF-8 JSON.
//! Rust objects and allocator ownership never cross the library boundary.
use std::{
    ffi::{CString, c_char},
    sync::LazyLock,
};
use tree_sitter_language::LanguageFn;

struct Grammar(LanguageFn, CString);
fn grammar(
    name: &str,
    aliases: &[&str],
    inject: &[&str],
    (language, highlights, injections, locals): (LanguageFn, &str, &str, &str),
) -> Grammar {
    let descriptor = serde_json::json!({ "name":name, "aliases":aliases, "inject":inject, "highlights":highlights, "injections":injections, "locals":locals });
    Grammar(language, CString::new(descriptor.to_string()).unwrap())
}

macro_rules! query {
    ($path:literal) => {
        include_str!(concat!(
            "../../../../vendor/gpui-component/src/highlighter/languages/",
            $path
        ))
    };
}
static GRAMMARS: LazyLock<Vec<Grammar>> = LazyLock::new(|| {
    vec![
        grammar(
            "json",
            &["jsonc"],
            &[],
            (
                tree_sitter_json::LANGUAGE,
                query!("json/highlights.scm"),
                "",
                "",
            ),
        ),
        grammar(
            "markdown",
            &["md", "mdx"],
            &["markdown_inline", "toml", "yaml"],
            (
                tree_sitter_md::LANGUAGE,
                query!("markdown/highlights.scm"),
                query!("markdown/injections.scm"),
                "",
            ),
        ),
        grammar(
            "markdown_inline",
            &["markdown-inline"],
            &[],
            (
                tree_sitter_md::INLINE_LANGUAGE,
                query!("markdown_inline/highlights.scm"),
                "",
                "",
            ),
        ),
        grammar(
            "toml",
            &[],
            &[],
            (
                tree_sitter_toml_ng::LANGUAGE,
                tree_sitter_toml_ng::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
        ),
        grammar(
            "yaml",
            &["yml"],
            &[],
            (
                tree_sitter_yaml::LANGUAGE,
                tree_sitter_yaml::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
        ),
        grammar(
            "rust",
            &["rs"],
            &["rust"],
            (
                tree_sitter_rust::LANGUAGE,
                query!("rust/highlights.scm"),
                query!("rust/injections.scm"),
                "",
            ),
        ),
        grammar(
            "go",
            &[],
            &[],
            (
                tree_sitter_go::LANGUAGE,
                query!("go/highlights.scm"),
                "",
                "",
            ),
        ),
        grammar(
            "c",
            &[],
            &[],
            (
                tree_sitter_c::LANGUAGE,
                tree_sitter_c::HIGHLIGHT_QUERY,
                "",
                "",
            ),
        ),
        grammar(
            "javascript",
            &["js"],
            &["json", "css", "typescript", "javascript", "yaml"],
            (
                tree_sitter_javascript::LANGUAGE,
                query!("javascript/highlights.scm"),
                query!("javascript/injections.scm"),
                tree_sitter_javascript::LOCALS_QUERY,
            ),
        ),
        grammar(
            "python",
            &["py"],
            &[],
            (
                tree_sitter_python::LANGUAGE,
                tree_sitter_python::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
        ),
        grammar(
            "bash",
            &["sh"],
            &[],
            (
                tree_sitter_bash::LANGUAGE,
                tree_sitter_bash::HIGHLIGHT_QUERY,
                "",
                "",
            ),
        ),
        grammar(
            "css",
            &["scss"],
            &[],
            (
                tree_sitter_css::LANGUAGE,
                tree_sitter_css::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
        ),
        grammar(
            "typescript",
            &["ts"],
            &["json", "css", "typescript", "javascript", "yaml"],
            (
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
                query!("typescript/highlights.scm"),
                query!("javascript/injections.scm"),
                tree_sitter_typescript::LOCALS_QUERY,
            ),
        ),
        grammar(
            "perl",
            &[],
            &[],
            (
                ts_parser_perl::LANGUAGE,
                ts_parser_perl::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
        ),
    ]
});

/// # Safety
/// `metadata` must be writable. Both returned pointers live until library unload.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dotdir_grammar_v1(
    index: usize,
    metadata: *mut *const c_char,
) -> *const () {
    let Some(Grammar(language, json)) = GRAMMARS.get(index) else {
        return std::ptr::null();
    };
    unsafe {
        metadata.write(json.as_ptr());
        (language.into_raw())()
    }
}

#[test]
fn exported_tables_and_queries_are_usable() {
    use std::{collections::HashSet, ffi::CStr};
    let mut names = HashSet::new();
    let mut injected = Vec::new();
    for index in 0..=GRAMMARS.len() {
        let mut metadata = std::ptr::null();
        let ptr = unsafe { dotdir_grammar_v1(index, &mut metadata) };
        if index == GRAMMARS.len() {
            assert!(ptr.is_null());
            break;
        }
        assert!(!ptr.is_null() && !metadata.is_null());
        let descriptor: serde_json::Value =
            serde_json::from_slice(unsafe { CStr::from_ptr(metadata) }.to_bytes()).unwrap();
        let name = descriptor["name"].as_str().unwrap();
        assert!(names.insert(name.to_owned()));
        for alias in descriptor["aliases"].as_array().unwrap() {
            assert!(names.insert(alias.as_str().unwrap().to_owned()));
        }
        for target in descriptor["inject"].as_array().unwrap() {
            injected.push(target.as_str().unwrap().to_owned());
        }
        let language = unsafe { tree_sitter::Language::from_raw(ptr.cast()) };
        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&language).unwrap();
        assert!(parser.parse("sample", None).is_some());
        for key in ["highlights", "injections", "locals"] {
            tree_sitter::Query::new(&language, descriptor[key].as_str().unwrap())
                .unwrap_or_else(|e| panic!("{name} {key}: {e}"));
        }
    }
    assert!(injected.iter().all(|target| names.contains(target)));
}
