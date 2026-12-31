// What is where on a page, in few words: for the model that writes a change, and to know its parts again after a redesign.
(() => {
  if (globalThis.__blLook) return
  const MARKS = 'main nav aside header footer article'.split(' ')
  const SKIP = 'script,style,link,meta,noscript,template,svg *,br,option,source,track'
  const all = (selector, from = document) => {
    try {
      return [...from.querySelectorAll(selector)]
    } catch {
      return []
    }
  }
  /** The beginning of what is written in it, without walking through all of it. */
  function text(e, most) {
    const walk = document.createTreeWalker(e, NodeFilter.SHOW_TEXT)
    let out = ''
    while (out.length < most && walk.nextNode()) if (walk.currentNode.data.trim() && !walk.currentNode.parentElement.closest(SKIP)) out += walk.currentNode.data.trim() + ' '
    return out.slice(0, most)
  }
  const words = (e, n = 40) => (text(e, 1500).toLowerCase().match(/\p{L}{3,}/gu) || []).slice(0, n)
  /** Not the words themselves: they may be his mail. */
  const number = w => [...w].reduce((n, c) => (Math.imul(n, 31) + c.codePointAt(0)) | 0, 7)

  // ---- names that will still be there tomorrow
  /** A build makes names like "css-1x9ab" or "iqNkUU", and others the next time. */
  const made = part => /^(?=.*\d)(?=.*[a-z])[\w]{4,}$/i.test(part) && !/^[a-z]+\d{1,2}$/i.test(part) || /^\d{3,}$/.test(part) || (part.length < 9 && /[a-z]/.test(part) && /.[A-Z]/.test(part) && !/^([A-Z][a-z]{2,})+$/.test(part) && !/^[a-z]{2,}([A-Z][a-z]{2,})+$/.test(part))
  const ENDS = /^(.*?[a-z].*?)(?:__|--|[-_])([a-zA-Z0-9]+)$/i
  const plain = name => /^[a-z][\w-]{1,50}$/i.test(name) && !/^(css|sc|jsx|svelte|emotion)-/.test(name) && !name.split(/[-_]+/).some(made)
  const USEFUL = /^(flex|grid|block|inline|hidden|relative|absolute|sticky|fixed|static|container|row|col|clearfix|active|open|show|is-|has-|js-|no-|min-|max-|[wh]-|[mp][xytblrse]?-|text-|bg-|border|rounded|gap-|space-|items-|justify-|self-|font-|leading-|overflow-|z-|d-|order-)/
  /** How often each name is there, counted once. */
  function count() {
    const n = new Map()
    const add = k => n.set(k, (n.get(k) || 0) + 1)
    for (const e of all('body, body *')) {
      add(e.localName)
      if (e.id) add('#' + e.id)
      if (e.getAttribute('role')) add(`[role="${e.getAttribute('role')}"]`)
      for (const c of e.classList) add('.' + c)
    }
    return n
  }
  /** The shortest selector for an element that doesn't lean on made names. `deep` lets it go by its place in its parent. */
  function name(e, n, deep = 3) {
    const tag = e.localName
    if (e === document.body) return 'body'
    if (e.id && plain(e.id) && n.get('#' + e.id) === 1) return '#' + CSS.escape(e.id)
    if (MARKS.includes(tag) && n.get(tag) === 1) return tag
    const role = e.getAttribute('role')
    if (role && n.get(`[role="${role}"]`) === 1) return `[role="${role}"]`
    for (const a of ['data-testid', 'data-test', 'data-qa', 'data-component']) {
      const v = e.getAttribute(a)
      if (v && v.length < 50 && !/["\\\n]/.test(v) && !v.split(/[-_]+/).some(made)) return `[${a}="${v}"]`
    }
    const mine = [...e.classList]
    const best = mine.filter(c => plain(c) && !USEFUL.test(c)).sort((a, b) => n.get('.' + a) - n.get('.' + b))[0]
    if (best) return (n.get('.' + best) > 1 && MARKS.includes(tag) ? tag : '') + '.' + CSS.escape(best)
    // "Sidebar_root__x81Kd" keeps its first part.
    for (const c of mine) {
      const start = c.match(ENDS)?.[1]
      if (start?.length > 5 && made(c.match(ENDS)[2]) && plain(start) && !/^(css|sc)-/.test(c)) return `[class*="${start}"]`
    }
    const label = e.getAttribute('aria-label')
    if (label && label.length < 40 && !/["\\\n\d]/.test(label)) return `${tag}[aria-label="${label}"]`
    if (!deep || !e.parentElement) return ''
    const up = name(e.parentElement, n, deep - 1)
    if (!up) return ''
    const same = [...e.parentElement.children].filter(s => s.localName === tag)
    return `${up} > ${tag}${same.length > 1 && MARKS.concat('div', 'section', 'table').includes(tag) ? `:nth-of-type(${same.indexOf(e) + 1})` : ''}`
  }

  // ---- for the model
  const px = v => Math.round(parseFloat(v))
  function layout(s) {
    const out = []
    if (s.maxWidth !== 'none' && s.maxWidth !== '100%') out.push('max-width ' + s.maxWidth)
    if (s.display.includes('grid')) out.push(`grid ${s.gridTemplateColumns.replace(/\[[^\]]*\] ?/g, '').split(' ').slice(0, 6).join(' ')}`)
    else if (s.display.includes('flex')) out.push(s.flexDirection === 'row' ? 'flex' : 'flex ' + s.flexDirection)
    if (/fixed|sticky|absolute/.test(s.position)) out.push(s.position)
    if (s.float !== 'none') out.push('float ' + s.float)
    for (const side of ['Left', 'Right']) if (px(s['margin' + side]) >= 40) out.push(`margin-${side.toLowerCase()} ${px(s['margin' + side])}px`)
    return out.join(', ')
  }
  /** One line for each kind of part that can be seen. A few words of each, no addresses, nothing from a field. */
  function outline(most = 150) {
    const n = count()
    const seen = new Map()
    let order = 0
    for (const e of all('body *').slice(0, 12_000)) {
      if (e.matches(SKIP)) continue
      const r = e.getBoundingClientRect()
      if (r.width < 24 || r.height < 10 || r.right + scrollX < 0 || r.bottom + scrollY < 0 || !e.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue
      const own = [...e.childNodes].some(t => t.nodeType === 3 && t.data.trim())
      const big = r.width * r.height > innerWidth * innerHeight * 0.04
      const block = MARKS.includes(e.localName) || /^(h[1-6]|pre|table|ul|ol|form|video|iframe|details|time|button|dialog|figure|section)$/.test(e.localName)
      if (!own && !big && !block && !e.id && !e.classList.length) continue
      const id = name(e, n, big ? 3 : 1)
      if (!id) continue
      const had = seen.get(id)
      if (had) {
        had.times++
        continue
      }
      let depth = 0
      for (let p = e.parentElement; p; p = p.parentElement) depth++
      seen.set(id, { e, r, id, order: order++, depth, times: 1, rank: Math.log(r.width * r.height + 1) + (MARKS.includes(e.localName) ? 6 : 0) + (block ? 2 : 0) + (e.id ? 1 : 0) + (r.top < innerHeight * 2 ? 2 : 0) - depth * 0.15 })
    }
    const rows = [...seen.values()].sort((a, b) => b.rank - a.rank).slice(0, most).sort((a, b) => a.order - b.order)
    const least = Math.min(...rows.map(r => r.depth))
    const body = getComputedStyle(document.body)
    const lines = rows.map(({ e, r, id, depth, times }) => {
      const s = getComputedStyle(e)
      const field = e.matches('input,textarea,select,[contenteditable]') || e.querySelector('input,textarea,[contenteditable]')
      const said = field ? '' : text(e, 120).replace(/\s+/g, ' ').trim().split(' ').slice(0, 5).join(' ').slice(0, 40).replace(/\S*@\S*|\d{4,}/g, '…')
      return `${' '.repeat(Math.min(12, depth - least))}${id.includes(e.localName) ? '' : e.localName + ' '}${id}${times > 1 ? ` ×${times}` : ''} | ${Math.round(r.x + scrollX)},${Math.round(r.y + scrollY)} ${Math.round(r.width)}×${Math.round(r.height)} | ${[layout(s), s.fontSize !== body.fontSize && s.fontSize].filter(Boolean).join(', ')} | ${said}`
    })
    return [`Window ${innerWidth}×${innerHeight}, page ${root().scrollHeight} high, ${body.fontSize} ${body.color} on ${body.backgroundColor}`, ...lines].join('\n').slice(0, 14_000)
  }
  const root = () => document.scrollingElement || document.documentElement

  // ---- to know it again
  const STATE = /(::?[\w-]+(\([^)]*\))?)+$/
  /** Without ":hover" or "::before", which nothing on the page is by itself. */
  const bare = s => s.replace(STATE, m => (/^(:hover|:focus|:active|:visited|:target|::|:before|:after|:first-line)/.test(m) ? '' : m)) || '*'
  const box = e => {
    const r = e.getBoundingClientRect()
    return [r.x / innerWidth, r.width / innerWidth, Math.min(3, r.height / innerHeight)].map(v => Math.round(v * 100) / 100)
  }
  const parts = steps => steps.flatMap(s => [s.on, s.list, s.by]).filter(Boolean)
  function marks(selectors, steps = []) {
    const needs = []
    for (const selector of new Set([...selectors, ...parts(steps)])) {
      const found = all(bare(selector))
      const e = found.find(f => f.getBoundingClientRect().width) || found[0]
      if (!e || e === document.body || e === document.documentElement || selector === '*') continue
      needs.push({ selector, bare: bare(selector), tag: e.localName, role: e.getAttribute('role') || '', times: found.length, box: box(e), words: [...new Set(words(e).map(number))] })
    }
    return { needs, fits: [...selectors, ...parts(steps)].filter(s => all(bare(s)).length).length, bones: bones() }
  }
  /** Names from the frame of the page, which change together when it is rebuilt. */
  function bones() {
    const out = new Set()
    for (const e of all('body, body > *, body > * > *, body > * > * > *')) {
      if (e.id && plain(e.id)) out.add('#' + CSS.escape(e.id))
      for (const c of e.classList) if (plain(c)) out.add('.' + CSS.escape(c))
      if (out.size >= 40) break
    }
    return [...out].slice(0, 40)
  }
  const rebuilt = (had = []) => had.length >= 5 && had.filter(s => all(s).length).length < had.length * 0.3
  /** The part that has taken the place of one that is gone, by its words, its place and what it is. '' when nothing is like it. */
  function twin(need) {
    const n = count()
    const wanted = new Set(need.words)
    let best = null
    for (const e of all('body *').slice(0, 12_000)) {
      if (e.matches(SKIP)) continue
      const r = e.getBoundingClientRect()
      if (r.width < 8 || r.height < 8) continue
      const same = e.localName === need.tag || (need.role && e.getAttribute('role') === need.role)
      if (!same && !/^(div|section|nav|aside|ul|main|header|footer|article)$/.test(e.localName)) continue
      const [x, w, h] = box(e)
      const place = Math.max(0, 1 - 2 * Math.abs(x - need.box[0]) - 2 * Math.abs(w - need.box[1]) - 0.3 * Math.abs(h - need.box[2]))
      // What it is and where it is can't make up for both the words and the place.
      if (place < 0.2 && wanted.size < 3) continue
      const mine = new Set(words(e).map(number))
      const both = [...wanted].filter(k => mine.has(k)).length
      const said = wanted.size > 2 ? both / Math.max(wanted.size, mine.size) : 0
      const score = said * 0.6 + place * 0.25 + (same ? 0.15 : 0) + (MARKS.includes(need.tag) && e.localName === need.tag && n.get(need.tag) === 1 ? 0.25 : 0)
      if (score >= 0.6 && score > (best?.score || 0) + 0.01) best = { e, score }
    }
    const id = best && name(best.e, n)
    // One that also fits half the page is no replacement.
    return id && all(id).length <= Math.max(1, need.times * 2) ? id + need.selector.slice(need.bare.length) : ''
  }
  globalThis.__blLook = { outline, marks, rebuilt, twin }
})()
