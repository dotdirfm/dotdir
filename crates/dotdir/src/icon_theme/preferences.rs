//! Optional, package-declared icon settings. No filesystem reads in row lookup.
use super::*;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Customization {
    pub prefix: String,
    pack: String,
    variants: HashMap<String, Associations>,
}

#[derive(Clone, Copy, PartialEq, Hash, Eq, Debug)]
pub(super) struct Paint {
    alpha: u8,
    saturation: u8,
    contrast: u8,
    tint: Option<u32>,
}

impl Default for Paint {
    fn default() -> Self {
        Self {
            alpha: 100,
            saturation: 100,
            contrast: 100,
            tint: None,
        }
    }
}

fn color(v: &Value) -> Option<u32> {
    let s = v.as_str()?.strip_prefix('#')?;
    (s.len() == 6)
        .then(|| u32::from_str_radix(s, 16).ok())
        .flatten()
}

#[derive(Default, Debug)]
struct Alias {
    base: String,
    dark: Option<u32>,
    light: Option<u32>,
    overlay: Option<String>,
}
#[derive(Default)]
struct Options {
    paint: Paint,
    colors: [Option<u32>; 3],
    aliases: HashMap<String, Alias>,
    custom: Associations,
    patterns: Vec<(globset::GlobMatcher, String)>,
    pack: String,
    folders: String,
    hide_arrows: bool,
}

impl Options {
    fn read(
        theme: &Customization,
        settings: &crate::extension_adapter::Settings,
        workspace: Option<&Path>,
    ) -> Self {
        let layer = workspace.and_then(|r| settings.workspace_layer(r));
        let get = |key: &str| {
            let key = format!("{}.{}", theme.prefix, key);
            layer
                .as_ref()
                .and_then(|l| l.get(&key))
                .or_else(|| settings.configuration.get(&key))
                .unwrap_or(&Value::Null)
        };
        let percent = |k, max| (get(k).as_f64().unwrap_or(1.).clamp(0., max) * 100.).round() as u8;
        let mut result = Self {
            paint: Paint {
                alpha: percent("opacity", 1.),
                saturation: if get("grayscale") == true {
                    0
                } else {
                    percent("saturation", 1.)
                },
                contrast: percent("contrast", 2.),
                tint: None,
            },
            colors: ["files", "folders", "rootFolders"]
                .map(|group| color(get(&format!("{group}.color")))),
            pack: get("activeIconPack")
                .as_str()
                .filter(|s| theme.variants.contains_key(*s))
                .unwrap_or(&theme.pack)
                .into(),
            hide_arrows: get("hidesExplorerArrows") == true,
            folders: get("folders.theme").as_str().unwrap_or("specific").into(),
            ..Self::default()
        };
        let mut matches = BTreeMap::new();
        for group in ["files", "languages", "folders"] {
            for item in get(&format!("{group}.customClones"))
                .as_array()
                .into_iter()
                .flatten()
                .take(256)
            {
                let (Some(id), Some(base)) = (item["name"].as_str(), item["base"].as_str()) else {
                    continue;
                };
                if item["activeForPacks"].as_array().is_some_and(|packs| {
                    !packs.is_empty() && !packs.iter().any(|p| p == &result.pack)
                }) {
                    continue;
                }
                result.aliases.insert(
                    id.into(),
                    Alias {
                        base: base.into(),
                        dark: color(&item["color"]),
                        light: color(&item["lightColor"]),
                        overlay: item["overlay"].as_str().map(String::from),
                    },
                );
                for (field, map) in [
                    ("fileNames", &mut result.custom.file_names),
                    ("fileExtensions", &mut result.custom.file_extensions),
                    ("folderNames", &mut result.custom.folder_names),
                    ("rootFolderNames", &mut result.custom.root_folder_names),
                    ("ids", &mut result.custom.language_ids),
                ] {
                    for key in item[field]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .take(256)
                    {
                        map.insert(key.to_lowercase(), id.into());
                    }
                }
            }
        }
        for (group, map) in [
            ("files", &mut result.custom.file_names),
            ("languages", &mut result.custom.language_ids),
            ("folders", &mut result.custom.folder_names),
            ("rootFolders", &mut result.custom.root_folder_names),
        ] {
            for (pattern, value) in get(&format!("{group}.associations"))
                .as_object()
                .into_iter()
                .flatten()
                .take(1024)
            {
                let Some(id) = value.as_str() else { continue };
                if pattern.len() > 512 || id.len() > 512 {
                    continue;
                }
                let name = pattern.to_lowercase();
                if group == "files" && name.contains(['*', '?']) {
                    matches.insert(name, id.to_string());
                } else {
                    map.insert(name, id.into());
                }
            }
        }
        result.patterns = matches
            .into_iter()
            .filter_map(|(name, id)| Some((globset::Glob::new(&name).ok()?.compile_matcher(), id)))
            .collect();
        result
            .patterns
            .sort_by_key(|(p, _)| std::cmp::Reverse(p.glob().glob().len()));
        if get("enableLogging") == true && get("logLevel") != "error" {
            eprintln!(
                "Loaded icon settings for {} ({})",
                theme.prefix, result.pack
            );
        }
        result
    }
}

#[derive(Default)]
pub(crate) struct Cache {
    theme: std::sync::Weak<IconTheme>,
    global: Option<Options>,
    projects: HashMap<PathBuf, Options>,
}
impl Cache {
    pub fn invalidate(&mut self) {
        *self = Self::default()
    }
    fn options(
        &mut self,
        theme: &Arc<IconTheme>,
        settings: &crate::extension_adapter::Settings,
        root: Option<&Path>,
    ) -> &Options {
        let c = &theme.customization;
        if self.theme.as_ptr() != Arc::as_ptr(theme) {
            self.invalidate();
            self.theme = Arc::downgrade(theme);
        }
        if let Some(root) = root {
            if !self.projects.contains_key(root) {
                if self.projects.len() >= 64 {
                    self.projects.clear()
                }
                self.projects
                    .insert(root.to_owned(), Options::read(c, settings, Some(root)));
            }
            &self.projects[root]
        } else {
            self.global
                .get_or_insert_with(|| Options::read(c, settings, None))
        }
    }
    pub fn folder_visibility(
        &mut self,
        theme: &Arc<IconTheme>,
        settings: &crate::extension_adapter::Settings,
        root: Option<&Path>,
    ) -> (bool, bool) {
        if theme.customization.prefix.is_empty() {
            return (true, true);
        }
        let options = self.options(theme, settings, root);
        (options.folders != "none", !options.hide_arrows)
    }
    pub fn image(
        &mut self,
        theme: &Arc<IconTheme>,
        settings: &crate::extension_adapter::Settings,
        root: Option<&Path>,
        name: &str,
        kind: IconKind,
        light: bool,
        hc: bool,
        size: f32,
        fg: gpui_kit::Hsla,
    ) -> Option<gpui_kit::ImageSource> {
        let c = &theme.customization;
        if c.prefix.is_empty() {
            return theme.image(name, kind, light, hc, size, fg);
        }
        let options = self.options(theme, settings, root);
        let (icon, paint, overlay) = theme.styled(name, kind, light, hc, options)?;
        Some(icon.painted(size, fg, theme.revision, paint, overlay))
    }
}
impl IconTheme {
    fn styled(
        &self,
        name: &str,
        kind: IconKind,
        light: bool,
        hc: bool,
        o: &Options,
    ) -> Option<(&ThemeIcon, Paint, Option<PathBuf>)> {
        use IconKind::*;
        let key = name.to_lowercase();
        let root = matches!(kind, RootFolder | ExpandedRootFolder);
        let expanded = matches!(kind, ExpandedFolder | ExpandedRootFolder);
        let mut paint = o.paint;
        let custom = if kind == File {
            o.custom
                .file_names
                .get(&key)
                .or_else(|| {
                    o.patterns
                        .iter()
                        .find(|(p, _)| p.is_match(&key))
                        .map(|(_, id)| id)
                })
                .map(String::as_str)
                .or_else(|| o.custom.file_icon(&key))
        } else {
            if o.folders == "none" {
                return None;
            }
            (if root {
                &o.custom.root_folder_names
            } else {
                &o.custom.folder_names
            })
            .get(&key)
            .map(String::as_str)
        };
        let lookup = |id: &str| {
            // Path aliases can only select assets already validated at package load.
            if id.contains('/') {
                let relative = Path::new(id.strip_prefix("./").unwrap_or(id));
                if !relative
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
                {
                    return None;
                }
                return self.icons.values().find(|v|matches!(v,ThemeIcon::Image(p) if p.strip_prefix(&self.root).ok()==Some(relative)));
            }
            let folder;
            let id = if kind != File && !id.starts_with("folder") {
                folder = format!("folder-{id}");
                &folder
            } else {
                id
            };
            let open;
            let id = if expanded && self.icons.contains_key(&format!("{id}-open")) {
                open = format!("{id}-open");
                &open
            } else {
                id
            };
            light
                .then(|| self.icons.get(&format!("{id}_light")))
                .flatten()
                .or_else(|| self.icons.get(id))
        };
        if let Some(id) = custom {
            let alias = o.aliases.get(id);
            if let Some(icon) = lookup(alias.map_or(id, |a| &a.base)) {
                paint.tint = alias.and_then(|a| if light { a.light.or(a.dark) } else { a.dark });
                let overlay = alias
                    .and_then(|a| a.overlay.as_ref())
                    .and_then(|key| self.icons.get(key))
                    .and_then(|icon| match icon {
                        ThemeIcon::Image(p) => Some(p.clone()),
                        _ => None,
                    });
                return Some((icon, paint, overlay));
            }
        }
        let name = if kind != File && o.folders == "classic" {
            ""
        } else {
            &key
        };
        let variant = self.customization.variants.get(&o.pack);
        let replacement = variant.and_then(|a| match kind {
            File => self
                .associations(light, hc)
                .layered_file_icon(name, Some(a)),
            Folder => a.folder_names.get(name).map(String::as_str),
            ExpandedFolder => a.folder_names_expanded.get(name).map(String::as_str),
            _ => None,
        });
        let icon = if let Some(id) = replacement {
            if id.is_empty() {
                self.icon("", kind, light, hc)?
            } else {
                lookup(id).or_else(|| self.icon("", kind, light, hc))?
            }
        } else {
            self.icon(name, kind, light, hc)?
        };
        if let Some(fallback) = self.icon("", kind, light, hc)
            && std::ptr::eq(icon, fallback)
        {
            paint.tint = o.colors[if root {
                2
            } else if kind == File {
                0
            } else {
                1
            }];
        }
        Some((icon, paint, None))
    }
}
impl Paint {
    pub fn apply(self, bytes: Vec<u8>, overlay: Option<&Path>) -> Vec<u8> {
        if self == Self::default() && overlay.is_none() {
            return bytes;
        }
        let Ok(svg) = std::str::from_utf8(&bytes) else {
            return bytes;
        };
        let Ok(doc) = roxmltree::Document::parse(svg) else {
            return bytes;
        };
        let mut out = String::new();
        let mut cursor = 0;
        for attr in doc.descendants().flat_map(|node| node.attributes()) {
            if !matches!(attr.name(), "fill" | "stroke" | "stop-color" | "color") {
                continue;
            }
            let Ok(col) = color::parse_color(attr.value()) else {
                continue;
            };
            let [r, g, b, a] = col.to_alpha_color::<color::Srgb>().to_rgba8().to_u8_array();
            let [r, g, b] = self
                .tint
                .map(|rgb| [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8])
                .unwrap_or([r, g, b]);
            let gray = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
            let [r, g, b] = [r, g, b].map(|v| {
                (((gray + (v as f32 - gray) * self.saturation as f32 / 100.) - 127.5)
                    * self.contrast as f32
                    / 100.
                    + 127.5)
                    .round()
                    .clamp(0., 255.) as u8
            });
            let range = attr.range_value();
            out.push_str(&svg[cursor..range.start]);
            write!(out, "#{r:02x}{g:02x}{b:02x}{a:02x}").unwrap();
            cursor = range.end;
        }
        out.push_str(&svg[cursor..]);
        if let Some(path) = overlay
            && let Ok(layer) = std::fs::read_to_string(path)
            && let Ok(tree) = roxmltree::Document::parse(&layer)
            && let Some(i) = out.rfind("</svg>")
        {
            let svg = &layer[tree.root_element().range()];
            if svg.starts_with("<svg ") {
                out.insert_str(
                    i,
                    &format!("<svg x='50%' y='50%' width='50%' height='50%'>{svg}</svg>"),
                );
            }
        }
        if self.alpha < 100
            && let Some(i) = out.find("<svg")
            && let Some(start) = out[i..].find('>')
            && let Some(end) = out.rfind("</svg>")
        {
            out.insert_str(end, "</g>");
            out.insert_str(
                i + start + 1,
                &format!("<g opacity='{}'>", self.alpha as f32 / 100.),
            );
        }
        out.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn styles_are_scoped_cached_and_invalidated() {
        let dir = super::super::tests::fixture();
        let mut theme = IconTheme::load(dir.path(), None).unwrap();
        theme.customization=serde_json::from_value(json!({"prefix":"demo","pack":"normal","variants":{"test":{"fileExtensions":{"rs":"test"}}}})).unwrap();
        let theme = Arc::new(theme);
        let mut settings = crate::extension_adapter::Settings::default();
        settings.configuration.insert("demo.files.associations".into(),json!({"*.rs":"typescript","*.demo.rs":"rust","known.rs":"named","bad.txt":"../outside.svg"}));
        settings.configuration.insert("demo.folders.customClones".into(),json!([{"name":"mine","base":"folder","folderNames":["Example"],"color":"#000011","lightColor":"#222233","overlay":"test"}]));
        let a = Path::new("/a");
        let b = Path::new("/b");
        settings.project_layers.insert(a.into(),serde_json::from_value(json!({"demo.files.associations":{},"demo.activeIconPack":"test","demo.opacity":0.4,"demo.hidesExplorerArrows":true})).unwrap());
        let mut cache = Cache::default();
        let opts = cache.options(&theme, &settings, Some(a));
        let (icon, paint, _) = theme
            .styled("main.rs", IconKind::File, false, false, opts)
            .unwrap();
        assert_eq!(paint.alpha, 40);
        assert!(std::ptr::eq(icon, &theme.icons["test"]));
        assert_eq!(
            cache.folder_visibility(&theme, &settings, Some(a)),
            (true, false)
        );
        let opts = cache.options(&theme, &settings, Some(b));
        for (name, id) in [
            ("Main.RS", "typescript"),
            ("one.demo.rs", "rust"),
            ("KNOWN.rs", "named"),
            ("bad.txt", "file"),
        ] {
            let (icon, paint, _) = theme
                .styled(name, IconKind::File, true, true, opts)
                .unwrap();
            assert!(std::ptr::eq(icon, &theme.icons[id]));
            assert_eq!(paint.alpha, 100);
        }
        let (icon, paint, overlay) = theme
            .styled("example", IconKind::ExpandedFolder, true, false, opts)
            .unwrap();
        assert_eq!(paint.tint, Some(0x222233));
        assert!(overlay.unwrap().ends_with("test.svg"));
        assert!(std::ptr::eq(icon, &theme.icons["folder-open"]));
        settings.project_layers.clear();
        cache.invalidate();
        assert_eq!(
            cache.folder_visibility(&theme, &settings, Some(a)),
            (true, true)
        );
    }

    #[test]
    fn removing_compound_suffix_preserves_shorter_and_more_specific_associations() {
        let dir = super::super::tests::fixture();
        let mut theme = IconTheme::load(dir.path(), None).unwrap();
        theme.customization = serde_json::from_value(json!({
            "prefix":"demo", "variants":{"minimal":{"fileExtensions":{"test.rs":""}}}
        }))
        .unwrap();
        let opts = Options {
            pack: "minimal".into(),
            ..Default::default()
        };
        for (name, light, id) in [
            ("demo.test.rs", false, "rust"),
            ("demo.test.rs", true, "light"),
            ("special.test.rs", true, "named"),
        ] {
            let (icon, _, _) = theme
                .styled(name, IconKind::File, light, false, &opts)
                .unwrap();
            assert!(std::ptr::eq(icon, &theme.icons[id]));
        }
    }

    #[test]
    fn paints_preserve_alpha_and_ignore_invalid_colors() {
        let svg = br##"<svg><path fill="#ff000080" stroke="none"/></svg>"##;
        let paint = Paint {
            alpha: 35,
            saturation: 0,
            contrast: 100,
            tint: None,
        };
        let result = String::from_utf8(paint.apply(svg.to_vec(), None)).unwrap();
        assert!(result.contains("#36363680"));
        assert!(result.contains("opacity='0.35'"));
        assert!(result.contains("stroke=\"none\""));
        assert!(roxmltree::Document::parse(&result).is_ok());
        assert_eq!(color(&json!("#f00\" onload='x'")), None);
    }
}
