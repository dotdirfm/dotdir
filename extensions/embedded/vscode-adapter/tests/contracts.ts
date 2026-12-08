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
