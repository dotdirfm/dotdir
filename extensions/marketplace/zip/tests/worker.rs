const WORKER: &str = env!("CARGO_BIN_EXE_dotdir-zip");
static FORMAT: &dyn dotdir_archive_api::ArchiveFormat = &dotdir_zip::ZIP;
include!("../../archive_worker_tests.rs");
