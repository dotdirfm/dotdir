"""Build one of the reviewed .dir projection packages deterministically."""
import argparse
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PACKAGES = {
    "template": ("examples/template-projection", ["project.js"]),
}


def build(name, destination):
    directory, files = PACKAGES[name]
    root = ROOT / directory
    from dotdir_package import build as package
    return package(root, destination, ["README.md", *files])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", choices=PACKAGES)
    parser.add_argument("--output", type=Path, default=ROOT / "dist")
    args = parser.parse_args()
    print(build(args.package, args.output))
