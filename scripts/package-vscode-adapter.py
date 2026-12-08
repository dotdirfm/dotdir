"""Build a publisher-signed VS Code Compatibility package without running Node."""
import argparse
import hashlib
import json
import yaml
from pathlib import Path
import subprocess
import tempfile
import sys

from dotdir_package import write_archive

ROOT = Path(__file__).resolve().parents[1]
DOMAIN = b"dotdir.vscode.adapter.v1\0"
TARGETS = ["universal", *[f"{os}-{arch}" for os in ("darwin", "linux", "win32")
                          for arch in ("arm64", "x64")]]


def build(key, out, targets, *, source=ROOT):
    with tempfile.TemporaryDirectory() as tmp:
        stage = Path(tmp)
        tool = stage / ("stage.exe" if sys.platform == "win32" else "stage")
        subprocess.run(["rustc", "--edition=2024", source / "scripts/stage-vscode-adapter.rs",
                        "-o", tool], check=True)
        subprocess.run([tool, stage], check=True)
        portable = (stage / "extension.yaml").read_bytes()
        declaration = yaml.safe_load(portable)
        program = stage / "adapter.mjs"
        publisher, name = declaration["id"].split(".")
        digest = hashlib.sha256(program.read_bytes()).hexdigest()
        for target in targets:
            manifest = dict(publisher=publisher, name=name, displayName=declaration["name"],
                            description=declaration["description"], version=declaration["version"],
                            engines={"vscode": "^1.90.0"}, contributes=declaration["contributes"],
                            dotdirManifestSha256=hashlib.sha256(portable).hexdigest(),
                            dotdirAdapter={"sha256": digest, "platform": target})
            raw = json.dumps(manifest, sort_keys=True).encode()
            payload, signature = stage / "payload", stage / "signature"
            payload.write_bytes(DOMAIN + raw)
            subprocess.run(["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", key,
                            "-in", payload, "-out", signature], check=True)
            sig = signature.read_bytes()
            if len(sig) != 64:
                raise ValueError("Expected an Ed25519 signature")
            print(write_archive(out, target, manifest, portable, raw,
                                {"adapter.mjs": program,
                                 "README.md": source / "extensions/embedded/vscode-adapter/README.md"},
                                sig))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--key", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--target", action="append", choices=TARGETS)
    args = parser.parse_args()
    build(args.key, args.out, args.target or ["universal"])
