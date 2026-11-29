// Quick inputs have one visible lifetime at a time. Extensions retain ownership
// of items and buttons, including additional fields and duplicate labels.
let visibleQuickInput;
let nextQuickInput = 0;
const backButton = { iconPath: {id:'arrow-left'}, tooltip:'Back' };
class ThemeIcon {
  constructor(id, color) { Object.assign(this, {id, color}); }
  static File = new ThemeIcon('file');
  static Folder = new ThemeIcon('folder');
}
class CancellationTokenSource {
  constructor() {
    this.cancelled = new EventEmitter();
    this.token = {isCancellationRequested:false, onCancellationRequested:this.cancelled.event};
  }
  cancel() {
    if (this.token.isCancellationRequested) return;
    this.token.isCancellationRequested = true;
    this.cancelled.fire();
  }
  dispose() { this.cancelled.dispose(); }
}

function transmitQuickInput(request) {
  if (languageSession) languageSession.send({method:'dotdir/prompt', params:request});
  else send({type:'prompt', request});
}

class ExtensionQuickInput {
  constructor(kind) {
    this.kind = kind;
    this.events = {};
    for (const name of ['DidHide','DidAccept','DidChangeValue','DidTriggerButton',
      ...(kind === 'pick' ? ['DidChangeActive','DidChangeSelection','DidTriggerItemButton'] : [])]) {
      const emitter = new EventEmitter();
      this.events[name] = emitter;
      this['on' + name] = emitter.event;
    }
    this.state = {title:undefined, step:undefined, totalSteps:undefined, enabled:true, busy:false,
      ignoreFocusOut:false, value:'', placeholder:undefined, prompt:undefined, buttons:[],
      ...(kind === 'pick' ? {items:[], activeItems:[], selectedItems:[], canSelectMany:false,
        matchOnDescription:false, matchOnDetail:false, keepScrollPosition:false}
        : {password:false, valueSelection:undefined, validationMessage:undefined})};
    this.changed = new Set();
    this.keys = new Map();
    this.nextKey = 0;
    for (const key of Object.keys(this.state)) {
      Object.defineProperty(this, key, {get:()=>this.state[key], set:value=>{
        if (this.disposed || this.state[key] === value) return;
        const previous = this.state[key];
        this.state[key] = value;
        if (this.id) this.schedule(key);
        if (key === 'value') this.events.DidChangeValue.fire(value);
        if (this.id && (key === 'activeItems' || key === 'selectedItems') &&
            (previous.length !== value.length || value.some((item,i)=>previous[i] !== item))) {
          this.events[key === 'activeItems' ? 'DidChangeActive' : 'DidChangeSelection'].fire(value);
        }
      }});
    }
  }

  schedule(key) {
    const id = this.id;
    if (!this.changed.size) queueMicrotask(() => {
      if (this.id === id && this.changed.size) this.publish('update');
    });
    this.changed.add(key);
  }

  publish(op) {
    const all = op === 'show';
    const fields = all ? Object.keys(this.state) : [...this.changed];
    this.changed.clear();
    const {items = [], buttons, activeItems = [], selectedItems = [], validationMessage, ...settings} = this.state;
    const key = item => {
      if (!this.keys.has(item)) this.keys.set(item, ++this.nextKey);
      return this.keys.get(item);
    };
    const button = b => ({id:key(b), label:b.tooltip || b.iconPath?.id || 'Action', back:b === backButton,
      icon:quickIcon(b.iconPath), location:b.location, toggled:b.toggle?.checked});
    const state = {...settings, kind:this.kind, buttons:buttons.map(button),
      active:activeItems.map(key), selected:selectedItems.map(key),
      validation:typeof validationMessage === 'string' ? {message:validationMessage, severity:3} : validationMessage};
    if (all || fields.includes('items')) {
      // Release objects removed by dynamic providers.
      this.keys = new Map([...items, ...buttons, ...items.flatMap(item=>item.buttons ?? [])].map(item=>[item,key(item)]));
      state.rows = items.map(item=>({id:key(item), label:typeof item === 'string' ? item : item.label || posix.basename(item.resourceUri?.path ?? ''),
        resource:item.resourceUri?.path, description:item.description || (item.resourceUri && posix.dirname(item.resourceUri.path)), detail:item.detail, alwaysShow:item.alwaysShow, separator:item.kind === -1,
        icon:quickIcon(item.iconPath), buttons:(this.simple ? [] : item.buttons ?? []).map(button)}));
    }
    transmitQuickInput({id:this.id, op, command:this.owner?.command, activating:!!this.owner?.activating,
      fields,state});
  }

  show() {
    if (this.disposed || this.id) return;
    const previous = visibleQuickInput;
    this.id = ++nextQuickInput;
    this.owner = messageContext.getStore();
    this.receive = AsyncLocalStorage.bind(event => this.handle(event));
    visibleQuickInput = this;
    previous?.hide();
    if (visibleQuickInput === this) this.publish('show');
  }

  hide() {
    if (!this.id) return;
    transmitQuickInput({id:this.id, op:'hide'});
    this.id = undefined;
    if (visibleQuickInput === this) visibleQuickInput = undefined;
    this.changed.clear();
    this.events.DidHide.fire();
  }

  dispose() {
    if (this.disposed) return;
    this.disposed = true;
    this.hide();
    Object.values(this.events).forEach(event=>event.dispose());
    this.keys.clear();
  }

  handle(event) {
    if (event.id !== this.id) return;
    if (event.kind === 'hide') { this.hide(); return; }
    if (!this.enabled) return;
    const byId = (list, id) => list.find(item=>this.keys.get(item) === id);
    const items = this.items ?? [];
    switch (event.kind) {
    case 'value':
      if (this.value !== event.value) {
        this.state.value = event.value;
        this.events.DidChangeValue.fire(this.value);
      }
      break;
    case 'active':
    case 'selection': {
      const active = event.kind === 'active';
      const name = active ? 'activeItems' : 'selectedItems';
      const value = event.ids.map(id=>byId(items,id)).filter(item=>item !== undefined);
      if (value.length !== this[name].length || value.some((v,i)=>v !== this[name][i])) {
        this.state[name] = value;
        this.events[active ? 'DidChangeActive' : 'DidChangeSelection'].fire(value);
      }
      break;
    }
    case 'accept':
      if (!this.managedValidation && this.validationMessage && (typeof this.validationMessage === 'string' || this.validationMessage.severity === 3)) return;
      this.events.DidAccept.fire();
      break;
    case 'button': {
      const item = byId(items, event.item);
      const b = byId(item?.buttons ?? this.buttons, event.button);
      if (b) {
        if (b.toggle) {
          b.toggle.checked = !b.toggle.checked;
          this.schedule(item === undefined ? 'buttons' : 'items');
        }
        if (item === undefined) this.events.DidTriggerButton.fire(b);
        else this.events.DidTriggerItemButton.fire({item,button:b});
      }
      break;
    }
    }
  }
}

function quickIcon(icon) {
  if (!icon) return undefined;
  const file = uri => typeof uri === 'string' ? uri : uri?.scheme === 'file' ? uri.fsPath : undefined;
  return {name:icon.id, light:file(icon.light ?? icon), dark:file(icon.dark ?? icon)};
}

function quickInputResult(input, token, prepare, accept) {
  if (token?.isCancellationRequested) { input.dispose(); return Promise.resolve(undefined); }
  return new Promise((resolve, reject) => {
    let done = false;
    const finish = (value, error) => {
      if (done) return;
      done = true;
      subscription?.dispose();
      input.dispose();
      if (error) reject(error); else resolve(value);
    };
    let subscription;
    subscription = token?.onCancellationRequested(()=>finish(undefined));
    input.onDidHide(()=>finish(undefined));
    input.onDidAccept(()=>Promise.resolve(accept()).then(result=>{
      if (result) finish(result.value);
    }, error=>finish(undefined,error)));
    input.show();
    Promise.resolve().then(prepare).catch(error=>finish(undefined,error));
  });
}

function showInputBox(options = {}, token) {
  const input = new ExtensionQuickInput('input');
  input.managedValidation = true;
  Object.assign(input, {title:options.title, placeholder:options.placeHolder, prompt:options.prompt,
    value:options.value ?? '', valueSelection:options.valueSelection, password:!!options.password, ignoreFocusOut:!!options.ignoreFocusOut});
  let revision = 0, pending;
  const validate = () => {
    const current = ++revision;
    const value = input.value;
    pending = Promise.resolve().then(()=>options.validateInput?.(value)).then(message=>{
      if (revision === current && !input.disposed) input.validationMessage = message || undefined;
    }, error=>{ if (revision === current && !input.disposed) input.validationMessage = String(error?.message ?? error); });
  };
  input.onDidChangeValue(validate);
  return quickInputResult(input,token,validate,async ()=>{
    const current = revision;
    await pending;
    const message = input.validationMessage;
    if (current === revision && !(message && (typeof message === 'string' || message.severity === 3))) return {value:input.value};
  });
}

function showQuickPick(items, options = {}, token) {
  const picker = new ExtensionQuickInput('pick');
  picker.simple = true;
  picker.strings = new WeakSet();
  Object.assign(picker,{title:options.title, placeholder:options.placeHolder, prompt:options.prompt,
    canSelectMany:!!options.canPickMany, matchOnDetail:!!options.matchOnDetail,
    matchOnDescription:!!options.matchOnDescription, ignoreFocusOut:!!options.ignoreFocusOut, busy:true});
  picker.onDidChangeActive(active=>{ if (active.length) options.onDidSelectItem?.(picker.strings.has(active[0]) ? active[0].label : active[0]); });
  return quickInputResult(picker,token,async ()=>{
    const result = await items;
    if (picker.disposed) return;
    // Wrap strings so equal labels still have distinct row IDs.
    picker.items = result.map(item=>{
      if (typeof item !== 'string') return item;
      const row = {label:item};
      picker.strings.add(row);
      return row;
    });
    if (picker.canSelectMany) picker.selectedItems = picker.items.filter(item=>item.picked);
    picker.busy = false;
  },()=>{
    if (picker.busy) return;
    const value = picker.selectedItems.map(item=>picker.strings?.has(item) ? item.label : item);
    if (picker.canSelectMany || value.length) return {value:picker.canSelectMany ? value : value[0]};
  });
}
