"""Real clangd with and without disposable loopback OpenSSH transport."""
import asyncio
from pathlib import Path
import statistics
import tempfile
import time

import asyncssh

from ssh_bridge import Workspace, bridge, frame, read


async def exercise(folder, config):
    root = "sftp://fixture" + folder.as_posix()
    header = root + "/math.hpp"
    source = root + "/main.cpp"
    h = "inline int twice(int x) { return 2*x; }\n"
    text = '#include "math.hpp"\nint main() { return twice(3); }\n'
    (folder / "math.hpp").write_text(h)
    (folder / "main.cpp").write_text(text)
    client, output = asyncio.StreamReader(), asyncio.StreamReader()
    workspace = Workspace(root, root)

    async def launch(ssh, *args, **kw):
        argv = [ssh, "-F", str(config), *args] if config else ["clangd", "--background-index=false"]
        return await asyncio.create_subprocess_exec(*argv, cwd=folder, **kw)

    start = time.monotonic()
    session = asyncio.create_task(bridge(workspace, client, output.feed_data, launch))
    seq = 0
    diagnostics = {}

    def send(method, params, **extra):
        client.feed_data(frame(dict(jsonrpc="2.0", method=method, params=params, **extra)))

    async def receive():
        task = asyncio.create_task(read(output))
        done, _ = await asyncio.wait([task, session], timeout=12, return_when=asyncio.FIRST_COMPLETED)
        if session in done:
            session.result()
            raise RuntimeError("early exit")
        if task not in done:
            task.cancel()
            raise TimeoutError(f"reply {seq}, diagnostics {list(diagnostics)}")
        msg = task.result()
        if msg.get("method") == "textDocument/publishDiagnostics":
            params = msg["params"]
            diagnostics[params["uri"]] = params
        return msg

    async def request(method, params):
        nonlocal seq
        seq += 1
        send(method, params, id=seq)
        while True:
            msg = await receive()
            if msg.get("id") == seq:
                assert "error" not in msg, msg
                return msg["result"]

    try:
        assert "capabilities" in await request("initialize", {"rootUri": root})
        init = time.monotonic() - start
        send("initialized", {})
        for uri, body in [(header, h), (source, text)]:
            send("textDocument/didOpen", dict(textDocument=dict(
                uri=uri, languageId="cpp", version=1, text=body)))
        params = dict(textDocument=dict(uri=source), position=dict(line=1, character=22))
        times = []
        for _ in range(11):
            t = time.monotonic()
            hover = await request("textDocument/hover", params)
            times.append((time.monotonic()-t)*1000)
            assert "twice" in str(hover), hover
        definitions = await request("textDocument/definition", params)
        assert definitions[0]["uri"] == header, definitions
        completion = await request("textDocument/completion", dict(
            textDocument=dict(uri=source), position=dict(line=1, character=23)))
        assert "twice" in str(completion), completion
        edits = await request("textDocument/rename", dict(params, newName="doubleValue"))
        assert set(edits["changes"]) == {source, header}, edits
        assert all(v[0]["newText"] == "doubleValue" for v in edits["changes"].values())
        send("textDocument/didChange", dict(textDocument=dict(uri=source, version=2),
             contentChanges=[dict(text=text.replace("twice", "missing_symbol"))]))
        while diagnostics.get(source, {}).get("version") != 2:
            await receive()
        assert "missing_symbol" in str(diagnostics[source]), diagnostics[source]
        await request("shutdown", None)
        send("exit", None)
        await asyncio.wait_for(session, 6)
        print("ssh" if config else "local", f"initialize_ms={1000*init:.2f}",
              f"hover_p50_ms={statistics.median(times[1:]):.3f}", f"hover_max_ms={max(times[1:]):.3f}")
    finally:
        client.feed_eof()
        await asyncio.gather(session, return_exceptions=True)


async def checks():
    root = "sftp://fixture/project"
    for grant in [None, "sftp://fixture/other"]:
        try:
            Workspace(root, grant)
        except PermissionError:
            continue
        raise AssertionError("untrusted launch allowed")
    ws = Workspace(root, root)
    for uri in [root+"/%2E%2E/file", root+"/x%2fy", "sftp://other/project/file", root+"2/file"]:
        try:
            ws.uri(uri, True)
        except ValueError:
            continue
        raise AssertionError(uri)
    uri = root + "/%E6%96%87%20a.cpp"
    assert ws.uri(ws.uri(uri, True), False) == uri
    req = dict(id=1, method="textDocument/hover", params={"textDocument": {"uri": uri}})
    ws.request(req)
    ws.request(dict(method="$/cancelRequest", params=dict(id=1)))
    assert ws.response(dict(id=1, result=[]))["error"]["code"] == -32800
    ws.request(req)
    ws.request(dict(method="textDocument/didChange", params=dict(textDocument=dict(uri=uri, version=2))))
    assert ws.response(dict(id=1, result=[]))["error"]["code"] == -32801
    assert ws.response(dict(method="textDocument/publishDiagnostics",
                            params=dict(uri=ws.uri(uri, True), version=1))) is None
    assert Workspace(root, root).response(dict(id=1, result=[])) is None
    bad = asyncio.StreamReader()
    bad.feed_data(b"Content-Length: 20000000\r\n\r\n")
    try:
        await read(bad)
    except ValueError:
        return
    raise AssertionError("unchecked frame size")


async def interrupted(folder, config):
    # The server exits with a request in flight. No response may be carried
    # into the next session, which reuses JSON-RPC id 1.
    root = "sftp://fixture" + folder.as_posix()
    ws = Workspace(root, root)
    client = asyncio.StreamReader()
    client.feed_data(frame(dict(jsonrpc="2.0", method="initialize", params={}, id=1)))
    received = []

    async def launch(ssh, *args, **kw):
        return await asyncio.create_subprocess_exec(ssh, "-F", str(config), *args, **kw)

    try:
        await asyncio.wait_for(bridge(ws, client, received.append, launch), 6)
    except asyncio.IncompleteReadError:
        pass
    else:
        raise AssertionError("unexpected exit was ignored")
    assert not ws.pending and not received
    assert ws.response(dict(id=1, result="late")) is None


async def main(base):
    await checks()
    folder = base / "project"
    folder.mkdir()
    identity, host = [asyncssh.generate_private_key("ssh-ed25519") for _ in range(2)]
    identity.write_private_key(base / "key")
    (base / "key").chmod(0o600)

    class Server(asyncssh.SSHServer):
        def public_key_auth_supported(self):
            return True

        def validate_public_key(self, username, key):
            return username == "fixture" and key == identity.convert_to_public()

    interrupt = True

    async def run(channel):
        nonlocal interrupt
        if interrupt:
            interrupt = False
            await channel.stdin.read(1)
            channel.stderr.write(b"server unavailable")
            channel.exit(1)
            return
        if channel.command != "clangd --background-index=false":
            channel.exit(1)
            return
        proc = await asyncio.create_subprocess_exec(
            "clangd", "--background-index=false", cwd=folder,
            stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.DEVNULL)
        async def relay(src, dst):
            while data := await src.read(65536):
                dst.write(data)
                await dst.drain()
            dst.write_eof()

        incoming = asyncio.create_task(relay(channel.stdin, proc.stdin))
        try:
            await relay(proc.stdout, channel.stdout)
            channel.exit(await proc.wait())
        finally:
            incoming.cancel()
            await asyncio.gather(incoming, return_exceptions=True)
            if proc.returncode is None:
                proc.kill()
                await proc.wait()

    async with await asyncssh.create_server(Server, "127.0.0.1", 0, server_host_keys=[host],
                                            process_factory=run, encoding=None) as server:
        port = server.get_port()
        (base / "known").write_bytes(f"[127.0.0.1]:{port} ".encode() + host.export_public_key())
        config = base / "config"
        config.write_text(f"""Host fixture
    HostName 127.0.0.1
    User fixture
    Port {port}
    IdentityFile "{base}/key"
    IdentitiesOnly yes
    IdentityAgent none
    GlobalKnownHostsFile none
    UserKnownHostsFile "{base}/known"
""")
        await exercise(folder, None)
        await interrupted(folder, config)
        await exercise(folder, config)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        asyncio.run(main(Path(temp).resolve()))
