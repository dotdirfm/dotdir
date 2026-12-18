use crate::{theme::Palette, vscode_nls::Locale};
use anyhow::{Context, Result, ensure};
use dotdir_vscode_theme::{CAPTURE_SCOPES, Theme as ParsedTheme};
use gpui_kit::{
    App, Hsla,
    component::{Theme, ThemeMode, highlighter::HighlightTheme},
    rgba,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use std::{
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
        let path = path.canonicalize().with_context(|| {
            crate::tr!(
                "vscode-theme-discover-cannot-open",
                path = path.display().to_string()
            )
        })?;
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

type ThemeColors = dotdir_vscode_theme::Colors;

impl ImportedTheme {
    pub fn load(mut source: ThemeSource) -> Result<Self> {
        source.root = source.root.canonicalize()?;
        source.path = theme_path(&source.root, &source.path)?;
        crate::open_vsx::check_theme(&source.path, &crate::policy::current())?;
        let theme = ParsedTheme::read(&source.root, &source.path)?;
        Self::build(Some(source), theme)
    }

    pub fn builtin(builtin: crate::theme::Builtin) -> Self {
        // The embedded file is self-contained and never resolved against the filesystem.
        let theme = ParsedTheme::parse(builtin.json).expect("bundled color theme");
        let mut theme = Self::build(None, theme).expect("valid bundled theme");
        theme.builtin_id = Some(builtin.id);
        theme
    }

    pub fn imported_name(&self) -> Option<String> {
        self.source.as_ref().map(|_| self.name.clone())
    }

    fn build(source: Option<ThemeSource>, mut theme: ParsedTheme) -> Result<Self> {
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
        apply_token_colors(&theme, &mut editor)?;
        // Irosashi keeps the first equally specific rule. VS Code theme includes
        // load base rules first and allow later rules to override them.
        theme.tokens.reverse();
        let mut semantic = crate::semantic_theme::ThemeRules::default();
        semantic.extend_colors(
            theme.semantic_enabled.take(),
            theme.semantic_colors.drain(..),
        );
        Ok(Self {
            builtin_id: None,
            source,
            name,
            palette,
            semantic,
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

fn apply_token_colors(theme: &ParsedTheme, editor: &mut HighlightTheme) -> Result<()> {
    let mut syntax = serde_json::to_value(&editor.style.syntax)?;
    for &(capture, scopes) in CAPTURE_SCOPES {
        let foreground = theme
            .token_property(scopes, |rule| rule.foreground.as_deref())
            .and_then(parse_color);
        let font = theme.token_property(scopes, |rule| rule.font_style.as_deref());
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
            style["font_weight"] = json!(if font.split_whitespace().any(|style| style == "bold") {
                700
            } else {
                400
            });
        }
    }
    editor.style.syntax = serde_json::from_value(syntax)?;
    Ok(())
}

fn theme_path(root: &Path, path: &Path) -> Result<PathBuf> {
    let path = path.canonicalize().with_context(|| {
        crate::tr!(
            "vscode-theme-theme-path-cannot-open",
            path = path.display().to_string()
        )
    })?;
    ensure!(
        path.starts_with(root) && path.is_file(),
        "Theme resource must be a file within {}",
        root.display()
    );
    Ok(path)
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let text = fs::read_to_string(path).with_context(|| {
        crate::tr!(
            "vscode-theme-read-json-cannot-read",
            path = path.display().to_string()
        )
    })?;
    jsonc_parser::parse_to_serde_value(text.trim_start_matches('\u{feff}'), &Default::default())
        .with_context(|| {
            crate::tr!(
                "vscode-theme-read-json-invalid-json-theme-data-in",
                path = path.display().to_string()
            )
        })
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
    dotdir_vscode_theme::parse_rgba(text)
}

// Tree-sitter captures are broader than TextMate scopes. Use representative
// scopes for each capture and prefer a more specific matching rule.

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
