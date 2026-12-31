// The one page, as side panel, tab and small window. It shows his tasks, one of them, or the questions that wait.
import { automatic, margin, share, states, tools } from './page/tools.js'
import { call, connect, onChange, onState, watch as subscribe, unwatch } from './link.js'
import { show as showAgent } from './panel/agent.js'
import { card } from './panel/card.js'
import { hold, keep, menu, page, routine, stop, watch } from './panel/commands.js'
import * as composer from './panel/composer.js'
import { $, h, line, paint } from './panel/dom.js'
import { find, finding } from './panel/find.js'
import * as list from './panel/list.js'
import { close as unpop, pop, popped } from './panel/pop.js'
import * as screens from './panel/screens.js'
import { S, listen, onBack, onColours, onForgotten, open, remember, start, threadOf, touch, who } from './panel/state.js'
import * as tabs from './panel/tabs.js'
import * as talk from './panel/talk.js'
import { first } from './panel/terminals.js'
import { read } from './panel/due.js'
import { outcome } from './panel/facts.js'
import { justSent } from './panel/undo.js'
import { launcher } from './panel/launcher.js'
import { like as sheetLike } from './panel/sheet-data.js'

const query = new URLSearchParams(location.search)
const panel = query.has('panel')
// Where he puts it away and gets it back, it opens where he was.
const keeps = panel || query.has('last')
const box = $('box')
const root = $('talk')
let view = 'home'

// ---- going about
function show(next, address) {
  view = next
  leaves(false)
  document.body.dataset.view = next
  unpop()
  // A page of a task is known by its address, which stays the same when Chrome restarts and tab numbers don't.
  if (!panel && !query.has('find')) history.replaceState(null, '', address)
  if (keeps) localStorage.last = JSON.stringify({ id: next === 'talk' ? S.now : null, at: Date.now() })
}
function home(write = true) {
  endDeck()
  screens.leave()
  talk.close()
  show('home', 'task.html' + (list.shown() ? `?project=${list.shown()}` : ''))
  composer.go(list.shown() ? 'new:' + list.shown() : 'new')
  draw()
  if (write) box.focus()
}
function go(t, at) {
  if (t.far) return t.ask ? deck(t.ask) : screen('far', t.id)
  if (t.eye) return screen('eye', t.eye)
  if (t.news) read(t.news, t.changed)
  if (t.routine) return screen('routines', t.news || t.id)
  if (t.loose || (t.outside && t.ask)) return deck(t.ask)
  if (t.outside) return screen('agent', t.id)
  endDeck()
  screens.leave()
  talk.open(t.id, at)
  show('talk', `task.html?id=${encodeURIComponent(t.id)}`)
  composer.go(t.id)
  draw()
  box.focus()
}
function project(p) {
  list.show(p ? p.id : null)
  home()
}
/** The same task with more room. It goes on where he is: the draft is shared, and the scroll place goes along. */
async function wide(as) {
  if (view === 'screen') {
    const { name, id } = screens.screen()
    const page = `task.html?screen=${name}` + (id ? `&of=${encodeURIComponent(id)}` : '')
    return as === 'tab' ? chrome.runtime.sendMessage({ page }) : chrome.windows.create({ url: page, type: 'popup', width: 520, height: 760 })
  }
  if (view === 'home') return as === 'tab' ? chrome.runtime.sendMessage({ page: 'task.html' }) : chrome.windows.create({ url: 'task.html', type: 'popup', width: 480, height: 720 })
  const at = talk.where()
  const url = `task.html?id=${encodeURIComponent(S.now)}` + (at ? `&at=${at.message}:${at.top}` : '')
  if (as === 'tab') await chrome.runtime.sendMessage({ page: url, task: about() })
  else await chrome.windows.create({ url, type: 'popup', width: 520, height: 760 })
}
/** Routines, memory, skills, and what agents may do. */
async function screen(name, id) {
  endDeck()
  talk.close()
  show('screen', `task.html?screen=${encodeURIComponent(name)}` + (id ? `&of=${encodeURIComponent(id)}` : ''))
  const shown = screens.enter(name, id, root)
  touch()
  await shown
  if (view === 'screen' && document.activeElement === document.body) root.focus()
  touch()
}
talk.onGo(go)
composer.onQuestion(() => (view === 'talk' ? talk.question() : null))
Object.assign(page, { home: write => (list.show(null), home(write)), wide, deck, project, screen, go })
page.diagnose = automatic
page.tools = tools
page.share = id => share(null, id)
page.delivery = t => states[t.delivery?.status]
page.panel = panel

// ---- the questions, one at a time
let dealt = null
const sending = new Map() // what he said yes to here, until the site has answered
onChange(m => {
  if (m.kind !== 'receipt' || !m.now || m.now.state === 'pending' || !sending.has(m.now.answer)) return
  clearTimeout(sending.get(m.now.answer))
  sending.delete(m.now.answer)
  if (view !== 'deck') return
  const r = m.now
  composer.tip(outcome(r), r.task && 'See it', () => go({ id: r.task }))
  justSent(r)
})
let skipped = [] // those he left for later, in that order
let wanted = null
function deck(id) {
  screens.leave()
  talk.close()
  skipped = []
  wanted = id || null
  show('deck', 'task.html?deck')
  draw()
}
function endDeck() {
  dealt?.end()
  dealt = null
  if (view === 'deck') root.replaceChildren()
}
function deal() {
  const all = open()
  const first = all.find(a => a.id === wanted) || all.find(a => !skipped.includes(a.id)) || all.find(a => a.id === skipped[0])
  const position = all.length > 1 ? `1 of ${all.length}` : ''
  if (dealt && first && dealt.ask.id === first.id && dealt.ask.hash === first.hash) return dealt.among(position)
  const had = dealt
  dealt?.end()
  dealt = null
  if (!first) {
    const said = !S.live.asks ? (S.why ? 'Not connected, so there may be questions you can’t see here.' : '') : had ? 'That was the last one.' : 'Nothing waits for you.'
    const work = S.live.asks ? [...S.tasks.values(), ...S.threads.values()].filter(t => t.state === 'working' && !t.archived).length : 0
    const more = work ? `${work} ${work === 1 ? 'agent works' : 'agents work'}.` : ''
    if (root.textContent !== said + more) root.replaceChildren(h('p', { className: 'nothing calm' }, said, more && h('small', {}, more)))
    // A window that was opened for the questions has done its work.
    if (S.live.asks && had) leaveSoon()
    return
  }
  if (!first.hash) return // from the copy: shown once it is live
  const later = () => {
    skipped = [...skipped.filter(x => x !== first.id), first.id]
    wanted = null
    draw()
  }
  const from = threadOf(first.source)
  const far = first.source?.startsWith('far:') && first.source.split(':')[2]
  dealt = card(first, {
    scroller: root,
    wall: key => screen('wall', key),
    fresh: !!had,
    position,
    note: had?.ask.id === first.id ? 'The question changed. Look at it again.' : '',
    next: later,
    open: far ? () => screen('far', far) : first.task ? () => go({ id: first.task }) : from ? () => showAgent(from.id) : null,
    opens: far || first.task ? 'Open the task' : from?.id.startsWith('t3:') ? 'Open in T3 Code' : 'Show where it runs',
    over: ({ stale, yes }) => {
      if (yes && first.job) sending.set(first.id, setTimeout(() => sending.delete(first.id), 20_000))
      wanted = stale ? first.id : null
      if (stale) S.asks.set(first.id, stale)
      else S.asks.delete(first.id)
      touch()
    },
  })
  root.replaceChildren(dealt.box)
  root.scrollTop = 0
  dealt.focus()
}
/** Not before he could read what became of the last one. */
async function leaveSoon() {
  if (!(await ownWindow())) return
  await new Promise(done => setTimeout(done, 900))
  for (let i = 0; i < 20 && sending.size; i++) await new Promise(done => setTimeout(done, 150))
  if ($('tip').textContent) await new Promise(done => setTimeout(done, 1800))
  if (view === 'deck' && !open().length) window.close()
}
const ownWindow = async () => !panel && (await chrome.windows.getCurrent()).type !== 'normal'

/** `bloodline open questions` opens a window each time. The newest stays. */
async function alone() {
  const [me, all] = [await chrome.tabs.getCurrent(), await chrome.tabs.query({ url: chrome.runtime.getURL('task.html?deck') })]
  if (await ownWindow()) for (const t of all) if (t.id !== me.id && (await chrome.windows.get(t.windowId)).type !== 'normal') chrome.tabs.remove(t.id)
}

// ---- drawing
let drawn = ''
function head() {
  const t = S.tasks.get(S.now)
  const waiting = open().filter(a => a.task !== S.now || view !== 'talk').length
  const p = S.projects.get(list.shown())
  const title = view === 'talk' ? line(t?.title) || 'Task' : view === 'deck' ? 'Questions' : view === 'screen' ? line(screens.screen()?.title) : p ? line(p.name) : 'Tasks'
  const busy = [...S.tasks.values(), ...S.far.values()].some(t => /working|queued/.test(t.state)) || [...S.threads.values()].some(t => t.state === 'working')
  const sign = JSON.stringify([view, title, waiting, busy, S.paused, !!p, S.on, S.why?.code, S.why?.message, S.away, S.locked])
  if (sign === drawn) return
  drawn = sign
  document.title = title
  $('title').textContent = title
  $('title').title = title
  $('title').dir = 'auto'
  $('back').hidden = view === 'home' && !p
  $('waiting').hidden = !waiting || view === 'deck'
  $('waiting').textContent = `${waiting} waiting`
  $('waiting').title = 'Answer them one by one (Alt+A)'
  $('stop').hidden = !busy && !S.paused
  $('stop').textContent = S.paused ? 'Let agents work' : 'Stop all'
  $('stop').className = S.paused ? 'held' : ''
  notice()
}
let noticed = ''
const unlock = () => call('login.unlock').catch(e => composer.tip(e.message))
/** Built again only when it says something else: a button that is replaced under the mouse loses the click. */
function notice() {
  const off = $('off')
  const [words, act, run] = S.why ? [S.why.message, S.why.code === 'off' && 'Start it', connect] : S.away ? ['You keep your pages to yourself, so agents can’t read them.', 'Let them again', keep] : S.locked ? ['Your sign-ins are locked, so no agent can use them.', 'Unlock', unlock] : ['']
  if (words === noticed) return
  noticed = words
  off.hidden = !words
  off.replaceChildren(words, act ? h('button', { type: 'button', onclick: run }, act) : '')
}
/** For a screen reader: a question that came, wherever he is. The answer itself he reads when he wants to. */
let known = null
let was = null // the task that is open, and what it did
function aloud() {
  const t = view === 'talk' && S.tasks.get(S.now)
  // He wrote and waits. That the answer is there he can't see.
  if (t && was?.id === t.id && was.state !== t.state && /^(done|failed|stuck|stopped)$/.test(t.state)) $('aloud').textContent = `${{ done: 'Answered', failed: 'Failed', stuck: 'Stuck', stopped: 'Stopped' }[t.state]}: ${line(t.line) || line(t.title)}`
  was = t ? { id: t.id, state: t.state } : null
  if (!S.live.asks) return
  const all = open()
  const fresh = known && all.find(a => !known.has(a.id))
  known = new Set(all.map(a => a.id))
  if (fresh) $('aloud').textContent = `${line(who(fresh.source))} asks: ${line(fresh.title)}`
}
addEventListener('resize', touch)
function draw(only) {
  // A piece of an answer changes nothing else on the page.
  if (only === 'talk') return view === 'talk' && talk.draw()
  head()
  aloud()
  if (view === 'home' || innerWidth >= 820) list.draw(go, project)
  if (view === 'talk') talk.draw()
  if (view === 'deck') deal()
  else if (view === 'screen') screens.screen()?.draw?.()
  else composer.draw()
}
listen(draw)
onForgotten(() => {
  unpop()
  $('aloud').replaceChildren()
  $('tip').replaceChildren()
  const shown = screens.screen()
  if (shown?.name === 'leaving') home()
  else if (['safety', 'memory', 'agent', 'far', 'tide'].includes(shown?.name)) screen(shown.name, shown.id)
})
/** Said once for what he is writing, because Enter would do it now, and only once. */
let hinted = false
box.addEventListener('input', () => {
  const like = view === 'home' && /^\s*((every|each)\s+\S+\s+\S|(daily|hourly|weekly|monthly|weekdays)\b)/i.test(box.value)
  if (like && !hinted) composer.tip('This sounds like a routine.', 'Make it one (Alt+R)', routine)
  const listed = view === 'home' && !like && sheetLike(box.value)
  if (listed && !hinted) composer.tip('This could be a table that fills itself.', 'Make it one', () => screen('sheet', 'new'))
  hinted = like || listed
})

// ---- keys
const typing = () => /TEXTAREA|INPUT/.test(document.activeElement?.tagName)
// A letter does something only on a question, and only where he can't be writing: there is no field in sight, or he left it with Escape.
let left = false
addEventListener('focusin', () => typing() && leaves(false))
function leaves(on) {
  left = on
  document.body.toggleAttribute('data-keys', on)
}
const commanding = () => left || (view === 'deck' && !dealt?.field()) || (view === 'screen' && screens.screen()?.question?.())
/** Where a letter goes when nothing has the cursor. */
const field = () => (view === 'deck' ? dealt?.field() : view === 'screen' ? screens.screen()?.field?.() : box)
const cardNow = () => (view === 'deck' ? dealt : view === 'talk' ? talk.keys() : view === 'screen' ? screens.screen()?.question?.() : null)
addEventListener('keydown', e => {
  if (e.defaultPrevented || [...document.body.children].some(n => n.open)) return // a dialog
  const mod = e.ctrlKey || e.metaKey
  const take = f => (e.preventDefault(), f())
  if (e.altKey && e.shiftKey && e.code === 'KeyH' && !mod) return take(() => share())
  if (e.altKey && e.shiftKey && /^Key[RMN]$/.test(e.code) && !mod) return take(() => margin({ KeyR: 'read', KeyM: 'mark', KeyN: 'note' }[e.code]))
  if (e.altKey && e.shiftKey && e.code === 'KeyW' && !mod) return take(() => import('./panel/eye.js').then(m => m.point()))
  if (mod && e.shiftKey && e.key === 'Enter') return take(() => wide('tab'))
  if (mod && e.key === '.') return take(stop)
  if (mod && e.key.toLowerCase() === 'k') return take(seek)
  if (e.altKey && e.key.toLowerCase() === 'w' && view === 'talk') return take(watch)
  if (e.altKey && e.key.toLowerCase() === 's' && view === 'talk') return take(() => screen('tape', S.now))
  // One key takes back what was just done, unless he is writing.
  const undo = $('tip').querySelector('button')
  if (mod && e.key === 'z' && undo && !(typing() && document.activeElement.value)) return take(() => undo.click())
  if (e.altKey && e.key.toLowerCase() === 'a') return take(() => deck())
  if (e.altKey && e.key.toLowerCase() === 'r') return take(routine)
  if (e.altKey && e.key.toLowerCase() === 'v' && screens.screen()?.name !== 'wall') return take(() => screen('wall'))
  if (e.key === 'Escape') return take(back)
  // The page above scrolls also while the cursor is in the box, as long as the key has nothing to do there.
  const written = typing() && document.activeElement.value
  if (view !== 'home' && !mod && !e.altKey && !e.shiftKey && !popped() && (/^Page(Up|Down)$/.test(e.key) || (/^(Home|End)$/.test(e.key) && !written))) {
    const by = root.clientHeight * 0.8
    return take(() => root.scrollTo(0, { PageUp: root.scrollTop - by, PageDown: root.scrollTop + by, Home: 0, End: root.scrollHeight }[e.key]))
  }
  if (typing()) {
    if (document.activeElement !== box || box.value || mod || e.altKey || popped()) return
    if (e.key === 'ArrowUp' && view === 'home') return take(() => rows()[0]?.focus())
    return
  }
  const letter = e.key.length === 1 && e.key !== ' ' && !mod && !e.altKey
  if (letter && popped()) return
  if (cardNow() && (!letter || commanding()) ? cardNow().key(e) : !letter && view === 'screen' && screens.screen()?.key?.(e)) return e.preventDefault()
  if (mod || e.altKey) return
  if (/^(ArrowDown|ArrowUp|Home|End)$/.test(e.key) && view === 'home') {
    const all = rows()
    const now = all.indexOf(document.activeElement)
    const to = e.key === 'Home' ? 0 : e.key === 'End' ? all.length - 1 : now + (e.key === 'ArrowDown' ? 1 : -1)
    return take(() => (all[to] || box).focus())
  }
  if (e.key === ' ' && cardNow() && document.activeElement?.tagName !== 'BUTTON') return take(() => root.scrollBy(0, root.clientHeight * 0.8))
  // Any other letter is the start of something he writes.
  if (letter && !left) field()?.focus()
})
const rows = () => [...$('list').querySelectorAll('.row')]
function back() {
  if (popped()) return unpop()
  const c = cardNow()
  if (typing() && c) return c.focus(true), leaves(true)
  if (view === 'deck' && !panel) return ownWindow().then(own => (own ? window.close() : home()))
  if (view === 'screen' && screens.screen()?.back?.()) return
  if (view !== 'home') return home()
  if (list.shown()) return project(null)
  tabs.unpeek()
}
$('back').onclick = () => (view === 'home' ? project(null) : (view === 'screen' && screens.screen()?.back?.()) || home())
$('find').onclick = seek
$('waiting').onclick = () => deck()
$('stop').onclick = hold
$('more').onclick = ({ currentTarget: under }) => {
  const show = (all, label) => pop(all.map(c => ({ ...c, right: c.key, key: true })), { under, label })
  show(menu(rest => show(rest, 'Everything else')), 'Commands')
}

/** From a key in some page the panel is opened only for this, and goes again once he has picked something. */
function seek(passing) {
  find({ alone: query.has('find'), go: t => (passing === true && t.outside ? deck(t.ask) : go(t)), start: text => (home(), (box.value = text), composer.submit()), leave: () => passing === true && window.close() })
}
async function sought() {
  const { find: at } = await chrome.storage.session.get('find')
  if (!at || !panel || document.visibilityState !== 'visible') return
  await chrome.storage.session.remove('find')
  if (Date.now() - at < 3000 && !finding()) seek(true)
}
chrome.storage.session.onChanged.addListener(c => {
  if (c.find?.newValue) sought()
  if (c.hand?.newValue) handed()
})

/** Tabs he right-clicked, or a request from the address bar that couldn't be sent. */
async function handed() {
  const { hand } = await chrome.storage.session.get('hand')
  if (!hand || Date.now() - hand.at > 5000 || document.visibilityState !== 'visible') return
  if (hand.text ? panel : !panel || (await chrome.windows.getCurrent()).id !== hand.window) return
  await chrome.storage.session.remove('hand')
  if (hand.text) {
    home()
    if (!box.value) box.value = hand.text
    box.dispatchEvent(new Event('input'))
    return composer.tip(`${hand.why} Your request stays here.`)
  }
  if (!hand.tabs.length) return composer.tip('Only web pages can go with a task.')
  const give = () => (hand.tabs.forEach(composer.attach), box.focus())
  if (!hand.add) return home(), give()
  const all = [...S.tasks.values()].filter(t => !t.archived).sort((a, b) => (b.id === S.now) - (a.id === S.now) || b.changed - a.changed).slice(0, 30)
  if (!all.length) return home(), give(), composer.tip('There is no task yet, so this is a new one.')
  pop(all.map(t => ({ title: line(t.title), small: line(t.line), key: true, run: () => (go({ id: t.id }), give()) })), { under: $('title'), label: `Add ${hand.tabs.length} tab${hand.tabs.length === 1 ? '' : 's'} to` })
}

// ---- links in what agents write
const about = () => {
  const t = view === 'talk' && S.tasks.get(S.now)
  return t ? { id: t.id, title: t.title, state: t.state } : null
}
root.addEventListener('click', async e => {
  const a = e.target.closest('a[href]')
  if (!a || e.button) return
  e.preventDefault()
  if (e.shiftKey) return tabs.beside({ url: a.href })
  const [url, task, active, quote] = [a.href, about(), !(e.ctrlKey || e.metaKey), a.dataset.quote]
  // Beside his windows, a tab would cover the page he has open in Chrome, or come where he can't see it.
  const own = active && (await ownWindow())
  if (own && !quote && (await call('desk.link', { url }).catch(() => false))) return
  tabs.visit(url, { task, active, mark: { quote, own } })
})
root.addEventListener('auxclick', e => {
  const a = e.target.closest('a[href]')
  if (!a || e.button !== 1) return
  e.preventDefault()
  tabs.visit(a.href, { task: about(), active: false })
})

// ---- the theme of the desktop
onColours(paint)
paint(JSON.parse(localStorage.theme || '{}'))

// ---- after a while away: only then does he know what a phone would be good for. Said once.
onBack(async () => {
  const n = open().filter(a => !a.default).length
  if (!n || localStorage.phone || document.visibilityState !== 'visible' || (await call('reach.phone').catch(() => null))?.until !== 0) return
  localStorage.phone = 'said'
  composer.tip(`${n === 1 ? 'A question' : `${n} questions`} waited while the screen was locked. They can reach your phone.`, 'Set it up', () => screen('setup', 'phone'))
})

// ---- begin
remember()
composer.setup(panel, (id, from) => {
  chrome.runtime.sendMessage({ need: true })
  if (from.startsWith('new') && view === 'home') go({ id })
})
const last = keeps && JSON.parse(localStorage.last || 'null')
if (query.has('deck')) {
  deck(query.get('deck'))
  alone()
} else if (query.has('screen')) screen(query.get('screen'), query.get('of'))
else if (query.has('id')) {
  const at = query.get('at')?.match(/^(\d+):(-?\d+)$/)
  go({ id: query.get('id') }, at && { message: at[1], top: +at[2] })
} else if (last?.id && Date.now() - last.at < 3600_000 && S.tasks.has(last.id)) go({ id: last.id })
else {
  if (query.has('project')) list.show(query.get('project'))
  home()
}
// A terminal question must not hide behind a closed or background panel.
function available() {
  if (document.visibilityState === 'visible' && !query.has('share') && !query.has('find')) subscribe('terminal').catch(() => {})
  else unwatch('terminal')
}
addEventListener('visibilitychange', available)
available()
start()
if (panel) import('./panel/routine-alerts.js')
if (!query.has('share') && !query.has('find')) launcher({ go, start: text => (project(null), composer.begin(text)), column: query.has('last') })
if (panel) import('./panel/reel-offer.js')
// Once: an agent runs in a terminal of his, and nothing here shows it.
if (!query.has('share') && !query.has('find')) onState(({ on }) => on && first())
if (query.has('share')) share(Number(query.get('share')))
sought()
handed()
if (query.has('find')) seek(true)
// Once a minute the times are drawn anew, while he can see them.
setInterval(() => document.visibilityState === 'visible' && touch(), 60_000)
