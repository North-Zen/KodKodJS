import { getMetadata } from './metadata.ts';
import { META, type ModuleMetadata, type Provider, type Token } from '../common/decorators.ts';

interface ProviderRecord {
  token: Token;
  module: ModuleRef;
  kind: 'class' | 'value' | 'factory';
  cls?: new (...args: any[]) => any;
  value?: unknown;
  factory?: (...args: any[]) => unknown;
  inject?: Token[];
  resolved: boolean;
  instance?: unknown;
}

export class ModuleRef {
  readonly providers = new Map<Token, ProviderRecord>();
  readonly imports: ModuleRef[] = [];
  constructor(readonly type: Function, readonly meta: ModuleMetadata) {}
}

function nameOf(token: Token): string {
  return typeof token === 'function' ? token.name || '<anonymous>' : String(token);
}

/** Module-scoped dependency injection: a provider is visible inside its own module and
 *  in modules that import a module exporting it. Providers are singletons. */
export class Container {
  readonly modules = new Map<Function, ModuleRef>();
  private readonly adHoc = new Map<Function, unknown>();

  constructor(readonly root: Function) {
    this.scan(root);
  }

  private scan(type: Function): ModuleRef {
    const existing = this.modules.get(type);
    if (existing) return existing;
    const meta = getMetadata<ModuleMetadata>(META.module, type);
    if (!meta) throw new Error(`${nameOf(type)} is not a module: add the @Module() decorator`);
    const ref = new ModuleRef(type, meta);
    this.modules.set(type, ref);
    for (const imported of meta.imports ?? []) ref.imports.push(this.scan(imported));
    for (const provider of meta.providers ?? []) this.register(ref, provider);
    return ref;
  }

  private register(ref: ModuleRef, provider: Provider): void {
    if (typeof provider === 'function') {
      ref.providers.set(provider, { token: provider, module: ref, kind: 'class', cls: provider, resolved: false });
    } else if ('useClass' in provider) {
      ref.providers.set(provider.provide, { token: provider.provide, module: ref, kind: 'class', cls: provider.useClass, resolved: false });
    } else if ('useValue' in provider) {
      ref.providers.set(provider.provide, { token: provider.provide, module: ref, kind: 'value', value: provider.useValue, resolved: true, instance: provider.useValue });
    } else {
      ref.providers.set(provider.provide, { token: provider.provide, module: ref, kind: 'factory', factory: provider.useFactory, inject: provider.inject ?? [], resolved: false });
    }
  }

  private exported(ref: ModuleRef, token: Token, seen: Set<ModuleRef>): ProviderRecord | undefined {
    if (seen.has(ref)) return undefined;
    seen.add(ref);
    for (const entry of ref.meta.exports ?? []) {
      if (entry === token) {
        const own = ref.providers.get(token);
        if (own) return own;
        for (const imp of ref.imports) {
          const found = this.exported(imp, token, seen);
          if (found) return found;
        }
      } else if (typeof entry === 'function' && this.modules.has(entry)) {
        const found = this.exported(this.modules.get(entry)!, token, seen); // re-exported module
        if (found) return found;
      }
    }
    return undefined;
  }

  private find(ref: ModuleRef, token: Token): ProviderRecord | undefined {
    const own = ref.providers.get(token);
    if (own) return own;
    for (const imp of ref.imports) {
      const found = this.exported(imp, token, new Set());
      if (found) return found;
    }
    return undefined;
  }

  /** Resolve `token` as seen from `from`. */
  resolve<T = unknown>(token: Token, from: ModuleRef, chain: Token[] = [], requester?: Token): T {
    const record = this.find(from, token);
    if (!record) {
      const where = requester ? ` of ${nameOf(requester)}` : '';
      throw new Error(
        `Mutant can't resolve dependency ${nameOf(token)}${where} in module ${nameOf(from.type)}. ` +
          `Add it to the module's providers, or import a module that exports it.`,
      );
    }
    return this.instantiate(record, chain) as T;
  }

  private instantiate(record: ProviderRecord, chain: Token[]): unknown {
    if (record.resolved) return record.instance;
    if (chain.includes(record.token)) {
      throw new Error(`Circular dependency: ${[...chain, record.token].map(nameOf).join(' -> ')}`);
    }
    const next = [...chain, record.token];
    if (record.kind === 'factory') {
      const args = (record.inject ?? []).map((t) => this.resolve(t, record.module, next, record.token));
      record.instance = record.factory!(...args);
    } else {
      record.instance = this.construct(record.cls!, record.module, next);
    }
    record.resolved = true;
    return record.instance;
  }

  private construct(cls: new (...args: any[]) => any, from: ModuleRef, chain: Token[]): unknown {
    const types = getMetadata<Token[]>('design:paramtypes', cls);
    const overrides = getMetadata<Record<number, Token>>(META.injectTokens, cls) ?? {};
    if (types === undefined && cls.length > 0) {
      throw new Error(
        `Mutant can't read the constructor parameter types of ${cls.name}. ` +
          `Decorate the class with @Injectable() (or @Controller()) so TypeScript emits them.`,
      );
    }
    const args = Array.from({ length: types?.length ?? 0 }, (_, i) => {
      const token = overrides[i] ?? types![i];
      if (token === undefined || token === Object) {
        throw new Error(`Mutant can't resolve parameter ${i} of ${cls.name}: use @Inject(token) for interfaces and unions.`);
      }
      return this.resolve(token, from, chain, cls);
    });
    return new cls(...args);
  }

  /** Create (and cache) an instance of a class that is not itself registered as a provider,
   *  such as a controller or a guard, resolving its dependencies from `from`. */
  create<T = unknown>(cls: new (...args: any[]) => T, from: ModuleRef): T {
    const registered = this.find(from, cls);
    if (registered) return this.instantiate(registered, []) as T;
    if (!this.adHoc.has(cls)) this.adHoc.set(cls, this.construct(cls, from, [cls]));
    return this.adHoc.get(cls) as T;
  }
}
