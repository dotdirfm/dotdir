//! Sorting and marking share the same predicates. Compile masks once per listing.
use crate::{
    file_masks::Masks,
    model::{Entry, SortOrder},
};
use serde::Deserialize;
use std::{cmp::Ordering as Order, path::Path};

pub(crate) const KEYS: [&str; 2] = ["dotdir.files.numericSort", "dotdir.files.sortGroups"];
pub(crate) const KINDS: [&str; 8] = [
    "any",
    "file",
    "directory",
    "symlink",
    "device",
    "fifo",
    "socket",
    "other",
];
pub(crate) fn schema() -> serde_json::Value {
    serde_json::json!({"type":"object","additionalProperties":false,"properties":{
    "name":{"type":"string"},"position":{"enum":["top","bottom","preset"],"default":"top"},
    "masks":{"type":"string"},"exclude":{"type":"string"},"caseSensitive":{"type":"boolean"},
    "kind":{"enum":KINDS},"hidden":{"type":"boolean"},"readOnly":{"type":"boolean"},"executable":{"type":"boolean"},
    "minBytes":{"type":"integer","minimum":0},"maxBytes":{"type":"integer","minimum":0}
    }})
}
#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Rule {
    pub(crate) name: String,
    pub(crate) position: String,
    pub(crate) masks: String,
    pub(crate) exclude: String,
    pub(crate) case_sensitive: bool,
    pub(crate) kind: String,
    pub(crate) hidden: Option<bool>,
    pub(crate) read_only: Option<bool>,
    pub(crate) executable: Option<bool>,
    pub(crate) min_bytes: Option<u64>,
    pub(crate) max_bytes: Option<u64>,
}
pub(crate) struct Filter(Rule, Masks, Masks);
impl Rule {
    pub(crate) fn compile(self) -> anyhow::Result<Filter> {
        anyhow::ensure!(
            self.kind.is_empty() || KINDS.contains(&self.kind.as_str()),
            "Unknown file type"
        );
        anyhow::ensure!(
            self.min_bytes.unwrap_or_default() <= self.max_bytes.unwrap_or(u64::MAX),
            "Minimum size exceeds maximum"
        );
        let include = Masks::new(
            if self.masks.trim().is_empty() {
                "*"
            } else {
                &self.masks
            },
            self.case_sensitive,
            false,
        )?;
        let exclude = Masks::new(&self.exclude, self.case_sensitive, false)?;
        Ok(Filter(self, include, exclude))
    }
    pub(crate) fn attrs(&self) -> [Option<bool>; 3] {
        [self.hidden, self.read_only, self.executable]
    }
}
impl Filter {
    pub(crate) fn matches(&self, e: &Entry) -> bool {
        let r = &self.0;
        let kind = if e.symlink {
            "symlink"
        } else if e.directory {
            "directory"
        } else {
            match e.mode & 0o170000 {
                0 | 0o100000 => "file",
                0o020000 | 0o060000 => "device",
                0o010000 => "fifo",
                0o140000 => "socket",
                _ => "other",
            }
        };
        !e.parent
            && (matches!(r.kind.as_str(), "" | "any") || r.kind == kind)
            && r.hidden.is_none_or(|v| v == e.hidden)
            && r.read_only
                .is_none_or(|v| e.mode != 0 && v == (e.mode & 0o222 == 0))
            && r.executable
                .is_none_or(|v| e.mode != 0 && v == (e.mode & 0o111 != 0))
            && r.min_bytes.is_none_or(|n| e.size >= n)
            && r.max_bytes.is_none_or(|n| e.size <= n)
            && self.1.matches(Path::new(&e.name))
            && !self.2.matches(Path::new(&e.name))
    }
}
fn natural(mut a: &[u8], mut b: &[u8]) -> Order {
    while let (Some(x), Some(y)) = (a.first(), b.first()) {
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let digits = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
            let (m, n) = (digits(a), digits(b));
            let i = m - a[..m].iter().take_while(|c| **c == b'0').count();
            let j = n - b[..n].iter().take_while(|c| **c == b'0').count();
            let cmp = i.cmp(&j).then_with(|| a[m - i..m].cmp(&b[n - j..n]));
            if !cmp.is_eq() {
                return cmp;
            }
            a = &a[m..];
            b = &b[n..];
        } else {
            if x != y {
                return x.cmp(y);
            }
            a = &a[1..];
            b = &b[1..];
        }
    }
    a.len().cmp(&b.len())
}
pub(crate) struct Sorting {
    numeric: bool,
    groups: Vec<Filter>,
}
impl Default for Sorting {
    fn default() -> Self {
        Self {
            numeric: true,
            groups: vec![],
        }
    }
}
impl Sorting {
    pub(crate) fn from_settings(numeric: bool, groups: Option<serde_json::Value>) -> Self {
        let Some(serde_json::Value::Array(groups)) = groups else {
            return Self {
                numeric,
                groups: Vec::new(),
            };
        };
        let groups = groups
            .into_iter()
            .filter_map(|v| serde_json::from_value::<Rule>(v).ok()?.compile().ok())
            .collect();
        Self { numeric, groups }
    }
    pub(crate) fn into_presets(self) -> Vec<Rule> {
        self.groups.into_iter().map(|f| f.0).collect()
    }
    pub(crate) fn sort(&self, items: &mut Vec<Entry>, sort: SortOrder) {
        let rank = |e: &Entry| {
            self.groups
                .iter()
                .enumerate()
                .find_map(|(i, f)| {
                    let tier = match f.0.position.as_str() {
                        "" | "top" => 0,
                        "bottom" => 2,
                        _ => return None,
                    };
                    f.matches(e).then_some((tier, i))
                })
                .unwrap_or((1, 0))
        };
        let mut keyed = items
            .drain(..)
            .map(|e| (rank(&e), e.name.to_lowercase(), e))
            .collect::<Vec<_>>();
        keyed.sort_by(|(i, x, a), (j, y, b)| {
            i.cmp(j)
                .then_with(|| b.directory.cmp(&a.directory))
                .then_with(|| match sort {
                    SortOrder::Name => Order::Equal,
                    SortOrder::Size => b.size.cmp(&a.size),
                    SortOrder::Modified => b.modified.total_cmp(&a.modified),
                    SortOrder::Extension => a.path.extension().cmp(&b.path.extension()),
                })
                .then_with(|| {
                    if self.numeric {
                        natural(x.as_bytes(), y.as_bytes())
                    } else {
                        Order::Equal
                    }
                })
                .then_with(|| x.cmp(y))
                .then_with(|| a.name.cmp(&b.name))
        });
        items.extend(keyed.into_iter().map(|(_, _, e)| e))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn numeric_runs_do_not_overflow_or_split_unicode() {
        for (a, b) in [
            ("abc2.txt", "abc11.txt"),
            ("тест02a3", "тест2a10"),
            ("a9999999999999999999999999", "a10000000000000000000000000"),
        ] {
            assert!(natural(a.as_bytes(), b.as_bytes()).is_lt());
            assert!(natural(b.as_bytes(), a.as_bytes()).is_gt());
        }
    }
    #[test]
    fn invalid_group_does_not_hide_valid_presets() {
        let rules = Sorting::from_settings(
            true,
            Some(serde_json::json!([{"kind":"invalid"},{"name":"Rust","masks":"*.rs"}])),
        );
        let presets = rules.into_presets();
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].name, "Rust");
    }
}
