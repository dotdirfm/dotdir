if (process.env.DOTDIR_SERVICE_PROTOCOL !== "1")
  throw Error("Incompatible DotDir host service protocol");
delete process.env.DOTDIR_SERVICE_PROTOCOL;
import { AsyncLocalStorage as AsyncLocalStorage3 } from "node:async_hooks";
import { AsyncLocalStorage } from "node:async_hooks";
var commandLog = new AsyncLocalStorage(),
  Disposable = class _Disposable {
    dispose;
    constructor(dispose) {
      this.dispose = dispose;
    }
    static from(...items) {
      return new _Disposable(() => items.forEach((item) => item.dispose()));
    }
  };
function runOwned(owner, callback) {
  return owner === void 0 ? commandLog.exit(callback) : commandLog.run(owner, callback);
}
var EventEmitter = class {
  listeners = new Set();
  event = (listener, receiver, subscriptions) => {
    let owner = commandLog.getStore(),
      callback = (value) =>
        owner === void 0
          ? listener.call(receiver, value)
          : commandLog.run(owner, () => listener.call(receiver, value));
    this.listeners.add(callback);
    let disposable = new Disposable(() => this.listeners.delete(callback));
    return (subscriptions?.push(disposable), disposable);
  };
  fire(value) {
    for (let listener of this.listeners)
      try {
        listener(value);
      } catch (error) {
        console.error(error);
      }
  }
  dispose() {
    this.listeners.clear();
  }
};
var stores = new Map();
function createStore() {
  let values = new Map(),
    pending = new Set();
  function apply({ scope, key, value }) {
    let entries = values.get(scope);
    (entries || values.set(scope, (entries = new Map())),
      value === void 0 ? entries.delete(key) : entries.set(key, value));
  }
  function read(scope) {
    if (!pending.size) return values.get(scope) ?? new Map();
    let entries = new Map(values.get(scope));
    for (let change of pending)
      change.scope === scope &&
        (change.value === void 0
          ? entries.delete(change.key)
          : entries.set(change.key, change.value));
    return entries;
  }
  return { values, pending, apply, read };
}
function receiveExtensionState(event) {
  let store = stores.get(event.extension);
  if (store)
    if ("entries" in event) {
      store.values.clear();
      for (let [scope, key, value] of event.entries) store.apply({ scope, key, value });
    } else store.apply(event.change);
}
async function extensionMementos(request, extension, workspace) {
  let store = stores.get(extension) ?? createStore();
  (stores.set(extension, store),
    await request({ kind: "storage", extension, data: { action: "snapshot" } }));
  function memento(scope) {
    return {
      get(key, fallback) {
        let value = store.read(scope()).get(key);
        return value === void 0 ? fallback : structuredClone(value);
      },
      keys: () => [...store.read(scope()).keys()].sort(),
      async update(key, value) {
        let change = {
          scope: scope(),
          key,
          value: value === void 0 ? void 0 : JSON.parse(JSON.stringify(value)),
        };
        store.pending.add(change);
        try {
          await request({ kind: "storage", extension, data: { action: "update", ...change } });
        } finally {
          store.pending.delete(change);
        }
      },
      setKeysForSync() {},
    };
  }
  return {
    globalState: memento(() => "global"),
    workspaceState: memento(() => `workspace:${workspace() ?? ""}`),
  };
}
var Position = class _Position {
  line;
  character;
  constructor(line, character) {
    if (
      !Number.isSafeInteger(line) ||
      line < 0 ||
      !Number.isSafeInteger(character) ||
      character < 0
    )
      throw new RangeError("Invalid position");
    ((this.line = line), (this.character = character));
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
    return (
      typeof line == "object" && ({ lineDelta: line = 0, characterDelta: character = 0 } = line),
      new _Position(this.line + line, this.character + character)
    );
  }
  with(line = this.line, character = this.character) {
    return (
      typeof line == "object" && ({ line = this.line, character = this.character } = line),
      new _Position(line, character)
    );
  }
};
function positions(args) {
  if (args.length === 4) return [new Position(args[0], args[1]), new Position(args[2], args[3])];
  let point = (p) => (p instanceof Position ? p : new Position(p.line, p.character));
  return [point(args[0]), point(args[1])];
}
var Range = class _Range {
    start;
    end;
    constructor(...args) {
      let [start, end] = positions(args),
        ordered = start.isBefore(end);
      ((this.start = ordered ? start : end), (this.end = ordered ? end : start));
    }
    get isEmpty() {
      return this.start.isEqual(this.end);
    }
    get isSingleLine() {
      return this.start.line === this.end.line;
    }
    isEqual(other) {
      return this.start.isEqual(other.start) && this.end.isEqual(other.end);
    }
    intersection(other) {
      let start = this.start.isAfter(other.start) ? this.start : other.start,
        end = this.end.isBefore(other.end) ? this.end : other.end;
      return start.isAfter(end) ? void 0 : new _Range(start, end);
    }
    union(other) {
      return new _Range(
        this.start.isBefore(other.start) ? this.start : other.start,
        this.end.isAfter(other.end) ? this.end : other.end,
      );
    }
    with(start, end) {
      return start && "line" in start
        ? new _Range(start, end ?? this.end)
        : new _Range(start?.start ?? this.start, start?.end ?? end ?? this.end);
    }
    contains(value) {
      return value instanceof _Range
        ? this.contains(value.start) && this.contains(value.end)
        : this.start.isBeforeOrEqual(value) && this.end.isAfterOrEqual(value);
    }
  },
  Selection = class extends Range {
    anchor;
    active;
    constructor(...args) {
      let [anchor, active] = positions(args);
      (super(anchor, active), (this.anchor = anchor), (this.active = active));
    }
    get isReversed() {
      return this.active.isBefore(this.anchor);
    }
  };
function markdown(tip) {
  return typeof tip == "object" && typeof tip?.value == "string";
}
function createStatusService({ owner, isOptional, runAs, execute, disposable, emit }) {
  let statusClicks = new Map(),
    nextStatusItem = 0;
  function statusLinkTrust(tip) {
    if (!markdown(tip)) return [];
    if (tip.isTrusted === !0) return !0;
    let ids = typeof tip.isTrusted == "object" && tip.isTrusted.enabledCommands;
    return Array.isArray(ids) ? ids.filter((id) => typeof id == "string") : [];
  }
  function makeStatusItem2(id, alignment, priority, selector, repositoryRoot) {
    let handle = ++nextStatusItem,
      extension = owner(),
      revision = 0,
      visible = selector !== void 0,
      disposed = !1,
      queued = !1,
      item = {
        id,
        alignment,
        priority,
        selector,
        text: "",
        severity: 0,
        show() {
          ((visible = !0), schedule());
        },
        hide() {
          ((visible = !1), schedule());
        },
        dispose() {
          disposed ||
            ((disposed = !0), statusClicks.delete(handle), emit({ kind: "status", handle }));
        },
      };
    function schedule() {
      queued ||
        disposed ||
        ((queued = !0),
        queueMicrotask(() => {
          if (((queued = !1), disposed)) return;
          let tip = item.tooltip ?? item.detail ?? item.name,
            value =
              visible && item.text
                ? {
                    extension,
                    optional: isOptional(extension),
                    text: String(item.text),
                    tooltip: markdown(tip) ? tip.value : String(tip ?? ""),
                    revision: ++revision,
                    icons: markdown(tip) && tip.supportThemeIcons === !0,
                    commands: statusLinkTrust(tip),
                    markdown: markdown(tip),
                    alignment,
                    priority,
                    repositoryRoot,
                    selector: item.selector,
                    severity: item.severity,
                    busy: !!item.busy,
                    clickable: !!item.command,
                  }
                : void 0;
          emit({ kind: "status", handle, value });
        }));
    }
    return (
      statusClicks.set(handle, (event) =>
        runAs(extension, async () => {
          if (!visible || disposed) return;
          if (event.link != null) {
            let tip = item.tooltip ?? item.detail ?? item.name;
            if (event.revision !== revision || !event.link.startsWith("command:")) return;
            let url = new URL(event.link),
              id2 = url.pathname,
              trust = statusLinkTrust(tip);
            if (!/^[A-Za-z0-9_.-]+$/.test(id2) || !(trust === !0 || trust.includes(id2))) return;
            let args = url.search ? JSON.parse(decodeURIComponent(url.search.slice(1))) : [];
            await execute(id2, ...(Array.isArray(args) ? args : [args]));
            return;
          }
          let cmd = item.command;
          visible &&
            cmd &&
            (await (typeof cmd == "string"
              ? execute(cmd)
              : execute(cmd.command, ...(cmd.arguments ?? []))));
        }),
      ),
      new Proxy(item, {
        set(obj, key, value) {
          let changed = Reflect.set(obj, key, value);
          return (schedule(), changed);
        },
      })
    );
  }
  function createStatusBarItem2(id, alignment, priority) {
    return (
      typeof id != "string" && ((priority = alignment), (alignment = id), (id = owner())),
      makeStatusItem2(id, alignment ?? 1, priority ?? 0)
    );
  }
  function createLanguageStatusItem2(id, selector) {
    return makeStatusItem2(id, 2, 0, selector);
  }
  function setStatusBarMessage2(text, timeout) {
    let item = createStatusBarItem2();
    if (((item.text = text), item.show(), typeof timeout == "number")) {
      let timer = setTimeout(() => item.dispose(), timeout);
      return (
        timer.unref(),
        disposable(() => {
          (clearTimeout(timer), item.dispose());
        })
      );
    }
    return (
      timeout &&
        Promise.resolve(timeout).then(
          () => item.dispose(),
          () => item.dispose(),
        ),
      item
    );
  }
  return {
    createStatusBarItem: createStatusBarItem2,
    createLanguageStatusItem: createLanguageStatusItem2,
    makeStatusItem: makeStatusItem2,
    setStatusBarMessage: setStatusBarMessage2,
    dispatchStatus: (event) => statusClicks.get(event.handle)?.(event),
  };
}
import { AsyncLocalStorage as AsyncLocalStorage2 } from "node:async_hooks";
import { posix } from "node:path";
function file(uri) {
  return typeof uri == "string" ? uri : uri?.scheme === "file" ? uri.fsPath : void 0;
}
function quickIcon(icon) {
  if (icon)
    return typeof icon == "object" && "id" in icon
      ? { name: icon.id, light: void 0, dark: void 0 }
      : typeof icon == "object" && "light" in icon
        ? { name: void 0, light: file(icon.light), dark: file(icon.dark) }
        : { name: void 0, light: file(icon), dark: file(icon) };
}
var visibleQuickInput,
  nextQuickInput = 0,
  backButton = { iconPath: { id: "arrow-left" }, tooltip: "Back" },
  ThemeIcon = class _ThemeIcon {
    id;
    color;
    constructor(id, color) {
      ((this.id = id), (this.color = color));
    }
    static File = new _ThemeIcon("file");
    static Folder = new _ThemeIcon("folder");
  },
  CancellationTokenSource = class {
    cancelled = new EventEmitter();
    token;
    constructor() {
      this.token = { isCancellationRequested: !1, onCancellationRequested: this.cancelled.event };
    }
    cancel() {
      this.token.isCancellationRequested ||
        ((this.token.isCancellationRequested = !0), this.cancelled.fire());
    }
    dispose() {
      this.cancelled.dispose();
    }
  };
function transmitQuickInput(request) {
  languageSession
    ? languageSession.send({ method: "dotdir/prompt", params: request })
    : send({ type: "prompt", request });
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
    ((this.kind = kind), (this.events = {}));
    for (let name of [
      "DidHide",
      "DidAccept",
      "DidChangeValue",
      "DidTriggerButton",
      ...(kind === "pick" ? ["DidChangeActive", "DidChangeSelection", "DidTriggerItemButton"] : []),
    ]) {
      let emitter = new EventEmitter();
      ((this.events[name] = emitter), Reflect.set(this, `on${name}`, emitter.event));
    }
    ((this.state = {
      title: void 0,
      step: void 0,
      totalSteps: void 0,
      enabled: !0,
      busy: !1,
      ignoreFocusOut: !1,
      value: "",
      placeholder: void 0,
      prompt: void 0,
      buttons: [],
      ...(kind === "pick"
        ? {
            items: [],
            activeItems: [],
            selectedItems: [],
            canSelectMany: !1,
            matchOnDescription: !1,
            matchOnDetail: !1,
            keepScrollPosition: !1,
          }
        : { password: !1, valueSelection: void 0, validationMessage: void 0 }),
    }),
      (this.changed = new Set()),
      (this.keys = new Map()),
      (this.nextKey = 0));
    for (let key of Object.keys(this.state))
      Object.defineProperty(this, key, {
        get: () => Reflect.get(this.state, key),
        set: (value) => {
          if (this.disposed || Reflect.get(this.state, key) === value) return;
          let previous = Reflect.get(this.state, key);
          (Reflect.set(this.state, key, value),
            this.id && this.schedule(key),
            key === "value" && this.events.DidChangeValue.fire(value),
            this.id &&
              (key === "activeItems" || key === "selectedItems") &&
              (previous.length !== value.length || value.some((item, i) => previous[i] !== item)) &&
              this.events[key === "activeItems" ? "DidChangeActive" : "DidChangeSelection"].fire(
                value,
              ));
        },
      });
  }
  schedule(key) {
    let id = this.id;
    (this.changed.size ||
      queueMicrotask(() => {
        this.id === id && this.changed.size && this.publish("update");
      }),
      this.changed.add(key));
  }
  publish(op) {
    let all = op === "show",
      fields = all ? Object.keys(this.state) : [...this.changed];
    this.changed.clear();
    let {
        items = [],
        buttons = [],
        activeItems = [],
        selectedItems = [],
        validationMessage,
        ...settings
      } = this.state,
      key = (item) => (
        this.keys.has(item) || this.keys.set(item, ++this.nextKey),
        this.keys.get(item)
      ),
      button = (b) => ({
        id: key(b),
        label: b.tooltip || (b.iconPath && "id" in b.iconPath && b.iconPath.id) || "Action",
        back: b === backButton,
        icon: quickIcon(b.iconPath),
        location: b.location,
        toggled: b.toggle?.checked,
      }),
      state = {
        rows: void 0,
        ...settings,
        kind: this.kind,
        buttons: buttons.map(button),
        active: activeItems.map(key),
        selected: selectedItems.map(key),
        validation:
          typeof validationMessage == "string"
            ? { message: validationMessage, severity: 3 }
            : validationMessage,
      };
    ((all || fields.includes("items")) &&
      ((this.keys = new Map(
        [...items, ...buttons, ...items.flatMap((item) => item.buttons ?? [])].map((item) => [
          item,
          key(item),
        ]),
      )),
      (state.rows = items.map((item) => ({
        id: key(item),
        label:
          typeof item == "string"
            ? item
            : item.label || posix.basename(item.resourceUri?.path ?? ""),
        resource: item.resourceUri?.path,
        description: item.description || (item.resourceUri && posix.dirname(item.resourceUri.path)),
        detail: item.detail,
        alwaysShow: item.alwaysShow,
        separator: item.kind === -1,
        icon: quickIcon(item.iconPath),
        buttons: (this.simple ? [] : (item.buttons ?? [])).map(button),
      })))),
      transmitQuickInput({
        id: this.id,
        op,
        command: this.owner?.command,
        activating: !!this.owner?.activating,
        fields,
        state,
      }));
  }
  show() {
    if (this.disposed || this.id) return;
    let previous = visibleQuickInput;
    ((this.id = ++nextQuickInput),
      (this.owner = messageContext.getStore()),
      (this.receive = AsyncLocalStorage2.bind((event) => this.handle(event))),
      (visibleQuickInput = this),
      previous?.hide(),
      visibleQuickInput === this && this.publish("show"));
  }
  hide() {
    this.id &&
      (transmitQuickInput({ id: this.id, op: "hide" }),
      (this.id = void 0),
      visibleQuickInput === this && (visibleQuickInput = void 0),
      this.changed.clear(),
      this.events.DidHide.fire(void 0));
  }
  dispose() {
    this.disposed ||
      ((this.disposed = !0),
      this.hide(),
      Object.values(this.events).forEach((event) => event.dispose()),
      this.keys.clear());
  }
  handle(event) {
    if (event.id !== this.id) return;
    if (event.kind === "hide") {
      this.hide();
      return;
    }
    if (!this.enabled) return;
    let byId = (list, id) => list.find((item) => this.keys.get(item) === id),
      items = this.items ?? [];
    switch (event.kind) {
      case "value":
        this.value !== event.value &&
          ((this.state.value = event.value), this.events.DidChangeValue.fire(this.value));
        break;
      case "active":
      case "selection": {
        let active = event.kind === "active",
          name = active ? "activeItems" : "selectedItems",
          value = event.ids.map((id) => byId(items, id)).filter((item) => item !== void 0);
        (value.length !== this[name].length || value.some((v, i) => v !== this[name][i])) &&
          ((this.state[name] = value),
          this.events[active ? "DidChangeActive" : "DidChangeSelection"].fire(value));
        break;
      }
      case "accept":
        if (
          !this.managedValidation &&
          this.validationMessage &&
          (typeof this.validationMessage == "string" || this.validationMessage.severity === 3)
        )
          return;
        this.events.DidAccept.fire(void 0);
        break;
      case "button": {
        let item = byId(items, event.item),
          b = byId(item?.buttons ?? this.buttons, event.button);
        b &&
          (b.toggle &&
            ((b.toggle.checked = !b.toggle.checked),
            this.schedule(item === void 0 ? "buttons" : "items")),
          item === void 0
            ? this.events.DidTriggerButton.fire(b)
            : this.events.DidTriggerItemButton.fire({ item, button: b }));
        break;
      }
    }
  }
};
function quickInputResult(input, token, prepare, accept) {
  return token?.isCancellationRequested
    ? (input.dispose(), Promise.resolve(void 0))
    : new Promise((resolve5, reject) => {
        let done = !1,
          finish = (value, error) => {
            done ||
              ((done = !0),
              subscription?.dispose(),
              input.dispose(),
              error ? reject(error) : resolve5(value));
          },
          subscription;
        ((subscription = token?.onCancellationRequested(() => finish(void 0))),
          input.onDidHide(() => finish(void 0)),
          input.onDidAccept(() =>
            Promise.resolve(accept()).then(
              (result) => {
                result && finish(result.value);
              },
              (error) => finish(void 0, error),
            ),
          ),
          input.show(),
          Promise.resolve()
            .then(prepare)
            .catch((error) => finish(void 0, error)));
      });
}
function showInputBox(options = {}, token) {
  let input = new ExtensionQuickInput("input");
  ((input.managedValidation = !0),
    Object.assign(input, {
      title: options.title,
      placeholder: options.placeHolder,
      prompt: options.prompt,
      value: options.value ?? "",
      valueSelection: options.valueSelection,
      password: !!options.password,
      ignoreFocusOut: !!options.ignoreFocusOut,
    }));
  let revision = 0,
    pending,
    validate = () => {
      let current2 = ++revision,
        value = input.value;
      pending = Promise.resolve()
        .then(() => options.validateInput?.(value))
        .then(
          (message) => {
            revision === current2 &&
              !input.disposed &&
              (input.validationMessage = message || void 0);
          },
          (error) => {
            revision === current2 &&
              !input.disposed &&
              (input.validationMessage = String(error?.message ?? error));
          },
        );
    };
  return (
    input.onDidChangeValue(validate),
    quickInputResult(input, token, validate, async () => {
      let current2 = revision;
      await pending;
      let message = input.validationMessage;
      if (
        current2 === revision &&
        !(message && (typeof message == "string" || message.severity === 3))
      )
        return { value: input.value };
    })
  );
}
function showQuickPick(items, options = {}, token) {
  let picker = new ExtensionQuickInput("pick");
  picker.simple = !0;
  let strings = (picker.strings = new WeakSet());
  return (
    Object.assign(picker, {
      title: options.title,
      placeholder: options.placeHolder,
      prompt: options.prompt,
      canSelectMany: !!options.canPickMany,
      matchOnDetail: !!options.matchOnDetail,
      matchOnDescription: !!options.matchOnDescription,
      ignoreFocusOut: !!options.ignoreFocusOut,
      busy: !0,
    }),
    picker.onDidChangeActive((active) => {
      active.length &&
        options.onDidSelectItem?.(strings.has(active[0]) ? active[0].label : active[0]);
    }),
    quickInputResult(
      picker,
      token,
      async () => {
        let result = await items;
        picker.disposed ||
          ((picker.items = result.map((item) => {
            if (typeof item != "string") return item;
            let row = { label: item };
            return (strings.add(row), row);
          })),
          picker.canSelectMany &&
            (picker.selectedItems = picker.items.filter((item) => item.picked)),
          (picker.busy = !1));
      },
      () => {
        if (picker.busy) return;
        let value = picker.selectedItems.map((item) =>
          picker.strings?.has(item) ? item.label : item,
        );
        if (picker.canSelectMany || value.length)
          return { value: picker.canSelectMany ? value : value[0] };
      },
    )
  );
}
function documentScore(selector, document) {
  if (selector && typeof selector != "string" && "reduce" in selector)
    return selector.reduce((best, item) => Math.max(best, documentScore(item, document)), 0);
  if (typeof selector == "string")
    return selector === document.languageId ? 10 : selector === "*" ? 5 : 0;
  if (!selector) return 0;
  let score = 0;
  for (let [filter, actual] of [
    [selector.language, document.languageId],
    [selector.scheme, document.uri.scheme],
  ])
    if (filter) {
      if (filter !== "*" && filter !== actual) return 0;
      score = Math.max(score, filter === "*" ? 5 : 10);
    }
  return selector.pattern ? (pathMatches(selector.pattern, document.uri.fsPath) ? 10 : 0) : score;
}
var providerCommands = Object.fromEntries(
  [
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
    ["FormatRange", "formatRange"],
  ].map(([name, method]) => [`vscode.execute${name}Provider`, method]),
);
function emptyProviderResult(id) {
  if (providerCommands[id] === "completions") return new api.CompletionList();
  if (providerCommands[id] !== "signatureHelp") return [];
}
function formatting(value) {
  if (
    !value ||
    typeof value != "object" ||
    !("tabSize" in value) ||
    typeof value.tabSize != "number" ||
    !("insertSpaces" in value) ||
    typeof value.insertSpaces != "boolean"
  )
    throw TypeError("Expected formatting options");
  return { ...value, tabSize: value.tabSize, insertSpaces: value.insertSpaces };
}
async function runProviderCommand(id, args) {
  let [uri, argument, option, count] = args,
    resolveCount = typeof count == "number" ? count : 0,
    session = languageSession,
    method = providerCommands[id];
  if (
    method !== "workspaceSymbols" &&
    (!(uri instanceof Uri) || !session.documents.has(uri.toString()))
  )
    return emptyProviderResult(id);
  let cancellation = new CancellationTokenSource(),
    token = cancellation.token;
  try {
    if (method === "workspaceSymbols" || method === "symbols")
      return (
        await session.symbols(
          uri instanceof Uri ? uri : void 0,
          typeof uri == "string" ? uri : "",
          token,
        )
      ).flatMap((group) => group.symbols);
    if (!(uri instanceof Uri)) return emptyProviderResult(id);
    let document = session.documents.get(uri.toString());
    if (!document) return emptyProviderResult(id);
    if (method === "format")
      return await session.formatDocument(uri, void 0, formatting(argument), token);
    if (method === "inlayHints" || method === "formatRange" || method === "codeActions") {
      if (
        !argument ||
        typeof argument != "object" ||
        !("start" in argument) ||
        !("end" in argument)
      )
        throw TypeError("Expected a range");
      let position2 =
        argument instanceof api.Range
          ? argument
          : new api.Range(commandPosition(argument.start), commandPosition(argument.end));
      if (method === "inlayHints") return await session.inlayHints(uri, position2, token);
      if (method === "formatRange")
        return await session.formatDocument(uri, position2, formatting(option), token);
      let only =
          typeof option == "string"
            ? new api.CodeActionKind(option)
            : option instanceof api.CodeActionKind
              ? option
              : void 0,
        entries = await session.collectCodeActions(document, position2, token, only);
      return await Promise.all(
        entries.map(async ({ action, provider }, index) =>
          index < resolveCount && provider.resolveCodeAction && !isCommand(action)
            ? ((await provider.resolveCodeAction(action, token)) ?? action)
            : action,
        ),
      );
    }
    let position = commandPosition(argument),
      triggerCharacter = typeof option == "string" ? option : void 0;
    if (method === "signatureHelp")
      return await session.signatureHelp(uri, position, token, {
        triggerKind: triggerCharacter ? 2 : 1,
        triggerCharacter,
        isRetrigger: !1,
        activeSignatureHelp: void 0,
      });
    if (method === "implementation" || method === "declaration" || method === "typeDefinition")
      return await session.navigationTargets(`textDocument/${method}`, uri, position, token);
    let [kind, provide] =
        method === "references"
          ? ["Reference", "provideReferences"]
          : providerKinds.get(`textDocument/${method === "completions" ? "completion" : method}`),
      results = [],
      incomplete = !1;
    for (let entry of session.providers.get(kind) ?? []) {
      if (!documentMatches(entry.selector, document)) continue;
      let p = entry.provider;
      if (method === "completions") {
        let batch = await p[provide](document, position, token, {
          triggerKind: option ? 1 : 0,
          triggerCharacter,
        });
        incomplete ||= !!batch?.isIncomplete;
        for (let item of batch?.items ?? batch ?? [])
          results.push(
            results.length < resolveCount && p.resolveCompletionItem
              ? ((await p.resolveCompletionItem(item, token)) ?? item)
              : item,
          );
      } else {
        let result =
          method === "references"
            ? await p[provide](document, position, { includeDeclaration: !0 }, token)
            : await p[provide](document, position, token);
        result && results.push(...(Array.isArray(result) ? result : [result]));
      }
    }
    return method === "completions" ? new api.CompletionList(results, incomplete) : results;
  } finally {
    cancellation.dispose();
  }
}
import { basename as basename2, posix as posix2 } from "node:path";
import { basename, resolve } from "node:path";
import { createHash } from "node:crypto";
import { randomUUID as panelUUID } from "node:crypto";
function isPanelEvent(value) {
  if (!value || typeof value != "object" || !("event" in value)) return !1;
  switch (value.event) {
    case "state":
      return (
        "active" in value &&
        typeof value.active == "boolean" &&
        "visible" in value &&
        typeof value.visible == "boolean" &&
        "column" in value &&
        Number.isInteger(value.column)
      );
    case "focus":
      return "active" in value && typeof value.active == "boolean";
    case "message":
    case "saveState":
      return "value" in value;
    case "closed":
    case "fallback":
    case "requestClose":
    case "ready":
      return !0;
    default:
      return !1;
  }
}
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
  quickIcon: quickIcon2,
}) {
  let webviewPanels2 = new Map();
  async function restorePanel2(data, activate) {
    let { extension, viewType, title, column, state, restore } = data,
      panel;
    try {
      await activate();
      let entry = webviewSerializers2.get(viewType);
      if (!entry || entry.owner !== extension) throw Error("No matching serializer");
      await commandLog2.run(extension, async () => {
        ((panel = createWebviewPanel2(viewType, title, column, {}, data)),
          await entry.provider.deserializeWebviewPanel(panel, state));
      });
    } catch {
      (windowEvent2({ kind: "webview", host: restore, action: "restoreFailed" }), panel?.dispose());
    }
  }
  let webviewSerializers2 = new Map(),
    serializerListeners = new Set();
  function registerWebviewPanelSerializer2(viewType, serializer) {
    let registration = registerOwnedProvider2(
      webviewSerializers2,
      viewType,
      serializer,
      "Webview serializer",
    );
    for (let notify of serializerListeners) notify();
    return new Disposable2(() => {
      registration.dispose();
      for (let notify of serializerListeners) notify();
    });
  }
  function createWebviewPanel2(viewType, title, column, options = {}, restoration) {
    let custom = options.dotdirCustom,
      owner = ownerId(),
      root = owner ? extensions2.get(owner)?.metadata.extensionUri : void 0,
      host = panelUUID().replaceAll("-", ""),
      origin = process.platform === "win32" ? `http://dotdir.${host}` : `dotdir://${host}`,
      messages = new EventEmitter2(),
      changed = new EventEmitter2(),
      closed = new EventEmitter2(),
      savedState = restoration?.state,
      iconPath,
      embedded = !0,
      launched = !1,
      visible = !0,
      html = "",
      child,
      disposed = !1,
      ready = !1,
      active = !1,
      queue = [],
      viewColumn = typeof column == "object" ? column.viewColumn : column,
      sendToTab = (action, data = {}) => windowEvent2({ kind: "webview", host, action, ...data }),
      write = (data) => {
        if (embedded) {
          let { kind, ...body } = data;
          launched && sendToTab(kind, body);
        } else
          child?.stdin.writable &&
            child.stdin.write(`${JSON.stringify(data)}
`);
      },
      updateSerializer = () => {
        embedded &&
          launched &&
          !disposed &&
          owner &&
          sendToTab("serializer", {
            owner,
            serializable: !!owner && webviewSerializers2.get(viewType)?.owner === owner,
            value: savedState,
          });
      };
    serializerListeners.add(updateSerializer);
    function launch() {
      if (disposed || launched) return;
      launched = !0;
      let roots = options.localResourceRoots ?? [
          root,
          ...(getApi().workspace.isTrusted
            ? (getApi().workspace.workspaceFolders ?? []).map((f) => f.uri)
            : []),
        ],
        config = {
          host,
          savedState,
          custom: !!custom,
          title,
          html,
          scripts: !!options.enableScripts,
          roots: roots.flatMap((r) => (r?.scheme === "file" ? [r.fsPath] : [])),
        };
      if (embedded) {
        sendToTab("open", {
          owner,
          restore: restoration?.restore,
          serializable: webviewSerializers2.get(viewType)?.owner === owner && !!owner,
          config,
          icon: quickIcon2(iconPath),
          viewType,
          column: viewColumn,
          customHandle: custom,
        });
        return;
      }
      let processHandle = (child = childProcess2.spawn(
        process.env.DOTDIR_WEBVIEW_EXE,
        ["--extension-webview"],
        { stdio: ["pipe", "pipe", "ignore"], windowsHide: !0 },
      ));
      processHandle.stdin.on("error", () => {});
      function exit(failed) {
        child !== processHandle ||
          disposed ||
          (failed && getApi().window.showErrorMessage(`Could not open webview: ${title}`),
          panel.dispose());
      }
      (processHandle.once("error", () => exit(!0)),
        processHandle.once("exit", (code) => exit(code !== 0)),
        createInterface3({ input: processHandle.stdout }).on("line", (line) => {
          if (disposed || child !== processHandle) return;
          let event;
          try {
            event = JSON.parse(line);
          } catch {
            return;
          }
          receive(event);
        }),
        processHandle.stdin.writable &&
          processHandle.stdin.write(`${JSON.stringify(config)}
`));
    }
    function receive(event) {
      if (!(disposed || !isPanelEvent(event))) {
        if (event.event === "saveState" && options.enableScripts) {
          ((savedState = event.value), embedded && sendToTab("saveState", { value: savedState }));
          return;
        }
        if (event.event === "closed") {
          panel.dispose();
          return;
        }
        if (event.event === "fallback") {
          ((embedded = !1), (launched = !1), launch());
          return;
        }
        if (event.event === "state") {
          (active !== event.active || visible !== event.visible || viewColumn !== event.column) &&
            ((active = event.active),
            (visible = event.visible),
            (viewColumn = event.column),
            changed.fire({ webviewPanel: panel }));
          return;
        }
        if ((event.event === "requestClose" && panel.requestClose?.(), event.event === "ready")) {
          ready = !0;
          for (let item of queue) write(item);
          queue = [];
        }
        (event.event === "message" && options.enableScripts && messages.fire(event.value),
          event.event === "focus" &&
            active !== event.active &&
            ((active = event.active), changed.fire({ webviewPanel: panel })));
      }
    }
    let webview = {
        cspSource: origin,
        get options() {
          return options;
        },
        set options(value) {
          ((options = value),
            launched &&
              (child?.stdin.end(), (launched = !1), (child = void 0), (ready = !1), launch()));
        },
        get html() {
          return html;
        },
        set html(value) {
          ((html = value), launched && ((ready = !1), write({ kind: "html", value })));
        },
        asWebviewUri(uri) {
          if (uri.scheme !== "file") return uri;
          let url = new URL(uri.toString());
          return Uri2.parse(`${origin}/resource${url.pathname}${url.search}${url.hash}`);
        },
        onDidReceiveMessage: messages.event,
        async postMessage(value) {
          if (disposed || !options.enableScripts) return !1;
          let item = { kind: "post", value: JSON.parse(JSON.stringify(value)) };
          return (ready ? write(item) : queue.push(item), !0);
        },
      },
      panel = {
        viewType,
        webview,
        options,
        get iconPath() {
          return iconPath;
        },
        set iconPath(value) {
          disposed ||
            ((iconPath = value),
            embedded && launched && sendToTab("icon", { value: quickIcon2(value) }));
        },
        get title() {
          return title;
        },
        set title(value) {
          ((title = value), write({ kind: "title", value }));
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
          disposed ||
            (embedded || (viewColumn = column2 ?? viewColumn),
            launch(),
            write({ kind: "reveal", preserveFocus }));
        },
        dispose() {
          disposed ||
            ((disposed = !0),
            (active = !1),
            (queue = []),
            serializerListeners.delete(updateSerializer),
            webviewPanels2.delete(host),
            embedded && launched && sendToTab("dispose"),
            child?.stdin.end(),
            closed.fire(),
            closed.dispose(),
            messages.dispose(),
            changed.dispose());
        },
      };
    return (
      webviewPanels2.set(host, (event) =>
        owner
          ? commandLog2.run(owner, () => receive(event))
          : commandLog2.exit(() => receive(event)),
      ),
      queueMicrotask(launch),
      panel
    );
  }
  function registerWebviewViewProvider2(id, provider) {
    let owner = extensions2.get(ownerId() ?? ""),
      title =
        Object.values(owner.metadata.packageJSON.contributes?.views ?? {})
          .flat()
          .find((view) => view.id === id)?.name ?? id,
      panel,
      focus = getApi().commands.registerCommand(`${id}.focus`, async (options) => {
        if (panel) return panel.reveal(void 0, options?.preserveFocus);
        let current2 = (panel = createWebviewPanel2(id, title, { viewColumn: -1 }, {})),
          visibility = new EventEmitter2(),
          source = new CancellationTokenSource2(),
          visible = current2.visible;
        (current2.onDidChangeViewState(() => {
          visible !== current2.visible && ((visible = current2.visible), visibility.fire());
        }),
          current2.onDidDispose(() => {
            (panel === current2 && (panel = void 0),
              source.cancel(),
              source.dispose(),
              visibility.dispose());
          }));
        let view = {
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
          show: (preserve) => current2.reveal(void 0, preserve),
        };
        try {
          await provider.resolveWebviewView(view, { state: void 0 }, source.token);
        } catch (error) {
          throw (current2.dispose(), error);
        }
      });
    return new Disposable2(() => {
      (focus.dispose(), panel?.dispose());
    });
  }
  return {
    webviewPanels: webviewPanels2,
    webviewSerializers: webviewSerializers2,
    restorePanel: restorePanel2,
    createWebviewPanel: createWebviewPanel2,
    registerWebviewPanelSerializer: registerWebviewPanelSerializer2,
    registerWebviewViewProvider: registerWebviewViewProvider2,
  };
}
function isEdit(event) {
  return (
    "undo" in event &&
    "redo" in event &&
    typeof event.undo == "function" &&
    typeof event.redo == "function"
  );
}
var customProviders = new Map(),
  customViews = new Map(),
  customDocuments = new Map(),
  nextCustomView = 0,
  customChanges = new EventEmitter(),
  customSaves = new EventEmitter();
function registerCustomEditorProvider(type, provider, options = {}) {
  if (customProviders.has(type)) throw Error(`Duplicate custom editor ${type}`);
  let owner = commandLog.getStore();
  if (!owner) throw Error("Missing custom editor owner");
  let entry = { owner, provider, options },
    subscription =
      "resolveCustomTextEditor" in provider
        ? void 0
        : provider.onDidChangeCustomDocument?.((event) => {
            for (let promise of customDocuments.values())
              promise.then(
                (doc) => {
                  if (doc.entry !== entry || doc.document !== event.document) return;
                  let before = doc.version;
                  ((doc.version = ++doc.serial),
                    (doc.redo = []),
                    isEdit(event)
                      ? doc.undo.push({ event, before, after: doc.version })
                      : (doc.undo = []),
                    publishCustom(doc),
                    typeof provider.backupCustomDocument == "function" &&
                      queueCustom(doc, () => backupCustom(doc)).catch(customError));
                },
                () => {},
              );
          });
  return (
    customProviders.set(type, entry),
    languageSession?.publishCommands(),
    new Disposable(() => {
      customProviders.get(type) === entry &&
        (customProviders.delete(type), subscription?.dispose(), languageSession?.publishCommands());
    })
  );
}
function customError(e) {
  return api.window.showErrorMessage(e instanceof Error ? e.message : String(e));
}
function queueCustom(doc, fn) {
  let next = doc.pending.then(() => commandLog.run(doc.entry.owner, fn));
  return ((doc.pending = next.catch(() => {})), next);
}
function dirtyCustom(doc) {
  return doc.text ? doc.document.isDirty : doc.version !== doc.saved;
}
function publishCustom(doc) {
  for (let view of doc.views)
    windowEvent({ kind: "custom", action: "update", handle: view.handle, dirty: dirtyCustom(doc) });
}
async function clearBackup(doc) {
  let old = doc.backup;
  (await doc.storage.update(doc.backupKey, void 0), (doc.backup = void 0), await old?.delete());
}
async function backupCustom(doc) {
  if (!dirtyCustom(doc)) return clearBackup(doc);
  let dir = resolve(doc.directory, "custom-backups");
  await localFiles.mkdir(dir, { recursive: !0 });
  let destination = Uri.file(resolve(dir, panelUUID()));
  if (doc.text || !doc.provider.backupCustomDocument)
    throw Error("Custom editor does not support backups");
  let backup = await doc.provider.backupCustomDocument(doc.document, { destination }, doc.token),
    old = doc.backup;
  (await doc.storage.update(doc.backupKey, backup.id),
    (doc.backup = backup),
    old?.id !== backup.id && (await old?.delete()));
}
async function loadCustom(entry, type, uri, key) {
  let { provider, owner } = entry,
    context = extensions.get(owner)?.customContext;
  if (!context) throw Error(`Custom editor extension is not active: ${owner}`);
  let storage = context.globalState,
    backupKey = `dotdir.backup.${key}`,
    savedBackup = storage.get(backupKey),
    backupId = typeof savedBackup == "string" ? savedBackup : void 0,
    source = new CancellationTokenSource(),
    content =
      "resolveCustomTextEditor" in provider
        ? { text: !0, provider, document: await managedOpenTextDocument(uri) }
        : {
            text: !1,
            provider,
            document: await provider.openCustomDocument(
              uri,
              { backupId, untitledDocumentData: void 0 },
              source.token,
            ),
          };
  return {
    entry,
    type,
    uri,
    key,
    ...content,
    storage,
    backupKey,
    directory:
      context.globalStorageUri?.fsPath ??
      resolve(
        commandConfiguration.storage,
        "..",
        "custom",
        createHash("sha256").update(owner).digest("hex"),
      ),
    source,
    token: source.token,
    views: new Set(),
    pending: Promise.resolve(),
    undo: [],
    redo: [],
    version: 0,
    serial: 0,
    saved: !content.text && backupId ? -1 : 0,
  };
}
async function openCustom(type, uri, options = {}) {
  if (!customProviders.has(type)) {
    let owner = [...extensions.values()].find((record) =>
      record.metadata.packageJSON.contributes?.customEditors?.some(
        (editor) => editor.viewType === type,
      ),
    );
    owner && (await activatePackage(owner, extensions.get(commandLog.getStore() ?? "")));
  }
  let entry = customProviders.get(type);
  if (!entry) throw Error(`Custom editor unavailable: ${type}`);
  if (commandLog.getStore() !== entry.owner)
    return commandLog.run(entry.owner, () => openCustom(type, uri, options));
  let key = JSON.stringify([type, uri.toString()]);
  customDocuments.has(key) ||
    customDocuments.set(
      key,
      loadCustom(entry, type, uri, key).catch((e) => {
        throw (customDocuments.delete(key), e);
      }),
    );
  let doc = await customDocuments.get(key),
    column = options.viewColumn ?? 1,
    existing = [...doc.views].find(
      (v) =>
        (!doc.text && !entry.options.supportsMultipleEditorsPerDocument) ||
        (!options.newView && v.column === column),
    );
  if (existing) {
    (windowEvent({
      kind: "custom",
      action: "reveal",
      handle: existing.handle,
      pin: options.preview === !1,
      oppositeSource: options.oppositeSource,
    }),
      existing.panel.reveal());
    return;
  }
  doc.text &&
    (await managedShowTextDocument(doc.document, {
      viewColumn: column,
      preview: !1,
      preserveFocus: !0,
    }));
  let handle = ++nextCustomView,
    panel = commandLog.run(entry.owner, () =>
      createWebviewPanel(type, basename(uri.fsPath), column, {
        ...entry.options.webviewOptions,
        dotdirCustom: handle,
      }),
    ),
    view = { doc, panel, handle, column };
  (customViews.set(handle, view),
    doc.views.add(view),
    (panel.requestClose = () => customAction(handle, "close")),
    panel.onDidDispose(() => {
      (customViews.delete(handle),
        doc.views.delete(view),
        windowEvent({ kind: "custom", action: "closed", handle }),
        doc.views.size ||
          queueCustom(doc, async () => {
            doc.views.size ||
              (customDocuments.delete(key),
              doc.source.cancel(),
              doc.source.dispose(),
              doc.text || doc.document.dispose());
          }).catch(customError));
    }));
  try {
    let provider = doc.text ? void 0 : doc.provider,
      initialDirty = dirtyCustom(doc);
    (customViews.has(handle) &&
      windowEvent({
        kind: "custom",
        action: "open",
        viewType: type,
        handle,
        path: uri.fsPath,
        column,
        preview: options.preview !== !1,
        oppositeSource: options.oppositeSource,
        dirty: initialDirty,
        text: doc.text,
        editable: doc.text || !!provider?.saveCustomDocument,
        backup: !!provider?.backupCustomDocument,
        multiple: doc.text || !!entry.options.supportsMultipleEditorsPerDocument,
      }),
      doc.text
        ? await doc.provider.resolveCustomTextEditor(doc.document, panel, doc.token)
        : await doc.provider.resolveCustomEditor(doc.document, panel, doc.token),
      dirtyCustom(doc) !== initialDirty && publishCustom(doc));
  } catch (e) {
    throw (panel.dispose(), e);
  }
}
async function customAction(handle, action) {
  let view = customViews.get(handle);
  if (!view) return;
  let { doc, panel, column } = view,
    { token } = doc;
  if (action === "show") {
    panel.reveal();
    return;
  }
  if (action === "another") {
    await openCustom(doc.type, doc.uri, {
      viewColumn: column === 1 ? 2 : 1,
      preview: !1,
      newView: !0,
    }).catch(customError);
    return;
  }
  return queueCustom(doc, async () => {
    if (!doc.views.has(view)) return;
    if (action === "close" || action === "detach") {
      if (!doc.text && doc.views.size === 1 && dirtyCustom(doc)) {
        let answer = await api.window.showWarningMessage(
          `Save changes to ${panel.title} before closing?`,
          "Save",
          "Discard",
          "Cancel",
        );
        if (answer === "Save") {
          if ((await save(), dirtyCustom(doc))) return;
        } else if (answer === "Discard") await clearBackup(doc);
        else return;
      }
      panel.dispose();
      return;
    }
    async function save() {
      if (doc.text) {
        if (!(await doc.document.save())) throw Error("The text document was not saved.");
        return;
      }
      let version = doc.version;
      if (doc.text || !doc.provider.saveCustomDocument)
        throw Error("This custom editor does not support saveCustomDocument");
      (await doc.provider.saveCustomDocument(doc.document, token),
        (doc.saved = version),
        dirtyCustom(doc) || (await clearBackup(doc)));
    }
    if (action === "save") await save();
    else if (action === "saveAs") {
      let target = await api.window.showSaveDialog({ defaultUri: doc.uri });
      if (!target || Array.isArray(target)) return;
      if (doc.text || !doc.provider.saveCustomDocumentAs)
        throw Error("This custom editor does not support saveCustomDocumentAs");
      await doc.provider.saveCustomDocumentAs(doc.document, target, token);
    } else if (action === "backup") await backupCustom(doc);
    else if (action === "revert") {
      if (
        (await api.window.showWarningMessage(
          `Discard changes to ${panel.title}?`,
          "Revert",
          "Cancel",
        )) !== "Revert"
      )
        return;
      if (doc.text || !doc.provider.revertCustomDocument)
        throw Error("This custom editor does not support revertCustomDocument");
      (await doc.provider.revertCustomDocument(doc.document, token),
        (doc.undo = []),
        (doc.redo = []),
        (doc.version = doc.saved),
        await clearBackup(doc));
    } else if (action === "undo" || action === "redo") {
      let undo = action === "undo",
        from = undo ? doc.undo : doc.redo,
        to = undo ? doc.redo : doc.undo,
        edit = from.at(-1);
      if (!edit) return;
      (await edit.event[action](),
        from.pop(),
        to.push(edit),
        (doc.version = undo ? edit.before : edit.after),
        !doc.text && doc.provider.backupCustomDocument && (await backupCustom(doc)));
    }
    publishCustom(doc);
  }).catch(customError);
}
async function applyCustomText(edit) {
  if (edit.size !== 1 || edit.operations.some((op) => !op.text)) return !1;
  let [[uri, edits]] = edit.entries(),
    doc = [...customViews.values()].find(
      (v) => v.doc.text && v.doc.uri.toString() === uri.toString(),
    )?.doc;
  if (!doc?.text) return !1;
  let updated = await windowRequest({
    kind: "document",
    action: "edit",
    uri: uri.toString(),
    revision: documentRevisions.get(doc.document),
    edits: collectEditorEdits(doc.document, (builder) => {
      for (let edit2 of edits) {
        if (edit2.newText === void 0)
          throw Error("Custom text edits require plain replacement text");
        builder.replace(edit2.range, edit2.newText);
      }
    }),
  });
  return (updated && documentFromSnapshot(updated, doc.document), !!updated);
}
var DataTransferItem = class {
    constructor(value) {
      this.value = value;
    }
    async asString() {
      return typeof this.value == "string" ? this.value : JSON.stringify(this.value);
    }
    asFile() {}
  },
  DataTransfer = class {
    #entries = [];
    get size() {
      return this.#entries.length;
    }
    get(mime) {
      return this.#entries.find(([key]) => key === mime.toLowerCase())?.[1];
    }
    set(mime, item) {
      let key = mime.toLowerCase();
      ((this.#entries = this.#entries.filter(([k]) => k !== key)), this.add(key, item));
    }
    add(mime, item) {
      this.#entries.push([mime.toLowerCase(), item]);
    }
    forEach(fn, self) {
      for (let [key, item] of this) fn.call(self, item, key, this);
    }
    [Symbol.iterator]() {
      return this.#entries[Symbol.iterator]();
    }
  },
  DocumentDropOrPasteEditKind = class _DocumentDropOrPasteEditKind {
    constructor(value) {
      this.value = value;
    }
    append(...parts) {
      return new _DocumentDropOrPasteEditKind([this.value, ...parts].filter(Boolean).join("."));
    }
    contains(other) {
      return !this.value || this.value === other.value || other.value.startsWith(`${this.value}.`);
    }
    intersects(other) {
      return this.contains(other) || other.contains(this);
    }
    static Empty = new _DocumentDropOrPasteEditKind("");
    static Text = new _DocumentDropOrPasteEditKind("text");
    static TextUpdateImports = new _DocumentDropOrPasteEditKind("text.updateImports");
  },
  DocumentDropEdit = class {
    constructor(insertText, title, kind) {
      Object.assign(this, { insertText, title, kind });
    }
  },
  DocumentPasteEdit = class extends DocumentDropEdit {},
  transferTypes = {
    DataTransfer,
    DataTransferItem,
    DocumentDropEdit,
    DocumentPasteEdit,
    DocumentDropOrPasteEditKind,
    DocumentPasteTriggerKind: { Automatic: 0, PasteAs: 1 },
  },
  transferProviders = new Set(),
  transferJobs = new Map(),
  transferClipboard,
  transferPublished = "";
function publishTransfers() {
  if (!transferProviders.size && !transferPublished) return;
  let docs = (liveEditors?.visible ?? []).map(({ document }) => ({
      uri: document.uri.toString(),
      modes: [...transferProviders]
        .filter((p) => documentScore(p.selector, document) > 0)
        .map((p) => p.mode),
    })),
    key = JSON.stringify(docs);
  key !== transferPublished &&
    ((transferPublished = key), windowEvent({ kind: "transferProviders", docs }));
}
function registerTransfer(selector, registration) {
  let owner = commandLog.getStore();
  if (!owner) throw Error("Missing extension identity for transfer provider");
  let p = { ...registration, selector, owner };
  return (
    transferProviders.add(p),
    publishTransfers(),
    new Disposable(() => {
      (transferProviders.delete(p), publishTransfers());
    })
  );
}
var transferLanguages = {
  registerDocumentPasteEditProvider: (selector, provider, metadata) =>
    registerTransfer(selector, { mode: "paste", provider, metadata }),
  registerDocumentDropEditProvider: (selector, provider, metadata) =>
    registerTransfer(selector, { mode: "drop", provider, metadata }),
};
function acceptsTransfer(types, data) {
  return (
    !types ||
    types.some(
      (type) => (
        (type = type.toLowerCase()),
        [...data].some(
          ([mime, item]) =>
            type === "*/*" ||
            type === mime ||
            (type === "files" && item.asFile()) ||
            (type.endsWith("/*") && mime.startsWith(type.slice(0, -1))),
        )
      ),
    )
  );
}
function transferData(text, paths = []) {
  let data = new DataTransfer();
  if ((data.set("text/plain", new DataTransferItem(text)), paths?.length)) {
    let uris = paths.map((path) => Uri.file(path));
    data.set(
      "text/uri-list",
      new DataTransferItem(
        uris.map((u) => u.toString()).join(`\r
`),
      ),
    );
    for (let uri of uris) {
      let name = uri.path.split("/").pop(),
        mime =
          {
            png: "image/png",
            jpg: "image/jpeg",
            jpeg: "image/jpeg",
            gif: "image/gif",
            svg: "image/svg+xml",
            txt: "text/plain",
            json: "application/json",
          }[name.split(".").pop().toLowerCase()] ?? "application/octet-stream",
        file2 = { name, uri, data: async () => api.workspace.fs.readFile(uri) },
        item = new DataTransferItem(uri.toString());
      ((item.asFile = () => file2), data.add(mime, item));
    }
  }
  return data;
}
async function receiveTransfer(e) {
  let { id, mode } = e,
    existing = transferJobs.get(id);
  if (mode === "cancel") {
    (existing?.source.cancel(), existing?.source.dispose(), transferJobs.delete(id));
    return;
  }
  if (mode === "resolve") {
    if (!existing) return;
    let {
      source: source2,
      ranges: ranges2,
      document: document2,
      offers: offers2,
      baseline,
      docs: docs2,
    } = existing;
    try {
      if (!document2 || !offers2[e.index]) throw Error("Transfer offer is no longer available");
      let offer = offers2[e.index],
        resolved = await commandLog.run(offer.owner, offer.resolve),
        changes = new WorkspaceEdit();
      if (
        resolved.additionalEdit &&
        (!(resolved.additionalEdit instanceof WorkspaceEdit) ||
          resolved.additionalEdit.operations.some((op) => !op.text))
      )
        throw Error("File operations in transfer edits are unavailable");
      for (let [uri, edits] of resolved.additionalEdit?.entries() ?? []) changes.set(uri, edits);
      for (let range of ranges2) {
        let text = resolved.insertText;
        typeof text == "string"
          ? changes.replace(document2.uri, range, text)
          : changes.set(document2.uri, [{ range, snippet: text }]);
      }
      let files = await workspaceFiles(changes, docs2, baseline);
      source2.token.isCancellationRequested || windowEvent({ kind: "transferResult", id, files });
    } catch (error) {
      source2.token.isCancellationRequested ||
        windowEvent({
          kind: "transferResult",
          id,
          error: error instanceof Error ? error.message : String(error),
        });
    }
    return;
  }
  let document = liveEditors?.visible.find((x) => x.document.uri.toString() === e.uri)?.document,
    providers = [...transferProviders].filter(
      (p) =>
        document &&
        p.mode === (mode === "copy" ? "paste" : mode) &&
        documentScore(p.selector, document) > 0,
    ),
    ranges = e.ranges.map((r) => new Range(asPoint(r.start), asPoint(r.end))),
    data = transferData(e.text, e.paths),
    source = new CancellationTokenSource(),
    token = source.token;
  if (mode === "copy") {
    transferClipboard?.source.cancel();
    let ready = (async () => {
      for (let p of providers)
        try {
          if (!document || p.mode !== "paste") continue;
          await commandLog.run(p.owner, () =>
            p.provider.prepareDocumentPaste?.(document, ranges, data, token),
          );
        } catch (error) {
          console.warn(error);
        }
      return data;
    })();
    transferClipboard = { id, source, ready };
    return;
  }
  let docs = new Map(
    knownTextDocuments(languageSession?.documents.values() ?? []).map((d) => [d.uri.toString(), d]),
  );
  document && docs.set(e.uri, document);
  let offers = [];
  if (
    (transferJobs.set(id, {
      source,
      ranges,
      document,
      offers,
      docs,
      baseline: workspaceBaseline(docs),
    }),
    mode === "paste" && e.copy && transferClipboard?.id === e.copy)
  )
    for (let [key, item] of await transferClipboard.ready) data.set(key, item);
  for (let p of providers) {
    if (token.isCancellationRequested) return;
    if (!document) continue;
    let types = p.mode === "paste" ? p.metadata?.pasteMimeTypes : p.metadata?.dropMimeTypes;
    if (acceptsTransfer(types, data))
      try {
        if (p.mode === "paste") {
          let edits = await commandLog.run(p.owner, () =>
            p.provider.provideDocumentPasteEdits?.(
              document,
              ranges,
              data,
              { only: void 0, triggerKind: 0 },
              token,
            ),
          );
          for (let edit of [edits ?? []].flat())
            offers.push({
              owner: p.owner,
              edit,
              resolve: async () =>
                (await p.provider.resolveDocumentPasteEdit?.(edit, token)) ?? edit,
            });
        } else if (ranges.length) {
          let edits = await commandLog.run(p.owner, () =>
            p.provider.provideDocumentDropEdits(document, ranges[0].start, data, token),
          );
          for (let edit of [edits ?? []].flat())
            offers.push({
              owner: p.owner,
              edit,
              resolve: async () =>
                (await p.provider.resolveDocumentDropEdit?.(edit, token)) ?? edit,
            });
        }
      } catch (error) {
        console.warn(error);
      }
  }
  token.isCancellationRequested ||
    windowEvent({
      kind: "transferOffers",
      id,
      offers: offers.map(({ owner, edit }) => ({
        title: edit.title || owner,
        kind: edit.kind?.value,
        yields: edit.yieldTo?.map((k) => k.value) ?? [],
      })),
    });
}
var nextUntitledDocument = 0,
  managedDocuments = new Map(),
  documentOpened = new EventEmitter(),
  documentClosed = new EventEmitter(),
  tabDocuments = new Set();
function closeManagedDocument(key, document = managedDocuments.get(key)?.deref()) {
  (managedDocuments.delete(key),
    !(!document || document.isClosed) &&
      (Object.assign(document, { isClosed: !0, isDirty: !1 }), documentClosed.fire(document)));
}
var documentRevisions = new WeakMap(),
  collectedDocuments = new FinalizationRegistry(({ key, ref }) => {
    (ref.lease && windowEvent({ kind: "document", action: "release", id: 0, lease: ref.lease }),
      managedDocuments.get(key) === ref && managedDocuments.delete(key));
  });
function getLanguages() {
  return windowRequest({ kind: "document", action: "languages" });
}
async function setTextDocumentLanguage(document, language) {
  if (document.isClosed) throw new Error("Document is closed");
  let snapshot = await windowRequest({
    kind: "document",
    action: "setLanguage",
    uri: document.uri.toString(),
    language,
  });
  return documentFromSnapshot(snapshot, document, !0);
}
function documentFromSnapshot(snapshot, existing, switching = !1) {
  if (existing && !(existing instanceof TextDocument))
    throw new TypeError("Expected a managed text document");
  let uri = Uri.parse(snapshot.uri),
    key = uri.toString(),
    document =
      existing ?? managedDocuments.get(key)?.deref() ?? new TextDocument({ ...snapshot, uri });
  document.encoding = snapshot.encoding ?? document.encoding;
  let history = snapshot.history,
    reason =
      history && history.from === documentRevisions.get(document)
        ? changeReason(history.action)
        : void 0;
  if (
    (documentRevisions.set(document, snapshot.revision),
    !switching && languageSession?.documents.get(key) === document)
  )
    return document;
  let languageId = snapshot.languageId ?? "plaintext",
    changedLanguage = document.languageId !== languageId;
  changedLanguage && (languageSession?.close ?? documentClosed).fire(document);
  let old = document.text,
    saved = document.isDirty && !snapshot.isDirty,
    range =
      old !== snapshot.text
        ? new Range(new Position(0, 0), document.positionAt(old.length))
        : void 0;
  if (
    ((document.version !== snapshot.version || document.text !== snapshot.text) &&
      document.update(snapshot.text, snapshot.version),
    Object.assign(document, {
      uri,
      fileName: snapshot.fileName,
      languageId,
      isUntitled: uri.scheme === "untitled",
      isDirty: snapshot.isDirty,
    }),
    range &&
      customChanges.fire({
        document,
        reason,
        contentChanges: [{ range, rangeOffset: 0, rangeLength: old.length, text: snapshot.text }],
      }),
    saved && customSaves.fire(document),
    managedDocuments.get(key)?.deref() !== document)
  ) {
    let ref = new WeakRef(document);
    (managedDocuments.set(key, ref),
      collectedDocuments.register(document, { key, ref }),
      changedLanguage || documentOpened.fire(document));
  }
  return (
    changedLanguage && (languageSession?.open ?? documentOpened).fire(document),
    snapshot.lease && (managedDocuments.get(key).lease = snapshot.lease),
    document
  );
}
function knownTextDocuments(documents) {
  let result = new Map();
  for (let [key, ref] of managedDocuments) {
    let document = ref.deref();
    document && !document.isClosed && result.set(key, document);
  }
  for (let document of documents) result.set(document.uri.toString(), document);
  return [...result.values()];
}
var commandContentProviders = new Map();
function registerTextDocumentContentProvider(scheme, provider) {
  return registerOwnedProvider(commandContentProviders, scheme, provider, "Content provider");
}
async function transcode(encode, content, options = {}) {
  let result = await windowRequest({
    kind: "document",
    action: "transcode",
    encode,
    content: encode ? content : Buffer.from(content).toString("base64"),
    encoding: options.encoding,
    uri: options.uri?.toString(),
  });
  return encode ? Uint8Array.from(Buffer.from(result, "base64")) : result;
}
async function managedOpenTextDocument(value = {}, options = {}) {
  let uri, content, language;
  typeof value == "string"
    ? (uri = Uri.file(value))
    : "scheme" in value
      ? (uri = value)
      : ((uri = Uri.from({
          scheme: "untitled",
          path: `Untitled-${++nextUntitledDocument}`,
          query: String(process.pid),
        })),
        ({ content, language } = value));
  let provider = commandContentProviders.get(uri.scheme)?.provider;
  if (provider) {
    let text = await provider.provideTextDocumentContent(uri, new CancellationTokenSource().token);
    return new TextDocument({
      fileName: uri.fsPath,
      uri,
      text,
      version: 1,
      languageId: "plaintext",
    });
  }
  let snapshot = await windowRequest({
    kind: "document",
    action: "open",
    uri: uri.toString(),
    content,
    language,
    encoding:
      options.encoding ??
      (typeof value == "object" && "encoding" in value ? value.encoding : void 0),
  });
  return documentFromSnapshot(snapshot);
}
async function managedShowTextDocument(value, options = {}, preserveFocus) {
  let document = value instanceof TextDocument ? value : await managedOpenTextDocument(value);
  typeof options == "number" && (options = { viewColumn: options, preserveFocus });
  let snapshot = await windowRequest({
    kind: "document",
    action: "show",
    uri: document.uri.toString(),
    column: options.viewColumn ?? -1,
    preview: options.preview !== !1,
    preserveFocus: !!options.preserveFocus,
    selection: options.selection,
  });
  return (
    documentFromSnapshot(snapshot, document),
    liveEditors?.visible.find(
      (e) => e.document.uri.toString() === snapshot.uri && e.viewColumn === snapshot.column,
    ) ?? managedEditor(document, snapshot)
  );
}
function snippetVariables(document, range, index) {
  let file2 = document.uri.fsPath,
    name = file2.split(/[\\/]/).pop(),
    line = range.start.line;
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
    CURSOR_NUMBER: String(index + 1),
  };
}
async function insertSnippet(snippet, locations, options = {}) {
  let document = this.document,
    uri = document.uri.toString(),
    fresh = await windowRequest({ kind: "document", action: "open", uri });
  if (!fresh || fresh.text !== document.getText()) return !1;
  let editor = liveEditors?.visible.find((e) => e.document.uri.toString() === uri),
    entries = [locations ?? editor?.selections ?? this.selections]
      .flat()
      .map((r) => ("start" in r ? r : new Range(r, r)))
      .map((range, i) => ({ range, vars: snippetVariables(document, range, i) })),
    updated = await windowRequest({
      kind: "document",
      action: "snippet",
      uri,
      revision: fresh.revision,
      source: snippet.value,
      entries,
      before: options.undoStopBefore !== !1,
      after: options.undoStopAfter !== !1,
    });
  return (updated && documentFromSnapshot(updated, document), !!updated);
}
var optionSnapshots = new WeakMap();
function setEditorOptions(editor, values) {
  windowRequest({
    kind: "document",
    action: "options",
    uri: editor.document.uri.toString(),
    values,
  }).catch(console.error);
}
function editorOptions(editor) {
  let visible = liveEditors?.visible.find(
    (e) => e.document.uri.toString() === editor.document.uri.toString(),
  );
  return new Proxy(
    { ...optionSnapshots.get(visible ?? editor) },
    {
      set(target, key, value) {
        return (setEditorOptions(editor, { [key]: value }), Reflect.set(target, key, value));
      },
    },
  );
}
function revealRange(range, alignment = 0) {
  windowRequest({
    kind: "document",
    action: "reveal",
    uri: this.document.uri.toString(),
    range,
    alignment,
  }).catch(console.error);
}
function managedEditor(document, snapshot) {
  let editor = {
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
      new Position(snapshot.active.line, snapshot.active.character),
    ),
    get selections() {
      return [this.selection];
    },
    async edit(callback) {
      let running = languageSession?.commandRequest ? languageSession.editor : current?.editor;
      if (
        running &&
        running !== this &&
        running.document.uri.toString() === document.uri.toString()
      )
        return running.edit(callback);
      let edits = collectEditorEdits(document, callback);
      if (!edits.length) return !0;
      let updated = await windowRequest({
        kind: "document",
        action: "edit",
        uri: document.uri.toString(),
        revision: documentRevisions.get(document),
        edits,
      });
      return (updated && documentFromSnapshot(updated, document), !!updated);
    },
  };
  return (optionSnapshots.set(editor, snapshot.options), editor);
}
async function managedSave(uri, saveAs = !1, source) {
  if (uri.scheme !== "file" && uri.scheme !== "untitled") return;
  let target = await windowRequest({
    kind: "document",
    action: "save",
    uri: uri.toString(),
    saveAs,
  });
  if (!target) return;
  let original = source ?? managedDocuments.get(uri.toString())?.deref();
  return target.uri !== uri.toString()
    ? (closeManagedDocument(uri.toString(), original), documentFromSnapshot(target).uri)
    : documentFromSnapshot(target, original).uri;
}
async function managedSaveAll(includeUntitled = !1) {
  let uris = await windowRequest({ kind: "document", action: "dirty", includeUntitled }),
    saved = !0;
  for (let uri of uris) (await managedSave(Uri.parse(uri))) || (saved = !1);
  return saved;
}
async function pickPaths(save, options = {}) {
  let {
    defaultUri,
    filters,
    title,
    openLabel,
    saveLabel,
    canSelectFiles,
    canSelectFolders,
    canSelectMany,
  } = options;
  if (defaultUri && defaultUri.scheme !== "file")
    throw new Error("Native pickers require a local defaultUri");
  let paths = await windowRequest({
    kind: "document",
    action: "pickPaths",
    save,
    directory: defaultUri?.fsPath,
    filters: filters ?? {},
    title: title ?? (save ? saveLabel : openLabel),
    files: canSelectFiles ?? !canSelectFolders,
    folders: !!canSelectFolders,
    multiple: !!canSelectMany,
  });
  if (!paths?.length) return;
  let uris = paths.map((path) => Uri.file(path));
  return save ? uris[0] : uris;
}
var TabInputText = class {
    constructor(uri) {
      this.uri = uri;
    }
  },
  TabInputTextDiff = class {
    constructor(original, modified) {
      ((this.original = original), (this.modified = modified));
    }
  },
  TabInputNotebook = class {
    constructor(uri, notebookType) {
      ((this.uri = uri), (this.notebookType = notebookType));
    }
  },
  TabInputWebview = class {
    constructor(viewType) {
      this.viewType = viewType;
    }
  },
  TabInputCustom = class {
    constructor(uri, viewType) {
      ((this.uri = uri), (this.viewType = viewType));
    }
  },
  editorEvents = Object.fromEntries(
    ["diff", "options", "active", "visible", "selection", "ranges", "tabs", "groups", "column"].map(
      (key) => [key, new EventEmitter()],
    ),
  );
function changesFor() {
  return { opened: [], closed: [], changed: [] };
}
var liveGroups = {
    all: [],
    activeTabGroup: void 0,
    onDidChangeTabs: editorEvents.tabs.event,
    onDidChangeTabGroups: editorEvents.groups.event,
  },
  liveEditors,
  liveTabs = new Map(),
  asPoint = (p) => new Position(p.line, p.character),
  sameItems = (a, b) => a.length === b.length && a.every((v, i) => v === b[i]);
function legacyChanges(changes) {
  let side = ({ startLineNumber: start, endLineNumberExclusive: end }) =>
    start === end ? [start - 1, 0] : [start, end - 1];
  return changes.map((change) => {
    let [originalStartLineNumber, originalEndLineNumber] = side(change.original),
      [modifiedStartLineNumber, modifiedEndLineNumber] = side(change.modified);
    return {
      originalStartLineNumber,
      originalEndLineNumber,
      modifiedStartLineNumber,
      modifiedEndLineNumber,
    };
  });
}
function updateEditors({ panes, active }) {
  let previous = liveEditors;
  previous || (liveGroups.all = []);
  let groups = liveGroups.all,
    next = new Map(),
    visible = [],
    pending = [],
    tabs = changesFor(),
    changes = changesFor();
  for (let [index, items] of panes.entries()) {
    let group = groups[index];
    group ||
      ((group = groups[index] = { viewColumn: index + 1, tabs: [] }), changes.opened.push(group));
    let before = group.tabs;
    group.tabs = [];
    for (let item of items) {
      let old = liveTabs.get(item.id),
        tab = old?.tab ?? {
          group,
          label: item.label,
          isActive: item.active,
          isDirty: item.dirty,
          isPreview: item.preview,
          isPinned: !1,
          input: void 0,
        },
        flags = JSON.stringify([
          index,
          group.tabs.length,
          item.label,
          item.uri,
          item.viewType,
          item.webviewType,
          item.active,
          item.dirty,
          item.preview,
        ]);
      if (
        (old ? old.flags !== flags && tabs.changed.push(tab) : tabs.opened.push(tab),
        item.webviewType)
      )
        (!(tab.input instanceof TabInputWebview) || tab.input.viewType !== item.webviewType) &&
          (tab.input = new TabInputWebview(item.webviewType));
      else if (tab.input?.uri?.toString() !== item.uri || tab.input?.viewType !== item.viewType) {
        let uri = item.uri && Uri.parse(item.uri);
        tab.input = uri
          ? item.viewType
            ? new TabInputCustom(uri, item.viewType)
            : new TabInputText(uri)
          : void 0;
      }
      (Object.assign(tab, {
        label: item.label,
        group,
        isActive: item.active,
        isDirty: item.dirty,
        isPreview: item.preview,
        isPinned: !1,
      }),
        group.tabs.push(tab));
      let state = { tab, flags };
      if ((next.set(item.id, state), !item.selections || !item.uri)) continue;
      let synced = languageSession?.documents.get(item.uri),
        document = item.snapshot
          ? documentFromSnapshot(
              item.snapshot,
              synced ??
                (old?.editor?.document.uri.toString() === item.uri ? old.editor.document : void 0),
            )
          : old?.editor?.document;
      if (!document || (!old?.editor && !item.snapshot)) continue;
      document.isDirty = item.dirty;
      let editor = (state.editor =
          old?.editor?.document === document ? old.editor : managedEditor(document, item.snapshot)),
        column = index + 1;
      if (
        (editor.viewColumn !== column &&
          old?.editor &&
          pending.push(() => editorEvents.column.fire({ textEditor: editor, viewColumn: column })),
        (editor.viewColumn = column),
        (state.diff = JSON.stringify([item.diff, item.revision])),
        state.diff !== old?.diff &&
          (item.diff || editor.diffInformation) &&
          ((editor.diffInformation = item.diff
            ? [
                {
                  ...item.diff,
                  original: Uri.parse(item.diff.original),
                  modified: Uri.parse(item.diff.modified),
                  documentVersion: document.version,
                },
              ]
            : void 0),
          pending.push(() =>
            editorEvents.diff.fire({ textEditor: editor, diffInformation: editor.diffInformation }),
          )),
        (state.options = JSON.stringify(item.options)),
        optionSnapshots.set(editor, item.options),
        old?.editor === editor &&
          old.options !== state.options &&
          pending.push(() =>
            editorEvents.options.fire({ textEditor: editor, options: { ...item.options } }),
          ),
        (state.selection = JSON.stringify(item.selections)),
        (state.ranges = JSON.stringify(item.ranges)),
        state.selection !== old?.selection || editor !== old?.editor)
      ) {
        let selections = item.selections.map(
          (s) => new Selection(asPoint(s.anchor), asPoint(s.active)),
        );
        ((editor.selection = selections[0]),
          Object.defineProperty(editor, "selections", { configurable: !0, value: selections }),
          pending.push(() =>
            editorEvents.selection.fire({ textEditor: editor, selections, kind: void 0 }),
          ));
      }
      if (state.ranges !== old?.ranges || editor !== old?.editor) {
        let visibleRanges = (editor.visibleRanges = (item.ranges ?? []).map(
          (r) => new Range(asPoint(r.start), asPoint(r.end)),
        ));
        pending.push(() => editorEvents.ranges.fire({ textEditor: editor, visibleRanges }));
      }
      visible.push(editor);
    }
    let selected = group.tabs.find((t) => t.isActive);
    (!changes.opened.includes(group) &&
      (group.activeTab !== selected ||
        group.isActive !== (index === active) ||
        !sameItems(before, group.tabs)) &&
      changes.changed.push(group),
      (group.activeTab = selected),
      (group.isActive = index === active));
  }
  for (let [id, old] of liveTabs) next.has(id) || tabs.closed.push(old.tab);
  for (let old of liveTabs.values()) {
    let editor = old.editor;
    editor?.diffInformation &&
      !visible.includes(editor) &&
      ((editor.diffInformation = void 0),
      pending.push(() => editorEvents.diff.fire({ textEditor: editor, diffInformation: void 0 })));
  }
  liveTabs = next;
  let previousDocuments = tabDocuments;
  tabDocuments = new Set(
    [...next.values()].map(({ tab }) => tab.input?.uri?.toString()).filter((uri) => !!uri),
  );
  for (let key of previousDocuments) tabDocuments.has(key) || closeManagedDocument(key);
  ((liveGroups.activeTabGroup = groups[active]),
    (liveEditors = { visible, active: visible.find((e) => e.viewColumn === active + 1) }),
    (changes.opened.length || changes.changed.length) && editorEvents.groups.fire(changes),
    (tabs.opened.length || tabs.closed.length || tabs.changed.length) &&
      editorEvents.tabs.fire(tabs),
    sameItems(previous?.visible ?? [], visible) ||
      (languageSession?.visibleEditorsChanged ?? editorEvents.visible).fire(visible),
    previous?.active !== liveEditors.active &&
      (languageSession?.active ?? editorEvents.active).fire(liveEditors.active));
  for (let emit of pending) emit();
  (publishTransfers(),
    languageSession || publishCommandProviders(),
    (languageSession || commandProviders.size || interactions.size) && refreshInteractions());
}
var decorationTypes = new Map(),
  nextDecoration = 0;
function createTextEditorDecorationType(options = {}) {
  let key = `dotdir-decoration-${++nextDecoration}`;
  return (
    decorationTypes.set(key, options),
    {
      key,
      dispose() {
        decorationTypes.delete(key) && windowEvent({ kind: "decorations", key });
      },
    }
  );
}
function setDecorations(type, entries) {
  let key = type.key,
    style = decorationTypes.get(key);
  if (!style) return;
  let ranges = entries.map((entry) => ({
    range: "range" in entry ? entry.range : entry,
    hover: [("hoverMessage" in entry ? entry.hoverMessage : void 0) ?? []]
      .flat()
      .map((m) => (typeof m == "string" ? m : m.value)).join(`

`),
  }));
  windowEvent({
    kind: "decorations",
    key,
    uri: this.document.uri.toString(),
    data: {
      style,
      ranges,
      version: this.document.version,
      revision: documentRevisions.get(this.document),
    },
  });
}
import { isDeepStrictEqual } from "node:util";
function isRecord(value) {
  return value !== null && typeof value == "object" && !Array.isArray(value);
}
function changedWorkspaceSettings(
  previous = {},
  next = {},
  emitter,
  defaults = {},
  overrides = {},
  restricted = [],
  workspace,
) {
  let changes = [];
  function compare(old, current2, languages) {
    for (let key of new Set([...Object.keys(old), ...Object.keys(current2)]))
      if (!isDeepStrictEqual(old[key], current2[key]))
        if (!languages && key.startsWith("[") && key.endsWith("]"))
          compare(
            isRecord(old[key]) ? old[key] : {},
            isRecord(current2[key]) ? current2[key] : {},
            key.slice(1, -1).split("]["),
          );
        else {
          let effective = (layer, lang) =>
            getConfiguration(
              key,
              defaults,
              workspace === void 0 ? overrides : layer,
              workspace ?? layer,
              lang,
              void 0,
              restricted,
            ).get("");
          (languages ?? [void 0]).some(
            (lang) => !isDeepStrictEqual(effective(previous, lang), effective(next, lang)),
          ) && changes.push({ key, languages });
        }
  }
  return (
    compare(previous, next),
    changes.length
      ? (emitter.fire({
          affectsConfiguration(section, scope) {
            return changes.some(
              ({ key, languages }) =>
                (!scope ||
                  !("languageId" in scope) ||
                  !scope.languageId ||
                  !languages ||
                  languages.includes(scope.languageId)) &&
                (section === key || key.startsWith(`${section}.`) || section.startsWith(`${key}.`)),
            );
          },
        }),
        !0)
      : !1
  );
}
function configurationUpdate(key, value, target, language) {
  if (![void 0, null, !1, !0, 1, 2, 3].includes(target))
    throw new Error("Invalid configuration target");
  return {
    global: target === !0 || target === 1,
    update: { key, value, remove: value === void 0, language },
  };
}
function getConfiguration(
  section,
  defaults = {},
  overrides = {},
  workspace = {},
  language,
  update,
  restricted = [],
) {
  if (restricted.length) {
    let allowed = (entries, prefix) => {
      let result2 = [];
      for (let [key, value] of Object.entries(entries)) {
        let name = prefix + key;
        !prefix && key.startsWith("[") && key.endsWith("]") && isRecord(value)
          ? result2.push([key, allowed(value, "")])
          : restricted.some((id) => name === id || name.startsWith(`${id}.`)) ||
            (restricted.some((id) => id.startsWith(`${name}.`))
              ? isRecord(value) && result2.push([key, allowed(value, `${name}.`)])
              : result2.push([key, value]));
      }
      return Object.fromEntries(result2);
    };
    workspace = allowed(workspace, "");
  }
  function merge(prior, next) {
    if (!isRecord(prior) || !isRecord(next)) return structuredClone(next);
    let merged = { ...prior };
    for (let [key, value] of Object.entries(next))
      Object.defineProperty(merged, key, {
        value: merge(Object.hasOwn(merged, key) ? merged[key] : void 0, value),
        enumerable: !0,
        configurable: !0,
        writable: !0,
      });
    return merged;
  }
  let languageValues = (layer) => {
      if (!language) return {};
      let single = `[${language}]`,
        result2 = {};
      for (let [key, block] of Object.entries(layer))
        key !== single &&
          key.startsWith("[") &&
          key.endsWith("]") &&
          key.slice(1, -1).split("][").includes(language) &&
          isRecord(block) &&
          (result2 = merge(result2, block));
      return isRecord(layer[single]) ? merge(result2, layer[single]) : result2;
    },
    values = Object.create(null),
    layers = [defaults, overrides, workspace],
    scoped = layers.map(languageValues);
  for (let layer of [...layers, ...scoped])
    for (let [key, value] of Object.entries(layer))
      (section &&
        key !== section &&
        !key.startsWith(`${section}.`) &&
        !section.startsWith(`${key}.`)) ||
        (values[key] = merge(values[key], value));
  function valueFor(key) {
    if (Object.hasOwn(values, key)) return values[key];
    for (let dot = key.lastIndexOf("."); dot > 0; dot = key.lastIndexOf(".", dot - 1)) {
      let ancestor = key.slice(0, dot);
      if (!Object.hasOwn(values, ancestor)) continue;
      let value = values[ancestor];
      for (let part of key.slice(dot + 1).split(".")) {
        if (!isRecord(value) || !Object.hasOwn(value, part)) return;
        value = value[part];
      }
      return value;
    }
    let prefix = key ? `${key}.` : "",
      result2 = {};
    for (let [name, value] of Object.entries(values)) {
      if (!name.startsWith(prefix)) continue;
      let parts = name.slice(prefix.length).split(".");
      if (parts.some((part) => ["__proto__", "constructor", "prototype"].includes(part))) continue;
      let last = parts.pop(),
        object = result2;
      for (let part of parts) {
        let nested = object[part];
        object = Object.hasOwn(object, part) && isRecord(nested) ? nested : (object[part] = {});
      }
      object[last] = structuredClone(value);
    }
    return Object.keys(result2).length ? result2 : void 0;
  }
  let keyFor = (key) => [section, key].filter(Boolean).join("."),
    result = Object.assign(Object.create(null), valueFor(section ?? ""));
  return (
    Object.defineProperties(result, {
      get: {
        value: (key, fallback) => {
          let value = valueFor(keyFor(key));
          return value === void 0 ? fallback : value;
        },
      },
      has: { value: (key) => valueFor(keyFor(key)) !== void 0 },
      inspect: {
        value: (key) => {
          let name = keyFor(key);
          if (!Object.hasOwn(values, name)) return;
          let [
            defaultValue,
            globalValue,
            workspaceValue,
            defaultLanguageValue,
            globalLanguageValue,
            workspaceLanguageValue,
          ] = [...layers, ...scoped].map((layer) =>
            Object.hasOwn(layer, name) ? structuredClone(layer[name]) : void 0,
          );
          return {
            key: name,
            defaultValue,
            globalValue,
            workspaceValue,
            defaultLanguageValue,
            globalLanguageValue,
            workspaceLanguageValue,
          };
        },
      },
      update: {
        value: (key, value, target, overrideInLanguage) =>
          update
            ? update(keyFor(key), value, target, overrideInLanguage ? language : void 0)
            : Promise.reject(new Error("Configuration is read-only")),
      },
    }),
    result
  );
}
var HierarchyItem = class {
    constructor(kind, name, detail, uri, range, selectionRange) {
      Object.assign(this, { kind, name, detail, uri, range, selectionRange });
    }
  },
  hierarchyDirections = {
    "incoming-calls": ["CallHierarchy", "Incoming calls"],
    "outgoing-calls": ["CallHierarchy", "Outgoing calls"],
    supertypes: ["TypeHierarchy", "Supertypes"],
    subtypes: ["TypeHierarchy", "Subtypes"],
  };
async function expandNode({ owner, item }, direction, token) {
  let p = owner.provider;
  return hierarchyDirections[direction][0] === "CallHierarchy"
    ? "prepareCallHierarchy" in p
      ? direction === "incoming-calls"
        ? ((await p.provideCallHierarchyIncomingCalls(item, token)) ?? []).map(
            ({ from, fromRanges }) => ({
              owner,
              item: from,
              sites: (fromRanges ?? []).map((range) => ({ uri: from.uri, range })),
            }),
          )
        : direction === "outgoing-calls"
          ? ((await p.provideCallHierarchyOutgoingCalls(item, token)) ?? []).map(
              ({ to, fromRanges }) => ({
                owner,
                item: to,
                sites: (fromRanges ?? []).map((range) => ({ uri: item.uri, range })),
              }),
            )
          : []
      : []
    : "prepareTypeHierarchy" in p
      ? (
          (direction === "supertypes"
            ? await p.provideTypeHierarchySupertypes(item, token)
            : await p.provideTypeHierarchySubtypes(item, token)) ?? []
        ).map((item2) => ({ owner, item: item2 }))
      : [];
}
async function browseHierarchy(
  session,
  direction,
  document,
  position,
  token,
  pick = showQuickPick,
) {
  let [kind, title] = hierarchyDirections[direction],
    providers = session.providers.get(kind),
    roots = [];
  for (let owner of providers ?? []) {
    if (!documentMatches(owner.selector, document)) continue;
    let provider = owner.provider,
      result;
    if (kind === "CallHierarchy" && "prepareCallHierarchy" in provider)
      result = await provider.prepareCallHierarchy(document, position, token);
    else if (kind === "TypeHierarchy" && "prepareTypeHierarchy" in provider)
      result = await provider.prepareTypeHierarchy(document, position, token);
    else continue;
    if (token.isCancellationRequested) return;
    for (let item of [result ?? []].flat()) roots.push({ owner, item });
  }
  if (!roots.length) {
    session.commandRequest.result = { type: "status", message: "No hierarchy at the cursor." };
    return;
  }
  let row = (node) => ({
      label: node.item.name,
      description: node.item.detail,
      detail: `${node.item.uri.fsPath}:${node.item.selectionRange.start.line + 1}`,
      node,
    }),
    stack = [{ rows: roots.map(row), title: "Select a symbol" }];
  roots.length === 1 && stack.push({ node: roots[0] });
  try {
    for (; !token.isCancellationRequested;) {
      let page = stack.at(-1);
      if (!page.rows) {
        let { owner, item } = page.node;
        if (!providers?.has(owner)) return;
        let children = await expandNode(page.node, direction, token);
        if (token.isCancellationRequested || !providers?.has(owner)) return;
        ((page.title = `${title} \xB7 ${item.name} (${children.length})`),
          (page.rows = [
            { label: `Open ${item.name}`, location: { uri: item.uri, range: item.selectionRange } },
          ]));
        for (let location of page.node.sites ?? [])
          page.rows.push({
            label: `Open call at line ${location.range.start.line + 1}`,
            detail: location.uri.fsPath,
            location,
          });
        (page.rows.push(...children.map(row)),
          (stack.length > 2 || roots.length > 1) && page.rows.push({ label: "Back", back: !0 }));
      }
      let choice = await pick(
        page.rows,
        { title: page.title, matchOnDescription: !0, matchOnDetail: !0 },
        token,
      );
      if (!choice || token.isCancellationRequested) return;
      if (choice.back) stack.pop();
      else {
        if (choice.location) return session.goToLocations(null, null, [choice.location], "goto");
        stack.push({ node: choice.node });
      }
    }
  } finally {
    stack.length = 0;
  }
}
var SemanticTokensLegend = class {
    constructor(tokenTypes, tokenModifiers = []) {
      Object.assign(this, { tokenTypes, tokenModifiers });
    }
  },
  SemanticTokens = class {
    constructor(data, resultId) {
      Object.assign(this, { data, resultId });
    }
  };
function patchSemanticTokens(base, edits, legend) {
  if (!Array.isArray(edits)) return null;
  let data = [],
    cursor = 0;
  for (let { start, deleteCount, data: insert = [] } of [...edits].sort(
    (a, b) => a.start - b.start,
  )) {
    if (
      !Number.isSafeInteger(start) ||
      !Number.isSafeInteger(deleteCount) ||
      start < cursor ||
      deleteCount < 0 ||
      start + deleteCount > base.length
    )
      return null;
    for (; cursor < start;) data.push(base[cursor++]);
    for (let n of insert) {
      if (!Number.isInteger(n) || n < 0 || n > 4294967295) return null;
      data.push(n);
    }
    cursor += deleteCount;
  }
  for (; cursor < base.length;) data.push(base[cursor++]);
  if (data.length % 5) return null;
  for (let i = 0; i < data.length; i += 5)
    if (!data[i + 2] || data[i + 3] >= legend.tokenTypes.length) return null;
  return data;
}
function isNumericToken(args) {
  return typeof args[0] == "number";
}
var SemanticTokensBuilder = class {
    legend;
    tokens = [];
    constructor(legend) {
      this.legend = legend;
    }
    push(...args) {
      if (isNumericToken(args)) {
        let [line, character, length, type2, modifiers2 = 0] = args;
        this.tokens.push([line, character, length, type2, modifiers2]);
        return;
      }
      let [range, name, names = []] = args,
        type = this.legend?.tokenTypes.indexOf(name) ?? -1;
      if (!this.legend || type < 0 || !range.isSingleLine)
        throw new Error("Invalid semantic token type or range");
      let modifiers = 0;
      for (let modifier of names) {
        let index = this.legend.tokenModifiers.indexOf(modifier);
        if (index < 0 || index >= 32)
          throw new Error(`Invalid semantic token modifier: ${modifier}`);
        modifiers |= 1 << index;
      }
      this.tokens.push([
        range.start.line,
        range.start.character,
        range.end.character - range.start.character,
        type,
        modifiers,
      ]);
    }
    build(resultId) {
      let data = new Uint32Array(this.tokens.length * 5),
        lastLine = 0,
        lastCharacter = 0,
        index = 0;
      for (let [line, character, length, type, modifiers] of this.tokens.sort(
        (a, b) => a[0] - b[0] || a[1] - b[1],
      ))
        (data.set(
          [
            line - lastLine,
            line === lastLine ? character - lastCharacter : character,
            length,
            type,
            modifiers,
          ],
          index,
        ),
          (lastLine = line),
          (lastCharacter = character),
          (index += 5));
      return new SemanticTokens(data, resultId);
    }
  },
  emptyEvent = () => new Disposable(() => {});
function testItems(parent) {
  let items = new Map();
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
      (this.delete(item.id), (item.parent = parent), items.set(item.id, item));
    },
    delete(id) {
      let item = items.get(id);
      (item && (item.parent = void 0), items.delete(id));
    },
    replace(next) {
      for (let id of items.keys()) this.delete(id);
      for (let item of next) this.add(item);
    },
  };
}
function createTestController(id, label) {
  let items = testItems(),
    profiles2 = new Set();
  return {
    id,
    label,
    items,
    createTestItem(id2, label2, uri) {
      let item = { id: id2, label: label2, uri, tags: [], canResolveChildren: !1, busy: !1 };
      return ((item.children = testItems(item)), item);
    },
    createRunProfile(label2, kind, runHandler, isDefault = !1, tag, supportsContinuousRun = !1) {
      let profile = {
        label: label2,
        kind,
        runHandler,
        isDefault,
        tag,
        supportsContinuousRun,
        dispose: () => profiles2.delete(profile),
      };
      return (profiles2.add(profile), profile);
    },
    dispose() {
      (items.replace([]), profiles2.clear());
    },
  };
}
var providerKinds = new Map([
    ["textDocument/hover", ["Hover", "provideHover"]],
    ["textDocument/completion", ["CompletionItem", "provideCompletionItems"]],
    ["textDocument/definition", ["Definition", "provideDefinition"]],
  ]),
  navigationProviders = {
    "textDocument/implementation": ["Implementation", "provideImplementation"],
    "textDocument/declaration": ["Declaration", "provideDeclaration"],
    "textDocument/typeDefinition": ["TypeDefinition", "provideTypeDefinition"],
  };
function editingPattern(value) {
  if (!(value instanceof RegExp)) return value;
  let flags = value.flags.replace(/[^ims]/g, "");
  return (flags ? `(?${flags})` : "") + value.source;
}
function documentMatches(selector, document) {
  return documentScore(selector, document) > 0;
}
var interactionMethods = {
    Color: ["provideDocumentColors", "provideColorPresentations"],
    DocumentLink: ["provideDocumentLinks"],
    FoldingRange: ["provideFoldingRanges"],
    DocumentHighlight: ["provideDocumentHighlights"],
  },
  interactions = new Map(),
  highlightStyle,
  linkStyle;
function matchingProviders(kind, doc) {
  let valid = (provider) =>
    provider != null &&
    interactionMethods[kind].every(
      (method) => typeof Reflect.get(Object(provider), method) == "function",
    );
  return languageSession
    ? [...(languageSession.providers.get(kind) ?? [])]
        .filter((p) => documentMatches(p.selector, doc))
        .map((p) => p.provider)
        .filter(valid)
    : [...commandProviders.values()]
        .filter((p) => p.kind === kind && documentMatches(p.selector, doc))
        .map((p) => p.interactions)
        .filter(valid);
}
function paintColors(state, entries) {
  let groups = new Map();
  for (let { range, color } of entries) {
    let channels = [color.red, color.green, color.blue, color.alpha];
    if (!channels.every((n) => Number.isFinite(n) && n >= 0 && n <= 1)) continue;
    let hex = `#${channels
      .map((n) =>
        Math.round(n * 255)
          .toString(16)
          .padStart(2, "0"),
      )
      .join("")}`;
    (groups.has(hex) || groups.set(hex, { color, ranges: [] }),
      groups.get(hex).ranges.push({ range, hoverMessage: hex }));
  }
  for (let [backgroundColor, { color, ranges }] of groups) {
    let light = color.red * 0.299 + color.green * 0.587 + color.blue * 0.114 > 0.5,
      style = createTextEditorDecorationType({
        backgroundColor,
        color: color.alpha > 0.6 ? (light ? "#000000" : "#ffffff") : void 0,
      });
    (state.colors.push(style), state.editor.setDecorations(style, ranges));
  }
}
async function chooseColor(editor, token) {
  let doc = editor.document,
    version = doc.version,
    position = editor.selection.active,
    current2 = (p) =>
      !token.isCancellationRequested &&
      doc.version === version &&
      matchingProviders("Color", doc).includes(p),
    choices = [];
  for (let p of matchingProviders("Color", doc)) {
    let colors = await p.provideDocumentColors(doc, token);
    if (current2(p))
      for (let { range: range2, color } of colors ?? []) {
        if (!range2.contains(position)) continue;
        let formats = await p.provideColorPresentations(
          color,
          { document: doc, range: range2 },
          token,
        );
        if (!current2(p)) break;
        for (let format2 of formats ?? [])
          choices.push({ label: format2.label, format: format2, range: range2, p });
      }
  }
  if (token.isCancellationRequested) return;
  if (!choices.length) {
    let result = { type: "status", message: "No color presentations at the cursor" };
    return (
      languageSession?.commandRequest && (languageSession.commandRequest.result = result), result
    );
  }
  let choice = await showQuickPick(choices, { placeHolder: "Select a color presentation" }, token);
  if (!choice || !current2(choice.p)) return;
  let { format, range } = choice,
    primary = format.textEdit ?? { range, newText: format.label };
  await editor.edit((builder) => {
    for (let edit of [primary, ...(format.additionalTextEdits ?? [])])
      builder.replace(edit.range, edit.newText);
  });
}
function refreshInteractions(force = !1) {
  if (!liveEditors) return;
  ((highlightStyle ??= createTextEditorDecorationType({
    backgroundColor: { id: "editor.selectionBackground" },
  })),
    (linkStyle ??= createTextEditorDecorationType({
      textDecoration: "underline",
      color: { id: "textLink.foreground" },
    })));
  let visible = new Set();
  for (let editor of liveEditors.visible) {
    let doc = editor.document,
      uri = doc.uri.toString();
    if (
      (languageSession && languageSession.documents.get(uri) !== doc) ||
      (!interactions.has(uri) &&
        !["Color", "DocumentLink", "DocumentHighlight", "FoldingRange"].some(
          (kind) => matchingProviders(kind, doc).length,
        ))
    )
      continue;
    visible.add(uri);
    let revision = documentRevisions.get(doc),
      key = JSON.stringify([revision, doc.version]),
      state = interactions.get(uri);
    if (!state || force || state.key !== key) {
      (state?.source.cancel(),
        state?.cursor?.cancel(),
        state?.colors.forEach((style) => style.dispose()),
        (state = { key, editor, colors: [], source: new CancellationTokenSource(), links: [] }),
        interactions.set(uri, state));
      let active = state,
        token2 = state.source.token,
        run2 = async (kind, provide, apply) => {
          if ((await new Promise((done) => setTimeout(done, 50)), token2.isCancellationRequested))
            return;
          let values = [];
          for (let provider of matchingProviders(kind, doc)) {
            if (token2.isCancellationRequested) return;
            try {
              values.push(...(await provide(provider, token2)));
            } catch (error) {
              token2.isCancellationRequested || console.error(error);
            }
          }
          !token2.isCancellationRequested && doc.version === version2 && apply(values);
        },
        version2 = doc.version;
      (run2(
        "Color",
        async (p, t) => (await p.provideDocumentColors(doc, t)) ?? [],
        (entries) => paintColors(active, entries),
      ),
        run2(
          "DocumentLink",
          async (p, t) =>
            ((await p.provideDocumentLinks(doc, t)) ?? []).map((link) => ({ p, link })),
          (links) => {
            ((active.links = links),
              editor.setDecorations(
                linkStyle,
                links.map(({ link }) => ({ range: link.range, hoverMessage: link.tooltip })),
              ));
          },
        ),
        run2(
          "FoldingRange",
          async (p, t) => (await p.provideFoldingRanges(doc, {}, t)) ?? [],
          (ranges) => {
            windowEvent({
              kind: "folds",
              uri,
              revision,
              ranges: ranges.map((r) => [r.start, r.end]),
            });
          },
        ));
    }
    let position = editor.selection.active;
    if (state.position?.isEqual(position)) continue;
    ((state.position = position), state.cursor?.cancel());
    let token = (state.cursor = new CancellationTokenSource()).token,
      version = doc.version;
    setTimeout(async () => {
      if (token.isCancellationRequested) return;
      let hits = [];
      for (let provider of matchingProviders("DocumentHighlight", doc)) {
        try {
          hits = (await provider.provideDocumentHighlights(doc, position, token)) ?? [];
        } catch (error) {
          token.isCancellationRequested || console.error(error);
        }
        if (token.isCancellationRequested || hits.length) break;
      }
      !token.isCancellationRequested &&
        doc.version === version &&
        editor.setDecorations(
          highlightStyle,
          hits.map((h) => h.range),
        );
    }, 100);
  }
  for (let [uri, state] of interactions)
    visible.has(uri) ||
      (state.source.cancel(),
      state.cursor?.cancel(),
      state.colors.forEach((style) => style.dispose()),
      state.editor.setDecorations(highlightStyle, []),
      state.editor.setDecorations(linkStyle, []),
      windowEvent({ kind: "folds", uri, ranges: [] }),
      interactions.delete(uri));
}
async function linkedDefinition(document, position, token) {
  let state = interactions.get(document.uri.toString()),
    version = document.version;
  if (state)
    for (let { p, link } of state.links) {
      if (!makeRange(link.range).contains(position) || position.isEqual(link.range.end)) continue;
      let resolved = link.target ? link : ((await p.resolveDocumentLink?.(link, token)) ?? link);
      if (
        !resolved.target ||
        token.isCancellationRequested ||
        version !== document.version ||
        state.source.token.isCancellationRequested
      )
        return;
      let targetRange = new Range(0, 0, 0, 0);
      return [
        {
          originSelectionRange: link.range,
          targetUri: resolved.target.toString(),
          targetRange,
          targetSelectionRange: targetRange,
        },
      ];
    }
}
function isCommand(action) {
  return typeof action.command == "string";
}
var LanguageSession = class {
  stopping;
  deactivate;
  registeredCommands;
  symbolsToResolve = new Map();
  nextSymbol = 0;
  lensGeneration = 0;
  lenses = new Map();
  invalidateLenses() {
    (this.lenses.clear(), this.lensGeneration++);
  }
  async visibleLenses({ textDocument: { uri }, version, generation, rows }, token) {
    let doc = this.documents.get(uri);
    if (!doc || doc.version !== version || generation !== this.lensGeneration) return [];
    let cache = this.lenses.get(uri);
    if (cache?.version !== version) {
      let providers = [...(this.providers.get("CodeLens") ?? [])].filter((p) =>
        documentMatches(p.selector, doc),
      );
      ((cache = {
        version,
        entries: Promise.all(
          providers.map(async ({ provider }) => {
            try {
              return ((await provider.provideCodeLenses(doc, token)) ?? [])
                .filter((lens) => lens?.range?.start)
                .map((lens) => ({ provider, lens }));
            } catch (error) {
              return (console.error(error), []);
            }
          }),
        ).then((groups) => groups.flat()),
      }),
        this.lenses.set(uri, cache));
    }
    let current2 = () =>
        this.lenses.get(uri) === cache && doc.version === version && !token.isCancellationRequested,
      entries = await cache.entries;
    if (!current2()) return (this.lenses.get(uri) === cache && this.lenses.delete(uri), []);
    let visible = new Set(rows),
      actions = await Promise.all(
        entries.map(async (entry, index) => {
          let line = entry.lens.range.start.line;
          if (visible.has(line))
            try {
              !entry.lens.command &&
                entry.provider.resolveCodeLens &&
                ((entry.pending ??= Promise.resolve(
                  entry.provider.resolveCodeLens(entry.lens, token),
                )
                  .then((lens) => {
                    lens && (entry.lens = lens);
                  })
                  .finally(() => {
                    entry.pending = void 0;
                  })),
                await entry.pending);
              let command = entry.lens.command;
              if (command?.title)
                return {
                  line,
                  title: command.title,
                  tooltip: command.tooltip,
                  clickable: !!command.command,
                  index,
                  version,
                  generation,
                };
            } catch (error) {
              console.error(error);
            }
        }),
      );
    return current2() ? actions.filter(Boolean) : [];
  }
  async runLens(doc, { version, generation, index }) {
    let uri = doc.uri.toString(),
      cache = this.lenses.get(uri),
      command = (await cache?.entries)?.[index]?.lens.command;
    if (
      !command?.command ||
      this.lenses.get(uri) !== cache ||
      doc.version !== version ||
      cache?.version !== version ||
      this.lensGeneration !== generation
    )
      throw Error("This CodeLens is no longer available");
    await this.commands.executeCommand(command.command, ...(command.arguments ?? []));
  }
  inlayGeneration = 0;
  semanticGeneration = 0;
  semanticCache = new WeakMap();
  semanticRequests = new WeakMap();
  signatures = new WeakMap();
  documents = new Map();
  tabs = new Map();
  providers = new Map();
  editingRules = new Set();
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
  contentProviders = new Map();
  virtualViews = new Map();
  nextVirtualView = 0;
  virtualShowQueue = Promise.resolve();
  readers = new Set();
  folders = [];
  requests = new Map();
  codeActions = new Map();
  inlineCommands = new Map();
  nextInline = 0;
  completionLists = new Map();
  nextCompletionList = 0;
  nextCodeAction = 0;
  nextEdit = 0;
  editReplies = new Map();
  textEditor(document, selection) {
    let session = this;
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
        let command = session.commandRequest;
        if (!command || session.editor !== this || command.document !== document) return !1;
        let edits = collectEditorEdits(document, callback);
        if (!edits.length) return !0;
        let id = `editor-edit:${++session.nextEdit}`;
        return new Promise((resolve5) => {
          (session.editReplies.set(id, resolve5),
            session.send({
              id,
              method: "dotdir/editorEdit",
              params: {
                command: command.id,
                uri: document.uri.toString(),
                version: document.version,
                edits,
              },
            }));
        });
      },
    };
  }
  constructor(api2, providersOnly = !1) {
    if (((this.commands = api2.commands), providersOnly)) return;
    let session = this,
      group = {
        get activeTab() {
          return session.editor && session.tabs.get(session.editor.document.uri.toString());
        },
        get tabs() {
          return [...session.tabs.values()];
        },
        isActive: !0,
        viewColumn: 1,
      };
    ((this.tabGroup = group),
      (liveGroups.all = [group]),
      (liveGroups.activeTabGroup = group),
      (this.tabsChanged = editorEvents.tabs),
      Object.assign(api2.window, {
        onDidChangeActiveTextEditor: this.active.event,
        onDidChangeVisibleTextEditors: this.visibleEditorsChanged.event,
        showTextDocument: (...[value, options, preserveFocus]) =>
          this.showTextDocument(value, options, preserveFocus),
        withProgress: (...args) => this.trackRenameTask(withProgress(...args)),
      }),
      Object.defineProperties(api2.window, {
        activeTextEditor: {
          get: () =>
            session.commandRequest?.document &&
            session.editor?.document !== liveEditors?.active?.document
              ? session.editor
              : liveEditors
                ? liveEditors.active
                : session.editor,
        },
        visibleTextEditors: { get: () => liveEditors?.visible ?? session.visibleEditors() },
      }),
      Object.assign(api2.workspace, {
        applyEdit: (edit) => {
          let owner = messageContext.getStore()?.rename ?? this.commandRequest;
          return owner
            ? this.trackRenameTask(
                this.applyWorkspaceEdit(edit, owner?.baseline).then(
                  () => !0,
                  (error) => (console.error(error), !1),
                ),
              )
            : applyBackgroundText(edit).catch((error) => (console.error(error), !1));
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
        getConfiguration: (section, scope) =>
          getConfiguration(
            section,
            session.configuration,
            session.configurationOverrides,
            session.request?.workspaceOverrides ?? {},
            (scope && "languageId" in scope ? scope.languageId : void 0) ??
              session.documents.get((scope && "uri" in scope ? scope.uri : scope)?.toString() ?? "")
                ?.languageId,
            (key, value, target, language) =>
              session.updateConfiguration(key, value, target, language),
            session.request?.excludedWorkspaceKeys ??
              (session.request?.isTrusted ? [] : session.request?.restrictedConfigurations),
          ),
        registerTextDocumentContentProvider(scheme, provider) {
          if (session.contentProviders.has(scheme))
            throw new Error(`Content provider already registered for ${scheme}`);
          session.contentProviders.set(scheme, provider);
          let changes = provider.onDidChange?.((uri) => {
            for (let view of session.virtualViews.values())
              view.uri.toString() === uri.toString() &&
                ((view.dirty = !0),
                view.open &&
                  session.refreshVirtualView(view).catch((error) => console.error(error)));
          });
          return new Disposable(() => {
            (changes?.dispose(), session.contentProviders.delete(scheme));
            for (let view of session.virtualViews.values())
              view.uri.scheme === scheme && session.virtualViews.delete(view.id);
          });
        },
        openTextDocument: async (...[value, options]) => {
          let uri = typeof value == "string" ? Uri.file(value) : value;
          if (!uri || !("scheme" in uri) || !uri.scheme || uri.scheme === "untitled")
            return managedOpenTextDocument(value, options);
          let existing = session.documents.get(uri.toString());
          if (existing && !options?.encoding) return existing;
          if (uri.scheme === "file") return managedOpenTextDocument(uri, options);
          let provider = session.contentProviders.get(uri.scheme),
            text = provider
              ? await provider.provideTextDocumentContent(uri, new CancellationTokenSource().token)
              : Buffer.from(await api2.workspace.fs.readFile(uri)).toString("utf8");
          if (typeof text != "string") throw Error(`No content for ${uri.toString()}`);
          return new TextDocument({
            fileName: uri.fsPath,
            uri,
            text,
            version: 1,
            languageId: "plaintext",
          });
        },
      }),
      Object.defineProperties(api2.workspace, {
        textDocuments: { get: () => knownTextDocuments(session.documents.values()) },
      }),
      (api2.tests = { createTestController }),
      (api2.TestRunProfileKind = { Run: 1, Debug: 2, Coverage: 3 }),
      (api2.languages = new Proxy(
        {
          ...transferLanguages,
          getLanguages,
          setTextDocumentLanguage,
          registerWorkspaceSymbolProvider: (provider) =>
            this.register("WorkspaceSymbol", void 0, provider, []),
          match: documentScore,
          createDiagnosticCollection,
          getDiagnostics,
          onDidChangeDiagnostics: diagnosticChanges.event,
          setLanguageConfiguration: (language, configuration) =>
            this.configure(language, configuration),
          createLanguageStatusItem,
        },
        {
          get: (target, key) => {
            if (Object.hasOwn(target, key)) return target[key];
            if (typeof key == "string" && /^register[A-Z]\w*Provider$/.test(key))
              return (selector, provider, ...args) =>
                this.register(key.slice(8, -8), selector, provider, args);
          },
        },
      )),
      Object.assign(api2, {
        CancellationError: class extends Error {},
        FileType: { Unknown: 0, File: 1, Directory: 2, SymbolicLink: 64 },
        FileChangeType: { Changed: 1, Created: 2, Deleted: 3 },
        LogLevel: { Off: 0, Trace: 1, Debug: 2, Info: 3, Warning: 4, Error: 5 },
        StatusBarAlignment: { Left: 1, Right: 2 },
        LanguageStatusSeverity: enumValues(["Information", "Warning", "Error"]),
        QuickPickItemKind: { Separator: -1, Default: 0 },
      }));
  }
  context(request) {
    return extensionStorageContext(
      request.storage,
      request.extension,
      () => this.folders[0]?.uri.fsPath,
    );
  }
  async showTextDocument(input, options = {}, preserveFocus) {
    let value = typeof input == "string" ? Uri.file(input) : input,
      uri = "uri" in value ? value.uri : value;
    if (uri.scheme === "file" || uri.scheme === "untitled")
      return managedShowTextDocument(value, options, preserveFocus);
    if (this.editor?.document.uri.toString() === uri.toString()) return this.editor;
    let provider = this.contentProviders.get(uri.scheme);
    if (!provider) throw new Error(`No virtual document provider for ${uri.scheme}`);
    let source = this.editor?.document.uri.toString();
    if (!source) throw new Error("Showing a virtual document requires a source editor");
    typeof options == "number" && (options = { viewColumn: options, preserveFocus });
    let show = async () => {
        let id = ++this.nextVirtualView,
          view = { id, uri, provider, open: !1, dirty: !1 };
        this.virtualViews.set(id, view);
        let reply = `virtual-view:${id}`;
        try {
          let text = "uri" in value ? value.getText() : await this.virtualText(view, !0),
            document =
              "uri" in value
                ? value
                : new TextDocument({
                    uri,
                    fileName: uri.path,
                    text,
                    version: 1,
                    languageId: "plaintext",
                  });
          view.document = document;
          let column = await new Promise((finish) => {
            (this.editReplies.set(reply, finish),
              this.send({
                id: reply,
                method: "dotdir/showVirtualDocument",
                params: {
                  source,
                  view: id,
                  uri: uri.toString(),
                  name: posix2.basename(uri.path) || uri.authority || uri.scheme,
                  text,
                  selection: options.selection,
                  column: options.viewColumn ?? -1,
                  preview: options.preview !== !1,
                  preserveFocus: options.preserveFocus ?? options.viewColumn === -2,
                },
              }));
          });
          if (!column) throw new Error("The source editor is no longer open");
          ((view.open = !0),
            view.dirty && this.refreshVirtualView(view).catch((error) => console.error(error)));
          let editor = this.textEditor(
            document,
            options.selection
              ? new Selection(options.selection.start, options.selection.end)
              : new Selection(0, 0, 0, 0),
          );
          return ((editor.viewColumn = column), (editor.edit = async () => !1), editor);
        } catch (error) {
          throw (this.virtualViews.delete(id), error);
        } finally {
          this.editReplies.delete(reply);
        }
      },
      shown = this.virtualShowQueue.then(show);
    return (
      (this.virtualShowQueue = shown.then(
        () => {},
        () => {},
      )),
      shown
    );
  }
  async virtualText(view, opening = !1) {
    let token = new CancellationTokenSource().token;
    for (let delay of opening ? [0, 150, 500] : [0]) {
      if (
        (delay && (await new Promise((resolve5) => setTimeout(resolve5, delay))),
        !this.virtualViews.has(view.id))
      )
        throw new Error("Virtual document was closed");
      let text = await view.provider.provideTextDocumentContent(view.uri, token);
      if (typeof text == "string") return text;
    }
    throw new Error(`No content for ${view.uri.toString()}`);
  }
  async refreshVirtualView(view) {
    if (!(!view.document || view.loading)) {
      view.loading = !0;
      try {
        for (; view.dirty && this.virtualViews.has(view.id);) {
          view.dirty = !1;
          let text = await this.virtualText(view);
          view.dirty ||
            !this.virtualViews.has(view.id) ||
            text === view.document.getText() ||
            (this.send({
              method: "dotdir/virtualDocumentChanged",
              params: { view: view.id, text },
            }),
            view.document.update(text, view.document.version + 1));
        }
      } finally {
        view.loading = !1;
      }
    }
  }
  setConfiguration(values, global = !1) {
    let previous = global ? this.configurationOverrides : this.request.workspaceOverrides;
    (global
      ? ((this.configurationOverrides = this.request.configurationOverrides = values),
        updateEnvironment(values))
      : (this.request.workspaceOverrides = values),
      !isDeepStrictEqual(previous ?? {}, values) &&
        changedWorkspaceSettings(
          previous,
          values,
          this.configurationChanged,
          this.configuration,
          this.configurationOverrides,
          this.request.excludedWorkspaceKeys,
          global ? (this.request.workspaceOverrides ?? {}) : void 0,
        ) &&
        (this.invalidateLenses(),
        this.inlayGeneration++,
        this.semanticGeneration++,
        this.publishEditorProviders()));
  }
  async updateConfiguration(key, value, target, language) {
    let { global, update: params } = configurationUpdate(key, value, target, language),
      id = `configuration:${++this.nextEdit}`,
      ack = new Promise((resolve5) => this.editReplies.set(id, resolve5));
    this.send({
      id,
      method: global ? "dotdir/updateUserConfiguration" : "dotdir/updateConfiguration",
      params,
    });
    let result = await ack;
    if (result.error) throw new Error(result.error);
    this.setConfiguration(result.values, global);
  }
  async goToLocations(_uri, _position, locations, multiple, noResultsMessage) {
    let command = this.commandRequest;
    if (!command)
      throw new Error("DotDir location navigation requires an active extension command");
    if (!locations.length) {
      command.result = { type: "status", message: noResultsMessage ?? "No locations found." };
      return;
    }
    let local = locations.filter((location2) => location2.uri?.scheme === "file");
    if (!local.length) throw new Error("DotDir source navigation requires a file URI");
    let location = local[0];
    if (local.length > 1 && multiple !== "goto") {
      let items = local.map((location2) => ({
          label: basename2(location2.uri.fsPath),
          description: String(location2.range.start.line + 1),
          detail: location2.uri.fsPath,
          location: location2,
        })),
        choice = await showQuickPick(items, {
          placeHolder: "Select a source location",
          matchOnDetail: !0,
        });
      if (!choice) return;
      location = choice.location;
    }
    command.result = {
      type: "goToLocation",
      location: { uri: location.uri.toString(), range: location.range },
    };
  }
  visibleEditors() {
    return [...this.documents.values()].map((document) => ({ document, viewColumn: 1 }));
  }
  configure(language, configuration) {
    let rules = {};
    for (let key of ["comments", "brackets", "autoCloseBefore"])
      configuration[key] !== void 0 && (rules[key] = configuration[key]);
    if (
      (configuration.wordPattern && (rules.wordPattern = editingPattern(configuration.wordPattern)),
      configuration.autoClosingPairs)
    ) {
      let names = ["other", "comment", "string", "regex"];
      rules.autoClosingPairs = configuration.autoClosingPairs.map((pair) =>
        pair.notIn ? { ...pair, notIn: pair.notIn.map((value) => names[value] ?? value) } : pair,
      );
    }
    let patterns = (object) =>
      Object.fromEntries(
        Object.entries(object).map(([key, value]) => [key, editingPattern(value)]),
      );
    (configuration.indentationRules &&
      (rules.indentationRules = patterns(configuration.indentationRules)),
      configuration.onEnterRules &&
        (rules.onEnterRules = configuration.onEnterRules.map(patterns)));
    let item = { language, rules, wordPattern: configuration.wordPattern };
    return (
      this.editingRules.add(item),
      this.publishEditorProviders(),
      new Disposable(() => {
        (this.editingRules.delete(item), this.publishEditorProviders());
      })
    );
  }
  register(kind, selector, provider, args) {
    let providers = this.providers.get(kind) ?? new Set();
    this.providers.set(kind, providers);
    let first = args[0],
      metadata =
        kind === "SignatureHelp" &&
        first &&
        typeof first == "object" &&
        "triggerCharacters" in first
          ? first
          : void 0,
      semantic = kind === "DocumentRangeSemanticTokens" || kind === "DocumentSemanticTokens",
      item = {
        selector,
        provider,
        legend: semantic ? args[0] : void 0,
        codeActionKinds:
          kind === "CodeActions" &&
          first &&
          typeof first == "object" &&
          "providedCodeActionKinds" in first
            ? first.providedCodeActionKinds
            : void 0,
        triggerCharacters: metadata ? (metadata.triggerCharacters ?? []) : args,
        retriggerCharacters:
          metadata && "retriggerCharacters" in metadata ? (metadata.retriggerCharacters ?? []) : [],
      };
    providers.add(item);
    let refreshTokens = () => {
        (this.semanticGeneration++, this.publishEditorProviders());
      },
      refreshHints = () => {
        (this.inlayGeneration++, this.publishEditorProviders());
      },
      refreshLenses = () => {
        (this.invalidateLenses(), this.publishEditorProviders());
      },
      subscription =
        kind === "CodeLens"
          ? provider.onDidChangeCodeLenses?.(refreshLenses)
          : kind === "FoldingRange"
            ? provider.onDidChangeFoldingRanges?.(() => refreshInteractions(!0))
            : semantic
              ? provider.onDidChangeSemanticTokens?.(refreshTokens)
              : kind === "InlayHints"
                ? provider.onDidChangeInlayHints?.(refreshHints)
                : void 0;
    (kind === "CodeLens" && this.invalidateLenses(),
      kind === "InlayHints" && this.inlayGeneration++,
      semantic && this.semanticGeneration++);
    let editing = ["OnTypeFormattingEdit", "LinkedEditingRange"].includes(kind);
    editing && this.editingGeneration++;
    let affectsCommands =
      kind.endsWith("Hierarchy") ||
      editing ||
      semantic ||
      [
        "CodeLens",
        "Color",
        "DocumentHighlight",
        "DocumentLink",
        "FoldingRange",
        "SelectionRange",
        "Hover",
        "Definition",
        "InlineCompletionItem",
        "CompletionItem",
        "CodeActions",
        "InlayHints",
        "SignatureHelp",
        "DocumentSymbol",
        "WorkspaceSymbol",
        "Reference",
        "Rename",
        "Implementation",
        "Declaration",
        "TypeDefinition",
        "DocumentFormattingEdit",
        "DocumentRangeFormattingEdit",
      ].includes(kind);
    return (
      affectsCommands && this.publishEditorProviders(),
      ["Color", "DocumentHighlight", "DocumentLink", "FoldingRange"].includes(kind) &&
        refreshInteractions(!0),
      new Disposable(() => {
        (subscription?.dispose(),
          providers.delete(item),
          editing && this.editingGeneration++,
          semantic && this.semanticGeneration++,
          kind === "CodeLens" && this.invalidateLenses(),
          kind === "InlayHints" && this.inlayGeneration++,
          affectsCommands && this.publishEditorProviders(),
          ["Color", "DocumentHighlight", "DocumentLink", "FoldingRange"].includes(kind) &&
            refreshInteractions(!0));
      })
    );
  }
  publishEditorProviders() {
    for (let [uri, document] of this.documents) {
      let supports = (kind) =>
          [...(this.providers.get(kind) ?? [])].some(({ selector }) =>
            documentMatches(selector, document),
          ),
        rangeFormatting = supports("DocumentRangeFormattingEdit"),
        rules = [...this.editingRules].filter((r) => r.language === document.languageId),
        languageConfiguration = rules.length
          ? Object.assign({}, ...rules.map((r) => r.rules))
          : null,
        onTypeTriggers = [...(this.providers.get("OnTypeFormattingEdit") ?? [])]
          .filter((p) => documentMatches(p.selector, document))
          .flatMap((p) => p.triggerCharacters),
        signatures = [...(this.providers.get("SignatureHelp") ?? [])].filter((p) =>
          documentMatches(p.selector, document),
        );
      this.send({
        method: "dotdir/editorProviders",
        params: {
          uri,
          hover: supports("Hover"),
          definition: supports("Definition") || supports("DocumentLink"),
          selectionRanges: supports("SelectionRange"),
          inlineCompletion: supports("InlineCompletionItem"),
          completion: supports("CompletionItem"),
          supportedCodeAction: [...(this.providers.get("CodeActions") ?? [])]
            .filter((p) => documentMatches(p.selector, document))
            .flatMap((p) => p.codeActionKinds ?? [])
            .map((kind) => kind.value)
            .join(" "),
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
          rangeFormatting,
        },
      });
    }
  }
  semanticProvider(document) {
    let best,
      score = 0;
    for (let [kind, mode] of [
      ["DocumentRangeSemanticTokens", "range"],
      ["DocumentSemanticTokens", "full"],
    ])
      for (let item of this.providers.get(kind) ?? []) {
        let match = documentScore(item.selector, document);
        match > score &&
          ((best = { mode, provider: item.provider, legend: item.legend }), (score = match));
      }
    return best;
  }
  async inlayHints(uri, range, token) {
    let document = this.documents.get(uri.toString());
    if (!document) return [];
    let providers = [...(this.providers.get("InlayHints") ?? [])].filter((p) =>
        documentMatches(p.selector, document),
      ),
      replies = await Promise.allSettled(
        providers.map(async (p) => p.provider.provideInlayHints(document, range, token)),
      );
    if (token.isCancellationRequested) return [];
    if (replies.length && replies.every((reply) => reply.status === "rejected"))
      throw replies[0].reason;
    return replies
      .flatMap((reply) =>
        reply.status === "fulfilled" ? (reply.value ?? []) : (console.error(reply.reason), []),
      )
      .filter((hint) => range.contains(hint.position))
      .sort((a, b) => a.position.compareTo(b.position));
  }
  async signatureHelp(uri, position, token, context) {
    let document = this.documents.get(uri.toString());
    if (!document) return;
    let matching = [...(this.providers.get("SignatureHelp") ?? [])]
      .map((item) => ({ item, score: documentScore(item.selector, document) }))
      .filter(({ score }) => score > 0)
      .sort((a, b) => b.score - a.score);
    for (let { item } of matching) {
      if (
        context.triggerKind === 2 &&
        !(
          item.triggerCharacters.includes(context.triggerCharacter) ||
          (context.isRetrigger && item.retriggerCharacters.includes(context.triggerCharacter))
        )
      )
        continue;
      let help = await item.provider.provideSignatureHelp(document, position, token, context);
      if (help?.signatures?.length) return help;
    }
  }
  async symbols(uri, query, token) {
    let document = uri && this.documents.get(uri.toString()),
      providers = [
        ...(this.providers.get(uri ? "DocumentSymbol" : "WorkspaceSymbol") ?? []),
      ].filter(({ selector }) => !uri || (document && documentMatches(selector, document))),
      results = await Promise.allSettled(
        providers.map(async ({ provider }) => {
          let symbols = uri
            ? await provider.provideDocumentSymbols(document, token)
            : await provider.provideWorkspaceSymbols(query, token);
          return { provider, symbols };
        }),
      );
    if (token.isCancellationRequested) return [];
    if (results.length && results.every((r) => r.status === "rejected")) throw results[0].reason;
    return results.flatMap((r) =>
      r.status === "fulfilled"
        ? r.value.symbols?.length
          ? [r.value]
          : []
        : (console.error(r.reason), []),
    );
  }
  async symbolRows(uri, query, token) {
    let groups = await this.symbols(uri, query, token),
      rows = [],
      pending = new Map();
    for (let { provider, symbols } of groups) {
      let visit = (symbol, parent) => {
        let location = symbol.location,
          target = location?.uri ?? uri,
          range = symbol.selectionRange ?? symbol.range ?? location?.range,
          resolve5;
        (!uri &&
          provider.resolveWorkspaceSymbol &&
          (!range || range.isEmpty) &&
          ((resolve5 = ++this.nextSymbol), pending.set(resolve5, { provider, symbol })),
          target &&
            (range || resolve5) &&
            rows.push({
              name: symbol.name,
              container: symbol.containerName || parent,
              uri: target.toString(),
              position: resolve5 ? void 0 : range?.start,
              resolve: resolve5,
            }));
        for (let child of symbol.children ?? [])
          visit(child, parent ? `${parent}.${symbol.name}` : symbol.name);
      };
      for (let symbol of symbols) visit(symbol, "");
    }
    return (
      !uri &&
        !token.isCancellationRequested &&
        this.symbolSearchToken === token &&
        (this.symbolsToResolve = pending),
      rows
    );
  }
  async navigationTargets(method, uri, position, token) {
    let document = this.documents.get(uri.toString());
    if (!document) throw new Error("Navigation requires an open document");
    let [kind, provide] = navigationProviders[method],
      providers = [...(this.providers.get(kind) ?? [])].filter(({ selector }) =>
        documentMatches(selector, document),
      ),
      replies = await Promise.allSettled(
        providers.map(async ({ provider }) => provider[provide](document, position, token)),
      );
    if (token.isCancellationRequested) return [];
    if (replies.length && replies.every((reply) => reply.status === "rejected"))
      throw replies[0].reason;
    return replies.flatMap((reply) =>
      reply.status === "fulfilled" ? (reply.value ?? []) : (console.error(reply.reason), []),
    );
  }
  async formatDocument(uri, range, options, token) {
    let document = this.documents.get(uri.toString());
    if (!document) throw new Error("Formatting requires an open document");
    let matching = (kind) =>
      [...(this.providers.get(kind) ?? [])].find((item) => documentMatches(item.selector, document))
        ?.provider;
    if (!range) {
      let provider2 = matching("DocumentFormattingEdit");
      if (provider2)
        return (await provider2.provideDocumentFormattingEdits(document, options, token)) ?? [];
      range = new Range(new Position(0, 0), document.positionAt(document.text.length));
    }
    let provider = matching("DocumentRangeFormattingEdit");
    if (!provider) throw new Error("No matching formatter for this document");
    return (
      (await provider.provideDocumentRangeFormattingEdits(document, range, options, token)) ?? []
    );
  }
  async symbolRequest(method, params, token) {
    let document = this.documents.get(params.textDocument.uri);
    if (!document) return null;
    let position = new Position(params.position.line, params.position.character),
      references = method === "textDocument/references",
      baseline = workspaceBaseline(this.documents);
    for (let { selector, provider } of this.providers.get(references ? "Reference" : "Rename") ??
      []) {
      if (!documentMatches(selector, document)) continue;
      if (references) {
        let locations = await provider.provideReferences(document, position, params.context, token);
        if (locations) return locations.map(({ uri, range }) => ({ uri: uri.toString(), range }));
        continue;
      }
      if (method === "textDocument/prepareRename") {
        let prepared = await provider.prepareRename?.(document, position, token);
        return prepared
          ? (prepared.placeholder ?? document.getText(prepared.range ?? prepared))
          : null;
      }
      let edit = await provider.provideRenameEdits(document, position, params.newName, token);
      if (edit) return workspaceFiles(edit, this.documents, baseline);
    }
    throw new Error(
      references ? "No references provider for this symbol" : "This symbol cannot be renamed",
    );
  }
  publish(uri) {
    let document = this.documents.get(uri);
    if (!document) return;
    let diagnostics = ownDiagnostics(uri).map(
      ({ range, message, severity, code, source, tags, relatedInformation }) => ({
        range,
        message,
        severity: severity === void 0 ? void 0 : severity + 1,
        code: typeof code == "object" ? code?.value : code,
        source,
        tags,
        relatedInformation: relatedInformation?.map((item) => ({
          message: item.message,
          location: { uri: item.location.uri.toString(), range: item.location.range },
        })),
      }),
    );
    this.send({
      method: "textDocument/publishDiagnostics",
      params: { uri, version: document.version, diagnostics },
    });
  }
  async collectCodeActions(document, range, token, only) {
    let uri = document.uri.toString(),
      version = document.version,
      diagnostics = getDiagnostics(uri).filter(
        (item) => !item.range.end.isBefore(range.start) && !item.range.start.isAfter(range.end),
      ),
      baseline = workspaceBaseline(this.documents),
      result = [];
    for (let { selector, provider, codeActionKinds } of this.providers.get("CodeActions") ?? []) {
      if (
        !documentMatches(selector, document) ||
        (only && codeActionKinds && !codeActionKinds.some((kind) => only.intersects(kind)))
      )
        continue;
      let items = await provider.provideCodeActions(
        document,
        range,
        { diagnostics, only, triggerKind: 1 },
        token,
      );
      if (token.isCancellationRequested || document.version !== version) return [];
      for (let action of items ?? [])
        (only && (!action.kind || !only.contains(action.kind))) ||
          !action.title ||
          action.disabled ||
          (!action.edit && !action.command && !provider.resolveCodeAction) ||
          result.push({ action, provider, baseline });
    }
    return result;
  }
  async listCodeActions(params, token) {
    let uri = params.textDocument.uri,
      document = this.documents.get(uri);
    if (!document || document.version !== params.version) return [];
    let entries = await this.collectCodeActions(document, makeRange(params.range), token);
    if (token.isCancellationRequested || document.version !== params.version) return [];
    let actions = new Map();
    return (
      this.codeActions.set(uri, actions),
      entries.map((entry) => {
        let id = ++this.nextCodeAction;
        actions.set(id, entry);
        let { action } = entry;
        return {
          title: action.title,
          kind: action.kind?.value,
          isPreferred: action.isPreferred,
          data: { uri, version: params.version, id },
        };
      })
    );
  }
  async sourceAction(options) {
    let command = this.commandRequest,
      document = command?.document;
    if (!document || document !== this.editor?.document) return;
    let version = document.version,
      kind = typeof options?.kind == "string" ? options.kind : "source",
      only = new api.CodeActionKind(kind),
      entries = api.CodeActionKind.Source.contains(only)
        ? await this.collectCodeActions(document, this.editor.selection, command.token, only)
        : [];
    if (command.token.isCancellationRequested) return;
    let choices = entries.filter(({ action }) => options?.preferred !== !0 || action.isPreferred);
    if (!choices.length) {
      command.result = { type: "status", message: `No source actions available for ${kind}` };
      return;
    }
    let apply = typeof options?.apply == "string" ? options.apply.toLowerCase() : "never",
      selected =
        apply === "first" || (apply === "ifsingle" && choices.length === 1)
          ? choices[0]
          : (
              await showQuickPick(
                choices.map((entry) => ({ label: entry.action.title, entry })),
                { placeHolder: "Select a source action" },
                command.token,
              )
            )?.entry;
    selected && (await this.applyCodeAction(document, version, selected, command.token));
  }
  async performCodeAction({ uri, version, id }, token) {
    let pending = this.codeActions.get(uri)?.get(id),
      document = this.documents.get(uri);
    if (!pending || document?.version !== version)
      throw new Error("Code action expired. Open Code Actions again.");
    await this.applyCodeAction(document, version, pending, token);
  }
  async applyCodeAction(document, version, pending, token) {
    let { action, provider, baseline } = pending;
    if (
      (this.commandRequest && (this.commandRequest.baseline = baseline),
      !action.edit &&
        !isCommand(action) &&
        provider.resolveCodeAction &&
        (action = (await provider.resolveCodeAction(action, token)) ?? action),
      action.disabled || token.isCancellationRequested || document.version !== version)
    )
      throw new Error("Code action expired");
    let command = isCommand(action) ? action : action.command;
    if (!action.edit && !command) throw new Error("The provider returned no edit or command");
    if (action.edit) {
      if (!(action.edit instanceof WorkspaceEdit)) throw TypeError("Expected a WorkspaceEdit");
      await this.applyWorkspaceEdit(action.edit, baseline);
    }
    command && (await this.commands.executeCommand(command.command, ...(command.arguments ?? [])));
  }
  async applyWorkspaceEdit(edit, baseline = workspaceBaseline(this.documents)) {
    let command = this.commandRequest,
      rename = messageContext.getStore()?.rename,
      owner = rename ?? command,
      origin = rename
        ? { rename: rename.id }
        : command?.document
          ? {
              command: command.id,
              uri: command.document.uri.toString(),
              version: command.document.version,
            }
          : void 0;
    if (!owner || !origin)
      throw new Error(
        "Workspace edits require an active extension command, code action or file rename",
      );
    let files = await workspaceFiles(edit, this.documents, baseline);
    if (!files.length) return;
    for (let file2 of files)
      file2.edits &&
        !this.documents.has(file2.uri) &&
        this.beforeWorkspaceWrite.fire(Uri.parse(file2.uri).fsPath);
    let id = `workspace-edit:${++this.nextEdit}`,
      ack = new Promise((resolve5) => this.editReplies.set(id, resolve5));
    this.send({ id, method: "dotdir/workspaceEdit", params: { ...origin, files } });
    let result = await ack;
    if (!Array.isArray(result)) throw new Error(result?.error ?? "Workspace edit was rejected");
    for (let { uri, version, text } of result)
      await this.handle("textDocument/didChange", {
        textDocument: { uri, version },
        contentChanges: [{ text }],
      });
    owner.baseline = workspaceBaseline(this.documents);
  }
  trackRenameTask(task) {
    return (messageContext.getStore()?.rename?.tasks.push(Promise.resolve(task)), task);
  }
  publishFileInterest(params) {
    this.send({ method: "dotdir/renameListener", params });
  }
  fileOperationEvent(emitter) {
    return (listener, receiver, subscriptions) => {
      let registration = emitter.event(listener, receiver),
        publish = () =>
          this.publishFileInterest({
            active: !!(this.renamed.listeners.size || this.willRename.listeners.size),
            create: !!(this.created.listeners.size || this.willCreate.listeners.size),
            delete: !!(this.deleted.listeners.size || this.willDelete.listeners.size),
          });
      emitter.listeners.size === 1 && publish();
      let disposable = new Disposable(() => {
        (registration.dispose(), emitter.listeners.size || publish());
      });
      return (subscriptions?.push(disposable), disposable);
    };
  }
  async prepareRename(files, token) {
    if (this.renamed.listeners.size) {
      let dirty = [...this.documents.values()].filter((doc) => doc.isDirty),
        documents = dirty.length ? dirty : [...this.documents.values()].slice(0, 1);
      await Promise.all(documents.map((doc) => this.symbols(doc.uri, "", token)));
    }
    let paths = files.map(({ oldUri, newUri }) => ({
      oldUri: Uri.parse(oldUri),
      newUri: Uri.parse(newUri),
    }));
    return this.prepareFileEdits(this.willRename, paths, token);
  }
  async prepareFileEdits(emitter, paths, token, documents = this.documents) {
    if (token.isCancellationRequested || !emitter.listeners.size) return [];
    let baseline = workspaceBaseline(documents),
      pending = [];
    for (let listener of emitter.listeners) {
      let dispatching = !0,
        waitUntil = (value) => {
          if (!dispatching) throw new Error("waitUntil must be called during file event dispatch");
          pending.push(
            Promise.resolve(value).then((edit) => {
              if (!(edit instanceof WorkspaceEdit)) return [];
              if (edit.operations.some((op) => !op.text))
                throw new Error("File event participants must return text edits");
              return workspaceFiles(edit, documents, baseline);
            }),
          );
        };
      try {
        Promise.resolve(listener({ files: paths, token, waitUntil })).catch(console.error);
      } catch (error) {
        console.error(error);
      } finally {
        dispatching = !1;
      }
    }
    let cancel,
      cancelled = new Promise((resolve5) => {
        cancel = token.onCancellationRequested(() => resolve5([]));
      });
    try {
      return (await Promise.race([Promise.allSettled(pending), cancelled])).flatMap((result) =>
        result.status === "fulfilled" ? result.value : (console.error(result.reason), []),
      );
    } finally {
      cancel?.dispose();
    }
  }
  async didRenameFiles(id, files) {
    if (!this.renamed.listeners.size) return;
    let event = {
        files: files.map(({ oldUri, newUri }) => ({
          oldUri: Uri.parse(oldUri),
          newUri: Uri.parse(newUri),
        })),
      },
      rename = { id, baseline: workspaceBaseline(this.documents), tasks: [] };
    await messageContext.run({ command: id, rename }, async () => {
      for (let listener of this.renamed.listeners)
        this.trackRenameTask(Promise.resolve().then(() => listener(event)));
      for (; rename.tasks.length;) {
        let results = await Promise.allSettled(rename.tasks.splice(0));
        for (let result of results) result.status === "rejected" && console.error(result.reason);
      }
    });
  }
  send(message) {
    if (this.disconnected) return;
    let body = JSON.stringify({ jsonrpc: "2.0", ...message }),
      length = Buffer.byteLength(body);
    if (length > 64 * 1024 * 1024)
      throw new Error("Extension message exceeds the 64 MiB transport limit");
    protocol(`Content-Length: ${length}\r
\r
${body}`);
  }
  stop() {
    return (this.stopping ??= Promise.resolve().then(async () => {
      for (let watcher of this.readers) watcher.close();
      (this.readers.clear(), await this.deactivate?.());
    }));
  }
  start(activateExtension) {
    let bytes = Buffer.alloc(0),
      size,
      queue = Promise.resolve(),
      commands = Promise.resolve();
    process.stdin.on("data", (chunk) => {
      for (bytes = Buffer.concat([bytes, chunk]); ;) {
        if (size === void 0) {
          let end = bytes.indexOf(`\r
\r
`);
          if (end < 0) {
            bytes.length > 8192 && process.exit(1);
            return;
          }
          ((size = Number(/Content-Length:\s*(\d+)/i.exec(bytes.subarray(0, end).toString())?.[1])),
            (!Number.isSafeInteger(size) || size > 128 * 1024 * 1024) && process.exit(1),
            (bytes = bytes.subarray(end + 4)));
        }
        if (bytes.length < size) return;
        let message = JSON.parse(bytes.subarray(0, size).toString());
        if (((bytes = bytes.subarray(size)), (size = void 0), message.method === void 0))
          this.editReplies.has(message.id) &&
            (this.editReplies.get(message.id)(message.result), this.editReplies.delete(message.id));
        else if (message.method === "dotdir/promptEvent")
          visibleQuickInput?.receive?.(message.params);
        else if (message.method === "dotdir/window") receiveServiceFrame(message.params);
        else if (message.method === "dotdir/cancelProgress")
          progressTasks.get(message.params.id)?.();
        else if (message.method === "dotdir/messageChoice")
          messageReplies.get(message.params.id)?.(message.params.choice);
        else if (message.method === "dotdir/filesystem")
          receiveFilesystem(servicePayload(message.params));
        else if (message.method === "$/cancelRequest")
          this.requests.get(message.params.id)?.cancel();
        else if (message.method === "exit") process.exit();
        else {
          let dispatch = () =>
            this.dispatch(message, activateExtension).catch((error) => console.error(error));
          message.method === "dotdir/executeCommand" ||
          message.method === "dotdir/performCodeAction"
            ? (commands = Promise.all([queue, commands]).then(dispatch))
            : message.method === "textDocument/onTypeFormatting" ||
                message.method === "textDocument/linkedEditingRange"
              ? queue.then(dispatch)
              : (queue = queue.then(dispatch));
        }
      }
    });
    let disconnect = () => {
      this.disconnected ||
        ((this.disconnected = !0),
        setTimeout(() => process.exit(), 700).unref(),
        this.stop()
          .catch((error) => console.error(error))
          .finally(() => process.exit()));
    };
    (process.stdin.on("end", disconnect), process.stdout.on("error", disconnect));
  }
  async dispatch({ id, method, params }, activateExtension) {
    let token = id === void 0 ? void 0 : new CancellationTokenSource();
    token && id !== void 0 && this.requests.set(id, token);
    let isCommand2 = method === "dotdir/executeCommand" || method === "dotdir/performCodeAction";
    if (isCommand2 && id === void 0) throw Error("Missing command request ID");
    isCommand2 &&
      id !== void 0 &&
      (this.commandRequest = {
        id,
        token: token.token,
        baseline: workspaceBaseline(this.documents),
      });
    try {
      let result = await messageContext.run({ command: id }, () =>
        this.handleWire(method, params, token?.token, activateExtension),
      );
      id !== void 0 && this.send({ id, result: result ?? null });
    } catch (error) {
      if (id !== void 0) {
        let { message, stack } = errorDetails(error);
        this.send({ id, error: { code: -32603, message, data: { stack } } });
      } else
        this.send({
          method: "window/logMessage",
          params: {
            type: 1,
            message: error instanceof Error ? (error.stack ?? error.message) : String(error),
          },
        });
    } finally {
      (isCommand2 && (this.commandRequest = void 0),
        token && (id !== void 0 && this.requests.delete(id), token.dispose()));
    }
  }
  publishCommands() {
    !this.activated ||
      this.commandsQueued ||
      ((this.commandsQueued = !0),
      queueMicrotask(() => {
        ((this.commandsQueued = !1),
          this.send({
            method: "dotdir/commandsChanged",
            params: { commands: this.registeredCommands() },
          }));
      }));
  }
  async activate(activateExtension) {
    if (!this.activating) {
      if (!activateExtension) throw Error("Missing extension activation handler");
      this.activating = messageContext.run({ activating: !0 }, () =>
        Promise.resolve().then(() => activateExtension(this.request, this.context(this.request))),
      );
      try {
        (await this.activating, (this.activated = !0), this.publishCommands());
      } catch (error) {
        this.send({ method: "dotdir/activationFailed", params: errorDetails(error) });
      }
    }
  }
  handleWire(method, params, token, activate) {
    return this.handle(method, params, token, activate);
  }
  async handle(...args) {
    let [method, params, providedToken, activateExtension] = args,
      token = providedToken ?? new CancellationTokenSource().token;
    if (method === "initialize")
      return (
        (this.request = params.initializationOptions),
        publishCommandCatalog(),
        (this.configuration = this.request.configuration),
        (this.configurationOverrides = this.request.configurationOverrides),
        (this.folders = (params.workspaceFolders ?? []).map((folder, index) => ({
          uri: Uri.parse(folder.uri),
          name: folder.name,
          index,
        }))),
        {
          capabilities: {
            textDocumentSync: { openClose: !0, change: 2, save: { includeText: !1 } },
            hoverProvider: !0,
            completionProvider: {},
            definitionProvider: !0,
            implementationProvider: !0,
            declarationProvider: !0,
            typeDefinitionProvider: !0,
          },
        }
      );
    if (method === "dotdir/configurationChanged" || method === "dotdir/userConfigurationChanged") {
      this.setConfiguration(params, method === "dotdir/userConfigurationChanged");
      return;
    }
    if (method === "dotdir/willSave") {
      let document2 = this.documents.get(params.textDocument.uri);
      return document2?.version !== params.textDocument.version ? [] : collectSaveEdits(document2);
    }
    if (method === "dotdir/prepareCreate" || method === "dotdir/prepareDelete")
      return this.prepareFileEdits(
        method.endsWith("Create") ? this.willCreate : this.willDelete,
        params.files.map((uri) => Uri.parse(uri)),
        token,
      );
    if (method === "dotdir/didCreate" || method === "dotdir/didDelete")
      return (
        (method.endsWith("Create") ? this.created : this.deleted).fire({
          files: params.files.map((uri) => Uri.parse(uri)),
        }),
        null
      );
    if (method === "dotdir/prepareRename") return this.prepareRename(params.files, token);
    if (method === "dotdir/didRenameFiles") {
      let id = messageContext.getStore()?.command;
      if (id === void 0) throw Error("Missing rename request ID");
      return this.didRenameFiles(id, params.files);
    }
    if (method === "dotdir/restorePanel")
      return restorePanel(params, () => this.activate(activateExtension));
    if (method === "dotdir/uriCallback")
      return (
        await this.activate(activateExtension), deliverCallback(params.extension, params.uri)
      );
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
      let item = params.textDocument,
        uri = Uri.parse(item.uri),
        document2 = new TextDocument({ ...item, uri, fileName: uri.fsPath }),
        session = this,
        previousTab = this.tabGroup.activeTab,
        tab = {
          input: new TabInputText(uri),
          label: basename2(uri.path),
          isPinned: !1,
          isPreview: !1,
          group: this.tabGroup,
          get isActive() {
            return session.editor?.document === document2;
          },
          get isDirty() {
            return document2.isDirty;
          },
        };
      if (
        (this.documents.set(item.uri, document2),
        ownDiagnostics(item.uri).length && this.publish(item.uri),
        publishCommandCatalog(),
        this.tabs.set(item.uri, tab),
        (this.editor = this.textEditor(document2, new Selection(0, 0, 0, 0))),
        this.activated ? this.open.fire(document2) : await this.activate(activateExtension),
        !this.activated)
      )
        return;
      (liveEditors ||
        this.tabsChanged.fire({
          opened: [tab],
          closed: [],
          changed: previousTab ? [previousTab] : [],
        }),
        liveEditors || this.visibleEditorsChanged.fire(this.visibleEditors()),
        liveEditors || this.active.fire(this.editor),
        this.publishEditorProviders(),
        this.send({ method: "dotdir/documentReady", params: { uri: item.uri } }));
      return;
    }
    if (method === "textDocument/didChange") {
      let document2 = this.documents.get(params.textDocument.uri);
      if (!document2 || document2.version >= params.textDocument.version) return;
      (this.codeActions.delete(params.textDocument.uri),
        this.completionLists.delete(params.textDocument.uri));
      let contentChanges = params.contentChanges.map(({ range, text }) => {
        let start = range ? document2.offsetAt(range.start) : 0,
          end = range ? document2.offsetAt(range.end) : document2.text.length,
          change = {
            text,
            range: range
              ? makeRange(range)
              : new Range(document2.positionAt(0), document2.positionAt(end)),
            rangeOffset: start,
            rangeLength: end - start,
          };
        return (
          document2.update(
            document2.text.slice(0, start) + text + document2.text.slice(end),
            params.textDocument.version,
          ),
          change
        );
      });
      ((document2.isDirty = !0),
        this.change.fire({
          document: document2,
          contentChanges,
          reason: changeReason(params.dotdirHistory),
        }),
        refreshInteractions());
      return;
    }
    if (method === "textDocument/didSave") {
      let document2 = this.documents.get(params.textDocument.uri);
      document2 && ((document2.isDirty = !1), this.save.fire(document2));
      return;
    }
    if (method === "textDocument/didClose") {
      let { uri } = params.textDocument,
        document2 = this.documents.get(uri),
        tab = this.tabs.get(uri);
      if (!document2 || !tab) return;
      (this.documents.delete(uri),
        this.lenses.delete(uri),
        publishCommandCatalog(),
        this.tabs.delete(uri),
        this.codeActions.delete(uri),
        this.completionLists.delete(uri),
        (document2.isClosed = !0),
        this.close.fire(document2));
      let activeChanged = this.editor?.document === document2;
      if (activeChanged) {
        let next = [...this.documents.values()].at(-1);
        this.editor = next && this.textEditor(next, new Selection(0, 0, 0, 0));
      }
      let activeTab = this.tabGroup.activeTab;
      (liveEditors ||
        this.tabsChanged.fire({
          opened: [],
          closed: [tab],
          changed: activeChanged && activeTab ? [activeTab] : [],
        }),
        liveEditors || this.visibleEditorsChanged.fire(this.visibleEditors()),
        activeChanged && !liveEditors && this.active.fire(this.editor));
      return;
    }
    if (method === "dotdir/executeCommand" || method === "dotdir/performCodeAction") {
      await this.activating;
      let document2 = this.documents.get(params.textDocument.uri);
      if (!document2) throw new Error("The editor document is no longer open");
      let { anchor, active } = params,
        selection = new Selection(anchor.line, anchor.character, active.line, active.character),
        changed = this.editor?.document !== document2,
        request = this.commandRequest;
      if (!request) throw Error("Missing command context");
      ((request.document = document2),
        (this.editor = this.textEditor(document2, selection)),
        changed && !liveEditors && this.active.fire(this.editor),
        method === "dotdir/performCodeAction"
          ? await this.performCodeAction(params.action, token)
          : params.command === "dotdir.runLens" && params.lens
            ? await this.runLens(document2, params.lens)
            : params.command === "dotdir.colorPresentation"
              ? await chooseColor(this.editor, token)
              : params.command.startsWith("dotdir.hierarchy.") &&
                  Object.hasOwn(hierarchyDirections, params.command.slice(17))
                ? await browseHierarchy(
                    {
                      providers: this.providers,
                      commandRequest: request,
                      goToLocations: this.goToLocations.bind(this),
                    },
                    params.command.slice(17),
                    document2,
                    selection.active,
                    token,
                  )
                : await this.commands.executeCommand(
                    params.command,
                    ...desktopCommandArguments(params.arguments ?? []),
                  ));
      let result = request.result;
      return result && { ...result, documentVersion: document2.version };
    }
    if (method === "dotdir/openNavigationTarget") {
      let uri = Uri.parse(params.uri);
      if (!this.contentProviders.has(uri.scheme)) return !1;
      let { line, character } = params.range.start;
      return (
        await this.showTextDocument(uri, {
          viewColumn: -2,
          preserveFocus: !1,
          selection: new Range(line, character, line, character),
        }),
        !0
      );
    }
    if (method === "dotdir/acceptInline") {
      let command = this.inlineCommands.get(params.id);
      return (
        this.inlineCommands.delete(params.id),
        command &&
          (await this.commands.executeCommand(command.command, ...(command.arguments ?? []))),
        null
      );
    }
    if (method === "textDocument/inlineCompletion") {
      await this.activating;
      let doc = this.documents.get(params.textDocument.uri);
      if (!doc) return [];
      let version = doc.version,
        position2 = new Position(params.position.line, params.position.character),
        context = { triggerKind: params.context.triggerKind - 1, selectedCompletionInfo: void 0 },
        results = [],
        providers = this.providers.get("InlineCompletionItem") ?? [];
      for (let entry of providers) {
        if (!documentMatches(entry.selector, doc)) continue;
        let result = await entry.provider.provideInlineCompletionItems(
          doc,
          position2,
          context,
          token,
        );
        if (token.isCancellationRequested || doc.version !== version) return [];
        if (providers.has(entry))
          for (let item of result?.items ?? result ?? []) {
            let snippet =
                item.insertText != null &&
                typeof item.insertText == "object" &&
                typeof item.insertText.value == "string",
              command;
            if (item.command) {
              let id = ++this.nextInline;
              (this.inlineCommands.set(id, item.command),
                this.inlineCommands.size > 512 &&
                  this.inlineCommands.delete(this.inlineCommands.keys().next().value),
                (command = { title: "", command: "dotdir.acceptInline", arguments: [id] }));
            }
            results.push({
              insertText: snippet ? item.insertText.value : item.insertText,
              insertTextFormat: snippet ? 2 : 1,
              filterText: item.filterText,
              range: item.range,
              command,
            });
          }
      }
      return results;
    }
    if (method === "dotdir/semanticTokens") {
      await this.activating;
      let document2 = this.documents.get(params.textDocument.uri),
        entry = document2 && this.semanticProvider(document2);
      if (
        !entry ||
        document2.version !== params.version ||
        this.semanticGeneration !== params.generation
      )
        return null;
      let { provider, legend, mode } = entry,
        ticket = {};
      mode === "full" && this.semanticRequests.set(document2, ticket);
      let current2 = () =>
        !token.isCancellationRequested &&
        this.documents.get(params.textDocument.uri) === document2 &&
        document2.version === params.version &&
        this.semanticGeneration === params.generation &&
        (mode === "range" || this.semanticRequests.get(document2) === ticket);
      if (!current2()) return null;
      let previous = this.semanticCache.get(document2),
        value;
      if (mode === "range") {
        if (!params.range) throw Error("Expected semantic token range");
        value = await provider.provideDocumentRangeSemanticTokens(
          document2,
          makeRange(params.range),
          token,
        );
      } else {
        if (
          previous?.generation === params.generation &&
          previous.provider === provider &&
          provider.provideDocumentSemanticTokensEdits
        )
          try {
            let delta = await provider.provideDocumentSemanticTokensEdits(
              document2,
              previous.id,
              token,
            );
            if (!current2()) return null;
            if (delta?.edits !== void 0) {
              let data2 = patchSemanticTokens(previous.data, delta.edits, legend);
              data2 && (value = { data: data2, resultId: delta.resultId });
            } else delta?.data && (value = delta);
          } catch (error) {
            if (!current2()) return null;
            console.warn("Requesting full semantic tokens after failed incremental update", error);
          }
        value || (value = await provider.provideDocumentSemanticTokens(document2, token));
      }
      if (!current2()) return null;
      let data = Array.from(value?.data ?? []);
      return (
        mode === "full" &&
          (typeof value?.resultId == "string" && data.length % 5 === 0
            ? this.semanticCache.set(document2, {
                provider,
                generation: params.generation,
                id: value.resultId,
                data,
              })
            : this.semanticCache.delete(document2)),
        { language: document2.languageId, legend, data }
      );
    }
    if (method === "dotdir/visibleLenses")
      return (await this.activating, this.visibleLenses(params, token));
    if (method === "textDocument/inlayHint")
      return (
        await this.activating,
        (await this.inlayHints(params.textDocument.uri, makeRange(params.range), token)).map(
          (hint) => ({
            position: hint.position,
            kind: hint.kind,
            label:
              typeof hint.label == "string"
                ? hint.label
                : hint.label.map((part) => part.value).join(""),
            paddingLeft: !!hint.paddingLeft,
            paddingRight: !!hint.paddingRight,
          }),
        )
      );
    if (method === "textDocument/signatureHelp") {
      await this.activating;
      let uri = params.textDocument.uri,
        doc = this.documents.get(uri);
      if (!doc) return null;
      let context = {
          ...(params.context ?? {
            triggerKind: 1,
            triggerCharacter: void 0,
            isRetrigger: !1,
            activeSignatureHelp: void 0,
          }),
        },
        previous = context.isRetrigger ? this.signatures.get(doc)?.help : void 0;
      previous && (context.activeSignatureHelp = previous);
      let current2 = { help: previous };
      this.signatures.set(doc, current2);
      let help = await this.signatureHelp(
        uri,
        new Position(params.position.line, params.position.character),
        token,
        context,
      );
      if (((current2.help = help), !help)) return null;
      let signature = help.signatures[help.activeSignature ?? 0] ?? help.signatures[0],
        parameter =
          signature.parameters?.[signature.activeParameter ?? help.activeParameter ?? 0]?.label,
        label = signature.label,
        start =
          typeof parameter == "string" ? label.indexOf(parameter, label.indexOf("(") + 1) : -1,
        span = Array.isArray(parameter)
          ? parameter
          : start < 0
            ? void 0
            : [start, start + parameter.length];
      return { label, highlight: span?.map((offset) => Buffer.byteLength(label.slice(0, offset))) };
    }
    if (method === "dotdir/documentSymbols" || method === "dotdir/workspaceSymbols")
      return (
        await this.activating,
        method === "dotdir/workspaceSymbols" && (this.symbolSearchToken = token),
        this.symbolRows(
          method === "dotdir/documentSymbols" ? Uri.parse(params.textDocument.uri) : void 0,
          params.query ?? "",
          token,
        )
      );
    if (method === "dotdir/resolveWorkspaceSymbol") {
      let entry = this.symbolsToResolve.get(params.id);
      if (!entry) throw new Error("Search results changed. Search again.");
      let symbol =
        (await entry.provider.resolveWorkspaceSymbol(entry.symbol, token)) ?? entry.symbol;
      if (!symbol.location?.range) throw new Error("The provider returned no symbol location");
      return { uri: symbol.location.uri.toString(), range: symbol.location.range };
    }
    if (
      method === "textDocument/implementation" ||
      method === "textDocument/declaration" ||
      method === "textDocument/typeDefinition"
    )
      return (
        await this.activating,
        (
          await this.navigationTargets(
            method,
            params.textDocument.uri,
            new Position(params.position.line, params.position.character),
            token,
          )
        ).map((item) =>
          item.targetUri
            ? {
                uri: item.targetUri.toString(),
                range: item.targetSelectionRange ?? item.targetRange,
              }
            : { uri: item.uri.toString(), range: item.range },
        )
      );
    if (
      method === "textDocument/onTypeFormatting" ||
      method === "textDocument/linkedEditingRange"
    ) {
      await this.activating;
      let doc = this.documents.get(params.textDocument.uri);
      if (!doc) return null;
      let version = doc.version,
        format = method === "textDocument/onTypeFormatting",
        kind2 = format ? "OnTypeFormattingEdit" : "LinkedEditingRange";
      for (let item of this.providers.get(kind2) ?? []) {
        if (
          !documentMatches(item.selector, doc) ||
          (format && !item.triggerCharacters.includes(params.ch))
        )
          continue;
        let position2 = new Position(params.position.line, params.position.character),
          result = format
            ? await item.provider.provideOnTypeFormattingEdits(
                doc,
                position2,
                params.ch,
                params.options,
                token,
              )
            : await item.provider.provideLinkedEditingRanges(doc, position2, token);
        if (
          token.isCancellationRequested ||
          doc.version !== version ||
          this.documents.get(params.textDocument.uri) !== doc
        )
          return null;
        if (result)
          return format
            ? result
            : { ranges: result.ranges, wordPattern: editingPattern(result.wordPattern) };
      }
      return null;
    }
    if (method === "textDocument/formatting" || method === "textDocument/rangeFormatting")
      return (
        await this.activating,
        this.formatDocument(
          params.textDocument.uri,
          method === "textDocument/rangeFormatting" ? makeRange(params.range) : void 0,
          params.options,
          token,
        )
      );
    if (
      method === "textDocument/references" ||
      method === "textDocument/prepareRename" ||
      method === "dotdir/renameSymbol"
    )
      return (await this.activating, this.symbolRequest(method, params, token));
    if (method === "textDocument/codeAction")
      return (await this.activating, this.listCodeActions(params, token));
    if (method === "completionItem/resolve") {
      if (!params.data) return null;
      let { uri, list, index } = params.data,
        batch = this.completionLists.get(uri);
      if (!batch || batch.id !== list || !batch.items[index]) return null;
      let item = batch.items[index];
      batch.resolved.has(index) ||
        batch.resolved.set(
          index,
          Promise.resolve(batch.provider.resolveCompletionItem(item, token))
            .then((resolved2) => wireCompletionItem(resolved2 ?? item))
            .catch((error) => {
              throw (batch.resolved.delete(index), error);
            }),
        );
      let resolved = await batch.resolved.get(index);
      return this.completionLists.get(uri) === batch && !token.isCancellationRequested
        ? resolved
        : null;
    }
    if (method === "dotdir/selectionRanges") {
      let doc = this.documents.get(params.textDocument.uri);
      if (!doc) return [];
      let version = doc.version;
      for (let { selector, provider: p } of this.providers.get("SelectionRange") ?? []) {
        if (!documentMatches(selector, doc)) continue;
        let result = await p.provideSelectionRanges(doc, [asPoint(params.position)], token);
        if (token.isCancellationRequested || doc.version !== version) return [];
        let ranges = [],
          seen = new Set();
        for (
          let node = result?.[0];
          node && !seen.has(node) && ranges.length < 256;
          node = node.parent
        )
          (seen.add(node), ranges.push(node.range));
        if (ranges.length) return ranges;
      }
      return [];
    }
    if (
      method !== "textDocument/hover" &&
      method !== "textDocument/completion" &&
      method !== "textDocument/definition"
    )
      return;
    let selected = providerKinds.get(method);
    if (!selected) return;
    await this.activating;
    let document = this.documents.get(params.textDocument.uri);
    if (!document) return;
    let [kind, action] = selected,
      position = new Position(params.position.line, params.position.character);
    if (kind === "Definition" && this.providers.has("DocumentLink")) {
      let link = await linkedDefinition(document, position, token);
      if (link) return link;
    }
    kind === "CompletionItem" && this.completionLists.delete(params.textDocument.uri);
    for (let { selector, provider, triggerCharacters } of this.providers.get(kind) ?? []) {
      if (!documentMatches(selector, document)) continue;
      let context = {
        triggerKind: (params.context?.triggerKind ?? 1) - 1,
        triggerCharacter: params.context?.triggerCharacter,
      };
      kind === "CompletionItem" &&
        context.triggerKind === 1 &&
        !triggerCharacters.includes(context.triggerCharacter) &&
        (context = { triggerKind: 0 });
      let result = await provider[action](document, position, token, context);
      if (result == null) continue;
      if (kind !== "CompletionItem") return languageResult(kind, result);
      let items = Array.isArray(result) ? result : result.items,
        uri = params.textDocument.uri,
        list = ++this.nextCompletionList,
        canResolve = typeof provider.resolveCompletionItem == "function";
      return (
        canResolve &&
          this.completionLists.set(uri, { id: list, provider, items, resolved: new Map() }),
        {
          isIncomplete: !!result.isIncomplete,
          items: items.map((item, index) => ({
            ...wireCompletionItem(item),
            data: canResolve ? { uri, list, index } : void 0,
          })),
        }
      );
    }
  }
};
function makeRange({ start, end }) {
  return new Range(start.line, start.character, end.line, end.character);
}
function languageResult(kind, result) {
  if (kind === "Hover" && "contents" in result)
    return {
      contents: {
        kind: "markdown",
        value: (Array.isArray(result.contents) ? result.contents : [result.contents]).map((item) =>
          typeof item == "string"
            ? item
            : "language" in item && item.language
              ? `
\`\`\`${item.language}
${item.value}
\`\`\`
`
              : item.value,
        ).join(`

`),
      },
      range: result.range,
    };
  if (kind === "Definition" && !("contents" in result)) {
    let location = (item) =>
      "targetUri" in item
        ? { ...item, targetUri: item.targetUri.toString() }
        : { uri: item.uri.toString(), range: item.range };
    return "uri" in result ? location(result) : result.map(location);
  }
}
function wireCompletionItem(item) {
  let label = typeof item.label == "string" ? item.label : item.label.label,
    insertion = item.insertText,
    snippet = insertion != null && typeof insertion == "object",
    insertText = snippet ? insertion.value : insertion,
    replacement = insertText ?? label,
    textEdit =
      item.range && "inserting" in item.range
        ? { insert: item.range.inserting, replace: item.range.replacing, newText: replacement }
        : item.range && { range: item.range, newText: replacement };
  return {
    label,
    kind: item.kind === void 0 ? void 0 : item.kind + 1,
    detail: item.detail,
    documentation:
      typeof item.documentation == "object"
        ? { kind: "markdown", value: item.documentation.value }
        : item.documentation,
    insertText,
    insertTextFormat: snippet ? 2 : 1,
    sortText: item.sortText,
    filterText: item.filterText,
    preselect: item.preselect,
    textEdit: item.textEdit ?? textEdit,
    additionalTextEdits: item.additionalTextEdits,
    commitCharacters: item.commitCharacters,
  };
}
var commandProviders = new Map(),
  providerJobs = new Map(),
  nextProvider = 0,
  publishedProviders = "[]";
function commandProvider(kind) {
  return (selector, provider, ...args) => {
    let owner = commandLog.getStore() ?? current?.extensionId;
    if (!owner) throw Error("Missing extension identity for editor provider");
    let handle = ++nextProvider,
      session = new LanguageSession(api, !0);
    ((session.applyWorkspaceEdit = async (edit, baseline) => {
      if (!(await applyBackgroundText(edit, baseline))) throw Error("Workspace edit rejected");
    }),
      (session.publishEditorProviders = () => publishCommandProviders()));
    let entry = {
      handle,
      owner,
      kind,
      selector,
      provider,
      session,
      interactions: {},
      dispose: void 0,
    };
    for (let method of [
      "provideDocumentHighlights",
      "provideDocumentLinks",
      "resolveDocumentLink",
      "provideFoldingRanges",
      "provideDocumentColors",
      "provideColorPresentations",
    ]) {
      let callback = Reflect.get(provider, method);
      typeof callback == "function" &&
        (entry.interactions[method] = (...args2) =>
          commandLog.run(owner, () => Reflect.apply(callback, provider, args2)));
    }
    commandProviders.set(handle, entry);
    let registration,
      dispose = () => {
        if (commandProviders.delete(handle)) {
          for (let job of providerJobs.values()) job.entry === entry && job.source.cancel();
          (registration?.dispose(), publishCommandProviders());
        }
      };
    entry.dispose = dispose;
    try {
      ((registration =
        kind === "Configuration"
          ? session.configure(selector, provider)
          : session.register(kind, selector, provider, args)),
        publishCommandProviders());
    } catch (error) {
      throw (dispose(), error);
    }
    return new Disposable(dispose);
  };
}
function publishCommandProviders() {
  let docs = [];
  for (let { handle, owner, selector, session } of commandProviders.values()) {
    let next = new Map();
    for (let { document } of liveEditors?.visible ?? [])
      documentMatches(selector, document) && next.set(document.uri.toString(), document);
    for (let [uri, doc] of session.documents)
      next.get(uri) !== doc &&
        (session.semanticCache.delete(doc),
        session.semanticRequests.delete(doc),
        session.signatures.delete(doc),
        session.lenses.delete(uri),
        session.codeActions.delete(uri),
        session.completionLists.delete(uri));
    ((session.documents = next),
      (session.send = ({ params }) => {
        let doc = next.get(params.uri),
          revision = doc && documentRevisions.get(doc);
        revision &&
          docs.push({
            handle,
            owner,
            uri: params.uri,
            revision,
            providers: { ...params, willSave: !1 },
          });
      }),
      LanguageSession.prototype.publishEditorProviders.call(session));
  }
  let key = JSON.stringify(docs);
  key !== publishedProviders &&
    ((publishedProviders = key), windowEvent({ kind: "editorRegistrations", docs }));
}
async function commandProviderRequest(event) {
  let { id } = event;
  if (event.cancel) {
    providerJobs.get(id)?.source.cancel();
    return;
  }
  let { handle, uri, revision, method, params } = event,
    entry = commandProviders.get(handle),
    source = new CancellationTokenSource();
  providerJobs.set(id, { entry, source });
  try {
    let doc = entry?.session.documents.get(uri);
    if (!doc || documentRevisions.get(doc) !== revision) throw Error("Editor registration expired");
    let { session, owner } = entry,
      token = source.token,
      result = await commandLog.run(owner, async () => {
        if (method === "dotdir/executeCommand" && params.command?.startsWith("dotdir.hierarchy.")) {
          if (!params.active) throw Error("Missing hierarchy position");
          let direction = params.command.slice(17);
          if (!Object.hasOwn(hierarchyDirections, direction)) return null;
          let request = Object.create(session);
          return (
            (request.commandRequest = {}),
            await browseHierarchy(request, direction, doc, asPoint(params.active), token),
            request.commandRequest.result ?? null
          );
        }
        if (method === "dotdir/executeCommand" && params.command === "dotdir.colorPresentation") {
          if (!params.active) throw Error("Missing color position");
          let editor = liveEditors?.visible.find((e) => e.document === doc);
          if (!editor) throw Error("Color editor closed");
          return chooseColor(
            {
              document: doc,
              selection: { active: asPoint(params.active) },
              edit: (fn) => editor.edit(fn),
            },
            token,
          );
        }
        if (method === "dotdir/visibleLenses") {
          let { textDocument, generation, rows } = params;
          if (!textDocument || generation === void 0 || !rows) throw Error("Missing lens viewport");
          return (
            await session.visibleLenses(
              { textDocument, generation, rows, version: doc.version },
              token,
            )
          ).map((lens) => ({ ...lens, version: params.version }));
        }
        return method === "dotdir/executeCommand" &&
          params.command === "dotdir.runLens" &&
          params.lens
          ? session.runLens(doc, { ...params.lens, version: doc.version })
          : method === "dotdir/performCodeAction" && params.action
            ? session.performCodeAction(params.action, token)
            : ((method === "textDocument/codeAction" || method === "dotdir/semanticTokens") &&
                (params.version = doc.version),
              session.handleWire(method, params, token));
      });
    token.isCancellationRequested ||
      windowEvent({ kind: "editorResult", id, result: result ?? null });
  } catch (error) {
    source.token.isCancellationRequested ||
      windowEvent({
        kind: "editorResult",
        id,
        error: error instanceof Error ? error.message : String(error),
      });
  } finally {
    (providerJobs.delete(id), source.dispose());
  }
}
var commandFileSessions = new Map(),
  commandFileInterest = new Map();
function dropCommandFiles(owner) {
  (commandFileSessions.delete(owner), commandFileInterest.delete(owner), publishCommandCatalog());
}
function commandFileEvents() {
  function listen(select) {
    return (...args) => {
      let owner = commandLog.getStore() ?? current?.extensionId;
      if (!owner) throw Error("Missing extension identity for file listener");
      let session = commandFileSessions.get(owner);
      return (
        session ||
          ((session = new LanguageSession(api, !0)),
          commandFileSessions.set(owner, session),
          (session.publishFileInterest = (params) => {
            commandFileSessions.get(owner) === session &&
              (Object.values(params).some(Boolean)
                ? commandFileInterest.set(owner, params)
                : commandFileInterest.delete(owner),
              publishCommandCatalog());
          })),
        select(session)(...args)
      );
    };
  }
  return {
    onWillCreateFiles: listen((s) => s.fileOperationEvent(s.willCreate)),
    onWillDeleteFiles: listen((s) => s.fileOperationEvent(s.willDelete)),
    onWillRenameFiles: listen((s) => s.fileOperationEvent(s.willRename)),
    onDidCreateFiles: listen((s) => s.fileOperationEvent(s.created)),
    onDidDeleteFiles: listen((s) => s.fileOperationEvent(s.deleted)),
    onDidRenameFiles: listen((s) => s.fileOperationEvent(s.renamed)),
  };
}
async function commandFileOperation({ owner, id, method, files }) {
  let session = commandFileSessions.get(owner),
    edits = [];
  try {
    if (!session) return;
    await commandLog.run(owner, async () => {
      let source = new CancellationTokenSource(),
        timer = setTimeout(() => source.cancel(), 15e3);
      try {
        let docs = new Map(api.workspace.textDocuments.map((doc) => [doc.uri.toString(), doc]));
        if (method === "dotdir/prepareRename" || method === "dotdir/didRenameFiles") {
          let paths = files.map(({ oldUri, newUri }) => ({
            oldUri: Uri.parse(oldUri),
            newUri: Uri.parse(newUri),
          }));
          if (!id) return session.renamed.fire({ files: paths });
          edits = await session.prepareFileEdits(session.willRename, paths, source.token, docs);
        } else {
          let paths = files.map((uri) => {
              if (typeof uri != "string") throw TypeError("Expected a file URI");
              return Uri.parse(uri);
            }),
            create = method === "dotdir/prepareCreate" || method === "dotdir/didCreate";
          if (!id) return (create ? session.created : session.deleted).fire({ files: paths });
          edits = await session.prepareFileEdits(
            create ? session.willCreate : session.willDelete,
            paths,
            source.token,
            docs,
          );
        }
      } finally {
        (clearTimeout(timer), source.dispose());
      }
    });
  } catch (error) {
    console.error(error);
  } finally {
    id && windowEvent({ kind: "fileEdits", id, files: edits });
  }
}
var SnippetString = class _SnippetString {
    #next = 1;
    constructor(value = "") {
      this.value = value;
    }
    appendText(text) {
      return ((this.value += text.replace(/[\\$}]/g, "\\$&")), this);
    }
    appendTabstop(number = this.#next++) {
      return ((this.value += `$${number}`), this);
    }
    #nested(value) {
      let child = new _SnippetString();
      return (
        (child.#next = this.#next),
        typeof value == "function" ? value(child) : child.appendText(value),
        (this.#next = child.#next),
        child.value
      );
    }
    appendPlaceholder(value, number = this.#next++) {
      return ((this.value += `\${${number}:${this.#nested(value)}}`), this);
    }
    appendChoice(values, number = this.#next++) {
      let choices = values.map((value) => value.replace(/[\\,|]/g, "\\$&"));
      return ((this.value += `\${${number}|${choices.join(",")}|}`), this);
    }
    appendVariable(name, fallback) {
      return (
        (this.value += `\${${name}${fallback === void 0 ? "" : `:${this.#nested(fallback)}`}}`),
        this
      );
    }
  },
  MarkdownString = class {
    constructor(value = "", supportThemeIcons = !1) {
      ((this.value = value), (this.supportThemeIcons = supportThemeIcons));
    }
    appendMarkdown(value) {
      return ((this.value += value), this);
    }
    appendText(value) {
      return this.appendMarkdown(value.replace(/[\\`*_{}[\]()#+.!<>~-]/g, "\\$&"));
    }
    appendCodeblock(value, language = "") {
      return this.appendMarkdown(`
\`\`\`${language}
${value}
\`\`\`
`);
    }
  };
function enumValues(names, first = 0) {
  return Object.fromEntries(
    names.flatMap((name, i) => [
      [name, first + i],
      [first + i, name],
    ]),
  );
}
var runtimeEnums = {
  UIKind: enumValues(["Desktop", "Web"], 1),
  ExtensionMode: enumValues(["Production", "Development", "Test"], 1),
  SyntaxTokenType: enumValues(["Other", "Comment", "String", "RegEx"]),
  IndentAction: enumValues(["None", "Indent", "IndentOutdent", "Outdent"]),
  TextDocumentChangeReason: enumValues(["Undo", "Redo"], 1),
};
function changeReason(action) {
  if (action === "undo") return runtimeEnums.TextDocumentChangeReason.Undo;
  if (action === "redo") return runtimeEnums.TextDocumentChangeReason.Redo;
}
var providerTypes = {
  InlineCompletionTriggerKind: enumValues(["Invoke", "Automatic"]),
  SemanticTokensEdit: class {
    constructor(start, deleteCount, data) {
      Object.assign(this, { start, deleteCount, data });
    }
  },
  SemanticTokensEdits: class {
    constructor(edits, resultId) {
      Object.assign(this, { edits, resultId });
    }
  },
  Color: class {
    constructor(red, green, blue, alpha) {
      Object.assign(this, { red, green, blue, alpha });
    }
  },
  ColorInformation: class {
    constructor(range, color) {
      Object.assign(this, { range, color });
    }
  },
  ColorPresentation: class {
    constructor(label) {
      this.label = label;
    }
  },
  InlineCompletionItem: class {
    constructor(insertText, range, command) {
      Object.assign(this, { insertText, range, command });
    }
  },
  InlineCompletionList: class {
    constructor(items = []) {
      this.items = items;
    }
  },
  TextEditorCursorStyle: enumValues(
    ["Line", "Block", "Underline", "LineThin", "BlockOutline", "UnderlineThin"],
    1,
  ),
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
      return !this.value || kind.value === this.value || kind.value.startsWith(`${this.value}.`);
    }
    intersects(kind) {
      return this.contains(kind) || kind.contains(this);
    }
  },
  Diagnostic: class {
    constructor(range, message, severity = 0) {
      Object.assign(this, { range, message, severity });
    }
  },
  DiagnosticRelatedInformation: class {
    constructor(location, message) {
      Object.assign(this, { location, message });
    }
  },
  CodeAction: class {
    constructor(title, kind) {
      Object.assign(this, { title, kind });
    }
  },
  CodeActionTriggerKind: enumValues(["Invoke", "Automatic"], 1),
  CodeLens: class {
    constructor(range, command) {
      ((this.range = range), (this.command = command));
    }
    get isResolved() {
      return this.command !== void 0;
    }
  },
  InlayHint: class {
    constructor(position, label, kind) {
      Object.assign(this, { position, label, kind });
    }
  },
  InlayHintLabelPart: class {
    constructor(value) {
      this.value = value;
    }
  },
  InlayHintKind: enumValues(["Type", "Parameter"], 1),
  SignatureHelp: class {
    signatures = [];
    activeSignature = 0;
    activeParameter = 0;
  },
  SignatureInformation: class {
    parameters = [];
    constructor(label, documentation) {
      Object.assign(this, { label, documentation });
    }
  },
  ParameterInformation: class {
    constructor(label, documentation) {
      Object.assign(this, { label, documentation });
    }
  },
  SignatureHelpTriggerKind: enumValues(["Invoke", "TriggerCharacter", "ContentChange"], 1),
  DocumentSymbol: class {
    children = [];
    constructor(name, detail, kind, range, selectionRange) {
      Object.assign(this, { name, detail, kind, range, selectionRange });
    }
  },
  SymbolInformation: class {
    constructor(name, kind, container, location, containerName = "") {
      if (typeof container == "string") {
        if (!location || !("range" in location)) throw TypeError("Expected a symbol location");
        ((this.containerName = container), (this.location = location));
      } else {
        let uri =
          location && "scheme" in location ? location : api.window.activeTextEditor?.document.uri;
        if (!uri) throw Error("A symbol requires a URI when no editor is active");
        ((this.containerName = containerName), (this.location = new api.Location(uri, container)));
      }
      Object.assign(this, { name, kind });
    }
  },
  SymbolKind: enumValues([
    "File",
    "Module",
    "Namespace",
    "Package",
    "Class",
    "Method",
    "Property",
    "Field",
    "Constructor",
    "Enum",
    "Interface",
    "Function",
    "Variable",
    "Constant",
    "String",
    "Number",
    "Boolean",
    "Array",
    "Object",
    "Key",
    "Null",
    "EnumMember",
    "Struct",
    "Event",
    "Operator",
    "TypeParameter",
  ]),
  SymbolTag: { Deprecated: 1 },
  CompletionItem: class {
    constructor(label, kind) {
      Object.assign(this, { label, kind });
    }
  },
  CompletionList: class {
    constructor(items = [], isIncomplete = !1) {
      Object.assign(this, { items, isIncomplete });
    }
  },
  SnippetTextEdit: class {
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
  Hover: class {
    constructor(contents, range) {
      Object.assign(this, { contents, range });
    }
  },
  Location: class {
    constructor(uri, range) {
      Object.assign(this, {
        uri,
        range: range instanceof Position ? new Range(range, range) : range,
      });
    }
  },
  DiagnosticSeverity: enumValues(["Error", "Warning", "Information", "Hint"]),
  DiagnosticTag: enumValues(["Unnecessary", "Deprecated"], 1),
  CompletionTriggerKind: enumValues([
    "Invoke",
    "TriggerCharacter",
    "TriggerForIncompleteCompletions",
  ]),
  CompletionItemKind: enumValues([
    "Text",
    "Method",
    "Function",
    "Constructor",
    "Field",
    "Variable",
    "Class",
    "Interface",
    "Module",
    "Property",
    "Unit",
    "Value",
    "Enum",
    "Keyword",
    "Snippet",
    "Color",
    "File",
    "Reference",
    "Folder",
    "EnumMember",
    "Constant",
    "Struct",
    "Event",
    "Operator",
    "TypeParameter",
  ]),
  CompletionItemTag: enumValues(["Deprecated"], 1),
};
for (let [name, value] of Object.entries({
  Empty: "",
  QuickFix: "quickfix",
  Refactor: "refactor",
  RefactorExtract: "refactor.extract",
  RefactorInline: "refactor.inline",
  RefactorRewrite: "refactor.rewrite",
  Source: "source",
  SourceOrganizeImports: "source.organizeImports",
  SourceFixAll: "source.fixAll",
  Notebook: "notebook",
}))
  providerTypes.CodeActionKind[name] = new providerTypes.CodeActionKind(value);
var remoteCommands = new Set(),
  commandCatalogQueued = !1,
  nextWindowRequest = 0,
  windowRequests = new Map(),
  missingCommand = Symbol("missing command");
function publishCommandCatalog() {
  commandCatalogQueued ||
    ((commandCatalogQueued = !0),
    queueMicrotask(() => {
      ((commandCatalogQueued = !1),
        windowEvent({
          kind: "catalog",
          catalog: {
            fileListeners: Object.fromEntries(commandFileInterest),
            extensions: [...extensions.keys()],
            commands: [
              ...new Set([
                ...registered.keys(),
                ...(languageSession ? Object.keys(providerCommands) : contributed.keys()),
              ]),
            ],
            documents: languageSession ? [...languageSession.documents.keys()] : [],
            root: languageSession ? languageSession.folders[0]?.uri.fsPath : workspaceDirectory,
            language: !!languageSession,
            trusted: api.workspace.isTrusted,
          },
        }));
    }));
}
function pack(value) {
  if (value === void 0) return { type: "undefined" };
  if (
    value === null ||
    typeof value == "string" ||
    typeof value == "boolean" ||
    typeof value == "number"
  )
    return value;
  if (value instanceof Uri) return { type: "uri", value: value.toString() };
  if (value instanceof Position) return { type: "position", value: [value.line, value.character] };
  if (value instanceof Selection)
    return { type: "selection", value: [pack(value.anchor), pack(value.active)] };
  if (value instanceof Range) return { type: "range", value: [pack(value.start), pack(value.end)] };
  if (value instanceof Uint8Array)
    return { type: "bytes", value: Buffer.from(value).toString("base64") };
  if (Array.isArray(value)) return value.map(pack);
  if (typeof value != "object") throw new TypeError("Unsupported extension command argument");
  return value instanceof WorkspaceEdit
    ? {
        type: "workspaceEdit",
        value: pack(
          value.operations.map((op) => (op.text ? { entries: [...op.text.values()] } : op)),
        ),
      }
    : {
        type: "object",
        name:
          Object.entries(providerTypes).find(
            ([, ctor]) => typeof ctor == "function" && value instanceof ctor,
          )?.[0] ?? (value instanceof TextEdit ? "TextEdit" : void 0),
        value: Object.entries(value).map(([k, v]) => [k, pack(v)]),
      };
}
function unpack(data) {
  if (data === null || typeof data != "object") return data;
  if (Array.isArray(data)) return data.map(unpack);
  if (!("type" in data)) throw Error("Missing extension command result type");
  let v = "value" in data ? data.value : void 0,
    invalid = () => new TypeError(`Invalid extension command result: ${String(data.type)}`);
  switch (data.type) {
    case "undefined":
      return;
    case "uri":
      if (typeof v != "string") throw invalid();
      return Uri.parse(v);
    case "position":
      if (!Array.isArray(v) || v.length !== 2 || !v.every(Number.isInteger)) throw invalid();
      return new Position(v[0], v[1]);
    case "range":
    case "selection": {
      if (!Array.isArray(v) || v.length !== 2) throw invalid();
      let [a, b] = v.map(unpack);
      if (!(a instanceof Position && b instanceof Position)) throw invalid();
      return data.type === "range" ? new Range(a, b) : new Selection(a, b);
    }
    case "bytes":
      if (typeof v != "string") throw invalid();
      return Uint8Array.from(Buffer.from(v, "base64"));
    case "workspaceEdit": {
      let edit = new WorkspaceEdit(),
        operations = unpack(v);
      if (!Array.isArray(operations)) throw invalid();
      for (let op of operations) {
        if (!op || typeof op != "object") throw invalid();
        if (op.entries) for (let [uri, edits] of op.entries) edit.set(uri, edits);
        else edit.operations.push(op);
      }
      return edit;
    }
    case "object": {
      if (!Array.isArray(v)) throw invalid();
      let obj = Object.fromEntries(
          v.map((pair) => {
            if (!Array.isArray(pair) || pair.length !== 2 || typeof pair[0] != "string")
              throw invalid();
            return [pair[0], unpack(pair[1])];
          }),
        ),
        name = "name" in data ? data.name : void 0,
        ctor =
          name === "TextEdit"
            ? TextEdit
            : typeof name == "string" &&
              Object.hasOwn(providerTypes, name) &&
              Reflect.get(providerTypes, name);
      return (typeof ctor == "function" && Object.setPrototypeOf(obj, ctor.prototype), obj);
    }
    default:
      throw new Error("Unsupported extension command result");
  }
}
function windowRequest(event) {
  if (event.kind === "document") {
    let owner =
      commandLog.getStore() ??
      (extensions.size === 1 ? extensions.keys().next().value : current?.extensionId);
    event = { ...event, owner };
  }
  let id = ++nextWindowRequest;
  return new Promise((resolve5, reject) => {
    windowRequests.set(id, { resolve: resolve5, reject });
    try {
      windowEvent({ ...event, id });
    } catch (error) {
      (windowRequests.delete(id), reject(error));
    }
  });
}
function routeCommand(command, args, uri) {
  return windowRequest({
    kind: "route",
    command,
    args: pack(args),
    uri: uri?.toString(),
    path: uri?.scheme === "file" ? uri.fsPath : void 0,
  });
}
async function invokeRemote(event) {
  try {
    let args = unpack(event.args);
    if (!Array.isArray(args)) throw TypeError("Expected extension command arguments");
    let value = await executeLocalCommand(event.command, args);
    windowEvent({ kind: "result", id: event.id, value: pack(value) });
  } catch (error) {
    windowEvent({
      kind: "result",
      id: event.id,
      error: error instanceof Error ? error.message : String(error),
    });
  }
}
async function executeLocalCommand(id, args) {
  if (languageSession && Object.hasOwn(providerCommands, id)) return runProviderCommand(id, args);
  let entry = registered.get(id);
  if (
    (!entry &&
      contributed.has(id) &&
      (await activatePackage(contributed.get(id), extensions.get(commandLog.getStore() ?? "")),
      (entry = registered.get(id))),
    !entry)
  )
    throw new Error(`Unsupported command ${id}`);
  return commandLog.run(entry.owner.metadata.id, () => entry.callback(...args));
}
function commandResponse(event) {
  let pending = windowRequests.get(event.id);
  if (pending)
    if ((windowRequests.delete(event.id), event.error)) pending.reject(new Error(event.error));
    else
      try {
        pending.resolve(event.missing ? missingCommand : unpack(event.value));
      } catch (error) {
        pending.reject(error);
      }
}
import { basename as basename3 } from "node:path";
var TimelineItem = class {
    constructor(resource, timestamp) {
      (typeof resource == "string" ? (this.label = resource) : (this.resourceUri = resource),
        (this.timestamp = timestamp));
    }
  },
  TimelineTriggerKind = Object.freeze({ Invoke: 1, Automatic: 2, 1: "Invoke", 2: "Automatic" }),
  histories = new Map(),
  historyHandle = 0,
  historyItem = 0,
  historyView;
function withOwner(owner, callback) {
  return owner === void 0 ? commandLog.exit(callback) : commandLog.run(owner, callback);
}
function registerTimeline(id, label, schemes, registration) {
  let handle = ++historyHandle,
    owner = commandLog.getStore(),
    source = {
      id,
      label,
      owner,
      schemes: typeof schemes == "string" ? [schemes] : schemes,
      items: new Map(),
      ...("provideWorkspaceTimeline" in registration
        ? { workspace: !0, provider: registration }
        : { workspace: !1, provider: registration }),
    };
  histories.set(handle, source);
  let listener = (
    source.workspace
      ? source.provider.onDidChangeWorkspaceTimeline
      : source.provider.onDidChangeTimeline
  )?.((uris) => {
    !historyView ||
      (!source.workspace &&
        uris != null &&
        ![].concat(uris).some((u) => u.toString() === historyView?.uri?.toString())) ||
      readHistory(handle, !1, TimelineTriggerKind.Automatic);
  });
  return (
    historyView && readHistory(handle, !1, TimelineTriggerKind.Automatic),
    new Disposable(() => {
      histories.delete(handle) &&
        (listener?.dispose(),
        cancelHistory(source),
        historyView && windowEvent({ kind: "timeline", view: historyView.id, handle, remove: !0 }));
    })
  );
}
function cancelHistory(source) {
  let pending = source.pending;
  ((source.pending = void 0), pending?.cancel(), pending?.dispose());
}
async function readHistory(handle, more, triggerKind) {
  let source = histories.get(handle),
    view = historyView;
  if (
    !source ||
    !view ||
    source.workspace !== view.workspace ||
    (!source.workspace && !source.schemes.some((s) => s === "*" || s === view.uri?.scheme)) ||
    (more && (source.pending || source.cursor == null))
  )
    return;
  cancelHistory(source);
  let token = new CancellationTokenSource();
  source.pending = token;
  let publish = (data) =>
    windowEvent({
      kind: "timeline",
      view: view.id,
      handle,
      label: source.label,
      source: source.id,
      ...data,
    });
  publish({ busy: !0 });
  try {
    let options = { limit: 50, triggerKind, cursor: more ? source.cursor : void 0 },
      page = await withOwner(source.owner, () =>
        source.workspace
          ? source.provider.provideWorkspaceTimeline(options, token.token)
          : view.uri
            ? source.provider.provideTimeline(view.uri, options, token.token)
            : void 0,
      );
    if (source.pending !== token) return;
    (more || source.items.clear(), (source.cursor = page?.cursor));
    for (let item of page?.items ?? []) {
      let key = ++historyItem;
      if (item.id != null)
        for (let [old, previous] of source.items)
          previous.id === item.id && source.items.delete(old);
      source.items.set(key, item);
    }
    publish({
      more: source.cursor != null,
      items: [...source.items].map(([key, item]) => ({
        key,
        label: item.label ?? basename3(item.resourceUri?.path ?? ""),
        timestamp: item.timestamp,
        description: item.description,
        tooltip: typeof item.tooltip == "string" ? item.tooltip : item.tooltip?.value,
        icon: quickIcon(item.iconPath),
        context: item.contextValue,
        action: !!item.command,
      })),
    });
  } catch (error) {
    source.pending === token && publish({ error: String(error) });
  } finally {
    (source.pending === token && (source.pending = void 0), token.dispose());
  }
}
function receiveHistory(event) {
  if (event.action === "open" || event.action === "close") {
    if (event.action === "close" && historyView?.id !== event.view) return;
    historyView = void 0;
    for (let source2 of histories.values())
      (cancelHistory(source2), source2.items.clear(), (source2.cursor = void 0));
    if (event.action === "open") {
      historyView = {
        id: event.view,
        workspace: event.workspace,
        uri: event.uri ? Uri.parse(event.uri) : void 0,
      };
      for (let handle of histories.keys()) readHistory(handle, !1, TimelineTriggerKind.Invoke);
    }
    return;
  }
  if (!historyView || event.view !== historyView.id) return;
  if (event.action === "more")
    return void readHistory(event.handle, !0, TimelineTriggerKind.Invoke);
  let source = histories.get(event.handle),
    item = source?.items.get(event.key);
  if (!source || !item) return;
  let command = event.command ?? item.command?.command;
  if (!command) return;
  let args = event.command ? [item, historyView.uri, source.id] : (item.command?.arguments ?? []);
  withOwner(source.owner, async () => {
    try {
      await api.commands.executeCommand(command, ...args);
    } catch (error) {
      await api.window.showErrorMessage(String(error));
    }
  });
}
import { sep } from "node:path";
var FileDecoration = class {
    constructor(badge, tooltip, color) {
      Object.assign(this, { badge, tooltip, color });
    }
  },
  decorationProviders = new Map(),
  nextFileDecoration = 0;
function registerFileDecorationProvider(provider) {
  let handle = ++nextFileDecoration,
    owner = commandLog.getStore(),
    visible = new Set(),
    scheduled = !1,
    generation = 0,
    pending = new Map(),
    results = new Map();
  function emit(action, data = {}) {
    windowEvent({ kind: "fileDecorations", handle, action, generation, ...data });
  }
  function publish() {
    scheduled ||
      ((scheduled = !0),
      setImmediate(() => {
        ((scheduled = !1),
          decorationProviders.has(handle) && emit("update", { items: [...results.values()] }));
      }));
  }
  function cancel(path) {
    let source = pending.get(path);
    (pending.delete(path), source?.cancel(), source?.dispose());
  }
  async function request(path) {
    cancel(path);
    let source = new CancellationTokenSource();
    pending.set(path, source);
    let value;
    try {
      value = await commandLog.run(owner, () =>
        provider.provideFileDecoration(Uri.file(path), source.token),
      );
    } catch (error) {
      source.token.isCancellationRequested || console.warn(String(error));
    }
    pending.get(path) === source &&
      (pending.delete(path),
      source.dispose(),
      results.delete(path),
      value &&
        (visible.has(path) || (value.propagate && hasVisibleParent(path))) &&
        results.set(path, {
          path,
          badge: typeof value.badge == "string" ? value.badge : void 0,
          tooltip: typeof value.tooltip == "string" ? value.tooltip : void 0,
          color: value.color?.id,
          propagate: !!value.propagate,
        }),
      publish());
  }
  function clear() {
    visible.clear();
    for (let path of pending.keys()) cancel(path);
    results.clear();
  }
  function register() {
    (clear(),
      generation++,
      emit("register", {
        roots: languageSession
          ? languageSession.folders.map((f) => f.uri.fsPath)
          : workspaceDirectory
            ? [workspaceDirectory]
            : [],
      }));
  }
  function hasVisibleParent(path) {
    for (let parent of visible) {
      let prefix = parent.endsWith(sep) ? parent : parent + sep;
      if (path.startsWith(prefix)) return !0;
    }
    return !1;
  }
  function paths(event) {
    if (event.generation !== generation) return;
    let previous = visible;
    visible = new Set(event.paths);
    for (let path of pending.keys()) visible.has(path) || cancel(path);
    for (let [path, item] of results)
      !visible.has(path) && !(item.propagate && hasVisibleParent(path)) && results.delete(path);
    for (let path of visible) previous.has(path) || request(path);
    publish();
  }
  let subscription = provider.onDidChangeFileDecorations?.((uris) => {
      let changed =
        uris == null
          ? new Set([...visible, ...results.keys()])
          : new Set(
              []
                .concat(uris)
                .filter((u) => u.scheme === "file")
                .map((u) => u.fsPath),
            );
      for (let path of changed) (visible.has(path) || hasVisibleParent(path)) && request(path);
    }),
    registration = new Disposable(() => {
      decorationProviders.delete(handle) && (subscription?.dispose(), clear(), emit("remove"));
    });
  return (
    decorationProviders.set(handle, { paths, register, owner, registration }),
    register(),
    registration
  );
}
var LanguageModelTextPart = class {
    constructor(value) {
      this.value = value;
    }
  },
  LanguageModelPromptTsxPart = class {
    constructor(value) {
      this.value = value;
    }
  },
  LanguageModelDataPart = class {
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
  },
  LanguageModelToolCallPart = class {
    constructor(callId, name, input) {
      Object.assign(this, { callId, name, input });
    }
  },
  LanguageModelToolResultPart = class {
    constructor(callId, content) {
      Object.assign(this, { callId, content });
    }
  },
  LanguageModelToolResult = class {
    constructor(content) {
      this.content = content;
    }
  },
  LanguageModelChatMessage = class {
    constructor(role, content, name) {
      Object.assign(this, {
        role,
        name,
        content: typeof content == "string" ? [new LanguageModelTextPart(content)] : content,
      });
    }
    static User(content, name) {
      return new this(1, content, name);
    }
    static Assistant(content, name) {
      return new this(2, content, name);
    }
  },
  LanguageModelError = class extends Error {
    constructor(code, message) {
      (super(message ?? code), (this.code = code));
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
  LanguageModelChatToolMode: { Auto: 1, Required: 2, 1: "Auto", 2: "Required" },
});
var modelChanges = new EventEmitter(),
  modelProviders = new Map(),
  modelPrefix = "_dotdir.model.";
function requireModelTrust() {
  if (!api.workspace.isTrusted)
    throw LanguageModelError.NoPermissions("Trust this workspace before using language models.");
}
function checkModelToken(token) {
  if (token?.isCancellationRequested) throw new api.CancellationError();
}
async function cancellableModel(token, work) {
  if ((checkModelToken(token), !token)) return work();
  let sub,
    cancel = new Promise((_, reject) => {
      sub = token.onCancellationRequested(() => reject(new api.CancellationError()));
    });
  try {
    return await Promise.race([cancel, work()]);
  } finally {
    sub?.dispose();
  }
}
function isInfo(value) {
  return (
    !!value &&
    typeof value == "object" &&
    "id" in value &&
    typeof value.id == "string" &&
    "name" in value &&
    typeof value.name == "string" &&
    "vendor" in value &&
    typeof value.vendor == "string" &&
    "family" in value &&
    typeof value.family == "string" &&
    "version" in value &&
    typeof value.version == "string" &&
    "maxInputTokens" in value &&
    typeof value.maxInputTokens == "number"
  );
}
function isPart(value) {
  return (
    value instanceof LanguageModelTextPart ||
    value instanceof LanguageModelToolCallPart ||
    value instanceof LanguageModelToolResultPart ||
    value instanceof LanguageModelDataPart
  );
}
function registerModel(vendor, provider) {
  if (modelProviders.has(vendor)) throw new Error(`Duplicate model vendor ${vendor}`);
  let requests = new Map(),
    models = new Map();
  function forget(id) {
    let r = requests.get(id);
    r && (requests.delete(id), clearTimeout(r.timer), r.source.cancel(), r.source.dispose());
  }
  function touch(id, r) {
    (clearTimeout(r.timer), (r.timer = setTimeout(() => forget(id), 6e4)), r.timer.unref?.());
  }
  async function call(...request) {
    let [op, id] = request;
    if ((requireModelTrust(), op === "list")) {
      let source2 = new CancellationTokenSource();
      try {
        let items =
          (await provider.provideLanguageModelChatInformation({ silent: !1 }, source2.token)) ?? [];
        return (
          models.clear(),
          items.map((item) => {
            models.set(item.id, item);
            let {
              id: id2,
              name,
              family,
              version,
              maxInputTokens,
              maxOutputTokens,
              capabilities,
            } = item;
            return {
              id: id2,
              name,
              family,
              version,
              maxInputTokens,
              maxOutputTokens,
              capabilities,
              vendor,
            };
          })
        );
      } finally {
        source2.dispose();
      }
    }
    if (op === "cancel") return forget(id);
    if (op === "read") {
      let r2 = requests.get(id);
      if (!r2) throw LanguageModelError.NotFound();
      (touch(id, r2),
        !r2.parts.length &&
          !r2.done &&
          (await new Promise((resolve5) => {
            let timer = setTimeout(resolve5, 250);
            r2.wake = () => {
              (clearTimeout(timer), resolve5());
            };
          })));
      let batch = { parts: r2.parts.splice(0), done: r2.done, error: r2.error };
      return (r2.done && forget(id), batch);
    }
    if (request[0] !== "start" && request[0] !== "count") throw LanguageModelError.NotFound();
    let model = models.get(request[2]);
    if (!model || requests.has(id)) throw LanguageModelError.NotFound();
    let source = new CancellationTokenSource(),
      r = { source, parts: [], done: !1 };
    if ((requests.set(id, r), touch(id, r), request[0] === "count"))
      try {
        return await cancellableModel(source.token, () =>
          provider.provideTokenCount(model, request[3], source.token),
        );
      } finally {
        forget(id);
      }
    if (op !== "start") throw (forget(id), LanguageModelError.NotFound());
    let progress = {
      report(part) {
        !r.done && !source.token.isCancellationRequested && (r.parts.push(part), r.wake?.());
      },
    };
    Promise.resolve()
      .then(() =>
        provider.provideLanguageModelChatResponse(
          model,
          request[3],
          request[4],
          progress,
          source.token,
        ),
      )
      .catch((e) => {
        r.error = String(e?.message ?? e);
      })
      .finally(() => {
        ((r.done = !0), r.wake?.());
      });
  }
  let command = api.commands.registerCommand(modelPrefix + vendor, call),
    change = provider.onDidChangeLanguageModelChatInformation?.(() => modelChanges.fire());
  return (
    modelProviders.set(vendor, call),
    modelChanges.fire(),
    new Disposable(() => {
      if (modelProviders.get(vendor) === call) {
        (modelProviders.delete(vendor), command.dispose(), change?.dispose());
        for (let id of requests.keys()) forget(id);
        modelChanges.fire();
      }
    })
  );
}
function chatModel(info, call) {
  function begin(token) {
    (requireModelTrust(), checkModelToken(token));
    let id = globalThis.crypto.randomUUID(),
      sub = token?.onCancellationRequested(() => {
        call("cancel", id).catch(() => {});
      });
    return { id, dispose: () => sub?.dispose() };
  }
  return {
    ...info,
    async countTokens(input, token) {
      let r = begin(token);
      try {
        let count = await cancellableModel(token, () => call("count", r.id, info.id, input));
        if (typeof count != "number") throw Error("Invalid model token count");
        return count;
      } finally {
        r.dispose();
      }
    },
    async sendRequest(messages, options = {}, token) {
      let r = begin(token);
      try {
        await cancellableModel(token, () =>
          call("start", r.id, info.id, Array.from(messages), {
            modelOptions: options.modelOptions,
            tools: options.tools,
            toolMode: options.toolMode ?? 1,
          }),
        );
      } catch (e) {
        throw (r.dispose(), e);
      }
      let history = [],
        pending,
        done = !1,
        error;
      async function read() {
        try {
          let batch = await cancellableModel(token, () => call("read", r.id));
          if (
            !batch ||
            typeof batch != "object" ||
            !("parts" in batch) ||
            !Array.isArray(batch.parts) ||
            !batch.parts.every(isPart) ||
            !("done" in batch) ||
            typeof batch.done != "boolean"
          )
            throw Error("Invalid model response");
          (history.push(...batch.parts),
            (done = batch.done),
            "error" in batch && batch.error && (error = new Error(String(batch.error))));
        } catch (e) {
          ((error = e), (done = !0));
        } finally {
          ((pending = void 0), done && r.dispose());
        }
      }
      async function* iterate() {
        let index = 0;
        for (;;) {
          for (checkModelToken(token); index < history.length;)
            (checkModelToken(token), yield history[index++]);
          if (done) {
            if (error) throw error;
            return;
          }
          await (pending ??= read());
        }
      }
      async function* text() {
        for await (let part of iterate())
          part instanceof LanguageModelTextPart && (yield part.value);
      }
      return { stream: iterate(), text: text() };
    },
  };
}
var languageModels = {
    registerLanguageModelChatProvider: registerModel,
    onDidChangeChatModels: modelChanges.event,
    async selectChatModels(selector = {}) {
      if (!api.workspace.isTrusted) return [];
      let calls = new Map(modelProviders);
      for (let command of remoteCommands)
        if (command.startsWith(modelPrefix)) {
          let vendor = command.slice(modelPrefix.length);
          calls.has(vendor) ||
            calls.set(vendor, (...args) =>
              routeCommand(command, args, api.window.activeTextEditor?.document.uri),
            );
        }
      let result = [];
      for (let [vendor, call] of calls) {
        if (selector.vendor !== void 0 && selector.vendor !== vendor) continue;
        let items = await call("list");
        if (!Array.isArray(items) || !items.every(isInfo)) throw Error("Invalid model catalog");
        for (let info of items)
          ["family", "version", "id"].every(
            (k) => selector[k] === void 0 || selector[k] === info[k],
          ) && result.push(chatModel(info, call));
      }
      return result;
    },
  },
  McpStdioServerDefinition = class {
    constructor(label, command, args = [], env = {}, version) {
      Object.assign(this, { label, command, args, env, version });
    }
  },
  McpHttpServerDefinition = class {
    constructor(label, uri, headers = {}, version) {
      Object.assign(this, { label, uri, headers, version });
    }
  };
Object.assign(providerTypes, { McpStdioServerDefinition, McpHttpServerDefinition });
var registeredTools = new Map(),
  definitionProviders = new Map();
function toolInfo(name) {
  for (let record of extensions.values()) {
    let info = record.metadata.packageJSON.contributes?.languageModelTools?.find(
      (t) => t.name === name,
    );
    if (info)
      return {
        name,
        description: info.modelDescription ?? info.displayName ?? name,
        inputSchema: info.inputSchema,
        tags: info.tags ?? [],
      };
  }
  return { name, description: name, tags: [] };
}
function registerTool(name, tool) {
  if (registeredTools.has(name)) throw new Error(`Duplicate tool ${name}`);
  let registration = { tool, owner: commandLog.getStore(), pending: new Set() };
  return (
    registeredTools.set(name, registration),
    new Disposable(() => {
      if (registeredTools.get(name) === registration) {
        registeredTools.delete(name);
        for (let source of registration.pending) source.cancel();
      }
    })
  );
}
async function invokeTool(name, options, token) {
  if ((requireModelTrust(), checkModelToken(token), !registeredTools.has(name))) {
    let owner2 = [...extensions.values()].find((r) =>
      r.metadata.packageJSON.contributes?.languageModelTools?.some((t) => t.name === name),
    );
    owner2 && (await activatePackage(owner2));
  }
  let registration = registeredTools.get(name);
  if (!registration) throw LanguageModelError.NotFound(`No registered tool ${name}`);
  let { tool, owner, pending } = registration,
    source = new CancellationTokenSource();
  pending.add(source);
  let link = token?.onCancellationRequested(() => source.cancel());
  token?.isCancellationRequested && source.cancel();
  try {
    return await runOwned(owner, () =>
      cancellableModel(source.token, async () => {
        let prepared = await tool.prepareInvocation?.({ input: options.input }, source.token);
        checkModelToken(source.token);
        let confirmation = prepared?.confirmationMessages,
          detail =
            typeof confirmation?.message == "string"
              ? confirmation.message
              : (confirmation?.message?.value ?? ""),
          answer = await api.window.showWarningMessage(
            `Allow ${owner ?? "this extension"} to run ${name}?`,
            {
              modal: !0,
              detail: [confirmation?.title, detail].filter(Boolean).join(`
`),
            },
            "Allow",
            "Cancel",
          );
        if ((checkModelToken(source.token), requireModelTrust(), answer !== "Allow"))
          throw LanguageModelError.NoPermissions("Tool invocation declined");
        return tool.invoke(options, source.token);
      }),
    );
  } finally {
    (link?.dispose(), pending.delete(source), source.dispose());
  }
}
function registerDefinitions(id, provider) {
  if (definitionProviders.has(id)) throw new Error(`Duplicate MCP provider ${id}`);
  let entry = { provider, owner: commandLog.getStore(), revision: 0 },
    sub = provider.onDidChangeMcpServerDefinitions?.(() => entry.revision++);
  return (
    definitionProviders.set(id, entry),
    new Disposable(() => {
      definitionProviders.get(id) === entry && (definitionProviders.delete(id), sub?.dispose());
    })
  );
}
async function inspectDefinitions(token = new CancellationTokenSource().token, only) {
  requireModelTrust();
  let choices = [];
  for (let [id2, entry2] of definitionProviders) {
    if (only && only !== id2) continue;
    let revision2 = entry2.revision,
      items = await cancellableModel(token, () =>
        entry2.provider.provideMcpServerDefinitions(token),
      );
    for (let server2 of items ?? [])
      choices.push({
        label: server2.label,
        description: id2,
        id: id2,
        entry: entry2,
        revision: revision2,
        server: server2,
      });
  }
  if (!choices.length)
    return api.window.showInformationMessage("No MCP server definitions in this host.");
  let choice = await api.window.showQuickPick(
    choices,
    { placeHolder: "Inspect an MCP definition without starting it" },
    token,
  );
  if (!choice) return;
  let { id, entry, revision, server } = choice,
    valid = () => {
      if (
        (requireModelTrust(),
        checkModelToken(token),
        definitionProviders.get(id) !== entry || revision !== entry.revision)
      )
        throw new Error("MCP definitions changed. Reopen the list.");
    };
  valid();
  let resolved = server;
  if (entry.provider.resolveMcpServerDefinition) {
    if (
      (await api.window.showWarningMessage(
        `Allow ${entry.owner} to resolve ${server.label}?`,
        "Allow",
        "Cancel",
      )) !== "Allow"
    )
      return;
    (valid(),
      (resolved = await cancellableModel(token, () =>
        entry.provider.resolveMcpServerDefinition(server, token),
      )),
      valid());
  }
  if (!resolved) return;
  let type = resolved instanceof McpHttpServerDefinition ? "HTTP" : "stdio";
  return api.window.showInformationMessage(
    `${resolved.label} (${type}). Definition available. No connection started.`,
  );
}
Object.assign(languageModels, {
  registerTool,
  invokeTool,
  registerMcpServerDefinitionProvider: registerDefinitions,
});
Object.defineProperty(languageModels, "tools", {
  enumerable: !0,
  get() {
    if (!api.workspace.isTrusted) return [];
    let names = new Set(registeredTools.keys());
    for (let r of extensions.values())
      for (let t of r.metadata.packageJSON.contributes?.languageModelTools ?? []) names.add(t.name);
    return [...names].map(toolInfo);
  },
});
var serviceProtocol = 1;
function serviceFrame(event) {
  return { protocol: serviceProtocol, event };
}
function servicePayload(frame) {
  if (frame?.protocol !== serviceProtocol)
    throw Error(`Unsupported host service protocol ${frame?.protocol}`);
  return frame.event;
}
function windowEvent(payload) {
  let event = serviceFrame(payload);
  languageSession
    ? languageSession.send({ method: "dotdir/window", params: event })
    : send({ type: "window", event });
}
var {
    createStatusBarItem,
    createLanguageStatusItem,
    makeStatusItem,
    setStatusBarMessage,
    dispatchStatus,
  } = createStatusService({
    owner: () => commandLog.getStore() ?? current?.extensionId ?? "",
    isOptional: (id) => !!extensions.get(id)?.optional,
    runAs: (id, action) => commandLog.run(id, action),
    execute: (...args) => api.commands.executeCommand(...args),
    disposable: (dispose) => new Disposable(dispose),
    emit: (event) => windowEvent(event),
  }),
  ColorThemeKind = Object.freeze({
    Light: 1,
    Dark: 2,
    HighContrast: 3,
    HighContrastLight: 4,
    1: "Light",
    2: "Dark",
    3: "HighContrast",
    4: "HighContrastLight",
  }),
  windowChanges = new EventEmitter(),
  themeChanges = new EventEmitter(),
  currentWindowState = Object.freeze({ focused: !1, active: !1 }),
  currentTheme = Object.freeze({ kind: ColorThemeKind.Dark }),
  currentThemeName,
  signalWindowReady,
  initialWindow = new Promise((resolve5) => {
    signalWindowReady = resolve5;
  }),
  reviewThreads = new Map(),
  nextReview = 0;
function createCommentController(id, label) {
  let owner = commandLog.getStore(),
    threads = new Set(),
    disposed = !1;
  return {
    id,
    label,
    createCommentThread(uri, range, comments) {
      if (disposed) throw Error("Comment controller disposed");
      let handle = ++nextReview,
        queued = !1,
        publish = () => {
          queued ||
            ((queued = !0),
            queueMicrotask(() => {
              if (((queued = !1), !threads.has(thread))) return;
              let state = typeof thread.state == "object" ? thread.state.resolved : thread.state;
              windowEvent({
                kind: "review",
                handle,
                value: {
                  owner,
                  controller: id,
                  label: thread.label || label,
                  uri: uri.toString(),
                  range: thread.range,
                  context: thread.contextValue,
                  reply: thread.canReply !== !1,
                  resolved: state === 1,
                  expanded: thread.collapsibleState === 1,
                  comments: thread.comments.map((c) => ({
                    author: c.author?.name ?? "",
                    body: typeof c.body == "string" ? c.body : (c.body?.value ?? ""),
                    markdown: typeof c.body != "string",
                    context: c.contextValue,
                  })),
                },
              });
            }));
        },
        thread = new Proxy(
          {
            uri,
            range,
            comments,
            canReply: !0,
            collapsibleState: 0,
            dispose() {
              threads.delete(thread) &&
                (reviewThreads.delete(handle), windowEvent({ kind: "review", handle }));
            },
          },
          {
            set(target, key, value) {
              return ((target[key] = value), publish(), !0);
            },
          },
        );
      return (threads.add(thread), reviewThreads.set(handle, { thread, owner }), publish(), thread);
    },
    dispose() {
      disposed = !0;
      for (let thread of threads) thread.dispose();
    },
  };
}
async function reviewAction(event) {
  let entry = reviewThreads.get(event.handle);
  if (!entry) return;
  let { thread, owner } = entry;
  if (event.expand !== void 0) {
    thread.collapsibleState = event.expand ? 1 : 0;
    return;
  }
  if (!event.command) return;
  let command = event.command,
    comment = event.index === void 0 ? void 0 : thread.comments[event.index];
  if (event.index !== void 0 && !comment) return;
  let arg =
    event.text !== void 0 ? { thread, text: event.text } : comment ? { thread, comment } : thread;
  try {
    (await runOwned(owner, () => executeLocalCommand(command, [arg])),
      event.text !== void 0 &&
        windowEvent({ kind: "reviewSent", handle: event.handle, text: event.text }));
  } catch (error) {
    runOwned(owner, () =>
      api.window.showErrorMessage(error instanceof Error ? error.message : String(error)),
    );
  }
}
var TerminalProfile = class {
    constructor(options) {
      this.options = options;
    }
  },
  TerminalLink = class {
    constructor(startIndex, length, tooltip) {
      Object.assign(this, { startIndex, length, tooltip });
    }
  },
  profiles = new Map(),
  linkProviders = new Set(),
  linkHandles = new Map(),
  profileRequests = new Map(),
  linkRequest,
  linkSerial = 0;
function publishTerminalProviders() {
  if (!api.workspace.isTrusted) return;
  let titles = new Map();
  for (let { metadata } of extensions.values())
    for (let p of metadata.packageJSON.contributes?.terminal?.profiles ?? [])
      (!metadata.isActive || profiles.has(p.id)) && titles.set(p.id, p.title ?? p.id);
  for (let id of profiles.keys()) titles.has(id) || titles.set(id, id);
  terminalEvent("providers", { profiles: [...titles], links: linkProviders.size > 0 });
}
function registerTerminalProfileProvider(id, provider) {
  let entry = { provider, owner: commandLog.getStore() };
  return (
    profiles.set(id, entry),
    publishTerminalProviders(),
    new Disposable(() => {
      profiles.get(id) === entry &&
        (profiles.delete(id), profileRequests.get(id)?.cancel(), publishTerminalProviders());
    })
  );
}
function cancelLinks() {
  (linkRequest?.cancel(), linkRequest?.dispose(), (linkRequest = void 0), linkHandles.clear());
}
function registerTerminalLinkProvider(provider) {
  let entry = { provider, owner: commandLog.getStore() };
  return (
    linkProviders.add(entry),
    cancelLinks(),
    publishTerminalProviders(),
    new Disposable(() => {
      (linkProviders.delete(entry), cancelLinks(), publishTerminalProviders());
    })
  );
}
async function terminalProviderEvent(e) {
  if (!api.workspace.isTrusted) return;
  if (e.action === "profile") {
    let id = e.profile;
    profileRequests.get(id)?.cancel();
    let source2 = new CancellationTokenSource();
    profileRequests.set(id, source2);
    try {
      profiles.has(id) ||
        (await [...extensions.values()]
          .find((r) =>
            r.metadata.packageJSON.contributes?.terminal?.profiles?.some((p) => p.id === id),
          )
          ?.metadata.activate());
      let entry = profiles.get(id);
      if (!entry) throw Error(`No terminal profile provider for ${id}`);
      let profile = await runOwned(entry.owner, () =>
        entry.provider.provideTerminalProfile(source2.token),
      );
      profile &&
        !source2.token.isCancellationRequested &&
        profiles.get(id) === entry &&
        createTerminal(profile.options).show();
    } catch (err) {
      source2.token.isCancellationRequested || api.window.showErrorMessage(String(err));
    } finally {
      (profileRequests.get(id) === source2 && profileRequests.delete(id), source2.dispose());
    }
    return;
  }
  if (e.action === "activate") {
    let h = linkHandles.get(e.handle);
    h &&
      linkProviders.has(h.entry) &&
      (await runOwned(h.entry.owner, () => h.entry.provider.handleTerminalLink(h.link)));
    return;
  }
  cancelLinks();
  let terminal = terminalList.find((t) => t.id === e.id);
  if (!terminal || !e.lines) return;
  let source = (linkRequest = new CancellationTokenSource()),
    token = source.token;
  await Promise.all(
    e.lines.map(async (line, row) => {
      if (line.trim())
        for (let entry of linkProviders) {
          if (token.isCancellationRequested) return;
          try {
            let links = await runOwned(entry.owner, () =>
              entry.provider.provideTerminalLinks({ terminal, line }, token),
            );
            if (token.isCancellationRequested || !linkProviders.has(entry)) return;
            let items = [];
            for (let link of links ?? []) {
              let a = link.startIndex,
                b = a + link.length;
              if (
                !Number.isInteger(a) ||
                !Number.isInteger(b) ||
                a < 0 ||
                b <= a ||
                b > line.length
              )
                continue;
              let handle = ++linkSerial;
              (linkHandles.set(handle, { entry, link }),
                items.push({
                  handle,
                  start: Buffer.byteLength(line.slice(0, a)),
                  end: Buffer.byteLength(line.slice(0, b)),
                  tip: link.tooltip ?? "Open link",
                }));
            }
            items.length && terminalEvent("links", { generation: e.generation, row, items });
          } catch (error) {
            token.isCancellationRequested ||
              console.warn(error instanceof Error ? error.message : error);
          }
        }
    }),
  );
}
function receiveServiceFrame(frame) {
  return receiveWindow(servicePayload(frame));
}
function receiveWindow(event) {
  if (event.kind === "extensionState") return receiveExtensionState(event);
  if (event.kind === "fileOperation") return commandFileOperation(event);
  if (event.kind === "editorRequest") return commandProviderRequest(event);
  if (event.kind === "terminalProvider")
    return terminalProviderEvent(event).catch((err) => console.warn(err.message));
  if (event.kind === "transfer") return receiveTransfer(event);
  if (event.kind === "review") return reviewAction(event);
  if (event.kind === "uriCallback") return deliverCallback(event.extension, event.uri, !0);
  if (event.kind === "environment") return updateEnvironment(event.values);
  if (event.kind === "registry") return updateRegistry(event);
  if (event.kind === "folders" || event.kind === "grantTrust") return receiveFolders(event);
  if (event.kind === "timeline") return receiveHistory(event);
  if (event.kind === "windowState") {
    let { focused, active, themeKind, theme } = event,
      stateChanged2 =
        focused !== currentWindowState.focused || active !== currentWindowState.active,
      themeChanged = themeKind !== currentTheme.kind || theme !== currentThemeName;
    (stateChanged2 && (currentWindowState = Object.freeze({ focused, active })),
      themeChanged && (currentTheme = Object.freeze({ kind: themeKind })),
      (currentThemeName = theme),
      signalWindowReady(),
      stateChanged2 && windowChanges.fire(currentWindowState),
      themeChanged && themeChanges.fire(currentTheme));
    return;
  }
  if (event.kind === "fileDecorationPaths")
    return decorationProviders.get(event.handle)?.paths(event);
  if (
    (event.kind === "webview" && webviewPanels.get(event.host)?.(event.data),
    event.kind === "custom")
  ) {
    let view = customViews.get(event.handle);
    view?.doc.text && event.action === "snapshot" && event.snapshot
      ? (documentFromSnapshot(event.snapshot, view.doc.document), publishCustom(view.doc))
      : customAction(event.handle, event.action);
  }
  if (
    (event.kind === "terminals" && updateTerminals(event),
    event.kind === "diagnostics" && acceptDiagnostics(event),
    event.kind === "editors" && updateEditors(event),
    event.kind === "remoteCommands")
  ) {
    let vendors = (names) =>
        [...names].filter((id) => id.startsWith(modelPrefix)).sort().join(`
`),
      previous = vendors(remoteCommands);
    remoteCommands.clear();
    for (let name of event.names) remoteCommands.add(name);
    previous !== vendors(remoteCommands) && modelChanges.fire();
  }
  if ((event.kind === "invokeCommand" && invokeRemote(event), event.kind === "documentResponse")) {
    let request = windowRequests.get(event.id);
    (windowRequests.delete(event.id),
      event.error ? request?.reject(new Error(event.error)) : request?.resolve(event.value));
  }
  (event.kind === "commandResponse" && commandResponse(event),
    event.kind === "statusClick" &&
      dispatchStatus(event)?.catch((error) => console.error("Status action failed:", error)));
}
var diagnosticCollections = new Set(),
  foreignDiagnostics = new Map(),
  diagnosticChanges = new EventEmitter(),
  ownDiagnostics = (uri) => [...diagnosticCollections].flatMap((c) => c.get(uri) ?? []);
function getDiagnostics(uri) {
  if (uri) {
    let key = uri.toString();
    return [...ownDiagnostics(key), ...(foreignDiagnostics.get(key) ?? [])];
  }
  return [
    ...new Set([
      ...foreignDiagnostics.keys(),
      ...[...diagnosticCollections].flatMap((c) => [...c.keys()]),
    ]),
  ]
    .map((key) => [Uri.parse(key), getDiagnostics(key)])
    .filter(([, items]) => items.length);
}
function acceptDiagnostics({ uri, items }) {
  let values = items.map((d) =>
    Object.assign(
      new api.Diagnostic(new Range(d.range.start, d.range.end), d.message, d.severity),
      {
        source: d.source,
        tags: d.tags,
        code: d.code,
        relatedInformation: d.relatedInformation?.map((i) => ({
          message: i.message,
          location: {
            uri: Uri.parse(i.location.uri),
            range: new Range(i.location.range.start, i.location.range.end),
          },
        })),
      },
    ),
  );
  (values.length ? foreignDiagnostics.set(uri, values) : foreignDiagnostics.delete(uri),
    diagnosticChanges.fire({ uris: [Uri.parse(uri)] }));
}
function createDiagnosticCollection(name = "") {
  let values = new Map();
  diagnosticCollections.add(values);
  function update(entries) {
    if (!diagnosticCollections.has(values)) return;
    let changed = new Set();
    for (let [uri, items] of entries) {
      let key = uri.toString();
      (items
        ? values.set(
            key,
            Object.freeze([...(changed.has(key) ? (values.get(key) ?? []) : []), ...items]),
          )
        : values.delete(key),
        changed.add(key));
    }
    for (let uri of changed) {
      languageSession?.publish(uri);
      let items = ownDiagnostics(uri).map(
        ({ range, message, severity, source, code, tags, relatedInformation }) => ({
          range,
          message,
          severity,
          source,
          code: typeof code == "object" ? code?.value : code,
          tags,
          relatedInformation: relatedInformation?.map((i) => ({
            message: i.message,
            location: { uri: i.location.uri.toString(), range: i.location.range },
          })),
        }),
      );
      windowEvent({ kind: "diagnostics", uri, items });
    }
    changed.size && diagnosticChanges.fire({ uris: [...changed].map((key) => Uri.parse(key)) });
  }
  let clear = () => update([...values.keys()].map((key) => [Uri.parse(key), void 0]));
  return {
    name,
    set: (uri, items) => update("scheme" in uri ? [[uri, items]] : uri),
    get: (uri) => values.get(uri.toString()),
    has: (uri) => values.has(uri.toString()),
    delete: (uri) => update([[uri, void 0]]),
    clear,
    dispose() {
      (clear(), diagnosticCollections.delete(values));
    },
    *[Symbol.iterator]() {
      for (let [key, items] of values) yield [Uri.parse(key), items];
    },
    forEach(fn, that) {
      for (let [uri, items] of this) fn.call(that, uri, items, this);
    },
  };
}
var terminalOpened = new EventEmitter(),
  terminalClosed = new EventEmitter(),
  terminalActivated = new EventEmitter(),
  pendingTerminals = new Map(),
  terminalEnvironments = new Map(),
  terminalList = [],
  activeTerminal,
  nextTerminal = 0;
function terminalEvent(action, data = {}) {
  if (!api.workspace.isTrusted) throw new Error("Terminals require a trusted workspace");
  windowEvent({ kind: "terminal", action, data });
}
var terminalIntegrationChanged = new EventEmitter(),
  stateChanged = new EventEmitter(),
  shellStarted = new EventEmitter(),
  shellEnded = new EventEmitter();
function execution(line, cwd, trusted = !1) {
  let readers = new Set(),
    done = !1,
    decoder = new TextDecoder();
  return {
    commandLine: { value: line, confidence: trusted ? 2 : 1, isTrusted: trusted },
    cwd,
    async *read() {
      let queue = [],
        wake,
        push = (value) => {
          (value && queue.push(value), wake?.());
        };
      readers.add(push);
      try {
        for (; !done || queue.length;)
          queue.length ? yield queue.shift() : await new Promise((resolve5) => (wake = resolve5));
      } finally {
        readers.delete(push);
      }
    },
    output(data) {
      let text = decoder.decode(data, { stream: !!data });
      for (let push of readers) push(text);
    },
    finish() {
      ((done = !0), this.output());
    },
  };
}
function endShell(t, exitCode) {
  let execution2 = t.running;
  execution2 &&
    ((t.running = void 0),
    execution2.finish(),
    shellEnded.fire({
      terminal: t,
      shellIntegration: t.shellIntegration,
      execution: execution2,
      exitCode,
    }));
}
function updateShell(t, item) {
  if (
    (t.state.isInteractedWith !== !!item.interacted &&
      ((t.state = { isInteractedWith: !!item.interacted, shell: t.creationOptions.shellPath }),
      stateChanged.fire(t)),
    item.cwd && t.shellIntegration?.cwd?.fsPath !== item.cwd)
  ) {
    let integration = t.shellIntegration ?? {
      cwd: void 0,
      executeCommand(command, args) {
        if (!terminalList.includes(t)) throw Error("Terminal closed");
        let quote = (s) => `'${String(s).replaceAll("'", "'\\''")}'`,
          line = args ? [command, ...args].map(quote).join(" ") : command,
          result = execution(line, this.cwd, !0);
        return (t.queue.push(result), t.sendText(line), result);
      },
    };
    ((integration.cwd = Uri.file(item.cwd)),
      (t.shellIntegration = integration),
      terminalIntegrationChanged.fire({ terminal: t, shellIntegration: integration }));
  }
  for (let e of item.events ?? [])
    if (e.line !== void 0) {
      endShell(t);
      let run2 = (t.running =
        t.queue.shift() ?? execution(e.line, e.cwd ? Uri.file(e.cwd) : void 0));
      shellStarted.fire({ terminal: t, shellIntegration: t.shellIntegration, execution: run2 });
    } else
      e.data ? t.running?.output(Buffer.from(e.data, "base64")) : endShell(t, e.code ?? void 0);
}
function terminalHandle(options, request) {
  let pid;
  return {
    exitStatus: void 0,
    shellIntegration: void 0,
    state: { isInteractedWith: !1, shell: options.shellPath },
    queue: [],
    name: options.name ?? options.shellPath ?? "Terminal",
    creationOptions: options,
    processId: new Promise((resolve5) => {
      pid = resolve5;
    }),
    request,
    show(preserveFocus = !1) {
      terminalEvent("show", { id: this.id, request, preserveFocus });
    },
    hide() {
      terminalEvent("hide", { id: this.id, request });
    },
    sendText(text, shouldExecute = !0) {
      terminalEvent("send", { id: this.id, request, text, shouldExecute });
    },
    dispose() {
      !this.exitStatus &&
        !this.disposing &&
        ((this.disposing = !0), terminalEvent("dispose", { id: this.id, request }));
    },
    resolvePid: pid,
  };
}
function stopPty(t) {
  if (!t.ptyClosed) {
    t.ptyClosed = !0;
    for (let d of t.ptyListeners ?? []) d.dispose();
    try {
      t.creationOptions.pty?.close();
    } catch (error) {
      console.warn(error);
    }
  }
}
function updatePty(t, item) {
  let p = t.creationOptions.pty;
  if (!p || !item.dimensions || t.ptyClosed || t.disposing) return;
  let send2 = (action, data) => {
    t.ptyClosed || terminalEvent(action, { id: t.id, request: t.request, ...data });
  };
  try {
    t.ptyListeners
      ? (t.dimensions?.columns !== item.dimensions.columns ||
          t.dimensions.rows !== item.dimensions.rows) &&
        ((t.dimensions = item.dimensions), p.setDimensions?.(t.dimensions))
      : ((t.ptyListeners = []),
        t.ptyListeners.push(p.onDidWrite((text) => send2("ptyWrite", { text }))),
        p.onDidClose &&
          t.ptyListeners.push(
            p.onDidClose((code) => {
              ((t.ptyCode = code), send2("ptyExit", { code: code ?? 0 }));
            }),
          ),
        p.onDidChangeName &&
          t.ptyListeners.push(p.onDidChangeName((name) => send2("ptyName", { name }))),
        (t.dimensions = item.dimensions),
        p.open(t.dimensions));
    for (let text of item.input ?? []) p.handleInput?.(text);
  } catch (error) {
    (console.warn(error), send2("ptyExit", { code: 1 }));
  }
}
function createTerminal(name, shellPath, shellArgs) {
  let options =
    typeof name == "object"
      ? name
      : {
          name,
          shellPath,
          shellArgs: typeof shellArgs == "string" || !shellArgs ? shellArgs : [...shellArgs],
        };
  if (options.pty && typeof options.pty.open != "function") throw Error("Invalid pseudoterminal");
  let cwd = options.cwd;
  if (cwd instanceof Uri && cwd.scheme !== "file")
    throw new Error("A terminal needs a local directory");
  let request = ++nextTerminal,
    terminal = terminalHandle(options, request);
  return (
    terminalEvent("create", {
      request,
      pty: !!options.pty,
      name: options.name,
      shell: options.shellPath,
      args: options.shellArgs,
      cwd:
        cwd instanceof Uri ? cwd.fsPath : (cwd ?? api.workspace.workspaceFolders?.[0]?.uri.fsPath),
      env: options.env,
      strict: !!options.strictEnv,
    }),
    pendingTerminals.set(request, terminal),
    terminal
  );
}
function updateTerminals(event) {
  let previous = terminalList,
    oldActive = activeTerminal;
  ((terminalList = event.items.map((item) => {
    let t =
      previous.find((t2) => t2.id === item.id) ??
      (item.request == null ? void 0 : pendingTerminals.get(item.request)) ??
      terminalHandle({ name: item.name });
    return (
      item.request != null && pendingTerminals.delete(item.request),
      (t.id = item.id),
      (t.nativePid = item.pid ?? void 0),
      (t.name = item.name),
      t.resolvePid(item.pid ?? void 0),
      t
    );
  })),
    (activeTerminal = terminalList.find((t) => t.id === event.active)));
  for (let item of event.ended ?? []) {
    let t = item.request == null ? void 0 : pendingTerminals.get(item.request);
    t &&
      (item.request != null && pendingTerminals.delete(item.request),
      (t.id = item.id),
      (t.nativePid = item.pid ?? void 0),
      t.resolvePid(item.pid ?? void 0),
      previous.push(t),
      terminalOpened.fire(t));
  }
  let failed = event.failed === void 0 ? void 0 : pendingTerminals.get(event.failed);
  event.failed !== void 0 && pendingTerminals.delete(event.failed);
  for (let t of [...previous, ...(failed ? [failed] : [])])
    if (!terminalList.includes(t)) {
      (stopPty(t), endShell(t));
      for (let run2 of t.queue) run2.finish();
      ((t.queue = []), (t.shellIntegration = void 0), t.resolvePid(void 0));
      let ended = event.ended?.find((item) => item.id === t.id);
      ((t.exitStatus = {
        code: ended?.code,
        reason: t.disposing ? 4 : ended ? 2 : t === failed ? 0 : 3,
      }),
        terminalClosed.fire(t));
    }
  for (let t of terminalList) previous.includes(t) || terminalOpened.fire(t);
  (terminalList.forEach((t, i) => {
    (updateShell(t, event.items[i]), updatePty(t, event.items[i]));
  }),
    activeTerminal !== oldActive && terminalActivated.fire(activeTerminal));
}
function terminalEnvironment(extension) {
  if (terminalEnvironments.has(extension)) return terminalEnvironments.get(extension);
  let values = new Map(),
    sync = () =>
      windowEvent({
        kind: "terminal",
        action: "environment",
        data: { extension, values: [...values] },
      }),
    set = (type, key, value, options = {}) => {
      (values.set(key, { type, value, options }), sync());
    },
    collection = {
      persistent: !1,
      description: void 0,
      get: (key) => values.get(key),
      [Symbol.iterator]: () => values.entries(),
      forEach(fn, that) {
        for (let [key, value] of values) fn.call(that, key, value, this);
      },
      replace: (...args) => set(1, ...args),
      append: (...args) => set(2, ...args),
      prepend: (...args) => set(3, ...args),
      delete(key) {
        (values.delete(key), sync());
      },
      clear() {
        (values.clear(), sync());
      },
    };
  return (terminalEnvironments.set(extension, collection), collection);
}
import { createHash as createHash2 } from "node:crypto";
import { isAbsolute, posix as posix3, relative, resolve as resolve2, sep as sep2 } from "node:path";
import { existsSync, watch } from "node:fs";
import { matchesGlob } from "node:path";
import * as localFiles from "node:fs/promises";
var FileSystemError = class _FileSystemError extends Error {
    constructor(message, code = "Unknown") {
      (super(String(message ?? code)), (this.name = this.code = code));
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
  },
  fileTypes = { Unknown: 0, File: 1, Directory: 2, SymbolicLink: 64 },
  fileProviders = new Map();
function fileErrorCode(error) {
  return error && typeof error == "object" && "code" in error && typeof error.code == "string"
    ? error.code
    : void 0;
}
var filesystemReplies = new Map(),
  nextFilesystemId = 0;
function filesystemSend(payload) {
  let message = serviceFrame(payload);
  languageSession
    ? languageSession.send({ method: "dotdir/filesystem", params: message })
    : send({ type: "filesystem", message });
}
function filesystemRequest(params) {
  let id = ++nextFilesystemId;
  return new Promise((resolve5, reject) => {
    (filesystemReplies.set(id, { resolve: resolve5, reject }),
      filesystemSend({ op: "request", id, params }));
  });
}
function registerFileSystemProvider(scheme, provider, options = {}) {
  if (
    !/^[a-z][a-z0-9+.-]*$/.test(scheme) ||
    ["file", "ext-logs", "ftp", "webdav", "smb", "s3"].includes(scheme) ||
    fileProviders.has(scheme)
  )
    throw new Error(`Unavailable filesystem scheme: ${scheme}`);
  let record = { watches: new Map(), provider, readonly: !!options.isReadonly };
  (fileProviders.set(scheme, record),
    filesystemSend({ op: "register", scheme, readonly: record.readonly }));
  let listener = provider.onDidChangeFile?.((events) => {
    let changes = events
      .filter((e) => e.uri.scheme === scheme)
      .map((e) => ({ type: e.type, uri: e.uri.toString() }));
    changes.length && (deliverChanges(changes), filesystemSend({ op: "changed", scheme, changes }));
  });
  return {
    dispose() {
      if (fileProviders.get(scheme) === record) {
        (listener?.dispose(), record.watch?.dispose());
        for (let watch2 of record.watches.values()) watch2.dispose();
        (fileProviders.delete(scheme), filesystemSend({ op: "dispose", scheme }));
      }
    },
  };
}
var fileKind = (info) =>
    info.isDirectory() ? 2 : info.isFile() ? 1 : info.isSymbolicLink() ? 64 : 0,
  localProvider = {
    async stat(uri) {
      let link = await localFiles.lstat(uri.fsPath),
        info = link.isSymbolicLink() ? await localFiles.stat(uri.fsPath).catch(() => link) : link;
      return {
        type: fileKind(info) | (link.isSymbolicLink() ? 64 : 0),
        size: info.size,
        mtime: info.mtimeMs,
        ctime: info.ctimeMs,
      };
    },
    readFile: (uri) => localFiles.readFile(uri.fsPath),
    async readDirectory(uri) {
      return (await localFiles.readdir(uri.fsPath, { withFileTypes: !0 })).map((entry) => [
        entry.name,
        fileKind(entry),
      ]);
    },
    async writeFile(uri, data) {
      (await localFiles.mkdir(resolve2(uri.fsPath, ".."), { recursive: !0 }),
        await localFiles.writeFile(uri.fsPath, data));
    },
    async createDirectory(uri) {
      await localFiles.mkdir(uri.fsPath, { recursive: !0 });
    },
    async delete(uri, { recursive }) {
      !recursive && (await localFiles.lstat(uri.fsPath)).isDirectory()
        ? await localFiles.rmdir(uri.fsPath)
        : await localFiles.rm(uri.fsPath, { recursive: !!recursive });
    },
    async copy(uri, target, { overwrite = !1 }) {
      if (!overwrite)
        try {
          throw (await localFiles.lstat(target.fsPath), FileSystemError.FileExists(target));
        } catch (error) {
          if (fileErrorCode(error) !== "ENOENT") throw error;
        }
      await localFiles.cp(uri.fsPath, target.fsPath, {
        recursive: !0,
        force: overwrite,
        errorOnExist: !overwrite,
        verbatimSymlinks: !0,
      });
    },
  };
function requireWritable(record, uri) {
  if (record.readonly) throw FileSystemError.NoPermissions(uri);
}
function transfer(provider, method, uri, target, overwrite) {
  if (!provider[method]) throw FileSystemError.Unavailable(`${method} on ${uri}`);
  return provider[method](uri, target, { overwrite });
}
async function workspaceFileCall(uri, call, run2) {
  try {
    if ("target" in call && uri.scheme !== Uri.parse(call.target).scheme)
      throw FileSystemError.Unavailable("Transfer between filesystem schemes");
    if (call.method === "delete" && call.options?.useTrash)
      throw FileSystemError.Unavailable("Trash is unavailable through workspace.fs");
    let record = fileProviders.get(uri.scheme);
    return record
      ? (["stat", "readDirectory", "readFile"].includes(call.method) ||
          requireWritable(record, uri),
        await run2(record.provider))
      : uri.scheme === "file" && call.method !== "rename"
        ? await run2(localProvider)
        : await filesystemRequest(call);
  } catch (error) {
    let code = {
      ENOENT: "FileNotFound",
      EEXIST: "FileExists",
      EACCES: "NoPermissions",
      EPERM: "NoPermissions",
      ENOTDIR: "FileNotADirectory",
      EISDIR: "FileIsADirectory",
    }[fileErrorCode(error) ?? ""];
    throw code ? new FileSystemError(error instanceof Error ? error.message : error, code) : error;
  }
}
var workspaceFs = {
    stat: (uri) =>
      workspaceFileCall(uri, { method: "stat", uri: uri.toString() }, (p) => p.stat(uri)),
    readDirectory: (uri) =>
      workspaceFileCall(uri, { method: "readDirectory", uri: uri.toString() }, (p) =>
        p.readDirectory(uri),
      ),
    async readFile(uri) {
      let value = await workspaceFileCall(uri, { method: "readFile", uri: uri.toString() }, (p) =>
        p.readFile(uri),
      );
      return typeof value == "string" ? Buffer.from(value, "base64") : value;
    },
    writeFile(uri, data) {
      let options = { create: !0, overwrite: !0 };
      return workspaceFileCall(
        uri,
        {
          method: "writeFile",
          uri: uri.toString(),
          get data() {
            return Buffer.from(data).toString("base64");
          },
          options,
        },
        (p) => p.writeFile(uri, data, options),
      );
    },
    createDirectory: (uri) =>
      workspaceFileCall(uri, { method: "createDirectory", uri: uri.toString() }, (p) =>
        p.createDirectory(uri),
      ),
    delete: (uri, options = {}) =>
      workspaceFileCall(uri, { method: "delete", uri: uri.toString(), options }, (p) =>
        p.delete(uri, { recursive: !!options.recursive }),
      ),
    rename: (uri, target, options = {}) =>
      workspaceFileCall(
        uri,
        { method: "rename", uri: uri.toString(), target: target.toString(), options },
        (p) => transfer(p, "rename", uri, target, !!options.overwrite),
      ),
    copy: (uri, target, options = {}) =>
      workspaceFileCall(
        uri,
        { method: "copy", uri: uri.toString(), target: target.toString(), options },
        (p) => transfer(p, "copy", uri, target, !!options.overwrite),
      ),
    isWritableFileSystem: (scheme) =>
      scheme === "file" ||
      (fileProviders.has(scheme)
        ? !fileProviders.get(scheme).readonly
        : scheme === "ext-logs"
          ? !1
          : void 0),
  },
  pendingFileCalls = new Set();
async function receiveFilesystem(message) {
  let { op } = message;
  if (op === "changed") return deliverChanges(message.changes);
  let { id } = message;
  if (op === "watch" || op === "unwatch") {
    let record = fileProviders.get(message.scheme);
    if (!record) return;
    if ((record.watches.get(id)?.dispose(), record.watches.delete(id), op === "watch")) {
      let handle = startWatch(record, Uri.parse(message.uri));
      handle && record.watches.set(id, handle);
    }
    return;
  }
  if (op === "result") {
    let reply = filesystemReplies.get(id);
    (filesystemReplies.delete(id),
      message.error
        ? reply?.reject(new FileSystemError(message.error, message.code))
        : reply?.resolve(message.value));
    return;
  }
  if (op === "cancel") {
    pendingFileCalls.delete(id);
    return;
  }
  if (op !== "call") return;
  let { params } = message;
  pendingFileCalls.add(id);
  let active = () => pendingFileCalls.has(id);
  try {
    let uri = Uri.parse(params.uri),
      record = fileProviders.get(uri.scheme);
    if (!record) {
      let owner = [...extensions.values()].find((ext) =>
        ext.metadata.packageJSON.activationEvents?.includes(`onFileSystem:${uri.scheme}`),
      );
      if ((owner && (await activatePackage(owner)), !active())) return;
      record = fileProviders.get(uri.scheme);
    }
    if (!record) throw FileSystemError.Unavailable(uri);
    let { method } = params,
      value;
    if (method === "saveDocument") {
      let before = await record.provider.readFile(uri);
      if (!active() || fileProviders.get(uri.scheme) !== record)
        throw FileSystemError.Unavailable(uri);
      if (createHash2("sha256").update(before).digest("hex") !== params.digest)
        throw new Error("The file changed after it was opened. Your edits are still open.");
      (requireWritable(record, uri),
        await record.provider.writeFile(uri, Buffer.from(params.data, "base64"), {
          create: !1,
          overwrite: !0,
        }));
    } else if (method === "panelDirectory") {
      record.watch ??= record.provider.watch?.(Uri.from({ scheme: uri.scheme, path: "/" }), {
        recursive: !0,
        excludes: [],
      });
      let entries = await record.provider.readDirectory(uri);
      value = [];
      for (let i = 0; i < entries.length; i += 16) {
        if (!active() || fileProviders.get(uri.scheme) !== record)
          throw FileSystemError.Unavailable(uri);
        let listed = await Promise.all(
          entries.slice(i, i + 16).map(async ([name, type]) => {
            if (!name || name === "." || name === ".." || /[/\\]/.test(name))
              throw new Error(`Invalid filesystem entry: ${name}`);
            let info;
            try {
              info = await record.provider.stat(Uri.joinPath(uri, name));
            } catch {}
            return {
              name,
              directory: !!((info?.type ?? type) & 2),
              size: info?.size ?? 0,
              modifiedMs: Math.max(0, Math.trunc(info?.mtime ?? 0)),
            };
          }),
        );
        value.push(...listed);
      }
    } else {
      let provider = record.provider;
      switch (method) {
        case "stat": {
          let { type, size, ctime, mtime, permissions } = await provider.stat(uri);
          value = { type, size, ctime, mtime, permissions };
          break;
        }
        case "readDirectory":
          value = await provider.readDirectory(uri);
          break;
        case "readFile": {
          let bytes = await provider.readFile(uri);
          if (params.limit !== void 0 && bytes.byteLength > params.limit)
            throw Error("File exceeds the requested read limit");
          value = Buffer.from(bytes).toString("base64");
          break;
        }
        case "createDirectory":
          (requireWritable(record, uri), await provider.createDirectory(uri));
          break;
        case "delete":
          (requireWritable(record, uri),
            await provider.delete(uri, { recursive: !!params.options?.recursive }));
          break;
        case "writeFile":
          (requireWritable(record, uri),
            await provider.writeFile(uri, Buffer.from(params.data, "base64"), {
              create: !!params.options?.create,
              overwrite: !!params.options?.overwrite,
            }));
          break;
        case "rename":
        case "copy":
          (requireWritable(record, uri),
            await transfer(
              provider,
              method,
              uri,
              Uri.parse(params.target),
              !!params.options?.overwrite,
            ));
          break;
        default:
          throw FileSystemError.Unavailable("Unknown filesystem operation");
      }
    }
    active() && filesystemSend({ op: "result", id, value });
  } catch (error) {
    active() &&
      filesystemSend({
        op: "result",
        id,
        error: error instanceof Error ? error.message : String(error),
        code: fileErrorCode(error),
      });
  } finally {
    pendingFileCalls.delete(id);
  }
}
function pathMatches(glob, path) {
  if (typeof glob != "string") {
    let base = glob.baseUri?.fsPath ?? glob.base;
    if (
      !base ||
      ((path = relative(base, path)),
      path === ".." || path.startsWith(`..${sep2}`) || isAbsolute(path))
    )
      return !1;
    glob = glob.pattern;
  }
  return (
    matchesGlob(path.split(sep2).join("/"), glob) ||
    (isAbsolute(path) && matchesGlob(path.slice(1).split(sep2).join("/"), glob))
  );
}
var RelativePattern = class {
  constructor(base, pattern) {
    ((this.baseUri = typeof base == "string" ? Uri.file(base) : (base.uri ?? base)),
      (this.base = this.baseUri.fsPath),
      (this.pattern = pattern));
  }
};
function searchRoots(pattern) {
  return typeof pattern != "string"
    ? [pattern.baseUri ?? Uri.file(pattern.base)]
    : (api.workspace.workspaceFolders ?? []).map((folder) => folder.uri);
}
function matchesUri(root, pattern, uri, directory = !1) {
  let base = typeof pattern == "string" ? root : (pattern.baseUri ?? Uri.file(pattern.base));
  if (base.scheme !== uri.scheme || base.authority !== uri.authority) return !1;
  let path = posix3.relative(base.path || "/", uri.path);
  if (path === ".." || path.startsWith("../")) return !1;
  let glob = typeof pattern == "string" ? pattern : pattern.pattern;
  return (
    matchesGlob(path, glob) ||
    (directory && glob.endsWith("/**") && matchesGlob(path, glob.slice(0, -3)))
  );
}
async function findFiles(include, exclude, maxResults = 1 / 0, token) {
  let defaults = api.workspace.getConfiguration("files").get("exclude"),
    exclusions =
      exclude === void 0
        ? Object.entries({ "**/.git": !0, ...defaults })
            .filter(([, v]) => v === !0)
            .map(([k]) => k)
        : exclude === null
          ? []
          : [exclude],
    found = [];
  for (let root of searchRoots(include)) {
    let pending = [root];
    for (; pending.length && found.length < maxResults && !token?.isCancellationRequested;) {
      let dir = pending.pop(),
        entries;
      try {
        entries = await workspaceFs.readDirectory(dir);
      } catch (error) {
        if (
          [
            "ENOENT",
            "EACCES",
            "EPERM",
            "ENOTDIR",
            "FileNotFound",
            "FileNotADirectory",
            "NoPermissions",
            "Unavailable",
          ].includes(fileErrorCode(error) ?? "")
        )
          continue;
        throw error;
      }
      for (let [name, kind] of entries) {
        if (token?.isCancellationRequested || found.length >= maxResults) break;
        if (!name || name === "." || name === ".." || name.includes("/")) continue;
        let uri = Uri.joinPath(dir.path ? dir : dir.with({ path: "/" }), name),
          directory = !!(kind & fileTypes.Directory);
        exclusions.some((pattern) => matchesUri(root, pattern, uri, directory)) ||
          (directory && !(kind & fileTypes.SymbolicLink)
            ? pending.push(uri)
            : !directory &&
              matchesUri(root, include, uri) &&
              (kind === fileTypes.SymbolicLink
                ? ((await workspaceFs.stat(uri).catch(() => {}))?.type ?? 0)
                : kind) & fileTypes.File &&
              found.push(uri));
      }
    }
  }
  return token?.isCancellationRequested ? [] : found;
}
var virtualWatchers = new Set();
function deliverChanges(changes = []) {
  for (let event of changes) {
    let uri = Uri.parse(event.uri);
    for (let handler of virtualWatchers) handler(event.type, uri);
  }
}
function startWatch(record, uri) {
  try {
    return record.provider.watch?.(uri, { recursive: !0, excludes: [] });
  } catch (error) {
    console.error(error);
  }
}
function subscribeWatch(root, callback) {
  let id = ++nextFilesystemId,
    scheme = root.scheme,
    record = fileProviders.get(scheme);
  virtualWatchers.add(callback);
  let handle = record && startWatch(record, root);
  return (
    record || filesystemSend({ op: "watch", scheme, id, uri: root.toString() }),
    {
      dispose() {
        virtualWatchers.delete(callback) &&
          (handle?.dispose(), record || filesystemSend({ op: "unwatch", scheme, id }));
      },
    }
  );
}
function createFileSystemWatcher(pattern, ignoreCreate, ignoreChange, ignoreDelete) {
  let create = new EventEmitter(),
    change = new EventEmitter(),
    remove = new EventEmitter(),
    locations = searchRoots(pattern),
    roots = locations.filter((uri) => uri.scheme === "file").map((uri) => uri.fsPath),
    subscriptions = locations
      .filter((uri) => uri.scheme !== "file")
      .map((root) =>
        subscribeWatch(root, (type, uri) => {
          matchesUri(root, pattern, uri) &&
            (type === 1 && !ignoreChange && change.fire(uri),
            type === 2 && !ignoreCreate && create.fire(uri),
            type === 3 && !ignoreDelete && remove.fire(uri));
        }),
      ),
    entries = new Map(),
    matches = (root, path) =>
      pathMatches(typeof pattern == "string" ? { base: root, pattern } : pattern, path),
    writes = languageSession?.beforeWorkspaceWrite.event((path) => {
      roots.some((root) => root && matches(root, path)) && entries.set(path, !0);
    }),
    watchers = roots.flatMap((root) => {
      if (!root) return [];
      try {
        let watcher = watch(root, { recursive: !0, persistent: !1 }, (event, name) => {
          if (!name) return;
          let path = resolve2(root, name);
          if (!matches(root, path)) return;
          let uri = Uri.file(path);
          event === "change" || (entries.get(path) && existsSync(path))
            ? (entries.set(path, !0), ignoreChange || change.fire(uri))
            : existsSync(path)
              ? (entries.set(path, !0), ignoreCreate || create.fire(uri))
              : (entries.delete(path), ignoreDelete || remove.fire(uri));
        });
        return (
          watcher.on("error", (error) => console.error(error)),
          languageSession?.readers.add(watcher),
          [watcher]
        );
      } catch (error) {
        return (console.error(error), []);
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
      for (let sub of subscriptions) sub.dispose();
      for (let watcher of watchers) (watcher.close(), languageSession?.readers.delete(watcher));
      (create.dispose(), change.dispose(), remove.dispose());
    },
  };
}
var extensionTrees = new Map(),
  TreeItem = class {
    constructor(value, collapsibleState = 0) {
      (typeof value == "object" && "scheme" in value
        ? (this.resourceUri = value)
        : (this.label = value),
        (this.collapsibleState = collapsibleState));
    }
  };
function createTreeView(id, { treeDataProvider: provider, canSelectMany = !1 }) {
  if (extensionTrees.has(id)) throw new Error(`View already registered: ${id}`);
  let picker = api.window.createQuickPick(),
    byItem = new WeakMap();
  ((picker.canSelectMany = canSelectMany), (picker.matchOnDescription = !0));
  let events = Object.fromEntries(
      [
        "ExpandElement",
        "CollapseElement",
        "ChangeSelection",
        "ChangeVisibility",
        "ChangeCheckboxState",
      ].map((k) => [k, new EventEmitter()]),
    ),
    expanded = new Map(),
    generation = 0,
    disposed = !1,
    visible = !1,
    selection = [],
    title = id,
    description = "",
    message = "",
    key = (element, item) => item.id ?? element;
  function select(rows) {
    let next = rows.map((r) => r.element);
    (selection.length === next.length && selection.every((e, i) => e === next[i])) ||
      ((selection = next), events.ChangeSelection.fire({ selection }));
  }
  function toggle(row, open) {
    (expanded.set(row.key, open),
      events[open ? "ExpandElement" : "CollapseElement"].fire({ element: row.element }));
  }
  async function refresh(target, options = {}) {
    if (!visible || disposed) return;
    let pass = ++generation;
    picker.busy = !0;
    let rows = [];
    async function visit(parent, depth, extra) {
      for (let element of (await provider.getChildren(parent)) ?? []) {
        if (generation !== pass) return;
        let item = await provider.getTreeItem(element);
        if (!item) continue;
        let k = key(element, item),
          branch = !!item.collapsibleState,
          forced = options.parents?.has(k) || (k === target && options.expand);
        branch && (forced || extra > 0) && !expanded.get(k) && toggle({ key: k, element }, !0);
        let open = branch && (expanded.get(k) ?? item.collapsibleState === 2),
          label =
            (typeof item.label == "string" ? item.label : item.label?.label) ??
            item.resourceUri?.path.split("/").pop() ??
            "";
        (rows.push({
          element,
          key: k,
          item,
          branch,
          open,
          iconPath: typeof item.iconPath == "string" ? api.Uri.file(item.iconPath) : item.iconPath,
          resourceUri: item.resourceUri,
          label: "  ".repeat(depth) + (branch ? (open ? "\u25BE " : "\u25B8 ") : "  ") + label,
          description: typeof item.description == "string" ? item.description : void 0,
        }),
          open &&
            (await visit(
              element,
              depth + 1,
              k === target ? Number(options.expand) - 1 : extra - 1,
            )));
      }
    }
    try {
      if ((await visit(void 0, 0, 0), generation !== pass)) return;
      picker.keys?.clear();
      for (let row of rows) byItem.set(row, row);
      picker.items = rows;
      let selected = rows.filter((r) => selection.includes(r.element)),
        found = rows.find((r) => r.key === target);
      (found && (picker.activeItems = [found]),
        (picker.selectedItems = found && options.select !== !1 ? [found] : selected),
        selectItems(picker.selectedItems));
    } finally {
      generation === pass && (picker.busy = !1);
    }
  }
  let report = (error) =>
    api.window.showErrorMessage(error instanceof Error ? error.message : String(error));
  function heading() {
    ((picker.title = [title, description].filter(Boolean).join(" \xB7 ")),
      (picker.placeholder = typeof message == "string" ? message : message?.value));
  }
  function show() {
    if (disposed) throw new Error(`View disposed: ${id}`);
    visible ||
      ((visible = !0), heading(), picker.show(), events.ChangeVisibility.fire({ visible }));
  }
  picker.onDidHide(() => {
    (generation++, (visible = !1), events.ChangeVisibility.fire({ visible }));
  });
  function selectItems(items) {
    select(items.flatMap((item) => byItem.get(item) ?? []));
  }
  (picker.onDidChangeSelection(selectItems),
    picker.onDidAccept(async () => {
      let row = byItem.get(picker.selectedItems[0] ?? picker.activeItems[0]);
      if (row)
        try {
          if ((select([row]), row.branch)) (toggle(row, !row.open), await refresh(row.key));
          else {
            let item =
              (await provider.resolveTreeItem?.(
                row.item,
                row.element,
                new CancellationTokenSource().token,
              )) ?? row.item;
            (item.command
              ? await api.commands.executeCommand(
                  item.command.command,
                  ...(item.command.arguments ?? []),
                )
              : item.resourceUri &&
                (await api.commands.executeCommand("vscode.open", item.resourceUri)),
              (item.command || item.resourceUri) && picker.hide());
          }
        } catch (error) {
          report(error);
        }
    }));
  let change = provider.onDidChangeTreeData?.(() => refresh().catch(report)),
    view = {
      onDidExpandElement: events.ExpandElement.event,
      onDidCollapseElement: events.CollapseElement.event,
      onDidChangeSelection: events.ChangeSelection.event,
      onDidChangeVisibility: events.ChangeVisibility.event,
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
        ((title = v), heading());
      },
      get description() {
        return description;
      },
      set description(v) {
        ((description = v), heading());
      },
      get message() {
        return message;
      },
      set message(v) {
        ((message = v), heading());
      },
      async reveal(element, options = {}) {
        show();
        let parents = new Set();
        for (
          let p = await provider.getParent?.(element);
          p != null;
          p = await provider.getParent?.(p)
        ) {
          let k = key(p, await provider.getTreeItem(p));
          if (parents.has(k)) throw new Error("Circular tree parent");
          parents.add(k);
        }
        await refresh(key(element, await provider.getTreeItem(element)), { ...options, parents });
      },
      dispose() {
        if (!disposed) {
          ((disposed = !0), generation++, change?.dispose(), picker.dispose());
          for (let e of Object.values(events)) e.dispose();
          (extensionTrees.delete(id), languageSession?.publishCommands());
        }
      },
    };
  return (
    extensionTrees.set(id, async () => {
      let hidden = new Promise((resolve5) => {
        let sub = picker.onDidHide(() => {
          (sub.dispose(), resolve5());
        });
      });
      show();
      try {
        (await refresh(), await hidden);
      } finally {
        picker.hide();
      }
    }),
    languageSession?.publishCommands(),
    view
  );
}
var repositories = new Set(),
  repositorySerial = 0;
function createSourceControl(id, label, rootUri) {
  let owner = commandLog.getStore(),
    key = `dotdir.scm.${++repositorySerial}`,
    groups = new Set(),
    changed = new EventEmitter(),
    selected = new EventEmitter(),
    status = makeStatusItem(key, 1, 0, void 0, rootUri?.fsPath),
    commandItems = [],
    statusBarCommands,
    subscriptions = [],
    progress = new Map(),
    disposed = !1,
    count,
    draft = "",
    accept,
    action,
    view,
    inputBox = {
      enabled: !0,
      visible: !0,
      placeholder: "Commit message",
      get value() {
        return draft;
      },
      set value(text) {
        ((draft = String(text)), refresh());
      },
    },
    edit = "edit",
    submit = "submit",
    command = (suffix, run2) => {
      let name = `${key}.${suffix}`;
      return (
        subscriptions.push(api.commands.registerCommand(name, run2)),
        { command: name, title: suffix }
      );
    },
    editCommand = command("message", async () => {
      if (!inputBox.enabled) return;
      let text = await showInputBox({
        title: label,
        value: draft,
        placeHolder: inputBox.placeholder,
        validateInput: async (value) =>
          (await inputBox.validateInput?.(value, value.length))?.message,
      });
      text !== void 0 && (inputBox.value = text);
    }),
    submitCommand = command("accept", async () => {
      let cmd = action?.command ?? accept;
      cmd &&
        inputBox.enabled &&
        action?.enabled !== !1 &&
        (await api.commands.executeCommand(cmd.command, ...(cmd.arguments ?? [])));
    });
  function refresh() {
    if (disposed || !view) return;
    let n = count ?? [...groups].reduce((sum, g) => sum + g.resourceStates.length, 0),
      busy = [...progress.values()].at(-1);
    ((status.text = `${busy ? "$(sync~spin)" : "$(source-control)"} ${label} ${n}`),
      (status.tooltip = [rootUri?.fsPath, busy].filter(Boolean).join(" \xB7 ")),
      (view.description = busy ?? rootUri?.fsPath),
      changed.fire(void 0));
  }
  let provider = {
    onDidChangeTreeData: changed.event,
    getChildren(group) {
      return group
        ? typeof group == "object" && "resourceStates" in group
          ? group.resourceStates
          : []
        : [
            ...(inputBox.visible ? [edit] : []),
            ...(action?.command || accept ? [submit] : []),
            ...[...groups].filter((g) => !g.hideWhenEmpty || g.resourceStates.length),
          ];
    },
    getTreeItem(row) {
      return row === edit
        ? {
            label: draft || inputBox.placeholder,
            description: "Edit message",
            command: editCommand,
          }
        : row === submit
          ? { label: action?.command?.title ?? accept?.title ?? "Commit", command: submitCommand }
          : "resourceStates" in row
            ? {
                id: row.id,
                label: row.label,
                description: String(row.resourceStates.length),
                collapsibleState: 2,
              }
            : {
                resourceUri: row.resourceUri,
                description: row.decorations?.tooltip,
                iconPath: row.decorations?.iconPath,
                command: row.command,
              };
    },
  };
  ((view = createTreeView(key, { treeDataProvider: provider })), (view.title = label));
  let repo = {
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
        let entries = commands ?? [];
        for (; commandItems.length > entries.length;) commandItems.pop().dispose();
        entries.forEach((entry, index) => {
          let item = (commandItems[index] ??= makeStatusItem(
            `${key}.status.${index}`,
            1,
            -1 - index,
            void 0,
            rootUri?.fsPath,
          ));
          ((item.text = entry.title),
            (item.tooltip = entry.tooltip),
            (item.command = entry.command ? entry : void 0),
            item.show());
        });
      },
      get count() {
        return count;
      },
      set count(v) {
        ((count = v), refresh());
      },
      get acceptInputCommand() {
        return accept;
      },
      set acceptInputCommand(v) {
        ((accept = v), refresh());
      },
      get actionButton() {
        return action;
      },
      set actionButton(v) {
        ((action = v), refresh());
      },
      createResourceGroup(id2, label2) {
        let resources = [],
          group = {
            id: id2,
            label: label2,
            hideWhenEmpty: !1,
            get resourceStates() {
              return resources;
            },
            set resourceStates(v) {
              ((resources = v), refresh());
            },
            dispose() {
              (groups.delete(group), refresh());
            },
          };
        return (groups.add(group), refresh(), group);
      },
      dispose() {
        if (!disposed) {
          ((disposed = !0), repositories.delete(record), status.dispose());
          for (let item of commandItems.splice(0)) item.dispose();
          (view.dispose(), groups.clear(), changed.dispose(), selected.dispose());
          for (let sub of subscriptions) sub.dispose();
        }
      },
    },
    record = { repo, owner, progress, refresh };
  return (
    repositories.add(record),
    view.onDidChangeVisibility(() => selected.fire(view.visible)),
    (status.command = command("open", () => extensionTrees.get(key)?.())),
    refresh(),
    status.show(),
    repo
  );
}
function repositoryProgress(owner, id) {
  let targets = [...repositories].filter((r) => r.owner === owner),
    target = targets.find((r) => r.repo.selected) ?? (targets.length === 1 ? targets[0] : void 0);
  if (target)
    return (message) => {
      (message === void 0 ? target.progress.delete(id) : target.progress.set(id, message),
        target.refresh());
    };
}
var scm = {
  createSourceControl,
  get inputBox() {
    return (
      [...repositories].find((r) => r.repo.selected)?.repo.inputBox ??
      [...repositories][0]?.repo.inputBox
    );
  },
};
import {
  isAbsolute as isAbsolute2,
  relative as relative2,
  resolve as resolve3,
  sep as sep3,
} from "node:path";
var bundledGit = new Map();
function gitFallback(id) {
  if (
    !(id !== "vscode.git" && id !== "vscode.git-base") &&
    api.workspace.getConfiguration("dotdir.git").get("enabled", !0) !== !1
  ) {
    if (!bundledGit.has(id)) {
      let pending,
        exports,
        changed = new EventEmitter(),
        metadata = {
          id,
          extensionKind: 2,
          extensionPath: "",
          extensionUri: Uri.parse(`dotdir:/${id}`),
          packageJSON: { publisher: "vscode", name: id.slice(7), version: "1.0.0", isBuiltin: !0 },
          get isActive() {
            return !!exports;
          },
          get exports() {
            return exports;
          },
          activate() {
            return (pending ??= (async () => {
              let service = id === "vscode.git" ? await createGitService() : createGitBase(),
                enabled = () =>
                  id !== "vscode.git" ||
                  api.workspace.getConfiguration("git").get("enabled", !0) !== !1,
                previous = enabled();
              return (
                api.workspace.onDidChangeConfiguration(() => {
                  previous !== enabled() && changed.fire((previous = enabled()));
                }),
                (exports = {
                  get enabled() {
                    return enabled();
                  },
                  onDidChangeEnablement: changed.event,
                  getAPI(version) {
                    if (!enabled()) throw Error(`${id} is disabled`);
                    if (version !== 1) throw Error(`Unsupported Git API version ${version}`);
                    return service;
                  },
                  ...(id === "vscode.git"
                    ? {
                        getGitPath: async () => service.git.path,
                        getRepositories: async () => service.repositories,
                      }
                    : {}),
                })
              );
            })().catch((error) => {
              throw ((pending = void 0), error);
            }));
          },
        };
      bundledGit.set(id, metadata);
    }
    return bundledGit.get(id);
  }
}
function createGitBase() {
  let providers = new Set();
  return {
    registerRemoteSourceProvider(provider) {
      return (providers.add(provider), new Disposable(() => providers.delete(provider)));
    },
    async getRemoteSourceActions(url) {
      return (
        await Promise.all(
          [...providers].map(async (p) => (await p.getRemoteSourceActions?.(url)) ?? []),
        )
      ).flat();
    },
    async pickRemoteSource(options = {}) {
      let { title, placeholder: placeHolder, providerName, providerLabel, branch } = options,
        provider = [...providers].find((p) => p.name === providerName),
        url;
      if (!providerName) {
        let items = [...providers].map((p) => ({
          label: providerLabel?.(p) ?? p.label ?? p.name,
          provider: p,
        }));
        if (
          (items.push({
            label:
              typeof options.urlLabel == "string" ? options.urlLabel : "Enter repository URL\u2026",
          }),
          options.showRecentSources)
        )
          for (let p of providers)
            for (let source of (await p.getRecentRemoteSources?.()) ?? [])
              items.push({ label: source.name, provider: p, url: source.url });
        let choice = await api.window.showQuickPick(items, { title, placeHolder });
        if (!choice) return;
        ((provider = choice.provider),
          (url = choice.url),
          provider || (url = await api.window.showInputBox({ title, placeHolder })));
      }
      if (provider && !url) {
        let query = provider.supportsQuery
          ? await api.window.showInputBox({
              title,
              placeHolder: provider.placeholder ?? placeHolder,
            })
          : void 0;
        if (provider.supportsQuery && query === void 0) return;
        let sources = (await provider.getRemoteSources(query)) ?? [];
        url = (
          await api.window.showQuickPick(
            sources.map((s) => ({ ...s, label: s.name })),
            { title, placeHolder },
          )
        )?.url;
      }
      if (
        (Array.isArray(url) &&
          (url = url.length === 1 ? url[0] : await api.window.showQuickPick(url, { title })),
        !url || !branch)
      )
        return url;
      let branches = await provider?.getBranches?.(url);
      if (!branches?.length) return { url };
      let selected = await api.window.showQuickPick(branches, {
        title,
        placeHolder: "Select a branch",
      });
      return selected ? { url, branch: selected } : void 0;
    },
  };
}
var gitStatuses =
  "INDEX_MODIFIED INDEX_ADDED INDEX_DELETED INDEX_RENAMED INDEX_COPIED MODIFIED DELETED UNTRACKED IGNORED INTENT_TO_ADD INTENT_TO_RENAME TYPE_CHANGED ADDED_BY_US ADDED_BY_THEM DELETED_BY_US DELETED_BY_THEM BOTH_ADDED BOTH_DELETED BOTH_MODIFIED".split(
    " ",
  );
function gitDisplayPath(path) {
  return process.platform !== "win32"
    ? path
    : path.replace(/^\\\\\?\\UNC\\/i, "\\\\\\\\").replace(/^\\\\\?\\(?=[A-Za-z]:)/, "");
}
function gitContains(root, path) {
  let rel = relative2(gitDisplayPath(root), gitDisplayPath(path));
  return rel !== ".." && !rel.startsWith(`..${sep3}`) && !isAbsolute2(rel);
}
function gitRepository(root, refresh) {
  let displayRoot = gitDisplayPath(root),
    changed = new EventEmitter(),
    committed = new EventEmitter(),
    checkedOut = new EventEmitter(),
    state = {
      HEAD: { name: "", type: 0 },
      refs: [],
      remotes: [],
      submodules: [],
      indexChanges: [],
      mergeChanges: [],
      workingTreeChanges: [],
      onDidChange: changed.event,
      worktrees: [],
      untrackedChanges: [],
    },
    signature,
    update = (raw) => {
      let next = JSON.stringify(raw);
      if (signature === next) return;
      let { HEAD, refs, remotes, submodules, files } = raw,
        switched = signature !== void 0 && state.HEAD.name !== HEAD.name;
      Object.assign(state, {
        HEAD,
        refs,
        remotes,
        submodules,
        indexChanges: [],
        mergeChanges: [],
        workingTreeChanges: [],
      });
      for (let file2 of files) {
        let uri = Uri.file(resolve3(displayRoot, file2.path)),
          originalUri = file2.previous ? Uri.file(resolve3(displayRoot, file2.previous)) : uri;
        state[file2.group].push({
          uri,
          originalUri,
          renameUri: file2.previous ? uri : void 0,
          status: gitStatuses.indexOf(file2.status),
        });
      }
      let notify = signature !== void 0;
      ((signature = next), notify && changed.fire(), switched && checkedOut.fire());
    },
    change = (action, paths) =>
      refresh({
        root,
        action,
        paths: paths.map((p) =>
          resolve3(
            root,
            relative2(
              displayRoot,
              resolve3(displayRoot, gitDisplayPath(typeof p == "string" ? p : p.fsPath)),
            ),
          ),
        ),
      }),
    filter = (refs, query = {}) => {
      if (query.contains || (query.sort && query.sort !== "alphabetically"))
        throw Error("Unsupported Git ref query");
      let patterns = [query.pattern ?? ""].flat();
      return refs.filter((r) => patterns.some((p) => r.name.startsWith(p))).slice(0, query.count);
    };
  return {
    repo: {
      rootUri: Uri.file(displayRoot),
      kind: "repository",
      isUsingVirtualFileSystem: !1,
      state,
      onDidCommit: committed.event,
      onDidCheckout: checkedOut.event,
      checkout: (branch) => refresh({ root, action: "checkout", branch, current: state.HEAD.name }),
      status: () => refresh(),
      add: (paths) => change("stage", paths),
      revert: (paths) => change("unstage", paths),
      async commit(message, options = {}) {
        if (Object.values(options).some(Boolean)) throw Error("Only staged commits are supported");
        (await refresh({ root, action: "commit", message }), committed.fire());
      },
      async getRefs(query) {
        return filter(state.refs, query);
      },
      async getBranches(query = {}) {
        return filter(
          state.refs.filter((r) => r.type === 0 || (query.remote && r.type === 1)),
          query,
        );
      },
      async getBranch(name) {
        let ref =
          state.HEAD.name === name
            ? state.HEAD
            : state.refs.find((r) => r.type !== 2 && r.name === name);
        if (!ref) throw Error(`Unknown Git branch ${name}`);
        return ref;
      },
    },
    update,
  };
}
async function createGitService() {
  let base = await extensionMetadata("vscode.git-base").activate(),
    opened = new EventEmitter(),
    closed = new EventEmitter(),
    records = new Map(),
    folders = new Set(),
    queue = Promise.resolve(),
    generation = 0,
    busy = 0;
  function refresh(operation = {}) {
    let current2 = generation;
    busy++;
    let result = queue
      .then(async () => {
        if (current2 !== generation) throw Error("Git workspace changed");
        let snapshots = await filesystemRequest({
          kind: "nativeGit",
          folders: [...folders],
          ...operation,
        });
        if (current2 === generation) {
          for (let [root, { repo }] of records)
            snapshots.some((s) => s.root === root) || (records.delete(root), closed.fire(repo));
          for (let raw of snapshots) {
            let old = records.get(raw.root),
              record = old ?? gitRepository(raw.root, refresh);
            (record.update(raw), old || (records.set(raw.root, record), opened.fire(record.repo)));
          }
        }
      })
      .finally(() => busy--);
    return ((queue = result.catch(() => {})), result);
  }
  let warn = (error) =>
    console.warn("Git refresh failed:", error instanceof Error ? error.message : error);
  return (
    api.workspace.onDidChangeWorkspaceFolders(() => {
      (generation++, folders.clear());
      let folder = api.workspace.workspaceFolders?.[0]?.uri;
      for (let [root, { repo }] of records)
        (folder?.scheme === "file" && gitContains(root, folder.fsPath)) ||
          (records.delete(root), closed.fire(repo));
      refresh().catch(warn);
    }),
    await refresh().catch(warn),
    setInterval(() => {
      busy || refresh().catch(warn);
    }, 2500).unref(),
    {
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
        return uri?.scheme !== "file"
          ? null
          : (this.repositories
              .filter((r) => gitContains(r.rootUri.fsPath, uri.fsPath))
              .sort((a, b) => b.rootUri.fsPath.length - a.rootUri.fsPath.length)[0] ?? null);
      },
      async openRepository(uri) {
        return uri?.scheme !== "file"
          ? null
          : (folders.add(uri.fsPath), await refresh(), this.getRepository(uri));
      },
      async getRepositoryRoot(uri) {
        return (await this.openRepository(uri))?.rootUri ?? null;
      },
      registerRemoteSourceProvider: (provider) =>
        base.getAPI(1).registerRemoteSourceProvider(provider),
    }
  );
}
var gitCommands = [
  "git.api.getRepositories",
  "git.api.getRepositoryState",
  "git.api.getRemoteSources",
  "git-base.api.getRemoteSources",
  "git.refresh",
  "git.stage",
  "git.unstage",
];
function nativeGitCommand(id) {
  let owner = id.startsWith("git-base.") ? "vscode.git-base" : "vscode.git";
  return (
    gitCommands.includes(id) &&
    !extensions.has(owner) &&
    !registered.has(id) &&
    !remoteCommands.has(id) &&
    !!gitFallback(owner)
  );
}
async function runGitCommand(id, args) {
  if (id.endsWith(".getRemoteSources"))
    return id === "git.api.getRemoteSources"
      ? api.commands.executeCommand("git-base.api.getRemoteSources", ...args)
      : (await extensionMetadata("vscode.git-base").activate()).getAPI(1).pickRemoteSource(args[0]);
  let git = (await extensionMetadata("vscode.git").activate()).getAPI(1);
  if ((await git.ready(), id === "git.refresh")) return git.refresh();
  if (id === "git.api.getRepositories") return git.repositories.map((r) => r.rootUri.toString());
  if (id === "git.api.getRepositoryState") {
    if (typeof args[0] != "string") throw TypeError("Expected a repository URI");
    let state = git.getRepository(Uri.parse(args[0]))?.state;
    if (!state) return null;
    let ref = (r) => ({ ...r, type: ["Head", "RemoteHead", "Tag"][r.type] }),
      changes = (items) =>
        items.map((c) => ({
          uri: c.uri.toString(),
          originalUri: c.originalUri.toString(),
          renameUri: c.renameUri?.toString(),
          status: gitStatuses[c.status],
        }));
    return {
      HEAD: ref(state.HEAD),
      refs: state.refs.map(ref),
      remotes: state.remotes,
      submodules: state.submodules,
      mergeChanges: changes(state.mergeChanges),
      indexChanges: changes(state.indexChanges),
      workingTreeChanges: changes(state.workingTreeChanges),
    };
  }
  let paths = new Map();
  for (let arg of args.flat()) {
    let uri = arg && typeof arg == "object" && "resourceUri" in arg ? arg.resourceUri : arg;
    if (!uri || typeof uri != "object" || !("fsPath" in uri) || typeof uri.fsPath != "string")
      throw Error("Expected a file URI");
    let repo = git.getRepository(uri);
    if (!repo) throw Error("Select a file in an open Git repository");
    (paths.has(repo) || paths.set(repo, []), paths.get(repo).push(uri.fsPath));
  }
  if (!paths.size) throw Error("Specify files to change");
  for (let [repo, files] of paths) await repo[id === "git.stage" ? "add" : "revert"](files);
}
var participants = new Map(),
  ChatRequestTurn = class {},
  ChatResponseTurn = class {},
  ChatResponseMarkdownPart = class {
    constructor(value) {
      this.value = typeof value == "string" ? new MarkdownString(value) : value;
    }
  },
  ChatResponseProgressPart = class {
    constructor(value) {
      this.value = value;
    }
  },
  ChatResponseAnchorPart = class {
    constructor(value, title) {
      ((this.value = value), (this.title = title));
    }
  },
  ChatResponseReferencePart = class {
    constructor(value, iconPath) {
      Object.assign(this, { value, iconPath });
    }
  },
  ChatResponseCommandButtonPart = class {
    constructor(value) {
      this.value = value;
    }
  },
  ChatResponseFileTreePart = class {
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
  ChatResultFeedbackKind: { Unhelpful: 0, Helpful: 1 },
});
function createParticipant(id, requestHandler) {
  if (participants.has(id)) throw new Error(`Duplicate chat participant ${id}`);
  let owner = commandLog.getStore(),
    feedback = new EventEmitter(),
    panels = new Set(),
    participant = {
      id,
      requestHandler,
      onDidReceiveFeedback: feedback.event,
      dispose() {
        if (participants.get(id)?.participant === participant) {
          (participants.delete(id), feedback.dispose());
          for (let panel of panels) panel.dispose();
        }
      },
    };
  return (participants.set(id, { participant, owner, panels, feedback }), participant);
}
function chatHtml() {
  let nonce = globalThis.crypto.randomUUID();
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
  let entry = participants.get(id);
  if (!entry) throw new Error(`Chat participant is unavailable: ${id}`);
  let { participant } = entry;
  return runOwned(entry.owner, () => {
    let panel = createWebviewPanel("dotdir.chat", `Chat \xB7 ${id}`, 1, {
      enableScripts: !0,
      retainContextWhenHidden: !0,
      localResourceRoots: [],
    });
    entry.panels.add(panel);
    let history = [],
      rows = [],
      actions = [],
      active,
      status = "",
      timer,
      closed = !1,
      render = () => {
        (clearTimeout(timer),
          (timer = void 0),
          closed || panel.webview.postMessage({ rows, status, busy: !!active }));
      },
      schedule = () => {
        timer ??= setTimeout(render, 35);
      };
    panel.onDidDispose(() => {
      ((closed = !0), clearTimeout(timer), active?.cancel(), entry.panels.delete(panel));
    });
    async function ask(prompt, command) {
      if (active || closed || !prompt.trim()) return;
      requireModelTrust();
      let source = (active = new CancellationTokenSource()),
        token = source.token,
        response = [],
        row = { name: id, text: "", actions: [] };
      (rows.push({ name: "You", text: prompt, actions: [] }, row),
        (status = "Working\u2026"),
        render());
      let add = (label, fn) => row.actions.push({ label, index: actions.push(fn) - 1 });
      function push(part) {
        if (!(active !== source || token.isCancellationRequested)) {
          if (part instanceof ChatResponseProgressPart) status = part.value;
          else if (part instanceof ChatResponseMarkdownPart) row.text += part.value.value;
          else if (part instanceof ChatResponseCommandButtonPart)
            add(part.value.title, () =>
              api.commands.executeCommand(part.value.command, ...(part.value.arguments ?? [])),
            );
          else if (part instanceof ChatResponseFileTreePart) {
            let tree = (items, indent = "") =>
              items
                .map(
                  (i) => `${indent}${i.name}
${tree(i.children ?? [], `${indent}  `)}`,
                )
                .join("");
            row.text += `
${tree(part.value)}`;
          } else if (
            part instanceof ChatResponseAnchorPart ||
            part instanceof ChatResponseReferencePart
          ) {
            let v = part.value,
              uri = "uri" in v ? v.uri : v;
            add(
              (part instanceof ChatResponseAnchorPart ? part.title : void 0) ?? uri.toString(),
              () =>
                api.window.showTextDocument(uri, { selection: "range" in v ? v.range : void 0 }),
            );
          }
          (part instanceof ChatResponseProgressPart || response.push(part), schedule());
        }
      }
      let stream = {
        push,
        markdown: (v) => push(new ChatResponseMarkdownPart(v)),
        progress: (v) => push(new ChatResponseProgressPart(v)),
        anchor: (...a) => push(new ChatResponseAnchorPart(...a)),
        reference: (...a) => push(new ChatResponseReferencePart(...a)),
        button: (v) => push(new ChatResponseCommandButtonPart(v)),
        filetree: (...a) => push(new ChatResponseFileTreePart(...a)),
      };
      try {
        let models = await cancellableModel(token, () => languageModels.selectChatModels()),
          model = models[0];
        if (models.length > 1) {
          let choice = await api.window.showQuickPick(
            models.map((m) => ({ label: m.name, description: m.vendor, model: m })),
            { placeHolder: "Choose a model" },
            token,
          );
          if (!choice) {
            status = "Cancelled";
            return;
          }
          model = choice.model;
        }
        (checkModelToken(token), requireModelTrust());
        let request = {
            prompt,
            command,
            references: [],
            toolReferences: [],
            toolInvocationToken: {},
            model,
          },
          result =
            (await cancellableModel(token, () =>
              participant.requestHandler(request, { history: history.slice() }, stream, token),
            )) ?? {};
        (checkModelToken(token),
          history.push(
            Object.assign(new ChatRequestTurn(), {
              prompt,
              command,
              participant: id,
              references: [],
              toolReferences: [],
            }),
            Object.assign(new ChatResponseTurn(), { response, result, participant: id, command }),
          ),
          (status = result.errorDetails?.message ?? ""));
        let follow = participant.followupProvider;
        if (follow) {
          let items = await cancellableModel(token, () =>
            follow.provideFollowups(result, { history: history.slice() }, token),
          );
          for (let item of items ?? [])
            (!item.participant || item.participant === id) &&
              add(item.label ?? item.prompt, () => ask(item.prompt, item.command));
        }
      } catch (e) {
        status = token.isCancellationRequested
          ? "Cancelled"
          : e instanceof Error
            ? e.message
            : String(e);
      } finally {
        (source.dispose(), (active = void 0), render());
      }
    }
    (panel.webview.onDidReceiveMessage((message) =>
      runOwned(entry.owner, async () => {
        try {
          if (!message || typeof message != "object") return;
          if ("stop" in message && message.stop) {
            active?.cancel();
            return;
          }
          (requireModelTrust(),
            "ready" in message && message.ready
              ? render()
              : "ask" in message && typeof message.ask == "string"
                ? await ask(message.ask)
                : "action" in message &&
                  typeof message.action == "number" &&
                  Number.isInteger(message.action) &&
                  (await actions[message.action]?.()));
        } catch (e) {
          ((status = e instanceof Error ? e.message : String(e)), render());
        }
      }),
    ),
      (panel.webview.html = chatHtml()));
  });
}
var accountProviders = new Map(),
  accountChanges = new EventEmitter();
function secretStorage(extension) {
  let changed = new EventEmitter(),
    request = (action, key, value) => {
      if (typeof key != "string" || (action === "store" && typeof value != "string"))
        throw new TypeError("Expected a string key and value");
      return windowRequest({ kind: "secret", extension, action, key, value });
    };
  return {
    onDidChange: changed.event,
    async get(key) {
      return (await request("get", key)) ?? void 0;
    },
    async store(key, value) {
      (await request("store", key, value), changed.fire({ key }));
    },
    async delete(key) {
      (await request("delete", key)) && changed.fire({ key });
    },
  };
}
function extensionAuthentication(extension) {
  let ask = (...args) =>
    commandLog.run(extension, () => api.window.showInformationMessage(...args));
  return {
    onDidChangeSessions: accountChanges.event,
    registerAuthenticationProvider(id, label, provider, _options = {}) {
      if (accountProviders.has(id))
        throw new Error(`Authentication provider already registered: ${id}`);
      let info = { id, label },
        grants2 = new Set(),
        entry = { info, provider, grants: grants2, owner: extension },
        notify = () => {
          (grants2.clear(), accountChanges.fire({ provider: info }));
        },
        sub = provider.onDidChangeSessions(notify),
        command = `dotdir.accounts.${id}`,
        action = commandLog.run(extension, () =>
          api.commands.registerCommand(command, async () => {
            let sessions = await provider.getSessions(void 0, {}),
              selected = await showQuickPick(
                sessions.map((s) => ({
                  label: s.account.label,
                  description: s.scopes.join(", "),
                  id: s.id,
                })),
                { title: `Sign out of ${label}` },
              );
            !selected ||
              accountProviders.get(id) !== entry ||
              ((await ask(`Sign out of ${label} as ${selected.label}?`, "Sign Out", "Cancel")) ===
                "Sign Out" &&
                (await provider.removeSession(selected.id), grants2.clear()));
          }),
        ),
        status = commandLog.run(extension, () => createStatusBarItem(command, 2, 0));
      return (
        (status.text = `$(account) ${label}`),
        (status.tooltip = "Manage accounts"),
        (status.command = command),
        status.show(),
        accountProviders.set(id, entry),
        notify(),
        new Disposable(() => {
          accountProviders.get(id) === entry &&
            (accountProviders.delete(id),
            sub.dispose(),
            action.dispose(),
            status.dispose(),
            notify());
        })
      );
    },
    async getAccounts(id) {
      let entry = accountProviders.get(id);
      if (!entry) throw new Error(`No authentication provider for ${id}`);
      let sessions = await entry.provider.getSessions(void 0, {});
      return [...new Map(sessions.map((s) => [s.account.id, s.account])).values()];
    },
    async getSession(id, scopes, options = {}) {
      let entry = accountProviders.get(id);
      if (!entry) {
        if (options.silent) return;
        throw new Error(`No authentication provider for ${id}`);
      }
      let { provider, grants: grants2, info } = entry,
        requested = [...new Set(scopes)].sort(),
        key = (s) =>
          JSON.stringify([extension, s.account.id, s.id, requested, [...s.scopes].sort()]),
        matches = (s) =>
          (!options.account || options.account.id === s.account.id) &&
          requested.every((scope) => s.scopes.includes(scope)),
        sessions = (await provider.getSessions(requested, { account: options.account })).filter(
          matches,
        );
      if (!options.forceNewSession && !options.clearSessionPreference) {
        let allowed = sessions.find((s) => grants2.has(key(s)));
        if (allowed) return allowed;
      }
      if (options.silent) return;
      let session = options.forceNewSession ? void 0 : sessions[0];
      if (session && sessions.length > 1) {
        let choice = await showQuickPick(
          sessions.map((s) => ({ label: s.account.label, session: s })),
          { title: `Choose account for ${extension}` },
        );
        if (!choice) return;
        session = choice.session;
      }
      if (!session) {
        if (!options.createIfNone && !options.forceNewSession) return;
        if (
          (await ask(
            `${extension} requests sign-in with ${info.label} (${requested.join(", ")}).`,
            "Continue",
            "Cancel",
          )) !== "Continue"
        )
          throw new Error("Sign-in cancelled");
        if (
          ((session = await provider.createSession(requested, { account: options.account })),
          !matches(session))
        )
          throw new Error("The selected account or scopes do not match");
      }
      let grant = key(session);
      if (
        (await ask(
          `Allow ${extension} to use ${info.label} (${entry.owner}) as ${session.account.label}? Permissions: ${session.scopes.join(", ") || "account access"}`,
          "Allow",
          "Cancel",
        )) !== "Allow" ||
        accountProviders.get(id) !== entry
      ) {
        if (options.createIfNone || options.forceNewSession)
          throw new Error("Account access cancelled");
        return;
      }
      let current2 = (await provider.getSessions(requested, { account: session.account })).find(
        (s) => key(s) === grant,
      );
      if (!current2 || accountProviders.get(id) !== entry)
        throw new Error("Account changed during authorization");
      return (grants2.add(grant), current2);
    },
  };
}
import { basename as basename4, relative as relative3, sep as sep4 } from "node:path";
function customDefinition(task) {
  let folder = task.scope?.uri?.fsPath ?? api.workspace.workspaceFolders?.[0]?.uri.fsPath,
    editor = api.window.activeTextEditor,
    file2 = editor?.document.uri.fsPath,
    paths = process.getBuiltinModule("node:path"),
    vars = {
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
      lineNumber: editor?.selection && editor.selection.active.line + 1,
    };
  function expand(value) {
    return Array.isArray(value)
      ? value.map(expand)
      : value && typeof value == "object"
        ? Object.fromEntries(Object.entries(value).map(([k, v]) => [k, expand(v)]))
        : typeof value != "string"
          ? value
          : value.replace(/\$\{([^}]+)\}/g, (literal, key) => {
              if (key === "selectedText")
                return editor?.document.getText(editor.selection) ?? literal;
              if (key.startsWith("env:")) return process.env[key.slice(4)] ?? "";
              if (key.startsWith("config:"))
                return (
                  api.workspace.getConfiguration(void 0, task.scope?.uri).get(key.slice(7)) ??
                  literal
                );
              if (key.startsWith("workspaceFolder:"))
                return (
                  api.workspace.workspaceFolders?.find((f) => f.name === key.slice(16))?.uri
                    .fsPath ?? literal
                );
              if (key.startsWith("command:") || key.startsWith("input:"))
                throw Error(`Interactive task variable unavailable: ${key}`);
              return Object.hasOwn(vars, key) ? String(vars[key] ?? literal) : literal;
            });
  }
  let definition = expand(task.definition);
  if (
    !definition ||
    typeof definition != "object" ||
    !("type" in definition) ||
    typeof definition.type != "string"
  )
    throw Error("Invalid task definition");
  return { ...definition, type: definition.type };
}
var CustomExecution = class {
    constructor(callback) {
      this.callback = callback;
    }
  },
  ProcessExecution = class {
    constructor(process2, args = [], options = {}) {
      (Array.isArray(args) || ((options = args), (args = [])),
        (this.process = process2),
        (this.args = args),
        (this.options = options));
    }
  },
  ShellExecution = class {
    constructor(command, args, options) {
      Array.isArray(args)
        ? ((this.command = command), (this.args = args), (this.options = options))
        : ((this.commandLine = command), (this.options = args));
    }
  },
  Task = class {
    constructor(definition, ...args) {
      let [scope, name, source, execution2, problemMatchers = []] =
        typeof args[0] == "string" ? [2, ...args] : args;
      Object.assign(this, {
        definition,
        scope,
        name,
        source,
        execution: execution2,
        problemMatchers: Array.isArray(problemMatchers) ? problemMatchers : [problemMatchers],
        isBackground: !1,
        presentationOptions: {},
        runOptions: {},
      });
    }
  },
  TaskGroup = class _TaskGroup {
    constructor(id, label) {
      Object.assign(this, { id, label });
    }
    static Build = new _TaskGroup("build", "Build");
    static Test = new _TaskGroup("test", "Test");
    static Clean = new _TaskGroup("clean", "Clean");
    static Rebuild = new _TaskGroup("rebuild", "Rebuild");
  },
  taskProviders = new Map(),
  runningTasks = new Map(),
  taskOwners = new WeakMap(),
  taskEvents = Object.fromEntries(
    ["StartTask", "EndTask", "StartTaskProcess", "EndTaskProcess"].map((k) => [
      k,
      new EventEmitter(),
    ]),
  );
function taskTrust() {
  if (!api.workspace.isTrusted) throw new Error("Tasks require a trusted workspace");
}
async function withTaskToken(fn) {
  let source = new CancellationTokenSource();
  try {
    return await fn(source.token);
  } finally {
    source.dispose();
  }
}
function taskOptions(task) {
  let e = task.execution,
    o = (e && "options" in e ? e.options : void 0) ?? {},
    shellPath,
    shellArgs;
  if (e instanceof ProcessExecution) ((shellPath = e.process), (shellArgs = e.args));
  else if (e instanceof ShellExecution) {
    let windows = process.platform === "win32";
    shellPath = o.executable ?? (windows ? "powershell.exe" : "/bin/sh");
    let powershell = /(^|[\\/])(pwsh|powershell)(\.exe)?$/i.test(shellPath),
      quoted = (value) => {
        let s = typeof value == "string" ? value : value.value;
        return powershell ? `'${s.replaceAll("'", "''")}'` : `'${s.replaceAll("'", "'\\''")}'`;
      },
      line =
        e.commandLine ??
        (powershell ? "& " : "") + [e.command, ...(e.args ?? [])].map(quoted).join(" ");
    shellArgs = [...(o.shellArgs ?? (powershell ? ["-NoProfile", "-Command"] : ["-c"])), line];
  } else throw new Error("This task needs a process or shell execution");
  if (!shellPath || !shellArgs.every((a) => typeof a == "string"))
    throw new Error("Invalid task command");
  return { name: task.name, shellPath, shellArgs, cwd: o.cwd ?? task.scope?.uri, env: o.env };
}
var tasks = {
  ...Object.fromEntries(Object.entries(taskEvents).map(([k, v]) => [`onDid${k}`, v.event])),
  get taskExecutions() {
    return [...runningTasks.values()];
  },
  registerTaskProvider(type, provider) {
    let entry = { type, provider };
    return (
      taskProviders.set(entry, provider),
      languageSession?.publishCommands(),
      new Disposable(() => {
        (taskProviders.delete(entry), languageSession?.publishCommands());
      })
    );
  },
  async fetchTasks(filter = {}) {
    taskTrust();
    let result = [];
    for (let [entry, provider] of taskProviders) {
      if (filter.type && filter.type !== entry.type) continue;
      let items = await withTaskToken((token) => provider.provideTasks(token));
      if (taskProviders.has(entry))
        for (let task of items ?? []) (taskOwners.set(task, entry), result.push(task));
    }
    return result;
  },
  async executeTask(task) {
    if ((taskTrust(), !task.execution)) {
      let owner = taskOwners.get(task);
      for (let [entry, provider] of taskProviders) {
        if (
          entry.type !== task.definition.type ||
          (owner && owner !== entry) ||
          !provider.resolveTask
        )
          continue;
        let resolved = await withTaskToken((token) => provider.resolveTask(task, token));
        if (resolved?.execution && taskProviders.has(entry)) {
          task = resolved;
          break;
        }
      }
    }
    taskTrust();
    let options;
    if (task.execution instanceof CustomExecution) {
      let pty = await task.execution.callback(customDefinition(task));
      try {
        (taskTrust(), (options = { name: task.name, pty, cwd: task.scope?.uri }));
      } catch (error) {
        throw (pty?.close(), error);
      }
    } else options = taskOptions(task);
    let terminal;
    try {
      terminal = createTerminal(options);
    } catch (error) {
      throw ("pty" in options && options.pty?.close(), error);
    }
    let execution2 = {
      task,
      terminate() {
        runningTasks.has(terminal) && terminal.dispose();
      },
    };
    return (
      runningTasks.set(terminal, execution2),
      taskEvents.StartTask.fire({ execution: execution2 }),
      task.presentationOptions?.reveal !== 3 && terminal.show(!0),
      execution2
    );
  },
};
terminalOpened.event((terminal) => {
  let execution2 = runningTasks.get(terminal);
  execution2 &&
    terminal.nativePid != null &&
    taskEvents.StartTaskProcess.fire({ execution: execution2, processId: terminal.nativePid });
});
terminalClosed.event((terminal) => {
  let execution2 = runningTasks.get(terminal);
  execution2 &&
    (runningTasks.delete(terminal),
    terminal.nativePid != null &&
      taskEvents.EndTaskProcess.fire({
        execution: execution2,
        exitCode: terminal.exitStatus?.code,
      }),
    taskEvents.EndTask.fire({ execution: execution2 }));
});
async function pickTask(type) {
  let items = await tasks.fetchTasks({ type }),
    choice = await showQuickPick(
      items.map((task) => ({
        label: task.name,
        description: task.source,
        detail: task.detail,
        task,
      })),
      { title: "Run Task" },
    );
  choice && (await tasks.executeTask(choice.task));
}
import { mkdirSync } from "node:fs";
var vscode_version_default = `1.149.0
`;
import { format as formatLog } from "node:util";
import { createHash as createHash3 } from "node:crypto";
import { readFile as readFile2, stat as stat2, lstat as lstat2 } from "node:fs/promises";
import { realpathSync, statSync } from "node:fs";
import {
  createRequire,
  flushCompileCache,
  registerHooks,
  syncBuiltinESMExports,
} from "node:module";
import childProcess from "node:child_process";
import {
  basename as basename5,
  isAbsolute as isAbsolute3,
  posix as posix4,
  relative as relative4,
  resolve as resolve4,
  sep as sep5,
} from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath, pathToFileURL } from "node:url";
var protocol = process.stdout.write.bind(process.stdout),
  send = (message) =>
    protocol(`${JSON.stringify(message)}
`);
function errorDetails(reason) {
  let error = reason && typeof reason == "object" ? reason : void 0,
    message = String(error?.message ?? reason),
    stack =
      typeof error?.stack == "string"
        ? error.stack
            .split(`
`)
            .slice(1)
            .join(`
`)
            .slice(0, 8192)
        : void 0;
  return { message, stack };
}
if (process.env.DOTDIR_VSCODE_LANGUAGE !== "1") {
  let stderr = process.stderr.write.bind(process.stderr);
  process.stderr.write = new Proxy(process.stderr.write, {
    apply(_target, _receiver, args) {
      let [chunk, encoding, callback] = args,
        extension = commandLog.getStore();
      if (!extension) return stderr(chunk, encoding, callback);
      let buffer =
          typeof chunk == "string"
            ? Buffer.from(
                chunk,
                typeof encoding == "string" && Buffer.isEncoding(encoding) ? encoding : void 0,
              )
            : Buffer.from(chunk),
        written = send({ type: "log", extension, message: buffer.subarray(0, 8192).toString() }),
        done = typeof encoding == "function" ? encoding : callback;
      return (done && queueMicrotask(done), written);
    },
  });
}
process.stdout.write = process.stderr.write.bind(process.stderr);
process.on("unhandledRejection", (reason) =>
  console.error("Unhandled extension rejection:", reason),
);
function desktopCommandArguments(args) {
  let item = args[0];
  if (
    args.length !== 1 ||
    !item ||
    typeof item != "object" ||
    !("$dotdirMenuUri" in item) ||
    typeof item.$dotdirMenuUri != "string"
  )
    return args;
  let uri = Uri.parse(item.$dotdirMenuUri);
  return !("selection" in item) || !Array.isArray(item.selection)
    ? [uri]
    : [
        uri,
        item.selection.map((value) => {
          if (typeof value != "string") throw TypeError("Expected a selection URI");
          return Uri.parse(value);
        }),
      ];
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
    let host = authority || scheme === "file" ? `//${authority}` : "",
      encodedPath = path.split("/").map(encodeURIComponent).join("/"),
      search = query ? `?${encodeURIComponent(query)}` : "",
      hash = fragment ? `#${encodeURIComponent(fragment)}` : "";
    return _Uri.parse(`${scheme}:${host}${encodedPath}${search}${hash}`);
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
    let url = new URL(this.url);
    return (
      change.scheme !== void 0 && (url.protocol = `${change.scheme}:`),
      change.authority !== void 0 && (url.host = change.authority),
      change.path !== void 0 &&
        (url.pathname = change.path.split("/").map(encodeURIComponent).join("/")),
      change.query !== void 0 && (url.search = encodeURIComponent(change.query)),
      change.fragment !== void 0 && (url.hash = encodeURIComponent(change.fragment)),
      new _Uri(url)
    );
  }
  toString() {
    return this.url.href;
  }
  toJSON() {
    return {
      scheme: this.scheme,
      authority: this.authority,
      path: this.path,
      query: this.query,
      fragment: this.fragment,
    };
  }
};
function localization() {
  return extensions.get(commandLog.getStore() ?? current?.extensionId ?? "")?.request.localization;
}
function translate(messageOrOptions, ...args) {
  let options =
      typeof messageOrOptions == "string"
        ? {
            message: messageOrOptions,
            args: typeof args[0] == "object" && args[0] !== null ? args[0] : args,
          }
        : messageOrOptions,
    { message, comment, args: values = {} } = options,
    note = Array.isArray(comment) ? comment.join("") : comment,
    key = note ? `${message}/${note}` : message,
    messages = localization()?.bundle?.messages;
  return (messages && Object.hasOwn(messages, key) ? messages[key] : message).replace(
    /\{([^{}]+)\}/g,
    (placeholder, name) =>
      Object.hasOwn(values, name) ? String(Reflect.get(values, name)) : placeholder,
  );
}
var messageContext = new AsyncLocalStorage3(),
  messageReplies = new Map(),
  nextMessage = 0;
async function showMessage(severity, message, ...items) {
  let detail;
  if (
    (items.length &&
      typeof items[0] != "string" &&
      !("title" in items[0]) &&
      ((detail = items[0].detail), items.shift()),
    typeof message != "string")
  )
    throw new TypeError("Expected a notification message");
  let actions = items.map((item) => {
      let title = typeof item == "string" ? item : "title" in item ? item.title : void 0;
      if (typeof title != "string") throw new TypeError("Expected a notification action title");
      return title;
    }),
    id = ++nextMessage,
    request = {
      command: messageContext.getStore()?.command,
      activating: !!messageContext.getStore()?.activating && !languageSession?.activated,
      id,
      severity,
      message,
      detail: typeof detail == "string" ? detail : void 0,
      actions,
      extension: commandLog.getStore() ?? current?.extensionId ?? "VS Code extension",
    };
  try {
    let selected = await new Promise((resolve5) => {
      (messageReplies.set(id, resolve5),
        languageSession
          ? languageSession.send({ method: "dotdir/showMessage", params: request })
          : send({ type: "show_message", request }));
    });
    return Number.isInteger(selected) ? items[selected] : void 0;
  } finally {
    messageReplies.delete(id);
  }
}
var progressLocations = Object.freeze({ SourceControl: 1, Window: 10, Notification: 15 }),
  progressTasks = new Map(),
  nextProgress = 0;
function sendProgress(request) {
  languageSession
    ? languageSession.send({ method: "dotdir/progress", params: request })
    : send({ type: "progress", request });
}
async function withProgress(options, task) {
  let id = ++nextProgress,
    source = new CancellationTokenSource(),
    context = messageContext.getStore(),
    repository =
      options.location === progressLocations.SourceControl &&
      repositoryProgress(commandLog.getStore(), id),
    notification = options.location === progressLocations.Notification;
  progressTasks.set(
    id,
    AsyncLocalStorage3.bind(() => source.cancel()),
  );
  let percent,
    message = "";
  try {
    return (
      repository
        ? repository(options.title || "Working\u2026")
        : sendProgress({
            kind: "begin",
            id,
            notification,
            cancellable: notification && options.cancellable === !0,
            title: options.title || commandLog.getStore() || "Extension task",
            command: context?.command,
            activating: !!context?.activating && !languageSession?.activated,
          }),
      await task(
        {
          report(step) {
            progressTasks.has(id) &&
              (typeof step.message == "string" && (message = step.message),
              typeof step.increment == "number" &&
                Number.isFinite(step.increment) &&
                (percent = Math.max(0, Math.min(100, (percent ?? 0) + step.increment))),
              repository
                ? repository(
                    [options.title, message, percent == null ? "" : `${percent}%`]
                      .filter(Boolean)
                      .join(" \xB7 "),
                  )
                : sendProgress({ kind: "report", id, message, percent }));
          },
        },
        source.token,
      )
    );
  } finally {
    (progressTasks.delete(id),
      source.dispose(),
      repository ? repository(void 0) : sendProgress({ kind: "end", id }));
  }
}
var nextChannel = 0,
  logLevels = Object.freeze(enumValues(["Off", "Trace", "Debug", "Info", "Warning", "Error"]));
function createOutputChannel(name, options) {
  let owner = commandLog.getStore() ?? current?.extensionId ?? "Extension",
    handle = ++nextChannel,
    disposed = !1;
  function emit(action, fields = {}) {
    disposed || windowEvent({ kind: "output", handle, action, ...fields });
  }
  emit("create", { name, owner });
  function append(text) {
    disposed ||
      !text ||
      (emit("append", { text }),
      commandLog.run(owner, () => console.error(`[${name}]`, text.trimEnd())));
  }
  let channel = {
    name,
    append,
    appendLine: (value) =>
      append(`${value}
`),
    clear: () => emit("replace", { text: "" }),
    replace: (text) => emit("replace", { text }),
    show(columnOrPreserveFocus, preserveFocus = !1) {
      emit("show", {
        preserveFocus:
          typeof columnOrPreserveFocus == "boolean" ? columnOrPreserveFocus : preserveFocus,
      });
    },
    hide: () => emit("hide"),
    dispose() {
      (emit("dispose"), (disposed = !0));
    },
  };
  if (typeof options == "object" && options.log) {
    let log =
      (level, severity) =>
      (...args) => {
        hostLevel !== logLevels.Off &&
          severity >= hostLevel &&
          channel.appendLine(`[${level}] ${formatLog(...args)}`);
      };
    return {
      ...channel,
      get logLevel() {
        return hostLevel;
      },
      onDidChangeLogLevel: logChanged.event,
      trace: log("trace", 1),
      debug: log("debug", 2),
      info: log("info", 3),
      warn: log("warn", 4),
      error: log("error", 5),
    };
  }
  return channel;
}
var TextDocument = class {
    constructor(snapshot) {
      ((this.encoding = snapshot.encoding ?? "utf8"),
        (this.fileName = snapshot.fileName ?? snapshot.uri?.fsPath ?? ""),
        (this.languageId = snapshot.languageId ?? "plaintext"),
        (this.uri = snapshot.uri ?? Uri.file(this.fileName)),
        (this.isUntitled = !1),
        (this.isDirty = !1),
        (this.isClosed = !1),
        this.update(snapshot.text, snapshot.version));
    }
    update(text, version) {
      ((this.version = version),
        (this.text = text),
        (this.eol =
          /\r?\n/.exec(this.text)?.[0] ===
          `\r
`
            ? 2
            : 1),
        (this.lines = this.text.split(/\r?\n/)),
        (this.offsets = [0]));
      for (let newline of this.text.matchAll(/\n/g)) this.offsets.push(newline.index + 1);
    }
    async save() {
      return !!(await managedSave(this.uri, !1, this));
    }
    get lineCount() {
      return this.lines.length;
    }
    validatePosition(position) {
      let line = Math.max(0, Math.min(this.lines.length - 1, position.line)),
        character =
          position.line < 0
            ? 0
            : position.line >= this.lines.length
              ? this.lines[line].length
              : Math.max(0, Math.min(this.lines[line].length, position.character));
      return new Position(line, character);
    }
    validateRange(range) {
      return new Range(this.validatePosition(range.start), this.validatePosition(range.end));
    }
    offsetAt(position) {
      return position.line >= this.lineCount
        ? this.text.length
        : this.offsets[position.line] +
            Math.min(position.character, this.lines[position.line].length);
    }
    positionAt(offset) {
      let bounded = Math.max(0, Math.min(offset, this.text.length)),
        low = 0,
        high = this.offsets.length;
      for (; low + 1 < high;) {
        let middle = (low + high) >>> 1;
        this.offsets[middle] <= bounded ? (low = middle) : (high = middle);
      }
      return new Position(low, Math.min(bounded - this.offsets[low], this.lines[low].length));
    }
    getText(range) {
      return range
        ? this.text.slice(this.offsetAt(range.start), this.offsetAt(range.end))
        : this.text;
    }
    getWordRangeAtPosition(position, pattern) {
      if (!pattern) {
        let sessions = languageSession
          ? [languageSession]
          : [...commandProviders.values()].map((p) => p.session);
        for (let session of sessions)
          for (let rule of session.editingRules)
            rule.language === this.languageId && rule.wordPattern && (pattern = rule.wordPattern);
      }
      pattern ??= /[\p{L}\p{N}_]+/u;
      let matches = new RegExp(pattern.source, `${pattern.flags.replace(/[gy]/g, "")}g`);
      for (let match of this.lineAt(position).text.matchAll(matches)) {
        if (!match[0].length || match.index > position.character) continue;
        let end = match.index + match[0].length;
        if (end >= position.character)
          return new Range(position.line, match.index, position.line, end);
      }
    }
    lineAt(line) {
      let number = typeof line == "number" ? line : line.line,
        text = this.lines[number];
      if (text === void 0) throw new RangeError("Invalid line number");
      return {
        lineNumber: number,
        text,
        range: new Range(number, 0, number, text.length),
        rangeIncludingLineBreak:
          number + 1 < this.lineCount
            ? new Range(number, 0, number + 1, 0)
            : new Range(number, 0, number, text.length),
        firstNonWhitespaceCharacterIndex: text.length - text.trimStart().length,
        isEmptyOrWhitespace: !text.trim(),
      };
    }
  },
  extensions = new Map(),
  registered = new Map(),
  contributed = new Map(),
  commandConfiguration = {},
  commandWorkspaceValues = {},
  commandFoldersChanged = new EventEmitter(),
  commandConfigurationChanged = new EventEmitter(),
  configurationReplies = new Map(),
  trustGranted = new EventEmitter(),
  folderOverride,
  pendingFolders,
  grants = [];
function projectRoot() {
  return languageSession ? languageSession.folders[0]?.uri.fsPath : workspaceDirectory;
}
function visibleFolders() {
  if (folderOverride) return folderOverride;
  if (languageSession) return languageSession.folders;
  let folder = commandWorkspace();
  return folder ? [folder] : [];
}
function containsPath(root, path) {
  let rel = relative4(root, path);
  return rel !== ".." && !rel.startsWith(`..${sep5}`) && !isAbsolute3(rel);
}
function containingFolder(uri) {
  if (uri.scheme === "file")
    return visibleFolders()
      .filter((f) => containsPath(f.uri.fsPath, uri.fsPath))
      .sort((a, b) => b.uri.fsPath.length - a.uri.fsPath.length)[0];
}
function fireFolderDiff(old, next) {
  let difference = (a, b) =>
      a.filter(
        (f) =>
          !b.some(
            (g) =>
              g.uri.toString() === f.uri.toString() && g.name === f.name && g.index === f.index,
          ),
      ),
    added = difference(next, old),
    removed = difference(old, next);
  (added.length || removed.length) && commandFoldersChanged.fire({ added, removed });
}
function receiveFolders(event) {
  if (event.root !== projectRoot()) return;
  if (event.kind === "grantTrust") {
    let settings = languageSession?.request ?? commandConfiguration;
    settings.isTrusted || ((settings.isTrusted = !0), trustGranted.fire(void 0));
    return;
  }
  grants = event.grants;
  let old = visibleFolders();
  ((folderOverride = event.folders?.map(({ path, name }, index) => ({
    uri: Uri.file(path),
    name,
    index,
  }))),
    fireFolderDiff(old, visibleFolders()));
}
function updateWorkspaceFolders(start, count, ...added) {
  let root = projectRoot(),
    old = visibleFolders();
  if (
    ((count ??= 0),
    !root ||
      pendingFolders ||
      !Number.isInteger(start) ||
      !Number.isInteger(count) ||
      start < 0 ||
      count < 0 ||
      start + count > old.length)
  )
    return !1;
  let next = old.slice();
  next.splice(start, count, ...added);
  let seen = new Set(),
    folders = [];
  try {
    for (let f of next) {
      if (f.uri.scheme !== "file" || !isAbsolute3(f.uri.fsPath)) return !1;
      let path = realpathSync(f.uri.fsPath),
        key = process.platform === "win32" ? path.toLowerCase() : path;
      if (
        seen.has(key) ||
        !statSync(path).isDirectory() ||
        (api.workspace.isTrusted && path !== root && !grants.some((g) => containsPath(g, path)))
      )
        return !1;
      (seen.add(key), folders.push({ path, name: f.name || basename5(path) || path }));
    }
  } catch {
    return !1;
  }
  if (
    folders.length === old.length &&
    folders.every((f, i) => f.path === old[i].uri.fsPath && f.name === old[i].name)
  )
    return !1;
  let token = (pendingFolders = {});
  return (
    windowRequest({
      kind: "document",
      action: "folders",
      root,
      folders,
      previous: folderOverride?.map((f) => ({ path: f.uri.fsPath, name: f.name })),
    }).then(
      (event) => {
        token === pendingFolders && ((pendingFolders = void 0), receiveFolders(event));
      },
      (error) => {
        (token === pendingFolders && (pendingFolders = void 0), console.error(error));
      },
    ),
    !0
  );
}
function setCommandWorkspace(root, values) {
  let directory = root ?? void 0,
    previous = commandWorkspaceValues,
    oldFolders = visibleFolders(),
    changedRoot = workspaceDirectory !== directory;
  if (
    (changedRoot && ((folderOverride = void 0), (pendingFolders = void 0), (grants = [])),
    (workspaceDirectory = directory),
    changedRoot)
  )
    for (let provider of decorationProviders.values()) provider.register();
  (publishCommandCatalog(),
    (commandWorkspaceValues = values),
    fireFolderDiff(oldFolders, visibleFolders()),
    changedWorkspaceSettings(
      previous,
      values,
      commandConfigurationChanged,
      commandConfiguration.configuration,
      commandConfiguration.overrides,
      commandConfiguration.restrictedConfigurations,
    ));
}
async function updateCommandConfiguration(directory, key, value, target, language) {
  let { global, update } = configurationUpdate(key, value, target, language);
  if (!global && !directory) throw new Error("No local workspace folder");
  if (
    global &&
    !commandConfiguration.isTrusted &&
    commandConfiguration.restrictedConfigurations?.some(
      (id2) => id2 === key || key.startsWith(`${id2}.`) || id2.startsWith(`${key}.`),
    )
  )
    throw new Error("This setting requires a trusted workspace");
  let id = ++nextEdit,
    reply = new Promise((resolve5) => configurationReplies.set(id, resolve5));
  send({
    type: global ? "update_user_configuration" : "update_configuration",
    id,
    directory,
    update,
  });
  let result = await reply;
  if (result.error) throw new Error(result.error);
  !global && directory === workspaceDirectory && setCommandWorkspace(directory, result.values);
}
var registryChanged = new EventEmitter(),
  registry,
  registryKey;
function matchingPackage(entry) {
  let local = extensions.get(entry.id);
  return local &&
    local.request.root === entry.extensionPath &&
    local.metadata.packageJSON.version === entry.packageJSON.version
    ? local
    : void 0;
}
function extensionMetadata(id) {
  if (((id = id.toLowerCase()), !registry)) return extensions.get(id)?.metadata ?? gitFallback(id);
  let entry = registry.get(id);
  return entry ? (matchingPackage(entry)?.metadata ?? entry) : gitFallback(id);
}
async function activateOptionalPackage(entry) {
  if (!entry.packageJSON.main) return;
  if (!languageSession) throw Error(`${entry.id} is outside this extension host`);
  let packages = await windowRequest({
    kind: "optionalPackage",
    extension: entry.id,
    node: process.versions.node,
  });
  if (registry?.get(entry.id) !== entry) throw Error(`${entry.id} changed during activation`);
  for (let pkg of packages) {
    let visible = registry?.get(pkg.extension);
    if (
      !visible ||
      visible.extensionPath !== pkg.root ||
      !pkg.localization.packageJson ||
      typeof pkg.localization.packageJson != "object" ||
      !("version" in pkg.localization.packageJson) ||
      visible.packageJSON.version !== pkg.localization.packageJson.version ||
      (extensions.has(pkg.extension) && !matchingPackage(visible))
    )
      throw Error(`${pkg.extension} changed during activation`);
  }
  for (let pkg of packages) {
    if (extensions.has(pkg.extension)) continue;
    let [installed] = installPackages([pkg]);
    ((installed.optional = !0),
      (installed.context = languageSession.context({ ...languageSession.request, ...pkg })));
  }
  return (
    publishCommandCatalog(),
    activatePackage(extensions.get(entry.id), extensions.get(commandLog.getStore() ?? ""))
  );
}
function updateRegistry({ entries, retiring }) {
  let key = JSON.stringify(entries);
  if (key === registryKey) return;
  let notify = registry !== void 0 || retiring;
  ((registryKey = key),
    (registry = new Map(
      entries.map(({ id, root, packageJSON }) => {
        let entry = {
          id,
          packageJSON,
          extensionPath: root,
          extensionUri: Uri.file(root),
          extensionKind: 2,
          get isActive() {
            return registry?.get(id) === entry && !!matchingPackage(entry)?.active;
          },
          get exports() {
            return this.isActive ? matchingPackage(entry)?.exports : void 0;
          },
          activate: () => activateOptionalPackage(entry),
        };
        return [id, entry];
      }),
    )),
    notify && registryChanged.fire(void 0),
    [...extensions.values()].some((r) => r.metadata.packageJSON.contributes?.terminal?.profiles) &&
      publishTerminalProviders());
}
function installPackages(packages) {
  return packages.map((request) => {
    let id = request.extension,
      manifest = request.localization.packageJson;
    if (!manifest || typeof manifest != "object" || Array.isArray(manifest))
      throw TypeError(`Invalid extension manifest: ${id}`);
    let record = {
      request,
      active: !1,
      waiting: new Set(),
      apiUrl: pathToFileURL(resolve4(request.root, ".dotdir-vscode-api.cjs")).href,
      rootUrl: pathToFileURL(request.root + sep5).href,
      metadata: {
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
        activate: () => activatePackage(record, extensions.get(commandLog.getStore() ?? "")),
      },
    };
    extensions.set(id, record);
    let scoped =
        (callback) =>
        (...args) =>
          commandLog.run(id, () => callback(...args)),
      language = request.localization;
    apiModules.set(record.apiUrl, {
      ...api,
      chat: { createChatParticipant: scoped(createParticipant) },
      lm: Object.assign(Object.create(languageModels), {
        registerLanguageModelChatProvider: scoped(registerModel),
        registerTool: scoped(registerTool),
        registerMcpServerDefinitionProvider: scoped(registerDefinitions),
      }),
      authentication: extensionAuthentication(id),
      scm: Object.create(scm, { createSourceControl: { value: scoped(createSourceControl) } }),
      window: Object.assign(
        Object.defineProperties({}, Object.getOwnPropertyDescriptors(api.window)),
        {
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
          showErrorMessage: scoped(api.window.showErrorMessage),
        },
      ),
      languages: Object.assign(Object.create(api.languages), {
        createLanguageStatusItem: scoped(createLanguageStatusItem),
      }),
      commands: {
        ...api.commands,
        registerCommand: scoped(api.commands.registerCommand),
        registerTextEditorCommand: scoped(api.commands.registerTextEditorCommand),
        executeCommand: scoped(api.commands.executeCommand),
      },
      l10n: {
        t: scoped(translate),
        get bundle() {
          return language?.bundle?.messages;
        },
        get uri() {
          return language?.bundle?.path && Uri.file(language.bundle.path);
        },
      },
    });
    for (let command of record.metadata.packageJSON.contributes?.commands ?? [])
      contributed.has(command.command) || contributed.set(command.command, record);
    for (let event of record.metadata.packageJSON.activationEvents ?? [])
      event.startsWith("onCommand:") &&
        !contributed.has(event.slice(10)) &&
        contributed.set(event.slice(10), record);
    return record;
  });
}
function waitsFor(record, target, visited = new Set()) {
  return record === target
    ? !0
    : visited.has(record)
      ? !1
      : (visited.add(record), [...record.waiting].some((next) => waitsFor(next, target, visited)));
}
function registerOwnedProvider(registry2, key, provider, label) {
  if (registry2.has(key)) throw Error(`${label} already registered for ${key}`);
  let entry = { owner: commandLog.getStore(), provider };
  return (
    registry2.set(key, entry),
    new Disposable(() => {
      registry2.get(key) === entry && registry2.delete(key);
    })
  );
}
async function activatePackage(record, caller) {
  if (!record) throw Error("Extension is unavailable in this host");
  if (record.active) return record.exports;
  if (caller?.activating && waitsFor(record, caller))
    throw new Error(
      `Circular extension activation: ${caller.metadata.id} \u2192 ${record.metadata.id}`,
    );
  caller?.activating && caller.waiting.add(record);
  try {
    return (
      (record.activating ??= Promise.resolve()
        .then(() =>
          commandLog.run(record.metadata.id, async () => {
            currentThemeName === void 0 &&
              (await Promise.race([
                initialWindow,
                new Promise((resolve5) => setTimeout(resolve5, 500)),
              ]));
            for (let id of record.metadata.packageJSON.extensionDependencies ?? []) {
              let dependency = extensions.get(id.toLowerCase()),
                fallback = !dependency && gitFallback(id.toLowerCase());
              if (fallback) {
                await fallback.activate();
                continue;
              }
              if (!dependency)
                throw new Error(
                  `${record.metadata.id} requires an enabled extension in this host: ${id}`,
                );
              await activatePackage(dependency, record);
            }
            try {
              let loaded = await loadExtension(record);
              ((record.exports = loaded.exports),
                (record.deactivate = loaded.deactivate),
                (record.active = !0));
            } catch (error) {
              for (let [id, entry] of registered) entry.owner === record && registered.delete(id);
              for (let provider of decorationProviders.values())
                provider.owner === record.metadata.id && provider.registration.dispose();
              dropCommandFiles(record.metadata.id);
              for (let entry of commandProviders.values())
                entry.owner === record.metadata.id && entry.dispose();
              for (let registry2 of [commandContentProviders, webviewSerializers, uriHandlers])
                for (let [key, entry] of registry2)
                  entry.owner === record.metadata.id && registry2.delete(key);
              throw (publishCommandCatalog(), error);
            }
            return record.exports;
          }),
        )
        .finally(() => {
          record.activating = void 0;
        })),
      await record.activating
    );
  } finally {
    caller?.waiting.delete(record);
  }
}
var workspaceDirectory;
function commandWorkspace() {
  let path = workspaceDirectory;
  return path ? { uri: Uri.file(path), name: basename5(path) || path, index: 0 } : void 0;
}
var current,
  nextEdit = 0;
function editorState(snapshot) {
  return {
    document: new TextDocument(snapshot),
    selection: new Selection(
      new Position(snapshot.anchor.line, snapshot.anchor.character),
      new Position(snapshot.active.line, snapshot.active.character),
    ),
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
  },
  willSave = new EventEmitter(),
  saveListenerFailures = new WeakMap();
function onWillSave(listener, receiver, subscriptions) {
  let publish = () => {
      languageSession
        ? languageSession.publishEditorProviders()
        : send({ type: "save_listeners", active: willSave.listeners.size > 0 });
    },
    entry = willSave.event(listener, receiver);
  publish();
  let disposable = new Disposable(() => {
    (entry.dispose(), publish());
  });
  return (subscriptions?.push(disposable), disposable);
}
async function collectSaveEdits(source) {
  if (!source || !willSave.listeners.size) return [];
  let document = source,
    batches = [],
    deadline = performance.now() + 1500;
  for (let listener of Array.from(willSave.listeners)) {
    if ((saveListenerFailures.get(listener) ?? 0) >= 3 || !willSave.listeners.has(listener))
      continue;
    let remaining = deadline - performance.now();
    if (remaining <= 0) break;
    let accepting = !0,
      pending = [],
      timer;
    try {
      let version = document.version;
      try {
        let returned = listener({
          document,
          reason: api.TextDocumentSaveReason.Manual,
          waitUntil(value) {
            if (!accepting)
              throw new Error("waitUntil must be called during onWillSaveTextDocument dispatch");
            let promise = Promise.resolve(value);
            (promise.catch(() => {}), pending.push(promise));
          },
        });
        Promise.resolve(returned).catch((error) => console.error(error));
      } finally {
        accepting = !1;
      }
      let results = await Promise.race([
        Promise.all(pending),
        new Promise((_, reject) => {
          timer = setTimeout(() => reject(new Error("Save listener timed out")), remaining);
        }),
      ]);
      if (document.version !== version) return [];
      let edits = results.filter(Array.isArray).flat();
      if (!edits.length) continue;
      let offset = (position) => {
          if (
            !Number.isInteger(position?.line) ||
            !Number.isInteger(position.character) ||
            position.line < 0 ||
            position.line >= document.lineCount ||
            position.character < 0 ||
            position.character > document.lines[position.line].length
          )
            throw new Error("Invalid save edit position");
          return document.offsetAt(position);
        },
        sorted = edits
          .map(({ range, newText }) => ({
            start: offset(range.start),
            end: offset(range.end),
            newText,
            range,
          }))
          .sort((a, b) => a.start - b.start || a.end - b.end),
        end = 0,
        pieces = [];
      for (let edit of sorted) {
        if (typeof edit.newText != "string" || edit.start < end || edit.end < edit.start)
          throw new Error("Invalid or overlapping save edits");
        (pieces.push(document.text.slice(end, edit.start), edit.newText), (end = edit.end));
      }
      (pieces.push(document.text.slice(end)),
        batches.push(sorted.map(({ range, newText }) => ({ range, newText }))),
        (document = new TextDocument({ ...document, text: pieces.join(""), version: version + 1 })),
        (document.isDirty = !0));
    } catch (error) {
      (saveListenerFailures.set(listener, (saveListenerFailures.get(listener) ?? 0) + 1),
        console.error("onWillSaveTextDocument:", error));
    } finally {
      clearTimeout(timer);
    }
  }
  return batches;
}
var WorkspaceEdit = class {
  documents = new Map();
  operations = [];
  get size() {
    return this.documents.size;
  }
  has(uri) {
    return this.documents.has(uri.toString());
  }
  get(uri) {
    return (this.documents.get(uri.toString())?.[1] ?? []).map((entry) =>
      Array.isArray(entry) ? entry[0] : entry,
    );
  }
  set(uri, edits) {
    let key = uri.toString();
    if (edits == null) {
      this.documents.delete(key);
      for (let operation of this.operations) operation.text?.delete(key);
    } else if (edits.length) {
      this.has(uri) || this.documents.set(key, [uri, []]);
      let group = this.operations.at(-1)?.text;
      (group || this.operations.push({ text: (group = new Map()) }),
        group.has(key) || group.set(key, [uri, []]));
      for (let entry of edits)
        entry && (this.documents.get(key)[1].push(entry), group.get(key)[1].push(entry));
    }
  }
  entries() {
    return [...this.documents.values()].map(([uri]) => [uri, this.get(uri)]);
  }
  replace(uri, range, text, metadata) {
    let edit = TextEdit.replace(range, text);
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
    versions: new Map([...documents].map(([uri, doc]) => [uri, doc.version])),
  };
}
async function applyBackgroundText(edit, baseline) {
  if (!edit.operations?.every((op) => op.text)) return !1;
  let documents = knownTextDocuments(languageSession?.documents.values() ?? []),
    docs = new Map(documents.map((d) => [d.uri.toString(), d])),
    files = await workspaceFiles(edit, docs, baseline ?? workspaceBaseline(docs));
  return !files.length || windowRequest({ kind: "document", action: "workspaceText", files });
}
async function workspaceFiles(edit, documents, baseline) {
  let files = [],
    history = [];
  function projected(key) {
    for (let i = history.length - 1; i >= 0; i--) {
      let step = history[i];
      if (step.newUri && (key === step.newUri || key.startsWith(`${step.newUri}/`)))
        key = step.uri + key.slice(step.newUri.length);
      else if (key === step.uri || key.startsWith(`${step.uri}/`))
        return key === step.uri && step.bytes !== void 0 ? { bytes: step.bytes } : void 0;
    }
    return { uri: Uri.parse(key) };
  }
  async function exists(key) {
    let file2 = projected(key);
    if (!file2?.uri) return !!file2;
    try {
      return (await lstat2(file2.uri.fsPath), !0);
    } catch (error) {
      if (error instanceof Error && "code" in error && error.code === "ENOENT") return !1;
      throw error;
    }
  }
  for (let op of edit.operations) {
    if (!op.text) {
      if (op.metadata?.needsConfirmation)
        throw new Error("This file operation requires confirmation");
      if (op.uri.scheme !== "file" || (op.newUri && op.newUri.scheme !== "file"))
        throw new Error("File operations require local files");
      let { contents, ...options } = op.options ?? {},
        bytes = contents && "data" in contents ? await contents.data() : contents;
      files.push({
        kind: op.kind,
        uri: op.uri.toString(),
        newUri: op.newUri?.toString(),
        options,
        contents: bytes && Buffer.from(bytes).toString("base64"),
      });
      let uri = op.uri.toString(),
        newUri = op.newUri?.toString();
      if (options.ignoreIfExists && !options.overwrite && (await exists(newUri ?? uri))) continue;
      newUri !== uri &&
        history.push({
          uri,
          newUri,
          bytes: op.kind === "create" ? Buffer.from(bytes ?? []) : void 0,
        });
      continue;
    }
    for (let [uri, entries] of op.text.values()) {
      if (uri.scheme !== "file") throw new Error("Workspace edits require local files");
      let key = uri.toString(),
        edits = entries.map((entry) => {
          let [item, metadata] = Array.isArray(entry) ? entry : [entry];
          if (
            metadata?.needsConfirmation ||
            !item?.range ||
            (typeof item.newText != "string" && typeof item.snippet?.value != "string")
          )
            throw new Error(`Unsupported workspace edit in ${uri.fsPath}`);
          return { range: item.range, newText: item.newText, snippet: item.snippet?.value };
        });
      if (!edits.length) continue;
      let file2 = projected(key);
      if (!file2) throw new Error(`Workspace edit target no longer exists: ${key}`);
      let original = file2.uri?.toString(),
        open = original === void 0 ? void 0 : documents.get(original);
      if (open?.version !== (original === void 0 ? void 0 : baseline.versions.get(original)))
        throw new Error(`Document changed: ${original}`);
      let source = file2.bytes ?? open?.getText() ?? (await readFile2(file2.uri.fsPath));
      if (file2.uri && !open) {
        let info = await stat2(file2.uri.fsPath);
        if (Math.max(info.mtimeMs, info.ctimeMs) > baseline.started)
          throw new Error(`File changed: ${file2.uri.fsPath}`);
      }
      if (edits.some((e) => e.snippet !== void 0)) {
        let doc = new TextDocument({ uri, text: source.toString(), version: 1 });
        for (let [i, e] of edits.entries())
          e.snippet !== void 0 &&
            ((e.newText = await windowRequest({
              kind: "document",
              action: "expandSnippet",
              source: e.snippet,
              vars: snippetVariables(doc, e.range, i),
            })),
            delete e.snippet);
      }
      if (
        (files.push({
          uri: key,
          digest: [...createHash3("sha256").update(source).digest()],
          edits,
        }),
        edit.operations.length > 1)
      ) {
        let doc = new TextDocument({ uri, text: source.toString(), version: 1 }),
          result = doc.text,
          offsets = edits.map((e) => ({
            start: doc.offsetAt(e.range.start),
            end: doc.offsetAt(e.range.end),
            text: e.newText,
          }));
        for (let e of offsets.sort((a, b) => a.start - b.start || a.end - b.end).reverse())
          result = result.slice(0, e.start) + e.text + result.slice(e.end);
        history.push({ uri: key, bytes: Buffer.from(result) });
      }
    }
  }
  return files;
}
function collectEditorEdits(document, callback) {
  let edits = [],
    add = (range, text) => {
      if (typeof text != "string") throw new TypeError("Expected replacement text");
      let eol =
        document.eol === 2
          ? `\r
`
          : `
`;
      edits.push({ start: range.start, end: range.end, text: text.replace(/\r?\n/g, eol) });
    };
  return (
    callback({
      replace(range, text) {
        add("line" in range ? new Range(range, range) : range, text);
      },
      insert(position, text) {
        add(new Range(position, position), text);
      },
      delete(range) {
        add(range, "");
      },
    }),
    edits
  );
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
      if (current !== job) return !1;
      let edits = collectEditorEdits(this.document, callback);
      if (!edits.length) return !0;
      let serial = ++nextEdit,
        applied = new Promise((done) => job.edits.set(serial, done)).then((updated) =>
          updated ? (Object.assign(this, editorState(updated)), !0) : !1,
        );
      return (
        job.transactions.push(applied),
        send({ type: "edit", id: job.id, serial, version: this.document.version, edits }),
        applied
      );
    },
  };
}
var unsupportedRegistration = () => new Disposable(() => {}),
  uriHandlers = new Map();
async function deliverCallback(extension, raw, cold = !1) {
  try {
    let uri = Uri.parse(raw);
    if (uri.scheme !== "dotdir" || uri.authority.toLowerCase() !== extension) return !1;
    if (cold && !uriHandlers.has(extension)) {
      let record = extensions.get(extension);
      if (!record) return !1;
      await activatePackage(record);
    }
    let entry = uriHandlers.get(extension);
    return entry
      ? (await commandLog.run(entry.owner, () => entry.provider.handleUri(uri)), !0)
      : !1;
  } catch {
    return (console.warn("Extension URI delivery failed"), !1);
  }
}
function isRecordArgument(value) {
  return !!value && typeof value == "object" && !Array.isArray(value);
}
function showOptions(value) {
  if (value != null) {
    if (typeof value == "number" || isRecordArgument(value)) return value;
    throw TypeError("Expected editor options or a view column");
  }
}
function commandPosition(value) {
  if (value instanceof Position) return value;
  if (
    isRecordArgument(value) &&
    typeof value.line == "number" &&
    typeof value.character == "number"
  )
    return new Position(value.line, value.character);
  throw TypeError("Expected a document position");
}
function commandUri(value) {
  if (value instanceof Uri) return value;
  if (isRecordArgument(value) && typeof value.scheme == "string")
    return Uri.parse(value.toString());
  throw TypeError("Expected a URI");
}
async function commandHoverResults(uri, position) {
  let document = await managedOpenTextDocument(uri),
    source = new CancellationTokenSource();
  try {
    let results = [];
    for (let { kind, selector, provider, owner } of commandProviders.values()) {
      if (kind !== "Hover" || !documentScore(selector, document)) continue;
      let hover = await commandLog.run(owner, () =>
        provider.provideHover(document, position, source.token),
      );
      hover && results.push(hover);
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
    100: "Complete",
  }),
  identityProviders = new Map(),
  identityListeners = new Set();
function registerIdentity(scheme, provider) {
  let key = scheme.toLowerCase();
  if (identityProviders.has(key))
    throw new Error(`Identity provider already registered for ${key}`);
  let registration = { provider };
  return (
    identityProviders.set(key, registration),
    new Disposable(() => {
      identityProviders.get(key) === registration && identityProviders.delete(key);
    })
  );
}
function beforeIdentity(listener, receiver, subscriptions) {
  let invoke = (event) => listener.call(receiver, event);
  identityListeners.add(invoke);
  let disposable = new Disposable(() => identityListeners.delete(invoke));
  return (subscriptions?.push(disposable), disposable);
}
async function requestIdentity(resource, previous, token = new CancellationTokenSource().token) {
  let folder = resource
    ? api.workspace.getWorkspaceFolder("uri" in resource ? resource.uri : resource)
    : api.workspace.workspaceFolders?.[0];
  if (!folder) return;
  let key = folder.uri.scheme.toLowerCase(),
    registration = identityProviders.get(key);
  if (!registration) return;
  let current2 = () => {
    if (token.isCancellationRequested || identityProviders.get(key) !== registration)
      throw new api.CancellationError();
  };
  current2();
  let subscription,
    cancelled = new Promise((_, reject) => {
      subscription = token.onCancellationRequested(() => reject(new api.CancellationError()));
    }),
    run2 = async () => {
      for (let listener of Array.from(identityListeners)) {
        current2();
        let pending = [],
          open = !0;
        try {
          listener({
            workspaceFolder: folder,
            token,
            waitUntil(value) {
              if (!open) throw new Error("Call waitUntil during event delivery");
              pending.push(Promise.resolve(value));
            },
          });
        } finally {
          ((open = !1), await Promise.all(pending));
        }
      }
      current2();
      let provider = registration.provider,
        identity2 = await provider.provideEditSessionIdentity(folder, token);
      if ((current2(), identity2 == null || previous === void 0)) return identity2 ?? void 0;
      if (previous === identity2) return EditSessionIdentityMatch.Complete;
      let match = await provider.provideEditSessionIdentityMatch(previous, identity2, token);
      return (current2(), match ?? EditSessionIdentityMatch.None);
    };
  try {
    return await Promise.race([cancelled, run2()]);
  } finally {
    subscription?.dispose();
  }
}
var inactiveEvent = () => new Disposable(() => {}),
  identity = JSON.parse(process.env.DOTDIR_HOST_IDENTITY || "{}");
delete process.env.DOTDIR_HOST_IDENTITY;
var shellChanged = new EventEmitter(),
  logChanged = new EventEmitter(),
  defaultShell = process.env.SHELL ?? (process.platform === "win32" ? "powershell.exe" : "/bin/sh"),
  hostShell = defaultShell,
  hostLevel = logLevels.Info;
function updateEnvironment(values = {}) {
  let shell = (typeof values["dotdir.shell"] == "string" && values["dotdir.shell"]) || defaultShell,
    level = ["off", "trace", "debug", "info", "warning", "error"].indexOf(
      String(values["dotdir.extensionLogLevel"]),
    ),
    next = level < 0 ? logLevels.Info : level,
    shellDiff = shell !== hostShell,
    levelDiff = next !== hostLevel;
  ((hostShell = shell),
    (hostLevel = next),
    shellDiff && shellChanged.fire(void 0),
    levelDiff && logChanged.fire(next));
}
var marketplaceCommands = new Map([
    ["workbench.extensions.installExtension", "install"],
    ["workbench.extensions.search", "search"],
    ["extension.open", "open"],
  ]),
  {
    webviewPanels,
    webviewSerializers,
    restorePanel,
    createWebviewPanel,
    registerWebviewPanelSerializer,
    registerWebviewViewProvider,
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
    quickIcon,
  }),
  api = {
    ConfigurationTarget: { Global: 1, Workspace: 2, WorkspaceFolder: 3 },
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
      startDebugging: async () => !1,
    },
    lm: languageModels,
    version: vscode_version_default.trim(),
    DecorationRangeBehavior: enumValues(["OpenOpen", "ClosedClosed", "OpenClosed", "ClosedOpen"]),
    CancellationError: class extends Error {
      constructor() {
        (super("Canceled"), (this.name = "Canceled"));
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
    LinkedEditingRanges: class {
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
    CallHierarchyItem: class extends HierarchyItem {},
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
    TypeHierarchyItem: class extends HierarchyItem {},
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
      registerWorkspaceSymbolProvider: (provider) =>
        commandProvider("WorkspaceSymbol")("*", provider),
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
      onDidChangeDiagnostics: diagnosticChanges.event,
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
    ThemeColor: class {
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
        return [...new Set([...(registry ?? extensions).keys(), "vscode.git", "vscode.git-base"])]
          .map(extensionMetadata)
          .filter(Boolean);
      },
      getExtension(id) {
        return extensionMetadata(id);
      },
      onDidChange: registryChanged.event,
    },
    Position,
    Range,
    Selection,
    TextEdit,
    WorkspaceEdit,
    EndOfLine: Object.freeze({ LF: 1, CRLF: 2 }),
    env: {
      appRoot: resolve4(process.env.DOTDIR_WEBVIEW_EXE ?? process.execPath, ".."),
      isAppPortable: !1,
      remoteName: void 0,
      sessionId: identity.sessionId ?? panelUUID(),
      machineId: identity.machineId ?? panelUUID(),
      isNewAppInstall: identity.isNewAppInstall === !0,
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
      isTelemetryEnabled: !1,
      onDidChangeTelemetryEnabled: inactiveEvent,
      createTelemetryLogger: () => ({
        isUsageEnabled: !1,
        isErrorsEnabled: !1,
        onDidChangeEnableStates: inactiveEvent,
        logUsage() {},
        logError() {},
        dispose() {},
      }),
      get language() {
        return localization()?.locale ?? "en";
      },
      clipboard: {
        readText: () => windowRequest({ kind: "document", action: "readClipboard" }),
        async writeText(value) {
          if (typeof value != "string") throw new TypeError("Expected clipboard text");
          await windowRequest({ kind: "document", action: "writeClipboard", value });
        },
      },
      async openExternal(uri) {
        return ["http", "https", "mailto"].includes(uri.scheme)
          ? windowRequest({ kind: "document", action: "openExternal", value: uri.toString() })
          : !1;
      },
      async asExternalUri(uri) {
        if (uri.scheme === "dotdir") {
          let url = new URL(uri.toString());
          if (!url.host || url.username || url.password || url.port)
            throw Error("Invalid callback authority");
          if (!url.searchParams.has("_dotdirRoute")) {
            let route = await windowRequest({
              kind: "document",
              action: "callbackRoute",
              extension: url.host.toLowerCase(),
            });
            url.search += `${url.search ? "&" : ""}_dotdirRoute=${route}`;
          }
          return Uri.parse(url.href);
        }
        if (["http", "https", "mailto", "file"].includes(uri.scheme)) return uri;
        throw new Error(`Cannot forward URI scheme ${uri.scheme}`);
      },
    },
    l10n: {
      t: translate,
      get bundle() {
        return localization()?.bundle?.messages;
      },
      get uri() {
        let path = localization()?.bundle?.path;
        return path && Uri.file(path);
      },
    },
    ViewColumn: {
      Active: -1,
      Beside: -2,
      One: 1,
      Two: 2,
      Three: 3,
      Four: 4,
      Five: 5,
      Six: 6,
      Seven: 7,
      Eight: 8,
      Nine: 9,
    },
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
        let folders = api.workspace.workspaceFolders ?? [];
        if (!folders.length || token?.isCancellationRequested) return;
        let single = { ...options, canPickMany: !1 };
        return (
          await showQuickPick(
            folders.map((folder) => ({
              label: folder.name,
              description: folder.uri.fsPath,
              folder,
            })),
            single,
            token,
          )
        )?.folder;
      },
      showOpenDialog: (options) => pickPaths(!1, options),
      showSaveDialog: (options) => pickPaths(!0, options),
      showTextDocument: managedShowTextDocument,
      createTextEditorDecorationType,
      createStatusBarItem,
      setStatusBarMessage,
      createOutputChannel,
      createWebviewPanel,
      registerWebviewPanelSerializer,
      registerWebviewViewProvider,
      registerFileDecorationProvider,
      registerUriHandler: (handler) =>
        registerOwnedProvider(uriHandlers, commandLog.getStore(), handler, "URI handler"),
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
        let requested = current?.editor;
        return requested &&
          requested.document.uri.toString() !== liveEditors?.active?.document.uri.toString()
          ? requested
          : (liveEditors?.active ?? requested);
      },
    },
    workspace: {
      get textDocuments() {
        return knownTextDocuments(current?.editor ? [current.editor.document] : []);
      },
      registerEditSessionIdentityProvider: registerIdentity,
      onWillCreateEditSessionIdentity: beforeIdentity,
      registerTimelineProvider: (id, label, schemes, p) => registerTimeline(id, label, schemes, p),
      registerWorkspaceTimelineProvider: (id, label, p) => registerTimeline(id, label, [], p),
      encode: (content, options) => transcode(!0, content, options),
      decode: (content, options) => transcode(!1, content, options),
      registerTextDocumentContentProvider,
      openTextDocument: managedOpenTextDocument,
      save: (uri) => managedSave(uri),
      saveAs: (uri) => managedSave(uri, !0),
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
        return (languageSession?.request ?? commandConfiguration).isTrusted === !0;
      },
      onDidGrantWorkspaceTrust: trustGranted.event,
      ...commandFileEvents(),
      onDidChangeWorkspaceFolders: commandFoldersChanged.event,
      updateWorkspaceFolders,
      get workspaceFolders() {
        let folders = visibleFolders();
        return folders.length ? folders.slice() : void 0;
      },
      get rootPath() {
        return visibleFolders()[0]?.uri.fsPath;
      },
      get name() {
        let folders = visibleFolders();
        return folders.length > 1 ? "Untitled (Workspace)" : folders[0]?.name;
      },
      workspaceFile: void 0,
      asRelativePath(pathOrUri, includeWorkspaceFolder = visibleFolders().length > 1) {
        let uri = typeof pathOrUri == "string" ? Uri.file(pathOrUri) : pathOrUri,
          folder = api.workspace.getWorkspaceFolder(uri);
        if (!folder) return typeof pathOrUri == "string" ? pathOrUri : uri.fsPath;
        let path = relative4(folder.uri.fsPath, uri.fsPath).split(sep5).join("/");
        return includeWorkspaceFolder ? posix4.join(folder.name, path) : path;
      },
      getWorkspaceFolder: containingFolder,
      applyEdit(edit) {
        let job = current;
        if (
          !job?.editor &&
          edit.operations?.every((op) => op.text) &&
          ![...customViews.values()].some((v) => v.doc.text && edit.has(v.doc.uri))
        )
          return applyBackgroundText(edit).catch((error) => (console.error(error), !1));
        if (
          !job?.editor ||
          (customViews.size &&
            edit.size === 1 &&
            [...customViews.values()].some((v) => v.doc.text && edit.has(v.doc.uri)))
        )
          return applyCustomText(edit);
        let editor = job.editor,
          document = editor.document,
          version = document.version,
          docs = new Map([[document.uri.toString(), document]]),
          transaction = (async () => {
            let baseline = workspaceBaseline(docs);
            baseline.started = job.started;
            let files = await workspaceFiles(edit, docs, baseline);
            if (!files.length) return !0;
            let serial = ++nextEdit,
              ack = new Promise((done) => job.edits.set(serial, done));
            send({ type: "workspace_edit", id: job.id, serial, version, files });
            let updated = await ack;
            return updated ? (Object.assign(editor, editorState(updated)), !0) : !1;
          })().catch((error) => (console.error(error), !1));
        return (job.transactions.push(transaction), transaction);
      },
      onDidChangeConfiguration: commandConfigurationChanged.event,
      getConfiguration(section, scope) {
        let document = current?.editor?.document,
          uri = scope && "uri" in scope ? scope.uri : scope,
          language =
            (scope && "languageId" in scope ? scope.languageId : void 0) ??
            (uri && uri.toString() === document?.uri?.toString() ? document.languageId : void 0);
        return getConfiguration(
          section,
          commandConfiguration.configuration,
          commandConfiguration.overrides,
          commandWorkspaceValues,
          language,
          updateCommandConfiguration.bind(null, workspaceDirectory),
          commandConfiguration.restrictedConfigurations,
        );
      },
    },
    commands: {
      registerCommand(id, callback, thisArg) {
        let owner = extensions.get(commandLog.getStore() ?? current?.extensionId ?? "");
        if (!owner || registered.has(id) || typeof callback != "function")
          throw new Error(`Cannot register command ${id}`);
        let entry = { owner, callback: callback.bind(thisArg) };
        return (
          registered.set(id, entry),
          publishCommandCatalog(),
          languageSession?.publishCommands(),
          {
            dispose() {
              registered.get(id) === entry &&
                (registered.delete(id),
                publishCommandCatalog(),
                languageSession?.publishCommands());
            },
          }
        );
      },
      registerDiffInformationCommand(id, callback, thisArg) {
        return api.commands.registerCommand(id, async (...args) => {
          let editor = liveEditors?.active,
            current2 = () =>
              editor && liveEditors?.active === editor ? editor.diffInformation?.[0] : void 0,
            pending = () => {
              let info2 = current2();
              return info2 && (info2.isStale || info2.documentVersion !== editor?.document.version);
            };
          pending() &&
            (await new Promise((resolve5) => {
              let finish = () => {
                  (clearTimeout(timer), diff.dispose(), active.dispose(), resolve5());
                },
                check = () => {
                  pending() || finish();
                },
                diff = editorEvents.diff.event(check),
                active = editorEvents.active.event(check),
                timer = setTimeout(finish, 5e3);
            }));
          let info = current2();
          if (!(!info || pending()))
            return callback.call(thisArg, legacyChanges(info.changes), ...args);
        });
      },
      registerTextEditorCommand(id, callback, thisArg) {
        return api.commands.registerCommand(id, async (...args) => {
          let editor = api.window.activeTextEditor;
          if (!editor) return;
          let result,
            applied = editor.edit((builder) => {
              result = callback.call(thisArg, editor, builder, ...args);
            }),
            [ok, value] = await Promise.all([applied, result]);
          if (!ok) throw new Error(`Editor changed before applying ${id}`);
          return value;
        });
      },
      async getCommands(filterInternal = !1) {
        let builtins = [
          ...marketplaceCommands.keys(),
          ...gitCommands.filter(nativeGitCommand),
          "setContext",
          "vscode.diff",
          "vscode.open",
          "workbench.action.openWalkthrough",
          ...Object.keys(providerCommands),
        ];
        return (
          languageSession &&
            builtins.push("editor.action.sourceAction", "editor.action.goToLocations"),
          [
            ...new Set([
              ...contributed.keys(),
              ...registered.keys(),
              ...remoteCommands,
              ...builtins,
            ]),
          ].filter((id) => !filterInternal || !id.startsWith("_"))
        );
      },
      async executeCommand(id, ...args) {
        if (marketplaceCommands.has(id)) {
          let action = marketplaceCommands.get(id),
            query = args[0] ?? "";
          if (typeof query != "string" || (action !== "search" && !/^[\w-]+\.[\w-]+$/.test(query)))
            throw new TypeError(
              `${id} expects ${action === "search" ? "a search string" : "a publisher.name extension ID"}`,
            );
          if (action === "install" && args[1] && Object.keys(args[1]).length)
            throw new Error("Only standard marketplace installations are supported");
          await windowRequest({
            kind: "marketplace",
            action,
            query,
            owner: commandLog.getStore() ?? current?.extensionId ?? "",
          });
          return;
        }
        if (id === "dotdir.workspace.editSessionIdentity") return requestIdentity(...args);
        if (nativeGitCommand(id)) return runGitCommand(id, args);
        if (id === "workbench.action.openWalkthrough") return openWalkthrough(args[0]);
        if (id.startsWith("dotdir.custom.")) {
          let target = args[0];
          if (!isRecordArgument(target) || typeof target.path != "string")
            throw TypeError("Expected a custom editor path");
          return openCustom(id.slice(14), Uri.file(target.path), {
            viewColumn: typeof target.column == "number" ? target.column : void 0,
            preview: typeof target.preview == "boolean" ? target.preview : void 0,
            oppositeSource: target.oppositeSource,
          });
        }
        if (id === "vscode.openWith") {
          let [resource, type] = args,
            options = showOptions(args[2]);
          if (type === "default")
            return api.window.showTextDocument(
              typeof resource == "string" ? resource : commandUri(resource),
              options,
            );
          if (typeof type != "string") throw TypeError("Expected a custom editor ID");
          return openCustom(
            type,
            commandUri(resource),
            typeof options == "number" ? { viewColumn: options } : options,
          );
        }
        if (id.startsWith("dotdir.chat.")) return openConversation(id.slice(12));
        if (id.startsWith("dotdir.mcp.")) return inspectDefinitions(void 0, id.slice(11));
        if (id.startsWith("dotdir.task.")) return pickTask(id.slice(12));
        if (id.startsWith("dotdir.view.")) {
          let view = id.slice(12);
          if (registered.has(`${view}.focus`)) return executeLocalCommand(`${view}.focus`, []);
          let open = extensionTrees.get(view);
          if (!open) throw new Error("This view is unavailable in the current workspace.");
          return open();
        }
        if (id === "vscode.diff") {
          let original = commandUri(args[0]),
            modified = commandUri(args[1]),
            title = args[2],
            options = args[3];
          for (let [index, uri2] of [original, modified].entries())
            await api.window.showTextDocument(uri2, {
              viewColumn: index + 1,
              preview: !isRecordArgument(options) || options.preview !== !1,
            });
          await windowRequest({
            kind: "document",
            action: "compare",
            original: original.toString(),
            modified: modified.toString(),
            title: title || "Compare",
          });
          return;
        }
        if (id === "vscode.open") {
          await api.window.showTextDocument(
            typeof args[0] == "string" ? args[0] : commandUri(args[0]),
            showOptions(args[1]),
          );
          return;
        }
        if (id === "setContext") {
          let [key, value] = args;
          if (typeof key != "string" || !key)
            throw new TypeError("setContext expects a context key");
          languageSession
            ? languageSession.send({ method: "dotdir/setContext", params: { key, value } })
            : send({ type: "context", key, value });
          return;
        }
        if (Object.hasOwn(providerCommands, id)) {
          let uri2 = args[0] instanceof Uri ? args[0] : api.window.activeTextEditor?.document.uri;
          if (
            languageSession &&
            (id === "vscode.executeWorkspaceSymbolProvider" ||
              (uri2 && languageSession.documents.has(uri2.toString())))
          )
            return runProviderCommand(id, args);
          let result = emptyProviderResult(id);
          if (remoteCommands.has(id)) {
            let value = await routeCommand(id, args, uri2);
            value !== missingCommand && (result = value);
          }
          return !languageSession &&
            id === "vscode.executeHoverProvider" &&
            uri2 &&
            [...commandProviders.values()].some((p) => p.kind === "Hover")
            ? [
                ...(Array.isArray(result) ? result : []),
                ...(await commandHoverResults(uri2, commandPosition(args[1]))),
              ]
            : result;
        }
        if (id === "editor.action.sourceAction" && languageSession)
          return await languageSession.sourceAction(...args);
        if (id === "editor.action.goToLocations" && languageSession)
          return await languageSession.goToLocations(...args);
        let uri =
          args.find((a) => a instanceof Uri) ??
          args.find((a) => isRecordArgument(a) && a.uri instanceof Uri)?.uri ??
          api.window.activeTextEditor?.document.uri;
        if (
          remoteCommands.has(id) &&
          (!registered.has(id) ||
            (languageSession && uri && !languageSession.documents.has(uri.toString())))
        ) {
          let value = await routeCommand(id, args, uri);
          if (value !== missingCommand) return value;
        }
        return executeLocalCommand(id, args);
      },
    },
  },
  languageSession = process.env.DOTDIR_VSCODE_LANGUAGE === "1" ? new LanguageSession(api) : void 0;
if (languageSession && process.platform === "win32") {
  let { spawn } = childProcess;
  ((childProcess.spawn = new Proxy(spawn, {
    apply(target, receiver, [file2, args, options]) {
      args &&
        typeof args == "object" &&
        !Array.isArray(args) &&
        ((options = args), (args = void 0));
      let stdio = options?.stdio;
      return (
        (stdio == null ||
          stdio === "pipe" ||
          stdio === "overlapped" ||
          stdio === "ignore" ||
          (Array.isArray(stdio) &&
            stdio.every(
              (mode) => mode == null || ["pipe", "overlapped", "ignore", "ipc"].includes(mode),
            ))) &&
          !options?.detached &&
          options?.windowsHide === void 0 &&
          (options = { ...options, windowsHide: !0 }),
        Reflect.apply(target, receiver, [file2, args, options])
      );
    },
  })),
    syncBuiltinESMExports());
}
var apiKey = Symbol.for("dotdir.vscode.api"),
  apiModules = new Map();
Reflect.set(globalThis, apiKey, apiModules);
registerHooks({
  resolve(name, context, next) {
    if (name !== "vscode") return next(name, context);
    let owner =
      [...extensions.values()].find((record) => context.parentURL?.startsWith(record.rootUrl)) ??
      extensions.get(commandLog.getStore() ?? current?.extensionId ?? "");
    return owner
      ? { url: owner.apiUrl, format: "commonjs", shortCircuit: !0 }
      : next(name, context);
  },
  load(url, context, next) {
    let module = apiModules.get(url);
    return module
      ? {
          format: "commonjs",
          source: [
            `const api = globalThis[Symbol.for("dotdir.vscode.api")].get(${JSON.stringify(url)});`,
            ...Object.keys(module).map((key) => `exports.${key} = api.${key};`),
          ].join(`
`),
          shortCircuit: !0,
        }
      : next(url, context);
  },
});
async function disposeSubscriptions(subscriptions) {
  for (let disposable of subscriptions.reverse())
    try {
      await disposable.dispose();
    } catch (error) {
      console.error(error);
    }
}
var storageWorkspaces = new WeakMap();
function extensionStorageContext(base, extension, workspace) {
  let hash = (value) => createHash3("sha256").update(value).digest("hex"),
    globalStoragePath = resolve4(base, hash(extension)),
    logPath = resolve4(globalStoragePath, "logs");
  mkdirSync(logPath, { recursive: !0 });
  let context = {
    extensionMode: runtimeEnums.ExtensionMode.Production,
    globalStoragePath,
    globalStorageUri: Uri.file(globalStoragePath),
    logPath,
    logUri: Uri.file(logPath),
    get storagePath() {
      let root = workspace();
      return root ? resolve4(globalStoragePath, "workspace", hash(root)) : void 0;
    },
    get storageUri() {
      return this.storagePath ? Uri.file(this.storagePath) : void 0;
    },
  };
  return (storageWorkspaces.set(context, workspace), context);
}
async function loadExtension(record) {
  let { request, metadata, context } = record,
    root = realpathSync.native(request.root),
    require2 = createRequire(resolve4(root, "package.json")),
    entry = realpathSync.native(require2.resolve(resolve4(root, request.main))),
    inside = relative4(root, entry);
  if (inside === ".." || inside.startsWith(`..${sep5}`) || isAbsolute3(inside))
    throw new Error("Extension entry point is outside its package");
  let module = await import(pathToFileURL(entry).href),
    extension = module.default?.activate ? module.default : module,
    subscriptions = [],
    exports;
  try {
    let activationContext =
        context ??
        extensionStorageContext(
          commandConfiguration.storage,
          request.extension,
          () => workspaceDirectory,
        ),
      state = await extensionMementos(
        windowRequest,
        request.extension,
        storageWorkspaces.get(activationContext),
      ),
      activatedContext = Object.assign(activationContext, state, {
        secrets: secretStorage(request.extension),
        environmentVariableCollection: terminalEnvironment(request.extension),
        extension: metadata,
        subscriptions,
        extensionPath: root,
        extensionUri: metadata.extensionUri,
        asAbsolutePath: (path) => resolve4(root, path),
      });
    ((record.customContext = activatedContext),
      (exports = await extension.activate?.(activationContext)));
  } catch (error) {
    throw (await disposeSubscriptions(subscriptions), error);
  }
  return (
    flushCompileCache(),
    {
      exports,
      deactivate: async () => {
        try {
          await extension.deactivate?.();
        } finally {
          await disposeSubscriptions(subscriptions);
        }
      },
    }
  );
}
async function run(request) {
  let job = {
    id: request.id,
    started: Date.now(),
    extensionId: request.extension,
    edits: new Map(),
    transactions: [],
  };
  (request.editor && (job.editor = textEditor(job, request.editor)), (current = job));
  let error = null;
  try {
    let record = extensions.get(request.extension);
    if (!record) throw new Error(`Extension is not enabled in this host: ${request.extension}`);
    (await activatePackage(record),
      await api.commands.executeCommand(
        request.command,
        ...desktopCommandArguments(Object.hasOwn(request, "args") ? [request.args] : []),
      ));
  } catch (failure) {
    error = errorDetails(failure);
  } finally {
    (await Promise.allSettled(job.transactions),
      (current = void 0),
      send({ type: "done", id: request.id, error }));
  }
}
function setCurrentExtension(extensionId) {
  current = { extensionId };
}
function setCommandConfiguration(message) {
  commandConfiguration = message;
}
async function openWalkthrough(target) {
  let key =
      typeof target == "string" ? target : isRecordArgument(target) ? target.category : void 0,
    owner = extensions.get(commandLog.getStore() ?? ""),
    contributions = owner?.metadata.packageJSON.contributes,
    tour = contributions?.walkthroughs?.find(
      (item) => key === item.id || key === `${owner?.metadata.id}#${item.id}`,
    );
  if (!tour) throw Error(`Unknown walkthrough ${key}`);
  let commands = new Set((contributions?.commands ?? []).map((item) => item.command)),
    items = [];
  for (let step of tour.steps ?? []) {
    let text = step.description ?? "",
      links = [...text.matchAll(/\[([^\]]+)\]\(command:([\w.-]+)\)/g)].filter(([, , command]) =>
        commands.has(command),
      ),
      detail = text
        .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
        .replace(/\*\*|__/g, "")
        .replace(/\s+/g, " ");
    links.length || items.push({ label: step.title, detail });
    for (let [, label, command] of links)
      items.push({ label, description: step.title, detail, command });
  }
  let choice = await showQuickPick(items, {
    title: tour.title,
    placeHolder: tour.description,
    matchOnDetail: !0,
  });
  if (choice?.command) return api.commands.executeCommand(choice.command);
}
function commandRunning() {
  return current !== void 0;
}
function acknowledgeEdit(message) {
  if (current?.id !== message.id) return;
  let finish = current.edits.get(message.serial);
  (current.edits.delete(message.serial), finish?.(message.editor));
}
import { createInterface as createInterface2 } from "node:readline";
function startTransport() {
  languageSession
    ? ((languageSession.registeredCommands = () => [
        ...registered.keys(),
        ...Array.from(participants.keys(), (id) => `dotdir.chat.${id}`),
        ...Array.from(definitionProviders.keys(), (id) => `dotdir.mcp.${id}`),
        ...Array.from(customProviders.keys(), (id) => `dotdir.custom.${id}`),
        ...Array.from(taskProviders.keys(), (entry) => `dotdir.task.${entry.type}`),
        ...Array.from(extensionTrees.keys(), (id) => `dotdir.view.${id}`),
        "dotdir.colorPresentation",
        ...Object.keys(hierarchyDirections).map((id) => `dotdir.hierarchy.${id}`),
      ]),
      languageSession.start(async (request, context) => {
        updateEnvironment(request.configurationOverrides);
        let [record, ...dependencies] = installPackages([request, ...(request.dependencies ?? [])]);
        publishCommandCatalog();
        for (let dep of dependencies)
          dep.context = languageSession.context({ ...request, ...dep.request });
        ((record.context = context),
          setCurrentExtension(request.extension),
          await activatePackage(record),
          (languageSession.deactivate = async () => {
            for (let item of extensions.values()) item.active && (await item.deactivate?.());
          }));
      }))
    : createInterface2({ input: process.stdin, crlfDelay: 1 / 0 }).on("line", (line) => {
        let message = JSON.parse(line);
        if (message.type === "initialize")
          (updateEnvironment(message.overrides),
            installPackages(message.packages),
            setCommandConfiguration(message),
            publishCommandCatalog(),
            [...extensions.values()].some(
              (r) => r.metadata.packageJSON.contributes?.terminal?.profiles,
            ) && publishTerminalProviders());
        else if (message.type === "user_configuration") {
          let previous = commandConfiguration.overrides;
          ((commandConfiguration.overrides = message.overrides),
            changedWorkspaceSettings(
              previous,
              message.overrides,
              commandConfigurationChanged,
              commandConfiguration.configuration,
              void 0,
              commandConfiguration.restrictedConfigurations,
              commandWorkspaceValues,
            ));
        } else if (message.type === "workspace")
          setCommandWorkspace(message.directory, message.values);
        else if (message.type === "will_save") {
          let document = new TextDocument(message.editor);
          ((document.isDirty = message.dirty),
            collectSaveEdits(document).then((batches) =>
              send({ type: "save_edits", id: message.id, batches }),
            ));
        } else if (message.type === "configuration_result")
          (configurationReplies.get(message.id)?.(message.result),
            configurationReplies.delete(message.id));
        else if (message.type === "restore_panel")
          restorePanel(message, () => activatePackage(extensions.get(message.extension)));
        else if (message.type === "uri_callback")
          deliverCallback(message.extension, message.uri, !0);
        else if (message.type === "activate") {
          let record = extensions.get(message.extension);
          record &&
            activatePackage(record).catch((error) =>
              commandLog.run(message.extension, () =>
                console.error("Extension activation failed:", error),
              ),
            );
        } else if (message.type === "prompt_event") visibleQuickInput?.receive?.(message.event);
        else if (message.type === "window") {
          receiveServiceFrame(message.event);
          let event = message.event.event;
          (event.kind === "grantTrust" || (event.kind === "registry" && event.retiring)) &&
            setImmediate(() => process.exit(0));
        } else
          message.type === "cancel_progress"
            ? progressTasks.get(message.id)?.()
            : message.type === "message_choice"
              ? messageReplies.get(message.id)?.(message.choice)
              : message.type === "filesystem"
                ? receiveFilesystem(servicePayload(message.message))
                : message.type === "ack"
                  ? acknowledgeEdit(message)
                  : message.type === "run" &&
                    !commandRunning() &&
                    commandLog.run(message.extension, () =>
                      messageContext.run({ command: message.id }, () => run(message)),
                    );
      });
}
startTransport();
