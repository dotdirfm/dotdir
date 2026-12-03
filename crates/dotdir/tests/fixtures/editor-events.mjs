const check = (await import('node:assert/strict')).default;
const w = api.window;
const counts = {};
const subscriptions = ['Selection','VisibleRanges','ViewColumn'].map(name =>
  w['onDidChangeTextEditor'+name](({textEditor}) => {
    check(w.visibleTextEditors.includes(textEditor));
    counts[name] = (counts[name] ?? 0)+1;
  }));
const closed = [];
w.tabGroups.onDidChangeTabs(e => closed.push(...e.closed));
const point = character => ({line:0,character});
function item(id) {
  const uri = 'file:///test'+id+'.ts';
  const selection = {anchor:point(0),active:point(2)};
  return {id,active:true,label:'test'+id,uri,selections:[selection],ranges:[{start:point(0),end:point(3)}],
    snapshot:{uri,fileName:'test'+id,version:1,revision:'1',text:'😀x',...selection}};
}
const a=item(1), b=item(2);
const show=(active,...panes)=>receiveWindow({kind:'editors',active,panes});
show(0,[a],[b]);
const editor=w.activeTextEditor;
check.equal(editor.selection.active.character,2);
check.equal(w.visibleTextEditors.length,2);
check(w.tabGroups.activeTabGroup.activeTab.input instanceof api.TabInputText);
delete a.snapshot;
delete b.snapshot;
a.selections=[{anchor:point(3),active:point(2)}];
a.ranges=[{start:point(2),end:point(3)}];
show(1,[a],[b]);
check.equal(w.activeTextEditor.viewColumn,2);
check.equal(editor.selection.anchor.character,3);
show(1,[a],[b]);
show(1,[],[a]);
check.equal(w.activeTextEditor,editor);
check.equal(editor.viewColumn,2);
check.deepEqual(counts,{Selection:3,VisibleRanges:3,ViewColumn:1});
check.equal(closed[0].label,b.label);
subscriptions.forEach(s=>s.dispose());
a.selections=[{anchor:point(0),active:point(0)}];
show(1,[],[a]);
check.equal(counts.Selection,3);
show(0,[],[]);
check.equal(w.activeTextEditor,undefined);
check.equal(w.visibleTextEditors.length,0);
