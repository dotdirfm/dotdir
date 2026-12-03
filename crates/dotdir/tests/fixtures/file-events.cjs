const v = require('vscode');
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
exports.activate = () => {
  const root = path.dirname(__dirname);
  const log = (phase, event) => {
    assert.equal(event.files.length, 1);
    assert.equal(event.files[0].scheme, 'file');
    fs.appendFileSync(path.join(root,'events'), phase+' '+path.basename(event.files[0].fsPath)+'\n');
  };
  for (const kind of ['Create','Delete']) {
    v.workspace['onWill'+kind+'Files'](event => {
      log('will'+kind,event);
      event.waitUntil(Promise.resolve().then(() => {
        assert.throws(() => event.waitUntil(undefined));
        const edit = new v.WorkspaceEdit();
        for (const file of ['open.ts','closed.ts'])
          edit.insert(v.Uri.file(path.join(root,file)),new v.Position(0,0),'// '+kind+'\n');
        return edit;
      }));
    });
    v.workspace['onDid'+kind+'Files'](event => log('did'+kind,event));
  }
  v.commands.registerCommand('fixture.ready',()=>{});
};
