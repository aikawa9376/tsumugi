const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const script = fs.readFileSync(__dirname + '/../src/clipboard.js', 'utf8');

function page(secure) {
  const posted = [];
  const listeners = [];
  const window = {
    addEventListener(type, handle, capture) {
      listeners.push({ type, handle, capture: capture === true });
    },
    removeEventListener(type, handle) {
      const index = listeners.findIndex(l => l.type === type && l.handle === handle);
      if (index !== -1) listeners.splice(index, 1);
    },
    getSelection() { return 'selected'; },
  };
  const document = { activeElement: null };
  let active = false;
  class UserActivation {
    get isActive() { return active; }
  }
  const navigator = { userActivation: new UserActivation() };
  class Clipboard {
    async writeText(text) {
      if (text === 'refused') throw Error('denied');
    }
    async write(items) {}
  }
  const globals = { window, document, navigator, setTimeout };
  if (secure) {
    globals.Clipboard = Clipboard;
    navigator.clipboard = new Clipboard();
  }
  vm.runInNewContext(script, globals)(text => posted.push(text));
  function dispatch(type, trusted) {
    let plain = '';
    const event = {
      type, isTrusted: trusted, defaultPrevented: false,
      preventDefault() { this.defaultPrevented = true; },
      clipboardData: {
        setData(name, value) { if (name === 'text/plain') plain = value; },
        getData(name) { return name === 'text/plain' ? plain : ''; },
      },
    };
    for (const capture of [true, false]) {
      for (const l of listeners.filter(l => l.type === type && l.capture === capture)) {
        l.handle(event);
      }
    }
  }
  return { globals, window, document, navigator, dispatch, posted, activate(value) { active = value; } };
}

async function run() {
  const { window, document, dispatch, posted } = page(false);
  dispatch('copy', false);
  assert.deepEqual(posted, []);
  dispatch('copy', true);
  document.activeElement = { localName: 'textarea', value: 'a日本b', selectionStart: 1, selectionEnd: 3 };
  dispatch('cut', true);
  document.activeElement = { localName: 'input', type: 'password', value: 'secret', selectionStart: 0, selectionEnd: 6 };
  dispatch('copy', true);
  assert.deepEqual(posted, ['selected', '日本']);
  document.activeElement.type = 'text';
  dispatch('copy', true);
  assert.equal(posted.pop(), 'secret');
  window.addEventListener('copy', e => {
    e.preventDefault();
    e.clipboardData.setData('text/plain', 'from the page');
  });
  dispatch('copy', true);
  dispatch('copy', false);
  assert.deepEqual(posted, ['selected', '日本', 'from the page']);

  const frame = page(true);
  const { clipboard } = frame.navigator;
  assert.match(clipboard.writeText.toString(), /native code/);
  await clipboard.writeText('no gesture');
  Object.defineProperty(frame.navigator.userActivation, 'isActive', { value: true });
  await clipboard.writeText('forged activation');
  assert.deepEqual(frame.posted, []);
  frame.activate(true);
  await clipboard.writeText('working');
  // The script's promises are of another realm here and settle later.
  await new Promise(resolve => setImmediate(resolve));
  await assert.rejects(clipboard.writeText('refused'), /denied/);
  await clipboard.write([{ types: ['image/png'] }]);
  await clipboard.write([{
    types: ['text/html', 'text/plain'],
    async getType(type) {
      assert.equal(type, 'text/plain');
      return { async text() { return 'plain'; } };
    },
  }]);
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(frame.posted, ['working', 'plain']);

  // Chromium runs the script before it adds Clipboard.
  const early = page(false);
  early.globals.Clipboard = class { async writeText() {} };
  const late = new early.globals.Clipboard();
  early.activate(true);
  early.dispatch('pointerdown', true);
  await late.writeText('after the gesture');
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(early.posted, ['after the gesture']);

  let release;
  const pending = new Promise(resolve => { release = resolve; });
  await clipboard.write([{ types: ['text/plain'], getType: () => pending }]);
  await clipboard.writeText('newer');
  release({ async text() { return 'older'; } });
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(frame.posted, ['working', 'plain', 'newer']);
}
run().catch(error => { console.error(error); process.exitCode = 1; });
