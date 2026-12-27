// Runs before the page's own scripts. Nothing here is visible to them except the find event.
(() => {
  const post = window.ipc.postMessage.bind(window.ipc);
  const tell = (text) => post($TOKEN + text);
  const keys = new Set($KEYS);
  addEventListener('keydown', (e) => {
    if (!e.isTrusted) return;
    const name = (e.ctrlKey ? 'ctrl+' : '') + (e.altKey ? 'alt+' : '') + (e.shiftKey ? 'shift+' : '') + (e.metaKey ? 'meta+' : '') +
      (/^[a-z]$/i.test(e.key) ? 'Key' + e.key.toUpperCase() : e.code);
    if (!keys.has(name)) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    tell('key:' + name);
  }, true);
  addEventListener('mousedown', (e) => { if (e.isTrusted) tell('press:'); }, true);

  let typed = false;
  addEventListener('input', (e) => { if (e.isTrusted && !typed) { typed = true; tell('typed:'); } }, true);
  const playing = new Set();
  const media = (e) => {
    const was = playing.size > 0;
    if (e.type === 'playing' && !e.target.muted) playing.add(e.target); else playing.delete(e.target);
    if (was !== playing.size > 0) tell('playing:' + (playing.size > 0 ? 1 : 0));
  };
  for (const type of ['playing', 'pause', 'ended', 'emptied']) addEventListener(type, media, true);

  // Pages that change their address without loading. The app reads the real address itself.
  let last = location.href;
  setInterval(() => { if (location.href !== last) { last = location.href; tell('moved:'); } }, 300);

  let due = 0;
  addEventListener('scroll', () => { due ||= setTimeout(() => { due = 0; tell('scroll:' + Math.round(scrollY)); }, 400); }, { passive: true, capture: true });
  if ($SCROLL > 0 && location.href === $URL && performance.getEntriesByType('navigation')[0]?.type === 'navigate' && history.length <= 1)
    addEventListener('load', () => scrollTo(0, $SCROLL), { once: true });

  let spot = -1;
  let sheet;
  addEventListener('light-browser-find', (e) => {
    const [text, back, restart] = e.detail ?? [];
    const selection = getSelection();
    selection.removeAllRanges();
    window.CSS?.highlights?.delete('light-browser-find');
    const wanted = String(text ?? '').toLowerCase();
    if (!wanted || !document.body) return tell('found:0/0');
    const spots = [];
    const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let n; (n = walk.nextNode()) && spots.length < 1000;) {
      const hay = n.data.toLowerCase();
      let i = hay.indexOf(wanted);
      if (i < 0 || n.parentElement?.closest('script,style,noscript,template') || !n.parentElement?.getClientRects().length) continue;
      for (; i >= 0; i = hay.indexOf(wanted, i + wanted.length)) spots.push([n, i]);
    }
    if (!spots.length) { spot = -1; return tell('found:0/0'); }
    if (restart) spot = -1;
    spot = spot < 0 ? (back ? spots.length - 1 : 0) : (spot + (back ? -1 : 1) + spots.length) % spots.length;
    const range = document.createRange();
    range.setStart(spots[spot][0], spots[spot][1]);
    range.setEnd(spots[spot][0], spots[spot][1] + wanted.length);
    selection.addRange(range);
    // The selection is hard to see while the keyboard is in the find bar.
    if (window.CSS?.highlights) {
      if (!sheet) {
        sheet = new CSSStyleSheet();
        sheet.replaceSync('::highlight(light-browser-find) { background-color: #ffd54a; color: #000 }');
        document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
      }
      CSS.highlights.set('light-browser-find', new Highlight(range));
    }
    const r = range.getBoundingClientRect();
    if (r.top < 0 || r.bottom > innerHeight) range.startContainer.parentElement.scrollIntoView({ block: 'center' });
    tell('found:' + (spot + 1) + '/' + spots.length);
  });
})();
