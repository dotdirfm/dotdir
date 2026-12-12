use super::*;
pub const BLOCK: usize = 256 * 1024;
#[derive(Serialize, Deserialize)]
pub enum Request {
    Connect(Profile, String),
    List(String),
    Version(String),
    Mkdir(String),
    Remove(String, ObjectVersion),
    Transfer(String, String, ObjectVersion, Option<ObjectVersion>, bool),
    Open(String, Option<ObjectVersion>, bool),
    Read(usize),
    Seek(Offset),
    Save(u64, u64),
    Upload(String, u64, Option<ObjectVersion>),
    Chunk(Result<String, String>),
    Cancel,
}
#[derive(Serialize, Deserialize)]
pub enum Offset {
    Start(u64),
    Current(i64),
    End(i64),
}
impl From<std::io::SeekFrom> for Offset {
    fn from(s: std::io::SeekFrom) -> Self {
        use std::io::SeekFrom::*;
        match s {
            Start(n) => Self::Start(n),
            End(n) => Self::End(n),
            Current(n) => Self::Current(n),
        }
    }
}
impl From<Offset> for std::io::SeekFrom {
    fn from(s: Offset) -> Self {
        match s {
            Offset::Start(n) => Self::Start(n),
            Offset::End(n) => Self::End(n),
            Offset::Current(n) => Self::Current(n),
        }
    }
}
#[derive(Serialize, Deserialize)]
pub enum Reply {
    Connected(UploadPublication),
    Entries(Vec<Entry>),
    Version(Option<ObjectVersion>),
    Done,
    Transferred(bool),
    Opened(u64, bool),
    Bytes(String),
    Position(u64),
    Pull(u64, usize),
    Progress(u64),
    Error(String),
}
