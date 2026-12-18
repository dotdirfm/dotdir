use super::*;
pub(super) use crate::sorting::KEYS;
use crate::sorting::{Filter, KINDS, Rule, Sorting};
use gpui_kit::component::{
    input::Input,
    menu::{DropdownMenu, PopupMenuItem},
};
pub(super) fn load(
    c: &crate::configuration::Catalog,
    s: &crate::extension_adapter::Settings,
    root: Option<&Path>,
) -> Sorting {
    let get = |k| c.runtime_value(k, s, root, None, false);
    let numeric = get(KEYS[0]).and_then(|v| v.as_bool()).unwrap_or(true);
    Sorting::from_settings(numeric, get(KEYS[1]))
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
        if self.select {
            tr_static!("file-rules-action-select")
        } else {
            tr_static!("file-rules-action-unselect")
        }
    }
}
impl DotDir {
    pub(super) fn open_group(&mut self, select: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.directory(self.active) else {
            return;
        };
        let presets = load(
            &self.config_catalog,
            &self.settings.vscode,
            d.settings_root.as_deref(),
        )
        .into_presets();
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
            for e in d.entries.iter().filter(|e| !e.deleted && filter.matches(e)) {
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
                        tr_static!("file-rules-group-form-choose-preset").to_owned()
                    } else {
                        f.rule.name.clone()
                    })
                    .dropdown_menu(move |mut m, _, _| {
                        for (i, r) in presets.clone().into_iter().enumerate() {
                            let owner = owner.clone();
                            let label = if r.name.is_empty() {
                                crate::tr!(
                                    "file-rules-group-form-group",
                                    number = i + 1,
                                    label = r.masks.to_string()
                                )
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
            body = body.child(tr_static!(
                "file-rules-group-form-define-reusable-presets-in-settings"
            ))
        }
        body = body
            .child(tr_static!(
                "file-rules-group-form-file-masks-blank-matches-all-separate"
            ))
            .child(Input::new(&self.dialog_input))
            .child(tr_static!("file-rules-group-form-exclude-masks"))
            .child(Input::new(&f.fields[0]))
            .child(self.dialog_checkbox(
                "group-case",
                tr_static!("file-rules-group-form-match-case"),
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
        for (i, label) in [
            tr_static!("file-rules-group-form-type"),
            tr_static!("file-rules-group-form-hidden"),
            tr_static!("file-rules-group-form-read-only"),
            tr_static!("file-rules-group-form-executable"),
        ]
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
            .child(tr_static!("file-rules-group-form-minimum-bytes"))
            .child(Input::new(&f.fields[1]))
            .child(tr_static!("file-rules-group-form-maximum-bytes"))
            .child(Input::new(&f.fields[2]))
            .child(div().text_color(self.palette.error).child(f.error.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn workspace_groups_and_numeric_override_share_selection_predicates() {
        let root = tempfile::tempdir().unwrap();
        for name in ["abc11.txt", "abc2.txt", "notes.md", "last.md", "skip.md"] {
            std::fs::write(root.path().join(name), "abc").unwrap()
        }
        let mut entries = crate::model::read_directory(root.path(), true, SortOrder::Name).unwrap();
        let parent = entries.remove(0);
        let mut prefs = crate::extension_adapter::Settings::default();
        let catalog = crate::configuration::Catalog::builtin();
        prefs.configuration.insert(KEYS[0].into(), false.into());
        prefs.project_layers.insert(root.path().into(),serde_json::from_value(serde_json::json!({
 "dotdir.files.numericSort":true,
 "dotdir.files.sortGroups":[{"masks":"notes.*","position":"preset"},{"masks":"*.MD","exclude":"last.*;skip.*","kind":"file","hidden":false,"minBytes":3},{"masks":"*.md","position":"bottom"}]
 })).unwrap());
        let sort = load(&catalog, &prefs, Some(root.path()));
        sort.sort(&mut entries, SortOrder::Name);
        let selection = sort.into_presets().remove(1).compile().unwrap();
        assert!(!selection.matches(&parent));
        assert_eq!(
            entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["notes.md", "abc2.txt", "abc11.txt", "last.md", "skip.md"]
        );
        load(&catalog, &prefs, None).sort(&mut entries, SortOrder::Name);
        assert_eq!(entries[0].name, "abc11.txt");
    }
}
