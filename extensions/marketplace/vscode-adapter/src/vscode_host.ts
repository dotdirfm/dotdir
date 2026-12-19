import { valueProviders, valueApi } from "./debug_values";
import { notebookDataApi } from "./notebook_data";
import {
  notebookWorkspace,
  notebookWindow,
  notebooks,
  notebookDocuments,
  visibleNotebookEditors,
  activeNotebookEditor,
  applyNotebookEdit,
} from "./notebooks";
import { debugApi } from "./debug";
import { testingApi } from "./testing";
import { AsyncLocalStorage } from "node:async_hooks";
import childProcess from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, realpathSync, statSync } from "node:fs";
import { lstat, readFile, stat } from "node:fs/promises";
import {
  createRequire,
  flushCompileCache,
  registerHooks,
  syncBuiltinESMExports,
} from "node:module";
import { basename, isAbsolute, posix, relative, resolve, sep } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath, pathToFileURL } from "node:url";
import { format as formatLog } from "node:util";
import type * as vscode from "vscode";
import environment from "../../../sdk/environment.json";
import compatibilityVersion from "../vscode-version.txt";
import { createParticipant, openConversation } from "./chat";
import {
  commandFileEvents,
  commandProvider,
  commandProviders,
  dropCommandFiles,
} from "./command_providers";
import { Disposable, EventEmitter, commandLog } from "./events";
import { extensionAuthentication, secretStorage } from "./extension_accounts";
import {
  enumValues,
  executeLocalCommand,
  missingCommand,
  providerTypes,
  publishCommandCatalog,
  remoteCommands,
  routeCommand,
  runtimeEnums,
  windowRequest,
} from "./extension_commands";
import {
  applyCustomText,
  customChanges,
  customSaves,
  customViews,
  openCustom,
  registerCustomEditorProvider,
} from "./extension_custom";
import {
  TabInputCustom,
  TabInputNotebook,
  TabInputTerminal,
  TabInputText,
  TabInputTextDiff,
  TabInputWebview,
  commandContentProviders,
  createTextEditorDecorationType,
  documentClosed,
  documentOpened,
  editorEvents,
  editorOptions,
  getLanguages,
  insertSnippet,
  knownTextDocuments,
  legacyChanges,
  liveEditors,
  liveGroups,
  managedOpenTextDocument,
  managedSave,
  managedSaveAll,
  managedShowTextDocument,
  pickPaths,
  registerTextDocumentContentProvider,
  syncSelection,
  writableSelections,
  revealRange,
  setDecorations,
  setEditorOptions,
  setTextDocumentLanguage,
  snippetVariables,
  transcode,
} from "./extension_documents";
import { quickIcon } from "./extension_icons";
import { createSourceControl, repositoryProgress, scm } from "./extension_scm";
import {
  CustomExecution,
  ProcessExecution,
  ShellExecution,
  Task,
  TaskGroup,
  pickTask,
  tasks,
} from "./extension_tasks";
import { transferLanguages, transferTypes } from "./extension_transfers";
import { TreeItem, createTreeView, extensionTrees } from "./extension_trees";
import { createWebviewService, panelUUID } from "./extension_webviews";
import {
  ColorThemeKind,
  TerminalLink,
  TerminalProfile,
  activeTerminal,
  createCommentController,
  createDiagnosticCollection,
  createLanguageStatusItem,
  createStatusBarItem,
  createTerminal,
  currentTheme,
  currentThemeName,
  currentWindowState,
  diagnosticChanges,
  getDiagnostics,
  initialWindow,
  publishTerminalProviders,
  registerTerminalLinkProvider,
  registerTerminalProfileProvider,
  setStatusBarMessage,
  shellEnded,
  shellStarted,
  stateChanged,
  terminalActivated,
  terminalClosed,
  terminalEnvironment,
  terminalIntegrationChanged,
  terminalList,
  terminalOpened,
  themeChanges,
  windowChanges,
  windowEvent,
} from "./extension_window";
import {
  FileDecoration,
  decorationProviders,
  registerFileDecorationProvider,
} from "./file_decorations";
import { HierarchyItem } from "./hierarchy";
import {
  inspectDefinitions,
  languageModels,
  registerDefinitions,
  registerModel,
  registerTool,
} from "./models";
import {
  documentScore,
  emptyProviderResult,
  providerCommands,
  runProviderCommand,
} from "./provider_commands";
import { TimelineItem, TimelineTriggerKind, registerTimeline } from "./timeline";
import {
  changedWorkspaceSettings,
  configurationUpdate,
  getConfiguration,
} from "./vscode_configuration";
import {
  FileSystemError,
  RelativePattern,
  createFileSystemWatcher,
  fileTypes,
  findFiles,
  registerFileSystemProvider,
  workspaceFs,
} from "./vscode_fs";
import { gitCommands, gitFallback, nativeGitCommand, runGitCommand } from "./vscode_git";
import {
  LanguageSession,
  SemanticTokens,
  SemanticTokensBuilder,
  SemanticTokensLegend,
} from "./vscode_language";
import { extensionMementos } from "./vscode_memento";
import {
  CancellationTokenSource,
  ExtensionQuickInput,
  ThemeIcon,
  backButton,
  showInputBox,
  showQuickPick,
} from "./vscode_prompts";

// Stdout carries protocol messages only, including when an extension logs.
const protocol = process.stdout.write.bind(process.stdout);
const send = (message: unknown) => protocol(`${JSON.stringify(message)}\n`);

function errorDetails(reason: unknown) {
  const error =
    reason && typeof reason === "object"
      ? (reason as { message?: unknown; stack?: unknown })
      : undefined;
  const message = String(error?.message ?? reason);
  const stack =
    typeof error?.stack === "string"
      ? error.stack.split("\n").slice(1).join("\n").slice(0, 8192)
      : undefined;
  return { message, stack };
}
if (process.env.DOTDIR_VSCODE_LANGUAGE !== "1") {
  const stderr = process.stderr.write.bind(process.stderr);
  process.stderr.write = new Proxy(process.stderr.write, {
    apply(_target, _receiver, args) {
      const [chunk, encoding, callback] = args;
      const extension = commandLog.getStore();
      if (!extension) return stderr(chunk, encoding, callback);
      const buffer =
        typeof chunk === "string"
          ? Buffer.from(
              chunk,
              typeof encoding === "string" && Buffer.isEncoding(encoding) ? encoding : undefined,
            )
          : Buffer.from(chunk);
      const written = send({
        type: "log",
        extension,
        message: buffer.subarray(0, 8192).toString(),
      });
      const done = typeof encoding === "function" ? encoding : callback;
      if (done) queueMicrotask(done);
      return written;
    },
  });
}
process.stdout.write = process.stderr.write.bind(process.stderr);
// Extensions sometimes start optional UI commands without awaiting their promises.
process.on("unhandledRejection", (reason) =>
  console.error("Unhandled extension rejection:", reason),
);

function desktopCommandArguments(args: unknown[]) {
  const item = args[0];
  if (
    args.length !== 1 ||
    !item ||
    typeof item !== "object" ||
    !("$dotdirMenuUri" in item) ||
    typeof item.$dotdirMenuUri !== "string"
  )
    return args;
  const uri = Uri.parse(item.$dotdirMenuUri, true);
  if (!("selection" in item) || !Array.isArray(item.selection)) return [uri];
  return [
    uri,
    item.selection.map((value: unknown) => {
      if (typeof value !== "string") throw TypeError("Expected a selection URI");
      return Uri.parse(value, true);
    }),
  ];
}

class Uri {
  declare url: URL;

  constructor(url: URL) {
    this.url = url;
  }
  static parse(value: string, strict = false) {
    if (typeof value !== "string") throw TypeError("Expected URI string");
    if (!/^[a-z][a-z0-9+.-]*:/i.test(value)) {
      if (strict) throw new TypeError("Expected a URI scheme");
      return new Uri(
        new URL(value.startsWith("//") ? `file:${value}` : `file:///${value.replace(/^\//, "")}`),
      );
    }
    return new Uri(new URL(value));
  }
  static file(path: string) {
    return new Uri(pathToFileURL(path));
  }
  static from({
    scheme,
    authority = "",
    path = "",
    query = "",
    fragment = "",
  }: {
    scheme: string;
    authority?: string;
    path?: string;
    query?: string;
    fragment?: string;
  }) {
    if (!/^[a-z][a-z0-9+.-]*$/i.test(scheme)) throw TypeError("Invalid URI scheme");
    if (authority && path && !path.startsWith("/")) throw TypeError("Expected absolute URI path");
    if (!authority && path.startsWith("//")) throw TypeError("Unexpected URI authority");
    if (scheme === "file" && !path.startsWith("/")) path = `/${path}`;
    const host = authority || scheme === "file" ? `//${authority}` : "";
    const encodedPath = path.split("/").map(encodeURIComponent).join("/");
    const search = query ? `?${encodeURIComponent(query)}` : "";
    const hash = fragment ? `#${encodeURIComponent(fragment)}` : "";
    return Uri.parse(`${scheme}:${host}${encodedPath}${search}${hash}`);
  }
  static joinPath(uri: vscode.Uri, ...parts: string[]) {
    return uri.with({ path: posix.join(uri.path, ...parts) });
  }
  get fsPath() {
    return this.scheme === "file" ? fileURLToPath(this.url) : this.path;
  }
  get scheme() {
    return this.url.protocol.slice(0, -1);
  }
  get authority() {
    return this.url.host;
  }
  get path() {
    return decodeURIComponent(this.url.pathname);
  }
  get query() {
    return decodeURIComponent(this.url.search.slice(1));
  }
  get fragment() {
    return decodeURIComponent(this.url.hash.slice(1));
  }
  with(change: { [K in keyof ReturnType<Uri["toJSON"]>]?: string | null }) {
    // WHATWG URL setters silently ignore changes between special and custom
    // schemes. Build a fresh URL so virtual documents keep their scheme.
    const parts = this.toJSON();
    for (const key of Object.keys(parts) as (keyof typeof parts)[]) {
      const value = change[key];
      if (value !== undefined) parts[key] = value ?? "";
    }
    const updated = Uri.from(parts);
    // Keep an untouched query opaque, e.g. for signed HTTPS resource URLs.
    if (change.query === undefined) updated.url.search = this.url.search;
    if (change.fragment === undefined) updated.url.hash = this.url.hash;
    return updated;
  }
  toString(skipEncoding = false) {
    if (!skipEncoding) return this.url.href;
    const authority = this.authority || this.scheme === "file" ? `//${this.authority}` : "";
    const path = this.path.replaceAll("?", "%3F").replaceAll("#", "%23");
    const query = this.query ? `?${this.query.replaceAll("#", "%23")}` : "";
    const fragment = this.fragment ? `#${this.fragment}` : "";
    return `${this.scheme}:${authority}${path}${query}${fragment}`;
  }
  toJSON() {
    return {
      scheme: this.scheme,
      authority: this.authority,
      path: this.path,
      query: this.query,
      fragment: this.fragment,
    };
  }
}

function localization() {
  return extensions.get(commandLog.getStore() ?? current?.extensionId ?? "")?.request.localization;
}

function translate(
  messageOrOptions: string | { message: string; comment?: string | string[]; args?: object },
  ...args: unknown[]
) {
  const options =
    typeof messageOrOptions === "string"
      ? {
          message: messageOrOptions,
          args: typeof args[0] === "object" && args[0] !== null ? args[0] : args,
        }
      : messageOrOptions;
  const { message, comment, args: values = {} } = options;
  const note = Array.isArray(comment) ? comment.join("") : comment;
  const key = note ? `${message}/${note}` : message;
  const messages = localization()?.bundle?.messages;
  const text = messages && Object.hasOwn(messages, key) ? messages[key] : message;
  return text.replace(/\{([^{}]+)\}/g, (placeholder: string, name: string) =>
    Object.hasOwn(values, name) ? String(Reflect.get(values, name)) : placeholder,
  );
}

// Only an index crosses the process boundary. MessageItem objects (including
// extension-owned fields) stay alive in the originating JavaScript context.
const messageContext = new AsyncLocalStorage<{
  command?: number;
  activating?: boolean;
  rename?: {
    id: number;
    baseline: ReturnType<typeof workspaceBaseline>;
    tasks: Promise<unknown>[];
  };
}>();
const messageReplies = new Map();
let nextMessage = 0;

async function showMessage(
  severity: string,
  message: string,
  ...items: (string | vscode.MessageItem | vscode.MessageOptions)[]
) {
  let detail;
  if (items.length && typeof items[0] !== "string" && !("title" in items[0])) {
    detail = items[0].detail;
    items.shift();
  }
  if (typeof message !== "string") throw new TypeError("Expected a notification message");
  const actions = items.map((item) => {
    const title = typeof item === "string" ? item : "title" in item ? item.title : undefined;
    if (typeof title !== "string") throw new TypeError("Expected a notification action title");
    return title;
  });
  const id = ++nextMessage;
  const request = {
    command: messageContext.getStore()?.command,
    activating: !!messageContext.getStore()?.activating && !languageSession?.activated,
    id,
    severity,
    message,
    detail: typeof detail === "string" ? detail : undefined,
    actions,
    extension: commandLog.getStore() ?? current?.extensionId ?? "VS Code extension",
  };
  try {
    const selected = await new Promise((resolve) => {
      messageReplies.set(id, resolve);
      if (languageSession) languageSession.send({ method: "dotdir/showMessage", params: request });
      else send({ type: "show_message", request });
    });
    return Number.isInteger(selected) ? items[selected as number] : undefined;
  } finally {
    messageReplies.delete(id);
  }
}

const progressLocations = Object.freeze({ SourceControl: 1, Window: 10, Notification: 15 });
const progressTasks = new Map<number, () => void>();
let nextProgress = 0;

function sendProgress(
  request: { id: number } & (
    | {
        kind: "begin";
        notification: boolean;
        cancellable: boolean;
        title: string;
        command?: number;
        activating: boolean;
      }
    | { kind: "report"; message: string; percent?: number }
    | { kind: "end" }
  ),
) {
  if (languageSession) languageSession.send({ method: "dotdir/progress", params: request });
  else send({ type: "progress", request });
}

async function withProgress<T>(
  options: vscode.ProgressOptions,
  task: (
    progress: vscode.Progress<{ message?: string; increment?: number }>,
    token: vscode.CancellationToken,
  ) => Thenable<T>,
) {
  const id = ++nextProgress;
  const source = new CancellationTokenSource();
  const context = messageContext.getStore();
  const repository =
    options.location === progressLocations.SourceControl &&
    repositoryProgress(commandLog.getStore()!, id);
  const notification = options.location === progressLocations.Notification;
  progressTasks.set(
    id,
    AsyncLocalStorage.bind(() => source.cancel()),
  );
  let percent: number | undefined;
  let message = "";
  try {
    if (repository) repository(options.title || "Working…");
    else
      sendProgress({
        kind: "begin",
        id,
        notification,
        cancellable: notification && options.cancellable === true,
        title: options.title || commandLog.getStore() || "Extension task",
        command: context?.command,
        activating: !!context?.activating && !languageSession?.activated,
      });
    return await task(
      {
        report(step) {
          if (!progressTasks.has(id)) return;
          if (typeof step.message === "string") message = step.message;
          if (typeof step.increment === "number" && Number.isFinite(step.increment))
            percent = Math.max(0, Math.min(100, (percent ?? 0) + step.increment));
          if (repository)
            repository(
              [options.title, message, percent == null ? "" : `${percent}%`]
                .filter(Boolean)
                .join(" · "),
            );
          else sendProgress({ kind: "report", id, message, percent });
        },
      },
      source.token,
    );
  } finally {
    progressTasks.delete(id);
    source.dispose();
    if (repository) repository(undefined);
    else sendProgress({ kind: "end", id });
  }
}

let nextChannel = 0;
const logLevels = Object.freeze(enumValues(["Off", "Trace", "Debug", "Info", "Warning", "Error"]));
function createOutputChannel(name: string, options?: string | { log: true }) {
  const owner = commandLog.getStore() ?? current?.extensionId ?? "Extension";
  const handle = ++nextChannel;
  let disposed = false;
  function emit(action: string, fields: Record<string, unknown> = {}) {
    if (!disposed) windowEvent({ kind: "output", handle, action, ...fields });
  }
  emit("create", { name, owner });
  function append(text: string) {
    if (disposed || !text) return;
    emit("append", { text });
    commandLog.run(owner, () => console.error(`[${name}]`, text.trimEnd()));
  }
  const channel = {
    name,
    append,
    appendLine: (value: string) => append(`${value}\n`),
    clear: () => emit("replace", { text: "" }),
    replace: (text: string) => emit("replace", { text }),
    show(columnOrPreserveFocus?: vscode.ViewColumn | boolean, preserveFocus = false) {
      emit("show", {
        preserveFocus:
          typeof columnOrPreserveFocus === "boolean" ? columnOrPreserveFocus : preserveFocus,
      });
    },
    hide: () => emit("hide"),
    dispose() {
      emit("dispose");
      disposed = true;
    },
  };
  if (typeof options === "object" && options.log) {
    const log =
      (level: string, severity: number) =>
      (...args: unknown[]) => {
        if (hostLevel !== logLevels.Off && severity >= hostLevel)
          channel.appendLine(`[${level}] ${formatLog(...args)}`);
      };
    return {
      ...channel,
      get logLevel() {
        return hostLevel;
      },
      onDidChangeLogLevel: logChanged.event,
      trace: log("trace", 1),
      debug: log("debug", 2),
      info: log("info", 3),
      warn: log("warn", 4),
      error: log("error", 5),
    };
  }
  return channel;
}

import { Position, Range, Selection } from "./positions.js";
class TextDocument {
  declare encoding: string;
  declare fileName: string;
  declare languageId: string;
  declare uri: vscode.Uri;
  declare isUntitled: boolean;
  declare isDirty: boolean;
  declare isClosed: boolean;
  declare version: number;
  declare text: string;
  declare eol: vscode.EndOfLine;
  declare lines: string[];
  declare offsets: number[];

  constructor(
    snapshot: Pick<import("./generated.js").Snapshot, "text" | "version"> & {
      encoding?: string;
      fileName?: string;
      languageId?: string;
      uri?: vscode.Uri;
    },
  ) {
    this.encoding = snapshot.encoding ?? "utf8";
    this.fileName = snapshot.fileName ?? snapshot.uri?.fsPath ?? "";
    this.languageId = snapshot.languageId ?? "plaintext";
    this.uri = snapshot.uri ?? Uri.file(this.fileName);
    this.isUntitled = false;
    this.isDirty = false;
    this.isClosed = false;
    this.update(snapshot.text, snapshot.version);
  }

  update(text: string, version: number) {
    this.version = version;
    this.text = text;
    this.eol = /\r?\n/.exec(this.text)?.[0] === "\r\n" ? 2 : 1;
    this.lines = this.text.split(/\r?\n/);
    this.offsets = [0];
    for (const newline of this.text.matchAll(/\n/g)) this.offsets.push(newline.index + 1);
  }

  async save() {
    return !!(await managedSave(this.uri, false, this));
  }

  get lineCount() {
    return this.lines.length;
  }

  validatePosition(position: vscode.Position): Position {
    const line = Math.max(0, Math.min(this.lines.length - 1, position.line));
    const character =
      position.line < 0
        ? 0
        : position.line >= this.lines.length
          ? this.lines[line].length
          : Math.max(0, Math.min(this.lines[line].length, position.character));
    return new Position(line, character);
  }
  validateRange(range: vscode.Range): Range {
    return new Range(this.validatePosition(range.start), this.validatePosition(range.end));
  }
  offsetAt(position: Pick<vscode.Position, "line" | "character">) {
    if (position.line >= this.lineCount) return this.text.length;
    return (
      this.offsets[position.line] + Math.min(position.character, this.lines[position.line].length)
    );
  }

  positionAt(offset: number) {
    const bounded = Math.max(0, Math.min(offset, this.text.length));
    let low = 0,
      high = this.offsets.length;
    while (low + 1 < high) {
      const middle = (low + high) >>> 1;
      if (this.offsets[middle] <= bounded) low = middle;
      else high = middle;
    }
    return new Position(low, Math.min(bounded - this.offsets[low], this.lines[low].length));
  }

  getText(range?: vscode.Range) {
    return range
      ? this.text.slice(this.offsetAt(range.start), this.offsetAt(range.end))
      : this.text;
  }

  getWordRangeAtPosition(position: vscode.Position, pattern?: RegExp) {
    if (!pattern) {
      const sessions = languageSession
        ? [languageSession]
        : [...commandProviders.values()].map((p) => p.session);
      for (const session of sessions)
        for (const rule of session.editingRules)
          if (rule.language === this.languageId && rule.wordPattern) pattern = rule.wordPattern;
    }
    pattern ??= /[\p{L}\p{N}_]+/u;
    const matches = new RegExp(pattern.source, `${pattern.flags.replace(/[gy]/g, "")}g`);
    for (const match of this.lineAt(position).text.matchAll(matches)) {
      if (!match[0].length || match.index > position.character) continue;
      const end = match.index + match[0].length;
      if (end >= position.character)
        return new Range(position.line, match.index, position.line, end);
    }
  }

  lineAt(line: number | vscode.Position) {
    const number = typeof line === "number" ? line : line.line;
    const text = this.lines[number];
    if (text === undefined) throw new RangeError("Invalid line number");
    return {
      lineNumber: number,
      text,
      range: new Range(number, 0, number, text.length),
      rangeIncludingLineBreak:
        number + 1 < this.lineCount
          ? new Range(number, 0, number + 1, 0)
          : new Range(number, 0, number, text.length),
      firstNonWhitespaceCharacterIndex: text.length - text.trimStart().length,
      isEmptyOrWhitespace: !text.trim(),
    };
  }
}

const extensions = new Map<string, ExtensionRecord>();
const registered = new Map();
const contributed = new Map();
/** @type {Partial<import('./protocol.js').Configuration>} */
let commandConfiguration: Partial<import("./protocol.js").Configuration> = {};
let commandWorkspaceValues: Record<string, unknown> = {};
const commandFoldersChanged = new EventEmitter();
const commandConfigurationChanged = new EventEmitter();
const configurationReplies = new Map();

// Keep routing anchored to the project that owns the host even if the extension
// removes or reorders the first visible folder.
const trustGranted = new EventEmitter();
let folderOverride: vscode.WorkspaceFolder[] | undefined,
  pendingFolders: object | undefined,
  grants: string[] = [];
function projectRoot() {
  return languageSession ? languageSession.folders[0]?.uri.fsPath : workspaceDirectory;
}
function visibleFolders(): vscode.WorkspaceFolder[] {
  if (folderOverride) return folderOverride;
  if (languageSession) return languageSession.folders;
  const folder = commandWorkspace();
  return folder ? [folder] : [];
}
function containsPath(root: string, path: string) {
  const rel = relative(root, path);
  return rel !== ".." && !rel.startsWith(`..${sep}`) && !isAbsolute(rel);
}
function containingFolder(uri: vscode.Uri) {
  if (uri.scheme !== "file") return undefined;
  return visibleFolders()
    .filter((f) => containsPath(f.uri.fsPath, uri.fsPath))
    .sort((a, b) => b.uri.fsPath.length - a.uri.fsPath.length)[0];
}
function fireFolderDiff(old: vscode.WorkspaceFolder[], next: vscode.WorkspaceFolder[]) {
  const difference = (a: vscode.WorkspaceFolder[], b: vscode.WorkspaceFolder[]) =>
    a.filter(
      (f) =>
        !b.some(
          (g) => g.uri.toString() === f.uri.toString() && g.name === f.name && g.index === f.index,
        ),
    );
  const added = difference(next, old),
    removed = difference(old, next);
  if (added.length || removed.length) commandFoldersChanged.fire({ added, removed });
}
function receiveFolders(
  event: { root: string } & (
    | { kind: "grantTrust" }
    | { kind: "folders"; grants: string[]; folders?: { path: string; name: string }[] | null }
  ),
) {
  if (event.root !== projectRoot()) return;
  if (event.kind === "grantTrust") {
    const settings = languageSession?.request ?? commandConfiguration;
    if (!settings.isTrusted) {
      settings.isTrusted = true;
      trustGranted.fire(undefined);
    }
    return;
  }
  grants = event.grants;
  const old = visibleFolders();
  folderOverride = event.folders?.map(({ path, name }, index) => ({
    uri: Uri.file(path),
    name,
    index,
  }));
  fireFolderDiff(old, visibleFolders());
}
function updateWorkspaceFolders(
  start: number,
  count: number | undefined | null,
  ...added: { uri: vscode.Uri; name?: string }[]
) {
  const root = projectRoot(),
    old = visibleFolders();
  count ??= 0;
  if (
    !root ||
    pendingFolders ||
    !Number.isInteger(start) ||
    !Number.isInteger(count) ||
    start < 0 ||
    count < 0 ||
    start + count > old.length
  )
    return false;
  const next: { uri: vscode.Uri; name?: string }[] = old.slice();
  next.splice(start, count, ...added);
  const seen = new Set(),
    folders = [];
  try {
    for (const f of next) {
      if (f.uri.scheme !== "file" || !isAbsolute(f.uri.fsPath)) return false;
      const path = realpathSync(f.uri.fsPath),
        key = process.platform === "win32" ? path.toLowerCase() : path;
      if (seen.has(key) || !statSync(path).isDirectory()) return false;
      if (api.workspace.isTrusted && path !== root && !grants.some((g) => containsPath(g, path)))
        return false;
      seen.add(key);
      folders.push({ path, name: f.name || basename(path) || path });
    }
  } catch {
    return false;
  }
  if (
    folders.length === old.length &&
    folders.every((f, i) => f.path === old[i].uri.fsPath && f.name === old[i].name)
  )
    return false;
  const token = (pendingFolders = {});
  windowRequest<Parameters<typeof receiveFolders>[0]>({
    kind: "document",
    action: "folders",
    root,
    folders,
    previous: folderOverride?.map((f) => ({ path: f.uri.fsPath, name: f.name })),
  }).then(
    (event) => {
      if (token === pendingFolders) {
        pendingFolders = undefined;
        receiveFolders(event);
      }
    },
    (error) => {
      if (token === pendingFolders) pendingFolders = undefined;
      console.error(error);
    },
  );
  return true;
}

function setCommandWorkspace(root: string | null | undefined, values: Record<string, unknown>) {
  const directory = root ?? undefined;
  const previous = commandWorkspaceValues;
  const oldFolders = visibleFolders();
  const changedRoot = workspaceDirectory !== directory;
  if (changedRoot) {
    folderOverride = undefined;
    pendingFolders = undefined;
    grants = [];
  }
  workspaceDirectory = directory;
  if (changedRoot) for (const provider of decorationProviders.values()) provider.register();
  publishCommandCatalog();
  commandWorkspaceValues = values;
  fireFolderDiff(oldFolders, visibleFolders());
  changedWorkspaceSettings(
    previous,
    values,
    commandConfigurationChanged,
    commandConfiguration.configuration,
    commandConfiguration.overrides,
    commandConfiguration.restrictedConfigurations,
  );
}

async function updateCommandConfiguration(
  directory: string | undefined,
  key: string,
  value: unknown,
  target: vscode.ConfigurationTarget | boolean | null | undefined,
  language?: string,
) {
  const { global, update } = configurationUpdate(key, value, target, language);
  if (!global && !directory) throw new Error("No local workspace folder");
  if (
    global &&
    !commandConfiguration.isTrusted &&
    commandConfiguration.restrictedConfigurations?.some(
      (id: string) => id === key || key.startsWith(`${id}.`) || id.startsWith(`${key}.`),
    )
  ) {
    throw new Error("This setting requires a trusted workspace");
  }
  const id = ++nextEdit;
  const reply = new Promise<{ error?: string; values: Record<string, unknown> }>((resolve) =>
    configurationReplies.set(id, resolve),
  );
  send({
    type: global ? "update_user_configuration" : "update_configuration",
    id,
    directory,
    update,
  });
  const result = await reply;
  if (result.error) throw new Error(result.error);
  if (!global && directory === workspaceDirectory) setCommandWorkspace(directory, result.values);
}

const registryChanged = new EventEmitter();
type Metadata = ExtensionRecord["metadata"];
let registry: Map<string, Metadata> | undefined, registryKey: string | undefined;
// Registry publication and installing local packages can happen in either order.
// Never expose stale exports after removal, replacement or a trust transition.
function matchingPackage(entry: Metadata) {
  const local = extensions.get(entry.id);
  return local &&
    local.request.root === entry.extensionPath &&
    local.metadata.packageJSON.version === entry.packageJSON.version
    ? local
    : undefined;
}
function extensionMetadata(id: string) {
  id = id.toLowerCase();
  if (!registry) return extensions.get(id)?.metadata ?? gitFallback(id);
  const entry = registry.get(id);
  return entry ? (matchingPackage(entry)?.metadata ?? entry) : gitFallback(id);
}
async function activateOptionalPackage(entry: Metadata) {
  if (!entry.packageJSON.main) return;
  if (!languageSession) throw Error(`${entry.id} is outside this extension host`);
  const packages = await windowRequest<import("./generated.js").CommandPackage[]>({
    kind: "optionalPackage",
    extension: entry.id,
    node: process.versions.node,
  });
  if (registry?.get(entry.id) !== entry) throw Error(`${entry.id} changed during activation`);
  for (const pkg of packages) {
    const visible = registry?.get(pkg.extension);
    if (
      !visible ||
      visible.extensionPath !== pkg.root ||
      !pkg.localization.packageJson ||
      typeof pkg.localization.packageJson !== "object" ||
      !("version" in pkg.localization.packageJson) ||
      visible.packageJSON.version !== pkg.localization.packageJson.version ||
      (extensions.has(pkg.extension) && !matchingPackage(visible))
    )
      throw Error(`${pkg.extension} changed during activation`);
  }
  for (const pkg of packages) {
    if (extensions.has(pkg.extension)) continue;
    const [installed] = installPackages([pkg]);
    installed.optional = true;
    installed.context = languageSession.context({
      ...languageSession.request,
      ...pkg,
    });
  }
  publishCommandCatalog();
  return activatePackage(extensions.get(entry.id), extensions.get(commandLog.getStore() ?? ""));
}
function updateRegistry({
  entries,
  retiring,
}: {
  entries: { id: string; root: string; packageJSON: Manifest }[];
  retiring?: boolean;
}) {
  const key = JSON.stringify(entries);
  if (key === registryKey) return;
  const notify = registry !== undefined || retiring;
  registryKey = key;
  registry = new Map(
    entries.map(({ id, root, packageJSON }) => {
      const entry: Metadata = {
        id,
        packageJSON,
        extensionPath: root,
        extensionUri: Uri.file(root),
        extensionKind: 2,
        get isActive() {
          return registry?.get(id) === entry && !!matchingPackage(entry)?.active;
        },
        get exports() {
          return this.isActive ? matchingPackage(entry)?.exports : undefined;
        },
        activate: () => activateOptionalPackage(entry),
      };
      return [id, entry];
    }),
  );
  if (notify) registryChanged.fire(undefined);
  if ([...extensions.values()].some((r) => r.metadata.packageJSON.contributes?.terminal?.profiles))
    publishTerminalProviders();
}

type Manifest = {
  main?: string;
  version?: string;
  activationEvents?: string[];
  extensionDependencies?: string[];
  contributes?: {
    notebookRenderer?: import("./notebook_renderers").Definition[];
    walkthroughs?: {
      id: string;
      title: string;
      description?: string;
      steps?: { title: string; description?: string }[];
    }[];
    commands?: { command: string }[];
    views?: Record<string, { id: string; name: string }[]>;
    terminal?: { profiles?: { id: string; title: string }[] };
    customEditors?: { viewType: string }[];
    languageModelTools?: {
      name: string;
      modelDescription?: string;
      displayName?: string;
      inputSchema?: object;
      tags?: string[];
    }[];
  };
};
interface ExtensionRecord {
  request: import("./generated.js").CommandPackage;
  active: boolean;
  waiting: Set<ExtensionRecord>;
  metadata: Omit<vscode.Extension<unknown>, "packageJSON"> & { packageJSON: Manifest };
  activating?: Promise<unknown>;
  exports?: unknown;
  optional?: boolean;
  context?: ReturnType<typeof extensionStorageContext>;
  customContext?: ReturnType<typeof extensionStorageContext> &
    Awaited<ReturnType<typeof extensionMementos>>;
  deactivate?: () => Promise<void>;
  apiUrl: string;
  rootUrl: string;
}
function installPackages(packages: import("./generated.js").CommandPackage[]) {
  return packages.map((request) => {
    const id = request.extension;
    const manifest = request.localization.packageJson;
    if (!manifest || typeof manifest !== "object" || Array.isArray(manifest))
      throw TypeError(`Invalid extension manifest: ${id}`);
    const record: ExtensionRecord = {
      request,
      active: false,
      waiting: new Set(),
      apiUrl: pathToFileURL(resolve(request.root, ".dotdir-vscode-api.cjs")).href,
      rootUrl: pathToFileURL(request.root + sep).href,
      metadata: {
        id,
        packageJSON: manifest,
        extensionPath: request.root,
        extensionUri: Uri.file(request.root),
        extensionKind: 2,
        get isActive() {
          return record.active;
        },
        get exports() {
          return record.exports;
        },
        activate: () => activatePackage(record, extensions.get(commandLog.getStore() ?? "")),
      },
    };
    extensions.set(id, record);
    const scoped =
      <A extends unknown[], R>(callback: (...args: A) => R) =>
      (...args: A) =>
        commandLog.run(id, () => callback(...args));
    const language = request.localization;
    apiModules.set(record.apiUrl, {
      ...api,
      chat: { createChatParticipant: scoped(createParticipant) },
      lm: Object.assign(Object.create(languageModels), {
        registerLanguageModelChatProvider: scoped(registerModel),
        registerTool: scoped(registerTool),
        registerMcpServerDefinitionProvider: scoped(registerDefinitions),
      }),
      authentication: extensionAuthentication(id),
      notebooks: Object.assign(Object.create(notebooks), {
        createNotebookController: scoped(notebooks.createNotebookController),
        createRendererMessaging: scoped(notebooks.createRendererMessaging),
        registerNotebookCellStatusBarItemProvider: scoped(
          notebooks.registerNotebookCellStatusBarItemProvider,
        ),
      }),
      workspace: Object.assign(Object.create(api.workspace), {
        registerNotebookSerializer: scoped(notebookWorkspace.registerNotebookSerializer),
        registerTaskProvider: scoped(tasks.registerTaskProvider),
      }),
      tasks: Object.assign(Object.create(tasks), {
        registerTaskProvider: scoped(tasks.registerTaskProvider),
      }),
      debug: Object.assign(Object.create(debugApi.debug), {
        registerDebugConfigurationProvider: scoped(
          debugApi.debug.registerDebugConfigurationProvider,
        ),
        registerDebugAdapterDescriptorFactory: scoped(
          debugApi.debug.registerDebugAdapterDescriptorFactory,
        ),
        registerDebugAdapterTrackerFactory: scoped(
          debugApi.debug.registerDebugAdapterTrackerFactory,
        ),
      }),
      tests: { createTestController: scoped(testingApi.tests.createTestController) },
      scm: Object.create(scm, { createSourceControl: { value: scoped(createSourceControl) } }),
      window: Object.assign(
        Object.defineProperties({}, Object.getOwnPropertyDescriptors(api.window)),
        {
          registerFileDecorationProvider: scoped(registerFileDecorationProvider),
          registerCustomEditorProvider: scoped(registerCustomEditorProvider),
          createWebviewPanel: scoped(createWebviewPanel),
          registerWebviewViewProvider: scoped(registerWebviewViewProvider),
          createOutputChannel: scoped(createOutputChannel),
          createStatusBarItem: scoped(createStatusBarItem),
          setStatusBarMessage: scoped(setStatusBarMessage),
          withProgress: scoped(api.window.withProgress),
          withScmProgress: scoped(api.window.withScmProgress),
          showInformationMessage: scoped(api.window.showInformationMessage),
          showWarningMessage: scoped(api.window.showWarningMessage),
          showErrorMessage: scoped(api.window.showErrorMessage),
        },
      ),
      languages: Object.assign(Object.create(api.languages), {
        registerInlineValuesProvider: scoped(valueProviders.registerInlineValuesProvider),
        registerEvaluatableExpressionProvider: scoped(
          valueProviders.registerEvaluatableExpressionProvider,
        ),
        createLanguageStatusItem: scoped(createLanguageStatusItem),
      }),
      commands: {
        ...api.commands,
        registerCommand: scoped(api.commands.registerCommand),
        registerTextEditorCommand: scoped(api.commands.registerTextEditorCommand),
        executeCommand: scoped(api.commands.executeCommand),
      },
      l10n: {
        t: scoped(translate),
        get bundle() {
          return language?.bundle?.messages;
        },
        get uri() {
          return language?.bundle?.path && Uri.file(language.bundle.path);
        },
      },
    });
    for (const command of record.metadata.packageJSON.contributes?.commands ?? []) {
      if (!contributed.has(command.command)) contributed.set(command.command, record);
    }
    for (const event of record.metadata.packageJSON.activationEvents ?? []) {
      if (event.startsWith("onCommand:") && !contributed.has(event.slice(10))) {
        contributed.set(event.slice(10), record);
      }
    }
    return record;
  });
}

// Include activation() calls made in parallel as well as manifest dependencies.
function waitsFor(
  record: ExtensionRecord,
  target: ExtensionRecord,
  visited = new Set<ExtensionRecord>(),
): boolean {
  if (record === target) return true;
  if (visited.has(record)) return false;
  visited.add(record);
  return [...record.waiting].some((next) => waitsFor(next, target, visited));
}

// A later registration can throw before subscriptions.push(a(), b()) runs.
// Track ownership even when the extension never receives the disposable.
function registerOwnedProvider<T>(
  registry: Map<string, { owner: string | undefined; provider: T }>,
  key: string,
  provider: T,
  label: string,
) {
  if (registry.has(key)) throw Error(`${label} already registered for ${key}`);
  const entry = { owner: commandLog.getStore(), provider };
  registry.set(key, entry);
  return new Disposable(() => {
    if (registry.get(key) === entry) registry.delete(key);
  });
}

async function activatePackage(
  record: ExtensionRecord | undefined,
  caller?: ExtensionRecord,
  reason: "command" | "event" | "restore" | "api" = "api",
): Promise<unknown> {
  if (!record) throw Error("Extension is unavailable in this host");
  if (record.active) return record.exports;
  if (caller?.activating && waitsFor(record, caller)) {
    throw new Error(`Circular extension activation: ${caller.metadata.id} → ${record.metadata.id}`);
  }
  if (caller?.activating) caller.waiting.add(record);
  try {
    const started =
      !record.activating && process.env.DOTDIR_HOST_METRICS === "1" ? performance.now() : undefined;
    record.activating ??= Promise.resolve()
      .then(() =>
        commandLog.run(record.metadata.id, async () => {
          // The catalog connects the owning window. Headless hosts have no UI peer.
          if (currentThemeName === undefined)
            await Promise.race([initialWindow, new Promise((resolve) => setTimeout(resolve, 500))]);
          for (const id of record.metadata.packageJSON.extensionDependencies ?? []) {
            const dependency = extensions.get(id.toLowerCase());
            const fallback = !dependency && gitFallback(id.toLowerCase());
            if (fallback) {
              await fallback.activate();
              continue;
            }
            if (!dependency)
              throw new Error(
                `${record.metadata.id} requires an enabled extension in this host: ${id}`,
              );
            await activatePackage(dependency, record);
          }
          try {
            const loaded = await loadExtension(record);
            record.exports = loaded.exports;
            record.deactivate = loaded.deactivate;
            record.active = true;
          } catch (error) {
            for (const [id, entry] of registered) if (entry.owner === record) registered.delete(id);
            for (const provider of decorationProviders.values())
              if (provider.owner === record.metadata.id) provider.registration.dispose();
            dropCommandFiles(record.metadata.id);
            for (const entry of commandProviders.values())
              if (entry.owner === record.metadata.id) entry.dispose();
            for (const registry of [commandContentProviders, webviewSerializers, uriHandlers]) {
              for (const [key, entry] of registry)
                if (entry.owner === record.metadata.id) registry.delete(key);
            }
            publishCommandCatalog();
            throw error;
          }
          return record.exports;
        }),
      )
      .finally(() => {
        record.activating = undefined;
        if (started !== undefined)
          send({
            type: "activation_metric",
            extension: record.metadata.id,
            reason: caller ? "dependency" : reason,
            elapsed: Math.round(performance.now() - started),
            failed: !record.active,
          });
      });
    return await record.activating;
  } finally {
    caller?.waiting.delete(record);
  }
}

let workspaceDirectory: string | undefined;
function commandWorkspace() {
  const path = workspaceDirectory;
  return path ? { uri: Uri.file(path), name: basename(path) || path, index: 0 } : undefined;
}
type Snapshot = import("./generated.js").Snapshot;
type Job = {
  extensionId: string;
  id: number;
  started: number;
  edits: Map<number, (snapshot: Snapshot | null) => void>;
  transactions: Promise<unknown>[];
  editor?: ReturnType<typeof textEditor>;
};
let current: Job | { extensionId: string; editor?: never; id?: never } | undefined;
let nextEdit = 0;

function editorState(snapshot: import("./generated.js").Snapshot) {
  return {
    document: new TextDocument(snapshot),
    selection: new Selection(
      new Position(snapshot.anchor.line, snapshot.anchor.character),
      new Position(snapshot.active.line, snapshot.active.character),
    ),
  };
}

class TextEdit {
  newEol?: vscode.EndOfLine;
  static setEndOfLine(eol: vscode.EndOfLine) {
    const edit = new TextEdit(new Range(0, 0, 0, 0), "");
    edit.newEol = eol;
    return edit;
  }
  declare range: vscode.Range;
  declare newText: string;

  constructor(range: vscode.Range, newText: string) {
    Object.assign(this, { range, newText });
  }
  static replace(range: vscode.Range, text: string) {
    return new TextEdit(range, text);
  }
  static insert(position: vscode.Position, text: string) {
    return TextEdit.replace(new Range(position, position), text);
  }
  static delete(range: vscode.Range) {
    return TextEdit.replace(range, "");
  }
}

// The guest text protocol has range edits. Compose EOL and ordinary changes
// against the same revision, then send a single replacement when EOL is set.
export function changeLineEndings(
  doc: vscode.TextDocument,
  edits: readonly { range: vscode.Range; newText?: string; newEol?: vscode.EndOfLine }[],
) {
  const eol = edits.findLast((e) => e.newEol !== undefined)?.newEol;
  if (eol === undefined) return;
  if (eol !== 1 && eol !== 2) throw new RangeError("Invalid line ending");
  const source = doc.getText();
  const offset = (p: vscode.Position) => {
    const n = doc.offsetAt(p);
    if (!doc.positionAt(n).isEqual(p)) throw new RangeError("Invalid edit position");
    return n;
  };
  const changes = edits
    .map((e) => ({ start: offset(e.range.start), end: offset(e.range.end), text: e.newText }))
    .sort((a, b) => a.start - b.start || a.end - b.end);
  const parts: string[] = [];
  let end = 0;
  for (const change of changes) {
    if (change.start < end || change.end < change.start || typeof change.text !== "string")
      throw new Error("Overlapping or invalid line ending edit");
    parts.push(source.slice(end, change.start), change.text);
    end = change.end;
  }
  parts.push(source.slice(end));
  return new TextEdit(
    new Range(doc.positionAt(0), doc.positionAt(source.length)),
    parts.join("").replace(/\r\n|\r|\n/g, eol === 2 ? "\r\n" : "\n"),
  );
}

// Save listeners run in registration order. Stage their edits on a private copy
// so later listeners see earlier changes while the editor remains free to accept typing.
const willSave = new EventEmitter<vscode.TextDocumentWillSaveEvent>();
const saveListenerFailures = new WeakMap();
function onWillSave(
  listener: (event: vscode.TextDocumentWillSaveEvent) => unknown,
  receiver?: unknown,
  subscriptions?: vscode.Disposable[],
) {
  const publish = () => {
    if (languageSession) languageSession.publishEditorProviders();
    else send({ type: "save_listeners", active: willSave.listeners.size > 0 });
  };
  const entry = willSave.event(listener, receiver);
  publish();
  const disposable = new Disposable(() => {
    entry.dispose();
    publish();
  });
  subscriptions?.push(disposable);
  return disposable;
}

async function collectSaveEdits(source?: TextDocument) {
  if (!source || !willSave.listeners.size) return [];
  let document = source;
  const batches = [];
  const deadline = performance.now() + 1500;
  for (const listener of Array.from(willSave.listeners)) {
    if ((saveListenerFailures.get(listener) ?? 0) >= 3 || !willSave.listeners.has(listener))
      continue;
    const remaining = deadline - performance.now();
    if (remaining <= 0) break;
    let accepting = true;
    const pending: Promise<unknown>[] = [];
    let timer;
    try {
      const version = document.version;
      try {
        const returned = listener({
          document,
          reason: api.TextDocumentSaveReason.Manual,
          waitUntil(value: Thenable<unknown>) {
            if (!accepting)
              throw new Error("waitUntil must be called during onWillSaveTextDocument dispatch");
            const promise = Promise.resolve(value);
            promise.catch(() => {}); // The listener itself may throw before we await its results.
            pending.push(promise);
          },
        });
        Promise.resolve(returned).catch((error) => console.error(error));
      } finally {
        accepting = false;
      }
      const results = await Promise.race([
        Promise.all(pending),
        new Promise<never>((_, reject) => {
          timer = setTimeout(() => reject(new Error("Save listener timed out")), remaining);
        }),
      ]);
      if (document.version !== version) return [];
      const proposed = results.filter(Array.isArray).flat();
      const replacement = changeLineEndings(document, proposed);
      const edits = replacement ? [replacement] : proposed;
      if (!edits.length) continue;
      const offset = (position: vscode.Position) => {
        if (
          !Number.isInteger(position?.line) ||
          !Number.isInteger(position.character) ||
          position.line < 0 ||
          position.line >= document.lineCount ||
          position.character < 0 ||
          position.character > document.lines[position.line].length
        )
          throw new Error("Invalid save edit position");
        return document.offsetAt(position);
      };
      const sorted = edits
        .map(({ range, newText }: { range: vscode.Range; newText: string }) => ({
          start: offset(range.start),
          end: offset(range.end),
          newText,
          range,
        }))
        .sort((a, b) => a.start - b.start || a.end - b.end);
      let end = 0;
      const pieces = [];
      for (const edit of sorted) {
        if (typeof edit.newText !== "string" || edit.start < end || edit.end < edit.start)
          throw new Error("Invalid or overlapping save edits");
        pieces.push(document.text.slice(end, edit.start), edit.newText);
        end = edit.end;
      }
      pieces.push(document.text.slice(end));
      batches.push(
        sorted.map(({ range, newText }: { range: vscode.Range; newText: string }) => ({
          range,
          newText,
        })),
      );
      document = new TextDocument({ ...document, text: pieces.join(""), version: version + 1 });
      document.isDirty = true;
    } catch (error) {
      saveListenerFailures.set(listener, (saveListenerFailures.get(listener) ?? 0) + 1);
      console.error("onWillSaveTextDocument:", error);
    } finally {
      clearTimeout(timer);
    }
  }
  return batches;
}

type EditMetadata = vscode.WorkspaceEditEntryMetadata;
type Change =
  | { range: vscode.Range; newText: string; newEol?: vscode.EndOfLine; snippet?: never }
  | { range: vscode.Range; snippet: vscode.SnippetString; newText?: never };
type EditEntry = Change | [Change, EditMetadata?];
type EditGroup = Map<string, [vscode.Uri, EditEntry[]]>;
type CreateOptions = NonNullable<Parameters<vscode.WorkspaceEdit["createFile"]>[1]>;
type RenameOptions = NonNullable<Parameters<vscode.WorkspaceEdit["renameFile"]>[2]>;
type DeleteOptions = NonNullable<Parameters<vscode.WorkspaceEdit["deleteFile"]>[1]>;
type FileOperation = { uri: vscode.Uri; metadata?: EditMetadata; text?: never } & (
  | { kind: "create"; newUri?: never; options?: CreateOptions }
  | { kind: "delete"; newUri?: never; options?: DeleteOptions }
  | { kind: "rename"; newUri: vscode.Uri; options?: RenameOptions }
);
class WorkspaceEdit {
  documents: EditGroup = new Map();
  operations: ({ text: EditGroup } | FileOperation)[] = [];
  get size() {
    return this.documents.size;
  }
  has(uri: vscode.Uri) {
    return this.documents.has(uri.toString());
  }
  get(uri: vscode.Uri) {
    return (this.documents.get(uri.toString())?.[1] ?? []).map((entry) =>
      Array.isArray(entry) ? entry[0] : entry,
    );
  }
  set(uri: vscode.Uri, edits: readonly EditEntry[] | undefined) {
    const key = uri.toString();
    if (edits == null) {
      this.documents.delete(key);
      for (const operation of this.operations) operation.text?.delete(key);
    } else if (edits.length) {
      if (!this.has(uri)) this.documents.set(key, [uri, []]);
      let group = this.operations.at(-1)?.text;
      if (!group) this.operations.push({ text: (group = new Map()) });
      if (!group.has(key)) group.set(key, [uri, []]);
      for (const entry of edits)
        if (entry) {
          this.documents.get(key)![1].push(entry);
          group.get(key)![1].push(entry);
        }
    }
  }
  entries() {
    return [...this.documents.values()].map(([uri]): [vscode.Uri, Change[]] => [
      uri,
      this.get(uri),
    ]);
  }
  replace(uri: vscode.Uri, range: vscode.Range, text: string, metadata?: EditMetadata) {
    const edit = TextEdit.replace(range, text);
    this.set(uri, [metadata ? [edit, metadata] : edit]);
  }
  insert(uri: vscode.Uri, position: vscode.Position, text: string, metadata?: EditMetadata) {
    this.replace(uri, new Range(position, position), text, metadata);
  }
  delete(uri: vscode.Uri, range: vscode.Range, metadata?: EditMetadata) {
    this.replace(uri, range, "", metadata);
  }
  createFile(uri: vscode.Uri, options?: CreateOptions, metadata?: EditMetadata) {
    this.operations.push({ kind: "create", uri, options, metadata });
  }
  renameFile(
    uri: vscode.Uri,
    newUri: vscode.Uri,
    options?: RenameOptions,
    metadata?: EditMetadata,
  ) {
    this.operations.push({ kind: "rename", uri, newUri, options, metadata });
  }
  deleteFile(uri: vscode.Uri, options?: DeleteOptions, metadata?: EditMetadata) {
    this.operations.push({ kind: "delete", uri, options, metadata });
  }
}

type Documents = ReadonlyMap<string, vscode.TextDocument>;
function workspaceBaseline(documents: Documents) {
  return {
    started: Date.now(),
    versions: new Map([...documents].map(([uri, doc]) => [uri, doc.version])),
  };
}

async function applyBackgroundText(
  edit: WorkspaceEdit,
  baseline?: ReturnType<typeof workspaceBaseline>,
) {
  if (!edit.operations?.every((op) => op.text)) return false;
  const documents = knownTextDocuments(languageSession?.documents.values() ?? []);
  const docs = new Map(documents.map((d) => [d.uri.toString(), d]));
  const files = await workspaceFiles(edit, docs, baseline ?? workspaceBaseline(docs));
  return (
    !files.length || windowRequest<boolean>({ kind: "document", action: "workspaceText", files })
  );
}

async function workspaceFiles(
  edit: WorkspaceEdit,
  documents: Documents,
  baseline: ReturnType<typeof workspaceBaseline>,
) {
  const files = [];
  // Resolve a later text edit against the result of the preceding operations,
  // including descendants of renamed directories, before anything is written.
  const history: { uri: string; newUri?: string; bytes?: Buffer }[] = [];
  function projected(
    key: string,
  ): { uri: Uri; bytes?: never } | { bytes: Buffer; uri?: never } | undefined {
    for (let i = history.length - 1; i >= 0; i--) {
      const step = history[i];
      if (step.newUri && (key === step.newUri || key.startsWith(`${step.newUri}/`))) {
        key = step.uri + key.slice(step.newUri.length);
      } else if (key === step.uri || key.startsWith(`${step.uri}/`)) {
        return key === step.uri && step.bytes !== undefined ? { bytes: step.bytes } : undefined;
      }
    }
    return { uri: Uri.parse(key, true) };
  }
  async function exists(key: string) {
    const file = projected(key);
    if (!file?.uri) return !!file;
    try {
      await lstat(file.uri.fsPath);
      return true;
    } catch (error) {
      if (error instanceof Error && "code" in error && error.code === "ENOENT") return false;
      throw error;
    }
  }
  for (const op of edit.operations) {
    if (!op.text) {
      if (op.metadata?.needsConfirmation)
        throw new Error("This file operation requires confirmation");
      if (op.uri.scheme !== "file" || (op.newUri && op.newUri.scheme !== "file"))
        throw new Error("File operations require local files");
      const { contents, ...options }: CreateOptions & RenameOptions & DeleteOptions =
        op.options ?? {};
      const bytes = contents && "data" in contents ? await contents.data() : contents;
      files.push({
        kind: op.kind,
        uri: op.uri.toString(),
        newUri: op.newUri?.toString(),
        options,
        contents: bytes && Buffer.from(bytes).toString("base64"),
      });
      const uri = op.uri.toString(),
        newUri = op.newUri?.toString();
      if (options.ignoreIfExists && !options.overwrite && (await exists(newUri ?? uri))) continue;
      if (newUri !== uri)
        history.push({
          uri,
          newUri,
          bytes: op.kind === "create" ? Buffer.from(bytes ?? []) : undefined,
        });
      continue;
    }
    for (const [uri, entries] of op.text.values()) {
      if (uri.scheme !== "file") throw new Error("Workspace edits require local files");
      const key = uri.toString();
      const edits = entries.map(
        (
          entry,
        ): {
          range: vscode.Range;
          newText?: string;
          newEol?: vscode.EndOfLine;
          snippet?: string;
        } => {
          const [item, metadata] = Array.isArray(entry) ? entry : [entry];
          if (
            metadata?.needsConfirmation ||
            !item?.range ||
            (typeof item.newText !== "string" && typeof item.snippet?.value !== "string")
          ) {
            throw new Error(`Unsupported workspace edit in ${uri.fsPath}`);
          }
          return {
            range: item.range,
            newText: item.newText,
            snippet: item.snippet?.value,
            ...("newEol" in item ? { newEol: item.newEol } : {}),
          };
        },
      );
      if (!edits.length) continue;
      const file = projected(key);
      if (!file) throw new Error(`Workspace edit target no longer exists: ${key}`);
      const original = file.uri?.toString();
      const open = original === undefined ? undefined : documents.get(original);
      if (open?.version !== (original === undefined ? undefined : baseline.versions.get(original)))
        throw new Error(`Document changed: ${original}`);
      const source = file.bytes ?? open?.getText() ?? (await readFile(file.uri!.fsPath));
      if (file.uri && !open) {
        const info = await stat(file.uri.fsPath);
        if (Math.max(info.mtimeMs, info.ctimeMs) > baseline.started)
          throw new Error(`File changed: ${file.uri.fsPath}`);
      }
      if (edits.some((e) => e.snippet !== undefined)) {
        const doc = new TextDocument({ uri, text: source.toString(), version: 1 });
        for (const [i, e] of edits.entries())
          if (e.snippet !== undefined) {
            e.newText = await windowRequest<string>({
              kind: "document",
              action: "expandSnippet",
              source: e.snippet,
              vars: snippetVariables(doc, e.range, i),
            });
            delete e.snippet;
          }
      }
      if (edits.some((e) => e.newEol !== undefined)) {
        const text =
          typeof source === "string"
            ? source
            : new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(source);
        const replacement = changeLineEndings(new TextDocument({ uri, text, version: 1 }), edits);
        if (replacement) edits.splice(0, edits.length, replacement);
      }
      files.push({ uri: key, digest: [...createHash("sha256").update(source).digest()], edits });
      if (edit.operations.length > 1) {
        const doc = new TextDocument({ uri, text: source.toString(), version: 1 });
        let result = doc.text;
        const offsets: { start: number; end: number; text: string }[] = edits.map((e) => ({
          start: doc.offsetAt(e.range.start),
          end: doc.offsetAt(e.range.end),
          text: e.newText!,
        }));
        for (const e of offsets.sort((a, b) => a.start - b.start || a.end - b.end).reverse())
          result = result.slice(0, e.start) + e.text + result.slice(e.end);
        history.push({ uri: key, bytes: Buffer.from(result) });
      }
    }
  }
  return files;
}

function collectEditorEdits(
  document: vscode.TextDocument,
  callback: (builder: vscode.TextEditorEdit) => void,
) {
  let newEol: vscode.EndOfLine | undefined;
  const edits: { start: vscode.Position; end: vscode.Position; text: string }[] = [];
  const add = (range: vscode.Range, text: string) => {
    if (typeof text !== "string") throw new TypeError("Expected replacement text");
    const eol = document.eol === 2 ? "\r\n" : "\n";
    edits.push({ start: range.start, end: range.end, text: text.replace(/\r?\n/g, eol) });
  };
  callback({
    setEndOfLine(value) {
      newEol = value;
    },
    replace(range: vscode.Position | vscode.Range, text: string) {
      add("line" in range ? new Range(range, range) : range, text);
    },
    insert(position: vscode.Position, text: string) {
      add(new Range(position, position), text);
    },
    delete(range: vscode.Range) {
      add(range, "");
    },
  });
  if (newEol !== undefined) {
    const all = edits.map((e) => new TextEdit(new Range(e.start, e.end), e.text));
    all.push(TextEdit.setEndOfLine(newEol));
    const replacement = changeLineEndings(document, all)!;
    return [
      { start: replacement.range.start, end: replacement.range.end, text: replacement.newText },
    ];
  }
  return edits;
}

function textEditor(job: Job, snapshot: Snapshot) {
  const editor = {
    ...editorState(snapshot),
    setDecorations,
    insertSnippet,
    revealRange,
    get options() {
      return editorOptions(this);
    },
    set options(values) {
      setEditorOptions(this, values);
    },
    get selections(): Selection[] {
      return [this.selection];
    },
    async edit(callback: Parameters<typeof collectEditorEdits>[1]) {
      if (current !== job) return false;
      const edits = collectEditorEdits(this.document, callback);
      if (!edits.length) return true;
      const serial = ++nextEdit;
      const ack = new Promise<import("./generated.js").Snapshot | null>((done) =>
        job.edits.set(serial, done),
      );
      const applied = ack.then((updated) => {
        if (!updated) return false;
        const next = editorState(updated);
        this.document = next.document;
        syncSelection(this, next.selection);
        return true;
      });
      job.transactions.push(applied);
      send({ type: "edit", id: job.id, serial, version: this.document.version, edits });
      return applied;
    },
  };
  return writableSelections(editor);
}

// These optional workbench surfaces have no consumer here. Allow extensions
// to register and dispose them without retaining unused provider objects.
const uriHandlers = new Map();
async function deliverCallback(extension: string, raw: string, cold = false) {
  try {
    const uri = Uri.parse(raw, true);
    if (uri.scheme !== "dotdir" || uri.authority.toLowerCase() !== extension) return false;
    if (cold && !uriHandlers.has(extension)) {
      const record = extensions.get(extension);
      if (!record) return false;
      await activatePackage(record);
    }
    const entry = uriHandlers.get(extension);
    if (!entry) return false;
    await commandLog.run(entry.owner, () => entry.provider.handleUri(uri));
    return true;
  } catch {
    console.warn("Extension URI delivery failed");
    return false;
  }
}
function isRecordArgument(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}
function showOptions(
  value: unknown,
): vscode.TextDocumentShowOptions | vscode.ViewColumn | undefined {
  if (value == null) return;
  if (typeof value === "number") return value;
  if (isRecordArgument(value)) return value;
  throw TypeError("Expected editor options or a view column");
}
function commandPosition(value: unknown): Position {
  if (value instanceof Position) return value;
  if (
    isRecordArgument(value) &&
    typeof value.line === "number" &&
    typeof value.character === "number"
  )
    return new Position(value.line, value.character);
  throw TypeError("Expected a document position");
}
function commandUri(value: unknown): Uri {
  if (value instanceof Uri) return value;
  if (isRecordArgument(value) && typeof value.scheme === "string")
    return Uri.parse(value.toString(), true);
  throw TypeError("Expected a URI");
}
async function commandHoverResults(uri: vscode.Uri, position: vscode.Position) {
  const document = await managedOpenTextDocument(uri);
  const source = new CancellationTokenSource();
  try {
    const results = [];
    for (const { kind, selector, provider, owner } of commandProviders.values()) {
      if (kind !== "Hover") continue;
      if (!documentScore(selector, document)) continue;
      const hover = await commandLog.run(owner, () =>
        provider.provideHover(document, position, source.token),
      );
      if (hover) results.push(hover);
    }
    return results;
  } finally {
    source.dispose();
  }
}
// Providers and opaque identity values stay in the requesting extension host.
const EditSessionIdentityMatch = Object.freeze({
  None: 0,
  Partial: 50,
  Complete: 100,
  0: "None",
  50: "Partial",
  100: "Complete",
});
type IdentityProvider = {
  provideEditSessionIdentity(
    folder: vscode.WorkspaceFolder,
    token: vscode.CancellationToken,
  ): vscode.ProviderResult<string>;
  provideEditSessionIdentityMatch(
    previous: string,
    current: string,
    token: vscode.CancellationToken,
  ): vscode.ProviderResult<number>;
};
type IdentityEvent = {
  workspaceFolder: vscode.WorkspaceFolder;
  token: vscode.CancellationToken;
  waitUntil(value: Thenable<unknown>): void;
};
const identityProviders = new Map<string, { provider: IdentityProvider }>();
const identityListeners = new Set<(event: IdentityEvent) => void>();

function registerIdentity(scheme: string, provider: IdentityProvider) {
  const key = scheme.toLowerCase();
  if (identityProviders.has(key))
    throw new Error(`Identity provider already registered for ${key}`);
  const registration = { provider };
  identityProviders.set(key, registration);
  return new Disposable(() => {
    if (identityProviders.get(key) === registration) identityProviders.delete(key);
  });
}

function beforeIdentity(
  listener: (event: IdentityEvent) => void,
  receiver?: unknown,
  subscriptions?: vscode.Disposable[],
) {
  const invoke = (event: IdentityEvent) => listener.call(receiver, event);
  identityListeners.add(invoke);
  const disposable = new Disposable(() => identityListeners.delete(invoke));
  subscriptions?.push(disposable);
  return disposable;
}

async function requestIdentity(
  resource?: vscode.Uri | vscode.WorkspaceFolder,
  previous?: string,
  token = new CancellationTokenSource().token,
) {
  const folder = resource
    ? api.workspace.getWorkspaceFolder("uri" in resource ? resource.uri : resource)
    : api.workspace.workspaceFolders?.[0];
  if (!folder) return;
  const key = folder.uri.scheme.toLowerCase();
  const registration = identityProviders.get(key);
  if (!registration) return;
  const current = () => {
    if (token.isCancellationRequested || identityProviders.get(key) !== registration)
      throw new api.CancellationError();
  };
  current();
  let subscription: { dispose(): void } | undefined;
  const cancelled = new Promise<never>((_, reject) => {
    subscription = token.onCancellationRequested(() => reject(new api.CancellationError()));
  });
  const run = async () => {
    for (const listener of Array.from(identityListeners)) {
      current();
      const pending: Promise<unknown>[] = [];
      let open = true;
      try {
        listener({
          workspaceFolder: folder,
          token,
          waitUntil(value: Thenable<unknown>) {
            if (!open) throw new Error("Call waitUntil during event delivery");
            pending.push(Promise.resolve(value));
          },
        });
      } finally {
        open = false;
        await Promise.all(pending);
      }
    }
    current();
    const provider = registration.provider;
    const identity = await provider.provideEditSessionIdentity(folder, token);
    current();
    if (identity == null || previous === undefined) return identity ?? undefined;
    if (previous === identity) return EditSessionIdentityMatch.Complete;
    const match = await provider.provideEditSessionIdentityMatch(previous, identity, token);
    current();
    return match ?? EditSessionIdentityMatch.None;
  };
  try {
    return await Promise.race([cancelled, run()]);
  } finally {
    subscription?.dispose();
  }
}

// Telemetry policy is immutable. Honor VS Code subscription ownership
// without retaining callbacks that can never be invoked.
const inactiveEvent = <T>(
  _: (value: T) => unknown,
  _receiver?: unknown,
  subscriptions?: vscode.Disposable[],
) => {
  const disposable = new Disposable(() => {});
  subscriptions?.push(disposable);
  return disposable;
};
const identity = JSON.parse(process.env.DOTDIR_HOST_IDENTITY || "{}");
delete process.env.DOTDIR_HOST_IDENTITY;
const shellChanged = new EventEmitter(),
  logChanged = new EventEmitter();
const defaultShell =
  process.env.SHELL ?? (process.platform === "win32" ? "powershell.exe" : "/bin/sh");
let hostShell = defaultShell,
  hostLevel = logLevels.Info;
function updateEnvironment(values: Record<string, unknown> = {}) {
  const shell =
    (typeof values["dotdir.shell"] === "string" && values["dotdir.shell"]) || defaultShell;
  const level = ["off", "trace", "debug", "info", "warning", "error"].indexOf(
    String(values["dotdir.extensionLogLevel"]),
  );
  const next = level < 0 ? logLevels.Info : level;
  const shellDiff = shell !== hostShell,
    levelDiff = next !== hostLevel;
  hostShell = shell;
  hostLevel = next;
  if (shellDiff) shellChanged.fire(undefined);
  if (levelDiff) logChanged.fire(next);
}
const marketplaceCommands = new Map([
  ["workbench.extensions.installExtension", "install"],
  ["workbench.extensions.search", "search"],
  ["extension.open", "open"],
]);
const {
  webviewPanels,
  webviewSerializers,
  restorePanel,
  createWebviewPanel,
  registerWebviewPanelSerializer,
  registerWebviewViewProvider,
} = createWebviewService({
  childProcess,
  createInterface,
  EventEmitter,
  commandLog,
  extensions,
  ownerId: () => commandLog.getStore() ?? current?.extensionId,
  getApi: () => api,
  Uri,
  windowEvent: (event) => windowEvent(event),
  Disposable,
  CancellationTokenSource,
  registerOwnedProvider,
  quickIcon,
});

function withScmProgress<T>(task: (progress: vscode.Progress<number>) => Thenable<T>): Thenable<T> {
  return api.window.withProgress({ location: progressLocations.SourceControl }, (progress) =>
    task({ report: (increment) => progress.report({ increment }) }),
  );
}

class TelemetryTrustedValue<T> {
  readonly value: T;
  constructor(value: T) {
    this.value = value;
  }
}

const api = {
  ...testingApi,
  ...notebookDataApi,
  notebooks,
  TelemetryTrustedValue,
  ConfigurationTarget: { Global: 1, Workspace: 2, WorkspaceFolder: 3 },
  ...debugApi,
  ...valueApi,
  lm: languageModels,
  version: compatibilityVersion.trim(),
  DecorationRangeBehavior: enumValues(["OpenOpen", "ClosedClosed", "OpenClosed", "ClosedOpen"]),
  CancellationError: class CancellationError extends Error {
    declare name: string;
    constructor() {
      super("Canceled");
      this.name = "Canceled";
    }
  },
  comments: { createCommentController },
  CommentMode: enumValues(["Editing", "Preview"]),
  CommentThreadCollapsibleState: enumValues(["Collapsed", "Expanded"]),
  CommentThreadState: enumValues(["Unresolved", "Resolved"]),
  OverviewRulerLane: { Left: 1, Center: 2, Right: 4, Full: 7 },
  TimelineItem,
  TimelineTriggerKind,
  tasks,
  Task,
  CustomExecution,
  ProcessExecution,
  ShellExecution,
  TaskGroup,
  TaskScope: { Global: 1, Workspace: 2 },
  TaskRevealKind: { Always: 1, Silent: 2, Never: 3 },
  TaskPanelKind: { Shared: 1, Dedicated: 2, New: 3 },
  ShellQuoting: { Escape: 1, Strong: 2, Weak: 3 },
  ...transferTypes,
  TextEditorChangeKind: { Addition: 1, Deletion: 2, Modification: 3 },
  DocumentLink: class {
    declare range: vscode.Range;
    declare target?: vscode.Uri;
    constructor(range: vscode.Range, target?: vscode.Uri) {
      Object.assign(this, { range, target });
    }
  },
  LinkedEditingRanges: class LinkedEditingRanges {
    declare ranges: vscode.Range[];
    declare wordPattern: RegExp | undefined;

    constructor(ranges: vscode.Range[], wordPattern?: RegExp) {
      Object.assign(this, { ranges, wordPattern });
    }
  },
  DocumentHighlightKind: enumValues(["Text", "Read", "Write"]),
  DocumentHighlight: class {
    declare range: vscode.Range;
    declare kind: vscode.DocumentHighlightKind;
    constructor(range: vscode.Range, kind = 0) {
      Object.assign(this, { range, kind });
    }
  },
  FoldingRangeKind: enumValues(["Comment", "Imports", "Region"], 1),
  FoldingRange: class {
    declare start: number;
    declare end: number;
    declare kind?: vscode.FoldingRangeKind;
    constructor(start: number, end: number, kind?: vscode.FoldingRangeKind) {
      Object.assign(this, { start, end, kind });
    }
  },
  SelectionRange: class {
    declare range: vscode.Range;
    declare parent?: vscode.SelectionRange;
    constructor(range: vscode.Range, parent?: vscode.SelectionRange) {
      Object.assign(this, { range, parent });
    }
  },
  SemanticTokensLegend,
  SemanticTokens,
  SemanticTokensBuilder,
  CallHierarchyItem: class extends HierarchyItem {},
  CallHierarchyIncomingCall: class {
    declare from: vscode.CallHierarchyItem;
    declare fromRanges: vscode.Range[];
    constructor(from: vscode.CallHierarchyItem, fromRanges: vscode.Range[]) {
      Object.assign(this, { from, fromRanges });
    }
  },
  CallHierarchyOutgoingCall: class {
    declare to: vscode.CallHierarchyItem;
    declare fromRanges: vscode.Range[];
    constructor(to: vscode.CallHierarchyItem, fromRanges: vscode.Range[]) {
      Object.assign(this, { to, fromRanges });
    }
  },
  TypeHierarchyItem: class extends HierarchyItem {},
  ...runtimeEnums,
  ...providerTypes,
  TabInputTerminal,
  TabInputText,
  TabInputTextDiff,
  TabInputCustom,
  TabInputNotebook,
  TabInputWebview,
  TextEditorSelectionChangeKind: { Keyboard: 1, Mouse: 2, Command: 3 },
  StatusBarAlignment: { Left: 1, Right: 2 },
  LanguageStatusSeverity: { Information: 0, Warning: 1, Error: 2 },
  languages: {
    ...valueProviders,
    getLanguages,
    setTextDocumentLanguage,
    setLanguageConfiguration: commandProvider("Configuration"),
    match: documentScore,
    ...transferLanguages,
    registerCodeActionsProvider: commandProvider("CodeActions"),
    registerCodeLensProvider: commandProvider("CodeLens"),
    registerDocumentLinkProvider: commandProvider("DocumentLink"),
    registerCompletionItemProvider: commandProvider("CompletionItem"),
    registerWorkspaceSymbolProvider: (provider: vscode.WorkspaceSymbolProvider) =>
      commandProvider("WorkspaceSymbol")("*", provider),
    registerDocumentFormattingEditProvider: commandProvider("DocumentFormattingEdit"),
    registerDocumentRangeFormattingEditProvider: commandProvider("DocumentRangeFormattingEdit"),
    registerOnTypeFormattingEditProvider: commandProvider("OnTypeFormattingEdit"),
    registerDocumentSemanticTokensProvider: commandProvider("DocumentSemanticTokens"),
    registerDocumentRangeSemanticTokensProvider: commandProvider("DocumentRangeSemanticTokens"),
    registerDocumentHighlightProvider: commandProvider("DocumentHighlight"),
    registerColorProvider: commandProvider("Color"),
    registerFoldingRangeProvider: commandProvider("FoldingRange"),
    registerInlayHintsProvider: commandProvider("InlayHints"),
    registerInlineCompletionItemProvider: commandProvider("InlineCompletionItem"),
    registerSelectionRangeProvider: commandProvider("SelectionRange"),
    registerLinkedEditingRangeProvider: commandProvider("LinkedEditingRange"),
    registerDefinitionProvider: commandProvider("Definition"),
    registerDeclarationProvider: commandProvider("Declaration"),
    registerImplementationProvider: commandProvider("Implementation"),
    registerTypeDefinitionProvider: commandProvider("TypeDefinition"),
    registerReferenceProvider: commandProvider("Reference"),
    registerRenameProvider: commandProvider("Rename"),
    registerDocumentSymbolProvider: commandProvider("DocumentSymbol"),
    registerSignatureHelpProvider: commandProvider("SignatureHelp"),
    registerCallHierarchyProvider: commandProvider("CallHierarchy"),
    registerTypeHierarchyProvider: commandProvider("TypeHierarchy"),
    registerHoverProvider: commandProvider("Hover"),
    createLanguageStatusItem,
    createDiagnosticCollection,
    getDiagnostics,
    onDidChangeDiagnostics: diagnosticChanges.event,
  },
  LogLevel: logLevels,
  ProgressLocation: progressLocations,
  TreeItem,
  TreeItemCollapsibleState: { None: 0, Collapsed: 1, Expanded: 2 },
  TreeItemCheckboxState: { Unchecked: 0, Checked: 1 },
  EditSessionIdentityMatch,
  ColorThemeKind,
  FileDecoration,
  ThemeIcon,
  ThemeColor: class ThemeColor {
    declare id: string;
    constructor(id: string) {
      this.id = id;
    }
  },
  CancellationTokenSource,
  QuickInputButtons: { Back: backButton },
  InputBoxValidationSeverity: { Info: 1, Warning: 2, Error: 3 },
  QuickInputButtonLocation: { Title: 1, Inline: 2, Input: 3 },
  QuickPickItemKind: { Separator: -1, Default: 0 },
  Uri,
  RelativePattern,
  Disposable,
  EventEmitter,
  FileSystemError,
  FileType: fileTypes,
  FileChangeType: { Changed: 1, Created: 2, Deleted: 3 },
  FilePermission: { Readonly: 1 },
  TextDocumentSaveReason: { Manual: 1, AfterDelay: 2, FocusOut: 3 },
  ExtensionKind: { UI: 1, Workspace: 2 },
  extensions: {
    get all() {
      return [...new Set([...(registry ?? extensions).keys(), "vscode.git", "vscode.git-base"])]
        .map(extensionMetadata)
        .filter(Boolean);
    },
    getExtension(id: string) {
      return extensionMetadata(id);
    },
    onDidChange: registryChanged.event,
  },
  Position,
  Range,
  Selection,
  TextEdit,
  WorkspaceEdit,
  EndOfLine: Object.freeze({ LF: 1, CRLF: 2 }),
  env: {
    appRoot: resolve(process.env.DOTDIR_WEBVIEW_EXE ?? process.execPath, ".."),
    isAppPortable: false,
    remoteName: undefined,
    sessionId: identity.sessionId ?? panelUUID(),
    machineId: identity.machineId ?? panelUUID(),
    isNewAppInstall: identity.isNewAppInstall === true,
    get shell() {
      return hostShell;
    },
    onDidChangeShell: shellChanged.event,
    get logLevel() {
      return hostLevel;
    },
    onDidChangeLogLevel: logChanged.event,
    appName: "DotDir",
    appHost: "desktop",
    uriScheme: "dotdir",
    uiKind: runtimeEnums.UIKind.Desktop,
    isTelemetryEnabled: environment.isTelemetryEnabled,
    onDidChangeTelemetryEnabled: inactiveEvent,
    createTelemetryLogger: () => ({
      isUsageEnabled: false,
      isErrorsEnabled: false,
      onDidChangeEnableStates: inactiveEvent,
      logUsage() {},
      logError() {},
      dispose() {},
    }),
    get language() {
      return localization()?.locale ?? "en";
    },
    clipboard: {
      readText: () => windowRequest<string>({ kind: "document", action: "readClipboard" }),
      async writeText(value: string) {
        if (typeof value !== "string") throw new TypeError("Expected clipboard text");
        await windowRequest({ kind: "document", action: "writeClipboard", value });
      },
    },
    async openExternal(uri: vscode.Uri) {
      if (!["http", "https", "mailto"].includes(uri.scheme)) return false;
      return windowRequest<boolean>({
        kind: "document",
        action: "openExternal",
        value: uri.toString(),
      });
    },
    async asExternalUri(uri: vscode.Uri) {
      if (uri.scheme === "dotdir") {
        const url = new URL(uri.toString());
        if (!url.host || url.username || url.password || url.port)
          throw Error("Invalid callback authority");
        if (!url.searchParams.has("_dotdirRoute")) {
          const route = await windowRequest({
            kind: "document",
            action: "callbackRoute",
            extension: url.host.toLowerCase(),
          });
          url.search += `${url.search ? "&" : ""}_dotdirRoute=${route}`;
        }
        return Uri.parse(url.href, true);
      }
      // Both hosts run locally. There is no tunnel or remote authority mapping.
      if (["http", "https", "mailto", "file"].includes(uri.scheme)) return uri;
      throw new Error(`Cannot forward URI scheme ${uri.scheme}`);
    },
  },
  l10n: {
    t: translate,
    get bundle() {
      return localization()?.bundle?.messages;
    },
    get uri() {
      const path = localization()?.bundle?.path;
      return path && Uri.file(path);
    },
  },
  ViewColumn: {
    Active: -1,
    Beside: -2,
    One: 1,
    Two: 2,
    Three: 3,
    Four: 4,
    Five: 5,
    Six: 6,
    Seven: 7,
    Eight: 8,
    Nine: 9,
  },
  EnvironmentVariableMutatorType: { Replace: 1, Append: 2, Prepend: 3 },
  TerminalLocation: enumValues(["Panel", "Editor"], 1),
  TerminalShellExecutionCommandLineConfidence: enumValues(["Low", "Medium", "High"]),
  TerminalProfile,
  TerminalLink,
  TerminalExitReason: enumValues(["Unknown", "Shutdown", "Process", "User", "Extension"]),
  window: {
    ...notebookWindow,
    get activeNotebookEditor() {
      return activeNotebookEditor();
    },
    get visibleNotebookEditors() {
      return visibleNotebookEditors();
    },
    createTerminal,
    registerTerminalLinkProvider,
    registerTerminalProfileProvider,
    get state() {
      return currentWindowState;
    },
    onDidChangeWindowState: windowChanges.event,
    get activeColorTheme() {
      return currentTheme;
    },
    onDidChangeActiveColorTheme: themeChanges.event,
    onDidEndTerminalShellExecution: shellEnded.event,
    onDidStartTerminalShellExecution: shellStarted.event,
    onDidChangeTerminalShellIntegration: terminalIntegrationChanged.event,
    onDidChangeTerminalState: stateChanged.event,
    get terminals() {
      return terminalList.slice();
    },
    get activeTerminal() {
      return activeTerminal;
    },
    onDidOpenTerminal: terminalOpened.event,
    onDidCloseTerminal: terminalClosed.event,
    onDidChangeActiveTerminal: terminalActivated.event,
    withProgress,
    withScmProgress,
    showInformationMessage: (
      ...args: [string, ...(string | vscode.MessageItem | vscode.MessageOptions)[]]
    ) => showMessage("info", ...args),
    showWarningMessage: (
      ...args: [string, ...(string | vscode.MessageItem | vscode.MessageOptions)[]]
    ) => showMessage("warning", ...args),
    showErrorMessage: (
      ...args: [string, ...(string | vscode.MessageItem | vscode.MessageOptions)[]]
    ) => showMessage("error", ...args),
    createInputBox: () => new ExtensionQuickInput("input"),
    createQuickPick: () => new ExtensionQuickInput("pick"),
    createTreeView,
    registerTreeDataProvider: <T>(id: string, treeDataProvider: vscode.TreeDataProvider<T>) =>
      createTreeView(id, { treeDataProvider }),
    showInputBox,
    showQuickPick,
    async showWorkspaceFolderPick(
      options?: vscode.WorkspaceFolderPickOptions,
      token?: vscode.CancellationToken,
    ) {
      const folders = api.workspace.workspaceFolders ?? [];
      if (!folders.length || token?.isCancellationRequested) return undefined;
      const single: import("vscode").QuickPickOptions & { canPickMany: false } = {
        ...options,
        canPickMany: false,
      };
      const picked = await showQuickPick(
        folders.map((folder) => ({
          label: folder.name,
          description: folder.uri.fsPath,
          folder,
        })),
        single,
        token,
      );
      return (picked as { folder: vscode.WorkspaceFolder } | undefined)?.folder;
    },
    showOpenDialog: (options?: vscode.OpenDialogOptions) => pickPaths(false, options),
    showSaveDialog: (options?: vscode.SaveDialogOptions) => pickPaths(true, options),
    showTextDocument: managedShowTextDocument,
    createTextEditorDecorationType,
    createStatusBarItem,
    setStatusBarMessage,
    createOutputChannel,
    createWebviewPanel,
    registerWebviewPanelSerializer,
    registerWebviewViewProvider,
    registerFileDecorationProvider,
    registerUriHandler: (handler: vscode.UriHandler) =>
      registerOwnedProvider(uriHandlers, commandLog.getStore()!, handler, "URI handler"),
    tabGroups: liveGroups,
    onDidChangeTextEditorDiffInformation: editorEvents.diff.event,
    onDidChangeActiveTextEditor: editorEvents.active.event,
    onDidChangeVisibleTextEditors: editorEvents.visible.event,
    onDidChangeTextEditorOptions: editorEvents.options.event,
    onDidChangeTextEditorSelection: editorEvents.selection.event,
    onDidChangeTextEditorVisibleRanges: editorEvents.ranges.event,
    onDidChangeTextEditorViewColumn: editorEvents.column.event,
    get visibleTextEditors() {
      return liveEditors?.visible ?? (current?.editor ? [current.editor] : []);
    },
    get activeTextEditor() {
      const requested = current?.editor;
      if (
        requested &&
        requested.document.uri.toString() !== liveEditors?.active?.document.uri.toString()
      )
        return requested;
      return liveEditors?.active ?? requested;
    },
  },
  workspace: {
    ...notebookWorkspace,
    get notebookDocuments() {
      return notebookDocuments();
    },
    registerTaskProvider: tasks.registerTaskProvider,
    get textDocuments() {
      return knownTextDocuments(current?.editor ? [current.editor.document] : []);
    },
    registerEditSessionIdentityProvider: registerIdentity,
    onWillCreateEditSessionIdentity: beforeIdentity,
    registerTimelineProvider: (
      id: string,
      label: string,
      schemes: string | readonly string[],
      p: vscode.TimelineProvider,
    ) => registerTimeline(id, label, schemes, p),
    registerWorkspaceTimelineProvider: (
      id: string,
      label: string,
      p: vscode.WorkspaceTimelineProvider,
    ) => registerTimeline(id, label, [], p),
    encode: (content: string, options?: Parameters<typeof transcode>[2]) =>
      transcode(true, content, options),
    decode: (content: Uint8Array, options?: Parameters<typeof transcode>[2]) =>
      transcode(false, content, options),
    registerTextDocumentContentProvider,
    openTextDocument: managedOpenTextDocument,
    save: (uri: vscode.Uri) => managedSave(uri),
    saveAs: (uri: vscode.Uri) => managedSave(uri, true),
    saveAll: managedSaveAll,
    onDidOpenTextDocument: documentOpened.event,
    onDidCloseTextDocument: documentClosed.event,
    onDidChangeTextDocument: customChanges.event,
    onDidSaveTextDocument: customSaves.event,
    onWillSaveTextDocument: onWillSave,
    fs: workspaceFs,
    registerFileSystemProvider,
    findFiles,
    createFileSystemWatcher,
    get isAgentManaged(): boolean {
      return environment.isAgentManaged;
    },
    get isTrusted(): boolean {
      return (languageSession?.request ?? commandConfiguration).isTrusted === true;
    },
    onDidGrantWorkspaceTrust: trustGranted.event,
    ...commandFileEvents(),
    onDidChangeWorkspaceFolders: commandFoldersChanged.event,
    updateWorkspaceFolders,
    get workspaceFolders() {
      const folders = visibleFolders();
      return folders.length ? folders.slice() : undefined;
    },
    get rootPath() {
      return visibleFolders()[0]?.uri.fsPath;
    },
    get name() {
      const folders = visibleFolders();
      return folders.length > 1 ? "Untitled (Workspace)" : folders[0]?.name;
    },
    // Folder windows and transient multi-root workspaces have no backing file.
    workspaceFile: undefined,
    asRelativePath(
      pathOrUri: string | vscode.Uri,
      includeWorkspaceFolder: boolean = visibleFolders().length > 1,
    ) {
      const uri = typeof pathOrUri === "string" ? Uri.file(pathOrUri) : pathOrUri;
      const folder = api.workspace.getWorkspaceFolder(uri);
      if (!folder) return typeof pathOrUri === "string" ? pathOrUri : uri.fsPath;
      const path = relative(folder.uri.fsPath, uri.fsPath).split(sep).join("/");
      return includeWorkspaceFolder ? posix.join(folder.name, path) : path;
    },
    getWorkspaceFolder: containingFolder,
    applyEdit(edit: WorkspaceEdit) {
      const notebook = applyNotebookEdit(edit);
      if (notebook !== undefined) return Promise.resolve(notebook);
      const job = current;
      if (
        !job?.editor &&
        edit.operations?.every((op) => op.text) &&
        ![...customViews.values()].some((v) => v.doc.text && edit.has(v.doc.uri))
      ) {
        return applyBackgroundText(edit).catch((error) => {
          console.error(error);
          return false;
        });
      }
      if (
        !job?.editor ||
        (customViews.size &&
          edit.size === 1 &&
          [...customViews.values()].some((v) => v.doc.text && edit.has(v.doc.uri)))
      )
        return applyCustomText(edit);
      const editor = job.editor;
      const document = editor.document;
      const version = document.version;
      const docs = new Map([[document.uri.toString(), document]]);
      const transaction = (async () => {
        const baseline = workspaceBaseline(docs);
        baseline.started = job.started;
        const files = await workspaceFiles(edit, docs, baseline);
        if (!files.length) return true;
        const serial = ++nextEdit;
        const ack = new Promise<import("./generated.js").Snapshot | null>((done) =>
          job.edits.set(serial, done),
        );
        send({ type: "workspace_edit", id: job.id, serial, version, files });
        const updated = await ack;
        if (!updated) return false;
        Object.assign(editor, editorState(updated));
        return true;
      })().catch((error) => {
        console.error(error);
        return false;
      });
      job.transactions.push(transaction);
      return transaction;
    },
    onDidChangeConfiguration: commandConfigurationChanged.event,
    getConfiguration(section?: string, scope?: vscode.ConfigurationScope) {
      const document = current?.editor?.document;
      const uri = scope && "uri" in scope ? scope.uri : scope;
      const language =
        (scope && "languageId" in scope ? scope.languageId : undefined) ??
        (uri && uri.toString() === document?.uri?.toString() ? document.languageId : undefined);
      return getConfiguration(
        section,
        commandConfiguration.configuration,
        commandConfiguration.overrides,
        commandWorkspaceValues,
        language,
        updateCommandConfiguration.bind(null, workspaceDirectory),
        commandConfiguration.restrictedConfigurations,
      );
    },
  },
  commands: {
    registerCommand<A extends unknown[], R>(
      id: string,
      callback: (...args: A) => R,
      thisArg?: unknown,
    ) {
      const owner = extensions.get(commandLog.getStore() ?? current?.extensionId ?? "");
      if (!owner || registered.has(id) || typeof callback !== "function") {
        throw new Error(`Cannot register command ${id}`);
      }
      const entry = { owner, callback: callback.bind(thisArg) };
      registered.set(id, entry);
      publishCommandCatalog();
      languageSession?.publishCommands();
      return {
        dispose() {
          if (registered.get(id) === entry) {
            registered.delete(id);
            publishCommandCatalog();
            languageSession?.publishCommands();
          }
        },
      };
    },
    registerDiffInformationCommand(
      id: string,
      callback: (...args: unknown[]) => unknown,
      thisArg?: unknown,
    ): Disposable {
      return api.commands.registerCommand(id, async (...args: unknown[]) => {
        const editor = liveEditors?.active;
        const current = () =>
          editor && liveEditors?.active === editor ? editor.diffInformation?.[0] : undefined;
        const pending = () => {
          const info = current();
          return info && (info.isStale || info.documentVersion !== editor?.document.version);
        };
        if (pending())
          await new Promise<void>((resolve) => {
            const finish = () => {
              clearTimeout(timer);
              diff.dispose();
              active.dispose();
              resolve();
            };
            const check = () => {
              if (!pending()) finish();
            };
            const diff = editorEvents.diff.event(check),
              active = editorEvents.active.event(check);
            const timer = setTimeout(finish, 5000);
          });
        const info = current();
        if (!info || pending()) return undefined;
        return callback.call(thisArg, legacyChanges(info.changes), ...args);
      });
    },
    registerTextEditorCommand(
      id: string,
      callback: (
        targetEditor:
          | NonNullable<typeof liveEditors>["visible"][number]
          | ReturnType<typeof textEditor>,
        edit: vscode.TextEditorEdit,
        ...args: unknown[]
      ) => void,
      thisArg?: unknown,
    ): Disposable {
      return api.commands.registerCommand(id, async (...args: unknown[]) => {
        const editor = api.window.activeTextEditor;
        if (!editor) return;
        let result;
        const applied = editor.edit((builder) => {
          result = callback.call(thisArg, editor, builder, ...args);
        });
        const [ok, value] = await Promise.all([applied, result]);
        if (!ok) throw new Error(`Editor changed before applying ${id}`);
        return value;
      });
    },
    async getCommands(filterInternal = false) {
      const builtins = [
        ...marketplaceCommands.keys(),
        ...gitCommands.filter(nativeGitCommand),
        "setContext",
        "vscode.diff",
        "vscode.open",
        "workbench.action.openWalkthrough",
        ...Object.keys(providerCommands),
      ];
      if (languageSession)
        builtins.push("editor.action.sourceAction", "editor.action.goToLocations");
      return [
        ...new Set([...contributed.keys(), ...registered.keys(), ...remoteCommands, ...builtins]),
      ].filter((id) => !filterInternal || !id.startsWith("_"));
    },
    async executeCommand(id: string, ...args: unknown[]): Promise<unknown> {
      if (marketplaceCommands.has(id)) {
        const action = marketplaceCommands.get(id);
        const query = args[0] ?? "";
        if (typeof query !== "string" || (action !== "search" && !/^[\w-]+\.[\w-]+$/.test(query)))
          throw new TypeError(
            `${id} expects ${
              action === "search" ? "a search string" : "a publisher.name extension ID"
            }`,
          );
        if (action === "install" && args[1] && Object.keys(args[1]).length)
          throw new Error("Only standard marketplace installations are supported");
        await windowRequest({
          kind: "marketplace",
          action,
          query,
          owner: commandLog.getStore() ?? current?.extensionId ?? "",
        });
        return;
      }
      if (id === "dotdir.workspace.editSessionIdentity")
        return requestIdentity(...(args as Parameters<typeof requestIdentity>));
      if (nativeGitCommand(id)) return runGitCommand(id, args);
      if (id === "workbench.action.openWalkthrough") return openWalkthrough(args[0]);
      if (id.startsWith("dotdir.custom.")) {
        const target = args[0];
        if (!isRecordArgument(target) || typeof target.path !== "string")
          throw TypeError("Expected a custom editor path");
        return openCustom(id.slice(14), Uri.file(target.path), {
          viewColumn: typeof target.column === "number" ? target.column : undefined,
          preview: typeof target.preview === "boolean" ? target.preview : undefined,
          oppositeSource: target.oppositeSource,
        });
      }
      if (id === "vscode.openWith") {
        const [resource, type] = args;
        const options = showOptions(args[2]);
        if (type === "default")
          return api.window.showTextDocument(
            typeof resource === "string" ? resource : commandUri(resource),
            options,
          );
        if (typeof type !== "string") throw TypeError("Expected a custom editor ID");
        return openCustom(
          type,
          commandUri(resource),
          typeof options === "number" ? { viewColumn: options } : options,
        );
      }
      if (id.startsWith("dotdir.chat.")) return openConversation(id.slice(12));
      if (id.startsWith("dotdir.mcp.")) return inspectDefinitions(undefined, id.slice(11));
      if (id.startsWith("dotdir.task.")) return pickTask(id.slice(12));
      if (id.startsWith("dotdir.view.")) {
        const view = id.slice(12);
        if (registered.has(`${view}.focus`)) return executeLocalCommand(`${view}.focus`, []);
        const open = extensionTrees.get(view);
        if (!open) throw new Error("This view is unavailable in the current workspace.");
        return open();
      }
      if (id === "vscode.diff") {
        const original = commandUri(args[0]),
          modified = commandUri(args[1]),
          title = args[2],
          options = args[3];
        for (const [index, uri] of [original, modified].entries()) {
          await api.window.showTextDocument(uri, {
            viewColumn: index + 1,
            preview: !isRecordArgument(options) || options.preview !== false,
          });
        }
        await windowRequest({
          kind: "document",
          action: "compare",
          original: original.toString(),
          modified: modified.toString(),
          title: title || "Compare",
        });
        return;
      }
      if (id === "vscode.open") {
        await api.window.showTextDocument(
          typeof args[0] === "string" ? args[0] : commandUri(args[0]),
          showOptions(args[1]),
        );
        return;
      }
      if (id === "setContext") {
        const [key, value] = args;
        if (typeof key !== "string" || !key)
          throw new TypeError("setContext expects a context key");
        if (languageSession) {
          languageSession.send({ method: "dotdir/setContext", params: { key, value } });
        } else {
          send({ type: "context", key, value });
        }
        return;
      }
      if (Object.hasOwn(providerCommands, id)) {
        const uri = args[0] instanceof Uri ? args[0] : api.window.activeTextEditor?.document.uri;
        if (
          languageSession &&
          (id === "vscode.executeWorkspaceSymbolProvider" ||
            (uri && languageSession.documents.has(uri.toString())))
        ) {
          return runProviderCommand(id, args);
        }
        let result: unknown = emptyProviderResult(id);
        if (remoteCommands.has(id)) {
          const value = await routeCommand(id, args, uri);
          if (value !== missingCommand) result = value;
        }
        if (
          !languageSession &&
          id === "vscode.executeHoverProvider" &&
          uri &&
          [...commandProviders.values()].some((p) => p.kind === "Hover")
        ) {
          return [
            ...(Array.isArray(result) ? result : []),
            ...(await commandHoverResults(uri, commandPosition(args[1]))),
          ];
        }
        return result;
      }
      if (id === "editor.action.sourceAction" && languageSession) {
        return await languageSession.sourceAction(
          ...(args as Parameters<typeof languageSession.sourceAction>),
        );
      }
      if (id === "editor.action.goToLocations" && languageSession) {
        return await languageSession.goToLocations(
          ...(args as Parameters<typeof languageSession.goToLocations>),
        );
      }
      const uri =
        args.find((a) => a instanceof Uri) ??
        args.find((a): a is { uri: Uri } => isRecordArgument(a) && a.uri instanceof Uri)?.uri ??
        api.window.activeTextEditor?.document.uri;
      if (
        remoteCommands.has(id) &&
        (!registered.has(id) ||
          (languageSession && uri && !languageSession.documents.has(uri.toString())))
      ) {
        const value = await routeCommand(id, args, uri);
        if (value !== missingCommand) return value;
      }
      return executeLocalCommand(id, args);
    },
  },
};
const languageSession: LanguageSession | undefined =
  process.env.DOTDIR_VSCODE_LANGUAGE === "1" ? new LanguageSession(api) : undefined;
if (languageSession && process.platform === "win32") {
  // Language clients use pipes for their servers. Hide those console windows,
  // while preserving detached launches, inherited handles, and explicit choices.
  const { spawn } = childProcess;
  // Preserve Node's overloads while forwarding unchanged arguments to the original.
  childProcess.spawn = new Proxy(spawn, {
    apply(target, receiver, [file, args, options]) {
      if (args && typeof args === "object" && !Array.isArray(args)) {
        options = args;
        args = undefined;
      }
      const stdio = options?.stdio;
      const piped =
        stdio == null ||
        stdio === "pipe" ||
        stdio === "overlapped" ||
        stdio === "ignore" ||
        (Array.isArray(stdio) &&
          stdio.every(
            (mode) => mode == null || ["pipe", "overlapped", "ignore", "ipc"].includes(mode),
          ));
      if (piped && !options?.detached && options?.windowsHide === undefined) {
        options = { ...options, windowsHide: true };
      }
      return Reflect.apply(target, receiver, [file, args, options]);
    },
  });
  syncBuiltinESMExports();
}
const apiKey = Symbol.for("dotdir.vscode.api");
const apiModules = new Map<string, object>();
Reflect.set(globalThis, apiKey, apiModules);
registerHooks({
  resolve(name, context, next) {
    if (name !== "vscode") return next(name, context);
    const owner =
      [...extensions.values()].find((record) => context.parentURL?.startsWith(record.rootUrl)) ??
      extensions.get(commandLog.getStore() ?? current?.extensionId ?? "");
    if (!owner) return next(name, context);
    return { url: owner.apiUrl, format: "commonjs", shortCircuit: true };
  },
  load(url, context, next) {
    const module = apiModules.get(url);
    if (!module) return next(url, context);
    const source = [
      `const api = globalThis[Symbol.for("dotdir.vscode.api")].get(${JSON.stringify(url)});`,
      ...Object.keys(module).map((key) => `exports.${key} = api.${key};`),
    ].join("\n");
    return { format: "commonjs", source, shortCircuit: true };
  },
});

async function disposeSubscriptions(subscriptions: vscode.Disposable[]) {
  for (const disposable of subscriptions.reverse()) {
    try {
      await disposable.dispose();
    } catch (error) {
      console.error(error);
    }
  }
}

// Both hosts share extension storage. Command hosts can change workspace
// without reactivating the extension, so resolve workspace paths on access.
const storageWorkspaces = new WeakMap();
function extensionStorageContext(
  base: string,
  extension: string,
  workspace: () => string | undefined,
) {
  const hash = (value: string) => createHash("sha256").update(value).digest("hex");
  const globalStoragePath = resolve(base, hash(extension));
  const logPath = resolve(globalStoragePath, "logs");
  mkdirSync(logPath, { recursive: true });
  const context = {
    extensionMode: runtimeEnums.ExtensionMode.Production,
    globalStoragePath,
    globalStorageUri: Uri.file(globalStoragePath),
    logPath,
    logUri: Uri.file(logPath),
    get storagePath() {
      const root = workspace();
      return root ? resolve(globalStoragePath, "workspace", hash(root)) : undefined;
    },
    get storageUri() {
      return this.storagePath ? Uri.file(this.storagePath) : undefined;
    },
  };
  storageWorkspaces.set(context, workspace);
  return context;
}

async function loadExtension(record: ExtensionRecord) {
  const { request, metadata, context } = record;
  const root = realpathSync.native(request.root);
  const require = createRequire(resolve(root, "package.json"));
  const entry = realpathSync.native(require.resolve(resolve(root, request.main)));
  const inside = relative(root, entry);
  if (inside === ".." || inside.startsWith(`..${sep}`) || isAbsolute(inside)) {
    throw new Error("Extension entry point is outside its package");
  }
  const module = await import(pathToFileURL(entry).href);
  const extension = module.default?.activate ? module.default : module;
  const subscriptions: { dispose(): void }[] = [];
  let exports;
  try {
    const activationContext =
      context ??
      extensionStorageContext(
        commandConfiguration.storage!,
        request.extension,
        () => workspaceDirectory,
      );
    const state = await extensionMementos(
      windowRequest,
      request.extension,
      storageWorkspaces.get(activationContext),
    );
    const activatedContext = Object.assign(activationContext, state, {
      secrets: secretStorage(request.extension),
      environmentVariableCollection: terminalEnvironment(request.extension),
      extension: metadata,
      subscriptions,
      extensionPath: root,
      extensionUri: metadata.extensionUri,
      asAbsolutePath: (path: string) => resolve(root, path),
    });
    record.customContext = activatedContext;
    exports = await extension.activate?.(activationContext);
  } catch (error) {
    await disposeSubscriptions(subscriptions);
    throw error;
  }
  flushCompileCache();
  return {
    exports,
    deactivate: async () => {
      try {
        await extension.deactivate?.();
      } finally {
        await disposeSubscriptions(subscriptions);
      }
    },
  };
}

async function run(request: import("./generated.js").Invocation) {
  const job: Job = {
    id: request.id,
    started: Date.now(),
    extensionId: request.extension,
    edits: new Map(),
    transactions: [],
  };
  if (request.editor) job.editor = textEditor(job, request.editor);
  current = job;
  let error = null;
  try {
    const record = extensions.get(request.extension);
    if (!record) throw new Error(`Extension is not enabled in this host: ${request.extension}`);
    await activatePackage(record, undefined, "command");
    await api.commands.executeCommand(
      request.command,
      ...desktopCommandArguments(Object.hasOwn(request, "args") ? [request.args] : []),
    );
  } catch (failure) {
    error = errorDetails(failure);
  } finally {
    await Promise.allSettled(job.transactions);
    current = undefined;
    send({ type: "done", id: request.id, error });
  }
}

export function setCurrentExtension(extensionId: string) {
  current = { extensionId };
}
export function setCommandConfiguration(message: import("./protocol.js").Configuration) {
  commandConfiguration = message;
}

export {
  Position,
  Range,
  Selection,
  TextDocument,
  TextEdit,
  Uri,
  WorkspaceEdit,
  activatePackage,
  api,
  applyBackgroundText,
  basename,
  collectEditorEdits,
  collectSaveEdits,
  commandConfiguration,
  commandConfigurationChanged,
  commandPosition,
  commandWorkspaceValues,
  configurationReplies,
  contributed,
  createHash,
  createInterface,
  createWebviewPanel,
  current,
  deliverCallback,
  desktopCommandArguments,
  errorDetails,
  extensionMetadata,
  extensionStorageContext,
  extensions,
  installPackages,
  isAbsolute,
  languageSession,
  messageContext,
  messageReplies,
  posix,
  progressTasks,
  protocol,
  receiveFolders,
  registerOwnedProvider,
  registered,
  relative,
  resolve,
  restorePanel,
  run,
  send,
  sep,
  setCommandWorkspace,
  updateEnvironment,
  updateRegistry,
  webviewPanels,
  willSave,
  withProgress,
  workspaceBaseline,
  workspaceDirectory,
  workspaceFiles,
};
// Present contributed walkthrough actions in the native picker. Only offer
// argument-free commands declared by the extension that owns the walkthrough.
async function openWalkthrough(target: unknown) {
  const key =
    typeof target === "string" ? target : isRecordArgument(target) ? target.category : undefined;
  const owner = extensions.get(commandLog.getStore() ?? "");
  const contributions = owner?.metadata.packageJSON.contributes;
  const tour = contributions?.walkthroughs?.find(
    (item) => key === item.id || key === `${owner?.metadata.id}#${item.id}`,
  );
  if (!tour) throw Error(`Unknown walkthrough ${key}`);
  const commands = new Set((contributions?.commands ?? []).map((item) => item.command));
  const items = [];
  for (const step of tour.steps ?? []) {
    const text = step.description ?? "";
    const links = [...text.matchAll(/\[([^\]]+)\]\(command:([\w.-]+)\)/g)].filter(([, , command]) =>
      commands.has(command),
    );
    const detail = text
      .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
      .replace(/\*\*|__/g, "")
      .replace(/\s+/g, " ");
    if (!links.length) items.push({ label: step.title, detail });
    for (const [, label, command] of links)
      items.push({ label, description: step.title, detail, command });
  }
  const choice = await showQuickPick(items, {
    title: tour.title,
    placeHolder: tour.description,
    matchOnDetail: true,
  });
  if (choice?.command) return api.commands.executeCommand(choice.command);
}

export function commandRunning() {
  return current !== undefined;
}

/** @param {Extract<import('./protocol.js').Request, {type:'ack'}>} message */
export function acknowledgeEdit(
  message: Extract<import("./protocol.js").Request, { type: "ack" }>,
) {
  if (current?.id !== message.id) return;
  const finish = current.edits.get(message.serial);
  current.edits.delete(message.serial);
  if (message.error) console.error(message.error);
  finish?.(message.editor);
}
