"""Package the locked irosashi grammar catalog without linking its assets."""
import argparse
import json
import yaml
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
    manifest = yaml.safe_load((folder / "extension.yaml").read_bytes())
    languages, scopes = set(), set()
    for entry in manifest["contributes"]["grammars"]:
        name, scope = entry["language"], entry["scopeName"]
        if name in languages or scope in scopes:
            raise ValueError(f"Duplicate grammar {name}: {scope}")
        languages.add(name)
        scopes.add(scope)
        path = Path(entry["path"])
        if path.is_absolute() or ".." in path.parts or path.suffix != ".json":
            raise ValueError(path)
        target = folder / path
        if not target.exists():
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(assets / path, target)
        grammar = json.loads(target.read_bytes())
        if grammar.get("scopeName") != scope:
            raise ValueError(f"Scope mismatch for {name}")
    packaged = {p.relative_to(folder).as_posix() for p in folder.rglob("*.json")}
    if packaged != {"provenance.lock.json", *(e["path"] for e in manifest["contributes"]["grammars"])}:
        raise ValueError("Unexpected grammar files")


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
            files = [p.relative_to(folder).as_posix() for p in folder.rglob("*")
                     if p.is_file() and p.name != "extension.yaml"]
            print(build(folder, args.out, files))
            if args.registry:
                for target in ("darwin-arm64", "linux-x64", "win32-x64"):
                    print(build(folder, args.out, files, target))
