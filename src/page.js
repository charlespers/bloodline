// What `run` code sees: `page` and its locators, shaped like Playwright's, over the DevTools protocol.
// Rust provides __ask(id, op, a, b, c), __url(target), __moving(target), __tabs() and __log(text), and answers through __answer.
(() => {
  const waits = new Map();
  let last = 0;
  const ask = (op, a = '', b = '', c = '') => new Promise((done, fail) => { waits.set(++last, { done, fail }); __ask(last, op, String(a), String(b), String(c)); });
  globalThis.__answer = (id, ok, value) => { const w = waits.get(id); waits.delete(id); if (ok) w?.done(value); else w?.fail(new Error(value)); };
  const sleep = ms => ask('sleep', ms);
  const show = v => typeof v === 'string' ? v : v instanceof Error ? v.message : JSON.stringify(v) ?? String(v);
  const same = v => v && Object.getPrototypeOf(v) === Object.prototype;
  // Unknown names explain themselves instead of being undefined.
  const strict = (object, what) => new Proxy(object, {
    get(o, k) {
      if (k in o || typeof k === 'symbol' || k === 'then' || k === 'toJSON') return o[k];
      const has = [...new Set([...Object.getOwnPropertyNames(o), ...Object.getOwnPropertyNames(Object.getPrototypeOf(o))])].filter(n => !/^(_|constructor)/.test(n));
      throw new Error(`${what}.${String(k)} doesn't exist here. It has: ${has.join(', ')}. For anything else, use page.evaluate().`);
    }
  });
  const pattern = p => p instanceof RegExp ? { re: p.source, flags: p.flags.replace(/[gy]/g, '') } : p === undefined ? undefined : { text: String(p) };

  // ---- runs in the page, in a world of its own that the page can't see
  const inPage = () => {
    const clean = s => (s ?? '').replace(/\s+/g, ' ').trim();
    const match = (text, p, exact) => p.re !== undefined ? new RegExp(p.re, p.flags).test(clean(text)) : exact ? clean(text) === clean(p.text) : clean(text).toLowerCase().includes(clean(p.text).toLowerCase());
    const byId = (el, ids) => ids.split(/\s+/).map(id => el.getRootNode().getElementById?.(id)?.textContent).join(' ');
    const input = { button: 'button', submit: 'button', reset: 'button', image: 'button', checkbox: 'checkbox', radio: 'radio', range: 'slider', number: 'spinbutton', search: 'searchbox', hidden: '' };
    const tags = { BUTTON: 'button', TEXTAREA: 'textbox', IMG: 'img', TABLE: 'table', TR: 'row', TD: 'cell', TH: 'columnheader', UL: 'list', OL: 'list', LI: 'listitem', NAV: 'navigation', MAIN: 'main', DIALOG: 'dialog', OPTION: 'option', ARTICLE: 'article', FORM: 'form', HEADER: 'banner', FOOTER: 'contentinfo', ASIDE: 'complementary', P: 'paragraph', SUMMARY: 'button' };
    const role = el => clean(el.getAttribute('role')).split(' ')[0] || (/^H[1-6]$/.test(el.tagName) ? 'heading' : el.tagName === 'A' || el.tagName === 'AREA' ? (el.hasAttribute('href') ? 'link' : '')
      : el.tagName === 'INPUT' ? (input[el.type] ?? (el.hasAttribute('list') ? 'combobox' : 'textbox')) : el.tagName === 'SELECT' ? (el.multiple || el.size > 1 ? 'listbox' : 'combobox') : tags[el.tagName] ?? '');
    const labels = el => [...(el.labels ?? [])].map(l => l.textContent).join(' ');
    const inner = el => el.nodeType === 3 ? el.data : el.nodeType !== 1 ? '' : el.getAttribute('aria-label') ?? (el.tagName === 'IMG' ? el.alt : [...el.childNodes].map(inner).join(''));
    const name = el => (el.hasAttribute('aria-labelledby') && clean(byId(el, el.getAttribute('aria-labelledby')))) || el.getAttribute('aria-label') || labels(el) || (el.tagName === 'IMG' && el.alt)
      || (el.tagName === 'INPUT' ? (/^(submit|button|reset)$/.test(el.type) ? el.value || el.type : '') : !/^(SELECT|TEXTAREA)$/.test(el.tagName) && clean(inner(el))) || el.title || el.placeholder || '';
    const visible = el => { const r = el.getBoundingClientRect(), s = getComputedStyle(el); return (r.width > 0 && r.height > 0 || s.display === 'contents') && s.visibility !== 'hidden' && s.display !== 'none'; };
    const hidden = el => { for (; el; el = el.parentElement ?? el.getRootNode().host) if (el.getAttribute('aria-hidden') === 'true') return true; return false; };
    const all = root => { const out = []; for (const el of root.querySelectorAll('*')) { out.push(el); if (el.shadowRoot) out.push(...all(el.shadowRoot)); } return out; };
    // The browser searches faster than a loop here, but not in shadow roots. The elements left out can't have one.
    const roots = root => [root, ...[...root.querySelectorAll(':not(a,b,i,br,li,ul,ol,td,th,tr,img,svg,input,button,option,label,script,style,link,meta)')].flatMap(el => el.shadowRoot ? roots(el.shadowRoot) : [])];
    const css = (root, selector) => roots(root).flatMap(r => [...r.querySelectorAll(selector)]);
    const text = (root, p, exact) => { const hits = all(root).filter(el => !/^(SCRIPT|STYLE|NOSCRIPT|HEAD|TITLE)$/.test(el.tagName) && match(el.tagName === 'INPUT' && /^(submit|button)$/.test(el.type) ? el.value : el.textContent, p, exact)); const set = new Set(hits); return hits.filter(el => ![...el.children].some(c => set.has(c))); };
    // Elements that can have a role, before looking at each.
    const kinds = { link: 'a,area', heading: 'h1,h2,h3,h4,h5,h6', listbox: 'select', combobox: 'select' };
    const candidates = role => ['[role],input', kinds[role], ...Object.keys(tags).filter(t => tags[t] === role)].filter(Boolean).join();
    const steps = {
      css: (roots, s) => roots.flatMap(r => s.css.startsWith('text=') ? text(r, { text: s.css.slice(5) }) : /^(xpath=|\/\/)/.test(s.css) ? (x => Array.from({ length: x.snapshotLength }, (_, i) => x.snapshotItem(i)))(document.evaluate(s.css.replace(/^xpath=/, ''), r, null, 7)) : css(r, s.css)),
      role: (roots, s) => roots.flatMap(r => css(r, candidates(s.role)).filter(el => role(el) === s.role && (!s.name || match(name(el), s.name, s.exact)) && (s.hidden || visible(el) && !hidden(el)))),
      text: (roots, s) => roots.flatMap(r => text(r, s.text, s.exact)),
      label: (roots, s) => roots.flatMap(r => all(r).filter(el => /^(INPUT|TEXTAREA|SELECT|BUTTON|METER|OUTPUT|PROGRESS)$/.test(el.tagName) || el.isContentEditable || el.hasAttribute('role')).filter(el => match(el.getAttribute('aria-label') || labels(el) || (el.hasAttribute('aria-labelledby') ? byId(el, el.getAttribute('aria-labelledby')) : ''), s.label, s.exact))),
      attribute: (roots, s) => roots.flatMap(r => css(r, `[${s.attribute}]`).filter(el => match(el.getAttribute(s.attribute), s.value, s.exact))),
      filter: (els, s) => els.filter(el => (!s.hasText || match(el.textContent, s.hasText)) && (!s.hasNotText || !match(el.textContent, s.hasNotText))),
      nth: (els, s) => [els.at(s.nth)].filter(Boolean)
    };
    // Buttons that send, spend or delete, by their name. Links and menus only lead somewhere.
    const risk = /^(publish|post|send|submit|pay|buy|purchase|place (your )?order|order now|check ?out|subscribe|confirm|delete|remove|transfer|withdraw|donate|tweet|reply|comment|launch|go live|deploy|authorize|invite|follow|book|sign up)\b/i;
    const risky = el => { el = el?.closest('button,input,[role=button],a'); return el && !/^(link|tab|menuitem|textbox|searchbox|combobox)$/.test(role(el)) && !el.hasAttribute('aria-haspopup') && risk.test(name(el)) ? clean(name(el)).slice(0, 60) : ''; };
    // What Enter or Ctrl+Enter would press for the field that has the focus.
    const enters = combo => { const el = document.activeElement, form = el?.form ?? el?.closest('form'); return !el || el === document.body ? '' : risky(el) || (combo || el.tagName === 'INPUT') && risky([...form?.querySelectorAll('button,input[type=submit]') ?? []].find(b => /^(submit|image)$/.test(b.type))) || (combo && (el.isContentEditable || el.tagName === 'TEXTAREA') ? 'send with ' + combo : ''); };
    // What a yes to this button would be about: its name, what the fields around hold, and the amounts shown.
    const facts = el => {
      const part = el.closest('form,dialog,[role=dialog],main') ?? document.body, short = s => clean(s).slice(0, 300);
      const fields = all(document).filter(e => (/^(INPUT|TEXTAREA|SELECT)$/.test(e.tagName) && !/^(hidden|submit|button|reset|image)$/.test(e.type) || e.isContentEditable && !e.parentElement?.isContentEditable) && visible(e))
        .map(e => [short(name(e)).slice(0, 80) || e.name || 'Text', e.type === 'password' ? '(hidden)' : /^(checkbox|radio)$/.test(e.type) ? (e.checked ? 'yes' : '') : e.type === 'file' ? [...e.files].map(f => f.name).join(', ') : e.tagName === 'SELECT' ? [...e.selectedOptions].map(o => o.label).join(', ') : e.isContentEditable ? e.innerText : e.value]).filter(f => clean(f[1]));
      return { url: location.href, button: short(name(el)) || clean(el.outerHTML).slice(0, 80), fields, amounts: [...new Set(part.innerText.match(/(?:[$€£¥]|\b(?:USD|EUR|GBP))\s?\d[\d.,]*/g) ?? [])].slice(0, 12) };
    };
    return {
      risky, enters, facts,
      find: (list, from = document) => [...new Set(list.reduce((els, s) => steps[Object.keys(s)[0]](els, s), [from]))],
      one(list, from) { const els = this.find(list, from); if (els.length > 1) throw `matches ${els.length} elements: ${els.slice(0, 3).map(el => clean(el.outerHTML).slice(0, 80)).join('  ')}. Narrow it, or add .first() or .nth(i)`; return els[0] ?? null; },
      visible
    };
  };
  // Where to click, or why not yet. `this` is the element.
  const aim = function (enabled) {
    if (!this.isConnected) return 'it left the page';
    this.scrollIntoViewIfNeeded ? this.scrollIntoViewIfNeeded() : this.scrollIntoView({ block: 'center' });
    const s = getComputedStyle(this), r = [...this.getClientRects()].find(r => r.width > 0 && r.height > 0);
    if (!r || s.visibility === 'hidden') return 'it is not visible';
    if (enabled && (this.matches(':disabled') || this.closest('[aria-disabled=true]'))) return 'it is disabled';
    let x = r.x + r.width / 2, y = r.y + r.height / 2, hit = this.getRootNode().elementFromPoint?.(x, y);
    const label = hit?.closest?.('label');
    if (hit && !this.contains(hit) && !hit.contains(this) && label?.control !== this && !(this.shadowRoot?.contains(hit))) return `${hit.outerHTML.slice(0, 80).replace(/\s+/g, ' ')} covers it`;
    for (let w = this.ownerDocument.defaultView; w.frameElement; w = w.parent) { const f = w.frameElement.getBoundingClientRect(); x += f.x + w.frameElement.clientLeft; y += f.y + w.frameElement.clientTop; }
    return { x, y };
  };
  const setValue = function (value) {
    if (this.disabled || this.readOnly) return 'it is disabled or read-only';
    const type = this.isContentEditable ? 'editable' : this.tagName === 'TEXTAREA' ? 'text' : this.tagName === 'INPUT' ? this.type : null;
    if (type === null || /^(checkbox|radio|file|button|submit|reset|image)$/.test(type)) throw new Error('fill() is for text fields');
    this.focus();
    if (type === 'editable') { const range = this.ownerDocument.createRange(); range.selectNodeContents(this); const s = this.ownerDocument.defaultView.getSelection(); s.removeAllRanges(); s.addRange(range); return { insert: true }; }
    if (/^(color|date|time|datetime-local|month|range|week)$/.test(type) || value === '') {
      Object.getOwnPropertyDescriptor(Object.getPrototypeOf(this), 'value').set.call(this, value);
      if (this.value !== value) throw new Error(`${JSON.stringify(value)} isn't a value for this ${type} field`);
      this.dispatchEvent(new Event('input', { bubbles: true, composed: true })); this.dispatchEvent(new Event('change', { bubbles: true }));
      return {};
    }
    this.select();
    return { insert: true };
  };

  const keys = { Enter: [13, '\r'], Tab: [9], Escape: [27], Backspace: [8], Delete: [46], ArrowLeft: [37], ArrowUp: [38], ArrowRight: [39], ArrowDown: [40], Home: [36], End: [35], PageUp: [33], PageDown: [34], Space: [32, ' '] };
  const flags = { Alt: 1, Control: 2, ControlOrMeta: 2, Meta: 4, Shift: 8 };

  class Locator {
    constructor(page, steps, label) { Object.assign(this, { _page: page, _steps: steps, _label: label }); }
    _add(step, label) { return strict(new Locator(this._page, [...this._steps, step], `${this._label}.${label}`), 'locator'); }
    toString() { return this._label; }
    locator(css) { return this._add({ css }, `locator(${JSON.stringify(css)})`); }
    getByRole(role, { name, exact, includeHidden } = {}) { return this._add({ role, name: pattern(name), exact, hidden: includeHidden }, `getByRole(${role}${name ? `, ${name}` : ''})`); }
    getByText(text, { exact } = {}) { return this._add({ text: pattern(text), exact }, `getByText(${text})`); }
    getByLabel(text, { exact } = {}) { return this._add({ label: pattern(text), exact }, `getByLabel(${text})`); }
    getByPlaceholder(text, { exact } = {}) { return this._add({ attribute: 'placeholder', value: pattern(text), exact }, `getByPlaceholder(${text})`); }
    getByAltText(text, { exact } = {}) { return this._add({ attribute: 'alt', value: pattern(text), exact }, `getByAltText(${text})`); }
    getByTitle(text, { exact } = {}) { return this._add({ attribute: 'title', value: pattern(text), exact }, `getByTitle(${text})`); }
    getByTestId(id) { return this._add({ attribute: 'data-testid', value: pattern(id), exact: true }, `getByTestId(${id})`); }
    filter({ hasText, hasNotText } = {}) { return this._add({ filter: 1, hasText: pattern(hasText), hasNotText: pattern(hasNotText) }, 'filter()'); }
    nth(nth) { return this._add({ nth }, `nth(${nth})`); }
    first() { return this.nth(0); }
    last() { return this.nth(-1); }

    // Tries until `use` accepts the element, as pages take their time.
    async _with(use, { timeout = 15000 } = {}) {
      const end = Date.now() + timeout;
      for (let pause = 10, why = 'nothing matches'; ; pause = Math.min(pause * 2, 100)) {
        try {
          const objectId = await this._page._element(this._steps);
          if (objectId) { const r = await use(objectId); if (typeof r?.wait !== 'string') return r; why = r.wait; } else why = 'nothing matches';
        } catch (e) {
          if (!/context|navigat|Could not find object|No node|detached/i.test(e.message)) throw new Error(`${this._label}: ${e.message}`);
          why = 'the page was changing';
        }
        if (Date.now() + pause > end) throw new Error(`${this._label}: gave up after ${timeout / 1000} s, ${why}.`);
        await sleep(pause);
      }
    }
    _call(f, args = [], options) { return this._with(async id => ({ value: await this._page._callOn(id, f, args) }), options).then(r => r.value); }
    _aim(options, enabled, then) { return this._with(async id => { const at = await this._page._callOn(id, aim, [enabled]); return typeof at === 'string' ? { wait: at } : then(at, id); }, options); }

    async click(options = {}) {
      if (guard && !options._approved) refuse(await this._find('els => els.length === 1 ? bl.risky(els[0]) : ""', this._steps).catch(() => ''), this._label);
      return this._aim(options, true, async at => {
        const button = options.button ?? 'left', modifiers = (options.modifiers ?? []).reduce((m, k) => m | flags[k], 0), buttons = { left: 1, right: 2, middle: 4 }[button];
        const mouse = (type, more) => this._page._cdp('Input.dispatchMouseEvent', { type, ...at, modifiers, ...more });
        await mouse('mouseMoved');
        for (let clickCount = 1; clickCount <= (options.clickCount ?? 1); clickCount++) { await mouse('mousePressed', { button, buttons, clickCount }); await mouse('mouseReleased', { button, clickCount }); }
        await this._page._settle();
      });
    }
    dblclick(options) { return this.click({ ...options, clickCount: 2 }); }
    hover(options) { return this._aim(options, false, async at => { await this._page._cdp('Input.dispatchMouseEvent', { type: 'mouseMoved', ...at }); }); }
    async fill(value, options) {
      value = String(value);
      await this._with(async id => {
        const r = await this._page._callOn(id, setValue, [value]);
        if (typeof r === 'string') return { wait: r };
        if (!r.insert) return;
        await this._page._cdp('Input.insertText', { text: value });
        const now = await this._page._callOn(id, function () { return this.isContentEditable ? null : this.value; });
        if (now !== null && value && !now) throw new Error('the field stayed empty after fill()');
        if (now !== null && now !== value) console.log(`Note: ${this._label} now holds something other than what was filled in. Check it before submitting.`);
      }, options);
    }
    async pressSequentially(text, { delay, ...options } = {}) {
      await this.focus(options);
      await this._page.keyboard.type(text, { delay });
    }
    type(text, options) { return this.pressSequentially(text, options); }
    clear(options) { return this.fill('', options); }
    async press(key, options) { await this._call(function () { this.focus(); }, [], options); await this._page.keyboard.press(key); }
    focus(options) { return this._call(function () { this.focus(); }, [], options); }
    async setChecked(want, options) { if (await this.isChecked(options) !== want) { await this.click(options); if (await this.isChecked(options) !== want) throw new Error(`${this._label}: clicking didn't change it.`); } }
    check(options) { return this.setChecked(true, options); }
    uncheck(options) { return this.setChecked(false, options); }
    selectOption(wanted, options) {
      return this._call(function (list) {
        const found = list.map(w => [...this.options].find(o => typeof w === 'object' ? (w.value === undefined || o.value === w.value) && (w.label === undefined || o.label === w.label) && (w.index === undefined || o.index === w.index) : o.value === w || o.label === w));
        if (found.includes(undefined)) throw new Error(`no such option. It has: ${[...this.options].map(o => o.label).join(', ').slice(0, 300)}`);
        for (const o of this.options) o.selected = found.includes(o);
        this.dispatchEvent(new Event('input', { bubbles: true })); this.dispatchEvent(new Event('change', { bubbles: true }));
        return found.map(o => o.value);
      }, [[wanted].flat()], options);
    }
    setInputFiles(files, options) { return this._with(objectId => this._page._cdp('DOM.setFileInputFiles', { objectId, files: [files].flat() }), options); }
    innerText(o) { return this._call(function () { return this.innerText; }, [], o); }
    textContent(o) { return this._call(function () { return this.textContent; }, [], o); }
    innerHTML(o) { return this._call(function () { return this.innerHTML; }, [], o); }
    inputValue(o) { return this._call(function () { return this.value; }, [], o); }
    getAttribute(name, o) { return this._call(function (n) { return this.getAttribute(n); }, [name], o); }
    isChecked(o) { return this._call(function () { return this.checked ?? this.getAttribute('aria-checked') === 'true'; }, [], o); }
    isDisabled(o) { return this._call(function () { return this.matches(':disabled') || !!this.closest('[aria-disabled=true]'); }, [], o); }
    async isEnabled(o) { return !await this.isDisabled(o); }
    boundingBox(o) { return this._call(function () { const { x, y, width, height } = this.getBoundingClientRect(); return { x, y, width, height }; }, [], o); }
    evaluate(f, arg, o) { return this._call(`function (arg) { return (${f})(this, arg); }`, [arg], o); }
    count() { return this._find(els => els.length); }
    isVisible() { return this._find(els => els.some(bl.visible)); }
    async isHidden() { return !await this.isVisible(); }
    allInnerTexts() { return this._find(els => els.map(e => e.innerText)); }
    allTextContents() { return this._find(els => els.map(e => e.textContent)); }
    async all() { return Array.from({ length: await this.count() }, (_, i) => this.nth(i)); }
    evaluateAll(f, arg) { return this._find(`els => (${f})(els, ${JSON.stringify(arg) ?? 'undefined'})`); }
    _find(f) { return this._page._find(f, this._steps); }
    async waitFor({ state = 'visible', timeout = 15000 } = {}) {
      const test = { visible: () => this.isVisible(), hidden: () => this.isHidden(), attached: async () => await this.count() > 0, detached: async () => await this.count() === 0 }[state];
      await poll(test, timeout, `${this._label} to be ${state}`);
    }
    screenshot(options) { return this._page.screenshot({ ...options, _clip: this }); }
  }
  async function poll(test, timeout, what) {
    for (let end = Date.now() + timeout, pause = 10; ; pause = Math.min(pause * 2, 100)) {
      const late = sleep(Math.max(0, end - Date.now()) + 1).then(() => false);
      const r = await Promise.race([test(), late]).catch(e => { if (/context|navigat|detached/i.test(e.message)) return false; throw e; });
      if (r) return r;
      if (Date.now() + pause > end) throw new Error(`Gave up after ${timeout / 1000} s waiting for ${what}.`);
      await sleep(pause);
    }
  }

  // In a signed-in session, what sends or spends waits for the user.
  let guard = false;
  const refuse = (what, label) => { if (what) throw new Error(`${label}: "${what}" acts in the user's name, so it needs their yes. Use await approve(button, "what it does") in place of this step. Don't try another way.`); };

  class Picture { constructor(index) { this._index = Number(index); } toJSON() { return '(picture)'; } }
  class Page {
    constructor(target, session) {
      Object.assign(this, { _target: target, _session: session, _context: null });
      this.keyboard = {
        type: async (text, { delay } = {}) => {
          text = String(text);
          // Blood 0.1.11 loses "12." when "12.99" is typed key by key into a number field (its issue 411).
          if (text.includes('.') && await this._value('Runtime.evaluate', { expression: "document.activeElement?.type === 'number'", returnByValue: true })) return void await this._cdp('Input.insertText', { text });
          for (const c of text) { await this._key(c); if (delay) await sleep(delay); }
        },
        insertText: text => this._cdp('Input.insertText', { text }),
        press: key => this._key(key)
      };
      this.mouse = { wheel: (deltaX, deltaY) => this._cdp('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 400, y: 300, deltaX, deltaY }), click: async (x, y) => { if (guard) refuse(await this._world(`bl.risky(document.elementFromPoint(${Number(x)}, ${Number(y)}))`).catch(() => ''), 'mouse.click'); for (const type of ['mousePressed', 'mouseReleased']) await this._cdp('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 }); } };
    }
    async _cdp(method, params = {}) { return JSON.parse(await ask('cdp', method, JSON.stringify(params), this._session)); }
    async _value(method, params) {
      const { result, exceptionDetails: e } = await this._cdp(method, params);
      if (e) throw new Error(String(e.exception?.description?.split('\n    at ')[0] ?? e.exception?.value ?? e.text));
      return result.objectId ? result.objectId : result.unserializableValue ? Number(result.unserializableValue) : result.value;
    }
    async _world(expression, returnByValue = true) {
      for (let again = false; ; again = true) {
        if (this._context === null || again) {
          const { frameTree } = await this._cdp('Page.getFrameTree');
          this._context = (await this._cdp('Page.createIsolatedWorld', { frameId: frameTree.frame.id, worldName: 'bloodline' })).executionContextId;
          await this._value('Runtime.evaluate', { contextId: this._context, expression: `globalThis.bl ??= (${inPage})(); 0`, returnByValue: true });
        }
        try { return await this._value('Runtime.evaluate', { contextId: this._context, expression, returnByValue, objectGroup: 'bl' }); }
        catch (e) { if (again || !/context|bl is not defined/i.test(e.message)) throw e; } // the page moved on
      }
    }
    async _element(steps) {
      if (steps[0]?.ref && steps.length === 1) return (await this._cdp('DOM.resolveNode', { backendNodeId: steps[0].ref, objectGroup: 'bl' })).object.objectId;
      return await this._find('el => el', steps, 'one', false) || null;
    }
    // Gives `f` what the steps lead to. A ref is a first step that only DevTools can take.
    async _find(f, steps, how = 'find', returnByValue = true) {
      if (!steps[0]?.ref) return this._world(`(${f})(bl.${how}(${JSON.stringify(steps)}))`, returnByValue);
      await this._world('0');
      const { object } = await this._cdp('DOM.resolveNode', { backendNodeId: steps[0].ref, executionContextId: this._context, objectGroup: 'bl' });
      return this._value('Runtime.callFunctionOn', { objectId: object.objectId, functionDeclaration: `function () { return (${f})(bl.${how}(${JSON.stringify(steps.slice(1))}, this)); }`, returnByValue, objectGroup: 'bl' });
    }
    async _callOn(objectId, f, args = []) { return this._value('Runtime.callFunctionOn', { objectId, functionDeclaration: String(f), arguments: args.map(value => ({ value })), returnByValue: true, awaitPromise: true }); }
    async _key(combo) {
      const parts = combo.length > 1 ? combo.split('+') : [combo], key = parts.pop(), modifiers = parts.reduce((m, k) => m | (flags[k] ?? 0), 0);
      if (key.length > 1 && !keys[key]) throw new Error(`Unknown key ${key}. There are: ${Object.keys(keys).join(', ')} and single characters.`);
      const [code, text = key.length === 1 ? key : undefined] = keys[key] ?? [/[a-z0-9]/i.test(key) ? key.toUpperCase().charCodeAt(0) : 0];
      const event = { key: key === 'Space' ? ' ' : key, code: /^[a-z]$/i.test(key) ? 'Key' + key.toUpperCase() : /^\d$/.test(key) ? 'Digit' + key : key.length > 1 ? key : '', windowsVirtualKeyCode: code, modifiers };
      const types = text !== undefined && !(modifiers & 7);
      if (guard && (key === 'Enter' || key === 'Space')) refuse(await this._world(key === 'Enter' ? `bl.enters(${JSON.stringify(modifiers & 6 ? combo : '')})` : 'bl.risky(/^(BUTTON|INPUT)$/.test(document.activeElement?.tagName) ? document.activeElement : null)').catch(() => ''), key);
      await this._cdp('Input.dispatchKeyEvent', { type: types ? 'keyDown' : 'rawKeyDown', ...event, ...(types && { text }), ...(modifiers & 2 && key === 'a' && { commands: ['selectAll'] }) });
      await this._cdp('Input.dispatchKeyEvent', { type: 'keyUp', ...event });
      if (key === 'Enter') await this._settle();
    }
    // An action may start a navigation. The next step should see the page it leads to.
    async _settle() {
      await this._cdp('Runtime.releaseObjectGroup', { objectGroup: 'bl' }).catch(() => {});
      await this._value('Runtime.evaluate', { expression: 'new Promise(r => setTimeout(r, 0))', awaitPromise: true, returnByValue: true }).catch(() => {});
      if (!__moving(this._target)) return;
      for (const end = Date.now() + 15000; __moving(this._target) && Date.now() < end;) await sleep(5);
      await this.waitForLoadState('domcontentloaded', { timeout: 5000 }).catch(() => {});
    }

    url() {
      const url = __url(this._target);
      if (!url) throw new Error('The page closed, or its browser stopped. Try again.');
      return url;
    }
    title() { return this.evaluate('document.title'); }
    content() { return this.evaluate("(document.doctype ? '<!DOCTYPE html>' : '') + document.documentElement.outerHTML"); }
    evaluate(f, arg) { return this._value('Runtime.evaluate', { expression: typeof f === 'function' ? `(${f})(${JSON.stringify(arg) ?? ''})` : String(f), awaitPromise: true, returnByValue: true, userGesture: true }); }
    async goto(url, { timeout = 30000, waitUntil = 'load' } = {}) {
      if (!/^[a-z][\w+.-]*:(?!\d)/i.test(url)) url = (/^(localhost|127\.|\[::1\])/.test(url) ? 'http://' : 'https://') + url;
      const { errorText } = await Promise.race([this._cdp('Page.navigate', { url }), sleep(timeout).then(() => ({ errorText: `no answer in ${timeout / 1000} s` }))]);
      if (errorText) throw new Error(`${url}: ${errorText}`);
      this._context = null;
      await this.waitForLoadState(waitUntil, { timeout });
      const status = await this.evaluate("performance.getEntriesByType('navigation')[0]?.responseStatus ?? 0").catch(() => 0);
      const at = this.url();
      return { url: () => at, status: () => status, ok: () => status >= 200 && status < 400 };
    }
    async reload(options = {}) { await this._cdp('Page.reload'); await this._settle(); await this.waitForLoadState('load', options); }
    async goBack(options = {}) { await this.evaluate('history.back()'); await sleep(50); await this.waitForLoadState('load', options); }
    async waitForLoadState(state = 'load', { timeout = 30000 } = {}) {
      if (state === 'commit') return;
      await poll(() => this.evaluate(state === 'domcontentloaded' ? "document.readyState !== 'loading'" : "document.readyState === 'complete'"), timeout, `the page to load (${state})`);
      if (state !== 'networkidle') return;
      let count = -1, since = Date.now();
      await poll(async () => { const n = await this.evaluate("performance.getEntriesByType('resource').length"); if (n !== count) { count = n; since = Date.now(); } return Date.now() - since > 500; }, timeout, 'the network to go quiet');
    }
    async waitForURL(want, { timeout = 30000 } = {}) {
      const glob = s => new RegExp('^' + s.replace(/[.+^${}()|[\]\\?]/g, '\\$&').replace(/\*\*/g, '\0').replace(/\*/g, '[^/]*').replace(/\0/g, '.*') + '$');
      const test = typeof want === 'function' ? want : want instanceof RegExp ? u => want.test(u) : u => u === want || glob(want).test(u);
      await poll(async () => test(this.url()), timeout, `the address ${want}; it is ${this.url()}`);
      await this.waitForLoadState('domcontentloaded', { timeout });
    }
    waitForFunction(f, arg, { timeout = 15000 } = {}) { return poll(() => this.evaluate(f, arg), timeout, 'the function'); }
    async waitForSelector(css, options) { const l = this.locator(css).first(); await l.waitFor(options); return l; }
    waitForTimeout(ms) { return sleep(ms); }
    async screenshot({ fullPage, path, type = 'png', quality, _clip } = {}) {
      const clip = _clip ? await _clip.evaluate(e => { e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); return { x: r.x + scrollX, y: r.y + scrollY, width: r.width, height: r.height, scale: 1 }; }) : undefined;
      return new Picture(await ask('screenshot', JSON.stringify({ format: type, quality, clip, captureBeyondViewport: !!(fullPage || clip), ...(fullPage && { clip: await this.evaluate('({x: 0, y: 0, width: document.documentElement.scrollWidth, height: document.documentElement.scrollHeight, scale: 1})') }) }), path ?? '', this._session));
    }
    async close() { await ask('closeTab', this._target); }
    locator(css) { return strict(new Locator(this, [{ css }], `locator(${JSON.stringify(css)})`), 'locator'); }
  }
  for (const name of Object.getOwnPropertyNames(Locator.prototype)) {
    if (name.startsWith('getBy')) Page.prototype[name] = function (...args) { const l = new Locator(this, [], 'page')[name](...args); l._label = l._label.slice(5); return l; };
    else if (/^(click|dblclick|hover|fill|type|press|focus|check|uncheck|setChecked|selectOption|setInputFiles|innerText|textContent|innerHTML|inputValue|getAttribute|is[A-Z]\w+)$/.test(name)) Page.prototype[name] = function (css, ...args) { return this.locator(css)[name](...args); };
  }
  const wrap = json => { const { target, session } = JSON.parse(json); return new Page(target, session); };

  globalThis.__run = async (code, setup) => {
    const { target, session, state, reopen, blood, login, guard: on } = JSON.parse(setup);
    guard = on;
    const raw = new Page(target, session), page = strict(raw, 'page');
    const console = Object.fromEntries(['log', 'info', 'warn', 'error', 'debug'].map(k => [k, (...a) => __log(a.map(show).join(' '))]));
    globalThis.console = console;
    globalThis.setTimeout = (f, ms = 0, ...a) => { const t = { on: true }; sleep(ms).then(() => t.on && f(...a)); return t; };
    globalThis.clearTimeout = t => { if (t) t.on = false; };
    const scope = {
      page, state, sleep, console,
      async open(url, options) {
        // A Blood tab keeps the memory of every page it leaves (its issue 506), so each address gets a new one.
        const old = raw._target;
        if (blood && raw.url() !== 'about:blank') {
          const { _target, _session } = wrap(await ask('newTab', 'main'));
          Object.assign(raw, { _target, _session, _context: null });
        }
        try { await raw.goto(url, { waitUntil: 'domcontentloaded', ...options }); }
        finally { if (old !== raw._target) await ask('closeTab', old).catch(() => {}); }
        if (!options?.waitUntil) await raw.waitForLoadState('load', { timeout: 4000 }).catch(() => {});
        return page;
      },
      async snap(options = {}) {
        // Chrome leaves out what it hasn't drawn yet.
        if (!blood) await raw.evaluate("for (const e of document.querySelectorAll('*')) if (getComputedStyle(e).contentVisibility === 'auto') e.style.contentVisibility = 'visible'");
        const frames = [], walk = t => { frames.push([t.frame.id, t.frame.url]); (t.childFrames ?? []).forEach(walk); };
        walk((await raw._cdp('Page.getFrameTree')).frameTree);
        const root = options.selector && (await raw._cdp('DOM.describeNode', { objectId: await raw.locator(options.selector).first()._with(id => id) })).node.backendNodeId;
        return ask('outline', JSON.stringify({ ...options, root, frames: root ? frames.slice(0, 1) : frames }), raw._target, raw._session);
      },
      ref: id => strict(new Locator(raw, [{ ref: Number(String(id).replace(/^e/, '')) }], `ref(${id})`), 'locator'),
      async md({ selector, main } = {}) { return ask('markdown', JSON.stringify({ url: raw.url(), selector, main }), await raw.content()); },
      pages: () => JSON.parse(__tabs()).map(t => t.target === raw._target ? page : strict(new Page(t.target, t.session), 'page')),
      async fillSecret(target, name) {
        const l = typeof target === 'string' ? raw.locator(target) : target;
        await l._with(async objectId => {
          const value = await ask('secret', name, await raw._callOn(objectId, function () { return this.ownerDocument.defaultView.origin; }));
          await raw._callOn(objectId, setValue, ['?']);
          await raw._cdp('Input.insertText', { text: value });
        });
      }
    };
    // Shows the user the button, and presses it if they say yes to it as it was shown.
    scope.approve = async (target, what) => {
      if (typeof what !== 'string' || !what.trim()) throw new Error('approve(button, "what it does, in a sentence") needs both');
      const l = typeof target === 'string' ? raw.locator(target) : target, p = l._page, one = s => String(s).replace(/\s+/g, ' ').trim();
      const look = () => l._aim({}, true, async () => l._find('els => bl.facts(els[0])', l._steps));
      const before = await look(), frame = on => l.evaluate((e, on) => { if (on) { e.dataset.bloodline = e.style.outline; e.style.outline = '4px solid #e11'; } else { e.style.outline = e.dataset.bloodline; delete e.dataset.bloodline; } }, on);
      await frame(true);
      let picture;
      try { picture = (await p.screenshot())._index; } finally { await frame(false).catch(() => {}); }
      const text = [`The agent says: ${one(what).slice(0, 400)}`, `Button: ${before.button}`, `Page: ${before.url.slice(0, 200)}`, ...before.fields.slice(0, 15).map(([k, v]) => `${k}: ${one(v).slice(0, 300)}`), before.fields.length > 15 && `and ${before.fields.length - 15} more fields`, before.amounts.length && `Amounts shown: ${before.amounts.join(', ')}`].filter(Boolean).join('\n');
      const said = await ask('ask', JSON.stringify({ title: `Press "${before.button.slice(0, 60)}" on ${before.url.split('/')[2]}?`, text, yes: before.button.slice(0, 30), picture }));
      if (JSON.parse(said) !== 'yes') throw new Error(JSON.parse(said) === 'no' ? "The user said no, so nothing was pressed. Don't try it another way." : 'Nobody answered, so nothing was pressed.');
      if (JSON.stringify(await look()) !== JSON.stringify(before)) throw new Error('The page changed while the user was deciding, so nothing was pressed. Check it, then ask again.');
      await l.click({ _approved: true });
      return 'approved and pressed';
    };
    // Has the user sign in, in a window of their own, and signs this session in with that.
    scope.signIn = async (name = login, url = raw.url()) => {
      if (!name) throw new Error('signIn("name", address) needs a name to save the login under');
      if (!/^https?:/.test(url)) throw new Error('signIn needs the address of the site: open it first, or pass it');
      if (JSON.parse(await ask('signIn', name, url)) !== 'yes') throw new Error('The user did not sign in.');
      await ask('signedIn', name);
      await raw.goto(url, { waitUntil: 'domcontentloaded' });
      return `signed in as "${name}"`;
    };
    scope.context = strict({ pages: scope.pages, cookies: async () => (await raw._cdp('Network.getCookies')).cookies, newPage: async () => strict(wrap(await ask('newTab', '')), 'page') }, 'context');
    if (reopen) await raw.goto(reopen, { waitUntil: 'domcontentloaded', timeout: 15000 }).catch(() => {});
    const names = Object.keys(scope), make = body => new Function(...names, `return (async () => {${body}\n})()`);
    let f;
    try { f = make(`return (${code.trim().replace(/;$/, '')}\n)`); } catch { f = make(code); }
    let out;
    const result = { images: [] };
    try { out = await f(...names.map(n => scope[n])); }
    catch (e) {
      result.error = e instanceof Error ? e.message : show(e);
      const line = /<input>:(\d+)/.exec(e?.stack ?? '')?.[1];
      if (line) result.error += `\n(line ${Math.max(1, line - 2)} of the code)`;
    }
    const pictures = [out].flat().filter(v => v instanceof Picture);
    result.images = pictures.map(p => p._index);
    if (out !== undefined && !pictures.length) result.text = out instanceof Page ? '' : out instanceof Locator ? `(${out._label})` : show(out);
    try { result.state = JSON.parse(JSON.stringify(state)); } catch { result.lost = true; }
    if (login) result.out = /\/(log|sign)[-_]?in\b|\/sso\b/i.test(__url(raw._target).split('?')[0]) || await Promise.race([raw._world("bl.find([{ css: 'input[type=password]:not([autocomplete=new-password])' }]).filter(bl.visible).length === 1").catch(() => false), sleep(1000).then(() => false)]);
    result.at = { url: __url(raw._target), title: await Promise.race([raw.title().catch(() => ''), sleep(1000).then(() => '')]) };
    return JSON.stringify(result);
  };
})();
