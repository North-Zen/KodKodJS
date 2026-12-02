import http from 'node:http';
import { Container, type ModuleRef } from '../core/container.ts';
import { getMetadata, getOwnMetadata } from '../core/metadata.ts';
import {
  META,
  normalizePath,
  type ExecutionContext,
  type Guard,
  type GuardRef,
  type ParamDef,
  type RouteDef,
} from '../common/decorators.ts';
import { BadRequestException, ForbiddenException, HttpException, NotFoundException } from '../common/errors.ts';
import { Router } from './router.ts';

export type Middleware = (req: any, res: any, next: (err?: unknown) => void) => void | Promise<void>;

export interface ApplicationOptions {
  /** Maximum request body size in bytes (default 1 MiB). Larger bodies get a 413. */
  maxBodyBytes?: number;
  /** Set to false to silence logging of unexpected errors. */
  logErrors?: boolean;
}

interface Handler {
  controllerType: Function;
  instance: any;
  module: ModuleRef;
  handlerName: string;
  params: ParamDef[];
  guards: GuardRef[];
  status: number;
  method: string;
}

export class Application {
  private readonly container: Container;
  private readonly router = new Router<Handler>();
  private readonly middlewares: Middleware[] = [];
  private readonly globalGuards: GuardRef[] = [];
  private readonly maxBodyBytes: number;
  private readonly logErrors: boolean;
  server: any;

  constructor(rootModule: Function, options: ApplicationOptions = {}) {
    this.maxBodyBytes = options.maxBodyBytes ?? 1024 * 1024;
    this.logErrors = options.logErrors ?? true;
    this.container = new Container(rootModule);
    for (const ref of this.container.modules.values()) {
      for (const controller of ref.meta.controllers ?? []) this.registerController(ref, controller);
    }
  }

  /** Resolve a provider from the root module (useful in tests and bootstrap code). */
  get<T = unknown>(token: Function | string | symbol): T {
    return this.container.resolve<T>(token, this.container.modules.get(this.container.root)!);
  }

  use(middleware: Middleware): this {
    this.middlewares.push(middleware);
    return this;
  }

  useGlobalGuards(...guards: GuardRef[]): this {
    this.globalGuards.push(...guards);
    return this;
  }

  private registerController(ref: ModuleRef, controller: Function): void {
    const prefix = getMetadata<string>(META.controller, controller);
    if (prefix === undefined) {
      throw new Error(`${controller.name} is listed in controllers but has no @Controller() decorator`);
    }
    const instance = this.container.create(controller as any, ref);
    const routes = getOwnMetadata<RouteDef[]>(META.routes, controller) ?? [];
    const paramsByHandler = getOwnMetadata<Record<string, ParamDef[]>>(META.params, controller) ?? {};
    const classGuards = getOwnMetadata<GuardRef[]>(META.guards, controller) ?? [];
    for (const route of routes) {
      const proto = controller.prototype;
      const methodGuards = getOwnMetadata<GuardRef[]>(META.guards, proto, route.handler) ?? [];
      const status = getOwnMetadata<number>(META.httpCode, proto, route.handler) ?? (route.method === 'POST' ? 201 : 200);
      this.router.add(route.method, normalizePath(prefix + route.path) || '/', {
        controllerType: controller,
        instance,
        module: ref,
        handlerName: route.handler,
        params: [...(paramsByHandler[route.handler] ?? [])].sort((a, b) => a.index - b.index),
        guards: [...classGuards, ...methodGuards],
        status,
        method: route.method,
      });
    }
  }

  /** The request listener, usable with any `node:http` server. */
  readonly handle = async (req: any, res: any): Promise<void> => {
    try {
      await this.runMiddlewares(req, res);
      if (res.writableEnded) return;
      await this.dispatch(req, res);
    } catch (err) {
      this.sendError(res, err);
    }
  };

  private async runMiddlewares(req: any, res: any): Promise<void> {
    for (const mw of this.middlewares) {
      await new Promise<void>((resolve, reject) => {
        let called = false;
        const next = (err?: unknown) => {
          called = true;
          err ? reject(err) : resolve();
        };
        Promise.resolve(mw(req, res, next)).then(
          () => { if (!called && res.writableEnded) resolve(); },
          reject,
        );
      });
      if (res.writableEnded) return;
    }
  }

  private async dispatch(req: any, res: any): Promise<void> {
    const url = new URL(req.url ?? '/', 'http://localhost');
    const method = String(req.method ?? 'GET').toUpperCase();
    const { match, allowed } = this.router.find(method, url.pathname);
    if (!match) {
      if (allowed.length > 0) {
        res.setHeader('allow', allowed.join(', '));
        throw new HttpException(405, `Method ${method} not allowed on ${url.pathname}`);
      }
      throw new NotFoundException(`Cannot ${method} ${url.pathname}`);
    }
    const handler = match.value;
    const query = parseQuery(url.searchParams);
    const needsBody = handler.params.some((p) => p.kind === 'body') || this.guardsMayReadBody(handler);
    const body = needsBody ? await this.readBody(req) : undefined;
    const ctx: ExecutionContext = {
      req,
      res,
      params: match.params,
      query,
      body,
      controller: handler.controllerType,
      handlerName: handler.handlerName,
    };
    for (const ref of [...this.globalGuards, ...handler.guards]) {
      const guard = this.resolveGuard(ref, handler.module);
      if ((await guard.canActivate(ctx)) !== true) throw new ForbiddenException();
    }
    const args = handler.params.map((p) => this.argument(p, ctx, req, res));
    const result = await handler.instance[handler.handlerName](...args);
    if (res.writableEnded || res.headersSent) return;
    this.sendResult(res, handler.status, result);
  }

  // Guards run before the handler and may inspect ctx.body, so read it for any guarded route.
  private guardsMayReadBody(handler: Handler): boolean {
    return this.globalGuards.length + handler.guards.length > 0 && handler.method !== 'GET';
  }

  private resolveGuard(ref: GuardRef, module: ModuleRef): Guard {
    return typeof ref === 'function' ? this.container.create(ref as any, module) : ref;
  }

  private argument(p: ParamDef, ctx: ExecutionContext, req: any, res: any): unknown {
    switch (p.kind) {
      case 'body':
        return p.name ? (ctx.body as any)?.[p.name] : ctx.body;
      case 'query':
        return p.name ? ctx.query[p.name] : ctx.query;
      case 'param':
        return p.name ? ctx.params[p.name] : ctx.params;
      case 'headers':
        return p.name ? req.headers[p.name.toLowerCase()] : req.headers;
      case 'req':
        return req;
      case 'res':
        return res;
    }
  }

  private async readBody(req: any): Promise<unknown> {
    const chunks: any[] = [];
    let size = 0;
    await new Promise<void>((resolve, reject) => {
      req.on('data', (c: any) => {
        size += c.length;
        if (size > this.maxBodyBytes) reject(new HttpException(413, 'Payload Too Large'));
        else chunks.push(c);
      });
      req.on('end', resolve);
      req.on('error', reject);
    });
    if (size === 0) return undefined;
    const text = Buffer.concat(chunks).toString('utf8');
    const type = String(req.headers['content-type'] ?? '');
    if (type.includes('application/json')) {
      try {
        return JSON.parse(text);
      } catch {
        throw new BadRequestException('Invalid JSON body');
      }
    }
    if (type.includes('application/x-www-form-urlencoded')) return parseQuery(new URLSearchParams(text));
    return text;
  }

  private sendResult(res: any, status: number, result: unknown): void {
    res.statusCode = status;
    if (result === undefined || result === null) {
      res.end();
    } else if (typeof result === 'string') {
      res.setHeader('content-type', 'text/plain; charset=utf-8');
      res.end(result);
    } else if (result instanceof Uint8Array) {
      res.setHeader('content-type', 'application/octet-stream');
      res.end(result);
    } else {
      res.setHeader('content-type', 'application/json; charset=utf-8');
      res.end(JSON.stringify(result));
    }
  }

  private sendError(res: any, err: unknown): void {
    if (res.writableEnded || res.headersSent) {
      if (!res.writableEnded) res.end();
      return;
    }
    let status = 500;
    let body: Record<string, unknown> = { statusCode: 500, message: 'Internal Server Error' };
    if (err instanceof HttpException) {
      status = err.status;
      body = err.toBody();
    } else if (this.logErrors) {
      console.error('[mutant] unhandled error:', err instanceof Error ? err.stack ?? err.message : err);
    }
    res.statusCode = status;
    res.setHeader('content-type', 'application/json; charset=utf-8');
    res.end(JSON.stringify(body));
  }

  listen(port = 3000, host?: string): Promise<Application> {
    return new Promise((resolve) => {
      this.server = http.createServer(this.handle);
      const done = () => resolve(this);
      host ? this.server.listen(port, host, done) : this.server.listen(port, done);
    });
  }

  /** The port the server is actually listening on (useful with `listen(0)`). */
  get port(): number | undefined {
    return this.server?.address()?.port;
  }

  close(): Promise<void> {
    return new Promise((resolve) => (this.server ? this.server.close(() => resolve()) : resolve()));
  }
}

function parseQuery(params: URLSearchParams): Record<string, string | string[]> {
  const out: Record<string, string | string[]> = {};
  for (const [key, value] of params) {
    const prev = out[key];
    out[key] = prev === undefined ? value : Array.isArray(prev) ? [...prev, value] : [prev, value];
  }
  return out;
}
