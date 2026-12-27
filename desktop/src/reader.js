// Shows only the text and pictures of an article, over the page. Run again, it goes away.
// Says 'on', 'off' or 'none'. Finding the article is Firefox's own code, Readability.
((colors) => {
  const id = 'bloodkite-reader';
  const old = document.getElementById(id);
  if (old) { old.remove(); return 'off'; }
  const Readability = (() => { const module = {}; $READABILITY; return module.exports; })();
  // Works on a copy, since it takes the page apart.
  const article = new Readability(document.cloneNode(true)).parse();
  if (!article?.content || article.length < 250) return 'none';

  const host = document.createElement('div');
  host.id = id;
  host.popover = 'manual';
  host.style.cssText = 'all: initial; position: fixed; inset: 0; width: 100%; height: 100%; margin: 0; padding: 0; border: 0; overflow: auto; z-index: 2147483647; background: ' + colors.surface;
  const root = host.attachShadow({ mode: 'closed' });
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(`
    article { max-width: 42rem; margin: 0 auto; padding: 3rem 1.5rem 6rem; font: 1.25rem/1.6 system-ui, sans-serif; color: ${colors.text}; overflow-wrap: break-word }
    h1 { font-size: 2.2rem; line-height: 1.2; margin: 0 0 .75rem }
    .from { color: ${colors.quiet}; font-size: 1rem; margin: 0 0 2.5rem }
    a { color: ${colors.accent} }
    img, video, svg, figure, iframe { max-width: 100%; height: auto; margin-inline: 0 }
    figcaption, small { color: ${colors.quiet}; font-size: 1rem }
    pre { overflow-x: auto; font-size: 1rem } blockquote { margin-inline: 0; padding-left: 1.25rem; border-left: 3px solid ${colors.line} }
    table { border-collapse: collapse; display: block; overflow-x: auto } td, th { border: 1px solid ${colors.line}; padding: .4rem .6rem }`);
  root.adoptedStyleSheets = [sheet];
  const body = document.createElement('article');
  body.lang = article.lang ?? '';
  body.dir = article.dir ?? 'auto';
  const title = document.createElement('h1');
  title.textContent = article.title;
  const from = document.createElement('p');
  from.className = 'from';
  const minutes = Math.max(1, Math.round(article.length / 1100));
  from.textContent = [article.byline, article.siteName ?? location.hostname, minutes + ' min'].filter(Boolean).join(', ');
  const text = document.createElement('div');
  // Parsed apart from the page, so that nothing in it runs. Handlers go too.
  const parsed = new DOMParser().parseFromString(article.content, 'text/html');
  for (const e of parsed.querySelectorAll('*'))
    for (const { name, value } of [...e.attributes])
      if (/^on/i.test(name) || name === 'style' || (/^(href|src|action|formaction)$/i.test(name) && /^\s*javascript:/i.test(value))) e.removeAttribute(name);
  text.append(...parsed.body.childNodes);
  body.append(title, from, text);
  root.append(body);
  document.documentElement.append(host);
  host.showPopover?.();
  host.tabIndex = -1;
  host.focus();
  return 'on';
})($COLORS)
