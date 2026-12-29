(() => {
  if (globalThis.__blReadAloud) return;
  const UI = globalThis.__blUI;

  const SLOT = 'read-aloud-bar';
  const SPEEDS = [1.0, 1.25, 1.5, 2.0, 0.75];

  let sentences = [];
  let state = { state: 'idle', index: 0, total: 0, speed: 1.0, backend: '', message: '' };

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

  function splitSentences(text) {
    const clean = String(text || '')
      .replace(/```[\s\S]*?```/g, ' Code block omitted. ')
      .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
      .replace(/^#{1,6}\s+/gm, '')
      .replace(/[*_`~>|]/g, ' ')
      .replace(/\s+/g, ' ')
      .trim();
    if (!clean) return [];
    const parts = clean.match(/[^.!?]+[.!?]+(?:\s|$)|[^.!?]+$/g) || [clean];
    return parts.map((s) => s.trim()).filter((s) => s.length >= 2);
  }

  function render() {
    if (!UI) return;
    const bar = UI.el('div', { class: 'bl-bar', role: 'region', 'aria-label': 'Read aloud player' });
    bar.style.right = '14px';
    bar.style.bottom = '14px';

    const control = async (action, extra = {}) => {
      const res = await sendMsg({ type: 'page.tts.control', action, ...extra });
      if (res && res.ok && res.state) {
        state = res.state;
        if (state.state === 'idle') {
          UI.unmount(SLOT);
          return;
        }
        render();
      } else if (res && res.error) {
        UI.toast(res.error);
      }
    };

    bar.appendChild(UI.el('button', {
      class: 'bl-btn',
      type: 'button',
      'aria-label': 'Previous sentence',
      on: { click: () => control('skip', { delta: -1 }) },
    }, 'Prev'));

    bar.appendChild(UI.el('button', {
      class: 'bl-btn bl-btn-primary',
      type: 'button',
      on: { click: () => control(state.state === 'playing' ? 'pause' : 'resume') },
    }, state.state === 'playing' ? 'Pause' : 'Play'));

    bar.appendChild(UI.el('button', {
      class: 'bl-btn',
      type: 'button',
      'aria-label': 'Next sentence',
      on: { click: () => control('skip', { delta: 1 }) },
    }, 'Next'));

    bar.appendChild(UI.el('span', { class: 'bl-sep' }));
    bar.appendChild(UI.el('button', {
      class: 'bl-btn',
      type: 'button',
      'aria-label': 'Playback speed',
      on: {
        click: () => {
          const idx = SPEEDS.indexOf(state.speed);
          const next = SPEEDS[(idx + 1) % SPEEDS.length];
          control('speed', { speed: next });
        },
      },
    }, `${state.speed}×`));

    bar.appendChild(UI.el('span', { class: 'bl-btn bl-btn-muted' }, `${Math.min(state.index + 1, Math.max(1, state.total))} / ${state.total}`));

    bar.appendChild(UI.el('button', {
      class: 'bl-btn bl-btn-muted',
      type: 'button',
      'aria-label': 'Stop reading aloud',
      on: { click: () => control('stop') },
    }, '×'));

    UI.mount(SLOT, bar);
  }

  async function start(opts = {}) {
    let text = opts.text || '';
    if (!text) {
      const sel = document.getSelection();
      if (sel && !sel.isCollapsed) text = sel.toString().trim();
    }
    if (!text && globalThis.__blRead) {
      text = globalThis.__blRead.extractPage({ redact: true }).markdown;
    }
    sentences = splitSentences(text);
    if (sentences.length === 0) {
      UI && UI.toast('Nothing to read aloud');
      return { ok: false, error: 'Nothing to read aloud.' };
    }
    const res = await sendMsg({
      type: 'page.tts.speak',
      sentences,
      speed: opts.speed || 1.0,
      index: 0,
    });
    if (res && res.ok && res.state) {
      state = res.state;
      render();
      if (state.message) UI && UI.toast(state.message);
      return { ok: true, state, sentences: sentences.length };
    }
    const err = (res && res.error) || 'Read aloud failed';
    UI && UI.toast(err);
    return { ok: false, error: err };
  }

  async function stop() {
    await sendMsg({ type: 'page.tts.control', action: 'stop' });
    UI && UI.unmount(SLOT);
    return { ok: true };
  }

  globalThis.__blReadAloud = { start, stop, splitSentences };
})();
