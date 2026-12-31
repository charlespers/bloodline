// The reading view: the text of this page in a good measure, in his colours, with its pictures and code. It lies over the page in the
// same tab, begins where he was and leaves him where he stopped. Nothing of the page's own style or script comes along.
;(() => {
  const M = globalThis.__blMargin
  const { pickMainRoot, isBoilerplate } = globalThis.__blRead || {}
  if (!M || M.read || !pickMainRoot) return

  const KEEP = new Set('P H1 H2 H3 H4 H5 H6 UL OL LI DL DT DD BLOCKQUOTE PRE CODE KBD SAMP VAR EM I STRONG B A SUB SUP S DEL INS U MARK SMALL ABBR CITE Q TIME FIGURE FIGCAPTION TABLE CAPTION THEAD TBODY TFOOT TR TH TD HR BR DETAILS SUMMARY RUBY RT RP WBR'.split(' '))
  const DROP = new Set('SCRIPT STYLE NOSCRIPT TEMPLATE BUTTON INPUT SELECT TEXTAREA OBJECT EMBED DIALOG AUDIO LINK META NAV'.split(' '))
  const BLOCK = 'P,H1,H2,H3,H4,H5,H6,LI,DT,DD,PRE,FIGURE,TR,IMG,BLOCKQUOTE'
  const web = raw => { const u = URL.parse(raw, document.baseURI); return u && /^(https?|mailto):$/.test(u.protocol) ? u.href : '' }

  /** Where the text is. A page that says so is believed, because weighing every part of a long one takes half a second. */
  function main() {
    const long = e => e.textContent.length
    const [first, second] = [...document.querySelectorAll('article')].filter(e => e.checkVisibility()).sort((a, b) => long(b) - long(a))
    if (first && long(first) > 1500 && (!second || first.contains(second) || long(first) > 2 * long(second))) return first
    const all = [...document.querySelectorAll('main, [role=main]')].filter(e => e.checkVisibility())
    return all.length === 1 && !second && long(all[0]) > 1500 ? all[0] : pickMainRoot()
  }
  /** Tables that only place things beside each other. */
  const placing = t => t.matches('[role=presentation], [role=none]') || !t.querySelector('th, caption, thead') && (!!t.querySelector('table') || t.textContent.length > 300 * t.querySelectorAll('td').length)
  const TABLE = /^(TABLE|TBODY|TR|TD)$/
  const LINE = /^(A|SPAN|B|I|EM|STRONG|CODE|SUP|SUB|SMALL|ABBR|CITE|TIME|KBD|Q|S|U|VAR|MARK|LABEL|FONT)$/

  function copy(root) {
    const pairs = [] // [on the page, in the view]
    const loose = new Set()
    const walk = (from, to, folded) => {
      for (const n of from.localName === 'slot' && from.assignedNodes().length ? from.assignedNodes() : from.childNodes) {
        if (n.nodeType === 3) to.append(n.data)
        if (n.nodeType !== 1) continue
        const tag = n.tagName.toUpperCase()
        if (DROP.has(tag) || (n.ariaHidden === 'true' && !n.querySelector('img') && tag !== 'IMG')) continue
        if (tag === 'IMG') {
          image(n, to)
          continue
        }
        // Formulas are there twice: drawn with spans, and as MathML, which Chrome shows by itself.
        const math = tag === 'MATH' ? n : n.firstElementChild?.localName === 'math' && n.childElementCount === 1 ? n.firstElementChild : /^(SPAN|MJX-CONTAINER)$/.test(tag) && n.matches('.katex, mjx-container') && n.querySelector('math')
        if (math) {
          to.append(bare(math))
          continue
        }
        const { display } = getComputedStyle(n)
        if (display !== 'contents' && !folded && !n.checkVisibility({ visibilityProperty: true })) continue
        // Words for screen readers only, such as "Copied", and what a site wouldn't print either.
        if (display === 'block' && !folded && n.offsetWidth <= 1 && n.offsetHeight <= 1 && n.textContent && getComputedStyle(n).position === 'absolute') continue
        if (n.className && n.matches('.noprint, .mw-editsection')) continue
        // The name of a link says nothing about it: "header" is one within a heading.
        if (!LINE.test(tag) && !/^H\d$/.test(tag) && isBoilerplate(n, root)) continue
        if (tag === 'SVG' || tag === 'CANVAS') {
          drawing(n, to, tag)
          continue
        }
        if (tag === 'IFRAME' || tag === 'VIDEO') {
          const at = web(n.src || n.currentSrc || '')
          if (n.offsetWidth > 200 && n.offsetHeight > 100 && at.startsWith('http')) to.append(M.el('p', { className: 'away' }, M.el('a', { href: at }, `${tag === 'VIDEO' ? 'Video' : 'Embedded'}: ${n.title || new URL(at).host}`)))
          continue
        }
        const block = !/^(inline|ruby|contents|none)/.test(display)
        if (tag === 'TABLE' && placing(n)) loose.add(n)
        const flat = loose.size && TABLE.test(tag) && loose.has(n.closest('table'))
        const e = KEEP.has(tag) && !flat ? document.createElement(tag) : block || flat ? document.createElement('div') : null
        if (!e) {
          walk(n.shadowRoot || n, to, folded)
          continue
        }
        for (const a of ['lang', 'dir', 'id', 'colspan', 'rowspan', 'start', 'datetime']) if (n.hasAttribute(a)) e.setAttribute(a, n.getAttribute(a))
        if (tag === 'A' && n.hasAttribute('href')) {
          const href = web(n.getAttribute('href'))
          if (href) e.href = href
        }
        if (tag === 'DETAILS') e.open = n.open
        // Some draw every line of code as an element of its own.
        if (tag === 'PRE') code(n, e)
        else walk(n.shadowRoot || n, e, folded || (tag === 'DETAILS' && !n.open))
        if (!e.childNodes.length && !/^(BR|HR|WBR|TD|TH)$/.test(tag)) continue
        if (e.tagName === 'DIV' && !e.textContent.trim() && !e.querySelector('img, svg, canvas, math, a')) continue
        if (tag === 'TABLE' && !flat) to.append(M.el('div', { className: 'wide', tabIndex: 0 }, e))
        else to.append(e)
        if (e.matches(BLOCK)) pairs.push([n, e])
      }
    }
    function image(n, to) {
      const later = n.dataset.src || n.dataset.lazySrc || n.dataset.original || n.dataset.srcset?.trim().split(/\s/)[0]
      const src = (/^data:/.test(n.currentSrc || n.src) || !(n.currentSrc || n.src)) && later ? later : n.currentSrc || n.src || later
      const [w, h] = [n.naturalWidth || n.width, n.naturalHeight || n.height]
      if (!src || !/^(https?|data|blob):/.test(URL.parse(src, document.baseURI)?.protocol || '') || (w && w < 48 && h < 48 && n.offsetWidth < 100)) return
      // Smaller on the page than it is, as an icon beside a name.
      if (n.offsetWidth && n.offsetWidth < 40) return
      const e = M.el('img', { alt: n.alt, decoding: 'async', referrerPolicy: n.referrerPolicy })
      if (w && h) Object.assign(e, { width: w, height: h })
      // Only as large as on the page, where that says something: a picture for sharp screens is twice as wide.
      if (n.offsetWidth) e.style.width = `${n.offsetWidth}px`
      e.src = new URL(src, document.baseURI).href
      to.append(e)
      pairs.push([n, e])
    }
    function drawing(n, to, tag) {
      if (n.clientWidth < 100 || n.clientHeight < 60) return
      if (tag === 'SVG') return void to.append(bare(n))
      const e = M.el('canvas', { width: n.width, height: n.height })
      e.getContext('2d').drawImage(n, 0, 0)
      to.append(e)
    }
    const code = (n, e) => {
      // Without the button that copies it.
      const text = ((n.querySelector('button') && n.querySelector('code')) || n).innerText.replace(/\n+$/, '')
      if (text.trim()) e.append(text)
      // A text file wraps on the page too.
      if (getComputedStyle(n).whiteSpace === 'pre-wrap') e.style.whiteSpace = 'pre-wrap'
    }
    walk(root, art, false)
    return pairs
  }
  /** A drawing without anything in it that acts. */
  function bare(n) {
    const e = n.cloneNode(true)
    for (const x of [e, ...e.querySelectorAll('*')]) {
      if (/^(script|foreignObject|iframe|use|image|set|animate.*|a|annotation-xml)$/i.test(x.localName) && !(x.localName === 'use' && /^#/.test(x.getAttribute('href') || ''))) {
        if (x.localName === 'a') x.replaceWith(...x.childNodes)
        else x.remove()
        continue
      }
      for (const a of [...x.attributes]) if (/^on|href$/i.test(a.name) && !(x.localName === 'use')) x.removeAttribute(a.name)
    }
    return e
  }

  const STYLE = `
:host { all: initial; direction: ltr; }
dialog { --bg: var(--bl-bg, light-dark(#fcfcfb, #17181b)); --fg: var(--bl-fg, light-dark(#202124, #dcdee2)); --dim: var(--bl-muted, light-dark(#5d5e60, #a3a5a9)); --line: var(--bl-border, light-dark(#dcdcdc, #33353a)); --raise: var(--bl-bg-elev, light-dark(#f2f2f1, #202226)); --accent: var(--bl-accent, light-dark(#2459b3, #86aef5));
  color-scheme: light dark; box-sizing: border-box; position: fixed; inset: 0; width: 100vw; height: 100vh; max-width: none; max-height: none; margin: 0; padding: 0 0 40vh; border: 0; outline: 0; overflow: auto; overscroll-behavior: contain; background: var(--bg); color: var(--fg); font: 19px/1.62 'Source Serif 4', 'Noto Serif', Charter, Georgia, 'Liberation Serif', serif; text-align: start; scrollbar-width: thin; scrollbar-color: color-mix(in oklab, var(--fg) 25%, var(--bg)) transparent; }
dialog.dark { color-scheme: dark; } dialog.light { color-scheme: light; }
dialog::backdrop { background: none; }
.bar { position: sticky; top: 0; z-index: 1; display: flex; gap: 20px; align-items: center; height: 40px; padding: 0 20px; background: var(--bg); border-bottom: 1px solid var(--line); font: 13px/1 system-ui, 'Liberation Sans', sans-serif; color: var(--dim); }
.bar span { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; line-height: 1.5; }
.bar button { all: unset; cursor: pointer; white-space: nowrap; padding: 6px 0; } .bar button:hover { color: var(--fg); }
.bar button:focus-visible { outline: 2px solid var(--accent); outline-offset: 3px; }
kbd { font: 11px/1 ui-monospace, 'JetBrainsMono Nerd Font', 'JetBrains Mono', 'Liberation Mono', monospace; }
.bar kbd { margin-inline-start: 5px; opacity: 0.8; }
main { position: relative; width: min(100%, 36em); margin: 0 auto; }
article { box-sizing: border-box; padding: 44px 24px 0; overflow-wrap: break-word; hanging-punctuation: first; }
article > :first-child { margin-top: 0; }
h1, h2, h3, h4, h5, h6 { font-family: system-ui, 'Liberation Sans', sans-serif; line-height: 1.25; text-wrap: balance; margin: 1.7em 0 0.5em; font-weight: 650; }
:is(h1, h2, h3, h4, h5, h6) a { color: inherit; text-decoration: none; }
h1 { font-size: 1.7em; margin-top: 0; } h2 { font-size: 1.28em; } h3 { font-size: 1.08em; } h4, h5, h6 { font-size: 1em; }
p, ul, ol, dl, blockquote, figure, pre, .wide, .away { margin: 0 0 1em; }
ul, ol { padding-inline-start: 1.3em; } li { margin: 0.25em 0; } li > p { margin-bottom: 0.4em; }
dt { font-weight: 600; } dd { margin: 0 0 0.6em 1.3em; }
a[href] { color: var(--accent); text-decoration-thickness: 1px; text-underline-offset: 3px; }
blockquote { padding-inline-start: 1em; border-inline-start: 2px solid var(--line); color: var(--dim); margin-inline: 0; }
img, svg, canvas { display: block; max-width: 100%; height: auto; margin: 0 auto 0.6em; } p img { margin-block: 0.6em; }
figure > * { margin-bottom: 0.5em; } figcaption, caption { font: 14px/1.5 system-ui, 'Liberation Sans', sans-serif; color: var(--dim); text-align: start; }
pre, code, samp { font-family: ui-monospace, 'JetBrainsMono Nerd Font', 'JetBrains Mono', 'Liberation Mono', monospace; font-size: 0.8em; font-variant-ligatures: none; }
code { background: var(--raise); padding: 0.1em 0.3em; } pre { font-size: 14.5px; line-height: 1.5; background: var(--raise); padding: 14px 16px; overflow-x: auto; white-space: pre; tab-size: 4; } pre code { font-size: inherit; padding: 0; background: none; }
.wide { overflow-x: auto; } table { border-collapse: collapse; color: var(--fg); font: 15px/1.45 system-ui, 'Liberation Sans', sans-serif; } th, td { padding: 6px 12px 6px 0; border-bottom: 1px solid var(--line); text-align: start; vertical-align: top; min-width: 3em; } th { font-weight: 600; } table img { margin: 0; }
.long :is(p, ul, ol, dl, figure, pre, .wide):not(:is(p, ul, ol, dl, figure, .wide) *) { content-visibility: auto; contain-intrinsic-height: auto 7em; }
hr { border: 0; border-top: 1px solid var(--line); margin: 2em 0; } sup, sub { line-height: 0; font-size: 0.72em; } mark { background: none; color: inherit; font-weight: 600; } summary { cursor: pointer; }
aside { position: absolute; left: calc(100% + 8px); width: 200px; font: 13px/1.45 system-ui, 'Liberation Sans', sans-serif; color: var(--dim); padding-inline-start: 10px; border-inline-start: 2px solid rgb(230 170 30 / 0.8); white-space: pre-wrap; overflow-wrap: anywhere; cursor: pointer; }
::highlight(bl-mark) { background-color: rgb(255 208 64 / 0.34); } ::highlight(bl-mark-changed) { background-color: rgb(255 208 64 / 0.16); text-decoration: underline dashed 1px; } ::highlight(bl-here) { background-color: rgb(255 160 40 / 0.6); }
::selection { background: color-mix(in oklab, var(--accent) 35%, var(--bg)); }
@media (max-width: 600px) { dialog { font-size: 17.5px; } article { padding-top: 28px; } .bar { gap: 14px; padding: 0 14px; } .bar kbd { display: none; } }`

  let art = null
  const PLACES = 'place:'
  /** Where he stopped on the pages he read, the newest hundred. */
  const places = async () => (await chrome.storage.local.get(PLACES))[PLACES]?.is || {}

  M.read = () => {
    if (M.reader) return leave()
    let root = main()
    if ((root.innerText || '').trim().length < 200) root = document.body
    const had = document.scrollingElement?.scrollTop || 0
    art = M.el('article')
    const pairs = copy(root)
    const words = art.textContent.trim().length
    if (words < 200) return M.say('There is no longer text on this page to read.')
    // Its own heading, or that of the page. One at the top of the site is the name of the site.
    const heading = [...document.querySelectorAll('h1')].find(e => e.checkVisibility() && !e.closest('header, nav, [role=banner]') && e.innerText.trim())
    const own = art.querySelector('h1, h2')
    if (!own || own.localName === 'h2' && art.textContent.indexOf(own.textContent) > 200) art.prepend(M.el('h1', {}, heading?.innerText.trim() || document.title))
    art.dir = getComputedStyle(root).direction
    art.lang = document.documentElement.lang

    const host = document.createElement('div')
    const shadow = host.attachShadow({ mode: 'closed' })
    shadow.adoptedStyleSheets = [M.sheet(STYLE), M.cards]
    const hands = act => ({ type: 'button', onmousedown: e => e.preventDefault(), onclick: act })
    const bar = M.el('div', { className: 'bar' }, M.el('span', {}, location.host.replace(/^www\./, '')),
      M.el('button', hands(() => chosen() || M.say('Select the words to mark first. With the key M, the sentence under the mouse is enough.')), 'Mark', M.el('kbd', {}, 'M')),
      M.el('button', hands(() => chosen(true) || M.say('Select the words first. With the key N, the sentence under the mouse is enough.')), 'Note', M.el('kbd', {}, 'N')),
      M.el('button', hands(() => leave()), 'Close', M.el('kbd', {}, 'Esc')))
    const chosen = note => (shadow.getSelection()?.isCollapsed === false ? (M.run(note ? 'note' : 'mark'), true) : false)
    // Of a very long text only what is in view is laid out.
    if (words > 60_000) art.className = 'long'
    const side = M.el('div')
    const dialog = M.el('dialog', { tabIndex: -1, oncancel: e => e.preventDefault() }, bar, M.el('main', {}, art, side))
    dialog.setAttribute('aria-label', 'Reading view')
    shadow.append(dialog)
    // Where he is on the page, before anything lies over it.
    const first = had < 40 ? null : pairs.find(([on]) => { const r = on.getBoundingClientRect(); return r.height && r.bottom > 90 })
    const wasAt = first?.[0].getBoundingClientRect().top
    document.documentElement.append(host)
    // One scroll bar, that of the text.
    const { overflow } = document.documentElement.style
    document.documentElement.style.overflow = 'hidden'
    dialog.showModal()
    dialog.focus()
    M.reader = { root: art, shadow, dialog, host, pairs, side, key, notes, overflow, began: 0, page: M.address(location.href) }
    if (first) line(first[1], Math.max(48, wasAt))
    else resume()
    dress()
    M.show()
    dialog.addEventListener('click', e => {
      const a = e.composedPath().find(n => n.localName === 'a' && n.href)
      if (!a) return M.click(e, true)
      if (!e.isTrusted || a.href.split('#')[0] !== location.href.split('#')[0] || !a.hash) return
      // To another place of the same text.
      const to = art.querySelector(`#${CSS.escape(decodeURIComponent(a.hash.slice(1)))}`)
      e.preventDefault()
      if (to) to.scrollIntoView()
      dialog.scrollTop -= 48
    })
    // The desktop may have other colours by now.
    chrome.runtime.sendMessage({ margin: 'theme' }).then(() => {
      if (M.reader?.dialog !== dialog) return
      dialog.classList.remove('light', 'dark')
      return dress()
    }).catch(() => {})
  }
  const light = hex => { const n = parseInt(hex.slice(1), 16); return ((n >> 16) * 299 + ((n >> 8) & 255) * 587 + (n & 255) * 114) / 1000 > 128 }
  async function dress() {
    await M.dress(M.reader.dialog)
    const bg = M.reader?.dialog.style.getPropertyValue('--bl-bg')
    if (bg) M.reader.dialog.classList.add(light(bg) ? 'light' : 'dark')
  }

  /** The first line in view, to go back to. */
  const top = () => M.reader.pairs.find(([, e]) => { const r = e.getBoundingClientRect(); return r.height && r.bottom > 60 && e.textContent.trim() })
  /** Brings it to this height. A second time, once what is above has its true size. */
  function line(e, height) {
    const { dialog } = M.reader
    const go = () => (dialog.scrollTop += e.getBoundingClientRect().top - height)
    go()
    M.reader.began = dialog.scrollTop
    requestAnimationFrame(() => requestAnimationFrame(() => {
      if (M.reader?.dialog !== dialog || Math.abs(dialog.scrollTop - M.reader.began) > 40) return
      go()
      M.reader.began = dialog.scrollTop
    }))
  }
  async function resume() {
    const { reader } = M
    const at = (await places())[reader.page]
    if (!at || M.reader !== reader || reader.dialog.scrollTop) return
    const pair = reader.pairs.find(([, e]) => e.textContent.trim().slice(0, 80) === at.words)
    if (!pair) return
    line(pair[1], 60)
    reader.began = -100
    M.say('You stopped here last time.', 'From the start', () => (reader.dialog.scrollTop = 0))
  }
  async function keep() {
    if (!M.reader) return
    const { dialog, page } = M.reader
    const down = dialog.scrollTop
    const share = down / Math.max(1, art.offsetHeight - dialog.clientHeight)
    const words = top()?.[1].textContent.trim().slice(0, 80)
    const all = await places()
    delete all[page]
    // At the start or the end there is nothing to go back to.
    if (page && words && down > 200 && share < 0.97) all[page] = { words, at: Date.now() }
    const newest = Object.entries(all).sort((a, b) => b[1].at - a[1].at).slice(0, 100)
    chrome.storage.local.set({ [PLACES]: { is: Object.fromEntries(newest) } })
  }
  addEventListener('pagehide', keep)
  function leave() {
    const { dialog, host, began, overflow } = M.reader
    keep()
    const at = Math.abs(dialog.scrollTop - began) > 40 && top()
    host.remove()
    document.documentElement.style.overflow = overflow
    M.reader = null
    if (at) {
      at[0].scrollIntoView({ block: 'start' })
      // Many sites have a bar at the top that lies over it.
      scrollBy(0, -90)
    }
    M.show()
  }
  /** Letters are commands here, as there is nothing to write in. */
  function key(e) {
    const plain = !e.ctrlKey && !e.metaKey && !e.altKey
    const what = { KeyM: 'mark', KeyN: 'note', KeyR: 'read' }[e.code]
    if (e.key === 'Escape' && plain) {
      e.preventDefault()
      leave()
      return true
    }
    if (!what || e.ctrlKey || e.metaKey || !(plain && !e.shiftKey && what !== 'read' || (e.altKey && e.shiftKey))) return plain
    e.preventDefault()
    if (!e.repeat) M.run(what)
    return true
  }
  /** His notes in the margin, each beside its words, where the window has room. */
  function notes(placed) {
    M.reader.side.replaceChildren()
    const room = M.reader.dialog.clientWidth - art.getBoundingClientRect().right
    if (room < 220) return
    let free = 0
    for (const p of [...placed.values()].filter(p => p.mark.note).sort((a, b) => a.range.compareBoundaryPoints(0, b.range))) {
      const n = M.el('aside', { onclick: e => (e.stopPropagation(), M.note(p.mark.id)) }, p.mark.note)
      const y = Math.max(free, p.range.getBoundingClientRect().top - art.getBoundingClientRect().top)
      n.style.top = `${y}px`
      M.reader.side.append(n)
      free = y + n.offsetHeight + 10
    }
  }
  addEventListener('resize', () => M.reader && M.show())
  if (M.next === 'read') M.next = null, M.read()
})()
