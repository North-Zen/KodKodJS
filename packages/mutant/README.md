# Mutant

A decorator-based web framework for KodKodJS, built directly on `node:http` (no Express layer).
Modules, dependency injection, controllers, guards, and middleware, in a few hundred lines of TypeScript.

> **Status: experimental.** It is covered by `kod test packages/mutant`, but it has not been used for real
> workloads, and it is not an API-compatible NestJS clone.

```ts
import { MutantFactory, Module, Controller, Injectable, Get, Post, Param, Body } from './src/index.ts';

@Injectable()
class Cats {
  private cats = [{ id: '1', name: 'Tom' }];
  find(id: string) { return this.cats.find((c) => c.id === id); }
  add(name: string) { const cat = { id: String(this.cats.length + 1), name }; this.cats.push(cat); return cat; }
}

@Controller('cats')
class CatsController {
  constructor(private readonly cats: Cats) {}
  @Get(':id') one(@Param('id') id: string) { return this.cats.find(id); }
  @Post() create(@Body('name') name: string) { return this.cats.add(name); }
}

@Module({ controllers: [CatsController], providers: [Cats] })
class AppModule {}

const app = MutantFactory.create(AppModule);
await app.listen(3000);
```

## What is included

| Area | API |
| :--- | :--- |
| Modules and DI | `@Module({ imports, controllers, providers, exports })`, `@Injectable()`, `@Inject(token)`, class / `useClass` / `useValue` / `useFactory` providers, singleton scope, module-scoped visibility through `exports`, circular dependency detection |
| Routing | `@Controller(prefix)`, `@Get` `@Post` `@Put` `@Patch` `@Delete`, `:param` segments, 404 and 405 (with `Allow`) responses |
| Parameters | `@Param`, `@Query`, `@Body` (JSON, form, text), `@Headers`, `@Req`, `@Res` |
| Responses | `@HttpCode(n)` (default 201 for POST), automatic JSON / text / binary serialization |
| Guards and middleware | `@UseGuards(...)` on classes or handlers, `app.useGlobalGuards(...)`, `app.use((req, res, next) => ...)` |
| Errors | `HttpException` and friends map to JSON; unexpected errors become a generic 500 without leaking details; body size limit (default 1 MiB) returns 413 |

## How it relies on the runtime

- Legacy TypeScript decorators with `emitDecoratorMetadata` (enabled in KodKodJS's transpiler).
- A small `Reflect.metadata` implementation (`src/core/metadata.ts`) that stores `design:paramtypes`,
  so no `reflect-metadata` dependency is needed.

## Not included yet

Pipes (validation / transformation), interceptors, exception filters, request-scoped providers, async
providers, lifecycle hooks, and OpenAPI generation.
