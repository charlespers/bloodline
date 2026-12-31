(() => {
  if (globalThis.__blDiff) return;
  const UI = globalThis.__blUI;

  const SLOT = 'diff-card';

  if (UI) {
    UI.addSheet(`
.bl-diff-list {
  max-height: 280px;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.bl-diff-item {
  border: 1px solid var(--bl-border);
  padding: 6px 8px;
  background: var(--bl-bg-elev);
  font-size: 11.5px;
}
.bl-diff-id {
  font-weight: 600;
  margin-bottom: 2px;
}
.bl-diff-del {
  color: var(--bl-danger);
  text-decoration: line-through;
}
`);
  }

  const KEY_NAME_RE = /^(id|key|code|invoice|order|sku|ticket|item|account|name|slug|number|no\.?|#)$/i;

  function chooseKeyColumn(headers, dataRows) {
    if (!headers.length || !dataRows.length) return 0;
    const isUnique = (col) => {
      const seen = new Set();
      for (const r of dataRows) {
        const v = (r[col] || '').trim();
        if (!v || seen.has(v)) return false;
        seen.add(v);
      }
      return true;
    };
    for (let c = 0; c < headers.length; c++) {
      if (KEY_NAME_RE.test((headers[c] || '').trim()) && isUnique(c)) return c;
    }
    for (let c = 0; c < headers.length; c++) {
      if (isUnique(c)) return c;
    }
    return 0;
  }

  function tableToRecords(tbl) {
    if (!tbl || !Array.isArray(tbl.rows) || tbl.rows.length < 2) return null;
    const headers = tbl.rows[0].map((h, i) => (h || '').trim() || `col_${i}`);
    const dataRows = tbl.rows.slice(1);
    const keyCol = chooseKeyColumn(headers, dataRows);
    const records = Object.create(null);
    for (let i = 0; i < dataRows.length; i++) {
      const r = dataRows[i];
      const key = (r[keyCol] || '').trim() || `row_${i}`;
      const rec = Object.create(null);
      for (let c = 0; c < headers.length; c++) {
        rec[headers[c]] = r[c] ?? '';
      }
      records[key] = rec;
    }
    return { label: tbl.label || tbl.id || 'Table', keyField: headers[keyCol], headers, records };
  }

  function diffRecords(prevMap, currMap) {
    const added = [];
    const removed = [];
    const modified = [];

    for (const key of Object.keys(currMap)) {
      if (!(key in prevMap)) {
        added.push({ id: key, record: currMap[key] });
      } else {
        const p = prevMap[key];
        const c = currMap[key];
        const fields = new Set([...Object.keys(p), ...Object.keys(c)]);
        const changes = [];
        for (const f of fields) {
          if ((p[f] ?? '') !== (c[f] ?? '')) {
            changes.push({ field: f, before: p[f] ?? '', after: c[f] ?? '' });
          }
        }
        if (changes.length > 0) {
          modified.push({ id: key, changes });
        }
      }
    }
    for (const key of Object.keys(prevMap)) {
      if (!(key in currMap)) {
        removed.push({ id: key, record: prevMap[key] });
      }
    }
    return { added, removed, modified };
  }

  function diffLines(prevMd, currMd) {
    const pLines = (prevMd || '').split('\n').map((l) => l.trim()).filter(Boolean);
    const cLines = (currMd || '').split('\n').map((l) => l.trim()).filter(Boolean);
    const pSet = new Set(pLines);
    const cSet = new Set(cLines);
    return {
      added: cLines.filter((l) => !pSet.has(l)),
      removed: pLines.filter((l) => !cSet.has(l)),
    };
  }

  async function captureSnapshot() {
    const read = globalThis.__blRead ? globalThis.__blRead.extractPage({ redact: true }) : { url: location.href, title: document.title, markdown: '', at: Math.floor(Date.now() / 1000) };
    const tblRes = globalThis.__blTables ? await globalThis.__blTables.extractAll({ virtualize: false }) : { tables: [] };
    const tables = (tblRes.tables || []).map(tableToRecords).filter(Boolean);
    return {
      url: read.url,
      title: read.title,
      at: read.at,
      markdown: read.markdown,
      tables,
    };
  }

  function computeDelta(prev, curr) {
    const tableDiffs = [];
    const maxT = Math.max((prev.tables || []).length, (curr.tables || []).length);
    for (let i = 0; i < maxT; i++) {
      const pt = prev.tables && prev.tables[i];
      const ct = curr.tables && curr.tables[i];
      if (!pt || !ct) continue;
      const d = diffRecords(pt.records, ct.records);
      if (d.added.length || d.removed.length || d.modified.length) {
        tableDiffs.push({ label: ct.label, keyField: ct.keyField, ...d });
      }
    }
    const textDiff = tableDiffs.length === 0 ? diffLines(prev.markdown, curr.markdown) : { added: [], removed: [] };
    const changedCount =
      tableDiffs.reduce((n, t) => n + t.added.length + t.removed.length + t.modified.length, 0) +
      textDiff.added.length + textDiff.removed.length;
    return {
      hasPrevious: true,
      changed: changedCount > 0,
      changedCount,
      prevAt: prev.at,
      currAt: curr.at,
      tables: tableDiffs,
      text: textDiff,
    };
  }

  function renderCard(delta) {
    if (!UI) return;
    const card = UI.el('div', { class: 'bl-card', role: 'dialog', 'aria-label': 'What changed' });
    card.style.right = '14px';
    card.style.top = '14px';
    card.style.width = '360px';

    const head = UI.el('div', { class: 'bl-row bl-between' });
    head.appendChild(UI.el('span', { class: 'bl-title' }, !delta.hasPrevious ? 'Baseline saved' : delta.changed ? `${delta.changedCount} change${delta.changedCount === 1 ? '' : 's'}` : 'No changes'));
    head.appendChild(UI.el('button', {
      class: 'bl-btn bl-btn-muted',
      type: 'button',
      'aria-label': 'Close',
      on: { click: () => UI.unmount(SLOT) },
    }, '×'));
    card.appendChild(head);

    if (!delta.hasPrevious) {
      card.appendChild(UI.el('div', { class: 'bl-meta' }, 'Saved current view. Run again later to see what changed.'));
    } else if (!delta.changed) {
      card.appendChild(UI.el('div', { class: 'bl-meta' }, 'Records and content match the previous view.'));
    } else {
      const list = UI.el('div', { class: 'bl-diff-list' });
      for (const td of delta.tables) {
        for (const m of td.modified) {
          const item = UI.el('div', { class: 'bl-diff-item' });
          item.appendChild(UI.el('div', { class: 'bl-diff-id' }, `${td.keyField}: ${m.id}`));
          for (const ch of m.changes) {
            const line = UI.el('div');
            line.appendChild(UI.el('span', null, `${ch.field}: `));
            line.appendChild(UI.el('span', { class: 'bl-diff-del' }, ch.before));
            line.appendChild(UI.el('span', null, ` → ${ch.after}`));
            item.appendChild(line);
          }
          list.appendChild(item);
        }
        for (const a of td.added) {
          list.appendChild(UI.el('div', { class: 'bl-diff-item' }, `+ Added ${td.keyField}: ${a.id}`));
        }
        for (const r of td.removed) {
          list.appendChild(UI.el('div', { class: 'bl-diff-item' }, `- Removed ${td.keyField}: ${r.id}`));
        }
      }
      for (const l of delta.text.added.slice(0, 10)) {
        list.appendChild(UI.el('div', { class: 'bl-diff-item' }, `+ ${l.slice(0, 140)}`));
      }
      for (const l of delta.text.removed.slice(0, 10)) {
        list.appendChild(UI.el('div', { class: 'bl-diff-item' }, `- ${l.slice(0, 140)}`));
      }
      card.appendChild(list);
    }

    UI.mount(SLOT, card);
  }

  async function compareWithSaved(opts = {}) {
    const curr = await captureSnapshot();
    const key = 'bl_snap:' + curr.url;
    const stored = await chrome.storage.local.get(key);
    const prev = opts.baseline || (stored && stored[key]) || null;
    // The last ten pages: Chrome gives us 10 MB in all, and his drafts and marks need them too.
    const all = await chrome.storage.local.get();
    const old = Object.keys(all).filter((k) => k.startsWith('bl_snap:') && k !== key).sort((a, b) => all[b].at - all[a].at).slice(9);
    await chrome.storage.local.remove(old);
    await chrome.storage.local.set({ [key]: curr });
    if (!prev) {
      const res = { ok: true, hasPrevious: false, changed: false, changedCount: 0, tables: [], text: { added: [], removed: [] } };
      if (opts.showUI !== false) renderCard(res);
      return res;
    }
    const delta = computeDelta(prev, curr);
    if (opts.showUI !== false) renderCard(delta);
    return { ok: true, ...delta };
  }

  globalThis.__blDiff = { captureSnapshot, computeDelta, compareWithSaved, diffRecords };
})();
