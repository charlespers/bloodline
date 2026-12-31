// The tabs in his Chrome: which one he looks at, what is in it, going to one, and showing one beside it. Used by the pages and the worker.
import { address } from './dom.js'

export const web = t => /^https?:/.test(t?.url || '')
/** The tab he looks at in the last ordinary window, whichever window of ours has the keyboard. */
export async function looked() {
  const { tabs = [] } = await chrome.windows.getLastFocused({ populate: true, windowTypes: ['normal'] }).catch(() => ({}))
  return tabs.find(t => t.active) || null
}
/** Runs `func` in the page. Null when Chrome doesn't allow it, or the page doesn't answer: a sleeping or hanging tab never would. */
async function inside(tab, func, wait, args = []) {
  if (tab.incognito || tab.discarded || tab.frozen) return null
  const run = chrome.scripting.executeScript({ target: { tabId: tab.id }, func, args, injectImmediately: true }).then(r => r[0]?.result ?? null, () => null)
  return Promise.race([run, new Promise(done => setTimeout(done, wait, null))])
}
// Find has no explicit attachment. Check inside the document, before
// reading a single word: a tab can change after the list is made.
export const searchable = tab => inside(tab, url => {
  if (location.href !== url || document.querySelector('input[type=password]') || document.contentType === 'application/pdf') return
  return document.body?.innerText.slice(0, 100_000)
}, 1500, [tab.url])
export const selection = tab => inside(tab, url => location.href === url ? String(getSelection()).slice(0, 20_000).trim() : null, 400, [tab.url])
export const text = (tab, wait = 2000) => inside(tab, url => location.href !== url ? null : document.contentType === 'application/pdf' ? { pdf: true } : document.body?.innerText.slice(0, 1_000_000) || '', wait, [tab.url])

/** Chrome numbers its tabs anew each time it starts, so a number from before may be any page. This says which start it is. */
let mine = null
export const start = async () => (mine ??= (await chrome.storage.session.get('start')).start ?? (await chrome.storage.session.set({ start: crypto.randomUUID() }), (await chrome.storage.session.get('start')).start))
const site = url => URL.parse(url)?.origin
/** Why a tab he attached can't go along as it is, or ''. */
export async function lost(a) {
  if (a.start && a.start !== (await start())) return 'gone since Chrome restarted'
  const tab = await chrome.tabs.get(a.tab).catch(() => null)
  return !tab ? 'closed' : site(tab.pendingUrl || tab.url) !== site(a.url) ? 'shows another site now' : ''
}
export async function go(tab) {
  await chrome.tabs.update(tab.id, { active: true })
  await chrome.windows.update(tab.windowId, { focused: true })
}
/** Opens an address he chose, as a tab of `task` when there is one. The worker keeps the groups. */
export async function visit(url, { task = null, active = true, mark = null } = {}) {
  if (!address(url)) return
  // To the words that something rests on, in the tab that has the page already if there is one.
  if (mark?.quote) return void chrome.runtime.sendMessage({ margin: 'go', url, mark, task, active })
  await chrome.runtime.sendMessage({ visit: url, task, active })
}

/** Shows { url } or a tab in the other half of the window he looks at. His own page keeps the keyboard. */
export const beside = ({ id, url }) => chrome.runtime.sendMessage({ beside: { id, url } })
export const unpeek = () => chrome.runtime.sendMessage({ unpeek: true })

// ---- in the worker, one after the other
/** `lend(tab)` says which task's group a tab comes out of for this, and `lend(tab, task)` puts it back. */
export async function split(what, base, lend) {
  base ||= await looked()
  if (!base) return void chrome.tabs.create({ url: what.url })
  const { peek } = await chrome.storage.session.get('peek')
  if (base.splitViewId !== chrome.tabs.SPLIT_VIEW_ID_NONE) {
    // Chrome shows two halves and no more. Ours can change; his own split stays.
    const pair = await chrome.tabs.query({ splitViewId: base.splitViewId })
    const ours = pair.find(t => t.id === peek?.tab && peek.made)
    if (!ours) return void chrome.tabs.create({ url: what.url, windowId: base.windowId })
    if (what.id === undefined) return void chrome.tabs.update(ours.id, { url: what.url })
    await join(lend)
    base = await chrome.tabs.get(base.id).catch(() => looked())
  }
  if (what.id !== undefined && what.id !== base.id) {
    // A tab that is there already only comes along, and goes back where it was.
    what = await chrome.tabs.get(what.id)
    const task = what.groupId !== base.groupId && (await lend(what.id))
    if (task) {
      await chrome.tabs.ungroup(what.id)
      if (what.windowId !== base.windowId) await chrome.tabs.move(what.id, { windowId: base.windowId, index: base.index + 1 })
      if (base.groupId !== -1) await chrome.tabs.group({ tabIds: what.id, groupId: base.groupId })
    }
    const made = await chrome.tabs.createSplit([base.id, what.id]).catch(() => null)
    if (made) return void chrome.storage.session.set({ peek: { tab: what.id, task, index: what.index } })
  }
  const tab = await chrome.tabs.create({ url: what.url, active: false, splitWithTabId: base.id })
  await chrome.storage.session.set({ peek: { tab: tab.id, made: true } })
}
/** Takes away what `split` showed. False when there is nothing. */
export async function join(lend) {
  const { peek } = await chrome.storage.session.get('peek')
  await chrome.storage.session.remove('peek')
  const tab = peek && (await chrome.tabs.get(peek.tab).catch(() => null))
  // He may have made it a tab of its own since.
  if (!tab || tab.splitViewId === chrome.tabs.SPLIT_VIEW_ID_NONE) return false
  if (peek.made) await chrome.tabs.remove(tab.id)
  else {
    await chrome.tabs.unsplit(tab.splitViewId)
    if (peek.task) await lend(tab.id, peek.task)
    else await chrome.tabs.move(tab.id, { index: peek.index }).catch(() => {})
  }
  return true
}
