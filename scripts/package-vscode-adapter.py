"""Build a publisher-signed VS Code Compatibility package without running Node."""
import argparse
import hashlib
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
        subprocess.run([tool, stage], cwd=source, check=True)
        portable = (stage / "extension.yaml").read_bytes()
        declaration = yaml.safe_load(portable)
        program = stage / "adapter.mjs"
        digest = hashlib.sha256(program.read_bytes()).hexdigest()
        for target in targets:
            raw = yaml.safe_dump(dict(declaration, adapter={"sha256": digest, "platform": target})).encode()
            payload, signature = stage / "payload", stage / "signature"
            payload.write_bytes(DOMAIN + b"yaml\0" + raw)
            subprocess.run(["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", key,
                            "-in", payload, "-out", signature], check=True)
            sig = signature.read_bytes()
            if len(sig) != 64:
                raise ValueError("Expected an Ed25519 signature")
            print(write_archive(out, target, raw,
                                {"adapter.mjs": program,
                                 "README.md": source / "extensions/marketplace/vscode-adapter/README.md"},
                                sig))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--key", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--target", action="append", choices=TARGETS)
    args = parser.parse_args()
    build(args.key, args.out, args.target or ["universal"])
