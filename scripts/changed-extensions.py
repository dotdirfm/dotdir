"""List Marketplace version changes, including transitions between manifest formats."""
import json
from pathlib import Path
import subprocess
import sys

import yaml


def versions(files):
    result = {}
    for path, data in files:
        name = path.parent.name
        if path.suffix == ".yaml":
            manifest = yaml.safe_load(data)
            if manifest["id"] != f"dotdirfm.{name}":
                raise ValueError(f"Unexpected package identity in {path}")
        else:
            manifest = json.loads(data)
            # Marketplace directories may also contain a private Node package.json.
            if (manifest.get("publisher"), manifest.get("name")) != ("dotdirfm", name):
                continue
        if name in result:
            raise ValueError(f"Multiple manifests for {name}")
        result[name] = manifest["version"]
    return result


def at(ref):
    def git(*args):
        return subprocess.check_output(["git", *args])

    root = Path("extensions/marketplace")
    paths = git("ls-tree", "-r", "--name-only", ref, "--", str(root)).decode().splitlines()
    return versions((p, git("show", f"{ref}:{p}")) for p in map(Path, paths)
                    if p.parent.parent == root and p.name in ("package.json", "extension.yaml"))


if __name__ == "__main__":
    old = at(sys.argv[1])
    for name, version in at("HEAD").items():
        if old.get(name) != version:
            print(name)
