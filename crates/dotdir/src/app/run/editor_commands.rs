use super::*;

pub(super) fn handles(id: &str) -> bool {
    matches!(
        id,
        "toggle-inlay-hints"
            | "signature-help"
            | "document-symbols"
            | "workspace-symbols"
            | "nativeLanguage.projectStatus"
            | "nativeLanguage.restart"
            | "source.organizeImports"
            | "source.sortImports"
            | "source.removeUnusedImports"
            | "expand-selection"
            | "shrink-selection"
            | "compare-panels"
            | "compare-marked"
            | "compare-saved"
            | "compare-clipboard"
            | "history-browse"
            | "history-enable"
            | "history-disable"
            | "history-clear"
            | "file-history"
            | "workspace-history"
            | "editor.action.commentLine"
            | "editor.action.blockComment"
            | "format-document"
            | "format-selection"
            | "color-presentation"
            | "incoming-calls"
            | "outgoing-calls"
            | "supertypes"
            | "subtypes"
            | "references"
            | "rename-symbol"
            | "implementation"
            | "declaration"
            | "type-definition"
            | "inline-trigger"
            | "inline-next"
            | "inline-previous"
            | "definition"
            | "completions"
    )
}

impl DotDir {
    pub(super) fn run_editor_command(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match id {
            "toggle-inlay-hints" => {
                let enabled = !self.settings.vscode.show_inlay_hints();
                if let Err(error) = self.update_shared_settings(
                    |settings| settings.vscode.set_show_inlay_hints(enabled),
                    cx,
                ) {
                    self.report_error(tr_static!("editor-commands-run-editor-command-could-not-save-inlay-hint-preference"), &error, cx);
                }
                self.update_inlay_hints(window, cx);
            }
            "signature-help" => {
                self.update_signature(true, window, cx);
            }
            "document-symbols" | "workspace-symbols" => {
                self.open_symbols(id == "workspace-symbols", window, cx)
            }
            "nativeLanguage.projectStatus" | "nativeLanguage.restart" => {
                self.native_language_command(id, window, cx)
            }
            "source.organizeImports" | "source.sortImports" | "source.removeUnusedImports" => {
                self.run_native_source_action(id, window, cx)
            }
            "expand-selection" | "shrink-selection" => {
                self.resize_selection(id == "expand-selection", cx)
            }
            "compare-panels" | "compare-marked" | "compare-saved" | "compare-clipboard" => {
                self.compare_command(id, window, cx)
            }
            "history-browse" | "history-enable" | "history-disable" | "history-clear" => {
                self.local_history_command(id, window, cx)
            }
            "file-history" | "workspace-history" => {
                self.open_history(id == "workspace-history", window, cx)
            }
            "editor.action.commentLine" | "editor.action.blockComment" => {
                self.toggle_comment(id == "editor.action.blockComment", window, cx)
            }
            "format-document" | "format-selection" => {
                self.format_active_document(id == "format-selection", None, window, cx)
            }
            "color-presentation" | "incoming-calls" | "outgoing-calls" | "supertypes"
            | "subtypes" => {
                let request = self.id();
                if let Some(origin) = self.active_document() {
                    let doc = &self.documents[&origin];
                    if let Some(buffer) = doc.services.buffers.iter().find(|b| {
                        let p = b.providers.borrow();
                        if id == "color-presentation" {
                            p.document_colors
                        } else if id.ends_with("-calls") {
                            p.call_hierarchy
                        } else {
                            p.type_hierarchy
                        }
                    }) {
                        let editor = doc.input.read(cx);
                        let command = if id == "color-presentation" {
                            "dotdir.colorPresentation".to_owned()
                        } else {
                            format!("dotdir.hierarchy.{id}")
                        };
                        let result = buffer.execute_command(
                            &command,
                            editor.text(),
                            editor.cursor(),
                            editor.cursor(),
                        );
                        self.finish_language_command(
                            request,
                            origin,
                            buffer.session(),
                            command,
                            result,
                            window,
                            cx,
                        );
                    }
                }
            }
            "references" | "rename-symbol" | "implementation" | "declaration"
            | "type-definition" => {
                if let Some(document) = self.active_document() {
                    let editor = self.documents[&document].input.read(cx);
                    let selection = editor.selected_range();
                    let offset = if editor.is_selection_reversed() {
                        selection.start
                    } else {
                        selection.end
                    };
                    let method = match id {
                        "implementation" => "textDocument/implementation",
                        "declaration" => "textDocument/declaration",
                        "type-definition" => "textDocument/typeDefinition",
                        "references" => "textDocument/references",
                        _ => "textDocument/prepareRename",
                    };
                    self.request_symbol(document, offset, method, None, None, window, cx);
                }
            }
            "inline-trigger" | "inline-next" | "inline-previous" => {
                if let Some(doc) = self
                    .active_document()
                    .and_then(|id| self.documents.get(&id))
                {
                    doc.input.update(cx, |s, cx| {
                        s.focus(window, cx);
                        if id == "inline-trigger" {
                            s.trigger_inline(window, cx)
                        } else {
                            s.cycle_inline(id == "inline-previous", window, cx)
                        }
                    });
                }
            }
            "definition" | "completions" => {
                if let Some(doc) = self
                    .active_document()
                    .and_then(|id| self.documents.get(&id))
                {
                    if id == "definition" {
                        doc.input.read(cx).focus_handle(cx).dispatch_action(
                            &GoToDefinition,
                            window,
                            cx,
                        );
                    } else {
                        doc.input
                            .update(cx, |editor, cx| editor.show_completions(window, cx));
                    }
                }
            }
            _ => {}
        }
    }
}
