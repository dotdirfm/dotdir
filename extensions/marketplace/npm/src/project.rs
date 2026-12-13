//! Map direct dependencies in the editor snapshot to the local dependency tree.
use crate::registry::{Config, Registry};
use jsonc_parser::common::Ranged;
use lsp_types::{Position, Range};
use node_semver::Version;
use rlsp_yaml_parser::Node;
use serde_json::Value;
use std::{fs, path::Path};

#[derive(Clone)]
pub struct Dependency {
    pub name: String,
    pub spec: String,
    pub catalog: Option<String>,
    pub catalog_entry: bool,
    pub span: Range,
    pub value: Range,
    pub installed: Option<Version>,
    pub locked: Option<Version>,
    pub registry: Option<Registry>,
    pub local: bool,
}

impl Dependency {
    pub fn versions(&self) -> impl Iterator<Item = &Version> {
        self.installed.iter().chain(
            self.locked
                .iter()
                .filter(|v| self.installed.as_ref() != Some(*v)),
        )
    }
    pub fn requirement(&self) -> &str {
        self.catalog.as_deref().unwrap_or(&self.spec)
    }
}

fn read(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    (meta.is_file() && meta.len() <= 32 * 1024 * 1024).then(|| fs::read_to_string(path).ok())?
}

fn json(path: &Path) -> Option<Value> {
    serde_json::from_str(&read(path)?).ok()
}

fn yaml(path: &Path) -> Option<Value> {
    serde_saphyr::from_str(&read(path)?).ok()
}

fn version(v: &Value) -> Option<Version> {
    Version::parse(v.as_str()?).ok()
}

fn valid_name(name: &str) -> bool {
    let part = |s: &str| {
        !s.is_empty()
            && !s.starts_with(['.', '_'])
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b))
    };
    name.len() <= 214
        && match name.strip_prefix('@') {
            Some(s) => s
                .split_once('/')
                .is_some_and(|(scope, p)| part(scope) && part(p)),
            None => part(name),
        }
}

fn relative(dir: &Path, base: &Path) -> String {
    dir.strip_prefix(base)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/")
}

enum Lock {
    Npm(Value),
    Pnpm(Value),
    Missing,
}

impl Lock {
    fn load(base: &Path, dir: &Path) -> Self {
        for file in ["npm-shrinkwrap.json", "pnpm-lock.yaml", "package-lock.json"] {
            let path = base.join(file);
            if !path.is_file() {
                continue;
            }
            if file.ends_with(".yaml") {
                let mut data = yaml(&path).unwrap_or_default();
                if let Some(importers) = data.get_mut("importers") {
                    let rel = relative(dir, base);
                    data = importers[if rel.is_empty() { "." } else { &rel }].take();
                }
                return Self::Pnpm(data);
            }
            return Self::Npm(json(&path).unwrap_or_default());
        }
        Self::Missing
    }

    fn lookup(&self, dirs: &[&Path], base: &Path, section: &str, name: &str) -> Option<Version> {
        match self {
            Self::Missing => None,
            Self::Npm(data) => {
                if let Some(packages) = data.get("packages") {
                    for dir in dirs {
                        let key = relative(&dir.join("node_modules").join(name), base);
                        if let Some(pkg) = packages.get(&key) {
                            return version(&pkg["version"]);
                        }
                    }
                    None
                } else {
                    version(&data["dependencies"][name]["version"])
                }
            }
            Self::Pnpm(data) => {
                let entry = &data[section][name];
                let v = entry["version"].as_str().or_else(|| entry.as_str())?;
                Version::parse(v.split(['(', '_']).next()?).ok()
            }
        }
    }
}

pub fn load(root: &Path, path: &Path, text: &str) -> Vec<Dependency> {
    if path
        .file_name()
        .is_none_or(|f| f != "package.json" && f != "pnpm-workspace.yaml")
        || !path.starts_with(root)
        || text.len() > 2 * 1024 * 1024
    {
        return vec![];
    }
    let Some(dir) = path.parent() else {
        return vec![];
    };
    let dirs = dir
        .ancestors()
        .take_while(|d| d.starts_with(root))
        .collect::<Vec<_>>();
    let base = dirs
        .iter()
        .copied()
        .find(|d| {
            [
                "pnpm-lock.yaml",
                "pnpm-workspace.yaml",
                "npm-shrinkwrap.json",
                "package-lock.json",
            ]
            .iter()
            .any(|f| d.join(f).is_file())
        })
        .unwrap_or(root);
    let workspace_path = base.join("pnpm-workspace.yaml");
    // A malformed workspace file may contain private registry overrides.
    // Avoid silently sending those package names to the default registry.
    let workspace = match workspace_path.try_exists() {
        Ok(false) => Value::Null,
        Ok(true) => match yaml(&workspace_path) {
            Some(v) => v,
            None => return vec![],
        },
        Err(_) => return vec![],
    };
    let config = Config::load(&dirs, &workspace);
    let mut lines = vec![0];
    lines.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    let pos = |offset| {
        let line = lines.partition_point(|&i| i <= offset) - 1;
        Position::new(
            line as u32,
            text[lines[line]..offset].encode_utf16().count() as u32,
        )
    };
    if path.ends_with("pnpm-workspace.yaml") {
        return catalogs(text, &config, pos);
    }
    let Ok(parsed) = jsonc_parser::parse_to_ast(text, &Default::default(), &Default::default())
    else {
        return vec![];
    };
    let Some(object) = parsed.value.as_ref().and_then(|v| v.as_object()) else {
        return vec![];
    };
    let lock = Lock::load(base, dir);
    let mut dependencies = vec![];
    for section in [
        "dependencies",
        "devDependencies",
        "optionalDependencies",
        "peerDependencies",
    ] {
        let Some(items) = object.get(section).and_then(|v| v.value.as_object()) else {
            continue;
        };
        for prop in &items.properties {
            let name = prop.name.as_str();
            let Some(lit) = prop.value.as_string_lit() else {
                continue;
            };
            if !valid_name(name) {
                continue;
            }
            let spec = lit.value.to_string();
            let catalog = spec.strip_prefix("catalog:").and_then(|id| {
                if (id.is_empty() || id == "default") && workspace["catalog"].is_object() {
                    &workspace["catalog"][name]
                } else {
                    &workspace["catalogs"][if id.is_empty() { "default" } else { id }][name]
                }
                .as_str()
                .map(String::from)
            });
            let source = catalog.as_ref().unwrap_or(&spec);
            let local = non_registry(source);
            let installed = dirs
                .iter()
                .find_map(|dir| {
                    let p = dir.join("node_modules").join(name).join("package.json");
                    p.exists().then(|| version(&json(&p)?["version"]))
                })
                .flatten();
            let locked = lock.lookup(&dirs, base, section, name);
            let registry = if local { None } else { config.registry(name) };
            dependencies.push(Dependency {
                name: name.to_owned(),
                spec,
                catalog,
                catalog_entry: false,
                local,
                installed,
                locked,
                registry,
                span: Range::new(pos(prop.name.start()), pos(lit.end())),
                value: Range::new(pos(lit.start() + 1), pos(lit.end() - 1)),
            });
        }
    }
    dependencies
}

fn non_registry(source: &str) -> bool {
    source.contains([':', '/', '\\', '#']) || source.starts_with('.')
}

fn mapping(node: &Node) -> &[(Node, Node)] {
    if let Node::Mapping { entries, .. } = node {
        entries
    } else {
        &[]
    }
}

fn catalogs(text: &str, config: &Config, pos: impl Fn(usize) -> Position) -> Vec<Dependency> {
    let Ok(docs) = rlsp_yaml_parser::load(text) else {
        return vec![];
    };
    let [doc] = docs.as_slice() else {
        return vec![];
    };
    let mut result = vec![];
    for (key, value) in mapping(&doc.root) {
        let Node::Scalar { value: key, .. } = key else {
            continue;
        };
        let sets = match key.as_str() {
            "catalog" => vec![value],
            "catalogs" => mapping(value).iter().map(|(_, m)| m).collect(),
            _ => continue,
        };
        for set in sets {
            for (key, val) in mapping(set) {
                let Node::Scalar {
                    value: name,
                    loc: key_loc,
                    ..
                } = key
                else {
                    continue;
                };
                let Node::Scalar {
                    value: spec, loc, ..
                } = val
                else {
                    continue;
                };
                if !valid_name(name) || non_registry(spec) {
                    continue;
                }
                let (mut start, mut end) = (loc.start as usize, loc.end as usize);
                // Empty values have a synthetic YAML span. Place the edit after
                // the colon and any whitespace, before an inline comment.
                if start == end && spec.is_empty() {
                    let Some(line) = text[key_loc.end as usize..].lines().next() else {
                        continue;
                    };
                    let Some(rest) = line.trim_start().strip_prefix(':') else {
                        continue;
                    };
                    start = key_loc.end as usize + line.len() - rest.trim_start().len();
                    end = start;
                }
                let Some(raw) = text.get(start..end) else {
                    continue;
                };
                let quoted = raw.starts_with(['\'', '"']);
                if raw.contains(['\n', '\r'])
                    || (quoted && raw.len() < 2)
                    || (!quoted && raw != spec)
                {
                    continue;
                }
                let pad = usize::from(quoted);
                result.push(Dependency {
                    name: name.clone(),
                    spec: spec.clone(),
                    catalog: None,
                    catalog_entry: true,
                    local: false,
                    installed: None,
                    locked: None,
                    registry: config.registry(name),
                    span: Range::new(pos(key_loc.start as usize), pos(end)),
                    value: Range::new(pos(start + pad), pos(end - pad)),
                })
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn yaml_ranges_preserve_quotes_comments_and_empty_values() {
        let dir = tempfile::tempdir().unwrap();
        let text = "packages: ['demo']\ncatalog:\n  a: ^1.0.0 # keep\n  b: ''\n  c: \ncatalogs:\n  next:\n    '@org/d': \"~2.0.1\"\n  beta: {e: ^3}\nother: {f: 2}\n";
        let entries = load(dir.path(), &dir.path().join("pnpm-workspace.yaml"), text);
        let actual: Vec<_> = entries
            .iter()
            .map(|d| {
                let p = d.value;
                let line = text.lines().nth(p.start.line as usize).unwrap();
                assert_eq!(p.start.line, p.end.line);
                (
                    d.name.as_str(),
                    &line[p.start.character as usize..p.end.character as usize],
                )
            })
            .collect();
        assert_eq!(
            actual,
            [
                ("a", "^1.0.0"),
                ("b", ""),
                ("c", ""),
                ("@org/d", "~2.0.1"),
                ("e", "^3")
            ]
        );
        assert_eq!(entries[2].value.start, Position::new(4, 5));
    }

    #[test]
    fn pnpm_workspace_resolves_importer_catalog_and_peer_suffix() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dir = root.join("packages/app");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            root.join("pnpm-workspace.yaml"),
            "catalog:\n  demo: ^1.2.0\ncatalogs:\n  dev:\n    tool: ~4.0.1\n",
        )
        .unwrap();
        fs::write(root.join("pnpm-lock.yaml"),"lockfileVersion: '9.0'\nimporters:\n  .:\n    dependencies:\n      demo: 0.1.1\n  packages/app:\n    dependencies:\n      demo:\n        specifier: 'catalog:'\n        version: 1.2.5(react@18.0.0)\n    devDependencies:\n      tool: 4.0.3\n").unwrap();
        let entries = load(
            root,
            &dir.join("package.json"),
            r#"{"dependencies":{"demo":"catalog:"},"devDependencies":{"tool":"catalog:dev"}}"#,
        );
        assert_eq!(entries[0].requirement(), "^1.2.0");
        assert_eq!(entries[1].requirement(), "~4.0.1");
        assert_eq!(entries[0].locked, Some(Version::new(1, 2, 5)));
        assert_eq!(entries[1].locked, Some(Version::new(4, 0, 3)));
    }

    #[test]
    fn npm_nested_resolution_and_utf16() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dir = root.join("packages/app");
        fs::create_dir_all(&dir).unwrap();
        fs::write(root.join("package-lock.json"),r#"{"packages":{"node_modules/a":{"version":"1.0.0"},"packages/app/node_modules/a":{"version":"1.1.0"}}}"#).unwrap();
        let text = r#"{"note":"😀","dependencies":{"a":"^1","../secret":"*","local":"workspace:*","git":"github:user/repo"},"scripts":{"demo":"1.0"}}"#;
        let entries = load(root, &dir.join("package.json"), text);
        assert_eq!(entries.len(), 3);
        assert_eq!(
            entries[0].value.start.character,
            text.split('^').next().unwrap().encode_utf16().count() as u32
        );
        assert_eq!(entries[0].locked, Some(Version::new(1, 1, 0)));
        assert!(entries[1..].iter().all(|d| d.registry.is_none()));
    }
}
