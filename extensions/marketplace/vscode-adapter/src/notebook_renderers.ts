import { randomUUID } from "node:crypto";
import { commandLog, EventEmitter, runOwned } from "./events";
import { api, extensions, Uri } from "./vscode_host";
import type { NotebookCellOutput } from "./notebook_data";
import type { Editor } from "./notebooks";

export type Definition = {
  id: string;
  entrypoint: string;
  mimeTypes: string[];
  requiresMessaging?: "always" | "optional" | "never";
};
function definitions(owner: string) {
  const metadata = extensions.get(owner)?.metadata;
  if (!metadata || api.extensions.getExtension(owner) !== metadata) return [];
  const items = metadata.packageJSON?.contributes?.notebookRenderer;
  return Array.isArray(items)
    ? items.filter((d) => typeof d.entrypoint === "string" && Array.isArray(d.mimeTypes))
    : [];
}
type Cell = ReturnType<Editor["notebook"]["cellAt"]>;
type View = {
  cell: Cell;
  refresh: () => void;
  editor: Editor;
  close: () => void;
  post: (value: unknown) => Promise<boolean>;
};
class Channel {
  readonly views = new Set<View>();
  readonly received = new EventEmitter<{ editor: Editor; message: unknown }>();
  readonly onDidReceiveMessage = this.received.event;
  async postMessage(value: unknown, editor?: Editor) {
    if (!api.workspace.isTrusted) return false;
    const replies = await Promise.all(
      [...this.views].filter((v) => !editor || editor === v.editor).map((v) => v.post(value)),
    );
    return replies.some(Boolean);
  }
}
const channels = new Map<string, Channel>();
function channel(owner: string, id: string) {
  const key = JSON.stringify([owner, id]);
  if (!channels.has(key)) channels.set(key, new Channel());
  return channels.get(key)!;
}
function messaging(d: Definition) {
  return d.requiresMessaging === "always" || d.requiresMessaging === "optional";
}
export function createRendererMessaging(id: string) {
  const owner = commandLog.getStore();
  if (!owner || !definitions(owner).some((d) => d.id === id && messaging(d)))
    throw Error("Renderer messaging is not declared by this extension");
  const c = channel(owner, id);
  return { onDidReceiveMessage: c.onDidReceiveMessage, postMessage: c.postMessage.bind(c) };
}
export function closeRenderers(editor: Editor) {
  for (const c of channels.values())
    for (const view of c.views) if (view.editor === editor) view.close();
}
export function rendererFor(outputs: NotebookCellOutput[]) {
  if (!outputs.length) return;
  for (const owner of extensions.keys()) {
    for (const def of definitions(owner)) {
      const item = outputs
        .flatMap((o) => o.items)
        .find((i) => def.mimeTypes.includes(i.mime) && i.data.byteLength <= 1024 * 1024);
      if (item) return { owner, def, item };
    }
  }
}
export function refreshRenderers(editor: Editor) {
  for (const c of channels.values())
    for (const view of c.views) if (view.editor === editor) view.refresh();
}
export function renderCell(editor: Editor, cell: Cell) {
  const selected = rendererFor(cell.outputs);
  if (!selected || !api.workspace.isTrusted) throw Error("No matching trusted renderer");
  const { owner, def, item } = selected;
  const root = extensions.get(owner)!.metadata.extensionUri;
  if (
    !root ||
    root.scheme !== "file" ||
    !/^([.][/])?[a-zA-Z0-9._/-]+$/.test(def.entrypoint) ||
    def.entrypoint.startsWith("/") ||
    def.entrypoint.split("/").includes("..")
  )
    throw Error("Invalid renderer entry point");
  const panel = runOwned(owner, () =>
    api.window.createWebviewPanel("dotdir.notebook.output", def.id, -1, {
      enableScripts: true,
      localResourceRoots: [root],
    }),
  );
  const c = channel(owner, def.id);
  const nonce = randomUUID();
  let previous = item;
  const view = {
    editor,
    cell,
    refresh() {
      if (cell.index < 0 || !api.workspace.isTrusted) return view.close();
      const next = rendererFor(cell.outputs);
      if (!next || next.owner !== owner || next.def.id !== def.id) return view.close();
      if (previous === next.item) return;
      previous = next.item;
      const update = {
        outputUpdate: nonce,
        mime: previous.mime,
        data: Buffer.from(previous.data).toString("base64"),
      };
      void view.post(update).catch(() => view.close());
    },
    close: () => panel.dispose(),
    post: async (value: unknown) => panel.webview.postMessage(value),
  };
  c.views.add(view);
  panel.onDidDispose(() => c.views.delete(view));
  if (messaging(def))
    panel.webview.onDidReceiveMessage((message: unknown) => {
      if (api.workspace.isTrusted && c.views.has(view)) c.received.fire({ editor, message });
    });
  const url = panel.webview.asWebviewUri(Uri.joinPath(root, def.entrypoint)).toString();
  const payload = Buffer.from(
    JSON.stringify({
      id: nonce,
      url,
      mime: item.mime,
      data: Buffer.from(item.data).toString("base64"),
      messaging: messaging(def),
    }),
  ).toString("base64");
  // The script receives bytes as data. Never interpolate notebook content into markup.
  panel.webview.html = `<!doctype html><meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'nonce-${nonce}' ${panel.webview.cspSource}; style-src 'unsafe-inline'; img-src data: blob:"><div id="output"></div>
<script nonce="${nonce}" type="module">
const api=acquireVsCodeApi(),target=document.getElementById('output');
const p=JSON.parse(new TextDecoder().decode(Uint8Array.from(atob('${payload}'),c=>c.charCodeAt(0))));
const listeners=new Set(),pending=[];
let renderer,latest=p,active,closed=false;
async function draw(item){
 latest=item;
 if(!renderer||closed)return;
 active?.abort();
 if(active)renderer.disposeOutputItem?.(p.id);
 const controller=active=new AbortController();
 const data=Uint8Array.from(atob(item.data),c=>c.charCodeAt(0)),text=()=>new TextDecoder().decode(data);
 try{
  target.replaceChildren?.();
  await renderer.renderOutputItem({id:p.id,mime:item.mime,data:()=>data,text,json:()=>JSON.parse(text()),blob:()=>new Blob([data],{type:item.mime})},target,controller.signal);
 }catch(error){if(!controller.signal.aborted)target.textContent=String(error)}
}
addEventListener('pagehide',()=>{closed=true;active?.abort();renderer?.disposeOutputItem?.(p.id)});
addEventListener('message',e=>{if(e.data?.outputUpdate===p.id)return draw(e.data);if(!listeners.size)pending.push(e.data);else for(const fn of listeners)fn(e.data)});
const context={getState:api.getState,setState:api.setState,workspace:{isTrusted:true},settings:{},...(p.messaging?{postMessage:m=>api.postMessage(m),onDidReceiveMessage:fn=>{listeners.add(fn);for(const data of pending.splice(0))fn(data);return {dispose:()=>listeners.delete(fn)}}}:{})};
try{
 renderer=await (await import(p.url)).activate(context);
 await draw(latest);
}catch(error){target.textContent=String(error)}
</script>`;
  panel.reveal();
}
