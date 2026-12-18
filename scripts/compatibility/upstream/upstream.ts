import { CancellationToken } from "vs/base/common/cancellation.js";
import "vs/workbench/api/common/extHost.common.services.js";
import "vs/workbench/api/node/extHost.node.services.js";
import { ExtensionHostMain } from "vs/workbench/api/common/extensionHostMain.js";
import { RPCProtocol } from "vs/workbench/services/extensions/common/rpcProtocol.js";
import {
  MainContext,
  ExtHostContext,
  ISuggestDataDtoField,
  ISuggestResultDtoField,
} from "vs/workbench/api/common/extHost.protocol.js";
import { Emitter } from "vs/base/common/event.js";
import { URI } from "vs/base/common/uri.js";
import fs from "node:fs";
import path from "node:path";
const [profile, extension] = process.argv.slice(2);
const root = path.join(profile, "workspace");
const workspace = URI.file(root),
  file = URI.file(path.join(root, "fixture.txt"));
const manifest = JSON.parse(fs.readFileSync(path.join(extension, "package.json"), "utf8"));
const id = manifest.publisher + "." + manifest.name;
const identifier = { value: id, _lower: id };
const desc = {
  ...manifest,
  identifier,
  extensionLocation: URI.file(extension),
  isBuiltin: false,
  isUserBuiltin: false,
  isUnderDevelopment: true,
  targetPlatform: "universal",
};
const a = new Emitter(),
  b = new Emitter();
// Keep the wire codec and proxy identifiers identical on both sides.
const endpoint = (incoming, outgoing) => ({
  onMessage: incoming.event,
  send: (message) => queueMicrotask(() => outgoing.fire(message)),
  drain: async () => {},
});
const rpc = new RPCProtocol(endpoint(a, b));
const calls = new Set<string>();
const ext = (name) => rpc.getProxy(ExtHostContext["ExtHost" + name]);
const handles = {};
async function service(name, method, args) {
  if (method === "$registerCompletionsProvider" || method === "$registerInlayHintsProvider") {
    handles[method] = args[0];
    calls.add(name + "." + method);
    return;
  }
  calls.add(name + "." + method);
  if (process.env.OMIT_EDITOR_BRIDGE) {
    if (method === "$executeCommand") throw Error("Missing MainThread command handler");
    if (method === "$tryApplyWorkspaceEdit") return false;
  }
  if (method === "$executeCommand" && args[0] === "_executeInlayHintProvider") {
    const result = await ext("LanguageFeatures").$provideInlayHints(
      handles.$registerInlayHintsProvider,
      ...args[1],
      CancellationToken.None,
    );
    return result?.hints ?? [];
  }
  if (method === "$executeCommand" && args[0] === "_executeCompletionItemProvider") {
    const result = await ext("LanguageFeatures").$provideCompletionItems(
      handles.$registerCompletionsProvider,
      args[1][0],
      args[1][1],
      { triggerKind: 0 },
      CancellationToken.None,
    );
    return {
      suggestions: (result?.[ISuggestResultDtoField.completions] ?? []).map((item) => ({
        label: item[ISuggestDataDtoField.label],
        kind: item[ISuggestDataDtoField.kind],
        range: result[ISuggestResultDtoField.defaultRanges],
      })),
    };
  }
  if (method === "$tryApplyWorkspaceEdit") {
    const edits = args[0].value.edits;
    if (
      edits.length !== 1 ||
      URI.revive(edits[0].resource).toString() !== file.toString() ||
      edits[0].versionId !== 1
    )
      return false;
    const { range, text } = edits[0].textEdit;
    if (
      range.startLineNumber !== 1 ||
      range.endLineNumber !== 1 ||
      range.startColumn !== 1 ||
      range.endColumn !== 4
    )
      return false;
    await ext("Documents").$acceptModelChanged(
      file,
      {
        changes: [{ range, rangeOffset: 0, rangeLength: 3, text }],
        eol: "\n",
        versionId: 2,
        isUndoing: false,
        isRedoing: false,
        isFlush: false,
        isEolChange: false,
      },
      true,
    );
    return true;
  }
  if (method === "$getInitialState") return { isFocused: true, isActive: true };
  if (method === "$getTools") return [];
  if (method === "$executeCommand") throw Error("No workbench binding for " + args[0]);
  // No workbench. Only acknowledge observed one-way calls and empty storage.
  if (!acknowledged.has(name + "." + method))
    throw Error("Unimplemented RPC " + name + "." + method);
}
const acknowledged = new Set([
  "MainThreadCommands.$fireCommandActivationEvent",
  "MainThreadCommands.$registerCommand",
  "MainThreadDebugService.$registerDebugTypes",
  "MainThreadDiagnostics.$changeMany",
  "MainThreadExtensionService.$onDidActivateExtension",
  "MainThreadExtensionService.$onWillActivateExtension",
  "MainThreadExtensionService.$setPerformanceMarks",
  "MainThreadFileSystem.$ensureActivation",
  "MainThreadLogger.$createLogger",
  "MainThreadLogger.$flush",
  "MainThreadLogger.$log",
  "MainThreadLogger.$registerLogger",
  "MainThreadSearch.$registerTextSearchProvider",
  "MainThreadStorage.$initializeExtensionStorage",
  "MainThreadTask.$registerSupportedExecutions",
  "MainThreadTask.$registerTaskSystem",
  "MainThreadTelemetry.$publicLog2",
  "MainThreadTerminalService.$registerProcessSupport",
]);
for (const [name, proxy] of Object.entries(MainContext)) {
  rpc.set(
    proxy,
    new Proxy(
      {},
      {
        get: (_, method) =>
          typeof method === "string" && method.startsWith("$")
            ? (...args) => service(name, method, args)
            : undefined,
      },
    ),
  );
}
const init = {
  version: "1.150.0",
  quality: "stable",
  parentPid: 0,
  environment: {
    appName: "DotDir laboratory",
    appHost: "desktop",
    appLanguage: "en",
    appUriScheme: "dotdirprobe",
    appRoot: URI.file(profile),
    globalStorageHome: URI.file(path.join(profile, "storage")),
    workspaceStorageHome: URI.file(path.join(profile, "workspaceStorage")),
    isExtensionDevelopmentDebug: false,
    isExtensionTelemetryLoggingOnly: true,
    skipWorkspaceStorageLock: true,
    useHostProxy: false,
  },
  workspace: {
    id: "lab",
    name: "workspace",
    configuration: null,
    isUntitled: false,
    transient: false,
  },
  extensions: {
    versionId: 1,
    allExtensions: [desc],
    myExtensions: [identifier],
    activationEvents: { [id]: manifest.activationEvents },
  },
  telemetryInfo: {
    sessionId: "test",
    machineId: "test",
    sqmId: "test",
    devDeviceId: "test",
    firstSessionDate: "",
    msftInternal: false,
  },
  logLevel: 6,
  loggers: [],
  logsLocation: URI.parse("memory:/logs"),
  autoStart: true,
  remote: { isRemote: false, connectionData: null },
  consoleForward: { includeStack: false, logNative: false },
  uiKind: 1,
};
const host = new ExtensionHostMain(
  endpoint(b, a),
  init,
  {
    pid: process.pid,
    exit: (code) => process.exit(code),
    fsExists: async (f) => fs.existsSync(f),
    fsRealpath: fs.promises.realpath,
  },
  null,
);
const empty = { contents: {}, keys: [], overrides: [] };
await ext("Configuration").$initializeConfiguration({
  defaults: empty,
  policy: empty,
  application: empty,
  userLocal: empty,
  userRemote: empty,
  workspace: empty,
  folders: [],
  configurationScopes: [],
});
await ext("Workspace").$initializeWorkspace(
  { ...init.workspace, folders: [{ uri: workspace, index: 0, name: "workspace" }] },
  0,
  true,
);
await ext("DocumentsAndEditors").$acceptDocumentsAndEditorsDelta({
  addedDocuments: [
    {
      uri: file,
      versionId: 1,
      lines: ["abc", ""],
      EOL: "\n",
      languageId: "plaintext",
      isDirty: false,
      encoding: "utf8",
    },
  ],
});
await ext("ExtensionService").$activateByEvent("onCommand:dotdirprobe.run", 0);
await ext("Commands").$executeContributedCommand("dotdirprobe.run");
fs.writeFileSync(path.join(profile, "calls"), [...calls].sort().join("\n"));
host.terminate("probe completed");
