// Testing Module Loader, process, node:path, node:events, and relative require
console.log("=== KodKodJS Module System & Process Demo ===");

// 1. Process global
console.log("process.cwd():", process.cwd());
console.log("process.platform:", process.platform);
console.log("process.version:", process.version);
console.log("process.versions.spidermonkey:", process.versions.spidermonkey);

// 2. Built-in node:path
const path = require("node:path");
console.log("\n--- Testing node:path ---");
console.log("path.join('a', 'b', 'c'):", path.join("a", "b", "c"));
console.log("path.basename('/foo/bar/baz.txt'):", path.basename("/foo/bar/baz.txt"));
console.log("path.extname('/foo/bar/baz.txt'):", path.extname("/foo/bar/baz.txt"));
console.log("path.resolve('.'):", path.resolve("."));

// 3. Built-in node:events
const EventEmitter = require("node:events");
console.log("\n--- Testing node:events ---");
const emitter = new EventEmitter();
emitter.on("greet", (name) => {
  console.log("Event 'greet' received with name:", name);
});
emitter.emit("greet", "KodKodJS Developer");

// 4. Local relative module require
console.log("\n--- Testing local require('./math.js') ---");
try {
  const math = require("./math.js");
  console.log("math.add(20, 22) =", math.add(20, 22));
  console.log("math.multiply(6, 7) =", math.multiply(6, 7));
  console.log("\nAll module checks passed successfully!");
} catch (err) {
  console.error("Require failed:", err && err.message ? err.message : err);
}
