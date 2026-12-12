import test from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:net";
import { once } from "node:events";
import { connect, DebugAdapterExecutable, DebugAdapterServer } from "../src/debug_transport.ts";

test(
  "DAP reads partial and coalesced UTF-8 frames and detects process exit",
  { timeout: 8000 },
  async () => {
    const message = { type: "event", event: "output", body: { output: "✓" } };
    const data = JSON.stringify(message);
    const frame = `Content-Length: ${Buffer.byteLength(data)}\r\n\r\n${data}`;
    const adapter = new DebugAdapterExecutable(process.execPath, [
      "-e",
      `
   process.stdin.once("data",()=>{
     const data=Buffer.from(${JSON.stringify(frame)});
     process.stdout.write(data.subarray(0,8));
     setImmediate(()=>{process.stdout.write(Buffer.concat([data.subarray(8),data]));process.stdin.destroy()});
   });
 `,
    ]);
    const seen = [];
    const { promise, resolve, reject } = Promise.withResolvers();
    const connection = connect(
      adapter,
      (msg) => seen.push(msg),
      (e) => (e ? reject(e) : resolve()),
    );
    try {
      connection.send({ seq: 1, type: "request", command: "initialize" });
      await promise;
      assert.deepEqual(seen, [message, message]);
    } finally {
      connection.dispose();
    }
  },
);
test("DAP rejects oversized payloads without waiting for the body", { timeout: 8000 }, async () => {
  const server = createServer((socket) => socket.end("Content-Length: 1000000000\r\n\r\n"));
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const { promise, resolve } = Promise.withResolvers();
  const connection = connect(
    new DebugAdapterServer(server.address().port),
    () => assert.fail(),
    resolve,
  );
  try {
    assert.match((await promise).message, /length/);
  } finally {
    connection.dispose();
    server.close();
  }
});
