// Keep the writer before clipboard.js wraps it. Only the renderer retains
// the returned function and the native reply channel.
(reply => {
  'use strict';
  const nav = navigator, root = globalThis;
  const apply = Reflect.apply, source = Function.prototype.toString;
  const descriptor = Object.getOwnPropertyDescriptor;
  const proto = Object.getPrototypeOf(nav);
  let clipboard = nav.clipboard, write = clipboard?.write, Item = root.ClipboardItem;
  const Part = Blob, ImageFile = File;
  // Like clipboard.js, we can run before Chromium exposes Clipboard. Take
  // only native functions in that case, before the copy wrapper runs.
  function capture() {
    if (write && Item) return;
    try {
      const get = descriptor(proto, 'clipboard')?.get;
      const method = root.Clipboard?.prototype.write;
      const ctor = root.ClipboardItem;
      if (apply(source, get, []) !== 'function get clipboard() { [native code] }' ||
          apply(source, method, []) !== 'function write() { [native code] }' ||
          apply(source, ctor, []) !== 'function ClipboardItem() { [native code] }') return;
      clipboard = apply(get, nav, []);
      write = method;
      Item = ctor;
    } catch {
      // Insecure pages may never have these interfaces.
    }
  }
  if (!write || !Item) {
    root.addEventListener?.('keydown', capture, true);
    root.addEventListener?.('pointerdown', capture, true);
  }
  const Transfer = DataTransfer, Paste = ClipboardEvent;
  const define = Object.defineProperty;
  const iterator = Symbol.iterator;
  // Web IDL walks sequences and assimilates Blob promises. Neither operation
  // should call a hook installed by a later page script.
  function single(value) {
    return {
      __proto__: null,
      [iterator]() {
        let done = false;
        return { __proto__: null, next() {
          const result = { __proto__: null, done, value };
          done = true;
          return result;
        }};
      },
    };
  }
  function blob(value, type) {
    const part = new Part(single(value), { __proto__: null, type });
    return define(part, 'then', { __proto__: null, value: undefined });
  }
  return async (token, text, html, png, fallback) => {
    if (fallback) {
      const data = new Transfer();
      data.items.add(new ImageFile(single(png), 'image.png', { type: 'image/png' }));
      let target = document.activeElement;
      while (target?.shadowRoot?.activeElement) target = target.shadowRoot.activeElement;
      (target || document).dispatchEvent(new Paste('paste', {
        clipboardData: data, bubbles: true, cancelable: true, composed: true,
      }));
      return;
    }
    try {
      capture();
      if (!write || !Item) throw null;
      const parts = { __proto__: null };
      if (text) parts['text/plain'] = blob(text, 'text/plain');
      if (html) parts['text/html'] = blob(html, 'text/html');
      if (png) parts['image/png'] = blob(png, 'image/png');
      await apply(write, clipboard, [single(new Item(parts))]);
    } catch {
      reply('!' + token);
      return;
    }
    reply(token);
  };
})
