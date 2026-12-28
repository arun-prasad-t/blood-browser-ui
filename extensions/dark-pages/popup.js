const on = document.getElementById('on');

(async () => {
  const [tab] = await browser.tabs.query({ active: true, currentWindow: true });
  const site = /^https?:/.test(tab?.url ?? '') ? new URL(tab.url).hostname.replace(/^www\./, '') : '';
  document.getElementById('site').textContent = site || 'Only web pages can turn dark.';
  on.disabled = !site;
  const { off = [] } = await browser.storage.local.get('off');
  on.checked = !off.includes(site);
  on.addEventListener('change', () => browser.storage.local.set({ off: on.checked ? off.filter((s) => s !== site) : [...new Set([...off, site])] }));
})();
