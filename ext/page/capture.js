(() => {
  if (globalThis.__blCapture) return;
  const UI = globalThis.__blUI;

  const SLOT = 'capture-region';

  if (UI) {
    UI.addSheet(`
.bl-cap-mask {
  position: fixed;
  inset: 0;
  pointer-events: auto;
  cursor: crosshair;
  background: rgba(0, 0, 0, 0.18);
}
.bl-cap-rect {
  position: fixed;
  pointer-events: none;
  border: 1.5px solid #2563eb;
  background: rgba(37, 99, 235, 0.08);
  box-shadow: 0 0 0 9999px rgba(0, 0, 0, 0.22);
}
.bl-cap-size {
  position: fixed;
  pointer-events: none;
  background: var(--bl-accent);
  color: var(--bl-accent-fg);
  font-size: 11px;
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  padding: 2px 6px;
  border-radius: 3px;
}
`);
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

  // ---- Interactive region selection ----
  function startRegion() {
    if (!UI) return;
    let dragging = false;
    let x0 = 0, y0 = 0;

    const mask = UI.el('div', { class: 'bl-cap-mask' });
    const box = UI.el('div', { class: 'bl-cap-rect' });
    box.style.display = 'none';
    const badge = UI.el('div', { class: 'bl-cap-size' }, 'Drag to capture · Esc to cancel');
    badge.style.left = '14px';
    badge.style.top = '14px';

    const wrap = UI.el('div');
    wrap.appendChild(mask);
    wrap.appendChild(box);
    wrap.appendChild(badge);

    const cleanup = () => {
      UI.unmount(SLOT);
      document.removeEventListener('keydown', onKey, true);
    };

    const onKey = (e) => {
      if (!e.isTrusted) return;
      if (e.key === 'Escape') {
        e.preventDefault();
        cleanup();
      }
    };

    mask.addEventListener('pointerdown', (e) => {
      if (!e.isTrusted || e.button !== 0) return;
      dragging = true;
      x0 = e.clientX;
      y0 = e.clientY;
      box.style.display = 'block';
      box.style.left = `${x0}px`;
      box.style.top = `${y0}px`;
      box.style.width = '0px';
      box.style.height = '0px';
      mask.style.background = 'transparent';
      mask.setPointerCapture(e.pointerId);
    });

    mask.addEventListener('pointermove', (e) => {
      if (!dragging) return;
      const x = Math.min(x0, e.clientX);
      const y = Math.min(y0, e.clientY);
      const w = Math.abs(e.clientX - x0);
      const h = Math.abs(e.clientY - y0);
      box.style.left = `${x}px`;
      box.style.top = `${y}px`;
      box.style.width = `${w}px`;
      box.style.height = `${h}px`;
      badge.textContent = `${Math.round(w)} × ${Math.round(h)}`;
      badge.style.left = `${Math.max(6, x)}px`;
      badge.style.top = `${Math.max(6, y - 24)}px`;
    });

    mask.addEventListener('pointerup', async (e) => {
      if (!dragging || !e.isTrusted) return;
      dragging = false;
      const rect = {
        x: Math.round(Math.min(x0, e.clientX)),
        y: Math.round(Math.min(y0, e.clientY)),
        width: Math.round(Math.abs(e.clientX - x0)),
        height: Math.round(Math.abs(e.clientY - y0)),
      };
      cleanup();
      if (rect.width < 4 || rect.height < 4) return;
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      const res = await sendMsg({
        type: 'page.capture.regionDone',
        rect,
        dpr: window.devicePixelRatio || 1,
        url: location.href,
        title: document.title,
      });
      if (res && res.ok) UI.toast(`Captured region (${res.width}×${res.height})`);
      else UI.toast((res && res.error) || 'Region capture failed');
    });

    UI.mount(SLOT, wrap);
    document.addEventListener('keydown', onKey, true);
  }

  // ---- Full-page scroll coordinator (sticky headers, lazy images, inner scroll, 30,000+ px) ----
  let session = null;

  function findScrollContainer() {
    const docEl = document.scrollingElement || document.documentElement;
    if (docEl.scrollHeight > window.innerHeight + 40) {
      return { el: docEl, isWindow: true, rect: { x: 0, y: 0, width: window.innerWidth, height: window.innerHeight } };
    }
    const vpArea = window.innerWidth * window.innerHeight;
    let best = null;
    let bestScore = 0;
    for (const el of document.querySelectorAll('*')) {
      if (el === docEl || el === document.body) continue;
      if (el.scrollHeight <= el.clientHeight + 40) continue;
      const cs = getComputedStyle(el);
      if (cs.overflowY !== 'auto' && cs.overflowY !== 'scroll') continue;
      const r = el.getBoundingClientRect();
      if (r.width < 120 || r.height < 120) continue;
      const area = r.width * r.height;
      if (area < vpArea * 0.25) continue;
      const score = el.scrollHeight * (area / vpArea);
      if (score > bestScore) {
        bestScore = score;
        best = { el, isWindow: false, rect: { x: Math.round(r.left), y: Math.round(r.top), width: Math.round(r.width), height: Math.round(r.height) } };
      }
    }
    return best || { el: docEl, isWindow: true, rect: { x: 0, y: 0, width: window.innerWidth, height: window.innerHeight } };
  }

  function findStickyFixed(scrollEl) {
    const list = [];
    for (const el of document.querySelectorAll('*')) {
      if (el === scrollEl || el.contains(scrollEl)) continue;
      const cs = getComputedStyle(el);
      if (cs.position === 'fixed' || cs.position === 'sticky') {
        if (cs.visibility === 'hidden' || cs.display === 'none') continue;
        list.push({
          el,
          prevVis: el.style.getPropertyValue('visibility'),
          prevPrio: el.style.getPropertyPriority('visibility'),
        });
      }
    }
    return list;
  }

  function setStickyHidden(list, hidden) {
    for (const item of list) {
      if (hidden) {
        item.el.style.setProperty('visibility', 'hidden', 'important');
      } else if (item.prevVis) {
        item.el.style.setProperty('visibility', item.prevVis, item.prevPrio);
      } else {
        item.el.style.removeProperty('visibility');
      }
    }
  }

  async function waitVisibleLazyImages(maxMs = 240) {
    const imgs = [];
    const vh = window.innerHeight;
    for (const img of document.querySelectorAll('img')) {
      const r = img.getBoundingClientRect();
      if (r.bottom < -100 || r.top > vh + 100) continue;
      if (img.loading === 'lazy') {
        try { img.loading = 'eager'; } catch {}
      }
      if (!img.complete) imgs.push(img);
    }
    if (imgs.length === 0) return 0;
    const deadline = new Promise((r) => setTimeout(r, maxMs));
    await Promise.race([
      Promise.all(imgs.map((img) => img.decode().catch(() => {}))),
      deadline,
    ]);
    return imgs.length;
  }

  function prepareFullPage() {
    if (session) finishFullPage();
    if (UI && UI.clearToast) UI.clearToast();
    const sc = findScrollContainer();
    const origScrollTop = sc.isWindow ? window.scrollY : sc.el.scrollTop;
    const origScrollLeft = sc.isWindow ? window.scrollX : sc.el.scrollLeft;
    const sticky = findStickyFixed(sc.el);

    // Disable smooth scrolling during capture
    const prevScrollBehavior = document.documentElement.style.getPropertyValue('scroll-behavior');
    const prevScrollPrio = document.documentElement.style.getPropertyPriority('scroll-behavior');
    document.documentElement.style.setProperty('scroll-behavior', 'auto', 'important');

    session = { sc, origScrollTop, origScrollLeft, sticky, prevScrollBehavior, prevScrollPrio };

    const viewH = sc.isWindow ? window.innerHeight : sc.el.clientHeight;
    const viewW = sc.isWindow ? window.innerWidth : sc.el.clientWidth;
    const totalH = Math.max(viewH, sc.el.scrollHeight);

    return {
      isWindow: sc.isWindow,
      rect: sc.rect,
      viewW,
      viewH,
      totalH,
      dpr: window.devicePixelRatio || 1,
      stickyCount: sticky.length,
    };
  }

  async function scrollToStep(y, hideSticky) {
    if (!session) throw new Error('No capture session');
    const { sc, sticky } = session;
    setStickyHidden(sticky, !!hideSticky);
    if (sc.isWindow) window.scrollTo(0, y);
    else sc.el.scrollTop = y;
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    await waitVisibleLazyImages(240);
    const actualY = sc.isWindow ? window.scrollY : sc.el.scrollTop;
    const totalH = sc.el.scrollHeight;
    const viewH = sc.isWindow ? window.innerHeight : sc.el.clientHeight;
    return { actualY, totalH, viewH };
  }

  function finishFullPage() {
    if (!session) return { ok: true };
    const { sc, origScrollTop, origScrollLeft, sticky, prevScrollBehavior, prevScrollPrio } = session;
    session = null;
    setStickyHidden(sticky, false);
    if (sc.isWindow) window.scrollTo(origScrollLeft, origScrollTop);
    else {
      sc.el.scrollLeft = origScrollLeft;
      sc.el.scrollTop = origScrollTop;
    }
    if (prevScrollBehavior) {
      document.documentElement.style.setProperty('scroll-behavior', prevScrollBehavior, prevScrollPrio);
    } else {
      document.documentElement.style.removeProperty('scroll-behavior');
    }
    return { ok: true };
  }

  globalThis.__blCapture = {
    startRegion,
    prepareFullPage,
    scrollToStep,
    finishFullPage,
  };
})();
