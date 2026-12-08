// Keep callbacks, lazy results and command arguments in the activating process.
// Each registration gets its own request cache, even for identical selectors.
const commandProviders = new Map(), providerJobs = new Map();
let nextProvider = 0, publishedProviders = '[]';
function commandProvider(kind) {
  return (selector, provider, ...args) => {
    const owner = commandLog.getStore() ?? current?.extensionId;
    if (!owner) throw Error('Missing extension identity for editor provider');
    const handle = ++nextProvider;
    const session = new LanguageSession(api, true);
    session.applyWorkspaceEdit = async (edit,baseline) => {
      if (!await applyBackgroundText(edit,baseline)) throw Error('Workspace edit rejected');
    };
    session.publishEditorProviders = () => publishCommandProviders();
    const entry = {handle, owner, kind, selector, provider, session};
    commandProviders.set(handle,entry);
    let registration;
    const dispose = () => {
      if (!commandProviders.delete(handle)) return;
      for (const job of providerJobs.values()) if (job.entry === entry) job.source.cancel();
      registration?.dispose();
      publishCommandProviders();
    };
    entry.dispose = dispose;
    try {
      registration = session.register(kind,selector,provider,args);
      publishCommandProviders();
    } catch (error) { dispose(); throw error; }
    return new Disposable(dispose);
  };
}

function publishCommandProviders() {
  const docs = [];
  for (const {handle,owner,selector,session} of commandProviders.values()) {
    const next = new Map();
    for (const {document} of liveEditors?.visible ?? []) {
      if (documentMatches(selector,document)) next.set(document.uri.toString(),document);
    }
    for (const [uri,doc] of session.documents) if (next.get(uri)!==doc) {
      session.lenses.delete(uri);
      session.codeActions.delete(uri);
      session.completionLists.delete(uri);
    }
    session.documents = next;
    session.send = ({params}) => {
      const doc = next.get(params.uri);
      docs.push({handle,owner,uri:params.uri,revision:documentRevisions.get(doc),providers:params});
    };
    LanguageSession.prototype.publishEditorProviders.call(session);
  }
  const key = JSON.stringify(docs);
  if (key !== publishedProviders) {
    publishedProviders = key;
    windowEvent({kind:'editorRegistrations',docs});
  }
}

async function commandProviderRequest(event) {
  const {id,handle,uri,revision,method,params} = event;
  if (event.cancel) { providerJobs.get(id)?.source.cancel(); return; }
  const entry = commandProviders.get(handle);
  const source = new CancellationTokenSource();
  providerJobs.set(id,{entry,source});
  try {
    const doc = entry?.session.documents.get(uri);
    if (!doc || documentRevisions.get(doc)!==revision) throw Error('Editor registration expired');
    const {session,owner} = entry;
    const token = source.token;
    const result = await commandLog.run(owner,async () => {
      if (method==='textDocument/definition' && entry.kind!=='DocumentLink') return null;
      if (method==='dotdir/visibleLenses') {
        // The desktop buffer can attach long after the extension opened the document.
        const lenses=await session.visibleLenses({...params,version:doc.version},token);
        return lenses.map(lens=>({...lens,version:params.version}));
      }
      if (method==='dotdir/executeCommand' && params.command==='dotdir.runLens')
        return session.runLens(doc,{...params.lens,version:doc.version});
      if (method==='dotdir/performCodeAction') return session.performCodeAction(params.action,token);
      if (method==='textDocument/codeAction') params.version=doc.version;
      return session.handle(method,params,token);
    });
    if (!token.isCancellationRequested) windowEvent({kind:'editorResult',id,result:result??null});
  } catch(error) {
    if (!source.token.isCancellationRequested) windowEvent({kind:'editorResult',id,error:String(error.message??error)});
  } finally { providerJobs.delete(id); source.dispose(); }
}
