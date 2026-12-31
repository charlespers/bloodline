// Everyone at work, each with a small picture of the page it is on, and one of them large: watch it, talk to it, take the page over.
// A picture is asked for only while its place is on the screen and this page is being painted.
import { call, onChange, unwatch, watch } from '../link.js'
import { number } from '../pages.js'
import { show as visit } from './agent.js'
import { page } from './commands.js'
import { tip } from './composer.js'
import { address, ago, h, keyed, line, steady } from './dom.js'
import * as drafts from './drafts.js'
import { mark, row } from './list.js'
import { S, asksFrom, asksOf, touch } from './state.js'
import { others, show as showOthers } from './where.js'

document.head.append(h('link', { rel: 'stylesheet', href: 'panel/wall.css' }))
const BUSY = /working|queued|asking|stuck/
const WHY = { none: 'No page open', private: 'A sign-in or card is on this page. Press to see it.', busy: 'It is between two pages. Press to see it.' }
const host = url => address(url)?.host || ''
const put = (node, text) => node.textContent !== text && (node.textContent = text)

// ---- who is there
let rows = []
/** `row` is one of wall.list. An agent that has no browser has none. */
function person(key, row) {
  const task = S.tasks.get(row?.task) || (key.startsWith('task-') && S.tasks.get(key.slice(5)))
  const thread = task ? null : [...S.threads.values()].find(t => t.id === key || t.id.endsWith(':' + key))
  const routine = key.startsWith('routine:') && S.routines.get(key.slice(8))
  const who = task || thread
  const ask = task ? asksOf(task.id)[0] : thread && asksFrom(thread.id)[0]
  const going = !!who && BUSY.test(who.state)
  const state = ask ? 'asking' : going ? who.state : row?.busy ? 'working' : 'idle'
  const said = line(going ? who.line : '') || line(row?.step)
  return {
    key, task, thread, ask, state, going, page: !!row?.page, login: row?.login, busy: !!row?.busy, hand: row?.hand,
    title: line(routine?.name || who?.title) || (key.startsWith('task-') ? 'A task' : /^(connection-)?[0-9a-f-]{12,}$/i.test(key) ? `An agent, ${key.replace('connection-', '').slice(0, 8)}` : line(key)),
    says: ask ? `Asks you: ${line(ask.title)}` : row?.hand ? 'You have its page' : state === 'idle' ? (said ? `Last: ${said}` : '') : said,
    since: state === 'idle' ? null : ask?.made ?? (row?.task ? row.since : thread?.since) ?? row?.since,
    idle: row?.idle ?? 0,
  }
}
function people() {
  const all = rows.map(r => person(r.key, r))
  const had = new Set(all.map(p => (p.task || p.thread)?.id))
  for (const t of S.threads.values()) if (BUSY.test(t.state) && !had.has(t.id)) all.push(person(t.id))
  const rank = p => (p.ask ? 0 : p.state === 'idle' ? 2 : 1)
  // In the order they began: what moves under the mouse is pressed by mistake.
  return all.sort((a, b) => rank(a) - rank(b) || (a.since || 0) - (b.since || 0) || a.title.localeCompare(b.title, undefined, { numeric: true }))
}

// ---- pictures only for what can be seen
let now = null // the screen that is open: { see(scope, live), wants(), load() }
const scopes = new Set()
let asked = Promise.resolve()
function sync() {
  const want = new Set(awake && S.on ? now?.wants() : now?.keeps?.())
  const gone = [...scopes].filter(s => !want.has(s))
  const fresh = [...want].filter(s => !scopes.has(s))
  gone.forEach(s => scopes.delete(s))
  fresh.forEach(s => scopes.add(s))
  if (gone.length) unwatch(...gone)
  if (!fresh.length) return
  const keys = fresh.filter(s => s.startsWith('wall:')).map(s => s.slice(5))
  const open = fresh.find(s => s.startsWith('wall-open:'))?.slice(10)
  asked = watch(...fresh).then(() => call('wall.look', { ...(keys.length && { keys }), ...(open && { open }) })).catch(e => S.on && tip(e.message))
}
onChange(m => m.live && scopes.has(m.scope) && now?.see(m.scope, m.live))
// On a workspace that isn't shown Chrome may not say that the page is hidden, but it paints nothing.
let awake = false
let owed = 0 // when a frame was asked for that hasn't come
let clock = 0
function painted() {
  owed = 0
  if (awake || !now || document.visibilityState !== 'visible') return
  awake = true
  now.load()
  sync()
}
function tick() {
  if (owed && Date.now() - owed > 3000) return rest()
  if (awake) now.load()
  if (!owed) (owed = Date.now()), requestAnimationFrame(painted)
}
function rest() {
  if (!awake) return
  awake = false
  sync()
}
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState !== 'visible') rest()
  else if (now) tick()
})
function begin(me) {
  now = me
  awake = false
  let on = false
  clock = setInterval(tick, 2000)
  requestAnimationFrame(painted)
  /** Called with every change: what was watched before the connection went has to be asked for again. */
  return () => {
    if (S.on !== on) {
      on = S.on
      if (!on) unwatch(...scopes), scopes.clear()
      else if (awake) me.load(), sync()
    }
  }
}
function end() {
  clearInterval(clock)
  now = null
  sync()
}
async function load() {
  const got = await call('wall.list').catch(() => null)
  if (got) rows = got
  touch()
}
function paint(img, picture) {
  const old = img.src
  img.src = URL.createObjectURL(new Blob([Uint8Array.fromBase64(picture)], { type: 'image/jpeg' }))
  if (old) URL.revokeObjectURL(old)
}

// ---- all of them
function wall(root, screen) {
  screen.title = 'Agents at work'
  const grid = h('div', { className: 'tiles' })
  const rest = h('section', {}, h('h2', {}, 'Without a page'), h('div'))
  const none = h('p', { className: 'nothing calm' })
  const elsewhere = h('div')
  let turns = 0
  root.replaceChildren(h('div', { className: 'wall' }, none, grid, rest, elsewhere))
  const near = new Set()
  const eye = new IntersectionObserver(all => {
    for (const { target, isIntersecting } of all) isIntersecting ? near.add(target._key) : near.delete(target._key)
    sync()
  }, { root })
  const go = p => page.screen('wall', p.key)
  const tile = (p, old) => {
    const node = old || h('button', { type: 'button', className: 'tile', onclick: () => go(node._p) },
      h('span', { className: 'picture' }, h('img', { alt: '', hidden: true }), h('small', {}, '')), h('b', { dir: 'auto' }), h('time'), h('small', { className: 'says', dir: 'auto' }))
    if (!old) {
      node._key = p.key
      eye.observe(node)
    }
    node._p = p
    node.className = `tile ${p.state}`
    const [, title, time, says] = node.children
    put(title, p.title)
    put(time, p.state === 'idle' ? (p.idle < 60 ? 'idle' : `idle ${ago(Date.now() / 1000 - p.idle)}`) : p.since ? ago(p.since) : '')
    put(says, p.says)
    return node
  }
  const tiles = () => [...grid.children]
  let loaded = false
  const me = {
    wants: () => people().filter(p => p.page && near.has(p.key)).map(p => 'wall:' + p.key),
    see(scope, { picture, url, why }) {
      const node = tiles().find(n => 'wall:' + n._key === scope)
      if (!node) return
      const [img, words] = node.firstChild.children
      img.hidden = !picture
      if (picture) paint(img, picture)
      put(words, picture ? host(url) : [why === 'private' && host(url), WHY[why]].filter(Boolean).join('. '))
      words.className = picture ? 'host' : ''
    },
    load: () => Promise.all([load(), turns++ % 5 || others().then(parts => showOthers(elsewhere, parts))]).then(() => ((loaded = true), sync())),
  }
  const linked = begin(me)
  function draw() {
    linked()
    const all = people()
    const seen = all.filter(p => p.page)
    const other = all.filter(p => !p.page)
    grid.parentNode.classList.toggle('off', !S.on)
    for (const n of tiles()) if (!seen.some(p => p.key === n._key)) eye.unobserve(n), near.delete(n._key), n.querySelector('img').src && URL.revokeObjectURL(n.querySelector('img').src)
    keyed(grid, seen, p => p.key, tile)
    rest.hidden = !other.length
    keyed(rest.lastChild, other, p => p.key, steady(p => [p.title, p.says, p.state, p.since && ago(p.since)].join('\n'), p => row({ sign: mark(p.state), title: p.title, right: p.since ? ago(p.since) : '', small: p.says, onclick: () => go(p) })))
    none.hidden = !!all.length
    const said = !S.on ? '' : loaded ? 'No agent is at work.' : 'Looking for your agents'
    if (none.firstChild?.data !== said) none.replaceChildren(said, loaded && S.on ? h('small', {}, 'As soon as one is, it is here with the page it is on.') : '')
    sync()
  }
  return {
    draw,
    key: e => {
      const all = [...grid.children, ...root.querySelectorAll('.row')]
      const at = all.indexOf(document.activeElement)
      const wide = getComputedStyle(grid).gridTemplateColumns.split(' ').length
      const by = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: at < grid.children.length ? wide : 1, ArrowUp: at < grid.children.length ? -wide : -1 }[e.key]
      if (!by || !all.length) return false
      all[at < 0 ? 0 : Math.min(all.length - 1, Math.max(0, at + by))].focus()
      return true
    },
    end: () => (eye.disconnect(), end()),
  }
}

// ---- one of them
const STATE = { asking: 'Asks you', stuck: 'Stuck', queued: 'Waiting for its turn', working: 'Working', idle: 'Idle' }
const mods = e => (e.altKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.metaKey ? 4 : 0) | (e.shiftKey ? 8 : 0)
function one(root, id, screen) {
  const key = id.replace(/!$/, '')
  let taking = id !== key // he pressed Take over where the small picture is
  let p = person(key)
  let hand = null // 'waits' for the end of a step, or 'yours'
  let size = [1280, 713]
  let url = ''
  const img = h('img', { alt: 'The page it is on', hidden: true, draggable: false })
  const words = h('span', { className: 'why' }, 'Looking for its page')
  // The keyboard goes here while the page is his, so that accents and other scripts come out as he types them.
  const keys = h('textarea', { className: 'hands', hidden: true, 'aria-label': 'The page is yours: mouse and keyboard go to it', autocomplete: 'off', spellcheck: false })
  const place = h('span', { dir: 'auto' })
  const take = h('button', { type: 'button', className: 'btn go', title: 'Alt+V', onclick: () => turn() })
  const figure = h('figure', {}, h('div', { className: 'view' }, img, words, keys), h('figcaption', {}, place, take))
  const says = h('p', { className: 'now', dir: 'auto', role: 'status' })
  const acts = h('div', { className: 'acts' })
  const steps = h('ol')
  const listed = h('section', { hidden: true }, h('h2', {}, 'Last steps'), steps)
  const say = h('div', { className: 'nudge' })
  root.replaceChildren(h('div', { className: 'wall-one' }, figure, h('div', { className: 'about' }, says, acts, say, listed)))

  // ---- his hands
  let does = []
  let sending = 0
  const send = deed => {
    if (hand !== 'yours') return
    if (deed.do === 'move' && does.at(-1)?.do === 'move') does.pop()
    does.push(deed)
    // Moves go together. A press or a letter doesn't wait.
    if (deed.do !== 'move' && deed.do !== 'wheel') return flush()
    sending ||= requestAnimationFrame(flush)
  }
  function flush() {
    cancelAnimationFrame(sending)
    sending = 0
    if (does.length) call('wall.hand', { key, does: does.splice(0) }).catch(e => tip(e.message))
  }
  const at = e => {
    const r = keys.getBoundingClientRect()
    const on = (v, most) => Math.min(most, Math.max(0, Math.round(v)))
    return { x: on(((e.clientX - r.left) / r.width) * size[0], size[0]), y: on(((e.clientY - r.top) / r.height) * size[1], size[1]) }
  }
  const button = e => ['left', 'middle', 'right'][e.button]
  keys.onmousedown = e => {
    e.preventDefault()
    keys.focus()
    if (button(e)) send({ do: 'press', ...at(e), button: button(e), count: e.detail || 1, mods: mods(e) })
    const move = e => send({ do: 'move', ...at(e), buttons: e.buttons })
    addEventListener('mousemove', move)
    addEventListener('mouseup', e => (removeEventListener('mousemove', move), button(e) && send({ do: 'release', ...at(e), button: button(e), count: e.detail || 1, mods: mods(e) })), { once: true })
  }
  keys.onmousemove = e => e.buttons || send({ do: 'move', ...at(e), buttons: 0 })
  keys.oncontextmenu = e => e.preventDefault()
  keys.addEventListener('wheel', e => (e.preventDefault(), send({ do: 'wheel', ...at(e), dx: e.deltaX, dy: e.deltaY })), { passive: false })
  keys.onkeydown = e => {
    e.stopPropagation()
    if (e.altKey && e.key.toLowerCase() === 'v') return e.preventDefault(), turn()
    if (e.isComposing || /^(Dead|Process|Unidentified|Shift|Control|Alt|AltGraph|Meta)$/.test(e.key)) return
    // The text he pastes comes by itself.
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'v') return
    e.preventDefault()
    send({ do: 'key', key: e.key, code: e.code, number: e.keyCode, mods: mods(e) })
  }
  const typed = text => text && send({ do: 'text', text })
  keys.onpaste = e => (e.preventDefault(), typed(e.clipboardData.getData('text/plain')))
  keys.oncompositionend = e => (typed(e.data), (keys.value = ''))
  keys.onbeforeinput = e => e.isComposing || (e.preventDefault(), typed(e.data))
  async function turn() {
    if (take.hidden) return
    const back = !!hand
    // Given back it is no longer his at once: the next key is for this page.
    hold(back ? null : 'waits')
    try {
      await call('wall.take', { key, ...(back && { back }) })
    } catch (e) {
      hold(null)
      tip(e.message)
    }
  }
  function hold(to) {
    const was = hand
    if (was === to) return
    hand = to
    keys.hidden = hand !== 'yours'
    if (hand === 'yours') keys.focus()
    else if (was === 'yours') {
      if (document.activeElement === document.body) take.focus()
      tip('The agent has its page back, and looks at it again.')
    }
    draw()
  }

  // ---- what it says
  const drawn = {}
  const once = (name, sign, f) => drawn[name] !== (sign = JSON.stringify(sign)) && ((drawn[name] = sign), f())
  let field = null
  async function tell() {
    const text = field.value.trim()
    if (!text) return
    try {
      if (p.task) await call('task.send', { id: p.task.id, text, now: true })
      else if (p.thread.id.startsWith('t3:')) await call('thread.act', { id: p.thread.id, action: 'nudge', text })
      else {
        const pages = await number()
        await call('thread.page', { id: p.thread.id, folder: p.thread.folder, text, data: `The page in its own browser: ${url || 'none'}`, pages }, { pages })
      }
      drafts.write(draft(), '')
      field.value = ''
      tip(p.thread && !p.thread.id.startsWith('t3:') ? 'It gets your message with its next step.' : 'It has your message.')
    } catch (e) {
      tip(e.message)
    }
  }
  const draft = () => p.task?.id || 'nudge:' + p.thread.id
  const act = (op, arg, said) => () => call(op, arg).then(() => tip(said), e => tip(e.message))
  function draw() {
    linked()
    p = person(key, rows.find(r => r.key === key))
    screen.title = p.title
    root.firstChild.classList.toggle('off', !S.on)
    const hears = p.task || /^(t3|claude|codex):/.test(p.thread?.id)
    const terminal = /^(claude|codex):/.test(p.thread?.id)
    const more = p.ask ? line(p.ask.title) : p.says
    put(says, [STATE[p.state], p.since && ago(p.since) !== 'now' && `for ${ago(p.since)}`].filter(Boolean).join(' ') + (more && p.state !== 'idle' && more !== STATE[p.state] ? `. ${more}` : ''))
    says.classList.toggle('asks', !!p.ask)
    take.hidden = img.hidden
    take.classList.toggle('go', !p.ask)
    put(take, hand ? 'Hand back' : 'Take over')
    put(place, hand === 'yours' ? `${host(url)}. Yours now, and the agent waits. It sees what you leave on the page.` : hand ? 'It finishes a step. Then the page is yours.' : [host(url), p.login && `signed in with “${line(p.login)}”`].filter(Boolean).join(', '))
    figure.classList.toggle('yours', hand === 'yours')
    const stepping = !p.task && !p.thread?.id.startsWith('t3:') && p.busy
    once('acts', [p.ask?.id, p.task?.id, p.thread?.id, p.going, stepping], () => acts.replaceChildren(...[
      p.ask && h('button', { type: 'button', className: 'btn go', onclick: () => page.deck(p.ask.id) }, 'Answer its question'),
      p.task && p.going && h('button', { type: 'button', className: 'btn', onclick: act('task.stop', { id: p.task.id }, 'Stopped.') }, 'Stop it'),
      p.thread?.id.startsWith('t3:') && p.going && h('button', { type: 'button', className: 'btn', onclick: act('thread.act', { id: p.thread.id, action: 'stop' }, 'Stopped.') }, 'Stop it'),
      stepping && h('button', { type: 'button', className: 'btn', title: 'Ends what it does in the browser now. The agent itself goes on.', onclick: act('wall.cancel', { key }, 'Its step is stopped. The agent itself goes on.') }, 'Stop this step'),
      p.task && h('button', { type: 'button', className: 'btn', onclick: () => page.go(p.task) }, 'Open the task'),
      p.thread && (terminal || p.thread.id.startsWith('t3:')) && h('button', { type: 'button', className: 'btn', onclick: () => visit(p.thread.id) }, terminal ? 'Show its terminal' : 'Open in T3 Code'),
    ].filter(Boolean)))
    // Only for another reader: a box that is made anew loses his cursor.
    once('say', [hears && draft()], () => {
      const had = !!field && document.activeElement === field
      field = hears && h('textarea', { rows: 1, dir: 'auto', value: drafts.now(draft()).text, placeholder: 'Say something to it', 'aria-label': 'Say something to it', autocomplete: 'off', oninput: () => drafts.write(draft(), field.value),
        onkeydown: e => e.key === 'Enter' && !e.shiftKey && !e.isComposing && (e.preventDefault(), tell()) })
      say.replaceChildren(...(field ? [field, h('button', { type: 'button', className: 'btn', onclick: tell }, 'Send')] : [h('p', { className: 'now' }, 'It takes no messages from here. Write to it in its own app.')]))
      if (had && field) field.focus()
    })
  }
  const me = {
    wants: () => ['wall-open:' + key],
    // While the page is his the agent waits for him, also when he looks something up elsewhere.
    keeps: () => (hand ? ['wall-open:' + key] : []),
    see(_, live) {
      if ('hand' in live) return hold(live.hand)
      if (live.why) {
        img.hidden = true
        words.hidden = false
        put(words, live.why === 'none' ? 'It has no page open. The picture comes when it opens one.' : WHY[live.why])
      } else {
        size = [live.w, live.h]
        url = live.url || ''
        img.parentNode.style.aspectRatio = `${live.w} / ${live.h}`
        paint(img, live.picture)
        img.hidden = false
        words.hidden = true
      }
      draw()
      if (taking && live.picture) (taking = false), hand || turn()
    },
    async load() {
      const [, last] = await Promise.all([load(), call('wall.steps', { key }).catch(() => null)])
      if (now !== me) return
      const row = rows.find(r => r.key === key)
      if (row) hold(row.hand ?? null)
      if (!last) return
      listed.hidden = !last.length
      keyed(steps, last, s => s.at + s.text, (s, old) => old || h('li', { dir: 'auto' }, h('span', {}, line(s.text)), h('time', {}, ago(s.at))))
      last.forEach((s, i) => put(steps.children[i].lastChild, ago(s.at)))
    },
  }
  const linked = begin(me)
  // A page that closes hands back at once. One that crashes does so after ten minutes.
  const leave = () => hand && call('wall.take', { key, back: true }).catch(() => {})
  addEventListener('pagehide', leave)
  draw()
  return {
    draw,
    back: () => (page.screen('wall'), true),
    key: e => e.altKey && e.key.toLowerCase() === 'v' && (turn(), true),
    field: () => field || null,
    end() {
      leave()
      removeEventListener('pagehide', leave)
      if (img.src) URL.revokeObjectURL(img.src)
      end()
    },
  }
}
export const open = (root, key, screen) => (key ? one(root, key, screen) : wall(root, screen))
