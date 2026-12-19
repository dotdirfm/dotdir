import type * as vscode from "vscode";
import { commandProviders, publishCommandProviders } from "./command_providers";
import { EventEmitter } from "./events";
import { changeReason, windowRequest } from "./extension_commands";
import { customChanges, customSaves } from "./extension_custom";
import { publishTransfers } from "./extension_transfers";
import { windowEvent } from "./extension_window";
import { Position, Range, Selection } from "./positions";
import {
  TextDocument,
  Uri,
  collectEditorEdits,
  current,
  languageSession,
  registerOwnedProvider,
} from "./vscode_host";
import { interactions, refreshInteractions } from "./vscode_language";
import { CancellationTokenSource } from "./vscode_prompts";

// Both hosts use the native window as the authority for editable text and save results.
let nextUntitledDocument = 0;
type ManagedRef = WeakRef<TextDocument> & { lease?: number };
const managedDocuments = new Map<string, ManagedRef>();
const documentOpened = new EventEmitter(),
  documentClosed = new EventEmitter();
let tabDocuments = new Set<string>();

function closeManagedDocument(key: string, document = managedDocuments.get(key)?.deref()) {
  managedDocuments.delete(key);
  if (!document || document.isClosed || languageSession?.documents.get(key) === document) return;
  Object.assign(document, { isClosed: true, isDirty: false });
  (languageSession?.close ?? documentClosed).fire(document);
}
const documentRevisions = new WeakMap<vscode.TextDocument, string>();
const collectedDocuments = new FinalizationRegistry<{ key: string; ref: ManagedRef }>(
  ({ key, ref }) => {
    if (ref.lease) windowEvent({ kind: "document", action: "release", id: 0, lease: ref.lease });
    if (managedDocuments.get(key) === ref) managedDocuments.delete(key);
  },
);

function getLanguages() {
  return windowRequest<string[]>({ kind: "document", action: "languages" });
}
async function setTextDocumentLanguage(document: vscode.TextDocument, language: string) {
  if (document.isClosed) throw new Error("Document is closed");
  const snapshot = await windowRequest<DocumentSnapshot>({
    kind: "document",
    action: "setLanguage",
    uri: document.uri.toString(),
    language,
  });
  return documentFromSnapshot(snapshot, document, true);
}
export type DocumentSnapshot = import("./generated.js").Snapshot & {
  uri: string;
  revision: string;
  column?: vscode.ViewColumn;
  encoding?: string;
  isDirty?: boolean;
  history?: { from: string; action: string };
  lease?: number;
  options?: vscode.TextEditorOptions;
};
function documentFromSnapshot(
  snapshot: DocumentSnapshot,
  existing?: vscode.TextDocument,
  switching = false,
): TextDocument {
  if (existing && !(existing instanceof TextDocument))
    throw new TypeError("Expected a managed text document");
  const uri = Uri.parse(snapshot.uri, true);
  const key = uri.toString();
  const document =
    existing ?? managedDocuments.get(key)?.deref() ?? new TextDocument({ ...snapshot, uri });
  document.encoding = snapshot.encoding ?? document.encoding;
  // A coalesced snapshot can include unrelated edits. Only attribute an exact replay.
  const history = snapshot.history;
  const reason =
    history && history.from === documentRevisions.get(document)
      ? changeReason(history.action)
      : undefined;
  documentRevisions.set(document, snapshot.revision);
  // LanguageSession applies incremental changes against its own synchronized version.
  if (!switching && languageSession?.documents.get(key) === document) return document;
  const languageId = snapshot.languageId ?? "plaintext";
  const changedLanguage = document.languageId !== languageId;
  if (changedLanguage) (languageSession?.close ?? documentClosed).fire(document);
  const old = document.text,
    saved = document.isDirty && !snapshot.isDirty;
  const range =
    old !== snapshot.text
      ? new Range(new Position(0, 0), document.positionAt(old.length))
      : undefined;
  if (document.version !== snapshot.version || document.text !== snapshot.text)
    document.update(snapshot.text, snapshot.version);
  Object.assign(document, {
    uri,
    fileName: snapshot.fileName,
    languageId,
    isUntitled: uri.scheme === "untitled",
    isDirty: snapshot.isDirty,
  });
  if (range)
    (languageSession?.change ?? customChanges).fire({
      document,
      reason,
      contentChanges: [{ range, rangeOffset: 0, rangeLength: old.length, text: snapshot.text }],
    });
  if (saved) (languageSession?.save ?? customSaves).fire(document);
  if (managedDocuments.get(key)?.deref() !== document) {
    const ref = new WeakRef(document);
    managedDocuments.set(key, ref);
    collectedDocuments.register(document, { key, ref });
    if (!changedLanguage) (languageSession?.open ?? documentOpened).fire(document);
  }
  if (changedLanguage) (languageSession?.open ?? documentOpened).fire(document);
  if (snapshot.lease) managedDocuments.get(key)!.lease = snapshot.lease;
  return document;
}

function knownTextDocuments(documents: Iterable<vscode.TextDocument>) {
  const result = new Map<string, vscode.TextDocument>();
  for (const [key, ref] of managedDocuments) {
    const document = ref.deref();
    if (document && !document.isClosed) result.set(key, document);
  }
  for (const document of documents) result.set(document.uri.toString(), document);
  return [...result.values()];
}

const commandContentProviders = new Map();
function registerTextDocumentContentProvider(
  scheme: string,
  provider: vscode.TextDocumentContentProvider,
) {
  return registerOwnedProvider(commandContentProviders, scheme, provider, "Content provider");
}

async function transcode(
  encode: boolean,
  content: string | Uint8Array,
  options: { encoding?: string; uri?: vscode.Uri } = {},
) {
  const result = await windowRequest<string>({
    kind: "document",
    action: "transcode",
    encode,
    content: encode ? content : Buffer.from(content).toString("base64"),
    encoding: options.encoding,
    uri: options.uri?.toString(),
  });
  return encode ? Uint8Array.from(Buffer.from(result, "base64")) : result;
}
async function managedOpenTextDocument(
  value: string | vscode.Uri | { content?: string; language?: string; encoding?: string } = {},
  options: { encoding?: string } = {},
) {
  let uri, content, language;
  if (typeof value === "string") uri = Uri.file(value);
  else if ("scheme" in value) uri = value;
  else {
    uri = Uri.from({
      scheme: "untitled",
      path: `Untitled-${++nextUntitledDocument}`,
      query: String(process.pid),
    });
    ({ content, language } = value);
  }
  const provider = commandContentProviders.get(uri.scheme)?.provider;
  if (provider) {
    const text = await provider.provideTextDocumentContent(
      uri,
      new CancellationTokenSource().token,
    );
    return new TextDocument({
      fileName: uri.fsPath,
      uri,
      text,
      version: 1,
      languageId: "plaintext",
    });
  }
  const snapshot = await windowRequest<DocumentSnapshot>({
    kind: "document",
    action: "open",
    uri: uri.toString(),
    content,
    language,
    encoding:
      options.encoding ??
      (typeof value === "object" && "encoding" in value ? value.encoding : undefined),
  });
  return documentFromSnapshot(snapshot);
}

async function managedShowTextDocument(
  value: TextDocument | Parameters<typeof managedOpenTextDocument>[0],
  options: vscode.TextDocumentShowOptions | vscode.ViewColumn = {},
  preserveFocus?: boolean,
) {
  const document = value instanceof TextDocument ? value : await managedOpenTextDocument(value);
  if (typeof options === "number") options = { viewColumn: options, preserveFocus };
  const snapshot = await windowRequest<DocumentSnapshot>({
    kind: "document",
    action: "show",
    uri: document.uri.toString(),
    column: options.viewColumn ?? -1,
    preview: options.preview !== false,
    preserveFocus: !!options.preserveFocus,
    selection: options.selection,
  });
  documentFromSnapshot(snapshot, document);
  return (
    liveEditors?.visible.find(
      (e) => e.document.uri.toString() === snapshot.uri && e.viewColumn === snapshot.column,
    ) ?? managedEditor(document, snapshot)
  );
}

function snippetVariables(document: vscode.TextDocument, range: vscode.Range, index: number) {
  const file = document.uri.fsPath,
    name = file.split(/[\\/]/).pop()!;
  const line = range.start.line;
  return {
    TM_FILENAME: name,
    TM_FILENAME_BASE: name.replace(/\.[^.]+$/, ""),
    TM_FILEPATH: file,
    TM_DIRECTORY: file.slice(0, -name.length).replace(/[\\/]$/, ""),
    TM_LINE_INDEX: String(line),
    TM_LINE_NUMBER: String(line + 1),
    TM_CURRENT_LINE: document.lineAt(line).text,
    TM_SELECTED_TEXT: document.getText(range),
    CURSOR_INDEX: String(index),
    CURSOR_NUMBER: String(index + 1),
  };
}

async function insertSnippet(
  this: vscode.TextEditor,
  snippet: vscode.SnippetString,
  locations: vscode.Position | vscode.Range | readonly vscode.Position[] | readonly vscode.Range[],
  options: { undoStopBefore?: boolean; undoStopAfter?: boolean; keepWhitespace?: boolean } = {},
): Promise<boolean> {
  const document = this.document,
    uri = document.uri.toString();
  const fresh = await windowRequest<DocumentSnapshot | null>({
    kind: "document",
    action: "open",
    uri,
  });
  if (!fresh || fresh.text !== document.getText()) return false;
  const editor = liveEditors?.visible.find((e) => e.document.uri.toString() === uri);
  const ranges = [locations ?? editor?.selections ?? this.selections]
    .flat()
    .map((r) => ("start" in r ? r : new Range(r, r)));
  const entries = ranges.map((range, i) => ({ range, vars: snippetVariables(document, range, i) }));
  const updated = await windowRequest<DocumentSnapshot | null>({
    kind: "document",
    action: "snippet",
    uri,
    revision: fresh.revision,
    source: snippet.value,
    entries,
    before: options.undoStopBefore !== false,
    after: options.undoStopAfter !== false,
  });
  if (updated) documentFromSnapshot(updated, document);
  return !!updated;
}

type EditorRef = Pick<vscode.TextEditor, "document">;
const optionSnapshots = new WeakMap<EditorRef, vscode.TextEditorOptions | undefined>();
function setEditorOptions(editor: EditorRef, values: vscode.TextEditorOptions) {
  void windowRequest({
    kind: "document",
    action: "options",
    uri: editor.document.uri.toString(),
    values,
  }).catch(console.error);
}
function editorOptions(editor: EditorRef): vscode.TextEditorOptions {
  const visible = liveEditors?.visible.find(
    (e) => e.document.uri.toString() === editor.document.uri.toString(),
  );
  return new Proxy(
    { ...optionSnapshots.get(visible ?? editor) },
    {
      set(target, key, value) {
        setEditorOptions(editor, { [key]: value });
        return Reflect.set(target, key, value);
      },
    },
  );
}
function revealRange(this: vscode.TextEditor, range: vscode.Range, alignment = 0) {
  void windowRequest({
    kind: "document",
    action: "reveal",
    uri: this.document.uri.toString(),
    range,
    alignment,
  }).catch(console.error);
}
// Incoming snapshots update the cache directly. Only assignments made by an
// extension should send a request back to the desktop.
const editorSelections = new WeakMap<object, readonly vscode.Selection[]>();
export function writableSelections<
  T extends { document: vscode.TextDocument; selection: vscode.Selection },
>(editor: T) {
  const assign = (items: readonly vscode.Selection[]) => {
    if (
      !Array.isArray(items) ||
      !items.length ||
      items.length > 1024 ||
      items.some((s) => !s?.anchor || !s?.active)
    )
      throw new TypeError("Expected one to 1024 selections");
    const selections = items.map((s) => new Selection(asPoint(s.anchor), asPoint(s.active)));
    editorSelections.set(editor, selections);
    if (process.env.DOTDIR_EDITOR_SELECTIONS === "1") {
      void windowRequest({
        kind: "document",
        action: "selections",
        uri: editor.document.uri.toString(),
        version: editor.document.version,
        ranges: selections.map(({ anchor, active }) => ({ start: anchor, end: active })),
      }).catch(console.error);
    }
  };
  editorSelections.set(editor, [editor.selection]);
  return Object.defineProperties(editor, {
    selection: {
      configurable: true,
      get: () => editorSelections.get(editor)![0],
      set: (selection: vscode.Selection) => {
        assign([selection]);
      },
    },
    selections: {
      configurable: true,
      get: () => editorSelections.get(editor)!.slice(),
      set: assign,
    },
  });
}
export function syncSelection(editor: object, selection: vscode.Selection) {
  editorSelections.set(editor, [selection]);
}
function managedEditor(document: TextDocument, snapshot: DocumentSnapshot) {
  const editor = {
    document,
    viewColumn: snapshot.column,
    setDecorations,
    insertSnippet,
    revealRange,
    get options() {
      return editorOptions(this);
    },
    set options(values) {
      setEditorOptions(this, values);
    },
    selection: new Selection(
      new Position(snapshot.anchor.line, snapshot.anchor.character),
      new Position(snapshot.active.line, snapshot.active.character),
    ),
    get selections() {
      return [this.selection];
    },
    async edit(callback: Parameters<typeof collectEditorEdits>[1]) {
      const running = languageSession?.commandRequest ? languageSession.editor : current?.editor;
      if (
        running &&
        running !== this &&
        running.document.uri.toString() === document.uri.toString()
      )
        return running.edit(callback);
      const edits = collectEditorEdits(document, callback);
      if (!edits.length) return true;
      const updated = await windowRequest<DocumentSnapshot | null>({
        kind: "document",
        action: "edit",
        uri: document.uri.toString(),
        revision: documentRevisions.get(document),
        edits,
      });
      if (updated) documentFromSnapshot(updated, document);
      return !!updated;
    },
  };
  writableSelections(editor);
  optionSnapshots.set(editor, snapshot.options);
  return editor as typeof editor & { visibleRanges?: Range[]; diffInformation?: Diff[] };
}

async function managedSave(uri: vscode.Uri, saveAs = false, source?: TextDocument) {
  if (uri.scheme !== "file" && uri.scheme !== "untitled") return undefined;
  const target = await windowRequest<DocumentSnapshot | null>({
    kind: "document",
    action: "save",
    uri: uri.toString(),
    saveAs,
  });
  if (!target) return undefined;
  const original = source ?? managedDocuments.get(uri.toString())?.deref();
  if (target.uri !== uri.toString()) {
    closeManagedDocument(uri.toString(), original);
    return documentFromSnapshot(target).uri;
  }
  return documentFromSnapshot(target, original).uri;
}

async function managedSaveAll(includeUntitled = false) {
  const uris = await windowRequest<string[]>({
    kind: "document",
    action: "dirty",
    includeUntitled,
  });
  let saved = true;
  for (const uri of uris) if (!(await managedSave(Uri.parse(uri, true)))) saved = false;
  return saved;
}

async function pickPaths(
  save: boolean,
  options: vscode.OpenDialogOptions & vscode.SaveDialogOptions = {},
) {
  const {
    defaultUri,
    filters,
    title,
    openLabel,
    saveLabel,
    canSelectFiles,
    canSelectFolders,
    canSelectMany,
  } = options;
  if (defaultUri && defaultUri.scheme !== "file")
    throw new Error("Native pickers require a local defaultUri");
  const paths = await windowRequest<string[] | null>({
    kind: "document",
    action: "pickPaths",
    save,
    directory: defaultUri?.fsPath,
    filters: filters ?? {},
    title: title ?? (save ? saveLabel : openLabel),
    files: canSelectFiles ?? !canSelectFolders,
    folders: !!canSelectFolders,
    multiple: !!canSelectMany,
  });
  if (!paths?.length) return undefined;
  const uris = paths.map((path: string) => Uri.file(path));
  return save ? uris[0] : uris;
}

class TabInputTerminal {}

class TabInputText {
  declare uri: vscode.Uri;

  constructor(uri: vscode.Uri) {
    this.uri = uri;
  }
}

class TabInputTextDiff {
  declare original: vscode.Uri;
  declare modified: vscode.Uri;

  constructor(original: vscode.Uri, modified: vscode.Uri) {
    this.original = original;
    this.modified = modified;
  }
}

// Language clients test every tab against this constructor, including folder tabs.
class TabInputNotebook {
  declare uri: vscode.Uri;
  declare notebookType: string;

  constructor(uri: vscode.Uri, notebookType: string) {
    this.uri = uri;
    this.notebookType = notebookType;
  }
}

class TabInputWebview {
  declare viewType: string;

  constructor(viewType: string) {
    this.viewType = viewType;
  }
}

class TabInputCustom {
  declare uri: vscode.Uri;
  declare viewType: string;

  constructor(uri: vscode.Uri, viewType: string) {
    this.uri = uri;
    this.viewType = viewType;
  }
}

const editorEvents = Object.fromEntries(
  ["diff", "options", "active", "visible", "selection", "ranges", "tabs", "groups", "column"].map(
    (key) => [key, new EventEmitter()],
  ),
);
type Point = import("./generated.js").Position;
type LineSpan = { startLineNumber: number; endLineNumberExclusive: number };
type LineChange = { original: LineSpan; modified: LineSpan };
type Diff = {
  isStale?: boolean;
  original: vscode.Uri;
  modified: vscode.Uri;
  documentVersion: number;
  changes: LineChange[];
};
type PaneItem = {
  id: number;
  label: string;
  uri?: string;
  viewType?: string;
  webviewType?: string;
  terminal?: boolean;
  active: boolean;
  dirty: boolean;
  preview: boolean;
  revision?: string;
  snapshot?: DocumentSnapshot;
  options?: vscode.TextEditorOptions;
  selections?: { anchor: Point; active: Point }[];
  ranges?: { start: Point; end: Point }[];
  diff?: { original: string; modified: string; changes: LineChange[] };
};
type Tab = {
  group: Group;
  label: string;
  isActive: boolean;
  isDirty: boolean;
  isPreview: boolean;
  isPinned: boolean;
  input?: { uri?: vscode.Uri; viewType?: string };
};
type Group = { viewColumn: number; tabs: Tab[]; activeTab?: Tab; isActive?: boolean };
type Editor = ReturnType<typeof managedEditor>;
type TabState = {
  tab: Tab;
  flags: string;
  editor?: Editor;
  diff?: string;
  options?: string;
  selection?: string;
  ranges?: string;
};
function changesFor<T>() {
  return { opened: [] as T[], closed: [] as T[], changed: [] as T[] };
}
const liveGroups = {
  all: [] as Group[],
  activeTabGroup: undefined as Group | undefined,
  onDidChangeTabs: editorEvents.tabs.event,
  onDidChangeTabGroups: editorEvents.groups.event,
};
let liveEditors: { visible: Editor[]; active?: Editor } | undefined;
let liveTabs = new Map<number, TabState>();
const asPoint = (p: import("./generated.js").Position) => new Position(p.line, p.character);
const sameItems = <T>(a: T[], b: T[]) => a.length === b.length && a.every((v, i) => v === b[i]);

function legacyChanges(changes: LineChange[]) {
  const side = ({ startLineNumber: start, endLineNumberExclusive: end }: LineSpan) =>
    start === end ? [start - 1, 0] : [start, end - 1];
  return changes.map((change) => {
    const [originalStartLineNumber, originalEndLineNumber] = side(change.original);
    const [modifiedStartLineNumber, modifiedEndLineNumber] = side(change.modified);
    return {
      originalStartLineNumber,
      originalEndLineNumber,
      modifiedStartLineNumber,
      modifiedEndLineNumber,
    };
  });
}
function updateEditors({ panes, active }: { panes: PaneItem[][]; active: number }) {
  const previous = liveEditors;
  if (!previous) liveGroups.all = [];
  const groups = liveGroups.all;
  const next = new Map<number, TabState>(),
    visible: Editor[] = [],
    pending: (() => void)[] = [];
  const tabs = changesFor<Tab>(),
    changes = changesFor<Group>();
  for (const [index, items] of panes.entries()) {
    let group = groups[index];
    if (!group) {
      group = groups[index] = { viewColumn: index + 1, tabs: [] };
      changes.opened.push(group);
    }
    const before = group.tabs;
    group.tabs = [];
    for (const item of items) {
      const old = liveTabs.get(item.id);
      const tab = old?.tab ?? {
        group,
        label: item.label,
        isActive: item.active,
        isDirty: item.dirty,
        isPreview: item.preview,
        isPinned: false,
        input: undefined,
      };
      const flags = JSON.stringify([
        index,
        group.tabs.length,
        item.label,
        item.uri,
        item.viewType,
        item.webviewType,
        item.terminal,
        item.active,
        item.dirty,
        item.preview,
      ]);
      if (!old) tabs.opened.push(tab);
      else if (old.flags !== flags) tabs.changed.push(tab);
      if (item.terminal) {
        if (!(tab.input instanceof TabInputTerminal)) tab.input = new TabInputTerminal();
      } else if (item.webviewType) {
        if (!(tab.input instanceof TabInputWebview) || tab.input.viewType !== item.webviewType)
          tab.input = new TabInputWebview(item.webviewType);
      } else if (
        tab.input instanceof TabInputTerminal ||
        tab.input?.uri?.toString() !== item.uri ||
        tab.input?.viewType !== item.viewType
      ) {
        const uri = item.uri && Uri.parse(item.uri, true);
        tab.input = !uri
          ? undefined
          : item.viewType
            ? new TabInputCustom(uri, item.viewType)
            : new TabInputText(uri);
      }
      Object.assign(tab, {
        label: item.label,
        group,
        isActive: item.active,
        isDirty: item.dirty,
        isPreview: item.preview,
        isPinned: false,
      });
      group.tabs.push(tab);
      const state: TabState = { tab, flags };
      next.set(item.id, state);
      if (!item.selections || !item.uri) continue;
      const synced = languageSession?.documents.get(item.uri);
      const document = item.snapshot
        ? documentFromSnapshot(
            item.snapshot,
            synced ??
              (old?.editor?.document.uri.toString() === item.uri ? old.editor.document : undefined),
          )
        : old?.editor?.document;
      if (!document || (!old?.editor && !item.snapshot)) continue;
      document.isDirty = item.dirty;
      const editor = (state.editor =
        old?.editor?.document === document ? old.editor : managedEditor(document, item.snapshot!));
      const column = index + 1;
      if (editor.viewColumn !== column && old?.editor)
        pending.push(() => editorEvents.column.fire({ textEditor: editor, viewColumn: column }));
      editor.viewColumn = column;
      state.diff = JSON.stringify([item.diff, item.revision]);
      if (state.diff !== old?.diff && (item.diff || editor.diffInformation)) {
        editor.diffInformation = item.diff
          ? [
              {
                ...item.diff,
                original: Uri.parse(item.diff.original, true),
                modified: Uri.parse(item.diff.modified, true),
                documentVersion: document.version,
              },
            ]
          : undefined;
        pending.push(() =>
          editorEvents.diff.fire({ textEditor: editor, diffInformation: editor.diffInformation }),
        );
      }
      state.options = JSON.stringify(item.options);
      optionSnapshots.set(editor, item.options);
      if (old?.editor === editor && old.options !== state.options)
        pending.push(() =>
          editorEvents.options.fire({ textEditor: editor, options: { ...item.options } }),
        );
      state.selection = JSON.stringify(item.selections);
      state.ranges = JSON.stringify(item.ranges);
      if (state.selection !== old?.selection || editor !== old?.editor) {
        const selections = item.selections.map(
          (s) => new Selection(asPoint(s.anchor), asPoint(s.active)),
        );
        editorSelections.set(editor, selections);
        pending.push(() =>
          editorEvents.selection.fire({ textEditor: editor, selections, kind: undefined }),
        );
      }
      if (state.ranges !== old?.ranges || editor !== old?.editor) {
        const visibleRanges = (editor.visibleRanges = (item.ranges ?? []).map(
          (r) => new Range(asPoint(r.start), asPoint(r.end)),
        ));
        pending.push(() => editorEvents.ranges.fire({ textEditor: editor, visibleRanges }));
      }
      visible.push(editor);
    }
    const selected = group.tabs.find((t) => t.isActive);
    if (
      !changes.opened.includes(group) &&
      (group.activeTab !== selected ||
        group.isActive !== (index === active) ||
        !sameItems(before, group.tabs))
    )
      changes.changed.push(group);
    group.activeTab = selected;
    group.isActive = index === active;
  }
  for (const [id, old] of liveTabs) if (!next.has(id)) tabs.closed.push(old.tab);
  for (const old of liveTabs.values()) {
    const editor = old.editor;
    if (editor?.diffInformation && !visible.includes(editor)) {
      editor.diffInformation = undefined;
      pending.push(() =>
        editorEvents.diff.fire({ textEditor: editor, diffInformation: undefined }),
      );
    }
  }
  liveTabs = next;
  // Hidden tabs and duplicate editors still own the same document.
  const previousDocuments = tabDocuments;
  tabDocuments = new Set(
    [...next.values()]
      .map(({ tab }) => tab.input?.uri?.toString())
      .filter((uri): uri is string => !!uri),
  );
  for (const key of previousDocuments) if (!tabDocuments.has(key)) closeManagedDocument(key);
  liveGroups.activeTabGroup = groups[active];
  liveEditors = { visible, active: visible.find((e) => e.viewColumn === active + 1) };
  if (changes.opened.length || changes.changed.length) editorEvents.groups.fire(changes);
  if (tabs.opened.length || tabs.closed.length || tabs.changed.length) editorEvents.tabs.fire(tabs);
  if (!sameItems(previous?.visible ?? [], visible))
    (languageSession?.visibleEditorsChanged ?? editorEvents.visible).fire(visible);
  if (previous?.active !== liveEditors.active)
    (languageSession?.active ?? editorEvents.active).fire(liveEditors.active);
  for (const emit of pending) emit();
  publishTransfers();
  if (!languageSession) publishCommandProviders();
  if (languageSession || commandProviders.size || interactions.size) refreshInteractions();
}

const decorationTypes = new Map();
let nextDecoration = 0;
function createTextEditorDecorationType(options: vscode.DecorationRenderOptions = {}) {
  const key = `dotdir-decoration-${++nextDecoration}`;
  decorationTypes.set(key, options);
  return {
    key,
    dispose() {
      if (decorationTypes.delete(key)) windowEvent({ kind: "decorations", key });
    },
  };
}
function setDecorations(
  this: EditorRef,
  type: vscode.TextEditorDecorationType,
  entries: readonly vscode.Range[] | readonly vscode.DecorationOptions[],
) {
  const key = type.key,
    style = decorationTypes.get(key);
  if (!style) return;
  const ranges = entries.map((entry) => ({
    range: "range" in entry ? entry.range : entry,
    renderOptions: "renderOptions" in entry ? entry.renderOptions : undefined,
    hover: [("hoverMessage" in entry ? entry.hoverMessage : undefined) ?? []]
      .flat()
      .map((m) => (typeof m === "string" ? m : m.value))
      .join("\n\n"),
  }));
  windowEvent({
    kind: "decorations",
    key,
    uri: this.document.uri.toString(),
    data: {
      style,
      ranges,
      version: this.document.version,
      revision: documentRevisions.get(this.document),
    },
  });
}

export {
  TabInputCustom,
  TabInputNotebook,
  TabInputTerminal,
  TabInputText,
  TabInputTextDiff,
  TabInputWebview,
  asPoint,
  commandContentProviders,
  createTextEditorDecorationType,
  documentClosed,
  documentFromSnapshot,
  documentOpened,
  documentRevisions,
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
  revealRange,
  setDecorations,
  setEditorOptions,
  setTextDocumentLanguage,
  snippetVariables,
  transcode,
  updateEditors,
};
