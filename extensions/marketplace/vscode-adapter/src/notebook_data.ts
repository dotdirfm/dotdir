import type * as vscode from "vscode";
type Metadata = Record<string, unknown>;
export class NotebookRange {
  readonly start: number;
  readonly end: number;
  constructor(start: number, end: number) {
    if (!Number.isInteger(start) || !Number.isInteger(end) || Math.min(start, end) < 0)
      throw RangeError("Invalid cell range");
    this.start = Math.min(start, end);
    this.end = Math.max(start, end);
  }
  get isEmpty() {
    return this.start === this.end;
  }
  with(change: { start?: number; end?: number }) {
    return new NotebookRange(change.start ?? this.start, change.end ?? this.end);
  }
}
export class NotebookCellOutputItem {
  data: Uint8Array;
  mime: string;
  constructor(data: Uint8Array, mime: string) {
    this.data = data;
    this.mime = mime;
  }
  static text(value: string, mime = "text/plain") {
    return new NotebookCellOutputItem(new TextEncoder().encode(value), mime);
  }
  static json(value: unknown, mime = "application/json") {
    return this.text(JSON.stringify(value), mime);
  }
  static stdout(value: string) {
    return this.text(value, "application/vnd.code.notebook.stdout");
  }
  static stderr(value: string) {
    return this.text(value, "application/vnd.code.notebook.stderr");
  }
  static error(value: Error) {
    return this.json(
      { name: value.name, message: value.message, stack: value.stack },
      "application/vnd.code.notebook.error",
    );
  }
}
export class NotebookCellOutput {
  items: NotebookCellOutputItem[];
  metadata?: Metadata;
  constructor(items: NotebookCellOutputItem[], metadata?: Metadata) {
    this.items = items;
    this.metadata = metadata;
  }
}
export class NotebookCellData {
  kind: vscode.NotebookCellKind;
  value: string;
  languageId: string;
  metadata?: Metadata;
  outputs?: NotebookCellOutput[];
  executionSummary?: vscode.NotebookCellExecutionSummary;
  constructor(kind: vscode.NotebookCellKind, value: string, languageId: string) {
    this.kind = kind;
    this.value = value;
    this.languageId = languageId;
  }
}
export class NotebookData {
  cells: NotebookCellData[];
  metadata?: Metadata;
  constructor(cells: NotebookCellData[]) {
    this.cells = cells;
  }
}
export class NotebookEdit {
  range: NotebookRange;
  newCells: NotebookCellData[];
  newCellMetadata?: Metadata;
  newNotebookMetadata?: Metadata;
  constructor(range: NotebookRange, cells: NotebookCellData[]) {
    this.range = range;
    this.newCells = cells;
  }
  static replaceCells(range: NotebookRange, cells: NotebookCellData[]) {
    return new NotebookEdit(range, cells);
  }
  static insertCells(index: number, cells: NotebookCellData[]) {
    return new NotebookEdit(new NotebookRange(index, index), cells);
  }
  static deleteCells(range: NotebookRange) {
    return new NotebookEdit(range, []);
  }
  static updateCellMetadata(index: number, newCellMetadata: Metadata) {
    return Object.assign(new NotebookEdit(new NotebookRange(index, index), []), {
      newCellMetadata,
    });
  }
  static updateNotebookMetadata(newNotebookMetadata: Metadata) {
    return Object.assign(new NotebookEdit(new NotebookRange(0, 0), []), { newNotebookMetadata });
  }
}
class NotebookCellStatusBarItem {
  text: string;
  alignment: vscode.NotebookCellStatusBarAlignment;
  constructor(text: string, alignment: vscode.NotebookCellStatusBarAlignment) {
    this.text = text;
    this.alignment = alignment;
  }
}
class TabInputNotebookDiff {
  readonly original: vscode.Uri;
  readonly modified: vscode.Uri;
  readonly notebookType: string;
  constructor(original: vscode.Uri, modified: vscode.Uri, notebookType: string) {
    this.original = original;
    this.modified = modified;
    this.notebookType = notebookType;
  }
}
export const notebookDataApi = {
  NotebookEdit,
  NotebookData,
  NotebookRange,
  NotebookCellData,
  NotebookCellOutput,
  NotebookCellOutputItem,
  NotebookCellStatusBarItem,
  TabInputNotebookDiff,
  NotebookCellKind: { Markup: 1, Code: 2 },
  NotebookCellStatusBarAlignment: { Left: 1, Right: 2 },
  NotebookControllerAffinity: { Default: 1, Preferred: 2 },
  NotebookEditorRevealType: { Default: 0, InCenter: 1, InCenterIfOutsideViewport: 2, AtTop: 3 },
};
