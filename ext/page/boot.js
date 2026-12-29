(() => {
  if (globalThis.__blBoot) return;
  globalThis.__blBoot = true;

  let dragging = false;
  let timer = 0;
  let altAt = 0;
  let altClean = false;
  let disabled = null;
  let loading = Object.create(null);

  const editable = (node) => {
    const el = node && node.nodeType === 1 ? node : node && node.parentElement;
    if (!el) return false;
    if (el.isContentEditable) return true;
    return !!el.closest('input, textarea, select, [contenteditable=""], [contenteditable="true"], [contenteditable="plaintext-only"]');
  };

  const hostKey = () => location.hostname || location.protocol;

  const isDisabled = () => {
    if (disabled !== null) return Promise.resolve(disabled);
    return new Promise((resolve) => {
      try {
        chrome.storage.local.get('bl_sel_off', (res) => {
          const map = (res && res.bl_sel_off) || {};
          disabled = !!map[hostKey()];
          resolve(disabled);
        });
      } catch {
        resolve(false);
      }
    });
  };

  const need = (mod, detail) => {
    if (loading[mod]) return;
    loading[mod] = true;
    try {
      chrome.runtime.sendMessage({ type: 'page.need', mod, detail }, () => {
        void chrome.runtime.lastError;
        loading[mod] = false;
      });
    } catch {
      loading[mod] = false;
    }
  };

  const checkSelection = () => {
    timer = 0;
    if (dragging) return;
    const sel = document.getSelection();
    if (!sel || sel.isCollapsed || sel.rangeCount === 0) {
      if (globalThis.__blSelection) globalThis.__blSelection.hide();
      return;
    }
    if (editable(document.activeElement) || editable(sel.anchorNode) || editable(sel.focusNode)) {
      if (globalThis.__blSelection) globalThis.__blSelection.hide();
      return;
    }
    const text = sel.toString().trim();
    if (text.length < 2) {
      if (globalThis.__blSelection) globalThis.__blSelection.hide();
      return;
    }
    isDisabled().then((off) => {
      if (off) return;
      if (globalThis.__blSelection) {
        globalThis.__blSelection.show();
      } else {
        need('selection');
      }
    });
  };

  const schedule = (ms) => {
    clearTimeout(timer);
    timer = setTimeout(checkSelection, ms);
  };

  document.addEventListener('pointerdown', (e) => {
    if (!e.isTrusted) return;
    dragging = true;
    clearTimeout(timer);
  }, { passive: true, capture: true });

  document.addEventListener('pointerup', (e) => {
    if (!e.isTrusted) return;
    dragging = false;
    schedule(220);
  }, { passive: true, capture: true });

  document.addEventListener('selectionchange', () => {
    if (!dragging) schedule(220);
  }, { passive: true });

  document.addEventListener('keyup', (e) => {
    if (!e.isTrusted) return;
    if (e.key === 'Escape' && globalThis.__blSelection) globalThis.__blSelection.hide();
    else if (e.shiftKey || e.key === 'a' || e.key === 'A') schedule(220);
  }, { passive: true });

  document.addEventListener('keydown', (e) => {
    if (!e.isTrusted) return;
    if (e.key === 'Alt' && !e.repeat && !e.ctrlKey && !e.metaKey && !e.shiftKey) {
      const now = Date.now();
      if (altClean && now - altAt < 380) {
        altAt = 0;
        altClean = false;
        need('lasso');
      } else {
        altAt = now;
        altClean = true;
      }
      return;
    }
    altClean = false;
    if (e.altKey && e.shiftKey && !e.ctrlKey && !e.metaKey) {
      const k = e.key.toLowerCase();
      if (k === 'p') {
        e.preventDefault();
        need('point');
      } else if (k === 'h') {
        e.preventDefault();
        need('handle-this');
      }
    }
  }, { capture: true });

  try {
    chrome.storage.onChanged.addListener((changes, area) => {
      if (area === 'local' && changes.bl_sel_off) {
        const map = changes.bl_sel_off.newValue || {};
        disabled = !!map[hostKey()];
        if (disabled && globalThis.__blSelection) globalThis.__blSelection.hide();
      }
    });
  } catch {
    // ignore
  }

  // Only load Gmail/Slack thread chip automatically on Gmail or Slack origins
  const h = location.hostname;
  if (window === window.top && (h === 'mail.google.com' || h === 'app.slack.com')) {
    setTimeout(() => need('handle-this'), 800);
  }
})();
