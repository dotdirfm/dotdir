let remoteCommands = new Set();
let commandCatalogQueued = false;
let nextWindowRequest = 0;
const windowRequests = new Map();
const missingCommand = Symbol('missing command');

function publishCommandCatalog() {
  if (commandCatalogQueued) return;
  commandCatalogQueued = true;
  queueMicrotask(() => {
    commandCatalogQueued = false;
    windowEvent({kind:'catalog', catalog:{
      commands:[...new Set([...registered.keys(), ...(languageSession ? [] : contributed.keys())])],
      documents:languageSession ? [...languageSession.documents.keys()] : [],
      root:languageSession ? languageSession.folders[0]?.uri.fsPath : workspaceDirectory,
      language:!!languageSession, trusted:api.workspace.isTrusted
    }});
  });
}

// Encode objects as entries so ordinary extension properties cannot be mistaken
// for transport tags. Positions and URIs regain their methods in the other host.
function pack(value) {
  if (value === undefined) return {type:'undefined'};
  if (value === null || ['string','boolean','number'].includes(typeof value)) return value;
  if (value instanceof Uri) return {type:'uri', value:value.toString()};
  if (value instanceof Position) return {type:'position', value:[value.line,value.character]};
  if (value instanceof Selection) return {type:'selection', value:[pack(value.anchor),pack(value.active)]};
  if (value instanceof Range) return {type:'range', value:[pack(value.start),pack(value.end)]};
  if (value instanceof Uint8Array) return {type:'bytes',value:Buffer.from(value).toString('base64')};
  if (Array.isArray(value)) return value.map(pack);
  if (typeof value !== 'object') throw new TypeError('Unsupported extension command argument');
  return {type:'object',value:Object.entries(value).map(([k,v])=>[k,pack(v)])};
}
function unpack(data) {
  if (data === null || typeof data !== 'object') return data;
  if (Array.isArray(data)) return data.map(unpack);
  const v=data.value;
  switch(data.type) {
    case 'undefined': return undefined;
    case 'uri': return Uri.parse(v);
    case 'position': return new Position(...v);
    case 'range': return new Range(...v.map(unpack));
    case 'selection': return new Selection(...v.map(unpack));
    case 'bytes': return Uint8Array.from(Buffer.from(v,'base64'));
    case 'object': return Object.fromEntries(v.map(([k,x])=>[k,unpack(x)]));
    default: throw new Error('Unsupported extension command result');
  }
}
function windowRequest(event) {
  const id = ++nextWindowRequest;
  return new Promise((resolve,reject)=>{
    windowRequests.set(id,{resolve,reject});
    try {windowEvent({...event,id});} catch(error){windowRequests.delete(id);reject(error);}
  });
}
function routeCommand(command,args,uri) {
  return windowRequest({kind:'route',command,args:pack(args),uri:uri?.toString(),path:uri?.scheme==='file'?uri.fsPath:undefined});
}
async function invokeRemote(event) {
  try {
    const value=await executeLocalCommand(event.command,unpack(event.args));
    windowEvent({kind:'result',id:event.id,value:pack(value)});
  } catch(error) {
    windowEvent({kind:'result',id:event.id,error:String(error.message ?? error)});
  }
}
async function executeLocalCommand(id,args) {
  let entry=registered.get(id);
  if (!entry && contributed.has(id)) {
    await activatePackage(contributed.get(id),extensions.get(commandLog.getStore()));
    entry=registered.get(id);
  }
  if (!entry) throw new Error('Unsupported command '+id);
  return commandLog.run(entry.owner.metadata.id,()=>entry.callback(...args));
}
function commandResponse(event) {
  const pending=windowRequests.get(event.id);
  if (!pending) return;
  windowRequests.delete(event.id);
  if (event.error) pending.reject(new Error(event.error));
  else {
    try {pending.resolve(event.missing ? missingCommand : unpack(event.value));}
    catch(error){pending.reject(error);}
  }
}
