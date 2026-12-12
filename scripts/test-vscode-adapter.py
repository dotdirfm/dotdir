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
from desktop_tests import run_desktop_probe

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
    # Exercise the delivery verifier with the actual signed artifacts before publication.
    verify = runpy.run_path(str(root / "scripts/verify-published-adapter.py"))["main"]
    pem = folder / "public.pem"
    subprocess.run(["openssl", "pkey", "-in", private, "-pubout", "-out", pem], check=True)
    responses = {}
    adapters = []
    for name, digest in index["files"].items():
        package = (signed / name).with_suffix(".dotdirext")
        with ZipFile(package) as z:
            declaration = yaml.safe_load(z.read("extension/extension.yaml"))
        target = declaration["adapter"]["platform"]
        version = declaration["version"]
        adapters.append(dict(id=declaration["id"], targetPlatform=target, version=version,
                             extensionAdapters=declaration["contributes"]["extensionAdapters"]))
        base = f"{target}/{version}/"
        responses[base+"sha256.txt"] = digest.encode()
        responses[base+"vscode-adapter.dotdirext"] = package.read_bytes()
        responses[base+"vscode-adapter.vsix"] = package.read_bytes()
    def fetch(url):
        if url.endswith("/capabilities"):
            return json.dumps(dict(adapters=adapters)).encode()
        if "/api/files/vscode-adapter/" in url:
            return responses[url.split("/api/files/vscode-adapter/")[1]]
        return (signed / url.rsplit("/", 1)[1]).read_bytes()
    with patch.dict(verify.__globals__, KEY=pem, get=fetch):
        verify()
        responses[base+"vscode-adapter.vsix"] = b"wrong package"
        try:
            verify()
        except ValueError as error:
            assert "Download mismatch" in str(error)
        else:
            raise AssertionError("Mismatched legacy download accepted")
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
    adapter = Path("extensions/marketplace/vscode-adapter")
    shutil.copytree(root / adapter, source / adapter, ignore=shutil.ignore_patterns("node_modules", ".types", "*.map", "debug.mjs"))
    (source / "scripts").mkdir()
    shutil.copy(root / "scripts/stage-vscode-adapter.rs", source / "scripts")
    manifest = source / adapter / "extension.yaml"
    data = yaml.safe_load(manifest.read_bytes())
    data["version"] = "99.0.0"
    manifest.write_text(json.dumps(data))
    with (source / adapter / "dist" / "adapter.mjs").open("a") as f:
        f.write("\n// upgraded adapter\n")
    runpy.run_path(str(root / "scripts/package-vscode-adapter.py"))["build"](
        private, source, ["universal"], source=source)
    upgrade, = source.glob("*.dotdirext")
    for probe in ("signed_offline_adapter_roundtrip", "both_node_hosts_read_contributed_defaults_and_scoped_overrides", "node_workspace_file_operations_and_vfs_roundtrip",
                  "language_host_serves_files_while_a_command_awaits_workspace_fs"):
        run_desktop_probe(
            probe,
            env=dict(os.environ, DOTDIR_TEST_PYTHON=sys.executable, DOTDIR_TEST_VSIX=str(archive),
                     DOTDIR_TEST_UPGRADE=str(upgrade), DOTDIR_TEST_PUBLIC_DER=str(public),
                     DOTDIR_CONFIG_DIR=str(folder / probe),
                     # The language worker verifies on a separate thread.
                     **({} if probe == 'signed_offline_adapter_roundtrip' else {'DOTDIR_TEST_JSON_PUBLIC': str(public)})),
        )
