//! Semantic selectors are resolved against the provider's legend. Modifier bit
//! positions belong to that provider, not to the extension manifest or theme.
use crate::{textmate, vscode_theme::parse_color};
use gpui_kit::{FontStyle, FontWeight, HighlightStyle, StrikethroughStyle, UnderlineStyle, px};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone)]
struct Selector {
    kind: String,
    modifiers: Vec<String>,
    language: Option<String>,
}

impl Selector {
    fn new(key: &str) -> Self {
        let (token, language) = key
            .split_once(':')
            .map_or((key, None), |(t, l)| (t, Some(l.to_owned())));
        let mut parts = token.split('.');
        Self {
            kind: parts.next().unwrap_or("").into(),
            modifiers: parts.map(str::to_owned).collect(),
            language,
        }
    }
    fn score(&self, types: &[&str], modifiers: &[&str], language: &str) -> Option<i32> {
        if self.language.as_deref().is_some_and(|l| l != language)
            || !self
                .modifiers
                .iter()
                .all(|m| modifiers.contains(&m.as_str()))
        {
            return None;
        }
        let kind = if self.kind == "*" {
            0
        } else {
            100 - types.iter().position(|t| *t == self.kind)? as i32
        };
        Some(kind + 100 * self.modifiers.len() as i32 + 10 * i32::from(self.language.is_some()))
    }
}

#[derive(Default)]
pub(crate) struct Contributions {
    parents: HashMap<String, String>,
    scopes: Vec<(Selector, Vec<String>)>,
}

impl Contributions {
    pub fn register(&mut self, manifest: &Value) {
        for item in manifest["semanticTokenTypes"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let (Some(id), Some(parent)) = (item["id"].as_str(), item["superType"].as_str()) {
                self.parents.insert(id.into(), parent.into());
            }
        }
        for group in manifest["semanticTokenScopes"]
            .as_array()
            .into_iter()
            .flatten()
        {
            for (key, values) in group["scopes"].as_object().into_iter().flatten() {
                let mut selector = Selector::new(key);
                if let Some(lang) = group["language"].as_str() {
                    selector.language = Some(lang.into());
                }
                let scopes = values
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                self.scopes.push((selector, scopes));
            }
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct ThemeRules {
    pub enabled: Option<bool>,
    colors: Vec<(Selector, Value)>,
}

impl ThemeRules {
    pub fn customize(&mut self, value: &Value, theme: &str) {
        self.extend(value["enabled"].as_bool(), &value["rules"]);
        if let Some(block) = value.get(format!("[{theme}]")) {
            self.extend(block["enabled"].as_bool(), &block["rules"]);
        }
    }
    pub fn extend(&mut self, enabled: Option<bool>, rules: &Value) {
        self.enabled = enabled.or(self.enabled);
        self.colors.extend(
            rules
                .as_object()
                .into_iter()
                .flatten()
                .map(|(key, v)| (Selector::new(key), v.clone())),
        );
    }

    pub fn extend_colors(
        &mut self,
        enabled: Option<bool>,
        colors: impl IntoIterator<Item = (String, Value)>,
    ) {
        self.enabled = enabled.or(self.enabled);
        self.colors.extend(
            colors
                .into_iter()
                .map(|(key, value)| (Selector::new(&key), value)),
        );
    }
}

impl gpui_kit::Global for ThemeRules {}

pub(crate) fn capture(kind: &str) -> &str {
    match kind {
        "class" | "interface" | "struct" | "typeParameter" | "namespace" | "trait"
        | "typeAlias" => "type",
        "enumMember" => "variant",
        "method" | "macro" => "function",
        "parameter" | "selfKeyword" => "variable",
        "decorator" => "attribute",
        "regexp" => "string.regex",
        "modifier" => "keyword",
        other => other,
    }
}

pub(crate) struct Resolver {
    pub contributions: std::sync::Arc<Contributions>,
    pub rules: ThemeRules,
    pub textmate: Option<std::sync::Arc<irosashi::Theme>>,
    pub editor: std::sync::Arc<gpui_kit::component::highlighter::HighlightTheme>,
}

impl Resolver {
    pub fn resolve(&self, kind: &str, modifiers: &[&str], lang: &str) -> Option<HighlightStyle> {
        let mut types = vec![kind];
        while let Some(parent) = self.contributions.parents.get(*types.last()?) {
            if types.contains(&parent.as_str()) {
                break;
            }
            types.push(parent);
        }
        let mut style = types
            .iter()
            .find_map(|kind| self.editor.style.syntax.style(capture(kind)))
            .unwrap_or_default();
        // VS Code scope mappings belong to the exact token type. Subtypes inherit
        // semantic color rules, but do not inherit their parent's TextMate mapping.
        let mut scopes: Vec<_> = self
            .contributions
            .scopes
            .iter()
            .filter_map(|(s, v)| Some((s.score(&[kind], modifiers, lang)?, v)))
            .collect();
        scopes.sort_by_key(|(score, _)| *score);
        let candidates = || scopes.iter().rev().flat_map(|(_, v)| v.iter());
        let themed = self.textmate.as_ref().and_then(|theme| {
            candidates().find_map(|scope| {
                let stack: Vec<_> = scope.split_whitespace().collect();
                let result = textmate::theme_style(theme, &stack);
                (result != HighlightStyle::default()).then_some(result)
            })
        });
        if let Some(scoped) = themed.or_else(|| {
            candidates().find_map(|scope| {
                scope.split_whitespace().rev().find_map(|s| {
                    textmate::capture(s).and_then(|c| self.editor.style.syntax.style(c))
                })
            })
        }) {
            style = style.highlight(scoped);
        }
        let mut matches: Vec<_> = self
            .rules
            .colors
            .iter()
            .filter_map(|(s, v)| Some((s.score(&types, modifiers, lang)?, v)))
            .collect();
        matches.sort_by_key(|(score, _)| *score);
        for (_, rule) in matches {
            if let Some(color) = rule
                .as_str()
                .or_else(|| rule["foreground"].as_str())
                .and_then(parse_color)
            {
                style.color = Some(color);
            }
            let font = rule["fontStyle"].as_str();
            let flag = |name| {
                rule[name]
                    .as_bool()
                    .or_else(|| font.map(|s| s.split_whitespace().any(|w| w == name)))
            };
            if let Some(b) = flag("bold") {
                style.font_weight = Some(if b {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                });
            }
            if let Some(b) = flag("italic") {
                style.font_style = Some(if b {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                });
            }
            if let Some(b) = flag("underline") {
                style.underline = b.then(|| UnderlineStyle {
                    thickness: px(1.),
                    ..Default::default()
                });
            }
            if let Some(b) = flag("strikethrough") {
                style.strikethrough = b.then(|| StrikethroughStyle {
                    thickness: px(1.),
                    ..Default::default()
                });
            }
        }
        (style != HighlightStyle::default()).then_some(style)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::component::highlighter::HighlightTheme;
    use serde_json::json;

    fn verify_java(contributes: &Value) {
        let mut declarations = Contributions::default();
        declarations.register(contributes);
        let mut rules = ThemeRules::default();
        rules.extend(
            Some(true),
            &json!({
                "class": "#010203",
                "*.private": {"italic": true},
                "record.private:java": {"foreground": "#334455","bold":true}
            }),
        );
        let resolver = Resolver {
            contributions: declarations.into(), rules,
            editor: HighlightTheme::default_dark(),
            textmate: Some(irosashi::Theme::parse(br##"{"tokenColors":[{"scope":"constant.other.key.java","settings":{"foreground":"#123456"}}]}"##).unwrap().into()),
        };
        let public = resolver.resolve("record", &["public"], "java").unwrap();
        assert_eq!(public.color, parse_color("#010203"));
        let private = resolver.resolve("record", &["private"], "java").unwrap();
        assert_eq!(private.color, parse_color("#334455"));
        assert_eq!(private.font_style, Some(FontStyle::Italic));
        assert_eq!(private.font_weight, Some(FontWeight::BOLD));
        assert_eq!(
            resolver
                .resolve("record", &["private"], "other")
                .unwrap()
                .color,
            public.color
        );
        assert_eq!(
            resolver
                .resolve("annotationMember", &[], "java")
                .unwrap()
                .color,
            parse_color("#123456")
        );
        let features = crate::open_vsx_features::features(&json!({"contributes":contributes}));
        for name in [
            "Semantic Token Types",
            "Semantic Token Modifiers",
            "Semantic Token Scopes",
        ] {
            assert!(
                features[name]
                    .iter()
                    .all(|row| row.support == crate::open_vsx_features::Support::Supported)
            );
        }
    }

    #[test]
    fn configured_python_bold_inherits_themes_foreground() {
        let mut rules = ThemeRules::default();
        rules.extend(Some(true), &json!({"variable":"#123456"}));
        rules.customize(
            &json!({"rules":{"variable.readonly:python":{"bold":true}}}),
            "Ayu",
        );
        let resolver = Resolver {
            contributions: Default::default(),
            rules,
            editor: HighlightTheme::default_dark(),
            textmate: None,
        };
        let python = resolver
            .resolve("variable", &["readonly"], "python")
            .unwrap();
        assert_eq!(python.color, parse_color("#123456"));
        assert_eq!(python.font_weight, Some(FontWeight::BOLD));
        assert_ne!(
            resolver
                .resolve("variable", &["readonly"], "rust")
                .unwrap()
                .font_weight,
            python.font_weight
        );
    }

    #[test]
    fn java_modifiers_inheritance_and_scope_fallback() {
        verify_java(&json!({
            "semanticTokenTypes":[{"id":"record","superType":"class"},{"id":"annotationMember","superType":"method"}],
            "semanticTokenModifiers":[{"id":"public"},{"id":"private"}],
            "semanticTokenScopes":[{"language":"java","scopes":{"annotationMember":["entity.name.annotationMember.java","constant.other.key.java"]}}]
        }));
    }

    #[test]
    fn yaml_property_keeps_the_string_key_color() {
        let manifest = dotdir_extension_api::manifest_str(include_str!(
            "../../../extensions/marketplace/yaml/extension.yaml"
        ))
        .unwrap();
        let mut contributions = Contributions::default();
        contributions.register(&manifest["contributes"]);
        let textmate = irosashi::Theme::parse(include_bytes!("../assets/midnight.json")).unwrap();
        let resolver = Resolver {
            contributions: contributions.into(),
            rules: ThemeRules::default(),
            textmate: Some(textmate.into()),
            editor: HighlightTheme::default_dark(),
        };
        let property = resolver.resolve("property", &[], "yaml").unwrap();
        assert_eq!(property.color, parse_color("#92e4bf"));

        let mut builtin = Contributions::default();
        builtin.register(&manifest["contributes"]);
        let resolver = Resolver {
            contributions: builtin.into(),
            rules: ThemeRules::default(),
            textmate: None,
            editor: HighlightTheme::default_dark(),
        };
        let property = resolver.resolve("property", &[], "yaml").unwrap();
        assert_eq!(property.color, parse_color("#A3E09F"));
    }

    #[test]
    #[ignore = "requires Red Hat Java's extension manifest"]
    fn redhat_java_semantic_contributions() {
        let path = std::env::var_os("DOTDIR_TEST_JAVA_MANIFEST").unwrap();
        let manifest: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        verify_java(&manifest["contributes"]);
    }
}
