const assert = require('node:assert/strict');
const vscode = require('vscode');

exports.activate = async context => {
  assert.equal(await vscode.window.showInformationMessage('Activation prompt', 'Continue'), 'Continue');
  context.subscriptions.push(vscode.commands.registerCommand('fixture.messages', async () => {
    const first = {title: 'Open', payload: 1};
    const second = {title: 'Open', payload: 2};
    const selection = vscode.window.showWarningMessage('Pick an action', {detail: 'Extra context'}, first, second);
    const dismissal = vscode.window.showErrorMessage('Dismiss this', 'Retry');
    assert.equal(await dismissal, undefined);
    assert.equal(await selection, second);
    assert.equal(await vscode.window.showInformationMessage('Finished'), undefined);
  }));
};
