import type * as vscode from "vscode";
import { commandFileInterest } from "./command_providers";
import { commandLog } from "./events";
import { windowEvent } from "./extension_window";
import { Position, Range, Selection } from "./positions";
import { providerCommands, runProviderCommand } from "./provider_commands";
import { enumValues, providerTypes } from "./provider_types";
import {
  TextEdit,
  Uri,
  WorkspaceEdit,
  activatePackage,
  api,
  contributed,
  current,
  extensions,
  languageSession,
  registered,
  workspaceDirectory,
} from "./vscode_host";

const runtimeEnums = {
  UIKind: enumValues(["Desktop", "Web"], 1),
  ExtensionMode: enumValues(["Production", "Development", "Test"], 1),
  SyntaxTokenType: enumValues(["Other", "Comment", "String", "RegEx"]),
  IndentAction: enumValues(["None", "Indent", "IndentOutdent", "Outdent"]),
  TextDocumentChangeReason: enumValues(["Undo", "Redo"], 1),
};
function changeReason(action?: string) {
  if (action === "undo") return runtimeEnums.TextDocumentChangeReason.Undo;
  if (action === "redo") return runtimeEnums.TextDocumentChangeReason.Redo;
}
for (const [name, value] of Object.entries({
  Empty: "",
  QuickFix: "quickfix",
  Refactor: "refactor",
  RefactorExtract: "refactor.extract",
  RefactorInline: "refactor.inline",
  RefactorMove: "refactor.move",
  RefactorRewrite: "refactor.rewrite",
  Source: "source",
  SourceOrganizeImports: "source.organizeImports",
  SourceFixAll: "source.fixAll",
  Notebook: "notebook",
}))
  (providerTypes.CodeActionKind as typeof providerTypes.CodeActionKind & Record<string, unknown>)[
    name
  ] = new providerTypes.CodeActionKind(value);
let remoteCommands = new Set<string>();
let commandCatalogQueued = false;
let nextWindowRequest = 0;
const windowRequests = new Map();
const missingCommand = Symbol("missing command");

function publishCommandCatalog() {
  if (commandCatalogQueued) return;
  commandCatalogQueued = true;
  queueMicrotask(() => {
    commandCatalogQueued = false;
    windowEvent({
      kind: "catalog",
      catalog: {
        fileListeners: Object.fromEntries(commandFileInterest),
        extensions: [...extensions.keys()],
        commands: [
          ...new Set([
            ...registered.keys(),
            ...(languageSession ? Object.keys(providerCommands) : contributed.keys()),
          ]),
        ],
        documents: languageSession ? [...languageSession.documents.keys()] : [],
        root: languageSession ? languageSession.folders[0]?.uri.fsPath : workspaceDirectory,
        language: !!languageSession,
        trusted: api.workspace.isTrusted,
      },
    });
  });
}

// Encode objects as entries so ordinary extension properties cannot be mistaken
// for transport tags. Positions and URIs regain their methods in the other host.
type Packed =
  | null
  | boolean
  | number
  | string
  | Packed[]
  | { type: "undefined" }
  | { type: "uri" | "bytes"; value: string }
  | { type: "position"; value: [number, number] }
  | { type: "selection" | "range"; value: [Packed, Packed] }
  | { type: "workspaceEdit"; value: Packed }
  | { type: "object"; name?: string; value: [string, Packed][] };
function pack(value: unknown): Packed {
  if (value === undefined) return { type: "undefined" };
  if (
    value === null ||
    typeof value === "string" ||
    typeof value === "boolean" ||
    typeof value === "number"
  )
    return value;
  if (value instanceof Uri) return { type: "uri", value: value.toString() };
  if (value instanceof Position) return { type: "position", value: [value.line, value.character] };
  if (value instanceof Selection)
    return { type: "selection", value: [pack(value.anchor), pack(value.active)] };
  if (value instanceof Range) return { type: "range", value: [pack(value.start), pack(value.end)] };
  if (value instanceof Uint8Array)
    return { type: "bytes", value: Buffer.from(value).toString("base64") };
  if (Array.isArray(value)) return value.map(pack);
  if (typeof value !== "object") throw new TypeError("Unsupported extension command argument");
  if (value instanceof WorkspaceEdit)
    return {
      type: "workspaceEdit",
      value: pack(
        value.operations.map((op) => (op.text ? { entries: [...op.text.values()] } : op)),
      ),
    };
  const name = Object.entries(providerTypes).find(
    ([, ctor]) => typeof ctor === "function" && value instanceof ctor,
  )?.[0];
  return {
    type: "object",
    name: name ?? (value instanceof TextEdit ? "TextEdit" : undefined),
    value: Object.entries(value).map(([k, v]) => [k, pack(v)]),
  };
}
function unpack(data: unknown): unknown {
  if (data === null || typeof data !== "object") return data;
  if (Array.isArray(data)) return data.map(unpack);
  if (!("type" in data)) throw Error("Missing extension command result type");
  const v = "value" in data ? data.value : undefined;
  const invalid = () => new TypeError(`Invalid extension command result: ${String(data.type)}`);

  switch (data.type) {
    case "undefined":
      return undefined;
    case "uri":
      if (typeof v !== "string") throw invalid();
      return Uri.parse(v, true);
    case "position":
      if (!Array.isArray(v) || v.length !== 2 || !v.every(Number.isInteger)) throw invalid();
      return new Position(v[0], v[1]);
    case "range":
    case "selection": {
      if (!Array.isArray(v) || v.length !== 2) throw invalid();
      const [a, b] = v.map(unpack);
      if (!(a instanceof Position && b instanceof Position)) throw invalid();
      return data.type === "range" ? new Range(a, b) : new Selection(a, b);
    }
    case "bytes":
      if (typeof v !== "string") throw invalid();
      return Uint8Array.from(Buffer.from(v, "base64"));
    case "workspaceEdit": {
      const edit = new WorkspaceEdit();
      const operations = unpack(v);
      if (!Array.isArray(operations)) throw invalid();
      for (const op of operations) {
        if (!op || typeof op !== "object") throw invalid();
        if (op.entries) for (const [uri, edits] of op.entries) edit.set(uri, edits);
        else edit.operations.push(op);
      }
      return edit;
    }
    case "object": {
      if (!Array.isArray(v)) throw invalid();
      const obj = Object.fromEntries(
        v.map((pair: unknown) => {
          if (!Array.isArray(pair) || pair.length !== 2 || typeof pair[0] !== "string")
            throw invalid();
          return [pair[0], unpack(pair[1])];
        }),
      );
      const name = "name" in data ? data.name : undefined;
      const ctor =
        name === "TextEdit"
          ? TextEdit
          : typeof name === "string" &&
            Object.hasOwn(providerTypes, name) &&
            Reflect.get(providerTypes, name);
      if (typeof ctor === "function") Object.setPrototypeOf(obj, ctor.prototype);
      return obj;
    }
    default:
      throw new Error("Unsupported extension command result");
  }
}
function windowRequest<T = unknown>(event: Record<string, unknown> & { kind: string }): Promise<T> {
  if (event.kind === "document") {
    const owner =
      commandLog.getStore() ??
      (extensions.size === 1 ? extensions.keys().next().value : current?.extensionId);
    event = { ...event, owner };
  }
  const id = ++nextWindowRequest;
  return new Promise((resolve, reject) => {
    windowRequests.set(id, { resolve, reject });
    try {
      windowEvent({ ...event, id });
    } catch (error) {
      windowRequests.delete(id);
      reject(error);
    }
  });
}
function routeCommand(command: string, args: unknown[], uri?: vscode.Uri) {
  return windowRequest({
    kind: "route",
    command,
    args: pack(args),
    uri: uri?.toString(),
    path: uri?.scheme === "file" ? uri.fsPath : undefined,
  });
}
async function invokeRemote(event: { command: string; args: unknown; id: number }) {
  try {
    const args = unpack(event.args);
    if (!Array.isArray(args)) throw TypeError("Expected extension command arguments");
    const value = await executeLocalCommand(event.command, args);
    windowEvent({ kind: "result", id: event.id, value: pack(value) });
  } catch (error) {
    windowEvent({
      kind: "result",
      id: event.id,
      error: error instanceof Error ? error.message : String(error),
    });
  }
}
async function executeLocalCommand(id: string, args: unknown[]) {
  if (languageSession && Object.hasOwn(providerCommands, id)) return runProviderCommand(id, args);
  let entry = registered.get(id);
  if (!entry && contributed.has(id)) {
    await activatePackage(contributed.get(id), extensions.get(commandLog.getStore() ?? ""));
    entry = registered.get(id);
  }
  if (!entry) throw new Error(`Unsupported command ${id}`);
  return commandLog.run(entry.owner.metadata.id, () => entry.callback(...args));
}
function commandResponse(event: {
  id: number;
  error?: string;
  missing?: boolean;
  value?: unknown;
}) {
  const pending = windowRequests.get(event.id);
  if (!pending) return;
  windowRequests.delete(event.id);
  if (event.error) pending.reject(new Error(event.error));
  else {
    try {
      pending.resolve(event.missing ? missingCommand : unpack(event.value));
    } catch (error) {
      pending.reject(error);
    }
  }
}

export { MarkdownString, enumValues, providerTypes } from "./provider_types";
export {
  changeReason,
  commandResponse,
  executeLocalCommand,
  invokeRemote,
  missingCommand,
  publishCommandCatalog,
  remoteCommands,
  routeCommand,
  runtimeEnums,
  windowRequest,
  windowRequests,
};

// A package can be upgraded independently of the desktop.
export const interactiveServices = process.env.DOTDIR_INTERACTIVE_SERVICES === "1";
delete process.env.DOTDIR_INTERACTIVE_SERVICES;
