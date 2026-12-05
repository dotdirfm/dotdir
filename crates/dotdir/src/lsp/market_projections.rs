//! Version 1 of the .dir VSIX virtual document contribution.
use super::*;
use dotdir_core::projection::{Output, Provider, Span};
use std::collections::BTreeMap;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    version: u32,
    extension: String,
    script: Option<String>,
    builtin: Option<String>,
}

struct Script(Arc<str>, Arc<AtomicU64>);

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Generated {
    text: String,
    spans: Vec<[usize; 3]>,
}

// JS indexes UTF-16 code units. Resolve only requested boundaries in one
// traversal per string and reject indices inside surrogate pairs.
fn boundaries(text: &str, offsets: impl Iterator<Item = usize>) -> BTreeMap<usize, usize> {
    let mut wanted = offsets.collect::<std::collections::BTreeSet<_>>();
    let mut out = BTreeMap::new();
    let mut units = 0;
    for (byte, c) in text.char_indices() {
        if wanted.remove(&units) {
            out.insert(units, byte);
        }
        if wanted.is_empty() {
            break;
        }
        units += c.len_utf16();
    }
    if wanted.contains(&units) {
        out.insert(units, text.len());
    }
    out
}

impl Script {
    fn load(root: &Path, file: &str) -> Result<Self> {
        let root = root.canonicalize()?;
        let path = root.join(file).canonicalize()?;
        ensure!(
            path.starts_with(&root) && path.is_file() && path.metadata()?.len() <= 512 * 1024,
            "Invalid projection script path or size"
        );
        Ok(Self(
            std::fs::read_to_string(path)?.into(),
            Default::default(),
        ))
    }
    fn convert(&self, path: &Path, source: &str) -> Result<Output> {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let epoch = self.1.clone();
        let start = epoch.load(Ordering::Relaxed);
        let json = dotdir_extension_host::project_script(&self.0, name, source, move || {
            epoch.load(Ordering::Relaxed) != start
        })?;
        let Generated { text, spans } = serde_json::from_str(&json)?;
        ensure!(spans.len() <= 65536, "Too many projection spans");
        let offsets = |index: usize| {
            spans
                .iter()
                .flat_map(move |s| [s[index], s[index].saturating_add(s[2])])
        };
        let original = boundaries(source, offsets(0));
        let generated = boundaries(&text, offsets(1));
        let range = |map: &BTreeMap<usize, usize>,
                     start: usize,
                     len: usize|
         -> Result<std::ops::Range<usize>> {
            Ok(*map.get(&start).context("Invalid UTF-16 start")?
                ..*map
                    .get(&start.saturating_add(len))
                    .context("Invalid UTF-16 end")?)
        };
        let spans = spans
            .into_iter()
            .map(|[a, b, len]| {
                Ok(Span {
                    source: range(&original, a, len)?,
                    generated: range(&generated, b, len)?,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Output {
            id: "template".into(),
            language: "typescriptreact".into(),
            text,
            spans,
        })
    }
}
impl Provider for Script {
    fn bind(self: Arc<Self>, epoch: Arc<AtomicU64>) -> Option<Arc<dyn Provider>> {
        Some(Arc::new(Self(self.0.clone(), epoch)))
    }
    fn project(&self, path: &Path, text: &str) -> std::result::Result<Vec<Output>, String> {
        self.convert(path, text)
            .map(|output| vec![output])
            .map_err(|e| e.to_string())
    }
}

impl LanguageServers {
    pub(crate) fn load_projections(
        &mut self,
        catalog: &crate::configuration::Catalog,
        settings: &vscode::Settings,
    ) -> Vec<String> {
        self.projections.clear();
        // Existing Astro grammar installations can use native tooling too.
        if catalog.astro_grammar {
            self.projections = Self::builtin_projections();
        }
        let mut errors = vec![];
        for (id, (root, value)) in &catalog.projections {
            let register = || -> Result<Vec<(String, projection::Factory)>> {
                let rules: Vec<Rule> = serde_json::from_value(value.clone())?;
                ensure!(
                    !rules.is_empty() && rules.len() <= 32,
                    "Expected 1–32 projection rules"
                );
                let mut pending = Vec::new();
                let mut seen = HashSet::new();
                for rule in rules {
                    let ext = rule.extension;
                    ensure!(
                        rule.version == 1
                            && !ext.is_empty()
                            && ext.len() <= 32
                            && ext
                                .bytes()
                                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
                        "Invalid projection version or extension"
                    );
                    ensure!(seen.insert(ext.clone()), "Duplicate projection for {ext}");
                    let provider: projection::Factory = match (rule.builtin.as_deref(), rule.script)
                    {
                        (Some("astro"), None) if ext == "astro" => Arc::new(astro::Astro),
                        (None, Some(file)) if ext != "astro" => {
                            if !settings.enabled(id) {
                                continue;
                            }
                            ensure!(
                                !self.projections.contains_key(&ext)
                                    && crate::typescript::language(Path::new(&format!(
                                        "file.{ext}"
                                    )))
                                    .is_none(),
                                "Projection conflict for {ext}"
                            );
                            Arc::new(Script::load(root, &file)?)
                        }
                        _ => bail!("Unknown or conflicting projection provider"),
                    };
                    pending.push((ext, provider));
                }
                Ok(pending)
            };
            match register() {
                Ok(entries) => self.projections.extend(entries),
                Err(e) => errors.push(format!("{id}: {e:#}")),
            }
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dotdir_core::projection::Snapshot;

    #[test]
    fn script_requires_enablement_and_preserves_unicode() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("example/extension");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("package.json"),
            include_str!("../../../../examples/template-projection/package.json"),
        )
        .unwrap();
        std::fs::write(
            dir.join("project.js"),
            include_str!("../../../../examples/template-projection/project.js"),
        )
        .unwrap();
        let mut settings = vscode::Settings::default();
        let (_, catalog) = vscode::discover_with_catalog(temp.path(), &settings);
        let mut servers =
            LanguageServers::new(temp.path().into(), ExtensionLogs::default(), |_| {});
        let path = Path::new("demo.ddtemplate");
        assert!(servers.load_projections(&catalog, &settings).is_empty());
        assert!(!servers.projected(path));
        settings.enabled.push("example.template-projection".into());
        assert!(servers.load_projections(&catalog, &settings).is_empty());
        let snapshot = Snapshot::new(path.into(), "😀{{const x = '🦀'}}".into());
        let docs = snapshot
            .project(servers.projections["ddtemplate"].as_ref())
            .unwrap();
        assert_eq!(docs[0].text(), "export {};\nconst x = '🦀'");
        assert_eq!(docs[0].to_source(&snapshot, 11..16), Some(6..11));
        settings.enabled.clear();
        servers.load_projections(&catalog, &settings);
        assert!(!servers.projected(path));
    }

    #[test]
    fn rejects_escape_and_surrogate_splits() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("package");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(temp.path().join("outside.js"), "()=>{}").unwrap();
        assert!(Script::load(&dir, "../outside.js").is_err());
        let bad = Script(
            "()=>({text:'😀',spans:[[0,0,1]]})".into(),
            Default::default(),
        );
        assert!(bad.convert(Path::new("x"), "😀").is_err());
    }

    #[test]
    #[ignore = "requires the two VSIX packages built with scripts/package-projection.py"]
    fn install_projection_packages_without_node() {
        let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dist");
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("extensions");
        crate::native_package::provision(&directory, false).unwrap();
        for name in ["dotdirfm.astro-1.1.0", "example.template-projection-1.0.0"] {
            crate::open_vsx::install_from_vsix(&dist.join(format!("{name}.vsix")), &directory)
                .unwrap();
        }
        let settings = vscode::Settings {
            enabled: vec!["example.template-projection".into()],
            ..Default::default()
        };
        crate::native_package::set_disabled(&directory, true).unwrap();
        let (_, blocked) = vscode::discover_with_catalog(&directory, &settings);
        assert!(blocked.policy_blocks["dotdirfm.astro"].contains("Enable"));
        assert!(!blocked.projections.contains_key("dotdirfm.astro"));
        assert!(crate::native_package::disabled(&directory));
        crate::native_package::set_disabled(&directory, false).unwrap();
        let incompatible =
            serde_json::json!({"publisher":"dotdirfm","name":"typescript","version":"2.0.0"});
        assert!(
            vscode::validate_dependency_update(
                &directory,
                crate::native_package::ID,
                &directory,
                &incompatible,
                &settings
            )
            .is_err()
        );
        let (node, catalog) = vscode::discover_with_catalog(&directory, &settings);
        assert!(node.is_empty());
        let mut servers =
            LanguageServers::new(temp.path().into(), ExtensionLogs::default(), |_| {});
        assert!(servers.load_projections(&catalog, &settings).is_empty());
        assert!(servers.projected(Path::new("Page.astro")));
        assert!(servers.projected(Path::new("Example.ddtemplate")));
    }
}
