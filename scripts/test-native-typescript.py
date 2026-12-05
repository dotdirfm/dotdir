"""Exercise DotDir's bundled server over stdio without a Node installation."""

from typescript_stdio import Client
import os
from pathlib import Path
import threading
from urllib.parse import unquote, urlsplit
import subprocess
import sys
import tempfile


def check(root, client):
    send, request = client.send, client.request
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
    links = request("textDocument/definition", params)
    uri = links[0].get("targetUri") or links[0]["uri"]

    # tsrs can return file:///c%3A/... for a file:///C:/... input.
    def file_key(value):
        parts = urlsplit(value)
        assert parts.scheme == "file" and not parts.netloc, value
        return os.path.normcase(unquote(parts.path))

    assert file_key(uri) == file_key(lib.as_uri()), links
    errors = request("textDocument/diagnostic", dict(textDocument=doc))["items"]
    assert [str(item["code"]) for item in errors if item["severity"] == 1] == [
        "2322"
    ], errors
    request("shutdown", None)
    send(method="exit")


with tempfile.TemporaryDirectory() as folder:
    with subprocess.Popen(
        [
            str(Path(sys.argv[1]).resolve()),
            *(
                ["--dotdir-v1", "serve"]
                if "--standalone" in sys.argv
                else ["--language-server", "typescript"]
            ),
        ],
        cwd=folder,
        env=dict(os.environ, PATH=""),
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    ) as server:
        timeout = threading.Timer(45, server.kill)
        timeout.start()
        try:
            check(Path(folder).resolve(), Client(server))
            assert server.wait(timeout=10) == 0
        finally:
            timeout.cancel()
            server.kill()
