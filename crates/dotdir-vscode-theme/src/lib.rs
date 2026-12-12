//! Portable VS Code color theme parsing.
//!
//! The parser resolves includes, JSONC and TextMate files, and returns colors,
//! token rules and semantic token data. Mapping to GPUI colors and styles stays
//! in the desktop.

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub type Colors = BTreeMap<String, Option<String>>;

#[derive(Debug, Default)]
pub struct Theme {
    pub name: Option<String>,
    pub mode: Option<String>,
    pub colors: Colors,
    pub tokens: Vec<TokenRule>,
    pub semantic_enabled: Option<bool>,
    pub semantic_colors: Vec<(String, Value)>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TokenRule {
    #[serde(default, deserialize_with = "read_scopes")]
    pub scope: Vec<String>,
    pub settings: TokenStyle,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenStyle {
    pub foreground: Option<String>,
    pub background: Option<String>,
    pub font_style: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ColorThemeFile {
    semantic_highlighting: Option<bool>,
    #[serde(default)]
    semantic_token_colors: Value,
    name: Option<String>,
    #[serde(rename = "type")]
    mode: Option<String>,
    include: Option<PathBuf>,
    #[serde(default)]
    colors: Colors,
    token_colors: Option<TokenColors>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum TokenColors {
    Rules(Vec<TokenRule>),
    File(PathBuf),
}

#[derive(Deserialize)]
struct TextMateTheme {
    name: Option<String>,
    settings: Vec<TokenRule>,
}

impl Theme {
    /// Read a JSON, JSONC or TextMate theme, resolving includes under `root`.
    pub fn read(root: &Path, path: &Path) -> Result<Self> {
        let mut theme = Self::default();
        theme.read_path(root, path, &mut Vec::new())?;
        Ok(theme)
    }

    /// Parse a self-contained JSON theme, used by bundled themes.
    pub fn parse(json: &str) -> Result<Self> {
        let file: ColorThemeFile = serde_json::from_str(json)?;
        ensure!(
            file.include.is_none() && !matches!(file.token_colors, Some(TokenColors::File(_))),
            "Bundled theme must be self-contained"
        );
        let mut theme = Self::default();
        theme.merge(file, Path::new(""), Path::new(""), &mut Vec::new())?;
        Ok(theme)
    }

    fn read_path(&mut self, root: &Path, path: &Path, includes: &mut Vec<PathBuf>) -> Result<()> {
        let path = theme_path(root, path)?;
        ensure!(
            includes.len() < 32 && !includes.contains(&path),
            "Circular or too many theme includes at {}",
            path.display()
        );
        includes.push(path.clone());
        let result = self.read_file(root, &path, includes);
        includes.pop();
        result
    }

    fn read_file(&mut self, root: &Path, path: &Path, includes: &mut Vec<PathBuf>) -> Result<()> {
        let directory = path.parent().context("Theme file has no parent folder")?;
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default();
        if extension.eq_ignore_ascii_case("tmTheme") {
            let theme: TextMateTheme = plist::from_file(path)
                .with_context(|| format!("Invalid TextMate theme {}", path.display()))?;
            self.name = theme.name.or(self.name.take());
            self.tokens.extend(theme.settings);
            return Ok(());
        }
        if !extension.eq_ignore_ascii_case("json") && !extension.eq_ignore_ascii_case("jsonc") {
            bail!("Expected a JSON, JSONC, or TextMate theme file");
        }
        let file: ColorThemeFile = read_json(path)?;
        self.merge(file, root, directory, includes)
    }

    fn merge(
        &mut self,
        file: ColorThemeFile,
        root: &Path,
        directory: &Path,
        includes: &mut Vec<PathBuf>,
    ) -> Result<()> {
        if let Some(include) = file.include {
            self.read_path(root, &directory.join(include), includes)?;
        }
        self.semantic_enabled = file.semantic_highlighting.or(self.semantic_enabled);
        if let Some(colors) = file.semantic_token_colors.as_object() {
            self.semantic_colors.extend(
                colors
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone())),
            );
        }
        self.name = file.name.or(self.name.take());
        self.mode = file.mode.or(self.mode.take());
        self.colors.extend(file.colors);
        match file.token_colors {
            Some(TokenColors::Rules(rules)) => self.tokens.extend(rules),
            Some(TokenColors::File(file)) => {
                let path = theme_path(root, &directory.join(file))?;
                let theme: TextMateTheme = plist::from_file(&path)
                    .with_context(|| format!("Invalid TextMate theme {}", path.display()))?;
                self.tokens.extend(theme.settings);
            }
            None => {}
        }
        Ok(())
    }

    pub fn default_settings(&self) -> Option<&TokenStyle> {
        self.tokens
            .iter()
            .rev()
            .find(|rule| rule.scope.is_empty())
            .map(|rule| &rule.settings)
    }

    pub fn token_property<'a>(
        &'a self,
        targets: &[&str],
        property: impl Fn(&'a TokenStyle) -> Option<&'a str>,
    ) -> Option<&'a str> {
        targets.iter().find_map(|target| {
            self.tokens
                .iter()
                .filter_map(|rule| {
                    let value = property(&rule.settings)?;
                    let specificity = rule
                        .scope
                        .iter()
                        .flat_map(|scope| scope.split(','))
                        .map(str::trim)
                        .filter(|scope| {
                            *scope == *target
                                || target
                                    .strip_prefix(scope)
                                    .is_some_and(|rest| rest.starts_with('.'))
                        })
                        .map(str::len)
                        .max()?;
                    Some((specificity, value))
                })
                .max_by_key(|&(specificity, _)| specificity)
                .map(|(_, value)| value)
        })
    }
}

fn read_scopes<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Scopes {
        Single(String),
        Multiple(Vec<String>),
    }
    Ok(match Option::<Scopes>::deserialize(deserializer)? {
        Some(Scopes::Single(scope)) => scope.split(',').map(|s| s.trim().to_owned()).collect(),
        Some(Scopes::Multiple(scopes)) => scopes,
        None => vec![],
    })
}

fn theme_path(root: &Path, path: &Path) -> Result<PathBuf> {
    let path = path
        .canonicalize()
        .with_context(|| format!("Cannot open {}", path.display()))?;
    let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());
    ensure!(
        path.starts_with(&root) && path.is_file(),
        "Theme resource must be a file within {}",
        root.display()
    );
    Ok(path)
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let text =
        fs::read_to_string(path).with_context(|| format!("Cannot read {}", path.display()))?;
    jsonc_parser::parse_to_serde_value(text.trim_start_matches('\u{feff}'), &Default::default())
        .with_context(|| format!("Invalid JSON theme data in {}", path.display()))
}

/// Parse `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa` into RGBA bytes.
pub fn parse_rgba(text: &str) -> Option<u32> {
    let hex = text.strip_prefix('#')?;
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    let value = match hex.len() {
        3 | 4 => {
            let expanded = (0..hex.len()).rev().fold(0, |result, i| {
                (result << 8) | (((value >> (i * 4)) & 15) * 17)
            });
            if hex.len() == 3 {
                (expanded << 8) | 255
            } else {
                expanded
            }
        }
        6 => (value << 8) | 255,
        8 => value,
        _ => return None,
    };
    Some(value)
}

// Tree-sitter captures are broader than TextMate scopes. Use representative
// scopes for each capture and prefer a more specific matching rule.
pub const CAPTURE_SCOPES: &[(&str, &[&str])] = &[
    (
        "attribute",
        &["entity.other.attribute-name", "meta.annotation"],
    ),
    (
        "boolean",
        &["constant.language.boolean", "constant.language"],
    ),
    ("comment", &["comment.line.double-slash", "comment.block"]),
    (
        "comment_doc",
        &["comment.block.documentation", "comment.line.documentation"],
    ),
    ("constant", &["constant.other", "constant.language"]),
    (
        "constructor",
        &["entity.name.function.constructor", "support.class"],
    ),
    ("embedded", &["meta.embedded"]),
    ("emphasis", &["markup.italic"]),
    ("emphasis.strong", &["markup.bold"]),
    ("enum", &["entity.name.type.enum", "support.type"]),
    ("function", &["entity.name.function", "support.function"]),
    ("label", &["entity.name.label"]),
    (
        "link_text",
        &["string.other.link.title", "markup.underline.link"],
    ),
    ("link_uri", &["markup.underline.link"]),
    ("number", &["constant.numeric"]),
    (
        "keyword",
        &["keyword.control", "storage.type", "storage.modifier"],
    ),
    ("operator", &["keyword.operator"]),
    ("preproc", &["meta.preprocessor", "keyword.control.import"]),
    (
        "property",
        &["variable.other.property", "support.type.property-name"],
    ),
    ("punctuation", &["punctuation"]),
    (
        "punctuation.bracket",
        &["punctuation.section.brackets", "punctuation.section"],
    ),
    (
        "punctuation.delimiter",
        &["punctuation.separator", "punctuation.terminator"],
    ),
    ("punctuation.list_marker", &["punctuation.definition.list"]),
    (
        "punctuation.special",
        &["punctuation.definition.template-expression"],
    ),
    ("string", &["string.quoted.double", "string.quoted.single"]),
    ("string.escape", &["constant.character.escape"]),
    ("string.regex", &["string.regexp"]),
    (
        "string.special",
        &["string.interpolated", "string.template"],
    ),
    ("string.special.symbol", &["constant.other.symbol"]),
    ("tag", &["entity.name.tag"]),
    ("tag.doctype", &["meta.tag.sgml.doctype"]),
    ("text.code.span", &["markup.inline.raw"]),
    ("text.literal", &["markup.raw"]),
    ("title", &["markup.heading"]),
    (
        "type",
        &["entity.name.type", "support.type", "support.class"],
    ),
    (
        "variable",
        &["variable.other.readwrite", "variable.parameter"],
    ),
    ("variable.special", &["variable.language"]),
    (
        "variant",
        &["variable.other.enummember", "constant.other.enum"],
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, name: &str, contents: &str) -> PathBuf {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
        path
    }

    #[test]
    fn parses_jsonc_includes_and_inherits_rules() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        write(
            &root,
            "base.jsonc",
            r##"{
                // comments and trailing commas are allowed
                "name": "Base",
                "type": "dark",
                "colors": {"editor.background": "#111111", "editor.foreground": "#eeeeee"},
                "semanticHighlighting": true,
                "semanticTokenColors": {"variable": "#ff0000"},
                "tokenColors": [
                    {"scope": "comment, string", "settings": {"foreground": "#00ff00"}},
                ],
            }"##,
        );
        let child = write(
            &root,
            "child.json",
            r##"{
                "include": "./base.jsonc",
                "name": "Child",
                "colors": {"editor.background": "#222222"},
                "semanticTokenColors": {"function": "#0000ff"},
                "tokenColors": [{"scope": ["keyword"], "settings": {"fontStyle": "bold"}}]
            }"##,
        );

        let theme = Theme::read(&root, &child).unwrap();
        assert_eq!(theme.name.as_deref(), Some("Child"));
        assert_eq!(theme.mode.as_deref(), Some("dark"));
        assert_eq!(
            theme.colors["editor.background"].as_deref(),
            Some("#222222")
        );
        assert_eq!(
            theme.colors["editor.foreground"].as_deref(),
            Some("#eeeeee")
        );
        assert_eq!(theme.semantic_enabled, Some(true));
        assert_eq!(
            theme.semantic_colors,
            [
                ("variable".into(), serde_json::json!("#ff0000")),
                ("function".into(), serde_json::json!("#0000ff"))
            ]
        );
        assert_eq!(theme.tokens.len(), 2);
        assert_eq!(theme.tokens[0].scope, ["comment", "string"]);
        assert_eq!(theme.tokens[1].settings.font_style.as_deref(), Some("bold"));
        assert_eq!(
            theme.token_property(&["comment.line"], |rule| rule.foreground.as_deref()),
            Some("#00ff00")
        );
        assert!(
            theme.default_settings().is_none(),
            "rules without an empty scope are not defaults"
        );
    }

    #[test]
    fn parses_textmate_and_file_token_colors() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        write(
            &root,
            "tm.tmTheme",
            r##"<?xml version="1.0" encoding="UTF-8"?>
            <plist version="1.0"><dict>
              <key>name</key><string>TextMate</string>
              <key>settings</key><array><dict>
                <key>settings</key><dict><key>foreground</key><string>#abcdef</string></dict>
              </dict></array>
            </dict></plist>"##,
        );
        let theme = write(&root, "theme.json", r#"{"tokenColors": "./tm.tmTheme"}"#);
        let theme = Theme::read(&root, &theme).unwrap();
        assert_eq!(
            theme.default_settings().unwrap().foreground.as_deref(),
            Some("#abcdef")
        );

        let theme = write(&root, "direct.json", r#"{"semanticHighlighting": false}"#);
        let theme = Theme::read(&root, &theme).unwrap();
        assert_eq!(theme.semantic_enabled, Some(false));
    }

    #[test]
    fn rejects_cycles_and_escapes() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        write(&root, "a.json", r#"{"include": "./b.json"}"#);
        write(&root, "b.json", r#"{"include": "./a.json"}"#);
        let error = Theme::read(&root, &root.join("a.json")).unwrap_err();
        assert!(format!("{error:#}").contains("Circular"), "{error:#}");

        let outside = tempfile::tempdir().unwrap();
        let outside = write(
            &outside.path().canonicalize().unwrap(),
            "outside.json",
            r#"{"name": "outside"}"#,
        );
        let theme = write(
            &root,
            "escape.json",
            &format!(r#"{{"include": "{}"}}"#, outside.display()),
        );
        let error = Theme::read(&root, &theme).unwrap_err();
        assert!(format!("{error:#}").contains("must be a file within"));
    }

    #[test]
    fn parses_rgba_variants() {
        assert_eq!(parse_rgba("#abc"), Some(0xaabbccff));
        assert_eq!(parse_rgba("#abcd"), Some(0xaabbccdd));
        assert_eq!(parse_rgba("#112233"), Some(0x112233ff));
        assert_eq!(parse_rgba("#11223344"), Some(0x11223344));
        assert_eq!(parse_rgba("112233"), None);
        assert_eq!(parse_rgba("#12"), None);
        assert_eq!(parse_rgba("#gggggg"), None);
    }
}
