//! Interpret panel command IDs once, before applying layout or selection rules.
use crate::model::{Motion, Presentation, SortOrder};

pub(crate) const SORTS: [(&str, &str, SortOrder); 4] = [
    ("Name", "sort-name", SortOrder::Name),
    ("Extension", "sort-extension", SortOrder::Extension),
    ("Size", "sort-size", SortOrder::Size),
    ("Modified", "sort-date", SortOrder::Modified),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PanelCommand {
    Move(Motion),
    Extend(Motion),
    View(Presentation),
    ToggleBrief,
    Sort(SortOrder),
    Mark,
    MarkNext,
    SelectGroup,
    UnselectGroup,
    SelectAll,
}

impl PanelCommand {
    pub fn parse(id: &str) -> Option<Self> {
        Some(match id {
            "brief" => Self::ToggleBrief,
            "view-brief" => Self::View(Presentation::Brief),
            "view-icons" => Self::View(Presentation::Icons),
            "view-details" => Self::View(Presentation::Details),
            "view-columns" => Self::View(Presentation::Columns),
            "mark" => Self::Mark,
            "mark-next" => Self::MarkNext,
            "select-group" => Self::SelectGroup,
            "unselect-group" => Self::UnselectGroup,
            "select-all" => Self::SelectAll,
            _ if id.starts_with("sort-") => {
                Self::Sort(SORTS.iter().find(|(_, key, _)| *key == id)?.2)
            }
            _ => match id.strip_prefix("mark-") {
                Some(direction) => Self::Extend(motion(direction)?),
                None => Self::Move(motion(id)?),
            },
        })
    }

    pub fn extends_selection(self) -> bool {
        matches!(self, Self::Extend(_))
    }

    pub fn in_palette(self) -> bool {
        match self {
            Self::Move(direction) => matches!(direction, Motion::PageUp | Motion::PageDown),
            Self::Extend(_) => false,
            _ => true,
        }
    }
}

fn motion(id: &str) -> Option<Motion> {
    Some(match id {
        "up" => Motion::Up,
        "down" => Motion::Down,
        "left" => Motion::Left,
        "right" => Motion::Right,
        "first" => Motion::First,
        "last" => Motion::Last,
        "page-up" => Motion::PageUp,
        "page-down" => Motion::PageDown,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::COMMANDS;

    #[test]
    fn registered_movements_have_distinct_selection_commands() {
        for id in [
            "up",
            "down",
            "left",
            "right",
            "first",
            "last",
            "page-up",
            "page-down",
        ] {
            let mark = format!("mark-{id}");
            let Some(PanelCommand::Move(direction)) = PanelCommand::parse(id) else {
                panic!("{id}")
            };
            let selection = PanelCommand::parse(&mark).unwrap();
            assert_eq!(selection, PanelCommand::Extend(direction));
            assert!(!selection.in_palette());
            assert!(COMMANDS.iter().any(|c| c.id == id));
            assert!(COMMANDS.iter().any(|c| c.id == mark));
        }
        assert!(
            !PanelCommand::parse("mark-next")
                .unwrap()
                .extends_selection()
        );
        assert_eq!(PanelCommand::parse("mark-select-all"), None);
        assert_eq!(PanelCommand::parse("vscode:up"), None);
    }

    #[test]
    fn toolbar_sorts_are_registered_and_round_trip() {
        for (_, id, order) in SORTS {
            assert!(COMMANDS.iter().any(|c| c.id == id));
            assert_eq!(PanelCommand::parse(id), Some(PanelCommand::Sort(order)));
        }
    }
}
