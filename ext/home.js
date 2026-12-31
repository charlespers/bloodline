// The first page of the Bloodline browser: one line to type into, what waits for him, what was finished, what he left halfway, and his
// projects. It is drawn from the copy it kept before anything else is loaded. What only some visits need comes when it is needed.
import { $, ago, h, keyed, line, paint, seconds, steady } from './panel/dom.js'
import { KEPT, key, live } from './page/middle-key.js'

const COPY = 'home:kept'
const FEW = { waits: 8, done: 6, middle: 5, projects: 6 }
const lists = $('lists')
const box = $('line')
let data = null // the last home.get, or the copy of it
let sure = false // whether it came from the daemon just now
let middle = []
const read = new Map() // what he has read or answered here stays where it is until he leaves the page
const whole = new Set() // the lists he wants all of
let opened = null // { id, inside, card, end }
let link = null // link.js, once it is loaded
let state = { on: false, why: null }

// The theme of the desktop, as the panel left it.
paint(JSON.parse(localStorage.theme || '{}'))

// ---- the lists
const visit = path => (location.href = path)
const page = t => (t.kind === 'routine' ? `task.html?screen=routines&of=${encodeURIComponent(t.id)}` : t.kind === 'agent' ? `task.html?screen=agent&of=${encodeURIComponent(t.id)}` : `task.html?id=${encodeURIComponent(t.id)}`)
const host = url => URL.parse(url)?.host.replace(/^www\./, '') || ''
const clock = s => `${s >= 3600 ? Math.floor(s / 3600) + ':' : ''}${String(Math.floor(s / 60) % 60).padStart(s >= 3600 ? 2 : 1, '0')}:${String(s % 60).padStart(2, '0')}`
const far = m => (m.kind === 'video' ? `${clock(m.part)} of ${clock(m.of)}` : m.kind === 'form' ? `${m.part} of ${m.of} fields` : `${Math.ceil(m.part)}% read`)

const NAMES = { waits: 'Needs you', done: 'Finished', middle: 'Left halfway', projects: 'Projects' }
/** One row, and below it what opens in place. */
function item(list, t) {
  const [mark, right, small, act] = {
    waits: () => [t.kind === 'ask' ? 'ask' : 'bad', ago(t.at), line(t.line) || (t.kind === 'ask' ? (/^routine/.test(t.source) ? 'Routine' : 'An agent') : ''), t.kind === 'ask' ? toggle : () => visit(page(t))],
    done: () => [read.has(t.id) ? '' : 'new', ago(t.at), line(t.line), toggle],
    middle: () => ['', far(t), host(t.url), () => chrome.runtime.sendMessage({ back: t.id })],
    projects: () => ['', t.working ? `${t.working} working` : '', '', () => visit(`task.html?project=${encodeURIComponent(t.id)}`)],
  }[list]()
  const opens = act === toggle
  const row = h('button', { type: 'button', className: `row ${small ? '' : 'one'} ${mark === 'new' ? 'new' : ''}`, 'aria-expanded': opens ? 'false' : null, onclick: () => act(t, list, node) },
    h('span', { className: `mark ${mark}` }), h('b', { dir: 'auto' }, line(t.title || t.name) || line(t.url) || 'Untitled'), h('time', {}, right), small && h('small', { dir: 'auto' }, small))
  const away = /done|middle/.test(list) && h('button', { type: 'button', className: 'away', tabIndex: -1, title: 'Take off the list (Delete)', 'aria-label': `Take ${line(t.title)} off the list`, onclick: () => putAway(list, [t]) }, '×')
  const node = h('div', { className: 'item', 'data-id': t.id }, row, away)
  // A row that is drawn anew gets the cursor back: see steady().
  node.focus = how => row.focus(how)
  node._away = away && (() => putAway(list, [t]))
  return node
}
const items = Object.fromEntries(Object.keys(NAMES).map(list => {
  const draw = steady(t => JSON.stringify([t.title, t.name, t.line, t.at && ago(t.at), t.part, t.of, t.working, read.has(t.id)]), t => item(list, t))
  // What is open is left alone: he is reading or answering it.
  return [list, (t, old) => (old && opened?.id === t.id ? old : draw(t, old))]
}))
const section = (name, rows) => ({ name, rows })
function draw() {
  if (!data && !middle.length && !state.why) return
  const got = data || { waits: [], done: [], projects: [] }
  const done = [...got.done.filter(t => !read.has(t.id)), ...read.values()].sort((a, b) => b.at - a.at)
  // A question under his hand stays until it is answered, also if this answer came without it.
  const columns = [[section('waits', got.waits), section('done', done)], [section('middle', middle), section('projects', got.projects)]]
  keyed(lists, columns, c => c[0].name, (c, had) => {
    const column = had || h('div', { className: 'column' })
    keyed(column, c.filter(s => s.rows.length), s => s.name, (s, had) => {
      const node = had || h('section', { className: s.name === 'waits' ? 'need' : '', 'data-list': s.name }, h('h2'), h('div'), h('button', { type: 'button', className: 'more-rows', onclick: () => (whole.add(s.name), draw()) }))
      const [head, body, more] = node.children
      const all = whole.has(s.name) ? s.rows : s.rows.slice(0, FEW[s.name])
      const fresh = s.name === 'done' && s.rows.filter(t => !read.has(t.id))
      const words = `${NAMES[s.name]} ${/waits|done/.test(s.name) ? s.rows.length : ''}`
      if (head._words !== words + !!fresh.length) {
        head._words = words + !!fresh.length
        head.replaceChildren(NAMES[s.name], /waits|done/.test(s.name) ? h('span', {}, String(s.rows.length)) : '', fresh.length > 1 ? h('button', { type: 'button', onclick: () => putAway('done', data.done.filter(t => !read.has(t.id))) }, 'Clear') : '')
      }
      keyed(body, all, t => t.id, items[s.name])
      more.hidden = all.length === s.rows.length
      more.textContent = `${s.rows.length - all.length} more`
      return node
    })
    return column
  })
  const empty = !lists.querySelector('.item')
  let calm = $('calm')
  if (empty && !calm) lists.after((calm = h('p', { id: 'calm', className: 'calm-line' }, 'Nothing waits for you. Questions from agents, what they finish, and pages you leave halfway will be here.')))
  if (calm) calm.hidden = !empty || !sure || !box.hidden && !!box.value.trim()
}
/** After he moved or pressed something here, a row must not come between his aim and his click. */
let busy = 0
for (const what of ['pointermove', 'pointerdown', 'keydown']) lists.addEventListener(what, () => (busy = performance.now()), { passive: true })
let later = 0
function redraw() {
  clearTimeout(later)
  const wait = busy ? busy + 1200 - performance.now() : 0
  if (wait > 0) later = setTimeout(redraw, wait)
  else draw()
}

// ---- reading and answering in place
function close() {
  const had = opened
  opened = null
  if (!had) return
  had.card?.end()
  had.inside.remove()
  had.row.classList.remove('open')
  had.row.setAttribute('aria-expanded', 'false')
}
async function toggle(t, list, node) {
  if (opened?.id === t.id) return close(), draw()
  // What closes above it would pull this away from under his eyes.
  const [row, top] = [node.firstChild, node.getBoundingClientRect().top]
  close()
  const inside = h('div', { className: 'inside' })
  const me = (opened = { id: t.id, inside, row })
  row.classList.add('open')
  row.setAttribute('aria-expanded', 'true')
  node.append(inside)
  $('all').scrollTop += node.getBoundingClientRect().top - top
  try {
    await (list === 'waits' ? question : result)(t, me)
  } catch (e) {
    if (opened === me) inside.replaceChildren(h('p', { className: 'dim' }, line(e.message)))
  }
  if (opened === me && inside.getBoundingClientRect().bottom > innerHeight) node.scrollIntoView({ block: row.getBoundingClientRect().top + node.offsetHeight > innerHeight + 40 ? 'start' : 'nearest' })
}
const go = (t, words) => h('p', { className: 'acts' }, h('a', { className: 'btn', href: page(t) }, words))
async function result(t, me) {
  const text = h('div', { className: 'said agent' })
  if (t.kind === 'agent') text.append(line(t.line))
  else {
    const [{ call }, { markdown }] = await Promise.all([begun, import('./panel/markdown.js')])
    const { messages } = await call('task.get', { id: t.id, limit: 30 }, { soon: true })
    const last = messages.findLast(m => m.role === 'agent' && m.text.trim())
    if (opened !== me) return
    last ? markdown(text, last.text) : text.append(line(t.line) || 'It left no words. The task shows what it did.')
  }
  me.inside.append(text, go(t, t.kind === 'agent' ? 'Show where it runs' : 'Go on with this task'))
  // Read is what was on his screen, not what was on its way there.
  read.set(t.id, t)
  me.row.classList.remove('new')
  me.row.querySelector('.mark').className = 'mark'
  seen([t])
}
async function question(t, me) {
  const [{ call }, { S }, { card }] = await Promise.all([begun, import('./panel/state.js'), import('./panel/card.js')])
  const show = async ask => {
    if (opened !== me) return
    if (ask.state !== 'open') return over('That question is closed.')
    S.live.asks = state.on
    if (ask.task) S.tasks.set(ask.task, { id: ask.task, title: t.line })
    me.card?.end()
    me.card = card(ask, {
      scroller: $('all'), fresh: false,
      open: ask.task || t.source.startsWith('far:') ? () => visit(ask.task ? page({ id: ask.task }) : `task.html?deck=${encodeURIComponent(ask.id)}`) : null,
      opens: 'Open the task',
      wall: key => visit(`task.html?screen=wall&of=${encodeURIComponent(key)}`),
      over: ({ stale, said, yes }) => {
        if (stale) return show(stale)
        if (yes && ask.job) sending.add(ask.id)
        over(stale === null ? 'That question is closed.' : yes ? '' : `Answered: ${line(said).slice(0, 80)}`)
      },
    })
    me.inside.replaceChildren(me.card.box)
    me.card.focus()
  }
  const over = words => {
    const next = lists.querySelector(`[data-id="${CSS.escape(t.id)}"]`)?.nextElementSibling?.querySelector('.row')
    close()
    data.waits = data.waits.filter(x => x.id !== t.id)
    draw()
    ;(next || box).focus()
    if (words) say(words)
  }
  await show(await call('ask.get', { id: t.id }, { soon: true }))
}
/** What he said yes to, until the site has answered. */
const sending = new Set()
async function received(r) {
  if (!sending.delete(r.answer)) return
  const { outcome } = await import('./panel/facts.js')
  say(outcome(r), r.task && 'See it', () => visit(page({ id: r.task })))
}

const seen = (all, undo) => begun.then(({ call }) => call('home.seen', { items: all.map(t => [t.id, t.at]), ...(undo && { undo }) }, { again: true })).catch(e => say(line(e.message)))
async function putAway(list, all) {
  const names = new Set(all.map(t => t.id))
  const rows = [...lists.querySelectorAll('.row')]
  const at = rows.findIndex(r => r === document.activeElement)
  if (names.has(opened?.id)) close()
  if (list === 'middle') {
    middle = middle.filter(t => !names.has(t.id))
    await chrome.storage.local.remove([...names])
  } else {
    for (const id of names) read.delete(id)
    data.done = data.done.filter(t => !names.has(t.id))
    seen(all)
  }
  draw()
  if (at >= 0) ([...lists.querySelectorAll('.row')][Math.min(at, lists.querySelectorAll('.row').length - 1)] || box).focus()
  say(all.length === 1 ? 'Taken off the list.' : `${all.length} taken off the list.`, 'Undo', async () => {
    if (list === 'middle') {
      await chrome.storage.local.set(Object.fromEntries(all.map(({ id, ...t }) => [id, t])))
      await look()
    } else {
      data.done = [...data.done, ...all]
      await seen(all, true)
    }
    draw()
  })
}
/** To the words that a source names, as in the panel. */
lists.addEventListener('click', async e => {
  const a = e.target.closest('.said a[data-quote]')
  if (!a || e.button || e.shiftKey) return
  e.preventDefault()
  const { visit } = await import('./panel/tabs.js')
  visit(a.href, { active: !(e.ctrlKey || e.metaKey), mark: { quote: a.dataset.quote } })
})
let saying = 0
function say(words, act, run) {
  clearTimeout(saying)
  $('said').replaceChildren(words, act ? h('button', { type: 'button', onclick: () => ($('said').replaceChildren(), run()) }, act) : '')
  saying = setTimeout(() => $('said').replaceChildren(), act ? 10_000 : 5000)
}

// ---- the pages he left halfway. They stay in this browser.
async function look() {
  const names = (await chrome.storage.local.getKeys()).filter(k => k.startsWith(KEPT))
  if (!names.length) return void (middle = [])
  const [kept, tabs, closed] = await Promise.all([chrome.storage.local.get(names), chrome.tabs.query({}), live()])
  const open = new Set(tabs.map(t => key(t.url)))
  const all = Object.entries(kept).map(([id, t]) => ({ id, ...t })).sort((a, b) => b.at - a.at)
  // What he typed is only in the tab, open or closed. Without that there is nothing to go back to.
  const there = t => seconds() - t.at < 14 * 86400 && (t.kind !== 'form' || open.has(t.id) || closed.has(t.id))
  middle = all.filter(there).slice(0, 30)
  const gone = all.filter(t => !middle.includes(t)).map(t => t.id)
  if (gone.length) chrome.storage.local.remove(gone)
}
chrome.storage.local.onChanged.addListener(c => Object.keys(c).some(k => k.startsWith(KEPT)) && look().then(redraw))

// ---- the line
const TLD = /^(com|org|net|edu|gov|mil|int|info|biz|name|pro|dev|app|ai|io|co|me|xyz|tech|cloud|online|site|store|shop|blog|page|news|wiki|social|design|studio|agency|digital|space|live|life|world|today|email|software|systems|tools|run|build|games?|art|music|video|academy|health|bank|local|test|localhost)$/
let past = [] // the pages of his history: { url, title, low, visits, at }
let hosts = new Map() // host → { visits, start }
let there = [] // his tabs
async function remember() {
  const [all, tabs] = await Promise.all([chrome.history.search({ text: '', startTime: 0, maxResults: 5000 }), chrome.tabs.query({})])
  there = tabs.filter(t => /^https?:/.test(t.url) && !t.incognito).map(t => ({ tab: t, url: t.url, title: t.title, low: `${t.title} ${t.url}`.toLowerCase(), visits: 1, at: t.lastAccessed || 0 }))
  const found = new Map()
  past = []
  for (const p of all) {
    if (!/^https?:/.test(p.url)) continue
    const u = URL.parse(p.url)
    const name = u.host.replace(/^www\./, '')
    const had = found.get(name) || { visits: 0, start: `${u.protocol}//${u.host}/` }
    had.visits += p.visitCount
    found.set(name, had)
    // The answers of a search are found again by searching.
    if (!/[?&](q|query)=/.test(u.search)) past.push({ url: p.url, title: p.title || '', low: `${p.title} ${name}${u.pathname}`.toLowerCase(), visits: p.visitCount, at: p.lastVisitTime })
  }
  hosts = found
}
/** The address he means, or null when it is words. */
function site(text) {
  if (/^(https?|file|chrome|about|view-source):\S+$/i.test(text)) return text
  const m = text.match(/^((?:[\p{L}\p{N}_-]+\.)*[\p{L}\p{N}-]+|\[[0-9a-f:]+\])(:\d{2,5})?([/?#]\S*)?$/iu)
  if (!m) return null
  const [, name, port, rest] = m
  const known = hosts.get((name + (port || '')).toLowerCase().replace(/^www\./, ''))
  const end = name.split('.').at(-1).toLowerCase()
  const number = /^\d{1,3}(\.\d{1,3}){3}$/.test(name)
  const plain = number || name === 'localhost' || name[0] === '[' || (!name.includes('.') && !!port)
  const real = name.includes('.') && !/^\d+$/.test(end) && (TLD.test(end) || (/^\p{L}{2}$/u.test(end) && !/^(js|ts|py|md|sh)$/.test(end)) || /^xn--/.test(end) || (!!rest && rest[0] === '/' && /^\p{L}{2,}$/u.test(end)))
  if (!plain && !real && !known) return null
  return `${known ? known.start.split('/')[0] : plain || /^(local|test|localhost)$/.test(end) ? 'http:' : 'https:'}//${text}`
}
function score(words, p) {
  let all = 0
  for (const w of words) {
    const at = p.low.indexOf(w)
    if (at < 0) return 0
    all += at === 0 || !/[\p{L}\p{N}]/u.test(p.low[at - 1]) ? 3 : 1
  }
  return all / words.length + Math.min(2, Math.log10(1 + p.visits)) + (Date.now() - p.at < 3 * 86400_000 ? 0.5 : 0)
}
const show = url => url.replace(/^https?:\/\/(www\.)?/, '').replace(/\/$/, '')
/** What Enter can do with these words. The first is what it does. */
function find(text) {
  const words = text.toLowerCase().split(/\s+/)
  const out = []
  const one = !text.includes('\n')
  const address = one && site(text)
  if (address) out.push({ id: 'go', title: `Go to ${show(address)}`, run: () => leave(address) })
  else if (one && words.length === 1 && text.length > 1) {
    const [best] = [...hosts].filter(([name, x]) => x.visits > 1 && name.startsWith(words[0].replace(/^www\./, ''))).sort((a, b) => b[1].visits - a[1].visits)
    if (best) out.push({ id: 'go', title: `Go to ${best[0]}`, run: () => leave(best[1].start) })
  }
  if (one && !/^\w+:\/\//.test(text)) out.push({ id: 'search', title: `Search the web for ${text}`, run: () => chrome.search.query({ text, disposition: 'CURRENT_TAB' }) })
  const idle = !state.on || (sure && !data.plan)
  out.push({ id: 'task', title: `Give an agent: ${text}`, small: !state.on ? line(state.why?.message) || 'Connecting to bloodline' : idle ? 'No plan takes work now. Enter shows how to connect one.' : `${line(data?.plan) || 'Your plan'} gets these words with full access. It can use saved sign-ins and asks before sending.`, right: 'Ctrl+Enter', run: () => start(text) })
  if (one) {
    const seen = new Set()
    const all = [...there, ...past].map(p => [score(words, p), p]).filter(x => x[0]).sort((a, b) => b[0] + !!b[1].tab - a[0] - !!a[1].tab)
    for (const [, p] of all) {
      if (seen.has(p.url) || p.tab?.url === location.href) continue
      seen.add(p.url)
      out.push({ id: p.url, title: line(p.title) || show(p.url), small: show(p.url), right: p.tab ? 'open tab' : '', run: () => (p.tab ? switchTo(p.tab) : leave(p.url)) })
      if (seen.size === 6) break
    }
  }
  return out
}
const leave = url => (/^https?:/i.test(url) ? visit(url) : chrome.tabs.update({ url }).catch(e => say(line(e.message))))
async function switchTo(tab) {
  await chrome.tabs.update(tab.id, { active: true })
  await chrome.windows.update(tab.windowId, { focused: true })
  chrome.tabs.remove((await chrome.tabs.getCurrent()).id)
}
let starting = false
async function start(text) {
  if (starting) return
  if (state.on && sure && !data.plan) {
    const { write } = await import('./panel/drafts.js')
    write('new', text)
    return visit('task.html')
  }
  if (!state.on) return say(`${line(state.why?.message) || 'Bloodline isn’t there yet.'} Your words stay here.`)
  starting = true
  try {
    const { call } = await begun
    const t = await call('task.new', { text, access: 'full' }, { again: true })
    box.value = ''
    visit(page({ id: t.id }))
  } catch (e) {
    say(`${line(e.message)} Your words stay here.`)
  } finally {
    starting = false
  }
}
let ways = []
let chosen = 0
let moved = false
function offer() {
  const text = box.value.trim()
  const was = moved && ways[chosen]?.id
  ways = text ? find(text) : []
  chosen = Math.max(0, ways.findIndex(w => w.id === was))
  $('ways').hidden = !text
  lists.hidden = !!text
  box.setAttribute('aria-expanded', String(!!text))
  $('ways').replaceChildren(...ways.map((w, i) => h('div', { className: `row signed ${w.small ? '' : 'one'}`, id: 'way' + i, role: 'option', 'data-way': w.id, onpointerdown: e => e.preventDefault(), onclick: () => w.run() },
    h('span', { className: 'sign' }), h('b', { dir: 'auto' }, w.title), h(w.id === 'task' ? 'kbd' : 'time', {}, w.right || ''), w.small && h('small', { dir: 'auto' }, w.small))))
  pick()
  draw()
}
function pick() {
  ;[...$('ways').children].forEach((r, i) => {
    r.setAttribute('aria-selected', String(i === chosen))
    r.firstChild.textContent = i === chosen ? '↵' : ''
  })
  $('ways').children[chosen]?.scrollIntoView({ block: 'nearest' })
  ways.length ? box.setAttribute('aria-activedescendant', 'way' + chosen) : box.removeAttribute('aria-activedescendant')
}
box.addEventListener('input', () => ((moved = false), offer()))
$('ask').addEventListener('submit', e => e.preventDefault())

// ---- keys
const spots = () => [...lists.querySelectorAll('.row, .inside :is(a, button, input, textarea, summary), .more-rows')].filter(e => e.checkVisibility())
addEventListener('keydown', e => {
  if (e.defaultPrevented || e.isComposing) return
  const mod = e.ctrlKey || e.metaKey
  const take = f => (e.preventDefault(), f())
  const at = document.activeElement
  if (at === box) {
    if (e.key === 'Enter' && !e.shiftKey && !e.altKey) return take(() => (mod ? box.value.trim() && start(box.value.trim()) : ways[chosen]?.run()))
    if (e.key === 'Escape' && box.value) return take(() => ((box.value = ''), offer()))
    if (!/^Arrow(Up|Down)$/.test(e.key) || mod || e.altKey || e.shiftKey) return
    if (!ways.length) return e.key === 'ArrowDown' ? take(() => spots()[0]?.focus()) : undefined
    return take(() => ((moved = true), (chosen = (chosen + (e.key === 'ArrowDown' ? 1 : -1) + ways.length) % ways.length), pick()))
  }
  const typing = /^(TEXTAREA|INPUT)$/.test(at.tagName)
  if (e.key === 'Escape') return take(() => (typing && opened?.card ? opened.card.focus(true) : opened ? (opened.row.focus(), close(), draw()) : box.focus()))
  if (typing) return
  const inCard = opened?.card && opened.inside.contains(at)
  if (inCard && opened.card.key(e)) return e.preventDefault()
  if (mod || e.altKey) return
  if (e.key === 'Delete' || e.key === 'Backspace') return at.closest('.item')?._away && take(at.closest('.item')._away)
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') return take(() => {
    const [all, down] = [spots(), e.key === 'ArrowDown']
    const to = all[inCard && !all.includes(at) ? all.findIndex(x => opened.inside.contains(x)) : all.indexOf(at) + (down ? 1 : -1)]
    // A long answer is read on the way.
    const rest = opened && at.closest('.item')?.contains(opened.inside) && (down ? opened.inside.getBoundingClientRect().bottom - innerHeight : -opened.row.getBoundingClientRect().top)
    if (rest > 0) return $('all').scrollBy(0, (down ? 1 : -1) * Math.min(rest + 20, innerHeight * 0.4))
    ;(to || (down ? at : box)).focus()
  })
  // Any other letter is the start of something he writes.
  if (e.key.length === 1 && e.key !== ' ' && !inCard) box.focus()
})

// ---- begin: what is there already, then the daemon
const [{ [COPY]: copy }] = await Promise.all([chrome.storage.local.get(COPY), look()])
data = copy || null
draw()
offer()
$('all').className = ''
performance.mark('drawn')

/** link.js, once it is there. It costs a process of its own, so not before the page is drawn. */
const begun = new Promise(done => requestAnimationFrame(() => setTimeout(done))).then(() => import('./link.js')).then(l => (link = l))
let loading = false
async function load() {
  if (loading) return (loading = 'again')
  loading = true
  try {
    data = await link.call('home.get')
    sure = true
    chrome.storage.local.set({ [COPY]: data })
    redraw()
    if (box.value) offer()
    performance.mark('sure')
  } catch (e) {
    if (e.code !== 'off') notice(e)
  }
  const again = loading === 'again'
  loading = false
  if (again) load()
}
let soon = 0
const changed = () => (soon ||= setTimeout(() => ((soon = 0), load()), 250))
function notice(why) {
  $('off').hidden = !why
  $('off').replaceChildren(why ? line(why.message) : '', why?.code === 'off' ? h('button', { type: 'button', onclick: () => link.connect() }, 'Start it') : '')
}
begun.then(async l => {
  remember().then(() => box.value && offer())
  l.watch('tasks', 'asks', 'threads', 'routines', 'engines', 'home', 'desk')
  l.onChange(m => {
    if (m.scope === 'desk') return m.live?.theme?.colors && paint(m.live.theme.colors)
    // Connecting anew is what makes every copy go: see state.js.
    if (m.kind === 'forgot') return l.disconnect(), l.connect()
    if (m.kind === 'receipt' && m.now && m.now.state !== 'pending') received(m.now)
    if (!m.live) changed()
  })
  const { onForgotten, S } = await import('./panel/state.js')
  onForgotten(() => {
    close()
    read.clear()
    data = null
    middle = []
    lists.replaceChildren()
    lists._nodes = null
  })
  l.onState(now => {
    state = now
    S.live.asks = now.on
    opened?.card?.show()
    notice(now.why)
    if (now.on) {
      load()
      l.call('desk.state').then(d => d?.theme?.colors && paint(d.theme.colors), () => {})
    } else {
      sure = false
      draw()
    }
    if (box.value) offer()
  })
  // A page nobody sees lets go after a while, so that the daemon can end when it has nothing to do.
  let away = 0
  const eyes = () => {
    clearTimeout(away)
    if (document.visibilityState === 'visible') l.connect(), look().then(redraw)
    else away = setTimeout(l.disconnect, 60_000)
  }
  document.addEventListener('visibilitychange', eyes)
  eyes()
})
setInterval(() => document.visibilityState === 'visible' && redraw(), 60_000)
