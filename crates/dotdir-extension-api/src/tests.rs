use super::*;
use serde_json::json;

#[test]
fn contributions_keep_their_owner_and_need_no_runtime() {
    let themes = json!([{"label":"Night","path":"night.json"}]);
    let native = ExtensionManifest::dotdir(
        json!({"id":"local.Night","name":"Night","runtime":"declarative","themes":themes}),
    )
    .unwrap();
    let package = package::import(
        json!({"publisher":"Other","name":"Night","version":"1","contributes":{"themes":themes}}),
    )
    .unwrap();
    assert_eq!(native.contributions, package.contributions);
    assert_eq!(native.identity.id(), "local.Night");
    assert_eq!(package.identity.id(), "other.night");
    assert!(native.runtimes.is_empty() && package.runtimes.is_empty());
}

#[test]
fn marketplace_native_provider_retains_dependencies_without_node() {
    let astro = package::import(
        serde_json::from_str(include_str!(
            "../../../extensions/marketplace/astro/package.json"
        ))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(astro.identity.id(), "dotdirfm.astro");
    assert!(astro.dependencies["dotdirfm.typescript"].is_some());
    assert!(matches!(
        astro.runtimes.as_slice(),
        [Runtime::Native { .. }]
    ));
    assert!(astro.contributions.contains_key("grammars"));
}

#[test]
fn round_trip_keeps_engine_ranges_and_unknown_contributions() {
    let m=package::import(json!({"publisher":"Example","name":"Language","version":"3","main":"host.js","browser":"web.js","engines":{"node":">=22"},"extensionDependencies":["Other.Tools"],"dotdirDependencies":{"other.tools":"^1.0.0"},"contributes":{"future":{"x":42}}})).unwrap();
    assert_eq!(m.dependencies["other.tools"].as_deref(), Some("^1.0.0"));
    assert!(
        matches!(&m.runtimes[..],[Runtime::Node{engine:Some(e),..},Runtime::Browser{..}] if e==">=22")
    );
    assert_eq!(m.contributions["future"]["x"], 42);
    assert_eq!(
        serde_json::from_value::<ExtensionManifest>(serde_json::to_value(&m).unwrap()).unwrap(),
        m
    );
}

#[test]
fn quickjs_defaults_and_invalid_inputs() {
    let m =
        ExtensionManifest::dotdir(json!({"id":"legacy","main":"main.js","api_version":1})).unwrap();
    assert!(matches!(&m.runtimes[..],[Runtime::QuickJs{main}] if main=="main.js"));
    assert!(package::identity(&json!({"publisher":"../evil","name":"x","version":"1"})).is_err());
    assert!(package::dependencies(&json!({"dotdirDependencies":{"a.b":"bad range!"}})).is_err());
    assert!(
        ExtensionManifest::dotdir(json!({"id":"a","commands":[],"contributes":{"commands":[]}}))
            .is_err()
    );
}

#[test]
fn portable_runtime_is_explicit_and_cannot_claim_linked_code() {
    let mut m = json!({"format":1,"api_version":1,"id":"example.tools","name":"Tools","version":"1.2.0","runtime":"quickjs","main":"src/main.js","dependencies":{"example.base":"^1.0.0"}});
    let parsed = ExtensionManifest::dotdir(m.clone()).unwrap();
    assert!(matches!(
        parsed.runtimes.as_slice(),
        [Runtime::QuickJs { .. }]
    ));
    assert_eq!(
        parsed.dependencies["example.base"].as_deref(),
        Some("^1.0.0")
    );
    for (key, value) in [
        ("format", json!(2)),
        ("origin", json!("bundled")),
        ("runtime", json!("linked")),
        ("main", json!("../escape")),
        ("dependencies", json!({"example.base":"oops!"})),
    ] {
        let mut bad = m.clone();
        bad[key] = value;
        assert!(ExtensionManifest::dotdir(bad).is_err(), "{key}");
    }
    m["runtime"] = "declarative".into();
    assert!(ExtensionManifest::dotdir(m).is_err());
}
