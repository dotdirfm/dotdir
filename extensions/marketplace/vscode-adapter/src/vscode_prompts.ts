import { AsyncLocalStorage } from "node:async_hooks";
import { posix } from "node:path";
import type * as vscode from "vscode";
import { Disposable, EventEmitter } from "./events";
import { quickIcon } from "./extension_icons";
import { languageSession, messageContext, send } from "./vscode_host";

// Quick inputs have one visible lifetime at a time. Extensions retain ownership
// of items and buttons, including additional fields and duplicate labels.
export type InputEvent = { id: number } & (
  | { kind: "hide" | "accept" }
  | { kind: "value"; value: string }
  | { kind: "active" | "selection"; ids: number[] }
  | { kind: "button"; item?: number; button: number }
);
let visibleQuickInput: ExtensionQuickInput | undefined;
let nextQuickInput = 0;
const backButton = { iconPath: { id: "arrow-left" }, tooltip: "Back" };
class ThemeIcon {
  readonly id: string;
  readonly color?: vscode.ThemeColor;
  constructor(id: string, color?: vscode.ThemeColor) {
    this.id = id;
    this.color = color;
  }
  static File = new ThemeIcon("file");
  static Folder = new ThemeIcon("folder");
}
class CancellationTokenSource {
  cancelled = new EventEmitter<void>();
  token: { isCancellationRequested: boolean; onCancellationRequested: vscode.Event<void> };
  constructor() {
    this.token = {
      isCancellationRequested: false,
      onCancellationRequested: (listener, receiver, subscriptions) => {
        if (!this.token.isCancellationRequested)
          return this.cancelled.event(listener, receiver, subscriptions);
        // A late subscription is cancellable until the next turn of the event loop.
        const handle = setTimeout(() => listener.call(receiver, undefined), 0);
        const disposable = new Disposable(() => clearTimeout(handle));
        subscriptions?.push(disposable);
        return disposable;
      },
    };
  }
  cancel() {
    if (this.token.isCancellationRequested) return;
    this.token.isCancellationRequested = true;
    this.cancelled.fire();
    this.cancelled.dispose();
  }
  dispose() {
    this.cancelled.dispose();
  }
}

function transmitQuickInput(request: {
  id?: number;
  op: string;
  state?: unknown;
  fields?: string[];
  command?: number;
  activating?: boolean;
}) {
  if (languageSession) languageSession.send({ method: "dotdir/prompt", params: request });
  else send({ type: "prompt", request });
}

type Item = vscode.QuickPickItem & { resourceUri?: vscode.Uri };
type Validation = string | vscode.InputBoxValidationMessage;
// These fields and events are installed at runtime by the property descriptors below.
class ExtensionQuickInput {
  declare value: string;
  declare enabled: boolean;
  declare busy: boolean;
  declare buttons: readonly vscode.QuickInputButton[];
  declare items: Item[];
  declare activeItems: Item[];
  declare selectedItems: Item[];
  declare canSelectMany: boolean;
  declare title: string | undefined;
  declare placeholder: string | undefined;
  declare matchOnDescription: boolean;
  declare onDidChangeSelection: vscode.Event<Item[]>;
  declare validationMessage?: Validation;
  declare onDidChangeValue: vscode.Event<string>;
  declare onDidHide: vscode.Event<void>;
  declare onDidAccept: vscode.Event<void>;
  declare onDidChangeActive: vscode.Event<Item[]>;
  kind: "input" | "pick";
  events: Record<string, EventEmitter<unknown>>;
  state: Partial<ExtensionQuickInput> &
    Partial<vscode.InputBox> &
    Partial<
      Pick<vscode.QuickPick<Item>, "matchOnDescription" | "matchOnDetail" | "keepScrollPosition">
    >;
  changed: Set<string>;
  keys: Map<object, number>;
  nextKey: number;
  id?: number;
  owner?: ReturnType<typeof messageContext.getStore>;
  receive?: (event: InputEvent) => void;
  disposed?: boolean;
  managedValidation?: boolean;
  simple?: boolean;
  strings?: WeakSet<Item>;
  constructor(kind: "input" | "pick") {
    this.kind = kind;
    this.events = {};
    for (const name of [
      "DidHide",
      "DidAccept",
      "DidChangeValue",
      "DidTriggerButton",
      ...(kind === "pick" ? ["DidChangeActive", "DidChangeSelection", "DidTriggerItemButton"] : []),
    ]) {
      const emitter = new EventEmitter();
      this.events[name] = emitter;
      Reflect.set(this, `on${name}`, emitter.event);
    }
    this.state = {
      title: undefined,
      step: undefined,
      totalSteps: undefined,
      enabled: true,
      busy: false,
      ignoreFocusOut: false,
      value: "",
      placeholder: undefined,
      prompt: undefined,
      buttons: [],
      ...(kind === "pick"
        ? {
            items: [],
            activeItems: [],
            selectedItems: [],
            canSelectMany: false,
            matchOnDescription: false,
            matchOnDetail: false,
            keepScrollPosition: false,
          }
        : { password: false, valueSelection: undefined, validationMessage: undefined }),
    };
    this.changed = new Set();
    this.keys = new Map();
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
          if (
            this.id &&
            (key === "activeItems" || key === "selectedItems") &&
            (previous.length !== value.length ||
              value.some((item: Item, i: number) => previous[i] !== item))
          ) {
            this.events[key === "activeItems" ? "DidChangeActive" : "DidChangeSelection"].fire(
              value,
            );
          }
        },
      });
    }
  }

  schedule(key: string) {
    const id = this.id;
    if (!this.changed.size)
      queueMicrotask(() => {
        if (this.id === id && this.changed.size) this.publish("update");
      });
    this.changed.add(key);
  }

  publish(op: "show" | "update") {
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
    const key = (item: object) => {
      if (!this.keys.has(item)) this.keys.set(item, ++this.nextKey);
      return this.keys.get(item)!;
    };
    const button = (b: vscode.QuickInputButton) => ({
      id: key(b),
      label: b.tooltip || (b.iconPath && "id" in b.iconPath && b.iconPath.id) || "Action",
      back: b === backButton,
      icon: quickIcon(b.iconPath),
      location: b.location,
      toggled: b.toggle?.checked,
    });
    const state = {
      rows: undefined as unknown[] | undefined,
      ...settings,
      kind: this.kind,
      buttons: buttons.map(button),
      active: activeItems.map(key),
      selected: selectedItems.map(key),
      validation:
        typeof validationMessage === "string"
          ? { message: validationMessage, severity: 3 }
          : validationMessage,
    };
    if (all || fields.includes("items")) {
      // Release objects removed by dynamic providers.
      this.keys = new Map(
        [...items, ...buttons, ...items.flatMap((item) => item.buttons ?? [])].map((item) => [
          item,
          key(item),
        ]),
      );
      state.rows = items.map((item) => ({
        id: key(item),
        label:
          typeof item === "string"
            ? item
            : item.label || posix.basename(item.resourceUri?.path ?? ""),
        resource: item.resourceUri?.path,
        description: item.description || (item.resourceUri && posix.dirname(item.resourceUri.path)),
        detail: item.detail,
        alwaysShow: item.alwaysShow,
        separator: item.kind === -1,
        icon: quickIcon(item.iconPath),
        buttons: (this.simple ? [] : (item.buttons ?? [])).map(button),
      }));
    }
    transmitQuickInput({
      id: this.id,
      op,
      command: this.owner?.command,
      activating: !!this.owner?.activating,
      fields,
      state,
    });
  }

  show() {
    if (this.disposed || this.id) return;
    const previous = visibleQuickInput;
    this.id = ++nextQuickInput;
    this.owner = messageContext.getStore();
    this.receive = AsyncLocalStorage.bind((event) => this.handle(event));
    // The transport dispatches events to the single currently visible picker.
    // oxlint-disable-next-line typescript/no-this-alias
    visibleQuickInput = this;
    previous?.hide();
    if (visibleQuickInput === this) this.publish("show");
  }

  hide() {
    if (!this.id) return;
    transmitQuickInput({ id: this.id, op: "hide" });
    this.id = undefined;
    if (visibleQuickInput === this) visibleQuickInput = undefined;
    this.changed.clear();
    this.events.DidHide.fire(undefined);
  }

  dispose() {
    if (this.disposed) return;
    this.disposed = true;
    this.hide();
    Object.values(this.events).forEach((event) => event.dispose());
    this.keys.clear();
  }

  handle(event: InputEvent) {
    if (event.id !== this.id) return;
    if (event.kind === "hide") {
      this.hide();
      return;
    }
    if (!this.enabled) return;
    const byId = <T extends object>(list: readonly T[], id?: number) =>
      list.find((item) => this.keys.get(item) === id);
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
        const value = event.ids.map((id) => byId(items, id)).filter((item) => item !== undefined);
        if (value.length !== this[name].length || value.some((v, i) => v !== this[name][i])) {
          this.state[name] = value;
          this.events[active ? "DidChangeActive" : "DidChangeSelection"].fire(value);
        }
        break;
      }
      case "accept":
        if (
          !this.managedValidation &&
          this.validationMessage &&
          (typeof this.validationMessage === "string" || this.validationMessage.severity === 3)
        )
          return;
        this.events.DidAccept.fire(undefined);
        break;
      case "button": {
        const item = byId(items, event.item);
        const b = byId(item?.buttons ?? this.buttons, event.button);
        if (b) {
          if (b.toggle) {
            b.toggle.checked = !b.toggle.checked;
            this.schedule(item === undefined ? "buttons" : "items");
          }
          if (item === undefined) this.events.DidTriggerButton.fire(b);
          else this.events.DidTriggerItemButton.fire({ item, button: b });
        }
        break;
      }
    }
  }
}

function quickInputResult<T>(
  input: ExtensionQuickInput,
  token: vscode.CancellationToken | undefined,
  prepare: () => unknown,
  accept: () => Promise<{ value: T } | undefined> | { value: T } | undefined,
): Promise<T | undefined> {
  if (token?.isCancellationRequested) {
    input.dispose();
    return Promise.resolve(undefined);
  }
  return new Promise((resolve, reject) => {
    let done = false;
    const finish = (value: T | undefined, error?: unknown) => {
      if (done) return;
      done = true;
      subscription?.dispose();
      input.dispose();
      if (error) reject(error);
      else resolve(value);
    };
    let subscription: vscode.Disposable | undefined;
    subscription = token?.onCancellationRequested(() => finish(undefined));
    input.onDidHide(() => finish(undefined));
    input.onDidAccept(() =>
      Promise.resolve(accept()).then(
        (result) => {
          if (result) finish(result.value);
        },
        (error) => finish(undefined, error),
      ),
    );
    input.show();
    Promise.resolve()
      .then(prepare)
      .catch((error) => finish(undefined, error));
  });
}

function showInputBox(options: vscode.InputBoxOptions = {}, token?: vscode.CancellationToken) {
  const input = new ExtensionQuickInput("input");
  input.managedValidation = true;
  Object.assign(input, {
    title: options.title,
    placeholder: options.placeHolder,
    prompt: options.prompt,
    value: options.value ?? "",
    valueSelection: options.valueSelection,
    password: !!options.password,
    ignoreFocusOut: !!options.ignoreFocusOut,
  });
  let revision = 0,
    pending: Promise<void> | undefined;
  const validate = () => {
    const current = ++revision;
    const value = input.value;
    pending = Promise.resolve()
      .then(() => options.validateInput?.(value))
      .then(
        (message) => {
          if (revision === current && !input.disposed)
            input.validationMessage = message || undefined;
        },
        (error) => {
          if (revision === current && !input.disposed)
            input.validationMessage = String(error?.message ?? error);
        },
      );
  };
  input.onDidChangeValue(validate);
  return quickInputResult(input, token, validate, async () => {
    const current = revision;
    await pending;
    const message = input.validationMessage;
    if (
      current === revision &&
      !(message && (typeof message === "string" || message.severity === 3))
    )
      return { value: input.value };
  });
}

type Choices<T> = readonly T[] | PromiseLike<readonly T[]>;
function showQuickPick<T>(
  items: Choices<T>,
  options: vscode.QuickPickOptions & { canPickMany: true },
  token?: vscode.CancellationToken,
): Promise<T[] | undefined>;
function showQuickPick<T>(
  items: Choices<T>,
  options?: vscode.QuickPickOptions & { canPickMany?: false },
  token?: vscode.CancellationToken,
): Promise<T | undefined>;
function showQuickPick<T>(
  items: Choices<T>,
  options: vscode.QuickPickOptions,
  token?: vscode.CancellationToken,
): Promise<T | T[] | undefined>;
function showQuickPick(
  items: Choices<string | Item>,
  options: vscode.QuickPickOptions = {},
  token?: vscode.CancellationToken,
) {
  const picker = new ExtensionQuickInput("pick");
  picker.simple = true;
  const strings = (picker.strings = new WeakSet<Item>());
  Object.assign(picker, {
    title: options.title,
    placeholder: options.placeHolder,
    prompt: options.prompt,
    canSelectMany: !!options.canPickMany,
    matchOnDetail: !!options.matchOnDetail,
    matchOnDescription: !!options.matchOnDescription,
    ignoreFocusOut: !!options.ignoreFocusOut,
    busy: true,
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
      // Wrap strings so equal labels still have distinct row IDs.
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
      const value = picker.selectedItems.map((item) =>
        picker.strings?.has(item) ? item.label : item,
      );
      if (picker.canSelectMany || value.length)
        return { value: picker.canSelectMany ? value : value[0] };
    },
  );
}

export {
  backButton,
  CancellationTokenSource,
  ExtensionQuickInput,
  showInputBox,
  showQuickPick,
  ThemeIcon,
  visibleQuickInput,
};
