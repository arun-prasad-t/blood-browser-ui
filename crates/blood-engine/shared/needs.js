// Notices what fast mode can't or shouldn't handle, and says so once through `appTell`. Runs in every
// frame of a fast page, on every platform, in a world of its own that page scripts can't reach.
(() => {
  const top = window.top === window;
  const shown = (e) => {
    const r = e.getBoundingClientRect();
    return r.width > 1 && r.height > 1 && getComputedStyle(e).visibility !== 'hidden';
  };
  const any = (selector, test = shown) => [...document.querySelectorAll(selector)].some(test);
  // Sign-in pages often ask for the name first. Moving then loses nothing that was typed.
  const secrets = 'input[type=password], input[autocomplete~=username], input[autocomplete~=cc-number]';
  const checks = 'iframe[src*="challenges.cloudflare.com"], iframe[src*="hcaptcha.com"], iframe[src*="/recaptcha/"]:not([src*="size=invisible"]), iframe[src*="arkoselabs.com"]';
  const players = ['youtube.com/embed', 'youtube-nocookie.com/embed', 'player.vimeo.com', 'player.twitch.tv', 'dailymotion.com/embed', 'w.soundcloud.com/player', 'open.spotify.com/embed']
    .map((site) => `iframe[src*="${site}"]`).join();
  // Silent loops are decoration, and small players in frames are mostly ads.
  const plays = (e) => shown(e) && !(e.autoplay && e.loop && (e.muted || e.hasAttribute('muted')) && !e.controls);
  const told = {};
  const tell = (need) => {
    if (told[need]) return;
    told[need] = true;
    appTell(JSON.stringify({ kind: 'needs', need }));
  };
  const look = () => {
    if (any(secrets)) tell('password');
    if (any(checks)) tell('check');
    if ((top || innerWidth >= 400) && (any('video, audio[controls]', plays) || any(players))) tell('media');
  };
  let due = 0;
  const later = () => { due ||= setTimeout(() => { due = 0; look(); }, 300); };
  const blank = () => {
    const body = document.body;
    if (body?.innerText?.trim() || any('img, svg, canvas, video, iframe, frame, embed, object, input, button')) return;
    if ([...document.querySelectorAll('html, body, body *')].slice(0, 300).some((e) => shown(e) && getComputedStyle(e).backgroundImage !== 'none')) return;
    tell('blank');
  };
  document.addEventListener('DOMContentLoaded', () => {
    if (top && [403, 429].includes(performance.getEntriesByType('navigation')[0]?.responseStatus)) return tell('check');
    look();
    new MutationObserver(later).observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ['type', 'style', 'class', 'hidden', 'src', 'autocomplete'] });
  });
  // From `graphics.js`.
  addEventListener('bloodkite-3d', () => tell('graphics'));
  if (top && location.href !== 'about:blank') {
    addEventListener('load', () => setTimeout(blank, 3000));
    setTimeout(blank, 12000);
  }
})();
