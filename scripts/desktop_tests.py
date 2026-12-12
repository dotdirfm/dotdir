"""Run one ignored desktop probe. Cargo also exits successfully for zero tests."""
import re
import subprocess
import sys
from pathlib import Path


def run_desktop_probe(name, *, env):
    command = ["cargo", "test", "--locked", "-p", "dotdir", "--lib"]
    if sys.platform == "darwin":
        command.extend(["--features", "fast-ui"])
    result = subprocess.run(
        [*command, name, "--", "--ignored", "--nocapture", "--format", "pretty"],
        cwd=Path(__file__).resolve().parents[1],
        env=env,
        stdout=subprocess.PIPE,
        text=True,
    )
    print(result.stdout, end="")
    result.check_returncode()
    if not re.search(r"^test result: ok\. 1 passed;", result.stdout, re.MULTILINE):
        raise RuntimeError(f"Expected exactly one passing desktop probe for {name}")
