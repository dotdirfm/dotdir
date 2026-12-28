//! SDK tools are typed requests for the approved offline toolchain. The worker
//! cannot invoke a package manager, follow URLs or execute processes itself.
use super::*;

#[derive(ComponentType, Lift)]
#[component(record)]
struct Options {
    #[component(name = "require-assets")]
    require_assets: bool,
    #[component(name = "pre-release")]
    pre_release: bool,
}
#[derive(ComponentType, Lower, serde::Deserialize)]
#[component(record)]
struct Asset {
    name: String,
    #[component(name = "download-url")]
    download_url: String,
}
#[derive(ComponentType, Lower, serde::Deserialize)]
#[component(record)]
struct Release {
    version: String,
    assets: Vec<Asset>,
}
#[derive(ComponentType, Lower)]
#[component(record)]
struct ProcessOutput {
    status: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

fn query<T: serde::de::DeserializeOwned>(s: &mut State, req: HostRequest) -> Result<T, String> {
    serde_json::from_value(request(s, req)?).map_err(|_| "Invalid tool response".into())
}

fn release(s: &mut State, repository: String, tag: Option<String>) -> Result<Release, String> {
    if repository.len() > 256 || tag.as_ref().is_some_and(|v| v.len() > 128) {
        return Err("Invalid release request".into());
    }
    query(s, HostRequest::Release { repository, tag })
}

fn npm(s: &mut State, package: String, version: Option<String>) -> Result<String, String> {
    if package.len() > 214 || version.as_ref().is_some_and(|v| v.len() > 128) {
        return Err("Invalid npm request".into());
    }
    query(s, HostRequest::Npm { package, version })
}

fn run(s: &mut State, cmd: Command) -> Result<ProcessOutput, String> {
    if !cmd.env.is_empty() || cmd.command.len() > 4096 || cmd.args != ["--version"] {
        return Err("Process denied".into());
    }
    let version: String = query(
        s,
        HostRequest::NodeVersion {
            executable: cmd.command,
        },
    )?;
    Ok(ProcessOutput {
        status: Some(0),
        stdout: format!("v{version}\n").into_bytes(),
        stderr: vec![],
    })
}

pub(super) fn link(linker: &mut Linker<State>) -> Result<()> {
    let mut github = linker.instance("zed:extension/github")?;
    github.func_wrap(
        "latest-github-release",
        |mut s: StoreContextMut<State>, (repo, options): (String, Options)| {
            // A pinned stable release always includes its one reviewed asset.
            let Options {
                require_assets,
                pre_release,
            } = options;
            let _ = (require_assets, pre_release);
            Ok((release(s.data_mut(), repo, None),))
        },
    )?;
    github.func_wrap(
        "github-release-by-tag-name",
        |mut s: StoreContextMut<State>, (repo, tag): (String, String)| {
            Ok((release(s.data_mut(), repo, Some(tag)),))
        },
    )?;
    let mut node = linker.instance("zed:extension/nodejs")?;
    node.func_wrap("node-binary-path", |mut s: StoreContextMut<State>, ()| {
        Ok((query::<String>(s.data_mut(), HostRequest::NodePath),))
    })?;
    node.func_wrap(
        "npm-package-latest-version",
        |mut s: StoreContextMut<State>, (name,): (String,)| Ok((npm(s.data_mut(), name, None),)),
    )?;
    node.func_wrap(
        "npm-package-installed-version",
        |mut s: StoreContextMut<State>, (name,): (String,)| {
            Ok((npm(s.data_mut(), name, None).map(Some),))
        },
    )?;
    node.func_wrap(
        "npm-install-package",
        |mut s: StoreContextMut<State>, (name, version): (String, String)| {
            Ok((npm(s.data_mut(), name, Some(version)).map(|_| ()),))
        },
    )?;
    linker.instance("zed:extension/process")?.func_wrap(
        "run-command",
        |mut s: StoreContextMut<State>, (cmd,): (Command,)| Ok((run(s.data_mut(), cmd),)),
    )?;
    Ok(())
}
