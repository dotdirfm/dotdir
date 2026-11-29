const assert = require('node:assert/strict');
const v = require('vscode');

exports.activate = context => {
  const files = new Map([['/probe #.bin', Buffer.from([255, 0, 42])]]);
  const changes = new v.EventEmitter();
  const provider = {
    onDidChangeFile: changes.event,
    stat(uri) {
      if (uri.path === '/') return { type: 2, size: 0, ctime: 0, mtime: 0 };
      if (!files.has(uri.path)) throw v.FileSystemError.FileNotFound(uri);
      return { type: 1, size: files.get(uri.path).length, ctime: 0, mtime: 0 };
    },
    readDirectory() { return [...files.keys()].map(path => [path.slice(1), 1]); },
    readFile(uri) { this.stat(uri); return files.get(uri.path); },
    writeFile(uri, bytes, options) {
      if (!options.create && !files.has(uri.path)) throw v.FileSystemError.FileNotFound(uri);
      if (!options.overwrite && files.has(uri.path)) throw v.FileSystemError.FileExists(uri);
      files.set(uri.path, bytes);
      changes.fire([{type: v.FileChangeType.Changed, uri}]);
    }
  };
  const mount = v.workspace.registerFileSystemProvider('test-mem', provider);
  context.subscriptions.push(v.commands.registerCommand('fixture.readVfs', async () => {
    const log = await v.workspace.fs.readFile(v.Uri.parse('ext-logs://fixture/output.log'));
    await v.workspace.fs.writeFile(v.Uri.parse('test-mem:/from-log'), log);
  }));
  context.subscriptions.push(changes, mount, v.commands.registerCommand('fixture.exercise', async () => {
    const path = v.window.activeTextEditor.document.uri;
    const sibling = name => v.Uri.joinPath(path, '..', name);
    const before = sibling('new.txt'), after = sibling('renamed.txt');
    const edit = new v.WorkspaceEdit();
    edit.createFile(before, {contents: Buffer.from('first')});
    edit.insert(before, new v.Position(0, 5), ' second');
    edit.renameFile(before, after);
    edit.replace(after, new v.Range(0, 0, 0, 5), 'updated');
    edit.deleteFile(sibling('remove'));
    assert.equal(await v.workspace.applyEdit(edit), true);
    assert.equal((await v.workspace.fs.readFile(after)).toString(), 'updated second');
    const log = v.Uri.parse('ext-logs://fixture/output.log');
    assert.match((await v.workspace.fs.readFile(log)).toString(), /hello from DotDir/);
    await assert.rejects(v.workspace.fs.writeFile(log, Buffer.from('x')), {code:'NoPermissions'});
    assert.equal((await v.workspace.fs.stat(log)).type, v.FileType.File);
    assert.deepEqual(await v.workspace.fs.readDirectory(v.Uri.parse('ext-logs://fixture')), [['output.log', 1]]);
    assert.deepEqual([...await v.workspace.fs.readFile(v.Uri.parse('test-mem:/probe%20%23.bin'))], [9, 0]);
    mount.dispose();
  }));
};
