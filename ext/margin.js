// The keys for marks and the reading view, and a look whether this page has marks. Runs in every page, so it is small: the rest is
// page/margin.js and page/reading.js, which come with the first mark. The worker imports this file too, for `address`.
;(() => {
  const M = (globalThis.__blMargin ??= {})
  if (M.address) return
  const TRACK = /^(utm_\w+|fbclid|gclid|dclid|msclkid|mc_cid|mc_eid|igshid|ref_src|spm|_ga|_gl|yclid)$/i
  // What signs him in doesn't say which page it is, and must not be kept.
  const SECRET = /^(token|api_?key|secret|auth|password|passwd|session(_?id)?|sid|access_token|id_token|refresh_token|sig|signature|jwt)$/i
  /** Which page this is, whatever way he came to it. "" for what isn't on the web. */
  M.address = raw => {
    const u = URL.parse(raw)
    if (!u || !/^https?:$/.test(u.protocol)) return ''
    u.username = u.password = ''
    const gone = [...u.searchParams.keys()].filter(k => TRACK.test(k) || SECRET.test(k))
    gone.forEach(k => u.searchParams.delete(k))
    // Some sites have all of their pages behind the #.
    if (!/^#!?[^:]*\//.test(u.hash) || /access_token=|id_token=/.test(u.hash)) u.hash = ''
    return u.href.replace(/[?#]$/, '')
  }
  if (!globalThis.document || !/^https?:$/.test(location.protocol)) return

  /** Marks, or opens the reading view, once the code for that is here. */
  M.do = what => {
    if (M.run && (what !== 'read' || M.read)) return void M.run(what)
    M.next = what
    // Fails when the extension was updated under this page. It works again once he has loaded the page anew.
    try { chrome.runtime.sendMessage({ margin: 'load', read: what === 'read' }).catch(() => {}) } catch {}
  }
  const KEYS = { KeyR: 'read', KeyM: 'mark', KeyN: 'note' }
  // This is here before any script of the page, so no page can read along.
  addEventListener('keydown', e => {
    if (!e.isTrusted) return
    // While he writes a note or reads, the page's own keys are quiet.
    if (M.key?.(e)) return e.stopImmediatePropagation()
    if (!e.altKey || !e.shiftKey || e.ctrlKey || e.metaKey || !KEYS[e.code]) return
    e.preventDefault()
    e.stopImmediatePropagation()
    if (!e.repeat) M.do(KEYS[e.code])
  }, true)
  for (const type of ['keyup', 'keypress']) addEventListener(type, e => M.writing?.() && e.stopImmediatePropagation(), true)
  // What `M.do('mark')` marks when nothing is selected.
  addEventListener('pointermove', e => (M.at = [e.clientX, e.clientY]), { passive: true, capture: true })

  let page = ''
  async function look() {
    const now = M.address(location.href)
    if (now === page) return
    page = now
    const { ['mark:' + now]: kept } = await chrome.storage.local.get('mark:' + now)
    if (now === page) has(kept?.is || [])
  }
  const has = marks => {
    M.marks = marks
    if (M.run || marks.length) M.do('show')
  }
  document.readyState === 'loading' ? addEventListener('DOMContentLoaded', look, { once: true }) : look()
  globalThis.navigation?.addEventListener('currententrychange', look)
  // From the worker. If this listened to the store, every letter he writes in the panel would come to every page.
  chrome.runtime.onMessage.addListener(m => { if (m.marks && m.of === page) has(m.marks) })
})()
