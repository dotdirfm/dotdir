fn main() -> anyhow::Result<()> {
    dotdir_archive_api::worker::serve(&dotdir_tar::TAR)
}
