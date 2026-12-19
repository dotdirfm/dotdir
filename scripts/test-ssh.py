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

    dropped = set()
    published = []
    (root / "listing").mkdir()
    for index in range(1000):
        (root / "listing" / f"entry-{index:04d}").touch()
    (root / "preview").write_bytes(b"x" * 65536)
    (root / "lost-ack").write_bytes(b"old")
    jumps = 0

    class Interrupted(asyncssh.SFTPServer):
        async def scandir(self, path):
            if path == b"/listing" and "listing" not in dropped:
                dropped.add("listing")
                self.channel.get_connection().abort()
                return
            async for item in super().scandir(path):
                yield item

        def read(self, file_obj, offset, size):
            if Path(os.fsdecode(file_obj.name)).name == "preview" and "preview" not in dropped:
                dropped.add("preview")
                self.channel.get_connection().abort()
                return b""
            return super().read(file_obj, offset, size)

        def posix_rename(self, oldpath, newpath):
            super().posix_rename(oldpath, newpath)
            published.append(newpath)
            if newpath == b"/lost-ack":
                dropped.add("ack")
                self.channel.get_connection().abort()

        def write(self, file_obj, offset, data):
            if "upload" not in dropped and data.startswith(b"!" * 16):
                dropped.add("upload")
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
            return (dest_host, dest_port) == ('127.0.0.1', echo_port)

        def public_key_auth_supported(self):
            return True

        async def validate_public_key(self, username, key):
            if username == 'slow':
                (base / 'authenticating').touch()
                await asyncio.sleep(30)
                return False
            return username in ('sample', 'files') and key == identity.convert_to_public()

    async def shell(process):
        # Check the command. The fixture never executes client-provided text.
        if process.get_extra_info('username') == 'files':
            process.exit(1)
            return
        if process.command == """cd './remote folder' && exec "${SHELL:-/bin/sh}" -l""":
            process.stdout.write('shell-ok\n')
            process.exit(0)
        else:
            process.exit(1)

    async def echo(reader, writer):
        try:
            if await reader.readexactly(4) == b'ping':
                writer.write(b'pong')
                await writer.drain()
                await reader.read()
        finally:
            writer.close()

    async with await asyncio.start_server(echo, '127.0.0.1', 0) as service, await asyncssh.create_server(
        Fixture, '127.0.0.1', 0, server_host_keys=[host],
        sftp_factory=lambda channel: Interrupted(channel, chroot=os.fsencode(root)),
        process_factory=shell,
    ) as server:
        port = server.get_port()
        echo_port = service.sockets[0].getsockname()[1]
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
Host files-only
    User files
Host fixture via-jump files-only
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
        if await child.wait() or dropped != {"listing", "preview", "upload", "ack"} or not jumps or (root / 'fixture.txt').read_bytes() != b'saved remotely':
            raise SystemExit(f'SSH fixture failed: {dropped}')
        # Hold an independent SFTP channel through refusal, cancellation and retry.
        known = base / 'known_hosts'
        known.write_bytes(f'[127.0.0.1]:{port} '.encode() + host.export_public_key())
        async with asyncssh.connect('127.0.0.1', port, username='sample', client_keys=[identity],
                                    known_hosts=str(known), config=None, agent_path=None) as session:
            async with session.start_sftp_client() as sftp:
                await sftp.stat('fixture.txt')
                forward = await asyncio.create_subprocess_exec(
                    'cargo', 'test', '--locked', '-p', 'dotdir-remote-api', '--lib',
                    'forwarding_fixture', '--', '--ignored', '--nocapture',
                    env={**os.environ, 'DOTDIR_TEST_SSH_CONFIG': str(config), 'DOTDIR_TEST_ECHO': str(echo_port)})
                if await forward.wait():
                    raise SystemExit('SSH forwarding fixture failed')
                assert (await sftp.stat('fixture.txt')).size == len(b'saved remotely')
        assert published == [b"/fixture.txt", b"/lost-ack"], published
        assert (root / "lost-ack").read_bytes() == b"new"


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as folder:
        asyncio.run(main(Path(folder)))
