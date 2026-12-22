// Off macOS the page pastes and copies with Super, which WebKitGTK reports as
// a key of its own rather than as `metaKey`, and with the Insert keys.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');

class Target {
  constructor() { this.listeners = []; }
  addEventListener(type, f, capture) { this.listeners.push({ type, f, capture: !!capture }); }
  fire(type, event, capture) {
    for (const l of this.listeners) {
      if (l.type === type && l.capture === capture && !event.stopped) l.f(event);
    }
  }
}
class Element extends Target {
  constructor() {
    super();
    this.isConnected = true;
    this.disabled = false;
    this.readOnly = false;
    this.dataset = {};
    this.style = {};
    this.classList = { add() {}, remove() {} };
  }
  appendChild() {}
  hasAttribute() { return false; }
  getClientRects() { return [1]; }
  closest() { return null; }
  focus() { document.activeElement = this; }
  blur() {}
}
class HTMLInputElement extends Element {
  constructor() {
    super();
    this.value = '';
    this.selectionStart = 0;
    this.selectionEnd = 0;
  }
  select() { this.selectionStart = 0; this.selectionEnd = this.value.length; }
}
class HTMLTextAreaElement extends Element {}
class HTMLSelectElement extends Element {}
const hidden = new HTMLTextAreaElement();
const commands = [];
const ran = () => JSON.parse(JSON.stringify(commands));
const document = Object.assign(new Target(), {
  activeElement: hidden,
  body: new Element(),
  getElementById: (id) => id === 'tsumugi-keys' ? hidden : null,
  createElement: () => new Element(),
  querySelector: () => null,
  querySelectorAll: () => [],
  hasFocus: () => true,
  execCommand(...args) { commands.push(args); return true; },
});
const sent = [];
const window = new Target();
Object.assign(window, {
  document, Element, HTMLInputElement, HTMLTextAreaElement, HTMLSelectElement,
  MutationObserver: class { observe() {} },
  requestAnimationFrame() {},
  setInterval() { return 1; },
  clearInterval() {},
  setTimeout() {},
  performance: { now: () => 0 },
  dioxus: { send(message) { sent.push(message); } },
  tsumugiHeld: [],
  tsumugiEditing: {
    'Cmd+v': 'paste', 'Ctrl+V': 'paste', 'Shift+Insert': 'paste', 'Cmd+c': 'copy',
    'Ctrl+Insert': 'copy', 'Cmd+x': 'cut', 'Cmd+a': 'select_all',
  },
});
window.window = window;
vm.createContext(window);
vm.runInContext(fs.readFileSync(require.resolve('../assets/js/input.js'), 'utf8'), window);

// A key as WebKit dispatches it: captured on the window, at its target, and
// bubbled back to the window.
const press = (type, key, code, mods = {}) => {
  const target = document.activeElement;
  const event = {
    type, key, code, target, keyCode: 0, isComposing: false, repeat: false,
    ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...mods,
    preventDefault() { this.defaultPrevented = true; },
    stopPropagation() { this.stopped = true; },
  };
  window.fire(type, event, true);
  target.fire(type, event, false);
  window.fire(type, event, false);
  return event;
};
const down = (key, code, mods) => press('keydown', key, code, mods);
const up = (key, code, mods) => press('keyup', key, code, mods);
// Read back as plain values: what the page sends was made in its own realm.
const plain = (v) => JSON.parse(JSON.stringify(v));
const edits = () => plain(sent.filter((m) => m.kind === 'edit' || m.kind === 'copy'));
const keys = () => plain(sent.filter((m) => m.kind === 'key' || m.kind === 'text'));

// Super held, the letter after it comes with no modifier at all.
sent.length = 0;
down('Super', 'OSLeft');
const v = down('v', 'KeyV');
assert.equal(v.defaultPrevented, true, 'Super+V types no v');
assert.deepEqual(edits(), [{ kind: 'edit', edit: 'paste' }], 'Super+V pastes');
down('c', 'KeyC');
assert.deepEqual(edits().at(-1), { kind: 'edit', edit: 'copy' }, 'Super+C copies');
// Super with another key is a Command key, never typed.
const q = down('q', 'KeyQ');
assert.equal(q.defaultPrevented, true, 'Super+Q types no q');
assert.deepEqual(keys(), [{ kind: 'key', key: 'q', ctrl: false, alt: false, shift: false, meta: true }],
  'Super+Q reaches the window as Command and Super alone as nothing');
up('Super', 'OSLeft');
sent.length = 0;
down('v', 'KeyV');
assert.deepEqual(edits(), [], 'v after Super is let go is typed');

// The Insert keys paste and copy as X11 programs do, and Ctrl with Shift as
// terminals there do; Ctrl alone is Vim's.
sent.length = 0;
down('Insert', 'Insert', { shiftKey: true });
down('Insert', 'Insert', { ctrlKey: true });
down('V', 'KeyV', { ctrlKey: true, shiftKey: true });
down('v', 'KeyV', { ctrlKey: true });
assert.deepEqual(edits(), [
  { kind: 'edit', edit: 'paste' }, { kind: 'edit', edit: 'copy' }, { kind: 'edit', edit: 'paste' },
]);
assert.deepEqual(keys(), [{ kind: 'key', key: 'v', ctrl: true, alt: false, shift: false }], 'Ctrl+V stays Vim\'s');
sent.length = 0;
assert.deepEqual(keys(), [], 'the Insert keys reach no binding');

// Super let go while the window is away is not held when it comes back.
down('Super', 'OSLeft');
window.fire('blur', {}, false);
sent.length = 0;
down('v', 'KeyV');
assert.deepEqual(edits(), [], 'Super is let go with the window');

// A text field pastes what the window reads, and copies its own selection.
const field = new HTMLInputElement();
field.value = 'hello world';
document.activeElement = field;
sent.length = 0;
down('Super', 'OSLeft');
assert.equal(down('a', 'KeyA').stopped, true, 'the field does not see Super+A');
assert.equal(field.selectionEnd, 11, 'Super+A selects all of the field');
field.selectionStart = 6;
down('c', 'KeyC');
down('x', 'KeyX');
const pasted = down('v', 'KeyV');
assert.equal(pasted.stopped, true, 'the field does not see Super+V');
assert.equal(down('z', 'KeyZ').defaultPrevented, true, 'Super+Z types no z in a field');
up('Super', 'OSLeft');
assert.deepEqual(edits(), [
  { kind: 'copy', text: 'world' },
  { kind: 'copy', text: 'world' },
  { kind: 'edit', edit: 'paste', field: true },
]);
assert.deepEqual(ran(), [['delete']], 'cutting deletes the selection');
vm.runInContext('window.tsumugiInput.insert("pasted <text>")', window);
assert.deepEqual(ran().at(-1), ['insertText', false, 'pasted <text>'], 'the text read is typed into the field');
document.activeElement = hidden;
vm.runInContext('window.tsumugiInput.insert("late")', window);
assert.equal(commands.length, 2, 'a field that lost the keys meanwhile gets nothing');

// Where no keys edit, as on macOS, whose menu holds them, Command keys stay as they were.
window.tsumugiEditing = {};
sent.length = 0;
down('v', 'KeyV', { metaKey: true });
assert.deepEqual(edits(), []);
