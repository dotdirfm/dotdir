use super::*;
use crate::display_name::display_name;

pub(in crate::app::symbol_commands) struct Page {
    pub name: String,
    pub hunks: Vec<String>,
}

fn excerpt(text: &str) -> String {
    let escaped = display_name(text);
    let mut chars = escaped.chars();
    let mut label: String = chars.by_ref().take(120).collect();
    if chars.next().is_some() {
        label.push('…')
    }
    label
}

pub(in crate::app::symbol_commands) fn pages(
    changes: &[WorkspaceChange],
    open: &[super::super::background::Open],
) -> Result<Vec<Page>> {
    let mut paths = Paths::default();
    let mut pages = Vec::new();
    for change in changes {
        match change {
            WorkspaceChange::Text(file) => {
                let path = lsp::uri_to_path(&file.uri).context("Expected local target")?;
                let mut text = paths.text(&path, open)?;
                let source = Rope::from(text.as_str());
                let batch = file.prepare(&source)?;
                let mut hunks = Vec::new();
                for e in &file.edits {
                    let from = dotdir_editor_core::offset_at(&source, e.range.start)
                        .context("Invalid start")?;
                    let to = dotdir_editor_core::offset_at(&source, e.range.end)
                        .context("Invalid end")?;
                    let old = text.get(from..to).context("Invalid edit")?;
                    hunks.push(format!(
                        "{}:{}\n− {}\n+ {}",
                        e.range.start.line + 1,
                        e.range.start.character + 1,
                        excerpt(old),
                        excerpt(&e.new_text)
                    ));
                }
                text.replace_range(batch.range, &batch.text);
                pages.push(Page {
                    name: display_name(&path.to_string_lossy()).into_owned(),
                    hunks,
                });
                paths.0.push((path, Effect::Edited(text)));
            }
            WorkspaceChange::Resource(edit) => {
                paths.check(edit, open)?;
                let name = match edit {
                    ResourceEdit::Create { uri, .. } => format!("+ {}", uri.as_str()),
                    ResourceEdit::Delete { uri, .. } => format!("− {}", uri.as_str()),
                    ResourceEdit::Rename { uri, new_uri, .. } => {
                        format!("{} → {}", uri.as_str(), new_uri.as_str())
                    }
                };
                pages.push(Page {
                    name: display_name(&name).into_owned(),
                    hunks: vec![],
                });
            }
        }
    }
    Ok(pages)
}
