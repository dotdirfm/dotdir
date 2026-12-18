"""Generate an offline declarative icon package from a reviewed npm lockfile."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
from xml.etree import ElementTree

import yaml
from dotdir_package import build

SOURCE = Path(__file__).resolve().parents[1] / "extensions/marketplace/material-icons"
DEPENDENCY = SOURCE / "node_modules/material-icon-theme"
REVIEW = SOURCE / "review.json"
ELEMENTS = set("circle clipPath defs ellipse g linearGradient path radialGradient rect stop svg use".split())


def check_svg(raw):
    # This is a gate for changes to the pinned upstream corpus, not a general SVG loader.
    if len(raw) > 256 * 1024 or b"<!" in raw or b"<?" in raw:
        raise ValueError("Invalid SVG document")
    svg = ElementTree.fromstring(raw)
    if svg.tag != "{http://www.w3.org/2000/svg}svg":
        raise ValueError("Missing SVG root")
    for node in svg.iter():
        if node.tag.removeprefix("{http://www.w3.org/2000/svg}") not in ELEMENTS:
            raise ValueError(f"Unexpected SVG element {node.tag}")
        for key, value in node.attrib.items():
            name = key.split("}")[-1].lower()
            if name.startswith("on") or name in {"base", "src"}:
                raise ValueError(f"Unexpected attribute {key}")
            if name == "href" and not re.fullmatch(r"#[\w.-]+", value):
                raise ValueError("External reference")
            remaining = re.sub(r"url\(#[\w.-]+\)", "", value.lower())
            if re.search(r"url\s*\(|@import|javascript:|data:|\\\\|/\*", remaining):
                raise ValueError("Unexpected SVG resource")


def encoded(data):
    return (json.dumps(data, sort_keys=True, indent=2, ensure_ascii=False) + "\n").encode()


def stage(folder, update_review=False):
    upstream = json.loads((SOURCE / "upstream.json").read_bytes())
    lock = json.loads((SOURCE / "package-lock.json").read_bytes())
    dependency = lock["packages"]["node_modules/material-icon-theme"]
    license_text = (DEPENDENCY / "LICENSE").read_bytes()
    if (dependency["version"] != upstream["version"]
            or sha256(license_text).hexdigest() != upstream["licenseSHA256"]):
        raise ValueError("Review upstream version and license before generating")
    outputs = json.loads(subprocess.check_output(["node", "generate.mjs"], cwd=SOURCE))
    packs = outputs.pop("packs")
    variants = {**packs, "none": outputs.pop("none")}
    manifest = yaml.safe_load((SOURCE / "extension.yaml").read_bytes())
    if manifest["version"] != upstream["packageVersion"]:
        raise ValueError("Update the package version in both extension.yaml and upstream.json")
    folder.mkdir()
    (folder / "themes").mkdir()
    (folder / "icons").mkdir()
    assets, mappings = {}, {}
    for pack, theme in packs.items():
        name = "Material Icons"
        if pack != "default":
            name += " · " + pack.replace("_", " ").title()
        path = f"themes/{pack}.json"
        manifest["contributes"]["iconThemes"].append(
            dict(id=f"dotdir-material-{pack}", label=name, path=path))
        for icon in theme["iconDefinitions"].values():
            match = re.fullmatch(r"\./\.\./icons/([a-zA-Z0-9._+-]+\.svg)", icon["iconPath"])
            if not match:
                raise ValueError(f"Unexpected icon path {icon}")
            filename = match[1]
            if filename in assets:
                continue
            src = DEPENDENCY / "icons" / filename
            if src.is_symlink() or src.resolve().parent != (DEPENDENCY / "icons").resolve():
                raise ValueError(f"Escaped icon path {filename}")
            raw = src.read_bytes()
            check_svg(raw)
            assets[filename] = sha256(raw).hexdigest()
            (folder / "icons" / filename).write_bytes(raw)
        for group in (theme, theme["light"], theme["highContrast"]):
            for key, table in group.items():
                if key not in {"iconDefinitions", "light", "highContrast"} and isinstance(table, dict):
                    missing = set(table.values()) - theme["iconDefinitions"].keys()
                    if missing:
                        raise ValueError(f"Unresolved associations in {key}: {missing}")
        raw = encoded(theme)
        mappings[pack] = sha256(raw).hexdigest()
        # Keep upstream digests independent of DotDir settings. Store only changed keys.
        overrides = {}
        for name, target in variants.items():
            if name == "default":
                continue
            delta = {}
            for key in ("fileExtensions", "fileNames", "folderNames", "folderNamesExpanded", "languageIds"):
                old, new = theme[key], target[key]
                delta[key] = {k: new.get(k, "") for k in old.keys() | new.keys()
                              if old.get(k) != new.get(k)}
                if any(v and v not in theme["iconDefinitions"] for v in delta[key].values()):
                    raise ValueError(f"Unknown icon in {name} pack")
            overrides[name] = delta
        settings = dict(prefix="material-icon-theme", pack="angular" if pack == "default" else pack,
                        variants=overrides)
        (folder / path).write_bytes(encoded(dict(theme, customization=settings)))
    report = encoded(dict(**upstream, integrity=dependency["integrity"], assets=assets,
                          mappings=mappings, **outputs))
    if update_review:
        REVIEW.write_bytes(report)
    elif REVIEW.read_bytes() != report:
        raise ValueError("Icon assets, associations or settings changed. Review upstream first.")
    (folder / "extension.yaml").write_text(yaml.safe_dump(manifest, sort_keys=False, allow_unicode=True))
    (folder / "LICENSE.txt").write_bytes(license_text)
    (folder / "provenance.json").write_bytes(encoded(dict(**upstream, integrity=dependency["integrity"])))
    for bundle in SOURCE.glob("package.nls*.json"):
        shutil.copyfile(bundle, folder / bundle.name)
    for name in ("README.md", "icon.png", "NOTICE.txt", "LICENSE-APACHE.txt"):
        shutil.copyfile(SOURCE / name, folder / name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--stage", type=Path)
    mode.add_argument("--out", type=Path)
    mode.add_argument("--update-review", action="store_true")
    parser.add_argument("--registry", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        folder = args.stage or Path(tmp) / "material-icons"
        stage(folder, args.update_review)
        if args.out:
            assets = [p.relative_to(folder).as_posix() for p in folder.rglob("*")
                      if p.is_file() and p.name != "extension.yaml"]
            print(build(folder, args.out, assets))
            if args.registry:
                for target in ("darwin-arm64", "linux-x64", "win32-x64"):
                    print(build(folder, args.out, assets, target))
