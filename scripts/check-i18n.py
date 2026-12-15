"""Review new UI literals, changed translations and native manifest messages."""
import argparse
import json
from pathlib import Path
import re
import subprocess


def warn(path, message):
    print(f"::warning file={path}::{message}")


def check_manifest(path):
    text = path.read_text()
    keys = set(re.findall(r"%([\w.-]+)%", text))
    if not keys:
        return
    english = path.with_name("package.nls.json")
    source = json.loads(english.read_text())
    for key in keys:
        entry = source.get(key)
        if not isinstance(entry, dict) or not entry.get("message") or not any(entry.get("comment", [])):
            raise ValueError(f"{english}: add an English message and translator comment for {key}")
    for bundle in path.parent.glob("package.nls*.json"):
        if "runtime: native" in text and bundle.name not in text:
            raise ValueError(f"{path}: include {bundle.name} in native.assets")
        translated = json.loads(bundle.read_text())
        for key in keys - translated.keys():
            warn(bundle, f"Missing {key}, using English")


def git(*args):
    return subprocess.check_output(["git", *args], text=True)


def messages(text):
    # Compare complete entries including translator context and multiline values.
    return {m[1]: m[0] for m in re.finditer(
        r"(?m)^(?:# .*\n)*([\w-]+) *=.*(?:\n(?: .*|$))*", text)}


def review(base):
    diff = git("diff", "--no-color", "-U0", base, "--", "crates/dotdir/src", "extensions")
    for line in diff.splitlines():
        if line.startswith("+++ b/"):
            path = line[6:]
        elif line.startswith("@@"):
            number = int(re.search(r"\+(\d+)", line)[1])
        elif line.startswith("+") and not line.startswith("+++"):
            if path.endswith(".rs") and "/vendor/" not in path and re.search(
                r'(?:(?:child|placeholder|error|aria_label|tooltip|set_status)\(\s*|title:\s*)"[^"]*[a-zA-Z]{2}', line
            ):
                print(f"::warning file={path},line={number}::Check for hardcoded UI text. Use tr! for visible messages.")
            number += 1
    for path in Path(".").glob("**/locales/en.ftl"):
        if not str(path).startswith(("crates/", "extensions/")):
            continue
        if not git("ls-tree", base, "--", str(path)):
            continue
        before = messages(git("show", f"{base}:{path}"))
        after = messages(path.read_text())
        changed = {key for key in before.keys() & after.keys() if before[key] != after[key]}
        if not changed:
            continue
        for bundle in path.parent.glob("*.ftl"):
            if bundle == path or not git("ls-tree", base, "--", str(bundle)):
                continue
            old = messages(git("show", f"{base}:{bundle}"))
            current = messages(bundle.read_text())
            for key in changed & current.keys():
                if old.get(key) == current[key]:
                    warn(bundle, f"English text or context changed for {key}. Review this translation.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", nargs="?", default="HEAD")
    for manifest in Path("extensions").glob("*/*/extension.yaml"):
        check_manifest(manifest)
    review(parser.parse_args().base)
