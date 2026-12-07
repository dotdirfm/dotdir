type __Value<T> = T extends {type: infer U} ? __Value<U> :
  T extends StringConstructor ? string : T extends NumberConstructor ? number :
  T extends BooleanConstructor ? boolean : T extends ArrayConstructor ? unknown[] : unknown;
declare function defineProps<T>(): Readonly<T>;
declare function defineProps<K extends string>(keys: K[]): Readonly<Partial<Record<K, unknown>>>;
declare function defineProps<T extends object>(options: T): Readonly<{[K in keyof T]: __Value<T[K]>}>;
declare function withDefaults<T, D>(props: T, defaults: D): T & Required<Pick<T, keyof T & keyof D>>;
declare function defineEmits<T>(): T extends (...args: any[]) => any ? T :
  <K extends keyof T>(event: K, ...args: T[K] extends unknown[] ? T[K] : never) => void;
declare function defineEmits<K extends string>(events: K[]): (event: K, ...args: any[]) => void;
declare function defineExpose(value?: object): void;
declare function defineOptions(value: object): void;
declare function defineSlots<T>(): T;
declare function defineModel<T>(...args: unknown[]): {value: T};
