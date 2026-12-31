(() => {
  if (globalThis.__blUI) return;

  const BASE_CSS = `
:host {
  all: initial !important;
  position: fixed !important;
  top: 0 !important;
  left: 0 !important;
  width: 0 !important;
  height: 0 !important;
  overflow: visible !important;
  z-index: 2147483647 !important;
  pointer-events: none !important;
  display: block !important;
  visibility: visible !important;
  opacity: 1 !important;
  direction: ltr !important;
  writing-mode: horizontal-tb !important;
  font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif !important;
  font-size: 13px !important;
  line-height: 1.35 !important;
  -webkit-font-smoothing: antialiased !important;
}

.bl-layer {
  --bl-bg: #fcfcfb;
  --bl-bg-elev: #ffffff;
  --bl-fg: #202124;
  --bl-muted: #52525b;
  --bl-border: #d4d4d8;
  --bl-hover: #ebebea;
  --bl-accent: #2459b3;
  --bl-accent-fg: #fafafa;
  --bl-danger: #b3261e;
  --bl-shadow: 0 4px 16px rgba(0, 0, 0, 0.12), 0 1px 3px rgba(0, 0, 0, 0.08);
  color: var(--bl-fg);
  font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
  font-size: 12.5px;
  line-height: 1.35;
  direction: ltr;
  text-align: left;
  box-sizing: border-box;
}

@media (prefers-color-scheme: dark) {
  .bl-layer {
    --bl-bg: #17181b;
    --bl-bg-elev: #242428;
    --bl-fg: #dcdee2;
    --bl-muted: #a1a1aa;
    --bl-border: #38383f;
    --bl-hover: #2c2c32;
    --bl-accent: #86aef5;
    --bl-accent-fg: #18181b;
    --bl-danger: #f28b82;
    --bl-shadow: 0 6px 20px rgba(0, 0, 0, 0.45), 0 1px 3px rgba(0, 0, 0, 0.35);
  }
}

.bl-layer *, .bl-layer *::before, .bl-layer *::after {
  box-sizing: border-box;
  margin: 0;
  padding: 0;
  font: inherit;
  color: inherit;
}

.bl-bar {
  position: fixed;
  pointer-events: auto;
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 3px;
  background: var(--bl-bg);
  color: var(--bl-fg);
  border: 1px solid var(--bl-border);
  box-shadow: var(--bl-shadow);
  user-select: none;
  white-space: nowrap;
  max-width: calc(100vw - 16px);
}

.bl-btn {
  appearance: none;
  border: none;
  background: transparent;
  color: var(--bl-fg);
  padding: 4px 8px;
  cursor: pointer;
  font-size: 12px;
  font-weight: 500;
  line-height: 1.25;
  white-space: nowrap;
}

.bl-btn:hover, .bl-btn:focus-visible {
  background: var(--bl-hover);
  outline: none;
}

.bl-btn:focus-visible {
  box-shadow: inset 0 0 0 1.5px var(--bl-accent);
}

.bl-btn-primary {
  background: var(--bl-fg);
  color: var(--bl-bg);
}

.bl-btn-primary:hover, .bl-btn-primary:focus-visible {
  background: var(--bl-fg);
  opacity: 0.9;
}

.bl-btn-muted {
  color: var(--bl-muted);
}

.bl-sep {
  width: 1px;
  height: 14px;
  background: var(--bl-border);
  margin: 0 2px;
  flex-shrink: 0;
}

.bl-hint {
  position: fixed;
  top: 10px;
  left: 50%;
  transform: translateX(-50%);
  pointer-events: auto;
  background: var(--bl-bg);
  color: var(--bl-fg);
  border: 1px solid var(--bl-border);
  box-shadow: var(--bl-shadow);
  padding: 5px 10px;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
}

.bl-card {
  position: fixed;
  pointer-events: auto;
  background: var(--bl-bg);
  color: var(--bl-fg);
  border: 1px solid var(--bl-border);
  box-shadow: var(--bl-shadow);
  padding: 10px;
  width: 320px;
  max-width: calc(100vw - 16px);
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.bl-row {
  display: flex;
  align-items: center;
  gap: 6px;
}

.bl-between {
  justify-content: space-between;
}

.bl-title {
  font-size: 12px;
  font-weight: 600;
  color: var(--bl-fg);
}

.bl-meta {
  font-size: 11px;
  color: var(--bl-muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.bl-input, .bl-select {
  width: 100%;
  background: var(--bl-bg-elev);
  color: var(--bl-fg);
  border: 1px solid var(--bl-border);
  padding: 5px 7px;
  font-size: 12px;
  line-height: 1.35;
  outline: none;
}

.bl-input:focus, .bl-select:focus {
  border-color: var(--bl-accent);
}

.bl-toast {
  position: fixed;
  right: 14px;
  bottom: 14px;
  pointer-events: auto;
  background: var(--bl-bg);
  color: var(--bl-fg);
  border: 1px solid var(--bl-border);
  box-shadow: var(--bl-shadow);
  padding: 7px 11px;
  font-size: 12px;
  max-width: 340px;
}
`;

  const HOST_PROPS = [
    ['all', 'initial'],
    ['position', 'fixed'],
    ['top', '0px'],
    ['left', '0px'],
    ['width', '0px'],
    ['height', '0px'],
    ['overflow', 'visible'],
    ['z-index', '2147483647'],
    ['pointer-events', 'none'],
    ['display', 'block'],
    ['visibility', 'visible'],
    ['opacity', '1'],
    ['direction', 'ltr'],
    ['writing-mode', 'horizontal-tb'],
    ['transform', 'none'],
    ['filter', 'none'],
    ['clip-path', 'none'],
    ['contain', 'none'],
  ];

  let host = null;
  let shadow = null;
  let layer = null;
  let baseSheet = null;
  const extraSheets = [];
  const slots = new Map();
  let toastTimer = 0;
  let toastEl = null;

  const applyThemeVars = (vars) => {
    if (!layer || !vars) return;
    for (const [k, v] of Object.entries(vars)) {
      if (k.startsWith('--bl-') && typeof v === 'string') {
        layer.style.setProperty(k, v);
      }
    }
  };

  const ensureHost = () => {
    if (host && host.isConnected) return layer;
    host = document.createElement('div');
    for (const [k, v] of HOST_PROPS) {
      host.style.setProperty(k, v, 'important');
    }
    shadow = host.attachShadow({ mode: 'closed' });
    if (!baseSheet) {
      baseSheet = new CSSStyleSheet();
      baseSheet.replaceSync(BASE_CSS);
    }
    shadow.adoptedStyleSheets = [baseSheet, ...extraSheets];
    layer = document.createElement('div');
    layer.className = 'bl-layer';
    shadow.appendChild(layer);
    (document.documentElement || document.body).appendChild(host);
    try {
      chrome.storage.local.get('bl_theme', (res) => {
        if (res && res.bl_theme) applyThemeVars(res.bl_theme);
      });
    } catch {
      // ignore
    }
    return layer;
  };

  const maybeCleanup = () => {
    if (slots.size === 0 && !toastEl && host) {
      host.remove();
      host = null;
      shadow = null;
      layer = null;
    }
  };

  const addSheet = (cssText) => {
    const s = new CSSStyleSheet();
    s.replaceSync(cssText);
    extraSheets.push(s);
    if (shadow) shadow.adoptedStyleSheets = [baseSheet, ...extraSheets];
    return s;
  };

  const mount = (name, el) => {
    const root = ensureHost();
    const prev = slots.get(name);
    if (prev && prev.parentNode) prev.remove();
    slots.set(name, el);
    root.appendChild(el);
    return el;
  };

  const unmount = (name) => {
    const prev = slots.get(name);
    if (prev && prev.parentNode) prev.remove();
    slots.delete(name);
    maybeCleanup();
  };

  const has = (name) => slots.has(name);

  const el = (tag, attrs, text) => {
    const node = document.createElement(tag);
    if (attrs) {
      for (const [k, v] of Object.entries(attrs)) {
        if (v === undefined || v === null) continue;
        if (k === 'class') node.className = v;
        else if (k === 'on') {
          for (const [ev, fn] of Object.entries(v)) {
            node.addEventListener(ev, (e) => {
              if (!e.isTrusted) return;
              fn(e);
            });
          }
        } else {
          node.setAttribute(k, String(v));
        }
      }
    }
    if (text !== undefined) node.textContent = text;
    return node;
  };

  const toast = (msg, ms = 2400) => {
    const root = ensureHost();
    if (toastEl) toastEl.remove();
    clearTimeout(toastTimer);
    toastEl = el('div', { class: 'bl-toast', role: 'status' }, msg);
    root.appendChild(toastEl);
    toastTimer = setTimeout(() => {
      if (toastEl) toastEl.remove();
      toastEl = null;
      maybeCleanup();
    }, ms);
  };

  // Viewport geometry accounting for visualViewport and page CSS zoom
  const viewport = () => {
    const vv = window.visualViewport;
    const htmlZoom = parseFloat(getComputedStyle(document.documentElement).zoom) || 1;
    const w = (vv ? vv.width : window.innerWidth);
    const h = (vv ? vv.height : window.innerHeight);
    return { width: w, height: h, left: vv ? vv.offsetLeft : 0, top: vv ? vv.offsetTop : 0, zoom: htmlZoom };
  };

  const overlaps = (a, b) =>
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top;

  // Position a floating box near target rects with guaranteed zero overlap when possible
  const placeAvoiding = (boxW, boxH, rects, gap = 8) => {
    const vp = viewport();
    const pad = 8;
    const valid = rects.filter((r) => r.width > 0 || r.height > 0);
    if (valid.length === 0) return { left: pad, top: pad };
    let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
    for (const r of valid) {
      if (r.left < minX) minX = r.left;
      if (r.top < minY) minY = r.top;
      if (r.right > maxX) maxX = r.right;
      if (r.bottom > maxY) maxY = r.bottom;
    }
    const clampX = (x) => Math.max(pad, Math.min(x, Math.max(pad, vp.width - boxW - pad)));
    const clampY = (y) => Math.max(pad, Math.min(y, Math.max(pad, vp.height - boxH - pad)));

    const centerX = clampX((minX + maxX) / 2 - boxW / 2);
    const candidates = [
      { left: centerX, top: minY - boxH - gap },
      { left: centerX, top: maxY + gap },
      { left: clampX(maxX + gap), top: clampY(minY) },
      { left: clampX(minX - boxW - gap), top: clampY(minY) },
      { left: pad, top: pad },
      { left: pad, top: Math.max(pad, vp.height - boxH - pad) },
    ];

    for (const c of candidates) {
      const inView = c.left >= pad - 1 && c.top >= pad - 1 &&
        c.left + boxW <= vp.width - pad + 1 && c.top + boxH <= vp.height - pad + 1;
      if (!inView) continue;
      const box = { left: c.left, top: c.top, right: c.left + boxW, bottom: c.top + boxH };
      if (!valid.some((r) => overlaps(box, r))) return c;
    }

    // Fallback: clamp above or below whichever has more space
    const above = minY >= vp.height - maxY;
    return {
      left: centerX,
      top: clampY(above ? minY - boxH - gap : maxY + gap),
    };
  };

  const clearToast = () => {
    clearTimeout(toastTimer);
    if (toastEl) toastEl.remove();
    toastEl = null;
    maybeCleanup();
  };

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

  // Expose ONLY in the extension's isolated world (invisible to page scripts)
  globalThis.__blUI = {
    sendMsg,
    mount,
    unmount,
    has,
    el,
    toast,
    clearToast,
    addSheet,
    viewport,
    placeAvoiding,
    applyThemeVars,
    getHostRect: (name) => {
      const node = slots.get(name);
      return node ? node.getBoundingClientRect() : null;
    },
    getSlot: (name) => slots.get(name) || null,
  };
})();
