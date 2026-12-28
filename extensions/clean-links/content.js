// Codes that tell sites where a visitor came from, or who they are.
(() => {
  const codes = /^(utm_\w+|fbclid|gclid|gclsrc|dclid|gbraid|wbraid|gad_source|gad_campaignid|msclkid|yclid|ysclid|twclid|ttclid|li_fat_id|igshid|igsh|mc_cid|mc_eid|_hsenc|_hsmi|__hstc|__hssc|__hsfp|mkt_tok|vero_id|oly_enc_id|oly_anon_id|epik|srsltid|_openstat|wickedid|rb_clickid|s_kwcid|ef_id|_branch_match_id)$/i;
  // Pages that only count a click, and the part of their address that says where it leads.
  const detours = [
    [/^(www\.)?google\.[a-z.]+$/, '/url', ['q', 'url']],
    [/^lm?\.(facebook|instagram)\.com$/, '/', ['u']],
    [/^(www\.)?youtube\.com$/, '/redirect', ['q']],
    [/^out\.reddit\.com$/, '/', ['url']],
    [/^(www\.)?duckduckgo\.com$/, '/l/', ['uddg']],
    [/^(www\.)?linkedin\.com$/, '/redir/redirect', ['url']],
  ];

  // Everything else in the address stays letter by letter as it was.
  const clean = (address) => {
    let url;
    try { url = new URL(address); } catch { return address; }
    if (!/^https?:$/.test(url.protocol)) return address;
    for (const [host, path, names] of detours) {
      if (!host.test(url.hostname) || !url.pathname.startsWith(path)) continue;
      const to = names.map((n) => url.searchParams.get(n)).find((t) => /^https?:\/\//.test(t ?? ''));
      if (to) return clean(to);
    }
    if (!url.search) return address;
    const parts = url.search.slice(1).split('&');
    const kept = parts.filter((p) => !codes.test(p.split('=')[0]));
    if (kept.length === parts.length) return address;
    url.search = kept.join('&');
    return url.href;
  };

  const here = clean(location.href);
  if (here !== location.href && new URL(here).origin === location.origin) history.replaceState(history.state, '', here);

  const tidy = (e) => {
    const link = e.composedPath().find((n) => n.localName === 'a' && n.href);
    if (!link) return;
    const to = clean(String(link.href));
    if (to !== link.href) link.href = to;
    link.removeAttribute('ping');
  };
  // Sites may put their code back in just before a click, so the last of these counts too.
  for (const type of ['mousedown', 'keydown', 'contextmenu', 'click']) addEventListener(type, tidy, true);
})();
