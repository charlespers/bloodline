// What the pages for memory, history, skills and permissions share.
import { onChange, onState, unwatch, watch } from '../link.js'
import { tip } from './composer.js'
import { exact, h, steady } from './dom.js'
import { S, touch } from './state.js'

const sheet = h('link', { rel: 'stylesheet', href: 'panel/know.css' })
let now = null
onChange(m => now?.hears(m) && now.soon())
onState(({ on }) => on && now && (now.soon(), now.back?.()))

/** The part of a page that is drawn into, with `load` to get what it shows: at first, after a change in `scopes`, and once the
 *  connection is back, when `back` is called too. `draw` runs only when there is something to show. */
export function begin(root, me, { scopes = [], hears = m => scopes.includes(m.scope) && !m.live, load, draw, back, over }) {
  if (!sheet.isConnected) document.head.append(sheet)
  const box = h('div', { className: 'know' })
  const wait = h('p', { className: 'nothing' })
  root.replaceChildren(box)
  const extra = scopes.filter(s => !/^(tasks|asks|threads|engines|skills|desk|logins)$/.test(s))
  let timer = 0
  let busy = false
  let again = false
  let ready = false
  let wrong = ''
  async function get() {
    if (busy) return (again = true)
    busy = true
    try {
      await load()
      ready = true
      wrong = ''
    } catch (e) {
      if (e.code !== 'off') wrong = e.message
    }
    busy = false
    if (now !== mine) return
    touch()
    if (again) mine.soon()
    again = false
  }
  const mine = (now = {
    hears,
    back,
    soon() {
      clearTimeout(timer)
      timer = setTimeout(get, 60)
    },
  })
  if (S.on) watch(...extra).then(get, get)
  else watch(...extra)
  Object.assign(me, {
    load: get,
    draw() {
      if (!ready) {
        const words = wrong || (S.on ? '' : 'You see this once bloodline is back.')
        if (wait.textContent !== words) wait.textContent = words
        return wait.isConnected || box.replaceChildren(wait)
      }
      wait.remove()
      draw(box)
      refocus(box)
    },
    end() {
      clearTimeout(timer)
      if (now === mine) now = null
      if (extra.length) unwatch(...extra)
      over?.()
    },
  })
  return box
}

// ---- what is pressed
let at = -1 // where the row was whose button he pressed last
const rows = box => [...box.querySelectorAll('.it')]
/** When a row goes with the button that had the keyboard, the row in its place gets it. Not that row's button: Enter may still be down. */
function refocus(box) {
  if (at < 0 || document.activeElement !== document.body) return
  const all = rows(box)
  ;(all[Math.min(at, all.length - 1)] || box.parentElement).focus()
  at = -1
}
/** Something to press. While it works it takes no second press, and what goes wrong is said. */
export function act(words, run, { kind = 'quiet', ...more } = {}) {
  const b = h('button', { type: 'button', className: kind, ...more, onclick: async e => {
    e.preventDefault()
    if (b.ariaDisabled === 'true') return
    b.ariaDisabled = 'true'
    const row = b.closest('.it')
    at = row ? rows(row.closest('.know')).indexOf(row) : -1
    try {
      await run()
      // Until its row is drawn anew, so that a quick second press isn't one too many.
      if (row) await new Promise(done => setTimeout(done, 300))
    } catch (e) {
      tip(e.message)
    }
    b.ariaDisabled = null
  } }, words)
  return b
}

// ---- what is shown
export const count = (n, one, many = one + 's') => `${n.toLocaleString()} ${n === 1 ? one : many}`
/** "a, b and c", without what is empty. */
export const list = all => {
  const some = all.filter(Boolean)
  return some.length < 2 ? some.join('') : `${some.slice(0, -1).join(', ')} and ${some.at(-1)}`
}
export const size = n => (n < 1e6 ? `${Math.max(1, Math.round(n / 1e3))} KB` : n < 1e9 ? `${(n / 1e6).toFixed(n < 1e7 ? 1 : 0)} MB` : `${(n / 1e9).toFixed(1)} GB`)

/** Sets text only when it differs, so that nothing is read out or selected anew. */
export const say = (node, words) => node.textContent === words || (node.textContent = words)
/** Text that isn't ours, as it is. Long text is cut in view and whole on a press. */
export function words(text, { tag = 'p', ...more } = {}) {
  const p = h(tag, { dir: 'auto', ...more, className: `text ${more.className || ''}` }, exact(text))
  if (text.length < 700) return p
  p.classList.add('cut')
  const b = h('button', { type: 'button', className: 'quiet', onclick: () => {
    b.textContent = p.classList.toggle('cut') ? `Show all ${text.length.toLocaleString()} letters` : 'Show less'
  } }, `Show all ${text.length.toLocaleString()} letters`)
  return [p, b]
}
/** A heading with what belongs to it. `more` is at its right. */
export const part = (title, more, ...rest) => h('section', {}, h('h2', {}, title, more ? h('span', {}, more) : ''), rest)
/** Rows for `keyed`: one is made anew when `sign` says something else, and never while he writes in it. */
export const still = (sign, make) => {
  const draw = steady(sign, item => {
    const node = make(item)
    node.classList.add('it')
    node.tabIndex = -1
    return node
  })
  return (item, old) => (old?._busy ? old : draw(item, old))
}
/** The difference between two texts, as the daemon gives it. */
export function diff(text) {
  const lines = text.split('\n').filter(l => l && !/^(---|\+\+\+) /.test(l) && !l.startsWith('\\'))
  return h('pre', { className: 'diff', tabIndex: 0, 'aria-label': 'What changes' }, lines.map((l, i) =>
    l.startsWith('@@') ? (i ? h('span', { className: 'gap' }, '⋯\n') : null)
      : h('span', { className: l[0] === '+' ? 'plus' : l[0] === '-' ? 'minus' : null }, h('b', {}, l[0] === '-' ? '−' : l[0]), exact(l.slice(1)), '\n')))
}

/** A box to write in, in the place of `node`. `keep(text)` may refuse with words that are then shown, and nothing written is lost. */
export function write(node, { value, label, keep, more = null, hint = 'Enter keeps it, Escape leaves it as it was' }) {
  const row = node.closest('.it') || node
  const said = h('span', { role: 'status' }, hint)
  const box = h('textarea', { className: 'own', value, 'aria-label': label, dir: 'auto', onkeydown: e => {
    if (e.isComposing) return
    if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      done()
    } else if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault()
      ok.click()
    }
  } })
  const ok = act('Keep', async () => {
    try {
      await keep(box.value)
      done()
    } catch (e) {
      said.textContent = e.message
      said.className = 'bad'
    }
  }, { kind: 'btn go' })
  const form = h('div', { className: 'write' }, box, more, h('div', { className: 'acts' }, ok, act('Cancel', () => done(), { kind: 'btn' })), h('p', { className: 'hint' }, said))
  function done() {
    form.replaceWith(node)
    row._busy = false
    row._sign = null // what was kept is drawn from the store
    row.focus()
    touch()
  }
  row._busy = true
  node.replaceWith(form)
  box.focus()
  box.setSelectionRange(value.length, value.length)
}
/** A line to write in with a button beside it. What he wrote stays until it was taken. */
export function line(label, button, run, more = {}) {
  const input = h('input', { className: 'own', 'aria-label': label, placeholder: label, dir: 'auto', autocomplete: 'off', spellcheck: false, ...more, onkeydown: e => {
    if (e.key === 'Escape' && input.value) {
      e.preventDefault()
      e.stopPropagation()
      input.value = ''
      input.dispatchEvent(new Event('input'))
    }
    if (e.key !== 'Enter' || e.isComposing) return
    e.preventDefault()
    ok.click()
  } })
  const ok = act(button, async () => {
    const text = input.value.trim()
    if (!text) return input.focus()
    await run(text)
    if (input.value.trim() === text) input.value = '' // he may have gone on writing
    touch()
  }, { kind: 'btn' })
  return h('div', { className: 'line' }, input, ok)
}
/** What he typed, as a site: "https://Shop.example/a" and "shop.example" are both https://shop.example. Null when it is none. */
export function site(text) {
  const t = text.trim()
  const u = URL.parse(/^[a-z]+:\/\//i.test(t) ? t : `https://${t}`)
  return u && /^https?:$/.test(u.protocol) && /[^.]\.[^.]|^localhost$|^\[/.test(u.hostname) && !/\s/.test(t) ? u : null
}
/** Fills `box` anew only when `sign` says something else, and never under his hands. */
export function told(box, sign, ...nodes) {
  if (box._sign === sign || (box.contains(document.activeElement) && document.activeElement.value)) return
  const had = box.contains(document.activeElement)
  box._sign = sign
  box.replaceChildren(...nodes.flat(3).filter(Boolean))
  if (had) box.closest('details')?.querySelector('summary').focus()
}
export const copy = async (text, then) => {
  await navigator.clipboard.writeText(text)
  tip(then)
}
