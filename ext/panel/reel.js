// What is said in the video beside the panel: all of it as text that follows along, words to find in it, only the part he wants, and
// questions to his plan whose answers lead to their second. Nothing is read before he opens this, and nothing goes out before he asks.
import * as copies from '../copies.js'
import { call, onChange, onState, unwatch, watch } from '../link.js'
import { number, reading } from '../pages.js'
import { put } from './blobs.js'
import { page } from './commands.js'
import { choice, tip } from './composer.js'
import { h, keyed, line } from './dom.js'
import { markdown } from './markdown.js'
import { clock, find, hits, link, marks, part } from './reel-find.js'
import { S, onForgotten, touch } from './state.js'
import { looked, web } from './tabs.js'

document.head.append(h('link', { rel: 'stylesheet', href: 'panel/reel.css' }))
const button = (text, onclick, more = {}) => h('button', { type: 'button', className: 'btn', onclick, ...more }, text)
const WHY = {
  none: ['There is no video on this page.', 'Open one beside the panel, then look again.'],
  late: ['The video isn’t there yet.', 'Wait until you see it, then look again.'],
  early: ['The video hasn’t loaded yet.', 'Press play on it once, then look again.'],
  bare: ['This video has no captions.', 'Without them there is no text to search or ask about. The video itself isn’t downloaded.'],
  failed: ['This video has captions, but they did not load.', 'Turn captions on in the player once, then look again.'],
  refused: ['The site asks for a sign-in before it shows this video.', 'Sign in there, then look again.'],
}
const SUMMARY = 'Summarise this video: the point of it in one sentence, then five to eight points in the order of the video.'

/** The document with the video: the page itself, or a player built into it. */
async function reach(tab) {
  const target = { tabId: tab.id, allFrames: true }
  await chrome.scripting.executeScript({ target, files: ['page/reel.js'] })
  const seen = await chrome.scripting.executeScript({ target, func: () => globalThis.__blReel?.look() })
  // A film in a small frame is an advertisement, unless there is no other.
  return seen.filter(r => r.result).sort((a, b) => b.result.wide - a.result.wide || b.result.worth - a.result.worth)[0]
}

export function open(root, _, screen) {
  const box = h('section', { className: 'reel' })
  root.replaceChildren(box)
  let film = null // { tab, frame, title, link, rows, … }
  let port = null
  let now = -1 // the row that is spoken
  let own = 0 // when he last scrolled himself
  let turn = 0 // so that nothing late draws over something new
  let field = null
  let ends = () => {}

  const say = (words, more, ...acts) => box.replaceChildren(h('p', { className: 'calm' }, words, more && h('small', {}, more)), h('div', { className: 'acts' }, acts))
  async function start(lang) {
    const mine = ++turn
    ends()
    port?.disconnect()
    port = film = field = null
    now = -1
    box.replaceChildren(h('p', { className: 'dim', role: 'status' }, 'Looking for the captions…'))
    const again = button('Look again', () => start(), { className: 'btn go' })
    try {
      const { got } = await reading(async () => {
        const tab = await looked()
        if (!web(tab) || tab.incognito || tab.discarded) return { why: 'none' }
        const frame = await reach(tab).catch(() => null)
        if (!frame) return { why: 'none' }
        const target = { tabId: tab.id, documentIds: [frame.documentId] }
        const asked = chrome.scripting.executeScript({ target, func: (lang, ms) => globalThis.__blReel.captions(lang, ms), args: [lang || '', 1500] })
        const r = (await Promise.race([asked, new Promise(done => setTimeout(done, 30_000))]))?.[0]?.result
        return r ? { ...r, tab, frame, title: line(tab.title) || line(r.title) } : { why: 'failed' }
      })
      if (mine !== turn) return
      if (got.why) return say(WHY[got.why][0], WHY[got.why][1], again)
      film = { ...got, link: link(got.frame.frameId ? got.url : got.tab.url, got.tab.url), site: new URL(got.tab.url).hostname.replace(/^www\./, '') }
      film.key = 'reel:' + film.link(0)
      show()
    } catch (e) {
      if (mine === turn) say(line(e.message), '', again)
    }
  }

  // ---- the player
  function connect() {
    if (port) return port
    const mine = (port = chrome.tabs.connect(film.tab.id, { name: 'reel', documentId: film.frame.documentId }))
    mine.onMessage.addListener(m => port === mine && heard(m))
    mine.onDisconnect.addListener(() => {
      void chrome.runtime.lastError
      if (port !== mine) return
      port = null
      left()
    })
    return mine
  }
  const jump = at => (connect().postMessage({ to: at }), (own = 0))
  let heard = () => {}
  let left = () => {}

  function show() {
    const { rows } = film
    const at = h('p', { className: 'dim' }, [film.site, clock(film.duration)].join(', '))
    const langs = film.langs.length > 1 && h('select', { 'aria-label': 'Language of the captions', onchange: e => start(e.target.value) }, film.langs.map(l => h('option', { value: l.id, selected: l.id === film.lang }, line(l.label))))
    const input = (field = h('input', { className: 'own', placeholder: 'Find words, or ask about it', 'aria-label': 'Find words, or ask about the video', autocomplete: 'off', dir: 'auto', maxLength: 1000 }))
    const count = h('p', { className: 'dim', role: 'status' })
    const only = h('p', { className: 'only', role: 'status', hidden: true })
    const answers = h('div', { className: 'answers' })
    const list = h('div', { className: 'lines' })
    const back = button('To where it is', () => ((own = 0), follow(true)), { className: 'back', hidden: true })
    const plan = () => S.engines?.find(e => e.id === choice().engine)
    const ask = button('Ask', () => question(input.value.trim()))
    const alone = button('Play only that part', () => single(input.value.trim()))
    const sum = button('Summary', () => send(SUMMARY, 'answer'))
    const goes = h('p', { className: 'dim hint' })
    box.replaceChildren(h('h3', { dir: 'auto' }, film.title), h('div', { className: 'about' }, at, langs || ''),
      film.partly ? h('p', { className: 'dim' }, `The player has given captions up to ${clock(film.partly)} so far. Play on, then `, h('button', { type: 'button', onclick: () => start(film.lang) }, 'look again'), '.') : '',
      h('div', { className: 'top' }, input, h('div', { className: 'acts' }, ask, alone, sum), count, only), goes, answers, list, back)

    // ---- the words, one row for each sentence or two
    const copy = h('span', { className: 'do' })
    const nodes = rows.map((r, i) => h('div', { className: 'line', 'data-i': i }, h('button', { type: 'button', className: 'at', 'aria-label': `Play from ${clock(r.at)}` }, clock(r.at)), h('p', { dir: 'auto' }, line(r.text))))
    list.append(...nodes)
    const row = e => nodes[e.target.closest?.('.line')?.dataset.i]
    /** What he selected in the rows, or the row itself. */
    function quote(node) {
      const s = getSelection()
      const chosen = !s.isCollapsed && list.contains(s.anchorNode) && list.contains(s.focusNode) && nodes.filter(n => s.containsNode(n, true))
      const text = chosen && chosen.length && line(chosen.map(n => part(s, n.children[1])).join(' '))
      const from = rows[(text ? chosen[0] : node).dataset.i]
      return { text: text || line(from.text), at: from.at }
    }
    const written = q => `“${q.text}”\n${film.title}, ${clock(q.at)}\n${film.link(q.at)}`
    copy.append(h('button', { type: 'button', title: 'Copy it with the link and the time', onclick: async e => {
      await navigator.clipboard.writeText(written(quote(row(e))))
      tip('Copied, with the link and the time.')
    } }, 'Copy'), h('button', { type: 'button', title: 'Keep it in Memory, with the link and the time', onclick: async e => {
      const q = quote(row(e))
      try {
        const pages = await number()
        // What a page says is only proposed. He is the one who keeps it, and it still says where it is from.
        const fact = await call('memory.put', { title: `${film.title}, ${clock(q.at)}`.slice(0, 200), body: `“${q.text}” ${film.title}, ${clock(q.at)}, ${film.link(q.at)}`, site: film.site, source: 'page:' + film.link(q.at) }, { pages })
        await call('memory.accept', { id: fact.id })
        tip('Kept in Memory. Tasks about this site can find it.', 'Undo', () => call('memory.drop', { id: fact.id }).catch(e => tip(e.message)))
      } catch (err) {
        tip(err.message)
      }
    } }, 'Keep'))
    // One pair of buttons, which goes to the row he is at: a long talk has two thousand rows.
    const near = e => {
      const n = row(e)
      if (n && copy.parentNode !== n) n.append(copy)
    }
    list.addEventListener('pointerover', near)
    list.addEventListener('focusin', near)
    list.addEventListener('click', e => {
      const n = row(e)
      if (!n || copy.contains(e.target) || (!getSelection().isCollapsed && !e.target.closest('.at'))) return
      jump(rows[n.dataset.i].at)
    })

    // ---- along with the player
    const visible = n => { const [a, b] = [n.getBoundingClientRect(), root.getBoundingClientRect()]; return a.top > b.top + 120 && a.bottom < b.bottom }
    function follow(must) {
      const n = nodes[now]
      if (!n || n.hidden) return
      const free = Date.now() - own > 6000 && !input.value
      if ((must || free) && !visible(n)) n.scrollIntoView({ block: 'center' })
      back.hidden = !own || visible(n) || !!input.value
    }
    const scrolled = () => {
      own = Date.now()
      if (nodes[now]) back.hidden = visible(nodes[now]) || !!input.value
    }
    for (const type of ['wheel', 'touchmove']) root.addEventListener(type, scrolled, { passive: true })
    ends = () => ['wheel', 'touchmove'].forEach(type => root.removeEventListener(type, scrolled))
    let playing = null // the parts that are played alone
    const all = () => ((playing = null), (only.hidden = true), only.replaceChildren())
    heard = m => {
      if (m.gone) return gone('The page went on to another video.')
      if (m.blocked) tip('Chrome lets a page play only after you clicked in it. Press play there.')
      if (m.ad) return tip('An advertisement is on. Try again after it.')
      if (playing && m.done) (only.firstChild.textContent = 'That was all of it. '), (playing = null)
      else if (playing && m.part < 0 && playing.began) all()
      else if (playing && m.part >= 0) (playing.began = true)
      let i = -1
      for (let a = 0, b = rows.length - 1; a <= b; ) {
        const mid = (a + b) >> 1
        if (rows[mid].at <= m.at + 0.05) (i = mid), (a = mid + 1)
        else b = mid - 1
      }
      if (i === now) return
      nodes[now]?.removeAttribute('aria-current')
      nodes[(now = i)]?.setAttribute('aria-current', 'true')
      follow()
    }
    const gone = words => {
      turn++
      port?.disconnect()
      port = null
      tip(words, 'Show that one', () => start())
    }
    left = () => gone('The page with this video is gone.')

    // ---- finding
    const light = globalThis.CSS?.highlights
    let found = []
    let step = -1
    function look() {
      const text = input.value.trim()
      const got = text ? hits(rows, text) : { rows: [], ranges: [] }
      found = got.rows
      step = -1
      const some = new Set(found)
      nodes.forEach((n, i) => (n.hidden = found.length > 0 && !some.has(i)))
      list.classList.toggle('few', found.length > 0)
      light?.delete('reel')
      if (got.ranges.length) light?.set('reel', new Highlight(...got.ranges.map(([i, a, b]) => { const r = new Range(); const t = nodes[i].children[1].firstChild; r.setStart(t, a); r.setEnd(t, b); return r })))
      count.textContent = !text ? '' : found.length ? found.length === 1 ? 'One place. Enter goes there.' : `${found.length} places. Enter goes to the next.` : 'Nobody says these words. Ask looks for what is meant.'
      ask.disabled = alone.disabled = !text
      if (!text) follow()
    }
    input.addEventListener('input', look)
    input.addEventListener('keydown', e => {
      if (e.isComposing) return
      if (e.key === 'Escape' && input.value) {
        e.preventDefault()
        e.stopPropagation()
        input.value = ''
        look()
      } else if (e.key === 'Enter' && input.value.trim()) {
        e.preventDefault()
        if (!found.length) return ask.focus()
        step = (step + (e.shiftKey ? found.length - 1 : 1)) % found.length
        jump(rows[found[step]].at)
        nodes[found[step]].scrollIntoView({ block: 'nearest' })
      }
    })

    // ---- only the part about something
    function play(parts) {
      playing = { parts }
      const long = parts.reduce((n, p) => n + p[1] - p[0], 0)
      only.hidden = false
      only.replaceChildren(h('span', {}, `Plays only ${parts.length === 1 ? 'this part' : `these ${parts.length} parts`}, ${clock(long)} of ${clock(film.duration)}: `),
        ...parts.map(p => [h('button', { type: 'button', className: 'at', onclick: () => play(parts.slice(parts.indexOf(p))) }, `${clock(p[0])} to ${clock(p[1])}`), ' ']).flat(),
        h('button', { type: 'button', onclick: () => (all(), port?.postMessage({})) }, 'Play all again'))
      connect().postMessage({ parts })
      own = 0
    }
    function single(text) {
      if (!text) return input.focus()
      const got = find(rows, text, film.duration)
      if (got.sure) {
        input.value = ''
        look()
        play(got.parts)
        // Words can mislead, and he knows best.
        if (plan()) only.append(' ', h('button', { type: 'button', title: 'Your plan reads for the meaning', onclick: () => send(text, 'parts') }, 'Not it? Ask'))
        return
      }
      only.hidden = false
      only.replaceChildren(h('span', {}, `The words “${text.slice(0, 80)}” don’t lead to one part. `), ...(got.parts.length ? [h('button', { type: 'button', onclick: () => play(got.parts) }, 'Play where they come up'), ' '] : []), plan() ? h('button', { type: 'button', onclick: () => send(text, 'parts') }, `Let ${line(plan().name)} find it`) : 'With a plan connected, it can be found by what is meant.')
    }

    // ---- questions, in one task for each video, so that the captions go out once
    let task = copies.get(film.key)?.task || null
    let said = new Map()
    let state = null
    let waits = null // parts that he wants played as soon as they are found
    const busy = () => /working|queued|asking/.test(state?.state)
    async function load() {
      if (!task) return
      const mine = task
      try {
        await watch('task:' + mine)
        const got = await call('task.get', { id: mine, limit: 100 })
        if (mine !== task) return
        state = got.task
        said = new Map(got.messages.map(m => [m.id, m]))
      } catch (e) {
        if (e.code !== 'missing') return
        copies.drop(film.key)
        task = state = null
        said = new Map()
      }
      touch()
    }
    onMessage = m => {
      if (!task || m.scope !== 'task:' + task) return
      if (m.live?.message) {
        const had = said.get(m.live.message)
        if (had && typeof m.live.add === 'string') said.set(had.id, { ...had, text: had.text + m.live.add })
      } else if (m.kind === 'message') m.now ? said.set(m.now.id, m.now) : said.delete(+m.id)
      else if (m.kind === 'task' && m.now) state = m.now
      if (waits && state && !busy()) {
        const last = [...said.values()].findLast(x => x.role === 'agent' && x.state === 'done' && x.id > waits)
        if (last || state.state !== 'done') waits = null
        const parts = last && marks.parts(last.text, rows)
        if (parts?.length) play(parts)
        else if (last) tip('It found no part about that.')
      }
      touch()
    }
    reload = load
    async function question(text) {
      if (!text) return input.focus()
      if (await send(text, 'answer')) {
        input.value = ''
        look()
      }
    }
    let sending = false
    async function send(text, want) {
      if (!plan()) return void tip('Connect a plan first. Then it can answer from the captions.', 'Set up', () => page.screen('setup', 'plans'))
      if (sending || busy()) return void tip('It is still at the last question.')
      sending = true
      touch()
      try {
        const pages = await number()
        const words = rows.map(r => `[${clock(r.at)}] ${line(r.text)}`).join('\n')
        const data = { kind: 'reel', want, url: film.link(0), title: film.title, text: await put('text/plain', film.title, words, pages) }
        const after = Math.max(0, ...said.keys())
        if (task) {
          await call('task.send', { id: task, text, data, key: crypto.randomUUID() }, { pages })
        } else {
          const { engine, model } = choice()
          const made = await call('task.new', { title: `Video: ${film.title}`.slice(0, 120), text, data, engine, model, access: 'read', source: 'page:reel', key: crypto.randomUUID() }, { pages })
          task = made.id
          state = made
          copies.put(film.key, { task })
        }
        if (want === 'parts') waits = after || -1
        await load()
        return true
      } catch (e) {
        tip(e.message)
      } finally {
        sending = false
        touch()
      }
    }

    /** He reads the answer here, so it isn't one more thing that was finished while he was away. */
    let told = 0
    function seen() {
      if (!state || busy() || state.seen >= state.changed || told === state.changed || !document.hasFocus()) return
      told = state.changed
      call('task.set', { id: task, seen: true }).catch(() => {})
    }
    const answer = (m, old) => {
      if (old && old._text === m.text && old._state === m.state) return old
      const node = old || h('article', { className: m.role === 'user' ? 'q' : 'a', 'data-message': m.id })
      node._text = m.text
      node._state = m.state
      if (m.role === 'agent') {
        markdown(node, m.text)
        marks.into(node, rows, jump)
      } else node.replaceChildren(h('p', { dir: 'auto' }, m.text === SUMMARY ? 'Summary' : m.data?.want === 'parts' ? `Only the part about: ${m.text}` : m.text))
      return node
    }
    draw = () => {
      const p = plan()
      const words = p ? `Ask and Summary send the captions to ${line(p.name)}, on your plan. Finding and playing stay here.` : 'Connect a plan to ask about it. Finding and playing work without one.'
      if (goes.textContent !== words) goes.textContent = words
      sum.disabled = sending || busy()
      const items = [...said.values()].filter(m => m.role !== 'tool' && m.text)
      seen()
      const status = sending ? 'Sending the captions' : busy() ? line(state.line) || 'Reading the captions' : /failed|stuck|stopped/.test(state?.state) ? line(state.line) || 'It stopped' : ''
      keyed(answers, [...items, ...(status || items.length ? [{ id: 'state' }] : [])], m => m.id, (m, old) => {
        if (m.id !== 'state') return answer(m, old)
        const node = old || h('p', { className: 'dim' }, h('span', { role: 'status' }), ' ', h('button', { type: 'button', onclick: () => page.go({ id: task }) }, 'Open as a task'))
        if (node.firstChild.textContent !== status) node.firstChild.textContent = status
        node.className = !sending && /failed|stuck/.test(state?.state) ? 'bad' : 'dim'
        node.lastChild.hidden = !task
        return node
      })
    }
    look()
    connect()
    load()
    draw()
  }

  let draw = () => {}
  let onMessage = () => {}
  let reload = () => {}
  let over = false
  onChange(m => over || onMessage(m))
  onState(({ on }) => on && !over && reload())
  onForgotten(() => over || start())
  screen.title = 'Video'
  start()
  return {
    draw: () => film && draw(),
    field: () => field,
    end() {
      over = true
      turn++
      ends()
      port?.disconnect()
      globalThis.CSS?.highlights?.delete('reel')
      const had = film && copies.get(film.key)?.task
      if (had) unwatch('task:' + had)
    },
  }
}
