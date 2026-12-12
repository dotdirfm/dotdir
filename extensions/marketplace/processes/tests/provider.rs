use dotdir_provider_api::{Worker, processes::*};
#[test]
fn samples_and_protects_host() -> anyhow::Result<()> {
    let mut worker = Worker::start(
        std::path::Path::new(env!("CARGO_BIN_EXE_dotdir-processes")),
        "panel",
    )?;
    let host = std::process::id();
    worker.send(&Request::Sample)?;
    let identity = worker
        .recv::<Response>()?
        .unwrap()
        .into_iter()
        .find(|p| p.id.pid == host)
        .unwrap()
        .id;
    // Use a stale start time as a second safeguard if the host check regresses.
    worker.send(&Request::Terminate {
        host,
        identity: Identity {
            started: identity.started + 1,
            ..identity
        },
        force: false,
    })?;
    assert_eq!(
        worker.recv::<Response>()?.err().as_deref(),
        Some("Cannot terminate DotDir")
    );
    Ok(())
}
