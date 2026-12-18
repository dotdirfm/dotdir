# Remote Connections

Put a server in one panel and a local directory in the other. Browse remote folders,
preview files and transfer them with the same panel controls you use locally.

## Connect

Open **F1 → Remote Connections**, create a profile and choose SSH / SFTP, FTP or FTPS, WebDAV, SMB
or Amazon S3. Enter the endpoint and credentials, then open the saved connection.

Prefer encrypted connections. Saved secrets use the system credential store. Editing,
uploads and overwrite checks depend on the protocol. Keep a local copy when replacing
important remote files.

### SSH / SFTP

Use **F1 → SSH: New Connection**. Choose a literal Host alias from ~/.ssh/config
or enter a hostname, optional user and port. Leave the folder empty to start in
the account's home. The system OpenSSH client resolves config, keys and jump
hosts. The server needs an SFTP subsystem. No DotDir installation is required.

Verify the host fingerprint through a trusted channel before accepting it.
Use your SSH agent or configure a trusted graphical SSH_ASKPASS helper in
the environment which launches DotDir. Without a helper, verify the host in
a terminal and load the key into your agent first. A changed host key blocks
connection. SSH passwords and key passphrases do not belong in the profile.
Metadata operations reuse a connection. Independent file readers can start
additional sessions. OpenSSH connection sharing can be configured per host.

**SSH: Open Terminal** requests a separate interactive login at the panel
directory. This requires shell access and a POSIX login shell. SFTP-only
accounts can still browse and transfer files. Agent forwarding is disabled.

Symlinks are listed but traversal is refused. Deletes are permanent. Replacing
an existing file requires the OpenSSH POSIX rename extension. Uploads use
a temporary sibling and check the destination digest before renaming. A writer
can still race that last check. Replacement preserves ordinary mode bits,
but ownership, ACLs and hard links may change. A disconnect can leave a
temporary file or an uncertain rename result. Keep the draft, reopen the
connection and compare remote contents before retrying.

Run `cargo test --locked -p dotdir-remote --lib openssh_subsystem_roundtrip`
with OpenSSH sftp-server installed. Run `python3 scripts/test-ssh.py` with
asyncssh 2.24.2 for an isolated loopback host and test identity.

### Testing SMB

Run `scripts/test-remote-smb.sh` from the repository root with Docker and
OpenSSL available. It starts a disposable loopback Samba share with mandatory
SMB 3.1.1 encryption, runs the provider executable with a temporary account,
and removes the container. It checks login rejection, upload, native rename,
random access, a complete read and deletion. It does not use a saved profile.
