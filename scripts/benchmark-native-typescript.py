"""Compare isolated TypeScript servers on the same project (macOS/Linux)."""

from pathlib import Path
from typescript_stdio import Client
import statistics
import subprocess
import sys
import tempfile
import time
import threading


def measure(command, root):
    uri = (root / "main.ts").as_uri()
    doc = dict(uri=uri)
    text = 'import { model } from "./models";\nconst bad: string = model.value;'
    start = time.perf_counter()
    with subprocess.Popen(
        command, cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE
    ) as child:
        client = Client(child)
        send, request = client.send, client.request
        timeout = threading.Timer(60, child.kill)
        timeout.start()
        try:
            request(
                "initialize",
                dict(
                    processId=None,
                    rootUri=root.as_uri(),
                    workspaceFolders=[dict(uri=root.as_uri(), name="bench")],
                    capabilities=dict(textDocument=dict(diagnostic={})),
                ),
            )
            send(method="initialized", params={})
            send(
                method="textDocument/didOpen",
                params=dict(
                    textDocument=dict(
                        **doc, languageId="typescript", version=1, text=text
                    )
                ),
            )

            def diagnostic():
                items = request("textDocument/diagnostic", dict(textDocument=doc))[
                    "items"
                ]
                assert any(str(item["code"]) == "2322" for item in items), items

            diagnostic()
            cold = time.perf_counter() - start
            warm, completion = [], []
            for version in range(2, 12):
                start = time.perf_counter()
                send(
                    method="textDocument/didChange",
                    params=dict(
                        textDocument=dict(**doc, version=version),
                        contentChanges=[
                            dict(text=text.replace("bad:", f"bad{version}:"))
                        ],
                    ),
                )
                diagnostic()
                warm.append(time.perf_counter() - start)
                start = time.perf_counter()
                result = request(
                    "textDocument/completion",
                    dict(
                        textDocument=doc,
                        position=dict(
                            line=1,
                            character=text.splitlines()[1].index("value")
                            + len(str(version)),
                        ),
                    ),
                )
                completion.append(time.perf_counter() - start)
                assert any(i["label"] == "value" for i in result["items"])
            time.sleep(2)
            rss = int(
                subprocess.check_output(["ps", "-o", "rss=", "-p", str(child.pid)])
            )
            request("shutdown", None)
            send(method="exit")
            child.wait(timeout=10)
            return (
                1000 * cold,
                1000 * statistics.median(warm),
                1000 * statistics.median(completion),
                rss / 1024,
            )
        finally:
            timeout.cancel()
            child.kill()


if __name__ == "__main__":
    dotdir, tsc = [str(Path(arg).resolve()) for arg in sys.argv[1:]]
    commands = [[dotdir, "--language-server", "typescript"], [tsc, "--lsp", "--stdio"]]
    for count in (100, 1000):
        print(f"{count} modules", flush=True)
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            (root / "tsconfig.json").write_text(
                '{"compilerOptions":{"strict":true,"types":[]}}'
            )
            (root / "main.ts").write_text("")
            for i in range(count):
                (root / f"model{i}.ts").write_text(
                    f"export const model = {{value: {i}}};"
                )
            (root / "models.ts").write_text(
                'export { model } from "./model0";\n'
                + "".join(
                    f'export {{ model as model{i} }} from "./model{i}";\n'
                    for i in range(1, count)
                )
            )
            samples = [[], []]
            for run in range(5):
                for i in [run % 2, 1 - run % 2]:
                    samples[i].append(measure(commands[i], root))
                    print(i, samples[i][-1], flush=True)
            print("Median cold ms, warm ms, completion ms, idle RSS MiB")
            for command, rows in zip(commands, samples):
                print(
                    command[0],
                    *(round(statistics.median(col), 2) for col in zip(*rows)),
                )
