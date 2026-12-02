import { defineMetadata, getOwnMetadata } from '../core/metadata.ts';

export type Token = Function | string | symbol;
export type Guard = { canActivate(ctx: ExecutionContext): boolean | Promise<boolean> };
export type GuardRef = Guard | (new (...args: any[]) => Guard);

export interface ExecutionContext {
  req: any;
  res: any;
  params: Record<string, string>;
  query: Record<string, string | string[]>;
  body: unknown;
  /** The controller class and the name of the handler about to run. */
  controller: Function;
  handlerName: string;
}

export interface ClassProvider { provide: Token; useClass: new (...args: any[]) => any }
export interface ValueProvider { provide: Token; useValue: unknown }
export interface FactoryProvider { provide: Token; useFactory: (...args: any[]) => unknown; inject?: Token[] }
export type Provider = (new (...args: any[]) => any) | ClassProvider | ValueProvider | FactoryProvider;

export interface ModuleMetadata {
  imports?: Function[];
  controllers?: Function[];
  providers?: Provider[];
  exports?: Array<Token | Function>;
}

export const META = {
  module: 'mutant:module',
  controller: 'mutant:controller',
  routes: 'mutant:routes',
  params: 'mutant:params',
  injectTokens: 'mutant:inject',
  guards: 'mutant:guards',
  httpCode: 'mutant:httpCode',
} as const;

export interface RouteDef { method: string; path: string; handler: string }
export type ParamKind = 'body' | 'query' | 'param' | 'headers' | 'req' | 'res';
export interface ParamDef { index: number; kind: ParamKind; name?: string }

export function Injectable(): ClassDecorator {
  return () => {};
}

export function Module(metadata: ModuleMetadata): ClassDecorator {
  return (target) => defineMetadata(META.module, metadata, target);
}

export function Controller(prefix = ''): ClassDecorator {
  return (target) => defineMetadata(META.controller, normalizePath(prefix), target);
}

export function normalizePath(path: string): string {
  const trimmed = path.replace(/^\/+|\/+$/g, '');
  return trimmed === '' ? '' : '/' + trimmed;
}

function route(method: string) {
  return (path = ''): MethodDecorator => (proto, key) => {
    const ctor = (proto as any).constructor;
    const routes = getOwnMetadata<RouteDef[]>(META.routes, ctor) ?? [];
    routes.push({ method, path: normalizePath(path), handler: String(key) });
    defineMetadata(META.routes, routes, ctor);
  };
}

export const Get = route('GET');
export const Post = route('POST');
export const Put = route('PUT');
export const Patch = route('PATCH');
export const Delete = route('DELETE');

function paramDecorator(kind: ParamKind) {
  return (name?: string): ParameterDecorator => (proto, key, index) => {
    if (key === undefined) return; // constructor parameters use @Inject
    const ctor = (proto as any).constructor;
    const all = getOwnMetadata<Record<string, ParamDef[]>>(META.params, ctor) ?? {};
    (all[String(key)] ??= []).push({ index, kind, name });
    defineMetadata(META.params, all, ctor);
  };
}

export const Body = paramDecorator('body');
export const Query = paramDecorator('query');
export const Param = paramDecorator('param');
export const Headers = paramDecorator('headers');
export const Req = paramDecorator('req');
export const Res = paramDecorator('res');

/** Overrides the dependency token for a constructor parameter. */
export function Inject(token: Token): ParameterDecorator {
  return (target, key, index) => {
    if (key !== undefined) return;
    const tokens = getOwnMetadata<Record<number, Token>>(META.injectTokens, target as object) ?? {};
    tokens[index] = token;
    defineMetadata(META.injectTokens, tokens, target as object);
  };
}

/** Applies guards to a controller (class decorator) or a single handler (method decorator). */
export function UseGuards(...guards: GuardRef[]): ClassDecorator & MethodDecorator {
  return ((target: object, key?: string | symbol) => {
    const owner = key === undefined ? target : target;
    const existing = getOwnMetadata<GuardRef[]>(META.guards, owner, key) ?? [];
    defineMetadata(META.guards, [...existing, ...guards], owner, key);
  }) as ClassDecorator & MethodDecorator;
}

/** Sets the success status code of a handler (default: 201 for POST, 200 otherwise). */
export function HttpCode(status: number): MethodDecorator {
  return (proto, key) => defineMetadata(META.httpCode, status, proto, key);
}
