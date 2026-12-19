// Appended to the built adapter in an isolated directory, like upstream/adapter.mjs.
{
  const fs = await import("node:fs");
  const { join } = await import("node:path");
  const [profile, id] = process.argv.slice(2);
  const extension = join(profile, "..", "extension"),
    root = join(profile, "workspace");
  const manifest = JSON.parse(
    fs.readFileSync(join(extension, "package.json"), "utf8").replace(/^\uFEFF/, ""),
  );
  const recordResult = (value) =>
    fs.writeFileSync(join(profile, "result.json"), JSON.stringify(value));
  let stage = "setup";
  const results = {};
  try {
    const defaults = { "search.exclude": {}, "files.exclude": {} };
    for (const section of [manifest.contributes?.configuration ?? []].flat()) {
      for (const [key, spec] of Object.entries(section.properties ?? {})) {
        if ("default" in spec) defaults[key] = spec.default;
      }
    }
    commandConfiguration.storage = profile;
    commandConfiguration.configuration = defaults;
    commandConfiguration.overrides = {};
    workspaceDirectory = root;
    installPackages([
      {
        extension: id,
        root: extension,
        main: manifest.main,
        localization: { packageJson: manifest },
      },
    ]);
    const session = languageSession;
    let reply;
    let editedUri;
    session.send = ({ method, params, id: requestId, error }) => {
      if (requestId === 1) reply = error ?? true;
      if (method === "dotdir/workspaceEdit") {
        const file = params.files[0],
          edit = file?.edits[0];
        const valid =
          params.files.length === 1 &&
          file.uri === editedUri &&
          params.version === 1 &&
          file.edits.length === 1 &&
          edit.range.start.line === 0 &&
          edit.range.end.line === 0 &&
          edit.range.start.character === 0 &&
          edit.range.end.character === 3 &&
          edit.newText === "**abc**";
        session.editReplies.get(requestId)?.(
          valid
            ? [{ uri: editedUri, version: 2, text: edit.newText + "\n" }]
            : { error: "Unexpected workspace edit" },
        );
        session.editReplies.delete(requestId);
      }
      if (method === "dotdir/showMessage") {
        if (
          params.message.includes("don't ship binaries") ||
          params.message.includes("Cannot start rust-analyzer")
        )
          results.runtime = "server-unavailable";
        if (params.message.includes("Unable to find a Git executable"))
          results.runtime = "git-unavailable";
        messageReplies.get(params.id)?.(undefined);
      }
    };
    windowEvent = () => {};
    windowRequest = async (message) => {
      if (message.action === "selections") {
        const [range] = message.ranges;
        if (
          message.uri === editedUri &&
          message.version === 2 &&
          message.ranges.length === 1 &&
          range.start.line === 0 &&
          range.end.line === 0 &&
          range.start.character === 0 &&
          range.end.character === 7
        )
          results.selection = "0..7";
        return true;
      }
      if (message.kind === "secret" && message.action === "get") return undefined;
      if (message.kind === "storage") return true;
      throw Error("Missing workbench fixture");
    };
    session.request = {
      isTrusted: false,
      configuration: defaults,
      configurationOverrides: {},
      root,
    };
    session.configuration = defaults;
    session.configurationOverrides = {};
    session.folders = [{ uri: Uri.file(root), name: "workspace", index: 0 }];
    stage = "activation";
    const record = extensions.get(id);
    await activatePackage(record, undefined, "event");
    results.active = record.active;
    if (!record.active) throw Error("activation did not complete");
    stage = "commands";
    const commands = await commandLog.run(id, () => api.commands.getCommands(true));
    results.contributed = (manifest.contributes?.commands ?? []).filter((x) =>
      commands.includes(x.command),
    ).length;
    results.registered = [...registered.values()].filter((r) => r.owner === record).length;
    stage = "settings";
    for (const [key, value] of Object.entries(defaults)) {
      if (api.workspace.getConfiguration().get(key) === undefined && value !== undefined)
        throw Error("missing default");
    }
    results.settings = Object.keys(defaults).length;
    if (id === "yzhang.markdown-all-in-one") {
      stage = "toggleBold";
      const fileName = join(root, "example.md");
      const uri = Uri.file(fileName).toString();
      editedUri = uri;
      session.documents.set(
        uri,
        documentFromSnapshot({
          uri,
          fileName,
          text: "abc\n",
          version: 1,
          languageId: "markdown",
          isDirty: false,
        }),
      );
      await session.dispatch(
        {
          id: 1,
          method: "dotdir/executeCommand",
          params: {
            textDocument: { uri },
            anchor: { line: 0, character: 0 },
            active: { line: 0, character: 3 },
            command: "markdown.extension.editing.toggleBold",
          },
        },
        async () => {},
      );
      if (
        results.selection !== "0..7" ||
        reply !== true ||
        session.documents.get(uri).getText() !== "**abc**\n"
      )
        throw Error("missing edit");
      results.command = "toggleBold";
    }
    stage = "dispose";
    await record.deactivate?.();
    recordResult({ ...results, status: "passed" });
  } catch (e) {
    const code = [
      "ERR_ACCESS_DENIED",
      "MODULE_NOT_FOUND",
      "ERR_MODULE_NOT_FOUND",
      "ENOENT",
    ].includes(e.code)
      ? e.code
      : null;
    const missing = /([a-zA-Z0-9_.$]+) is not a function/.exec(String(e))?.[1];
    recordResult({
      ...results,
      stage,
      status: code || e.message === "Missing workbench fixture" ? "unavailable" : "failed",
      reason:
        code ??
        (missing
          ? "missing " + missing
          : e.message === "Missing workbench fixture"
            ? "workbench"
            : e.name),
    });
  }
  process.exit(0);
}
