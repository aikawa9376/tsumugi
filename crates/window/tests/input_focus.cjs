const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');

class Element {
  constructor() {
    this.listeners = {};
    this.isConnected = true;
    this.disabled = false;
    this.readOnly = false;
    this.dataset = {};
    this.style = {};
    this.classList = { add() {}, remove() {} };
  }
  addEventListener(kind, act) { (this.listeners[kind] ||= []).push(act); }
  appendChild() {}
  getBoundingClientRect() { return { left: 0, top: 0, right: 0, width: 0, height: 0 }; }
  hasAttribute() { return false; }
  getClientRects() { return [1]; }
  closest(selector) {
    const selectors = selector.split(',').map(part => part.trim());
    if (selectors.includes('.dialog') && this.dialog) return this.dialog;
    if (selectors.includes('[role=dialog]') && this.dialogRole) return this.dialogRole;
    if (selectors.includes('.turn-snapshots')) return this.snapshotPanel ?? null;
    return null;
  }
  focus() { document.activeElement = this; }
}
class HTMLInputElement extends Element {}
class HTMLTextAreaElement extends Element {}
class HTMLSelectElement extends Element {}
const hidden = new HTMLTextAreaElement();
const document = {
  activeElement: hidden,
  body: new Element(),
  getElementById: (id) => id === 'tsumugi-keys' ? hidden : null,
  createElement: () => new Element(),
  createRange: () => ({
    selectNodeContents(e) { this.of = e; },
    getBoundingClientRect() { return this.of.getBoundingClientRect(); },
  }),
  querySelector: () => null,
  querySelectorAll: (selector) => { const e = document.querySelector(selector); return e ? [e] : []; },
  addEventListener(kind, act) { (heard[kind] ||= []).push(act); },
  removeEventListener() {},
  hasFocus: () => true,
};
const heard = {}, onWindow = {}, frames = [], watchers = [], ticks = [];
const sent = [];
const context = {
  document, Element, HTMLInputElement, HTMLTextAreaElement, HTMLSelectElement,
  MutationObserver: class {
    constructor(act) { this.act = act; }
    observe(target) { this.target = target; watchers.push(this); }
    disconnect() { this.target = null; }
  },
  requestAnimationFrame(act) { frames.push(act); },
  setTimeout() {},
  setInterval(act) { ticks.push(act); return ticks.length; },
  clearInterval(id) { ticks[id - 1] = null; },
  dioxus: { send(message) { sent.push(message); } },
  addEventListener(kind, act) { (onWindow[kind] ||= []).push(act); },
  removeEventListener() {},
};
context.window = context;
vm.createContext(context);
vm.runInContext(fs.readFileSync(require.resolve('../assets/js/input.js'), 'utf8'), context);
const take = () => vm.runInContext('take()', context);

// Tab from a field to the submit button must leave Space and Enter to it.
const button = new Element();
button.dialog = new Element();
document.activeElement = button;
take();
assert.equal(document.activeElement, button, 'a dialog button keeps focus');

const annotationButton = new Element();
annotationButton.dialogRole = new Element();
document.activeElement = annotationButton;
take();
assert.equal(document.activeElement, annotationButton, 'an annotation editor button keeps focus');

// A dialog closing or hiding must give the terminal its keys back.
document.activeElement = button;
button.isConnected = false;
take();
assert.equal(document.activeElement, hidden, 'a removed dialog returns focus');
button.isConnected = true;
button.getClientRects = () => [];
document.activeElement = button;
take();
assert.equal(document.activeElement, hidden, 'a hidden dialog returns focus');

const field = new HTMLInputElement();
document.activeElement = field;
take();
assert.equal(document.activeElement, field, 'an editable field keeps focus');
field.disabled = true;
take();
assert.equal(document.activeElement, hidden, 'a disabled field returns focus');
document.activeElement = new Element();
take();
assert.equal(document.activeElement, hidden, 'ordinary page chrome returns focus');

const snapshotButton = new Element();
snapshotButton.tagName = 'BUTTON';
snapshotButton.snapshotPanel = new Element();
document.activeElement = snapshotButton;
take();
assert.equal(document.activeElement, snapshotButton, 'a snapshot button keeps focus');
snapshotButton.disabled = true;
take();
assert.equal(document.activeElement, hidden, 'a disabled snapshot button returns focus');

// MC_ESC taps Control, selects the Latin input source, then sends Escape.
// The input-source key must reach the IME without breaking an app sequence.
const key = (name, code = name, ctrl = false) => {
  const event = {
    key: name, code, ctrlKey: ctrl, altKey: false, shiftKey: false, metaKey: false,
    preventDefault() { this.defaultPrevented = true; },
  };
  context.event = event;
  vm.runInContext('onKey(event, false)', context);
  return event;
};
for (const selector of ['NonConvert', 'Eisu', 'Alphanumeric']) {
  sent.length = 0;
  for (let tap = 0; tap < 2; tap++) {
    key('Control', 'ControlLeft', true);
    assert.equal(key(selector).defaultPrevented, undefined, selector + ' stays with the input method');
    key('Escape');
  }
  assert.deepEqual(sent.filter(m => m.kind === 'key' && m.key !== 'Control').map(m => m.key),
    ['Escape', 'Escape'], selector + ' does not interrupt consecutive Escapes');
}

// The text area follows the cursor as the page changes. At rest it asks for
// no frame: a frame asked for on every frame keeps the whole window awake.
const draw = () => { for (const act of frames.splice(0)) act(); };
const page = watchers.find(w => w.target === document.body);
const at = (left, top, more) => () => ({ left, top, right: left + 8, width: 8, height: 17, ...more });
const cursor = new Element();
cursor.getBoundingClientRect = at(40, 60);
draw();
assert.equal(frames.length, 0, 'a page at rest asks for no frame');
document.querySelector = (selector) => selector.startsWith('.screen-cursor') ? cursor : null;
page.act();
page.act();
assert.equal(frames.length, 1, 'changes before a frame share it');
draw();
assert.equal(hidden.style.left, '40px', 'the text area sits on the cursor');
assert.equal(frames.length, 0, 'following asks for no further frame');
cursor.getBoundingClientRect = at(40, 80);
for (const act of heard.scroll) act();
draw();
assert.equal(hidden.style.top, '80px', 'a scroll moves the text area with the cursor');
cursor.getBoundingClientRect = at(50, 80);
ticks[0]();
assert.equal(hidden.style.left, '50px', 'a move nothing tells of is found at the next look');
assert.equal(frames.length, 0, 'the look asks for no frame');

// The input method is told where the cursor is, and only when that changes:
// WebKit tells it of a caret that moved with a selection, not of a text area
// moved under one.
const carets = () => sent.filter(m => m.kind === 'caret').map(m => [m.x, m.y, m.height]);
const page_draws = () => { page.act(); draw(); };
document.activeElement = hidden;
sent.length = 0;
cursor.getBoundingClientRect = at(100, 200);
page_draws();
page_draws();
assert.deepEqual(carets(), [[100, 200, 17]], 'a cursor that moved is told once');

// Each of these places the text area at once, with no frame between: the
// input method asks where to open as the key comes.
let row = 200;
for (const [kind, heardBy] of [
  ['keydown', onWindow], ['compositionstart', hidden.listeners],
  ['compositionupdate', hidden.listeners], ['beforeinput', hidden.listeners],
  ['focus', hidden.listeners],
]) {
  sent.length = 0;
  row += 17;
  cursor.getBoundingClientRect = at(100, row);
  const event = { key: 'Process', keyCode: 229, isComposing: true, data: 'a', target: hidden, preventDefault() {}, stopPropagation() {} };
  // Only the listener that places is run: the others act on the key.
  heardBy[kind].filter(act => act.name === 'place' || act.name === 'arrived').forEach(act => act(event));
  assert.equal(hidden.style.top, row + 'px', kind + ' places the text area');
  assert.deepEqual(carets(), [[100, row, 17]], kind + ' tells the input method');
  assert.equal(frames.length, 0, kind + ' waits for no frame');
}

// Focus come back has WebKit tell where it last thought the caret was.
sent.length = 0;
hidden.listeners.focus.forEach(act => act.name === 'arrived' && act());
assert.deepEqual(carets(), [[100, row, 17]], 'focus tells the same cursor again');

// A text field has a caret of its own, which WebKit tells of.
sent.length = 0;
const filter = new HTMLInputElement();
document.activeElement = filter;
cursor.getBoundingClientRect = at(100, 900);
page_draws();
assert.deepEqual(carets(), [], 'a text field keeps its own caret');
document.activeElement = hidden;

// A cursor on a screen not shown has no place, and one drawn natively or
// hidden by its program is marked by a caret.
const unseen = new Element(), caret = new Element();
unseen.getClientRects = () => [];
caret.getBoundingClientRect = at(300, 640);
document.querySelectorAll = (selector) => selector === '.screen-cursor, .screen-caret' ? [unseen, caret] : [];
page_draws();
assert.deepEqual([hidden.style.left, hidden.style.top], ['300px', '640px'], 'a caret stands in for the cursor');

// With no cursor, the end of a command line being typed, then the prompt.
document.querySelectorAll = () => [];
const line = new Element(), prompt = new Element();
line.getBoundingClientRect = at(20, 700, { right: 90, width: 70 });
prompt.getBoundingClientRect = at(20, 680);
document.querySelector = (selector) => selector.includes('.vim-cmdline') ? line : selector === '.prompt.focused .prompt-lines' ? prompt : null;
page_draws();
assert.deepEqual([hidden.style.left, hidden.style.top], ['90px', '700px'], 'a command line is typed at its end');
document.querySelector = (selector) => selector === '.prompt.focused .prompt-lines' ? prompt : null;
page_draws();
assert.deepEqual([hidden.style.left, hidden.style.top], ['20px', '680px'], 'a prompt without a cursor is typed in');

hidden.offsetHeight = 17;
prompt.getBoundingClientRect = at(20, 660, { height: 90 });
sent.length = 0;
document.querySelector = (selector) => ['.app-panel.focused .prompt-lines', '.app-panel.focused'].includes(selector)
  ? (selector.endsWith('.prompt-lines') ? prompt : new Element()) : null;
page_draws();
assert.deepEqual(carets(), [[20, 660, 17]], 'text typed over a console goes to its prompt, a line tall');

// Nothing to sit on, or nothing laid out yet, leaves it where it was rather
// than in the window's corner.
sent.length = 0;
const flat = new Element();
document.querySelector = (selector) => selector === '.app-panel.focused' ? flat : null;
page_draws();
document.querySelector = () => null;
page_draws();
assert.deepEqual([hidden.style.left, hidden.style.top], ['20px', '660px'], 'the text area is never sent to the corner');
assert.deepEqual(carets(), [], 'nor is the input method');

// The text area gone is told once, by the run that has the page.
sent.length = 0;
hidden.isConnected = false;
page.act();
draw();
ticks.forEach(act => act?.());
assert.equal(sent.filter(m => m.kind === 'lost').length, 1, 'the text area gone is told once');
