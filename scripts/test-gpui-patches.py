"""Round-trip both real GPUI patches in an isolated Git repository."""

from pathlib import Path
import runpy
import subprocess
import sys
import tempfile

audit = runpy.run_path(str(Path(__file__).with_name("gpui-patches.py")))
kit, crate = map(Path, sys.argv[1:])
git = audit["git"]
trees = audit["REVIEWED"]
with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    git("init", "-q", cwd=root)
    git("config", "core.autocrlf", "false", cwd=root)
    audit["upstream"](root / "vendor", kit, crate)
    diff = audit["patch"](trees, kit, crate)
    subprocess.run(["git", "apply", "--whitespace=nowarn"], input=diff, cwd=root, check=True)
    git("add", "-f", "vendor", cwd=root)
    for package, expected in trees.items():
        actual = git("write-tree", f"--prefix=vendor/{package}/", cwd=root).decode().strip()
        if actual != expected:
            sys.exit(f"Failed to reconstruct {package} from its upstream baseline")
        print(package, actual, "reconstructed")
