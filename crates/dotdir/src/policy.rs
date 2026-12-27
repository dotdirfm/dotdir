//! Machine policy is independent of profile, portable storage and workspace settings.
use anyhow::{Context, Result, ensure};
use serde::{
    Deserialize, Deserializer,
    de::{Error, MapAccess, Visitor},
};
use std::{
    collections::BTreeMap,
    sync::{Arc, LazyLock, RwLock},
    time::Duration,
};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Rule {
    Allow(bool),
    Channel(String),
    Versions(Vec<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rules(pub BTreeMap<String, Rule>);
impl<'de> Deserialize<'de> for Rules {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Entries;
        impl<'de> Visitor<'de> for Entries {
            type Value = Rules;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an extension policy object")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut m: M) -> Result<Rules, M::Error> {
                let mut out = BTreeMap::new();
                while let Some((key, value)) = m.next_entry::<String, Rule>()? {
                    let id = key.to_ascii_lowercase();
                    let valid = id == "*"
                        || (id.split('.').count() <= 2
                            && id.split('.').all(|s| {
                                !s.is_empty()
                                    && s.bytes().all(|b| {
                                        b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
                                    })
                            }));
                    if !valid || out.contains_key(&id) {
                        return Err(M::Error::custom(format!(
                            "invalid or duplicate extension policy key {key}"
                        )));
                    }
                    match &value {
                        Rule::Channel(s) if s != "stable" => {
                            return Err(M::Error::custom("expected stable"));
                        }
                        Rule::Versions(v)
                            if !id.contains('.')
                                || v.is_empty()
                                || v.iter().any(|s| {
                                    let (version, platform) =
                                        s.split_once('@').unwrap_or((s, "universal"));
                                    !matches!(
                                        platform,
                                        "universal"
                                            | "win32-x64"
                                            | "win32-arm64"
                                            | "win32-ia32"
                                            | "darwin-x64"
                                            | "darwin-arm64"
                                            | "linux-x64"
                                            | "linux-arm64"
                                            | "linux-armhf"
                                            | "alpine-x64"
                                            | "alpine-arm64"
                                            | "web"
                                    ) || node_semver::Version::parse(version).is_err()
                                }) =>
                        {
                            return Err(M::Error::custom(
                                "expected exact extension versions with optional @platform",
                            ));
                        }
                        _ => {}
                    }
                    out.insert(id, value);
                }
                Ok(Rules(out))
            }
        }
        d.deserialize_map(Entries)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    #[serde(rename = "AllowedExtensions", default, deserialize_with = "present")]
    pub allowed: Option<Rules>,
    #[serde(default, rename = "Distribution")]
    pub distribution: Distribution,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "PascalCase")]
pub struct Distribution {
    pub allow_extension_updates: Option<bool>,
    pub allow_node_downloads: Option<bool>,
    pub update_mode: Option<UpdateMode>,
    #[serde(default)]
    pub allowed_marketplaces: Option<Vec<String>>,
    #[serde(default)]
    pub marketplace: Option<String>,
    #[serde(default, rename = "AllowLocalVSIX")]
    pub allow_local: Option<bool>,
    #[serde(default, deserialize_with = "pins")]
    pub extension_package_hashes: Option<BTreeMap<String, String>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateMode {
    Default,
    Start,
    Manual,
    None,
}
impl UpdateMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Start => "start",
            Self::Manual => "manual",
            Self::None => "none",
        }
    }
}
impl Distribution {
    pub fn extensions(&self) -> Result<()> {
        ensure!(
            self.allow_extension_updates != Some(false),
            "Extension updates are disabled by organization policy"
        );
        Ok(())
    }
    pub fn node(&self) -> Result<()> {
        ensure!(
            self.allow_node_downloads != Some(false),
            "Node.js downloads are disabled by organization policy"
        );
        Ok(())
    }
    pub fn desktop(&self, manual: bool) -> Result<()> {
        ensure!(
            !matches!(self.update_mode, Some(UpdateMode::None))
                && (manual || self.update_mode != Some(UpdateMode::Manual)),
            "Application updates are restricted by organization policy"
        );
        Ok(())
    }
}
pub fn desktop_mode() -> Option<&'static str> {
    current()
        .policy
        .distribution
        .update_mode
        .map(UpdateMode::name)
}
#[test]
fn distribution_controls_are_independent() {
    let p: Distribution =
        serde_json::from_str(r#"{"AllowExtensionUpdates":false,"UpdateMode":"manual"}"#).unwrap();
    assert!(
        p.extensions().is_err()
            && p.node().is_ok()
            && p.desktop(false).is_err()
            && p.desktop(true).is_ok()
    );
    let bad = Snapshot::load(Err(anyhow::anyhow!("invalid")));
    let p = bad.policy.distribution;
    assert!(p.extensions().is_err() && p.node().is_err() && p.desktop(true).is_err());
}
fn pins<'de, D: Deserializer<'de>>(d: D) -> Result<Option<BTreeMap<String, String>>, D::Error> {
    struct Pins;
    impl<'de> Visitor<'de> for Pins {
        type Value = BTreeMap<String, String>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("exact package identities mapped to SHA-256 digests")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut result = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, String>()? {
                let parts = key.split('@').collect::<Vec<_>>();
                if parts.len() != 3
                    || parts.iter().any(|p| p.is_empty())
                    || !parts[0].contains('.')
                    || value.len() != 64
                    || !value.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    return Err(A::Error::custom(
                        "Invalid package identity or SHA-256 digest",
                    ));
                }
                let key = format!(
                    "{}@{}@{}",
                    parts[0].to_ascii_lowercase(),
                    parts[1],
                    parts[2]
                );
                if result.insert(key, value).is_some() {
                    return Err(A::Error::custom("Duplicate package hash"));
                }
            }
            Ok(result)
        }
    }
    d.deserialize_map(Pins).map(Some)
}
#[test]
fn malformed_pins_fail_closed() {
    for raw in ["null", "[]", r#"{"a.b@1@universal":"bad"}"#] {
        assert!(
            serde_json::from_str::<Distribution>(&format!(r#"{{"ExtensionPackageHashes":{raw}}}"#))
                .is_err()
        );
    }
    let h = "a".repeat(64);
    assert!(
        serde_json::from_str::<Distribution>(&format!(
            r#"{{"ExtensionPackageHashes":{{"a.b@1@universal":"{h}","A.B@1@universal":"{h}"}}}}"#
        ))
        .is_err()
    );
}
fn present<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Rules>, D::Error> {
    Rules::deserialize(d).map(Some)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub policy: Policy,
    pub error: Option<String>,
}
impl Snapshot {
    fn load(result: Result<Policy>) -> Self {
        match result {
            Ok(policy) => Self {
                policy,
                error: None,
            },
            Err(e) => Self {
                policy: Policy {
                    allowed: Some(Rules(BTreeMap::new())),
                    distribution: Distribution {
                        allow_extension_updates: Some(false),
                        allow_node_downloads: Some(false),
                        update_mode: Some(UpdateMode::None),
                        allow_local: Some(false),
                        allowed_marketplaces: Some(vec![]),
                        ..Default::default()
                    },
                },
                error: Some(format!("{e:#}")),
            },
        }
    }
}
static STATE: LazyLock<RwLock<Arc<Snapshot>>> =
    LazyLock::new(|| RwLock::new(Arc::new(Snapshot::load(read()))));
static USER: LazyLock<RwLock<Arc<Snapshot>>> = LazyLock::new(|| RwLock::new(Arc::default()));
pub fn set_user(settings: &crate::extension_adapter::Settings) {
    let user = Snapshot::load(match settings.configuration.get("extensions.allowed") {
        None => Ok(Policy::default()),
        Some(v) => from_string(&v.to_string()),
    });
    let mut slot = USER.write().unwrap();
    if **slot != user {
        *slot = Arc::new(user);
    }
}
pub fn current() -> Arc<Snapshot> {
    let machine = STATE.read().unwrap();
    if machine.policy.allowed.is_some() {
        return machine.clone();
    }
    let user = USER.read().unwrap();
    if machine.policy.distribution == Distribution::default() {
        return user.clone();
    }
    // Keep the effective Arc stable between polls. Windows use pointer changes
    // to restart their hosts, even when just one policy source changed.
    static EFFECTIVE: LazyLock<RwLock<Arc<Snapshot>>> =
        LazyLock::new(|| RwLock::new(Arc::default()));
    let mut effective = EFFECTIVE.write().unwrap();
    if effective.policy.allowed != user.policy.allowed
        || effective.error != user.error
        || effective.policy.distribution != machine.policy.distribution
    {
        let mut next = (**user).clone();
        next.policy.distribution = machine.policy.distribution.clone();
        *effective = Arc::new(next);
    }
    effective.clone()
}
static LAST_CHECK: LazyLock<RwLock<std::time::Instant>> =
    LazyLock::new(|| RwLock::new(std::time::Instant::now()));
pub fn start() {
    LazyLock::force(&LAST_CHECK);
    let initial = current();
    if let Some(e) = &initial.error {
        eprintln!("DotDir machine policy: {e}")
    }
    std::thread::spawn(|| {
        loop {
            std::thread::sleep(Duration::from_secs(15));
            let next = Snapshot::load(read());
            *LAST_CHECK.write().unwrap() = std::time::Instant::now();
            if **STATE.read().unwrap() != next {
                if let Some(e) = &next.error {
                    eprintln!("DotDir machine policy: {e}")
                }
                *STATE.write().unwrap() = Arc::new(next);
            }
        }
    });
}
fn from_string(raw: &str) -> Result<Policy> {
    ensure!(raw.len() <= 1048576, "AllowedExtensions exceeds 1 MiB");
    Ok(Policy {
        allowed: Some(serde_json::from_str(raw).context("invalid managed AllowedExtensions")?),
        ..Default::default()
    })
}

#[cfg(windows)]
fn read() -> Result<Policy> {
    use winreg::{RegKey, enums::*};
    let key = match RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"Software\Policies\DotDir", KEY_READ | KEY_WOW64_64KEY)
    {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Policy::default()),
        r => r.context("opening machine policy registry key")?,
    };
    read_preferences(|name| {
        let value = match key.get_raw_value(name) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            r => r.context("reading machine policy")?,
        };
        ensure!(value.vtype == REG_SZ, "expected REG_SZ");
        Ok(Some(registry_text(&value.bytes)?))
    })
}

#[cfg(any(windows, target_os = "macos", test))]
fn read_preferences(mut get: impl FnMut(&str) -> Result<Option<String>>) -> Result<Policy> {
    let mut policy = get("AllowedExtensions")?
        .as_deref()
        .map(from_string)
        .transpose()?
        .unwrap_or_default();
    if let Some(raw) = get("Distribution")? {
        ensure!(raw.len() <= 1048576, "Distribution exceeds 1 MiB");
        policy.distribution = serde_json::from_str(&raw).context("invalid Distribution")?;
    }
    Ok(policy)
}
#[cfg(any(windows, test))]
fn registry_text(bytes: &[u8]) -> Result<String> {
    ensure!(bytes.len() % 2 == 0, "invalid UTF-16 length");
    let units: Vec<_> = bytes
        .chunks_exact(2)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .collect();
    Ok(String::from_utf16(
        units.strip_suffix(&[0]).unwrap_or(&units),
    )?)
}
#[cfg(target_os = "macos")]
fn read() -> Result<Policy> {
    use core_foundation::{
        base::{CFType, TCFType},
        string::CFString,
    };
    use core_foundation_sys::preferences::*;
    let app = CFString::new("dev.dotdir.native");
    read_preferences(|name| {
        let key = CFString::new(name);
        // Copy returns an owned value. Only accept a forced preference, never defaults write.
        unsafe {
            let a = app.as_concrete_TypeRef();
            let k = key.as_concrete_TypeRef();
            ensure!(
                CFPreferencesAppSynchronize(a) != 0,
                "cannot synchronize managed preferences"
            );
            if CFPreferencesAppValueIsForced(k, a) == 0 {
                return Ok(None);
            }
            let raw = CFPreferencesCopyAppValue(k, a);
            ensure!(!raw.is_null(), "missing forced machine policy");
            let value = CFType::wrap_under_create_rule(raw);
            ensure!(
                CFPreferencesAppValueIsForced(k, a) != 0,
                "managed preference changed during read"
            );
            let string = value
                .downcast::<CFString>()
                .context("Machine policy must be a JSON string")?;
            Ok(Some(string.to_string()))
        }
    })
}
#[cfg(target_os = "linux")]
fn read() -> Result<Policy> {
    read_file(std::path::Path::new("/etc/dotdir"), 0)
}
#[cfg(all(unix, any(test, target_os = "linux")))]
fn read_file(dir: &std::path::Path, owner: u32) -> Result<Policy> {
    use std::{
        fs,
        io::{ErrorKind, Read},
        os::unix::fs::MetadataExt,
    };
    let check = |m: &fs::Metadata| -> Result<()> {
        ensure!(
            m.uid() == owner && m.mode() & 0o022 == 0,
            "unsafe policy owner or permissions"
        );
        Ok(())
    };
    let meta = match fs::symlink_metadata(dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Policy::default()),
        r => r?,
    };
    ensure!(meta.is_dir(), "expected a real policy directory");
    check(&meta)?;
    let path = dir.join("policy.json");
    let meta = match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Policy::default()),
        r => r?,
    };
    ensure!(meta.is_file(), "expected a regular policy file");
    check(&meta)?;
    let mut data = vec![];
    fs::File::open(path)?.take(1048577).read_to_end(&mut data)?;
    ensure!(data.len() <= 1048576, "policy exceeds 1 MiB");
    Ok(serde_json::from_slice(&data).context("invalid policy.json")?)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_registry_encoding() {
        let bytes: Vec<_> =
            r#"{"*":false}"#.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        assert_eq!(
            from_string(&registry_text(&bytes).unwrap()).unwrap(),
            from_string(r#"{"*":false}"#).unwrap()
        );
        assert!(registry_text(&[1]).is_err());
        assert!(registry_text(&[0, 216]).is_err());
    }
    #[test]
    fn managed_profile_matches_linux() {
        let profile = plist::Value::from_reader_xml(
            &include_bytes!("../../../packaging/enterprise/DotDir.mobileconfig")[..],
        )
        .unwrap();
        let payload = &profile.as_dictionary().unwrap()["PayloadContent"]
            .as_array()
            .unwrap()[0];
        let domains = payload.as_dictionary().unwrap()["PayloadContent"]
            .as_dictionary()
            .unwrap();
        let forced = &domains["dev.dotdir.native"].as_dictionary().unwrap()["Forced"]
            .as_array()
            .unwrap()[0];
        let prefs = forced.as_dictionary().unwrap()["mcx_preference_settings"]
            .as_dictionary()
            .unwrap();
        assert_eq!(
            from_string(prefs["AllowedExtensions"].as_string().unwrap()).unwrap(),
            serde_json::from_str(include_str!("../../../packaging/enterprise/policy.json"))
                .unwrap()
        );
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn native_preferences_can_be_queried() {
        read().unwrap();
    }
    #[test]
    fn malformed_policy_fails_closed() {
        for raw in [
            "null",
            "[]",
            "{",
            r#"{"a":true,"A":false}"#,
            r#"{"a":"latest"}"#,
            r#"{"a.b":["*@unknown"]}"#,
        ] {
            let state = Snapshot::load(from_string(raw));
            assert!(state.error.is_some(), "{raw}");
            assert!(state.policy.allowed.unwrap().0.is_empty());
        }
        assert!(serde_json::from_str::<Policy>(r#"{"AllowedExtensions":null}"#).is_err());
    }
    #[test]
    fn native_strings_match_linux_sample() {
        let policy: Policy =
            serde_json::from_str(include_str!("../../../packaging/enterprise/policy.json"))
                .unwrap();
        assert_eq!(
            policy,
            from_string(r#"{"*":false,"golang.go":"stable"}"#).unwrap()
        );
    }
    #[cfg(unix)]
    #[test]
    fn ownership_permissions_and_removal() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        let uid = dir.metadata().unwrap().uid();
        let path = dir.join("policy.json");
        std::fs::write(&path, r#"{"AllowedExtensions":{}}"#).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read_file(dir, uid).unwrap().allowed.is_some());
        assert!(read_file(dir, uid.wrapping_add(1)).is_err());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(read_file(dir, uid).is_err());
        std::fs::remove_file(&path).unwrap();
        assert_eq!(read_file(dir, uid).unwrap(), Policy::default());
        symlink("/dev/null", &path).unwrap();
        assert!(read_file(dir, uid).is_err());
    }
}

impl Rules {
    /// IDs come from package metadata. A localized display name is never an identity.
    fn permits(
        &self,
        publisher: &str,
        name: &str,
        version: &str,
        preview: bool,
        platform: Option<&str>,
    ) -> bool {
        let publisher = publisher.to_ascii_lowercase();
        let id = format!("{publisher}.{}", name.to_ascii_lowercase());
        let rule = self
            .0
            .get(&id)
            .or_else(|| self.0.get(&publisher))
            .or_else(|| self.0.get("*"));
        match rule {
            None => false,
            Some(Rule::Allow(allow)) => *allow,
            Some(Rule::Channel(channel)) => {
                channel == "stable"
                    && !preview
                    && node_semver::Version::parse(version).is_ok_and(|v| v.pre_release.is_empty())
            }
            Some(Rule::Versions(versions)) => {
                versions.iter().any(|pin| match pin.split_once('@') {
                    Some((v, p)) => version == v && platform == Some(p),
                    None => pin == version,
                })
            }
        }
    }
}

impl Snapshot {
    pub fn check(&self, entry: &crate::open_vsx::Entry) -> Result<()> {
        if self.error.is_some() {
            anyhow::bail!("Cannot read extension policy. Run Show Organization Policies in F1.")
        }
        if let Some(rules) = &self.policy.allowed {
            ensure!(
                rules.permits(
                    &entry.namespace,
                    &entry.name,
                    &entry.version,
                    entry.pre_release,
                    entry.target_platform.as_deref()
                ),
                "AllowedExtensions policy blocks {} {}. {} Run Show Organization Policies in F1.",
                entry.id(),
                entry.version,
                [
                    entry.id().to_ascii_lowercase(),
                    entry.namespace.to_ascii_lowercase(),
                    "*".into()
                ]
                .into_iter()
                .find(|key| rules.0.contains_key(key))
                .map(|key| format!("Matching rule: {key}."))
                .unwrap_or_else(|| "No approval rule matches.".into())
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod rule_tests {
    use super::*;
    #[test]
    fn exact_then_publisher_then_default() {
        let rules: Rules =
            serde_json::from_str(r#"{"*":true,"team":false,"Team.Editor":"stable"}"#).unwrap();
        assert!(rules.permits("TEAM", "editor", "1.0.0", false, None));
        assert!(!rules.permits("team", "editor", "1.0.0", true, None));
        assert!(!rules.permits("team", "editor", "1.0.0-beta.1", false, None));
        assert!(!rules.permits("team", "other", "1.0.0", false, None));
        assert!(rules.permits("else", "other", "1.0.0", true, None));
    }
    #[test]
    fn pins_require_exact_versions_and_known_platforms() {
        let rules: Rules =
            serde_json::from_str(r#"{"team.editor":["1.0.0","2.0.0@win32-x64"]}"#).unwrap();
        assert!(rules.permits("team", "editor", "1.0.0", false, None));
        assert!(rules.permits("team", "editor", "2.0.0", false, Some("win32-x64")));
        for target in [None, Some("universal"), Some("unknown"), Some("linux-x64")] {
            assert!(!rules.permits("team", "editor", "2.0.0", false, target));
        }
        assert!(!rules.permits("team", "other", "1.0.0", false, None));
        assert!(!rules.permits("team", "editor", "1.0.1", false, None));
    }
}

pub fn managed_approvals() -> Option<String> {
    let machine = STATE.read().unwrap();
    machine
        .policy
        .allowed
        .as_ref()
        .map(|_| approval_summary(&machine, true))
}

pub fn report() -> String {
    let machine = STATE.read().unwrap();
    let source = if cfg!(windows) {
        r"HKLM\Software\Policies\DotDir"
    } else if cfg!(target_os = "macos") {
        "Managed preferences for dev.dotdir.native"
    } else {
        "/etc/dotdir/policy.json"
    };
    let managed = machine.policy.allowed.is_some();
    let user = USER.read().unwrap();
    let local_blocked = machine.policy.distribution.allow_local == Some(false);
    let local = if local_blocked {
        tr_static!("policy-status-blocked")
    } else {
        tr_static!("policy-status-allowed")
    };
    let age = LAST_CHECK.read().unwrap().elapsed().as_secs();
    let status = if machine.error.is_some() {
        tr_static!("policy-status-failed")
    } else {
        tr_static!("policy-status-successful")
    };
    let distribution = &machine.policy.distribution;
    let pins = distribution
        .extension_package_hashes
        .as_ref()
        .map(|m| crate::tr!("policy-report-approved-archives", count = m.len()))
        .unwrap_or_else(|| {
            if local_blocked {
                tr_static!("policy-report-no-approved-archives").into()
            } else {
                tr_static!("policy-report-not-configured").into()
            }
        });
    let catalogs = if distribution.marketplace.is_some() {
        tr_static!("policy-report-organization-registry")
    } else if distribution
        .allowed_marketplaces
        .as_ref()
        .is_some_and(Vec::is_empty)
    {
        tr_static!("policy-status-offline")
    } else if distribution.allowed_marketplaces.is_some() {
        tr_static!("policy-status-restricted")
    } else {
        tr_static!("policy-status-default")
    };
    let updates = if distribution.extensions().is_ok() {
        tr_static!("policy-status-allowed")
    } else {
        tr_static!("policy-status-blocked")
    };
    let node = if distribution.node().is_ok() {
        tr_static!("policy-status-allowed")
    } else {
        tr_static!("policy-status-blocked")
    };
    let desktop = distribution
        .update_mode
        .map(UpdateMode::name)
        .unwrap_or(tr_static!("policy-report-user-preference"));
    let summary = approval_summary(if managed { &machine } else { &user }, managed);
    crate::tr!(
        "policy-report-local-vsix-installation-marketplaces-package-integrity",
        summary = summary.to_string(),
        local = local.to_string(),
        catalogs = catalogs.to_string(),
        pins = pins.to_string(),
        updates = updates.to_string(),
        node = node.to_string(),
        desktop = desktop.to_string(),
        source = source.to_string(),
        status = status.to_string(),
        age = age
    )
}

fn approval_summary(snapshot: &Snapshot, managed: bool) -> String {
    let Some(rules) = &snapshot.policy.allowed else {
        return tr_static!("policy-approval-summary-no-extension-approval-list-is-configured")
            .into();
    };
    let source = if managed {
        tr_static!("policy-approval-summary-managed-by-your-organization-machine-rules")
    } else {
        tr_static!("policy-approval-summary-no-machine-approval-list-using-extensions-allowed")
    };
    // Parser errors can contain arbitrary input. Never copy them into diagnostics.
    if snapshot.error.is_some() {
        return crate::tr!(
            "policy-approval-summary-extensions-are-blocked-because-the-approval",
            source = source.to_string()
        );
    }
    let mut lines = vec![
        source.to_owned(),
        String::new(),
        tr_static!("policy-approval-summary-allowed-extensions").into(),
    ];
    for (id, rule) in &rules.0 {
        let value = match rule {
            Rule::Allow(true) => tr_static!("policy-approval-summary-all-versions").into(),
            Rule::Allow(false) => "blocked".into(),
            Rule::Channel(_) => tr_static!("policy-approval-summary-stable-releases").into(),
            Rule::Versions(v) => v.join(", "),
        };
        lines.push(format!("{id} — {value}"));
    }
    if !rules.0.contains_key("*") {
        lines.push(tr_static!("policy-approval-summary-unmatched-extensions-are-blocked").into());
    }
    lines.join("\n")
}

#[test]
fn organization_report_distinguishes_sources_and_redacts_errors() {
    assert!(
        approval_summary(&Snapshot::default(), false).contains(tr_static!(
            "policy-approval-summary-no-extension-approval-list-is-configured"
        ))
    );
    let s = Snapshot::load(from_string(r#"{"sample.tool":["1.0.0"]}"#));
    assert!(approval_summary(&s, true).contains(tr_static!(
        "policy-approval-summary-managed-by-your-organization-machine-rules"
    )));
    assert!(approval_summary(&s, false).contains(tr_static!(
        "policy-approval-summary-no-machine-approval-list-using-extensions-allowed"
    )));
    assert!(approval_summary(&s, true).contains("sample.tool — 1.0.0"));
    let message = approval_summary(&Snapshot::load(Err(anyhow::anyhow!("secret"))), true);
    assert!(
        message.contains(&crate::tr!(
            "policy-approval-summary-extensions-are-blocked-because-the-approval",
            source =
                tr_static!("policy-approval-summary-managed-by-your-organization-machine-rules")
        )) && !message.contains("secret")
    );
}

impl Snapshot {
    pub fn check_local(&self) -> Result<()> {
        ensure!(
            self.policy.distribution.allow_local != Some(false),
            "Local VSIX installation is disabled by organization policy. Use an approved marketplace."
        );
        Ok(())
    }
}

#[test]
fn distribution_is_independent_of_approval_list() {
    let p = read_preferences(|key| {
        Ok((key == "Distribution").then(|| r#"{"AllowLocalVSIX":false}"#.into()))
    })
    .unwrap();
    assert!(p.allowed.is_none());
    assert!(Snapshot::load(Ok(p)).check_local().is_err());
    assert!(Snapshot::default().check_local().is_ok());
    assert!(
        Snapshot::load(read_preferences(|_| Ok(Some("invalid".into()))))
            .check_local()
            .is_err()
    );
}

impl Snapshot {
    pub fn requires_archive(&self) -> bool {
        self.policy.distribution.allow_local == Some(false)
            || self.policy.distribution.extension_package_hashes.is_some()
    }
    pub fn restricts_packages(&self) -> bool {
        self.policy.allowed.is_some() || self.requires_archive()
    }
    pub fn verify_digest(&self, entry: &crate::open_vsx::Entry, digest: &str) -> Result<()> {
        let key = format!(
            "{}@{}@{}",
            entry.id().to_ascii_lowercase(),
            entry.version,
            entry.target_platform.as_deref().unwrap_or("universal")
        );
        let expected = self
            .policy
            .distribution
            .extension_package_hashes
            .as_ref()
            .and_then(|hashes| hashes.get(&key))
            .with_context(|| {
                crate::tr!(
                    "policy-verify-digest-no-administrator-approved-sha-256-for",
                    key = key.to_string()
                )
            })?;
        ensure!(
            expected.eq_ignore_ascii_case(digest),
            "Package SHA-256 differs from organization policy for {key}"
        );
        Ok(())
    }
}

#[test]
#[ignore = "run alone with scripts/test-private-catalog.py"]
fn isolated_private_catalog() {
    let base = std::env::var("DOTDIR_TEST_CATALOG").unwrap();
    let mut snapshot = Snapshot::default();
    snapshot.policy.distribution.marketplace = Some(base.clone());
    *STATE.write().unwrap() = Arc::new(snapshot);
    for public in [
        "https://open-vsx.org/api/x",
        "https://extensions.dotdir.dev/api/x",
    ] {
        assert_eq!(
            crate::open_vsx::bytes(public, 1024)
                .unwrap_err()
                .to_string(),
            "Unexpected registry asset URL"
        );
    }
    for dotdir in [false, true] {
        use crate::open_vsx::Provider;
        let page = (if dotdir {
            Provider::DotDir
        } else {
            Provider::OpenVsx
        })
        .search("", 0)
        .unwrap();
        assert_eq!(page.extensions[0].id(), "example.private");
    }
    assert!(crate::open_vsx::bytes(&format!("{base}/api/redirect"), 1024).is_err());
}

#[test]
#[ignore = "changes process-wide machine policy, run alone"]
fn revoke_downloads_live() {
    let before = current();
    assert!(before.policy.distribution.node().is_ok());
    let mut blocked = Snapshot::default();
    blocked.policy.distribution.allow_node_downloads = Some(false);
    blocked.policy.distribution.allow_extension_updates = Some(false);
    blocked.policy.distribution.update_mode = Some(UpdateMode::None);
    *STATE.write().unwrap() = Arc::new(blocked);
    assert_eq!(desktop_mode(), Some("none"));
    assert!(
        crate::desktop_update::check(true, true)
            .err()
            .unwrap()
            .to_string()
            .contains("organization policy")
    );
    assert!(
        crate::node_runtime::releases("https://mirror.invalid", &[])
            .err()
            .unwrap()
            .to_string()
            .contains("organization policy")
    );
    assert!(
        crate::updates::versions("test.tool", None)
            .err()
            .unwrap()
            .to_string()
            .contains("organization policy")
    );
    *STATE.write().unwrap() = Arc::new(Snapshot::default());
    assert!(current().policy.distribution.node().is_ok());
}

#[cfg(test)]
pub(crate) fn set_test_machine(json: &str) {
    *STATE.write().unwrap() = Arc::new(Snapshot::load(
        serde_json::from_str(json).map_err(Into::into),
    ));
}
#[test]
fn deployment_examples_parse() {
    for raw in [
        include_str!("../../../packaging/enterprise/private.json"),
        include_str!("../../../packaging/enterprise/policy.json"),
    ] {
        let policy: Policy = serde_json::from_str(raw).unwrap();
        assert!(policy.allowed.is_some());
    }
}
