"""Build the portable guest and its offline server. Never run with signing secrets."""
from collections import defaultdict
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parent
GUEST = ROOT / "guest"
SERVER = ROOT / "server"
EXPECTED = "3444b05348d4a19eb89ddf32df2a290ec974c6c0c1e31106a50a26bd9017d389"


def notices():
    texts = defaultdict(set)

    def add(label, path):
        text = path.read_text(encoding="utf-8-sig").strip()
        if not text:
            raise ValueError(f"Empty notice for {label}")
        texts[text].add(label)

    def licenses(label, directory, fallback=None):
        found = False
        for path in sorted(directory.iterdir()):
            if path.name.lower().startswith(("license", "copying", "notice", "thirdpartynotice")) and path.is_file():
                add(f"{label} / {path.name}", path)
                found |= path.name.lower().startswith(("license", "copying"))
        if not found:
            if not fallback:
                raise ValueError(f"Missing license for {label}")
            add(label, fallback)

    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1",
        "--filter-platform", "wasm32-wasip2",
    ], cwd=GUEST))
    for dep in metadata["packages"]:
        if dep["source"] is None:  # HTML itself ships its upstream LICENSE-APACHE.
            continue
        label = f"{dep['name']} {dep['version']} ({dep['license']})"
        apache = ROOT.parents[2] / "packaging/notices/Apache-2.0.txt" if "Apache-2.0" in dep["license"] else None
        licenses(label, Path(dep["manifest_path"]).parent, apache)

    # Some ESM directories have their own package.json with only a type field.
    packages = set()
    for source in json.loads((SERVER / "meta.json").read_text())["inputs"]:
        for directory in (SERVER / source).parents:
            if directory == SERVER:
                raise ValueError(f"No package for {source}")
            manifest = directory / "package.json"
            if manifest.exists() and "name" in json.loads(manifest.read_bytes()):
                packages.add(directory)
                break
    for directory in sorted(packages):
        dep = json.loads((directory / "package.json").read_bytes())
        label = f"{dep['name']} {dep['version']} ({dep['license']})"
        extra = SERVER / "l10n-LICENSE" if dep["name"] == "@vscode/l10n" else None
        licenses(label, directory, extra)
    return "\n\n".join("\n".join(sorted(labels)) + "\n\n" + text for text, labels in sorted(texts.items()))


def build():
    if hashlib.sha256((GUEST / "src/lib.rs").read_bytes()).hexdigest() != EXPECTED:
        raise ValueError("Unexpected upstream HTML guest")
    subprocess.run(["cargo", "build", "--release", "--locked", "--target", "wasm32-wasip2",
                    "--target-dir", "target"], cwd=GUEST, check=True)
    subprocess.run(["npm.cmd" if sys.platform == "win32" else "npm", "ci", "--ignore-scripts",
                    "--no-fund", "--no-audit"], cwd=SERVER, check=True)
    subprocess.run(["node", "build.mjs"], cwd=SERVER, check=True)
    subprocess.run([sys.executable, "smoke.py"], cwd=SERVER, check=True)
    shutil.copyfile(GUEST / "target/wasm32-wasip2/release/zed_html.wasm", ROOT / "extension.wasm")
    shutil.copyfile(SERVER / "server.cjs", ROOT / "server.cjs")
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    shutil.copyfile(sysroot / "share/doc/rust/COPYRIGHT-library.html", ROOT / "LICENSE-RUST.html")
    (ROOT / "LICENSE-DEPENDENCIES.txt").write_text(notices(), encoding="utf-8")


if __name__ == "__main__":
    build()
