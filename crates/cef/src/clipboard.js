// A windowless Chromium has no Wayland surface to own the selection.
// Keep the native callback in this closure, out of the page's window.ipc.
(post => {
  const listen = window.addEventListener.bind(window);
  const remove = window.removeEventListener.bind(window);
  const later = setTimeout;
  const activation = navigator.userActivation;
  const active = activation && Object.getOwnPropertyDescriptor(
    Object.getPrototypeOf(activation), 'isActive'
  )?.get?.bind(activation);

  function selected() {
    let field = document.activeElement;
    while (field?.shadowRoot?.activeElement) field = field.shadowRoot.activeElement;
    if (field?.localName === 'input' || field?.localName === 'textarea') {
      if (field.type === 'password') return '';
      if (field.selectionStart != null) {
        return field.value.slice(field.selectionStart, field.selectionEnd);
      }
    }
    return String(window.getSelection() ?? '');
  }

  let revision = 0;
  for (const type of ['copy', 'cut']) {
    listen(type, event => {
      if (!event.isTrusted) return;
      // Register during capture, after the site's existing window listeners.
      // Clipboard data is readable only while the event is being dispatched.
      const finish = current => {
        if (current !== event) return;
        remove(type, finish);
        const text = event.defaultPrevented
          ? event.clipboardData?.getData('text/plain')
          : selected();
        if (text) {
          revision++;
          post(text);
        }
      };
      listen(type, finish);
      // The site may stop propagation before it reaches the window.
      later(() => remove(type, finish), 0);
    }, true);
  }

  const apply = Reflect.apply;
  let wrapped = false;
  function wrap() {
    // Insecure origins can still copy through a trusted clipboard event.
    if (wrapped || typeof Clipboard === 'undefined' || !active) return;
    wrapped = true;
    const proto = Clipboard.prototype;
    for (const name of ['writeText', 'write']) {
      const original = proto[name];
      if (typeof original !== 'function') continue;
      proto[name] = new Proxy(original, {
        apply(target, receiver, args) {
          const allowed = active();
          const result = apply(target, receiver, args);
          if (allowed) mirror(result, name, args[0], ++revision);
          return result;
        },
      });
    }
  }
  wrap();
  // Chromium adds Clipboard only after it tells of the new context. A copy
  // needs a user's gesture, and the gesture comes here first.
  if (!wrapped) {
    for (const type of ['pointerdown', 'keydown']) listen(type, wrap, true);
  }

  async function mirror(result, name, value, request) {
    try {
      await result;
      let text;
      if (name === 'writeText') {
        text = String(value);
      } else {
        const item = value.find(item => item.types.includes('text/plain'));
        if (!item) return;
        const blob = await item.getType('text/plain');
        text = await blob.text();
      }
      // A slow ClipboardItem must not overwrite a later copy.
      if (request === revision) post(text);
    } catch {
      // The caller receives Chromium's original promise, including failures.
    }
  }
})
