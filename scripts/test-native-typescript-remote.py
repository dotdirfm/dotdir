"""Run the real S3 and WebDAV readers against disposable loopback fixtures."""

from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import subprocess
import sys
import threading
import tempfile
from urllib.parse import urlsplit


class Fixture(BaseHTTPRequestHandler):
    reads = 0

    @property
    def files(self):
        value = "'text'" if self.path.startswith("/dav") else "42"
        return {
            "slow.txt": "wait",
            "main.ts": "",
            "lib.ts": f"export const value = {value};",
            "tsconfig.json": '{"compilerOptions":{"types":[]}}',
        }

    def reply(self, status, body, kind="application/xml", size=None):
        data = body.encode()
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("ETag", '"fixture"')
        self.send_header("Last-Modified", "Wed, 01 Jan 2025 00:00:00 GMT")
        if size is not None:
            self.send_header("Content-Range", f"bytes 0-{len(data)-1}/{size}")
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(data)

    def do_PROPFIND(self):
        name = urlsplit(self.path).path.removeprefix("/dav/").strip("/")
        entries = [name] if name else ["", *self.files]
        if name and name not in self.files:
            return self.send_error(404)
        xml = '<D:multistatus xmlns:D="DAV:">'
        for key in entries:
            kind = "" if key else "<D:collection/>"
            size = len(self.files.get(key, ""))
            xml += (
                f"<D:response><D:href>/dav/{key}</D:href><D:propstat><D:prop>"
                f"<D:resourcetype>{kind}</D:resourcetype>"
                "<D:getlastmodified>Wed, 01 Jan 2025 00:00:00 GMT</D:getlastmodified>"
                f"<D:getcontentlength>{size}</D:getcontentlength>"
                "</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>"
            )
        self.reply(207, xml + "</D:multistatus>")

    def do_GET(self):
        url = urlsplit(self.path)
        if "list-type=" in url.query:
            entries = "".join(
                f"<Contents><Key>{k}</Key><Size>{len(v)}</Size>"
                "<LastModified>2025-01-01T00:00:00Z</LastModified></Contents>"
                for k, v in self.files.items()
            )
            return self.reply(
                200,
                "<ListBucketResult><IsTruncated>false</IsTruncated>"
                + entries
                + "</ListBucketResult>",
            )
        name = url.path.split("/")[-1]
        if name not in self.files:
            return self.send_error(404)
        if name == "slow.txt":
            started.touch()
            threading.Event().wait(15)
            return
        if url.path == "/bucket/lib.ts" and self.command == "GET":
            Fixture.reads += 1
        content = self.files[name]
        partial = "Range" in self.headers
        self.reply(
            206 if partial else 200,
            content,
            "text/plain",
            len(content) if partial else None,
        )

    do_HEAD = do_GET


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(
    ("127.0.0.1", 0), Fixture
) as server:
    started = Path(tmp) / "started"
    threading.Thread(target=server.serve_forever, daemon=True).start()
    subprocess.run(
        [
            "cargo",
            "test",
            "-p",
            "dotdir",
            "bundled_typescript_remote_mounts",
            "--",
            "--ignored",
            "--nocapture",
        ],
        check=True,
        env=dict(
            os.environ,
            DOTDIR_TEST_TS_STARTED=str(started),
            DOTDIR_TEST_BINARY=str(Path(sys.argv[1]).resolve()),
            DOTDIR_TEST_TS_HTTP=f"http://127.0.0.1:{server.server_port}",
        ),
    )
    assert Fixture.reads == 2, "Expected one initial read and one after invalidation"
