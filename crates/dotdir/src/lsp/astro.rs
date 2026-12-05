//! Node-free Astro projection using the upstream Rust converter.
use dotdir_core::projection::{Metadata, Output, Provider, Span};
use std::path::Path;
pub(super) struct Astro;
impl Provider for Astro {
    fn project(&self, path: &Path, text: &str) -> Result<Vec<Output>, String> {
        self.project_with_metadata(path, text).map(|p| p.0)
    }
    fn project_with_metadata(
        &self,
        path: &Path,
        text: &str,
    ) -> Result<(Vec<Output>, Metadata), String> {
        if text.len() > 8 * 1024 * 1024 {
            return Err("Astro document exceeds 8 MiB".into());
        }
        let result = astro2tsx::convert_to_tsx(
            text,
            astro2tsx::ConvertOptions {
                filename: path.file_name().and_then(|s| s.to_str()).map(str::to_owned),
                ambient_types: true,
            },
        );
        let mut spans = Vec::new();
        for (i, m) in result.mappings.iter().enumerate() {
            let Some(start) = m.original.map(|v| v as usize) else {
                continue;
            };
            let at = m.generated as usize;
            let end = result
                .mappings
                .get(i + 1)
                .map_or(result.code.len(), |next| next.generated as usize);
            let len = end.saturating_sub(at).min(text.len().saturating_sub(start));
            if len > 0 {
                spans.push(Span {
                    source: start..start + len,
                    generated: at..at + len,
                });
            }
        }
        let metadata = Metadata {
            imports: module_specifiers(&result.code),
            diagnostics: result
                .diagnostics
                .into_iter()
                .map(|d| (d.source.start as usize..d.source.end as usize, d.message))
                .collect(),
            component: Some(
                result.component_name_range.start as usize
                    ..result.component_name_range.end as usize,
            ),
        };
        Ok((
            vec![Output {
                id: "component".into(),
                language: "typescriptreact".into(),
                text: result.code,
                spans,
            }],
            metadata,
        ))
    }
}

// Parse generated TSX so comments, HTML text and ordinary strings never
// trigger package discovery. A partial tree also works while typing.
fn module_specifiers(code: &str) -> Vec<std::ops::Range<usize>> {
    let mut parser = tree_sitter::Parser::new();
    if parser
        .set_language(&tree_sitter_typescript::LANGUAGE_TSX.into())
        .is_err()
    {
        return vec![];
    }
    let Some(tree) = parser.parse(code, None) else {
        return vec![];
    };
    let mut cursor = tree.walk();
    let mut ranges = vec![];
    loop {
        let node = cursor.node();
        let literal = match node.kind() {
            "import_statement" | "export_statement" => node.child_by_field_name("source"),
            "call_expression"
                if node
                    .child_by_field_name("function")
                    .is_some_and(|n| n.kind() == "import") =>
            {
                node.child_by_field_name("arguments")
                    .and_then(|n| n.named_child(0))
            }
            _ => None,
        };
        if let Some(n) = literal
            && n.kind() == "string"
            && !n.has_error()
            && n.end_byte() > n.start_byte() + 2
        {
            ranges.push(n.start_byte() + 1..n.end_byte() - 1);
            if ranges.len() == 128 {
                break;
            }
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return ranges;
            }
        }
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lsp::*;
    use dotdir_core::projection::Snapshot;

    #[test]
    fn imports_ignore_comments_and_ordinary_strings() {
        let code = r#"
            // import Fake from "./Fake.astro"
            const example = "from './Example.astro'";
            export {default} from "@ui/Card.astro";
            const lazy = import("./Lazy.astro");
        "#;
        let names: Vec<_> = module_specifiers(code)
            .into_iter()
            .map(|r| &code[r])
            .collect();
        assert_eq!(names, ["@ui/Card.astro", "./Lazy.astro"]);
    }

    #[test]
    fn incomplete_astro_keeps_frontmatter_mappings() {
        let source = "---\nconst greeting = '😀';\n---\n<h1>{greeting}</h1>\n<div";
        let snapshot = Snapshot::new("Page.astro".into(), source.into());
        let (docs, metadata) = snapshot.project_with_metadata(&Astro).unwrap();
        assert!(!metadata.diagnostics.is_empty());
        let pos = source.find("greeting").unwrap();
        assert!(!docs[0].to_generated(&snapshot, pos..pos + 8).is_empty());
    }

    #[test]
    #[ignore = "requires DOTDIR_TEST_BINARY"]
    fn native_astro_frontmatter_and_closed_component() {
        check_import("./Child.astro", "Child.astro", true);
        check_import(
            "@example/ui/components/Child.astro",
            "node_modules/@example/ui/dist/components/Child.astro",
            false,
        );
        check_import("@ui/Child.astro", "src/components/Child.astro", true);
        check_import("@ui/Child", "src/components/Child.astro", true);
    }

    fn check_import(spec: &str, relative: &str, config: bool) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        if config {
            std::fs::write(
                root.join("base.json"),
                r#"{"compilerOptions":{"paths":{"@ui/*":["./src/components/*"]}}}"#,
            )
            .unwrap();
            std::fs::write(root.join("tsconfig.json"),r#"{"extends":"./base.json","compilerOptions":{"jsx":"preserve","moduleResolution":"bundler","module":"esnext","strict":true}}"#).unwrap();
        }
        let child = root.join(relative);
        std::fs::create_dir_all(child.parent().unwrap()).unwrap();
        if !config {
            std::fs::write(root.join("package.json"), "{}").unwrap();
            std::fs::write(root.join("node_modules/@example/ui/package.json"),r#"{"name":"@example/ui","exports":{"./components/*":{"import":"./dist/components/*"}}}"#).unwrap();
        }
        std::fs::write(
            &child,
            "---\ninterface Props { title: string }\n---\n<h1>{Astro.props.title}</h1>",
        )
        .unwrap();
        let path = root.join("[...path].astro");
        let source = "---\nimport Child from './Child.astro';\nconst greeting = 'hello';\n---\n<Child title={greeting} />";
        let source = source.replace("./Child.astro", spec);
        let source = source.as_str();
        std::fs::write(&path, "<!-- disk differs -->").unwrap();
        let (tx, rx) = mpsc::channel();
        let mut servers =
            LanguageServers::new(root.join("profile"), ExtensionLogs::default(), move |n| {
                let _ = tx.send(n);
            });
        let mut project = servers
            .typescript_project(&path, "typescriptreact")
            .unwrap();
        project.trusted = true;
        let buffer = servers
            .attach_typescript(
                project,
                1,
                &path,
                Rope::from(source),
                "typescriptreact",
                std::env::var_os("DOTDIR_TEST_BINARY").unwrap().into(),
            )
            .unwrap();
        loop {
            match rx.recv_timeout(Duration::from_secs(30)).unwrap() {
                Notice::EditorProviders { .. } => break,
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        let ask = |method, col| {
            buffer.request(method,json!({"textDocument":{"uri":buffer.uri()},"position":{"line":4,"character":col}})).unwrap().recv_blocking().unwrap().unwrap()
        };
        for (col, target, line) in [(16, &path, 2), (2, &child, 0)] {
            let reply = ask("textDocument/definition", col);
            let hit = &reply[0];
            assert_eq!(
                hit.get("targetUri").unwrap_or(&hit["uri"]),
                &json!(file_uri(target)),
                "{reply}"
            );
            assert_eq!(
                hit.get("targetSelectionRange").unwrap_or(&hit["range"])["start"]["line"],
                line
            );
        }
        let import = buffer
            .request(
                "textDocument/definition",
                json!({"textDocument":{"uri":buffer.uri()},"position":{"line":1,"character":23}}),
            )
            .unwrap()
            .recv_blocking()
            .unwrap()
            .unwrap();
        assert_eq!(
            import[0].get("targetUri").unwrap_or(&import[0]["uri"]),
            &json!(file_uri(&child)),
            "{spec}: {import}"
        );
        let hover = ask("textDocument/hover", 8);
        assert!(hover.to_string().contains("string"), "{hover}");
        buffer.change(Rope::from(source.replace("{greeting}", "{123}").as_str()));
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap()
            {
                Notice::Diagnostics {
                    items, revision: 2, ..
                } => {
                    assert!(
                        items.iter().any(|d| d.range.start.line == 4
                            && d.message.contains("number")
                            && d.message.contains("string")),
                        "{items:?}"
                    );
                    break;
                }
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        assert!(!child.with_extension("astro.tsx").exists());
    }
}
