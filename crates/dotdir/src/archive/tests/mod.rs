//! Archive behavior tests kept out of `archive.rs` so the production module
//! stays focused on archive operations.

use super::*;

mod formats;
mod mixed;
mod remote_reads;
mod zip_archive;
