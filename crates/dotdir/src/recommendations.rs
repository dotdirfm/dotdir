//! Download public metadata with extension checks. Match locally, including offline.
use crate::open_vsx::{self as market, Entry};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Index {
    version: u32,
    #[serde(default)]
    origin: String,
    packages: Vec<Package>,
}
#[derive(Serialize, Deserialize)]
struct Package {
    #[serde(flatten)]
    entry: Entry,
    rules: Vec<Rule>,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Rule {
    kind: String,
    language: String,
    extensions: Vec<String>,
    filenames: Vec<String>,
    mimetypes: Vec<String>,
}
pub(crate) fn fetch() -> anyhow::Result<Index> {
    let origin = market::registry("dotdirfm");
    let target = market::target_platform().unwrap_or("universal");
    let mut index: Index = market::json(&format!(
        "{origin}/api/-/recommendations?targetPlatform={target}"
    ))?;
    anyhow::ensure!(index.version == 1, "Unknown recommendation index");
    index.origin = origin;
    index.packages.retain(|p| {
        p.entry.namespace == "dotdirfm"
            && market::extension_id(&p.entry.id()).is_some()
            && p.entry
                .target_platform
                .as_deref()
                .is_none_or(|t| t == "universal" || t == target)
    });
    Ok(index)
}

pub(crate) struct File<'a> {
    pub path: &'a Path,
    pub language: Option<&'a str>,
    pub mime: Option<&'a str>,
    pub archive: bool,
    pub viewer: bool,
    pub highlight: bool,
    pub language_service: bool,
    pub formatter: bool,
    pub binary_only: bool,
}
impl Rule {
    fn score(&self, f: &File) -> Option<u8> {
        let kind = match self.kind.as_str() {
            "archive" if !f.archive => 5,
            "viewer" if !f.viewer => 4,
            "language" if !f.binary_only && !f.language_service => 3,
            "formatter" if !f.binary_only && !f.formatter => 2,
            "highlight" if !f.binary_only && !f.highlight => 1,
            _ => return None,
        };
        let name = f.path.file_name()?.to_str()?;
        let matches = (!self.language.is_empty() && f.language == Some(self.language.as_str()))
            || self.filenames.iter().any(|n| name.eq_ignore_ascii_case(n))
            || self
                .mimetypes
                .iter()
                .any(|m| !m.is_empty() && f.mime.is_some_and(|s| s.eq_ignore_ascii_case(m)))
            || self.extensions.iter().any(|e| {
                let suffix = e.trim_start_matches('.');
                !suffix.is_empty()
                    && name.len() > suffix.len()
                    && name.as_bytes()[name.len() - suffix.len() - 1] == b'.'
                    && name
                        .get(name.len() - suffix.len()..)
                        .is_some_and(|s| s.eq_ignore_ascii_case(suffix))
            });
        matches.then_some(kind)
    }
}
impl Index {
    pub(crate) fn current(&self) -> bool {
        self.version == 1
            && self.origin == market::registry("dotdirfm")
            && url::Url::parse(&self.origin).is_ok_and(|url| market::known_origin(&url))
    }
    pub(crate) fn matches(&self, file: &File, policy: &crate::policy::Snapshot) -> Vec<String> {
        if !self.current() {
            return vec![];
        }
        let mut found = vec![];
        for p in &self.packages {
            if let Some(score) = p.rules.iter().filter_map(|r| r.score(file)).max()
                && policy.check(&p.entry).is_ok()
            {
                // Prefer a focused provider over a broad fallback pack.
                found.push((std::cmp::Reverse(score), p.rules.len(), p.entry.id()));
            }
        }
        found.sort();
        found.into_iter().map(|(_, _, id)| id).collect()
    }
}
#[test]
fn compound_archives_and_existing_capabilities() {
    let mut f = File {
        path: Path::new("Résumé.TAR.ZST"),
        language: None,
        mime: None,
        archive: false,
        viewer: false,
        highlight: true,
        language_service: false,
        formatter: false,
        binary_only: true,
    };
    let archive = Rule {
        kind: "archive".into(),
        extensions: vec![".tar.zst".into()],
        ..Default::default()
    };
    assert!(archive.score(&f).is_some());
    f.archive = true;
    assert_eq!(archive.score(&f), None);
    f.path = Path::new("notar.zst");
    f.archive = false;
    assert_eq!(archive.score(&f), None);
    f.mime = Some("application/pdf");
    let viewer = Rule {
        kind: "viewer".into(),
        mimetypes: vec!["application/pdf".into()],
        ..Default::default()
    };
    assert!(viewer.score(&f).is_some());
    f.binary_only = false;
    f.language = Some("astro");
    let mut rule = Rule {
        kind: "highlight".into(),
        language: "astro".into(),
        ..Default::default()
    };
    assert_eq!(rule.score(&f), None);
    rule.kind = "language".into();
    assert!(rule.score(&f).is_some());
    f.language_service = true;
    assert_eq!(rule.score(&f), None);
    rule.kind = "formatter".into();
    rule.language.clear();
    rule.filenames.push("notar.zst".into());
    assert!(rule.score(&f).is_some());
}

#[test]
fn cached_index_survives_restart_and_respects_origin() {
    let mut cache = crate::updates::Cache::default();
    cache.recommendations=serde_json::from_value(serde_json::json!({
        "version":1,"origin":market::registry("dotdirfm"),
        "packages":[{"namespace":"dotdirfm","name":"example","version":"1.0.0","targetPlatform":"universal",
        "rules":[{"kind":"archive","extensions":["rar"]}]}]
    })).unwrap();
    cache.dismissed.insert("dotdirfm.other".into());
    let db = crate::state_db::StateDb::temporary().unwrap();
    db.save_updates(&cache).unwrap();
    let mut loaded = db.updates().unwrap();
    assert!(loaded.dismissed.contains("dotdirfm.other"));
    let file = File {
        path: Path::new("example.RAR"),
        language: None,
        mime: None,
        archive: false,
        viewer: false,
        highlight: false,
        language_service: false,
        formatter: false,
        binary_only: true,
    };
    let policy = crate::policy::current();
    assert_eq!(
        loaded.recommendations.matches(&file, &policy),
        ["dotdirfm.example"]
    );
    let denied = crate::policy::Snapshot {
        policy: serde_json::from_value(serde_json::json!({"AllowedExtensions":{"*":false}}))
            .unwrap(),
        error: None,
    };
    assert!(loaded.recommendations.matches(&file, &denied).is_empty());
    loaded.recommendations.origin = "https://other.invalid".into();
    assert!(loaded.recommendations.matches(&file, &policy).is_empty());
}

#[test]
#[ignore = "uses the public marketplace"]
fn live_index_matches_pdf_by_mime() {
    let index = fetch().unwrap();
    let file = File {
        path: Path::new("unknown.bin"),
        language: None,
        mime: Some("application/pdf"),
        archive: false,
        viewer: false,
        highlight: false,
        language_service: false,
        formatter: false,
        binary_only: true,
    };
    assert!(
        index
            .matches(&file, &crate::policy::current())
            .contains(&"dotdirfm.pdf".to_string())
    );
}
