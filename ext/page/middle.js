// Notices in the Bloodline browser that he leaves a page halfway: an article, a form, a video. It writes down which page and how far,
// never a word of it nor of what he typed, and only in this browser. It looks when he turns away, and does nothing in between.
(() => {
  if (globalThis.__blMiddle || chrome.extension.inIncognitoContext) return
  globalThis.__blMiddle = true
  const [LONG, VIDEO, READ] = [3000, 120, 8000] // letters, seconds, and milliseconds before his eyes
  const name = () => 'home:page:' + (/#[/!]/.test(location.href) ? location.href : location.href.split('#')[0])
  let at = name()
  let since = document.visibilityState === 'visible' ? performance.now() : 0
  let looked = 0
  let typed = new Set()
  let sent = false

  // ---- how far he is
  const FIELD = 'textarea, select, input:not([type=password], [type=hidden], [type=search], [type=submit], [type=button], [type=reset], [type=image], [type=file])'
  // Chrome doesn't bring back what a page asks it not to keep.
  const kept = e => e.matches(FIELD) && !/^(off|one-time-code|cc-|current-password|new-password)/.test(e.autocomplete) && (e.form?.autocomplete !== 'off' || e.autocomplete === 'on')
  const full = e => (/^(checkbox|radio)$/.test(e.type) ? e.checked : e.value.trim() !== '')
  function form() {
    const mine = [...typed].filter(e => e.isConnected && full(e))
    if (sent || !mine.length || (mine.length < 2 && mine[0].value.length < 40)) return null
    const all = [...(mine[0].form || document).querySelectorAll(FIELD)].filter(e => e.checkVisibility())
    // Of radio buttons with one name one is enough.
    const one = es => new Set(es.map(e => (e.type === 'radio' ? e.name : e))).size
    return { kind: 'form', part: one(all.filter(full)), of: one(all) }
  }
  function video() {
    const [v] = [...document.querySelectorAll('video')].filter(v => v.duration > VIDEO && v.duration < 86400 && !v.loop && v.checkVisibility()).sort((a, b) => b.currentTime - a.currentTime)
    if (!v || v.currentTime < 20) return null
    return { kind: 'video', part: Math.floor(v.currentTime), of: Math.floor(v.duration), over: v.ended || v.currentTime > v.duration * 0.95 }
  }
  let text = null // the piece of the page that is read, or false
  function find() {
    const letters = e => [...e.querySelectorAll('p')].reduce((n, p) => n + p.textContent.length, 0)
    const all = [...document.querySelectorAll('article')]
    const found = all.length ? all.map(e => [letters(e), e]).sort((a, b) => b[0] - a[0])[0][1] : document.querySelector('main') || document.body
    // A list of many short ones is no article.
    return found && letters(found) >= LONG ? found : false
  }
  function read() {
    if (scrollY < innerHeight * 0.6 || looked < READ) return null
    text = text?.isConnected ? text : find()
    if (!text) return null
    const r = text.getBoundingClientRect()
    const part = (innerHeight - r.top) / r.height
    return part < 0.1 ? null : { kind: 'read', part: Math.round(part * 100), of: 100, over: part > 0.93 }
  }
  function note() {
    if (since) looked += performance.now() - since
    since = document.visibilityState === 'visible' ? performance.now() : 0
    try {
      const now = form() || video() || read()
      if (now?.over) chrome.storage.local.remove(at)
      else if (now) chrome.storage.local.set({ [at]: { ...now, url: at.slice(10), title: document.title.slice(0, 200), at: Date.now() / 1000 } })
    } catch {} // the panel was updated under this page
  }
  document.addEventListener('visibilitychange', () => (document.visibilityState === 'visible' ? (since = performance.now()) : note()))
  addEventListener('pagehide', note)
  document.addEventListener('input', e => {
    const field = e.composedPath()[0]
    if (e.isTrusted && field.matches && kept(field)) typed.add(field), (sent = false)
  }, { capture: true, passive: true })
  document.addEventListener('submit', () => ((sent = true), chrome.storage.local.remove(at)), true)
  // A page that goes on to another without loading. What he typed belongs to the one before.
  navigation?.addEventListener('navigate', e => {
    if (e.hashChange || !e.destination.sameDocument) return
    note()
    queueMicrotask(() => ([at, looked, typed, text, sent] = [name(), 0, new Set(), null, false]))
  })

  // ---- back to the place, when he came from the first page
  chrome.storage.local.get(at).then(({ [at]: was }) => {
    if (!was?.go || Date.now() - was.go > 60_000) return
    chrome.storage.local.set({ [at]: { ...was, go: undefined } })
    let his = false
    for (const what of ['wheel', 'keydown', 'pointerdown']) addEventListener(what, () => (his = true), { once: true, passive: true, capture: true })
    if (was.kind === 'video') {
      const seek = () => {
        const v = [...document.querySelectorAll('video')].find(v => Math.abs(v.duration - was.of) < 2)
        if (v && !his && Math.abs(v.currentTime - was.part) > 5) v.currentTime = was.part
        return !!v
      }
      let tries = 0
      const wait = setInterval(() => (his || seek() || ++tries > 60) && clearInterval(wait), 250)
    } else if (was.kind === 'read') {
      const go = () => {
        text = find()
        if (his || !text) return
        const r = text.getBoundingClientRect()
        scrollTo(0, scrollY + r.top + (r.height * was.part) / 100 - innerHeight)
      }
      go()
      // Pictures that come late push the text down.
      if (document.readyState !== 'complete') addEventListener('load', () => setTimeout(go))
      setTimeout(go, 1200)
    }
  }, () => {})
})()
