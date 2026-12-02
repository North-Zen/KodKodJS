import { describe, test, expect, afterEach } from 'bun:test';
import {
  MutantFactory, Module, Controller, Injectable, Inject, Get, Post, Delete, HttpCode,
  Body, Query, Param, Headers, Res, UseGuards, NotFoundException, HttpException,
  type ExecutionContext, type Application,
} from '../src/index.ts';

let app: Application | undefined;
afterEach(async () => {
  await app?.close();
  app = undefined;
});

async function start(root: Function, options?: any): Promise<string> {
  app = MutantFactory.create(root, { logErrors: false, ...options });
  await app.listen(0, '127.0.0.1');
  return `http://127.0.0.1:${app.port}`;
}

describe('dependency injection', () => {
  test('injects by constructor type and shares singletons', () => {
    @Injectable() class Repo { items = ['a']; }
    @Injectable() class Service { constructor(public repo: Repo) {} }
    @Injectable() class Other { constructor(public repo: Repo) {} }
    @Module({ providers: [Repo, Service, Other] }) class AppModule {}
    app = MutantFactory.create(AppModule);
    const service = app.get<Service>(Service);
    expect(service.repo.items).toEqual(['a']);
    expect(service.repo).toBe(app.get<Other>(Other).repo);
  });

  test('supports @Inject tokens, useValue and useFactory', () => {
    @Injectable() class Service {
      constructor(@Inject('CONFIG') public config: { name: string }, @Inject('GREETING') public greeting: string) {}
    }
    @Module({
      providers: [
        Service,
        { provide: 'CONFIG', useValue: { name: 'mutant' } },
        { provide: 'GREETING', useFactory: (c: { name: string }) => `hi ${c.name}`, inject: ['CONFIG'] },
      ],
    })
    class AppModule {}
    app = MutantFactory.create(AppModule);
    const service = app.get<Service>(Service);
    expect(service.config.name).toBe('mutant');
    expect(service.greeting).toBe('hi mutant');
  });

  test('providers are visible across modules only through exports', () => {
    @Injectable() class Secret { value = 1; }
    @Injectable() class Shared { value = 2; }
    @Module({ providers: [Secret, Shared], exports: [Shared] }) class LibModule {}
    @Injectable() class UsesShared { constructor(public shared: Shared) {} }
    @Module({ imports: [LibModule], providers: [UsesShared] }) class OkModule {}
    app = MutantFactory.create(OkModule);
    expect(app.get<UsesShared>(UsesShared).shared.value).toBe(2);

    @Injectable() class UsesSecret { constructor(public secret: Secret) {} }
    @Module({ imports: [LibModule], providers: [UsesSecret] }) class BadModule {}
    const bad = MutantFactory.create(BadModule);
    expect(() => bad.get(UsesSecret)).toThrow(/can't resolve dependency Secret of UsesSecret/);
  });

  test('reports circular dependencies and missing @Injectable', () => {
    @Injectable() class A { constructor(@Inject('B') public b: unknown) {} }
    @Injectable() class B { constructor(@Inject('A') public a: unknown) {} }
    @Module({ providers: [{ provide: 'A', useClass: A }, { provide: 'B', useClass: B }] }) class CycleModule {}
    const cyc = MutantFactory.create(CycleModule);
    expect(() => cyc.get('A')).toThrow(/Circular dependency/);

    class Plain { constructor(public x: number) {} }
    @Module({ providers: [Plain] }) class PlainModule {}
    const plain = MutantFactory.create(PlainModule);
    expect(() => plain.get(Plain)).toThrow(/@Injectable/);
  });
});

describe('http routing', () => {
  @Injectable() class CatsService {
    cats = [{ id: '1', name: 'Tom' }];
    find(id: string) { return this.cats.find((c) => c.id === id); }
    add(name: string) { const cat = { id: String(this.cats.length + 1), name }; this.cats.push(cat); return cat; }
  }

  class AuthGuard {
    canActivate(ctx: ExecutionContext) { return ctx.req.headers['x-token'] === 'secret'; }
  }

  @Controller('cats')
  class CatsController {
    constructor(private readonly cats: CatsService) {}
    @Get() list(@Query('limit') limit?: string) { return limit ? this.cats.cats.slice(0, Number(limit)) : this.cats.cats; }
    @Get(':id') one(@Param('id') id: string) {
      const cat = this.cats.find(id);
      if (!cat) throw new NotFoundException(`Cat ${id} not found`);
      return cat;
    }
    @Post() create(@Body('name') name: string) { return this.cats.add(name); }
    @Post('teapot') @HttpCode(418) teapot() { return 'short and stout'; }
    @Delete(':id') @UseGuards(AuthGuard) remove(@Param('id') id: string) { return { removed: id }; }
    @Get('raw/echo') raw(@Headers('x-demo') demo: string, @Res() res: any) { res.statusCode = 202; res.end('raw:' + demo); }
    @Get('boom/now') boom() { throw new Error('secret internals'); }
    @Get('teapot/custom') custom() { throw new HttpException(409, { message: 'custom', code: 'E_CUSTOM' }); }
  }

  @Module({ controllers: [CatsController], providers: [CatsService] })
  class AppModule {}

  test('serves params, query and JSON bodies with default status codes', async () => {
    const base = await start(AppModule);
    const list = await fetch(`${base}/cats`);
    expect(list.status).toBe(200);
    expect(await list.json()).toEqual([{ id: '1', name: 'Tom' }]);

    const created = await fetch(`${base}/cats`, {
      method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ name: 'Kit' }),
    });
    expect(created.status).toBe(201);
    expect(await created.json()).toEqual({ id: '2', name: 'Kit' });

    expect(await (await fetch(`${base}/cats/2`)).json()).toEqual({ id: '2', name: 'Kit' });
    expect(await (await fetch(`${base}/cats?limit=1`)).json()).toEqual([{ id: '1', name: 'Tom' }]);

    const teapot = await fetch(`${base}/cats/teapot`, { method: 'POST' });
    expect(teapot.status).toBe(418);
    expect(await teapot.text()).toBe('short and stout');
  });

  test('maps errors to JSON responses without leaking internals', async () => {
    const base = await start(AppModule);
    const missing = await fetch(`${base}/cats/99`);
    expect(missing.status).toBe(404);
    expect(await missing.json()).toEqual({ statusCode: 404, message: 'Cat 99 not found', error: 'Not Found' });

    const unknown = await fetch(`${base}/nope`);
    expect(unknown.status).toBe(404);

    const wrongMethod = await fetch(`${base}/cats/1`, { method: 'PUT' });
    expect(wrongMethod.status).toBe(405);
    expect(wrongMethod.headers.get('allow')).toContain('GET');

    const boom = await fetch(`${base}/cats/boom/now`);
    expect(boom.status).toBe(500);
    const text = await boom.text();
    expect(text).toContain('Internal Server Error');
    expect(text).not.toContain('secret internals');

    const custom = await fetch(`${base}/cats/teapot/custom`);
    expect(custom.status).toBe(409);
    expect(await custom.json()).toEqual({ statusCode: 409, message: 'custom', code: 'E_CUSTOM' });

    const badJson = await fetch(`${base}/cats`, {
      method: 'POST', headers: { 'content-type': 'application/json' }, body: '{not json',
    });
    expect(badJson.status).toBe(400);
  });

  test('guards allow or reject requests', async () => {
    const base = await start(AppModule);
    const denied = await fetch(`${base}/cats/1`, { method: 'DELETE' });
    expect(denied.status).toBe(403);
    const allowed = await fetch(`${base}/cats/1`, { method: 'DELETE', headers: { 'x-token': 'secret' } });
    expect(allowed.status).toBe(200);
    expect(await allowed.json()).toEqual({ removed: '1' });
  });

  test('@Res handlers write the response themselves', async () => {
    const base = await start(AppModule);
    const res = await fetch(`${base}/cats/raw/echo`, { headers: { 'x-demo': 'yes' } });
    expect(res.status).toBe(202);
    expect(await res.text()).toBe('raw:yes');
  });

  test('middleware runs before routing and can end the request', async () => {
    @Controller() class Ping { @Get('ping') ping() { return { pong: true }; } }
    @Module({ controllers: [Ping] }) class PingModule {}
    app = MutantFactory.create(PingModule, { logErrors: false });
    app.use((req, res, next) => {
      if (req.url === '/blocked') { res.statusCode = 401; res.end('no'); return; }
      res.setHeader('x-served-by', 'mutant');
      next();
    });
    await app.listen(0, '127.0.0.1');
    const base = `http://127.0.0.1:${app.port}`;
    const ok = await fetch(`${base}/ping`);
    expect(ok.headers.get('x-served-by')).toBe('mutant');
    expect(await ok.json()).toEqual({ pong: true });
    const blocked = await fetch(`${base}/blocked`);
    expect(blocked.status).toBe(401);
    expect(await blocked.text()).toBe('no');
  });

  test('rejects request bodies above the configured limit', async () => {
    @Controller() class Upload { @Post('up') up(@Body() body: unknown) { return { ok: true }; } }
    @Module({ controllers: [Upload] }) class UploadModule {}
    const base = await start(UploadModule, { maxBodyBytes: 16 });
    const res = await fetch(`${base}/up`, {
      method: 'POST', headers: { 'content-type': 'text/plain' }, body: 'x'.repeat(1000),
    });
    expect(res.status).toBe(413);
  });
});
