use super::*;
use std::{
    io::{Cursor, SeekFrom},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

#[derive(Default)]
struct Reads {
    calls: AtomicUsize,
    bytes: AtomicUsize,
}

struct Source {
    inner: Cursor<Vec<u8>>,
    reads: Arc<Reads>,
}

impl Read for Source {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.reads.calls.fetch_add(1, Ordering::Relaxed);
        let count = self.inner.read(bytes)?;
        self.reads.bytes.fetch_add(count, Ordering::Relaxed);
        Ok(count)
    }
}

impl Seek for Source {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.inner.seek(position)
    }
}

#[test]
fn remote_blocks_are_fetched_once_and_reused_within_the_block() {
    let data = (0..900_000u32).map(|value| value as u8).collect::<Vec<_>>();
    let length = data.len() as u64;
    let reads = Arc::new(Reads::default());
    let mut reader = BufferedRemoteReader::new(
        Source {
            inner: Cursor::new(data),
            reads: reads.clone(),
        },
        length,
    );
    let mut bytes = [0; 16];
    for (offset, expected) in [(100, 100u8), (200, 200), (100, 100)] {
        reader.seek(SeekFrom::Start(offset)).unwrap();
        reader.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes[0], expected);
    }
    assert_eq!(reads.calls.load(Ordering::Relaxed), 1);
    assert_eq!(
        reads.bytes.load(Ordering::Relaxed),
        REMOTE_READ_BLOCK as usize
    );
    for (offset, expected) in [(300_000, 300_000u32 as u8), (350_000, 350_000u32 as u8)] {
        reader.seek(SeekFrom::Start(offset)).unwrap();
        reader.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes[0], expected);
    }
    assert_eq!(reads.calls.load(Ordering::Relaxed), 2);
}
