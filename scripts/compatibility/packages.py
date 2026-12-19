"""Opt-in pinned Open VSX lifecycle matrix. No network access for test processes."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile

HERE = Path(__file__).resolve().parent
ADAPTER = HERE.parents[1] / "extensions/marketplace/vscode-adapter/dist/adapter.mjs"
NODE = Path(shutil.which("node")).resolve()
PINS = json.loads((HERE / "packages.json").read_text())


def launch(root, name):
    # Use an OS sandbox in addition to Node permissions. Never inherit tokens.
    sandbox = f"""(version 1)(deny default)(import "dyld-support.sb")
    (allow process-exec (literal "{NODE}"))
    (allow sysctl-read mach-lookup process-info* file-read-metadata file-map-executable)
    (allow file-read* (subpath "/System") (subpath "/usr/lib") (subpath "/dev")
       (literal "{NODE}") (subpath "{root}"))
    (allow file-write* (subpath "{root}") (literal "/dev/null"))"""
    result = root / "result.json"
    result.unlink(missing_ok=True)
    env = dict(HOME=str(root), TMPDIR=str(root), DOTDIR_SERVICE_PROTOCOL="1",
               DOTDIR_INTERACTIVE_SERVICES="1", DOTDIR_VSCODE_LANGUAGE="1",
               DOTDIR_HOST_METRICS="1")
    try:
        proc = subprocess.run(["/usr/bin/sandbox-exec", "-p", sandbox, NODE,
            "--permission", f"--allow-fs-read={root}", f"--allow-fs-write={root}",
            root / "probe.mjs", root, name.lower()], cwd=root, env=env,
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=15)
        if proc.returncode or not result.exists():
            return dict(status="failed", reason="process", exit=proc.returncode)
        return json.loads(result.read_text())
    except subprocess.TimeoutExpired:
        return dict(status="failed", reason="timeout")


def exercise(pin, cache, download):
    archive = cache / (pin["id"] + ".vsix")
    if download and not archive.exists():
        try:
            subprocess.run(["curl", "-fsSL", "--proto", "=https", "--max-time", "90",
                "--max-filesize", "104857600", pin["url"], "-o", archive], check=True)
        except subprocess.CalledProcessError:
            archive.unlink(missing_ok=True)
    if not archive.exists():
        return dict(status="unavailable", reason="package")
    if hashlib.sha256(archive.read_bytes()).hexdigest() != pin["sha256"]:
        return dict(status="failed", reason="checksum")
    if not Path("/usr/bin/sandbox-exec").is_file():
        return dict(status="unavailable", reason="sandbox")
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        with zipfile.ZipFile(archive) as z:
            members = [info for info in z.infolist() if info.filename.startswith("extension/")]
            assert sum(info.file_size for info in members) < 512 << 20
            z.extractall(root, members)
        ws = root / "workspace"
        ws.mkdir()
        (ws / "fixture.txt").write_text("fixture\n")
        adapter = ADAPTER.read_text()
        entry = "startTransport();\n"
        assert adapter.endswith(entry)
        (root / "probe.mjs").write_text(adapter[:-len(entry)] + (HERE / "package-probe.mjs").read_text())
        return dict(first=launch(root, pin["id"]), restart=launch(root, pin["id"]))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("cache", type=Path)
    parser.add_argument("--download", action="store_true")
    parser.add_argument("--only")
    args = parser.parse_args()
    args.cache.mkdir(parents=True, exist_ok=True)
    for pin in PINS:
        if not args.only or pin["id"] == args.only:
            print(json.dumps(dict(id=pin["id"], version=pin["version"],
                **exercise(pin, args.cache, args.download))), flush=True)
