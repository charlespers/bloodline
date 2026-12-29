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
    // A label around a field holds what is in the field too. That is not part of its name.
    const around = (n, el) => n === el ? '' : n.nodeType === 3 ? n.data : [...n.childNodes].map(c => around(c, el)).join('');
    const labels = el => [...(el.labels ?? [])].map(l => l.contains(el) ? around(l, el) : l.textContent).join(' ');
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
    const record = el => el.closest('tr,[role=row],li,[role=listitem],article,[role=article]');
    const keys = el => {
      const row = record(el);
      if (!row) return [];
      const cells = [...row.querySelectorAll('td,th,[role=cell],[role=gridcell],[role=rowheader]')].filter(e => record(e) === row && visible(e));
      return [row.getAttribute('data-key'), ...cells.map(e => e.innerText),
        ...[...row.childNodes].filter(n => n.nodeType === 3).map(n => n.data)].map(clean).filter(Boolean);
    };
    const inRow = (el, s) => s.row === undefined || keys(el).includes(clean(String(s.row)));
    const steps = {
      css: (roots, s) => roots.flatMap(r => s.css.startsWith('text=') ? text(r, { text: s.css.slice(5) }) : /^(xpath=|\/\/)/.test(s.css) ? (x => Array.from({ length: x.snapshotLength }, (_, i) => x.snapshotItem(i)))(document.evaluate(s.css.replace(/^xpath=/, ''), r, null, 7)) : css(r, s.css)),
      role: (roots, s) => roots.flatMap(r => css(r, candidates(s.role)).filter(el => role(el) === s.role && inRow(el, s) && (!s.name || match(name(el), s.name, s.exact)) && (s.hidden || visible(el) && !hidden(el)))),
      text: (roots, s) => roots.flatMap(r => text(r, s.text, s.exact)),
      label: (roots, s) => roots.flatMap(r => all(r).filter(el => /^(INPUT|TEXTAREA|SELECT|BUTTON|METER|OUTPUT|PROGRESS)$/.test(el.tagName) || el.isContentEditable || el.hasAttribute('role')).filter(el => inRow(el, s) && match(el.getAttribute('aria-label') || labels(el) || (el.hasAttribute('aria-labelledby') ? byId(el, el.getAttribute('aria-labelledby')) : ''), s.label, s.exact))),
      attribute: (roots, s) => roots.flatMap(r => css(r, `[${s.attribute}]`).filter(el => match(el.getAttribute(s.attribute), s.value, s.exact))),
      filter: (els, s) => els.filter(el =>
        (!s.hasText || match(el.textContent, s.hasText)) && (!s.hasNotText || !match(el.textContent, s.hasNotText)) &&
        (!s.has || find(s.has, el).length) && (!s.hasNot || !find(s.hasNot, el).length) &&
        (s.visible === undefined || visible(el) === s.visible)),
      nth: (els, s) => [els.at(s.nth)].filter(Boolean)
    };
    const find = (list, from = document) => [...new Set(list.reduce((els, s) => steps[Object.keys(s)[0]](els, s), [from]))];
    // Buttons that send, spend or delete, by their name. Links and menus only lead somewhere.
    const risk = /^(publish|post|send|submit|pay|buy|purchase|place (your )?order|order now|check ?out|subscribe|confirm|delete|remove|transfer|withdraw|donate|tweet|reply|comment|launch|go live|deploy|authorize|invite|follow|book|sign up)\b/i;
    const risky = el => { el = el?.closest('button,input,[role=button],a'); return el && !/^(link|tab|menuitem|textbox|searchbox|combobox)$/.test(role(el)) && !el.hasAttribute('aria-haspopup') && risk.test(name(el)) ? clean(name(el)).slice(0, 60) : ''; };
    // Links that do something by being followed, by their name. A task asks before it follows one.
    const act = /^(unsubscribe|opt[ -]?out|delete|remove|erase|confirm|approve|revoke|deactivate|cancel .|abmelden|abbestellen|löschen|entfernen|bestätigen|stornieren)/i;
    // Or by their address, whatever they are called: old shops fill the basket that way.
    const deed = href => {
      let u; try { u = new URL(href); } catch { return false; }
      const verb = '(delete|remove|destroy|trash|unsubscribe|opt-?out|revoke)', id = '([0-9]+|[0-9a-f-]{16,})';
      return [...u.searchParams].some(([k, v]) => /^(add[-_]to[-_]cart|remove[-_]item|_method|unsubscribe|delete|remove|destroy)$/i.test(k) || /^(action|do|op|cmd)$/i.test(k) && RegExp('^' + verb, 'i').test(v))
        || RegExp(`/(unsubscribe|opt-?out)(/|$)|/${verb}/${id}/?$|/${id}/${verb}/?$`, 'i').test(u.pathname);
    };
    const acts = el => { el = el?.closest('a[href]'); return !!el && (act.test(clean(name(el))) || deed(el.href)); };
    // What the site says is wrong with a form that is still there.
    const wrong = () => {
      if (!all(document).some(e => /^(INPUT|TEXTAREA|SELECT)$/.test(e.tagName) && !/^(hidden|submit|button|reset|image|search)$/.test(e.type) && visible(e))) return [];
      const says = /error|invalid|required|\bmust\b|missing|can(no|['’])t|not (valid|accepted|available|allowed|found|enough)|incorrect|wrong|too (long|short|many|large)|expired|try again|please (enter|choose|check|correct|use)|failed|fehler|ungültig|pflicht|fehlt|erforderlich/i;
      const texts = all(document).filter(e => visible(e) && !e.closest('a,button,nav,footer')).flatMap(e => {
        const kind = e.getAttribute('class') || '';
        if (e.getAttribute('aria-invalid') === 'true') return [clean(name(e)) + ': ' + (e.validationMessage || 'marked as wrong')];
        if (!/error|invalid|danger|warning/i.test(kind) && e.getAttribute('role') !== 'alert' && !/^assertive$/.test(e.getAttribute('aria-live'))) return [];
        const t = clean(e.innerText || '');
        return t && t.length <= 300 && (/error/i.test(kind) || says.test(t)) ? [t] : [];
      });
      return [...new Set(texts)].slice(0, 5);
    };
    // What Enter or Ctrl+Enter would press for the field that has the focus.
    const enters = combo => { const el = document.activeElement, form = el?.form ?? el?.closest('form'); return !el || el === document.body ? '' : risky(el) || (combo || el.tagName === 'INPUT') && risky([...form?.querySelectorAll('button,input[type=submit]') ?? []].find(b => /^(submit|image)$/.test(b.type))) || (combo && (el.isContentEditable || el.tagName === 'TEXTAREA') ? 'send with ' + combo : ''); };
    // A field named "action" stands in the way of the form's own.
    const form = (el, what) => el.form ? Object.getOwnPropertyDescriptor(HTMLFormElement.prototype, what).get.call(el.form) : undefined;
    // What a yes to this button would be about: its name, what the fields around hold, and the amounts shown.
    const facts = el => {
      const part = el.closest('form,dialog,[role=dialog],main') ?? document.body, short = s => clean(s).slice(0, 300);
      const fields = all(document).filter(e => (/^(INPUT|TEXTAREA|SELECT)$/.test(e.tagName) && !/^(hidden|submit|button|reset|image)$/.test(e.type) || e.isContentEditable && !e.parentElement?.isContentEditable) && visible(e))
        .map(e => [short(name(e)).slice(0, 80) || e.name || 'Text', e.type === 'password' ? '(hidden)' : /^(checkbox|radio)$/.test(e.type) ? (e.checked ? 'yes' : '') : e.type === 'file' ? [...e.files].map(f => f.name).join(', ') : e.tagName === 'SELECT' ? [...e.selectedOptions].map(o => o.label).join(', ') : e.isContentEditable ? e.innerText : e.value]).filter(f => clean(f[1]));
      const legacy = !!el.closest('a[href]') || !!(el.form && (el.getAttribute('formmethod') || form(el, 'method')) === 'get');
      const destination = el.closest('a[href]')?.href || (el.hasAttribute('formaction') ? el.formAction : form(el, 'action'));
      // Compare the submitted identity, not just visible labels.
      const hidden = [...form(el, 'elements') ?? []].filter(e => e.type === 'hidden').map(e => [e.name,e.value]);
      // No request is held for these, so the card has to say what goes along unseen.
      const along = !legacy ? [] : el.closest('a[href]') ? [...new URL(destination, location.href).searchParams] : hidden;
      const twins = all(document).filter(e => e !== el && visible(e) && role(e) === 'button' && clean(name(e)) === clean(name(el))), duplicates = twins.length;
      // What tells it from the others: the text of the largest part around it that has none of them.
      let row = el;
      while (duplicates && row.parentElement && !twins.some(e => row.parentElement.contains(e))) row = row.parentElement;
      const button = short(name(el)) || clean(el.outerHTML).slice(0, 80);
      // A single Reply or Refund still needs a subject. Prefer the visible
      // row; on a detail page use the heading and the byline just below it.
      if (!duplicates) row = el.closest('tr,li,[role=row],.row,.card') || el;
      let beside = row === el ? '' : short(row.innerText.replace(el.innerText, ' ')).slice(0, 160);
      if (!duplicates && !beside && !el.closest('a[href]')) {
        const heading = [...(el.closest('article,dialog,main') || document).querySelectorAll('h1,h2,[role=heading]')].find(visible);
        if (heading) {
          const line = heading.nextElementSibling;
          const by = line?.matches('p,small,address') && visible(line) && short(line.innerText).split(':')[0].slice(0, 60);
          const title = short(heading.innerText).slice(0, 90);
          const number = location.pathname.match(/\/(\d+)\/?$/)?.[1];
          beside = [number && !title.includes(number) && '#' + number, title, by].filter(Boolean).join(' · ');
        }
      }
      const money = /(?:[$€£¥]|\b(?:USD|EUR|GBP))\s?\d[\d.,]*|\d[\d.,]*\s?(?:[$€£¥]|(?:USD|EUR|GBP)\b)/g;
      // A checkout total often stands just before the form, not in it.
      const prices = part.innerText.match(money) ?? (/^(pay|buy|purchase|place .*order|order|checkout)\b/i.test(button)
        ? document.body.innerText.match(money) : null);
      return { legacy, along, destination, link: !!el.closest('a[href]'), hidden, duplicates, beside, url: location.href, button, fields, amounts: [...new Set(prices)].slice(0, 12) };
    };
    return {
      risky, enters, acts, wrong, label: (el, self) => clean(name(self ? el : el.closest('a'))).slice(0, 60), facts,
      draft(entries) {
        const url = location.href;
        const fields = entries.map(([css,value]) => {
          const find = () => this.one([{css}]);
          const el = find();
          const describe = () => [clean(name(el)) || el.name || css, el.type, form(el, 'action'), el.name, el.value];
          if (!el || !el.matches('input,textarea,select') || /^(password|hidden|file|radio|checkbox|button|submit|reset|image)$/.test(el.type) || el.multiple)
            throw Error(`Choose one ordinary text field or select for ${css}.`);
          const before = describe(), label = before[0];
          const check = () => {
            if (location.href !== url || !el.isConnected || el !== find() || !visible(el) || el.matches(':disabled') || el.readOnly ||
                JSON.stringify(describe()) !== JSON.stringify(before)) throw Error(`${label} changed. Check the form again.`);
          };
          check();
          return { el, check, value, label, before };
        });
        if (new Set(fields.map(f => f.el)).size !== fields.length) throw Error('Choose each field only once.');
        return {
          facts: [['Page',url], ...fields.map(f => [f.label,f.value])],
          apply() {
            fields.forEach(f => f.check());
            for (const { el, check, value, before } of fields) {
              check();
              el.value = value;
              before[4] = value;
              el.dispatchEvent(new Event('input',{bubbles:true,composed:true}));
              el.dispatchEvent(new Event('change',{bubbles:true}));
              if (el.value !== value || !el.validity.valid) break;
            }
          },
          verify() {
            for (const { el, check, value, label } of fields) {
              if (!el.isConnected || el.value !== value || !el.validity.valid)
                throw Error(`${label}: requested ${JSON.stringify(value)}, now ${el.isConnected ? JSON.stringify(el.value) : 'missing'} (changed or invalid). Check the form before submitting.`);
              check();
            }
          }
        };
      },
      read(checks) {
        const values = [];
        for (const [selector, want] of checks) {
          const el = this.one([{ css: selector }]);
          const value = el && visible(el) ? clean(el.innerText) : null;
          if (value === null || !match(value, want, true)) return { wait: `${selector} to show ${want.re ?? JSON.stringify(want.text)}; found ${value === null ? 'nothing visible' : JSON.stringify(value.slice(0,120))}` };
          values.push([selector, value]);
        }
        return { values };
      },
      find,
      one(list, from) { const els = this.find(list, from); if (els.length > 1) throw `matches ${els.length} elements: ${els.slice(0, 3).map(el => JSON.stringify((keys(el).join(' ') || clean(name(el)) || role(el)).slice(0, 120))).join('  ')}. Narrow it with an exact cell, e.g. getByRole('button',{name:'Review',row:'ID'})`; return els[0] ?? null; },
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
      const before = this.value;
      const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(this), 'value').set;
      set.call(this, value);
      if (this.value !== value) {
        set.call(this, before);
        throw new Error(`Invalid ${type} value.`);
      }
      this.dispatchEvent(new Event('input', { bubbles: true, composed: true })); this.dispatchEvent(new Event('change', { bubbles: true }));
      return {};
    }
    this.select();
    return { insert: true };
  };

  // Move only cell text to the script. Decimal arithmetic stays here, out of both the page and the model.
  const grid = function () {
    if (this.matches('ul,ol,[role=list]')) return [['key','text'], ...[...this.querySelectorAll('li,[role=listitem]')].map(e => [e.dataset.key || e.id, e.innerText.trim()])];
    const rows = [...this.querySelectorAll('tr,[role=row]')].filter(r => !r.hidden && getComputedStyle(r).display !== 'none');
    return rows.map(r => [...r.querySelectorAll('th,td,[role=columnheader],[role=rowheader],[role=gridcell],[role=cell]')].map(e => {
      if (e.rowSpan > 1 || e.colSpan > 1 || e.closest('tr,[role=row]') !== r) throw Error('Nested or merged cells. Read the rows separately.');
      return e.innerText.replace(/\s+/g,' ').trim();
    }));
  };
  function summarize([headers, ...data], { key, columns, where = {}, sum, expected }) {
    if (!headers?.length || headers.includes('') || new Set(headers).size !== headers.length) throw Error('Need a single row of distinct column names.');
    const index = name => {
      const i = headers.indexOf(name);
      if (i < 0) throw Error(`No column ${JSON.stringify(name)}. Columns: ${JSON.stringify(headers)}`);
      return i;
    };
    const filters = Object.entries(where).map(([k,v]) => [index(k), String(v)]);
    const show = columns ?? (sum ? [] : headers);
    const pick = show.map(index), id = key && index(key), amount = sum && index(sum);
    let count = 0, missing = 0, total = 0n, high, largest, currency;
    const rows = [], seen = new Set(), gaps = [];
    const decimal = n => (n < 0n ? '-' : '') + (n < 0n ? -n : n).toString().padStart(3,'0').replace(/(..)$/,'.$1');
    for (const row of data) {
      if (row.length !== headers.length) throw Error('The table changed or has uneven rows. Check its columns.');
      if (key && (!row[id] || seen.has(row[id]))) throw Error(`Missing or duplicate ${key}: ${JSON.stringify(row[id])}`);
      if (key) seen.add(row[id]);
      if (!filters.every(([i,v]) => row[i] === v)) continue;
      count++;
      if (sum) {
        const v = row[amount];
        if (!v) { missing++; continue; }
        const m = /^([-+]?)([$£€]|[A-Z]{3})?\s*(\d+|\d{1,3}(?:,\d{3})+)(?:\.(\d{1,2}))?$/.exec(v);
        if (!m) throw Error(`Not a decimal amount in ${sum}: ${JSON.stringify(v.slice(0,60))}`);
        currency ??= m[2] ?? '';
        if (currency !== (m[2] ?? '')) throw Error('Mixed currency labels. Filter to one currency.');
        const cents = BigInt(m[3].replace(/,/g,'') + (m[4] ?? '').padEnd(2,'0')) * (m[1] === '-' ? -1n : 1n);
        total += cents;
        if (high === undefined || high < cents) {
          high = cents;
          largest = { ...(key && { [key]: row[id] }), [sum]: decimal(cents) };
        }
      }
      if (pick.length) rows.push(Object.fromEntries(show.map((name,i) => [name,row[pick[i]]])));
    }
    if (missing) gaps.push(`${missing} of ${count} rows had no ${sum}`);
    if (expected !== undefined && data.length !== expected) gaps.push(`Found ${data.length} rows, expected ${expected}`);
    return { count, ...(sum && { total: decimal(total), largest, currency: currency || undefined }), ...(pick.length && { rows }), ...(gaps.length && { gaps }) };
  }

  const keys = { Enter: [13, '\r'], Tab: [9], Escape: [27], Backspace: [8], Delete: [46], ArrowLeft: [37], ArrowUp: [38], ArrowRight: [39], ArrowDown: [40], Home: [36], End: [35], PageUp: [33], PageDown: [34], Space: [32, ' '] };
  const flags = { Alt: 1, Control: 2, ControlOrMeta: 2, Meta: 4, Shift: 8 };

  class Locator {
    constructor(page, steps, label) { Object.assign(this, { _page: page, _steps: steps, _label: label }); }
    _add(step, label) { return strict(new Locator(this._page, [...this._steps, step], `${this._label}.${label}`), 'locator'); }
    toString() { return this._label; }
    locator(css, options) {
      const tail = /:has-text\((?:"([^"\\]*)"|'([^'\\]*)')\)$/.exec(css);
      let l = this._add({ css: tail ? css.slice(0,tail.index) || '*' : css }, `locator(${JSON.stringify(css)})`);
      if (tail) l = l.filter({hasText:tail[1] ?? tail[2]});
      return options ? l.filter(options) : l;
    }
    getByRole(role, { name, exact, row, includeHidden } = {}) { return this._add({ role, name: pattern(name), exact, row, hidden: includeHidden }, `getByRole(${role}${name ? `, ${name}` : ''})`); }
    getByText(text, { exact } = {}) { return this._add({ text: pattern(text), exact }, `getByText(${text})`); }
    getByLabel(text, { exact, row } = {}) { return this._add({ label: pattern(text), exact, row }, `getByLabel(${text})`); }
    getByPlaceholder(text, { exact } = {}) { return this._add({ attribute: 'placeholder', value: pattern(text), exact }, `getByPlaceholder(${text})`); }
    getByAltText(text, { exact } = {}) { return this._add({ attribute: 'alt', value: pattern(text), exact }, `getByAltText(${text})`); }
    getByTitle(text, { exact } = {}) { return this._add({ attribute: 'title', value: pattern(text), exact }, `getByTitle(${text})`); }
    getByTestId(id) { return this._add({ attribute: 'data-testid', value: pattern(id), exact: true }, `getByTestId(${id})`); }
    filter({ hasText, hasNotText, has, hasNot, visible, ...unknown } = {}) {
      if (Object.keys(unknown).length) throw Error(`Unknown locator filter: ${Object.keys(unknown).join()}`);
      for (const child of [has,hasNot]) if (child !== undefined && (!(child instanceof Locator) || child._page !== this._page || child._steps[0].ref))
        throw Error('Use a relative locator on the same page for has or hasNot.');
      return this._add({ filter: 1, hasText: pattern(hasText), hasNotText: pattern(hasNotText), has:has?._steps, hasNot:hasNot?._steps, visible }, 'filter()');
    }
    nth(nth) { return this._add({ nth }, `nth(${nth})`); }
    first() { return this.nth(0); }
    last() { return this.nth(-1); }

    // Retry discovery, never dispatch. Once a write has a candidate, a replacement is not that candidate.
    _check(id) {
      return this._page._callOn(id, function (steps) {
        if (!this.isConnected || (!steps[0]?.ref && bl.one(steps) !== this)) throw Error('The target changed. Check the new page first.');
      }, [this._steps]);
    }
    async _with(use, { timeout = 15000 } = {}, read = false) {
      let pinned, rebound = false;
      const end = Date.now() + timeout;
      for (let pause = 10, why = 'nothing matches'; ; pause = Math.min(pause * 2, 100)) {
        let using = false;
        try {
          const objectId = pinned ?? await this._page._element(this._steps);
          if (objectId) {
            using = true;
            if (pinned) await this._check(pinned);
            if (!read) pinned = objectId;
            const r = await use(objectId);
            if (typeof r?.wait !== 'string') return r;
            why = r.wait;
          } else why = 'nothing matches';
        } catch (e) {
          if ((using && (!read || rebound)) || !/context|navigat|Could not find object|No node|detached/i.test(e.message)) throw new Error(`${this._label}: ${e.message}`);
          if (using) rebound = true;
          why = 'the page was changing';
        }
        if (Date.now() + pause > end) throw new Error(`${this._label}: gave up after ${timeout / 1000} s, ${why}.`);
        await sleep(pause);
      }
    }
    _call(f, args = [], options, read = false) {
      if (read) f = `function (...a) { if (!this.isConnected) throw Error('detached'); return (${f}).apply(this,a); }`;
      return this._with(async id => ({ value: await this._page._callOn(id, f, args) }), options, read).then(r => r.value);
    }
    _aim(options, enabled, then) { return this._with(async id => { const at = await this._page._callOn(id, aim, [enabled]); return typeof at === 'string' ? { wait: at } : then(at, id); }, options); }

    async click(options = {}) {
      return this._aim(options, true, async (at,id) => {
        const button = options.button ?? 'left', modifiers = (options.modifiers ?? []).reduce((m, k) => m | flags[k], 0), buttons = { left: 1, right: 2, middle: 4 }[button];
        const mouse = (type, more) => this._page._cdp('Input.dispatchMouseEvent', { type, ...at, modifiers, ...more });
        await mouse('mouseMoved');
        await this._check(id);
        if (options[approved]) {
          if (JSON.stringify(await this._find('els => bl.facts(els[0])')) !== options[approved]) throw Error('The page changed. Nothing was pressed.');
        } else if (guard) refuse(await this._find('els => bl.risky(els[0])', this._steps), this._label);
        const now = await this._page._callOn(id,aim,[true]);
        if (now.x !== at.x || now.y !== at.y) throw Error('The target moved or changed. Check it again.');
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
        if (found.some(o => o.matches(':disabled'))) throw Error('That option is disabled.');
        for (const o of this.options) o.selected = found.includes(o);
        this.dispatchEvent(new Event('input', { bubbles: true })); this.dispatchEvent(new Event('change', { bubbles: true }));
        return found.map(o => o.value);
      }, [[wanted].flat()], options);
    }
    scrollIntoViewIfNeeded(o) { return this._call(function () { this.scrollIntoView({ block: 'center', inline: 'nearest' }); }, [], o, true); }
    // What the agent made up itself is no file of his. One from his disk is his to choose.
    async setInputFiles(files, o) {
      files = [files].flat();
      if (!free || !files.every(f => f?.name && f.buffer !== undefined)) throw Error(`Only the user can choose a file of theirs. Use approve(locator, reason, {file:true}) in Chrome.${free ? " A file you make up is {name:'a.txt',mimeType:'text/plain',buffer:'its text'}." : ''}`);
      return this._call(function (all) {
        if (this.type !== 'file') throw Error('that is no field for files');
        if (all.length > 1 && !this.multiple) throw Error('it takes one file');
        const to = new DataTransfer();
        for (const { name, type, data } of all) to.items.add(new File([typeof data === 'string' ? data : new Uint8Array(data)], name, { type }));
        this.files = to.files;
        this.dispatchEvent(new Event('input', { bubbles: true })); this.dispatchEvent(new Event('change', { bubbles: true }));
      }, [files.map(f => ({ name: String(f.name), type: f.mimeType ?? '', data: typeof f.buffer === 'string' ? f.buffer : [...f.buffer] }))], o);
    }
    innerText(o) { return this._call(function () { return this.innerText; }, [], o, true); }
    textContent(o) { return this._call(function () { return this.textContent; }, [], o, true); }
    innerHTML(o) { return this._call(function () { return this.innerHTML; }, [], o, true); }
    inputValue(o) { return this._call(function () { return this.value; }, [], o, true); }
    getAttribute(name, o) { return this._call(function (n) { return this.getAttribute(n); }, [name], o, true); }
    isChecked(o) { return this._call(function () { return this.checked ?? this.getAttribute('aria-checked') === 'true'; }, [], o, true); }
    isDisabled(o) { return this._call(function () { return this.matches(':disabled') || !!this.closest('[aria-disabled=true]'); }, [], o, true); }
    async isEnabled(o) { return !await this.isDisabled(o); }
    boundingBox(o) { return this._call(function () { const { x, y, width, height } = this.getBoundingClientRect(); return { x, y, width, height }; }, [], o, true); }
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
      if (Date.now() + pause > end) throw new Error(`Gave up after ${timeout / 1000} s waiting for ${typeof what === 'function' ? what() : what}.`);
      await sleep(pause);
    }
  }

  // In a signed-in session, what sends or spends waits for the user.
  const approved = Symbol();
  let guard = false, free = false, inBlood = false;
  const refuse = (what, label) => { if (what) throw new Error(`${label}: "${what}" acts in the user's name, so it needs their yes. Use await approve(button, "what it does") in place of this step. Don't try another way.`); };

  class Picture { constructor(index) { this._index = Number(index); } toJSON() { return '(picture)'; } }
  class Page {
    constructor(target, session) {
      Object.assign(this, { _target: target, _session: session, _frame: null, _context: null });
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
    _task(address = '') { return ask('taskPage',address); }
    async _world(expression, returnByValue = true) {
      for (let again = false; ; again = true) {
        if (this._context === null || again) {
          const { frameTree } = await this._cdp('Page.getFrameTree');
          this._context = (await this._cdp('Page.createIsolatedWorld', { frameId: this._frame ?? frameTree.frame.id, worldName: 'bloodline' })).executionContextId;
          await this._value('Runtime.evaluate', { contextId: this._context, expression: `globalThis.bl ??= (${inPage})(); 0`, returnByValue: true });
        }
        try { return await this._value('Runtime.evaluate', { contextId: this._context, expression, returnByValue, objectGroup: 'bl' }); }
        catch (e) { if (again || !/context|bl is not defined/i.test(e.message)) throw e; } // the page moved on
      }
    }
    async _element(steps) {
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
      const url = __url(this._target, this._session);
      if (!url) throw new Error('The page closed, or its browser stopped. Try again.');
      return url;
    }
    title() { return this.evaluate('document.title'); }
    content() { return this.evaluate("(document.doctype ? '<!DOCTYPE html>' : '') + document.documentElement.outerHTML"); }
    evaluate(f, arg) { return this._value('Runtime.evaluate', { expression: typeof f === 'function' ? `(${f})(${JSON.stringify(arg) ?? ''})` : String(f), awaitPromise: true, returnByValue: true, userGesture: true }); }
    async goto(url, { timeout = 30000, waitUntil = 'load' } = {}) {
      if (!/^[a-z][\w+.-]*:(?!\d)/i.test(url)) url = (/^(localhost|127\.|\[::1\])/.test(url) ? 'http://' : 'https://') + url;
      await this._leave();
      const { errorText } = await Promise.race([this._cdp('Page.navigate', { url }), sleep(timeout).then(() => ({ errorText: `no answer in ${timeout / 1000} s` }))]);
      if (errorText) throw new Error(`${url}: ${errorText}`);
      this._context = null;
      if (waitUntil === 'load' && timeout > 10000) {
        // Some pages never finish loading, though all there is to read is there.
        await this.waitForLoadState('domcontentloaded', { timeout });
        await this.waitForLoadState('load', { timeout: 10000 }).catch(() => {});
      } else await this.waitForLoadState(waitUntil, { timeout });
      const status = await this.evaluate("performance.getEntriesByType('navigation')[0]?.responseStatus ?? 0").catch(() => 0);
      if (inBlood && [403, 429, 503].includes(status)) console.log(`Note: ${url} refused Blood Browser (status ${status}). session({engine:"chrome"}) moves this session to Chrome.`);
      const at = this._session.startsWith('read-') ? await this._world('location.href') : this.url();
      return { url: () => at, status: () => status, ok: () => status >= 200 && status < 400 };
    }
    // After a no nothing goes out from a page until the agent leaves it.
    _leave() { return this._session === 'guest' || this._session.startsWith('read-') ? undefined : ask('leave', this._target); }
    async reload(options = {}) { await this._leave(); await this._cdp('Page.reload'); await this._settle(); await this.waitForLoadState('load', options); }
    async goBack(options = {}) { await this._leave(); await this.evaluate('history.back()'); await sleep(50); await this.waitForLoadState('load', options); }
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
    locator(css, options) { return new Locator(this, [], 'page').locator(css, options); }
    async $(css) { const l = this.locator(css); return await l.count() ? l.first() : null; }
    $$(css) { return this.locator(css).all(); }
    $eval(css, f, arg) { return this.locator(css).first().evaluate(f, arg); }
    $$eval(css, f, arg) { return this.locator(css).evaluateAll(f, arg); }
  }
  for (const name of Object.getOwnPropertyNames(Locator.prototype)) {
    if (name.startsWith('getBy')) Page.prototype[name] = function (...args) { const l = new Locator(this, [], 'page')[name](...args); l._label = l._label.slice(5); return l; };
    else if (/^(click|dblclick|hover|fill|type|press|focus|check|uncheck|setChecked|selectOption|setInputFiles|innerText|textContent|innerHTML|inputValue|getAttribute|is[A-Z]\w+)$/.test(name)) Page.prototype[name] = function (css, ...args) { return this.locator(css)[name](...args); };
  }
  const wrap = json => { const { target, session } = JSON.parse(json); return new Page(target, session); };

  function inspect(page, {expect, timeout = 5000, selector = 'h1'}) {
    const checks = Object.entries(expect ?? { [selector]: /./ }).map(([k,v]) => [k,pattern(v)]);
    let why = 'the page';
    return poll(async () => {
      const { values, wait } = await page._world(`bl.read(${JSON.stringify(checks)})`);
      why = wait;
      return values && Object.fromEntries(values);
    }, timeout, () => why);
  }
  const review = async (page,title,facts,yes,words = '') => {
    const said = JSON.parse(await ask('ask',JSON.stringify({title,facts,yes,words}),page._target));
    if (said !== 'yes') throw Error('Not approved. Stop here.');
  };
  // Save data only, never JavaScript or a live page. Every replay reviews the expanded address.
  function address(template, params) {
    const path = /^https?:\/\/[^/@{}?#\s]+(\/[^#\s]*)$/.exec(template);
    if (!path) throw Error('Use a fixed http(s) site and a path with {parameters}.');
    const used = new Set();
    const url = template.replace(/\{(\w+)\}/g, (_,k) => {
      if (!Object.hasOwn(params,k) || !/^[a-zA-Z0-9_-]{1,100}$/.test(params[k])) throw Error(`Give ${k} as a short ID.`);
      used.add(k);
      return encodeURIComponent(params[k]);
    });
    if (/[{}]/.test(url) || Object.keys(params).some(k => !used.has(k))) throw Error('The parameters do not match the source.');
    return url;
  }
  async function endpoint(page,spec,params) {
    const {source,fields,docs,schema} = spec.feed;
    const url = address(source,params), origin = spec.source.split('/').slice(0,3).join('/') + '/';
    if (!url.startsWith(origin) || !docs?.startsWith(origin)) throw Error('Give the public documentation and endpoint on the same site.');
    await review(page,'Use this public JSON feed?', [['Documentation',docs],['GET',url],['Fields',JSON.stringify(fields)]],'Read feed');
    const tab = wrap(await ask('fresh','chrome',url));
    try {
      const response = await tab.goto(url,{timeout:10000});
      const text = await tab._world(`location.href === new URL(${JSON.stringify(url)}).href && document.contentType === 'application/json' && document.body.innerText.slice(0,1048577)`);
      if (!response.ok() || !text || text.length>1048576) throw Error('Not a public JSON response.');
      const record = JSON.parse(text);
      if (!same(record)) throw Error('Expected one record.');
      const shape = Object.keys(record).sort().map(k=>[k,typeof record[k]]);
      if (schema && JSON.stringify(shape)!==JSON.stringify(schema)) throw Error('Feed schema changed.');
      const data = Object.fromEntries(spec.checks.map(([selector,want])=>{
        const k = fields[selector], v = record[k];
        if (!Object.hasOwn(record,k) || !['string','boolean','number'].includes(typeof v) ||
            typeof v==='number' && !Number.isSafeInteger(v) ||
            !(want.re === undefined ? String(v)===want.text : new RegExp(want.re,want.flags).test(String(v))))
          throw Error('Feed value missing or unexpected.');
        return [selector,String(v)];
      }));
      return {url,data,shape};
    } finally { await ask('dispose',tab._session); }
  }
  async function lookup(page,state,{save,lookup,source,expect,params={},timeout=1500,feed,page:usePage},blood) {
    const name = save ?? lookup, slot = 'lookup:'+name;
    if (!/^[\w-]{1,60}$/.test(name)) throw Error('Choose a short name for the lookup.');
    const spec = save ? {source,checks:Object.entries(expect ?? {}).map(([k,v])=>[k,pattern(v)])} : state[slot];
    if (!spec || spec.disabled) throw Error('No lookup or disabled. Check the source and save again.');
    if (!spec.checks.length) throw Error('Give required selectors in expect.');
    const url = address(spec.source,params);
    const tests = Object.fromEntries(spec.checks.map(([k,p]) => [k,p.re === undefined ? p.text : new RegExp(p.re,p.flags)]));
    const run = async () => (await compare(page,{sources:[url],expect:tests,timeout},blood))[0];
    if (spec.feed && !usePage) {
      try {
        const {url,data} = await endpoint(page,spec,params);
        return {name,url,data};
      } catch(e) { throw Error(`${e.message} Use page:true to review the page instead.`); }
    }
    const first = await run();
    if (first.gap) {
      if (!save) state[slot] = {...spec,disabled:true};
      throw Error(`${name} ${save?'not saved':'disabled'}: ${first.gap}`);
    }
    if (save) {
      const replay = await run();
      if (JSON.stringify(first.data) !== JSON.stringify(replay.data)) throw Error('The second read differed. Nothing saved.');
      if (feed) {
        spec.feed = {source:feed.source,fields:feed.fields,docs:feed.docs};
        const sample = await endpoint(page,spec,params);
        if (JSON.stringify(first.data)!==JSON.stringify(sample.data)) throw Error('The feed disagrees with the page. Nothing saved.');
        spec.feed.schema = sample.shape;
        first.feed = sample.url;
      }
      await review(page,'Keep this tested lookup?', [['Name',name],['Source',source],['Checks',JSON.stringify(spec.checks)],...(feed ? [['Feed',feed.source]] : [])], 'Save lookup');
      state[slot] = spec;
    }
    return {name,source:spec.source,...first};
  }

  async function panel(page, options) {
    const id = await page.locator(options.frame)._with(id => id);
    const {node} = await page._cdp('DOM.describeNode',{objectId:id});
    const current = async tab => {
      const frames = [];
      function walk(t) { frames.push(t.frame); (t.childFrames ?? []).forEach(walk); }
      walk((await tab._cdp('Page.getFrameTree')).frameTree);
      const f = frames.find(f => f.id === node.frameId);
      return f && [f.url,f.loaderId];
    };
    if (!node.frameId) throw Error('Choose an iframe.');
    const child = new Page(page._target,page._session);
    child._frame = node.frameId;
    let before = await current(page);
    if (!before) child._session = await ask('frame',node.frameId);
    try {
      before ??= await current(child);
      if (!before?.[1] || !/^https?:/.test(before[0])) throw Error('Cannot verify this frame. Open its public page separately.');
      const origin = before[0].split('/').slice(0,3).join('/');
      await review(page,'Read this embedded page?', [['Page',page.url()],['Frame',origin]], 'Read frame');
      const check = async () => {
        const now = await current(child).catch(()=>null);
        if (JSON.stringify(now) !== JSON.stringify(before)) throw Error('The frame changed. Ask again.');
      };
      await check();
      const data = await inspect(child,{selector:'body',...options});
      await check();
      return {origin,data};
    } finally {
      if (child._session !== page._session) await ask('unframe',child._session);
    }
  }

  async function collect(page, options) {
    const {table, key, scroll, expected} = options;
    if (!key) throw Error('Choose a unique key column to collect more than one screen.');
    const rows = new Map(), gaps = [];
    let headers, stop = 'screen limit', room = 1 << 20;
    const add = ([head,...batch]) => {
      headers ??= head;
      if (!head?.includes(key) || JSON.stringify(head) !== JSON.stringify(headers)) throw Error('The key is missing or the columns changed.');
      const i = head.indexOf(key), before = rows.size, screen = new Set();
      for (const row of batch) {
        if (!row[i] || screen.has(row[i])) throw Error(`Missing or duplicate ${key} on the same screen.`);
        screen.add(row[i]);
        if (rows.has(row[i])) {
          if (JSON.stringify(row) !== JSON.stringify(rows.get(row[i]))) throw Error(`Conflicting values for ${key} ${JSON.stringify(row[i])}`);
        } else {
          if ((room -= JSON.stringify(row).length * 3) < 0) { gaps.push('Collection limit'); return false; }
          rows.set(row[i],row);
        }
      }
      return before !== rows.size;
    };
    if (options.sources) {
      const pages = await compare(page,options,options.blood);
      for (const {url,data,gap} of pages) {
        if (gap) gaps.push({url,gap}); else add(data);
      }
      stop = new Set(options.sources).size < options.sources.length ? 'repeated address' : 'end of list';
    } else {
      await review(page,'Scroll this list?', [['Page',page.url()],['List',scroll]], 'Collect rows');
      const box = page.locator(scroll), url = page.url();
      for (let i=0;i<100;i++) {
        if (page.url() !== url) { stop = 'address changed'; break; }
        if (!add(await page.locator(table)._call(grid,[],{timeout:1500}))) { stop = 'repeated screen'; break; }
        if (rows.size === expected) { stop = 'expected count'; break; }
        await box.evaluate(e => { e.scrollTop += Math.max(1,Math.floor(e.clientHeight * .8)); });
        await sleep(120);
      }
    }
    if (!headers) return {complete:false,stop,gaps};
    const result = summarize([headers,...rows.values()],options);
    gaps.push(...result.gaps ?? []);
    return {...result, collected:rows.size, stop, complete:expected === rows.size && !gaps.length && stop !== 'repeated address', gaps};
  }

  async function compare(raw, options, blood) {
    const sources = [...new Set(options.sources.map(u => /^https?:\/\/[^/]+$/.test(u) ? u+'/' : u))];
    if (!sources.length || sources.length > 20 || sources.some(u => typeof u !== 'string' || !/^https?:\/\/[^\s/@?#]+(?:\/[^\s#]*)?$/.test(u) || u.includes('\\')))
      throw Error('Give 1 to 20 public http(s) page addresses without credentials or fragments.');
    await review(raw,'Read these pages without a login?',sources.map(u => ['Source',u]),'Read pages',blood ? 'Retry a missing field once in clean Chrome.' : '');
    const end = Date.now() + 300000;
    let done = 0, room = 1 << 20;
    const read = async (url, engine) => {
      if (Date.now() >= end || room <= 0) return {url,gap:'Collection limit'};
      const page = wrap(await ask('fresh',engine,url));
      try {
        const r = await page.goto(url,{timeout:10000,waitUntil:'domcontentloaded'});
        if (!r.ok()) return {url,gap:'HTTP ' + r.status()};
        const data = options.table ? await page.locator(options.table)._call(grid,[],{timeout:1500}) : await inspect(page,{timeout:1500,...options});
        if (!await page._world(`location.href === new URL(${JSON.stringify(url)}).href`)) return {url,gap:'Address changed'};
        room -= JSON.stringify(data).length * 3;
        return room < 0 ? {url,gap:'Collection limit'} : {url,data};
      } catch(e) {
        if (await page._world(`!!document.querySelector('input[type=password]') || /access denied|too many requests|verify you are human|captcha/i.test(document.body?.innerText.slice(0,2000))`))
          return {url,gap:'Login or challenge'};
        throw e;
      } finally { await ask('dispose',page._session); }
    };
    const out = [];
    for (let i=0;i<sources.length;i+=4) {
      out.push(...await Promise.all(sources.slice(i,i+4).map(async url => {
        try { return await read(url,blood ? 'blood' : 'chrome'); }
        catch(e) {
          if (blood && /; found nothing visible\.$|gave up after .*nothing matches\.$/.test(e.message)) {
            const retry = 'Missing field in Blood. Retried in clean Chrome.';
            try { return {...await read(url,'chrome'),retry}; }
            catch(second) { return {url,retry,gap:second.message.slice(0,200)}; }
          }
          return {url,gap:e.message.slice(0,200)};
        }
        finally { console.log(`Read ${++done}/${sources.length}`); }
      })));
    }
    return out;
  }

  globalThis.__run = async (code, setup) => {
    const { target, session, state, reopen, blood, login, guard: on, task, free: open } = JSON.parse(setup);
    [guard, free, inBlood] = [on, open, blood];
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
        if (options.help) return [
          "snap({expect:{h1:'Today',output:/./},timeout:3000}) waits for all CSS texts. Add sources:[urls] for public reads with gaps and citations.",
          "snap({table:'table',key:'ID',where:{State:'Due'},sum:'Amount',columns:['ID']}) uses exact decimals; omit columns for a summary. For overlapping screens add scroll:CSS or sources:[urls],expected:N.",
          "snap({frame:'iframe',selector:'h1'}) reviews an embedded page. snap({save:'items',source:'https://host/{id}',params:{id:'a'},expect:{h1:/./}}) tests a public lookup for snap({lookup:'items',params:{id:'b'}}). Optional feed:{source,docs,fields:{h1:'title'}}.",
          "In Chrome approve({fields:{'#selector':'value'}},reason) previews and checks a form without submitting. approve(locator,reason,{file:true}) asks the user to pick a file. Use {download:true} on a direct link.",
          "signIn(name,url,{threads}) shares a login. signIn({temporary:true},url) returns a separate read page this run."
        ].join('\n');
        if (options.save || options.lookup) return lookup(raw,state,options,blood);
        if (options.frame) return panel(raw,options);
        if (options.table && (options.scroll || options.sources)) return collect(raw,{...options,blood});
        if (options.sources) return compare(raw,options,blood);
        if (options.expect) return inspect(raw,options);
        if (options.table) return summarize(await raw.locator(options.table)._call(grid), options);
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
          free = false;
          const value = await ask('secret', name, await raw._callOn(objectId, function () { return this.ownerDocument.defaultView.origin; }));
          // In one step in the field: between two, a frame of another site could take the cursor, and get what is typed.
          if (await raw._callOn(objectId, function (v) { this.focus(); this.select?.(); return this.ownerDocument.execCommand('insertText', false, v); }, [value])) return;
          if (!blood) throw Error('the field did not take the secret');
          await raw._callOn(objectId, setValue, ['?']);
          await raw._cdp('Input.insertText', { text: value });
        });
      }
    };
    const follow = async (p, label, words, more = [], point = {}) => {
      const card = { title:label, words, facts:[['Button',label],['Page',p.url()],...more], yes:label, point:{follow:true,...point} };
      if (JSON.parse(await ask('hold',JSON.stringify(card),p._target,p._session)) !== 'yes') throw Error('Request stopped.');
      await p._settle();
    };
    // For a page that saves by itself: what holds the new value is held, and the user is asked. Usually there is nothing.
    scope.saves = async (field, value, what, change) => {
      await raw._task('save:' + value);
      let label;
      try {
        await change();
        label = await raw._callOn(field, function () { const l = bl.label(this, true); this.blur?.(); return l; });
      } catch (e) {
        // What came meanwhile was shown to nobody.
        await raw._task('unsave');
        throw e;
      }
      await follow(raw, 'Save', what, [[label || 'Field', value]], { local: true, saves: true });
    };
    // Shows the user the button, and presses it if they say yes to it as it was shown.
    scope.approve = async (target, what, {download,button,file,local,follow:led} = {}) => {
      if (typeof what !== 'string' || !what.trim()) throw new Error('approve(button, "what it does, in a sentence") needs both');
      if (same(target) && target.fields) {
        if (blood) throw Error('Form review needs session({engine:"chrome"}).');
        const entries = Object.entries(target.fields).map(([css,v]) => [css,String(v)]);
        if (!entries.length || entries.length > 40) throw Error('Choose 1 to 40 fields.');
        const draft = await raw._world(`bl.draft(${JSON.stringify(entries)})`, false);
        const facts = await raw._callOn(draft, function () { return this.facts; });
        const card = { title:'Fill these fields without submitting?', words:what, facts, yes:'Fill fields' };
        if (JSON.parse(await ask('ask', JSON.stringify(card), raw._target)) !== 'yes') throw Error('Changes not applied.');
        await ask('draft',raw._target);
        await raw._callOn(draft, function () { this.apply(); });
        await sleep(100);
        await raw._callOn(draft, function () { this.verify(); });
        return 'Fields match. Not submitted. Review submission separately.';
      }
      const l = typeof target === 'string' ? raw.locator(target) : target, p = l._page, one = s => String(s).replace(/\s+/g, ' ').trim();
      if (p._session === 'guest') throw Error('The temporary window is for reading only.');
      if (file) {
        if (blood || p._session !== raw._session) throw Error('Use the current Chrome tab to attach a file.');
        const id = await l._with(id => id);
        if (JSON.parse(await ask('attach',id,what)) !== 'yes') throw Error('File not attached.');
        if (task) await follow(p,'Upload',what);
        return 'Attached the chosen file. Not submitted.';
      }
      if (download) {
        if (blood) throw Error('Downloads need session({engine:"chrome"}).');
        const id = await l._with(id => id);
        // A button leads to its file by itself. The address it goes to is caught, and he is asked about that as about a link's.
        let led = null;
        // Which of the two it is was settled before, once: a page could change it in between.
        if (task && button) {
          await p._task('lead');
          await l.click();
          for (const end = Date.now() + 2000; !led && Date.now() < end; await sleep(50)) led = await p._task('led');
          if (!led) {
            await p._task('unlead');
            throw Error('This button leads to no file. Nothing was sent.');
          }
        }
        const link = () => led ? { url: led } : p._callOn(id,function () {
          if (!this.isConnected || !this.matches('a[href]') || !/^https?:$/.test(this.protocol)) throw Error('Choose a direct download link.');
          return {page:location.href,url:this.href};
        });
        const before = await link();
        await review(p,'Download this file?', [['Page',before.page ?? p.url()],['Address',before.url]], 'Download',what);
        if (JSON.stringify(await link()) !== JSON.stringify(before)) throw Error('The download changed. Nothing was requested.');
        return JSON.parse(await ask('download',p._target,p._session,before.url));
      }
      // Following a link is a plain page load, which nothing holds. One that does something by it needs a yes before the click.
      const acting = () => p._callOn(on, function () { return bl.acts(this) ? [location.href, this.closest('a').href, bl.label(this)] : null; });
      const on = task && local ? await l._with(id => id) : null, link = on && await acting();
      if (link) {
        if (!led) throw Error('Following this link changes something. Name it as the button, so that the user is asked.');
        await review(p, `Follow "${link[2]}"?`, [['Page', link[0]], ['Address', link[1]]], link[2].slice(0, 30), what);
        if (JSON.stringify(await acting()) !== JSON.stringify(link)) throw Error('The link changed. Nothing was pressed.');
      }
      let point, pinned;
      const look = () => l._aim({}, true, async (at,id) => {
        point = at;
        pinned ??= id;
        await l._check(pinned);
        return l._find('els => bl.facts(els[0])', l._steps);
      });
      const before = await look(), frame = on => l.evaluate((e, on) => { if (on) { e.dataset.bloodline = e.style.outline; e.style.outline = '4px solid #e11'; } else { e.style.outline = e.dataset.bloodline; delete e.dataset.bloodline; } }, on);
      await frame(true);
      let picture;
      try { picture = (await p.screenshot())._index; } finally { await frame(false).catch(() => {}); }
      const facts = [['Button', before.button], ['Page', before.url], ...before.fields.map(([k, v]) => [one(k), one(v)])];
      if (task) {
        if (before.beside) facts.push(['Beside it', before.beside]);
        else if (before.duplicates) facts.push(['Same button name', String(1 + before.duplicates)]);
        for (const [name] of before.hidden) facts.push(['Hidden field', name]);
      }
      else {
        facts.push(...before.along.slice(0, 40).map(([k, v]) => [`Along.${one(k)}`, one(v)]));
        if (before.along.length > 40) facts.push(['Along', `${before.along.length - 40} more`]);
      }
      if (before.destination) facts.push(['Destination',before.destination.split(/[?#]/)[0]]);
      if (before.amounts.length) facts.push(['Amounts shown', before.amounts.join(', ')]);
      const card = { title: `Press "${before.button.slice(0, 60)}" on ${before.url.split('/')[2]}?`, words: one(what).slice(0, 400), facts, yes: before.button.slice(0, 30), picture };
      if (blood && !before.legacy) throw new Error('This step needs Chrome to hold the request. Switch with session({engine:"chrome"}), prepare the page and ask again.');
      const socket = !blood && JSON.parse(await ask('socket', p._target));
      if (task && (blood || socket)) throw Error('Cannot hold this request. Nothing was pressed.');
      const legacy = blood || (!task && before.legacy) || socket;
      if (legacy) {
        const said = JSON.parse(await ask('ask', JSON.stringify(card), p._target));
        if (said !== 'yes') throw new Error(said === 'no' ? "The user said no, so nothing was pressed. Don't try it another way." : 'Nobody answered, so nothing was pressed.');
      }
      if (JSON.stringify(await look()) !== JSON.stringify(before))
        throw Error(legacy ? 'The page changed while the user was deciding, so nothing was pressed. Check it, then ask again.' : 'The page changed. Nothing was pressed.');
      await l._check(pinned);
      if (blood) {
        await l.click({ [approved]: JSON.stringify(before) });
        console.log('Outcome unknown. Check the page before repeating this step.');
      }
      else {
        if (task && local) {
          point.local = true;
          if (!link && before.link) point.link = before.destination.split('#')[0];
        }
        const said = JSON.parse(await ask('hold', JSON.stringify({ ...card, point, legacy }), p._target, p._session));
        if (said === 'yes') {
          // First what the page does next by itself: held, it would never settle.
          if (task && await p._task('follow') === 'true') await follow(p,'Send another request',what);
          await p._settle();
          await ask('settled');
        }
        if (said !== 'yes') throw new Error(said === 'no' ? "The user said no. The request was dropped, and this page stays offline until you open another. Don't try it another way." : 'The request was dropped.');
      }
      return 'approved and pressed';
    };
    scope.takeOver = async why => {
      if (JSON.parse(await ask('takeOver', String(why ?? '').replace(/\s+/g,' ').slice(0,400))) !== 'yes') throw new Error('The user did not hand the page back.');
      return 'handed back';
    };
    // Has the user sign in, in a window of their own, and signs this session in with that.
    scope.signIn = async (name = login, url = raw.url(), {threads=[]} = {}) => {
      if (!name) throw new Error('signIn("name", address) needs a name to save the login under');
      if (!/^https?:/.test(url)) throw new Error('signIn needs the address of the site: open it first, or pass it');
      if (name?.temporary) {
        if (JSON.parse(await ask('guest',url)) !== 'yes') throw Error('No temporary sign-in.');
        const tab = wrap(await ask('guestTab'));
        // The user may answer before their window has shown its first page.
        await tab.waitForFunction("location.href !== 'about:blank' && document.readyState !== 'loading'");
        return strict(tab,'page');
      }
      if (JSON.parse(await ask('signIn', name, url, JSON.stringify(threads))) !== 'yes') throw new Error('The user did not sign in.');
      await ask('signedIn', name);
      guard = true;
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
      if (/^(window|document|fetch|location|localStorage|navigator)\b.* is not defined$/.test(result.error)) result.error += '. This code runs beside the page: use page.evaluate(() => …) for what is in it.';
      const line = /<input>:(\d+)/.exec(e?.stack ?? '')?.[1];
      if (line) result.error += `\n(line ${Math.max(1, line - 2)} of the code)`;
    }
    const pictures = [], seek = (v, deep = 0) => v instanceof Picture ? pictures.push(v) : deep < 5 && (Array.isArray(v) || same(v)) && Object.values(v).forEach(x => seek(x, deep + 1));
    seek(out);
    result.images = pictures.map(p => p._index);
    if (out !== undefined && [out].flat().some(v => !(v instanceof Picture))) result.text = out instanceof Page ? '' : out instanceof Locator ? `(${out._label})` : show(out);
    try { result.state = JSON.parse(JSON.stringify(state)); } catch { result.lost = true; }
    if (login) result.out = /\/(log|sign)[-_]?in\b|\/sso\b/i.test(__url(raw._target).split('?')[0]) || await Promise.race([raw._world("bl.find([{ css: 'input[type=password]:not([autocomplete=new-password])' }]).filter(bl.visible).length === 1").catch(() => false), sleep(1000).then(() => false)]);
    result.at = { url: __url(raw._target), title: await Promise.race([raw.title().catch(() => ''), sleep(1000).then(() => '')]) };
    return JSON.stringify(result);
  };
})();
