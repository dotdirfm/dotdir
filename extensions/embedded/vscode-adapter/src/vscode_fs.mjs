import { serviceFrame } from './extension_window.mjs';
import { Uri, activatePackage, api, extensions, languageSession, send } from './vscode_host.mjs';
import { createHash } from 'node:crypto';
import { isAbsolute, posix, relative, resolve, sep } from 'node:path';
import { existsSync, watch } from 'node:fs';
import { matchesGlob } from 'node:path';
import * as localFiles from 'node:fs/promises';

import { AsyncLocalStorage } from 'node:async_hooks';
import { commandLog, Disposable, EventEmitter } from './events.js';
class FileSystemError extends Error {
  constructor(message, code = 'Unknown') {
    super(String(message ?? code));
    this.name = this.code = code;
  }
  static FileExists(uri) { return new FileSystemError(uri?.toString() ?? 'FileExists', 'FileExists'); }
  static FileNotFound(uri) { return new FileSystemError(uri?.toString() ?? 'FileNotFound', 'FileNotFound'); }
  static FileNotADirectory(uri) { return new FileSystemError(uri?.toString() ?? 'FileNotADirectory', 'FileNotADirectory'); }
  static FileIsADirectory(uri) { return new FileSystemError(uri?.toString() ?? 'FileIsADirectory', 'FileIsADirectory'); }
  static NoPermissions(uri) { return new FileSystemError(uri?.toString() ?? 'NoPermissions', 'NoPermissions'); }
  static Unavailable(uri) { return new FileSystemError(uri?.toString() ?? 'Unavailable', 'Unavailable'); }
}
const fileTypes = { Unknown: 0, File: 1, Directory: 2, SymbolicLink: 64 };
const fileProviders = new Map();
const filesystemReplies = new Map();
let nextFilesystemId = 0;
function filesystemSend(payload) {
  const message = serviceFrame(payload);
  if (languageSession) languageSession.send({ method: 'dotdir/filesystem', params: message });
  else send({ type: 'filesystem', message });
}
function filesystemRequest(params) {
  const id = ++nextFilesystemId;
  return new Promise((resolve, reject) => {
    filesystemReplies.set(id, { resolve, reject });
    filesystemSend({ op: 'request', id, params });
  });
}

function registerFileSystemProvider(scheme, provider, options = {}) {
  if (!/^[a-z][a-z0-9+.-]*$/.test(scheme) || ['file','ext-logs','ftp','webdav','smb','s3'].includes(scheme) || fileProviders.has(scheme))
    throw new Error('Unavailable filesystem scheme: ' + scheme);
  const record = { watches: new Map(), provider, readonly: !!options.isReadonly };
  fileProviders.set(scheme, record);
  filesystemSend({ op: 'register', scheme, readonly: record.readonly });
  const listener = provider.onDidChangeFile?.(events => {
    const changes = events.filter(e => e.uri.scheme === scheme).map(e => ({type:e.type, uri:e.uri.toString()}));
    if (!changes.length) return;
    deliverChanges(changes);
    filesystemSend({ op: 'changed', scheme, changes });
  });
  return { dispose() {
    if (fileProviders.get(scheme) !== record) return;
    listener?.dispose();
    record.watch?.dispose();
    for (const watch of record.watches.values()) watch.dispose();
    fileProviders.delete(scheme);
    filesystemSend({ op: 'dispose', scheme });
  } };
}

const fileKind = info => info.isDirectory() ? 2 : info.isFile() ? 1 : info.isSymbolicLink() ? 64 : 0;
const localProvider = {
  async stat(uri) {
    const link = await localFiles.lstat(uri.fsPath);
    const info = link.isSymbolicLink() ? await localFiles.stat(uri.fsPath).catch(() => link) : link;
    return { type: fileKind(info) | (link.isSymbolicLink() ? 64 : 0), size: info.size, mtime: info.mtimeMs, ctime: info.ctimeMs };
  },
  readFile: uri => localFiles.readFile(uri.fsPath),
  async readDirectory(uri) {
    return (await localFiles.readdir(uri.fsPath, { withFileTypes: true })).map(entry => [entry.name, fileKind(entry)]);
  },
  async writeFile(uri, data) {
    await localFiles.mkdir(resolve(uri.fsPath, '..'), { recursive: true });
    await localFiles.writeFile(uri.fsPath, data);
  },
  async createDirectory(uri) { await localFiles.mkdir(uri.fsPath, {recursive:true}); },
  async delete(uri, { recursive }) {
    if (!recursive && (await localFiles.lstat(uri.fsPath)).isDirectory()) await localFiles.rmdir(uri.fsPath);
    else await localFiles.rm(uri.fsPath, {recursive: !!recursive});
  },
  async copy(uri, target, {overwrite = false}) {
    if (!overwrite) {
      try { await localFiles.lstat(target.fsPath); throw FileSystemError.FileExists(target); }
      catch (error) { if (error.code !== 'ENOENT') throw error; }
    }
    await localFiles.cp(uri.fsPath, target.fsPath, {recursive:true, force:overwrite, errorOnExist:!overwrite, verbatimSymlinks:true});
  },
};

async function providerCall(record, method, uri, args) {
  const provider = record.provider;
  if (!['stat','readDirectory','readFile'].includes(method) && record.readonly) throw FileSystemError.NoPermissions(uri);
  if (typeof provider[method] !== 'function') throw FileSystemError.Unavailable(method + ' on ' + uri);
  return provider[method](uri, ...args);
}

async function workspaceFileCall(method, uri, ...args) {
  try {
    if (['rename','copy'].includes(method) && uri.scheme !== args[0].scheme)
      throw FileSystemError.Unavailable('Transfer between filesystem schemes');
    if (method === 'delete' && args[0]?.useTrash) throw FileSystemError.Unavailable('Trash is unavailable through workspace.fs');
    const local = uri.scheme === 'file';
    const record = local ? {provider: localProvider} : fileProviders.get(uri.scheme);
    if (record && (!local || localProvider[method])) return await providerCall(record, method, uri, args);
    const data = method === 'writeFile' ? Buffer.from(args[0]).toString('base64') : undefined;
    const target = ['rename', 'copy'].includes(method) ? args[0].toString() : undefined;
    const options = method === 'delete' ? args[0] : args[1];
    const result = await filesystemRequest({method, uri: uri.toString(), target, data, options});
    return method === 'readFile' ? Buffer.from(result, 'base64') : result;
  } catch (e) {
    const code = {ENOENT:'FileNotFound', EEXIST:'FileExists', EACCES:'NoPermissions', EPERM:'NoPermissions', ENOTDIR:'FileNotADirectory', EISDIR:'FileIsADirectory'}[e.code];
    if (code) throw new FileSystemError(e.message, code);
    throw e;
  }
}

const workspaceFs = {
  stat: uri => workspaceFileCall('stat', uri),
  readDirectory: uri => workspaceFileCall('readDirectory', uri),
  readFile: uri => workspaceFileCall('readFile', uri),
  writeFile: (uri, data) => workspaceFileCall('writeFile', uri, data, {create:true, overwrite:true}),
  createDirectory: uri => workspaceFileCall('createDirectory', uri),
  delete: (uri, options = {}) => workspaceFileCall('delete', uri, options),
  rename: (uri, target, options = {}) => workspaceFileCall('rename', uri, target, options),
  copy: (uri, target, options = {}) => workspaceFileCall('copy', uri, target, options),
  isWritableFileSystem: scheme => scheme === 'file' || (fileProviders.has(scheme) ? !fileProviders.get(scheme).readonly : scheme === 'ext-logs' ? false : undefined),
};

const pendingFileCalls = new Set();
async function receiveFilesystem(message) {
  const {op, id, params} = message;
  if (op === 'changed') return deliverChanges(message.changes);
  if (op === 'watch' || op === 'unwatch') {
    const record = fileProviders.get(message.scheme);
    if (!record) return;
    record.watches.get(id)?.dispose();
    record.watches.delete(id);
    if (op === 'watch') {
      const handle = startWatch(record, Uri.parse(message.uri));
      if (handle) record.watches.set(id, handle);
    }
    return;
  }
  if (op === 'result') {
    const reply = filesystemReplies.get(id);
    filesystemReplies.delete(id);
    if (message.error) reply?.reject(new FileSystemError(message.error, message.code));
    else reply?.resolve(message.value);
    return;
  }
  if (op === 'cancel') { pendingFileCalls.delete(id); return; }
  if (op !== 'call') return;
  pendingFileCalls.add(id);
  const active = () => pendingFileCalls.has(id);
  try {
    const uri = Uri.parse(params.uri);
    let record = fileProviders.get(uri.scheme);
    if (!record) {
      const owner = [...extensions.values()].find(ext => ext.metadata.packageJSON.activationEvents?.includes('onFileSystem:' + uri.scheme));
      if (owner) await activatePackage(owner);
      if (!active()) return;
      record = fileProviders.get(uri.scheme);
    }
    if (!record) throw FileSystemError.Unavailable(uri);
    const {method, options = {}} = params;
    const args = method === 'writeFile' ? [Buffer.from(params.data, 'base64'), options] :
      params.target ? [Uri.parse(params.target), options] : method === 'delete' ? [options] : [];
    let value;
    if (method === 'saveDocument') {
      const before = await providerCall(record, 'readFile', uri, []);
      if (!active() || fileProviders.get(uri.scheme) !== record) throw FileSystemError.Unavailable(uri);
      if (createHash('sha256').update(before).digest('hex') !== params.digest)
        throw new Error('The file changed after it was opened. Your edits are still open.');
      await providerCall(record, 'writeFile', uri, [Buffer.from(params.data, 'base64'), {create:false, overwrite:true}]);
    } else if (method === 'panelDirectory') {
      record.watch ??= record.provider.watch?.(Uri.from({scheme: uri.scheme, path: '/'}), {recursive: true, excludes: []});
      const entries = await providerCall(record, 'readDirectory', uri, []);
      value = [];
      for (let i = 0; i < entries.length; i += 16) {
        if (!active() || fileProviders.get(uri.scheme) !== record) throw FileSystemError.Unavailable(uri);
        const listed = await Promise.all(entries.slice(i, i + 16).map(async ([name, type]) => {
          if (!name || name === '.' || name === '..' || /[/\\]/.test(name))
            throw new Error('Invalid filesystem entry: ' + name);
          let info;
          try { info = await record.provider.stat(Uri.joinPath(uri, name)); }
          catch { /* Entries can disappear while listing. */ }
          return {name, directory: !!((info?.type ?? type) & 2), size: info?.size ?? 0, modifiedMs: Math.max(0, Math.trunc(info?.mtime ?? 0))};
        }));
        value.push(...listed);
      }
    } else {
      value = await providerCall(record, method, uri, args);
      if (method === 'stat') {
        const {type, size, ctime, mtime, permissions} = value;
        value = {type, size, ctime, mtime, permissions};
      }
    }
    if (method === 'readFile') {
      if (value.byteLength > params.limit) throw new Error('File exceeds the requested read limit');
      value = Buffer.from(value).toString('base64');
    }
    if (active()) filesystemSend({op:'result', id, value});
  } catch (error) {
    if (active()) filesystemSend({op:'result', id, error: String(error.message ?? error), code: error.code});
  } finally {
    pendingFileCalls.delete(id);
  }
}

function pathMatches(glob, path) {
  if (typeof glob !== 'string') {
    const base = glob.baseUri?.fsPath ?? glob.base;
    if (!base) return false;
    path = relative(base, path);
    if (path === '..' || path.startsWith('..' + sep) || isAbsolute(path)) return false;
    glob = glob.pattern;
  }
  return matchesGlob(path.split(sep).join('/'), glob) || (isAbsolute(path) && matchesGlob(path.slice(1).split(sep).join('/'), glob));
}

class RelativePattern {
        constructor(base, pattern) {
          this.baseUri = typeof base === 'string' ? Uri.file(base) : base.uri ?? base;
          this.base = this.baseUri.fsPath;
          this.pattern = pattern;
        }
      }

function searchRoots(pattern) {
  if (typeof pattern !== 'string') return [pattern.baseUri ?? Uri.file(pattern.base)];
  return (api.workspace.workspaceFolders ?? []).map(folder => folder.uri);
}

function matchesUri(root, pattern, uri, directory = false) {
  const base = typeof pattern === 'string' ? root : pattern.baseUri ?? Uri.file(pattern.base);
  if (base.scheme !== uri.scheme || base.authority !== uri.authority) return false;
  const path = posix.relative(base.path || '/', uri.path);
  if (path === '..' || path.startsWith('../')) return false;
  const glob = typeof pattern === 'string' ? pattern : pattern.pattern;
  return matchesGlob(path, glob) || (directory && glob.endsWith('/**') && matchesGlob(path, glob.slice(0,-3)));
}

async function findFiles(include, exclude, maxResults = Infinity, token) {
  const defaults = api.workspace.getConfiguration('files').get('exclude');
  const exclusions = exclude === undefined
    ? Object.entries({'**/.git':true, ...defaults}).filter(([,v]) => v === true).map(([k]) => k)
    : exclude === null ? [] : [exclude];
  const found = [];
  for (const root of searchRoots(include)) {
    const pending = [root];
    while (pending.length && found.length < maxResults && !token?.isCancellationRequested) {
      const dir = pending.pop();
      let entries;
      try { entries = await workspaceFs.readDirectory(dir); }
      catch (error) {
        if (['ENOENT','EACCES','EPERM','ENOTDIR','FileNotFound','FileNotADirectory','NoPermissions','Unavailable'].includes(error.code)) continue;
        throw error;
      }
      for (const [name, kind] of entries) {
        if (token?.isCancellationRequested || found.length >= maxResults) break;
        if (!name || name === '.' || name === '..' || name.includes('/')) continue;
        const uri = Uri.joinPath(dir.path ? dir : dir.with({path:'/'}), name);
        const directory = !!(kind & fileTypes.Directory);
        if (exclusions.some(pattern => matchesUri(root, pattern, uri, directory))) continue;
        if (directory && !(kind & fileTypes.SymbolicLink)) pending.push(uri);
        else if (!directory && matchesUri(root, include, uri)) {
          const type = kind === fileTypes.SymbolicLink ? (await workspaceFs.stat(uri).catch(() => ({}))).type : kind;
          if (type & fileTypes.File) found.push(uri);
        }
      }
    }
  }
  return token?.isCancellationRequested ? [] : found;
}

const virtualWatchers = new Set();
function deliverChanges(changes = []) {
  for (const event of changes) {
    const uri = Uri.parse(event.uri);
    for (const handler of virtualWatchers) handler(event.type, uri);
  }
}
function startWatch(record, uri) {
  try { return record.provider.watch?.(uri, {recursive:true, excludes:[]}); }
  catch (error) { console.error(error); }
}
function subscribeWatch(root, callback) {
  const id = ++nextFilesystemId;
  const scheme = root.scheme;
  const record = fileProviders.get(scheme);
  virtualWatchers.add(callback);
  const handle = record && startWatch(record, root);
  if (!record) filesystemSend({op:'watch', scheme, id, uri:root.toString()});
  return {dispose() {
    if (!virtualWatchers.delete(callback)) return;
    handle?.dispose();
    if (!record) filesystemSend({op:'unwatch', scheme, id});
  }};
}

function createFileSystemWatcher(pattern, ignoreCreate, ignoreChange, ignoreDelete) {
  const create = new EventEmitter(), change = new EventEmitter(), remove = new EventEmitter();
  const locations = searchRoots(pattern);
  const roots = locations.filter(uri => uri.scheme === 'file').map(uri => uri.fsPath);
  const subscriptions = locations.filter(uri => uri.scheme !== 'file').map(root =>
    subscribeWatch(root, (type, uri) => {
      if (!matchesUri(root, pattern, uri)) return;
      if (type === 1 && !ignoreChange) change.fire(uri);
      if (type === 2 && !ignoreCreate) create.fire(uri);
      if (type === 3 && !ignoreDelete) remove.fire(uri);
    }));
  const entries = new Map();
  const matches = (root, path) => pathMatches(typeof pattern === 'string' ? { base: root, pattern } : pattern, path);
  // macOS may report an in-place write as "rename". Text edits target known
  // existing files, including closed importers the watcher has never observed.
  const writes = languageSession?.beforeWorkspaceWrite.event(path => {
    if (roots.some(root => root && matches(root, path))) entries.set(path, true);
  });
  const watchers = roots.flatMap(root => {
    if (!root) return [];
    try {
      const watcher = watch(root, { recursive: true, persistent: false }, (event, name) => {
        if (!name) return;
        const path = resolve(root, name);
        if (!matches(root, path)) return;
        const uri = Uri.file(path);
        if (event === 'change' || entries.get(path) && existsSync(path)) {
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
      watcher.on('error', error => console.error(error));
      languageSession?.readers.add(watcher);
      return [watcher];
    } catch (error) { console.error(error); return []; }
  });
  return {
    ignoreCreateEvents: !!ignoreCreate, ignoreChangeEvents: !!ignoreChange, ignoreDeleteEvents: !!ignoreDelete,
    onDidCreate: create.event, onDidChange: change.event, onDidDelete: remove.event,
    dispose: () => {
      writes?.dispose();
      for (const sub of subscriptions) sub.dispose();
      for (const watcher of watchers) { watcher.close(); languageSession?.readers.delete(watcher); }
      create.dispose(); change.dispose(); remove.dispose();
    }
  };
}

export { AsyncLocalStorage, Disposable, EventEmitter, FileSystemError, RelativePattern, commandLog, createFileSystemWatcher, fileTypes, filesystemRequest, findFiles, localFiles, pathMatches, receiveFilesystem, registerFileSystemProvider, workspaceFs };
