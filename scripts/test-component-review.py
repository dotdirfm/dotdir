"""Offline fixtures for the upstream review. No credentials or live repositories."""
import io
import json
import unittest
import urllib.error
from unittest.mock import patch
import zipfile

import component_review as review


class ReviewTests(unittest.TestCase):
    def test_inventory(self):
        names = {name for name, _, _ in review.inputs()}
        self.assertTrue({"catppuccin", "catppuccin-icons", "make", "just", "nginx", "Make parser", "html",
                         "zed_extension_api", "@microsoft/compose-language-service",
                         "@olrtg/emmet-language-server", "@tailwindcss/language-server"} <= names)

    def test_unchanged_tool_and_integrity_drift(self):
        def get(_):
            return b'{"name":"tool","version":"1","license":"MIT","dist":{"integrity":"abc"}}'
        self.assertEqual(review.npm("tool", "1", "abc", get)["status"], "unchanged")
        with self.assertRaisesRegex(ValueError, "integrity"):
            review.npm("tool", "1", "mismatch", get)

    def test_revoked_tag_and_rate_limit_are_never_success(self):
        for status, reason in ((404, "Revoked"), (429, "Rate limited"), (403, "Rate limited")):
            error = urllib.error.HTTPError("url", status, "", {"X-RateLimit-Remaining": "0"}, None)
            with patch("urllib.request.urlopen", side_effect=error):
                rows = list(review.review([("parser", review.parser, ())]))
            self.assertEqual(rows[0]["status"], "blocked")
            self.assertIn(reason, rows[0]["actions"][0])

    def test_moved_parser_tag_blocks_download(self):
        def read(url):
            if url.endswith("/latest"):
                return b'{"tag_name":"v1.1.1"}'
            self.assertIn("/commits/", url)
            return b'{"sha":"other"}'
        with self.assertRaisesRegex(ValueError, "tag moved"):
            review.parser(read)

    def test_comparison_includes_changed_grants_notices_and_hashes(self):
        def get(url):
            if url.endswith("/HEAD"):
                return json.dumps({"sha": "a" * 40}).encode()
            with io.BytesIO() as data:
                with zipfile.ZipFile(data, "w") as archive:
                    value = "new" if url.endswith("a" * 40) else "old"
                    archive.writestr("source/extension.toml", f'capabilities=["{value}"]')
                    archive.writestr("source/LICENSE", value)
                return data.getvalue()
        row = review.github("fixture", "demo/guest", "b" * 40, get=get)
        self.assertEqual(row["status"], "review")
        self.assertTrue({"grants", "notices", "digest"} <= row["changes"].keys())
        self.assertEqual(row["candidate"]["grants"]["capabilities"], ["new"])

    def test_compatibility_failure_is_blocking(self):
        for result in ("failure", "cancelled", "timeout"):
            self.assertEqual(review.baseline("worker", result)["status"], "blocked")
        self.assertEqual(review.baseline("worker", "skipped")["status"], "untested")

    def test_yanked_sdk(self):
        def get(_):
            return b'{"versions":[{"num":"0.7.0","yanked":true}]}'
        with self.assertRaisesRegex(ValueError, "yanked"):
            review.sdk("0.7.0", "checksum", get)


if __name__ == "__main__":
    unittest.main()
