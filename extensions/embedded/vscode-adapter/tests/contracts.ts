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
