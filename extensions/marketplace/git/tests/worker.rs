use dotdir_git::{Request, Response, Snapshot};
use dotdir_provider_api::Worker;
#[test]
fn scans_and_rechecks_in_one_worker() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    git2::Repository::init(&root)?;
    let mut worker = Worker::start(std::path::Path::new(env!("CARGO_BIN_EXE_dotdir-git")))?;
    for count in [0, 1] {
        worker.send(&Request::Snapshot(root.clone()))?;
        let snapshot: Snapshot = serde_json::from_value(worker.recv::<Response>()?.unwrap())?;
        assert_eq!(snapshot.count, count);
        std::fs::write(root.join("new.txt"), "hello")?;
    }
    worker.send(&Request::Extension(
        Some(root),
        false,
        serde_json::json!({"action":"commit"}),
    ))?;
    assert!(worker.recv::<Response>()?.is_err());
    Ok(())
}
