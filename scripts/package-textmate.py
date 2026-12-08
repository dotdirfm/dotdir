"""Package the locked irosashi grammar catalog without linking its assets."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def stage(folder):
    host = subprocess.check_output(["rustc", "-vV"], text=True).split("host: ")[1].splitlines()[0]
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", host], cwd=ROOT))
    crate, = [Path(p["manifest_path"]).parent for p in metadata["packages"] if p["name"] == "irosashi"]
    assets = crate / "assets"
    shutil.copytree(ROOT / "extensions/marketplace/textmate", folder)
    shutil.copy(assets / "provenance.lock.json", folder)
    index = assets / "grammars/index.json"
    names = json.loads(index.read_bytes())["grammars"]
    (folder / "grammars").mkdir()
    for name in ["index", *names]:
        if "/" in name or chr(92) in name or ":" in name:
            raise ValueError(name)
        shutil.copy(index.parent / (name + ".json"), folder / "grammars")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    dest = parser.add_mutually_exclusive_group(required=True)
    dest.add_argument("--out", type=Path)
    dest.add_argument("--stage", type=Path)
    parser.add_argument("--registry", action="store_true", help="Also emit the three platform envelopes required by the registry mirror")
    args = parser.parse_args()
    if args.stage:
        stage(args.stage)
    else:
        from dotdir_package import build
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / "textmate"
            stage(folder)
            import yaml
            declared = yaml.safe_load((folder / "extension.yaml").read_bytes())["contributes"]["textMateLanguages"]
            if declared != json.loads((folder / "grammars/index.json").read_bytes())["grammars"]:
                raise ValueError("Update textMateLanguages to match the locked grammar index")
            files = [p.relative_to(folder).as_posix() for p in folder.rglob("*")
                     if p.is_file() and p.name != "extension.yaml"]
            print(build(folder, args.out, files))
            if args.registry:
                for target in ("darwin-arm64", "linux-x64", "win32-x64"):
                    print(build(folder, args.out, files, target))
