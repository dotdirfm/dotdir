// Appended to the built adapter in an isolated directory, like upstream/adapter.mjs.
{
  const fs = await import("node:fs");
  const { join } = await import("node:path");
  const [profile, id] = process.argv.slice(2);
  const extension = join(profile, "extension"),
    root = join(profile, "workspace");
  const manifest = JSON.parse(
    fs.readFileSync(join(extension, "package.json"), "utf8").replace(/^\uFEFF/, ""),
  );
  const recordResult = (value) =>
    fs.writeFileSync(join(profile, "result.json"), JSON.stringify(value));
  let stage = "setup";
  const results = {};
  try {
    commandConfiguration.storage = profile;
    installPackages([
      {
        extension: id,
        root: extension,
        main: manifest.main,
        localization: { packageJson: manifest },
      },
    ]);
    const session = languageSession;
    session.send = () => {};
    windowEvent = () => {};
    windowRequest = async (message) => {
      if (message.kind === "storage") return true;
      throw Error("Missing workbench fixture");
    };
    session.request = { isTrusted: false, configuration: {}, configurationOverrides: {}, root };
    session.configuration = {};
    session.configurationOverrides = {};
    session.folders = [{ uri: Uri.file(root), name: "workspace", index: 0 }];
    stage = "activation";
    const record = extensions.get(id);
    await activatePackage(record, undefined, "event");
    results.active = record.active;
    stage = "commands";
    const commands = await commandLog.run(id, () => api.commands.getCommands(true));
    results.registered = (manifest.contributes?.commands ?? []).filter((x) =>
      commands.includes(x.command),
    ).length;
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
