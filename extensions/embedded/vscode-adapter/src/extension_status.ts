import type * as vscode from "vscode";

type Tip = string | vscode.MarkdownString | undefined;
type Click = { handle: number; revision?: number; link?: string };
interface Services {
  owner(): string;
  isOptional(id: string): boolean;
  runAs<T>(id: string, action: () => T): T;
  execute(id: string, ...args: unknown[]): unknown;
  disposable(cleanup: () => void): vscode.Disposable;
  emit(event: { kind: "status"; handle: number; value?: Record<string, unknown> }): void;
}
interface Item extends Pick<vscode.StatusBarItem, "text" | "show" | "hide" | "dispose"> {
  id: string;
  alignment: number;
  priority: number;
  severity: number;
  selector?: vscode.DocumentSelector;
  busy?: boolean;
  command?: string | vscode.Command;
  name?: string;
  detail?: string;
  tooltip?: Tip;
}
function markdown(tip: Tip): tip is vscode.MarkdownString {
  return typeof tip === "object" && typeof tip?.value === "string";
}
// One registry per host. Resolve ownership at creation and dispatch actions
// in that same extension context, even after the active editor changes.
function createStatusService({ owner, isOptional, runAs, execute, disposable, emit }: Services) {
  const statusClicks = new Map<number, (event: Click) => Promise<void>>();
  let nextStatusItem = 0;
  function statusLinkTrust(tip: Tip): true | readonly string[] {
    if (!markdown(tip)) return [];
    if (tip.isTrusted === true) return true;
    const ids = typeof tip.isTrusted === "object" && tip.isTrusted.enabledCommands;
    return Array.isArray(ids) ? ids.filter((id) => typeof id === "string") : [];
  }
  function makeStatusItem(
    id: string,
    alignment: number,
    priority: number,
    selector?: vscode.DocumentSelector,
    repositoryRoot?: string,
  ) {
    const handle = ++nextStatusItem;
    const extension = owner();
    let revision = 0;
    let visible = selector !== undefined,
      disposed = false,
      queued = false;
    const item: Item = {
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
      },
    };
    function schedule() {
      if (queued || disposed) return;
      queued = true;
      queueMicrotask(() => {
        queued = false;
        if (disposed) return;
        const tip = item.tooltip ?? item.detail ?? item.name;
        const value =
          visible && item.text
            ? {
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
                clickable: !!item.command,
              }
            : undefined;
        emit({ kind: "status", handle, value });
      });
    }
    statusClicks.set(handle, (event) =>
      runAs(extension, async () => {
        if (!visible || disposed) return;
        if (event.link != null) {
          const tip = item.tooltip ?? item.detail ?? item.name;
          if (event.revision !== revision || !event.link.startsWith("command:")) return;
          const url = new URL(event.link);
          const id = url.pathname;
          const trust = statusLinkTrust(tip);
          if (!/^[A-Za-z0-9_.-]+$/.test(id) || !(trust === true || trust.includes(id))) return;
          const args = url.search ? JSON.parse(decodeURIComponent(url.search.slice(1))) : [];
          await execute(id, ...(Array.isArray(args) ? args : [args]));
          return;
        }
        const cmd = item.command;
        if (visible && cmd)
          await (typeof cmd === "string"
            ? execute(cmd)
            : execute(cmd.command, ...(cmd.arguments ?? [])));
      }),
    );
    return new Proxy(item, {
      set(obj, key, value) {
        const changed = Reflect.set(obj, key, value);
        schedule();
        return changed;
      },
    });
  }
  function createStatusBarItem(id?: string | number, alignment?: number, priority?: number) {
    if (typeof id !== "string") {
      priority = alignment;
      alignment = id;
      id = owner();
    }
    return makeStatusItem(id, alignment ?? 1, priority ?? 0);
  }
  function createLanguageStatusItem(id: string, selector: vscode.DocumentSelector) {
    return makeStatusItem(id, 2, 0, selector);
  }
  function setStatusBarMessage(text: string, timeout?: number | PromiseLike<unknown>) {
    const item = createStatusBarItem();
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
        () => item.dispose(),
      );
    return item;
  }
  return {
    createStatusBarItem,
    createLanguageStatusItem,
    makeStatusItem,
    setStatusBarMessage,
    dispatchStatus: (event: Click) => statusClicks.get(event.handle)?.(event),
  };
}

export { createStatusService };
