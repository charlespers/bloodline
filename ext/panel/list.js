// His tasks and the other agents, sorted by who waits for him.
import { $, ago, h, keyed, line, steady } from './dom.js'
import { page } from './commands.js'
import { coming, needy, news } from './due.js'
import { asking, check, look, none, offers } from './plans.js'
import { S, broke, closed, open, place, threadOf, who } from './state.js'
import { headline } from './facts.js'
import { unseen } from './terminals.js'

const LOUD = { asking: ['ask', 'Asks you'], stuck: ['bad', 'Stuck'], failed: ['bad', 'Failed'], stopped: ['bad', 'Stopped'], working: ['run', 'Working'], queued: ['', 'Waiting for its turn'] }
let project = null // shown alone, by id
let all = false // whether the older ones are shown
export const shown = () => project
export function show(id) {
  project = id
  all = false
}

/** The piece of the line at the left edge that says how it stands. */
export function mark(state, fresh = false, his = false) {
  const [kind, words] = (!his && LOUD[state]) || (fresh ? ['new', 'New'] : ['', ''])
  return h('span', { className: `mark ${kind}`, 'aria-label': words || null, role: words ? 'img' : null })
}
/** The row used in every list. `sign` is a piece of the line. In a list of choices, `chosen` is '✓' or nothing. */
export function row({ sign, chosen, title, right, small, tag = 'button', key, ...more }) {
  const props = tag === 'button' ? { type: 'button' } : {}
  return h(tag, { ...props, ...more, className: `row ${small ? '' : 'one'} ${chosen === undefined ? '' : 'signed'} ${more.className || ''}` }, chosen === undefined ? sign instanceof Node && sign : h('span', { className: 'sign' }, chosen),
    h('b', { dir: 'auto' }, title), h(key ? 'kbd' : 'time', {}, right || ''), small ? h('small', { dir: 'auto' }, small) : null)
}

/** What is in the list, by section. Exported for the header and the tests. */
export function sections() {
  const asks = open()
  const waiting = new Set(asks.map(a => a.task).filter(Boolean))
  const mine = t => !project || t.project === project
  const everyone = [...S.tasks.values(), ...S.threads.values(), ...S.far.values()].filter(t => !t.archived && mine(t))
  const need = []
  const had = new Set()
  for (const a of asks) {
    const owner = S.tasks.get(a.task) || threadOf(a.source) || (a.source?.startsWith('far:') && S.far.get(a.source.split(':')[2]))
    if (project && owner?.project !== project) continue
    if (owner && had.has(owner.id)) continue
    if (owner) had.add(owner.id)
    need.push(owner ? { ...owner, state: 'asking', line: headline(a), changed: a.made, ask: a.id } : { id: a.id, state: 'asking', title: a.title, line: who(a.source), changed: a.made, ask: a.id, loose: true })
  }
  // One that fails is there once, as the routine, and leads to its runs.
  const routines = needy().filter(mine)
  const told = new Set(routines.map(r => 'routine:' + r.id))
  const rest = everyone.filter(t => !had.has(t.id) && !(told.has(t.source) && broke(t)))
  // In a terminal and idle: he hasn't written to it yet, or has interrupted it. That is neither work nor done.
  const idle = t => /^(claude|codex):/.test(t.id) && t.state === 'idle'
  const by = where => rest.filter(t => !idle(t) && place(t, waiting) === where)
  need.push(...[...by('need'), ...routines].sort((a, b) => b.changed - a.changed))
  const today = new Date().setHours(0, 0, 0, 0) / 1000
  const past = by('past').sort((a, b) => b.changed - a.changed)
  const fresh = past.filter(t => t.changed >= today)
  return {
    news: news().filter(mine),
    idle: rest.filter(t => idle(t) && t.changed >= today).sort((a, b) => b.changed - a.changed),
    need,
    // In the order they were made: a list that moves under the mouse is one where he clicks the wrong thing.
    work: by('work').sort((a, b) => (b.made || 0) - (a.made || 0)),
    broke: fresh.filter(broke),
    today: fresh.filter(t => !broke(t)),
    older: past.filter(t => t.changed < today),
  }
}

const taskRow = open => steady(
  t => [t.state, t.title, t.line, t.changed, ago(t.changed), t.seen >= t.changed, t.ask, t.app, S.now === t.id].join('\n'),
  t => {
    const fresh = /^(done|idle)$/.test(t.state) && t.changed > t.seen
    // One that is done and that he has read needs no second line. It is there to go back to.
    const small = /^(done|idle)$/.test(t.state) && !fresh && !t.outside ? '' : [t.app, closed(t) || line(t.line)].filter(Boolean).join(': ')
    return row({
      tag: 'a', href: t.far ? (t.ask ? `task.html?deck=${t.ask}` : `task.html?screen=far&of=${t.id}`) : t.routine ? `task.html?screen=routines&of=${t.news || t.id}` : t.loose || (t.outside && t.ask) ? `task.html?deck=${t.ask}` : t.outside ? `task.html?screen=agent&of=${encodeURIComponent(t.id)}` : `task.html?id=${t.id}`, className: fresh ? 'new' : '', 'data-id': t.id,
      'aria-current': S.now === t.id ? 'true' : null, sign: mark(t.state, fresh, !!closed(t)), title: line(t.title), right: ago(t.changed), small,
      onclick: e => {
        if (e.ctrlKey || e.metaKey || e.shiftKey || e.button) return
        e.preventDefault()
        open(t)
      },
    })
  },
)

/** `go(task)` opens one, `pick(project)` shows a project alone. */
export function draw(go, pick) {
  const { news, idle, need, work, broke, today, older } = sections()
  const parts = []
  const add = (name, rows, more) => rows.length && parts.push({ name, rows, more })
  if (project) parts.push({ name: 'Project', next: { title: 'Its folder, memory and routines', run: () => page.screen('project', project) } })
  add('News', news)
  add('Needs you', need, String(need.length))
  add('Working', work, String(work.length))
  const hidden = !project && unseen()
  if (hidden) parts.push({ name: 'In a terminal', plans: [hidden] })
  else add('In a terminal', idle)
  add('Not finished', broke)
  add('Done today', today)
  if (none() && !project) {
    look()
    // Below his tasks: it grows while the sign-ins are looked at, and rows must not move under the mouse.
    parts.push({ name: 'Connect a plan', plans: offers(), more: h('button', { type: 'button', disabled: asking(), onclick: check }, 'Look again') })
  }
  const projects = [...S.projects.values()].filter(p => !p.archived)
  if (!project && projects.length) parts.push({ name: 'Projects', projects })
  const next = !project && coming()
  if (next) parts.push({ name: 'Routines', next })
  if (older.length) parts.push({ name: 'Earlier', rows: all ? older.slice(0, 1000) : [], more: h('button', { type: 'button', onclick: () => { all = !all; draw(go, pick) } }, all ? 'Hide' : `Show ${older.length}`) })
  if (!parts.some(p => p.name !== 'Project')) parts.push({ name: '', rows: [], empty: S.live.tasks || !S.why })
  const rows = taskRow(go)
  const count = p => {
    const n = [...S.tasks.values()].filter(t => t.project === p.id && !t.archived).length
    return n ? `${n} task${n === 1 ? '' : 's'}` : ''
  }
  keyed($('list'), parts, p => p.name, (p, old) => {
    const node = old || h('section', { className: p.name === 'Needs you' ? 'need' : '' }, h('h2'), h('div'))
    const [head, body] = node.children
    if (typeof p.more !== 'string' || head.lastChild?.textContent !== p.more) head.replaceChildren(p.name, p.more ? h('span', {}, p.more) : '')
    head.hidden = !p.name
    if (p.empty !== undefined) body.replaceChildren(p.empty ? h('p', { className: 'nothing' }, project ? 'No tasks in this project yet.' : 'No tasks yet. Write one below.') : '')
    else if (p.plans) keyed(body, p.plans, x => x.id, steady(x => JSON.stringify(x), ({ id, run, off, plain, ...x }) => row({ ...x, className: 'plan', 'data-plan': id, disabled: !!off || !!plain, onclick: run })))
    else if (p.projects) keyed(body, p.projects, x => x.id, steady(x => x.name + count(x), x => row({ sign: mark(), title: line(x.name), right: count(x), onclick: () => pick(x), 'data-project': x.id })))
    else if (p.next) keyed(body, [p.next], () => 0, steady(x => x.title + x.right, x => row({ sign: mark(), title: x.title, right: x.right, onclick: x.run || (() => page.screen('routines')) })))
    else keyed(body, p.rows, t => t.id, rows)
    return node
  })
}
