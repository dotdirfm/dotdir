"""Check the staged GPUI trees offline, or export their complete upstream diff."""

import argparse
import hashlib
import io
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]
KIT = "c77088781e9197e23392f66c0f1a9674868ec5b6"
COMPONENT = "gpui-component-0.11.0"
COMPONENT_SHA256 = "cdfec0424e4d9d78dcec4b4410e310b43ac1c4ef3efb971cfb63f5855754798b"
REVIEWED = {
    "gpui-base": "9f474ad91e28d6da4a44fc161195a056f0fe1ce3",
    "gpui-component": "bcfa27c649638e1c634f103561cf2f39a47957a1",
}


def git(*args, cwd=ROOT):
    return subprocess.check_output(["git", *args], cwd=cwd)


def export(source, destination, excluded=()):
    """Project an archive onto the same paths we ship, without extracting links."""
    with tarfile.open(fileobj=io.BytesIO(source)) as archive:
        for entry in archive:
            path = Path(entry.name)
            if entry.isdir() or path.parts[0] in excluded:
                continue
            if not entry.isfile() or path.is_absolute() or ".." in path.parts:
                raise ValueError(f"Unexpected archive entry {entry.name}")
            target = destination / path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(archive.extractfile(entry).read())


def upstream(folder, kit, crate):
    data = crate.read_bytes()
    if hashlib.sha256(data).hexdigest() != COMPONENT_SHA256:
        raise ValueError(f"Expected the published {COMPONENT}.crate")
    export(data, folder)
    component = folder / COMPONENT
    for name in (".cargo_vcs_info.json", "Cargo.lock", "Cargo.toml.orig"):
        (component / name).unlink()
    component.rename(folder / "gpui-component")
    export(
        git("archive", f"{KIT}:crates/base", cwd=kit),
        folder / "gpui-base",
        {"benches", "examples", "tests"},
    )


def patch(trees, kit, crate):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        upstream(root / "a/vendor", kit, crate)
        for package, tree in trees.items():
            export(git("archive", tree), root / "b/vendor" / package)
        diff = subprocess.run(
            [
                "git", "-c", "core.autocrlf=false", "diff", "--no-index",
                "--binary", "--no-prefix", "--no-ext-diff", "--no-color", "a", "b",
            ],
            cwd=root,
            stdout=subprocess.PIPE,
        )
        if diff.returncode not in (0, 1):
            diff.check_returncode()
        return diff.stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--diff", nargs=2, type=Path, metavar=("KIT_REPO", "COMPONENT_CRATE"),
        help="print a git-apply patch for the staged trees, even during review",
    )
    args = parser.parse_args()
    trees = {}
    for package in REVIEWED:
        path = f"vendor/{package}/"
        unstaged = git("diff", "--name-only", "--", path)
        untracked = git("ls-files", "-o", "--exclude-standard", "--", path)
        if unstaged or untracked:
            sys.exit(f"Unstaged files in {path}. Stage the changes to review them.")
        trees[package] = git("write-tree", f"--prefix={path}").decode().strip()

    if args.diff:
        sys.stdout.buffer.write(patch(trees, *args.diff))
        return
    for package, tree in trees.items():
        print(package, tree, "reviewed" if tree == REVIEWED[package] else "changed")
    if trees != REVIEWED:
        sys.exit("Review the upstream diff before updating REVIEWED. See vendor/README.md.")


if __name__ == "__main__":
    main()
