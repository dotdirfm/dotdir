const WORKER: &str = env!("CARGO_BIN_EXE_dotdir-tar");
static FORMAT: &dyn dotdir_archive_api::ArchiveFormat = &dotdir_tar::TAR;
include!("../../archive_worker_tests.rs");
