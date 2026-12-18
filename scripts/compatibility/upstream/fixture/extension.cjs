const v = require("vscode");
const fs = require("node:fs");
const crypto = require("node:crypto");
const path = require("node:path");

exports.activate = (context) => {
  const activatedAt = Date.now();
  const root = v.workspace.workspaceFolders[0].uri.fsPath;
  const file = path.join(root, "fixture.txt");
  const uri = v.Uri.file(file);
  const log = (name) => fs.appendFileSync(path.join(root, "lifecycle"), name + "\n");
  log("activate");
  if (fs.existsSync(path.join(root, "pause")))
    return new Promise(() => setInterval(() => {}, 1000));
  exports.deactivate = () => log("deactivate");
  const add = (x) => context.subscriptions.push(x);
  const selector = { scheme: "file", language: "plaintext" };
  add(
    v.languages.registerCompletionItemProvider(selector, {
      provideCompletionItems() {
        return [new v.CompletionItem("ledgerItem")];
      },
    }),
  );
  add(
    v.languages.registerInlayHintsProvider(selector, {
      provideInlayHints() {
        const part = new v.InlayHintLabelPart("probe");
        part.command = { title: "Inspect", command: "dotdirprobe.ping", arguments: [41] };
        return [new v.InlayHint(new v.Position(0, 1), [part], v.InlayHintKind.Type)];
      },
    }),
  );
  add(v.commands.registerCommand("dotdirprobe.ping", (n) => n + 1));
  add(
    v.commands.registerCommand("dotdirprobe.run", async () => {
      const results = {};
      async function measure(name, fn) {
        try {
          results[name] = (await fn()) === true ? "pass" : "wrong result";
        } catch (error) {
          results[name] = String(error.message).slice(0, 160);
        }
      }
      await measure(
        "activation",
        () =>
          crypto.createHash("sha256").update(fs.readFileSync(file)).digest("hex") ===
          crypto.createHash("sha256").update("abc\n").digest("hex"),
      );
      await measure("trust", () => v.workspace.isTrusted === true);
      const range = new v.Range(0, 0, 0, 3);
      await measure(
        "command",
        async () => (await v.commands.executeCommand("dotdirprobe.ping", 41)) === 42,
      );
      await measure("cancellation", async () => {
        const source = new v.CancellationTokenSource();
        let fired = 0;
        source.token.onCancellationRequested(() => fired++);
        source.cancel();
        source.cancel();
        const ok = source.token.isCancellationRequested && fired === 1;
        source.dispose();
        return ok;
      });
      await measure("diagnostic", () => {
        const c = v.languages.createDiagnosticCollection("probe");
        add(c);
        c.set(uri, [new v.Diagnostic(range, "probe")]);
        return c.get(uri)?.[0]?.message === "probe";
      });
      await measure("completion", async () => {
        const list = await v.commands.executeCommand(
          "vscode.executeCompletionItemProvider",
          uri,
          range.start,
        );
        return list.items.some((item) => item.label === "ledgerItem");
      });
      await measure("hint", async () => {
        const hints = await v.commands.executeCommand(
          "vscode.executeInlayHintProvider",
          uri,
          range,
        );
        const action = hints.find((h) => h.label[0].value === "probe")?.label[0].command;
        return (
          !!action && (await v.commands.executeCommand(action.command, ...action.arguments)) === 42
        );
      });
      await measure("edit", async () => {
        const edit = new v.WorkspaceEdit();
        edit.replace(uri, range, "updated");
        return (
          (await v.workspace.applyEdit(edit)) &&
          v.workspace.textDocuments.find((d) => d.uri.toString() === uri.toString())?.getText() ===
            "updated\n"
        );
      });
      const times = [];
      for (let i = 0; i < 101; i++) {
        const start = process.hrtime.bigint();
        if ((await v.commands.executeCommand("dotdirprobe.ping", i)) !== i + 1)
          throw Error("ping mismatch");
        times.push(Number(process.hrtime.bigint() - start) / 1000);
      }
      times.sort((a, b) => a - b);
      const report = {
        activatedAt,
        results,
        pingUs: times[50],
        rss: process.memoryUsage().rss,
        node: process.versions.node,
      };
      fs.writeFileSync(path.join(root, "observed.json"), JSON.stringify(report));
      return report;
    }),
  );
};
