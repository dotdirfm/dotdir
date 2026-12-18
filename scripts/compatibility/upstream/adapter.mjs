// Appended in a temporary directory, mirroring scripts/test-vscode-hosts.rs.
{
  const { createRequire } = await import("node:module");
  const { join } = await import("node:path");
  const fs = await import("node:fs");
  const [profile, extension] = process.argv.slice(2);
  const root = join(profile, "workspace"),
    id = "dotdirprobe.behavior";
  const fileName = join(root, "fixture.txt");
  installPackages([{ extension: id, root: extension, localization: { packageJson: {} } }]);
  const s = languageSession;
  s.send = () => {};
  windowEvent = () => {};
  const v = commandLog.run(id, () => createRequire(import.meta.url)("vscode"));
  const uri = v.Uri.file(fileName).toString();
  s.request = { isTrusted: true, configuration: {}, configurationOverrides: {}, root };
  s.configuration = {};
  s.configurationOverrides = {};
  s.folders = [{ uri: v.Uri.file(root), name: "workspace", index: 0 }];
  const snapshot = {
    uri,
    fileName,
    text: fs.readFileSync(fileName, "utf8"),
    version: 1,
    languageId: "plaintext",
    isDirty: false,
  };
  s.documents.set(uri, documentFromSnapshot(snapshot));
  windowRequest = async (request) => {
    if (request.action === "workspaceText" && request.files.length === 1) {
      const file = request.files[0];
      if (file.uri !== uri || file.edits.length !== 1) return false;
      const { range, newText } = file.edits[0];
      if (
        range.start.line ||
        range.end.line ||
        range.start.character !== 0 ||
        range.end.character !== 3
      )
        return false;
      await s.handle("textDocument/didChange", {
        textDocument: { uri, version: 2 },
        contentChanges: [{ range, text: newText }],
      });
      return true;
    }
    throw Error("No workbench binding for " + request.action);
  };
  const ctx = { subscriptions: [] };
  const fixture = commandLog.run(id, () =>
    createRequire(import.meta.url)(join(extension, "extension.cjs")),
  );
  await commandLog.run(id, () => fixture.activate(ctx));
  await commandLog.run(id, () => v.commands.executeCommand("dotdirprobe.run"));
  await fixture.deactivate?.();
  for (const x of ctx.subscriptions) x.dispose();
}
