//! Translate at the worker boundary. The editor always sees the original URI and text.
use super::*;
use dotdir_core::projection::{Document, Provider, Snapshot};

pub(super) type Factory = Arc<dyn Provider>;

pub(super) struct View {
    provider: Factory,
    source_uri: String,
    snapshot: Snapshot,
    map: Result<Document, String>,
    pub text: Rope,
}

fn offset(text: &Rope, p: Position) -> Option<usize> {
    if p.line as usize >= text.lines_len() {
        return None;
    }
    let byte = text.position_to_offset(&editor_position(text, p));
    (wire_position(text, byte) == p).then_some(byte)
}

impl View {
    pub fn new(provider: Factory, uri: String, text: &Rope) -> Result<Self> {
        let path = Url::parse(&uri)?
            .to_file_path()
            .map_err(|_| anyhow!("Expected local projection"))?;
        let snapshot = Snapshot::new(path, text.to_string());
        let mapped = (|| -> Result<Document> {
            let mut outputs = snapshot
                .project(provider.as_ref())
                .map_err(anyhow::Error::msg)?;
            ensure!(
                outputs.len() == 1 && outputs[0].language() == "typescriptreact",
                "Expected one TSX projection"
            );
            Ok(outputs.pop().unwrap())
        })();
        let text = Rope::from(mapped.as_ref().map_or("export {};", |map| map.text()));
        Ok(Self {
            provider,
            source_uri: uri,
            snapshot,
            text,
            map: mapped.map_err(|e| e.to_string()),
        })
    }
    pub fn refresh(&mut self, source: &Rope) -> Result<Value> {
        let next = Self::new(self.provider.clone(), self.source_uri.clone(), source)?;
        let change = incremental_change(&self.text, &next.text)
            .unwrap_or_else(|| json!({"text":next.text.to_string()}));
        *self = next;
        Ok(change)
    }
    fn position(&self, source: &Rope, p: Position) -> Option<Position> {
        let at = offset(source, p)?;
        let spans = self.map.as_ref().ok()?.to_generated(&self.snapshot, at..at);
        Some(wire_position(&self.text, spans.first()?.start))
    }
    fn range(&self, source: &Rope, r: Range) -> Option<Range> {
        let bytes = self.map.as_ref().ok()?.to_source(
            &self.snapshot,
            offset(&self.text, r.start)?..offset(&self.text, r.end)?,
        )?;
        Some(Range::new(
            wire_position(source, bytes.start),
            wire_position(source, bytes.end),
        ))
    }
}

impl TrackedDocument {
    fn map_range(&self, value: &mut Value) -> Option<()> {
        if let Some(view) = &self.view {
            *value = json!(view.range(&self.text, serde_json::from_value(value.clone()).ok()?)?);
        }
        Some(())
    }
    pub fn map_diagnostics(&self, items: &mut Vec<Diagnostic>) {
        if let Some(view) = &self.view {
            if let Err(error) = &view.map {
                *items = vec![Diagnostic {
                    message: format!("Virtual document: {error}"),
                    source: Some("DotDir".into()),
                    ..Default::default()
                }];
                return;
            }
            items.retain_mut(|item| {
                let Some(range) = view.range(&self.text, item.range) else {
                    return false;
                };
                item.range = range;
                item.related_information = None;
                true
            });
        }
    }
    pub fn project_request(&self, method: &str, params: &mut Value) -> Option<()> {
        let Some(view) = &self.view else {
            return Some(());
        };
        if !matches!(
            method,
            "textDocument/definition"
                | "textDocument/typeDefinition"
                | "textDocument/implementation"
                | "textDocument/references"
                | "textDocument/hover"
                | "textDocument/completion"
                | "textDocument/signatureHelp"
        ) {
            return None;
        }
        let p = serde_json::from_value(params["position"].clone()).ok()?;
        params["position"] = json!(view.position(&self.text, p)?);
        params["textDocument"]["uri"] = json!(self.uri);
        Some(())
    }
    fn edit(&self, edit: &mut Value) -> Option<()> {
        if edit.get("range").is_some() {
            self.map_range(&mut edit["range"])
        } else {
            self.map_range(&mut edit["insert"])?;
            self.map_range(&mut edit["replace"])
        }
    }
    fn completion(&self, item: &mut Value) -> Option<()> {
        if let Some(edit) = item.get_mut("textEdit") {
            self.edit(edit)?;
        }
        if let Some(edits) = item
            .get_mut("additionalTextEdits")
            .and_then(Value::as_array_mut)
        {
            for edit in edits {
                self.edit(edit)?;
            }
        }
        // Opaque commands may carry generated offsets.
        item.as_object_mut()?.remove("command");
        Some(())
    }
}

pub(super) fn capabilities(p: &EditorProviders) -> EditorProviders {
    EditorProviders {
        hover: p.hover,
        definition: p.definition,
        completion: p.completion,
        completion_triggers: p.completion_triggers.clone(),
        references: p.references,
        implementation: p.implementation,
        type_definition: p.type_definition,
        signature_help: p.signature_help,
        signature_triggers: p.signature_triggers.clone(),
        signature_retriggers: p.signature_retriggers.clone(),
        ..Default::default()
    }
}

impl Server {
    fn map_location(&self, origin: &TrackedDocument, item: &mut Value) -> Option<()> {
        if let Some(range) = item.get_mut("originSelectionRange") {
            origin.map_range(range)?;
        }
        let link = item.get("targetUri").is_some();
        let key = if link { "targetUri" } else { "uri" };
        let uri = item[key].as_str()?;
        if let Some(target) = self.documents.values().find(|d| d.uri == uri)
            && let Some(view) = &target.view
        {
            item[key] = json!(view.source_uri);
            if link {
                target.map_range(&mut item["targetSelectionRange"])?;
                if target.map_range(&mut item["targetRange"]).is_none() {
                    item["targetRange"] = item["targetSelectionRange"].clone();
                }
            } else {
                target.map_range(&mut item["range"])?;
            }
        }
        Some(())
    }
    pub(super) fn project_reply(
        &self,
        id: u64,
        method: &str,
        epoch: u64,
        mut result: Value,
    ) -> Result<Value> {
        ensure!(
            epoch == self.projection_epoch,
            "Projection changed during request"
        );
        let doc = self.documents.get(&id).context("Projection closed")?;
        if result.is_null() {
            return Ok(result);
        }
        match method {
            "textDocument/hover" => {
                if let Some(r) = result.get_mut("range")
                    && doc.map_range(r).is_none()
                {
                    result.as_object_mut().unwrap().remove("range");
                }
            }
            "textDocument/completion" => {
                if let Some(range) = result.pointer_mut("/itemDefaults/editRange") {
                    let mapped = if range.get("start").is_some() {
                        doc.map_range(range)
                    } else {
                        doc.edit(range)
                    };
                    if mapped.is_none() {
                        return Ok(Value::Null);
                    }
                }
                let list = if result.is_array() {
                    &mut result
                } else {
                    &mut result["items"]
                };
                if let Some(items) = list.as_array_mut() {
                    items.retain_mut(|item| doc.completion(item).is_some());
                }
            }
            "textDocument/signatureHelp" => {}
            _ => {
                if let Some(items) = result.as_array_mut() {
                    items.retain_mut(|item| self.map_location(doc, item).is_some())
                } else if self.map_location(doc, &mut result).is_none() {
                    return Ok(Value::Null);
                }
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dotdir_core::projection::{Output, Span};
    struct Wrapped;
    impl Provider for Wrapped {
        fn project(&self, _: &Path, text: &str) -> std::result::Result<Vec<Output>, String> {
            Ok(vec![Output {
                id: "body".into(),
                language: "typescriptreact".into(),
                text: format!("/*😀*/{text}"),
                spans: vec![Span {
                    source: 0..text.len(),
                    generated: 8..8 + text.len(),
                }],
            }])
        }
    }
    #[test]
    fn translate_edits_and_diagnostics_without_touching_helpers() {
        let text = Rope::from("value");
        let doc = TrackedDocument {
            view: Some(
                View::new(Arc::new(Wrapped), "file:///Page.template".into(), &text).unwrap(),
            ),
            uri: "file:///Page.template.tsx".into(),
            text,
            revision: 1,
            pending: None,
            due: None,
            diagnostic: None,
            ready_deadline: None,
        };
        let range = |a, b| Range::new(Position::new(0, a), Position::new(0, b));
        let mut items = vec![
            Diagnostic {
                range: range(6, 11),
                ..Default::default()
            },
            Diagnostic {
                range: range(0, 2),
                ..Default::default()
            },
        ];
        doc.map_diagnostics(&mut items);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].range, range(0, 5));
        let mut item =
            json!({"textEdit":{"insert":range(6,7),"replace":range(6,11),"newText":"other"}});
        doc.completion(&mut item).unwrap();
        assert_eq!(item["textEdit"]["replace"], json!(range(0, 5)));
        let mut unsafe_item =
            json!({"additionalTextEdits":[{"range":range(0,1),"newText":"import"}]});
        assert!(doc.completion(&mut unsafe_item).is_none());
    }
}
