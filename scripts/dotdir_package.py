"""Pack an explicit list of declarative or QuickJS assets. Never glob a source tree."""
import argparse
import hashlib
import json
import yaml
from pathlib import Path, PurePosixPath
import re
from xml.etree import ElementTree as ET
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED


def write_archive(destination, target, manifest, portable, raw, files, sig=None):
    publisher, name, version = (manifest[k] for k in ("publisher", "name", "version"))
    xml = ET.Element(
        "PackageManifest",
        Version="2.0.0",
        xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011",
    )
    meta = ET.SubElement(xml, "Metadata")
    ET.SubElement(
        meta,
        "Identity",
        Publisher=publisher,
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
    for ext in ["vsixmanifest", "yaml", "json", "md", "txt", "html", "sig", "exe"]:
        ET.SubElement(
            types, "Default", Extension=ext, ContentType="application/octet-stream"
        )
    destination.mkdir(parents=True, exist_ok=True)
    out = destination / f"{publisher}.{name}-{version}-{target}.dotdirext"
    with ZipFile(out, "w", ZIP_DEFLATED) as z:
        for name, content in [
            ("extension.vsixmanifest", ET.tostring(xml)),
            ("[Content_Types].xml", ET.tostring(types)),
            ("extension/extension.yaml", portable),
            ("extension/package.json", raw),
            *([("extension/package.sig", sig)] if sig is not None else []),
        ]:
            z.writestr(ZipInfo(name), content, ZIP_DEFLATED)
        for name, path in sorted(files.items()):
            info = ZipInfo("extension/" + name)
            info.create_system = 3
            info.external_attr = (
                0o100755 if sig is not None and path.name.startswith("dotdir-") else 0o100644
            ) << 16
            z.writestr(info, path.read_bytes(), ZIP_DEFLATED)
    return out


def build(source, destination, assets, target="universal"):
    portable = (source / "extension.yaml").read_bytes()
    m = yaml.safe_load(portable)
    if m.get("format") != 1 or m.get("api_version") != 1 or m.get("runtime") not in ("quickjs", "declarative"):
        raise ValueError("Expected a format 1 declarative or QuickJS extension")
    if not re.fullmatch(r"[a-z0-9_-]+[.][a-z0-9_-]+", m["id"]) or not re.fullmatch(r"[0-9A-Za-z.+-]+", m["version"]):
        raise ValueError("Invalid package identity")
    publisher, name = m["id"].split(".")
    manifest = {
        "publisher": publisher, "name": name, "displayName": m["name"],
        "version": m["version"], "description": m.get("description"),
        "engines": {"vscode": "^1.90.0"},
        "dotdirManifestSha256": hashlib.sha256(portable).hexdigest(),
        "dotdirDependencies": m.get("dependencies", {}),
        "contributes": m.get("contributes", {}),
    }
    files = {}
    if m["runtime"] == "quickjs":
        manifest["dotdirQuickJs"] = m["main"]
        assets = [m["main"], *assets]
    elif "main" in m:
        raise ValueError("Declarative extensions cannot specify main")
    reserved = {"extension.yaml", "extension.json", "package.json", "package.sig"}
    for asset in assets:
        path = PurePosixPath(asset)
        file = (source / path).resolve(strict=True)
        if (path.is_absolute() or ".." in path.parts or chr(92) in asset or ":" in asset
                or not file.is_relative_to(source.resolve()) or not file.is_file()
                or path.as_posix().casefold() in reserved):
            raise ValueError(f"Invalid package asset {asset}")
        reserved.add(path.as_posix().casefold())
        files[path.as_posix()] = file
    return write_archive(destination, target, manifest, portable,
                         json.dumps(manifest, sort_keys=True).encode(), files)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("assets", nargs="*")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    print(build(args.source, args.out, args.assets))
