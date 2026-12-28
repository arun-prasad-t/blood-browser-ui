// Runs among the page's own scripts, the only place where some needs show. Tells `needs.js` with events.
(() => {
  const tell = (what) => dispatchEvent(new Event(`bloodkite-${what}`));

  // Drawing in 3D. Small and hidden canvases don't count: many sites use those to recognise browsers.
  const get = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = function getContext(kind, ...rest) {
    if (/^(experimental-)?webg/.test(kind)) {
      setTimeout(() => {
        const r = this.getBoundingClientRect();
        if (r.width >= 200 && r.height >= 150) tell('3d');
      }, 1000);
    }
    return get.call(this, kind, ...rest);
  };

  // Players that `needs.js` can't see: sound without an element on the page, and closed shadow roots.
  // Scripts also start silent or loose players to learn what the browser can do, so those only count
  // after a tap.
  let tapped = -Infinity;
  const tap = (e) => { if (e.isTrusted) tapped = performance.now(); };
  for (const kind of ['pointerup', 'mouseup', 'keydown']) addEventListener(kind, tap, true);
  const asked = () => performance.now() - tapped < 10000;
  const play = window.HTMLMediaElement?.prototype.play;
  if (play) {
    HTMLMediaElement.prototype.play = function () {
      const r = this.getBoundingClientRect();
      if (r.width >= 200 && r.height >= 100 ? !(this.muted && this.loop) : asked() && !this.muted) tell('play');
      return play.apply(this, arguments);
    };
  }
  // Protected music and films ask for this before anything plays.
  const access = navigator.requestMediaKeySystemAccess;
  if (access) {
    Navigator.prototype.requestMediaKeySystemAccess = function requestMediaKeySystemAccess() {
      if (asked()) tell('play');
      return access.apply(this, arguments);
    };
  }
})();
