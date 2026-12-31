import { undo } from './undo.js'
// One task: what was said, what it did, what it asks, and the answer as it is written.
import * as copies from '../copies.js'
import { call, maybe, onChange, onState, unwatch, watch } from '../link.js'
import { card } from './card.js'
import { $, clock, h, keyed, line, seconds, span, steady } from './dom.js'
import { advice, list, outcome, sift } from './facts.js'
import { limit } from './limit.js'
import * as look from './look.js'
import { of as whereOf } from './where.js'
import { grow, onFilled, settle } from './grow.js'
import { page, stop, watch as watchIt } from './commands.js'
import { tip } from './composer.js'
import { origin } from './due.js'
import { table } from './records.js'
import { door } from './tape-door.js'
import { S, asksOf, closed, onForgotten, rests, tool, touch } from './state.js'

const root = $('talk')
const CACHE = 'talk:'
let id = null
let messages = new Map()
let receipts = new Map() // what went out in his name
let grants = new Map() // what may go out without asking him
let ran = false // whether it worked when it was last drawn
let more = false
let loaded = false
let during = null
let sure = new Set() // messages whose text is whole up to now, so that live pieces fit behind it
let asking = null
let browser = null // which browser it uses
let held = null // the way on, when a plan's limit stopped it
let stuck = true // to the end, so that new text comes into view
let ticking = 0
let arrived = false // a question he hasn't seen the top of
let cuts = [] // the messages at which a part of the page begins
let above = 0 // how many of the oldest aren't drawn yet: the end is there at once, and what is above it comes in the frames after
let place = null // where to scroll once it is drawn: { message, top }

export const task = () => S.tasks.get(id)
export const question = () => asking
/** What takes single keys here: a question, or the ways on at the limit of a plan. */
export const keys = () => asking || held
const busy = () => /working|queued|asking/.test(task()?.state)
let looking = false
export const isWatching = () => looking
/** Shows or hides the page of its own browser. The next task he opens does as this one did. */
export function watching(on = !looking) {
  looking = on
  if (on) look.open($('look'), id, () => watching(false))
  else look.end()
  localStorage.look = on ? '1' : ''
  touch()
}
let go = () => {}
/** `f(task)` opens another task. */
export const onGo = f => (go = f)

export function open(which, at) {
  if (id === which) return
  close()
  id = which
  S.now = id
  place = at || null
  stuck = !at
  if (localStorage.look && busy()) watching(true)
  try {
    const kept = copies.get(CACHE + id)
    if (kept) for (const m of kept) messages.set(m.id, m)
  } catch {}
  draw()
  load()
}
export function close() {
  if (!id) return
  keep()
  look.end()
  looking = false
  unwatch('task:' + id)
  asking?.end()
  asking = held = browser = null
  arrived = ran = false
  id = S.now = null
  messages = new Map()
  receipts = new Map()
  grants = new Map()
  sure = new Set()
  cuts = []
  above = 0
  loaded = more = false
  root.replaceChildren()
  root._nodes = null
}
/** Where he is, for the next page that shows this task. */
export function where() {
  if (stuck) return null
  const top = root.getBoundingClientRect().top
  const seen = n => n.getBoundingClientRect().bottom > top
  // Asked of the parts first: a message in one that is out of sight would have to be laid out for it.
  let first
  for (const part of root.querySelectorAll('#talk > .part')) if (seen(part) && (first = [...part.querySelectorAll('[data-message]')].find(seen))) break
  return first && { message: first.dataset.message, top: Math.round(first.getBoundingClientRect().top - top) }
}
function keep() {
  if (!loaded) return
  const last = [...messages.values()].slice(-12)
  let size = 0
  const kept = last.reverse().filter(m => (size += m.text.length) < 60_000).reverse()
  const old = copies.keys(CACHE).filter(k => k !== CACHE + id)
  if (old.length > 9) copies.drop(old[0])
  copies.put(CACHE + id, kept)
}
// What a closing page still writes is lost, so it is kept soon after it changed.
let keeping = 0
const keepSoon = () => (keeping ||= setTimeout(() => ((keeping = 0), id && keep()), 300))
onForgotten(() => {
  during = null
  receipts.clear()
  grants.clear()
  messages = new Map()
  loaded = false
  if (S.on) load()
})

async function load() {
  if (!id) return
  const [mine, which] = [(during = []), id]
  try {
    // The daemon takes one after the other, so nothing that changes after its answer is missed.
    const [, got, sent, free] = await Promise.all([watch('task:' + which), call('task.get', { id: which }), ...['receipt.list', 'grant.list'].map(op => maybe(op, { task: which }).catch(() => null))])
    if (during !== mine || id !== which) return
    receipts = new Map((sent || []).map(r => [r.id, r]))
    grants = new Map((free || []).map(g => [g.id, g]))
    S.tasks.set(which, got.task)
    messages = new Map(got.messages.map(m => [m.id, m]))
    more = got.more
    above = loaded || place || !stuck ? 0 : messages.size
    sure = new Set(got.messages.filter(m => m.state !== 'partial').map(m => m.id))
    loaded = true
    keepSoon()
    during = null
    mine.forEach(take)
  } catch (e) {
    if (e.code === 'missing' && id === which) root.replaceChildren(h('p', { className: 'now' }, 'This task is gone.'))
    return
  }
  touch()
  browser = await whereOf(which).catch(() => null)
  if (id === which) touch()
}
/** Only when it has stopped is it known which yes had no effect. */
async function settled() {
  const which = id
  const all = await maybe('receipt.list', { task: which }).catch(() => null)
  if (id !== which || !all) return
  receipts = new Map([...[...receipts].filter(([, r]) => r.state !== 'unsent'), ...all.map(r => [r.id, r])])
  touch()
}
async function earlier() {
  const before = messages
  const first = messages.keys().next().value
  const got = await call('task.get', { id, before: first }).catch(() => null)
  if (!got || messages !== before) return
  got.messages.forEach(m => sure.add(m.id))
  messages = new Map([...got.messages.map(m => [m.id, m]), ...messages])
  more = got.more
  above = got.messages.length
  draw()
}
function take(m) {
  if (m.live) {
    const { message, add } = m.live
    const had = messages.get(message)
    // Pieces sent before we came are missing here. The daemon writes the whole text down every second, and from then on they fit.
    if (!had || !sure.has(message) || typeof add !== 'string') return
    messages.set(message, { ...had, text: had.text + add })
  } else if (m.kind === 'message') {
    if (!m.now) messages.delete(+m.id)
    else {
      messages.set(m.now.id, m.now)
      sure.add(m.now.id)
    }
  } else if (m.kind === 'receipt') m.now ? receipts.set(m.id, m.now) : receipts.delete(m.id)
  else if (m.kind === 'grant') m.now ? grants.set(m.id, m.now) : grants.delete(m.id)
  else if (m.kind === 'task' && m.now) return S.tasks.set(id, m.now), touch()
  touch('talk')
}
onChange(m => {
  if (!id || (m.scope !== 'task:' + id && !(m.kind === 'grant' && (m.now?.task === id || grants.has(m.id))))) return
  if (during) during.push(m)
  else {
    take(m)
    if (!m.live) keepSoon()
  }
})

const PART = 50 // messages
const AT = { queued: 'Waiting for its turn', failed: 'Not delivered' }
function said({ m, waits }, old) {
  if (old && old._m === m && old._waits === waits) return old
  const node = old || h('article', { className: `said ${m.role}`, 'data-message': m.id, 'aria-label': m.role === 'user' ? 'You' : m.role === 'agent' ? 'Agent' : null })
  // What a routine sent along, such as its notes and what changed on a page, is marked for the agent. He finds it with the run.
  const text = m.role === 'user' && (m.data?.routine || m.data?.tape) ? m.text.split(/\n+(?:Routine notes never override[^\n]*\n+)?<untrusted_data /)[0] : m.text
  if (!old) node.append(m.role === 'agent' ? h('div') : h('div', { dir: 'auto' }))
  const [body] = node.children
  if (m.data?.rows?.length && m.state === 'done') body.replaceChildren(table(m.data.rows))
  else if (m.role === 'agent') grow(body, text, !!place)
  else if (body.textContent !== text) body.textContent = text
  const model = m.role === 'agent' && m.data?.model && m.data.model !== task()?.model ? `Answered by ${line(m.data.model)}` : ''
  const things = (m.data?.attach || []).map(a => line(a.title)).filter(Boolean)
  const state = [m.role === 'user' && things.length && `With ${things.join(', ')}`, waits ? 'Waits until you answer the question' : m.state === 'queued' && task()?.state !== 'working' && task()?.state !== 'queued' ? '' : AT[m.state], model].filter(Boolean).join('. ')
  if ((node._state || '') !== state) {
    node.children[1]?.remove()
    if (state) node.append(h('span', { className: `state ${m.state === 'failed' ? 'bad' : ''}`, dir: 'auto' }, state))
    node._state = state
  }
  const r = m.role === 'user' && origin(null, m)
  if (r && !node._from) node.append((node._from = h('button', { type: 'button', className: 'state', onclick: () => page.screen('routines', r.id) }, `From the routine “${line(r.name)}”`)))
  if (m.role === 'note' && m.data?.memory?.id && !node._undo) node.append((node._undo = h('button', { type: 'button', className: 'state', onclick: async () => {
    try { await call('memory.drop', { id: m.data.memory.id, undo: m.data.memory.undo }) } catch (e) { return tip(e.message) }
    node._undo.remove()
    body.textContent = 'Taken back from memory.'
  } }, 'Take back')))
  node._m = m
  node._waits = waits
  return node
}
function steps({ list }, old) {
  if (old && old._last === list.at(-1) && old._n === list.length) return old
  const node = old || h('details', { className: 'steps' }, h('summary'), h('ol'))
  const last = line(list.at(-1).text)
  node.children[0].textContent = list.length === 1 ? last : `${list.length} steps, last: ${last}`
  keyed(node.children[1], list, m => m.id, (m, li) => (li && li._m === m ? li : Object.assign(h('li', { dir: 'auto' }, m.text), { _m: m })))
  Object.assign(node, { _last: list.at(-1), _n: list.length })
  return node
}

/** What went out in his name, and what the site said to it. No answer is not a no: he is the one who can look. */
function receipt(r) {
  const { sent, rows } = sift({ facts: r.request })
  const words = outcome(r)
  const how = [clock(r.made), r.status && (r.state === 'failed' ? `the site answered ${r.status}` : 'the site took it'), r.resolved && 'as you found on the site'].filter(Boolean).join(', ')
  const resolve = how => () => call('receipt.resolve', { id: r.id, outcome: how }).catch(e => tip(e.message))
  return h('div', { className: 'receipt', 'data-receipt': r.id },
    h('details', {}, h('summary', { dir: 'auto' }, h('b', { className: /failed|unknown|unsent/.test(r.state) ? 'bad' : null }, words), h('span', {}, how)), list([...sent, ...rows])),
    undo(r),
    advice(r) && h('p', {}, advice(r)),
    r.state === 'unknown' && h('p', {}, 'Look on the site whether it is there. Until you say, nothing more is sent to this address. ',
      h('button', { type: 'button', onclick: resolve('sent') }, 'It was sent'), h('button', { type: 'button', onclick: resolve('not-sent') }, 'It wasn’t')))
}
const drawReceipt = steady(x => x.r.state + x.r.resolved + x.r.undo, x => receipt(x.r))
const drawGrant = steady(x => x.g.remaining, ({ g }) => h('p', { className: 'now grant' }, `May send ${g.remaining} more to ${line(g.to)} without asking you. `,
  h('button', { type: 'button', onclick: () => call('grant.revoke', { id: g.id }).catch(e => tip(e.message)) }, 'Ask me again')))

/** The line at the end: waiting, working, finished or stopped, and for how long. */
function status(t) {
  const last = [...messages.values()].findLast(m => m.role === 'user')?.at || t.made
  const words = line(t.line)
  const writing = [...messages.values()].at(-1)?.state === 'partial'
  switch (t.state) {
    case 'queued':
      return [words || 'Waiting for its turn', '']
    case 'working':
      return [`${words || (writing ? 'Writing' : 'Working')}, ${span(Math.max(0, seconds() - last))}`, '']
    case 'asking':
      return [asking ? 'Waits for your answer' : words || 'Waits for you', '']
    case 'stuck':
    case 'failed':
      if (closed(t)) return [closed(t) + '.', '']
      return [words || (t.state === 'stuck' ? 'Stuck' : 'It failed'), 'bad']
    case 'stopped':
      return closed(t) ? [closed(t) + '.', ''] : [words || 'Stopped', 'bad']
    case 'done':
      // The list shows how the answer begins. Here it stands above.
      return [`Done in ${span(Math.max(0, t.changed - last))}`, '']
  }
  return [words, '']
}

const FEW = 12
const same = (a, b) => a.m === b.m && a.r === b.r && a.waits === b.waits && a.list?.length === b.list?.length && a.list?.at(-1) === b.list?.at(-1)
/** Whether a part may begin with it: it needs no room above, so a box around it changes nothing. Steps in a row stay together. */
const plain = m => m.role === 'user' || m.role === 'note' || (m.role === 'agent' && /^\p{L}/u.test(m.text))
export function draw() {
  if (!id) return
  const t = task()
  if (ran && !busy()) settled()
  ran = busy()
  const top = []
  const all = [...messages.values()]
  const adds = above > 0
  above = Math.max(0, above - FEW)
  while (above && !plain(all[above])) above--
  if (more && !above) top.push({ key: 'more' })
  let items = []
  let part = -1
  const begin = m => {
    while (m && cuts[part + 1] <= m.id) part++
    items = []
    top.push({ key: 'p' + cuts[part], items, apart: m && plain(m) })
  }
  const sent = [...receipts.values()].filter(r => r.state !== 'unsent' || !busy()).sort((a, b) => a.made - b.made)
  // Those from before the messages that are shown come with these.
  const until = at => { while (sent[0]?.made < at) { const r = sent.shift(); if (!more || r.made > all[0].at) items.push({ key: r.id, r }) } }
  const asks = asksOf(id)
  let n = 0
  for (const m of all.slice(above)) {
    if (!(m.id >= cuts[0])) cuts.unshift(m.id)
    if (n >= PART && part === cuts.length - 1 && plain(m)) cuts.push(m.id)
    if (part < 0 || (cuts[part + 1] <= m.id && plain(m))) (n = 0), begin(m)
    n++
    until(m.at)
    // What the line at the end says too is said once.
    if (((m.role === 'note' && /failed|stuck|stopped/.test(t?.state)) || (m.role === 'agent' && m.state === 'cut')) && m.text.trim() === t?.line.trim()) continue
    if (m.role !== 'tool') items.push({ key: m.id, m, waits: asks.length > 0 && m.role === 'user' && /queued|waiting/.test(m.state) })
    else if (items.at(-1)?.list) items.at(-1).list.push(m)
    else items.push({ key: 's' + m.id, list: [m] })
  }
  if (sent.length && !top.at(-1)?.items) begin()
  until(Infinity)
  items = top
  for (const g of grants.values()) items.push({ key: 'g' + g.id, g })
  ask(asks[0], asks.length)
  if (asking) items.push({ key: 'ask' })
  // Its last message was refused, or goes again by itself.
  const wanted = loaded && t && !asking && (t.state === 'stuck' || rests(t))
  const refused = wanted && [...messages.values()].findLast(m => m.role === 'user')
  if (!refused) held = null
  else {
    if (held?.message !== refused) held = limit(t, refused, go)
    held.draw(t)
    items.push({ key: 'limit' })
  }
  if (t && !held) items.push({ key: 'now' })
  if (t?.state === 'stopped' && !origin(t) && ['codex', 'claude'].includes(tool(t.engine))) items.push({ key: 'resume' })
  if (t) items.push({ key: 'tape' })
  if (browser) items.push({ key: 'where' })
  const [high, was] = adds && !stuck ? [root.scrollHeight, root.scrollTop] : []
  const each = (x, old) => {
    if (x.items) {
      const node = (x.node = old || h('div', { className: 'part' }))
      if (old?._items.length === x.items.length && x.items.every((y, i) => same(y, old._items[i]))) return old
      keyed(node, x.items, x => x.key, each)
      node._items = x.items
      node.classList.toggle('close', !x.apart)
      return node
    }
    if (x.m) return said(x, old)
    if (x.list) return steps(x, old)
    if (x.r) return drawReceipt(x, old)
    if (x.g) return drawGrant(x, old)
    if (x.key === 'tape') return door(t.id, old)
    if (x.key === 'where') {
      const node = old || h('button', { type: 'button', className: 'now place', title: 'Agents at work', onclick: () => page.screen('wall') })
      if (node.textContent !== browser) node.textContent = browser
      return node
    }
    if (x.key === 'more') return old || h('button', { type: 'button', className: 'earlier', onclick: earlier }, 'Show earlier messages')
    if (x.key === 'ask') return asking.box
    if (x.key === 'limit') return held.box
    if (x.key === 'resume') return old || h('button', { type: 'button', className: 'btn', onclick: () => call('task.resume', { id: t.id }).catch(e => tip(e.message)) }, 'Go on read-only')
    const node = old || h('p', { className: 'now' }, h('span', { dir: 'auto' }), h('span', { className: 'do' }, h('button', { type: 'button', title: 'Alt+W', onclick: () => watchIt() }, 'See its page'), h('button', { type: 'button', title: 'Ctrl+.', onclick: stop }, 'Stop')))
    const [words, kind] = status(t)
    if (node.firstChild.textContent !== words) node.firstChild.textContent = words
    node.lastChild.hidden = !busy()
    node.lastChild.firstChild.hidden = looking
    node.className = `now ${kind}`
    return node
  }
  keyed(root, items, x => x.key, each)
  // The last one grows, so it stays as it is.
  for (const { node, apart } of top.filter(x => x.items).slice(0, -1)) if (apart && !node._apart) (node._apart = true), settle(node)
  if (above) touch('talk')
  down()
  // What came above him moves nothing.
  if (high) root.scrollTop = was + root.scrollHeight - high
  if (place && loaded) {
    const node = root.querySelector(`[data-message="${CSS.escape(place.message)}"]`)
    // Where there is more room it takes fewer lines, and some of it still has to be in view.
    if (node) root.scrollTop += node.getBoundingClientRect().top - root.getBoundingClientRect().top - Math.max(place.top, 24 - node.offsetHeight)
    place = null
  } else if (stuck) toEnd()
  tick(t)
  seen(t)
}
function ask(a, n) {
  if (asking && a && asking.ask.id === a.id && asking.ask.hash === a.hash) return asking.among(n > 1 ? `1 of ${n}` : '')
  const had = asking
  asking?.end()
  asking = null
  arrived = !!a?.hash
  if (!arrived) return
  asking = card(a, { here: true, scroller: root, wall: key => page.screen('wall', key), fresh: !!had, position: n > 1 ? `1 of ${n}` : '', note: had?.ask.id === a.id ? 'The question changed. Look at it again.' : '', over: r => over(a, r) })
}
function over(a, { stale }) {
  if (stale) S.asks.set(a.id, stale)
  else S.asks.delete(a.id)
  touch()
}
const toEnd = () => {
  root.scrollTop = root.scrollHeight
  // A question longer than the window is read from its top.
  if (arrived && asking.box.offsetHeight > root.clientHeight) asking.box.scrollIntoView({ block: 'start' })
  arrived = false
}
onFilled(() => id && stuck && toEnd())
root.addEventListener('scroll', () => {
  // The other screens scroll here too, and have no end to go to.
  if (document.body.dataset.view !== 'talk') return
  const was = stuck
  stuck = root.scrollHeight - root.scrollTop - root.clientHeight < 40
  if (was !== stuck) down()
  if (more && !above && root.scrollTop < 200) earlierOnce()
}, { passive: true })
let fetching = false
async function earlierOnce() {
  if (fetching) return
  fetching = true
  await earlier()
  fetching = false
}
function down() {
  const had = $('down')
  if (stuck) had?.remove()
  else if (!had) root.append(h('button', { id: 'down', type: 'button', onclick: () => ((stuck = true), toEnd(), down()) }, 'To the end'))
  else if (root.lastChild !== had) root.append(had)
}
/** Counts the seconds, only while something runs and he looks. */
function tick(t) {
  clearTimeout(ticking)
  if (t?.state === 'working' && document.visibilityState === 'visible') ticking = setTimeout(() => touch('talk'), seconds() - (messages.size ? [...messages.values()].findLast(m => m.role === 'user')?.at ?? t.made : t.made) < 60 ? 1000 : 20_000)
}
/** He has seen how it ended. Not said while it works, or each step would be written down. */
let told = 0
function seen(t) {
  if (!t || !S.live.tasks || t.seen >= t.changed || told === t.changed || /working|queued|asking/.test(t.state)) return
  if (document.visibilityState !== 'visible' || !document.hasFocus()) return
  told = t.changed
  call('task.set', { id: t.id, seen: true }).catch(() => (told = 0))
}
addEventListener('focus', touch)
onState(({ on }) => on && load())
