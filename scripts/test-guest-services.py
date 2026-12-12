"""Compile the two command SDK examples and compare their desktop service traffic."""
import json
import os
from pathlib import Path
import subprocess
import tempfile

from desktop_tests import run_desktop_probe

root = Path(__file__).resolve().parents[1]
with tempfile.TemporaryDirectory() as tmp:
    tsc = root / "extensions/marketplace/vscode-adapter/node_modules/.bin" / (
        "tsc.cmd" if os.name == "nt" else "tsc"
    )
    subprocess.run([tsc, "--strict", "--target", "es2022", "--module", "none",
                    "--outDir", tmp, "extensions/sdk/insert.ts"], check=True, cwd=root)
    build = subprocess.run(["cargo", "build", "--locked", "-p", "dotdir-provider-api",
                            "--example", "insert", "--message-format=json"],
                           check=True, cwd=root, capture_output=True, text=True)
    binary, = [item["executable"] for item in map(json.loads, build.stdout.splitlines())
               if item.get("executable") and item["target"]["name"] == "insert"]
    run_desktop_probe("command_sdk_conformance", env=dict(
        os.environ, DOTDIR_TEST_JS=str(Path(tmp) / "insert.js"), DOTDIR_TEST_RUST=binary,
        DOTDIR_CONFIG_DIR=tmp))
