import type * as vscode from 'vscode';
import { showQuickPick } from './vscode_prompts.js';
import { documentMatches } from './vscode_language.js';
// Keep the original objects in this host. Language clients attach private
// protocol data to them that cannot survive a trip through JSON.
class HierarchyItem {
  declare kind: vscode.SymbolKind;
  declare name: string;
  declare detail: string;
  declare uri: vscode.Uri;
  declare range: vscode.Range;
  declare selectionRange: vscode.Range;

  constructor(
    kind: vscode.SymbolKind,
    name: string,
    detail: string,
    uri: vscode.Uri,
    range: vscode.Range,
    selectionRange: vscode.Range,
  ) {
    Object.assign(this, { kind, name, detail, uri, range, selectionRange });
  }
}
const hierarchyDirections = {
  'incoming-calls': ['CallHierarchy', 'Incoming calls'],
  'outgoing-calls': ['CallHierarchy', 'Outgoing calls'],
  supertypes: ['TypeHierarchy', 'Supertypes'],
  subtypes: ['TypeHierarchy', 'Subtypes'],
} as const;
type Owner = {
  selector?: vscode.DocumentSelector;
  provider: vscode.CallHierarchyProvider | vscode.TypeHierarchyProvider;
};
type NodeEntry = {
  owner: Owner;
  item: vscode.CallHierarchyItem | vscode.TypeHierarchyItem;
  sites?: vscode.Location[];
};
type Session = {
  providers: ReadonlyMap<string, ReadonlySet<Owner>>;
  commandRequest: { result?: unknown };
  goToLocations(uri: null, position: null, locations: vscode.Location[], mode: 'goto'): unknown;
};
async function expandNode(
  { owner, item }: NodeEntry,
  direction: keyof typeof hierarchyDirections,
  token: vscode.CancellationToken,
): Promise<NodeEntry[]> {
  const p = owner.provider;
  if (hierarchyDirections[direction][0] === 'CallHierarchy') {
    if (!('prepareCallHierarchy' in p)) return [];
    if (direction === 'incoming-calls')
      return ((await p.provideCallHierarchyIncomingCalls(item, token)) ?? []).map(
        ({ from, fromRanges }) => ({
          owner,
          item: from,
          sites: (fromRanges ?? []).map((range) => ({ uri: from.uri, range })),
        }),
      );
    if (direction === 'outgoing-calls')
      return ((await p.provideCallHierarchyOutgoingCalls(item, token)) ?? []).map(
        ({ to, fromRanges }) => ({
          owner,
          item: to,
          sites: (fromRanges ?? []).map((range) => ({ uri: item.uri, range })),
        }),
      );
    return [];
  }
  if (!('prepareTypeHierarchy' in p)) return [];
  const children =
    direction === 'supertypes'
      ? await p.provideTypeHierarchySupertypes(item, token)
      : await p.provideTypeHierarchySubtypes(item, token);
  return (children ?? []).map((item) => ({ owner, item }));
}
async function browseHierarchy(
  session: Session,
  direction: keyof typeof hierarchyDirections,
  document: vscode.TextDocument,
  position: vscode.Position,
  token: vscode.CancellationToken,
  pick = showQuickPick,
) {
  const [kind, title] = hierarchyDirections[direction];
  const providers = session.providers.get(kind);
  const roots: NodeEntry[] = [];
  for (const owner of providers ?? []) {
    if (!documentMatches(owner.selector, document)) continue;
    const provider = owner.provider;
    let result;
    if (kind === 'CallHierarchy' && 'prepareCallHierarchy' in provider)
      result = await provider.prepareCallHierarchy(document, position, token);
    else if (kind === 'TypeHierarchy' && 'prepareTypeHierarchy' in provider)
      result = await provider.prepareTypeHierarchy(document, position, token);
    else continue;
    if (token.isCancellationRequested) return;
    for (const item of [result ?? []].flat()) roots.push({ owner, item });
  }
  if (!roots.length) {
    session.commandRequest.result = { type: 'status', message: 'No hierarchy at the cursor.' };
    return;
  }
  const row = (node: NodeEntry) => ({
    label: node.item.name,
    description: node.item.detail,
    detail: `${node.item.uri.fsPath}:${node.item.selectionRange.start.line + 1}`,
    node,
  });
  // A page starts with either a node to expand or the prepared root rows.
  type Row = {
    label: string;
    description?: string;
    detail?: string;
    location?: import('vscode').Location;
    node?: NodeEntry;
    back?: boolean;
  };
  const stack: { rows?: Row[]; title?: string; node?: NodeEntry }[] = [
    { rows: roots.map(row), title: 'Select a symbol' },
  ];
  if (roots.length === 1) stack.push({ node: roots[0] });
  try {
    while (!token.isCancellationRequested) {
      const page = stack.at(-1)!;
      if (!page.rows) {
        const { owner, item } = page.node!;
        if (!providers?.has(owner)) return;
        const children = await expandNode(page.node!, direction, token);
        if (token.isCancellationRequested || !providers?.has(owner)) return;
        page.title = `${title} · ${item.name} (${children.length})`;
        page.rows = [
          { label: `Open ${item.name}`, location: { uri: item.uri, range: item.selectionRange } },
        ];
        for (const location of page.node!.sites ?? []) {
          page.rows.push({
            label: `Open call at line ${location.range.start.line + 1}`,
            detail: location.uri.fsPath,
            location,
          });
        }
        page.rows.push(...children.map(row));
        if (stack.length > 2 || roots.length > 1) page.rows.push({ label: 'Back', back: true });
      }
      const choice = await pick(
        page.rows,
        { title: page.title, matchOnDescription: true, matchOnDetail: true },
        token,
      );
      if (!choice || token.isCancellationRequested) return;
      if (choice.back) stack.pop();
      else if (choice.location) return session.goToLocations(null, null, [choice.location], 'goto');
      else stack.push({ node: choice.node });
    }
  } finally {
    stack.length = 0;
  }
}

export { HierarchyItem, browseHierarchy, hierarchyDirections };
