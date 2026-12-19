"""Offline smoke check for the desktop performance report."""
import runpy
from pathlib import Path

bench = runpy.run_path(str(Path(__file__).with_name("benchmark-workflows.py")))


def sample(times):
    return dict(commit="fixture", build="test", platform="test", machine="test", cpus=1,
                results={"10000-first": {"summary": {"key_ms": bench["summary"](times)}}})


# A slowdown confined to the tail should be visible even with a flat median.
before = sample([10] * 20)
after = sample([10] * 18 + [20, 20])
assert "key_ms | 20 | 10.00 | 20.00 | 16 | +100.0%" in bench["markdown"](after, before)
