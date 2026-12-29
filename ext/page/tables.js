(() => {
  if (globalThis.__blTables) return;
  const UI = globalThis.__blUI;

  const ZERO_WIDTH_RE = /[\u200B-\u200F\u202A-\u202E\u2060-\u206F\uFEFF]/g;
  const FORMULA_RE = /^[\u0000-\u0020]*[=+\-@\t\r]/;

  function isVisible(el) {
    if (!el || el.nodeType !== 1) return true;
    if (el.hidden || el.getAttribute('aria-hidden') === 'true') return false;
    const cs = getComputedStyle(el);
    if (!cs) return true;
    if (cs.display === 'none' || cs.visibility === 'hidden' || cs.visibility === 'collapse') return false;
    if (parseFloat(cs.opacity) === 0 || parseFloat(cs.fontSize) === 0) return false;
    return true;
  }

  function cellText(el) {
    let out = '';
    const walk = (n) => {
      if (n.nodeType === 3) {
        out += n.nodeValue || '';
      } else if (n.nodeType === 1) {
        if (!isVisible(n)) return;
        const t = n.tagName;
        if (t === 'SCRIPT' || t === 'STYLE' || t === 'NOSCRIPT' || t === 'TEMPLATE') return;
        if (t === 'BR') { out += ' '; return; }
        for (let c = n.firstChild; c; c = c.nextSibling) walk(c);
      }
    };
    walk(el);
    return out.replace(ZERO_WIDTH_RE, '').replace(/\s+/g, ' ').trim();
  }

  function neutralizeCell(val) {
    const s = String(val ?? '');
    if (FORMULA_RE.test(s)) return "'" + s;
    return s;
  }

  function csvCell(val) {
    const safe = neutralizeCell(val);
    if (/[",\r\n]/.test(safe)) {
      return '"' + safe.replace(/"/g, '""') + '"';
    }
    return safe;
  }

  function rowsToCsv(rows) {
    return rows.map((r) => r.map(csvCell).join(',')).join('\r\n');
  }

  // Extract HTML <table> with full colspan & rowspan matrix expansion
  function extractHtmlTable(tableEl) {
    const grid = [];
    const trs = Array.from(tableEl.querySelectorAll('tr')).filter((tr) => tr.closest('table') === tableEl && isVisible(tr));
    for (let rIdx = 0; rIdx < trs.length; rIdx++) {
      if (!grid[rIdx]) grid[rIdx] = [];
      let cIdx = 0;
      const cells = Array.from(trs[rIdx].children).filter((c) => (c.tagName === 'TH' || c.tagName === 'TD') && isVisible(c));
      for (const cell of cells) {
        while (grid[rIdx][cIdx] !== undefined) cIdx++;
        const val = cellText(cell);
        const cs = Math.min(32, Math.max(1, parseInt(cell.getAttribute('colspan') || '1', 10) || 1));
        const rs = Math.min(64, Math.max(1, parseInt(cell.getAttribute('rowspan') || '1', 10) || 1));
        for (let dr = 0; dr < rs; dr++) {
          if (!grid[rIdx + dr]) grid[rIdx + dr] = [];
          for (let dc = 0; dc < cs; dc++) {
            grid[rIdx + dr][cIdx + dc] = dr === 0 && dc === 0 ? val : (dr > 0 && dc === 0 ? val : '');
          }
        }
        cIdx += cs;
      }
    }
    const maxCols = grid.reduce((m, r) => Math.max(m, r.length), 0);
    const normalized = grid
      .map((r) => {
        const out = [];
        for (let i = 0; i < maxCols; i++) out.push(r[i] ?? '');
        return out;
      })
      .filter((r) => r.some((c) => c.length > 0));
    return { rows: normalized, kind: 'html' };
  }

  function readAriaRow(rowEl) {
    const cells = Array.from(
      rowEl.querySelectorAll('[role="columnheader"], [role="rowheader"], [role="gridcell"], [role="cell"]')
    ).filter((c) => c.closest('[role="row"]') === rowEl && isVisible(c));
    if (cells.length === 0) return null;
    const arr = [];
    let col = 0;
    for (const cell of cells) {
      const explicitIdx = parseInt(cell.getAttribute('aria-colindex') || '', 10);
      if (explicitIdx >= 1) col = explicitIdx - 1;
      const span = Math.min(32, Math.max(1, parseInt(cell.getAttribute('aria-colspan') || '1', 10) || 1));
      arr[col] = cellText(cell);
      for (let k = 1; k < span; k++) arr[col + k] = '';
      col += span;
    }
    for (let i = 0; i < arr.length; i++) if (arr[i] === undefined) arr[i] = '';
    return arr;
  }

  function findScrollableFor(tableEl) {
    const check = (el) => {
      if (!el || el === document.body || el === document.documentElement) return false;
      const cs = getComputedStyle(el);
      return (cs.overflowY === 'auto' || cs.overflowY === 'scroll') && el.scrollHeight > el.clientHeight + 20;
    };
    if (check(tableEl)) return tableEl;
    // Check inside table (e.g. virtualized body wrapper)
    for (const child of tableEl.querySelectorAll('div, tbody, section')) {
      if (check(child)) return child;
    }
    // Check immediate scrollable ancestor
    let cur = tableEl.parentElement;
    for (let d = 0; cur && d < 4; d++, cur = cur.parentElement) {
      if (check(cur)) return cur;
    }
    return null;
  }

  function extractAriaSnapshot(gridEl) {
    const rowEls = Array.from(gridEl.querySelectorAll('[role="row"]')).filter(
      (r) => r.closest('[role="grid"], [role="table"], [role="treegrid"]') === gridEl && isVisible(r)
    );
    const items = [];
    for (const rowEl of rowEls) {
      const cells = readAriaRow(rowEl);
      if (!cells || !cells.some((c) => c.length > 0)) continue;
      const rowIndexAttr = rowEl.getAttribute('aria-rowindex') || rowEl.getAttribute('data-row-index') || rowEl.getAttribute('data-index');
      const key = rowIndexAttr !== null && rowIndexAttr !== ''
        ? `idx:${rowIndexAttr}`
        : `val:${JSON.stringify(cells)}`;
      const order = rowIndexAttr !== null && /^\d+$/.test(rowIndexAttr) ? parseInt(rowIndexAttr, 10) : null;
      items.push({ key, order, cells });
    }
    return items;
  }

  function extractHtmlSnapshot(tableEl) {
    const { rows } = extractHtmlTable(tableEl);
    const trs = Array.from(tableEl.querySelectorAll('tr')).filter((tr) => tr.closest('table') === tableEl && isVisible(tr));
    return rows.map((cells, i) => {
      const tr = trs[i];
      const idx = tr && (tr.getAttribute('aria-rowindex') || tr.getAttribute('data-row-index') || tr.getAttribute('data-index'));
      return {
        key: idx ? `idx:${idx}` : `val:${JSON.stringify(cells)}`,
        order: idx && /^\d+$/.test(idx) ? parseInt(idx, 10) : null,
        cells,
      };
    });
  }

  // Extract a table or ARIA grid, optionally scrolling through virtualized rows
  async function extractElement(el, opts = {}) {
    const isHtml = el.tagName === 'TABLE';
    const virtualize = opts.virtualize !== false;
    const scroller = virtualize ? findScrollableFor(el) : null;

    if (!scroller) {
      if (isHtml) {
        const { rows } = extractHtmlTable(el);
        return finalizeTable(rows, 'html', false);
      }
      const snap = extractAriaSnapshot(el);
      const rows = snap.map((x) => x.cells);
      return finalizeTable(rows, 'aria', false);
    }

    // Scroll through virtualized container, collecting every unique row in order
    const origTop = scroller.scrollTop;
    const seen = new Map();
    let seq = 0;
    const collect = () => {
      const snap = isHtml ? extractHtmlSnapshot(el) : extractAriaSnapshot(el);
      for (const item of snap) {
        if (!seen.has(item.key)) {
          seen.set(item.key, { order: item.order, seq: seq++, cells: item.cells });
        }
      }
    };

    try {
      scroller.scrollTop = 0;
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      collect();

      const step = Math.max(80, Math.floor(scroller.clientHeight * 0.7));
      let y = 0;
      let guard = 0;
      while (y + scroller.clientHeight < scroller.scrollHeight && guard < 80) {
        y = Math.min(scroller.scrollHeight - scroller.clientHeight, y + step);
        scroller.scrollTop = y;
        scroller.dispatchEvent(new Event('scroll', { bubbles: false }));
        await new Promise((r) => setTimeout(r, 24));
        await new Promise((r) => requestAnimationFrame(r));
        collect();
        guard++;
      }
    } finally {
      scroller.scrollTop = origTop;
      scroller.dispatchEvent(new Event('scroll', { bubbles: false }));
    }

    const entries = Array.from(seen.values());
    const allIndexed = entries.every((e) => e.order !== null);
    if (allIndexed) entries.sort((a, b) => a.order - b.order);
    else entries.sort((a, b) => a.seq - b.seq);

    return finalizeTable(entries.map((e) => e.cells), isHtml ? 'html' : 'aria', true);
  }

  function finalizeTable(rows, kind, virtualized) {
    const colCount = rows.reduce((m, r) => Math.max(m, r.length), 0);
    const padded = rows.map((r) => {
      const out = r.slice();
      while (out.length < colCount) out.push('');
      return out;
    });
    const headers = padded.length > 0 ? padded[0] : [];
    const csv = rowsToCsv(padded);
    return {
      kind,
      virtualized,
      headers,
      rows: padded,
      rowCount: padded.length,
      colCount,
      csv,
    };
  }

  function findAllTables() {
    const candidates = Array.from(document.querySelectorAll('table, [role="grid"], [role="table"], [role="treegrid"]'));
    return candidates.filter((el) => {
      if (!isVisible(el)) return false;
      // Avoid nested sub-grids inside another grid already included
      const parent = el.parentElement && el.parentElement.closest('table, [role="grid"], [role="table"], [role="treegrid"]');
      if (parent && candidates.includes(parent)) return false;
      const r = el.getBoundingClientRect();
      return r.width > 30 && r.height > 20;
    });
  }

  async function extractBySelector(selector, opts = {}) {
    const el = selector ? document.querySelector(selector) : findAllTables()[0];
    if (!el) return { ok: false, error: 'No table found on this page.' };
    const result = await extractElement(el, opts);
    return { ok: true, ...result };
  }

  async function extractAll(opts = {}) {
    const tables = findAllTables();
    const out = [];
    for (let i = 0; i < tables.length; i++) {
      const el = tables[i];
      const data = await extractElement(el, opts);
      if (data.rowCount > 0) {
        out.push({
          index: i,
          id: el.id || '',
          label: el.getAttribute('aria-label') || (el.querySelector('caption') && el.querySelector('caption').textContent.trim()) || `Table ${i + 1}`,
          ...data,
        });
      }
    }
    return { ok: true, tables: out };
  }

  // ---- Interactive hover badge mode ----
  const SLOT = 'table-badge';
  let hoverActive = false;
  let hoveredTable = null;

  function downloadCsv(csv, filename) {
    const blob = new Blob([csv], { type: 'text/csv;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = filename;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }

  function showBadgeFor(tableEl) {
    if (!UI) return;
    hoveredTable = tableEl;
    const bar = UI.el('div', { class: 'bl-bar', role: 'toolbar', 'aria-label': 'Table CSV' });
    bar.appendChild(UI.el('button', {
      class: 'bl-btn',
      type: 'button',
      on: {
        click: async () => {
          const data = await extractElement(tableEl);
          try {
            await navigator.clipboard.writeText(data.csv);
            UI.toast(`Copied ${data.rowCount} rows as CSV`);
          } catch {
            UI.toast('Copy failed');
          }
          stopHover();
        },
      },
    }, 'Copy CSV'));
    bar.appendChild(UI.el('button', {
      class: 'bl-btn',
      type: 'button',
      on: {
        click: async () => {
          const data = await extractElement(tableEl);
          downloadCsv(data.csv, `${(tableEl.id || 'table').replace(/[^a-z0-9_-]/gi, '_')}.csv`);
          UI.toast(`Downloaded ${data.rowCount} rows`);
          stopHover();
        },
      },
    }, 'Download'));
    bar.appendChild(UI.el('button', {
      class: 'bl-btn bl-btn-muted',
      type: 'button',
      on: { click: () => stopHover() },
    }, '×'));

    UI.mount(SLOT, bar);
    const r = tableEl.getBoundingClientRect();
    const br = bar.getBoundingClientRect();
    bar.style.left = `${Math.max(8, Math.min(r.right - (br.width || 160), window.innerWidth - (br.width || 160) - 8))}px`;
    bar.style.top = `${Math.max(8, r.top - (br.height || 30) - 4)}px`;
  }

  const onHoverMove = (e) => {
    const el = document.elementFromPoint(e.clientX, e.clientY);
    const tbl = el && el.closest('table, [role="grid"], [role="table"], [role="treegrid"]');
    if (tbl && tbl !== hoveredTable) showBadgeFor(tbl);
  };

  function startHover() {
    if (hoverActive) return;
    hoverActive = true;
    const first = findAllTables()[0];
    if (!first) {
      hoverActive = false;
      UI?.toast('No visible table found. Try again once it has loaded.');
      return;
    }
    showBadgeFor(first);
    document.addEventListener('pointermove', onHoverMove, { passive: true, capture: true });
  }

  function stopHover() {
    hoverActive = false;
    hoveredTable = null;
    UI && UI.unmount(SLOT);
    document.removeEventListener('pointermove', onHoverMove, { capture: true });
  }

  globalThis.__blTables = {
    extractElement,
    extractBySelector,
    extractAll,
    neutralizeCell,
    rowsToCsv,
    startHover,
    stopHover,
  };
})();
