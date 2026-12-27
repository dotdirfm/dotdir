//! Native providers choose their language, project and launcher. The session
//! owns the standard LSP handshake regardless of how the executable is packaged.
use super::*;

pub(crate) struct Registration<'a> {
    pub id: &'a str,
    pub restricted_mode: bool,
    pub projected: bool,
}

impl LanguageServers {
    pub(super) fn attach_bundled(
        &mut self,
        provider: Registration<'_>,
        partition: Option<&str>,
        project: Project,
        id: u64,
        path: &Path,
        text: Rope,
        language: &str,
        launch: impl FnOnce() -> Launch,
    ) -> Option<Rc<Buffer>> {
        if !project.trusted && !provider.restricted_mode {
            return None;
        }
        let uri = file_uri(path)?;
        // A profile schema has different initialization options from project JSON.
        let projection = provider
            .projected
            .then(|| self.projections.get(path.extension()?.to_str()?).cloned())
            .flatten();
        if projection.is_some()
            && PathBuf::from(format!("{}.tsx", path.display()))
                .try_exists()
                .unwrap_or(true)
        {
            return None;
        }
        let partition = if projection.is_some() {
            Some(format!("{}.projected", provider.id))
        } else {
            partition.map(str::to_owned)
        };
        let key = sessions::Provider::Native {
            id: provider.id.into(),
            partition,
        };
        let launch = launch();
        if let Some((pool, inventory)) = &self.native_pool
            && launch.protocol == Protocol::Standard
        {
            self.sessions.expire(Instant::now());
            let options =
                serde_json::to_string(&(&launch.name, &launch.options, &launch.uri_aliases))
                    .ok()?;
            let session = pool.acquire(
                key.clone(),
                project.clone(),
                *inventory,
                options,
                |session, notify| {
                    Connection::start(
                        session,
                        provider.id.into(),
                        launch,
                        project.clone(),
                        None,
                        self.logs.clone(),
                        notify,
                    )
                },
            );
            let buffer = session.open(id, uri, text, language, projection, self.notify.clone())?;
            self.sessions.track(key, project, session);
            return Some(buffer);
        }
        let connection = self.sessions.connect(key, project, |session, project| {
            Connection::start(
                session,
                provider.id.into(),
                launch,
                project.clone(),
                None,
                self.logs.clone(),
                self.notify.clone(),
            )
        });
        Buffer::open_with_provider(id, uri, text, language, connection.clone(), projection).ok()
    }
}

pub(super) trait StandardProviders {
    fn normalize_completion(&self, params: &mut Value);
    fn standard(capabilities: &Value) -> Self;
    fn negotiate_semantics(&mut self, provider: &Value);
}
impl StandardProviders for EditorProviders {
    fn negotiate_semantics(&mut self, provider: &Value) {
        let supported = |key: &str| provider[key] == true || provider[key].is_object();
        let mode = if supported("range") {
            SemanticMode::Range
        } else if supported("full") {
            SemanticMode::Full
        } else {
            return;
        };
        if let Ok(legend) =
            serde_json::from_value::<lsp_types::SemanticTokensLegend>(provider["legend"].clone())
            && !legend.token_types.is_empty()
        {
            self.semantic_tokens = Some(mode);
            self.semantic_legend = Some(Arc::new(legend));
        }
    }

    fn normalize_completion(&self, params: &mut Value) {
        let Some(context) = params.get_mut("context") else {
            return;
        };
        let kind = lsp_types::CompletionTriggerKind::TRIGGER_CHARACTER;
        if context["triggerKind"] == json!(kind)
            && !self
                .completion_triggers
                .iter()
                .any(|ch| context["triggerCharacter"] == *ch)
        {
            // Identifier typing is an ordinary completion. tsrs aborts on unknown triggers.
            *context = json!({"triggerKind":lsp_types::CompletionTriggerKind::INVOKED});
        }
    }

    fn standard(capabilities: &Value) -> Self {
        let supports = |key: &str| capabilities[key].is_object() || capabilities[key] == true;
        let signatures = &capabilities["signatureHelpProvider"];

        let mut providers = EditorProviders {
            supported_code_action: capabilities["codeActionProvider"]["codeActionKinds"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" "),
            document_symbols: supports("documentSymbolProvider"),
            workspace_symbols: supports("workspaceSymbolProvider"),
            linked_editing: supports("linkedEditingRangeProvider"),
            on_type_triggers: {
                let format = &capabilities["documentOnTypeFormattingProvider"];
                format["firstTriggerCharacter"]
                    .as_str()
                    .into_iter()
                    .chain(
                        format["moreTriggerCharacter"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str),
                    )
                    .map(str::to_owned)
                    .collect()
            },
            inlay_hints: supports("inlayHintProvider"),
            inlay_resolve: capabilities["inlayHintProvider"]["resolveProvider"] == true,
            rename: supports("renameProvider"),
            signature_help: signatures.is_object(),
            signature_triggers: serde_json::from_value(signatures["triggerCharacters"].clone())
                .unwrap_or_default(),
            signature_retriggers: serde_json::from_value(signatures["retriggerCharacters"].clone())
                .unwrap_or_default(),
            hover: Some(supports("hoverProvider")),
            definition: Some(supports("definitionProvider")),
            completion: Some(supports("completionProvider")),
            completion_triggers: serde_json::from_value(
                capabilities["completionProvider"]["triggerCharacters"].clone(),
            )
            .unwrap_or_default(),
            completion_resolve: capabilities["completionProvider"]["resolveProvider"] == true,
            references: supports("referencesProvider"),
            implementation: supports("implementationProvider"),
            declaration: supports("declarationProvider"),
            type_definition: supports("typeDefinitionProvider"),
            formatting: supports("documentFormattingProvider"),
            range_formatting: supports("documentRangeFormattingProvider"),
            ..Default::default()
        };
        providers.negotiate_semantics(&capabilities["semanticTokensProvider"]);
        providers
    }
}

#[cfg(test)]
mod tests {
    use super::{EditorProviders, LanguageServers, Project, Registration, Rope, StandardProviders};
    use serde_json::json;
    #[test]
    fn restricted_projects_never_construct_trusted_launchers() {
        let root = tempfile::tempdir().unwrap();
        let mut servers = LanguageServers::new(root.path().into(), Default::default(), |_| {});
        let project = Project {
            root: root.path().into(),
            trusted: false,
            detached: None,
        };
        assert!(
            servers
                .attach_bundled(
                    Registration {
                        id: "fixture",
                        restricted_mode: false,
                        projected: false,
                    },
                    None,
                    project,
                    1,
                    &root.path().join("test"),
                    Rope::from(""),
                    "fixture",
                    || panic!("restricted launch")
                )
                .is_none()
        );
    }
    #[test]
    fn typing_uses_only_the_receiving_servers_advertised_triggers() {
        let ts =
            EditorProviders::standard(&json!({"completionProvider":{"triggerCharacters":["."]}}));
        for ch in ["a", "n", "y", ":", "."] {
            let mut params = json!({"context":{"triggerKind":2,"triggerCharacter":ch}});
            ts.normalize_completion(&mut params);
            if ch == "." {
                assert_eq!(
                    params["context"],
                    json!({"triggerKind":2,"triggerCharacter":"."})
                );
            } else {
                assert_eq!(params["context"], json!({"triggerKind":1}));
            }
            EditorProviders::default().normalize_completion(&mut params);
            assert_eq!(params["context"], json!({"triggerKind":1}));
        }
        let mut retry = json!({"context":{"triggerKind":3}});
        ts.normalize_completion(&mut retry);
        assert_eq!(retry["context"]["triggerKind"], 3);
    }
    #[test]
    fn completion_resolution_requires_server_support() {
        for enabled in [true, false] {
            let p = EditorProviders::standard(
                &json!({"completionProvider":{"resolveProvider":enabled}}),
            );
            assert_eq!(p.completion, Some(true));
            assert_eq!(p.completion_resolve, enabled);
            assert_eq!(p.definition, Some(false));
        }
    }
}
