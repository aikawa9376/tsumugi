const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');

const calls = [];
const row = { scrollIntoView: options => calls.push(['row', options]) };
const scope = { scrollIntoView: options => calls.push(['scope', options]) };
let selectedScope = scope;
const document = {
  querySelectorAll: selector => selector === '.dialog.picker-dialog .list-row.selected' ? [row] : [],
  querySelector: selector => selector === '.dialog.picker-dialog .picker-scope.selected' ? selectedScope : null,
};
let frame;
const context = { document, requestAnimationFrame: callback => { frame = callback; } };
const script = fs.readFileSync(require.resolve('../assets/js/picker-scroll.js'), 'utf8');
vm.runInNewContext(script, context);
assert.deepEqual(calls, []);
frame();
assert.equal(calls.length, 2);
assert.equal(calls[0][0], 'row');
assert.equal(calls[0][1].block, 'nearest');
assert.equal(calls[1][0], 'scope');
assert.equal(calls[1][1].block, 'nearest');
assert.equal(calls[1][1].inline, 'nearest');

// Other picker modes have no scope strip.
selectedScope = null;
calls.length = 0;
frame();
assert.deepEqual(calls.map(call => call[0]), ['row']);
