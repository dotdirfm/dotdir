"""Offline packaging tests. Optionally exercise the actual dotdir-dev importer."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import sqlite3
import tempfile
from zipfile import ZipFile

from dotdir_package import build


def test(root, importer):
    source = root / "src"
    source.mkdir()
    manifest = dict(format=1, api_version=1, id="dotdirfm.fixture",
                    name="Fixture", version="1.0.0", runtime="quickjs", main="main.js")
    (source / "extension.json").write_text(json.dumps(manifest))
    (source / "main.js").write_text("// fixture")
    (source / "private").write_text("must stay local")
    archive = build(source, root, [])
    with ZipFile(archive) as z:
        assert "extension/private" not in z.namelist()
        assert "extension/main.js" in z.namelist()
        legacy = json.loads(z.read("extension/package.json"))
        assert "main" not in legacy and legacy["dotdirQuickJs"] == "main.js"
    for asset in ["extension.json", "../src/main.js", "main.js"]:
        try:
            build(source, root, [asset])
        except ValueError:
            continue
        raise AssertionError(asset)
    if importer:
        db, packages = root / "registry.sqlite", root / "packages"
        runpy.run_path(str(importer))["publish"](archive, db, packages)
        with sqlite3.connect(db) as conn:
            assert conn.execute("SELECT name,platform FROM packages").fetchall() == [
                ("fixture", "universal")]
        files = packages / "fixture/1.0.0"
        assert (files / "fixture.dotdirext").read_bytes() == archive.read_bytes()
        assert (files / "sha256.txt").read_text().strip() == hashlib.sha256(archive.read_bytes()).hexdigest()
    shell = Path(__file__).resolve().parents[1] / "extensions/embedded/shell-bash"
    with ZipFile(build(shell, root, ["integration.bash"])) as z:
        assert z.read("extension/extension.json") == (shell / "extension.json").read_bytes()
        assert z.read("extension/integration.bash") == (shell / "integration.bash").read_bytes()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--importer", type=Path)
    with tempfile.TemporaryDirectory() as tmp:
        test(Path(tmp), parser.parse_args().importer)
    print("Portable package checks passed")
