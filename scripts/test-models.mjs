import {readFileSync} from 'node:fs';
import assert from 'node:assert/strict';
import {test} from 'node:test';
const read=name=>readFileSync(new URL('../extensions/embedded/vscode-adapter/'+name+'.mjs',import.meta.url),'utf8');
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
    'const extensions=new Map(),commandLog={getStore:()=>"fixture",run:(_,fn)=>fn()};',
    read('models'),
    `async function routeCommand(id,args){
      const copy=value=>JSON.parse(JSON.stringify(value));
      return unpack(copy(await commands.get(id)(copy(pack(args)))));
    }
    Object.assign(api,{pack,unpack});return {...providerTypes,inspectDefinitions,api,lm:languageModels,CancellationTokenSource,EventEmitter};`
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
test('Tool preparation, denial, typed results and cancellation on disposal',async()=>{
  const h=host();let calls=0,prepared=0;
  const d=h.lm.registerTool('demo',{
    prepareInvocation(){prepared++;return {confirmationMessages:{title:'Run?',message:'Test'}}},
    invoke({input}){calls++;return input.wait?new Promise(()=>{}):new h.LanguageModelToolResult([h.LanguageModelDataPart.json(input)])}
  });
  assert.equal(h.lm.tools[0].name,'demo');
  h.api.window.showWarningMessage=()=>undefined;
  await assert.rejects(h.lm.invokeTool('demo',{input:{}}));assert.equal(calls,0);assert.equal(prepared,1);
  h.api.window.showWarningMessage=()=> 'Allow';
  const result=await h.lm.invokeTool('demo',{input:{a:1}});
  assert.equal(result.content[0].mimeType,'application/json');
  const pending=h.lm.invokeTool('demo',{input:{wait:true}});
  await new Promise(resolve=>setImmediate(resolve));d.dispose();
  await assert.rejects(pending,h.api.CancellationError);assert.equal(h.lm.tools.length,0);
});
test('MCP refresh invalidates stale choices and restricted workspaces cannot resolve',async()=>{
  const h=host(),change=new h.EventEmitter();let calls=0;
  const d=h.lm.registerMcpServerDefinitionProvider('test',{
    onDidChangeMcpServerDefinitions:change.event,
    provideMcpServerDefinitions:()=>[new h.McpStdioServerDefinition('Example','never-run')],
    resolveMcpServerDefinition(server){calls++;return server}
  });
  h.api.window.showQuickPick=items=>items[0];
  h.api.window.showWarningMessage=()=>{change.fire();return 'Allow'};
  h.api.window.showInformationMessage=message=>message;
  await assert.rejects(h.inspectDefinitions(),/changed/);
  h.api.workspace.isTrusted=false;await assert.rejects(h.inspectDefinitions());assert.equal(calls,0);
  h.api.workspace.isTrusted=true;h.api.window.showWarningMessage=()=> 'Allow';
  assert.match(await h.inspectDefinitions(),/stdio/);assert.equal(calls,1);
  d.dispose();assert.match(await h.inspectDefinitions(),/No MCP/);
});
