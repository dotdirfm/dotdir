const v = require('vscode');
const assert = require('node:assert/strict');
exports.activate = () =>
  v.commands.registerCommand('fixture.run', async () => {
    const ext = v.extensions.getExtension('VSCode.Git');
    assert.ok(ext.isActive && v.extensions.all.includes(ext));
    assert.throws(() => ext.exports.getAPI(2));
    const git = ext.exports.getAPI(1);
    const [repo] = git.repositories;
    const root = repo.rootUri;
    const file = v.Uri.joinPath(root, 'sample');
    assert.equal(git.getRepository(file), repo);
    assert.equal(git.getRepository(v.Uri.file(root.fsPath + '-other')), null);
    assert.equal(repo.state.HEAD.name, 'main');
    assert.deepEqual(await v.commands.executeCommand('git.api.getRepositories'), [root.toString()]);
    let changed = 0;
    repo.state.onDidChange(() => changed++);
    await v.commands.executeCommand('git.stage', file);
    const state = await v.commands.executeCommand('git.api.getRepositoryState', file.toString());
    assert.equal(state.indexChanges[0].status, 'INDEX_ADDED');
    assert.equal(repo.state.indexChanges[0].status, 1);
    await repo.revert([file.fsPath]);
    await repo.status();
    assert.equal(changed, 2);
    assert.equal(repo.state.workingTreeChanges.find((c) => c.uri.fsPath === file.fsPath).status, 7);
    const run = (...args) =>
      require('node:child_process').execFileSync('git', args, { cwd: root.fsPath, stdio: 'ignore' });
    run('config', 'user.name', 'Test');
    run('config', 'user.email', 'test@example.org');
    run('config', 'commit.gpgsign', 'false');
    run('config', 'core.hooksPath', root.fsPath + '/no-hooks');
    let commits = 0,
      checkouts = 0;
    repo.onDidCommit(() => commits++);
    repo.onDidCheckout(() => checkouts++);
    await repo.add([file.fsPath]);
    await repo.commit('Test commit');
    assert.equal(commits, 1);
    assert.ok(repo.state.HEAD.commit);
    run('branch', 'other');
    await repo.checkout('other');
    assert.equal(checkouts, 1);
    assert.equal(repo.state.HEAD.name, 'other');
    const base = v.extensions.getExtension('vscode.git-base').exports.getAPI(1);
    const token = git.registerRemoteSourceProvider({
      name: 'test',
      getRemoteSourceActions: (url) => [{ label: url }],
    });
    assert.equal((await base.getRemoteSourceActions('example'))[0].label, 'example');
    token.dispose();
    assert.deepEqual(await base.getRemoteSourceActions('example'), []);
    const nested = v.Uri.joinPath(root, 'nested');
    require('node:child_process').execFileSync('git', ['init', '-q', nested.fsPath], { stdio: 'ignore' });
    let opened, closed;
    git.onDidOpenRepository((r) => (opened = r));
    git.onDidCloseRepository((r) => (closed = r));
    const child = await git.openRepository(nested);
    assert.ok(child && child !== repo);
    assert.equal(opened, child);
    assert.equal(git.getRepository(nested), child);
    require('node:fs').rmSync(nested.fsPath, { recursive: true });
    await repo.status();
    assert.equal(closed, child);
    assert.equal(git.getRepository(nested), repo);
  });
