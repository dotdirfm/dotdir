//! See the parent `tests` module for shared helpers.
use super::*;
use dotdir_lsp_client::SyncSettings;

#[test]
fn document_keys_decode_file_escapes_once() {
    let path = std::env::temp_dir().join("[...path] %5B.astro.tsx");
    let key = file_uri(&path).unwrap();
    let escaped = key.replace('[', "%5b").replace(']', "%5D");
    assert_eq!(document_key(&escaped), key);
    for uri in ["git:///a%5Bb%5D", "file:///a%5Bb%5D?revision=1"] {
        assert_eq!(document_key(uri), uri);
    }
}

#[test]
fn edit_ranges_use_utf16_and_keep_crlf_boundaries() {
    let sync = DocumentSync::new(SyncSettings::from_capabilities(
        &json!({"textDocumentSync": 2}),
    ));
    let old = Rope::from("const s = '😀x';\r\nconst s2 = 'α';\r\n");
    let new = Rope::from("const s = '😀y';\r\nconst s2 = 'α';\r\n");
    let change = sync.change(&old, &new).unwrap();
    assert_eq!(
        change,
        json!({"range":{"start":{"line":0,"character":13},"end":{"line":0,"character":14}}, "text":"y"})
    );
    assert_eq!(
        editor_position(&old, Position::new(0, 13)),
        Position::new(0, 12)
    );
    let change = sync
        .change(&Rope::from("a\r\nb"), &Rope::from("a\nb"))
        .unwrap();
    assert_eq!(
        change,
        json!({"range":{"start":{"line":0,"character":1},"end":{"line":1,"character":0}}, "text":"\n"})
    );
}

#[test]
fn completion_filter_respects_edit_ranges_filter_text_and_server_priority() {
    // Non-BMP character tests wire (UTF-16) to GPUI column conversion.
    let source = "/* 🦀 */ tools.ReA";
    let text = Rope::from(source);
    let start = wire_position(&text, source.find("tools").unwrap());
    let end = wire_position(&text, source.len());
    let response = serde_json::from_value(json!([
            {"label":"alpha","filterText":"tools.read","sortText":"2","textEdit":{"range":{"start":start,"end":end},"newText":"tools.read"}},
            {"label":"Reactor","sortText":"1"}, {"label":"tslib","preselect":true},
            {"label":"ReArrange","sortText":"0"}, {"label":"gReAt"}
        ])).unwrap();
    let items = completion_items(&text, source.len(), Some(response));
    assert_eq!(
        items.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(),
        ["ReArrange", "Reactor", "alpha", "gReAt"]
    );
    let Some(CompletionTextEdit::Edit(edit)) = &items[1].text_edit else {
        panic!("Missing fallback edit");
    };
    assert_eq!(
        text.slice(
            text.position_to_offset(&edit.range.start)..text.position_to_offset(&edit.range.end)
        )
        .to_string(),
        "ReA"
    );
    let Some(CompletionTextEdit::Edit(edit)) = &items[2].text_edit else {
        panic!("Missing server edit");
    };
    assert_eq!(
        text.slice(
            text.position_to_offset(&edit.range.start)..text.position_to_offset(&edit.range.end)
        )
        .to_string(),
        "tools.ReA"
    );
    let text = Rope::from("tools.");
    let items = completion_items(
        &text,
        text.len(),
        Some(serde_json::from_value(json!([{"label":"read"}])).unwrap()),
    );
    let Some(CompletionTextEdit::Edit(edit)) = &items[0].text_edit else {
        panic!("Missing insertion");
    };
    assert_eq!(
        edit.range,
        Range::new(Position::new(0, 6), Position::new(0, 6))
    );
}

#[test]
fn combined_completions_keep_original_owner_and_wire_data() {
    let mut items = vec![];
    let mut seen = HashSet::new();
    for (session, labels) in [(11, ["common", "one"]), (12, ["common", "two"])] {
        let response = serde_json::from_value(json!(
            labels.map(|label| json!({"label":label,"data":{"list":1}}))
        ))
        .unwrap();
        append_completions(&mut items, &mut seen, session, 7, Some(response));
    }
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].data.as_ref().unwrap()["session"], 11);
    let data = items[2].data.as_ref().unwrap();
    assert_eq!(data["session"], 12);
    assert_eq!(data["revision"], 7);
    assert_eq!(data["original"]["data"], json!({"list":1}));
}

#[test]
fn combines_locations_across_wire_formats_and_partial_failures() {
    let range = Range::default();
    let one = json!({"uri":"file:///one.ts","range":range});
    let links = json!([{"targetUri":"file:///one.ts","targetRange":range,"targetSelectionRange":range},{"targetUri":"file:///two.ts","targetRange":range,"targetSelectionRange":range}]);
    let results = futures_lite::future::block_on(combined_locations(vec![
        Task::ready(Ok(one)),
        Task::ready(Err(anyhow!("offline"))),
        Task::ready(Ok(links)),
    ]))
    .unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].target_uri.as_str(), "file:///one.ts");
}

#[test]
fn standard_semantic_tokens_prefer_ranges_and_require_a_usable_legend() {
    let legend = json!({"tokenTypes":["function"],"tokenModifiers":[]});
    for (provider, expected) in [
        (
            json!({"range":{},"full":true,"legend":legend}),
            Some(SemanticMode::Range),
        ),
        (
            json!({"range":false,"full":{"delta":true},"legend":legend}),
            Some(SemanticMode::Full),
        ),
        (
            json!({"range":true,"legend":{"tokenTypes":[],"tokenModifiers":[]}}),
            None,
        ),
        (json!({"full":true}), None),
        (json!({"legend":legend}), None),
    ] {
        let mut providers = EditorProviders::default();
        providers.negotiate_semantics(&provider);
        assert_eq!(providers.semantic_tokens, expected);
        assert_eq!(providers.semantic_legend.is_some(), expected.is_some());
    }
}

#[test]
fn stale_results_are_rejected_by_revision_or_close() {
    assert!(accepts_result(3, 3, false));
    // A newer edit, or a closed buffer, makes the captured reply unusable.
    assert!(!accepts_result(4, 3, false));
    assert!(!accepts_result(3, 3, true));
}

#[test]
fn projected_documents_honor_negotiated_sync() {
    use dotdir_core::projection::{Output, Provider, Span};
    struct Template;
    impl Provider for Template {
        fn project(&self, _: &Path, source: &str) -> Result<Vec<Output>, String> {
            let prefix = "/* 🦀 */ ";
            Ok(vec![Output {
                id: "template".into(),
                language: "typescriptreact".into(),
                text: format!("{prefix}{source}"),
                spans: vec![Span {
                    source: 0..source.len(),
                    generated: prefix.len()..prefix.len() + source.len(),
                }],
            }])
        }
    }
    let mut view = projection::View::new(
        Arc::new(Template),
        "file:///Page.template".into(),
        &Rope::from("one"),
        None,
    )
    .unwrap();
    let full = DocumentSync::new(SyncSettings::from_capabilities(
        &json!({"textDocumentSync": 1}),
    ));
    let change = view.refresh(&Rope::from("two"), &full).unwrap().unwrap();
    assert_eq!(change, json!({"text": "/* 🦀 */ two"}));

    let incremental = DocumentSync::new(SyncSettings::from_capabilities(
        &json!({"textDocumentSync": 2}),
    ));
    let change = view
        .refresh(&Rope::from("XYZ"), &incremental)
        .unwrap()
        .unwrap();
    assert!(change.get("range").is_some());
    assert_eq!(change["text"], "XYZ");
}
