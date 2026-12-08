"""Publish immutable platform packages without changing the desktop latest release."""
import hashlib, json, os, re, shutil, subprocess, tempfile, zipfile
from pathlib import Path

def gh(*args):
    return subprocess.check_output(["gh", *args], text=True)

def main():
    root = Path("signed")
    files = sorted(p for p in root.rglob("*.dotdirext") if re.search(r"-(darwin-arm64|linux-x64|win32-x64)\.dotdirext$", p.name))
    if len(files) != 3:
        raise ValueError("Expected three platform packages")
    with zipfile.ZipFile(files[0]) as z:
        m = json.loads(z.read("extension/package.json"))
        needs_yaml = "extension/extension.yaml" in z.namelist()
    name, version = m["name"], m["version"]
    tag = f"extension-{name}-v{version}"
    if not re.fullmatch(r"extension-[a-z0-9-]+-v\d+\.\d+\.\d+", tag):
        raise ValueError(tag)
    expected = {f"dotdirfm.{name}-{version}-{t}.dotdirext" for t in ("darwin-arm64","linux-x64","win32-x64")}
    if {p.name for p in files} != expected:
        raise ValueError("Mismatched packages")
    if needs_yaml:
        # Older desktops cannot verify a YAML sidecar. Keep the existing
        # marketplace version available until the compatible desktop ships.
        stable = gh("release", "view", "--json", "tagName", "--jq", ".tagName").decode().strip()
        declaration = ("marketplace/tree-sitter" if name in ("tree-sitter", "textmate")
                       else "embedded/vscode-adapter")
        gh("api", f"repos/{{owner}}/{{repo}}/contents/extensions/{declaration}/extension.yaml?ref={stable}", "--silent")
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
    gh("release","create",tag,"--target",os.environ["SOURCE_SHA"],"--latest=false","--title",f'{m["displayName"]} {version}',"--notes","Install from the .dir marketplace in DotDir. Open a .dotdirext file below to install it offline in DotDir.",index,sig,*files,*legacy)
    print(tag)

if __name__ == "__main__":
    main()
