#[path = "grammar_library.rs"]
mod library;
pub(crate) use library::publish;
#[cfg(test)]
pub(crate) use library::register;
use std::path::Path;

// Recognition is independent of installed coloring engines. In particular,
// configuration files must not be claimed by the JSON schema fallback.
pub(crate) fn configuration_language(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "yaml" | "yml" => Some("yaml"),
        "toml" => Some("toml"),
        "ini" | "conf" => Some("ini"),
        _ => None,
    }
}

/// Conventional language IDs and scopes, even when no grammar is installed.
pub(crate) fn textmate_hint(path: &Path) -> Option<(&'static str, &'static str)> {
    let name = path.file_name()?.to_str()?;
    match name {
        "COMMIT_EDITMSG" | "MERGE_MSG" | "SQUASH_MSG" => {
            return Some(("git-commit", "text.git-commit"));
        }
        "git-rebase-todo" => return Some(("git-rebase", "text.git-rebase")),
        "done" if path.ends_with("rebase-merge/done") => {
            return Some(("git-rebase", "text.git-rebase"));
        }
        _ if path.ends_with(".git/info/exclude")
            || [".gitignore", ".gitignore_global", ".git-blame-ignore-revs"]
                .iter()
                .any(|suffix| name.ends_with(suffix)) =>
        {
            return Some(("ignore", "source.ignore"));
        }
        _ => {}
    }
    if configuration_language(path) == Some("ini") {
        return Some(("ini", "source.ini"));
    }
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "jsx" => Some(("javascriptreact", "source.js.jsx")),
        "tsx" => Some(("typescriptreact", "source.tsx")),
        "cs" | "csx" | "cake" => Some(("csharp", "source.cs")),
        _ => None,
    }
}

pub(crate) fn language_for(path: &Path) -> &'static str {
    if let Some(language) = configuration_language(path) {
        return if language == "ini" { "text" } else { language };
    }
    let extension = path.extension().and_then(|extension| extension.to_str());
    match extension.map(str::to_ascii_lowercase).as_deref() {
        Some("rs") => "rust",
        Some("js" | "jsx" | "mjs" | "cjs") => "javascript",
        Some("ts" | "tsx" | "mts" | "cts") => "typescript",
        Some("json" | "jsonc") => "json",
        Some("css") => "css",
        Some("md") => "markdown",
        Some("sh" | "zsh" | "bash") => "bash",
        Some("c" | "h") => "c",
        Some("go") => "go",
        Some("py" | "pyi" | "pyw") => "python",
        Some("pl" | "pm" | "t") => "perl",
        _ => "text",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{
        base::input::Rope,
        component::highlighter::{HighlightTheme, SyntaxHighlighter},
    };

    #[test]
    fn configuration_files_keep_language_ids_without_packages() {
        for (file, id) in [
            ("a.YAML", "yaml"),
            ("a.yml", "yaml"),
            ("Cargo.toml", "toml"),
            ("a.ini", "ini"),
            ("a.CONF", "ini"),
        ] {
            assert_eq!(crate::extension_adapter::language_id(Path::new(file)), id);
        }
    }

    #[test]
    fn disabled_package_does_not_require_an_install() {
        let root = tempfile::tempdir().unwrap();
        register(root.path(), &[]).unwrap();
    }

    #[test]
    #[ignore = "requires a signed platform package and a fresh output directory"]
    fn reported_file_types_produce_syntax_styles() {
        let root = std::env::var("DOTDIR_TEST_FRESH_OUTPUT").unwrap();
        let root = Path::new(&root);
        std::fs::create_dir(root).unwrap();
        let pkg = crate::open_vsx::install_from_vsix(
            Path::new(&std::env::var("DOTDIR_TEST_GRAMMARS").unwrap()),
            root,
        )
        .unwrap();
        assert!(pkg.requires_enablement);
        let enabled = [pkg.entry.id()];
        let available = || {
            gpui_kit::component::highlighter::LanguageRegistry::singleton()
                .language("rust")
                .is_some_and(|c| c.has_grammar())
        };
        register(root, &enabled).unwrap();
        assert!(available());
        let mut old = SyntaxHighlighter::new("rust");
        old.update(None, &Rope::from("fn old() {}"), None);
        register(root, &[]).unwrap();
        assert!(!available());
        assert!(!old.tree().unwrap().root_node().has_error());
        register(root, &enabled).unwrap();
        assert!(available());
        for id in [
            "json",
            "markdown",
            "markdown_inline",
            "js",
            "ts",
            "css",
            "rs",
            "sh",
            "perl",
            "toml",
            "yml",
            "py",
            "c",
            "go",
        ] {
            let mut h = SyntaxHighlighter::new(id);
            h.update(None, &Rope::from("sample"), None);
            assert!(h.tree().is_some(), "{id}");
        }
        let mut first = SyntaxHighlighter::new("typescript");
        let mut second = SyntaxHighlighter::new("ts");
        let type_decl = "type A = string;";
        let binding = "const b = 3;";
        assert!(first.update(None, &Rope::from(type_decl), None));
        assert!(second.update(None, &Rope::from(binding), None));
        assert_eq!(
            first.tree().unwrap().root_node().end_byte(),
            type_decl.len()
        );
        assert_eq!(second.tree().unwrap().root_node().end_byte(), binding.len());
        let mut modified = gpui_kit::component::highlighter::LanguageRegistry::singleton()
            .language("typescript")
            .unwrap();
        modified.highlights = "(".into();
        assert!(modified.prepare_queries().is_err());

        let theme = HighlightTheme::default_dark();
        for (file, language, code) in [
            ("types.ts", "typescript", "export type Name = string;\n"),
            ("main.c", "c", "int main(void) { return 42; }\n"),
            ("api.h", "c", "int square(int value);\n"),
            (
                "main.go",
                "go",
                "package main\nfunc main() { println(42) }\n",
            ),
            ("main.py", "python", "def answer():\n    return 42\n"),
            ("config.yml", "yaml", "replicas: 42\n"),
            ("config.yaml", "yaml", "replicas: 42\n"),
            ("Cargo.toml", "toml", "[package]\nversion = \"1.0.0\"\n"),
            ("api.pyi", "python", "def answer() -> int: ...\n"),
            (
                "main.pl",
                "perl",
                "my $answer = 42;\nprint \"$answer\\n\";\n",
            ),
            (
                "Foo.pm",
                "perl",
                "package Foo;\nsub answer { return 42; }\n1;\n",
            ),
        ] {
            let detected = language_for(Path::new(file));
            assert_eq!(detected, language, "{file}");
            let mut highlighter = SyntaxHighlighter::new(detected);
            assert_eq!(highlighter.language().as_ref(), language, "{file}");
            assert!(highlighter.update(None, &Rope::from(code), None), "{file}");
            let tree = highlighter.tree().expect(file);
            assert!(!tree.root_node().has_error(), "{file}");
            assert!(
                highlighter
                    .styles(&(0..code.len()), theme.as_ref())
                    .iter()
                    .any(|(_, style)| style.color.is_some()),
                "{file}"
            );
        }
        std::fs::write(pkg.root.join("queries/rust/highlights.scm"), "changed").unwrap();
        assert!(register(root, &enabled).is_err());
        assert!(!available());
    }
}
