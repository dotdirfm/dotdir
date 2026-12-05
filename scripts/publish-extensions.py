"""Publish immutable platform packages without changing the desktop latest release."""
import hashlib, json, os, pathlib, re, subprocess, tempfile, zipfile
from pathlib import Path

def gh(*args):
    return subprocess.check_output(["gh", *args], text=True)

def main():
    root = Path("signed")
    files = sorted(p for p in root.rglob("*.vsix") if re.search(r"-(darwin-arm64|linux-x64|win32-x64)\.vsix$", p.name))
    if len(files) != 3:
        raise ValueError("Expected three platform packages")
    with zipfile.ZipFile(files[0]) as z:
        m = json.loads(z.read("extension/package.json"))
    name, version = m["name"], m["version"]
    tag = f"extension-{name}-v{version}"
    if not re.fullmatch(r"extension-[a-z0-9-]+-v\d+\.\d+\.\d+", tag):
        raise ValueError(tag)
    expected = {f"dotdirfm.{name}-{version}-{t}.vsix" for t in ("darwin-arm64","linux-x64","win32-x64")}
    if {p.name for p in files} != expected:
        raise ValueError("Mismatched packages")
    index = root / "extensions.json"
    index.write_text(json.dumps({"format":"dotdir.registry.v1","tag":tag,"files":{p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in files}},sort_keys=True))
    sig = root / "extensions.sig"
    with tempfile.TemporaryDirectory() as tmp:
        key = Path(tmp)/"key"
        key.write_text(os.environ.pop("DOTDIR_UPDATE_KEY"))
        subprocess.run(["openssl","pkeyutl","-sign","-rawin","-inkey",key,"-in",index,"-out",sig],check=True)
    gh("release","create",tag,"--target",os.environ["SOURCE_SHA"],"--latest=false","--title",f'{m["displayName"]} {version}',"--notes","Install from the .dir marketplace in DotDir. The VSIX files below are for offline installation.",index,sig,*files)
    print(tag)

if __name__ == "__main__":
    main()
