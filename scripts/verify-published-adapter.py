"""Verify the public adapter against the release signature and this desktop checkout."""

import hashlib
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from urllib.request import urlopen
from zipfile import ZipFile

import yaml

ROOT = Path(__file__).resolve().parents[1]
REGISTRY = "https://extensions.dotdir.dev/api"
KEY = ROOT / "scripts/update-public.pem"
TARGETS = {"darwin-arm64", "linux-x64", "win32-x64"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def get(url):
    with urlopen(url, timeout=60) as response:
        return response.read()


def verify(data, signature, folder):
    payload, sig = folder / "payload", folder / "signature"
    payload.write_bytes(data)
    sig.write_bytes(signature)
    subprocess.run(
        [
            "openssl",
            "pkeyutl",
            "-verify",
            "-rawin",
            "-pubin",
            "-inkey",
            KEY,
            "-in",
            payload,
            "-sigfile",
            sig,
        ],
        check=True,
    )


def main():
    manifest = yaml.safe_load(
        (ROOT / "extensions/marketplace/vscode-adapter/extension.yaml").read_bytes()
    )
    version = manifest["version"]
    tag = "extension-vscode-adapter-v" + version
    release = "https://github.com/dotdirfm/dotdir/releases/download/" + tag
    capabilities = json.loads(get(REGISTRY + "/-/capabilities"))
    advertised = {
        a["targetPlatform"]
        for a in capabilities["adapters"]
        if a["id"] == manifest["id"]
        and a["version"] == version
        and a["extensionAdapters"][0]["protocols"]
        == manifest["contributes"]["extensionAdapters"][0]["protocols"]
    }
    require(advertised == TARGETS, "Missing or incompatible advertised adapter")
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        index = get(release + "/extensions.json")
        verify(index, get(release + "/extensions.sig"), folder)
        signed = json.loads(index)
        require(
            signed["format"] == "dotdir.registry.v1" and signed["tag"] == tag,
            "Unexpected index",
        )
        tool = folder / ("stage.exe" if sys.platform == "win32" else "stage")
        subprocess.run(
            [
                "rustc",
                "--edition=2024",
                ROOT / "scripts/stage-vscode-adapter.rs",
                "-o",
                tool,
            ],
            check=True,
        )
        subprocess.run([tool, folder], cwd=ROOT, check=True)
        expected = (folder / "adapter.mjs").read_bytes()
        for target in sorted(TARGETS):
            name = f'{manifest["id"]}-{version}-{target}'
            base = f"{REGISTRY}/files/vscode-adapter/{target}/{version}"
            package = get(base + "/vscode-adapter.dotdirext")
            digest = hashlib.sha256(package).hexdigest()
            require(
                digest
                == signed["files"][name + ".vsix"]
                == get(base + "/sha256.txt").decode().split()[0],
                "Digest mismatch",
            )
            require(
                package
                == get(base + "/vscode-adapter.vsix")
                == get(release + "/" + name + ".dotdirext"),
                "Download mismatch",
            )
            with ZipFile(io.BytesIO(package)) as archive:
                raw = archive.read("extension/extension.yaml")
                verify(
                    b"dotdir.vscode.adapter.v1\0yaml\0" + raw,
                    archive.read("extension/extension.sig"),
                    folder,
                )
                metadata = yaml.safe_load(raw)
                adapter = metadata.pop("adapter")
                require(
                    metadata == manifest and adapter["platform"] == target,
                    "Wrong declaration",
                )
                require(
                    archive.read("extension/adapter.mjs") == expected
                    and hashlib.sha256(expected).hexdigest() == adapter["sha256"],
                    "Wrong adapter program",
                )
            print(base + "/vscode-adapter.dotdirext", digest, flush=True)


if __name__ == "__main__":
    main()
