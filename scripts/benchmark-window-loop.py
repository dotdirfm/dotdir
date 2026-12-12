"""Measure two debug windows with idle editors, PTYs and QuickJS hosts."""
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import time


def cpu(pid):
    value = subprocess.check_output(["ps", "-o", "time=", "-p", str(pid)], text=True)
    total = 0
    for part in value.strip().split(":"):
        total = 60 * total + float(part)
    return total


def run(mode):
    with tempfile.TemporaryDirectory() as root:
        profile = Path(root)
        (profile / "probe.txt").write_text("window benchmark\n" * 100)
        guest = profile / "extensions" / "probe"
        guest.mkdir(parents=True)
        (guest / "extension.yaml").write_text(
            '{"id":"probe","name":"Probe","version":"1","api_version":1,"main":"main.js"}'
        )
        (guest / "main.js").write_text("export function run() { return {}; }")
        env = dict(os.environ, DOTDIR_CONFIG_DIR=root, DOTDIR_WINDOW_BENCH=mode,
                   HOME=root, ZDOTDIR=root, SHELL="/bin/sh")
        with tempfile.TemporaryFile() as log:
            proc = subprocess.Popen(["target/debug/dotdir", root], env=env, stderr=log)
            try:
                deadline = time.monotonic() + 40
                while time.monotonic() < deadline:
                    sample = os.pread(log.fileno(), 1000000, 0)
                    windows = {line.split()[1] for line in sample.splitlines()
                               if line.startswith(b"window-tick ") and line.endswith(b" 1 1 1")}
                    if len(windows) == 2:
                        break
                    time.sleep(.1)
                else:
                    raise RuntimeError(sample[-1000:])
                time.sleep(1)
                start = cpu(proc.pid)
                offset = os.fstat(log.fileno()).st_size
                time.sleep(5)
                seconds = cpu(proc.pid) - start
                end = os.fstat(log.fileno()).st_size
                while time.monotonic() < deadline:
                    if os.pread(log.fileno(), 1000000, 0).count(b"window-probe ") >= 120:
                        break
                    time.sleep(.2)
            finally:
                proc.terminate()
                proc.wait(timeout=10)
            log.seek(0)
            data = log.read()
            ticks = [line.split() for line in data[offset:end].splitlines()
                     if line.startswith(b"window-tick ")]
            probes = sorted(int(line.split()[2]) for line in data.splitlines()
                            if line.startswith(b"window-probe "))
            assert len({row[1] for row in ticks}) == 2, data[-1000:]
            assert all(row[3:] == [b"1"] * 3 for row in ticks), ticks[:3]
            assert len(probes) == 120, len(probes)
            print(mode, "ticks/s", len(ticks) / 5, "CPU %", round(seconds * 20, 2),
                  "tick us", statistics.median(int(row[2]) for row in ticks),
                  "queue us p50/p95", statistics.median(probes), probes[113], flush=True)


if __name__ == "__main__":
    for schedule in ("fixed", "adaptive"):
        run(schedule)
