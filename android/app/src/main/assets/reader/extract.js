// Finds the article on the page and returns it as JSON, or '' if there is none. The finding is Readability, the code
// of Firefox's reader view. The app shows the result in a view of its own, where no scripts run.
(() => {
  const Readability = (() => { const module = {}; $READABILITY; return module.exports; })();
  // Works on a copy, since it takes the page apart.
  const article = new Readability(document.cloneNode(true), { serializer: e => e }).parse();
  if (!article?.content || article.length < 250) return '';

  // What to read aloud: the text, cut wherever a new block starts.
  const inline = /^(A|ABBR|B|BDI|BDO|BIG|CITE|CODE|DATA|DEL|DFN|EM|FONT|I|IMG|INS|KBD|LABEL|MARK|Q|S|SAMP|SMALL|SPAN|STRONG|SUB|SUP|TIME|U|VAR|WBR)$/;
  const passages = [];
  let passage = '';
  const cut = () => {
    const text = passage.replace(/\s+/g, ' ').trim();
    if (/[\p{L}\p{N}]/u.test(text)) passages.push(text);
    passage = '';
  };
  const walk = node => {
    for (const child of node.childNodes) {
      if (child.nodeType === 3) passage += child.data;
      if (child.nodeType !== 1 || /^(script|style|noscript|svg|math|iframe|video|audio)$/i.test(child.tagName)) continue;
      const block = !inline.test(child.tagName.toUpperCase());
      if (block) cut();
      walk(child);
      if (block) cut();
    }
  };
  walk(article.content);
  cut();

  return JSON.stringify({
    url: location.href,
    title: article.title || document.title,
    byline: article.byline || '',
    site: article.siteName || '',
    lang: article.lang || document.documentElement.lang || '',
    dir: article.dir || '',
    length: article.length,
    html: article.content.innerHTML,
    passages,
  });
})()
