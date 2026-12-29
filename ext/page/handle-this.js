(() => {
  if (window !== window.top) return;
  if (globalThis.__blHandleThis) return void globalThis.__blHandleThis.refresh();
  const UI = globalThis.__blUI;
  const host = location.hostname;
  const local = ['127.0.0.1', 'localhost'].includes(host);
  if (!UI || (!local && !['https://mail.google.com', 'https://app.slack.com'].includes(location.origin))) return;

  const SLOT = 'handle-this-chip';
  const visible = el => el && !el.closest('[hidden],[aria-hidden=true]') &&
    el.checkVisibility({ opacityProperty: true, visibilityProperty: true }) && parseFloat(getComputedStyle(el).fontSize) > 0;
  const first = (root, selector) => Array.from(root.querySelectorAll(selector)).find(visible);
  function clean(el) {
    let out = '';
    function walk(node) {
      if (node.nodeType === 3) out += node.nodeValue;
      else if (node.nodeType === 1 && visible(node) && !node.matches('script,style,[contenteditable=true]')) {
        for (const child of node.childNodes) walk(child);
        if (node.matches('div,p,br,li,tr')) out += '\n';
      }
    }
    walk(el);
    return out.replace(/[\u200B-\u200F\u202A-\u202E\u2060-\u206F\uFEFF]/g, '').replace(/\n{3,}/g, '\n\n').trim();
  }

  // Never pick a thread id from an inbox row, or messages outside Slack's thread pane.
  function locate() {
    if (host === 'mail.google.com' || local) {
      const title = first(document, 'h2.hP, [data-thread-subject]');
      const root = title?.parentElement?.closest('[data-legacy-thread-id], [data-thread-perm-id], .nH.if, [role=main]');
      const body = '.a3s, [data-message-body], [role=listitem] .ii';
      if (root && first(root, body)) {
        const id = title.dataset.legacyThreadId || root.dataset.legacyThreadId || title.dataset.threadPermId ||
          root.dataset.threadPermId || location.hash.match(/\/([A-Za-z0-9_-]{8,})$/)?.[1];
        if (id) return { app: 'gmail', threadId: id, root, title, body };
      }
    }
    if (host === 'app.slack.com' || local) {
      const root = first(document, '[data-qa="threads_flexpane"], [data-qa="thread_flexpane"], .p-threads_flexpane, [data-qa="thread-view"]');
      const body = '[data-qa="message_content"], [data-qa="message-text"], .c-message__body';
      if (!root || !first(root, body)) return;
      const path = location.pathname.match(/\/thread\/([A-Z0-9]+)-(\d+\.\d+)/);
      const threadId = root.dataset.threadTs || path?.[2] || first(root, '[data-ts]')?.dataset.ts;
      const channelId = root.dataset.channelId || path?.[1] || location.pathname.match(/\/client\/[^/]+\/([A-Z0-9]+)/)?.[1];
      if (threadId && channelId) return { app: 'slack', threadId, channelId, root, body, title: first(root, '[data-qa="channel_name"], h1, h2') };
    }
  }

  function detectThread() {
    const found = locate();
    if (!found) return null;
    const { app, threadId, channelId = '', root, title, body } = found;
    const messages = Array.from(root.querySelectorAll(body))
      .filter(el => visible(el) && !el.parentElement.closest(body)).slice(-40).map(clean).filter(Boolean);
    const text = messages.join('\n---\n');
    const excerpt = text.length > 12000 ? '[Earlier text omitted]\n' + text.slice(-12000) : text;
    if (!excerpt) return null;
    const senders = Array.from(root.querySelectorAll('[email]')).filter(visible).map(el => el.getAttribute('email').slice(0, 256));
    return { app, threadId, channelId, subject: (title ? clean(title) : channelId).slice(0, 140),
      participants: [...new Set(senders)].slice(0, 10), excerpt };
  }

  let dismissed, mounted, busy;
  async function triggerHandle() {
    if (busy) return;
    const thread = detectThread();
    if (!thread || thread.threadId !== mounted) {
      refresh();
      return UI.toast('Check the open thread and try again.');
    }
    busy = true;
    try {
      const res = await chrome.runtime.sendMessage({ type: 'page.handleThis.start', thread,
        url: location.origin + location.pathname, at: Math.floor(Date.now() / 1000) });
      if (res?.task?.state === 'failed') UI.toast(res.task.line || 'Could not start the draft. Check the task.');
      else UI.toast(res?.ok ? 'Review the draft in Questions. Nothing will be sent.' : res?.error || 'Could not start the task.');
      return res;
    } catch {
      UI.toast('Check the task list before trying again.');
    } finally { busy = false; }
  }

  // Keep the button stable across unrelated mutations. Read bodies only on click.
  function refresh() {
    const found = locate();
    if (!found || dismissed === found.threadId) {
      mounted = null;
      if (UI.has(SLOT)) UI.unmount(SLOT);
      return { ok: false, mounted: false };
    }
    if (mounted !== found.threadId || !UI.getSlot(SLOT)?.isConnected) {
      mounted = found.threadId;
      const bar = UI.el('div', { class: 'bl-bar', role: 'region', 'aria-label': 'Thread action' });
      bar.style.right = '16px';
      bar.style.bottom = '16px';
      const id = mounted;
      bar.append(UI.el('button', { class: 'bl-btn bl-btn-primary', type: 'button',
        title: 'Draft a reply to this thread (Alt+Shift+H)', on: { click: () => id === mounted && triggerHandle() } }, 'Handle this'),
        UI.el('button', { class: 'bl-btn bl-btn-muted', type: 'button', 'aria-label': 'Hide chip',
          on: { click: () => { dismissed = id; refresh(); } } }, '×'));
      UI.mount(SLOT, bar);
    }
    return { ok: true, mounted: true, app: found.app, threadId: mounted };
  }
  let pending;
  function schedule() {
    if (!pending) pending = setTimeout(() => { pending = null; refresh(); }, 120);
  }
  new MutationObserver(schedule).observe(document.documentElement, { childList: true, subtree: true, attributes: true,
    attributeFilter: ['data-thread-ts', 'data-legacy-thread-id', 'hidden', 'aria-hidden'] });
  window.addEventListener('hashchange', schedule);
  window.navigation?.addEventListener('currententrychange', schedule);
  window.addEventListener('keydown', e => {
    if (e.isTrusted && !e.repeat && e.altKey && e.shiftKey && !e.ctrlKey && !e.metaKey && e.code === 'KeyH') {
      e.preventDefault();
      dismissed = null;
      if (refresh().mounted) triggerHandle();
    }
  }, true);
  globalThis.__blHandleThis = { refresh, detectThread, triggerHandle };
  refresh();
})();
