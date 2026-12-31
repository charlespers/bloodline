// Whose each browser session is, which are asleep and what waking them loses, the tabs tasks hold here, and what came of a job.
import { call, maybe } from '../link.js'
import { ago, h, keyed, line, seconds, steady } from './dom.js'
import { page } from './commands.js'
import { mark, row } from './list.js'
import { S } from './state.js'

const host = url => URL.parse(url)?.host || url
/** Whose a session is: a task, a routine, another agent, or only a number. */
export function owner(key) {
  const task = key.startsWith('task-') && S.tasks.get(key.slice(5))
  if (task) return { title: line(task.title), state: task.state, go: () => page.go(task) }
  const thread = [...S.threads.values()].find(t => t.id.endsWith(':' + key))
  if (thread) return { title: line(thread.title), state: thread.state, go: () => page.go(thread) }
  if (key.startsWith('routine:')) return { title: 'A routine', go: () => page.screen('routines', key.slice(8)) }
  return { title: key.startsWith('task-') ? 'A task that is gone' : `An agent, ${key.slice(0, 24)}` }
}
const what = s => {
  if (s.queued && !s.tabs) return 'Queued for a browser turn.'
  const state = s.open ? (s.idle < 5 ? 'Its own browser, at work' : `Its own browser, open, idle ${ago(seconds() - s.idle)}`) : `Its own browser, asleep${s.idle == null ? '' : ` for ${ago(seconds() - s.idle)}`}`
  const sites = Object.values(s.tabs || {}).map(host).filter((x, i, all) => x && all.indexOf(x) === i).slice(0, 4).join(', ')
  return `${s.queued ? 'Queued for a browser turn. ' : ''}${state}, ${s.login ? `signed in with “${line(s.login)}”` : 'no saved sign-in'}${sites && `: ${sites}`}`
}

/** One line for a task: which browser it uses, or null when it has none. */
export async function of(id) {
  const [all, { groups = {} }] = await Promise.all([maybe('look.list', {}).catch(() => null), chrome.storage.local.get('groups')])
  const s = all?.find(s => s.thread === 'task-' + id)
  const n = groups[id]?.tabs.length
  return [s && what(s), n && `${n} tab${n === 1 ? '' : 's'} in this Chrome`].filter(Boolean).join('. ') || null
}
/** What has no picture on the page of all agents: those asleep, and the tabs that tasks have here. */
export async function others() {
  const [sessions, { groups = {} }] = await Promise.all([maybe('look.list', {}).catch(() => null), chrome.storage.local.get('groups')])
  const asleep = (sessions || []).filter(s => !s.open && !s.queued).map(s => ({ s, ...owner(s.thread) }))
  return [
    { name: 'Asleep', rows: asleep.map(({ s, title, state, go }) => ({ key: s.thread, title, state, right: '', small: what(s), onclick: go })), words: 'They wake by themselves with their addresses and sign-ins. Pages load anew, so what was typed there and not sent is gone.' },
    { name: 'Tabs in this Chrome', rows: Object.entries(groups).filter(([, g]) => g.tabs.length).map(([id, g]) => ({ key: id, title: line(S.tasks.get(id)?.title || g.name), state: g.state, right: `${g.tabs.length} tab${g.tabs.length === 1 ? '' : 's'}`, small: [...new Set(g.tabs.map(t => host(t.url)))].slice(0, 4).join(', '), onclick: () => page.go({ id }) })) },
  ].filter(p => p.rows.length)
}
const rows = steady(x => JSON.stringify([x.title, x.right, x.small, x.state]), ({ state, ...x }) => row({ ...x, sign: mark(state || 'idle'), disabled: !x.onclick }))
export function show(box, parts) {
  keyed(box, parts, p => p.name, (p, old) => {
    const node = old || h('section', {}, h('h2', {}, p.name), h('div'), p.words && h('p', { className: 'now' }, p.words))
    keyed(node.children[1], p.rows, x => x.key, rows)
    return node
  })
}
/** A job, by its number. */
export function open(root, id, screen) {
  const box = h('div', { className: 'where' })
  root.replaceChildren(box)
  screen.title = `Job ${id}`
  let shown, timer
  async function load() {
    const j = await call('look.job', { id }).catch(e => e)
    if (!box.isConnected) return
    clearTimeout(timer)
    if (['queued', 'running', 'asking'].includes(j.state)) timer = setTimeout(load, 5000)
    if (shown && shown === j.state) return
    shown = j.state
    if (j instanceof Error) return box.replaceChildren(h('p', { className: 'nothing' }, j.code === 'missing' ? 'There is no such job here. Results are kept for a week.' : line(j.message)))
    const whose = owner(j.thread)
    const state = { running: 'Still running', asking: 'Waits for your answer', done: 'Finished', failed: 'Failed', cancelled: 'Stopped' }[j.state] || line(j.state)
    const small = j.state === 'queued' ? 'Queued for a browser turn. The time limit hasn’t started.' : `${state}. The agent that waits for it still gets it.`
    box.replaceChildren(row({ sign: mark(whose.state || 'idle'), title: whose.title, right: j.ended ? ago(j.ended) : '', small, onclick: whose.go, disabled: !whose.go }), h('pre', { dir: 'auto', tabIndex: 0 }, j.text))
  }
  let on = S.on
  load()
  return { draw: () => (S.on && !on && load(), (on = S.on)), end: () => clearTimeout(timer) }
}
