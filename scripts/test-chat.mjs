import {readFileSync} from 'node:fs';
import assert from 'node:assert/strict';
import {test} from 'node:test';
const read=name=>readFileSync(new URL('../extensions/embedded/vscode-adapter/'+name+'.mjs',import.meta.url),'utf8');
const section=(name,a,b)=>read(name).split(a)[1].split(b)[0];
test('Stream, follow up, cancel and isolate conversations',async()=>{
  const panels=[];
  function createWebviewPanel(){
    const panel={webview:{postMessage:s=>panel.state=structuredClone(s),onDidReceiveMessage:f=>panel.send=f},
      onDidDispose:f=>panel.dispose=f};
    panels.push(panel);return panel;
  }
  const host=Function('createWebviewPanel',[
    'class Disposable'+section('vscode_fs','class Disposable','class FileSystemError'),
    'class CancellationTokenSource'+section('vscode_prompts','class CancellationTokenSource','function transmitQuickInput'),
    'class MarkdownString{constructor(value){this.value=value}}',
    'const api={workspace:{isTrusted:true},CancellationError:class extends Error{}},providerTypes={},commandLog={getStore:()=>"fixture",run:(_,f)=>f()},remoteCommands=[];',
    read('models'),read('chat'),'return {createParticipant,openConversation}'
  ].join('\n'))(createWebviewPanel);
  const p=host.createParticipant('echo',async(req,ctx,out,token)=>{
    out.progress('waiting');out.markdown(String(ctx.history.length));
    if(req.prompt==='wait')await new Promise(resolve=>token.onCancellationRequested(resolve));
    out.markdown(' done');out.reference({toString:()=>'example.txt'});
    return {metadata:{ok:true}};
  });
  p.followupProvider={provideFollowups:r=>r.metadata.ok?[{prompt:'again'}]:[]};
  host.openConversation('echo');host.openConversation('echo');
  const [a,b]=panels;
  await a.send({ask:'first'});assert.equal(a.state.rows[1].text,'0 done');
  assert.equal(a.state.rows[1].actions[0].label,'example.txt');
  await a.send({action:1});assert.equal(a.state.rows[3].text,'2 done');
  const pending=b.send({ask:'wait'});
  await new Promise(resolve=>setTimeout(resolve,80));
  assert.equal(b.state.rows[1].text,'0');assert.equal(b.state.status,'waiting');
  await b.send({stop:true});await pending;assert.equal(b.state.status,'Cancelled');
  p.dispose();
});
