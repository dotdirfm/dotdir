use dotdir_core::copy::CancelToken;
use dotdir_remote_api::*;
use std::io::{Cursor, Read, Seek, SeekFrom};
#[test]
#[ignore = "requires writable DOTDIR_TEST_WEBDAV fixture"]
fn streams_and_checks_versions() -> anyhow::Result<()> {
    let profile: Profile = serde_json::from_value(
        serde_json::json!({"protocol":"webdav","name":"fixture","endpoint":std::env::var("DOTDIR_TEST_WEBDAV")?}),
    )?;
    let c = CancelToken::new();
    let conn = profile.connect_with_secret(
        std::path::Path::new(env!("CARGO_BIN_EXE_dotdir-remote")),
        "",
        &c,
    )?;
    let path = [format!("test-{}", uuid::Uuid::new_v4())];
    let data = vec![42; 600001];
    let mut progress = 0;
    conn.upload(
        &path,
        Upload {
            reader: &mut Cursor::new(&data),
            size: data.len() as u64,
            previous: None,
            progress: &mut |n| progress = n,
        },
        &c,
    )?;
    assert_eq!(progress, data.len() as u64);
    let version = conn.upload_version(&path, &c)?.unwrap();
    let mut f = conn.open_snapshot(&path, &version, &c)?;
    f.reader.seek(SeekFrom::End(-2))?;
    let mut bytes = vec![];
    f.reader.read_to_end(&mut bytes)?;
    assert_eq!(bytes, [42, 42]);
    let mut stale = version.clone();
    stale.size += 1;
    stale.etag = "stale".into();
    assert!(conn.remove(&path, &stale, &c).is_err());
    conn.remove(&path, &version, &c)?;
    c.cancel();
    assert!(f.reader.read(&mut [0]).is_err());
    Ok(())
}
