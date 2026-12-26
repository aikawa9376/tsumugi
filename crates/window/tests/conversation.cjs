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
      getAttribute: (name) => name === 'data-conversation' ? 'initial' : name === 'data-earlier' ? '400' : null,
      childNodes: [],
      querySelectorAll: (selector) => selector.startsWith('time') ? times : selector.startsWith('details') ? details : [],
    }),
  },
  scrollTo: (x, y) => { context.scrollY = Math.max(0, Math.min(y, context.document.documentElement.scrollHeight - context.innerHeight)); scrolls.push(y); },
};
context.window = context;
const node = html => ({ nodeType: 1, outerHTML: html, classList: Object.assign(new Set(), { contains(name) { return this.has(name); } }),
  hasAttribute: name => html.includes(name),
  getBoundingClientRect: () => ({ top: 0 }) });
context.document.createElement = () => ({
  content: { childNodes: [] },
  set innerHTML(html) { this.content.childNodes = html.split('|').map(node); },
});
vm.runInNewContext(fs.readFileSync(`${__dirname}/../assets/js/conversation-page.js`, 'utf8'), context);
fire('DOMContentLoaded');
assert.equal(scrolls.at(-1), 2000, 'a conversation opens at the latest reply');
assert.equal(sent.length, 0, 'loading a tail does not ask for history');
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
assert.equal(sent.pop().tsumugiConversationEarlier, 400, 'the initial document carries its next step');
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
details = [{ ...detail, getAttribute: name => name === 'data-progress' ? 'incoming' : 'open' }];
redraw();
assert.equal(details[0].open, true, 'a new incoming message starts open');
details[0].open = false;
fire('toggle', { target: details[0] });
details[0].open = true;
redraw();
assert.equal(details[0].open, false, 'a reader can keep an incoming message folded');

const raw = '**Original**\n\n```rust\nlet x = 1;\n```';
fire('mousedown');
assert.equal(sent.at(-1).tsumugiConversationFocus, 1, 'clicking the conversation directs reading keys away from the prompt');
fire('click', { target: { closest: selector => selector === '[data-conversation-copy]' ? { getAttribute: () => raw } : null } });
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
  querySelectorAll: () => [],
  replaceChild(n, was) { this.childNodes[this.childNodes.indexOf(was)] = n; },
  appendChild(n) { this.childNodes.push(n); },
  removeChild(n) { this.childNodes.splice(this.childNodes.indexOf(n), 1); },
};
context.tsumugiPatch(thread, '<p>a</p>|<p>b</p>');
const [a, b] = thread.childNodes;
assert.ok(!a.classList.has('new'), 'initial history appears immediately');
a.outerHTML = '<p class="hljs">a</p>';
context.tsumugiPatch(thread, '<p>a</p>|<p>b, more</p>|<p>c</p>');
assert.equal(thread.childNodes[0], a, 'an unchanged block keeps its node even once drawn on');
assert.notEqual(thread.childNodes[1], b, 'a changed block is drawn again');
assert.ok(!thread.childNodes[1].classList.has('new'), 'streamed edits stay in place');
assert.ok(thread.childNodes[2].classList.has('new'), 'only appended blocks enter');
assert.deepEqual(thread.childNodes.map(n => n.tsumugiSource), ['<p>a</p>', '<p>b, more</p>', '<p>c</p>']);
context.tsumugiPatch(thread, '<p>a</p>');
assert.equal(thread.childNodes.length, 1, 'blocks no longer drawn are taken out');

fire('click', {
  target: { closest: selector => selector === 'a[data-local-issue]' ? { tsumugiLocalIssue: '19' } : null },
  preventDefault() {},
  stopImmediatePropagation() {},
});
assert.equal(sent.at(-1).tsumugiLocalIssue, '19', 'an issue link asks the window to open the matching issue');

fire('click', {
  target: { closest: selector => selector === 'a[data-session-code]' ? { getAttribute: name => name === 'data-session-code' ? 'f9vu' : null } : null },
  preventDefault() {},
  stopImmediatePropagation() {},
});
assert.equal(sent.at(-1).tsumugiSessionCode, 'f9vu', 'a session code asks the window to show its session');
const before = sent.length;
fire('click', { target: { closest: () => null }, preventDefault() { assert.fail('a word that is no link keeps its click'); } });
assert.equal(sent.length, before, 'a click on a word that is no link asks for nothing');

// The rendered words of a paragraph can be split across Markdown styles.
// Feed those nodes to the same walker the conversation frame uses.
const paragraph = {};
const pre = {};
const text = (data, container = paragraph, excluded = false) => ({
  nodeType: 3, data,
  parentElement: { closest: selector => selector === 'a,pre' ? excluded : container },
  replaceWith(fragment) {
    rendered.splice(rendered.indexOf(this), 1, ...fragment.children.map(child =>
      typeof child === 'string' ? text(child, container) : child));
  },
});
const rendered = [
  text('Read #12 and '),
  text('#19'), // an inline code span in the paragraph
  text(' but '),
  text('foo'), // the preceding bold text still supplies the word boundary
  text('#12 or https://example/#12 or #12word or #111111.'),
  text('#12', pre, true),
  text('#19', paragraph, true), // already linked by Markdown
];
context.NodeFilter = { SHOW_ELEMENT: 1, SHOW_TEXT: 4 };
context.document.createTreeWalker = () => {
  const pending = [...rendered];
  return { nextNode: () => pending.shift() };
};
context.document.createDocumentFragment = () => ({
  children: [],
  append(child) { this.children.push(child); },
});
const createElement = context.document.createElement;
context.document.createElement = tag => tag !== 'a' ? createElement(tag) : {
  nodeType: 1, dataset: {}, tagName: 'A',
  replaceWith(words) { rendered.splice(rendered.indexOf(this), 1, text(words)); },
};
const links = () => rendered.filter(node => node.tsumugiLocalIssue);
const body = { querySelectorAll: links, normalize() {} };
thread.querySelectorAll = () => [body];
fire('message', { source: parent, data: { tsumugiViewer: 1, markdown: '<p>a</p>', issueNumbers: ['12', '19'] } });
context.tsumugiPatch(thread, '<p>a</p>');
assert.deepEqual(links().map(link => link.textContent), ['#12', '#19']);
fire('message', { source: parent, data: { tsumugiViewer: 1, markdown: '<p>a</p>', issueNumbers: [] } });
context.tsumugiPatch(thread, '<p>a</p>');
assert.equal(links().length, 0, 'existing links follow the synced numbers even when the transcript does not change');

fire('click', {
  target: { closest: selector => selector === 'button[data-conversation-picture]' ? { getAttribute: () => '/chart.png' } : null },
  preventDefault() {}, stopImmediatePropagation() {},
});
assert.equal(sent.at(-1).tsumugiConversationPicture, '/chart.png');

vm.runInNewContext(fs.readFileSync(`${__dirname}/../assets/js/viewer-page.js`, 'utf8'), context);
const beforeEnter = sent.length;
fire('keydown', { target: { tagName: 'BUTTON', hasAttribute: name => name === 'data-conversation-picture' }, key: 'Enter' });
assert.equal(sent.length, beforeEnter, 'Enter activates the picture button without forwarding a reading key');

fire('keydown', { target: { tagName: 'BUTTON', hasAttribute: name => name === 'data-conversation-earlier' }, key: 'Enter' });
assert.equal(sent.length, beforeEnter, 'Enter activates the earlier button');

const requests = () => sent.filter(m => m.tsumugiConversationEarlier).map(m => m.tsumugiConversationEarlier);
const earlierButton = '<button data-conversation-earlier>Show earlier messages</button>';
const history = {
  ...thread, childNodes: [], querySelectorAll: () => [],
  insertBefore(n, ref) { this.childNodes.splice(this.childNodes.indexOf(ref), 0, n); },
};
function refresh(conversation, earlier, markdown) {
  fire('message', { source: parent, data: { tsumugiViewer: 1, conversation, earlier, markdown } });
  context.tsumugiPatch(history, markdown);
  redraw();
}
function clickEarlier() {
  fire('click', { target: { closest: selector => selector === '[data-conversation-earlier]' ? {} : null },
    preventDefault() {}, stopImmediatePropagation() {} });
}
const recent = earlierButton + '|<details data-progress="run-300"></details>';
refresh('long', 400, recent);
fire('scroll');
assert.deepEqual(requests(), [], 'opening at the latest reply does not read back');
context.scrollY = 300;
fire('scroll');
assert.deepEqual(requests(), [400], 'scrolling up to 300px asks for more');
fire('scroll');
clickEarlier();
assert.deepEqual(requests(), [400], 'the same step is asked only once');
const anchor = history.childNodes[1];
anchor.getBoundingClientRect = () => ({ top: history.childNodes.indexOf(anchor) * 180 - context.scrollY });
anchor.outerHTML = '<details open></details>';
const fold = { ...detail, getAttribute: () => 'run-300', open: true };
details = [fold];
fire('toggle', { target: fold });
refresh('long', 800, earlierButton + '|<p>old</p>|' + anchor.tsumugiSource);
assert.equal(history.childNodes[2], anchor);
assert.ok(!history.childNodes[1].classList.has('new'));
assert.equal(fold.open, true);
assert.equal(context.scrollY, 480, 'reading position follows the retained node');
context.scrollY = 0;
fire('scroll');
context.scrollY = 1500;
fire('scroll');
refresh('long', null, '<p>first</p>|<p>old</p>|' + anchor.tsumugiSource);
assert.equal(history.childNodes[2], anchor);
assert.equal(context.scrollY, 1500, 'returning to the bottom resumes following');
context.scrollY = 0;
fire('scroll');
clickEarlier();
assert.deepEqual(requests(), [400, 800], 'reading stops at the beginning');
context.document.documentElement.scrollHeight = 400;
refresh('short', 400, recent);
fire('scroll');
assert.deepEqual(requests(), [400, 800], 'a short tail waits for intent');
clickEarlier();
clickEarlier();
refresh('another', 400, recent);
fire('wheel', { deltaY: -1 });
fire('wheel', { deltaY: -1 });
assert.deepEqual(requests(), [400, 800, 400, 400], 'click and upward wheel work on short tails, reset per conversation');
refresh('another', 800, earlierButton + '|<p>old</p>|<p>older work</p>|<details data-progress="run-180"></details>');
assert.ok(history.childNodes.every(n => !n.classList.has('new')),
  'a single folded run that grows across the cut is still history');
