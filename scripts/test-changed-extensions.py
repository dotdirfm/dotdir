"""Integration test for the Marketplace release trigger."""
from pathlib import Path
import subprocess
import sys
import tempfile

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
    old.write_text('{"publisher":"dotdirfm","name":"example","version":"1.0.0"}')
    commit()
    old.unlink()
    new = old.with_name("extension.yaml")
    new.write_text("id: dotdirfm.example\nversion: 1.0.0\n")
    commit()
    cmd = [sys.executable, script, "HEAD^"]
    assert subprocess.check_output(cmd, cwd=tmp) == b""
    new.write_text("id: dotdirfm.example\nversion: 1.0.1\n")
    other = root / "grammar/extension.yaml"
    other.parent.mkdir()
    other.write_text("id: dotdirfm.grammar\nversion: 1.0.0\n")
    commit()
    assert subprocess.check_output(cmd, cwd=tmp).splitlines() == [b"example", b"grammar"]
