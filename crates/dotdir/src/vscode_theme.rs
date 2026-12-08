use crate::{theme::Palette, vscode_nls::Locale};
use anyhow::{Context, Result, bail, ensure};
use gpui_kit::{
    App, Hsla,
    component::{Theme, ThemeMode, highlighter::HighlightTheme},
    rgba,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(schemars::JsonSchema, Clone, Debug, Deserialize, Serialize)]
#[schemars(deny_unknown_fields)]
pub(crate) struct ThemeSource {
    pub path: PathBuf,
    root: PathBuf,
    pub label: Option<String>,
    mode: Option<String>,
}

impl ThemeSource {
    pub fn discover(path: &Path, locale: Option<&str>) -> Result<Vec<Self>> {
        let path = path
            .canonicalize()
            .with_context(|| format!("Cannot open {}", path.display()))?;
        if path.is_file()
            && path
                .file_name()
                .is_some_and(|name| name != "package.json" && name != "extension.yaml")
        {
            let root = path
                .parent()
                .context("Theme file has no parent folder")?
                .into();
            return Ok(vec![Self {
                path,
                root,
                label: None,
                mode: None,
            }]);
        }
        let manifest = if path.is_file() {
            path
        } else if path.join("package.json").is_file() {
            path.join("package.json")
        } else if path.join("extension.yaml").is_file() {
            path.join("extension.yaml")
        } else {
            path.join("extension/package.json")
        };
        let root = manifest
            .parent()
            .context("Extension manifest has no parent folder")?;
        let value: serde_json::Value = if manifest.ends_with("extension.yaml") {
            crate::contributions::portable_theme(root)?
        } else {
            read_json(&manifest)?
        };
        let themes = value["contributes"]["themes"]
            .as_array()
            .filter(|themes| !themes.is_empty())
            .context("This extension does not contribute any color themes")?;
        let locale = Locale::detect(locale);
        let messages = locale.manifest(root);
        let mut sources = Vec::new();
        for theme in themes {
            let Some(path) = theme["path"].as_str().filter(|path| !path.is_empty()) else {
                continue;
            };
            sources.push(Self {
                path: root.join(path),
                root: root.into(),
                label: theme["label"]
                    .as_str()
                    .map(|label| messages.translate(label).into()),
                mode: theme["uiTheme"].as_str().map(str::to_owned),
            });
        }
        ensure!(
            !sources.is_empty(),
            "This extension has no usable color theme paths"
        );
        Ok(sources)
    }
}

pub(crate) struct ImportedTheme {
    pub source: Option<ThemeSource>,
    pub builtin_id: Option<&'static str>,
    pub name: String,
    pub palette: Palette,
    semantic: crate::semantic_theme::ThemeRules,
    editor: Arc<HighlightTheme>,
    textmate: Arc<irosashi::Theme>,
    colors: ThemeColors,
}

type ThemeColors = BTreeMap<String, Option<String>>;

impl ImportedTheme {
    pub fn load(mut source: ThemeSource) -> Result<Self> {
        source.root = source.root.canonicalize()?;
        source.path = theme_path(&source.root, &source.path)?;
        crate::open_vsx::check_theme(&source.path, &crate::policy::current())?;
        let mut theme = ThemeData::default();
        theme.read(&source.root, &source.path, &mut Vec::new())?;
        Self::build(Some(source), theme)
    }

    pub fn builtin(builtin: crate::theme::Builtin) -> Self {
        // The embedded file is self-contained and never resolved against the filesystem.
        let file: ColorThemeFile = serde_json::from_str(builtin.json).expect("bundled color theme");
        assert!(file.include.is_none() && !matches!(file.token_colors, Some(TokenColors::File(_))));
        let mut theme = ThemeData::default();
        theme
            .merge(file, Path::new(""), Path::new(""), &mut Vec::new())
            .expect("embedded colors");
        let mut theme = Self::build(None, theme).expect("valid bundled theme");
        theme.builtin_id = Some(builtin.id);
        theme
    }

    pub fn imported_name(&self) -> Option<String> {
        self.source.as_ref().map(|_| self.name.clone())
    }

    fn build(source: Option<ThemeSource>, mut theme: ThemeData) -> Result<Self> {
        let name = source
            .as_ref()
            .and_then(|s| s.label.clone())
            .or(theme.name.take())
            .unwrap_or_else(|| {
                source
                    .as_ref()
                    .and_then(|s| s.path.file_stem())
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });
        let mode_name = source
            .as_ref()
            .and_then(|s| s.mode.as_deref())
            .or(theme.mode.as_deref());
        let editor_background = color(&theme.colors, &["editor.background"]).or_else(|| {
            theme
                .default_settings()
                .and_then(|rule| rule.background.as_deref())
                .and_then(parse_color)
        });
        let editor_foreground = color(&theme.colors, &["editor.foreground"]).or_else(|| {
            theme
                .default_settings()
                .and_then(|rule| rule.foreground.as_deref())
                .and_then(parse_color)
        });
        let mode = match mode_name {
            Some("vs" | "hc-light" | "light" | "hcLight") => ThemeMode::Light,
            Some(_) => ThemeMode::Dark,
            None if editor_background.is_some_and(|background| background.l > 0.6) => {
                ThemeMode::Light
            }
            None => ThemeMode::Dark,
        };
        let mut palette = Palette::fallback(!mode.is_dark());
        let imported = |keys: &[&str], fallback| color(&theme.colors, keys).unwrap_or(fallback);
        for (slot, name) in palette.ansi.iter_mut().zip([
            "Black",
            "Red",
            "Green",
            "Yellow",
            "Blue",
            "Magenta",
            "Cyan",
            "White",
            "BrightBlack",
            "BrightRed",
            "BrightGreen",
            "BrightYellow",
            "BrightBlue",
            "BrightMagenta",
            "BrightCyan",
            "BrightWhite",
        ]) {
            *slot = imported(&[&format!("terminal.ansi{name}")], *slot);
        }
        palette.high_contrast = matches!(
            mode_name,
            Some("hc-black" | "hc-light" | "hcDark" | "hcLight")
        );
        palette.bg = imported(
            &["sideBar.background"],
            editor_background.unwrap_or(palette.bg),
        );
        palette.fg = imported(
            &["sideBar.foreground", "foreground", "editor.foreground"],
            editor_foreground.unwrap_or(palette.fg),
        );
        palette.secondary = imported(
            &[
                "titleBar.activeBackground",
                "editorGroupHeader.tabsBackground",
            ],
            palette.bg,
        );
        palette.muted = imported(
            &["descriptionForeground", "editorLineNumber.foreground"],
            palette.muted,
        );
        palette.border = imported(
            &[
                "panel.border",
                "sideBar.border",
                "editorGroup.border",
                "contrastBorder",
            ],
            palette.border,
        );
        palette.accent = imported(
            &["button.background", "focusBorder", "textLink.foreground"],
            palette.accent,
        );
        palette.accent_fg = imported(&["button.foreground"], palette.accent_fg);
        palette.selected = imported(
            &[
                "list.activeSelectionBackground",
                "list.hoverBackground",
                "editor.selectionBackground",
            ],
            palette.selected,
        );
        palette.selected_fg = Some(imported(&["list.activeSelectionForeground"], palette.fg));
        palette.marked = imported(&["list.inactiveSelectionBackground"], palette.marked);
        palette.input = imported(
            &[
                "input.background",
                "quickInput.background",
                "editor.background",
            ],
            palette.input,
        );
        palette.checkbox_border = crate::theme::checkbox_border(
            palette.bg,
            ["checkbox.border", "input.border", "contrastBorder"]
                .into_iter()
                .filter_map(|key| color(&theme.colors, &[key]))
                .chain([palette.muted, palette.fg.opacity(0.65), palette.fg]),
        );
        // The closed field and the open list can have different surfaces.
        palette.dropdown_field_bg = imported(&["dropdown.background"], palette.input);
        palette.dropdown_field_fg =
            imported(&["dropdown.foreground", "input.foreground"], palette.fg);
        palette.dropdown_border = color(&theme.colors, &["dropdown.border"]);
        palette.dropdown_bg = imported(
            &[
                "dropdown.listBackground",
                "dropdown.background",
                "editorSuggestWidget.background",
                "menu.background",
            ],
            palette.dropdown_bg,
        );
        palette.dropdown_fg = imported(
            &[
                "dropdown.foreground",
                "editorSuggestWidget.foreground",
                "menu.foreground",
            ],
            palette.fg,
        );
        palette.hover_colors = Some((
            imported(
                &["editorHoverWidget.background", "editorWidget.background"],
                palette.input,
            ),
            imported(
                &["editorHoverWidget.foreground", "editorWidget.foreground"],
                editor_foreground.unwrap_or(palette.fg),
            ),
        ));
        palette.command_bg = palette.input;
        palette.folder = imported(
            &["symbolIcon.folderForeground", "icon.foreground"],
            palette.muted,
        );
        palette.error = imported(
            &["errorForeground", "editorError.foreground"],
            palette.error,
        );
        palette.git.added = imported(
            &["gitDecoration.addedResourceForeground"],
            palette.git.added,
        );
        palette.git.untracked = imported(
            &["gitDecoration.untrackedResourceForeground"],
            palette.git.added,
        );
        palette.git.modified = imported(
            &["gitDecoration.modifiedResourceForeground"],
            palette.accent,
        );
        palette.git.renamed = imported(
            &["gitDecoration.renamedResourceForeground"],
            palette.git.modified,
        );
        palette.git.deleted = imported(&["gitDecoration.deletedResourceForeground"], palette.error);
        palette.gutter = [
            imported(&["editorGutter.addedBackground"], palette.git.added),
            imported(&["editorGutter.modifiedBackground"], palette.gutter[1]),
            imported(&["editorGutter.deletedBackground"], palette.git.deleted),
        ];
        palette.git.conflict = imported(
            &["gitDecoration.conflictingResourceForeground"],
            palette.error,
        );

        let mut editor = if mode.is_dark() {
            HighlightTheme::default_dark()
        } else {
            HighlightTheme::default_light()
        }
        .as_ref()
        .clone();
        editor.name = name.clone();
        editor.style.editor_background = editor_background;
        editor.style.editor_foreground = editor_foreground;
        editor.style.editor_active_line = color(&theme.colors, &["editor.lineHighlightBackground"]);
        editor.style.editor_line_number = color(&theme.colors, &["editorLineNumber.foreground"]);
        editor.style.editor_active_line_number =
            color(&theme.colors, &["editorLineNumber.activeForeground"]);
        editor.style.editor_gutter_background = color(&theme.colors, &["editorGutter.background"]);
        editor.style.editor_invisible = color(&theme.colors, &["editorWhitespace.foreground"]);
        theme.apply_token_colors(&mut editor)?;
        // Irosashi keeps the first equally specific rule. VS Code theme includes
        // load base rules first and allow later rules to override them.
        theme.tokens.reverse();
        Ok(Self {
            builtin_id: None,
            source,
            name,
            palette,
            semantic: theme.semantic,
            editor: Arc::new(editor),
            textmate: Arc::new(irosashi::Theme::parse(&serde_json::to_vec(&json!({
                "tokenColors": theme.tokens
            }))?)?),
            colors: theme.colors,
        })
    }

    pub fn apply(&self, cx: &mut App) {
        let palette = self.palette;
        palette.apply(cx);
        cx.set_global(crate::file_decorations::Colors(
            self.colors
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), parse_color(v.as_deref()?)?)))
                .collect(),
        ));
        cx.set_global(self.semantic.clone());
        cx.set_global(crate::textmate::ActiveTheme(Some(self.textmate.clone())));
        Theme::update(cx, |theme| {
            theme.highlight_theme = self.editor.clone();
            let colors = &mut theme.colors;
            colors.foreground = self.editor.style.editor_foreground.unwrap_or(palette.fg);
            colors.caret =
                color(&self.colors, &["editorCursor.foreground"]).unwrap_or(colors.foreground);
            colors.selection =
                color(&self.colors, &["editor.selectionBackground"]).unwrap_or(palette.selected);
            colors.ring = color(&self.colors, &["focusBorder"]).unwrap_or(palette.accent);
            colors.scrollbar_thumb = color(&self.colors, &["scrollbarSlider.background"])
                .unwrap_or(colors.scrollbar_thumb);
            colors.scrollbar_thumb_hover =
                color(&self.colors, &["scrollbarSlider.hoverBackground"])
                    .unwrap_or(colors.scrollbar_thumb_hover);
        });
    }
}

fn theme_path(root: &Path, path: &Path) -> Result<PathBuf> {
    let path = path
        .canonicalize()
        .with_context(|| format!("Cannot open {}", path.display()))?;
    ensure!(
        path.starts_with(root) && path.is_file(),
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

fn color(colors: &ThemeColors, names: &[&str]) -> Option<Hsla> {
    names
        .iter()
        .find_map(|name| parse_color(colors.get(*name)?.as_deref()?))
}

pub(crate) fn parse_color(text: &str) -> Option<Hsla> {
    parse_rgba(text).map(|value| rgba(value).into())
}

pub(crate) fn parse_rgba(text: &str) -> Option<u32> {
    let hex = text.strip_prefix('#')?;
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    let value = match hex.len() {
        3 | 4 => {
            let expanded = (0..hex.len()).rev().fold(0, |result, i| {
                (result << 8) | ((value >> (i * 4)) & 15) * 17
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

#[derive(Default)]
struct ThemeData {
    semantic: crate::semantic_theme::ThemeRules,
    name: Option<String>,
    mode: Option<String>,
    colors: ThemeColors,
    tokens: Vec<TokenRule>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ColorThemeFile {
    semantic_highlighting: Option<bool>,
    #[serde(default)]
    semantic_token_colors: serde_json::Value,
    name: Option<String>,
    #[serde(rename = "type")]
    mode: Option<String>,
    include: Option<PathBuf>,
    #[serde(default)]
    colors: ThemeColors,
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

#[derive(Deserialize, Serialize)]
struct TokenRule {
    #[serde(default, deserialize_with = "read_scopes")]
    scope: Vec<String>,
    settings: TokenStyle,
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

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct TokenStyle {
    foreground: Option<String>,
    background: Option<String>,
    font_style: Option<String>,
}

impl ThemeData {
    fn read(&mut self, root: &Path, path: &Path, includes: &mut Vec<PathBuf>) -> Result<()> {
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
            self.read(root, &directory.join(include), includes)?;
        }
        self.semantic
            .extend(file.semantic_highlighting, &file.semantic_token_colors);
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

    fn default_settings(&self) -> Option<&TokenStyle> {
        self.tokens
            .iter()
            .rev()
            .find(|rule| rule.scope.is_empty())
            .map(|rule| &rule.settings)
    }

    fn token_property<'a>(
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

    fn apply_token_colors(&self, editor: &mut HighlightTheme) -> Result<()> {
        let mut syntax = serde_json::to_value(&editor.style.syntax)?;
        for &(capture, scopes) in CAPTURE_SCOPES {
            let foreground = self
                .token_property(scopes, |rule| rule.foreground.as_deref())
                .and_then(parse_color);
            let font = self.token_property(scopes, |rule| rule.font_style.as_deref());
            let style = &mut syntax[capture];
            if let Some(foreground) = foreground {
                style["color"] = json!(foreground);
            }
            if let Some(font) = font {
                let mut styles = font.split_whitespace();
                style["font_style"] = json!(if styles.any(|style| style == "italic") {
                    "italic"
                } else {
                    "normal"
                });
                style["font_weight"] =
                    json!(if font.split_whitespace().any(|style| style == "bold") {
                        700
                    } else {
                        400
                    });
            }
        }
        editor.style.syntax = serde_json::from_value(syntax)?;
        Ok(())
    }
}

// Tree-sitter captures are broader than TextMate scopes. Use representative
// scopes for each capture and prefer a more specific matching rule.
pub(crate) const CAPTURE_SCOPES: &[(&str, &[&str])] = &[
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

    #[test]
    fn daylight_uses_light_editor_and_panel_colors() {
        let builtin = crate::theme::builtin("daylight");
        let theme = ImportedTheme::builtin(builtin);
        assert_eq!(theme.builtin_id, Some("daylight"));
        assert_eq!(theme.name, builtin.label);
        assert!(!theme.palette.mode.is_dark());
        assert_eq!(Some(theme.palette.bg), parse_color("#f6f9fd"));
        assert_eq!(theme.editor.style.editor_background, parse_color("#fcfdff"));
        assert_eq!(Some(theme.palette.accent), parse_color("#a34900"));
        assert_eq!(Some(theme.palette.marked), parse_color("#c5e0ff"));
        assert_eq!(
            Some(theme.palette.dropdown_field_bg),
            parse_color("#ffffff")
        );
        assert_eq!(Some(theme.palette.dropdown_bg), parse_color("#edf2f8"));
    }
    #[test]
    fn midnight_is_self_contained_and_includes_editor_colors() {
        let theme = ImportedTheme::builtin(crate::theme::builtin("midnight"));
        assert!(theme.source.is_none());
        assert_eq!(theme.name, "DotDir Midnight");
        assert_eq!(Some(theme.palette.bg), parse_color("#141e2c"));
        assert_eq!(theme.editor.style.editor_background, parse_color("#101722"));
        assert_eq!(Some(theme.palette.accent), parse_color("#ffb454"));
        assert_eq!(Some(theme.palette.marked), parse_color("#24486b"));
        assert_eq!(
            Some(theme.palette.dropdown_field_bg),
            parse_color("#202d40")
        );
        assert_eq!(theme.palette.dropdown_field_fg, theme.palette.fg);
    }

    #[test]
    fn imports_localized_theme_variants_and_inherited_token_colors() {
        let extension = tempfile::tempdir().unwrap();
        let root = extension.path();
        fs::write(
            root.join("package.json"),
            r#"{
            "contributes":{"themes":[
                {"label":"%theme%","uiTheme":"vs","path":"themes/child.jsonc"},
                {"label":"Dark","uiTheme":"vs-dark","path":"themes/base.json"}
            ]}
        }"#,
        )
        .unwrap();
        fs::write(
            root.join("package.nls.json"),
            r#"{"theme":"Light variant"}"#,
        )
        .unwrap();
        fs::write(
            root.join("package.nls.fr.json"),
            r#"{"theme":"Thème clair"}"#,
        )
        .unwrap();
        fs::create_dir(root.join("themes")).unwrap();
        fs::write(root.join("themes/base.json"), r##"{
            "colors":{"editor.background":"#123","editor.foreground":"#FFF","sideBar.background":"#202020","terminal.ansiBlue":"#123456"},
            "tokenColors":[{"scope":"comment, string","settings":{"foreground":"#FF0000","fontStyle":"italic"}}]
        }"##).unwrap();
        fs::write(root.join("themes/child.jsonc"), r##"{
            // Use the base palette with a different editor background.
            "include":"./base.json",
            "colors":{"editor.background":"#F0E0D0",},
            "tokenColors":[{"scope":["string"],"settings":{"foreground":"#008000","fontStyle":"bold"}}],
        }"##).unwrap();

        let mut sources = ThemeSource::discover(root, Some("fr-CA"))
            .unwrap()
            .into_iter();
        let theme = ImportedTheme::load(sources.next().unwrap()).unwrap();
        assert_eq!(theme.name, "Thème clair");
        assert!(!theme.palette.mode.is_dark());
        assert_eq!(theme.palette.bg, Hsla::from(rgba(0x202020ff)));
        assert_eq!(theme.palette.ansi[4], Hsla::from(rgba(0x123456ff)));
        assert_eq!(
            theme.editor.style.editor_background,
            Some(rgba(0xf0e0d0ff).into())
        );
        let resolved = theme
            .textmate
            .resolve(&["text.html.basic", "string.quoted.double.html"]);
        assert_eq!(
            theme.textmate.color(resolved.foreground.unwrap()),
            "#008000"
        );
        assert!(resolved.font_style.unwrap().is_bold());
        let syntax = &theme.editor.style.syntax;
        let string = syntax.style("string").unwrap();
        assert_eq!(string.color, Some(rgba(0x008000ff).into()));
        assert_eq!(string.font_weight, Some(gpui_kit::FontWeight::BOLD));
        assert_eq!(
            syntax.style("comment").unwrap().font_style,
            Some(gpui_kit::FontStyle::Italic)
        );
        assert!(
            ImportedTheme::load(sources.next().unwrap())
                .unwrap()
                .palette
                .mode
                .is_dark()
        );
    }

    #[test]
    fn dropdowns_use_list_colors_independently_of_editor_hovers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("theme.json");
        let theme = json!({"colors": {
            "dropdown.listBackground": "#242936",
            "dropdown.background": "#111111",
            "dropdown.border": "#456789",
            "dropdown.foreground": "#eeeeee",
            "editorHoverWidget.background": "#090909",
            "editorHoverWidget.foreground": "#cccccc",
        }});
        fs::write(&path, theme.to_string()).unwrap();
        let source = ThemeSource::discover(&path, None).unwrap().pop().unwrap();
        let palette = ImportedTheme::load(source).unwrap().palette;
        assert_eq!(palette.dropdown_field_bg, parse_color("#111111").unwrap());
        assert_eq!(palette.dropdown_field_fg, parse_color("#eeeeee").unwrap());
        assert_eq!(palette.dropdown_border, parse_color("#456789"));
        assert_eq!(palette.dropdown_bg, parse_color("#242936").unwrap());
        assert_eq!(palette.dropdown_fg, parse_color("#eeeeee").unwrap());
        assert_eq!(
            palette.hover_colors,
            Some((
                parse_color("#090909").unwrap(),
                parse_color("#cccccc").unwrap()
            ))
        );
    }

    #[test]
    fn checkbox_outline_prefers_visible_theme_borders() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("theme.json");
        for (surface, checkbox, input, expected) in [
            ("#ffffff", "#146020", "#242424", "#146020"),
            ("#ffffff", "#00000010", "#242424", "#242424"),
            ("#202020", "#202020", "#aaaaaa", "#aaaaaa"),
            ("#202020", "#202020", "#202020", "#d0d0d0"),
        ] {
            let theme = json!({"colors": {
                "sideBar.background": surface, "input.background": surface,
                "checkbox.border": checkbox, "input.border": input,
                "descriptionForeground": "#d0d0d0",
            }});
            fs::write(&path, theme.to_string()).unwrap();
            let source = ThemeSource::discover(&path, None).unwrap().pop().unwrap();
            let palette = ImportedTheme::load(source).unwrap().palette;
            assert_eq!(palette.checkbox_border, parse_color(expected).unwrap());
            assert_eq!(palette.input, parse_color(surface).unwrap());
        }
    }

    #[test]
    fn textmate_theme_supplies_editor_defaults_and_token_colors() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("legacy.tmTheme");
        plist::to_file_xml(
            &path,
            &json!({
                "name": "Legacy theme",
                "settings": [
                    {"settings": {"background": "#fff", "foreground": "#000"}},
                    {"scope": "constant.numeric", "settings": {"foreground": "#639"}}
                ]
            }),
        )
        .unwrap();
        let theme = ImportedTheme::load(ThemeSource::discover(&path, None).unwrap().pop().unwrap())
            .unwrap();
        assert_eq!(theme.name, "Legacy theme");
        assert!(!theme.palette.mode.is_dark());
        assert_eq!(theme.palette.bg, Hsla::from(rgba(0xffffffff)));
        assert_eq!(
            theme.editor.style.syntax.style("number").unwrap().color,
            Some(rgba(0x663399ff).into())
        );
    }
}
