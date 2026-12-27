//! Test-only access to the actual linker with an isolated compilation cache.
use super::*;
use serde_json::json;
use std::{fs, path::PathBuf, time::Instant};

#[derive(serde::Deserialize)]
struct Case {
    name: String,
    module: PathBuf,
    world: World,
    id: String,
    binary: String,
    args: Vec<String>,
    configuration: bool,
    formatter: bool,
}

#[test]
#[ignore = "scripts/test-components.py builds locked WASIp2 guests"]
fn component_cache_matrix() -> Result<()> {
    let input = std::env::var("DOTDIR_MATRIX")?;
    let cases: Vec<Case> = serde_json::from_slice(&fs::read(input)?)?;
    let mut measurements = vec![];
    // Wasmtime's cache worker can still write bookkeeping files after the
    // last engine drops. The parent harness deletes the caches after process exit.
    let cache =
        PathBuf::from(std::env::var_os("DOTDIR_MATRIX_CACHE").context("Missing matrix cache")?);
    for (index, case) in cases.into_iter().enumerate() {
        let directory = cache.join(index.to_string());
        fs::create_dir(&directory)?;
        let module = STANDARD.encode(fs::read(&case.module)?);
        let mut times = Vec::new();
        for cached in [false, true] {
            let start = Instant::now();
            let runtime = Runtime::new(Some(&directory))?;
            let weak = runtime.engine.weak();
            let call = |operation| {
                invoke(
                    &runtime,
                    Request {
                        module: module.clone(),
                        world: case.world,
                        operation,
                    },
                )
            };
            let settings = json!({"project": if cached {"second"} else {"first"}});
            let plan = call(Operation::LanguageServer {
                id: case.id.clone(),
                binary: case.binary.clone(),
                settings: settings.clone(),
            })
            .with_context(|| format!("{} server plan", case.name))?;
            times.push(start.elapsed().as_millis() as u64);
            assert_eq!(runtime.hits() > 0, cached, "{} cache", case.name);
            let Reply::Server {
                command,
                args,
                options,
            } = plan
            else {
                anyhow::bail!("Expected a server")
            };
            assert_eq!(command, case.binary);
            assert_eq!(args, case.args);
            if case.formatter {
                assert_eq!(
                    options.context("Missing formatter flag")?["provideFormatter"],
                    true
                );
            }
            if case.configuration {
                let Reply::Configuration {
                    settings: Some(config),
                } = call(Operation::Configuration {
                    id: case.id.clone(),
                    settings: settings.clone(),
                })?
                else {
                    anyhow::bail!("Expected settings")
                };
                assert_eq!(config["project"], settings["project"]);
                if case.name == "css" {
                    for key in ["css", "scss", "less"] {
                        assert!(config[key].is_object());
                    }
                }
            }
            drop(runtime);
            ensure!(weak.upgrade().is_none(), "Leaked engine for {}", case.name);
        }
        measurements.push(json!({"name":case.name,"cold_ms":times[0],"cached_ms":times[1]}));
    }
    fs::write(
        std::env::var("DOTDIR_TIMINGS")?,
        serde_json::to_vec(&measurements)?,
    )?;
    Ok(())
}
