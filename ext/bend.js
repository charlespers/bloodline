// His changes to sites, kept ready in this Chrome: the daemon has them, and a page can't wait for it. Used by the worker and the panel.
import { store } from './erase.js'
import { call, connect, onChange, onState, watch } from './link.js'
import { asMade, kept } from './site.js'

const FILES = ['page/bend.js']
const one = f => navigator.locks.request('bend', f)
const site = key => (key.startsWith('bend:') ? key.slice(5) : null)

/** Chrome runs our script on these sites only, and not where he wants the page as it was. After an update of the extension it has
 *  forgotten them. */
export async function register() {
  const as = await kept()
  const all = Object.keys(await chrome.storage.local.get()).map(site).filter(host => host && !asMade(as, host))
  // Ports don't belong in a pattern.
  const matches = [...new Set(all.map(host => `*://${host.replace(/:\d+$/, '')}/*`))].sort()
  const [had] = await chrome.scripting.getRegisteredContentScripts({ ids: ['bend'] })
  if (String(had?.matches?.toSorted() || '') === String(matches)) return
  if (had) await chrome.scripting.unregisterContentScripts({ ids: ['bend'] })
  if (matches.length) await chrome.scripting.registerContentScripts([{ id: 'bend', matches, js: FILES, runAt: 'document_start' }])
}
const tabs = async host => (await chrome.tabs.query({ url: `*://${host.replace(/:\d+$/, '')}/*` })).filter(t => URL.parse(t.url)?.host === host && !t.discarded)
const tell = (tab, kept) => chrome.tabs.sendMessage(tab, { bend: { kept } }, { frameId: 0 }).catch(() => {})
export const ready = tab => chrome.scripting.executeScript({ target: { tabId: tab }, files: FILES, injectImmediately: true })

/** Takes over what the daemon has, `all` of `bend.list`. */
const keep = all => one(async () => {
  const had = await chrome.storage.local.get()
  const said = had['bend-said'] || {}
  const sites = new Map()
  for (const b of all) {
    // It stopped fitting while nobody could be told.
    if (b.state !== 'on' || said[b.id]) continue
    const { css, steps, selectors, marks } = b.now
    sites.set(b.site, [...(sites.get(b.site) || []), { id: b.id, path: b.path, css, steps, ...(marks ? { marks } : { selectors }) }])
  }
  const put = {}
  for (const [host, list] of sites) if (JSON.stringify(had['bend:' + host]) !== JSON.stringify(list)) put['bend:' + host] = list
  const broken = all.filter(b => b.state === 'broken' || said[b.id]).map(b => ({ id: b.id, site: b.site, name: b.now.name }))
  if (JSON.stringify(broken) !== JSON.stringify(had['bend-broken'] || [])) put['bend-broken'] = broken
  const gone = Object.keys(had).filter(k => site(k) && !sites.has(site(k)))
  const known = new Set(all.map(b => b.site))
  gone.push(...Object.keys(had).filter(k => k.startsWith('bend-notes:') && !known.has(k.slice(11))))
  await store(() => Promise.all([chrome.storage.local.set(put), gone.length && chrome.storage.local.remove(gone)]))
  await register()
  // The pages that are open. One from before its site had a change doesn't have the script. Where it is, `ready` does nothing. They
  // don't listen to the store themselves, or every letter he writes in the panel would go to them.
  const as = await kept()
  for (const k of [...Object.keys(put), ...gone]) if (site(k) && !asMade(as, site(k))) for (const t of await tabs(site(k))) (put[k] ? ready(t.id) : Promise.resolve()).then(() => tell(t.id, put[k] || [])).catch(() => {})
})
/** Tells the daemon what no longer fitted while it couldn't be told, and gives all there are. Pages that are open follow at once. The
 *  panel and the worker take turns, or the one that asked first and is slower would put back what was before. */
export const load = () => navigator.locks.request('bend-load', async () => {
  const { 'bend-said': said = {} } = await chrome.storage.local.get('bend-said')
  for (const { id, mend } of Object.values(said)) {
    await call('bend.set', { id, broken: { why: 'The site was rebuilt, so this no longer fitted.', mend } }, { soon: true }).catch(e => e.code === 'missing' || Promise.reject(e))
    await one(async () => {
      const { 'bend-said': now = {} } = await chrome.storage.local.get('bend-said')
      delete now[id]
      await chrome.storage.local.set({ 'bend-said': now })
    })
  }
  const all = await call('bend.list', {}, { soon: true })
  await keep(all)
  return all
})

/** One that no longer fits is off from here on, also while the daemon can't be told. */
const broke = b => one(async () => {
  const had = await chrome.storage.local.get()
  const [key, list] = Object.entries(had).find(([k, v]) => site(k) && v.some(c => c.id === b.id)) || []
  if (!key) return
  const rest = list.filter(c => c.id !== b.id)
  await chrome.storage.local.set({ 'bend-said': { ...had['bend-said'], [b.id]: b } })
  await (rest.length ? chrome.storage.local.set({ [key]: rest }) : chrome.storage.local.remove(key))
  for (const t of await tabs(site(key))) tell(t.id, rest)
})
/** In the worker. `need` ends the connection when nobody else uses it. */
export function start(need) {
  chrome.runtime.onMessage.addListener((m, from, answer) => {
    if (!m?.bend || from.id !== chrome.runtime.id || !from.tab || from.frameId) return
    const { more, less, look, broken, marks } = m.bend
    const target = { tabId: from.tab.id, documentIds: [from.documentId] }
    const css = text => ({ target, css: text, origin: 'USER' })
    const work = more ? chrome.scripting.insertCSS(css(more)) : less ? chrome.scripting.removeCSS(css(less)) : look ? chrome.scripting.executeScript({ target, files: ['page/bend-look.js'] }) : broken ? broke(broken) : marks ? (connect(), call('bend.set', marks, { soon: true })) : null
    if (!work) return
    work.then(() => answer(true), () => answer(false))
    if (broken || marks) work.then(() => (connect(), load())).catch(() => {}).then(() => need())
    return true
  })
  watch('bend')
  onState(({ on }) => on && load().catch(() => {}))
  onChange(m => m.scope === 'bend' && !m.live && load().catch(() => {}))
  chrome.runtime.onStartup.addListener(() => need(true))
}
