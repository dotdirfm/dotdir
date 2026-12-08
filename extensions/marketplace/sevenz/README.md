# 7-Zip Archives

Press **Enter** on a `.7z` file to browse it like a folder. Preview with **F3**,
copy individual files out, or edit a member with **F4** and save it back.

## Create a password-protected archive

Select the files, run **F1 → Create Archive** and choose **7z**. Pick a compression
preset and enter a password. AES-256 protects both file contents and filenames.
Leave the password empty for an unencrypted archive.

Editing rebuilds the archive. Allow enough space for a second copy. DotDir refuses
changes that could lose data or alter protection, including archives with mixed
encryption. Extract the files and create a new archive in that case.

No separate 7-Zip installation is required.
