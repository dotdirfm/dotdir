import { readFile, realpath, stat } from 'node:fs/promises';
import { isAbsolute, relative, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { getLanguageService } from 'vscode-json-languageservice';
import { TextDocument } from 'vscode-languageserver-textdocument';
import { createMessageConnection, StreamMessageReader, StreamMessageWriter } from 'vscode-jsonrpc/node.js';
import { SnippetParser } from '@qualified/vscode-snippet-parser';

const rpc = createMessageConnection(new StreamMessageReader(process.stdin), new StreamMessageWriter(process.stdout));
const documents = new Map();
const limit = 5 * 1024 * 1024;
let service;

function schemaLoader(roots, trusted) {
  return async address => {
    const url = new URL(address);
    if (url.protocol === 'file:') {
      const file = await realpath(fileURLToPath(url));
      if (!roots.some(root => {
        const part = relative(root, file);
        return part !== '..' && !part.startsWith('..' + sep) && !isAbsolute(part);
      })) throw new Error('Schema is outside the permitted folders');
      const info = await stat(file);
      if (!info.isFile() || info.size > limit) throw new Error('Invalid schema file or schema exceeds 5 MiB');
      return readFile(file, 'utf8');
    }
    if (!trusted) throw new Error('Remote schemas require a trusted workspace');
    // Older extensions still use http identifiers for SchemaStore.
    if (url.protocol === 'http:') url.protocol = 'https:';
    if (url.protocol !== 'https:') throw new Error('Unsupported schema URL');
    const signal = AbortSignal.timeout(7000);
    for (let redirects = 0; redirects < 6; redirects++) {
      const response = await fetch(url, { signal, redirect: 'manual' });
      if ([301, 302, 303, 307, 308].includes(response.status)) {
        await response.body?.cancel();
        const location = response.headers.get('location');
        if (!location) throw new Error('Missing schema redirect location');
        const next = new URL(location, url);
        if (next.protocol !== 'https:') throw new Error('Schema redirect requires HTTPS');
        url.href = next.href;
        continue;
      }
      if (!response.ok) {
        await response.body?.cancel();
        throw new Error('Schema request failed (HTTP ' + response.status + ')');
      }
      const chunks = [];
      let size = 0;
      for await (const chunk of response.body) {
        size += chunk.length;
        if (size > limit) throw new Error('Schema exceeds 5 MiB');
        chunks.push(chunk);
      }
      return Buffer.concat(chunks).toString('utf8');
    }
    throw new Error('Too many schema redirects');
  };
}

rpc.onRequest('initialize', async ({ initializationOptions: options, capabilities, rootUri }) => {
  const roots = options.extensionRoots.map(uri => fileURLToPath(uri));
  if (options.trusted && rootUri) roots.push(await realpath(fileURLToPath(rootUri)));
  service = getLanguageService({
    clientCapabilities: capabilities,
    schemaRequestService: schemaLoader(roots, options.trusted),
    workspaceContext: { resolveRelativePath: (ref, base) => new URL(ref, base).href }
  });
  service.configure({ validate: true, schemas: options.schemas });
  return { capabilities: { textDocumentSync: 2, completionProvider: {}, hoverProvider: true,
    diagnosticProvider: { interFileDependencies: true, workspaceDiagnostics: false } } };
});

function track(document) {
  documents.set(document.uri, { document, parsed: service.parseJSONDocument(document) });
}
rpc.onNotification('textDocument/didOpen', ({ textDocument: d }) => {
  track(TextDocument.create(d.uri, d.languageId, d.version, d.text));
  rpc.sendNotification('dotdir/documentReady', { uri: d.uri });
});
rpc.onNotification('textDocument/didChange', ({ textDocument: d, contentChanges }) => {
  const entry = documents.get(d.uri);
  if (entry) track(TextDocument.update(entry.document, contentChanges, d.version));
});
rpc.onNotification('textDocument/didClose', ({ textDocument }) => documents.delete(textDocument.uri));
rpc.onNotification('textDocument/didSave', ({ textDocument }) => {
  if (service.resetSchema(textDocument.uri)) rpc.sendRequest('workspace/diagnostic/refresh').catch(() => {});
});
rpc.onRequest('textDocument/diagnostic', async ({ textDocument }) => {
  const entry = documents.get(textDocument.uri);
  if (!entry) return { kind: 'full', items: [] };
  const syntax = entry.document.languageId === 'jsonc' ? 'ignore' : 'error';
  const items = await service.doValidation(entry.document, entry.parsed, {
    comments: syntax, trailingCommas: syntax, schemaValidation: 'error'
  });
  return { kind: 'full', items };
});
rpc.onRequest('textDocument/completion', async ({ textDocument, position }) => {
  const entry = documents.get(textDocument.uri);
  if (!entry) return [];
  const result = await service.doComplete(entry.document, position, entry.parsed);
  // DotDir's editor accepts plain text edits. Preserve snippet defaults and escaped literals.
  for (const item of result.items) {
    if (item.insertTextFormat !== 2) continue;
    if (item.textEdit) item.textEdit.newText = new SnippetParser().parse(item.textEdit.newText).toString();
    if (item.insertText) item.insertText = new SnippetParser().parse(item.insertText).toString();
    item.insertTextFormat = 1;
  }
  return result;
});
rpc.onRequest('textDocument/hover', ({ textDocument, position }) => {
  const entry = documents.get(textDocument.uri);
  return entry ? service.doHover(entry.document, position, entry.parsed) : null;
});
rpc.onRequest('textDocument/definition', () => null);
rpc.onRequest('shutdown', () => null);
rpc.onNotification('exit', () => process.exit(0));
rpc.listen();
