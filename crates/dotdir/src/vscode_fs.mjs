import * as localFiles from 'node:fs/promises';

class Disposable {
  constructor(dispose) { this.dispose = dispose; }
  static from(...items) { return new Disposable(() => items.forEach(item => item.dispose())); }
}

class EventEmitter {
  listeners = new Set();
  event = (listener, receiver, subscriptions) => {
    const callback = event => listener.call(receiver, event);
    this.listeners.add(callback);
    const disposable = new Disposable(() => this.listeners.delete(callback));
    subscriptions?.push(disposable);
    return disposable;
  };
  fire(event) {
    for (const listener of this.listeners) {
      try { listener(event); } catch (error) { console.error(error); }
    }
  }
  dispose() { this.listeners.clear(); }
}

class FileSystemError extends Error {
  constructor(message, code = 'Unknown') {
    super(String(message ?? code));
    this.name = this.code = code;
  }
}
for (const code of ['FileExists', 'FileNotFound', 'FileNotADirectory', 'FileIsADirectory', 'NoPermissions', 'Unavailable']) {
  FileSystemError[code] = uri => new FileSystemError(uri?.toString() ?? code, code);
}

const fileTypes = { Unknown: 0, File: 1, Directory: 2, SymbolicLink: 64 };
const fileProviders = new Map();
const filesystemReplies = new Map();
let nextFilesystemId = 0;
function filesystemSend(message) {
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
  if (!/^[a-z][a-z0-9+.\-]*$/.test(scheme) || ['file','ext-logs','ftp','webdav','smb','s3'].includes(scheme) || fileProviders.has(scheme))
    throw new Error('Unavailable filesystem scheme: ' + scheme);
  const record = { provider, readonly: !!options.isReadonly };
  fileProviders.set(scheme, record);
  filesystemSend({ op: 'register', scheme, readonly: record.readonly });
  const listener = provider.onDidChangeFile?.(events => {
    if (events.length) filesystemSend({ op: 'changed', scheme });
  });
  return { dispose() {
    if (fileProviders.get(scheme) !== record) return;
    listener?.dispose();
    record.watch?.dispose();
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

async function receiveFilesystem(message) {
  const {op, id, params} = message;
  if (op === 'result') {
    const reply = filesystemReplies.get(id);
    filesystemReplies.delete(id);
    if (message.error) reply?.reject(new FileSystemError(message.error, message.code));
    else reply?.resolve(message.value);
    return;
  }
  if (op !== 'call') return;
  try {
    const uri = Uri.parse(params.uri);
    let record = fileProviders.get(uri.scheme);
    if (!record) {
      const owner = [...extensions.values()].find(ext => ext.metadata.packageJSON.activationEvents?.includes('onFileSystem:' + uri.scheme));
      if (owner) await activatePackage(owner);
      record = fileProviders.get(uri.scheme);
    }
    if (!record) throw FileSystemError.Unavailable(uri);
    const {method, options = {}} = params;
    const args = method === 'writeFile' ? [Buffer.from(params.data, 'base64'), options] :
      params.target ? [Uri.parse(params.target), options] : method === 'delete' ? [options] : [];
    let value;
    if (method === 'saveDocument') {
      const before = await providerCall(record, 'readFile', uri, []);
      if (createHash('sha256').update(before).digest('hex') !== params.digest)
        throw new Error('The file changed after it was opened. Your edits are still open.');
      await providerCall(record, 'writeFile', uri, [Buffer.from(params.data, 'base64'), {create:false, overwrite:true}]);
    } else if (method === 'panelDirectory') {
      record.watch ??= record.provider.watch?.(Uri.from({scheme: uri.scheme, path: '/'}), {recursive: true, excludes: []});
      const entries = await providerCall(record, 'readDirectory', uri, []);
      value = [];
      for (let i = 0; i < entries.length; i += 16) {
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
    filesystemSend({op:'result', id, value});
  } catch (error) {
    filesystemSend({op:'result', id, error: String(error.message ?? error), code: error.code});
  }
}
