import { showQuickPick } from './vscode_prompts.js';
import { documentMatches } from './vscode_language.mjs';
// Keep the original objects in this host. Language clients attach private
// protocol data to them that cannot survive a trip through JSON.
class HierarchyItem {
  constructor(kind, name, detail, uri, range, selectionRange) {
    Object.assign(this, {kind, name, detail, uri, range, selectionRange});
  }
}
const hierarchyDirections = {
  'incoming-calls': ['CallHierarchy','provideCallHierarchyIncomingCalls','from','Incoming calls'],
  'outgoing-calls': ['CallHierarchy','provideCallHierarchyOutgoingCalls','to','Outgoing calls'],
  'supertypes': ['TypeHierarchy','provideTypeHierarchySupertypes',null,'Supertypes'],
  'subtypes': ['TypeHierarchy','provideTypeHierarchySubtypes',null,'Subtypes']
};

async function browseHierarchy(session, direction, document, position, token, pick = showQuickPick) {
  const [kind,expand,edge,title] = hierarchyDirections[direction];
  const providers = session.providers.get(kind);
  const roots = [];
  for (const owner of providers ?? []) {
    if (!documentMatches(owner.selector, document)) continue;
    const result = await owner.provider['prepare'+kind](document, position, token);
    if (token.isCancellationRequested) return;
    for (const item of [result ?? []].flat()) roots.push({owner,item});
  }
  if (!roots.length) {
    session.commandRequest.result = {type:'status',message:'No hierarchy at the cursor.'};
    return;
  }
  const row = node => ({
    label: node.item.name, description: node.item.detail,
    detail: node.item.uri.fsPath + ':' + (node.item.selectionRange.start.line + 1), node
  });
  // A page starts with either a node to expand or the prepared root rows.
  /** @typedef {{owner:{provider:import('vscode').CallHierarchyProvider | import('vscode').TypeHierarchyProvider}, item:import('vscode').CallHierarchyItem | import('vscode').TypeHierarchyItem, sites?:import('vscode').Location[]}} NodeEntry */
  /** @typedef {{label:string,description?:string,detail?:string,location?:import('vscode').Location,node?:NodeEntry,back?:boolean}} Row */
  /** @type {{rows?:Row[], title?:string, node?:NodeEntry}[]} */
  const stack = [{rows: roots.map(row), title: 'Select a symbol'}];
  if (roots.length === 1) stack.push({node:roots[0]});
  try {
    while (!token.isCancellationRequested) {
      const page = stack.at(-1);
      if (!page.rows) {
        const {owner,item} = page.node;
        if (!providers.has(owner)) return;
        const children = await owner.provider[expand](item,token) ?? [];
        if (token.isCancellationRequested || !providers.has(owner)) return;
        page.title = title + ' · ' + item.name + ' (' + children.length + ')';
        page.rows = [{label:'Open ' + item.name,location:{uri:item.uri,range:item.selectionRange}}];
        for (const location of page.node.sites ?? []) {
          page.rows.push({label:'Open call at line ' + (location.range.start.line+1),detail:location.uri.fsPath,location});
        }
        for (const child of children) {
          const target = edge ? child[edge] : child;
          const sites = (child.fromRanges ?? []).map(range => ({uri:edge==='from'?target.uri:item.uri,range}));
          page.rows.push(row({owner,item:target,sites}));
        }
        if (stack.length>2 || roots.length>1) page.rows.push({label:'Back',back:true});
      }
      const choice = await pick(page.rows,{title:page.title,matchOnDescription:true,matchOnDetail:true},token);
      if (!choice || token.isCancellationRequested) return;
      if (choice.back) stack.pop();
      else if (choice.location) return session.goToLocations(null,null,[choice.location],'goto');
      else stack.push({node:choice.node});
    }
  } finally { stack.length = 0; }
}

export { HierarchyItem, browseHierarchy, hierarchyDirections };
