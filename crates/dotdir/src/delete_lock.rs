use crate::operations::OperationEvent;
use anyhow::{Context, Result, ensure};
use dotdir_core::copy::CancelToken;
use std::{
    fs::OpenOptions,
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    sync::mpsc,
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{FILETIME, HANDLE, WAIT_OBJECT_0},
        Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        },
        System::{
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                GetProcessTimes, IsProcessCritical, OpenProcess, PROCESS_ACCESS_RIGHTS,
                PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
                PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
                WaitForSingleObject,
            },
        },
    },
    core::{BOOL, PWSTR},
};

pub enum Resolution {
    Retry,
    ForceQuit(usize),
}

#[derive(Clone)]
pub struct Locker {
    pub pid: u32,
    pub image: Option<String>,
    pub can_quit: bool,
    started: Option<u64>,
}

pub fn is_sharing_violation(error: &anyhow::Error) -> bool {
    if let Some(error) = error.downcast_ref::<std::io::Error>() {
        return matches!(error.raw_os_error(), Some(32 | 33));
    }
    matches!(error.downcast_ref::<trash::Error>(),
        Some(trash::Error::Os { code, .. })
            if matches!(*code as u32, 0x8007_0020 | 0x8007_0021 | 0x8027_0027))
}

fn target_identity(path: &Path) -> std::io::Result<same_file::Handle> {
    same_file::Handle::from_file(
        OpenOptions::new()
            .access_mode(0)
            .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
            .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
            .open(path)?,
    )
}

fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> windows::core::Result<OwnedHandle> {
    // OpenProcess returns an owned handle on success.
    unsafe { OpenProcess(access, false, pid).map(|handle| OwnedHandle::from_raw_handle(handle.0)) }
}

fn started(handle: HANDLE) -> windows::core::Result<u64> {
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user)? };
    Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

fn may_quit(pid: u32, handle: HANDLE) -> bool {
    let (mut current, mut target) = (0, 0);
    let mut critical = BOOL(1);
    pid != std::process::id()
        && !filelocksmith::is_process_elevated()
        && unsafe {
            ProcessIdToSessionId(std::process::id(), &mut current).is_ok()
                && ProcessIdToSessionId(pid, &mut target).is_ok()
                && current != 0
                && current == target
                && IsProcessCritical(handle, &mut critical).is_ok()
                && !critical.as_bool()
        }
}

fn lockers(path: &Path, can_identify: bool) -> Vec<Locker> {
    let mut lockers = filelocksmith::find_processes_locking_path(path)
        .into_iter()
        .filter_map(|pid| u32::try_from(pid).ok())
        // Our identity handle also appears in the scan.
        .filter(|&pid| pid != std::process::id())
        .map(|pid| {
            let mut locker = Locker {
                pid,
                image: None,
                can_quit: false,
                started: None,
            };
            if let Ok(process) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) {
                let handle = HANDLE(process.as_raw_handle());
                let mut image = vec![0u16; 32768];
                let mut len = image.len() as u32;
                if unsafe {
                    QueryFullProcessImageNameW(
                        handle,
                        PROCESS_NAME_WIN32,
                        PWSTR(image.as_mut_ptr()),
                        &mut len,
                    )
                }
                .is_ok()
                {
                    locker.image = Some(String::from_utf16_lossy(&image[..len as usize]));
                }
                locker.started = started(handle).ok();
                locker.can_quit = can_identify
                    && locker.image.is_some()
                    && locker.started.is_some()
                    && may_quit(pid, handle)
                    && open(pid, PROCESS_TERMINATE).is_ok();
            }
            locker
        })
        .collect::<Vec<_>>();
    lockers.sort_unstable_by_key(|locker| locker.pid);
    lockers
}

fn force_quit(
    path: &Path,
    identity: &same_file::Handle,
    locker: &Locker,
    cancel: &CancelToken,
) -> Result<()> {
    ensure!(
        locker.can_quit,
        "Force quit is unavailable for this process."
    );
    let process = open(
        locker.pid,
        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
    )
    .context("Could not open the process for force quit")?;
    let handle = HANDLE(process.as_raw_handle());
    ensure!(
        Some(started(handle)?) == locker.started && may_quit(locker.pid, handle),
        "The selected process changed. Check the process list again."
    );
    ensure!(
        filelocksmith::find_processes_locking_path(path).contains(&(locker.pid as usize)),
        "The selected process no longer appears to be using this item. Try Retry."
    );
    ensure!(
        *identity == target_identity(path)?,
        "The original item changed. Select it again before deleting."
    );
    ensure!(!cancel.is_cancelled(), "Operation cancelled.");
    // Use the same handle we checked so PID reuse cannot redirect termination.
    unsafe { TerminateProcess(handle, 1) }.context("Windows refused to force quit the process")?;
    ensure!(
        unsafe { WaitForSingleObject(handle, 5000) } == WAIT_OBJECT_0,
        "The process has not exited yet. Try Retry once it closes."
    );
    Ok(())
}

pub fn delete_with_recovery(
    path: &Path,
    cancel: &CancelToken,
    events: &mpsc::Sender<OperationEvent>,
    delete: impl Fn() -> Result<()>,
) -> Result<bool> {
    let identity = target_identity(path).ok();
    while !cancel.is_cancelled() {
        if let Some(identity) = &identity {
            ensure!(
                *identity == target_identity(path)?,
                "The original item changed. Select it again before deleting."
            );
        }
        match delete() {
            Ok(()) => return Ok(true),
            Err(error) if is_sharing_violation(&error) => {
                if !recover(path, identity.as_ref(), &error, cancel, events)? {
                    return Ok(false);
                }
            }
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

fn recover(
    path: &Path,
    identity: Option<&same_file::Handle>,
    error: &anyhow::Error,
    cancel: &CancelToken,
    events: &mpsc::Sender<OperationEvent>,
) -> Result<bool> {
    use std::os::windows::fs::MetadataExt;
    let can_quit = identity.is_some()
        && path
            .symlink_metadata()
            .is_ok_and(|meta| meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0);
    let mut message = format!("{error:#}");
    while !cancel.is_cancelled() {
        let current = lockers(path, can_quit);
        let (reply, wait) = mpsc::channel();
        if events
            .send(OperationEvent::DeleteLocked {
                path: path.into(),
                message: message.clone(),
                lockers: current.clone(),
                reply,
            })
            .is_err()
        {
            break;
        }
        let choice = loop {
            if cancel.is_cancelled() {
                return Ok(false);
            }
            match wait.recv_timeout(Duration::from_millis(50)) {
                Ok(choice) => break choice,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(false),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
        let observed =
            target_identity(path).context("Could not verify the item before retrying")?;
        ensure!(
            identity == Some(&observed),
            "The original item could not be verified. Select it again before deleting."
        );
        match choice {
            Resolution::Retry => return Ok(true),
            Resolution::ForceQuit(index) => {
                let locker = current
                    .get(index)
                    .context("The selected process is unavailable")?;
                match force_quit(path, &observed, locker, cancel) {
                    Ok(()) => return Ok(true),
                    Err(error) => message = format!("{error:#}"),
                }
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::{OperationEvent, Resolution, delete_with_recovery, is_sharing_violation};
    use dotdir_core::copy::CancelToken;
    use std::{
        fs::{self, OpenOptions},
        os::windows::fs::OpenOptionsExt,
        sync::mpsc,
        time::Duration,
    };

    #[test]
    fn distinguishes_sharing_violations_from_access_denied() {
        for code in [32, 33] {
            assert!(is_sharing_violation(
                &std::io::Error::from_raw_os_error(code).into()
            ));
        }
        assert!(!is_sharing_violation(
            &std::io::Error::from_raw_os_error(5).into()
        ));
        for code in [0x8007_0020u32, 0x8007_0021, 0x8027_0027] {
            assert!(is_sharing_violation(
                &trash::Error::Os {
                    code: code as i32,
                    description: String::new()
                }
                .into()
            ));
        }
    }

    #[test]
    fn retries_the_same_locked_file_after_the_handle_closes() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("locked.txt");
        fs::write(&path, "fixture").unwrap();
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        let (events, receiver) = mpsc::channel();
        let input = path.clone();
        let worker = std::thread::spawn(move || {
            delete_with_recovery(&input, &CancelToken::new(), &events, || {
                fs::remove_file(&input)?;
                Ok(())
            })
        });
        let OperationEvent::DeleteLocked {
            path: blocked,
            reply,
            ..
        } = receiver.recv_timeout(Duration::from_secs(30)).unwrap()
        else {
            panic!("expected lock recovery event");
        };
        assert_eq!(blocked, path);
        drop(lock);
        reply.send(Resolution::Retry).unwrap();
        assert!(worker.join().unwrap().unwrap());
        assert!(!path.exists());
    }
}
