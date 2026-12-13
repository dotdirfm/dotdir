"""Check the upstream npm release or prepare a local review without publishing."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess
import sys

source = Path(__file__).resolve().parents[1] / "extensions/marketplace/material-icons"
pin = source / "upstream.json"


def npm(*args):
    return subprocess.check_output(["npm", *args], cwd=source, text=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prepare", action="store_true", help="Update the reviewed import on a clean branch")
    args = parser.parse_args()
    current = json.loads(pin.read_bytes())
    meta = json.loads(npm("view", "material-icon-theme@latest", "version", "gitHead", "dist.integrity", "--json"))
    version = meta["version"]
    if not re.fullmatch(r"\d+\.\d+\.\d+", version) or not re.fullmatch(r"[a-f0-9]{40}", meta["gitHead"]):
        sys.exit("Expected a stable version with a Git commit")
    print(f"Material Icon Theme {current['version']} → {version}")
    if version == current["version"]:
        lock = json.loads((source / "package-lock.json").read_bytes())
        if (current["commit"] != meta["gitHead"] or
                lock["packages"]["node_modules/material-icon-theme"]["integrity"] != meta["dist.integrity"]):
            sys.exit("Published release identity changed")
        return
    if not args.prepare:
        print("Use --prepare in a clean checkout after reviewing the upstream diff")
        return
    if subprocess.check_output(["git", "status", "--porcelain", "--", "."], cwd=source):
        sys.exit("Commit or stash icon importer changes first")
    npm("install", "--ignore-scripts", "--save-exact", "--no-audit", "--no-fund", f"material-icon-theme@{version}")
    license_file = source / "node_modules/material-icon-theme/LICENSE"
    if sha256(license_file.read_bytes()).hexdigest() != current["licenseSHA256"]:
        sys.exit("License changed. Review the license before updating the importer.")
    current.update(version=version, commit=meta["gitHead"])
    pin.write_text(json.dumps(current, indent=2) + "\n")
    subprocess.run([sys.executable, Path(__file__).with_name("package-material-icons.py"),
                    "--update-review"], check=True)
    subprocess.run([sys.executable, Path(__file__).with_name("test-material-icons.py")], check=True)


if __name__ == "__main__":
    main()
