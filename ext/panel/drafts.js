// Half-written messages, and messages on their way. Each letter is kept here at once, and in the daemon a moment later.
import * as copies from '../copies.js'
import { call, onState } from '../link.js'

const name = place => 'draft:' + place
const EMPTY = { text: '', data: {} }
const have = place => copies.get(name(place))
let on = false
const later = new Map()

/** What we have at once. */
export const now = place => have(place) || EMPTY
/** What is kept elsewhere, when that is newer: null means that `now` is right. */
export async function newest(place) {
  const before = have(place)
  if (before?.own) return null
  const there = await call('draft.get', { place }).catch(() => null)
  const after = have(place)
  if (!there || after !== before || after?.own || same(there, after || EMPTY)) return null
  store(place, { ...there, own: false, at: Date.now() })
  return there
}
const same = (a, b) => a.text === b.text && JSON.stringify(a.data || {}) === JSON.stringify(b.data || {})
function store(place, draft) {
  if (draft.text || Object.keys(draft.data || {}).length || draft.own) copies.put(name(place), draft)
  else copies.drop(name(place))
}
/** `own` stays until the daemon has it. */
export function write(place, text, data = {}) {
  store(place, { text, data, own: true, at: Date.now() })
  if (!later.has(place)) later.set(place, setTimeout(() => push(place), 250))
}
async function push(place) {
  clearTimeout(later.get(place))
  later.delete(place)
  const mine = have(place)
  if (!mine?.own) return
  if (!on) return
  try {
    await call('draft.put', { place, text: mine.text, data: mine.data })
    if (have(place) === mine) store(place, { ...mine, own: false })
  } catch {} // too long for the daemon, or it went away: then this copy has to last
}
/** Hears when another of our pages changes this draft. */
export const onDraft = f => copies.onOther(k => k.startsWith('draft:') && f(k.slice(6), now(k.slice(6))))
addEventListener('pagehide', () => [...later.keys()].forEach(push))

// ---- on their way
/** Sends what he wrote. If the connection or this page goes before the answer, it is sent again, and done once. */
export async function send(op, arg, draft, pages) {
  const key = crypto.randomUUID()
  copies.put('out:' + key, { op, arg, draft, pages, at: Date.now() })
  return deliver(key, op, arg, pages)
}
async function deliver(key, op, arg, pages) {
  try {
    return await call(op, { ...arg, key }, { again: true, pages })
  } finally {
    // An answer of either kind. While there is none we don't get here.
    copies.drop('out:' + key)
  }
}
function unfinished() {
  for (const k of copies.keys('out:')) {
    const { op, arg, draft, pages, at } = copies.get(k)
    // The daemon knows a key for a day. After an hour he would no longer expect it to go off by itself.
    const unnumbered = pages === undefined && arg?.data?.attach?.some(a => a.kind === 'tab' || a.kind === 'group')
    if (op && !unnumbered && Date.now() - at < 3600_000) deliver(k.slice(4), op, arg, pages).catch(e => e.code !== 'forgot' && back(draft))
    else {
      copies.drop(k)
      if (draft) back(draft)
    }
  }
}
/** Puts a message that didn't get through back where he wrote it, before what he has written since. */
export function back({ place, text, data }) {
  const since = now(place)
  write(place, since.text && since.text !== text ? `${text}\n\n${since.text}` : text, { ...data, ...since.data })
}
let first = true
onState(s => {
  if (s.on && !on) {
    on = true
    // What was written while the daemon was away, and what a closed page left.
    for (const k of copies.keys('draft:')) if (have(k.slice(6))?.own) push(k.slice(6))
    if (first) unfinished()
    first = false
  }
  on = s.on
})
