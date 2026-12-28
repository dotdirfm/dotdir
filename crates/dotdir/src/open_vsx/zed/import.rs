//! Convert a bounded snapshot into passive, local-only contributions. The
//! preview owns the exact anonymous package that the installer consumes.
use super::*;
use std::collections::BTreeSet;

pub(crate) struct Preview {
    package: File,
    pub description: String,
    pub supported: bool,
}

impl Preview {
    pub(crate) fn open(&self) -> Result<File> {
        check()?;
        ensure!(self.supported, tr_static!("zed-import-empty"));
        let mut file = self.package.try_clone()?;
        file.rewind()?;
        Ok(file)
    }
}
fn check() -> Result<()> {
    crate::policy::current().check_local()?;
    allowed()
}
pub(super) fn safe_path(path: &str) -> bool {
    path.len() <= 512
        && path.split('/').all(|v| {
            !v.is_empty()
                && v != "."
                && v != ".."
                && valid_file_name(v)
                && !v.chars().any(char::is_control)
        })
}

fn github(input: &str) -> Result<(String, String)> {
    let invalid = || anyhow::anyhow!(tr_static!("zed-import-invalid"));
    let mut parts = input
        .strip_prefix("https://github.com/")
        .ok_or_else(invalid)?
        .trim_end_matches('/')
        .split('/');
    let owner = parts.next().filter(|v| valid_name(v)).ok_or_else(invalid)?;
    let name = parts
        .next()
        .map(|v| v.strip_suffix(".git").unwrap_or(v))
        .filter(|v| safe_path(v) && valid_name(&v.replace('.', "-")))
        .ok_or_else(invalid)?;
    let rev = match (parts.next(), parts.next(), parts.next()) {
        (None, None, None) => "HEAD",
        (Some("tree"), Some(sha), None) if digest(sha) => sha,
        _ => return Err(invalid()),
    };
    Ok((format!("{owner}/{name}"), rev.to_owned()))
}
fn digest(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|c| c.is_ascii_hexdigit())
}
fn remote(input: &str) -> Result<(String, Vec<u8>)> {
    let (repo, mut rev) = github(input)?;
    if rev == "HEAD" {
        let mut data = vec![];
        crate::downloads::download(
            check,
            &format!("https://api.github.com/repos/{repo}/commits/HEAD"),
            4 * 1024 * 1024,
            &mut data,
        )?;
        rev = serde_json::from_slice::<Value>(&data)?["sha"]
            .as_str()
            .filter(|v| digest(v))
            .context("Invalid GitHub commit")?
            .to_owned();
    }
    let mut bytes = vec![];
    crate::downloads::download(
        check,
        &format!("https://codeload.github.com/{repo}/zip/{rev}"),
        12 * 1024 * 1024,
        &mut bytes,
    )?;
    Ok((format!("https://github.com/{repo}/tree/{rev}"), bytes))
}

fn notice(path: &str) -> bool {
    let upper = path.to_ascii_uppercase();
    !path.contains('/')
        && ["LICENSE", "LICENCE", "COPYING", "NOTICE", "AUTHORS"]
            .iter()
            .any(|name| upper.starts_with(name))
}
fn local(root: &Path) -> Result<(String, Vec<u8>)> {
    ensure!(
        root.is_absolute() && root.is_dir(),
        tr_static!("zed-import-invalid")
    );
    let root = root.canonicalize()?;
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut remaining = 48 * 1024 * 1024;
    let mut pending = vec![root.clone()];
    let mut count = 0;
    while let Some(dir) = pending.pop() {
        for file in fs::read_dir(&dir)? {
            count += 1;
            ensure!(count <= 10000, "Too many source files");
            let file = file?;
            let path = file.path();
            let rel = path
                .strip_prefix(&root)?
                .to_str()
                .context("Non UTF-8 path")?;
            #[cfg(windows)]
            let normalized = rel.replace('\\', "/");
            #[cfg(windows)]
            let rel = normalized.as_str();
            let head = rel.split('/').next().unwrap_or_default();
            if !matches!(
                head,
                "themes"
                    | "icon_themes"
                    | "icons"
                    | "languages"
                    | "snippets"
                    | "extension.toml"
                    | "extension.wasm"
                    | "Cargo.toml"
            ) && !notice(rel)
            {
                continue;
            }
            ensure!(
                safe_path(rel) && !file.file_type()?.is_symlink() && path.canonicalize()? == path,
                "Invalid source path"
            );
            if file.file_type()?.is_dir() {
                pending.push(path);
                continue;
            }
            ensure!(file.file_type()?.is_file(), "Unsupported source file type");
            zip.start_file(format!("source/{rel}"), SimpleFileOptions::default())?;
            // Presence signals code. Never copy or load it.
            if matches!(rel, "Cargo.toml" | "extension.wasm") {
                continue;
            }
            let data = read_bytes(File::open(&path)?, remaining.min(4 * 1024 * 1024))?;
            remaining -= data.len() as u64;
            zip.write_all(&data)?;
        }
    }
    Ok((root.display().to_string(), zip.finish()?.into_inner()))
}

pub(crate) fn preview(input: &str) -> Result<Preview> {
    check()?;
    let (origin, bytes) = if input.contains("://") {
        remote(input)?
    } else {
        local(Path::new(input))?
    };
    let mut src = Source::new(&bytes)?;
    let mut names = BTreeSet::new();
    let prefix = format!("{}/", src.prefix);
    ensure!(safe_path(&src.prefix), "Invalid source root");
    for i in 0..src.archive.len() {
        let file = src.archive.by_index(i)?;
        let raw = file.name()?;
        let name = raw.strip_prefix(&prefix).context("Mixed source roots")?;
        if name.is_empty() {
            continue;
        }
        ensure!(safe_path(name.trim_end_matches('/')), "Invalid source path");
        if !name.ends_with('/') {
            ensure!(names.insert(name.to_owned()), "Duplicate path")
        }
    }
    let m: toml::Value = toml::from_str(std::str::from_utf8(&src.read("extension.toml")?)?)?;
    let field = |key: &str| {
        m.get(key)
            .and_then(toml::Value::as_str)
            .filter(|v| !v.is_empty() && v.len() <= 128 && !v.chars().any(char::is_control))
            .with_context(|| format!("Invalid {key}"))
    };
    let id = field("id")?;
    let version = field("version")?;
    let name = field("name")?;
    ensure!(
        m.get("schema_version").and_then(toml::Value::as_integer) == Some(1)
            && valid_name(id)
            && version
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
            && version.parse::<node_semver::Version>().is_ok(),
        tr_static!("zed-import-invalid")
    );
    let package = tempfile::tempfile()?;
    let mut writer = package.try_clone()?;
    let mut out = Package(ZipWriter::new(&mut writer));
    out.0
        .start_file(VSIX_MANIFEST, SimpleFileOptions::default())?;
    write!(
        out.0,
        r#"<PackageManifest><Metadata><Identity Publisher="zed-import" Id="{id}" Version="{version}"/></Metadata></PackageManifest>"#
    )?;
    out.put("SOURCE", origin.as_bytes())?;
    let (c, skipped) = assets(&mut src, &mut out, &names, &m)?;
    let summary = c
        .as_object()
        .unwrap()
        .iter()
        .filter_map(|(k, v)| {
            let count = v.as_array()?.len();
            if count == 0 {
                return None;
            }
            Some(match k.as_str() {
                "editorSnippets" => crate::tr!("zed-import-snippets", count = count),
                "languages" => crate::tr!("zed-import-languages", count = count),
                "themes" => crate::tr!("zed-import-themes", count = count),
                "iconThemes" => crate::tr!("zed-import-icons", count = count),
                _ => return None,
            })
        })
        .collect::<Vec<_>>()
        .join(", ");
    let supported = !summary.is_empty();
    let manifest = json!({"format":1,"api_version":1,"id":format!("zed-import.{id}"),"name":name,"version":version,"runtime":"declarative","contributes":c});
    let raw = serde_json::to_vec(&manifest)?;
    ensure!(raw.len() <= 256 * 1024, "Manifest too large");
    dotdir_extension_host::discovery::inventory_bytes(&raw)?;
    out.put("extension.yaml", &raw)?;
    out.0.finish()?.rewind()?;
    let description = crate::tr!(
        "zed-import-summary",
        name = name,
        version = version,
        source = origin,
        items = if supported {
            summary
        } else {
            crate::tr!("zed-import-empty")
        },
        skipped = if skipped.is_empty() {
            crate::tr!("zed-import-none")
        } else {
            skipped.into_iter().collect::<Vec<_>>().join(", ")
        }
    );
    Ok(Preview {
        package,
        description,
        supported,
    })
}

fn assets(
    src: &mut Source,
    out: &mut Package,
    names: &BTreeSet<String>,
    m: &toml::Value,
) -> Result<(Value, BTreeSet<String>)> {
    let mut skipped = BTreeSet::new();
    for key in m.as_table().context("Expected manifest")?.keys() {
        if !matches!(
            key.as_str(),
            "id" | "name"
                | "version"
                | "schema_version"
                | "description"
                | "authors"
                | "repository"
                | "themes"
                | "icon_themes"
                | "snippets"
                | "languages"
        ) {
            skipped.insert(key.clone());
        }
    }
    if names.contains("Cargo.toml") || names.contains("extension.wasm") {
        skipped.insert("Wasm".to_owned());
    }
    let mut c = json!({});
    let mut languages = vec![];
    let mut snippets = vec![];
    let mut themes = vec![];
    let mut icons = vec![];
    for path in names {
        let parts: Vec<_> = path.split('/').collect();
        match parts.as_slice() {
            [file] if notice(file) => out.put(file, &src.read(file)?)?,
            ["languages", dir, "config.toml"] if valid_name(dir) => {
                let config: toml::Value = toml::from_str(std::str::from_utf8(&src.read(path)?)?)?;
                let mut suffixes = vec![];
                let mut files = vec![];
                for item in config
                    .get("path_suffixes")
                    .and_then(toml::Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let v = item
                        .as_str()
                        .filter(|v| safe_path(v) && !v.contains('/'))
                        .context("Invalid suffix")?;
                    suffixes.push(format!(".{v}"));
                    files.push(v);
                }
                if !files.is_empty() {
                    languages.push(json!({"id":dir,"extensions":suffixes,"filenames":files}));
                } else {
                    skipped.insert(path.clone());
                }
            }
            ["languages", _, file] if file.ends_with(".scm") => {
                skipped.insert("*.scm".into());
            }
            ["snippets", file] if file.ends_with(".json") => {
                let lang = file.trim_end_matches(".json");
                ensure!(valid_name(lang), "Invalid language");
                snippets.extend(crate::editor_snippets::convert(
                    &serde_json::from_slice(&src.read(path)?)?,
                    lang,
                )?);
                ensure!(snippets.len() <= 512, "Too many snippets");
            }
            ["themes", file] if file.ends_with(".json") => themes.push(path.clone()),
            ["icon_themes", file] if file.ends_with(".json") => icons.push(path.clone()),
            _ => {}
        }
    }
    if !languages.is_empty() {
        c["languages"] = json!(languages)
    }
    if !snippets.is_empty() {
        c["editorSnippets"] = json!(snippets)
    }
    if !themes.is_empty() {
        c["themes"] = themes::colors_from(src, out, &themes)?["themes"].clone();
    }
    if icons.len() == 1 {
        c["iconThemes"] = themes::icons_from(src, out, &icons[0])?["iconThemes"].clone();
    } else if icons.len() > 1 {
        skipped.insert("icon_themes".to_owned());
    }
    Ok((c, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn source(root: &Path) -> Result<()> {
        fs::write(
            root.join("extension.toml"),
            r#"schema_version = 1
id = "test-import"
name = "Example"
version = "1.0.0"
[language_servers.example]
language = "Demo"
"#,
        )?;
        fs::write(root.join("extension.wasm"), "never execute")?;
        fs::write(root.join("LICENSE"), "test notice")?;
        fs::create_dir_all(root.join("languages/demo"))?;
        fs::write(
            root.join("languages/demo/config.toml"),
            "path_suffixes=['demo']",
        )?;
        fs::create_dir(root.join("snippets"))?;
        fs::write(
            root.join("snippets/demo.json"),
            r#"{"log":{"prefix":"log","body":"hello"}}"#,
        )?;
        Ok(())
    }
    #[test]
    fn offline_preview_is_inert_and_install_consumes_the_exact_snapshot() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        let dir = root.join("installed");
        source(&root)?;
        let input = root.to_str().unwrap();
        drop(preview(input)?);
        assert!(!dir.exists());
        let p = preview(input)?;
        assert!(p.description.contains("language_servers") && p.supported);
        fs::write(root.join("LICENSE"), "edited")?;
        let mut policy = crate::policy::Snapshot::default();
        policy.policy.distribution.allow_local = Some(false);
        let stage = stage_install(&dir)?;
        assert!(
            install_package(p.open()?, &dir, stage.path(), None, || Arc::new(
                policy.clone()
            ))
            .is_err()
        );
        let (res, _) = install_with_runtime(&dir, InstallRequest::Import(Arc::new(p)), None);
        let pkg = res?;
        assert_eq!(fs::read_to_string(pkg.root.join("LICENSE"))?, "test notice");
        assert!(!pkg.root.join("extension.wasm").exists());
        assert!(!crate::updates::managed(&pkg.root, &pkg.entry));
        let id = pkg.entry.id();
        let mut settings = crate::extension_adapter::Settings::default();
        settings.enabled.push(id.clone());
        let snapshot = crate::extension_inventory::Snapshot::scan(&dir, &settings);
        assert_eq!(
            crate::editor_snippets::collect(&snapshot.packages, &settings).len(),
            1
        );
        assert_eq!(
            snapshot.packages[&id].2["contributes"]["languages"][0]["extensions"][0],
            ".demo"
        );
        uninstall(&dir, &id)?;
        assert!(installed(&dir).is_empty());
        Ok(())
    }
    #[test]
    fn rejects_unsafe_sources_and_prevents_code_only_install() -> Result<()> {
        for url in [
            "https://github.com.evil/a/b",
            "https://github.com/owner/..",
            "https://github.com/a/b?c",
            "https://github.com/a/b/tree/main",
            "http://github.com/a/b",
        ] {
            assert!(github(url).is_err())
        }
        for path in [
            "../secret",
            "/secret",
            "dir/./file",
            "dir//file",
            "dir\\file",
            "C:/dir",
        ] {
            assert!(!safe_path(path))
        }
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        source(&root)?;
        fs::remove_file(root.join("snippets/demo.json"))?;
        fs::remove_file(root.join("languages/demo/config.toml"))?;
        let input = root.to_str().unwrap();
        assert!(preview(input)?.open().is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("extension.toml"), root.join("snippets/x.json"))?;
            assert!(preview(input).is_err());
        }
        Ok(())
    }
    #[test]
    #[ignore = "fetches a public repository from GitHub"]
    fn upstream_rust_snippets_are_pinned_and_installable() -> Result<()> {
        let p = preview("https://github.com/bobbymannino/rust-snippets-for-zed")?;
        let dir = tempfile::tempdir()?;
        let (package, _) =
            install_with_runtime(dir.path(), InstallRequest::Import(Arc::new(p)), None);
        let package = package?;
        let source = fs::read_to_string(package.root.join("SOURCE"))?;
        assert!(digest(&github(&source)?.1));
        assert!(package.root.join("LICENSE").is_file());
        Ok(())
    }
}
