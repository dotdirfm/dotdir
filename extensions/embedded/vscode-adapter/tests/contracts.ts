// Compile-only checks. An unused @ts-expect-error fails the build if a boundary widens.
import type { Request } from '../src/protocol.js';
import type { EventEmitter } from '../src/events.js';
import type { showQuickPick } from '../src/vscode_prompts.js';
import type { Position } from '../src/positions.js';
import type * as vscode from 'vscode';

declare const event: EventEmitter<number>;
declare const point: Position;
declare const request: Extract<Request, { type: 'window' }>;
declare const pick: typeof showQuickPick;
const position: vscode.Position = point;
const single: Promise<{ label: string; id: number } | undefined> = pick([{ label: 'one', id: 1 }]);
const multiple: Promise<string[] | undefined> = pick(['one'], { canPickMany: true });
event.fire(1);
void request.event.event.kind;
// @ts-expect-error The envelope is not the event.
void request.event.kind;
// @ts-expect-error Subscribers expect numbers.
event.fire('one');
// @ts-expect-error Editor coordinates are numeric.
position.translate({ lineDelta: '1' });
void single;
void multiple;

// Match the serde fixtures in dotdir-vscode-protocol. Omitted arguments and a
// null editor are distinct on the wire, and JSON encodes u64 IDs as numbers.
const run = {
  type: 'run',
  id: 17,
  extension: 'example.tools',
  command: 'example.run',
  editor: null,
} satisfies Request;
const save = {
  type: 'will_save',
  id: 1,
  dirty: true,
  editor: {
    fileName: 'sample.ts',
    languageId: 'typescript',
    version: 3,
    text: 'abc',
    anchor: { line: 0, character: 2 },
    active: { line: 0, character: 0 },
  },
} satisfies Request;
void run;
void save;
// @ts-expect-error Rust serializes command IDs as JSON numbers.
const invalidId: Request = { ...run, id: '17' };
void invalidId;

declare const doc: import('../src/vscode_host.js').TextDocument;
doc satisfies vscode.TextDocument;
declare const range: import('../src/positions.js').Range;
doc.validateRange(range) satisfies vscode.Range;
// @ts-expect-error a position requires both line and character
doc.validatePosition({ line: 1 });

declare const fs: typeof import('../src/vscode_fs.js').workspaceFs;
declare const registerTree: typeof import('../src/extension_trees.js').createTreeView;
declare const windowRequest: typeof import('../src/extension_commands.js').windowRequest;
declare const prefs: typeof import('../src/vscode_configuration.js').getConfiguration;
declare const uri: vscode.Uri;
fs satisfies vscode.FileSystem;
fs.readFile(uri) satisfies Promise<Uint8Array>;
// @ts-expect-error a write requires bytes
fs.writeFile(uri, 'text');
registerTree<number>('sample', {
  // @ts-expect-error a provider must return children of the registered element type
  treeDataProvider: { getChildren: () => ['wrong'], getTreeItem: () => ({}) },
});
// @ts-expect-error an unspecified reply must be narrowed before use
windowRequest({ kind: 'document' }).then((reply) => reply.text);
// @ts-expect-error settings updates require a supported configuration target
prefs(undefined, {}, {}, {}, undefined, undefined).update('test', true, 'global');
// @ts-expect-error restoring a webview requires its identity and destination
const missingPanel: Extract<Request, { type: 'restore_panel' }> = {
  type: 'restore_panel',
  extension: 'sample',
};
void missingPanel;

declare const provider: typeof import('../src/command_providers.js').commandProvider;
const registerHover = provider('Hover');
registerHover('rust', { provideHover: () => undefined });
// @ts-expect-error a definition provider cannot be registered as a hover provider
registerHover('rust', { provideDefinition: () => undefined });
// @ts-expect-error semantic tokens require a legend as well as a provider
provider('DocumentSemanticTokens')('rust', { provideDocumentSemanticTokens: () => undefined });
// @ts-expect-error registration names come from the pinned VS Code declarations
provider('Misspelled');

declare const session: import('../src/vscode_language.js').LanguageSession;
void session.handle('dotdir/prepareCreate', { files: ['file:///new'] });
// @ts-expect-error a rename needs both the old and new URI
void session.handle('dotdir/prepareRename', { files: ['file:///new'] });
// @ts-expect-error incremental document changes need a version
void session.handle('textDocument/didChange', {
  textDocument: { uri: 'file:///a' },
  contentChanges: [],
});

declare const receive: typeof import('../src/extension_window.js').receiveServiceFrame;
// @ts-expect-error a terminal activation requires a link handle
receive({ protocol: 1, event: { kind: 'terminalProvider', action: 'activate' } });
declare const create: typeof import('../src/extension_window.js').createTerminal;
create('shell').processId satisfies Promise<number | undefined>;
// @ts-expect-error pseudoterminals need the actual PTY interface
create({ name: 'shell', pty: true });
declare const registerCustom: typeof import('../src/extension_custom.js').registerCustomEditorProvider;
registerCustom('text', { resolveCustomTextEditor: () => undefined });
// @ts-expect-error a binary editor needs a resolver as well as an opener
registerCustom('binary', { openCustomDocument: () => undefined });
