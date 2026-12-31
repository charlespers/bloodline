// One place that says what is done to the pages of a site before he sees them: calm-page.js hides clutter, rules/noise.json keeps ads
// and trackers out, page/bend.js makes his own changes. What holds where is in site.js.
import { register as bends } from './bend.js'
import { store } from './erase.js'
import { reach } from './groups.js'
import { onForgotten } from './forgot.js'
import { onState } from './link.js'
import { LOCAL, asMade, entry, kept, loud, site, what } from './site.js'

const WEB = ['http://*/*', 'https://*/*']
const at = s => `*://${/^[\d.]+$|^\[/.test(s) ? s : '*.' + s}/*`

/** Chrome does it from here on, also while this worker sleeps, and from the first moment of each page. */
async function apply(all) {
  const main = all['']?.what || 'hide'
  const off = [...new Set([...Object.keys(all).filter(s => s && loud(all[s].what)), ...LOCAL.filter(s => !all[s]?.what)])]
  const on = Object.keys(all).filter(s => s && /hide|no/.test(all[s].what))
  const quiet = (id, matches, more) => ({ id, matches, js: ['calm-key.js', 'calm-page.js', main === 'no' ? 'calm-no.js' : 'calm-hide.js'], runAt: 'document_start', allFrames: main === 'no', ...more })
  const had = (await chrome.scripting.getRegisteredContentScripts()).map(s => s.id).filter(id => /^calm/.test(id))
  // With an empty list Chrome takes away everybody's.
  if (had.length) await chrome.scripting.unregisterContentScripts({ ids: had })
  await chrome.scripting.registerContentScripts([
    main !== 'off' && quiet('calm', WEB, { excludeMatches: [...off, ...on].map(at) }),
    on.length && quiet('calm-on', on.map(at)),
    { id: 'calm-off', matches: main === 'off' ? WEB : off.map(at), js: ['calm-key.js'], runAt: 'document_start' },
  ].filter(Boolean))
  await chrome.declarativeNetRequest.updateEnabledRulesets(main === 'off' ? { disableRulesetIds: ['noise'] } : { enableRulesetIds: ['noise'] })
  await chrome.declarativeNetRequest.updateDynamicRules({ removeRuleIds: [1, 2], addRules: [
    { id: 1, priority: 9, action: { type: 'allowAllRequests' }, condition: { requestDomains: off, ...(on.length && { excludedRequestDomains: on }), resourceTypes: ['main_frame'] } },
    // What the site's own worker asks for belongs to no page.
    { id: 2, priority: 9, action: { type: 'allow' }, condition: { initiatorDomains: off, ...(on.length && { excludedInitiatorDomains: on }) } },
  ] })
  await bends()
}
let last = Promise.resolve()
const inTurn = f => (last = last.catch(() => {}).then(f))
/** Takes over what is newer, here and in the daemon. */
const merge = more => inTurn(async () => {
  const all = await kept()
  const newer = Object.entries(more).filter(([s, v]) => !(all[s]?.at >= v.at))
  if (!newer.length) return all
  Object.assign(all, Object.fromEntries(newer))
  await store(() => chrome.storage.local.set({ calm: all }))
  await apply(all)
  return all
})
/** Without a daemon it holds here, and is told the next time. */
const sync = async () => reach('calm.sync', { sites: await kept() }).then(r => merge(r.sites)).catch(kept)
async function say(s, w) {
  const all = await merge({ [s]: { what: w, at: Date.now() / 1000 } })
  sync()
  return all
}
/** Whether a change of his is at work there. */
async function changed(all, url) {
  const key = 'bend:' + new URL(url).host
  return !asMade(all, site(url)) && !!(await chrome.storage.local.get(key))[key]
}
/** Shows the page exactly as the site made it, or as he has it, and keeps to that on this site. Loads it anew unless he has written
 *  something there. */
export async function flip(tab) {
  const s = site(tab?.url)
  if (!s) throw new Error('This is no web page.')
  const all = await kept()
  const bent = await changed(all, tab.url)
  const off = bent || !loud(what(all, s))
  // Set for example.com, said on shop.example.com: it is the entry that counts that goes.
  await say(entry(all, s) || s, off ? 'off' : asMade(all, s) ? '' : 'hide')
  if (bent || !off) chrome.tabs.sendMessage(tab.id, { bend: { before: off } }, { frameId: 0 }).catch(() => {})
  const [{ result: written } = {}] = await chrome.scripting.executeScript({ target: { tabId: tab.id }, args: [off], func: off => {
    off ? globalThis.calmed?.back() : globalThis.calmed?.again()
    return [...document.querySelectorAll('input:not([type=hidden]),textarea')].some(e => (/checkbox|radio/.test(e.type) ? e.checked !== e.defaultChecked : e.value !== e.defaultValue) && e.checkVisibility())
  } }).catch(() => [])
  if (!written) await chrome.tabs.reload(tab.id)
  return { site: s, off, written: !!written }
}
/** The site won't work without its ads. Once, and not where he has said that he wants it quiet. His own changes stay. */
async function ads(tab) {
  const s = site(tab.url)
  if (!s || entry(await kept(), s)) return
  await say(s, 'ads')
  await chrome.tabs.reload(tab.id)
}
/** What was taken out of the way on a page. */
async function found(tab) {
  const [{ result } = {}] = await chrome.scripting.executeScript({ target: { tabId: tab.id }, func: () => globalThis.calmed?.found() }).catch(() => [])
  return result || []
}

export function start() {
  chrome.runtime.onInstalled.addListener(() => inTurn(async () => apply(await kept())).then(sync))
  // Only for somebody who has said something: otherwise the daemon isn't started for it.
  chrome.runtime.onStartup.addListener(async () => Object.keys(await kept()).length && sync())
  onState(({ on }) => on && sync())
  // A site he had forgotten must not come back from here. What the daemon still has comes with the next answer.
  onForgotten(at => inTurn(async () => {
    const all = Object.fromEntries(Object.entries(await kept()).filter(([s, v]) => !s || v.at > at))
    await store(() => chrome.storage.local.set({ calm: all }))
    await apply(all)
  }).then(() => sync))
  chrome.contextMenus.create({ id: 'calm', title: 'Show this site as it was made, or as you had it', contexts: ['page'] }, () => void chrome.runtime.lastError)
  chrome.contextMenus.onClicked.addListener((i, tab) => i.menuItemId === 'calm' && flip(tab).catch(() => {}))
  chrome.commands.onCommand.addListener((c, tab) => c === 'calm' && flip(tab).catch(() => {}))
  chrome.runtime.onMessage.addListener((m, from, answer) => {
    if (m.calm === 'ads' && from.tab && !from.frameId) return void ads(from.tab).catch(() => {})
    if (m.calm === 'flip' && from.tab && !from.frameId && !from.url?.startsWith(chrome.runtime.getURL(''))) return void flip(from.tab).catch(() => {})
    if (!m.calm || from.id !== chrome.runtime.id || !from.url?.startsWith(chrome.runtime.getURL(''))) return
    const run = { flip: () => flip(m.tab), get: async () => ({ all: await sync(), found: m.tab ? await found(m.tab) : [], state: m.tab && what(await kept(), site(m.tab.url)), bent: !!m.tab && (await changed(await kept(), m.tab.url)) }), set: () => say(m.site, m.what) }[m.calm]
    run?.().then(answer, e => answer({ error: e.message }))
    return !!run
  })
}
