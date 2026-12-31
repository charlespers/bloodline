// The connection to the daemon. Each page has its own, and it ends with the page.
import { number, WORDS } from './pages.js'
import { hello } from './profile.js'

const HOST = 'io.bloodline'
const PROTOCOL = 1
// The daemon takes 256 KB in one request, and ends the connection on more.
const LARGEST = 250_000
const PAUSES = [200, 1000, 3000, 10_000, 30_000]

export class Fault extends Error {
  constructor(code, message) {
    super(message)
    this.code = code
  }
}

export let ownBrowser = false
let port = null
let on = false
let why = null // the Fault that keeps us off, or null while we are only connecting
let wanted = false
let tries = 0
let timer = 0
let last = 0
const scopes = new Set()
const waiting = new Map() // id → { resolve, reject, send, again }
const states = new Set()
const heard = new Set()
const forgets = new Set()
/** Hears when he last had something forgotten, a time in seconds, each time we connect. */
export const onForgot = f => forgets.add(f)

const tell = () => states.forEach(f => f({ on, why }))
/** Calls back now, and whenever the connection comes or goes, with { on, why }. */
export function onState(f) {
  states.add(f)
  f({ on, why })
}
/** Hears of every change and live text in the scopes that are watched, in order. */
export const onChange = f => heard.add(f)

export function connect() {
  wanted = true
  clearTimeout(timer)
  if (port) return
  let mine
  try {
    mine = chrome.runtime.connectNative(HOST)
  } catch (e) {
    return off(e.message)
  }
  port = mine
  mine.onMessage.addListener(m => port === mine && take(m))
  mine.onDisconnect.addListener(() => {
    const said = chrome.runtime.lastError?.message
    if (port === mine) off(said)
  })
  const slow = setTimeout(() => port === mine && !on && (mine.disconnect(), off('It did not answer.')), 15_000)
  hello()
    .then(({ op, arg }) => port === mine && send(op, arg, { first: true }))
    .then(reply => port === mine && ((ownBrowser = reply?.own === true), watching()))
    .then(async first => {
      // Before anyone hears that we are on: a copy that he had forgotten must not be sent back.
      if (first?.forgot) for (const f of forgets) await f(first.forgot)
      if (port !== mine) return
      if (first.protocol !== PROTOCOL) {
        disconnect()
        why = new Fault('version', 'Bloodline was updated. Restart Chrome to update this panel too.')
        return tell()
      }
      on = true
      why = null
      // What a page wanted to hear of while the first answer was on its way.
      if (watched !== String([...scopes])) watching().catch(() => {})
      tries = 0
      for (const w of waiting.values()) w.sent || post(w)
      tell()
    })
    .catch(e => {
      if (port !== mine) return
      mine.disconnect()
      off(e.message, e.code === 'unpaired' && e)
    })
    .finally(() => clearTimeout(slow))
}
/** Lets go until `connect` is called again. */
export function disconnect() {
  wanted = false
  clearTimeout(timer)
  const mine = port
  drop()
  mine?.disconnect()
}
function drop() {
  port = null
  on = false
  for (const [id, w] of waiting) {
    if (w.again) w.sent = false
    else {
      waiting.delete(id)
      w.reject(new Fault('off', 'Bloodline is not running.'))
    }
  }
}
function off(said = '', refused) {
  drop()
  why = refused || (/not found|forbidden/i.test(said)
    ? new Fault('setup', 'Chrome can’t reach bloodline yet. In a terminal, run: bloodline setup')
    : new Fault('off', 'Bloodline isn’t running. What you see is from before.'))
  tell()
  if (wanted) timer = setTimeout(connect, PAUSES[Math.min(tries++, PAUSES.length - 1)])
}

// The daemon can erase its record of a retry along with the message.
// Never replay an earlier decision after that, even on a warm connection.
export function cancelRetries() {
  for (const [id, w] of waiting) if (w.again) {
    waiting.delete(id)
    w.reject(new Fault('forgot', 'History changed. Check the task before trying again.'))
  }
}

async function post(w) {
  w.sent = true
  const mine = port
  const { id, pages } = w.message
  if (w.again && pages !== undefined) {
    // After reconnect the local switch can be newer than the daemon's.
    const current = await number().catch(() => null)
    if (mine !== port || !waiting.has(id)) return
    if (current !== pages) {
      waiting.delete(id)
      return w.reject(new Fault('detached', WORDS))
    }
  }
  try { mine.postMessage(w.message) } catch (e) {
    waiting.delete(id)
    w.reject(e)
  }
}
function send(op, arg, { again = false, first = false, soon = false, pages } = {}) {
  const message = { id: ++last, op, arg, ...(pages !== undefined && { pages }) }
  if (again) arg.key ??= crypto.randomUUID()
  const text = JSON.stringify(message)
  if (text.length > LARGEST / 3 && new TextEncoder().encode(text).length > LARGEST)
    return Promise.reject(new Fault('large', 'That is too long for one message. Attach it as a file.'))
  if (!on && !again && !first && !(soon && (port || wanted))) return Promise.reject(new Fault('off', 'Bloodline is not running.'))
  return new Promise((resolve, reject) => {
    const w = { resolve, reject, message, again, sent: false }
    waiting.set(message.id, w)
    if (on || first) post(w)
  })
}
function take(m) {
  // A change has an id too: that of what changed.
  if (m.scope === undefined) {
    const w = waiting.get(m.id)
    waiting.delete(m.id)
    if (!w) return
    // Only a daemon from before an update doesn't know what this panel asks.
    if (m.error?.code === 'unknown') m.error.message = 'Bloodline from before the update still runs, because something is open. This works once it has ended. To end it now, run in a terminal: bloodline stop --force'
    return m.error ? w.reject(new Fault(m.error.code, m.error.message)) : w.resolve(m.ok)
  }
  heard.forEach(f => f(m))
}

/** One operation. With `soon` it waits for a connection that is being made. `pages` goes with what was read from a page of his: see pages.js. With `{ again: true }` it is sent again after a lost connection until there is an answer, and done once. */
export const call = (op, arg = {}, how) => send(op, { ...arg }, how)
/** The same, but null when this daemon doesn't have the operation. */
export const maybe = (op, arg) => call(op, arg).catch(e => (e.code === 'unknown' ? null : Promise.reject(e)))

// The daemon wants at least one.
let watched = '' // what the daemon was asked for last
const watching = () => ((watched = String([...scopes])), send('watch', { scopes: scopes.size ? [...scopes] : ['none'] }, { first: true }))
/** Adds scopes to what is heard. Ask for what is there now after this. */
export function watch(...more) {
  const before = scopes.size
  more.forEach(s => scopes.add(s))
  return on && scopes.size > before ? watching() : Promise.resolve()
}
export function unwatch(...less) {
  less.forEach(s => scopes.delete(s))
  if (on) watching().catch(() => {})
}
