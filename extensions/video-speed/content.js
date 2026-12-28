(() => {
  let speed = null;
  let keys = false;
  const all = () => [...document.querySelectorAll('video, audio')];
  const use = (e) => { if (speed && e.playbackRate !== speed) e.playbackRate = speed; };
  const set = (to) => {
    speed = Math.min(4, Math.max(0.25, Math.round(to * 100) / 100));
    all().forEach(use);
  };

  // Players set the speed back whenever they load something new. These events don't bubble.
  for (const type of ['play', 'loadeddata', 'playing']) document.addEventListener(type, (e) => { if (e.target instanceof HTMLMediaElement) use(e.target); }, true);

  browser.runtime.onMessage.addListener((message) => {
    if (message.speed) set(message.speed);
    const media = all();
    // Frames without a video say nothing, so that one with a video can.
    if (media.length) return Promise.resolve({ speed: media[0].playbackRate });
  });

  browser.storage.local.get('keys').then((s) => { keys = s.keys ?? false; });
  browser.storage.onChanged.addListener((c) => { if (c.keys) keys = c.keys.newValue ?? false; });
  addEventListener('keydown', (e) => {
    const step = { KeyS: -0.25, KeyD: 0.25, KeyR: 0 }[e.code];
    if (!keys || step === undefined || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
    if (e.composedPath()[0].closest?.('input, textarea, select, [contenteditable]')) return;
    const [first] = all();
    if (!first) return;
    set(step ? first.playbackRate + step : 1);
    e.preventDefault();
    e.stopImmediatePropagation();
  }, true);
})();
