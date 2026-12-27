(async () => {
  if (window.top !== window) {
    // The background page passes it on to the top frame.
    browser.runtime.sendMessage({ ask: 'frame' });
    return;
  }
  let heard;
  const frame = new Promise((done) => { heard = done; });
  browser.runtime.onMessage.addListener((message, _, respond) => {
    if (message === 'frame') return heard(message);
    setTimeout(respond, 10, message + '!');
    return true;
  });
  if (document.readyState === 'loading') await new Promise((done) => addEventListener('load', done));
  const port = browser.runtime.connect({ name: 'count' });
  const count = new Promise((done) => port.onMessage.addListener(done));
  port.postMessage(1);
  const { reason, result, data, back, name } = await browser.runtime.sendMessage({ ask: 'page' });
  const color = getComputedStyle(document.body).color;
  // The page wrote down what it can see of us.
  const seen = document.body.dataset.sees;
  document.title = ['Add-on works', name, reason, result, data, back, await count, await frame, color, seen, typeof fromPage].join(' ');
})().catch((e) => { document.title = 'Add-on failed: ' + e.message; });
