//! Content hints are computed on open, never while enumerating a directory.
use serde_json::Value;
use std::path::{Path, PathBuf};
pub type Viewer = (String, PathBuf, String);

#[derive(Default, Clone)]
pub struct Hint {
    pub mime: &'static str,
    pub extension: &'static str,
    pub viewer: Option<Viewer>,
}
pub fn local_archive(path: &Path) -> Option<&'static dyn dotdir_archive_api::ArchiveFormat> {
    use std::io::Read;
    if !path.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(32774)
        .read_to_end(&mut bytes)
        .ok()?;
    archive_bytes(&bytes)
}
pub fn archive_bytes(bytes: &[u8]) -> Option<&'static dyn dotdir_archive_api::ArchiveFormat> {
    let (mime, extension) = signature(bytes)?;
    let hint = Hint {
        mime,
        extension,
        viewer: None,
    };
    ARCHIVE_FORMATS.for_path(Path::new(hint.archive()?))
}

impl Hint {
    pub fn archive(&self) -> Option<&'static str> {
        match self.extension {
            "zip" => Some("file.zip"),
            "7z" => Some("file.7z"),
            "tar" => Some("file.tar"),
            "iso" => Some("file.iso"),
            _ => None,
        }
    }
    pub fn image(&self) -> Option<dotdir_image_viewer::StillFormat> {
        dotdir_image_viewer::image_extension(self.extension)
    }
}
fn signature(b: &[u8]) -> Option<(&'static str, &'static str)> {
    Some(if b.starts_with(b"SQLite format 3\0") {
        ("application/vnd.sqlite3", "sqlite")
    } else if b.get(32769..32774) == Some(b"CD001") {
        ("application/x-iso9660-image", "iso")
    } else if b.starts_with(b"ttcf") {
        ("font/collection", "ttc")
    } else if b.starts_with(b"OTTO") {
        ("font/otf", "otf")
    } else if b.starts_with(b"wOFF") {
        ("font/woff", "woff")
    } else if b.starts_with(b"wOF2") {
        ("font/woff2", "woff2")
    } else if b.starts_with(b"\0\x01\0\0") && b.get(4..6).is_some_and(|s| s[0] == 0 && s[1] > 0) {
        ("font/ttf", "ttf")
    } else {
        let k = infer::get(b)?;
        let m = k.mime_type();
        if m.starts_with("text/") || m.contains("xml") || m.contains("json") {
            return None;
        }
        (m, k.extension())
    })
}

struct Rules {
    first: Option<regex::Regex>,
    mimes: Vec<String>,
}
impl Rules {
    fn parse(v: &Value) -> Self {
        let first = v["firstLine"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 4096)
            .and_then(|s| {
                regex::RegexBuilder::new(s)
                    .size_limit(512 * 1024)
                    .build()
                    .ok()
            });
        let mimes = v["mimetypes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|s| canonical(s).to_ascii_lowercase())
            .collect();
        Self { first, mimes }
    }
    fn first(&self, line: &str) -> bool {
        self.first.as_ref().is_some_and(|r| r.is_match(line))
    }
    fn mime(&self, m: &str) -> bool {
        if m.is_empty() {
            return false;
        }
        self.mimes
            .iter()
            .any(|s| s.eq_ignore_ascii_case(canonical(m)))
    }
}
fn canonical(m: &str) -> &str {
    match m {
        "text/json" => "application/json",
        "text/xml" => "application/xml",
        "application/x-sqlite3" => "application/vnd.sqlite3",
        "application/x-font-ttf" => "font/ttf",
        "application/x-font-otf" => "font/otf",
        _ => m,
    }
}
fn first_line(text: &str) -> &str {
    let text = text.trim_start_matches('\u{feff}');
    text[..text.floor_char_boundary(text.len().min(4096))]
        .split(['\r', '\n'])
        .next()
        .unwrap_or("")
}
fn shebang(line: &str) -> Option<&'static str> {
    let mut words = line.strip_prefix("#!")?.split_ascii_whitespace();
    let mut cmd = words.next()?.rsplit('/').next()?;
    if cmd == "env" {
        cmd = words.find(|s| !s.starts_with('-') && !s.contains('='))?;
    }
    match cmd {
        "node" | "nodejs" | "bun" => Some("javascript"),
        "bash" | "sh" | "zsh" | "dash" | "ksh" => Some("shellscript"),
        "ruby" => Some("ruby"),
        "perl" => Some("perl"),
        "php" => Some("php"),
        s if s
            .strip_prefix("python")
            .is_some_and(|v| v.bytes().all(|c| c.is_ascii_digit() || c == b'.')) =>
        {
            Some("python")
        }
        _ => None,
    }
}
pub fn structured_text(text: &str) -> bool {
    structured(text).is_some()
}
fn structured(text: &str) -> Option<(&'static str, &'static str)> {
    if text.len() > 512 * 1024 {
        return None;
    }
    let text = text.trim_start_matches('\u{feff}').trim();
    if text.starts_with(['{', '[']) || text.starts_with("//") || text.starts_with("/*") {
        if serde_json::from_str::<serde::de::IgnoredAny>(text).is_ok() {
            return Some(("application/json", "json"));
        }
        if jsonc_parser::parse_to_serde_value::<Value>(
            text,
            &jsonc_parser::ParseOptions {
                allow_comments: true,
                allow_trailing_commas: true,
                allow_loose_object_property_names: false,
                allow_missing_commas: false,
                allow_single_quoted_strings: false,
                allow_hexadecimal_numbers: false,
                allow_unary_plus_numbers: false,
                allow_bare_decimal_point_numbers: false,
                allow_non_finite_numbers: false,
                allow_extended_string_escapes: false,
            },
        )
        .ok()
        .is_some_and(|v| v.is_object() || v.is_array())
        {
            return Some(("application/jsonc", "jsonc"));
        }
    }
    if text.starts_with('<') {
        if infer::get(text.as_bytes()).is_some_and(|k| k.mime_type() == "text/html") {
            return Some(("text/html", "html"));
        }
        let doc = roxmltree::Document::parse_with_options(
            text,
            roxmltree::ParsingOptions {
                nodes_limit: 50000,
                ..Default::default()
            },
        )
        .ok()?;
        return Some(match doc.root_element().tag_name().name() {
            "svg" => ("image/svg+xml", "xml"),
            "html" => ("text/html", "html"),
            _ => ("application/xml", "xml"),
        });
    }
    None
}
#[derive(Default)]
pub struct Associations {
    languages: Vec<(String, Rules)>,
    viewers: Vec<(Viewer, Rules)>,
}
impl Associations {
    pub fn contains_viewer(&self, viewer: &Viewer) -> bool {
        self.viewers.iter().any(|(v, _)| v == viewer)
    }
    pub fn register(&mut self, id: &str, root: &Path, c: &Value) {
        for lang in c["languages"].as_array().into_iter().flatten() {
            if let Some(name) = lang["id"].as_str() {
                self.languages.push((name.into(), Rules::parse(lang)));
            }
        }
        let v = &c["dotdirViewer"];
        if let Some(label) = v["label"].as_str() {
            self.viewers
                .push(((id.into(), root.into(), label.into()), Rules::parse(v)));
        }
    }
    pub fn language(&self, path: &Path, text: &str) -> Option<String> {
        let line = first_line(text);
        if let Some((id, _)) = self.languages.iter().rev().find(|(_, r)| r.first(line)) {
            return Some(id.clone());
        }
        if let Some(id) = shebang(line) {
            return Some(id.into());
        }
        let detected = structured(text);
        let mime = detected
            .map(|v| v.0)
            .or_else(|| {
                infer::get(&text.as_bytes()[..text.len().min(65536)]).map(|k| k.mime_type())
            })
            .or_else(|| mime_guess::from_path(path).first_raw())?;
        let fallback = detected.map(|v| v.1);
        Some(
            self.languages
                .iter()
                .rev()
                .find(|(_, r)| r.mime(mime))
                .map(|(id, _)| id.as_str())
                .or(fallback)?
                .into(),
        )
    }
}
impl crate::configuration::Catalog {
    pub fn hint(&self, path: &Path, bytes: &[u8], complete: bool, enabled: &[String]) -> Hint {
        let allowed = |v: &Viewer| enabled.iter().any(|id| id.eq_ignore_ascii_case(&v.0));
        let named = |ext: &str| {
            self.viewers
                .get(&ext.to_ascii_lowercase())
                .filter(|v| allowed(v))
        };
        let rules = || {
            self.associations
                .viewers
                .iter()
                .rev()
                .filter(|(v, _)| allowed(v))
        };
        let mime_viewer = |m: &str| rules().find(|(_, r)| r.mime(m)).map(|(v, _)| v);
        if let Some((mime, extension)) = signature(bytes) {
            return Hint {
                mime,
                extension,
                viewer: mime_viewer(mime).or_else(|| named(extension)).cloned(),
            };
        }
        let prefix = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
        let line = first_line(&prefix);
        let mime = if complete {
            std::str::from_utf8(bytes)
                .ok()
                .and_then(structured)
                .map_or("", |v| v.0)
        } else {
            ""
        };
        let viewer = path
            .extension()
            .and_then(|s| s.to_str())
            .and_then(named)
            .or_else(|| rules().find(|(_, r)| r.first(line)).map(|(v, _)| v))
            .or_else(|| mime_viewer(mime))
            .or_else(|| infer::get(bytes).and_then(|k| mime_viewer(k.mime_type())))
            .or_else(|| {
                mime_guess::from_path(path)
                    .first_raw()
                    .and_then(mime_viewer)
            })
            .cloned();
        Hint {
            mime,
            extension: if mime == "image/svg+xml" { "svg" } else { "" },
            viewer,
        }
    }
}
pub fn user_language(path: &Path, associations: &Value) -> Option<String> {
    associations
        .as_object()?
        .iter()
        .filter_map(|(pattern, id)| {
            let target = if pattern.contains('/') {
                path
            } else {
                Path::new(path.file_name()?)
            };
            globset::GlobBuilder::new(pattern)
                .literal_separator(true)
                .build()
                .ok()?
                .compile_matcher()
                .is_match(target)
                .then_some((pattern.len(), id.as_str()?))
        })
        .max_by_key(|(length, _)| *length)
        .map(|(_, id)| id.to_owned())
}

use crate::{
    archive::Location,
    archive_formats::ARCHIVE_FORMATS,
    hex_file::{HexFile, OpenedFile},
    media::image_format,
    viewer_presentation::Presentation as ViewerPresentation,
};
impl Hint {
    pub fn open(
        &self,
        path: &Location,
        file: &HexFile,
        sample: &[u8],
        mode: ViewerPresentation,
        media: bool,
    ) -> anyhow::Result<Option<OpenedFile>> {
        let len = file.source.len();
        if mode.bytes().is_some() || mode == ViewerPresentation::Text {
            return Ok(None);
        }
        let auto = mode == ViewerPresentation::Auto;
        if (auto || mode == ViewerPresentation::Extension) && self.viewer.is_some() {
            return Ok(Some(OpenedFile::Presentation(
                ViewerPresentation::Extension,
            )));
        }
        let archive = self
            .archive()
            .map(Path::new)
            .unwrap_or_else(|| path.name_path());
        if ARCHIVE_FORMATS.for_path(archive).is_some() {
            if mode == ViewerPresentation::Archive {
                return Ok(Some(OpenedFile::Presentation(ViewerPresentation::Archive)));
            }
            if auto {
                return Ok(Some(OpenedFile::Presentation(ViewerPresentation::Dump)));
            }
        }
        if auto || mode == ViewerPresentation::Media {
            let named = image_format(path);
            let actual = self.image();
            if media
                && (actual.is_none() || actual == named)
                && (self.extension.is_empty()
                    || actual.is_some()
                    || self.mime.starts_with("video/"))
            {
                if let Some(format) = actual
                    && matches!(path, Location::Provider(_))
                {
                    anyhow::ensure!(
                        len <= crate::archive::PREVIEW_LIMIT,
                        "Image exceeds the preview limit"
                    );
                    let bytes = if sample.len() as u64 == len {
                        sample.to_vec()
                    } else {
                        let mut bytes = sample.to_vec();
                        bytes.extend(
                            file.source
                                .read(sample.len() as u64, len - sample.len() as u64)?,
                        );
                        anyhow::ensure!(bytes.len() as u64 == len, "Incomplete image read");
                        bytes
                    };
                    return Ok(Some(OpenedFile::Media(format, bytes)));
                }
                return Ok(Some(OpenedFile::Presentation(ViewerPresentation::Media)));
            }
            if let Some(format) =
                actual.or_else(|| self.extension.is_empty().then_some(named).flatten())
            {
                anyhow::ensure!(
                    len <= crate::archive::PREVIEW_LIMIT,
                    "Image exceeds the preview limit"
                );
                return Ok(Some(OpenedFile::Media(format, file.source.read(0, len)?)));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configuration::Catalog;
    use serde_json::json;
    #[test]
    fn unknown_text_uses_parsers_and_interpreters() {
        let rules = Associations::default();
        let detect = |text: &str| rules.language(Path::new("unknown.data"), text);
        for (text, id) in [
            ("\u{feff} {\"x\":1}", "json"),
            ("[1,2]", "json"),
            ("// comment\n{\"x\":2,}", "jsonc"),
            ("<root/>", "xml"),
            ("#!/usr/bin/env -S python3 -u\npass", "python"),
        ] {
            assert_eq!(detect(text).as_deref(), Some(id));
        }
        for text in [
            "42",
            "true",
            "{unfinished",
            "[section]\nname = 1",
            "{foo:1}",
            "hello\n#!/bin/bash",
        ] {
            assert_eq!(detect(text), None);
        }
    }
    #[test]
    fn manifest_rules_reach_activation_and_viewer_selection() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("example");
        std::fs::create_dir(&root).unwrap();
        let manifest = json!({"name":"example","publisher":"test","version":"1.0.0","main":"main.js","contributes":{
 "languages":[{"id":"demo","firstLine":"^#!demo$","mimetypes":["text/xml"]},{"id":"invalid","firstLine":"["}],
 "dotdirViewer":{"label":"Example","firstLine":"^DEMO","mimetypes":["application/pdf"]}}});
        std::fs::write(root.join("package.json"), manifest.to_string()).unwrap();
        let settings = crate::extension_adapter::Settings {
            enabled: vec!["test.example".into()],
            ..Default::default()
        };
        let (ext, c) = crate::extension_adapter::discover_with_catalog(dir.path(), &settings);
        let path = Path::new("unknown");
        for text in ["\u{feff}#!demo\r\nbody", "<doc/>"] {
            let id = c.associations.language(path, text).unwrap();
            assert_eq!(id, "demo");
            assert!(ext[0].match_id(&id, &Default::default()).is_some());
        }
        assert!(
            c.hint(path, b"DEMO", true, &settings.enabled)
                .viewer
                .is_none()
        );
        let mut viewer = crate::native_package::inventory_fixture(include_str!(
            "../../../extensions/marketplace/pdf/extension.yaml"
        ))
        .unwrap();
        viewer["contributes"]["dotdirViewer"]["firstLine"] = json!("^DEMO");
        let settings = crate::extension_adapter::Settings {
            enabled: vec!["dotdirfm.pdf".into()],
            ..Default::default()
        };
        let approved = [(
            String::from("dotdirfm.pdf"),
            (
                crate::extension_inventory::version_key("1.0.0"),
                root,
                viewer,
            ),
        )]
        .into();
        let (_, c, _, _) = crate::extension_adapter::discover_inventory(
            dir.path(),
            &settings,
            (approved, Default::default()),
            &crate::policy::current(),
        );
        for data in [b"%PDF-1.7\n".as_slice(), b"DEMO\nbody"] {
            assert!(c.hint(path, data, true, &[]).viewer.is_none());
            assert_eq!(
                c.hint(path, data, true, &settings.enabled)
                    .viewer
                    .unwrap()
                    .2,
                "PDF"
            );
        }
    }
    #[test]
    fn signatures_override_wrong_suffix_and_support_legacy_viewers() {
        let mut c = Catalog::default();
        c.viewers.insert(
            "sqlite".into(),
            ("test.db".into(), PathBuf::new(), "Database".into()),
        );
        let path = Path::new("wrong.png");
        assert_eq!(
            c.hint(path, b"SQLite format 3\0", true, &["test.db".into()])
                .viewer
                .unwrap()
                .2,
            "Database"
        );
        assert_eq!(
            c.hint(path, b"PK\x03\x04abcdefgh", true, &[]).archive(),
            Some("file.zip")
        );
        assert!(
            c.hint(Path::new("photo.dat"), b"\x89PNG\r\n\x1a\n", true, &[])
                .image()
                .is_some()
        );
        assert_eq!(
            user_language(
                Path::new("config.data"),
                &json!({"*":"plaintext","*.data":"json"})
            )
            .as_deref(),
            Some("json")
        );
    }
}

#[cfg(test)]
mod media_tests {
    use super::*;
    use crate::{
        archive::VirtualFile,
        filesystems::ProviderPath,
        hex_file::{ByteSource, HexFile},
    };
    use std::io::{self, Read, Seek, SeekFrom};

    struct Unreadable;

    impl Read for Unreadable {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            panic!("the detection sample should be reused")
        }
    }

    impl Seek for Unreadable {
        fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
            panic!("the detection sample should be reused")
        }
    }

    #[test]
    fn complete_remote_image_samples_are_not_read_again() {
        let bytes = vec![b'\x89', b'P', b'N', b'G', 0, 0, 0, 0];
        let file = HexFile {
            source: ByteSource::Virtual(VirtualFile::streaming(Unreadable, bytes.len() as u64)),
            stamp: None,
        };
        let path = Location::Provider(
            ProviderPath::parse("ftp://server/image.png")
                .unwrap()
                .unwrap(),
        );
        let hint = Hint {
            mime: "image/png",
            extension: "png",
            viewer: None,
        };
        let opened = hint
            .open(&path, &file, &bytes, ViewerPresentation::Auto, true)
            .unwrap()
            .unwrap();
        let OpenedFile::Media(_, media) = opened else {
            panic!("expected the media viewer");
        };
        assert_eq!(media, bytes);
    }
}
