// The tabs of a project: put away together, with their groups and splits, and brought back in a window of their own.
import { call } from '../link.js'
import { tip } from './composer.js'
import { line } from './dom.js'
import { looked } from './tabs.js'

const place = id => 'tabs:' + id
/** What can be opened again by its address. */
const again = url => /^(https?|file|chrome|chrome-extension):/.test(url) && url !== 'chrome://newtab/'
export const saved = async id => (await call('draft.get', { place: place(id) }, { soon: true }).catch(() => null))?.data?.tabs?.length || 0

/** Writes down a window's tabs for this project, and closes them only once the daemon has them. */
export async function away(project) {
  const base = await looked()
  if (!base) return tip('There is no window with tabs to put away.')
  const all = await chrome.tabs.query({ windowId: base.windowId })
  const keep = all.filter(t => again(t.pendingUrl || t.url))
  if (!keep.length) return tip('These tabs have no address to come back to.')
  const groups = await chrome.tabGroups.query({ windowId: base.windowId })
  const data = {
    tabs: keep.map(t => ({ url: t.pendingUrl || t.url, title: line(t.title).slice(0, 200), pinned: t.pinned, active: t.active, group: groups.findIndex(g => g.id === t.groupId), split: t.splitViewId })),
    groups: groups.map(({ title, color, collapsed }) => ({ title, color, collapsed })),
  }
  const before = await call('draft.get', { place: place(project.id) }).catch(() => null)
  try {
    await call('draft.put', { place: place(project.id), data })
  } catch (e) {
    return tip(`Nothing was closed, because it could not be saved. ${e.message}`)
  }
  // Closing his last window would end Chrome.
  const windows = await chrome.windows.getAll({ windowTypes: ['normal'] })
  if (windows.length === 1) await chrome.tabs.create({ windowId: base.windowId })
  await chrome.tabs.remove(keep.map(t => t.id))
  tip(`Put ${keep.length} tabs away in ${line(project.name)}.`, 'Undo', async () => {
    await back(project)
    if (before?.data?.tabs) call('draft.put', { place: place(project.id), data: before.data }).catch(() => {})
  })
}
export async function back(project) {
  const { data = {} } = await call('draft.get', { place: place(project.id) }).catch(() => ({}))
  if (!data.tabs?.length) return tip(`No tabs are put away in ${line(project.name)}.`)
  const window = await chrome.windows.create({ focused: true })
  const blank = window.tabs.map(t => t.id)
  const ids = []
  const missed = []
  for (const t of data.tabs) {
    const tab = await chrome.tabs.create({ windowId: window.id, url: t.url, pinned: t.pinned, active: false }).catch(() => null)
    ids.push(tab?.id)
    if (!tab) missed.push(t.url)
  }
  if (missed.length === data.tabs.length) return tip('Chrome could not open these tabs. They stay saved.')
  const of = f => data.tabs.map((t, i) => (f(t) ? ids[i] : null)).filter(Boolean)
  // Splits first: two tabs have to be neighbours outside a group for one, and a group takes them both.
  for (const split of new Set(data.tabs.map(t => t.split).filter(s => s !== -1))) {
    const pair = of(t => t.split === split)
    if (pair.length === 2) await chrome.tabs.createSplit(pair).catch(() => {})
  }
  for (const [i, g] of data.groups.entries()) {
    const tabIds = of(t => t.group === i)
    if (!tabIds.length) continue
    const id = await chrome.tabs.group({ tabIds, createProperties: { windowId: window.id } })
    await chrome.tabGroups.update(id, g)
  }
  const [active] = of(t => t.active)
  if (active) await chrome.tabs.update(active, { active: true })
  await chrome.tabs.remove(blank)
  if (missed.length) tip(`Couldn’t open ${missed.join(', ')}.`)
}
