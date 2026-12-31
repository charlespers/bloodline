// A short list to pick from: below a button, or above the box while he writes.
import { h } from './dom.js'
import { row } from './list.js'

let open = null
export const popped = () => open
let last = ['', []] // the same words are looked for in thousands of texts
const words = typed => (last[0] === typed ? last : (last = [typed, typed.toLowerCase().split(/\s+/).filter(Boolean)]))[1]
const LETTER = /[\p{L}\p{N}]/u
/** How well `text` answers to what was typed: 0 is not at all. Every word has to be somewhere in it. */
export function fits(typed, text) {
  const t = text.toLowerCase()
  let all = 1
  for (const w of words(typed)) {
    const at = t.indexOf(w)
    if (at < 0) return 0
    all += at === 0 ? 4 : LETTER.test(t[at - 1]) ? 1 : 3
  }
  return all
}
export const best = (typed, items, n = 50) => (typed ? items.map(i => [fits(typed, `${i.title} ${i.also || ''}`), i]).filter(x => x[0]).sort((a, b) => b[0] - a[0]).map(x => x[1]) : items).slice(0, n)

/** Items are { sign, title, right, small, off, run }. With `box`, that keeps the keyboard and passes its keys to `key`. */
export function pop(items, { under, box, label }) {
  const again = open?.under === under && !box
  close()
  if (again || !items.length) return null
  let at = Math.max(0, items.findIndex(i => i.now))
  const choice = items.some(i => i.sign === '✓')
  const rows = items.map((item, i) => row({ ...item, sign: null, chosen: choice ? item.sign || '' : undefined, off: null, now: null, run: null, also: null, group: null, id: `pop${i}`, role: 'option', tabIndex: -1, 'aria-disabled': item.off ? 'true' : null, onmousedown: e => e.preventDefault(), onclick: () => pick(i) }))
  const node = h('div', { className: `pop ${under ? 'menu' : ''}`, role: 'listbox', 'aria-label': label, tabIndex: -1 }, rows.map((r, i) => [items[i].group && items[i].group !== items[i - 1]?.group && h('h2', { role: 'presentation' }, items[i].group), r]))
  const show = () => {
    rows.forEach((r, i) => r.setAttribute('aria-selected', String(i === at)))
    rows[at].scrollIntoView({ block: 'nearest' })
    ;(box || node).setAttribute('aria-activedescendant', `pop${at}`)
  }
  function pick(i) {
    if (items[i].off) return
    close()
    items[i].run()
  }
  const key = e => {
    if (e.isComposing) return false
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') at = (at + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length
    else if (e.key === 'Enter' || (e.key === 'Tab' && box)) pick(at)
    else if (e.key === 'Escape') close()
    else return false
    e.preventDefault()
    e.stopPropagation()
    if (open) show()
    return true
  }
  const back = document.activeElement
  open = { node, key, under, box, at: () => at, close: () => {
    node.remove()
    box?.removeAttribute('aria-activedescendant')
    under?.setAttribute('aria-expanded', 'false')
    if (!box && back?.isConnected) back.focus()
  } }
  ;(under ? document.body : box.form).append(node)
  if (under) {
    under.setAttribute('aria-expanded', 'true')
    place(node, under)
    node.addEventListener('keydown', key)
    node.addEventListener('focusout', e => node.contains(e.relatedTarget) || close())
    node.focus()
  }
  show()
  return open
}
function place(node, under) {
  const at = under.getBoundingClientRect()
  node.style.insetInlineEnd = 'auto'
  node.style.left = `${Math.max(6, Math.min(at.left, innerWidth - node.offsetWidth - 6))}px`
  if (at.top > innerHeight / 2) Object.assign(node.style, { top: 'auto', bottom: `${innerHeight - at.top + 4}px` })
  else node.style.top = `${at.bottom + 4}px`
}
export function close() {
  const had = open
  open = null
  had?.close()
}
