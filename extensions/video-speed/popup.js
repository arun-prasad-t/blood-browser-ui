const box = document.getElementById('speeds');
const state = document.getElementById('state');
const keys = document.getElementById('keys');

(async () => {
  const [tab] = await browser.tabs.query({ active: true, currentWindow: true });
  const ask = (message) => browser.tabs.sendMessage(tab.id, message).catch(() => null);
  const show = (answer) => {
    state.textContent = answer?.speed ? `Playing at ${answer.speed}×` : 'No video on this page. It may need a reload if you just turned this on.';
    for (const b of box.children) {
      b.disabled = !answer?.speed;
      b.setAttribute('aria-pressed', String(Number(b.value) === answer?.speed));
    }
  };
  for (const speed of [0.5, 0.75, 1, 1.25, 1.5, 2, 3, 4]) {
    const b = Object.assign(document.createElement('button'), { value: speed, textContent: speed + '×' });
    b.addEventListener('click', async () => show(await ask({ speed })));
    box.append(b);
  }
  show(await ask({}));
  keys.checked = (await browser.storage.local.get('keys')).keys ?? false;
  keys.addEventListener('change', () => browser.storage.local.set({ keys: keys.checked }));
})();
