const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');

let enter, removed;
const exiting = new Set();
const root = {
  contains: node => node.isConnected,
  addEventListener(name, f) { if (name === 'animationstart') enter = f; },
  querySelectorAll: () => [],
};
const reduce = {matches: false, addEventListener() {}};
vm.runInNewContext(fs.readFileSync(require.resolve('../assets/js/motion.js'), 'utf8'), {
  document: {querySelector: () => root, body: {append: node => exiting.add(node)}},
  matchMedia: () => reduce,
  getComputedStyle: () => ({getPropertyValue: () => '100ms'}),
  ResizeObserver: class { observe() {} unobserve() {} },
  MutationObserver: class {
    constructor(callback) { this.callback = callback; }
    observe(_, options) { if (!options.attributes) removed = this.callback; }
    disconnect() {}
  },
});

function show() {
  const node = {
    classList: ['floating'], isConnected: true, style: {},
    getBoundingClientRect: () => ({x: 1, y: 2, width: 300, height: 200}),
    removeAttribute() {}, querySelectorAll: () => [], querySelector: () => null,
    remove() { exiting.delete(this); },
    animate() {
      this.animation = {cancel() { this.cancelled = true; }};
      return this.animation;
    },
  };
  enter({animationName: 'surface-in', target: node});
  return node;
}
function close(node) {
  node.isConnected = false;
  removed();
}

const first = show();
close(first);
assert.ok(first.inert && exiting.has(first));
const next = show();
assert.ok(first.animation.cancelled);
close(next);
// Web Animations delivers cancellation asynchronously, possibly after
// the replacement has already started its own exit.
first.animation.oncancel();
assert.deepEqual([...exiting], [next]);
next.animation.onfinish();
assert.equal(exiting.size, 0);
reduce.matches = true;
close(show());
assert.equal(exiting.size, 0);

// Endless marks begun at different moments share one clock, so their steps
// fall on the same frames; what plays once keeps its own start.
const played = ['work-breathe', 'work-ripple', 'spin', 'arrive'].map(animationName => ({animationName, startTime: 137}));
enter({animationName: 'work-breathe', target: {getAnimations: () => played}});
assert.deepEqual(played.map(a => a.startTime), [0, 0, 0, 137]);
