const assert = require('node:assert/strict');
const v = require('vscode');

exports.activate = async context => {
  const input = await v.window.showInputBox({title:'Validate', value:'bad', password:true,
    valueSelection:[0,2], validateInput: async value => {
      if (value === 'bad') return 'Try again';
      if (value === 'slow') await new Promise(resolve=>setTimeout(resolve,50));
      return value === 'ok' ? {message:'Allowed', severity:v.InputBoxValidationSeverity.Warning} : 'Stale error';
    }});
  assert.equal(input, 'ok');

  context.subscriptions.push(v.commands.registerCommand('fixture.messages', async()=>{
    const second = {label:'same', id:2};
    const first = {label:'same', id:1, picked:true};
    let active;
    const chosen = await v.window.showQuickPick(Promise.resolve([first,second]), {
      title:'Choose many', canPickMany:true, onDidSelectItem:item=>{active=item;}
    });
    assert.equal(active,second);
    assert.deepEqual(chosen,[first,second]);
    assert.equal(chosen[1],second);
    assert.equal(await v.window.showQuickPick(['alpha','beta'],{title:'String'}),'beta');

    const source = new v.CancellationTokenSource();
    const pending = v.window.showQuickPick(new Promise(()=>{}),{title:'Cancel token'},source.token);
    source.cancel();
    assert.equal(await pending,undefined);
    assert.equal(await v.window.showInputBox({},source.token),undefined);
    source.dispose();

    const previous=v.window.createInputBox();
    previous.title='Previous'; previous.show();
    let hidden=0;
    previous.onDidHide(()=>hidden++);
    const picker=v.window.createQuickPick();
    picker.title='Dynamic'; picker.step=2; picker.totalSteps=3;
    const button = {iconPath:new v.ThemeIcon('gear'),tooltip:'Configure'};
    const target = {label:'Result',buttons:[button]};
    picker.buttons=[v.QuickInputButtons.Back];
    picker.onDidChangeValue(value=>{if (value==='find') picker.items=[target];});
    const events=[];
    picker.onDidTriggerItemButton(e=>{assert.equal(e.item,target);assert.equal(e.button,button);events.push('item');});
    picker.onDidTriggerButton(b=>{assert.equal(b,v.QuickInputButtons.Back);events.push('back');});
    picker.onDidChangeSelection(items=>{assert.equal(items[0],target);events.push('selected');});
    picker.onDidAccept(()=>{events.push('accept');picker.hide();});
    const closed = new Promise(resolve=>picker.onDidHide(resolve));
    picker.show();
    await closed;
    assert.deepEqual(events,['item','back','selected','accept']);
    assert.equal(hidden,1);
    picker.dispose();previous.dispose();

    const box=v.window.createInputBox();
    box.title='Reusable';box.onDidAccept(()=>box.hide());
    for(let i=0;i<2;i++){
      const end=new Promise(resolve=>{const listener=box.onDidHide(()=>{listener.dispose();resolve();});});
      box.show();await end;
    }
    box.dispose();
    assert.equal(await v.window.showInputBox({title:'Dismiss'}),undefined);
  }));
};
