// What the first page has to know of routines: which of them needs him, and why. The rest is in routines.js, loaded when he opens it.
import { call } from '../link.js'
import { line, seconds } from './dom.js'
import { S, touch } from './state.js'

/** The plan it runs on, when nothing can run on it now. */
export const unplugged = r => {
  const e = r.engine && Array.isArray(S.engines) && S.engines.find(e => e.id === r.engine)
  return e && !(e.enabled && e.state === 'ready') ? e : null
}
export const digests = r => r.kind === 'time' && r.trigger?.digest === true
const reasons = new Map() // what the last run said, by routine and time
function reason(r) {
  const key = `${r.id} ${r.last_run}`
  if (!reasons.has(key)) {
    reasons.set(key, '')
    call('run.list', { routine: r.id, status: 'failed', limit: 1 }).then(([run]) => (reasons.set(key, line(run?.error)), touch()), () => reasons.delete(key))
  }
  return reasons.get(key)
}
/** Since when a watched page gives no answer, once that is over an hour. It is asked less and less, at least once an hour, and stays on. */
function silent(r) {
  const looks = r.kind === 'page' || (r.kind === 'wait' && r.trigger?.wait_kind === 'page')
  if (!looks || !r.enabled || !r.last_run || r.next_due - r.last_run > 3700 || !navigator.onLine) return 0
  const key = `${r.id} silent ${Math.floor(seconds() / 600)}`
  if (!reasons.has(key)) {
    reasons.set(key, 0)
    call('run.list', { routine: r.id, limit: 200 }).then(runs => {
      const answered = runs.findIndex(run => !(run.status === 'skipped' && run.error))
      const first = (answered < 0 ? runs : runs.slice(0, answered)).at(-1)
      if (first && seconds() - first.started > 3600) (reasons.set(key, first.started), touch())
    }, () => reasons.delete(key))
  }
  return reasons.get(key)
}
/** Why a routine needs him, in words, or null. */
export function trouble(r) {
  const why = () => reason(r) || 'Open it to see why'
  if (r.proposal_ask) return 'An agent proposed it. It’s off until you say yes'
  if (!r.enabled) return r.paused_reason === 'failures' ? `Paused after three failures. ${why()}` : r.paused_reason === 'budget' ? 'Paused at its limit' : null
  // One that waited for him didn't go wrong. It says so itself.
  if (r.consecutive_failures) return /^It asked you/.test(reason(r)) ? reason(r) : `Failed. ${why()}`
  if (silent(r)) return `No answer from the page since ${new Date(silent(r) * 1000).toLocaleString([], { weekday: 'short', hour: 'numeric', minute: '2-digit' })}. It tries again at least once an hour`
  if (!digests(r) && unplugged(r)) return `It can’t run: ${line(unplugged(r).name)} isn’t connected`
  return null
}
/** Rows for "Needs you". A proposal is there already, as a question. */
export const needy = () => [...S.routines.values()].filter(r => !r.proposal_ask && trouble(r)).map(r => ({ id: r.id, project: r.project, title: r.name, state: 'failed', line: trouble(r), changed: r.last_run || r.changed, seen: 0, routine: true }))
// ---- what a watch found: a price that fell, a page that says something else
const looked = () => JSON.parse(localStorage.news || '{}')
/** The newest find of each watch that he hasn't opened yet. One that an agent works on is there as its task. */
export function news() {
  const [seen, last] = [looked(), new Map()]
  for (const a of S.alerts.values()) {
    const r = a.kind === 'change' && S.routines.get(a.routine)
    if (r?.trigger?.notify_only && a.at > Math.max(seen[r.id] || 0, seconds() - 7 * 86400) && !(last.get(r.id)?.at > a.at)) last.set(r.id, a)
  }
  return [...last].map(([id, a]) => {
    const r = S.routines.get(id)
    return { id: 'news:' + id, project: r.project, title: r.name, state: 'done', line: a.message.replace(`${r.name}: `, ''), changed: a.at, seen: 0, routine: true, news: id }
  }).sort((a, b) => b.changed - a.changed)
}
export function read(id, at) {
  localStorage.news = JSON.stringify({ ...Object.fromEntries(Object.entries(looked()).filter(([id]) => S.routines.has(id))), [id]: at })
  touch()
}
/** The routine a task or a message came from. */
export const origin = (t, m) => S.routines.get(m?.data?.routine || (t?.source?.startsWith('routine:') ? t.source.slice(8) : null))
/** The row that leads to them from the first page: which one is next, and when. */
export function coming() {
  const all = [...S.routines.values()].filter(r => r.kind !== 'wait')
  const on = all.filter(r => r.enabled)
  const [next] = on.filter(r => r.next_due).sort((a, b) => a.next_due - b.next_due)
  return all.length ? { title: next ? `Next: ${line(next.name)}` : on.length ? 'None by the clock' : 'All off', right: next ? moment(next.next_due) : `${on.length} on` } : null
}
// Made once: making them is what takes the time.
const [CLOCK, WEEKDAY, DATE] = [{ hour: 'numeric', minute: '2-digit' }, { weekday: 'short' }, { day: 'numeric', month: 'short' }].map(f => new Intl.DateTimeFormat([], f))
/** "17:30" today, "Tue 8:00" this week, "5 Jan 8:00" after that. */
export function moment(at) {
  const d = new Date(at * 1000)
  const days = Math.round((new Date(d).setHours(0, 0, 0, 0) - new Date().setHours(0, 0, 0, 0)) / 86400_000)
  const clock = CLOCK.format(d)
  return days ? `${(days > 0 && days < 7 ? WEEKDAY : DATE).format(d)} ${clock}` : clock
}
