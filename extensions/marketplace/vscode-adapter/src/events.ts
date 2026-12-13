import { AsyncLocalStorage } from "node:async_hooks";
import type * as vscode from "vscode";

export const commandLog = new AsyncLocalStorage<string>();

export class Disposable implements vscode.Disposable {
  private callback?: () => void;
  constructor(dispose: () => void) {
    this.callback = dispose;
    this.dispose = this.dispose.bind(this);
  }
  dispose() {
    const callback = this.callback;
    this.callback = undefined;
    callback?.();
  }
  static from(...items: { dispose(): void }[]) {
    return new Disposable(() => {
      const errors: unknown[] = [];
      for (const item of items) {
        try {
          item.dispose();
        } catch (error) {
          errors.push(error);
        }
      }
      if (errors.length === 1) throw errors[0];
      if (errors.length > 1) throw new AggregateError(errors, "Multiple disposals failed");
    });
  }
}

export function runOwned<T>(owner: string | undefined, callback: () => T) {
  return owner === undefined ? commandLog.exit(callback) : commandLog.run(owner, callback);
}

export class EventEmitter<T = unknown> implements vscode.EventEmitter<T> {
  private disposed = false;
  readonly listeners = new Set<(value: T) => void>();
  readonly event: vscode.Event<T> = (listener, receiver, subscriptions) => {
    // Restore the subscriber's identity even when a different extension fires the event.
    const owner = commandLog.getStore();
    const callback = (value: T) =>
      owner === undefined
        ? listener.call(receiver, value)
        : commandLog.run(owner, () => listener.call(receiver, value));
    if (!this.disposed) this.listeners.add(callback);
    const disposable = new Disposable(() => this.listeners.delete(callback));
    subscriptions?.push(disposable);
    return disposable;
  };
  fire(value: T) {
    // Listeners added during delivery should first see the next event.
    const delivery = [...this.listeners];
    for (const listener of delivery) {
      if (!this.listeners.has(listener)) continue;
      try {
        listener(value);
      } catch (error) {
        console.error(error);
      }
    }
  }
  dispose() {
    this.disposed = true;
    this.listeners.clear();
  }
}
