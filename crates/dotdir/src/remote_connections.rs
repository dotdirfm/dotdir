use crate::{
    app::{DotDir, Modal, read_password},
    archive::Location,
    filesystems::{ProviderPath, credential_namespace},
    native_package::{RemoteField, RemoteProtocol},
    ui::text,
};
use anyhow::{Context as _, Result, ensure};
use dotdir_remote::Profile;
use gpui_kit::{
    component::input::{Input, InputState},
    prelude::FluentBuilder,
    *,
};
use url::Url;

pub(crate) struct ConnectionForm {
    original: Option<Profile>,
    protocol: String,
    descriptor: RemoteProtocol,
    name: Entity<InputState>,
    fields: std::collections::BTreeMap<String, Entity<InputState>>,
    password: Entity<InputState>,
    /// The user accepted sending credentials over an unencrypted connection.
    allow_cleartext: bool,
    aliases: Vec<String>,
}

/// FTP and WebDAV over plain `ftp://` or `http://` send passwords and files
/// readable by anyone on the network path.
fn unencrypted(endpoint: &str) -> bool {
    let endpoint = endpoint.trim().to_ascii_lowercase();
    endpoint.starts_with("ftp://") || endpoint.starts_with("http://")
}

impl ConnectionForm {
    fn new(
        original: Option<Profile>,
        protocol: String,
        descriptor: RemoteProtocol,
        window: &mut Window,
        cx: &mut Context<DotDir>,
    ) -> Self {
        let profile = original.as_ref();
        let mut field =
            |value: &str| cx.new(|cx| InputState::new(window, cx).default_value(value.to_owned()));
        let name = field(profile.map_or("", |p| &p.name));
        let mut fields = std::collections::BTreeMap::new();
        for definition in descriptor.fields.iter().filter(|field| !field.secret) {
            let value = profile.map_or(definition.default.as_str(), |profile| {
                profile.field(&definition.id)
            });
            fields.insert(definition.id.clone(), field(value));
        }
        if protocol == "sftp" && original.is_none() {
            let target = name.clone();
            let task = cx.background_executor().spawn(async move {
                use std::io::Read;
                let mut text = String::new();
                std::fs::File::open(dirs::home_dir()?.join(".ssh/config"))
                    .ok()?
                    .take(1024 * 1024)
                    .read_to_string(&mut text)
                    .ok()?;
                Some(dotdir_remote::ssh::aliases(&text))
            });
            cx.spawn(async move |this, cx| {
                let Some(aliases) = task.await else { return };
                let _ = this.update(cx, |app, cx| {
                    if let Some(Modal::RemoteConnections {
                        form: Some(form), ..
                    }) = &mut app.modal
                        && form.name == target
                    {
                        form.aliases = aliases;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        Self {
            aliases: Vec::new(),
            original,
            protocol,
            descriptor,
            name,
            fields,
            password: cx.new(|cx| InputState::new(window, cx).masked(true)),
            allow_cleartext: false,
        }
    }

    pub fn title(&self) -> &'static str {
        if self.original.is_some() {
            tr_static!("remote-connections-title-edit-connection")
        } else {
            tr_static!("remote-connections-title-new-connection")
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        let input = if self.original.is_some() {
            self.fields.get("endpoint").unwrap_or(&self.name)
        } else {
            &self.name
        };
        input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn value(&self, id: &str, cx: &App) -> String {
        self.fields
            .get(id)
            .map(|field| field.read(cx).value().trim().to_owned())
            .unwrap_or_default()
    }

    fn draft_values(&self, cx: &App) -> std::collections::BTreeMap<String, String> {
        self.fields
            .iter()
            .map(|(id, field)| (id.clone(), field.read(cx).value().to_string()))
            .collect()
    }

    fn profile(&self, cx: &App, new_secret: bool) -> Result<Profile> {
        let name = self.name.read(cx).value().trim().to_owned();
        let mut values = std::collections::BTreeMap::new();
        for definition in self.descriptor.fields.iter().filter(|field| !field.secret) {
            let value = self.value(&definition.id, cx);
            ensure!(
                !definition.required || !value.is_empty(),
                "Enter {}",
                definition.label.trim_end_matches("(optional)").trim()
            );
            if !value.is_empty() {
                values.insert(definition.id.clone(), value);
            }
        }
        let endpoint = values.get("endpoint").map_or("", String::as_str);
        if let Some(definition) = self
            .descriptor
            .fields
            .iter()
            .find(|field| field.id == "endpoint")
            && !endpoint.is_empty()
            && !definition.schemes.is_empty()
        {
            let endpoint_url = Url::parse(endpoint).context("Enter a complete server URL")?;
            ensure!(
                definition
                    .schemes
                    .iter()
                    .any(|scheme| scheme == endpoint_url.scheme())
                    && endpoint_url.host().is_some(),
                "Expected a {} server URL",
                definition
                    .schemes
                    .iter()
                    .map(|scheme| format!("{scheme}://"))
                    .collect::<Vec<_>>()
                    .join(" or ")
            );
            ensure!(
                endpoint_url.username().is_empty()
                    && endpoint_url.password().is_none()
                    && endpoint_url.query().is_none()
                    && endpoint_url.fragment().is_none(),
                "Use the credential fields for sign-in details"
            );
        }
        if let Some(definition) = self.descriptor.fields.iter().find(|field| field.secret)
            && definition.required
            && !new_secret
            && self
                .original
                .as_ref()
                .is_none_or(|old| old.credential_id.is_none())
        {
            anyhow::bail!(
                "Enter {}",
                definition.label.trim_end_matches("(optional)").trim()
            );
        }
        let profile = Profile {
            protocol: self.protocol.clone(),
            name,
            fields: values,
            credential_id: if new_secret {
                Some(Profile::new_credential_id())
            } else {
                self.original
                    .as_ref()
                    .and_then(|old| old.credential_id.clone())
            },
        };
        if let Some(old) = &self.original
            && old.credential_id.is_some()
            && !new_secret
        {
            ensure!(
                profile.fields == old.fields,
                "Re-enter the credential to change the connection"
            );
        }
        profile.validate()?;
        if self.protocol == "sftp" {
            dotdir_remote::ssh::arguments(&profile, None)?;
        }
        Ok(profile)
    }

    fn secret_label(&self, field: &RemoteField) -> String {
        if field.required
            || !self
                .original
                .as_ref()
                .is_some_and(|old| old.credential_id.is_some())
        {
            field.label.clone()
        } else {
            crate::tr!(
                "remote-connections-secret-label-new-optional",
                field = field.label.to_lowercase().to_string()
            )
        }
    }
}

fn location(profile: &Profile) -> Location {
    Location::Provider(ProviderPath::root(&profile.protocol).child(profile.name.clone()))
}

impl DotDir {
    pub(crate) fn open_ssh_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.offer_ssh_update(window, cx) {
            return;
        }
        let Some(descriptor) = self.remote_protocols.get("sftp").cloned() else {
            return;
        };
        let form = ConnectionForm::new(None, "sftp".into(), descriptor, window, cx);
        self.show_modal(
            Modal::RemoteConnections {
                form: Some(Box::new(form)),
                busy: false,
            },
            window,
            cx,
        );
    }
    pub(crate) fn open_remote_connections(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_modal(
            Modal::RemoteConnections {
                form: None,
                busy: false,
            },
            window,
            cx,
        );
    }

    fn edit_remote_connection(
        &mut self,
        original: Option<Profile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let protocol = original
            .as_ref()
            .map(|profile| profile.protocol.clone())
            .or_else(|| self.remote_protocols.keys().next().cloned());
        let Some(protocol) = protocol else {
            self.report_error(
                tr_static!("remote-connections-edit-remote-connection-remote-connection"),
                &anyhow::anyhow!("Install and enable Remote Connections in F11 → .dir"),
                cx,
            );
            return;
        };
        let Some(descriptor) = self.remote_protocols.get(&protocol).cloned() else {
            self.report_error(
                tr_static!("remote-connections-edit-remote-connection-remote-connection"),
                &anyhow::anyhow!("No installed provider supports {protocol} connections"),
                cx,
            );
            return;
        };
        let form = ConnectionForm::new(original, protocol, descriptor, window, cx);
        self.show_modal(
            Modal::RemoteConnections {
                form: Some(Box::new(form)),
                busy: false,
            },
            window,
            cx,
        );
    }

    fn change_remote_protocol(
        &mut self,
        protocol: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(descriptor) = self.remote_protocols.get(&protocol).cloned() else {
            return;
        };
        let Some(Modal::RemoteConnections {
            form: Some(form),
            busy: false,
        }) = &mut self.modal
        else {
            return;
        };
        let name = form.name.read(cx).value().to_owned();
        let values = form.draft_values(cx);
        let password = form.password.read(cx).value().to_owned();
        let allow_cleartext = form.allow_cleartext;
        let mut next = ConnectionForm::new(None, protocol, descriptor, window, cx);
        next.name
            .update(cx, |input, cx| input.set_value(name, window, cx));
        for (id, value) in values {
            if let Some(field) = next.fields.get(&id) {
                field.update(cx, |input, cx| input.set_value(&value, window, cx));
            }
        }
        next.password
            .update(cx, |input, cx| input.set_value(password, window, cx));
        next.allow_cleartext = allow_cleartext;
        **form = next;
        cx.notify();
    }

    fn connect_remote(&mut self, profile: &Profile, window: &mut Window, cx: &mut Context<Self>) {
        if profile.protocol == "sftp" && self.offer_ssh_update(window, cx) {
            return;
        }
        self.close_modal(window, cx);
        self.open_panel_location(self.active, location(profile), false, window, cx);
    }

    pub(crate) fn save_remote_connection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(&self.modal, Some(Modal::RemoteConnections { form: Some(form), busy: false }) if form.protocol == "sftp")
            && self.offer_ssh_update(window, cx)
        {
            return;
        }
        let Some(Modal::RemoteConnections {
            form: Some(form),
            busy,
        }) = &mut self.modal
        else {
            return;
        };
        if *busy {
            return;
        }
        let secret = read_password(form.password.read(cx));
        let new_credential = !secret.is_empty();
        let original = form.original.clone();
        let endpoint = form.value("endpoint", cx);
        let user = form.value("user", cx);
        let cleartext_allowed = form.allow_cleartext;
        let existing_name = form.original.is_some();
        let profile = match form
            .profile(cx, new_credential)
            .and_then(|profile| {
                ensure!(
                    existing_name
                        || !self
                            .settings
                            .remote_connections
                            .iter()
                            .any(|saved| saved.protocol == profile.protocol
                                && saved.name == profile.name),
                    "A connection with that name already exists"
                );
                ensure!(
                    !unencrypted(&endpoint) || user.is_empty() || cleartext_allowed,
                    "This connection is not encrypted. Use ftps:// or https://, or confirm that the password may be sent without encryption"
                );
                Ok(profile)
            })
        {
            Ok(profile) => profile,
            Err(error) => {
                self.report_error(tr_static!("remote-connections-save-remote-connection-remote-connection"), &error, cx);
                return;
            }
        };

        *busy = true;
        let namespace = credential_namespace(&self.settings_path);
        cx.spawn_in(window, async move |this, cx| {
            let (profile, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = if secret.is_empty() {
                        Ok(())
                    } else {
                        std::str::from_utf8(&secret)
                            .map_err(anyhow::Error::from)
                            .and_then(|secret| profile.save_secret(&namespace, secret))
                    };
                    (profile, result)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(Modal::RemoteConnections { busy, .. }) = &mut this.modal {
                    *busy = false;
                }
                let saved_credential = new_credential && result.is_ok();
                let result = result.and_then(|_| {
                    this.update_shared_settings(
                        |settings| {
                            settings.remote_connections.retain(|saved| {
                                saved.protocol != profile.protocol || saved.name != profile.name
                            });
                            settings.remote_connections.push(profile.clone());
                        },
                        cx,
                    )
                });
                match result {
                    Ok(()) => {
                        if let Some(old) = original
                            && (new_credential || (old.protocol == "sftp" && ["host","user","port"].iter().any(|id|old.field(id)!=profile.field(id))))
                        {
                            this.remove_remote_credential(old, cx);
                        }
                        this.connect_remote(&profile, window, cx);
                    }
                    Err(error) => {
                        if saved_credential {
                            this.remove_remote_credential(profile, cx);
                        }
                        this.report_error(tr_static!("remote-connections-save-remote-connection-could-not-save-connection"), &error, cx);
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn remove_remote_connection(
        &mut self,
        profile: Profile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Modal::RemoteConnections { busy, .. }) = &mut self.modal else {
            return;
        };
        if *busy {
            return;
        }
        if let Err(error) = self.update_shared_settings(
            |settings| {
                settings.remote_connections.retain(|saved| {
                    saved.protocol != profile.protocol || saved.name != profile.name
                });
            },
            cx,
        ) {
            self.report_error(
                tr_static!(
                    "remote-connections-remove-remote-connection-could-not-remove-connection"
                ),
                &error,
                cx,
            );
            return;
        }
        self.open_remote_connections(window, cx);
        self.remove_remote_credential(profile, cx);
    }

    fn remove_remote_credential(&self, profile: Profile, cx: &mut Context<Self>) {
        if profile.credential_id.is_some() || profile.protocol == "sftp" {
            let namespace = credential_namespace(&self.settings_path);
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        if profile.protocol == "sftp" {
                            dotdir_remote::askpass::forget(&namespace, &profile)
                        } else {
                            profile.remove_secret(&namespace)
                        }
                    })
                    .await;
                if let Err(error) = result {
                    let _ = this.update(cx, |this, cx| {
                        this.report_error(tr_static!("remote-connections-remove-remote-credential-could-not-remove-saved-credential"), &error, cx);
                    });
                }
            })
            .detach();
        }
    }

    pub(crate) fn render_remote_connections(
        &self,
        footer: &mut Option<Div>,
        form: Option<&ConnectionForm>,
        busy: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let form_layout = || div().flex().flex_col().gap(px(10.));
        let Some(form) = form else {
            let mut view = form_layout();
            if !self.has_remote_provider() {
                view=view.child(tr_static!("remote-connections-render-remote-connections-install-and-enable-remote-connections-in"));
            }
            for (index, profile) in self.settings.remote_connections.iter().enumerate() {
                if !self.remote_protocols.contains_key(&profile.protocol) {
                    view = view.child(
                        text(crate::tr!(
                            "remote-connections-render-remote-connections-provider-unavailable",
                            name = (location(profile).display()).to_string()
                        ))
                        .text_color(self.palette.muted),
                    );
                    continue;
                }
                let connect = profile.clone();
                let edit = profile.clone();
                view = view.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(text(location(profile).display())),
                        )
                        .child(self.button(
                            ("connect-remote", index),
                            tr_static!("remote-connections-render-remote-connections-connect"),
                            move |this, window, cx| {
                                this.connect_remote(&connect, window, cx);
                            },
                            cx,
                        ))
                        .child(self.button(
                            ("edit-remote", index),
                            tr_static!("remote-connections-render-remote-connections-edit"),
                            move |this, window, cx| {
                                this.edit_remote_connection(Some(edit.clone()), window, cx);
                            },
                            cx,
                        )),
                );
            }
            *footer = self.has_remote_provider().then(|| {
                div().child(self.button(
                    "new-remote",
                    tr_static!("remote-connections-render-remote-connections-new-connection"),
                    |this, window, cx| {
                        this.edit_remote_connection(None, window, cx);
                    },
                    cx,
                ))
            });
            return view.into_any_element();
        };

        let p = self.palette;
        for label in [
            tr_static!("remote-connections-render-remote-connections-connection-name"),
            tr_static!("remote-connections-render-remote-connections-remove-connection"),
            tr_static!("remote-connections-render-remote-connections-back"),
            tr_static!("remote-connections-render-remote-connections-save-and-connect"),
        ] {
            self.mnemonics.reserve(label);
        }
        for protocol in self.remote_protocols.values() {
            self.mnemonics.reserve(protocol.label.clone());
            for field in &protocol.fields {
                self.mnemonics.reserve(field.label.clone());
            }
        }
        let mut view = form_layout();
        if form.original.is_none() {
            let mut choices = div().flex().flex_wrap().gap(px(8.));
            for (scheme, descriptor) in &self.remote_protocols {
                choices = choices.child(
                    self.button(
                        format!("remote-protocol-{scheme}"),
                        descriptor.label.clone(),
                        {
                            let scheme = scheme.clone();
                            move |this, window, cx| {
                                this.change_remote_protocol(scheme.clone(), window, cx);
                            }
                        },
                        cx,
                    )
                    .when(form.protocol == *scheme, |button| {
                        button.border_color(p.accent)
                    }),
                );
            }
            view = view.child(choices);
        }
        let field = |label: &str, state: &Entity<InputState>| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(if busy {
                    text(label).text_color(p.muted).into_any_element()
                } else {
                    self.input_label(label, state, cx)
                        .text_color(p.muted)
                        .into_any_element()
                })
                .child(Input::new(state).aria_label(label).disabled(busy))
        };
        if let Some(old) = &form.original {
            view = view.child(text(location(old).display()).text_color(p.muted));
        } else {
            view = view.child(field(
                tr_static!("remote-connections-render-remote-connections-connection-name"),
                &form.name,
            ));
        }
        for definition in &form.descriptor.fields {
            if definition.secret {
                let label = form.secret_label(definition);
                view = view.child(field(&label, &form.password));
                continue;
            }
            let Some(state) = form.fields.get(&definition.id) else {
                continue;
            };
            view = view.child(field(&definition.label, state));
            if definition.id == "host" && !busy && !form.aliases.is_empty() {
                let mut aliases = div().flex().flex_wrap().gap_1();
                for (i, host) in form.aliases.iter().take(16).enumerate() {
                    let host = host.clone();
                    let input = state.clone();
                    let name = form.name.clone();
                    aliases = aliases.child(self.button(
                        ("ssh-alias", i),
                        host.clone(),
                        move |_, w, cx| {
                            input.update(cx, |s, cx| s.set_value(host.clone(), w, cx));
                            if name.read(cx).value().is_empty() {
                                name.update(cx, |s, cx| s.set_value(host.clone(), w, cx));
                            }
                        },
                        cx,
                    ));
                }
                view = view.child(aliases);
            }
            if definition.id == "endpoint" && unencrypted(&state.read(cx).value()) {
                view = view
                    .child(
                        text(
                            tr_static!("remote-connections-render-remote-connections-not-encrypted-anyone-on-the-network"),
                        )
                        .text_color(p.error)
                        .text_size(px(12.)),
                    )
                    .child(self.dialog_checkbox(
                        "allow-cleartext",
                        tr_static!("remote-connections-render-remote-connections-send-the-password-without-encryption"),
                        form.allow_cleartext,
                        |this, checked, _, cx| {
                            if let Some(Modal::RemoteConnections {
                                form: Some(form), ..
                            }) = &mut this.modal
                            {
                                form.allow_cleartext = checked;
                            }
                            cx.notify();
                        },
                        cx,
                    ));
            }
        }
        let mut buttons = div().flex().items_center().justify_end().gap(px(8.));
        if let Some(original) = &form.original {
            let profile = original.clone();
            buttons = buttons.child(div().mr_auto().child(self.button(
                "remove-remote",
                tr_static!("remote-connections-render-remote-connections-remove-connection"),
                move |this, window, cx| {
                    this.remove_remote_connection(profile.clone(), window, cx);
                },
                cx,
            )));
        }
        if busy {
            buttons = buttons.child(
                text(tr_static!(
                    "remote-connections-render-remote-connections-saving"
                ))
                .text_color(p.muted),
            );
        } else {
            buttons = buttons
                .child(self.button(
                    "back-remote",
                    tr_static!("remote-connections-render-remote-connections-back"),
                    |this, window, cx| this.open_remote_connections(window, cx),
                    cx,
                ))
                .child(self.primary_button(
                    "save-remote",
                    tr_static!("remote-connections-render-remote-connections-save-and-connect"),
                    |this, window, cx| this.save_remote_connection(window, cx),
                    cx,
                ));
        }
        *footer = Some(buttons);
        view.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::unencrypted;

    #[test]
    fn plain_ftp_and_http_are_unencrypted() {
        assert!(unencrypted("ftp://files.example"));
        assert!(unencrypted(" HTTP://dav.example/"));
        assert!(!unencrypted("ftps://files.example"));
        assert!(!unencrypted("https://dav.example"));
        assert!(!unencrypted("smb://nas"));
    }
}
