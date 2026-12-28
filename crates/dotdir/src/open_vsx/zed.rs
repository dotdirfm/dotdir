//! Reviewed, passive imports. There is deliberately no Zed service client.
//! The catalog, never the listing or a manifest, supplies every URL and digest.
use super::*;
use serde_json::{Value, json};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};
pub(crate) mod import;
mod language;
mod themes;

pub(super) fn allowed() -> Result<()> {
    ensure!(
        !managed_sources(),
        "Upstream catalogs disabled by organization policy"
    );
    crate::policy::current().policy.distribution.extensions()
}

#[derive(Clone, Copy)]
enum Kind {
    Themes,
    Icons,
    RustSnippets,
    Language,
}

pub(super) struct Item {
    id: &'static str,
    upstream_name: &'static str,
    pub(super) version: &'static str,
    repo: &'static str,
    revision: &'static str,
    digest: &'static str,
    kind: Kind,
}
static CATALOG: &[Item] = &[
    Item {
        id: "catppuccin",
        upstream_name: "Catppuccin",
        version: "0.2.27",
        repo: "catppuccin/zed",
        revision: "4314cb05c74d141b7962290a41d6087e8c0ad02f",
        digest: "9566c3295fbc56d3ae04cf4c474afcddc044773a1b2ecddbedf44fb9cd3712d1",
        kind: Kind::Themes,
    },
    Item {
        id: "catppuccin-icons",
        upstream_name: "Catppuccin Icons",
        version: "1.24.0",
        repo: "catppuccin/zed-icons",
        revision: "f695ec0d81d53d6776471c3d3cad702cf11670e3",
        digest: "d5dc6e7a144525d75e0834a8ee1e0b4e2cfc7f93d17f522d3991d5ad9882c2d8",
        kind: Kind::Icons,
    },
    Item {
        id: "rust-snippets",
        upstream_name: "Rust Snippets",
        version: "0.1.0",
        repo: "bobbymannino/rust-snippets-for-zed",
        revision: "e41a43f39f507930c10236237b349a22ac51afa0",
        digest: "aed0d8cf8ab0771c50a3fdbf6d18b5aeb958381b36f69f56790599e7e8d612e2",
        kind: Kind::RustSnippets,
    },
    Item {
        id: "make",
        upstream_name: "Make",
        version: "1.1.2",
        repo: "caius/zed-make",
        revision: "f7c5052790c20b4ec2aad87f28fc85860d151443",
        digest: "87fbe5a7fcdcd6a1a509310885ae143cd7d60c57a576d99f8abf08f2182fad87",
        kind: Kind::Language,
    },
    Item {
        id: "just",
        upstream_name: "Justfile",
        version: "0.2.0",
        repo: "jackTabsCode/zed-just",
        revision: "e14f689c9b7fe06bc3c25cda07b590f28482d5f1",
        digest: "7c0b44e13944054ac3640707008599b600c75272a34b993f181d4b849337cb39",
        kind: Kind::Language,
    },
    Item {
        id: "nginx",
        upstream_name: "Nginx",
        version: "0.0.3",
        repo: "d1y/nginx-zed",
        revision: "f9f48469d5234768482e8282562b2f5fcbce2ef5",
        digest: "a37af098beab9ae80dc7d046740b68edecd42376e08661520d8a6d0bf6656127",
        kind: Kind::Language,
    },
];

pub(super) fn lookup(id: &str) -> Option<&'static Item> {
    let (ns, name) = id.split_once('.')?;
    CATALOG
        .iter()
        .find(|p| ns.eq_ignore_ascii_case("zed-catalog") && name.eq_ignore_ascii_case(p.id))
}
pub(super) fn search(query: &str, offset: usize) -> Result<SearchPage> {
    allowed()?;
    Ok(provider::filter_page(
        CATALOG.iter().map(Item::entry).collect(),
        query,
        offset,
    ))
}

impl Item {
    pub(super) fn repository(&self) -> String {
        format!("https://github.com/{}/tree/{}", self.repo, self.revision)
    }
    fn archive(&self) -> String {
        format!(
            "https://codeload.github.com/{}/zip/{}",
            self.repo, self.revision
        )
    }
    fn summary(&self) -> String {
        match self.kind {
            Kind::Themes => crate::tr!("marketplace-zed-colors"),
            Kind::Icons => crate::tr!("marketplace-zed-icons"),
            Kind::Language => match self.id {
                "just" => crate::tr!("marketplace-zed-just"),
                "nginx" => crate::tr!("marketplace-zed-nginx"),
                _ => crate::tr!("marketplace-zed-make"),
            },
            Kind::RustSnippets => crate::tr!("marketplace-zed-snippets"),
        }
    }
    pub(super) fn entry(&self) -> Entry {
        Entry {
            namespace: "zed-catalog".into(),
            name: self.id.into(),
            version: self.version.into(),
            display_name: Some(self.upstream_name.into()),
            description: Some(self.summary()),
            download_count: None,
            average_rating: None,
            pre_release: false,
            target_platform: None,
            repository: Some(self.repository()),
            files: Files {
                download: Some(self.archive()),
                ..Default::default()
            },
        }
    }
    pub(super) fn preview(&self) -> Value {
        let c = match self.kind {
            Kind::Language => {
                json!({"languages":[{"id":self.id}],"wasmGrammars":[{"language":self.id}]})
            }
            Kind::Themes => json!({"themes":[{"label":self.upstream_name}]}),
            Kind::Icons => json!({"iconThemes":[{"label":self.upstream_name}]}),
            Kind::RustSnippets => {
                json!({"editorSnippets":[{"language":"rust","label":self.upstream_name}]})
            }
        };
        json!({"contributes":c})
    }
    pub(super) fn detail(&self) -> Result<Detail> {
        let release = self.entry();
        let body = format!(
            "## {}\n\n{}\n\n{}\n\n[{} @ {}]({}) · {}",
            self.upstream_name,
            self.summary(),
            crate::tr!("marketplace-zed-notice"),
            self.repo,
            &self.revision[..10],
            self.repository(),
            match self.id {
                "nginx" => "Apache-2.0 · tree-sitter-nginx GPL-3.0-or-later",
                "just" => "MIT · tree-sitter-just Apache-2.0",
                _ => "MIT",
            }
        );
        let readme = Readme::new(
            body,
            Url::parse(&self.repository())?,
            release.repository.as_deref(),
        );
        Ok(Detail {
            release,
            readme: Some(Arc::new(readme)),
        })
    }
    pub(super) fn download(&self, file: &mut File) -> Result<()> {
        let mut bytes = Vec::new();
        crate::downloads::download(allowed, &self.archive(), 12 * 1024 * 1024, &mut bytes)?;
        self.convert(&bytes, file)
    }
    fn convert(&self, bytes: &[u8], file: &mut File) -> Result<()> {
        ensure!(
            format!("{:x}", Sha256::digest(bytes)) == self.digest,
            "Unexpected source SHA-256"
        );
        let mut source = Source::new(bytes)?;
        let manifest: toml::Value =
            toml::from_str(std::str::from_utf8(&source.read("extension.toml")?)?)?;
        ensure!(
            manifest.get("id").and_then(|v| v.as_str()) == Some(self.id)
                && manifest.get("name").and_then(|v| v.as_str()) == Some(self.upstream_name)
                && manifest.get("version").and_then(|v| v.as_str()) == Some(self.version)
                && manifest.get("schema_version").and_then(|v| v.as_integer()) == Some(1),
            "Unexpected Zed extension identity"
        );
        let mut out = Package(ZipWriter::new(file));
        out.0
            .start_file(VSIX_MANIFEST, SimpleFileOptions::default())?;
        write!(
            out.0,
            r#"<PackageManifest><Metadata><Identity Publisher="zed-catalog" Id="{}" Version="{}"/></Metadata></PackageManifest>"#,
            self.id, self.version
        )?;
        out.put("LICENSE", &source.read("LICENSE")?)?;
        out.put("SOURCE", self.repository().as_bytes())?;
        let contributions = match self.kind {
            Kind::Language => language::import(self.id, &mut source, &mut out, &manifest)?,
            Kind::Themes => themes::colors(&mut source, &mut out)?,
            Kind::Icons => {
                out.put("icons.LICENSE", include_bytes!("zed/icons.LICENSE"))?;
                themes::icons(&mut source, &mut out)?
            }
            Kind::RustSnippets => {
                let snippets: Value = serde_json::from_slice(&source.read("snippets/rust.json")?)?;
                let entries = crate::editor_snippets::convert(&snippets, "rust")?;
                json!({"editorSnippets":entries})
            }
        };
        let manifest = json!({"format":1,"api_version":1,"id":self.entry().id(),"name":self.upstream_name,"version":self.version,"description":manifest.get("description").and_then(|v|v.as_str()),"runtime":"declarative","contributes":contributions});
        out.put("extension.yaml", &serde_json::to_vec(&manifest)?)?;
        out.0.finish()?.rewind()?;
        Ok(())
    }
}

struct Source<'a> {
    archive: ZipArchive<Cursor<&'a [u8]>>,
    prefix: String,
    remaining: u64,
}
impl<'a> Source<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self> {
        let mut archive = ZipArchive::new(Cursor::new(bytes))?;
        ensure!(archive.len() <= 10000, "Too many source files");
        let prefix = archive
            .by_index(0)?
            .name()?
            .split('/')
            .next()
            .context("Missing repository root")?
            .to_owned();
        Ok(Self {
            archive,
            prefix,
            remaining: 48 * 1024 * 1024,
        })
    }
    fn read(&mut self, path: &str) -> Result<Vec<u8>> {
        ensure!(import::safe_path(path), "Invalid source path");
        let f = self
            .archive
            .by_name(&format!("{}/{path}", self.prefix))
            .with_context(|| format!("Missing {path}"))?;
        ensure!(
            matches!(f.unix_mode().unwrap_or_default() & 0o170000, 0 | 0o100000),
            "Unsupported source file type"
        );
        let data = read_bytes(f, self.remaining.min(4 * 1024 * 1024))?;
        self.remaining -= data.len() as u64;
        Ok(data)
    }
}
struct Package<'a>(ZipWriter<&'a mut File>);
impl Package<'_> {
    fn put(&mut self, path: &str, bytes: &[u8]) -> Result<()> {
        ensure!(path.split('/').all(valid_file_name), "Invalid output path");
        self.0
            .start_file(format!("extension/{path}"), SimpleFileOptions::default())?;
        self.0.write_all(bytes)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_is_offline_and_unknown_releases_never_fall_back_to_a_registry() -> Result<()> {
        let page = search("catppuccin", 0)?;
        assert_eq!(page.total_size, 2);
        for item in CATALOG {
            let entry = item.entry();
            assert!(entry.installable());
            assert!(entry.features(None, None).is_ok());
            assert!(details(&entry)?.readme.is_some());
            let releases = crate::updates::versions(&entry.id(), None)?;
            assert_eq!(releases.len(), 1);
            assert_eq!(releases[0].version, item.version);
            let mut file = tempfile::tempfile()?;
            assert!(item.convert(b"altered", &mut file).is_err());
            assert_eq!(file.metadata()?.len(), 0);
        }
        assert!(release("zed-catalog", "unreviewed")?.is_none());
        Ok(())
    }

    #[test]
    #[ignore = "fetches reviewed GitHub sources into a temporary extension directory"]
    fn install_reviewed_sources() -> Result<()> {
        use crate::vscode_theme::{ImportedTheme, ThemeSource};
        let tmp = tempfile::tempdir()?;
        for item in CATALOG {
            let entry = item.entry();
            let (result, enable) =
                install_with_runtime(tmp.path(), InstallRequest::Marketplace(entry.clone()), None);
            let package = result.with_context(|| entry.id())?;
            if package.requires_enablement {
                assert!(enable.contains(&entry.id()));
            }
            let root = &package.root;
            assert!(root.join("LICENSE").is_file());
            assert!(root.join("extension.yaml").is_file());
            assert!(!root.join("extension.wasm").exists());
            assert!(crate::updates::managed(root, &entry));
            assert!(installed(tmp.path()).contains_key(&entry.id()));
            match item.kind {
                Kind::Language => language::verify(item.id, tmp.path(), &package)?,
                Kind::Themes => {
                    let themes = ThemeSource::discover(root, None)?;
                    assert_eq!(themes.len(), 8);
                    for theme in themes {
                        ImportedTheme::load(theme)?;
                    }
                }
                Kind::Icons => {
                    assert!(root.join("icons.LICENSE").is_file());
                    for i in 0..8 {
                        crate::icon_theme::IconTheme::load(root, Some(&format!("zed-icons-{i}")))?;
                    }
                }
                Kind::RustSnippets => {
                    let mut settings = crate::extension_adapter::Settings::default();
                    let packages =
                        crate::extension_inventory::Snapshot::scan(tmp.path(), &settings).packages;
                    assert!(crate::editor_snippets::collect(&packages, &settings).is_empty());
                    settings.enabled.push(entry.id());
                    let snippets = crate::editor_snippets::collect(&packages, &settings);
                    assert_eq!(snippets.len(), 39);
                    assert!(
                        snippets
                            .values()
                            .any(|s| s.language == "rust" && s.prefix == "let-vec")
                    );
                }
            }
        }
        Ok(())
    }
}
