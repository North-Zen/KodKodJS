export interface RouteMatch<T> { value: T; params: Record<string, string> }

interface Entry<T> { method: string; segments: string[]; value: T }

/** Matches `METHOD /path/:param` against registered routes, in registration order. */
export class Router<T> {
  private readonly entries: Entry<T>[] = [];

  add(method: string, path: string, value: T): void {
    this.entries.push({ method, segments: split(path), value });
  }

  /** `match` is the route for the method; `allowed` lists methods that match the path. */
  find(method: string, pathname: string): { match?: RouteMatch<T>; allowed: string[] } {
    const parts = split(pathname);
    const allowed: string[] = [];
    for (const entry of this.entries) {
      const params = matchSegments(entry.segments, parts);
      if (!params) continue;
      if (entry.method === method) return { match: { value: entry.value, params }, allowed: [] };
      if (!allowed.includes(entry.method)) allowed.push(entry.method);
    }
    return { allowed };
  }
}

function split(path: string): string[] {
  return path.split('/').filter((s) => s !== '');
}

function matchSegments(pattern: string[], actual: string[]): Record<string, string> | undefined {
  if (pattern.length !== actual.length) return undefined;
  const params: Record<string, string> = {};
  for (let i = 0; i < pattern.length; i++) {
    const p = pattern[i];
    if (p.startsWith(':')) {
      try {
        params[p.slice(1)] = decodeURIComponent(actual[i]);
      } catch {
        return undefined;
      }
    } else if (p !== actual[i]) {
      return undefined;
    }
  }
  return params;
}
