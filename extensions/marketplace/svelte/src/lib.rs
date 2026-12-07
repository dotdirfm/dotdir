use dotdir_component::*;
use dotdir_core::projection::{Metadata, Output, Provider};
use std::path::Path;
use tree_sitter::Node;

pub struct Svelte;
impl Provider for Svelte {
    fn project(&self, path: &Path, text: &str) -> Result<Vec<Output>, String> {
        self.project_with_metadata(path, text).map(|p| p.0)
    }
    fn project_with_metadata(&self, _: &Path, s: &str) -> Result<(Vec<Output>, Metadata), String> {
        let tree = parse(tree_sitter_svelte_ng::LANGUAGE.into(), s)?;
        let root = tree.root_node();
        let mut out = Source::new(s);
        out.push(include_str!("runes.d.ts"));
        let mut props = "Record<string, unknown>".to_owned();
        for script in children(root).filter(|n| n.kind() == "script_element") {
            let Some(body) = child(script, "raw_text") else {
                continue;
            };
            let module = child(script, "start_tag").is_some_and(|tag| {
                children(tag).any(|a| {
                    let name = text(a, s);
                    name == "module" || name.starts_with("context=") && name.contains("module")
                })
            });
            if !module {
                props = public_props(text(body, s))?
            }
            out.push("\n");
            out.node(body);
            out.push("\n;");
        }
        template(root, &mut out, 0)?;
        Ok(out.finish(&props))
    }
}

fn public_props(s: &str) -> Result<String, String> {
    let tree = parse(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(), s)?;
    let mut fields = vec![];
    for statement in children(tree.root_node()) {
        let exported = statement.kind() == "export_statement";
        let decl = if exported {
            statement
                .child_by_field_name("declaration")
                .unwrap_or(statement)
        } else {
            statement
        };
        for var in children(decl).filter(|n| n.kind() == "variable_declarator") {
            let value = var.child_by_field_name("value");
            if value.is_some_and(|v| text(v, s).starts_with("$props(")) {
                if let Some(ty) = var
                    .child_by_field_name("type")
                    .and_then(|n| n.named_child(0))
                {
                    return Ok(text(ty, s).into());
                }
            } else if exported && text(decl, s).starts_with("let ") {
                if let Some(name) = var
                    .child_by_field_name("name")
                    .filter(|n| n.kind() == "identifier")
                {
                    let name = text(name, s);
                    let optional = if value.is_some() { "?" } else { "" };
                    fields.push(format!("{name}{optional}: typeof {name}"));
                }
            }
        }
    }
    Ok(if fields.is_empty() {
        "Record<string, unknown>".into()
    } else {
        format!("{{ {} }}", fields.join("; "))
    })
}

fn tag(n: Node<'_>, out: &mut Source<'_>) {
    let s = out.original;
    let Some(name) = child(n, "tag_name") else {
        return;
    };
    let component = text(name, s).starts_with(char::is_uppercase);
    if component {
        out.push("\n;");
        out.node(name);
        out.push("({")
    }
    let mut extra = vec![];
    for attr in children(n).filter(|a| a.kind() == "attribute") {
        let Some(key) = child(attr, "attribute_name") else {
            continue;
        };
        let shorthand = child(key, "svelte_raw_text");
        let expression = child(attr, "expression").and_then(|e| child(e, "svelte_raw_text"));
        if !component || text(key, s).contains(':') {
            if let Some(expr) = expression.or(shorthand) {
                extra.push(expr.byte_range())
            }
            continue;
        }
        if let Some(value) = shorthand {
            out.node(value);
            out.push(",");
            continue;
        }
        if text(key, s)
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        {
            out.node(key)
        } else {
            out.push("\"");
            out.node(key);
            out.push("\"")
        }
        out.push(":");
        if let Some(value) = expression.or_else(|| child(attr, "quoted_attribute_value")) {
            out.node(value)
        } else {
            out.push("true")
        }
        out.push(",");
    }
    if component {
        out.push("});\n")
    }
    for r in extra {
        out.expression(r)
    }
}

fn template(n: Node<'_>, out: &mut Source<'_>, depth: usize) -> Result<(), String> {
    if depth > 256 {
        return Err("Template nesting exceeds 256 levels".into());
    }
    match n.kind() {
        "script_element" | "style_element" => return Ok(()),
        "start_tag" | "self_closing_tag" => {
            tag(n, out);
            return Ok(());
        }
        "expression" | "render_tag" => {
            if let Some(expr) = child(n, "svelte_raw_text") {
                out.expression(expr.byte_range())
            }
            return Ok(());
        }
        "each_start" => {
            if let (Some(items), Some(item)) = (
                n.child_by_field_name("identifier"),
                n.child_by_field_name("parameter"),
            ) {
                out.push("\nfor (const ");
                out.node(item);
                out.push(" of ");
                out.node(items);
                out.push(") {\n");
            }
        }
        "each_end" | "if_end" => out.push("\n}\n"),
        "if_start" | "else_if_start" => {
            if let Some(test) = child(n, "svelte_raw_text") {
                if n.kind() == "else_if_start" {
                    out.push("} else ")
                }
                out.push("if (");
                out.node(test);
                out.push(") {\n")
            }
        }
        "else_start" => out.push("} else {\n"),
        _ => (),
    }
    for c in children(n) {
        template(c, out, depth + 1)?
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dotdir_core::projection::Snapshot;
    #[test]
    fn scripts_props_and_template() {
        let s = r#"<script module>export const prefix='😀'</script>
<script lang="ts">import Card from './Card.svelte';let {name}: {name:string}=$props();let n=$state(0)</script>
{#if n}<Card title={name}/>{/if}{#each [name] as item}{item.toUpperCase()}{/each}"#;
        let snap = Snapshot::new("Page.svelte".into(), s.into());
        let (docs, meta) = snap.project_with_metadata(&Svelte).unwrap();
        let doc = &docs[0];
        assert_eq!(&doc.text()[meta.imports[0].clone()], "./Card.svelte");
        assert!(doc.text().contains("props: {name:string}"));
        assert!(doc.text().contains("for (const item of [name]"));
        let at = s.find("item.to").unwrap();
        let mapped = doc.to_generated(&snap, at..at + 4);
        assert_eq!(doc.to_source(&snap, mapped[0].clone()), Some(at..at + 4));
        assert!(doc.to_source(&snap, 0..4).is_none());
    }
    #[test]
    fn javascript_events_and_shorthand() {
        let s = r#"<script>import Card from './Card.svelte'; let name='Ada'; function go(){}</script>
        <Card {name} on:click={go}/>"#;
        let docs = Snapshot::new("Page.svelte".into(), s.into())
            .project(&Svelte)
            .unwrap();
        assert!(docs[0].text().contains("Card({name,});"));
        assert!(docs[0].text().contains("void (go)"));
    }
    #[test]
    fn legacy_and_incomplete() {
        assert_eq!(
            public_props("export let count=1;").unwrap(),
            "{ count?: typeof count }"
        );
        Snapshot::new("Page.svelte".into(), "<script>let x=1</script>{x.".into())
            .project(&Svelte)
            .unwrap();
    }
}
