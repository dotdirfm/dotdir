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


def release(version):
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        raise ValueError("Expected a stable upstream release")
    return tuple(map(int, version.split(".")))


def review_body(before, after):
    if before["licenseSHA256"] != after["licenseSHA256"]:
        raise ValueError("Upstream license changed")
    summary = []
    for key in ("assets", "mappings", "settings"):
        old, new = before[key], after[key]
        changed = sum(old[k] != new[k] for k in old.keys() & new.keys())
        summary.append(f"| {key} | {len(new.keys() - old.keys())} | {changed} | {len(old.keys() - new.keys())} |")
    return "\n".join([
        "Refs #385. Review the [upstream changes]"
        f"({before['repository']}/compare/{before['commit']}...{after['commit']}).",
        "", "| Inventory | Added | Changed | Removed |", "| --- | ---: | ---: | ---: |",
        *summary, "", f"MIT license SHA-256 unchanged at `{before['licenseSHA256']}`.",
        "Check the lockfile, artwork rights, commands and settings in review.json before merging.",
        f"The DotDir package version stays at {before['packageVersion']}. This PR does not publish.",
    ])


def start_review(version):
    branch = f"codex/material-icons-{version}"
    def git(*args):
        return subprocess.check_output(["git", *args], cwd=source, text=True).strip()
    if git("status", "--porcelain") or git("branch", "--show-current") != "main":
        sys.exit("Start --open-pr on a clean main branch")
    git("fetch", "origin", "main")
    if git("rev-parse", "HEAD") != git("rev-parse", "FETCH_HEAD"):
        sys.exit("Update main before opening an icon review")
    git("switch", "-c", branch)
    return branch


def submit_review(branch, before, after):
    body = review_body(before, after)
    title = f"Review Material Icon Theme {after['version']}"
    files = ["package.json", "package-lock.json", "upstream.json", "review.json"]
    subprocess.run(["git", "commit", "--only", "-m", title, "--", *files], cwd=source, check=True)
    subprocess.run(["git", "push", "-u", "origin", f"HEAD:refs/heads/{branch}"], cwd=source, check=True)
    subprocess.run(["gh", "pr", "create", "--draft", "--base", "main", "--head", branch,
                    "--title", title, "--body-file", "-"], cwd=source, input=body, text=True, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--open-pr", action="store_true", help="Prepare and submit a draft update from clean main")
    mode.add_argument("--prepare", action="store_true", help="Update the reviewed import on a clean branch")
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
    if release(version) < release(current["version"]):
        sys.exit("Refusing to downgrade the reviewed upstream release")
    if not (args.prepare or args.open_pr):
        print("Use --prepare in a clean checkout after reviewing the upstream diff")
        return
    if subprocess.check_output(["git", "status", "--porcelain", "--", "."], cwd=source):
        sys.exit("Commit or stash icon importer changes first")
    before = json.loads((source / "review.json").read_bytes())
    branch = start_review(version) if args.open_pr else None
    npm("install", "--ignore-scripts", "--save-exact", "--no-audit", "--no-fund", f"material-icon-theme@{version}")
    dependency = json.loads((source / "package-lock.json").read_bytes())["packages"]["node_modules/material-icon-theme"]
    if dependency["version"] != version or dependency["integrity"] != meta["dist.integrity"]:
        sys.exit("Installed version or integrity does not match the reviewed release")
    license_file = source / "node_modules/material-icon-theme/LICENSE"
    if sha256(license_file.read_bytes()).hexdigest() != current["licenseSHA256"]:
        sys.exit("License changed. Review the license before updating the importer.")
    current.update(version=version, commit=meta["gitHead"])
    pin.write_text(json.dumps(current, indent=2) + "\n")
    subprocess.run([sys.executable, Path(__file__).with_name("package-material-icons.py"),
                    "--update-review"], check=True)
    subprocess.run([sys.executable, Path(__file__).with_name("test-material-icons.py")], check=True)
    if branch:
        submit_review(branch, before, json.loads((source / "review.json").read_bytes()))


if __name__ == "__main__":
    main()
