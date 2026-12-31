// What he watches on pages: what each says now, a line of its past, and when it was last looked at.
import { call } from '../link.js'
import { page } from './commands.js'
import { tip } from './composer.js'
import { address, ago, clock, h, keyed, line, steady } from './dom.js'
import { mark, row } from './list.js'
import { said } from './eyes.js'
import { S, touch } from './state.js'
import { looked, visit, web } from './tabs.js'

for (const file of ['routines', 'eye']) document.head.append(h('link', { rel: 'stylesheet', href: `panel/${file}.css` }))

/** Lets him point at something on the page he looks at. */
export async function point() {
  const tab = await looked()
  if (!web(tab)) return tip('Open the page beside this first, then choose it again.')
  const got = await chrome.runtime.sendMessage({ eye: 'begin', tab: tab.id }).catch(e => ({ error: e.message }))
  tip(got?.error ? 'Chrome doesn’t let anything into this page.' : 'Now point at it on the page and click.')
}

const svg = (tag, props, ...kids) => {
  const e = document.createElementNS('http://www.w3.org/2000/svg', tag)
  for (const [k, v] of Object.entries(props)) e.setAttribute(k, v)
  e.append(...kids)
  return e
}
/** Numbers as a line, anything else as a step each time it changed. */
function past(e) {
  if (e.past.length < 2) return null
  const [first, now] = [e.past[0][0], Math.max(e.looked || 0, e.past.at(-1)[0] + 1)]
  const x = at => Math.round(((at - first) / (now - first)) * 700) / 10
  const n = e.past.map(p => p[2])
  const real = n.filter(v => v !== null)
  const [low, high] = [Math.min(...real), Math.max(...real)]
  const y = (v, i) => (v === null ? (i % 2 ? 2 : 12) : high === low ? 7 : Math.round((12 - ((v - low) / (high - low)) * 10) * 10) / 10)
  let d = ''
  e.past.forEach((p, i) => (d += i ? `H${x(p[0])}V${y(n[i], i)}` : `M0 ${y(n[0], 0)}`))
  const last = y(n.at(-1), n.length - 1)
  const name = real.length ? `Between ${real.length ? e.past[n.indexOf(low)][1] : ''} and ${e.past[n.indexOf(high)][1]}` : `Changed ${e.past.length - 1} ${e.past.length === 2 ? 'time' : 'times'}`
  return svg('svg', { class: 'past', viewBox: '0 0 72 14', role: 'img', 'aria-label': name }, svg('title', {}, name), svg('path', { d: d + 'H70' }), svg('circle', { cx: 70, cy: last, r: 1.8 }))
}
/** Whether what it says fits beside its name. */
const brief = e => !/^(text|area)$/.test(e.kind) && e.value.length <= 22
const small = e => (e.fresh && e.told ? line(e.told.text) : e.lost ? `${line(e.lost.why)} Since ${ago(e.lost.since) === 'now' ? 'now' : clock(e.lost.since)}.` : `${line(e.words)} · ${e.looked ? (ago(e.looked) === 'now' ? 'looked just now' : `looked ${ago(e.looked)} ago`) : 'not looked at yet'}`)

export function open(root, id, screen) {
  screen.title = 'Watched pages'
  let shown = id || null
  const list = h('div')
  const others = h('section', {}, h('h2', {}, 'Asked for in words'), h('div'))
  root.replaceChildren(h('div', { className: 'work eye' }, h('div', { className: 'acts' }, h('button', { type: 'button', className: 'btn', onclick: point }, 'Watch something on this page')), list, others))
  const failed = e => tip(line(e.message))
  const keep = e => (S.eyes.set(e.id, e), touch(), e)
  const set = (e, more) => call('eye.set', { id: e.id, ...more }).then(keep)
  const read = e => e?.fresh && set(e, { seen: true }).catch(() => {})

  /** Under a row that is open. */
  function detail(e) {
    const facts = h('div', { style: 'display:grid;gap:9px' })
    const acts = h('div', { className: 'acts' })
    const button = (text, run) => h('button', { type: 'button', className: 'btn', onclick: async ({ currentTarget: b }) => {
      b.disabled = true
      await run()
      b.disabled = false
    } }, text)
    const node = h('div', { className: 'one-eye' }, facts, acts)
    let was = ''
    node.show = e => {
      const sign = JSON.stringify([e.told, e.lost, e.note, e.value, e.past.length, e.looked && ago(e.looked), e.next, e.login])
      if (sign === was) return
      was = sign
      const sure = e.lost && ['sign-in', 'missing'].includes(e.lost.code)
      const lend = !e.login && (e.note || sure) && button(`Use my sign-in for ${line(e.site)}`, () => set(e, { login: true }).then(now => tip(now.lost ? line(now.lost.why) : `It says ${line(now.value)}.`), failed))
      facts.replaceChildren(...[
        // The row above has the rest: why it can't be seen, or a value that is short enough.
        e.lost ? e.looks > 1 && e.past.length > 0 && h('p', { dir: 'auto' }, `The last it said was “${line(e.value)}”.`) : !brief(e) && h('p', { dir: 'auto' }, line(e.value)),
        e.told && !e.lost?.said && h('p', { dir: 'auto' }, `${clock(e.told.at)}: ${line(e.told.text)}`),
        e.note && h('p', {}, h('small', {}, line(e.note))),
        lend && h('p', {}, lend),
        e.past.length > 1 && h('ul', { 'aria-label': 'What it said before' }, e.past.slice(-6).reverse().map(p => h('li', {}, h('time', {}, clock(p[0])), h('span', { dir: 'auto' }, line(p[1]))))),
        h('p', {}, h('small', {}, `${line(e.site)}: ` + [e.looks === 1 ? 'looked at once' : `looked at ${e.looks} times`, e.looked && `last ${clock(e.looked)}`, e.next && `next about ${clock(e.next)}`, e.login && `with your sign-in “${line(e.login)}”`].filter(Boolean).join(', ') + '.')),
      ].filter(Boolean))
      acts.replaceChildren(...[
        button('Open the page', () => visit(e.url)),
        button('Look now', () => call('eye.look', { id: e.id }).then(keep).then(now => tip(now.lost ? line(now.lost.why) : `It says ${line(now.value)}.`), failed)),
        e.login && button('Without my sign-in', () => set(e, { login: false }).catch(failed)),
        button('Stop watching', () => call('eye.drop', { id: e.id }).then(() => {
          S.eyes.delete(e.id)
          touch()
          tip('Not watched any more.', 'Undo', () => call('eye.drop', { id: e.id, undo: true }).then(keep, failed))
        }, failed)),
      ].filter(Boolean))
    }
    return node
  }
  const asked = steady(r => [r.name, r.schedule, r.next_due].join('\n'), r => row({ sign: mark('idle'), title: line(r.name), right: '', small: [address(r.trigger.url)?.host, line(r.schedule)].filter(Boolean).join(' · '), onclick: () => page.screen('routines', r.id) }))
  const rows = steady(e => [e.name, e.value, small(e), e.fresh, e.past.length, e.looked, e.id === shown, e.lost?.said].join('\n'), e => h('button', {
    type: 'button', className: `row ${e.fresh ? 'new' : ''}`, 'data-id': e.id, 'aria-expanded': String(e.id === shown),
    onclick: () => {
      shown = shown === e.id ? null : e.id
      read(S.eyes.get(e.id))
      touch()
    },
  }, mark(e.lost?.said ? 'failed' : 'idle', e.fresh), h('b', { dir: 'auto' }, line(e.name)), h('time', { dir: 'auto' }, e.lost?.said || !brief(e) ? '' : line(e.value)), h('small', { dir: 'auto', className: e.lost?.said ? 'bad' : '' }, small(e)), past(e)))
  function draw() {
    const all = [...S.eyes.values()]
    const more = said()
    others.hidden = !more.length
    keyed(others.lastChild, more, r => r.id, asked)
    if (!all.length && more.length) return list.replaceChildren(), void (list._nodes = null)
    if (!all.length) return list.replaceChildren(h('p', { className: 'nothing' }, S.on ? 'Nothing is watched yet. Open a page, press the button above, and click a price, a “sold out”, a status or a number.' : 'Not connected.')), void (list._nodes = null)
    list.querySelector(':scope > .nothing')?.remove()
    // What happened first, then the newest. It stays in its place while he looks.
    const order = all.sort((a, b) => b.made - a.made)
    keyed(list, order.flatMap(e => (e.id === shown ? [{ e }, { e, more: true }] : [{ e }])), x => x.e.id + (x.more ? ' more' : ''), (x, old) => {
      if (!x.more) return rows(x.e, old)
      const node = old || detail(x.e)
      node.show(x.e)
      return node
    })
  }
  read(S.eyes.get(shown))
  draw()
  return { draw: () => (S.eyes.get(shown)?.fresh && document.visibilityState === 'visible' && read(S.eyes.get(shown)), draw()) }
}
