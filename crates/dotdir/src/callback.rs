use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};
pub struct Callback {
    pub extension: String,
    pub uri: String,
    pub route: Option<String>,
    created: Instant,
}
fn parse(raw: &str) -> Option<Callback> {
    if raw.len() > 65536 || raw.chars().any(char::is_control) {
        return None;
    }
    let u = url::Url::parse(raw).ok()?;
    let id = u.host_str()?.to_ascii_lowercase();
    if u.scheme() != "dotdir"
        || !u.username().is_empty()
        || u.password().is_some()
        || u.port().is_some()
        || !id.contains('.')
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
    {
        return None;
    }
    let (base, fragment) = raw.split_at(raw.find('#').unwrap_or(raw.len()));
    let mut uri = raw.to_owned();
    let mut route = None;
    if let Some(q) = base.find('?') {
        let mut fields = Vec::new();
        for part in base[q + 1..].split('&') {
            if let Some(key) = part.strip_prefix("_dotdirRoute=") {
                if route.is_some() || key.is_empty() {
                    return None;
                }
                route = Some(key.to_owned());
            } else {
                fields.push(part)
            }
        }
        uri = base[..q].to_owned();
        if !fields.is_empty() {
            uri.push('?');
            uri.push_str(&fields.join("&"))
        }
        uri.push_str(fragment);
    }
    Some(Callback {
        extension: id,
        uri,
        route,
        created: Instant::now(),
    })
}
static QUEUE: Mutex<VecDeque<Callback>> = Mutex::new(VecDeque::new());
pub fn enqueue(raw: &str) {
    if let Some(item) = parse(raw) {
        let mut q = QUEUE.lock().unwrap();
        if q.len() < 32 {
            q.push_back(item)
        }
    }
}
pub fn take(window: u64, active: bool) -> Option<Callback> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    if active {
        LAST.store(window, Ordering::Relaxed);
    }
    let mut q = QUEUE.lock().unwrap();
    q.retain(|c| c.created.elapsed() < Duration::from_secs(120));
    let i = q.iter().position(|c| match &c.route {
        Some(key) => key.split_once('.').and_then(|(id, _)| id.parse().ok()) == Some(window),
        None => LAST.load(Ordering::Relaxed) == window,
    })?;
    q.remove(i)
}
pub fn token() -> String {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("OS randomness");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
// Authenticate both ends before transmitting sensitive URLs to a possibly stale port.
fn configure(s: &TcpStream) -> io::Result<()> {
    let limit = Some(Duration::from_secs(2));
    s.set_read_timeout(limit)?;
    s.set_write_timeout(limit)
}
fn verify(s: &mut TcpStream, expected: &str) -> io::Result<()> {
    let mut buf = [0; 64];
    s.read_exact(&mut buf)?;
    if buf != expected.as_bytes() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}
fn forward(path: &Path, raw: &str) -> Option<()> {
    let data = std::fs::read_to_string(path).ok()?;
    let mut parts = data.lines();
    let port = parts.next()?.parse::<u16>().ok()?;
    let mut s = TcpStream::connect(("127.0.0.1", port)).ok()?;
    configure(&s).ok()?;
    s.write_all(parts.next()?.as_bytes()).ok()?;
    verify(&mut s, parts.next()?).ok()?;
    s.write_all(&(raw.len() as u32).to_be_bytes()).ok()?;
    s.write_all(raw.as_bytes()).ok()?;
    let mut ack = [0];
    s.read_exact(&mut ack).ok()
}
fn receive(mut s: TcpStream, client: &str, server: &str) -> io::Result<()> {
    configure(&s)?;
    verify(&mut s, client)?;
    s.write_all(server.as_bytes())?;
    let mut n = [0; 4];
    s.read_exact(&mut n)?;
    let n = u32::from_be_bytes(n) as usize;
    if n > 65536 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut bytes = vec![0; n];
    s.read_exact(&mut bytes)?;
    if let Ok(raw) = std::str::from_utf8(&bytes) {
        enqueue(raw)
    }
    s.write_all(&[1])
}
pub fn start(config: &Path, callback: Option<&str>) -> io::Result<bool> {
    let path = config.join("callback.endpoint");
    if let Some(raw) = callback {
        if parse(raw).is_none() || forward(&path, raw).is_some() {
            return Ok(true);
        }
        enqueue(raw)
    }
    std::fs::create_dir_all(config)?;
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let (client, server) = (token(), token());
    let mut file = tempfile::NamedTempFile::new_in(config)?;
    writeln!(
        file,
        "{}\n{client}\n{server}",
        listener.local_addr()?.port()
    )?;
    file.persist(path)?;
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = receive(stream, &client, &server);
        }
    });
    Ok(false)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escaped_callback() {
        let c = parse("dotdir://Test.Ext/a%2Fb?x=a%26b&_dotdirRoute=42.token&y=%23#frag").unwrap();
        assert_eq!(c.extension, "test.ext");
        assert_eq!(c.uri, "dotdir://Test.Ext/a%2Fb?x=a%26b&y=%23#frag");
        for bad in [
            "file://test.ext/a",
            "dotdir://a@b.ext",
            "dotdir://a.b:42",
            "dotdir://a.b/?_dotdirRoute=x&_dotdirRoute=y",
        ] {
            assert!(parse(bad).is_none())
        }
    }
    #[test]
    fn forward_to_originating_window() {
        let d = tempfile::tempdir().unwrap();
        start(d.path(), None).unwrap();
        assert!(
            start(
                d.path(),
                Some("dotdir://test.ext/path?_dotdirRoute=42.token")
            )
            .unwrap()
        );
        assert!(take(41, true).is_none());
        assert_eq!(take(42, false).unwrap().uri, "dotdir://test.ext/path");
    }
}
