import type * as vscode from 'vscode';
import { Disposable, commandLog } from './events.js';
import { Uri, api, applyBackgroundText, current } from './vscode_host.js';
import { LanguageSession, chooseColor, documentMatches } from './vscode_language.js';
import { asPoint, documentRevisions, liveEditors } from './extension_documents.js';
import { windowEvent } from './extension_window.js';
import { CancellationTokenSource } from './vscode_prompts.js';
import { browseHierarchy, hierarchyDirections } from './hierarchy.js';
import { publishCommandCatalog } from './extension_commands.js';
// Keep callbacks, lazy results and command arguments in the activating process.
// Each registration gets its own request cache, even for identical selectors.
const commandProviders = new Map(),
  providerJobs = new Map();
let nextProvider = 0,
  publishedProviders = '[]';
// Derive the public signatures (including overloads) from the pinned VS Code API.
type Registrations = {
  [K in keyof typeof vscode.languages as K extends `register${infer Kind}Provider`
    ? Kind
    : never]: (typeof vscode.languages)[K];
};
type CommandRegistrations = Omit<Registrations, 'WorkspaceSymbol'> & {
  Configuration: typeof vscode.languages.setLanguageConfiguration;
  WorkspaceSymbol: (
    selector: vscode.DocumentSelector,
    provider: vscode.WorkspaceSymbolProvider,
  ) => vscode.Disposable;
};
function commandProvider<K extends keyof CommandRegistrations>(kind: K): CommandRegistrations[K];
function commandProvider(kind: string) {
  return (selector: vscode.DocumentSelector, provider: object, ...args: unknown[]) => {
    const owner = commandLog.getStore() ?? current?.extensionId;
    if (!owner) throw Error('Missing extension identity for editor provider');
    const handle = ++nextProvider;
    const session = new LanguageSession(api, true);
    session.applyWorkspaceEdit = async (edit, baseline) => {
      if (!(await applyBackgroundText(edit, baseline))) throw Error('Workspace edit rejected');
    };
    session.publishEditorProviders = () => publishCommandProviders();
    const entry = {
      handle,
      owner,
      kind,
      selector,
      provider,
      session,
      interactions: {} as Record<string, (...args: unknown[]) => unknown>,
      dispose: undefined as (() => void) | undefined,
    };
    // Decorations are refreshed by window snapshots outside the original request.
    // Keep the extension identity and the provider receiver for lazy callbacks.
    for (const method of [
      'provideDocumentHighlights',
      'provideDocumentLinks',
      'resolveDocumentLink',
      'provideFoldingRanges',
      'provideDocumentColors',
      'provideColorPresentations',
    ]) {
      const callback = Reflect.get(provider, method);
      if (typeof callback === 'function')
        entry.interactions[method] = (...args: unknown[]) =>
          commandLog.run(owner, () => Reflect.apply(callback, provider, args));
    }
    commandProviders.set(handle, entry);
    let registration: { dispose(): void } | undefined;
    const dispose = () => {
      if (!commandProviders.delete(handle)) return;
      for (const job of providerJobs.values()) if (job.entry === entry) job.source.cancel();
      registration?.dispose();
      publishCommandProviders();
    };
    entry.dispose = dispose;
    try {
      registration =
        kind === 'Configuration'
          ? session.configure(selector as string, provider)
          : session.register(kind, selector, provider, args);
      publishCommandProviders();
    } catch (error) {
      dispose();
      throw error;
    }
    return new Disposable(dispose);
  };
}

function publishCommandProviders() {
  const docs: {
    handle: number;
    owner: string;
    uri: string;
    revision: string;
    providers: Record<string, unknown>;
  }[] = [];
  for (const { handle, owner, selector, session } of commandProviders.values()) {
    const next = new Map();
    for (const { document } of liveEditors?.visible ?? []) {
      if (documentMatches(selector, document)) next.set(document.uri.toString(), document);
    }
    for (const [uri, doc] of session.documents)
      if (next.get(uri) !== doc) {
        session.semanticCache.delete(doc);
        session.semanticRequests.delete(doc);
        session.signatures.delete(doc);
        session.lenses.delete(uri);
        session.codeActions.delete(uri);
        session.completionLists.delete(uri);
      }
    session.documents = next;
    session.send = ({ params }: { params: { uri: string } }) => {
      const doc = next.get(params.uri);
      docs.push({
        handle,
        owner,
        uri: params.uri,
        revision: documentRevisions.get(doc),
        providers: { ...params, willSave: false },
      });
    };
    LanguageSession.prototype.publishEditorProviders.call(session);
  }
  const key = JSON.stringify(docs);
  if (key !== publishedProviders) {
    publishedProviders = key;
    windowEvent({ kind: 'editorRegistrations', docs });
  }
}

async function commandProviderRequest(event: any) {
  const { id, handle, uri, revision, method, params } = event;
  if (event.cancel) {
    providerJobs.get(id)?.source.cancel();
    return;
  }
  const entry = commandProviders.get(handle);
  const source = new CancellationTokenSource();
  providerJobs.set(id, { entry, source });
  try {
    const doc = entry?.session.documents.get(uri);
    if (!doc || documentRevisions.get(doc) !== revision) throw Error('Editor registration expired');
    const { session, owner } = entry;
    const token = source.token;
    const result = await commandLog.run(owner, async () => {
      if (method === 'dotdir/executeCommand' && params.command?.startsWith('dotdir.hierarchy.')) {
        const direction = params.command.slice('dotdir.hierarchy.'.length);
        if (!Object.hasOwn(hierarchyDirections, direction)) return null;
        // A picker can outlive another request on this registration.
        const request = Object.create(session);
        request.commandRequest = {};
        await browseHierarchy(request, direction, doc, asPoint(params.active), token);
        return request.commandRequest.result ?? null;
      }
      if (method === 'dotdir/executeCommand' && params.command === 'dotdir.colorPresentation') {
        const editor = liveEditors?.visible.find((e: vscode.TextEditor) => e.document === doc);
        if (!editor) throw Error('Color editor closed');
        return chooseColor(
          {
            document: doc,
            selection: { active: asPoint(params.active) },
            edit: (fn: Parameters<vscode.TextEditor['edit']>[0]) => editor.edit(fn),
          },
          token,
        );
      }
      if (method === 'dotdir/visibleLenses') {
        // The desktop buffer can attach long after the extension opened the document.
        const lenses = await session.visibleLenses({ ...params, version: doc.version }, token);
        return lenses.map((lens: object) => ({ ...lens, version: params.version }));
      }
      if (method === 'dotdir/executeCommand' && params.command === 'dotdir.runLens')
        return session.runLens(doc, { ...params.lens, version: doc.version });
      if (method === 'dotdir/performCodeAction')
        return session.performCodeAction(params.action, token);
      if (method === 'textDocument/codeAction' || method === 'dotdir/semanticTokens')
        params.version = doc.version;
      return session.handle(method, params, token);
    });
    if (!token.isCancellationRequested)
      windowEvent({ kind: 'editorResult', id, result: result ?? null });
  } catch (error) {
    if (!source.token.isCancellationRequested)
      windowEvent({
        kind: 'editorResult',
        id,
        error: error instanceof Error ? error.message : String(error),
      });
  } finally {
    providerJobs.delete(id);
    source.dispose();
  }
}

// Listener ownership follows the activating extension, even in a shared host.
const commandFileSessions = new Map(),
  commandFileInterest = new Map();
const fileEmitters = { Create: 'created', Delete: 'deleted', Rename: 'renamed' } as const;
function dropCommandFiles(owner: string) {
  commandFileSessions.delete(owner);
  commandFileInterest.delete(owner);
  publishCommandCatalog();
}
function commandFileEvents() {
  const events: Record<string, any> = {};
  for (const [kind, did] of Object.entries(fileEmitters)) {
    for (const [phase, field] of [
      ['Will', 'will' + kind],
      ['Did', did],
    ]) {
      events['on' + phase + kind + 'Files'] = (...args: any[]) => {
        const owner = commandLog.getStore() ?? current?.extensionId;
        if (!owner) throw Error('Missing extension identity for file listener');
        let session = commandFileSessions.get(owner);
        if (!session) {
          session = new LanguageSession(api, true);
          commandFileSessions.set(owner, session);
          session.send = ({ params }: { params: any }) => {
            if (commandFileSessions.get(owner) !== session) return;
            if (Object.values(params).some(Boolean)) commandFileInterest.set(owner, params);
            else commandFileInterest.delete(owner);
            publishCommandCatalog();
          };
        }
        return session.fileOperationEvent(session[field])(...args);
      };
    }
  }
  return events;
}
async function commandFileOperation({
  owner,
  id,
  method,
  files,
}: {
  owner: any;
  id: any;
  method: any;
  files: any;
}) {
  const session = commandFileSessions.get(owner);
  let edits: any[] = [];
  try {
    if (!session) return;
    const kind = method.replace(/^dotdir\/(prepare|did)|Files$/g, '');
    const paths =
      kind === 'Rename'
        ? files.map(({ oldUri, newUri }: { oldUri: any; newUri: any }) => ({
            oldUri: Uri.parse(oldUri),
            newUri: Uri.parse(newUri),
          }))
        : files.map((uri: string) => Uri.parse(uri));
    await commandLog.run(owner, async () => {
      if (!id)
        return session[fileEmitters[kind as keyof typeof fileEmitters]].fire({ files: paths });
      const source = new CancellationTokenSource();
      const timer = setTimeout(() => source.cancel(), 15000);
      try {
        const docs = new Map(
          api.workspace.textDocuments.map((doc: vscode.TextDocument) => [doc.uri.toString(), doc]),
        );
        edits = await session.prepareFileEdits(session['will' + kind], paths, source.token, docs);
      } finally {
        clearTimeout(timer);
        source.dispose();
      }
    });
  } catch (error) {
    console.error(error);
  } finally {
    if (id) windowEvent({ kind: 'fileEdits', id, files: edits });
  }
}

export {
  commandFileEvents,
  commandFileInterest,
  commandFileOperation,
  commandProvider,
  commandProviderRequest,
  commandProviders,
  dropCommandFiles,
  publishCommandProviders,
};
