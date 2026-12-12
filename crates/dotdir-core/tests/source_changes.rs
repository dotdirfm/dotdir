use dotdir_core::{
    copy::{CancelToken, ConflictResolution, CopyEvent, CopyOptions, copy_to},
    move_op::move_to,
};
use std::fs;

#[test]
fn copy_rejects_replacement_during_conflict_and_progress() {
    for timing in ["conflict", "before read", "during read"] {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("item");
        let out = temp.path().join("out");
        fs::create_dir(&out).unwrap();
        fs::write(&source, "selected").unwrap();
        fs::write(out.join("item"), "original").unwrap();
        let replace = || {
            fs::rename(&source, temp.path().join("saved")).unwrap();
            fs::write(&source, "switched").unwrap();
        };
        let result = copy_to(
            std::slice::from_ref(&source),
            std::slice::from_ref(&out),
            None,
            &CopyOptions::default(),
            &CancelToken::new(),
            &|event| {
                if let CopyEvent::Progress(p) = event {
                    if (timing == "before read" && p.bytes_copied == 0)
                        || (timing == "during read" && p.bytes_copied > 0)
                    {
                        replace();
                    }
                }
            },
            &|_, _| {
                if timing == "conflict" {
                    replace();
                }
                ConflictResolution::Overwrite
            },
        );
        assert!(
            result.unwrap_err().to_string().contains("Source changed"),
            "{timing}"
        );
        assert_eq!(fs::read(out.join("item")).unwrap(), b"original");
        assert_eq!(fs::read_dir(out).unwrap().count(), 1);
    }
}

#[test]
fn move_rejects_a_later_selection_replaced_after_first_move() {
    let temp = tempfile::tempdir().unwrap();
    let first = temp.path().join("first");
    let second = temp.path().join("second");
    let out = temp.path().join("out");
    fs::write(&first, "one").unwrap();
    fs::write(&second, "two").unwrap();
    let result = move_to(
        &[first.clone(), second.clone()],
        &out,
        None,
        &CopyOptions::default(),
        &CancelToken::new(),
        &|event| {
            if matches!(event,CopyEvent::Moved{source,..} if source==first) {
                fs::rename(&second, temp.path().join("saved")).unwrap();
                fs::write(&second, "new").unwrap();
            }
        },
        &|_, _| unreachable!(),
    );
    assert!(result.unwrap_err().to_string().contains("Source changed"));
    assert_eq!(fs::read(out.join("first")).unwrap(), b"one");
    assert_eq!(fs::read(second).unwrap(), b"new");
    assert!(!out.join("second").exists());
}
