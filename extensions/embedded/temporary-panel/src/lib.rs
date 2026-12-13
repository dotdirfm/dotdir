//! An ordered set of host file references. Never interpret display paths as files.
pub mod collections;
use dotdir_provider_api::panel::{
    ListingAction, ListingColumn, VirtualPanel,
    references::{Action, Edit, ReferencePanel, Row},
};
use std::collections::HashSet;

pub struct TemporaryPanel;

const ACTIONS: &[(&str, &str, Action)] = &[
    ("save", "Save As…", Action::SaveAs),
    ("open", "Open…", Action::OpenCollection),
    ("reveal", "Reveal original", Action::Reveal),
    ("remove", "Remove references", Action::RemoveReferences),
];

impl ReferencePanel for TemporaryPanel {
    fn schema(&self) -> VirtualPanel {
        VirtualPanel {
            columns: [("Name", 32), ("Kind", 16), ("Original path", 52)]
                .into_iter()
                .map(|(label, width)| ListingColumn {
                    label: label.into(),
                    width,
                    hidden: false,
                })
                .collect(),
            description: "temp://  ·  F5 adds references. Delete removes references only.".into(),
            actions: ACTIONS
                .iter()
                .map(|&(id, label, _)| ListingAction {
                    id: id.into(),
                    label: label.into(),
                    command: None,
                    confirmation: None,
                })
                .collect(),
            rows: vec![],
            default_action: None,
            refresh_interval_ms: None,
            single_selection: false,
        }
    }

    fn action(&self, id: &str) -> Option<Action> {
        ACTIONS.iter().find(|a| a.0 == id).map(|a| a.2)
    }

    fn update(&self, mut current: Vec<Row>, edit: Edit) -> Vec<Row> {
        let entries = match edit {
            Edit::Remove(handles) => {
                current.retain(|row| !handles.contains(&row.handle));
                return current;
            }
            Edit::Add(entries) => entries,
            Edit::Restore(entries) => {
                current.clear();
                entries
            }
        };
        let mut seen: HashSet<_> = current.iter().map(|r| r.handle).collect();
        for entry in entries {
            if !seen.insert(entry.handle) {
                continue;
            }
            let kind = if entry.missing {
                "Missing"
            } else if entry.directory {
                "Folder"
            } else {
                "File"
            };
            current.push(Row {
                handle: entry.handle,
                cells: vec![entry.name, kind.into(), entry.display_path],
            });
        }
        current
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dotdir_provider_api::panel::references::{Entry, Handle};

    fn file(n: usize) -> Entry {
        Entry {
            handle: Handle(n),
            name: "same".into(),
            display_path: format!("/{n}/same"),
            missing: n == 2,
            directory: n == 3,
        }
    }

    #[test]
    fn updates_preserve_order_and_distinguish_identical_names() {
        let p = TemporaryPanel;
        let rows = p.update(vec![], Edit::Add(vec![file(1), file(2), file(1)]));
        let rows = p.update(rows, Edit::Add(vec![file(2), file(3)]));
        assert_eq!(
            rows.iter().map(|r| r.cells[1].as_str()).collect::<Vec<_>>(),
            ["File", "Missing", "Folder"]
        );
        let rows = p.update(rows, Edit::Remove([Handle(2)].into()));
        assert_eq!(
            rows.iter().map(|r| r.handle).collect::<Vec<_>>(),
            [Handle(1), Handle(3)]
        );
        let restored = p.update(rows, Edit::Restore(vec![file(2)]));
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].handle, Handle(2));
    }

    #[test]
    fn every_action_resolves_and_delete_only_forgets_references() {
        let p = TemporaryPanel;
        let schema = p.schema();
        schema.validate().unwrap();
        assert!(schema.actions.iter().all(|a| p.action(&a.id).is_some()));
        assert_eq!(p.action("remove"), Some(Action::RemoveReferences));
        assert_eq!(p.action("delete-permanently"), None);
    }
}
