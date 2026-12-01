import { describe, test, expect, beforeEach, mock } from 'bun:test';
import { compute, distance, Direction, identity } from './math.ts';

describe('TypeScript math & test runner', () => {
  let base: number;

  beforeEach(() => {
    base = 10;
  });

  test('sync arithmetic and generics', () => {
    expect(compute(base, 5, 'add')).toBe(15);
    expect(compute(base, 5, 'mul')).toBe(50);
    expect(identity({ ok: true })).toEqual({ ok: true });
    expect(Direction.Up).not.toBe(Direction.Down);
  });

  test('distance calculation', () => {
    expect(distance({ x: 0, y: 0 }, { x: 3, y: 4 })).toBe(5);
  });

  test('async test with resolves and rejects', async () => {
    const asyncVal = Promise.resolve([1, 2, 3]);
    await expect(asyncVal).resolves.toEqual([1, 2, 3]);
    await expect(asyncVal).resolves.toHaveLength(3);

    const failing = Promise.reject(new Error('boom'));
    await expect(failing).rejects.toThrow('boom');
  });

  test('mock function', () => {
    const fn = mock((x: number) => x * 2);
    expect(fn(21)).toBe(42);
    expect(fn.mock.calls).toHaveLength(1);
    expect(fn.mock.calls[0]).toEqual([21]);
  });
});
