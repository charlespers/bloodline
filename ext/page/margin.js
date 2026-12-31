// Marks on a page: finding their words again, showing them, making new ones. The page itself isn't changed: Chrome paints the
// words (CSS.highlights), so nothing breaks in a page that draws itself anew.
;(() => {
  const M = globalThis.__blMargin
  if (!M || M.run) return

  // ---- the page as text
  const SKIP = /^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|TEXTAREA|SELECT|OPTION|IFRAME|OBJECT|CANVAS|AUDIO|VIDEO|SVG|HEAD)$/i
  const INLINE = /^(A|ABBR|B|BDI|BDO|CITE|CODE|DATA|DEL|DFN|EM|FONT|I|INS|KBD|LABEL|MARK|Q|RUBY|S|SAMP|SMALL|SPAN|STRONG|SUB|SUP|TIME|TT|U|VAR|WBR)$/
  const DROP = /[\u00ad\u200b-\u200f\u2060\ufeff]/
  const clean = (s, pre) => s.replace(/[\u00ad\u200b-\u200f\u2060\ufeff]+/g, '').replace(/\s+/g, w => (pre && w.includes('\n') ? '\n' : ' '))
  /** The same letter for what only looks different. Never another length, so that places stay. */
  const fold = s => {
    const same = s.replace(/[‘’‚‛′]/g, "'").replace(/[“”„‟″«»]/g, '"').replace(/[‐‑‒–—−]/g, '-').replace(/\s/g, ' ')
    const low = same.toLowerCase()
    return low.length === same.length ? low : same
  }
  /** { text, low, spots }: what can be read under `root`, and which node each piece comes from. */
  M.index = root => {
    const spots = [] // [node, where it begins in the text]
    const parts = []
    let at = 0
    let gap = ''
    let end = ''
    const put = s => (parts.push(s), (at += s.length), (end = s.at(-1)))
    const walk = (node, pre) => {
      for (let n = node.firstChild; n; n = n.nextSibling) {
        if (n.nodeType === 3) {
          let s = clean(n.data, pre)
          if (gap || !at || /\s/.test(end)) s = s.replace(/^\s+/, '')
          if (!s) {
            if (n.data && !gap && at && !/\s/.test(end)) put(' ')
            continue
          }
          if (gap && at) put(gap)
          gap = ''
          spots.push([n, at])
          put(s)
        } else if (n.nodeType === 1 && !SKIP.test(n.tagName)) {
          const block = !INLINE.test(n.tagName)
          if (block) gap = '\n'
          walk(n, pre || n.tagName === 'PRE')
          if (block) gap = '\n'
        }
      }
    }
    walk(root, false)
    const text = parts.join('')
    return { text, low: fold(text), spots, root }
  }
  /** The place in the page of a place in the text. `last`: of the letter before it. */
  function spot(idx, at, last) {
    let [a, b] = [0, idx.spots.length - 1]
    while (a < b) {
      const m = (a + b + 1) >> 1
      if (last ? idx.spots[m][1] < at : idx.spots[m][1] <= at) a = m
      else b = m - 1
    }
    const [node, from] = idx.spots[a]
    // Counted as `clean` did.
    let left = at - from
    let space = /\s/.test(idx.text[from - 1] ?? ' ')
    let i = 0
    for (; i < node.length && (left > 0 || (!last && left === 0 && (DROP.test(node.data[i]) || (space && /\s/.test(node.data[i]))))); i++) {
      const c = node.data[i]
      if (DROP.test(c)) continue
      if (/\s/.test(c)) {
        if (!space) left--
        space = true
      } else {
        left--
        space = false
      }
    }
    return [node, i]
  }
  const range = (idx, from, to) => {
    const r = document.createRange()
    r.setStart(...spot(idx, from, false))
    r.setEnd(...spot(idx, to, true))
    return r
  }
  /** The place in the text of a place in the page. */
  function place(idx, node, offset) {
    if (node.nodeType !== 3) {
      const before = document.createRange()
      before.setStart(node, offset)
      const i = idx.spots.findIndex(([n]) => before.comparePoint(n, 0) >= 0)
      return i < 0 ? idx.text.length : idx.spots[i][1]
    }
    const i = idx.spots.findIndex(([n]) => n === node)
    if (i < 0) {
      const next = idx.spots.findIndex(([n]) => node.compareDocumentPosition(n) & 4)
      return next < 0 ? idx.text.length : idx.spots[next][1]
    }
    const [, from] = idx.spots[i]
    let s = clean(node.data.slice(0, offset))
    if (/\s/.test(idx.text[from - 1] ?? ' ')) s = s.replace(/^\s+/, '')
    return Math.min(from + s.length, idx.spots[i + 1]?.[1] ?? idx.text.length)
  }

  // ---- finding words again
  const AROUND = 32
  const shared = (a, b, back) => {
    let n = 0
    while (n < a.length && n < b.length && (back ? a.at(-1 - n) === b.at(-1 - n) : a[n] === b[n])) n++
    return n
  }
  /** Where a mark is now: { from, to, state } or null. One that names no surroundings (a source) takes the first that can be seen. */
  M.find = (idx, mark) => {
    const quote = fold(mark.quote.trim())
    if (!quote) return null
    const [before, after] = [fold(mark.before || ''), fold(mark.after || '')]
    let best = null
    for (let at = idx.low.indexOf(quote), n = 0; at >= 0 && n < 400; at = idx.low.indexOf(quote, at + 1), n++) {
      const to = at + quote.length
      const near = shared(before, idx.low.slice(Math.max(0, at - AROUND), at), true) + shared(after, idx.low.slice(to, to + AROUND))
      const far = mark.at == null ? 0 : Math.abs(at / idx.text.length - mark.at)
      if (best && near - far <= best.score) continue
      // Menus and what only screen readers get often have the same words.
      if (n < 40 && idx.spots.length && !range(idx, at, to).getClientRects().length && idx.low.indexOf(quote, at + 1) >= 0) continue
      best = { from: at, to, near, score: near - far }
    }
    // "Yes" elsewhere on the page isn't the "Yes" he marked.
    if (best && (quote.length > 24 || best.near > 3 || !(before + after))) return { from: best.from, to: best.to, state: 'there' }
    return like(idx, quote)
  }
  const WORD = /[\p{L}\p{N}]+/gu
  /** The passage that has most of these words in this order, if few were changed. */
  function like(idx, quote) {
    const want = [...quote.matchAll(WORD)].map(m => m[0]).slice(0, 700)
    const n = want.length
    if (n < 5) return null
    idx.words ??= [...idx.low.matchAll(WORD)].map(m => [m[0], m.index])
    const where = new Map()
    want.forEach((w, i) => where.set(w, [...(where.get(w) || []), i]))
    // Words of the passage stand about as far from each other as they did, so they vote for where it began.
    const wide = Math.max(4, n >> 2)
    const votes = new Map()
    idx.words.forEach(([w], j) => {
      const all = where.get(w)
      if (!all || all.length > 6) return
      for (const i of all) for (const b of [Math.floor((j - i) / wide), Math.floor((j - i) / wide) + 1]) votes.set(b, (votes.get(b) || 0) + 1)
    })
    let best = null
    for (const [b] of [...votes].sort((x, y) => y[1] - x[1]).slice(0, 4)) {
      const from = Math.max(0, (b - 2) * wide)
      const part = idx.words.slice(from, (b + 2) * wide + n)
      // The best run of words with gaps: a word that fits is worth two, one that is missing, new or other costs one.
      let row = new Int32Array(part.length + 1)
      let start = Array(part.length + 1).fill(null)
      for (let i = 1; i <= n; i++) {
        const [next, begin] = [new Int32Array(part.length + 1), Array(part.length + 1).fill(null)]
        for (let j = 1; j <= part.length; j++) {
          const fits = want[i - 1] === part[j - 1][0]
          const [s, from_] = [row[j - 1] + (fits ? 2 : -1), row[j - 1] > 0 ? start[j - 1] : fits ? [i, j] : null]
          let [v, f] = s > 0 ? [s, from_] : [0, null]
          if (row[j] - 1 > v) [v, f] = [row[j] - 1, start[j]]
          if (next[j - 1] - 1 > v) [v, f] = [next[j - 1] - 1, begin[j - 1]]
          next[j] = v
          begin[j] = f
          if (v > (best?.score ?? 0) && fits) best = { score: v, i, j: from + j - 1, i0: f[0], j0: from + f[1] - 1 }
        }
        ;[row, start] = [next, begin]
      }
    }
    if (!best || best.score / (2 * n) < 0.6) return null
    // Changed words at either end belong to it as well, as far as the paragraph goes.
    const words = idx.words
    let [a, z] = [best.j0, best.j]
    const joined = (x, y) => !idx.text.slice(words[x][1], words[y][1]).includes('\n')
    for (let k = best.i0 - 1; k > 0 && a > 0 && joined(a - 1, a); k--) a--
    for (let k = n - best.i; k > 0 && z + 1 < words.length && joined(z, z + 1); k--) z++
    let to = words[z][1] + words[z][0].length
    // A whole sentence stays one, when only its last words are others.
    if (/[.!?]$/.test(quote)) to += idx.low.slice(to, to + 48).match(/^[^\n.!?]*[.!?](?=\s|$)/)?.[0].length || 0
    while (/[.!?…"')\]]/.test(idx.low[to] || '')) to++
    return { from: words[a][1], to, state: 'changed' }
  }

  // ---- what is shown
  M.marks ??= []
  let placed = new Map() // id → { mark, range, state, words }
  const body = () => M.reader?.root || document.body
  const paint = () => {
    const by = { there: [], changed: [] }
    for (const p of placed.values()) by[p.state].push(p.range)
    for (const [name, all] of [['bl-mark', by.there], ['bl-mark-changed', by.changed]]) all.length ? CSS.highlights.set(name, new Highlight(...all)) : CSS.highlights.delete(name)
    M.reader?.notes(placed)
  }
  const whole = p => p.range.startContainer.isConnected && p.range.endContainer.isConnected && String(p.range) === p.words
  const put = (idx, mark) => {
    const at = M.find(idx, mark)
    if (!at) return placed.delete(mark.id)
    const r = range(idx, at.from, at.to)
    placed.set(mark.id, { mark, range: r, state: at.state, words: String(r) })
  }
  function show() {
    const known = new Set(M.marks.map(m => m.id))
    for (const id of placed.keys()) if (!known.has(id)) placed.delete(id)
    const need = []
    for (const m of M.marks) {
      const p = placed.get(m.id)
      if (p && whole(p) && body().contains(p.range.startContainer)) p.mark = m
      else need.push(m)
    }
    if (need.length) {
      const idx = M.index(body())
      for (const m of need) put(idx, m)
    }
    paint()
    watch()
    return need.length
  }
  // Pages that draw themselves come late with their words, and draw them again.
  let seeing = null
  let tries = 0
  let timer = 0
  let settled = 0
  function watch() {
    if (!M.marks.length) {
      seeing?.disconnect()
      return void (seeing = null)
    }
    if (seeing) return
    tries = 0
    seeing = new MutationObserver(() => {
      if (timer) return
      timer = setTimeout(() => {
        timer = 0
        const lost = M.marks.some(m => { const p = placed.get(m.id); return !p || !whole(p) })
        if (!lost) return
        // A mark whose words are gone for good must not cost anything for ever.
        if (M.marks.every(m => !placed.get(m.id) || whole(placed.get(m.id)))) tries++
        if (tries < 12) show()
      }, 300 * 1.5 ** Math.min(tries, 8))
    })
    seeing.observe(document.body, { childList: true, subtree: true, characterData: true })
    clearTimeout(settled)
    settled = setTimeout(tell, 6000)
  }
  /** The list says which marks have lost their words. */
  function tell() {
    if (M.reader || document.hidden) return void (settled = setTimeout(tell, 6000))
    for (const m of M.marks) {
      const state = placed.get(m.id)?.state || 'gone'
      if (state === (m.state || 'there')) continue
      m.state = state
      send({ margin: 'set', id: m.id, now: { state } })
    }
  }

  // ---- a new mark
  async function send(what) {
    const said = await chrome.runtime.sendMessage({ ...what, page: M.address(location.href) }).catch(e => ({ error: /context invalidated/i.test(e.message) ? 'Bloodline was updated. Load this page again, then mark it.' : e.message }))
    return said || {}
  }
  /** The selection, also one in the reading view, or null. */
  function selected() {
    const sel = M.reader ? M.reader.shadow.getSelection() : getSelection()
    if (!sel?.rangeCount || sel.isCollapsed) return null
    const r = sel.getRangeAt(0)
    return body().contains(r.commonAncestorContainer) ? r : null
  }
  const SHORT = /(?:\b(?:e\.g|i\.e|cf|vs|etc|approx|no|nos|fig|dr|mr|mrs|ms|prof|st|sen|gen|inc|ltd|co|al|z\.b|bzw|ca|nr)|\b\p{Lu})\.\s*$/iu
  /** The sentence that has this place of the text. */
  M.sentence = (text, at) => {
    const from = text.lastIndexOf('\n', at - 1) + 1
    const end = text.indexOf('\n', at)
    const part = text.slice(from, end < 0 ? undefined : end)
    let begin = 0
    let sofar = ''
    for (const { segment } of new Intl.Segmenter(document.documentElement.lang || undefined, { granularity: 'sentence' }).segment(part)) {
      sofar += segment
      if (SHORT.test(segment) && begin + sofar.length < part.length) continue
      if (from + begin + sofar.length > at) break
      begin += sofar.length
      sofar = ''
    }
    return [from + begin, from + begin + sofar.length]
  }
  function under() {
    if (!M.at) return null
    const p = document.caretPositionFromPoint(...M.at, M.reader ? { shadowRoots: [M.reader.shadow] } : undefined)
    if (p?.offsetNode?.nodeType !== 3 || !body().contains(p.offsetNode)) return null
    // Beside the text there is a nearest letter too, and he doesn't mean that.
    const r = document.createRange()
    r.selectNodeContents(p.offsetNode)
    const [x, y] = M.at
    return [...r.getClientRects()].some(b => x >= b.left - 4 && x <= b.right + 4 && y >= b.top - 6 && y <= b.bottom + 6) ? p : null
  }
  async function mark(withNote) {
    const chosen = selected()
    const hit = !chosen && under()
    if (!chosen && !hit) return M.say('Point at a sentence or select words, then press the key again.')
    const idx = M.index(body())
    let [from, to] = chosen ? [place(idx, chosen.startContainer, chosen.startOffset), place(idx, chosen.endContainer, chosen.endOffset)] : M.sentence(idx.text, Math.min(place(idx, hit.offsetNode, hit.offset), idx.text.length - 1))
    while (from < to && /\s/.test(idx.text[from])) from++
    while (to > from && /\s/.test(idx.text[to - 1])) to--
    if (from >= to) return M.say('There are no words to mark here.')
    if (to - from > 4000) return M.say('That is too long for one mark. It can have 4,000 letters.')
    // The same words a second time: he means the mark that is there.
    const there = [...placed.values()].find(p => { const [a, z] = [place(idx, p.range.startContainer, p.range.startOffset), place(idx, p.range.endContainer, p.range.endOffset)]; return hit ? a <= from && z >= to : a === from && z === to })
    if (there) return withNote || there.mark.note ? note(there) : drop(there)
    const m = { id: 'm' + Array.from(crypto.getRandomValues(new Uint8Array(6)), b => (b % 36).toString(36)).join('') + Date.now().toString(36).slice(-4), quote: idx.text.slice(from, to), before: idx.text.slice(Math.max(0, from - AROUND), from), after: idx.text.slice(to, to + AROUND), at: from / idx.text.length, note: '', state: 'there', made: Date.now() / 1000 }
    M.marks = [...M.marks, m]
    const r = range(idx, from, to)
    placed.set(m.id, { mark: m, range: r, state: 'there', words: String(r) })
    paint()
    watch()
    ;(M.reader ? M.reader.shadow.getSelection() : getSelection()).removeAllRanges()
    const kept = send({ margin: 'put', mark: m })
    if (withNote) note(placed.get(m.id))
    const { error, later } = await kept
    if (error && !withNote) M.say(error)
    if (later) M.say(`Kept in this Chrome for now. ${later}`)
    const { margin_told } = await chrome.storage.local.get('margin_told')
    if (margin_told || error || later) return
    chrome.storage.local.set({ margin_told: true })
    if (!withNote) M.say('Marked. All of your marks are in the panel, under Marks.')
  }
  async function drop({ mark: m }) {
    M.marks = M.marks.filter(x => x.id !== m.id)
    show()
    const back = () => {
      M.marks = [...M.marks, m]
      show()
      send({ margin: 'put', mark: m })
    }
    M.say('Mark deleted.', 'Undo', back)
    const { error } = await send({ margin: 'drop', id: m.id })
    if (error) M.say(error)
  }

  // ---- the little card for a note, and short words. In the reading view they are part of that.
  const CSS_ = `
:host { all: initial; direction: ltr; }
.box { --bg: var(--bl-bg, light-dark(#fcfcfb, #17181b)); --fg: var(--bl-fg, light-dark(#202124, #dcdee2)); --dim: var(--bl-muted, light-dark(#5d5e60, #a3a5a9)); --line: var(--bl-border, light-dark(#cfcfd0, #3e4045)); --accent: var(--bl-accent, light-dark(#2459b3, #86aef5));
  color-scheme: light dark; position: fixed; z-index: 2147483647; box-sizing: border-box; background: var(--bg); color: var(--fg); border: 1px solid var(--line); font: 13px/1.45 system-ui, 'Liberation Sans', sans-serif; text-align: start; box-shadow: 0 2px 10px rgb(0 0 0 / 0.16); }
.box.note { width: min(320px, calc(100vw - 16px)); padding: 10px; }
.box textarea { display: block; box-sizing: border-box; width: 100%; min-height: 62px; max-height: 40vh; field-sizing: content; resize: none; font: 14px/1.45 system-ui, 'Liberation Sans', sans-serif; color: inherit; background: none; border: 1px solid var(--line); border-radius: 0; padding: 6px 8px; margin: 0; }
.box textarea:focus { outline: 1px solid var(--accent); border-color: var(--accent); }
.box .acts { display: flex; gap: 14px; margin-top: 8px; align-items: baseline; }
.box .hint { color: var(--dim); font-size: 12px; margin-inline-start: auto; }
.box button { all: unset; cursor: pointer; color: var(--accent); }
.box button:hover { text-decoration: underline; }
.box button:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
.box.said { left: 50%; bottom: 20px; transform: translateX(-50%); padding: 8px 12px; display: flex; gap: 14px; max-width: calc(100vw - 32px); width: max-content; }`
  M.sheet = css => { const s = new CSSStyleSheet(); s.replaceSync(css); return s }
  M.el = (tag, props = {}, ...kids) => {
    const e = document.createElement(tag)
    for (const [k, v] of Object.entries(props)) k.startsWith('on') ? e.addEventListener(k.slice(2), ev => ev.isTrusted && v(ev)) : k in e ? (e[k] = v) : e.setAttribute(k, v)
    e.append(...kids.filter(k => k != null))
    return e
  }
  /** His colours, as the desktop has them. */
  M.dress = async node => {
    const { bl_theme } = await chrome.storage.local.get('bl_theme')
    for (const [k, v] of Object.entries(bl_theme || {})) node.style.setProperty(k, v)
  }
  const sheet = M.sheet(CSS_)
  let host = null
  function hold(box) {
    M.dress(box)
    if (M.reader) return void M.reader.dialog.append(box)
    if (!host?.isConnected) {
      host = document.createElement('div')
      const shadow = host.attachShadow({ mode: 'closed' })
      shadow.adoptedStyleSheets = [sheet]
      host.box = shadow
      document.documentElement.append(host)
    }
    host.box.append(box)
  }
  M.cards = sheet
  let said = null
  let gone = 0
  M.say = (words, act, run) => {
    said?.remove()
    clearTimeout(gone)
    const mine = said = M.el('div', { className: 'box said', role: 'status' }, words, act && M.el('button', { type: 'button', onclick: () => (mine.remove(), run()) }, act))
    hold(mine)
    gone = setTimeout(() => mine.remove(), act ? 7000 : 4000)
  }
  let card = null
  M.writing = () => !!card
  function shut() {
    card?.box.remove()
    card = null
    M.reader?.dialog.focus()
  }
  function note(p) {
    shut()
    const was = p.mark.note
    const keep = async () => {
      const text = area.value.trim()
      shut()
      if (text === was) return
      const now = { ...p.mark, note: text }
      M.marks = M.marks.map(m => (m.id === now.id ? now : m))
      show()
      const { error, later } = await send({ margin: 'set', id: now.id, now: { note: text }, was })
      if (error) M.say(error)
      if (later) M.say(`Kept in this Chrome for now. ${later}`)
    }
    const area = M.el('textarea', { value: was, placeholder: 'Your note', dir: 'auto' })
    area.setAttribute('aria-label', 'Your note')
    const box = M.el('div', { className: 'box note', role: 'dialog' }, area, M.el('div', { className: 'acts' },
      M.el('button', { type: 'button', onclick: keep }, 'Keep'),
      M.el('button', { type: 'button', onclick: () => (shut(), drop(p)) }, 'Delete mark'),
      M.el('span', { className: 'hint' }, 'Enter keeps')))
    box.setAttribute('aria-label', 'Note on a mark')
    card = { box, area, keep }
    hold(box)
    // Under the words, or above them where there is no room.
    const [r, b] = [p.range.getBoundingClientRect(), box.getBoundingClientRect()]
    const under = r.bottom + 8 + b.height < innerHeight
    box.style.left = `${Math.max(8, Math.min(r.left, innerWidth - b.width - 8))}px`
    box.style.top = `${Math.max(8, Math.min(under ? r.bottom + 8 : r.top - b.height - 8, innerHeight - b.height - 8))}px`
    area.focus()
    area.setSelectionRange(area.value.length, area.value.length)
  }
  /** Keys while something of ours is open. True: the page doesn't get it. */
  M.key = e => {
    if (card) {
      if (e.isComposing) return true
      if (e.key === 'Escape') e.preventDefault(), shut()
      else if (e.key === 'Enter' && !e.shiftKey && host_focus() !== 'BUTTON') e.preventDefault(), card.keep()
      return true
    }
    return M.reader?.key(e) || false
  }
  const host_focus = () => (M.reader ? M.reader.shadow : host.box).activeElement?.tagName
  const over = (x, y) => [...placed.values()].find(p => [...p.range.getClientRects()].some(r => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom))
  /** A click on a mark opens its note. What the page does with the click stays as it is. */
  M.click = (e, inside) => {
    if (!e.isTrusted || e.button || e.defaultPrevented) return
    if (card) {
      if (!e.composedPath().includes(card.box) && !(host && !inside && e.target === host)) card.keep()
      return
    }
    if (!placed.size || e.target.closest?.('a[href], button, input, textarea, select, summary, label') || selected()) return
    const p = over(e.clientX, e.clientY)
    if (p) note(p)
  }
  document.addEventListener('click', e => M.reader || M.click(e))

  // ---- going to words
  let here = 0
  /** Shows where the page says this, for a moment. Waits a little for a page that comes in parts. */
  M.go = async m => {
    for (let i = 0; i < 25; i++) {
      const idx = M.index(body())
      const at = M.find(idx, m)
      if (at && (at.state === 'there' || i > 8)) {
        const r = range(idx, at.from, at.to)
        const from = r.startContainer.parentElement
        for (let d = from; (d = d.closest('details:not([open])')); d = d.parentElement) d.open = true
        from.scrollIntoView({ block: 'center' })
        const box = r.getBoundingClientRect()
        // A long paragraph has its middle elsewhere.
        if (box.top < 60 || box.bottom > innerHeight - 20) (M.reader?.dialog || window).scrollBy(0, box.top - innerHeight / 3)
        CSS.highlights.set('bl-here', Object.assign(new Highlight(r), { priority: 1 }))
        clearTimeout(here)
        // While he doesn't look, it waits.
        const fade = () => (document.hidden ? document.addEventListener('visibilitychange', fade, { once: true }) : (here = setTimeout(() => CSS.highlights.delete('bl-here'), 6000)))
        fade()
        if (at.state === 'changed') M.say(m.id ? 'This sentence has changed since you marked it.' : 'The page says it a little differently.')
        return true
      }
      await new Promise(done => setTimeout(done, 200))
    }
    const words = m.quote.length > 90 ? m.quote.slice(0, 90) + '…' : m.quote
    M.say(m.id ? `These words aren’t on the page any more: “${words}”` : `These words aren’t on this page: “${words}”. It may have changed, or the agent got them wrong.`)
    return false
  }

  M.run = what => {
    if (what === 'read') return M.read()
    if (what === 'mark' || what === 'note') return mark(what === 'note')
    show()
  }
  M.note = id => placed.has(id) && note(placed.get(id))
  M.show = () => (placed.clear(), show())
  if (M.next && M.next !== 'read') M.run(M.next)
  M.next = M.next === 'read' ? 'read' : null
})()
