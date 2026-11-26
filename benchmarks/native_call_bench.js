// Benchmark Native Bridge Call Overhead
console.log("=== KodKodJS Native Bridge Overhead Benchmark ===");

const ITERATIONS = 10_000_000;

// Warm-up
for (let i = 0; i < 100_000; i++) {
  __kod_bench_noop();
  __kod_bench_add(i, 1);
}

// Benchmark 1: JS pure function (baseline)
function jsAdd(a, b) {
  return a + b;
}
const startJs = performance.now();
for (let i = 0; i < ITERATIONS; i++) {
  jsAdd(i, 1);
}
const endJs = performance.now();
const jsDurationMs = endJs - startJs;
const jsNsPerCall = (jsDurationMs * 1_000_000) / ITERATIONS;
const jsOpsPerSec = (ITERATIONS / (jsDurationMs / 1000));

console.log(`Pure JS add:         ${jsDurationMs.toFixed(2)} ms | ${jsNsPerCall.toFixed(2)} ns/call | ${(jsOpsPerSec / 1_000_000).toFixed(2)} M ops/sec`);

// Benchmark 2: Native no-op call (SpiderMonkey JSNative boundary crossing overhead)
const startNoop = performance.now();
for (let i = 0; i < ITERATIONS; i++) {
  __kod_bench_noop();
}
const endNoop = performance.now();
const noopDurationMs = endNoop - startNoop;
const noopNsPerCall = (noopDurationMs * 1_000_000) / ITERATIONS;
const noopOpsPerSec = (ITERATIONS / (noopDurationMs / 1000));

console.log(`Native noop():        ${noopDurationMs.toFixed(2)} ms | ${noopNsPerCall.toFixed(2)} ns/call | ${(noopOpsPerSec / 1_000_000).toFixed(2)} M ops/sec`);

// Benchmark 3: Native add(a, b) call (with parameter passing and int return)
const startAdd = performance.now();
for (let i = 0; i < ITERATIONS; i++) {
  __kod_bench_add(i, 1);
}
const endAdd = performance.now();
const addDurationMs = endAdd - startAdd;
const addNsPerCall = (addDurationMs * 1_000_000) / ITERATIONS;
const addOpsPerSec = (ITERATIONS / (addDurationMs / 1000));

console.log(`Native add(a, b):     ${addDurationMs.toFixed(2)} ms | ${addNsPerCall.toFixed(2)} ns/call | ${(addOpsPerSec / 1_000_000).toFixed(2)} M ops/sec`);
