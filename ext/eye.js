// "Tell me when": he points at something on a page, reads what he will hear of, and presses Watch. Loaded only when he asks for it.
(() => {
  const how = globalThis.__blEyeHow
  globalThis.__blEyeHow = ''
  if (globalThis.__blEye) return globalThis.__blEye(how)
  const UI = globalThis.__blUI
  if (!UI) return
  const [FRAME, CARD] = ['eye-frame', 'eye-card']
  UI.addSheet(`
.bl-eye-box { position: fixed; pointer-events: none; border: 2px solid #2563eb; background: rgba(37, 99, 235, 0.1); border-radius: 3px; }
.bl-eye-bar { position: fixed; top: 10px; left: 50%; transform: translateX(-50%); pointer-events: auto; background: var(--bl-bg); color: var(--bl-fg); border: 1px solid var(--bl-border); border-radius: 4px; box-shadow: var(--bl-shadow); padding: 5px 6px 5px 11px; display: flex; align-items: center; gap: 10px; font-size: 12px; white-space: nowrap; }
.bl-eye-now { font-size: 17px; font-weight: 600; line-height: 1.3; overflow-wrap: anywhere; display: -webkit-box; -webkit-line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden; }
.bl-eye-now.long { font-size: 13px; font-weight: 400; }
.bl-eye-says { font-size: 12px; color: var(--bl-muted); min-height: 2.7em; overflow-wrap: anywhere; }
.bl-eye-says.bad { color: var(--bl-danger); }
.bl-eye-when { display: grid; gap: 7px; border: 0; margin: 0; padding: 0; font-size: 13px; }
.bl-eye-when label { display: flex; gap: 7px; align-items: center; min-height: 26px; cursor: pointer; }
.bl-eye-when input[type=radio] { accent-color: var(--bl-accent); margin: 0; }
.bl-eye-when .bl-input { flex: 1; min-width: 0; width: 0; }
.bl-card .bl-row.end { justify-content: flex-end; flex-wrap: wrap; }
.bl-btn[disabled] { opacity: 0.5; cursor: default; }
`)
  const { el } = UI
  /** What stands around it and says more than it does. */
  const wider = e => {
    let up = e.parentElement
    const lines = e => says(e).split('\n').filter(l => l.trim()).length
    while (up && up !== document.body && lines(up) <= lines(e)) up = up.parentElement
    return up && up !== document.body ? up : null
  }
  const button = (text, click, kind = '') => el('button', { class: `bl-btn ${kind}`, type: 'button', on: { click } }, text)
  const ask = (eye, more) => new Promise(done => {
    try {
      chrome.runtime.sendMessage({ eye, ...more }, r => done(chrome.runtime.lastError || !r ? { error: 'Bloodline can’t be reached. Load this page again, then try once more.' } : r))
    } catch {
      done({ error: 'The panel was updated. Load this page again, then try once more.' })
    }
  })

  // ---- pointing
  let on = null // what is framed now
  let box = null
  const says = e => (e.innerText || e.value || '').trim()
  const frame = () => {
    const r = on?.isConnected && on.getBoundingClientRect()
    if (!box) return
    box.style.display = r ? '' : 'none'
    if (r) Object.assign(box.style, { left: `${r.left - 3}px`, top: `${r.top - 3}px`, width: `${r.width + 6}px`, height: `${r.height + 6}px` })
  }
  const at = (x, y) => {
    let e = document.elementFromPoint(x, y)
    while (e?.shadowRoot?.elementFromPoint(x, y) && e.shadowRoot.elementFromPoint(x, y) !== e) e = e.shadowRoot.elementFromPoint(x, y)
    return filled(e)
  }
  /** The smallest thing around it that says something. */
  const filled = e => {
    while (e && e !== document.body && !says(e)) e = e.parentElement || e.getRootNode().host
    return e && e !== document.body && e !== document.documentElement ? e : null
  }
  const move = e => {
    const next = at(e.clientX, e.clientY)
    if (next) on = next
    frame()
  }
  const stop = e => (e.preventDefault(), e.stopImmediatePropagation())
  const ours = e => {
    const r = UI.getSlot(FRAME)?.lastChild.getBoundingClientRect()
    return r && e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom
  }
  const click = e => {
    if (!e.isTrusted || ours(e)) return
    stop(e)
    // The page gets nothing of this press, neither the start nor the end of it.
    if (e.type !== 'click') return
    const picked = at(e.clientX, e.clientY) || on
    if (picked) take(picked, '')
  }
  const key = e => e.isTrusted && e.key === 'Escape' && (stop(e), end())
  const PRESS = ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click']
  const hear = f => {
    for (const p of PRESS) window[f](p, click, true)
    window[f]('pointermove', move, true)
    window[f]('scroll', frame, true)
    window[f]('keydown', key, true)
  }
  const unpoint = () => {
    hear('removeEventListener')
    UI.unmount(FRAME)
    box = null
  }
  const point = () => {
    end()
    on = null
    const wrap = el('div')
    box = el('div', { class: 'bl-eye-box' })
    box.style.display = 'none'
    const bar = el('div', { class: 'bl-eye-bar', role: 'status' })
    bar.append(el('span', null, 'Point at what you want to hear of'), button('Cancel', () => end(), 'bl-btn-muted'))
    wrap.append(box, bar)
    UI.mount(FRAME, wrap)
    hear('addEventListener')
  }

  // ---- what he will hear of
  let turn = 0
  const outside = e => e.isTrusted && e.key === 'Escape' && UI.has(CARD) && (stop(e), end())
  const end = () => {
    turn++
    unpoint()
    UI.unmount(CARD)
    window.removeEventListener('keydown', outside, true)
  }
  const card = (near, ...rows) => {
    const c = el('div', { class: 'bl-card', role: 'dialog', 'aria-label': 'Tell me when' })
    const head = el('div', { class: 'bl-row bl-between' })
    const close = button('×', () => end(), 'bl-btn-muted')
    close.setAttribute('aria-label', 'Close')
    head.append(el('span', { class: 'bl-title' }, 'Tell me when'), close)
    c.append(head, ...rows.filter(Boolean))
    UI.mount(CARD, c)
    const r = c.getBoundingClientRect()
    const to = UI.placeAvoiding(r.width, r.height, [near])
    Object.assign(c.style, { left: `${to.left}px`, top: `${to.top}px` })
    return c
  }
  const row = (...kids) => {
    const r = el('div', { class: 'bl-row end' })
    r.append(...kids.filter(Boolean))
    return r
  }
  const words = (text, bad) => el('div', { class: `bl-eye-says${bad ? ' bad' : ''}`, role: 'status' }, text)

  async function take(e, part) {
    const near = part ? getSelection().getRangeAt(0).getBoundingClientRect() : e.getBoundingClientRect()
    // Read before anything of ours is on the page.
    const html = __blEyeRead(e)
    end()
    const mine = ++turn
    window.addEventListener('keydown', outside, true)
    card(near, words('Reading it…'))
    const { ok: got, error } = await ask('propose', { html, part })
    if (mine !== turn) return
    if (error) return void card(near, words(error, true), row(button('Point again', point)))
    const go = button('Watch', () => watch(), 'bl-btn-primary')
    const more = !part && got.kind !== 'area' && wider(e)
    const when = el('fieldset', { class: 'bl-eye-when', 'aria-label': 'Tell me' })
    const choices = got.offers.map(({ is, words, than }, i) => {
      const one = el('label')
      const dot = el('input', { type: 'radio', name: 'bl-eye-when' })
      dot.checked = !i
      one.append(dot, el('span', null, words.replace(/^when /, '')))
      const limit = than !== null && el('input', { class: 'bl-input', type: 'text', 'aria-label': words, spellcheck: 'false' })
      if (limit) {
        limit.value = than
        limit.addEventListener('focus', () => (dot.checked = true))
        dot.addEventListener('change', () => dot.checked && limit.focus())
        one.append(limit)
      }
      when.append(one)
      return { is, dot, limit }
    })
    // What he types here is not for the page.
    for (const k of ['keydown', 'keyup', 'keypress']) when.addEventListener(k, e => {
      e.stopPropagation()
      if (k === 'keydown' && e.isTrusted && !e.isComposing && e.key === 'Enter') e.preventDefault(), watch()
      if (k === 'keydown' && e.isTrusted && e.key === 'Escape') end()
    })
    const wrong = words('', true)
    wrong.hidden = true
    card(near, el('div', { class: `bl-eye-now${got.shown.length > 40 ? ' long' : ''}` }, got.shown), when, wrong, row(more && button('More around it', () => take(more, ''), 'bl-btn-muted'), go))
    choices[0].limit ? (choices[0].limit.focus(), choices[0].limit.select()) : choices[0].dot.focus()

    let sent = false
    async function watch() {
      if (sent) return
      sent = true
      const { is, limit } = choices.find(c => c.dot.checked)
      const watch = { url: location.href, title: got.title, name: got.name, place: got.place, kind: got.kind, value: got.value, is, than: limit ? limit.value : '' }
      go.disabled = true
      go.textContent = 'Looking at it once without you…'
      const { ok: w, error } = await ask('put', { watch })
      if (mine !== turn) return
      if (!error) return said(w)
      sent = go.disabled = wrong.hidden = false
      go.textContent = 'Watch'
      wrong.textContent = error
      limit && limit.focus()
    }
    function said(w) {
      const drop = button('Don’t watch', async () => (await ask('drop', { id: w.id }), end(), UI.toast('Not watched.')))
      const site = location.hostname.replace(/^www\./, '')
      const lend = w.login || w.lost?.code === 'refused' ? null : button(`Use my sign-in for ${site}`, async () => {
        card(near, words('Looking at it with your sign-in…'))
        const { ok, error } = await ask('login', { id: w.id })
        if (mine === turn) error ? card(near, words(error, true), row(drop, button('Leave it so', () => end()))) : said(ok)
      }, 'bl-btn-primary')
      if (w.lost) {
        const more = w.lost.code === 'sign-in' || w.lost.code === 'missing' ? ' With your sign-in it may be there. Each look then uses it, and only reads.' : ' It is tried again later.'
        return void card(near, words(w.lost.why.replace('any more', 'when nobody is signed in') + (lend ? more : ''), true), row(drop, ['sign-in', 'missing'].includes(w.lost.code) ? lend : button('Try later', () => end())))
      }
      if (w.note) return void card(near, words(`${w.note} ${lend ? 'With your sign-in it may be the same.' : ''}`, true), row(drop, button('Watch that', () => end()), lend))
      const next = Math.round((w.next - Date.now() / 1000) / 60)
      card(near, el('div', { class: 'bl-eye-now long' }, `You hear ${w.words}${w.holds ? '. It is so already, so you hear when it is so again' : ''}.`), words(`Seen without you: ${w.value}. The next look is in about ${next < 90 ? `${Math.max(5, Math.round(next / 5) * 5)} minutes` : `${Math.round(next / 60)} hours`}. You find it in the panel under Watched pages.`), row(button('Done', () => end(), 'bl-btn-primary')))
      setTimeout(() => mine === turn && end(), 12_000)
    }
  }

  globalThis.__blEye = how => {
    if (how === 'selection') {
      const s = getSelection()
      const part = s.toString().trim()
      if (part && s.rangeCount) {
        const n = s.getRangeAt(0).commonAncestorContainer
        return void take(n.nodeType === 1 ? n : n.parentElement, part)
      }
    }
    const e = how === 'here' && globalThis.__blAt?.isConnected && filled(globalThis.__blAt)
    e ? take(e, '') : UI.has(FRAME) ? end() : point()
  }
  globalThis.__blEye(how)
})()
