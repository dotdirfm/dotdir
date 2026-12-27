//! Portable DotDir manifest. Installation origin and linked implementations
//! belong to the host and cannot be specified by a package.
use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: u32,
    api_version: u32,
    id: String,
    name: String,
    version: String,
    description: Option<String>,
    runtime: String,
    #[serde(default)]
    permissions: access::Permissions,
    main: Option<String>,
    native: Option<Value>,
    #[serde(rename = "adapter")]
    _adapter: Option<Value>,
    #[serde(default)]
    dependencies: BTreeMap<String, String>,
    #[serde(default)]
    contributes: Map<String, Value>,
}

pub(super) fn import(value: Value) -> Result<ExtensionManifest> {
    parse(value, false)
}

impl ExtensionManifest {
    /// Source trees have no executable hashes until packaging. Never use this
    /// reader to authorize an installed program.
    pub fn source(value: Value) -> Result<Self> {
        parse(value, true)
    }
}

fn parse(value: Value, source: bool) -> Result<ExtensionManifest> {
    let m: Manifest = serde_json::from_value(value)?;
    ensure!(
        m.format == 1 && m.api_version == 1,
        "Unsupported DotDir manifest or API version"
    );
    let (publisher, name) = m.id.split_once('.').context("Expected publisher.name")?;
    ensure!(
        package::valid_name(publisher)
            && package::valid_name(name)
            && m.id == m.id.to_ascii_lowercase()
            && !m.name.trim().is_empty(),
        "Invalid DotDir identity"
    );
    node_semver::Version::parse(&m.version)?;
    let mut dependencies = Dependencies::new();
    for (id, range) in m.dependencies {
        let (publisher, name) = id
            .split_once('.')
            .context("Expected dependency publisher.name")?;
        ensure!(
            package::valid_name(publisher)
                && package::valid_name(name)
                && id == id.to_ascii_lowercase()
                && id != m.id,
            "Invalid dependency {id}"
        );
        node_semver::Range::parse(&range)?;
        dependencies.insert(id, Some(range));
    }
    ensure!(
        m.permissions.is_empty() || matches!(m.runtime.as_str(), "quickjs" | "native"),
        "Only guests may request host services"
    );
    let runtimes = match (m.runtime.as_str(), m.main, m.native) {
        ("declarative", None, None) => vec![],
        ("node", Some(main), None)
            if m.contributes
                .get("filesystems")
                .is_some_and(Value::is_array)
                && !main.contains([':', '\\'])
                && main.split('/').all(|s| !matches!(s, "" | "." | "..")) =>
        {
            vec![Runtime::Node { main, engine: None }]
        }
        ("quickjs", Some(main), None)
            if !main.contains([':', '\\'])
                && main.split('/').all(|s| !matches!(s, "" | "." | "..")) =>
        {
            vec![Runtime::QuickJs { main }]
        }
        ("native", None, Some(declaration))
            if declaration["protocol"] == 1
                && ((source
                    && declaration.get("platforms").is_none()
                    && declaration["capabilities"]
                        .as_array()
                        .is_some_and(|c| !c.is_empty() && c.iter().all(Value::is_string)))
                    || (declaration.get("platforms").is_none()
                        && declaration["component"]["sha256"]
                            .as_str()
                            .is_some_and(|s| {
                                s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
                            }))
                    || declaration["platforms"].as_object().is_some_and(|p| {
                        !p.is_empty()
                            && p.values().all(|v| {
                                v.as_str().is_some_and(|s| {
                                    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
                                })
                            })
                    })) =>
        {
            vec![Runtime::Native { declaration }]
        }
        _ => anyhow::bail!("Invalid or unsupported DotDir runtime declaration"),
    };
    Ok(ExtensionManifest {
        identity: Identity::DotDir {
            id: m.id,
            version: Some(m.version),
        },
        display_name: Some(m.name),
        description: m.description,
        api_version: Some(m.api_version),
        runtimes,
        permissions: m.permissions,
        dependencies,
        contributions: m.contributes,
    })
}
