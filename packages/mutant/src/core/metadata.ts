// A small Reflect metadata store. TypeScript's `emitDecoratorMetadata` output calls
// `Reflect.metadata(...)` when it exists, so installing it lets the DI container read
// `design:paramtypes` without any external dependency.

type MetaKey = string | symbol | undefined;

const store = new WeakMap<object, Map<MetaKey, Map<unknown, unknown>>>();

function ownMap(target: object, key: MetaKey): Map<unknown, unknown> {
  let byKey = store.get(target);
  if (!byKey) {
    byKey = new Map();
    store.set(target, byKey);
  }
  let entries = byKey.get(key);
  if (!entries) {
    entries = new Map();
    byKey.set(key, entries);
  }
  return entries;
}

export function defineMetadata(metaKey: unknown, value: unknown, target: object, key?: MetaKey): void {
  ownMap(target, key).set(metaKey, value);
}

export function getOwnMetadata<T = unknown>(metaKey: unknown, target: object, key?: MetaKey): T | undefined {
  return store.get(target)?.get(key)?.get(metaKey) as T | undefined;
}

/** Looks up metadata on `target` and then along its prototype chain. */
export function getMetadata<T = unknown>(metaKey: unknown, target: object, key?: MetaKey): T | undefined {
  for (let t: object | null = target; t; t = Object.getPrototypeOf(t)) {
    const entries = store.get(t)?.get(key);
    if (entries?.has(metaKey)) return entries.get(metaKey) as T;
  }
  return undefined;
}

export function installReflectMetadata(): void {
  const R = Reflect as any;
  if (typeof R.metadata !== 'function') {
    R.metadata = (metaKey: unknown, value: unknown) => (target: object, key?: MetaKey) => {
      defineMetadata(metaKey, value, target, key);
    };
  }
  if (typeof R.defineMetadata !== 'function') R.defineMetadata = defineMetadata;
  if (typeof R.getMetadata !== 'function') R.getMetadata = getMetadata;
  if (typeof R.getOwnMetadata !== 'function') R.getOwnMetadata = getOwnMetadata;
}

installReflectMetadata();
