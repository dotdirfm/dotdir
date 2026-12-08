import type * as vscode from 'vscode';
import { Position, Range, Selection } from './positions.js';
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
} from './vscode_host.js';
import { windowEvent } from './extension_window.js';
import { commandFileInterest } from './command_providers.js';
import { providerCommands, runProviderCommand } from './provider_commands.js';
import { commandLog } from './events.js';
class SnippetString {
  declare value: string;

  #next = 1;
  constructor(value = '') {
    this.value = value;
  }
  appendText(text: string) {
    this.value += text.replace(/[\\$}]/g, '\\$&');
    return this;
  }
  appendTabstop(number = this.#next++) {
    this.value += '$' + number;
    return this;
  }
  #nested(value: string | ((snippet: SnippetString) => void)) {
    const child = new SnippetString();
    child.#next = this.#next;
    if (typeof value === 'function') value(child);
    else child.appendText(value);
    this.#next = child.#next;
    return child.value;
  }
  appendPlaceholder(value: string | ((snippet: SnippetString) => void), number = this.#next++) {
    this.value += '${' + number + ':' + this.#nested(value) + '}';
    return this;
  }
  appendChoice(values: string[], number = this.#next++) {
    const choices = values.map((value) => value.replace(/[\\,|]/g, '\\$&'));
    this.value += '${' + number + '|' + choices.join(',') + '|}';
    return this;
  }
  appendVariable(name: string, fallback?: string | ((snippet: SnippetString) => void)) {
    this.value += '${' + name + (fallback === undefined ? '' : ':' + this.#nested(fallback)) + '}';
    return this;
  }
}

class MarkdownString {
  declare value: string;
  declare supportThemeIcons: boolean;

  constructor(value = '', supportThemeIcons = false) {
    this.value = value;
    this.supportThemeIcons = supportThemeIcons;
  }
  appendMarkdown(value: string) {
    this.value += value;
    return this;
  }
  appendText(value: string) {
    return this.appendMarkdown(value.replace(/[\\`*_{}[\]()#+.!<>~-]/g, '\\$&'));
  }
  appendCodeblock(value: string, language = '') {
    return this.appendMarkdown('\n```' + language + '\n' + value + '\n```\n');
  }
}

function enumValues(names: string[], first = 0) {
  return Object.fromEntries(
    names.flatMap((name: string, i: number) => [
      [name, first + i],
      [first + i, name],
    ]),
  );
}
const runtimeEnums = {
  UIKind: enumValues(['Desktop', 'Web'], 1),
  ExtensionMode: enumValues(['Production', 'Development', 'Test'], 1),
  SyntaxTokenType: enumValues(['Other', 'Comment', 'String', 'RegEx']),
  IndentAction: enumValues(['None', 'Indent', 'IndentOutdent', 'Outdent']),
  TextDocumentChangeReason: enumValues(['Undo', 'Redo'], 1),
};
function changeReason(action: string) {
  if (action === 'undo') return runtimeEnums.TextDocumentChangeReason.Undo;
  if (action === 'redo') return runtimeEnums.TextDocumentChangeReason.Redo;
}
const providerTypes = {
  InlineCompletionTriggerKind: enumValues(['Invoke', 'Automatic']),
  SemanticTokensEdit: class SemanticTokensEdit {
    declare start: number;
    declare deleteCount: number;
    declare data: Uint32Array | undefined;
    constructor(start: number, deleteCount: number, data: Uint32Array) {
      Object.assign(this, { start, deleteCount, data });
    }
  },
  SemanticTokensEdits: class SemanticTokensEdits {
    declare edits: vscode.SemanticTokensEdit[];
    declare resultId: string | undefined;
    constructor(edits: vscode.SemanticTokensEdit[], resultId: string) {
      Object.assign(this, { edits, resultId });
    }
  },
  Color: class Color {
    declare red: number;
    declare green: number;
    declare blue: number;
    declare alpha: number;
    constructor(red: number, green: number, blue: number, alpha: number) {
      Object.assign(this, { red, green, blue, alpha });
    }
  },
  ColorInformation: class ColorInformation {
    declare range: vscode.Range;
    declare color: vscode.Color;
    constructor(range: vscode.Range, color: vscode.Color) {
      Object.assign(this, { range, color });
    }
  },
  ColorPresentation: class ColorPresentation {
    declare label: string;
    constructor(label: string) {
      this.label = label;
    }
  },
  InlineCompletionItem: class InlineCompletionItem {
    declare insertText: string | vscode.SnippetString;
    declare range: vscode.Range;
    declare command: vscode.Command;
    constructor(
      insertText: string | vscode.SnippetString,
      range: vscode.Range,
      command: vscode.Command,
    ) {
      Object.assign(this, { insertText, range, command });
    }
  },
  InlineCompletionList: class InlineCompletionList {
    declare items: vscode.InlineCompletionItem[];
    constructor(items: vscode.InlineCompletionItem[] = []) {
      this.items = items;
    }
  },
  TextEditorCursorStyle: enumValues(
    ['Line', 'Block', 'Underline', 'LineThin', 'BlockOutline', 'UnderlineThin'],
    1,
  ),
  TextEditorLineNumbersStyle: enumValues(['Off', 'On', 'Relative', 'Interval']),
  TextEditorRevealType: enumValues(['Default', 'InCenter', 'InCenterIfOutsideViewport', 'AtTop']),
  MarkdownString,
  CodeActionKind: class CodeActionKind {
    declare static Source: CodeActionKind;
    declare value: string;

    constructor(value: string) {
      this.value = value;
    }
    append(value: string) {
      return new CodeActionKind([this.value, value].filter(Boolean).join('.'));
    }
    contains(kind: vscode.CodeActionKind) {
      return !this.value || kind.value === this.value || kind.value.startsWith(this.value + '.');
    }
    intersects(kind: vscode.CodeActionKind) {
      return this.contains(kind) || kind.contains(this);
    }
  },

  Diagnostic: class Diagnostic {
    declare range: vscode.Range;
    declare message: string;
    declare severity: vscode.DiagnosticSeverity;
    constructor(range: vscode.Range, message: string, severity = 0) {
      Object.assign(this, { range, message, severity });
    }
  },
  DiagnosticRelatedInformation: class DiagnosticRelatedInformation {
    declare location: vscode.Location;
    declare message: string;
    constructor(location: vscode.Location, message: string) {
      Object.assign(this, { location, message });
    }
  },
  CodeAction: class CodeAction {
    declare title: string;
    declare kind: vscode.CodeActionKind;
    constructor(title: string, kind: vscode.CodeActionKind) {
      Object.assign(this, { title, kind });
    }
  },
  CodeActionTriggerKind: enumValues(['Invoke', 'Automatic'], 1),
  CodeLens: class CodeLens {
    declare range: vscode.Range;
    declare command: vscode.Command;

    constructor(range: vscode.Range, command: vscode.Command) {
      this.range = range;
      this.command = command;
    }
    get isResolved() {
      return this.command !== undefined;
    }
  },
  InlayHint: class InlayHint {
    declare position: vscode.Position;
    declare label: string | vscode.InlayHintLabelPart[];
    declare kind: vscode.InlayHintKind;
    constructor(
      position: vscode.Position,
      label: string | vscode.InlayHintLabelPart[],
      kind: vscode.InlayHintKind,
    ) {
      Object.assign(this, { position, label, kind });
    }
  },
  InlayHintLabelPart: class InlayHintLabelPart {
    declare value: string;
    constructor(value: string) {
      this.value = value;
    }
  },
  InlayHintKind: enumValues(['Type', 'Parameter'], 1),
  SignatureHelp: class SignatureHelp {
    signatures = [];
    activeSignature = 0;
    activeParameter = 0;
  },
  SignatureInformation: class SignatureInformation {
    declare label: string;
    declare documentation: string | vscode.MarkdownString;
    parameters = [];
    constructor(label: string, documentation: string | vscode.MarkdownString) {
      Object.assign(this, { label, documentation });
    }
  },
  ParameterInformation: class ParameterInformation {
    declare label: string | [number, number];
    declare documentation: string | vscode.MarkdownString;
    constructor(label: string | [number, number], documentation: string | vscode.MarkdownString) {
      Object.assign(this, { label, documentation });
    }
  },
  SignatureHelpTriggerKind: enumValues(['Invoke', 'TriggerCharacter', 'ContentChange'], 1),
  DocumentSymbol: class DocumentSymbol {
    declare name: string;
    declare detail: string;
    declare kind: vscode.SymbolKind;
    declare range: vscode.Range;
    declare selectionRange: vscode.Range;
    children = [];
    constructor(
      name: string,
      detail: string,
      kind: vscode.SymbolKind,
      range: vscode.Range,
      selectionRange: vscode.Range,
    ) {
      Object.assign(this, { name, detail, kind, range, selectionRange });
    }
  },
  SymbolInformation: class SymbolInformation {
    declare containerName: string;
    declare location: vscode.Location;
    declare name: string;
    declare kind: vscode.SymbolKind;

    constructor(
      name: string,
      kind: vscode.SymbolKind,
      container: string,
      location: vscode.Location,
    );
    constructor(
      name: string,
      kind: vscode.SymbolKind,
      range: vscode.Range,
      uri?: vscode.Uri,
      containerName?: string,
    );
    constructor(
      name: string,
      kind: vscode.SymbolKind,
      container: string | vscode.Range,
      location?: vscode.Location | vscode.Uri,
      containerName = '',
    ) {
      if (typeof container === 'string') {
        if (!location || !('range' in location)) throw TypeError('Expected a symbol location');
        this.containerName = container;
        this.location = location;
      } else {
        const uri =
          location && 'scheme' in location ? location : api.window.activeTextEditor?.document.uri;
        if (!uri) throw Error('A symbol requires a URI when no editor is active');
        this.containerName = containerName;
        this.location = new api.Location(uri, container);
      }
      Object.assign(this, { name, kind });
    }
  },
  SymbolKind: enumValues([
    'File',
    'Module',
    'Namespace',
    'Package',
    'Class',
    'Method',
    'Property',
    'Field',
    'Constructor',
    'Enum',
    'Interface',
    'Function',
    'Variable',
    'Constant',
    'String',
    'Number',
    'Boolean',
    'Array',
    'Object',
    'Key',
    'Null',
    'EnumMember',
    'Struct',
    'Event',
    'Operator',
    'TypeParameter',
  ]),
  SymbolTag: { Deprecated: 1 },
  CompletionItem: class CompletionItem {
    declare label: string | vscode.CompletionItemLabel;
    declare kind: vscode.CompletionItemKind;
    constructor(label: string | vscode.CompletionItemLabel, kind: vscode.CompletionItemKind) {
      Object.assign(this, { label, kind });
    }
  },
  CompletionList: class CompletionList {
    declare items: vscode.CompletionItem[];
    declare isIncomplete: boolean;
    constructor(items: vscode.CompletionItem[] = [], isIncomplete = false) {
      Object.assign(this, { items, isIncomplete });
    }
  },
  SnippetTextEdit: class SnippetTextEdit {
    declare range: vscode.Range;
    declare snippet: vscode.SnippetString;

    static replace(range: vscode.Range, snippet: vscode.SnippetString) {
      return new this(range, snippet);
    }
    static insert(position: vscode.Position, snippet: vscode.SnippetString) {
      return new this(new Range(position, position), snippet);
    }
    constructor(range: vscode.Range, snippet: vscode.SnippetString) {
      Object.assign(this, { range, snippet });
    }
  },
  SnippetString,
  Hover: class Hover {
    declare contents: Array<vscode.MarkdownString | vscode.MarkedString>;
    declare range: vscode.Range;
    constructor(
      contents:
        | vscode.MarkdownString
        | vscode.MarkedString
        | Array<vscode.MarkdownString | vscode.MarkedString>,
      range: vscode.Range,
    ) {
      Object.assign(this, { contents, range });
    }
  },
  Location: class Location {
    declare uri: vscode.Uri;
    declare range: vscode.Range;
    constructor(uri: vscode.Uri, range: vscode.Range | vscode.Position) {
      Object.assign(this, {
        uri,
        range: range instanceof Position ? new Range(range, range) : range,
      });
    }
  },
  DiagnosticSeverity: enumValues(['Error', 'Warning', 'Information', 'Hint']),
  DiagnosticTag: enumValues(['Unnecessary', 'Deprecated'], 1),
  CompletionTriggerKind: enumValues([
    'Invoke',
    'TriggerCharacter',
    'TriggerForIncompleteCompletions',
  ]),
  CompletionItemKind: enumValues([
    'Text',
    'Method',
    'Function',
    'Constructor',
    'Field',
    'Variable',
    'Class',
    'Interface',
    'Module',
    'Property',
    'Unit',
    'Value',
    'Enum',
    'Keyword',
    'Snippet',
    'Color',
    'File',
    'Reference',
    'Folder',
    'EnumMember',
    'Constant',
    'Struct',
    'Event',
    'Operator',
    'TypeParameter',
  ]),
  CompletionItemTag: enumValues(['Deprecated'], 1),
};
for (const [name, value] of Object.entries({
  Empty: '',
  QuickFix: 'quickfix',
  Refactor: 'refactor',
  RefactorExtract: 'refactor.extract',
  RefactorInline: 'refactor.inline',
  RefactorRewrite: 'refactor.rewrite',
  Source: 'source',
  SourceOrganizeImports: 'source.organizeImports',
  SourceFixAll: 'source.fixAll',
  Notebook: 'notebook',
}))
  (providerTypes.CodeActionKind as typeof providerTypes.CodeActionKind & Record<string, unknown>)[
    name
  ] = new providerTypes.CodeActionKind(value);
let remoteCommands = new Set<string>();
let commandCatalogQueued = false;
let nextWindowRequest = 0;
const windowRequests = new Map();
const missingCommand = Symbol('missing command');

function publishCommandCatalog() {
  if (commandCatalogQueued) return;
  commandCatalogQueued = true;
  queueMicrotask(() => {
    commandCatalogQueued = false;
    windowEvent({
      kind: 'catalog',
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
  | { type: 'undefined' }
  | { type: 'uri' | 'bytes'; value: string }
  | { type: 'position'; value: [number, number] }
  | { type: 'selection' | 'range'; value: [Packed, Packed] }
  | { type: 'workspaceEdit'; value: Packed }
  | { type: 'object'; name?: string; value: [string, Packed][] };
function pack(value: unknown): Packed {
  if (value === undefined) return { type: 'undefined' };
  if (
    value === null ||
    typeof value === 'string' ||
    typeof value === 'boolean' ||
    typeof value === 'number'
  )
    return value;
  if (value instanceof Uri) return { type: 'uri', value: value.toString() };
  if (value instanceof Position) return { type: 'position', value: [value.line, value.character] };
  if (value instanceof Selection)
    return { type: 'selection', value: [pack(value.anchor), pack(value.active)] };
  if (value instanceof Range) return { type: 'range', value: [pack(value.start), pack(value.end)] };
  if (value instanceof Uint8Array)
    return { type: 'bytes', value: Buffer.from(value).toString('base64') };
  if (Array.isArray(value)) return value.map(pack);
  if (typeof value !== 'object') throw new TypeError('Unsupported extension command argument');
  if (value instanceof WorkspaceEdit)
    return {
      type: 'workspaceEdit',
      value: pack(
        value.operations.map((op) => (op.text ? { entries: [...op.text.values()] } : op)),
      ),
    };
  const name = Object.entries(providerTypes).find(
    ([, ctor]) => typeof ctor === 'function' && value instanceof ctor,
  )?.[0];
  return {
    type: 'object',
    name: name ?? (value instanceof TextEdit ? 'TextEdit' : undefined),
    value: Object.entries(value).map(([k, v]) => [k, pack(v)]),
  };
}
function unpack(data: unknown): unknown {
  if (data === null || typeof data !== 'object') return data;
  if (Array.isArray(data)) return data.map(unpack);
  if (!('type' in data)) throw Error('Missing extension command result type');
  const v = 'value' in data ? data.value : undefined;
  const invalid = () => new TypeError('Invalid extension command result: ' + String(data.type));

  switch (data.type) {
    case 'undefined':
      return undefined;
    case 'uri':
      if (typeof v !== 'string') throw invalid();
      return Uri.parse(v);
    case 'position':
      if (!Array.isArray(v) || v.length !== 2 || !v.every(Number.isInteger)) throw invalid();
      return new Position(v[0], v[1]);
    case 'range':
    case 'selection': {
      if (!Array.isArray(v) || v.length !== 2) throw invalid();
      const [a, b] = v.map(unpack);
      if (!(a instanceof Position && b instanceof Position)) throw invalid();
      return data.type === 'range' ? new Range(a, b) : new Selection(a, b);
    }
    case 'bytes':
      if (typeof v !== 'string') throw invalid();
      return Uint8Array.from(Buffer.from(v, 'base64'));
    case 'workspaceEdit': {
      const edit = new WorkspaceEdit();
      const operations = unpack(v);
      if (!Array.isArray(operations)) throw invalid();
      for (const op of operations) {
        if (!op || typeof op !== 'object') throw invalid();
        if (op.entries) for (const [uri, edits] of op.entries) edit.set(uri, edits);
        else edit.operations.push(op);
      }
      return edit;
    }
    case 'object': {
      if (!Array.isArray(v)) throw invalid();
      const obj = Object.fromEntries(
        v.map((pair: unknown) => {
          if (!Array.isArray(pair) || pair.length !== 2 || typeof pair[0] !== 'string')
            throw invalid();
          return [pair[0], unpack(pair[1])];
        }),
      );
      const name = 'name' in data ? data.name : undefined;
      const ctor =
        name === 'TextEdit'
          ? TextEdit
          : typeof name === 'string' &&
            Object.hasOwn(providerTypes, name) &&
            Reflect.get(providerTypes, name);
      if (typeof ctor === 'function') Object.setPrototypeOf(obj, ctor.prototype);
      return obj;
    }
    default:
      throw new Error('Unsupported extension command result');
  }
}
function windowRequest<T = unknown>(event: Record<string, unknown> & { kind: string }): Promise<T> {
  if (event.kind === 'document') {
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
    kind: 'route',
    command,
    args: pack(args),
    uri: uri?.toString(),
    path: uri?.scheme === 'file' ? uri.fsPath : undefined,
  });
}
async function invokeRemote(event: { command: string; args: unknown; id: number }) {
  try {
    const args = unpack(event.args);
    if (!Array.isArray(args)) throw TypeError('Expected extension command arguments');
    const value = await executeLocalCommand(event.command, args);
    windowEvent({ kind: 'result', id: event.id, value: pack(value) });
  } catch (error) {
    windowEvent({
      kind: 'result',
      id: event.id,
      error: error instanceof Error ? error.message : String(error),
    });
  }
}
async function executeLocalCommand(id: string, args: unknown[]) {
  if (languageSession && Object.hasOwn(providerCommands, id)) return runProviderCommand(id, args);
  let entry = registered.get(id);
  if (!entry && contributed.has(id)) {
    await activatePackage(contributed.get(id), extensions.get(commandLog.getStore() ?? ''));
    entry = registered.get(id);
  }
  if (!entry) throw new Error('Unsupported command ' + id);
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

export {
  MarkdownString,
  changeReason,
  commandResponse,
  enumValues,
  executeLocalCommand,
  invokeRemote,
  missingCommand,
  providerTypes,
  publishCommandCatalog,
  remoteCommands,
  routeCommand,
  runtimeEnums,
  windowRequest,
  windowRequests,
};
