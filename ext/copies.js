// The panel's own copies: what the first picture shows, the last messages of a task, drafts, and messages on their way.
// They live in chrome.storage.local and not in localStorage, for one reason: what is removed there is only marked as gone, and can be
// read in Chrome's files for good. See erase.js.
import { OURS, erase as clean, store } from './erase.js'

const ME = crypto.randomUUID()
const others = new Set()
const writing = new Set()
const mine = new Map() // the same at hand, so that nobody has to wait for it
for (const [k, v] of Object.entries(await chrome.storage.local.get())) if (OURS.test(k)) mine.set(k, v.is)
// From a version that kept them in localStorage: what only he has comes along.
if (globalThis.localStorage)
  for (const k of Object.keys(localStorage).filter(k => OURS.test(k))) {
    const old = localStorage[k]
    localStorage.removeItem(k)
    try {
      const is = JSON.parse(old)
      if ((k.startsWith('out:') || is.own) && !mine.has(k)) put(k, is)
    } catch {}
  }

export const get = k => mine.get(k) ?? null
export const keys = start => [...mine.keys()].filter(k => k.startsWith(start))
/** On the disk within milliseconds, also when Chrome dies right after. */
export function put(k, is) {
  mine.set(k, is)
  writing.add(k)
  store(() => {
    if (mine.get(k) !== is) return
    writing.delete(k)
    return chrome.storage.local.set({ [k]: { by: ME, is } })
  }).catch(() => {})
}
// A page can close before its write gets the lock. Hand Chrome the
// last unsaved letters now, before the page loses its callbacks.
addEventListener('pagehide', () => {
  for (const k of writing) {
    const is = mine.get(k)
    if (is?.own || (is && k.startsWith('out:'))) chrome.storage.local.set({ [k]: { by: ME, is } })
  }
})
export function drop(k) {
  writing.delete(k)
  if (mine.delete(k)) store(() => !mine.has(k) && chrome.storage.local.remove(k))
}
/** Hears the name of what another page has changed. */
export const onOther = f => others.add(f)
chrome.storage.local.onChanged.addListener(async changes => {
  for (const [k, { newValue: now }] of Object.entries(changes)) {
    if (!OURS.test(k) || now?.by === ME) continue
    if (now) mine.set(k, now.is)
    else {
      // Gone for good, or only for the moment in which `erase` writes all anew.
      const was = mine.get(k)
      if (was === undefined || k in (await store(() => chrome.storage.local.get(k))) || mine.get(k) !== was) continue
      mine.delete(k)
    }
    others.forEach(f => f(k))
  }
})
/** Forgets all but what `keep(name, copy)` wants, here and on the disk. */
export function erase(keep) {
  for (const [k, is] of mine) if (!keep(k, is)) { mine.delete(k); writing.delete(k) }
  return clean(keep)
}
