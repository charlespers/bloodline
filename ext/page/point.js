(() => {
  if (globalThis.__blPoint) {
    globalThis.__blPoint.start();
    return;
  }
  const UI = globalThis.__blUI;
  if (!UI) return;

  const SLOT_BOX = 'point-box';
  const SLOT_CARD = 'point-card';

  UI.addSheet(`
.bl-pt-box {
  position: fixed;
  pointer-events: none;
  border: 1.5px solid #2563eb;
  background: rgba(37, 99, 235, 0.08);
  border-radius: 2px;
  transition: none;
}
.bl-pt-tag {
  position: fixed;
  pointer-events: none;
  background: var(--bl-accent);
  color: var(--bl-accent-fg);
  font-size: 11px;
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  padding: 2px 6px;
  border-radius: 3px;
  white-space: nowrap;
  max-width: 320px;
  overflow: hidden;
  text-overflow: ellipsis;
}
.bl-pt-banner {
  position: fixed;
  top: 10px;
  left: 50%;
  transform: translateX(-50%);
  pointer-events: auto;
  background: var(--bl-bg);
  color: var(--bl-fg);
  border: 1px solid var(--bl-border);
  border-radius: 4px;
  box-shadow: var(--bl-shadow);
  padding: 5px 10px;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
}
`);

  let active = false;
  let locked = false;
  let hovered = null;
  let boxEl = null;
  let tagEl = null;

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

  const buildSelector = (el) => {
    if (!el || el.nodeType !== 1) return '';
    if (el.id && document.querySelectorAll('#' + CSS.escape(el.id)).length === 1) {
      return '#' + CSS.escape(el.id);
    }
    const parts = [];
    let cur = el;
    while (cur && cur.nodeType === 1 && cur !== document.documentElement) {
      let part = cur.tagName.toLowerCase();
      if (cur.id) {
        part = '#' + CSS.escape(cur.id);
        parts.unshift(part);
        break;
      }
      const parent = cur.parentElement;
      if (parent) {
        const sibs = Array.from(parent.children).filter((c) => c.tagName === cur.tagName);
        if (sibs.length > 1) {
          part += `:nth-of-type(${sibs.indexOf(cur) + 1})`;
        }
      }
      parts.unshift(part);
      cur = parent;
    }
    return parts.join(' > ');
  };

  const describeElement = (el) => {
    const r = el.getBoundingClientRect();
    const role = el.getAttribute('role') || '';
    const label = el.getAttribute('aria-label') || el.getAttribute('alt') || el.getAttribute('placeholder') || '';
    const text = (el.innerText || el.textContent || '')
      .replace(/[\u200B-\u200F\u202A-\u202E\u2060-\u206F\uFEFF]/g, '')
      .replace(/\s+/g, ' ')
      .trim()
      .slice(0, 240);
    return {
      tag: el.tagName.toLowerCase(),
      id: el.id || '',
      classes: typeof el.className === 'string' ? el.className.trim().split(/\s+/).filter(Boolean).slice(0, 6) : [],
      role,
      label: label.slice(0, 120),
      text,
      selector: buildSelector(el),
      rect: { x: Math.round(r.left), y: Math.round(r.top), width: Math.round(r.width), height: Math.round(r.height) },
      dpr: window.devicePixelRatio || 1,
    };
  };

  const shortLabel = (el) => {
    let s = el.tagName.toLowerCase();
    if (el.id) s += `#${el.id}`;
    else if (typeof el.className === 'string' && el.className.trim()) {
      s += '.' + el.className.trim().split(/\s+/).slice(0, 2).join('.');
    }
    return s;
  };

  const updateHighlight = (el) => {
    if (!el || !boxEl || !tagEl) return;
    const r = el.getBoundingClientRect();
    boxEl.style.left = `${r.left}px`;
    boxEl.style.top = `${r.top}px`;
    boxEl.style.width = `${Math.max(2, r.width)}px`;
    boxEl.style.height = `${Math.max(2, r.height)}px`;
    tagEl.textContent = shortLabel(el);
    tagEl.style.left = `${Math.max(4, r.left)}px`;
    tagEl.style.top = `${Math.max(4, r.top - 22)}px`;
  };

  const stop = () => {
    active = false;
    locked = false;
    hovered = null;
    boxEl = null;
    tagEl = null;
    UI.unmount(SLOT_BOX);
    UI.unmount(SLOT_CARD);
    document.removeEventListener('pointermove', onMove, true);
    document.removeEventListener('click', onClick, true);
    document.removeEventListener('keydown', onKey, true);
  };

  const openRemarkCard = (el) => {
    locked = true;
    const info = describeElement(el);
    const card = UI.el('div', { class: 'bl-card', role: 'dialog', 'aria-label': 'Point at element' });

    const head = UI.el('div', { class: 'bl-row bl-between' });
    head.appendChild(UI.el('span', { class: 'bl-title' }, 'Point at element'));
    head.appendChild(UI.el('button', {
      class: 'bl-btn bl-btn-muted',
      type: 'button',
      'aria-label': 'Cancel',
      on: { click: () => stop() },
    }, '×'));
    card.appendChild(head);

    const summary = info.text ? `${shortLabel(el)} — "${info.text.slice(0, 50)}"` : shortLabel(el);
    card.appendChild(UI.el('div', { class: 'bl-meta' }, summary));

    const input = UI.el('input', {
      class: 'bl-input',
      type: 'text',
      placeholder: 'What is wrong here?',
      'aria-label': 'Remark',
    });

    const submit = async () => {
      const remark = input.value.trim();
      if (!remark) {
        input.focus();
        return;
      }
      // Hide UI cleanly before taking the screenshot
      stop();
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      const res = await sendMsg({
        type: 'page.point.submit',
        remark,
        element: info,
        url: location.href,
        title: document.title,
        at: Math.floor(Date.now() / 1000),
      });
      if (res && res.ok) {
        const target = res.owner ? (res.owner.branch || res.owner.agent || `port ${res.owner.port}`) : 'new task';
        UI.toast(`Sent to ${target}`);
      } else {
        UI.toast((res && res.error) || 'Could not send remark');
      }
    };

    input.addEventListener('keydown', (e) => {
      if (!e.isTrusted) return;
      if (e.key === 'Enter') {
        e.preventDefault();
        submit();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        stop();
      }
    });
    card.appendChild(input);

    const actions = UI.el('div', { class: 'bl-row bl-between' });
    actions.appendChild(UI.el('button', {
      class: 'bl-btn bl-btn-muted',
      type: 'button',
      on: { click: () => stop() },
    }, 'Cancel'));
    actions.appendChild(UI.el('button', {
      class: 'bl-btn bl-btn-primary',
      type: 'button',
      on: { click: () => submit() },
    }, 'Send'));
    card.appendChild(actions);

    UI.mount(SLOT_CARD, card);
    const cr = card.getBoundingClientRect();
    const targetRect = el.getBoundingClientRect();
    const pos = UI.placeAvoiding(cr.width || 320, cr.height || 120, [targetRect]);
    card.style.left = `${pos.left}px`;
    card.style.top = `${pos.top}px`;
    input.focus();
  };

  const onMove = (e) => {
    if (!active || locked) return;
    const el = document.elementFromPoint(e.clientX, e.clientY);
    if (!el || el === document.documentElement || el === document.body) return;
    hovered = el;
    updateHighlight(el);
  };

  const onClick = (e) => {
    if (!active || locked || !e.isTrusted) return;
    const bannerRect = UI.getHostRect(SLOT_BOX);
    // Allow Cancel button inside banner to work
    const el = document.elementFromPoint(e.clientX, e.clientY);
    if (!el || el === document.documentElement || el === document.body) return;
    if (bannerRect && e.target === document.documentElement) return;
    e.preventDefault();
    e.stopPropagation();
    hovered = el;
    updateHighlight(el);
    openRemarkCard(el);
  };

  const onKey = (e) => {
    if (!active || !e.isTrusted) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      stop();
    }
  };

  const start = () => {
    if (active) {
      stop();
      return;
    }
    active = true;
    locked = false;
    const wrap = UI.el('div');
    boxEl = UI.el('div', { class: 'bl-pt-box' });
    tagEl = UI.el('div', { class: 'bl-pt-tag' }, 'Click an element');
    const banner = UI.el('div', { class: 'bl-pt-banner' });
    banner.appendChild(UI.el('span', null, 'Point at an element to comment'));
    banner.appendChild(UI.el('button', {
      class: 'bl-btn bl-btn-muted',
      type: 'button',
      on: { click: () => stop() },
    }, 'Esc'));
    wrap.appendChild(boxEl);
    wrap.appendChild(tagEl);
    wrap.appendChild(banner);
    UI.mount(SLOT_BOX, wrap);
    document.addEventListener('pointermove', onMove, true);
    document.addEventListener('click', onClick, true);
    document.addEventListener('keydown', onKey, true);
  };

  globalThis.__blPoint = { start, stop };
  start();
})();
