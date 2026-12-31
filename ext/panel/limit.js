// A plan's limit stopped the task. Until when, and the two ways on: later on the same plan, or now on his other one.
import { call } from '../link.js'
import { tip } from './composer.js'
import { clock, exact, h, line } from './dom.js'
import { offers, ready, until } from './plans.js'
import { S, tool } from './state.js'

const COMPANY = { claude: 'Anthropic', codex: 'OpenAI', agy: 'Google', ollama: 'This computer' }

/** `message` is the one that was refused. `go(task)` opens the task that goes on with it. */
export function limit(task, message, go) {
  const box = h('section', { className: 'card limit', tabIndex: -1, 'aria-label': 'The plan is used up' })
  let drawn = ''
  let at = null // when it goes on by itself
  let busy = false
  const keys = new Map() // letter → what it does
  const foot = () => h('p', { className: 'foot' }, h('span', { className: 'esc' }, h('kbd', {}, 'Esc'), ' first, then a key'))
  const seen = new Map() // plan → what it would get, and the number that says he saw this and nothing else
  const act = f => async () => {
    if (busy) return
    busy = true
    try {
      await f()
    } catch (e) {
      tip(e.message)
    } finally {
      busy = false
    }
  }
  const { attach, skills } = message.data || {}
  const now = act(() => call('task.send', { id: task.id, text: message.text, data: { ...(attach && { attach }), ...(skills && { skills }) } }, { again: true }))
  const later = act(async () => (at = (await call('engine.later', { id: task.id })).at))
  const back = act(() => call('engine.later', { id: task.id, cancel: true }))
  const text = message.text.trim() || 'Go on.'
  const look = async (id, details) => {
    const got = await call('engine.handoff', { id: task.id, engine: id, text }).catch(e => ({ input: e.message }))
    seen.set(id, got)
    details.lastChild.replaceChildren(...exact(got.input))
  }
  const over = id => act(async () => {
    const had = seen.get(id)
    if (!had?.review) return tip('Look at what goes along first. It could not be loaded.')
    const next = await call('engine.handoff', { id: task.id, engine: id, text, review: had.review }, { again: true })
    call('task.set', { id: task.id, seen: true }).catch(() => {})
    go(next)
  })
  function draw(t) {
    const mine = S.engines?.find(e => e.id === t.engine)
    const when = until(mine)
    const others = ready().filter(e => e.id !== t.engine && !until(e))
    const more = others.length ? [] : offers().filter(o => o.run && o.right === 'Connect')
    if (t.state === 'idle' && at === null) {
      at = 0
      call('engine.later', { id: t.id }).then(r => ((at = r.at), draw(t)), () => {})
    }
    const sign = JSON.stringify([t.state, when, at, others.map(e => e.id), more.map(o => o.title)])
    if (sign === drawn) return
    drawn = sign
    const name = line(mine?.name || t.engine || 'The plan')
    keys.clear()
    const button = (label, run, go, key) => {
      if (key) keys.set(key.toLowerCase(), run)
      return h('button', { type: 'button', className: `btn ${go ? 'go' : ''}`, onclick: run, 'aria-keyshortcuts': key }, label, key && h('kbd', { 'aria-hidden': 'true' }, key))
    }
    if (t.state === 'idle') return box.replaceChildren(h('h3', {}, at ? `Goes on by itself at ${clock(at)}` : 'Goes on by itself'), h('div', {}, button('Don’t', back, false, 'X')), foot())
    const n = (attach || []).reduce((n, a) => n + (a.tabs?.length || 1), 0)
    box.replaceChildren(
      h('h3', {}, when ? `${name} is used up until ${clock(when)}` : mine?.retryAt ? `${name} takes work again` : `${name} says its limit is reached, but not until when`),
      h('div', {}, when
        ? [button(`Go on at ${clock(when)}`, later, !others.length, 'G'), h('small', {}, `Your message goes again then, without you. Press this only if your plan permits work that starts by itself.`)]
        : button('Try again now', now, true, 'G')),
      ...others.map((e, i) => {
        const what = h('details', {}, h('summary', {}, 'Exactly what it gets ', i === 0 && h('kbd', { 'aria-hidden': 'true' }, 'V')), h('pre', { dir: 'auto' }, 'Loading'))
        look(e.id, what)
        if (i === 0) keys.set('v', () => (what.open = !what.open))
        return h('div', {}, button(`Go on with ${line(e.name)}`, over(e.id), when && i === 0, 'OPR'[i]),
          h('small', {}, `A new task that can only read. ${COMPANY[tool(e.id)] || line(e.name)} gets your message${n ? `, the ${n === 1 ? 'page' : `${n} things`} you attached` : ''} and the last answer.`), what)
      }),
      ...more.map((o, i) => h('div', {}, button(`Connect ${o.title}`, o.run, false, i === 0 ? 'C' : null), h('small', {}, o.small))),
      foot())
  }
  return {
    box,
    message,
    draw,
    key(e) {
      const run = !e.ctrlKey && !e.altKey && !e.metaKey && keys.get(e.key.toLowerCase())
      if (run && !e.repeat) run()
      return !!run
    },
    focus: () => box.focus({ preventScroll: true }),
  }
}
