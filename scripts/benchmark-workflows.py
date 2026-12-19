"""Report-only GPUI workflow samples. Pass a desktop binary built with --features workflow-bench."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import queue
import statistics
import subprocess
import tempfile
import threading
import time


def cpu(pid):
    value = subprocess.check_output(["ps", "-o", "time=", "-p", str(pid)], text=True)
    seconds = 0
    for field in value.strip().split(":"):
        seconds = 60 * seconds + float(field)
    return seconds


def run(binary, folder, profile):
    env = dict(os.environ, DOTDIR_CONFIG_DIR=str(profile), DOTDIR_WORKFLOW_BENCH="1",
               HOME=str(profile), ZDOTDIR=str(profile), SHELL="/bin/sh")
    events = queue.Queue()
    start = time.monotonic()
    proc = subprocess.Popen([binary, folder], env=env, stderr=subprocess.PIPE)
    def collect():
        for line in proc.stderr:
            if os.environ.get("DOTDIR_PROBE_VERBOSE"):
                print(line.decode(errors="replace").rstrip(),flush=True)
            if line.startswith(b"workflow "):
                events.put((time.monotonic(), line.decode().split()[1:]))
        events.put((time.monotonic(), ["exit"]))
    thread = threading.Thread(target=collect, daemon=True)
    thread.start()
    try:
        result = {"workers_ms": []}
        while True:
            now, event = events.get(timeout=max(0, start + 90 - time.monotonic()))
            if event[0] == "exit":
                raise RuntimeError(f"desktop exited before completing probe: {result}")
            if event[0] == "listed":
                result["startup_to_listing_ms"] = (now-start)*1000
            elif event[0] == "worker":
                result["workers_ms"].append(int(event[1])/1000)
            else:
                result[event[0]+"_ms"] = int(event[1])/1000
                if event[0] == "switch":
                    break
        time.sleep(1)
        begin = time.monotonic()
        before = cpu(proc.pid)
        time.sleep(2)
        result["idle_cpu_pct"] = 100*(cpu(proc.pid)-before)/(time.monotonic()-begin)
        result["rss_kib"] = int(subprocess.check_output(["ps","-o","rss=","-p",str(proc.pid)]))
        return result
    except queue.Empty as e:
        raise RuntimeError(f"workflow marker timeout; check build feature and GUI session: {result}") from e
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=4)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
        thread.join(timeout=1)


def summary(values):
    return {"n": len(values), "median": statistics.median(values),
            "p95": sorted(values)[math.ceil(.95*len(values))-1]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--entries", type=int, nargs="+", default=[10000, 100000])
    parser.add_argument("--samples", type=int, default=5)
    parser.add_argument("--output", type=Path, default=Path("target/workflow.json"))
    args = parser.parse_args()
    binary = args.binary.resolve()
    assert args.samples > 0 and all(1 <= n <= 100000 for n in args.entries)
    report = dict(platform=platform.platform(), machine=platform.machine(), cpus=os.cpu_count(),
                  commit=subprocess.check_output(["git","rev-parse","HEAD"], text=True).strip(),
                  build=binary.parent.name, sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                  results={})
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        for count in args.entries:
            folder = Path(tmp)/str(count)
            folder.mkdir()
            for entry in range(count):
                (folder/f"file-{entry:06d}.txt").touch()
            for phase in ("first", "repeat"):
                rows = []
                for sample in range(args.samples):
                    profile = Path(tmp)/f"{count}-{sample}"
                    if phase == "first":
                        profile.mkdir()
                        (profile/"probe.txt").write_bytes(b"0123456789abcde\n" * 655360)
                    rows.append(run(binary, folder, profile))
                stats = {key:summary([r[key] for r in rows]) for key in rows[0] if key != "workers_ms"}
                stats["worker_ms"] = summary([v for r in rows for v in r["workers_ms"]])
                report["results"][f"{count}-{phase}"] = dict(raw=rows, summary=stats)
                args.output.write_text(json.dumps(report, indent=2)+"\n")
                print(count, phase, {k:round(v["median"],2) for k,v in stats.items()},flush=True)


if __name__ == "__main__":
    main()
