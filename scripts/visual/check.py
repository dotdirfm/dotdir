"""Compare cropped GPUI fixtures. Baselines are only changed through manual review."""
from pathlib import Path
import platform
import shutil
import subprocess

from PIL import Image, ImageChops

folder = Path(__file__).resolve().parent
root = folder.parents[1]
goldens = folder / "macos-26-arm64"
artifacts = root / "target/visual"


def compare(expected, actual, output):
    if expected.size != actual.size:
        raise ValueError(f"Unexpected size {actual.size}, expected {expected.size}")
    channels = ImageChops.difference(expected, actual).split()
    peak = ImageChops.lighter(channels[0], ImageChops.lighter(*channels[1:]))
    mask = peak.point(lambda value: 255 if value > 12 else 0)
    count = mask.histogram()[255]
    highlighted = Image.composite(Image.new("RGB", actual.size, "magenta"), actual, mask)
    highlighted.save(output)
    return count


def main():
    if platform.machine() != "arm64" or platform.mac_ver()[0].split(".")[0] != "26":
        raise SystemExit("Use macOS 26 arm64 with Metal for these baselines.")
    artifacts.mkdir(parents=True, exist_ok=True)
    command = ["cargo", "build", "--locked", "-p", "dotdir", "--features", "visual-tests",
               "--example", "visual", "--message-format=json"]
    import json
    log = subprocess.check_output(command, cwd=root, text=True)
    executable = next(event["executable"] for event in map(json.loads, log.splitlines())
                      if event.get("executable") and event["target"]["name"] == "visual")
    failures = []
    for locale in ("en", "ru", "zh-CN"):
        for theme in ("midnight", "daylight"):
            name = f"{locale}-{theme}"
            out = artifacts / name
            out.mkdir(exist_ok=True)
            shutil.copyfile(goldens / f"{name}.png", out / "expected.png")
            expected = Image.open(out / "expected.png").convert("RGB")
            if expected.size != (448, 316):
                raise ValueError("Expected a 224 × 158 point crop at 2×")
            shifted = ImageChops.offset(expected, 0, 52)
            if compare(expected, shifted, out / "negative-control.png") <= 40:
                raise AssertionError("Failed to detect one-row shift")
            for attempt in range(2):
                path = out / f"actual-{attempt}.png"
                subprocess.run([executable, locale, theme, path], cwd=root, check=True, timeout=90)
                actual = Image.open(path).convert("RGB")
                count = compare(expected, actual, out / f"diff-{attempt}.png")
                print(name, attempt, count, "pixels outside tolerance")
                if count > 40:
                    failures.append((name, attempt, count))
    if failures:
        raise SystemExit(f"Visual differences in {artifacts}: {failures}")


if __name__ == "__main__":
    main()
