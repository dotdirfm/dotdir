"""Run the signed payload as a standalone LSP, with no sibling node_modules."""
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading

with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp) / "server.cjs"
    shutil.copyfile(Path(__file__).with_name("server.cjs"), path)
    proc = subprocess.Popen(["node", str(path), "--stdio"], cwd=tmp, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    timeout = threading.Timer(30, proc.kill)
    timeout.start()

    def send(method, params, ident=None):
        msg = dict(method=method, params=params, jsonrpc="2.0")
        if ident is not None:
            msg["id"] = ident
        data = json.dumps(msg).encode()
        proc.stdin.write(f"Content-Length: {len(data)}\r\n\r\n".encode() + data)
        proc.stdin.flush()
        if ident is None:
            return
        while True:
            header = proc.stdout.readline()
            assert header.startswith(b"Content-Length:"), header
            assert proc.stdout.readline() == b"\r\n"
            reply = json.loads(proc.stdout.read(int(header.split(b":")[1])))
            if reply.get("id") == ident and "method" not in reply:
                return reply["result"]

    try:
        cap = send("initialize", dict(processId=None, rootUri=Path(tmp).as_uri(),
                   initializationOptions={"provideFormatter": True},
                   capabilities={"textDocument": {"diagnostic": {}, "completion": {"completionItem":{"snippetSupport":True}}}}), 1)["capabilities"]
        assert cap["completionProvider"]
        send("initialized", {})
        doc = {"uri": (Path(tmp) / "index.html").as_uri()}
        source = "<style>p { color: ; }</style>\n<body>\n<ma\n</body>"
        send("textDocument/didOpen", {"textDocument": dict(doc, version=1, languageId="html", text=source)})
        result = send("textDocument/completion", dict(textDocument=doc, position=dict(line=2, character=3)), 2)
        assert any(item["label"] == "main" for item in result["items"])
        report = send("textDocument/diagnostic", {"textDocument": doc}, 3)
        assert any(item["range"]["start"]["line"] == 0 for item in report["items"]), report
        print("HTML completions and embedded CSS diagnostics passed")
        send("shutdown", None, 4)
        send("exit", None)
        assert proc.wait(timeout=5) == 0
    finally:
        timeout.cancel()
        if proc.poll() is None:
            proc.kill()
        proc.wait()
