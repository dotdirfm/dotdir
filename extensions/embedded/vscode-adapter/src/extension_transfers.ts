import type * as vscode from 'vscode';
import { asPoint, knownTextDocuments, liveEditors } from './extension_documents.js';
import { documentScore } from './provider_commands.js';
import { windowEvent } from './extension_window.js';
import { Disposable, commandLog } from './events.js';
import { Range } from './positions.js';
import {
  Uri,
  WorkspaceEdit,
  api,
  languageSession,
  workspaceBaseline,
  workspaceFiles,
} from './vscode_host.js';
import { CancellationTokenSource } from './vscode_prompts.js';
// Provider objects, prepared clipboard values and file readers stay in their host.
class DataTransferItem {
  declare value: unknown;

  constructor(value: unknown) {
    this.value = value;
  }
  async asString() {
    return typeof this.value === 'string' ? this.value : JSON.stringify(this.value);
  }
  asFile(): vscode.DataTransferFile | undefined {
    return undefined;
  }
}
class DataTransfer {
  #entries: [string, vscode.DataTransferItem][] = [];
  get size() {
    return this.#entries.length;
  }
  get(mime: string) {
    return this.#entries.find(([key]) => key === mime.toLowerCase())?.[1];
  }
  set(mime: string, item: vscode.DataTransferItem) {
    const key = mime.toLowerCase();
    this.#entries = this.#entries.filter(([k]) => k !== key);
    this.add(key, item);
  }
  add(mime: string, item: vscode.DataTransferItem) {
    this.#entries.push([mime.toLowerCase(), item]);
  }
  forEach(fn: Parameters<vscode.DataTransfer['forEach']>[0], self?: unknown) {
    for (const [key, item] of this) fn.call(self, item, key, this);
  }
  [Symbol.iterator]() {
    return this.#entries[Symbol.iterator]();
  }
}
class DocumentDropOrPasteEditKind {
  declare value: string;

  constructor(value: string) {
    this.value = value;
  }
  append(...parts: string[]) {
    return new DocumentDropOrPasteEditKind([this.value, ...parts].filter(Boolean).join('.'));
  }
  contains(other: vscode.DocumentDropOrPasteEditKind) {
    return !this.value || this.value === other.value || other.value.startsWith(this.value + '.');
  }
  intersects(other: vscode.DocumentDropOrPasteEditKind) {
    return this.contains(other) || other.contains(this);
  }
  static Empty = new DocumentDropOrPasteEditKind('');
  static Text = new DocumentDropOrPasteEditKind('text');
  static TextUpdateImports = new DocumentDropOrPasteEditKind('text.updateImports');
}
class DocumentDropEdit {
  declare insertText: string | vscode.SnippetString;
  declare title: string;
  declare kind: vscode.DocumentDropOrPasteEditKind;

  constructor(
    insertText: string | vscode.SnippetString,
    title: string,
    kind: vscode.DocumentDropOrPasteEditKind,
  ) {
    Object.assign(this, { insertText, title, kind });
  }
}
class DocumentPasteEdit extends DocumentDropEdit {}
const transferTypes = {
  DataTransfer,
  DataTransferItem,
  DocumentDropEdit,
  DocumentPasteEdit,
  DocumentDropOrPasteEditKind,
  DocumentPasteTriggerKind: { Automatic: 0, PasteAs: 1 },
};
type Paste = {
  mode: 'paste';
  provider: vscode.DocumentPasteEditProvider;
  metadata: vscode.DocumentPasteProviderMetadata;
};
type Drop = {
  mode: 'drop';
  provider: vscode.DocumentDropEditProvider;
  metadata?: vscode.DocumentDropEditProviderMetadata;
};
type Registration = (Paste | Drop) & { selector: vscode.DocumentSelector; owner: string };
type Offer = {
  owner: string;
  edit: vscode.DocumentDropEdit;
  resolve: () => Promise<vscode.DocumentDropEdit>;
};
type Point = import('./generated.js').Position;
type TransferEvent = { id: string } & (
  | { mode: 'cancel' }
  | { mode: 'resolve'; index: number }
  | {
      mode: 'copy' | 'paste' | 'drop';
      uri: string;
      ranges: { start: Point; end: Point }[];
      text: string;
      paths?: string[];
      copy?: string | null;
    }
);
const transferProviders = new Set<Registration>();
const transferJobs = new Map<
  string,
  {
    source: CancellationTokenSource;
    ranges: Range[];
    document?: vscode.TextDocument;
    offers: Offer[];
    docs: Map<string, vscode.TextDocument>;
    baseline: ReturnType<typeof workspaceBaseline>;
  }
>();
let transferClipboard:
    | { id: string; source: CancellationTokenSource; ready: Promise<DataTransfer> }
    | undefined,
  transferPublished = '';
function publishTransfers() {
  if (!transferProviders.size && !transferPublished) return;
  const docs = (liveEditors?.visible ?? []).map(
    ({ document }: { document: vscode.TextDocument }) => ({
      uri: document.uri.toString(),
      modes: [...transferProviders]
        .filter((p) => documentScore(p.selector, document) > 0)
        .map((p) => p.mode),
    }),
  );
  const key = JSON.stringify(docs);
  if (key !== transferPublished) {
    transferPublished = key;
    windowEvent({ kind: 'transferProviders', docs });
  }
}
function registerTransfer(selector: vscode.DocumentSelector, registration: Paste | Drop) {
  const owner = commandLog.getStore();
  if (!owner) throw Error('Missing extension identity for transfer provider');
  const p = { ...registration, selector, owner };
  transferProviders.add(p);
  publishTransfers();
  return new Disposable(() => {
    transferProviders.delete(p);
    publishTransfers();
  });
}
const transferLanguages: Pick<
  typeof vscode.languages,
  'registerDocumentPasteEditProvider' | 'registerDocumentDropEditProvider'
> = {
  registerDocumentPasteEditProvider: (selector, provider, metadata) =>
    registerTransfer(selector, { mode: 'paste', provider, metadata }),
  registerDocumentDropEditProvider: (selector, provider, metadata) =>
    registerTransfer(selector, { mode: 'drop', provider, metadata }),
};
function acceptsTransfer(types: readonly string[] | undefined, data: DataTransfer) {
  return (
    !types ||
    types.some((type: string) => {
      type = type.toLowerCase();
      return [...data].some(
        ([mime, item]) =>
          type === '*/*' ||
          type === mime ||
          (type === 'files' && item.asFile()) ||
          (type.endsWith('/*') && mime.startsWith(type.slice(0, -1))),
      );
    })
  );
}
function transferData(text: string, paths: string[] = []) {
  const data = new DataTransfer();
  data.set('text/plain', new DataTransferItem(text));
  if (paths?.length) {
    const uris = paths.map((path: string) => Uri.file(path));
    data.set('text/uri-list', new DataTransferItem(uris.map((u) => u.toString()).join('\r\n')));
    for (const uri of uris) {
      const name = uri.path.split('/').pop()!;
      const mime =
        {
          png: 'image/png',
          jpg: 'image/jpeg',
          jpeg: 'image/jpeg',
          gif: 'image/gif',
          svg: 'image/svg+xml',
          txt: 'text/plain',
          json: 'application/json',
        }[name.split('.').pop()!.toLowerCase()] ?? 'application/octet-stream';
      const file = { name, uri, data: async () => api.workspace.fs.readFile(uri) };
      const item = new DataTransferItem(uri.toString());
      item.asFile = () => file;
      data.add(mime, item);
    }
  }
  return data;
}
async function receiveTransfer(e: TransferEvent) {
  const { id, mode } = e;
  const existing = transferJobs.get(id);
  if (mode === 'cancel') {
    existing?.source.cancel();
    existing?.source.dispose();
    transferJobs.delete(id);
    return;
  }
  if (mode === 'resolve') {
    if (!existing) return;
    const { source, ranges, document, offers, baseline, docs } = existing;
    try {
      if (!document || !offers[e.index]) throw Error('Transfer offer is no longer available');
      const offer = offers[e.index];
      const resolved = await commandLog.run(offer.owner, offer.resolve);
      const changes = new WorkspaceEdit();
      if (
        resolved.additionalEdit &&
        (!(resolved.additionalEdit instanceof WorkspaceEdit) ||
          resolved.additionalEdit.operations.some((op: { text?: unknown }) => !op.text))
      )
        throw Error('File operations in transfer edits are unavailable');
      // Providers may reuse their edit. Keep the insertion local to this request.
      for (const [uri, edits] of resolved.additionalEdit?.entries() ?? []) changes.set(uri, edits);
      for (const range of ranges) {
        const text = resolved.insertText;
        if (typeof text === 'string') changes.replace(document.uri, range, text);
        else changes.set(document.uri, [{ range, snippet: text }]);
      }
      const files = await workspaceFiles(changes, docs, baseline);
      if (!source.token.isCancellationRequested) windowEvent({ kind: 'transferResult', id, files });
    } catch (error) {
      if (!source.token.isCancellationRequested)
        windowEvent({
          kind: 'transferResult',
          id,
          error: error instanceof Error ? error.message : String(error),
        });
    }
    return;
  }
  const document = liveEditors?.visible.find(
    (x: vscode.TextEditor) => x.document.uri.toString() === e.uri,
  )?.document;
  const providers = [...transferProviders].filter(
    (p) =>
      document &&
      p.mode === (mode === 'copy' ? 'paste' : mode) &&
      documentScore(p.selector, document) > 0,
  );
  const ranges = e.ranges.map((r) => new Range(asPoint(r.start), asPoint(r.end)));
  const data = transferData(e.text, e.paths);
  const source = new CancellationTokenSource(),
    token = source.token;
  if (mode === 'copy') {
    transferClipboard?.source.cancel();
    const ready = (async () => {
      for (const p of providers) {
        try {
          if (!document || p.mode !== 'paste') continue;
          await commandLog.run(p.owner, () =>
            p.provider.prepareDocumentPaste?.(document, ranges, data, token),
          );
        } catch (error) {
          console.warn(error);
        }
      }
      return data;
    })();
    transferClipboard = { id, source, ready };
    return;
  }
  const docs = new Map(
    knownTextDocuments(languageSession?.documents.values() ?? []).map((d) => [d.uri.toString(), d]),
  );
  if (document) docs.set(e.uri, document);
  const offers: Offer[] = [];
  transferJobs.set(id, {
    source,
    ranges,
    document,
    offers,
    docs,
    baseline: workspaceBaseline(docs),
  });
  if (mode === 'paste' && e.copy && transferClipboard?.id === e.copy) {
    for (const [key, item] of await transferClipboard.ready) data.set(key, item);
  }
  for (const p of providers) {
    if (token.isCancellationRequested) return;
    if (!document) continue;
    const types = p.mode === 'paste' ? p.metadata?.pasteMimeTypes : p.metadata?.dropMimeTypes;
    if (!acceptsTransfer(types, data)) continue;
    try {
      if (p.mode === 'paste') {
        const edits = await commandLog.run(p.owner, () =>
          p.provider.provideDocumentPasteEdits?.(
            document,
            ranges,
            data,
            { only: undefined, triggerKind: 0 },
            token,
          ),
        );
        for (const edit of [edits ?? []].flat())
          offers.push({
            owner: p.owner,
            edit,
            resolve: async () => (await p.provider.resolveDocumentPasteEdit?.(edit, token)) ?? edit,
          });
      } else if (ranges.length) {
        const edits = await commandLog.run(p.owner, () =>
          p.provider.provideDocumentDropEdits(document, ranges[0].start, data, token),
        );
        for (const edit of [edits ?? []].flat())
          offers.push({
            owner: p.owner,
            edit,
            resolve: async () => (await p.provider.resolveDocumentDropEdit?.(edit, token)) ?? edit,
          });
      }
    } catch (error) {
      console.warn(error);
    }
  }
  if (!token.isCancellationRequested)
    windowEvent({
      kind: 'transferOffers',
      id,
      offers: offers.map(({ owner, edit }) => ({
        title: edit.title || owner,
        kind: edit.kind?.value,
        yields: edit.yieldTo?.map((k) => k.value) ?? [],
      })),
    });
}

export { publishTransfers, receiveTransfer, transferLanguages, transferTypes };
