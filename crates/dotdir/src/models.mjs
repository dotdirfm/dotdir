// Shared by both hosts. The command codec preserves prototypes and binary parts.
class LanguageModelTextPart { constructor(value){this.value=value} }
class LanguageModelPromptTsxPart { constructor(value){this.value=value} }
class LanguageModelDataPart {
  constructor(data,mimeType){Object.assign(this,{data,mimeType})}
  static image(data,mime){return new this(data,mime)}
  static text(value,mime='text/plain'){return new this(new TextEncoder().encode(value),mime)}
  static json(value,mime='application/json'){return this.text(JSON.stringify(value),mime)}
}
class LanguageModelToolCallPart { constructor(callId,name,input){Object.assign(this,{callId,name,input})} }
class LanguageModelToolResultPart { constructor(callId,content){Object.assign(this,{callId,content})} }
class LanguageModelToolResult { constructor(content){this.content=content} }
class LanguageModelChatMessage {
  constructor(role,content,name){Object.assign(this,{role,name,content:typeof content==='string'?[new LanguageModelTextPart(content)]:content})}
  static User(content,name){return new this(1,content,name)}
  static Assistant(content,name){return new this(2,content,name)}
}
class LanguageModelError extends Error {
  constructor(code,message){super(message??code);this.code=code}
  static NoPermissions(m){return new this('NoPermissions',m)}
  static Blocked(m){return new this('Blocked',m)}
  static NotFound(m){return new this('NotFound',m)}
}
Object.assign(providerTypes,{LanguageModelTextPart,LanguageModelPromptTsxPart,LanguageModelDataPart,
  LanguageModelToolCallPart,LanguageModelToolResultPart,LanguageModelToolResult,LanguageModelChatMessage,
  LanguageModelError,LanguageModelChatMessageRole:{User:1,Assistant:2,1:'User',2:'Assistant'},
  LanguageModelChatToolMode:{Auto:1,Required:2,1:'Auto',2:'Required'}});
const modelChanges=new EventEmitter(), modelProviders=new Map();
const modelPrefix='_dotdir.model.';
function requireModelTrust(){
  if(!api.workspace.isTrusted)throw LanguageModelError.NoPermissions('Trust this workspace before using language models.');
}
function checkModelToken(token){
  if(token?.isCancellationRequested)throw new api.CancellationError();
}
async function cancellableModel(token,work){
  checkModelToken(token);
  if(!token)return work();
  let sub;
  const cancel=new Promise((_,reject)=>{sub=token.onCancellationRequested(()=>reject(new api.CancellationError()))});
  try{return await Promise.race([cancel,work()])}finally{sub.dispose()}
}
function registerModel(vendor,provider){
  if(modelProviders.has(vendor))throw new Error('Duplicate model vendor '+vendor);
  const requests=new Map(), models=new Map();
  function forget(id){
    const r=requests.get(id);
    if(!r)return;
    requests.delete(id);clearTimeout(r.timer);r.source.cancel();r.source.dispose();
  }
  function touch(id,r){
    clearTimeout(r.timer);
    r.timer=setTimeout(()=>forget(id),60000);
    r.timer.unref?.();
  }
  async function call(op,id,...args){
    requireModelTrust();
    if(op==='list'){
      const source=new CancellationTokenSource();
      try{
        const items=await provider.provideLanguageModelChatInformation({silent:false},source.token)??[];
        models.clear();
        return items.map(item=>{
          models.set(item.id,item);
          const {id,name,family,version,maxInputTokens,maxOutputTokens,capabilities}=item;
          return {id,name,family,version,maxInputTokens,maxOutputTokens,capabilities,vendor};
        });
      }finally{source.dispose()}
    }
    if(op==='cancel')return forget(id);
    if(op==='read'){
      const r=requests.get(id);
      if(!r)throw LanguageModelError.NotFound();
      touch(id,r);
      if(!r.parts.length&&!r.done)await new Promise(resolve=>{
        const timer=setTimeout(resolve,250);
        r.wake=()=>{clearTimeout(timer);resolve()};
      });
      const batch={parts:r.parts.splice(0),done:r.done,error:r.error};
      if(r.done)forget(id);
      return batch;
    }
    const [key,input,options]=args, model=models.get(key);
    if(!model||requests.has(id))throw LanguageModelError.NotFound();
    const source=new CancellationTokenSource(),r={source,parts:[],done:false};
    requests.set(id,r);touch(id,r);
    if(op==='count'){
      try{return await cancellableModel(source.token,()=>provider.provideTokenCount(model,input,source.token))}
      finally{forget(id)}
    }
    if(op!=='start'){forget(id);throw LanguageModelError.NotFound()}
    const progress={report(part){if(!r.done&&!source.token.isCancellationRequested){r.parts.push(part);r.wake?.()}}};
    Promise.resolve().then(()=>provider.provideLanguageModelChatResponse(model,input,options,progress,source.token))
      .catch(e=>{r.error=String(e?.message??e)}).finally(()=>{r.done=true;r.wake?.()});
  }
  const command=api.commands.registerCommand(modelPrefix+vendor,call);
  const change=provider.onDidChangeLanguageModelChatInformation?.(()=>modelChanges.fire());
  modelProviders.set(vendor,call);modelChanges.fire();
  return new Disposable(()=>{
    if(modelProviders.get(vendor)!==call)return;
    modelProviders.delete(vendor);command.dispose();change?.dispose();
    for(const id of requests.keys())forget(id);
    modelChanges.fire();
  });
}
function chatModel(info,call){
  function begin(token){
    requireModelTrust();checkModelToken(token);
    const id=globalThis.crypto.randomUUID();
    const sub=token?.onCancellationRequested(()=>{void call('cancel',id).catch(()=>{})});
    return {id,dispose:()=>sub?.dispose()};
  }
  return {...info,
    async countTokens(input,token){
      const r=begin(token);
      try{return await cancellableModel(token,()=>call('count',r.id,info.id,input))}finally{r.dispose()}
    },
    async sendRequest(messages,options={},token){
      const r=begin(token);
      try{await cancellableModel(token,()=>call('start',r.id,info.id,Array.from(messages),{
        modelOptions:options.modelOptions,tools:options.tools,toolMode:options.toolMode??1
      }))}catch(e){r.dispose();throw e}
      // Independent iterators can consume text and structured parts at different speeds.
      const history=[];let pending,done=false,error;
      async function read(){
        try{
          const batch=await cancellableModel(token,()=>call('read',r.id));
          history.push(...batch.parts);done=batch.done;
          if(batch.error)error=new Error(batch.error);
        }catch(e){error=e;done=true}
        finally{pending=undefined;if(done)r.dispose()}
      }
      async function* iterate(text){
        let index=0;
        for(;;){
          checkModelToken(token);
          while(index<history.length){
            checkModelToken(token);
            const part=history[index++];
            if(!text)yield part;
            else if(part instanceof LanguageModelTextPart)yield part.value;
          }
          if(done){if(error)throw error;return}
          await (pending??=read());
        }
      }
      return {stream:iterate(false),text:iterate(true)};
    }
  };
}
const languageModels={
  registerLanguageModelChatProvider:registerModel,
  onDidChangeChatModels:modelChanges.event,
  async selectChatModels(selector={}){
    if(!api.workspace.isTrusted)return [];
    const calls=new Map(modelProviders);
    for(const command of remoteCommands)if(command.startsWith(modelPrefix)){
      const vendor=command.slice(modelPrefix.length);
      if(!calls.has(vendor))calls.set(vendor,(...args)=>routeCommand(command,args,api.window.activeTextEditor?.document.uri));
    }
    const result=[];
    for(const [vendor,call] of calls){
      if(selector.vendor!==undefined&&selector.vendor!==vendor)continue;
      for(const info of await call('list')){
        if(['family','version','id'].every(k=>selector[k]===undefined||selector[k]===info[k]))
          result.push(chatModel(info,call));
      }
    }
    return result;
  }
};
