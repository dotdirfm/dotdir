"""Release retries must never repoint an existing Marketplace tag."""
import json
from pathlib import Path
import runpy

target = runpy.run_path(str(Path(__file__).with_name("publish-extensions.py")))["release_target"]
tag = "extension-example-v1.0.0"
ref = {"ref": f"refs/tags/{tag}1", "object": {"type": "commit", "sha": "build"}}
target.__globals__["gh"] = lambda *args: json.dumps([ref])
assert target(tag, "build") == ["--target", "build"]
ref["ref"] = f"refs/tags/{tag}"
assert target(tag, "build") == ["--verify-tag"]
try:
    target(tag, "other")
except ValueError:
    pass
else:
    raise AssertionError("Mismatched release tag accepted")
