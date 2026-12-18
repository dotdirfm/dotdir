//! Declarative VS Code file-icon themes. No extension code is executed.
#[path = "icon_font.rs"]
mod icon_font;
mod preferences;
use anyhow::{Context, Result, bail};
pub(crate) use preferences::Cache;
use preferences::{Customization, Paint};
use serde::Deserialize;
use std::sync::Arc;
use std::{
    borrow::Cow,
    collections::HashMap,
    fmt::Write as _,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum IconKind {
    File,
    Folder,
    ExpandedFolder,
    RootFolder,
    ExpandedRootFolder,
}

impl IconKind {
    pub fn folder(root: bool, expanded: bool) -> Self {
        match (root, expanded) {
            (true, true) => Self::ExpandedRootFolder,
            (true, false) => Self::RootFolder,
            (false, true) => Self::ExpandedFolder,
            (false, false) => Self::Folder,
        }
    }
}

#[derive(Default, Deserialize, Clone, PartialEq)]
#[serde(default, rename_all = "camelCase")]
struct Associations {
    file: Option<String>,
    folder: Option<String>,
    folder_expanded: Option<String>,
    root_folder: Option<String>,
    root_folder_expanded: Option<String>,
    root_folder_names: HashMap<String, String>,
    root_folder_names_expanded: HashMap<String, String>,
    file_names: HashMap<String, String>,
    file_extensions: HashMap<String, String>,
    folder_names: HashMap<String, String>,
    folder_names_expanded: HashMap<String, String>,
    language_ids: HashMap<String, String>,
}
impl Associations {
    fn normalized(mut self) -> Self {
        for map in [
            &mut self.file_names,
            &mut self.file_extensions,
            &mut self.root_folder_names,
            &mut self.root_folder_names_expanded,
            &mut self.folder_names,
            &mut self.folder_names_expanded,
        ] {
            *map = std::mem::take(map)
                .into_iter()
                .map(|(k, v)| (k.to_lowercase(), v))
                .collect();
        }
        self
    }
    fn overlay(&mut self, other: Self) {
        if other.file.is_some() {
            self.file = other.file;
        }
        if other.folder.is_some() {
            self.folder = other.folder;
        }
        if other.folder_expanded.is_some() {
            self.folder_expanded = other.folder_expanded;
        }
        if other.root_folder.is_some() {
            self.root_folder = other.root_folder;
        }
        if other.root_folder_expanded.is_some() {
            self.root_folder_expanded = other.root_folder_expanded;
        }
        self.root_folder_names.extend(other.root_folder_names);
        self.root_folder_names_expanded
            .extend(other.root_folder_names_expanded);
        self.folder_names_expanded
            .extend(other.folder_names_expanded);
        self.file_names.extend(other.file_names);
        self.file_extensions.extend(other.file_extensions);
        self.folder_names.extend(other.folder_names);
        self.language_ids.extend(other.language_ids);
    }
    fn file_icon(&self, name: &str) -> Option<&str> {
        self.layered_file_icon(name, None)
    }
    // A removed association must fall through to the next matching suffix.
    fn layered_file_icon<'a>(&'a self, name: &str, layer: Option<&'a Self>) -> Option<&'a str> {
        let find = |base: &'a HashMap<String, String>,
                    overrides: Option<&'a HashMap<String, String>>,
                    key: &str| {
            overrides
                .and_then(|m| m.get(key))
                .or_else(|| base.get(key))
                .filter(|id| !id.is_empty())
                .map(String::as_str)
        };
        find(&self.file_names, layer.map(|l| &l.file_names), name)
            .or_else(|| {
                name.match_indices('.').find_map(|(i, _)| {
                    find(
                        &self.file_extensions,
                        layer.map(|l| &l.file_extensions),
                        &name[i + 1..],
                    )
                })
            })
            .or_else(|| {
                language_id(name)
                    .and_then(|id| find(&self.language_ids, layer.map(|l| &l.language_ids), id))
            })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Definition {
    icon_path: Option<PathBuf>,
    font_character: Option<String>,
    font_color: Option<String>,
    font_size: Option<String>,
    font_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThemeFile {
    #[serde(default)]
    customization: Customization,
    #[serde(default)]
    fonts: Vec<icon_font::Font>,
    icon_definitions: HashMap<String, Definition>,
    #[serde(flatten)]
    associations: Associations,
    #[serde(default)]
    light: Associations,
    high_contrast: Option<Associations>,
}

#[derive(Deserialize)]
struct Package {
    #[serde(rename = "displayName")]
    display_name: Option<String>,
    version: Option<String>,
    contributes: Contributions,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Contributions {
    icon_themes: Vec<Contribution>,
}
#[derive(Deserialize)]
struct Contribution {
    id: String,
    label: Option<String>,
    path: PathBuf,
}

pub(crate) enum ThemeIcon {
    Image(PathBuf),
    Glyph { shape: Arc<str>, color: Option<u32> },
}

pub struct IconTheme {
    customization: Customization,
    pub root: PathBuf,
    pub id: String,
    pub name: String,
    pub version: String,
    manifest: PathBuf,
    revision: std::time::SystemTime,
    dark: Associations,
    light: Associations,
    high_contrast: Option<Box<[Associations; 2]>>,
    icons: HashMap<String, ThemeIcon>,
}
impl IconTheme {
    pub fn preferences(&self) -> Option<&str> {
        (!self.customization.prefix.is_empty()).then_some(&self.customization.prefix)
    }
    pub fn choices(extension: &Path, locale: Option<&str>) -> Result<Vec<(String, String)>> {
        let package = Self::package(extension)?;
        let messages = crate::vscode_nls::Locale::detect(locale).manifest(extension);
        Ok(package
            .contributes
            .icon_themes
            .into_iter()
            .map(|entry| {
                let name = entry
                    .label
                    .or_else(|| package.display_name.clone())
                    .unwrap_or_else(|| entry.id.clone());
                (entry.id, messages.translate(&name).to_owned())
            })
            .collect())
    }

    fn package(extension: &Path) -> Result<Package> {
        if !extension.join("package.json").try_exists()?
            && extension.join("extension.yaml").is_file()
        {
            return Ok(serde_json::from_value(
                crate::contributions::portable_theme(extension)?,
            )?);
        }
        serde_json::from_slice(&std::fs::read(extension.join("package.json"))?)
            .context("The folder must contain a VS Code icon-theme package.json")
    }

    pub fn load(extension: &Path, id: Option<&str>) -> Result<Self> {
        let root = extension
            .canonicalize()
            .context("Cannot open icon extension folder")?;
        crate::open_vsx::check_theme(&root, &crate::policy::current())?;
        let package = Self::package(&root)?;
        let contribution = package
            .contributes
            .icon_themes
            .into_iter()
            .find(|entry| id.is_none_or(|id| id == entry.id))
            .context("File icon theme not found in the extension manifest")?;
        let path = confined_file(&root, &root, &contribution.path)?;
        let revision = std::fs::metadata(&path)?.modified()?;
        let theme: ThemeFile = jsonc_parser::parse_to_serde_value(
            std::fs::read_to_string(&path)?.trim_start_matches('\u{feff}'),
            &Default::default(),
        )
        .context("Cannot read icon-theme mappings")?;
        let base = path.parent().unwrap();
        let mut fonts = Vec::new();
        let mut font_error = None;
        let default_size = theme
            .fonts
            .first()
            .and_then(|font| icon_font::scale(font.size.as_deref()))
            .unwrap_or(1.5);
        for font in &theme.fonts {
            match font.load(&root, base) {
                Ok(bytes) => fonts.push((
                    font.id.clone(),
                    bytes,
                    icon_font::scale(font.size.as_deref()).unwrap_or(default_size),
                )),
                Err(error) => font_error = Some(error),
            }
        }
        let default_font = theme.fonts.first().map(|font| font.id.as_str());
        let mut glyphs = icon_font::Glyphs::new(&fonts)?;
        let mut icons = HashMap::new();
        for (id, definition) in theme.icon_definitions {
            if let Some(path) = definition.icon_path {
                icons.insert(id, ThemeIcon::Image(confined_file(&root, base, &path)?));
            } else if let Some(font) = definition.font_id.as_deref().or(default_font)
                && let Some(ch) = definition
                    .font_character
                    .as_deref()
                    .and_then(icon_font::character)
                && let Some(shape) =
                    glyphs.shape(font, ch, icon_font::scale(definition.font_size.as_deref()))
            {
                let color = definition
                    .font_color
                    .as_deref()
                    .and_then(crate::vscode_theme::parse_rgba);
                icons.insert(id, ThemeIcon::Glyph { shape, color });
            }
        }
        if icons.is_empty() {
            return Err(font_error
                .unwrap_or_else(|| anyhow::anyhow!("This theme has no usable file icons")));
        }
        let dark = theme.associations.normalized();
        let mut light = dark.clone();
        light.overlay(theme.light.normalized());
        // Empty contrast blocks are common in generated themes. Do not retain
        // another pair of large association tables for those.
        let high_contrast = theme
            .high_contrast
            .filter(|overlay| overlay != &Associations::default())
            .map(|overlay| {
                let overlay = overlay.normalized();
                let mut variants = Box::new([dark.clone(), light.clone()]);
                variants[0].overlay(overlay.clone());
                variants[1].overlay(overlay);
                variants
            });
        Ok(Self {
            customization: theme.customization,
            root,
            id: contribution.id.clone(),
            name: contribution
                .label
                .or(package.display_name)
                .unwrap_or(contribution.id),
            version: package.version.unwrap_or_default(),
            manifest: path,
            revision,
            dark,
            light,
            high_contrast,
            icons,
        })
    }
    pub fn reload_if_changed(&self) -> Option<Self> {
        let revision = std::fs::metadata(&self.manifest).ok()?.modified().ok()?;
        if revision == self.revision {
            return None;
        }
        // A generator can briefly expose incomplete assets. Retry on the next poll.
        Self::load(&self.root, Some(&self.id)).ok()
    }

    pub fn image(
        &self,
        name: &str,
        kind: IconKind,
        light: bool,
        high_contrast: bool,
        size: f32,
        foreground: gpui_kit::Hsla,
    ) -> Option<gpui_kit::ImageSource> {
        Some(
            self.icon(name, kind, light, high_contrast)?
                .image(size, foreground, self.revision),
        )
    }

    fn associations(&self, light: bool, high_contrast: bool) -> &Associations {
        match (&self.high_contrast, high_contrast) {
            (Some(variants), true) => &variants[usize::from(light)],
            _ if light => &self.light,
            _ => &self.dark,
        }
    }

    /// Maps were loaded once; lookup does no filesystem work. GPUI caches images.
    pub(crate) fn icon(
        &self,
        name: &str,
        kind: IconKind,
        light: bool,
        high_contrast: bool,
    ) -> Option<&ThemeIcon> {
        let associations = self.associations(light, high_contrast);
        let name = name.to_lowercase();
        let asset = |id: &str| self.icons.get(id);
        if kind == IconKind::File {
            return associations
                .file_icon(&name)
                .and_then(asset)
                .or_else(|| associations.file.as_deref().and_then(asset));
        }
        let expanded = matches!(
            kind,
            IconKind::ExpandedFolder | IconKind::ExpandedRootFolder
        );
        if matches!(kind, IconKind::RootFolder | IconKind::ExpandedRootFolder) {
            let named_open = associations
                .root_folder_names_expanded
                .get(&name)
                .filter(|_| expanded);
            let default_open = associations
                .root_folder_expanded
                .as_ref()
                .filter(|_| expanded);
            if let Some(icon) = [
                named_open,
                associations.root_folder_names.get(&name),
                default_open,
                associations.root_folder.as_ref(),
            ]
            .into_iter()
            .flatten()
            .find_map(|id| asset(id))
            {
                return Some(icon);
            }
        }
        let named_open = expanded
            .then(|| associations.folder_names_expanded.get(&name))
            .flatten();
        let default_open = associations.folder_expanded.as_ref().filter(|_| expanded);
        [
            named_open,
            associations.folder_names.get(&name),
            default_open,
            associations.folder.as_ref(),
        ]
        .into_iter()
        .flatten()
        .find_map(|id| asset(id))
    }
}

fn confined_file(root: &Path, base: &Path, path: &Path) -> Result<PathBuf> {
    let resolved = base.join(path).canonicalize().with_context(|| {
        crate::tr!(
            "icon-theme-confined-file-missing-theme-asset",
            path = path.display().to_string()
        )
    })?;
    if !resolved.starts_with(root) || !resolved.is_file() {
        bail!(
            "Theme asset must be a file inside the extension: {}",
            path.display()
        );
    }
    Ok(resolved)
}

// Themes may use languageIds instead of duplicating standard extensions.
fn language_id(name: &str) -> Option<&'static str> {
    Some(match name.rsplit_once('.')?.1 {
        "rs" => "rust",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "javascriptreact",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "typescriptreact",
        "json" => "json",
        "jsonc" => "jsonc",
        "json5" => "json5",
        "py" | "pyw" => "python",
        "rb" => "ruby",
        "go" => "go",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" => "cpp",
        "cs" => "csharp",
        "java" => "java",
        "swift" => "swift",
        "php" => "php",
        "lua" => "lua",
        "sh" | "bash" | "zsh" => "shellscript",
        "ps1" => "powershell",
        "bat" | "cmd" => "bat",
        "html" | "htm" => "html",
        "css" => "css",
        "scss" => "scss",
        "sass" => "sass",
        "less" => "less",
        "md" | "markdown" => "markdown",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "xml" => "xml",
        "ini" | "cfg" => "ini",
        "sql" => "sql",
        "txt" => "plaintext",
        "vue" => "vue",
        "svelte" => "svelte",
        "dart" => "dart",
        "nix" => "nix",
        "svg" => "svg",
        "csv" => "csv",
        "tsv" => "tsv",
        "r" => "r",
        "jl" => "julia",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    pub(super) fn fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("dist")).unwrap();
        std::fs::create_dir(dir.path().join("icons")).unwrap();
        let mut definitions = HashMap::new();
        for id in [
            "file",
            "folder",
            "rust",
            "typescript",
            "test",
            "named",
            "light",
            "src",
            "folder-open",
            "apps-open",
            "apps-light-open",
        ] {
            std::fs::write(dir.path().join(format!("icons/{id}.svg")), "<svg/>").unwrap();
            definitions.insert(id, json!({"iconPath":format!("../icons/{id}.svg")}));
        }
        std::fs::write(dir.path().join("package.json"), json!({"displayName":"Test icons", "version":"1", "contributes":{"iconThemes":[{"id":"test", "label":"Test icons", "path":"dist/icons.json"}]}}).to_string()).unwrap();
        std::fs::write(
            dir.path().join("dist/icons.json"),
            json!({
                "iconDefinitions":definitions, "file":"file", "folder":"folder",
                "fileNames":{"special.test.rs":"named"},
                "fileExtensions":{"rs":"rust", "test.rs":"test"},
                "folderNames":{"src":"src","apps":"named"}, "folderExpanded":"folder-open",
                "folderNamesExpanded":{"apps":"apps-open"}, "languageIds":{"typescript":"typescript"},
                "light":{"fileExtensions":{"rs":"light"}, "folderNamesExpanded":{"APPS":"apps-light-open"}}
            })
            .to_string(),
        )
        .unwrap();
        dir
    }
    fn icon_name(theme: &IconTheme, name: &str, kind: IconKind, light: bool) -> String {
        let ThemeIcon::Image(path) = theme.icon(name, kind, light, false).unwrap() else {
            panic!("expected image")
        };
        path.file_stem().unwrap().to_string_lossy().into_owned()
    }
    #[test]
    fn root_and_contrast_mappings_overlay_regular_themes() {
        let dir = fixture();
        let path = dir.path().join("dist/icons.json");
        let mut data: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        data["rootFolder"] = json!("named");
        data["rootFolderNamesExpanded"] = json!({"APPS": "apps-open"});
        data["highContrast"] =
            json!({"rootFolderNamesExpanded": {"apps": "src"}, "fileExtensions":{"rs":"test"}});
        std::fs::write(path, data.to_string()).unwrap();
        let theme = IconTheme::load(dir.path(), None).unwrap();
        assert_eq!(
            icon_name(&theme, "apps", IconKind::RootFolder, false),
            "named"
        );
        assert_eq!(
            icon_name(&theme, "Apps", IconKind::ExpandedRootFolder, true),
            "apps-open"
        );
        for light in [false, true] {
            for (name, kind, id) in [
                ("Apps", IconKind::ExpandedRootFolder, "src"),
                ("lib.rs", IconKind::File, "test"),
                ("lib.ts", IconKind::File, "typescript"),
            ] {
                assert!(std::ptr::eq(
                    theme.icon(name, kind, light, true).unwrap(),
                    &theme.icons[id]
                ));
            }
        }
        let base = fixture();
        let plain = IconTheme::load(base.path(), None).unwrap();
        assert_eq!(
            icon_name(&plain, "Apps", IconKind::ExpandedRootFolder, true),
            "apps-light-open"
        );
    }
    #[test]
    #[ignore = "requires DOTDIR_TEST_MATERIAL pointing at a staged icon theme"]
    fn material_port_loads_all_declarative_packs() -> Result<()> {
        let root = PathBuf::from(std::env::var("DOTDIR_TEST_MATERIAL")?);
        let choices = IconTheme::choices(&root, None)?;
        assert_eq!(choices.len(), 11);
        for (id, _) in choices {
            let theme = IconTheme::load(&root, Some(&id))?;
            assert_eq!(theme.icons.len(), 1261);
            assert!(theme.high_contrast.is_none());
            assert_eq!(
                icon_name(&theme, "demo", IconKind::ExpandedRootFolder, false),
                "folder-root-open"
            );
            for light in [false, true] {
                assert_eq!(
                    icon_name(&theme, "package.JSON", IconKind::File, light),
                    "nodejs"
                );
                assert_eq!(
                    icon_name(&theme, "src", IconKind::Folder, light),
                    "folder-src"
                );
                assert_eq!(
                    icon_name(&theme, "Src", IconKind::ExpandedFolder, light),
                    "folder-src-open"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn selects_individual_icon_themes_from_a_package() {
        let dir = fixture();
        let manifest = dir.path().join("package.json");
        let mut package: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
        package["contributes"]["iconThemes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"id": "two", "label": "Second", "path": "dist/icons.json"}));
        std::fs::write(manifest, package.to_string()).unwrap();
        let choices = IconTheme::choices(dir.path(), None).unwrap();
        assert_eq!(choices.len(), 2);
        assert_eq!(choices[1], ("two".into(), "Second".into()));
        assert_eq!(
            IconTheme::load(dir.path(), Some("two")).unwrap().name,
            "Second"
        );
        assert!(IconTheme::load(dir.path(), Some("missing")).is_err());
    }

    #[test]
    fn resolves_specific_names_before_compound_extensions_and_language_ids() {
        let dir = fixture();
        let theme = IconTheme::load(dir.path(), None).unwrap();
        assert_eq!(
            icon_name(&theme, "SPECIAL.TEST.RS", IconKind::File, false),
            "named"
        );
        assert_eq!(
            icon_name(&theme, "other.test.rs", IconKind::File, false),
            "test"
        );
        assert_eq!(icon_name(&theme, "main.rs", IconKind::File, false), "rust");
        assert_eq!(
            icon_name(&theme, "index.ts", IconKind::File, false),
            "typescript"
        );
        assert_eq!(
            icon_name(&theme, "unknown.xyz", IconKind::File, false),
            "file"
        );
        assert_eq!(icon_name(&theme, "SRC", IconKind::Folder, false), "src");
        assert_eq!(
            icon_name(&theme, "other", IconKind::Folder, false),
            "folder"
        );
    }
    #[test]
    fn light_overrides_keep_more_specific_base_associations() {
        let dir = fixture();
        let theme = IconTheme::load(dir.path(), None).unwrap();
        assert_eq!(icon_name(&theme, "main.rs", IconKind::File, true), "light");
        assert_eq!(
            icon_name(&theme, "other.test.rs", IconKind::File, true),
            "test"
        );
        assert_eq!(
            icon_name(&theme, "special.test.rs", IconKind::File, true),
            "named"
        );
        assert_eq!(icon_name(&theme, "src", IconKind::Folder, true), "src");
    }
    #[test]
    fn expanded_folders_resolve_by_name_and_color_mode() {
        let dir = fixture();
        let theme = IconTheme::load(dir.path(), None).unwrap();
        assert_eq!(icon_name(&theme, "apps", IconKind::Folder, true), "named");
        assert_eq!(
            icon_name(&theme, "Apps", IconKind::ExpandedFolder, false),
            "apps-open"
        );
        assert_eq!(
            icon_name(&theme, "apps", IconKind::ExpandedFolder, true),
            "apps-light-open"
        );
        assert_eq!(
            icon_name(&theme, "src", IconKind::ExpandedFolder, true),
            "src"
        );
        assert_eq!(
            icon_name(&theme, "other", IconKind::ExpandedFolder, true),
            "folder-open"
        );
    }

    fn render_font_icon(theme: &IconTheme, filename: &str, light: bool) -> u32 {
        let Some(ThemeIcon::Glyph {
            shape,
            color: Some(color),
        }) = theme.icon(filename, IconKind::File, light, false)
        else {
            panic!("expected a colored font icon for {filename}")
        };
        let renderer = gpui_kit::SvgRenderer::new(Arc::new(()));
        let bytes = SvgSource::Glyph(GlyphKey(shape.clone()), *color)
            .bytes()
            .unwrap();
        let svg = renderer.parse_svg(&bytes).unwrap();
        let image = renderer
            .render_parsed(
                &svg,
                gpui_kit::SvgSize::Size(gpui_kit::size(
                    gpui_kit::DevicePixels(32),
                    gpui_kit::DevicePixels(32),
                )),
            )
            .unwrap();
        assert!(
            image
                .as_bytes(0)
                .unwrap()
                .chunks_exact(4)
                .any(|bgra| bgra[3] > 128 && bgra[..3] != [0; 3])
        );
        *color
    }

    #[test]
    fn renders_glyphs_with_font_sources_and_theme_variants() {
        let dir = fixture();
        std::fs::write(
            dir.path().join("icons/glyph.ttf"),
            include_bytes!("../assets/codicons/codicon.ttf"),
        )
        .unwrap();
        std::fs::write(dir.path().join("dist/icons.json"), json!({
            "fonts":[{"id":"icons","src":[{"path":"missing.woff"},{"path":"../icons/glyph.ttf"}],"size":"100%"}],
            "file":"normal","light":{"file":"light"},
            "iconDefinitions":{
                "normal":{"fontCharacter":"\\ea60","fontColor":"#1020ff"},
                "light":{"fontCharacter":"\u{ea60}","fontId":"icons","fontColor":"#ff3010","fontSize":"80%"}
            }
        }).to_string()).unwrap();
        let theme = IconTheme::load(dir.path(), None).unwrap();
        assert_eq!(render_font_icon(&theme, "test.rs", false), 0x1020ffff);
        assert_eq!(render_font_icon(&theme, "test.rs", true), 0xff3010ff);
    }

    #[test]
    #[ignore = "requires the VS Code Seti file icon extension"]
    fn renders_installed_seti_woff() {
        let dir = std::env::var_os("DOTDIR_TEST_SETI").unwrap();
        let theme = IconTheme::load(Path::new(&dir), None).unwrap();
        assert_ne!(
            render_font_icon(&theme, "file.rs", false),
            render_font_icon(&theme, "file.rs", true)
        );
    }

    #[test]
    fn renders_saturation_filters_on_the_root_svg() {
        let bytes = br##"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12" filter="url(#saturation)"><rect width="12" height="12" fill="#ff7043"/><filter id="saturation"><feColorMatrix type="saturate" values="0"/></filter></svg>"##;
        let renderer = gpui_kit::SvgRenderer::new(Arc::new(()));
        let tree = renderer.parse_svg(&svg_icon_paints(bytes)).unwrap();
        let image = renderer
            .render_parsed(
                &tree,
                gpui_kit::SvgSize::Size(gpui_kit::size(
                    gpui_kit::DevicePixels(12),
                    gpui_kit::DevicePixels(12),
                )),
            )
            .unwrap();
        assert!(
            image
                .as_bytes(0)
                .unwrap()
                .chunks_exact(4)
                .any(|p| p[3] == 255 && p[0] != 0 && p[0] == p[1] && p[1] == p[2])
        );
    }

    #[test]
    fn renders_display_p3_paints_with_color_and_alpha() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
          <title>color(display-p3 0 1 0)</title>
          <rect width="8" height="8" fill="color(display-p3 .28 .46 .82 / 50%)"/>
          </svg>"#;
        let converted = svg_icon_paints(svg);
        assert!(
            std::str::from_utf8(&converted)
                .unwrap()
                .contains("<title>color(display-p3 0 1 0)</title>")
        );
        let renderer = gpui_kit::SvgRenderer::new(std::sync::Arc::new(()));
        let tree = renderer.parse_svg(&converted).unwrap();
        let image = renderer
            .render_parsed(
                &tree,
                gpui_kit::SvgSize::Size(gpui_kit::size(
                    gpui_kit::DevicePixels(8),
                    gpui_kit::DevicePixels(8),
                )),
            )
            .unwrap();
        let pixel = &image.as_bytes(0).unwrap()[..4]; // BGRA
        assert!(pixel[0] > pixel[1] && pixel[1] > pixel[2]);
        assert_eq!(pixel[3], 128);
        let untouched = br##"<path fill="#80cbc4"/>"##;
        assert!(matches!(svg_icon_paints(untouched), Cow::Borrowed(_)));
    }

    #[test]
    fn rejects_assets_outside_the_package() {
        let dir = fixture();
        let outside = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(
            dir.path().join("dist/icons.json"),
            json!({"iconDefinitions":{"file":{"iconPath":outside.path()}},"file":"file"})
                .to_string(),
        )
        .unwrap();
        assert!(
            IconTheme::load(dir.path(), None)
                .err()
                .unwrap()
                .to_string()
                .contains("inside the extension")
        );
    }
}

/// usvg accepts sRGB hex paint but not CSS Display P3 paint. Convert only
/// presentation attributes so text, identifiers and asset references stay intact.
fn svg_icon_paints(bytes: &[u8]) -> Cow<'_, [u8]> {
    let Ok(svg) = std::str::from_utf8(bytes) else {
        return Cow::Borrowed(bytes);
    };
    if !svg.contains("display-p3") {
        return Cow::Borrowed(bytes);
    }
    let Ok(document) = roxmltree::Document::parse(svg) else {
        return Cow::Borrowed(bytes);
    };
    let mut output = String::new();
    let mut cursor = 0;
    for attr in document.descendants().flat_map(|node| node.attributes()) {
        if !matches!(
            attr.name(),
            "fill" | "stroke" | "stop-color" | "color" | "flood-color" | "lighting-color"
        ) || !attr.value().contains("display-p3")
        {
            continue;
        }
        let Ok(color) = color::parse_color(attr.value().trim()) else {
            continue;
        };
        let range = attr.range_value();
        output.push_str(&svg[cursor..range.start]);
        let [r, g, b, a] = color
            .to_alpha_color::<color::Srgb>()
            .to_rgba8()
            .to_u8_array();
        write!(output, "#{r:02x}{g:02x}{b:02x}{a:02x}").unwrap();
        cursor = range.end;
    }
    if cursor == 0 {
        return Cow::Borrowed(bytes);
    }
    output.push_str(&svg[cursor..]);
    Cow::Owned(output.into_bytes())
}

/// Color SVG icons must be rasterized at their displayed size, rather than
/// enlarging the 16px intrinsic image. GPUI caches this by path and device size.
#[derive(Clone)]
enum SizedThemeSvg {}

// A glyph outline can contain thousands of coordinates. Its shared allocation
// is stable for the lifetime of the theme and the cached image.
#[derive(Clone)]
struct GlyphKey(Arc<str>);
impl PartialEq for GlyphKey {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for GlyphKey {}
impl std::hash::Hash for GlyphKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::ptr::hash(self.0.as_ptr(), state);
    }
}

#[derive(Clone, Hash, PartialEq, Eq)]
enum SvgSource {
    File(PathBuf, std::time::SystemTime, Paint, Option<PathBuf>),
    Glyph(GlyphKey, u32),
}
impl SvgSource {
    fn bytes(&self) -> std::io::Result<Vec<u8>> {
        match self {
            Self::File(path, _,paint,overlay) => {
                let bytes = std::fs::read(path)?;
                Ok(paint.apply(match svg_icon_paints(&bytes) {
                    Cow::Borrowed(_) => bytes,
                    Cow::Owned(converted) => converted,
                },overlay.as_deref()))
            }
            Self::Glyph(GlyphKey(shape), color) => Ok(format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100' width='100' height='100' fill='#{color:08x}'>{shape}</svg>").into_bytes()),
        }
    }
}
impl gpui_kit::Asset for SizedThemeSvg {
    type Source = (SvgSource, i32);
    type Output =
        std::result::Result<std::sync::Arc<gpui_kit::RenderImage>, gpui_kit::ImageCacheError>;
    fn load(
        source: Self::Source,
        cx: &mut gpui_kit::App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            let svg = renderer.parse_svg(&source.0.bytes()?)?;
            renderer
                .render_parsed(
                    &svg,
                    gpui_kit::SvgSize::Size(gpui_kit::size(
                        gpui_kit::DevicePixels(source.1),
                        gpui_kit::DevicePixels(source.1),
                    )),
                )
                .map_err(Into::into)
        }
    }
}
impl ThemeIcon {
    fn image(
        &self,
        logical_size: f32,
        foreground: gpui_kit::Hsla,
        revision: std::time::SystemTime,
    ) -> gpui_kit::ImageSource {
        self.painted(logical_size, foreground, revision, Paint::default(), None)
    }
    fn painted(
        &self,
        logical_size: f32,
        foreground: gpui_kit::Hsla,
        revision: std::time::SystemTime,
        paint: Paint,
        overlay: Option<PathBuf>,
    ) -> gpui_kit::ImageSource {
        let source = match self {
            Self::Image(path)
                if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("svg")) =>
            {
                SvgSource::File(path.clone(), revision, paint, overlay)
            }
            Self::Image(path) => return path.clone().into(),
            Self::Glyph { shape, color } => SvgSource::Glyph(
                GlyphKey(shape.clone()),
                color.unwrap_or_else(|| foreground.to_rgb().into()),
            ),
        };
        gpui_kit::ImageSource::Custom(std::sync::Arc::new(move |window, cx| {
            let pixels = (logical_size * window.scale_factor())
                .ceil()
                .clamp(1., 512.) as i32;
            window.use_asset::<SizedThemeSvg>(&(source.clone(), pixels), cx)
        }))
    }
}
