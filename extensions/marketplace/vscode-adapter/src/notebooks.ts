import {
  closeRenderers,
  createRendererMessaging,
  rendererFor,
  renderCell,
  refreshRenderers,
} from "./notebook_renderers";
import type * as vscode from "vscode";
import { basename } from "node:path";
import { randomUUID } from "node:crypto";
import { Disposable, EventEmitter, commandLog, runOwned } from "./events";
import { api, Uri, TextDocument, changeLineEndings } from "./vscode_host";
import { windowRequest } from "./extension_commands";
import { CancellationTokenSource } from "./vscode_prompts";
import {
  NotebookCellData,
  NotebookCellOutput,
  NotebookRange,
  NotebookData,
  NotebookEdit,
} from "./notebook_data";

type Metadata = Record<string, unknown>;
type Serializer = {
  provider: vscode.NotebookSerializer;
  owner?: string;
  options: vscode.NotebookDocumentContentOptions;
};
const serializers = new Map<string, Serializer>();
const documents = new Map<string, Book>();
const controllers = new Map<string, Controller>();
const opened = new EventEmitter<Book>(),
  bookClosed = new EventEmitter<Book>(),
  changed = new EventEmitter(),
  saved = new EventEmitter<Book>(),
  willSave = new EventEmitter();
const activeChanged = new EventEmitter<Editor | undefined>(),
  visibleChanged = new EventEmitter<Editor[]>(),
  selectionChanged = new EventEmitter(),
  rangeChanged = new EventEmitter();
let active: Editor | undefined;
const visible = () => [...documents.values()].flatMap((d) => (d.editor ? [d.editor] : []));
function trusted() {
  if (!api.workspace.isTrusted) throw Error("Notebooks require a trusted workspace");
}
function text(output: NotebookCellOutput) {
  const item =
    output.items.find((i) => i.mime === "text/plain") ??
    output.items.find(
      (i) =>
        i.mime.startsWith("text/") ||
        i.mime === "application/json" ||
        i.mime.startsWith("application/vnd.code.notebook."),
    );
  return item
    ? new TextDecoder().decode(item.data.subarray(0, 8192))
    : output.items.map((i) => `[${i.mime}, ${i.data.length} bytes]`).join(" ");
}

type StatusProvider = {
  type: string;
  provider: vscode.NotebookCellStatusBarItemProvider;
  owner?: string;
};
const statusProviders = new Set<StatusProvider>();
class Cell {
  status: { text: string; action?: string }[] = [];
  commands = new Map<string, () => Promise<unknown>>();
  statusRequest?: CancellationTokenSource;
  async updateStatus() {
    this.statusRequest?.cancel();
    this.statusRequest?.dispose();
    const request = (this.statusRequest = new CancellationTokenSource());
    const items: { text: string; action?: string; priority: number; alignment: number }[] = [];
    const commands = new Map<string, () => Promise<unknown>>();
    for (const entry of statusProviders) {
      if (entry.type !== this.notebook.notebookType || request.token.isCancellationRequested)
        continue;
      try {
        const result = await runOwned(entry.owner, () =>
          entry.provider.provideCellStatusBarItems(
            this as unknown as vscode.NotebookCell,
            request.token,
          ),
        );
        if (!result) continue;
        for (const i of Array.isArray(result) ? result : [result]) {
          const text = i.text.replace(/\p{Cc}/gu, " ").slice(0, 125);
          if (!text || items.length >= 12) continue;
          const cmd = i.command;
          const action = cmd ? randomUUID() : undefined;
          if (action && cmd)
            commands.set(action, async () =>
              runOwned(entry.owner, () =>
                typeof cmd === "string"
                  ? api.commands.executeCommand(cmd)
                  : api.commands.executeCommand(cmd.command, ...(cmd.arguments ?? [])),
              ),
            );
          items.push({ text, action, alignment: i.alignment, priority: i.priority ?? 0 });
        }
      } catch (e) {
        if (!request.token.isCancellationRequested) console.warn(e);
      }
    }
    if (request.token.isCancellationRequested || this.notebook.isClosed || this.document.isClosed)
      return;
    this.status = items
      .sort((a, b) => a.alignment - b.alignment || b.priority - a.priority)
      .map(({ text, action }) => ({ text, action }));
    this.commands = commands;
  }
  readonly document: TextDocument;
  readonly notebook: Book;
  kind: vscode.NotebookCellKind;
  metadata: Metadata;
  outputs: NotebookCellOutput[];
  executionSummary?: vscode.NotebookCellExecutionSummary;
  execution?: Execution;
  constructor(book: Book, data: NotebookCellData) {
    this.notebook = book;
    this.kind = data.kind;
    this.metadata = data.metadata ?? {};
    this.outputs = data.outputs ?? [];
    this.executionSummary = data.executionSummary;
    this.document = new TextDocument({
      text: data.value,
      languageId: data.languageId,
      version: 1,
      uri: Uri.from({
        scheme: "vscode-notebook-cell",
        path: book.uri.path,
        fragment: randomUUID(),
      }),
    });
  }
  get index() {
    return this.notebook.cells.indexOf(this);
  }
  edit(value: string) {
    this.document.update(value, this.document.version + 1);
    this.document.isDirty = true;
    this.notebook.change([{ cell: this, document: this.document }]);
  }
  data(options: vscode.NotebookDocumentContentOptions) {
    const data = new NotebookCellData(this.kind, this.document.getText(), this.document.languageId);
    data.metadata = filterMetadata(this.metadata, options.transientCellMetadata);
    data.outputs = options.transientOutputs ? [] : this.outputs;
    data.executionSummary = this.executionSummary;
    return data;
  }
}
function filterMetadata(data: Metadata, transient?: Record<string, boolean | undefined>) {
  return Object.fromEntries(Object.entries(data).filter(([key]) => !transient?.[key]));
}
class Book {
  readonly uri: vscode.Uri;
  readonly notebookType: string;
  readonly serializer: Serializer;
  readonly cells: Cell[];
  metadata: Metadata;
  version = 1;
  isDirty = false;
  isClosed = false;
  private baseline?: Buffer;
  private saving = false;
  editor?: Editor;
  controller?: Controller;
  constructor(
    uri: vscode.Uri,
    type: string,
    serializer: Serializer,
    data: NotebookData,
    bytes?: Uint8Array,
  ) {
    this.uri = uri;
    this.notebookType = type;
    this.serializer = serializer;
    this.metadata = data.metadata ?? {};
    this.cells = data.cells.map((c) => new Cell(this, c));
    if (bytes) this.baseline = Buffer.from(bytes);
  }
  get isUntitled() {
    return this.uri.scheme === "untitled";
  }
  get cellCount() {
    return this.cells.length;
  }
  cellAt(index: number) {
    if (!this.cells[index]) throw RangeError("Invalid notebook cell");
    return this.cells[index];
  }
  getCells(range?: NotebookRange) {
    return this.cells.slice(range?.start, range?.end);
  }
  change(
    cellChanges: unknown[],
    contentChanges: unknown[] = [],
    metadata?: Metadata,
    transient = false,
  ) {
    this.version++;
    if (!transient) this.isDirty = true;
    changed.fire({ notebook: this, cellChanges, contentChanges, metadata });
    this.refresh();
    if (this.editor && statusProviders.size) void this.refreshStatus();
  }
  private statusGeneration = 0;
  async refreshStatus() {
    const generation = ++this.statusGeneration;
    // Publish once per refresh, even if a provider returns items for every cell.
    // A slow provider must not block editing or execution.
    for (let i = 0; i < this.cells.length; i += 16) {
      await Promise.all(this.cells.slice(i, i + 16).map((cell) => cell.updateStatus()));
      if (this.isClosed || this.statusGeneration !== generation) return;
    }
    this.refresh();
  }
  async publish(show = false) {
    if (this.editor) refreshRenderers(this.editor);
    const controller = this.controller;
    let remaining = 4096;
    const notebook = {
      id: this.uri.toString(),
      version: this.version,
      label: basename(this.uri.path) || this.notebookType,
      dirty: this.isDirty,
      closed: this.isClosed,
      show,
      cells: this.isClosed
        ? []
        : this.cells.map((c) => {
            const status = c.status.slice(0, remaining);
            remaining -= status.length;
            return {
              text: c.document.getText(),
              language: c.document.languageId,
              output: c.outputs.map(text).join("\n").slice(-16000),
              running: !!c.execution,
              status,
              renderable: !!rendererFor(c.outputs),
              executable:
                c.kind === 2 &&
                !!controller &&
                (!controller.supportedLanguages ||
                  controller.supportedLanguages.includes(c.document.languageId)),
            };
          }),
    };
    await runOwned(this.serializer.owner, () =>
      windowRequest({ kind: "document", action: "notebook", notebook }),
    );
  }
  refresh() {
    if (this.editor && !this.isClosed) void this.publish().catch((e) => console.warn(e));
  }
  async save() {
    trusted();
    if (this.isClosed || this.isUntitled || this.saving || !this.baseline) return false;
    this.saving = true;
    const token = new CancellationTokenSource();
    try {
      const waits: PromiseLike<vscode.WorkspaceEdit>[] = [];
      willSave.fire({
        notebook: this,
        reason: 1,
        token: token.token,
        waitUntil: (value: PromiseLike<vscode.WorkspaceEdit>) => waits.push(value),
      });
      for (const edit of await Promise.all(waits))
        if (edit && !applyNotebookEdit(edit)) return false;
      const version = this.version;
      const { provider, options, owner } = this.serializer;
      const data = new NotebookData(this.cells.map((c) => c.data(options)));
      data.metadata = filterMetadata(this.metadata, options.transientDocumentMetadata);
      const bytes = await runOwned(owner, () => provider.serializeNotebook(data, token.token));
      if (!bytes || this.version !== version || this.isClosed) return false;
      const previous = await api.workspace.fs.readFile(this.uri);
      if (!this.baseline.equals(previous) || this.version !== version || this.isClosed)
        return false;
      trusted();
      await api.workspace.fs.writeFile(this.uri, bytes);
      this.baseline = Buffer.from(bytes);
      if (version === this.version) {
        this.isDirty = false;
        for (const cell of this.cells) cell.document.isDirty = false;
      }
      saved.fire(this);
      this.refresh();
      return true;
    } finally {
      this.saving = false;
      token.dispose();
    }
  }
  async close() {
    if (this.isDirty || this.isClosed || this.saving || this.cells.some((c) => c.execution))
      return false;
    this.isClosed = true;
    for (const cell of this.cells) {
      cell.statusRequest?.cancel();
      cell.statusRequest?.dispose();
      cell.document.isClosed = true;
    }
    documents.delete(this.uri.toString());
    this.select(undefined);
    if (active === this.editor) {
      active = undefined;
      activeChanged.fire(undefined);
    }
    if (this.editor) closeRenderers(this.editor);
    this.editor = undefined;
    visibleChanged.fire(visible());
    bookClosed.fire(this);
    await this.publish();
    return true;
  }
  select(controller?: Controller) {
    if (this.controller === controller) return;
    this.controller?.selection.fire({ notebook: this, selected: false });
    this.controller = controller;
    controller?.selection.fire({ notebook: this, selected: true });
    this.refresh();
  }
}
export class Editor {
  readonly notebook: Book;
  readonly viewColumn?: number;
  private ranges: NotebookRange[];
  visibleRanges: NotebookRange[];
  constructor(book: Book, options?: vscode.NotebookDocumentShowOptions) {
    this.notebook = book;
    this.viewColumn = options?.viewColumn;
    this.ranges = [...(options?.selections ?? [new NotebookRange(0, Math.min(1, book.cellCount))])];
    this.visibleRanges = [new NotebookRange(0, book.cellCount)];
  }
  get selection() {
    return this.ranges[0];
  }
  set selection(range: NotebookRange) {
    this.selections = [range];
  }
  get selections() {
    return this.ranges;
  }
  set selections(ranges: NotebookRange[]) {
    this.ranges = ranges;
    selectionChanged.fire({ notebookEditor: this, selections: ranges });
  }
  revealRange(range: NotebookRange) {
    this.visibleRanges = [range];
    rangeChanged.fire({ notebookEditor: this, visibleRanges: this.visibleRanges });
  }
}
async function openNotebookDocument(value: string | vscode.Uri, data = new NotebookData([])) {
  trusted();
  const uri =
    typeof value === "string"
      ? Uri.from({ scheme: "untitled", path: `Notebook-${randomUUID()}` })
      : value;
  const existing = documents.get(uri.toString());
  if (existing) return existing;
  const type = typeof value === "string" ? value : chooseType(uri);
  const serializer = serializers.get(type);
  if (!serializer) throw Error(`No serializer for ${type}`);
  const bytes = typeof value === "string" ? undefined : await api.workspace.fs.readFile(uri);
  if (bytes) {
    const t = new CancellationTokenSource();
    try {
      const parsed = await runOwned(serializer.owner, () =>
        serializer.provider.deserializeNotebook(Uint8Array.from(bytes), t.token),
      );
      if (!parsed) throw Error("No notebook data");
      data = parsed;
    } finally {
      t.dispose();
    }
  }
  trusted();
  const concurrent = documents.get(uri.toString());
  if (concurrent) return concurrent;
  const book = new Book(uri, type, serializer, data, bytes);
  documents.set(uri.toString(), book);
  opened.fire(book);
  return book;
}
function chooseType(uri: vscode.Uri) {
  for (const [type, serializer] of serializers) {
    const extension = serializer.owner ? api.extensions.getExtension(serializer.owner) : undefined;
    const declarations = extension?.packageJSON?.contributes?.notebooks as
      | { type: string; selector?: { filenamePattern?: string }[] }[]
      | undefined;
    if (
      declarations?.some(
        (n) =>
          n.type === type &&
          n.selector?.some(
            (s) =>
              s.filenamePattern?.startsWith("*.") && uri.path.endsWith(s.filenamePattern.slice(1)),
          ),
      )
    )
      return type;
  }
  if (serializers.size === 1) return [...serializers.keys()][0];
  throw Error("No matching notebook serializer");
}
async function showNotebookDocument(book: Book, options?: vscode.NotebookDocumentShowOptions) {
  trusted();
  if (book.isClosed) throw Error("Notebook closed");
  const editor = book.editor ?? new Editor(book, options);
  if (!book.controller)
    book.select([...controllers.values()].find((c) => c.notebookType === book.notebookType));
  await book.publish(true);
  if (!book.editor) {
    book.editor = editor;
    if (statusProviders.size) void book.refreshStatus();
    visibleChanged.fire(visible());
  }
  if (!options?.preserveFocus && active !== editor) {
    active = editor;
    activeChanged.fire(editor);
  }
  return editor;
}

class Execution {
  readonly cell: Cell;
  readonly source = new CancellationTokenSource();
  readonly token = this.source.token;
  executionOrder?: number;
  startTime?: number;
  constructor(cell: Cell) {
    if (cell.execution) throw Error("Cell is running");
    this.cell = cell;
    cell.execution = this;
    if (cell.notebook.editor) void cell.notebook.publish(true).catch((e) => console.warn(e));
  }
  start(time?: number) {
    this.startTime = time;
  }
  end(success?: boolean, time?: number) {
    const cell = this.cell;
    if (cell.execution !== this) return;
    cell.execution = undefined;
    this.source.dispose();
    cell.executionSummary = {
      executionOrder: this.executionOrder,
      success,
      timing:
        this.startTime !== undefined && time !== undefined
          ? { startTime: this.startTime, endTime: time }
          : undefined,
    };
    cell.notebook.change(
      [{ cell, executionSummary: cell.executionSummary }],
      [],
      undefined,
      cell.notebook.serializer.options.transientOutputs,
    );
  }
  async replaceOutput(value: NotebookCellOutput | NotebookCellOutput[], cell = this.cell) {
    if (this.cell.execution !== this || cell.notebook !== this.cell.notebook)
      throw Error("Invalid cell execution");
    cell.outputs = Array.isArray(value) ? [...value] : [value];
    cell.notebook.change(
      [{ cell, outputs: cell.outputs }],
      [],
      undefined,
      cell.notebook.serializer.options.transientOutputs,
    );
  }
  clearOutput(cell = this.cell) {
    return this.replaceOutput([], cell);
  }
  appendOutput(value: NotebookCellOutput | NotebookCellOutput[], cell = this.cell) {
    return this.replaceOutput(cell.outputs.concat(value), cell);
  }
  async replaceOutputItems(
    value: vscode.NotebookCellOutputItem | vscode.NotebookCellOutputItem[],
    output: NotebookCellOutput,
  ) {
    const cell = this.cell.notebook.cells.find((c) => c.outputs.includes(output));
    if (!cell || this.cell.execution !== this) throw Error("Unknown output");
    output.items = Array.isArray(value) ? [...value] : [value];
    await this.replaceOutput(cell.outputs, cell);
  }
  appendOutputItems(
    value: vscode.NotebookCellOutputItem | vscode.NotebookCellOutputItem[],
    output: NotebookCellOutput,
  ) {
    return this.replaceOutputItems(output.items.concat(value), output);
  }
}
type Handler = (cells: Cell[], book: Book, controller: Controller) => void | PromiseLike<void>;
class Controller {
  readonly id: string;
  readonly notebookType: string;
  label: string;
  readonly owner = commandLog.getStore();
  supportedLanguages?: string[];
  readonly selection = new EventEmitter();
  readonly onDidChangeSelectedNotebooks = this.selection.event;
  executeHandler: Handler;
  interruptHandler?: (book: Book) => void | PromiseLike<void>;
  constructor(id: string, type: string, label: string, handler: Handler) {
    this.id = id;
    this.notebookType = type;
    this.label = label;
    this.executeHandler = handler;
  }
  createNotebookCellExecution(cell: Cell) {
    trusted();
    if (cell.notebook.controller !== this) throw Error("Controller not selected");
    return new Execution(cell);
  }
  updateNotebookAffinity(book: Book, affinity: number) {
    if (affinity === 2 && book.notebookType === this.notebookType) book.select(this);
  }
  dispose() {
    if (controllers.get(this.id) !== this) return;
    controllers.delete(this.id);
    for (const book of documents.values())
      if (book.controller === this) {
        for (const c of book.cells) {
          c.execution?.source.cancel();
          c.execution?.end(false);
        }
        book.select(undefined);
      }
    this.selection.dispose();
  }
}
export async function notebookAction(e: {
  notebook: string;
  index?: number;
  version: number;
  text?: string;
  action: string;
}) {
  const book = documents.get(e.notebook);
  if (!book) return;
  trusted();
  if (e.version !== book.version && e.action !== "cancel") throw Error("Notebook version changed");
  if (e.action === "close") return book.close();
  if (e.action === "save") {
    if (!(await book.save())) throw Error("Notebook changed or cannot be saved");
    await book.publish(true);
    return;
  }
  const cell = book.cellAt(e.index ?? -1);
  if (e.action === "render" && book.editor) return renderCell(book.editor, cell);
  if (e.action.startsWith("status:")) {
    const run = cell.commands.get(e.action.slice(7));
    if (!run) throw Error("Stale status command");
    await run();
    return;
  }
  if (e.action === "edit" && typeof e.text === "string") cell.edit(e.text);
  const c = book.controller;
  if (c && e.action === "cancel") {
    const execution = cell.execution;
    execution?.source.cancel();
    try {
      await runOwned(c.owner, () => c.interruptHandler?.(book));
    } finally {
      execution?.end(undefined);
    }
  }
  if (c && e.action === "run" && !cell.execution && cell.kind === 2) {
    try {
      await runOwned(c.owner, () => c.executeHandler([cell], book, c));
    } catch (err) {
      book.cellAt(cell.index).execution?.end(false);
      throw err;
    }
  }
  await book.publish(true);
}

type Edit = { entries(): [vscode.Uri, readonly unknown[]][]; operations?: unknown[] };
export function applyNotebookEdit(edit: Edit): boolean | undefined {
  if (!documents.size || typeof edit?.entries !== "function") return undefined;
  const entries = edit.entries();
  const cells = new Map<string, Cell>();
  for (const book of documents.values())
    for (const cell of book.cells) cells.set(cell.document.uri.toString(), cell);
  if (!entries.some(([uri]) => cells.has(uri.toString()) || documents.has(uri.toString())))
    return undefined;
  // Do not partially apply a mixed filesystem and notebook transaction.
  if (
    entries.length !== 1 ||
    edit.operations?.some((op) => !op || typeof op !== "object" || !("text" in op))
  )
    return false;
  const [uri, changes] = entries[0];
  const cell = cells.get(uri.toString());
  if (cell) {
    const doc = cell.document;
    const eol = changeLineEndings(doc, changes as vscode.TextEdit[]);
    if (eol) {
      cell.edit(eol.newText);
      return true;
    }
    let text = doc.getText(),
      limit = text.length;
    const edits = changes.map((value) => {
      const e = value as vscode.TextEdit;
      if (!e.range || typeof e.newText !== "string") return undefined;
      return {
        start: doc.offsetAt(e.range.start),
        end: doc.offsetAt(e.range.end),
        text: e.newText,
      };
    });
    if (edits.some((e) => !e)) return false;
    for (const e of edits.filter((e) => !!e).sort((a, b) => b.start - a.start)) {
      if (e.end > limit || e.end < e.start) return false;
      text = text.slice(0, e.start) + e.text + text.slice(e.end);
      limit = e.start;
    }
    cell.edit(text);
    return true;
  }
  const book = documents.get(uri.toString());
  if (!book || book.cells.some((c) => c.execution)) return false;
  const original = [...book.cells];
  const staged = [...original];
  const contentChanges: unknown[] = [],
    cellChanges: unknown[] = [];
  const metadata = new Map<Cell, Metadata>();
  let bookMetadata: Metadata | undefined;
  for (const e of changes) {
    if (!(e instanceof NotebookEdit) || e.range.end > staged.length) return false;
    if (e.newNotebookMetadata) {
      bookMetadata = e.newNotebookMetadata;
      continue;
    }
    if (e.newCellMetadata) {
      const target = staged[e.range.start];
      if (!target) return false;
      metadata.set(target, e.newCellMetadata);
      continue;
    }
    const addedCells = e.newCells.map((data) => new Cell(book, data));
    const removedCells = staged.splice(e.range.start, e.range.end - e.range.start, ...addedCells);
    contentChanges.push({ range: e.range, addedCells, removedCells });
  }
  for (const [cell, data] of metadata) {
    cell.metadata = data;
    cellChanges.push({ cell, metadata: data });
  }
  for (const cell of original) if (!staged.includes(cell)) cell.document.isClosed = true;
  book.cells.splice(0, book.cells.length, ...staged);
  if (bookMetadata) book.metadata = bookMetadata;
  book.change(cellChanges, contentChanges, bookMetadata);
  return true;
}

export const notebookWorkspace = {
  openNotebookDocument,
  registerNotebookSerializer(
    type: string,
    provider: vscode.NotebookSerializer,
    options: vscode.NotebookDocumentContentOptions = {},
  ) {
    if (serializers.has(type)) throw Error(`Notebook serializer already registered: ${type}`);
    const entry = { provider, options, owner: commandLog.getStore() };
    serializers.set(type, entry);
    return new Disposable(() => {
      if (serializers.get(type) === entry) serializers.delete(type);
    });
  },
  onDidOpenNotebookDocument: opened.event,
  onDidCloseNotebookDocument: bookClosed.event,
  onDidChangeNotebookDocument: changed.event,
  onWillSaveNotebookDocument: willSave.event,
  onDidSaveNotebookDocument: saved.event,
};
export const notebooks = {
  createRendererMessaging,
  registerNotebookCellStatusBarItemProvider(
    type: string,
    provider: vscode.NotebookCellStatusBarItemProvider,
  ) {
    const entry = { type, provider, owner: commandLog.getStore() };
    statusProviders.add(entry);
    const refresh = () => {
      for (const b of documents.values())
        if (b.editor && b.notebookType === type) void b.refreshStatus();
    };
    const sub = provider.onDidChangeCellStatusBarItems?.(refresh);
    refresh();
    return new Disposable(() => {
      sub?.dispose();
      if (statusProviders.delete(entry)) refresh();
    });
  },
  createNotebookController(id: string, type: string, label: string, handler: Handler = () => {}) {
    if (controllers.has(id)) throw Error(`Notebook controller already registered: ${id}`);
    const c = new Controller(id, type, label, handler);
    controllers.set(id, c);
    for (const book of documents.values())
      if (book.notebookType === type && !book.controller) book.select(c);
    return c;
  },
};
export const notebookWindow = {
  showNotebookDocument,
  onDidChangeActiveNotebookEditor: activeChanged.event,
  onDidChangeVisibleNotebookEditors: visibleChanged.event,
  onDidChangeNotebookEditorSelection: selectionChanged.event,
  onDidChangeNotebookEditorVisibleRanges: rangeChanged.event,
};
export function notebookDocuments() {
  return [...documents.values()];
}
export function activeNotebookEditor() {
  return active;
}
export { visible as visibleNotebookEditors };
