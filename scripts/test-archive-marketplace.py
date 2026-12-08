"""macOS smoke test for signed archive installation, discovery and extraction."""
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
        src = root / "src"
        src.mkdir()
        (src / "note.txt").write_bytes(b"archive contents")
        if name == "iso":
            run("hdiutil", "makehybrid", "-iso", "-joliet", "-o", root / "fixture.iso", src)
        elif name == "dmg":
            run("hdiutil", "create", "-format", "UDZO", "-fs", "HFS+", "-volname",
                "Fixture", "-srcfolder", src, root / "fixture.dmg")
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
        package.rename(root / "image.dotdirext")
        run("cargo", "test", "--locked", "-p", "dotdir", "--bin", "dotdir",
            "installed_image_roundtrip", "--", "--ignored",
            env=dict(os.environ, DOTDIR_CONFIG_DIR=tmp, DOTDIR_TEST_IMAGE=name))


if __name__ == "__main__":
    for name in sys.argv[1:] or ["zip", "tar", "sevenz", "iso", "dmg"]:
        check(name)
