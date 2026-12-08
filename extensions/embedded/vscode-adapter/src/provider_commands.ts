import type * as vscode from 'vscode';
import { pathMatches } from './vscode_fs.js';
import { Uri, api, commandPosition, languageSession } from './vscode_host.js';
import { CancellationTokenSource } from './vscode_prompts.js';
import { documentMatches, providerKinds, isCommand } from './vscode_language.js';
function documentScore(
  selector: vscode.DocumentSelector | undefined,
  document: vscode.TextDocument,
): number {
  if (selector && typeof selector !== 'string' && 'reduce' in selector)
    return selector.reduce((best, item) => Math.max(best, documentScore(item, document)), 0);
  if (typeof selector === 'string')
    return selector === document.languageId ? 10 : selector === '*' ? 5 : 0;
  if (!selector) return 0;
  let score = 0;
  for (const [filter, actual] of [
    [selector.language, document.languageId],
    [selector.scheme, document.uri.scheme],
  ]) {
    if (!filter) continue;
    if (filter !== '*' && filter !== actual) return 0;
    score = Math.max(score, filter === '*' ? 5 : 10);
  }
  if (selector.pattern) return pathMatches(selector.pattern, document.uri.fsPath) ? 10 : 0;
  return score;
}

const providerCommands = Object.fromEntries(
  [
    ['Hover', 'hover'],
    ['Definition', 'definition'],
    ['Reference', 'references'],
    ['CompletionItem', 'completions'],
    ['CodeAction', 'codeActions'],
    ['InlayHint', 'inlayHints'],
    ['SignatureHelp', 'signatureHelp'],
    ['DocumentSymbol', 'symbols'],
    ['WorkspaceSymbol', 'workspaceSymbols'],
    ['Implementation', 'implementation'],
    ['Declaration', 'declaration'],
    ['TypeDefinition', 'typeDefinition'],
    ['FormatDocument', 'format'],
    ['FormatRange', 'formatRange'],
  ].map(([name, method]) => [`vscode.execute${name}Provider`, method]),
);

function emptyProviderResult(id: string) {
  if (providerCommands[id] === 'completions') return new api.CompletionList();
  if (providerCommands[id] === 'signatureHelp') return undefined;
  return [];
}

function formatting(value: unknown): vscode.FormattingOptions {
  if (
    !value ||
    typeof value !== 'object' ||
    !('tabSize' in value) ||
    typeof value.tabSize !== 'number' ||
    !('insertSpaces' in value) ||
    typeof value.insertSpaces !== 'boolean'
  )
    throw TypeError('Expected formatting options');
  return { ...value, tabSize: value.tabSize, insertSpaces: value.insertSpaces };
}
async function runProviderCommand(id: string, args: unknown[]) {
  const [uri, argument, option, count] = args;
  const resolveCount = typeof count === 'number' ? count : 0;
  const session = languageSession!;
  const method = providerCommands[id];
  if (
    method !== 'workspaceSymbols' &&
    (!(uri instanceof Uri) || !session.documents.has(uri.toString()))
  )
    return emptyProviderResult(id);
  const cancellation = new CancellationTokenSource();
  const token = cancellation.token;
  try {
    if (method === 'workspaceSymbols' || method === 'symbols') {
      const groups = await session.symbols(
        uri instanceof Uri ? uri : undefined,
        typeof uri === 'string' ? uri : '',
        token,
      );
      return groups.flatMap((group) => group.symbols);
    }
    if (!(uri instanceof Uri)) return emptyProviderResult(id);
    const document = session.documents.get(uri.toString());
    if (!document) return emptyProviderResult(id);
    if (method === 'format')
      return await session.formatDocument(uri, undefined, formatting(argument), token);
    if (method === 'inlayHints' || method === 'formatRange' || method === 'codeActions') {
      if (
        !argument ||
        typeof argument !== 'object' ||
        !('start' in argument) ||
        !('end' in argument)
      )
        throw TypeError('Expected a range');
      const position =
        argument instanceof api.Range
          ? argument
          : new api.Range(commandPosition(argument.start), commandPosition(argument.end));
      if (method === 'inlayHints') return await session.inlayHints(uri, position, token);
      if (method === 'formatRange')
        return await session.formatDocument(uri, position, formatting(option), token);
      const only =
        typeof option === 'string'
          ? new api.CodeActionKind(option)
          : option instanceof api.CodeActionKind
            ? option
            : undefined;
      const entries = await session.collectCodeActions(document, position, token, only);
      return await Promise.all(
        entries.map(async ({ action, provider }, index) =>
          index < resolveCount && provider.resolveCodeAction && !isCommand(action)
            ? ((await provider.resolveCodeAction(action, token)) ?? action)
            : action,
        ),
      );
    }
    const position = commandPosition(argument);
    const triggerCharacter = typeof option === 'string' ? option : undefined;
    if (method === 'signatureHelp')
      return await session.signatureHelp(uri, position, token, {
        triggerKind: triggerCharacter ? 2 : 1,
        triggerCharacter,
        isRetrigger: false,
        activeSignatureHelp: undefined,
      });
    if (method === 'implementation' || method === 'declaration' || method === 'typeDefinition')
      return await session.navigationTargets(`textDocument/${method}`, uri, position, token);
    const [kind, provide] =
      method === 'references'
        ? ['Reference', 'provideReferences']
        : providerKinds.get(`textDocument/${method === 'completions' ? 'completion' : method}`)!;
    const results = [];
    let incomplete = false;
    for (const entry of session.providers.get(kind) ?? []) {
      if (!documentMatches(entry.selector, document)) continue;
      const p = entry.provider;
      if (method === 'completions') {
        const batch = await p[provide](document, position, token, {
          triggerKind: option ? 1 : 0,
          triggerCharacter,
        });
        incomplete ||= !!batch?.isIncomplete;
        for (const item of batch?.items ?? batch ?? []) {
          results.push(
            results.length < resolveCount && p.resolveCompletionItem
              ? ((await p.resolveCompletionItem(item, token)) ?? item)
              : item,
          );
        }
      } else {
        const result =
          method === 'references'
            ? await p[provide](document, position, { includeDeclaration: true }, token)
            : await p[provide](document, position, token);
        if (result) results.push(...(Array.isArray(result) ? result : [result]));
      }
    }
    return method === 'completions' ? new api.CompletionList(results, incomplete) : results;
  } finally {
    cancellation.dispose();
  }
}

export { documentScore, emptyProviderResult, providerCommands, runProviderCommand };
