(() => {
  if (globalThis.__blLasso) {
    globalThis.__blLasso.start();
    return;
  }
  const UI = globalThis.__blUI;
  if (!UI) return;

  const SLOT = 'lasso-overlay';
  const SLOT_CARD = 'lasso-card';

  UI.addSheet(`
.bl-lasso-cv {
  position: fixed;
  inset: 0;
  width: 100vw;
  height: 100vh;
  pointer-events: auto;
  cursor: crosshair;
}
.bl-lasso-hint {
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

  function pointInPolygon(x, y, poly) {
    let inside = false;
    for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
      const xi = poly[i].x, yi = poly[i].y;
      const xj = poly[j].x, yj = poly[j].y;
      const intersect = ((yi > y) !== (yj > y)) && (x < ((xj - xi) * (y - yi)) / ((yj - yi) || 1e-9) + xi);
      if (intersect) inside = !inside;
    }
    return inside;
  }

  function isVisible(el) {
    if (!el || el.nodeType !== 1) return false;
    if (el.hidden || el.getAttribute('aria-hidden') === 'true') return false;
    const tag = el.tagName;
    if (tag === 'SCRIPT' || tag === 'STYLE' || tag === 'NOSCRIPT' || tag === 'TEMPLATE') return false;
    const cs = getComputedStyle(el);
    if (cs.display === 'none' || cs.visibility === 'hidden' || parseFloat(cs.opacity) === 0 || parseFloat(cs.fontSize) === 0) {
      return false;
    }
    return true;
  }

  function collectHitDom(poly, bbox) {
    const hits = [];
    const texts = [];
    const seenText = new Set();
    const candidates = document.body ? document.body.querySelectorAll('*') : [];

    for (const el of candidates) {
      if (!isVisible(el)) continue;
      const r = el.getBoundingClientRect();
      if (r.width <= 0 || r.height <= 0) continue;
      // Fast bbox reject
      if (r.right < bbox.x || r.left > bbox.x + bbox.width || r.bottom < bbox.y || r.top > bbox.y + bbox.height) continue;
      // Check center or any corner inside polygon (or polygon point inside element rect)
      const cx = r.left + r.width / 2;
      const cy = r.top + r.height / 2;
      const hit =
        pointInPolygon(cx, cy, poly) ||
        pointInPolygon(r.left + 2, r.top + 2, poly) ||
        pointInPolygon(r.right - 2, r.bottom - 2, poly);
      if (!hit) continue;

      // Leaf-ish text nodes directly on this element
      let ownText = '';
      for (const ch of el.childNodes) {
        if (ch.nodeType === 3) ownText += ch.nodeValue || '';
      }
      ownText = ownText.replace(/[\u200B-\u200F\u202A-\u202E\u2060-\u206F\uFEFF]/g, '').replace(/\s+/g, ' ').trim();
      if (ownText && !seenText.has(ownText)) {
        seenText.add(ownText);
        texts.push(ownText);
      }
      if (ownText || el.tagName === 'IMG' || el.tagName === 'BUTTON' || el.tagName === 'A' || el.tagName === 'INPUT') {
        hits.push({
          tag: el.tagName.toLowerCase(),
          id: el.id || '',
          text: ownText.slice(0, 120),
        });
      }
      if (hits.length >= 40) break;
    }
    return { elements: hits, text: texts.join('\n').slice(0, 4000) };
  }

  const stop = () => {
    active = false;
    UI.unmount(SLOT);
    UI.unmount(SLOT_CARD);
    document.removeEventListener('keydown', onKey, true);
  };

  const onKey = (e) => {
    if (!e.isTrusted) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      stop();
    }
  };

  function openLassoCard(bbox, hitData, captureRes) {
    const card = UI.el('div', { class: 'bl-card', role: 'dialog', 'aria-label': 'Lasso selection' });
    const head = UI.el('div', { class: 'bl-row bl-between' });
    head.appendChild(UI.el('span', { class: 'bl-title' }, 'Lasso selection'));
    head.appendChild(UI.el('button', {
      class: 'bl-btn bl-btn-muted',
      type: 'button',
      'aria-label': 'Close',
      on: { click: () => stop() },
    }, '×'));
    card.appendChild(head);

    const summary = `${hitData.elements.length} elements · ${bbox.width}×${bbox.height}px${captureRes.blob ? ' · image ready' : ''}`;
    card.appendChild(UI.el('div', { class: 'bl-meta' }, summary));

    const input = UI.el('input', {
      class: 'bl-input',
      type: 'text',
      placeholder: 'Ask about this region or run a $ skill…',
      'aria-label': 'Prompt',
    });

    const submit = async () => {
      const prompt = input.value.trim() || 'Explain what is shown in this captured region.';
      stop();
      const res = await sendMsg({
        type: 'page.lasso.submit',
        prompt,
        text: hitData.text,
        elements: hitData.elements,
        blob: captureRes.blob || null,
        rect: bbox,
        url: location.href,
        title: document.title,
        at: Math.floor(Date.now() / 1000),
      });
      if (res && res.ok) UI.toast('Sent lasso capture to task');
      else UI.toast((res && res.error) || 'Could not send lasso capture');
    };

    input.addEventListener('keydown', (e) => {
      if (!e.isTrusted) return;
      if (e.key === 'Enter') { e.preventDefault(); submit(); }
      else if (e.key === 'Escape') { e.preventDefault(); stop(); }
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
    const pos = UI.placeAvoiding(cr.width || 320, cr.height || 120, [{
      left: bbox.x, top: bbox.y, right: bbox.x + bbox.width, bottom: bbox.y + bbox.height, width: bbox.width, height: bbox.height,
    }]);
    card.style.left = `${pos.left}px`;
    card.style.top = `${pos.top}px`;
    input.focus();
  }

  function start() {
    if (active) {
      stop();
      return;
    }
    if (UI.clearToast) UI.clearToast();
    active = true;

    const wrap = UI.el('div');
    const cv = UI.el('canvas', { class: 'bl-lasso-cv' });
    const dpr = window.devicePixelRatio || 1;
    cv.width = Math.round(window.innerWidth * dpr);
    cv.height = Math.round(window.innerHeight * dpr);
    const ctx = cv.getContext('2d');
    ctx.scale(dpr, dpr);

    const hint = UI.el('div', { class: 'bl-lasso-hint' });
    hint.appendChild(UI.el('span', null, 'Draw a loop around anything'));
    hint.appendChild(UI.el('button', {
      class: 'bl-btn bl-btn-muted',
      type: 'button',
      on: { click: () => stop() },
    }, 'Esc'));

    wrap.appendChild(cv);
    wrap.appendChild(hint);

    let drawing = false;
    let pts = [];

    const draw = () => {
      ctx.clearRect(0, 0, window.innerWidth, window.innerHeight);
      if (pts.length < 2) return;
      ctx.beginPath();
      ctx.moveTo(pts[0].x, pts[0].y);
      for (let i = 1; i < pts.length; i++) ctx.lineTo(pts[i].x, pts[i].y);
      ctx.closePath();
      ctx.fillStyle = 'rgba(37, 99, 235, 0.10)';
      ctx.fill();
      ctx.strokeStyle = '#2563eb';
      ctx.lineWidth = 1.75;
      ctx.stroke();
    };

    cv.addEventListener('pointerdown', (e) => {
      if (!e.isTrusted || e.button !== 0) return;
      drawing = true;
      pts = [{ x: e.clientX, y: e.clientY }];
      cv.setPointerCapture(e.pointerId);
    });

    cv.addEventListener('pointermove', (e) => {
      if (!drawing) return;
      const last = pts[pts.length - 1];
      if (Math.hypot(e.clientX - last.x, e.clientY - last.y) >= 3) {
        pts.push({ x: e.clientX, y: e.clientY });
        draw();
      }
    });

    cv.addEventListener('pointerup', async (e) => {
      if (!drawing || !e.isTrusted) return;
      drawing = false;
      if (pts.length < 3) {
        stop();
        return;
      }
      let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
      for (const p of pts) {
        if (p.x < minX) minX = p.x;
        if (p.y < minY) minY = p.y;
        if (p.x > maxX) maxX = p.x;
        if (p.y > maxY) maxY = p.y;
      }
      const bbox = {
        x: Math.max(0, Math.floor(minX)),
        y: Math.max(0, Math.floor(minY)),
        width: Math.max(8, Math.ceil(maxX - minX)),
        height: Math.max(8, Math.ceil(maxY - minY)),
      };
      // Hide canvas overlay so hit-test and screenshot see the clean page
      UI.unmount(SLOT);
      const hitData = collectHitDom(pts, bbox);
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      const captureRes = await sendMsg({
        type: 'page.lasso.capture',
        rect: bbox,
        dpr,
      });
      openLassoCard(bbox, hitData, captureRes);
    });

    UI.mount(SLOT, wrap);
    document.addEventListener('keydown', onKey, true);
  }

  globalThis.__blLasso = { start, stop, collectHitDom };
  start();
})();
