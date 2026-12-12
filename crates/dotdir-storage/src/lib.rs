//! Filesystem, archive, and document storage for DotDir.
//!
//! This crate is deliberately independent of GPUI and of the application
//! model. It owns local/remote/archive access, archive operations, documents,
//! remote archive caching, and remote transfers.
//!
//! Installed-extension policy stays in the app crate: archive format
//! discovery lives in `dotdir::archive_registry`, and the app injects the
//! installed formats, format generation, Node resolver, remote provider
//! binaries, and Git handler through [`filesystems::Filesystems`].

pub use dotdir_core::extension_logs;

pub mod archive;
pub mod archive_ops;
pub mod archive_passwords;
pub mod document;
pub mod filesystems;
pub mod local;
mod remote_cache;
pub mod remote_transfer;
