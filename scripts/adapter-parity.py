"""Drive actual command and LSP transports against the selected adapter snapshot."""

import asyncio
import hashlib
import json
import os
from pathlib import Path
import sys
import tempfile

EXTENSION = """
const v = require('vscode');
exports.activate = () => {
  require('fs').appendFileSync(__dirname+'/activations',process.pid+'\\n');
  const register = () => v.languages.registerReferenceProvider('*',{
    provideReferences(doc) {
      if (!doc.getText().startsWith('unsaved ')) throw Error('stale document');
      return [new v.Location(doc.uri,new v.Range(0,0,0,7))];
    }
  });
  if (process.env.DOTDIR_VSCODE_LANGUAGE==='1') register();
  else v.commands.registerCommand('fixture.start',register);
};
"""


class Host:
    def __init__(self, process, language):
        self.p = process
        self.language = language

    def send(self, message):
        data = json.dumps(message).encode()
        if self.language:
            data = f"Content-Length: {len(data)}\r\n\r\n".encode() + data
        else:
            data += b"\n"
        self.p.stdin.write(data)

    def rpc(self, method, params, number=None):
        msg = dict(jsonrpc="2.0", method=method, params=params)
        if number is not None:
            msg["id"] = number
        self.send(msg)

    def window(self, kind, **fields):
        self.send(
            dict(type="window", event=dict(protocol=1, event=dict(kind=kind, **fields)))
        )

    async def until(self, match):
        while True:
            if self.language:
                header = await self.p.stdout.readuntil(b"\r\n\r\n")
                data = await self.p.stdout.readexactly(int(header.split(b":", 1)[1]))
            else:
                data = await self.p.stdout.readline()
            msg = json.loads(data)
            frame = msg.get("params" if self.language else "event") or {}
            event = frame.get("event", {}) if isinstance(frame, dict) else {}
            if event.get("kind") == "storage":
                reply = dict(kind="documentResponse", id=event["id"], value=None)
                if self.language:
                    self.rpc("dotdir/window", dict(protocol=1, event=reply))
                else:
                    self.window(**reply)
                continue
            if msg.get("error"):
                raise AssertionError(msg)
            if match(msg):
                return msg


async def workspace(program, root, order):
    root.mkdir(exist_ok=True)
    (root / "activations").unlink(missing_ok=True)
    (root / "main.cjs").write_text(EXTENSION)
    manifest = dict(
        name="mixed",
        publisher="fixture",
        version="1.0.0",
        main="main.cjs",
        contributes=dict(commands=[dict(command="fixture.start", title="Start")]),
    )
    (root / "package.json").write_text(json.dumps(manifest))
    path = root / "example.js"
    path.write_text("saved")
    uri = path.as_uri()
    point = dict(line=0, character=0)
    doc = dict(uri=uri, languageId="javascript", version=1, text="unsaved " + root.name)
    package = dict(
        extension="fixture.mixed",
        root=str(root),
        main="main.cjs",
        localization=dict(packageJson=manifest),
        configuration={},
        configurationOverrides={},
        storage=str(root / "storage"),
        trusted=True,
    )
    hosts = []
    try:
        for language in order:
            proc = await asyncio.create_subprocess_exec(
                "node",
                program,
                cwd=root,
                stdin=asyncio.subprocess.PIPE,
                stdout=asyncio.subprocess.PIPE,
                env=dict(
                    os.environ,
                    DOTDIR_SERVICE_PROTOCOL="1",
                    DOTDIR_VSCODE_LANGUAGE=str(int(language)),
                ),
            )
            host = Host(proc, language)
            hosts.append(host)
            if language:
                host.rpc(
                    "initialize",
                    dict(
                        initializationOptions=package,
                        workspaceFolders=[dict(uri=root.as_uri(), name=root.name)],
                    ),
                    1,
                )
                await host.until(lambda m: m.get("id") == 1)
                host.rpc("initialized", {})
                host.rpc("textDocument/didOpen", dict(textDocument=doc))
                await host.until(
                    lambda m: m.get("method") == "dotdir/editorProviders"
                    and m["params"]["references"]
                )
            else:
                host.send(
                    dict(
                        type="initialize",
                        packages=[package],
                        storage=package["storage"],
                        trusted=True,
                    )
                )
                host.send(dict(type="workspace", directory=str(root), values={}))
                host.window(
                    "editors",
                    active=0,
                    panes=[
                        [
                            dict(
                                id=1,
                                active=True,
                                label=path.name,
                                uri=uri,
                                selections=[dict(anchor=point, active=point)],
                                ranges=[],
                                snapshot=dict(
                                    **doc,
                                    fileName=str(path),
                                    revision="1:1",
                                    isDirty=True,
                                    anchor=point,
                                    active=point,
                                ),
                            )
                        ],
                        [],
                    ],
                )
                host.send(
                    dict(
                        type="run",
                        extension="fixture.mixed",
                        id=2,
                        command="fixture.start",
                    )
                )
                message = await host.until(
                    lambda m: m.get("event", {}).get("event", {}).get("kind")
                    == "editorRegistrations"
                    and m["event"]["event"]["docs"]
                )
                (registration,) = message["event"]["event"]["docs"]
                assert (
                    registration["uri"] == uri
                    and registration["providers"]["references"]
                )
        params = dict(
            textDocument=dict(uri=uri),
            position=point,
            context=dict(includeDeclaration=True),
        )
        for host in hosts:
            if host.language:
                host.rpc("textDocument/references", params, 3)
                reply = await host.until(lambda m: m.get("id") == 3)
            else:
                host.window(
                    "editorRequest",
                    id="query",
                    handle=registration["handle"],
                    uri=uri,
                    revision="1:1",
                    method="textDocument/references",
                    params=params,
                )
                msg = await host.until(
                    lambda m: m.get("event", {}).get("event", {}).get("id") == "query"
                )
                reply = msg["event"]["event"]
            assert [r["uri"] for r in reply["result"]] == [uri], reply
        assert sorted(
            map(int, (root / "activations").read_text().splitlines())
        ) == sorted(h.p.pid for h in hosts)
        print(
            root.name,
            "both registrations served unsaved text in their original processes",
            flush=True,
        )
    finally:
        for host in hosts:
            if host.p.returncode is None:
                host.p.kill()
            await host.p.wait()


async def run(program, digest):
    assert hashlib.sha256(program.read_bytes()).hexdigest() == digest
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        await asyncio.gather(
            workspace(program, root / "command-first", [False, True]),
            workspace(program, root / "language-first", [True, False]),
        )
        print("Restarting the first workspace", flush=True)
        await workspace(program, root / "command-first", [False, True])


if __name__ == "__main__":
    asyncio.run(asyncio.wait_for(run(Path(sys.argv[1]).resolve(), sys.argv[2]), 30))
