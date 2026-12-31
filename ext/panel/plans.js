// The AI plans he has already: what each one is good for now, and one press to use it here.
import { call } from '../link.js'
import { choice, tip, use } from './composer.js'
import { clock, line } from './dom.js'
import { S, engines } from './state.js'

const all = () => (Array.isArray(S.engines) ? S.engines : [])
/** Those that take work now. */
export const ready = () => all().filter(e => e.state === 'ready' && e.enabled !== false)
/** When a plan that is used up takes work again, or 0. */
export const until = e => (e?.retryAt > Date.now() / 1000 ? e.retryAt : 0)
/** True when we know of plans, and none of them takes work. */
export const none = () => all().length > 0 && !ready().length

/** How much of the plan is used, by the window that is fullest. */
export function usage(e) {
  if (until(e)) return `used up until ${clock(e.retryAt)}`
  if (typeof e.usage === 'string') return e.usage
  const full = [e.usage?.primary, e.usage?.secondary].filter(w => w?.usedPercent != null && !(w.resetsAt < Date.now() / 1000)).sort((a, b) => b.usedPercent - a.usedPercent)[0]
  return full ? `${Math.round(full.usedPercent)}% used` : ''
}

let busy = null // the id of the plan that is being asked, or "all"
async function ask(id, op, arg) {
  if (busy) return
  busy = id
  engines()
  try {
    return await call(op, arg)
  } catch (e) {
    tip(e.message)
  } finally {
    busy = null
    engines()
  }
}
/** The plan a new task would use now. */
export const used = e => choice().engine === e.id
/** Asks the tools on this computer whether he is signed in. */
export const check = () => ask('all', 'engine.check', {})
let checked = false
/** The first time that no plan takes work, without being asked. */
export function look() {
  if (checked || !S.on || !none() || all().some(e => e.checked)) return
  checked = true
  check()
}
/** He hears that it is connected, and which plan his next task uses: with two of them that isn't always the new one. */
async function connect(e) {
  if (!(await ask(e.id, 'engine.enable', { id: e.id }))) return
  await engines()
  const used = all().find(x => x.id === choice().engine)
  if (!used || used.id === e.id) return tip(`${line(e.name)} is connected. New tasks use it.`)
  tip(`${line(e.name)} is connected. New tasks still use ${line(used.name)}.`, `Use ${line(e.name)}`, () => (use(e.id), tip(`New tasks use ${line(e.name)}.`)))
}
export const disconnect = async e => (await ask(e.id, 'engine.enable', { id: e.id, enabled: false })) && tip(`${e.name} gets no more tasks from here. You stay signed in to it.`, 'Undo', () => connect(e))

/** A plan as something to pick. One that isn't connected says what is missing, and does it when it can. */
export function offer(e) {
  const title = line(e.name)
  if (busy === e.id || busy === 'all') return { title, small: 'Looking at the sign-in', off: true }
  if (e.state === 'ready') return { title, right: 'Connect', small: 'You are signed in. Tasks use your plan, not a paid key.', run: () => connect(e) }
  if (e.state === 'signed-out' && e.login) return { title, right: 'Copy command', small: `Signed out. In a terminal: ${line(e.login)}`, run: async () => {
    await navigator.clipboard.writeText(line(e.login))
    tip('Copied. Run it in a terminal, then look again.', 'Look again', check)
  } }
  return { title, small: line(e.why) || (e.state === 'missing' ? 'Not installed' : 'Turned off'), off: true }
}
/** For the first page, as long as nothing can take his work. What he can use comes first. */
export const offers = () => all().filter(e => !ready().includes(e)).sort((a, b) => rank(a) - rank(b)).map(e => ({ id: e.id, ...offer(e) }))
const rank = e => ['ready', 'signed-out', 'blocked', 'missing'].indexOf(e.state)
export const asking = () => !!busy
