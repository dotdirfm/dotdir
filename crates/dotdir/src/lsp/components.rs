//! End-to-end checks against the standalone native TypeScript provider.
use super::*;

#[test]
#[ignore = "requires DOTDIR_TEST_BINARY and DOTDIR_TEST_SVELTE"]
fn native_svelte_component() {
    check_component(
        "svelte",
        r#"<script lang="ts">let {title}: {title:string}=$props()</script>{title}"#,
        "<script module>export const suffix='!';</script>\n<script lang=\"ts\">\nimport Child from '@ui/Child';\nlet greeting=$state('hello');\n</script>\n<Child title={greeting}/>{greeting.toUpperCase()}",
    );
}

#[test]
#[ignore = "requires DOTDIR_TEST_BINARY and DOTDIR_TEST_VUE"]
fn native_vue_component() {
    check_component(
        "vue",
        r#"<script setup lang="ts">defineProps<{title:string}>()</script><template>{{title}}</template>"#,
        r#"<script setup lang="ts">
import Child from '@ui/Child'
let greeting: string = 'hello'
const emit = defineEmits<{select:[name:string]}>()
</script>
<template><Child :title="greeting"/>{{greeting.toUpperCase()}}<button @click="emit('select', greeting)">Go</button></template>"#,
    );
}

fn check_component(ext: &str, child_source: &str, source: &str) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    std::fs::write(root.join("tsconfig.json"),r#"{"compilerOptions":{"paths":{"@ui/*":["./src/*"]},"jsx":"preserve","moduleResolution":"bundler","module":"esnext","strict":true}}"#).unwrap();
    let child = root.join(format!("src/Child.{ext}"));
    std::fs::create_dir_all(child.parent().unwrap()).unwrap();
    std::fs::write(&child, child_source).unwrap();
    let path = root.join(format!("Page.{ext}"));
    std::fs::write(&path, "<!-- unsaved content differs -->").unwrap();
    let (tx, rx) = mpsc::channel();
    let mut servers =
        LanguageServers::new(root.join("profile"), ExtensionLogs::default(), move |n| {
            let _ = tx.send(n);
        });
    let exe =
        PathBuf::from(std::env::var_os(format!("DOTDIR_TEST_{}", ext.to_uppercase())).unwrap());
    servers.projections.insert(
        ext.into(),
        Arc::new(external_projection::External::new(exe).unwrap()),
    );
    let mut project = servers.typescript_project(&path, ext).unwrap();
    project.trusted = true;
    let buffer = servers
        .attach_typescript(
            project,
            1,
            &path,
            Rope::from(source),
            ext,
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

    let ask = |method, needle: &str, delta: usize| {
        let at = source.rfind(needle).unwrap() + delta;
        let pos = wire_position(&Rope::from(source), at);
        buffer
            .request(
                method,
                json!({"textDocument":{"uri":buffer.uri()},"position":pos}),
            )
            .unwrap()
            .recv_blocking()
            .unwrap()
            .unwrap()
    };
    for (needle, target) in [
        ("<Child", &child),
        ("greeting.to", &path),
        ("@ui/Child", &child),
    ] {
        let reply = ask("textDocument/definition", needle, 2);
        let hit = &reply[0];
        assert_eq!(
            hit.get("targetUri").unwrap_or(&hit["uri"]),
            &json!(file_uri(target)),
            "{needle}: {reply}"
        );
    }
    let hover = ask("textDocument/hover", "greeting.to", 2);
    assert!(hover.to_string().contains("string"), "{hover}");
    let start = wire_position(&Rope::from(source), source.rfind("greeting.to").unwrap());
    assert_eq!(hover["range"]["start"], json!(start), "{hover}");
    let completion = ask("textDocument/completion", "toUpperCase", 2);
    assert!(
        completion.to_string().contains("toUpperCase"),
        "{completion}"
    );
    let changed = source
        .replace("={greeting}", "={123}")
        .replace("=\"greeting\"", "=\"123\"")
        .replace("emit('select', greeting)", "emit('select', false)");
    buffer.change(Rope::from(changed.as_str()));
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
                    items.iter().any(|d| d.range.start.line == 5
                        && d.message.contains("number")
                        && d.message.contains("string")),
                    "{items:?}"
                );
                let title = wire_position(
                    &Rope::from(changed.as_str()),
                    changed.rfind("title=").unwrap(),
                );
                assert!(
                    items
                        .iter()
                        .any(|d| d.range.start == title && d.message.contains("number")),
                    "{items:?}"
                );
                if ext == "vue" {
                    assert!(
                        items
                            .iter()
                            .any(|d| d.message.contains("boolean") && d.message.contains("string")),
                        "{items:?}"
                    );
                }
                assert!(
                    items.iter().all(|d| !d.message.contains("__DotDir")),
                    "{items:?}"
                );
                break;
            }
            Notice::Failed { error, .. } => panic!("{error}"),
            _ => {}
        }
    }
    assert!(!child.with_extension(format!("{ext}.tsx")).exists());
}
