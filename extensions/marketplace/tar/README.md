# TAR Archives

Inspect a source distribution or retrieve one file from a backup. Press **Enter**
on a tarball, navigate to the file and press **F3** to preview or **F5** to copy it out.

## Make a tarball

Select files or directories, open **F1 → Create Archive** and choose **TAR**.
Use plain TAR, gzip, bzip2, xz or Zstandard. The suggested filename follows the
compression choice, including `.tar.gz` and `.tar.zst`.

Existing tarballs open read-only. To change one, copy its contents to a directory,
make your edits and create a new archive. No external tar executable is required.
