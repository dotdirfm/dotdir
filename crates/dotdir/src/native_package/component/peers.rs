//! Bilateral settings grants. The receiving package owns the allowlist and
//! values already set by that server or the user always win.
use super::*;
use crate::native_language::Service;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Scope {
    #[serde(default)]
    initialization: Vec<String>,
    #[serde(default)]
    workspace: Vec<String>,
}

fn valid_key(key: &str) -> bool {
    key.len() <= 192
        && key.split('.').count() <= 8
        && key.split('.').all(|segment| {
            let lower = segment.to_ascii_lowercase();
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                && ![
                    "__proto__",
                    "prototype",
                    "constructor",
                    "env",
                    "environment",
                    "args",
                    "argv",
                    "cwd",
                    "shell",
                    "binary",
                    "executable",
                    "command",
                    "path",
                    "runtime",
                    "plugins",
                    "nodeoptions",
                ]
                .contains(&lower.as_str())
                && ![
                    "path",
                    "command",
                    "executable",
                    "arguments",
                    "binary",
                    "args",
                ]
                .iter()
                .any(|suffix| lower.ends_with(suffix))
        })
}

pub(super) fn validate(server: &Server, world: World) -> Result<()> {
    if server.settings_for.is_empty() && server.settings_from.is_empty() {
        return Ok(());
    }
    ensure!(
        world == World::Zed && server.settings_for.len() <= 8 && server.settings_from.len() <= 4,
        "Invalid peer settings grants"
    );
    for id in server
        .settings_for
        .iter()
        .chain(server.settings_from.keys())
    {
        ensure!(
            id.contains('.')
                && id.len() <= 128
                && id.split('.').all(|part| !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))),
            "Invalid peer extension ID"
        );
    }
    for scope in server.settings_from.values() {
        ensure!(
            (1..=32).contains(&(scope.initialization.len() + scope.workspace.len()))
                && scope
                    .initialization
                    .iter()
                    .chain(&scope.workspace)
                    .all(|k| valid_key(k)),
            "Invalid peer settings keys"
        );
    }
    Ok(())
}

// Only scalar leaves cross the boundary. An allowed parent key must never
// smuggle in a subtree, and a conflict must never replace a user value.
fn defaults(values: &mut Value, incoming: &Value, keys: &[String]) {
    for key in keys {
        let mut path = key.split('.');
        let Some(value) = path.clone().try_fold(incoming, |v, k| v.get(k)) else {
            continue;
        };
        if !(value.is_boolean()
            || value.is_number()
            || value
                .as_str()
                .is_some_and(|s| s.len() <= 4096 && !s.chars().any(char::is_control)))
        {
            continue;
        }
        let Some(leaf) = path.next_back() else {
            continue;
        };
        if let Some(obj) = path
            .try_fold(&mut *values, |v, k| {
                Some(
                    v.as_object_mut()?
                        .entry(k)
                        .or_insert_with(|| serde_json::json!({})),
                )
            })
            .and_then(Value::as_object_mut)
        {
            obj.entry(leaf).or_insert_with(|| value.clone());
        }
    }
}

pub(super) fn supplement(
    service: &Service,
    server: &Server,
    values: &mut Value,
    initialization: bool,
    stop: &Cancellation,
    policy: &Arc<crate::policy::Snapshot>,
) -> Result<()> {
    let live = || !stop.cancelled() && Arc::ptr_eq(policy, &crate::policy::current());
    for peer in &service.peers {
        ensure!(live(), "Component retired");
        let Some(scope) = server.settings_from.get(&peer.id) else {
            continue;
        };
        let keys = if initialization {
            &scope.initialization
        } else {
            &scope.workspace
        };
        if keys.is_empty()
            || service.component_workspace.is_none()
            || service.component_workspace != peer.component_workspace
            || service.id == peer.id
        {
            continue;
        }
        // A missing, revoked or broken optional contributor cannot prevent
        // the receiving server from starting or erase its configuration.
        if let Ok(Some(reply)) =
            request(peer, &service.id, &server.id, initialization, stop, policy)
        {
            defaults(values, &reply, keys);
        }
    }
    ensure!(live(), "Component retired");
    Ok(())
}

fn request(
    peer: &Service,
    target_id: &str,
    target: &str,
    initialization: bool,
    stop: &Cancellation,
    policy: &Arc<crate::policy::Snapshot>,
) -> Result<Option<Value>> {
    let launch = provider_launch(&peer.root, &peer.id, Capability::Language)?;
    ensure!(
        Some(&launch.digest) == peer.component_digest.as_ref() && launch.digest.is_string(),
        "Component changed"
    );
    let component = launch.component.context("Missing contributor")?;
    let server = component
        .declaration
        .server
        .as_ref()
        .context("Missing server")?;
    ensure!(
        server.settings_for.iter().any(|id| id == target_id) && server.id != target,
        "Undeclared peer"
    );
    let settings = if launch.permissions.contains(&Permission::Context) {
        peer.component_settings.clone()
    } else {
        Value::Null
    };
    let grants = grants::Grants::new(peer, server, &launch.permissions, stop, policy.clone());
    let Reply::Configuration { settings } = component.request(
        &launch.binary,
        Operation::Additional {
            id: server.id.clone(),
            target: target.into(),
            initialization,
            settings,
        },
        stop,
        Some(grants),
    )?
    else {
        anyhow::bail!("Invalid contributor reply")
    };
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn exact_defaults_respect_user_values_and_earlier_contributors() {
        let keys = [
            "editor.level",
            "editor.wrap",
            "nested.flag",
            "list",
            "extra",
        ]
        .map(str::to_owned);
        let mut values = json!({"editor":{"wrap":false},"nested":null});
        defaults(
            &mut values,
            &json!({"editor":{"level":2,"wrap":true,"other":2},"nested":{"flag":true},"extra":{"executable":"bad"},"list":[1]}),
            &keys,
        );
        defaults(
            &mut values,
            &json!({"editor":{"level":3},"other":"undeclared"}),
            &keys,
        );
        assert_eq!(
            values,
            json!({"editor":{"wrap":false,"level":2},"nested":null})
        );
    }

    #[test]
    fn launch_and_prototype_keys_are_never_granted() {
        for key in [
            "path",
            "server.command",
            "node.runtime",
            "env.PATH",
            "server.binary",
            "__proto__.x",
            "editor.*",
            "editor..ok",
            "x.serverPath",
            "languageServerArgs",
            "plugins",
            "a.constructor.x",
        ] {
            assert!(!valid_key(key), "{key}");
        }
        assert!(valid_key("html.format.wrapLineLength"));
    }
}
