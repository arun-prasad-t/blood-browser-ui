// Runs in every frame of a fast page, in a world of its own that page scripts can't reach.
(() => {
  const tell = (kind, data = {}) => appTell(JSON.stringify({ kind, ...data }));
  const top = window.top === window;
  const shown = (e) => {
    const r = e.getBoundingClientRect();
    return r.width > 1 && r.height > 1 && getComputedStyle(e).visibility !== 'hidden';
  };
  const players = 'video, audio[controls], iframe[src*="youtube.com/embed"], iframe[src*="youtube-nocookie.com/embed"], iframe[src*="player.vimeo.com"]';
  const told = {};
  const look = () => {
    for (const [need, selector] of [['password', 'input[type=password]'], ['media', players]])
      if (!told[need] && [...document.querySelectorAll(selector)].some(shown)) {
        told[need] = true;
        tell('needs', { need });
      }
  };
  let due = 0;
  const later = () => { due ||= setTimeout(() => { due = 0; look(); }, 300); };
  document.addEventListener('DOMContentLoaded', () => {
    look();
    new MutationObserver(later).observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ['type', 'style', 'class', 'hidden', 'src'] });
  });
  if (top) {
    let scroll = 0;
    addEventListener('scroll', () => { scroll ||= setTimeout(() => { scroll = 0; tell('scroll', { y: scrollY }); }, 250); }, { passive: true });
  }
  let select = null;
  addEventListener('mousedown', (e) => {
    const s = e.target.closest?.('select');
    if (!s || s.multiple || s.size > 1 || s.disabled || e.button || !top) return;
    e.preventDefault();
    s.focus();
    select = s;
    const r = s.getBoundingClientRect();
    tell('select', { x: r.left, y: r.bottom, width: r.width, options: [...s.options].map((o) => o.text), selected: s.selectedIndex });
  }, true);
  globalThis.appChoose = (i) => {
    if (!select || !select.options[i] || select.options[i].disabled) return;
    select.selectedIndex = i;
    for (const type of ['input', 'change']) select.dispatchEvent(new Event(type, { bubbles: true }));
  };
  globalThis.appPointer = (x, y) => {
    const e = document.elementFromPoint(x, y);
    if (!e) return { cursor: 'default' };
    const link = e.closest('a[href]');
    let cursor = getComputedStyle(e).cursor;
    if (cursor === 'auto') {
      const range = document.caretRangeFromPoint?.(x, y);
      const text = range?.startContainer;
      cursor = link ? 'pointer' : e.matches('input:not([type=button],[type=submit],[type=checkbox],[type=radio]), textarea, [contenteditable]') ? 'text' : 'default';
      if (cursor === 'default' && text?.nodeType === 3 && e.contains(text)) {
        const around = document.createRange();
        around.selectNodeContents(text);
        if ([...around.getClientRects()].some((r) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom)) cursor = 'text';
      }
    }
    return { cursor, link: link?.href };
  };
  globalThis.appFind = (text, back, restart) => {
    if (!text) { getSelection().removeAllRanges(); return { current: 0, total: 0 }; }
    const spots = [];
    const wanted = text.toLowerCase();
    const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let n; (n = walk.nextNode()) && spots.length < 1000;) {
      const hay = n.data.toLowerCase();
      let i = hay.indexOf(wanted);
      if (i < 0 || !n.parentElement || n.parentElement.closest('script,style,noscript,template') || !shown(n.parentElement)) continue;
      for (; i >= 0; i = hay.indexOf(wanted, i + wanted.length)) spots.push([n, i]);
    }
    if (!spots.length) { getSelection().removeAllRanges(); globalThis.appSpot = -1; return { current: 0, total: 0 }; }
    const last = restart ? -1 : (globalThis.appSpot ?? -1);
    const at = last < 0 ? (back ? spots.length - 1 : 0) : (last + (back ? -1 : 1) + spots.length) % spots.length;
    globalThis.appSpot = at;
    const range = document.createRange();
    range.setStart(spots[at][0], spots[at][1]);
    range.setEnd(spots[at][0], spots[at][1] + text.length);
    getSelection().removeAllRanges();
    getSelection().addRange(range);
    const r = range.getBoundingClientRect();
    if (r.top < 0 || r.bottom > innerHeight) scrollBy(0, r.top - innerHeight / 3);
    return { current: at + 1, total: spots.length };
  };
})();
