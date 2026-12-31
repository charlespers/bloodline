// The worker's half of the first page (home.html): it stands in for the new tab of the Bloodline browser, and only of that one. The
// panel is the same in his own Chrome, and Chrome takes a new-tab page for both or for none, so it isn't in the manifest.
import { hello } from './profile.js'
import { key, KEPT, live } from './page/middle-key.js'

const HOME = chrome.runtime.getURL('home.html')
const NEW = /^chrome:\/\/(newtab|new-tab-page)\/?$/
const MIDDLE = { id: 'middle', matches: ['http://*/*', 'https://*/*'], js: ['page/middle.js'], runAt: 'document_idle' }

/** Which of the two this is never changes, so it is asked once and kept. Only the native host can tell. */
let asked = null
const own = () => (asked ??= (async () => {
  const { own } = await chrome.storage.local.get('own')
  if (own !== undefined) return own
  const said = await chrome.runtime.sendNativeMessage('io.bloodline', { id: 1, ...(await hello()) })
  if (typeof said?.ok?.own !== 'boolean') throw new Error('no answer')
  await chrome.storage.local.set({ own: said.ok.own })
  return said.ok.own
})().catch(() => ((asked = null), false)))
/** When Chrome starts, or the panel is new in it. The first empty tab is there before anyone hears of it. */
async function follow() {
  if (!(await own())) return
  for (const tab of await chrome.tabs.query({})) if (NEW.test(tab.url)) instead(tab)
  // Chrome forgets this one with every new version of the panel.
  if (!(await chrome.scripting.getRegisteredContentScripts({ ids: [MIDDLE.id] })).length) await chrome.scripting.registerContentScripts([MIDDLE]).catch(() => {})
}

/** Opened beside it and not in it: there the cursor would stay in the address bar. */
async function instead(tab) {
  if (tab.url === HOME) return again(tab)
  if (tab.incognito || !NEW.test(tab.pendingUrl || tab.url) || !(await own())) return
  await chrome.tabs.create({ url: HOME, windowId: tab.windowId, index: tab.index, active: tab.active, pinned: tab.pinned })
  await chrome.tabs.remove(tab.id).catch(() => {})
}
/** Chrome doesn't count its own new tab among the closed ones, but this one it does. So Ctrl+Shift+T would bring back an empty page.
 *  One that has its address from the start was brought back, and he means what he closed before it. */
async function again(tab) {
  const { woke } = await chrome.storage.session.get('woke')
  // After a start all of them come back like this, and those are right.
  if (!woke || Date.now() - woke < 15_000) return
  const [last] = (await chrome.sessions.getRecentlyClosed({ maxResults: 25 })).filter(c => c.tab?.url !== HOME)
  if (last && (await chrome.sessions.restore((last.tab || last.window).sessionId).catch(() => null))) chrome.tabs.remove(tab.id).catch(() => {})
}
/** Goes back to a page he left: to its tab, to the closed tab with what he had typed in it, or to the address. */
async function back(at, from) {
  const open = (await chrome.tabs.query({})).find(t => !t.incognito && key(t.url) === at)
  if (open) {
    await chrome.tabs.update(open.id, { active: true })
    await chrome.windows.update(open.windowId, { focused: true })
    return void chrome.tabs.remove(from.id)
  }
  const closed = (await live()).get(at)
  if (closed && (await chrome.sessions.restore(closed).catch(() => null))) return void chrome.tabs.remove(from.id)
  // The page itself goes to the place: see middle.js.
  const had = (await chrome.storage.local.get(at))[at]
  if (had) await chrome.storage.local.set({ [at]: { ...had, go: Date.now() } })
  const url = at.slice(KEPT.length)
  if (/^https?:/.test(url)) await chrome.tabs.update(from.id, { url })
}

export function start() {
  chrome.storage.session.get('woke').then(({ woke = Date.now() }) => chrome.storage.session.set({ woke }))
  chrome.tabs.onCreated.addListener(instead)
  chrome.runtime.onInstalled.addListener(follow)
  chrome.runtime.onStartup.addListener(follow)
  chrome.runtime.onMessage.addListener((m, from) => {
    if (m.back && from.url?.startsWith(HOME) && from.tab) back(m.back, from.tab)
  })
  // What he takes out of Chrome's history isn't kept here either.
  chrome.history.onVisitRemoved.addListener(async ({ allHistory, urls }) => {
    const gone = allHistory ? (await chrome.storage.local.getKeys()).filter(k => k.startsWith(KEPT)) : urls.map(key)
    if (gone.length) chrome.storage.local.remove(gone)
  })
}
