"""Exercise offline and registry packaging with an ephemeral Ed25519 key."""
import yaml
import hashlib, json, subprocess, sys, tempfile
from pathlib import Path
from zipfile import ZipFile

with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    key, public = root / "key", root / "public"
    subprocess.run(
        ["openssl", "genpkey", "-algorithm", "ED25519", "-out", key], check=True
    )
    subprocess.run(
        ["openssl", "pkey", "-in", key, "-pubout", "-out", public], check=True
    )
    inputs = []
    for target in ("darwin-arm64", "win32-x64", "linux-x64"):
        folder = root / target
        folder.mkdir()
        inputs.append(folder)
        for name in (
            "dotdir-typescript" + (".exe" if target.startswith("win") else ""),
            "THIRD-PARTY-NOTICES.txt",
            "RUST-STD-NOTICES.html",
        ):
            (folder / name).write_text(target)
        subprocess.run(
            [
                sys.executable,
                Path(__file__).with_name("package-native-extension.py"),
                "--out",
                root,
                "--key",
                key,
                "--public",
                public,
                *inputs,
            ],
            check=True,
        )
        platform = target if len(inputs) == 1 else "universal"
        archive = next(root.glob("*-" + platform + ".dotdirext"))
        with ZipFile(archive) as z:
            assert "extension/package.json" not in z.namelist()
            source = Path(__file__).resolve().parents[1] / "extensions/marketplace/typescript"
            for asset in ("README.md", "icon.png"):
                assert z.read("extension/" + asset) == (source / asset).read_bytes()
            portable = z.read("extension/extension.yaml")
            assert yaml.safe_load(portable)["id"] == "dotdirfm.typescript"
            assert len(z.read("extension/extension.sig")) == 64
            assert f'TargetPlatform="{platform}"'.encode() in z.read(
                "extension.vsixmanifest"
            )
            for name, digest in yaml.safe_load(portable)["native"]["platforms"].items():
                path = f"extension/bin/{name}/dotdir-typescript" + (
                    ".exe" if name.startswith("win") else ""
                )
                assert hashlib.sha256(z.read(path)).hexdigest() == digest
                assert z.getinfo(path).external_attr >> 16 & 0o111
    print("Offline and universal package checks passed")
