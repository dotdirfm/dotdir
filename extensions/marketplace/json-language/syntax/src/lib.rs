//! Shared native and freestanding guest JSON syntax. All offsets are UTF-8 bytes.
use dotdir_i18n::tr;
dotdir_i18n::catalog!("ru", "zh-CN");

use jsonc_parser::{CollectOptions, ParseOptions, ast::Value as Ast, common::Ranged};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Issue {
    pub start: usize,
    pub end: usize,
    pub message: String,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Report {
    pub issues: Vec<Issue>,
    pub schema: Option<String>,
    pub valid: bool,
}

pub fn inspect(text: &str, jsonc: bool) -> Report {
    inspect_with_ast(text, jsonc).0
}

pub fn inspect_with_ast(text: &str, jsonc: bool) -> (Report, Option<Ast<'_>>) {
    match jsonc_parser::parse_to_ast(text, &CollectOptions::default(), &options(jsonc)) {
        Err(err) => (
            Report {
                valid: false,
                schema: None,
                issues: vec![Issue {
                    start: err.range().start,
                    end: err.range().end,
                    message: err.to_string(),
                }],
            },
            None,
        ),
        Ok(parsed) => (
            Report {
                valid: parsed.value.is_some(),
                schema: parsed.value.as_ref().and_then(schema_uri),
                issues: parsed.value.as_ref().map(duplicates).unwrap_or_default(),
            },
            parsed.value,
        ),
    }
}

pub fn schema_uri(ast: &Ast<'_>) -> Option<String> {
    Some(
        ast.as_object()?
            .get("$schema")?
            .value
            .as_string_lit()?
            .value
            .to_string(),
    )
}

pub fn options(jsonc: bool) -> ParseOptions {
    ParseOptions {
        allow_comments: jsonc,
        allow_trailing_commas: jsonc,
        allow_loose_object_property_names: false,
        allow_missing_commas: false,
        allow_single_quoted_strings: false,
        allow_hexadecimal_numbers: false,
        allow_unary_plus_numbers: false,
        allow_bare_decimal_point_numbers: false,
        allow_non_finite_numbers: false,
        allow_extended_string_escapes: false,
    }
}

pub fn duplicates(value: &Ast<'_>) -> Vec<Issue> {
    fn walk(value: &Ast<'_>, diagnostics: &mut Vec<Issue>) {
        match value {
            Ast::Object(object) => {
                let mut seen = std::collections::BTreeSet::new();
                for property in &object.properties {
                    let name = property.name.as_str();
                    if !seen.insert(name) && diagnostics.len() < 100 {
                        diagnostics.push(Issue {
                            start: property.name.start(),
                            end: property.name.end(),
                            message: crate::tr!(
                                "lib-walk-duplicate-object-key",
                                name = name.to_string()
                            ),
                        });
                    }
                    walk(&property.value, diagnostics);
                }
            }
            Ast::Array(array) => {
                for element in &array.elements {
                    walk(element, diagnostics);
                }
            }
            _ => {}
        }
    }
    let mut diagnostics = Vec::new();
    walk(value, &mut diagnostics);
    diagnostics
}

#[cfg(target_arch = "wasm32")]
mod guest {
    use std::cell::RefCell;
    thread_local! {
        static BUFFER:RefCell<Vec<u8>>=const{RefCell::new(Vec::new())};
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn dotdir_input_v1(len: u32) -> u32 {
        BUFFER.with_borrow_mut(|bytes| {
            bytes.resize(len as usize, 0);
            bytes.as_mut_ptr() as u32
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn dotdir_run_v1(flags: u32) -> u64 {
        BUFFER.with_borrow_mut(|bytes| {
            let text = std::str::from_utf8(bytes).unwrap();
            let report = super::inspect(text, flags & 1 != 0);
            bytes.clear();
            serde_json::to_writer(&mut *bytes, &report).unwrap();
            (bytes.as_ptr() as u64) << 32 | bytes.len() as u64
        })
    }
}
