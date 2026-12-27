"""Sign one or more platform builds. The signing key never enters the VSIX."""

import argparse
import hashlib
import re
import subprocess
import tempfile
from pathlib import Path, PurePosixPath

import yaml
from dotdir_package import write_archive
from marketplace_manifest import source as source_manifest

ROOT = Path(__file__).resolve().parents[1]

DOMAIN = b"dotdir.native.package.v1\0"


def build(inputs, destination, key, public, name="typescript", *, target=None):
    if not re.fullmatch(r"[a-z0-9-]+", name):
        raise ValueError(f"Invalid extension name: {name}")
    SOURCE = ROOT / "extensions" / "marketplace" / name
    m = source_manifest(SOURCE)
    if m["runtime"] != "native":
        raise ValueError("Expected a native provider")
    platforms = {}
    files = {"README.md": SOURCE / "README.md"}
    if (SOURCE / "icon.png").is_file():
        files["icon.png"] = SOURCE / "icon.png"
    assets = list(m["native"].get("assets", []))
    assets.extend(grammar["path"] for grammar in m.get("contributes", {}).get("grammars", []))
    rules = m.get("contributes", {}).get("treeSitterGrammars", [])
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
    if "component" in m["native"]:
        if inputs or "dotdirfm.wasm-runtime" not in m.get("dependencies", {}):
            raise ValueError("Portable components require the shared runtime and no platform binaries")
        component = m["native"]["component"]
        if component.get("world") not in {"dotdir@1.0.0", "zed@0.7.0"}:
            raise ValueError("Unsupported component world")
        wasm = SOURCE / "extension.wasm"
        if wasm.is_symlink() or not wasm.is_file() or wasm.stat().st_size > 16 * 1024 * 1024:
            raise ValueError("Invalid extension.wasm")
        data = wasm.read_bytes()
        if not data.startswith(b"\0asm\x0d\0\x01\0"):
            raise ValueError("Expected a WebAssembly component")
        component["sha256"] = hashlib.sha256(data).hexdigest()
        files["extension.wasm"] = wasm
        tool = component.get("server", {}).get("tool")
        if tool is not None:
            script = SOURCE / "server.cjs"
            if (not tool.get("node") or script.is_symlink() or not script.is_file()
                    or not 0 < script.stat().st_size <= 16 * 1024 * 1024):
                raise ValueError("Invalid bundled server.cjs or missing Node requirement")
            tool["sha256"] = hashlib.sha256(script.read_bytes()).hexdigest()
            files["server.cjs"] = script
            if "helpers" in tool:
                helpers = tool["helpers"]
                if not isinstance(helpers, list) or not 1 <= len(helpers) <= 8:
                    raise ValueError("Expected one to eight language server helpers")
                hashes = {}
                for helper in helpers:
                    if not re.fullmatch(r"[a-zA-Z0-9._-]+-helper\.js", helper) or helper in hashes:
                        raise ValueError("Invalid language server helper filename")
                    path = SOURCE / helper
                    if path.is_symlink() or not path.is_file() or not 0 < path.stat().st_size <= 2 << 20:
                        raise ValueError(f"Invalid language server helper {helper}")
                    hashes[helper] = hashlib.sha256(path.read_bytes()).hexdigest()
                    files[helper] = path
                tool["helpers"] = hashes
    elif target:
        raise ValueError("Target overrides are only supported for components")
    delivery_target = target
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
    if platforms:
        m["native"]["platforms"] = platforms
    elif "component" not in m["native"]:
        raise ValueError("At least one platform is required")
    if rules:
        m["native"]["queries"] = {p: hashlib.sha256(files[p].read_bytes()).hexdigest() for p in queries}
    portable = yaml.safe_dump(m, sort_keys=True).encode()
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
    target = delivery_target or (next(iter(platforms)) if len(platforms) == 1 else "universal")
    return write_archive(destination, target, portable, files, sig)


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("inputs", nargs="*", type=Path)
    p.add_argument("--out", type=Path, default=ROOT / "dist")
    p.add_argument("--key", type=Path, required=True)
    p.add_argument("--public", type=Path, default=ROOT / "scripts/update-public.pem")
    p.add_argument("--provider", default="typescript", help="Package directory in extensions/marketplace")
    p.add_argument("--target", choices=["darwin-arm64", "linux-x64", "win32-x64", "universal"])
    a = p.parse_args()
    print(build(a.inputs, a.out, a.key, a.public, a.provider, target=a.target))
