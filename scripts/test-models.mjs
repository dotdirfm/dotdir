import {readFileSync} from 'node:fs';
import assert from 'node:assert/strict';
import {test} from 'node:test';
const read=name=>readFileSync(new URL('../crates/dotdir/src/'+name+'.mjs',import.meta.url),'utf8');
function section(name,a,b){
  const src=read(name),i=src.indexOf(a),j=src.indexOf(b,i);
  assert(i>=0&&j>i);return src.slice(i,j);
}
const commands=new Map();
function host(){
  const api={workspace:{isTrusted:true},window:{},CancellationError:class extends Error{},commands:{
    registerCommand(id,fn){commands.set(id,async args=>api.pack(await fn(...api.unpack(args))));return {dispose:()=>commands.delete(id)}}
  }};
  return Function('api','commands',[
    section('vscode_fs','class Disposable','class FileSystemError'),
    section('vscode_prompts','class CancellationTokenSource','function transmitQuickInput'),
    'class Uri{} class Position{} class Range{} class Selection{} class WorkspaceEdit{} class TextEdit{}',
    'const providerTypes={},remoteCommands={ [Symbol.iterator]:()=>commands.keys() };',
    section('extension_commands','function pack(','function windowRequest('),
    read('models'),
    `async function routeCommand(id,args){
      const copy=value=>JSON.parse(JSON.stringify(value));
      return unpack(copy(await commands.get(id)(copy(pack(args)))));
    }
    Object.assign(api,{pack,unpack});return {...providerTypes,api,lm:languageModels,CancellationTokenSource,EventEmitter};`
  ].join('\n'))(api,commands);
}
test('Model selection, events, typed command transport and cancellation',async()=>{
  const a=host(),b=host(),changed=new a.EventEmitter();
  let events=0,cancelled=false;
  a.lm.onDidChangeChatModels(()=>events++);
  const registration=a.lm.registerLanguageModelChatProvider('fixture',{
    onDidChangeLanguageModelChatInformation:changed.event,
    provideLanguageModelChatInformation:()=>[{id:'local',family:'test',version:'1',name:'Local',maxInputTokens:99}],
    provideTokenCount:(_,text)=>text.length,
    async provideLanguageModelChatResponse(_,messages,options,progress,token){
      progress.report(new a.LanguageModelTextPart('hello'));
      progress.report(messages[0].content[0]);
      if(options.modelOptions?.wait)await new Promise(resolve=>token.onCancellationRequested(()=>{cancelled=true;resolve()}));
    }
  });
  changed.fire();
  assert.deepEqual(await a.lm.selectChatModels({family:'absent'}),[]);
  const [model]=await b.lm.selectChatModels({vendor:'fixture'});
  assert.equal(await model.countTokens('abc'),3);
  const parts=[b.LanguageModelDataPart.json({key:1}),b.LanguageModelDataPart.image(Uint8Array.of(0,255),'image/png')];
  const message=b.LanguageModelChatMessage.User([new b.LanguageModelToolResultPart('id',parts)]);
  const response=await model.sendRequest([message]);
  assert.deepEqual(await Array.fromAsync(response.text),['hello']);
  const [,result]=await Array.fromAsync(response.stream);
  assert(result instanceof b.LanguageModelToolResultPart);
  assert.deepEqual(result.content,parts);
  const c=new b.CancellationTokenSource();
  const pending=await model.sendRequest([message],{modelOptions:{wait:true}},c.token);
  assert.equal((await pending.text.next()).value,'hello');
  c.cancel();await assert.rejects(pending.text.next(),b.api.CancellationError);assert(cancelled);
  registration.dispose();assert.equal(events,3);assert.equal(commands.size,0);
  assert.deepEqual(await a.lm.selectChatModels(),[]);
});
