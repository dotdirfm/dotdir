"""Build the portable guest and its offline server. Never run with signing secrets."""

import json
import shutil
import subprocess
import sys
import tomllib
from collections import defaultdict
from pathlib import Path

from component_sources import check_source

ROOT = Path(__file__).resolve().parents[1] / "extensions/marketplace" / sys.argv[1]
GUEST = ROOT / "guest"
SERVER = ROOT / "server"


def notices():
    texts = defaultdict(set)

    def add(label, path):
        text = path.read_text(encoding="utf-8-sig").strip()
        if not text:
            raise ValueError(f"Empty notice for {label}")
        texts[text].add(label)

    def licenses(label, directory, fallback=None):
        found = False
        for path in sorted(directory.iterdir()):
            if (
                path.name.lower().startswith(
                    ("license", "copying", "notice", "thirdpartynotice", "originallicense")
                )
                and path.is_file()
            ):
                add(f"{label} / {path.name}", path)
                found |= path.name.lower().startswith(("license", "copying"))
        if not found:
            if not fallback:
                raise ValueError(f"Missing license for {label}")
            add(label, fallback)

    metadata = json.loads(
        subprocess.check_output(
            [
                "cargo",
                "metadata",
                "--locked",
                "--format-version",
                "1",
                "--filter-platform",
                "wasm32-wasip2",
            ],
            cwd=GUEST,
        )
    )
    for dep in metadata["packages"]:
        if dep["source"] is None:  # The guest has a separate license file.
            continue
        label = f"{dep['name']} {dep['version']} ({dep['license']})"
        apache = (
            ROOT.parents[2] / "packaging/notices/Apache-2.0.txt"
            if "Apache-2.0" in dep["license"]
            else None
        )
        licenses(label, Path(dep["manifest_path"]).parent, apache)

    # Some ESM directories have their own package.json with only a type field.
    packages = set()
    inputs = json.loads((SERVER / "meta.json").read_text())["inputs"] if SERVER.is_dir() else {}
    for source in inputs:
        for directory in (SERVER / source).parents:
            if directory == SERVER:
                raise ValueError(f"No package for {source}")
            manifest = directory / "package.json"
            if manifest.exists() and "name" in json.loads(manifest.read_bytes()):
                packages.add(directory)
                break
    for directory in sorted(packages):
        dep = json.loads((directory / "package.json").read_bytes())
        label = f"{dep['name']} {dep['version']} ({dep['license']})"
        extra = ROOT.parent / "html/server/l10n-LICENSE" if dep["name"] == "@vscode/l10n" else None
        licenses(label, directory, extra)
    return "\n\n".join(
        "\n".join(sorted(labels)) + "\n\n" + text for text, labels in sorted(texts.items())
    )


def build():
    check_source(GUEST)
    subprocess.run(
        [
            "cargo",
            "build",
            "--release",
            "--locked",
            "--target",
            "wasm32-wasip2",
            "--target-dir",
            "target",
        ],
        cwd=GUEST,
        check=True,
    )
    if SERVER.is_dir():
        build_server()
    elif ROOT.name != "biome":
        raise ValueError(f"Missing server for {ROOT.name}")
    guest = tomllib.loads((GUEST / "Cargo.toml").read_text())["package"]["name"]
    shutil.copyfile(GUEST / f"target/wasm32-wasip2/release/{guest}.wasm", ROOT / "extension.wasm")
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    shutil.copyfile(sysroot / "share/doc/rust/COPYRIGHT-library.html", ROOT / "LICENSE-RUST.html")
    (ROOT / "LICENSE-DEPENDENCIES.txt").write_text(notices(), encoding="utf-8")


def build_server():
    subprocess.run(
        [
            "npm.cmd" if sys.platform == "win32" else "npm",
            "ci",
            "--ignore-scripts",
            "--no-fund",
            "--no-audit",
        ],
        cwd=SERVER,
        check=True,
    )
    if ROOT.name == "html":
        subprocess.run(["node", "build.mjs"], cwd=SERVER, check=True)
        subprocess.run([sys.executable, "smoke.py"], cwd=SERVER, check=True)
    else:
        if ROOT.name == "tailwindcss":
            # Use the upstream JS fallback watcher, without optional native add-ons.
            entry = "node_modules/@tailwindcss/language-server/bin/tailwindcss-language-server"
            shutil.copyfile(SERVER / entry, SERVER / "server.cjs")
            # The server forks this script with inherited stdout. Keep the
            # helper's status logs off the parent's JSON-RPC transport.
            helper = Path(entry).with_name("oxide-helper.js")
            body = (SERVER / helper).read_bytes().removeprefix(b"#!/usr/bin/env node\n")
            script = b"console.log = console.error;\n" + body
            (SERVER / helper.name).write_bytes(script)
            (ROOT / helper.name).write_bytes(script)
            (SERVER / "meta.json").write_text(json.dumps({"inputs": {entry: {}, str(helper): {}}}))
        else:
            entry = {
                "emmet": "@olrtg/emmet-language-server/dist/index.js",
                "docker-compose": "@microsoft/compose-language-service/dist/cjs/server.js",
                "css": "vscode-langservers-extracted/lib/css-language-server/node/cssServerMain.js",
                "dockerfile": "dockerfile-language-server-nodejs/lib/server.js",
            }[ROOT.name]
            subprocess.run(
                [
                    "node",
                    "-e",
                    """
                const result = require("esbuild").buildSync({
                    entryPoints: [process.argv[1]], platform: "node", target: "node22",
                    format: "cjs", bundle: true, minify: true, mainFields: ["module", "main"],
                    metafile: true, outfile: "server.cjs",
                });
                require("node:fs").writeFileSync("meta.json", JSON.stringify(result.metafile));
            """,
                    "node_modules/" + entry,
                ],
                cwd=SERVER,
                check=True,
            )
        smoke = [sys.executable, Path(__file__).with_name("test-language-server.py"), ROOT.name]
        subprocess.run(smoke, cwd=ROOT.parent, check=True)
        if ROOT.name == "emmet":
            subprocess.run([*smoke, "--stylesheet"], cwd=ROOT.parent, check=True)
        if ROOT.name == "tailwindcss":
            for case in ("html", "css", "jsx", "tsx", "vue", "svelte", "astro"):
                subprocess.run([*smoke, "--v4", case], cwd=ROOT.parent, check=True)
    shutil.copyfile(SERVER / "server.cjs", ROOT / "server.cjs")


if __name__ == "__main__":
    build()
