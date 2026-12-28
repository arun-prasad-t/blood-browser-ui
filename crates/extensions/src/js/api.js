// Makes the `browser` object for one add-on in one frame. `config` says who and where, and
// `send` hands text and the add-on to the app, and gives back a promise for the answer.
(config, send) => {
  const { manifest, base, kind } = config;
  const content = kind === 'content';
  const self = globalThis;
  // Kept, since scripts may replace them later.
  const { JSON, Promise, Set, Map, Array, Object, Error, setTimeout } = self;
  const me = Array.from(crypto.getRandomValues(new Uint32Array(3)), (n) => n.toString(36)).join('');
  const realFetch = self.fetch?.bind(self);

  const call = async (method, ...args) => {
    const answer = JSON.parse(await send(JSON.stringify({ e: me, m: method, a: args }), config.uuid));
    if ('x' in answer) throw new Error(answer.x);
    return answer.v;
  };
  const quiet = (promise) => { promise.catch(() => {}); };

  // Every function works with a promise, and with a callback as its last argument.
  let lastError = null;
  const both = (run) => (...args) => {
    const done = typeof args[args.length - 1] === 'function' ? args.pop() : null;
    const result = (async () => run(...args))();
    if (!done) return result;
    result.then(
      (value) => done(value),
      (error) => { lastError = { message: String(error?.message ?? error) }; try { done(); } finally { lastError = null; } },
    );
  };
  const remote = (space, names) => Object.fromEntries(names.map((n) => [n, both((...args) => call(space + '.' + n, ...args))]));

  const events = new Map();
  class Listeners {
    #list = new Map();
    constructor(name) { if (name) events.set(name, this); this.name = name; }
    addListener(run, ...rest) {
      if (typeof run !== 'function') throw new TypeError('A listener must be a function');
      this.#list.set(run, rest);
      if (kind === 'background' && this.name) quiet(call('listen', this.name));
    }
    removeListener(run) { this.#list.delete(run); }
    hasListener(run) { return this.#list.has(run); }
    hasListeners() { return this.#list.size > 0; }
    fire(...args) {
      return [...this.#list.keys()].map((run) => {
        try { return run(...args); } catch (error) { console.error(error); return undefined; }
      });
    }
    get size() { return this.#list.size; }
  }
  const on = (name) => new Listeners(name);

  // Requests of pages. The app checks each listener's filter, and calls it by its number.
  const requests = new Map();
  let nextRequest = 0;
  class Requests {
    #keys = new Map();
    constructor(name) { this.name = name; }
    addListener(run, filter, extra) {
      if (typeof run !== 'function') throw new TypeError('A listener must be a function');
      this.removeListener(run);
      const key = ++nextRequest;
      this.#keys.set(run, key);
      requests.set(key, run);
      quiet(call('webRequest.listen', this.name, key, filter ?? {}, extra ?? []));
    }
    removeListener(run) {
      const key = this.#keys.get(run);
      if (!key) return;
      this.#keys.delete(run);
      requests.delete(key);
      quiet(call('webRequest.unlisten', this.name, key));
    }
    hasListener(run) { return this.#keys.has(run); }
    hasListeners() { return this.#keys.size > 0; }
  }
  const request = async ({ ask, listeners, details }) => {
    for (const part of details.requestBody?.raw ?? []) {
      part.bytes = Uint8Array.from(atob(part.base64), (c) => c.charCodeAt(0)).buffer;
      delete part.base64;
    }
    const said = listeners.map(([key, blocks]) => {
      try {
        const result = requests.get(key)?.(details);
        return blocks ? result : null;
      } catch (error) { console.error(error); return null; }
    });
    if (ask === null) return;
    const results = said.some((r) => typeof r?.then === 'function') ? await Promise.all(said.map((r) => Promise.resolve(r).catch(() => null))) : said;
    await call('webRequest.answer', ask, results.filter((r) => r && typeof r === 'object'));
  };
  /** An event that exists but never happens here. */
  const never = () => new Listeners();

  // Messages

  const answer = async (id, data, sender) => {
    let settle;
    const late = new Promise((resolve) => { settle = resolve; });
    const respond = (value) => settle({ value });
    const results = onMessage.fireWith(data, sender, respond);
    let waiting = results.length > 0 && results.some((r) => r === true);
    for (const r of results) {
      if (typeof r?.then !== 'function') continue;
      waiting = true;
      r.then((value) => settle({ value }), (error) => settle({ error: String(error?.message ?? error) }));
    }
    // `respond` may have been called at once, without a sign that it would be.
    const out = waiting ? await late : await Promise.race([late, Promise.resolve().then(() => null)]);
    if (!out) return call('answer', id, 'none');
    if (out.error !== undefined) return call('answer', id, 'error', out.error);
    return call('answer', id, 'value', out.value);
  };
  const onMessage = on('runtime.onMessage');
  onMessage.fireWith = (data, sender, respond) => onMessage.fire(data, sender, respond);

  const ports = new Map();
  const makePort = (id, name, sender) => {
    let open = true;
    const port = {
      name,
      sender,
      error: null,
      onMessage: never(),
      onDisconnect: never(),
      postMessage(data) {
        if (!open) throw new Error('Attempt to postMessage on disconnected port');
        quiet(call('port.send', id, data));
      },
      disconnect() {
        if (!open) return;
        open = false;
        ports.delete(id);
        quiet(call('port.close', id));
      },
      ended(error) {
        open = false;
        ports.delete(id);
        port.error = error ? { message: error } : null;
        lastError = port.error;
        try { port.onDisconnect.fire(port); } finally { lastError = null; }
      },
    };
    Object.defineProperty(port, 'ended', { enumerable: false });
    ports.set(id, port);
    return port;
  };
  let nextPort = 0;
  const connect = (target, info) => {
    const id = me + '/' + ++nextPort;
    const port = makePort(id, String(info?.name ?? ''));
    call('port.open', id, port.name, target).catch((error) => port.ended(String(error?.message ?? error)));
    return port;
  };
  const onConnect = on('runtime.onConnect');

  const storageEvents = {};
  const receive = (push) => {
    switch (push.k) {
      case 'request':
        quiet(request(push));
        break;
      case 'event':
        if (push.name === 'storage.onChanged') {
          const [changes, area] = push.args;
          storageEvents[area]?.fire(changes, area);
        }
        if (push.name === 'menus.onClicked') menuClicks.get(push.args[0]?.menuItemId)?.(...push.args);
        events.get(push.name)?.fire(...push.args);
        break;
      case 'message': quiet(answer(push.id, push.data, push.sender)); break;
      case 'connect':
        if (!onConnect.hasListeners()) return;
        quiet(call('port.accept', push.port));
        onConnect.fire(makePort(push.port, push.name, push.sender));
        break;
      case 'port': { const port = ports.get(push.port); port?.onMessage.fire(push.data, port); break; }
      case 'portEnd': ports.get(push.port)?.ended(push.error); break;
    }
  };
  // The app can't reach into every frame by itself, so each frame keeps one question open.
  const listen = async () => {
    for (let failures = 0; failures < 5;) {
      try {
        for (const push of await call('poll')) {
          try { receive(push); } catch (error) { console.error(error); }
        }
        failures = 0;
      } catch {
        failures++;
        await new Promise((done) => setTimeout(done, 500));
      }
    }
  };
  const hello = () => quiet(call('hello', location.href, window.top === window));
  hello();
  quiet(listen());
  addEventListener('pagehide', () => quiet(call('bye')));
  addEventListener('pageshow', (e) => { if (e.persisted) hello(); });

  // Texts

  const getMessage = (name, values) => {
    name = String(name).toLowerCase();
    const known = { '@@extension_id': config.uuid, '@@ui_locale': config.language.replace('-', '_'), '@@bidi_dir': 'ltr', '@@bidi_reversed_dir': 'rtl', '@@bidi_start_edge': 'left', '@@bidi_end_edge': 'right' };
    if (name in known) return known[name];
    const entry = config.messages[name];
    if (typeof entry?.m !== 'string') return '';
    const list = (values === undefined || values === null ? [] : Array.isArray(values) ? values : [values]).map(String);
    const numbers = (text) => text.replace(/\$(\d)/g, (_, n) => list[n - 1] ?? '');
    return entry.m.replace(/\$\$|\$(\d)|\$([\w@]+)\$/g, (whole, n, place) => {
      if (whole === '$$') return '$';
      if (n) return list[n - 1] ?? '';
      const found = entry.p?.[place.toLowerCase()];
      return typeof found === 'string' ? numbers(found) : '';
    });
  };

  const getURL = (path = '') => base + '/' + String(path).replace(/^\//, '');
  const copy = (value) => (value === undefined ? undefined : JSON.parse(JSON.stringify(value)));

  const areaOf = (area) => {
    const run = remote('storage', ['get', 'set', 'remove', 'clear', 'getBytesInUse']);
    const out = {};
    for (const [name, f] of Object.entries(run)) out[name] = (...args) => f(area, ...args);
    // A callback or `null` can stand where the keys would.
    out.get = both((keys) => call('storage.get', area, keys ?? null));
    out.onChanged = storageEvents[area] = never();
    out.setAccessLevel = both(() => {});
    return out;
  };

  const browser = {
    runtime: {
      id: config.id,
      getURL,
      getManifest: () => copy(manifest),
      get lastError() { return lastError; },
      sendMessage: both((...args) => {
        // An id in front means another add-on, unless it is our own.
        if (args.length > 1 && typeof args[0] === 'string' && args[0] === config.id) args.shift();
        else if (args.length > 1 && typeof args[0] === 'string' && /@|^\{.*\}$/.test(args[0])) throw new Error('Could not establish connection. Receiving end does not exist.');
        return call('runtime.sendMessage', args[0] ?? null);
      }),
      connect: (...args) => connect(null, args.find((a) => a && typeof a === 'object')),
      onMessage,
      onConnect,
      onMessageExternal: never(),
      onConnectExternal: never(),
      getPlatformInfo: both(() => config.platform),
      getBrowserInfo: both(() => config.browser),
      PlatformOs: { MAC: 'mac', WIN: 'win', ANDROID: 'android', LINUX: 'linux' },
      OnInstalledReason: { INSTALL: 'install', UPDATE: 'update', BROWSER_UPDATE: 'browser_update' },
    },
    i18n: {
      getMessage,
      getUILanguage: () => config.language,
      getAcceptLanguages: both(() => [...navigator.languages]),
      detectLanguage: both(() => ({ isReliable: false, languages: [] })),
    },
    storage: { local: areaOf('local'), sync: areaOf('sync'), session: areaOf('session'), managed: { get: both(() => ({})), onChanged: never() }, onChanged: on('storage.onChanged') },
    extension: {
      getURL,
      inIncognitoContext: config.private,
      isAllowedIncognitoAccess: both(() => config.privateAllowed),
      isAllowedFileSchemeAccess: both(() => false),
      ViewType: { TAB: 'tab', POPUP: 'popup', SIDEBAR: 'sidebar' },
    },
  };
  const menuClicks = new Map();

  if (!content) {
    const picture = (data) => {
      if (typeof data === 'string') return data;
      const canvas = document.createElement('canvas');
      [canvas.width, canvas.height] = [data.width, data.height];
      canvas.getContext('2d').putImageData(data, 0, 0);
      return canvas.toDataURL();
    };
    const absolute = (path) => (typeof path === 'string' && !path.startsWith('data:') ? new URL(path, location.href).pathname : path);
    const bySize = (value, change) => (value && typeof value === 'object' && !(value instanceof ImageData) ? Object.fromEntries(Object.entries(value).map(([k, v]) => [k, change(v)])) : value && change(value));

    Object.assign(browser.runtime, remote('runtime', ['openOptionsPage', 'reload', 'setUninstallURL']), {
      onInstalled: on('runtime.onInstalled'),
      onStartup: on('runtime.onStartup'),
      onSuspend: never(),
      onSuspendCanceled: never(),
      onUpdateAvailable: never(),
      getBackgroundPage: both(() => (kind === 'background' ? window : null)),
      requestUpdateCheck: both(() => ['no_update', {}]),
    });
    Object.assign(browser.extension, { getBackgroundPage: () => (kind === 'background' ? window : null), getViews: () => [window] });

    browser.tabs = {
      ...remote('tabs', ['query', 'get', 'getCurrent', 'create', 'update', 'remove', 'reload', 'duplicate', 'goBack', 'goForward', 'getZoom', 'setZoom', 'discard', 'executeScript', 'insertCSS', 'removeCSS', 'detectLanguage']),
      sendMessage: both((tab, data, options) => call('tabs.sendMessage', tab, data ?? null, options ?? {})),
      connect: (tab, info) => connect({ tab, frame: info?.frameId }, info),
      ...Object.fromEntries(['onCreated', 'onUpdated', 'onRemoved', 'onActivated'].map((n) => [n, on('tabs.' + n)])),
      onHighlighted: never(), onMoved: never(), onReplaced: never(), onAttached: never(), onDetached: never(), onZoomChange: never(),
      TAB_ID_NONE: -1,
    };
    const windows = remote('windows', ['get', 'getCurrent', 'getLastFocused', 'getAll', 'create', 'update', 'remove']);
    browser.windows = { ...windows, onFocusChanged: never(), onCreated: never(), onRemoved: never(), WINDOW_ID_NONE: -1, WINDOW_ID_CURRENT: -2 };

    const button = {
      ...remote('action', ['setTitle', 'getTitle', 'setBadgeText', 'getBadgeText', 'setBadgeBackgroundColor', 'getBadgeBackgroundColor', 'setBadgeTextColor', 'setPopup', 'getPopup', 'enable', 'disable', 'isEnabled', 'openPopup', 'getUserSettings']),
      setIcon: both((details) => call('action.setIcon', { tabId: details.tabId, icon: details.imageData ? bySize(details.imageData, picture) : bySize(details.path, absolute) })),
      onClicked: on('action.onClicked'),
      show: both(() => {}),
      hide: both(() => {}),
    };
    for (const name of ['action', 'browser_action', 'page_action']) {
      if (manifest[name]) browser[name.replace(/_a/, 'A')] = button;
    }

    // Code given as a function travels as its text.
    const place = (details) => {
      const { func, args, files, ...rest } = details;
      if (typeof func !== 'function') return { ...rest, files: files?.map(absolute) };
      return { ...rest, code: '(' + func + ')(...' + JSON.stringify(args ?? []) + ')' };
    };
    browser.scripting = {
      executeScript: both((details) => call('scripting.executeScript', place(details))),
      insertCSS: both((details) => call('scripting.insertCSS', place(details))),
      removeCSS: both((details) => call('scripting.removeCSS', place(details))),
      ...remote('scripting', ['registerContentScripts', 'getRegisteredContentScripts', 'unregisterContentScripts', 'updateContentScripts']),
      ExecutionWorld: { ISOLATED: 'ISOLATED', MAIN: 'MAIN' },
    };
    browser.contentScripts = {
      register: both(async (details) => {
        const id = await call('contentScripts.register', details);
        return { unregister: both(() => call('contentScripts.unregister', id)) };
      }),
    };

    browser.permissions = { ...remote('permissions', ['contains', 'getAll', 'request', 'remove']), onAdded: on('permissions.onAdded'), onRemoved: on('permissions.onRemoved') };
    browser.commands = { getAll: both(() => Object.entries(manifest.commands ?? {}).map(([name, c]) => ({ name, description: c.description ?? '', shortcut: '' }))), onCommand: never(), update: both(() => {}), reset: both(() => {}) };
    const idle = never();
    browser.idle = { queryState: both(() => 'active'), setDetectionInterval() {}, onStateChanged: idle };

    const allowed = new Set([...(manifest.permissions ?? []), ...(manifest.optional_permissions ?? [])]);
    if (allowed.has('alarms')) browser.alarms = { ...remote('alarms', ['get', 'getAll', 'clear', 'clearAll']), create: (name, info) => (typeof name === 'object' ? call('alarms.create', '', name) : call('alarms.create', name, info)), onAlarm: on('alarms.onAlarm') };
    if (allowed.has('notifications')) {
      browser.notifications = {
        ...remote('notifications', ['clear', 'getAll']),
        create: both((id, options) => (typeof id === 'object' ? call('notifications.create', null, id) : call('notifications.create', id, options))),
        update: both((id, options) => call('notifications.create', id, options).then(() => true)),
        onClicked: never(), onClosed: never(), onButtonClicked: never(), onShown: never(),
      };
    }
    if (allowed.has('menus') || allowed.has('contextMenus')) {
      let next = 0;
      const menus = {
        ...remote('menus', ['remove', 'removeAll', 'refresh']),
        create(properties, done) {
          const { onclick, ...rest } = properties;
          const id = rest.id ?? 'menu-' + ++next;
          if (onclick) menuClicks.set(id, onclick);
          const made = call('menus.create', { ...rest, id });
          done ? both(() => made)(done) : quiet(made);
          return id;
        },
        update: both((id, { onclick, ...rest }) => { if (onclick) menuClicks.set(id, onclick); return call('menus.update', id, rest); }),
        onClicked: on('menus.onClicked'),
        onShown: never(),
        onHidden: never(),
        ContextType: Object.fromEntries(['all', 'page', 'frame', 'selection', 'link', 'editable', 'image', 'video', 'audio', 'action', 'browser_action', 'page_action', 'tab'].map((c) => [c.toUpperCase(), c])),
      };
      browser.menus = browser.contextMenus = menus;
    }
    if (allowed.has('webNavigation')) {
      browser.webNavigation = {
        ...remote('webNavigation', ['getFrame', 'getAllFrames']),
        ...Object.fromEntries(['onBeforeNavigate', 'onCommitted', 'onDOMContentLoaded', 'onCompleted'].map((n) => [n, on('webNavigation.' + n)])),
        onErrorOccurred: never(), onCreatedNavigationTarget: never(), onReferenceFragmentUpdated: never(), onHistoryStateUpdated: on('webNavigation.onHistoryStateUpdated'), onTabReplaced: never(),
      };
    }
    // Settings that this browser has no switch for. They can be read, and say that they can't be changed.
    if (allowed.has('privacy')) {
      const fixed = (value) => ({ get: both(() => ({ value, levelOfControl: 'not_controllable' })), set: both(() => false), clear: both(() => false), onChange: never() });
      const all = (values) => Object.fromEntries(Object.entries(values).map(([name, value]) => [name, fixed(value)]));
      browser.privacy = {
        network: all({ networkPredictionEnabled: true, peerConnectionEnabled: true, webRTCIPHandlingPolicy: 'default', globalPrivacyControl: false, httpsOnlyMode: 'never', tlsVersionRestriction: {} }),
        services: all({ passwordSavingEnabled: false }),
        websites: all({ thirdPartyCookiesAllowed: true, hyperlinkAuditingEnabled: true, referrersEnabled: true, resistFingerprinting: false, firstPartyIsolate: false, trackingProtectionMode: 'never', cookieConfig: { behavior: 'allow_all', nonPersistentCookies: false } }),
      };
    }
    if (allowed.has('cookies')) {
      const no = both(() => { throw new Error("Cookies can't be read or changed in this browser"); });
      browser.cookies = { get: both(() => null), getAll: both(() => []), set: no, remove: both(() => null), getAllCookieStores: both(() => [{ id: 'firefox-default', incognito: false, tabIds: [] }]), onChanged: never(), SameSiteStatus: { NO_RESTRICTION: 'no_restriction', LAX: 'lax', STRICT: 'strict' }, OnChangedCause: {} };
    }
    if (allowed.has('contextualIdentities')) {
      const no = both(() => { throw new Error('Containers are not available in this browser'); });
      browser.contextualIdentities = { query: no, get: no, create: no, update: no, remove: no, onCreated: never(), onRemoved: never(), onUpdated: never() };
    }
    if (allowed.has('proxy')) {
      const setting = { get: both(() => ({ value: { proxyType: 'system' }, levelOfControl: 'not_controllable' })), set: both(() => false), clear: both(() => false), onChange: never() };
      browser.proxy = { settings: setting, onRequest: never(), onError: never() };
    }
    if (allowed.has('dns')) browser.dns = { resolve: both(() => { throw new Error('Names can\'t be looked up in this browser'); }) };
    browser.management = {
      getSelf: both(() => ({ id: config.id, name: manifest.name, version: manifest.version, description: manifest.description ?? '', type: 'extension', enabled: true, installType: 'normal', mayDisable: true, permissions: manifest.permissions ?? [], hostPermissions: manifest.host_permissions ?? [], optionsUrl: '', icons: [] })),
      getAll: both(() => []),
      onEnabled: never(), onDisabled: never(), onInstalled: never(), onUninstalled: never(),
    };
    if (allowed.has('history')) browser.history = { ...remote('history', ['search', 'addUrl', 'deleteUrl', 'getVisits']), onVisited: never(), onVisitRemoved: never(), onTitleChanged: never() };
    if (allowed.has('bookmarks')) browser.bookmarks = { ...remote('bookmarks', ['search', 'getTree', 'get', 'getChildren', 'getRecent', 'create', 'remove']), onCreated: never(), onRemoved: never(), onChanged: never(), onMoved: never() };
    if (allowed.has('downloads')) browser.downloads = { download: both((details) => call('downloads.download', details)), onCreated: never(), onChanged: never(), onErased: never() };
    if (allowed.has('declarativeNetRequest') || allowed.has('declarativeNetRequestWithHostAccess')) {
      browser.declarativeNetRequest = {
        ...remote('declarativeNetRequest', ['updateDynamicRules', 'getDynamicRules', 'updateSessionRules', 'getSessionRules', 'updateEnabledRulesets', 'getEnabledRulesets', 'isRegexSupported']),
        DYNAMIC_RULESET_ID: '_dynamic', SESSION_RULESET_ID: '_session', MAX_NUMBER_OF_DYNAMIC_RULES: 5000, MAX_NUMBER_OF_SESSION_RULES: 5000,
      };
    }
    if (allowed.has('webRequest')) {
      const names = ['onBeforeRequest', 'onBeforeSendHeaders', 'onSendHeaders', 'onHeadersReceived', 'onResponseStarted', 'onBeforeRedirect', 'onCompleted', 'onErrorOccurred'];
      const types = ['main_frame', 'sub_frame', 'stylesheet', 'script', 'image', 'font', 'object', 'xmlhttprequest', 'ping', 'csp_report', 'media', 'websocket', 'beacon', 'web_manifest', 'other'];
      const list = (...values) => Object.fromEntries(values.map((v) => [v.toUpperCase(), v]));
      browser.webRequest = {
        ...Object.fromEntries(names.map((n) => [n, kind === 'background' ? new Requests(n) : never()])),
        onAuthRequired: never(),
        handlerBehaviorChanged: both(() => {}),
        getSecurityInfo: both(() => ({ state: 'broken' })),
        MAX_HANDLER_BEHAVIOR_CHANGED_CALLS_PER_10_MINUTES: 20,
        ResourceType: list(...types),
        OnBeforeRequestOptions: list('blocking', 'requestBody'),
        OnBeforeSendHeadersOptions: list('requestHeaders', 'blocking'),
        OnSendHeadersOptions: list('requestHeaders'),
        OnHeadersReceivedOptions: list('blocking', 'responseHeaders'),
        OnResponseStartedOptions: list('responseHeaders'),
        OnBeforeRedirectOptions: list('responseHeaders'),
        OnCompletedOptions: list('responseHeaders'),
      };
    }

    // Requests to other sites go through the app, which checks them against the add-on's permissions.
    const toBase64 = (bytes) => { let s = ''; for (let i = 0; i < bytes.length; i += 32768) s += String.fromCharCode(...bytes.subarray(i, i + 32768)); return btoa(s); };
    const fromBase64 = (text) => Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
    self.fetch = async (input, init) => {
      const asked = new URL(typeof input === 'string' || input instanceof URL ? input : input.url, location.href);
      if (!/^https?:$/.test(asked.protocol) || asked.href.startsWith(base + '/')) return realFetch(input, init);
      const request = new Request(input instanceof URL ? input.href : input, init);
      const signal = init?.signal ?? request.signal;
      signal?.throwIfAborted?.();
      const body = /^(GET|HEAD)$/.test(request.method) ? null : toBase64(new Uint8Array(await request.arrayBuffer()));
      const headers = [...request.headers];
      const stopped = new Promise((_, fail) => signal?.addEventListener('abort', () => fail(signal.reason ?? new DOMException('Aborted', 'AbortError')), { once: true }));
      const answer = await Promise.race([call('fetch', { url: request.url, method: request.method, headers, body }).catch((error) => { throw new TypeError(error.message); }), stopped]);
      const empty = [101, 204, 205, 304].includes(answer.status) || request.method === 'HEAD';
      const response = new Response(empty ? null : fromBase64(answer.body), { status: answer.status, statusText: answer.statusText, headers: answer.headers });
      Object.defineProperties(response, { url: { value: answer.url }, redirected: { value: answer.url !== request.url } });
      return response;
    };
    const RealXHR = self.XMLHttpRequest;
    self.XMLHttpRequest = class XMLHttpRequest extends EventTarget {
      static UNSENT = 0; static OPENED = 1; static HEADERS_RECEIVED = 2; static LOADING = 3; static DONE = 4;
      UNSENT = 0; OPENED = 1; HEADERS_RECEIVED = 2; LOADING = 3; DONE = 4;
      readyState = 0; status = 0; statusText = ''; response = null; responseURL = ''; responseType = ''; timeout = 0; withCredentials = false;
      upload = new EventTarget();
      #ask = null; #headers = []; #answer = null; #text = ''; #stop = null; #sync = null; #type = null;
      open(method, url, async = true) {
        this.#ask = { method, url: new URL(url, location.href).href };
        this.#headers = [];
        this.#sync = null;
        if (!async) { this.#sync = new RealXHR(); this.#sync.open(method, url, false); }
        this.#state(1);
      }
      setRequestHeader(name, value) { this.#headers.push([name, value]); this.#sync?.setRequestHeader(name, value); }
      overrideMimeType(type) { this.#type = type; }
      getResponseHeader(name) { return this.#answer?.headers.get(name) ?? null; }
      getAllResponseHeaders() { return this.#answer ? [...this.#answer.headers].map(([k, v]) => k + ': ' + v + '\r\n').join('') : ''; }
      get responseText() { return this.#text; }
      get responseXML() { return this.#text ? new DOMParser().parseFromString(this.#text, 'text/xml') : null; }
      abort() { this.#stop?.abort(); }
      #state(n) { this.readyState = n; this.#fire('readystatechange'); }
      #fire(type) {
        const event = new ProgressEvent(type);
        this.dispatchEvent(event);
        this['on' + type]?.call(this, event);
      }
      send(body = null) {
        if (this.#sync) {
          this.#sync.send(body);
          ({ status: this.status, statusText: this.statusText, responseURL: this.responseURL } = this.#sync);
          this.#text = this.response = this.#sync.responseText;
          return this.#state(4);
        }
        quiet(this.#run(body));
      }
      async #run(body) {
        this.#stop = new AbortController();
        let late = false;
        const timer = this.timeout > 0 && setTimeout(() => { late = true; this.#stop.abort(); }, this.timeout);
        try {
          this.#fire('loadstart');
          const { method, url } = this.#ask;
          const a = await fetch(url, { method, headers: this.#headers, body: /^(GET|HEAD)$/i.test(method) ? undefined : body, signal: this.#stop.signal });
          this.#answer = a;
          [this.status, this.statusText, this.responseURL] = [a.status, a.statusText, a.url || url];
          this.#state(2);
          const bytes = await a.arrayBuffer();
          const type = this.#type ?? a.headers.get('content-type') ?? '';
          switch (this.responseType) {
            case 'arraybuffer': this.response = bytes; break;
            case 'blob': this.response = new Blob([bytes], { type }); break;
            default: {
              this.#text = new TextDecoder(/charset=([\w-]+)/i.exec(type)?.[1] ?? 'utf-8').decode(bytes);
              if (this.responseType === 'json') { try { this.response = JSON.parse(this.#text); } catch { this.response = null; } }
              else if (this.responseType === 'document') this.response = new DOMParser().parseFromString(this.#text, 'text/html');
              else this.response = this.#text;
            }
          }
          this.#state(4);
          this.#fire('load');
        } catch {
          this.status = 0;
          this.#state(4);
          this.#fire(late ? 'timeout' : this.#stop.signal.aborted ? 'abort' : 'error');
        }
        clearTimeout(timer);
        this.#fire('loadend');
      }
    };
    self.close = () => quiet(call('closeSelf'));
    // WebKit has none of these.
    self.requestIdleCallback ??= (run) => setTimeout(() => run({ didTimeout: false, timeRemaining: () => 10 }), 1);
    self.cancelIdleCallback ??= (id) => clearTimeout(id);
    // Links in add-on pages lead to ordinary tabs.
    addEventListener('click', (e) => {
      const link = e.target?.closest?.('a[href]');
      if (e.defaultPrevented || !link || !/^https?:/.test(link.href) || link.href.startsWith(base + '/')) return;
      e.preventDefault();
      quiet(call('tabs.create', { url: link.href }));
    });
    const realOpen = self.open?.bind(self);
    self.open = (url, ...rest) => { if (!url) return realOpen(url, ...rest); quiet(call('tabs.create', { url: String(url) })); return null; };
    if (kind === 'background') addEventListener('load', () => setTimeout(() => quiet(call('ready')), 0));
    if (kind === 'popup') {
      addEventListener('DOMContentLoaded', () => {
        const tell = () => {
          const r = document.body.getBoundingClientRect();
          quiet(call('popupSize', Math.ceil(Math.max(r.width, document.body.scrollWidth)), Math.ceil(Math.max(r.height, document.body.scrollHeight))));
        };
        tell();
        new ResizeObserver(tell).observe(document.body);
      });
    }
  } else {
    // Files of the add-on itself, which the page's own rules would keep out.
    self.fetch = async (input, init) => {
      const url = String(input?.url ?? input);
      if (!url.startsWith(base + '/')) return realFetch(input, init);
      const { type, body } = await call('resource', url);
      return new Response(Uint8Array.from(atob(body), (c) => c.charCodeAt(0)), { headers: { 'content-type': type } });
    };
    self.cloneInto ??= (value) => value;
    self.exportFunction ??= (run, target, options) => { if (options?.defineAs) target[options.defineAs] = run; return run; };
  }
  return { browser, call };
}
