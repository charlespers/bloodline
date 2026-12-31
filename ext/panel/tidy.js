// Puts his tabs in groups by rules he writes himself, "Name: words and sites". No model reads his tabs for this. Nothing is closed,
// he sees the groups first, and one key undoes it.
import { call } from '../link.js'
import { tip } from './composer.js'
import { cursor, h, line } from './dom.js'
import { fits } from './pop.js'
import { looked } from './tabs.js'

const PLACE = 'tidy'
const START = 'Code: github.com gitlab.com localhost\nMail: mail.google.com outlook.com\nDocs: docs.google.com notion.so'

/** "Code: github.com localhost" → { name, words }. */
const parse = text => text.split('\n').map(l => l.match(/^\s*([^:]+):\s*(\S.*)$/)).filter(Boolean).map(m => ({ name: line(m[1]), words: m[2].split(/[\s,]+/).filter(Boolean) }))
const host = t => {
  try {
    return new URL(t.url).host
  } catch {
    return ''
  }
}
/** What the rules make of these tabs. The first rule that fits wins. Pinned tabs, groups and splits stay. Same pages end up side by side. */
export function plan(rules, tabs) {
  const free = tabs.filter(t => !t.pinned && t.groupId === -1 && t.splitViewId === -1)
  const fit = (w, t) => (w.includes('.') || w === 'localhost' ? `.${host(t).replace(/:\d+$/, '')}`.endsWith(`.${w.toLowerCase()}`) : fits(w, line(t.title)) >= 3)
  const out = rules.map(r => ({ name: r.name, tabs: [] }))
  for (const t of free) out[rules.findIndex(r => r.words.some(w => fit(w, t)))]?.tabs.push(t)
  for (const g of out) g.tabs.sort((a, b) => (a.url < b.url ? -1 : a.url > b.url ? 1 : a.index - b.index))
  return out.filter(g => g.tabs.length)
}

export async function tidy() {
  const base = await looked()
  if (!base) return tip('There is no window with tabs to tidy.')
  const tabs = await chrome.tabs.query({ windowId: base.windowId })
  const had = await call('draft.get', { place: PLACE }).catch(() => null)
  let groups = []
  const rules = h('textarea', { rows: 5, 'aria-label': 'Rules', spellcheck: false, value: had?.text || START, oninput: () => show() })
  const list = h('div', { className: 'found', role: 'status' })
  const go = h('button', { type: 'button', className: 'btn go', onclick: () => run() }, 'Group them ', h('kbd', {}, 'Ctrl+Enter'))
  const box = h('dialog', { className: 'tidy', 'aria-label': 'Tidy tabs', onclose: () => (box.remove(), cursor()), onkeydown: e => {
    if (e.key !== 'Enter' || !(e.ctrlKey || e.metaKey)) return
    e.preventDefault()
    run()
  } }, h('h2', {}, 'A name, then words or sites'), rules, list, h('div', { className: 'acts' }, go, h('button', { type: 'button', className: 'btn', onclick: () => box.close() }, 'Leave them')))
  function show() {
    groups = plan(parse(rules.value), tabs)
    const n = groups.reduce((n, g) => n + g.tabs.length, 0)
    go.disabled = !n
    list.replaceChildren(...groups.flatMap(g => [h('h2', {}, g.name, h('span', {}, String(g.tabs.length))), ...g.tabs.map((t, i) => h('div', { className: 'row one' }, h('span'), h('b', { dir: 'auto' }, line(t.title) || t.url), h('time', {}, g.tabs[i - 1]?.url === t.url ? 'twice' : host(t))))]),
      h('p', { className: 'nothing' }, n ? `${tabs.length - n} of ${tabs.length} tabs stay where they are.` : 'No tab fits these rules.'))
  }
  async function run() {
    if (!groups.length) return
    box.close()
    call('draft.put', { place: PLACE, text: rules.value }).catch(() => {})
    const undo = groups.flatMap(g => g.tabs.map(t => ({ id: t.id, index: t.index })))
    const mine = await chrome.tabGroups.query({ windowId: base.windowId })
    for (const g of groups) {
      const same = mine.find(x => x.title === g.name)
      const id = await chrome.tabs.group({ tabIds: g.tabs.map(t => t.id), ...(same ? { groupId: same.id } : { createProperties: { windowId: base.windowId } }) })
      if (!same) await chrome.tabGroups.update(id, { title: g.name })
    }
    tip(`Grouped ${undo.length} tabs.`, 'Undo', async () => {
      const there = new Set((await chrome.tabs.query({})).map(t => t.id))
      const back = undo.filter(t => there.has(t.id)).sort((a, b) => a.index - b.index)
      await chrome.tabs.ungroup(back.map(t => t.id))
      // To the end first, then in from the left: each finds everything before it in place.
      await chrome.tabs.move(back.map(t => t.id), { windowId: base.windowId, index: -1 })
      for (const t of back) await chrome.tabs.move(t.id, { index: t.index })
    })
  }
  document.body.append(box)
  show()
  box.showModal()
  rules.focus()
}
