// Runs an add-on's scripts and styles in one frame, in a world that the page can't reach.
// The names with a dollar sign are filled in by scripts.rs.
(() => {
  const config = $CONFIG;
  const entries = $ENTRIES;
  const url = location.href.split('#')[0];
  const any = (list) => list.some((r) => new RegExp(r).test(url));
  const due = entries.filter((e) => (window.top === window || e.all_frames) && any(e.matches) && !any(e.exclude) && (!e.globs.length || any(e.globs)) && !any(e.exclude_globs));
  if (!due.length) return;
  const run = $RUN;
  // Styles alone need no API.
  if (due.some((e) => e.i in run) && !globalThis.browser?.runtime?.id) {
    const { browser, call } = ($API)(config, $SEND);
    globalThis.browser = globalThis.chrome = browser;
    globalThis.$HELPERS = { call, sheets: new Map() };
  }
  const at = {
    document_start: (go) => go(),
    document_end: (go) => (document.readyState === 'loading' ? document.addEventListener('DOMContentLoaded', go, { once: true }) : go()),
    document_idle: (go) => (document.readyState === 'loading' ? document.addEventListener('DOMContentLoaded', () => setTimeout(go, 0), { once: true }) : go()),
  };
  for (const e of due) {
    if (e.style) addStyle(e.style);
    if (e.i in run) (at[e.run_at] ?? at.document_idle)(() => run[e.i].call(globalThis));
  }

  function addStyle(text) {
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(text);
    // The list may come from another world, where Blood gives it no iterator.
    document.adoptedStyleSheets.push(sheet);
  }
})();
