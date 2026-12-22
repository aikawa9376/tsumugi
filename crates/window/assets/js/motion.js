// One installation per webview. Dioxus owns the live tree and focus.
(() => {
  const root = document.querySelector('#main');
  const reduce = matchMedia('(prefers-reduced-motion: reduce)');
  const styles = getComputedStyle(document.documentElement);
  const timing = token => ({
    duration: parseFloat(styles.getPropertyValue('--dur-' + token)),
    easing: styles.getPropertyValue('--ease-out').trim(),
  });

  // Track only mounted surfaces. Cache geometry before Dioxus detaches them.
  const mounted = new Map(), leaving = new Map();
  const bounds = new ResizeObserver(entries => {
    for (const {target} of entries) {
      if (mounted.has(target)) mounted.set(target, target.getBoundingClientRect());
    }
  });
  const kind = node => node.classList[0];
  function dismiss(node, rect) {
    if (reduce.matches || !rect.width || !rect.height) return;
    const key = kind(node);
    leaving.get(key)?.cancel();
    // Reuse the detached subtree outside the renderer. It cannot receive
    // input or shadow a new instance's IDs during its final frame.
    node.inert = true;
    node.removeAttribute('id');
    node.querySelectorAll('[id]').forEach(child => child.removeAttribute('id'));
    Object.assign(node.style, {
      position: 'fixed', inset: 'auto', left: rect.x + 'px', top: rect.y + 'px',
      width: rect.width + 'px', height: rect.height + 'px', pointerEvents: 'none',
      animation: 'none',
    });
    document.body.append(node);
    const card = node.querySelector('.dialog, .switcher-frame') || node;
    card.style.animation = 'none';
    const options = timing('fast');
    card.animate([{transform: 'none'}, {transform: 'translateY(4px) scale(.985)'}], options);
    const fade = node.animate([{opacity: 1}, {opacity: 0}], options);
    leaving.set(key, fade);
    fade.onfinish = fade.oncancel = () => {
      node.remove();
      if (leaving.get(key) === fade) leaving.delete(key);
    };
  }
  const removals = new MutationObserver(() => {
    for (const [node, rect] of mounted) {
      if (root.contains(node)) continue;
      bounds.unobserve(node);
      mounted.delete(node);
      if (!node.isConnected) dismiss(node, rect);
    }
    if (!mounted.size) removals.disconnect();
  });
  // Marks that play for as long as work runs. Their styles move them in steps;
  // on one clock those steps share frames however many marks there are.
  const endless = /^(work-breathe|work-ripple|behind-pulse|spin)$/;
  root.addEventListener('animationstart', event => {
    if (endless.test(event.animationName)) {
      for (const mark of event.target.getAnimations({subtree: true})) {
        if (endless.test(mark.animationName)) mark.startTime = 0;
      }
      return;
    }
    if (event.animationName !== 'surface-in') return;
    const node = event.target;
    leaving.get(kind(node))?.cancel();
    mounted.set(node, node.getBoundingClientRect());
    bounds.observe(node);
    removals.observe(root, {childList: true, subtree: true});
  });
  reduce.addEventListener('change', () => {
    if (!reduce.matches) return;
    for (const fade of leaving.values()) fade.cancel();
    for (const motion of panels.values()) motion.cancel();
  });

  // A hidden panel releases its layout space immediately. Only its outgoing
  // pixels live until the animation finishes or the next toggle cancels it.
  const panels = new Map();
  function slide(panel) {
    panels.get(panel)?.cancel();
    panel.removeAttribute('data-leaving');
    panel.inert = panel.hidden;
    if (reduce.matches) return;
    if (panel.hidden) panel.setAttribute('data-leaving', '');
    const x = panel.matches('.sidebar') ? '-16px' : '16px';
    const frames = [{transform: 'translateX(' + x + ')', opacity: 0}, {transform: 'none', opacity: 1}];
    const motion = panel.animate(panel.hidden ? frames.reverse() : frames, timing('panel'));
    panels.set(panel, motion);
    motion.onfinish = motion.oncancel = () => {
      if (panels.get(panel) !== motion) return;
      panels.delete(panel);
      panel.removeAttribute('data-leaving');
    };
  }

  // The indicator belongs to the scrolling strip, so its coordinates stay
  // local even when keyboard navigation scrolls a distant tab into view.
  const measure = bar => {
    const tab = bar.querySelector(':scope > .active');
    bar.style.setProperty('--tab-x', (tab?.offsetLeft || 0) + 'px');
    bar.style.setProperty('--tab-width', tab?.offsetWidth || 0);
  };
  const bars = new ResizeObserver(entries => {
    for (const {target} of entries) measure(target);
  });
  const strips = '.tabs, .panel-tabs';
  function watch(bar) {
    bars.observe(bar);
    const observer = new MutationObserver(() => measure(bar));
    observer.observe(bar, {childList: true, subtree: true, attributes: true, attributeFilter: ['class']});
    measure(bar);
  }
  root.querySelectorAll(strips).forEach(watch);
  new MutationObserver(records => {
    for (const record of records) {
      if (record.type === 'attributes') {
        if (record.target.matches('.app-panel.sidebar, .app-panel.details')) slide(record.target);
        continue;
      }
      for (const node of record.addedNodes) {
        if (node.nodeType !== 1 || !node.isConnected) continue;
        if (node.matches(strips)) watch(node);
        else if (node.firstElementChild && !record.target.closest('.console, .list-rows')) {
          node.querySelectorAll(strips).forEach(watch);
        }
      }
    }
  }).observe(root, {subtree: true, childList: true, attributes: true, attributeFilter: ['hidden']});
})();
