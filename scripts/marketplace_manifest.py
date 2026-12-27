"""Validate first-party source declarations and staged registry inputs."""
import argparse
import json
from pathlib import Path
import re
import tomllib
import zipfile

import yaml


def declaration(raw, name=None, *, staged=False):
    if len(raw) > 256 * 1024:
        raise ValueError("Oversized Marketplace declaration")
    m = yaml.safe_load(raw)
    if not isinstance(m, dict) or type(m.get("format")) is not int or type(m.get("api_version")) is not int or (m["format"], m["api_version"]) != (1, 1):
        raise ValueError("Expected format and API version 1")
    if not re.fullmatch(r"dotdirfm\.[a-z0-9-]+", str(m.get("id"))) or (name and m["id"] != f"dotdirfm.{name}"):
        raise ValueError(f"Unexpected Marketplace identity for {name}")
    if not re.fullmatch(r"\d+\.\d+\.\d+", str(m.get("version"))) or not isinstance(m.get("name"), str) or not m["name"].strip():
        raise ValueError(f"Invalid Marketplace name or version for {m['id']}")
    if m.get("runtime") == "native":
        native = m.get("native") or {}
        if native.get("protocol") != 1 or not native.get("capabilities") or "main" in m:
            raise ValueError("Invalid native provider")
        if "component" in native:
            if "platforms" in native or "dotdirfm.wasm-runtime" not in m.get("dependencies", {}):
                raise ValueError("Invalid shared runtime declaration")
            if staged and not re.fullmatch(r"[a-f0-9]{64}", str(native["component"].get("sha256"))):
                raise ValueError("Missing or invalid component digest")
        elif staged:
            hashes = native.get("platforms")
            if not isinstance(hashes, dict) or not hashes or not all(re.fullmatch(r"[a-fA-F0-9]{64}", str(v)) for v in hashes.values()):
                raise ValueError("Missing or invalid native hashes")
        elif "platforms" in native:
            raise ValueError("Platform hashes must be produced by signing")
    elif m.get("runtime") not in ("quickjs", "declarative", "node") or "native" in m:
        raise ValueError("Invalid Marketplace runtime")
    return m


def source(root):
    node = root / "package.json"
    if node.exists() and json.loads(node.read_bytes()).get("private") is not True:
        raise ValueError(f"Unexpected package.json in {root}")
    m = declaration((root / "extension.yaml").read_bytes(), root.name)
    if m["runtime"] == "native":
        if "component" not in m["native"] and tomllib.loads((root / "Cargo.toml").read_text())["package"]["version"] != m["version"]:
            raise ValueError(f"Update both versions for {root.name}")
        if not (root / "README.md").is_file():
            raise ValueError(f"Missing README for {root.name}")
    return m


def package(path):
    with zipfile.ZipFile(path) as archive:
        files = archive.namelist()
        key = "extension/extension.yaml"
        if files.count(key) != 1 or "extension/package.json" in files:
            raise ValueError("Expected exactly one DotDir YAML manifest")
        if archive.getinfo(key).file_size > 256 * 1024:
            raise ValueError("Oversized manifest")
        return declaration(archive.read(key), staged=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("paths", type=Path, nargs="+")
    for path in parser.parse_args().paths:
        print((source(path) if path.is_dir() else package(path))["id"])
