//! Bounded request/reply framing for local native providers.
use anyhow::{Result, ensure};
use std::io::{Read, Write};
pub mod processes;
const LIMIT: usize = 64 * 1024 * 1024;
pub fn send(mut out: impl Write, value: &impl serde::Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    ensure!(bytes.len() <= LIMIT, "Provider message too large");
    out.write_all(&(bytes.len() as u32).to_le_bytes())?;
    out.write_all(&bytes)?;
    out.flush()?;
    Ok(())
}
pub fn recv<T: serde::de::DeserializeOwned>(mut input: impl Read) -> Result<T> {
    let mut len = [0; 4];
    input.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    ensure!(n <= LIMIT, "Provider message too large");
    let mut bytes = vec![0; n];
    input.read_exact(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}
pub struct Worker(std::process::Child);
impl Worker {
    pub fn start(binary: &std::path::Path) -> Result<Self> {
        use std::process::{Command, Stdio};
        ensure!(binary.is_absolute(), "Expected verified provider path");
        let mut cmd = Command::new(binary);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        Ok(Self(
            cmd.arg("--dotdir-v1")
                .current_dir(binary.parent().unwrap())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?,
        ))
    }
    pub fn send(&mut self, v: &impl serde::Serialize) -> Result<()> {
        send(self.0.stdin.as_mut().unwrap(), v)
    }
    pub fn recv<T: serde::de::DeserializeOwned>(&mut self) -> Result<T> {
        recv(self.0.stdout.as_mut().unwrap())
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Worker {
    pub fn output(&mut self) -> std::process::ChildStdout {
        self.0.stdout.take().expect("single reader")
    }
}
