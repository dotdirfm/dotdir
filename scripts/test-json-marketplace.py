"""Test the signed JSON service on macOS in a disposable profile."""
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def run(*args, **kwargs):
    subprocess.run(args, cwd=ROOT, check=True, **kwargs)


def check(name):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        run("cargo", "dist", "extension-debug", name)
        target = root / ("darwin-arm64" if platform.machine() == "arm64" else "darwin-x64")
        shutil.copytree(ROOT / "dist" / name, target)
        key = root / "private.pem"
        run("openssl", "genpkey", "-algorithm", "ED25519", "-out", key)
        for fmt in ("pem", "der"):
            run("openssl", "pkey", "-in", key, "-pubout", "-outform", fmt,
                "-out", root / f"public.{fmt}")
        run(sys.executable, ROOT / "scripts/package-native-extension.py", "--provider", name,
            "--key", key, "--public", root / "public.pem", "--out", root, target)
        package, = root.glob("*.dotdirext")
        package.rename(root / "json.dotdirext")
        run("cargo", "test", "--locked", "-p", "dotdir", "--bin", "dotdir",
            "json_schema_completions_and_diagnostics_follow_unsaved_text", "--", "--ignored",
            env=dict(os.environ, DOTDIR_CONFIG_DIR=tmp, DOTDIR_TEST_JSON_PUBLIC=str(root / "public.der")))


if __name__ == "__main__":
    check("json-language")
