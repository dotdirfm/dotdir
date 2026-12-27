//! Passive snippets share the editor's existing tab stops and undo implementation.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Deserialize, Serialize)]
pub(crate) struct Snippet {
    pub language: String,
    pub label: String,
    pub prefix: String,
    pub body: String,
}
pub(crate) fn convert(value: &Value, language: &str) -> Result<Vec<Snippet>> {
    let mut snippets = vec![];
    for (name, item) in value.as_object().context("Expected a snippet map")? {
        let body = match &item["body"] {
            Value::String(s) => s.clone(),
            Value::Array(lines) => lines
                .iter()
                .map(Value::as_str)
                .collect::<Option<Vec<_>>>()
                .context("Invalid snippet lines")?
                .join("\n"),
            _ => anyhow::bail!("Missing snippet body"),
        };
        let prefix = item["prefix"].as_str().context("Missing snippet prefix")?;
        ensure!(!prefix.is_empty() && body.len() <= 16384, "Invalid snippet");
        snippets.push(Snippet {
            language: language.into(),
            label: name.clone(),
            prefix: prefix.into(),
            body,
        });
    }
    Ok(snippets)
}

pub(crate) fn collect(
    packages: &crate::extension_inventory::Packages,
    settings: &crate::extension_adapter::Settings,
) -> std::collections::BTreeMap<String, Snippet> {
    let mut result = std::collections::BTreeMap::new();
    for (id, (_, _, manifest)) in packages {
        if !settings.enabled(id) || !manifest["dotdirManifestSha256"].is_string() {
            continue;
        }
        let Some(items) = manifest["contributes"]["editorSnippets"].as_array() else {
            continue;
        };
        for (i, item) in items.iter().take(512).enumerate() {
            if let Ok(snippet) = serde_json::from_value::<Snippet>(item.clone())
                && snippet.body.len() <= 16384
            {
                result.insert(format!("snippet:{id}:{i}"), snippet);
            }
        }
    }
    result
}
#[test]
fn multiline_keeps_tab_stops() {
    let snippets = convert(
        &serde_json::json!({"Example":{"prefix":"ex","body":["let ${1:name} = $2;","$0"]}}),
        "rust",
    )
    .unwrap();
    assert_eq!(snippets[0].body, "let ${1:name} = $2;\n$0");
}
