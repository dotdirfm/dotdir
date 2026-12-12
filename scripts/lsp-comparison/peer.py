"""Small, deterministic stdio peer shared by both client probes."""
import json
import sys


def receive():
    size = None
    while (line := sys.stdin.buffer.readline()) != b"\r\n":
        assert line
        if line.startswith(b"Content-Length:"):
            size = int(line.split(b":")[1])
    assert size is not None
    return json.loads(sys.stdin.buffer.read(size))


def send(**fields):
    data = json.dumps(dict(jsonrpc="2.0", **fields)).encode()
    sys.stdout.buffer.write(f"Content-Length: {len(data)}\r\n\r\n".encode() + data)
    sys.stdout.buffer.flush()


init = receive()
assert init["method"] == "initialize"
send(id=init["id"], result={"capabilities": {"completionProvider": {}}})
assert receive()["method"] == "initialized"
assert receive()["method"] == "textDocument/didOpen"
send(id=42, method="dotdir/probe", params={"value": 7})
pending = []
while True:
    msg = receive()
    if "result" in msg:
        assert msg["id"] == 42 and msg["result"] == {"value": 7}
        break
    assert len(pending) < 2
    pending.append(msg)
items = [{"label": f"entry_{i}", "kind": 3} for i in range(32)]
for version in range(2, 502):
    edit = pending.pop(0) if pending else receive()
    assert edit["method"] == "textDocument/didChange"
    assert edit["params"]["textDocument"]["version"] == version
    req = pending.pop(0) if pending else receive()
    assert req["method"] == "textDocument/completion"
    send(id=req["id"], result=items)
shutdown = receive()
assert shutdown["method"] == "shutdown"
send(id=shutdown["id"], result=None)
assert receive()["method"] == "exit"
