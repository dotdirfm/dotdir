"""Opt-in real component interop. Run from the checkout with wasm32-wasip2 installed."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[1]
HTML = ROOT / "extensions/marketplace/html/guest"
EXPECTED = "3444b05348d4a19eb89ddf32df2a290ec974c6c0c1e31106a50a26bd9017d389"


def run(*args, **kwargs):
    subprocess.run(args, cwd=ROOT, check=True, **kwargs)


def main():
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        data = (HTML / "src/lib.rs").read_bytes()
        if hashlib.sha256(data).hexdigest() != EXPECTED:
            raise ValueError("Unexpected Zed HTML source")
        shutil.copytree(ROOT / "crates/dotdir-wasm/tests/example", base / "example",
                        ignore=shutil.ignore_patterns("target"))
        for guest in (base / "example", HTML, ROOT / "crates/dotdir-wasm/tests/zed-grants"):
            run("cargo", "build", "--release", "--target", "wasm32-wasip2",
                "--target-dir", base / "out", "--manifest-path", guest / "Cargo.toml",
                *(["--locked"] if guest.parent != base else []))
        run("cargo", "build", "--locked", "-p", "dotdir-wasm-runtime")
        metadata = subprocess.check_output(
            ["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=ROOT)
        binary = "dotdir-wasm-runtime.exe" if os.name == "nt" else "dotdir-wasm-runtime"
        guests = base / "out/wasm32-wasip2/release"
        env = dict(os.environ,
                   DOTDIR_TEST_WORKER=str(Path(json.loads(metadata)["target_directory"]) / "debug" / binary),
                   DOTDIR_TEST_DOTDIR_COMPONENT=str(guests / "dotdir_component_example.wasm"),
                   DOTDIR_TEST_ZED_GRANTS=str(guests / "dotdir_zed_grants.wasm"),
                   DOTDIR_TEST_ZED_COMPONENT=str(guests / "zed_html.wasm"))
        run("cargo", "test", "--locked", "-p", "dotdir-wasm", "--features", "components",
            "--test", "components", "--", "--include-ignored", env=env)
        run("cargo", "test", "--locked", "-p", "dotdir", "--lib", "component_desktop_broker",
            "--", "--ignored", env=env)


if __name__ == "__main__":
    main()
