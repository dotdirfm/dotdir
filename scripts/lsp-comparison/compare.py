"""Run prebuilt probes on macOS, interleaving five fresh processes each."""
from pathlib import Path
import re
from statistics import median
import subprocess
import sys


root = Path(__file__).resolve().parent
rows = {"current": [], "candidate": []}
for _ in range(5):
    for mode, samples in rows.items():
        binary = root.parents[1] / "target" / f"comparison-{mode}" / "release" / "lsp-comparison"
        run = subprocess.run(["/usr/bin/time", "-l", binary, *sys.argv[1:]], cwd=root,
                             capture_output=True, text=True, timeout=20)
        if run.returncode:
            raise RuntimeError(run.stderr)
        rss = re.search(r"(\d+)\s+maximum resident set size", run.stderr)
        samples.append([*map(int, run.stdout.split()), int(rss[1]), binary.stat().st_size])

print("mode startup_us p50_us p95_us peak_rss_bytes binary_bytes")
for mode, samples in rows.items():
    print(mode, *map(median, zip(*samples)))
