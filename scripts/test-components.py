"""Opt-in real component interop. Run from the checkout with wasm32-wasip2 installed."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[1]
UPSTREAM = "https://raw.githubusercontent.com/zed-industries/zed/653d9b9fb1201edc55902db5996e190e260f720c/extensions/html/src/html.rs"
EXPECTED = "3444b05348d4a19eb89ddf32df2a290ec974c6c0c1e31106a50a26bd9017d389"


def run(*args, **kwargs):
    subprocess.run(args, cwd=ROOT, check=True, **kwargs)


def main():
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        # Keep upstream source out of the product and away from the product signing key.
        data = subprocess.check_output(
            ["curl", "-fsSL", "--retry", "3", "--max-time", "60", UPSTREAM])
        if hashlib.sha256(data).hexdigest() != EXPECTED:
            raise ValueError("Unexpected Zed HTML source")
        shutil.copytree(ROOT / "crates/dotdir-wasm/tests/example", base / "example",
                        ignore=shutil.ignore_patterns("target"))
        html = base / "html"
        html.mkdir()
        (html / "html.rs").write_bytes(data)
        (html / "Cargo.toml").write_text("""[package]
name = "zed_html"
version = "0.3.2"
edition = "2024"
publish = false
[lib]
path = "html.rs"
crate-type = ["cdylib"]
[dependencies]
zed_extension_api = "=0.7.0"
[workspace]
""")
        for guest in ("example", "html"):
            run("cargo", "build", "--release", "--target", "wasm32-wasip2",
                "--target-dir", base / "out", "--manifest-path", base / guest / "Cargo.toml")
        run("cargo", "build", "--locked", "-p", "dotdir-wasm", "--features", "components",
            "--bin", "dotdir-component")
        metadata = subprocess.check_output(
            ["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=ROOT)
        binary = "dotdir-component.exe" if os.name == "nt" else "dotdir-component"
        guests = base / "out/wasm32-wasip2/release"
        env = dict(os.environ,
                   DOTDIR_TEST_WORKER=str(Path(json.loads(metadata)["target_directory"]) / "debug" / binary),
                   DOTDIR_TEST_DOTDIR_COMPONENT=str(guests / "dotdir_component_example.wasm"),
                   DOTDIR_TEST_ZED_COMPONENT=str(guests / "zed_html.wasm"))
        run("cargo", "test", "--locked", "-p", "dotdir-wasm", "--features", "components",
            "--test", "components", "--", "--include-ignored", env=env)
        run("cargo", "test", "--locked", "-p", "dotdir", "--lib", "component_desktop_broker",
            "--", "--ignored", env=env)


if __name__ == "__main__":
    main()
