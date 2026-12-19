"""Experimental, one trusted SFTP workspace and one clangd per stdio lifetime."""
import argparse
import asyncio
import json
import re
import sys
from urllib.parse import quote, unquote, urlsplit

MAX_BODY = 16 << 20
METHODS = {"initialize", "initialized", "shutdown", "exit", "$/cancelRequest",
           "textDocument/didOpen", "textDocument/didChange", "textDocument/didClose",
           "textDocument/completion", "textDocument/hover", "textDocument/definition",
           "textDocument/rename", "textDocument/formatting"}


async def read(reader):
    header = await reader.readuntil(b"\r\n\r\n")
    lengths = re.findall(rb"(?im)^content-length:[ \t]*(\d+)\r$", header)
    if len(header) > 8192 or len(lengths) != 1 or not 0 < int(lengths[0]) <= MAX_BODY:
        raise ValueError("Invalid LSP frame")
    message = json.loads(await reader.readexactly(int(lengths[0])))
    if not isinstance(message, dict) or message.get("jsonrpc") != "2.0":
        raise ValueError("Expected a JSON-RPC object")
    return message


def frame(message):
    data = json.dumps(message, ensure_ascii=False).encode()
    if len(data) > MAX_BODY:
        raise ValueError("Oversized LSP message")
    return f"Content-Length: {len(data)}\r\n\r\n".encode() + data


def parts(uri):
    u = urlsplit(uri)
    path = [unquote(x, errors="strict") for x in u.path.strip("/").split("/")]
    if (u.query or u.fragment or not u.path.startswith("/") or
            any(x in ("", ".", "..") or any(c in x for c in "/\\\0") for x in path)):
        raise ValueError("Invalid document URI")
    return u.scheme, u.netloc, path


class Workspace:
    """One explicit, unpersisted grant. The SSH alias is also the profile name."""
    def __init__(self, root, trusted):
        if not trusted or trusted != root:
            raise PermissionError("Explicit trust required for this exact workspace")
        scheme, self.alias, self.path = parts(root)
        if scheme != "sftp" or not re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_.-]*", self.alias):
            raise ValueError("Use an SSH alias and absolute project path")
        self.root = root
        self.versions = {}
        self.pending = {}
        self.cancelled = set()
        self.revision = 0

    def uri(self, uri, remote):
        scheme, host, path = parts(uri)
        expected = ("sftp", self.alias) if remote else ("file", "")
        if (scheme, host) != expected or path[:len(self.path)] != self.path:
            raise ValueError("Document outside granted workspace")
        prefix = "file://" if remote else "sftp://" + self.alias
        return prefix + "/" + "/".join(quote(x, safe="") for x in path)

    def translate(self, value, remote):
        if isinstance(value, list):
            return [self.translate(item, remote) for item in value]
        if not isinstance(value, dict):
            return value
        out = {}
        for key, item in value.items():
            if key in {"uri", "targetUri", "rootUri", "oldUri", "newUri"} and item is not None:
                out[key] = self.uri(item, remote)
            elif key == "changes" and isinstance(item, dict):
                out[key] = {self.uri(k, remote): self.translate(v, remote) for k, v in item.items()}
            else:
                out[key] = self.translate(item, remote)
        return out

    def request(self, message):
        method = message.get("method")
        if method not in METHODS:
            raise ValueError("Unsupported prototype method")
        out = self.translate(message, True)
        params = out.get("params") or {}
        if method == "initialize":
            # Local process IDs and client options must never reach the remote server.
            out["params"] = dict(processId=None, rootUri=self.uri(self.root, True),
                                 capabilities={"textDocument": {"publishDiagnostics": {"versionSupport": True}}})
        if method == "$/cancelRequest" and params["id"] in self.pending:
            self.cancelled.add(params["id"])
        if method in ("textDocument/didOpen", "textDocument/didChange", "textDocument/didClose"):
            doc = params["textDocument"]
            uri = doc["uri"]
            if method.endswith("didClose"):
                self.versions.pop(uri, None)
            else:
                if doc["version"] <= self.versions.get(uri, -1):
                    raise ValueError("Out-of-order revision")
                self.versions[uri] = doc["version"]
            self.revision += 1
        if "id" in message:
            if len(self.pending) >= 256 or message["id"] in self.pending:
                raise ValueError("Too many requests or reused ID")
            self.pending[message["id"]] = self.revision
        return out

    def response(self, message):
        if "method" in message:
            if message["method"] != "textDocument/publishDiagnostics":
                return None
            p = message["params"]
            if p["uri"] not in self.versions or p.get("version") != self.versions[p["uri"]]:
                return None
        else:
            key = message["id"]
            revision = self.pending.pop(key, None)
            if revision is None:
                return None
            cancelled = key in self.cancelled
            self.cancelled.discard(key)
            if cancelled or revision != self.revision:
                return dict(jsonrpc="2.0", id=key, error=dict(
                    code=-32800 if cancelled else -32801, message="Cancelled or stale request"))
        try:
            return self.translate(message, False)
        except ValueError:
            if "id" in message:
                return dict(jsonrpc="2.0", id=message["id"],
                            error=dict(code=-32603, message="Outside workspace"))
            return None


def command(workspace):
    return ["/usr/bin/ssh", "-T", "-a", "-x", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes",
            "-oControlPath=none", "-oForkAfterAuthentication=no", "-oClearAllForwardings=yes", "-oPermitLocalCommand=no",
            "-oRemoteCommand=none", "-oConnectTimeout=15", "-oServerAliveInterval=15",
            "-oServerAliveCountMax=2", "--", workspace.alias, "clangd --background-index=false"]


async def bridge(workspace, client, emit, spawn=asyncio.create_subprocess_exec):
    process = await spawn(*command(workspace), stdin=asyncio.subprocess.PIPE,
                          stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.DEVNULL)

    async def send(message):
        process.stdin.write(frame(message))
        await process.stdin.drain()

    async def requests():
        while True:
            try:
                message = await read(client)
            except asyncio.IncompleteReadError:
                return
            await send(workspace.request(message))
            if message["method"] == "exit":
                return

    async def responses():
        while True:
            message = await read(process.stdout)
            if "method" in message and "id" in message:
                await send(dict(jsonrpc="2.0", id=message["id"],
                                error=dict(code=-32601, message="Client requests disabled")))
                continue
            result = workspace.response(message)
            if result is not None:
                emit(frame(result))

    tasks = [asyncio.create_task(coro()) for coro in (requests, responses)]
    try:
        done, _ = await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
        for task in done:
            task.result()
    finally:
        for task in tasks:
            task.cancel()
        await asyncio.gather(*tasks, return_exceptions=True)
        workspace.pending.clear()
        workspace.cancelled.clear()
        workspace.versions.clear()
        process.stdin.close()
        try:
            await asyncio.wait_for(process.wait(), timeout=2)
        except asyncio.TimeoutError:
            process.kill()
            await process.wait()


async def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root")
    parser.add_argument("--trust", help="Repeat the exact SFTP root to authorize execution")
    args = parser.parse_args()
    workspace = Workspace(args.root, args.trust)
    reader = asyncio.StreamReader()
    await asyncio.get_running_loop().connect_read_pipe(lambda: asyncio.StreamReaderProtocol(reader), sys.stdin.buffer)

    def emit(data):
        sys.stdout.buffer.write(data)
        sys.stdout.buffer.flush()

    await bridge(workspace, reader, emit)


if __name__ == "__main__":
    try:
        asyncio.run(main())
    except (ValueError, OSError, asyncio.IncompleteReadError, asyncio.LimitOverrunError, KeyError):
        sys.exit("SSH language session rejected or disconnected")
