"""Sign exact release bytes. Never put the private key in release-assets."""
import base64, hashlib, json, os, pathlib, re, subprocess, sys, tempfile, tomllib

root = pathlib.Path(__file__).resolve().parents[1]
assets = pathlib.Path(sys.argv[1])
version = tomllib.loads((root / 'Cargo.toml').read_text())['workspace']['package']['version']
if sys.argv[2] != 'v'+version or not re.fullmatch(r'[0-9]+\.[0-9]+\.[0-9]+', version):
    raise SystemExit('Release tag must match the stable Cargo version')
packages = {}
for name in ['DotDir-macOS-arm64.dmg','DotDir-Windows-x64-Setup.exe','DotDir-Linux-x86_64.AppImage']:
    path = assets/name
    with path.open('rb') as f:
        packages[name] = dict(size=path.stat().st_size,sha256=hashlib.file_digest(f,'sha256').hexdigest())
payload = json.dumps(dict(product='dev.dotdir.native',channel='stable',version=version,packages=packages),sort_keys=True).encode()
with tempfile.TemporaryDirectory() as tmp:
    key = pathlib.Path(tmp)/'key'
    key.write_text(os.environ.pop('DOTDIR_UPDATE_KEY'))
    data = key.with_name('payload')
    data.write_bytes(payload)
    sig = subprocess.check_output(['openssl','pkeyutl','-sign','-rawin','-inkey',key,'-in',data])
    key.unlink()
    signature = key.with_name('signature')
    signature.write_bytes(sig)
    subprocess.run(['openssl','pkeyutl','-verify','-rawin','-pubin','-inkey',root/'scripts/update-public.pem','-in',data,'-sigfile',signature],check=True)
(assets/'stable.json').write_text(json.dumps(dict(payload=payload.decode(),signature=base64.b64encode(sig).decode())))
