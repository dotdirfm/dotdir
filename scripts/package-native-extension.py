"""Sign one or more platform builds. The signing key never enters the VSIX."""

import argparse
import hashlib
import json
import yaml
from pathlib import Path, PurePosixPath
import re
import subprocess
import tempfile
import tomllib
from dotdir_package import write_archive

ROOT = Path(__file__).resolve().parents[1]

DOMAIN = b"dotdir.native.package.v1\0"


def build(inputs, destination, key, public, name="typescript"):
    if not re.fullmatch(r"[a-z0-9-]+", name):
        raise ValueError(f"Invalid extension name: {name}")
    SOURCE = ROOT / "extensions" / "marketplace" / name
    declaration = SOURCE / "extension.yaml"
    if declaration.exists():
        m = yaml.safe_load(declaration.read_bytes())
        if (m["format"], m["api_version"], m["id"], m["runtime"]) != (1, 1, f"dotdirfm.{name}", "native"):
            raise ValueError("Invalid native declaration")
        manifest = dict(publisher="dotdirfm", name=name, displayName=m["name"], version=m["version"],
                        description=m.get("description"), engines={"vscode": "^1.90.0"},
                        dotdirNative=m["native"], contributes=m.get("contributes", {}),
                        dotdirDependencies=m.get("dependencies", {}))
    else:
        manifest = json.loads((SOURCE / "package.json").read_bytes())
    if manifest["publisher"] != "dotdirfm" or manifest["name"] != name or manifest["dotdirNative"]["protocol"] != 1:
        raise ValueError(f"Invalid Marketplace manifest for {name}")
    version = manifest["version"]
    if (
        version
        != tomllib.loads((SOURCE / "Cargo.toml").read_text())["package"]["version"]
    ):
        raise ValueError(f"Update both package versions for {name}")
    platforms = {}
    files = {"README.md": SOURCE / "README.md"}
    if (SOURCE / "icon.png").is_file():
        files["icon.png"] = SOURCE / "icon.png"
    assets = list(manifest["dotdirNative"].get("assets", []))
    assets.extend(grammar["path"] for grammar in manifest.get("contributes", {}).get("grammars", []))
    rules = manifest.get("contributes", {}).get("treeSitterGrammars", [])
    queries = {rule[key] for rule in rules for key in ("highlights", "injections", "locals") if key in rule}
    assets.extend(sorted(queries))
    for license_file in SOURCE.glob("LICENSE*"):
        if license_file.is_file():
            assets.append(license_file.name)
    for asset in assets:
        path = PurePosixPath(asset)
        source = (SOURCE / path).resolve()
        if path.is_absolute() or ".." in path.parts or not source.is_relative_to(SOURCE.resolve()) or not source.is_file():
            raise ValueError(f"Invalid extension asset {asset}")
        if path.parts[0] == "bin" or path.as_posix() in {"package.json", "package.sig", "extension.sig", "extension.json", "extension.yaml"}:
            raise ValueError(f"Reserved extension asset path {asset}")
        files[path.as_posix()] = source
    for folder in inputs:
        target = folder.name
        if (
            target
            not in {
                "darwin-arm64",
                "darwin-x64",
                "win32-x64",
                "win32-arm64",
                "linux-x64",
                "linux-arm64",
            }
            or target in platforms
        ):
            raise ValueError(f"Invalid or duplicate platform {target}")
        binary = "dotdir-" + name + (".exe" if target.startswith("win32") else "")
        if rules:
            binary = {"darwin": "libdotdir_tree_sitter.dylib", "linux": "libdotdir_tree_sitter.so",
                      "win32": "dotdir_tree_sitter.dll"}[target.split("-")[0]]
        for asset in [binary, "THIRD-PARTY-NOTICES.txt", "RUST-STD-NOTICES.html"]:
            files[f"bin/{target}/{asset}"] = folder / asset
        with (folder / binary).open("rb") as stream:
            platforms[target] = hashlib.file_digest(stream, "sha256").hexdigest()
    manifest["dotdirNative"]["platforms"] = platforms
    if not platforms:
        raise ValueError("At least one platform is required")
    if rules:
        manifest["dotdirNative"]["queries"] = {p: hashlib.sha256(files[p].read_bytes()).hexdigest() for p in queries}
    portable = yaml.safe_dump({
        "format": 1,
        "api_version": 1,
        "id": f"dotdirfm.{name}",
        "name": manifest["displayName"],
        "version": version,
        "description": manifest.get("description"),
        "runtime": "native",
        "native": manifest["dotdirNative"],
        "dependencies": manifest.get("dotdirDependencies", {}),
        "contributes": manifest.get("contributes", {}),
    }, sort_keys=True).encode()
    with tempfile.TemporaryDirectory() as tmp:
        data, signature = Path(tmp) / "payload", Path(tmp) / "signature"
        data.write_bytes(DOMAIN + b"yaml\0" + portable)
        subprocess.run(
            [
                "openssl",
                "pkeyutl",
                "-sign",
                "-rawin",
                "-inkey",
                key,
                "-in",
                data,
                "-out",
                signature,
            ],
            check=True,
        )
        subprocess.run(
            [
                "openssl",
                "pkeyutl",
                "-verify",
                "-rawin",
                "-pubin",
                "-inkey",
                public,
                "-in",
                data,
                "-sigfile",
                signature,
            ],
            check=True,
        )
        sig = signature.read_bytes()
    target = next(iter(platforms)) if len(platforms) == 1 else "universal"
    return write_archive(destination, target, portable, files, sig)


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("inputs", nargs="+", type=Path)
    p.add_argument("--out", type=Path, default=ROOT / "dist")
    p.add_argument("--key", type=Path, required=True)
    p.add_argument("--public", type=Path, default=ROOT / "scripts/update-public.pem")
    p.add_argument("--provider", default="typescript", help="Package directory in extensions/marketplace")
    a = p.parse_args()
    print(build(a.inputs, a.out, a.key, a.public, a.provider))
