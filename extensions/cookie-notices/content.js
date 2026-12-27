// Presses the button that says no. A notice without one is left alone, unless hide.css knows it.
(() => {
  // The buttons of the consent services that many sites share.
  const known = [
    '#onetrust-reject-all-handler', '.ot-pc-refuse-all-handler',
    '#CybotCookiebotDialogBodyButtonDecline', '#CybotCookiebotDialogBodyLevelButtonLevelOptinDeclineAll',
    '#didomi-notice-disagree-button', '.didomi-continue-without-agreeing',
    '#truste-consent-required', '.cky-btn-reject', '.cmplz-deny', '.osano-cm-denyAll', '.osano-cm-deny',
    '.klaro .cn-decline', '.iubenda-cs-reject-btn', '#axeptio_btn_dismiss', '#tarteaucitronAllDenied2',
    '.fc-cta-do-not-consent', '#cookiescript_reject', '.cc-deny', '.moove-gdpr-infobar-reject-btn', '#wt-cli-reject-btn', '#cn-refuse-cookie',
  ].join(',');
  const place = '[id*="cookie" i], [class*="cookie" i], [id*="consent" i], [class*="consent" i], [id*="gdpr" i], [class*="gdpr" i], [aria-label*="cookie" i]';
  const no = new Set([
    'reject', 'reject all', 'reject all cookies', 'reject cookies', 'decline', 'decline all', 'deny', 'deny all', 'refuse', 'refuse all', 'disagree', 'i do not accept',
    'only necessary', 'necessary only', 'only necessary cookies', 'necessary cookies only', 'use necessary cookies only', 'essential only', 'only essential cookies', 'continue without accepting', 'reject non-essential', 'reject optional cookies',
    'ablehnen', 'alle ablehnen', 'alles ablehnen', 'nur notwendige', 'nur notwendige cookies', 'nur essenzielle cookies', 'tout refuser', 'refuser', 'continuer sans accepter', 'je refuse',
    'rechazar', 'rechazar todo', 'rechazar todas', 'rifiuta', 'rifiuta tutto', 'rifiuta tutti', 'rejeitar', 'rejeitar tudo', 'rejeitar todos', 'recusar', 'weigeren', 'alles weigeren', 'alles afwijzen',
    'avvisa alla', 'afvis alle', 'avvis alle', 'hylkää kaikki', 'odrzuć', 'odrzuć wszystkie', 'odmítnout vše', 'odmítnout',
  ]);
  const inside = window.top !== window;
  // A frame of a consent service is a notice as a whole.
  const service = inside && /consent|privacy|cookie|cmp|gdpr/i.test(location.host + location.pathname);

  const find = () => {
    const button = document.querySelector(known);
    if (button) return button;
    for (const root of service ? [document] : document.querySelectorAll(place)) {
      for (const b of root.querySelectorAll('button, [role="button"], a, input[type="button"], input[type="submit"]')) {
        if (no.has((b.innerText || b.value || '').trim().toLowerCase().replace(/\s+/g, ' ').replace(/[.!]$/, ''))) return b;
      }
    }
    return null;
  };

  let due = 0;
  const stop = () => { watch.disconnect(); clearTimeout(due); due = -1; };
  const look = () => {
    due = 0;
    const button = find();
    if (!button) return;
    button.click();
    stop();
  };
  const watch = new MutationObserver(() => { due ||= setTimeout(look, 200); });
  look();
  if (due < 0) return;
  watch.observe(document.documentElement, { childList: true, subtree: true });
  // Notices come early. Later, something else may have the same words.
  setTimeout(stop, 15000);
})();
