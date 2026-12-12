//! Offline recommendations use only package declarations. Opening a document
//! never sends its path or contents to a registry.
use super::Grammars;
use anyhow::Context;
use irosashi::{Registry, RegistryBuilder};
use std::{path::Path, sync::LazyLock};

struct Recommendations {
    native: serde_json::Value,
    text: Registry,
    text_id: String,
}

impl Recommendations {
    fn build() -> anyhow::Result<Self> {
        use dotdir_extension_api::manifest_bytes;
        let native = manifest_bytes(include_bytes!(
            "../../../extensions/marketplace/tree-sitter/extension.yaml"
        ))?;
        let text = manifest_bytes(include_bytes!(
            "../../../extensions/marketplace/textmate/extension.yaml"
        ))?;
        // Use the same filename and alias rules as the installed pack. Only
        // metadata is indexed here, with no patterns or native parser tables.
        let mut builder = RegistryBuilder::without_bundled_assets();
        for entry in text["contributes"]["grammars"]
            .as_array()
            .context("Missing grammars")?
        {
            builder = builder.grammar(
                entry["language"].as_str().context("Missing language")?,
                serde_json::to_vec(entry)?,
            )?;
        }
        Ok(Self {
            native,
            text: builder.build()?,
            text_id: text["id"].as_str().context("Missing ID")?.to_owned(),
        })
    }
    fn matching(&self, path: &Path, requested: Option<&str>) -> Option<&str> {
        let file = path.file_name()?.to_str()?;
        let hint = requested.or_else(|| crate::syntax::textmate_hint(path).map(|p| p.0));
        if matches!(hint, Some("text" | "plaintext")) {
            return None;
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if crate::open_vsx::target_platform().is_some()
            && self.native["contributes"]["languages"]
                .as_array()?
                .iter()
                .any(|lang| {
                    if let Some(id) = hint {
                        return lang["id"] == id
                            || lang["aliases"]
                                .as_array()
                                .is_some_and(|a| a.iter().any(|v| v == id));
                    }
                    lang["extensions"].as_array().is_some_and(|a| {
                        a.iter().filter_map(|v| v.as_str()).any(|s| {
                            s.strip_prefix('.')
                                .is_some_and(|s| s.eq_ignore_ascii_case(ext))
                        })
                    })
                })
        {
            return self.native["id"].as_str();
        }
        let id = match hint {
            Some("javascriptreact") => "jsx",
            Some("typescriptreact") => "tsx",
            Some("dockerfile") => "docker",
            Some("makefile") => "make",
            Some(id) => id,
            None => self
                .text
                .detect_by_filename(file)
                .or_else(|| self.text.resolve_language(&ext.to_lowercase()))?,
        };
        self.text
            .resolve_language(id)
            .map(|_| self.text_id.as_str())
    }
}

impl Grammars {
    pub(crate) fn recommendation(
        &self,
        path: &Path,
        requested: Option<&str>,
    ) -> Option<&'static str> {
        static INDEX: LazyLock<Option<Recommendations>> =
            LazyLock::new(|| Recommendations::build().ok());
        if self.highlighted(path, requested) {
            return None;
        }
        let package = INDEX.as_ref()?.matching(path, requested)?;
        (!self.installed.contains(package)).then_some(package)
    }
    pub(crate) fn highlighted(&self, path: &Path, requested: Option<&str>) -> bool {
        let id = self.parser_name(path, requested);
        let registry = gpui_kit::component::highlighter::LanguageRegistry::singleton();
        if registry.language(id).is_some_and(|c| c.has_grammar()) {
            return true;
        }
        let language = match requested {
            Some(id) => Some(id),
            None => self.lookup(path).map(|p| p.0),
        };
        language.is_some_and(|id| self.has_language(id))
    }
}

#[test]
fn offline_suggestions_respect_overrides_and_unknown_files() {
    let g = Grammars::default();
    for file in [
        "main.XML",
        "icon.svg",
        "Dockerfile",
        "Makefile",
        "page.tsx",
        "app.ini",
        ".gitignore",
        "query.sql",
    ] {
        assert_eq!(
            g.recommendation(Path::new(file), None),
            Some("dotdirfm.textmate"),
            "{file}"
        );
    }
    assert_eq!(g.recommendation(Path::new("x.unknown"), None), None);
    assert_eq!(
        g.recommendation(Path::new("x.xml"), Some("plaintext")),
        None
    );
    assert_eq!(
        g.recommendation(Path::new("x.unknown"), Some("xml")),
        Some("dotdirfm.textmate")
    );
    if crate::open_vsx::target_platform().is_some() {
        assert_eq!(
            g.recommendation(Path::new("x.rs"), None),
            Some("dotdirfm.tree-sitter")
        );
    }
}
