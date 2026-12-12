use super::*;
use serde_json::json;

#[test]
fn contributions_keep_their_owner_and_need_no_runtime() {
    let themes = json!([{"label":"Night","path":"night.json"}]);
    let native = ExtensionManifest::dotdir(
        json!({"format":1,"id":"local.night","version":"1.0.0","api_version":1,"name":"Night","runtime":"declarative","contributes":{"themes":themes}}),
    )
    .unwrap();
    let package = package::import(
        json!({"publisher":"Other","name":"Night","version":"1","contributes":{"themes":themes}}),
    )
    .unwrap();
    assert_eq!(native.contributions, package.contributions);
    assert_eq!(native.identity.id(), "local.night");
    assert_eq!(package.identity.id(), "other.night");
    assert!(native.runtimes.is_empty() && package.runtimes.is_empty());
}

#[test]
fn marketplace_native_provider_retains_dependencies_without_node() {
    let raw = manifest_str(include_str!(
        "../../../extensions/marketplace/astro/extension.yaml"
    ))
    .unwrap();
    let astro = ExtensionManifest::source(raw).unwrap();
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
    let m=package::import(json!({"publisher":"Example","name":"Language","version":"3","main":"host.js","browser":"web.js","engines":{"node":">=22"},"extensionDependencies":["Other.Tools"],"contributes":{"future":{"x":42}}})).unwrap();
    assert_eq!(m.dependencies["other.tools"], None);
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
fn reject_unversioned_scripts_and_invalid_inputs() {
    assert!(
        ExtensionManifest::dotdir(json!({"id":"legacy","main":"main.js","api_version":1})).is_err()
    );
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

#[test]
fn marketplace_sources_obey_the_desktop_manifest_contract() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/marketplace");
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path().join("extension.yaml");
        if !path.is_file() {
            continue;
        }
        let raw = std::fs::read(&path).unwrap();
        let m = manifest_bytes(&raw)
            .and_then(ExtensionManifest::source)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let folder = path
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap();
        assert_eq!(m.identity.id(), format!("dotdirfm.{folder}"));
        checked += 1;
    }
    assert!(checked > 0);
}
