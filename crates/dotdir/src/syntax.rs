use gpui_kit::component::highlighter::{GrammarConfig, LanguageRegistry};
use serde::Deserialize;
use std::{path::Path, sync::OnceLock};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ConfigLanguage {
    pub id: String,
    pub parser: Option<String>,
    pub scope_name: Option<String>,
    extensions: Vec<String>,
}

pub(crate) fn configuration_language(path: &Path) -> Option<&'static ConfigLanguage> {
    static LANGUAGES: OnceLock<Vec<ConfigLanguage>> = OnceLock::new();
    let extension = path.extension()?.to_str()?;
    LANGUAGES
        .get_or_init(|| {
            let manifest: serde_json::Value = serde_json::from_str(include_str!(
                "../../../extensions/embedded/config-languages/extension.json"
            ))
            .expect("embedded configuration language manifest");
            serde_json::from_value(manifest["languages"].clone())
                .expect("embedded configuration languages")
        })
        .iter()
        .find(|language| {
            language
                .extensions
                .iter()
                .any(|suffix| suffix.eq_ignore_ascii_case(extension))
        })
}

pub(crate) fn register_perl() {
    LanguageRegistry::singleton().register(
        "perl",
        &GrammarConfig::new(
            "perl",
            ts_parser_perl::LANGUAGE.into(),
            vec![],
            ts_parser_perl::HIGHLIGHTS_QUERY,
            "",
            "",
        ),
    );
}

/// VS Code language and scope for bundled TextMate grammars.
pub(crate) fn bundled_textmate(path: &Path) -> Option<(&'static str, &'static str)> {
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
    if let Some(language) = configuration_language(path)
        && let Some(scope) = &language.scope_name
    {
        return Some((language.id.as_str(), scope.as_str()));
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
        return language.parser.as_deref().unwrap_or("text");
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
    fn reported_file_types_produce_syntax_styles() {
        register_perl();
        let theme = HighlightTheme::default_dark();
        for (file, language, code) in [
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
    }
}
