const assert = require('node:assert/strict');
const v = require('vscode');

exports.activate = context => {
  const files = new Map([['/probe #.bin', Buffer.from([255, 0, 42])]]);
  const changes = new v.EventEmitter();
  let watches = 0;
  const provider = {
    watch() { watches++; return {dispose() { watches--; }}; },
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
  async function checkSearch() {
    const root = v.Uri.parse('test-mem:/');
    const pattern = new v.RelativePattern(root, '**/*.bin');
    const find = (...args) => v.workspace.findFiles(pattern, ...args);
    assert.deepEqual((await find(null, 1)).map(u => u.path), ['/probe #.bin']);
    assert.deepEqual(await find('**/probe*'), []);
    assert.deepEqual(await find(null, 0), []);
    assert.deepEqual(await find(null, 10, {isCancellationRequested:true}), []);
    const missing = new v.RelativePattern(v.Uri.parse('absent-provider:/'), '**/*');
    assert.deepEqual(await v.workspace.findFiles(missing), []);
    v.workspace.createFileSystemWatcher(missing).dispose();
    const before = watches;
    const watcher = v.workspace.createFileSystemWatcher(pattern, true);
    const seen = [];
    watcher.onDidCreate(() => seen.push('unexpected'));
    watcher.onDidChange(uri => seen.push(uri.path));
    watcher.onDidDelete(uri => seen.push('deleted '+uri.path));
    const fire = () => changes.fire([['/a.bin',2], ['/a.bin',1], ['/a.txt',1], ['/a.bin',3]]
      .map(([path,type]) => ({type,uri:root.with({path})})));
    assert.equal(watches, before+1);
    fire();
    watcher.dispose();
    assert.equal(watches, before);
    fire();
    assert.deepEqual(seen, ['/a.bin','deleted /a.bin']);
    const local = v.window.activeTextEditor.document.uri;
    const dest = v.Uri.joinPath(local, '..', 'preserve.bin');
    const absent = v.Uri.joinPath(local, '..', 'missing.bin');
    const bytes = Buffer.from([255, 0, 42]);
    await v.workspace.fs.writeFile(dest, bytes);
    for (const method of ['copy', 'rename']) {
      await assert.rejects(v.workspace.fs[method](absent, dest, {overwrite:true}), {code:'FileNotFound'});
      await assert.rejects(v.workspace.fs[method](local, dest), {code:'FileExists'});
      assert.deepEqual([...await v.workspace.fs.readFile(dest)], [...bytes]);
    }
    await v.workspace.fs.delete(dest);
    const localPattern = new v.RelativePattern(v.Uri.joinPath(local,'..'), '*');
    assert.ok((await v.workspace.findFiles(localPattern)).some(u => u.path === local.path));
  }
  context.subscriptions.push(v.commands.registerCommand('fixture.readVfs', async () => {
    await checkSearch();
    const log = await v.workspace.fs.readFile(v.Uri.parse('ext-logs://fixture/output.log'));
    await v.workspace.fs.writeFile(v.Uri.parse('test-mem:/from-log'), log);
  }));
  context.subscriptions.push(changes, mount, v.commands.registerCommand('fixture.exercise', async () => {
    await checkSearch();
    const path = v.window.activeTextEditor.document.uri;
    const sibling = name => v.Uri.joinPath(path, '..', name);
    const before = sibling('new.txt'), after = sibling('renamed.txt');
    const edit = new v.WorkspaceEdit();
    edit.createFile(before, {contents: Buffer.from('first')});
    edit.insert(before, new v.Position(0, 5), ' second');
    edit.renameFile(before, after);
    edit.replace(after, new v.Range(0, 0, 0, 5), 'updated');
    edit.deleteFile(sibling('remove'));
    const status = v.window.createStatusBarItem()
    status.text = 'Editing'
    status.show()
    try {
      await v.window.withProgress({location: v.ProgressLocation.Window, title: 'Edit'}, async progress => {
        progress.report({message: 'Inserting', increment: 50})
        assert.equal(await v.workspace.applyEdit(edit), true)
        await context.globalState.update('last', path.toString())
        assert.equal(context.globalState.get('last'), path.toString())
      })
    } finally {
      status.dispose()
    }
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
