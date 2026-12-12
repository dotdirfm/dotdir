use serde::{Deserialize, Serialize};
use std::path::PathBuf;
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Identity {
    pub pid: u32,
    pub started: u64,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Info {
    pub id: Identity,
    pub name: String,
    pub cpu: Option<f32>,
    pub bytes: u64,
    pub virtual_bytes: u64,
    pub read_bytes: u64,
    pub written_bytes: u64,
    pub user: String,
    pub status: String,
    pub exe: Option<PathBuf>,
    pub parent: Option<u32>,
    pub uptime: u64,
}

#[derive(Serialize, Deserialize)]
pub enum Request {
    Sample,
    Terminate {
        identity: Identity,
        force: bool,
        host: u32,
    },
}
pub type Response = Result<Vec<Info>, String>;
impl Identity {
    pub fn can_stop(self) -> bool {
        self.pid > 1 && self.pid != std::process::id() && self.started != 0
    }
}
