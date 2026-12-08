"""Exercise offline adapter installation and optionally a disposable registry."""
import argparse
import hashlib
import json
import yaml
import shutil
import runpy
import sqlite3
import subprocess
import sys
import tempfile
import os
from unittest.mock import patch
from pathlib import Path
from zipfile import ZipFile

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--importer", type=Path)
args = parser.parse_args()
root = Path(__file__).resolve().parents[1]
with tempfile.TemporaryDirectory() as tmp:
    folder = Path(tmp)
    private, public = folder / "key.pem", folder / "public.der"
    subprocess.run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", private], check=True)
    subprocess.run(["openssl", "pkey", "-in", private, "-pubout", "-outform", "DER",
                    "-out", public], check=True)
    subprocess.run([sys.executable, root / "scripts/package-vscode-adapter.py", "--key", private,
                    "--out", folder, "--target", "universal", "--target", "darwin-arm64",
                    "--target", "linux-x64", "--target", "win32-x64"], check=True)
    archive, = folder.glob("*-universal.dotdirext")
    with ZipFile(archive) as z:
        assert len(z.read("extension/extension.sig")) == 64
        assert b"function publishCommandCatalog" in z.read("extension/adapter.mjs")
    # Exercise the actual release index generator, intercepting GitHub publication.
    signed = folder / "signed"
    signed.mkdir()
    for package in folder.glob("*.dotdirext"):
        if package != archive:
            shutil.copy(package, signed)
    publisher = runpy.run_path(str(root / "scripts/publish-extensions.py"))["main"]
    from contextlib import chdir
    with chdir(folder), patch.dict(os.environ, DOTDIR_UPDATE_KEY=private.read_text(),
                                    SOURCE_SHA="fixture"), patch.dict(publisher.__globals__, gh=lambda *args: "[]" if args[0]=="api" else "v2.12.0\n"):
        publisher()
    subprocess.run(["openssl", "pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER",
                    "-inkey", public, "-in", signed / "extensions.json",
                    "-sigfile", signed / "extensions.sig"], check=True)
    index = json.loads((signed / "extensions.json").read_bytes())
    assert len(index["files"]) == 3
    for name, digest in index["files"].items():
        assert hashlib.sha256((signed / name).with_suffix(".dotdirext").read_bytes()).hexdigest() == digest
    if args.importer:
        publish = runpy.run_path(str(args.importer))["publish"]
        db, files = folder / "registry.sqlite", folder / "packages"
        for package in folder.glob("*.dotdirext"):
            publish(package, db, files)
        with sqlite3.connect(db) as conn:
            assert sorted(conn.execute("SELECT platform FROM packages WHERE name='vscode-adapter'")) == [
                ("darwin-arm64",), ("linux-x64",), ("universal",), ("win32-x64",)]
        downloads = list(files.rglob("vscode-adapter.dotdirext"))
        assert len(downloads) == 4
        for file in downloads:
            assert file.with_name("sha256.txt").read_text().strip() == hashlib.sha256(file.read_bytes()).hexdigest()
    # Exercise upgrading an installed adapter without changing the checkout.
    source = folder / "next"
    adapter = Path("extensions/embedded/vscode-adapter")
    shutil.copytree(root / adapter, source / adapter)
    (source / "scripts").mkdir()
    shutil.copy(root / "scripts/stage-vscode-adapter.rs", source / "scripts")
    manifest = source / adapter / "extension.yaml"
    data = yaml.safe_load(manifest.read_bytes())
    data["version"] = "99.0.0"
    manifest.write_text(json.dumps(data))
    with (source / adapter / "vscode_transport.mjs").open("a") as f:
        f.write("\n// upgraded adapter\n")
    runpy.run_path(str(root / "scripts/package-vscode-adapter.py"))["build"](
        private, source, ["universal"], source=source)
    upgrade, = source.glob("*.dotdirext")
    subprocess.run(["cargo", "test", "--locked", "-p", "dotdir", "--bin", "dotdir",
                    "--features", "fast-ui", "signed_offline_adapter_roundtrip", "--", "--ignored", "--nocapture"], cwd=root, check=True,
                   env=dict(os.environ, DOTDIR_TEST_PYTHON=sys.executable, DOTDIR_TEST_VSIX=str(archive), DOTDIR_TEST_UPGRADE=str(upgrade), DOTDIR_TEST_PUBLIC_DER=str(public)))
