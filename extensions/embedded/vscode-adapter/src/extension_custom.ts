import type * as vscode from 'vscode';
import { Disposable, EventEmitter, commandLog } from './events.js';
import { localFiles } from './vscode_fs.js';
import {
  Uri,
  activatePackage,
  api,
  collectEditorEdits,
  commandConfiguration,
  createWebviewPanel,
  extensions,
  languageSession,
} from './vscode_host.js';
import { basename, resolve } from 'node:path';
import { createHash } from 'node:crypto';
import { windowEvent } from './extension_window.js';
import { panelUUID } from './extension_webviews.js';
import { CancellationTokenSource } from './vscode_prompts.js';
import {
  documentFromSnapshot,
  documentRevisions,
  managedOpenTextDocument,
  managedShowTextDocument,
} from './extension_documents.js';
import { windowRequest } from './extension_commands.js';
// The provider owns each document. Tabs own separate panels and share a single
// serialized history and backup queue for that document.
const customProviders = new Map(),
  customViews = new Map(),
  customDocuments = new Map();
let nextCustomView = 0;
const customChanges = new EventEmitter(),
  customSaves = new EventEmitter();
function registerCustomEditorProvider(
  type: string,
  provider: vscode.CustomEditorProvider & Partial<vscode.CustomTextEditorProvider>,
  options: Parameters<typeof vscode.window.registerCustomEditorProvider>[2] & {} = {},
) {
  if (customProviders.has(type)) throw Error('Duplicate custom editor ' + type);
  const owner = commandLog.getStore(),
    entry = { owner, provider, options };
  const subscription = provider.onDidChangeCustomDocument?.((event) => {
    for (const promise of customDocuments.values())
      void promise.then(
        (doc: CustomState) => {
          if (doc.entry !== entry || doc.document !== event.document) return;
          const before = doc.version;
          doc.version = ++doc.serial;
          doc.redo = [];
          if (
            'undo' in event &&
            'redo' in event &&
            typeof event.undo === 'function' &&
            typeof event.redo === 'function'
          )
            doc.undo.push({ event, before, after: doc.version });
          else doc.undo = [];
          publishCustom(doc);
          if (typeof provider.backupCustomDocument === 'function')
            queueCustom(doc, () => backupCustom(doc)).catch(customError);
        },
        () => {},
      );
  });
  customProviders.set(type, entry);
  languageSession?.publishCommands();
  return new Disposable(() => {
    if (customProviders.get(type) !== entry) return;
    customProviders.delete(type);
    subscription?.dispose();
    languageSession?.publishCommands();
  });
}
function customError(e: any) {
  return api.window.showErrorMessage(String(e?.message ?? e));
}
type CustomState = Awaited<ReturnType<typeof loadCustom>> & {
  backup?: vscode.CustomDocumentBackup;
};
function queueCustom(doc: CustomState, fn: (...args: any[]) => any) {
  const next = doc.pending.then(() => commandLog.run(doc.entry.owner, fn));
  doc.pending = next.catch(() => {});
  return next;
}
function dirtyCustom(doc: CustomState) {
  return doc.text ? doc.document.isDirty : doc.version !== doc.saved;
}
function publishCustom(doc: CustomState) {
  for (const view of doc.views)
    windowEvent({ kind: 'custom', action: 'update', handle: view.handle, dirty: dirtyCustom(doc) });
}
async function clearBackup(doc: CustomState) {
  const old = doc.backup;
  await doc.storage.update(doc.backupKey, undefined);
  doc.backup = undefined;
  await old?.delete();
}
async function backupCustom(doc: CustomState) {
  if (!dirtyCustom(doc)) return clearBackup(doc);
  const dir = resolve(doc.directory, 'custom-backups');
  await localFiles.mkdir(dir, { recursive: true });
  const destination = Uri.file(resolve(dir, panelUUID()));
  const backup = await doc.entry.provider.backupCustomDocument(
    doc.document,
    { destination },
    doc.token,
  );
  const old = doc.backup;
  await doc.storage.update(doc.backupKey, backup.id);
  doc.backup = backup;
  if (old?.id !== backup.id) await old?.delete();
}
async function loadCustom(entry: any, type: string, uri: vscode.Uri, key: string) {
  const { provider, owner } = entry;
  const context = extensions.get(owner)?.customContext;
  if (!context) throw Error('Custom editor extension is not active: ' + owner);
  const storage = context.globalState,
    backupKey = 'dotdir.backup.' + key;
  const text = !!provider.resolveCustomTextEditor;
  const backupId = text ? undefined : storage.get(backupKey);
  const source = new CancellationTokenSource();
  const document = text
    ? await managedOpenTextDocument(uri)
    : await provider.openCustomDocument(uri, { backupId }, source.token);
  return {
    entry,
    type,
    uri,
    key,
    text,
    document,
    storage,
    backupKey,
    directory:
      context.globalStorageUri?.fsPath ??
      resolve(
        commandConfiguration.storage!,
        '..',
        'custom',
        createHash('sha256').update(owner).digest('hex'),
      ),
    source,
    token: source.token,
    views: new Set<any>(),
    pending: Promise.resolve(),
    undo: [] as any[],
    redo: [] as any[],
    version: 0,
    serial: 0,
    saved: backupId ? -1 : 0,
  };
}
async function openCustom(
  type: string,
  uri: vscode.Uri,
  options: Record<string, any> = {},
): Promise<any> {
  if (!customProviders.has(type)) {
    const owner = [...extensions.values()].find((record) =>
      record.metadata.packageJSON.contributes?.customEditors?.some(
        (editor) => editor.viewType === type,
      ),
    );
    if (owner) await activatePackage(owner, extensions.get(commandLog.getStore() ?? ''));
  }
  const entry = customProviders.get(type);
  if (!entry) throw Error('Custom editor unavailable: ' + type);
  if (commandLog.getStore() !== entry.owner)
    return commandLog.run(entry.owner, () => openCustom(type, uri, options));
  const key = JSON.stringify([type, uri.toString()]);
  if (!customDocuments.has(key))
    customDocuments.set(
      key,
      loadCustom(entry, type, uri, key).catch((e) => {
        customDocuments.delete(key);
        throw e;
      }),
    );
  const doc = await customDocuments.get(key);
  const column = typeof options === 'number' ? options : (options.viewColumn ?? 1);
  const existing = [...doc.views].find(
    (v) =>
      (!doc.text && !entry.options.supportsMultipleEditorsPerDocument) ||
      (!options.newView && v.column === column),
  );
  if (existing) {
    windowEvent({
      kind: 'custom',
      action: 'reveal',
      handle: existing.handle,
      pin: options.preview === false,
      oppositeSource: options.oppositeSource,
    });
    existing.panel.reveal();
    return;
  }
  if (doc.text)
    await managedShowTextDocument(doc.document, {
      viewColumn: column,
      preview: false,
      preserveFocus: true,
    });
  const handle = ++nextCustomView;
  const panel = commandLog.run(entry.owner, () =>
    createWebviewPanel(type, basename(uri.fsPath), column, {
      ...entry.options.webviewOptions,
      dotdirCustom: handle,
    }),
  );
  const view = { doc, panel, handle, column };
  customViews.set(handle, view);
  doc.views.add(view);
  panel.requestClose = () => customAction(handle, 'close');
  panel.onDidDispose(() => {
    customViews.delete(handle);
    doc.views.delete(view);
    windowEvent({ kind: 'custom', action: 'closed', handle });
    if (!doc.views.size)
      void queueCustom(doc, async () => {
        if (doc.views.size) return;
        customDocuments.delete(key);
        doc.source.cancel();
        doc.source.dispose();
        if (!doc.text) doc.document.dispose();
      }).catch(customError);
  });
  try {
    const provider = entry.provider;
    const initialDirty = dirtyCustom(doc);
    // Publish the owning tab before the provider can launch its webview.
    if (customViews.has(handle))
      windowEvent({
        kind: 'custom',
        action: 'open',
        viewType: type,
        handle,
        path: uri.fsPath,
        column,
        preview: options.preview !== false,
        oppositeSource: options.oppositeSource,
        dirty: initialDirty,
        text: doc.text,
        editable: doc.text || !!provider.saveCustomDocument,
        backup: !!provider.backupCustomDocument,
        multiple: doc.text || !!entry.options.supportsMultipleEditorsPerDocument,
      });
    await (doc.text ? provider.resolveCustomTextEditor : provider.resolveCustomEditor).call(
      provider,
      doc.document,
      panel,
      doc.token,
    );
    if (dirtyCustom(doc) !== initialDirty) publishCustom(doc);
  } catch (e) {
    panel.dispose();
    throw e;
  }
}
async function customAction(handle: number, action: string) {
  const view = customViews.get(handle);
  if (!view) return;
  const { doc, panel, column } = view;
  const {
    entry: { provider },
    document,
    token,
  } = doc;
  if (action === 'show') {
    panel.reveal();
    return;
  }
  if (action === 'another') {
    await openCustom(doc.type, doc.uri, {
      viewColumn: column === 1 ? 2 : 1,
      preview: false,
      newView: true,
    }).catch(customError);
    return;
  }
  return queueCustom(doc, async () => {
    if (!doc.views.has(view)) return;
    if (action === 'close' || action === 'detach') {
      if (!doc.text && doc.views.size === 1 && dirtyCustom(doc)) {
        const answer = await api.window.showWarningMessage(
          'Save changes to ' + panel.title + ' before closing?',
          'Save',
          'Discard',
          'Cancel',
        );
        if (answer === 'Save') {
          await save();
          if (dirtyCustom(doc)) return;
        } else if (answer === 'Discard') await clearBackup(doc);
        else return;
      }
      panel.dispose();
      return;
    }
    async function save() {
      if (doc.text) {
        if (!(await document.save())) throw Error('The text document was not saved.');
        return;
      }
      const version = doc.version;
      await provider.saveCustomDocument(document, token);
      doc.saved = version;
      if (!dirtyCustom(doc)) await clearBackup(doc);
    }
    if (action === 'save') await save();
    else if (action === 'saveAs') {
      const target = await api.window.showSaveDialog({ defaultUri: doc.uri });
      if (!target) return;
      await provider.saveCustomDocumentAs(document, target, token);
    } else if (action === 'backup') await backupCustom(doc);
    else if (action === 'revert') {
      if (
        (await api.window.showWarningMessage(
          'Discard changes to ' + panel.title + '?',
          'Revert',
          'Cancel',
        )) !== 'Revert'
      )
        return;
      await provider.revertCustomDocument(document, token);
      doc.undo = [];
      doc.redo = [];
      doc.version = doc.saved;
      await clearBackup(doc);
    } else if (action === 'undo' || action === 'redo') {
      const undo = action === 'undo',
        from = undo ? doc.undo : doc.redo,
        to = undo ? doc.redo : doc.undo;
      const edit = from.at(-1);
      if (!edit) return;
      await edit.event[action]();
      from.pop();
      to.push(edit);
      doc.version = undo ? edit.before : edit.after;
      if (typeof provider.backupCustomDocument === 'function') await backupCustom(doc);
    }
    publishCustom(doc);
  }).catch(customError);
}
async function applyCustomText(edit: any) {
  if (edit.size !== 1 || edit.operations.some((op: any) => !op.text)) return false;
  const [[uri, edits]] = edit.entries();
  const doc = [...customViews.values()].find(
    (v) => v.doc.text && v.doc.uri.toString() === uri.toString(),
  )?.doc;
  if (!doc) return false;
  const updated = await windowRequest<import('./extension_documents.js').DocumentSnapshot | null>({
    kind: 'document',
    action: 'edit',
    uri: uri.toString(),
    revision: documentRevisions.get(doc.document),
    edits: collectEditorEdits(doc.document, (builder) => {
      for (const edit of edits) builder.replace(edit.range, edit.newText);
    }),
  });
  if (updated) documentFromSnapshot(updated, doc.document);
  return !!updated;
}

export {
  applyCustomText,
  customAction,
  customChanges,
  customProviders,
  customSaves,
  customViews,
  openCustom,
  publishCustom,
  registerCustomEditorProvider,
};
