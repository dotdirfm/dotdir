// src/start.ts
if (process.env.DOTDIR_SERVICE_PROTOCOL !== "1") {
  throw Error("Incompatible DotDir host service protocol");
}
delete process.env.DOTDIR_SERVICE_PROTOCOL;

// src/vscode_host.mjs
import { AsyncLocalStorage as AsyncLocalStorage3 } from "node:async_hooks";

// src/events.ts
import { AsyncLocalStorage } from "node:async_hooks";
var commandLog = new AsyncLocalStorage();
var Disposable = class _Disposable {
  dispose;
  constructor(dispose) {
    this.dispose = dispose;
  }
  static from(...items) {
    return new _Disposable(() => items.forEach((item) => item.dispose()));
  }
};
var EventEmitter = class {
  listeners = /* @__PURE__ */ new Set();
  event = (listener, receiver, subscriptions) => {
    const owner = commandLog.getStore();
    const callback = (value) => owner === void 0 ? listener.call(receiver, value) : commandLog.run(owner, () => listener.call(receiver, value));
    this.listeners.add(callback);
    const disposable = new Disposable(() => this.listeners.delete(callback));
    subscriptions?.push(disposable);
    return disposable;
  };
  fire(value) {
    for (const listener of this.listeners) {
      try {
        listener(value);
      } catch (error) {
        console.error(error);
      }
    }
  }
  dispose() {
    this.listeners.clear();
  }
};

// src/positions.ts
var Position = class _Position {
  line;
  character;
  constructor(line, character) {
    if (!Number.isSafeInteger(line) || line < 0 || !Number.isSafeInteger(character) || character < 0)
      throw new RangeError("Invalid position");
    this.line = line;
    this.character = character;
  }
  compareTo(other) {
    return Math.sign(this.line - other.line || this.character - other.character);
  }
  isEqual(other) {
    return this.compareTo(other) === 0;
  }
  isBefore(other) {
    return this.compareTo(other) < 0;
  }
  isBeforeOrEqual(other) {
    return this.compareTo(other) <= 0;
  }
  isAfter(other) {
    return this.compareTo(other) > 0;
  }
  isAfterOrEqual(other) {
    return this.compareTo(other) >= 0;
  }
  translate(line = 0, character = 0) {
    if (typeof line === "object") ({ lineDelta: line = 0, characterDelta: character = 0 } = line);
    return new _Position(this.line + line, this.character + character);
  }
  with(line = this.line, character = this.character) {
    if (typeof line === "object") ({ line = this.line, character = this.character } = line);
    return new _Position(line, character);
  }
};
function positions(args) {
  if (args.length === 4) return [new Position(args[0], args[1]), new Position(args[2], args[3])];
  const point = (p) => p instanceof Position ? p : new Position(p.line, p.character);
  return [point(args[0]), point(args[1])];
}
var Range = class _Range {
  start;
  end;
  constructor(...args) {
    const [start, end] = positions(args);
    const ordered = start.isBefore(end);
    this.start = ordered ? start : end;
    this.end = ordered ? end : start;
  }
  get isEmpty() {
    return this.start.isEqual(this.end);
  }
  get isSingleLine() {
    return this.start.line === this.end.line;
  }
  contains(value) {
    return value instanceof _Range ? this.contains(value.start) && this.contains(value.end) : this.start.isBeforeOrEqual(value) && this.end.isAfterOrEqual(value);
  }
};
var Selection = class extends Range {
  anchor;
  active;
  constructor(...args) {
    const [anchor, active] = positions(args);
    super(anchor, active);
    this.anchor = anchor;
    this.active = active;
  }
  get isReversed() {
    return this.active.isBefore(this.anchor);
  }
};

// src/extension_status.ts
function markdown(tip) {
  return typeof tip === "object" && typeof tip?.value === "string";
}
function createStatusService({ owner, isOptional, runAs, execute, disposable, emit }) {
  const statusClicks = /* @__PURE__ */ new Map();
  let nextStatusItem = 0;
  function statusLinkTrust(tip) {
    if (!markdown(tip)) return [];
    if (tip.isTrusted === true) return true;
    const ids = typeof tip.isTrusted === "object" && tip.isTrusted.enabledCommands;
    return Array.isArray(ids) ? ids.filter((id) => typeof id === "string") : [];
  }
  function makeStatusItem2(id, alignment, priority, selector, repositoryRoot) {
    const handle = ++nextStatusItem;
    const extension = owner();
    let revision = 0;
    let visible = selector !== void 0, disposed = false, queued = false;
    const item = {
      id,
      alignment,
      priority,
      selector,
      text: "",
      severity: 0,
      show() {
        visible = true;
        schedule();
      },
      hide() {
        visible = false;
        schedule();
      },
      dispose() {
        if (disposed) return;
        disposed = true;
        statusClicks.delete(handle);
        emit({ kind: "status", handle });
      }
    };
    function schedule() {
      if (queued || disposed) return;
      queued = true;
      queueMicrotask(() => {
        queued = false;
        if (disposed) return;
        const tip = item.tooltip ?? item.detail ?? item.name;
        const value = visible && item.text ? {
          extension,
          optional: isOptional(extension),
          text: String(item.text),
          tooltip: markdown(tip) ? tip.value : String(tip ?? ""),
          revision: ++revision,
          icons: markdown(tip) && tip.supportThemeIcons === true,
          commands: statusLinkTrust(tip),
          markdown: markdown(tip),
          alignment,
          priority,
          repositoryRoot,
          selector: item.selector,
          severity: item.severity,
          busy: !!item.busy,
          clickable: !!item.command
        } : void 0;
        emit({ kind: "status", handle, value });
      });
    }
    statusClicks.set(
      handle,
      (event) => runAs(extension, async () => {
        if (!visible || disposed) return;
        if (event.link != null) {
          const tip = item.tooltip ?? item.detail ?? item.name;
          if (event.revision !== revision || !event.link.startsWith("command:")) return;
          const url = new URL(event.link);
          const id2 = url.pathname;
          const trust = statusLinkTrust(tip);
          if (!/^[A-Za-z0-9_.-]+$/.test(id2) || !(trust === true || trust.includes(id2))) return;
          const args = url.search ? JSON.parse(decodeURIComponent(url.search.slice(1))) : [];
          await execute(id2, ...Array.isArray(args) ? args : [args]);
          return;
        }
        const cmd = item.command;
        if (visible && cmd)
          await (typeof cmd === "string" ? execute(cmd) : execute(cmd.command, ...cmd.arguments ?? []));
      })
    );
    return new Proxy(item, {
      set(obj, key, value) {
        const changed = Reflect.set(obj, key, value);
        schedule();
        return changed;
      }
    });
  }
  function createStatusBarItem2(id, alignment, priority) {
    if (typeof id !== "string") {
      priority = alignment;
      alignment = id;
      id = owner();
    }
    return makeStatusItem2(id, alignment ?? 1, priority ?? 0);
  }
  function createLanguageStatusItem2(id, selector) {
    return makeStatusItem2(id, 2, 0, selector);
  }
  function setStatusBarMessage2(text, timeout) {
    const item = createStatusBarItem2();
    item.text = text;
    item.show();
    if (typeof timeout === "number") {
      const timer = setTimeout(() => item.dispose(), timeout);
      timer.unref();
      return disposable(() => {
        clearTimeout(timer);
        item.dispose();
      });
    }
    if (timeout)
      Promise.resolve(timeout).then(
        () => item.dispose(),
        () => item.dispose()
      );
    return item;
  }
  return {
    createStatusBarItem: createStatusBarItem2,
    createLanguageStatusItem: createLanguageStatusItem2,
    makeStatusItem: makeStatusItem2,
    setStatusBarMessage: setStatusBarMessage2,
    dispatchStatus: (event) => statusClicks.get(event.handle)?.(event)
  };
}

// src/vscode_prompts.ts
import { AsyncLocalStorage as AsyncLocalStorage2 } from "node:async_hooks";
import { posix } from "node:path";

// src/extension_icons.ts
function file(uri) {
  return typeof uri === "string" ? uri : uri?.scheme === "file" ? uri.fsPath : void 0;
}
function quickIcon(icon) {
  if (!icon) return void 0;
  if (typeof icon === "object" && "id" in icon)
    return { name: icon.id, light: void 0, dark: void 0 };
  if (typeof icon === "object" && "light" in icon)
    return { name: void 0, light: file(icon.light), dark: file(icon.dark) };
  return { name: void 0, light: file(icon), dark: file(icon) };
}

// src/vscode_prompts.ts
var visibleQuickInput;
var nextQuickInput = 0;
var backButton = { iconPath: { id: "arrow-left" }, tooltip: "Back" };
var ThemeIcon = class _ThemeIcon {
  id;
  color;
  constructor(id, color) {
    this.id = id;
    this.color = color;
  }
  static File = new _ThemeIcon("file");
  static Folder = new _ThemeIcon("folder");
};
var CancellationTokenSource = class {
  cancelled = new EventEmitter();
  token;
  constructor() {
    this.token = { isCancellationRequested: false, onCancellationRequested: this.cancelled.event };
  }
  cancel() {
    if (this.token.isCancellationRequested) return;
    this.token.isCancellationRequested = true;
    this.cancelled.fire();
  }
  dispose() {
    this.cancelled.dispose();
  }
};
function transmitQuickInput(request) {
  if (languageSession) languageSession.send({ method: "dotdir/prompt", params: request });
  else send({ type: "prompt", request });
}
var ExtensionQuickInput = class {
  kind;
  events;
  state;
  changed;
  keys;
  nextKey;
  id;
  owner;
  receive;
  disposed;
  managedValidation;
  simple;
  strings;
  constructor(kind) {
    this.kind = kind;
    this.events = {};
    for (const name of [
      "DidHide",
      "DidAccept",
      "DidChangeValue",
      "DidTriggerButton",
      ...kind === "pick" ? ["DidChangeActive", "DidChangeSelection", "DidTriggerItemButton"] : []
    ]) {
      const emitter = new EventEmitter();
      this.events[name] = emitter;
      Reflect.set(this, "on" + name, emitter.event);
    }
    this.state = {
      title: void 0,
      step: void 0,
      totalSteps: void 0,
      enabled: true,
      busy: false,
      ignoreFocusOut: false,
      value: "",
      placeholder: void 0,
      prompt: void 0,
      buttons: [],
      ...kind === "pick" ? {
        items: [],
        activeItems: [],
        selectedItems: [],
        canSelectMany: false,
        matchOnDescription: false,
        matchOnDetail: false,
        keepScrollPosition: false
      } : { password: false, valueSelection: void 0, validationMessage: void 0 }
    };
    this.changed = /* @__PURE__ */ new Set();
    this.keys = /* @__PURE__ */ new Map();
    this.nextKey = 0;
    for (const key of Object.keys(this.state)) {
      Object.defineProperty(this, key, {
        get: () => Reflect.get(this.state, key),
        set: (value) => {
          if (this.disposed || Reflect.get(this.state, key) === value) return;
          const previous = Reflect.get(this.state, key);
          Reflect.set(this.state, key, value);
          if (this.id) this.schedule(key);
          if (key === "value") this.events.DidChangeValue.fire(value);
          if (this.id && (key === "activeItems" || key === "selectedItems") && (previous.length !== value.length || value.some((item, i) => previous[i] !== item))) {
            this.events[key === "activeItems" ? "DidChangeActive" : "DidChangeSelection"].fire(
              value
            );
          }
        }
      });
    }
  }
  schedule(key) {
    const id = this.id;
    if (!this.changed.size)
      queueMicrotask(() => {
        if (this.id === id && this.changed.size) this.publish("update");
      });
    this.changed.add(key);
  }
  publish(op) {
    const all = op === "show";
    const fields = all ? Object.keys(this.state) : [...this.changed];
    this.changed.clear();
    const {
      items = [],
      buttons = [],
      activeItems = [],
      selectedItems = [],
      validationMessage,
      ...settings
    } = this.state;
    const key = (item) => {
      if (!this.keys.has(item)) this.keys.set(item, ++this.nextKey);
      return this.keys.get(item);
    };
    const button = (b) => ({
      id: key(b),
      label: b.tooltip || b.iconPath && "id" in b.iconPath && b.iconPath.id || "Action",
      back: b === backButton,
      icon: quickIcon(b.iconPath),
      location: b.location,
      toggled: b.toggle?.checked
    });
    const state = {
      rows: void 0,
      ...settings,
      kind: this.kind,
      buttons: buttons.map(button),
      active: activeItems.map(key),
      selected: selectedItems.map(key),
      validation: typeof validationMessage === "string" ? { message: validationMessage, severity: 3 } : validationMessage
    };
    if (all || fields.includes("items")) {
      this.keys = new Map(
        [...items, ...buttons, ...items.flatMap((item) => item.buttons ?? [])].map((item) => [
          item,
          key(item)
        ])
      );
      state.rows = items.map((item) => ({
        id: key(item),
        label: typeof item === "string" ? item : item.label || posix.basename(item.resourceUri?.path ?? ""),
        resource: item.resourceUri?.path,
        description: item.description || item.resourceUri && posix.dirname(item.resourceUri.path),
        detail: item.detail,
        alwaysShow: item.alwaysShow,
        separator: item.kind === -1,
        icon: quickIcon(item.iconPath),
        buttons: (this.simple ? [] : item.buttons ?? []).map(button)
      }));
    }
    transmitQuickInput({
      id: this.id,
      op,
      command: this.owner?.command,
      activating: !!this.owner?.activating,
      fields,
      state
    });
  }
  show() {
    if (this.disposed || this.id) return;
    const previous = visibleQuickInput;
    this.id = ++nextQuickInput;
    this.owner = messageContext.getStore();
    this.receive = AsyncLocalStorage2.bind((event) => this.handle(event));
    visibleQuickInput = this;
    previous?.hide();
    if (visibleQuickInput === this) this.publish("show");
  }
  hide() {
    if (!this.id) return;
    transmitQuickInput({ id: this.id, op: "hide" });
    this.id = void 0;
    if (visibleQuickInput === this) visibleQuickInput = void 0;
    this.changed.clear();
    this.events.DidHide.fire(void 0);
  }
  dispose() {
    if (this.disposed) return;
    this.disposed = true;
    this.hide();
    Object.values(this.events).forEach((event) => event.dispose());
    this.keys.clear();
  }
  handle(event) {
    if (event.id !== this.id) return;
    if (event.kind === "hide") {
      this.hide();
      return;
    }
    if (!this.enabled) return;
    const byId = (list, id) => list.find((item) => this.keys.get(item) === id);
    const items = this.items ?? [];
    switch (event.kind) {
      case "value":
        if (this.value !== event.value) {
          this.state.value = event.value;
          this.events.DidChangeValue.fire(this.value);
        }
        break;
      case "active":
      case "selection": {
        const active = event.kind === "active";
        const name = active ? "activeItems" : "selectedItems";
        const value = event.ids.map((id) => byId(items, id)).filter((item) => item !== void 0);
        if (value.length !== this[name].length || value.some((v, i) => v !== this[name][i])) {
          this.state[name] = value;
          this.events[active ? "DidChangeActive" : "DidChangeSelection"].fire(value);
        }
        break;
      }
      case "accept":
        if (!this.managedValidation && this.validationMessage && (typeof this.validationMessage === "string" || this.validationMessage.severity === 3))
          return;
        this.events.DidAccept.fire(void 0);
        break;
      case "button": {
        const item = byId(items, event.item);
        const b = byId(item?.buttons ?? this.buttons, event.button);
        if (b) {
          if (b.toggle) {
            b.toggle.checked = !b.toggle.checked;
            this.schedule(item === void 0 ? "buttons" : "items");
          }
          if (item === void 0) this.events.DidTriggerButton.fire(b);
          else this.events.DidTriggerItemButton.fire({ item, button: b });
        }
        break;
      }
    }
  }
};
function quickInputResult(input, token, prepare, accept) {
  if (token?.isCancellationRequested) {
    input.dispose();
    return Promise.resolve(void 0);
  }
  return new Promise((resolve5, reject) => {
    let done = false;
    const finish = (value, error) => {
      if (done) return;
      done = true;
      subscription?.dispose();
      input.dispose();
      if (error) reject(error);
      else resolve5(value);
    };
    let subscription;
    subscription = token?.onCancellationRequested(() => finish(void 0));
    input.onDidHide(() => finish(void 0));
    input.onDidAccept(
      () => Promise.resolve(accept()).then(
        (result) => {
          if (result) finish(result.value);
        },
        (error) => finish(void 0, error)
      )
    );
    input.show();
    Promise.resolve().then(prepare).catch((error) => finish(void 0, error));
  });
}
function showInputBox(options = {}, token) {
  const input = new ExtensionQuickInput("input");
  input.managedValidation = true;
  Object.assign(input, {
    title: options.title,
    placeholder: options.placeHolder,
    prompt: options.prompt,
    value: options.value ?? "",
    valueSelection: options.valueSelection,
    password: !!options.password,
    ignoreFocusOut: !!options.ignoreFocusOut
  });
  let revision = 0, pending;
  const validate = () => {
    const current2 = ++revision;
    const value = input.value;
    pending = Promise.resolve().then(() => options.validateInput?.(value)).then(
      (message) => {
        if (revision === current2 && !input.disposed)
          input.validationMessage = message || void 0;
      },
      (error) => {
        if (revision === current2 && !input.disposed)
          input.validationMessage = String(error?.message ?? error);
      }
    );
  };
  input.onDidChangeValue(validate);
  return quickInputResult(input, token, validate, async () => {
    const current2 = revision;
    await pending;
    const message = input.validationMessage;
    if (current2 === revision && !(message && (typeof message === "string" || message.severity === 3)))
      return { value: input.value };
  });
}
function showQuickPick(items, options = {}, token) {
  const picker = new ExtensionQuickInput("pick");
  picker.simple = true;
  const strings = picker.strings = /* @__PURE__ */ new WeakSet();
  Object.assign(picker, {
    title: options.title,
    placeholder: options.placeHolder,
    prompt: options.prompt,
    canSelectMany: !!options.canPickMany,
    matchOnDetail: !!options.matchOnDetail,
    matchOnDescription: !!options.matchOnDescription,
    ignoreFocusOut: !!options.ignoreFocusOut,
    busy: true
  });
  picker.onDidChangeActive((active) => {
    if (active.length)
      options.onDidSelectItem?.(strings.has(active[0]) ? active[0].label : active[0]);
  });
  return quickInputResult(
    picker,
    token,
    async () => {
      const result = await items;
      if (picker.disposed) return;
      picker.items = result.map((item) => {
        if (typeof item !== "string") return item;
        const row = { label: item };
        strings.add(row);
        return row;
      });
      if (picker.canSelectMany) picker.selectedItems = picker.items.filter((item) => item.picked);
      picker.busy = false;
    },
    () => {
      if (picker.busy) return;
      const value = picker.selectedItems.map(
        (item) => picker.strings?.has(item) ? item.label : item
      );
      if (picker.canSelectMany || value.length)
        return { value: picker.canSelectMany ? value : value[0] };
    }
  );
}

// src/provider_commands.mjs
function documentScore(selector, document) {
  if (Array.isArray(selector)) return selector.reduce((best, item) => Math.max(best, documentScore(item, document)), 0);
  if (typeof selector === "string") return selector === document.languageId ? 10 : selector === "*" ? 5 : 0;
  if (!selector) return 0;
  let score = 0;
  for (const [filter, actual] of [[selector.language, document.languageId], [selector.scheme, document.uri.scheme]]) {
    if (!filter) continue;
    if (filter !== "*" && filter !== actual) return 0;
    score = Math.max(score, filter === "*" ? 5 : 10);
  }
  if (selector.pattern) return pathMatches(selector.pattern, document.uri.fsPath) ? 10 : 0;
  return score;
}
var providerCommands = Object.fromEntries([
  ["Hover", "hover"],
  ["Definition", "definition"],
  ["Reference", "references"],
  ["CompletionItem", "completions"],
  ["CodeAction", "codeActions"],
  ["InlayHint", "inlayHints"],
  ["SignatureHelp", "signatureHelp"],
  ["DocumentSymbol", "symbols"],
  ["WorkspaceSymbol", "workspaceSymbols"],
  ["Implementation", "implementation"],
  ["Declaration", "declaration"],
  ["TypeDefinition", "typeDefinition"],
  ["FormatDocument", "format"],
  ["FormatRange", "formatRange"]
].map(([name, method]) => ["vscode.execute" + name + "Provider", method]));
function emptyProviderResult(id) {
  if (providerCommands[id] === "completions") return new api.CompletionList();
  if (providerCommands[id] === "signatureHelp") return void 0;
  return [];
}
async function runProviderCommand(id, args) {
  const [uri, position, option, resolveCount] = args;
  const session = languageSession;
  const method = providerCommands[id];
  const document = uri instanceof Uri && session.documents.get(uri.toString());
  if (!document && method !== "workspaceSymbols") return emptyProviderResult(id);
  const cancellation = new CancellationTokenSource();
  const token = cancellation.token;
  try {
    if (method === "symbols" || method === "workspaceSymbols") {
      const groups = await session.symbols(document ? uri : void 0, document ? void 0 : uri, token);
      return groups.flatMap((group) => group.symbols);
    }
    if (method === "inlayHints") return await session.inlayHints(uri, position, token);
    if (method === "signatureHelp") return await session.signatureHelp(uri, position, token, { triggerKind: option ? 2 : 1, triggerCharacter: option, isRetrigger: false });
    if (method === "format" || method === "formatRange") return await session.formatDocument(uri, method === "formatRange" ? position : void 0, method === "formatRange" ? option : position, token);
    if (method === "implementation" || method === "declaration" || method === "typeDefinition") return await session.navigationTargets("textDocument/" + method, uri, position, token);
    if (method === "codeActions") {
      const only = typeof option === "string" ? new api.CodeActionKind(option) : option;
      const entries = await session.collectCodeActions(document, position, token, only);
      return await Promise.all(entries.map(async ({ action, provider }, index) => index < resolveCount && provider.resolveCodeAction && typeof action.command !== "string" ? await provider.resolveCodeAction(action, token) ?? action : action));
    }
    const [kind, provide] = method === "references" ? ["Reference", "provideReferences"] : providerKinds.get("textDocument/" + (method === "completions" ? "completion" : method));
    const results = [];
    let incomplete = false;
    for (const entry of session.providers.get(kind) ?? []) {
      if (!documentMatches(entry.selector, document)) continue;
      const p = entry.provider;
      if (method === "completions") {
        const batch = await p[provide](document, position, token, { triggerKind: option ? 1 : 0, triggerCharacter: option });
        incomplete ||= !!batch?.isIncomplete;
        for (const item of batch?.items ?? batch ?? []) {
          results.push(results.length < resolveCount && p.resolveCompletionItem ? await p.resolveCompletionItem(item, token) ?? item : item);
        }
      } else {
        const result = method === "references" ? await p[provide](document, position, { includeDeclaration: true }, token) : await p[provide](document, position, token);
        if (result) results.push(...Array.isArray(result) ? result : [result]);
      }
    }
    return method === "completions" ? new api.CompletionList(results, incomplete) : results;
  } finally {
    cancellation.dispose();
  }
}

// src/vscode_language.mjs
import { basename as basename2, posix as posix2 } from "node:path";

// src/extension_custom.mjs
import { basename, resolve } from "node:path";
import { createHash } from "node:crypto";

// src/extension_webviews.mjs
import { randomUUID as panelUUID } from "node:crypto";
function createWebviewService({
  childProcess: childProcess2,
  createInterface: createInterface3,
  EventEmitter: EventEmitter2,
  commandLog: commandLog2,
  extensions: extensions2,
  ownerId,
  getApi,
  Uri: Uri2,
  windowEvent: windowEvent2,
  Disposable: Disposable2,
  CancellationTokenSource: CancellationTokenSource2,
  registerOwnedProvider: registerOwnedProvider2,
  quickIcon: quickIcon2
}) {
  const webviewPanels2 = /* @__PURE__ */ new Map();
  async function restorePanel2(data, activate) {
    const { extension, viewType, title, column, state, restore } = data;
    let panel;
    try {
      await activate();
      const entry = webviewSerializers2.get(viewType);
      if (!entry || entry.owner !== extension) throw Error("No matching serializer");
      await commandLog2.run(extension, async () => {
        panel = createWebviewPanel2(viewType, title, column, {}, data);
        await entry.provider.deserializeWebviewPanel(panel, state);
      });
    } catch {
      windowEvent2({ kind: "webview", host: restore, action: "restoreFailed" });
      panel?.dispose();
    }
  }
  const webviewSerializers2 = /* @__PURE__ */ new Map();
  const serializerListeners = /* @__PURE__ */ new Set();
  function registerWebviewPanelSerializer2(viewType, serializer) {
    const registration = registerOwnedProvider2(webviewSerializers2, viewType, serializer, "Webview serializer");
    for (const notify of serializerListeners) notify();
    return new Disposable2(() => {
      registration.dispose();
      for (const notify of serializerListeners) notify();
    });
  }
  function createWebviewPanel2(viewType, title, column, options = {}, restoration) {
    const custom = options.dotdirCustom;
    const owner = ownerId();
    const root = extensions2.get(owner)?.metadata.extensionUri;
    const host = panelUUID().replaceAll("-", "");
    const origin = process.platform === "win32" ? "http://dotdir." + host : "dotdir://" + host;
    const messages = new EventEmitter2(), changed = new EventEmitter2(), closed = new EventEmitter2();
    let savedState = restoration?.state;
    let iconPath;
    let embedded = true;
    let launched = false, visible = true;
    let html = "", child, disposed = false, ready = false, active = false, queue = [], viewColumn = column?.viewColumn ?? column;
    const sendToTab = (action, data = {}) => windowEvent2({ kind: "webview", host, action, ...data });
    const write = (data) => {
      if (embedded) {
        const { kind, ...body } = data;
        if (launched) sendToTab(kind, body);
      } else if (child?.stdin.writable) child.stdin.write(JSON.stringify(data) + "\n");
    };
    const updateSerializer = () => {
      if (embedded && launched && !disposed && owner)
        sendToTab("serializer", { owner, serializable: webviewSerializers2.get(viewType)?.owner === owner, value: savedState });
    };
    serializerListeners.add(updateSerializer);
    function launch() {
      if (disposed || launched) return;
      launched = true;
      const roots = options.localResourceRoots ?? [
        root,
        ...getApi().workspace.isTrusted ? (getApi().workspace.workspaceFolders ?? []).map((f) => f.uri) : []
      ];
      const config = {
        host,
        savedState,
        custom: !!custom,
        title,
        html,
        scripts: !!options.enableScripts,
        roots: roots.filter((r) => r?.scheme === "file").map((r) => r.fsPath)
      };
      if (embedded) {
        sendToTab("open", { owner, restore: restoration?.restore, serializable: webviewSerializers2.get(viewType)?.owner === owner && !!owner, config, icon: quickIcon2(iconPath), viewType, column: viewColumn, customHandle: custom });
        return;
      }
      const processHandle = child = childProcess2.spawn(
        process.env.DOTDIR_WEBVIEW_EXE,
        ["--extension-webview"],
        { stdio: ["pipe", "pipe", "ignore"], windowsHide: true }
      );
      processHandle.stdin.on("error", () => {
      });
      function exit(failed) {
        if (child !== processHandle || disposed) return;
        if (failed) getApi().window.showErrorMessage("Could not open webview: " + title);
        panel.dispose();
      }
      processHandle.once("error", () => exit(true));
      processHandle.once("exit", (code) => exit(code !== 0));
      createInterface3({ input: processHandle.stdout }).on("line", (line) => {
        if (disposed || child !== processHandle) return;
        let event;
        try {
          event = JSON.parse(line);
        } catch {
          return;
        }
        receive(event);
      });
      write(config);
    }
    function receive(event) {
      if (disposed) return;
      if (event.event === "saveState" && options.enableScripts) {
        savedState = event.value;
        if (embedded) sendToTab("saveState", { value: savedState });
        return;
      }
      if (event.event === "closed") {
        panel.dispose();
        return;
      }
      if (event.event === "fallback") {
        embedded = false;
        launched = false;
        launch();
        return;
      }
      if (event.event === "state") {
        if (active !== event.active || visible !== event.visible || viewColumn !== event.column) {
          active = event.active;
          visible = event.visible;
          viewColumn = event.column;
          changed.fire({ webviewPanel: panel });
        }
        return;
      }
      if (event.event === "requestClose") panel.requestClose?.();
      if (event.event === "ready") {
        ready = true;
        for (const item of queue) write(item);
        queue = [];
      }
      if (event.event === "message" && options.enableScripts) messages.fire(event.value);
      if (event.event === "focus" && active !== event.active) {
        active = event.active;
        changed.fire({ webviewPanel: panel });
      }
    }
    const webview = {
      cspSource: origin,
      get options() {
        return options;
      },
      set options(value) {
        options = value;
        if (launched) {
          child?.stdin.end();
          launched = false;
          child = void 0;
          ready = false;
          launch();
        }
      },
      get html() {
        return html;
      },
      set html(value) {
        html = value;
        if (launched) {
          ready = false;
          write({ kind: "html", value });
        }
      },
      asWebviewUri(uri) {
        if (uri.scheme !== "file") return uri;
        const url = new URL(uri.toString());
        return Uri2.parse(origin + "/resource" + url.pathname + url.search + url.hash);
      },
      onDidReceiveMessage: messages.event,
      async postMessage(value) {
        if (disposed || !options.enableScripts) return false;
        const item = { kind: "post", value: JSON.parse(JSON.stringify(value)) };
        if (ready) write(item);
        else queue.push(item);
        return true;
      }
    };
    const panel = {
      viewType,
      webview,
      options,
      get iconPath() {
        return iconPath;
      },
      set iconPath(value) {
        if (disposed) return;
        iconPath = value;
        if (embedded && launched) sendToTab("icon", { value: quickIcon2(value) });
      },
      get title() {
        return title;
      },
      set title(value) {
        title = value;
        write({ kind: "title", value });
      },
      get visible() {
        return visible && !disposed;
      },
      get active() {
        return active;
      },
      get viewColumn() {
        return viewColumn;
      },
      onDidDispose: closed.event,
      onDidChangeViewState: changed.event,
      reveal(column2, preserveFocus) {
        if (disposed) return;
        if (!embedded) viewColumn = column2 ?? viewColumn;
        launch();
        write({ kind: "reveal", preserveFocus });
      },
      dispose() {
        if (disposed) return;
        disposed = true;
        active = false;
        queue = [];
        serializerListeners.delete(updateSerializer);
        webviewPanels2.delete(host);
        if (embedded && launched) sendToTab("dispose");
        child?.stdin.end();
        closed.fire();
        closed.dispose();
        messages.dispose();
        changed.dispose();
      }
    };
    webviewPanels2.set(host, (event) => commandLog2.run(owner, () => receive(event)));
    queueMicrotask(launch);
    return panel;
  }
  function registerWebviewViewProvider2(id, provider) {
    const owner = extensions2.get(ownerId());
    const views = Object.values(owner.metadata.packageJSON.contributes?.views ?? {}).flat();
    const title = views.find((view) => view.id === id)?.name ?? id;
    let panel;
    const focus = getApi().commands.registerCommand(id + ".focus", async (options) => {
      if (panel) return panel.reveal(void 0, options?.preserveFocus);
      const current2 = panel = createWebviewPanel2(id, title, { viewColumn: -1 }, {});
      const visibility = new EventEmitter2();
      const source = new CancellationTokenSource2();
      let visible = current2.visible;
      current2.onDidChangeViewState(() => {
        if (visible === current2.visible) return;
        visible = current2.visible;
        visibility.fire();
      });
      current2.onDidDispose(() => {
        if (panel === current2) panel = void 0;
        source.cancel();
        source.dispose();
        visibility.dispose();
      });
      const view = {
        viewType: id,
        webview: current2.webview,
        get title() {
          return current2.title;
        },
        set title(value) {
          current2.title = value ?? title;
        },
        get visible() {
          return current2.visible;
        },
        onDidChangeVisibility: visibility.event,
        onDidDispose: current2.onDidDispose,
        show: (preserve) => current2.reveal(void 0, preserve)
      };
      try {
        await provider.resolveWebviewView(view, { state: void 0 }, source.token);
      } catch (error) {
        current2.dispose();
        throw error;
      }
    });
    return new Disposable2(() => {
      focus.dispose();
      panel?.dispose();
    });
  }
  return {
    webviewPanels: webviewPanels2,
    webviewSerializers: webviewSerializers2,
    restorePanel: restorePanel2,
    createWebviewPanel: createWebviewPanel2,
    registerWebviewPanelSerializer: registerWebviewPanelSerializer2,
    registerWebviewViewProvider: registerWebviewViewProvider2
  };
}

// src/extension_custom.mjs
var customProviders = /* @__PURE__ */ new Map();
var customViews = /* @__PURE__ */ new Map();
var customDocuments = /* @__PURE__ */ new Map();
var nextCustomView = 0;
var customChanges = new EventEmitter();
var customSaves = new EventEmitter();
function registerCustomEditorProvider(type, provider, options = {}) {
  if (customProviders.has(type)) throw Error("Duplicate custom editor " + type);
  const owner = commandLog.getStore(), entry = { owner, provider, options };
  const subscription = provider.onDidChangeCustomDocument?.((event) => {
    for (const promise of customDocuments.values())
      void promise.then(
        (doc) => {
          if (doc.entry !== entry || doc.document !== event.document) return;
          const before = doc.version;
          doc.version = ++doc.serial;
          doc.redo = [];
          if (event.undo && event.redo) doc.undo.push({ event, before, after: doc.version });
          else doc.undo = [];
          publishCustom(doc);
          if (provider.backupCustomDocument) queueCustom(doc, () => backupCustom(doc)).catch(customError);
        },
        () => {
        }
      );
  });
  customProviders.set(type, entry);
  languageSession?.publishCommands();
  return new Disposable(() => {
    if (customProviders.get(type) !== entry) return;
    customProviders.delete(type);
    subscription?.dispose();
    languageSession?.publishCommands();
  });
}
function customError(e) {
  return api.window.showErrorMessage(String(e?.message ?? e));
}
function queueCustom(doc, fn) {
  const next = doc.pending.then(() => commandLog.run(doc.entry.owner, fn));
  doc.pending = next.catch(() => {
  });
  return next;
}
function dirtyCustom(doc) {
  return doc.text ? doc.document.isDirty : doc.version !== doc.saved;
}
function publishCustom(doc) {
  for (const view of doc.views)
    windowEvent({ kind: "custom", action: "update", handle: view.handle, dirty: dirtyCustom(doc) });
}
async function clearBackup(doc) {
  const old = doc.backup;
  await doc.storage.update(doc.backupKey, void 0);
  doc.backup = void 0;
  await old?.delete();
}
async function backupCustom(doc) {
  if (!dirtyCustom(doc)) return clearBackup(doc);
  const dir = resolve(doc.directory, "custom-backups");
  await localFiles.mkdir(dir, { recursive: true });
  const destination = Uri.file(resolve(dir, panelUUID()));
  const backup = await doc.entry.provider.backupCustomDocument(doc.document, { destination }, doc.token);
  const old = doc.backup;
  await doc.storage.update(doc.backupKey, backup.id);
  doc.backup = backup;
  if (old?.id !== backup.id) await old?.delete();
}
async function loadCustom(entry, type, uri, key) {
  const { provider, owner } = entry;
  const context = extensions.get(owner).customContext;
  const storage = context.globalState, backupKey = "dotdir.backup." + key;
  const text = !!provider.resolveCustomTextEditor;
  const backupId = text ? void 0 : storage.get(backupKey);
  const source = new CancellationTokenSource();
  const document = text ? await managedOpenTextDocument(uri) : await provider.openCustomDocument(uri, { backupId }, source.token);
  return {
    entry,
    type,
    uri,
    key,
    text,
    document,
    storage,
    backupKey,
    directory: context.globalStorageUri?.fsPath ?? resolve(
      commandConfiguration.stateDatabase,
      "..",
      "custom",
      createHash("sha256").update(owner).digest("hex")
    ),
    source,
    token: source.token,
    views: /* @__PURE__ */ new Set(),
    pending: Promise.resolve(),
    undo: [],
    redo: [],
    version: 0,
    serial: 0,
    saved: backupId ? -1 : 0
  };
}
async function openCustom(type, uri, options = {}) {
  if (!customProviders.has(type)) {
    const owner = [...extensions.values()].find(
      (record) => record.metadata.packageJSON.contributes?.customEditors?.some((editor) => editor.viewType === type)
    );
    if (owner) await activatePackage(owner, extensions.get(commandLog.getStore()));
  }
  const entry = customProviders.get(type);
  if (!entry) throw Error("Custom editor unavailable: " + type);
  if (commandLog.getStore() !== entry.owner)
    return commandLog.run(entry.owner, () => openCustom(type, uri, options));
  const key = JSON.stringify([type, uri.toString()]);
  if (!customDocuments.has(key))
    customDocuments.set(
      key,
      loadCustom(entry, type, uri, key).catch((e) => {
        customDocuments.delete(key);
        throw e;
      })
    );
  const doc = await customDocuments.get(key);
  const column = typeof options === "number" ? options : options.viewColumn ?? 1;
  const existing = [...doc.views].find(
    (v) => !doc.text && !entry.options.supportsMultipleEditorsPerDocument || !options.newView && v.column === column
  );
  if (existing) {
    windowEvent({
      kind: "custom",
      action: "reveal",
      handle: existing.handle,
      pin: options.preview === false,
      oppositeSource: options.oppositeSource
    });
    existing.panel.reveal();
    return;
  }
  if (doc.text)
    await managedShowTextDocument(doc.document, { viewColumn: column, preview: false, preserveFocus: true });
  const handle = ++nextCustomView;
  const panel = commandLog.run(
    entry.owner,
    () => createWebviewPanel(type, basename(uri.fsPath), column, {
      ...entry.options.webviewOptions,
      dotdirCustom: handle
    })
  );
  const view = { doc, panel, handle, column };
  customViews.set(handle, view);
  doc.views.add(view);
  panel.requestClose = () => customAction(handle, "close");
  panel.onDidDispose(() => {
    customViews.delete(handle);
    doc.views.delete(view);
    windowEvent({ kind: "custom", action: "closed", handle });
    if (!doc.views.size)
      void queueCustom(doc, async () => {
        if (doc.views.size) return;
        customDocuments.delete(key);
        doc.source.cancel();
        doc.source.dispose();
        if (!doc.text) doc.document.dispose();
      }).catch(customError);
  });
  try {
    const provider = entry.provider;
    const initialDirty = dirtyCustom(doc);
    if (customViews.has(handle))
      windowEvent({
        kind: "custom",
        action: "open",
        viewType: type,
        handle,
        path: uri.fsPath,
        column,
        preview: options.preview !== false,
        oppositeSource: options.oppositeSource,
        dirty: initialDirty,
        text: doc.text,
        editable: doc.text || !!provider.saveCustomDocument,
        backup: !!provider.backupCustomDocument,
        multiple: doc.text || !!entry.options.supportsMultipleEditorsPerDocument
      });
    await (doc.text ? provider.resolveCustomTextEditor : provider.resolveCustomEditor).call(
      provider,
      doc.document,
      panel,
      doc.token
    );
    if (dirtyCustom(doc) !== initialDirty) publishCustom(doc);
  } catch (e) {
    panel.dispose();
    throw e;
  }
}
async function customAction(handle, action) {
  const view = customViews.get(handle);
  if (!view) return;
  const { doc, panel, column } = view;
  const {
    entry: { provider },
    document,
    token
  } = doc;
  if (action === "show") {
    panel.reveal();
    return;
  }
  if (action === "another") {
    await openCustom(doc.type, doc.uri, {
      viewColumn: column === 1 ? 2 : 1,
      preview: false,
      newView: true
    }).catch(customError);
    return;
  }
  return queueCustom(doc, async () => {
    if (!doc.views.has(view)) return;
    if (action === "close" || action === "detach") {
      if (!doc.text && doc.views.size === 1 && dirtyCustom(doc)) {
        const answer = await api.window.showWarningMessage(
          "Save changes to " + panel.title + " before closing?",
          "Save",
          "Discard",
          "Cancel"
        );
        if (answer === "Save") {
          await save();
          if (dirtyCustom(doc)) return;
        } else if (answer === "Discard") await clearBackup(doc);
        else return;
      }
      panel.dispose();
      return;
    }
    async function save() {
      if (doc.text) {
        if (!await document.save()) throw Error("The text document was not saved.");
        return;
      }
      const version = doc.version;
      await provider.saveCustomDocument(document, token);
      doc.saved = version;
      if (!dirtyCustom(doc)) await clearBackup(doc);
    }
    if (action === "save") await save();
    else if (action === "saveAs") {
      const target = await api.window.showSaveDialog({ defaultUri: doc.uri });
      if (!target) return;
      await provider.saveCustomDocumentAs(document, target, token);
    } else if (action === "backup") await backupCustom(doc);
    else if (action === "revert") {
      if (await api.window.showWarningMessage(
        "Discard changes to " + panel.title + "?",
        "Revert",
        "Cancel"
      ) !== "Revert")
        return;
      await provider.revertCustomDocument(document, token);
      doc.undo = [];
      doc.redo = [];
      doc.version = doc.saved;
      await clearBackup(doc);
    } else if (action === "undo" || action === "redo") {
      const undo = action === "undo", from = undo ? doc.undo : doc.redo, to = undo ? doc.redo : doc.undo;
      const edit = from.at(-1);
      if (!edit) return;
      await edit.event[action]();
      from.pop();
      to.push(edit);
      doc.version = undo ? edit.before : edit.after;
      if (provider.backupCustomDocument) await backupCustom(doc);
    }
    publishCustom(doc);
  }).catch(customError);
}
async function applyCustomText(edit) {
  if (edit.size !== 1 || edit.operations.some((op) => !op.text)) return false;
  const [[uri, edits]] = edit.entries();
  const doc = [...customViews.values()].find(
    (v) => v.doc.text && v.doc.uri.toString() === uri.toString()
  )?.doc;
  if (!doc) return false;
  const updated = await windowRequest({
    kind: "document",
    action: "edit",
    uri: uri.toString(),
    revision: documentRevisions.get(doc.document),
    edits: collectEditorEdits(doc.document, (builder) => {
      for (const edit2 of edits) builder.replace(edit2.range, edit2.newText);
    })
  });
  if (updated) documentFromSnapshot(updated, doc.document);
  return !!updated;
}

// src/extension_transfers.mjs
var DataTransferItem = class {
  constructor(value) {
    this.value = value;
  }
  async asString() {
    return typeof this.value === "string" ? this.value : JSON.stringify(this.value);
  }
  asFile() {
    return void 0;
  }
};
var DataTransfer = class {
  #entries = [];
  get size() {
    return this.#entries.length;
  }
  get(mime) {
    return this.#entries.find(([key]) => key === mime.toLowerCase())?.[1];
  }
  set(mime, item) {
    const key = mime.toLowerCase();
    this.#entries = this.#entries.filter(([k]) => k !== key);
    this.add(key, item);
  }
  add(mime, item) {
    this.#entries.push([mime.toLowerCase(), item]);
  }
  forEach(fn, self) {
    for (const [key, item] of this) fn.call(self, item, key, this);
  }
  [Symbol.iterator]() {
    return this.#entries[Symbol.iterator]();
  }
};
var DocumentDropOrPasteEditKind = class _DocumentDropOrPasteEditKind {
  constructor(value) {
    this.value = value;
  }
  append(...parts) {
    return new _DocumentDropOrPasteEditKind([this.value, ...parts].filter(Boolean).join("."));
  }
  contains(other) {
    return !this.value || this.value === other.value || other.value.startsWith(this.value + ".");
  }
  intersects(other) {
    return this.contains(other) || other.contains(this);
  }
  static Empty = new _DocumentDropOrPasteEditKind("");
  static Text = new _DocumentDropOrPasteEditKind("text");
  static TextUpdateImports = new _DocumentDropOrPasteEditKind("text.updateImports");
};
var DocumentDropEdit = class {
  constructor(insertText, title, kind) {
    Object.assign(this, { insertText, title, kind });
  }
};
var DocumentPasteEdit = class extends DocumentDropEdit {
};
var transferTypes = { DataTransfer, DataTransferItem, DocumentDropEdit, DocumentPasteEdit, DocumentDropOrPasteEditKind, DocumentPasteTriggerKind: { Automatic: 0, PasteAs: 1 } };
var transferProviders = /* @__PURE__ */ new Set();
var transferJobs = /* @__PURE__ */ new Map();
var transferClipboard;
var transferPublished = "";
function publishTransfers() {
  if (!transferProviders.size && !transferPublished) return;
  const docs = (liveEditors?.visible ?? []).map(({ document }) => ({
    uri: document.uri.toString(),
    modes: [...transferProviders].filter((p) => documentScore(p.selector, document) > 0).map((p) => p.mode)
  }));
  const key = JSON.stringify(docs);
  if (key !== transferPublished) {
    transferPublished = key;
    windowEvent({ kind: "transferProviders", docs });
  }
}
function registerTransfer(mode, selector, provider, metadata = {}) {
  const p = { mode, selector, provider, metadata, owner: commandLog.getStore() };
  transferProviders.add(p);
  publishTransfers();
  return new Disposable(() => {
    transferProviders.delete(p);
    publishTransfers();
  });
}
var transferLanguages = {
  registerDocumentPasteEditProvider: (...args) => registerTransfer("paste", ...args),
  registerDocumentDropEditProvider: (...args) => registerTransfer("drop", ...args)
};
function acceptsTransfer(types, data) {
  return !types || types.some((type) => {
    type = type.toLowerCase();
    return [...data].some(([mime, item]) => type === "*/*" || type === mime || type === "files" && item.asFile() || type.endsWith("/*") && mime.startsWith(type.slice(0, -1)));
  });
}
function transferData(text, paths) {
  const data = new DataTransfer();
  data.set("text/plain", new DataTransferItem(text));
  if (paths?.length) {
    const uris = paths.map((path) => Uri.file(path));
    data.set("text/uri-list", new DataTransferItem(uris.map((u) => u.toString()).join("\r\n")));
    for (const uri of uris) {
      const name = uri.path.split("/").pop();
      const mime = { png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", svg: "image/svg+xml", txt: "text/plain", json: "application/json" }[name.split(".").pop().toLowerCase()] ?? "application/octet-stream";
      const file2 = { name, uri, data: async () => api.workspace.fs.readFile(uri) };
      const item = new DataTransferItem(uri.toString());
      item.asFile = () => file2;
      data.add(mime, item);
    }
  }
  return data;
}
async function receiveTransfer(e) {
  const { id, mode } = e;
  const existing = transferJobs.get(id);
  if (mode === "cancel") {
    existing?.source.cancel();
    existing?.source.dispose();
    transferJobs.delete(id);
    return;
  }
  if (mode === "resolve") {
    if (!existing) return;
    const { source: source2, ranges: ranges2, document: document2, offers: offers2, baseline, docs: docs2 } = existing;
    try {
      const { p, edit } = offers2[e.index];
      const resolve5 = p.mode === "paste" ? p.provider.resolveDocumentPasteEdit : p.provider.resolveDocumentDropEdit;
      const resolved = await commandLog.run(p.owner, () => resolve5?.call(p.provider, edit, source2.token)) ?? edit;
      const changes = new WorkspaceEdit();
      if (resolved.additionalEdit?.operations.some((op) => !op.text)) throw Error("File operations in transfer edits are unavailable");
      for (const [uri, edits] of resolved.additionalEdit?.entries() ?? []) changes.set(uri, edits);
      for (const range of ranges2) {
        const text = resolved.insertText;
        if (typeof text === "string") changes.replace(document2.uri, range, text);
        else changes.set(document2.uri, [{ range, snippet: text }]);
      }
      const files = await workspaceFiles(changes, docs2, baseline);
      if (!source2.token.isCancellationRequested) windowEvent({ kind: "transferResult", id, files });
    } catch (error) {
      if (!source2.token.isCancellationRequested) windowEvent({ kind: "transferResult", id, error: String(error.message ?? error) });
    }
    return;
  }
  const document = liveEditors?.visible.find((x) => x.document.uri.toString() === e.uri)?.document;
  const providers = [...transferProviders].filter((p) => document && p.mode === (mode === "copy" ? "paste" : mode) && documentScore(p.selector, document) > 0);
  const ranges = e.ranges.map((r) => new Range(asPoint(r.start), asPoint(r.end)));
  const data = transferData(e.text, e.paths);
  const source = new CancellationTokenSource(), token = source.token;
  if (mode === "copy") {
    transferClipboard?.source.cancel();
    const ready = (async () => {
      for (const p of providers) {
        try {
          await commandLog.run(p.owner, () => p.provider.prepareDocumentPaste?.(document, ranges, data, token));
        } catch (error) {
          console.warn(error.message);
        }
      }
      return data;
    })();
    transferClipboard = { id, source, ready };
    return;
  }
  const docs = new Map(knownTextDocuments(languageSession?.documents.values() ?? []).map((d) => [d.uri.toString(), d]));
  if (document) docs.set(e.uri, document);
  const offers = [];
  transferJobs.set(id, { source, ranges, document, offers, docs, baseline: workspaceBaseline(docs) });
  if (mode === "paste" && e.copy && transferClipboard?.id === e.copy) {
    for (const [key, item] of await transferClipboard.ready) data.set(key, item);
  }
  for (const p of providers) {
    if (token.isCancellationRequested) return;
    if (!acceptsTransfer(mode === "paste" ? p.metadata.pasteMimeTypes : p.metadata.dropMimeTypes, data)) continue;
    try {
      const result = await commandLog.run(p.owner, () => mode === "paste" ? p.provider.provideDocumentPasteEdits(document, ranges, data, { only: void 0, triggerKind: 0 }, token) : p.provider.provideDocumentDropEdits(document, ranges[0].start, data, token));
      for (const edit of [].concat(result ?? [])) offers.push({ p, edit });
    } catch (error) {
      console.warn(error.message);
    }
  }
  if (!token.isCancellationRequested) windowEvent({ kind: "transferOffers", id, offers: offers.map(({ p, edit }) => ({ title: edit.title || p.owner, kind: edit.kind?.value, yields: edit.yieldTo?.map((k) => k.value) ?? [] })) });
}

// src/extension_documents.mjs
var nextUntitledDocument = 0;
var managedDocuments = /* @__PURE__ */ new Map();
var documentOpened = new EventEmitter();
var documentClosed = new EventEmitter();
var tabDocuments = /* @__PURE__ */ new Set();
function closeManagedDocument(key, document = managedDocuments.get(key)?.deref()) {
  managedDocuments.delete(key);
  if (!document || document.isClosed) return;
  Object.assign(document, { isClosed: true, isDirty: false });
  documentClosed.fire(document);
}
var documentRevisions = /* @__PURE__ */ new WeakMap();
var collectedDocuments = new FinalizationRegistry(({ key, ref }) => {
  if (ref.lease) windowEvent({ kind: "document", action: "release", id: 0, lease: ref.lease });
  if (managedDocuments.get(key) === ref) managedDocuments.delete(key);
});
function getLanguages() {
  return windowRequest({ kind: "document", action: "languages" });
}
async function setTextDocumentLanguage(document, language) {
  if (document.isClosed) throw new Error("Document is closed");
  const snapshot = await windowRequest({ kind: "document", action: "setLanguage", uri: document.uri.toString(), language });
  return documentFromSnapshot(snapshot, document, true);
}
function documentFromSnapshot(snapshot, existing, switching = false) {
  const uri = Uri.parse(snapshot.uri);
  const key = uri.toString();
  const document = existing ?? managedDocuments.get(key)?.deref() ?? new TextDocument({ ...snapshot, uri });
  document.encoding = snapshot.encoding ?? document.encoding;
  const history = snapshot.history;
  const reason = history && history.from === documentRevisions.get(document) ? changeReason(history.action) : void 0;
  documentRevisions.set(document, snapshot.revision);
  if (!switching && languageSession?.documents.get(key) === document) return document;
  const changedLanguage = document.languageId !== snapshot.languageId;
  if (changedLanguage) (languageSession?.close ?? documentClosed).fire(document);
  const old = document.text, saved = document.isDirty && !snapshot.isDirty;
  const range = old !== snapshot.text ? new Range(new Position(0, 0), document.positionAt(old.length)) : void 0;
  if (document.version !== snapshot.version || document.text !== snapshot.text)
    document.update(snapshot.text, snapshot.version);
  Object.assign(document, {
    uri,
    fileName: snapshot.fileName,
    languageId: snapshot.languageId,
    isUntitled: uri.scheme === "untitled",
    isDirty: snapshot.isDirty
  });
  if (range) customChanges.fire({ document, reason, contentChanges: [{ range, rangeOffset: 0, rangeLength: old.length, text: snapshot.text }] });
  if (saved) customSaves.fire(document);
  if (managedDocuments.get(key)?.deref() !== document) {
    const ref = new WeakRef(document);
    managedDocuments.set(key, ref);
    collectedDocuments.register(document, { key, ref });
    if (!changedLanguage) documentOpened.fire(document);
  }
  if (changedLanguage) (languageSession?.open ?? documentOpened).fire(document);
  if (snapshot.lease) managedDocuments.get(key).lease = snapshot.lease;
  return document;
}
function knownTextDocuments(documents) {
  const result = /* @__PURE__ */ new Map();
  for (const [key, ref] of managedDocuments) {
    const document = ref.deref();
    if (document && !document.isClosed) result.set(key, document);
  }
  for (const document of documents) result.set(document.uri.toString(), document);
  return [...result.values()];
}
var commandContentProviders = /* @__PURE__ */ new Map();
function registerTextDocumentContentProvider(scheme, provider) {
  return registerOwnedProvider(commandContentProviders, scheme, provider, "Content provider");
}
async function transcode(encode, content, options = {}) {
  const result = await windowRequest({ kind: "document", action: "transcode", encode, content: encode ? content : Buffer.from(content).toString("base64"), encoding: options.encoding, uri: options.uri?.toString() });
  return encode ? Uint8Array.from(Buffer.from(result, "base64")) : result;
}
async function managedOpenTextDocument(value = {}, options = {}) {
  let uri, content, language;
  if (typeof value === "string") uri = Uri.file(value);
  else if (value instanceof Uri) uri = value;
  else {
    uri = Uri.from({ scheme: "untitled", path: "Untitled-" + ++nextUntitledDocument, query: String(process.pid) });
    ({ content, language } = value);
  }
  const provider = commandContentProviders.get(uri.scheme)?.provider;
  if (provider) {
    const text = await provider.provideTextDocumentContent(uri, new CancellationTokenSource().token);
    return new TextDocument({ fileName: uri.fsPath, uri, text, version: 1, languageId: "plaintext" });
  }
  const snapshot = await windowRequest({ kind: "document", action: "open", uri: uri.toString(), content, language, encoding: options.encoding ?? value.encoding });
  return documentFromSnapshot(snapshot);
}
async function managedShowTextDocument(value, options = {}, preserveFocus) {
  const document = value instanceof TextDocument ? value : await managedOpenTextDocument(value);
  if (typeof options === "number") options = { viewColumn: options, preserveFocus };
  const snapshot = await windowRequest({
    kind: "document",
    action: "show",
    uri: document.uri.toString(),
    column: options.viewColumn ?? -1,
    preview: options.preview !== false,
    preserveFocus: !!options.preserveFocus,
    selection: options.selection
  });
  documentFromSnapshot(snapshot, document);
  return liveEditors?.visible.find((e) => e.document.uri.toString() === snapshot.uri && e.viewColumn === snapshot.column) ?? managedEditor(document, snapshot);
}
function snippetVariables(document, range, index) {
  const file2 = document.uri.fsPath, name = file2.split(/[\\/]/).pop();
  const line = range.start.line;
  return {
    TM_FILENAME: name,
    TM_FILENAME_BASE: name.replace(/\.[^.]+$/, ""),
    TM_FILEPATH: file2,
    TM_DIRECTORY: file2.slice(0, -name.length).replace(/[\\/]$/, ""),
    TM_LINE_INDEX: String(line),
    TM_LINE_NUMBER: String(line + 1),
    TM_CURRENT_LINE: document.lineAt(line).text,
    TM_SELECTED_TEXT: document.getText(range),
    CURSOR_INDEX: String(index),
    CURSOR_NUMBER: String(index + 1)
  };
}
async function insertSnippet(snippet, locations, options = {}) {
  const document = this.document, uri = document.uri.toString();
  const fresh = await windowRequest({ kind: "document", action: "open", uri });
  if (!fresh || fresh.text !== document.getText()) return false;
  const editor = liveEditors?.visible.find((e) => e.document.uri.toString() === uri);
  const ranges = [locations ?? editor?.selections ?? this.selections].flat().map((r) => r.start ? r : new Range(r, r));
  const entries = ranges.map((range, i) => ({ range, vars: snippetVariables(document, range, i) }));
  const updated = await windowRequest({
    kind: "document",
    action: "snippet",
    uri,
    revision: fresh.revision,
    source: snippet.value,
    entries,
    before: options.undoStopBefore !== false,
    after: options.undoStopAfter !== false
  });
  if (updated) documentFromSnapshot(updated, document);
  return !!updated;
}
var optionSnapshots = /* @__PURE__ */ new WeakMap();
function setEditorOptions(editor, values) {
  void windowRequest({ kind: "document", action: "options", uri: editor.document.uri.toString(), values }).catch(console.error);
}
function editorOptions(editor) {
  const visible = liveEditors?.visible.find((e) => e.document.uri.toString() === editor.document.uri.toString());
  return new Proxy({ ...optionSnapshots.get(visible ?? editor) }, {
    set(target, key, value) {
      setEditorOptions(editor, { [key]: value });
      target[key] = value;
      return true;
    }
  });
}
function revealRange(range, alignment = 0) {
  void windowRequest({ kind: "document", action: "reveal", uri: this.document.uri.toString(), range, alignment }).catch(console.error);
}
function managedEditor(document, snapshot) {
  const editor = {
    document,
    viewColumn: snapshot.column,
    setDecorations,
    insertSnippet,
    revealRange,
    get options() {
      return editorOptions(this);
    },
    set options(values) {
      setEditorOptions(this, values);
    },
    selection: new Selection(
      new Position(snapshot.anchor.line, snapshot.anchor.character),
      new Position(snapshot.active.line, snapshot.active.character)
    ),
    get selections() {
      return [this.selection];
    },
    async edit(callback) {
      const running = languageSession?.commandRequest ? languageSession.editor : current?.editor;
      if (running && running !== this && running.document.uri.toString() === document.uri.toString())
        return running.edit(callback);
      const edits = collectEditorEdits(document, callback);
      if (!edits.length) return true;
      const updated = await windowRequest({
        kind: "document",
        action: "edit",
        uri: document.uri.toString(),
        revision: documentRevisions.get(document),
        edits
      });
      if (updated) documentFromSnapshot(updated, document);
      return !!updated;
    }
  };
  optionSnapshots.set(editor, snapshot.options);
  return editor;
}
async function managedSave(uri, saveAs = false, source) {
  if (uri.scheme !== "file" && uri.scheme !== "untitled") return void 0;
  const target = await windowRequest({ kind: "document", action: "save", uri: uri.toString(), saveAs });
  if (!target) return void 0;
  const original = source ?? managedDocuments.get(uri.toString())?.deref();
  if (target.uri !== uri.toString()) {
    closeManagedDocument(uri.toString(), original);
    return documentFromSnapshot(target).uri;
  }
  return documentFromSnapshot(target, original).uri;
}
async function managedSaveAll(includeUntitled = false) {
  const uris = await windowRequest({ kind: "document", action: "dirty", includeUntitled });
  let saved = true;
  for (const uri of uris) if (!await managedSave(Uri.parse(uri))) saved = false;
  return saved;
}
async function pickPaths(save, options = {}) {
  const { defaultUri, filters, title, openLabel, saveLabel, canSelectFiles, canSelectFolders, canSelectMany } = options;
  if (defaultUri && defaultUri.scheme !== "file") throw new Error("Native pickers require a local defaultUri");
  const paths = await windowRequest({
    kind: "document",
    action: "pickPaths",
    save,
    directory: defaultUri?.fsPath,
    filters: filters ?? {},
    title: title ?? (save ? saveLabel : openLabel),
    files: canSelectFiles ?? !canSelectFolders,
    folders: !!canSelectFolders,
    multiple: !!canSelectMany
  });
  if (!paths?.length) return void 0;
  const uris = paths.map((path) => Uri.file(path));
  return save ? uris[0] : uris;
}
var TabInputText = class {
  constructor(uri) {
    this.uri = uri;
  }
};
var TabInputTextDiff = class {
  constructor(original, modified) {
    this.original = original;
    this.modified = modified;
  }
};
var TabInputNotebook = class {
  constructor(uri, notebookType) {
    this.uri = uri;
    this.notebookType = notebookType;
  }
};
var TabInputWebview = class {
  constructor(viewType) {
    this.viewType = viewType;
  }
};
var TabInputCustom = class {
  constructor(uri, viewType) {
    this.uri = uri;
    this.viewType = viewType;
  }
};
var editorEvents = Object.fromEntries(["diff", "options", "active", "visible", "selection", "ranges", "tabs", "groups", "column"].map((key) => [key, new EventEmitter()]));
var liveGroups = {
  all: [],
  activeTabGroup: void 0,
  onDidChangeTabs: editorEvents.tabs.event,
  onDidChangeTabGroups: editorEvents.groups.event
};
var liveEditors;
var liveTabs = /* @__PURE__ */ new Map();
var asPoint = (p) => new Position(p.line, p.character);
var sameItems = (a, b) => a.length === b.length && a.every((v, i) => v === b[i]);
function legacyChanges(changes) {
  const side = ({ startLineNumber: start, endLineNumberExclusive: end }) => start === end ? [start - 1, 0] : [start, end - 1];
  return changes.map((change) => {
    const [originalStartLineNumber, originalEndLineNumber] = side(change.original);
    const [modifiedStartLineNumber, modifiedEndLineNumber] = side(change.modified);
    return { originalStartLineNumber, originalEndLineNumber, modifiedStartLineNumber, modifiedEndLineNumber };
  });
}
function updateEditors({ panes, active }) {
  const previous = liveEditors;
  if (!previous) liveGroups.all = [];
  const groups = liveGroups.all;
  const next = /* @__PURE__ */ new Map(), visible = [], pending = [];
  const tabs = { opened: [], closed: [], changed: [] }, changes = { opened: [], closed: [], changed: [] };
  for (const [index, items] of panes.entries()) {
    let group = groups[index];
    if (!group) {
      group = groups[index] = { viewColumn: index + 1, tabs: [] };
      changes.opened.push(group);
    }
    const before = group.tabs;
    group.tabs = [];
    for (const item of items) {
      const old = liveTabs.get(item.id);
      const tab = old?.tab ?? {};
      const flags = JSON.stringify([index, group.tabs.length, item.label, item.uri, item.viewType, item.webviewType, item.active, item.dirty, item.preview]);
      if (!old) tabs.opened.push(tab);
      else if (old.flags !== flags) tabs.changed.push(tab);
      if (item.webviewType) {
        if (!(tab.input instanceof TabInputWebview) || tab.input.viewType !== item.webviewType)
          tab.input = new TabInputWebview(item.webviewType);
      } else if (tab.input?.uri?.toString() !== item.uri || tab.input?.viewType !== item.viewType) {
        const uri = item.uri && Uri.parse(item.uri);
        tab.input = !uri ? void 0 : item.viewType ? new TabInputCustom(uri, item.viewType) : new TabInputText(uri);
      }
      Object.assign(tab, { label: item.label, group, isActive: item.active, isDirty: item.dirty, isPreview: item.preview, isPinned: false });
      group.tabs.push(tab);
      const state = { tab, flags };
      next.set(item.id, state);
      if (!item.selections) continue;
      const synced = languageSession?.documents.get(item.uri);
      const document = item.snapshot ? documentFromSnapshot(item.snapshot, synced ?? (old?.editor?.document.uri.toString() === item.uri ? old.editor.document : void 0)) : old?.editor?.document;
      if (!document) continue;
      document.isDirty = item.dirty;
      const editor = state.editor = old?.editor?.document === document ? old.editor : managedEditor(document, item.snapshot);
      const column = index + 1;
      if (editor.viewColumn !== column && old?.editor) pending.push(() => editorEvents.column.fire({ textEditor: editor, viewColumn: column }));
      editor.viewColumn = column;
      state.diff = JSON.stringify([item.diff, item.revision]);
      if (state.diff !== old?.diff && (item.diff || editor.diffInformation)) {
        editor.diffInformation = item.diff ? [{ ...item.diff, original: Uri.parse(item.diff.original), modified: Uri.parse(item.diff.modified), documentVersion: document.version }] : void 0;
        pending.push(() => editorEvents.diff.fire({ textEditor: editor, diffInformation: editor.diffInformation }));
      }
      state.options = JSON.stringify(item.options);
      optionSnapshots.set(editor, item.options);
      if (old?.editor === editor && old.options !== state.options)
        pending.push(() => editorEvents.options.fire({ textEditor: editor, options: { ...item.options } }));
      state.selection = JSON.stringify(item.selections);
      state.ranges = JSON.stringify(item.ranges);
      if (state.selection !== old?.selection || editor !== old?.editor) {
        const selections = item.selections.map((s) => new Selection(asPoint(s.anchor), asPoint(s.active)));
        editor.selection = selections[0];
        Object.defineProperty(editor, "selections", { configurable: true, value: selections });
        pending.push(() => editorEvents.selection.fire({ textEditor: editor, selections, kind: void 0 }));
      }
      if (state.ranges !== old?.ranges || editor !== old?.editor) {
        const visibleRanges = editor.visibleRanges = item.ranges.map((r) => new Range(asPoint(r.start), asPoint(r.end)));
        pending.push(() => editorEvents.ranges.fire({ textEditor: editor, visibleRanges }));
      }
      visible.push(editor);
    }
    const selected = group.tabs.find((t) => t.isActive);
    if (!changes.opened.includes(group) && (group.activeTab !== selected || group.isActive !== (index === active) || !sameItems(before, group.tabs)))
      changes.changed.push(group);
    group.activeTab = selected;
    group.isActive = index === active;
  }
  for (const [id, old] of liveTabs) if (!next.has(id)) tabs.closed.push(old.tab);
  for (const old of liveTabs.values()) {
    const editor = old.editor;
    if (editor?.diffInformation && !visible.includes(editor)) {
      editor.diffInformation = void 0;
      pending.push(() => editorEvents.diff.fire({ textEditor: editor, diffInformation: void 0 }));
    }
  }
  liveTabs = next;
  const previousDocuments = tabDocuments;
  tabDocuments = new Set([...next.values()].map(({ tab }) => tab.input?.uri?.toString()).filter(Boolean));
  for (const key of previousDocuments) if (!tabDocuments.has(key)) closeManagedDocument(key);
  liveGroups.activeTabGroup = groups[active];
  liveEditors = { visible, active: visible.find((e) => e.viewColumn === active + 1) };
  if (changes.opened.length || changes.changed.length) editorEvents.groups.fire(changes);
  if (tabs.opened.length || tabs.closed.length || tabs.changed.length) editorEvents.tabs.fire(tabs);
  if (!sameItems(previous?.visible ?? [], visible)) (languageSession?.visibleEditorsChanged ?? editorEvents.visible).fire(visible);
  if (previous?.active !== liveEditors.active) (languageSession?.active ?? editorEvents.active).fire(liveEditors.active);
  for (const emit of pending) emit();
  publishTransfers();
  if (!languageSession) publishCommandProviders();
  if (languageSession || commandProviders.size || interactions.size) refreshInteractions();
}
var decorationTypes = /* @__PURE__ */ new Map();
var nextDecoration = 0;
function createTextEditorDecorationType(options = {}) {
  const key = "dotdir-decoration-" + ++nextDecoration;
  decorationTypes.set(key, options);
  return { key, dispose() {
    if (decorationTypes.delete(key)) windowEvent({ kind: "decorations", key });
  } };
}
function setDecorations(type, entries) {
  const key = type.key, style = decorationTypes.get(key);
  if (!style) return;
  const ranges = entries.map((entry) => ({
    range: entry.range ?? entry,
    hover: [entry.hoverMessage ?? []].flat().map((m) => typeof m === "string" ? m : m.value).join("\n\n")
  }));
  windowEvent({
    kind: "decorations",
    key,
    uri: this.document.uri.toString(),
    data: { style, ranges, version: this.document.version, revision: documentRevisions.get(this.document) }
  });
}

// src/vscode_configuration.mjs
import { isDeepStrictEqual } from "node:util";
function changedWorkspaceSettings(previous = {}, next = {}, emitter, defaults, overrides, restricted, workspace) {
  const changes = [];
  function compare(old, current2, languages) {
    for (const key of /* @__PURE__ */ new Set([...Object.keys(old), ...Object.keys(current2)])) {
      if (isDeepStrictEqual(old[key], current2[key])) continue;
      if (!languages && key.startsWith("[") && key.endsWith("]")) {
        compare(old[key] ?? {}, current2[key] ?? {}, key.slice(1, -1).split("]["));
      } else {
        const effective = (layer, lang) => getConfiguration(key, defaults, workspace === void 0 ? overrides : layer, workspace ?? layer, lang, void 0, restricted).get("");
        if ((languages ?? [void 0]).some((lang) => !isDeepStrictEqual(effective(previous, lang), effective(next, lang)))) {
          changes.push({ key, languages });
        }
      }
    }
  }
  compare(previous, next);
  if (!changes.length) return false;
  emitter.fire({
    affectsConfiguration(section, scope) {
      return changes.some(({ key, languages }) => (!scope?.languageId || !languages || languages.includes(scope.languageId)) && (section === key || key.startsWith(section + ".") || section.startsWith(key + ".")));
    }
  });
  return true;
}
function configurationUpdate(key, value, target, language) {
  if (![void 0, null, false, true, 1, 2, 3].includes(target)) {
    throw new Error("Invalid configuration target");
  }
  return {
    global: target === true || target === 1,
    update: { key, value, remove: value === void 0, language }
  };
}
function getConfiguration(section, defaults = {}, overrides = {}, workspace = {}, language, update, restricted = []) {
  const isRecord = (value) => value !== null && typeof value === "object" && !Array.isArray(value);
  if (restricted.length) {
    const allowed = (entries, prefix) => {
      const result2 = [];
      for (const [key, value] of Object.entries(entries)) {
        const name = prefix + key;
        if (!prefix && key.startsWith("[") && key.endsWith("]") && isRecord(value)) {
          result2.push([key, allowed(value, "")]);
        } else if (!restricted.some((id) => name === id || name.startsWith(id + "."))) {
          if (!restricted.some((id) => id.startsWith(name + "."))) result2.push([key, value]);
          else if (isRecord(value)) result2.push([key, allowed(value, name + ".")]);
        }
      }
      return Object.fromEntries(result2);
    };
    workspace = allowed(workspace, "");
  }
  const merge = (prior, next) => {
    if (!isRecord(prior) || !isRecord(next)) return structuredClone(next);
    const merged = { ...prior };
    for (const [key, value] of Object.entries(next)) {
      Object.defineProperty(merged, key, {
        value: merge(Object.hasOwn(merged, key) ? merged[key] : void 0, value),
        enumerable: true,
        configurable: true,
        writable: true
      });
    }
    return merged;
  };
  const languageValues = (layer) => {
    if (!language) return {};
    const single = "[" + language + "]";
    let result2 = {};
    for (const [key, block] of Object.entries(layer)) {
      if (key !== single && key.startsWith("[") && key.endsWith("]") && key.slice(1, -1).split("][").includes(language) && isRecord(block)) {
        result2 = merge(result2, block);
      }
    }
    return isRecord(layer[single]) ? merge(result2, layer[single]) : result2;
  };
  const values = /* @__PURE__ */ Object.create(null);
  const layers = [defaults, overrides, workspace];
  const scoped = layers.map(languageValues);
  for (const layer of [...layers, ...scoped]) {
    for (const [key, value] of Object.entries(layer)) {
      if (section && key !== section && !key.startsWith(section + ".") && !section.startsWith(key + ".")) continue;
      values[key] = merge(values[key], value);
    }
  }
  function valueFor(key) {
    if (Object.hasOwn(values, key)) return values[key];
    for (let dot = key.lastIndexOf("."); dot > 0; dot = key.lastIndexOf(".", dot - 1)) {
      const ancestor = key.slice(0, dot);
      if (!Object.hasOwn(values, ancestor)) continue;
      let value = values[ancestor];
      for (const part of key.slice(dot + 1).split(".")) {
        if (!isRecord(value) || !Object.hasOwn(value, part)) return void 0;
        value = value[part];
      }
      return value;
    }
    const prefix = key ? key + "." : "";
    const result2 = {};
    for (const [name, value] of Object.entries(values)) {
      if (!name.startsWith(prefix)) continue;
      const parts = name.slice(prefix.length).split(".");
      if (parts.some((part) => ["__proto__", "constructor", "prototype"].includes(part))) continue;
      const last = parts.pop();
      let object = result2;
      for (const part of parts) {
        if (!Object.hasOwn(object, part) || !isRecord(object[part])) object[part] = {};
        object = object[part];
      }
      object[last] = structuredClone(value);
    }
    return Object.keys(result2).length ? result2 : void 0;
  }
  const keyFor = (key) => [section, key].filter(Boolean).join(".");
  const result = Object.assign(/* @__PURE__ */ Object.create(null), valueFor(section ?? ""));
  Object.defineProperties(result, {
    get: { value: (key, fallback) => {
      const value = valueFor(keyFor(key));
      return value === void 0 ? fallback : value;
    } },
    has: { value: (key) => valueFor(keyFor(key)) !== void 0 },
    inspect: { value: (key) => {
      const name = keyFor(key);
      if (!Object.hasOwn(values, name)) return void 0;
      const [
        defaultValue,
        globalValue,
        workspaceValue,
        defaultLanguageValue,
        globalLanguageValue,
        workspaceLanguageValue
      ] = [...layers, ...scoped].map((layer) => Object.hasOwn(layer, name) ? structuredClone(layer[name]) : void 0);
      return {
        key: name,
        defaultValue,
        globalValue,
        workspaceValue,
        defaultLanguageValue,
        globalLanguageValue,
        workspaceLanguageValue
      };
    } },
    update: { value: (key, value, target, overrideInLanguage) => update(keyFor(key), value, target, overrideInLanguage ? language : void 0) }
  });
  return result;
}

// src/hierarchy.mjs
var HierarchyItem = class {
  constructor(kind, name, detail, uri, range, selectionRange) {
    Object.assign(this, { kind, name, detail, uri, range, selectionRange });
  }
};
var hierarchyDirections = {
  "incoming-calls": ["CallHierarchy", "provideCallHierarchyIncomingCalls", "from", "Incoming calls"],
  "outgoing-calls": ["CallHierarchy", "provideCallHierarchyOutgoingCalls", "to", "Outgoing calls"],
  "supertypes": ["TypeHierarchy", "provideTypeHierarchySupertypes", null, "Supertypes"],
  "subtypes": ["TypeHierarchy", "provideTypeHierarchySubtypes", null, "Subtypes"]
};
async function browseHierarchy(session, direction, document, position, token, pick = showQuickPick) {
  const [kind, expand, edge, title] = hierarchyDirections[direction];
  const providers = session.providers.get(kind);
  const roots = [];
  for (const owner of providers ?? []) {
    if (!documentMatches(owner.selector, document)) continue;
    const result = await owner.provider["prepare" + kind](document, position, token);
    if (token.isCancellationRequested) return;
    for (const item of [result ?? []].flat()) roots.push({ owner, item });
  }
  if (!roots.length) {
    session.commandRequest.result = { type: "status", message: "No hierarchy at the cursor." };
    return;
  }
  const row = (node) => ({
    label: node.item.name,
    description: node.item.detail,
    detail: node.item.uri.fsPath + ":" + (node.item.selectionRange.start.line + 1),
    node
  });
  const stack = [{ rows: roots.map(row), title: "Select a symbol" }];
  if (roots.length === 1) stack.push({ node: roots[0] });
  try {
    while (!token.isCancellationRequested) {
      const page = stack.at(-1);
      if (!page.rows) {
        const { owner, item } = page.node;
        if (!providers.has(owner)) return;
        const children = await owner.provider[expand](item, token) ?? [];
        if (token.isCancellationRequested || !providers.has(owner)) return;
        page.title = title + " \xB7 " + item.name + " (" + children.length + ")";
        page.rows = [{ label: "Open " + item.name, location: { uri: item.uri, range: item.selectionRange } }];
        for (const location of page.node.sites ?? []) {
          page.rows.push({ label: "Open call at line " + (location.range.start.line + 1), detail: location.uri.fsPath, location });
        }
        for (const child of children) {
          const target = edge ? child[edge] : child;
          const sites = (child.fromRanges ?? []).map((range) => ({ uri: edge === "from" ? target.uri : item.uri, range }));
          page.rows.push(row({ owner, item: target, sites }));
        }
        if (stack.length > 2 || roots.length > 1) page.rows.push({ label: "Back", back: true });
      }
      const choice = await pick(page.rows, { title: page.title, matchOnDescription: true, matchOnDetail: true }, token);
      if (!choice || token.isCancellationRequested) return;
      if (choice.back) stack.pop();
      else if (choice.location) return session.goToLocations(null, null, [choice.location], "goto");
      else stack.push({ node: choice.node });
    }
  } finally {
    stack.length = 0;
  }
}

// src/vscode_language.mjs
var SemanticTokensLegend = class {
  constructor(tokenTypes, tokenModifiers = []) {
    Object.assign(this, { tokenTypes, tokenModifiers });
  }
};
var SemanticTokens = class {
  constructor(data, resultId) {
    Object.assign(this, { data, resultId });
  }
};
function patchSemanticTokens(base, edits, legend) {
  if (!Array.isArray(edits)) return null;
  const data = [];
  let cursor = 0;
  for (const { start, deleteCount, data: insert = [] } of [...edits].sort((a, b) => a.start - b.start)) {
    if (!Number.isSafeInteger(start) || !Number.isSafeInteger(deleteCount) || start < cursor || deleteCount < 0 || start + deleteCount > base.length) return null;
    while (cursor < start) data.push(base[cursor++]);
    for (const n of insert) {
      if (!Number.isInteger(n) || n < 0 || n > 4294967295) return null;
      data.push(n);
    }
    cursor += deleteCount;
  }
  while (cursor < base.length) data.push(base[cursor++]);
  if (data.length % 5) return null;
  for (let i = 0; i < data.length; i += 5) {
    if (!data[i + 2] || data[i + 3] >= legend.tokenTypes.length) return null;
  }
  return data;
}
var SemanticTokensBuilder = class {
  constructor(legend) {
    this.legend = legend;
    this.tokens = [];
  }
  push(line, character, length, type, modifiers = 0) {
    if (typeof line !== "number") {
      const range = line;
      type = this.legend?.tokenTypes.indexOf(character) ?? -1;
      if (type < 0 || !range.isSingleLine) throw new Error("Invalid semantic token type or range");
      modifiers = 0;
      for (const name of length ?? []) {
        const index = this.legend.tokenModifiers.indexOf(name);
        if (index < 0 || index >= 32) throw new Error("Invalid semantic token modifier: " + name);
        modifiers |= 1 << index;
      }
      line = range.start.line;
      character = range.start.character;
      length = range.end.character - character;
    }
    this.tokens.push([line, character, length, type, modifiers]);
  }
  build(resultId) {
    const data = new Uint32Array(this.tokens.length * 5);
    let lastLine = 0, lastCharacter = 0, index = 0;
    for (const [line, character, length, type, modifiers] of this.tokens.sort((a, b) => a[0] - b[0] || a[1] - b[1])) {
      data.set([line - lastLine, line === lastLine ? character - lastCharacter : character, length, type, modifiers], index);
      lastLine = line;
      lastCharacter = character;
      index += 5;
    }
    return new SemanticTokens(data, resultId);
  }
};
var emptyEvent = () => new Disposable(() => {
});
function testItems(parent) {
  const items = /* @__PURE__ */ new Map();
  return {
    get size() {
      return items.size;
    },
    get: (id) => items.get(id),
    forEach(callback, thisArg) {
      items.forEach((item) => callback.call(thisArg, item, this));
    },
    [Symbol.iterator]: () => items.entries(),
    add(item) {
      this.delete(item.id);
      item.parent = parent;
      items.set(item.id, item);
    },
    delete(id) {
      const item = items.get(id);
      if (item) item.parent = void 0;
      items.delete(id);
    },
    replace(next) {
      for (const id of items.keys()) this.delete(id);
      for (const item of next) this.add(item);
    }
  };
}
function createTestController(id, label) {
  const items = testItems();
  const profiles2 = /* @__PURE__ */ new Set();
  return {
    id,
    label,
    items,
    createTestItem(id2, label2, uri) {
      const item = { id: id2, label: label2, uri, tags: [], canResolveChildren: false, busy: false };
      item.children = testItems(item);
      return item;
    },
    createRunProfile(label2, kind, runHandler, isDefault = false, tag, supportsContinuousRun = false) {
      const profile = {
        label: label2,
        kind,
        runHandler,
        isDefault,
        tag,
        supportsContinuousRun,
        dispose: () => profiles2.delete(profile)
      };
      profiles2.add(profile);
      return profile;
    },
    dispose() {
      items.replace([]);
      profiles2.clear();
    }
  };
}
var providerKinds = /* @__PURE__ */ new Map([
  ["textDocument/hover", ["Hover", "provideHover"]],
  ["textDocument/completion", ["CompletionItem", "provideCompletionItems"]],
  ["textDocument/definition", ["Definition", "provideDefinition"]]
]);
var navigationProviders = {
  "textDocument/implementation": ["Implementation", "provideImplementation"],
  "textDocument/declaration": ["Declaration", "provideDeclaration"],
  "textDocument/typeDefinition": ["TypeDefinition", "provideTypeDefinition"]
};
function editingPattern(value) {
  if (!(value instanceof RegExp)) return value;
  const flags = value.flags.replace(/[^ims]/g, "");
  return (flags ? "(?" + flags + ")" : "") + value.source;
}
function documentMatches(selector, document) {
  return documentScore(selector, document) > 0;
}
var interactions = /* @__PURE__ */ new Map();
var highlightStyle;
var linkStyle;
function matchingProviders(kind, doc) {
  if (!languageSession) return [...commandProviders.values()].filter((p) => p.kind === kind && documentMatches(p.selector, doc)).map((p) => p.interactions);
  return [...languageSession.providers.get(kind) ?? []].filter((p) => documentMatches(p.selector, doc)).map((p) => p.provider);
}
function paintColors(state, entries) {
  const groups = /* @__PURE__ */ new Map();
  for (const { range, color } of entries) {
    const channels = [color.red, color.green, color.blue, color.alpha];
    if (!channels.every((n) => Number.isFinite(n) && n >= 0 && n <= 1)) continue;
    const hex = "#" + channels.map((n) => Math.round(n * 255).toString(16).padStart(2, "0")).join("");
    if (!groups.has(hex)) groups.set(hex, { color, ranges: [] });
    groups.get(hex).ranges.push({ range, hoverMessage: hex });
  }
  for (const [backgroundColor, { color, ranges }] of groups) {
    const light = color.red * 0.299 + color.green * 0.587 + color.blue * 0.114 > 0.5;
    const style = createTextEditorDecorationType({ backgroundColor, color: color.alpha > 0.6 ? light ? "#000000" : "#ffffff" : void 0 });
    state.colors.push(style);
    state.editor.setDecorations(style, ranges);
  }
}
async function chooseColor(editor, token) {
  const doc = editor.document, version = doc.version, position = editor.selection.active;
  const current2 = (p) => !token.isCancellationRequested && doc.version === version && matchingProviders("Color", doc).includes(p);
  const choices = [];
  for (const p of matchingProviders("Color", doc)) {
    const colors = await p.provideDocumentColors(doc, token);
    if (!current2(p)) continue;
    for (const { range: range2, color } of colors ?? []) {
      if (!range2.contains(position)) continue;
      const formats = await p.provideColorPresentations(color, { document: doc, range: range2 }, token);
      if (!current2(p)) break;
      for (const format2 of formats ?? []) choices.push({ label: format2.label, format: format2, range: range2, p });
    }
  }
  if (token.isCancellationRequested) return;
  if (!choices.length) {
    const result = { type: "status", message: "No color presentations at the cursor" };
    if (languageSession?.commandRequest) languageSession.commandRequest.result = result;
    return result;
  }
  const choice = await showQuickPick(choices, { placeHolder: "Select a color presentation" }, token);
  if (!choice || !current2(choice.p)) return;
  const { format, range } = choice;
  const primary = format.textEdit ?? { range, newText: format.label };
  await editor.edit((builder) => {
    for (const edit of [primary, ...format.additionalTextEdits ?? []]) builder.replace(edit.range, edit.newText);
  });
}
function refreshInteractions(force = false) {
  if (!liveEditors) return;
  highlightStyle ??= createTextEditorDecorationType({ backgroundColor: { id: "editor.selectionBackground" } });
  linkStyle ??= createTextEditorDecorationType({ textDecoration: "underline", color: { id: "textLink.foreground" } });
  const visible = /* @__PURE__ */ new Set();
  for (const editor of liveEditors.visible) {
    const doc = editor.document, uri = doc.uri.toString();
    if (languageSession && languageSession.documents.get(uri) !== doc) continue;
    if (!interactions.has(uri) && !["Color", "DocumentLink", "DocumentHighlight", "FoldingRange"].some((kind) => matchingProviders(kind, doc).length)) continue;
    visible.add(uri);
    const revision = documentRevisions.get(doc);
    const key = JSON.stringify([revision, doc.version]);
    let state = interactions.get(uri);
    if (force || state?.key !== key) {
      state?.source.cancel();
      state?.cursor?.cancel();
      state?.colors.forEach((style) => style.dispose());
      state = { key, editor, colors: [], source: new CancellationTokenSource(), links: [] };
      interactions.set(uri, state);
      const token2 = state.source.token;
      const run2 = async (kind, provide, apply) => {
        await new Promise((done) => setTimeout(done, 50));
        if (token2.isCancellationRequested) return;
        const values = [];
        for (const provider of matchingProviders(kind, doc)) {
          if (token2.isCancellationRequested) return;
          try {
            values.push(...await provide(provider, token2));
          } catch (error) {
            if (!token2.isCancellationRequested) console.error(error);
          }
        }
        if (!token2.isCancellationRequested && doc.version === version2) apply(values);
      };
      const version2 = doc.version;
      void run2("Color", async (p, t) => await p.provideDocumentColors(doc, t) ?? [], (entries) => paintColors(state, entries));
      void run2("DocumentLink", async (p, t) => (await p.provideDocumentLinks(doc, t) ?? []).map((link) => ({ p, link })), (links) => {
        state.links = links;
        editor.setDecorations(linkStyle, links.map(({ link }) => ({ range: link.range, hoverMessage: link.tooltip })));
      });
      void run2("FoldingRange", async (p, t) => await p.provideFoldingRanges(doc, {}, t) ?? [], (ranges) => {
        windowEvent({ kind: "folds", uri, revision, ranges: ranges.map((r) => [r.start, r.end]) });
      });
    }
    const position = editor.selection.active;
    if (state.position?.isEqual(position)) continue;
    state.position = position;
    state.cursor?.cancel();
    const token = (state.cursor = new CancellationTokenSource()).token;
    const version = doc.version;
    setTimeout(async () => {
      if (token.isCancellationRequested) return;
      let hits = [];
      for (const provider of matchingProviders("DocumentHighlight", doc)) {
        try {
          hits = await provider.provideDocumentHighlights(doc, position, token) ?? [];
        } catch (error) {
          if (!token.isCancellationRequested) console.error(error);
        }
        if (token.isCancellationRequested || hits.length) break;
      }
      if (!token.isCancellationRequested && doc.version === version) editor.setDecorations(highlightStyle, hits.map((h) => h.range));
    }, 100);
  }
  for (const [uri, state] of interactions) if (!visible.has(uri)) {
    state.source.cancel();
    state.cursor?.cancel();
    state.colors.forEach((style) => style.dispose());
    state.editor.setDecorations(highlightStyle, []);
    state.editor.setDecorations(linkStyle, []);
    windowEvent({ kind: "folds", uri, ranges: [] });
    interactions.delete(uri);
  }
}
async function linkedDefinition(document, position, token) {
  const state = interactions.get(document.uri.toString());
  const version = document.version;
  for (const { p, link } of state?.links ?? []) {
    if (!makeRange(link.range).contains(position) || position.isEqual(link.range.end)) continue;
    const resolved = link.target ? link : await p.resolveDocumentLink?.(link, token) ?? link;
    if (!resolved.target || token.isCancellationRequested || version !== document.version || state.source.token.isCancellationRequested) return;
    const targetRange = new Range(0, 0, 0, 0);
    return [{ originSelectionRange: link.range, targetUri: resolved.target.toString(), targetRange, targetSelectionRange: targetRange }];
  }
}
var LanguageSession = class {
  /** @type {Promise<void> | undefined} */
  stopping;
  /** @type {(() => Promise<void>) | undefined} */
  deactivate;
  /** @type {(() => string[]) | undefined} */
  registeredCommands;
  symbolsToResolve = /* @__PURE__ */ new Map();
  nextSymbol = 0;
  lensGeneration = 0;
  lenses = /* @__PURE__ */ new Map();
  invalidateLenses() {
    this.lenses.clear();
    this.lensGeneration++;
  }
  // Keep provider objects and command arguments here. They can contain URIs,
  // methods or circular references that cannot round-trip through JSON.
  async visibleLenses({ textDocument: { uri }, version, generation, rows }, token) {
    const doc = this.documents.get(uri);
    if (!doc || doc.version !== version || generation !== this.lensGeneration) return [];
    let cache = this.lenses.get(uri);
    if (cache?.version !== version) {
      const providers = [...this.providers.get("CodeLens") ?? []].filter((p) => documentMatches(p.selector, doc));
      cache = { version, entries: Promise.all(providers.map(async ({ provider }) => {
        try {
          const lenses = await provider.provideCodeLenses(doc, token);
          return (lenses ?? []).filter((lens) => lens?.range?.start).map((lens) => ({ provider, lens }));
        } catch (error) {
          console.error(error);
          return [];
        }
      })).then((groups) => groups.flat()) };
      this.lenses.set(uri, cache);
    }
    const current2 = () => this.lenses.get(uri) === cache && doc.version === version && !token.isCancellationRequested;
    const entries = await cache.entries;
    if (!current2()) {
      if (this.lenses.get(uri) === cache) this.lenses.delete(uri);
      return [];
    }
    const visible = new Set(rows);
    const actions = await Promise.all(entries.map(async (entry, index) => {
      const line = entry.lens.range.start.line;
      if (!visible.has(line)) return;
      try {
        if (!entry.lens.command && entry.provider.resolveCodeLens) {
          entry.pending ??= Promise.resolve(entry.provider.resolveCodeLens(entry.lens, token)).then((lens) => {
            if (lens) entry.lens = lens;
          }).finally(() => {
            entry.pending = void 0;
          });
          await entry.pending;
        }
        const command = entry.lens.command;
        if (command?.title) return {
          line,
          title: command.title,
          tooltip: command.tooltip,
          clickable: !!command.command,
          index,
          version,
          generation
        };
      } catch (error) {
        console.error(error);
      }
    }));
    return current2() ? actions.filter(Boolean) : [];
  }
  async runLens(doc, { version, generation, index }) {
    const uri = doc.uri.toString();
    const cache = this.lenses.get(uri);
    const command = (await cache?.entries)?.[index]?.lens.command;
    if (!command?.command || this.lenses.get(uri) !== cache || doc.version !== version || cache.version !== version || this.lensGeneration !== generation)
      throw Error("This CodeLens is no longer available");
    await this.commands.executeCommand(command.command, ...command.arguments ?? []);
  }
  inlayGeneration = 0;
  semanticGeneration = 0;
  semanticCache = /* @__PURE__ */ new WeakMap();
  semanticRequests = /* @__PURE__ */ new WeakMap();
  signatures = /* @__PURE__ */ new WeakMap();
  documents = /* @__PURE__ */ new Map();
  tabs = /* @__PURE__ */ new Map();
  providers = /* @__PURE__ */ new Map();
  editingRules = /* @__PURE__ */ new Set();
  editingGeneration = 0;
  open = new EventEmitter();
  change = new EventEmitter();
  close = new EventEmitter();
  save = new EventEmitter();
  willRename = new EventEmitter();
  willCreate = new EventEmitter();
  willDelete = new EventEmitter();
  created = new EventEmitter();
  deleted = new EventEmitter();
  renamed = new EventEmitter();
  beforeWorkspaceWrite = new EventEmitter();
  active = new EventEmitter();
  tabsChanged = new EventEmitter();
  visibleEditorsChanged = new EventEmitter();
  configurationChanged = new EventEmitter();
  contentProviders = /* @__PURE__ */ new Map();
  virtualViews = /* @__PURE__ */ new Map();
  nextVirtualView = 0;
  virtualShowQueue = Promise.resolve();
  readers = /* @__PURE__ */ new Set();
  folders = [];
  requests = /* @__PURE__ */ new Map();
  codeActions = /* @__PURE__ */ new Map();
  // Keep the provider's original instances (including language-client conversion metadata).
  inlineCommands = /* @__PURE__ */ new Map();
  nextInline = 0;
  completionLists = /* @__PURE__ */ new Map();
  nextCompletionList = 0;
  nextCodeAction = 0;
  nextEdit = 0;
  editReplies = /* @__PURE__ */ new Map();
  textEditor(document, selection) {
    const session = this;
    return {
      document,
      selection,
      viewColumn: 1,
      setDecorations,
      insertSnippet,
      revealRange,
      get options() {
        return editorOptions(this);
      },
      set options(values) {
        setEditorOptions(this, values);
      },
      get selections() {
        return [this.selection];
      },
      async edit(callback) {
        const command = session.commandRequest;
        if (!command || session.editor !== this || command.document !== document) return false;
        const edits = collectEditorEdits(document, callback);
        if (!edits.length) return true;
        const id = "editor-edit:" + ++session.nextEdit;
        return new Promise((resolve5) => {
          session.editReplies.set(id, resolve5);
          session.send({ id, method: "dotdir/editorEdit", params: {
            command: command.id,
            uri: document.uri.toString(),
            version: document.version,
            edits
          } });
        });
      }
    };
  }
  constructor(api2, providersOnly = false) {
    this.commands = api2.commands;
    if (providersOnly) return;
    const session = this;
    const group = {
      get activeTab() {
        return session.editor && session.tabs.get(session.editor.document.uri.toString());
      },
      get tabs() {
        return [...session.tabs.values()];
      },
      isActive: true,
      viewColumn: 1
    };
    this.tabGroup = group;
    liveGroups.all = [group];
    liveGroups.activeTabGroup = group;
    this.tabsChanged = editorEvents.tabs;
    Object.assign(api2.window, {
      onDidChangeActiveTextEditor: this.active.event,
      onDidChangeVisibleTextEditors: this.visibleEditorsChanged.event,
      showTextDocument: (value, options, preserveFocus) => this.showTextDocument(value, options, preserveFocus),
      withProgress: (options, task) => this.trackRenameTask(withProgress(options, task))
    });
    Object.defineProperties(api2.window, {
      activeTextEditor: { get: () => session.commandRequest?.document && session.editor?.document !== liveEditors?.active?.document ? session.editor : liveEditors ? liveEditors.active : session.editor },
      visibleTextEditors: { get: () => liveEditors?.visible ?? session.visibleEditors() }
    });
    Object.assign(api2.workspace, {
      applyEdit: (edit) => {
        const owner = messageContext.getStore()?.rename ?? this.commandRequest;
        if (!owner) return applyBackgroundText(edit).catch((error) => {
          console.error(error);
          return false;
        });
        return this.trackRenameTask(this.applyWorkspaceEdit(edit, owner?.baseline).then(() => true, (error) => {
          console.error(error);
          return false;
        }));
      },
      notebookDocuments: [],
      onDidOpenNotebookDocument: emptyEvent,
      onDidCloseNotebookDocument: emptyEvent,
      onDidChangeNotebookDocument: emptyEvent,
      onDidSaveNotebookDocument: emptyEvent,
      onDidOpenTextDocument: this.open.event,
      onDidChangeTextDocument: this.change.event,
      onDidCloseTextDocument: this.close.event,
      onDidSaveTextDocument: this.save.event,
      onDidChangeConfiguration: this.configurationChanged.event,
      onDidCreateFiles: this.fileOperationEvent(this.created),
      onDidDeleteFiles: this.fileOperationEvent(this.deleted),
      onDidRenameFiles: this.fileOperationEvent(this.renamed),
      onWillRenameFiles: this.fileOperationEvent(this.willRename),
      onWillCreateFiles: this.fileOperationEvent(this.willCreate),
      onWillDeleteFiles: this.fileOperationEvent(this.willDelete),
      getConfiguration: (section, scope) => getConfiguration(
        section,
        session.configuration,
        session.configurationOverrides,
        session.request?.workspaceOverrides ?? {},
        scope?.languageId ?? session.documents.get((scope?.uri ?? scope)?.toString())?.languageId,
        (key, value, target, language) => session.updateConfiguration(key, value, target, language),
        session.request?.excludedWorkspaceKeys ?? (session.request?.isTrusted ? [] : session.request?.restrictedConfigurations)
      ),
      registerTextDocumentContentProvider(scheme, provider) {
        if (session.contentProviders.has(scheme)) throw new Error("Content provider already registered for " + scheme);
        session.contentProviders.set(scheme, provider);
        const changes = provider.onDidChange?.((uri) => {
          for (const view of session.virtualViews.values()) {
            if (view.uri.toString() !== uri.toString()) continue;
            view.dirty = true;
            if (view.open) void session.refreshVirtualView(view).catch((error) => console.error(error));
          }
        });
        return new Disposable(() => {
          changes?.dispose();
          session.contentProviders.delete(scheme);
          for (const view of session.virtualViews.values()) {
            if (view.uri.scheme === scheme) session.virtualViews.delete(view.id);
          }
        });
      },
      openTextDocument: async (value, options) => {
        const uri = typeof value === "string" ? Uri.file(value) : value;
        if (!uri?.scheme || uri.scheme === "untitled") return managedOpenTextDocument(value, options);
        const existing = session.documents.get(uri.toString());
        if (existing && !options?.encoding) return existing;
        if (uri.scheme === "file") return managedOpenTextDocument(uri, options);
        const provider = session.contentProviders.get(uri.scheme);
        const text = provider ? await provider.provideTextDocumentContent(uri, new CancellationTokenSource().token) : Buffer.from(await api2.workspace.fs.readFile(uri)).toString("utf8");
        return new TextDocument({ fileName: uri.fsPath, uri, text, version: 1, languageId: "plaintext" });
      }
    });
    Object.defineProperties(api2.workspace, {
      textDocuments: { get: () => knownTextDocuments(session.documents.values()) }
    });
    api2.tests = { createTestController };
    api2.TestRunProfileKind = { Run: 1, Debug: 2, Coverage: 3 };
    api2.languages = new Proxy({
      ...transferLanguages,
      getLanguages,
      setTextDocumentLanguage,
      registerWorkspaceSymbolProvider: (provider) => this.register("WorkspaceSymbol", void 0, provider, []),
      match: documentScore,
      createDiagnosticCollection,
      getDiagnostics,
      onDidChangeDiagnostics: diagnosticChanges.event,
      setLanguageConfiguration: (language, configuration) => this.configure(language, configuration),
      createLanguageStatusItem
    }, {
      get: (target, key) => {
        if (Object.hasOwn(target, key)) return target[key];
        if (typeof key === "string" && /^register[A-Z]\w*Provider$/.test(key)) {
          return (selector, provider, ...args) => this.register(key.slice(8, -8), selector, provider, args);
        }
      }
    });
    Object.assign(api2, {
      CancellationError: class CancellationError extends Error {
      },
      FileType: { Unknown: 0, File: 1, Directory: 2, SymbolicLink: 64 },
      FileChangeType: { Changed: 1, Created: 2, Deleted: 3 },
      LogLevel: { Off: 0, Trace: 1, Debug: 2, Info: 3, Warning: 4, Error: 5 },
      StatusBarAlignment: { Left: 1, Right: 2 },
      LanguageStatusSeverity: enumValues(["Information", "Warning", "Error"]),
      QuickPickItemKind: { Separator: -1, Default: 0 }
    });
  }
  context(request) {
    return extensionStorageContext(
      request.stateDatabase,
      request.storage,
      request.extension,
      () => this.folders[0]?.uri.fsPath
    );
  }
  async showTextDocument(value, options = {}, preserveFocus) {
    const uri = value.uri ?? value;
    if (uri.scheme === "file" || uri.scheme === "untitled")
      return managedShowTextDocument(value, options, preserveFocus);
    if (this.editor?.document.uri.toString() === uri.toString()) return this.editor;
    const provider = this.contentProviders.get(uri.scheme);
    if (!provider) throw new Error("No virtual document provider for " + uri.scheme);
    const source = this.editor?.document.uri.toString();
    if (!source) throw new Error("Showing a virtual document requires a source editor");
    if (typeof options === "number") options = { viewColumn: options, preserveFocus };
    const show = async () => {
      const id = ++this.nextVirtualView;
      const view = { id, uri, provider, open: false, dirty: false };
      this.virtualViews.set(id, view);
      const reply = "virtual-view:" + id;
      try {
        const text = value.uri ? value.getText() : await this.virtualText(view, true);
        const document = value.uri ? value : new TextDocument({ uri, fileName: uri.path, text, version: 1, languageId: "plaintext" });
        view.document = document;
        const column = await new Promise((finish) => {
          this.editReplies.set(reply, finish);
          this.send({ id: reply, method: "dotdir/showVirtualDocument", params: {
            source,
            view: id,
            uri: uri.toString(),
            name: posix2.basename(uri.path) || uri.authority || uri.scheme,
            text,
            selection: options.selection,
            column: options.viewColumn ?? -1,
            preview: options.preview !== false,
            preserveFocus: options.preserveFocus ?? options.viewColumn === -2
          } });
        });
        if (!column) throw new Error("The source editor is no longer open");
        view.open = true;
        if (view.dirty) void this.refreshVirtualView(view).catch((error) => console.error(error));
        const editor = this.textEditor(document, options.selection ? new Selection(options.selection.start, options.selection.end) : new Selection(0, 0, 0, 0));
        editor.viewColumn = column;
        editor.edit = async () => false;
        return editor;
      } catch (error) {
        this.virtualViews.delete(id);
        throw error;
      } finally {
        this.editReplies.delete(reply);
      }
    };
    const shown = this.virtualShowQueue.then(show);
    this.virtualShowQueue = shown.then(() => {
    }, () => {
    });
    return shown;
  }
  async virtualText(view, opening = false) {
    const token = new CancellationTokenSource().token;
    for (const delay of opening ? [0, 150, 500] : [0]) {
      if (delay) await new Promise((resolve5) => setTimeout(resolve5, delay));
      if (!this.virtualViews.has(view.id)) throw new Error("Virtual document was closed");
      const text = await view.provider.provideTextDocumentContent(view.uri, token);
      if (typeof text === "string") return text;
    }
    throw new Error("No content for " + view.uri.toString());
  }
  async refreshVirtualView(view) {
    if (view.loading) return;
    view.loading = true;
    try {
      while (view.dirty && this.virtualViews.has(view.id)) {
        view.dirty = false;
        const text = await this.virtualText(view);
        if (view.dirty || !this.virtualViews.has(view.id) || text === view.document.getText()) continue;
        this.send({ method: "dotdir/virtualDocumentChanged", params: { view: view.id, text } });
        view.document.update(text, view.document.version + 1);
      }
    } finally {
      view.loading = false;
    }
  }
  setConfiguration(values, global = false) {
    const previous = global ? this.configurationOverrides : this.request.workspaceOverrides;
    if (global) {
      this.configurationOverrides = this.request.configurationOverrides = values;
      updateEnvironment(values);
    } else {
      this.request.workspaceOverrides = values;
    }
    if (isDeepStrictEqual(previous ?? {}, values)) return;
    if (!changedWorkspaceSettings(
      previous,
      values,
      this.configurationChanged,
      this.configuration,
      this.configurationOverrides,
      this.request.excludedWorkspaceKeys,
      global ? this.request.workspaceOverrides ?? {} : void 0
    )) return;
    this.invalidateLenses();
    this.inlayGeneration++;
    this.semanticGeneration++;
    this.publishEditorProviders();
  }
  async updateConfiguration(key, value, target, language) {
    const { global, update: params } = configurationUpdate(key, value, target, language);
    const id = "configuration:" + ++this.nextEdit;
    const ack = new Promise((resolve5) => this.editReplies.set(id, resolve5));
    this.send({ id, method: global ? "dotdir/updateUserConfiguration" : "dotdir/updateConfiguration", params });
    const result = await ack;
    if (result.error) throw new Error(result.error);
    this.setConfiguration(result.values, global);
  }
  async goToLocations(_uri, _position, locations, multiple, noResultsMessage) {
    const command = this.commandRequest;
    if (!command) throw new Error("DotDir location navigation requires an active extension command");
    if (!locations.length) {
      command.result = { type: "status", message: noResultsMessage ?? "No locations found." };
      return;
    }
    const local = locations.filter((location2) => location2.uri?.scheme === "file");
    if (!local.length) throw new Error("DotDir source navigation requires a file URI");
    let location = local[0];
    if (local.length > 1 && multiple !== "goto") {
      const items = local.map((location2) => ({
        label: basename2(location2.uri.fsPath),
        description: String(location2.range.start.line + 1),
        detail: location2.uri.fsPath,
        location: location2
      }));
      const choice = await showQuickPick(items, { placeHolder: "Select a source location", matchOnDetail: true });
      if (!choice) return;
      location = choice.location;
    }
    command.result = {
      type: "goToLocation",
      location: { uri: location.uri.toString(), range: location.range }
    };
  }
  visibleEditors() {
    return [...this.documents.values()].map((document) => ({ document, viewColumn: 1 }));
  }
  configure(language, configuration) {
    const rules = {};
    for (const key of ["comments", "brackets", "autoCloseBefore"]) {
      if (configuration[key] !== void 0) rules[key] = configuration[key];
    }
    if (configuration.wordPattern) rules.wordPattern = editingPattern(configuration.wordPattern);
    if (configuration.autoClosingPairs) {
      const names = ["other", "comment", "string", "regex"];
      rules.autoClosingPairs = configuration.autoClosingPairs.map((pair) => pair.notIn ? { ...pair, notIn: pair.notIn.map((value) => names[value] ?? value) } : pair);
    }
    const patterns = (object) => Object.fromEntries(Object.entries(object).map(([key, value]) => [key, editingPattern(value)]));
    if (configuration.indentationRules) rules.indentationRules = patterns(configuration.indentationRules);
    if (configuration.onEnterRules) rules.onEnterRules = configuration.onEnterRules.map(patterns);
    const item = { language, rules, wordPattern: configuration.wordPattern };
    this.editingRules.add(item);
    this.publishEditorProviders();
    return new Disposable(() => {
      this.editingRules.delete(item);
      this.publishEditorProviders();
    });
  }
  register(kind, selector, provider, args) {
    const providers = this.providers.get(kind) ?? /* @__PURE__ */ new Set();
    this.providers.set(kind, providers);
    const metadata = kind === "SignatureHelp" && typeof args[0] === "object" ? args[0] : void 0;
    const semantic = kind === "DocumentRangeSemanticTokens" || kind === "DocumentSemanticTokens";
    const item = { selector, provider, legend: semantic ? args[0] : void 0, codeActionKinds: kind === "CodeActions" ? args[0]?.providedCodeActionKinds : void 0, triggerCharacters: metadata ? metadata.triggerCharacters ?? [] : args, retriggerCharacters: metadata?.retriggerCharacters ?? [] };
    providers.add(item);
    const refreshTokens = () => {
      this.semanticGeneration++;
      this.publishEditorProviders();
    };
    const refreshHints = () => {
      this.inlayGeneration++;
      this.publishEditorProviders();
    };
    const refreshLenses = () => {
      this.invalidateLenses();
      this.publishEditorProviders();
    };
    const subscription = kind === "CodeLens" ? provider.onDidChangeCodeLenses?.(refreshLenses) : kind === "FoldingRange" ? provider.onDidChangeFoldingRanges?.(() => refreshInteractions(true)) : semantic ? provider.onDidChangeSemanticTokens?.(refreshTokens) : kind === "InlayHints" ? provider.onDidChangeInlayHints?.(refreshHints) : void 0;
    if (kind === "CodeLens") this.invalidateLenses();
    if (kind === "InlayHints") this.inlayGeneration++;
    if (semantic) this.semanticGeneration++;
    const editing = ["OnTypeFormattingEdit", "LinkedEditingRange"].includes(kind);
    if (editing) this.editingGeneration++;
    const affectsCommands = kind.endsWith("Hierarchy") || editing || semantic || ["CodeLens", "Color", "DocumentHighlight", "DocumentLink", "FoldingRange", "SelectionRange", "Hover", "Definition", "InlineCompletionItem", "CompletionItem", "CodeActions", "InlayHints", "SignatureHelp", "DocumentSymbol", "WorkspaceSymbol", "Reference", "Rename", "Implementation", "Declaration", "TypeDefinition", "DocumentFormattingEdit", "DocumentRangeFormattingEdit"].includes(kind);
    if (affectsCommands) this.publishEditorProviders();
    if (["Color", "DocumentHighlight", "DocumentLink", "FoldingRange"].includes(kind)) refreshInteractions(true);
    return new Disposable(() => {
      subscription?.dispose();
      providers.delete(item);
      if (editing) this.editingGeneration++;
      if (semantic) this.semanticGeneration++;
      if (kind === "CodeLens") this.invalidateLenses();
      if (kind === "InlayHints") this.inlayGeneration++;
      if (affectsCommands) this.publishEditorProviders();
      if (["Color", "DocumentHighlight", "DocumentLink", "FoldingRange"].includes(kind)) refreshInteractions(true);
    });
  }
  publishEditorProviders() {
    for (const [uri, document] of this.documents) {
      const supports = (kind) => [...this.providers.get(kind) ?? []].some(({ selector }) => documentMatches(selector, document));
      const rangeFormatting = supports("DocumentRangeFormattingEdit");
      const rules = [...this.editingRules].filter((r) => r.language === document.languageId);
      const languageConfiguration = rules.length ? Object.assign({}, ...rules.map((r) => r.rules)) : null;
      const onTypeTriggers = [...this.providers.get("OnTypeFormattingEdit") ?? []].filter((p) => documentMatches(p.selector, document)).flatMap((p) => p.triggerCharacters);
      const signatures = [...this.providers.get("SignatureHelp") ?? []].filter((p) => documentMatches(p.selector, document));
      this.send({ method: "dotdir/editorProviders", params: {
        uri,
        hover: supports("Hover"),
        definition: supports("Definition") || supports("DocumentLink"),
        selectionRanges: supports("SelectionRange"),
        inlineCompletion: supports("InlineCompletionItem"),
        completion: supports("CompletionItem"),
        supportedCodeAction: [...this.providers.get("CodeActions") ?? []].filter((p) => documentMatches(p.selector, document)).flatMap((p) => p.codeActionKinds ?? []).map((kind) => kind.value).join(" "),
        references: supports("Reference"),
        rename: supports("Rename"),
        semanticTokens: this.semanticProvider(document)?.mode,
        semanticGeneration: this.semanticGeneration,
        codeLens: supports("CodeLens"),
        lensGeneration: this.lensGeneration,
        inlayHints: supports("InlayHints"),
        inlayGeneration: this.inlayGeneration,
        signatureHelp: signatures.length > 0,
        signatureTriggers: [...new Set(signatures.flatMap((p) => p.triggerCharacters))],
        signatureRetriggers: [...new Set(signatures.flatMap((p) => p.retriggerCharacters))],
        documentSymbols: supports("DocumentSymbol"),
        workspaceSymbols: !!this.providers.get("WorkspaceSymbol")?.size,
        implementation: supports("Implementation"),
        declaration: supports("Declaration"),
        typeDefinition: supports("TypeDefinition"),
        documentColors: supports("Color"),
        callHierarchy: supports("CallHierarchy"),
        typeHierarchy: supports("TypeHierarchy"),
        languageConfiguration,
        onTypeTriggers,
        linkedEditing: supports("LinkedEditingRange"),
        editingGeneration: this.editingGeneration,
        willSave: willSave.listeners.size > 0,
        formatting: supports("DocumentFormattingEdit") || rangeFormatting,
        rangeFormatting
      } });
    }
  }
  semanticProvider(document) {
    let best;
    let score = 0;
    for (const [kind, mode] of [["DocumentRangeSemanticTokens", "range"], ["DocumentSemanticTokens", "full"]]) {
      for (const item of this.providers.get(kind) ?? []) {
        const match = documentScore(item.selector, document);
        if (match > score) {
          best = { mode, provider: item.provider, legend: item.legend };
          score = match;
        }
      }
    }
    return best;
  }
  async inlayHints(uri, range, token) {
    const document = this.documents.get(uri.toString());
    if (!document) return [];
    const providers = [...this.providers.get("InlayHints") ?? []].filter((p) => documentMatches(p.selector, document));
    const replies = await Promise.allSettled(providers.map(async (p) => p.provider.provideInlayHints(document, range, token)));
    if (token.isCancellationRequested) return [];
    if (replies.length && replies.every((reply) => reply.status === "rejected")) throw replies[0].reason;
    return replies.flatMap((reply) => {
      if (reply.status === "fulfilled") return reply.value ?? [];
      console.error(reply.reason);
      return [];
    }).filter((hint) => range.contains(hint.position)).sort((a, b) => a.position.compareTo(b.position));
  }
  async signatureHelp(uri, position, token, context) {
    const document = this.documents.get(uri.toString());
    if (!document) return;
    const matching = [...this.providers.get("SignatureHelp") ?? []].map((item) => ({ item, score: documentScore(item.selector, document) })).filter(({ score }) => score > 0).sort((a, b) => b.score - a.score);
    for (const { item } of matching) {
      if (context.triggerKind === 2 && !(item.triggerCharacters.includes(context.triggerCharacter) || context.isRetrigger && item.retriggerCharacters.includes(context.triggerCharacter))) continue;
      const help = await item.provider.provideSignatureHelp(document, position, token, context);
      if (help?.signatures?.length) return help;
    }
  }
  async symbols(uri, query, token) {
    const document = uri && this.documents.get(uri.toString());
    const providers = [...this.providers.get(uri ? "DocumentSymbol" : "WorkspaceSymbol") ?? []].filter(({ selector }) => !uri || document && documentMatches(selector, document));
    const results = await Promise.allSettled(providers.map(async ({ provider }) => {
      const symbols = uri ? await provider.provideDocumentSymbols(document, token) : await provider.provideWorkspaceSymbols(query, token);
      return { provider, symbols };
    }));
    if (token.isCancellationRequested) return [];
    if (results.length && results.every((r) => r.status === "rejected")) throw results[0].reason;
    return results.flatMap((r) => {
      if (r.status === "fulfilled") return r.value.symbols?.length ? [r.value] : [];
      console.error(r.reason);
      return [];
    });
  }
  async symbolRows(uri, query, token) {
    const groups = await this.symbols(uri, query, token);
    const rows = [];
    const pending = /* @__PURE__ */ new Map();
    for (const { provider, symbols } of groups) {
      const visit = (symbol, parent) => {
        const location = symbol.location;
        const target = location?.uri ?? uri;
        const range = symbol.selectionRange ?? symbol.range ?? location?.range;
        let resolve5;
        if (!uri && provider.resolveWorkspaceSymbol && (!range || range.isEmpty)) {
          resolve5 = ++this.nextSymbol;
          pending.set(resolve5, { provider, symbol });
        }
        if (target && (range || resolve5)) rows.push({
          name: symbol.name,
          container: symbol.containerName || parent,
          uri: target.toString(),
          position: resolve5 ? void 0 : range?.start,
          resolve: resolve5
        });
        for (const child of symbol.children ?? []) visit(child, parent ? parent + "." + symbol.name : symbol.name);
      };
      for (const symbol of symbols) visit(symbol, "");
    }
    if (!uri && !token.isCancellationRequested && this.symbolSearchToken === token) this.symbolsToResolve = pending;
    return rows;
  }
  async navigationTargets(method, uri, position, token) {
    const document = this.documents.get(uri.toString());
    if (!document) throw new Error("Navigation requires an open document");
    const [kind, provide] = navigationProviders[method];
    const providers = [...this.providers.get(kind) ?? []].filter(({ selector }) => documentMatches(selector, document));
    const replies = await Promise.allSettled(providers.map(async ({ provider }) => provider[provide](document, position, token)));
    if (token.isCancellationRequested) return [];
    if (replies.length && replies.every((reply) => reply.status === "rejected")) throw replies[0].reason;
    return replies.flatMap((reply) => {
      if (reply.status === "fulfilled") return reply.value ?? [];
      console.error(reply.reason);
      return [];
    });
  }
  async formatDocument(uri, range, options, token) {
    const document = this.documents.get(uri.toString());
    if (!document) throw new Error("Formatting requires an open document");
    const matching = (kind) => [...this.providers.get(kind) ?? []].find((item) => documentMatches(item.selector, document))?.provider;
    if (!range) {
      const provider2 = matching("DocumentFormattingEdit");
      if (provider2) return await provider2.provideDocumentFormattingEdits(document, options, token) ?? [];
      range = new Range(new Position(0, 0), document.positionAt(document.text.length));
    }
    const provider = matching("DocumentRangeFormattingEdit");
    if (!provider) throw new Error("No matching formatter for this document");
    return await provider.provideDocumentRangeFormattingEdits(document, range, options, token) ?? [];
  }
  async symbolRequest(method, params, token) {
    const document = this.documents.get(params.textDocument.uri);
    const position = new Position(params.position.line, params.position.character);
    const references = method === "textDocument/references";
    const baseline = workspaceBaseline(this.documents);
    for (const { selector, provider } of this.providers.get(references ? "Reference" : "Rename") ?? []) {
      if (!documentMatches(selector, document)) continue;
      if (references) {
        const locations = await provider.provideReferences(document, position, params.context, token);
        if (locations) return locations.map(({ uri, range }) => ({ uri: uri.toString(), range }));
        continue;
      }
      if (method === "textDocument/prepareRename") {
        const prepared = await provider.prepareRename?.(document, position, token);
        if (!prepared) return null;
        return prepared.placeholder ?? document.getText(prepared.range ?? prepared);
      }
      const edit = await provider.provideRenameEdits(document, position, params.newName, token);
      if (!edit) continue;
      return workspaceFiles(edit, this.documents, baseline);
    }
    throw new Error(references ? "No references provider for this symbol" : "This symbol cannot be renamed");
  }
  publish(uri) {
    const document = this.documents.get(uri);
    if (!document) return;
    const diagnostics = ownDiagnostics(uri).map(({ range, message, severity, code, source, tags, relatedInformation }) => ({
      range,
      message,
      severity: severity === void 0 ? void 0 : severity + 1,
      code: typeof code === "object" ? code?.value : code,
      source,
      tags,
      relatedInformation: relatedInformation?.map((item) => ({
        message: item.message,
        location: { uri: item.location.uri.toString(), range: item.location.range }
      }))
    }));
    this.send({ method: "textDocument/publishDiagnostics", params: { uri, version: document.version, diagnostics } });
  }
  async collectCodeActions(document, range, token, only) {
    const uri = document.uri.toString();
    const version = document.version;
    const diagnostics = getDiagnostics(uri).filter((item) => !item.range.end.isBefore(range.start) && !item.range.start.isAfter(range.end));
    const baseline = workspaceBaseline(this.documents);
    const result = [];
    for (const { selector, provider, codeActionKinds } of this.providers.get("CodeActions") ?? []) {
      if (!documentMatches(selector, document)) continue;
      if (only && codeActionKinds && !codeActionKinds.some((kind) => only.intersects(kind))) continue;
      const items = await provider.provideCodeActions(document, range, { diagnostics, only, triggerKind: 1 }, token);
      if (token.isCancellationRequested || document.version !== version) return [];
      for (const action of items ?? []) {
        if (only && (!action.kind || !only.contains(action.kind))) continue;
        if (!action.title || action.disabled || !action.edit && !action.command && !provider.resolveCodeAction) continue;
        result.push({ action, provider, baseline });
      }
    }
    return result;
  }
  async listCodeActions(params, token) {
    const uri = params.textDocument.uri;
    const document = this.documents.get(uri);
    if (!document || document.version !== params.version) return [];
    const entries = await this.collectCodeActions(document, makeRange(params.range), token);
    if (token.isCancellationRequested || document.version !== params.version) return [];
    const actions = /* @__PURE__ */ new Map();
    this.codeActions.set(uri, actions);
    return entries.map((entry) => {
      const id = ++this.nextCodeAction;
      actions.set(id, entry);
      const { action } = entry;
      return {
        title: action.title,
        kind: action.kind?.value,
        isPreferred: action.isPreferred,
        data: { uri, version: params.version, id }
      };
    });
  }
  async sourceAction(options) {
    const command = this.commandRequest;
    const document = command?.document;
    if (!document || document !== this.editor?.document) return;
    const version = document.version;
    const kind = typeof options?.kind === "string" ? options.kind : "source";
    const only = new api.CodeActionKind(kind);
    const entries = api.CodeActionKind.Source.contains(only) ? await this.collectCodeActions(document, this.editor.selection, command.token, only) : [];
    if (command.token.isCancellationRequested) return;
    const choices = entries.filter(({ action }) => options?.preferred !== true || action.isPreferred);
    if (!choices.length) {
      command.result = { type: "status", message: "No source actions available for " + kind };
      return;
    }
    const apply = typeof options?.apply === "string" ? options.apply.toLowerCase() : "never";
    const selected = apply === "first" || apply === "ifsingle" && choices.length === 1 ? choices[0] : (await showQuickPick(
      choices.map((entry) => ({ label: entry.action.title, entry })),
      { placeHolder: "Select a source action" },
      command.token
    ))?.entry;
    if (selected) await this.applyCodeAction(document, version, selected, command.token);
  }
  async performCodeAction({ uri, version, id }, token) {
    const pending = this.codeActions.get(uri)?.get(id);
    const document = this.documents.get(uri);
    if (!pending || document?.version !== version) throw new Error("Code action expired. Open Code Actions again.");
    await this.applyCodeAction(document, version, pending, token);
  }
  async applyCodeAction(document, version, pending, token) {
    let { action, provider, baseline } = pending;
    if (this.commandRequest) this.commandRequest.baseline = baseline;
    if (!action.edit && typeof action.command !== "string" && provider.resolveCodeAction) {
      action = await provider.resolveCodeAction(action, token) ?? action;
    }
    if (action.disabled || token.isCancellationRequested || document.version !== version) throw new Error("Code action expired");
    const command = typeof action.command === "string" ? action : action.command;
    if (!action.edit && !command) throw new Error("The provider returned no edit or command");
    if (action.edit) await this.applyWorkspaceEdit(action.edit, baseline);
    if (command) await this.commands.executeCommand(command.command, ...command.arguments ?? []);
  }
  async applyWorkspaceEdit(edit, baseline) {
    const command = this.commandRequest;
    const rename = messageContext.getStore()?.rename;
    if (!rename && !command?.document) throw new Error("Workspace edits require an active extension command, code action or file rename");
    const files = await workspaceFiles(edit, this.documents, baseline);
    if (!files.length) return;
    for (const file2 of files) {
      if (file2.edits && !this.documents.has(file2.uri)) this.beforeWorkspaceWrite.fire(Uri.parse(file2.uri).fsPath);
    }
    const id = "workspace-edit:" + ++this.nextEdit;
    const ack = new Promise((resolve5) => this.editReplies.set(id, resolve5));
    this.send({ id, method: "dotdir/workspaceEdit", params: {
      ...rename ? { rename: rename.id } : { command: command.id, uri: command.document.uri.toString(), version: command.document.version },
      files
    } });
    const result = await ack;
    if (!Array.isArray(result)) throw new Error(result?.error ?? "Workspace edit was rejected");
    for (const { uri, version, text } of result) {
      await this.handle("textDocument/didChange", { textDocument: { uri, version }, contentChanges: [{ text }] });
    }
    (rename ?? command).baseline = workspaceBaseline(this.documents);
  }
  trackRenameTask(task) {
    messageContext.getStore()?.rename?.tasks.push(Promise.resolve(task));
    return task;
  }
  fileOperationEvent(emitter) {
    return (listener, receiver, subscriptions) => {
      const registration = emitter.event(listener, receiver);
      const publish = () => this.send({ method: "dotdir/renameListener", params: {
        active: !!(this.renamed.listeners.size || this.willRename.listeners.size),
        create: !!(this.created.listeners.size || this.willCreate.listeners.size),
        delete: !!(this.deleted.listeners.size || this.willDelete.listeners.size)
      } });
      if (emitter.listeners.size === 1) publish();
      const disposable = new Disposable(() => {
        registration.dispose();
        if (!emitter.listeners.size) publish();
      });
      subscriptions?.push(disposable);
      return disposable;
    };
  }
  async prepareRename(files, token) {
    if (this.renamed.listeners.size) {
      const dirty = [...this.documents.values()].filter((doc) => doc.isDirty);
      const documents = dirty.length ? dirty : [...this.documents.values()].slice(0, 1);
      await Promise.all(documents.map((doc) => this.symbols(doc.uri, "", token)));
    }
    const paths = files.map(({ oldUri, newUri }) => ({ oldUri: Uri.parse(oldUri), newUri: Uri.parse(newUri) }));
    return this.prepareFileEdits(this.willRename, paths, token);
  }
  async prepareFileEdits(emitter, paths, token, documents = this.documents) {
    if (token.isCancellationRequested || !emitter.listeners.size) return [];
    const baseline = workspaceBaseline(documents);
    const pending = [];
    for (const listener of emitter.listeners) {
      let dispatching = true;
      const waitUntil = (value) => {
        if (!dispatching) throw new Error("waitUntil must be called during file event dispatch");
        pending.push(Promise.resolve(value).then((edit) => {
          if (!(edit instanceof WorkspaceEdit)) return [];
          if (edit.operations.some((op) => !op.text)) throw new Error("File event participants must return text edits");
          return workspaceFiles(edit, documents, baseline);
        }));
      };
      try {
        Promise.resolve(listener({ files: paths, token, waitUntil })).catch(console.error);
      } catch (error) {
        console.error(error);
      } finally {
        dispatching = false;
      }
    }
    let cancel;
    const cancelled = new Promise((resolve5) => {
      cancel = token.onCancellationRequested(() => resolve5([]));
    });
    try {
      const results = await Promise.race([Promise.allSettled(pending), cancelled]);
      return results.flatMap((result) => {
        if (result.status === "fulfilled") return result.value;
        console.error(result.reason);
        return [];
      });
    } finally {
      cancel.dispose();
    }
  }
  async didRenameFiles(id, files) {
    if (!this.renamed.listeners.size) return;
    const event = { files: files.map(({ oldUri, newUri }) => ({ oldUri: Uri.parse(oldUri), newUri: Uri.parse(newUri) })) };
    const rename = { id, baseline: workspaceBaseline(this.documents), tasks: [] };
    await messageContext.run({ command: id, rename }, async () => {
      for (const listener of this.renamed.listeners) {
        this.trackRenameTask(Promise.resolve().then(() => listener(event)));
      }
      while (rename.tasks.length) {
        const results = await Promise.allSettled(rename.tasks.splice(0));
        for (const result of results) if (result.status === "rejected") console.error(result.reason);
      }
    });
  }
  send(message) {
    if (this.disconnected) return;
    const body = JSON.stringify({ jsonrpc: "2.0", ...message });
    const length = Buffer.byteLength(body);
    if (length > 64 * 1024 * 1024) throw new Error("Extension message exceeds the 64 MiB transport limit");
    protocol("Content-Length: " + length + "\r\n\r\n" + body);
  }
  stop() {
    return this.stopping ??= Promise.resolve().then(async () => {
      for (const watcher of this.readers) watcher.close();
      this.readers.clear();
      await this.deactivate?.();
    });
  }
  start(activateExtension) {
    let bytes = Buffer.alloc(0);
    let size;
    let queue = Promise.resolve();
    let commands = Promise.resolve();
    process.stdin.on("data", (chunk) => {
      bytes = Buffer.concat([bytes, chunk]);
      while (true) {
        if (size === void 0) {
          const end = bytes.indexOf("\r\n\r\n");
          if (end < 0) {
            if (bytes.length > 8192) process.exit(1);
            return;
          }
          size = Number(/Content-Length:\s*(\d+)/i.exec(bytes.subarray(0, end).toString())?.[1]);
          if (!Number.isSafeInteger(size) || size > 128 * 1024 * 1024) {
            process.exit(1);
          }
          bytes = bytes.subarray(end + 4);
        }
        if (bytes.length < size) return;
        const message = JSON.parse(bytes.subarray(0, size).toString());
        bytes = bytes.subarray(size);
        size = void 0;
        if (message.method === void 0) {
          if (this.editReplies.has(message.id)) {
            this.editReplies.get(message.id)(message.result);
            this.editReplies.delete(message.id);
          }
        } else if (message.method === "dotdir/promptEvent") {
          visibleQuickInput?.receive(message.params);
        } else if (message.method === "dotdir/window") {
          receiveServiceFrame(message.params);
        } else if (message.method === "dotdir/cancelProgress") {
          progressTasks.get(message.params.id)?.();
        } else if (message.method === "dotdir/messageChoice") {
          messageReplies.get(message.params.id)?.(message.params.choice);
        } else if (message.method === "dotdir/filesystem") {
          void receiveFilesystem(servicePayload(message.params));
        } else if (message.method === "$/cancelRequest") {
          this.requests.get(message.params.id)?.cancel();
        } else if (message.method === "exit") {
          process.exit();
        } else {
          const dispatch = () => this.dispatch(message, activateExtension).catch((error) => console.error(error));
          if (message.method === "dotdir/executeCommand" || message.method === "dotdir/performCodeAction") {
            commands = Promise.all([queue, commands]).then(dispatch);
          } else if (message.method === "textDocument/onTypeFormatting" || message.method === "textDocument/linkedEditingRange") {
            void queue.then(dispatch);
          } else {
            queue = queue.then(dispatch);
          }
        }
      }
    });
    const disconnect = () => {
      if (this.disconnected) return;
      this.disconnected = true;
      setTimeout(() => process.exit(), 700).unref();
      void this.stop().catch((error) => console.error(error)).finally(() => process.exit());
    };
    process.stdin.on("end", disconnect);
    process.stdout.on("error", disconnect);
  }
  async dispatch({ id, method, params }, activateExtension) {
    const token = id === void 0 ? void 0 : new CancellationTokenSource();
    if (token) this.requests.set(id, token);
    const isCommand = method === "dotdir/executeCommand" || method === "dotdir/performCodeAction";
    if (isCommand) this.commandRequest = { id, token: token.token, baseline: workspaceBaseline(this.documents) };
    try {
      const result = await messageContext.run(
        { command: id },
        () => this.handle(method, params, token?.token, activateExtension)
      );
      if (id !== void 0) this.send({ id, result: result ?? null });
    } catch (error) {
      if (id !== void 0) {
        const { message, stack } = errorDetails(error);
        this.send({ id, error: { code: -32603, message, data: { stack } } });
      } else this.send({ method: "window/logMessage", params: { type: 1, message: String(error?.stack ?? error) } });
    } finally {
      if (isCommand) this.commandRequest = void 0;
      if (token) {
        this.requests.delete(id);
        token.dispose();
      }
    }
  }
  publishCommands() {
    if (!this.activated || this.commandsQueued) return;
    this.commandsQueued = true;
    queueMicrotask(() => {
      this.commandsQueued = false;
      this.send({ method: "dotdir/commandsChanged", params: { commands: this.registeredCommands() } });
    });
  }
  async activate(activateExtension) {
    if (!this.activating) {
      this.activating = messageContext.run({ activating: true }, () => Promise.resolve().then(() => activateExtension(this.request, this.context(this.request))));
      try {
        await this.activating;
        this.activated = true;
        this.publishCommands();
      } catch (error) {
        this.send({ method: "dotdir/activationFailed", params: errorDetails(error) });
      }
    }
  }
  async handle(method, params, token, activateExtension) {
    if (method === "initialize") {
      this.request = params.initializationOptions;
      publishCommandCatalog();
      this.configuration = this.request.configuration;
      this.configurationOverrides = this.request.configurationOverrides;
      this.folders = (params.workspaceFolders ?? []).map((folder, index) => ({ uri: Uri.parse(folder.uri), name: folder.name, index }));
      return { capabilities: {
        textDocumentSync: { openClose: true, change: 2, save: { includeText: false } },
        hoverProvider: true,
        completionProvider: {},
        definitionProvider: true,
        implementationProvider: true,
        declarationProvider: true,
        typeDefinitionProvider: true
      } };
    }
    if (method === "dotdir/configurationChanged" || method === "dotdir/userConfigurationChanged") {
      this.setConfiguration(params, method === "dotdir/userConfigurationChanged");
      return;
    }
    if (method === "dotdir/willSave") {
      const document2 = this.documents.get(params.textDocument.uri);
      if (document2?.version !== params.textDocument.version) return [];
      return collectSaveEdits(document2);
    }
    if (method === "dotdir/prepareCreate" || method === "dotdir/prepareDelete") {
      return this.prepareFileEdits(
        method.endsWith("Create") ? this.willCreate : this.willDelete,
        params.files.map((uri) => Uri.parse(uri)),
        token
      );
    }
    if (method === "dotdir/didCreate" || method === "dotdir/didDelete") {
      (method.endsWith("Create") ? this.created : this.deleted).fire({ files: params.files.map((uri) => Uri.parse(uri)) });
      return null;
    }
    if (method === "dotdir/prepareRename") return this.prepareRename(params.files, token);
    if (method === "dotdir/didRenameFiles") return this.didRenameFiles(messageContext.getStore().command, params.files);
    if (method === "dotdir/restorePanel") return restorePanel(params, () => this.activate(activateExtension));
    if (method === "dotdir/uriCallback") {
      await this.activate(activateExtension);
      return deliverCallback(params.extension, params.uri);
    }
    if (method === "dotdir/activate") return this.activate(activateExtension);
    if (method === "dotdir/closeVirtualDocument") {
      this.virtualViews.delete(params.view);
      return;
    }
    if (method === "shutdown") {
      await this.stop();
      return;
    }
    if (method === "textDocument/didOpen") {
      const item = params.textDocument;
      const uri = Uri.parse(item.uri);
      const document2 = new TextDocument({ ...item, uri, fileName: uri.fsPath });
      const session = this;
      const previousTab = this.tabGroup.activeTab;
      const tab = {
        input: new TabInputText(uri),
        group: this.tabGroup,
        get isActive() {
          return session.editor?.document === document2;
        },
        get isDirty() {
          return document2.isDirty;
        }
      };
      this.documents.set(item.uri, document2);
      if (ownDiagnostics(item.uri).length) this.publish(item.uri);
      publishCommandCatalog();
      this.tabs.set(item.uri, tab);
      this.editor = this.textEditor(document2, new Selection(0, 0, 0, 0));
      if (this.activated) this.open.fire(document2);
      else await this.activate(activateExtension);
      if (!this.activated) return;
      if (!liveEditors) this.tabsChanged.fire({ opened: [tab], closed: [], changed: previousTab ? [previousTab] : [] });
      if (!liveEditors) this.visibleEditorsChanged.fire(this.visibleEditors());
      if (!liveEditors) this.active.fire(this.editor);
      this.publishEditorProviders();
      this.send({ method: "dotdir/documentReady", params: { uri: item.uri } });
      return;
    }
    if (method === "textDocument/didChange") {
      const document2 = this.documents.get(params.textDocument.uri);
      if (!document2 || document2.version >= params.textDocument.version) return;
      this.codeActions.delete(params.textDocument.uri);
      this.completionLists.delete(params.textDocument.uri);
      const contentChanges = params.contentChanges.map(({ range, text }) => {
        const start = range ? document2.offsetAt(range.start) : 0;
        const end = range ? document2.offsetAt(range.end) : document2.text.length;
        const change = { text, range: range ? makeRange(range) : new Range(document2.positionAt(0), document2.positionAt(end)), rangeOffset: start, rangeLength: end - start };
        document2.update(document2.text.slice(0, start) + text + document2.text.slice(end), params.textDocument.version);
        return change;
      });
      document2.isDirty = true;
      this.change.fire({ document: document2, contentChanges, reason: changeReason(params.dotdirHistory) });
      refreshInteractions();
      return;
    }
    if (method === "textDocument/didSave") {
      const document2 = this.documents.get(params.textDocument.uri);
      if (document2) {
        document2.isDirty = false;
        this.save.fire(document2);
      }
      return;
    }
    if (method === "textDocument/didClose") {
      const { uri } = params.textDocument;
      const document2 = this.documents.get(uri);
      const tab = this.tabs.get(uri);
      if (!document2 || !tab) return;
      this.documents.delete(uri);
      this.lenses.delete(uri);
      publishCommandCatalog();
      this.tabs.delete(uri);
      this.codeActions.delete(uri);
      this.completionLists.delete(uri);
      document2.isClosed = true;
      this.close.fire(document2);
      const activeChanged = this.editor?.document === document2;
      if (activeChanged) {
        const next = [...this.documents.values()].at(-1);
        this.editor = next && this.textEditor(next, new Selection(0, 0, 0, 0));
      }
      const activeTab = this.tabGroup.activeTab;
      if (!liveEditors) this.tabsChanged.fire({ opened: [], closed: [tab], changed: activeChanged && activeTab ? [activeTab] : [] });
      if (!liveEditors) this.visibleEditorsChanged.fire(this.visibleEditors());
      if (activeChanged && !liveEditors) this.active.fire(this.editor);
      return;
    }
    if (method === "dotdir/executeCommand" || method === "dotdir/performCodeAction") {
      await this.activating;
      const document2 = this.documents.get(params.textDocument.uri);
      if (!document2) throw new Error("The editor document is no longer open");
      const { anchor, active } = params;
      const selection = new Selection(anchor.line, anchor.character, active.line, active.character);
      const changed = this.editor?.document !== document2;
      this.commandRequest.document = document2;
      this.editor = this.textEditor(document2, selection);
      if (changed && !liveEditors) this.active.fire(this.editor);
      if (method === "dotdir/performCodeAction") await this.performCodeAction(params.action, token);
      else if (params.command === "dotdir.runLens") await this.runLens(document2, params.lens);
      else if (params.command === "dotdir.colorPresentation") await chooseColor(this.editor, token);
      else if (params.command.startsWith("dotdir.hierarchy.") && Object.hasOwn(hierarchyDirections, params.command.slice(17)))
        await browseHierarchy(this, params.command.slice(17), document2, selection.active, token);
      else await this.commands.executeCommand(params.command, ...desktopCommandArguments(params.arguments ?? []));
      const result = this.commandRequest.result;
      return result && { ...result, documentVersion: document2.version };
    }
    if (method === "dotdir/openNavigationTarget") {
      const uri = Uri.parse(params.uri);
      if (!this.contentProviders.has(uri.scheme)) return false;
      const { line, character } = params.range.start;
      await this.showTextDocument(uri, { viewColumn: -2, preserveFocus: false, selection: new Range(line, character, line, character) });
      return true;
    }
    if (method === "dotdir/acceptInline") {
      const command = this.inlineCommands.get(params.id);
      this.inlineCommands.delete(params.id);
      if (command) await this.commands.executeCommand(command.command, ...command.arguments ?? []);
      return null;
    }
    if (method === "textDocument/inlineCompletion") {
      await this.activating;
      const doc = this.documents.get(params.textDocument.uri);
      if (!doc) return [];
      const version = doc.version, position2 = new Position(params.position.line, params.position.character);
      const context = { triggerKind: params.context.triggerKind - 1, selectedCompletionInfo: void 0 };
      const results = [];
      const providers = this.providers.get("InlineCompletionItem") ?? [];
      for (const entry of providers) {
        if (!documentMatches(entry.selector, doc)) continue;
        const result = await entry.provider.provideInlineCompletionItems(doc, position2, context, token);
        if (token.isCancellationRequested || doc.version !== version) return [];
        if (!providers.has(entry)) continue;
        for (const item of result?.items ?? result ?? []) {
          const snippet = typeof item.insertText?.value === "string";
          let command;
          if (item.command) {
            const id = ++this.nextInline;
            this.inlineCommands.set(id, item.command);
            if (this.inlineCommands.size > 512) this.inlineCommands.delete(this.inlineCommands.keys().next().value);
            command = { title: "", command: "dotdir.acceptInline", arguments: [id] };
          }
          results.push({ insertText: snippet ? item.insertText.value : item.insertText, insertTextFormat: snippet ? 2 : 1, filterText: item.filterText, range: item.range, command });
        }
      }
      return results;
    }
    if (method === "dotdir/semanticTokens") {
      await this.activating;
      const document2 = this.documents.get(params.textDocument.uri);
      const entry = document2 && this.semanticProvider(document2);
      if (!entry || document2.version !== params.version || this.semanticGeneration !== params.generation) return null;
      const { provider, legend, mode } = entry;
      const ticket = {};
      if (mode === "full") this.semanticRequests.set(document2, ticket);
      const current2 = () => !token.isCancellationRequested && this.documents.get(params.textDocument.uri) === document2 && document2.version === params.version && this.semanticGeneration === params.generation && (mode === "range" || this.semanticRequests.get(document2) === ticket);
      if (!current2()) return null;
      const previous = this.semanticCache.get(document2);
      let value;
      if (mode === "range") {
        value = await provider.provideDocumentRangeSemanticTokens(document2, makeRange(params.range), token);
      } else {
        if (previous?.generation === params.generation && previous.provider === provider && provider.provideDocumentSemanticTokensEdits) {
          try {
            const delta = await provider.provideDocumentSemanticTokensEdits(document2, previous.id, token);
            if (!current2()) return null;
            if (delta?.edits !== void 0) {
              const data2 = patchSemanticTokens(previous.data, delta.edits, legend);
              if (data2) value = { data: data2, resultId: delta.resultId };
            } else if (delta?.data) value = delta;
          } catch (error) {
            if (!current2()) return null;
            console.warn("Requesting full semantic tokens after failed incremental update", error);
          }
        }
        if (!value) value = await provider.provideDocumentSemanticTokens(document2, token);
      }
      if (!current2()) return null;
      const data = Array.from(value?.data ?? []);
      if (mode === "full") {
        if (typeof value?.resultId === "string" && data.length % 5 === 0)
          this.semanticCache.set(document2, { provider, generation: params.generation, id: value.resultId, data });
        else this.semanticCache.delete(document2);
      }
      return { language: document2.languageId, legend, data };
    }
    if (method === "dotdir/visibleLenses") {
      await this.activating;
      return this.visibleLenses(params, token);
    }
    if (method === "textDocument/inlayHint") {
      await this.activating;
      const hints = await this.inlayHints(params.textDocument.uri, makeRange(params.range), token);
      return hints.map((hint) => ({
        position: hint.position,
        kind: hint.kind,
        label: typeof hint.label === "string" ? hint.label : hint.label.map((part) => part.value).join(""),
        paddingLeft: !!hint.paddingLeft,
        paddingRight: !!hint.paddingRight
      }));
    }
    if (method === "textDocument/signatureHelp") {
      await this.activating;
      const uri = params.textDocument.uri;
      const doc = this.documents.get(uri);
      if (!doc) return null;
      const context = params.context ?? { triggerKind: 1, isRetrigger: false };
      const previous = context.isRetrigger ? this.signatures.get(doc)?.help : void 0;
      if (previous) context.activeSignatureHelp = previous;
      const current2 = { help: previous };
      this.signatures.set(doc, current2);
      const help = await this.signatureHelp(uri, new Position(params.position.line, params.position.character), token, context);
      current2.help = help;
      if (!help) return null;
      const signature = help.signatures[help.activeSignature ?? 0] ?? help.signatures[0];
      const parameter = signature.parameters?.[signature.activeParameter ?? help.activeParameter ?? 0]?.label;
      const label = signature.label;
      const start = typeof parameter === "string" ? label.indexOf(parameter, label.indexOf("(") + 1) : -1;
      const span = Array.isArray(parameter) ? parameter : start < 0 ? void 0 : [start, start + parameter.length];
      return { label, highlight: span?.map((offset) => Buffer.byteLength(label.slice(0, offset))) };
    }
    if (method === "dotdir/documentSymbols" || method === "dotdir/workspaceSymbols") {
      await this.activating;
      if (method === "dotdir/workspaceSymbols") this.symbolSearchToken = token;
      return this.symbolRows(params.textDocument?.uri, params.query, token);
    }
    if (method === "dotdir/resolveWorkspaceSymbol") {
      const entry = this.symbolsToResolve.get(params.id);
      if (!entry) throw new Error("Search results changed. Search again.");
      const symbol = await entry.provider.resolveWorkspaceSymbol(entry.symbol, token) ?? entry.symbol;
      if (!symbol.location?.range) throw new Error("The provider returned no symbol location");
      return { uri: symbol.location.uri.toString(), range: symbol.location.range };
    }
    if (Object.hasOwn(navigationProviders, method)) {
      await this.activating;
      const targets = await this.navigationTargets(
        method,
        params.textDocument.uri,
        new Position(params.position.line, params.position.character),
        token
      );
      return targets.map((item) => item.targetUri ? { uri: item.targetUri.toString(), range: item.targetSelectionRange ?? item.targetRange } : { uri: item.uri.toString(), range: item.range });
    }
    if (method === "textDocument/onTypeFormatting" || method === "textDocument/linkedEditingRange") {
      await this.activating;
      const doc = this.documents.get(params.textDocument.uri);
      if (!doc) return null;
      const version = doc.version;
      const format = method === "textDocument/onTypeFormatting";
      const kind2 = format ? "OnTypeFormattingEdit" : "LinkedEditingRange";
      for (const item of this.providers.get(kind2) ?? []) {
        if (!documentMatches(item.selector, doc) || format && !item.triggerCharacters.includes(params.ch)) continue;
        const position2 = new Position(params.position.line, params.position.character);
        const result = format ? await item.provider.provideOnTypeFormattingEdits(doc, position2, params.ch, params.options, token) : await item.provider.provideLinkedEditingRanges(doc, position2, token);
        if (token.isCancellationRequested || doc.version !== version || this.documents.get(params.textDocument.uri) !== doc) return null;
        if (result) return format ? result : { ranges: result.ranges, wordPattern: editingPattern(result.wordPattern) };
      }
      return null;
    }
    if (method === "textDocument/formatting" || method === "textDocument/rangeFormatting") {
      await this.activating;
      return this.formatDocument(params.textDocument.uri, params.range && makeRange(params.range), params.options, token);
    }
    if (["textDocument/references", "textDocument/prepareRename", "dotdir/renameSymbol"].includes(method)) {
      await this.activating;
      return this.symbolRequest(method, params, token);
    }
    if (method === "textDocument/codeAction") {
      await this.activating;
      return this.listCodeActions(params, token);
    }
    if (method === "completionItem/resolve") {
      const { uri, list, index } = params.data ?? {};
      const batch = this.completionLists.get(uri);
      if (!batch || batch.id !== list || !batch.items[index]) return null;
      const item = batch.items[index];
      if (!batch.resolved.has(index)) {
        batch.resolved.set(index, Promise.resolve(batch.provider.resolveCompletionItem(item, token)).then((resolved2) => wireCompletionItem(resolved2 ?? item)).catch((error) => {
          batch.resolved.delete(index);
          throw error;
        }));
      }
      const resolved = await batch.resolved.get(index);
      return this.completionLists.get(uri) === batch && !token.isCancellationRequested ? resolved : null;
    }
    if (method === "dotdir/selectionRanges") {
      const doc = this.documents.get(params.textDocument.uri);
      if (!doc) return [];
      const version = doc.version;
      for (const { selector, provider: p } of this.providers.get("SelectionRange") ?? []) {
        if (!documentMatches(selector, doc)) continue;
        const result = await p.provideSelectionRanges(doc, [asPoint(params.position)], token);
        if (token.isCancellationRequested || doc.version !== version) return [];
        const ranges = [], seen = /* @__PURE__ */ new Set();
        for (let node = result?.[0]; node && !seen.has(node) && ranges.length < 256; node = node.parent) {
          seen.add(node);
          ranges.push(node.range);
        }
        if (ranges.length) return ranges;
      }
      return [];
    }
    const selected = providerKinds.get(method);
    if (!selected) return;
    await this.activating;
    const document = this.documents.get(params.textDocument.uri);
    if (!document) return;
    const [kind, action] = selected;
    const position = new Position(params.position.line, params.position.character);
    if (kind === "Definition" && this.providers.has("DocumentLink")) {
      const link = await linkedDefinition(document, position, token);
      if (link) return link;
    }
    if (kind === "CompletionItem") this.completionLists.delete(params.textDocument.uri);
    for (const { selector, provider, triggerCharacters } of this.providers.get(kind) ?? []) {
      if (!documentMatches(selector, document)) continue;
      let context = { triggerKind: (params.context?.triggerKind ?? 1) - 1, triggerCharacter: params.context?.triggerCharacter };
      if (kind === "CompletionItem" && context.triggerKind === 1 && !triggerCharacters.includes(context.triggerCharacter)) {
        context = { triggerKind: 0 };
      }
      const result = await provider[action](document, position, token, context);
      if (result == null) continue;
      if (kind !== "CompletionItem") return languageResult(kind, result);
      const items = Array.isArray(result) ? result : result.items;
      const uri = params.textDocument.uri;
      const list = ++this.nextCompletionList;
      const canResolve = typeof provider.resolveCompletionItem === "function";
      if (canResolve) this.completionLists.set(uri, { id: list, provider, items, resolved: /* @__PURE__ */ new Map() });
      return { isIncomplete: !!result.isIncomplete, items: items.map((item, index) => ({
        ...wireCompletionItem(item),
        data: canResolve ? { uri, list, index } : void 0
      })) };
    }
  }
};
function makeRange({ start, end }) {
  return new Range(start.line, start.character, end.line, end.character);
}
function languageResult(kind, result) {
  if (kind === "Hover") {
    const contents = Array.isArray(result.contents) ? result.contents : [result.contents];
    return { contents: { kind: "markdown", value: contents.map((item) => {
      if (typeof item === "string") return item;
      return item.language ? "\n```" + item.language + "\n" + item.value + "\n```\n" : item.value;
    }).join("\n\n") }, range: result.range };
  }
  if (kind === "Definition") {
    const location = (item) => item.targetUri ? { ...item, targetUri: item.targetUri.toString() } : { uri: item.uri.toString(), range: item.range };
    return Array.isArray(result) ? result.map(location) : location(result);
  }
}
function wireCompletionItem(item) {
  const label = typeof item.label === "string" ? item.label : item.label.label;
  const snippet = typeof item.insertText?.value === "string";
  const insertText = snippet ? item.insertText.value : item.insertText;
  const replacement = insertText ?? label;
  const textEdit = item.range?.inserting ? { insert: item.range.inserting, replace: item.range.replacing, newText: replacement } : item.range && { range: item.range, newText: replacement };
  return {
    label,
    kind: item.kind === void 0 ? void 0 : item.kind + 1,
    detail: item.detail,
    documentation: typeof item.documentation === "object" ? { kind: "markdown", value: item.documentation.value } : item.documentation,
    insertText,
    insertTextFormat: snippet ? 2 : 1,
    sortText: item.sortText,
    filterText: item.filterText,
    preselect: item.preselect,
    textEdit: item.textEdit ?? textEdit,
    additionalTextEdits: item.additionalTextEdits,
    commitCharacters: item.commitCharacters
  };
}

// src/command_providers.mjs
var commandProviders = /* @__PURE__ */ new Map();
var providerJobs = /* @__PURE__ */ new Map();
var nextProvider = 0;
var publishedProviders = "[]";
function commandProvider(kind) {
  return (selector, provider, ...args) => {
    const owner = commandLog.getStore() ?? current?.extensionId;
    if (!owner) throw Error("Missing extension identity for editor provider");
    const handle = ++nextProvider;
    const session = new LanguageSession(api, true);
    session.applyWorkspaceEdit = async (edit, baseline) => {
      if (!await applyBackgroundText(edit, baseline)) throw Error("Workspace edit rejected");
    };
    session.publishEditorProviders = () => publishCommandProviders();
    const entry = { handle, owner, kind, selector, provider, session };
    entry.interactions = {};
    for (const method of [
      "provideDocumentHighlights",
      "provideDocumentLinks",
      "resolveDocumentLink",
      "provideFoldingRanges",
      "provideDocumentColors",
      "provideColorPresentations"
    ]) {
      if (typeof provider[method] === "function")
        entry.interactions[method] = (...args2) => commandLog.run(owner, () => provider[method](...args2));
    }
    commandProviders.set(handle, entry);
    let registration;
    const dispose = () => {
      if (!commandProviders.delete(handle)) return;
      for (const job of providerJobs.values()) if (job.entry === entry) job.source.cancel();
      registration?.dispose();
      publishCommandProviders();
    };
    entry.dispose = dispose;
    try {
      registration = kind === "Configuration" ? session.configure(selector, provider) : session.register(kind, selector, provider, args);
      publishCommandProviders();
    } catch (error) {
      dispose();
      throw error;
    }
    return new Disposable(dispose);
  };
}
function publishCommandProviders() {
  const docs = [];
  for (const { handle, owner, selector, session } of commandProviders.values()) {
    const next = /* @__PURE__ */ new Map();
    for (const { document } of liveEditors?.visible ?? []) {
      if (documentMatches(selector, document)) next.set(document.uri.toString(), document);
    }
    for (const [uri, doc] of session.documents) if (next.get(uri) !== doc) {
      session.semanticCache.delete(doc);
      session.semanticRequests.delete(doc);
      session.signatures.delete(doc);
      session.lenses.delete(uri);
      session.codeActions.delete(uri);
      session.completionLists.delete(uri);
    }
    session.documents = next;
    session.send = ({ params }) => {
      const doc = next.get(params.uri);
      docs.push({ handle, owner, uri: params.uri, revision: documentRevisions.get(doc), providers: { ...params, willSave: false } });
    };
    LanguageSession.prototype.publishEditorProviders.call(session);
  }
  const key = JSON.stringify(docs);
  if (key !== publishedProviders) {
    publishedProviders = key;
    windowEvent({ kind: "editorRegistrations", docs });
  }
}
async function commandProviderRequest(event) {
  const { id, handle, uri, revision, method, params } = event;
  if (event.cancel) {
    providerJobs.get(id)?.source.cancel();
    return;
  }
  const entry = commandProviders.get(handle);
  const source = new CancellationTokenSource();
  providerJobs.set(id, { entry, source });
  try {
    const doc = entry?.session.documents.get(uri);
    if (!doc || documentRevisions.get(doc) !== revision) throw Error("Editor registration expired");
    const { session, owner } = entry;
    const token = source.token;
    const result = await commandLog.run(owner, async () => {
      if (method === "dotdir/executeCommand" && params.command?.startsWith("dotdir.hierarchy.")) {
        const direction = params.command.slice("dotdir.hierarchy.".length);
        if (!Object.hasOwn(hierarchyDirections, direction)) return null;
        const request = Object.create(session);
        request.commandRequest = {};
        await browseHierarchy(request, direction, doc, asPoint(params.active), token);
        return request.commandRequest.result ?? null;
      }
      if (method === "dotdir/executeCommand" && params.command === "dotdir.colorPresentation") {
        const editor = liveEditors?.visible.find((e) => e.document === doc);
        if (!editor) throw Error("Color editor closed");
        return chooseColor({ document: doc, selection: { active: asPoint(params.active) }, edit: (fn) => editor.edit(fn) }, token);
      }
      if (method === "dotdir/visibleLenses") {
        const lenses = await session.visibleLenses({ ...params, version: doc.version }, token);
        return lenses.map((lens) => ({ ...lens, version: params.version }));
      }
      if (method === "dotdir/executeCommand" && params.command === "dotdir.runLens")
        return session.runLens(doc, { ...params.lens, version: doc.version });
      if (method === "dotdir/performCodeAction") return session.performCodeAction(params.action, token);
      if (method === "textDocument/codeAction" || method === "dotdir/semanticTokens") params.version = doc.version;
      return session.handle(method, params, token);
    });
    if (!token.isCancellationRequested) windowEvent({ kind: "editorResult", id, result: result ?? null });
  } catch (error) {
    if (!source.token.isCancellationRequested) windowEvent({ kind: "editorResult", id, error: String(error.message ?? error) });
  } finally {
    providerJobs.delete(id);
    source.dispose();
  }
}
var commandFileSessions = /* @__PURE__ */ new Map();
var commandFileInterest = /* @__PURE__ */ new Map();
var fileEmitters = { Create: "created", Delete: "deleted", Rename: "renamed" };
function dropCommandFiles(owner) {
  commandFileSessions.delete(owner);
  commandFileInterest.delete(owner);
  publishCommandCatalog();
}
function commandFileEvents() {
  const events = {};
  for (const [kind, did] of Object.entries(fileEmitters)) {
    for (const [phase, field] of [["Will", "will" + kind], ["Did", did]]) {
      events["on" + phase + kind + "Files"] = (...args) => {
        const owner = commandLog.getStore() ?? current?.extensionId;
        if (!owner) throw Error("Missing extension identity for file listener");
        let session = commandFileSessions.get(owner);
        if (!session) {
          session = new LanguageSession(api, true);
          commandFileSessions.set(owner, session);
          session.send = ({ params }) => {
            if (commandFileSessions.get(owner) !== session) return;
            if (Object.values(params).some(Boolean)) commandFileInterest.set(owner, params);
            else commandFileInterest.delete(owner);
            publishCommandCatalog();
          };
        }
        return session.fileOperationEvent(session[field])(...args);
      };
    }
  }
  return events;
}
async function commandFileOperation({ owner, id, method, files }) {
  const session = commandFileSessions.get(owner);
  let edits = [];
  try {
    if (!session) return;
    const kind = method.replace(/^dotdir\/(prepare|did)|Files$/g, "");
    const paths = kind === "Rename" ? files.map(({ oldUri, newUri }) => ({ oldUri: Uri.parse(oldUri), newUri: Uri.parse(newUri) })) : files.map((uri) => Uri.parse(uri));
    await commandLog.run(owner, async () => {
      if (!id) return session[fileEmitters[kind]].fire({ files: paths });
      const source = new CancellationTokenSource();
      const timer = setTimeout(() => source.cancel(), 15e3);
      try {
        const docs = new Map(api.workspace.textDocuments.map((doc) => [doc.uri.toString(), doc]));
        edits = await session.prepareFileEdits(session["will" + kind], paths, source.token, docs);
      } finally {
        clearTimeout(timer);
        source.dispose();
      }
    });
  } catch (error) {
    console.error(error);
  } finally {
    if (id) windowEvent({ kind: "fileEdits", id, files: edits });
  }
}

// src/extension_commands.mjs
var SnippetString = class _SnippetString {
  #next = 1;
  constructor(value = "") {
    this.value = value;
  }
  appendText(text) {
    this.value += text.replace(/[\\$}]/g, "\\$&");
    return this;
  }
  appendTabstop(number = this.#next++) {
    this.value += "$" + number;
    return this;
  }
  #nested(value) {
    const child = new _SnippetString();
    child.#next = this.#next;
    if (typeof value === "function") value(child);
    else child.appendText(value);
    this.#next = child.#next;
    return child.value;
  }
  appendPlaceholder(value, number = this.#next++) {
    this.value += "${" + number + ":" + this.#nested(value) + "}";
    return this;
  }
  appendChoice(values, number = this.#next++) {
    const choices = values.map((value) => value.replace(/[\\,|]/g, "\\$&"));
    this.value += "${" + number + "|" + choices.join(",") + "|}";
    return this;
  }
  appendVariable(name, fallback) {
    this.value += "${" + name + (fallback === void 0 ? "" : ":" + this.#nested(fallback)) + "}";
    return this;
  }
};
var MarkdownString = class {
  constructor(value = "", supportThemeIcons = false) {
    this.value = value;
    this.supportThemeIcons = supportThemeIcons;
  }
  appendMarkdown(value) {
    this.value += value;
    return this;
  }
  appendText(value) {
    return this.appendMarkdown(value.replace(/[\\`*_{}[\]()#+.!<>~-]/g, "\\$&"));
  }
  appendCodeblock(value, language = "") {
    return this.appendMarkdown("\n```" + language + "\n" + value + "\n```\n");
  }
};
function enumValues(names, first = 0) {
  return Object.fromEntries(names.flatMap((name, i) => [[name, first + i], [first + i, name]]));
}
var runtimeEnums = {
  UIKind: enumValues(["Desktop", "Web"], 1),
  ExtensionMode: enumValues(["Production", "Development", "Test"], 1),
  SyntaxTokenType: enumValues(["Other", "Comment", "String", "RegEx"]),
  IndentAction: enumValues(["None", "Indent", "IndentOutdent", "Outdent"]),
  TextDocumentChangeReason: enumValues(["Undo", "Redo"], 1)
};
function changeReason(action) {
  if (action === "undo") return runtimeEnums.TextDocumentChangeReason.Undo;
  if (action === "redo") return runtimeEnums.TextDocumentChangeReason.Redo;
}
var providerTypes = {
  InlineCompletionTriggerKind: enumValues(["Invoke", "Automatic"]),
  SemanticTokensEdit: class SemanticTokensEdit {
    constructor(start, deleteCount, data) {
      Object.assign(this, { start, deleteCount, data });
    }
  },
  SemanticTokensEdits: class SemanticTokensEdits {
    constructor(edits, resultId) {
      Object.assign(this, { edits, resultId });
    }
  },
  Color: class Color {
    constructor(red, green, blue, alpha) {
      Object.assign(this, { red, green, blue, alpha });
    }
  },
  ColorInformation: class ColorInformation {
    constructor(range, color) {
      Object.assign(this, { range, color });
    }
  },
  ColorPresentation: class ColorPresentation {
    constructor(label) {
      this.label = label;
    }
  },
  InlineCompletionItem: class InlineCompletionItem {
    constructor(insertText, range, command) {
      Object.assign(this, { insertText, range, command });
    }
  },
  InlineCompletionList: class InlineCompletionList {
    constructor(items = []) {
      this.items = items;
    }
  },
  TextEditorCursorStyle: enumValues(["Line", "Block", "Underline", "LineThin", "BlockOutline", "UnderlineThin"], 1),
  TextEditorLineNumbersStyle: enumValues(["Off", "On", "Relative", "Interval"]),
  TextEditorRevealType: enumValues(["Default", "InCenter", "InCenterIfOutsideViewport", "AtTop"]),
  MarkdownString,
  CodeActionKind: class CodeActionKind {
    constructor(value) {
      this.value = value;
    }
    append(value) {
      return new CodeActionKind([this.value, value].filter(Boolean).join("."));
    }
    contains(kind) {
      return !this.value || kind.value === this.value || kind.value.startsWith(this.value + ".");
    }
    intersects(kind) {
      return this.contains(kind) || kind.contains(this);
    }
  },
  Diagnostic: class Diagnostic {
    constructor(range, message, severity = 0) {
      Object.assign(this, { range, message, severity });
    }
  },
  DiagnosticRelatedInformation: class DiagnosticRelatedInformation {
    constructor(location, message) {
      Object.assign(this, { location, message });
    }
  },
  CodeAction: class CodeAction {
    constructor(title, kind) {
      Object.assign(this, { title, kind });
    }
  },
  CodeActionTriggerKind: enumValues(["Invoke", "Automatic"], 1),
  CodeLens: class CodeLens {
    constructor(range, command) {
      this.range = range;
      this.command = command;
    }
    get isResolved() {
      return this.command !== void 0;
    }
  },
  InlayHint: class InlayHint {
    constructor(position, label, kind) {
      Object.assign(this, { position, label, kind });
    }
  },
  InlayHintLabelPart: class InlayHintLabelPart {
    constructor(value) {
      this.value = value;
    }
  },
  InlayHintKind: enumValues(["Type", "Parameter"], 1),
  SignatureHelp: class SignatureHelp {
    signatures = [];
    activeSignature = 0;
    activeParameter = 0;
  },
  SignatureInformation: class SignatureInformation {
    parameters = [];
    constructor(label, documentation) {
      Object.assign(this, { label, documentation });
    }
  },
  ParameterInformation: class ParameterInformation {
    constructor(label, documentation) {
      Object.assign(this, { label, documentation });
    }
  },
  SignatureHelpTriggerKind: enumValues(["Invoke", "TriggerCharacter", "ContentChange"], 1),
  DocumentSymbol: class DocumentSymbol {
    children = [];
    constructor(name, detail, kind, range, selectionRange) {
      Object.assign(this, { name, detail, kind, range, selectionRange });
    }
  },
  SymbolInformation: class SymbolInformation {
    constructor(name, kind, container, location, containerName) {
      if (container instanceof Range) {
        this.containerName = containerName;
        this.location = new api.Location(location, container);
      } else {
        this.containerName = container;
        this.location = location;
      }
      Object.assign(this, { name, kind });
    }
  },
  SymbolKind: enumValues(["File", "Module", "Namespace", "Package", "Class", "Method", "Property", "Field", "Constructor", "Enum", "Interface", "Function", "Variable", "Constant", "String", "Number", "Boolean", "Array", "Object", "Key", "Null", "EnumMember", "Struct", "Event", "Operator", "TypeParameter"]),
  SymbolTag: { Deprecated: 1 },
  CompletionItem: class CompletionItem {
    constructor(label, kind) {
      Object.assign(this, { label, kind });
    }
  },
  CompletionList: class CompletionList {
    constructor(items = [], isIncomplete = false) {
      Object.assign(this, { items, isIncomplete });
    }
  },
  SnippetTextEdit: class SnippetTextEdit {
    static replace(range, snippet) {
      return new this(range, snippet);
    }
    static insert(position, snippet) {
      return new this(new Range(position, position), snippet);
    }
    constructor(range, snippet) {
      Object.assign(this, { range, snippet });
    }
  },
  SnippetString,
  Hover: class Hover {
    constructor(contents, range) {
      Object.assign(this, { contents, range });
    }
  },
  Location: class Location {
    constructor(uri, range) {
      Object.assign(this, { uri, range: range instanceof Position ? new Range(range, range) : range });
    }
  },
  DiagnosticSeverity: enumValues(["Error", "Warning", "Information", "Hint"]),
  DiagnosticTag: enumValues(["Unnecessary", "Deprecated"], 1),
  CompletionTriggerKind: enumValues(["Invoke", "TriggerCharacter", "TriggerForIncompleteCompletions"]),
  CompletionItemKind: enumValues(["Text", "Method", "Function", "Constructor", "Field", "Variable", "Class", "Interface", "Module", "Property", "Unit", "Value", "Enum", "Keyword", "Snippet", "Color", "File", "Reference", "Folder", "EnumMember", "Constant", "Struct", "Event", "Operator", "TypeParameter"]),
  CompletionItemTag: enumValues(["Deprecated"], 1)
};
for (const [name, value] of Object.entries({
  Empty: "",
  QuickFix: "quickfix",
  Refactor: "refactor",
  RefactorExtract: "refactor.extract",
  RefactorInline: "refactor.inline",
  RefactorRewrite: "refactor.rewrite",
  Source: "source",
  SourceOrganizeImports: "source.organizeImports",
  SourceFixAll: "source.fixAll",
  Notebook: "notebook"
})) providerTypes.CodeActionKind[name] = new providerTypes.CodeActionKind(value);
var remoteCommands = /* @__PURE__ */ new Set();
var commandCatalogQueued = false;
var nextWindowRequest = 0;
var windowRequests = /* @__PURE__ */ new Map();
var missingCommand = /* @__PURE__ */ Symbol("missing command");
function publishCommandCatalog() {
  if (commandCatalogQueued) return;
  commandCatalogQueued = true;
  queueMicrotask(() => {
    commandCatalogQueued = false;
    windowEvent({ kind: "catalog", catalog: {
      fileListeners: Object.fromEntries(commandFileInterest),
      extensions: [...extensions.keys()],
      commands: [.../* @__PURE__ */ new Set([...registered.keys(), ...languageSession ? Object.keys(providerCommands) : contributed.keys()])],
      documents: languageSession ? [...languageSession.documents.keys()] : [],
      root: languageSession ? languageSession.folders[0]?.uri.fsPath : workspaceDirectory,
      language: !!languageSession,
      trusted: api.workspace.isTrusted
    } });
  });
}
function pack(value) {
  if (value === void 0) return { type: "undefined" };
  if (value === null || ["string", "boolean", "number"].includes(typeof value)) return value;
  if (value instanceof Uri) return { type: "uri", value: value.toString() };
  if (value instanceof Position) return { type: "position", value: [value.line, value.character] };
  if (value instanceof Selection) return { type: "selection", value: [pack(value.anchor), pack(value.active)] };
  if (value instanceof Range) return { type: "range", value: [pack(value.start), pack(value.end)] };
  if (value instanceof Uint8Array) return { type: "bytes", value: Buffer.from(value).toString("base64") };
  if (Array.isArray(value)) return value.map(pack);
  if (typeof value !== "object") throw new TypeError("Unsupported extension command argument");
  if (value instanceof WorkspaceEdit) return { type: "workspaceEdit", value: pack(value.operations.map((op) => op.text ? { entries: [...op.text.values()] } : op)) };
  const name = Object.keys(providerTypes).find((k) => typeof providerTypes[k] === "function" && value instanceof providerTypes[k]);
  return { type: "object", name: name ?? (value instanceof TextEdit ? "TextEdit" : void 0), value: Object.entries(value).map(([k, v]) => [k, pack(v)]) };
}
function unpack(data) {
  if (data === null || typeof data !== "object") return data;
  if (Array.isArray(data)) return data.map(unpack);
  const v = data.value;
  switch (data.type) {
    case "undefined":
      return void 0;
    case "uri":
      return Uri.parse(v);
    case "position":
      return new Position(v[0], v[1]);
    case "range":
      return new Range(...v.map(unpack));
    case "selection":
      return new Selection(...v.map(unpack));
    case "bytes":
      return Uint8Array.from(Buffer.from(v, "base64"));
    case "workspaceEdit": {
      const edit = new WorkspaceEdit();
      for (const op of unpack(v)) {
        if (op.entries) for (const [uri, edits] of op.entries) edit.set(uri, edits);
        else edit.operations.push(op);
      }
      return edit;
    }
    case "object": {
      const obj = Object.fromEntries(v.map(([k, x]) => [k, unpack(x)]));
      const ctor = data.name === "TextEdit" ? TextEdit : Object.hasOwn(providerTypes, data.name) && providerTypes[data.name];
      if (typeof ctor === "function") Object.setPrototypeOf(obj, ctor.prototype);
      return obj;
    }
    default:
      throw new Error("Unsupported extension command result");
  }
}
function windowRequest(event) {
  if (event.kind === "document") {
    const owner = commandLog.getStore() ?? (extensions.size === 1 ? extensions.keys().next().value : current?.extensionId);
    event = { ...event, owner };
  }
  const id = ++nextWindowRequest;
  return new Promise((resolve5, reject) => {
    windowRequests.set(id, { resolve: resolve5, reject });
    try {
      windowEvent({ ...event, id });
    } catch (error) {
      windowRequests.delete(id);
      reject(error);
    }
  });
}
function routeCommand(command, args, uri) {
  return windowRequest({ kind: "route", command, args: pack(args), uri: uri?.toString(), path: uri?.scheme === "file" ? uri.fsPath : void 0 });
}
async function invokeRemote(event) {
  try {
    const value = await executeLocalCommand(event.command, unpack(event.args));
    windowEvent({ kind: "result", id: event.id, value: pack(value) });
  } catch (error) {
    windowEvent({ kind: "result", id: event.id, error: String(error.message ?? error) });
  }
}
async function executeLocalCommand(id, args) {
  if (languageSession && Object.hasOwn(providerCommands, id)) return runProviderCommand(id, args);
  let entry = registered.get(id);
  if (!entry && contributed.has(id)) {
    await activatePackage(contributed.get(id), extensions.get(commandLog.getStore()));
    entry = registered.get(id);
  }
  if (!entry) throw new Error("Unsupported command " + id);
  return commandLog.run(entry.owner.metadata.id, () => entry.callback(...args));
}
function commandResponse(event) {
  const pending = windowRequests.get(event.id);
  if (!pending) return;
  windowRequests.delete(event.id);
  if (event.error) pending.reject(new Error(event.error));
  else {
    try {
      pending.resolve(event.missing ? missingCommand : unpack(event.value));
    } catch (error) {
      pending.reject(error);
    }
  }
}

// src/timeline.mjs
import { basename as basename3 } from "node:path";
var TimelineItem = class {
  constructor(resource, timestamp) {
    if (typeof resource === "string") this.label = resource;
    else this.resourceUri = resource;
    this.timestamp = timestamp;
  }
};
var TimelineTriggerKind = Object.freeze({ Invoke: 1, Automatic: 2, 1: "Invoke", 2: "Automatic" });
var histories = /* @__PURE__ */ new Map();
var historyHandle = 0;
var historyItem = 0;
var historyView;
function registerTimeline(id, label, schemes, provider, workspace) {
  const handle = ++historyHandle;
  const source = {
    id,
    label,
    schemes: [].concat(schemes),
    provider,
    workspace,
    owner: commandLog.getStore(),
    items: /* @__PURE__ */ new Map()
  };
  histories.set(handle, source);
  const change = workspace ? provider.onDidChangeWorkspaceTimeline : provider.onDidChangeTimeline;
  const listener = change?.((uris) => {
    if (!historyView || !workspace && uris != null && ![].concat(uris).some((u) => u.toString() === historyView.uri?.toString()))
      return;
    void readHistory(handle, false, TimelineTriggerKind.Automatic);
  });
  if (historyView) void readHistory(handle, false, TimelineTriggerKind.Automatic);
  return new Disposable(() => {
    if (!histories.delete(handle)) return;
    listener?.dispose();
    cancelHistory(source);
    if (historyView) windowEvent({ kind: "timeline", view: historyView.id, handle, remove: true });
  });
}
function cancelHistory(source) {
  const pending = source.pending;
  source.pending = void 0;
  pending?.cancel();
  pending?.dispose();
}
async function readHistory(handle, more, triggerKind) {
  const source = histories.get(handle), view = historyView;
  if (!source || !view || source.workspace !== view.workspace) return;
  if (!source.workspace && !source.schemes.some((s) => s === "*" || s === view.uri?.scheme)) return;
  if (more && (source.pending || source.cursor == null)) return;
  cancelHistory(source);
  const token = new CancellationTokenSource();
  source.pending = token;
  const publish = (data) => windowEvent({
    kind: "timeline",
    view: view.id,
    handle,
    label: source.label,
    source: source.id,
    ...data
  });
  publish({ busy: true });
  try {
    const options = { limit: 50, triggerKind, cursor: more ? source.cursor : void 0 };
    const page = await commandLog.run(
      source.owner,
      () => source.workspace ? source.provider.provideWorkspaceTimeline(options, token.token) : source.provider.provideTimeline(view.uri, options, token.token)
    );
    if (source.pending !== token) return;
    if (!more) source.items.clear();
    source.cursor = page?.cursor;
    for (const item of page?.items ?? []) {
      const key = ++historyItem;
      if (item.id != null) {
        for (const [old, previous] of source.items)
          if (previous.id === item.id) source.items.delete(old);
      }
      source.items.set(key, item);
    }
    publish({
      more: source.cursor != null,
      items: [...source.items].map(([key, item]) => ({
        key,
        label: item.label ?? basename3(item.resourceUri?.path ?? ""),
        timestamp: item.timestamp,
        description: item.description,
        tooltip: item.tooltip?.value ?? item.tooltip,
        icon: quickIcon(item.iconPath),
        context: item.contextValue,
        action: !!item.command
      }))
    });
  } catch (error) {
    if (source.pending === token) publish({ error: String(error) });
  } finally {
    if (source.pending === token) source.pending = void 0;
    token.dispose();
  }
}
function receiveHistory(event) {
  if (event.action === "open" || event.action === "close") {
    if (event.action === "close" && historyView?.id !== event.view) return;
    historyView = void 0;
    for (const source2 of histories.values()) {
      cancelHistory(source2);
      source2.items.clear();
      source2.cursor = void 0;
    }
    if (event.action === "open") {
      historyView = {
        id: event.view,
        workspace: event.workspace,
        uri: event.uri ? Uri.parse(event.uri) : void 0
      };
      for (const handle of histories.keys())
        void readHistory(handle, false, TimelineTriggerKind.Invoke);
    }
    return;
  }
  if (event.view !== historyView?.id) return;
  if (event.action === "more")
    return void readHistory(event.handle, true, TimelineTriggerKind.Invoke);
  const source = histories.get(event.handle), item = source?.items.get(event.key);
  if (!item) return;
  const command = event.command ?? item.command?.command;
  if (!command) return;
  const args = event.command ? [item, historyView.uri, source.id] : item.command.arguments ?? [];
  void commandLog.run(source.owner, async () => {
    try {
      await api.commands.executeCommand(command, ...args);
    } catch (error) {
      await api.window.showErrorMessage(String(error));
    }
  });
}

// src/file_decorations.mjs
import { sep } from "node:path";
var FileDecoration = class {
  constructor(badge, tooltip, color) {
    Object.assign(this, { badge, tooltip, color });
  }
};
var decorationProviders = /* @__PURE__ */ new Map();
var nextFileDecoration = 0;
function registerFileDecorationProvider(provider) {
  const handle = ++nextFileDecoration, owner = commandLog.getStore();
  let visible = /* @__PURE__ */ new Set(), scheduled = false, generation = 0;
  const pending = /* @__PURE__ */ new Map(), results = /* @__PURE__ */ new Map();
  function emit(action, data = {}) {
    windowEvent({ kind: "fileDecorations", handle, action, generation, ...data });
  }
  function publish() {
    if (scheduled) return;
    scheduled = true;
    setImmediate(() => {
      scheduled = false;
      if (decorationProviders.has(handle)) emit("update", { items: [...results.values()] });
    });
  }
  function cancel(path) {
    const source = pending.get(path);
    pending.delete(path);
    source?.cancel();
    source?.dispose();
  }
  async function request(path) {
    cancel(path);
    const source = new CancellationTokenSource();
    pending.set(path, source);
    let value;
    try {
      value = await commandLog.run(
        owner,
        () => provider.provideFileDecoration(Uri.file(path), source.token)
      );
    } catch (error) {
      if (!source.token.isCancellationRequested) console.warn(String(error));
    }
    if (pending.get(path) !== source) return;
    pending.delete(path);
    source.dispose();
    results.delete(path);
    if (value && (visible.has(path) || value.propagate && hasVisibleParent(path)))
      results.set(path, {
        path,
        badge: typeof value.badge === "string" ? value.badge : void 0,
        tooltip: typeof value.tooltip === "string" ? value.tooltip : void 0,
        color: value.color?.id,
        propagate: !!value.propagate
      });
    publish();
  }
  function clear() {
    visible.clear();
    for (const path of pending.keys()) cancel(path);
    results.clear();
  }
  function register() {
    clear();
    generation++;
    emit("register", {
      roots: languageSession ? languageSession.folders.map((f) => f.uri.fsPath) : workspaceDirectory ? [workspaceDirectory] : []
    });
  }
  function hasVisibleParent(path) {
    for (const parent of visible) {
      const prefix = parent.endsWith(sep) ? parent : parent + sep;
      if (path.startsWith(prefix)) return true;
    }
    return false;
  }
  function paths(event) {
    if (event.generation !== generation) return;
    const previous = visible;
    visible = new Set(event.paths);
    for (const path of pending.keys()) if (!visible.has(path)) cancel(path);
    for (const [path, item] of results)
      if (!visible.has(path) && !(item.propagate && hasVisibleParent(path))) results.delete(path);
    for (const path of visible) if (!previous.has(path)) void request(path);
    publish();
  }
  const subscription = provider.onDidChangeFileDecorations?.((uris) => {
    const changed = uris == null ? /* @__PURE__ */ new Set([...visible, ...results.keys()]) : new Set(
      [].concat(uris).filter((u) => u.scheme === "file").map((u) => u.fsPath)
    );
    for (const path of changed) if (visible.has(path) || hasVisibleParent(path)) void request(path);
  });
  const registration = new Disposable(() => {
    if (!decorationProviders.delete(handle)) return;
    subscription?.dispose();
    clear();
    emit("remove");
  });
  decorationProviders.set(handle, { paths, register, owner, registration });
  register();
  return registration;
}

// src/models.mjs
var LanguageModelTextPart = class {
  constructor(value) {
    this.value = value;
  }
};
var LanguageModelPromptTsxPart = class {
  constructor(value) {
    this.value = value;
  }
};
var LanguageModelDataPart = class {
  constructor(data, mimeType) {
    Object.assign(this, { data, mimeType });
  }
  static image(data, mime) {
    return new this(data, mime);
  }
  static text(value, mime = "text/plain") {
    return new this(new TextEncoder().encode(value), mime);
  }
  static json(value, mime = "application/json") {
    return this.text(JSON.stringify(value), mime);
  }
};
var LanguageModelToolCallPart = class {
  constructor(callId, name, input) {
    Object.assign(this, { callId, name, input });
  }
};
var LanguageModelToolResultPart = class {
  constructor(callId, content) {
    Object.assign(this, { callId, content });
  }
};
var LanguageModelToolResult = class {
  constructor(content) {
    this.content = content;
  }
};
var LanguageModelChatMessage = class {
  constructor(role, content, name) {
    Object.assign(this, { role, name, content: typeof content === "string" ? [new LanguageModelTextPart(content)] : content });
  }
  static User(content, name) {
    return new this(1, content, name);
  }
  static Assistant(content, name) {
    return new this(2, content, name);
  }
};
var LanguageModelError = class extends Error {
  constructor(code, message) {
    super(message ?? code);
    this.code = code;
  }
  static NoPermissions(m) {
    return new this("NoPermissions", m);
  }
  static Blocked(m) {
    return new this("Blocked", m);
  }
  static NotFound(m) {
    return new this("NotFound", m);
  }
};
Object.assign(providerTypes, {
  LanguageModelTextPart,
  LanguageModelPromptTsxPart,
  LanguageModelDataPart,
  LanguageModelToolCallPart,
  LanguageModelToolResultPart,
  LanguageModelToolResult,
  LanguageModelChatMessage,
  LanguageModelError,
  LanguageModelChatMessageRole: { User: 1, Assistant: 2, 1: "User", 2: "Assistant" },
  LanguageModelChatToolMode: { Auto: 1, Required: 2, 1: "Auto", 2: "Required" }
});
var modelChanges = new EventEmitter();
var modelProviders = /* @__PURE__ */ new Map();
var modelPrefix = "_dotdir.model.";
function requireModelTrust() {
  if (!api.workspace.isTrusted) throw LanguageModelError.NoPermissions("Trust this workspace before using language models.");
}
function checkModelToken(token) {
  if (token?.isCancellationRequested) throw new api.CancellationError();
}
async function cancellableModel(token, work) {
  checkModelToken(token);
  if (!token) return work();
  let sub;
  const cancel = new Promise((_, reject) => {
    sub = token.onCancellationRequested(() => reject(new api.CancellationError()));
  });
  try {
    return await Promise.race([cancel, work()]);
  } finally {
    sub.dispose();
  }
}
function registerModel(vendor, provider) {
  if (modelProviders.has(vendor)) throw new Error("Duplicate model vendor " + vendor);
  const requests = /* @__PURE__ */ new Map(), models = /* @__PURE__ */ new Map();
  function forget(id) {
    const r = requests.get(id);
    if (!r) return;
    requests.delete(id);
    clearTimeout(r.timer);
    r.source.cancel();
    r.source.dispose();
  }
  function touch(id, r) {
    clearTimeout(r.timer);
    r.timer = setTimeout(() => forget(id), 6e4);
    r.timer.unref?.();
  }
  async function call(op, id, ...args) {
    requireModelTrust();
    if (op === "list") {
      const source2 = new CancellationTokenSource();
      try {
        const items = await provider.provideLanguageModelChatInformation({ silent: false }, source2.token) ?? [];
        models.clear();
        return items.map((item) => {
          models.set(item.id, item);
          const { id: id2, name, family, version, maxInputTokens, maxOutputTokens, capabilities } = item;
          return { id: id2, name, family, version, maxInputTokens, maxOutputTokens, capabilities, vendor };
        });
      } finally {
        source2.dispose();
      }
    }
    if (op === "cancel") return forget(id);
    if (op === "read") {
      const r2 = requests.get(id);
      if (!r2) throw LanguageModelError.NotFound();
      touch(id, r2);
      if (!r2.parts.length && !r2.done) await new Promise((resolve5) => {
        const timer = setTimeout(resolve5, 250);
        r2.wake = () => {
          clearTimeout(timer);
          resolve5();
        };
      });
      const batch = { parts: r2.parts.splice(0), done: r2.done, error: r2.error };
      if (r2.done) forget(id);
      return batch;
    }
    const [key, input, options] = args, model = models.get(key);
    if (!model || requests.has(id)) throw LanguageModelError.NotFound();
    const source = new CancellationTokenSource(), r = { source, parts: [], done: false };
    requests.set(id, r);
    touch(id, r);
    if (op === "count") {
      try {
        return await cancellableModel(source.token, () => provider.provideTokenCount(model, input, source.token));
      } finally {
        forget(id);
      }
    }
    if (op !== "start") {
      forget(id);
      throw LanguageModelError.NotFound();
    }
    const progress = { report(part) {
      if (!r.done && !source.token.isCancellationRequested) {
        r.parts.push(part);
        r.wake?.();
      }
    } };
    Promise.resolve().then(() => provider.provideLanguageModelChatResponse(model, input, options, progress, source.token)).catch((e) => {
      r.error = String(e?.message ?? e);
    }).finally(() => {
      r.done = true;
      r.wake?.();
    });
  }
  const command = api.commands.registerCommand(modelPrefix + vendor, call);
  const change = provider.onDidChangeLanguageModelChatInformation?.(() => modelChanges.fire());
  modelProviders.set(vendor, call);
  modelChanges.fire();
  return new Disposable(() => {
    if (modelProviders.get(vendor) !== call) return;
    modelProviders.delete(vendor);
    command.dispose();
    change?.dispose();
    for (const id of requests.keys()) forget(id);
    modelChanges.fire();
  });
}
function chatModel(info, call) {
  function begin(token) {
    requireModelTrust();
    checkModelToken(token);
    const id = globalThis.crypto.randomUUID();
    const sub = token?.onCancellationRequested(() => {
      void call("cancel", id).catch(() => {
      });
    });
    return { id, dispose: () => sub?.dispose() };
  }
  return {
    ...info,
    async countTokens(input, token) {
      const r = begin(token);
      try {
        return await cancellableModel(token, () => call("count", r.id, info.id, input));
      } finally {
        r.dispose();
      }
    },
    async sendRequest(messages, options = {}, token) {
      const r = begin(token);
      try {
        await cancellableModel(token, () => call("start", r.id, info.id, Array.from(messages), {
          modelOptions: options.modelOptions,
          tools: options.tools,
          toolMode: options.toolMode ?? 1
        }));
      } catch (e) {
        r.dispose();
        throw e;
      }
      const history = [];
      let pending, done = false, error;
      async function read() {
        try {
          const batch = await cancellableModel(token, () => call("read", r.id));
          history.push(...batch.parts);
          done = batch.done;
          if (batch.error) error = new Error(batch.error);
        } catch (e) {
          error = e;
          done = true;
        } finally {
          pending = void 0;
          if (done) r.dispose();
        }
      }
      async function* iterate(text) {
        let index = 0;
        for (; ; ) {
          checkModelToken(token);
          while (index < history.length) {
            checkModelToken(token);
            const part = history[index++];
            if (!text) yield part;
            else if (part instanceof LanguageModelTextPart) yield part.value;
          }
          if (done) {
            if (error) throw error;
            return;
          }
          await (pending ??= read());
        }
      }
      return { stream: iterate(false), text: iterate(true) };
    }
  };
}
var languageModels = {
  registerLanguageModelChatProvider: registerModel,
  onDidChangeChatModels: modelChanges.event,
  async selectChatModels(selector = {}) {
    if (!api.workspace.isTrusted) return [];
    const calls = new Map(modelProviders);
    for (const command of remoteCommands) if (command.startsWith(modelPrefix)) {
      const vendor = command.slice(modelPrefix.length);
      if (!calls.has(vendor)) calls.set(vendor, (...args) => routeCommand(command, args, api.window.activeTextEditor?.document.uri));
    }
    const result = [];
    for (const [vendor, call] of calls) {
      if (selector.vendor !== void 0 && selector.vendor !== vendor) continue;
      for (const info of await call("list")) {
        if (["family", "version", "id"].every((k) => selector[k] === void 0 || selector[k] === info[k]))
          result.push(chatModel(info, call));
      }
    }
    return result;
  }
};
var McpStdioServerDefinition = class {
  constructor(label, command, args = [], env = {}, version) {
    Object.assign(this, { label, command, args, env, version });
  }
};
var McpHttpServerDefinition = class {
  constructor(label, uri, headers = {}, version) {
    Object.assign(this, { label, uri, headers, version });
  }
};
Object.assign(providerTypes, { McpStdioServerDefinition, McpHttpServerDefinition });
var registeredTools = /* @__PURE__ */ new Map();
var definitionProviders = /* @__PURE__ */ new Map();
function toolInfo(name) {
  for (const record of extensions.values()) {
    const info = record.metadata.packageJSON.contributes?.languageModelTools?.find((t) => t.name === name);
    if (info) return { name, description: info.modelDescription ?? info.displayName ?? name, inputSchema: info.inputSchema, tags: info.tags ?? [] };
  }
  return { name, description: name, tags: [] };
}
function registerTool(name, tool) {
  if (registeredTools.has(name)) throw new Error("Duplicate tool " + name);
  const registration = { tool, owner: commandLog.getStore(), pending: /* @__PURE__ */ new Set() };
  registeredTools.set(name, registration);
  return new Disposable(() => {
    if (registeredTools.get(name) !== registration) return;
    registeredTools.delete(name);
    for (const source of registration.pending) source.cancel();
  });
}
async function invokeTool(name, options, token) {
  requireModelTrust();
  checkModelToken(token);
  if (!registeredTools.has(name)) {
    const owner2 = [...extensions.values()].find((r) => r.metadata.packageJSON.contributes?.languageModelTools?.some((t) => t.name === name));
    if (owner2) await activatePackage(owner2);
  }
  const registration = registeredTools.get(name);
  if (!registration) throw LanguageModelError.NotFound("No registered tool " + name);
  const { tool, owner, pending } = registration;
  const source = new CancellationTokenSource();
  pending.add(source);
  const link = token?.onCancellationRequested(() => source.cancel());
  if (token?.isCancellationRequested) source.cancel();
  try {
    return await commandLog.run(owner, () => cancellableModel(source.token, async () => {
      const prepared = await tool.prepareInvocation?.({ input: options.input }, source.token);
      checkModelToken(source.token);
      const confirmation = prepared?.confirmationMessages;
      const detail = confirmation?.message?.value ?? confirmation?.message ?? "";
      const answer = await api.window.showWarningMessage(
        "Allow " + owner + " to run " + name + "?",
        { modal: true, detail: [confirmation?.title, detail].filter(Boolean).join("\n") },
        "Allow",
        "Cancel"
      );
      checkModelToken(source.token);
      requireModelTrust();
      if (answer !== "Allow") throw LanguageModelError.NoPermissions("Tool invocation declined");
      return tool.invoke(options, source.token);
    }));
  } finally {
    link?.dispose();
    pending.delete(source);
    source.dispose();
  }
}
function registerDefinitions(id, provider) {
  if (definitionProviders.has(id)) throw new Error("Duplicate MCP provider " + id);
  const entry = { provider, owner: commandLog.getStore(), revision: 0 };
  const sub = provider.onDidChangeMcpServerDefinitions?.(() => entry.revision++);
  definitionProviders.set(id, entry);
  return new Disposable(() => {
    if (definitionProviders.get(id) !== entry) return;
    definitionProviders.delete(id);
    sub?.dispose();
  });
}
async function inspectDefinitions(token = new CancellationTokenSource().token, only) {
  requireModelTrust();
  const choices = [];
  for (const [id2, entry2] of definitionProviders) {
    if (only && only !== id2) continue;
    const revision2 = entry2.revision;
    const items = await cancellableModel(token, () => entry2.provider.provideMcpServerDefinitions(token));
    for (const server2 of items ?? []) choices.push({ label: server2.label, description: id2, id: id2, entry: entry2, revision: revision2, server: server2 });
  }
  if (!choices.length) return api.window.showInformationMessage("No MCP server definitions in this host.");
  const choice = await api.window.showQuickPick(choices, { placeHolder: "Inspect an MCP definition without starting it" }, token);
  if (!choice) return;
  const { id, entry, revision, server } = choice;
  const valid = () => {
    requireModelTrust();
    checkModelToken(token);
    if (definitionProviders.get(id) !== entry || revision !== entry.revision) throw new Error("MCP definitions changed. Reopen the list.");
  };
  valid();
  let resolved = server;
  if (entry.provider.resolveMcpServerDefinition) {
    if (await api.window.showWarningMessage("Allow " + entry.owner + " to resolve " + server.label + "?", "Allow", "Cancel") !== "Allow") return;
    valid();
    resolved = await cancellableModel(token, () => entry.provider.resolveMcpServerDefinition(server, token));
    valid();
  }
  if (!resolved) return;
  const type = resolved instanceof McpHttpServerDefinition ? "HTTP" : "stdio";
  return api.window.showInformationMessage(resolved.label + " (" + type + "). Definition available. No connection started.");
}
Object.assign(languageModels, { registerTool, invokeTool, registerMcpServerDefinitionProvider: registerDefinitions });
Object.defineProperty(languageModels, "tools", { enumerable: true, get() {
  if (!api.workspace.isTrusted) return [];
  const names = new Set(registeredTools.keys());
  for (const r of extensions.values()) for (const t of r.metadata.packageJSON.contributes?.languageModelTools ?? []) names.add(t.name);
  return [...names].map(toolInfo);
} });

// src/extension_window.mjs
var serviceProtocol = 1;
function serviceFrame(event) {
  return { protocol: serviceProtocol, event };
}
function servicePayload(frame) {
  if (frame?.protocol !== serviceProtocol) throw Error(`Unsupported host service protocol ${frame?.protocol}`);
  return frame.event;
}
function windowEvent(payload) {
  const event = serviceFrame(payload);
  if (languageSession) languageSession.send({ method: "dotdir/window", params: event });
  else send({ type: "window", event });
}
var { createStatusBarItem, createLanguageStatusItem, makeStatusItem, setStatusBarMessage, dispatchStatus } = createStatusService({
  owner: () => commandLog.getStore() ?? current?.extensionId ?? "",
  isOptional: (id) => !!extensions.get(id)?.optional,
  runAs: (id, action) => commandLog.run(id, action),
  execute: (...args) => api.commands.executeCommand(...args),
  disposable: (dispose) => new Disposable(dispose),
  emit: (event) => windowEvent(event)
});
var ColorThemeKind = Object.freeze({
  Light: 1,
  Dark: 2,
  HighContrast: 3,
  HighContrastLight: 4,
  1: "Light",
  2: "Dark",
  3: "HighContrast",
  4: "HighContrastLight"
});
var windowChanges = new EventEmitter();
var themeChanges = new EventEmitter();
var currentWindowState = Object.freeze({ focused: false, active: false });
var currentTheme = Object.freeze({ kind: ColorThemeKind.Dark });
var currentThemeName;
var signalWindowReady;
var initialWindow = new Promise((resolve5) => {
  signalWindowReady = resolve5;
});
var reviewThreads = /* @__PURE__ */ new Map();
var nextReview = 0;
function createCommentController(id, label) {
  const owner = commandLog.getStore(), threads = /* @__PURE__ */ new Set();
  let disposed = false;
  return { id, label, createCommentThread(uri, range, comments) {
    if (disposed) throw Error("Comment controller disposed");
    const handle = ++nextReview;
    let queued = false;
    const publish = () => {
      if (queued) return;
      queued = true;
      queueMicrotask(() => {
        queued = false;
        if (!threads.has(thread)) return;
        const state = typeof thread.state === "object" ? thread.state.resolved : thread.state;
        windowEvent({ kind: "review", handle, value: {
          owner,
          controller: id,
          label: thread.label || label,
          uri: uri.toString(),
          range: thread.range?.toJSON?.() ?? thread.range,
          context: thread.contextValue,
          reply: thread.canReply !== false,
          resolved: state === 1,
          expanded: thread.collapsibleState === 1,
          comments: thread.comments.map((c) => ({
            author: c.author?.name ?? "",
            body: typeof c.body === "string" ? c.body : c.body?.value ?? "",
            markdown: typeof c.body !== "string",
            context: c.contextValue
          }))
        } });
      });
    };
    const thread = new Proxy({
      uri,
      range,
      comments,
      canReply: true,
      collapsibleState: 0,
      dispose() {
        if (!threads.delete(thread)) return;
        reviewThreads.delete(handle);
        windowEvent({ kind: "review", handle });
      }
    }, { set(target, key, value) {
      target[key] = value;
      publish();
      return true;
    } });
    threads.add(thread);
    reviewThreads.set(handle, { thread, owner });
    publish();
    return thread;
  }, dispose() {
    disposed = true;
    for (const thread of threads) thread.dispose();
  } };
}
async function reviewAction(event) {
  const entry = reviewThreads.get(event.handle);
  if (!entry) return;
  const { thread, owner } = entry;
  if (event.expand !== void 0) {
    thread.collapsibleState = event.expand ? 1 : 0;
    return;
  }
  const comment = thread.comments[event.index];
  if (event.index !== void 0 && !comment) return;
  const arg = event.text !== void 0 ? { thread, text: event.text } : comment ? { thread, comment } : thread;
  try {
    await commandLog.run(owner, () => executeLocalCommand(event.command, [arg]));
    if (event.text !== void 0) windowEvent({ kind: "reviewSent", handle: event.handle, text: event.text });
  } catch (error) {
    commandLog.run(owner, () => api.window.showErrorMessage(String(error.message ?? error)));
  }
}
var TerminalProfile = class {
  constructor(options) {
    this.options = options;
  }
};
var TerminalLink = class {
  constructor(startIndex, length, tooltip) {
    Object.assign(this, { startIndex, length, tooltip });
  }
};
var profiles = /* @__PURE__ */ new Map();
var linkProviders = /* @__PURE__ */ new Set();
var linkHandles = /* @__PURE__ */ new Map();
var profileRequests = /* @__PURE__ */ new Map();
var linkRequest;
var linkSerial = 0;
function publishTerminalProviders() {
  if (!api.workspace.isTrusted) return;
  const titles = /* @__PURE__ */ new Map();
  for (const { metadata } of extensions.values()) {
    for (const p of metadata.packageJSON.contributes?.terminal?.profiles ?? []) {
      if (!metadata.isActive || profiles.has(p.id)) titles.set(p.id, p.title ?? p.id);
    }
  }
  for (const id of profiles.keys()) if (!titles.has(id)) titles.set(id, id);
  terminalEvent("providers", { profiles: [...titles], links: linkProviders.size > 0 });
}
function registerTerminalProfileProvider(id, provider) {
  const entry = { provider, owner: commandLog.getStore() };
  profiles.set(id, entry);
  publishTerminalProviders();
  return new Disposable(() => {
    if (profiles.get(id) === entry) {
      profiles.delete(id);
      profileRequests.get(id)?.cancel();
      publishTerminalProviders();
    }
  });
}
function cancelLinks() {
  linkRequest?.cancel();
  linkRequest?.dispose();
  linkRequest = void 0;
  linkHandles.clear();
}
function registerTerminalLinkProvider(provider) {
  const entry = { provider, owner: commandLog.getStore() };
  linkProviders.add(entry);
  cancelLinks();
  publishTerminalProviders();
  return new Disposable(() => {
    linkProviders.delete(entry);
    cancelLinks();
    publishTerminalProviders();
  });
}
async function terminalProviderEvent(e) {
  if (!api.workspace.isTrusted) return;
  if (e.action === "profile") {
    const id = e.profile;
    profileRequests.get(id)?.cancel();
    const source2 = new CancellationTokenSource();
    profileRequests.set(id, source2);
    try {
      if (!profiles.has(id)) {
        const record = [...extensions.values()].find((r) => r.metadata.packageJSON.contributes?.terminal?.profiles?.some((p) => p.id === id));
        await record?.metadata.activate();
      }
      const entry = profiles.get(id);
      if (!entry) throw Error("No terminal profile provider for " + id);
      const profile = await commandLog.run(entry.owner, () => entry.provider.provideTerminalProfile(source2.token));
      if (profile && !source2.token.isCancellationRequested && profiles.get(id) === entry) createTerminal(profile.options).show();
    } catch (err) {
      if (!source2.token.isCancellationRequested) api.window.showErrorMessage(String(err));
    } finally {
      if (profileRequests.get(id) === source2) profileRequests.delete(id);
      source2.dispose();
    }
    return;
  }
  if (e.action === "activate") {
    const h = linkHandles.get(e.handle);
    if (h && linkProviders.has(h.entry)) await commandLog.run(h.entry.owner, () => h.entry.provider.handleTerminalLink(h.link));
    return;
  }
  cancelLinks();
  const terminal = terminalList.find((t) => t.id === e.id);
  if (!terminal) return;
  const source = linkRequest = new CancellationTokenSource(), token = source.token;
  await Promise.all(e.lines.map(async (line, row) => {
    if (!line.trim()) return;
    for (const entry of linkProviders) {
      if (token.isCancellationRequested) return;
      try {
        const links = await commandLog.run(entry.owner, () => entry.provider.provideTerminalLinks({ terminal, line }, token));
        if (token.isCancellationRequested || !linkProviders.has(entry)) return;
        const items = [];
        for (const link of links ?? []) {
          const a = link.startIndex, b = a + link.length;
          if (!Number.isInteger(a) || !Number.isInteger(b) || a < 0 || b <= a || b > line.length) continue;
          const handle = ++linkSerial;
          linkHandles.set(handle, { entry, link });
          items.push({ handle, start: Buffer.byteLength(line.slice(0, a)), end: Buffer.byteLength(line.slice(0, b)), tip: link.tooltip ?? "Open link" });
        }
        if (items.length) terminalEvent("links", { generation: e.generation, row, items });
      } catch (error) {
        if (!token.isCancellationRequested) console.warn(error.message);
      }
    }
  }));
}
function receiveServiceFrame(frame) {
  return receiveWindow(servicePayload(frame));
}
function receiveWindow(event) {
  if (event.kind === "fileOperation") return commandFileOperation(event);
  if (event.kind === "editorRequest") return commandProviderRequest(event);
  if (event.kind === "terminalProvider") return terminalProviderEvent(event).catch((err) => console.warn(err.message));
  if (event.kind === "transfer") return receiveTransfer(event);
  if (event.kind === "review") return reviewAction(event);
  if (event.kind === "uriCallback") return deliverCallback(event.extension, event.uri, true);
  if (event.kind === "environment") return updateEnvironment(event.values);
  if (event.kind === "registry") return updateRegistry(event);
  if (event.kind === "folders" || event.kind === "grantTrust") return receiveFolders(event);
  if (event.kind === "timeline") return receiveHistory(event);
  if (event.kind === "windowState") {
    const { focused, active, themeKind, theme } = event;
    const stateChanged2 = focused !== currentWindowState.focused || active !== currentWindowState.active;
    const themeChanged = themeKind !== currentTheme.kind || theme !== currentThemeName;
    if (stateChanged2) currentWindowState = Object.freeze({ focused, active });
    if (themeChanged) currentTheme = Object.freeze({ kind: themeKind });
    currentThemeName = theme;
    signalWindowReady();
    if (stateChanged2) windowChanges.fire(currentWindowState);
    if (themeChanged) themeChanges.fire(currentTheme);
    return;
  }
  if (event.kind === "fileDecorationPaths") return decorationProviders.get(event.handle)?.paths(event);
  if (event.kind === "webview") webviewPanels.get(event.host)?.(event.data);
  if (event.kind === "custom") {
    const view = customViews.get(event.handle);
    if (view && event.action === "snapshot") {
      documentFromSnapshot(event.snapshot, view.doc.document);
      publishCustom(view.doc);
    } else void customAction(event.handle, event.action);
  }
  if (event.kind === "terminals") updateTerminals(event);
  if (event.kind === "diagnostics") acceptDiagnostics(event);
  if (event.kind === "editors") updateEditors(event);
  if (event.kind === "remoteCommands") {
    const vendors = (names) => [...names].filter((id) => id.startsWith(modelPrefix)).sort().join("\n");
    const previous = vendors(remoteCommands);
    remoteCommands.clear();
    for (const name of event.names) remoteCommands.add(name);
    if (previous !== vendors(remoteCommands)) modelChanges.fire();
  }
  if (event.kind === "invokeCommand") void invokeRemote(event);
  if (event.kind === "documentResponse") {
    const request = windowRequests.get(event.id);
    windowRequests.delete(event.id);
    if (event.error) request?.reject(new Error(event.error));
    else request?.resolve(event.value);
  }
  if (event.kind === "commandResponse") commandResponse(event);
  if (event.kind === "statusClick") void dispatchStatus(event)?.catch((error) => console.error("Status action failed:", error));
}
var diagnosticCollections = /* @__PURE__ */ new Set();
var foreignDiagnostics = /* @__PURE__ */ new Map();
var diagnosticChanges = new EventEmitter();
var ownDiagnostics = (uri) => [...diagnosticCollections].flatMap((c) => c.get(uri) ?? []);
function getDiagnostics(uri) {
  if (uri) {
    const key = uri.toString();
    return [...ownDiagnostics(key), ...foreignDiagnostics.get(key) ?? []];
  }
  const keys = /* @__PURE__ */ new Set([...foreignDiagnostics.keys(), ...[...diagnosticCollections].flatMap((c) => [...c.keys()])]);
  return [...keys].map((key) => [Uri.parse(key), getDiagnostics(key)]).filter(([, items]) => items.length);
}
function acceptDiagnostics({ uri, items }) {
  const values = items.map((d) => Object.assign(new api.Diagnostic(new Range(d.range.start, d.range.end), d.message, d.severity), {
    source: d.source,
    tags: d.tags,
    code: d.code,
    relatedInformation: d.relatedInformation?.map((i) => ({
      message: i.message,
      location: { uri: Uri.parse(i.location.uri), range: new Range(i.location.range.start, i.location.range.end) }
    }))
  }));
  if (values.length) foreignDiagnostics.set(uri, values);
  else foreignDiagnostics.delete(uri);
  diagnosticChanges.fire({ uris: [Uri.parse(uri)] });
}
function createDiagnosticCollection(name = "") {
  const values = /* @__PURE__ */ new Map();
  diagnosticCollections.add(values);
  function update(entries) {
    if (!diagnosticCollections.has(values)) return;
    const changed = /* @__PURE__ */ new Set();
    for (const [uri, items] of entries) {
      const key = uri.toString();
      if (!items) values.delete(key);
      else values.set(key, Object.freeze([...changed.has(key) ? values.get(key) ?? [] : [], ...items]));
      changed.add(key);
    }
    for (const uri of changed) {
      languageSession?.publish(uri);
      const items = ownDiagnostics(uri).map(({ range, message, severity, source, code, tags, relatedInformation }) => ({
        range,
        message,
        severity,
        source,
        code: typeof code === "object" ? code?.value : code,
        tags,
        relatedInformation: relatedInformation?.map((i) => ({ message: i.message, location: { uri: i.location.uri.toString(), range: i.location.range } }))
      }));
      windowEvent({ kind: "diagnostics", uri, items });
    }
    if (changed.size) diagnosticChanges.fire({ uris: [...changed].map((key) => Uri.parse(key)) });
  }
  const clear = () => update([...values.keys()].map((key) => [key, void 0]));
  return {
    name,
    set: (uri, items) => update(Array.isArray(uri) ? uri : [[uri, items]]),
    get: (uri) => values.get(uri.toString()),
    has: (uri) => values.has(uri.toString()),
    delete: (uri) => update([[uri, void 0]]),
    clear,
    dispose() {
      clear();
      diagnosticCollections.delete(values);
    },
    *[Symbol.iterator]() {
      for (const [key, items] of values) yield [Uri.parse(key), items];
    },
    forEach(fn, that) {
      for (const [uri, items] of this) fn.call(that, uri, items, this);
    }
  };
}
var terminalOpened = new EventEmitter();
var terminalClosed = new EventEmitter();
var terminalActivated = new EventEmitter();
var pendingTerminals = /* @__PURE__ */ new Map();
var terminalEnvironments = /* @__PURE__ */ new Map();
var terminalList = [];
var activeTerminal;
var nextTerminal = 0;
function terminalEvent(action, data = {}) {
  if (!api.workspace.isTrusted) throw new Error("Terminals require a trusted workspace");
  windowEvent({ kind: "terminal", action, data });
}
var terminalIntegrationChanged = new EventEmitter();
var stateChanged = new EventEmitter();
var shellStarted = new EventEmitter();
var shellEnded = new EventEmitter();
function execution(line, cwd, trusted = false) {
  const readers = /* @__PURE__ */ new Set();
  let done = false;
  const decoder = new TextDecoder();
  return {
    commandLine: { value: line, confidence: trusted ? 2 : 1, isTrusted: trusted },
    cwd,
    async *read() {
      const queue = [];
      let wake;
      const push = (value) => {
        if (value) queue.push(value);
        wake?.();
      };
      readers.add(push);
      try {
        while (!done || queue.length) {
          if (queue.length) yield queue.shift();
          else await new Promise((resolve5) => wake = resolve5);
        }
      } finally {
        readers.delete(push);
      }
    },
    output(data) {
      const text = decoder.decode(data, { stream: !!data });
      for (const push of readers) push(text);
    },
    finish() {
      done = true;
      this.output();
    }
  };
}
function endShell(t, exitCode) {
  const execution2 = t.running;
  if (!execution2) return;
  t.running = void 0;
  execution2.finish();
  shellEnded.fire({ terminal: t, shellIntegration: t.shellIntegration, execution: execution2, exitCode });
}
function updateShell(t, item) {
  if (t.state.isInteractedWith !== !!item.interacted) {
    t.state = { isInteractedWith: !!item.interacted };
    stateChanged.fire(t);
  }
  if (item.cwd && t.shellIntegration?.cwd?.fsPath !== item.cwd) {
    const integration = t.shellIntegration ?? { executeCommand(command, args) {
      if (!terminalList.includes(t)) throw Error("Terminal closed");
      const quote = (s) => "'" + String(s).replaceAll("'", "'\\''") + "'";
      const line = args ? [command, ...args].map(quote).join(" ") : command;
      const result = execution(line, this.cwd, true);
      t.queue.push(result);
      t.sendText(line);
      return result;
    } };
    integration.cwd = Uri.file(item.cwd);
    t.shellIntegration = integration;
    terminalIntegrationChanged.fire({ terminal: t, shellIntegration: integration });
  }
  for (const e of item.events ?? []) {
    if (e.line !== void 0) {
      endShell(t);
      const run2 = t.running = t.queue.shift() ?? execution(e.line, e.cwd ? Uri.file(e.cwd) : void 0);
      shellStarted.fire({ terminal: t, shellIntegration: t.shellIntegration, execution: run2 });
    } else if (e.data) t.running?.output(Buffer.from(e.data, "base64"));
    else endShell(t, e.code ?? void 0);
  }
}
function terminalHandle(options, request) {
  let pid;
  const terminal = {
    state: { isInteractedWith: false },
    queue: [],
    name: options.name ?? options.shellPath ?? "Terminal",
    creationOptions: options,
    processId: new Promise((resolve5) => {
      pid = resolve5;
    }),
    request,
    show(preserveFocus = false) {
      terminalEvent("show", { id: this.id, request, preserveFocus });
    },
    hide() {
      terminalEvent("hide", { id: this.id, request });
    },
    sendText(text, shouldExecute = true) {
      terminalEvent("send", { id: this.id, request, text, shouldExecute });
    },
    dispose() {
      if (!this.exitStatus && !this.disposing) {
        this.disposing = true;
        terminalEvent("dispose", { id: this.id, request });
      }
    },
    resolvePid: pid
  };
  return terminal;
}
function stopPty(t) {
  if (t.ptyClosed) return;
  t.ptyClosed = true;
  for (const d of t.ptyListeners ?? []) d.dispose();
  try {
    t.creationOptions.pty?.close();
  } catch (error) {
    console.warn(error);
  }
}
function updatePty(t, item) {
  const p = t.creationOptions.pty;
  if (!p || !item.dimensions || t.ptyClosed || t.disposing) return;
  const send2 = (action, data) => {
    if (!t.ptyClosed) terminalEvent(action, { id: t.id, request: t.request, ...data });
  };
  try {
    if (!t.ptyListeners) {
      t.ptyListeners = [];
      t.ptyListeners.push(p.onDidWrite((text) => send2("ptyWrite", { text })));
      if (p.onDidClose) t.ptyListeners.push(p.onDidClose((code) => {
        t.ptyCode = code;
        send2("ptyExit", { code: code ?? 0 });
      }));
      if (p.onDidChangeName) t.ptyListeners.push(p.onDidChangeName((name) => send2("ptyName", { name })));
      t.dimensions = item.dimensions;
      p.open(t.dimensions);
    } else if (t.dimensions.columns !== item.dimensions.columns || t.dimensions.rows !== item.dimensions.rows) {
      t.dimensions = item.dimensions;
      p.setDimensions?.(t.dimensions);
    }
    for (const text of item.input ?? []) p.handleInput?.(text);
  } catch (error) {
    console.warn(error);
    send2("ptyExit", { code: 1 });
  }
}
function createTerminal(name, shellPath, shellArgs) {
  const options = typeof name === "object" ? name : { name, shellPath, shellArgs };
  if (options.pty && typeof options.pty.open !== "function") throw Error("Invalid pseudoterminal");
  const cwd = options.cwd;
  if (cwd instanceof Uri && cwd.scheme !== "file") throw new Error("A terminal needs a local directory");
  const request = ++nextTerminal;
  const terminal = terminalHandle(options, request);
  terminalEvent("create", {
    request,
    pty: !!options.pty,
    name: options.name,
    shell: options.shellPath,
    args: options.shellArgs,
    cwd: cwd instanceof Uri ? cwd.fsPath : cwd ?? api.workspace.workspaceFolders?.[0]?.uri.fsPath,
    env: options.env,
    strict: !!options.strictEnv
  });
  pendingTerminals.set(request, terminal);
  return terminal;
}
function updateTerminals(event) {
  const previous = terminalList, oldActive = activeTerminal;
  terminalList = event.items.map((item) => {
    const t = previous.find((t2) => t2.id === item.id) ?? pendingTerminals.get(item.request) ?? terminalHandle({ name: item.name });
    pendingTerminals.delete(item.request);
    t.id = item.id;
    t.nativePid = item.pid;
    t.name = item.name;
    t.resolvePid(item.pid ?? void 0);
    return t;
  });
  activeTerminal = terminalList.find((t) => t.id === event.active);
  for (const item of event.ended ?? []) {
    const t = pendingTerminals.get(item.request);
    if (!t) continue;
    pendingTerminals.delete(item.request);
    t.id = item.id;
    t.nativePid = item.pid;
    t.resolvePid(item.pid);
    previous.push(t);
    terminalOpened.fire(t);
  }
  const failed = pendingTerminals.get(event.failed);
  if (failed) pendingTerminals.delete(event.failed);
  for (const t of [...previous, ...failed ? [failed] : []]) if (!terminalList.includes(t)) {
    stopPty(t);
    endShell(t);
    for (const run2 of t.queue) run2.finish();
    t.queue = [];
    t.shellIntegration = void 0;
    t.resolvePid(void 0);
    const ended = event.ended?.find((item) => item.id === t.id);
    t.exitStatus = { code: ended?.code, reason: t.disposing ? 4 : ended ? 2 : t === failed ? 0 : 3 };
    terminalClosed.fire(t);
  }
  for (const t of terminalList) if (!previous.includes(t)) terminalOpened.fire(t);
  terminalList.forEach((t, i) => {
    updateShell(t, event.items[i]);
    updatePty(t, event.items[i]);
  });
  if (activeTerminal !== oldActive) terminalActivated.fire(activeTerminal);
}
function terminalEnvironment(extension) {
  if (terminalEnvironments.has(extension)) return terminalEnvironments.get(extension);
  const values = /* @__PURE__ */ new Map();
  const sync = () => windowEvent({ kind: "terminal", action: "environment", data: { extension, values: [...values] } });
  const set = (type, key, value, options) => {
    values.set(key, { type, value, options });
    sync();
  };
  const collection = {
    persistent: false,
    get: (key) => values.get(key),
    [Symbol.iterator]: () => values.entries(),
    forEach(fn, that) {
      for (const [key, value] of values) fn.call(that, key, value, this);
    },
    replace: (...args) => set(1, ...args),
    append: (...args) => set(2, ...args),
    prepend: (...args) => set(3, ...args),
    delete(key) {
      values.delete(key);
      sync();
    },
    clear() {
      values.clear();
      sync();
    }
  };
  terminalEnvironments.set(extension, collection);
  return collection;
}

// src/vscode_fs.mjs
import { createHash as createHash2 } from "node:crypto";
import { isAbsolute, posix as posix3, relative, resolve as resolve2, sep as sep2 } from "node:path";
import { existsSync, watch } from "node:fs";
import { matchesGlob } from "node:path";
import * as localFiles from "node:fs/promises";
var FileSystemError = class _FileSystemError extends Error {
  constructor(message, code = "Unknown") {
    super(String(message ?? code));
    this.name = this.code = code;
  }
  static FileExists(uri) {
    return new _FileSystemError(uri?.toString() ?? "FileExists", "FileExists");
  }
  static FileNotFound(uri) {
    return new _FileSystemError(uri?.toString() ?? "FileNotFound", "FileNotFound");
  }
  static FileNotADirectory(uri) {
    return new _FileSystemError(uri?.toString() ?? "FileNotADirectory", "FileNotADirectory");
  }
  static FileIsADirectory(uri) {
    return new _FileSystemError(uri?.toString() ?? "FileIsADirectory", "FileIsADirectory");
  }
  static NoPermissions(uri) {
    return new _FileSystemError(uri?.toString() ?? "NoPermissions", "NoPermissions");
  }
  static Unavailable(uri) {
    return new _FileSystemError(uri?.toString() ?? "Unavailable", "Unavailable");
  }
};
var fileTypes = { Unknown: 0, File: 1, Directory: 2, SymbolicLink: 64 };
var fileProviders = /* @__PURE__ */ new Map();
var filesystemReplies = /* @__PURE__ */ new Map();
var nextFilesystemId = 0;
function filesystemSend(payload) {
  const message = serviceFrame(payload);
  if (languageSession) languageSession.send({ method: "dotdir/filesystem", params: message });
  else send({ type: "filesystem", message });
}
function filesystemRequest(params) {
  const id = ++nextFilesystemId;
  return new Promise((resolve5, reject) => {
    filesystemReplies.set(id, { resolve: resolve5, reject });
    filesystemSend({ op: "request", id, params });
  });
}
function registerFileSystemProvider(scheme, provider, options = {}) {
  if (!/^[a-z][a-z0-9+.-]*$/.test(scheme) || ["file", "ext-logs", "ftp", "webdav", "smb", "s3"].includes(scheme) || fileProviders.has(scheme))
    throw new Error("Unavailable filesystem scheme: " + scheme);
  const record = { watches: /* @__PURE__ */ new Map(), provider, readonly: !!options.isReadonly };
  fileProviders.set(scheme, record);
  filesystemSend({ op: "register", scheme, readonly: record.readonly });
  const listener = provider.onDidChangeFile?.((events) => {
    const changes = events.filter((e) => e.uri.scheme === scheme).map((e) => ({ type: e.type, uri: e.uri.toString() }));
    if (!changes.length) return;
    deliverChanges(changes);
    filesystemSend({ op: "changed", scheme, changes });
  });
  return { dispose() {
    if (fileProviders.get(scheme) !== record) return;
    listener?.dispose();
    record.watch?.dispose();
    for (const watch2 of record.watches.values()) watch2.dispose();
    fileProviders.delete(scheme);
    filesystemSend({ op: "dispose", scheme });
  } };
}
var fileKind = (info) => info.isDirectory() ? 2 : info.isFile() ? 1 : info.isSymbolicLink() ? 64 : 0;
var localProvider = {
  async stat(uri) {
    const link = await localFiles.lstat(uri.fsPath);
    const info = link.isSymbolicLink() ? await localFiles.stat(uri.fsPath).catch(() => link) : link;
    return { type: fileKind(info) | (link.isSymbolicLink() ? 64 : 0), size: info.size, mtime: info.mtimeMs, ctime: info.ctimeMs };
  },
  readFile: (uri) => localFiles.readFile(uri.fsPath),
  async readDirectory(uri) {
    return (await localFiles.readdir(uri.fsPath, { withFileTypes: true })).map((entry) => [entry.name, fileKind(entry)]);
  },
  async writeFile(uri, data) {
    await localFiles.mkdir(resolve2(uri.fsPath, ".."), { recursive: true });
    await localFiles.writeFile(uri.fsPath, data);
  },
  async createDirectory(uri) {
    await localFiles.mkdir(uri.fsPath, { recursive: true });
  },
  async delete(uri, { recursive }) {
    if (!recursive && (await localFiles.lstat(uri.fsPath)).isDirectory()) await localFiles.rmdir(uri.fsPath);
    else await localFiles.rm(uri.fsPath, { recursive: !!recursive });
  },
  async copy(uri, target, { overwrite = false }) {
    if (!overwrite) {
      try {
        await localFiles.lstat(target.fsPath);
        throw FileSystemError.FileExists(target);
      } catch (error) {
        if (error.code !== "ENOENT") throw error;
      }
    }
    await localFiles.cp(uri.fsPath, target.fsPath, { recursive: true, force: overwrite, errorOnExist: !overwrite, verbatimSymlinks: true });
  }
};
async function providerCall(record, method, uri, args) {
  const provider = record.provider;
  if (!["stat", "readDirectory", "readFile"].includes(method) && record.readonly) throw FileSystemError.NoPermissions(uri);
  if (typeof provider[method] !== "function") throw FileSystemError.Unavailable(method + " on " + uri);
  return provider[method](uri, ...args);
}
async function workspaceFileCall(method, uri, ...args) {
  try {
    if (["rename", "copy"].includes(method) && uri.scheme !== args[0].scheme)
      throw FileSystemError.Unavailable("Transfer between filesystem schemes");
    if (method === "delete" && args[0]?.useTrash) throw FileSystemError.Unavailable("Trash is unavailable through workspace.fs");
    const local = uri.scheme === "file";
    const record = local ? { provider: localProvider } : fileProviders.get(uri.scheme);
    if (record && (!local || localProvider[method])) return await providerCall(record, method, uri, args);
    const data = method === "writeFile" ? Buffer.from(args[0]).toString("base64") : void 0;
    const target = ["rename", "copy"].includes(method) ? args[0].toString() : void 0;
    const options = method === "delete" ? args[0] : args[1];
    const result = await filesystemRequest({ method, uri: uri.toString(), target, data, options });
    return method === "readFile" ? Buffer.from(result, "base64") : result;
  } catch (e) {
    const code = { ENOENT: "FileNotFound", EEXIST: "FileExists", EACCES: "NoPermissions", EPERM: "NoPermissions", ENOTDIR: "FileNotADirectory", EISDIR: "FileIsADirectory" }[e.code];
    if (code) throw new FileSystemError(e.message, code);
    throw e;
  }
}
var workspaceFs = {
  stat: (uri) => workspaceFileCall("stat", uri),
  readDirectory: (uri) => workspaceFileCall("readDirectory", uri),
  readFile: (uri) => workspaceFileCall("readFile", uri),
  writeFile: (uri, data) => workspaceFileCall("writeFile", uri, data, { create: true, overwrite: true }),
  createDirectory: (uri) => workspaceFileCall("createDirectory", uri),
  delete: (uri, options = {}) => workspaceFileCall("delete", uri, options),
  rename: (uri, target, options = {}) => workspaceFileCall("rename", uri, target, options),
  copy: (uri, target, options = {}) => workspaceFileCall("copy", uri, target, options),
  isWritableFileSystem: (scheme) => scheme === "file" || (fileProviders.has(scheme) ? !fileProviders.get(scheme).readonly : scheme === "ext-logs" ? false : void 0)
};
var pendingFileCalls = /* @__PURE__ */ new Set();
async function receiveFilesystem(message) {
  const { op, id, params } = message;
  if (op === "changed") return deliverChanges(message.changes);
  if (op === "watch" || op === "unwatch") {
    const record = fileProviders.get(message.scheme);
    if (!record) return;
    record.watches.get(id)?.dispose();
    record.watches.delete(id);
    if (op === "watch") {
      const handle = startWatch(record, Uri.parse(message.uri));
      if (handle) record.watches.set(id, handle);
    }
    return;
  }
  if (op === "result") {
    const reply = filesystemReplies.get(id);
    filesystemReplies.delete(id);
    if (message.error) reply?.reject(new FileSystemError(message.error, message.code));
    else reply?.resolve(message.value);
    return;
  }
  if (op === "cancel") {
    pendingFileCalls.delete(id);
    return;
  }
  if (op !== "call") return;
  pendingFileCalls.add(id);
  const active = () => pendingFileCalls.has(id);
  try {
    const uri = Uri.parse(params.uri);
    let record = fileProviders.get(uri.scheme);
    if (!record) {
      const owner = [...extensions.values()].find((ext) => ext.metadata.packageJSON.activationEvents?.includes("onFileSystem:" + uri.scheme));
      if (owner) await activatePackage(owner);
      if (!active()) return;
      record = fileProviders.get(uri.scheme);
    }
    if (!record) throw FileSystemError.Unavailable(uri);
    const { method, options = {} } = params;
    const args = method === "writeFile" ? [Buffer.from(params.data, "base64"), options] : params.target ? [Uri.parse(params.target), options] : method === "delete" ? [options] : [];
    let value;
    if (method === "saveDocument") {
      const before = await providerCall(record, "readFile", uri, []);
      if (!active() || fileProviders.get(uri.scheme) !== record) throw FileSystemError.Unavailable(uri);
      if (createHash2("sha256").update(before).digest("hex") !== params.digest)
        throw new Error("The file changed after it was opened. Your edits are still open.");
      await providerCall(record, "writeFile", uri, [Buffer.from(params.data, "base64"), { create: false, overwrite: true }]);
    } else if (method === "panelDirectory") {
      record.watch ??= record.provider.watch?.(Uri.from({ scheme: uri.scheme, path: "/" }), { recursive: true, excludes: [] });
      const entries = await providerCall(record, "readDirectory", uri, []);
      value = [];
      for (let i = 0; i < entries.length; i += 16) {
        if (!active() || fileProviders.get(uri.scheme) !== record) throw FileSystemError.Unavailable(uri);
        const listed = await Promise.all(entries.slice(i, i + 16).map(async ([name, type]) => {
          if (!name || name === "." || name === ".." || /[/\\]/.test(name))
            throw new Error("Invalid filesystem entry: " + name);
          let info;
          try {
            info = await record.provider.stat(Uri.joinPath(uri, name));
          } catch {
          }
          return { name, directory: !!((info?.type ?? type) & 2), size: info?.size ?? 0, modifiedMs: Math.max(0, Math.trunc(info?.mtime ?? 0)) };
        }));
        value.push(...listed);
      }
    } else {
      value = await providerCall(record, method, uri, args);
      if (method === "stat") {
        const { type, size, ctime, mtime, permissions } = value;
        value = { type, size, ctime, mtime, permissions };
      }
    }
    if (method === "readFile") {
      if (value.byteLength > params.limit) throw new Error("File exceeds the requested read limit");
      value = Buffer.from(value).toString("base64");
    }
    if (active()) filesystemSend({ op: "result", id, value });
  } catch (error) {
    if (active()) filesystemSend({ op: "result", id, error: String(error.message ?? error), code: error.code });
  } finally {
    pendingFileCalls.delete(id);
  }
}
function pathMatches(glob, path) {
  if (typeof glob !== "string") {
    const base = glob.baseUri?.fsPath ?? glob.base;
    if (!base) return false;
    path = relative(base, path);
    if (path === ".." || path.startsWith(".." + sep2) || isAbsolute(path)) return false;
    glob = glob.pattern;
  }
  return matchesGlob(path.split(sep2).join("/"), glob) || isAbsolute(path) && matchesGlob(path.slice(1).split(sep2).join("/"), glob);
}
var RelativePattern = class {
  constructor(base, pattern) {
    this.baseUri = typeof base === "string" ? Uri.file(base) : base.uri ?? base;
    this.base = this.baseUri.fsPath;
    this.pattern = pattern;
  }
};
function searchRoots(pattern) {
  if (typeof pattern !== "string") return [pattern.baseUri ?? Uri.file(pattern.base)];
  return (api.workspace.workspaceFolders ?? []).map((folder) => folder.uri);
}
function matchesUri(root, pattern, uri, directory = false) {
  const base = typeof pattern === "string" ? root : pattern.baseUri ?? Uri.file(pattern.base);
  if (base.scheme !== uri.scheme || base.authority !== uri.authority) return false;
  const path = posix3.relative(base.path || "/", uri.path);
  if (path === ".." || path.startsWith("../")) return false;
  const glob = typeof pattern === "string" ? pattern : pattern.pattern;
  return matchesGlob(path, glob) || directory && glob.endsWith("/**") && matchesGlob(path, glob.slice(0, -3));
}
async function findFiles(include, exclude, maxResults = Infinity, token) {
  const defaults = api.workspace.getConfiguration("files").get("exclude");
  const exclusions = exclude === void 0 ? Object.entries({ "**/.git": true, ...defaults }).filter(([, v]) => v === true).map(([k]) => k) : exclude === null ? [] : [exclude];
  const found = [];
  for (const root of searchRoots(include)) {
    const pending = [root];
    while (pending.length && found.length < maxResults && !token?.isCancellationRequested) {
      const dir = pending.pop();
      let entries;
      try {
        entries = await workspaceFs.readDirectory(dir);
      } catch (error) {
        if (["ENOENT", "EACCES", "EPERM", "ENOTDIR", "FileNotFound", "FileNotADirectory", "NoPermissions", "Unavailable"].includes(error.code)) continue;
        throw error;
      }
      for (const [name, kind] of entries) {
        if (token?.isCancellationRequested || found.length >= maxResults) break;
        if (!name || name === "." || name === ".." || name.includes("/")) continue;
        const uri = Uri.joinPath(dir.path ? dir : dir.with({ path: "/" }), name);
        const directory = !!(kind & fileTypes.Directory);
        if (exclusions.some((pattern) => matchesUri(root, pattern, uri, directory))) continue;
        if (directory && !(kind & fileTypes.SymbolicLink)) pending.push(uri);
        else if (!directory && matchesUri(root, include, uri)) {
          const type = kind === fileTypes.SymbolicLink ? (await workspaceFs.stat(uri).catch(() => ({}))).type : kind;
          if (type & fileTypes.File) found.push(uri);
        }
      }
    }
  }
  return token?.isCancellationRequested ? [] : found;
}
var virtualWatchers = /* @__PURE__ */ new Set();
function deliverChanges(changes = []) {
  for (const event of changes) {
    const uri = Uri.parse(event.uri);
    for (const handler of virtualWatchers) handler(event.type, uri);
  }
}
function startWatch(record, uri) {
  try {
    return record.provider.watch?.(uri, { recursive: true, excludes: [] });
  } catch (error) {
    console.error(error);
  }
}
function subscribeWatch(root, callback) {
  const id = ++nextFilesystemId;
  const scheme = root.scheme;
  const record = fileProviders.get(scheme);
  virtualWatchers.add(callback);
  const handle = record && startWatch(record, root);
  if (!record) filesystemSend({ op: "watch", scheme, id, uri: root.toString() });
  return { dispose() {
    if (!virtualWatchers.delete(callback)) return;
    handle?.dispose();
    if (!record) filesystemSend({ op: "unwatch", scheme, id });
  } };
}
function createFileSystemWatcher(pattern, ignoreCreate, ignoreChange, ignoreDelete) {
  const create = new EventEmitter(), change = new EventEmitter(), remove = new EventEmitter();
  const locations = searchRoots(pattern);
  const roots = locations.filter((uri) => uri.scheme === "file").map((uri) => uri.fsPath);
  const subscriptions = locations.filter((uri) => uri.scheme !== "file").map((root) => subscribeWatch(root, (type, uri) => {
    if (!matchesUri(root, pattern, uri)) return;
    if (type === 1 && !ignoreChange) change.fire(uri);
    if (type === 2 && !ignoreCreate) create.fire(uri);
    if (type === 3 && !ignoreDelete) remove.fire(uri);
  }));
  const entries = /* @__PURE__ */ new Map();
  const matches = (root, path) => pathMatches(typeof pattern === "string" ? { base: root, pattern } : pattern, path);
  const writes = languageSession?.beforeWorkspaceWrite.event((path) => {
    if (roots.some((root) => root && matches(root, path))) entries.set(path, true);
  });
  const watchers = roots.flatMap((root) => {
    if (!root) return [];
    try {
      const watcher = watch(root, { recursive: true, persistent: false }, (event, name) => {
        if (!name) return;
        const path = resolve2(root, name);
        if (!matches(root, path)) return;
        const uri = Uri.file(path);
        if (event === "change" || entries.get(path) && existsSync(path)) {
          entries.set(path, true);
          if (!ignoreChange) change.fire(uri);
        } else if (existsSync(path)) {
          entries.set(path, true);
          if (!ignoreCreate) create.fire(uri);
        } else {
          entries.delete(path);
          if (!ignoreDelete) remove.fire(uri);
        }
      });
      watcher.on("error", (error) => console.error(error));
      languageSession?.readers.add(watcher);
      return [watcher];
    } catch (error) {
      console.error(error);
      return [];
    }
  });
  return {
    ignoreCreateEvents: !!ignoreCreate,
    ignoreChangeEvents: !!ignoreChange,
    ignoreDeleteEvents: !!ignoreDelete,
    onDidCreate: create.event,
    onDidChange: change.event,
    onDidDelete: remove.event,
    dispose: () => {
      writes?.dispose();
      for (const sub of subscriptions) sub.dispose();
      for (const watcher of watchers) {
        watcher.close();
        languageSession?.readers.delete(watcher);
      }
      create.dispose();
      change.dispose();
      remove.dispose();
    }
  };
}

// src/extension_trees.mjs
var extensionTrees = /* @__PURE__ */ new Map();
var TreeItem = class {
  constructor(value, collapsibleState = 0) {
    if (value?.scheme) this.resourceUri = value;
    else this.label = value;
    this.collapsibleState = collapsibleState;
  }
};
function createTreeView(id, { treeDataProvider: provider, canSelectMany = false }) {
  if (extensionTrees.has(id)) throw new Error("View already registered: " + id);
  const picker = api.window.createQuickPick();
  picker.canSelectMany = canSelectMany;
  picker.matchOnDescription = true;
  const events = Object.fromEntries(
    ["ExpandElement", "CollapseElement", "ChangeSelection", "ChangeVisibility", "ChangeCheckboxState"].map(
      (k) => [k, new EventEmitter()]
    )
  );
  const expanded = /* @__PURE__ */ new Map();
  let generation = 0, disposed = false, visible = false, selection = [], title = id, description = "";
  let message = "";
  const key = (element, item) => item.id ?? element;
  function select(rows) {
    const next = rows.map((r) => r.element);
    if (selection.length === next.length && selection.every((e, i) => e === next[i])) return;
    selection = next;
    events.ChangeSelection.fire({ selection });
  }
  function toggle(row, open) {
    expanded.set(row.key, open);
    events[open ? "ExpandElement" : "CollapseElement"].fire({ element: row.element });
  }
  async function refresh(target, options = {}) {
    if (!visible || disposed) return;
    const pass = ++generation;
    picker.busy = true;
    const rows = [];
    async function visit(parent, depth, extra) {
      for (const element of await provider.getChildren(parent) ?? []) {
        if (generation !== pass) return;
        const item = await provider.getTreeItem(element);
        if (!item) continue;
        const k = key(element, item);
        const branch = !!item.collapsibleState;
        const forced = options.parents?.has(k) || k === target && options.expand;
        if (branch && (forced || extra > 0) && !expanded.get(k)) toggle({ key: k, element }, true);
        const open = branch && (expanded.get(k) ?? item.collapsibleState === 2);
        const label = item.label?.label ?? item.label ?? item.resourceUri?.path.split("/").pop() ?? "";
        rows.push({
          element,
          key: k,
          item,
          branch,
          open,
          iconPath: item.iconPath,
          resourceUri: item.resourceUri,
          label: "  ".repeat(depth) + (branch ? open ? "\u25BE " : "\u25B8 " : "  ") + label,
          description: typeof item.description === "string" ? item.description : void 0
        });
        if (open) await visit(element, depth + 1, k === target ? Number(options.expand) - 1 : extra - 1);
      }
    }
    try {
      await visit(void 0, 0, 0);
      if (generation !== pass) return;
      picker.keys?.clear();
      picker.items = rows;
      const selected = rows.filter((r) => selection.includes(r.element));
      const found = rows.find((r) => r.key === target);
      if (found) picker.activeItems = [found];
      picker.selectedItems = found && options.select !== false ? [found] : selected;
      select(picker.selectedItems);
    } finally {
      if (generation === pass) picker.busy = false;
    }
  }
  const report = (error) => api.window.showErrorMessage(String(error?.message ?? error));
  function heading() {
    picker.title = [title, description].filter(Boolean).join(" \xB7 ");
    picker.placeholder = typeof message === "string" ? message : message?.value;
  }
  function show() {
    if (disposed) throw new Error("View disposed: " + id);
    if (!visible) {
      visible = true;
      heading();
      picker.show();
      events.ChangeVisibility.fire({ visible });
    }
  }
  picker.onDidHide(() => {
    generation++;
    visible = false;
    events.ChangeVisibility.fire({ visible });
  });
  picker.onDidChangeSelection(select);
  picker.onDidAccept(async () => {
    const row = picker.selectedItems[0] ?? picker.activeItems[0];
    if (!row) return;
    try {
      select([row]);
      if (row.branch) {
        toggle(row, !row.open);
        await refresh(row.key);
      } else {
        const item = await provider.resolveTreeItem?.(row.item, row.element, new CancellationTokenSource().token) ?? row.item;
        if (item.command)
          await api.commands.executeCommand(item.command.command, ...item.command.arguments ?? []);
        else if (item.resourceUri) await api.commands.executeCommand("vscode.open", item.resourceUri);
        if (item.command || item.resourceUri) picker.hide();
      }
    } catch (error) {
      report(error);
    }
  });
  const change = provider.onDidChangeTreeData?.(() => refresh().catch(report));
  const view = {
    onDidExpandElement: events.ExpandElement.event,
    onDidCollapseElement: events.CollapseElement.event,
    onDidChangeSelection: events.ChangeSelection.event,
    onDidChangeVisibility: (
      /** @type {import('vscode').TreeView<unknown>['onDidChangeVisibility']} */
      events.ChangeVisibility.event
    ),
    onDidChangeCheckboxState: events.ChangeCheckboxState.event,
    get visible() {
      return visible;
    },
    get selection() {
      return selection;
    },
    get title() {
      return title;
    },
    set title(v) {
      title = v;
      heading();
    },
    get description() {
      return description;
    },
    set description(v) {
      description = v;
      heading();
    },
    get message() {
      return message;
    },
    set message(v) {
      message = v;
      heading();
    },
    async reveal(element, options = {}) {
      show();
      const parents = /* @__PURE__ */ new Set();
      for (let p = await provider.getParent?.(element); p != null; p = await provider.getParent(p)) {
        const k = key(p, await provider.getTreeItem(p));
        if (parents.has(k)) throw new Error("Circular tree parent");
        parents.add(k);
      }
      await refresh(key(element, await provider.getTreeItem(element)), { ...options, parents });
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      generation++;
      change?.dispose();
      picker.dispose();
      for (const e of Object.values(events)) e.dispose();
      extensionTrees.delete(id);
      languageSession?.publishCommands();
    }
  };
  extensionTrees.set(id, async () => {
    const hidden = new Promise((resolve5) => {
      const sub = picker.onDidHide(() => {
        sub.dispose();
        resolve5();
      });
    });
    show();
    try {
      await refresh();
      await hidden;
    } finally {
      picker.hide();
    }
  });
  languageSession?.publishCommands();
  return view;
}

// src/extension_scm.mjs
var repositories = /* @__PURE__ */ new Set();
var repositorySerial = 0;
function createSourceControl(id, label, rootUri) {
  const owner = commandLog.getStore();
  const key = "dotdir.scm." + ++repositorySerial;
  const groups = /* @__PURE__ */ new Set(), changed = new EventEmitter(), selected = new EventEmitter();
  const status = makeStatusItem(key, 1, 0, void 0, rootUri?.fsPath);
  const commandItems = [];
  let statusBarCommands;
  const subscriptions = [];
  const progress = /* @__PURE__ */ new Map();
  let disposed = false, count, draft = "", accept, action, view;
  const inputBox = {
    enabled: true,
    visible: true,
    placeholder: "Commit message",
    get value() {
      return draft;
    },
    set value(text) {
      draft = String(text);
      refresh();
    }
  };
  const edit = {}, submit = {};
  const command = (suffix, run2) => {
    const name = key + "." + suffix;
    subscriptions.push(api.commands.registerCommand(name, run2));
    return { command: name, title: suffix };
  };
  const editCommand = command("message", async () => {
    if (!inputBox.enabled) return;
    const text = await showInputBox({
      title: label,
      value: draft,
      placeHolder: inputBox.placeholder,
      validateInput: async (value) => (await inputBox.validateInput?.(value, value.length))?.message
    });
    if (text !== void 0) inputBox.value = text;
  });
  const submitCommand = command("accept", async () => {
    const cmd = action?.command ?? accept;
    if (cmd && inputBox.enabled && action?.enabled !== false)
      await api.commands.executeCommand(cmd.command, ...cmd.arguments ?? []);
  });
  function refresh() {
    if (disposed || !view) return;
    const n = count ?? [...groups].reduce((sum, g) => sum + g.resourceStates.length, 0);
    const busy = [...progress.values()].at(-1);
    status.text = (busy ? "$(sync~spin) " : "$(source-control) ") + label + " " + n;
    status.tooltip = [rootUri?.fsPath, busy].filter(Boolean).join(" \xB7 ");
    view.description = busy ?? rootUri?.fsPath;
    changed.fire(void 0);
  }
  const provider = {
    onDidChangeTreeData: changed.event,
    getChildren(group) {
      if (group) return group.resourceStates;
      return [
        ...inputBox.visible ? [edit] : [],
        ...action?.command || accept ? [submit] : [],
        ...[...groups].filter((g) => !g.hideWhenEmpty || g.resourceStates.length)
      ];
    },
    getTreeItem(row) {
      if (row === edit)
        return { label: draft || inputBox.placeholder, description: "Edit message", command: editCommand };
      if (row === submit)
        return { label: action?.command?.title ?? accept?.title ?? "Commit", command: submitCommand };
      if (groups.has(row))
        return {
          id: row.id,
          label: row.label,
          description: String(row.resourceStates.length),
          collapsibleState: 2
        };
      return {
        resourceUri: row.resourceUri,
        description: row.decorations?.tooltip,
        iconPath: row.decorations?.iconPath,
        command: row.command
      };
    }
  };
  view = createTreeView(key, { treeDataProvider: provider });
  view.title = label;
  const repo = {
    id,
    label,
    rootUri,
    inputBox,
    get selected() {
      return view.visible;
    },
    onDidChangeSelection: selected.event,
    get statusBarCommands() {
      return statusBarCommands;
    },
    set statusBarCommands(commands) {
      if (disposed) return;
      statusBarCommands = commands;
      const entries = commands ?? [];
      while (commandItems.length > entries.length) commandItems.pop().dispose();
      entries.forEach((entry, index) => {
        const item = commandItems[index] ??= makeStatusItem(
          key + ".status." + index,
          1,
          -1 - index,
          void 0,
          rootUri?.fsPath
        );
        item.text = entry.title;
        item.tooltip = entry.tooltip;
        item.command = entry.command ? entry : void 0;
        item.show();
      });
    },
    get count() {
      return count;
    },
    set count(v) {
      count = v;
      refresh();
    },
    get acceptInputCommand() {
      return accept;
    },
    set acceptInputCommand(v) {
      accept = v;
      refresh();
    },
    get actionButton() {
      return action;
    },
    set actionButton(v) {
      action = v;
      refresh();
    },
    createResourceGroup(id2, label2) {
      let resources = [];
      const group = {
        id: id2,
        label: label2,
        hideWhenEmpty: false,
        get resourceStates() {
          return resources;
        },
        set resourceStates(v) {
          resources = v;
          refresh();
        },
        dispose() {
          groups.delete(group);
          refresh();
        }
      };
      groups.add(group);
      refresh();
      return group;
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      repositories.delete(record);
      status.dispose();
      for (const item of commandItems.splice(0)) item.dispose();
      view.dispose();
      groups.clear();
      changed.dispose();
      selected.dispose();
      for (const sub of subscriptions) sub.dispose();
    }
  };
  const record = { repo, owner, progress, refresh };
  repositories.add(record);
  view.onDidChangeVisibility((e) => selected.fire(e.visible));
  status.command = command("open", () => extensionTrees.get(key)?.());
  refresh();
  status.show();
  return repo;
}
function repositoryProgress(owner, id) {
  const targets = [...repositories].filter((r) => r.owner === owner);
  const target = targets.find((r) => r.repo.selected) ?? (targets.length === 1 ? targets[0] : void 0);
  if (!target) return;
  return (message) => {
    if (message === void 0) target.progress.delete(id);
    else target.progress.set(id, message);
    target.refresh();
  };
}
var scm = {
  createSourceControl,
  get inputBox() {
    return [...repositories].find((r) => r.repo.selected)?.repo.inputBox ?? [...repositories][0]?.repo.inputBox;
  }
};

// src/vscode_git.mjs
import { isAbsolute as isAbsolute2, relative as relative2, resolve as resolve3, sep as sep3 } from "node:path";
var bundledGit = /* @__PURE__ */ new Map();
function gitFallback(id) {
  if (id !== "vscode.git" && id !== "vscode.git-base") return;
  if (api.workspace.getConfiguration("dotdir.git").get("enabled", true) === false) return;
  if (!bundledGit.has(id)) {
    let pending, exports;
    const changed = new EventEmitter();
    const metadata = {
      id,
      extensionKind: 2,
      extensionPath: "",
      extensionUri: Uri.parse("dotdir:/" + id),
      packageJSON: { publisher: "vscode", name: id.slice(7), version: "1.0.0", isBuiltin: true },
      get isActive() {
        return !!exports;
      },
      get exports() {
        return exports;
      },
      activate() {
        return pending ??= (async () => {
          const service = id === "vscode.git" ? await createGitService() : createGitBase();
          const enabled = () => id !== "vscode.git" || api.workspace.getConfiguration("git").get("enabled", true) !== false;
          let previous = enabled();
          api.workspace.onDidChangeConfiguration(() => {
            if (previous !== enabled()) changed.fire(previous = enabled());
          });
          return exports = {
            get enabled() {
              return enabled();
            },
            onDidChangeEnablement: changed.event,
            getAPI(version) {
              if (!enabled()) throw Error(id + " is disabled");
              if (version !== 1) throw Error("Unsupported Git API version " + version);
              return service;
            },
            ...id === "vscode.git" ? {
              getGitPath: async () => service.git.path,
              getRepositories: async () => service.repositories
            } : {}
          };
        })().catch((error) => {
          pending = void 0;
          throw error;
        });
      }
    };
    bundledGit.set(id, metadata);
  }
  return bundledGit.get(id);
}
function createGitBase() {
  const providers = /* @__PURE__ */ new Set();
  return {
    registerRemoteSourceProvider(provider) {
      providers.add(provider);
      return new Disposable(() => providers.delete(provider));
    },
    async getRemoteSourceActions(url) {
      return (await Promise.all([...providers].map(async (p) => await p.getRemoteSourceActions?.(url) ?? []))).flat();
    },
    async pickRemoteSource(options = {}) {
      const { title, placeholder: placeHolder, providerName, providerLabel, branch } = options;
      let provider = [...providers].find((p) => p.name === providerName);
      let url;
      if (!providerName) {
        const items = [...providers].map((p) => ({
          label: providerLabel?.(p) ?? p.label ?? p.name,
          provider: p
        }));
        items.push({
          label: typeof options.urlLabel === "string" ? options.urlLabel : "Enter repository URL\u2026"
        });
        if (options.showRecentSources)
          for (const p of providers)
            for (const source of await p.getRecentRemoteSources?.() ?? [])
              items.push({ label: source.name, provider: p, url: source.url });
        const choice = await api.window.showQuickPick(items, { title, placeHolder });
        if (!choice) return;
        provider = choice.provider;
        url = choice.url;
        if (!provider) url = await api.window.showInputBox({ title, placeHolder });
      }
      if (provider && !url) {
        const query = provider.supportsQuery ? await api.window.showInputBox({ title, placeHolder: provider.placeholder ?? placeHolder }) : void 0;
        if (provider.supportsQuery && query === void 0) return;
        const sources = await provider.getRemoteSources(query) ?? [];
        const choice = await api.window.showQuickPick(
          sources.map((s) => ({ ...s, label: s.name })),
          { title, placeHolder }
        );
        url = choice?.url;
      }
      if (Array.isArray(url))
        url = url.length === 1 ? url[0] : await api.window.showQuickPick(url, { title });
      if (!url || !branch) return url;
      const branches = await provider?.getBranches?.(url);
      if (!branches?.length) return { url };
      const selected = await api.window.showQuickPick(branches, { title, placeHolder: "Select a branch" });
      return selected ? { url, branch: selected } : void 0;
    }
  };
}
var gitStatuses = "INDEX_MODIFIED INDEX_ADDED INDEX_DELETED INDEX_RENAMED INDEX_COPIED MODIFIED DELETED UNTRACKED IGNORED INTENT_TO_ADD INTENT_TO_RENAME TYPE_CHANGED ADDED_BY_US ADDED_BY_THEM DELETED_BY_US DELETED_BY_THEM BOTH_ADDED BOTH_DELETED BOTH_MODIFIED".split(
  " "
);
function gitDisplayPath(path) {
  if (process.platform !== "win32") return path;
  return path.replace(/^\\\\\?\\UNC\\/i, "\\\\\\\\").replace(/^\\\\\?\\(?=[A-Za-z]:)/, "");
}
function gitContains(root, path) {
  const rel = relative2(gitDisplayPath(root), gitDisplayPath(path));
  return rel !== ".." && !rel.startsWith(".." + sep3) && !isAbsolute2(rel);
}
function gitRepository(root, refresh) {
  const displayRoot = gitDisplayPath(root);
  const changed = new EventEmitter(), committed = new EventEmitter(), checkedOut = new EventEmitter();
  const state = { onDidChange: changed.event, worktrees: [], untrackedChanges: [] };
  let signature;
  const update = (raw) => {
    const next = JSON.stringify(raw);
    if (signature === next) return;
    const { HEAD, refs, remotes, submodules, files } = raw;
    const switched = signature !== void 0 && state.HEAD.name !== HEAD.name;
    Object.assign(state, {
      HEAD,
      refs,
      remotes,
      submodules,
      indexChanges: [],
      mergeChanges: [],
      workingTreeChanges: []
    });
    for (const file2 of files) {
      const uri = Uri.file(resolve3(displayRoot, file2.path));
      const originalUri = file2.previous ? Uri.file(resolve3(displayRoot, file2.previous)) : uri;
      state[file2.group].push({
        uri,
        originalUri,
        renameUri: file2.previous ? uri : void 0,
        status: gitStatuses.indexOf(file2.status)
      });
    }
    const notify = signature !== void 0;
    signature = next;
    if (notify) changed.fire();
    if (switched) checkedOut.fire();
  };
  const change = (action, paths) => refresh({
    root,
    action,
    paths: paths.map(
      (p) => resolve3(root, relative2(displayRoot, resolve3(displayRoot, gitDisplayPath(p.fsPath ?? p))))
    )
  });
  const filter = (refs, query = {}) => {
    if (query.contains || query.sort && query.sort !== "alphabetically")
      throw Error("Unsupported Git ref query");
    const patterns = [query.pattern ?? ""].flat();
    return refs.filter((r) => patterns.some((p) => r.name.startsWith(p))).slice(0, query.count);
  };
  const repo = {
    rootUri: Uri.file(displayRoot),
    kind: "repository",
    isUsingVirtualFileSystem: false,
    state,
    onDidCommit: committed.event,
    onDidCheckout: checkedOut.event,
    checkout: (branch) => refresh({ root, action: "checkout", branch, current: state.HEAD.name }),
    status: () => refresh(),
    add: (paths) => change("stage", paths),
    revert: (paths) => change("unstage", paths),
    async commit(message, options = {}) {
      if (Object.values(options).some(Boolean)) throw Error("Only staged commits are supported");
      await refresh({ root, action: "commit", message });
      committed.fire();
    },
    async getRefs(query) {
      return filter(state.refs, query);
    },
    async getBranches(query = {}) {
      return filter(
        state.refs.filter((r) => r.type === 0 || query.remote && r.type === 1),
        query
      );
    },
    async getBranch(name) {
      const ref = state.HEAD.name === name ? state.HEAD : state.refs.find((r) => r.type !== 2 && r.name === name);
      if (!ref) throw Error("Unknown Git branch " + name);
      return ref;
    }
  };
  return { repo, update };
}
async function createGitService() {
  const base = await extensionMetadata("vscode.git-base").activate();
  const opened = new EventEmitter(), closed = new EventEmitter();
  const records = /* @__PURE__ */ new Map(), folders = /* @__PURE__ */ new Set();
  let queue = Promise.resolve(), generation = 0, busy = 0;
  function refresh(operation = {}) {
    const current2 = generation;
    busy++;
    const result = queue.then(async () => {
      if (current2 !== generation) throw Error("Git workspace changed");
      const snapshots = await filesystemRequest({ kind: "nativeGit", folders: [...folders], ...operation });
      if (current2 !== generation) return;
      for (const [root, { repo }] of records)
        if (!snapshots.some((s) => s.root === root)) {
          records.delete(root);
          closed.fire(repo);
        }
      for (const raw of snapshots) {
        const old = records.get(raw.root);
        const record = old ?? gitRepository(raw.root, refresh);
        record.update(raw);
        if (!old) {
          records.set(raw.root, record);
          opened.fire(record.repo);
        }
      }
    }).finally(() => busy--);
    queue = result.catch(() => {
    });
    return result;
  }
  const warn = (error) => console.warn("Git refresh failed:", error.message);
  api.workspace.onDidChangeWorkspaceFolders(() => {
    generation++;
    folders.clear();
    const folder = api.workspace.workspaceFolders?.[0]?.uri;
    for (const [root, { repo }] of records) {
      if (folder?.scheme === "file" && gitContains(root, folder.fsPath)) continue;
      records.delete(root);
      closed.fire(repo);
    }
    refresh().catch(warn);
  });
  await refresh().catch(warn);
  setInterval(() => {
    if (!busy) refresh().catch(warn);
  }, 2500).unref();
  return {
    refresh,
    ready: () => queue,
    state: "initialized",
    onDidChangeState: new EventEmitter().event,
    git: { path: "git" },
    onDidOpenRepository: opened.event,
    onDidCloseRepository: closed.event,
    get repositories() {
      return [...records.values()].map((r) => r.repo);
    },
    getRepository(uri) {
      if (uri?.scheme !== "file") return null;
      return this.repositories.filter((r) => gitContains(r.rootUri.fsPath, uri.fsPath)).sort((a, b) => b.rootUri.fsPath.length - a.rootUri.fsPath.length)[0] ?? null;
    },
    async openRepository(uri) {
      if (uri?.scheme !== "file") return null;
      folders.add(uri.fsPath);
      await refresh();
      return this.getRepository(uri);
    },
    async getRepositoryRoot(uri) {
      return (await this.openRepository(uri))?.rootUri ?? null;
    },
    registerRemoteSourceProvider: (provider) => base.getAPI(1).registerRemoteSourceProvider(provider)
  };
}
var gitCommands = [
  "git.api.getRepositories",
  "git.api.getRepositoryState",
  "git.api.getRemoteSources",
  "git-base.api.getRemoteSources",
  "git.refresh",
  "git.stage",
  "git.unstage"
];
function nativeGitCommand(id) {
  const owner = id.startsWith("git-base.") ? "vscode.git-base" : "vscode.git";
  return gitCommands.includes(id) && !extensions.has(owner) && !registered.has(id) && !remoteCommands.has(id) && !!gitFallback(owner);
}
async function runGitCommand(id, args) {
  if (id.endsWith(".getRemoteSources")) {
    if (id === "git.api.getRemoteSources")
      return api.commands.executeCommand("git-base.api.getRemoteSources", ...args);
    return (await extensionMetadata("vscode.git-base").activate()).getAPI(1).pickRemoteSource(args[0]);
  }
  const git = (await extensionMetadata("vscode.git").activate()).getAPI(1);
  await git.ready();
  if (id === "git.refresh") return git.refresh();
  if (id === "git.api.getRepositories") return git.repositories.map((r) => r.rootUri.toString());
  if (id === "git.api.getRepositoryState") {
    const state = git.getRepository(Uri.parse(args[0]))?.state;
    if (!state) return null;
    const ref = (r) => ({ ...r, type: ["Head", "RemoteHead", "Tag"][r.type] });
    const changes = (items) => items.map((c) => ({
      uri: c.uri.toString(),
      originalUri: c.originalUri.toString(),
      renameUri: c.renameUri?.toString(),
      status: gitStatuses[c.status]
    }));
    return {
      HEAD: ref(state.HEAD),
      refs: state.refs.map(ref),
      remotes: state.remotes,
      submodules: state.submodules,
      mergeChanges: changes(state.mergeChanges),
      indexChanges: changes(state.indexChanges),
      workingTreeChanges: changes(state.workingTreeChanges)
    };
  }
  const paths = /* @__PURE__ */ new Map();
  for (const arg of args.flat()) {
    const uri = arg.resourceUri ?? arg;
    const repo = git.getRepository(uri);
    if (!repo) throw Error("Select a file in an open Git repository");
    if (!paths.has(repo)) paths.set(repo, []);
    paths.get(repo).push(uri.fsPath);
  }
  if (!paths.size) throw Error("Specify files to change");
  for (const [repo, files] of paths) await repo[id === "git.stage" ? "add" : "revert"](files);
}

// src/chat.mjs
var participants = /* @__PURE__ */ new Map();
var ChatRequestTurn = class {
};
var ChatResponseTurn = class {
};
var ChatResponseMarkdownPart = class {
  constructor(value) {
    this.value = typeof value === "string" ? new MarkdownString(value) : value;
  }
};
var ChatResponseProgressPart = class {
  constructor(value) {
    this.value = value;
  }
};
var ChatResponseAnchorPart = class {
  constructor(value, title) {
    this.value = value;
    this.title = title;
  }
};
var ChatResponseReferencePart = class {
  constructor(value, iconPath) {
    Object.assign(this, { value, iconPath });
  }
};
var ChatResponseCommandButtonPart = class {
  constructor(value) {
    this.value = value;
  }
};
var ChatResponseFileTreePart = class {
  constructor(value, baseUri) {
    Object.assign(this, { value, baseUri });
  }
};
Object.assign(providerTypes, {
  ChatRequestTurn,
  ChatResponseTurn,
  ChatResponseMarkdownPart,
  ChatResponseProgressPart,
  ChatResponseAnchorPart,
  ChatResponseReferencePart,
  ChatResponseCommandButtonPart,
  ChatResponseFileTreePart,
  ChatResultFeedbackKind: { Unhelpful: 0, Helpful: 1 }
});
function createParticipant(id, requestHandler) {
  if (participants.has(id)) throw new Error("Duplicate chat participant " + id);
  const owner = commandLog.getStore(), feedback = new EventEmitter(), panels = /* @__PURE__ */ new Set();
  const participant = { id, requestHandler, onDidReceiveFeedback: feedback.event, dispose() {
    if (participants.get(id)?.participant !== participant) return;
    participants.delete(id);
    feedback.dispose();
    for (const panel of panels) panel.dispose();
  } };
  participants.set(id, { participant, owner, panels, feedback });
  return participant;
}
function chatHtml() {
  const nonce = globalThis.crypto.randomUUID();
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
function openConversation(id) {
  requireModelTrust();
  const entry = participants.get(id);
  if (!entry) throw new Error("Chat participant is unavailable: " + id);
  return commandLog.run(entry.owner, () => {
    const panel = createWebviewPanel("dotdir.chat", "Chat \xB7 " + id, 1, { enableScripts: true, retainContextWhenHidden: true, localResourceRoots: [] });
    entry.panels.add(panel);
    const history = [], rows = [], actions = [];
    let active, status = "", timer, closed = false;
    const render = () => {
      clearTimeout(timer);
      timer = void 0;
      if (!closed) void panel.webview.postMessage({ rows, status, busy: !!active });
    };
    const schedule = () => {
      timer ??= setTimeout(render, 35);
    };
    panel.onDidDispose(() => {
      closed = true;
      clearTimeout(timer);
      active?.cancel();
      entry.panels.delete(panel);
    });
    async function ask(prompt, command) {
      if (active || closed || !prompt.trim()) return;
      requireModelTrust();
      const source = active = new CancellationTokenSource(), token = source.token;
      const response = [], row = { name: id, text: "", actions: [] };
      rows.push({ name: "You", text: prompt, actions: [] }, row);
      status = "Working\u2026";
      render();
      const add = (label, fn) => row.actions.push({ label, index: actions.push(fn) - 1 });
      function push(part) {
        if (active !== source || token.isCancellationRequested) return;
        const v = part.value;
        if (part instanceof ChatResponseProgressPart) status = v;
        else if (part instanceof ChatResponseMarkdownPart) row.text += v.value;
        else if (part instanceof ChatResponseCommandButtonPart) add(v.title, () => api.commands.executeCommand(v.command, ...v.arguments ?? []));
        else if (part instanceof ChatResponseFileTreePart) {
          const tree = (items, indent = "") => items.map((i) => indent + i.name + "\n" + tree(i.children ?? [], indent + "  ")).join("");
          row.text += "\n" + tree(v);
        } else if (part instanceof ChatResponseAnchorPart || part instanceof ChatResponseReferencePart) {
          const uri = v.uri ?? v;
          add((part instanceof ChatResponseAnchorPart ? part.title : void 0) ?? uri.toString(), () => api.window.showTextDocument(uri, { selection: v.range }));
        }
        if (!(part instanceof ChatResponseProgressPart)) response.push(part);
        schedule();
      }
      const stream = {
        push,
        markdown: (v) => push(new ChatResponseMarkdownPart(v)),
        progress: (v) => push(new ChatResponseProgressPart(v)),
        anchor: (...a) => push(new ChatResponseAnchorPart(...a)),
        reference: (...a) => push(new ChatResponseReferencePart(...a)),
        button: (v) => push(new ChatResponseCommandButtonPart(v)),
        filetree: (...a) => push(new ChatResponseFileTreePart(...a))
      };
      try {
        const models = await cancellableModel(token, () => languageModels.selectChatModels());
        let model = models[0];
        if (models.length > 1) {
          const choice = await api.window.showQuickPick(models.map((m) => ({ label: m.name, description: m.vendor, model: m })), { placeHolder: "Choose a model" }, token);
          if (!choice) {
            status = "Cancelled";
            return;
          }
          model = choice.model;
        }
        checkModelToken(token);
        requireModelTrust();
        const request = { prompt, command, references: [], toolReferences: [], toolInvocationToken: {}, model };
        const result = await cancellableModel(token, () => entry.participant.requestHandler(request, { history: history.slice() }, stream, token)) ?? {};
        checkModelToken(token);
        history.push(
          Object.assign(new ChatRequestTurn(), { prompt, command, participant: id, references: [], toolReferences: [] }),
          Object.assign(new ChatResponseTurn(), { response, result, participant: id, command })
        );
        status = result.errorDetails?.message ?? "";
        const follow = entry.participant.followupProvider;
        if (follow) {
          const items = await cancellableModel(token, () => follow.provideFollowups(result, { history: history.slice() }, token));
          for (const item of items ?? []) if (!item.participant || item.participant === id) add(item.label ?? item.prompt, () => ask(item.prompt, item.command));
        }
      } catch (e) {
        status = token.isCancellationRequested ? "Cancelled" : String(e.message ?? e);
      } finally {
        source.dispose();
        active = void 0;
        render();
      }
    }
    panel.webview.onDidReceiveMessage((message) => commandLog.run(entry.owner, async () => {
      try {
        if (message?.stop) {
          active?.cancel();
          return;
        }
        requireModelTrust();
        if (message?.ready) render();
        else if (typeof message?.ask === "string") await ask(message.ask);
        else if (Number.isInteger(message?.action)) await actions[message.action]?.();
      } catch (e) {
        status = String(e.message ?? e);
        render();
      }
    }));
    panel.webview.html = chatHtml();
  });
}

// src/extension_accounts.mjs
var accountProviders = /* @__PURE__ */ new Map();
var accountChanges = new EventEmitter();
function secretStorage(extension) {
  const changed = new EventEmitter();
  const request = (action, key, value) => {
    if (typeof key !== "string" || action === "store" && typeof value !== "string")
      throw new TypeError("Expected a string key and value");
    return windowRequest({ kind: "secret", extension, action, key, value });
  };
  return {
    onDidChange: changed.event,
    async get(key) {
      return await request("get", key) ?? void 0;
    },
    async store(key, value) {
      await request("store", key, value);
      changed.fire({ key });
    },
    async delete(key) {
      if (await request("delete", key)) changed.fire({ key });
    }
  };
}
function extensionAuthentication(extension) {
  const ask = (...args) => commandLog.run(extension, () => api.window.showInformationMessage(...args));
  return {
    onDidChangeSessions: accountChanges.event,
    registerAuthenticationProvider(id, label, provider, _options = {}) {
      if (accountProviders.has(id)) throw new Error("Authentication provider already registered: " + id);
      const info = { id, label }, grants2 = /* @__PURE__ */ new Set();
      const entry = { info, provider, grants: grants2, owner: extension };
      const notify = () => {
        grants2.clear();
        accountChanges.fire({ provider: info });
      };
      const sub = provider.onDidChangeSessions(notify);
      const command = "dotdir.accounts." + id;
      const action = commandLog.run(
        extension,
        () => api.commands.registerCommand(command, async () => {
          const sessions = await provider.getSessions(void 0, {});
          const selected = await showQuickPick(
            sessions.map((s) => ({ label: s.account.label, description: s.scopes.join(", "), id: s.id })),
            { title: "Sign out of " + label }
          );
          if (!selected || accountProviders.get(id) !== entry) return;
          if (await ask("Sign out of " + label + " as " + selected.label + "?", "Sign Out", "Cancel") !== "Sign Out")
            return;
          await provider.removeSession(selected.id);
          grants2.clear();
        })
      );
      const status = commandLog.run(extension, () => createStatusBarItem(command, 2, 0));
      status.text = "$(account) " + label;
      status.tooltip = "Manage accounts";
      status.command = command;
      status.show();
      accountProviders.set(id, entry);
      notify();
      return new Disposable(() => {
        if (accountProviders.get(id) !== entry) return;
        accountProviders.delete(id);
        sub.dispose();
        action.dispose();
        status.dispose();
        notify();
      });
    },
    async getAccounts(id) {
      const entry = accountProviders.get(id);
      if (!entry) throw new Error("No authentication provider for " + id);
      const sessions = await entry.provider.getSessions(void 0, {});
      return [...new Map(sessions.map((s) => [s.account.id, s.account])).values()];
    },
    async getSession(id, scopes, options = {}) {
      const entry = accountProviders.get(id);
      if (!entry) {
        if (options.silent) return;
        throw new Error("No authentication provider for " + id);
      }
      const { provider, grants: grants2, info } = entry;
      const requested = [...new Set(scopes)].sort();
      const key = (s) => JSON.stringify([extension, s.account.id, s.id, requested, [...s.scopes].sort()]);
      const matches = (s) => (!options.account || options.account.id === s.account.id) && requested.every((scope) => s.scopes.includes(scope));
      const sessions = (await provider.getSessions(requested, { account: options.account })).filter(matches);
      if (!options.forceNewSession && !options.clearSessionPreference) {
        const allowed = sessions.find((s) => grants2.has(key(s)));
        if (allowed) return allowed;
      }
      if (options.silent) return;
      let session = options.forceNewSession ? void 0 : sessions[0];
      if (session && sessions.length > 1) {
        const choice = await showQuickPick(
          sessions.map((s) => ({ label: s.account.label, session: s })),
          { title: "Choose account for " + extension }
        );
        if (!choice) return;
        session = choice.session;
      }
      if (!session) {
        if (!options.createIfNone && !options.forceNewSession) return;
        if (await ask(
          extension + " requests sign-in with " + info.label + " (" + requested.join(", ") + ").",
          "Continue",
          "Cancel"
        ) !== "Continue")
          throw new Error("Sign-in cancelled");
        session = await provider.createSession(requested, { account: options.account });
        if (!matches(session)) throw new Error("The selected account or scopes do not match");
      }
      const grant = key(session);
      const decision = await ask(
        "Allow " + extension + " to use " + info.label + " (" + entry.owner + ") as " + session.account.label + "? Permissions: " + (session.scopes.join(", ") || "account access"),
        "Allow",
        "Cancel"
      );
      if (decision !== "Allow" || accountProviders.get(id) !== entry) {
        if (options.createIfNone || options.forceNewSession) throw new Error("Account access cancelled");
        return;
      }
      const current2 = (await provider.getSessions(requested, { account: session.account })).find(
        (s) => key(s) === grant
      );
      if (!current2 || accountProviders.get(id) !== entry)
        throw new Error("Account changed during authorization");
      grants2.add(grant);
      return current2;
    }
  };
}

// src/extension_tasks.mjs
import { basename as basename4, relative as relative3, sep as sep4 } from "node:path";
function customDefinition(task) {
  const folder = task.scope?.uri?.fsPath ?? api.workspace.workspaceFolders?.[0]?.uri.fsPath;
  const editor = api.window.activeTextEditor;
  const file2 = editor?.document.uri.fsPath;
  const paths = process.getBuiltinModule("node:path");
  const vars = {
    workspaceFolder: folder,
    workspaceFolderBasename: folder && basename4(folder),
    cwd: folder ?? process.cwd(),
    pathSeparator: sep4,
    "/": sep4,
    userHome: process.env.HOME ?? process.env.USERPROFILE,
    file: file2,
    fileBasename: file2 && basename4(file2),
    fileDirname: file2 && paths.dirname(file2),
    fileExtname: file2 && paths.extname(file2),
    fileBasenameNoExtension: file2 && basename4(file2, paths.extname(file2)),
    relativeFile: file2 && folder && relative3(folder, file2),
    lineNumber: editor?.selection && editor.selection.active.line + 1
  };
  function expand(value) {
    if (Array.isArray(value)) return value.map(expand);
    if (value && typeof value === "object") return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, expand(v)]));
    if (typeof value !== "string") return value;
    return value.replace(/\$\{([^}]+)\}/g, (literal, key) => {
      if (key === "selectedText") return editor?.document.getText(editor.selection) ?? literal;
      if (key.startsWith("env:")) return process.env[key.slice(4)] ?? "";
      if (key.startsWith("config:")) return api.workspace.getConfiguration(void 0, task.scope?.uri).get(key.slice(7)) ?? literal;
      if (key.startsWith("workspaceFolder:")) return api.workspace.workspaceFolders?.find((f) => f.name === key.slice(16))?.uri.fsPath ?? literal;
      if (key.startsWith("command:") || key.startsWith("input:")) throw Error("Interactive task variable unavailable: " + key);
      return Object.hasOwn(vars, key) ? vars[key] ?? literal : literal;
    });
  }
  return expand(task.definition);
}
var CustomExecution = class {
  constructor(callback) {
    this.callback = callback;
  }
};
var ProcessExecution = class {
  constructor(process2, args = [], options) {
    if (!Array.isArray(args)) {
      options = args;
      args = [];
    }
    this.process = process2;
    this.args = args;
    this.options = options;
  }
};
var ShellExecution = class {
  constructor(command, args, options) {
    if (Array.isArray(args)) {
      this.command = command;
      this.args = args;
      this.options = options;
    } else {
      this.commandLine = command;
      this.options = args;
    }
  }
};
var Task = class {
  constructor(definition, scope, name, source, execution2, problemMatchers = []) {
    if (typeof scope === "string") {
      problemMatchers = execution2 ?? [];
      execution2 = source;
      source = name;
      name = scope;
      scope = 2;
    }
    Object.assign(this, {
      definition,
      scope,
      name,
      source,
      execution: execution2,
      problemMatchers: Array.isArray(problemMatchers) ? problemMatchers : [problemMatchers],
      isBackground: false,
      presentationOptions: {},
      runOptions: {}
    });
  }
};
var TaskGroup = class _TaskGroup {
  constructor(id, label) {
    Object.assign(this, { id, label });
  }
  static Build = new _TaskGroup("build", "Build");
  static Test = new _TaskGroup("test", "Test");
  static Clean = new _TaskGroup("clean", "Clean");
  static Rebuild = new _TaskGroup("rebuild", "Rebuild");
};
var taskProviders = /* @__PURE__ */ new Map();
var runningTasks = /* @__PURE__ */ new Map();
var taskOwners = /* @__PURE__ */ new WeakMap();
var taskEvents = Object.fromEntries(
  ["StartTask", "EndTask", "StartTaskProcess", "EndTaskProcess"].map((k) => [k, new EventEmitter()])
);
function taskTrust() {
  if (!api.workspace.isTrusted) throw new Error("Tasks require a trusted workspace");
}
async function withTaskToken(fn) {
  const source = new CancellationTokenSource();
  try {
    return await fn(source.token);
  } finally {
    source.dispose();
  }
}
function taskOptions(task) {
  const e = task.execution, o = e?.options ?? {};
  let shellPath, shellArgs;
  if (e instanceof ProcessExecution) {
    shellPath = e.process;
    shellArgs = e.args;
  } else if (e instanceof ShellExecution) {
    const windows = process.platform === "win32";
    shellPath = o.executable ?? (windows ? "powershell.exe" : "/bin/sh");
    const powershell = /(^|[\\/])(pwsh|powershell)(\.exe)?$/i.test(shellPath);
    const quoted = (value) => {
      const s = typeof value === "string" ? value : value.value;
      return powershell ? "'" + s.replaceAll("'", "''") + "'" : "'" + s.replaceAll("'", "'\\''") + "'";
    };
    const line = e.commandLine ?? (powershell ? "& " : "") + [e.command, ...e.args].map(quoted).join(" ");
    shellArgs = [...o.shellArgs ?? (powershell ? ["-NoProfile", "-Command"] : ["-c"]), line];
  } else throw new Error("This task needs a process or shell execution");
  if (!shellPath || !shellArgs.every((a) => typeof a === "string")) throw new Error("Invalid task command");
  return { name: task.name, shellPath, shellArgs, cwd: o.cwd ?? task.scope?.uri, env: o.env };
}
var tasks = {
  ...Object.fromEntries(Object.entries(taskEvents).map(([k, v]) => ["onDid" + k, v.event])),
  get taskExecutions() {
    return [...runningTasks.values()];
  },
  registerTaskProvider(type, provider) {
    const entry = { type, provider };
    taskProviders.set(entry, provider);
    languageSession?.publishCommands();
    return new Disposable(() => {
      taskProviders.delete(entry);
      languageSession?.publishCommands();
    });
  },
  async fetchTasks(filter = {}) {
    taskTrust();
    const result = [];
    for (const [entry, provider] of taskProviders) {
      if (filter.type && filter.type !== entry.type) continue;
      const items = await withTaskToken((token) => provider.provideTasks(token));
      if (!taskProviders.has(entry)) continue;
      for (const task of items ?? []) {
        taskOwners.set(task, entry);
        result.push(task);
      }
    }
    return result;
  },
  async executeTask(task) {
    taskTrust();
    if (!task.execution) {
      const owner = taskOwners.get(task);
      for (const [entry, provider] of taskProviders) {
        if (entry.type !== task.definition.type || owner && owner !== entry || !provider.resolveTask)
          continue;
        const resolved = await withTaskToken((token) => provider.resolveTask(task, token));
        if (resolved?.execution && taskProviders.has(entry)) {
          task = resolved;
          break;
        }
      }
    }
    taskTrust();
    let options;
    if (task.execution instanceof CustomExecution) {
      const pty = await task.execution.callback(customDefinition(task));
      try {
        taskTrust();
        options = { name: task.name, pty, cwd: task.scope?.uri };
      } catch (error) {
        pty?.close();
        throw error;
      }
    } else options = taskOptions(task);
    let terminal;
    try {
      terminal = createTerminal(options);
    } catch (error) {
      if ("pty" in options) options.pty?.close();
      throw error;
    }
    const execution2 = {
      task,
      terminate() {
        if (runningTasks.has(terminal)) terminal.dispose();
      }
    };
    runningTasks.set(terminal, execution2);
    taskEvents.StartTask.fire({ execution: execution2 });
    if (task.presentationOptions?.reveal !== 3) terminal.show(true);
    return execution2;
  }
};
terminalOpened.event((terminal) => {
  const execution2 = runningTasks.get(terminal);
  if (execution2 && terminal.nativePid != null)
    taskEvents.StartTaskProcess.fire({ execution: execution2, processId: terminal.nativePid });
});
terminalClosed.event((terminal) => {
  const execution2 = runningTasks.get(terminal);
  if (!execution2) return;
  runningTasks.delete(terminal);
  if (terminal.nativePid != null)
    taskEvents.EndTaskProcess.fire({ execution: execution2, exitCode: terminal.exitStatus?.code });
  taskEvents.EndTask.fire({ execution: execution2 });
});
async function pickTask(type) {
  const items = await tasks.fetchTasks({ type });
  const choice = await showQuickPick(
    items.map((task) => ({ label: task.name, description: task.source, detail: task.detail, task })),
    { title: "Run Task" }
  );
  if (choice) await tasks.executeTask(choice.task);
}

// src/vscode_host.mjs
import { dirname as dirname2 } from "node:path";
import { mkdirSync as mkdirSync2 } from "node:fs";

// src/vscode_memento.ts
import { DatabaseSync } from "node:sqlite";
import { closeSync, mkdirSync, openSync } from "node:fs";
import { dirname } from "node:path";
function extensionMementos(path, extension, workspace) {
  let statements;
  function storage() {
    if (!statements) {
      mkdirSync(dirname(path), { recursive: true });
      closeSync(openSync(path, "a", 384));
      const db = new DatabaseSync(path);
      db.exec(`PRAGMA busy_timeout=5000;
        CREATE TABLE IF NOT EXISTS extension_state (
          extension TEXT NOT NULL, scope TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL,
          PRIMARY KEY(extension, scope, key)
        ) WITHOUT ROWID;`);
      statements = {
        get: db.prepare(
          "SELECT value FROM extension_state WHERE extension=? AND scope=? AND key=?"
        ),
        keys: db.prepare(
          "SELECT key FROM extension_state WHERE extension=? AND scope=? ORDER BY key"
        ),
        put: db.prepare(`INSERT INTO extension_state VALUES (?,?,?,?)
          ON CONFLICT(extension,scope,key) DO UPDATE SET value=excluded.value`),
        remove: db.prepare("DELETE FROM extension_state WHERE extension=? AND scope=? AND key=?")
      };
    }
    return statements;
  }
  function memento(resolveScope) {
    return {
      get(key, fallback) {
        const row = storage().get.get(extension, resolveScope(), key);
        return row ? JSON.parse(String(row.value)) : fallback;
      },
      keys: () => storage().keys.all(extension, resolveScope()).map((row) => String(row.key)),
      async update(key, value) {
        if (value === void 0) storage().remove.run(extension, resolveScope(), key);
        else storage().put.run(extension, resolveScope(), key, JSON.stringify(value));
      },
      setKeysForSync() {
      }
    };
  }
  return {
    globalState: memento(() => "global"),
    workspaceState: memento(() => "workspace:" + (workspace() ?? ""))
  };
}

// vscode-version.txt
var vscode_version_default = "1.149.0\n";

// src/vscode_host.mjs
import { format as formatLog } from "node:util";
import { createHash as createHash3 } from "node:crypto";
import { readFile as readFile2, stat as stat2, lstat as lstat2 } from "node:fs/promises";
import { realpathSync, statSync } from "node:fs";
import { createRequire, flushCompileCache, registerHooks, syncBuiltinESMExports } from "node:module";
import childProcess from "node:child_process";
import { basename as basename5, isAbsolute as isAbsolute3, posix as posix4, relative as relative4, resolve as resolve4, sep as sep5 } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath, pathToFileURL } from "node:url";
var protocol = process.stdout.write.bind(process.stdout);
var send = (message) => protocol(JSON.stringify(message) + "\n");
function errorDetails(error) {
  const message = String(error?.message ?? error);
  const stack = typeof error?.stack === "string" ? error.stack.split("\n").slice(1).join("\n").slice(0, 8192) : void 0;
  return { message, stack };
}
if (process.env.DOTDIR_VSCODE_LANGUAGE !== "1") {
  const stderr = process.stderr.write.bind(process.stderr);
  process.stderr.write = new Proxy(process.stderr.write, { apply(_target, _receiver, args) {
    const [chunk, encoding, callback] = args;
    const extension = commandLog.getStore();
    if (!extension) return stderr(chunk, encoding, callback);
    const buffer = typeof chunk === "string" ? Buffer.from(chunk, typeof encoding === "string" && Buffer.isEncoding(encoding) ? encoding : void 0) : Buffer.from(chunk);
    const written = send({ type: "log", extension, message: buffer.subarray(0, 8192).toString() });
    const done = typeof encoding === "function" ? encoding : callback;
    if (done) queueMicrotask(done);
    return written;
  } });
}
process.stdout.write = process.stderr.write.bind(process.stderr);
process.on("unhandledRejection", (reason) => console.error("Unhandled extension rejection:", reason));
function desktopCommandArguments(args) {
  const item = args[0];
  if (args.length !== 1 || typeof item?.$dotdirMenuUri !== "string") return args;
  const uri = Uri.parse(item.$dotdirMenuUri);
  return item.selection ? [uri, item.selection.map((value) => Uri.parse(value))] : [uri];
}
var Uri = class _Uri {
  constructor(url) {
    this.url = url;
  }
  static parse(value) {
    return new _Uri(new URL(value));
  }
  static file(path) {
    return new _Uri(pathToFileURL(path));
  }
  static from({ scheme, authority = "", path = "", query = "", fragment = "" }) {
    const host = authority || scheme === "file" ? "//" + authority : "";
    const encodedPath = path.split("/").map(encodeURIComponent).join("/");
    const search = query ? "?" + encodeURIComponent(query) : "";
    const hash = fragment ? "#" + encodeURIComponent(fragment) : "";
    return _Uri.parse(scheme + ":" + host + encodedPath + search + hash);
  }
  static joinPath(uri, ...parts) {
    return uri.with({ path: posix4.join(uri.path, ...parts) });
  }
  get fsPath() {
    return this.scheme === "file" ? fileURLToPath(this.url) : this.path;
  }
  get scheme() {
    return this.url.protocol.slice(0, -1);
  }
  get authority() {
    return this.url.host;
  }
  get path() {
    return decodeURIComponent(this.url.pathname);
  }
  get query() {
    return decodeURIComponent(this.url.search.slice(1));
  }
  get fragment() {
    return decodeURIComponent(this.url.hash.slice(1));
  }
  with(change) {
    const url = new URL(this.url);
    if (change.scheme !== void 0) url.protocol = change.scheme + ":";
    if (change.authority !== void 0) url.host = change.authority;
    if (change.path !== void 0) url.pathname = change.path.split("/").map(encodeURIComponent).join("/");
    if (change.query !== void 0) url.search = encodeURIComponent(change.query);
    if (change.fragment !== void 0) url.hash = encodeURIComponent(change.fragment);
    return new _Uri(url);
  }
  toString() {
    return this.url.href;
  }
  toJSON() {
    return { scheme: this.scheme, authority: this.authority, path: this.path, query: this.query, fragment: this.fragment };
  }
};
function localization() {
  return extensions.get(commandLog.getStore() ?? current?.extensionId)?.request.localization;
}
function translate(messageOrOptions, ...args) {
  const options = typeof messageOrOptions === "string" ? { message: messageOrOptions, args: typeof args[0] === "object" && args[0] !== null ? args[0] : args } : messageOrOptions;
  const { message, comment, args: values = {} } = options;
  const note = Array.isArray(comment) ? comment.join("") : comment;
  const key = note ? message + "/" + note : message;
  const messages = localization()?.bundle?.messages;
  const text = messages && Object.hasOwn(messages, key) ? messages[key] : message;
  return text.replace(/\{([^{}]+)\}/g, (placeholder, name) => Object.hasOwn(values, name) ? String(values[name]) : placeholder);
}
var messageContext = new AsyncLocalStorage3();
var messageReplies = /* @__PURE__ */ new Map();
var nextMessage = 0;
async function showMessage(severity, message, ...items) {
  let detail;
  if (items.length && typeof items[0] !== "string" && typeof items[0]?.title !== "string") {
    detail = items.shift()?.detail;
  }
  if (typeof message !== "string") throw new TypeError("Expected a notification message");
  const actions = items.map((item) => {
    const title = typeof item === "string" ? item : item?.title;
    if (typeof title !== "string") throw new TypeError("Expected a notification action title");
    return title;
  });
  const id = ++nextMessage;
  const request = {
    command: messageContext.getStore()?.command,
    activating: !!messageContext.getStore()?.activating && !languageSession?.activated,
    id,
    severity,
    message,
    detail: typeof detail === "string" ? detail : void 0,
    actions,
    extension: commandLog.getStore() ?? current?.extensionId ?? "VS Code extension"
  };
  try {
    const selected = await new Promise((resolve5) => {
      messageReplies.set(id, resolve5);
      if (languageSession) languageSession.send({ method: "dotdir/showMessage", params: request });
      else send({ type: "show_message", request });
    });
    return Number.isInteger(selected) ? items[selected] : void 0;
  } finally {
    messageReplies.delete(id);
  }
}
var progressLocations = Object.freeze({ SourceControl: 1, Window: 10, Notification: 15 });
var progressTasks = /* @__PURE__ */ new Map();
var nextProgress = 0;
function sendProgress(request) {
  if (languageSession) languageSession.send({ method: "dotdir/progress", params: request });
  else send({ type: "progress", request });
}
async function withProgress(options, task) {
  const id = ++nextProgress;
  const source = new CancellationTokenSource();
  const context = messageContext.getStore();
  const repository = options.location === progressLocations.SourceControl && repositoryProgress(commandLog.getStore(), id);
  const notification = options.location === progressLocations.Notification;
  progressTasks.set(id, AsyncLocalStorage3.bind(() => source.cancel()));
  let percent;
  let message = "";
  try {
    if (repository) repository(options.title || "Working\u2026");
    else sendProgress({
      kind: "begin",
      id,
      notification,
      cancellable: notification && options.cancellable === true,
      title: options.title || commandLog.getStore() || "Extension task",
      command: context?.command,
      activating: !!context?.activating && !languageSession?.activated
    });
    return await task({ report(step) {
      if (!progressTasks.has(id)) return;
      if (typeof step.message === "string") message = step.message;
      if (Number.isFinite(step.increment)) percent = Math.max(0, Math.min(100, (percent ?? 0) + step.increment));
      if (repository) repository([options.title, message, percent == null ? "" : percent + "%"].filter(Boolean).join(" \xB7 "));
      else sendProgress({ kind: "report", id, message, percent });
    } }, source.token);
  } finally {
    progressTasks.delete(id);
    source.dispose();
    if (repository) repository(void 0);
    else sendProgress({ kind: "end", id });
  }
}
var nextChannel = 0;
var logLevels = Object.freeze(enumValues(["Off", "Trace", "Debug", "Info", "Warning", "Error"]));
function createOutputChannel(name, options) {
  const owner = commandLog.getStore() ?? current?.extensionId ?? "Extension";
  const handle = ++nextChannel;
  let disposed = false;
  function emit(action, fields = {}) {
    if (!disposed) windowEvent({ kind: "output", handle, action, ...fields });
  }
  emit("create", { name, owner });
  function append(text) {
    if (disposed || !text) return;
    emit("append", { text });
    commandLog.run(owner, () => console.error("[" + name + "]", text.trimEnd()));
  }
  const channel = {
    name,
    append,
    appendLine: (value) => append(value + "\n"),
    clear: () => emit("replace", { text: "" }),
    replace: (text) => emit("replace", { text }),
    show(columnOrPreserveFocus, preserveFocus = false) {
      emit("show", { preserveFocus: typeof columnOrPreserveFocus === "boolean" ? columnOrPreserveFocus : preserveFocus });
    },
    hide: () => emit("hide"),
    dispose() {
      emit("dispose");
      disposed = true;
    }
  };
  if (options?.log) {
    Object.defineProperty(channel, "logLevel", { get: () => hostLevel });
    channel.onDidChangeLogLevel = logChanged.event;
    for (const [level, severity] of Object.entries({ trace: 1, debug: 2, info: 3, warn: 4, error: 5 })) {
      channel[level] = (...args) => {
        if (channel.logLevel !== logLevels.Off && severity >= channel.logLevel) channel.appendLine("[" + level + "] " + formatLog(...args));
      };
    }
  }
  return channel;
}
var TextDocument = class {
  constructor(snapshot) {
    this.encoding = snapshot.encoding ?? "utf8";
    this.fileName = snapshot.fileName;
    this.languageId = snapshot.languageId;
    this.uri = snapshot.uri ?? Uri.file(snapshot.fileName);
    this.isUntitled = false;
    this.isDirty = false;
    this.isClosed = false;
    this.update(snapshot.text, snapshot.version);
  }
  update(text, version) {
    this.version = version;
    this.text = text;
    this.eol = /\r?\n/.exec(this.text)?.[0] === "\r\n" ? 2 : 1;
    this.lines = this.text.split(/\r?\n/);
    this.offsets = [0];
    for (const newline of this.text.matchAll(/\n/g)) this.offsets.push(newline.index + 1);
  }
  async save() {
    return !!await managedSave(this.uri, false, this);
  }
  get lineCount() {
    return this.lines.length;
  }
  offsetAt(position) {
    if (position.line >= this.lineCount) return this.text.length;
    return this.offsets[position.line] + Math.min(position.character, this.lines[position.line].length);
  }
  positionAt(offset) {
    const bounded = Math.max(0, Math.min(offset, this.text.length));
    let low = 0, high = this.offsets.length;
    while (low + 1 < high) {
      const middle = low + high >>> 1;
      if (this.offsets[middle] <= bounded) low = middle;
      else high = middle;
    }
    return new Position(low, Math.min(bounded - this.offsets[low], this.lines[low].length));
  }
  getText(range) {
    return range ? this.text.slice(this.offsetAt(range.start), this.offsetAt(range.end)) : this.text;
  }
  getWordRangeAtPosition(position, pattern) {
    if (!pattern) {
      const sessions = languageSession ? [languageSession] : [...commandProviders.values()].map((p) => p.session);
      for (const session of sessions) for (const rule of session.editingRules)
        if (rule.language === this.languageId && rule.wordPattern) pattern = rule.wordPattern;
    }
    pattern ??= /[\p{L}\p{N}_]+/u;
    const matches = new RegExp(pattern.source, pattern.flags.replace(/[gy]/g, "") + "g");
    for (const match of this.lineAt(position).text.matchAll(matches)) {
      if (!match[0].length || match.index > position.character) continue;
      const end = match.index + match[0].length;
      if (end >= position.character) return new Range(position.line, match.index, position.line, end);
    }
  }
  lineAt(line) {
    const number = typeof line === "number" ? line : line.line;
    const text = this.lines[number];
    if (text === void 0) throw new RangeError("Invalid line number");
    return {
      lineNumber: number,
      text,
      range: new Range(number, 0, number, text.length),
      rangeIncludingLineBreak: number + 1 < this.lineCount ? new Range(number, 0, number + 1, 0) : new Range(number, 0, number, text.length),
      firstNonWhitespaceCharacterIndex: text.length - text.trimStart().length,
      isEmptyOrWhitespace: !text.trim()
    };
  }
};
var extensions = /* @__PURE__ */ new Map();
var registered = /* @__PURE__ */ new Map();
var contributed = /* @__PURE__ */ new Map();
var commandConfiguration = {};
var commandWorkspaceValues = {};
var commandFoldersChanged = new EventEmitter();
var commandConfigurationChanged = new EventEmitter();
var configurationReplies = /* @__PURE__ */ new Map();
var trustGranted = new EventEmitter();
var folderOverride;
var pendingFolders;
var grants = [];
function projectRoot() {
  return languageSession ? languageSession.folders[0]?.uri.fsPath : workspaceDirectory;
}
function visibleFolders() {
  if (folderOverride) return folderOverride;
  if (languageSession) return languageSession.folders;
  const folder = commandWorkspace();
  return folder ? [folder] : [];
}
function containsPath(root, path) {
  const rel = relative4(root, path);
  return rel !== ".." && !rel.startsWith(".." + sep5) && !isAbsolute3(rel);
}
function containingFolder(uri) {
  if (uri.scheme !== "file") return void 0;
  return visibleFolders().filter((f) => containsPath(f.uri.fsPath, uri.fsPath)).sort((a, b) => b.uri.fsPath.length - a.uri.fsPath.length)[0];
}
function fireFolderDiff(old, next) {
  const difference = (a, b) => a.filter(
    (f) => !b.some(
      (g) => g.uri.toString() === f.uri.toString() && g.name === f.name && g.index === f.index
    )
  );
  const added = difference(next, old), removed = difference(old, next);
  if (added.length || removed.length) commandFoldersChanged.fire({ added, removed });
}
function receiveFolders(event) {
  if (event.root !== projectRoot()) return;
  if (event.kind === "grantTrust") {
    const settings = languageSession?.request ?? commandConfiguration;
    if (!settings.isTrusted) {
      settings.isTrusted = true;
      trustGranted.fire(void 0);
    }
    return;
  }
  grants = event.grants;
  const old = visibleFolders();
  folderOverride = event.folders?.map(({ path, name }, index) => ({
    uri: Uri.file(path),
    name,
    index
  }));
  fireFolderDiff(old, visibleFolders());
}
function updateWorkspaceFolders(start, count, ...added) {
  const root = projectRoot(), old = visibleFolders();
  count ??= 0;
  if (!root || pendingFolders || !Number.isInteger(start) || !Number.isInteger(count) || start < 0 || count < 0 || start + count > old.length)
    return false;
  const next = old.slice();
  next.splice(start, count, ...added);
  const seen = /* @__PURE__ */ new Set(), folders = [];
  try {
    for (const f of next) {
      if (f.uri.scheme !== "file" || !isAbsolute3(f.uri.fsPath)) return false;
      const path = realpathSync(f.uri.fsPath), key = process.platform === "win32" ? path.toLowerCase() : path;
      if (seen.has(key) || !statSync(path).isDirectory()) return false;
      if (api.workspace.isTrusted && path !== root && !grants.some((g) => containsPath(g, path)))
        return false;
      seen.add(key);
      folders.push({ path, name: f.name || basename5(path) || path });
    }
  } catch {
    return false;
  }
  if (folders.length === old.length && folders.every((f, i) => f.path === old[i].uri.fsPath && f.name === old[i].name))
    return false;
  const token = pendingFolders = {};
  windowRequest({
    kind: "document",
    action: "folders",
    root,
    folders,
    previous: folderOverride?.map((f) => ({ path: f.uri.fsPath, name: f.name }))
  }).then(
    (event) => {
      if (token === pendingFolders) {
        pendingFolders = void 0;
        receiveFolders(event);
      }
    },
    (error) => {
      if (token === pendingFolders) pendingFolders = void 0;
      console.error(error);
    }
  );
  return true;
}
function setCommandWorkspace(directory, values) {
  const previous = commandWorkspaceValues;
  const oldFolders = visibleFolders();
  const changedRoot = workspaceDirectory !== directory;
  if (changedRoot) {
    folderOverride = void 0;
    pendingFolders = void 0;
    grants = [];
  }
  workspaceDirectory = directory;
  if (changedRoot) for (const provider of decorationProviders.values()) provider.register();
  publishCommandCatalog();
  commandWorkspaceValues = values;
  fireFolderDiff(oldFolders, visibleFolders());
  changedWorkspaceSettings(
    previous,
    values,
    commandConfigurationChanged,
    commandConfiguration.configuration,
    commandConfiguration.overrides,
    commandConfiguration.restrictedConfigurations
  );
}
async function updateCommandConfiguration(directory, key, value, target, language) {
  const { global, update } = configurationUpdate(key, value, target, language);
  if (!global && !directory) throw new Error("No local workspace folder");
  if (global && !commandConfiguration.isTrusted && commandConfiguration.restrictedConfigurations?.some((id2) => id2 === key || key.startsWith(id2 + ".") || id2.startsWith(key + "."))) {
    throw new Error("This setting requires a trusted workspace");
  }
  const id = ++nextEdit;
  const reply = new Promise((resolve5) => configurationReplies.set(id, resolve5));
  send({ type: global ? "update_user_configuration" : "update_configuration", id, directory, update });
  const result = await reply;
  if (result.error) throw new Error(result.error);
  if (!global && directory === workspaceDirectory) setCommandWorkspace(directory, result.values);
}
var registryChanged = new EventEmitter();
var registry;
var registryKey;
function matchingPackage(entry) {
  const local = extensions.get(entry.id);
  return local?.request.root === entry.extensionPath && local.metadata.packageJSON.version === entry.packageJSON.version ? local : void 0;
}
function extensionMetadata(id) {
  id = id.toLowerCase();
  if (!registry) return extensions.get(id)?.metadata ?? gitFallback(id);
  const entry = registry.get(id);
  return entry ? matchingPackage(entry)?.metadata ?? entry : gitFallback(id);
}
async function activateOptionalPackage(entry) {
  if (!entry.packageJSON.main) return;
  if (!languageSession) throw Error(entry.id + " is outside this extension host");
  const packages = await windowRequest({
    kind: "optionalPackage",
    extension: entry.id,
    node: process.versions.node
  });
  if (registry.get(entry.id) !== entry) throw Error(entry.id + " changed during activation");
  for (const pkg of packages) {
    const visible = registry.get(pkg.extension);
    if (!visible || visible.extensionPath !== pkg.root || visible.packageJSON.version !== pkg.localization.packageJson.version || extensions.has(pkg.extension) && !matchingPackage(visible))
      throw Error(pkg.extension + " changed during activation");
  }
  for (const pkg of packages) {
    if (extensions.has(pkg.extension)) continue;
    installPackages([pkg]);
    extensions.get(pkg.extension).optional = true;
    extensions.get(pkg.extension).context = languageSession.context({ ...languageSession.request, ...pkg });
  }
  publishCommandCatalog();
  return activatePackage(extensions.get(entry.id), extensions.get(commandLog.getStore()));
}
function updateRegistry({ entries, retiring }) {
  const key = JSON.stringify(entries);
  if (key === registryKey) return;
  const notify = registry !== void 0 || retiring;
  registryKey = key;
  registry = new Map(entries.map(({ id, root, packageJSON }) => {
    const entry = {
      id,
      packageJSON,
      extensionPath: root,
      extensionUri: Uri.file(root),
      extensionKind: 2,
      get isActive() {
        return registry.get(id) === entry && !!matchingPackage(entry)?.active;
      },
      get exports() {
        return this.isActive ? matchingPackage(entry).exports : void 0;
      },
      activate: () => activateOptionalPackage(entry)
    };
    return [id, entry];
  }));
  if (notify) registryChanged.fire(void 0);
  if ([...extensions.values()].some((r) => r.metadata.packageJSON.contributes?.terminal?.profiles)) publishTerminalProviders();
}
function installPackages(packages) {
  for (const request of packages) {
    const id = request.extension;
    const manifest = request.localization.packageJson;
    const record = { request, active: false, waiting: /* @__PURE__ */ new Set() };
    record.metadata = {
      id,
      packageJSON: manifest,
      extensionPath: request.root,
      extensionUri: Uri.file(request.root),
      extensionKind: 2,
      get isActive() {
        return record.active;
      },
      get exports() {
        return record.exports;
      },
      activate: () => activatePackage(record, extensions.get(commandLog.getStore()))
    };
    extensions.set(id, record);
    record.apiUrl = pathToFileURL(resolve4(request.root, ".dotdir-vscode-api.cjs")).href;
    record.rootUrl = pathToFileURL(request.root + sep5).href;
    const scoped = (callback) => (...args) => commandLog.run(id, () => callback(...args));
    const language = request.localization;
    apiModules.set(record.apiUrl, {
      ...api,
      chat: { createChatParticipant: scoped(createParticipant) },
      lm: Object.assign(Object.create(languageModels), { registerLanguageModelChatProvider: scoped(registerModel), registerTool: scoped(registerTool), registerMcpServerDefinitionProvider: scoped(registerDefinitions) }),
      authentication: extensionAuthentication(id),
      scm: Object.create(scm, { createSourceControl: { value: scoped(createSourceControl) } }),
      window: Object.assign(Object.defineProperties({}, Object.getOwnPropertyDescriptors(api.window)), {
        registerFileDecorationProvider: scoped(registerFileDecorationProvider),
        registerCustomEditorProvider: scoped(registerCustomEditorProvider),
        createWebviewPanel: scoped(createWebviewPanel),
        registerWebviewViewProvider: scoped(registerWebviewViewProvider),
        createOutputChannel: scoped(createOutputChannel),
        createStatusBarItem: scoped(createStatusBarItem),
        setStatusBarMessage: scoped(setStatusBarMessage),
        withProgress: scoped(api.window.withProgress),
        showInformationMessage: scoped(api.window.showInformationMessage),
        showWarningMessage: scoped(api.window.showWarningMessage),
        showErrorMessage: scoped(api.window.showErrorMessage)
      }),
      languages: Object.assign(Object.create(api.languages), { createLanguageStatusItem: scoped(createLanguageStatusItem) }),
      commands: {
        ...api.commands,
        registerCommand: scoped(api.commands.registerCommand),
        registerTextEditorCommand: scoped(api.commands.registerTextEditorCommand),
        executeCommand: scoped(api.commands.executeCommand)
      },
      l10n: {
        t: scoped(translate),
        get bundle() {
          return language?.bundle?.messages;
        },
        get uri() {
          return language?.bundle?.path && Uri.file(language.bundle.path);
        }
      }
    });
    for (const command of manifest.contributes?.commands ?? []) {
      if (!contributed.has(command.command)) contributed.set(command.command, record);
    }
    for (const event of manifest.activationEvents ?? []) {
      if (event.startsWith("onCommand:") && !contributed.has(event.slice(10))) {
        contributed.set(event.slice(10), record);
      }
    }
  }
}
function waitsFor(record, target, visited = /* @__PURE__ */ new Set()) {
  if (record === target) return true;
  if (visited.has(record)) return false;
  visited.add(record);
  return [...record.waiting].some((next) => waitsFor(next, target, visited));
}
function registerOwnedProvider(registry2, key, provider, label) {
  if (registry2.has(key)) throw Error(label + " already registered for " + key);
  const entry = { owner: commandLog.getStore(), provider };
  registry2.set(key, entry);
  return new Disposable(() => {
    if (registry2.get(key) === entry) registry2.delete(key);
  });
}
async function activatePackage(record, caller) {
  if (record.active) return record.exports;
  if (caller?.activating && waitsFor(record, caller)) {
    throw new Error("Circular extension activation: " + caller.metadata.id + " \u2192 " + record.metadata.id);
  }
  if (caller?.activating) caller.waiting.add(record);
  try {
    record.activating ??= Promise.resolve().then(() => commandLog.run(record.metadata.id, async () => {
      if (currentThemeName === void 0) await Promise.race([initialWindow, new Promise((resolve5) => setTimeout(resolve5, 500))]);
      for (const id of record.metadata.packageJSON.extensionDependencies ?? []) {
        const dependency = extensions.get(id.toLowerCase());
        const fallback = !dependency && gitFallback(id.toLowerCase());
        if (fallback) {
          await fallback.activate();
          continue;
        }
        if (!dependency) throw new Error(record.metadata.id + " requires an enabled extension in this host: " + id);
        await activatePackage(dependency, record);
      }
      try {
        const loaded = await loadExtension(record);
        record.exports = loaded.exports;
        record.deactivate = loaded.deactivate;
        record.active = true;
      } catch (error) {
        for (const [id, entry] of registered) if (entry.owner === record) registered.delete(id);
        for (const provider of decorationProviders.values()) if (provider.owner === record.metadata.id) provider.registration.dispose();
        dropCommandFiles(record.metadata.id);
        for (const entry of commandProviders.values()) if (entry.owner === record.metadata.id) entry.dispose();
        for (const registry2 of [commandContentProviders, webviewSerializers, uriHandlers]) {
          for (const [key, entry] of registry2) if (entry.owner === record.metadata.id) registry2.delete(key);
        }
        publishCommandCatalog();
        throw error;
      }
      return record.exports;
    })).finally(() => {
      record.activating = void 0;
    });
    return await record.activating;
  } finally {
    caller?.waiting.delete(record);
  }
}
var workspaceDirectory;
function commandWorkspace() {
  const path = workspaceDirectory;
  return path ? { uri: Uri.file(path), name: basename5(path) || path, index: 0 } : void 0;
}
var current;
var nextEdit = 0;
function editorState(snapshot) {
  return {
    document: new TextDocument(snapshot),
    selection: new Selection(
      new Position(snapshot.anchor.line, snapshot.anchor.character),
      new Position(snapshot.active.line, snapshot.active.character)
    )
  };
}
var TextEdit = class _TextEdit {
  constructor(range, newText) {
    Object.assign(this, { range, newText });
  }
  static replace(range, text) {
    return new _TextEdit(range, text);
  }
  static insert(position, text) {
    return _TextEdit.replace(new Range(position, position), text);
  }
  static delete(range) {
    return _TextEdit.replace(range, "");
  }
};
var willSave = new EventEmitter();
var saveListenerFailures = /* @__PURE__ */ new WeakMap();
function onWillSave(listener, receiver, subscriptions) {
  const publish = () => {
    if (languageSession) languageSession.publishEditorProviders();
    else send({ type: "save_listeners", active: willSave.listeners.size > 0 });
  };
  const entry = willSave.event(listener, receiver);
  publish();
  const disposable = new Disposable(() => {
    entry.dispose();
    publish();
  });
  subscriptions?.push(disposable);
  return disposable;
}
async function collectSaveEdits(source) {
  if (!source || !willSave.listeners.size) return [];
  let document = source;
  const batches = [];
  const deadline = performance.now() + 1500;
  for (const listener of Array.from(willSave.listeners)) {
    if ((saveListenerFailures.get(listener) ?? 0) >= 3 || !willSave.listeners.has(listener)) continue;
    const remaining = deadline - performance.now();
    if (remaining <= 0) break;
    let accepting = true;
    const pending = [];
    let timer;
    try {
      const version = document.version;
      try {
        const returned = listener({ document, reason: api.TextDocumentSaveReason.Manual, waitUntil(value) {
          if (!accepting) throw new Error("waitUntil must be called during onWillSaveTextDocument dispatch");
          const promise = Promise.resolve(value);
          promise.catch(() => {
          });
          pending.push(promise);
        } });
        Promise.resolve(returned).catch((error) => console.error(error));
      } finally {
        accepting = false;
      }
      const results = await Promise.race([
        Promise.all(pending),
        new Promise((_, reject) => {
          timer = setTimeout(() => reject(new Error("Save listener timed out")), remaining);
        })
      ]);
      if (document.version !== version) return [];
      const edits = results.filter(Array.isArray).flat();
      if (!edits.length) continue;
      const offset = (position) => {
        if (!Number.isInteger(position?.line) || !Number.isInteger(position.character) || position.line < 0 || position.line >= document.lineCount || position.character < 0 || position.character > document.lines[position.line].length)
          throw new Error("Invalid save edit position");
        return document.offsetAt(position);
      };
      const sorted = edits.map(({ range, newText }) => ({
        start: offset(range.start),
        end: offset(range.end),
        newText,
        range
      })).sort((a, b) => a.start - b.start || a.end - b.end);
      let end = 0;
      const pieces = [];
      for (const edit of sorted) {
        if (typeof edit.newText !== "string" || edit.start < end || edit.end < edit.start)
          throw new Error("Invalid or overlapping save edits");
        pieces.push(document.text.slice(end, edit.start), edit.newText);
        end = edit.end;
      }
      pieces.push(document.text.slice(end));
      batches.push(sorted.map(({ range, newText }) => ({ range, newText })));
      document = new TextDocument({ ...document, text: pieces.join(""), version: version + 1 });
      document.isDirty = true;
    } catch (error) {
      saveListenerFailures.set(listener, (saveListenerFailures.get(listener) ?? 0) + 1);
      console.error("onWillSaveTextDocument:", error);
    } finally {
      clearTimeout(timer);
    }
  }
  return batches;
}
var WorkspaceEdit = class {
  documents = /* @__PURE__ */ new Map();
  operations = [];
  get size() {
    return this.documents.size;
  }
  has(uri) {
    return this.documents.has(uri.toString());
  }
  get(uri) {
    return (this.documents.get(uri.toString())?.[1] ?? []).map((entry) => Array.isArray(entry) ? entry[0] : entry);
  }
  set(uri, edits) {
    const key = uri.toString();
    if (edits == null) {
      this.documents.delete(key);
      for (const operation of this.operations) operation.text?.delete(key);
    } else if (edits.length) {
      if (!this.has(uri)) this.documents.set(key, [uri, []]);
      let group = this.operations.at(-1)?.text;
      if (!group) this.operations.push({ text: group = /* @__PURE__ */ new Map() });
      if (!group.has(key)) group.set(key, [uri, []]);
      for (const entry of edits) if (entry) {
        this.documents.get(key)[1].push(entry);
        group.get(key)[1].push(entry);
      }
    }
  }
  entries() {
    return [...this.documents.values()].map(([uri]) => [uri, this.get(uri)]);
  }
  replace(uri, range, text, metadata) {
    const edit = TextEdit.replace(range, text);
    this.set(uri, [metadata ? [edit, metadata] : edit]);
  }
  insert(uri, position, text, metadata) {
    this.replace(uri, new Range(position, position), text, metadata);
  }
  delete(uri, range, metadata) {
    this.replace(uri, range, "", metadata);
  }
  createFile(uri, options, metadata) {
    this.operations.push({ kind: "create", uri, options, metadata });
  }
  renameFile(uri, newUri, options, metadata) {
    this.operations.push({ kind: "rename", uri, newUri, options, metadata });
  }
  deleteFile(uri, options, metadata) {
    this.operations.push({ kind: "delete", uri, options, metadata });
  }
};
function workspaceBaseline(documents) {
  return {
    started: Date.now(),
    versions: new Map([...documents].map(([uri, doc]) => [uri, doc.version]))
  };
}
async function applyBackgroundText(edit, baseline) {
  if (!edit.operations?.every((op) => op.text)) return false;
  const documents = knownTextDocuments(languageSession?.documents.values() ?? []);
  const docs = new Map(documents.map((d) => [d.uri.toString(), d]));
  const files = await workspaceFiles(edit, docs, baseline ?? workspaceBaseline(docs));
  return !files.length || windowRequest({ kind: "document", action: "workspaceText", files });
}
async function workspaceFiles(edit, documents, baseline) {
  const files = [];
  const history = [];
  function projected(key) {
    for (let i = history.length - 1; i >= 0; i--) {
      const step = history[i];
      if (step.newUri && (key === step.newUri || key.startsWith(step.newUri + "/"))) {
        key = step.uri + key.slice(step.newUri.length);
      } else if (key === step.uri || key.startsWith(step.uri + "/")) {
        return key === step.uri && step.bytes !== void 0 ? { bytes: step.bytes } : void 0;
      }
    }
    return { uri: Uri.parse(key) };
  }
  async function exists(key) {
    const file2 = projected(key);
    if (!file2?.uri) return !!file2;
    try {
      await lstat2(file2.uri.fsPath);
      return true;
    } catch (error) {
      if (error.code === "ENOENT") return false;
      throw error;
    }
  }
  for (const op of edit.operations) {
    if (!op.text) {
      if (op.metadata?.needsConfirmation) throw new Error("This file operation requires confirmation");
      if (op.uri.scheme !== "file" || op.newUri && op.newUri.scheme !== "file") throw new Error("File operations require local files");
      const { contents, ...options } = op.options ?? {};
      const bytes = contents?.data instanceof Function ? await contents.data() : contents;
      files.push({
        kind: op.kind,
        uri: op.uri.toString(),
        newUri: op.newUri?.toString(),
        options,
        contents: bytes && Buffer.from(bytes).toString("base64")
      });
      const uri = op.uri.toString(), newUri = op.newUri?.toString();
      if (options.ignoreIfExists && !options.overwrite && await exists(newUri ?? uri)) continue;
      if (newUri !== uri) history.push({ uri, newUri, bytes: op.kind === "create" ? Buffer.from(bytes ?? []) : void 0 });
      continue;
    }
    for (const [uri, entries] of op.text.values()) {
      if (uri.scheme !== "file") throw new Error("Workspace edits require local files");
      const key = uri.toString();
      const edits = entries.map((entry) => {
        const [item, metadata] = Array.isArray(entry) ? entry : [entry];
        if (metadata?.needsConfirmation || !item?.range || typeof item.newText !== "string" && typeof item.snippet?.value !== "string") {
          throw new Error("Unsupported workspace edit in " + uri.fsPath);
        }
        return { range: item.range, newText: item.newText, snippet: item.snippet?.value };
      });
      if (!edits.length) continue;
      const file2 = projected(key);
      if (!file2) throw new Error("Workspace edit target no longer exists: " + key);
      const original = file2.uri?.toString();
      const open = documents.get(original);
      if (open?.version !== baseline.versions.get(original)) throw new Error("Document changed: " + original);
      const source = file2.bytes ?? open?.getText() ?? await readFile2(file2.uri.fsPath);
      if (file2.uri && !open) {
        const info = await stat2(file2.uri.fsPath);
        if (Math.max(info.mtimeMs, info.ctimeMs) > baseline.started) throw new Error("File changed: " + file2.uri.fsPath);
      }
      if (edits.some((e) => e.snippet !== void 0)) {
        const doc = new TextDocument({ uri, text: source.toString(), version: 1 });
        for (const [i, e] of edits.entries()) if (e.snippet !== void 0) {
          e.newText = await windowRequest({ kind: "document", action: "expandSnippet", source: e.snippet, vars: snippetVariables(doc, e.range, i) });
          delete e.snippet;
        }
      }
      files.push({ uri: key, digest: [...createHash3("sha256").update(source).digest()], edits });
      if (edit.operations.length > 1) {
        const doc = new TextDocument({ uri, text: source.toString(), version: 1 });
        let result = doc.text;
        const offsets = edits.map((e) => ({ start: doc.offsetAt(e.range.start), end: doc.offsetAt(e.range.end), text: e.newText }));
        for (const e of offsets.sort((a, b) => a.start - b.start || a.end - b.end).reverse())
          result = result.slice(0, e.start) + e.text + result.slice(e.end);
        history.push({ uri: key, bytes: Buffer.from(result) });
      }
    }
  }
  return files;
}
function collectEditorEdits(document, callback) {
  const edits = [];
  const add = (range, text) => {
    if (typeof text !== "string") throw new TypeError("Expected replacement text");
    const eol = document.eol === 2 ? "\r\n" : "\n";
    edits.push({ start: range.start, end: range.end, text: text.replace(/\r?\n/g, eol) });
  };
  callback({
    replace(range, text) {
      add(range instanceof Position ? new Range(range, range) : range, text);
    },
    insert(position, text) {
      add(new Range(position, position), text);
    },
    delete(range) {
      add(range, "");
    }
  });
  return edits;
}
function textEditor(job, snapshot) {
  return {
    ...editorState(snapshot),
    setDecorations,
    insertSnippet,
    revealRange,
    get options() {
      return editorOptions(this);
    },
    set options(values) {
      setEditorOptions(this, values);
    },
    get selections() {
      return [this.selection];
    },
    async edit(callback) {
      if (current !== job) return false;
      const edits = collectEditorEdits(this.document, callback);
      if (!edits.length) return true;
      const serial = ++nextEdit;
      const ack = new Promise((done) => job.edits.set(serial, done));
      const applied = ack.then((updated) => {
        if (!updated) return false;
        Object.assign(this, editorState(updated));
        return true;
      });
      job.transactions.push(applied);
      send({ type: "edit", id: job.id, serial, version: this.document.version, edits });
      return applied;
    }
  };
}
var unsupportedRegistration = () => new Disposable(() => {
});
var uriHandlers = /* @__PURE__ */ new Map();
async function deliverCallback(extension, raw, cold = false) {
  try {
    const uri = Uri.parse(raw);
    if (uri.scheme !== "dotdir" || uri.authority.toLowerCase() !== extension) return false;
    if (cold && !uriHandlers.has(extension)) {
      const record = extensions.get(extension);
      if (!record) return false;
      await activatePackage(record);
    }
    const entry = uriHandlers.get(extension);
    if (!entry) return false;
    await commandLog.run(entry.owner, () => entry.provider.handleUri(uri));
    return true;
  } catch {
    console.warn("Extension URI delivery failed");
    return false;
  }
}
async function commandHoverResults(uri, position) {
  const document = await managedOpenTextDocument(uri);
  const source = new CancellationTokenSource();
  try {
    const results = [];
    for (const { kind, selector, provider, owner } of commandProviders.values()) {
      if (kind !== "Hover") continue;
      if (!documentScore(selector, document)) continue;
      const hover = await commandLog.run(owner, () => provider.provideHover(document, position, source.token));
      if (hover) results.push(hover);
    }
    return results;
  } finally {
    source.dispose();
  }
}
var EditSessionIdentityMatch = Object.freeze({
  None: 0,
  Partial: 50,
  Complete: 100,
  0: "None",
  50: "Partial",
  100: "Complete"
});
var identityProviders = /* @__PURE__ */ new Map();
var identityListeners = /* @__PURE__ */ new Set();
function registerIdentity(scheme, provider) {
  const key = scheme.toLowerCase();
  if (identityProviders.has(key)) throw new Error("Identity provider already registered for " + key);
  const registration = { provider };
  identityProviders.set(key, registration);
  return new Disposable(() => {
    if (identityProviders.get(key) === registration) identityProviders.delete(key);
  });
}
function beforeIdentity(listener, receiver, subscriptions) {
  const invoke = (event) => listener.call(receiver, event);
  identityListeners.add(invoke);
  const disposable = new Disposable(() => identityListeners.delete(invoke));
  subscriptions?.push(disposable);
  return disposable;
}
async function requestIdentity(resource, previous, token = new CancellationTokenSource().token) {
  const folder = resource ? api.workspace.getWorkspaceFolder(resource.uri ?? resource) : api.workspace.workspaceFolders?.[0];
  if (!folder) return;
  const key = folder.uri.scheme.toLowerCase();
  const registration = identityProviders.get(key);
  if (!registration) return;
  const current2 = () => {
    if (token.isCancellationRequested || identityProviders.get(key) !== registration)
      throw new api.CancellationError();
  };
  current2();
  let subscription;
  const cancelled = new Promise((_, reject) => {
    subscription = token.onCancellationRequested(() => reject(new api.CancellationError()));
  });
  const run2 = async () => {
    for (const listener of Array.from(identityListeners)) {
      current2();
      const pending = [];
      let open = true;
      try {
        listener({ workspaceFolder: folder, token, waitUntil(value) {
          if (!open) throw new Error("Call waitUntil during event delivery");
          pending.push(Promise.resolve(value));
        } });
      } finally {
        open = false;
        await Promise.all(pending);
      }
    }
    current2();
    const provider = registration.provider;
    const identity2 = await provider.provideEditSessionIdentity(folder, token);
    current2();
    if (identity2 == null || previous === void 0) return identity2 ?? void 0;
    if (previous === identity2) return EditSessionIdentityMatch.Complete;
    const match = await provider.provideEditSessionIdentityMatch(previous, identity2, token);
    current2();
    return match ?? EditSessionIdentityMatch.None;
  };
  try {
    return await Promise.race([cancelled, run2()]);
  } finally {
    subscription.dispose();
  }
}
var inactiveEvent = () => new Disposable(() => {
});
var identity = JSON.parse(process.env.DOTDIR_HOST_IDENTITY || "{}");
delete process.env.DOTDIR_HOST_IDENTITY;
var shellChanged = new EventEmitter();
var logChanged = new EventEmitter();
var defaultShell = process.env.SHELL ?? (process.platform === "win32" ? "powershell.exe" : "/bin/sh");
var hostShell = defaultShell;
var hostLevel = logLevels.Info;
function updateEnvironment(values = {}) {
  const shell = values["dotdir.shell"] || defaultShell;
  const level = ["off", "trace", "debug", "info", "warning", "error"].indexOf(values["dotdir.extensionLogLevel"]);
  const next = level < 0 ? logLevels.Info : level;
  const shellDiff = shell !== hostShell, levelDiff = next !== hostLevel;
  hostShell = shell;
  hostLevel = next;
  if (shellDiff) shellChanged.fire(void 0);
  if (levelDiff) logChanged.fire(next);
}
var marketplaceCommands = /* @__PURE__ */ new Map([
  ["workbench.extensions.installExtension", "install"],
  ["workbench.extensions.search", "search"],
  ["extension.open", "open"]
]);
var {
  webviewPanels,
  webviewSerializers,
  restorePanel,
  createWebviewPanel,
  registerWebviewPanelSerializer,
  registerWebviewViewProvider
} = createWebviewService({
  childProcess,
  createInterface,
  EventEmitter,
  commandLog,
  extensions,
  ownerId: () => commandLog.getStore() ?? current?.extensionId,
  getApi: () => api,
  Uri,
  windowEvent: (event) => windowEvent(event),
  Disposable,
  CancellationTokenSource,
  registerOwnedProvider,
  quickIcon
});
var api = {
  ConfigurationTarget: { Global: 1, Workspace: 2, WorkspaceFolder: 3 },
  // Extensions subscribe during activation even when no debugger is available.
  debug: {
    breakpoints: Object.freeze([]),
    registerDebugConfigurationProvider: unsupportedRegistration,
    registerDebugAdapterDescriptorFactory: unsupportedRegistration,
    registerDebugAdapterTrackerFactory: unsupportedRegistration,
    onDidChangeActiveDebugSession: inactiveEvent,
    onDidChangeBreakpoints: inactiveEvent,
    onDidReceiveDebugSessionCustomEvent: inactiveEvent,
    onDidStartDebugSession: inactiveEvent,
    onDidTerminateDebugSession: inactiveEvent,
    startDebugging: async () => false
  },
  lm: languageModels,
  version: vscode_version_default.trim(),
  DecorationRangeBehavior: enumValues(["OpenOpen", "ClosedClosed", "OpenClosed", "ClosedOpen"]),
  CancellationError: class CancellationError extends Error {
    constructor() {
      super("Canceled");
      this.name = "Canceled";
    }
  },
  comments: { createCommentController },
  CommentMode: enumValues(["Editing", "Preview"]),
  CommentThreadCollapsibleState: enumValues(["Collapsed", "Expanded"]),
  CommentThreadState: enumValues(["Unresolved", "Resolved"]),
  OverviewRulerLane: { Left: 1, Center: 2, Right: 4, Full: 7 },
  TimelineItem,
  TimelineTriggerKind,
  tasks,
  Task,
  CustomExecution,
  ProcessExecution,
  ShellExecution,
  TaskGroup,
  TaskScope: { Global: 1, Workspace: 2 },
  TaskRevealKind: { Always: 1, Silent: 2, Never: 3 },
  TaskPanelKind: { Shared: 1, Dedicated: 2, New: 3 },
  ShellQuoting: { Escape: 1, Strong: 2, Weak: 3 },
  ...transferTypes,
  TextEditorChangeKind: { Addition: 1, Deletion: 2, Modification: 3 },
  DocumentLink: class {
    constructor(range, target) {
      Object.assign(this, { range, target });
    }
  },
  LinkedEditingRanges: class LinkedEditingRanges {
    constructor(ranges, wordPattern) {
      Object.assign(this, { ranges, wordPattern });
    }
  },
  DocumentHighlightKind: enumValues(["Text", "Read", "Write"]),
  DocumentHighlight: class {
    constructor(range, kind = 0) {
      Object.assign(this, { range, kind });
    }
  },
  FoldingRangeKind: enumValues(["Comment", "Imports", "Region"], 1),
  FoldingRange: class {
    constructor(start, end, kind) {
      Object.assign(this, { start, end, kind });
    }
  },
  SelectionRange: class {
    constructor(range, parent) {
      Object.assign(this, { range, parent });
    }
  },
  SemanticTokensLegend,
  SemanticTokens,
  SemanticTokensBuilder,
  CallHierarchyItem: class extends HierarchyItem {
  },
  CallHierarchyIncomingCall: class {
    constructor(from, fromRanges) {
      Object.assign(this, { from, fromRanges });
    }
  },
  CallHierarchyOutgoingCall: class {
    constructor(to, fromRanges) {
      Object.assign(this, { to, fromRanges });
    }
  },
  TypeHierarchyItem: class extends HierarchyItem {
  },
  ...runtimeEnums,
  ...providerTypes,
  TabInputText,
  TabInputTextDiff,
  TabInputCustom,
  TabInputNotebook,
  TabInputWebview,
  TextEditorSelectionChangeKind: { Keyboard: 1, Mouse: 2, Command: 3 },
  StatusBarAlignment: { Left: 1, Right: 2 },
  LanguageStatusSeverity: { Information: 0, Warning: 1, Error: 2 },
  languages: {
    getLanguages,
    setTextDocumentLanguage,
    setLanguageConfiguration: commandProvider("Configuration"),
    match: documentScore,
    ...transferLanguages,
    registerCodeActionsProvider: commandProvider("CodeActions"),
    registerCodeLensProvider: commandProvider("CodeLens"),
    registerDocumentLinkProvider: commandProvider("DocumentLink"),
    registerCompletionItemProvider: commandProvider("CompletionItem"),
    registerWorkspaceSymbolProvider: (provider) => commandProvider("WorkspaceSymbol")("*", provider),
    registerDocumentFormattingEditProvider: commandProvider("DocumentFormattingEdit"),
    registerDocumentRangeFormattingEditProvider: commandProvider("DocumentRangeFormattingEdit"),
    registerOnTypeFormattingEditProvider: commandProvider("OnTypeFormattingEdit"),
    registerDocumentSemanticTokensProvider: commandProvider("DocumentSemanticTokens"),
    registerDocumentRangeSemanticTokensProvider: commandProvider("DocumentRangeSemanticTokens"),
    registerDocumentHighlightProvider: commandProvider("DocumentHighlight"),
    registerColorProvider: commandProvider("Color"),
    registerFoldingRangeProvider: commandProvider("FoldingRange"),
    registerInlayHintsProvider: commandProvider("InlayHints"),
    registerInlineCompletionItemProvider: commandProvider("InlineCompletionItem"),
    registerSelectionRangeProvider: commandProvider("SelectionRange"),
    registerLinkedEditingRangeProvider: commandProvider("LinkedEditingRange"),
    registerDefinitionProvider: commandProvider("Definition"),
    registerDeclarationProvider: commandProvider("Declaration"),
    registerImplementationProvider: commandProvider("Implementation"),
    registerTypeDefinitionProvider: commandProvider("TypeDefinition"),
    registerReferenceProvider: commandProvider("Reference"),
    registerRenameProvider: commandProvider("Rename"),
    registerDocumentSymbolProvider: commandProvider("DocumentSymbol"),
    registerSignatureHelpProvider: commandProvider("SignatureHelp"),
    registerCallHierarchyProvider: commandProvider("CallHierarchy"),
    registerTypeHierarchyProvider: commandProvider("TypeHierarchy"),
    registerHoverProvider: commandProvider("Hover"),
    createLanguageStatusItem,
    createDiagnosticCollection,
    getDiagnostics,
    onDidChangeDiagnostics: diagnosticChanges.event
  },
  LogLevel: logLevels,
  ProgressLocation: progressLocations,
  TreeItem,
  TreeItemCollapsibleState: { None: 0, Collapsed: 1, Expanded: 2 },
  TreeItemCheckboxState: { Unchecked: 0, Checked: 1 },
  EditSessionIdentityMatch,
  ColorThemeKind,
  FileDecoration,
  ThemeIcon,
  ThemeColor: class ThemeColor {
    constructor(id) {
      this.id = id;
    }
  },
  CancellationTokenSource,
  QuickInputButtons: { Back: backButton },
  InputBoxValidationSeverity: { Info: 1, Warning: 2, Error: 3 },
  QuickInputButtonLocation: { Title: 1, Inline: 2, Input: 3 },
  QuickPickItemKind: { Separator: -1, Default: 0 },
  Uri,
  RelativePattern,
  Disposable,
  EventEmitter,
  FileSystemError,
  FileType: fileTypes,
  FileChangeType: { Changed: 1, Created: 2, Deleted: 3 },
  FilePermission: { Readonly: 1 },
  TextDocumentSaveReason: { Manual: 1, AfterDelay: 2, FocusOut: 3 },
  ExtensionKind: { UI: 1, Workspace: 2 },
  extensions: {
    get all() {
      return [.../* @__PURE__ */ new Set([...(registry ?? extensions).keys(), "vscode.git", "vscode.git-base"])].map(extensionMetadata).filter(Boolean);
    },
    getExtension(id) {
      return extensionMetadata(id);
    },
    onDidChange: registryChanged.event
  },
  Position,
  Range,
  Selection,
  TextEdit,
  WorkspaceEdit,
  EndOfLine: Object.freeze({ LF: 1, CRLF: 2 }),
  env: {
    appRoot: resolve4(process.env.DOTDIR_WEBVIEW_EXE ?? process.execPath, ".."),
    isAppPortable: false,
    remoteName: void 0,
    sessionId: identity.sessionId ?? panelUUID(),
    machineId: identity.machineId ?? panelUUID(),
    isNewAppInstall: identity.isNewAppInstall === true,
    get shell() {
      return hostShell;
    },
    onDidChangeShell: shellChanged.event,
    get logLevel() {
      return hostLevel;
    },
    onDidChangeLogLevel: logChanged.event,
    appName: "DotDir",
    appHost: "desktop",
    uriScheme: "dotdir",
    uiKind: runtimeEnums.UIKind.Desktop,
    isTelemetryEnabled: false,
    onDidChangeTelemetryEnabled: inactiveEvent,
    createTelemetryLogger: () => ({
      isUsageEnabled: false,
      isErrorsEnabled: false,
      onDidChangeEnableStates: inactiveEvent,
      logUsage() {
      },
      logError() {
      },
      dispose() {
      }
    }),
    get language() {
      return localization()?.locale ?? "en";
    },
    clipboard: {
      readText: () => windowRequest({ kind: "document", action: "readClipboard" }),
      async writeText(value) {
        if (typeof value !== "string") throw new TypeError("Expected clipboard text");
        await windowRequest({ kind: "document", action: "writeClipboard", value });
      }
    },
    async openExternal(uri) {
      if (!["http", "https", "mailto"].includes(uri.scheme)) return false;
      return windowRequest({ kind: "document", action: "openExternal", value: uri.toString() });
    },
    async asExternalUri(uri) {
      if (uri.scheme === "dotdir") {
        const url = new URL(uri.toString());
        if (!url.host || url.username || url.password || url.port) throw Error("Invalid callback authority");
        if (!url.searchParams.has("_dotdirRoute")) {
          const route = await windowRequest({ kind: "document", action: "callbackRoute", extension: url.host.toLowerCase() });
          url.search += (url.search ? "&" : "") + "_dotdirRoute=" + route;
        }
        return Uri.parse(url.href);
      }
      if (["http", "https", "mailto", "file"].includes(uri.scheme)) return uri;
      throw new Error("Cannot forward URI scheme " + uri.scheme);
    }
  },
  l10n: {
    t: translate,
    get bundle() {
      return localization()?.bundle?.messages;
    },
    get uri() {
      const path = localization()?.bundle?.path;
      return path && Uri.file(path);
    }
  },
  ViewColumn: { Active: -1, Beside: -2, One: 1, Two: 2, Three: 3, Four: 4, Five: 5, Six: 6, Seven: 7, Eight: 8, Nine: 9 },
  EnvironmentVariableMutatorType: { Replace: 1, Append: 2, Prepend: 3 },
  TerminalShellExecutionCommandLineConfidence: enumValues(["Low", "Medium", "High"]),
  TerminalProfile,
  TerminalLink,
  TerminalExitReason: enumValues(["Unknown", "Shutdown", "Process", "User", "Extension"]),
  window: {
    createTerminal,
    registerTerminalLinkProvider,
    registerTerminalProfileProvider,
    get state() {
      return currentWindowState;
    },
    onDidChangeWindowState: windowChanges.event,
    get activeColorTheme() {
      return currentTheme;
    },
    onDidChangeActiveColorTheme: themeChanges.event,
    onDidEndTerminalShellExecution: shellEnded.event,
    onDidStartTerminalShellExecution: shellStarted.event,
    onDidChangeTerminalShellIntegration: terminalIntegrationChanged.event,
    onDidChangeTerminalState: stateChanged.event,
    get terminals() {
      return terminalList.slice();
    },
    get activeTerminal() {
      return activeTerminal;
    },
    onDidOpenTerminal: terminalOpened.event,
    onDidCloseTerminal: terminalClosed.event,
    onDidChangeActiveTerminal: terminalActivated.event,
    withProgress,
    showInformationMessage: (...args) => showMessage("info", ...args),
    showWarningMessage: (...args) => showMessage("warning", ...args),
    showErrorMessage: (...args) => showMessage("error", ...args),
    createInputBox: () => new ExtensionQuickInput("input"),
    createQuickPick: () => new ExtensionQuickInput("pick"),
    createTreeView,
    registerTreeDataProvider: (id, treeDataProvider) => createTreeView(id, { treeDataProvider }),
    showInputBox,
    showQuickPick,
    async showWorkspaceFolderPick(options, token) {
      const folders = api.workspace.workspaceFolders ?? [];
      if (!folders.length || token?.isCancellationRequested) return void 0;
      const single = { ...options, canPickMany: false };
      const picked = await showQuickPick(folders.map((folder) => ({
        label: folder.name,
        description: folder.uri.fsPath,
        folder
      })), single, token);
      return picked?.folder;
    },
    showOpenDialog: (options) => pickPaths(false, options),
    showSaveDialog: (options) => pickPaths(true, options),
    showTextDocument: managedShowTextDocument,
    createTextEditorDecorationType,
    createStatusBarItem,
    setStatusBarMessage,
    createOutputChannel,
    createWebviewPanel,
    registerWebviewPanelSerializer,
    registerWebviewViewProvider,
    registerFileDecorationProvider,
    registerUriHandler: (handler) => registerOwnedProvider(uriHandlers, commandLog.getStore(), handler, "URI handler"),
    tabGroups: liveGroups,
    onDidChangeTextEditorDiffInformation: editorEvents.diff.event,
    onDidChangeActiveTextEditor: editorEvents.active.event,
    onDidChangeVisibleTextEditors: editorEvents.visible.event,
    onDidChangeTextEditorOptions: editorEvents.options.event,
    onDidChangeTextEditorSelection: editorEvents.selection.event,
    onDidChangeTextEditorVisibleRanges: editorEvents.ranges.event,
    onDidChangeTextEditorViewColumn: editorEvents.column.event,
    get visibleTextEditors() {
      return liveEditors?.visible ?? (current?.editor ? [current.editor] : []);
    },
    get activeTextEditor() {
      const requested = current?.editor;
      if (requested && requested.document.uri.toString() !== liveEditors?.active?.document.uri.toString()) return requested;
      return liveEditors?.active ?? requested;
    }
  },
  workspace: {
    get textDocuments() {
      return knownTextDocuments(current?.editor ? [current.editor.document] : []);
    },
    registerEditSessionIdentityProvider: registerIdentity,
    onWillCreateEditSessionIdentity: beforeIdentity,
    registerTimelineProvider: (id, label, schemes, p) => registerTimeline(id, label, schemes, p, false),
    registerWorkspaceTimelineProvider: (id, label, p) => registerTimeline(id, label, [], p, true),
    encode: (content, options) => transcode(true, content, options),
    decode: (content, options) => transcode(false, content, options),
    registerTextDocumentContentProvider,
    openTextDocument: managedOpenTextDocument,
    save: (uri) => managedSave(uri),
    saveAs: (uri) => managedSave(uri, true),
    saveAll: managedSaveAll,
    onDidOpenTextDocument: documentOpened.event,
    onDidCloseTextDocument: documentClosed.event,
    onDidChangeTextDocument: customChanges.event,
    onDidSaveTextDocument: customSaves.event,
    onWillSaveTextDocument: onWillSave,
    fs: workspaceFs,
    registerFileSystemProvider,
    findFiles,
    createFileSystemWatcher,
    get isTrusted() {
      return (languageSession?.request ?? commandConfiguration).isTrusted === true;
    },
    onDidGrantWorkspaceTrust: trustGranted.event,
    ...commandFileEvents(),
    onDidChangeWorkspaceFolders: commandFoldersChanged.event,
    updateWorkspaceFolders,
    get workspaceFolders() {
      const folders = visibleFolders();
      return folders.length ? folders.slice() : void 0;
    },
    get rootPath() {
      return visibleFolders()[0]?.uri.fsPath;
    },
    get name() {
      const folders = visibleFolders();
      return folders.length > 1 ? "Untitled (Workspace)" : folders[0]?.name;
    },
    // Folder windows and transient multi-root workspaces have no backing file.
    workspaceFile: void 0,
    asRelativePath(pathOrUri, includeWorkspaceFolder = (api.workspace.workspaceFolders?.length ?? 0) > 1) {
      const uri = typeof pathOrUri === "string" ? Uri.file(pathOrUri) : pathOrUri;
      const folder = api.workspace.getWorkspaceFolder(uri);
      if (!folder) return typeof pathOrUri === "string" ? pathOrUri : uri.fsPath;
      const path = relative4(folder.uri.fsPath, uri.fsPath).split(sep5).join("/");
      return includeWorkspaceFolder ? posix4.join(folder.name, path) : path;
    },
    getWorkspaceFolder: containingFolder,
    applyEdit(edit) {
      const job = current;
      if (!job?.editor && edit.operations?.every((op) => op.text) && ![...customViews.values()].some((v) => v.doc.text && edit.has(v.doc.uri))) {
        return applyBackgroundText(edit).catch((error) => {
          console.error(error);
          return false;
        });
      }
      if (!job?.editor || customViews.size && edit.size === 1 && [...customViews.values()].some((v) => v.doc.text && edit.has(v.doc.uri))) return applyCustomText(edit);
      const editor = job.editor;
      const document = editor.document;
      const version = document.version;
      const docs = /* @__PURE__ */ new Map([[document.uri.toString(), document]]);
      const transaction = (async () => {
        const baseline = workspaceBaseline(docs);
        baseline.started = job.started;
        const files = await workspaceFiles(edit, docs, baseline);
        if (!files.length) return true;
        const serial = ++nextEdit;
        const ack = new Promise((done) => job.edits.set(serial, done));
        send({ type: "workspace_edit", id: job.id, serial, version, files });
        const updated = await ack;
        if (!updated) return false;
        Object.assign(editor, editorState(updated));
        return true;
      })().catch((error) => {
        console.error(error);
        return false;
      });
      job.transactions.push(transaction);
      return transaction;
    },
    onDidChangeConfiguration: commandConfigurationChanged.event,
    getConfiguration(section, scope) {
      const document = current?.editor?.document;
      const uri = scope?.uri ?? scope;
      const language = scope?.languageId ?? (uri && uri.toString() === document?.uri?.toString() ? document.languageId : void 0);
      return getConfiguration(
        section,
        commandConfiguration.configuration,
        commandConfiguration.overrides,
        commandWorkspaceValues,
        language,
        updateCommandConfiguration.bind(null, workspaceDirectory),
        commandConfiguration.restrictedConfigurations
      );
    }
  },
  commands: {
    registerCommand(id, callback, thisArg) {
      const owner = extensions.get(commandLog.getStore() ?? current?.extensionId);
      if (!owner || registered.has(id) || typeof callback !== "function") {
        throw new Error("Cannot register command " + id);
      }
      const entry = { owner, callback: callback.bind(thisArg) };
      registered.set(id, entry);
      publishCommandCatalog();
      languageSession?.publishCommands();
      return { dispose() {
        if (registered.get(id) === entry) {
          registered.delete(id);
          publishCommandCatalog();
          languageSession?.publishCommands();
        }
      } };
    },
    registerDiffInformationCommand(id, callback, thisArg) {
      return api.commands.registerCommand(id, async (...args) => {
        const editor = liveEditors?.active;
        const current2 = () => editor && liveEditors?.active === editor ? editor.diffInformation?.[0] : void 0;
        const pending = () => current2() && (current2().isStale || current2().documentVersion !== editor.document.version);
        if (pending()) await new Promise((resolve5) => {
          const finish = () => {
            clearTimeout(timer);
            diff.dispose();
            active.dispose();
            resolve5();
          };
          const check = () => {
            if (!pending()) finish();
          };
          const diff = editorEvents.diff.event(check), active = editorEvents.active.event(check);
          const timer = setTimeout(finish, 5e3);
        });
        const info = current2();
        if (!info || pending()) return void 0;
        return callback.call(thisArg, legacyChanges(info.changes), ...args);
      });
    },
    registerTextEditorCommand(id, callback, thisArg) {
      return api.commands.registerCommand(id, async (...args) => {
        const editor = api.window.activeTextEditor;
        if (!editor) return;
        let result;
        const applied = editor.edit((builder) => {
          result = callback.call(thisArg, editor, builder, ...args);
        });
        const [ok, value] = await Promise.all([applied, result]);
        if (!ok) throw new Error("Editor changed before applying " + id);
        return value;
      });
    },
    async getCommands(filterInternal = false) {
      const builtins = [...marketplaceCommands.keys(), ...gitCommands.filter(nativeGitCommand), "setContext", "vscode.diff", "vscode.open", "workbench.action.openWalkthrough", ...Object.keys(providerCommands)];
      if (languageSession) builtins.push("editor.action.sourceAction", "editor.action.goToLocations");
      return [.../* @__PURE__ */ new Set([...contributed.keys(), ...registered.keys(), ...remoteCommands, ...builtins])].filter((id) => !filterInternal || !id.startsWith("_"));
    },
    async executeCommand(id, ...args) {
      if (marketplaceCommands.has(id)) {
        const action = marketplaceCommands.get(id);
        const query = args[0] ?? "";
        if (typeof query !== "string" || action !== "search" && !/^[\w-]+\.[\w-]+$/.test(query))
          throw new TypeError(id + " expects " + (action === "search" ? "a search string" : "a publisher.name extension ID"));
        if (action === "install" && args[1] && Object.keys(args[1]).length)
          throw new Error("Only standard marketplace installations are supported");
        await windowRequest({ kind: "marketplace", action, query, owner: commandLog.getStore() ?? current?.extensionId ?? "" });
        return;
      }
      if (id === "dotdir.workspace.editSessionIdentity") return requestIdentity(...args);
      if (nativeGitCommand(id)) return runGitCommand(id, args);
      if (id === "workbench.action.openWalkthrough") return openWalkthrough(args[0]);
      if (id.startsWith("dotdir.custom.")) return openCustom(id.slice(14), Uri.file(args[0].path), { viewColumn: args[0].column, preview: args[0].preview, oppositeSource: args[0].oppositeSource });
      if (id === "vscode.openWith") {
        if (args[1] === "default") return api.window.showTextDocument(args[0], args[2]);
        return openCustom(args[1], args[0], args[2]);
      }
      if (id.startsWith("dotdir.chat.")) return openConversation(id.slice(12));
      if (id.startsWith("dotdir.mcp.")) return inspectDefinitions(void 0, id.slice(11));
      if (id.startsWith("dotdir.task.")) return pickTask(id.slice(12));
      if (id.startsWith("dotdir.view.")) {
        const view = id.slice(12);
        if (registered.has(view + ".focus")) return executeLocalCommand(view + ".focus", []);
        const open = extensionTrees.get(view);
        if (!open) throw new Error("This view is unavailable in the current workspace.");
        return open();
      }
      if (id === "vscode.diff") {
        const [original, modified, title, options] = args;
        for (const [index, uri2] of [original, modified].entries()) {
          await api.window.showTextDocument(uri2, { viewColumn: index + 1, preview: options?.preview !== false });
        }
        await windowRequest({ kind: "document", action: "compare", original: original.toString(), modified: modified.toString(), title: title || "Compare" });
        return;
      }
      if (id === "vscode.open") {
        await api.window.showTextDocument(args[0], args[1]);
        return;
      }
      if (id === "setContext") {
        const [key, value] = args;
        if (typeof key !== "string" || !key) throw new TypeError("setContext expects a context key");
        if (languageSession) {
          languageSession.send({ method: "dotdir/setContext", params: { key, value } });
        } else {
          send({ type: "context", key, value });
        }
        return;
      }
      if (Object.hasOwn(providerCommands, id)) {
        const uri2 = args[0] instanceof Uri ? args[0] : api.window.activeTextEditor?.document.uri;
        if (languageSession && (id === "vscode.executeWorkspaceSymbolProvider" || languageSession.documents.has(uri2?.toString()))) {
          return runProviderCommand(id, args);
        }
        let result = emptyProviderResult(id);
        if (remoteCommands.has(id)) {
          const value = await routeCommand(id, args, uri2);
          if (value !== missingCommand) result = value;
        }
        if (!languageSession && id === "vscode.executeHoverProvider" && uri2 && [...commandProviders.values()].some((p) => p.kind === "Hover")) {
          return [...result ?? [], ...await commandHoverResults(uri2, args[1])];
        }
        return result;
      }
      if (id === "editor.action.sourceAction" && languageSession) {
        return await languageSession.sourceAction(...args);
      }
      if (id === "editor.action.goToLocations" && languageSession) {
        return await languageSession.goToLocations(...args);
      }
      const uri = args.find((a) => a instanceof Uri) ?? args.find((a) => a?.uri instanceof Uri)?.uri ?? api.window.activeTextEditor?.document.uri;
      if (remoteCommands.has(id) && (!registered.has(id) || languageSession && uri && !languageSession.documents.has(uri.toString()))) {
        const value = await routeCommand(id, args, uri);
        if (value !== missingCommand) return value;
      }
      return executeLocalCommand(id, args);
    }
  }
};
var languageSession = process.env.DOTDIR_VSCODE_LANGUAGE === "1" ? new LanguageSession(api) : void 0;
if (languageSession && process.platform === "win32") {
  const { spawn } = childProcess;
  childProcess.spawn = new Proxy(spawn, { apply(target, receiver, [file2, args, options]) {
    if (args && typeof args === "object" && !Array.isArray(args)) {
      options = args;
      args = void 0;
    }
    const stdio = options?.stdio;
    const piped = stdio == null || stdio === "pipe" || stdio === "overlapped" || stdio === "ignore" || Array.isArray(stdio) && stdio.every((mode) => mode == null || ["pipe", "overlapped", "ignore", "ipc"].includes(mode));
    if (piped && !options?.detached && options?.windowsHide === void 0) {
      options = { ...options, windowsHide: true };
    }
    return Reflect.apply(target, receiver, [file2, args, options]);
  } });
  syncBuiltinESMExports();
}
var apiKey = /* @__PURE__ */ Symbol.for("dotdir.vscode.api");
var apiModules = globalThis[apiKey] = /* @__PURE__ */ new Map();
registerHooks({
  resolve(name, context, next) {
    if (name !== "vscode") return next(name, context);
    const owner = [...extensions.values()].find((record) => context.parentURL?.startsWith(record.rootUrl)) ?? extensions.get(commandLog.getStore() ?? current?.extensionId);
    if (!owner) return next(name, context);
    return { url: owner.apiUrl, format: "commonjs", shortCircuit: true };
  },
  load(url, context, next) {
    const module = apiModules.get(url);
    if (!module) return next(url, context);
    const source = [
      'const api = globalThis[Symbol.for("dotdir.vscode.api")].get(' + JSON.stringify(url) + ");",
      ...Object.keys(module).map((key) => "exports." + key + " = api." + key + ";")
    ].join("\n");
    return { format: "commonjs", source, shortCircuit: true };
  }
});
async function disposeSubscriptions(subscriptions) {
  for (const disposable of subscriptions.reverse()) {
    try {
      await disposable.dispose();
    } catch (error) {
      console.error(error);
    }
  }
}
function extensionStorageContext(database, base, extension, workspace) {
  const hash = (value) => createHash3("sha256").update(value).digest("hex");
  const globalStoragePath = resolve4(base, hash(extension));
  const logPath = resolve4(globalStoragePath, "logs");
  mkdirSync2(logPath, { recursive: true });
  return {
    extensionMode: runtimeEnums.ExtensionMode.Production,
    globalStoragePath,
    globalStorageUri: Uri.file(globalStoragePath),
    logPath,
    logUri: Uri.file(logPath),
    get storagePath() {
      const root = workspace();
      return root ? resolve4(globalStoragePath, "workspace", hash(root)) : void 0;
    },
    get storageUri() {
      return this.storagePath ? Uri.file(this.storagePath) : void 0;
    },
    ...extensionMementos(database, extension, workspace)
  };
}
async function loadExtension(record) {
  const { request, metadata, context } = record;
  const root = realpathSync.native(request.root);
  const require2 = createRequire(resolve4(root, "package.json"));
  const entry = realpathSync.native(require2.resolve(resolve4(root, request.main)));
  const inside = relative4(root, entry);
  if (inside === ".." || inside.startsWith(".." + sep5) || isAbsolute3(inside)) {
    throw new Error("Extension entry point is outside its package");
  }
  const module = await import(pathToFileURL(entry).href);
  const extension = module.default?.activate ? module.default : module;
  const subscriptions = [];
  let exports;
  try {
    const database = commandConfiguration.stateDatabase;
    const activationContext = context ?? extensionStorageContext(
      database,
      resolve4(dirname2(database), "vscode-storage"),
      request.extension,
      () => workspaceDirectory
    );
    Object.assign(activationContext, {
      secrets: secretStorage(request.extension),
      environmentVariableCollection: terminalEnvironment(request.extension),
      extension: metadata,
      subscriptions,
      extensionPath: root,
      extensionUri: metadata.extensionUri,
      asAbsolutePath: (path) => resolve4(root, path)
    });
    record.customContext = activationContext;
    exports = await extension.activate?.(activationContext);
  } catch (error) {
    await disposeSubscriptions(subscriptions);
    throw error;
  }
  flushCompileCache();
  return { exports, deactivate: async () => {
    try {
      await extension.deactivate?.();
    } finally {
      await disposeSubscriptions(subscriptions);
    }
  } };
}
async function run(request) {
  const job = {
    id: request.id,
    started: Date.now(),
    extensionId: request.extension,
    edits: /* @__PURE__ */ new Map(),
    transactions: []
  };
  if (request.editor) job.editor = textEditor(job, request.editor);
  current = job;
  let error = null;
  try {
    const record = extensions.get(request.extension);
    if (!record) throw new Error("Extension is not enabled in this host: " + request.extension);
    await activatePackage(record);
    await api.commands.executeCommand(request.command, ...desktopCommandArguments(Object.hasOwn(request, "args") ? [request.args] : []));
  } catch (failure) {
    error = errorDetails(failure);
  } finally {
    await Promise.allSettled(job.transactions);
    current = void 0;
    send({ type: "done", id: request.id, error });
  }
}
function setCurrentExtension(extensionId) {
  current = { extensionId };
}
function setCommandConfiguration(message) {
  commandConfiguration = message;
}
async function openWalkthrough(target) {
  const key = typeof target === "string" ? target : target?.category;
  const owner = extensions.get(commandLog.getStore());
  const contributions = owner?.metadata.packageJSON.contributes;
  const tour = contributions?.walkthroughs?.find((item) => key === item.id || key === owner.metadata.id + "#" + item.id);
  if (!tour) throw Error("Unknown walkthrough " + key);
  const commands = new Set((contributions.commands ?? []).map((item) => item.command));
  const items = [];
  for (const step of tour.steps ?? []) {
    const text = step.description ?? "";
    const links = [...text.matchAll(/\[([^\]]+)\]\(command:([\w.-]+)\)/g)].filter(([, , command]) => commands.has(command));
    const detail = text.replace(/\[([^\]]+)\]\([^)]+\)/g, "$1").replace(/\*\*|__/g, "").replace(/\s+/g, " ");
    if (!links.length) items.push({ label: step.title, detail });
    for (const [, label, command] of links) items.push({ label, description: step.title, detail, command });
  }
  const choice = await showQuickPick(items, { title: tour.title, placeHolder: tour.description, matchOnDetail: true });
  if (choice?.command) return api.commands.executeCommand(choice.command);
}
function commandRunning() {
  return current !== void 0;
}
function acknowledgeEdit(message) {
  if (current?.id !== message.id) return;
  const finish = current.edits.get(message.serial);
  current.edits.delete(message.serial);
  finish?.(message.editor);
}

// src/vscode_transport.ts
import { createInterface as createInterface2 } from "node:readline";
function startTransport() {
  if (languageSession) {
    languageSession.registeredCommands = () => [
      ...registered.keys(),
      ...Array.from(participants.keys(), (id) => "dotdir.chat." + id),
      ...Array.from(definitionProviders.keys(), (id) => "dotdir.mcp." + id),
      ...Array.from(customProviders.keys(), (id) => "dotdir.custom." + id),
      ...Array.from(taskProviders.keys(), (entry) => "dotdir.task." + entry.type),
      ...Array.from(extensionTrees.keys(), (id) => "dotdir.view." + id),
      "dotdir.colorPresentation",
      ...Object.keys(hierarchyDirections).map((id) => "dotdir.hierarchy." + id)
    ];
    languageSession.start(async (request, context) => {
      updateEnvironment(request.configurationOverrides);
      installPackages([request, ...request.dependencies ?? []]);
      publishCommandCatalog();
      for (const dep of request.dependencies ?? []) {
        extensions.get(dep.extension).context = languageSession.context({ ...request, ...dep });
      }
      const record = extensions.get(request.extension);
      record.context = context;
      setCurrentExtension(request.extension);
      await activatePackage(record);
      languageSession.deactivate = async () => {
        for (const item of extensions.values()) if (item.active) await item.deactivate?.();
      };
    });
  } else {
    const input = createInterface2({ input: process.stdin, crlfDelay: Infinity });
    input.on("line", (line) => {
      const message = JSON.parse(line);
      if (message.type === "initialize") {
        updateEnvironment(message.overrides);
        installPackages(message.packages);
        setCommandConfiguration(message);
        publishCommandCatalog();
        if ([...extensions.values()].some(
          (r) => r.metadata.packageJSON.contributes?.terminal?.profiles
        ))
          publishTerminalProviders();
      } else if (message.type === "user_configuration") {
        const previous = commandConfiguration.overrides;
        commandConfiguration.overrides = message.overrides;
        changedWorkspaceSettings(
          previous,
          message.overrides,
          commandConfigurationChanged,
          commandConfiguration.configuration,
          void 0,
          commandConfiguration.restrictedConfigurations,
          commandWorkspaceValues
        );
      } else if (message.type === "workspace") {
        setCommandWorkspace(message.directory, message.values);
      } else if (message.type === "will_save") {
        const document = new TextDocument(message.editor);
        document.isDirty = message.dirty;
        void collectSaveEdits(document).then(
          (batches) => send({ type: "save_edits", id: message.id, batches })
        );
      } else if (message.type === "configuration_result") {
        configurationReplies.get(message.id)?.(message.result);
        configurationReplies.delete(message.id);
      } else if (message.type === "restore_panel") {
        void restorePanel(message, () => activatePackage(extensions.get(message.extension)));
      } else if (message.type === "uri_callback") {
        void deliverCallback(message.extension, message.uri, true);
      } else if (message.type === "activate") {
        const record = extensions.get(message.extension);
        if (record) {
          void activatePackage(record).catch(
            (error) => commandLog.run(
              message.extension,
              () => console.error("Extension activation failed:", error)
            )
          );
        }
      } else if (message.type === "prompt_event") {
        visibleQuickInput?.receive?.(message.event);
      } else if (message.type === "window") {
        receiveServiceFrame(message.event);
        const event = message.event.event;
        if (event.kind === "grantTrust" || event.kind === "registry" && event.retiring)
          setImmediate(() => process.exit(0));
      } else if (message.type === "cancel_progress") {
        progressTasks.get(message.id)?.();
      } else if (message.type === "message_choice") {
        messageReplies.get(message.id)?.(message.choice);
      } else if (message.type === "filesystem") {
        void receiveFilesystem(servicePayload(message.message));
      } else if (message.type === "ack") {
        acknowledgeEdit(message);
      } else if (message.type === "run" && !commandRunning()) {
        void commandLog.run(
          message.extension,
          () => messageContext.run({ command: message.id }, () => run(message))
        );
      }
    });
  }
}

// src/index.ts
startTransport();
