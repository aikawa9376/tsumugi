const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');

const events = new Map();
const on = (name, f) => events.set(name, [...(events.get(name) || []), f]);
const fire = (name, event = {}) => (events.get(name) || []).forEach(f => f(event));
const sent = [];
let redraw;
let resized;
let details = [];
const said = { textContent: '', attributes: {}, getAttribute: () => String(Date.UTC(2026, 0, 2, 3, 4)), setAttribute(k, v) { this.attributes[k] = v; } };
let times = [said];
let scrolls = [];
const parent = { postMessage: m => sent.push(m) };
const context = {
  Set, parent, scrollY: 0, innerHeight: 500,
  addEventListener: on,
  requestAnimationFrame: f => f(),
  MutationObserver: class { constructor(f) { redraw = f; } observe() {} },
  ResizeObserver: class { constructor(f) { resized = f; } observe() {} },
  document: {
    addEventListener: on,
    documentElement: { scrollHeight: 2000 },
    querySelector: () => ({
      getAttribute: () => 'initial',
      childNodes: [],
      querySelectorAll: (selector) => (selector.startsWith('time') ? times : details),
    }),
  },
  scrollTo: (x, y) => { context.scrollY = Math.min(y, 1500); scrolls.push(y); },
};
context.window = context;
const node = html => ({ nodeType: 1, outerHTML: html });
context.document.createElement = () => ({
  content: { childNodes: [] },
  set innerHTML(html) { this.content.childNodes = html.split('|').map(node); },
});
vm.runInNewContext(fs.readFileSync(`${__dirname}/../assets/js/conversation-page.js`, 'utf8'), context);
fire('DOMContentLoaded');
assert.equal(scrolls.at(-1), 2000, 'a conversation opens at the latest reply');
assert.notEqual(said.textContent, '', 'a message says when it was said');
assert.ok(said.attributes.title, 'and in full on hover');

// What is drawn after the page loads, as code highlighted or an image read,
// makes it taller: one following the latest reply stays at the bottom.
context.scrollY = 1500;
fire('scroll');
context.document.documentElement.scrollHeight = 2600;
scrolls = [];
resized();
assert.equal(scrolls.at(-1), 2600, 'a conversation that grows keeps following the latest reply');
fire('resize');
assert.equal(scrolls.length, 2, 'a frame resized keeps following the latest reply');
context.document.documentElement.scrollHeight = 2000;

context.scrollY = 300;
fire('scroll');
scrolls = [];
fire('message', { source: parent, data: { tsumugiViewer: 1, markdown: 'updated', conversation: 'first' } });
redraw();
assert.equal(scrolls.at(-1), 2000, 'a different conversation starts at its latest reply');

context.scrollY = 300;
fire('scroll');
scrolls = [];
fire('message', { source: parent, data: { tsumugiViewer: 1, markdown: 'appended', conversation: 'first' } });
context.scrollY = 0;
redraw();
assert.equal(scrolls.at(-1), 300, 'new replies do not move someone reading earlier messages');
scrolls = [];
resized();
fire('resize');
assert.deepEqual(scrolls, [], 'growing does not move someone reading earlier messages');

const detail = { matches: () => true, getAttribute: () => '1', open: true };
fire('toggle', { target: detail });
details = [{ ...detail, open: false }];
redraw();
assert.equal(details[0].open, true, 'expanded progress survives a refresh');
fire('message', { source: parent, data: { tsumugiViewer: 1, markdown: 'cleared', conversation: 'second' } });
redraw();
assert.equal(details[0].open, false, 'a new conversation does not inherit expanded progress');

const raw = '**Original**\n\n```rust\nlet x = 1;\n```';
fire('mousedown');
assert.equal(sent.at(-1).tsumugiConversationFocus, 1, 'clicking the conversation directs reading keys away from the prompt');
fire('click', { target: { closest: () => ({ getAttribute: () => raw }) } });
assert.equal(sent.at(-1).text, raw, 'copy uses original Markdown');

// The transcript may arrive after srcdoc is chosen but before its scripts load.
// A finished session sends no further change to recover the lost update.
const loads = [];
const delivered = [];
let loaded = false;
const frame = {
  contentWindow: { postMessage: m => { if (loaded) delivered.push(m); } },
  addEventListener: (name, f) => { if (name === 'load') loads.push(f); },
};
const updateContext = {
  document: { getElementById: () => frame },
  id: 'conversation', message: { markdown: 'First', conversation: 'session' },
};
const updateScript = fs.readFileSync(`${__dirname}/../assets/js/conversation-update.js`, 'utf8');
vm.runInNewContext(updateScript, updateContext);
updateContext.message = { markdown: 'Latest', conversation: 'session' };
vm.runInNewContext(updateScript, updateContext);
loaded = true;
loads.forEach(f => f());
assert.equal(delivered.at(-1).markdown, 'Latest', 'the latest transcript is replayed when the frame loads');
assert.equal(loads.length, 1, 'updates install one load listener per frame');
updateContext.message = { markdown: 'Appended', conversation: 'session' };
vm.runInNewContext(updateScript, updateContext);
assert.equal(delivered.at(-1).markdown, 'Appended', 'a loaded frame receives updates immediately');
assert.equal(delivered.at(-1).tsumugiViewer, 1);

// A refresh replaces only the blocks that changed: those that came again
// keep their nodes, highlighted code and all, so the page does not flash.
const thread = {
  childNodes: [],
  replaceChild(n, was) { this.childNodes[this.childNodes.indexOf(was)] = n; },
  appendChild(n) { this.childNodes.push(n); },
  removeChild(n) { this.childNodes.splice(this.childNodes.indexOf(n), 1); },
};
context.tsumugiPatch(thread, '<p>a</p>|<p>b</p>');
const [a, b] = thread.childNodes;
a.outerHTML = '<p class="hljs">a</p>';
context.tsumugiPatch(thread, '<p>a</p>|<p>b, more</p>|<p>c</p>');
assert.equal(thread.childNodes[0], a, 'an unchanged block keeps its node even once drawn on');
assert.notEqual(thread.childNodes[1], b, 'a changed block is drawn again');
assert.deepEqual(thread.childNodes.map(n => n.tsumugiSource), ['<p>a</p>', '<p>b, more</p>', '<p>c</p>']);
context.tsumugiPatch(thread, '<p>a</p>');
assert.equal(thread.childNodes.length, 1, 'blocks no longer drawn are taken out');
