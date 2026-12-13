# Remote Connections

Put a server in one panel and a local directory in the other. Browse remote folders,
preview files and transfer them with the same panel controls you use locally.

## Connect

Open **F1 → Remote Connections**, create a profile and choose FTP or FTPS, WebDAV, SMB
or Amazon S3. Enter the endpoint and credentials, then open the saved connection.

Prefer encrypted connections. Saved secrets use the system credential store. Editing,
uploads and overwrite checks depend on the protocol. Keep a local copy when replacing
important remote files.

### Testing SMB

Run `scripts/test-remote-smb.sh` from the repository root with Docker and
OpenSSL available. It starts a disposable loopback Samba share with mandatory
SMB 3.1.1 encryption, runs the provider executable with a temporary account,
and removes the container. It checks login rejection, upload, native rename,
random access, a complete read and deletion. It does not use a saved profile.
