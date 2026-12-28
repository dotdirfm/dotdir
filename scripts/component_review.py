"""Read-only comparison of reviewed Zed sources and tools. Python 3.11+."""
import argparse
import hashlib
import io
import json
import re
import sys
import tomllib
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from pathlib import Path

from component_sources import check_source

ROOT = Path(__file__).resolve().parents[1]
MARKET = ROOT / "extensions/marketplace"
DESKTOP = ROOT / "crates/dotdir/src"
API = "https://api.github.com/repos/"
LIMIT = 48 * 1024 * 1024
NOTICE = re.compile(r"(license|notice|copyright|copying|third.party)", re.I)


def fetch(url):
    request = urllib.request.Request(url, headers={"User-Agent": "DotDir-source-review/1 (dotdir.dev)"})
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            data = response.read(LIMIT + 1)
    except urllib.error.HTTPError as error:
        if error.code == 429 or (error.code == 403 and error.headers.get("X-RateLimit-Remaining") == "0"):
            raise ValueError("Rate limited. Retry after the upstream limit resets.") from error
        if error.code == 404:
            raise ValueError(f"Revoked or missing revision, tag or asset at {url}") from error
        raise
    if len(data) > LIMIT:
        raise ValueError("Source exceeds review size limit")
    return data


def sha(data):
    return hashlib.sha256(data).hexdigest()


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def field(pattern, body):
    match = re.search(pattern, body)
    require(match, f"Missing review pin matching {pattern}")
    return match[1]


def snapshot(files, digest):
    manifest = tomllib.loads(files.get("extension.toml", b"").decode())
    return {
        "version": manifest.get("version"),
        "digest": digest,
        "grants": {k: manifest[k] for k in ("capabilities", "permissions", "language_servers",
                    "slash_commands", "context_servers", "debug_adapters", "grammars", "lib") if k in manifest},
        "notices": {k: sha(v) for k, v in files.items() if NOTICE.search(Path(k).name)},
    }


def archive(repo, revision, get):
    data = get(f"https://codeload.github.com/{repo}/zip/{revision}")
    files = {}
    total = 0
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        for info in archive.infolist():
            name = info.filename.partition("/")[2]
            if info.is_dir() or not (name == "extension.toml" or NOTICE.search(Path(name).name)
                                     or name.endswith(".rs")):
                continue
            total += info.file_size
            require(total <= 8 * 1024 * 1024 and name not in files, "Oversized or ambiguous archive")
            files[name] = archive.read(info)
    return snapshot(files, sha(data)), files


def html(repo, revision, get):
    # Avoid fetching the whole Zed monorepo. Only the extension's src/html.rs is packaged.
    root = f"https://raw.githubusercontent.com/{repo}/{revision}/extensions/html/"
    files = {path: get(root + path) for path in ("src/html.rs", "extension.toml", "LICENSE-APACHE")}
    return snapshot(files, sha(files["src/html.rs"])), files


def changes(old, new):
    return {key: {"before": old.get(key), "after": new.get(key)}
            for key in old.keys() | new.keys() if old.get(key) != new.get(key)}


def compare(name, source, old, new):
    delta = changes(old, new)
    flags = []
    if "grants" in delta:
        flags.append("inspect grants")
    if "notices" in delta or ("digest" in delta and not isinstance(new.get("notices"), dict)):
        flags.append("verify notices")
    if delta:
        flags.append("diff source and retest")
    return dict(name=name, source=source, current=old, candidate=new, changes=delta,
                status="review" if delta else "unchanged", actions=flags)


def github(name, repo, revision, expected=None, *, get=fetch):
    latest = json.loads(get(API + repo + "/commits/HEAD"))["sha"]
    require(re.fullmatch("[0-9a-f]{40}", latest), "Invalid upstream commit")
    read = html if name == "html" else archive
    old, files = read(repo, revision, get)
    if expected:
        require(old["digest"] == expected, "Pinned archive digest changed. Block adoption.")
    if name in ("html", "dockerfile"):
        guest = MARKET / name / "guest"
        check_source(guest)
        for path in (guest / "src").rglob("*.rs"):
            relative = "src/html.rs" if name == "html" else path.relative_to(guest).as_posix()
            require(files.get(relative) == path.read_bytes(), f"Guest source drift in {relative}")
    new = old if latest == revision else read(repo, latest, get)[0]
    return compare(name, f"https://github.com/{repo}/compare/{revision}...{latest}",
                   dict(old, revision=revision), dict(new, revision=latest))


def parser(get=fetch):
    language = (DESKTOP / "open_vsx/zed/language.rs").read_text()
    tag = field(r'/download/([^/]+)/tree-sitter-make.wasm', language)
    revision = field(r'Some\("([a-f0-9]{40})"\)', language)
    digest = field(r'MAKE: .*?= \[\s*"([a-f0-9]{64})"', (DESKTOP / "wasm_grammars/reviewed.rs").read_text())
    repo = "tree-sitter-grammars/tree-sitter-make"
    api = API + repo
    latest = json.loads(get(api + "/releases/latest"))["tag_name"]

    def read(version):
        require(re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", version), "Unexpected parser tag")
        commit = json.loads(get(api + "/commits/" + version))["sha"]
        if version == tag:
            require(commit == revision, "Make parser tag moved. Check the reviewed commit.")
        data = get(f"https://github.com/{repo}/releases/download/{version}/tree-sitter-make.wasm")
        require(data.startswith(b"\0asm"), "Invalid parser asset")
        info, _ = archive(repo, commit, get)
        return dict(version=version, revision=commit, notices=info["notices"], digest=sha(data))

    old = read(tag)
    require(old["digest"] == digest, "Reviewed parser asset changed")
    return compare("Make parser", f"https://github.com/{repo}/releases", old,
                   old if latest == tag else read(latest))


def sdk(version, checksum, get=fetch):
    source = "https://crates.io/api/v1/crates/zed_extension_api"
    data = json.loads(get(source))
    versions = {v["num"]: v for v in data["versions"]}

    def read(number):
        v = versions.get(number)
        require(v and not v["yanked"], f"Missing or yanked SDK {number}")
        return dict(version=number, digest=v["checksum"], notices=v["license"])

    old = read(version)
    require(old["digest"] == checksum, "SDK checksum differs from guest lockfile")
    return compare("zed_extension_api", source, old, read(data["crate"]["max_stable_version"]))


def npm(name, version, integrity, get=fetch):
    source = "https://registry.npmjs.org/" + urllib.parse.quote(name, safe="@")

    def read(rev):
        data = json.loads(get(source + "/" + rev))
        require(data["name"] == name, "Unexpected npm package")
        return dict(version=data["version"], digest=data["dist"]["integrity"],
                    notices=data.get("license"), engines=data.get("engines"),
                    deprecated=data.get("deprecated"))

    old = read(version)
    require(old["version"] == version and old["digest"] == integrity, "Pinned npm integrity changed")
    return compare(name + "@" + version, source, old, read("latest"))


def inputs():
    catalog = (DESKTOP / "open_vsx/zed.rs").read_text()
    entries = re.findall(r'id: "([^"]+)",\s+upstream_name: "[^"]+",\s+version: "[^"]+",\s+'
                         r'repo: "([^"]+)",\s+revision: "([a-f0-9]{40})",\s+digest: "([a-f0-9]{64})"', catalog)
    require(len(entries) == catalog.split("static CATALOG:", 1)[1].split("];", 1)[0].count("Item {"), "Unrecognized catalog declaration")
    for args in entries:
        yield args[0], github, args
    guide = (ROOT / "docs/zed-extensions.md").read_text()
    icons = field(r"catppuccin/vscode-icons/blob/([0-9a-f]{40})", guide)
    yield "Icon notice", github, ("Icon notice", "catppuccin/vscode-icons", icons)
    yield "Make parser", parser, ()
    for label, repo in (("Emmet reference", "zed-extensions/emmet"),
                        ("Biome reference", "biomejs/biome-zed"),
                        ("Compose reference", "eth0net/zed-docker-compose")):
        revision = field(re.escape(repo) + r"/tree/([a-f0-9]{40})", guide)
        yield label, github, (label, repo, revision)
    for name in ("html", "dockerfile"):
        source = (MARKET / name / "README.md").read_text()
        repo, revision = re.search(r"github.com/([\w.-]+/[\w.-]+)/tree/([a-f0-9]{40})", source).groups()
        yield name, github, (name, repo, revision)

    tools = {}
    sdks = set()
    for guest in sorted(MARKET.glob("*/guest/Cargo.lock")):
        lock = tomllib.loads(guest.read_text())
        for package in lock["package"]:
            if package["name"] == "zed_extension_api":
                sdks.add((package["version"], package["checksum"]))
        server = guest.parent.parent / "server/package-lock.json"
        if not server.exists():
            continue
        packages = json.loads(server.read_bytes())["packages"]
        for key in ("dependencies", "devDependencies"):
            for name in packages[""].get(key, {}):
                item = packages["node_modules/" + name]
                pin = item.get("name", name), item["version"]
                require(tools.setdefault(pin, item["integrity"]) == item["integrity"], "Conflicting tool pins")
    require(entries and tools and sdks, "Missing component pins")
    for args in sorted(sdks):
        yield "zed_extension_api", sdk, args
    for (name, version), integrity in sorted(tools.items()):
        yield name, npm, (name, version, integrity)


def review(checks):
    for name, check, args in checks:
        try:
            yield check(*args)
        except (ValueError, KeyError, TypeError, OSError, zipfile.BadZipFile) as error:
            yield dict(name=name, status="blocked", actions=[str(error)])


def baseline(name, result):
    if result == "local":
        return dict(name=name, status="passed locally", actions=[])
    if result == "success":
        return dict(name=name, status="passed", actions=[])
    if result == "skipped":
        return dict(name=name, status="untested", actions=["dispatch Component compatibility"])
    return dict(name=name, status="blocked", actions=[result, "inspect the reviewed baseline logs"])


def summary(rows):
    yield "# Zed source review"
    yield ""
    yield "Candidates are never executed. Test results refer to reviewed pins only. Inspect changes and notices in review.json before proposing a pin update."
    yield ""
    yield "| Input | Pinned | Candidate | Decision |"
    yield "| --- | --- | --- | --- |"
    for row in rows:
        def label(key):
            item = row.get(key, {})
            return " ".join(filter(None, (item.get("version"), item.get("revision", "")[:10]))) or "-"
        decision = " - ".join(filter(None, (row["status"], ", ".join(row["actions"]))))
        fields = (row["name"], label("current"), label("candidate"), decision)
        yield "| " + " | ".join(re.sub(r"[^a-zA-Z0-9: @./,_+-]", " ", v)[:200] for v in fields) + " |"


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--out", type=Path, required=True)
    cli.add_argument("--matrix", default="skipped")
    cli.add_argument("--servers", default="skipped")
    args = cli.parse_args()
    out = args.out
    out.mkdir(parents=True, exist_ok=True)
    rows = [baseline("Component matrix", args.matrix), baseline("Server smoke tests", args.servers)]
    rows.extend(review(inputs()))
    (out / "review.json").write_text(json.dumps(rows, indent=2, sort_keys=True) + "\n")
    report = "\n".join(summary(rows)) + "\n"
    (out / "review.md").write_text(report)
    print(report)
    sys.exit(int(any(row["status"] == "blocked" for row in rows)))
