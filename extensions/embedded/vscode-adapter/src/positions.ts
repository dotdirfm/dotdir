import type * as vscode from 'vscode';

type Point = Pick<vscode.Position, 'line' | 'character'>;

export class Position implements Omit<vscode.Position, 'toJSON'> {
  readonly line: number;
  readonly character: number;
  constructor(line: number, character: number) {
    if (
      !Number.isSafeInteger(line) ||
      line < 0 ||
      !Number.isSafeInteger(character) ||
      character < 0
    )
      throw new RangeError('Invalid position');
    this.line = line;
    this.character = character;
  }
  compareTo(other: Point) {
    return Math.sign(this.line - other.line || this.character - other.character);
  }
  isEqual(other: Point) {
    return this.compareTo(other) === 0;
  }
  isBefore(other: Point) {
    return this.compareTo(other) < 0;
  }
  isBeforeOrEqual(other: Point) {
    return this.compareTo(other) <= 0;
  }
  isAfter(other: Point) {
    return this.compareTo(other) > 0;
  }
  isAfterOrEqual(other: Point) {
    return this.compareTo(other) >= 0;
  }
  translate(
    line: number | { lineDelta?: number; characterDelta?: number } = 0,
    character = 0,
  ): Position {
    if (typeof line === 'object') ({ lineDelta: line = 0, characterDelta: character = 0 } = line);
    return new Position(this.line + line, this.character + character);
  }
  with(line: number | Partial<Point> = this.line, character = this.character): Position {
    if (typeof line === 'object') ({ line = this.line, character = this.character } = line);
    return new Position(line, character);
  }
}

type Coordinates = [Point, Point] | [number, number, number, number];
function positions(args: Coordinates): [Position, Position] {
  if (args.length === 4) return [new Position(args[0], args[1]), new Position(args[2], args[3])];
  const point = (p: Point) => (p instanceof Position ? p : new Position(p.line, p.character));
  return [point(args[0]), point(args[1])];
}

export class Range {
  readonly start: Position;
  readonly end: Position;
  constructor(...args: Coordinates) {
    const [start, end] = positions(args);
    const ordered = start.isBefore(end);
    this.start = ordered ? start : end;
    this.end = ordered ? end : start;
  }
  get isEmpty() {
    return this.start.isEqual(this.end);
  }
  get isSingleLine() {
    return this.start.line === this.end.line;
  }
  isEqual(other: Range) {
    return this.start.isEqual(other.start) && this.end.isEqual(other.end);
  }
  intersection(other: Range): Range | undefined {
    const start = this.start.isAfter(other.start) ? this.start : other.start;
    const end = this.end.isBefore(other.end) ? this.end : other.end;
    return start.isAfter(end) ? undefined : new Range(start, end);
  }
  union(other: Range): Range {
    return new Range(
      this.start.isBefore(other.start) ? this.start : other.start,
      this.end.isAfter(other.end) ? this.end : other.end,
    );
  }
  with(start?: Position | { start?: Position; end?: Position }, end?: Position): Range {
    if (start && 'line' in start) return new Range(start, end ?? this.end);
    return new Range(start?.start ?? this.start, start?.end ?? end ?? this.end);
  }
  contains(value: Point | Range): boolean {
    return value instanceof Range
      ? this.contains(value.start) && this.contains(value.end)
      : this.start.isBeforeOrEqual(value) && this.end.isAfterOrEqual(value);
  }
}

export class Selection extends Range {
  readonly anchor: Position;
  readonly active: Position;
  constructor(...args: Coordinates) {
    const [anchor, active] = positions(args);
    super(anchor, active);
    this.anchor = anchor;
    this.active = active;
  }
  get isReversed() {
    return this.active.isBefore(this.anchor);
  }
}
