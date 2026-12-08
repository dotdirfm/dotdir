import type * as vscode from 'vscode';
import { showQuickPick } from './vscode_prompts.js';
import { documentMatches } from './vscode_language.js';
// Keep the original objects in this host. Language clients attach private
// protocol data to them that cannot survive a trip through JSON.
class HierarchyItem {
  declare kind: any;
  declare name: string;
  declare detail: string;
  declare uri: vscode.Uri;
  declare range: vscode.Range;
  declare selectionRange: any;

  constructor(
    kind: any,
    name: string,
    detail: string,
    uri: vscode.Uri,
    range: vscode.Range,
    selectionRange: any,
  ) {
    Object.assign(this, { kind, name, detail, uri, range, selectionRange });
  }
}
const hierarchyDirections = {
  'incoming-calls': [
    'CallHierarchy',
    'provideCallHierarchyIncomingCalls',
    'from',
    'Incoming calls',
  ],
  'outgoing-calls': ['CallHierarchy', 'provideCallHierarchyOutgoingCalls', 'to', 'Outgoing calls'],
  supertypes: ['TypeHierarchy', 'provideTypeHierarchySupertypes', null, 'Supertypes'],
  subtypes: ['TypeHierarchy', 'provideTypeHierarchySubtypes', null, 'Subtypes'],
};

async function browseHierarchy(
  session: any,
  direction: keyof typeof hierarchyDirections,
  document: vscode.TextDocument,
  position: vscode.Position,
  token: vscode.CancellationToken,
  pick = showQuickPick,
) {
  const [kind, expand, edge, title] = hierarchyDirections[direction];
  const providers = session.providers.get(kind);
  const roots = [];
  for (const owner of providers ?? []) {
    if (!documentMatches(owner.selector, document)) continue;
    const result = await owner.provider['prepare' + kind](document, position, token);
    if (token.isCancellationRequested) return;
    for (const item of [result ?? []].flat()) roots.push({ owner, item });
  }
  if (!roots.length) {
    session.commandRequest.result = { type: 'status', message: 'No hierarchy at the cursor.' };
    return;
  }
  const row = (node: any) => ({
    label: node.item.name,
    description: node.item.detail,
    detail: node.item.uri.fsPath + ':' + (node.item.selectionRange.start.line + 1),
    node,
  });
  // A page starts with either a node to expand or the prepared root rows.
  type NodeEntry = {
    owner: {
      provider: import('vscode').CallHierarchyProvider | import('vscode').TypeHierarchyProvider;
    };
    item: import('vscode').CallHierarchyItem | import('vscode').TypeHierarchyItem;
    sites?: import('vscode').Location[];
  };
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
        if (!providers.has(owner)) return;
        const children =
          (await (
            owner.provider as unknown as Record<
              string,
              (item: NodeEntry['item'], token: vscode.CancellationToken) => Promise<any[]>
            >
          )[expand!](item, token)) ?? [];
        if (token.isCancellationRequested || !providers.has(owner)) return;
        page.title = title + ' · ' + item.name + ' (' + children.length + ')';
        page.rows = [
          { label: 'Open ' + item.name, location: { uri: item.uri, range: item.selectionRange } },
        ];
        for (const location of page.node!.sites ?? []) {
          page.rows.push({
            label: 'Open call at line ' + (location.range.start.line + 1),
            detail: location.uri.fsPath,
            location,
          });
        }
        for (const child of children) {
          const target = edge ? child[edge] : child;
          const sites = (child.fromRanges ?? []).map((range: vscode.Range) => ({
            uri: edge === 'from' ? target.uri : item.uri,
            range,
          }));
          page.rows.push(row({ owner, item: target, sites }));
        }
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
