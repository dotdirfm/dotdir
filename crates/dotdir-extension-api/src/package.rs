use super::*;

pub fn valid_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

pub fn dependencies(manifest: &serde_json::Value) -> Result<BTreeMap<String, Option<String>>> {
    let normalize = |id: &str| {
        let (namespace, name) = id
            .split_once('.')
            .context("Expected a dependency extension ID")?;
        ensure!(
            valid_name(namespace) && valid_name(name),
            "Invalid dependency extension ID {id}"
        );
        Ok(id.to_ascii_lowercase())
    };
    let mut dependencies = BTreeMap::new();
    if let Some(items) = manifest.get("extensionDependencies") {
        for item in items
            .as_array()
            .context("Expected an extensionDependencies array")?
        {
            dependencies.insert(
                normalize(
                    item.as_str()
                        .context("Expected a dependency extension ID")?,
                )?,
                None,
            );
        }
    }
    if let Some(items) = manifest.get("dotdirDependencies") {
        for (id, range) in items
            .as_object()
            .context("Expected a dotdirDependencies object")?
        {
            let range = range
                .as_str()
                .context("Expected a dependency version range")?;

            node_semver::Range::parse(range)?;
            dependencies.insert(normalize(id)?, Some(range.to_owned()));
        }
    }
    Ok(dependencies)
}

pub fn identity(value: &Value) -> Result<PackageIdentity> {
    let part = |key: &str| {
        value[key]
            .as_str()
            .filter(|s| valid_name(s))
            .with_context(|| format!("Missing or invalid package {key}"))
    };
    Ok(PackageIdentity {
        publisher: part("publisher")?.into(),
        name: part("name")?.into(),
        version: value["version"]
            .as_str()
            .context("Missing package version")?
            .into(),
    })
}

pub fn runtimes(value: &Value) -> Vec<Runtime> {
    let mut result = Vec::new();
    if let Some(main) = value["main"].as_str() {
        result.push(Runtime::Node {
            main: main.into(),
            engine: value["engines"]["node"].as_str().map(str::to_owned),
        });
    }
    if let Some(main) = value["browser"].as_str() {
        result.push(Runtime::Browser { main: main.into() });
    }
    if let Some(native) = value.get("dotdirNative") {
        result.push(Runtime::Native {
            declaration: native.clone(),
        });
    }
    result
}

pub fn import(mut value: Value) -> Result<ExtensionManifest> {
    Ok(ExtensionManifest {
        identity: Identity::Package(identity(&value)?),
        display_name: value["displayName"].as_str().map(str::to_owned),
        description: value["description"].as_str().map(str::to_owned),
        api_version: None,
        runtimes: runtimes(&value),
        permissions: Default::default(),
        dependencies: dependencies(&value)?,
        contributions: match value.get_mut("contributes").map(Value::take) {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(groups)) => groups,
            _ => anyhow::bail!("Expected package contribution groups"),
        },
    })
}
