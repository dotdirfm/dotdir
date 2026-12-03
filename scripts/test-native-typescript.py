"""Exercise DotDir's bundled server over stdio without a Node installation."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile


def send(**message):
    data = json.dumps(dict(jsonrpc="2.0", **message)).encode()
    server.stdin.write(f"Content-Length: {len(data)}\r\n\r\n".encode() + data)
    server.stdin.flush()


def request(method, params):
    send(id=1, method=method, **({} if params is None else dict(params=params)))
    while True:
        headers = {}
        while (line := server.stdout.readline()) != b"\r\n":
            key, value = line.split(b":", 1)
            headers[key.lower()] = value
        msg = json.loads(server.stdout.read(int(headers[b"content-length"])))
        if "method" not in msg:
            assert msg.get("id") == 1 and "result" in msg, msg
            return msg["result"]
        if "id" in msg:
            result = (
                [None for _ in msg["params"]["items"]]
                if msg["method"] == "workspace/configuration"
                else None
            )
            send(id=msg["id"], result=result)


def check(root):
    uri = (root / "main.ts").as_uri()
    lib = root / "lib.ts"
    lib.write_text("export const answer = 42;")
    (root / "tsconfig.json").write_text("{}")
    (root / "main.ts").write_text("")
    request(
        "initialize",
        dict(
            processId=None,
            rootUri=root.as_uri(),
            workspaceFolders=[dict(uri=root.as_uri(), name="test")],
            capabilities=dict(textDocument=dict(diagnostic={})),
        ),
    )
    send(method="initialized", params={})
    doc = dict(uri=uri)
    text = 'import { answer } from "./lib";\nconst value: string = answer;\n[1].map(String);'
    send(
        method="textDocument/didOpen",
        params=dict(
            textDocument=dict(**doc, languageId="typescript", version=1, text=text)
        ),
    )
    params = dict(textDocument=doc, position=dict(line=1, character=24))
    assert request("textDocument/hover", params)["contents"]
    assert lib.as_uri() in str(request("textDocument/definition", params))
    errors = request("textDocument/diagnostic", dict(textDocument=doc))["items"]
    assert [str(item["code"]) for item in errors if item["severity"] == 1] == [
        "2322"
    ], errors
    request("shutdown", None)
    send(method="exit")


with tempfile.TemporaryDirectory() as folder:
    with subprocess.Popen(
        [str(Path(sys.argv[1]).resolve()), "--language-server", "typescript"],
        cwd=folder,
        env=dict(os.environ, PATH=""),
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    ) as server:
        try:
            if hasattr(signal, "SIGALRM"):
                signal.signal(signal.SIGALRM, lambda *_: sys.exit("Server timed out"))
                signal.alarm(45)
            check(Path(folder).resolve())
            assert server.wait(timeout=10) == 0
        finally:
            server.kill()
