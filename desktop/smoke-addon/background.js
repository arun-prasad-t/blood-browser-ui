browser.runtime.onInstalled.addListener(({ reason }) => browser.storage.local.set({ reason }));

// Answers late, as most add-ons do.
browser.runtime.onMessage.addListener(async (message, sender) => {
  if (message.ask === 'page') {
    await browser.action.setBadgeText({ text: 'ok', tabId: sender.tab.id });
    const { reason } = await browser.storage.local.get({ reason: 'none' });
    const [{ result }] = await browser.scripting.executeScript({ target: { tabId: sender.tab.id }, func: (n) => document.querySelectorAll('p').length * n, args: [10] });
    const data = await (await fetch(new URL('/data', sender.tab.url))).text();
    const back = await browser.tabs.sendMessage(sender.tab.id, 'echo', { frameId: 0 });
    return { reason, result, data, back, name: browser.i18n.getMessage('name') };
  }
  if (message.ask === 'frame') browser.tabs.sendMessage(sender.tab.id, 'frame', { frameId: 0 });
  if (message.ask === 'popup') {
    const [tab] = await browser.tabs.query({ active: true, currentWindow: true });
    await browser.scripting.executeScript({ target: { tabId: tab.id }, func: (title) => { document.title = title; }, args: ['Popup works ' + message.width] });
  }
});

browser.runtime.onConnect.addListener((port) => port.onMessage.addListener((n) => port.postMessage(n + 1)));
