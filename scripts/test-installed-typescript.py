"""Run after cargo dist typescript. Only a temporary test key signs this fixture."""

import os
import platform
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from desktop_tests import run_desktop_probe

provider = "astro" if "--astro" in sys.argv else "typescript"
root = Path(__file__).resolve().parents[1]
system = {"Darwin": "darwin", "Linux": "linux", "Windows": "win32"}[platform.system()]
arch = {"amd64": "x64", "x86_64": "x64", "aarch64": "arm64", "arm64": "arm64"}[
    platform.machine().lower()
]
with tempfile.TemporaryDirectory() as tmp:
    folder = Path(tmp)
    key = folder / "key"
    public = folder / "public"
    der = folder / "public.der"
    subprocess.run(
        ["openssl", "genpkey", "-algorithm", "ED25519", "-out", key], check=True
    )
    subprocess.run(
        ["openssl", "pkey", "-in", key, "-pubout", "-out", public], check=True
    )
    subprocess.run(
        ["openssl", "pkey", "-in", key, "-pubout", "-outform", "DER", "-out", der],
        check=True,
    )
    def package(name):
        output = folder / name
        target = output / f"{system}-{arch}"
        shutil.copytree(root / "dist" / name, target)
        subprocess.run(
            [sys.executable, root / "scripts/package-native-extension.py", "--provider", name,
             "--key", key, "--public", public, "--out", output, target],
            check=True,
        )
        (archive,) = output.glob("*.dotdirext")
        return archive

    typescript = package("typescript")
    archive = package("astro") if provider == "astro" else typescript
    env = dict(
        os.environ,
        DOTDIR_CONFIG_DIR=str(folder / "profile"),
        DOTDIR_TEST_VSIX=str(archive),
        DOTDIR_TEST_TYPESCRIPT_VSIX=str(typescript),
        DOTDIR_TEST_PUBLIC_DER=str(der),
    )
    if provider == "astro":
        subprocess.run(
            [sys.executable, root / "scripts/package-projection.py", "template", "--output", folder],
            check=True,
        )
        (template,) = folder.glob("example.template-projection-*.dotdirext")
        env["DOTDIR_TEST_TEMPLATE"] = str(template)
    run_desktop_probe(
        "install_projection_packages_without_node"
        if provider == "astro"
        else "offline_provider_roundtrip",
        env=env,
    )
