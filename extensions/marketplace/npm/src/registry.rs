//! Registry routing and credentials stay together. Never retry a private lookup on npmjs.
use reqwest::{Client, RequestBuilder, header};
use serde_json::Value;
use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
};
use url::Url;

const PUBLIC: &str = "https://registry.npmjs.org/";

#[derive(Default)]
pub struct Config {
    entries: HashMap<String, String>,
    invalid: bool,
}

impl Config {
    pub fn load(dirs: &[&Path], workspace: &Value) -> Self {
        let mut config = Self::default();
        let user = env::var_os("NPM_CONFIG_USERCONFIG")
            .or_else(|| env::var_os("npm_config_userconfig"))
            .map(PathBuf::from)
            .or_else(|| env::home_dir().map(|p| p.join(".npmrc")));
        if let Some(path) = user {
            config.read(&path, true)
        }
        if workspace.get("registries").is_some_and(|v| !v.is_object())
            || workspace.get("registry").is_some_and(|v| !v.is_string())
        {
            config.invalid = true;
        }
        if let Some(default) = workspace["registry"].as_str() {
            config.entries.insert("registry".into(), default.into());
        }
        if let Some(scopes) = workspace["registries"].as_object() {
            for (key, value) in scopes {
                let key = if key == "default" {
                    "registry".into()
                } else {
                    format!("{key}:registry")
                };
                config
                    .entries
                    .insert(key, value.as_str().unwrap_or("").into());
            }
        }
        for dir in dirs.iter().rev() {
            config.read(&dir.join(".npmrc"), false)
        }
        if let Ok(value) =
            env::var("npm_config_registry").or_else(|_| env::var("NPM_CONFIG_REGISTRY"))
        {
            config.entries.insert("registry".into(), value);
        }
        config
    }

    fn read(&mut self, path: &Path, user: bool) {
        match fs::metadata(path) {
            Ok(m) if m.is_file() && m.len() <= 1024 * 1024 => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            _ => {
                self.invalid = true;
                return;
            }
        }
        match fs::read_to_string(path) {
            Ok(data) => self.merge(&data, user),
            Err(_) => self.invalid = true,
        }
    }

    fn merge(&mut self, data: &str, user: bool) {
        for line in data.lines().map(str::trim) {
            if line.starts_with(['#', ';']) {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim().trim_start_matches('\u{feff}');
            if !(key == "registry"
                || key.ends_with(":registry")
                || key.ends_with(":_auth")
                || key.ends_with(":_authToken"))
            {
                continue;
            }
            let value = value.trim().trim_matches(['"', '\'']);
            // A checked-in project must not be able to route arbitrary environment
            // secrets to a registry it controls. Expand variables only in user config.
            let value = if user {
                expand(value).unwrap_or_default()
            } else {
                value.to_string()
            };
            self.entries.insert(key.into(), value);
        }
    }

    pub fn registry(&self, name: &str) -> Option<Registry> {
        if self.invalid {
            return None;
        }
        let scope = name
            .split_once('/')
            .map(|(scope, _)| format!("{scope}:registry"));
        let raw = scope
            .and_then(|k| self.entries.get(&k))
            .or_else(|| self.entries.get("registry"))
            .map_or(PUBLIC, String::as_str);
        if raw.contains('$') {
            return None;
        }
        let mut base = Url::parse(raw).ok()?;
        let local = matches!(base.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if !(base.scheme() == "https" || (local && base.scheme() == "http"))
            || base.password().is_some()
            || !base.username().is_empty()
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return None;
        }
        if !base.path().ends_with('/') {
            base.path_segments_mut().ok()?.push("");
        }
        let mut path = &base[url::Position::BeforeHost..];
        let mut auth = None;
        'paths: loop {
            for (suffix, scheme) in [("_authToken", "Bearer"), ("_auth", "Basic")] {
                if let Some(value) = self.entries.get(&format!("//{path}:{suffix}")) {
                    if value.is_empty() || value.contains('$') {
                        return None;
                    }
                    auth = Some(format!("{scheme} {value}"));
                    break 'paths;
                }
            }
            let Some((parent, _)) = path.trim_end_matches('/').rsplit_once('/') else {
                break;
            };
            path = &path[..parent.len() + 1];
        }
        Some(Registry { base, auth })
    }
}

fn expand(value: &str) -> Option<String> {
    let mut value = value;
    let mut out = String::new();
    while let Some((start, rest)) = value.split_once('$') {
        out.push_str(start);
        if let Some(var) = rest.strip_prefix('{') {
            let (key, tail) = var.split_once('}')?;
            out.push_str(&env::var(key).ok()?);
            value = tail;
        } else {
            out.push('$');
            value = rest;
        }
    }
    out.push_str(value);
    Some(out)
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Registry {
    pub base: Url,
    auth: Option<String>,
}

impl Registry {
    pub fn public(&self) -> bool {
        self.base.as_str() == PUBLIC && self.auth.is_none()
    }
    pub fn metadata(&self, client: &Client, name: &str) -> RequestBuilder {
        // A scoped package is one encoded URL segment.
        let mut url = self.base.clone();
        url.path_segments_mut().unwrap().pop_if_empty().push(name);
        self.authorize(client.get(url))
    }
    pub fn bulk(&self, client: &Client) -> RequestBuilder {
        self.authorize(client.post(self.base.join("-/npm/v1/security/advisories/bulk").unwrap()))
    }
    fn authorize(&self, request: RequestBuilder) -> RequestBuilder {
        if let Some(auth) = &self.auth {
            request.header(header::AUTHORIZATION, auth)
        } else {
            request
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn auth_is_path_scoped_and_unresolved_overrides_never_fall_back() {
        let mut c = Config::default();
        c.merge("registry=https://packages.example.org/npm-other\n@team:registry=https://packages.example.org/npm/private\n//packages.example.org/npm/:_authToken=parent\n//packages.example.org/npm/private/:_authToken=child",true);
        assert_eq!(
            c.registry("@team/a").unwrap().auth.as_deref(),
            Some("Bearer child")
        );
        assert!(c.registry("demo").unwrap().auth.is_none());
        c.merge("@team:registry=http://insecure.example.org", false);
        assert!(c.registry("@team/a").is_none());
        c.merge("@team:registry=https://another.example.org/\n//another.example.org/:_authToken=${HOME}",false);
        assert!(c.registry("@team/a").is_none());
    }
}
