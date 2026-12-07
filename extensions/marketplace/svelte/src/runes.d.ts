declare function $state<T>(value: T): T;
declare function $state<T>(): T | undefined;
declare namespace $state {
  function raw<T>(value: T): T;
  function snapshot<T>(value: T): T;
}
declare function $derived<T>(value: T): T;
declare namespace $derived { function by<T>(fn: () => T): T; }
declare function $effect(fn: () => void | (() => void)): void;
declare namespace $effect {
  function pre(fn: () => void | (() => void)): void;
  function tracking(): boolean;
  function root(fn: () => void | (() => void)): () => void;
}
declare function $props<T = any>(): T;
declare namespace $props { function id(): string; }
declare function $bindable<T>(fallback?: T): T;
declare function $inspect(...values: unknown[]): { with(fn: Function): void };
declare function $host(): HTMLElement;
