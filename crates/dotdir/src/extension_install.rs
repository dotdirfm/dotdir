use super::*;

pub(crate) enum InstallRequest {
    Marketplace(Entry),
    Vsix(PathBuf),
    Import(Arc<zed::import::Preview>),
}

#[cfg(test)]
fn install_requested(
    directory: &Path,
    request: InstallRequest,
) -> (Result<Installed>, Vec<String>) {
    install_with_runtime(directory, request, None)
}

// Only an explicit user action can authorize runtime downloads. Extension
// commands and ordinary offline installs keep the existing interactive flow.
pub(crate) fn install_with_runtime(
    directory: &Path,
    request: InstallRequest,
    runtime: Option<&crate::extension_adapter::Settings>,
) -> (Result<Installed>, Vec<String>) {
    let policy = crate::policy::current();
    let stage = match stage_install(directory) {
        Ok(stage) => stage,
        Err(e) => return (Err(e), vec![]),
    };
    let current = installed(directory);
    let prior = crate::updates::snapshot(&current);
    let mut installer = DependencyInstaller {
        directory,
        stage: stage.path(),
        installed: current,
        completed: Default::default(),
        stack: Vec::new(),
        enable: Vec::new(),
    };
    let mut before_publish = |package: &Installed| {
        installer.install_dependencies(package)?;
        if let Some(settings) = runtime {
            let mut settings = settings.clone();
            settings.enabled.extend(installer.enable.clone());
            settings.enabled.push(package.entry.id());
            installer.prepare_runtime(package, &settings)?;
        }
        Ok(())
    };
    let result = match request {
        InstallRequest::Marketplace(entry) => {
            if let Ok(dest) = install_destination(&entry, directory)
                && dest.exists()
            {
                existing_install(&dest.join("extension"), &entry).and_then(|package| {
                    before_publish(&package)?;
                    Ok(package)
                })
            } else {
                install_with_dependencies(&entry, stage.path(), &mut before_publish)
            }
        }
        InstallRequest::Import(preview) => preview.open().and_then(|file| {
            let temp = stage_install(stage.path())?;
            install_package_with_dependencies(
                file,
                stage.path(),
                temp.path(),
                None,
                crate::policy::current,
                &mut before_publish,
            )
        }),
        InstallRequest::Vsix(path) => install_vsix(&path, stage.path(), &mut before_publish),
    };
    if let Ok(package) = &result {
        installer.enable_if_new(package);
    }
    let enable = installer.enable;
    let result = result
        .and_then(|package| publication::commit(directory, stage, &prior, &policy, &package.entry));
    if result.is_err() {
        return (result, vec![]);
    }
    (result, enable)
}

struct DependencyInstaller<'a> {
    directory: &'a Path,
    stage: &'a Path,
    installed: BTreeMap<String, Installed>,
    completed: std::collections::BTreeSet<String>,
    stack: Vec<String>,
    enable: Vec<String>,
}

impl DependencyInstaller<'_> {
    fn prepare_runtime(
        &mut self,
        package: &Installed,
        settings: &crate::extension_adapter::Settings,
    ) -> Result<()> {
        use crate::{extension_adapter::adapter, node_runtime as node};
        let manifest: serde_json::Value =
            dotdir_extension_host::discovery::inventory(&package.root)?;
        if !manifest["main"].is_string() {
            return Ok(());
        }
        let ranges = crate::updates::runtime_ranges(
            self.directory,
            package,
            manifest,
            settings,
            Some(self.stage),
        )?;
        let catalog = crate::extension_adapter::discover_with_catalog(self.directory, settings).1;
        if let Some(root) = catalog.vscode_adapter.as_deref() {
            adapter::program(Some(root))?;
        } else {
            ensure!(
                !self.installed.contains_key(adapter::ID),
                "Enable or repair VS Code Compatibility in Extensions first"
            );
            self.ensure_dependency(adapter::ID, None)?;
            let installed = self
                .installed
                .get(adapter::ID)
                .context("Missing VS Code Compatibility")?;
            adapter::program(Some(&installed.root))?;
        }
        let preferred = settings.node.as_deref();
        if let Some(r) = node::choose(&node::inventory(preferred), preferred, &ranges)? {
            return node::retain(&r.path);
        }
        let base = settings.node_mirror.as_deref().unwrap_or(node::OFFICIAL);
        let (version, _) = node::releases(base, &ranges)?
            .into_iter()
            .next()
            .context("No compatible Node.js release")?;
        node::download(base, &version)?;
        node::resolve(preferred, &ranges)?;
        Ok(())
    }

    fn enable_if_new(&mut self, package: &Installed) {
        let id = package.entry.id();
        if !self.installed.contains_key(&id) && (package.requires_enablement || package.projected) {
            self.enable.push(id);
        }
    }

    fn install_dependencies(&mut self, package: &Installed) -> Result<()> {
        let id = package.entry.id();
        ensure!(
            !self.stack.contains(&id),
            "Circular extension dependency on {id}"
        );
        ensure!(
            self.stack.len() < 32 && self.completed.len() < 64,
            "Too many required extensions"
        );
        if self.completed.contains(&id) {
            return Ok(());
        }
        let imported = dotdir_extension_host::discovery::installed(&package.root)?;
        ensure!(
            imported.identity.id() == id
                && imported.identity.version() == Some(package.entry.version.as_str()),
            "Extension identity changed during installation"
        );
        let required = imported.dependencies;
        self.stack.push(id.clone());
        let result = required.into_iter().try_for_each(|(dependency, range)| {
            self.ensure_dependency(&dependency, range.as_deref())
                .with_context(|| {
                    crate::tr!(
                        "extension-install-install-dependencies-requires",
                        id = id.to_string(),
                        dependency = dependency.to_string()
                    )
                })
        });
        self.stack.pop();
        result?;
        self.completed.insert(id);
        Ok(())
    }

    fn ensure_dependency(&mut self, id: &str, required: Option<&str>) -> Result<()> {
        if required.is_none() && crate::extension_adapter::adapter::provides_dependency(id) {
            return Ok(());
        }
        ensure!(
            !self.stack.iter().any(|active| active == id),
            "Circular extension dependency on {id}"
        );
        let requirement = required.map(node_semver::Range::parse).transpose()?;
        if let Some(range) = &requirement
            && let Some(linked) = crate::bundled::find(id)
        {
            return linked.require(range);
        }
        let accepts = |entry: &Entry| {
            requirement.as_ref().is_none_or(|range| {
                node_semver::Version::parse(&entry.version)
                    .is_ok_and(|version| version.satisfies(range))
            })
        };
        let directory = self.stage;
        if let Some(package) = self.installed.get(id).cloned() {
            ensure!(
                accepts(&package.entry),
                "Installed {id} {} does not satisfy {}. Choose a compatible version in Extensions.",
                package.entry.version,
                required.unwrap_or("*")
            );
            verify_install(&package, &crate::policy::current())?;
            if package.projected {
                crate::native_package::check_projected(&package.root, id, &package.entry.version)?;
            }
            // Existing packages can also have missing transitive dependencies.
            return self.install_dependencies(&package);
        }

        let (namespace, name) = id.split_once('.').context("Invalid dependency ID")?;
        let latest =
            release(namespace, name)?.filter(|entry| entry.installable() && accepts(entry));
        let entry = match latest {
            Some(entry) => entry,
            None if required.is_some() => crate::updates::versions(id, None)?
                .into_iter()
                .find(|entry| entry.installable() && accepts(entry))
                .with_context(|| {
                    crate::tr!(
                        "extension-install-ensure-dependency-no-compatible-release-for",
                        name = (required.unwrap_or("*")).to_string()
                    )
                })?,
            None => anyhow::bail!("No compatible release in the Marketplace"),
        };
        let package = install_with_dependencies(&entry, directory, &mut |package| {
            self.install_dependencies(package)
        })?;
        self.enable_if_new(&package);
        self.installed.insert(id.to_owned(), package);
        Ok(())
    }
}

pub(crate) fn dependents(directory: &Path, id: &str) -> Vec<String> {
    let lock = publication::gate(directory);
    let _read = lock.read().unwrap();
    dependents_unlocked(directory, id)
}

pub(super) fn dependents_unlocked(directory: &Path, id: &str) -> Vec<String> {
    let graph = installed_unlocked(directory)
        .into_iter()
        .filter_map(|(id, package)| {
            let package = dotdir_extension_host::discovery::installed(&package.root).ok()?;
            Some((id, package.dependencies))
        })
        .collect::<Vec<_>>();
    let mut affected = std::collections::BTreeSet::from([id.to_ascii_lowercase()]);
    loop {
        let before = affected.len();
        for (candidate, required) in &graph {
            if required.keys().any(|id| affected.contains(id)) {
                affected.insert(candidate.clone());
            }
        }
        if affected.len() == before {
            break;
        }
    }
    affected.remove(&id.to_ascii_lowercase());
    affected.into_iter().collect()
}

#[cfg(test)]
use dotdir_extension_api::package::dependencies;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    fn write_vsix(path: &Path, manifest: &serde_json::Value) -> Result<()> {
        let mut zip = zip::ZipWriter::new(File::create(path)?);
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(VSIX_MANIFEST, options)?;
        zip.write_all(br#"<PackageManifest><Metadata><Identity Publisher="Example" Id="client" Version="1.0.0"/></Metadata></PackageManifest>"#)?;
        zip.start_file("extension/package.json", options)?;
        serde_json::to_writer(&mut zip, manifest)?;
        if manifest["main"] == "./main.js" {
            zip.start_file("extension/main.js", options)?;
            zip.write_all(b"exports.activate = () => {};")?;
        }
        zip.finish()?;
        Ok(())
    }

    #[test]
    fn failed_graph_publication_rolls_back_and_retry_is_fresh() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let directory = temp.path().join("extensions");
        let archive = temp.path().join("client.vsix");
        let manifest =
            json!({"publisher":"example","name":"client","version":"1.0.0","main":"./main.js"});
        write_vsix(&archive, &manifest)?;
        let stage = stage_install(&directory)?;
        let mut missing = install_from_vsix(&archive, stage.path())?.entry;
        missing.name = "absent".into();
        assert!(
            publication::commit(
                &directory,
                stage,
                &Default::default(),
                &crate::policy::current(),
                &missing
            )
            .is_err()
        );
        assert!(installed(&directory).is_empty());
        let (retry, enable) = install_requested(&directory, InstallRequest::Vsix(archive));
        retry?;
        assert_eq!(enable, ["example.client"]);
        Ok(())
    }

    #[test]
    fn concurrent_install_invalidates_staged_graph() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().join("extensions");
        let archive = temp.path().join("client.vsix");
        write_vsix(
            &archive,
            &json!({"publisher":"example","name":"client","version":"1.0.0"}),
        )?;
        let stage = stage_install(&dir)?;
        let root = install_from_vsix(&archive, stage.path())?;
        let winner = install_from_vsix(&archive, &dir)?;
        let result = publication::commit(
            &dir,
            stage,
            &Default::default(),
            &crate::policy::current(),
            &root.entry,
        );
        assert!(result.err().unwrap().to_string().contains("changed"));
        assert!(winner.root.is_dir());
        Ok(())
    }

    #[test]
    fn vsix_enablement_preserves_existing_choices_and_validates_transitive_dependencies()
    -> Result<()> {
        let temp = tempfile::tempdir()?;
        let directory = temp.path().join("extensions");
        let dependency = directory.join("example.dependency");
        fs::create_dir_all(&dependency)?;
        fs::write(
            dependency.join("package.json"),
            json!({
                "publisher": "example", "name": "dependency", "version": "1.0.0",
                "main": "./main.js", "extensionDependencies": ["vscode.git"]
            })
            .to_string(),
        )?;
        let vsix = temp.path().join("client.vsix");
        let mut manifest = json!({
            "publisher": "example", "name": "client", "version": "1.0.0", "main": "./main.js",
            "dotdirDependencies": {"example.dependency": "^2.0.0"}
        });
        write_vsix(&vsix, &manifest)?;
        let (blocked, enable) = install_requested(&directory, InstallRequest::Vsix(vsix.clone()));
        assert!(
            blocked.is_err(),
            "VSIX may not supply DotDir dependency metadata"
        );
        assert!(enable.is_empty());
        assert!(!installed(&directory).contains_key("example.client"));
        manifest
            .as_object_mut()
            .unwrap()
            .remove("dotdirDependencies");
        manifest["extensionDependencies"] = json!(["example.dependency"]);
        write_vsix(&vsix, &manifest)?;
        let (fresh, enable) = install_requested(&directory, InstallRequest::Vsix(vsix.clone()));
        assert_eq!(fresh?.entry.id(), "example.client");
        assert_eq!(enable, ["example.client"]);
        let (existing, enable) = install_requested(&directory, InstallRequest::Vsix(vsix));
        existing?;
        assert!(enable.is_empty());
        Ok(())
    }

    #[test]
    fn runtime_install_skips_passive_packages_and_rejects_broken_entry_points() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().join("extensions");
        let archive = tmp.path().join("client.vsix");
        let mut manifest =
            json!({"publisher":"example","name":"client","version":"1.0.0","main":"missing.js"});
        let mut settings = crate::extension_adapter::Settings::default();
        settings.node_mirror = Some("invalid".into());
        let install =
            || install_with_runtime(&dir, InstallRequest::Vsix(archive.clone()), Some(&settings));
        write_vsix(&archive, &manifest)?;
        let (result, enabled) = install();
        assert!(
            result
                .err()
                .unwrap()
                .to_string()
                .contains("Missing extension entry point")
        );
        assert!(enabled.is_empty() && installed(&dir).is_empty());
        manifest.as_object_mut().unwrap().remove("main");
        write_vsix(&archive, &manifest)?;
        install().0?;
        Ok(())
    }

    #[test]
    #[ignore = "requires supported Node on PATH and public adapter package"]
    fn runtime_install_reuses_node_and_preserves_existing_vsix_identity() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().join("extensions");
        let archive = tmp.path().join("client.vsix");
        write_vsix(
            &archive,
            &json!({"publisher":"example","name":"client","version":"1.0.0",
            "main":"./main.js","engines":{"node":">=22","vscode":"^1.90.0"}}),
        )?;
        let mut settings = crate::extension_adapter::Settings::default();
        settings.node_mirror = Some("invalid".into());
        let (package, enabled) =
            install_with_runtime(&dir, InstallRequest::Vsix(archive), Some(&settings));
        assert_eq!(package?.entry.id(), "example.client");
        assert_eq!(
            enabled,
            [crate::extension_adapter::adapter::ID, "example.client"]
        );
        settings.enabled = enabled;
        let (extensions, catalog) =
            crate::extension_adapter::discover_with_catalog(&dir, &settings);
        assert_eq!(extensions[0].id, "example.client");
        let adapter = catalog
            .vscode_adapter
            .as_deref()
            .context("Missing installed adapter")?;
        assert!(adapter.starts_with(dir.canonicalize()?));
        crate::extension_adapter::adapter::program(Some(adapter))?;
        Ok(())
    }

    #[test]
    fn uninstall_detects_direct_and_transitive_dependents() -> Result<()> {
        let temp = tempfile::tempdir()?;
        for (name, required, native) in [
            ("leaf", vec![], json!({})),
            ("middle", vec![], json!({"example.leaf":"^1.0.0"})),
            ("top", vec!["Example.Middle"], json!({})),
            ("unrelated", vec![], json!({})),
        ] {
            let package = temp.path().join(name);
            fs::create_dir(&package)?;
            if name == "middle" {
                let root = package.join("extension");
                fs::create_dir(&root)?;
                fs::write(root.join("extension.yaml"),json!({"format":1,"id":"example.middle","api_version":1,"name":"Middle","version":"1.0.0","runtime":"declarative","dependencies":native}).to_string())?;
                continue;
            }
            fs::write(
                package.join("package.json"),
                json!({
                    "publisher":"example", "name": name, "version":"1.0.0",
                    "extensionDependencies": required,
                    "extensionPack":["example.leaf"]
                })
                .to_string(),
            )?;
        }
        assert_eq!(
            dependents(temp.path(), "example.leaf"),
            ["example.middle", "example.top"]
        );
        assert!(dependents(temp.path(), "example.unrelated").is_empty());
        Ok(())
    }

    #[test]
    #[ignore = "requires the public DotDir Marketplace"]
    fn marketplace_installs_astro_and_its_native_dependency() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let directory = temp.path().join("extensions");
        let astro = release("dotdirfm", "astro")?.context("No Astro Marketplace release")?;
        let (result, enable) = install_requested(&directory, InstallRequest::Marketplace(astro));
        assert_eq!(result?.entry.id(), "dotdirfm.astro");
        assert_eq!(enable, ["dotdirfm.typescript", "dotdirfm.astro"]);
        assert!(crate::native_package::resolve(&directory)?.is_file());
        assert_eq!(
            dependents(&directory, "dotdirfm.typescript"),
            ["dotdirfm.astro"]
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires published language components and runtime or local signed archives"]
    fn marketplace_language_component_lifecycle() -> Result<()> {
        for name in ["html", "css", "dockerfile", "tailwindcss"] {
            check_component_install(name)?;
        }
        Ok(())
    }

    fn check_component_install(name: &str) -> Result<()> {
        let temp = tempfile::tempdir()?;
        let directory = temp.path().canonicalize()?.join("extensions");
        let runtime = crate::native_package::component::RUNTIME;
        let id = format!("dotdirfm.{name}");
        let id = id.as_str();
        let mut settings = crate::extension_adapter::Settings::default();
        let request = if let Some(file) =
            std::env::var_os(format!("DOTDIR_TEST_{}_PACKAGE", name.to_uppercase()))
        {
            let worker = std::env::var("DOTDIR_TEST_RUNTIME_PACKAGE")?;
            let (result, enable) =
                install_requested(&directory, InstallRequest::Vsix(worker.into()));
            assert_eq!(result?.entry.id(), runtime);
            settings.enabled.extend(enable);
            InstallRequest::Vsix(file.into())
        } else {
            InstallRequest::Marketplace(
                release("dotdirfm", name)?.with_context(|| format!("No {name} release"))?,
            )
        };
        let (result, enable) = install_requested(&directory, request);
        assert_eq!(result?.entry.id(), id);
        settings.enabled.extend(enable);
        assert!(settings.enabled(runtime) && settings.enabled(id));
        assert_eq!(dependents(&directory, runtime), [id]);
        let catalog = || crate::extension_adapter::discover_with_catalog(&directory, &settings).1;
        let active = catalog();
        let service = active
            .native_languages
            .get(id)
            .context("Component missing")?;
        assert!(service.server_tool.is_some());
        assert!(service.launch(None).test_command().is_err());
        assert!(uninstall(&directory, runtime).is_err());
        // Remove the disposable installation without leaving test files in the OS Trash.
        fs::rename(service.root.parent().unwrap(), temp.path().join("removed"))?;
        assert!(catalog().native_languages.get(id).is_none());
        assert!(dependents(&directory, runtime).is_empty());
        assert!(installed(&directory).contains_key(runtime));
        Ok(())
    }

    #[test]
    fn vsix_dependency_ids_are_case_insensitive() {
        let deps = dependencies(&json!({
            "extensionDependencies": ["Example.Languages", "dotdirfm.typescript"],
            "extensionPack": ["example.optional"]
        }))
        .unwrap();
        assert_eq!(deps.len(), 2);
        assert!(deps["example.languages"].is_none());
        assert!(deps["dotdirfm.typescript"].is_none());
        assert!(dependencies(&json!({"extensionDependencies": ["example/invalid"]})).is_err());
    }
}
