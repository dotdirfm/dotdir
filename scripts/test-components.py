"""Probe the shared component runtime, optionally including the desktop broker."""

import argparse
import hashlib
import json
import os
import platform
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path

import yaml
from component_sources import check_source

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "crates/dotdir-wasm/tests"
MARKET = ROOT / "extensions/marketplace"


def run(*args, **kwargs):
    subprocess.run(args, cwd=ROOT, check=True, **kwargs)


def build(guest, out):
    manifest = guest / "Cargo.toml"
    name = tomllib.loads(manifest.read_text())["package"]["name"]
    run(
        "cargo",
        "build",
        "--release",
        "--locked",
        "--target",
        "wasm32-wasip2",
        "--target-dir",
        out,
        "--manifest-path",
        manifest,
    )
    return out / "wasm32-wasip2/release" / f"{name}.wasm"


def inputs(out):
    binary = "vscode-html-language-server"
    yield {
        "name": "DotDir sample",
        "module": build(FIXTURES / "example", out),
        "world": "dotdir@1.0.0",
        "id": binary,
        "binary": binary,
        "args": ["--stdio"],
        "configuration": False,
        "formatter": False,
    }
    for name in ("html", "css", "dockerfile", "tailwindcss", "emmet", "docker-compose", "biome"):
        guest = MARKET / name / "guest"
        check_source(guest)
        component = yaml.safe_load((guest.parent / "extension.yaml").read_bytes())[
            "native"
        ]["component"]
        server = component["server"]
        yield {
            "name": name,
            "module": build(guest, out),
            "world": component["world"],
            "id": server["id"],
            "binary": server["binary"],
            "args": server["args"],
            "configuration": server.get("workspaceConfiguration", False),
            "formatter": name in ("html", "css"),
        }


def publish(directory, cases, timings, desktop):
    system = f"{platform.system()} {platform.machine()}"
    revision = subprocess.check_output(
        ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
    ).strip()
    lines = [
        f"## Component compatibility on {system}",
        "",
        f"Commit `{revision}`",
        "",
        "| Guest | WIT world | Server | Config | Cold (ms) | Cached (ms) |",
        "|---|---|---|---|---:|---:|",
    ]
    rows = []
    for case, time in zip(cases, timings, strict=True):
        assert time["name"] == case["name"]
        row = {
            **case,
            **time,
            "sha256": hashlib.sha256(case["module"].read_bytes()).hexdigest(),
        }
        del row["module"]
        rows.append(row)
        config = "pass" if case["configuration"] else "not requested"
        lines.append(
            f"| {row['name']} | {row['world']} | {row['binary']} | {config} | {row['cold_ms']} | {row['cached_ms']} |"
        )
    lines.extend(
        [
            "",
            "Verified server commands and arguments, cache hits, engine release and cache cleanup.",
            "Passed worktree and artifact grant probes, import and version rejection, cancellation and restart.",
            "Desktop broker passed. Verified peer initialization, workspace reload, user precedence, project isolation and policy revocation."
            if desktop
            else "Worker protocol only. Desktop installation and server processes are tested separately.",
            "",
            "Unsupported: ambient filesystem, arbitrary executables, network downloads and other Zed API versions.",
            "Times cover engine creation through server plan, excluding server startup.",
        ]
    )
    summary = "\n".join(lines) + "\n"
    print(summary)
    if directory:
        directory.mkdir(parents=True, exist_ok=True)
        (directory / "report.md").write_text(summary, encoding="utf-8")
        (directory / "report.json").write_text(
            json.dumps(
                {
                    "system": system,
                    "revision": revision,
                    "desktop": desktop,
                    "guests": rows,
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--worker-only", action="store_true")
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        cases = list(inputs(base / "out"))
        matrix = base / "cases.json"
        matrix.write_text(json.dumps(cases, default=str), encoding="utf-8")
        timings = base / "timings.json"
        cache = base / "worker-cache"
        cache.mkdir()
        env = dict(
            os.environ,
            DOTDIR_MATRIX=str(matrix),
            DOTDIR_TIMINGS=str(timings),
            DOTDIR_MATRIX_CACHE=str(cache),
            DOTDIR_TEST_ZED_GRANTS=str(build(FIXTURES / "zed-grants", base / "out")),
            DOTDIR_TEST_DOTDIR_COMPONENT=str(cases[0]["module"]),
            DOTDIR_TEST_ZED_COMPONENT=str(cases[1]["module"]),
        )
        run(
            "cargo",
            "test",
            "--locked",
            "-p",
            "dotdir-wasm",
            "--features",
            "components",
            "--lib",
            "--test",
            "components",
            "--",
            "--include-ignored",
            "--skip", "upstream_debug_adapter_plans_and_rejections",
            env=env,
        )
        # Only the test process and its cache threads use this directory.
        shutil.rmtree(cache)
        if not args.worker_only:
            run("cargo", "build", "--locked", "-p", "dotdir-wasm-runtime")
            metadata = subprocess.check_output(
                ["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=ROOT
            )
            binary = (
                "dotdir-wasm-runtime.exe" if os.name == "nt" else "dotdir-wasm-runtime"
            )
            env["DOTDIR_TEST_WORKER"] = str(
                Path(json.loads(metadata)["target_directory"]) / "debug" / binary
            )
            run(
                "cargo",
                "test",
                "--locked",
                "-p",
                "dotdir",
                "--lib",
                "component_desktop_broker",
                "--",
                "--ignored",
                env=env,
            )
        publish(
            args.report, cases, json.loads(timings.read_bytes()), not args.worker_only
        )


if __name__ == "__main__":
    main()
