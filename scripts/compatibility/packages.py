"""Opt-in pinned Open VSX lifecycle matrix. No network access for test processes."""
import argparse
import hashlib
import json
import os
import signal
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
    # Use Seatbelt for Node and all descendants. Pyright patches path.resolve,
    # which Node's JS permission mode freezes. No access to other executables,
    # user file contents, sockets or inherited secrets.
    profile = root / "profile"
    sandbox = f"""(version 1)(deny default)(import "dyld-support.sb")
    (allow process-fork)
    (allow process-exec (literal {json.dumps(str(NODE))}))
    (allow sysctl-read file-read-metadata file-map-executable)
    (allow file-read* (subpath "/System") (subpath "/usr/lib") (literal "/dev/null") (literal "/dev/urandom")
       (literal {json.dumps(str(NODE))}) (subpath {json.dumps(str(root))}))
    (allow file-write* (subpath {json.dumps(str(profile))}) (literal "/dev/null"))"""
    result = profile / "result.json"
    result.unlink(missing_ok=True)
    env = dict(VSCODE_NLS_CONFIG='{"locale":"en"}', HOME=str(profile), TMPDIR=str(profile), DOTDIR_SERVICE_PROTOCOL="1",
               DOTDIR_INTERACTIVE_SERVICES="1", DOTDIR_VSCODE_LANGUAGE="1",
               DOTDIR_HOST_METRICS="1", DOTDIR_EDITOR_SELECTIONS="1")
    try:
        proc = subprocess.Popen(["/usr/bin/sandbox-exec", "-p", sandbox, NODE,
            root / "probe.mjs", profile, name.lower()], cwd=profile, env=env,
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        try:
            proc.wait(timeout=20)
        finally:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            proc.wait()
        if proc.returncode or result.is_symlink() or not result.is_file() or result.stat().st_size > 65536:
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
        ws = root / "profile" / "workspace"
        ws.mkdir(parents=True)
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
    if args.only and not any(p["id"]==args.only for p in PINS):
        parser.error("unknown pinned package")
    failed = False
    for pin in PINS:
        if not args.only or pin["id"] == args.only:
            result = exercise(pin, args.cache, args.download)
            print(json.dumps(dict(id=pin["id"], version=pin["version"], **result)), flush=True)
            failed |= any(row.get("status") == "failed" for row in
                          [result, result.get("first", {}), result.get("restart", {})])
    raise SystemExit(int(failed))
