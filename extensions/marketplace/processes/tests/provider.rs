use anyhow::{Result, bail};
use dotdir_provider_api::{
    Worker,
    panel::{Reply, Request, Response, VirtualPanel},
};
fn worker() -> Result<Worker> {
    Worker::start(
        std::path::Path::new(env!("CARGO_BIN_EXE_dotdir-processes")),
        "panel",
    )
}
fn snapshot(worker: &mut Worker, host: u32) -> Result<VirtualPanel> {
    worker.send(&Request::Refresh { host })?;
    let Reply::Snapshot(panel) = worker.recv::<Response>()?.map_err(anyhow::Error::msg)? else {
        bail!("Expected a panel")
    };
    panel.validate()?;
    Ok(panel)
}
fn action(worker: &mut Worker, id: &str, key: &str) -> Result<Response> {
    worker.send(&Request::Action {
        id: id.into(),
        focused: Some(key.into()),
        selected: vec![key.into()],
    })?;
    worker.recv()
}

#[test]
fn live_panel_preserves_cpu_history_protects_host_and_returns_previews() -> Result<()> {
    let mut worker = worker()?;
    let host = std::process::id();
    let first = snapshot(&mut worker, host)?;
    assert_eq!(first.refresh_interval_ms, Some(1000));
    assert!(first.single_selection);
    assert_eq!(first.columns.iter().filter(|c| !c.hidden).count(), 6);
    let row = first.rows.iter().find(|r| r.cells[1] == host).unwrap();
    assert_eq!(row.cells[2]["text"], "—");
    assert!(
        !row.presentation
            .actions
            .iter()
            .any(|a| matches!(a.command.as_deref(), Some("trash" | "delete-permanently")))
    );
    let next = snapshot(&mut worker, host)?;
    let updated = next.rows.iter().find(|r| r.id == row.id).unwrap();
    assert!(updated.cells[2]["text"].as_str().unwrap().ends_with('%'));
    let Reply::Preview { text, .. } = action(&mut worker, "details", &row.id)?.unwrap() else {
        panic!()
    };
    assert!(
        text.lines()
            .any(|line| line.split_whitespace().eq(["PID", &host.to_string()]))
    );
    if row.presentation.actions.iter().any(|a| a.id == "reveal") {
        let Reply::Reveal(exe) = action(&mut worker, "reveal", &row.id)?.unwrap() else {
            panic!()
        };
        assert_eq!(
            exe.canonicalize()?,
            std::env::current_exe()?.canonicalize()?
        );
    }
    assert!(action(&mut worker, "terminate", "missing")?.is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn protects_designated_host_and_stops_only_the_selected_fixture() -> Result<()> {
    let mut child = std::process::Command::new("sleep").arg("15").spawn()?;
    let pid = child.id();
    let mut protected = worker()?;
    let panel = snapshot(&mut protected, pid)?;
    let row = panel.rows.iter().find(|r| r.cells[1] == pid).unwrap();
    assert!(action(&mut protected, "terminate", &row.id)?.is_err());
    assert!(child.try_wait()?.is_none());
    let mut normal = worker()?;
    let panel = snapshot(&mut normal, std::process::id())?;
    let row = panel.rows.iter().find(|r| r.id == row.id).unwrap();
    assert!(row.presentation.actions.iter().any(|a| {
        a.command.as_deref() == Some("trash")
            && a.confirmation
                .as_ref()
                .is_some_and(|s| s.contains(&pid.to_string()))
    }));
    assert!(matches!(
        action(&mut normal, "terminate", &row.id)?,
        Ok(Reply::Refresh)
    ));
    assert!(!child.wait()?.success());
    assert!(action(&mut normal, "terminate", &row.id)?.is_err());
    Ok(())
}
