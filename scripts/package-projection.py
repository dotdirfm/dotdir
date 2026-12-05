"""Build one of the reviewed .dir projection VSIX packages deterministically."""
import argparse
import json
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

ROOT = Path(__file__).resolve().parents[1]
PACKAGES = {
    "astro": ("extensions/astro", ["LICENSE.txt", "syntaxes/astro.tmLanguage.json"]),
    "template": ("examples/template-projection", ["project.js"]),
}


def build(name, destination):
    directory, files = PACKAGES[name]
    root = ROOT / directory
    package = json.loads((root / "package.json").read_text())
    manifest = ET.Element("PackageManifest", Version="2.0.0",
                          xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011")
    metadata = ET.SubElement(manifest, "Metadata")
    ET.SubElement(metadata, "Identity", Id=package["name"], Publisher=package["publisher"],
                  Version=package["version"], TargetPlatform="universal", Language="en-US")
    ET.SubElement(metadata, "DisplayName").text = package["displayName"]
    ET.SubElement(metadata, "Description").text = package.get("description", package["displayName"])
    ET.SubElement(ET.SubElement(manifest, "Installation"), "InstallationTarget",
                  Id="Microsoft.VisualStudio.Code")
    ET.SubElement(ET.SubElement(manifest, "Assets"), "Asset",
                  Type="Microsoft.VisualStudio.Code.Manifest", Path="extension/package.json")
    types = ET.Element("Types", xmlns="http://schemas.openxmlformats.org/package/2006/content-types")
    for ext, mime in {"json": "application/json", "md": "text/markdown", "txt": "text/plain",
                      "js": "text/javascript", "vsixmanifest": "text/xml"}.items():
        ET.SubElement(types, "Default", Extension=ext, ContentType=mime)
    destination.mkdir(parents=True, exist_ok=True)
    path = destination / f"{package['publisher']}.{package['name']}-{package['version']}.vsix"
    with ZipFile(path, "w") as archive:
        archive.writestr(ZipInfo("extension.vsixmanifest"), ET.tostring(manifest), ZIP_DEFLATED)
        archive.writestr(ZipInfo("[Content_Types].xml"), ET.tostring(types), ZIP_DEFLATED)
        for file in ["package.json", "README.md", *files]:
            archive.writestr(ZipInfo("extension/" + file), (root / file).read_bytes(), ZIP_DEFLATED)
    return path


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", choices=PACKAGES)
    parser.add_argument("--output", type=Path, default=ROOT / "dist")
    args = parser.parse_args()
    print(build(args.package, args.output))
