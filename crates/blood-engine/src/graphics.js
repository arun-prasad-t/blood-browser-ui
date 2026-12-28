// Runs among the page's own scripts, the only place where it shows that a page draws in 3D. Small and
// hidden canvases don't count: many sites use those to recognise browsers.
(() => {
  const get = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = function getContext(kind, ...rest) {
    if (/^(experimental-)?webg/.test(kind)) {
      setTimeout(() => {
        const r = this.getBoundingClientRect();
        if (r.width >= 200 && r.height >= 150) dispatchEvent(new Event('bloodkite-3d'));
      }, 1000);
    }
    return get.call(this, kind, ...rest);
  };
})();
