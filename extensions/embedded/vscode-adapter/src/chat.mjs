import { MarkdownString, providerTypes } from './extension_commands.mjs';
import { EventEmitter, commandLog } from './events.js';
import { cancellableModel, checkModelToken, languageModels, requireModelTrust } from './models.mjs';
import { api, createWebviewPanel } from './vscode_host.mjs';
import { CancellationTokenSource } from './vscode_prompts.js';
// One conversation per panel. Only plain display strings and action indices
// cross the webview boundary. Command arguments and model credentials stay here.
const participants=new Map();
class ChatRequestTurn {}
class ChatResponseTurn {}
class ChatResponseMarkdownPart {constructor(value){this.value=typeof value==='string'?new MarkdownString(value):value}}
class ChatResponseProgressPart {constructor(value){this.value=value}}
class ChatResponseAnchorPart {constructor(value,title){this.value=value;this.title=title}}
class ChatResponseReferencePart {constructor(value,iconPath){Object.assign(this,{value,iconPath})}}
class ChatResponseCommandButtonPart {constructor(value){this.value=value}}
class ChatResponseFileTreePart {constructor(value,baseUri){Object.assign(this,{value,baseUri})}}
Object.assign(providerTypes,{ChatRequestTurn,ChatResponseTurn,ChatResponseMarkdownPart,ChatResponseProgressPart,
  ChatResponseAnchorPart,ChatResponseReferencePart,ChatResponseCommandButtonPart,ChatResponseFileTreePart,
  ChatResultFeedbackKind:{Unhelpful:0,Helpful:1}});
function createParticipant(id,requestHandler){
  if(participants.has(id))throw new Error('Duplicate chat participant '+id);
  const owner=commandLog.getStore(),feedback=new EventEmitter(),panels=new Set();
  const participant={id,requestHandler,onDidReceiveFeedback:feedback.event,dispose(){
    if(participants.get(id)?.participant!==participant)return;
    participants.delete(id);feedback.dispose();
    for(const panel of panels)panel.dispose();
  }};
  participants.set(id,{participant,owner,panels,feedback});
  return participant;
}
function chatHtml(){
  const nonce=globalThis.crypto.randomUUID();
  return `<!doctype html><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'nonce-${nonce}'; script-src 'nonce-${nonce}'">
<style nonce="${nonce}">
body{margin:auto;max-width:48rem;background:var(--vscode-editor-background,#202534);color:var(--vscode-editor-foreground,#ddd);font:15px/1.55 system-ui;padding:20px}
main{white-space:pre-wrap;overflow-wrap:anywhere}article{margin:12px 0}b{color:var(--vscode-textLink-foreground,#62b5ed)}
form{display:flex;gap:8px;position:sticky;bottom:0;padding:12px 0;background:inherit}
input,button{background:var(--vscode-input-background,#293143);color:inherit;border:1px solid #78859a88;padding:8px;border-radius:5px;font:inherit}
button{cursor:pointer;margin:3px}input{flex:1;min-width:0}small{opacity:.8}
</style><main></main><small></small><form><input autofocus placeholder="Ask a question" aria-label="Message"><button>Send</button><button type="button" hidden>Stop</button></form>
<script nonce="${nonce}">
const host=acquireVsCodeApi(),form=document.querySelector('form'),input=form.elements[0],send=form.elements[1],stop=form.elements[2],main=document.querySelector('main');
form.onsubmit=e=>{e.preventDefault();if(!send.disabled&&input.value.trim()){host.postMessage({ask:input.value});input.value=''}};
stop.onclick=()=>host.postMessage({stop:true});
window.addEventListener('message',({data:s})=>{
 main.replaceChildren();
 for(const row of s.rows){
  const a=document.createElement('article'),b=document.createElement('b');
  b.textContent=row.name;a.append(b,'\\n',row.text);
  for(const item of row.actions){const button=document.createElement('button');button.textContent=item.label;button.onclick=()=>host.postMessage({action:item.index});a.append(button)}
  main.append(a);
 }
 document.querySelector('small').textContent=s.status;
 send.disabled=s.busy;stop.hidden=!s.busy;
 window.scrollTo(0,document.body.scrollHeight);
});
host.postMessage({ready:true});
</script>`;
}
function openConversation(id){
  requireModelTrust();
  const entry=participants.get(id);
  if(!entry)throw new Error('Chat participant is unavailable: '+id);
  return commandLog.run(entry.owner,()=>{
    const panel=createWebviewPanel('dotdir.chat','Chat · '+id,1,{enableScripts:true,retainContextWhenHidden:true,localResourceRoots:[]});
    entry.panels.add(panel);
    const history=[],rows=[],actions=[];
    let active,status='',timer,closed=false;
    const render=()=>{clearTimeout(timer);timer=undefined;if(!closed)void panel.webview.postMessage({rows,status,busy:!!active})};
    const schedule=()=>{timer??=setTimeout(render,35)};
    panel.onDidDispose(()=>{closed=true;clearTimeout(timer);active?.cancel();entry.panels.delete(panel)});
    async function ask(prompt,command){
      if(active||closed||!prompt.trim())return;
      requireModelTrust();
      const source=active=new CancellationTokenSource(),token=source.token;
      const response=[],row={name:id,text:'',actions:[]};
      rows.push({name:'You',text:prompt,actions:[]},row);status='Working…';render();
      const add=(label,fn)=>row.actions.push({label,index:actions.push(fn)-1});
      function push(part){
        if(active!==source||token.isCancellationRequested)return;
        const v=part.value;
        if(part instanceof ChatResponseProgressPart)status=v;
        else if(part instanceof ChatResponseMarkdownPart)row.text+=v.value;
        else if(part instanceof ChatResponseCommandButtonPart)add(v.title,()=>api.commands.executeCommand(v.command,...(v.arguments??[])));
        else if(part instanceof ChatResponseFileTreePart){
          const tree=(items,indent='')=>items.map(i=>indent+i.name+'\n'+tree(i.children??[],indent+'  ')).join('');
          row.text+='\n'+tree(v);
        }else if(part instanceof ChatResponseAnchorPart||part instanceof ChatResponseReferencePart){
          const uri=v.uri??v;
          add((part instanceof ChatResponseAnchorPart ? part.title : undefined)??uri.toString(),()=>api.window.showTextDocument(uri,{selection:v.range}));
        }
        if(!(part instanceof ChatResponseProgressPart))response.push(part);
        schedule();
      }
      const stream={push,markdown:v=>push(new ChatResponseMarkdownPart(v)),progress:v=>push(new ChatResponseProgressPart(v)),
        anchor:(...a)=>push(new ChatResponseAnchorPart(...a)),reference:(...a)=>push(new ChatResponseReferencePart(...a)),
        button:v=>push(new ChatResponseCommandButtonPart(v)),filetree:(...a)=>push(new ChatResponseFileTreePart(...a))};
      try{
        const models=await cancellableModel(token,()=>languageModels.selectChatModels());
        let model=models[0];
        if(models.length>1){
          const choice=await api.window.showQuickPick(models.map(m=>({label:m.name,description:m.vendor,model:m})),{placeHolder:'Choose a model'},token);
          if(!choice){status='Cancelled';return}
          model=choice.model;
        }
        checkModelToken(token);requireModelTrust();
        const request={prompt,command,references:[],toolReferences:[],toolInvocationToken:{},model};
        const result=await cancellableModel(token,()=>entry.participant.requestHandler(request,{history:history.slice()},stream,token))??{};
        checkModelToken(token);
        history.push(Object.assign(new ChatRequestTurn(),{prompt,command,participant:id,references:[],toolReferences:[]}),
          Object.assign(new ChatResponseTurn(),{response,result,participant:id,command}));
        status=result.errorDetails?.message??'';
        const follow=entry.participant.followupProvider;
        if(follow){
          const items=await cancellableModel(token,()=>follow.provideFollowups(result,{history:history.slice()},token));
          for(const item of items??[])if(!item.participant||item.participant===id)add(item.label??item.prompt,()=>ask(item.prompt,item.command));
        }
      }catch(e){status=token.isCancellationRequested?'Cancelled':String(e.message??e)}
      finally{source.dispose();active=undefined;render()}
    }
    panel.webview.onDidReceiveMessage(message=>commandLog.run(entry.owner,async()=>{
      try{
        if(message?.stop){active?.cancel();return}
        requireModelTrust();
        if(message?.ready)render();
        else if(typeof message?.ask==='string')await ask(message.ask);
        else if(Number.isInteger(message?.action))await actions[message.action]?.();
      }catch(e){status=String(e.message??e);render()}
    }));
    panel.webview.html=chatHtml();
  });
}

export { createParticipant, openConversation, participants };
