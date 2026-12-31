// The way from a task to its tape. Small, because every task that is opened has it: the tape itself is loaded when he goes there.
import { maybe, onChange } from '../link.js'
import { page } from './commands.js'
import { h } from './dom.js'

export const steps = n => `${n} step${n === 1 ? '' : 's'}`
let now = null
async function count(me) {
  const got = await maybe('tape.get', { task: me.id, brief: true }).catch(() => null)
  if (now !== me) return
  me.node.hidden = !got?.steps
  me.node.textContent = got ? `What it did: ${steps(got.steps)}${got.wrong ? `, ${got.wrong} went wrong` : ''}` : ''
}
/** The button for a task. It shows itself once there is something on the tape. */
export function door(id, old) {
  if (old && now?.id === id) return old
  now = { id, node: h('button', { type: 'button', className: 'now way', title: 'Every step with its page (Alt+S)', hidden: true, onclick: () => page.screen('tape', id) }) }
  now.node.style.color = 'var(--accent)'
  count(now)
  return now.node
}
let soon = 0
onChange(m => {
  if (!now || m.scope !== 'task:' + now.id || m.kind !== 'tape') return
  clearTimeout(soon)
  soon = setTimeout(count, 200, now)
})
