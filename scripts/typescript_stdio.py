"""Small synchronous LSP client for the TypeScript smoke test and benchmark."""

import json


class Client:
    def __init__(self, server):
        self.server = server

    def send(self, **message):
        data = json.dumps(dict(jsonrpc="2.0", **message)).encode()
        self.server.stdin.write(f"Content-Length: {len(data)}\r\n\r\n".encode() + data)
        self.server.stdin.flush()

    def request(self, method, params):
        self.send(
            id=1, method=method, **({} if params is None else dict(params=params))
        )
        while True:
            headers = {}
            while (line := self.server.stdout.readline()) != b"\r\n":
                if not line:
                    raise EOFError("TypeScript server closed its output")
                key, value = line.split(b":", 1)
                headers[key.lower()] = value
            msg = json.loads(self.server.stdout.read(int(headers[b"content-length"])))
            if "method" not in msg:
                assert msg.get("id") == 1 and "result" in msg, msg
                return msg["result"]
            if "id" in msg:
                result = (
                    [None for _ in msg["params"]["items"]]
                    if msg["method"] == "workspace/configuration"
                    else None
                )
                self.send(id=msg["id"], result=result)
