//! Vue 3 single-file components projected into an in-memory TypeScript module.
use dotdir_component::*;
use dotdir_core::projection::{Metadata, Output, Provider};
use std::{collections::BTreeMap, ops::Range, path::Path};
use tree_sitter::Node;

pub struct Vue;
impl Provider for Vue {
    fn project(&self, path: &Path, s: &str) -> Result<Vec<Output>, String> {
        self.project_with_metadata(path, s).map(|p| p.0)
    }
    fn project_with_metadata(&self, _: &Path, s: &str) -> Result<(Vec<Output>, Metadata), String> {
        let tree = parse(tree_sitter_vue_next::LANGUAGE.into(), s)?;
        let root = tree.root_node();
        let mut out = Source::new(s);
        out.push(include_str!("macros.d.ts"));
        let mut props = Props::default();
        for script in children(root).filter(|n| n.kind() == "script_element") {
            if let Some(body) = child(script, "raw_text") {
                props.script(body, &mut out)?
            }
        }
        // Give template bindings a second mapped declaration. Definitions
        // jump back to the original prop or ref, while script reads keep .value.
        for name in props.refs.keys() {
            out.push(&format!("const __unwrapped_{name} = {name}.value;\n"));
        }
        out.push("\n{\n");
        for (name, span) in props.names {
            if props.refs.contains_key(&name) {
                continue;
            }
            out.push("const { ");
            out.copy(span);
            out.push(&format!(" }} = {{}} as {};\n", props.ty));
        }
        for (name, span) in props.refs {
            out.push("const ");
            out.copy(span);
            out.push(&format!(" = __unwrapped_{name};\n"));
        }
        for node in children(root).filter(|n| n.kind() == "template_element") {
            template(node, &mut out, 0)?;
        }
        out.push("\n}\n");
        Ok(out.finish(if props.ty.is_empty() {
            "Record<string, unknown>"
        } else {
            &props.ty
        }))
    }
}

#[derive(Default)]
struct Props {
    ty: String,
    names: BTreeMap<String, Range<usize>>,
    refs: BTreeMap<String, Range<usize>>,
}

impl Props {
    fn script(&mut self, body: Node<'_>, out: &mut Source<'_>) -> Result<(), String> {
        let s = text(body, out.original);
        let tree = parse(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(), s)?;
        let root = tree.root_node();
        let base = body.start_byte();
        let mut last = 0;
        out.push("\n");
        for stmt in children(root) {
            // Preserve the options object for checking, reserving the default
            // export for the callable component used by importing templates.
            if stmt.kind() == "export_statement"
                && let Some(value) = stmt.child_by_field_name("value")
            {
                out.copy(base + last..base + stmt.start_byte());
                out.push("const __options = ");
                last = value.start_byte();
            }
            let (value, binding) = match stmt.kind() {
                "expression_statement" => (stmt.named_child(0), None),
                "lexical_declaration" | "variable_declaration" => {
                    let Some(var) = child(stmt, "variable_declarator") else {
                        continue;
                    };
                    (
                        var.child_by_field_name("value"),
                        var.child_by_field_name("name"),
                    )
                }
                _ => continue,
            };
            let Some(mut call) = value else { continue };
            if matches!(function(call, s), Some("ref" | "shallowRef" | "computed"))
                && let Some(name) = binding.filter(|n| n.kind() == "identifier")
            {
                self.refs.insert(
                    text(name, s).into(),
                    base + name.start_byte()..base + name.end_byte(),
                );
            }
            if function(call, s) == Some("withDefaults")
                && let Some(inner) = child(call, "arguments").and_then(|a| a.named_child(0))
            {
                call = inner
            }
            if function(call, s) != Some("defineProps") {
                continue;
            }
            let ty = child(call, "type_arguments").and_then(|a| a.named_child(0));
            let arg = child(call, "arguments").and_then(|a| a.named_child(0));
            if let Some(name) = binding {
                if name.kind() == "identifier" {
                    self.ty = format!("typeof {}", text(name, s))
                } else {
                    // Destructured names are already in script scope.
                    self.ty = ty.map(|t| text(t, s).into()).unwrap_or_default();
                    continue;
                }
            } else {
                out.copy(base + last..base + stmt.start_byte());
                out.push("const __props = ");
                last = stmt.start_byte();
                self.ty = "typeof __props".into();
            }
            if let Some(mut fields) = ty.or(arg) {
                if fields.kind() == "type_identifier" {
                    let Some(decl) = children(root).find(|n| {
                        matches!(n.kind(), "interface_declaration" | "type_alias_declaration")
                            && n.child_by_field_name("name")
                                .is_some_and(|k| text(k, s) == text(fields, s))
                    }) else {
                        continue;
                    };
                    let Some(object) = decl
                        .child_by_field_name("body")
                        .or_else(|| decl.child_by_field_name("value"))
                    else {
                        continue;
                    };
                    fields = object;
                }
                for field in children(fields) {
                    let key = field
                        .child_by_field_name("name")
                        .or_else(|| field.child_by_field_name("key"))
                        .unwrap_or(field);
                    let name = text(key, s).trim_matches(['\'', '"']);
                    if name.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '$')
                        && name
                            .chars()
                            .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
                    {
                        let start = base + key.start_byte() + text(key, s).find(name).unwrap();
                        self.names.insert(name.into(), start..start + name.len());
                    }
                }
            }
        }
        out.copy(base + last..body.end_byte());
        out.push("\n;\n");
        Ok(())
    }
}

fn function<'a>(n: Node<'_>, s: &'a str) -> Option<&'a str> {
    n.child_by_field_name("function").map(|f| text(f, s))
}
fn value(n: Node<'_>) -> Option<Node<'_>> {
    child(n, "quoted_attribute_value")
        .and_then(|q| child(q, "attribute_value"))
        .or_else(|| child(n, "attribute_value"))
}

fn tag(n: Node<'_>, out: &mut Source<'_>) -> usize {
    let s = out.original;
    let Some(name) = child(n, "tag_name") else {
        return 0;
    };
    let component = text(name, s).starts_with(char::is_uppercase);
    let mut scopes = 0;
    let mut props = vec![];
    for attr in children(n) {
        let raw = text(attr, s);
        let arg = value(attr);
        if attr.kind() == "attribute" {
            if let Some(key) = child(attr, "attribute_name") {
                props.push((key, child(attr, "quoted_attribute_value"), false))
            }
        } else if attr.kind() == "directive_attribute" {
            if raw.starts_with(':') || raw.starts_with("v-bind:") {
                if let Some(key) = child(attr, "directive_value") {
                    props.push((key, arg.or(Some(key)), true))
                }
            } else if let Some(expr) = arg {
                if raw.starts_with("v-for") {
                    let content = text(expr, s);
                    if let Some((binding, items)) = content
                        .split_once(" in ")
                        .or_else(|| content.split_once(" of "))
                    {
                        let binding = binding
                            .trim_matches(['(', ')'])
                            .split(',')
                            .next()
                            .unwrap_or("")
                            .trim();
                        if binding.is_empty() {
                            continue;
                        }
                        let start = expr.start_byte() + content.find(binding).unwrap();
                        out.push("\nfor (const ");
                        out.copy(start..start + binding.len());
                        out.push(" of ");
                        out.copy(expr.end_byte() - items.len()..expr.end_byte());
                        out.push(") {\n");
                        scopes += 1;
                    }
                } else if raw.starts_with("v-if") || raw.starts_with("v-else-if") {
                    out.push("\nif (");
                    out.node(expr);
                    out.push(") {\n");
                    scopes += 1;
                } else if raw.starts_with('@') || raw.starts_with("v-on:") {
                    out.push("\n;($event: any) => {");
                    out.node(expr);
                    out.push("\n};\n")
                } else {
                    out.expression(expr.byte_range())
                }
            }
        }
    }
    if component {
        out.push("\n;");
        out.node(name);
        out.push("({")
    }
    for (key, arg, bound) in props {
        if component {
            let k = text(key, s);
            let quoted = k.contains('-');
            if quoted {
                out.push("\"")
            }
            out.node(key);
            if quoted {
                out.push("\"")
            }
            out.push(":");
            if let Some(expr) = arg {
                out.node(expr)
            } else {
                out.push("true")
            }
            out.push(",");
        } else if bound && let Some(expr) = arg {
            out.expression(expr.byte_range())
        }
    }
    if component {
        out.push("});\n")
    }
    scopes
}
fn template(n: Node<'_>, out: &mut Source<'_>, depth: usize) -> Result<(), String> {
    if depth > 256 {
        return Err("Template nesting exceeds 256 levels".into());
    }
    let mut scopes = 0;
    if n.kind() == "interpolation"
        && let Some(expr) = child(n, "raw_text")
    {
        out.expression(expr.byte_range())
    }
    for c in children(n) {
        match c.kind() {
            "start_tag" | "self_closing_tag" => scopes += tag(c, out),
            "element" | "interpolation" | "template_element" => template(c, out, depth + 1)?,
            _ => (),
        }
    }
    for _ in 0..scopes {
        out.push("\n}\n")
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use dotdir_core::projection::Snapshot;
    #[test]
    fn setup_and_directives_preserve_offsets() {
        let s = r#"<script setup lang="ts">
interface Props { names:string[] }
defineProps<Props>()
const emit=defineEmits<{select:[name:string]}>()
</script><template>😀<button v-for="name in names" @click="emit('select',name)">{{ name.toUpperCase() }}</button></template>"#;
        let snap = Snapshot::new("Page.vue".into(), s.into());
        let docs = snap.project(&Vue).unwrap();
        let d = &docs[0];
        assert!(d.text().contains("const { names }"));
        assert!(d.text().contains("for (const name of names)"));
        let i = s.find("emit('").unwrap();
        let generated = d.to_generated(&snap, i..i + 4);
        assert_eq!(d.to_source(&snap, generated[0].clone()), Some(i..i + 4));
        assert!(d.to_source(&snap, 0..5).is_none());
    }
    #[test]
    fn ref_binding_maps_back_to_script() {
        let s = "<script setup>const count=ref(0)</script><template>{{count}}</template>";
        let snap = Snapshot::new("Counter.vue".into(), s.into());
        let docs = snap.project(&Vue).unwrap();
        let d = &docs[0];
        let at = d.text().find("count = __unwrapped_count").unwrap();
        let original = s.find("count").unwrap();
        assert_eq!(d.to_source(&snap, at..at + 5), Some(original..original + 5));
    }
    #[test]
    fn javascript_and_incomplete_markup() {
        let s = r#"<script>export default {name:'Card'}</script><script setup>const props=defineProps({title:String})</script><template>{{props.title."#;
        let snap = Snapshot::new("Card.vue".into(), s.into());
        let docs = snap.project(&Vue).unwrap();
        assert!(docs[0].text().contains("const __options"));
        assert!(docs[0].text().contains("props: typeof props"));
    }
}
