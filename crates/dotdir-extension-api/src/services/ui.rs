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
