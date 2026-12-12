//! Document content, revisions, and lifetime — the editor-independent core.
//!
//! `file` owns on-disk text, content hashing and external-change detection;
//! `store` owns live-document lifetime. Both are free of GPUI/UI types so they
//! can be extracted behind a neutral editor service later.

mod file;
mod save;
mod store;

pub use file::*;
pub use save::*;
pub use store::*;
