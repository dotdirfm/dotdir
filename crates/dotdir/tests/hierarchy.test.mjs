import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
const source = readFileSync(new URL('../../../extensions/embedded/vscode-adapter/hierarchy.mjs',import.meta.url),'utf8');
const [browse,Item] = Function('documentMatches',source+';return [browseHierarchy,HierarchyItem]')(()=>true);
const item = name => new Item(1,name,'',{fsPath:name},{},{start:{line:3}});
test('multiple type roots preserve provider identity across levels',async()=>{
  const [a,b,c,d]=['a','b','c','d'].map(item);
  const children=new Map([[b,[c]],[c,[d]],[d,[]]]);
  const provider={prepareTypeHierarchy:()=>[a,b],provideTypeHierarchySubtypes:node=>children.get(node)};
  const session={providers:new Map([['TypeHierarchy',new Set([{provider}])]]),goToLocations:(_,__,locations)=>locations};
  const choices=['b','c','Back','c','d','Open d'];
  const result=await browse(session,'subtypes',{},null,{},rows=>{const label=choices.shift();return rows.find(r=>r.label===label)});
  assert.deepEqual(result,[{uri:d.uri,range:d.selectionRange}]);
});
test('incoming call site belongs to caller, dismissal cancels navigation',async()=>{
  const caller=item('caller'), range={start:{line:9}};
  const provider={prepareCallHierarchy:()=>item('root'),provideCallHierarchyIncomingCalls:()=>[{from:caller,fromRanges:[range]}]};
  const session={providers:new Map([['CallHierarchy',new Set([{provider}])]]),goToLocations:(_,__,locations)=>locations};
  assert.equal(await browse(session,'incoming-calls',{},null,{},()=>undefined),undefined);
  const choices=['caller','Open call at line 10'];
  const result=await browse(session,'incoming-calls',{},null,{},rows=>{const label=choices.shift();return rows.find(r=>r.label===label)});
  assert.deepEqual(result,[{uri:caller.uri,range}]);
});
