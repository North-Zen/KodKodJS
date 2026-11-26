// Testing node:fs in KodKodJS
const fs = require('node:fs');
const path = require('node:path');

console.log('=== KodKodJS File System (node:fs) Demo ===');

const testFile = path.join(process.cwd(), 'temp_test_output.txt');
const testData = 'Hello from KodKodJS node:fs! Line 2 data.';

// 1. Sync write
console.log('1. Writing file synchronously...');
fs.writeFileSync(testFile, testData);

// 2. Sync exists
console.log('2. File exists:', fs.existsSync(testFile));

// 3. Sync read
const content = fs.readFileSync(testFile);
console.log('3. Read content:', JSON.stringify(content));

// 4. Sync stat
const stats = fs.statSync(testFile);
console.log('4. Stats:', { isFile: stats.isFile(), size: stats.size });

// 5. Async readFile with callback
console.log('5. Triggering async readFile with callback...');
fs.readFile(testFile, (err, data) => {
  if (err) {
    console.error('Async read error:', err);
    return;
  }
  console.log('6. Async callback received data of length:', data.length);

  // Clean up
  console.log('7. Done! Cleaning up temporary file...');
  fs.writeFileSync(testFile, '');
});

console.log('Main thread finished, entering event loop for async operations...');
