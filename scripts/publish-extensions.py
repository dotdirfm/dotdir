"""Publish immutable platform packages without changing the desktop latest release."""
import hashlib, json, os, re, shutil, subprocess, tempfile
from pathlib import Path

def gh(*args):
    return subprocess.check_output(["gh", *args], text=True)

def release_target(tag, sha):
    # Passing --target for an older workflow revision can require extra GitHub
    # permissions even when the exact release tag already exists.
    refs = json.loads(gh("api", f"repos/{{owner}}/{{repo}}/git/matching-refs/tags/{tag}"))
    for ref in refs:
        if ref["ref"] == f"refs/tags/{tag}":
            if ref["object"]["type"] != "commit" or ref["object"]["sha"] != sha:
                raise ValueError(f"{tag} does not point directly to build {sha}")
            return ["--verify-tag"]
    return ["--target", sha]


def main():
    root = Path("signed")
    files = sorted(p for p in root.rglob("*.dotdirext") if re.search(r"-(darwin-arm64|linux-x64|win32-x64)\.dotdirext$", p.name))
    if len(files) != 3:
        raise ValueError("Expected three platform packages")
    from marketplace_manifest import package
    declarations = [package(file) for file in files]
    first = declarations[0]
    if any((m["id"], m["version"], m["runtime"]) != (first["id"], first["version"], first["runtime"]) for m in declarations):
        raise ValueError("Inconsistent platform declarations")
    name, version = first["id"].split(".", 1)[1], first["version"]
    m = dict(displayName=first["name"])
    tag = f"extension-{name}-v{version}"
    if not re.fullmatch(r"extension-[a-z0-9-]+-v\d+\.\d+\.\d+", tag):
        raise ValueError(tag)
    expected = {f"dotdirfm.{name}-{version}-{t}.dotdirext" for t in ("darwin-arm64","linux-x64","win32-x64")}
    if {p.name for p in files} != expected:
        raise ValueError("Mismatched packages")
    # Keep the deployed mirror's signed filename contract during the transition.
    legacy = []
    for package in files:
        copy = package.with_suffix(".vsix")
        shutil.copyfile(package, copy)
        legacy.append(copy)
    digests = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in legacy}
    index = root / "extensions.json"
    index.write_text(json.dumps({"format":"dotdir.registry.v1","tag":tag,"files":digests},sort_keys=True))
    sig = root / "extensions.sig"
    with tempfile.TemporaryDirectory() as tmp:
        key = Path(tmp)/"key"
        key.write_text(os.environ.pop("DOTDIR_UPDATE_KEY"))
        subprocess.run(["openssl","pkeyutl","-sign","-rawin","-inkey",key,"-in",index,"-out",sig],check=True)
    gh("release","create",tag,*release_target(tag, os.environ["SOURCE_SHA"]),"--latest=false","--title",f'{m["displayName"]} {version}',"--notes","Install from the .dir marketplace in DotDir. Open a .dotdirext file below to install it offline in DotDir.",index,sig,*files,*legacy)
    print(tag)

if __name__ == "__main__":
    main()
