export interface Point {
  x: number;
  y: number;
}

export type Operation = 'add' | 'mul';

export enum Direction {
  Up = 1,
  Down,
  Left,
  Right,
}

export function identity<T>(value: T): T {
  return value;
}

export function compute(a: number, b: number, op: Operation = 'add'): number {
  return op === 'add' ? a + b : a * b;
}

export function distance(p1: Point, p2: Point): number {
  const dx = p2.x - p1.x;
  const dy = p2.y - p1.y;
  return Math.sqrt(dx * dx + dy * dy);
}
