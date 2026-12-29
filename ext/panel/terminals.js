// Claude Code and Codex in terminals of his. They tell of themselves through hooks, which he turns on once, here or on the first page.
import { call, maybe } from '../link.js'
import { tip } from './composer.js'
import { touch } from './state.js'

let stands = null // as thread.hooks gives it
let done = false // put in place while this page was open: what runs already has to be started again
export const load = async () => (stands = (await maybe('thread.hooks')) || { state: 'none', names: [], running: [] })
const both = names => names.join(' and ')
const AFTER = names => `Start ${both(names)} again in the terminal.${names.includes('Codex') ? ' Codex asks once whether you trust this: choose Trust all.' : ''}`
export async function add() {
  stands = await call('thread.hooks', { add: true })
  done = true
  touch()
}
export const words = s => (done && s.state === 'fine' ? AFTER(s.names) : null)

/** For the first page, once: one runs, and he can't see it. After that it stands under Set up. */
let mine = false
export function unseen() {
  if (!mine || !stands) return null
  if (done) return { id: 'terminals', title: `${both(stands.names)} will show here`, small: AFTER(stands.names), plain: true }
  if (!stands.running.length) return null
  return { id: 'terminals', title: `${both(stands.running)} ${stands.running.length > 1 ? 'run' : 'runs'} in a terminal`, right: stands.state === 'old' ? 'Renew' : 'Show it', run: () => add().catch(e => tip(e.message)),
    small: stands.state === 'old' ? 'What it tells the panel is from an older version.' : 'You don’t see it here yet, nor its questions. This adds a hook to its settings.' }
}
export async function first() {
  if (localStorage.terminals) return
  await load().catch(() => {})
  if (!stands?.running.length) return
  localStorage.terminals = 'said'
  mine = true
  touch()
}
