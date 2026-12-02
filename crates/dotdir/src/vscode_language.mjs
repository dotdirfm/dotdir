import { existsSync, mkdirSync, renameSync, rmSync, watch, writeFileSync } from 'node:fs';
import * as fs from 'node:fs/promises';
import { matchesGlob } from 'node:path';
import { randomUUID } from 'node:crypto';

class MarkdownString {
  constructor(value = '') { this.value = value; }
  appendMarkdown(value) { this.value += value; return this; }
  appendText(value) { return this.appendMarkdown(value.replace(/[\\`*_{}\[\]()#+.!<>~-]/g, '\\$&')); }
  appendCodeblock(value, language = '') { return this.appendMarkdown('\n```' + language + '\n' + value + '\n```\n'); }
}

class SemanticTokensLegend {
  constructor(tokenTypes, tokenModifiers = []) { Object.assign(this, { tokenTypes, tokenModifiers }); }
}

class SemanticTokens {
  constructor(data, resultId) { Object.assign(this, { data, resultId }); }
}

class SemanticTokensBuilder {
  constructor(legend) { this.legend = legend; this.tokens = []; }

  push(line, character, length, type, modifiers = 0) {
    if (typeof line !== 'number') {
      const range = line;
      type = this.legend?.tokenTypes.indexOf(character) ?? -1;
      if (type < 0 || !range.isSingleLine) throw new Error('Invalid semantic token type or range');
      modifiers = 0;
      for (const name of length ?? []) {
        const index = this.legend.tokenModifiers.indexOf(name);
        if (index < 0 || index >= 32) throw new Error('Invalid semantic token modifier: ' + name);
        modifiers |= 1 << index;
      }
      line = range.start.line;
      character = range.start.character;
      length = range.end.character - character;
    }
    this.tokens.push([line, character, length, type, modifiers]);
  }

  build(resultId) {
    const data = new Uint32Array(this.tokens.length * 5);
    let lastLine = 0, lastCharacter = 0, index = 0;
    for (const [line, character, length, type, modifiers] of this.tokens.sort((a, b) => a[0] - b[0] || a[1] - b[1])) {
      data.set([line - lastLine, line === lastLine ? character - lastCharacter : character, length, type, modifiers], index);
      lastLine = line;
      lastCharacter = character;
      index += 5;
    }
    return new SemanticTokens(data, resultId);
  }
}

class TabInputText {
  constructor(uri) { this.uri = uri; }
}

function enumValues(names, first = 0) {
  return Object.fromEntries(names.flatMap((name, i) => [[name, first + i], [first + i, name]]));
}

const emptyEvent = () => new Disposable(() => {});

// Keep extension-owned test items and profiles in memory even without a test explorer UI.
function testItems(parent) {
  const items = new Map();
  return {
    get size() { return items.size; },
    get: id => items.get(id),
    forEach(callback, thisArg) { items.forEach(item => callback.call(thisArg, item, this)); },
    [Symbol.iterator]: () => items.entries(),
    add(item) {
      this.delete(item.id);
      item.parent = parent;
      items.set(item.id, item);
    },
    delete(id) {
      const item = items.get(id);
      if (item) item.parent = undefined;
      items.delete(id);
    },
    replace(next) {
      for (const id of items.keys()) this.delete(id);
      for (const item of next) this.add(item);
    }
  };
}

function createTestController(id, label) {
  const items = testItems();
  const profiles = new Set();
  return {
    id, label, items,
    createTestItem(id, label, uri) {
      const item = { id, label, uri, tags: [], canResolveChildren: false, busy: false };
      item.children = testItems(item);
      return item;
    },
    createRunProfile(label, kind, runHandler, isDefault = false, tag, supportsContinuousRun = false) {
      const profile = { label, kind, runHandler, isDefault, tag, supportsContinuousRun,
        dispose: () => profiles.delete(profile) };
      profiles.add(profile);
      return profile;
    },
    dispose() { items.replace([]); profiles.clear(); }
  };
}
const providerKinds = new Map([
  ['textDocument/hover', ['Hover', 'provideHover']],
  ['textDocument/completion', ['CompletionItem', 'provideCompletionItems']],
  ['textDocument/definition', ['Definition', 'provideDefinition']]
]);

const navigationProviders = {
  'textDocument/implementation': ['Implementation', 'provideImplementation'],
  'textDocument/typeDefinition': ['TypeDefinition', 'provideTypeDefinition']
};

function documentScore(selector, document) {
  if (Array.isArray(selector)) return selector.reduce((best, item) => Math.max(best, documentScore(item, document)), 0);
  if (typeof selector === 'string') return selector === document.languageId ? 10 : selector === '*' ? 5 : 0;
  if (!selector) return 0;
  let score = 0;
  for (const [filter, actual] of [[selector.language, document.languageId], [selector.scheme, document.uri.scheme]]) {
    if (!filter) continue;
    if (filter !== '*' && filter !== actual) return 0;
    score = Math.max(score, filter === '*' ? 5 : 10);
  }
  if (selector.pattern) return pathMatches(selector.pattern, document.uri.fsPath) ? 10 : 0;
  return score;
}

function documentMatches(selector, document) { return documentScore(selector, document) > 0; }

function pathMatches(glob, path) {
  if (typeof glob !== 'string') {
    const base = glob.baseUri?.fsPath ?? glob.base;
    if (!base) return false;
    path = relative(base, path);
    if (path === '..' || path.startsWith('..' + sep) || isAbsolute(path)) return false;
    glob = glob.pattern;
  }
  return matchesGlob(path.split(sep).join('/'), glob) || (isAbsolute(path) && matchesGlob(path.slice(1).split(sep).join('/'), glob));
}

function memento(directory, filename) {
  const path = resolve(directory, filename);
  const read = () => {
    try { return JSON.parse(readFileSync(path, 'utf8')); } catch { return {}; }
  };
  let data = read();
  return {
    get: (key, fallback) => Object.hasOwn(data, key) ? data[key] : fallback,
    keys: () => Object.keys(data),
    async update(key, value) {
      const updated = read();
      if (value === undefined) delete updated[key];
      else Object.defineProperty(updated, key, { value, enumerable: true, configurable: true, writable: true });
      mkdirSync(directory, { recursive: true });
      const temporary = resolve(directory, filename + '.' + randomUUID());
      try {
        writeFileSync(temporary, JSON.stringify(updated), { mode: 0o600 });
        renameSync(temporary, path);
      } finally {
        rmSync(temporary, { force: true });
      }
      data = updated;
    },
    setKeysForSync() {}
  };
}

class LanguageSession {
  symbolsToResolve = new Map();
  nextSymbol = 0;
  inlayGeneration = 0;
  semanticGeneration = 0;
  signatures = new WeakMap();
  documents = new Map();
  tabs = new Map();
  providers = new Map();
  open = new EventEmitter();
  change = new EventEmitter();
  close = new EventEmitter();
  save = new EventEmitter();
  willRename = new EventEmitter();
  renamed = new EventEmitter();
  beforeWorkspaceWrite = new EventEmitter();
  active = new EventEmitter();
  tabsChanged = new EventEmitter();
  visibleEditorsChanged = new EventEmitter();
  configurationChanged = new EventEmitter();
  contentProviders = new Map();
  virtualViews = new Map();
  nextVirtualView = 0;
  virtualShowQueue = Promise.resolve();
  readers = new Set();
  diagnosticCollections = new Set();
  folders = [];
  requests = new Map();
  codeActions = new Map();
  // Keep the provider's original instances (including language-client conversion metadata).
  completionLists = new Map();
  nextCompletionList = 0;
  nextCodeAction = 0;

  nextEdit = 0;
  editReplies = new Map();

  textEditor(document, selection) {
    const session = this;
    return {
      document, selection, viewColumn: 1,
      get selections() { return [this.selection]; },
      async edit(callback) {
        const command = session.commandRequest;
        if (!command || session.editor !== this || command.document !== document) return false;
        const edits = collectEditorEdits(document, callback);
        if (!edits.length) return true;
        const id = 'editor-edit:' + (++session.nextEdit);
        return new Promise(resolve => {
          session.editReplies.set(id, resolve);
          session.send({id, method:'dotdir/editorEdit', params: {
            command: command.id, uri: document.uri.toString(), version: document.version, edits
          }});
        });
      }
    };
  }

  constructor(api) {
    this.commands = api.commands;
    const session = this;
    const group = {
      get activeTab() {
        return session.editor && session.tabs.get(session.editor.document.uri.toString());
      },
      get tabs() { return [...session.tabs.values()]; },
      isActive: true,
      viewColumn: 1
    };
    this.tabGroup = group;
    Object.assign(api.window, {
      onDidChangeActiveTextEditor: this.active.event,
      onDidChangeVisibleTextEditors: this.visibleEditorsChanged.event,
      onDidChangeTextEditorSelection: emptyEvent,
      onDidOpenTerminal: emptyEvent, onDidCloseTerminal: emptyEvent,
      onDidStartTerminalShellExecution: emptyEvent, onDidEndTerminalShellExecution: emptyEvent,
      tabGroups: { all: [group], activeTabGroup: group, onDidChangeTabs: this.tabsChanged.event, onDidChangeTabGroups: emptyEvent },
      createStatusBarItem: () => ({ show() {}, hide() {}, dispose() {} }),
      registerTreeDataProvider: emptyEvent,
      createTreeView: () => ({
        visible: false, selection: [],
        onDidChangeVisibility: emptyEvent, onDidChangeSelection: emptyEvent,
        onDidExpandElement: emptyEvent, onDidCollapseElement: emptyEvent,
        reveal: async () => {}, dispose() {}
      }),
      createTextEditorDecorationType: () => new Disposable(() => {}),
      showTextDocument: (value, options, preserveFocus) => this.showTextDocument(value, options, preserveFocus),
      setStatusBarMessage: message => { console.error(message); return emptyEvent(); },

      withProgress: (_options, task) => this.trackRenameTask(task({ report() {} }, new CancellationTokenSource().token))
    });
    Object.defineProperties(api.window, {
      activeTextEditor: { get: () => session.editor },
      visibleTextEditors: { get: () => session.visibleEditors() }
    });
    Object.assign(api.workspace, {
      applyEdit: edit => {
        const owner = messageContext.getStore()?.rename ?? this.commandRequest;
        return this.trackRenameTask(this.applyWorkspaceEdit(edit, owner?.baseline)
          .then(() => true, error => { console.error(error); return false; }));
      },
      notebookDocuments: [],
      onDidOpenNotebookDocument: emptyEvent,
      onDidCloseNotebookDocument: emptyEvent,
      onDidChangeNotebookDocument: emptyEvent,
      onDidSaveNotebookDocument: emptyEvent,
      onDidOpenTextDocument: this.open.event,
      onDidChangeTextDocument: this.change.event,
      onDidCloseTextDocument: this.close.event,
      onDidSaveTextDocument: this.save.event,
      onDidChangeConfiguration: this.configurationChanged.event,
      onDidChangeWorkspaceFolders: emptyEvent,
      onDidCreateFiles: emptyEvent,
      onDidDeleteFiles: emptyEvent,
      onDidRenameFiles: this.renameEvent(this.renamed),
      onWillRenameFiles: this.renameEvent(this.willRename),
      onWillCreateFiles: emptyEvent,
      onWillDeleteFiles: emptyEvent,
      getConfiguration: (section, scope) => getConfiguration(
        section, session.configuration, session.configurationOverrides,
        { ...Object.fromEntries((session.workspaceConfiguration?.keys() ?? []).map(k => [k, session.workspaceConfiguration.get(k)])), ...session.request?.workspaceOverrides },
        scope?.languageId ?? session.documents.get((scope?.uri ?? scope)?.toString())?.languageId,
        (key, value, target, language) => session.updateConfiguration(key, value, target, language),
        session.request?.excludedWorkspaceKeys ?? (session.request?.isTrusted ? [] : session.request?.restrictedConfigurations)
      ),
      getWorkspaceFolder: uri => session.folders.find(folder => {
        if (uri.scheme !== folder.uri.scheme) return false;
        const path = relative(folder.uri.fsPath, uri.fsPath);
        return path !== '..' && !path.startsWith('..' + sep) && !isAbsolute(path);
      }),
      createFileSystemWatcher: (...args) => session.watcher(...args),
      findFiles: (...args) => session.findFiles(...args),
      registerTextDocumentContentProvider(scheme, provider) {
        if (session.contentProviders.has(scheme)) throw new Error('Content provider already registered for ' + scheme);
        session.contentProviders.set(scheme, provider);
        const changes = provider.onDidChange?.(uri => {
          for (const view of session.virtualViews.values()) {
            if (view.uri.toString() !== uri.toString()) continue;
            view.dirty = true;
            if (view.open) void session.refreshVirtualView(view).catch(error => console.error(error));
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
      openTextDocument: async value => {
        const uri = typeof value === 'string' ? Uri.file(value) : value;
        const existing = session.documents.get(uri.toString());
        if (existing) return existing;
        const provider = session.contentProviders.get(uri.scheme);
        const text = provider
          ? await provider.provideTextDocumentContent(uri, new CancellationTokenSource().token)
          : Buffer.from(await api.workspace.fs.readFile(uri)).toString('utf8');
        return new TextDocument({ fileName: uri.fsPath, uri, text, version: 1, languageId: 'plaintext' });
      },

    });
    Object.defineProperties(api.workspace, {
      workspaceFolders: { get: () => session.folders },
      rootPath: { get: () => session.folders[0]?.uri.fsPath },
      textDocuments: { get: () => [...session.documents.values()] }
    });
    api.tasks = { registerTaskProvider: () => new Disposable(() => {}) };
    api.tests = { createTestController };
    api.TestRunProfileKind = { Run: 1, Debug: 2, Coverage: 3 };
    // Language extensions may register debug adapters alongside their editor providers.
    api.debug = {
      registerDebugConfigurationProvider: emptyEvent,
      registerDebugAdapterDescriptorFactory: emptyEvent,
      registerDebugAdapterTrackerFactory: emptyEvent,
      onDidStartDebugSession: emptyEvent,
      onDidTerminateDebugSession: emptyEvent
    };
    Object.assign(api.env, {
      appName: 'DotDir', appHost: 'desktop', uriScheme: 'dotdir', uiKind: 1,
      isTelemetryEnabled: false, onDidChangeTelemetryEnabled: emptyEvent,
      createTelemetryLogger: () => ({
        isUsageEnabled: false, isErrorsEnabled: false, onDidChangeEnableStates: emptyEvent,
        logUsage() {}, logError() {}, dispose() {}
      })
    });
    api.languages = new Proxy({
      registerWorkspaceSymbolProvider: provider => this.register('WorkspaceSymbol', undefined, provider, []),
      match: documentScore,
      createDiagnosticCollection: name => this.diagnostics(name),
      setLanguageConfiguration: () => new Disposable(() => {}),
      createLanguageStatusItem: id => ({ id, dispose() {} })
    }, {
      get: (target, key) => {
        if (Object.hasOwn(target, key)) return target[key];
        if (typeof key === 'string' && /^register[A-Z]\w*Provider$/.test(key)) {
          return (selector, provider, ...args) => this.register(key.slice(8, -8), selector, provider, args);
        }
      }
    });
    Object.assign(api, {
      version: '1.105.0',
      CodeActionKind: class CodeActionKind {
        constructor(value) { this.value = value; }
        append(value) { return new this.constructor([this.value, value].filter(Boolean).join('.')); }
        contains(kind) { return !this.value || kind.value === this.value || kind.value.startsWith(this.value + '.'); }
        intersects(kind) { return this.contains(kind) || kind.contains(this); }
      },

      TreeItem: class TreeItem {
        constructor(value, collapsibleState = 0) {
          if (typeof value === 'string') this.label = value;
          else this.resourceUri = value;
          this.collapsibleState = collapsibleState;
        }
      },
      TreeItemCollapsibleState: enumValues(['None', 'Collapsed', 'Expanded']),
      Disposable, EventEmitter, CancellationTokenSource, MarkdownString, TabInputText,
      SemanticTokensLegend, SemanticTokens, SemanticTokensBuilder,
      CancellationError: class CancellationError extends Error {},
      Diagnostic: class Diagnostic { constructor(range, message, severity = 0) { Object.assign(this, { range, message, severity }); } },
      DiagnosticRelatedInformation: class DiagnosticRelatedInformation { constructor(location, message) { Object.assign(this, { location, message }); } },
      CodeAction: class CodeAction { constructor(title, kind) { Object.assign(this, { title, kind }); } },
      CodeActionTriggerKind: enumValues(['Invoke', 'Automatic'], 1),
      InlayHint: class InlayHint { constructor(position, label, kind) { Object.assign(this, { position, label, kind }); } },
      InlayHintLabelPart: class InlayHintLabelPart { constructor(value) { this.value = value; } },
      InlayHintKind: enumValues(['Type', 'Parameter'], 1),
      SignatureHelp: class SignatureHelp { signatures = []; activeSignature = 0; activeParameter = 0; },
      SignatureInformation: class SignatureInformation { parameters = []; constructor(label, documentation) { Object.assign(this, { label, documentation }); } },
      ParameterInformation: class ParameterInformation { constructor(label, documentation) { Object.assign(this, { label, documentation }); } },
      SignatureHelpTriggerKind: enumValues(['Invoke', 'TriggerCharacter', 'ContentChange'], 1),
      DocumentSymbol: class DocumentSymbol { children = []; constructor(name, detail, kind, range, selectionRange) { Object.assign(this, { name, detail, kind, range, selectionRange }); } },
      SymbolInformation: class SymbolInformation {
        constructor(name, kind, container, location, containerName) {
          if (container instanceof Range) { this.containerName = containerName; this.location = new api.Location(location, container); }
          else { this.containerName = container; this.location = location; }
          Object.assign(this, { name, kind });
        }
      },
      SymbolKind: enumValues(['File','Module','Namespace','Package','Class','Method','Property','Field','Constructor','Enum','Interface','Function','Variable','Constant','String','Number','Boolean','Array','Object','Key','Null','EnumMember','Struct','Event','Operator','TypeParameter']),
      SymbolTag: { Deprecated: 1 },
      CompletionItem: class CompletionItem { constructor(label, kind) { Object.assign(this, { label, kind }); } },
      CompletionList: class CompletionList { constructor(items = [], isIncomplete = false) { Object.assign(this, { items, isIncomplete }); } },
      SnippetTextEdit: class SnippetTextEdit {
        constructor(range, snippet) { Object.assign(this, {range, snippet}); }
      },
      SnippetString: class SnippetString { constructor(value = '') { this.value = value; } },
      Hover: class Hover { constructor(contents, range) { Object.assign(this, { contents, range }); } },
      Location: class Location { constructor(uri, range) { Object.assign(this, { uri, range: range instanceof Position ? new Range(range, range) : range }); } },
      RelativePattern: class RelativePattern {
        constructor(base, pattern) {
          this.baseUri = typeof base === 'string' ? Uri.file(base) : base.uri ?? base;
          this.base = this.baseUri.fsPath;
          this.pattern = pattern;
        }
      },
      DiagnosticSeverity: enumValues(['Error', 'Warning', 'Information', 'Hint']),
      DiagnosticTag: enumValues(['Unnecessary', 'Deprecated'], 1),
      CompletionTriggerKind: enumValues(['Invoke', 'TriggerCharacter', 'TriggerForIncompleteCompletions']),
      CompletionItemKind: enumValues(['Text','Method','Function','Constructor','Field','Variable','Class','Interface','Module','Property','Unit','Value','Enum','Keyword','Snippet','Color','File','Reference','Folder','EnumMember','Constant','Struct','Event','Operator','TypeParameter']),
      CompletionItemTag: enumValues(['Deprecated'], 1),
      FileType: { Unknown: 0, File: 1, Directory: 2, SymbolicLink: 64 },
      FileChangeType: { Changed: 1, Created: 2, Deleted: 3 },
      ExtensionMode: { Production: 1, Development: 2, Test: 3 },
      UIKind: { Desktop: 1, Web: 2 },
      LogLevel: { Off: 0, Trace: 1, Debug: 2, Info: 3, Warning: 4, Error: 5 },
      StatusBarAlignment: { Left: 1, Right: 2 },
      LanguageStatusSeverity: enumValues(['Information', 'Warning', 'Error']),
      IndentAction: enumValues(['None', 'Indent', 'IndentOutdent', 'Outdent']),
      TextDocumentChangeReason: enumValues(['Undo', 'Redo'], 1),
      ProgressLocation: { SourceControl: 1, Window: 10, Notification: 15 },
      ConfigurationTarget: { Global: 1, Workspace: 2, WorkspaceFolder: 3 },
      QuickPickItemKind: { Separator: -1, Default: 0 }
    });
    for (const [name, value] of Object.entries({
      Empty: '', QuickFix: 'quickfix', Refactor: 'refactor', RefactorExtract: 'refactor.extract',
      RefactorInline: 'refactor.inline', RefactorRewrite: 'refactor.rewrite', Source: 'source',
      SourceOrganizeImports: 'source.organizeImports', SourceFixAll: 'source.fixAll', Notebook: 'notebook'
    })) api.CodeActionKind[name] = new api.CodeActionKind(value);
    // These value types are subclassed when language clients load. Providers
    // for their corresponding features are registered independently here.
    for (const name of ['CallHierarchyItem', 'CodeLens', 'DocumentLink', 'TypeHierarchyItem']) {
      api[name] = class {};
    }
  }

  context(request) {
    const hash = value => createHash('sha256').update(value).digest('hex');
    const storage = resolve(request.storage, hash(request.extension));
    const root = this.folders[0]?.uri.fsPath;
    const workspace = resolve(storage, 'workspace', hash(root ?? ''));
    const configuration = resolve(storage, 'workspace', hash(root ?? process.cwd()));
    this.workspaceConfiguration = memento(configuration, 'configuration.json');
    return {
      extensionMode: 1,
      globalStorageUri: Uri.file(storage), storageUri: Uri.file(workspace),
      logUri: Uri.file(resolve(storage, 'logs')),
      globalState: memento(storage, 'state.json'), workspaceState: memento(workspace, 'state.json'),
      environmentVariableCollection: { replace() {}, append() {}, prepend() {}, delete() {}, clear() {} }
    };
  }

  async showTextDocument(value, options = {}, preserveFocus) {
    const uri = value.uri ?? value;
    if (this.editor?.document.uri.toString() === uri.toString()) return this.editor;
    const provider = this.contentProviders.get(uri.scheme);
    if (!provider) throw new Error('No virtual document provider for ' + uri.scheme);
    const source = this.editor?.document.uri.toString();
    if (!source) throw new Error('Showing a virtual document requires a source editor');
    if (typeof options === 'number') options = { viewColumn: options, preserveFocus };
    const show = async () => {
      const id = ++this.nextVirtualView;
      const view = { id, uri, provider, open: false, dirty: false };
      this.virtualViews.set(id, view);
      const reply = 'virtual-view:' + id;
      try {
        const text = value.uri ? value.getText() : await this.virtualText(view, true);
        const document = value.uri ? value : new TextDocument({ uri, fileName: uri.path, text, version: 1, languageId: 'plaintext' });
        view.document = document;
        const column = await new Promise(finish => {
          this.editReplies.set(reply, finish);
          this.send({ id: reply, method: 'dotdir/showVirtualDocument', params: {
            source, view: id, uri: uri.toString(), name: posix.basename(uri.path) || uri.authority || uri.scheme,
            text, selection: options.selection, column: options.viewColumn ?? -1, preview: options.preview !== false,
            preserveFocus: options.preserveFocus ?? (options.viewColumn === -2)
          } });
        });
        if (!column) throw new Error('The source editor is no longer open');
        view.open = true;
        if (view.dirty) void this.refreshVirtualView(view).catch(error => console.error(error));
        const editor = this.textEditor(document, options.selection
          ? new Selection(options.selection.start, options.selection.end) : new Selection(0, 0, 0, 0));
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
    this.virtualShowQueue = shown.catch(() => {});
    return shown;
  }

  async virtualText(view, opening = false) {
    // A provider can register its command before its language client has synced the source.
    const token = new CancellationTokenSource().token;
    for (const delay of opening ? [0, 150, 500] : [0]) {
      if (delay) await new Promise(resolve => setTimeout(resolve, delay));
      if (!this.virtualViews.has(view.id)) throw new Error('Virtual document was closed');
      const text = await view.provider.provideTextDocumentContent(view.uri, token);
      if (typeof text === 'string') return text;
    }
    throw new Error('No content for ' + view.uri.toString());
  }

  async refreshVirtualView(view) {
    if (view.loading) return;
    view.loading = true;
    try {
      while (view.dirty && this.virtualViews.has(view.id)) {
        view.dirty = false;
        const text = await this.virtualText(view);
        if (view.dirty || !this.virtualViews.has(view.id) || text === view.document.getText()) continue;
        this.send({ method: 'dotdir/virtualDocumentChanged', params: { view: view.id, text } });
        view.document.update(text, view.document.version + 1);
      }
    } finally {
      view.loading = false;
    }
  }

  setWorkspaceConfiguration(values) {
    const previous = this.request.workspaceOverrides;
    this.request.workspaceOverrides = values;
    if (isDeepStrictEqual(previous ?? {}, values)) return;
    if (!changedWorkspaceSettings(previous, values, this.configurationChanged, this.configuration,
        this.configurationOverrides, this.request.excludedWorkspaceKeys)) return;
    // Refresh cached editor decorations even for providers without a change event.
    this.inlayGeneration++;
    this.semanticGeneration++;
    this.publishEditorProviders();
  }

  async updateConfiguration(key, value, target, language) {
    if ((target === 1 || target === true) && value === undefined && !Object.hasOwn(this.configurationOverrides, key)) return;
    const params = workspaceUpdate(key, value, target, language);
    const id = 'configuration:' + (++this.nextEdit);
    const ack = new Promise(resolve => this.editReplies.set(id, resolve));
    this.send({ id, method: 'dotdir/updateConfiguration', params });
    const result = await ack;
    if (result.error) throw new Error(result.error);
    this.setWorkspaceConfiguration(result.values);
  }

  async goToLocations(_uri, _position, locations, multiple, noResultsMessage) {
    const command = this.commandRequest;
    if (!command) throw new Error('DotDir location navigation requires an active extension command');
    if (!locations.length) {
      command.result = { type: 'status', message: noResultsMessage ?? 'No locations found.' };
      return;
    }
    const local = locations.filter(location => location.uri?.scheme === 'file');
    if (!local.length) throw new Error('DotDir source navigation requires a file URI');
    let location = local[0];
    if (local.length > 1 && multiple !== 'goto') {
      const items = local.map(location => ({
        label: basename(location.uri.fsPath),
        description: String(location.range.start.line + 1),
        detail: location.uri.fsPath,
        location
      }));
      const choice = await showQuickPick(items, { placeHolder: 'Select a source location', matchOnDetail: true });
      if (!choice) return;
      location = choice.location;
    }
    command.result = {
      type: 'goToLocation',
      location: { uri: location.uri.toString(), range: location.range }
    };
  }

  visibleEditors() {
    return [...this.documents.values()].map(document => ({ document, viewColumn: 1 }));
  }

  register(kind, selector, provider, args) {
    const providers = this.providers.get(kind) ?? new Set();
    this.providers.set(kind, providers);
    const metadata = kind === 'SignatureHelp' && typeof args[0] === 'object' ? args[0] : undefined;
    const semantic = kind === 'DocumentRangeSemanticTokens' || kind === 'DocumentSemanticTokens';
    const item = { selector, provider, legend: semantic ? args[0] : undefined, codeActionKinds: kind === 'CodeActions' ? args[0]?.providedCodeActionKinds : undefined, triggerCharacters: metadata ? metadata.triggerCharacters ?? [] : args, retriggerCharacters: metadata?.retriggerCharacters ?? [] };
    providers.add(item);
    const refreshTokens = () => { this.semanticGeneration++; this.publishEditorProviders(); };
    const refreshHints = () => { this.inlayGeneration++; this.publishEditorProviders(); };
    const subscription = semantic ? provider.onDidChangeSemanticTokens?.(refreshTokens) : kind === 'InlayHints' ? provider.onDidChangeInlayHints?.(refreshHints) : undefined;
    if (kind === 'InlayHints') this.inlayGeneration++;
    if (semantic) this.semanticGeneration++;
    const affectsCommands = semantic || ['CodeActions', 'InlayHints', 'SignatureHelp', 'DocumentSymbol', 'WorkspaceSymbol', 'Reference', 'Rename', 'Implementation', 'TypeDefinition', 'DocumentFormattingEdit', 'DocumentRangeFormattingEdit'].includes(kind);
    if (affectsCommands) this.publishEditorProviders();
    return new Disposable(() => {
      subscription?.dispose();
      providers.delete(item);
      if (semantic) this.semanticGeneration++;
      if (kind === 'InlayHints') this.inlayGeneration++;
      if (affectsCommands) this.publishEditorProviders();
    });
  }

  publishEditorProviders() {
    for (const [uri, document] of this.documents) {
      const supports = kind => [...(this.providers.get(kind) ?? [])].some(({ selector }) => documentMatches(selector, document));
      const rangeFormatting = supports('DocumentRangeFormattingEdit');
      const signatures = [...(this.providers.get('SignatureHelp') ?? [])].filter(p => documentMatches(p.selector, document));
      this.send({ method: 'dotdir/editorProviders', params: { uri, supportedCodeAction: [...(this.providers.get('CodeActions') ?? [])].filter(p => documentMatches(p.selector, document)).flatMap(p => p.codeActionKinds ?? []).map(kind => kind.value).join(' '), references: supports('Reference'), rename: supports('Rename'),
        semanticTokens: this.semanticProvider(document)?.mode, semanticGeneration: this.semanticGeneration,
        inlayHints: supports('InlayHints'), inlayGeneration: this.inlayGeneration,
        signatureHelp: signatures.length > 0, signatureTriggers: [...new Set(signatures.flatMap(p => p.triggerCharacters))],
        signatureRetriggers: [...new Set(signatures.flatMap(p => p.retriggerCharacters))],
        documentSymbols: supports('DocumentSymbol'), workspaceSymbols: !!this.providers.get('WorkspaceSymbol')?.size,
        implementation: supports('Implementation'), typeDefinition: supports('TypeDefinition'),
        willSave: willSave.listeners.size > 0, formatting: supports('DocumentFormattingEdit') || rangeFormatting, rangeFormatting } });
    }
  }

  semanticProvider(document) {
    let best;
    let score = 0;
    for (const [kind, mode] of [['DocumentRangeSemanticTokens', 'range'], ['DocumentSemanticTokens', 'full']]) {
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

  async inlayHints(uri, range, token) {
    const document = this.documents.get(uri.toString());
    if (!document) return [];
    const providers = [...(this.providers.get('InlayHints') ?? [])].filter(p => documentMatches(p.selector, document));
    const replies = await Promise.allSettled(providers.map(async p => p.provider.provideInlayHints(document, range, token)));
    if (token.isCancellationRequested) return [];
    if (replies.length && replies.every(reply => reply.status === 'rejected')) throw replies[0].reason;
    return replies.flatMap(reply => {
      if (reply.status === 'fulfilled') return reply.value ?? [];
      console.error(reply.reason);
      return [];
    }).filter(hint => range.contains(hint.position)).sort((a, b) => a.position.compareTo(b.position));
  }

  async signatureHelp(uri, position, token, context) {
    const document = this.documents.get(uri.toString());
    if (!document) return;
    const matching = [...(this.providers.get('SignatureHelp') ?? [])]
      .map(item => ({ item, score: documentScore(item.selector, document) }))
      .filter(({ score }) => score > 0)
      .sort((a, b) => b.score - a.score);
    for (const { item } of matching) {
      if (context.triggerKind === 2 && !(item.triggerCharacters.includes(context.triggerCharacter)
          || context.isRetrigger && item.retriggerCharacters.includes(context.triggerCharacter))) continue;
      const help = await item.provider.provideSignatureHelp(document, position, token, context);
      if (help?.signatures?.length) return help;
    }
  }

  async symbols(uri, query, token) {
    const document = uri && this.documents.get(uri.toString());
    const providers = [...(this.providers.get(uri ? 'DocumentSymbol' : 'WorkspaceSymbol') ?? [])]
      .filter(({ selector }) => !uri || document && documentMatches(selector, document));
    const results = await Promise.allSettled(providers.map(async ({ provider }) => {
      const symbols = uri ? await provider.provideDocumentSymbols(document, token) : await provider.provideWorkspaceSymbols(query, token);
      return { provider, symbols };
    }));
    if (token.isCancellationRequested) return [];
    if (results.length && results.every(r => r.status === 'rejected')) throw results[0].reason;
    return results.flatMap(r => {
      if (r.status === 'fulfilled') return r.value.symbols?.length ? [r.value] : [];
      console.error(r.reason);
      return [];
    });
  }

  async symbolRows(uri, query, token) {
    const groups = await this.symbols(uri, query, token);
    const rows = [];
    const pending = new Map();
    for (const { provider, symbols } of groups) {
      const visit = (symbol, parent) => {
        const location = symbol.location;
        const target = location?.uri ?? uri;
        const range = symbol.selectionRange ?? symbol.range ?? location?.range;
        let resolve;
        if (!uri && provider.resolveWorkspaceSymbol && (!range || range.isEmpty)) {
          resolve = ++this.nextSymbol;
          pending.set(resolve, { provider, symbol });
        }
        if (target && (range || resolve)) rows.push({ name: symbol.name, container: symbol.containerName || parent,
          uri: target.toString(), position: resolve ? undefined : range?.start, resolve });
        for (const child of symbol.children ?? []) visit(child, parent ? parent + '.' + symbol.name : symbol.name);
      };
      for (const symbol of symbols) visit(symbol, '');
    }
    if (!uri && !token.isCancellationRequested && this.symbolSearchToken === token) this.symbolsToResolve = pending;
    return rows;
  }

  async navigationTargets(method, uri, position, token) {
    const document = this.documents.get(uri.toString());
    if (!document) throw new Error('Navigation requires an open document');
    const [kind, provide] = navigationProviders[method];
    const providers = [...(this.providers.get(kind) ?? [])].filter(({ selector }) => documentMatches(selector, document));
    const replies = await Promise.allSettled(providers.map(async ({ provider }) => provider[provide](document, position, token)));
    if (token.isCancellationRequested) return [];
    if (replies.length && replies.every(reply => reply.status === 'rejected')) throw replies[0].reason;
    return replies.flatMap(reply => {
      if (reply.status === 'fulfilled') return reply.value ?? [];
      console.error(reply.reason);
      return [];
    });
  }

  async formatDocument(uri, range, options, token) {
    const document = this.documents.get(uri.toString());
    if (!document) throw new Error('Formatting requires an open document');
    const matching = kind => [...(this.providers.get(kind) ?? [])].find(item => documentMatches(item.selector, document))?.provider;
    if (!range) {
      const provider = matching('DocumentFormattingEdit');
      if (provider) return (await provider.provideDocumentFormattingEdits(document, options, token)) ?? [];
      range = new Range(new Position(0, 0), document.positionAt(document.text.length));
    }
    const provider = matching('DocumentRangeFormattingEdit');
    if (!provider) throw new Error('No matching formatter for this document');
    return (await provider.provideDocumentRangeFormattingEdits(document, range, options, token)) ?? [];
  }

  async symbolRequest(method, params, token) {
    const document = this.documents.get(params.textDocument.uri);
    const position = new Position(params.position.line, params.position.character);
    const references = method === 'textDocument/references';
    const baseline = workspaceBaseline(this.documents);
    for (const { selector, provider } of this.providers.get(references ? 'Reference' : 'Rename') ?? []) {
      if (!documentMatches(selector, document)) continue;
      if (references) {
        const locations = await provider.provideReferences(document, position, params.context, token);
        if (locations) return locations.map(({ uri, range }) => ({ uri: uri.toString(), range }));
        continue;
      }
      if (method === 'textDocument/prepareRename') {
        const prepared = await provider.prepareRename?.(document, position, token);
        if (!prepared) return null;
        return prepared.placeholder ?? document.getText(prepared.range ?? prepared);
      }
      const edit = await provider.provideRenameEdits(document, position, params.newName, token);
      if (!edit) continue;
      return workspaceFiles(edit, this.documents, baseline);
    }
    throw new Error(references ? 'No references provider for this symbol' : 'This symbol cannot be renamed');
  }

  diagnostics(name) {
    const values = new Map();
    this.diagnosticCollections.add(values);
    const publish = (uri, diagnostics = []) => {
      const key = uri.toString();
      values.set(key, diagnostics);
      this.publish(key);
    };
    const clear = () => {
      const uris = [...values.keys()];
      values.clear();
      for (const uri of uris) this.publish(uri);
    };
    return {
      name,
      set: (uri, diagnostics) => Array.isArray(uri) ? uri.forEach(([key, items]) => publish(key, items)) : publish(uri, diagnostics),
      get: uri => values.get(uri.toString()),
      has: uri => values.has(uri.toString()),
      delete: uri => { values.delete(uri.toString()); this.publish(uri.toString()); },
      clear,
      dispose: () => { this.diagnosticCollections.delete(values); clear(); }
    };
  }

  publish(uri) {
    const document = this.documents.get(uri);
    if (!document) return;
    const diagnostics = [...this.diagnosticCollections].flatMap(items => items.get(uri) ?? [])
      .map(({ range, message, severity, code, source, tags, relatedInformation }) => ({
        range, message, severity: severity === undefined ? undefined : severity + 1,
        code: typeof code === 'object' ? code?.value : code, source, tags,
        relatedInformation: relatedInformation?.map(item => ({
          message: item.message, location: { uri: item.location.uri.toString(), range: item.location.range }
        }))
      }));
    this.send({ method: 'textDocument/publishDiagnostics', params: { uri, version: document.version, diagnostics } });
  }

  async findFiles(include, exclude, maxResults = Infinity, token) {
    const files = [];
    const defaults = this.configuration['files.exclude'] ?? {};
    const exclusions = exclude === undefined
      ? Object.entries({ '**/.git': true, ...defaults, ...this.configurationOverrides['files.exclude'] })
          .filter(([, value]) => value === true).map(([pattern]) => pattern)
      : exclude === null ? [] : [exclude];
    for (const { uri } of this.folders) {
      if (uri.scheme !== 'file') continue;
      const root = uri.fsPath;
      const pending = [root];
      while (pending.length && files.length < maxResults && !token?.isCancellationRequested) {
        const dir = pending.pop();
        let entries;
        try { entries = await fs.readdir(dir, { withFileTypes: true }); }
        catch (error) {
          if (['ENOENT', 'EACCES', 'EPERM', 'ENOTDIR'].includes(error.code)) continue;
          throw error;
        }
        for (const entry of entries) {
          const path = resolve(dir, entry.name);
          const matches = (pattern, value) => pathMatches(typeof pattern === 'string' ? { base: root, pattern } : pattern, value);
          if (exclusions.some(pattern => matches(pattern, path) ||
            (entry.isDirectory() && typeof pattern === 'string' && pattern.endsWith('/**') && matches(pattern.slice(0, -3), path)))) continue;
          if (entry.isDirectory()) pending.push(path);
          else if (matches(include, path) && (entry.isFile() ||
            (entry.isSymbolicLink() && (await fs.stat(path).catch(() => undefined))?.isFile()))) {
            files.push(Uri.file(path));
            if (files.length >= maxResults) break;
          }
        }
      }
    }
    return files;
  }

  watcher(pattern, ignoreCreate, ignoreChange, ignoreDelete) {
    const create = new EventEmitter(), change = new EventEmitter(), remove = new EventEmitter();
    const roots = typeof pattern === 'string' ? this.folders.map(folder => folder.uri.fsPath) : [pattern.baseUri?.fsPath ?? pattern.base];
    const entries = new Map();
    const matches = (root, path) => pathMatches(typeof pattern === 'string' ? { base: root, pattern } : pattern, path);
    // macOS may report an in-place write as "rename". Text edits target known
    // existing files, including closed importers the watcher has never observed.
    const writes = this.beforeWorkspaceWrite.event(path => {
      if (roots.some(root => root && matches(root, path))) entries.set(path, true);
    });
    const watchers = roots.flatMap(root => {
      if (!root) return [];
      try {
        const watcher = watch(root, { recursive: true, persistent: false }, (event, name) => {
          if (!name) return;
          const path = resolve(root, name);
          if (!matches(root, path)) return;
          const uri = Uri.file(path);
          if (event === 'change' || entries.get(path) && existsSync(path)) {
            entries.set(path, true);
            if (!ignoreChange) change.fire(uri);
          } else if (existsSync(path)) {
            entries.set(path, true);
            if (!ignoreCreate) create.fire(uri);
          } else {
            entries.delete(path);
            if (!ignoreDelete) remove.fire(uri);
          }
        });
        watcher.on('error', error => console.error(error));
        this.readers.add(watcher);
        return [watcher];
      } catch (error) { console.error(error); return []; }
    });
    return {
      ignoreCreateEvents: !!ignoreCreate, ignoreChangeEvents: !!ignoreChange, ignoreDeleteEvents: !!ignoreDelete,
      onDidCreate: create.event, onDidChange: change.event, onDidDelete: remove.event,
      dispose: () => {
        writes.dispose();
        for (const watcher of watchers) { watcher.close(); this.readers.delete(watcher); }
        create.dispose(); change.dispose(); remove.dispose();
      }
    };
  }

  async collectCodeActions(document, range, token, only) {
    const uri = document.uri.toString();
    const version = document.version;
    const diagnostics = [...this.diagnosticCollections]
      .flatMap(items => items.get(uri) ?? [])
      .filter(item => !item.range.end.isBefore(range.start) && !item.range.start.isAfter(range.end));
    const baseline = workspaceBaseline(this.documents);
    const result = [];
    for (const { selector, provider, codeActionKinds } of this.providers.get('CodeActions') ?? []) {
      if (!documentMatches(selector, document)) continue;
      if (only && codeActionKinds && !codeActionKinds.some(kind => only.intersects(kind))) continue;
      const items = await provider.provideCodeActions(document, range, { diagnostics, only, triggerKind: 1 }, token);
      if (token.isCancellationRequested || document.version !== version) return [];
      for (const action of items ?? []) {
        if (only && (!action.kind || !only.contains(action.kind))) continue;
        if (!action.title || action.disabled || (!action.edit && !action.command && !provider.resolveCodeAction)) continue;
        result.push({ action, provider, baseline });
      }
    }
    return result;
  }

  async listCodeActions(params, token) {
    const uri = params.textDocument.uri;
    const document = this.documents.get(uri);
    if (!document || document.version !== params.version) return [];
    const entries = await this.collectCodeActions(document, makeRange(params.range), token);
    if (token.isCancellationRequested || document.version !== params.version) return [];
    const actions = new Map();
    this.codeActions.set(uri, actions);
    return entries.map(entry => {
      const id = ++this.nextCodeAction;
      actions.set(id, entry);
      const { action } = entry;
      return { title: action.title, kind: action.kind?.value, isPreferred: action.isPreferred,
        data: { uri, version: params.version, id } };
    });
  }

  async sourceAction(options) {
    const command = this.commandRequest;
    const document = command?.document;
    if (!document || document !== this.editor?.document) return;
    const version = document.version;
    const kind = typeof options?.kind === 'string' ? options.kind : 'source';
    const only = new api.CodeActionKind(kind);
    const entries = api.CodeActionKind.Source.contains(only)
      ? await this.collectCodeActions(document, this.editor.selection, command.token, only) : [];
    if (command.token.isCancellationRequested) return;
    const choices = entries.filter(({ action }) => options?.preferred !== true || action.isPreferred);
    if (!choices.length) {
      command.result = { type: 'status', message: 'No source actions available for ' + kind };
      return;
    }
    const apply = typeof options?.apply === 'string' ? options.apply.toLowerCase() : 'never';
    const selected = apply === 'first' || (apply === 'ifsingle' && choices.length === 1)
      ? choices[0]
      : (await showQuickPick(choices.map(entry => ({ label: entry.action.title, entry })),
          { placeHolder: 'Select a source action' }, command.token))?.entry;
    if (selected) await this.applyCodeAction(document, version, selected, command.token);
  }

  async performCodeAction({ uri, version, id }, token) {
    const pending = this.codeActions.get(uri)?.get(id);
    const document = this.documents.get(uri);
    if (!pending || document?.version !== version) throw new Error('Code action expired. Open Code Actions again.');
    await this.applyCodeAction(document, version, pending, token);
  }

  async applyCodeAction(document, version, pending, token) {
    let { action, provider, baseline } = pending;
    this.commandRequest.baseline = baseline;
    if (!action.edit && typeof action.command !== 'string' && provider.resolveCodeAction) {
      action = await provider.resolveCodeAction(action, token) ?? action;
    }
    if (action.disabled || token.isCancellationRequested || document.version !== version) throw new Error('Code action expired');
    const command = typeof action.command === 'string' ? action : action.command;
    if (!action.edit && !command) throw new Error('The provider returned no edit or command');
    if (action.edit) await this.applyWorkspaceEdit(action.edit, baseline);
    if (command) await this.commands.executeCommand(command.command, ...(command.arguments ?? []));
  }

  async applyWorkspaceEdit(edit, baseline) {
    const command = this.commandRequest;
    const rename = messageContext.getStore()?.rename;
    if (!rename && !command?.document) throw new Error('Workspace edits require an active extension command, code action or file rename');
    const files = await workspaceFiles(edit, this.documents, baseline);
    if (!files.length) return;
    for (const file of files) {
      if (file.edits && !this.documents.has(file.uri)) this.beforeWorkspaceWrite.fire(Uri.parse(file.uri).fsPath);
    }
    const id = 'workspace-edit:' + (++this.nextEdit);
    const ack = new Promise(resolve => this.editReplies.set(id, resolve));
    this.send({ id, method: 'dotdir/workspaceEdit', params: {
      ...(rename ? {rename: rename.id} : {command: command.id, uri: command.document.uri.toString(), version: command.document.version}), files
    } });
    const result = await ack;
    if (!Array.isArray(result)) throw new Error(result?.error ?? 'Workspace edit was rejected');
    for (const {uri, version, text} of result) {
      await this.handle('textDocument/didChange', {textDocument: {uri, version}, contentChanges: [{text}]});
    }
    (rename ?? command).baseline = workspaceBaseline(this.documents);
  }

  trackRenameTask(task) {
    messageContext.getStore()?.rename?.tasks.push(Promise.resolve(task));
    return task;
  }

  renameEvent(emitter) {
    return (listener, receiver, subscriptions) => {
      const registration = emitter.event(listener, receiver);
      const publish = () => this.send({method: 'dotdir/renameListener', params: {
        active: !!(this.renamed.listeners.size || this.willRename.listeners.size)
      }});
      if (emitter.listeners.size === 1) publish();
      const disposable = new Disposable(() => {
        registration.dispose();
        if (!emitter.listeners.size) publish();
      });
      subscriptions?.push(disposable);
      return disposable;
    };
  }

  async prepareRename(files, token) {
    if (this.renamed.listeners.size) {
      // Post-rename providers may need to resolve the old imports before the move.
      const dirty = [...this.documents.values()].filter(doc => doc.isDirty);
      const documents = dirty.length ? dirty : [...this.documents.values()].slice(0, 1);
      await Promise.all(documents.map(doc => this.symbols(doc.uri, '', token)));
    }
    if (token.isCancellationRequested || !this.willRename.listeners.size) return [];
    const baseline = workspaceBaseline(this.documents);
    const paths = files.map(({oldUri, newUri}) => ({oldUri: Uri.parse(oldUri), newUri: Uri.parse(newUri)}));
    const pending = [];
    for (const listener of this.willRename.listeners) {
      let dispatching = true;
      const waitUntil = value => {
        if (!dispatching) throw new Error('waitUntil must be called during onWillRenameFiles dispatch');
        pending.push(Promise.resolve(value).then(edit => {
          if (!(edit instanceof WorkspaceEdit)) return [];
          if (edit.operations.some(op => !op.text)) throw new Error('Import updates require text edits');
          return workspaceFiles(edit, this.documents, baseline);
        }));
      };
      try {
        Promise.resolve(listener({files: paths, token, waitUntil})).catch(console.error);
      } catch (error) { console.error(error); }
      finally { dispatching = false; }
    }
    let cancel;
    const cancelled = new Promise(resolve => { cancel = token.onCancellationRequested(() => resolve([])); });
    try {
      const results = await Promise.race([Promise.allSettled(pending), cancelled]);
      return results.flatMap(result => {
        if (result.status === 'fulfilled') return result.value;
        console.error(result.reason);
        return [];
      });
    } finally { cancel.dispose(); }
  }

  async didRenameFiles(id, files) {
    if (!this.renamed.listeners.size) return;
    const event = { files: files.map(({oldUri, newUri}) => ({oldUri: Uri.parse(oldUri), newUri: Uri.parse(newUri)})) };
    const rename = {id, baseline: workspaceBaseline(this.documents), tasks: []};
    await messageContext.run({command: id, rename}, async () => {
      for (const listener of this.renamed.listeners) {
        this.trackRenameTask(Promise.resolve().then(() => listener(event)));
      }
      // A listener can start progress work which in turn starts an unawaited applyEdit.
      while (rename.tasks.length) {
        const results = await Promise.allSettled(rename.tasks.splice(0));
        for (const result of results) if (result.status === 'rejected') console.error(result.reason);
      }
    });
  }

  send(message) {
    if (this.disconnected) return;
    const body = JSON.stringify({ jsonrpc: '2.0', ...message });
    const length = Buffer.byteLength(body);
    if (length > 64 * 1024 * 1024) throw new Error('Extension message exceeds the 64 MiB transport limit');
    protocol('Content-Length: ' + length + '\r\n\r\n' + body);
  }

  stop() {
    return this.stopping ??= Promise.resolve().then(async () => {
      for (const watcher of this.readers) watcher.close();
      this.readers.clear();
      await this.deactivate?.();
    });
  }

  start(activateExtension) {
    let bytes = Buffer.alloc(0);
    let size;
    let queue = Promise.resolve();
    process.stdin.on('data', chunk => {
      bytes = Buffer.concat([bytes, chunk]);
      while (true) {
        if (size === undefined) {
          const end = bytes.indexOf('\r\n\r\n');
          if (end < 0) {
            if (bytes.length > 8192) process.exit(1);
            return;
          }
          size = Number(/Content-Length:\s*(\d+)/i.exec(bytes.subarray(0, end).toString())?.[1]);
          if (!Number.isSafeInteger(size) || size > 128 * 1024 * 1024) { process.exit(1); }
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

        } else if (message.method === 'dotdir/promptEvent') {
          visibleQuickInput?.receive(message.params);
        } else if (message.method === 'dotdir/messageChoice') {
          messageReplies.get(message.params.id)?.(message.params.choice);
        } else if (message.method === 'dotdir/filesystem') {
          void receiveFilesystem(message.params);
        } else if (message.method === '$/cancelRequest') {
          this.requests.get(message.params.id)?.cancel();
        } else if (message.method === 'exit') {
          process.exit();
        } else {
          queue = queue.then(() => this.dispatch(message, activateExtension)).catch(error => console.error(error));
        }
      }
    });
    const disconnect = () => {
      if (this.disconnected) return;
      this.disconnected = true;
      setTimeout(() => process.exit(), 700).unref();
      void this.stop().catch(error => console.error(error)).finally(() => process.exit());
    };
    process.stdin.on('end', disconnect);
    process.stdout.on('error', disconnect);
  }

  async dispatch({ id, method, params }, activateExtension) {
    const token = id === undefined ? undefined : new CancellationTokenSource();
    if (token) this.requests.set(id, token);
    const isCommand = method === 'dotdir/executeCommand' || method === 'dotdir/performCodeAction';
    if (isCommand) this.commandRequest = { id, token: token.token, baseline: workspaceBaseline(this.documents) };
    try {
      const result = await messageContext.run({command: id},
        () => this.handle(method, params, token?.token, activateExtension));
      if (id !== undefined) this.send({ id, result: result ?? null });
    } catch (error) {
      if (id !== undefined) {
        const { message, stack } = errorDetails(error);
        this.send({ id, error: { code: -32603, message, data: { stack } } });
      }
      else this.send({ method: 'window/logMessage', params: { type: 1, message: String(error?.stack ?? error) } });
    } finally {
      if (isCommand) this.commandRequest = undefined;
      if (token) { this.requests.delete(id); token.dispose(); }
    }
  }

  publishCommands() {
    if (!this.activated || this.commandsQueued) return;
    this.commandsQueued = true;
    queueMicrotask(() => {
      this.commandsQueued = false;
      this.send({ method: 'dotdir/commandsChanged', params: { commands: this.registeredCommands() } });
    });
  }

  async activate(activateExtension) {
    if (!this.activating) {
      this.activating = messageContext.run({activating: true}, () =>
        Promise.resolve().then(() => activateExtension(this.request, this.context(this.request))));
      try {
        await this.activating;
        this.activated = true;
        this.publishCommands();
      } catch (error) {
        this.send({ method: 'dotdir/activationFailed', params: errorDetails(error) });
      }
    }
  }

  async handle(method, params, token, activateExtension) {
    if (method === 'initialize') {
      this.request = params.initializationOptions;
      this.configuration = this.request.configuration;
      this.configurationOverrides = this.request.configurationOverrides;
      this.folders = (params.workspaceFolders ?? []).map((folder, index) => ({ uri: Uri.parse(folder.uri), name: folder.name, index }));
      return { capabilities: {
        textDocumentSync: { openClose: true, change: 2, save: { includeText: false } },
        hoverProvider: true, completionProvider: {}, definitionProvider: true,
        implementationProvider: true, typeDefinitionProvider: true
      } };
    }
    if (method === 'dotdir/configurationChanged') {
      this.setWorkspaceConfiguration(params);
      return;
    }
    if (method === 'dotdir/willSave') {
      const document = this.documents.get(params.textDocument.uri);
      if (document?.version !== params.textDocument.version) return [];
      return collectSaveEdits(document);
    }
    if (method === 'dotdir/prepareRename') return this.prepareRename(params.files, token);
    if (method === 'dotdir/didRenameFiles') return this.didRenameFiles(messageContext.getStore().command, params.files);
    if (method === 'dotdir/activate') return this.activate(activateExtension);
    if (method === 'dotdir/closeVirtualDocument') {
      this.virtualViews.delete(params.view);
      return;
    }
    if (method === 'shutdown') {
      await this.stop();
      return;
    }
    if (method === 'textDocument/didOpen') {
      const item = params.textDocument;
      const uri = Uri.parse(item.uri);
      const document = new TextDocument({ ...item, uri, fileName: uri.fsPath });
      const session = this;
      const previousTab = this.tabGroup.activeTab;
      const tab = {
        input: new TabInputText(uri),
        group: this.tabGroup,
        get isActive() { return session.editor?.document === document; },
        get isDirty() { return document.isDirty; }
      };
      this.documents.set(item.uri, document);
      this.tabs.set(item.uri, tab);
      this.editor = this.textEditor(document, new Selection(0, 0, 0, 0));
      if (this.activated) this.open.fire(document);
      else await this.activate(activateExtension);
      if (!this.activated) return;
      this.tabsChanged.fire({ opened: [tab], closed: [], changed: previousTab ? [previousTab] : [] });
      this.visibleEditorsChanged.fire(this.visibleEditors());
      this.active.fire(this.editor);
      this.publishEditorProviders();
      this.send({ method: 'dotdir/documentReady', params: { uri: item.uri } });
      return;
    }
    if (method === 'textDocument/didChange') {
      const document = this.documents.get(params.textDocument.uri);
      if (!document || document.version >= params.textDocument.version) return;
      this.codeActions.delete(params.textDocument.uri);
      this.completionLists.delete(params.textDocument.uri);
      const contentChanges = params.contentChanges.map(({ range, text }) => {
        const start = range ? document.offsetAt(range.start) : 0;
        const end = range ? document.offsetAt(range.end) : document.text.length;
        const change = { text, range: range ? makeRange(range) : new Range(document.positionAt(0), document.positionAt(end)), rangeOffset: start, rangeLength: end - start };
        document.update(document.text.slice(0, start) + text + document.text.slice(end), params.textDocument.version);
        return change;
      });
      document.isDirty = true;
      this.change.fire({ document, contentChanges });
      return;
    }
    if (method === 'textDocument/didSave') {
      const document = this.documents.get(params.textDocument.uri);
      if (document) { document.isDirty = false; this.save.fire(document); }
      return;
    }
    if (method === 'textDocument/didClose') {
      const { uri } = params.textDocument;
      const document = this.documents.get(uri);
      const tab = this.tabs.get(uri);
      if (!document || !tab) return;
      this.documents.delete(uri);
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
      this.tabsChanged.fire({ opened: [], closed: [tab], changed: activeChanged && activeTab ? [activeTab] : [] });
      this.visibleEditorsChanged.fire(this.visibleEditors());
      if (activeChanged) this.active.fire(this.editor);
      return;
    }
    if (method === 'dotdir/executeCommand' || method === 'dotdir/performCodeAction') {
      await this.activating;
      const document = this.documents.get(params.textDocument.uri);
      if (!document) throw new Error('The editor document is no longer open');
      const { anchor, active } = params;
      const selection = new Selection(anchor.line, anchor.character, active.line, active.character);
      const changed = this.editor?.document !== document;
      this.commandRequest.document = document;
      this.editor = this.textEditor(document, selection);
      if (changed) this.active.fire(this.editor);
      if (method === 'dotdir/performCodeAction') await this.performCodeAction(params.action, token);
      else await this.commands.executeCommand(params.command, ...(params.arguments ?? []));
      const result = this.commandRequest.result;
      return result && { ...result, documentVersion: document.version };
    }
    if (method === 'dotdir/semanticTokens') {
      await this.activating;
      const document = this.documents.get(params.textDocument.uri);
      const entry = document && this.semanticProvider(document);
      if (!entry || document.version !== params.version || this.semanticGeneration !== params.generation) return null;
      const value = entry.mode === 'range'
        ? await entry.provider.provideDocumentRangeSemanticTokens(document, makeRange(params.range), token)
        : await entry.provider.provideDocumentSemanticTokens(document, token);
      if (token.isCancellationRequested || document.version !== params.version || this.semanticGeneration !== params.generation) return null;
      return { language: document.languageId, legend: entry.legend, data: Array.from(value?.data ?? []) };
    }
    if (method === 'textDocument/inlayHint') {
      await this.activating;
      const hints = await this.inlayHints(params.textDocument.uri, makeRange(params.range), token);
      return hints.map(hint => ({
        position: hint.position, kind: hint.kind,
        label: typeof hint.label === 'string' ? hint.label : hint.label.map(part => part.value).join(''),
        paddingLeft: !!hint.paddingLeft, paddingRight: !!hint.paddingRight
      }));
    }
    if (method === 'textDocument/signatureHelp') {
      await this.activating;
      const uri = params.textDocument.uri;
      const doc = this.documents.get(uri);
      if (!doc) return null;
      const context = params.context ?? { triggerKind: 1, isRetrigger: false };
      const previous = context.isRetrigger ? this.signatures.get(doc)?.help : undefined;
      if (previous) context.activeSignatureHelp = previous;
      const current = { help: previous };
      this.signatures.set(doc, current);
      const help = await this.signatureHelp(uri, new Position(params.position.line, params.position.character), token, context);
      current.help = help;
      if (!help) return null;
      const signature = help.signatures[help.activeSignature ?? 0] ?? help.signatures[0];
      const parameter = signature.parameters?.[signature.activeParameter ?? help.activeParameter ?? 0]?.label;
      const label = signature.label;
      const start = typeof parameter === 'string' ? label.indexOf(parameter, label.indexOf('(') + 1) : -1;
      const span = Array.isArray(parameter) ? parameter : start < 0 ? undefined : [start, start + parameter.length];
      return { label, highlight: span?.map(offset => Buffer.byteLength(label.slice(0, offset))) };
    }
    if (method === 'dotdir/documentSymbols' || method === 'dotdir/workspaceSymbols') {
      await this.activating;
      if (method === 'dotdir/workspaceSymbols') this.symbolSearchToken = token;
      return this.symbolRows(params.textDocument?.uri, params.query, token);
    }
    if (method === 'dotdir/resolveWorkspaceSymbol') {
      const entry = this.symbolsToResolve.get(params.id);
      if (!entry) throw new Error('Search results changed. Search again.');
      const symbol = await entry.provider.resolveWorkspaceSymbol(entry.symbol, token) ?? entry.symbol;
      if (!symbol.location?.range) throw new Error('The provider returned no symbol location');
      return { uri: symbol.location.uri.toString(), range: symbol.location.range };
    }
    if (Object.hasOwn(navigationProviders, method)) {
      await this.activating;
      const targets = await this.navigationTargets(method, params.textDocument.uri,
        new Position(params.position.line, params.position.character), token);
      return targets.map(item => item.targetUri
        ? { uri: item.targetUri.toString(), range: item.targetSelectionRange ?? item.targetRange }
        : { uri: item.uri.toString(), range: item.range });
    }
    if (method === 'textDocument/formatting' || method === 'textDocument/rangeFormatting') {
      await this.activating;
      return this.formatDocument(params.textDocument.uri, params.range && makeRange(params.range), params.options, token);
    }
    if (['textDocument/references', 'textDocument/prepareRename', 'dotdir/renameSymbol'].includes(method)) {
      await this.activating;
      return this.symbolRequest(method, params, token);
    }
    if (method === 'textDocument/codeAction') {
      await this.activating;
      return this.listCodeActions(params, token);
    }
    if (method === 'completionItem/resolve') {
      const { uri, list, index } = params.data ?? {};
      const batch = this.completionLists.get(uri);
      if (!batch || batch.id !== list || !batch.items[index]) return null;
      const item = batch.items[index];
      if (!batch.resolved.has(index)) {
        batch.resolved.set(index, Promise.resolve(batch.provider.resolveCompletionItem(item, token))
          .then(resolved => wireCompletionItem(resolved ?? item))
          .catch(error => { batch.resolved.delete(index); throw error; }));
      }
      const resolved = await batch.resolved.get(index);
      return this.completionLists.get(uri) === batch && !token.isCancellationRequested ? resolved : null;
    }
    const selected = providerKinds.get(method);
    if (!selected) return;
    await this.activating;
    const document = this.documents.get(params.textDocument.uri);
    if (!document) return;
    const [kind, action] = selected;
    const position = new Position(params.position.line, params.position.character);
    if (kind === 'CompletionItem') this.completionLists.delete(params.textDocument.uri);
    for (const { selector, provider, triggerCharacters } of this.providers.get(kind) ?? []) {
      if (!documentMatches(selector, document)) continue;
      let context = { triggerKind: (params.context?.triggerKind ?? 1) - 1, triggerCharacter: params.context?.triggerCharacter };
      if (kind === 'CompletionItem' && context.triggerKind === 1
          && !triggerCharacters.includes(context.triggerCharacter)) {
        context = { triggerKind: 0 };
      }
      const result = await provider[action](document, position, token, context);
      if (result == null) continue;
      if (kind !== 'CompletionItem') return languageResult(kind, result);
      const items = Array.isArray(result) ? result : result.items;
      const uri = params.textDocument.uri;
      const list = ++this.nextCompletionList;
      const canResolve = typeof provider.resolveCompletionItem === 'function';
      if (canResolve) this.completionLists.set(uri, { id: list, provider, items, resolved: new Map() });
      return { isIncomplete: !!result.isIncomplete, items: items.map((item, index) => ({
        ...wireCompletionItem(item), data: canResolve ? { uri, list, index } : undefined
      })) };
    }
  }
}

function makeRange({ start, end }) {
  return new Range(start.line, start.character, end.line, end.character);
}

function languageResult(kind, result) {
  if (kind === 'Hover') {
    const contents = Array.isArray(result.contents) ? result.contents : [result.contents];
    return { contents: { kind: 'markdown', value: contents.map(item => {
      if (typeof item === 'string') return item;
      return item.language ? '\n```' + item.language + '\n' + item.value + '\n```\n' : item.value;
    }).join('\n\n') }, range: result.range };
  }
  if (kind === 'Definition') {
    const location = item => item.targetUri
      ? { ...item, targetUri: item.targetUri.toString() }
      : { uri: item.uri.toString(), range: item.range };
    return Array.isArray(result) ? result.map(location) : location(result);
  }
}

function wireCompletionItem(item) {
  const label = typeof item.label === 'string' ? item.label : item.label.label;
  const snippet = typeof item.insertText?.value === 'string';
  const insertText = snippet ? item.insertText.value : item.insertText;
  const replacement = insertText ?? label;
  const textEdit = item.range?.inserting
    ? { insert: item.range.inserting, replace: item.range.replacing, newText: replacement }
    : item.range && { range: item.range, newText: replacement };
  return {
    label, kind: item.kind === undefined ? undefined : item.kind + 1, detail: item.detail,
    documentation: typeof item.documentation === 'object'
      ? { kind: 'markdown', value: item.documentation.value } : item.documentation,
    insertText, insertTextFormat: snippet ? 2 : 1, sortText: item.sortText,
    filterText: item.filterText, preselect: item.preselect,
    textEdit: item.textEdit ?? textEdit,
    additionalTextEdits: item.additionalTextEdits, commitCharacters: item.commitCharacters
  };
}
