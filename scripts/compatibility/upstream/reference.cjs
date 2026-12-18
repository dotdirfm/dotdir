const v = require("vscode");
exports.run = async () => {
  const file = v.Uri.joinPath(v.workspace.workspaceFolders[0].uri, "fixture.txt");
  await v.workspace.openTextDocument(file);
  await v.commands.executeCommand("dotdirprobe.run");
};
