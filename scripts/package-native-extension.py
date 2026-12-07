"""Sign one or more platform builds. The signing key never enters the VSIX."""

import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import re
import subprocess
import tempfile
import tomllib
from xml.etree import ElementTree as ET
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED

ROOT = Path(__file__).resolve().parents[1]

DOMAIN = b"dotdir.native.package.v1\0"


def build(inputs, destination, key, public, name="typescript"):
    if not re.fullmatch(r"[a-z0-9-]+", name):
        raise ValueError(f"Invalid extension name: {name}")
    SOURCE = ROOT / "extensions" / "marketplace" / name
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
    assets = list(manifest["dotdirNative"].get("assets", []))
    assets.extend(grammar["path"] for grammar in manifest.get("contributes", {}).get("grammars", []))
    for license_file in SOURCE.glob("LICENSE*"):
        if license_file.is_file():
            assets.append(license_file.name)
    for asset in assets:
        path = PurePosixPath(asset)
        source = (SOURCE / path).resolve()
        if path.is_absolute() or ".." in path.parts or not source.is_relative_to(SOURCE.resolve()) or not source.is_file():
            raise ValueError(f"Invalid extension asset {asset}")
        if path.parts[0] == "bin" or path.as_posix() in {"package.json", "package.sig", "extension.json"}:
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
        for asset in [binary, "THIRD-PARTY-NOTICES.txt", "RUST-STD-NOTICES.html"]:
            files[f"bin/{target}/{asset}"] = folder / asset
        with (folder / binary).open("rb") as stream:
            platforms[target] = hashlib.file_digest(stream, "sha256").hexdigest()
    manifest["dotdirNative"]["platforms"] = platforms
    if not platforms:
        raise ValueError("At least one platform is required")
    portable = json.dumps({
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
    manifest["dotdirManifestSha256"] = hashlib.sha256(portable).hexdigest()
    raw = json.dumps(manifest, sort_keys=True).encode()
    with tempfile.TemporaryDirectory() as tmp:
        data, signature = Path(tmp) / "payload", Path(tmp) / "signature"
        data.write_bytes(DOMAIN + raw)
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
    xml = ET.Element(
        "PackageManifest",
        Version="2.0.0",
        xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011",
    )
    meta = ET.SubElement(xml, "Metadata")
    ET.SubElement(
        meta,
        "Identity",
        Publisher="dotdirfm",
        Id=name,
        Version=version,
        TargetPlatform=target,
        Language="en-US",
    )
    ET.SubElement(meta, "DisplayName").text = manifest["displayName"]
    ET.SubElement(
        ET.SubElement(xml, "Installation"),
        "InstallationTarget",
        Id="Microsoft.VisualStudio.Code",
    )
    ET.SubElement(
        ET.SubElement(xml, "Assets"),
        "Asset",
        Type="Microsoft.VisualStudio.Code.Manifest",
        Path="extension/package.json",
    )
    types = ET.Element(
        "Types", xmlns="http://schemas.openxmlformats.org/package/2006/content-types"
    )
    for ext in ["vsixmanifest", "json", "md", "txt", "html", "sig", "exe"]:
        ET.SubElement(
            types, "Default", Extension=ext, ContentType="application/octet-stream"
        )
    destination.mkdir(parents=True, exist_ok=True)
    out = destination / f"dotdirfm.{name}-{version}-{target}.dotdirext"
    with ZipFile(out, "w", ZIP_DEFLATED) as z:
        for name, content in [
            ("extension.vsixmanifest", ET.tostring(xml)),
            ("[Content_Types].xml", ET.tostring(types)),
            ("extension/extension.json", portable),
            ("extension/package.json", raw),
            ("extension/package.sig", sig),
        ]:
            z.writestr(ZipInfo(name), content, ZIP_DEFLATED)
        for name, path in sorted(files.items()):
            info = ZipInfo("extension/" + name)
            info.create_system = 3
            info.external_attr = (
                0o100755 if path.name.startswith("dotdir-") else 0o100644
            ) << 16
            z.writestr(info, path.read_bytes(), ZIP_DEFLATED)
    return out


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("inputs", nargs="+", type=Path)
    p.add_argument("--out", type=Path, default=ROOT / "dist")
    p.add_argument("--key", type=Path, required=True)
    p.add_argument("--public", type=Path, default=ROOT / "scripts/update-public.pem")
    p.add_argument("--provider", default="typescript", help="Package directory in extensions/marketplace")
    a = p.parse_args()
    print(build(a.inputs, a.out, a.key, a.public, a.provider))
