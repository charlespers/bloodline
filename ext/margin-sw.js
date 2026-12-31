// The worker's half of marks: it brings the code into a page, keeps a copy of all marks so that they are there at once and without the
// daemon, and hands on what is new. The store in the daemon is what counts.
import './margin.js'
import { erase, store } from './erase.js'
import { open } from './groups.js'
import { onForgotten } from './forgot.js'
import { onChange, onState, watch } from './link.js'

const { address } = globalThis.__blMargin
const files = { margin: ['page/margin.js'], read: ['page/read.js', 'page/reading.js'] }
const STYLE = `::highlight(bl-mark) { background-color: rgb(255 208 64 / 0.42); }
::highlight(bl-mark-changed) { background-color: rgb(255 208 64 / 0.2); text-decoration: underline dashed 1px; }
::highlight(bl-here) { background-color: rgb(255 160 40 / 0.72); }`
let reach

async function load(tab, read) {
  const target = { tabId: tab, frameIds: [0] }
  const [{ result: had }] = await chrome.scripting.executeScript({ target, func: () => [!!globalThis.__blMargin?.run, !!globalThis.__blMargin?.read] })
  if (!had[0]) await chrome.scripting.insertCSS({ target, css: STYLE })
  const want = [...(had[0] ? [] : files.margin), ...(read && !had[1] ? files.read : [])]
  if (want.length) await chrome.scripting.executeScript({ target, files: want })
}
/** Calls `func` in the page with all of it there. */
async function within(tab, func, args, read) {
  await load(tab, read)
  return (await chrome.scripting.executeScript({ target: { tabId: tab, frameIds: [0] }, func, args }))[0]?.result
}

// ---- the copy, and what the daemon hasn't got yet. One thing at a time, or one of two marks made at once would be lost.
let last = Promise.resolve()
const turn = f => (last = last.then(() => f(), () => f()))
const get = async k => (await chrome.storage.local.get(k))[k]?.is
const put = (k, is) => store(() => (is === undefined ? chrome.storage.local.remove(k) : chrome.storage.local.set({ [k]: { is } })))
/** Changes the marks of one page here, and leaves `[op, arg]` for the daemon. */
const change = (url, f, ...send) => turn(async () => {
  const marks = f((await get('mark:' + url)) || [])
  await put('mark:' + url, marks.length ? marks : undefined)
  await store(async () => {
    const { margin_out = [] } = await chrome.storage.local.get('margin_out')
    return chrome.storage.local.set({ margin_out: [...margin_out, send] })
  })
})
/** Gives what went wrong with the last of it, or why it has to wait. */
const flush = () => turn(async () => {
  let said = {}
  let stale = false
  for (;;) {
    const { margin_out: [first, ...rest] = [] } = await chrome.storage.local.get('margin_out')
    if (!first) return said
    try {
      const { why } = await reach(...first)
      stale = false
      said = why ? { error: why } : {}
    } catch (e) {
      // Only what the daemon looked at and refused is over.
      if (!/^(arguments|large|missing|stale)$/.test(e.code)) return { later: e.code === 'off' || e.code === 'setup' ? 'Bloodline isn’t running.' : e.message }
      said = { error: e.message }
      stale = e.code === 'stale'
      // The page shows what isn't kept.
      if (e.code !== 'missing') await all().catch(() => {})
    }
    await store(() => chrome.storage.local.set({ margin_out: rest }))
    // He had it forgotten while it waited here. Its words must not stay in Chrome's files either.
    if (first[0] === 'margin.put' && stale) await erase(() => true)
  }
})
/** What changed since the last time, in whichever browser. */
async function all(call = reach) {
  for (let more = true; more; ) {
    const got = await call('margin.sync', { since: (await get('mark:')) || 0 })
    const { margin_out = [] } = await chrome.storage.local.get('margin_out')
    // What waits here is newer than what the daemon says.
    const waits = new Set(margin_out.map(([, arg]) => arg.id))
    for (const { url, marks } of got.pages) {
      const mine = ((await get('mark:' + url)) || []).filter(m => waits.has(m.id))
      const now = [...marks.filter(m => !waits.has(m.id)), ...mine]
      await put('mark:' + url, now.length ? now : undefined)
    }
    await put('mark:', got.at)
    more = got.more
  }
}
const sync = async () => {
  if ((await flush())?.later) return
  await turn(all).catch(() => {})
}

/** Goes to where a page says this: in the tab that has it already, or in a new one. */
async function show({ url, mark, task, active = true }) {
  const want = address(url)
  const find = async () => (await chrome.tabs.query({})).filter(t => !t.incognito && address(t.pendingUrl || t.url) === want).at(-1)
  let tab = await find()
  if (tab && active) {
    await chrome.tabs.update(tab.id, { active: true })
    await chrome.windows.update(tab.windowId, { focused: true })
  } else if (!tab) {
    // From the panel's own window it opens beside that, as other links do.
    if (mark.own && (await reach('desk.link', { url }).catch(() => false))) for (let i = 0; i < 30 && !(tab = await find()); i++) await new Promise(done => setTimeout(done, 100))
    else await (task?.id ? open(task.id, url, { active, name: task.title, state: task.state }) : chrome.tabs.create({ url, active }))
    tab ||= await find()
  }
  if (!tab) return
  for (let i = 0; i < 100 && (await chrome.tabs.get(tab.id)).status !== 'complete'; i++) await new Promise(done => setTimeout(done, 200))
  // A PDF, a page of the shop: Chrome says no there.
  await within(tab.id, m => void globalThis.__blMargin.go(m), [mark]).catch(() => {})
}
const colours = theme => {
  const c = theme?.colors
  if (!c) return
  const names = { bg: 'bg', 'bg-elev': 'raise', fg: 'fg', muted: 'dim', border: 'line', hover: 'sel', accent: 'accent', 'accent-fg': 'bg', danger: 'bad' }
  const vars = Object.fromEntries(Object.entries(names).filter(([, k]) => /^#[0-9a-f]{6}$/i.test(c[k])).map(([k, from]) => ['--bl-' + k, c[from]]))
  return chrome.storage.local.set({ bl_theme: vars })
}

export function start(call) {
  reach = call
  watch('margin')
  onChange(m => {
    if (m.scope === 'desk' && m.live?.theme) colours(m.live.theme)
    if (m.scope === 'margin' && m.kind === 'page') turn(all).catch(() => {})
  })
  // Nothing of a mark is written while the copies go.
  onForgotten(() => new Promise(held => turn(() => new Promise(free => held(() => (free(), sync()))))))
  onState(({ on }) => on && sync())
  // He had something forgotten, and all copies went with it.
  chrome.storage.local.onChanged.addListener(async c => {
    if (c['mark:'] && !c['mark:'].newValue) sync()
    const pages = new Map(Object.entries(c).filter(([k]) => k.startsWith('mark:http')).map(([k, v]) => [k.slice(5), v.newValue?.is || []]))
    if (!pages.size) return
    for (const t of await chrome.tabs.query({ url: ['http://*/*', 'https://*/*'] })) {
      const of = address(t.url)
      if (pages.has(of) && !t.discarded) chrome.tabs.sendMessage(t.id, { marks: pages.get(of), of }, { frameId: 0 }).catch(() => {})
    }
  })
  // Another browser of his may have marked something since. Only for somebody who marks.
  chrome.runtime.onStartup.addListener(async () => (await get('mark:')) && sync())
  chrome.contextMenus?.onClicked.addListener((info, tab) => {
    const what = { 'bl-margin-mark': 'mark', 'bl-margin-read': 'read' }[info.menuItemId]
    if (what && tab?.id) act(tab.id, what)
  })
  const act = (tab, what) => within(tab, w => void globalThis.__blMargin.run(w), [what], what === 'read')

  chrome.runtime.onMessage.addListener((m, from, answer) => {
    if (!m.margin) return
    const ours = from.url?.startsWith(chrome.runtime.getURL(''))
    const run = async () => {
      if (ours) {
        if (m.margin === 'go') return show(m)
        if (m.margin === 'sync') return sync()
        if (m.margin === 'act') return act(m.tab, m.act)
        return
      }
      if (!from.tab) return
      if (m.margin === 'load') return load(from.tab.id, m.read)
      if (m.margin === 'theme') return colours((await reach('desk.state')).theme)
      if (from.tab.incognito) return { error: 'Nothing is kept from an Incognito window.' }
      const url = address(m.page)
      if (!url || new URL(url).origin !== from.origin) return { error: 'This page can’t be marked.' }
      const { id } = m
      if (m.margin === 'put') await change(url, marks => [...marks.filter(x => x.id !== m.mark.id), m.mark], 'margin.put', { ...m.mark, state: undefined, url, title: from.tab.title })
      if (m.margin === 'set') await change(url, marks => marks.map(x => (x.id === id ? { ...x, ...m.now } : x)), 'margin.set', { id, ...m.now, was: m.was })
      if (m.margin === 'drop') await change(url, marks => marks.filter(x => x.id !== id), 'margin.drop', { id })
      return flush()
    }
    run().then(answer, e => answer({ error: e.message }))
    return true
  })
}
