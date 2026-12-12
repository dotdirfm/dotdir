"""Integration test for the Marketplace release trigger."""
from pathlib import Path
import subprocess
import sys
import tempfile
from marketplace_manifest import declaration, source, package
import zipfile

script = Path(__file__).with_name("changed-extensions.py").resolve()
with tempfile.TemporaryDirectory() as tmp:
    def git(*args):
        subprocess.run(["git", *args], cwd=tmp, check=True)

    def commit():
        git("add", ".")
        git("-c", "user.name=test", "-c", "user.email=test@example.org",
            "commit", "-qm", "fixture", "--no-gpg-sign")

    git("init", "-q")
    root = Path(tmp, "extensions/marketplace")
    old = root / "example/package.json"
    old.parent.mkdir(parents=True)
    old.write_text('{"private":true}')
    new = old.with_name("extension.yaml")
    data = "format: 1\napi_version: 1\nruntime: declarative\nname: Fixture\nid: dotdirfm.example\nversion: 1.0.0\n"
    new.write_text(data)
    assert source(new.parent)["version"] == "1.0.0"
    commit()
    old.write_text('{"private":true,"version":"9.0.0"}')
    commit()
    cmd = [sys.executable, script, "HEAD^"]
    assert subprocess.check_output(cmd, cwd=tmp) == b""
    new.write_text(data.replace("1.0.0", "1.0.1"))
    other = root / "grammar/extension.yaml"
    other.parent.mkdir()
    other.write_text(data.replace("example", "grammar"))
    commit()
    assert subprocess.check_output(cmd, cwd=tmp).splitlines() == [b"example", b"grammar"]

    def reject(check):
        try:
            check()
        except (ValueError, FileNotFoundError):
            return
        raise AssertionError("Invalid declaration accepted")

    old.write_text('{"publisher":"dotdirfm","name":"example"}')
    reject(lambda: source(new.parent))
    new.unlink()
    reject(lambda: source(new.parent))
    for raw in [data.replace("version: 1.0.0", ""), data.replace("format: 1", "format: 2"), "[]"]:
        reject(lambda: declaration(raw))
    staged = Path(tmp, "test.dotdirext")
    with zipfile.ZipFile(staged, "w") as archive:
        archive.writestr("extension/extension.yaml", data)
    assert package(staged)["id"] == "dotdirfm.example"
    with zipfile.ZipFile(staged, "a") as archive:
        archive.writestr("extension/package.json", "{}")
    reject(lambda: package(staged))
