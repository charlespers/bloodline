// Small helpers for building nodes. Nothing here or elsewhere takes HTML as text.
export function h(tag, props, ...kids) {
  const e = document.createElement(tag)
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false) continue
    if (k.startsWith('on')) e.addEventListener(k.slice(2), v)
    else if (k in e && k !== 'list' && k !== 'form') e[k] = v
    else e.setAttribute(k, v === true ? '' : v)
  }
  e.append(...kids.flat(Infinity).filter(k => k != null && k !== false))
  return e
}
export const $ = id => document.getElementById(id)

/** Makes `parent` hold one node per item, in order, and touches only what differs, so focus and scroll place stay. */
export function keyed(parent, items, key, draw) {
  const had = (parent._nodes ??= new Map())
  const now = new Map()
  // What is gone or drawn anew makes room first. Otherwise every row after it is moved, and a moved box loses the cursor.
  const stay = new Set(items.map(key))
  for (const [k, node] of had) if (!stay.has(k)) node.remove()
  let at = parent.firstChild
  for (const item of items) {
    const k = key(item)
    const was = had.get(k)
    const node = draw(item, was)
    now.set(k, node)
    if (was && was !== node && was.parentNode === parent) {
      if (at === was) at = node
      was.replaceWith(node)
    }
    if (node === at) at = at.nextSibling
    else parent.insertBefore(node, at)
  }
  parent._nodes = now
}
/** A `draw` for `keyed` that keeps a node while `sign(item)` says the same. */
export const steady = (sign, make) => (item, old) => {
  const s = sign(item)
  if (old && old._sign === s) return old
  const node = make(item)
  node._sign = s
  // The keyboard stays where it was when a row is drawn anew.
  if (old && old.contains(document.activeElement)) queueMicrotask(() => node.focus())
  return node
}

export const seconds = () => Date.now() / 1000
/** "now", "4 min", "3 h", "2 d", or a date. */
export function ago(at) {
  const s = Math.max(0, seconds() - at)
  if (s < 60) return 'now'
  if (s < 3600) return `${Math.floor(s / 60)} min`
  if (s < 86400) return `${Math.floor(s / 3600)} h`
  if (s < 7 * 86400) return `${Math.floor(s / 86400)} d`
  return new Date(at * 1000).toLocaleDateString(undefined, { day: 'numeric', month: 'short' })
}
/** The time of day, with the day when that isn't today. */
export const clock = at => new Date(at * 1000).toLocaleString([], { ...(new Date(at * 1000).toDateString() !== new Date().toDateString() && { weekday: 'short' }), hour: '2-digit', minute: '2-digit' })
export const span = s => (s < 60 ? `${Math.round(s)} s` : s < 3600 ? `${Math.floor(s / 60)} min` : `${Math.floor(s / 3600)} h ${Math.floor((s % 3600) / 60)} min`)

/** An address we may open: web pages and mail, nothing else. */
export function address(text) {
  try {
    const u = new URL(text)
    return ['http:', 'https:', 'mailto:'].includes(u.protocol) ? u : null
  } catch {
    return null
  }
}

// Characters that change the order of what is around them, or can't be seen. Joiners stay: emoji, Persian and Hindi need them.
const HIDDEN = /[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u00ad\u061c\u115f\u1160\u180e\u200b\u200e\u200f\u202a-\u202e\u2060-\u2064\u2066-\u206f\u3164\ufeff\uffa0\u{e0000}-\u{e007f}]/gu
/** Text that has to be exactly what it looks like: hidden characters are shown by name. */
export function exact(text) {
  const out = []
  let from = 0
  for (const m of String(text).matchAll(HIDDEN)) {
    out.push(text.slice(from, m.index), h('span', { className: 'hidden-sign' }, `[hidden U+${m[0].codePointAt(0).toString(16).toUpperCase().padStart(4, '0')}]`))
    from = m.index + m[0].length
  }
  out.push(String(text).slice(from))
  return out.filter(p => p !== '')
}
/** One line for a title or a label, without anything that could turn its surroundings round. */
export const line = text => String(text ?? '').replace(HIDDEN, '').replace(/\s+/g, ' ').trim()
/** After a dialog has closed Chrome gives the focus back, but at times without a cursor, and then what he types goes nowhere. */
export function cursor() {
  const at = document.activeElement
  if (!/^(TEXTAREA|INPUT)$/.test(at?.tagName)) return
  at.blur()
  at.focus()
}
/** The colours of his desktop. Kept, so that the next page has them from the start. */
export const paint = theme => {
  const set = Object.entries(theme).filter(([k, v]) => /^(bg|fg|dim|accent|ask|bad)$/.test(k) && /^#[0-9a-f]{6}$/i.test(v))
  if (!set.length) return
  const css = document.documentElement
  const all = Object.fromEntries(set)
  for (const [k, v] of set) css.style.setProperty('--' + k, v)
  if (all.bg) {
    const [r, g, b] = [1, 3, 5].map(i => parseInt(all.bg.slice(i, i + 2), 16))
    css.dataset.theme = r * 0.299 + g * 0.587 + b * 0.114 < 128 ? 'dark' : 'light'
    css.style.colorScheme = css.dataset.theme
  }
  localStorage.theme = JSON.stringify(all)
}
