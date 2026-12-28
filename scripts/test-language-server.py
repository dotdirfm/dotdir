"""LSP smoke test in an isolated project, with no sibling server dependencies."""

import argparse
import json
import shutil
import subprocess
import tempfile
import threading
import time
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("kind", choices=("biome", "emmet", "docker-compose", "css", "dockerfile", "tailwindcss"))
templates = {
    "html": ("index.html", "html", '<div class="bg-dot'),
    "css": ("page.css", "css", ".page { @apply bg-dot"),
    "jsx": ("Page.jsx", "javascriptreact", 'export default () => <div className="bg-dot'),
    "tsx": ("Page.tsx", "typescriptreact", 'export default () => <div className="bg-dot'),
    "vue": ("Page.vue", "vue", '<template><div class="bg-dot'),
    "svelte": ("Page.svelte", "svelte", '<div class="bg-dot'),
    "astro": ("Page.astro", "astro", '<div class="bg-dot'),
}
parser.add_argument("--v4", choices=templates)
parser.add_argument("--stylesheet", action="store_true")
args = parser.parse_args()
kind, v4 = args.kind, args.v4
folder = Path(kind).resolve() / "server"
filename, lang, text, label = {
    "biome": ("index.ts", "typescript", "const unused=1", "unused"),
    "emmet": ("index.html", "html", "ul>li*3", "ul>li*3"),
    "docker-compose": ("compose.yaml", "yaml", "services:\n  app:\n    im", "image:"),
    "css": ("style.css", "css", "p { col", "color"),
    "dockerfile": ("Dockerfile", "dockerfile", "FR", "FROM baseImage"),
    "tailwindcss": ("index.html", "html", '<div class="bg-re', "bg-red-500"),
}[kind]
if args.stylesheet:
    assert kind == "emmet"
    filename, lang, text, label = "style.css", "css", "p { m10", "margin: 10px;"
if v4:
    assert kind == "tailwindcss"
    label = "bg-dotdir"
    filename, lang, text = templates[v4]
    filename = "src/" + filename
with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp) / "server.cjs"
    if kind != "biome":
        shutil.copyfile(folder / "server.cjs", path)
    root = Path(tmp) / "project"
    root.mkdir()
    if kind == "biome":
        (root / "biome.json").write_text('{"linter":{"enabled":true,"rules":{"recommended":true}}}')
    diagnostics = []
    registrations = []
    if kind == "tailwindcss":
        shutil.copyfile(folder / "oxide-helper.js", path.with_name("oxide-helper.js"))
    if v4:
        modules = root / "node_modules"
        shutil.copytree(folder / "node_modules/tailwindcss-v4", modules / "tailwindcss")
        shutil.copytree(
            folder / "node_modules/@tailwindcss",
            modules / "@tailwindcss",
            ignore=shutil.ignore_patterns("language-server"),
        )
        (root / "package.json").write_text(
            '{"devDependencies":{"tailwindcss":"4.1.18"}}'
        )
        styles = root / "src/styles"
        styles.mkdir(parents=True)
        (styles / "app.css").write_text(
            '@import "tailwindcss";\n@theme { --color-dotdir: #ea9822; }\n'
        )
    elif kind == "tailwindcss":
        shutil.copytree(
            folder / "node_modules",
            root / "node_modules",
            ignore=shutil.ignore_patterns("@tailwindcss", "tailwindcss-v4"),
        )
        (root / "package.json").write_text('{"dependencies":{"tailwindcss":"3.4.17"}}')
        (root / "tailwind.config.js").write_text("module.exports={content:['*.html']}")
    (root / filename).write_text(text)
    proc = subprocess.Popen(
        ["biome", "lsp-proxy"] if kind == "biome" else ["node", str(path), "--stdio"],
        cwd=root,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    )
    timeout = threading.Timer(30, proc.kill)
    timeout.start()

    def write(msg):
        data = json.dumps(dict(msg, jsonrpc="2.0")).encode()
        proc.stdin.write(f"Content-Length: {len(data)}\r\n\r\n".encode() + data)
        proc.stdin.flush()

    def send(method, params, ident=None):
        msg = {"method": method, "params": params}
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
            if reply.get("method") == "client/registerCapability":
                registrations.extend(r["method"] for r in reply["params"]["registrations"])
            if reply.get("method") == "textDocument/publishDiagnostics":
                diagnostics.extend(reply["params"]["diagnostics"])
            if reply.get("id") == ident and "method" not in reply:
                assert "result" in reply, reply
                return reply["result"]
            if "id" in reply and "method" in reply:
                result = (
                    [{} for _ in reply["params"]["items"]]
                    if reply["method"] == "workspace/configuration"
                    else None
                )
                write({"id": reply["id"], "result": result})

    try:
        cap = send(
            "initialize",
            {
                "processId": None,
                "rootUri": root.as_uri(),
                "workspaceFolders": [{"uri": root.as_uri(), "name": "demo"}],
                "initializationOptions": {"provideFormatter": True},
                "capabilities": {
                    "workspace": {"workspaceFolders": True, "configuration": True},
                    "textDocument": {
                        "formatting": {"dynamicRegistration": True},
                        "completion": {"completionItem": {"snippetSupport": True}}
                    },
                },
            },
            1,
        )["capabilities"]
        if kind != "biome":
            assert cap["completionProvider"]
        send("initialized", {})
        doc = {"uri": (root / filename).as_uri()}
        send(
            "textDocument/didOpen",
            {"textDocument": dict(doc, version=1, languageId=lang, text=text)},
        )
        if kind == "biome":
            for ident in range(2, 32):
                edits = send("textDocument/formatting", {
                    "textDocument": doc, "options": {"tabSize": 2, "insertSpaces": True}
                }, ident)
                if edits and any("unused" in d["message"].lower() for d in diagnostics):
                    break
                time.sleep(0.1)
            else:
                raise AssertionError((edits, diagnostics))
            assert "textDocument/formatting" in registrations or cap.get("documentFormattingProvider")
            print("Biome formatting and unused variable diagnostics passed")
        else:
            for ident in range(2, 32):
                result = send(
                    "textDocument/completion",
                    {"textDocument": doc, "position": {"line": text.count("\n"), "character": len(text.split("\n")[-1])}},
                    ident,
                )
                items = result.get("items") if isinstance(result, dict) else result
                if any(item["label"] == label for item in (items or [])):
                    break
                time.sleep(0.15)
            else:
                raise AssertionError(label)
            print(f"{kind} {filename}: {label} completion passed")
        send("shutdown", None, 50)
        send("exit", None)
        assert proc.wait(timeout=5) == 0
    finally:
        timeout.cancel()
        if proc.poll() is None:
            proc.kill()
        proc.wait()
