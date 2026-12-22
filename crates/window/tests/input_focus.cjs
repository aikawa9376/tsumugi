const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');

class Element {
  constructor() {
    this.isConnected = true;
    this.disabled = false;
    this.readOnly = false;
    this.dataset = {};
    this.style = {};
    this.classList = { add() {}, remove() {} };
  }
  addEventListener() {}
  appendChild() {}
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
  querySelector: () => null,
  addEventListener(kind, act) { (heard[kind] ||= []).push(act); },
  removeEventListener() {},
  hasFocus: () => true,
};
const heard = {}, frames = [], watchers = [], ticks = [];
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
  addEventListener() {},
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
const cursor = new Element();
cursor.getBoundingClientRect = () => ({ left: 40, top: 60 });
draw();
assert.equal(frames.length, 0, 'a page at rest asks for no frame');
document.querySelector = (selector) => selector === '.screen-cursor' ? cursor : null;
page.act();
page.act();
assert.equal(frames.length, 1, 'changes before a frame share it');
draw();
assert.equal(hidden.style.left, '40px', 'the text area sits on the cursor');
assert.equal(frames.length, 0, 'following asks for no further frame');
cursor.getBoundingClientRect = () => ({ left: 40, top: 80 });
for (const act of heard.scroll) act();
draw();
assert.equal(hidden.style.top, '80px', 'a scroll moves the text area with the cursor');
cursor.getBoundingClientRect = () => ({ left: 50, top: 80 });
ticks[0]();
assert.equal(hidden.style.left, '50px', 'a move nothing tells of is found at the next look');
assert.equal(frames.length, 0, 'the look asks for no frame');

// The text area gone is told once, by the run that has the page.
sent.length = 0;
hidden.isConnected = false;
page.act();
draw();
ticks.forEach(act => act?.());
assert.equal(sent.filter(m => m.kind === 'lost').length, 1, 'the text area gone is told once');
