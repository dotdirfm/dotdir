use anyhow::Result;
use dotdir_provider_api::{Guest, recv, send};
use dotdir_wasm::{Plugin, Runtime};
use serde_json::{Value, json};
use std::io::Cursor;

fn module(runtime: &Runtime, request: &str, repeat: bool) -> Result<Plugin> {
    module_with_response(
        runtime,
        request,
        repeat,
        4,
        "i32.const 0 i32.load8_u i32.const 110 i32.ne i32.const 0 i32.load8_u i32.const 116 i32.ne i32.and",
    )
}

fn module_with_response(
    runtime: &Runtime,
    request: &str,
    repeat: bool,
    size: usize,
    check: &str,
) -> Result<Plugin> {
    let result = r#"{"result":{"message":"done"}}"#;
    let first = (512u64 << 32) + request.len() as u64;
    let next = if repeat {
        first
    } else {
        (2048u64 << 32) + result.len() as u64
    };
    runtime.compile(&wat::parse_str(format!(
        r#"(module
        (memory (export "memory") 1)
        (data (i32.const 512) {request:?})
        (data (i32.const 2048) {result:?})
        (func (export "dotdir_input_v1") (param i32) (result i32) i32.const 0)
        (func (export "dotdir_run_v1") (param i32) (result i64) i64.const {first})
        (func (export "dotdir_resume_v1") (param i32) (result i64)
         local.get 0 i32.const {size} i32.ne if unreachable end
         {check} if unreachable end
         i64.const {next}))"#
    ))?)
}

const REQUEST: &str = r#"{"service":{"action":"openTerminal","name":"Build","placement":{"location":"editor","column":-2}}}"#;

#[test]
fn command_uses_framed_service_and_pure_call_cannot_dispatch() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let runtime = Runtime::new(Some(dir.path()))?;
    let plugin = module(&runtime, REQUEST, false)?;
    assert_eq!(plugin.call(b"", 0, &plugin.token())?, REQUEST.as_bytes());
    let mut input = vec![];
    send(
        &mut input,
        &json!({"protocol":1,"command":"build","context":{},"event":null}),
    )?;
    send(&mut input, &Ok::<_, String>(Value::Null))?;
    let mut output = vec![];
    plugin.serve_command(Guest::new(Cursor::new(input), &mut output), &plugin.token())?;
    assert_eq!(output[..4], [0; 4]);
    let mut frames = &output[4..];
    let frame: Value = recv(&mut frames)?;
    assert_eq!(
        frame,
        json!({"workspace":null,"request":{"protocol":1,"event":serde_json::from_str::<Value>(REQUEST)?["service"]}})
    );
    assert_eq!(
        recv::<Value>(&mut frames)?,
        json!({"Ok":{"message":"done"}})
    );
    assert!(frames.is_empty());
    assert_eq!(runtime.active(), 0);
    Ok(())
}

#[test]
fn unknown_calls_policy_denial_and_callback_loops_fail_closed() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let runtime = Runtime::new(Some(dir.path()))?;
    let bad = module(
        &runtime,
        r#"{"service":{"action":"storage","workspace":"/","storage":{}}}"#,
        false,
    )?;
    let mut output = vec![];
    assert!(
        bad.run_command(
            &Value::Null,
            &bad.token(),
            &mut Guest::new(std::io::empty(), &mut output)
        )
        .is_err()
    );
    assert!(output.is_empty());
    let plugin = module(&runtime, REQUEST, true)?;
    let mut denied = vec![];
    send(&mut denied, &Err::<Value, _>("Workspace is not trusted"))?;
    let err = plugin
        .run_command(
            &Value::Null,
            &plugin.token(),
            &mut Guest::new(Cursor::new(denied), &mut output),
        )
        .unwrap_err();
    assert!(err.to_string().contains("not trusted"));
    let mut replies = vec![];
    for _ in 0..32 {
        send(&mut replies, &Ok::<_, String>(Value::Null))?;
    }
    let err = plugin
        .run_command(
            &Value::Null,
            &plugin.token(),
            &mut Guest::new(Cursor::new(replies), &mut output),
        )
        .unwrap_err();
    assert!(err.to_string().contains("Too many"));
    assert_eq!(runtime.active(), 0);
    Ok(())
}

#[test]
fn rust_and_wasm_publish_identical_test_results() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let runtime = Runtime::new(Some(dir.path()))?;
    let controller = json!({"id":"unit","label":"Unit","run":3,"items":[{"id":"test","label":"Test","state":"passed"}]});
    let request = json!({"service":{"action":"publishTests","controller":controller}});
    let plugin = module(&runtime, &request.to_string(), false)?;
    let mut reply = vec![];
    send(&mut reply, &Ok::<_, String>(true))?;
    let mut native = vec![];
    assert!(Guest::new(Cursor::new(&reply), &mut native).publish_tests(controller)?);
    let mut wasm = vec![];
    plugin.run_command(
        &Value::Null,
        &plugin.token(),
        &mut Guest::new(Cursor::new(&reply), &mut wasm),
    )?;
    assert_eq!(native, wasm);
    Ok(())
}

#[test]
fn rust_and_wasm_request_the_same_task_picker() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let runtime = Runtime::new(Some(dir.path()))?;
    let tasks = json!([{"id":"test","label":"Test"}]);
    let request = json!({"service":{"action":"pickTask","tasks":tasks}});
    let plugin = module_with_response(
        &runtime,
        &request.to_string(),
        false,
        6,
        "i32.const 1 i32.load i32.const 0x74736574 i32.ne",
    )?;
    let mut reply = vec![];
    send(&mut reply, &Ok::<_, String>("test"))?;
    let mut native = vec![];
    assert_eq!(
        Guest::new(Cursor::new(&reply), &mut native)
            .pick_task(tasks)?
            .as_deref(),
        Some("test")
    );
    let mut wasm = vec![];
    plugin.run_command(
        &Value::Null,
        &plugin.token(),
        &mut Guest::new(Cursor::new(&reply), &mut wasm),
    )?;
    assert_eq!(native, wasm);
    Ok(())
}
