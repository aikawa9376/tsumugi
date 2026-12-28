const t = document.getElementById('tsumugi-keys');
// This run of the script. The window runs it again once the keys are lost,
// and this run then leaves the page to the later one.
const me = {};
window.tsumugiInput = me;
const current = () => window.tsumugiInput === me;
// While keys are traced, what reaches the window and where focus goes.
if (window.tsumugiDebugKeys) {
  const trace = (text) => current() && dioxus.send({ kind: 'trace', text });
  const name = (el) => !el ? 'none' : el.tagName.toLowerCase() + (el.id ? '#' + el.id : '') + (typeof el.className === 'string' && el.className ? '.' + el.className.trim().split(/\s+/).join('.') : '');
  window.addEventListener('keydown', (e) => trace('keydown key=' + e.key + ' code=' + e.code + ' keyCode=' + e.keyCode + ' composing=' + e.isComposing + ' meta=' + e.metaKey + ' target=' + name(e.target) + ' active=' + name(document.activeElement) + ' readOnly=' + t.readOnly + ' connected=' + t.isConnected + ' focus=' + document.hasFocus()), true);
  document.addEventListener('focusin', (e) => trace('focusin ' + name(e.target)), true);
  document.addEventListener('focusout', (e) => trace('focusout ' + name(e.target)), true);
  window.addEventListener('focus', () => trace('window focus'));
  window.addEventListener('blur', () => trace('window blur'));
  for (const k of ['compositionstart', 'compositionend']) t.addEventListener(k, (e) => trace(k + ' data=' + e.data));
  window.addEventListener('error', (e) => trace('error ' + e.message + ' at ' + e.lineno + ':' + e.colno));
  window.addEventListener('unhandledrejection', (e) => trace('rejection ' + e.reason));
}
// WebKitGTK reports Super as a key of its own and never as `metaKey`: held,
// it is Command, as kitty takes it.
let superHeld = false;
const isSuper = (e) => e.key === 'Super' || e.key === 'Hyper';
window.addEventListener('keydown', (e) => { if (isSuper(e)) superHeld = true; }, true);
window.addEventListener('keyup', (e) => { if (isSuper(e)) superHeld = false; }, true);
window.addEventListener('blur', () => { superHeld = false; });
const command = (e) => e.metaKey || superHeld;
// Every key that reaches the page, wherever its keys are, so the window can
// tell keys macOS gave it that never came, as WebKit holds them while an
// input method leaves one unanswered.
window.addEventListener('keydown', () => current() && dioxus.send({ kind: 'seen' }), true);
// The modifier keys, but for Shift, let go: the tab switcher shows the tab it
// moved to.
window.addEventListener('keyup', (e) => {
  if (current() && ['Control', 'Meta', 'Super', 'Hyper', 'Alt'].includes(e.key) && !e.ctrlKey && !command(e) && !e.altKey) {
    dioxus.send({ kind: 'released' });
  }
}, true);
// Whether an input method composes in the text area. WebKit ends a
// composition whose text area turns read-only, is emptied or loses focus, and
// brings its text back later: none of these is done to it until the
// composition ends.
let composing = false;
const compose = (on) => {
  composing = on;
  if (current()) dioxus.send({ kind: 'composing', on });
};
// The window says in `data-takes-text` whether the text area takes text; it
// is made read-only, or writable, once no composition is open.
const settle = () => {
  if (composing || !current()) return;
  const takes = t.dataset.takesText !== 'no';
  if (t.readOnly === takes) {
    t.readOnly = !takes;
    // WebKit's window reads whether the focused field is editable as focus
    // comes to it, not as it stops being read-only: until then it gives the
    // field no input method and types none of the keys it passes on. Focus
    // taken and given back makes it read the field again.
    if (takes && document.activeElement === t) {
      t.blur();
      t.focus();
    }
  }
};
new MutationObserver(settle).observe(t, { attributes: true, attributeFilter: ['data-takes-text'] });
settle();
// A key dropped for the input method, or left to it to type, is answered by
// it with a composition event or text at most a moment away. The window is
// told of each such key, and resets an input method that stops answering
// them.
const moment = 300;
let answeredAt = -Infinity;
for (const k of ['compositionstart', 'compositionupdate', 'compositionend', 'beforeinput']) {
  t.addEventListener(k, () => { answeredAt = performance.now(); }, true);
}
const dropped = () => {
  const at = performance.now();
  setTimeout(() => {
    if (current()) dioxus.send({ kind: 'dropped', answered: answeredAt >= at - moment });
  }, moment);
};
// Whether the menu holds Command with this key: one of macOS's letters,
// whatever else is held, or a key an entry shows, written as the bindings
// write it. Shift is in a letter's case and in a character such as `}`, but
// not in a digit, which is read from its key.
const editsWithCommand = ['Backspace', 'Delete', 'ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'];
const held = (e, name, fromCode) => {
  const keys = window.tsumugiHeld || [];
  if (keys.includes(name.toLowerCase())) return true;
  const character = [...name].length === 1 && name !== ' ';
  const shift = e.shiftKey && !/^[A-Z]$/.test(name) && !(character && !fromCode);
  const shown = name === ' ' ? 'Space' : name === '+' ? 'Plus' : name;
  return keys.includes('Cmd+' + (e.ctrlKey ? 'Ctrl+' : '') + (e.altKey ? 'Alt+' : '') + (shift ? 'Shift+' : '') + shown);
};
// The Option key held, `AltLeft` or `AltRight`, and whether the settings
// count it as Alt: `window.tsumugiOptionAsAlt` names which do.
let option = '';
t.addEventListener('keyup', (e) => {
  if (e.code === option) option = '';
});
const optionIsAlt = () => {
  const as = window.tsumugiOptionAsAlt || 'both';
  return as === 'both' || (as === 'left' && option === 'AltLeft') || (as === 'right' && option === 'AltRight');
};
const treeCheckbox = (a) => a instanceof Element && a.hasAttribute('data-tree-issue-checkbox');
// A tree checkbox changes through its native click, then the tree takes the keys.
document.addEventListener('click', (e) => {
  if (current() && treeCheckbox(e.target)) t.focus();
}, true);
// Whether the user types in this field: a text field taking text, or a list
// to choose from, shown. A field hidden, gone or read-only would hold the keys
// without using them; taking focus from a list closes it as it opens.
const typesIn = (a) => (a instanceof HTMLInputElement || a instanceof HTMLTextAreaElement || a instanceof HTMLSelectElement)
  && a !== t && !treeCheckbox(a) && a.isConnected && !a.readOnly && !a.disabled && a.getClientRects().length > 0;
const panelControl = (a) => a instanceof Element && a.tagName === 'BUTTON' && a.isConnected
  && !a.disabled && a.getClientRects().length > 0 && a.closest('.turn-snapshots, .issue-selection-bar');
const take = () => {
  if (!current()) return;
  const a = document.activeElement;
  // Dialog buttons need their focus for Tab, Enter and Space as fields do.
  const dialog = a instanceof Element && a.isConnected && !a.disabled
    && a.getClientRects().length > 0 && a.closest('.dialog, [role=dialog]');
  if (a !== t && !typesIn(a) && !dialog && !panelControl(a)) t.focus();
};
const keep = () => setTimeout(take, 0);
document.addEventListener('mouseup', keep);
window.addEventListener('focus', keep);
// Rust gives the keys back to the page when the window has them and the page
// has not.
const told = () => current() && dioxus.send({ kind: 'focused', on: document.hasFocus() });
window.addEventListener('focus', told);
window.addEventListener('blur', told);
told();
let routed;
const tellRouting = () => {
  if (!current()) return;
  const on = document.hasFocus() && t.isConnected && document.activeElement === t;
  if (on !== routed) {
    routed = on;
    dioxus.send({ kind: 'routing', on });
  }
};
document.addEventListener('focusin', tellRouting);
document.addEventListener('focusout', tellRouting);
window.addEventListener('focus', tellRouting);
window.addEventListener('blur', tellRouting);
tellRouting();
t.addEventListener('blur', keep);
// Whether the keys go to a terminal grid, where a wide character takes two
// cells rather than the width its font draws it in.
let onGrid = false;
let gridCursor = null;
// A key pressed on the text area, or `astray` on whatever else focus was on.
const onKey = (e, astray) => {
  if (!current()) return;
  // Input-source selectors belong to the IME. A custom Escape may send one
  // before each Escape; routing it as a command would break the pair.
  if (['Alphanumeric', 'Eisu', 'NonConvert', 'Convert', 'KanaMode', 'KanjiMode',
    'Hiragana', 'Katakana', 'HiraganaKatakana', 'Romaji', 'Hankaku', 'Zenkaku',
    'ZenkakuHankaku', 'ModeChange'].includes(e.key)) return;
  if (isSuper(e)) return;
  // WebKit sends the key that ends a composition after `compositionend`,
  // no longer composing but still with key code 229.
  // Command with a key the menu does not hold is the window's own; the
  // letter is read from the key itself, as Command and Option change what it
  // types.
  if (command(e) && !e.isComposing && !['Meta', 'Shift', 'Control', 'Alt'].includes(e.key)) {
    const code = /^(Key[A-Z]|Digit[0-9])$/.exec(e.code);
    let name = code ? e.code.slice(-1) : e.key;
    if (code && !e.shiftKey) name = name.toLowerCase();
    // While the text area takes text, WebKit spends Command with a key that
    // edits, as Command-Backspace deleting to the line's start, on the text
    // area before the menu sees it: the window runs the binding instead.
    if (held(e, name, !!code) && (t.readOnly || !editsWithCommand.includes(name))) return;
    e.preventDefault();
    dioxus.send({ kind: 'key', key: name, ctrl: e.ctrlKey, alt: e.altKey, shift: e.shiftKey, meta: true });
    return;
  }
  if (command(e)) return;
  // An input method that took a key before the page did leaves `Process`
  // for its name, but a key held with Ctrl or Alt is never part of a
  // composition: `code` says which key it was, and it is a command.
  const taken = e.keyCode === 229 || e.key === 'Process' || e.key === 'Unidentified';
  const byCode = !e.isComposing && taken && (e.ctrlKey || e.altKey) && /^(Key[A-Z]|Tab)$/.exec(e.code);
  if (!byCode && (e.isComposing || taken)) {
    dropped();
    return;
  }
  if (e.code === 'AltLeft' || e.code === 'AltRight') option = e.code;
  const printable = [...e.key].length === 1;
  // On a grid, an Option key that does not count as Alt types what macOS
  // makes of the key, as a terminal set so would.
  const alt = e.altKey && (!onGrid || optionIsAlt());
  if (printable && !e.ctrlKey && !alt) {
    // Read-only, the text area takes no text: the key is a command. Astray,
    // it never reached the text area to be typed.
    if (t.readOnly || astray) {
      e.preventDefault();
      dioxus.send({ kind: 'text', text: e.key });
    } else if (!e.repeat) {
      // Left to WebKit to type, the key is answered with text as one
      // dropped for the input method is. A key held down is not, as macOS
      // may hold it to offer its accents.
      dropped();
    }
    return;
  }
  e.preventDefault();
  // Option turns a letter into another character on macOS (Option-h is
  // "˙"); the key itself is what a binding or a terminal's Meta means.
  let name = byCode ? (e.code === 'Tab' ? 'Tab' : e.code.slice(-1).toLowerCase()) : e.key;
  const base = e.altKey && /^(Key[A-Z]|Digit[0-9])$/.exec(e.code);
  if (base) {
    name = e.code.slice(-1);
    if (!e.shiftKey) name = name.toLowerCase();
  }
  dioxus.send({ kind: 'key', key: name, ctrl: e.ctrlKey, alt: e.altKey, shift: e.shiftKey });
};
t.addEventListener('keydown', (e) => onKey(e, false));
// A key that reaches the page while focus is where keys are not used, as on
// an element a click left focused, is the window's all the same. A dialog's
// keys are its own.
window.addEventListener('keydown', (e) => {
  const on = e.target;
  if (!current() || e.defaultPrevented || on === t) return;
  if (on instanceof Element && on.closest('.turn-snapshots')) {
    if (e.key === 'Escape') {
      t.focus();
      return;
    }
    if (on instanceof HTMLSelectElement && (e.key === 'j' || e.key === 'k')
        && !e.ctrlKey && !e.altKey && !e.metaKey) {
      const next = on.selectedIndex + (e.key === 'j' ? 1 : -1);
      if (next >= 0 && next < on.options.length) {
        on.selectedIndex = next;
        on.dispatchEvent(new Event('change', { bubbles: true }));
      }
      e.preventDefault();
      return;
    }
  }
  if (typesIn(on) || panelControl(on) || (on instanceof Element && on.closest('.dialog, [role=dialog]'))) return;
  t.focus();
  onKey(e, true);
});
// The keys the window edits with itself, where no menu does:
// `window.tsumugiEditing` names what each, written as the window writes it,
// does. They are taken before anything else on the page sees them.
const written = (e) => {
  const letter = /^Key[A-Z]$/.test(e.code);
  let name = letter ? e.code.slice(-1) : e.key;
  if (letter && !e.shiftKey) name = name.toLowerCase();
  return (command(e) ? 'Cmd+' : '') + (e.ctrlKey ? 'Ctrl+' : '') + (e.altKey ? 'Alt+' : '')
    + (e.shiftKey && !letter ? 'Shift+' : '') + name;
};
// A text field selects and copies itself; what is pasted into it the window
// reads, as the page cannot.
const editField = (a, edit) => {
  const selects = typeof a.selectionStart === 'number';
  if (edit === 'select_all') {
    if (selects) a.select();
    return;
  }
  if (edit === 'paste') {
    dioxus.send({ kind: 'edit', edit, field: true });
    return;
  }
  const text = selects ? a.value.slice(a.selectionStart, a.selectionEnd) : '';
  if (!text) return;
  dioxus.send({ kind: 'copy', text });
  if (edit === 'cut') document.execCommand('delete');
};
window.addEventListener('keydown', (e) => {
  if (!current() || e.isComposing) return;
  const edit = (window.tsumugiEditing || {})[written(e)];
  const a = document.activeElement;
  const field = a !== t && typesIn(a);
  if (!edit) {
    // Super types nothing, though WebKitGTK types the key it is held with.
    if (field && superHeld && !e.metaKey && [...e.key].length === 1) e.preventDefault();
    return;
  }
  e.preventDefault();
  e.stopPropagation();
  if (field) editField(a, edit);
  else dioxus.send({ kind: 'edit', edit });
}, true);
// What the window read to paste into the text field that has the keys; a
// field that lost them meanwhile gets nothing.
me.insert = (text) => {
  const a = document.activeElement;
  if (current() && a !== t && typesIn(a)) document.execCommand('insertText', false, text);
};
// A text field's key that ends a composition comes, as on the text area,
// after `compositionend` with key code 229 and no longer composing, which is
// all Rust would see of it: the Enter that commits the input method's text
// would also commit the field. It is kept from the page's listeners here.
window.addEventListener('keydown', (e) => {
  if (current() && typesIn(e.target) && (e.isComposing || e.keyCode === 229)) e.stopPropagation();
}, true);
// The text area sits on the cursor of what has the keys, so the input
// method draws its composition and opens its candidates there.
let at = '';
// The colour of the grid's cell under its cursor, which the text composed
// there is drawn in once it lands.
const colourAt = (cursor) => {
  const r = cursor.getBoundingClientRect();
  const x = r.left + 1, y = r.top + r.height / 2;
  for (const s of cursor.parentElement.querySelectorAll('.screen-line span')) {
    const b = s.getBoundingClientRect();
    if (x >= b.left && x < b.right && y >= b.top && y < b.bottom) return getComputedStyle(s).color;
  }
  return '';
};
const shown = document.getElementById('tsumugi-compose') || document.createElement('div');
shown.id = 'tsumugi-compose';
document.body.appendChild(shown);
// Where the keys type: the cursor of the screen that has them; the end of a
// command line, which is drawn without one; or the prompt.
const laid = (r) => r.width > 0 || r.height > 0;
const endOf = (line) => {
  const text = document.createRange();
  text.selectNodeContents(line);
  const r = text.getBoundingClientRect();
  return { left: r.right, top: r.top, width: 0, height: r.height };
};
const spot = () => {
  gridCursor = [...document.querySelectorAll('.screen-cursor, .screen-caret')]
    .find((c) => c.getClientRects().length > 0) || null;
  onGrid = !!gridCursor;
  if (gridCursor) return gridCursor.getBoundingClientRect();
  const line = document.querySelector('.prompt.focused .vim-cmdline, .app-panel.focused .console-reader-line');
  if (line) return endOf(line);
  // Text typed over a console that takes none starts in its prompt.
  const c = document.querySelector('.prompt.focused .prompt-lines')
    || document.querySelector('.app-panel.focused .list-row.selected')
    || document.querySelector('.app-panel.focused .prompt-lines')
    || document.querySelector('.app-panel.focused');
  if (!c) return null;
  // A line of it: beside the whole of a panel, the input method finds no room
  // but above the window.
  const { left, top, width, height } = c.getBoundingClientRect();
  return { left, top, width, height: Math.min(height, t.offsetHeight || height) };
};
// Puts the text area there. With nowhere to go it stays where it was: in the
// window's corner the input method would open over whatever is there.
//
// WebKitGTK tells the input method of the caret as a selection or focus
// changes, never as the text area that holds it moves, so the window tells of
// each move itself; a text field's caret is WebKit's to tell.
let caretTold = '';
const place = () => {
  if (!current() || !t.isConnected) return;
  const r = spot();
  if (!r || !laid(r)) return;
  const k = r.left + ',' + r.top;
  if (k !== at) {
    at = k;
    for (const e of [t, shown]) {
      e.style.left = r.left + 'px';
      e.style.top = r.top + 'px';
    }
  }
  const caret = k + ',' + r.height;
  if (caret !== caretTold && document.activeElement === t) {
    caretTold = caret;
    dioxus.send({ kind: 'caret', x: r.left, y: r.top, height: r.height });
  }
};
// Focus come back, WebKit tells the caret it knew: the window tells its own
// again.
const arrived = () => {
  caretTold = '';
  place();
};
// At once, before the input method is given the key or answers it.
window.addEventListener('keydown', place, true);
for (const kind of ['compositionstart', 'compositionupdate', 'beforeinput']) t.addEventListener(kind, place, true);
t.addEventListener('focus', arrived);
window.addEventListener('focus', arrived);
let queued = false;
let looking = 0;
const follow = () => {
  queued = false;
  if (!looking) return;
  // A later run has the page.
  if (!current()) {
    rest();
    return;
  }
  // The text area gone, as when the page is drawn anew, takes the listeners
  // with it: the window runs the script again.
  if (!t.isConnected) {
    rest();
    dioxus.send({ kind: 'lost' });
    return;
  }
  // Focus left where the keys are not used, as on a text field gone or
  // hidden, gives them back to the text area.
  if (document.hasFocus()) take();
  place();
};
// Once a frame at most, and only as the page changes: a frame asked for on
// every frame keeps WebKit and the window awake sixty times a second with
// nothing to draw.
const queue = () => {
  if (queued) return;
  queued = true;
  requestAnimationFrame(follow);
};
const changes = new MutationObserver(queue);
changes.observe(document.body, {
  subtree: true, childList: true, characterData: true, attributes: true,
  attributeFilter: ['class', 'style', 'hidden', 'disabled', 'readonly'],
});
const moves = ['scroll', 'transitionend', 'animationend', 'focusin', 'focusout'];
for (const kind of moves) document.addEventListener(kind, queue, true);
window.addEventListener('resize', queue);
window.addEventListener('focus', queue);
// What none of these tells of, such as the zoom, is found at the next look,
// which is taken without asking for a frame.
looking = setInterval(follow, 250);
const rest = () => {
  clearInterval(looking);
  looking = 0;
  changes.disconnect();
  for (const kind of moves) document.removeEventListener(kind, queue, true);
  window.removeEventListener('resize', queue);
  window.removeEventListener('focus', queue);
};
follow();
const probe = document.createElement('span');
probe.className = 'cell-probe';
document.body.appendChild(probe);
// East Asian wide and fullwidth characters, which a terminal gives two cells.
const wide = /[ᄀ-ᅟ⺀-〾ぁ-㏿㐀-䶿一-鿿ꀀ-꓏가-힣豈-﫿︰-﹏＀-｠￠-￦]|[\u{1F300}-\u{1F64F}\u{1F900}-\u{1F9FF}\u{20000}-\u{3FFFD}]/u;
let cell = 0;
// Whether the composition is drawn on the grid, for as long as it is open: a
// program that hides its cursor meanwhile would leave it drawn nowhere.
let gridded = false;
let native = false;
t.addEventListener('compositionstart', () => {
  if (!current()) return;
  compose(true);
  t.classList.add('composing');
  gridded = onGrid;
  // A native display covers the page: it draws the composition itself.
  native = gridded && gridCursor.classList.contains('screen-caret');
  if (gridded) {
    probe.textContent = 'M'.repeat(100);
    cell = probe.getBoundingClientRect().width / 100;
    shown.style.color = gridCursor ? colourAt(gridCursor) : '';
    t.classList.add('gridded');
    shown.classList.add('on');
  }
});
t.addEventListener('compositionupdate', (e) => {
  if (!current()) return;
  const text = e.data || '';
  probe.textContent = text;
  t.style.width = Math.ceil(probe.getBoundingClientRect().width) + 2 + 'px';
  if (!gridded) return;
  if (native) dioxus.send({ kind: 'composed', text });
  // Each character is drawn in the cells the grid will give it once it is
  // committed, and as large as the grid draws it, so the text neither spreads
  // out nor grows when it lands.
  const height = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--cell-h'));
  shown.replaceChildren(...[...text].map((ch) => {
    const s = document.createElement('span');
    s.textContent = ch;
    const w = wide.test(ch);
    s.style.width = (w ? 2 : 1) * cell + 'px';
    if (w) s.style.fontSize = Math.min(2 * cell, height) + 'px';
    return s;
  }));
});
t.addEventListener('beforeinput', (e) => {
  if (e.isComposing || e.inputType === 'insertCompositionText') return;
  e.preventDefault();
  if (e.inputType === 'insertText' && e.data) dioxus.send({ kind: 'text', text: e.data });
});
t.addEventListener('paste', (e) => {
  e.preventDefault();
  const c = e.clipboardData;
  const d = c ? c.getData('text/plain') : '';
  if (d) {
    dioxus.send({ kind: 'paste', text: d });
    return;
  }
  // Only an image is read: Claude Code takes no video or other file.
  const f = c && [...c.items]
    .filter((i) => i.kind === 'file' && i.type.startsWith('image/'))
    .map((i) => i.getAsFile())
    .find((f) => f);
  if (!f) return;
  const r = new FileReader();
  r.onload = () => {
    const url = String(r.result);
    dioxus.send({ kind: 'image', type: f.type, data: url.slice(url.indexOf(',') + 1) });
  };
  r.readAsDataURL(f);
});
// The composition no longer drawn.
const unshow = () => {
  if (native) dioxus.send({ kind: 'composed', text: '' });
  native = false;
  t.classList.remove('composing', 'gridded');
  shown.classList.remove('on');
  shown.replaceChildren();
  t.style.width = '';
};
// What the window asks of an input method that stopped answering: the text
// area emptied, the composition forgotten, and focus taken from it and given
// back, which makes WebKit start its input context afresh.
me.reset = () => {
  if (!current()) return;
  unshow();
  composing = false;
  t.blur();
  t.value = '';
  settle();
  t.focus();
};
t.addEventListener('compositionend', (e) => {
  unshow();
  compose(false);
  if (e.data) dioxus.send({ kind: 'text', text: e.data });
  // A composition started meanwhile, as the key that commits one may start
  // the next, leaves the text area to its own end.
  setTimeout(() => {
    if (composing) return;
    t.value = '';
    settle();
  }, 0);
});
keep();
