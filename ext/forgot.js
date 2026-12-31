// He had something forgotten. In the worker: every part drops the copies it keeps in Chrome, and then Chrome's files are written anew,
// once. What is left comes from the daemon.
import { erase, store } from './erase.js'
import { onChange, onForgot } from './link.js'

const parts = []
/** `f(at)` drops what was kept from before `at`, a time in seconds. If it gives a function, that is called once all is written anew. */
export const onForgotten = f => parts.push(f)
let last = Promise.resolve()
const forget = at => (last = last.then(async () => {
  const { forgot = 0 } = await chrome.storage.local.get('forgot')
  if (!(at > forgot)) return
  const free = []
  for (const f of parts) free.push(await f(at))
  await erase(k => !/^(mark|place|bend)/.test(k))
  await store(() => chrome.storage.local.set({ forgot: at }))
  free.forEach(f => f?.())
}).catch(e => console.warn(e)))
// Not waited for: a mark on its way may itself wait for the connection.
onForgot(at => void forget(at))
onChange(m => m.kind === 'forgot' && m.scope === 'tasks' && forget(Number(m.now) || Date.now() / 1000))
