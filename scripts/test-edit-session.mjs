// Run the same implementation embedded in both hosts without starting the desktop.
import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
import { AsyncLocalStorage } from 'node:async_hooks';
import { test } from 'node:test';
const read = name => readFileSync(new URL('../extensions/embedded/vscode-adapter/'+name+'.mjs', import.meta.url),'utf8');
const host=read('vscode_host');
const section=(src,start,end)=>{const i=src.indexOf(start),j=src.indexOf(end,i);assert(i>=0&&j>i);return src.slice(i,j)};
const folder={uri:{scheme:'file'}};
const api={CancellationError:class extends Error{},workspace:{getWorkspaceFolder:()=>folder,workspaceFolders:[folder]}};
const {registerIdentity,beforeIdentity,requestIdentity,CancellationTokenSource}=Function('api','commandLog',
 section(read('vscode_fs'),'class Disposable','class EventEmitter')+
 section(read('vscode_fs'),'class EventEmitter','class FileSystemError')+
 section(read('vscode_prompts'),'class CancellationTokenSource','function transmitQuickInput')+
 section(host,'// Providers and opaque','const inactiveEvent')+
 'return {registerIdentity,beforeIdentity,requestIdentity,CancellationTokenSource}')(api,new AsyncLocalStorage());
test('Absent, matching, partial and unrelated identities',async()=>{
 assert.equal(await requestIdentity(),undefined);
 const d=registerIdentity('FILE',{provideEditSessionIdentity:()=> 'project',provideEditSessionIdentityMatch:a=>a==='related'?50:0});
 assert.equal(await requestIdentity(),'project');
 for(const [old,value] of [['project',100],['related',50],['other',0]])assert.equal(await requestIdentity(folder,old),value);
 d.dispose();assert.equal(await requestIdentity(),undefined);
});
test('Wait for preparation and reject late waitUntil',async()=>{
 let ready=false,event;
 const l=beforeIdentity(e=>{event=e;e.waitUntil(new Promise(r=>setTimeout(()=>{ready=true;r()},10)))});
 const d=registerIdentity('file',{provideEditSessionIdentity:()=>ready?'ready':undefined});
 assert.equal(await requestIdentity(),'ready');assert.throws(()=>event.waitUntil(Promise.resolve()));
 l.dispose();d.dispose();
});
test('Cancel an unresponsive provider and dispose safely',async()=>{
 const c=new CancellationTokenSource();
 const d=registerIdentity('file',{provideEditSessionIdentity:()=>new Promise(()=>{})});
 const result=requestIdentity(folder,undefined,c.token);c.cancel();
 await assert.rejects(result,api.CancellationError);d.dispose();c.dispose();
});
