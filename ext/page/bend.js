// Applies his changes to this site. Chrome runs it only on sites he has changed, before anything of the page is drawn. What a
// change can do besides CSS is all in here: a step only names one of these, and none of them presses, fills in or sends anything.
(() => {
  if (globalThis.__blBend) return
  const HOST = 'bend:' + location.host
  const NOTES = 'bend-notes:' + location.host // in which kinds of pages each one fitted, and where an address was tried
  const root = document.documentElement
  const say = what => chrome.runtime.sendMessage({ bend: what })
  const all = (selector, from = document) => {
    try {
      return [...from.querySelectorAll(selector)]
    } catch {
      return []
    }
  }
  /** "/r/linux/comments/1abc/title" and its like are one kind of page. */
  const kind = () => location.pathname.split('/').filter(Boolean).map((s, i) => (i > 1 || s.length > 24 || /^\d+$|\d{2}/.test(s) ? '*' : s)).slice(0, 4).join('/')

  let kept = [] // as the worker left them for this site
  let notes = {}
  let trial = null // what he is looking at before he keeps it
  let hush = false // whether he looks at the page as it was
  const on = new Map() // id → { css, undo } of what is applied

  // ---- a sheet
  /** The worker's sheet is stronger than the page and can't be taken away by it, but comes too late for the first picture. */
  function bridge(css) {
    const sheet = new CSSStyleSheet()
    sheet.replaceSync(css)
    let needed = true
    // A page that sets its own sheets drops this one, and it is back before the next picture.
    ;(function put() {
      if (!needed) return
      if (!document.adoptedStyleSheets.includes(sheet)) document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet]
      requestAnimationFrame(put)
    })()
    return ok => {
      needed = false
      // Without the worker's, this one has to do.
      if (ok) document.adoptedStyleSheets = document.adoptedStyleSheets.filter(s => s !== sheet)
    }
  }
  let last = Promise.resolve() // one after the other, or a sheet is taken away before it is there
  const send = what => (last = last.then(() => say(what)).catch(() => {}))

  // ---- the steps
  const amount = text => {
    const m = String(text).replace(/(\d)[ ,'’](?=\d{3}\b)/g, '$1').match(/(-?\d+(?:\.\d+)?)\s*([kmb])?\b/i)
    return m ? m[1] * ({ k: 1e3, m: 1e6, b: 1e9 }[m[2]?.toLowerCase()] || 1) : NaN
  }
  const SPANS = { s: 1, m: 60, h: 3600, d: 86400, w: 604800, mo: 2629800, y: 31557600 }
  function moment(e) {
    const said = e.getAttribute('datetime') || e.querySelector('[datetime]')?.getAttribute('datetime') || e.getAttribute('title') || ''
    const at = Date.parse(said) || (/^\d{10}$/.test(said) && said * 1000)
    if (at) return at
    const text = e.textContent.trim().toLowerCase()
    const m = text.match(/(\d+|an?)\s*(mo|[smhdwy])[a-z]*\.?(\s+ago)?/)
    if (/^(just )?now/.test(text)) return Date.now()
    if (/yesterday/.test(text)) return Date.now() - 864e5
    return m && (m[3] || /^\d+\s*\w+$/.test(text)) ? Date.now() - (+m[1] || 1) * SPANS[m[2]] * 1000 : Date.parse(text)
  }
  const COPY = 'button{all:unset;font:12px/1 system-ui,sans-serif;padding:5px 9px;cursor:pointer;color:#fff;background:#333c;border-radius:3px}button:hover{background:#000}button:focus-visible{outline:2px solid #6af}'
  async function copy(e, button) {
    const text = e.tagName === 'PRE' ? e.textContent : e.innerText
    const done = await navigator.clipboard.writeText(text).then(() => true, () => {
      getSelection().selectAllChildren(e)
      return document.execCommand('copy')
    })
    button.textContent = done ? 'Copied' : 'Press Ctrl+C'
    setTimeout(() => (button.textContent = 'Copy'), 1500)
  }
  const leads = pairs => {
    const to = a => a.origin === location.origin && a.pathname === location.pathname && pairs.every(([k, v]) => new URLSearchParams(a.search).get(k) === v)
    const chosen = ([k, v]) => all(`select[name="${CSS.escape(k)}"] > option, input[type=radio][name="${CSS.escape(k)}"]`).some(o => o.value === v)
    return all('a[href]').some(to) || pairs.every(chosen)
  }
  /** Each is called again when the page grows, touches what it hasn't yet, and says in `undo` how to put that back. */
  const STEPS = {
    copy({ on }, had, undo) {
      for (const e of all(on)) {
        if (had.has(e) || !e.textContent.trim() || e.parentElement?.closest(on)) continue
        had.add(e)
        const host = document.createElement('span')
        host.style.cssText = 'all:initial;float:inline-end;position:sticky;inset-inline-end:0;top:0;z-index:1;margin:0 0 4px 8px'
        const inside = host.attachShadow({ mode: 'closed' })
        const button = document.createElement('button')
        const look = new CSSStyleSheet()
        look.replaceSync(COPY)
        inside.adoptedStyleSheets = [look]
        button.textContent = 'Copy'
        button.onclick = c => (c.preventDefault(), c.stopPropagation(), c.isTrusted && copy(e, button))
        inside.append(button)
        e.prepend(host)
        undo.push(() => host.remove())
      }
    },
    sort({ list, by, order }, had, undo) {
      for (const parent of all(list)) {
        const rows = [...parent.children]
        const value = row => {
          const e = row.matches(by) ? row : row.querySelector(by)
          return !e ? NaN : /est$/.test(order) && /^(new|old)/.test(order) ? moment(e) : /-/.test(order) ? e.textContent.trim() : amount(e.textContent)
        }
        const known = rows.map(row => [row, value(row)]).filter(([, v]) => typeof v === 'string' ? v : !Number.isNaN(v))
        const up = /^(oldest|lowest|a-z)$/.test(order) ? 1 : -1
        const right = known.toSorted(([, a], [, b]) => up * (typeof a === 'string' ? a.localeCompare(b, undefined, { numeric: true }) : a - b)).map(([row]) => row)
        if (right.every((row, i) => row === known[i][0])) continue
        if (!had.has(parent)) {
          had.add(parent)
          undo.push(() => rows.forEach(row => row.parentNode === parent && parent.append(row)))
        }
        // What has no value, such as a heading, stays where it is.
        const places = known.map(([row]) => {
          const mark = document.createComment('')
          row.before(mark)
          return mark
        })
        places.forEach((mark, i) => mark.replaceWith(right[i]))
      }
    },
    open({ on }, had, undo) {
      for (const e of all(on)) {
        if (had.has(e) || e.tagName !== 'DETAILS') continue
        had.add(e) // only once, so that he can close it
        if (e.open) continue
        e.open = true
        undo.push(() => (e.open = false))
      }
    },
    tab({ on }, had, undo) {
      for (const e of all(on)) {
        if (had.has(e) || e.tagName !== 'A' || !/^https?:$/.test(e.protocol)) continue
        had.add(e)
        const was = [e.target, e.rel]
        Object.assign(e, { target: '_blank', rel: 'noopener' })
        undo.push(() => ([e.target, e.rel] = was))
      }
    },
    /** Goes only where the page itself has a link to, so nobody can put a sign-out or a delete in it. */
    address({ set }, had, undo, id) {
      const pairs = Object.entries(set)
      const now = new URL(location.href)
      if (had.has(root) || pairs.some(([k]) => now.searchParams.has(k))) return
      const mine = ((notes[id] ??= {}).ways ??= {})
      const way = kind() + '?' + new URLSearchParams(set)
      if (!mine[way] && !leads(pairs)) return
      had.add(root)
      // A site that takes it out of the address again would go round for ever.
      if (Date.now() - (mine[way] || 0) < 5000) return
      mine[way] = Date.now()
      pairs.forEach(([k, v]) => now.searchParams.set(k, v))
      chrome.storage.local.set({ [NOTES]: notes }).then(() => location.replace(now))
    },
  }
  let watching = null
  let soon = 0
  function run() {
    soon = 0
    for (const [id, a] of on) for (const [i, step] of a.steps.entries()) STEPS[step.do]?.(step, (a.had[i] ??= new WeakSet()), a.undo, id)
    watching?.takeRecords() // what these did themselves
  }
  function follow() {
    const some = [...on.values()].some(a => a.steps.length)
    if (!some) return watching?.disconnect(), (watching = null)
    run()
    if (watching) return
    watching = new MutationObserver(() => (soon ||= setTimeout(run, 80)))
    watching.observe(root, { childList: true, subtree: true })
  }

  // ---- what is on
  const here = c => location.pathname.startsWith(c.path || '')
  function wanted() {
    if (hush) return []
    const rest = kept.filter(c => here(c) && c.id !== trial?.id)
    return trial ? [...rest, trial] : rest
  }
  function set(early = false) {
    const want = new Map(wanted().map(c => [c.id, c]))
    const same = (a, c) => c && a.css === c.css && JSON.stringify(a.steps) === JSON.stringify(c.steps)
    for (const [id, a] of on) {
      if (same(a, want.get(id))) continue
      on.delete(id)
      a.undo.reverse().forEach(f => f())
      if (a.css) send({ less: a.css })
    }
    for (const [id, { css, steps }] of want) {
      if (on.has(id)) continue
      on.set(id, { css, steps, had: [], undo: [] })
      if (!css) continue
      const done = early && bridge(css)
      send({ more: css }).then(ok => done && done(ok))
    }
    if (document.readyState !== 'loading') follow()
    // Where the address is known to work it needs nothing of the page.
    else for (const c of want.values()) for (const s of c.steps) if (s.do === 'address' && notes[c.id]?.ways?.[kind() + '?' + new URLSearchParams(s.set)]) STEPS.address(s, new WeakSet(), [], c.id)
    return last
  }
  async function load(early) {
    const got = await chrome.storage.local.get([HOST, NOTES])
    kept = got[HOST] || []
    notes = got[NOTES] || {}
    set(early)
  }

  // ---- whether it still fits
  /** Only on a kind of page where it fitted before. Something that is merely not there today does no harm, so that isn't enough:
   *  what it was for has to be there under another name, or the page has to be another one altogether. */
  async function check(again) {
    for (const c of kept) if (!c.marks && on.has(c.id) && !again) {
      await say({ look: true })
      const { fits, ...marks } = globalThis.__blLook.marks(c.selectors, c.steps)
      if (fits) await say({ marks: { id: c.id, marks: { ...marks, kind: kind() } } })
    }
    const mine = kept.filter(c => on.has(c.id) && c.id !== trial?.id && c.marks?.needs?.length)
    if (!mine.length) return
    const k = kind()
    let wrote = false
    let wait = false
    for (const c of mine) {
      const seen = ((notes[c.id] ??= {}).seen ??= {})
      const there = c.marks.needs.map(n => all(n.bare).length > 0)
      const had = seen[k] || (c.marks.kind === k ? there.map(() => true) : there)
      const gone = c.marks.needs.filter((n, i) => had[i] && !there[i])
      const now = there.map((t, i) => t || had[i])
      if (JSON.stringify(seen[k]) !== JSON.stringify(now)) (seen[k] = now), (wrote = true)
      if (!gone.length) continue
      if (!again) {
        wait = true
        continue
      }
      await say({ look: true })
      const look = globalThis.__blLook
      if (!look) return
      const mend = gone.map(n => [n.selector, look.twin(n)]).filter(([, t]) => t)
      if (!mend.length && (there.some(Boolean) || !look.rebuilt(c.marks.bones))) continue
      delete notes[c.id]
      wrote = true
      await say({ broken: { id: c.id, mend: mend.length === gone.length ? mend : [] } })
    }
    if (wrote) await chrome.storage.local.set({ [NOTES]: notes })
    // Much of a page comes late. What isn't there after that long isn't late.
    if (wait) setTimeout(check, 5000, true)
  }

  // ---- from the panel, and from the worker by way of the store
  const answers = {
    /** Shows a change he hasn't kept, and says what it fits and how to know that again. */
    async trial(c) {
      const same = trial && c && trial.id === c.id && trial.css === c.css && JSON.stringify(trial.steps) === JSON.stringify(c.steps)
      hush = false
      if (same) return set(), trial.marks
      trial = c && { id: c.id, css: '', steps: [] }
      await set()
      if (!c) return null
      await say({ look: true })
      // Measured on the page as it was: what is hidden has no place and no size.
      const marks = { ...globalThis.__blLook.marks(c.selectors, c.steps), kind: kind() }
      const at = new URLSearchParams(location.search)
      for (const s of c.steps) if (s.do === 'address' && (Object.entries(s.set).every(([k, v]) => at.get(k) === v) || leads(Object.entries(s.set)))) marks.fits++
      trial = { id: c.id, css: c.css, steps: c.steps, marks }
      await set()
      return marks
    },
    before: yes => ((hush = yes), set(), true),
    kept: list => ((kept = list), set(), true),
    async outline(id) {
      const was = [trial, hush]
      // As it is without the one that is being changed, or the model sees what that has done and does it twice.
      if (id) {
        trial = { id, css: '', steps: [] }
        await set()
      }
      await say({ look: true })
      const text = globalThis.__blLook.outline()
      ;[trial, hush] = was
      await set()
      return text
    },
  }
  chrome.runtime.onMessage.addListener((m, from, answer) => {
    const [what, arg] = Object.entries(m?.bend || {})[0] || []
    if (from.id !== chrome.runtime.id || !answers[what]) return
    Promise.resolve(answers[what](arg)).then(ok => answer({ ok }), e => answer({ error: e.message }))
    return true
  })
  // What he only looks at goes when the panel does.
  chrome.runtime.onConnect.addListener(port => port.name === 'bend' && port.onDisconnect.addListener(() => answers.trial(null)))
  // Pages that change without loading.
  let path = location.pathname
  globalThis.navigation?.addEventListener('currententrychange', () => {
    if (path === location.pathname) return
    path = location.pathname
    set()
  })

  // Back to a page that Chrome kept: he may have turned something on or off since.
  addEventListener('pageshow', e => e.persisted && load())

  globalThis.__blBend = true
  if (document.readyState !== 'loading') return load(), void setTimeout(check, 2500)
  // Nothing is drawn until the change is there, which takes some milliseconds. Never longer than this, whatever happens.
  root.style.setProperty('visibility', 'hidden', 'important')
  const free = () => {
    root.style.removeProperty('visibility')
    if (!root.getAttribute('style')) root.removeAttribute('style')
  }
  const late = setTimeout(free, 400)
  load(true).catch(() => {}).then(() => (clearTimeout(late), free()))
  addEventListener('DOMContentLoaded', follow)
  addEventListener('load', () => setTimeout(check, 2500))
})()
