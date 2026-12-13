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

#[cfg(feature = "smb")]
#[test]
#[ignore = "requires a disposable loopback Samba share with mandatory encryption"]
fn smb_upload_seek_and_rename() -> anyhow::Result<()> {
    // Limit this write test to our disposable server. Use a throwaway account.
    let port: u16 = std::env::var("DOTDIR_TEST_SMB_PORT")?.parse()?;
    let secret = std::env::var("DOTDIR_TEST_SMB_SECRET")?;
    anyhow::ensure!(!secret.is_empty());
    let profile: Profile = serde_json::from_value(serde_json::json!({
        "protocol":"smb","name":"test","endpoint":format!("smb://127.0.0.1:{port}"),
        "user":"dotdir","share":"fixture"
    }))?;
    let cancel = CancelToken::new();
    let connect = |password: &str| {
        profile.connect_with_secret(
            std::path::Path::new(env!("CARGO_BIN_EXE_dotdir-remote")),
            password,
            &cancel,
        )
    };
    assert!(connect("invalid-test-password").is_err());
    let conn = connect(&secret)?;
    let source = [format!("test-{}", uuid::Uuid::new_v4())];
    let target = [format!("moved-{}", uuid::Uuid::new_v4())];
    let data: Vec<_> = (0..600001).map(|i| (i % 251) as u8).collect();
    conn.upload(
        &source,
        Upload {
            reader: &mut Cursor::new(&data),
            size: data.len() as u64,
            previous: None,
            progress: &mut |_| {},
        },
        &cancel,
    )?;
    let version = conn
        .upload_version(&source, &cancel)?
        .expect("published file");
    assert!(conn.transfer(
        &source,
        &target,
        NativeTransfer {
            source: &version,
            previous: None,
            moving: true
        },
        &cancel
    )?);
    assert!(conn.upload_version(&source, &cancel)?.is_none());
    let version = conn
        .upload_version(&target, &cancel)?
        .expect("renamed file");
    {
        let mut file = conn.open_snapshot(&target, &version, &cancel)?;
        file.reader.seek(SeekFrom::End(-23))?;
        let mut suffix = [0; 23];
        file.reader.read_exact(&mut suffix)?;
        assert_eq!(suffix, data[data.len() - 23..]);
        file.reader.rewind()?;
        let mut bytes = Vec::new();
        file.reader.read_to_end(&mut bytes)?;
        assert_eq!(bytes, data);
    }
    conn.remove(&target, &version, &cancel)?;
    Ok(())
}
