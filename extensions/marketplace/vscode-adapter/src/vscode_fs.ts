import { AsyncLocalStorage } from "node:async_hooks";
import { createHash } from "node:crypto";
import { existsSync, watch } from "node:fs";
import * as localFiles from "node:fs/promises";
import { isAbsolute, matchesGlob, posix, relative, resolve, sep } from "node:path";
import type * as vscode from "vscode";
import { commandLog, Disposable, EventEmitter } from "./events";
import { serviceFrame } from "./extension_window";
import { activatePackage, api, extensions, languageSession, send, Uri } from "./vscode_host";

class FileSystemError extends Error {
  declare name: string;
  declare code: string;

  constructor(message: unknown, code = "Unknown") {
    super(String(message ?? code));
    this.name = this.code = code;
  }
  static FileExists(uri: vscode.Uri) {
    return new FileSystemError(uri?.toString() ?? "FileExists", "FileExists");
  }
  static FileNotFound(uri: vscode.Uri) {
    return new FileSystemError(uri?.toString() ?? "FileNotFound", "FileNotFound");
  }
  static FileNotADirectory(uri: vscode.Uri) {
    return new FileSystemError(uri?.toString() ?? "FileNotADirectory", "FileNotADirectory");
  }
  static FileIsADirectory(uri: vscode.Uri) {
    return new FileSystemError(uri?.toString() ?? "FileIsADirectory", "FileIsADirectory");
  }
  static NoPermissions(uri: vscode.Uri) {
    return new FileSystemError(uri?.toString() ?? "NoPermissions", "NoPermissions");
  }
  static Unavailable(uri: vscode.Uri | string) {
    return new FileSystemError(uri?.toString() ?? "Unavailable", "Unavailable");
  }
}
const fileTypes = { Unknown: 0, File: 1, Directory: 2, SymbolicLink: 64 };
type FileProvider = {
  watches: Map<number, vscode.Disposable>;
  provider: vscode.FileSystemProvider;
  readonly: boolean;
  watch?: vscode.Disposable;
};
type Change = { type: number; uri: string };
type FileCall = { uri: string } & (
  | { method: "stat" | "readDirectory" | "createDirectory" | "panelDirectory" }
  | { method: "readFile"; limit?: number }
  | { method: "saveDocument"; data: string; digest: string }
  | { method: "writeFile"; data: string; options?: { create?: boolean; overwrite?: boolean } }
  | { method: "delete"; options?: { recursive?: boolean; useTrash?: boolean } }
  | { method: "rename" | "copy"; target: string; options?: { overwrite?: boolean } }
);
type FileMessage =
  | { op: "changed"; changes: Change[] }
  | { op: "watch"; id: number; scheme: string; uri: string }
  | { op: "unwatch"; id: number; scheme: string }
  | { op: "result"; id: number; error?: string; code?: string; value?: unknown }
  | { op: "cancel"; id: number }
  | { op: "call"; id: number; params: FileCall };
const fileProviders = new Map<string, FileProvider>();
function fileErrorCode(error: unknown) {
  return error && typeof error === "object" && "code" in error && typeof error.code === "string"
    ? error.code
    : undefined;
}
const filesystemReplies = new Map();
let nextFilesystemId = 0;
function filesystemSend(payload: Record<string, unknown>) {
  const message = serviceFrame(payload);
  if (languageSession) languageSession.send({ method: "dotdir/filesystem", params: message });
  else send({ type: "filesystem", message });
}
function filesystemRequest<T = unknown>(params: Record<string, unknown>): Promise<T> {
  const id = ++nextFilesystemId;
  return new Promise((resolve, reject) => {
    filesystemReplies.set(id, { resolve, reject });
    filesystemSend({ op: "request", id, params });
  });
}

function registerFileSystemProvider(
  scheme: string,
  provider: vscode.FileSystemProvider,
  options: { isCaseSensitive?: boolean; isReadonly?: boolean | vscode.MarkdownString } = {},
) {
  if (
    !/^[a-z][a-z0-9+.-]*$/.test(scheme) ||
    ["file", "ext-logs", "ftp", "webdav", "smb", "s3"].includes(scheme) ||
    fileProviders.has(scheme)
  )
    throw new Error(`Unavailable filesystem scheme: ${scheme}`);
  const record: FileProvider = { watches: new Map(), provider, readonly: !!options.isReadonly };
  fileProviders.set(scheme, record);
  filesystemSend({ op: "register", scheme, readonly: record.readonly });
  const listener = provider.onDidChangeFile?.((events) => {
    const changes = events
      .filter((e) => e.uri.scheme === scheme)
      .map((e) => ({ type: e.type, uri: e.uri.toString() }));
    if (!changes.length) return;
    deliverChanges(changes);
    filesystemSend({ op: "changed", scheme, changes });
  });
  return {
    dispose() {
      if (fileProviders.get(scheme) !== record) return;
      listener?.dispose();
      record.watch?.dispose();
      for (const watch of record.watches.values()) watch.dispose();
      fileProviders.delete(scheme);
      filesystemSend({ op: "dispose", scheme });
    },
  };
}

const fileKind = (
  info: Pick<import("node:fs").Stats, "isDirectory" | "isFile" | "isSymbolicLink">,
) => (info.isDirectory() ? 2 : info.isFile() ? 1 : info.isSymbolicLink() ? 64 : 0);
// Older protocol-3 desktops only handle rename. Capture once before activation.
const desktopMutations = process.env.DOTDIR_LOCAL_MUTATIONS === "1";
delete process.env.DOTDIR_LOCAL_MUTATIONS;
const localProvider = {
  async stat(uri: vscode.Uri) {
    const link = await localFiles.lstat(uri.fsPath);
    const info = link.isSymbolicLink() ? await localFiles.stat(uri.fsPath).catch(() => link) : link;
    return {
      type: fileKind(info) | (link.isSymbolicLink() ? 64 : 0),
      size: info.size,
      mtime: info.mtimeMs,
      ctime: info.ctimeMs,
    };
  },
  readFile: (uri: vscode.Uri) => localFiles.readFile(uri.fsPath),
  async readDirectory(uri: vscode.Uri): Promise<[string, vscode.FileType][]> {
    return (await localFiles.readdir(uri.fsPath, { withFileTypes: true })).map((entry) => [
      entry.name,
      fileKind(entry),
    ]);
  },
  async writeFile(uri: vscode.Uri, data: Uint8Array) {
    await localFiles.mkdir(resolve(uri.fsPath, ".."), { recursive: true });
    await localFiles.writeFile(uri.fsPath, data);
  },
  async createDirectory(uri: vscode.Uri) {
    await localFiles.mkdir(uri.fsPath, { recursive: true });
  },
  async delete(uri: vscode.Uri, { recursive }: { recursive: boolean }) {
    if (!recursive && (await localFiles.lstat(uri.fsPath)).isDirectory())
      await localFiles.rmdir(uri.fsPath);
    else await localFiles.rm(uri.fsPath, { recursive: !!recursive });
  },
  async copy(uri: vscode.Uri, target: vscode.Uri, { overwrite = false }) {
    if (!overwrite) {
      try {
        await localFiles.lstat(target.fsPath);
        throw FileSystemError.FileExists(target);
      } catch (error) {
        if (fileErrorCode(error) !== "ENOENT") throw error;
      }
    }
    await localFiles.cp(uri.fsPath, target.fsPath, {
      recursive: true,
      force: overwrite,
      errorOnExist: !overwrite,
      verbatimSymlinks: true,
    });
  },
};

type Operations = Pick<
  vscode.FileSystemProvider,
  "stat" | "readFile" | "readDirectory" | "writeFile" | "delete" | "createDirectory" | "copy"
> &
  Partial<Pick<vscode.FileSystemProvider, "rename">>;
function requireWritable(record: { readonly?: boolean }, uri: vscode.Uri) {
  if (record.readonly) throw FileSystemError.NoPermissions(uri);
}
function transfer(
  provider: Operations,
  method: "copy" | "rename",
  uri: vscode.Uri,
  target: vscode.Uri,
  overwrite: boolean,
) {
  if (!provider[method]) throw FileSystemError.Unavailable(`${method} on ${uri}`);
  return provider[method](uri, target, { overwrite });
}
async function workspaceFileCall<T>(
  uri: vscode.Uri,
  call: FileCall,
  run: (p: Operations) => T | PromiseLike<T>,
): Promise<T> {
  try {
    if ("target" in call && uri.scheme !== Uri.parse(call.target, true).scheme)
      throw FileSystemError.Unavailable("Transfer between filesystem schemes");
    if (call.method === "delete" && call.options?.useTrash)
      throw FileSystemError.Unavailable("Trash is unavailable through workspace.fs");
    const record = fileProviders.get(uri.scheme);
    if (record) {
      if (!["stat", "readDirectory", "readFile"].includes(call.method))
        requireWritable(record, uri);
      return await run(record.provider);
    }
    if (
      uri.scheme === "file" &&
      call.method !== "rename" &&
      (!desktopMutations || ["stat", "readFile", "readDirectory"].includes(call.method))
    )
      return await run(localProvider);
    return await filesystemRequest<T>(call);
  } catch (error) {
    const codes: Record<string, string> = {
      ENOENT: "FileNotFound",
      EEXIST: "FileExists",
      EACCES: "NoPermissions",
      EPERM: "NoPermissions",
      ENOTDIR: "FileNotADirectory",
      EISDIR: "FileIsADirectory",
    };
    const code = codes[fileErrorCode(error) ?? ""];
    if (code) throw new FileSystemError(error instanceof Error ? error.message : error, code);
    throw error;
  }
}
const workspaceFs = {
  stat: (uri: vscode.Uri) =>
    workspaceFileCall(uri, { method: "stat", uri: uri.toString() }, (p) => p.stat(uri)),
  readDirectory: (uri: vscode.Uri) =>
    workspaceFileCall(uri, { method: "readDirectory", uri: uri.toString() }, (p) =>
      p.readDirectory(uri),
    ),
  async readFile(uri: vscode.Uri) {
    const value = await workspaceFileCall<Uint8Array | string>(
      uri,
      { method: "readFile", uri: uri.toString() },
      (p) => p.readFile(uri),
    );
    return typeof value === "string" ? Buffer.from(value, "base64") : value;
  },
  writeFile(uri: vscode.Uri, data: Uint8Array) {
    const options = { create: true, overwrite: true };
    return workspaceFileCall(
      uri,
      {
        method: "writeFile",
        uri: uri.toString(),
        get data() {
          return Buffer.from(data).toString("base64");
        },
        options,
      },
      (p) => p.writeFile(uri, data, options),
    );
  },
  createDirectory: (uri: vscode.Uri) =>
    workspaceFileCall(uri, { method: "createDirectory", uri: uri.toString() }, (p) =>
      p.createDirectory(uri),
    ),
  delete: (uri: vscode.Uri, options: { recursive?: boolean; useTrash?: boolean } = {}) =>
    workspaceFileCall(uri, { method: "delete", uri: uri.toString(), options }, (p) =>
      p.delete(uri, { recursive: !!options.recursive }),
    ),
  rename: (uri: vscode.Uri, target: vscode.Uri, options: { overwrite?: boolean } = {}) =>
    workspaceFileCall(
      uri,
      { method: "rename", uri: uri.toString(), target: target.toString(), options },
      (p) => transfer(p, "rename", uri, target, !!options.overwrite),
    ),
  copy: (uri: vscode.Uri, target: vscode.Uri, options: { overwrite?: boolean } = {}) =>
    workspaceFileCall(
      uri,
      { method: "copy", uri: uri.toString(), target: target.toString(), options },
      (p) => transfer(p, "copy", uri, target, !!options.overwrite),
    ),
  isWritableFileSystem: (scheme: string) =>
    scheme === "file" ||
    (fileProviders.has(scheme)
      ? !fileProviders.get(scheme)!.readonly
      : scheme === "ext-logs"
        ? false
        : undefined),
};

const pendingFileCalls = new Set();
async function receiveFilesystem(message: FileMessage) {
  const { op } = message;
  if (op === "changed") return deliverChanges(message.changes);
  const { id } = message;
  if (op === "watch" || op === "unwatch") {
    const record = fileProviders.get(message.scheme);
    if (!record) return;
    record.watches.get(id)?.dispose();
    record.watches.delete(id);
    if (op === "watch") {
      const handle = startWatch(record, Uri.parse(message.uri, true));
      if (handle) record.watches.set(id, handle);
    }
    return;
  }
  if (op === "result") {
    const reply = filesystemReplies.get(id);
    filesystemReplies.delete(id);
    if (message.error) reply?.reject(new FileSystemError(message.error, message.code));
    else reply?.resolve(message.value);
    return;
  }
  if (op === "cancel") {
    pendingFileCalls.delete(id);
    return;
  }
  if (op !== "call") return;
  const { params } = message;
  pendingFileCalls.add(id);
  const active = () => pendingFileCalls.has(id);
  try {
    const uri = Uri.parse(params.uri, true);
    let record = fileProviders.get(uri.scheme);
    if (!record) {
      const owner = [...extensions.values()].find((ext) =>
        ext.metadata.packageJSON.activationEvents?.includes(`onFileSystem:${uri.scheme}`),
      );
      if (owner) await activatePackage(owner);
      if (!active()) return;
      record = fileProviders.get(uri.scheme);
    }
    if (!record) throw FileSystemError.Unavailable(uri);
    const { method } = params;
    let value;
    if (method === "saveDocument") {
      const before = await record.provider.readFile(uri);
      if (!active() || fileProviders.get(uri.scheme) !== record)
        throw FileSystemError.Unavailable(uri);
      if (createHash("sha256").update(before).digest("hex") !== params.digest)
        throw new Error("The file changed after it was opened. Your edits are still open.");
      requireWritable(record, uri);
      await record.provider.writeFile(uri, Buffer.from(params.data, "base64"), {
        create: false,
        overwrite: true,
      });
    } else if (method === "panelDirectory") {
      record.watch ??= record.provider.watch?.(Uri.from({ scheme: uri.scheme, path: "/" }), {
        recursive: true,
        excludes: [],
      });
      const entries = await record.provider.readDirectory(uri);
      value = [];
      for (let i = 0; i < entries.length; i += 16) {
        if (!active() || fileProviders.get(uri.scheme) !== record)
          throw FileSystemError.Unavailable(uri);
        const listed = await Promise.all(
          entries.slice(i, i + 16).map(async ([name, type]) => {
            if (!name || name === "." || name === ".." || /[/\\]/.test(name))
              throw new Error(`Invalid filesystem entry: ${name}`);
            let info;
            try {
              info = await record.provider.stat(Uri.joinPath(uri, name));
            } catch {
              /* Entries can disappear while listing. */
            }
            return {
              name,
              directory: !!((info?.type ?? type) & 2),
              size: info?.size ?? 0,
              modifiedMs: Math.max(0, Math.trunc(info?.mtime ?? 0)),
            };
          }),
        );
        value.push(...listed);
      }
    } else {
      const provider = record.provider;
      switch (method) {
        case "stat": {
          const { type, size, ctime, mtime, permissions } = await provider.stat(uri);
          value = { type, size, ctime, mtime, permissions };
          break;
        }
        case "readDirectory":
          value = await provider.readDirectory(uri);
          break;
        case "readFile": {
          const bytes = await provider.readFile(uri);
          if (params.limit !== undefined && bytes.byteLength > params.limit)
            throw Error("File exceeds the requested read limit");
          value = Buffer.from(bytes).toString("base64");
          break;
        }
        case "createDirectory":
          requireWritable(record, uri);
          await provider.createDirectory(uri);
          break;
        case "delete":
          requireWritable(record, uri);
          await provider.delete(uri, { recursive: !!params.options?.recursive });
          break;
        case "writeFile":
          requireWritable(record, uri);
          await provider.writeFile(uri, Buffer.from(params.data, "base64"), {
            create: !!params.options?.create,
            overwrite: !!params.options?.overwrite,
          });
          break;
        case "rename":
        case "copy":
          requireWritable(record, uri);
          await transfer(
            provider,
            method,
            uri,
            Uri.parse(params.target, true),
            !!params.options?.overwrite,
          );
          break;
        default:
          throw FileSystemError.Unavailable("Unknown filesystem operation");
      }
    }
    if (active()) filesystemSend({ op: "result", id, value });
  } catch (error) {
    if (active())
      filesystemSend({
        op: "result",
        id,
        error: error instanceof Error ? error.message : String(error),
        code: fileErrorCode(error),
      });
  } finally {
    pendingFileCalls.delete(id);
  }
}

function pathMatches(
  glob: vscode.GlobPattern | { base: string; pattern: string; baseUri?: vscode.Uri },
  path: string,
) {
  if (typeof glob !== "string") {
    const base = glob.baseUri?.fsPath ?? glob.base;
    if (!base) return false;
    path = relative(base, path);
    if (path === ".." || path.startsWith(`..${sep}`) || isAbsolute(path)) return false;
    glob = glob.pattern;
  }
  return (
    matchesGlob(path.split(sep).join("/"), glob) ||
    (isAbsolute(path) && matchesGlob(path.slice(1).split(sep).join("/"), glob))
  );
}

class RelativePattern {
  declare baseUri: vscode.Uri;
  declare base: string;
  declare pattern: string;

  constructor(base: vscode.WorkspaceFolder | vscode.Uri | string, pattern: string) {
    this.baseUri =
      typeof base === "string" ? Uri.file(base) : ((base as vscode.WorkspaceFolder).uri ?? base);
    this.base = this.baseUri.fsPath;
    this.pattern = pattern;
  }
}

function searchRoots(pattern: vscode.GlobPattern) {
  if (typeof pattern !== "string") return [pattern.baseUri ?? Uri.file(pattern.base)];
  return (api.workspace.workspaceFolders ?? []).map((folder) => folder.uri);
}

function matchesUri(
  root: vscode.Uri,
  pattern: vscode.GlobPattern,
  uri: vscode.Uri,
  directory = false,
) {
  const base = typeof pattern === "string" ? root : (pattern.baseUri ?? Uri.file(pattern.base));
  if (base.scheme !== uri.scheme || base.authority !== uri.authority) return false;
  const path = posix.relative(base.path || "/", uri.path);
  if (path === ".." || path.startsWith("../")) return false;
  const glob = typeof pattern === "string" ? pattern : pattern.pattern;
  return (
    matchesGlob(path, glob) ||
    (directory && glob.endsWith("/**") && matchesGlob(path, glob.slice(0, -3)))
  );
}

async function findFiles(
  include: vscode.GlobPattern,
  exclude: vscode.GlobPattern | null,
  maxResults = Infinity,
  token: vscode.CancellationToken,
) {
  const defaults = api.workspace.getConfiguration("files").get<Record<string, unknown>>("exclude");
  const exclusions =
    exclude === undefined
      ? Object.entries({ "**/.git": true, ...defaults })
          .filter(([, v]) => v === true)
          .map(([k]) => k)
      : exclude === null
        ? []
        : [exclude];
  const found = [];
  for (const root of searchRoots(include)) {
    const pending = [root];
    while (pending.length && found.length < maxResults && !token?.isCancellationRequested) {
      const dir = pending.pop()!;
      let entries;
      try {
        entries = await workspaceFs.readDirectory(dir);
      } catch (error) {
        if (
          [
            "ENOENT",
            "EACCES",
            "EPERM",
            "ENOTDIR",
            "FileNotFound",
            "FileNotADirectory",
            "NoPermissions",
            "Unavailable",
          ].includes(fileErrorCode(error) ?? "")
        )
          continue;
        throw error;
      }
      for (const [name, kind] of entries) {
        if (token?.isCancellationRequested || found.length >= maxResults) break;
        if (!name || name === "." || name === ".." || name.includes("/")) continue;
        const uri = Uri.joinPath(dir.path ? dir : dir.with({ path: "/" }), name);
        const directory = !!(kind & fileTypes.Directory);
        if (exclusions.some((pattern) => matchesUri(root, pattern, uri, directory))) continue;
        if (directory && !(kind & fileTypes.SymbolicLink)) pending.push(uri);
        else if (!directory && matchesUri(root, include, uri)) {
          const type =
            kind === fileTypes.SymbolicLink
              ? ((await workspaceFs.stat(uri).catch(() => undefined))?.type ?? 0)
              : kind;
          if (type & fileTypes.File) found.push(uri);
        }
      }
    }
  }
  return token?.isCancellationRequested ? [] : found;
}

const virtualWatchers = new Set<(type: number, uri: vscode.Uri) => void>();
function deliverChanges(changes: Change[] = []) {
  for (const event of changes) {
    const uri = Uri.parse(event.uri, true);
    for (const handler of virtualWatchers) handler(event.type, uri);
  }
}
function startWatch(record: FileProvider, uri: vscode.Uri) {
  try {
    return record.provider.watch?.(uri, { recursive: true, excludes: [] });
  } catch (error) {
    console.error(error);
  }
}
function subscribeWatch(root: vscode.Uri, callback: (type: number, uri: vscode.Uri) => void) {
  const id = ++nextFilesystemId;
  const scheme = root.scheme;
  const record = fileProviders.get(scheme);
  virtualWatchers.add(callback);
  const handle = record && startWatch(record, root);
  if (!record) filesystemSend({ op: "watch", scheme, id, uri: root.toString() });
  return {
    dispose() {
      if (!virtualWatchers.delete(callback)) return;
      handle?.dispose();
      if (!record) filesystemSend({ op: "unwatch", scheme, id });
    },
  };
}

function createFileSystemWatcher(
  pattern: vscode.GlobPattern,
  ignoreCreate: boolean,
  ignoreChange: boolean,
  ignoreDelete: boolean,
) {
  const create = new EventEmitter<vscode.Uri>(),
    change = new EventEmitter<vscode.Uri>(),
    remove = new EventEmitter<vscode.Uri>();
  const locations = searchRoots(pattern);
  const roots = locations
    .filter((uri: vscode.Uri) => uri.scheme === "file")
    .map((uri: vscode.Uri) => uri.fsPath);
  const subscriptions = locations
    .filter((uri: vscode.Uri) => uri.scheme !== "file")
    .map((root: vscode.Uri) =>
      subscribeWatch(root, (type: number, uri: vscode.Uri) => {
        if (!matchesUri(root, pattern, uri)) return;
        if (type === 1 && !ignoreChange) change.fire(uri);
        if (type === 2 && !ignoreCreate) create.fire(uri);
        if (type === 3 && !ignoreDelete) remove.fire(uri);
      }),
    );
  const entries = new Map();
  const matches = (root: string, path: string) =>
    pathMatches(typeof pattern === "string" ? { base: root, pattern } : pattern, path);
  // macOS may report an in-place write as "rename". Text edits target known
  // existing files, including closed importers the watcher has never observed.
  const writes = languageSession?.beforeWorkspaceWrite.event((path: string) => {
    if (roots.some((root: string) => root && matches(root, path))) entries.set(path, true);
  });
  const watchers = roots.flatMap((root: string) => {
    if (!root) return [];
    try {
      const watcher = watch(root, { recursive: true, persistent: false }, (event, name) => {
        if (!name) return;
        const path = resolve(root, name);
        if (!matches(root, path)) return;
        const uri = Uri.file(path);
        if (event === "change" || (entries.get(path) && existsSync(path))) {
          entries.set(path, true);
          if (!ignoreChange) change.fire(uri);
        } else if (existsSync(path)) {
          entries.set(path, true);
          if (!ignoreCreate) create.fire(uri);
        } else {
          entries.delete(path);
          if (!ignoreDelete) remove.fire(uri);
        }
      });
      watcher.on("error", (error) => console.error(error));
      languageSession?.readers.add(watcher);
      return [watcher];
    } catch (error) {
      console.error(error);
      return [];
    }
  });
  return {
    ignoreCreateEvents: !!ignoreCreate,
    ignoreChangeEvents: !!ignoreChange,
    ignoreDeleteEvents: !!ignoreDelete,
    onDidCreate: create.event,
    onDidChange: change.event,
    onDidDelete: remove.event,
    dispose: () => {
      writes?.dispose();
      for (const sub of subscriptions) sub.dispose();
      for (const watcher of watchers) {
        watcher.close();
        languageSession?.readers.delete(watcher);
      }
      create.dispose();
      change.dispose();
      remove.dispose();
    },
  };
}

export {
  AsyncLocalStorage,
  commandLog,
  createFileSystemWatcher,
  Disposable,
  EventEmitter,
  FileSystemError,
  filesystemRequest,
  fileTypes,
  findFiles,
  localFiles,
  pathMatches,
  receiveFilesystem,
  registerFileSystemProvider,
  RelativePattern,
  workspaceFs,
};
