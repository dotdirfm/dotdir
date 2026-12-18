import type * as vscode from "vscode";
import { Disposable, commandLog } from "./events";
import { Uri, api, applyBackgroundText, current } from "./vscode_host";
import { LanguageSession, chooseColor, documentMatches } from "./vscode_language";
import { asPoint, documentRevisions, liveEditors } from "./extension_documents";
import { windowEvent } from "./extension_window";
import { CancellationTokenSource } from "./vscode_prompts";
import { browseHierarchy, hierarchyDirections } from "./hierarchy";
import { publishCommandCatalog } from "./extension_commands";

// Keep callbacks, lazy results and command arguments in the activating process.
// Each registration gets its own request cache, even for identical selectors.
const commandProviders = new Map(),
  providerJobs = new Map();
let nextProvider = 0,
  publishedProviders = "[]";
// Derive the public signatures (including overloads) from the pinned VS Code API.
type Registrations = {
  [
    K in keyof typeof vscode.languages as K extends `register${infer Kind}Provider` ? Kind : never
  ]: (typeof vscode.languages)[K];
};
type CommandRegistrations = Omit<Registrations, "WorkspaceSymbol"> & {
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
    if (!owner) throw Error("Missing extension identity for editor provider");
    const handle = ++nextProvider;
    const session = new LanguageSession(api, true);
    session.applyWorkspaceEdit = async (edit, baseline) => {
      if (!(await applyBackgroundText(edit, baseline))) throw Error("Workspace edit rejected");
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
      "provideDocumentHighlights",
      "provideDocumentLinks",
      "resolveDocumentLink",
      "provideFoldingRanges",
      "provideDocumentColors",
      "provideColorPresentations",
    ]) {
      const callback = Reflect.get(provider, method);
      if (typeof callback === "function")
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
        kind === "Configuration"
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
      const revision = doc && documentRevisions.get(doc);
      if (!revision) return;
      docs.push({
        handle,
        owner,
        uri: params.uri,
        revision,
        providers: { ...params, willSave: false },
      });
    };
    LanguageSession.prototype.publishEditorProviders.call(session);
  }
  const key = JSON.stringify(docs);
  if (key !== publishedProviders) {
    publishedProviders = key;
    windowEvent({ kind: "editorRegistrations", docs });
  }
}

type EditorRequest = { id: string } & (
  | { cancel: true }
  | {
      cancel?: false;
      handle: number;
      uri: string;
      revision: string;
      method: string;
      params: {
        command?: string;
        active?: Parameters<typeof asPoint>[0];
        hint?: { id: number; part: number };
        lens?: Parameters<LanguageSession["runLens"]>[1];
        action?: Parameters<LanguageSession["performCodeAction"]>[0];
      } & Partial<Parameters<LanguageSession["visibleLenses"]>[0]>;
    }
);
async function commandProviderRequest(event: EditorRequest) {
  const { id } = event;
  if (event.cancel) {
    providerJobs.get(id)?.source.cancel();
    return;
  }
  const { handle, uri, revision, method, params } = event;
  const entry = commandProviders.get(handle);
  const source = new CancellationTokenSource();
  providerJobs.set(id, { entry, source });
  try {
    const doc = entry?.session.documents.get(uri);
    if (!doc || documentRevisions.get(doc) !== revision) throw Error("Editor registration expired");
    const { session, owner } = entry;
    const token = source.token;
    const result = await commandLog.run(owner, async () => {
      if (method === "dotdir/executeCommand" && params.command?.startsWith("dotdir.hierarchy.")) {
        if (!params.active) throw Error("Missing hierarchy position");
        const direction = params.command.slice("dotdir.hierarchy.".length);
        if (!Object.hasOwn(hierarchyDirections, direction)) return null;
        // A picker can outlive another request on this registration.
        const request = Object.create(session);
        request.commandRequest = {};
        await browseHierarchy(
          request,
          direction as keyof typeof hierarchyDirections,
          doc,
          asPoint(params.active),
          token,
        );
        return request.commandRequest.result ?? null;
      }
      if (method === "dotdir/executeCommand" && params.command === "dotdir.colorPresentation") {
        if (!params.active) throw Error("Missing color position");
        const editor = liveEditors?.visible.find((e) => e.document === doc);
        if (!editor) throw Error("Color editor closed");
        return chooseColor(
          {
            document: doc,
            selection: { active: asPoint(params.active) },
            edit: (fn) => editor.edit(fn),
          },
          token,
        );
      }
      if (method === "dotdir/visibleLenses") {
        // The desktop buffer can attach long after the extension opened the document.
        const { textDocument, generation, rows } = params;
        if (!textDocument || generation === undefined || !rows)
          throw Error("Missing lens viewport");
        const lenses = await session.visibleLenses(
          { textDocument, generation, rows, version: doc.version },
          token,
        );
        return lenses.map((lens: object) => ({ ...lens, version: params.version }));
      }
      if (method === "dotdir/executeCommand" && params.command === "dotdir.runHint" && params.hint)
        return session.runHint(doc, params.hint.id, params.hint.part);
      if (method === "dotdir/executeCommand" && params.command === "dotdir.runLens" && params.lens)
        return session.runLens(doc, { ...params.lens, version: doc.version });
      if (method === "dotdir/performCodeAction" && params.action)
        return session.performCodeAction(params.action, token);
      if (method === "textDocument/codeAction" || method === "dotdir/semanticTokens")
        params.version = doc.version;
      return session.handleWire(method, params, token);
    });
    if (!token.isCancellationRequested)
      windowEvent({ kind: "editorResult", id, result: result ?? null });
  } catch (error) {
    if (!source.token.isCancellationRequested)
      windowEvent({
        kind: "editorResult",
        id,
        error: error instanceof Error ? error.message : String(error),
      });
  } finally {
    providerJobs.delete(id);
    source.dispose();
  }
}

// Listener ownership follows the activating extension, even in a shared host.
const commandFileSessions = new Map<string, LanguageSession>(),
  commandFileInterest = new Map<string, Parameters<LanguageSession["publishFileInterest"]>[0]>();
function dropCommandFiles(owner: string) {
  commandFileSessions.delete(owner);
  commandFileInterest.delete(owner);
  publishCommandCatalog();
}
function commandFileEvents() {
  function listen<T>(select: (session: LanguageSession) => vscode.Event<T>): vscode.Event<T> {
    return (...args) => {
      const owner = commandLog.getStore() ?? current?.extensionId;
      if (!owner) throw Error("Missing extension identity for file listener");
      let session = commandFileSessions.get(owner);
      if (!session) {
        session = new LanguageSession(api, true);
        commandFileSessions.set(owner, session);
        session.publishFileInterest = (params) => {
          if (commandFileSessions.get(owner) !== session) return;
          if (Object.values(params).some(Boolean)) commandFileInterest.set(owner, params);
          else commandFileInterest.delete(owner);
          publishCommandCatalog();
        };
      }
      return select(session)(...args);
    };
  }
  return {
    onWillCreateFiles: listen((s) => s.fileOperationEvent(s.willCreate)),
    onWillDeleteFiles: listen((s) => s.fileOperationEvent(s.willDelete)),
    onWillRenameFiles: listen((s) => s.fileOperationEvent(s.willRename)),
    onDidCreateFiles: listen((s) => s.fileOperationEvent(s.created)),
    onDidDeleteFiles: listen((s) => s.fileOperationEvent(s.deleted)),
    onDidRenameFiles: listen((s) => s.fileOperationEvent(s.renamed)),
  };
}
type FileOperation = { owner: string; id: string | null } & (
  | {
      method: "dotdir/prepareRename" | "dotdir/didRenameFiles";
      files: { oldUri: string; newUri: string }[];
    }
  | {
      method:
        | "dotdir/prepareCreate"
        | "dotdir/didCreate"
        | "dotdir/prepareDelete"
        | "dotdir/didDelete";
      files: string[];
    }
);
async function commandFileOperation({ owner, id, method, files }: FileOperation) {
  const session = commandFileSessions.get(owner);
  let edits: Awaited<ReturnType<LanguageSession["prepareFileEdits"]>> = [];
  try {
    if (!session) return;
    await commandLog.run(owner, async () => {
      const source = new CancellationTokenSource();
      const timer = setTimeout(() => source.cancel(), 15000);
      try {
        const docs = new Map(api.workspace.textDocuments.map((doc) => [doc.uri.toString(), doc]));
        if (method === "dotdir/prepareRename" || method === "dotdir/didRenameFiles") {
          const paths = files.map(({ oldUri, newUri }) => ({
            oldUri: Uri.parse(oldUri, true),
            newUri: Uri.parse(newUri, true),
          }));
          if (!id) return session.renamed.fire({ files: paths });
          edits = await session.prepareFileEdits(session.willRename, paths, source.token, docs);
        } else {
          const paths = files.map((uri) => {
            if (typeof uri !== "string") throw TypeError("Expected a file URI");
            return Uri.parse(uri, true);
          });
          const create = method === "dotdir/prepareCreate" || method === "dotdir/didCreate";
          if (!id) return (create ? session.created : session.deleted).fire({ files: paths });
          edits = await session.prepareFileEdits(
            create ? session.willCreate : session.willDelete,
            paths,
            source.token,
            docs,
          );
        }
      } finally {
        clearTimeout(timer);
        source.dispose();
      }
    });
  } catch (error) {
    console.error(error);
  } finally {
    if (id) windowEvent({ kind: "fileEdits", id, files: edits });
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
