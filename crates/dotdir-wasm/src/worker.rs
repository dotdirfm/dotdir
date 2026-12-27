//! Optional worker-side runtime for pure byte-to-byte calls and sandboxed commands.
//! Compile signed package *Wasm* only. Never accept native cache blobs from a guest.
use anyhow::{Result, ensure};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use wasmtime::{
    Cache, CacheConfig, Config, Engine, Instance, Module, Store, StoreLimitsBuilder, UpdateDeadline,
};

const MIB: usize = 1024 * 1024;
const MAX_CALLS: usize = 4;

pub struct Runtime {
    engine: Engine,
    cache: Cache,
    active: Arc<AtomicUsize>,
}

impl Runtime {
    pub fn new(directory: Option<&std::path::Path>) -> Result<Self> {
        let mut settings = CacheConfig::new();
        // Wasmtime normally recompresses popular cache entries at zstd level
        // 20 after 256 hits. Avoid the large transient allocation on reload.
        let baseline = settings.baseline_compression_level();
        settings.with_optimized_compression_level(baseline);
        if let Some(dir) = directory {
            settings.with_directory(dir);
        }
        let cache = Cache::new(settings)?;
        let mut config = Config::new();
        config
            .cache(Some(cache.clone()))
            .consume_fuel(true)
            .epoch_interruption(true)
            .memory_reservation(128 * MIB as u64);
        Ok(Self {
            engine: Engine::new(&config)?,
            cache,
            active: Arc::default(),
        })
    }
    pub fn hits(&self) -> usize {
        self.cache.cache_hits()
    }
    pub fn active(&self) -> usize {
        self.active.load(Ordering::Acquire)
    }
    pub fn compile(&self, wasm: &[u8]) -> Result<Plugin> {
        ensure!(wasm.len() <= 16 * MIB, "Wasm module exceeds size limit");
        let module = Module::from_binary(&self.engine, wasm)?;
        ensure!(module.imports().len() == 0, "Guest imports are disabled");
        Ok(Plugin {
            module,
            active: self.active.clone(),
        })
    }
}

pub struct Plugin {
    module: Module,
    active: Arc<AtomicUsize>,
}
#[derive(Clone)]
pub struct Cancellation {
    engine: Engine,
    cancelled: Arc<AtomicBool>,
}
impl Cancellation {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.engine.increment_epoch();
    }
}

struct Slot<'a>(&'a AtomicUsize);
impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
enum Step {
    Service(serde_json::Value),
    Result(serde_json::Value),
}

type Service<'a> = dyn FnMut(serde_json::Value) -> Result<serde_json::Value> + 'a;

impl Plugin {
    pub fn token(&self) -> Cancellation {
        Cancellation {
            engine: self.module.engine().clone(),
            cancelled: Arc::default(),
        }
    }

    /// May run concurrently on worker threads. A trap cannot poison later calls.
    /// Drop the last Plugin to release the compiled module, independent of disk caching.
    pub fn call(&self, input: &[u8], flags: u32, token: &Cancellation) -> Result<Vec<u8>> {
        self.execute(input, flags, token, None)
    }

    /// Run one command inside an authorized provider worker. Only the worker
    /// controls the service channel. Pure parser calls never enter this path.
    pub fn run_command<I: std::io::Read, O: std::io::Write>(
        &self,
        input: &serde_json::Value,
        token: &Cancellation,
        guest: &mut dotdir_provider_api::Guest<I, O>,
    ) -> Result<serde_json::Value> {
        let input = serde_json::to_vec(input)?;
        let bytes = self.execute(
            &input,
            0,
            token,
            Some(&mut |event| guest.command_service(event)),
        )?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub fn serve_command<I: std::io::Read, O: std::io::Write>(
        &self,
        guest: dotdir_provider_api::Guest<I, O>,
        token: &Cancellation,
    ) -> Result<()> {
        guest.serve(|guest, command, context, event| {
            self.run_command(
                &serde_json::json!({ "command":command, "context":context, "event":event }),
                token,
                guest,
            )
        })
    }

    fn execute(
        &self,
        input: &[u8],
        flags: u32,
        token: &Cancellation,
        mut service: Option<&mut Service<'_>>,
    ) -> Result<Vec<u8>> {
        ensure!(input.len() <= 16 * MIB, "Guest input too large");
        ensure!(
            Engine::same(self.module.engine(), &token.engine),
            "Cancellation token belongs to another runtime"
        );
        ensure!(
            self.active
                .try_update(Ordering::AcqRel, Ordering::Acquire, |n| (n < MAX_CALLS)
                    .then_some(n + 1))
                .is_ok(),
            "All Wasm workers busy"
        );
        // The slot outlives the store, including on early returns and traps.
        let _slot = Slot(&self.active);
        let limits = StoreLimitsBuilder::new()
            .instances(1)
            .memories(1)
            .tables(2)
            .memory_size(128 * MIB)
            .table_elements(65536)
            .trap_on_grow_failure(true)
            .build();
        let mut store = Store::new(self.module.engine(), limits);
        store.limiter(|state| state);
        store.set_fuel(500_000_000)?;
        let stopped = token.cancelled.clone();
        store.epoch_deadline_callback(move |_| {
            Ok(if stopped.load(Ordering::Acquire) {
                UpdateDeadline::Interrupt
            } else {
                UpdateDeadline::Continue(1)
            })
        });
        store.set_epoch_deadline(1);
        ensure!(!token.cancelled.load(Ordering::Acquire), "Guest cancelled");
        let instance = Instance::new(&mut store, &self.module, &[])?;
        let memory = instance
            .get_memory(&mut store, "memory")
            .ok_or_else(|| anyhow::anyhow!("Missing guest memory"))?;
        let alloc = instance.get_typed_func::<u32, u32>(&mut store, "dotdir_input_v1")?;
        let run = instance.get_typed_func::<u32, u64>(&mut store, "dotdir_run_v1")?;
        // Optional read-only environment handshake. No imports, WASI, or
        // access to host memory. The guest copies what it needs before input.
        if instance
            .get_export(&mut store, "dotdir_environment_v1")
            .is_some()
        {
            let init =
                instance.get_typed_func::<(u32, u32), ()>(&mut store, "dotdir_environment_v1")?;
            let env = include_bytes!("../../../extensions/sdk/environment.json");
            let address = alloc.call(&mut store, env.len() as u32)?;
            memory.write(&mut store, address as usize, env)?;
            init.call(&mut store, (address, env.len() as u32))?;
        }
        let address = alloc.call(&mut store, input.len() as u32)?;
        memory.write(&mut store, address as usize, input)?;
        let mut result = run.call(&mut store, flags)?;
        // A whole conversation shares one store, fuel budget and cancellation token.
        let mut remaining = 32;
        loop {
            let len = result as u32 as usize;
            ensure!(len <= 4 * MIB, "Guest reply too large");
            let mut bytes = vec![0; len];
            memory.read(&store, (result >> 32) as usize, &mut bytes)?;
            ensure!(!token.cancelled.load(Ordering::Acquire), "Guest cancelled");
            let Some(send) = service.as_mut() else {
                return Ok(bytes);
            };
            match serde_json::from_slice::<Step>(&bytes)? {
                Step::Result(value) => return Ok(serde_json::to_vec(&value)?),
                Step::Service(event) => {
                    ensure!(remaining > 0, "Too many guest service requests");
                    remaining -= 1;
                    // Verify the continuation before dispatching any side effects.
                    let resume =
                        instance.get_typed_func::<u32, u64>(&mut store, "dotdir_resume_v1")?;
                    let reply = serde_json::to_vec(&send(event)?)?;
                    ensure!(reply.len() <= 4 * MIB, "Service reply too large");
                    ensure!(!token.cancelled.load(Ordering::Acquire), "Guest cancelled");
                    let len = reply.len() as u32;
                    let address = alloc.call(&mut store, len)?;
                    memory.write(&mut store, address as usize, &reply)?;
                    result = resume.call(&mut store, len)?;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn guest(body: &str) -> Vec<u8> {
        wat::parse_str(format!(
            r#"(module (memory (export "memory") 1)
        (func (export "dotdir_input_v1") (param i32) (result i32) i32.const 0)
        (func (export "dotdir_run_v1") (param i32) (result i64) {body}))"#
        ))
        .unwrap()
    }
    #[test]
    fn guest_receives_environment_separately_from_request() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let runtime = Runtime::new(Some(dir.path()))?;
        let code = wat::parse_str(
            r#"(module (memory (export "memory") 1)
          (global $n (mut i32) (i32.const 0))
          (func (export "dotdir_input_v1") (param i32) (result i32) global.get $n)
          (func (export "dotdir_environment_v1") (param i32 i32) local.get 1 global.set $n)
          (func (export "dotdir_run_v1") (param i32) (result i64) global.get $n i64.extend_i32_u))"#,
        )?;
        let plugin = runtime.compile(&code)?;
        let bytes = plugin.call(b"unrelated", 0, &plugin.token())?;
        assert_eq!(
            std::str::from_utf8(&bytes)?.trim(),
            r#"{"isAgentManaged":false,"isTelemetryEnabled":false}"#
        );
        Ok(())
    }

    #[test]
    fn isolated_parallel_calls_and_cache_reload() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let runtime = Runtime::new(Some(dir.path()))?;
        let weak = runtime.engine.weak();
        let code = guest("i64.const 1");
        {
            let plugin = runtime.compile(&code)?;
            std::thread::scope(|s| {
                for value in 1..=4 {
                    let p = &plugin;
                    s.spawn(move || assert_eq!(p.call(&[value], 0, &p.token()).unwrap(), [value]));
                }
            });
            assert_eq!(plugin.call(&[], 0, &plugin.token())?, [0]);
        }
        assert_eq!(runtime.active(), 0);
        drop(runtime);
        assert!(weak.upgrade().is_none(), "guest or store kept engine alive");
        let runtime = Runtime::new(Some(dir.path()))?;
        let _reload = runtime.compile(&code)?;
        assert!(runtime.hits() > 0);
        let changed = runtime.compile(&guest("i64.const 0"))?;
        assert!(changed.call(&[1], 0, &changed.token())?.is_empty());
        Ok(())
    }
    #[test]
    fn refuse_imports_and_contain_traps() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let runtime = Runtime::new(Some(dir.path()))?;
        assert!(
            runtime
                .compile(&wat::parse_str(
                    r#"(module (import "host" "file" (func)))"#
                )?)
                .is_err()
        );
        for body in [
            "i64.const -1",
            "i64.const 4294967296000001",
            "i32.const 4096 memory.grow drop i64.const 0",
            "unreachable",
        ] {
            let plugin = runtime.compile(&guest(body))?;
            assert!(plugin.call(&[], 0, &plugin.token()).is_err());
            assert_eq!(runtime.active(), 0);
        }
        let plugin = runtime.compile(&guest("(loop br 0) unreachable"))?;
        let cancelled = plugin.token();
        cancelled.cancel();
        assert!(
            plugin
                .call(&[], 0, &cancelled)
                .unwrap_err()
                .to_string()
                .contains("cancelled")
        );
        let token = plugin.token();
        std::thread::scope(|s| {
            let task = s.spawn(|| plugin.call(&[], 0, &token));
            while runtime.active() == 0 && !task.is_finished() {
                std::thread::yield_now();
            }
            token.cancel();
            assert!(task.join().unwrap().is_err());
        });
        assert_eq!(runtime.active(), 0);
        Ok(())
    }
}

#[cfg(feature = "components")]
pub mod components;
