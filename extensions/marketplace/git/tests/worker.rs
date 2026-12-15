use dotdir_git::{Request, Response, Snapshot};
use dotdir_provider_api::Worker;
#[test]
fn scans_and_rechecks_in_one_worker() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    git2::Repository::init(&root)?;
    let mut worker = Worker::start(
        std::path::Path::new(env!("CARGO_BIN_EXE_dotdir-git")),
        "sourceControl",
    )?;
    for count in [0, 1] {
        worker.send(&Request::Snapshot(root.clone()))?;
        let snapshot: Snapshot = serde_json::from_value(worker.recv::<Response>()?.unwrap())?;
        assert_eq!(snapshot.count, count);
        std::fs::write(root.join("new.txt"), "hello")?;
    }
    worker.send(&serde_json::json!({"Extension":[root,false,{"action":"commit"}]}))?;
    assert!(worker.recv::<Response>()?.is_err());
    Ok(())
}

#[test]
fn localized_commit_validation_in_worker() -> anyhow::Result<()> {
    // This integration test process owns its locale. The worker reads it at launch.
    dotdir_i18n::initialize("ru-RU");
    let mut worker = Worker::start(
        std::path::Path::new(env!("CARGO_BIN_EXE_dotdir-git")),
        "sourceControl",
    )?;
    worker.send(&Request::Commit(".".into(), String::new()))?;
    assert_eq!(
        worker.recv::<Response>()?.unwrap_err(),
        "Введите сообщение коммита"
    );
    Ok(())
}
