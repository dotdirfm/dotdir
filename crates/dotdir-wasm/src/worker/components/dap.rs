//! Zed 0.7 DAP exports. The component can translate data, never start an adapter.
use super::*;
use serde_json::Value;
type Env = Vec<(String, String)>;

#[derive(ComponentType, Lift, Lower)]
#[component(record)]
struct Launch {
    program: String,
    cwd: Option<String>,
    args: Vec<String>,
    envs: Env,
}
#[derive(ComponentType, Lift, Lower)]
#[component(record)]
struct Attach {
    #[component(name = "process-id")]
    pid: Option<u32>,
}
#[derive(ComponentType, Lift, Lower)]
#[component(variant)]
enum Target {
    #[component(name = "launch")]
    Launch(Launch),
    #[component(name = "attach")]
    Attach(Attach),
}
#[derive(ComponentType, Lower)]
#[component(record)]
struct Config {
    label: String,
    adapter: String,
    request: Target,
    #[component(name = "stop-on-entry")]
    stop: Option<bool>,
}
#[derive(ComponentType, Lift, Lower, serde::Deserialize)]
#[component(record)]
struct Task {
    label: String,
    command: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: Env,
    cwd: Option<String>,
}
#[derive(ComponentType, Lift)]
#[component(record)]
struct Template {
    #[component(name = "locator-name")]
    locator: Option<String>,
    template: Task,
}
#[derive(ComponentType, Lift)]
#[component(variant)]
enum Build {
    #[component(name = "by-name")]
    ByName(String),
    #[component(name = "template")]
    Template(Template),
}
#[derive(ComponentType, Lift, Lower)]
#[component(record)]
struct TcpTemplate {
    port: Option<u16>,
    host: Option<u32>,
    timeout: Option<u64>,
}
#[derive(ComponentType, Lift)]
#[component(record)]
#[expect(
    dead_code,
    reason = "WIT connection fields must be lifted even though TCP plans are rejected"
)]
struct Tcp {
    port: u16,
    host: u32,
    timeout: Option<u64>,
}
#[derive(ComponentType, Lift)]
#[component(record)]
struct Scenario {
    label: String,
    adapter: String,
    build: Option<Build>,
    config: String,
    #[component(name = "tcp-connection")]
    tcp: Option<TcpTemplate>,
}
#[derive(ComponentType, Lower)]
#[component(record)]
struct Definition {
    label: String,
    adapter: String,
    config: String,
    #[component(name = "tcp-connection")]
    tcp: Option<TcpTemplate>,
}
#[derive(ComponentType, Lift, PartialEq, Eq)]
#[component(enum)]
#[repr(u8)]
enum Kind {
    #[component(name = "launch")]
    Launch,
    #[component(name = "attach")]
    Attach,
}
#[derive(ComponentType, Lift)]
#[component(record)]
struct RequestArgs {
    configuration: String,
    request: Kind,
}
#[derive(ComponentType, Lift)]
#[component(record)]
struct Binary {
    command: Option<String>,
    arguments: Vec<String>,
    envs: Env,
    cwd: Option<String>,
    connection: Option<Tcp>,
    #[component(name = "request-args")]
    request: RequestArgs,
}
type Guest<T> = (Result<T, String>,);

pub(super) fn plan(
    instance: Instance,
    adapter: String,
    binary: String,
    config: Value,
    store: &mut Store<State>,
) -> Result<Reply> {
    ensure!(
        config.is_object() && config.to_string().len() <= 16384,
        "Invalid debug settings"
    );
    let label = config["label"].as_str().unwrap_or(&adapter).to_owned();
    let mut extra = Value::Null;
    let target = match config["request"].as_str() {
        Some("launch") => Target::Launch(Launch {
            program: config["program"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .context("Missing debug program")?
                .into(),
            cwd: config["cwd"].as_str().map(String::from),
            args: config
                .get("args")
                .map(|v| serde_json::from_value(v.clone()))
                .transpose()?
                .unwrap_or_default(),
            envs: vec![],
        }),
        Some("attach") => Target::Attach(Attach {
            pid: Some(
                serde_json::from_value::<u32>(config["processId"].clone())
                    .context("Missing processId")?,
            ),
        }),
        Some("locator") => {
            // A locator may describe an already built task, but cannot run its
            // build or use process:exec. Only a pure target lookup is accepted.
            let locator = config["locator"]
                .as_str()
                .context("Missing locator")?
                .to_owned();
            let task: Task = serde_json::from_value(config["task"].clone())?;
            let scenario = instance
                .get_typed_func::<(String, Task, String, String), (Option<Scenario>,)>(
                    &mut *store,
                    "dap-locator-create-scenario",
                )?
                .call(
                    &mut *store,
                    (locator.clone(), task, label.clone(), adapter.clone()),
                )?
                .0
                .context("No matching debug locator")?;
            ensure!(
                scenario.adapter == adapter && scenario.tcp.is_none(),
                "Unexpected locator adapter"
            );
            if scenario.build.is_none() {
                return resolve(
                    instance,
                    store,
                    adapter,
                    binary,
                    scenario,
                    Value::Null,
                    Kind::Launch,
                );
            }
            extra = serde_json::from_str(&scenario.config)?;
            let task = match scenario.build {
                Some(Build::Template(t)) if t.locator.as_deref() == Some(&locator) => t.template,
                Some(Build::ByName(name)) => anyhow::bail!("Named build tasks unavailable: {name}"),
                _ => anyhow::bail!("Expected a resolved locator template"),
            };
            instance
                .get_typed_func::<(String, Task), Guest<Target>>(&mut *store, "run-dap-locator")?
                .call(&mut *store, (locator, task))?
                .0
                .map_err(anyhow::Error::msg)?
        }
        _ => anyhow::bail!("Expected launch, attach or locator"),
    };
    let expected = match &target {
        Target::Launch(_) => Kind::Launch,
        Target::Attach(a) => {
            ensure!(a.pid.is_some_and(|p| p > 0), "Invalid process id");
            Kind::Attach
        }
    };
    let input = Config {
        label,
        adapter: adapter.clone(),
        request: target,
        stop: config
            .get("stopOnEntry")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?,
    };
    let scenario = instance
        .get_typed_func::<(Config,), Guest<Scenario>>(&mut *store, "dap-config-to-scenario")?
        .call(&mut *store, (input,))?
        .0
        .map_err(anyhow::Error::msg)?;
    resolve(instance, store, adapter, binary, scenario, extra, expected)
}

fn resolve(
    instance: Instance,
    store: &mut Store<State>,
    adapter: String,
    binary: String,
    scenario: Scenario,
    extra: Value,
    expected: Kind,
) -> Result<Reply> {
    ensure!(
        scenario.adapter == adapter && scenario.build.is_none() && scenario.tcp.is_none(),
        "Unsupported debug scenario"
    );
    let mut data: Value = serde_json::from_str(&scenario.config)?;
    if let Some(fields) = extra.as_object() {
        data.as_object_mut()
            .context("Invalid debug configuration")?
            .extend(fields.clone());
    }
    let config = data.to_string();
    ensure!(
        data.is_object() && config.len() <= 16384,
        "Invalid debug configuration"
    );
    let kind = instance
        .get_typed_func::<(String, String), Guest<Kind>>(&mut *store, "dap-request-kind")?
        .call(&mut *store, (adapter.clone(), config.clone()))?
        .0
        .map_err(anyhow::Error::msg)?;
    ensure!(kind == expected, "Debug request changed");
    let definition = Definition {
        label: scenario.label,
        adapter: adapter.clone(),
        config,
        tcp: None,
    };
    let result = instance
        .get_typed_func::<(String, Definition, Option<String>, Resource<Worktree>), Guest<Binary>>(
            &mut *store,
            "get-dap-binary",
        )?
        .call(
            &mut *store,
            (
                adapter,
                definition,
                Some(binary.clone()),
                Resource::new_borrow(1),
            ),
        )?
        .0
        .map_err(anyhow::Error::msg)?;
    ensure!(
        result.connection.is_none()
            && result.envs.is_empty()
            && result.command.as_ref() == Some(&binary)
            && result.request.request == kind
            && result
                .cwd
                .as_deref()
                .is_none_or(|s| Some(s) == data["cwd"].as_str()),
        "Unapproved debug launch"
    );
    let configuration: Value = serde_json::from_str(&result.request.configuration)?;
    ensure!(configuration == data, "Debug adapter changed scenario");
    Ok(Reply::Debug {
        command: binary,
        args: result.arguments,
        request: match kind {
            Kind::Launch => "launch",
            Kind::Attach => "attach",
        }
        .into(),
        configuration,
    })
}
