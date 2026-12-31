(() => {
  if (globalThis.__blRead) return;

  const SKIP_TAGS = new Set([
    'SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'SVG', 'CANVAS', 'IFRAME',
    'OBJECT', 'EMBED', 'LINK', 'META', 'HEAD', 'AUDIO', 'VIDEO', 'SOURCE',
    'TRACK', 'MAP', 'AREA', 'DIALOG',
  ]);

  const BOILERPLATE_RE = /(^|[\s_-])(nav|navbar|sidebar|aside|footer|header|menu|breadcrumb|cookie|consent|gdpr|banner|popup|modal|overlay|share|social|related|recommend|promo|advert|ads|ad|sponsor|newsletter|subscribe|signup|toolbar|pagination|pager|toc-toggle|skip-link|visually-hidden|sr-only)([\s_-]|$)/i;
  const POSITIVE_RE = /(^|[\s_-])(article|content|main|post|entry|story|prose|markdown|readme|docs|documentation|issue|comment|thread|product|spec|pricing|dashboard|report|recipe|ingredients|instructions)([\s_-]|$)/i;

  const ZERO_WIDTH_RE = /[\u200B-\u200F\u202A-\u202E\u2060-\u206F\uFEFF]/g;
  const SECRET_PARAM_RE = /^(token|code|key|api_?key|secret|auth|password|passwd|session|sid|state|access_token|id_token|refresh_token|sig|signature)$/i;
  const TRACKING_PARAM_RE = /^(utm_[a-z0-9_]+|fbclid|gclid|mc_cid|mc_eid|ref_src|spm)$/i;

  const cleanStr = (s) => (s || '').replace(ZERO_WIDTH_RE, '');

  function scrubUrl(raw, base) {
    if (!raw) return '';
    const trimmed = raw.trim();
    if (!trimmed || trimmed.startsWith('#') || /^javascript:/i.test(trimmed) || /^data:/i.test(trimmed)) return '';
    try {
      const u = new URL(trimmed, base || location.href);
      if (u.protocol !== 'http:' && u.protocol !== 'https:' && u.protocol !== 'mailto:') return '';
      for (const k of [...u.searchParams.keys()]) {
        if (SECRET_PARAM_RE.test(k)) u.searchParams.set(k, '[redacted]');
        else if (TRACKING_PARAM_RE.test(k)) u.searchParams.delete(k);
      }
      return u.toString();
    } catch {
      return '';
    }
  }

  function parseRgba(str) {
    const m = /rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)(?:\s*[,/]\s*([\d.]+))?\s*\)/.exec(str || '');
    if (!m) return null;
    return { r: +m[1], g: +m[2], b: +m[3], a: m[4] === undefined ? 1 : parseFloat(m[4]) };
  }

  // Zero-mutation visibility & prompt-injection check
  function isVisible(el) {
    if (!el || el.nodeType !== 1) return true;
    if (SKIP_TAGS.has(el.tagName)) return false;
    if (el.hidden || el.inert) return false;
    if (el.getAttribute('aria-hidden') === 'true') return false;
    const cs = getComputedStyle(el);
    if (!cs) return true;
    if (cs.display === 'none' || cs.visibility === 'hidden' || cs.visibility === 'collapse') return false;
    if (parseFloat(cs.opacity) === 0) return false;
    const fs = parseFloat(cs.fontSize);
    if (!Number.isNaN(fs) && fs === 0) return false;
    if (cs.clip === 'rect(0px, 0px, 0px, 0px)' || (cs.clipPath && cs.clipPath.includes('inset(50%)'))) return false;
    const w = parseFloat(cs.width);
    const h = parseFloat(cs.height);
    if (cs.overflow === 'hidden' && !Number.isNaN(w) && !Number.isNaN(h) && w <= 1 && h <= 1) return false;
    // Detect same-color invisible text attack (e.g. white on white)
    const fg = parseRgba(cs.color);
    const bg = parseRgba(cs.backgroundColor);
    if (fg && bg && bg.a >= 0.8 && fg.a > 0 && fg.r === bg.r && fg.g === bg.g && fg.b === bg.b) {
      return false;
    }
    return true;
  }

  function isBoilerplate(el, rootEl) {
    if (!el || el === rootEl || el === document.body) return false;
    const tag = el.tagName;
    if (tag === 'NAV' || tag === 'ASIDE' || tag === 'FOOTER') return true;
    if (tag === 'HEADER' && !el.closest('article, main')) return true;
    const role = (el.getAttribute('role') || '').toLowerCase();
    if (role === 'navigation' || role === 'banner' || role === 'contentinfo' || role === 'complementary' || role === 'search') {
      return true;
    }
    // In a table "header" is one of its own rows, or says that they stay in view.
    const sig = `${el.id || ''} ${typeof el.className === 'string' ? el.className : ''}`.replace(/^T/.test(tag) ? /header|footer/gi : '', '');
    if (sig.trim() && BOILERPLATE_RE.test(sig) && !POSITIVE_RE.test(sig)) {
      // Don't drop a giant container that holds the whole document's main content
      if (el.querySelector('main, article, h1')) return false;
      return true;
    }
    return false;
  }

  function visibleTextLen(el) {
    let total = 0;
    const walk = (n) => {
      if (n.nodeType === 3) {
        total += cleanStr(n.nodeValue).trim().length;
      } else if (n.nodeType === 1 && isVisible(n) && !isBoilerplate(n, el)) {
        for (let c = n.firstChild; c; c = c.nextSibling) walk(c);
      }
    };
    walk(el);
    return total;
  }

  function linkTextLen(el) {
    let total = 0;
    for (const a of el.querySelectorAll('a')) {
      if (isVisible(a)) total += cleanStr(a.textContent).trim().length;
    }
    return total;
  }

  function pickMainRoot() {
    const body = document.body;
    if (!body) return document.documentElement;
    const bodyChars = Math.max(1, visibleTextLen(body));

    // Check explicit <main> or [role="main"] first when it wraps multiple articles or primary view
    const mainEl = body.querySelector('main, [role="main"]');
    const articles = Array.from(body.querySelectorAll('article')).filter((a) => isVisible(a));

    if (mainEl && isVisible(mainEl)) {
      const mc = visibleTextLen(mainEl);
      if (mc >= 100 && (mc >= bodyChars * 0.35 || articles.length > 1)) {
        return mainEl;
      }
    }
    if (articles.length === 1) {
      const ac = visibleTextLen(articles[0]);
      if (ac >= 100 && ac >= bodyChars * 0.3) return articles[0];
    }

    // Score candidate block containers
    let best = body;
    let bestScore = -Infinity;
    const candidates = body.querySelectorAll('article, main, section, div');
    for (const el of candidates) {
      if (!isVisible(el) || isBoilerplate(el, body)) continue;
      const chars = visibleTextLen(el);
      if (chars < 80) continue;
      const lchars = linkTextLen(el);
      const linkDensity = lchars / Math.max(1, chars);
      const pCount = el.querySelectorAll('p').length;
      const hCount = el.querySelectorAll('h1, h2, h3').length;
      const tCount = el.querySelectorAll('table, [role="table"], [role="grid"], pre').length;
      const sig = `${el.id || ''} ${typeof el.className === 'string' ? el.className : ''}`;
      let score = Math.min(chars, 4000) * (1 - Math.min(linkDensity, 0.85)) + pCount * 45 + hCount * 35 + tCount * 80;
      if (POSITIVE_RE.test(sig)) score *= 1.35;
      if (BOILERPLATE_RE.test(sig)) score *= 0.25;
      // Prefer tighter containers when scores are close
      if (el.children.length === 1 && el.firstElementChild && visibleTextLen(el.firstElementChild) >= chars * 0.95) {
        score *= 0.9;
      }
      if (score > bestScore) {
        bestScore = score;
        best = el;
      }
    }
    // The longest of many comments is a part, and the rest would be missing without a word.
    return visibleTextLen(best) < bodyChars * 0.3 ? body : best;
  }

  function isEditableOrFormValue(el) {
    const t = el.tagName;
    if (t === 'INPUT' || t === 'TEXTAREA' || t === 'SELECT' || t === 'OPTION') return true;
    if (el.isContentEditable) return true;
    return false;
  }

  function serializeTable(tableEl, opts) {
    const rows = [];
    const isAria = tableEl.tagName !== 'TABLE';
    const rawRows = isAria
      ? Array.from(tableEl.querySelectorAll('[role="row"]'))
      : Array.from(tableEl.querySelectorAll('tr'));

    for (const tr of rawRows) {
      if (!isVisible(tr)) continue;
      const cells = isAria
        ? Array.from(tr.querySelectorAll('[role="columnheader"], [role="rowheader"], [role="gridcell"], [role="cell"]'))
        : Array.from(tr.children).filter((c) => c.tagName === 'TH' || c.tagName === 'TD');
      if (cells.length === 0) continue;
      const row = [];
      for (const cell of cells) {
        if (!isVisible(cell)) continue;
        const txt = serializeInline(cell, opts).replace(/\s+/g, ' ').trim().replace(/\|/g, '\\|');
        const span = Math.min(12, Math.max(1, parseInt(cell.getAttribute('colspan') || cell.getAttribute('aria-colspan') || '1', 10) || 1));
        row.push(txt);
        for (let k = 1; k < span; k++) row.push('');
      }
      if (row.some((c) => c.length > 0)) rows.push(row);
    }
    if (rows.length === 0) return '';
    const cols = Math.max(...rows.map((r) => r.length));
    const pad = (r) => {
      const out = r.slice();
      while (out.length < cols) out.push('');
      return '| ' + out.join(' | ') + ' |';
    };
    const sep = '| ' + new Array(cols).fill('---').join(' | ') + ' |';
    return '\n\n' + [pad(rows[0]), sep, ...rows.slice(1).map(pad)].join('\n') + '\n\n';
  }

  function serializeInline(node, opts) {
    if (node.nodeType === 3) {
      return cleanStr(node.nodeValue).replace(/[ \t\r\n]+/g, ' ');
    }
    if (node.nodeType !== 1) return '';
    if (!isVisible(node)) return '';
    if (opts.redact && isEditableOrFormValue(node)) {
      return '';
    }
    const tag = node.tagName;
    if (tag === 'BR') return '\n';
    if (tag === 'IMG') {
      const alt = cleanStr(node.getAttribute('alt') || '').trim();
      return alt ? `[${alt}]` : '';
    }
    if (tag === 'CODE' && node.parentElement && node.parentElement.tagName !== 'PRE') {
      const code = cleanStr(node.textContent).trim();
      return code ? '`' + code.replace(/`/g, '\\`') + '`' : '';
    }
    let inner = '';
    for (let c = node.firstChild; c; c = c.nextSibling) {
      inner += serializeInline(c, opts);
    }
    const trimmed = inner.trim();
    if (!trimmed) return inner.includes(' ') ? ' ' : '';
    const lead = inner.startsWith(' ') ? ' ' : '';
    const trail = inner.endsWith(' ') ? ' ' : '';
    if (tag === 'A') {
      const href = scrubUrl(node.getAttribute('href'), opts.baseUrl);
      if (!href) return trimmed;
      if (trimmed === href) return href;
      return `${lead}[${trimmed.replace(/\[/g, '\\[').replace(/\]/g, '\\]')}](${href})${trail}`;
    }
    if (tag === 'STRONG' || tag === 'B') return `${lead}**${trimmed}**${trail}`;
    if (tag === 'EM' || tag === 'I') return `${lead}*${trimmed}*${trail}`;
    if (tag === 'DEL' || tag === 'S') return `${lead}~~${trimmed}~~${trail}`;
    return inner;
  }

  function serializeList(listEl, opts, depth) {
    const ordered = listEl.tagName === 'OL';
    let idx = parseInt(listEl.getAttribute('start') || '1', 10) || 1;
    const indent = '  '.repeat(depth);
    const lines = [];
    for (const child of listEl.children) {
      if (child.tagName !== 'LI' || !isVisible(child)) continue;
      const prefix = ordered ? `${indent}${idx++}. ` : `${indent}- `;
      let itemText = '';
      const subLists = [];
      for (let c = child.firstChild; c; c = c.nextSibling) {
        if (c.nodeType === 1 && (c.tagName === 'UL' || c.tagName === 'OL')) {
          subLists.push(serializeList(c, opts, depth + 1));
        } else {
          itemText += serializeInline(c, opts);
        }
      }
      const clean = itemText.replace(/[ \t]+/g, ' ').trim();
      if (clean) lines.push(prefix + clean);
      for (const sub of subLists) {
        if (sub.trim()) lines.push(sub.trimEnd());
      }
    }
    return (depth === 0 ? '\n\n' : '\n') + lines.join('\n') + (depth === 0 ? '\n\n' : '');
  }

  function serializeBlock(node, opts) {
    if (node.nodeType === 3) {
      return cleanStr(node.nodeValue).replace(/[ \t\r\n]+/g, ' ');
    }
    if (node.nodeType !== 1) return '';
    if (!isVisible(node)) return '';
    if (isBoilerplate(node, opts.root)) return '';
    if (opts.redact && isEditableOrFormValue(node)) return '';

    const tag = node.tagName;
    const role = (node.getAttribute('role') || '').toLowerCase();

    if (tag === 'TABLE' || role === 'table' || role === 'grid' || role === 'treegrid') {
      return serializeTable(node, opts);
    }
    if (tag === 'PRE') {
      const codeEl = node.querySelector('code');
      const cls = (codeEl && codeEl.className) || node.className || '';
      const langMatch = /(?:language|lang)-([a-z0-9_+-]+)/i.exec(typeof cls === 'string' ? cls : '');
      const lang = langMatch ? langMatch[1] : '';
      const raw = cleanStr((codeEl || node).textContent).replace(/\r\n/g, '\n').replace(/^\n+|\n+$/g, '');
      return raw ? `\n\n\`\`\`${lang}\n${raw}\n\`\`\`\n\n` : '';
    }
    if (/^H[1-6]$/.test(tag)) {
      const lvl = parseInt(tag[1], 10);
      const text = serializeInline(node, opts).replace(/\s+/g, ' ').trim();
      return text ? `\n\n${'#'.repeat(lvl)} ${text}\n\n` : '';
    }
    if (tag === 'UL' || tag === 'OL') {
      return serializeList(node, opts, 0);
    }
    if (tag === 'BLOCKQUOTE') {
      let inner = '';
      for (let c = node.firstChild; c; c = c.nextSibling) inner += serializeBlock(c, opts);
      const lines = inner.trim().split('\n').map((l) => `> ${l.trim()}`);
      return lines.length ? `\n\n${lines.join('\n')}\n\n` : '';
    }
    if (tag === 'HR') return '\n\n---\n\n';
    if (tag === 'P' || tag === 'FIGCAPTION' || tag === 'DT' || tag === 'DD') {
      const text = serializeInline(node, opts).replace(/[ \t]+/g, ' ').trim();
      return text ? `\n\n${text}\n\n` : '';
    }
    if (tag === 'FORM' && opts.redact) {
      // Keep non-value labels/headings inside forms, skip actual inputs
      let out = '';
      for (let c = node.firstChild; c; c = c.nextSibling) out += serializeBlock(c, opts);
      return out;
    }

    // Generic container
    const blockChildren = Array.from(node.children).some((c) =>
      /^(DIV|P|SECTION|ARTICLE|MAIN|HEADER|H[1-6]|UL|OL|TABLE|PRE|BLOCKQUOTE|DL|FIGURE|HR)$/.test(c.tagName) ||
      /^(table|grid|treegrid)$/.test((c.getAttribute('role') || '').toLowerCase())
    );
    if (!blockChildren) {
      const text = serializeInline(node, opts).replace(/[ \t]+/g, ' ').trim();
      if (!text) return '';
      const isBlock = /^(DIV|SECTION|ARTICLE|MAIN|HEADER|LI|FIGURE|DETAILS|SUMMARY)$/.test(tag);
      return isBlock ? `\n\n${text}\n\n` : text;
    }
    let out = '';
    for (let c = node.firstChild; c; c = c.nextSibling) {
      out += serializeBlock(c, opts);
    }
    return out;
  }

  function normalizeMarkdown(md) {
    // Preserve exact indentation inside fenced code blocks
    const parts = md.split(/(```[\s\S]*?```)/g);
    const cleaned = parts.map((part, idx) => {
      if (idx % 2 === 1) return part;
      return part
        .replace(/[ \t]+\n/g, '\n')
        .replace(/\n[ \t]+(?!(?:[-*]|\d+\.) )/g, '\n')
        .replace(/([^\n ]) {2,}/g, '$1 ')
        .replace(/\n{3,}/g, '\n\n');
    });
    return cleaned.join('').replace(/\n{3,}/g, '\n\n').trim();
  }

  function extractPage(options = {}) {
    const redact = !!options.redact;
    const root = options.root || pickMainRoot();
    const opts = { root, redact, baseUrl: location.href };
    let bodyMd = normalizeMarkdown(serializeBlock(root, opts));

    // Fallback to document.body if picked root produced almost nothing
    if (bodyMd.length < 40 && root !== document.body && document.body) {
      opts.root = document.body;
      bodyMd = normalizeMarkdown(serializeBlock(document.body, opts));
    }

    const title = cleanStr(document.title || '').trim();
    const h1El = root.querySelector('h1') || document.querySelector('h1');
    const h1 = h1El && isVisible(h1El) ? cleanStr(h1El.textContent).replace(/\s+/g, ' ').trim() : '';
    const heading = h1 || title;
    if (heading && !bodyMd.startsWith('# ')) {
      bodyMd = `# ${heading}\n\n${bodyMd}`;
    }

    const headings = Array.from(root.querySelectorAll('h1, h2, h3'))
      .filter((el) => isVisible(el))
      .map((el) => ({ level: parseInt(el.tagName[1], 10), text: cleanStr(el.textContent).replace(/\s+/g, ' ').trim() }))
      .filter((h) => h.text);

    return {
      url: scrubUrl(location.href, location.href) || location.href,
      title,
      heading,
      headings,
      markdown: bodyMd,
      chars: bodyMd.length,
      at: Math.floor(Date.now() / 1000),
      redacted: redact,
    };
  }

  // ACT-01: Read this tab once without focusing, scrolling, mutating DOM, or leaking inputs/passwords
  function readTabOnce() {
    const sel = document.getSelection();
    let selection = '';
    if (sel && !sel.isCollapsed && sel.rangeCount > 0) {
      const aEl = sel.anchorNode && (sel.anchorNode.nodeType === 1 ? sel.anchorNode : sel.anchorNode.parentElement);
      const fEl = sel.focusNode && (sel.focusNode.nodeType === 1 ? sel.focusNode : sel.focusNode.parentElement);
      const inEditable = (el) => !!(el && (el.isContentEditable || el.closest('input, textarea, select, [contenteditable]')));
      if (!inEditable(aEl) && !inEditable(fEl) && !inEditable(document.activeElement)) {
        selection = cleanStr(sel.toString()).trim();
      }
    }
    const snap = extractPage({ redact: true });
    return {
      ...snap,
      selection,
      redactedFields: document.querySelectorAll('input, textarea, select, [contenteditable=""], [contenteditable="true"]').length,
    };
  }

  globalThis.__blRead = {
    isVisible,
    isBoilerplate,
    pickMainRoot,
    cleanStr,
    scrubUrl,
    extractPage,
    readTabOnce,
  };
})();
