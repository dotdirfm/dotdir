import type * as vscode from "vscode";
import { commandLog, Disposable, EventEmitter, runOwned } from "./events";
import { api, Range, Uri } from "./vscode_host";
import { documentScore } from "./provider_commands";
import { CancellationTokenSource } from "./vscode_prompts";

class EvaluatableExpression {
  readonly range: vscode.Range;
  readonly expression?: string;
  constructor(range: vscode.Range, expression?: string) {
    this.range = range;
    this.expression = expression;
  }
}
class InlineValueEvaluatableExpression extends EvaluatableExpression {}
class InlineValueText {
  readonly range: vscode.Range;
  readonly text: string;
  constructor(range: vscode.Range, text: string) {
    this.range = range;
    this.text = text;
  }
}
class InlineValueVariableLookup {
  readonly range: vscode.Range;
  readonly variableName?: string;
  readonly caseSensitiveLookup: boolean;
  constructor(range: vscode.Range, variableName?: string, caseSensitiveLookup = false) {
    this.range = range;
    this.variableName = variableName;
    this.caseSensitiveLookup = caseSensitiveLookup;
  }
}
export const valueApi = {
  EvaluatableExpression,
  InlineValueEvaluatableExpression,
  InlineValueText,
  InlineValueVariableLookup,
};
type Entry<T> = { owner?: string; selector: vscode.DocumentSelector; provider: T };
const inline = new Set<Entry<vscode.InlineValuesProvider>>(),
  expressions = new Set<Entry<vscode.EvaluatableExpressionProvider>>();
export const valuesChanged = new EventEmitter<void>();
function add<T>(
  set: Set<Entry<T>>,
  selector: vscode.DocumentSelector,
  provider: T,
  change?: vscode.Event<void>,
) {
  const entry = { owner: commandLog.getStore(), selector, provider };
  set.add(entry);
  const sub = change?.(() => valuesChanged.fire());
  valuesChanged.fire();
  return new Disposable(() => {
    sub?.dispose();
    if (set.delete(entry)) valuesChanged.fire();
  });
}
export const valueProviders = {
  registerInlineValuesProvider: (s: vscode.DocumentSelector, p: vscode.InlineValuesProvider) =>
    add(inline, s, p, p.onDidChangeInlineValues),
  registerEvaluatableExpressionProvider: (
    s: vscode.DocumentSelector,
    p: vscode.EvaluatableExpressionProvider,
  ) => add(expressions, s, p),
};
type Label = { source: string; text: string; line: number };
export type Frame = {
  name: string;
  id: number;
  path?: string;
  line?: number;
  column?: number;
  variables?: string[];
  values?: Label[];
};
type Request = (command: string, args: unknown) => Promise<Record<string, unknown>>;
async function variables(frameId: number, request: Request, token: vscode.CancellationToken) {
  const { scopes } = await request("scopes", { frameId });
  const result = new Map<string, string>();
  if (Array.isArray(scopes))
    for (const scope of scopes.slice(0, 4)) {
      if (token.isCancellationRequested) break;
      if (!scope?.variablesReference || scope.expensive) continue;
      const res = await request("variables", {
        variablesReference: scope.variablesReference,
        count: 100,
      });
      if (Array.isArray(res.variables))
        for (const v of res.variables.slice(0, 100)) {
          if (typeof v?.name === "string" && typeof v.value === "string" && !result.has(v.name))
            result.set(v.name, v.value);
        }
    }
  return result;
}

export class FrameValues {
  private source?: CancellationTokenSource;
  cancel() {
    this.source?.cancel();
    this.source?.dispose();
    this.source = undefined;
  }
  async load(frame: Frame, request: Request, hover: boolean): Promise<Label[] | undefined> {
    this.cancel();
    this.source = new CancellationTokenSource();
    const token = this.source.token;
    const locals = await variables(frame.id, request, token).catch(() => new Map<string, string>());
    if (token.isCancellationRequested) return;
    frame.variables = Array.from(locals, ([name, value]) =>
      Array.from(`${name} = ${value}`.replace(/[\p{Cc}]/gu, " "))
        .slice(0, 240)
        .join(""),
    ).slice(0, 100);
    if (!frame.path || !frame.line || (!inline.size && !expressions.size)) return [];
    const doc = api.workspace.textDocuments.find(
      (d) => d.uri.toString() === Uri.file(frame.path!).toString(),
    );
    if (!doc || frame.line < 1 || frame.line > doc.lineCount) return [];
    const version = doc.version;
    const row = frame.line - 1;
    const stoppedLocation = new Range(
      row,
      Math.max(0, (frame.column ?? 1) - 1),
      row,
      doc.lineAt(row).text.length,
    );
    const view = new Range(Math.max(0, row - 100), 0, row, doc.lineAt(row).text.length);
    const labels: Label[] = [];
    const items: vscode.InlineValue[] = [];
    for (const entry of inline) {
      if (token.isCancellationRequested) return;
      if (!documentScore(entry.selector, doc)) continue;
      try {
        const values = await runOwned(entry.owner, () =>
          entry.provider.provideInlineValues(
            doc,
            view,
            { frameId: frame.id, stoppedLocation },
            token,
          ),
        );
        if (values) items.push(...values.slice(0, 32));
      } catch (e) {
        if (!token.isCancellationRequested) console.warn(e);
      }
    }
    if (hover)
      for (const entry of expressions) {
        if (token.isCancellationRequested) return;
        if (!documentScore(entry.selector, doc)) continue;
        try {
          const expression = await runOwned(entry.owner, () =>
            entry.provider.provideEvaluatableExpression(doc, stoppedLocation.start, token),
          );
          if (expression) {
            items.unshift(expression);
            break;
          }
        } catch (e) {
          if (!token.isCancellationRequested) console.warn(e);
        }
      }
    let vars: Promise<Map<string, string>> | undefined;
    const evaluated = new Map<string, string>();
    for (const item of items.slice(0, 32)) {
      if (token.isCancellationRequested || doc.version !== version) return;
      try {
        const line = item.range.end.line;
        if (line < view.start.line || line > view.end.line) continue;
        const source = doc.lineAt(line).text;
        if (source.length > 768) continue;
        let text: string;
        if ("text" in item) text = item.text;
        else if ("caseSensitiveLookup" in item) {
          const name = item.variableName ?? doc.getText(item.range);
          if (!vars) vars = Promise.resolve(locals);
          const map = await vars;
          const key = item.caseSensitiveLookup
            ? name
            : [...map.keys()].find((k) => k.toLowerCase() === name.toLowerCase());
          if (!key || !map.has(key)) continue;
          text = `${name} = ${map.get(key)}`;
        } else {
          const expression = item.expression ?? doc.getText(item.range);
          if (!hover || !expression || expression.length > 256) continue;
          if (!evaluated.has(expression)) {
            const { result } = await request("evaluate", {
              frameId: frame.id,
              expression,
              context: "hover",
            });
            if (typeof result !== "string") continue;
            evaluated.set(expression, result);
          }
          text = `${expression} = ${evaluated.get(expression)}`;
        }
        text = text.replace(/\p{Cc}/gu, " ").slice(0, 240);
        if (text && !labels.some((l) => l.line === line + 1 && l.text === text))
          labels.push({ source, line: line + 1, text });
      } catch (e) {
        if (!token.isCancellationRequested) console.warn(e);
      }
    }
    if (!token.isCancellationRequested && !doc.isClosed && doc.version === version) return labels;
  }
}
