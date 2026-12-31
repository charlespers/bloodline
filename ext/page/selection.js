(() => {
  if (globalThis.__blSelection) return;
  const UI = globalThis.__blUI;
  if (!UI) return;

  const SLOT = 'selection-bar';
  let activeText = '';
  let activeRects = [];
  let expandedMode = null; // null | 'ask' | 'task'
  let siteSkills = [];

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

  const isEditable = (node) => {
    const el = node && node.nodeType === 1 ? node : node && node.parentElement;
    if (!el) return false;
    if (el.isContentEditable) return true;
    return !!el.closest('input, textarea, select, [contenteditable=""], [contenteditable="true"], [contenteditable="plaintext-only"]');
  };

  const cleanText = (raw) =>
    raw
      .replace(/[\u200B-\u200F\u202A-\u202E\u2060-\u206F\uFEFF]/g, '')
      .replace(/\r\n/g, '\n')
      .replace(/[ \t]+\n/g, '\n')
      .replace(/\n{3,}/g, '\n\n')
      .trim();

  const hide = () => {
    expandedMode = null;
    activeText = '';
    activeRects = [];
    UI.unmount(SLOT);
  };

  const dispatchAction = async (action, extra = {}) => {
    const text = activeText;
    if (!text) return;
    if (action === 'copy') {
      try {
        await navigator.clipboard.writeText(text);
        UI.toast('Copied clean text');
      } catch {
        UI.toast('Copy failed');
      }
      hide();
      return;
    }
    if (action === 'disable-site') {
      const host = location.hostname || location.protocol;
      await sendMsg({ type: 'page.selection.disableSite', host });
      hide();
      UI.toast(`Selection bar off on ${host}`);
      return;
    }
    if (action === 'translate') {
      hide();
      await sendMsg({ type: 'page.action', action: 'translate', selectionOnly: true, text });
      return;
    }
    const res = await sendMsg({
      type: 'page.selection.action',
      action,
      text,
      url: location.href,
      title: document.title,
      at: Math.floor(Date.now() / 1000),
      ...extra,
    });
    hide();
    if (res && res.ok) {
      const labels = {
        ask: 'Sent to new task',
        summarise: 'Sent to summarise',
        'add-task': 'Added to task',
        skill: `Ran $${extra.skill || 'skill'}`,
      };
      UI.toast(labels[action] || 'Done');
    } else {
      UI.toast((res && res.error) || 'Could not reach workspace');
    }
  };

  const renderExpanded = async (mode) => {
    expandedMode = mode;
    const card = UI.el('div', { class: 'bl-card', role: 'dialog', 'aria-label': mode === 'ask' ? 'Ask about selection' : 'Add to task' });
    const head = UI.el('div', { class: 'bl-row bl-between' });
    head.appendChild(UI.el('span', { class: 'bl-title' }, mode === 'ask' ? 'Ask about selection' : 'Add to task'));
    head.appendChild(UI.el('button', {
      class: 'bl-btn bl-btn-muted',
      type: 'button',
      'aria-label': 'Close',
      on: { click: () => hide() },
    }, '×'));
    card.appendChild(head);

    const preview = activeText.length > 90 ? activeText.slice(0, 90) + '…' : activeText;
    card.appendChild(UI.el('div', { class: 'bl-meta' }, preview));

    let taskSelect = null;
    if (mode === 'task') {
      taskSelect = UI.el('select', { class: 'bl-select', 'aria-label': 'Task' });
      taskSelect.appendChild(UI.el('option', { value: '' }, 'New task'));
      const res = await sendMsg({ type: 'page.tasks.list' });
      if (res && Array.isArray(res.tasks)) {
        for (const t of res.tasks.slice(0, 12)) {
          taskSelect.appendChild(UI.el('option', { value: t.id }, t.title || t.id));
        }
      }
      card.appendChild(taskSelect);
    }

    const input = UI.el('input', {
      class: 'bl-input',
      type: 'text',
      placeholder: mode === 'ask' ? 'What do you want to ask?' : 'Optional note for the task',
      'aria-label': 'Question or note',
    });
    const submit = () => {
      const prompt = input.value.trim();
      if (mode === 'task') {
        dispatchAction('add-task', { taskId: taskSelect ? taskSelect.value : '', prompt });
      } else {
        dispatchAction('ask', { prompt: prompt || 'Explain this selection.' });
      }
    };
    input.addEventListener('keydown', (e) => {
      if (!e.isTrusted) return;
      if (e.key === 'Enter') {
        e.preventDefault();
        submit();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        hide();
      }
    });
    card.appendChild(input);

    const actions = UI.el('div', { class: 'bl-row bl-between' });
    actions.appendChild(UI.el('button', {
      class: 'bl-btn bl-btn-muted',
      type: 'button',
      on: { click: () => show() },
    }, 'Back'));
    actions.appendChild(UI.el('button', {
      class: 'bl-btn bl-btn-primary',
      type: 'button',
      on: { click: () => submit() },
    }, mode === 'ask' ? 'Ask' : 'Add'));
    card.appendChild(actions);

    UI.mount(SLOT, card);
    const rect = card.getBoundingClientRect();
    const pos = UI.placeAvoiding(rect.width || 320, rect.height || 130, activeRects);
    card.style.left = `${pos.left}px`;
    card.style.top = `${pos.top}px`;
    input.focus();
  };

  const show = () => {
    const sel = document.getSelection();
    if (!sel || sel.isCollapsed || sel.rangeCount === 0) {
      hide();
      return;
    }
    if (isEditable(document.activeElement) || isEditable(sel.anchorNode) || isEditable(sel.focusNode)) {
      hide();
      return;
    }
    const text = cleanText(sel.toString());
    if (text.length < 2) {
      hide();
      return;
    }
    const range = sel.getRangeAt(0);
    const rects = Array.from(range.getClientRects()).filter((r) => r.width > 0 && r.height > 0);
    if (rects.length === 0) {
      hide();
      return;
    }
    activeText = text;
    activeRects = rects;
    expandedMode = null;

    const bar = UI.el('div', { class: 'bl-bar', role: 'toolbar', 'aria-label': 'Selection actions' });
    const addBtn = (label, fn, extraClass = '', title = '') => {
      const btn = UI.el('button', {
        class: extraClass ? `bl-btn ${extraClass}` : 'bl-btn',
        type: 'button',
        title: title || undefined,
        on: {
          mousedown: (e) => e.preventDefault(),
          click: fn,
        },
      }, label);
      bar.appendChild(btn);
      return btn;
    };

    addBtn('Ask', () => renderExpanded('ask'));
    addBtn('Summarise', () => dispatchAction('summarise'));
    addBtn('Translate', () => dispatchAction('translate'));
    addBtn('Mark', () => { UI.unmount(SLOT); globalThis.__blMargin?.do('mark'); }, '', 'Alt+Shift+M. With a note: Alt+Shift+N');
    addBtn('Add to task', () => renderExpanded('task'));
    addBtn('Tell me when…', () => { hide(); globalThis.__blEyeHow = 'selection'; sendMsg({ type: 'page.need', mod: 'eye' }); });
    addBtn('Copy', () => dispatchAction('copy'));

    for (const sk of siteSkills.slice(0, 2)) {
      bar.appendChild(UI.el('span', { class: 'bl-sep' }));
      addBtn(`$${sk.name}`, () => dispatchAction('skill', { skill: sk.name }));
    }

    bar.appendChild(UI.el('span', { class: 'bl-sep' }));
    addBtn('Off here', () => dispatchAction('disable-site'), 'bl-btn-muted', `Turn off selection bar on ${location.hostname || 'this site'}`);

    UI.mount(SLOT, bar);
    const rect = bar.getBoundingClientRect();
    const pos = UI.placeAvoiding(rect.width || 300, rect.height || 32, activeRects);
    bar.style.left = `${pos.left}px`;
    bar.style.top = `${pos.top}px`;
  };

  // Hide on outside click or scroll if not expanded
  document.addEventListener('pointerdown', (e) => {
    if (!e.isTrusted) return;
    if (!UI.has(SLOT)) return;
    // Events originating inside closed shadow root are retargeted to host; check composedPath?
    // For closed shadow DOM, listeners inside shadow root fire first; pointerdown on document
    // has target === host when inside our UI. Ignore if inside our host's rect.
    const r = UI.getHostRect(SLOT);
    if (r && e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom) {
      return;
    }
    hide();
  }, { passive: true, capture: true });

  window.addEventListener('scroll', () => {
    if (UI.has(SLOT) && !expandedMode) hide();
  }, { passive: true, capture: true });

  // Fetch matching site skills once lazily (non-blocking)
  sendMsg({ type: 'page.skills.match', url: location.href }).then((res) => {
    if (res && Array.isArray(res.skills)) {
      siteSkills = res.skills;
    }
  });

  globalThis.__blSelection = { show, hide };
  show();
})();
