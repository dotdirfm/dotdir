use serde::{Deserialize, Serialize};
#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum OutputAction {
    Create {
        name: String,
        owner: String,
    },
    Append {
        text: String,
    },
    Replace {
        text: String,
    },
    Show {
        #[serde(rename = "preserveFocus")]
        preserve_focus: bool,
    },
    Hide,
    Dispose,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MarketAction {
    Search,
    Open,
    Install,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Report {
    pub message: String,
    pub percent: Option<f32>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Progress {
    Begin {
        id: u64,
        title: String,
        notification: bool,
        cancellable: bool,
        command: Option<u64>,
        activating: bool,
    },
    Report {
        id: u64,
        #[serde(flatten)]
        report: Report,
    },
    End {
        id: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TerminalAction {
    Providers,
    Links,
    Environment,
    Create,
    PtyWrite,
    PtyName,
    PtyExit,
    Show,
    Hide,
    Send,
    Dispose,
}

#[test]
fn controls_keep_the_wire_spelling_and_reject_unknown_operations() {
    use serde_json::{from_value, json, to_value};
    assert_eq!(to_value(TerminalAction::PtyExit).unwrap(), json!("ptyExit"));
    assert!(from_value::<TerminalAction>(json!("unknown")).is_err());
    let request = json!({"kind":"report","id":7,"message":"Loading","percent":45.0});
    assert_eq!(
        to_value(from_value::<Progress>(request.clone()).unwrap()).unwrap(),
        request
    );
    assert_eq!(
        to_value(OutputAction::Dispose).unwrap(),
        json!({"action":"dispose"})
    );
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub enum GuestWindow {
    OpenTerminal {
        name: String,
        placement: TerminalPlacement,
    },
    Status {
        handle: u64,
        text: Option<String>,
        tooltip: String,
    },
    Progress {
        request: Progress,
    },
    Notify {
        message: String,
        severity: Level,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Info,
    Warning,
    Error,
}

impl GuestWindow {
    pub fn validate(&self) -> anyhow::Result<()> {
        let valid = match self {
            Self::Status {
                handle,
                text,
                tooltip,
            } => {
                *handle > 0
                    && text
                        .as_ref()
                        .is_none_or(|s| s.len() <= 256 && !s.contains(['\n', '\r']))
                    && tooltip.len() <= 4096
            }
            Self::OpenTerminal { name, .. } => {
                !name.trim().is_empty() && name.len() <= 128 && !name.chars().any(char::is_control)
            }
            Self::Notify { message, .. } => !message.trim().is_empty() && message.len() <= 8192,
            Self::Progress { request } => match request {
                Progress::Begin {
                    id,
                    title,
                    activating,
                    command,
                    ..
                } => {
                    *id > 0
                        && !title.trim().is_empty()
                        && title.len() <= 256
                        && !activating
                        && command.is_none()
                }
                Progress::Report { id, report } => {
                    *id > 0
                        && report.message.len() <= 1024
                        && report.percent.is_none_or(|p| (0.0..=100.0).contains(&p))
                }
                Progress::End { id } => *id > 0,
            },
        };
        anyhow::ensure!(valid, "Invalid window request");
        Ok(())
    }
}

/// Placement is resolved by the desktop so requests follow the current pane.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "location", rename_all = "camelCase", deny_unknown_fields)]
pub enum TerminalPlacement {
    #[default]
    Panel,
    Editor {
        column: Option<i32>,
        #[serde(default, rename = "preserveFocus")]
        preserve_focus: bool,
    },
}

impl TerminalPlacement {
    pub fn editor_pane(self, active: usize) -> Option<usize> {
        let Self::Editor { column, .. } = self else {
            return None;
        };
        Some(match column {
            Some(1) => 0,
            Some(2..=9) => 1,
            Some(-2) => 1 - active,
            _ => active,
        })
    }
}

#[test]
fn terminal_placement_resolves_two_panes_and_preserves_focus() {
    use serde_json::json;
    assert_eq!(TerminalPlacement::Panel.editor_pane(1), None);
    for (column, active, expected) in [
        (1, 1, 0),
        (2, 0, 1),
        (9, 0, 1),
        (-1, 1, 1),
        (-2, 1, 0),
        (-2, 0, 1),
    ] {
        let value = json!({"location":"editor","column":column,"preserveFocus":true});
        let placement = serde_json::from_value::<TerminalPlacement>(value.clone()).unwrap();
        assert_eq!(placement.editor_pane(active), Some(expected));
        assert_eq!(serde_json::to_value(placement).unwrap(), value);
    }
}

#[test]
fn guest_terminal_rejects_control_codes_and_custom_launch_options() {
    use serde_json::json;
    let mut request =
        json!({"action":"openTerminal","name":"\u{001b}[0m","placement":{"location":"editor"}});
    assert!(
        serde_json::from_value::<GuestWindow>(request.clone())
            .unwrap()
            .validate()
            .is_err()
    );
    request["name"] = json!("Shell");
    request["shell"] = json!("/tmp/untrusted");
    assert!(serde_json::from_value::<GuestWindow>(request).is_err());
}
