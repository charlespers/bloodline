// Injected into the chosen main document only. Page handlers (even autosave)
// never see a click, focus, input event or DOM change from us.
(() => {
  if (globalThis.__blLoan) return
  globalThis.__blLoan = true
  chrome.runtime.onConnect.addListener(port => {
    if (port.name !== 'loan' || port.sender?.id !== chrome.runtime.id ||
        !port.sender.url?.startsWith(chrome.runtime.getURL('task.html'))) return
    if (globalThis.__blReclaim) return port.disconnect()
    const url = location.href
    const abort = new AbortController()
    let observer, timer, begun = false
    const finish = reply => {
      if (abort.signal.aborted) return
      abort.abort()
      observer?.disconnect()
      clearTimeout(timer)
      delete globalThis.__blReclaim
      if (reply) port.postMessage(reply)
    }
    const stop = globalThis.__blReclaim = () => finish({ stopped: true })
    const valid = () => location.href === url && !document.hidden && document.activeElement?.tagName !== 'IFRAME'
    port.onDisconnect.addListener(() => finish())
    const listen = (on, type, run) => on.addEventListener(type, run, { capture: true, passive: true, signal: abort.signal })
    for (const type of ['pointerdown', 'keydown', 'wheel', 'pagehide', 'popstate', 'hashchange', 'visibilitychange'])
      listen(window, type, e => e.isTrusted && stop())
    listen(window, 'pointermove', e => begun && e.isTrusted && (e.movementX || e.movementY) && stop())
    listen(window, 'focus', e => e.isTrusted && e.target instanceof HTMLIFrameElement && stop())
    listen(window, 'blur', e => begun && e.isTrusted && e.target === window && stop())
    if (window.navigation) listen(window.navigation, 'navigate', stop)
    timer = setTimeout(stop, 300_000)
    port.postMessage({ armed: true })

    const visible = el => {
      if (!el.isConnected || el.closest('[inert],[aria-hidden=true]') ||
          !el.checkVisibility({ visibilityProperty: true, opacityProperty: true })) return false
      const r = el.getBoundingClientRect()
      const x = Math.max(0,r.left), y = Math.max(0,r.top), right = Math.min(innerWidth,r.right), bottom = Math.min(innerHeight,r.bottom)
      return right > x && bottom > y && el.contains(document.elementFromPoint((x+right)/2,(y+bottom)/2))
    }
    function form() {
      let checked = 0
      const issues = []
      for (const el of document.querySelectorAll('input,select,textarea')) {
        if (!el.willValidate || !visible(el) || /^(hidden|password|file|submit|image)$/i.test(el.type) ||
            /password|one-time-code|cc-/i.test(el.autocomplete)) continue
        checked++
        // checkValidity would dispatch an invalid event. No values leave the field.
        if (el.validity.valid) continue
        const tag = [...el.labels || []].find(visible)
        const label = tag && [...tag.childNodes].filter(n => n.nodeType === Node.TEXT_NODE)
          .map(n => n.data).join(' ').trim().replace(/\s+/g,' ').slice(0,70)
        issues.push((label || 'Field ' + checked) + (el.validity.valueMissing ? ': missing' : ': invalid'))
      }
      if (!checked) return finish({ error: 'No ordinary fields in view.' })
      finish({ text: ['Checked: ' + checked + '. Missing or invalid: ' + issues.length + '.', ...issues.slice(0,30),
        ...(issues.length > 30 ? ['Only the first 30 are shown.'] : [])].join('\n') })
    }
    function read(words, wait) {
      const text = el => el.innerText?.trim().replace(/\s+/g,' ') || ''
      const matches = []
      const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT)
      for (let n; (n = walker.nextNode()); ) {
        if (!n.data.toLowerCase().includes(words)) continue
        const el = n.parentElement
        if (!(el instanceof HTMLElement) || el.isContentEditable || el.closest('textarea,select,button,script,style') || !visible(el)) continue
        const row = el.closest('p,li,tr,output,[role=status],[role=alert]') || el
        if (!matches.includes(row)) matches.push(row)
        if (matches.length > 1) break
      }
      if (matches.length !== 1) return finish({ error: 'Choose words from just one visible line.' })
      const row = matches[0]
      const line = () => {
        const s = text(row)
        return valid() && visible(row) && !row.isContentEditable && !row.querySelector('input,textarea,select,[contenteditable]') &&
          s.length <= 240 && s.toLowerCase().includes(words) && s
      }
      const before = line()
      if (!before) return finish({ error: 'Choose a short line without form fields.' })
      if (!wait) return finish({ text: before })
      observer = new MutationObserver(() => {
        const now = line()
        if (!now) stop()
        else if (before !== now) finish({ text: now })
      })
      observer.observe(row, { childList: true, subtree: true, characterData: true })
      // A removed row never gets another change of its own.
      const lost = new MutationObserver(() => { if (!row.isConnected) stop() })
      lost.observe(document, { childList: true, subtree: true })
      abort.signal.addEventListener('abort', () => lost.disconnect())
      port.postMessage({ waiting: true })
    }
    port.onMessage.addListener(({ mode, words, href }) => {
      if (begun || abort.signal.aborted || href !== url || !valid()) return stop()
      begun = true
      clearTimeout(timer)
      timer = setTimeout(() => finish({ timeout: true }), 300_000)
      try {
        if (mode === 'form') form()
        else if (words && ['line','wait'].includes(mode)) read(words.trim().toLowerCase(), mode === 'wait')
        else stop()
      } catch { stop() }
    })
  })
})()
