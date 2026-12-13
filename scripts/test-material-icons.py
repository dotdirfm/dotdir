"""Integration checks for the reviewed Material Icons importer after npm ci."""
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
from zipfile import ZipFile

from marketplace_manifest import package

script = Path(__file__).with_name("package-material-icons.py")
port = runpy.run_path(str(script))


checker = runpy.run_path(str(script.with_name("check-material-icons.py")))


class Review(unittest.TestCase):
    def test_numeric_version_order_and_prereleases(self):
        release = checker["release"]
        self.assertGreater(release("5.100.0"), release("5.99.0"))
        with self.assertRaises(ValueError):
            release("6.0.0-beta.1")

    def test_review_only_commits_importer_inputs(self):
        before = json.loads(port["REVIEW"].read_bytes())
        after = dict(before, version="9.0.0", mappings={**before["mappings"], "default": "changed"})
        with patch.object(subprocess, "run") as run:
            checker["submit_review"]("codex/material-icons-9.0.0", before, after)
        commit, push, pr = run.call_args_list
        self.assertIn("--only", commit.args[0])
        self.assertEqual(commit.args[0][-4:], ["package.json", "package-lock.json", "upstream.json", "review.json"])
        self.assertEqual(push.args[0][-1], "HEAD:refs/heads/codex/material-icons-9.0.0")
        self.assertIn("--draft", pr.args[0])
        self.assertIn("| mappings | 0 | 1 | 0 |", pr.kwargs["input"])
        with self.assertRaises(ValueError):
            checker["review_body"](before, dict(after, licenseSHA256="modified"))

    def test_dirty_checkout_has_no_side_effects(self):
        with patch.object(subprocess, "check_output", return_value=" M README.md") as output:
            with self.assertRaises(SystemExit):
                checker["start_review"]("9.0.0")
        output.assert_called_once()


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
                self.assertIn("extension/NOTICE.txt", z.namelist())
                self.assertIn("extension/LICENSE-APACHE.txt", z.namelist())
                properties = manifest["contributes"]["configuration"]["properties"]
                upstream = json.loads(subprocess.check_output(
                    ["node", "generate.mjs"], cwd=port["SOURCE"]))
                self.assertTrue(upstream["settings"].keys() <= properties.keys())
                targets = {**upstream["packs"], "none": upstream["none"]}
                for entry in manifest["contributes"]["iconThemes"]:
                    theme = json.loads(z.read("extension/" + entry["path"]))
                    settings = theme["customization"]
                    self.assertEqual(set(settings["variants"]),
                                     set(properties["material-icon-theme.activeIconPack"]["enum"]))
                    for pack, delta in settings["variants"].items():
                        for key, entries in delta.items():
                            effective = {**theme[key], **entries}
                            self.assertEqual({k:v for k,v in effective.items() if v},
                                             targets[pack][key], (entry["id"], pack, key))
                    for icon in theme["iconDefinitions"].values():
                        z.getinfo("extension/icons/" + Path(icon["iconPath"]).name)


if __name__ == "__main__":
    unittest.main()
