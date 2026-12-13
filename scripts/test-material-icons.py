"""Integration checks for the reviewed Material Icons importer after npm ci."""
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from zipfile import ZipFile

from marketplace_manifest import package

script = Path(__file__).with_name("package-material-icons.py")
port = runpy.run_path(str(script))


class MaterialIcons(unittest.TestCase):
    def test_external_resources_and_script_rejected(self):
        for body in ('<script/>', '<use href="file:///secret"/>',
                     '<path onload="bad()"/>', '<rect fill="url(https://example.org)"/>',
                     '<foreignObject/>', '<image href="data:text/html,test"/>'):
            with self.subTest(body=body), self.assertRaises(ValueError):
                port["check_svg"](f'<svg xmlns="http://www.w3.org/2000/svg">{body}</svg>'.encode())

    def test_offline_package(self):
        with tempfile.TemporaryDirectory() as tmp:
            def generate():
                subprocess.run([sys.executable, script, "--out", tmp], check=True)
                return next(Path(tmp).glob("*.dotdirext"))
            archive = generate()
            self.assertEqual(archive.read_bytes(), generate().read_bytes())
            manifest = package(archive)
            self.assertEqual(manifest["runtime"], "declarative")
            with ZipFile(archive) as z:
                self.assertEqual(z.read("extension/LICENSE.txt"),
                                 (port["DEPENDENCY"] / "LICENSE").read_bytes())
                upstream = json.loads((port["DEPENDENCY"] / "dist/material-icons.json").read_bytes())
                theme = json.loads(z.read("extension/themes/default.json"))
                for key in ("fileNames", "fileExtensions", "folderNames", "folderNamesExpanded", "languageIds"):
                    self.assertEqual(theme[key], upstream[key], key)
                self.assertIn("extension/icon.png", z.namelist())
                self.assertFalse(any(n.endswith((".js", ".mjs", "package.json")) for n in z.namelist()))
                for entry in manifest["contributes"]["iconThemes"]:
                    theme = json.loads(z.read("extension/" + entry["path"]))
                    for icon in theme["iconDefinitions"].values():
                        z.getinfo("extension/icons/" + Path(icon["iconPath"]).name)


if __name__ == "__main__":
    unittest.main()
