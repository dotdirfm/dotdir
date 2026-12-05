#[cfg(test)]
mod tests {
    use crate::lsp::*;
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
        let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_ASTRO").unwrap());
        servers.projections.insert(
            "astro".into(),
            Arc::new(external_projection::External::new(exe).unwrap()),
        );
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
