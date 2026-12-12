const WORKER: &str = env!("CARGO_BIN_EXE_dotdir-sevenz");
static FORMAT: &dyn dotdir_archive_api::ArchiveFormat = &dotdir_sevenz::SEVEN_ZIP;
include!("../../archive_worker_tests.rs");
