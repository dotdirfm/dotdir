//! Sorting and marking share the same predicates. Compile masks once per listing.
use super::file_masks::Masks;
use super::*;
use gpui_kit::component::{
    input::Input,
    menu::{DropdownMenu, PopupMenuItem},
};
use serde::Deserialize;
use std::cmp::Ordering as Order;

pub(super) const KEYS: [&str; 2] = ["dotdir.files.numericSort", "dotdir.files.sortGroups"];
const KINDS: [&str; 8] = [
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
struct Rule {
    name: String,
    position: String,
    masks: String,
    exclude: String,
    case_sensitive: bool,
    kind: String,
    hidden: Option<bool>,
    read_only: Option<bool>,
    executable: Option<bool>,
    min_bytes: Option<u64>,
    max_bytes: Option<u64>,
}
struct Filter(Rule, Masks, Masks);
impl Rule {
    fn compile(self) -> anyhow::Result<Filter> {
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
    fn attrs(&self) -> [Option<bool>; 3] {
        [self.hidden, self.read_only, self.executable]
    }
}
impl Filter {
    fn matches(&self, e: &Entry) -> bool {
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
    pub(super) fn load(
        c: &crate::configuration::Catalog,
        s: &crate::vscode::Settings,
        root: Option<&Path>,
    ) -> Self {
        let get = |k| c.runtime_value(k, s, root, None, false);
        let numeric = get(KEYS[0]).and_then(|v| v.as_bool()).unwrap_or(true);
        let groups = get(KEYS[1])
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| serde_json::from_value::<Rule>(v).ok()?.compile().ok())
            .collect();
        Self { numeric, groups }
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
pub(crate) struct Form {
    select: bool,
    rule: Rule,
    presets: Vec<Rule>,
    fields: [Entity<InputState>; 3],
    error: String,
}
impl Form {
    pub(crate) fn action(&self) -> &'static str {
        if self.select { "Select" } else { "Unselect" }
    }
}
impl DotDir {
    pub(super) fn open_group(&mut self, select: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.directory(self.active) else {
            return;
        };
        let presets = Sorting::load(
            &self.config_catalog,
            &self.settings.vscode,
            d.settings_root.as_deref(),
        )
        .groups
        .into_iter()
        .map(|f| f.0)
        .collect();
        let fields = std::array::from_fn(|_| cx.new(|cx| InputState::new(w, cx)));
        self.show_modal(
            Modal::FileGroup(Box::new(Form {
                select,
                rule: Rule::default(),
                presets,
                fields,
                error: String::new(),
            })),
            w,
            cx,
        )
    }
    pub(crate) fn apply_group(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::FileGroup(f)) = &mut self.modal else {
            return;
        };
        let result = (|| -> anyhow::Result<Filter> {
            let mut r = f.rule.clone();
            r.masks = self.dialog_input.read(cx).value().to_string();
            r.exclude = f.fields[0].read(cx).value().to_string();
            let size = |i: usize| {
                let v = f.fields[i].read(cx).value();
                (!v.trim().is_empty()).then(|| v.trim().parse()).transpose()
            };
            r.min_bytes = size(1)?;
            r.max_bytes = size(2)?;
            r.compile()
        })();
        let filter = match result {
            Ok(v) => v,
            Err(e) => {
                f.error = e.to_string();
                cx.notify();
                return;
            }
        };
        let select = f.select;
        if let Some(d) = self.directory_mut(self.active) {
            for e in d.entries.iter().filter(|e| filter.matches(e)) {
                if select {
                    d.marked.insert(e.path.clone());
                } else {
                    d.marked.remove(&e.path);
                }
            }
        }
        self.dismiss(w, cx)
    }
    pub(crate) fn group_form(&self, f: &Form, cx: &Context<Self>) -> Div {
        let owner = cx.weak_entity();
        let presets = f.presets.clone();
        let mut body = div().flex().flex_col().gap_2();
        if !presets.is_empty() {
            body = body.child(
                self.dropdown_button("group-presets", cx)
                    .label(if f.rule.name.is_empty() {
                        "Choose preset".to_owned()
                    } else {
                        f.rule.name.clone()
                    })
                    .dropdown_menu(move |mut m, _, _| {
                        for (i, r) in presets.clone().into_iter().enumerate() {
                            let owner = owner.clone();
                            let label = if r.name.is_empty() {
                                format!("Group {} · {}", i + 1, r.masks)
                            } else {
                                r.name.clone()
                            };
                            m = m.item(PopupMenuItem::new(label).on_click(move |_, w, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    if let Some(Modal::FileGroup(f)) = &mut this.modal {
                                        f.rule = r.clone();
                                        f.error.clear();
                                        for (field, v) in std::iter::once(&this.dialog_input)
                                            .chain(&f.fields)
                                            .zip([
                                                r.masks.clone(),
                                                r.exclude.clone(),
                                                r.min_bytes
                                                    .map(|n| n.to_string())
                                                    .unwrap_or_default(),
                                                r.max_bytes
                                                    .map(|n| n.to_string())
                                                    .unwrap_or_default(),
                                            ])
                                        {
                                            field.update(cx, |s, cx| s.set_value(v, w, cx));
                                        }
                                        cx.notify()
                                    }
                                });
                            }));
                        }
                        m
                    }),
            )
        } else {
            body = body.child("Define reusable presets in Settings → Sort Groups.")
        }
        body = body
            .child("File masks (blank matches all, separate with ; or ,)")
            .child(Input::new(&self.dialog_input))
            .child("Exclude masks")
            .child(Input::new(&f.fields[0]))
            .child(self.dialog_checkbox(
                "group-case",
                "Match case",
                f.rule.case_sensitive,
                |this, v, _, cx| {
                    if let Some(Modal::FileGroup(f)) = &mut this.modal {
                        f.rule.case_sensitive = v;
                        cx.notify()
                    }
                },
                cx,
            ));
        let mut row = div().flex().flex_wrap().gap_2();
        for (i, label) in ["Type", "Hidden", "Read-only", "Executable"]
            .into_iter()
            .enumerate()
        {
            let options: &'static [&str] = if i == 0 {
                &KINDS
            } else {
                &["any", "yes", "no"]
            };
            let selected = if i == 0 {
                KINDS.iter().position(|k| *k == f.rule.kind).unwrap_or(0)
            } else {
                match f.rule.attrs()[i - 1] {
                    None => 0,
                    Some(true) => 1,
                    Some(false) => 2,
                }
            };
            let owner = cx.weak_entity();
            row = row.child(
                div().child(label).child(
                    self.dropdown_button(("group-option", i), cx)
                        .label(options[selected])
                        .dropdown_menu(move |mut m, _, _| {
                            for (j, &name) in options.iter().enumerate() {
                                let owner = owner.clone();
                                m = m.item(
                                    PopupMenuItem::new(name).checked(j == selected).on_click(
                                        move |_, _, cx| {
                                            let _ = owner.update(cx, |this, cx| {
                                                if let Some(Modal::FileGroup(f)) = &mut this.modal {
                                                    let v = (j != 0).then_some(j == 1);
                                                    match i {
                                                        0 => f.rule.kind = name.into(),
                                                        1 => f.rule.hidden = v,
                                                        2 => f.rule.read_only = v,
                                                        _ => f.rule.executable = v,
                                                    }
                                                    cx.notify()
                                                }
                                            });
                                        },
                                    ),
                                );
                            }
                            m
                        }),
                ),
            );
        }
        body.child(row)
            .child("Minimum bytes")
            .child(Input::new(&f.fields[1]))
            .child("Maximum bytes")
            .child(Input::new(&f.fields[2]))
            .child(div().text_color(self.palette.error).child(f.error.clone()))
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
    #[::core::prelude::v1::test]
    fn workspace_groups_and_numeric_override_share_selection_predicates() {
        let root = tempfile::tempdir().unwrap();
        for name in ["abc11.txt", "abc2.txt", "notes.md", "last.md", "skip.md"] {
            std::fs::write(root.path().join(name), "abc").unwrap()
        }
        let mut entries = crate::model::read_directory(root.path(), true, SortOrder::Name).unwrap();
        let parent = entries.remove(0);
        let mut prefs = crate::vscode::Settings::default();
        let catalog = crate::configuration::Catalog::builtin();
        prefs.configuration.insert(KEYS[0].into(), false.into());
        prefs.project_layers.insert(root.path().into(),serde_json::from_value(serde_json::json!({
 "dotdir.files.numericSort":true,
 "dotdir.files.sortGroups":[{"masks":"notes.*","position":"preset"},{"masks":"*.MD","exclude":"last.*;skip.*","kind":"file","hidden":false,"minBytes":3},{"masks":"*.md","position":"bottom"}]
 })).unwrap());
        let sort = Sorting::load(&catalog, &prefs, Some(root.path()));
        assert!(!sort.groups[1].matches(&parent));
        sort.sort(&mut entries, SortOrder::Name);
        assert_eq!(
            entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["notes.md", "abc2.txt", "abc11.txt", "last.md", "skip.md"]
        );
        Sorting::load(&catalog, &prefs, None).sort(&mut entries, SortOrder::Name);
        assert_eq!(entries[0].name, "abc11.txt");
    }
}
