// Everything that can be done by name: in the box after "/", in Find, and behind the button at the top.
import { call } from '../link.js'
import { turn } from '../pages.js'
import { access, tip } from './composer.js'
import { $, cursor, h, line } from './dom.js'
import { write } from './drafts.js'
import { origin } from './due.js'
import { shown } from './list.js'
import { away, back } from './sets.js'
import { disconnect, offers, ready } from './plans.js'
import { names } from './screens.js'
import { S, open, tool, touch } from './state.js'
import { beside, go } from './tabs.js'
import { isWatching, watching } from './talk.js'
import { tidy } from './tidy.js'

const TOOLS = ['tide', 'lend', 'branches'] // what works on his tabs
const PAGE = ['site', 'reel', 'qa'] // and on the page he looks at
/** Set by the page: ways to move about in it. */
export const page = {}

const screens = which => names.filter(n => which(n.name)).map(n => ({ title: n.title, also: n.also, rest: n.rest, run: () => page.screen(n.name) }))
export function commands() {
  const t = S.tasks.get(S.now)
  const p = S.projects.get(shown())
  const busy = t && /working|queued|asking|stuck/.test(t.state)
  const set = arg => call('task.set', { id: t.id, ...arg }).catch(e => tip(e.message))
  const group = (name, all) => all.filter(Boolean).map(c => ({ ...c, group: name }))
  return [
    ...group('This task', !t ? [] : [
      t.state === 'stopped' && !origin(t) && ['codex', 'claude'].includes(tool(t.engine)) && { title: 'Go on', small: 'Continue read-only. Queued messages stay here.', run: () => call('task.resume', { id: t.id }).catch(e => tip(e.message)) },
      busy && { title: 'Stop this task', key: 'Ctrl+.', run: stop },
      { title: 'See its page', key: 'Alt+W', also: 'watch it work beside look over', run: watch },
      { title: 'What it did, step by step', key: 'Alt+S', also: 'tape record replay pictures steps again never', run: () => page.screen('tape', t.id) },
      { title: 'What it may do', also: 'access ask first read only full', run: () => access() },
      { rest: true, title: 'Open as a tab', key: 'Ctrl+Shift+Enter', run: () => page.wide('tab') },
      { rest: true, title: 'Open as a window', also: 'popup', run: () => page.wide('window') },
      { rest: true, title: 'Put it beside this page', also: 'split compare source', run: () => beside({ url: chrome.runtime.getURL(`task.html?id=${encodeURIComponent(t.id)}`) }) },
      origin(t) && { rest: true, title: 'Open its routine', also: 'schedule', run: () => page.screen('routines', origin(t).id) },
      t.source === 'user' && { rest: true, title: 'Hand over this task', also: 'run it there remote', run: () => page.screen('far', t.id) },
      { rest: true, title: 'Rename', run: async () => {
        const title = await askLine('Name of the task', t.title)
        if (title) set({ title })
      } },
      { title: t.archived ? 'Take out of the archive' : 'Archive', also: 'close remove', run: async () => {
        await set({ archived: !t.archived })
        if (t.archived) return
        page.home()
        tip('Archived.', 'Undo', () => set({ archived: false }))
      } },
    ]),
    ...group(p ? line(p.name) : '', !p ? [] : [
      { title: `About ${line(p.name)}`, also: 'project folder memory routines archive agents.md', run: () => page.screen('project', p.id) },
      { title: `Put this window’s tabs away in ${line(p.name)}`, also: 'close project save tabs', run: () => away(p) },
      { title: `Open the tabs of ${line(p.name)}`, also: 'restore project', run: () => back(p) },
    ]),
    ...group('Start', [
      open().length && { title: 'Answer questions', key: 'Alt+A', small: `${open().length} waiting`, also: 'deck', run: () => page.deck() },
      { title: 'New task', key: 'Alt+N', run: () => page.home(true) },
      { title: 'New routine', key: 'Alt+R', also: 'schedule every day watch', run: routine },
      { rest: true, title: 'New project', run: async () => {
        const name = await askLine('Name of the project')
        if (name) call('project.put', { name }).then(p => (S.projects.set(p.id, p), page.project(p)), e => tip(e.message))
      } },
      !t && { rest: true, title: 'What a new task may do', also: 'access ask first read only full', run: () => access() },
    ]),
    ...group('All agents', [S.paused ? { title: 'Let agents work again', also: 'resume go on', run: hold } : { title: 'Stop everything', also: 'pause all agents', run: hold }]),
    ...group('This page', [...screens(n => PAGE.includes(n)), ...(page.tools || [])]),
    ...group('Open', screens(n => !TOOLS.includes(n) && !PAGE.includes(n))),
    ...group('This Chrome', [
      { title: 'Tidy tabs', also: 'group sort', run: tidy },
      ...screens(n => TOOLS.includes(n)),
      S.away ? { title: 'Let agents have my pages again', also: 'connect attach privacy', run: keep } : { title: 'Keep my pages to myself', also: 'disconnect detach privacy', run: keep },
      { rest: true, title: 'Keys of the panel', also: 'shortcuts settings', run: () => chrome.tabs.create({ url: 'chrome://extensions/shortcuts' }) },
    ]),
    ...group('Plans', [
      ...offers().filter(o => o.run).map(o => ({ rest: true, title: `Connect ${o.title}`, also: 'plan sign in', small: o.small, run: o.run })),
      ...ready().filter(e => e.enabled).map(e => ({ rest: true, title: `Disconnect ${line(e.name)}`, also: 'plan', run: () => disconnect(e) })),
    ]),
  ]
}

/** What is behind ⋯: what he needs every day, and one line that leads to the rest. By name all of it is in Find and after "/". */
export function menu(show) {
  const all = commands()
  return [...all.filter(c => !c.rest), { title: 'Everything else', key: 'Ctrl+K', small: 'Also found by its name', group: 'More', run: () => show(all.filter(c => c.rest)) }]
}
/** What he has written goes along: he may have thought of the time only while writing. */
export function routine() {
  const box = $('box')
  if (document.body.dataset.view === 'home' && box.value.trim()) {
    write('routine', box.value)
    box.value = ''
    box.dispatchEvent(new Event('input'))
  }
  $('tip').replaceChildren()
  page.screen('routines', 'new')
}
export const stop = () => {
  if (S.now) call('task.stop', { id: S.now }).catch(e => tip(e.message))
}
/** Shows the page an agent uses: its tab beside his own, or a picture of the one in its own browser. A second time he goes to it, and then it is his: it isn't closed with the others. */
export async function watch() {
  const { groups = {} } = await chrome.storage.local.get('groups')
  const last = groups[S.now]?.tabs.findLast(t => t.agent)
  const tab = last && (await chrome.tabs.get(last.id).catch(() => null))
  // It works in a browser of its own, so there is only a picture to show.
  if (!tab) return watching()
  if (isWatching()) watching(false)
  const { peek } = await chrome.storage.session.get('peek')
  if (peek?.tab === tab.id && tab.splitViewId !== chrome.tabs.SPLIT_VIEW_ID_NONE) return go(tab)
  return beside(tab)
}
/** The switch for every page of this Chrome. It works here at once, also without the daemon. */
export const keep = () => turn(!S.away, (op, arg) => call(op, arg))
/** Holds every agent, or lets them go on. A daemon that can't gets its running tasks stopped one by one. */
export async function hold() {
  await holding()
  touch()
}
async function holding() {
  try {
    if (S.paused) {
      await call('agents.go')
      S.paused = false
      // Holding them stopped them, and they stay that way. He says which should go on.
      const stopped = JSON.parse(localStorage.held || '[]').map(id => S.tasks.get(id)).filter(t => t && t.state === 'stopped' && !t.archived)
      localStorage.removeItem('held')
      if (!stopped.length) return tip('Agents can work again.')
      const n = stopped.length
      return tip(`Agents can work again. ${n === 1 ? `“${line(stopped[0].title).slice(0, 60)}” stays` : `${n} tasks stay`} stopped.`, n === 1 ? 'Go on with it' : 'Go on with them', async () => {
        const failed = (await Promise.allSettled(stopped.map(t => ['codex', 'claude'].includes(tool(t.engine)) ? call('task.resume', { id: t.id }) : call('task.send', { id: t.id, text: 'Go on.' })))).filter(r => r.status === 'rejected')
        if (failed.length) tip(`${failed.length} of ${n} could not go on. ${line(failed[0].reason.message)}`)
      })
    }
    const running = [...S.tasks.values()].filter(t => /working|queued|asking|stuck/.test(t.state)).map(t => t.id)
    await call('agents.pause')
    localStorage.held = JSON.stringify(running)
    S.paused = true
    // A schedule on a machine of its own runs there whatever this one does. A sandbox is only woken from here.
    const away = [...new Set([...S.far.values()].filter(t => t.next && !t.far.startsWith('bx_')).map(t => t.far))]
    tip(away.length ? `Everything here is stopped. Routines on ${away.join(' and ')} still run: open each one to stop it.` : 'Everything is stopped, and nothing is sent until you let agents work again.')
  } catch (e) {
    if (e.code !== 'unknown' || S.paused) return tip(S.on ? e.message : 'Bloodline isn’t running, so there is nothing to stop from here.')
    const busy = [...S.tasks.values()].filter(t => /working|queued|asking|stuck/.test(t.state))
    const done = await Promise.allSettled(busy.map(t => call('task.stop', { id: t.id })))
    const failed = done.filter(d => d.status === 'rejected').length
    tip(failed ? `${failed} of ${busy.length} tasks could not be stopped.` : `Stopped ${busy.length} task${busy.length === 1 ? '' : 's'}. Agents in other apps go on: this bloodline can’t hold them.`)
  }
}

/** Asks for one line. Null when he changes his mind. */
export function askLine(label, value = '') {
  return new Promise(done => {
    const input = h('input', { value, 'aria-label': label, placeholder: label, dir: 'auto', onkeydown: e => {
      if (e.key !== 'Enter' || e.isComposing) return
      e.preventDefault()
      done(line(input.value) || null)
      box.close()
    } })
    const box = h('dialog', { className: 'ask-line', 'aria-label': label, onclose: () => (box.remove(), cursor(), done(null)) }, input, h('p', { className: 'hint' }, 'Enter keeps it, Escape leaves it as it was'))
    document.body.append(box)
    box.showModal()
    input.select()
  })
}
