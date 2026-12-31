// A task with tabs in his Chrome is a tab group: "? Compare hotels", coloured by what the task is doing. Only groups made here are
// ever touched, and one he renames is his from then on.
import { erase, store } from './erase.js'
import { call, connect, disconnect, onChange, onState, watch } from './link.js'
import { follow, number } from './pages.js'
import { installed } from './update.js'
import { address, line } from './panel/dom.js'

const LINGER = 15 * 60_000
const MOST = 20 // tabs an agent may have open for one task
const LOOKS = { asking: ['?', 'orange'], stuck: ['!', 'red'], failed: ['!', 'red'], stopped: ['!', 'red'], working: ['›', 'blue'], queued: ['›', 'blue'], done: ['✓', 'grey'], idle: ['·', 'grey'] }
const over = state => /done|failed|stopped|idle/.test(state)

/** Task → { group, title, color, state, name, ended, tabs: [{ id, url, agent, touched }] }. These belong to this Chrome, so it keeps them. */
let kept = {}
const asks = new Map()

// One thing at a time: Chrome sends events while we wait for its answers.
let last = Promise.resolve()
export const turn = f => (last = last.then(f).catch(e => console.warn(e)))
const save = () => store(() => chrome.storage.local.set({ groups: kept }))
const groupOf = g => (g?.group ? chrome.tabGroups.get(g.group).catch(() => null) : null)

/** Gives a group the name and colour of what its task does. */
async function paint(id) {
  const g = kept[id]
  const group = await groupOf(g)
  if (!group) return
  const state = asks.has(id) ? 'asking' : g.state || 'idle'
  const [mark, color] = LOOKS[state] || LOOKS.idle
  const title = `${mark} ${line(g.name).slice(0, 60)}`
  const change = {}
  // What isn't as we left it was changed by him.
  if (!g.title || group.title === g.title) g.title = change.title = title
  if (!g.color || group.color === g.color) g.color = change.color = color
  if (change.title !== group.title || change.color !== group.color) await chrome.tabGroups.update(group.id, change)
}

/** Opens an address as a tab of a task. `agent` tabs are quiet, out of sight, and go away by themselves. */
export const open = (id, url, { active = true, agent = false, name, state } = {}) => turn(async () => {
  const g = (kept[id] ??= { tabs: [] })
  if (name) Object.assign(g, { name, state })
  if (agent && g.tabs.filter(t => t.agent && !t.touched).length >= MOST) return
  const group = await groupOf(g)
  const page = url.startsWith(chrome.runtime.getURL(''))
  const had = page && g.tabs.find(t => t.url.split('&')[0] === url.split('&')[0])
  if (had) {
    const tab = await chrome.tabs.update(had.id, { active: true, url })
    return void chrome.windows.update(tab.windowId, { focused: true })
  }
  const tab = await chrome.tabs.create({ url, active, ...(group && { windowId: group.windowId }) })
  if (group && active) chrome.windows.update(group.windowId, { focused: true })
  if (agent) await chrome.tabs.update(tab.id, { muted: true })
  g.group = await chrome.tabs.group({ tabIds: tab.id, ...(group ? { groupId: group.id } : { createProperties: { windowId: tab.windowId } }) })
  g.tabs.push({ id: tab.id, url, agent, touched: !agent })
  await paint(id)
  if (agent && g.tabs.every(t => t.agent && !t.touched)) await chrome.tabGroups.update(g.group, { collapsed: true })
  await save()
  need()
})

/** Hands a tab to another task. The one that had it hears so by its group. */
export const give = (tab, { id, title: name, state }) => turn(async () => {
  for (const g of Object.values(kept)) g.tabs = g.tabs.filter(t => t.id !== tab)
  const g = (kept[id] ??= { tabs: [] })
  Object.assign(g, { name, state })
  const [group, there] = [await groupOf(g), await chrome.tabs.get(tab)]
  if (group && group.windowId !== there.windowId) await chrome.tabs.move(tab, { windowId: group.windowId, index: -1 })
  g.group = await chrome.tabs.group({ tabIds: tab, ...(group ? { groupId: group.id } : { createProperties: { windowId: there.windowId } }) })
  g.tabs.push({ id: tab, url: there.url, agent: false, touched: true })
  await paint(id)
  await save()
  look()
  need()
})

/** A tab in the other half of his window can't be in its group, so it leaves that for a while. */
export async function lend(tab, back) {
  const id = back || Object.keys(kept).find(id => kept[id].tabs.some(t => t.id === tab && t.agent))
  const g = kept[id]
  if (!g) return null
  if (back) {
    const group = await groupOf(g)
    g.group = await chrome.tabs.group({ tabIds: tab, ...(group && { groupId: group.id }) })
    delete g.lent
    if (!group) delete g.title
    if (!group) delete g.color
    await paint(id)
  } else g.lent = tab
  await save()
  return id
}

/** Keeps the list of a group's tabs right after he moved, closed or added some. */
let looking = 0
const look = () => {
  clearTimeout(looking)
  looking = setTimeout(() => turn(async () => {
    for (const [id, g] of Object.entries(kept)) {
      const lent = g.lent && (await chrome.tabs.get(g.lent).catch(() => null))
      if (!lent) delete g.lent
      if (!(await groupOf(g)) && !lent) {
        // Gone with its window: that may be Chrome ending, and then it comes back. Otherwise he closed it.
        if (!g.closing || (await chrome.windows.getAll()).length) delete kept[id]
        continue
      }
      const before = new Map(g.tabs.map(t => [t.id, t]))
      const all = await chrome.tabs.query({ groupId: g.group }).catch(() => [])
      if (lent) all.push(lent)
      g.tabs = all.map(t => ({ agent: false, touched: true, ...before.get(t.id), id: t.id, url: t.pendingUrl || t.url }))
    }
    await save()
    need()
  }), 400)
}
const ours = id => Object.values(kept).find(g => g.tabs.some(t => t.id === id))
chrome.tabs.onRemoved.addListener((id, { isWindowClosing }) => begun.then(() => {
  const g = ours(id)
  if (!g) return
  g.closing = isWindowClosing
  look()
}))
chrome.tabs.onUpdated.addListener((id, what) => begun.then(() => (what.url || what.groupId !== undefined) && (ours(id) || Object.values(kept).some(g => g.group === what.groupId)) && look()))
// A tab he has looked at is his.
chrome.tabs.onActivated.addListener(({ tabId }) => begun.then(() => {
  const t = ours(tabId)?.tabs.find(t => t.id === tabId)
  if (t && !t.touched) {
    t.touched = true
    save()
  }
}))

// ---- after Chrome or the extension started again
async function restore() {
  // Chrome puts his windows back a little at a time.
  let had = -1
  for (let now; (now = (await chrome.tabs.query({})).length) !== had; had = now) await new Promise(done => setTimeout(done, 1000))
  await turn(async () => {
    const groups = await chrome.tabGroups.query({})
    const taken = new Set()
    for (const [id, g] of Object.entries(kept)) {
      if (await groupOf(g)) continue
      const urls = new Set(g.tabs.map(t => t.url))
      let found = null
      for (const group of groups.filter(x => x.title === g.title && !taken.has(x.id))) {
        const tabs = await chrome.tabs.query({ groupId: group.id })
        if (tabs.some(t => urls.has(t.pendingUrl || t.url))) found = { group, tabs }
      }
      delete g.closing
      if (!found && (over(g.state) || !g.tabs.length)) {
        delete kept[id]
        continue
      }
      if (!found) {
        const tabs = []
        for (const t of g.tabs) tabs.push(await chrome.tabs.create({ url: t.url, active: false }).catch(() => null))
        const ids = tabs.filter(Boolean).map(t => t.id)
        if (!ids.length) continue
        const group = await chrome.tabGroups.get(await chrome.tabs.group({ tabIds: ids }))
        await chrome.tabGroups.update(group.id, { title: g.title, color: g.color, collapsed: true })
        found = { group, tabs: await chrome.tabs.query({ groupId: group.id }) }
      }
      taken.add(found.group.id)
      g.group = found.group.id
      g.tabs = found.tabs.map(t => ({ agent: false, touched: true, ...g.tabs.find(x => x.url === (t.pendingUrl || t.url)), id: t.id, url: t.pendingUrl || t.url }))
      await paint(id)
    }
    await save()
  })
}
const begun = (async () => {
  kept = (await chrome.storage.local.get('groups')).groups || {}
  // This is empty after Chrome or the extension started, and not after the worker merely slept.
  const { awake } = await chrome.storage.session.get('awake')
  await chrome.storage.session.set({ awake: true })
  if (!awake && Object.keys(kept).length) restore().then(need)
  else need()
})()
chrome.runtime.onStartup.addListener(() => {}) // so that Chrome starts this worker, and the above runs

// ---- what the tasks are doing
const busy = new Set() // tasks that run, with or without tabs: they may want one
/** Connected only while a task isn't finished: a worker that always is would keep the daemon awake for ever. `now`: one just began. */
export function need(now) {
  if (now || using || busy.size || Object.values(kept).some(g => !over(g.state))) connect()
  else disconnect()
}
let using = 0
/** For what the page tools send: connects for it, and stays a moment for what comes of it. */
export async function reach(op, arg = {}, capture) {
  const pages = await number()
  if (capture && pages !== capture.pages) throw new Error('Your page settings changed.')
  using++
  connect()
  try {
    return await call(op, arg, { soon: true, pages })
  } finally {
    setTimeout(() => (using--, need()), 5000)
  }
}
let clean = false
/** He had something forgotten: groups may carry the name of a task. Asked for anew, and the old names are taken off the disk. */
export function forgotten() {
  clean = true
  disconnect()
  need(true)
}
/** A newer panel on the disk, and the switch that keeps his pages from the workspace. */
function desk(state) {
  installed(state.panel)
  if (state.pages) follow(state.pages, call).catch(() => {})
}
watch('tasks', 'asks', 'tabs', 'desk')
onState(({ on }) => {
  if (!on) return
  call('desk.state').then(desk, () => {})
  // In its turn: what changes while these are on their way is newer than they are, and is heard after them.
  begun.then(() => turn(async () => {
    const known = Object.keys(kept)
    // Only what the daemon itself doesn't know is gone. If it went away meanwhile, all of this is asked again.
    const [open, all, ...tasks] = await Promise.all([call('ask.list'), call('task.list'), ...known.map(id => call('task.get', { id, limit: 1 }).then(got => got.task, e => (e.code === 'missing' ? null : Promise.reject(e))))])
    asks.clear()
    for (const a of open) if (a.task) asks.set(a.task, new Set([...(asks.get(a.task) || []), a.id]))
    busy.clear()
    for (const t of [...all, ...tasks.filter(Boolean)]) await hear(t)
    // Tasks that are gone leave no name behind.
    for (const [i, id] of known.entries()) if (!tasks[i] && kept[id]) await hear({ id, title: 'A task that is gone', state: 'done' })
    await save()
    if (clean) await erase(() => true)
    clean = false
    need()
  }))
})
async function hear(t) {
  over(t.state) ? busy.delete(t.id) : busy.add(t.id)
  const g = kept[t.id]
  if (!g) return
  Object.assign(g, { name: t.title, state: t.state })
  await paint(t.id)
  if (!over(t.state)) delete g.ended
  else if (!g.ended) {
    g.ended = Date.now()
    const { linger = LINGER } = await chrome.storage.local.get('linger')
    chrome.alarms.create('sweep:' + t.id, { when: Date.now() + linger })
  }
}
onChange(m => m.scope === 'desk' && m.live && desk(m.live))
onChange(m => begun.then(() => turn(async () => {
  if (m.live && m.scope === 'tabs') {
    const { task, open: url } = m.live
    const got = await call('task.get', { id: task, limit: 1 }).catch(() => null)
    if (got && /^https?:$/.test(address(url)?.protocol)) open(task, url, { active: false, agent: true, name: got.task.title, state: got.task.state })
  } else if (m.kind === 'task' && m.now) {
    await hear(m.now)
    if (kept[m.id]) await save()
    need()
  } else if (m.kind === 'ask') {
    const id = m.now?.task || [...asks].find(([, all]) => all.has(m.id))?.[0]
    if (!id) return
    const all = asks.get(id) || new Set()
    m.now ? all.add(m.id) : all.delete(m.id)
    all.size ? asks.set(id, all) : asks.delete(id)
    if (kept[id]) await paint(id)
  }
})))

/** Closes what an agent opened and he never looked at. */
chrome.alarms.onAlarm.addListener(({ name }) => name.startsWith('sweep:') && begun.then(() => turn(async () => {
  const g = kept[name.slice(6)]
  if (!g?.ended) return
  const idle = g.tabs.filter(t => t.agent && !t.touched).map(t => t.id)
  const there = (await Promise.all(idle.map(id => chrome.tabs.get(id).catch(() => null)))).filter(t => t && !t.active)
  await chrome.tabs.remove(there.map(t => t.id))
  look()
})))
