// Demonstrating KodKodJS Async Timer Event Loop
console.log("1. Starting synchronous code");

setTimeout(() => {
  console.log("4. Timeout 100ms executed!");
}, 100);

setTimeout(() => {
  console.log("2. Timeout 10ms executed!");
  setTimeout(() => {
    console.log("3. Nested timeout 20ms executed!");
  }, 20);
}, 10);

console.log("Entering event loop...");
