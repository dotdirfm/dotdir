import { spawn } from "node:child_process";
import { createConnection } from "node:net";
import type { Readable, Writable } from "node:stream";
import type * as vscode from "vscode";

export class DebugAdapterInlineImplementation {
  readonly implementation: vscode.DebugAdapter;
  constructor(implementation: vscode.DebugAdapter) {
    this.implementation = implementation;
  }
}
export class DebugAdapterExecutable {
  readonly command: string;
  readonly args: string[];
  readonly options?: vscode.DebugAdapterExecutableOptions;
  constructor(
    command: string,
    args: string[] = [],
    options?: vscode.DebugAdapterExecutableOptions,
  ) {
    this.command = command;
    this.args = args;
    this.options = options;
  }
}
export class DebugAdapterServer {
  readonly port: number;
  readonly host?: string;
  constructor(port: number, host?: string) {
    this.port = port;
    this.host = host;
  }
}
export class DebugAdapterNamedPipeServer {
  readonly path: string;
  constructor(path: string) {
    this.path = path;
  }
}
export type Message = Record<string, unknown>;
export type Connection = { send: (message: Message) => void; dispose: () => void };
const limit = 8 * 1024 * 1024;
export function connect(
  descriptor: vscode.DebugAdapterDescriptor,
  receive: (m: Message) => void,
  exit: (error?: Error, code?: number, signal?: string) => void,
): Connection {
  if (descriptor instanceof DebugAdapterInlineImplementation) {
    const adapter = descriptor.implementation;
    const events = adapter.onDidSendMessage((message) => receive(message as Message));
    return {
      send: (message) => adapter.handleMessage(message),
      dispose() {
        events.dispose();
        adapter.dispose();
      },
    };
  }
  let input: Readable, output: Writable, dispose: () => void;
  if (descriptor instanceof DebugAdapterExecutable) {
    const child = spawn(descriptor.command, descriptor.args, {
      stdio: "pipe",
      windowsHide: true,
      cwd: descriptor.options?.cwd,
      env: { ...process.env, ...descriptor.options?.env },
    });
    input = child.stdout;
    output = child.stdin;
    child.stderr.resume();
    child.once("error", (err) => exit(err));
    child.once("close", (code, signal) => exit(undefined, code ?? undefined, signal ?? undefined));
    dispose = () => {
      child.stdin.end();
      if (child.exitCode === null) child.kill();
    };
  } else {
    const stream =
      descriptor instanceof DebugAdapterNamedPipeServer
        ? createConnection(descriptor.path)
        : descriptor instanceof DebugAdapterServer
          ? createConnection(descriptor.port, descriptor.host ?? "127.0.0.1")
          : undefined;
    if (!stream) throw Error("Unknown debug transport");
    input = output = stream;
    dispose = () => stream.destroy();
  }
  let bytes = Buffer.alloc(0);
  input.once("error", (e) => exit(e));
  output.once("error", (e) => exit(e));
  input.once("end", () => exit());
  input.on("data", (chunk: Buffer) => {
    try {
      bytes = Buffer.concat([bytes, chunk]);
      while (bytes.length) {
        const end = bytes.indexOf("\r\n\r\n");
        if (end < 0 && bytes.length <= 8192) return;
        if (end < 0 || end > 8192) throw Error("Invalid DAP header");
        const len = Number(
          /^Content-Length:\s*(\d+)\s*$/im.exec(bytes.toString("ascii", 0, end))?.[1],
        );
        if (!Number.isSafeInteger(len) || len < 1 || len > limit) throw Error("Invalid DAP length");
        const next = end + 4 + len;
        if (next > bytes.length) return;
        const msg = JSON.parse(bytes.toString("utf8", end + 4, next));
        bytes = bytes.subarray(next);
        receive(msg);
      }
    } catch (e) {
      exit(e instanceof Error ? e : Error(String(e)));
    }
  });
  return {
    send(message) {
      const data = Buffer.from(JSON.stringify(message));
      if (data.length > limit || output.writableLength > limit)
        throw Error("Debug adapter output queue full");
      output.write(Buffer.concat([Buffer.from(`Content-Length: ${data.length}\r\n\r\n`), data]));
    },
    dispose,
  };
}
