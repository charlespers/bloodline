// What the panel knows: tasks, questions, projects and other agents. First from the copy it kept, then from the daemon.
import * as copies from '../copies.js'
import { follow, isOff } from '../pages.js'
import { call, cancelRetries, connect, disconnect, maybe, onChange, onForgot, onState, watch } from '../link.js'

export const S = {
  on: false,
  why: null,
  tasks: new Map(),
  far: new Map(),
  asks: new Map(),
  threads: new Map(),
  projects: new Map(),
  routines: new Map(),
  alerts: new Map(),
  eyes: new Map(), // what he watches on pages: see eye.js
  engines: null,
  skills: null,
  paused: false, // whether every agent is held
  locked: false, // whether the sign-ins he saved wait for him to unlock them
  away: false, // whether he keeps the pages of this Chrome from the workspace
  /** Which of them came from the daemon since we are connected. Without that, nobody may answer, and an empty list proves nothing. */
  live: { tasks: false, projects: false, asks: false, projects: false },
}
const LISTS = ['tasks', 'asks', 'threads', 'projects', 'routines']
const listeners = new Set()
let asked = 0
let wide = false // whether more than the open task has changed
/** Calls back once per frame in which something changed, with 'talk' when that was only in the open task. */
export const listen = f => listeners.add(f)
export function touch(only) {
  if (only !== 'talk') wide = true
  asked ||= requestAnimationFrame(() => {
    asked = 0
    if (pressed) return (missed = true)
    const what = wide ? undefined : 'talk'
    wide = false
    listeners.forEach(f => f(what))
  })
}
// Nothing is drawn anew while a button of the mouse is down: a row that is replaced under it loses the click.
let pressed = false
let missed = false
const released = () => setTimeout(() => {
  pressed = false
  if (missed) touch()
  missed = false
})
addEventListener('pointerdown', () => (pressed = true), true)
for (const end of ['pointerup', 'pointercancel']) addEventListener(end, released, true)
// The window's own, not that of the box, which loses the keyboard with every press.
addEventListener('blur', e => e.target === window && released())

// ---- the copy for the first paint
const KEPT = 'kept'
const short = (t, n) => (typeof t === 'string' && t.length > n ? t.slice(0, n) : t)
export function remember() {
  const kept = copies.get(KEPT) || {}
  for (const list of LISTS) for (const row of kept[list] || []) S[list].set(row.id, row)
  S.engines = kept.engines || null
}
let keeping = 0
let kept = 0 // when that was
function keep() {
  // Soon, because what a closing page still writes is lost. But while agents work something changes all the time, and this is written
  // whole: then every five seconds. A page nobody sees has written it when it went out of sight.
  if (document.visibilityState === 'visible') keeping ||= setTimeout(keepNow, Math.max(200, kept + 5000 - Date.now()))
}
export function keepNow() {
  clearTimeout(keeping)
  keeping = 0
  if (!S.live.tasks) return
  kept = Date.now()
  const copy = { engines: S.engines }
  copy.tasks = needy([...S.tasks.values()]).slice(0, 200).map(t => ({ ...t, title: short(t.title, 200), line: short(t.line, 200) }))
  // Only what a row shows: the question itself is looked at live.
  copy.asks = open().map(({ id, kind, source, task, title, made, default: d }) => ({ id, kind, source, task, title: short(title, 200), made, default: d, old: true }))
  copy.threads = [...S.threads.values()].slice(0, 100)
  copy.projects = [...S.projects.values()]
  copy.routines = [...S.routines.values()].map(r => ({ ...r, instructions: short(r.instructions, 200), next_three: undefined }))
  copies.put(KEPT, copy)
}

// ---- what he had forgotten is gone from here too
let forgot = +(localStorage.forgot || 0)
const forgotten = new Set()
export const onForgotten = f => forgotten.add(f)
/** `at` is when. Every page throws away what it holds, and the copies they share. */
async function forget(at) {
  if (!(at > forgot)) return
  forgot = at
  cancelRetries()
  during = null
  S.live.tasks = S.live.asks = S.live.projects = false
  const erased = copies.erase((k, is) => k.startsWith('draft:') && is?.own)
  clearTimeout(keeping)
  keeping = 0
  for (const list of [...LISTS, 'far', 'alerts', 'eyes']) S[list].clear()
  forgotten.forEach(f => f())
  touch()
  // What he wrote here and nobody else has yet is no copy.
  await erased
  localStorage.forgot = Math.max(at, +(localStorage.forgot || 0))
  await chrome.storage.session.remove('hand')
  // Chrome has the names of tasks too, as the titles of our own pages.
  const here = location.origin
  for (const p of await chrome.history.search({ text: '', startTime: 0, maxResults: 100_000 }).catch(() => [])) if (p.url.startsWith(here)) chrome.history.deleteUrl({ url: p.url })
  chrome.runtime.sendMessage({ forgot: at }).catch(() => {})
}
onForgot(forget)
addEventListener('storage', e => {
  if (e.key === 'forgot' && +e.newValue > forgot) forget(+e.newValue).then(() => S.on && load())
})

// ---- from the daemon
const put = (map, rows, key = 'id') => {
  map.clear()
  for (const r of rows) map.set(r[key], r)
}
const lists = {
  far: { op: 'far.jobs', arg: {} },
  tasks: { op: 'task.list', arg: { limit: 1000 } },
  projects: { op: 'project.list', arg: {} },
  asks: { op: 'ask.list', arg: {} },
  threads: { op: 'thread.list', arg: {} },
  routines: { op: 'routine.list', arg: {} },
  alerts: { op: 'routine.alerts', arg: { limit: 100 } },
  eyes: { op: 'eye.list', arg: {} },
}
// Changes that arrive while a list is on its way. The list may be older than they are, so they are done again after it.
let during = null
async function load() {
  S.live.tasks = S.live.asks = S.live.projects = false
  const mine = (during = [])
  const get = async name => {
    try {
      const rows = await maybe(lists[name].op, lists[name].arg)
      if (during !== mine) return
      put(S[name], name === 'threads' ? (rows || []).map(thread) : rows || [])
      if (name in S.live) S.live[name] = rows !== null
    } catch (e) {
      if (e.code !== 'off') S.why = e
    }
  }
  await Promise.all([...Object.keys(lists).map(get), engines(), desk(), locks()])
  if (during !== mine) return
  during = null
  mine.forEach(take)
  await strays()
  touch()
  keep()
}
/** An agent nobody has written to yet has only a number. It goes by what it is and where it runs. */
function called(t) {
  const id = t.id ?? t.key ?? ''
  const title = t.title || t.name || id
  const [app, place] = [FROM[id.split(':')[0]], (t.folder || '').split('/').pop()]
  return title === id && app ? { title: place ? `${app} in ${place}` : app, unused: true } : { title, app: [app, place].filter(Boolean).join(', ') }
}
/** Threads are drawn as tasks are. */
const thread = t => ({ line: '', ...t, ...called(t), id: t.id ?? t.key, state: t.state || 'working', changed: t.changed ?? t.at ?? 0, seen: Infinity, outside: true })
/** The list has the newest tasks only. One that waits for him may be older, and must not be missing. */
async function strays() {
  const want = new Set(open().map(a => a.task).filter(id => id && !S.tasks.has(id)))
  await Promise.all([...want].map(async id => {
    const got = await call('task.get', { id, limit: 1 }).catch(() => null)
    if (got) S.tasks.set(id, got.task)
  }))
}
/** The tool behind a plan: "claude@work" is Claude Code with another account. */
export const tool = id => String(id || '').split('@')[0]
export async function engines() {
  const list = await maybe('engine.list').catch(() => null)
  if (list) S.engines = list
  else if (S.on) S.engines = null
  touch()
}
export async function skills() {
  S.skills ??= (await maybe('skill.list').catch(() => null)) || []
  return S.skills
}
/** Whether there are sign-ins that nobody can use before he unlocks them. */
async function locks() {
  const s = await maybe('login.status').catch(() => null)
  S.locked = !!s && s.enrolled && s.locked && s.logins.encrypted > 0
  touch()
}
let gone = false // his screen is locked
export let back = () => {}
/** Calls when he has unlocked his screen. */
export const onBack = f => (back = f)
export let colours = () => {}
export const onColours = f => (colours = f)
/** Colours, and whether everything is held. */
function now(d) {
  if (d?.theme?.colors) colours(d.theme.colors)
  if (typeof d?.paused === 'boolean') S.paused = d.paused
  if (typeof d?.quiet === 'boolean') {
    const was = gone
    gone = d.why === 'away'
    if (was && !gone) back()
  }
  if (d?.pages) follow(d.pages, call).catch(() => {})
}
const desk = () => Promise.all(['desk.state', 'agents.state'].map(async op => now(await maybe(op).catch(() => null))))
const pages = async () => {
  S.away = await isOff()
  touch()
}

function take(m) {
  if (m.scope === 'desk') return now(m.live)
  if (m.live) return
  const { kind, id, now: row, scope } = m
  if (kind === 'forgot') return void forget(Number(row?.at ?? row) || Date.now() / 1000).then(load)
  const map = { far: S.far, task: S.tasks, ask: S.asks, thread: S.threads, project: S.projects, routine: S.routines, alert: S.alerts, eye: scope === 'eyes' && S.eyes }[kind]
  if (scope === 'engines') return void engines()
  if (scope === 'logins') return void locks()
  if (scope === 'skills') return void (S.skills = null)
  if (kind === 'agents') now(row)
  else if (!map || scope.startsWith('task:')) return
  else if (row) map.set(id, kind === 'thread' ? thread(row) : row)
  else map.delete(id)
  if (kind === 'ask' && row?.task && !S.tasks.has(row.task) && !during) strays().then(touch)
  touch()
  keep()
}

/** Open questions: the ones that hold an agent up first, oldest first, then those that answer themselves in time. */
export const open = () => [...S.asks.values()].filter(a => !a.state || a.state === 'open').sort((a, b) => !!a.default - !!b.default || (a.default ? a.default.at - b.default.at : a.made - b.made))
export const asksOf = id => open().filter(a => a.task === id)

/** What ended because he wanted it to, in words. Nothing went wrong then, and nothing waits for him. */
export const closed = t => (t.state === 'stopped' && t.line === 'Stopped' ? 'You stopped it' : /^(failed|stopped)$/.test(t.state) && /you said no/i.test(t.line) ? `You said no${/sent: \d/i.test(t.line) ? `. ${t.line.match(/sent: (\d+)/i)[1]} went out before that` : ', and nothing was sent'}` : '')
export const broke = t => /^(failed|stopped)$/.test(t.state) && !closed(t)
/** Held up by a plan's limit, and sent again when that ends. */
export const rests = t => t.state === 'idle' && /^Goes on by itself/.test(t.line)
/** Where a task belongs in the list: "need", "work" or "past". */
export function place(t, waiting) {
  if (waiting.has(t.id) || t.state === 'asking' || t.state === 'stuck') return 'need'
  if (broke(t) && t.changed > t.seen) return 'need'
  return t.state === 'working' || t.state === 'queued' || rests(t) ? 'work' : 'past'
}
/** Those that wait first, then those at work, then the newest. */
function needy(tasks) {
  const waiting = new Set(open().map(a => a.task))
  const rank = { need: 0, work: 1, past: 2 }
  return tasks.sort((a, b) => rank[place(a, waiting)] - rank[place(b, waiting)] || b.changed - a.changed)
}

/** The thread a question comes from. One that asked over MCP goes by its number alone. */
export function threadOf(source = '') {
  if (S.threads.has(source)) return S.threads.get(source)
  const end = source.startsWith('thread:') && source.slice(6)
  return end ? [...S.threads.values()].find(t => t.id.endsWith(end)) : undefined
}
export const asksFrom = id => open().filter(a => threadOf(a.source)?.id === id)
export const APPS = { claude: 'Claude Code in a terminal', codex: 'Codex in a terminal', t3: 'T3 Code' }
const FROM = { claude: 'Claude Code', codex: 'Codex', t3: 'T3 Code', thread: 'An agent', routine: 'Routine', agent: 'An agent', login: 'A saved sign-in', checkout: 'Checkout' }
/** Who asks, in words. */
export function who(source = '') {
  const [kind, id] = [source.split(':')[0], source.slice(source.indexOf(':') + 1)]
  if (kind === 'undo') return 'Undo a send'
  if (kind === 'far') return 'Remote · ' + id.split(':')[0]
  if (kind === 'show') return '/' + id
  if (kind === 'task') return S.tasks.get(id)?.title || 'A task'
  const known = threadOf(source)
  return known?.unused ? known.title : known ? `${known.title}, ${FROM[known.id.split(':')[0]] || FROM[kind] || kind}` : FROM[kind] || source || 'An agent'
}

/** Loads now, and each time the connection comes back. */
export function start() {
  watch('tasks', 'asks', 'threads', 'engines', 'skills', 'desk', 'routines', 'logins', 'eyes')
  chrome.storage.local.onChanged.addListener(c => c.pages && pages())
  pages()
  onChange(m => {
    if (during && !m.live) during.push(m)
    take(m)
  })
  onState(({ on, why }) => {
    S.on = on
    S.why = why
    if (!on) S.live.tasks = S.live.asks = S.live.projects = false
    touch()
    if (on) load()
  })
  // A page nobody sees lets go after a while, so that the daemon can end when it has nothing to do.
  let away = 0
  const look = () => {
    clearTimeout(away)
    if (document.visibilityState === 'visible') connect()
    else {
      away = setTimeout(disconnect, 60_000)
      if (keeping) keepNow()
    }
  }
  document.addEventListener('visibilitychange', look)
  addEventListener('pagehide', keepNow)
  look()
}
/** The name a task's browser goes by. A routine keeps one over all its runs. */
export const keyOf = async task => (await call('wall.list')).find(x => x.task === task)?.key || 'task-' + task
