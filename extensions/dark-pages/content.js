// Turns the colours of the whole page around, and those of pictures back again.
(async () => {
  const site = location.hostname.replace(/^www\./, '');
  const turn = 'invert(0.92) hue-rotate(180deg)';
  const media = 'img, picture, video, canvas, embed, object, svg image, iframe[allowfullscreen], [style*="background-image"]';
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(`
    html { filter: ${turn} !important; background-color: #fff !important; }
    /* Not every engine turns the background of the whole page around. */
    html::before { content: ""; position: fixed; inset: 0; z-index: -2147483648; background: #fff; }
    :is(${media}) { filter: ${turn} !important; }
    picture img, [style*="background-image"] :is(${media}) { filter: none !important; }
  `);
  const has = () => document.adoptedStyleSheets.indexOf(sheet) >= 0;
  const set = (on) => {
    if (on === has()) return;
    if (on) document.adoptedStyleSheets.push(sheet);
    else document.adoptedStyleSheets.splice(document.adoptedStyleSheets.indexOf(sheet), 1);
  };

  // A page that has chosen no colour is white.
  const isDark = () => {
    const was = has();
    set(false);
    let dark = /dark/.test(getComputedStyle(document.documentElement).colorScheme) && matchMedia('(prefers-color-scheme: dark)').matches;
    for (const e of [document.body, document.documentElement]) {
      const [r, g, b, a = 1] = (e && getComputedStyle(e).backgroundColor.match(/[\d.]+/g)?.map(Number)) ?? [0, 0, 0, 0];
      if (a < 0.5) continue;
      dark = 0.3 * r + 0.59 * g + 0.11 * b < 110;
      break;
    }
    set(was);
    return dark;
  };

  let wanted = false;
  const look = () => set(wanted && !(document.body && isDark()));
  const read = async () => {
    const { off = [] } = await browser.storage.local.get('off');
    wanted = !off.includes(site);
    look();
  };
  browser.storage.onChanged.addListener(read);
  document.addEventListener('DOMContentLoaded', look);
  addEventListener('load', look);
  await read();
})();
