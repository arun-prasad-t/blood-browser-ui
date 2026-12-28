// Sites where ads are allowed are kept in one rule, which also tells which boxes to tick.
const RULE = 1;
const on = document.getElementById('on');

(async () => {
  const [tab] = await browser.tabs.query({ active: true, currentWindow: true });
  const site = /^https?:/.test(tab?.url ?? '') ? new URL(tab.url).hostname.replace(/^www\./, '') : '';
  document.getElementById('site').textContent = site || 'This page has no ads to block.';
  on.disabled = !site;
  const [rule] = await browser.declarativeNetRequest.getDynamicRules();
  const allowed = new Set(rule?.condition.requestDomains);
  on.checked = !allowed.has(site);
  on.addEventListener('change', async () => {
    if (on.checked) allowed.delete(site);
    else allowed.add(site);
    const sites = [...allowed];
    await browser.declarativeNetRequest.updateDynamicRules({
      removeRuleIds: [RULE],
      addRules: sites.length ? [{ id: RULE, priority: 10, action: { type: 'allowAllRequests' }, condition: { requestDomains: sites, resourceTypes: ['main_frame'] } }] : [],
    });
    // The hidden places have to come back too.
    await browser.scripting.unregisterContentScripts();
    if (sites.length) {
      await browser.scripting.registerContentScripts([{ id: 'show', js: ['show.js'], matches: sites.map((s) => `*://*.${s}/*`), runAt: 'document_start' }]);
    }
    await browser.tabs.reload(tab.id);
    window.close();
  });
})();
