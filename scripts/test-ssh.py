"""Loopback SSH transport fixture. Requires OpenSSH, cargo and asyncssh 2.24.2."""
import asyncio
import os
from pathlib import Path
import tempfile

import asyncssh


async def main(base):
    root = base / 'files'
    root.mkdir()
    (root / 'fixture.txt').write_text('old', encoding='utf-8')
    host, identity, rotated = (asyncssh.generate_private_key('ssh-ed25519') for _ in range(3))
    identity.write_private_key(base / 'identity')
    (base / 'identity').chmod(0o600)

    dropped = False
    jumps = 0

    class Interrupted(asyncssh.SFTPServer):
        def write(self, file_obj, offset, data):
            nonlocal dropped
            if not dropped and data.startswith(b"!" * 16):
                dropped = True
                super().write(file_obj, offset, data[:16])
                self.channel.get_connection().abort()
                return 16
            return super().write(file_obj, offset, data)

    class Fixture(asyncssh.SSHServer):
        def connection_requested(self, dest_host, dest_port, orig_host, orig_port):
            nonlocal jumps
            if (dest_host, dest_port) == ("127.0.0.1", port):
                jumps += 1
                return True
            return False

        def public_key_auth_supported(self):
            return True

        def validate_public_key(self, username, key):
            return username == 'sample' and key == identity.convert_to_public()

    async def shell(process):
        # Check the command. The fixture never executes client-provided text.
        if process.command == """cd './remote folder' && exec "${SHELL:-/bin/sh}" -l""":
            process.stdout.write('shell-ok\n')
            process.exit(0)
        else:
            process.exit(1)

    async with await asyncssh.create_server(
        Fixture, '127.0.0.1', 0, server_host_keys=[host],
        sftp_factory=lambda channel: Interrupted(channel, chroot=os.fsencode(root)),
        process_factory=shell,
    ) as server:
        port = server.get_port()
        for name, key in [('known_hosts', host), ('rotated', rotated)]:
            (base / name).write_bytes(f'[127.0.0.1]:{port} '.encode() + key.export_public_key())
        # First contact must present the actual fingerprint to the helper.
        (base / 'known_hosts').unlink()
        helper = base / 'askpass'
        helper.write_text(f"""#!/bin/sh
case "$1" in
  *{host.get_fingerprint()}*) echo yes ;;
  *) exit 1 ;;
esac
""", encoding='utf-8')
        helper.chmod(0o700)
        config = base / 'config'
        config.write_text(f"""Host via-jump
    ProxyJump fixture
Host fixture via-jump
    HostName 127.0.0.1
    Port {port}
    User sample
    IdentitiesOnly yes
    IdentityAgent none
    IdentityFile "{base}/identity"
    GlobalKnownHostsFile none
    UserKnownHostsFile "{base}/known_hosts"
""", encoding='utf-8')
        child = await asyncio.create_subprocess_exec(
            'cargo', 'test', '--locked', '-p', 'dotdir-remote', '--lib',
            '--no-default-features', '--features', 'sftp',
            'authenticated_ssh_fixture', '--', '--ignored', '--nocapture',
            env={**os.environ, 'DOTDIR_TEST_SSH_CONFIG': str(config)},
        )
        if await child.wait() or not dropped or not jumps or (root / 'fixture.txt').read_bytes() != b'saved remotely':
            raise SystemExit('SSH fixture failed')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as folder:
        asyncio.run(main(Path(folder)))
