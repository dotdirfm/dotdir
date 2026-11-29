//! Declarative VS Code file-icon themes. No extension code is executed.
use anyhow::{Context, Result, bail};
use serde::Deserialize;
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
}

#[derive(Default, Deserialize, Clone)]
#[serde(default, rename_all = "camelCase")]
struct Associations {
    file: Option<String>,
    folder: Option<String>,
    folder_expanded: Option<String>,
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
        self.folder_names_expanded
            .extend(other.folder_names_expanded);
        self.file_names.extend(other.file_names);
        self.file_extensions.extend(other.file_extensions);
        self.folder_names.extend(other.folder_names);
        self.language_ids.extend(other.language_ids);
    }
    fn file_icon(&self, name: &str) -> Option<&str> {
        self.file_names
            .get(name)
            .or_else(|| {
                name.match_indices('.')
                    .find_map(|(i, _)| self.file_extensions.get(&name[i + 1..]))
            })
            .or_else(|| language_id(name).and_then(|id| self.language_ids.get(id)))
            .map(String::as_str)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Definition {
    icon_path: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThemeFile {
    icon_definitions: HashMap<String, Definition>,
    #[serde(flatten)]
    associations: Associations,
    #[serde(default)]
    light: Associations,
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

pub struct IconTheme {
    pub root: PathBuf,
    pub id: String,
    pub name: String,
    pub version: String,
    dark: Associations,
    light: Associations,
    icons: HashMap<String, PathBuf>,
}
impl IconTheme {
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
        serde_json::from_slice(&std::fs::read(extension.join("package.json"))?)
            .context("The directory must contain a VS Code icon-theme package.json")
    }

    pub fn load(extension: &Path, id: Option<&str>) -> Result<Self> {
        let root = extension
            .canonicalize()
            .context("Cannot open icon extension directory")?;
        let package = Self::package(&root)?;
        let contribution = package
            .contributes
            .icon_themes
            .into_iter()
            .find(|entry| id.is_none_or(|id| id == entry.id))
            .context("File icon theme not found in the extension manifest")?;
        let path = confined_file(&root, &root, &contribution.path)?;
        let theme: ThemeFile = serde_json::from_slice(&std::fs::read(&path)?)
            .context("Cannot read icon-theme mappings")?;
        let mut icons = HashMap::new();
        for (id, definition) in theme.icon_definitions {
            if let Some(icon_path) = definition.icon_path {
                icons.insert(
                    id,
                    confined_file(&root, path.parent().unwrap(), &icon_path)?,
                );
            }
        }
        if icons.is_empty() {
            bail!("This theme has no image icons (font icon themes are not supported)");
        }
        let dark = theme.associations.normalized();
        let mut light = dark.clone();
        light.overlay(theme.light.normalized());
        Ok(Self {
            root,
            id: contribution.id.clone(),
            name: contribution
                .label
                .or(package.display_name)
                .unwrap_or(contribution.id),
            version: package.version.unwrap_or_default(),
            dark,
            light,
            icons,
        })
    }
    /// Maps were loaded once; lookup does no filesystem work. GPUI caches images.
    pub(crate) fn icon(&self, name: &str, kind: IconKind, light: bool) -> Option<&Path> {
        let associations = if light { &self.light } else { &self.dark };
        let name = name.to_lowercase();
        let asset = |id: &str| self.icons.get(id).map(PathBuf::as_path);
        if kind == IconKind::File {
            return associations
                .file_icon(&name)
                .and_then(asset)
                .or_else(|| associations.file.as_deref().and_then(asset));
        }
        let expanded = kind == IconKind::ExpandedFolder;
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
    let resolved = base
        .join(path)
        .canonicalize()
        .with_context(|| format!("Missing theme asset: {}", path.display()))?;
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

    fn fixture() -> tempfile::TempDir {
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
        theme
            .icon(name, kind, light)
            .unwrap()
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .into_owned()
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
pub enum SizedThemeSvg {}
impl gpui_kit::Asset for SizedThemeSvg {
    type Source = (PathBuf, i32);
    type Output =
        std::result::Result<std::sync::Arc<gpui_kit::RenderImage>, gpui_kit::ImageCacheError>;
    fn load(
        source: Self::Source,
        cx: &mut gpui_kit::App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            let bytes = std::fs::read(source.0)?;
            let svg = renderer.parse_svg(&svg_icon_paints(&bytes))?;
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
pub fn sized_icon(path: &Path, logical_size: f32) -> gpui_kit::ImageSource {
    let path = path.to_path_buf();
    gpui_kit::ImageSource::Custom(std::sync::Arc::new(move |window, cx| {
        let pixels = (logical_size * window.scale_factor())
            .ceil()
            .clamp(1., 512.) as i32;
        window.use_asset::<SizedThemeSvg>(&(path.clone(), pixels), cx)
    }))
}
