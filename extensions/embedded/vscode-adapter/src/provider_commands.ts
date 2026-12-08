import type * as vscode from 'vscode';
import { pathMatches } from './vscode_fs.js';
import { Uri, api, languageSession } from './vscode_host.js';
import { CancellationTokenSource } from './vscode_prompts.js';
import { documentMatches, providerKinds } from './vscode_language.js';
function documentScore(selector: any, document: vscode.TextDocument) {
  if (Array.isArray(selector))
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
  ].map(([name, method]) => ['vscode.execute' + name + 'Provider', method]),
);

function emptyProviderResult(id: string) {
  if (providerCommands[id] === 'completions') return new api.CompletionList();
  if (providerCommands[id] === 'signatureHelp') return undefined;
  return [];
}

async function runProviderCommand(id: string, args: any[]) {
  const [uri, position, option, resolveCount] = args;
  const session = languageSession!;
  const method = providerCommands[id];
  const document = uri instanceof Uri && session.documents.get(uri.toString());
  if (!document && method !== 'workspaceSymbols') return emptyProviderResult(id);
  const cancellation = new CancellationTokenSource();
  const token = cancellation.token;
  try {
    if (method === 'symbols' || method === 'workspaceSymbols') {
      const groups = await session.symbols(
        document ? uri : undefined,
        document ? undefined : uri,
        token,
      );
      return groups.flatMap((group) => group.symbols);
    }
    if (method === 'inlayHints') return await session.inlayHints(uri, position, token);
    if (method === 'signatureHelp')
      return await session.signatureHelp(uri, position, token, {
        triggerKind: option ? 2 : 1,
        triggerCharacter: option,
        isRetrigger: false,
      });
    if (method === 'format' || method === 'formatRange')
      return await session.formatDocument(
        uri,
        method === 'formatRange' ? position : undefined,
        method === 'formatRange' ? option : position,
        token,
      );
    if (method === 'implementation' || method === 'declaration' || method === 'typeDefinition')
      return await session.navigationTargets('textDocument/' + method, uri, position, token);
    if (method === 'codeActions') {
      const only = typeof option === 'string' ? new api.CodeActionKind(option) : option;
      const entries = await session.collectCodeActions(document, position, token, only);
      return await Promise.all(
        entries.map(async ({ action, provider }: { action: any; provider: any }, index: number) =>
          index < resolveCount && provider.resolveCodeAction && typeof action.command !== 'string'
            ? ((await provider.resolveCodeAction(action, token)) ?? action)
            : action,
        ),
      );
    }
    const [kind, provide] =
      method === 'references'
        ? ['Reference', 'provideReferences']
        : providerKinds.get('textDocument/' + (method === 'completions' ? 'completion' : method))!;
    const results = [];
    let incomplete = false;
    for (const entry of session.providers.get(kind) ?? []) {
      if (!documentMatches(entry.selector, document)) continue;
      const p = entry.provider;
      if (method === 'completions') {
        const batch = await p[provide](document, position, token, {
          triggerKind: option ? 1 : 0,
          triggerCharacter: option,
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
