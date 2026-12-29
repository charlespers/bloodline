(() => {
  if (globalThis.__blTranslate) return;
  const UI = globalThis.__blUI;

  const SLOT = 'translate-bar';
  const SKIP_TAGS = new Set([
    'SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'CODE', 'PRE', 'KBD', 'SAMP',
    'INPUT', 'TEXTAREA', 'SELECT', 'OPTION', 'SVG', 'MATH', 'CANVAS',
  ]);

  const originals = new WeakMap();
  const translated = new WeakMap();
  let activeNodes = [];
  let translatedState = false;
  let lastMeta = { sourceLang: 'auto', targetLang: 'en', engine: '' };

  function isVisibleForTranslate(el) {
    if (!el || el.nodeType !== 1) return false;
    let cur = el;
    while (cur && cur.nodeType === 1) {
      if (SKIP_TAGS.has(cur.tagName)) return false;
      if (cur.hidden || cur.inert || cur.isContentEditable) return false;
      if (cur.getAttribute('aria-hidden') === 'true') return false;
      if (cur.getAttribute('translate') === 'no' || cur.classList.contains('notranslate')) return false;
      const cs = getComputedStyle(cur);
      if (cs.display === 'none' || cs.visibility === 'hidden' || cs.visibility === 'collapse') return false;
      if (parseFloat(cs.opacity) === 0 || parseFloat(cs.fontSize) === 0) return false;
      if (cs.clip === 'rect(0px, 0px, 0px, 0px)') return false;
      cur = cur.parentElement;
    }
    return true;
  }

  function collectTextNodes(selectionOnly) {
    const nodes = [];
    let range = null;
    if (selectionOnly) {
      const sel = document.getSelection();
      if (!sel || sel.isCollapsed || !sel.rangeCount) return nodes;
      range = sel.getRangeAt(0);
    }
    const root = range ? (range.commonAncestorContainer.nodeType === 1 ? range.commonAncestorContainer : range.commonAncestorContainer.parentElement) : document.body;
    if (!root) return nodes;

    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
      acceptNode(node) {
        const val = node.nodeValue || '';
        if (!val.trim() || val.trim().length < 2) return NodeFilter.FILTER_REJECT;
        const parent = node.parentElement;
        if (!parent || !isVisibleForTranslate(parent)) return NodeFilter.FILTER_REJECT;
        if (range && !range.intersectsNode(node)) return NodeFilter.FILTER_REJECT;
        return NodeFilter.FILTER_ACCEPT;
      },
    });
    let cur;
    while ((cur = walker.nextNode())) {
      nodes.push(cur);
      if (nodes.length >= 600) break;
    }
    return nodes;
  }

  async function detectLanguage(sample) {
    try {
      if (typeof self.LanguageDetector !== 'undefined') {
        const avail = await self.LanguageDetector.availability();
        if (['available', 'downloadable', 'downloading'].includes(avail)) {
          const det = await self.LanguageDetector.create();
          const res = await det.detect(sample.slice(0, 1000)).finally(() => det.destroy?.());
          if (Array.isArray(res) && res[0] && res[0].detectedLanguage) {
            return res[0].detectedLanguage;
          }
        }
      }
    } catch {
      // ignore
    }
    const docLang = (document.documentElement.lang || '').split('-')[0].toLowerCase();
    return docLang;
  }

  // The translator guesses at individual dates and sometimes swaps month
  // and day. Only format complete, valid German dates; leave IDs alone.
  function literal(text, src, target) {
    const s = text.trim();
    const date = /^(\d{1,2})\.(\d{1,2})\.(\d{4})$/.exec(s);
    if (date && src === 'de' && target === 'en') {
      const [, day, month, year] = date.map(Number);
      const d = new Date(Date.UTC(year, month - 1, day));
      if (d.getUTCFullYear() === year && d.getUTCMonth() === month - 1 && d.getUTCDate() === day)
        return d.toLocaleDateString('en-US', { timeZone: 'UTC', dateStyle: 'long' });
    }
    if (/^[\d.,\s€$£%+-]+(?:[A-Z]{3})?$/.test(s) || /^[A-Z]+[-_]\d[\d_-]*$/.test(s)) return s;
    return null;
  }

  async function tryBuiltInTranslator(texts, sourceLang, targetLang) {
    if (typeof self.Translator === 'undefined') return null;
    const src = sourceLang === 'auto' ? await detectLanguage(texts.slice(0, 10).join(' ')) : sourceLang;
    if (!src || src === targetLang) return { error: 'Chrome could not identify a different language.' };
    let translator;
    try {
      const options = { sourceLanguage: src, targetLanguage: targetLang };
      const avail = await self.Translator.availability(options);
      if (avail === 'unavailable') return null;
      translator = await self.Translator.create(options);
      const cache = new Map();
      for (const t of new Set(texts)) {
        cache.set(t, literal(t, src, targetLang) ?? await translator.translate(t));
      }
      return { engine: 'chrome-builtin', sourceLang: src, targetLang, out: texts.map(t => cache.get(t)) };
    } catch (e) {
      // Downloading the detector can outlast the first user gesture.
      if (/user gesture|user activation/i.test(e.message) && sourceLang === 'auto') {
        lastMeta = { sourceLang: src, targetLang };
        renderBanner();
        return { error: 'Press Translate on the page to let Chrome get this language.', retry: true };
      }
      return null;
    } finally {
      translator?.destroy?.();
    }
  }

  const sendMsg = (msg) =>
    new Promise((resolve) => {
      try {
        chrome.runtime.sendMessage(msg, (res) => {
          void chrome.runtime.lastError;
          resolve(res || {});
        });
      } catch {
        resolve({});
      }
    });

  function restore() {
    for (const node of activeNodes) {
      if (node.nodeValue === translated.get(node)) {
        node.nodeValue = originals.get(node);
      }
    }
    translatedState = false;
    renderBanner();
    return { ok: true, restored: activeNodes.length };
  }

  function close() {
    if (translatedState) restore();
    activeNodes = [];
    UI && UI.unmount(SLOT);
    return { ok: true };
  }

  function renderBanner() {
    if (!UI) return;
    const bar = UI.el('div', { class: 'bl-bar', role: 'region', 'aria-label': 'Translation controls' });
    bar.style.right = '14px';
    bar.style.top = '14px';

    const label = translatedState
      ? `Translated (${lastMeta.sourceLang} → ${lastMeta.targetLang})`
      : 'Original text';
    bar.appendChild(UI.el('span', { class: 'bl-btn bl-btn-muted' }, label));
    bar.appendChild(UI.el('span', { class: 'bl-sep' }));
    bar.appendChild(UI.el('button', {
      class: 'bl-btn',
      type: 'button',
      on: {
        click: () => {
          if (translatedState) restore();
          else translate({ targetLang: lastMeta.targetLang, sourceLang: lastMeta.sourceLang });
        },
      },
    }, translatedState ? 'Show original' : 'Translate'));
    bar.appendChild(UI.el('button', {
      class: 'bl-btn bl-btn-muted',
      type: 'button',
      'aria-label': 'Close',
      on: { click: () => close() },
    }, '×'));
    UI.mount(SLOT, bar);
  }

  async function translate(opts = {}) {
    const targetLang = opts.targetLang || 'en';
    const sourceLang = opts.sourceLang || 'auto';
    const selectionOnly = !!opts.selectionOnly;

    const nodes = collectTextNodes(selectionOnly);
    if (nodes.length === 0) {
      UI && UI.toast('No visible text to translate');
      return { ok: false, error: 'No visible text to translate.' };
    }

    const texts = nodes.map(n => n.nodeValue === translated.get(n) ? originals.get(n) : n.nodeValue);
    const same = targetLang === lastMeta.targetLang && (sourceLang === 'auto' || sourceLang === lastMeta.sourceLang) &&
      nodes.length === activeNodes.length && nodes.every((n,i) => n === activeNodes[i] && texts[i] === originals.get(n));
    let res = same ? { ...lastMeta, out: nodes.map(n => translated.get(n)) } :
      await tryBuiltInTranslator(texts, sourceLang, targetLang);
    if (res?.error) {
      UI?.toast(res.error);
      return { ok: false, ...res };
    }
    if (!res) {
      const fb = await sendMsg({
        type: 'page.translate.batch',
        texts,
        sourceLang,
        targetLang,
        url: location.href,
      });
      if (fb && fb.ok && Array.isArray(fb.out) && fb.out.length === texts.length) {
        res = { engine: fb.engine || 'daemon', sourceLang: fb.sourceLang || sourceLang, targetLang, out: fb.out };
      } else {
        const msg = 'Chrome could not translate this page. Check its language downloads and try again.';
        UI && UI.toast(msg);
        return { ok: false, error: msg };
      }
    }

    // Mutate ONLY Text.nodeValue (zero innerHTML, zero XSS, zero CSP violations)
    for (let i = 0; i < nodes.length; i++) {
      const orig = texts[i];
      if (nodes[i].nodeValue !== orig && nodes[i].nodeValue !== translated.get(nodes[i])) continue;
      originals.set(nodes[i], orig);
      const lead = /^\s*/.exec(orig)[0];
      const trail = /\s*$/.exec(orig)[0];
      nodes[i].nodeValue = lead + String(res.out[i]).trim() + trail;
      translated.set(nodes[i], nodes[i].nodeValue);
    }

    activeNodes = nodes;
    translatedState = true;
    lastMeta = { sourceLang: res.sourceLang, targetLang: res.targetLang, engine: res.engine };
    renderBanner();
    return { ok: true, count: nodes.length, ...lastMeta };
  }

  globalThis.__blTranslate = { translate, restore, close, isTranslated: () => translatedState };
})();
