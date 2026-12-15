//! Portable localization bundle discovery.

use crate::{Bundle, ExtensionLocalization};
use serde_json::{Map, Value};
use std::{collections::BTreeMap, fs, path::Path};

type Messages = BTreeMap<String, String>;

pub struct Locale(String);

impl Locale {
    pub fn detect(preferred: Option<&str>) -> Self {
        Self(
            preferred
                .and_then(normalize)
                .or_else(|| sys_locale::get_locale().as_deref().and_then(normalize))
                .unwrap_or_else(|| "en".into()),
        )
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn candidates(&self) -> impl Iterator<Item = &str> {
        std::iter::successors(Some(self.0.as_str()), |locale| {
            locale.rsplit_once('-').map(|(parent, _)| parent)
        })
    }

    pub fn manifest(&self, root: &Path) -> ManifestMessages {
        // Bundle paths are canonicalized before checking containment. Normalize
        // the package root too (e.g. macOS /var -> /private/var).
        let canonical = root.canonicalize().ok();
        let root = canonical.as_deref().unwrap_or(root);
        let original = read_bundle(root, &root.join("package.nls.json"))
            .map(|bundle| bundle.messages)
            .unwrap_or_default();
        let mut translated = Messages::new();
        for candidate in self.candidates().collect::<Vec<_>>().into_iter().rev() {
            if let Some(bundle) =
                read_bundle(root, &root.join(format!("package.nls.{candidate}.json")))
            {
                translated.extend(bundle.messages);
            }
        }
        ManifestMessages {
            original,
            translated,
        }
    }

    pub fn extension(
        &self,
        root: &Path,
        l10n: Option<&Path>,
        package_json: Value,
    ) -> ExtensionLocalization {
        let bundle = l10n.and_then(|directory| {
            let directory = root.join(directory);
            self.candidates().find_map(|candidate| {
                read_bundle(
                    root,
                    &directory.join(format!("bundle.l10n.{candidate}.json")),
                )
            })
        });
        ExtensionLocalization {
            locale: self.0.clone(),
            package_json,
            bundle,
        }
    }
}

fn normalize(locale: &str) -> Option<String> {
    let locale = locale
        .trim()
        .split(['.', '@'])
        .next()?
        .replace('_', "-")
        .to_ascii_lowercase();
    let mut parts = locale.split('-');
    let language = parts.next()?;
    ((2..=8).contains(&language.len())
        && language.bytes().all(|b| b.is_ascii_alphabetic())
        && language != "posix"
        && parts.all(|part| {
            (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
        }))
    .then_some(locale)
}

pub struct ManifestMessages {
    original: Messages,
    translated: Messages,
}

impl ManifestMessages {
    pub fn original<'a>(&'a self, text: &'a str) -> &'a str {
        message_key(text)
            .and_then(|key| self.original.get(key))
            .map_or(text, String::as_str)
    }

    pub fn translate<'a>(&'a self, text: &'a str) -> &'a str {
        message_key(text)
            .and_then(|key| self.translated.get(key))
            .map_or_else(|| self.original(text), String::as_str)
    }

    pub fn localize(&self, value: &mut Value) {
        match value {
            Value::String(text) => {
                let translated = self.translate(text);
                if translated != text {
                    *text = translated.into();
                }
            }
            Value::Array(values) => values.iter_mut().for_each(|value| self.localize(value)),
            Value::Object(fields) => fields.values_mut().for_each(|value| self.localize(value)),
            _ => {}
        }
    }
}

fn message_key(text: &str) -> Option<&str> {
    let key = text.strip_prefix('%')?.strip_suffix('%')?;
    (!key.is_empty() && !key.contains('%')).then_some(key)
}

fn read_bundle(root: &Path, path: &Path) -> Option<Bundle> {
    let root = root.canonicalize().ok()?;
    let path = path.canonicalize().ok()?;
    if !path.starts_with(root) || !path.is_file() {
        return None;
    }
    let contents = fs::read_to_string(&path).ok()?;
    let fields: Map<String, Value> =
        serde_json::from_str(contents.trim_start_matches('\u{feff}')).ok()?;
    let messages = fields
        .into_iter()
        .filter_map(|(key, value)| {
            let message = value.as_str().or_else(|| value.get("message")?.as_str())?;
            (!message.is_empty()).then(|| (key, message.into()))
        })
        .collect();
    Some(Bundle { path, messages })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extension(root: &Path, files: &[(&str, &str)]) {
        for (name, contents) in files {
            let path = root.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(path, contents).unwrap();
        }
    }

    #[test]
    fn normalizes_supported_locales_only() {
        assert_eq!(normalize("fr_FR.UTF-8"), Some("fr-fr".into()));
        assert_eq!(normalize("EN-us"), Some("en-us".into()));
        assert_eq!(normalize("C"), None);
        assert_eq!(normalize("posix"), None);
        assert_eq!(normalize("en--US"), None);
        assert_eq!(normalize("en-US-!"), None);
    }

    #[test]
    fn manifest_bundles_fall_back_from_region_to_language() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        extension(
            root,
            &[
                (
                    "package.nls.json",
                    r#"{"hello":"Hello","fallback":"Fallback"}"#,
                ),
                ("package.nls.fr.json", r#"{"hello":"Bonjour"}"#),
            ],
        );
        let messages = Locale("fr-ca".into()).manifest(root);
        assert_eq!(messages.original("%hello%"), "Hello");
        assert_eq!(messages.translate("%hello%"), "Bonjour");
        assert_eq!(messages.translate("%fallback%"), "Fallback");
        assert_eq!(messages.translate("plain"), "plain");
        assert_eq!(messages.translate("%missing%"), "%missing%");
        let mut value = serde_json::json!({"title":"%hello%","items":["%fallback%", 1]});
        messages.localize(&mut value);
        assert_eq!(
            value,
            serde_json::json!({"title":"Bonjour","items":["Fallback", 1]})
        );
    }

    #[test]
    fn extension_bundles_use_the_requested_locale() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        extension(
            root,
            &[
                ("l10n/bundle.l10n.json", r#"{"key":"Default"}"#),
                (
                    "l10n/bundle.l10n.pt-br.json",
                    r#"{"key":{"message":"Brazil"}}"#,
                ),
            ],
        );
        let localization = Locale::detect(Some("pt-BR")).extension(
            root,
            Some(Path::new("l10n")),
            serde_json::json!({"version":"1.0.0"}),
        );
        assert_eq!(localization.locale, "pt-br");
        assert_eq!(
            localization.bundle.unwrap().messages.get("key").unwrap(),
            "Brazil"
        );
    }

    #[test]
    fn bundles_outside_the_extension_root_are_ignored() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("extension");
        fs::create_dir(&root).unwrap();
        let outside = temp.path().join("outside.json");
        fs::write(&outside, r#"{"key":"outside"}"#).unwrap();
        assert!(read_bundle(&root, &outside).is_none());
    }
}
