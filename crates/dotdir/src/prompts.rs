//! One quick-input controller per Node host. A weak reply route ties UI lifetime
//! to its originating host even when a window has several language servers.
use serde::Deserialize;
use serde_json::Value;
use std::sync::{Arc, Weak};

type SendEvent = dyn Fn(Value) + Send + Sync;
#[derive(Clone)]
pub(crate) struct Route {
    send: Weak<SendEvent>,
    pub id: u64,
}
impl Route {
    pub fn matches(&self, other: &Self) -> bool {
        self.id == other.id && self.send.ptr_eq(&other.send)
    }
    pub fn closed(&self) -> bool {
        self.send.strong_count() == 0
    }
    pub fn event(&self, mut event: Value) {
        if let Some(send) = self.send.upgrade() {
            event["id"] = self.id.into();
            send(event);
        }
    }
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Op {
    Show,
    Update,
    Hide,
}

#[derive(Deserialize)]
pub(crate) struct Request {
    pub id: u64,
    pub op: Op,
    pub command: Option<u64>,
    #[serde(default)]
    pub activating: bool,
    #[serde(default)]
    pub fields: Vec<String>,
    pub state: Option<State>,
}

pub(crate) struct Update {
    pub request: Request,
    pub route: Route,
}

#[derive(Default, Deserialize)]
pub(crate) struct Icon {
    pub name: Option<String>,
    pub light: Option<String>,
    pub dark: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct Button {
    pub id: u64,
    pub label: String,
    pub back: bool,
    pub icon: Option<Icon>,
    pub toggled: Option<bool>,
    pub location: Option<u8>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Row {
    pub resource: Option<String>,
    pub id: u64,
    pub label: String,
    pub icon: Option<Icon>,
    pub description: Option<String>,
    pub detail: Option<String>,
    #[serde(default)]
    pub always_show: bool,
    pub separator: bool,
    pub buttons: Vec<Button>,
}

#[derive(Deserialize)]
pub(crate) struct Validation {
    pub severity: u8,
    pub message: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    pub kind: String,
    pub title: Option<String>,
    pub prompt: Option<String>,
    pub placeholder: Option<String>,
    pub step: Option<u32>,
    pub total_steps: Option<u32>,
    pub value: String,
    pub value_selection: Option<[usize; 2]>,
    pub enabled: bool,
    pub busy: bool,
    pub ignore_focus_out: bool,
    #[serde(default)]
    pub password: bool,
    #[serde(default)]
    pub can_select_many: bool,
    #[serde(default)]
    pub match_on_detail: bool,
    #[serde(default)]
    pub match_on_description: bool,
    #[serde(default)]
    pub keep_scroll_position: bool,
    pub active: Vec<u64>,
    pub selected: Vec<u64>,
    pub buttons: Vec<Button>,
    pub validation: Option<Validation>,
    pub rows: Option<Vec<Row>>,
}

pub(crate) struct Host {
    send: Arc<SendEvent>,
    active: Option<(u64, Option<u64>, bool)>,
}
impl Host {
    pub fn new(send: impl Fn(Value) + Send + Sync + 'static) -> Self {
        Self {
            send: Arc::new(send),
            active: None,
        }
    }
    pub fn is_open(&self) -> bool {
        self.active.is_some()
    }
    pub fn waiting(&self, command: u64) -> bool {
        self.active
            .is_some_and(|(_, owner, _)| owner == Some(command))
    }
    pub fn activating(&self) -> bool {
        self.active.is_some_and(|(_, _, active)| active)
    }
    pub fn receive(&mut self, request: Request) -> Option<Update> {
        match request.op {
            Op::Show => self.active = Some((request.id, request.command, request.activating)),
            _ if !self.active.is_some_and(|(id, _, _)| id == request.id) => return None,
            Op::Hide => self.active = None,
            Op::Update => {}
        }
        Some(Update {
            route: Route {
                send: Arc::downgrade(&self.send),
                id: request.id,
            },
            request,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{Op, Update};
    use serde_json::json;
    #[test]
    fn replaced_prompt_and_disconnected_host_reject_stale_events() {
        let (send, recv) = std::sync::mpsc::channel();
        let mut host = super::Host::new(move |event| {
            let _ = send.send(event);
        });
        let request =
            |op, id| serde_json::from_value(json!({"op":op,"id":id,"command":8})).unwrap();
        let first = host.receive(request("show", 1)).unwrap().route;
        let second = host.receive(request("show", 2)).unwrap().route;
        assert!(!first.matches(&second));
        assert!(host.receive(request("hide", 1)).is_none());
        assert!(host.waiting(8));
        second.event(json!({"kind":"accept"}));
        assert_eq!(recv.try_recv().unwrap(), json!({"id":2,"kind":"accept"}));
        host.receive(request("hide", 2)).unwrap();
        assert!(!host.waiting(8));
        drop(host);
        assert!(second.closed());
    }

    pub fn answer(update: Update) {
        let Update { request, route } = update;
        let Some(state) = request.state else { return };
        let fire = |event| route.event(event);
        let rows = state.rows.as_deref().unwrap_or_default();
        match state.title.as_deref() {
            Some("Validate") => {
                assert!(state.password);
                if let Some(message) = state.validation {
                    if message.message == "Try again" {
                        fire(json!({"kind":"accept"}));
                        fire(json!({"kind":"value","value":"slow"}));
                        fire(json!({"kind":"value","value":"ok"}));
                    } else {
                        assert_eq!(message.message, "Allowed");
                        fire(json!({"kind":"accept"}));
                    }
                }
            }
            Some("Choose many") if rows.len() == 2 => {
                assert_eq!(state.selected, [rows[0].id]);
                fire(json!({"kind":"active","ids":[rows[1].id]}));
                fire(json!({"kind":"selection","ids":[rows[0].id,rows[1].id]}));
                fire(json!({"kind":"accept"}));
            }
            Some("String") if rows.len() == 2 => {
                fire(json!({"kind":"selection","ids":[rows[1].id]}));
                fire(json!({"kind":"accept"}));
            }
            Some("Dynamic") if request.op == Op::Show => {
                fire(json!({"kind":"value","value":"find"}))
            }
            Some("Dynamic") if rows.len() == 1 => {
                fire(json!({"kind":"button","item":rows[0].id,"button":rows[0].buttons[0].id}));
                fire(json!({"kind":"button","button":state.buttons[0].id}));
                fire(json!({"kind":"selection","ids":[rows[0].id]}));
                fire(json!({"kind":"accept"}));
            }
            Some("Reusable") => fire(json!({"kind":"accept"})),
            Some("Dismiss") => fire(json!({"kind":"hide"})),
            _ => {}
        }
    }
}
