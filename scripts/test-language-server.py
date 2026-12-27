"""LSP smoke test in an isolated project, with no sibling server dependencies."""

import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading
import time

kind = sys.argv[1]
folder = Path(kind).resolve() / "server"
filename, lang, text, label = {
    "css": ("style.css", "css", "p { col", "color"),
    "dockerfile": ("Dockerfile", "dockerfile", "FR", "FROM baseImage"),
    "tailwindcss": ("index.html", "html", '<div class="bg-re', "bg-red-500"),
}[kind]
with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp) / "server.cjs"
    shutil.copyfile(folder / "server.cjs", path)
    root = Path(tmp) / "project"
    root.mkdir()
    if kind == "tailwindcss":
        shutil.copytree(
            folder / "node_modules",
            root / "node_modules",
            ignore=shutil.ignore_patterns("@tailwindcss"),
        )
        (root / "package.json").write_text('{"dependencies":{"tailwindcss":"3.4.17"}}')
        (root / "tailwind.config.js").write_text("module.exports={content:['*.html']}")
    (root / filename).write_text(text)
    proc = subprocess.Popen(
        ["node", str(path), "--stdio"], cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE
    )
    timeout = threading.Timer(30, proc.kill)
    timeout.start()

    def write(msg):
        data = json.dumps(dict(msg, jsonrpc="2.0")).encode()
        proc.stdin.write(f"Content-Length: {len(data)}\r\n\r\n".encode() + data)
        proc.stdin.flush()

    def send(method, params, ident=None):
        msg = dict(method=method, params=params)
        if ident is not None:
            msg["id"] = ident
        write(msg)
        if ident is None:
            return
        while True:
            header = proc.stdout.readline()
            assert header.startswith(b"Content-Length:"), header
            assert proc.stdout.readline() == b"\r\n"
            reply = json.loads(proc.stdout.read(int(header.split(b":")[1])))
            if reply.get("id") == ident and "method" not in reply:
                assert "result" in reply, reply
                return reply["result"]
            if "id" in reply and "method" in reply:
                result = (
                    [{} for _ in reply["params"]["items"]]
                    if reply["method"] == "workspace/configuration"
                    else None
                )
                write(dict(id=reply["id"], result=result))

    try:
        cap = send(
            "initialize",
            dict(
                processId=None,
                rootUri=root.as_uri(),
                workspaceFolders=[dict(uri=root.as_uri(), name="demo")],
                initializationOptions={"provideFormatter": True},
                capabilities={
                    "workspace": {"workspaceFolders": True, "configuration": True},
                    "textDocument": {"completion": {"completionItem": {"snippetSupport": True}}},
                },
            ),
            1,
        )["capabilities"]
        assert cap["completionProvider"]
        send("initialized", {})
        doc = {"uri": (root / filename).as_uri()}
        send(
            "textDocument/didOpen",
            {"textDocument": dict(doc, version=1, languageId=lang, text=text)},
        )
        for ident in range(2, 32):
            result = send(
                "textDocument/completion",
                dict(textDocument=doc, position=dict(line=0, character=len(text))),
                ident,
            )
            items = result.get("items") if isinstance(result, dict) else result
            if any(item["label"] == label for item in (items or [])):
                break
            time.sleep(0.15)
        else:
            raise AssertionError(label)
        print(f"{kind}: {label} completion passed")
        send("shutdown", None, 50)
        send("exit", None)
        assert proc.wait(timeout=5) == 0
    finally:
        timeout.cancel()
        if proc.poll() is None:
            proc.kill()
        proc.wait()
