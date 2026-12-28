//! Native code is authorized by a product signature, independently of the registry.
pub(crate) mod component;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
pub(crate) use dotdir_extension_api::providers::Capability;
use dotdir_extension_api::providers::Providers;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};
#[cfg(test)]
pub const ID: &str = "dotdirfm.typescript";
#[cfg(test)]
const MANIFEST: &str = include_str!("../../../extensions/marketplace/typescript/extension.yaml");
#[cfg(test)]
pub(crate) fn inventory_fixture(raw: &str) -> Result<serde_json::Value> {
    let mut m = dotdir_extension_api::manifest_str(raw)?;
    m["native"]["platforms"] = serde_json::json!({"test":"0".repeat(64)});
    dotdir_extension_host::discovery::inventory_bytes(&serde_json::to_vec(&m)?)
}

#[cfg(test)]
pub(crate) fn sign_fixture(
    root: &Path,
    m: &serde_json::Value,
    pair: &ring::signature::Ed25519KeyPair,
) -> Result<()> {
    let mut source = serde_json::json!({"format":1,"api_version":1,
        "id":format!("{}.{}",m["publisher"].as_str().unwrap(),m["name"].as_str().unwrap()),
        "name":m["displayName"].as_str().unwrap_or("Fixture"),"version":m["version"],
        "runtime":"native","native":m["dotdirNative"],"contributes":m["contributes"]});
    if let Some(deps) = m.get("dotdirDependencies") {
        source["dependencies"] = deps.clone();
    }
    if let Some(perms) = m.get("dotdirPermissions") {
        source["permissions"] = perms.clone();
    }
    if let Some(main) = m.get("main") {
        source["main"] = main.clone();
    }
    let bytes = serde_json::to_vec(&source)?;
    fs::write(root.join("extension.yaml"), &bytes)?;
    fs::write(
        root.join("extension.sig"),
        pair.sign(&[DOMAIN, b"yaml\0", &bytes].concat()).as_ref(),
    )?;
    Ok(())
}
const DOMAIN: &[u8] = b"dotdir.native.package.v1\0";

pub struct Verified {
    providers: Providers,
    manifest_digest: serde_json::Value,
    permissions: dotdir_extension_api::access::Permissions,
    pub binary: PathBuf,
    pub digest: String,
}
fn regular(path: &Path, limit: u64) -> Result<fs::File> {
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= limit,
        "Invalid native package file {}",
        path.display()
    );
    Ok(fs::File::open(path)?)
}
pub(crate) fn bytes(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    regular(path, limit)?
        .take(limit + 1)
        .read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= limit, "Oversized native metadata");
    Ok(data)
}
pub fn hash(path: &Path) -> Result<String> {
    use std::fmt::Write;
    const LIMIT: u64 = 512 * 1024 * 1024;
    let mut input = regular(path, LIMIT)?.take(LIMIT + 1);
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = [0; 32 * 1024];
    loop {
        let n = match input.read(&mut buffer) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if n == 0 {
            break;
        }
        ensure!(input.limit() != 0, "Native binary exceeds size limit");
        digest.update(&buffer[..n]);
    }
    let mut hex = String::with_capacity(64);
    for b in digest.finish().as_ref() {
        write!(hex, "{b:02x}")?;
    }
    Ok(hex)
}
#[test]
fn streamed_binary_hash_matches_manifest_digest() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test");
    for bytes in [vec![], vec![3; 32768], vec![87; 97531]] {
        fs::write(&path, &bytes)?;
        assert_eq!(hash(&path)?, format!("{:x}", Sha256::digest(&bytes)));
    }
    Ok(())
}
#[cfg(test)]
thread_local! { pub(crate) static FIXTURE_KEY: std::cell::RefCell<Option<Vec<u8>>> = const { std::cell::RefCell::new(None) }; }

pub(crate) fn projected_service(m: &serde_json::Value) -> bool {
    m["dotdirNative"]["capabilities"]
        .as_array()
        .is_some_and(|c| c.iter().any(|v| v == "projectedDocuments"))
}
fn verify_projected(root: &Path, id: &str, version: &str) -> Result<Verified> {
    let v = verify_provider(root, version, id)?;
    ensure!(
        v.providers.contains(Capability::ProjectedDocuments),
        "Expected a projected language service"
    );
    Ok(v)
}
pub(crate) fn check_projected(root: &Path, id: &str, version: &str) -> Result<()> {
    verify_projected(root, id, version).map(drop)
}
pub(crate) fn valid_projection_inventory(root: &Path, m: &serde_json::Value) -> bool {
    // This publisher identity is reserved for a signed provider. Keep it
    // reserved against unsigned JavaScript impersonation, independently of dispatch.
    let id = format!(
        "{}.{}",
        m["publisher"].as_str().unwrap_or_default(),
        m["name"].as_str().unwrap_or_default()
    );
    if !projected_service(m) {
        return !id.eq_ignore_ascii_case("dotdirfm.typescript");
    }
    providers(&id, m).is_ok_and(|set| set.contains(Capability::ProjectedDocuments))
        && check_inventory(root, m).is_ok()
}
fn verify_provider(root: &Path, version: &str, id: &str) -> Result<Verified> {
    verify_with_id(
        id,
        root,
        version,
        crate::open_vsx::target_platform().context("Unsupported provider platform")?,
        &publisher_key()?,
    )
}

fn publisher_key() -> Result<Vec<u8>> {
    #[cfg(test)]
    if let Some(key) = FIXTURE_KEY.with(|k| k.borrow().clone()) {
        return Ok(key);
    }
    #[cfg(test)]
    if let Some(path) = std::env::var_os("DOTDIR_TEST_JSON_PUBLIC") {
        return Ok(fs::read(path)?
            .get(12..)
            .context("Invalid test key")?
            .to_vec());
    }
    let der = STANDARD.decode(
        include_str!("../../../scripts/update-public.pem")
            .lines()
            .nth(1)
            .context("Missing publisher key")?,
    )?;
    Ok(der.get(12..).context("Invalid publisher key")?.to_vec())
}

// Inventory can reject an incompatible or forged upgrade without hashing a
// large executable on every refresh. Always verify the binary before launch.
pub(crate) fn check_inventory(root: &Path, observed: &serde_json::Value) -> Result<()> {
    ensure!(
        inventory_compatible(root, observed)?,
        "Incompatible native provider"
    );
    Ok(())
}

/// Reject invalid identities and signatures even during update discovery.
/// A verified package with retired contributions can still be replaced.
pub(crate) fn inventory_compatible(root: &Path, observed: &serde_json::Value) -> Result<bool> {
    let target = crate::open_vsx::target_platform().context("Unsupported provider platform")?;
    let signed = signed_manifest(root, &publisher_key()?)?;
    ensure!(&signed == observed, "Provider changed during discovery");
    ensure!(
        signed["dotdirNative"]["component"].is_object()
            || signed["dotdirNative"]["platforms"][target].is_string(),
        "No provider binary for {target}"
    );
    let id = format!(
        "{}.{}",
        signed["publisher"].as_str().context("Missing publisher")?,
        signed["name"].as_str().context("Missing name")?
    );
    Ok(providers(&id, &signed).is_ok())
}

fn signed_manifest(root: &Path, key: &[u8]) -> Result<serde_json::Value> {
    signed_payload(root, key, DOMAIN)
}
pub(crate) fn verify_grammar_manifest(root: &Path, observed: &serde_json::Value) -> Result<()> {
    let signed = signed_payload(root, &publisher_key()?, b"dotdir.grammar.package.v1\0")?;
    ensure!(
        &signed == observed,
        "Grammar manifest changed during discovery"
    );
    Ok(())
}
pub(crate) fn adapter_manifest(root: &Path) -> Result<serde_json::Value> {
    signed_payload(root, &publisher_key()?, b"dotdir.vscode.adapter.v1\0")
}
fn signed_payload(root: &Path, key: &[u8], domain: &[u8]) -> Result<serde_json::Value> {
    let path = dotdir_extension_host::discovery::portable_path(root)?;
    let raw = bytes(&path, 256 * 1024)?;
    let signature = bytes(&root.join("extension.sig"), 64)?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(&[domain, b"yaml\0", &raw].concat(), &signature)
        .map_err(|_| anyhow::anyhow!("Invalid YAML publisher signature"))?;
    dotdir_extension_host::discovery::inventory_bytes(&raw)
}

pub(crate) fn repository_declaration(
    c: &serde_json::Value,
) -> Result<Option<dotdir_vcs_api::contribution::Declaration>> {
    use dotdir_vcs_api::contribution::Declaration;
    Declaration::read(c)
}

pub(crate) fn is_schema_service(id: &str, root: &Path, m: &serde_json::Value) -> bool {
    m["contributes"]["languageService"]["protocol"] == "jsonSchemaV1"
        && providers(id, m).is_ok_and(|set| set.contains(Capability::Language))
        && check_inventory(root, m).is_ok()
}
fn providers(id: &str, m: &serde_json::Value) -> Result<Providers> {
    use Capability::*;
    let providers = Providers::parse(&m["dotdirNative"], &m["contributes"])?;
    ensure!(
        providers.contains(ComponentRuntime) == (id == component::RUNTIME),
        "Invalid component runtime identity"
    );
    component::declaration(m, &providers)?;
    for role in providers.iter() {
        match role {
            ComponentRuntime => {
                ensure!(
                    providers.iter().count() == 1
                        && m["contributes"]["componentRuntime"]["protocol"] == 1,
                    "Invalid component runtime"
                );
            }
            Archive => {
                crate::archive_registry::validate(id, m)?;
            }
            TreeSitter => {
                ensure!(
                    m["contributes"]["treeSitterGrammars"]
                        .as_array()
                        .is_some_and(|a| !a.is_empty()),
                    "Missing Tree-sitter contribution"
                );
            }
            Filesystem => {
                protocols(m)?;
            }
            Commands => {
                crate::app::native_commands::contributions(m)?;
            }
            Panel => {
                panel_title(m)?;
            }
            SourceControl => {
                ensure!(
                    repository_declaration(&m["contributes"])?.is_some(),
                    "Invalid source control declaration"
                );
            }
            Viewer => {
                let viewer = &m["contributes"]["dotdirViewer"];
                ensure!(
                    viewer["label"].is_string()
                        && viewer["extensions"]
                            .as_array()
                            .is_some_and(|a| !a.is_empty() && a.iter().all(|v| v.is_string())),
                    "Invalid viewer contribution"
                );
            }
            Language => {
                if m["contributes"].get("languageServices").is_some() {
                    crate::native_language::validate_all(m)?;
                } else {
                    let service = &m["contributes"]["languageService"];
                    match service["protocol"].as_str() {
                        Some("jsonSchemaV1") => crate::json_language::validate(service)?,
                        Some("lspV1") => crate::native_language::validate(service)?,
                        _ => anyhow::bail!("Invalid native language service protocol"),
                    }
                }
            }
            ProjectedDocuments => {
                ensure!(
                    ["main", "browser", "dotdirQuickJs", "dotdirAdapter"]
                        .iter()
                        .all(|k| m.get(*k).is_none())
                        && m.get("contributes").is_none_or(|v| {
                            v.as_object().is_some_and(|o| {
                                o.keys().all(|key| {
                                    matches!(
                                        key.as_str(),
                                        "languages"
                                            | "languageService"
                                            | "languageServices"
                                            | "configuration"
                                    )
                                })
                            })
                        }),
                    "Invalid projected language service"
                );
                if m["contributes"].get("languageService").is_some() {
                    crate::native_language::validate(&m["contributes"]["languageService"])?;
                }
                if m["contributes"].get("languageServices").is_some() {
                    crate::native_language::validate_all(m)?;
                }
            }
            Projection => {
                let rules = m["contributes"]["dotdirVirtualDocuments"]
                    .as_array()
                    .context("Missing projection rules")?;
                ensure!(
                    rules.iter().any(|r| r["native"] == true)
                        && rules.iter().all(|r| r["version"] == 1),
                    "Unsupported native projection version"
                );
            }
        }
    }
    Ok(providers)
}

fn verify_with_id(
    id: &str,
    root: &Path,
    version: &str,
    target: &str,
    key: &[u8],
) -> Result<Verified> {
    let m = signed_manifest(root, key)?;
    dotdir_extension_host::discovery::check_manifest(root, &m)?;
    let (publisher, local) = id.split_once('.').context("Missing publisher")?;
    let name = Some(local)
        .filter(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
        .context("Expected a signed .dir provider")?;
    ensure!(
        m["publisher"] == publisher && m["name"] == name && m["version"] == version,
        "Signed provider package identity mismatch"
    );
    node_semver::Version::parse(version)?;
    let providers = providers(id, &m)?;
    ensure!(
        !m["dotdirNative"]["component"].is_object(),
        "Expected a native executable"
    );
    let grammar = providers.contains(Capability::TreeSitter);
    let native = &m["dotdirNative"];
    let expected = native["platforms"][target]
        .as_str()
        .with_context(|| format!("No provider binary for {target}"))?;
    let bin = root.join("bin");
    let platform = bin.join(target);
    for dir in [root, bin.as_path(), platform.as_path()] {
        ensure!(
            dir.symlink_metadata()?.is_dir(),
            "Linked native package directories are not allowed"
        );
    }
    let binary = if grammar {
        platform.join(libloading::library_filename("dotdir_tree_sitter"))
    } else {
        platform.join(format!("dotdir-{name}{}", std::env::consts::EXE_SUFFIX))
    };
    let digest = hash(&binary)?;
    ensure!(
        digest == expected,
        "provider executable does not match the signed package"
    );
    Ok(Verified {
        manifest_digest: m["dotdirManifestSha256"].clone(),
        permissions: serde_json::from_value(
            m.get("dotdirPermissions")
                .cloned()
                .unwrap_or_else(|| serde_json::json!([])),
        )?,
        binary,
        digest,
        providers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    #[test]
    fn retired_provider_is_updatable_but_cannot_activate() -> Result<()> {
        use crate::open_vsx as market;
        let Some(target) = market::target_platform() else {
            return Ok(());
        };
        let dir = tempfile::tempdir()?;
        let outer = dir.path().join(format!("example.history-1.0.0-{target}"));
        let root = outer.join("extension");
        fs::create_dir_all(&root)?;
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        FIXTURE_KEY.with(|key| *key.borrow_mut() = Some(pair.public_key().as_ref().to_vec()));
        let manifest = serde_json::json!({
            "publisher":"example","name":"history","version":"1.0.0",
            "dotdirNative":{"protocol":1,"capabilities":["sourceControl"],"platforms":{(target):"0".repeat(64)}},
            "contributes":{"obsoleteProvider":{"version":1}}
        });
        sign_fixture(&root, &manifest, &pair)?;
        assert!(market::installed(dir.path()).is_empty());
        fs::write(
            outer.join(".dotdir-vsixmanifest"),
            format!(
                r#"<PackageManifest><Metadata><Identity Publisher="example" Id="history" Version="1.0.0" TargetPlatform="{target}"/></Metadata></PackageManifest>"#
            ),
        )?;
        let all = market::installed(dir.path());
        assert!(all["example.history"].incompatible);
        assert!(market::package_in(&outer).is_none());
        assert!(market::discover_package(&outer).is_none());
        fs::write(root.join("extension.sig"), [0; 64])?;
        assert!(market::installed(dir.path()).is_empty());
        FIXTURE_KEY.with(|key| *key.borrow_mut() = None);
        Ok(())
    }

    #[test]
    fn schema_service_requires_the_json_protocol() {
        let manifest = serde_json::json!({
            "dotdirNative": {"protocol": 1, "capabilities": ["language"]},
            "contributes": {"languageService": {
                "protocol": "lspV1",
                "languages": ["fixture"]
            }}
        });
        assert!(!is_schema_service(
            "example.fixture",
            Path::new("."),
            &manifest
        ));
    }

    #[test]
    fn accepts_yaml_toml_and_json_language_manifests() {
        for (name, id, language) in [
            ("yaml", "dotdirfm.yaml", "yaml"),
            ("toml", "dotdirfm.toml", "toml"),
            ("json", "dotdirfm.json", "json5"),
        ] {
            let mut manifest = dotdir_extension_api::manifest_str(match name {
                "yaml" => include_str!("../../../extensions/marketplace/yaml/extension.yaml"),
                "toml" => include_str!("../../../extensions/marketplace/toml/extension.yaml"),
                _ => include_str!("../../../extensions/marketplace/json/extension.yaml"),
            })
            .unwrap();
            manifest["dotdirNative"] = manifest["native"].clone();
            assert!(
                providers(id, &manifest)
                    .unwrap()
                    .contains(Capability::Language)
            );
            let services =
                crate::native_language::Service::from_manifest_all(id, Path::new("."), &manifest);
            assert_eq!(services.len(), if name == "yaml" { 2 } else { 1 }, "{name}");
            assert!(
                services.iter().any(|service| service.supports(language)),
                "{name}"
            );
        }
    }

    #[test]
    fn accepts_multiple_language_services_in_one_manifest() {
        let mut manifest = serde_json::json!({
            "dotdirNative": {"protocol": 1, "capabilities": ["language"]},
            "contributes": {
                "languages": [
                    {"id": "json", "extensions": [".json"]},
                    {"id": "json5", "extensions": [".json5"]}
                ],
                "languageServices": [
                    {"protocol": "lspV1", "languages": ["json"], "role": "companion", "serve": "serve-json"},
                    {"protocol": "lspV1", "languages": ["json5"], "serve": "serve-json5"}
                ]
            }
        });
        assert!(
            providers("dotdirfm.json", &manifest)
                .unwrap()
                .contains(Capability::Language)
        );
        let services = crate::native_language::Service::from_manifest_all(
            "dotdirfm.json",
            Path::new("."),
            &manifest,
        );
        assert_eq!(services.len(), 2);
        assert_eq!(services[0].key, "dotdirfm.json#serve-json");
        assert_eq!(services[1].key, "dotdirfm.json#serve-json5");
        manifest["contributes"]["languageServices"][0]["protocol"] =
            serde_json::json!("jsonSchemaV1");
        assert!(providers("dotdirfm.json", &manifest).is_err());
    }

    #[test]
    fn accepts_the_rust_language_service_manifest() {
        let mut manifest = dotdir_extension_api::manifest_str(include_str!(
            "../../../extensions/marketplace/rust/extension.yaml"
        ))
        .unwrap();
        manifest["dotdirNative"] = manifest["native"].clone();
        assert!(
            providers("dotdirfm.rust", &manifest)
                .unwrap()
                .contains(Capability::Language)
        );
        assert!(!is_schema_service(
            "dotdirfm.rust",
            Path::new("."),
            &manifest
        ));
        let service = crate::native_language::Service::from_manifest(
            "dotdirfm.rust",
            Path::new("."),
            &manifest,
        )
        .expect("language service");
        assert!(!service.projected);
        assert_eq!(service.language(Path::new("src/lib.rs")), Some("rust"));
        assert_eq!(
            service.executable_setting.as_deref(),
            Some("rust-analyzer.server.path")
        );
        assert_eq!(service.settings_prefixes, ["rust-analyzer."]);
        assert_eq!(service.excluded_settings, ["rust-analyzer.server.path"]);
    }

    #[test]
    fn accepts_the_typescript_language_service_manifest() {
        let mut manifest = dotdir_extension_api::manifest_str(include_str!(
            "../../../extensions/marketplace/typescript/extension.yaml"
        ))
        .unwrap();
        manifest["dotdirNative"] = manifest["native"].clone();
        assert!(
            providers("dotdirfm.typescript", &manifest)
                .unwrap()
                .contains(Capability::ProjectedDocuments)
        );
        let service = crate::native_language::Service::from_manifest(
            "dotdirfm.typescript",
            Path::new("."),
            &manifest,
        )
        .expect("language service");
        assert!(service.projected);
        assert_eq!(service.language(Path::new("file.ts")), Some("typescript"));
        assert_eq!(service.uri_aliases["typescriptreact"], "tsx");
        assert_eq!(
            service.provider_setting.as_deref(),
            Some("editor.typescriptProvider")
        );
    }

    #[test]
    fn binds_identity_protocol_platform_and_executable() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let bin = root.join("bin/test");
        fs::create_dir_all(&bin)?;
        let path = bin.join(format!("dotdir-typescript{}", std::env::consts::EXE_SUFFIX));
        fs::write(&path, b"fixture")?;
        let mut m: serde_json::Value = inventory_fixture(MANIFEST)?;
        m["dotdirNative"]["platforms"]["test"] = hash(&path)?.into();
        let version = m["version"].as_str().unwrap().to_owned();
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let key = pair.public_key().as_ref();
        let sign = |m: &serde_json::Value| sign_fixture(root, m, &pair);
        sign(&m)?;
        let library = bin.join(libloading::library_filename("dotdir_tree_sitter"));
        fs::copy(&path, &library)?;
        let grammar = serde_json::json!({"publisher":"other","name":"languages","version":"1.0.0",
            "dotdirNative":{"protocol":1,"capabilities":["treeSitter"],"platforms":{"test":hash(&library)?}},
            "contributes":{"treeSitterGrammars":[{"language":"rust"}]}});
        sign(&grammar)?;
        verify_with_id("other.languages", root, "1.0.0", "test", key)?;
        fs::write(&library, b"tampered")?;
        assert!(verify_with_id("other.languages", root, "1.0.0", "test", key).is_err());
        sign(&m)?;
        let mut panel: serde_json::Value = inventory_fixture(include_str!(
            "../../../extensions/marketplace/processes/extension.yaml"
        ))?;
        let worker = bin.join(format!("dotdir-processes{}", std::env::consts::EXE_SUFFIX));
        fs::copy(&path, &worker)?;
        panel["dotdirNative"]["platforms"]["test"] = hash(&worker)?.into();
        let panel_version = panel["version"].as_str().unwrap().to_owned();
        sign(&panel)?;
        verify_with_id("dotdirfm.processes", root, &panel_version, "test", key)?;
        let mut alternate = panel.clone();
        alternate["publisher"] = "other".into();
        alternate["name"] = "alternate".into();
        fs::copy(
            &worker,
            bin.join(format!("dotdir-alternate{}", std::env::consts::EXE_SUFFIX)),
        )?;
        sign(&alternate)?;
        verify_with_id("other.alternate", root, &panel_version, "test", key)?;
        alternate["contributes"]["dotdirViewer"] =
            serde_json::json!({"label":"Process log","extensions":["log"]});
        sign(&alternate)?;
        assert!(verify_with_id("other.alternate", root, &panel_version, "test", key).is_err());
        alternate["dotdirNative"]["capabilities"] = serde_json::json!(["viewer", "panel"]);
        sign(&alternate)?;
        let mixed = verify_with_id("other.alternate", root, &panel_version, "test", key)?;
        assert!(mixed.providers.contains(Capability::Viewer));
        assert!(mixed.providers.contains(Capability::Panel));
        alternate["contributes"]["virtualPanel"]["title"] = "".into();
        sign(&alternate)?;
        assert!(verify_with_id("other.alternate", root, &panel_version, "test", key).is_err());
        alternate["contributes"] = serde_json::json!({"remoteProtocols":{
            "example":{"label":"Storage","fields":[{"id":"endpoint","label":"Endpoint"}]}
        }});
        alternate["dotdirNative"]["capabilities"] = serde_json::json!(["filesystem"]);
        sign(&alternate)?;
        verify_with_id("other.alternate", root, &panel_version, "test", key)?;
        assert_eq!(
            protocols(&alternate)?.into_keys().collect::<Vec<_>>(),
            vec!["example".to_owned()]
        );
        alternate["contributes"]["remoteProtocols"]["example"]["label"] = "".into();
        sign(&alternate)?;
        assert!(verify_with_id("other.alternate", root, &panel_version, "test", key).is_err());
        panel["dotdirNative"]["capabilities"] = serde_json::json!(["viewer"]);
        sign(&panel)?;
        assert!(verify_with_id("dotdirfm.processes", root, &panel_version, "test", key).is_err());
        sign(&m)?;
        let verified = verify_with_id(ID, root, &version, "test", key)?;
        assert_eq!(verified.binary, path);
        assert_eq!(verified.digest, hash(&path)?);
        assert!(verify_with_id(ID, root, "9.9.9", "test", key).is_err());
        assert!(verify_with_id(ID, root, &version, "other", key).is_err());
        assert!(verify_with_id(ID, root, &version, "test", &[0; 32]).is_err());
        fs::write(&path, b"changed")?;
        assert!(verify_with_id(ID, root, &version, "test", key).is_err());
        fs::write(&path, b"fixture")?;
        let file = root.join("extension.yaml");
        fs::write(&file, b"{}")?;
        assert!(verify_with_id(ID, root, &version, "test", key).is_err());
        fs::remove_file(&file)?;
        assert!(verify_with_id(ID, root, &version, "test", key).is_err());
        sign(&m)?;
        fs::write(root.join("package.json"), b"{}")?;
        assert!(verify_with_id(ID, root, &version, "test", key).is_err());
        fs::remove_file(root.join("package.json"))?;
        m["dotdirNative"]["protocol"] = 2.into();
        sign(&m)?;
        assert!(verify_with_id(ID, root, &version, "test", key).is_err());

        let mut svn: serde_json::Value = inventory_fixture(include_str!(
            "../../../extensions/marketplace/svn/extension.yaml"
        ))?;
        let svn_binary = bin.join(format!("dotdir-svn{}", std::env::consts::EXE_SUFFIX));
        fs::write(&svn_binary, b"svn fixture")?;
        svn["dotdirNative"]["platforms"]["test"] = hash(&svn_binary)?.into();
        let svn_version = svn["version"].as_str().unwrap().to_owned();
        sign(&svn)?;
        assert_eq!(
            verify_with_id("dotdirfm.svn", root, &svn_version, "test", key)?.binary,
            svn_binary
        );
        svn["contributes"]["dotdirSourceControl"]["marker"] = "../.svn".into();
        sign(&svn)?;
        assert!(verify_with_id("dotdirfm.svn", root, &svn_version, "test", key).is_err());
        Ok(())
    }
}

fn disabled_marker(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!(
        ".projected-{:x}-disabled",
        Sha256::digest(id.as_bytes())
    ))
}
pub fn disabled(dir: &Path, id: &str) -> bool {
    !matches!(disabled_marker(dir, id).try_exists(), Ok(false))
}
pub fn set_disabled(dir: &Path, id: &str, value: bool) -> Result<()> {
    let marker = disabled_marker(dir, id);
    if value {
        fs::write(marker, b"")?
    } else if marker.try_exists()? {
        fs::remove_file(marker)?
    }
    Ok(())
}
#[cfg(test)]
pub(crate) fn installed_package(dir: &Path) -> Result<crate::open_vsx::Installed> {
    select_projected(dir, &crate::policy::current())
}
#[cfg(test)]
fn select_projected(
    dir: &Path,
    policy: &crate::policy::Snapshot,
) -> Result<crate::open_vsx::Installed> {
    let mut providers = crate::open_vsx::installed(dir)
        .into_iter()
        .filter(|(id, p)| {
            p.projected && !disabled(dir, id) && crate::open_vsx::verify_install(p, policy).is_ok()
        });
    let (_, package) = providers.next().context(
        "Install and enable a native language provider from the DotDir Marketplace (F11)",
    )?;
    ensure!(
        providers.next().is_none(),
        "Multiple native language providers are enabled. Keep one enabled in Extensions."
    );
    Ok(package)
}
#[cfg(test)]
pub fn resolve(dir: &Path) -> Result<PathBuf> {
    let package = installed_package(dir)?;
    let verified = verify_projected(&package.root, &package.entry.id(), &package.entry.version)?;
    cache_binary(dir, verified)
}
pub(crate) fn language_binary(root: &Path, id: &str) -> Result<PathBuf> {
    provider_binary(root, id, Capability::Language)
}
pub(crate) fn projected_binary(root: &Path, id: &str, version: &str) -> Result<PathBuf> {
    let verified = verify_projected(root, id, version)?;
    let directory = root.parent().context("Missing extensions directory")?;
    cache_binary(directory, verified)
}
/// Native entry points that use a dedicated protocol instead of provider_api::Worker.
pub(crate) fn worker_command(binary: &Path) -> std::process::Command {
    let mut command = crate::extension_adapter::background_command(binary);
    command.env("DOTDIR_LOCALE", dotdir_i18n::locale());
    command
}

pub(crate) fn provider_binary(root: &Path, id: &str, role: Capability) -> Result<PathBuf> {
    Ok(provider_launch(root, id, role)?.binary)
}
pub(crate) struct ProviderLaunch {
    pub binary: PathBuf,
    pub permissions: dotdir_extension_api::access::Permissions,
    pub digest: serde_json::Value,
    pub component: Option<component::Component>,
}
pub(crate) fn provider_launch(root: &Path, id: &str, role: Capability) -> Result<ProviderLaunch> {
    let parent = root.parent().context("Missing package directory")?;
    let package =
        crate::open_vsx::package_in(parent).context("Missing installed native package")?;
    ensure!(
        package.root == root && package.entry.id() == id,
        "Projection identity mismatch"
    );
    crate::open_vsx::verify_install(&package, &crate::policy::current())?;
    let directory = parent.parent().context("Missing extension directory")?;
    if let Some(guest) = component::verified(root, id, &package.entry.version)? {
        return guest.launch(directory, role);
    }
    let verified = verify_provider(root, &package.entry.version, id)?;
    ensure!(
        verified.providers.contains(role),
        "Wrong native service launcher"
    );
    let grants = verified.permissions.clone();
    let digest = verified.manifest_digest.clone();
    let directory = crate::profile::config().join("extensions");
    #[cfg(test)]
    let directory = if FIXTURE_KEY.with(|key| key.borrow().is_some()) {
        parent.parent().context("Fixture profile")?.to_owned()
    } else {
        directory
    };

    Ok(ProviderLaunch {
        binary: cache_binary(&directory, verified)?,
        permissions: grants,
        digest,
        component: None,
    })
}
/// Registrations come from one policy-filtered, signature-verified refresh.
#[derive(Default)]
pub(crate) struct Services {
    pub grammars: crate::wasm_grammars::Catalog,
    entries: Vec<(Service, Providers, serde_json::Value)>,
    remotes: std::collections::BTreeMap<String, (RemoteProtocol, Service)>,
}
#[test]
fn manifest_translations_only_change_display_fields() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/marketplace/remote");
    let msg = crate::vscode_nls::Locale::detect(Some("ru")).manifest(&root);
    let mut group = serde_json::json!({"fields":[{"id":"%ftp.fields.2.label%", "label":"%ftp.fields.2.label%", "value":"%ftp.fields.2.label%"}]});
    localize_fields(&mut group, &msg);
    let field = &group["fields"][0];
    assert_eq!(field["label"], "Имя пользователя");
    assert_eq!(field["id"], "%ftp.fields.2.label%");
    assert_eq!(field["value"], "%ftp.fields.2.label%");
}

fn localize_fields(value: &mut serde_json::Value, messages: &crate::vscode_nls::ManifestMessages) {
    match value {
        serde_json::Value::Object(fields) => {
            for (key, value) in fields {
                if matches!(key.as_str(), "label" | "title") && value.is_string() {
                    messages.localize(value);
                } else {
                    localize_fields(value, messages);
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                localize_fields(item, messages);
            }
        }
        _ => {}
    }
}

pub(crate) const REMOTE_ID: &str = "dotdirfm.remote";
// 1.2.0 advertises SFTP but enforces the parser's ten-second handshake
// timeout even while the user is answering a desktop password prompt.
const SSH_MINIMUM: node_semver::Version = node_semver::Version::new(1, 2, 1);

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SshRequirement {
    Unavailable,
    Update(node_semver::Version),
}
impl SshRequirement {
    pub fn message(&self) -> String {
        let minimum = SSH_MINIMUM.to_string();
        match self {
            Self::Unavailable => crate::tr!("ssh-install-remote", minimum = minimum),
            Self::Update(installed) => crate::tr!(
                "ssh-update-remote",
                installed = installed.to_string(),
                minimum = minimum
            ),
        }
    }
}

impl Services {
    // Consult the active registration, not merely the newest directory on disk.
    pub fn ssh_requirement(&self) -> Option<SshRequirement> {
        let version = self.remotes.get("sftp").and_then(|(_, owner)| {
            if owner.id != REMOTE_ID {
                return None;
            }
            self.matching(Capability::Filesystem)
                .find(|(s, _)| *s == owner)
                .and_then(|(_, manifest)| manifest["version"].as_str())
                .and_then(crate::extension_inventory::version_key)
        });
        match version {
            Some(v) if v >= SSH_MINIMUM => None,
            Some(v) => Some(SshRequirement::Update(v)),
            None => Some(SshRequirement::Unavailable),
        }
    }
    pub fn from_packages(
        directory: &Path,
        packages: &crate::extension_inventory::Packages,
        enabled: &[String],
        mut diagnostic: impl FnMut(String),
    ) -> Self {
        let mut result = Self::default();
        for (id, (_, root, manifest)) in packages {
            let active = if projected_service(manifest) {
                !disabled(directory, id)
            } else {
                enabled.iter().any(|entry| entry.eq_ignore_ascii_case(id))
            };
            if active && manifest["dotdirManifestSha256"].is_string() {
                for rule in manifest["contributes"]["wasmGrammars"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(16)
                {
                    let Some(language) = rule["language"].as_str() else {
                        continue;
                    };
                    if !result.grammars.contains_key(language) {
                        match crate::wasm_grammars::load(root, manifest, rule) {
                            Ok(grammar) => {
                                result.grammars.insert(language.to_owned(), grammar);
                            }
                            Err(e) => diagnostic(format!("{id}: {e:#}")),
                        }
                    }
                }
            }
            if !active
                || !manifest["dotdirNative"].is_object()
                || !manifest["dotdirManifestSha256"].is_string()
            {
                continue;
            }
            let roles = match providers(id, manifest) {
                Ok(roles) => roles,
                Err(e) => {
                    diagnostic(format!("{id}: {e:#}"));
                    continue;
                }
            };
            let service = Service {
                id: id.clone(),
                root: root.clone(),
            };
            // Localize only presentation fields after validating the signed package.
            // Never substitute a translated protocol, choice value, path, or command.
            let mut display = manifest.clone();
            if let Some(groups) = display.get_mut("contributes") {
                let messages =
                    crate::vscode_nls::Locale::detect(Some(dotdir_i18n::locale())).manifest(root);
                for key in ["virtualPanel", "remoteProtocols", "archiveFormat"] {
                    if let Some(group) = groups.get_mut(key) {
                        localize_fields(group, &messages);
                    }
                }
            }
            if roles.contains(Capability::Filesystem)
                && let Ok(map) = protocols(&display)
            {
                for (scheme, protocol) in map {
                    use std::collections::btree_map::Entry;
                    match result.remotes.entry(scheme) {
                        Entry::Vacant(slot) => {
                            slot.insert((protocol, service.clone()));
                        }
                        Entry::Occupied(slot) => diagnostic(format!(
                            "{id}: {} already registered by {}",
                            slot.key(),
                            slot.get().1.id
                        )),
                    }
                }
            }
            result.entries.push((service, roles, display));
        }
        result
    }
    pub fn matching(
        &self,
        role: Capability,
    ) -> impl Iterator<Item = (&Service, &serde_json::Value)> {
        self.entries
            .iter()
            .filter(move |(_, roles, _)| roles.contains(role))
            .map(|(owner, _, manifest)| (owner, manifest))
    }
    pub fn provides(&self, owner: &str, role: Capability) -> bool {
        self.matching(role).any(|(service, _)| service.id == owner)
    }
    pub(crate) fn panels(&self) -> impl Iterator<Item = (&Service, &str)> {
        self.matching(Capability::Panel)
            .filter_map(|(service, m)| Some((service, panel_title(m).ok()?)))
    }
    pub fn remote_protocols(&self) -> std::collections::BTreeMap<String, RemoteProtocol> {
        self.remotes
            .iter()
            .map(|(scheme, (protocol, _))| (scheme.clone(), protocol.clone()))
            .collect()
    }
    pub fn remote_packages(
        &self,
    ) -> std::collections::BTreeMap<String, crate::filesystems::RemotePackage> {
        self.remotes
            .iter()
            .map(|(scheme, (_, service))| {
                let Service { id, root } = service.clone();
                let ssh_prompts = id == REMOTE_ID && scheme == "sftp";
                // Enforce the same minimum for restored tabs, direct URIs and
                // background operations which never go through a connection form.
                let blocked = ssh_prompts.then(|| self.ssh_requirement()).flatten();
                let binary = Arc::new(move || {
                    if let Some(reason) = &blocked {
                        anyhow::bail!(reason.message());
                    }
                    provider_binary(&root, &id, Capability::Filesystem)
                });
                (
                    scheme.clone(),
                    crate::filesystems::RemotePackage {
                        binary,
                        ssh_prompts,
                    },
                )
            })
            .collect()
    }
    pub(crate) fn discover(directory: &Path, enabled: &[String]) -> Self {
        let (packages, _) = crate::extension_inventory::approved_packages(
            directory,
            None,
            &crate::policy::current(),
        );
        Self::from_packages(directory, &packages, enabled, |e| eprintln!("{e}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Service {
    pub id: String,
    pub root: PathBuf,
}
impl Service {
    pub fn language_binary(&self) -> Result<PathBuf> {
        language_binary(&self.root, &self.id)
    }
    #[cfg(test)]
    pub fn binary(&self) -> Result<PathBuf> {
        provider_binary(&self.root, &self.id, Capability::Panel)
    }
}

#[derive(Clone, Debug, serde::Deserialize)]
pub(crate) struct RemoteProtocol {
    pub label: String,
    #[serde(default)]
    pub fields: Vec<RemoteField>,
}

#[derive(Clone, Debug, serde::Deserialize)]
pub(crate) struct RemoteField {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub schemes: Vec<String>,
    #[serde(default)]
    pub default: String,
}

fn valid_scheme(scheme: &str) -> bool {
    !scheme.is_empty()
        && scheme.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.')
        })
}

fn protocols(m: &serde_json::Value) -> Result<std::collections::BTreeMap<String, RemoteProtocol>> {
    let map = m["contributes"]["remoteProtocols"]
        .as_object()
        .context("Missing remote protocols")?;
    ensure!(!map.is_empty(), "Invalid remote protocol");
    let mut result = std::collections::BTreeMap::new();
    for (scheme, value) in map {
        ensure!(valid_scheme(scheme), "Invalid remote protocol scheme");
        let protocol: RemoteProtocol =
            serde_json::from_value(value.clone()).context("Invalid remote protocol")?;
        ensure!(
            !protocol.label.trim().is_empty() && protocol.label.len() <= 128,
            "Invalid remote protocol label"
        );
        let mut fields = std::collections::BTreeSet::new();
        let mut secrets = 0;
        for field in &protocol.fields {
            ensure!(
                !field.id.is_empty()
                    && field.id.len() <= 64
                    && !matches!(field.id.as_str(), "protocol" | "name" | "credentialId")
                    && field
                        .id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
                "Invalid remote protocol field"
            );
            ensure!(fields.insert(&field.id), "Duplicate remote protocol field");
            ensure!(
                !field.label.trim().is_empty() && field.label.len() <= 128,
                "Invalid remote protocol field label"
            );
            ensure!(
                field.schemes.iter().all(|scheme| valid_scheme(scheme)),
                "Invalid remote protocol field scheme"
            );
            if field.secret {
                secrets += 1;
            }
        }
        ensure!(secrets <= 1, "A remote protocol has multiple secret fields");
        result.insert(scheme.clone(), protocol);
    }
    Ok(result)
}

pub fn check_provider(root: &Path, id: &str, version: &str) -> Result<()> {
    if component::verified(root, id, version)?.is_none() {
        verify_provider(root, version, id)?;
    }
    Ok(())
}
fn cache_binary(dir: &Path, verified: Verified) -> Result<PathBuf> {
    // Keep running executables outside the install tree so Windows can replace packages.
    let cache = dir
        .parent()
        .context("Missing profile")?
        .join("native-cache");
    fs::create_dir_all(&cache)?;
    let target = cache.join(format!(
        "provider-{}{}",
        verified.digest,
        if verified
            .binary
            .to_string_lossy()
            .ends_with(std::env::consts::DLL_SUFFIX)
        {
            std::env::consts::DLL_SUFFIX
        } else {
            std::env::consts::EXE_SUFFIX
        }
    ));
    if !target.try_exists()? {
        let temp = tempfile::NamedTempFile::new_in(&cache)?;
        fs::copy(verified.binary, temp.path())?;
        ensure!(
            hash(temp.path())? == verified.digest,
            "Provider changed during installation"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o700))?;
        }
        if let Err(e) = temp.persist_noclobber(&target)
            && !target.try_exists()?
        {
            return Err(e.error.into());
        }
    }
    ensure!(
        hash(&target)? == verified.digest,
        "Cached provider failed verification"
    );
    Ok(target)
}

#[test]
fn fresh_profiles_and_legacy_descriptors_require_a_marketplace_install() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("extensions");
    assert!(
        resolve(&dir)
            .unwrap_err()
            .to_string()
            .contains("Marketplace")
    );
    assert!(!dir.exists());
    let legacy = dir.join("old-provider").join("extension");
    fs::create_dir_all(&legacy)?;
    fs::write(
        legacy.join("package.json"),
        serde_json::to_vec(&inventory_fixture(MANIFEST)?)?,
    )?;
    assert!(!crate::open_vsx::installed(&dir).contains_key(ID));
    let (approved, _) =
        crate::extension_inventory::approved_packages(&dir, None, &crate::policy::current());
    assert!(!approved.contains_key(ID));
    assert!(
        resolve(&dir)
            .unwrap_err()
            .to_string()
            .contains("Marketplace")
    );
    Ok(())
}

// Probe a private executable copy only after policy and signature checks.
// The unpacked package stays byte-for-byte identical to its receipt.
pub fn probe(root: &Path, id: &str, version: &str) -> Result<()> {
    let verified = verify_projected(root, id, version)?;
    let dir = tempfile::tempdir_in(root.parent().context("Missing staging directory")?)?;
    let exe = dir
        .path()
        .join(format!("provider{}", std::env::consts::EXE_SUFFIX));
    fs::copy(verified.binary, &exe)?;
    ensure!(
        hash(&exe)? == verified.digest,
        "Provider changed while staging"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700))?;
    }
    describe(&exe, id, version)
}

fn describe(exe: &Path, id: &str, version: &str) -> Result<()> {
    use std::{
        process::Stdio,
        time::{Duration, Instant},
    };
    let mut child = crate::extension_adapter::background_command(exe)
        .args([dotdir_language_protocol::PROTOCOL, "describe"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Cannot start the native language provider")?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Native language provider startup timed out");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    ensure!(
        status.success(),
        "Native language startup check failed ({status})"
    );
    let info: serde_json::Value = serde_json::from_reader(
        child
            .stdout
            .take()
            .context("Missing provider response")?
            .take(4096),
    )?;
    ensure!(
        info["id"] == id
            && info["version"] == version
            && info["protocol"] == 1
            && [
                "projectedDocuments",
                "standardLibraries",
                "readOnlyWorkspace"
            ]
            .iter()
            .all(|required| info["capabilities"]
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v == *required))),
        "Native language provider reported incompatible identity, version or capabilities"
    );
    Ok(())
}

#[test]
#[ignore = "requires an ephemeral signed VSIX and its test public key"]
fn offline_provider_roundtrip() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("extensions");
    let archive = PathBuf::from(std::env::var("DOTDIR_TEST_VSIX")?);
    // An arbitrary test publisher must be rejected by the production trust root.
    assert!(crate::open_vsx::install_from_vsix(&archive, &dir).is_err());
    let der = fs::read(std::env::var("DOTDIR_TEST_PUBLIC_DER")?)?;
    FIXTURE_KEY.with(|k| *k.borrow_mut() = Some(der[12..].to_vec()));
    let package = crate::open_vsx::install_from_vsix(&archive, &dir)?;
    let run = || resolve(&dir);
    let exe = run()?;
    describe(&exe, &package.entry.id(), &package.entry.version)?;
    assert!(describe(&exe, &package.entry.id(), "0.0.0").is_err());
    set_disabled(&dir, ID, true)?;
    assert!(run().is_err());
    set_disabled(&dir, ID, false)?;
    fs::write(package.root.join("extension.sig"), [0; 64])?;
    assert!(run().is_err());
    FIXTURE_KEY.with(|k| *k.borrow_mut() = None);
    Ok(())
}

/// Exercise the production importer and trust root against locally packaged
/// providers. The output must be a fresh directory, never a live profile.
#[test]
#[ignore = "requires signed Git, Processes and Remote Connections packages"]
fn signed_service_packages() -> Result<()> {
    let source = PathBuf::from(
        std::env::var_os("DOTDIR_TEST_PACKAGES").context("Missing package directory")?,
    );
    let output = PathBuf::from(
        std::env::var_os("DOTDIR_TEST_FRESH_OUTPUT").context("Missing output directory")?,
    );
    fs::create_dir(&output)?;
    let dir = output.join("extensions");
    let platform = crate::open_vsx::target_platform().unwrap();
    for name in ["processes", "remote", "git"] {
        let id = format!("dotdirfm.{name}");
        let archive = source.join(format!("{id}-1.0.0-{platform}.dotdirext"));
        let package = crate::open_vsx::install_from_vsix(&archive, &dir)?;
        assert_eq!(package.entry.id(), id);
        assert!(package.requires_enablement);
        let binary = provider_binary(
            &package.root,
            &id,
            match name {
                "processes" => Capability::Panel,
                "remote" => Capability::Filesystem,
                _ => Capability::SourceControl,
            },
        )?;
        ensure!(binary.is_file(), "Missing verified binary");
        if name == "processes" {
            use dotdir_provider_api::panel::*;
            let mut worker = dotdir_provider_api::Worker::start(&binary, "panel")?;
            worker.send(&Request::Refresh {
                host: std::process::id(),
            })?;
            let Reply::Snapshot(panel) = worker.recv::<Response>()?.map_err(anyhow::Error::msg)?
            else {
                anyhow::bail!("Expected a snapshot")
            };
            panel.validate()?;
            assert!(!panel.rows.is_empty());
        }
    }
    crate::git_client::configure(&Services::discover(&dir, &["dotdirfm.git".into()]));
    ensure!(crate::git_client::available(), "Git missing after install");
    let repo = output.canonicalize()?.join("repo");
    ensure!(
        std::process::Command::new("git")
            .arg("init")
            .arg(&repo)
            .status()?
            .success(),
        "Creating Git fixture"
    );
    assert_eq!(crate::git_client::snapshot(&repo)?.count, 0);
    fs::write(repo.join("new.txt"), "test")?;
    assert_eq!(crate::git_client::snapshot(&repo)?.count, 1);
    crate::git_client::configure(&Services::default());
    assert!(!crate::git_client::available());
    Ok(())
}

/// Supply platform packages in dependency order, separated like PATH.
#[test]
#[ignore = "requires released marketplace packages in DOTDIR_TEST_NATIVE_PACKAGES"]
fn install_released_yaml_packages() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("extensions");
    let paths = std::env::var_os("DOTDIR_TEST_NATIVE_PACKAGES").context("Missing packages")?;
    for archive in std::env::split_paths(&paths) {
        let package = crate::open_vsx::install_from_vsix(&archive, &dir)
            .with_context(|| format!("Installing {}", archive.display()))?;
        let id = package.entry.id();
        ensure!(package.root.join("extension.yaml").is_file());
        ensure!(!package.root.join("package.json").exists());
        crate::open_vsx::verify_install(&package, &crate::policy::current())?;
        let manifest = dotdir_extension_host::discovery::inventory(&package.root)?;
        if manifest["dotdirNative"].is_object() {
            verify_provider(&package.root, &package.entry.version, &id)?;
        }
        let installed = crate::open_vsx::installed(&dir);
        ensure!(
            installed
                .get(&id)
                .is_some_and(|p| !p.incompatible && !p.verification_failed),
            "Installed package {id} is not usable"
        );
        if package.projected {
            let exe = resolve(&dir)?;
            describe(&exe, &id, &package.entry.version)?;
        }
        println!("Installed and verified {id} {}", package.entry.version);
    }
    Ok(())
}

#[test]
#[ignore = "requires released Git package and an isolated DOTDIR_CONFIG_DIR"]
fn repository_provider_upgrade() -> Result<()> {
    use crate::git_client as client;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    ensure!(std::env::var_os("DOTDIR_CONFIG_DIR").is_some());
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("extensions");
    let repo = tmp.path().canonicalize()?.join("repo");
    ensure!(
        std::process::Command::new("git")
            .arg("init")
            .arg(&repo)
            .status()?
            .success()
    );
    let archive = PathBuf::from(std::env::var("DOTDIR_TEST_GIT")?);
    let package = crate::open_vsx::install_from_vsix(&archive, &dir)?;
    client::configure(&Services::discover(&dir, &[package.entry.id()]));
    ensure!(client::available());
    assert_eq!(client::snapshot(&repo)?.count, 0);
    ensure!(
        crate::extension_adapter::adapter::git_request(Some(&repo), false, &serde_json::json!({}))?
            .is_array()
    );
    client::configure(&Services::discover(&dir, &[]));
    let target = crate::open_vsx::target_platform().unwrap();
    let old = verify_provider(&package.root, &package.entry.version, &package.entry.id())?;
    let root = dir.join("example.alternate-1.0.0").join("extension");
    let bin = root.join("bin").join(target);
    fs::create_dir_all(&bin)?;
    fs::copy(
        old.binary,
        bin.join(format!("dotdir-alternate{}", std::env::consts::EXE_SUFFIX)),
    )?;
    let mut m = dotdir_extension_api::manifest_str(include_str!(
        "../../../extensions/marketplace/git/extension.yaml"
    ))?;
    m["id"] = "example.alternate".into();
    m["contributes"]
        .as_object_mut()
        .unwrap()
        .remove("adapterApis");
    m["native"]["platforms"][target] = old.digest.into();
    m["contributes"]["dotdirSourceControl"]["capabilities"] = serde_json::json!(["diff"]);
    // The portable parser accepts JSON as a YAML subset.
    let bytes = serde_json::to_vec(&m)?;
    let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    FIXTURE_KEY.with(|k| *k.borrow_mut() = Some(pair.public_key().as_ref().to_vec()));
    fs::write(root.join("extension.yaml"), &bytes)?;
    fs::write(
        root.join("extension.sig"),
        pair.sign(&[DOMAIN, b"yaml\0", &bytes].concat()).as_ref(),
    )?;
    let enabled = ["example.alternate".into()];
    client::configure(&Services::discover(&dir, &enabled));
    ensure!(client::available());
    fs::write(repo.join("new.txt"), "test")?;
    assert_eq!(client::snapshot(&repo)?.count, 1);
    ensure!(client::adapter_worker(Some(&repo), "vscode.git", 1)?.is_none());
    ensure!(
        client::commit(&repo, "blocked")
            .unwrap_err()
            .to_string()
            .contains("unavailable")
    );
    fs::write(root.join("extension.sig"), [0; 64])?;
    client::configure(&Services::discover(&dir, &enabled));
    ensure!(!client::available());
    FIXTURE_KEY.with(|k| *k.borrow_mut() = None);
    Ok(())
}

#[test]
fn bundled_remote_descriptors_are_complete() -> Result<()> {
    let m: serde_json::Value = inventory_fixture(include_str!(
        "../../../extensions/marketplace/remote/extension.yaml"
    ))?;
    let protocols = protocols(&m)?;
    assert_eq!(protocols.len(), 5);
    for (scheme, protocol) in &protocols {
        assert!(!protocol.label.is_empty());
        assert!(!protocol.fields.is_empty());
        let address = if scheme == "sftp" { "host" } else { "endpoint" };
        assert!(protocol.fields.iter().any(|field| field.id == address));
    }
    Ok(())
}

#[test]
fn enabled_services_follow_signed_declarations() -> Result<()> {
    use ring::signature::{Ed25519KeyPair, KeyPair};
    let tmp = tempfile::tempdir()?;
    let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    FIXTURE_KEY.with(|k| *k.borrow_mut() = Some(pair.public_key().as_ref().to_vec()));
    let target = crate::open_vsx::target_platform().unwrap();
    for (name, raw) in [
        (
            "monitor",
            include_str!("../../../extensions/marketplace/processes/extension.yaml"),
        ),
        (
            "storage",
            include_str!("../../../extensions/marketplace/remote/extension.yaml"),
        ),
    ] {
        let mut m: serde_json::Value = inventory_fixture(raw)?;
        m["publisher"] = "example".into();
        m["name"] = name.into();
        m["dotdirNative"]["platforms"][target] = "0".repeat(64).into();
        if name == "storage" {
            m["contributes"]["remoteProtocols"] = serde_json::json!({
                "example":{"label":"Storage","fields":[{"id":"endpoint","label":"Endpoint"}]}
            });
        }
        let root = tmp.path().join(name).join("extension");
        fs::create_dir_all(&root)?;
        if name == "monitor" {
            fs::write(
                root.join("package.nls.json"),
                include_bytes!("../../../extensions/marketplace/processes/package.nls.json"),
            )?;
        }
        sign_fixture(&root, &m, &pair)?;
    }
    let enabled = ["example.monitor".into(), "example.storage".into()];
    let disabled = Services::discover(tmp.path(), &[]);
    assert!(disabled.panels().next().is_none() && disabled.remotes.is_empty());
    let inventory = Services::discover(tmp.path(), &enabled);
    let (service, title) = inventory.panels().next().unwrap();
    assert_eq!(service.id, "example.monitor");
    assert_eq!(title, "Processes");
    assert_eq!(inventory.remotes.len(), 1);
    assert_eq!(inventory.remotes["example"].1.id, "example.storage");
    assert!(
        inventory
            .remote_packages()
            .keys()
            .eq(inventory.remote_protocols().keys())
    );
    fs::write(service.root.join("extension.sig"), [0; 64])?;
    assert!(service.binary().is_err());
    assert!(
        Services::discover(tmp.path(), &enabled)
            .panels()
            .next()
            .is_none()
    );
    FIXTURE_KEY.with(|k| *k.borrow_mut() = None);
    Ok(())
}

#[test]
fn projected_service_selection_uses_signed_capabilities() -> Result<()> {
    use ring::signature::{Ed25519KeyPair, KeyPair};
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let target = crate::open_vsx::target_platform().unwrap();
    let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    FIXTURE_KEY.with(|k| *k.borrow_mut() = Some(pair.public_key().as_ref().to_vec()));
    let install = |name: &str, mixed: bool| -> Result<PathBuf> {
        let root = dir.join(name).join("extension");
        let bin = root.join("bin").join(target);
        fs::create_dir_all(&bin)?;
        let exe = bin.join(format!("dotdir-{name}{}", std::env::consts::EXE_SUFFIX));
        fs::write(&exe, b"test executable")?;
        let mut m = inventory_fixture(MANIFEST)?;
        m["publisher"] = "example".into();
        m["name"] = name.into();
        m["dotdirNative"]["platforms"][target] = hash(&exe)?.into();
        if mixed {
            m["main"] = "extension.js".into();
        }
        sign_fixture(&root, &m, &pair)?;
        Ok(root)
    };
    install("mixed", true)?;
    assert!(installed_package(dir).is_err());
    let root = install("alternative", false)?;
    assert_eq!(installed_package(dir)?.entry.id(), "example.alternative");
    assert_eq!(fs::read(resolve(dir)?)?, b"test executable");
    let mut policy = crate::policy::Snapshot::default();
    policy.policy.allowed = Some(serde_json::from_str(r#"{"example.alternative":false}"#)?);
    assert!(select_projected(dir, &policy).is_err());
    install("second", false)?;
    assert!(
        installed_package(dir)
            .err()
            .unwrap()
            .to_string()
            .contains("Multiple")
    );
    set_disabled(dir, "example.second", true)?;
    set_disabled(dir, ID, true)?;
    assert_eq!(installed_package(dir)?.entry.id(), "example.alternative");
    fs::write(root.join("extension.sig"), [0; 64])?;
    assert!(resolve(dir).is_err());
    set_disabled(dir, "example.second", false)?;
    assert_eq!(installed_package(dir)?.entry.id(), "example.second");
    FIXTURE_KEY.with(|k| *k.borrow_mut() = None);
    Ok(())
}

#[test]
fn shared_registration_scopes_services_and_reports_conflicts() {
    let dir = tempfile::tempdir().unwrap();
    let mut packages = crate::extension_inventory::Packages::new();
    for id in ["demo.a", "demo.b"] {
        packages.insert(id.to_owned(),(crate::extension_inventory::version_key("1.0.0"),dir.path().join(id),serde_json::json!({
            "dotdirManifestSha256":"fixture","dotdirNative":{"protocol":1,"capabilities":["viewer","filesystem"]},
            "contributes":{"remoteProtocols":{"fixture":{"label":"Example","fields":[{"id":"endpoint","label":"Endpoint"}]}},"dotdirViewer":{"extensions":["x"],"label":"Demo"}}
        })));
    }
    let mut errors = vec![];
    let active = Services::from_packages(
        dir.path(),
        &packages,
        &["demo.a".into(), "demo.b".into()],
        |e| errors.push(e),
    );
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(active.provides("demo.a", Capability::Viewer));
    assert_eq!(active.remotes["fixture"].1.id, "demo.a");
    let next =
        Services::from_packages(dir.path(), &packages, &["demo.b".into()], |e| panic!("{e}"));
    assert!(!next.provides("demo.a", Capability::Viewer));
    assert_eq!(next.remotes["fixture"].1.id, "demo.b");
    assert_eq!(active.remotes["fixture"].1.id, "demo.a");
}

fn panel_title(m: &serde_json::Value) -> Result<&str> {
    let title = m["contributes"]["virtualPanel"]["title"]
        .as_str()
        .context("Missing virtual panel title")?;
    ensure!(
        !title.trim().is_empty() && title.len() <= 128 && !title.chars().any(char::is_control),
        "Invalid virtual panel title"
    );
    Ok(title)
}

#[test]
fn independent_panels_require_valid_enabled_declarations() {
    let dir = tempfile::tempdir().unwrap();
    let mut packages = crate::extension_inventory::Packages::new();
    for (id, title) in [
        ("example.jobs", "Jobs"),
        ("example.queues", "Queues"),
        ("example.bad", " "),
    ] {
        packages.insert(id.to_owned(),(crate::extension_inventory::version_key("1.0.0"),dir.path().join(id),serde_json::json!({
            "dotdirManifestSha256":"fixture","dotdirNative":{"protocol":1,"capabilities":["panel"]},
            "contributes":{"virtualPanel":{"title":title}}
        })));
    }
    let off = Services::from_packages(dir.path(), &packages, &[], |_| panic!());
    assert_eq!(off.panels().count(), 0);
    let mut errors = vec![];
    let active = Services::from_packages(
        dir.path(),
        &packages,
        &packages.keys().cloned().collect::<Vec<_>>(),
        |e| errors.push(e),
    );
    assert_eq!(errors.len(), 1);
    assert_eq!(active.panels().count(), 2);
}

#[test]
fn ssh_minimum_tracks_active_provider_and_only_blocks_sftp() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let raw = include_str!("../../../extensions/marketplace/remote/extension.yaml");
    let base = inventory_fixture(raw)?;
    let inventory = |version: &str, enabled: bool| {
        let mut manifest = base.clone();
        manifest["version"] = version.into();
        let packages = std::collections::BTreeMap::from([(
            REMOTE_ID.to_owned(),
            (
                crate::extension_inventory::version_key(version),
                dir.path().to_owned(),
                manifest,
            ),
        )]);
        let enabled = if enabled {
            vec![REMOTE_ID.to_owned()]
        } else {
            vec![]
        };
        Services::from_packages(dir.path(), &packages, &enabled, |_| {})
    };
    assert_eq!(
        Services::default().ssh_requirement(),
        Some(SshRequirement::Unavailable)
    );
    assert_eq!(
        inventory("1.2.1", false).ssh_requirement(),
        Some(SshRequirement::Unavailable)
    );
    assert_eq!(
        inventory("unknown", true).ssh_requirement(),
        Some(SshRequirement::Unavailable)
    );
    for version in ["1.2.0", "1.2.1-rc.1"] {
        let services = inventory(version, true);
        let reason = services.ssh_requirement().unwrap();
        assert!(matches!(reason, SshRequirement::Update(_)));
        let packages = services.remote_packages();
        let denied = reason.message();
        assert_eq!((packages["sftp"].binary)().unwrap_err().to_string(), denied);
        // Fixture root has no executable, other protocols still reach ordinary verification.
        assert_ne!((packages["ftp"].binary)().unwrap_err().to_string(), denied);
    }
    for version in ["1.2.1", "1.2.1+build", "1.2.10", "1.10.0", "2.0.0"] {
        assert_eq!(
            inventory(version, true).ssh_requirement(),
            None,
            "{version}"
        );
    }
    Ok(())
}
