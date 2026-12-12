"""List changed YAML Marketplace versions, ignoring private Node metadata."""
from pathlib import Path
import subprocess
import sys
from marketplace_manifest import declaration


def at(ref):
    def git(*args):
        return subprocess.check_output(["git", *args])

    root = Path("extensions/marketplace")
    paths = git("ls-tree", "-r", "--name-only", ref, "--", str(root)).decode().splitlines()
    result = {}
    for p in map(Path, paths):
        if p.parent.parent == root and p.name == "extension.yaml":
            name = p.parent.name
            result[name] = declaration(git("show", f"{ref}:{p}"), name)["version"]
    return result


if __name__ == "__main__":
    old = at(sys.argv[1])
    for name, version in at("HEAD").items():
        if old.get(name) != version:
            print(name)
