"""Exercise both catalog entry points with a disposable HTTPS registry."""
import http.server
import os
from pathlib import Path
import ssl
import subprocess
import tempfile
import threading

requests = []


class Registry(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        requests.append(self.path)
        if self.path.startswith("/api/-/search?"):
            self.send_response(200)
            body = b'{"extensions":[{"namespace":"example","name":"private","version":"1.0.0"}],"totalSize":1}'
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif self.path == "/api/redirect":
            self.send_response(302)
            self.send_header("Location", f"https://localhost:{self.server.server_port}/denied")
            self.end_headers()
        else:
            self.send_error(403)


with tempfile.TemporaryDirectory() as temp, http.server.HTTPServer(("127.0.0.1", 0), Registry) as server:
    cert, key = Path(temp, "cert.pem"), Path(temp, "key.pem")
    ca, ca_key = Path(temp, "ca.pem"), Path(temp, "ca.key")
    csr, ext = Path(temp, "leaf.csr"), Path(temp, "leaf.ext")
    ext.write_text("subjectAltName=IP:127.0.0.1,DNS:localhost\nbasicConstraints=critical,CA:FALSE\nextendedKeyUsage=serverAuth\nkeyUsage=digitalSignature,keyEncipherment\n")

    def openssl(*args):
        subprocess.run(["openssl", *args], check=True, stderr=subprocess.DEVNULL)

    openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", ca_key,
            "-out", ca, "-days", "1", "-subj", "/CN=DotDir test CA",
            "-addext", "basicConstraints=critical,CA:TRUE")
    openssl("req", "-new", "-newkey", "rsa:2048", "-nodes", "-keyout", key,
            "-out", csr, "-subj", "/CN=localhost")
    openssl("x509", "-req", "-in", csr, "-CA", ca, "-CAkey", ca_key,
            "-CAcreateserial", "-days", "1", "-extfile", ext, "-out", cert)
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain(cert, key)
    server.socket = tls.wrap_socket(server.socket, server_side=True)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    subprocess.run(["cargo", "test", "--locked", "-p", "dotdir", "--bin", "dotdir",
                    "isolated_private_catalog", "--", "--ignored"], check=True,
                   env=dict(os.environ, DOTDIR_TEST_CATALOG_CA=str(ca),
                            DOTDIR_TEST_CATALOG=f"https://127.0.0.1:{server.server_port}"))
    assert len(requests) == 3 and requests[-1] == "/api/redirect", requests
