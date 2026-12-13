//! One idle-sleep request across overlapping foreground file jobs in all windows.
//! The last worker to leave scope disconnects the channel, including on unwind.
use std::{
    sync::{Arc, Mutex, Weak, mpsc},
    time::Duration,
};

#[must_use]
pub(crate) struct FileOperation {
    _lease: Arc<mpsc::Sender<()>>,
}

pub(crate) fn file_operation() -> FileOperation {
    static ACTIVE: Mutex<Weak<mpsc::Sender<()>>> = Mutex::new(Weak::new());
    let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    let lease = active.upgrade().unwrap_or_else(|| {
        let (tx, rx) = mpsc::channel();
        let lease = Arc::new(tx);
        // Keep OS calls off the UI and I/O paths. Windows requires acquisition
        // and release on the same thread. A refused request must never fail I/O.
        if let Err(error) = std::thread::Builder::new()
            .name("file-operation-power".into())
            .spawn(move || {
                hold(rx, Duration::from_secs(2), || {
                    keepawake::Builder::default()
                        .idle(true)
                        .app_name("DotDir")
                        .reason("DotDir file operation")
                        .create()
                        .map_err(|error| eprintln!("Cannot prevent idle sleep: {error}"))
                        .ok()
                });
            })
        {
            eprintln!("Cannot start idle sleep monitor: {error}");
        }
        *active = Arc::downgrade(&lease);
        lease
    });
    FileOperation { _lease: lease }
}

fn hold<T>(finished: mpsc::Receiver<()>, delay: Duration, acquire: impl FnOnce() -> Option<T>) {
    if matches!(
        finished.recv_timeout(delay),
        Err(mpsc::RecvTimeoutError::Timeout)
    ) && let Some(_guard) = acquire()
    {
        let _ = finished.recv();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_jobs_skip_os_and_denial_does_not_wait_for_completion() {
        let (tx, rx) = mpsc::channel();
        drop(tx);
        hold::<()>(rx, Duration::ZERO, || panic!("already finished"));
        let (_tx, rx) = mpsc::channel();
        hold::<()>(rx, Duration::ZERO, || None);
    }

    #[test]
    fn overlapping_operations_share_a_lease_across_threads() {
        let first = file_operation();
        let second = std::thread::spawn(file_operation).join().unwrap();
        assert!(Arc::ptr_eq(&first._lease, &second._lease));
        drop(first);
        let third = file_operation();
        assert!(Arc::ptr_eq(&second._lease, &third._lease));
    }

    #[test]
    fn request_lives_until_last_worker_exits() {
        let (first, rx) = mpsc::channel();
        let second = first.clone();
        let (tx, acquired) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            hold(rx, Duration::ZERO, || {
                tx.send(()).unwrap();
                Some(tx)
            });
        });
        acquired.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(first);
        assert!(matches!(
            acquired.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        drop(second);
        thread.join().unwrap();
        assert!(matches!(
            acquired.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }
}
