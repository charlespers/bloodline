// One box for tabs, tasks, projects, closed tabs, pages from before and commands.
import { reading } from '../pages.js'
import { maybe } from '../link.js'
import { commands, page } from './commands.js'
import { tip } from './composer.js'
import { ago, cursor, h, keyed, line, steady } from './dom.js'
import { mark, row } from './list.js'
import { back, saved } from './sets.js'
import { fits } from './pop.js'
import { S, asksOf, closed as ended, onForgotten } from './state.js'
import * as tabs from './tabs.js'

const MOST = 40
let box = null
onForgotten(() => box?.close())
chrome.storage.local.onChanged.addListener(c => {
  if (c.pages?.newValue?.off) box?.dispatchEvent(new Event('pagesoff'))
})
export const finding = () => !!box
/** `leave` is called once he has gone somewhere. `alone`: this window is there for nothing else. `start` begins a task with what he typed. */
export async function find({ go, start, alone = false, leave = () => {} }) {
  if (box?.open) return box.close()
  let at = 0
  let found = []
  let all = []
  let open = [] // the addresses of his tabs, which aren't shown a second time as pages from before
  const named = i => (i.names ??= `${i.title} ${i.also || ''}`.toLowerCase())
  let hits = {} // what of `all` fits what he had typed, for the next letter
  let past = [] // from the daemon's memory of pages and chats, for the letters he typed last
  const input = h('input', { type: 'text', role: 'combobox', 'aria-expanded': 'true', 'aria-controls': 'found', 'aria-label': 'Find', placeholder: 'Tabs, tasks, projects, commands', autocomplete: 'off', dir: 'auto', spellcheck: false })
  const list = h('div', { className: 'found', id: 'found', role: 'listbox', 'aria-label': 'Found' })
  const help = 'Enter opens, Shift+Enter opens beside, Ctrl+Backspace closes a tab'
  const mine = box = h('dialog', { 'aria-label': 'Find', onclose: () => (mine.remove(), box === mine && (box = null), cursor()), oncancel: () => alone && window.close() }, input, list, h('p', { className: 'hint' }, help))
  document.body.append(box)
  box.showModal()

  const then = f => () => {
    box?.close()
    f()
    leave()
  }
  async function gather() {
    const sets = Promise.all([...S.projects.values()].filter(p => !p.archived).map(async p => [p, await saved(p.id)]))
    const [there, closed, groups] = await Promise.all([chrome.tabs.query({}), chrome.sessions.getRecentlyClosed({ maxResults: 25 }), chrome.tabGroups.query({})])
    const group = t => line(groups.find(g => g.id === t.groupId)?.title)
    const me = await chrome.tabs.getCurrent()
    open = there.map(t => t.url)
    all = [
      ...there.filter(t => !t.incognito && t.id !== me?.id).sort((a, b) => (b.lastAccessed || 0) - (a.lastAccessed || 0)).map((t, i) => ({ key: 't' + t.id, sign: '', title: line(t.title) || t.url, right: place(t.url), also: `${t.url} ${group(t)}`, more: 3 - i / 1000, tab: t, run: then(() => tabs.go(t)), beside: then(() => tabs.beside(t)) })),
      ...[...S.tasks.values(), ...S.threads.values()].sort((a, b) => b.changed - a.changed).map((t, i) => ({ key: 'k' + t.id, sign: () => mark(asksOf(t.id).length ? 'asking' : t.state, false, !!ended(t)), title: line(t.title), right: `task, ${ago(t.changed)}`, small: null, also: line(t.line), more: 2 - i / 1000, run: () => (box.close(), go(t)), beside: t.outside ? null : then(() => tabs.beside({ url: chrome.runtime.getURL(`task.html?id=${encodeURIComponent(t.id)}`) })) })),
      ...[...S.projects.values()].filter(p => !p.archived).map(p => ({ key: 'p' + p.id, sign: '/', title: line(p.name), right: 'project', more: 2, run: () => (box.close(), page.project(p)) })),
      ...[...S.routines.values()].filter(r => r.kind !== 'wait').map(r => ({ key: 'r' + r.id, sign: '/', title: line(r.name), right: 'routine', also: line(r.instructions), more: 1.5, run: () => (box.close(), page.screen('routines', r.id)) })),
      ...commands().map(c => ({ key: 'c' + c.title, sign: '/', title: c.title, right: c.key || 'command', also: c.also, more: 1, run: () => (box.close(), c.run()) })),
      ...closed.filter(c => c.tab?.url && !c.tab.incognito && !c.tab.url.startsWith(chrome.runtime.getURL(''))).map((c, i) => ({ key: 'x' + c.tab.sessionId, sign: '', title: line(c.tab.title) || c.tab.url, right: 'closed', past: true, url: c.tab.url, also: c.tab.url, more: -i / 1000, run: then(() => chrome.sessions.restore(c.tab.sessionId)), beside: then(() => tabs.beside({ url: c.tab.url })) })),
    ]
    draw()
    requestIdleCallback(() => all.forEach(named))
    for (const [p, n] of await sets) {
      if (n) all.push({ key: 's' + p.id, sign: '/', title: `Open the tabs of ${line(p.name)}`, right: `${n} tabs`, more: 1.5, run: then(() => back(p)) })
    }
    draw()
  }
  /** What is in his tabs, read when he looks for something and forgotten when Find closes. Nothing of it leaves Chrome. */
  let scanning
  // A switch pressed in the last dialog can take effect after the next
  // one opened. Drop live snippets, not his new search or its cursor.
  mine.addEventListener('pagesoff', () => {
    for (const i of all) if (i.tab) {
      delete i.text
      delete i.low
    }
    draw()
  })
  async function read() {
    await gathered
    if (!mine.open || S.away) return
    const { got } = await reading(async () => {
      const [sites, rules] = await Promise.all([maybe('site.list'), maybe('memory.privacy')])
      if (!sites || !rules || !mine.open || S.away) return []
      return Promise.all(all.filter(i => tabs.web(i.tab)).map(async i => {
        const { hostname, origin } = new URL(i.tab.url)
        if (sites.includes(origin) || rules.blocked.some(d => hostname === d || hostname.endsWith('.' + d))) return
        const text = await tabs.searchable(i.tab)
        if (text) return { i, text: text.replace(/\s+/g, ' ') }
      }))
    })
    if (!mine.open) return
    for (const { i, text } of got.filter(Boolean)) Object.assign(i, { text, low: text.toLowerCase() })
    if (input.value.trim().length > 2) draw()
  }
  /** A tab by what is in it. It stands below those whose name fits, with the words around the first that was found. */
  function within(typed, i) {
    if (!i.tab || typed.length < 3) return 0
    const words = typed.toLowerCase().split(/\s+/)
    if (i.low && words.every(w => i.low.includes(w))) {
      const at = i.low.indexOf(words[0])
      i.around = `${at > 30 ? '…' : ''}${line(i.text.slice(Math.max(0, at - 30), at + 90))}`
      return 0.5
    }
    // One that sleeps can't be read, but may have been kept when he read it.
    const kept = past.find(p => p.url === i.tab.url && p.around)
    if (kept) i.around = kept.around
    return kept ? 0.5 : 0
  }
  // What it does is looked up when he presses: the same row may stand for a page that was found again.
  const rows = steady(i => [i.title, i.right, i.small || (!i.past && i.around) || '', i.sign?.call ? i.sign().className : i.sign].join('\n'), i => row({ sign: i.sign?.call ? i.sign() : i.sign, title: i.title, right: i.right, small: i.small || (!i.past && i.around), role: 'option', tabIndex: -1, onclick: e => {
    const now = found.find(x => x.key === i.key)
    e.shiftKey && now.beside ? now.beside() : now.run()
  } }))
  function draw() {
    if (!mine.open) return
    const selected = moved && found[at]?.key
    const typed = input.value.trim()
    // More letters never find what fewer didn't, so only that is looked at again, and the tabs, whose text comes in later.
    const known = hits.among === all.length && hits.typed && typed.startsWith(hits.typed)
    const same = known && typed === hits.typed
    const pool = known ? hits.rows : all
    const now = []
    const rank = i => {
      if (!i.past) i.around = null
      const fit = typed ? (same && !i.tab && !i.past ? i.fit : fits(typed, named(i))) || within(typed, i) : 1
      i.fit = fit
      if (fit || i.tab) now.push(i)
      return fit
    }
    const ranked = pool.filter(rank)
    hits = { among: all.length, typed, rows: now.slice() }
    ranked.push(...past.filter(rank))
    ranked.sort((a, b) => b.fit + b.more / 10 - a.fit - a.more / 10)
    // The same page, open and in the past: once.
    const seen = new Set(open)
    found = ranked.filter(i => !(i.past && seen.has(i.url)) && seen.add(i.url)).slice(0, MOST)
    // The number of a job, as agents write it down.
    const [job] = typed.match(/\bj[0-9a-f]{8}\b/) || []
    if (job) found.unshift({ key: job, sign: '#', title: `Job ${job}`, right: 'what came of it', run: () => (box.close(), page.screen('where', job)) })
    if (typed) found.push({ key: '+', sign: '+', title: `New task: ${typed}`, run: () => (box.close(), start(typed)) })
    if (selected && !found.some(i => i.key === selected)) moved = false
    at = moved ? found.findIndex(i => i.key === selected) : 0
    keyed(list, found, i => i.key, rows)
    pick()
  }
  function pick() {
    ;[...list.children].forEach((r, n) => ((r.id = `f${n}`), r.setAttribute('aria-selected', String(n === at))))
    list.children[at]?.scrollIntoView({ block: 'nearest' })
    input.setAttribute('aria-activedescendant', `f${at}`)
  }
  let asked = 0
  let moved = false // with the arrows, to something he chose
  let remembering = null
  async function remember() {
    const mine = ++asked
    const text = input.value.trim()
    past = []
    if (text.length < 2) return
    // Chrome knows every page he opened, by name and address. The daemon knows what was in those it kept.
    const [own, kept] = await Promise.all([
      chrome.history.search({ text, startTime: 0, maxResults: 20 }).catch(() => []),
      text.length < 3 ? null : maybe('history.search', { kinds: ['history', 'bookmark', 'snapshot', 'shelf'], query: text, prefix: true, limit: 20 }).catch(() => null),
    ])
    if (mine !== asked || !box) return
    const all = [...own, ...(kept?.hits || [])].filter(p => /^https?:/.test(p.url))
    const pages = new Map(all.map(p => [p.url, p]))
    for (const p of all.filter(p => p.kind === 'shelf').reverse()) pages.set(p.url, p)
    past = [...pages.values()].map((p, i) => ({ key: 'h' + p.url, past: true, url: p.url, sign: '', title: line(p.title || place(p.url)), around: p.snippet && line(p.snippet), right: `${p.kind === 'shelf' ? 'put away' : 'before'}, ${place(p.url)}`, also: `${p.url} ${text}`, more: -1 - i / 1000,
      run: then(() => p.kind === 'shelf' ? chrome.runtime.sendMessage({ tide: p.id }).then(r => r.error && tip(r.error)) : tabs.visit(p.url)), beside: then(() => tabs.beside({ url: p.url })) }))
    draw()
  }
  async function shut(i) {
    if (!i?.tab) return
    await chrome.tabs.remove(i.tab.id)
    all = all.filter(x => x !== i)
    hits = {}
    draw()
    tip(`Closed ${i.title.slice(0, 60)}.`, 'Undo', async () => {
      const [last] = await chrome.sessions.getRecentlyClosed({ maxResults: 1 })
      if (last) chrome.sessions.restore((last.tab || last.window).sessionId)
    })
  }
  input.addEventListener('input', () => {
    at = 0
    moved = false
    mine.querySelector('.hint').textContent = help
    draw()
    remembering = remember()
    if (input.value.trim().length >= 3) scanning ??= read().catch(() => {})
  })
  /** A quick hand must not start a task because the thing he means isn't in the list yet. */
  async function enter(beside) {
    // A search miss is not a decision to send those words to a plan.
    if (found[at]?.key === '+' && !moved) {
      const typed = input.value
      await Promise.all([gathered, remembering, scanning])
      if (!mine.open || moved || input.value !== typed) return
      at = 0
      if (found[0]?.key === '+') {
        mine.querySelector('.hint').textContent = 'No match. To send this, select New task with ↓ and press Enter.'
        return
      }
    }
    const i = mine.open && found[at]
    if (i) beside && i.beside ? i.beside() : i.run()
  }
  input.addEventListener('keydown', e => {
    if (e.isComposing || !found.length) return
    const i = found[at]
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      at = (at + (e.key === 'ArrowDown' ? 1 : -1) + found.length) % found.length
      moved = true
      pick()
    } else if (e.key === 'Enter') enter(e.shiftKey)
    else if (e.key === 'Backspace' && (e.ctrlKey || e.metaKey) && i?.tab) shut(i)
    else if ((e.ctrlKey || e.metaKey) && e.key === 'k') box.close()
    else return
    e.preventDefault()
    e.stopPropagation()
  })
  draw()
  const gathered = gather()
  await gathered
}
const place = url => {
  try {
    const u = new URL(url)
    return u.host || u.protocol
  } catch {
    return ''
  }
}
