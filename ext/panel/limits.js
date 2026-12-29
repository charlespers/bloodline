// What all routines together may use in a day and a week, and a routine tried without running it: no agent starts, and nothing is kept.
import { call, onChange } from '../link.js'
import { tip } from './composer.js'
import { h, line } from './dom.js'
import { S } from './state.js'

let hear = null
onChange(m => m.scope === 'routines' && m.kind === 'budget' && hear?.())
const ROWS = [['runs', 'Runs', n => Math.round(n)], ['minutes', 'Minutes', n => Math.ceil(n)], ['tokens', 'Tokens', n => Math.round(n)], ['cents', 'Dollars', n => Math.round(n) / 100]]
const say = n => n.toLocaleString(undefined, { maximumFractionDigits: 2 })

export function open(root, _, screen) {
  screen.title = 'Limits for all routines'
  const stopped = h('p', { className: 'now bad', role: 'status', hidden: true })
  const body = h('div', { className: 'limits' })
  root.replaceChildren(stopped, h('p', { className: 'now' }, 'All routines together stop at the first of these. Tasks you start yourself are not counted.'), body)
  let now = null
  async function set(change) {
    try {
      now = await call('routine.budget.set', change)
      tip('Kept.')
    } catch (e) {
      tip(line(e.message))
    }
    draw()
  }
  function field(key, name, turn) {
    const input = h('input', { type: 'number', min: '0', step: key.startsWith('cents') ? '0.01' : '1', value: String(turn(now.caps[key])), 'aria-label': name,
      onchange: () => {
        const n = Number(input.value)
        if (!input.value.trim() || !(n >= 0)) return (input.value = String(turn(now.caps[key])))
        set({ [key]: key.startsWith('cents') ? Math.round(n * 100) : n })
      } })
    return input
  }
  function draw() {
    if (!now) return
    stopped.hidden = !now.stopped
    // The daemon's own way on names its operations. Here the way on is right below.
    stopped.textContent = now.stopped ? `Routines have stopped. ${line(now.stopped_reason)} They go on when you raise that limit, or when the day or week is over.` : ''
    body.replaceChildren(...[['day', 'A day'], ['week', 'A week']].map(([window, title]) => h('section', {}, h('h2', {}, title), h('dl', { className: 'caps' }, ROWS.map(([k, name, turn]) => {
      const key = `${k}_${window}`
      const [used, cap] = [now.usage[window][k], now.caps[key]]
      return [h('dt', {}, name), h('dd', { className: used >= cap ? 'odd' : null }, field(key, `${name}, ${title.toLowerCase()}`, turn), h('small', {}, `${say(turn(used))} used`))]
    })))), h('section', {}, h('h2', {}, 'One run'), h('dl', {}, h('dt', {}, 'Minutes'), h('dd', {}, field('minutes_run', 'Minutes, one run', n => n), h('small', {}, 'unless the routine has its own')))),
      h('button', { type: 'button', className: 'btn', onclick: () => set({ reset: true }) }, 'As they were at first'))
  }
  const load = async () => {
    try {
      now = await call('routine.budget', {})
    } catch (e) {
      return body.replaceChildren(h('p', { className: 'nothing' }, line(e.message)))
    }
    if (!body.contains(document.activeElement)) draw()
  }
  hear = load
  let asked = false
  // Drawn each time the connection comes or goes.
  const start = () => (S.on ? !asked && ((asked = true), load()) : (asked = false))
  start()
  return { draw: start, end: () => (hear = null) }
}

/** What would happen if it ran now. The check is done for real, the agent isn't started. */
export async function trial(box, id) {
  const out = h('section', { className: 'trial', 'aria-label': 'Tried without running' }, h('p', { className: 'now', role: 'status' }, 'Looking, without starting an agent'))
  box.replaceChildren(out)
  let t
  try {
    t = await call('routine.try', { id })
  } catch (e) {
    return out.replaceChildren(h('p', { className: 'now bad' }, line(e.message)))
  }
  const c = t.check
  const found = {
    page: () => (c.baseline ? 'It would save how the page looks now, to compare with next time.' : c.changed ? 'The page has changed.' : 'The page has not changed.'),
    file: () => (c.pending_count ? `${c.pending_count} new file${c.pending_count === 1 ? '' : 's'}: ${c.pending_files.map(line).join(', ')}` : 'There is no new file.'),
    mail: () => (c.matched ? `${c.matched} new message${c.matched === 1 ? '' : 's'}.` : 'There is no new mail.'),
  }[t.trigger]
  out.replaceChildren(...[
    h('h2', {}, 'Tried, not run', h('button', { type: 'button', onclick: () => box.replaceChildren() }, 'Close')),
    h('p', {}, t.would_wake_model ? `An agent would start now, with about ${say(t.tokens_estimate)} tokens.` : 'No agent would start now.'),
    ...t.blockers.map(b => h('p', { className: 'now bad' }, line(b).replace(/ \(plan_ok\)/, ''))),
    c.ok !== false && found && h('p', {}, found()),
    c.diff && h('details', {}, h('summary', {}, 'What changed'), h('pre', { tabIndex: 0, dir: 'auto' }, c.diff)),
    c.extracted && h('details', {}, h('summary', {}, 'What it reads from the page'), h('pre', { tabIndex: 0, dir: 'auto' }, c.extracted)),
    h('details', {}, h('summary', {}, 'What the agent would get, word for word'), h('pre', { tabIndex: 0, dir: 'auto' }, t.prompt)),
    h('p', { className: 'now' }, 'Nothing was sent or saved.'),
  ].filter(Boolean))
}
