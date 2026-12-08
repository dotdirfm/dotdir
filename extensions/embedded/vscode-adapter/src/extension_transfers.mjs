import { asPoint, knownTextDocuments, liveEditors } from './extension_documents.mjs';
import { documentScore } from './provider_commands.mjs';
import { windowEvent } from './extension_window.mjs';
import { Disposable, commandLog } from './events.js';
import { Range } from './positions.js';
import { Uri, WorkspaceEdit, api, languageSession, workspaceBaseline, workspaceFiles } from './vscode_host.mjs';
import { CancellationTokenSource } from './vscode_prompts.js';
// Provider objects, prepared clipboard values and file readers stay in their host.
class DataTransferItem {
  constructor(value){this.value=value}
  async asString(){return typeof this.value==='string'?this.value:JSON.stringify(this.value)}
  asFile(){return undefined}
}
class DataTransfer {
  #entries=[];
  get size(){return this.#entries.length}
  get(mime){return this.#entries.find(([key])=>key===mime.toLowerCase())?.[1]}
  set(mime,item){const key=mime.toLowerCase();this.#entries=this.#entries.filter(([k])=>k!==key);this.add(key,item)}
  add(mime,item){this.#entries.push([mime.toLowerCase(),item])}
  forEach(fn,self){for(const [key,item] of this)fn.call(self,item,key,this)}
  [Symbol.iterator](){return this.#entries[Symbol.iterator]()}
}
class DocumentDropOrPasteEditKind {
  constructor(value){this.value=value}
  append(...parts){return new DocumentDropOrPasteEditKind([this.value,...parts].filter(Boolean).join('.'))}
  contains(other){return !this.value||this.value===other.value||other.value.startsWith(this.value+'.')}
  intersects(other){return this.contains(other)||other.contains(this)}
  static Empty=new DocumentDropOrPasteEditKind('');
  static Text=new DocumentDropOrPasteEditKind('text');
  static TextUpdateImports=new DocumentDropOrPasteEditKind('text.updateImports');
}
class DocumentDropEdit {
  constructor(insertText,title,kind){Object.assign(this,{insertText,title,kind})}
}
class DocumentPasteEdit extends DocumentDropEdit {}
const transferTypes={DataTransfer,DataTransferItem,DocumentDropEdit,DocumentPasteEdit,DocumentDropOrPasteEditKind,DocumentPasteTriggerKind:{Automatic:0,PasteAs:1}};
const transferProviders=new Set(),transferJobs=new Map();
let transferClipboard,transferPublished='';
function publishTransfers(){
  if(!transferProviders.size&&!transferPublished)return;
  const docs=(liveEditors?.visible??[]).map(({document})=>({
    uri:document.uri.toString(),modes:[...transferProviders].filter(p=>documentScore(p.selector,document)>0).map(p=>p.mode)
  }));
  const key=JSON.stringify(docs);
  if(key!==transferPublished){transferPublished=key;windowEvent({kind:'transferProviders',docs})}
}
function registerTransfer(mode,selector,provider,metadata={}){
  const p={mode,selector,provider,metadata,owner:commandLog.getStore()};
  transferProviders.add(p);publishTransfers();
  return new Disposable(()=>{transferProviders.delete(p);publishTransfers()});
}
const transferLanguages={
 registerDocumentPasteEditProvider:(...args)=>registerTransfer('paste',...args),
 registerDocumentDropEditProvider:(...args)=>registerTransfer('drop',...args)
};
function acceptsTransfer(types,data){
 return !types||types.some(type=>{
   type=type.toLowerCase();
   return [...data].some(([mime,item])=>type==='*/*'||type===mime||type==='files'&&item.asFile()||type.endsWith('/*')&&mime.startsWith(type.slice(0,-1)));
 });
}
function transferData(text,paths){
 const data=new DataTransfer();
 data.set('text/plain',new DataTransferItem(text));
 if(paths?.length){
   const uris=paths.map(path=>Uri.file(path));
   data.set('text/uri-list',new DataTransferItem(uris.map(u=>u.toString()).join('\r\n')));
   for(const uri of uris){
     const name=uri.path.split('/').pop();
     const mime=({png:'image/png',jpg:'image/jpeg',jpeg:'image/jpeg',gif:'image/gif',svg:'image/svg+xml',txt:'text/plain',json:'application/json'})[name.split('.').pop().toLowerCase()]??'application/octet-stream';
     const file={name,uri,data:async()=>api.workspace.fs.readFile(uri)};
     const item=new DataTransferItem(uri.toString());item.asFile=()=>file;data.add(mime,item);
   }
 }
 return data;
}
async function receiveTransfer(e){
 const {id,mode}=e;
 const existing=transferJobs.get(id);
 if(mode==='cancel'){existing?.source.cancel();existing?.source.dispose();transferJobs.delete(id);return}
 if(mode==='resolve'){
   if(!existing)return;
   const {source,ranges,document,offers,baseline,docs}=existing;
   try{
     const {p,edit}=offers[e.index];
     const resolve=p.mode==='paste'?p.provider.resolveDocumentPasteEdit:p.provider.resolveDocumentDropEdit;
     const resolved=await commandLog.run(p.owner,()=>resolve?.call(p.provider,edit,source.token))??edit;
     const changes=new WorkspaceEdit();
     if(resolved.additionalEdit?.operations.some(op=>!op.text))throw Error('File operations in transfer edits are unavailable');
     // Providers may reuse their edit. Keep the insertion local to this request.
     for(const [uri,edits] of resolved.additionalEdit?.entries()??[])changes.set(uri,edits);
     for(const range of ranges){
       const text=resolved.insertText;
       if(typeof text==='string')changes.replace(document.uri,range,text);
       else changes.set(document.uri,[{range,snippet:text}]);
     }
     const files=await workspaceFiles(changes,docs,baseline);
     if(!source.token.isCancellationRequested)windowEvent({kind:'transferResult',id,files});
   }catch(error){if(!source.token.isCancellationRequested)windowEvent({kind:'transferResult',id,error:String(error.message??error)})}
   return;
 }
 const document=liveEditors?.visible.find(x=>x.document.uri.toString()===e.uri)?.document;
 const providers=[...transferProviders].filter(p=>document&&p.mode===(mode==='copy'?'paste':mode)&&documentScore(p.selector,document)>0);
 const ranges=e.ranges.map(r=>new Range(asPoint(r.start),asPoint(r.end)));
 const data=transferData(e.text,e.paths);
 const source=new CancellationTokenSource(),token=source.token;
 if(mode==='copy'){
   transferClipboard?.source.cancel();
   const ready=(async()=>{
     for(const p of providers){
       try{await commandLog.run(p.owner,()=>p.provider.prepareDocumentPaste?.(document,ranges,data,token))}catch(error){console.warn(error.message)}
     }
     return data;
   })();
   transferClipboard={id,source,ready};return;
 }
 const docs=new Map(knownTextDocuments(languageSession?.documents.values()??[]).map(d=>[d.uri.toString(),d]));
 if(document)docs.set(e.uri,document);
 const offers=[];
 transferJobs.set(id,{source,ranges,document,offers,docs,baseline:workspaceBaseline(docs)});
 if(mode==='paste'&&e.copy&&transferClipboard?.id===e.copy){
   for(const [key,item] of await transferClipboard.ready)data.set(key,item);
 }
 for(const p of providers){
   if(token.isCancellationRequested)return;
   if(!acceptsTransfer(mode==='paste'?p.metadata.pasteMimeTypes:p.metadata.dropMimeTypes,data))continue;
   try{
     const result=await commandLog.run(p.owner,()=>mode==='paste'
       ?p.provider.provideDocumentPasteEdits(document,ranges,data,{only:undefined,triggerKind:0},token)
       :p.provider.provideDocumentDropEdits(document,ranges[0].start,data,token));
     for(const edit of [].concat(result??[]))offers.push({p,edit});
   }catch(error){console.warn(error.message)}
 }
 if(!token.isCancellationRequested)windowEvent({kind:'transferOffers',id,offers:offers.map(({p,edit})=>({title:edit.title||p.owner,kind:edit.kind?.value,yields:edit.yieldTo?.map(k=>k.value)??[]}))});
}

export { publishTransfers, receiveTransfer, transferLanguages, transferTypes };
