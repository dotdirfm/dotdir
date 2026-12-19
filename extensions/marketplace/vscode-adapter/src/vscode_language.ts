import { valueProviders } from "./debug_values";
import { applyNotebookEdit } from "./notebooks";
import { basename, posix } from "node:path";
import type * as vscode from "vscode";
import { commandProviders } from "./command_providers";
import { Disposable, EventEmitter } from "./events";
import { changeReason, enumValues, publishCommandCatalog } from "./extension_commands";
import {
  TabInputText,
  asPoint,
  createTextEditorDecorationType,
  documentRevisions,
  editorEvents,
  editorOptions,
  getLanguages,
  insertSnippet,
  knownTextDocuments,
  liveEditors,
  liveGroups,
  managedOpenTextDocument,
  managedShowTextDocument,
  writableSelections,
  revealRange,
  setDecorations,
  setEditorOptions,
  setTextDocumentLanguage,
} from "./extension_documents";
import { transferLanguages } from "./extension_transfers";
import {
  createDiagnosticCollection,
  createLanguageStatusItem,
  diagnosticChanges,
  getDiagnostics,
  ownDiagnostics,
  receiveServiceFrame,
  servicePayload,
  windowEvent,
} from "./extension_window";
import { browseHierarchy, hierarchyDirections } from "./hierarchy";
import { Position, Range, Selection } from "./positions";
import type { LanguageParams } from "./protocol";
import { documentScore } from "./provider_commands";
import {
  changedWorkspaceSettings,
  configurationUpdate,
  getConfiguration,
  isDeepStrictEqual,
} from "./vscode_configuration";
import { receiveFilesystem } from "./vscode_fs";
import {
  TextDocument,
  Uri,
  WorkspaceEdit,
  api,
  applyBackgroundText,
  collectEditorEdits,
  collectSaveEdits,
  deliverCallback,
  desktopCommandArguments,
  errorDetails,
  extensionStorageContext,
  languageSession,
  messageContext,
  messageReplies,
  progressTasks,
  protocol,
  restorePanel,
  updateEnvironment,
  willSave,
  withProgress,
  workspaceBaseline,
  workspaceFiles,
} from "./vscode_host";
import { CancellationTokenSource, showQuickPick, visibleQuickInput } from "./vscode_prompts";

class SemanticTokensLegend {
  declare tokenTypes: string[];
  declare tokenModifiers: string[];

  constructor(tokenTypes: string[], tokenModifiers: string[] = []) {
    Object.assign(this, { tokenTypes, tokenModifiers });
  }
}

class SemanticTokens {
  declare data: Uint32Array;
  declare resultId: string | undefined;

  constructor(data: Uint32Array, resultId?: string) {
    Object.assign(this, { data, resultId });
  }
}

// Edit offsets refer to the original integer stream, including edits inside a token.
function patchSemanticTokens(
  base: ArrayLike<number>,
  edits: readonly vscode.SemanticTokensEdit[],
  legend: vscode.SemanticTokensLegend,
) {
  if (!Array.isArray(edits)) return null;
  const data = [];
  let cursor = 0;
  for (const { start, deleteCount, data: insert = [] } of [...edits].sort(
    (a, b) => a.start - b.start,
  )) {
    if (
      !Number.isSafeInteger(start) ||
      !Number.isSafeInteger(deleteCount) ||
      start < cursor ||
      deleteCount < 0 ||
      start + deleteCount > base.length
    )
      return null;
    while (cursor < start) data.push(base[cursor++]);
    for (const n of insert) {
      if (!Number.isInteger(n) || n < 0 || n > 0xffffffff) return null;
      data.push(n);
    }
    cursor += deleteCount;
  }
  while (cursor < base.length) data.push(base[cursor++]);
  if (data.length % 5) return null;
  for (let i = 0; i < data.length; i += 5) {
    if (!data[i + 2] || data[i + 3] >= legend.tokenTypes.length) return null;
  }
  return data;
}

type NumericToken = [
  line: number,
  character: number,
  length: number,
  type: number,
  modifiers?: number,
];
type NamedToken = [range: vscode.Range, type: string, modifiers?: string[]];

function isNumericToken(args: NumericToken | NamedToken): args is NumericToken {
  return typeof args[0] === "number";
}

class SemanticTokensBuilder {
  readonly legend?: vscode.SemanticTokensLegend;
  readonly tokens: number[][] = [];

  constructor(legend?: vscode.SemanticTokensLegend) {
    this.legend = legend;
  }

  push(...args: NumericToken | NamedToken) {
    if (isNumericToken(args)) {
      const [line, character, length, type, modifiers = 0] = args;
      this.tokens.push([line, character, length, type, modifiers]);
      return;
    }
    const [range, name, names = []] = args;
    const type = this.legend?.tokenTypes.indexOf(name) ?? -1;
    if (!this.legend || type < 0 || !range.isSingleLine)
      throw new Error("Invalid semantic token type or range");
    let modifiers = 0;
    for (const modifier of names) {
      const index = this.legend.tokenModifiers.indexOf(modifier);
      if (index < 0 || index >= 32) throw new Error(`Invalid semantic token modifier: ${modifier}`);
      modifiers |= 1 << index;
    }
    this.tokens.push([
      range.start.line,
      range.start.character,
      range.end.character - range.start.character,
      type,
      modifiers,
    ]);
  }

  build(resultId?: string) {
    const data = new Uint32Array(this.tokens.length * 5);
    let lastLine = 0,
      lastCharacter = 0,
      index = 0;
    for (const [line, character, length, type, modifiers] of this.tokens.sort(
      (a, b) => a[0] - b[0] || a[1] - b[1],
    )) {
      data.set(
        [
          line - lastLine,
          line === lastLine ? character - lastCharacter : character,
          length,
          type,
          modifiers,
        ],
        index,
      );
      lastLine = line;
      lastCharacter = character;
      index += 5;
    }
    return new SemanticTokens(data, resultId);
  }
}

const providerKinds = new Map([
  ["textDocument/hover", ["Hover", "provideHover"]],
  ["textDocument/completion", ["CompletionItem", "provideCompletionItems"]],
  ["textDocument/definition", ["Definition", "provideDefinition"]],
]);

const navigationProviders = {
  "textDocument/implementation": ["Implementation", "provideImplementation"],
  "textDocument/declaration": ["Declaration", "provideDeclaration"],
  "textDocument/typeDefinition": ["TypeDefinition", "provideTypeDefinition"],
};

function editingPattern(value: unknown) {
  if (!(value instanceof RegExp)) return value;
  const flags = value.flags.replace(/[^ims]/g, "");
  return (flags ? `(?${flags})` : "") + value.source;
}

function documentMatches(
  selector: vscode.DocumentSelector | undefined,
  document: vscode.TextDocument,
) {
  return documentScore(selector, document) > 0;
}

// Keep background provider work tied to the visible document and its revision.
type InteractionProviders = {
  Color: vscode.DocumentColorProvider;
  DocumentLink: vscode.DocumentLinkProvider;
  FoldingRange: vscode.FoldingRangeProvider;
  DocumentHighlight: vscode.DocumentHighlightProvider;
};
const interactionMethods = {
  Color: ["provideDocumentColors", "provideColorPresentations"],
  DocumentLink: ["provideDocumentLinks"],
  FoldingRange: ["provideFoldingRanges"],
  DocumentHighlight: ["provideDocumentHighlights"],
} satisfies { [K in keyof InteractionProviders]: (keyof InteractionProviders[K])[] };
type Interaction = {
  key: string;
  editor: Pick<vscode.TextEditor, "setDecorations">;
  colors: vscode.TextEditorDecorationType[];
  links: { p: vscode.DocumentLinkProvider; link: vscode.DocumentLink }[];
  source: CancellationTokenSource;
  cursor?: CancellationTokenSource;
  position?: vscode.Position;
};
const interactions = new Map<string, Interaction>();
let highlightStyle: vscode.TextEditorDecorationType;
let linkStyle: vscode.TextEditorDecorationType;
function matchingProviders<K extends keyof InteractionProviders>(
  kind: K,
  doc: vscode.TextDocument,
): InteractionProviders[K][] {
  const valid = (provider: unknown): provider is InteractionProviders[K] =>
    provider != null &&
    interactionMethods[kind].every(
      (method) => typeof Reflect.get(Object(provider), method) === "function",
    );
  if (!languageSession)
    return [...commandProviders.values()]
      .filter((p) => p.kind === kind && documentMatches(p.selector, doc))
      .map((p) => p.interactions)
      .filter(valid);
  return [...(languageSession.providers.get(kind) ?? [])]
    .filter((p) => documentMatches(p.selector, doc))
    .map((p) => p.provider)
    .filter(valid);
}
function paintColors(state: Interaction, entries: vscode.ColorInformation[]) {
  const groups = new Map<string, { color: vscode.Color; ranges: vscode.DecorationOptions[] }>();
  for (const { range, color } of entries) {
    const channels = [color.red, color.green, color.blue, color.alpha];
    if (!channels.every((n) => Number.isFinite(n) && n >= 0 && n <= 1)) continue;
    const hex = `#${channels
      .map((n) =>
        Math.round(n * 255)
          .toString(16)
          .padStart(2, "0"),
      )
      .join("")}`;
    if (!groups.has(hex)) groups.set(hex, { color, ranges: [] });
    groups.get(hex)!.ranges.push({ range, hoverMessage: hex });
  }
  for (const [backgroundColor, { color, ranges }] of groups) {
    const light = color.red * 0.299 + color.green * 0.587 + color.blue * 0.114 > 0.5;
    const style = createTextEditorDecorationType({
      backgroundColor,
      color: color.alpha > 0.6 ? (light ? "#000000" : "#ffffff") : undefined,
    });
    state.colors.push(style);
    state.editor.setDecorations(style, ranges);
  }
}

async function chooseColor(
  editor: Pick<vscode.TextEditor, "document"> & {
    edit(
      callback: (builder: Pick<vscode.TextEditorEdit, "replace" | "insert" | "delete">) => void,
    ): Thenable<boolean>;
    selection: Pick<vscode.Selection, "active">;
  },
  token: vscode.CancellationToken,
) {
  const doc = editor.document,
    version = doc.version,
    position = editor.selection.active;
  const current = (p: vscode.DocumentColorProvider) =>
    !token.isCancellationRequested &&
    doc.version === version &&
    matchingProviders("Color", doc).includes(p);
  const choices = [];
  for (const p of matchingProviders("Color", doc)) {
    const colors = await p.provideDocumentColors(doc, token);
    if (!current(p)) continue;
    for (const { range, color } of colors ?? []) {
      if (!range.contains(position)) continue;
      const formats = await p.provideColorPresentations(color, { document: doc, range }, token);
      if (!current(p)) break;
      for (const format of formats ?? []) choices.push({ label: format.label, format, range, p });
    }
  }
  if (token.isCancellationRequested) return;
  if (!choices.length) {
    const result = { type: "status", message: "No color presentations at the cursor" };
    if (languageSession?.commandRequest) languageSession.commandRequest.result = result;
    return result;
  }
  const choice = await showQuickPick(
    choices,
    { placeHolder: "Select a color presentation" },
    token,
  );
  if (!choice || !current(choice.p)) return;
  const { format, range } = choice;
  const primary = format.textEdit ?? { range, newText: format.label };
  await editor.edit((builder) => {
    for (const edit of [primary, ...(format.additionalTextEdits ?? [])])
      builder.replace(edit.range, edit.newText);
  });
}

function refreshInteractions(force = false) {
  if (!liveEditors) return;
  highlightStyle ??= createTextEditorDecorationType({
    backgroundColor: { id: "editor.selectionBackground" },
  });
  linkStyle ??= createTextEditorDecorationType({
    textDecoration: "underline",
    color: { id: "textLink.foreground" },
  });
  const visible = new Set();
  for (const editor of liveEditors.visible) {
    const doc = editor.document,
      uri = doc.uri.toString();
    if (languageSession && languageSession.documents.get(uri) !== doc) continue;
    if (
      !interactions.has(uri) &&
      !(["Color", "DocumentLink", "DocumentHighlight", "FoldingRange"] as const).some(
        (kind) => matchingProviders(kind, doc).length,
      )
    )
      continue;
    visible.add(uri);
    const revision = documentRevisions.get(doc);
    const key = JSON.stringify([revision, doc.version]);
    let state: Interaction | undefined = interactions.get(uri);
    if (!state || force || state.key !== key) {
      state?.source.cancel();
      state?.cursor?.cancel();
      state?.colors.forEach((style) => style.dispose());
      state = { key, editor, colors: [], source: new CancellationTokenSource(), links: [] };
      interactions.set(uri, state);
      const active = state;
      const token = state.source.token;
      const run = async <K extends keyof InteractionProviders, T>(
        kind: K,
        provide: (p: InteractionProviders[K], token: vscode.CancellationToken) => Promise<T[]>,
        apply: (entries: T[]) => void,
      ) => {
        await new Promise((done) => setTimeout(done, 50));
        if (token.isCancellationRequested) return;
        const values = [];
        for (const provider of matchingProviders(kind, doc)) {
          if (token.isCancellationRequested) return;
          try {
            values.push(...(await provide(provider, token)));
          } catch (error) {
            if (!token.isCancellationRequested) console.error(error);
          }
        }
        if (!token.isCancellationRequested && doc.version === version) apply(values);
      };
      const version = doc.version;
      void run(
        "Color",
        async (p, t) => (await p.provideDocumentColors(doc, t)) ?? [],
        (entries) => paintColors(active, entries),
      );
      void run(
        "DocumentLink",
        async (p, t) => ((await p.provideDocumentLinks(doc, t)) ?? []).map((link) => ({ p, link })),
        (links) => {
          active.links = links;
          editor.setDecorations(
            linkStyle,
            links.map(({ link }) => ({
              range: link.range,
              hoverMessage: link.tooltip,
            })),
          );
        },
      );
      void run(
        "FoldingRange",
        async (p, t) => (await p.provideFoldingRanges(doc, {}, t)) ?? [],
        (ranges) => {
          windowEvent({
            kind: "folds",
            uri,
            revision,
            ranges: ranges.map((r) => [r.start, r.end]),
          });
        },
      );
    }
    const position = editor.selection.active;
    if (state.position?.isEqual(position)) continue;
    state.position = position;
    state.cursor?.cancel();
    const token = (state.cursor = new CancellationTokenSource()).token;
    const version = doc.version;
    setTimeout(async () => {
      if (token.isCancellationRequested) return;
      let hits: vscode.DocumentHighlight[] = [];
      for (const provider of matchingProviders("DocumentHighlight", doc)) {
        try {
          hits = (await provider.provideDocumentHighlights(doc, position, token)) ?? [];
        } catch (error) {
          if (!token.isCancellationRequested) console.error(error);
        }
        if (token.isCancellationRequested || hits.length) break;
      }
      if (!token.isCancellationRequested && doc.version === version)
        editor.setDecorations(
          highlightStyle,
          hits.map((h) => h.range),
        );
    }, 100);
  }
  for (const [uri, state] of interactions)
    if (!visible.has(uri)) {
      state.source.cancel();
      state.cursor?.cancel();
      state.colors.forEach((style) => style.dispose());
      state.editor.setDecorations(highlightStyle, []);
      state.editor.setDecorations(linkStyle, []);
      windowEvent({ kind: "folds", uri, ranges: [] });
      interactions.delete(uri);
    }
}

async function linkedDefinition(
  document: vscode.TextDocument,
  position: vscode.Position,
  token: vscode.CancellationToken,
) {
  const state = interactions.get(document.uri.toString());
  const version = document.version;
  if (!state) return;
  for (const { p, link } of state.links) {
    if (!makeRange(link.range).contains(position) || position.isEqual(link.range.end)) continue;
    const resolved = link.target ? link : ((await p.resolveDocumentLink?.(link, token)) ?? link);
    if (
      !resolved.target ||
      token.isCancellationRequested ||
      version !== document.version ||
      state.source.token.isCancellationRequested
    )
      return;
    const targetRange = new Range(0, 0, 0, 0);
    return [
      {
        originSelectionRange: link.range,
        targetUri: resolved.target.toString(),
        targetRange,
        targetSelectionRange: targetRange,
      },
    ];
  }
}

type Activation = import("./protocol.js").Activation;
type ActivateExtension = (
  request: Activation,
  context: ReturnType<typeof extensionStorageContext>,
) => Promise<void>;
type Point = import("./generated.js").Position;
type WireRange = { start: Point; end: Point };
export function isCommand(action: vscode.CodeAction | vscode.Command): action is vscode.Command {
  return typeof action.command === "string";
}
type ActionEntry = {
  registration: object;
  action:
    | vscode.CodeAction
    | (vscode.Command & { edit?: never; isPreferred?: never; kind?: never; disabled?: never });
  provider: vscode.CodeActionProvider;
  baseline: ReturnType<typeof workspaceBaseline>;
};
type SymbolRow = {
  name: string;
  container: string;
  uri: string;
  position?: vscode.Position;
  resolve?: number;
};
type Rename = { oldUri: vscode.Uri; newUri: vscode.Uri };
type WillFiles<T> = {
  files: T[];
  token: vscode.CancellationToken;
  waitUntil(value: unknown): void;
};
type LensEntry = {
  provider: vscode.CodeLensProvider;
  lens: vscode.CodeLens;
  pending?: Promise<void>;
};
type VirtualView = {
  id: number;
  uri: vscode.Uri;
  provider: vscode.TextDocumentContentProvider;
  open: boolean;
  dirty: boolean;
  loading?: boolean;
  document?: TextDocument;
};
type HostApi = Pick<typeof api, "commands" | "window" | "workspace"> & { languages: object };
type LanguageArgs = {
  [K in keyof LanguageParams]: [
    method: K,
    params: LanguageParams[K],
    token?: vscode.CancellationToken,
    activateExtension?: ActivateExtension,
  ];
}[keyof LanguageParams];
class LanguageSession {
  declare commands: HostApi["commands"];
  declare tabGroup: (typeof liveGroups.all)[number];
  declare configurationOverrides: Activation["configurationOverrides"];
  declare symbolSearchToken: vscode.CancellationToken | undefined;
  declare disconnected: boolean;
  declare commandRequest?: {
    id: number;
    token: vscode.CancellationToken;
    baseline: ReturnType<typeof workspaceBaseline>;
    document?: vscode.TextDocument;
    result?: unknown;
  };
  declare commandsQueued: boolean;
  declare activating: Promise<void> | undefined;
  declare activated: boolean;
  declare request: Activation;
  declare configuration: Activation["configuration"];
  declare editor?: ReturnType<LanguageSession["textEditor"]>;

  stopping: Promise<void> | undefined;
  deactivate: (() => Promise<void>) | undefined;
  registeredCommands: (() => string[]) | undefined;
  symbolsToResolve = new Map();
  nextSymbol = 0;
  lensGeneration = 0;
  lenses = new Map<string, { version: number; entries: Promise<LensEntry[]> }>();
  invalidateLenses() {
    this.lenses.clear();
    this.lensGeneration++;
  }

  // Keep provider objects and command arguments here. They can contain URIs,
  // methods or circular references that cannot round-trip through JSON.
  async visibleLenses(
    {
      textDocument: { uri },
      version,
      generation,
      rows,
    }: { textDocument: { uri: string }; version: number; generation: number; rows: number[] },
    token: vscode.CancellationToken,
  ) {
    const doc = this.documents.get(uri);
    if (!doc || doc.version !== version || generation !== this.lensGeneration) return [];
    let cache = this.lenses.get(uri);
    if (cache?.version !== version) {
      const providers = [...(this.providers.get("CodeLens") ?? [])].filter((p) =>
        documentMatches(p.selector, doc),
      );
      cache = {
        version,
        entries: Promise.all(
          providers.map(async ({ provider }) => {
            try {
              const lenses = await provider.provideCodeLenses(doc, token);
              return (lenses ?? [])
                .filter((lens: vscode.CodeLens) => lens?.range?.start)
                .map((lens: vscode.CodeLens) => ({ provider, lens }));
            } catch (error) {
              console.error(error);
              return [];
            }
          }),
        ).then((groups) => groups.flat()),
      };
      this.lenses.set(uri, cache);
    }
    const current = () =>
      this.lenses.get(uri) === cache && doc.version === version && !token.isCancellationRequested;
    const entries = await cache.entries;
    if (!current()) {
      if (this.lenses.get(uri) === cache) this.lenses.delete(uri);
      return [];
    }
    const visible = new Set(rows);
    const actions = await Promise.all(
      entries.map(async (entry, index) => {
        const line = entry.lens.range.start.line;
        if (!visible.has(line)) return;
        try {
          if (!entry.lens.command && entry.provider.resolveCodeLens) {
            entry.pending ??= Promise.resolve(entry.provider.resolveCodeLens(entry.lens, token))
              .then((lens) => {
                if (lens) entry.lens = lens;
              })
              .finally(() => {
                entry.pending = undefined;
              });
            await entry.pending;
          }
          const command = entry.lens.command;
          if (command?.title)
            return {
              line,
              title: command.title,
              tooltip: command.tooltip,
              clickable: !!command.command,
              index,
              version,
              generation,
            };
        } catch (error) {
          console.error(error);
        }
      }),
    );
    return current() ? actions.filter(Boolean) : [];
  }

  async runLens(
    doc: vscode.TextDocument,
    { version, generation, index }: { version: number; generation: number; index: number },
  ) {
    const uri = doc.uri.toString();
    const cache = this.lenses.get(uri);
    const command = (await cache?.entries)?.[index]?.lens.command;
    if (
      !command?.command ||
      this.lenses.get(uri) !== cache ||
      doc.version !== version ||
      cache?.version !== version ||
      this.lensGeneration !== generation
    )
      throw Error("This CodeLens is no longer available");
    await this.commands.executeCommand(command.command, ...(command.arguments ?? []));
  }

  inlayGeneration = 0;
  private nextHint = 0;
  private readonly hints = new Map<
    number,
    {
      document: vscode.TextDocument;
      version: number;
      generation: number;
      provider: vscode.InlayHintsProvider;
      hint: vscode.InlayHint;
      resolving?: Promise<void>;
    }
  >();

  private currentHint(id: number) {
    const item = this.hints.get(id);
    if (
      !item ||
      this.documents.get(item.document.uri.toString()) !== item.document ||
      item.document.version !== item.version ||
      this.inlayGeneration !== item.generation
    )
      throw Error("Stale inlay hint");
    return item;
  }

  private wireHint(id: number) {
    const { hint, provider } = this.currentHint(id);
    const tooltip = (value?: string | vscode.MarkdownString) =>
      typeof value === "string" ? value : value?.value;
    const range = (r: vscode.Range) => ({ start: r.start, end: r.end });
    return {
      position: hint.position,
      kind: hint.kind,
      paddingLeft: !!hint.paddingLeft,
      paddingRight: !!hint.paddingRight,
      tooltip: tooltip(hint.tooltip),
      textEdits: hint.textEdits?.map((edit) => ({
        range: range(edit.range),
        newText: edit.newText,
      })),
      data: { dotdirHint: id, canResolve: !!provider.resolveInlayHint },
      label:
        typeof hint.label === "string"
          ? hint.label
          : hint.label.map((part) => ({
              value: part.value,
              tooltip: tooltip(part.tooltip),
              location: part.location && {
                uri: part.location.uri.toString(),
                range: range(part.location.range),
              },
              // Keep opaque command arguments, including URIs and extension objects, in their originating host.
              command: part.command && { title: part.command.title, command: part.command.command },
            })),
    };
  }

  private async resolveHint(id: number, token: vscode.CancellationToken) {
    const item = this.currentHint(id);
    if (item.provider.resolveInlayHint) {
      item.resolving ??= Promise.resolve(item.provider.resolveInlayHint(item.hint, token))
        .then((hint) => {
          if (hint && !token.isCancellationRequested) item.hint = hint;
        })
        .catch((error) => {
          item.resolving = undefined;
          throw error;
        });
      await item.resolving;
    }
    return this.wireHint(id);
  }

  async runHint(document: vscode.TextDocument, id: number, part: number) {
    const item = this.currentHint(id);
    const label = item.hint.label;
    const command = typeof label === "string" ? undefined : label[part]?.command;
    if (item.document !== document || !command?.command) throw Error("Invalid inlay hint action");
    await this.commands.executeCommand(command.command, ...(command.arguments ?? []));
  }

  semanticGeneration = 0;
  semanticCache = new WeakMap<
    TextDocument,
    {
      provider: vscode.DocumentSemanticTokensProvider;
      generation: number;
      id: string;
      data: number[];
    }
  >();
  semanticRequests = new WeakMap<TextDocument, object>();
  signatures = new WeakMap<TextDocument, { help?: vscode.SignatureHelp | null }>();
  documents = new Map<string, TextDocument>();
  tabs = new Map<string, (typeof liveGroups.all)[number]["tabs"][number]>();
  providers = new Map();
  editingRules = new Set<{
    language: string;
    rules: Record<string, unknown>;
    wordPattern?: RegExp;
  }>();
  editingGeneration = 0;
  open = new EventEmitter();
  change = new EventEmitter();
  close = new EventEmitter();
  save = new EventEmitter();
  willRename = new EventEmitter<WillFiles<Rename>>();
  willCreate = new EventEmitter<WillFiles<vscode.Uri>>();
  willDelete = new EventEmitter<WillFiles<vscode.Uri>>();
  created = new EventEmitter<{ files: vscode.Uri[] }>();
  deleted = new EventEmitter<{ files: vscode.Uri[] }>();
  renamed = new EventEmitter<{ files: Rename[] }>();
  beforeWorkspaceWrite = new EventEmitter<string>();
  active = new EventEmitter();
  tabsChanged = new EventEmitter();
  visibleEditorsChanged = new EventEmitter();
  configurationChanged = new EventEmitter();
  contentProviders = new Map<string, vscode.TextDocumentContentProvider>();
  virtualViews = new Map<number, VirtualView>();
  nextVirtualView = 0;
  virtualShowQueue = Promise.resolve();
  readers = new Set<import("node:fs").FSWatcher>();

  folders: vscode.WorkspaceFolder[] = [];
  requests = new Map<number, CancellationTokenSource>();
  codeActions = new Map<string, Map<number, ActionEntry>>();
  // Keep the provider's original instances (including language-client conversion metadata).
  inlineCommands = new Map<number, vscode.Command>();
  nextInline = 0;
  completionLists = new Map<
    string,
    {
      id: number;
      registration: object;
      provider: Required<Pick<vscode.CompletionItemProvider, "resolveCompletionItem">>;
      items: vscode.CompletionItem[];
      resolved: Map<number, Promise<ReturnType<typeof wireCompletionItem>>>;
    }
  >();
  nextCompletionList = 0;
  nextCodeAction = 0;

  nextEdit = 0;
  editReplies = new Map();

  textEditor(document: vscode.TextDocument, selection: vscode.Selection) {
    // Nested VS Code getters have their own receiver.
    // oxlint-disable-next-line typescript/no-this-alias
    const session = this;
    const editor = {
      document,
      selection,
      viewColumn: 1,
      setDecorations,
      insertSnippet,
      revealRange,
      get options() {
        return editorOptions(this);
      },
      set options(values) {
        setEditorOptions(this, values);
      },
      get selections() {
        return [this.selection];
      },
      async edit(callback: Parameters<typeof collectEditorEdits>[1]) {
        const command = session.commandRequest;
        if (!command || session.editor !== this || command.document !== document) return false;
        const edits = collectEditorEdits(document, callback);
        if (!edits.length) return true;
        const id = `editor-edit:${++session.nextEdit}`;
        return new Promise<boolean>((resolve) => {
          session.editReplies.set(id, resolve);
          session.send({
            id,
            method: "dotdir/editorEdit",
            params: {
              command: command.id,
              uri: document.uri.toString(),
              version: document.version,
              edits,
            },
          });
        });
      },
    };
    return writableSelections(editor);
  }

  constructor(api: HostApi, providersOnly = false) {
    this.commands = api.commands;
    if (providersOnly) return;
    // Nested VS Code getters have their own receiver.
    // oxlint-disable-next-line typescript/no-this-alias
    const session = this;
    const group = {
      get activeTab() {
        return session.editor && session.tabs.get(session.editor.document.uri.toString());
      },
      get tabs() {
        return [...session.tabs.values()];
      },
      isActive: true,
      viewColumn: 1,
    };
    this.tabGroup = group;
    // Hosts running without a desktop peer retain the single-group fallback.
    liveGroups.all = [group];
    liveGroups.activeTabGroup = group;
    this.tabsChanged = editorEvents.tabs;
    Object.assign(api.window, {
      onDidChangeActiveTextEditor: this.active.event,
      onDidChangeVisibleTextEditors: this.visibleEditorsChanged.event,

      showTextDocument: (
        ...[value, options, preserveFocus]: Parameters<LanguageSession["showTextDocument"]>
      ) => this.showTextDocument(value, options, preserveFocus),

      withProgress: (...args: Parameters<typeof withProgress>) =>
        this.trackRenameTask(withProgress(...args)),
    });
    Object.defineProperties(api.window, {
      activeTextEditor: {
        get: () =>
          session.commandRequest?.document &&
          session.editor?.document !== liveEditors?.active?.document
            ? session.editor
            : liveEditors
              ? liveEditors.active
              : session.editor,
      },
      visibleTextEditors: { get: () => liveEditors?.visible ?? session.visibleEditors() },
    });
    Object.assign(api.workspace, {
      applyEdit: (edit: WorkspaceEdit) => {
        const notebook = applyNotebookEdit(edit);
        if (notebook !== undefined) return Promise.resolve(notebook);
        const owner = messageContext.getStore()?.rename ?? this.commandRequest;
        if (!owner)
          return applyBackgroundText(edit).catch((error) => {
            console.error(error);
            return false;
          });
        return this.trackRenameTask(
          this.applyWorkspaceEdit(edit, owner?.baseline).then(
            () => true,
            (error) => {
              console.error(error);
              return false;
            },
          ),
        );
      },
      onDidOpenTextDocument: this.open.event,
      onDidChangeTextDocument: this.change.event,
      onDidCloseTextDocument: this.close.event,
      onDidSaveTextDocument: this.save.event,
      onDidChangeConfiguration: this.configurationChanged.event,

      onDidCreateFiles: this.fileOperationEvent(this.created),
      onDidDeleteFiles: this.fileOperationEvent(this.deleted),
      onDidRenameFiles: this.fileOperationEvent(this.renamed),
      onWillRenameFiles: this.fileOperationEvent(this.willRename),
      onWillCreateFiles: this.fileOperationEvent(this.willCreate),
      onWillDeleteFiles: this.fileOperationEvent(this.willDelete),
      getConfiguration: (section: string, scope?: vscode.ConfigurationScope) =>
        getConfiguration(
          section,
          session.configuration,
          session.configurationOverrides,
          session.request?.workspaceOverrides ?? {},
          (scope && "languageId" in scope ? scope.languageId : undefined) ??
            session.documents.get((scope && "uri" in scope ? scope.uri : scope)?.toString() ?? "")
              ?.languageId,
          (key, value, target, language) =>
            session.updateConfiguration(key, value, target, language),
          session.request?.excludedWorkspaceKeys ??
            (session.request?.isTrusted ? [] : session.request?.restrictedConfigurations),
        ),
      registerTextDocumentContentProvider(
        scheme: string,
        provider: vscode.TextDocumentContentProvider,
      ) {
        if (session.contentProviders.has(scheme))
          throw new Error(`Content provider already registered for ${scheme}`);
        session.contentProviders.set(scheme, provider);
        const changes = provider.onDidChange?.((uri: vscode.Uri) => {
          for (const view of session.virtualViews.values()) {
            if (view.uri.toString() !== uri.toString()) continue;
            view.dirty = true;
            if (view.open)
              void session.refreshVirtualView(view).catch((error) => console.error(error));
          }
        });
        return new Disposable(() => {
          changes?.dispose();
          session.contentProviders.delete(scheme);
          for (const view of session.virtualViews.values()) {
            if (view.uri.scheme === scheme) session.virtualViews.delete(view.id);
          }
        });
      },
      openTextDocument: async (...[value, options]: Parameters<typeof managedOpenTextDocument>) => {
        const uri = typeof value === "string" ? Uri.file(value) : value;
        if (!uri || !("scheme" in uri) || !uri.scheme || uri.scheme === "untitled")
          return managedOpenTextDocument(value, options);
        const existing = session.documents.get(uri.toString());
        if (existing && !options?.encoding) return existing;
        if (uri.scheme === "file") return managedOpenTextDocument(uri, options);
        const provider = session.contentProviders.get(uri.scheme);
        const text = provider
          ? await provider.provideTextDocumentContent(uri, new CancellationTokenSource().token)
          : Buffer.from(await api.workspace.fs.readFile(uri)).toString("utf8");
        if (typeof text !== "string") throw Error(`No content for ${uri.toString()}`);
        return new TextDocument({
          fileName: uri.fsPath,
          uri,
          text,
          version: 1,
          languageId: "plaintext",
        });
      },
    });
    Object.defineProperties(api.workspace, {
      textDocuments: { get: () => knownTextDocuments(session.documents.values()) },
    });

    api.languages = new Proxy(
      {
        ...valueProviders,
        ...transferLanguages,
        getLanguages,
        setTextDocumentLanguage,
        registerWorkspaceSymbolProvider: (provider: vscode.WorkspaceSymbolProvider) =>
          this.register("WorkspaceSymbol", undefined, provider, []),
        match: documentScore,
        createDiagnosticCollection,
        getDiagnostics,
        onDidChangeDiagnostics: diagnosticChanges.event,
        setLanguageConfiguration: (language: string, configuration: vscode.LanguageConfiguration) =>
          this.configure(language, configuration),
        createLanguageStatusItem,
      },
      {
        get: (target, key) => {
          if (Object.hasOwn(target, key)) return target[key as keyof typeof target];
          if (typeof key === "string" && /^register[A-Z]\w*Provider$/.test(key)) {
            return (
              selector: vscode.DocumentSelector | undefined,
              provider: object,
              ...args: unknown[]
            ) => this.register(key.slice(8, -8), selector, provider, args);
          }
        },
      },
    );
    Object.assign(api, {
      FileType: { Unknown: 0, File: 1, Directory: 2, SymbolicLink: 64 },
      FileChangeType: { Changed: 1, Created: 2, Deleted: 3 },
      LogLevel: { Off: 0, Trace: 1, Debug: 2, Info: 3, Warning: 4, Error: 5 },
      StatusBarAlignment: { Left: 1, Right: 2 },
      LanguageStatusSeverity: enumValues(["Information", "Warning", "Error"]),
      QuickPickItemKind: { Separator: -1, Default: 0 },
    });
  }

  context(request: Activation) {
    return extensionStorageContext(
      request.storage,
      request.extension,
      () => this.folders[0]?.uri.fsPath,
    );
  }

  async showTextDocument(
    input: TextDocument | vscode.Uri | string,
    options: vscode.TextDocumentShowOptions | vscode.ViewColumn = {},
    preserveFocus?: boolean,
  ) {
    const value = typeof input === "string" ? Uri.file(input) : input;
    const uri = "uri" in value ? value.uri : value;
    if (uri.scheme === "file" || uri.scheme === "untitled")
      return managedShowTextDocument(value, options, preserveFocus);
    if (this.editor?.document.uri.toString() === uri.toString()) return this.editor;
    const provider = this.contentProviders.get(uri.scheme);
    if (!provider) throw new Error(`No virtual document provider for ${uri.scheme}`);
    const source = this.editor?.document.uri.toString();
    if (!source) throw new Error("Showing a virtual document requires a source editor");
    if (typeof options === "number") options = { viewColumn: options, preserveFocus };
    const show = async () => {
      const id = ++this.nextVirtualView;
      const view: VirtualView = { id, uri, provider, open: false, dirty: false };
      this.virtualViews.set(id, view);
      const reply = `virtual-view:${id}`;
      try {
        const text = "uri" in value ? value.getText() : await this.virtualText(view, true);
        const document =
          "uri" in value
            ? value
            : new TextDocument({
                uri,
                fileName: uri.path,
                text,
                version: 1,
                languageId: "plaintext",
              });
        view.document = document;
        const column = await new Promise<number>((finish) => {
          this.editReplies.set(reply, finish);
          this.send({
            id: reply,
            method: "dotdir/showVirtualDocument",
            params: {
              source,
              view: id,
              uri: uri.toString(),
              name: posix.basename(uri.path) || uri.authority || uri.scheme,
              text,
              selection: options.selection,
              column: options.viewColumn ?? -1,
              preview: options.preview !== false,
              preserveFocus: options.preserveFocus ?? options.viewColumn === -2,
            },
          });
        });
        if (!column) throw new Error("The source editor is no longer open");
        view.open = true;
        if (view.dirty) void this.refreshVirtualView(view).catch((error) => console.error(error));
        const editor = this.textEditor(
          document,
          options.selection
            ? new Selection(options.selection.start, options.selection.end)
            : new Selection(0, 0, 0, 0),
        );
        editor.viewColumn = column;
        editor.edit = async () => false;
        return editor;
      } catch (error) {
        this.virtualViews.delete(id);
        throw error;
      } finally {
        this.editReplies.delete(reply);
      }
    };
    const shown = this.virtualShowQueue.then(show);
    this.virtualShowQueue = shown.then(
      () => {},
      () => {},
    );
    return shown;
  }

  async virtualText(view: VirtualView, opening = false) {
    // A provider can register its command before its language client has synced the source.
    const token = new CancellationTokenSource().token;
    for (const delay of opening ? [0, 150, 500] : [0]) {
      if (delay) await new Promise((resolve) => setTimeout(resolve, delay));
      if (!this.virtualViews.has(view.id)) throw new Error("Virtual document was closed");
      const text = await view.provider.provideTextDocumentContent(view.uri, token);
      if (typeof text === "string") return text;
    }
    throw new Error(`No content for ${view.uri.toString()}`);
  }

  async refreshVirtualView(view: VirtualView) {
    if (!view.document || view.loading) return;
    view.loading = true;
    try {
      while (view.dirty && this.virtualViews.has(view.id)) {
        view.dirty = false;
        const text = await this.virtualText(view);
        if (view.dirty || !this.virtualViews.has(view.id) || text === view.document.getText())
          continue;
        this.send({ method: "dotdir/virtualDocumentChanged", params: { view: view.id, text } });
        view.document.update(text, view.document.version + 1);
      }
    } finally {
      view.loading = false;
    }
  }

  setConfiguration(values: Record<string, unknown>, global = false) {
    const previous = global ? this.configurationOverrides : this.request.workspaceOverrides;
    if (global) {
      this.configurationOverrides = this.request.configurationOverrides = values;
      updateEnvironment(values);
    } else {
      this.request.workspaceOverrides = values;
    }
    if (isDeepStrictEqual(previous ?? {}, values)) return;
    if (
      !changedWorkspaceSettings(
        previous,
        values,
        this.configurationChanged,
        this.configuration,
        this.configurationOverrides,
        this.request.excludedWorkspaceKeys,
        global ? (this.request.workspaceOverrides ?? {}) : undefined,
      )
    )
      return;
    // Refresh cached editor decorations even for providers without a change event.
    this.invalidateLenses();
    this.inlayGeneration++;
    this.semanticGeneration++;
    this.publishEditorProviders();
  }

  async updateConfiguration(
    key: string,
    value: unknown,
    target: vscode.ConfigurationTarget | boolean | null | undefined,
    language?: string,
  ) {
    const { global, update: params } = configurationUpdate(key, value, target, language);
    const id = `configuration:${++this.nextEdit}`;
    const ack = new Promise<
      { error: string; values: never } | { values: Record<string, unknown>; error?: never }
    >((resolve) => this.editReplies.set(id, resolve));
    this.send({
      id,
      method: global ? "dotdir/updateUserConfiguration" : "dotdir/updateConfiguration",
      params,
    });
    const result = await ack;
    if (result.error) throw new Error(result.error);
    this.setConfiguration(result.values, global);
  }

  async goToLocations(
    _uri: unknown,
    _position: unknown,
    locations: readonly vscode.Location[],
    multiple: string,
    noResultsMessage?: string,
  ) {
    const command = this.commandRequest;
    if (!command)
      throw new Error("DotDir location navigation requires an active extension command");
    if (!locations.length) {
      command.result = { type: "status", message: noResultsMessage ?? "No locations found." };
      return;
    }
    const local = locations.filter((location) => location.uri?.scheme === "file");
    if (!local.length) throw new Error("DotDir source navigation requires a file URI");
    let location = local[0];
    if (local.length > 1 && multiple !== "goto") {
      const items = local.map((location) => ({
        label: basename(location.uri.fsPath),
        description: String(location.range.start.line + 1),
        detail: location.uri.fsPath,
        location,
      }));
      const choice = await showQuickPick(items, {
        placeHolder: "Select a source location",
        matchOnDetail: true,
      });
      if (!choice) return;
      location = choice.location;
    }
    command.result = {
      type: "goToLocation",
      location: { uri: location.uri.toString(), range: location.range },
    };
  }

  visibleEditors() {
    return [...this.documents.values()].map((document) => ({ document, viewColumn: 1 }));
  }

  configure(
    language: string,
    configuration: vscode.LanguageConfiguration & { autoCloseBefore?: string },
  ) {
    const rules: Record<string, unknown> = {};
    for (const key of ["comments", "brackets", "autoCloseBefore"] as const) {
      if (configuration[key] !== undefined) rules[key] = configuration[key];
    }
    if (configuration.wordPattern) rules.wordPattern = editingPattern(configuration.wordPattern);
    if (configuration.autoClosingPairs) {
      const names = ["other", "comment", "string", "regex"];
      rules.autoClosingPairs = configuration.autoClosingPairs.map((pair) =>
        pair.notIn ? { ...pair, notIn: pair.notIn.map((value) => names[value] ?? value) } : pair,
      );
    }
    const patterns = (object: object) =>
      Object.fromEntries(
        Object.entries(object).map(([key, value]) => [key, editingPattern(value)]),
      );
    if (configuration.indentationRules)
      rules.indentationRules = patterns(configuration.indentationRules);
    if (configuration.onEnterRules) rules.onEnterRules = configuration.onEnterRules.map(patterns);
    const item = { language, rules, wordPattern: configuration.wordPattern };
    this.editingRules.add(item);
    this.publishEditorProviders();
    return new Disposable(() => {
      this.editingRules.delete(item);
      this.publishEditorProviders();
    });
  }

  register<P extends object>(
    kind: string,
    selector: vscode.DocumentSelector | undefined,
    provider: P & {
      onDidChangeCodeLenses?: vscode.Event<unknown>;
      onDidChangeFoldingRanges?: vscode.Event<unknown>;
      onDidChangeSemanticTokens?: vscode.Event<unknown>;
      onDidChangeInlayHints?: vscode.Event<unknown>;
    },
    args: unknown[],
  ) {
    const providers = this.providers.get(kind) ?? new Set();
    this.providers.set(kind, providers);
    const first = args[0];
    const metadata =
      kind === "SignatureHelp" && first && typeof first === "object" && "triggerCharacters" in first
        ? first
        : undefined;
    const semantic = kind === "DocumentRangeSemanticTokens" || kind === "DocumentSemanticTokens";
    const item = {
      selector,
      provider,
      legend: semantic ? args[0] : undefined,
      codeActionKinds:
        kind === "CodeActions" &&
        first &&
        typeof first === "object" &&
        "providedCodeActionKinds" in first
          ? first.providedCodeActionKinds
          : undefined,
      triggerCharacters: metadata ? (metadata.triggerCharacters ?? []) : args,
      retriggerCharacters:
        metadata && "retriggerCharacters" in metadata ? (metadata.retriggerCharacters ?? []) : [],
    };
    providers.add(item);
    const refreshTokens = () => {
      this.semanticGeneration++;
      this.publishEditorProviders();
    };
    const refreshHints = () => {
      this.inlayGeneration++;
      this.publishEditorProviders();
    };
    const refreshLenses = () => {
      this.invalidateLenses();
      this.publishEditorProviders();
    };
    const subscription =
      kind === "CodeLens"
        ? provider.onDidChangeCodeLenses?.(refreshLenses)
        : kind === "FoldingRange"
          ? provider.onDidChangeFoldingRanges?.(() => refreshInteractions(true))
          : semantic
            ? provider.onDidChangeSemanticTokens?.(refreshTokens)
            : kind === "InlayHints"
              ? provider.onDidChangeInlayHints?.(refreshHints)
              : undefined;
    if (kind === "CodeLens") this.invalidateLenses();
    if (kind === "InlayHints") this.inlayGeneration++;
    if (semantic) this.semanticGeneration++;
    const editing = ["OnTypeFormattingEdit", "LinkedEditingRange"].includes(kind);
    if (editing) this.editingGeneration++;
    const affectsCommands =
      kind.endsWith("Hierarchy") ||
      editing ||
      semantic ||
      [
        "CodeLens",
        "Color",
        "DocumentHighlight",
        "DocumentLink",
        "FoldingRange",
        "SelectionRange",
        "Hover",
        "Definition",
        "InlineCompletionItem",
        "CompletionItem",
        "CodeActions",
        "InlayHints",
        "SignatureHelp",
        "DocumentSymbol",
        "WorkspaceSymbol",
        "Reference",
        "Rename",
        "Implementation",
        "Declaration",
        "TypeDefinition",
        "DocumentFormattingEdit",
        "DocumentRangeFormattingEdit",
      ].includes(kind);
    if (affectsCommands) this.publishEditorProviders();
    if (["Color", "DocumentHighlight", "DocumentLink", "FoldingRange"].includes(kind))
      refreshInteractions(true);
    return new Disposable(() => {
      subscription?.dispose();
      providers.delete(item);
      // A provider object may be registered for several selectors or reused
      // after disposal. Pending handles belong to this particular registration.
      if (kind === "CompletionItem") {
        for (const [uri, batch] of this.completionLists)
          if (batch.registration === item) this.completionLists.delete(uri);
      }
      if (kind === "CodeActions") {
        for (const [uri, actions] of this.codeActions) {
          for (const [id, entry] of actions) if (entry.registration === item) actions.delete(id);
          if (!actions.size) this.codeActions.delete(uri);
        }
      }
      if (editing) this.editingGeneration++;
      if (semantic) this.semanticGeneration++;
      if (kind === "CodeLens") this.invalidateLenses();
      if (kind === "InlayHints") this.inlayGeneration++;
      if (affectsCommands) this.publishEditorProviders();
      if (["Color", "DocumentHighlight", "DocumentLink", "FoldingRange"].includes(kind))
        refreshInteractions(true);
    });
  }

  publishEditorProviders() {
    for (const [uri, document] of this.documents) {
      const supports = (kind: string) =>
        [...(this.providers.get(kind) ?? [])].some(({ selector }) =>
          documentMatches(selector, document),
        );
      const rangeFormatting = supports("DocumentRangeFormattingEdit");
      const rules = [...this.editingRules].filter((r) => r.language === document.languageId);
      const languageConfiguration = rules.length
        ? Object.assign({}, ...rules.map((r) => r.rules))
        : null;
      const onTypeTriggers = [...(this.providers.get("OnTypeFormattingEdit") ?? [])]
        .filter((p) => documentMatches(p.selector, document))
        .flatMap((p) => p.triggerCharacters);

      const signatures = [...(this.providers.get("SignatureHelp") ?? [])].filter((p) =>
        documentMatches(p.selector, document),
      );
      this.send({
        method: "dotdir/editorProviders",
        params: {
          uri,
          hover: supports("Hover"),
          definition: supports("Definition") || supports("DocumentLink"),
          selectionRanges: supports("SelectionRange"),
          inlineCompletion: supports("InlineCompletionItem"),
          completion: supports("CompletionItem"),
          supportedCodeAction: [...(this.providers.get("CodeActions") ?? [])]
            .filter((p) => documentMatches(p.selector, document))
            .flatMap((p) => p.codeActionKinds ?? [])
            .map((kind) => kind.value)
            .join(" "),
          references: supports("Reference"),
          rename: supports("Rename"),
          semanticTokens: this.semanticProvider(document)?.mode,
          semanticGeneration: this.semanticGeneration,
          codeLens: supports("CodeLens"),
          lensGeneration: this.lensGeneration,
          inlayHints: supports("InlayHints"),
          inlayGeneration: this.inlayGeneration,
          signatureHelp: signatures.length > 0,
          signatureTriggers: [...new Set(signatures.flatMap((p) => p.triggerCharacters))],
          signatureRetriggers: [...new Set(signatures.flatMap((p) => p.retriggerCharacters))],
          documentSymbols: supports("DocumentSymbol"),
          workspaceSymbols: !!this.providers.get("WorkspaceSymbol")?.size,
          implementation: supports("Implementation"),
          declaration: supports("Declaration"),
          typeDefinition: supports("TypeDefinition"),
          documentColors: supports("Color"),
          callHierarchy: supports("CallHierarchy"),
          typeHierarchy: supports("TypeHierarchy"),
          languageConfiguration,
          onTypeTriggers,
          linkedEditing: supports("LinkedEditingRange"),
          editingGeneration: this.editingGeneration,
          willSave: willSave.listeners.size > 0,
          formatting: supports("DocumentFormattingEdit") || rangeFormatting,
          rangeFormatting,
        },
      });
    }
  }

  semanticProvider(document: vscode.TextDocument) {
    let best;
    let score = 0;
    for (const [kind, mode] of [
      ["DocumentRangeSemanticTokens", "range"],
      ["DocumentSemanticTokens", "full"],
    ]) {
      for (const item of this.providers.get(kind) ?? []) {
        const match = documentScore(item.selector, document);
        if (match > score) {
          best = { mode, provider: item.provider, legend: item.legend };
          score = match;
        }
      }
    }
    return best;
  }

  async inlayHints(
    uri: vscode.Uri | string,
    range: vscode.Range,
    token: vscode.CancellationToken,
    cache?: Map<vscode.InlayHint, vscode.InlayHintsProvider>,
  ) {
    const document = this.documents.get(uri.toString());
    if (!document) return [];
    const providers = [...(this.providers.get("InlayHints") ?? [])].filter((p) =>
      documentMatches(p.selector, document),
    );
    const replies = await Promise.allSettled(
      providers.map(async (p) => p.provider.provideInlayHints(document, range, token)),
    );
    if (token.isCancellationRequested) return [];
    if (replies.length && replies.every((reply) => reply.status === "rejected"))
      throw replies[0].reason;
    return replies
      .flatMap((reply, index) => {
        if (reply.status === "fulfilled") {
          const hints: vscode.InlayHint[] = reply.value ?? [];
          for (const hint of hints) cache?.set(hint, providers[index].provider);
          return hints;
        }
        console.error(reply.reason);
        return [];
      })
      .filter((hint) => range.contains(hint.position))
      .sort((a, b) => a.position.compareTo(b.position));
  }

  async signatureHelp(
    uri: vscode.Uri | string,
    position: vscode.Position,
    token: vscode.CancellationToken,
    context: vscode.SignatureHelpContext,
  ) {
    const document = this.documents.get(uri.toString());
    if (!document) return;
    const matching = [...(this.providers.get("SignatureHelp") ?? [])]
      .map((item) => ({ item, score: documentScore(item.selector, document) }))
      .filter(({ score }) => score > 0)
      .sort((a, b) => b.score - a.score);
    for (const { item } of matching) {
      if (
        context.triggerKind === 2 &&
        !(
          item.triggerCharacters.includes(context.triggerCharacter) ||
          (context.isRetrigger && item.retriggerCharacters.includes(context.triggerCharacter))
        )
      )
        continue;
      const help = await item.provider.provideSignatureHelp(document, position, token, context);
      if (help?.signatures?.length) return help;
    }
  }

  async symbols(uri: vscode.Uri | undefined, query: string, token: vscode.CancellationToken) {
    const document = uri && this.documents.get(uri.toString());
    const providers = [
      ...(this.providers.get(uri ? "DocumentSymbol" : "WorkspaceSymbol") ?? []),
    ].filter(({ selector }) => !uri || (document && documentMatches(selector, document)));
    const results = await Promise.allSettled(
      providers.map(async ({ provider }) => {
        const symbols = uri
          ? await provider.provideDocumentSymbols(document, token)
          : await provider.provideWorkspaceSymbols(query, token);
        return { provider, symbols };
      }),
    );
    if (token.isCancellationRequested) return [];
    if (results.length && results.every((r) => r.status === "rejected")) throw results[0].reason;
    return results.flatMap((r) => {
      if (r.status === "fulfilled") return r.value.symbols?.length ? [r.value] : [];
      console.error(r.reason);
      return [];
    });
  }

  async symbolRows(uri: vscode.Uri | undefined, query: string, token: vscode.CancellationToken) {
    const groups = await this.symbols(uri, query, token);
    const rows: SymbolRow[] = [];
    const pending = new Map();
    for (const { provider, symbols } of groups) {
      const visit = (
        symbol: Partial<vscode.DocumentSymbol & vscode.SymbolInformation> & { name: string },
        parent: string,
      ) => {
        const location = symbol.location;
        const target = location?.uri ?? uri;
        const range = symbol.selectionRange ?? symbol.range ?? location?.range;
        let resolve;
        if (!uri && provider.resolveWorkspaceSymbol && (!range || range.isEmpty)) {
          resolve = ++this.nextSymbol;
          pending.set(resolve, { provider, symbol });
        }
        if (target && (range || resolve))
          rows.push({
            name: symbol.name,
            container: symbol.containerName || parent,
            uri: target.toString(),
            position: resolve ? undefined : range?.start,
            resolve,
          });
        for (const child of symbol.children ?? [])
          visit(child, parent ? `${parent}.${symbol.name}` : symbol.name);
      };
      for (const symbol of symbols) visit(symbol, "");
    }
    if (!uri && !token.isCancellationRequested && this.symbolSearchToken === token)
      this.symbolsToResolve = pending;
    return rows;
  }

  async navigationTargets(
    method: string,
    uri: vscode.Uri | string,
    position: vscode.Position,
    token: vscode.CancellationToken,
  ) {
    const document = this.documents.get(uri.toString());
    if (!document) throw new Error("Navigation requires an open document");
    const [kind, provide] = navigationProviders[method as keyof typeof navigationProviders];
    const providers = [...(this.providers.get(kind) ?? [])].filter(({ selector }) =>
      documentMatches(selector, document),
    );
    const replies = await Promise.allSettled(
      providers.map(async ({ provider }) => provider[provide](document, position, token)),
    );
    if (token.isCancellationRequested) return [];
    if (replies.length && replies.every((reply) => reply.status === "rejected"))
      throw replies[0].reason;
    return replies.flatMap((reply) => {
      if (reply.status === "fulfilled") return reply.value ?? [];
      console.error(reply.reason);
      return [];
    });
  }

  async formatDocument(
    uri: vscode.Uri | string,
    range: vscode.Range | undefined,
    options: vscode.FormattingOptions,
    token: vscode.CancellationToken,
  ) {
    const document = this.documents.get(uri.toString());
    if (!document) throw new Error("Formatting requires an open document");
    const matching = (kind: string) =>
      [...(this.providers.get(kind) ?? [])].find((item) => documentMatches(item.selector, document))
        ?.provider;
    if (!range) {
      const provider = matching("DocumentFormattingEdit");
      if (provider)
        return (await provider.provideDocumentFormattingEdits(document, options, token)) ?? [];
      range = new Range(new Position(0, 0), document.positionAt(document.text.length));
    }
    const provider = matching("DocumentRangeFormattingEdit");
    if (!provider) throw new Error("No matching formatter for this document");
    return (
      (await provider.provideDocumentRangeFormattingEdits(document, range, options, token)) ?? []
    );
  }

  async symbolRequest(
    method: string,
    params: {
      textDocument: { uri: string };
      position: Point;
      context?: vscode.ReferenceContext;
      newName?: string;
    },
    token: vscode.CancellationToken,
  ) {
    const document = this.documents.get(params.textDocument.uri);
    if (!document) return null;
    const position = new Position(params.position.line, params.position.character);
    const references = method === "textDocument/references";
    const baseline = workspaceBaseline(this.documents);
    for (const { selector, provider } of this.providers.get(references ? "Reference" : "Rename") ??
      []) {
      if (!documentMatches(selector, document)) continue;
      if (references) {
        const locations = await provider.provideReferences(
          document,
          position,
          params.context,
          token,
        );
        if (locations)
          return locations.map(({ uri, range }: vscode.Location) => ({
            uri: uri.toString(),
            range,
          }));
        continue;
      }
      if (method === "textDocument/prepareRename") {
        const prepared = await provider.prepareRename?.(document, position, token);
        if (!prepared) return null;
        return prepared.placeholder ?? document.getText(prepared.range ?? prepared);
      }
      const edit = await provider.provideRenameEdits(document, position, params.newName, token);
      if (!edit) continue;
      return workspaceFiles(edit, this.documents, baseline);
    }
    throw new Error(
      references ? "No references provider for this symbol" : "This symbol cannot be renamed",
    );
  }

  publish(uri: string) {
    const document = this.documents.get(uri);
    if (!document) return;
    const diagnostics = ownDiagnostics(uri).map(
      ({ range, message, severity, code, source, tags, relatedInformation }) => ({
        range,
        message,
        severity: severity === undefined ? undefined : severity + 1,
        code: typeof code === "object" ? code?.value : code,
        source,
        tags,
        relatedInformation: relatedInformation?.map(
          (item: vscode.DiagnosticRelatedInformation) => ({
            message: item.message,
            location: { uri: item.location.uri.toString(), range: item.location.range },
          }),
        ),
      }),
    );
    this.send({
      method: "textDocument/publishDiagnostics",
      params: { uri, version: document.version, diagnostics },
    });
  }

  async collectCodeActions(
    document: vscode.TextDocument,
    range: vscode.Range,
    token: vscode.CancellationToken,
    only?: vscode.CodeActionKind,
  ) {
    const uri = document.uri.toString();
    const version = document.version;
    const diagnostics = getDiagnostics(uri).filter(
      (item) => !item.range.end.isBefore(range.start) && !item.range.start.isAfter(range.end),
    );
    const baseline = workspaceBaseline(this.documents);
    const result: ActionEntry[] = [];
    const registrations = this.providers.get("CodeActions");
    for (const registration of registrations ?? []) {
      const { selector, provider, codeActionKinds } = registration;
      if (!documentMatches(selector, document)) continue;
      if (
        only &&
        codeActionKinds &&
        !codeActionKinds.some((kind: vscode.CodeActionKind) => only.intersects(kind))
      )
        continue;
      const items = await provider.provideCodeActions(
        document,
        range,
        { diagnostics, only, triggerKind: 1 },
        token,
      );
      if (token.isCancellationRequested || document.version !== version) return [];
      if (!registrations.has(registration)) continue;
      for (const action of items ?? []) {
        if (only && (!action.kind || !only.contains(action.kind))) continue;
        if (
          !action.title ||
          action.disabled ||
          (!action.edit && !action.command && !provider.resolveCodeAction)
        )
          continue;
        result.push({ registration, action, provider, baseline });
      }
    }
    return result.filter((entry) => registrations.has(entry.registration));
  }

  async listCodeActions(
    params: { textDocument: { uri: string }; version: number; range: WireRange },
    token: vscode.CancellationToken,
  ) {
    const uri = params.textDocument.uri;
    const document = this.documents.get(uri);
    if (!document || document.version !== params.version) return [];
    const entries = await this.collectCodeActions(document, makeRange(params.range), token);
    if (token.isCancellationRequested || document.version !== params.version) return [];
    const actions = new Map<number, ActionEntry>();
    this.codeActions.set(uri, actions);
    return entries.map((entry) => {
      const id = ++this.nextCodeAction;
      actions.set(id, entry);
      const { action } = entry;
      return {
        title: action.title,
        kind: action.kind?.value,
        isPreferred: action.isPreferred,
        data: { uri, version: params.version, id },
      };
    });
  }

  async sourceAction(options?: { kind?: string; preferred?: boolean; apply?: string }) {
    const command = this.commandRequest;
    const document = command?.document;
    if (!document || document !== this.editor?.document) return;
    const version = document.version;
    const kind = typeof options?.kind === "string" ? options.kind : "source";
    const only = new api.CodeActionKind(kind);
    const entries = api.CodeActionKind.Source.contains(only)
      ? await this.collectCodeActions(document, this.editor.selection, command.token, only)
      : [];
    if (command.token.isCancellationRequested) return;
    const choices = entries.filter(
      ({ action }) => options?.preferred !== true || action.isPreferred,
    );
    if (!choices.length) {
      command.result = { type: "status", message: `No source actions available for ${kind}` };
      return;
    }
    const apply = typeof options?.apply === "string" ? options.apply.toLowerCase() : "never";
    const selected =
      apply === "first" || (apply === "ifsingle" && choices.length === 1)
        ? choices[0]
        : (
            await showQuickPick(
              choices.map((entry) => ({ label: entry.action.title, entry })),
              { placeHolder: "Select a source action" },
              command.token,
            )
          )?.entry;
    if (selected) await this.applyCodeAction(document, version, selected, command.token);
  }

  async performCodeAction(
    { uri, version, id }: { uri: string; version: number; id: number },
    token: vscode.CancellationToken,
  ) {
    const pending = this.codeActions.get(uri)?.get(id);
    const document = this.documents.get(uri);
    if (!pending || document?.version !== version)
      throw new Error("Code action expired. Open Code Actions again.");
    await this.applyCodeAction(document, version, pending, token);
  }

  async applyCodeAction(
    document: vscode.TextDocument,
    version: number,
    pending: ActionEntry,
    token: vscode.CancellationToken,
  ) {
    const live = () => this.providers.get("CodeActions")?.has(pending.registration);
    if (!live()) throw new Error("Code action expired");
    let { action, provider, baseline } = pending;
    if (this.commandRequest) this.commandRequest.baseline = baseline;
    if (!action.edit && !isCommand(action) && provider.resolveCodeAction) {
      action = (await provider.resolveCodeAction(action, token)) ?? action;
    }
    if (!live() || action.disabled || token.isCancellationRequested || document.version !== version)
      throw new Error("Code action expired");
    const command = isCommand(action) ? action : action.command;
    if (!action.edit && !command) throw new Error("The provider returned no edit or command");
    if (action.edit) {
      if (!(action.edit instanceof WorkspaceEdit)) throw TypeError("Expected a WorkspaceEdit");
      await this.applyWorkspaceEdit(action.edit, baseline);
    }
    if (command) {
      if (!live() || token.isCancellationRequested) throw new Error("Code action expired");
      await this.commands.executeCommand(command.command, ...(command.arguments ?? []));
    }
  }

  async applyWorkspaceEdit(edit: WorkspaceEdit, baseline = workspaceBaseline(this.documents)) {
    const command = this.commandRequest;
    const rename = messageContext.getStore()?.rename;
    const owner = rename ?? command;
    const origin = rename
      ? { rename: rename.id }
      : command?.document
        ? {
            command: command.id,
            uri: command.document.uri.toString(),
            version: command.document.version,
          }
        : undefined;
    if (!owner || !origin)
      throw new Error(
        "Workspace edits require an active extension command, code action or file rename",
      );
    const files = await workspaceFiles(edit, this.documents, baseline);
    if (!files.length) return;
    for (const file of files) {
      if (file.edits && !this.documents.has(file.uri))
        this.beforeWorkspaceWrite.fire(Uri.parse(file.uri, true).fsPath);
    }
    const id = `workspace-edit:${++this.nextEdit}`;
    const ack = new Promise<{ error?: string } | { uri: string; version: number; text: string }[]>(
      (resolve) => this.editReplies.set(id, resolve),
    );
    this.send({
      id,
      method: "dotdir/workspaceEdit",
      params: {
        ...origin,
        files,
      },
    });
    const result = await ack;
    if (!Array.isArray(result)) throw new Error(result?.error ?? "Workspace edit was rejected");
    for (const { uri, version, text } of result) {
      await this.handle("textDocument/didChange", {
        textDocument: { uri, version },
        contentChanges: [{ text }],
      });
    }
    owner.baseline = workspaceBaseline(this.documents);
  }

  trackRenameTask<T>(task: T) {
    messageContext.getStore()?.rename?.tasks.push(Promise.resolve(task));
    return task;
  }

  publishFileInterest(params: { active: boolean; create: boolean; delete: boolean }) {
    this.send({ method: "dotdir/renameListener", params });
  }
  fileOperationEvent<T>(emitter: EventEmitter<T>): vscode.Event<T> {
    return (listener, receiver, subscriptions) => {
      const registration = emitter.event(listener, receiver);
      const publish = () =>
        this.publishFileInterest({
          active: !!(this.renamed.listeners.size || this.willRename.listeners.size),
          create: !!(this.created.listeners.size || this.willCreate.listeners.size),
          delete: !!(this.deleted.listeners.size || this.willDelete.listeners.size),
        });
      if (emitter.listeners.size === 1) publish();
      const disposable = new Disposable(() => {
        registration.dispose();
        if (!emitter.listeners.size) publish();
      });
      subscriptions?.push(disposable);
      return disposable;
    };
  }

  async prepareRename(
    files: readonly { oldUri: string; newUri: string }[],
    token: vscode.CancellationToken,
  ) {
    if (this.renamed.listeners.size) {
      // Post-rename providers may need to resolve the old imports before the move.
      const dirty = [...this.documents.values()].filter((doc) => doc.isDirty);
      const documents = dirty.length ? dirty : [...this.documents.values()].slice(0, 1);
      await Promise.all(documents.map((doc) => this.symbols(doc.uri, "", token)));
    }

    const paths = files.map(({ oldUri, newUri }: { oldUri: string; newUri: string }) => ({
      oldUri: Uri.parse(oldUri, true),
      newUri: Uri.parse(newUri, true),
    }));
    return this.prepareFileEdits(this.willRename, paths, token);
  }

  async prepareFileEdits<T>(
    emitter: EventEmitter<WillFiles<T>>,
    paths: T[],
    token: vscode.CancellationToken,
    documents: ReadonlyMap<string, vscode.TextDocument> = this.documents,
  ) {
    if (token.isCancellationRequested || !emitter.listeners.size) return [];
    const baseline = workspaceBaseline(documents);
    const pending: ReturnType<typeof workspaceFiles>[] = [];
    for (const listener of emitter.listeners) {
      let dispatching = true;
      const waitUntil = (value: unknown) => {
        if (!dispatching) throw new Error("waitUntil must be called during file event dispatch");
        pending.push(
          Promise.resolve(value).then((edit) => {
            if (!(edit instanceof WorkspaceEdit)) return [];
            if (edit.operations.some((op) => !op.text))
              throw new Error("File event participants must return text edits");
            return workspaceFiles(edit, documents, baseline);
          }),
        );
      };
      try {
        Promise.resolve(listener({ files: paths, token, waitUntil })).catch(console.error);
      } catch (error) {
        console.error(error);
      } finally {
        dispatching = false;
      }
    }
    let cancel: { dispose(): void } | undefined;
    const cancelled = new Promise<never[]>((resolve) => {
      cancel = token.onCancellationRequested(() => resolve([]));
    });
    try {
      const results = await Promise.race([Promise.allSettled(pending), cancelled]);
      return results.flatMap((result) => {
        if (result.status === "fulfilled") return result.value;
        console.error(result.reason);
        return [];
      });
    } finally {
      cancel?.dispose();
    }
  }

  async didRenameFiles(id: number, files: readonly { oldUri: string; newUri: string }[]) {
    if (!this.renamed.listeners.size) return;
    const event = {
      files: files.map(({ oldUri, newUri }: { oldUri: string; newUri: string }) => ({
        oldUri: Uri.parse(oldUri, true),
        newUri: Uri.parse(newUri, true),
      })),
    };
    const rename = { id, baseline: workspaceBaseline(this.documents), tasks: [] };
    await messageContext.run({ command: id, rename }, async () => {
      for (const listener of this.renamed.listeners) {
        this.trackRenameTask(Promise.resolve().then(() => listener(event)));
      }
      // A listener can start progress work which in turn starts an unawaited applyEdit.
      while (rename.tasks.length) {
        const results = await Promise.allSettled(rename.tasks.splice(0));
        for (const result of results)
          if (result.status === "rejected") console.error(result.reason);
      }
    });
  }

  send(message: object) {
    if (this.disconnected) return;
    const body = JSON.stringify({ jsonrpc: "2.0", ...message });
    const length = Buffer.byteLength(body);
    if (length > 64 * 1024 * 1024)
      throw new Error("Extension message exceeds the 64 MiB transport limit");
    protocol(`Content-Length: ${length}\r\n\r\n${body}`);
  }

  stop() {
    return (this.stopping ??= Promise.resolve().then(async () => {
      for (const watcher of this.readers) watcher.close();
      this.readers.clear();
      await this.deactivate?.();
    }));
  }

  start(activateExtension: ActivateExtension) {
    let bytes = Buffer.alloc(0);
    let size: number | undefined;
    let queue = Promise.resolve();
    let commands = Promise.resolve();
    process.stdin.on("data", (chunk) => {
      bytes = Buffer.concat([bytes, chunk]);
      while (true) {
        if (size === undefined) {
          const end = bytes.indexOf("\r\n\r\n");
          if (end < 0) {
            if (bytes.length > 8192) process.exit(1);
            return;
          }
          size = Number(/Content-Length:\s*(\d+)/i.exec(bytes.subarray(0, end).toString())?.[1]);
          if (!Number.isSafeInteger(size) || size > 128 * 1024 * 1024) {
            process.exit(1);
          }
          bytes = bytes.subarray(end + 4);
        }
        if (bytes.length < size) return;
        const message = JSON.parse(bytes.subarray(0, size).toString());
        bytes = bytes.subarray(size);
        size = undefined;
        if (message.method === undefined) {
          if (this.editReplies.has(message.id)) {
            this.editReplies.get(message.id)(message.result);
            this.editReplies.delete(message.id);
          }
        } else if (message.method === "dotdir/promptEvent") {
          visibleQuickInput?.receive?.(message.params);
        } else if (message.method === "dotdir/window") {
          receiveServiceFrame(message.params);
        } else if (message.method === "dotdir/cancelProgress") {
          progressTasks.get(message.params.id)?.();
        } else if (message.method === "dotdir/messageChoice") {
          messageReplies.get(message.params.id)?.(message.params.choice);
        } else if (message.method === "dotdir/filesystem") {
          void receiveFilesystem(servicePayload(message.params));
        } else if (message.method === "$/cancelRequest") {
          this.requests.get(message.params.id)?.cancel();
        } else if (message.method === "exit") {
          process.exit();
        } else {
          // Commands may await a native save, which calls back into this host for
          // document sync, willSave and formatting. Only serialize commands with each other.
          const dispatch = () =>
            this.dispatch(message, activateExtension).catch((error) => console.error(error));
          if (
            message.method === "dotdir/executeCommand" ||
            message.method === "dotdir/performCodeAction"
          ) {
            commands = Promise.all([queue, commands]).then(dispatch);
          } else if (
            message.method === "textDocument/onTypeFormatting" ||
            message.method === "textDocument/linkedEditingRange"
          ) {
            // Start after preceding document changes, but let subsequent typing
            // invalidate a slow result while the provider is still running.
            void queue.then(dispatch);
          } else {
            queue = queue.then(dispatch);
          }
        }
      }
    });
    const disconnect = () => {
      if (this.disconnected) return;
      this.disconnected = true;
      setTimeout(() => process.exit(), 700).unref();
      void this.stop()
        .catch((error: unknown) => console.error(error))
        .finally(() => process.exit());
    };
    process.stdin.on("end", disconnect);
    process.stdout.on("error", disconnect);
  }

  async dispatch(
    { id, method, params }: { id?: number; method: string; params: unknown },
    activateExtension: ActivateExtension,
  ) {
    const token = id === undefined ? undefined : new CancellationTokenSource();
    if (token && id !== undefined) this.requests.set(id, token);
    const isCommand = method === "dotdir/executeCommand" || method === "dotdir/performCodeAction";
    if (isCommand && id === undefined) throw Error("Missing command request ID");
    if (isCommand && id !== undefined)
      this.commandRequest = {
        id,
        token: token!.token,
        baseline: workspaceBaseline(this.documents),
      };
    try {
      const result = await messageContext.run({ command: id }, () =>
        this.handleWire(method, params, token?.token, activateExtension),
      );
      if (id !== undefined) this.send({ id, result: result ?? null });
    } catch (error) {
      if (id !== undefined) {
        const { message, stack } = errorDetails(error);
        this.send({ id, error: { code: -32603, message, data: { stack } } });
      } else
        this.send({
          method: "window/logMessage",
          params: {
            type: 1,
            message: error instanceof Error ? (error.stack ?? error.message) : String(error),
          },
        });
    } finally {
      if (isCommand) this.commandRequest = undefined;
      if (token) {
        if (id !== undefined) this.requests.delete(id);
        token.dispose();
      }
    }
  }

  publishCommands() {
    if (!this.activated || this.commandsQueued) return;
    this.commandsQueued = true;
    queueMicrotask(() => {
      this.commandsQueued = false;
      this.send({
        method: "dotdir/commandsChanged",
        params: { commands: this.registeredCommands!() },
      });
    });
  }

  async activate(activateExtension?: ActivateExtension) {
    if (!this.activating) {
      if (!activateExtension) throw Error("Missing extension activation handler");
      this.activating = messageContext.run({ activating: true }, () =>
        Promise.resolve().then(() => activateExtension(this.request, this.context(this.request))),
      );
      try {
        await this.activating;
        this.activated = true;
        this.publishCommands();
      } catch (error) {
        this.send({ method: "dotdir/activationFailed", params: errorDetails(error) });
      }
    }
  }

  // Rust serializes these method-specific parameters. Keep the wire assertion
  // here so internal callers and handlers are checked against LanguageParams.
  handleWire(
    method: string,
    params: unknown,
    token?: vscode.CancellationToken,
    activate?: ActivateExtension,
  ) {
    return this.handle(...([method, params, token, activate] as LanguageArgs));
  }
  async handle(...args: LanguageArgs) {
    const [method, params, providedToken, activateExtension] = args;
    const token = providedToken ?? new CancellationTokenSource().token;
    if (method === "initialize") {
      this.request = params.initializationOptions;
      publishCommandCatalog();
      this.configuration = this.request.configuration;
      this.configurationOverrides = this.request.configurationOverrides;
      this.folders = (params.workspaceFolders ?? []).map(
        (folder: { uri: string; name: string }, index: number) => ({
          uri: Uri.parse(folder.uri, true),
          name: folder.name,
          index,
        }),
      );
      return {
        capabilities: {
          textDocumentSync: { openClose: true, change: 2, save: { includeText: false } },
          hoverProvider: true,
          completionProvider: {},
          definitionProvider: true,
          implementationProvider: true,
          declarationProvider: true,
          typeDefinitionProvider: true,
        },
      };
    }
    if (method === "dotdir/configurationChanged" || method === "dotdir/userConfigurationChanged") {
      this.setConfiguration(params, method === "dotdir/userConfigurationChanged");
      return;
    }
    if (method === "dotdir/willSave") {
      const document = this.documents.get(params.textDocument.uri);
      if (document?.version !== params.textDocument.version) return [];
      return collectSaveEdits(document);
    }
    if (method === "dotdir/prepareCreate" || method === "dotdir/prepareDelete") {
      return this.prepareFileEdits(
        method.endsWith("Create") ? this.willCreate : this.willDelete,
        params.files.map((uri: string) => Uri.parse(uri, true)),
        token,
      );
    }
    if (method === "dotdir/didCreate" || method === "dotdir/didDelete") {
      (method.endsWith("Create") ? this.created : this.deleted).fire({
        files: params.files.map((uri: string) => Uri.parse(uri, true)),
      });
      return null;
    }
    if (method === "dotdir/prepareRename") return this.prepareRename(params.files, token);
    if (method === "dotdir/didRenameFiles") {
      const id = messageContext.getStore()?.command;
      if (id === undefined) throw Error("Missing rename request ID");
      return this.didRenameFiles(id, params.files);
    }
    if (method === "dotdir/restorePanel")
      return restorePanel(params, () => this.activate(activateExtension));
    if (method === "dotdir/uriCallback") {
      await this.activate(activateExtension);
      return deliverCallback(params.extension, params.uri);
    }
    if (method === "dotdir/activate") return this.activate(activateExtension);
    if (method === "dotdir/closeVirtualDocument") {
      this.virtualViews.delete(params.view);
      return;
    }
    if (method === "shutdown") {
      await this.stop();
      return;
    }
    if (method === "textDocument/didOpen") {
      const item = params.textDocument;
      const uri = Uri.parse(item.uri, true);
      const document = new TextDocument({ ...item, uri, fileName: uri.fsPath });
      // Nested VS Code getters have their own receiver.
      // oxlint-disable-next-line typescript/no-this-alias
      const session = this;
      const previousTab = this.tabGroup.activeTab;
      const tab = {
        input: new TabInputText(uri),
        label: basename(uri.path),
        isPinned: false,
        isPreview: false,
        group: this.tabGroup,
        get isActive() {
          return session.editor?.document === document;
        },
        get isDirty() {
          return document.isDirty;
        },
      };
      this.documents.set(item.uri, document);
      if (ownDiagnostics(item.uri).length) this.publish(item.uri);
      publishCommandCatalog();
      this.tabs.set(item.uri, tab);
      this.editor = this.textEditor(document, new Selection(0, 0, 0, 0));
      if (this.activated) this.open.fire(document);
      else await this.activate(activateExtension);
      if (!this.activated) return;
      if (!liveEditors)
        this.tabsChanged.fire({
          opened: [tab],
          closed: [],
          changed: previousTab ? [previousTab] : [],
        });
      if (!liveEditors) this.visibleEditorsChanged.fire(this.visibleEditors());
      if (!liveEditors) this.active.fire(this.editor);
      this.publishEditorProviders();
      this.send({ method: "dotdir/documentReady", params: { uri: item.uri } });
      return;
    }
    if (method === "textDocument/didChange") {
      const document = this.documents.get(params.textDocument.uri);
      if (!document || document.version >= params.textDocument.version) return;
      this.codeActions.delete(params.textDocument.uri);
      this.completionLists.delete(params.textDocument.uri);
      const contentChanges = params.contentChanges.map(
        ({ range, text }: { range?: WireRange; text: string }) => {
          const start = range ? document.offsetAt(range.start) : 0;
          const end = range ? document.offsetAt(range.end) : document.text.length;
          const change = {
            text,
            range: range
              ? makeRange(range)
              : new Range(document.positionAt(0), document.positionAt(end)),
            rangeOffset: start,
            rangeLength: end - start,
          };
          document.update(
            document.text.slice(0, start) + text + document.text.slice(end),
            params.textDocument.version,
          );
          return change;
        },
      );
      document.isDirty = true;
      this.change.fire({ document, contentChanges, reason: changeReason(params.dotdirHistory) });
      refreshInteractions();
      return;
    }
    if (method === "textDocument/didSave") {
      const document = this.documents.get(params.textDocument.uri);
      if (document) {
        document.isDirty = false;
        this.save.fire(document);
      }
      return;
    }
    if (method === "textDocument/didClose") {
      const { uri } = params.textDocument;
      const document = this.documents.get(uri);
      const tab = this.tabs.get(uri);
      if (!document || !tab) return;
      this.documents.delete(uri);
      this.lenses.delete(uri);
      for (const [id, item] of this.hints)
        if (item.document.uri.toString() === uri) this.hints.delete(id);
      publishCommandCatalog();
      this.tabs.delete(uri);
      this.codeActions.delete(uri);
      this.completionLists.delete(uri);
      document.isClosed = true;
      this.close.fire(document);
      const activeChanged = this.editor?.document === document;
      if (activeChanged) {
        const next = [...this.documents.values()].at(-1);
        this.editor = next && this.textEditor(next, new Selection(0, 0, 0, 0));
      }
      const activeTab = this.tabGroup.activeTab;
      if (!liveEditors)
        this.tabsChanged.fire({
          opened: [],
          closed: [tab],
          changed: activeChanged && activeTab ? [activeTab] : [],
        });
      if (!liveEditors) this.visibleEditorsChanged.fire(this.visibleEditors());
      if (activeChanged && !liveEditors) this.active.fire(this.editor);
      return;
    }
    if (method === "dotdir/executeCommand" || method === "dotdir/performCodeAction") {
      await this.activating;
      const document = this.documents.get(params.textDocument.uri);
      if (!document) throw new Error("The editor document is no longer open");
      const { anchor, active } = params;
      const selection = new Selection(anchor.line, anchor.character, active.line, active.character);
      const changed = this.editor?.document !== document;
      const request = this.commandRequest;
      if (!request) throw Error("Missing command context");
      request.document = document;
      this.editor = this.textEditor(document, selection);
      if (changed && !liveEditors) this.active.fire(this.editor);
      if (method === "dotdir/performCodeAction") await this.performCodeAction(params.action, token);
      else if (params.command === "dotdir.runHint" && params.hint)
        await this.runHint(document, params.hint.id, params.hint.part);
      else if (params.command === "dotdir.runLens" && params.lens)
        await this.runLens(document, params.lens);
      else if (params.command === "dotdir.colorPresentation") await chooseColor(this.editor, token);
      else if (
        params.command.startsWith("dotdir.hierarchy.") &&
        Object.hasOwn(hierarchyDirections, params.command.slice(17))
      )
        await browseHierarchy(
          {
            providers: this.providers,
            commandRequest: request,
            goToLocations: this.goToLocations.bind(this),
          },
          params.command.slice(17) as keyof typeof hierarchyDirections,
          document,
          selection.active,
          token,
        );
      else
        await this.commands.executeCommand(
          params.command,
          ...desktopCommandArguments(params.arguments ?? []),
        );
      const result = request.result;
      return result && { ...result, documentVersion: document.version };
    }
    if (method === "dotdir/openNavigationTarget") {
      const uri = Uri.parse(params.uri, true);
      if (!this.contentProviders.has(uri.scheme)) return false;
      const { line, character } = params.range.start;
      await this.showTextDocument(uri, {
        viewColumn: -2,
        preserveFocus: false,
        selection: new Range(line, character, line, character),
      });
      return true;
    }
    if (method === "dotdir/acceptInline") {
      const command = this.inlineCommands.get(params.id);
      this.inlineCommands.delete(params.id);
      if (command)
        await this.commands.executeCommand(command.command, ...(command.arguments ?? []));
      return null;
    }
    if (method === "textDocument/inlineCompletion") {
      await this.activating;
      const doc = this.documents.get(params.textDocument.uri);
      if (!doc) return [];
      const version = doc.version,
        position = new Position(params.position.line, params.position.character);
      const context = {
        triggerKind: params.context.triggerKind - 1,
        selectedCompletionInfo: undefined,
      };
      const results = [];
      const providers = this.providers.get("InlineCompletionItem") ?? [];
      for (const entry of providers) {
        if (!documentMatches(entry.selector, doc)) continue;
        const result = await entry.provider.provideInlineCompletionItems(
          doc,
          position,
          context,
          token,
        );
        if (token.isCancellationRequested || doc.version !== version) return [];
        if (!providers.has(entry)) continue;
        for (const item of result?.items ?? result ?? []) {
          const snippet =
            item.insertText != null &&
            typeof item.insertText === "object" &&
            typeof item.insertText.value === "string";
          let command;
          if (item.command) {
            const id = ++this.nextInline;
            this.inlineCommands.set(id, item.command);
            if (this.inlineCommands.size > 512)
              this.inlineCommands.delete(this.inlineCommands.keys().next().value!);
            command = { title: "", command: "dotdir.acceptInline", arguments: [id] };
          }
          results.push({
            insertText: snippet ? item.insertText.value : item.insertText,
            insertTextFormat: snippet ? 2 : 1,
            filterText: item.filterText,
            range: item.range,
            command,
          });
        }
      }
      return results;
    }
    if (method === "dotdir/semanticTokens") {
      await this.activating;
      const document = this.documents.get(params.textDocument.uri);
      const entry = document && this.semanticProvider(document);
      if (
        !entry ||
        document.version !== params.version ||
        this.semanticGeneration !== params.generation
      )
        return null;
      const { provider, legend, mode } = entry;
      const ticket = {};
      if (mode === "full") this.semanticRequests.set(document, ticket);
      const current = () =>
        !token.isCancellationRequested &&
        this.documents.get(params.textDocument.uri) === document &&
        document.version === params.version &&
        this.semanticGeneration === params.generation &&
        (mode === "range" || this.semanticRequests.get(document) === ticket);
      if (!current()) return null;
      const previous = this.semanticCache.get(document);
      let value: { data: ArrayLike<number>; resultId?: string } | null | undefined;
      if (mode === "range") {
        if (!params.range) throw Error("Expected semantic token range");
        value = await provider.provideDocumentRangeSemanticTokens(
          document,
          makeRange(params.range),
          token,
        );
      } else {
        if (
          previous?.generation === params.generation &&
          previous.provider === provider &&
          provider.provideDocumentSemanticTokensEdits
        ) {
          try {
            const delta = await provider.provideDocumentSemanticTokensEdits(
              document,
              previous.id,
              token,
            );
            if (!current()) return null;
            if (delta?.edits !== undefined) {
              const data = patchSemanticTokens(previous.data, delta.edits, legend);
              if (data) value = { data, resultId: delta.resultId };
            } else if (delta?.data) value = delta;
          } catch (error) {
            if (!current()) return null;
            console.warn("Requesting full semantic tokens after failed incremental update", error);
          }
        }
        if (!value) value = await provider.provideDocumentSemanticTokens(document, token);
      }
      if (!current()) return null;
      const data = Array.from(value?.data ?? []);
      if (mode === "full") {
        if (typeof value?.resultId === "string" && data.length % 5 === 0)
          this.semanticCache.set(document, {
            provider,
            generation: params.generation,
            id: value.resultId,
            data,
          });
        else this.semanticCache.delete(document);
      }
      return { language: document.languageId, legend, data };
    }
    if (method === "dotdir/visibleLenses") {
      await this.activating;
      return this.visibleLenses(params, token);
    }
    if (method === "inlayHint/resolve") return this.resolveHint(params.data.dotdirHint, token);
    if (method === "textDocument/inlayHint") {
      await this.activating;
      const document = this.documents.get(params.textDocument.uri);
      if (!document) return [];
      const version = document.version,
        generation = this.inlayGeneration;
      const providers = new Map<vscode.InlayHint, vscode.InlayHintsProvider>();
      const hints = await this.inlayHints(
        params.textDocument.uri,
        makeRange(params.range),
        token,
        providers,
      );
      if (
        document.version !== version ||
        generation !== this.inlayGeneration ||
        this.documents.get(params.textDocument.uri) !== document ||
        token.isCancellationRequested
      )
        return [];
      // Keep multiple viewports alive for split editors, with bounded retention.
      for (const [id, item] of this.hints)
        if (item.document.version !== item.version || item.generation !== generation)
          this.hints.delete(id);
      return hints.slice(0, 1500).map((hint) => {
        const id = ++this.nextHint;
        if (this.hints.size >= 8192) this.hints.delete(this.hints.keys().next().value!);
        this.hints.set(id, { document, version, generation, provider: providers.get(hint)!, hint });
        return this.wireHint(id);
      });
    }
    if (method === "textDocument/signatureHelp") {
      await this.activating;
      const uri = params.textDocument.uri;
      const doc = this.documents.get(uri);
      if (!doc) return null;
      const context = {
        ...(params.context ?? {
          triggerKind: 1,
          triggerCharacter: undefined,
          isRetrigger: false,
          activeSignatureHelp: undefined,
        }),
      };
      const previous = context.isRetrigger ? this.signatures.get(doc)?.help : undefined;
      if (previous) context.activeSignatureHelp = previous;
      const current = { help: previous };
      this.signatures.set(doc, current);
      const help = await this.signatureHelp(
        uri,
        new Position(params.position.line, params.position.character),
        token,
        context,
      );
      current.help = help;
      if (!help) return null;
      const signature = help.signatures[help.activeSignature ?? 0] ?? help.signatures[0];
      const parameter =
        signature.parameters?.[signature.activeParameter ?? help.activeParameter ?? 0]?.label;
      const label = signature.label;
      const start =
        typeof parameter === "string" ? label.indexOf(parameter, label.indexOf("(") + 1) : -1;
      const span = Array.isArray(parameter)
        ? parameter
        : start < 0
          ? undefined
          : [start, start + parameter.length];
      return { label, highlight: span?.map((offset) => Buffer.byteLength(label.slice(0, offset))) };
    }
    if (method === "dotdir/documentSymbols" || method === "dotdir/workspaceSymbols") {
      await this.activating;
      if (method === "dotdir/workspaceSymbols") this.symbolSearchToken = token;
      return this.symbolRows(
        method === "dotdir/documentSymbols" ? Uri.parse(params.textDocument.uri, true) : undefined,
        params.query ?? "",
        token,
      );
    }
    if (method === "dotdir/resolveWorkspaceSymbol") {
      const entry = this.symbolsToResolve.get(params.id);
      if (!entry) throw new Error("Search results changed. Search again.");
      const symbol =
        (await entry.provider.resolveWorkspaceSymbol(entry.symbol, token)) ?? entry.symbol;
      if (!symbol.location?.range) throw new Error("The provider returned no symbol location");
      return { uri: symbol.location.uri.toString(), range: symbol.location.range };
    }
    if (
      method === "textDocument/implementation" ||
      method === "textDocument/declaration" ||
      method === "textDocument/typeDefinition"
    ) {
      await this.activating;
      const targets = await this.navigationTargets(
        method,
        params.textDocument.uri,
        new Position(params.position.line, params.position.character),
        token,
      );
      return targets.map((item) =>
        item.targetUri
          ? { uri: item.targetUri.toString(), range: item.targetSelectionRange ?? item.targetRange }
          : { uri: item.uri.toString(), range: item.range },
      );
    }
    if (
      method === "textDocument/onTypeFormatting" ||
      method === "textDocument/linkedEditingRange"
    ) {
      await this.activating;
      const doc = this.documents.get(params.textDocument.uri);
      if (!doc) return null;
      const version = doc.version;
      const format = method === "textDocument/onTypeFormatting";
      const kind = format ? "OnTypeFormattingEdit" : "LinkedEditingRange";
      for (const item of this.providers.get(kind) ?? []) {
        if (
          !documentMatches(item.selector, doc) ||
          (format && !item.triggerCharacters.includes(params.ch))
        )
          continue;
        const position = new Position(params.position.line, params.position.character);
        const result = format
          ? await item.provider.provideOnTypeFormattingEdits(
              doc,
              position,
              params.ch,
              params.options,
              token,
            )
          : await item.provider.provideLinkedEditingRanges(doc, position, token);
        if (
          token.isCancellationRequested ||
          doc.version !== version ||
          this.documents.get(params.textDocument.uri) !== doc
        )
          return null;
        if (result)
          return format
            ? result
            : { ranges: result.ranges, wordPattern: editingPattern(result.wordPattern) };
      }
      return null;
    }
    if (method === "textDocument/formatting" || method === "textDocument/rangeFormatting") {
      await this.activating;
      return this.formatDocument(
        params.textDocument.uri,
        method === "textDocument/rangeFormatting" ? makeRange(params.range) : undefined,
        params.options,
        token,
      );
    }
    if (
      method === "textDocument/references" ||
      method === "textDocument/prepareRename" ||
      method === "dotdir/renameSymbol"
    ) {
      await this.activating;
      return this.symbolRequest(method, params, token);
    }
    if (method === "textDocument/codeAction") {
      await this.activating;
      return this.listCodeActions(params, token);
    }
    if (method === "completionItem/resolve") {
      if (!params.data) return null;
      const { uri, list, index } = params.data;
      const batch = this.completionLists.get(uri);
      if (!batch || batch.id !== list || !batch.items[index]) return null;
      const item = batch.items[index];
      if (!batch.resolved.has(index)) {
        batch.resolved.set(
          index,
          Promise.resolve(batch.provider.resolveCompletionItem(item, token))
            .then((resolved) => wireCompletionItem(resolved ?? item))
            .catch((error) => {
              batch.resolved.delete(index);
              throw error;
            }),
        );
      }
      const resolved = await batch.resolved.get(index);
      return this.completionLists.get(uri) === batch && !token.isCancellationRequested
        ? resolved
        : null;
    }
    if (method === "dotdir/selectionRanges") {
      const doc = this.documents.get(params.textDocument.uri);
      if (!doc) return [];
      const version = doc.version;
      for (const { selector, provider: p } of this.providers.get("SelectionRange") ?? []) {
        if (!documentMatches(selector, doc)) continue;
        const result = await p.provideSelectionRanges(doc, [asPoint(params.position)], token);
        if (token.isCancellationRequested || doc.version !== version) return [];
        const ranges = [],
          seen = new Set();
        for (
          let node = result?.[0];
          node && !seen.has(node) && ranges.length < 256;
          node = node.parent
        ) {
          seen.add(node);
          ranges.push(node.range);
        }
        if (ranges.length) return ranges;
      }
      return [];
    }
    if (
      method !== "textDocument/hover" &&
      method !== "textDocument/completion" &&
      method !== "textDocument/definition"
    )
      return;
    const selected = providerKinds.get(method);
    if (!selected) return;
    await this.activating;
    const document = this.documents.get(params.textDocument.uri);
    if (!document) return;
    const [kind, action] = selected;
    const position = new Position(params.position.line, params.position.character);
    if (kind === "Definition" && this.providers.has("DocumentLink")) {
      const link = await linkedDefinition(document, position, token);
      if (link) return link;
    }
    if (kind === "CompletionItem") this.completionLists.delete(params.textDocument.uri);
    const registrations = this.providers.get(kind);
    for (const registration of registrations ?? []) {
      const { selector, provider, triggerCharacters } = registration;
      if (!documentMatches(selector, document)) continue;
      let context: { triggerKind: number; triggerCharacter?: string } = {
        triggerKind: (params.context?.triggerKind ?? 1) - 1,
        triggerCharacter: params.context?.triggerCharacter,
      };
      if (
        kind === "CompletionItem" &&
        context.triggerKind === 1 &&
        !triggerCharacters.includes(context.triggerCharacter)
      ) {
        context = { triggerKind: 0 };
      }
      const version = document.version;
      const result = await provider[action](document, position, token, context);
      if (
        token.isCancellationRequested ||
        version !== document.version ||
        this.documents.get(params.textDocument.uri) !== document
      )
        return;
      if (result == null || !registrations.has(registration)) continue;
      if (kind !== "CompletionItem") return languageResult(kind, result);
      const items = Array.isArray(result) ? result : result.items;
      const uri = params.textDocument.uri;
      const list = ++this.nextCompletionList;
      const canResolve = typeof provider.resolveCompletionItem === "function";
      if (canResolve)
        this.completionLists.set(uri, {
          id: list,
          registration,
          provider,
          items,
          resolved: new Map(),
        });
      return {
        isIncomplete: !!result.isIncomplete,
        items: items.map((item: vscode.CompletionItem, index: number) => ({
          ...wireCompletionItem(item),
          data: canResolve ? { uri, list, index } : undefined,
        })),
      };
    }
  }
}

function makeRange({ start, end }: WireRange) {
  return new Range(start.line, start.character, end.line, end.character);
}

function languageResult(
  kind: string,
  result: vscode.Hover | vscode.Location | readonly (vscode.Location | vscode.LocationLink)[],
) {
  if (kind === "Hover" && "contents" in result) {
    const contents = Array.isArray(result.contents) ? result.contents : [result.contents];
    return {
      contents: {
        kind: "markdown",
        value: contents
          .map((item) => {
            if (typeof item === "string") return item;
            return "language" in item && item.language
              ? `\n\`\`\`${item.language}\n${item.value}\n\`\`\`\n`
              : item.value;
          })
          .join("\n\n"),
      },
      range: result.range,
    };
  }
  if (kind === "Definition" && !("contents" in result)) {
    const location = (item: vscode.Location | vscode.LocationLink) =>
      "targetUri" in item
        ? { ...item, targetUri: item.targetUri.toString() }
        : { uri: item.uri.toString(), range: item.range };
    return "uri" in result ? location(result) : result.map(location);
  }
}

function wireCompletionItem(item: vscode.CompletionItem) {
  const label = typeof item.label === "string" ? item.label : item.label.label;
  const insertion = item.insertText;
  const snippet = insertion != null && typeof insertion === "object";
  const insertText = snippet ? insertion.value : insertion;
  const replacement = insertText ?? label;
  const textEdit =
    item.range && "inserting" in item.range
      ? { insert: item.range.inserting, replace: item.range.replacing, newText: replacement }
      : item.range && { range: item.range, newText: replacement };
  return {
    label,
    kind: item.kind === undefined ? undefined : item.kind + 1,
    detail: item.detail,
    documentation:
      typeof item.documentation === "object"
        ? { kind: "markdown", value: item.documentation.value }
        : item.documentation,
    insertText,
    insertTextFormat: snippet ? 2 : 1,
    sortText: item.sortText,
    filterText: item.filterText,
    preselect: item.preselect,
    textEdit: item.textEdit ?? textEdit,
    additionalTextEdits: item.additionalTextEdits,
    commitCharacters: item.commitCharacters,
  };
}

export {
  LanguageSession,
  SemanticTokens,
  SemanticTokensBuilder,
  SemanticTokensLegend,
  chooseColor,
  documentMatches,
  interactions,
  providerKinds,
  refreshInteractions,
};
