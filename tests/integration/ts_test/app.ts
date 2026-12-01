import path from 'node:path';
import { compute, distance, Direction, identity, type Point } from './math.ts';

async function main(): Promise<void> {
  const p1: Point = { x: 0, y: 0 };
  const p2: Point = identity<Point>({ x: 3, y: 4 });
  const dist = distance(p1, p2);
  const sum = compute(10, 20, 'add');
  const prod = compute(6, 7, 'mul');
  const joined = path.join('examples', 'ts_test', 'app.ts');

  await new Promise((resolve) => setTimeout(resolve, 10));

  console.log('dist:', dist);
  console.log('sum:', sum, 'prod:', prod);
  console.log('direction:', Direction.Up, Direction[Direction.Up]);
  console.log('path:', joined);
}

await main();
