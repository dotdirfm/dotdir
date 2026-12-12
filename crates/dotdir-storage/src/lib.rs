//! Filesystem, archive, and document storage for DotDir.
//!
//! This crate is deliberately independent of GPUI and of the application
//! model. It owns local/remote/archive access, archive operations, documents,
//! remote archive caching, and remote transfers.

pub use dotdir_core::extension_logs;

pub mod archive;
pub mod archive_ops;
pub mod archive_passwords;
pub mod document;
pub mod filesystems;
mod remote_cache;
pub mod remote_transfer;
