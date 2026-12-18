// Use Cargo's actual compiler artifacts, including build tools conservatively.
// No registry lookup or network request is needed during packaging.
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

pub const FILE: &str = "THIRD-PARTY-NOTICES.txt";

#[derive(Default)]
struct Notices {
    texts: BTreeMap<String, BTreeSet<String>>,
    packages: BTreeSet<String>,
    source: String,
}
impl Notices {
    fn add(&mut self, label: String, path: &Path) -> Result<()> {
        let bytes = fs::read(path).with_context(|| format!("Reading {}", path.display()))?;
        ensure!(!bytes.contains(&0), "Binary notice {}", path.display());
        let text = std::str::from_utf8(&bytes)
            .with_context(|| format!("Non-UTF-8 notice {}", path.display()))?
            .replace("\r\n", "\n");
        ensure!(!text.trim().is_empty(), "Empty notice {}", path.display());
        self.texts
            .entry(text.trim_end().to_owned())
            .or_default()
            .insert(label);
        Ok(())
    }
    fn finish(self) -> String {
        let mut out = String::from(
            "DotDir — Third-party notices\n\nThis inventory includes dependencies compiled for this build, including some build tools. Optional components vary by platform. License alternatives are listed as declared upstream. Identical texts are printed once for the components named above them.\n\nSee RUST-STD-NOTICES.html alongside this file for the Rust standard library. The MPL source section at the end includes the source of option-ext when present.\n\nDotDir modifies the vendored gpui-base and gpui-component sources. See the vendor directory in the DotDir repository for the changes.\n\nComponents\n==========\n",
        );
        for p in self.packages {
            writeln!(out, "{p}").unwrap()
        }
        for (text, labels) in self.texts {
            out.push_str("\n------------------------------------------------------------\n");
            for label in labels {
                writeln!(out, "{label}").unwrap()
            }
            writeln!(out, "\n{text}").unwrap();
        }
        out.push_str(&self.source);
        out
    }
}

fn discover(dir: &Path, paths: &mut BTreeSet<PathBuf>, inside: bool) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let legal = [
            "license",
            "licence",
            "copying",
            "notice",
            "copyright",
            "unlicense",
            "patents",
            "third_party_notices",
            "third-party-notices",
        ]
        .iter()
        .any(|s| name.starts_with(s));
        if kind.is_dir()
            && !matches!(
                name.as_str(),
                ".git" | "target" | "tests" | "benches" | "examples" | "node_modules"
            )
        {
            discover(&entry.path(), paths, inside || legal)?;
        } else if kind.is_file()
            && (inside || legal)
            && ![
                ".rs", ".c", ".h", ".png", ".json", ".svg", ".py", ".sh", ".toml",
            ]
            .iter()
            .any(|s| name.ends_with(s))
        {
            paths.insert(entry.path());
        }
    }
    Ok(())
}

pub fn generate(root: &Path, manifests: &BTreeSet<PathBuf>) -> Result<String> {
    let mut notices = Notices::default();
    let extra = root.join("packaging/notices");
    let index = fs::read_to_string(extra.join("index.txt"))?;
    for (asset, directory) in [
        ("codicons", root.join("crates/dotdir/assets")),
        (
            "tsrs",
            root.join("extensions/marketplace/typescript/assets"),
        ),
    ] {
        for file in ["LICENSE", "NOTICE"] {
            notices.add(
                format!("{asset} / {file}"),
                &directory.join(asset).join(file),
            )?;
        }
    }
    let apache = extra.join("Apache-2.0.txt");
    let root = root.canonicalize()?;
    // Git patches can have the same version as a registry release with different
    // code. Link to the exact locked source, including for workspace members.
    let lock: toml::Value = toml::from_str(&fs::read_to_string(root.join("Cargo.lock"))?)?;
    let git_sources: BTreeMap<_, _> = lock["package"]
        .as_array()
        .context("Missing locked packages")?
        .iter()
        .filter_map(|pkg| {
            let source = pkg
                .get("source")?
                .as_str()?
                .strip_prefix("git+https://github.com/")?;
            let (repo, rev) = source.rsplit_once('#')?;
            let repo = repo.split('?').next()?.trim_end_matches(".git");
            let id = format!("{} {}", pkg["name"].as_str()?, pkg["version"].as_str()?);
            Some((id, format!("https://github.com/{repo}/tree/{rev}")))
        })
        .collect();
    for manifest in manifests {
        let manifest = manifest.canonicalize()?;
        let dir = manifest.parent().context("Missing package directory")?;
        let extension_source = dir.strip_prefix(root.join("extensions")).ok();
        let local_extension = extension_source.is_some_and(|path| {
            !path
                .components()
                .any(|component| component.as_os_str() == "vendor")
        });
        if dir.starts_with(root.join("crates")) || local_extension {
            continue;
        }
        let doc: toml::Value = toml::from_str(&fs::read_to_string(&manifest)?)?;
        let p = &doc["package"];
        let biome = dir.ancestors().find(|d| {
            d.join("crates/biome_html_parser/Cargo.toml").is_file()
                && d.join("LICENSE-MIT").is_file()
        });
        let inherited = biome
            .map(|d| {
                toml::from_str::<toml::Value>(&fs::read_to_string(d.join("Cargo.toml"))?)
                    .map_err(anyhow::Error::from)
            })
            .transpose()?;
        let field = |key: &str| {
            p.get(key)
                .and_then(|v| {
                    if v.get("workspace").and_then(toml::Value::as_bool) == Some(true) {
                        inherited
                            .as_ref()?
                            .get("workspace")?
                            .get("package")?
                            .get(key)?
                            .as_str()
                    } else {
                        v.as_str()
                    }
                })
                .unwrap_or("")
        };
        let (name, version, license) = (field("name"), field("version"), field("license"));
        ensure!(
            !name.is_empty() && !version.is_empty() && !license.is_empty(),
            "Review license metadata for {}",
            manifest.display()
        );
        let id = format!("{name} {version}");
        let source = format!("https://static.crates.io/crates/{name}/{name}-{version}.crate");
        let url = if let Some(git) = git_sources.get(&id) {
            git.as_str()
        } else if dir.starts_with(root.join("vendor")) {
            "https://github.com/dotdirfm/dotdir/tree/main/vendor"
        } else {
            &source
        };
        notices.packages.insert(format!("{id}  [{license}]  {url}"));
        let mut paths = BTreeSet::new();
        if let Some(root) = biome {
            paths.insert(root.join("LICENSE-MIT"));
            paths.insert(root.join("LICENSE-APACHE"));
        } else {
            discover(dir, &mut paths, false)?;
        }
        // Some Git workspace members ship their dual license at the repository root.
        let mut license_root = biome.unwrap_or(dir);
        if git_sources.contains_key(&id)
            && license == "MIT OR Apache-2.0"
            && let Some(repo) = dir.ancestors().find(|d| d.join(".git").exists())
        {
            license_root = repo;
            for file in ["LICENSE-MIT", "LICENSE-APACHE"] {
                if !dir.join(file).is_file() && repo.join(file).is_file() {
                    paths.insert(repo.join(file));
                }
            }
        }
        let mut covered = false;
        for path in paths {
            let relative = path
                .strip_prefix(if path.starts_with(dir) {
                    dir
                } else {
                    license_root
                })?
                .to_string_lossy()
                .replace('\\', "/");
            let lower = relative.to_ascii_lowercase();
            covered |= lower.starts_with("licen")
                || lower.starts_with("copying")
                || lower.starts_with("unlicense");
            notices.add(format!("{id} / {relative}"), &path)?;
        }
        let prefix = format!("{id} ");
        for row in index.lines().filter(|r| r.starts_with(&prefix)) {
            let mut fields = row.split_whitespace().skip(2);
            let file = fields.next().context("Missing supplemental notice")?;
            let origin = fields.next().context("Missing notice origin")?;
            notices.add(format!("{id} / {origin}"), &extra.join(file))?;
            covered = true;
        }
        if license.contains("Apache-2.0") {
            notices.add(format!("{id} / Apache-2.0"), &apache)?;
            covered = true;
        }
        if license == "MPL-2.0" {
            notices.add(format!("{id} / MPL-2.0"), &extra.join("MPL-2.0.txt"))?;
            covered = true;
            writeln!(
                notices.source,
                "\n{id} is available under MPL-2.0. Obtain the complete unmodified source archive at\n{source}"
            )?;
            if name == "option-ext" {
                for file in [
                    "Cargo.toml",
                    "Cargo.toml.orig",
                    "README.md",
                    "src/lib.rs",
                    "src/impl.rs",
                ] {
                    writeln!(
                        notices.source,
                        "\n--- {id} / {file} ---\n{}",
                        fs::read_to_string(dir.join(file))?
                    )?;
                }
            }
        }
        ensure!(
            covered,
            "Missing license for {id}. Add the upstream text to packaging/notices and update index.txt."
        );
    }
    Ok(notices.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .into()
    }

    #[test]
    fn missing_terms_block_packaging_and_identical_text_is_shared() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut manifests = BTreeSet::new();
        for name in ["one", "two"] {
            let dir = tmp.path().join(name);
            fs::create_dir(&dir)?;
            let path = dir.join("Cargo.toml");
            fs::write(
                &path,
                format!("[package]\nname='{name}'\nversion='1'\nlicense='MIT'"),
            )?;
            manifests.insert(path);
            assert!(
                generate(&root(), &manifests)
                    .unwrap_err()
                    .to_string()
                    .contains("Missing license")
            );
            fs::write(dir.join("LICENSE"), "Shared fixture terms")?;
        }
        let text = generate(&root(), &manifests)?;
        assert_eq!(text.matches("Shared fixture terms").count(), 1);
        for label in [
            "one 1 / LICENSE",
            "two 1 / LICENSE",
            "Codicons by Microsoft",
            "tsrs / NOTICE",
        ] {
            assert!(text.contains(label))
        }
        Ok(())
    }

    // Exercise foreign target dependency inventories without cross-compiling.
    #[test]
    #[ignore = "requires cargo fetch --locked for all platforms"]
    fn release_inventories() -> Result<()> {
        let cargo = |args: &[&str]| -> Result<String> {
            let output = std::process::Command::new(env!("CARGO"))
                .current_dir(root())
                .args(args)
                .output()?;
            ensure!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            Ok(String::from_utf8(output.stdout)?)
        };
        let meta: serde_json::Value = serde_json::from_str(&cargo(&[
            "metadata",
            "--offline",
            "--locked",
            "--format-version",
            "1",
        ])?)?;
        for target in [
            "aarch64-apple-darwin",
            "x86_64-pc-windows-msvc",
            "x86_64-unknown-linux-gnu",
        ] {
            let mut args = vec!["tree", "--offline", "--locked", "-p", "dotdir"];
            // Each native marketplace package ships its own dependency notices.
            for package in meta["packages"].as_array().unwrap() {
                let path = Path::new(package["manifest_path"].as_str().unwrap());
                if path.starts_with(root().join("extensions/marketplace"))
                    && path.parent().unwrap().join("extension.yaml").is_file()
                {
                    args.extend(["-p", package["name"].as_str().unwrap()]);
                }
            }
            args.extend(["--target", target, "-e", "normal,build", "--prefix", "none"]);
            let tree = cargo(&args)?;
            let ids: BTreeSet<_> = tree
                .lines()
                .map(|l| l.split_whitespace().take(2).collect::<Vec<_>>().join(" "))
                .collect();
            let mut manifests = BTreeSet::new();
            let mut mpl = None;
            let mut revisions = BTreeSet::new();
            for p in meta["packages"].as_array().unwrap() {
                let name = p["name"].as_str().unwrap();
                let version = p["version"].as_str().unwrap();
                if ids.contains(&format!("{name} v{version}")) {
                    let path = PathBuf::from(p["manifest_path"].as_str().unwrap());
                    if let Some(source) = p["source"].as_str()
                        && source.starts_with("git+https://github.com/")
                        && let Some((_, rev)) = source.rsplit_once('#')
                    {
                        revisions.insert(rev);
                    }
                    if name == "option-ext" {
                        mpl = Some(path.parent().unwrap().to_owned())
                    }
                    manifests.insert(path);
                }
            }
            let text = generate(&root(), &manifests)?;
            for rev in revisions {
                assert!(
                    text.contains(&format!("/tree/{rev}")),
                    "{target}: missing Git revision {rev}"
                );
            }
            for label in [
                "alacritty_terminal",
                "portable-pty",
                "tsrs_lsp",
                "Mozilla Public License Version 2.0",
                "Apache License",
                "Codicons by Microsoft",
            ] {
                assert!(text.contains(label), "{target}: {label}")
            }
            if let Some(dir) = mpl {
                for file in ["src/lib.rs", "src/impl.rs"] {
                    assert!(text.contains(&fs::read_to_string(dir.join(file))?))
                }
            }
            assert!(!text.contains(&root().to_string_lossy().to_string()));
            eprintln!("{target} verified {} manifests", manifests.len());
        }
        Ok(())
    }
}
