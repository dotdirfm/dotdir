//! UI-independent workspace filesystem operations shared by extension transports.
//!
//! Hosts authorize paths and implementations decide which schemes are
//! available. This module only defines the seam and the shared dispatch.

use crate::services::Request;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const DEFAULT_TEXT_LIMIT: u64 = 1024 * 1024;
pub const MAX_TEXT_LIMIT: u64 = 4 * 1024 * 1024;

pub const FILE: u8 = 1;
pub const DIRECTORY: u8 = 2;
pub const SYMLINK: u8 = 64;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Metadata {
    #[serde(rename = "type")]
    pub kind: u8,
    pub size: u64,
    pub ctime: i64,
    pub mtime: i64,
}

pub type DirectoryEntry = (String, u8);

pub trait Service {
    /// Read a UTF-8 text file, rejecting contents larger than `limit`.
    fn read_text(&mut self, uri: &str, limit: usize) -> Result<String, String>;
    /// Write UTF-8 text. The host decides whether the target is writable.
    fn write_text(&mut self, uri: &str, text: &str) -> Result<(), String>;
    fn stat(&mut self, uri: &str) -> Result<Metadata, String>;
    fn read_directory(&mut self, uri: &str) -> Result<Vec<DirectoryEntry>, String>;
    fn create_directory(&mut self, uri: &str) -> Result<(), String>;
    fn delete(&mut self, uri: &str, recursive: bool) -> Result<(), String>;
    fn rename(&mut self, source: &str, target: &str, overwrite: bool) -> Result<(), String>;
    fn copy(&mut self, source: &str, target: &str, overwrite: bool) -> Result<(), String>;
}

/// Handle filesystem requests. Returns `None` for other verbs.
pub fn dispatch(service: &mut dyn Service, request: &Request) -> Option<Result<Value, String>> {
    match request {
        Request::ReadText { uri, limit } => {
            let limit = match *limit {
                None => DEFAULT_TEXT_LIMIT as usize,
                Some(0) => return Some(Err("Read limit must be positive".into())),
                Some(limit) if limit > MAX_TEXT_LIMIT => {
                    return Some(Err(format!("Read limit exceeds {MAX_TEXT_LIMIT} bytes")));
                }
                Some(limit) => limit as usize,
            };
            Some(service.read_text(uri, limit).map(|text| json!(text)))
        }
        Request::WriteText { uri, text } => {
            if text.len() > MAX_TEXT_LIMIT as usize {
                return Some(Err(format!("Text write exceeds {MAX_TEXT_LIMIT} bytes")));
            }
            Some(service.write_text(uri, text).map(|()| Value::Null))
        }
        Request::Stat { uri } => Some(
            service
                .stat(uri)
                .and_then(|metadata| serde_json::to_value(metadata).map_err(|e| e.to_string())),
        ),
        Request::ReadDirectory { uri } => {
            Some(service.read_directory(uri).map(|entries| json!(entries)))
        }
        Request::CreateDirectory { uri } => {
            Some(service.create_directory(uri).map(|()| Value::Null))
        }
        Request::Delete { uri, recursive } => {
            Some(service.delete(uri, *recursive).map(|()| Value::Null))
        }
        Request::Rename {
            source,
            target,
            overwrite,
        } => Some(
            service
                .rename(source, target, *overwrite)
                .map(|()| Value::Null),
        ),
        Request::Copy {
            source,
            target,
            overwrite,
        } => Some(
            service
                .copy(source, target, *overwrite)
                .map(|()| Value::Null),
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        calls: Vec<String>,
    }

    impl Service for Fake {
        fn read_text(&mut self, uri: &str, limit: usize) -> Result<String, String> {
            self.calls.push(format!("read {uri} {limit}"));
            Ok("hello".into())
        }

        fn write_text(&mut self, uri: &str, text: &str) -> Result<(), String> {
            self.calls.push(format!("write {uri} {text}"));
            Ok(())
        }

        fn stat(&mut self, uri: &str) -> Result<Metadata, String> {
            self.calls.push(format!("stat {uri}"));
            Ok(Metadata {
                kind: FILE,
                size: 5,
                ctime: 1,
                mtime: 2,
            })
        }

        fn read_directory(&mut self, uri: &str) -> Result<Vec<DirectoryEntry>, String> {
            self.calls.push(format!("directory {uri}"));
            Ok(vec![("a.txt".into(), FILE), ("nested".into(), DIRECTORY)])
        }

        fn create_directory(&mut self, uri: &str) -> Result<(), String> {
            self.calls.push(format!("mkdir {uri}"));
            Ok(())
        }

        fn delete(&mut self, uri: &str, recursive: bool) -> Result<(), String> {
            self.calls.push(format!("delete {uri} {recursive}"));
            Ok(())
        }

        fn rename(&mut self, source: &str, target: &str, overwrite: bool) -> Result<(), String> {
            self.calls
                .push(format!("rename {source} {target} {overwrite}"));
            Ok(())
        }

        fn copy(&mut self, source: &str, target: &str, overwrite: bool) -> Result<(), String> {
            self.calls
                .push(format!("copy {source} {target} {overwrite}"));
            Ok(())
        }
    }

    #[test]
    fn dispatch_routes_filesystem_operations_and_defaults_limits() {
        let mut service = Fake::default();
        let text = dispatch(
            &mut service,
            &Request::ReadText {
                uri: "file:///a".into(),
                limit: None,
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(text, json!("hello"));
        assert_eq!(
            service.calls.last().unwrap(),
            &format!("read file:///a {}", DEFAULT_TEXT_LIMIT)
        );

        let metadata = dispatch(
            &mut service,
            &Request::Stat {
                uri: "file:///a".into(),
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            serde_json::from_value::<Metadata>(metadata).unwrap(),
            Metadata {
                kind: FILE,
                size: 5,
                ctime: 1,
                mtime: 2
            }
        );
        let entries = dispatch(
            &mut service,
            &Request::ReadDirectory {
                uri: "file:///".into(),
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(entries, json!([["a.txt", 1], ["nested", 2]]));
        assert_eq!(
            dispatch(
                &mut service,
                &Request::WriteText {
                    uri: "file:///a".into(),
                    text: "next".into()
                }
            )
            .unwrap()
            .unwrap(),
            Value::Null
        );
        assert!(service.calls.contains(&"write file:///a next".into()));

        for request in [
            Request::CreateDirectory {
                uri: "file:///a".into(),
            },
            Request::Delete {
                uri: "file:///a".into(),
                recursive: true,
            },
            Request::Rename {
                source: "file:///a".into(),
                target: "file:///b".into(),
                overwrite: false,
            },
            Request::Copy {
                source: "file:///a".into(),
                target: "file:///b".into(),
                overwrite: true,
            },
        ] {
            assert_eq!(
                dispatch(&mut service, &request).unwrap().unwrap(),
                Value::Null
            );
        }
        assert!(service.calls.contains(&"mkdir file:///a".into()));
        assert!(service.calls.contains(&"delete file:///a true".into()));
        assert!(
            service
                .calls
                .contains(&"rename file:///a file:///b false".into())
        );
        assert!(
            service
                .calls
                .contains(&"copy file:///a file:///b true".into())
        );
    }

    #[test]
    fn dispatch_rejects_invalid_limits_and_other_requests() {
        let mut service = Fake::default();
        for limit in [Some(0), Some(MAX_TEXT_LIMIT + 1)] {
            let result = dispatch(
                &mut service,
                &Request::ReadText {
                    uri: "file:///a".into(),
                    limit,
                },
            )
            .unwrap();
            assert!(result.is_err());
        }
        assert!(
            dispatch(
                &mut service,
                &Request::Dirty {
                    include_untitled: false
                }
            )
            .is_none()
        );
        assert!(service.calls.is_empty());
    }
}
