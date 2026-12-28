use zed::settings::LspSettings;
use zed_extension_api as zed;

struct Probe;

impl zed::Extension for Probe {
    fn new() -> Self {
        Self
    }

    fn dap_locator_create_scenario(
        &mut self,
        locator: String,
        task: zed::TaskTemplate,
        label: String,
        adapter: String,
    ) -> Option<zed::DebugScenario> {
        let (build, config) = match locator.as_str() {
            "direct" => (None, zed::serde_json::json!({"program":"direct.dll"})),
            "built" => (
                Some(zed::BuildTaskDefinition::Template(
                    zed::BuildTaskDefinitionTemplatePayload {
                        locator_name: Some(locator),
                        template: task,
                    },
                )),
                zed::serde_json::json!({"args":["custom"]}),
            ),
            _ => return None,
        };
        Some(zed::DebugScenario {
            adapter,
            label,
            build,
            config: config.to_string(),
            tcp_connection: None,
        })
    }
    fn run_dap_locator(
        &mut self,
        _: String,
        task: zed::TaskTemplate,
    ) -> zed::Result<zed::DebugRequest> {
        Ok(zed::DebugRequest::Launch(zed::LaunchRequest {
            program: task.command,
            args: vec![],
            envs: vec![],
            cwd: None,
        }))
    }
    fn dap_config_to_scenario(
        &mut self,
        config: zed::DebugConfig,
    ) -> zed::Result<zed::DebugScenario> {
        let zed::DebugRequest::Launch(launch) = config.request else {
            return Err("expected launch".into());
        };
        Ok(zed::DebugScenario {
            adapter: config.adapter,
            label: config.label,
            build: None,
            config: zed::serde_json::json!({"program":launch.program}).to_string(),
            tcp_connection: None,
        })
    }
    fn dap_request_kind(
        &mut self,
        _: String,
        _: zed::serde_json::Value,
    ) -> zed::Result<zed::StartDebuggingRequestArgumentsRequest> {
        Ok(zed::StartDebuggingRequestArgumentsRequest::Launch)
    }
    fn get_dap_binary(
        &mut self,
        _: String,
        task: zed::DebugTaskDefinition,
        path: Option<String>,
        tree: &zed::Worktree,
    ) -> zed::Result<zed::DebugAdapterBinary> {
        if tree.which("probe") != path || tree.which("other").is_some() {
            return Err("unexpected binaries".into());
        }
        Ok(zed::DebugAdapterBinary {
            command: path,
            arguments: vec![],
            envs: vec![],
            cwd: None,
            connection: None,
            request_args: zed::StartDebuggingRequestArguments {
                configuration: task.config,
                request: zed::StartDebuggingRequestArgumentsRequest::Launch,
            },
        })
    }

    fn language_server_command(
        &mut self,
        _: &zed::LanguageServerId,
        _: &zed::Worktree,
    ) -> zed::Result<zed::Command> {
        let options = zed::GithubReleaseOptions {
            require_assets: true,
            pre_release: false,
        };
        let latest = zed::latest_github_release("example/server", options)?;
        let pinned = zed::github_release_by_tag_name("example/server", &latest.version)?;
        if pinned.version != "v1.2.3" || pinned.assets.len() != 1
            || zed::github_release_by_tag_name("example/server", "other").is_ok()
        {
            return Err("invalid release".into());
        }
        let asset = &pinned.assets[0];
        zed::download_file(&asset.download_url, &asset.name, zed::DownloadedFileType::Uncompressed)?;
        let name = "@example/server";
        let version = zed::npm_package_latest_version(name)?;
        zed::npm_install_package(name, &version)?;
        if zed::npm_package_installed_version(name)? != Some(version)
            || zed::npm_install_package(name, "2.0.0").is_ok()
            || zed::npm_package_latest_version("unrelated").is_ok()
        {
            return Err("invalid npm package".into());
        }
        let node = zed::node_binary_path()?;
        use zed::process::Command;
        let output = Command::new(&node).arg("--version").output()?;
        if output.status != Some(0) || !output.stdout.starts_with(b"v")
            || Command::new("other").arg("--version").output().is_ok()
            || Command::new(&node).arg("--eval").output().is_ok()
            || Command::new(&node).arg("--version").env("PATH", ".").output().is_ok()
        {
            return Err("invalid process permissions".into());
        }
        Ok(zed::Command {
            command: node,
            args: vec!["node_modules/@example/server/cli.js".into(),"--stdio".into()],
            env: vec![],
        })
    }

    fn complete_slash_command_argument(&self, command: zed::SlashCommand, args: Vec<String>) -> zed::Result<Vec<zed::SlashCommandArgumentCompletion>> {
        if args.is_empty() { return Ok(vec![]); }
        Ok(vec![zed::SlashCommandArgumentCompletion {
            label: command.description,
            new_text: args.join(" "),
            run_command: command.requires_argument,
        }])
    }

    fn run_slash_command(&self, command: zed::SlashCommand, args: Vec<String>, tree: Option<&zed::Worktree>) -> zed::Result<zed::SlashCommandOutput> {
        if tree.is_some() || zed::download_file("https://github.com/example/server/releases/download/v1.2.3/server.cjs", "server.cjs", zed::DownloadedFileType::Uncompressed).is_ok() { return Err("unexpected grant".into()); }
        if command.name == "error" { return Err("guest rejected input".into()); }
        let text=args.join("|");
        let end=if command.name=="split" {1} else {text.len() as u32};
        Ok(zed::SlashCommandOutput {text, sections:vec![zed::SlashCommandOutputSection{
            label:command.tooltip_text,range:(0..end).into(),
        }]})
    }

    fn label_for_completion(&self, _: &zed::LanguageServerId, item: zed::lsp::Completion) -> Option<zed::CodeLabel> {
        if !matches!(item.kind, Some(zed::lsp::CompletionKind::Property)) { return None; }
        let end = item.label.len() as u32;
        Some(zed::CodeLabel {
            code: format!("{}: red", item.label),
            spans: vec![zed::CodeLabelSpan::code_range(0..end), zed::CodeLabelSpan::literal(": red", Some("string".into()))],
            filter_range: (0..end).into(),
        })
    }

    fn label_for_symbol(&self, _: &zed::LanguageServerId, item: zed::lsp::Symbol) -> Option<zed::CodeLabel> {
        let end = item.name.len() as u32;
        Some(zed::CodeLabel {
            code: String::new(),
            spans: vec![zed::CodeLabelSpan::literal(item.name, Some("type".into()))],
            filter_range: (0..end).into(),
        })
    }

    fn language_server_additional_initialization_options(
        &mut self,
        _: &zed::LanguageServerId,
        target: &zed::LanguageServerId,
        _: &zed::Worktree,
    ) -> zed::Result<Option<zed::serde_json::Value>> {
        Ok(Some(zed::serde_json::json!({"target":target.as_ref(), "provideFormatter":false, "command":"blocked"})))
    }

    fn language_server_additional_workspace_configuration(
        &mut self,
        id: &zed::LanguageServerId,
        target: &zed::LanguageServerId,
        tree: &zed::Worktree,
    ) -> zed::Result<Option<zed::serde_json::Value>> {
        if LspSettings::for_worktree(target.as_ref(), tree).is_ok() {
            return Err("target settings leaked".into());
        }
        let settings = LspSettings::for_worktree(id.as_ref(), tree)?.settings;
        let project = tree.read_text_file("package.json")?;
        Ok(Some(zed::serde_json::json!({
            "html":{"scope":settings,"project":project,"validate":false},
            "executable":"blocked"
        })))
    }

    fn language_server_workspace_configuration(
        &mut self,
        id: &zed::LanguageServerId,
        tree: &zed::Worktree,
    ) -> zed::Result<Option<zed::serde_json::Value>> {
        let settings = LspSettings::for_worktree(id.as_ref(), tree)?.settings;
        let text = tree.read_text_file("package.json")?;
        if tree.read_text_file("../outside").is_ok()
            || tree.which("sh").is_some()
            || LspSettings::for_worktree("other", tree).is_ok()
            || zed::download_file(
                "https://example.net/server.cjs",
                "server.cjs",
                zed::DownloadedFileType::Uncompressed,
            )
            .is_ok()
        {
            return Err("Unexpected access".into());
        }
        zed::download_file(
            "https://github.com/example/server/releases/download/v1.2.3/server.cjs",
            "server.cjs",
            zed::DownloadedFileType::Uncompressed,
        )?;
        Ok(Some(
            zed::serde_json::json!({"project": text, "settings": settings}),
        ))
    }
}

zed::register_extension!(Probe);
