import { AsyncLocalStorage } from "node:async_hooks";
import type * as vscode from "vscode";

export const commandLog = new AsyncLocalStorage<string>();

export class Disposable implements vscode.Disposable {
  readonly dispose: () => void;
  constructor(dispose: () => void) {
    this.dispose = dispose;
  }
  static from(...items: { dispose(): void }[]) {
    return new Disposable(() => items.forEach((item) => item.dispose()));
  }
}

export function runOwned<T>(owner: string | undefined, callback: () => T) {
  return owner === undefined ? commandLog.exit(callback) : commandLog.run(owner, callback);
}

export class EventEmitter<T = unknown> implements vscode.EventEmitter<T> {
  readonly listeners = new Set<(value: T) => void>();
  readonly event: vscode.Event<T> = (listener, receiver, subscriptions) => {
    // Restore the subscriber's identity even when a different extension fires the event.
    const owner = commandLog.getStore();
    const callback = (value: T) =>
      owner === undefined
        ? listener.call(receiver, value)
        : commandLog.run(owner, () => listener.call(receiver, value));
    this.listeners.add(callback);
    const disposable = new Disposable(() => this.listeners.delete(callback));
    subscriptions?.push(disposable);
    return disposable;
  };
  fire(value: T) {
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
}
